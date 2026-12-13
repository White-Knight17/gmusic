import { Injectable, effect, inject, signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import { PlayerService } from './player';

/**
 * Genre → equalizer preset. The list is ordered: the first match wins, so
 * specific genres ("j-pop", "jazz") must be checked before broad ones
 * ("pop"). An unmatched genre leaves the current curve alone.
 */
const GENRE_PRESETS: [string, string[]][] = [
  ['jpop', ['j-pop', 'jpop', 'anime', 'anison', 'vocaloid', 'k-pop', 'kpop']],
  ['classical', ['classical', 'orchestral', 'soundtrack', 'score', 'ost', 'instrumental', 'symphonic']],
  ['hiphop', ['hip hop', 'hip-hop', 'hiphop', 'rap', 'trap', 'r&b', 'rnb']],
  ['electronic', ['electronic', 'electro', 'dance', 'edm', 'techno', 'house', 'trance', 'synth', 'chiptune', 'chip tune']],
  ['acoustic', ['acoustic', 'folk', 'country', 'singer/songwriter']],
  ['jazz', ['jazz', 'blues', 'swing', 'bossa']],
  ['rock', ['rock', 'metal', 'punk', 'hardcore', 'grunge', 'alternative']],
  ['pop', ['pop']],
];

/** Pure so the mapping is testable without a player. */
export function matchPreset(genre: string | null | undefined): string | null {
  const value = (genre ?? '').toLowerCase();
  if (!value.trim()) {
    return null;
  }
  for (const [preset, keywords] of GENRE_PRESETS) {
    if (keywords.some((keyword) => value.includes(keyword))) {
      return preset;
    }
  }
  return null;
}

/**
 * Switches the equalizer curve when the playing track's genre changes. The
 * equalizer itself must be enabled for this to do anything audible: turning
 * the EQ on behind the user's back would be a surprise, so we stay quiet.
 */
@Injectable({ providedIn: 'root' })
export class EqAuto {
  readonly #player = inject(PlayerService);
  readonly enabled = signal(localStorage.getItem('gm.eqAuto') === '1');
  #lastPreset = '';

  constructor() {
    effect(() => {
      const song = this.#player.current();
      if (!song || !this.enabled()) {
        return;
      }
      const preset = matchPreset(song.genre);
      if (!preset || preset === this.#lastPreset) {
        return;
      }
      this.#lastPreset = preset;
      void this.apply(preset);
    });
  }

  toggle(on: boolean): void {
    this.enabled.set(on);
    localStorage.setItem('gm.eqAuto', on ? '1' : '0');
    if (!on) {
      // A manual curve is a manual decision: stopping auto does not rewind it.
      this.#lastPreset = '';
    }
  }

  private async apply(preset: string): Promise<void> {
    try {
      const current = await (invoke('get_eq') as Promise<{ enabled: boolean; preamp_db: number; gains_db: number[] }>);
      if (!current.enabled) {
        return;
      }
      const gains = (await (invoke('eq_preset', { name: preset }) as Promise<number[] | null>)) ?? [];
      if (!gains.length) {
        return;
      }
      await invoke('set_eq', { settings: { ...current, gains_db: gains } });
    } catch {
      // Audio device errors here must not surface as player problems.
    }
  }
}
