import { Component, computed, inject, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import type { LocalTrack } from '../../api/local';
import { I18n } from '../../i18n/i18n.service';
import { sharedLibraryCache } from '../../api/local-library-cache';

interface PathStat {
  path: string;
  plays: number;
  last_played: number;
}

interface RecentPlay {
  path: string;
  title: string;
  artist: string;
  at: number;
}

interface StatsSummary {
  total_plays: number;
  tracks: PathStat[];
  recent: RecentPlay[];
}

interface Row {
  key: string;
  name: string;
  detail: string;
  plays: number;
}

/**
 * MusicBee's "Statistics": total plays, most played tracks/artists/albums and
 * the recent history. Everything is joined against the local library so the
 * names come from the files, not from the stored counters.
 */
@Component({
  selector: 'app-statistics-view',
  imports: [],
  templateUrl: './statistics-view.component.html',
  styleUrl: './statistics-view.component.scss',
})
export class StatisticsView {
  readonly i18n = inject(I18n);

  readonly stats = signal<StatsSummary | null>(null);
  readonly library = signal<LocalTrack[]>([]);
  readonly loading = signal(true);
  readonly problem = signal<string | null>(null);
  readonly clearing = signal(false);

  readonly byPath = computed(() => {
    const map = new Map<string, LocalTrack>();
    for (const track of this.library()) {
      map.set(track.path, track);
    }
    return map;
  });

  readonly topTracks = computed<Row[]>(() =>
    (this.stats()?.tracks ?? [])
      .slice(0, 25)
      .map((stat) => {
        const track = this.byPath().get(stat.path);
        return {
          key: stat.path,
          name: track?.title ?? this.#fileName(stat.path),
          detail: [track?.artist, track?.album].filter(Boolean).join(' · '),
          plays: stat.plays,
        };
      }),
  );

  readonly topArtists = computed<Row[]>(() => this.#aggregate((track) => track?.artist ?? ''));

  readonly topAlbums = computed<Row[]>(() => this.#aggregate((track) => track?.album ?? ''));

  readonly recent = computed(() => (this.stats()?.recent ?? []).slice(0, 40));

  readonly uniqueTracks = computed(() => this.stats()?.tracks.length ?? 0);

  constructor() {
    void this.load();
  }

  async load(): Promise<void> {
    this.loading.set(true);
    this.problem.set(null);
    try {
      const [stats, library] = await Promise.all([
        invoke('play_statistics') as Promise<StatsSummary>,
        sharedLibraryCache().tracks().catch(() => []),
      ]);
      this.stats.set(stats);
      this.library.set(library);
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.loading.set(false);
    }
  }

  async clear(): Promise<void> {
    if (this.clearing()) {
      return;
    }
    this.clearing.set(true);
    try {
      await (invoke('clear_statistics') as Promise<void>);
      await this.load();
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.clearing.set(false);
    }
  }

  fmtDate(ms: number): string {
    if (!ms) {
      return '';
    }
    return new Date(ms).toLocaleDateString(this.i18n.lang(), {
      day: '2-digit',
      month: 'short',
      year: 'numeric',
    });
  }

  #aggregate(pick: (track: LocalTrack | undefined) => string): Row[] {
    const totals = new Map<string, number>();
    for (const stat of this.stats()?.tracks ?? []) {
      const name = pick(this.byPath().get(stat.path)).trim();
      if (!name) {
        continue;
      }
      totals.set(name, (totals.get(name) ?? 0) + stat.plays);
    }
    return [...totals.entries()]
      .map(([name, plays]) => ({ key: name, name, detail: '', plays }))
      .sort((a, b) => b.plays - a.plays)
      .slice(0, 15);
  }

  #fileName(path: string): string {
    const base = path.split('/').pop() ?? path;
    return base.replace(/\.[^.]+$/, '');
  }
}
