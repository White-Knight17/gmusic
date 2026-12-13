import { signal } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import type { ReplayGainMode } from './player';
import type { DjSelection } from './autodj';

const read = (key: string, fallback: string): string => localStorage.getItem(key) ?? fallback;
const num = (key: string, fallback: number): number => {
  const raw = localStorage.getItem(key);
  const value = raw === null ? NaN : Number(raw);
  return Number.isFinite(value) ? value : fallback;
};
const clamp = (value: number, min: number, max: number): number =>
  Math.max(min, Math.min(max, value));

/**
 * Exclusive (bit-perfect) mode, as chosen in Preferences → Audio.
 *
 * `config.json` is the engine's truth; this mirror exists so every view agrees
 * with it (the volume stage is gone while the mode is on) even before the
 * preferences page has been opened.
 */
const EXCLUSIVE_KEY = 'gm.exclusive';
export const exclusiveSelected = (): boolean => localStorage.getItem(EXCLUSIVE_KEY) === '1';
export const mirrorExclusive = (on: boolean): void =>
  localStorage.setItem(EXCLUSIVE_KEY, on ? '1' : '0');

/**
 * Every playback preference the app persists, in one place.
 *
 * The player exposes them by reference (`readonly autoDj = this.#settings.autoDj`)
 * so views keep calling `player.autoDj()`; the storage rules live here.
 */
export class PlaybackSettings {
  readonly volume = signal<number>(num('gm.volume', 0.8));

  /** MusicBee playback modes. */
  readonly shuffle = signal(read('gm.shuffle', '0') === '1');
  readonly repeat = signal<'off' | 'all' | 'one'>(
    (read('gm.repeat', 'off') as 'off' | 'all' | 'one') || 'off',
  );

  /** ReplayGain. */
  readonly rgMode = signal<ReplayGainMode>((read('gm.rgMode', 'track') as ReplayGainMode) || 'track');
  readonly rgPreamp = signal<number>(num('gm.rgPreamp', 0));

  readonly crossfadeSecs = signal<number>(clamp(num('gm.crossfade', 0), 0, 12));

  /**
   * The transport's seek bar shape (S1, Apariencia): the playing track's
   * envelope, or the plain gradient bar it was before. Only the transport is
   * affected — the DJ platters always show their wave, that is their job.
   */
  readonly waveBar = signal(read('gm.waveBar', '1') !== '0');

  /** Exclusive (bit-perfect) output (S10). */
  readonly exclusive = signal(exclusiveSelected());

  /** Auto-DJ. */
  readonly autoDj = signal(read('gm.autoDj', '0') === '1');
  /** Gap before the same artist can repeat (MusicBee default: 0). */
  readonly autoDjSeparation = signal<number>(clamp(num('gm.autoDjSep', 0), 0, 20));
  readonly autoDjSelection = signal<DjSelection>(
    (read('gm.autoDjSel', 'random-track') as DjSelection) || 'random-track',
  );
  /** -100 = different artist, +100 = same artist. */
  readonly autoDjMix = signal<number>(clamp(num('gm.autoDjMix', 0), -100, 100));
  readonly autoDjInitial = signal<number>(clamp(num('gm.autoDjInitial', 15), 1, 100));
  readonly autoDjMaintain = signal<number>(clamp(num('gm.autoDjMaint', 5), 0, 50));

  /** Skip Track rules. */
  readonly skipShortSecs = signal<number>(clamp(num('gm.skipShort', 0), 0, 600));
  readonly skipAfterSkips = signal<number>(clamp(num('gm.skipAfter', 0), 0, 20));

  /** Auto-Shutdown. */
  readonly shutdownMode = signal<'off' | 'stop' | 'quit'>(
    (read('gm.shutdownMode', 'off') as 'off' | 'stop' | 'quit') || 'off',
  );
  readonly shutdownMinutes = signal<number>(clamp(num('gm.shutdownMinutes', 0), 0, 600));

  /**
   * The ★ threshold behind the library's "Mejor valorados" browser pane (S2).
   * A preference, not view state: the pane's label and its filter read the
   * same number no matter which view is on screen.
   */
  readonly topRatedStars = signal<number>(clamp(num('gm.topRatedStars', 4), 1, 5));

  setVolume(value: number): void {
    // S10b: exclusive mode has no software volume stage. The engine pins it at
    // 1.0; this keeps the views from showing a level that no longer applies.
    const volume = exclusiveSelected() ? 1 : clamp(value, 0, 1);
    this.volume.set(volume);
    localStorage.setItem('gm.volume', String(volume));
  }

  /** Turning exclusive on takes the software volume out of the path. */
  setExclusive(on: boolean): void {
    mirrorExclusive(on);
    this.exclusive.set(on);
    if (on) {
      this.setVolume(1);
    }
  }

  setShuffle(value: boolean): void {
    this.shuffle.set(value);
    localStorage.setItem('gm.shuffle', value ? '1' : '0');
  }

  setRepeat(mode: 'off' | 'all' | 'one'): void {
    this.repeat.set(mode);
    localStorage.setItem('gm.repeat', mode);
  }

  setReplayGainMode(mode: ReplayGainMode): void {
    this.rgMode.set(mode);
    localStorage.setItem('gm.rgMode', mode);
  }

  setReplayGainPreamp(db: number): void {
    const value = clamp(Math.round(db * 10) / 10, -12, 12);
    this.rgPreamp.set(value);
    localStorage.setItem('gm.rgPreamp', String(value));
  }

  setCrossfade(seconds: number): void {
    const value = clamp(Math.round(seconds), 0, 12);
    this.crossfadeSecs.set(value);
    localStorage.setItem('gm.crossfade', String(value));
  }

  setWaveBar(on: boolean): void {
    this.waveBar.set(on);
    localStorage.setItem('gm.waveBar', on ? '1' : '0');
  }

  setTopRatedStars(value: number): void {
    const stars = clamp(Math.round(value), 1, 5);
    this.topRatedStars.set(stars);
    localStorage.setItem('gm.topRatedStars', String(stars));
  }

  setAutoDj(value: boolean): void {
    this.autoDj.set(value);
    localStorage.setItem('gm.autoDj', value ? '1' : '0');
  }

  setAutoDjSeparation(value: number): void {
    const separation = clamp(Math.round(value), 0, 20);
    this.autoDjSeparation.set(separation);
    localStorage.setItem('gm.autoDjSep', String(separation));
  }

  setAutoDjSelection(selection: DjSelection): void {
    this.autoDjSelection.set(selection);
    localStorage.setItem('gm.autoDjSel', selection);
  }

  setAutoDjMix(value: number): void {
    const mix = clamp(Math.round(value), -100, 100);
    this.autoDjMix.set(mix);
    localStorage.setItem('gm.autoDjMix', String(mix));
  }

  setAutoDjInitial(value: number): void {
    const size = clamp(Math.round(value), 1, 100);
    this.autoDjInitial.set(size);
    localStorage.setItem('gm.autoDjInitial', String(size));
  }

  setAutoDjMaintain(value: number): void {
    const keep = clamp(Math.round(value), 0, 50);
    this.autoDjMaintain.set(keep);
    localStorage.setItem('gm.autoDjMaint', String(keep));
  }

  setSkipShortSecs(value: number): void {
    const secs = clamp(Math.round(value), 0, 600);
    this.skipShortSecs.set(secs);
    localStorage.setItem('gm.skipShort', String(secs));
  }

  setSkipAfterSkips(value: number): void {
    const limit = clamp(Math.round(value), 0, 20);
    this.skipAfterSkips.set(limit);
    localStorage.setItem('gm.skipAfter', String(limit));
  }

  setShutdownMode(mode: 'off' | 'stop' | 'quit'): void {
    this.shutdownMode.set(mode);
    localStorage.setItem('gm.shutdownMode', mode);
  }

  setShutdownMinutes(value: number): void {
    const minutes = clamp(Math.round(value), 0, 600);
    this.shutdownMinutes.set(minutes);
    localStorage.setItem('gm.shutdownMinutes', String(minutes));
  }
}

/**
 * Audio output (S9a: shared transport, the file's own sample rate).
 *
 * The device and the sample-rate choice live in `config.json` because the
 * engine reads them at startup, before any view exists; these calls are the
 * only way the preferences page reaches them.
 */

/** One output device the engine can open (no stream is opened to list them). */
export interface AudioDeviceInfo {
  name: string;
  is_default: boolean;
  sample_rate: number;
  channels: number;
  /** The `hw:` PCM exclusive mode would open for this device (S10c). */
  exclusive_pcm: string | null;
}

/** The open stream: what it runs at, and the rate it was asked for. */
export interface StreamFormat {
  device: string;
  sample_rate: number;
  channels: number;
  /** The file's rate when the device advertised it; `null` = device default. */
  requested_rate: number | null;
  /** True only while a hardware `hw:` stream is open (bit-perfect). */
  exclusive: boolean;
  /** The depth the file declares; `null` in shared mode (nothing to claim). */
  bit_depth: number | null;
  /** The ALSA PCM that was actually opened; exclusive only. */
  pcm: string | null;
  /** Channels of the track on air, as the file declares them (S11d). */
  source_channels: number | null;
  /** Layout name for those channels: `5.1`, `stereo`, … */
  source_layout: string | null;
  /** What the engine does with them (S11a/b). */
  mixing: 'direct' | 'downmix' | null;
  /** AC-3/DTS passthrough state of a coded track (S11c). */
  passthrough: { codec: string; active: boolean } | null;
}

export interface AudioOutputSettings {
  device: string | null;
  native_rate: boolean;
  /** Exclusive (bit-perfect) hardware output (S10). */
  exclusive: boolean;
}

export const listAudioDevices = (): Promise<AudioDeviceInfo[]> =>
  invoke('list_audio_devices') as Promise<AudioDeviceInfo[]>;

export const audioStatus = (): Promise<StreamFormat> =>
  invoke('audio_status') as Promise<StreamFormat>;

export const audioOutputSettings = (): Promise<AudioOutputSettings> =>
  invoke('audio_output_settings') as Promise<AudioOutputSettings>;

/** Persist the choice; `false` means it only applies to this session. */
export const setAudioOutput = (
  device: string | null,
  nativeRate: boolean,
  exclusive: boolean,
): Promise<boolean> =>
  invoke('set_audio_output', { device, nativeRate, exclusive }) as Promise<boolean>;

/**
 * How the webview paints (T8: Apariencia → Pintado).
 *
 * The choice lives in `config.json` and not in the webview: WebKit reads its
 * renderer flags before the window exists, so a change applies at the next
 * start and the page can only report what ran.
 */
export type RendererPreference = 'automatic' | 'gpu' | 'software';

/** What the machine looks like and what is painting this process. */
export interface RendererStatus {
  /** What is stored: the mode the next start will use. */
  preference: RendererPreference;
  /** What this process decided at startup. */
  active: 'fast' | 'cpu' | 'safe';
  /** `true` when the stored preference and the running mode disagree. */
  restart_required: boolean;
  /** Boot GPU vendor id (`0x10de`, `0x1002`, `0x8086`). */
  vendor_id: string | null;
  /** The NVIDIA proprietary module, when it is the loaded driver. */
  proprietary: boolean;
  driver_version: string | null;
  /** The `GM_RENDERER` value, when the environment overrides the choice. */
  forced: string | null;
}

export const rendererStatus = (): Promise<RendererStatus | null> =>
  invoke('renderer_status') as Promise<RendererStatus | null>;

/** `false` when there is no `config.json` yet to store the choice in. */
export const setRendererPreference = (preference: RendererPreference): Promise<boolean> =>
  invoke('set_renderer_preference', { preference }) as Promise<boolean>;

/** The renderer flags are read once at startup: this is what applies them. */
export const restartApp = (): Promise<void> => invoke('restart_app') as Promise<void>;
