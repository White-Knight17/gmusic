import { Component, HostListener, computed, effect, inject, resource, signal } from '@angular/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import { formatGroups, loadGroups, parseGroups, saveGroups as saveGroupsText } from '../../api/tag-hierarchy';
import { readSyncTemplate, writeSyncTemplate } from '../../api/sync-settings';
import { Router } from '@angular/router';
import { invoke } from '@tauri-apps/api/core';
import { LocalApi } from '../../api/local';
import { PlayerService } from '../../api/player';
import { ThemeService } from '../../theme/theme.service';
import { I18n } from '../../i18n/i18n.service';
import { EqAuto } from '../../api/eq-auto';
import { AppUpdates, downloadPercent } from '../../api/updates';
import { WhatsNew } from '../../api/whats-new';
import { LocalLibrary } from '../../api/local-library';
import { PrefSection, UiState } from '../../ui/ui-state';
import { HotkeyAction, Hotkeys, HOTKEY_ACTIONS, comboFromEvent } from '../../ui/hotkeys';
import { Icon } from '../../ui/icon.component';
import { modernKey } from '../../api/storage-migration';
import {
  audioOutputSettings,
  audioStatus,
  exclusiveSelected,
  listAudioDevices,
  mirrorExclusive,
  rendererStatus,
  restartApp,
  setAudioOutput,
  setRendererPreference,
  type AudioDeviceInfo,
  type AudioOutputSettings,
  type RendererPreference,
  type RendererStatus,
  type StreamFormat,
} from '../../api/playback-settings';

/** 44100 → "44.1", 48000 → "48" (rates are the honest part of the status line). */
function khz(hz: number): string {
  return hz % 1000 === 0 ? String(hz / 1000) : (hz / 1000).toFixed(1);
}

interface MoveOp {
  from: string;
  to: string;
}

interface OrganizePlan {
  moves: MoveOp[];
  skipped: string[];
}

export interface EqSettings {
  enabled: boolean;
  preamp_db: number;
  gains_db: number[];
}

export interface ProfileSummary {
  id: string;
  name: string;
  server_url: string;
  user: string;
  active: boolean;
}

export interface SystemStatus {
  version: string;
  server_url: string | null;
  server_user: string | null;
  local_folder: string | null;
  ffmpeg_available: boolean;
}

@Component({
  selector: 'app-settings-view',
  imports: [Icon],
  templateUrl: './settings-view.component.html',
  styleUrl: './settings-view.component.scss',
})
export class SettingsView {
  readonly #router = inject(Router);
  readonly #local = inject(LocalApi);
  /** Last failed action, shown under the page title. */
  readonly problem = signal<string | null>(null);
  readonly player = inject(PlayerService);
  readonly themeService = inject(ThemeService);
  readonly i18n = inject(I18n);
  readonly #ui = inject(UiState);
  readonly hotkeys = inject(Hotkeys);

  /** MusicBee-style preferences categories (left rail). */
  readonly categories = [
    { id: 'general' as const, key: 'prefs.general' },
    { id: 'player' as const, key: 'prefs.player' },
    { id: 'hotkeys' as const, key: 'prefs.hotkeys' },
    { id: 'audio' as const, key: 'prefs.audio' },
    { id: 'library' as const, key: 'prefs.library' },
    { id: 'internet' as const, key: 'prefs.internet' },
    { id: 'appearance' as const, key: 'prefs.appearance' },
  ];
  /** The dialog opens on the category the caller asked for. */
  // Reopening must land where the user left it: the stored section wins
  // over the shared signal (which the Ctrl+O dialog may have left elsewhere).
  readonly section = signal<PrefSection>(this.#restoredSection());

  #restoredSection(): PrefSection {
    const stored = localStorage.getItem('gm.prefsSection') as PrefSection | null;
    return this.#ui.isPrefSection(stored) ? stored : this.#ui.prefsSection();
  }

  setSection(id: PrefSection): void {
    this.section.set(id);
    localStorage.setItem('gm.prefsSection', id);
    if (id === 'audio') {
      // The stream changes when a track starts: re-read it when the page opens.
      void this.refreshAudioStatus();
    }
  }

  readonly status = resource({
    loader: () => invoke('system_status') as Promise<SystemStatus>,
  });

  readonly scrobbling = signal(localStorage.getItem('gm.scrobbling') !== '0');

  /** Look up missing album covers online (cached) — Library preferences. */
  readonly autoCovers = signal(localStorage.getItem('gm.autoCovers') !== '0');

  /** Hotkeys page: which action is waiting for a key press. */
  readonly hotkeyActions = HOTKEY_ACTIONS;

  capture(action: HotkeyAction): void {
    this.hotkeys.startCapture(action);
  }

  /** Reads the next key press while capturing (Esc cancels). */
  @HostListener('document:keydown', ['$event'])
  onCaptureKey(event: KeyboardEvent): void {
    if (!this.hotkeys.capturing()) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (event.key === 'Escape') {
      this.hotkeys.cancelCapture();
      return;
    }
    const combo = comboFromEvent(event);
    if (!combo) {
      return;
    }
    this.hotkeys.finishCapture(combo);
  }

  resetHotkey(action: HotkeyAction): void {
    this.hotkeys.reset(action);
  }

  resetAllHotkeys(): void {
    this.hotkeys.reset();
  }

  /** SoundCloud is opt-in: the id is write-only from the UI's point of view. */
  readonly soundcloudConfigured = signal(false);
  readonly soundcloudInput = signal('');
  readonly soundcloudNote = signal<string | null>(null);

  /** Genre hierarchy editor (MusicBee "Tag Hierarchy"). */
  readonly genreHierarchy = signal(formatGroups(loadGroups()));
  readonly hierarchyNote = signal<string | null>(null);

  saveHierarchy(): void {
    const groups = parseGroups(this.genreHierarchy());
    saveGroupsText(groups);
    this.#ui.bumpGenreGroups();
    this.hierarchyNote.set(this.i18n.t('hierarchy.saved'));
  }

  /** Device sync: copy the library into a mounted folder. */
  readonly syncTemplate = signal(readSyncTemplate());
  readonly syncBusy = signal(false);
  readonly syncNote = signal<string | null>(null);

  setSyncTemplate(value: string): void {
    this.syncTemplate.set(value);
    writeSyncTemplate(value);
  }

  async pushToDevice(): Promise<void> {
    if (this.syncBusy()) {
      return;
    }
    const destination = await open({
      directory: true,
      multiple: false,
      title: this.i18n.t('sync.pickFolder'),
    }).catch((err) => {
      // Dismissing the dialog resolves null; a rejection is the plugin failing.
      this.syncNote.set(String(err));
      return null;
    });
    if (!destination || typeof destination !== 'string') {
      return;
    }
    this.syncBusy.set(true);
    this.syncNote.set(null);
    try {
      const plan = (await (invoke('plan_device_sync', {
        destination,
        template: this.syncTemplate(),
      }) as Promise<{ copies: unknown[]; skipped: number; total_bytes: number }>));
      if (!plan.copies.length) {
        this.syncNote.set(this.i18n.t('sync.upToDate', { skipped: plan.skipped }));
        return;
      }
      if (!window.confirm(this.i18n.t('sync.confirm', { count: plan.copies.length }))) {
        return;
      }
      const [copied, errors] = (await (invoke('apply_device_sync', {
        copies: plan.copies,
      }) as Promise<[number, string[]]>));
      this.syncNote.set(
        this.i18n.t('sync.done', {
          copied,
          skipped: plan.skipped,
          failed: errors.length,
        }),
      );
    } catch (err) {
      this.syncNote.set(String(err));
    } finally {
      this.syncBusy.set(false);
    }
  }

  /** Backup / restore of the app state (credentials excluded). */
  readonly backupNote = signal<string | null>(null);
  readonly backupBusy = signal(false);

  /** `gm.*` entries of localStorage, which the backend cannot see. */
  #settingsSnapshot(): Record<string, string> {
    const out: Record<string, string> = {};
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (key?.startsWith('gm.')) {
        out[key] = localStorage.getItem(key) ?? '';
      }
    }
    return out;
  }

  async backup(): Promise<void> {
    if (this.backupBusy()) {
      return;
    }
    const destination = await save({
      title: this.i18n.t('backup.saveTitle'),
      defaultPath: 'g-music-backup.json',
      filters: [{ name: 'JSON', extensions: ['json'] }],
    }).catch((err) => {
      this.backupNote.set(String(err));
      return null;
    });
    if (!destination) {
      return;
    }
    this.backupBusy.set(true);
    this.backupNote.set(null);
    try {
      const written = (await (invoke('backup_write', {
        destination,
        settings: this.#settingsSnapshot(),
      }) as Promise<string>));
      this.backupNote.set(`${this.i18n.t('backup.saved')} ${written}`);
    } catch (err) {
      this.backupNote.set(String(err));
    } finally {
      this.backupBusy.set(false);
    }
  }

  async restore(): Promise<void> {
    if (this.backupBusy()) {
      return;
    }
    const source = await open({
      title: this.i18n.t('backup.openTitle'),
      multiple: false,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    }).catch((err) => {
      this.backupNote.set(String(err));
      return null;
    });
    if (!source || typeof source !== 'string') {
      return;
    }
    if (!window.confirm(this.i18n.t('backup.confirm'))) {
      return;
    }
    this.backupBusy.set(true);
    this.backupNote.set(null);
    try {
      const [written, settings, stars] = (await (invoke('backup_restore', { source }) as Promise<
        [number, Record<string, string>, number]
      >));
      for (const [key, value] of Object.entries(settings)) {
        // A bundle from 1.x still carries `mbb.` keys: translate them.
        localStorage.setItem(modernKey(key), value);
      }
      this.backupNote.set(this.i18n.t('backup.restored', { count: written, stars }));
    } catch (err) {
      this.backupNote.set(String(err));
    } finally {
      this.backupBusy.set(false);
    }
  }

  /**
   * Auto-DJ rules, in Preferences where MusicBee keeps them: the queue DJ and
   * the DJ view's pilot read these same values (`player.autoDj*`), so this card
   * is the one place they are set. Starting and stopping lives in Controles.
   */
  readonly randomMode = computed(() =>
    ['random-track', 'random-album', 'random-artist'].includes(this.player.autoDjSelection()),
  );

  /** The "random - select by" dropdown only toggles the granularity. */
  setRandomKind(value: string): void {
    this.player.setAutoDjSelection(value as 'random-track' | 'random-album' | 'random-artist');
  }

  /** Saved server profiles (no passwords cross the IPC boundary). */
  readonly profiles = signal<ProfileSummary[]>([]);

  /** 10-band equalizer (Rust: eq.rs, persisted to eq.json). */
  readonly eq = signal<EqSettings | null>(null);
  readonly eqAuto = inject(EqAuto);
  /** Startup release check: one anonymous request per run, on by default. */
  readonly updates = inject(AppUpdates);
  readonly whatsNew = inject(WhatsNew);
  readonly library = inject(LocalLibrary);
  readonly eqBands = signal<number[]>([]);
  readonly eqPresets = signal<string[]>([]);
  /** Last preset applied, so the select shows it instead of a wall of chips. */
  // The gains live in eq.json; the label survives reopens here, so the
  // select shows the preset that is active instead of the placeholder.
  readonly eqPreset = signal(localStorage.getItem('gm.eqPreset') ?? '');

  constructor() {
    this.loadProfiles();
    this.loadEq();
    this.loadAudioDevices();
    void this.refreshSoundcloud();
    void this.refreshPaint();
    // The channel status belongs to the track that is playing, so it is
    // refreshed whenever the track changes (S11d).
    effect(() => {
      this.player.current();
      void this.refreshAudioStatus();
    });
  }

  /**
   * "Buscar actualizaciones" (About card): the manual path of the shipped
   * updater. It answers — up to date, a newer release, or the failure — where
   * the startup check stays silent.
   */
  checkUpdates(): void {
    void this.updates.checkNow();
  }

  /**
   * "Ver novedades" (About card): reopens the running version's changelog
   * section, whether or not it was acknowledged before (S2).
   */
  showWhatsNew(): void {
    void this.whatsNew.show();
  }

  /** Whole percentage of the download, or null while the size is unknown. */
  updatePercent(): number | null {
    return downloadPercent(this.updates.progress());
  }

  installUpdate(): void {
    void this.updates.install();
  }

  copyUpdateCommand(): void {
    void this.updates.copyCommand();
  }

  /** Audio output (Rust: player/mod.rs; device + rate live in config.json). */
  readonly audioDevices = signal<AudioDeviceInfo[]>([]);
  readonly audioOutput = signal<AudioOutputSettings>({
    device: null,
    native_rate: true,
    exclusive: exclusiveSelected(),
  });
  readonly audioFormat = signal<StreamFormat | null>(null);
  readonly audioNote = signal<string | null>(null);
  /** The "back to shared mode" offer is dismissed once the user takes it. */
  readonly #exclusiveDismissed = signal(false);

  /** App volume, as the transport bar sees it. */
  readonly volumePercent = computed(() => Math.round(this.player.volume() * 100));

  /** The `hw:` PCM exclusive mode would open for the selected device (S10c). */
  readonly exclusivePcm = computed(() => {
    const devices = this.audioDevices();
    const selected = this.audioOutput().device;
    const chosen =
      devices.find((device) => device.name === selected) ??
      devices.find((device) => device.is_default) ??
      devices[0];
    return chosen?.exclusive_pcm ?? null;
  });

  /**
   * The last exclusive failure, in the user's language, with the device named.
   * The engine's own message (English, with ALSA's errno text) stays available
   * for detail; the page offers the way back to shared mode (S10c).
   */
  readonly exclusiveFailure = computed(() => {
    if (this.#exclusiveDismissed()) {
      return null;
    }
    const error = this.player.lastError();
    if (!error || !error.includes('exclusive mode')) {
      return null;
    }
    const pcm = /hw:CARD=[^\s]+/.exec(error)?.[0] ?? this.exclusivePcm() ?? 'hw:';
    if (error.includes('busy')) {
      return this.i18n.t('audio.exclusiveBusy', { pcm });
    }
    return this.i18n.t('audio.exclusiveFailed', { error });
  });

  /** Exclusive stream: device · rate · depth · no conversion (S10d). */
  readonly audioStatusLine = computed(() => {
    const format = this.audioFormat();
    if (!format) {
      return null;
    }
    if (format.exclusive) {
      return this.i18n.t('audio.exclusiveStatus', {
        device: format.pcm ?? format.device,
        rate: khz(format.sample_rate),
        depth: format.bit_depth ?? 0,
      });
    }
    const line = this.i18n.t('audio.status', {
      device: format.device,
      rate: khz(format.sample_rate),
      channels: format.channels,
    });
    if (format.requested_rate === null) {
      return `${line} · ${this.i18n.t('audio.deviceDefault')}`;
    }
    const asked = this.i18n.t('audio.asked', { rate: khz(format.requested_rate) });
    const verdict = this.i18n.t(
      format.requested_rate === format.sample_rate ? 'audio.native' : 'audio.resampled',
    );
    return `${line} · ${asked} · ${verdict}`;
  });

  /**
   * S11d: what the file on air is and what the engine does with it. A 5.1 file
   * says `5.1 · 6 canales directos` or `5.1 · downmix a estéreo`, and an
   * AC-3/DTS track says whether the bitstream really goes to the receiver.
   */
  readonly trackChannelsLine = computed(() => {
    const format = this.audioFormat();
    const channels = format?.source_channels;
    if (!format || !channels) {
      return null;
    }
    // `direct` names the channel count the engine really sends: a 5.1 file on a
    // 6-channel device is six, and a downmix always lands on the device's two.
    const action =
      format.mixing === 'downmix'
        ? this.i18n.t('audio.downmix')
        : this.i18n.t('audio.directChannels', { channels: String(format.channels) });
    return `${format.source_layout ?? channels} · ${action}`;
  });

  /** S11c: passthrough is claimed only while it is really happening. */
  readonly passthroughLine = computed(() => {
    const state = this.audioFormat()?.passthrough;
    if (!state) {
      return null;
    }
    return this.i18n.t(
      state.active ? 'audio.passthroughActive' : 'audio.passthroughRefused',
      { codec: state.codec.toUpperCase() },
    );
  });

  /** The stored device is gone: playback fell back to the system default. */
  readonly audioMissingLine = computed(() => {
    const saved = this.audioOutput().device;
    const devices = this.audioDevices();
    if (!saved || !devices.length || devices.some((device) => device.name === saved)) {
      return null;
    }
    return this.i18n.t('audio.missingDevice', {
      device: this.audioFormat()?.device ?? '',
    });
  });

  async loadAudioDevices(): Promise<void> {
    try {
      const [devices, settings] = await Promise.all([listAudioDevices(), audioOutputSettings()]);
      // The IPC can answer null (a fresh install with no config.json yet, or an
      // older backend): the page must survive it, not throw inside its own
      // template. This is what broke Preferences → Player in the e2e.
      this.audioDevices.set(devices ?? []);
      const next = settings ?? {
        device: null,
        native_rate: true,
        exclusive: exclusiveSelected(),
      };
      this.audioOutput.set(next);
      // The engine is the truth; keep the views' mirror in step with it.
      mirrorExclusive(next.exclusive);
    } catch {
      // No audio backend: the card shows its empty state, the page still works.
      this.audioDevices.set([]);
    }
    await this.refreshAudioStatus();
  }

  async refreshAudioStatus(): Promise<void> {
    try {
      this.audioFormat.set(await audioStatus());
    } catch {
      this.audioFormat.set(null);
    }
  }

  deviceLabel(device: AudioDeviceInfo): string {
    return this.i18n.t('audio.deviceOption', {
      name: device.name,
      rate: khz(device.sample_rate),
      channels: device.channels,
    });
  }

  pickAudioDevice(name: string): void {
    void this.saveAudioOutput(
      name || null,
      this.audioOutput().native_rate,
      this.audioOutput().exclusive,
    );
  }

  toggleNativeRate(follow: boolean): void {
    void this.saveAudioOutput(this.audioOutput().device, follow, this.audioOutput().exclusive);
  }

  /** S10b: turning exclusive on takes the software volume out of the path. */
  toggleExclusive(exclusive: boolean): void {
    if (exclusive) {
      this.#exclusiveDismissed.set(false);
      // Mirror the engine's pinned 1.0 so the slider shows what is playing.
      this.player.setVolume(1);
    }
    void this.saveAudioOutput(
      this.audioOutput().device,
      this.audioOutput().native_rate,
      exclusive,
    );
  }

  /** S10c: the offered way back when a hardware device cannot be taken. */
  backToShared(): void {
    this.#exclusiveDismissed.set(true);
    void this.saveAudioOutput(this.audioOutput().device, this.audioOutput().native_rate, false);
  }

  /** The engine pins the volume in exclusive mode; this is the same rule here. */
  setVolume(volume: number): void {
    this.player.setVolume(this.audioOutput().exclusive ? 1 : volume);
  }

  /** Store the choice; the engine applies it from the next track on. */
  private async saveAudioOutput(
    device: string | null,
    nativeRate: boolean,
    exclusive: boolean,
  ): Promise<void> {
    this.audioOutput.set({ device, native_rate: nativeRate, exclusive });
    mirrorExclusive(exclusive);
    this.audioNote.set(null);
    try {
      const persisted = await setAudioOutput(device, nativeRate, exclusive);
      this.audioNote.set(this.i18n.t(persisted ? 'audio.appliesLater' : 'audio.notPersisted'));
    } catch (err) {
      this.audioNote.set(String(err));
    }
    await this.refreshAudioStatus();
  }

  async refreshSoundcloud(): Promise<void> {
    try {
      this.soundcloudConfigured.set(
        await (invoke('soundcloud_client_id') as Promise<boolean>),
      );
    } catch {
      this.soundcloudConfigured.set(false);
    }
  }

  async saveSoundcloud(): Promise<void> {
    this.soundcloudNote.set(null);
    try {
      const configured = await (invoke('set_soundcloud_client_id', {
        clientId: this.soundcloudInput(),
      }) as Promise<boolean>);
      this.soundcloudConfigured.set(configured);
      this.soundcloudInput.set('');
      this.soundcloudNote.set(
        this.i18n.t(configured ? 'internet.stored' : 'internet.cleared'),
      );
      this.#ui.bumpSoundcloud();
    } catch (err) {
      this.soundcloudNote.set(String(err));
    }
  }

  async loadEq(): Promise<void> {
    try {
      const [settings, bands] = await Promise.all([
        invoke('get_eq') as Promise<EqSettings>,
        invoke('eq_bands') as Promise<[number[], string[]]>,
      ]);
      this.eq.set(settings);
      this.eqBands.set(bands[0]);
      this.eqPresets.set(bands[1]);
    } catch {
      // No audio device: the equalizer card simply stays empty.
    }
  }

  private async saveEq(next: EqSettings): Promise<void> {
    this.eq.set(next);
    try {
      this.eq.set((await (invoke('set_eq', { settings: next }) as Promise<EqSettings>)));
    } catch (err) {
      this.organizeNote.set(String(err));
    }
  }

  toggleEq(enabled: boolean): void {
    const current = this.eq();
    if (current) {
      void this.saveEq({ ...current, enabled });
    }
  }

  setGain(index: number, value: number): void {
    const current = this.eq();
    if (!current) {
      return;
    }
    const gains = [...current.gains_db];
    gains[index] = value;
    void this.saveEq({ ...current, gains_db: gains });
  }

  setPreamp(value: number): void {
    const current = this.eq();
    if (current) {
      void this.saveEq({ ...current, preamp_db: value });
    }
  }

  pickPreset(name: string): void {
    if (!name) {
      return;
    }
    void this.applyPreset(name);
  }

  async applyPreset(name: string): Promise<void> {
    const current = this.eq();
    if (!current) {
      return;
    }
    this.eqPreset.set(name);
    localStorage.setItem('gm.eqPreset', name);
    const gains = (await (invoke('eq_preset', { name }) as Promise<number[] | null>)) ?? [];
    if (gains.length) {
      void this.saveEq({ ...current, gains_db: gains });
    }
  }

  resetEq(): void {
    this.eqPreset.set('');
    localStorage.removeItem('gm.eqPreset');
    const current = this.eq();
    if (current) {
      void this.saveEq({
        enabled: current.enabled,
        preamp_db: 0,
        gains_db: current.gains_db.map(() => 0),
      });
    }
  }

  fmtBand(hz: number): string {
    return hz >= 1000 ? `${hz / 1000}k` : String(hz);
  }

  fmtGain(value: number): string {
    const rounded = Math.round(value * 10) / 10;
    return `${rounded > 0 ? '+' : ''}${rounded}`;
  }

  loadProfiles(): void {
    (invoke('list_server_profiles') as Promise<[string, ProfileSummary[]]>)
      .then(([, list]) => this.profiles.set(list))
      .catch(() => this.profiles.set([]));
  }

  async useProfile(profile: ProfileSummary): Promise<void> {
    try {
      await (invoke('switch_server_profile', { id: profile.id }) as Promise<void>);
      // The whole app state (library, playlists, connection chip) belongs to
      // the previous server: reload so everything re-reads the new config.
      window.location.reload();
    } catch (err) {
      this.organizeNote.set(String(err));
    }
  }

  async removeProfile(profile: ProfileSummary): Promise<void> {
    if (!window.confirm(`Remove the saved connection "${profile.name}"?`)) {
      return;
    }
    try {
      await (invoke('delete_server_profile', { id: profile.id }) as Promise<boolean>);
      this.loadProfiles();
    } catch (err) {
      this.organizeNote.set(String(err));
    }
  }

  toggleScrobbling(enabled: boolean): void {
    this.scrobbling.set(enabled);
    localStorage.setItem('gm.scrobbling', enabled ? '1' : '0');
  }

  toggleAutoCovers(enabled: boolean): void {
    this.autoCovers.set(enabled);
    localStorage.setItem('gm.autoCovers', enabled ? '1' : '0');
  }

  /**
   * Apariencia → Pintado (T8): how the webview paints.
   *
   * WebKit reads its renderer flags before the window exists, so the choice is
   * stored in `config.json` (not here), this card reports what is painting
   * now, and applying a change is a restart.
   */
  readonly paint = signal<RendererStatus | null>(null);
  readonly paintNote = signal<string | null>(null);

  /** The stored mode: what the next start will use. */
  readonly paintPreference = computed<RendererPreference>(
    () => this.paint()?.preference ?? 'automatic',
  );

  /** The stored mode is not what is painting this window yet. */
  readonly restartRequired = computed(() => this.paint()?.restart_required === true);

  /**
   * The support story in one line: the GPU we see, its driver, and what is
   * painting. The mode is what this process decided at startup, never what is
   * stored now — that difference is what the restart note is about.
   */
  readonly paintDetectedLine = computed(() => {
    const status = this.paint();
    if (!status) {
      return null;
    }
    const vendor = this.#vendorLabel(status.vendor_id);
    const driver = status.proprietary
      ? this.i18n.t('settings.paintDriverProprietary', {
          version: status.driver_version ?? '—',
        })
      : this.i18n.t('settings.paintDriverFree');
    const mode = this.i18n.t(
      status.active === 'safe'
        ? 'settings.paintModeSoftware'
        : status.active === 'cpu'
          ? 'settings.paintModeCpu'
          : 'settings.paintModeGpu',
    );
    const line = this.i18n.t('settings.paintDetected', { vendor, driver, mode });
    return status.forced ? `${line} · GM_RENDERER=${status.forced}` : line;
  });

  /** Vendor id → the name people know (`0x10de` → NVIDIA). */
  #vendorLabel(vendorId: string | null): string {
    if (!vendorId) {
      return this.i18n.t('settings.paintUnknownGpu');
    }
    const names: Record<string, string> = {
      '0x10de': 'NVIDIA',
      '0x1002': 'AMD',
      '0x8086': 'Intel',
    };
    const id = vendorId.toLowerCase();
    return `${names[id] ?? id} (${id})`;
  }

  async refreshPaint(): Promise<void> {
    try {
      this.paint.set(await rendererStatus());
    } catch {
      this.paint.set(null);
    }
  }

  /** Store the choice; the restart note comes back with the fresh status. */
  async pickRenderer(value: string): Promise<void> {
    this.paintNote.set(null);
    try {
      const persisted = await setRendererPreference(value as RendererPreference);
      await this.refreshPaint();
      if (!persisted) {
        this.paintNote.set(this.i18n.t('settings.paintNotPersisted'));
      }
    } catch (err) {
      this.paintNote.set(String(err));
    }
  }

  /** The only way the flags reach WebKit: start the process again. */
  async restartNow(): Promise<void> {
    this.paintNote.set(null);
    try {
      await restartApp();
    } catch (err) {
      this.paintNote.set(String(err));
    }
  }

  readonly plan = signal<OrganizePlan | null>(null);
  readonly organizeBusy = signal(false);
  readonly organizeNote = signal<string | null>(null);
  /** Rename template, persisted locally. */
  readonly placeholders =
    'Placeholders: {artist} {album_artist} {album} {title} {track} {disc} {year} {genre} {ext}';
  readonly organizeTemplate = signal(
    localStorage.getItem('gm.organizeTemplate') ??
      '{artist}/{album}/{track} - {title}.{ext}',
  );

  setOrganizeTemplate(value: string): void {
    this.organizeTemplate.set(value);
    localStorage.setItem('gm.organizeTemplate', value);
  }

  async previewOrganize(): Promise<void> {
    this.organizeBusy.set(true);
    this.organizeNote.set(null);
    try {
      this.plan.set(
        await (invoke('plan_organize', {
          template: this.organizeTemplate(),
        }) as Promise<OrganizePlan>),
      );
    } catch (err) {
      this.organizeNote.set(String(err));
    } finally {
      this.organizeBusy.set(false);
    }
  }

  async undoOrganize(): Promise<void> {
    if (!window.confirm('Restore the files to their previous paths?')) {
      return;
    }
    this.organizeBusy.set(true);
    this.organizeNote.set(null);
    try {
      const [restored, errors] = (await invoke('undo_last_organize')) as [
        number,
        string[],
      ];
      this.organizeNote.set(
        `${restored} restored${errors.length ? `, ${errors.length} failed` : ''}`,
      );
      this.plan.set(null);
    } catch (err) {
      this.organizeNote.set(String(err));
    } finally {
      this.organizeBusy.set(false);
    }
  }

  async applyOrganize(): Promise<void> {
    const plan = this.plan();
    if (!plan || plan.moves.length === 0) {
      return;
    }
    if (!window.confirm(`Move ${plan.moves.length} files into Artist/Album folders?`)) {
      return;
    }
    this.organizeBusy.set(true);
    try {
      const [moved, errors] = await (invoke('apply_organize', {
        moves: plan.moves,
      }) as Promise<[number, string[]]>);
      this.organizeNote.set(
        `${moved} moved${errors.length ? `, ${errors.length} failed` : ''}`,
      );
      this.plan.set(null);
    } catch (err) {
      this.organizeNote.set(String(err));
    } finally {
      this.organizeBusy.set(false);
    }
  }

  async changeFolder(): Promise<void> {
    const picked = await this.#local.pickFolder().catch((err) => {
      this.problem.set(String(err));
      return null;
    });
    if (!picked) {
      return;
    }
    // Picking a folder and getting no feedback is the worst case: the user
    // repeats it. The library service already owns the error signal.
    await this.#local.setFolder(picked).catch((err) => this.problem.set(String(err)));
    this.status.reload();
  }

  /** Add one more music folder: the library scans all of them. */
  async addFolder(): Promise<void> {
    await this.library.chooseFolder();
    this.status.reload();
  }

  async removeFolder(folder: string): Promise<void> {
    await this.library.removeFolder(folder);
    this.status.reload();
  }

  goConnect(): void {
    this.#router.navigate(['/']).catch(() => undefined);
  }
}
