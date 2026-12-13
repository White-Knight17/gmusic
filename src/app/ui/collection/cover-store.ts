import { Signal, WritableSignal, computed, signal } from '@angular/core';

export type CoverInvoker = (command: string, args: Record<string, unknown>) => Promise<unknown>;

/** Advances the online queue only while artwork is still wanted. */
export type OnlineLookupGate = () => boolean;

/**
 * Pixels a small surface paints: the grid card is ~140 CSS px, the block art
 * 144 and the rail 40, so one 160 px thumb covers all three without sending
 * 300 px bitmaps for a thousand cards (memory, not paint: Skia rescales to the
 * CSS box whatever the source size is).
 */
export const THUMB_PX_SMALL = 160;
/** The backend default; the album page and the dock art ask for this one. */
export const THUMB_PX_LARGE = 300;

/**
 * The one owner of album artwork.
 *
 * Why it exists: the artwork map used to be filled by an effect that walked a
 * hand-written list of "surfaces that need covers" (album blocks, the artist
 * rail, the grid, the art column). Every new surface meant a new rule, and two
 * real bugs came from a surface nobody listed — the rail after switching tabs,
 * and the grid for artists outside the selection.
 *
 * The contract here is the opposite: a component asks for the cover it is
 * about to paint, and the store loads it on demand. Rendered means requested,
 * with no separate inventory to keep in sync.
 *
 * Transport: local artwork travels inline, as the data URI `local_cover`
 * answers. It was moved to a file URL once (`local_cover_file` +
 * `convertFileSrc`, one `asset:` URL per album) and that was reverted on
 * evidence from the real window: with the asset protocol enabled and the scope
 * granted, `fetch` on the URL answered 200 but every cover painted nothing,
 * while the data URI paints. So there is exactly one transport here — no
 * `convertFileSrc`, no second command, and the sizes and per-key granularity
 * below are unchanged. The online lookup (`download_cover`) answers a data URI
 * for the same reason: that is what the webview decodes.
 *
 * Granularity is per album key: one signal per key, so the node that paints an
 * album depends on that key alone. It used to be a single record signal that
 * every model read, which meant each arriving cover rebuilt the album model
 * and repainted ~1000 cards — measured on the dev box as ~85% of a core for
 * over 10 s, 93% of it inside Skia's software raster, not JavaScript.
 *
 * It is a plain class (not a service) so unit tests can drive it with a fake
 * invoker and no Angular TestBed.
 */
export class CoverStore {
  /** One writable signal per album key, created the first time it is asked for. */
  readonly #entries = new Map<string, WritableSignal<string | null>>();
  /** Keys that already have an answer (artwork or the negative one). */
  readonly #answered = new Set<string>();
  /**
   * Whole-map view, kept for callers that take the full snapshot. It reads the
   * per-key signals, so a component that reads it depends on every cover — the
   * granular surfaces read `coverOf()` instead.
   */
  readonly #revision = signal(0);
  readonly covers: Signal<Record<string, string | null>> = computed(() => {
    this.#revision();
    const map: Record<string, string | null> = {};
    for (const key of this.#answered) {
      const entry = this.#entries.get(key);
      if (entry) {
        map[key] = entry();
      }
    }
    return map;
  });
  readonly #pending = new Set<string>();
  readonly #lookedUp = new Set<string>();
  readonly #lookupQueue: { key: string; artist: string; album: string }[] = [];
  /**
   * How many times a key has already been retried after a **transient**
   * backend failure. The backend tells the two "no cover" causes apart:
   * a rejection is the file being unreadable (an unmounted or asleep
   * drive) and is retried a bounded number of times; a `null` answer is
   * the stable "no artwork" and is remembered, never retried.
   */
  readonly #retries = new Map<string, number>();
  /** Retries scheduled but not fired yet, so a teardown cancels them. */
  readonly #timers = new Map<string, ReturnType<typeof setTimeout>>();
  /** Milliseconds between a transient failure and its retry. */
  retryDelayMs = 2000;
  /** A transient failure gives up after this many retries (then a stable negative). */
  static readonly MAX_RETRIES = 3;
  #draining = false;
  /** Bumped by `clear()`: answers from a previous generation are discarded. */
  #generation = 0;

  constructor(
    private readonly invoke: CoverInvoker,
    private readonly onlineEnabled: OnlineLookupGate = () => true,
  ) {}

  /**
   * Number of keys that already have an answer (tests and diagnostics). A key
   * that was only read still has a signal, but nothing to report yet.
   */
  get size(): number {
    return this.#answered.size;
  }

  /**
   * The signal of one album key, without touching any other key.
   *
   * This is what a paint surface reads: `coverOf(album)()` in the template
   * subscribes that node — and only that node — to the artwork of one album.
   * Reading it never asks the backend for anything; `cover()` does that.
   */
  coverOf(album: string, size?: number): Signal<string | null> {
    return this.#entry(this.#key(album, size));
  }

  /**
   * Artwork for `album`, asking for it the first time it is painted.
   *
   * `path` is a file of that album: the backend reads the embedded picture
   * from it. Without a path nothing can be asked for (server albums paint
   * their own URLs), so the placeholder stays.
   *
   * Only the requested key's signal is read, so a caller in a template
   * repaints that node alone when the answer lands.
   */
  cover(album: string, path?: string, artist?: string, size?: number): string | null {
    const key = this.#key(album, size);
    const entry = this.#entry(key);
    if (path && !this.#answered.has(key)) {
      this.#request(key, path, artist, size);
    }
    return entry();
  }

  /**
   * Drop everything: used when a view is torn down, so memory follows what is
   * on screen instead of what was visited. Visible consumers ask again on the
   * next render, and the Rust cache answers without touching the disk.
   */
  clear(): void {
    this.#generation += 1;
    this.#pending.clear();
    this.#lookedUp.clear();
    this.#lookupQueue.length = 0;
    this.#retries.clear();
    for (const timer of this.#timers.values()) {
      clearTimeout(timer);
    }
    this.#timers.clear();
    // Empty the held signals first: a consumer still subscribed to one must
    // not keep the data URI (nor a stale picture) alive after the teardown.
    for (const entry of this.#entries.values()) {
      entry.set(null);
    }
    this.#entries.clear();
    this.#answered.clear();
    this.#revision.update((version) => version + 1);
  }

  /**
   * Store an artwork answer produced outside the store (the manual online
   * lookup in the album header), so every surface paints the same picture.
   */
  remember(album: string, uri: string | null): void {
    if (!uri) {
      return;
    }
    // The manual lookup does not know which size is painted (the header paints
    // the large one, the grid the small one), so the answer goes to every
    // variant of that album that is already held.
    const name = album || 'Unknown';
    let written = false;
    for (const key of this.#entries.keys()) {
      if (key === name || key.startsWith(name + '@')) {
        this.#commit(key, uri);
        written = true;
      }
    }
    if (!written) {
      this.#commit(name, uri);
    }
  }

  /**
   * Drop an album: the next paint asks the files again.
   *
   * Used after an external change the store cannot see — the tag editor
   * removing the artwork from every file of an album. There is no answer to
   * remember in that case (the picture is gone) and assuming one would be a
   * lie, so the store invalidates: every key variant of that album leaves the
   * bookkeeping and the surface that painted the picture asks the backend once
   * more on the next render. Held signals are emptied first, exactly like
   * `clear()`, so a consumer still subscribed does not keep the data URI (nor
   * a stale picture) alive.
   */
  forget(album: string): void {
    const name = album || 'Unknown';
    const keys = new Set<string>();
    for (const key of this.#entries.keys()) {
      if (key === name || key.startsWith(name + '@')) {
        keys.add(key);
      }
    }
    for (const key of this.#answered) {
      if (key === name || key.startsWith(name + '@')) {
        keys.add(key);
      }
    }
    if (!keys.size) {
      return;
    }
    for (const key of keys) {
      this.#entries.get(key)?.set(null);
      this.#entries.delete(key);
      this.#answered.delete(key);
      this.#pending.delete(key);
      this.#retries.delete(key);
      const timer = this.#timers.get(key);
      if (timer !== undefined) {
        clearTimeout(timer);
        this.#timers.delete(key);
      }
      this.#lookedUp.delete(key.replace(/@\d+$/, ''));
    }
    this.#revision.update((version) => version + 1);
  }

  /** Cache key: the album, plus the pixel size when it is not the large one. */
  #key(album: string, size?: number): string {
    const name = album || 'Unknown';
    const px = size && size > 0 ? size : THUMB_PX_LARGE;
    return px === THUMB_PX_LARGE ? name : `${name}@${px}`;
  }

  #entry(key: string): WritableSignal<string | null> {
    let entry = this.#entries.get(key);
    if (!entry) {
      entry = signal<string | null>(null);
      this.#entries.set(key, entry);
    }
    return entry;
  }

  #request(key: string, path: string, artist?: string, size?: number): void {
    if (this.#pending.has(key)) {
      return;
    }
    this.#pending.add(key);
    const generation = this.#generation;
    // The signal this request belongs to. `forget()` and `clear()` drop the
    // entry, and a read that started before that must not put the picture back
    // on screen: an answer only lands on the entry it was asked for.
    const entry = this.#entry(key);
    const held = () => this.#entries.get(key) === entry;
    const args: Record<string, unknown> = { path };
    if (size && size > 0) {
      args['size'] = size;
    }
    this.invoke('local_cover', args)
      .then((uri) => {
        if (!held()) {
          return;
        }
        const value = typeof uri === 'string' && uri ? uri : null;
        this.#write(generation, key, value);
        if (!value && artist) {
          this.#queueLookup(key, artist);
        }
      })
      .catch(() => {
        // The backend refused: the file could not be read (the drive was
        // unmounted or asleep). That is transient, so it is not written as
        // the negative answer — the key is retried a bounded number of
        // times and only gives up into the stable negative.
        if (!held() || generation !== this.#generation) {
          return;
        }
        const attempts = this.#retries.get(key) ?? 0;
        if (attempts >= CoverStore.MAX_RETRIES) {
          this.#retries.delete(key);
          this.#write(generation, key, null);
          if (artist) {
            this.#queueLookup(key, artist);
          }
          return;
        }
        this.#retries.set(key, attempts + 1);
        const timer = setTimeout(() => {
          this.#timers.delete(key);
          if (generation === this.#generation && this.#entries.get(key) === entry) {
            this.#pending.delete(key);
            this.#request(key, path, artist, size);
          }
        }, this.retryDelayMs);
        this.#timers.set(key, timer);
      })
      .finally(() => {
        if (generation === this.#generation && held()) {
          this.#pending.delete(key);
        }
      });
  }

  #write(generation: number, key: string, value: string | null): void {
    if (generation !== this.#generation) {
      return;
    }
    this.#commit(key, value);
  }

  /** One key receives its answer: the negative one counts as an answer too. */
  #commit(key: string, value: string | null): void {
    this.#answered.add(key);
    this.#entry(key).set(value);
    this.#revision.update((version) => version + 1);
  }

  #queueLookup(key: string, artist: string): void {
    // The online search wants the album name, not the cache key, and it is
    // asked once per album however many sizes are painted.
    const album = key.replace(/@\d+$/, '');
    if (!this.onlineEnabled() || this.#lookedUp.has(album) || !artist.trim()) {
      return;
    }
    this.#lookedUp.add(album);
    this.#lookupQueue.push({ key, artist, album });
    void this.#drain();
  }

  /**
   * One lookup at a time: MusicBrainz polices one request per second, and the
   * answer is cached on disk, so a large library pays this only once.
   */
  async #drain(): Promise<void> {
    if (this.#draining) {
      return;
    }
    this.#draining = true;
    while (this.#lookupQueue.length) {
      const item = this.#lookupQueue.shift()!;
      const generation = this.#generation;
      try {
        const uri = await this.invoke('download_cover', {
          artist: item.artist,
          album: item.album,
        });
        if (typeof uri === 'string' && uri && this.#entries.has(item.key)) {
          this.#write(generation, item.key, uri);
        }
      } catch {
        // No network or no match: the placeholder stays for this session.
      }
    }
    this.#draining = false;
  }
}
