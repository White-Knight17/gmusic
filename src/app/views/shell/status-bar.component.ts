import { Component, effect, inject, signal } from '@angular/core';
import { listen } from '@tauri-apps/api/event';
import { LocalApi } from '../../api/local';
import { PlayerService } from '../../api/player';
import { AppUpdates, downloadPercent } from '../../api/updates';
import { I18n } from '../../i18n/i18n.service';
import { formatLongTime } from '../../ui/format';

interface LibraryStats {
  files: number;
  bytes: number;
  duration_secs: number;
}

/** Slim MusicBee-style status bar: library totals and queue size. */
@Component({
  selector: 'app-status-bar',
  imports: [],
  templateUrl: './status-bar.component.html',
  styleUrl: './status-bar.component.scss',
})
export class StatusBar {
  readonly i18n = inject(I18n);
  readonly player = inject(PlayerService);
  readonly updates = inject(AppUpdates);
  readonly #api = inject(LocalApi);
  readonly stats = signal<LibraryStats | null>(null);
  /** The update panel (command for deb/rpm, failures for an AppImage). */
  readonly panelOpen = signal(false);

  constructor() {
    this.reload();
    listen<null>('library-changed', () => this.reload()).then(() => undefined);
    // Keep the queue size reactive without polling.
    effect(() => this.player.queue().length);
    // A refusal is worth reading: open the panel so the message is not hidden
    // behind a chip that simply did not change.
    effect(() => {
      if (this.updates.error()) {
        this.panelOpen.set(true);
      }
    });
    // One release check per run, in the background: the bar just stays without
    // the chip while (or if) the answer never arrives.
    this.updates.start();
  }

  reload(): void {
    this.#api
      .getStats()
      .then((st) => this.stats.set(st))
      .catch(() => this.stats.set(null));
  }

  fmtSize(bytes: number): string {
    if (bytes >= 1024 ** 3) {
      return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
    }
    return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  }

  fmtTotal(seconds: number): string {
    return formatLongTime(seconds);
  }

  /** Whole percentage of the download, or null while the size is unknown. */
  percent(): number | null {
    return downloadPercent(this.updates.progress());
  }

  togglePanel(): void {
    this.panelOpen.update((open) => !open);
  }

  install(): void {
    void this.updates.install();
  }

  copyCommand(): void {
    void this.updates.copyCommand();
  }
}
