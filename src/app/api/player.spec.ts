import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PlayerService, effectiveReplayGain } from './player';
import { nextIndexForCrossfade } from './queue';

/**
 * PlayerService tests: queue persistence, queue/order coherence and the
 * Subsonic scrobble rule. Tauri IPC is mocked — no window, no audio device.
 */
const { invoke, listeners } = vi.hoisted(() => ({
  invoke: vi.fn((..._args: unknown[]) => Promise.resolve(undefined)),
  listeners: new Map<string, ((event: { payload: unknown }) => void)[]>(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: (event: string, handler: (e: { payload: unknown }) => void) => {
    listeners.set(event, [...(listeners.get(event) ?? []), handler]);
    return Promise.resolve(() => undefined);
  },
}));

/** Deliver one engine event to every handler the service registered. */
function emit(event: string, payload: unknown): void {
  for (const handler of listeners.get(event) ?? []) {
    handler({ payload });
  }
}

const QUEUE_KEY = 'gm.queueState';

function song(id: string, title = id) {
  return { id, title, duration: 120, album: 'Alb', artist: 'Art' };
}

beforeEach(() => {
  localStorage.clear();
  invoke.mockClear();
});

describe('PlayerService', () => {
  beforeEach(() => {
    localStorage.clear();
    invoke.mockClear();
    listeners.clear();
  });

  it('restores the previous queue without auto-playing', () => {
    localStorage.setItem(
      QUEUE_KEY,
      JSON.stringify({
        queue: [song('a'), song('b')],
        index: 1,
        mode: 'local',
        artist: 'Art',
        order: [0, 1],
      }),
    );

    const player = new PlayerService();

    expect(player.queue().map((s) => s.id)).toEqual(['a', 'b']);
    expect(player.index()).toBe(1);
    expect(player.mode()).toBe('local');
    expect(player.artist()).toBe('Art');
    // Nothing is playing until the user asks for it. The commands allowed at
    // startup are the stored volume (so the first play is not loud) and the
    // desktop mirror of the stored shuffle/repeat (S6.4); no playback command.
    expect(player.current()).toBeNull();
    expect(
      invoke.mock.calls.filter(
        ([command]) => command !== 'set_volume' && command !== 'set_mpris_state',
      ),
    ).toEqual([]);
  });

  it('applies the stored volume to the engine on startup', () => {
    localStorage.setItem('gm.volume', '0.35');

    new PlayerService();

    // The slider shows 0.35 from localStorage; without this the engine stayed
    // at 1.0 until the user moved it, and the first track blasted.
    expect(invoke).toHaveBeenCalledWith('set_volume', { volume: 0.35 });
  });

  it('drops a corrupt stored queue instead of throwing', () => {
    localStorage.setItem(QUEUE_KEY, '{not json');
    const player = new PlayerService();
    expect(player.queue()).toEqual([]);
    expect(localStorage.getItem(QUEUE_KEY)).toBeNull();
  });

  it('persists the queue on play and clears it on stop', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'server');

    const stored = JSON.parse(localStorage.getItem(QUEUE_KEY) ?? '{}');
    expect(stored.queue.map((s: { id: string }) => s.id)).toEqual(['a', 'b']);
    expect(stored.index).toBe(0);
    expect(stored.mode).toBe('server');

    player.stop();
    expect(localStorage.getItem(QUEUE_KEY)).toBeNull();
  });

  it('toggle starts the restored queue at the remembered index', () => {
    localStorage.setItem(
      QUEUE_KEY,
      JSON.stringify({
        queue: [song('a'), song('b')],
        index: 1,
        mode: 'local',
        artist: 'Art',
        order: [0, 1],
      }),
    );
    const player = new PlayerService();
    expect(player.current()).toBeNull();

    player.toggle();

    expect(invoke).toHaveBeenCalledWith('play_local_track', expect.objectContaining({ path: 'b' }));
    expect(player.index()).toBe(1);
  });

  it('keeps the current index coherent when reordering the queue', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b'), song('c')], 1, 'Art', 'server');

    // Moving the playing track follows it to its new position.
    player.moveInQueue(1, 0);
    expect(player.queue().map((s) => s.id)).toEqual(['b', 'a', 'c']);
    expect(player.index()).toBe(0);

    // Moving a track from before the current one to after it shifts the index left.
    const third = new PlayerService();
    third.play([song('a'), song('b'), song('c')], 2, 'Art', 'server');
    third.moveInQueue(0, 2);
    expect(third.queue().map((s) => s.id)).toEqual(['b', 'c', 'a']);
    expect(third.index()).toBe(1);
    expect(third.queue()[third.index()].id).toBe('c');
  });

  it('scrobbles a played server track only after the Subsonic threshold', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'server');
    invoke.mockClear();

    player.posMs.set(30_000);
    player.durationMs.set(120_000);
    player.next();
    // 30s of a 2-minute track is not "played" (no submission scrobble).
    expect(invoke).not.toHaveBeenCalledWith('scrobble_song', {
      id: 'a',
      submission: true,
    });

    // Past half the track: counts as played.
    const again = new PlayerService();
    again.play([song('a'), song('b')], 0, 'Art', 'server');
    invoke.mockClear();
    again.posMs.set(70_000);
    again.durationMs.set(120_000);
    again.next();
    expect(invoke).toHaveBeenCalledWith('scrobble_song', { id: 'a', submission: true });
  });
});

describe('output device lost', () => {
  beforeEach(() => {
    localStorage.clear();
    invoke.mockClear();
    listeners.clear();
  });

  it('relaunches the track on air at the position the engine reported', async () => {
    vi.useFakeTimers();
    try {
      const player = new PlayerService();
      player.play([song('a'), song('b')], 1, 'Art', 'local');
      invoke.mockClear();

      emit('player-output-lost', { song_id: 'b', position_ms: 41_000 });

      // Same source, same track: the local file is reopened...
      expect(invoke).toHaveBeenCalledWith(
        'play_local_track',
        expect.objectContaining({ path: 'b', title: 'b' }),
      );
      // ...and the position is restored once the sink answers.
      await vi.advanceTimersByTimeAsync(400);
      expect(invoke).toHaveBeenCalledWith('seek_to', { posMs: 41_000 });
      expect(player.posMs()).toBe(41_000);
    } finally {
      vi.useRealTimers();
    }
  });

  it('relaunches a server track at the reported position', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 1, 'Art', 'server');
    invoke.mockClear();

    emit('player-output-lost', { song_id: 'b', position_ms: 12_500 });

    // A server stream cannot seek in place: the existing seek command reopens
    // it at the offset (and reopens the dead device on the way in).
    expect(invoke).toHaveBeenCalledWith('seek_song', {
      songId: 'b',
      title: 'b',
      artist: 'Art',
      positionMs: 12_500,
    });
    expect(player.posMs()).toBe(12_500);
  });

  it('does nothing when the queue is empty', () => {
    const player = new PlayerService();
    invoke.mockClear();

    emit('player-output-lost', { song_id: 'a', position_ms: 5_000 });

    expect(invoke).not.toHaveBeenCalled();
    expect(player.current()).toBeNull();
  });

  it('ignores a report for the track that is no longer playing', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 1, 'Art', 'local');
    invoke.mockClear();

    // The engine's report crossed the start of the track on air.
    emit('player-output-lost', { song_id: 'a', position_ms: 30_000 });

    expect(invoke).not.toHaveBeenCalled();
  });

  it('relaunches once for a burst of reports', () => {
    const player = new PlayerService();
    player.play([song('a')], 0, 'Art', 'local');
    invoke.mockClear();

    emit('player-output-lost', { song_id: 'a', position_ms: 10_000 });
    emit('player-output-lost', { song_id: 'a', position_ms: 10_200 });

    expect(invoke.mock.calls.filter(([command]) => command === 'play_local_track')).toHaveLength(1);
  });

  it('shows a failed relaunch in the transport bar error line', async () => {
    const player = new PlayerService();
    player.play([song('a')], 0, 'Art', 'local');
    invoke.mockClear();
    invoke.mockRejectedValueOnce(new Error('audio output unavailable'));

    emit('player-output-lost', { song_id: 'a', position_ms: 7_000 });
    await Promise.resolve();
    await Promise.resolve();

    expect(player.lastError()).toContain('audio output unavailable');
  });
});

describe('nextIndexForCrossfade', () => {
  it('follows the playback order and stops at the end unless repeating', () => {
    expect(nextIndexForCrossfade([0, 1, 2], 0, 'off')).toBe(1);
    expect(nextIndexForCrossfade([0, 1, 2], 2, 'off')).toBe(-1);
    expect(nextIndexForCrossfade([0, 1, 2], 2, 'all')).toBe(0);
    expect(nextIndexForCrossfade([0, 1, 2], 1, 'one')).toBe(1);
    expect(nextIndexForCrossfade([], 0, 'off')).toBe(-1);
    // Shuffle order is respected, not the raw queue order.
    expect(nextIndexForCrossfade([2, 0, 1], 2, 'off')).toBe(0);
  });
});

describe('effectiveReplayGain', () => {
  const song = { replay_gain: -7.5, album_replay_gain: -6.0 };

  it('uses the track gain in track mode and the album gain in album mode', () => {
    expect(effectiveReplayGain(song, 'track', 0)).toBe(-7.5);
    expect(effectiveReplayGain(song, 'album', 0)).toBe(-6);
  });

  it('adds the pre-amp and is disabled in off mode', () => {
    expect(effectiveReplayGain(song, 'track', 2)).toBe(-5.5);
    expect(effectiveReplayGain(song, 'album', -1.5)).toBe(-7.5);
    expect(effectiveReplayGain(song, 'off', 6)).toBeNull();
  });

  it('falls back to the track gain in album mode and ignores missing tags', () => {
    expect(effectiveReplayGain({ replay_gain: -3 }, 'album', 0)).toBe(-3);
    expect(effectiveReplayGain({}, 'track', 0)).toBeNull();
    expect(effectiveReplayGain({}, 'album', 4)).toBeNull();
  });
});

describe('play order helpers', () => {
  it('sorting the queue can be undone back to the queued order', () => {
    localStorage.setItem('gm.shuffle', '0');
    const player = new PlayerService();
    player.play([song('C'), song('A'), song('B')], 0, 'Art', 'local');

    player.sortQueue('title', true);
    expect(player.queue().map((s) => s.title)).toEqual(['C', 'A', 'B']);
    expect(player.index()).toBe(0);

    // "Queue order" restores exactly what the user queued.
    player.sortQueue('queue');
    expect(player.queue().map((s) => s.title)).toEqual(['C', 'A', 'B']);
    expect(player.index()).toBe(0);
  });

  it('sorting by title orders the rest and keeps the current track first', () => {
    localStorage.setItem('gm.shuffle', '0');
    const player = new PlayerService();
    player.play([song('C'), song('B'), song('A')], 1, 'Art', 'local');

    player.sortQueue('title', true);
    expect(player.queue().map((s) => s.title)).toEqual(['B', 'A', 'C']);
    expect(player.index()).toBe(0);
  });

  it('queue edits never reshuffle what the user sees', () => {
    localStorage.setItem('gm.shuffle', '1');
    const player = new PlayerService();
    player.play([song('a'), song('b'), song('c'), song('d'), song('e')], 0, 'Art', 'local');
    const before = player.queue().map((s) => s.id);
    const current = player.current()?.song_id;

    player.enqueue(song('f'));
    expect(player.queue().map((s) => s.id).slice(0, before.length)).toEqual(before);
    expect(player.queue().at(-1)?.id).toBe('f');
    // The track on air did not move, and the queue is still what plays.
    expect(player.current()?.song_id).toBe(current);
    expect(player.order()).toEqual([0, 1, 2, 3, 4, 5]);
  });
});

describe('shuffle reorders the queue itself (S3)', () => {
  /** The identity order is what makes `queue()` the play order. */
  const identity = (length: number) => Array.from({ length }, (_, i) => i);
  /**
   * `shuffleTail` picks `Math.random()` for each swap; pinning it makes the
   * permutation deterministic so the assertions can be exact instead of "some
   * other order". `vi.restoreAllMocks()` in `afterEach` puts it back.
   */
  const fixedRandom = () => vi.spyOn(Math, 'random').mockReturnValue(0);
  afterEach(() => vi.restoreAllMocks());

  it('pressing shuffle reorders the tracks that did not play yet', () => {
    localStorage.setItem('gm.shuffle', '0');
    const player = new PlayerService();
    const ids = ['a', 'b', 'c', 'd', 'e', 'f'];
    player.play(ids.map((id) => song(id)), 2, 'Art', 'local');
    fixedRandom();

    player.toggleShuffle();

    expect(player.shuffle()).toBe(true);
    // The playing track stays where it is; everything after it is reordered.
    expect(player.index()).toBe(2);
    expect(player.queue().slice(0, 3).map((s) => s.id)).toEqual(['a', 'b', 'c']);
    // Deterministic with Math.random pinned at 0: the tail is rotated by one.
    expect(player.queue().slice(3).map((s) => s.id)).not.toEqual(ids.slice(3));
    expect(player.queue().map((s) => s.id).sort()).toEqual([...ids].sort());
    // The list the panel renders is now the play order, not a hidden one.
    expect(player.order()).toEqual(identity(6));
    player.next();
    expect(player.current()?.song_id).toBe(player.queue()[3].id);
  });

  it('turning shuffle off restores the queued order of what is left', () => {
    localStorage.setItem('gm.shuffle', '0');
    const player = new PlayerService();
    const ids = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
    player.play(ids.map((id) => song(id)), 0, 'Art', 'local');

    // Pin the permutation the shuffle will produce, then let it go: playing
    // the two next tracks must see the shuffled order it left behind.
    fixedRandom();
    player.toggleShuffle();
    vi.restoreAllMocks();
    player.next();
    player.next();
    const shuffledRest = player.queue().slice(3).map((s) => s.id);
    const played = player.queue().slice(0, 3).map((s) => s.id);
    // The shuffle picked a different order: the set that is left is not the
    // queued one, `b` still has not played while `d` already did.
    const queuedRest = ids.filter((id) => !played.includes(id));
    expect(shuffledRest).not.toEqual(queuedRest);

    player.toggleShuffle();

    expect(player.shuffle()).toBe(false);
    // What already played keeps its place; the rest returns to queued order.
    expect(player.queue().slice(0, 3).map((s) => s.id)).toEqual(played);
    expect(player.queue().slice(3).map((s) => s.id)).toEqual(queuedRest);
  });

  it('starting a list with shuffle on plays it in the visible order', () => {
    localStorage.setItem('gm.shuffle', '1');
    const player = new PlayerService();
    const ids = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
    fixedRandom();
    player.play(ids.map((id) => song(id)), 0, 'Art', 'local');

    // The track the user picked stays on air, the rest is what the panel lists.
    expect(player.queue()[0].id).toBe('a');
    expect(player.queue().map((s) => s.id)).not.toEqual(ids);
    expect(player.queue().map((s) => s.id).sort()).toEqual([...ids].sort());
    expect(player.order()).toEqual(identity(ids.length));
    player.next();
    expect(player.current()?.song_id).toBe(player.queue()[1].id);
  });

  it('continuing the same queue does not reshuffle it', () => {
    localStorage.setItem('gm.shuffle', '1');
    const player = new PlayerService();
    const ids = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
    fixedRandom();
    player.play(ids.map((id) => song(id)), 0, 'Art', 'local');
    vi.restoreAllMocks();
    const order = player.queue().map((s) => s.id);

    player.next();
    player.next();

    expect(player.queue().map((s) => s.id)).toEqual(order);
  });
});

describe('skip track rules', () => {
  it('counts a manual skip only when the track just started', () => {
    localStorage.setItem('gm.skipAfter', '2');
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();

    player.posMs.set(1_000); // 1s of a 120s track
    player.next();
    expect(invoke).toHaveBeenCalledWith('bump_track_skip', { path: 'a' });

    invoke.mockClear();
    player.posMs.set(100_000); // listened most of it: not a skip
    player.next();
    expect(invoke).not.toHaveBeenCalledWith('bump_track_skip', expect.anything());
  });

  it('does not count skips when the rule is off', () => {
    localStorage.setItem('gm.skipAfter', '0');
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();
    player.posMs.set(500);
    player.next();
    expect(invoke).not.toHaveBeenCalledWith('bump_track_skip', expect.anything());
  });

  it('records a play once the track passed the threshold', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();

    player.posMs.set(10_000);
    player.next();
    expect(invoke).not.toHaveBeenCalledWith('record_play', expect.anything());

    invoke.mockClear();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    player.posMs.set(100_000);
    player.next();
    expect(invoke).toHaveBeenCalledWith(
      'record_play',
      expect.objectContaining({ path: 'a', title: 'a' }),
    );
  });
});

describe('now playing metadata', () => {
  it("shows each track's own artist, not the queue context", () => {
    localStorage.setItem('gm.shuffle', '0');
    const player = new PlayerService();
    const mixed = [
      { id: 'a', title: 'Chasing hearts', artist: 'miwa', duration: 120 },
      { id: 'b', title: 'GOOD LUCK MY WAY', artist: "L'Arc-en-Ciel", duration: 120 },
    ];
    // The caller passes the album/queue artist as context.
    player.play(mixed, 0, 'miwa', 'local');
    expect(player.current()?.artist).toBe('miwa');

    player.next();
    expect(player.current()?.title).toBe('GOOD LUCK MY WAY');
    expect(player.current()?.artist).toBe("L'Arc-en-Ciel");
  });

  it('falls back to the queue artist when a track has none', () => {
    const player = new PlayerService();
    player.play([{ id: 'a', title: 'No artist', duration: 60 }], 0, 'Context', 'local');
    expect(player.current()?.artist).toBe('Context');
  });
});

describe('repeat and next semantics', () => {
  it('manual Next ignores repeat-one (only auto-advance repeats)', () => {
    localStorage.setItem('gm.repeat', 'one');
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();

    player.next(); // explicit Next
    expect(invoke).toHaveBeenCalledWith(
      'play_local_track',
      expect.objectContaining({ path: 'b' }),
    );

    const now = Date.now();
    const clock = vi.spyOn(Date, 'now').mockReturnValue(now);
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();
    clock.mockReturnValue(now + 2_000); // the track actually played
    player.advance(); // track finished
    clock.mockRestore();
    expect(invoke).toHaveBeenCalledWith(
      'play_local_track',
      expect.objectContaining({ path: 'a' }),
    );
  });

  it('the end of the queue stops playback but keeps the queue', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 1, 'Art', 'local');
    invoke.mockClear();

    player.next();

    expect(invoke).toHaveBeenCalledWith('stop_playback');
    expect(player.queue()).toHaveLength(2);
    expect(player.current()).toBeNull();
  });

  it('prev on the first track restarts it instead of clearing the queue', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();

    player.prev();

    expect(player.queue()).toHaveLength(2);
    expect(invoke).not.toHaveBeenCalledWith('stop_playback');
    expect(invoke).toHaveBeenCalledWith(
      'play_local_track',
      expect.objectContaining({ path: 'a' }),
    );
  });
});

describe('manual skip and crossfade', () => {
  /** Commands invoked after clearing the calls of the initial `play`. */
  const commands = () =>
    invoke.mock.calls.map(([command]) => command as string);

  it('skipping by hand fades into the next track, capped at 3 seconds', () => {
    localStorage.setItem('gm.crossfade', '12');
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();

    player.next();

    const fade = invoke.mock.calls.find(([command]) => command === 'crossfade_local');
    expect(fade).toBeDefined();
    expect(fade?.[1]).toMatchObject({ path: 'b', seconds: 3 });
    expect(commands()).not.toContain('play_local_track');
  });

  it('a burst of skips falls back to a hard cut instead of stacking fades', () => {
    localStorage.setItem('gm.crossfade', '4');
    const player = new PlayerService();
    player.play([song('a'), song('b'), song('c')], 0, 'Art', 'local');
    let now = 1_000_000;
    const clock = vi.spyOn(Date, 'now').mockImplementation(() => now);

    player.next();
    expect(commands()).toContain('crossfade_local');

    now += 400; // 0,4 s later: the user is playing with Next
    invoke.mockClear();
    player.next();
    expect(commands()).toContain('play_local_track');
    expect(commands()).not.toContain('crossfade_local');
    clock.mockRestore();
  });

  it('a track that cannot outlive its fade never arms one at birth', () => {
    localStorage.setItem('gm.crossfade', '12');
    listeners.clear();
    // A short interlude (tag duration below the overlap): fading it out from
    // birth is the reported "skip", it was heard for the overlap and gone.
    const interlude = {
      id: 'interlude',
      title: 'Interlude',
      duration: 10,
      album: 'Alb',
      artist: 'Art',
    };
    const player = new PlayerService();
    player.play([interlude, song('b')], 0, 'Art', 'local');
    invoke.mockClear();

    // The very first tick of the just-started track.
    emit('player-position', 500);

    expect(commands()).not.toContain('crossfade_local');
    expect(player.index()).toBe(0);
    expect(player.current()?.song_id).toBe('interlude');
  });

  it('a track started by a crossfade fades out too once the fade handed over', () => {
    vi.useFakeTimers();
    try {
      localStorage.setItem('gm.crossfade', '12');
      listeners.clear();
      const player = new PlayerService();
      player.play([song('a'), song('b'), song('c')], 0, 'Art', 'local');
      invoke.mockClear();

      // 1.5 s before the end of a 120 s track, with 12 s of overlap.
      emit('player-position', 118_500);
      const first = invoke.mock.calls.find(([command]) => command === 'crossfade_local');
      expect(first?.[1]).toMatchObject({ path: 'b' });
      expect(player.index()).toBe(1);

      // The hand-over is playback progress, not a wall-clock timer: the
      // incoming was already on air during the ramp, so its tick at the
      // overlap re-arms the gate (a paused ramp freezes here with it).
      emit('player-position', 12_300);
      invoke.mockClear();

      // b plays out, and its own transition must fade as well.
      emit('player-position', 60_000);
      emit('player-position', 118_500);

      const second = invoke.mock.calls.find(([command]) => command === 'crossfade_local');
      expect(second?.[1]).toMatchObject({ path: 'c' });
    } finally {
      vi.useRealTimers();
    }
  });

  it('prev never fades, and crossfade off keeps the old hard cut', () => {
    localStorage.setItem('gm.crossfade', '4');
    const player = new PlayerService();
    player.play([song('a'), song('b')], 1, 'Art', 'local');
    invoke.mockClear();

    player.prev();
    expect(commands()).toContain('play_local_track');
    expect(commands()).not.toContain('crossfade_local');

    // Crossfade off: Next is the plain cut it always was.
    localStorage.setItem('gm.crossfade', '0');
    const plain = new PlayerService();
    plain.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();
    plain.next();
    expect(commands()).toContain('play_local_track');
    expect(commands()).not.toContain('crossfade_local');
  });
});

describe('playback history and spurious finishes', () => {
  it('prev returns to the track that played before, even with shuffle on', () => {
    localStorage.setItem('gm.shuffle', '1');
    const player = new PlayerService();
    player.play([song('a'), song('b'), song('c')], 0, 'Art', 'local');

    player.next();
    const second = player.index();
    expect(second).not.toBe(0);

    player.prev();
    expect(player.index()).toBe(0);
  });

  it('ignores a finish event that arrives right after a track starts', () => {
    const player = new PlayerService();
    player.play([song('a'), song('b')], 0, 'Art', 'local');
    invoke.mockClear();

    player.advance(); // sink cleared by the new track: spurious finish

    expect(invoke).not.toHaveBeenCalledWith(
      'play_local_track',
      expect.objectContaining({ path: 'b' }),
    );
    expect(player.index()).toBe(0);
  });
});

describe('queue sorting', () => {
  it('sorts the rest of the queue and keeps the playing track first', () => {
    const player = new PlayerService();
    player.play(
      [song('c', 'Charlie'), song('a', 'Alpha'), song('b', 'Bravo')],
      1,
      'Art',
      'local',
    );

    player.sortQueue('title');

    expect(player.queue().map((s) => s.id)).toEqual(['a', 'b', 'c']);
    expect(player.index()).toBe(0);
    expect(player.current()?.song_id).toBe('a');
    expect(player.order()).toEqual([0, 1, 2]);
  });
});

describe('error paths that repeat (T4)', () => {
  it('writes one console line when record_play keeps failing', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    invoke.mockImplementation((command: unknown) =>
      command === 'record_play'
        ? Promise.reject(new Error('stats unreadable'))
        : Promise.resolve(undefined),
    );
    try {
      const player = new PlayerService();
      player.play([song('a'), song('b'), song('c')], 0, 'Art', 'local');

      player.posMs.set(100_000);
      player.next();
      await Promise.resolve();
      await Promise.resolve();

      player.posMs.set(100_000);
      player.next();
      await Promise.resolve();
      await Promise.resolve();

      // Two failing plays reached the backend...
      expect(invoke.mock.calls.filter(([command]) => command === 'record_play')).toHaveLength(2);
      // ...and the console heard about it exactly once.
      expect(error).toHaveBeenCalledTimes(1);
    } finally {
      invoke.mockImplementation(() => Promise.resolve(undefined));
      error.mockRestore();
    }
  });

  it('logs a failed volume restore once, when the service is built', async () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    invoke.mockImplementation((command: unknown) =>
      command === 'set_volume'
        ? Promise.reject(new Error('no output device'))
        : Promise.resolve(undefined),
    );
    try {
      new PlayerService();
      await Promise.resolve();
      await Promise.resolve();

      new PlayerService();
      await Promise.resolve();
      await Promise.resolve();

      expect(invoke.mock.calls.filter(([command]) => command === 'set_volume')).toHaveLength(2);
      expect(error).toHaveBeenCalledTimes(1);
    } finally {
      invoke.mockImplementation(() => Promise.resolve(undefined));
      error.mockRestore();
    }
  });

  describe('mpris-request (desktop control)', () => {
    function started(): PlayerService {
      const player = new PlayerService();
      player.play([song('a'), song('b')], 0, 'Art', 'local');
      invoke.mockClear();
      return player;
    }

    it('pause routes through the same transport the bar uses', async () => {
      const player = started();
      emit('mpris-request', { action: 'pause', value: null });
      expect(invoke).toHaveBeenCalledWith('pause_playback');
      // paused flips in the invoke promise's microtask, like toggle does.
      await Promise.resolve();
      expect(player.paused()).toBe(true);
    });

    it('play resumes a paused track', () => {
      const player = started();
      player.toggle(); // pause
      invoke.mockClear();
      emit('mpris-request', { action: 'play', value: null });
      expect(invoke).toHaveBeenCalledWith('resume_playback');
    });

    it('play starts the restored queue when nothing is loaded', () => {
      // A desk with no window open is the only place the desktop Play button is
      // the way in: a restored queue with no current track has to begin at the
      // remembered index, exactly like the transport bar's toggle does.
      localStorage.setItem(
        QUEUE_KEY,
        JSON.stringify({
          queue: [song('a'), song('b')],
          index: 1,
          mode: 'local',
          artist: 'Art',
          order: [0, 1],
        }),
      );
      const player = new PlayerService();
      expect(player.current()).toBeNull();
      invoke.mockClear();

      emit('mpris-request', { action: 'play', value: null });

      expect(invoke).toHaveBeenCalledWith(
        'play_local_track',
        expect.objectContaining({ path: 'b' }),
      );
      expect(player.index()).toBe(1);
    });

    it('stop clears what is on air', () => {
      const player = started();
      emit('mpris-request', { action: 'stop', value: null });
      expect(invoke).toHaveBeenCalledWith('stop_playback');
      expect(player.current()).toBeNull();
    });

    it('next advances to the following track', () => {
      const player = started();
      emit('mpris-request', { action: 'next', value: null });
      expect(player.current()?.song_id).toBe('b');
    });

    it('previous returns through the history', () => {
      const player = started();
      player.next();
      invoke.mockClear();
      emit('mpris-request', { action: 'previous', value: null });
      expect(player.current()?.song_id).toBe('a');
    });

    it('seek moves by the microsecond offset from the current position', () => {
      const player = started();
      emit('mpris-request', { action: 'seek', value: 30_000_000 });
      expect(invoke).toHaveBeenCalledWith('seek_to', { posMs: 30_000 });
    });

    it('set-position seeks absolutely', () => {
      const player = started();
      emit('mpris-request', { action: 'set-position', value: 45_000_000 });
      expect(invoke).toHaveBeenCalledWith('seek_to', { posMs: 45_000 });
    });

    it('volume routes the plain number to the engine', () => {
      const player = started();
      emit('mpris-request', { action: 'volume', value: 0.4 });
      expect(invoke).toHaveBeenCalledWith('set_volume', { volume: 0.4 });
    });

    it('an unknown action says so once, never twice', () => {
      const error = vi.spyOn(console, 'error').mockImplementation(() => undefined);
      const player = started();
      emit('mpris-request', { action: 'eject', value: null });
      emit('mpris-request', { action: 'eject', value: null });
      expect(error).toHaveBeenCalledTimes(1);
      expect(player.current()?.song_id).toBe('a');
      error.mockRestore();
    });

    it('set-shuffle applies the exact boolean, not a flip', () => {
      const player = started();
      expect(player.shuffle()).toBe(false);

      emit('mpris-request', { action: 'set-shuffle', value: true });
      expect(player.shuffle()).toBe(true);
      expect(invoke).toHaveBeenCalledWith('set_mpris_state', {
        shuffle: true,
        loopStatus: 'None',
      });

      emit('mpris-request', { action: 'set-shuffle', value: false });
      expect(player.shuffle()).toBe(false);
      expect(invoke).toHaveBeenCalledWith('set_mpris_state', {
        shuffle: false,
        loopStatus: 'None',
      });

      // Already there: the desktop's `true` must not toggle it back off.
      invoke.mockClear();
      player.toggleShuffle();
      emit('mpris-request', { action: 'set-shuffle', value: true });
      expect(player.shuffle()).toBe(true);
    });

    it('set-repeat fixes the requested mode instead of cycling it', () => {
      const player = started();
      expect(player.repeat()).toBe('off');

      emit('mpris-request', { action: 'set-repeat', value: 'all' });

      expect(player.repeat()).toBe('all');
      expect(localStorage.getItem('gm.repeat')).toBe('all');
      expect(invoke).toHaveBeenCalledWith('set_mpris_state', {
        shuffle: false,
        loopStatus: 'Playlist',
      });

      // The other direction is a set, not a rotation: 'one' from 'all'.
      emit('mpris-request', { action: 'set-repeat', value: 'one' });
      expect(player.repeat()).toBe('one');
      expect(invoke).toHaveBeenCalledWith('set_mpris_state', {
        shuffle: false,
        loopStatus: 'Track',
      });
    });

    it('toggling shuffle pushes the flipped value to the desktop', () => {
      const player = new PlayerService();

      player.toggleShuffle();

      expect(player.shuffle()).toBe(true);
      expect(invoke).toHaveBeenCalledWith('set_mpris_state', {
        shuffle: true,
        loopStatus: 'None',
      });
    });
  });

  it('mirrors the stored shuffle/repeat to the desktop service at startup', () => {
    localStorage.setItem('gm.shuffle', '1');
    localStorage.setItem('gm.repeat', 'one');

    new PlayerService();

    expect(invoke).toHaveBeenCalledWith('set_mpris_state', {
      shuffle: true,
      loopStatus: 'Track',
    });
  });
});
