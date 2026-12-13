import { Component, ElementRef, computed, effect, inject, signal, viewChild } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { LocalTrack } from '../../api/local';
import { PlayerService } from '../../api/player';
import { Song } from '../../api/subsonic';
import { I18n } from '../../i18n/i18n.service';
import { Icon } from '../../ui/icon.component';
import { UiState } from '../../ui/ui-state';
import { sharedLibraryCache } from '../../api/local-library-cache';

/**
 * MusicBee's "Now Playing Assistant" (Alt+J): search the library and act on
 * tracks without leaving what is playing — play now, play next, or queue.
 */
@Component({
  selector: 'app-assistant',
  imports: [Icon],
  templateUrl: './assistant.component.html',
  styleUrl: './assistant.component.scss',
})
export class Assistant {
  readonly i18n = inject(I18n);
  readonly player = inject(PlayerService);
  readonly ui = inject(UiState);

  readonly query = signal('');
  readonly results = signal<LocalTrack[]>([]);
  readonly loading = signal(false);
  readonly problem = signal<string | null>(null);
  readonly searchBox = viewChild<ElementRef<HTMLInputElement>>('searchBox');

  #library: LocalTrack[] = [];

  readonly filtered = computed(() => {
    const query = this.query().trim().toLowerCase();
    if (!query) {
      return [];
    }
    const terms = query.split(/\s+/);
    return this.results()
      .filter((track) => {
        const haystack = [track.title, track.artist, track.album, track.album_artist, track.genre]
          .filter((part): part is string => !!part)
          .join(' ')
          .toLowerCase();
        return terms.every((term) => haystack.includes(term));
      })
      .slice(0, 40);
  });

  readonly upNext = computed(() => {
    const queue = this.player.queue();
    const index = this.player.index();
    return index >= 0 ? queue.slice(index + 1, index + 9) : queue.slice(0, 8);
  });

  constructor() {
    effect(() => {
      const open = this.ui.assistant();
      if (!open) {
        this.query.set('');
        return;
      }
      void this.#loadLibrary();
      // Focus the search box on the next frame, once the dialog exists.
      setTimeout(() => this.searchBox()?.nativeElement.focus(), 0);
    });
  }

  async #loadLibrary(): Promise<void> {
    if (this.#library.length || this.loading()) {
      return;
    }
    this.loading.set(true);
    this.problem.set(null);
    try {
      this.#library = await sharedLibraryCache().tracks();
      this.results.set(this.#library);
      if (!this.#library.length) {
        this.problem.set(this.i18n.t('assistant.noLibrary'));
      }
    } catch (err) {
      this.problem.set(String(err));
    } finally {
      this.loading.set(false);
    }
  }

  #asSong(track: LocalTrack): Song {
    return {
      id: track.path,
      title: track.title,
      artist: track.artist ?? null,
      album: track.album ?? null,
      genre: track.genre ?? null,
      duration: track.duration,
    };
  }

  playNow(track: LocalTrack): void {
    const songs = this.filtered().map((row) => this.#asSong(row));
    const index = this.filtered().findIndex((row) => row.path === track.path);
    this.player.play(songs, Math.max(0, index), track.artist ?? '', 'local');
    this.close();
  }

  playNextTrack(track: LocalTrack): void {
    this.player.playNext(this.#asSong(track));
  }

  enqueue(track: LocalTrack): void {
    this.player.enqueue(this.#asSong(track));
  }

  playQueued(song: Song): void {
    const index = this.player.queue().findIndex((item) => item.id === song.id);
    if (index >= 0) {
      this.player.play(this.player.queue(), index, this.player.artist(), this.player.mode());
      this.close();
    }
  }

  close(): void {
    this.ui.assistant.set(false);
  }
}
