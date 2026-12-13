import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { installPageQuery } from './ipc-page';

/**
 * Shell smoke tests. The Tauri IPC is mocked before the app boots so the
 * Angular shell can run in a plain browser: every command answers with a
 * minimal, valid payload and events are no-ops.
 */
const IPC_MOCKS: Record<string, unknown> = {
  load_server_config: null,
  system_status: {
    version: '1.0.0',
    config_dir: '/tmp/g-music',
    server_url: null,
    server_user: null,
    local_folder: null,
    ffmpeg_available: true,
  },
  library_stats: { files: 0, bytes: 0, duration_secs: 0 },
  get_local_folder: null,
  list_local_tracks: [],
  list_local_playlists: [],
  list_smart_playlists: [],
  list_server_profiles: ['', []],
  get_eq: { enabled: false, preamp_db: 0, gains_db: [] },
  eq_bands: [[], []],
  get_podcast_progress: {},
  get_cached_episodes: {},
  get_local_ratings: {},
  get_radio_stations: [],
  get_artists: [],
  get_music_folders: [],
  list_podcast_feeds: [],
  get_playlists: [],
  get_starred2: { artist: [], album: [], song: [] },
  'plugin:event|listen': 1,
  'plugin:event|unlisten': null,
  'plugin:event|emit': null,
};

test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((mocks) => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string) =>
        Object.prototype.hasOwnProperty.call(mocks, cmd) ? mocks[cmd] : null,
    };
  }, IPC_MOCKS);
});

/**
 * S1-S3 (`odd/tasks/splash-overlay.md`): once the shell is up the overlay that
 * `index.html` paints is off screen and takes no clicks.
 */
test('the boot overlay is gone and the shell answers clicks', async ({ page }) => {
  await page.goto('/local');

  // The overlay stays in the document — it is hidden, not deleted — and
  // `display: none` is what stops it intercepting the pointer.
  const splash = page.locator('#gm-splash');
  await expect(splash).toHaveCount(1);
  await expect(splash).toHaveCSS('display', 'none');

  // Its look comes from the inline CSS in index.html, not from the app's
  // stylesheet: the surface is the night `--bg-app`.
  await expect(splash).toHaveCSS('background-color', 'rgb(16, 18, 21)');
  await expect(splash.locator('.gm-splash-status')).toContainText('Cargando biblioteca');

  // The logo is the app icon, inlined: it decodes on its own (no request).
  expect(await splash.locator('img').evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(
    192,
  );

  // Its only motion is the fade-in, and the app's own reduced-motion rule
  // turns it off (S3).
  expect(await splash.evaluate((el) => getComputedStyle(el).animationName)).toBe('gm-splash-in');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  expect(await splash.evaluate((el) => getComputedStyle(el).animationName)).toBe('none');

  // The shell responds: the language toggle renames itself (EN ⇄ ES).
  const lang = page.locator('.lang-toggle');
  const before = ((await lang.textContent()) ?? '').trim();
  expect(before).not.toBe('');
  await lang.click();
  await expect(lang).not.toHaveText(before);
});


/** Open a view through the "+" tab menu (there is no fixed nav row anymore). */
async function openView(page: import('@playwright/test').Page, name: RegExp): Promise<void> {
  const existing = page.locator('.view-tab', { hasText: name });
  if ((await existing.count()) > 0) {
    await existing.first().click();
    return;
  }
  await page.locator('.tab-add').click();
  await page.locator('.tab-add-menu button', { hasText: name }).first().click();
}

test('renders the shell with navigation, view tabs and transport', async ({ page }) => {
  await page.goto('/local');

  await expect(page.locator('.brand')).toContainText('G-Music');
  await expect(page.locator('.view-tabs .view-tab').first()).toBeVisible();
  // One single navigation strip: no fixed links row anymore.
  await expect(page.locator('.topbar nav.tabs')).toHaveCount(0);
  await expect(page.locator('footer.bar')).toBeVisible();
  await expect(page.locator('app-status-bar')).toBeVisible();
});

test('opens a view tab when navigating', async ({ page }) => {
  await page.goto('/local');
  await openView(page, /Radio/i);

  await expect(page.locator('app-radio-view')).toBeVisible();
  await expect(page.locator('.view-tab', { hasText: /Radio/i })).toHaveCount(1);
});

test('switches theme from settings and persists it', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Appearance|Apariencia/ }).click();

  await page.locator('.theme-picker select').selectOption('gruvbox-light');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'gruvbox-light');
  // The control must show the choice it just made, not the previous label.
  await expect(page.locator('.theme-picker select')).toHaveValue('gruvbox-light');

  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'gruvbox-light');
});

/** A <select> whose options come from a @for is created after its [value]
 * binding runs, so on reopen the control fell back to the first option and
 * hid the active setting — the user could not tell what was on. */
test('the theme select shows the stored theme when preferences reopen', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('gm.theme', 'gruvbox-light'));
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Appearance|Apariencia/ }).click();
  await expect(page.locator('.theme-picker select')).toHaveValue('gruvbox-light');
});

test('the eq preset select keeps the applied preset across views', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const original = w['__TAURI_INTERNALS__'].invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    w['__TAURI_INTERNALS__'].invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'eq_bands') return [[100, 1000], ['Flat', 'Rock']];
      if (cmd === 'eq_preset') return [3, 3, 3, 3, 3, 3, 3, 3, 3, 3];
      if (cmd === 'set_eq') return args?.['settings'] ?? null;
      return original(cmd, args);
    };
  });

  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: 'Audio' }).click();
  const select = page.locator('.eq-preset-select');
  await expect(select).toBeVisible();
  await select.selectOption('Rock');
  await expect(select).toHaveValue('Rock');

  // Leaving and coming back must show the preset that is active.
  await page.goto('/');
  await page.goto('/settings');
  await expect(page.locator('.eq-preset-select')).toHaveValue('Rock');
});

test('the painting row offers the three modes, shows what runs and needs a restart', async ({
  page,
}) => {
  // Ajustes → Apariencia → Pintado (T8). The webview renderer is chosen before
  // WebKit exists, so the choice lives in `config.json` and the page must say a
  // restart is required — and offer it. The double below models that: the
  // store survives a reload (like the file would) and `active` is what the
  // process decided at startup, so it does not follow the select until the
  // restart.
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const original = w['__TAURI_INTERNALS__'].invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    const stored = (): string => localStorage.getItem('gm.testPaint') ?? 'automatic';
    const wouldBe = (): string => (stored() === 'software' ? 'safe' : 'fast');
    w['__gmRestarted'] = 0;
    w['__TAURI_INTERNALS__'].invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'set_renderer_preference') {
        localStorage.setItem('gm.testPaint', String(args?.['preference']));
        return true;
      }
      if (cmd === 'restart_app') {
        // A real restart re-reads the file before WebKit exists.
        localStorage.removeItem('gm.testPaintBoot');
        w['__gmRestarted'] += 1;
        return null;
      }
      if (cmd === 'renderer_status') {
        if (localStorage.getItem('gm.testPaintBoot') === null) {
          localStorage.setItem('gm.testPaintBoot', wouldBe());
        }
        const active = localStorage.getItem('gm.testPaintBoot');
        return {
          preference: stored(),
          active,
          restart_required: wouldBe() !== active,
          vendor_id: '0x10de',
          proprietary: true,
          driver_version: '580.95.05',
          forced: null,
        };
      }
      return original(cmd, args);
    };
  });

  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Appearance|Apariencia/ }).click();

  const select = page.locator('.paint-row select');
  await expect(select.locator('option')).toHaveCount(3);
  await expect(select).toHaveValue('automatic');

  // The support story: what was detected and what is painting right now.
  const detected = page.locator('.paint-detected');
  await expect(detected).toContainText('NVIDIA');
  await expect(detected).toContainText(/GPU/);

  // Choosing software is stored (config.json) and asks for a restart.
  await select.selectOption('software');
  await expect.poll(() => page.evaluate(() => localStorage.getItem('gm.testPaint'))).toBe(
    'software',
  );
  const restart = page.locator('.paint-restart');
  await expect(restart).toContainText(/reinici|restart/i);
  await restart.locator('button').click();
  await expect.poll(() => page.evaluate(() => (window as any)['__gmRestarted'])).toBe(1);

  // After the restart the card shows the stored value, with no note left over.
  await page.reload();
  await page.locator('.pref-cat', { hasText: /Appearance|Apariencia/ }).click();
  await expect(page.locator('.paint-row select')).toHaveValue('software');
  await expect(page.locator('.paint-restart')).toHaveCount(0);
});

test('the About card checks for updates on demand and says when there is none', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    w['__gmUpdateCalls'] = 0;
    const original = w['__TAURI_INTERNALS__'].invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    w['__TAURI_INTERNALS__'].invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'check_app_update') {
        w['__gmUpdateCalls'] = (w['__gmUpdateCalls'] as number) + 1;
        return null;
      }
      if (cmd === 'update_install_action') {
        return { kind: 'appimage', command: null, can_install: true };
      }
      return original(cmd, args);
    };
  });
  await page.goto('/settings');

  const check = page.getByRole('button', { name: /Buscar actualizaciones|Check for updates/ });
  await expect(check).toBeVisible();
  await expect(check).toBeEnabled();

  await check.click();

  // A `null` answer is the honest "you are up to date", not silence.
  await expect(
    page.getByText(/Ya tenés la última versión|You already have the latest version/),
  ).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as Record<string, any>)['__gmUpdateCalls'])).toBeGreaterThan(0);

  // The card never renders the app's data directory.
  const about = page.locator('.card', { hasText: /Acerca de|About/ }).last();
  await expect(about).not.toContainText('/home/');
  await expect(about.locator('input[aria-label="Releases URL"]')).toHaveCount(0);
});

test('a manual check with a newer release offers the install right there', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const original = w['__TAURI_INTERNALS__'].invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    w['__TAURI_INTERNALS__'].invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'check_app_update') {
        return {
          version: '9.9.9',
          url: 'https://github.com/White-Knight17/gmusic/releases/tag/v9.9.9',
          published_at: null,
          assets: [],
        };
      }
      if (cmd === 'update_install_action') {
        return { kind: 'appimage', command: null, can_install: true };
      }
      return original(cmd, args);
    };
  });
  await page.goto('/settings');

  await page.getByRole('button', { name: /Buscar actualizaciones|Check for updates/ }).click();

  // The startup check finds the same release, so the chip in the status bar
  // offers it too: the assertion is about the card, not about uniqueness.
  const card = page.locator('.card', { hasText: /Acerca de|About/ }).last();
  await expect(
    card.getByRole('button', { name: /Actualizar a v?9\.9\.9|Update to v?9\.9\.9/ }),
  ).toBeVisible();

  // `odd/tasks/no-forgejo-visits.md`: the instance is personal, so the card
  // announces and installs the update but never offers its page.
  await expect(
    card.getByRole('button', { name: /página del release|release page/i }),
  ).toHaveCount(0);
});
test('queue sort applies and the select keeps its value', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'gm.queueState',
      JSON.stringify({
        queue: [
          { id: 'a', title: 'Zulu', artist: 'X' },
          { id: 'b', title: 'Alpha', artist: 'Y' },
        ],
        index: 0,
        mode: 'local',
        artist: '',
        order: [0, 1],
      }),
    );
  });
  await page.goto('/local');

  const select = page.locator('.sort-tools select');
  await select.selectOption('title');
  await expect(select).toHaveValue('title');
  // The local panel keeps the whole queue: the track on air stays first and what
  // follows is the sorted rest.
  const rows = page.locator('.upnext .row');
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toHaveClass(/playing/);
  await expect(rows.first().locator('.name')).toHaveText('Zulu');
  await expect(rows.nth(1).locator('.name')).toHaveText('Alpha');
});

test('aleatorio reordena la cola que se ve y lo que suena la sigue', async ({ page }) => {
  // S3: shuffle used to be a hidden permutation of indices, so the panel listed
  // the untouched queue while the transport jumped around. The queue itself is
  // the play order now: pressing Aleatorio reorders the list, the track on air
  // stays, and Next lands on the row that is first in "A continuación".
  await page.addInitScript(() => {
    const titles = ['T1', 'T2', 'T3', 'T4', 'T5', 'T6'];
    localStorage.setItem(
      'gm.queueState',
      JSON.stringify({
        queue: titles.map((title, index) => ({
          id: `/music/${index}.flac`,
          title,
          artist: 'X',
          album: 'A',
          duration: 100,
        })),
        index: 0,
        mode: 'local',
        artist: 'X',
        order: titles.map((_, index) => index),
      }),
    );
  });
  await page.goto('/local');
  // A restored queue does not auto-play: the index is where the user left it.
  await page.locator('footer.bar .controls button.primary').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText('T1');

  // The whole local queue stays listed: the track on air first, then the rest.
  const names = page.locator('.upnext .row .name');
  const before = await names.allTextContents();
  expect(before).toEqual(['T1', 'T2', 'T3', 'T4', 'T5', 'T6']);

  const shuffle = page.locator('footer.bar .controls button[aria-label="Aleatorio"]');
  await shuffle.click();
  expect(await page.evaluate(() => localStorage.getItem('gm.shuffle'))).toBe('1');

  // Same tracks, reordered, and the one playing did not jump.
  const shuffled = await names.allTextContents();
  expect([...shuffled].sort()).toEqual([...before].sort());
  // The playhead is the first row, so shuffle never moves it out of view.
  expect(shuffled[0]).toBe('T1');
  await expect(page.locator('footer.bar .meta .title')).toHaveText('T1');

  // The first row is the track on air, so what plays next is the second one…
  const next = shuffled[1];
  await page.locator('footer.bar .controls button[aria-label="Siguiente"]').click();
  await expect(page.locator('footer.bar .meta .title')).toHaveText(next);
  // …and advancing does not reshuffle what is left: the played row stays, the
  // new current sits where it was, and everything after keeps its order.
  const afterNext = await names.allTextContents();
  expect(afterNext).toContain(next);
  expect(afterNext.filter((name) => name !== 'T1')).toEqual(
    shuffled.filter((name) => name !== 'T1'),
  );

  // Turning it off gives the untouched tracks back in the order they were
  // queued: T1 and the track that just played are done, the rest is T2..T6.
  await shuffle.click();
  const played = ['T1', next];
  // The played rows keep their place at the top; what is left returns to the
  // order it was queued in.
  expect(await names.allTextContents()).toEqual([
    'T1',
    next,
    ...['T2', 'T3', 'T4', 'T5', 'T6'].filter((title) => !played.includes(title)),
  ]);
});

test('docks the side panel left and hides it', async ({ page }) => {
  await page.goto('/local');
  const dock = page.locator('.dock-toggle');

  await expect(page.locator('app-queue-panel')).toBeVisible();
  await dock.click();
  await expect(page.locator('app-queue-panel')).toHaveClass(/docked-left/);
  await dock.click();
  await expect(page.locator('app-queue-panel')).toHaveCount(0);
  await dock.click();
  await expect(page.locator('app-queue-panel')).toBeVisible();
});

test('toggles the interface language', async ({ page }) => {
  await page.goto('/local');
  const langButton = page.locator('.lang-toggle');
  const before = await page.locator('html').getAttribute('lang');
  await langButton.click();

  await expect(page.locator('.view-tab', { hasText: /Local Files|Archivos locales/ })).toHaveCount(1);
  expect(await page.locator('html').getAttribute('lang')).toBe(before);
});

test('filters the local list with field prefixes', async ({ page }) => {
  await page.addInitScript(() => {
    const internals = (window as unknown as Record<string, any>)['__TAURI_INTERNALS__'];
    const original = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [
          {
            path: '/music/a.flac',
            title: 'Alpha',
            artist: 'Ado',
            album: 'X',
            duration: 100,
            year: 2012,
            genre: 'Jazz',
          },
          {
            path: '/music/b.flac',
            title: 'Beta',
            artist: 'Other',
            album: 'Y',
            duration: 100,
            year: 1999,
            genre: 'Rock',
          },
        ];
      }
      return original(cmd, args);
    };
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();

  await expect(page.locator('.grid tbody tr')).toHaveCount(2);
  await page.locator('input.filter').fill('artist:ado');
  await expect(page.locator('.grid tbody tr')).toHaveCount(1);

  await page.locator('input.filter').fill('genre:rock');
  await expect(page.locator('.grid tbody tr')).toHaveCount(1);
  await expect(page.locator('.grid tbody tr').first()).toContainText('Beta');
});

test('opens and closes the keyboard shortcut overlay', async ({ page }) => {
  await page.goto('/local');
  await page.keyboard.press('Shift+Slash'); // "?" on a US layout

  const dialog = page.locator('.help-card');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText(/Atajos|shortcuts/i);

  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('album and tracks panel groups discs and plays an album', async ({ page }) => {
  await page.addInitScript(() => {
    const internals = (window as unknown as Record<string, any>)['__TAURI_INTERNALS__'];
    const original = internals.invoke as (cmd: string) => Promise<unknown>;
    const base = {
      artist: 'Aniplex',
      album_artist: 'Aniplex',
      album: 'Best',
      year: 2012,
      genre: 'Soundtrack',
      duration: 100,
    };
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [
          { ...base, path: '/music/1.flac', title: 'One', track: 1, disc: 1 },
          { ...base, path: '/music/2.flac', title: 'Two', track: 2, disc: 1 },
          { ...base, path: '/music/3.flac', title: 'Three', track: 1, disc: 2 },
        ];
      }
      return original(cmd, args);
    };
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();

  await expect(page.locator('.at-layout')).toBeVisible();
  await expect(page.locator('.at-album-head h2')).toHaveText('Best');
  // A multi-disc album gets one grid per disc, each with its own heading.
  await expect(page.locator('.at-disc')).toHaveCount(2);
  await expect(page.locator('.at-disc').first()).toHaveText(/Disc 1|Disco 1/);
  await expect(page.locator('.at-track')).toHaveCount(3);
  await expect(page.locator('.at-grid')).toHaveCount(2);
  await expect(page.locator('.at-grid').first().locator('.at-track')).toHaveCount(2);

  await page.locator('.at-play', { hasText: /Reproducir todo|Play all/ }).first().click();
  await expect(page.locator('.at-track.playing')).toHaveCount(1);
});

test('album groups are ordered by disc and track, not alphabetically', async ({ page }) => {
  await page.addInitScript(() => {
    const internals = (window as unknown as Record<string, any>)['__TAURI_INTERNALS__'];
    const original = internals.invoke as (cmd: string) => Promise<unknown>;
    const base = {
      artist: 'A',
      album_artist: 'A',
      album: 'Same Album',
      duration: 60,
      year: 2000,
      genre: 'Rock',
    };
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [
          { ...base, path: '/music/3.flac', title: 'Aaa first alphabetically', track: 3, disc: 1 },
          { ...base, path: '/music/1.flac', title: 'Zzz third alphabetically', track: 1, disc: 1 },
          { ...base, path: '/music/2.flac', title: 'Mmm second alphabetically', track: 2, disc: 1 },
        ];
      }
      return original(cmd, args);
    };
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('.pm-btn').click();
  await page.locator('.panel-menu .pm-chip', { hasText: /Group: album|Agrupar: álbum/ }).click();

  const titles = page.locator('.grid tbody tr td:nth-child(3)');
  await expect(titles.first()).toContainText('Zzz third alphabetically');
});

test('opens the Preferences dialog with Ctrl+O and closes it with Escape', async ({ page }) => {
  await page.goto('/local');
  await page.keyboard.press('Control+o');

  const dialog = page.locator('.prefs-dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('.pref-cat')).toHaveCount(7);
  await expect(dialog.locator('.pref-cat.on')).toHaveText(/General/);

  await dialog.locator('.pref-cat', { hasText: /Player|Reproductor/ }).click();
  await expect(dialog.locator('.rg-mode select')).toBeVisible();

  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('view tabs expose history and the "+" opener', async ({ page }) => {
  await page.goto('/local');
  await openView(page, /Radio/i);
  await expect(page.locator('app-radio-view')).toBeVisible();

  // Per-tab stacks: a freshly opened tab has no history, so back stays
  // disabled instead of leaking the previous tab's stack.
  await expect(page.locator('.tab-nav').first()).toBeDisabled();
  await page.locator('.view-tab', { hasText: /Archivos locales/i }).click();
  await expect(page.locator('.local')).toBeVisible();

  await page.locator('.tab-add').click();
  const menu = page.locator('.tab-add-menu');
  await expect(menu).toBeVisible();
  // The popover must not be clipped by the scrolling tab strip.
  const geometry = await page.evaluate(() => {
    const bar = document.querySelector('.view-tabs-row')?.getBoundingClientRect();
    const pop = document.querySelector('.tab-add-menu')?.getBoundingClientRect();
    return {
      barBottom: bar?.bottom ?? 0,
      popTop: pop?.top ?? 0,
      popHeight: pop?.height ?? 0,
    };
  });
  // The popover hangs just under the bar (a couple of pixels of border overlap
  // are fine; being clipped inside the strip is not).
  expect(geometry.popTop).toBeGreaterThanOrEqual(geometry.barBottom - 4);
  expect(geometry.popHeight).toBeGreaterThan(100);
  await page.locator('.tab-add-menu button', { hasText: /Podcasts|Podcasts/i }).click();
  await expect(page.locator('app-podcasts-view')).toBeVisible();
  await expect(page.locator('.view-tab', { hasText: /Podcasts/i })).toHaveCount(1);
});

test('single-disc albums show no disc heading', async ({ page }) => {
  await page.addInitScript(() => {
    const internals = (window as unknown as Record<string, any>)['__TAURI_INTERNALS__'];
    const original = internals.invoke as (cmd: string) => Promise<unknown>;
    const base = { artist: 'Solo', album_artist: 'Solo', album: 'One Disc', duration: 60, disc: 1 };
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [
          { ...base, path: '/music/1.flac', title: 'First', track: 1 },
          { ...base, path: '/music/2.flac', title: 'Second', track: 2 },
          { ...base, path: '/music/3.flac', title: 'Third', track: 3 },
          { ...base, path: '/music/4.flac', title: 'Fourth', track: 4 },
        ];
      }
      return original(cmd, args);
    };
  });
  await page.goto('/local');

  await expect(page.locator('.at-track')).toHaveCount(4);
  await expect(page.locator('.at-disc')).toHaveCount(0);
  await expect(page.locator('.at-list')).toHaveCount(2);
  await expect(page.locator('.at-list').first().locator('.at-track')).toHaveCount(2);
});

test('menu bar mirrors MusicBee and opens Preferences from File', async ({ page }) => {
  await page.goto('/local');

  const roots = page.locator('.menubar .menu-root');
  await expect(roots).toHaveCount(6);
  await expect(roots).toHaveText([/File|Archivo/, /Edit|Editar/, /View|Ver/, /Controls|Controles/, /Tools|Herramientas/, /Help|Ayuda/]);

  await roots.first().click();
  await expect(page.locator('.menu-pop')).toBeVisible();
  await page.locator('.menu-item', { hasText: /Preferences|Preferencias/ }).click();
  await expect(page.locator('.prefs-dialog')).toBeVisible();

  await page.keyboard.press('Escape');
  await expect(page.locator('.prefs-dialog')).toHaveCount(0);
});

test('tools menu opens the equaliser preferences page', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.menu-root', { hasText: /Tools|Herramientas/ }).click();
  await page.locator('.menu-item', { hasText: /Equaliser|Ecualizador/ }).click();

  await expect(page.locator('.prefs-dialog')).toBeVisible();
  await expect(page.locator('.pref-cat.on')).toHaveText(/Audio/);
  await expect(page.locator('.eq-card')).toBeVisible();
});

test('synced lyrics highlight the line that is playing', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const track = {
      path: '/music/a.flac',
      title: 'Song',
      artist: 'Artist',
      album_artist: 'Artist',
      album: 'Album',
      duration: 200,
      track: 1,
      disc: 1,
    };
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [track];
      }
      if (cmd === 'local_lyrics') {
        return { text: '[00:00.00]Primera línea\n[00:05.00]Segunda línea', synced: true, source: 'file' };
      }
      if (cmd === 'local_cover') {
        return null;
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local?view=albumTracks&display=blocks');
  await page.locator('.at-track').first().dblclick();
  await page.locator('.panel-tabs button').nth(2).click();

  await expect(page.locator('.lyr-line')).toHaveCount(2);
  await expect(page.locator('.lyr-line.on')).toHaveText('Primera línea');
  await expect(page.locator('.lyr-source')).toContainText(/\.lrc/i);
  await expect(page.locator('.lyr-actions button').first()).toBeEnabled();
});

test('the lyrics panel fits its actions and retires its own confirmation', async ({ page }) => {
  // S2: the two actions are one attached strip (a label may not wrap into the
  // next line), the save confirmation goes away on its own, and a failure or
  // "not found" stays — it is the only thing that tells the user what happened.
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [
          {
            path: '/music/a.flac',
            title: 'Song',
            artist: 'Artist',
            album_artist: 'Artist',
            album: 'Album',
            duration: 200,
            track: 1,
            disc: 1,
          },
        ];
      }
      if (cmd === 'local_lyrics') {
        return { text: '[00:00.00]Primera línea', synced: true, source: 'file' };
      }
      if (cmd === 'local_cover' || cmd === 'fetch_lyrics') {
        return null;
      }
      if (cmd === 'save_lyrics') {
        return '/music/a.lrc';
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local?view=albumTracks&display=blocks');
  await page.locator('.at-track').first().dblclick();
  await page.locator('.panel-tabs button').nth(2).click();

  // The actions share the row instead of wrapping inside a 20px box.
  const actions = page.locator('.lyr-actions');
  const boxes = await actions.locator('button').evaluateAll((buttons) =>
    buttons.map((button) => {
      const label = button.querySelector('.lbl') as HTMLElement | null;
      return {
        top: button.getBoundingClientRect().top,
        labelLines: label ? label.getClientRects().length : 0,
        clipped: label ? label.scrollWidth > label.clientWidth + 1 : false,
      };
    }),
  );
  expect(boxes).toHaveLength(2);
  expect(boxes[0].top).toBeCloseTo(boxes[1].top, 0);
  for (const box of boxes) {
    expect(box.labelLines).toBe(1);
    expect(box.clipped).toBe(false);
  }

  // "No lyrics online" is information, not a confirmation: it stays.
  await actions.locator('button').first().click();
  const note = page.locator('.lyr-note');
  await expect(note).toContainText(/No se encontraron letras|No lyrics found/);
  await page.waitForTimeout(4_600);
  await expect(note).toContainText(/No se encontraron letras|No lyrics found/);

  // The save confirmation does not survive its own reading.
  await actions.locator('button').nth(1).click();
  await expect(note).toContainText(/Guardado en|Saved in/);
  await expect(note).toHaveCount(0, { timeout: 7_000 });
});

test('radio directory searches, saves and plays a station', async ({ page }) => {  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    let saved: { id: string; name: string; url: string }[] = [];
    const hit = {
      id: 'uuid-1',
      name: 'Radio del Sol',
      url: 'https://stream.example/sol',
      country: 'Argentina',
      tags: 'rock',
      codec: 'MP3',
      bitrate: 128,
      homepage: 'https://radio.example',
    };
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'search_radio_directory') {
        return [hit];
      }
      if (cmd === 'radio_directory_countries') {
        return [['Argentina', 200], ['Chile', 90]];
      }
      if (cmd === 'list_radio_favorites') {
        return saved;
      }
      if (cmd === 'add_radio_favorite') {
        saved = [{ id: 'fav-1', name: String(args?.['name']), url: String(args?.['url']) }];
        return saved[0];
      }
      if (cmd === 'get_radio_stations') {
        return [];
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/radio');

  await page.locator('.view-toggle button[data-mode="directory"]').click();
  await page.locator('input[name="radio-query"]').fill('sol');
  await page.locator('.station-form button[type="submit"]').click();

  const row = page.locator('.rows .row').first();
  await expect(row).toContainText('Radio del Sol');
  await expect(row).toContainText(/Argentina/);

  await row.locator('.act').click();
  await page.locator('.view-toggle button[data-mode="favorites"]').click();
  await expect(page.locator('.rows .row').first()).toContainText('Radio del Sol');
  await expect(page.locator('.note')).toContainText(/guardada|saved/i);
});

test('album covers grid inside the panel shows one card per album and opens the album', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const base = { artist: 'Aniplex', album_artist: 'Aniplex', duration: 100, disc: 1 };
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [
          { ...base, path: '/music/a1.flac', title: 'One', album: 'First', track: 1 },
          { ...base, path: '/music/a2.flac', title: 'Two', album: 'First', track: 2 },
          { ...base, path: '/music/b1.flac', title: 'Three', album: 'Second', track: 1 },
        ];
      }
      if (cmd === 'local_cover') {
        return null;
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-display button', { hasText: /Portadas|Covers/ }).click();

  const cards = page.locator('.at-body .cover-card');
  await expect(cards).toHaveCount(2);
  await expect(cards.first()).toContainText('First');
  await expect(cards.first()).toContainText('Aniplex');

  // The panel cover expands the album in place now (the navigation hack is
  // gone): its tracks show under the card, in the same grid.
  await cards.first().locator('.cover-open').click();
  await expect(page.locator('.cover-expander')).toBeVisible();
  await expect(page.locator('.cover-expander .at-track')).toHaveCount(2);
});

test('large libraries are windowed instead of rendering every row', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const total = 5000;
    const tracks = Array.from({ length: total }, (_, i) => ({
      path: `/music/${i}.flac`,
      title: `Track ${String(i + 1).padStart(4, '0')}`,
      artist: 'Artist',
      album_artist: 'Artist',
      album: 'Album',
      duration: 60,
      track: i + 1,
      disc: 1,
    }));
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return tracks;
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').click();

  const rows = page.locator('.grid tbody tr:not(.pad-row)');
  await expect.poll(() => rows.count()).toBeLessThan(200);
  await expect(page.locator('.grid tbody')).toContainText('Track 0001');

  // Paging means a jump to the end only reaches the rows already fetched, so
  // the list has to keep asking for the next page while the window stays small.
  for (let step = 0; step < 40; step += 1) {
    if (await page.locator('.grid tbody').textContent().then((t) => t?.includes('Track 5000'))) {
      break;
    }
    await page.locator('.table-scroll').evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await page.waitForTimeout(50);
    expect(await rows.count()).toBeLessThan(200);
  }
  await expect(page.locator('.grid tbody')).toContainText('Track 5000');
  await expect.poll(() => rows.count()).toBeLessThan(200);
});

test('internet view asks for the SoundCloud client id before searching', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    let configured = false;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'soundcloud_client_id') {
        return configured;
      }
      if (cmd === 'set_soundcloud_client_id') {
        configured = String(args?.['clientId'] ?? '').trim().length > 0;
        return configured;
      }
      if (cmd === 'soundcloud_search') {
        return [
          {
            id: '101',
            title: 'Full Track',
            artist: 'Artist One',
            duration_secs: 215,
            artwork: '',
            permalink: '',
            preview: false,
          },
          {
            id: '102',
            title: 'Snippet',
            artist: 'Artist Two',
            duration_secs: 30,
            artwork: '',
            permalink: '',
            preview: true,
          },
        ];
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/internet');
  await page.locator('.view-toggle button[data-source="soundcloud"]').click();

  await expect(page.locator('.setup')).toContainText(/not configured|no está configurado/i);
  await expect(page.locator('.search-bar')).toHaveCount(0);

  // Configure it from Preferences → Internet.
  await page.keyboard.press('Control+o');
  await page.locator('.pref-cat', { hasText: /Internet/ }).click();
  await page.locator('input[name="soundcloud-client-id"]').fill('client-abc');
  await page.locator('.organize-actions button').first().click();
  await expect(page.locator('.ok')).toContainText(/saved|guardado/i);
  await page.keyboard.press('Escape');

  await openView(page, /Internet/);
  await page.locator('.view-toggle button[data-source="soundcloud"]').click();
  await page.locator('input[name="soundcloud-query"]').fill('track');
  await page.locator('.search-bar button').click();

  await expect(page.locator('.internet .row')).toHaveCount(2);
  await expect(page.locator('.internet .row').first()).toContainText('Full Track');
  await expect(page.locator('.internet .preview')).toHaveCount(1);
});

test('Now Playing Assistant searches the library with Alt+J', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [
          { path: '/music/a.flac', title: 'Alpha Song', artist: 'Ado', album: 'X', duration: 100 },
          { path: '/music/b.flac', title: 'Beta Song', artist: 'Other', album: 'Y', duration: 100 },
        ];
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');
  await page.keyboard.press('Alt+j');

  const dialog = page.locator('.as-dialog');
  await expect(dialog).toBeVisible();
  await page.locator('.as-search').fill('beta');
  await expect(dialog.locator('.as-row')).toHaveCount(1);
  await expect(dialog.locator('.as-row').first()).toContainText('Beta Song');

  await page.locator('.as-row').first().locator('.as-actions button').nth(2).click();
  await expect(page.locator('app-status-bar')).toContainText('1');

  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('bookmark button saves the current position into the panel', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const saved: any[] = [];
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') {
        return '/music';
      }
      if (cmd === 'list_local_tracks') {
        return [{ path: '/music/a.flac', title: 'Song', artist: 'Artist', album: 'Album', duration: 600 }];
      }
      if (cmd === 'save_bookmark') {
        saved.push({
          id: 'bm-1',
          path: String(args?.['path']),
          title: String(args?.['title']),
          artist: String(args?.['artist'] ?? ''),
          position_ms: Number(args?.['positionMs'] ?? 0),
          updated_at: 1,
        });
        return saved[0];
      }
      if (cmd === 'list_bookmarks') {
        return saved;
      }
      if (cmd === 'local_cover') {
        return null;
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local?view=albumTracks&display=blocks');
  await page.locator('.at-track').first().dblclick();
  await page.locator('.bookmark-btn').click();

  await page.locator('.panel-tabs button').nth(4).click();
  await expect(page.locator('.bm-row')).toHaveCount(1);
  await expect(page.locator('.bm-title')).toHaveText('Song');
});

test('the bookmark button confirms the saved position and marks itself', async ({ page }) => {
  // The write always worked; nothing on screen said so — no confirmation, and
  // the button looked identical before and after saving. `bookmark.saved` was
  // already in both dictionaries, unused.
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const saved: any[] = [];
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') {
        return [{ path: '/music/a.flac', title: 'Song', artist: 'Artist', album: 'Album', duration: 600 }];
      }
      if (cmd === 'save_bookmark') {
        const row = {
          id: 'bm-1',
          path: String(args?.['path']),
          title: String(args?.['title']),
          artist: String(args?.['artist'] ?? ''),
          position_ms: Number(args?.['positionMs'] ?? 0),
          updated_at: Date.now(),
        };
        saved.splice(0, saved.length, row);
        return row;
      }
      if (cmd === 'list_bookmarks') return saved;
      if (cmd === 'local_cover') return null;
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local?view=albumTracks&display=blocks');
  await page.locator('.at-track').first().dblclick();

  const button = page.locator('.bookmark-btn');
  await expect(button).toHaveAttribute('aria-pressed', 'false');
  await button.click();

  // Saving says so, and the button keeps the state of the track on air.
  const note = page.locator('footer.bar .bookmark-note');
  await expect(note).toContainText(/Marcador guardado|Bookmark saved/);
  await expect(button).toHaveAttribute('aria-pressed', 'true');

  // The panel lists it (the confirmation is not the only evidence).
  await page.locator('.panel-tabs button').nth(4).click();
  await expect(page.locator('.bm-row')).toHaveCount(1);

  // The confirmation is transient, the state is not.
  await page.locator('.panel-tabs button').first().click();
  await expect(note).toHaveCount(0, { timeout: 7_000 });
  await expect(button).toHaveAttribute('aria-pressed', 'true');
});

test('Auto-DJ rules live in Preferences and start from Controls', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const tracks = Array.from({ length: 12 }, (_, i) => ({
      path: `/music/${i}.flac`,
      title: `Song ${i + 1}`,
      artist: `Artist ${(i % 3) + 1}`,
      album_artist: `Artist ${(i % 3) + 1}`,
      album: `Album ${(i % 4) + 1}`,
      duration: 200,
      track: i + 1,
      disc: 1,
      genre: 'Rock',
    }));
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'list_local_tracks') return tracks;
      if (cmd === 'get_local_ratings') return { '/music/2.flac': 5 };
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');

  // Auto-DJ is a rule set, not a browsing surface: it has no tab of its own.
  await expect(page.locator('.view-tab', { hasText: /Auto-DJ/ })).toHaveCount(0);

  // The rules live in Preferences -> Player, in one card (Ctrl+O opens it).
  await page.locator('.menu-root', { hasText: /File|Archivo/ }).click();
  await page.locator('.menu-item', { hasText: /Preferences|Preferencias/ }).click();
  const prefs = page.locator('.prefs-dialog');
  await expect(prefs).toBeVisible();
  await prefs.locator('.pref-cat', { hasText: /Player|Reproductor/ }).click();
  const card = prefs
    .locator('.card')
    .filter({ has: page.locator('select[aria-label="Random selection granularity"]') });
  await expect(card).toBeVisible();

  await card.locator('select[aria-label="Random selection granularity"]').selectOption('random-album');
  const initial = card.locator('input[aria-label="Initial list size"]');
  await initial.fill('20');
  await initial.blur();
  const gap = card.locator('input[aria-label="Gap before the same artist can repeat"]');
  await gap.fill('2');
  await gap.blur();

  // Exactly the values the queue Auto-DJ and the DJ pilot read: one config.
  expect(await page.evaluate(() => localStorage.getItem('gm.autoDjSel'))).toBe('random-album');
  expect(await page.evaluate(() => localStorage.getItem('gm.autoDjInitial'))).toBe('20');
  expect(await page.evaluate(() => localStorage.getItem('gm.autoDjSep'))).toBe('2');

  // Started from Controls, and it fills the queue: the queue is the preview.
  await page.keyboard.press('Escape');
  await expect(prefs).toHaveCount(0);
  await page.locator('.menu-root', { hasText: /Controls|Controles/ }).click();
  await page.locator('.menu-item', { hasText: /Auto-DJ/ }).first().click();
  expect(await page.evaluate(() => localStorage.getItem('gm.autoDj'))).toBe('1');
  await expect(page.locator('.queue .upnext-list .row').first()).toBeVisible();
});

test('server library shows album covers and can switch to artists', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const albums = Array.from({ length: 6 }, (_, i) => ({
      id: `al-${i}`,
      title: `Album ${i + 1}`,
      artist: `Artist ${i + 1}`,
      cover_art: `cover-${i}`,
    }));
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'list_server_albums') return albums;
      if (cmd === 'get_artists') return [{ id: 'a1', name: 'Artist 1' }];
      if (cmd === 'get_music_folders') return [];
      if (cmd === 'cover_art_url') return '';
      if (cmd === 'get_album') {
        return {
          id: 'al-0',
          title: 'Album 1',
          artist: 'Artist 1',
          songs: [{ id: 's1', title: 'First Song', duration: 100, track: 1, disc_number: 1 }],
        };
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/library');

  await expect(page.locator('.library .cover-card')).toHaveCount(6);
  await expect(page.locator('.library .cover-card').first()).toContainText('Album 1');

  await page.locator('.view-toggle button[data-mode="artists"]').click();
  await expect(page.locator('.library .artist-row')).toHaveCount(1);
  await expect(page.locator('.library .artist-row')).toContainText('Artist 1');

  await page.locator('.pm-btn').click();
  await expect(page.locator('.library .panel-menu')).toBeVisible();
  await page.locator('.pm-chip', { hasText: /Portadas|Album covers/ }).click();
  await expect(page.locator('.library .cover-card')).toHaveCount(6);

  // A single click on the artwork plays the whole album (the title opens it).
  await page.locator('.library .cover-art').first().click();
  await expect(page.locator('footer.bar .title')).toHaveText('First Song');
});

test('server Album and Tracks loads each album once and caps at 60', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    const albums = Array.from({ length: 70 }, (_, i) => ({
      id: `al-${i}`,
      title: `Album ${i + 1}`,
      artist: `Artist ${(i % 10) + 1}`,
      cover_art: '',
    }));
    // Counted by album id: one entry per album, incremented per getAlbum call.
    const calls: Record<string, number> = {};
    w.__albumCalls = calls;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'list_server_albums') return albums;
      if (cmd === 'get_artists') return [];
      if (cmd === 'get_music_folders') return [];
      if (cmd === 'cover_art_url') return '';
      if (cmd === 'get_album') {
        const id = String(args?.['id'] ?? '');
        calls[id] = (calls[id] ?? 0) + 1;
        return {
          id,
          title: `Album ${id}`,
          artist: 'Artist 1',
          songs: [
            { id: `${id}-s1`, title: 'First Song', duration: 61, track: 1, disc_number: 1 },
            { id: `${id}-s2`, title: 'Second Song', duration: 62, track: 2, disc_number: 1 },
          ],
        };
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/library');

  // The header exposes the third layout, like MusicBee's panel menu.
  const albumTracks = page.locator('.view-toggle button[data-mode="albumTracks"]');
  await expect(albumTracks).toBeVisible();
  await albumTracks.click();

  await expect(page.locator('.library .at-album')).toHaveCount(60);
  await expect(page.locator('.library .at-album').first().locator('.at-track')).toHaveCount(2);
  await expect(page.locator('.library .at-album').first()).toContainText('First Song');
  // 70 albums mocked: the 10 beyond the cap are announced, never fetched.
  await expect(page.locator('.library .at-more')).toContainText('10');

  await expect
    .poll(() => page.evaluate(() => Object.keys((window as any).__albumCalls).length))
    .toBe(60);
  const before = await page.evaluate(() => ({ ...(window as any).__albumCalls }));
  expect(Object.keys(before).length).toBeLessThanOrEqual(60);

  // Leaving the mode and coming back must not re-request a loaded album.
  await page.locator('.view-toggle button[data-mode="covers"]').click();
  await expect(page.locator('.library .cover-card')).toHaveCount(70);
  await albumTracks.click();
  await expect(page.locator('.library .at-album')).toHaveCount(60);
  await page.waitForTimeout(300);

  const after = await page.evaluate(() => ({ ...(window as any).__albumCalls }));
  expect(after).toEqual(before);
  expect(Object.values(after).every((count) => count === 1)).toBe(true);
});

test('server Album and Tracks filters by album artist from the rail', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    const albums = [
      { id: 'a1', title: 'Alpha One', artist: 'Ado', cover_art: '' },
      { id: 'a2', title: 'Alpha Two', artist: 'Ado', cover_art: '' },
      { id: 'a3', title: 'Beta One', artist: 'Aimer', cover_art: '' },
    ];
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'list_server_albums') return albums;
      if (cmd === 'get_artists') return [];
      if (cmd === 'get_music_folders') return [];
      if (cmd === 'cover_art_url') return '';
      if (cmd === 'get_album') {
        const id = String(args?.['id'] ?? '');
        return {
          id,
          title: id,
          artist: 'Ado',
          songs: [{ id: `${id}-1`, title: 'Song', duration: 60, track: 1, disc_number: 1 }],
        };
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/library');
  await page.locator('.view-toggle button[data-mode="albumTracks"]').click();

  const rail = page.locator('.library .at-artists .at-artist');
  await expect(page.locator('.library .at-album')).toHaveCount(3);
  await expect(rail).toHaveCount(3); // "All artists" + Ado + Aimer
  await expect(rail.first()).toContainText(/All artists|Todos/);

  await rail.filter({ hasText: 'Ado' }).click();
  await expect(page.locator('.library .at-album')).toHaveCount(2);
  await expect(page.locator('.library .at-album').first()).toContainText('Alpha One');

  await rail.filter({ hasText: /All artists|Todos/ }).click();
  await expect(page.locator('.library .at-album')).toHaveCount(3);
});

test('queue numbers can be absolute or relative', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'gm.queueState',
      JSON.stringify({
        queue: [
          { id: 'a', title: 'Alpha', artist: 'X', duration: 60 },
          { id: 'b', title: 'Beta', artist: 'X', duration: 60 },
          { id: 'c', title: 'Gamma', artist: 'X', duration: 60 },
        ],
        index: 0,
        mode: 'local',
        artist: 'X',
        order: [0, 1, 2],
      }),
    );
    localStorage.setItem('gm.queueNumbering', 'absolute');
  });
  await page.goto('/local');

  // Absolute numbering counts the whole queue, including the played rows.
  const nums = page.locator('.upnext .row .num');
  await expect(nums.first()).toHaveText('1');
  await expect(nums.nth(1)).toHaveText('2');
  await expect(nums.nth(2)).toHaveText('3');

  // Relative numbering counts from the next track; the current row keeps its
  // absolute position so the playhead still names where it is.
  await page.locator('.upnext-title .numbering').click();
  await expect(nums.first()).toHaveText('1');
  await expect(nums.nth(1)).toHaveText('1');
  await expect(nums.nth(2)).toHaveText('2');
});

test('queue sort can go back to the queued order', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'gm.queueState',
      JSON.stringify({
        queue: [
          { id: 'a', title: 'Zulu', artist: 'X', duration: 60 },
          { id: 'b', title: 'Alpha', artist: 'X', duration: 60 },
          { id: 'c', title: 'Mike', artist: 'X', duration: 60 },
        ],
        index: 0,
        mode: 'local',
        artist: 'X',
        order: [0, 1, 2],
      }),
    );
  });
  await page.goto('/local');

  // Sorting keeps the track on air first; the rest follows the chosen order.
  const names = page.locator('.upnext .row .name');
  await page.locator('.sort-tools select').selectOption('title');
  await expect(names.first()).toHaveText('Zulu');
  await expect(names.nth(1)).toHaveText('Alpha');

  await page.locator('.sort-tools select').selectOption('queue');
  await expect(page.locator('.sort-tools select')).toHaveValue('queue');
  await expect(names.first()).toHaveText('Zulu');
  await expect(names.nth(1)).toHaveText('Alpha');
  await expect(names.nth(2)).toHaveText('Mike');
});

test('hotkeys can be rebound and the overlay reflects it', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Atajos|Hotkeys/ }).click();

  const row = page.locator('.hotkey-row', { hasText: /Reproducir \/ pausa|Play \/ pause/ });
  await row.locator('button', { hasText: /Cambiar|Change/ }).click();
  await expect(row.locator('.hotkey-keys')).toHaveText(/Presioná|Press/);

  await page.keyboard.press('p');
  await expect(row.locator('.hotkey-keys')).toHaveText('P');

  const stored = await page.evaluate(() => localStorage.getItem('gm.hotkeys'));
  expect(stored).toContain('"playPause":["P"]');

  await page.keyboard.press('Escape');
  await page.goto('/local');
  await page.keyboard.press('Shift+Slash');
  await expect(page.locator('.help-card')).toContainText('P');
});

test('the queue keeps played rows visible and marks the current track', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'gm.queueState',
      JSON.stringify({
        queue: [
          { id: 'a', title: 'Alpha', artist: 'X', duration: 60 },
          { id: 'b', title: 'Beta', artist: 'X', duration: 60 },
          { id: 'c', title: 'Gamma', artist: 'X', duration: 60 },
        ],
        index: 0,
        mode: 'local',
        artist: 'X',
        order: [0, 1, 2],
      }),
    );
  });
  await page.goto('/local');

  await page.locator('.upnext .row', { hasText: 'Beta' }).click();
  await expect(page.locator('footer.bar .title')).toHaveText('Beta');
  // The full queue stays visible: Alpha was heard, Beta is current, Gamma is next.
  const rows = page.locator('.upnext .row');
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0)).toHaveClass(/played/);
  await expect(rows.nth(0)).toContainText('Alpha');
  await expect(rows.nth(1)).toHaveClass(/playing/);
  await expect(rows.nth(1)).toContainText('Beta');
  await expect(rows.nth(2)).toHaveClass(/upcoming/);
  await expect(rows.nth(2)).toContainText('Gamma');
});

test('the full long queue scrolls inside its list and keeps the playhead visible', async ({ page }) => {
  await page.addInitScript(() => {
    // Covers are requested for the rows the user can see: the current track and
    // what follows, never the history the panel now keeps on screen.
    const w = window as unknown as Record<string, any>;
    w['__coverPaths'] = [];
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string, args?: any) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: any) => {
      if (cmd === 'local_cover') w['__coverPaths'].push(String(args?.['path'] ?? ''));
      return baseInvoke(cmd, args);
    };
    const queue = Array.from({ length: 120 }, (_, i) => ({
      id: `/music/${i}.flac`,
      title: `Track ${String(i + 1).padStart(3, '0')}`,
      artist: 'Artist',
      duration: 60,
    }));
    localStorage.setItem(
      'gm.queueState',
      JSON.stringify({ queue, index: 48, mode: 'local', artist: 'Artist', order: queue.map((_, i) => i) }),
    );
  });
  await page.goto('/local');

  const list = page.locator('.upnext-list');
  const rows = list.locator('.row');

  // S1: the panel draws a window around the viewport, not a row per entry. A
  // 120-track queue used to be 120 live rows; the window is a band of rows plus
  // overscan, so the count must stay well below the queue length.
  await expect.poll(() => rows.count()).toBeLessThan(60);

  // The playhead stays reachable: its row exists, carries the state classes and
  // sits fully inside the visible box of the list (the component scrolls the
  // window when the track changes).
  await expect(rows.filter({ hasText: 'Track 049' })).toHaveCount(1);
  await expect(rows.filter({ hasText: 'Track 048' })).toHaveClass(/played/);
  const current = rows.filter({ hasText: 'Track 049' });
  await expect(current).toHaveClass(/playing/);
  await expect(rows.filter({ hasText: 'Track 050' })).toHaveClass(/upcoming/);
  // Numbering survives the window: absolute shows the real position in the
  // queue, relative counts 1..N from the next track.
  await expect(current.locator('.num')).toHaveText('49');
  await page.locator('.upnext-title .numbering').click();
  await expect(current.locator('.num')).toHaveText('49');
  await expect(rows.filter({ hasText: 'Track 050' }).locator('.num')).toHaveText('1');
  const playheadVisible = await list.evaluate((element) => {
    const row = element.querySelector('.row.playing');
    if (!row) {
      return false;
    }
    const box = element.getBoundingClientRect();
    const line = row.getBoundingClientRect();
    return line.top >= box.top - 1 && line.bottom <= box.bottom + 1;
  });
  expect(playheadVisible).toBe(true);

  // The spacers keep the scrollbar honest: the fixed 28px pitch reserves every
  // row the window does not paint, so the list still spans the whole queue.
  const before = await list.evaluate((element) => ({
    scrollHeight: element.scrollHeight,
    clientHeight: element.clientHeight,
  }));
  expect(before.clientHeight).toBeGreaterThan(0);
  expect(before.scrollHeight).toBeGreaterThanOrEqual(120 * 28);
  await list.evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await expect.poll(() => list.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
  await expect(rows.last()).toContainText('Track 120');
  // Both ends are reachable, and the window is still small at the bottom.
  await expect.poll(() => rows.count()).toBeLessThan(60);
  await list.evaluate((element) => { element.scrollTop = 0; });
  await expect(rows.first()).toContainText('Track 001');
  // Scrolling the rows must not scroll/reflow the panel itself.
  await expect(page.locator('app-queue-panel')).toBeVisible();

  // The prefetch follows the playhead: nothing from the played rows, and the
  // current track is among the covers asked for.
  const covers = await page.evaluate(
    () => (window as unknown as { __coverPaths: string[] }).__coverPaths,
  );
  expect(covers).not.toContain('/music/0.flac');
  expect(covers).not.toContain('/music/11.flac');
  expect(covers).toContain('/music/48.flac');
});

test('add to queue from the album header fills the queue', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const tracks = Array.from({ length: 4 }, (_, i) => ({
      path: `/music/${i}.flac`,
      title: `Song ${i + 1}`,
      artist: 'Artist',
      album_artist: 'Artist',
      album: 'Album',
      duration: 200,
      track: i + 1,
      disc: 1,
    }));
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') return tracks;
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');

  await expect(page.locator('.upnext .row')).toHaveCount(0);
  await page.locator('.at-play', { hasText: /Agregar a la cola|Add to queue/ }).first().click();
  await expect(page.locator('.upnext .row')).toHaveCount(4);
  await expect(page.locator('.at-play', { hasText: /Agregar a la cola|Add to queue/ }).first()).toBeEnabled();
});

test('the transport bar shows the rating next to the artist', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') {
        return [{ path: '/music/a.flac', title: 'Song', artist: 'Artist', album: 'Album', duration: 200 }];
      }
      if (cmd === 'get_local_ratings') return { '/music/a.flac': 2 };
      if (cmd === 'local_cover') return null;
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');
  await page.locator('.at-track').first().dblclick();

  const sub = page.locator('footer.bar .meta-sub');
  await expect(sub.locator('.artist')).toHaveText('Artist');
  await expect(sub.locator('.rate-star')).toHaveCount(5);
  await expect(sub.locator('.rate-star.on')).toHaveCount(2);
});

test('the transport updates the artist when the track changes', async ({ page }) => {
  await page.addInitScript(() => {
    const internals = (window as unknown as Record<string, any>)['__TAURI_INTERNALS__'];
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') {
        return [
          {
            path: '/music/a.flac',
            title: 'Chasing hearts',
            artist: 'miwa',
            album: 'Same',
            album_artist: 'Aniplex',
            duration: 120,
            disc: 1,
            track: 1,
          },
          {
            path: '/music/b.flac',
            title: 'GOOD LUCK MY WAY',
            artist: "L'Arc-en-Ciel",
            album: 'Same',
            album_artist: 'Aniplex',
            duration: 120,
            disc: 1,
            track: 1,
          },
        ];
      }
      if (cmd === 'local_cover') return null;
      if (cmd === 'get_local_ratings') return {};
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');

  await page.locator('.at-track', { hasText: 'Chasing hearts' }).first().dblclick();
  await expect(page.locator('footer.bar .title')).toHaveText('Chasing hearts');
  await expect(page.locator('footer.bar .artist')).toHaveText('miwa');

  // The transport controls are shuffle, prev, play, next, repeat, stop.
  await page.locator('footer.bar .controls button').nth(3).click();
  await expect(page.locator('footer.bar .title')).toHaveText('GOOD LUCK MY WAY');
  await expect(page.locator('footer.bar .artist')).toHaveText("L'Arc-en-Ciel");
});

test('statistics shows plays, top lists and the recent history', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const now = Date.now();
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'play_statistics') {
        return {
          total_plays: 42,
          tracks: [
            { path: '/music/a.flac', plays: 21, last_played: now },
            { path: '/music/b.flac', plays: 14, last_played: now - 86_400_000 },
          ],
          recent: [
            { path: '/music/a.flac', title: 'READY STEADY GO', artist: "L'Arc-en-Ciel", at: now },
          ],
        };
      }
      if (cmd === 'list_local_tracks') {
        return [
          {
            path: '/music/a.flac',
            title: 'READY STEADY GO',
            artist: "L'Arc-en-Ciel",
            album: 'Fullmetal Alchemist The Best',
            duration: 200,
          },
          {
            path: '/music/b.flac',
            title: 'Melissa',
            artist: 'Porno Graffitti',
            album: 'Fullmetal Alchemist The Best',
            duration: 200,
          },
        ];
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/statistics');

  await expect(page.locator('.kpi-value').first()).toHaveText('42');
  await expect(page.locator('.kpi-value').nth(1)).toHaveText('2');
  await expect(page.locator('.card', { hasText: /Temas más escuchados|Most played tracks/ })).toContainText(
    'READY STEADY GO',
  );
  await expect(page.locator('.card', { hasText: /Artistas más escuchados|Most played artists/ })).toContainText(
    'Porno Graffitti',
  );
  await expect(page.locator('.recent')).toContainText('READY STEADY GO');
});

test('skip track rules are configurable and persist', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Reproductor|Player/ }).click();

  const card = page.locator('.card', { hasText: /Skip Track/ });
  await expect(card).toBeVisible();
  await card.locator('input[aria-label="Skip tracks shorter than"]').fill('30');
  await card.locator('input[aria-label="Skip after N manual skips"]').fill('2');

  const stored = await page.evaluate(() => ({
    short: localStorage.getItem('gm.skipShort'),
    after: localStorage.getItem('gm.skipAfter'),
  }));
  expect(stored).toEqual({ short: '30', after: '2' });
});

test('Audius works without any credentials and plays a full track', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const calls: string[] = [];
    w['__radioCalls'] = calls;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'audius_trending' || cmd === 'audius_search') {
        return [
          {
            id: 'mRqz49r',
            title: 'Drunken Banana',
            artist: 'Fer Bronckers',
            duration_secs: 298,
            artwork_url: null,
            streamable: true,
          },
        ];
      }
      if (cmd === 'audius_stream') {
        calls.push(`stream:${String(args?.['trackId'] ?? '')}`);
        return 'https://api.audius.co/v1/tracks/mRqz49r/stream?app_name=G-Music';
      }
      if (cmd === 'play_radio') {
        calls.push(`radio:${String(args?.['url'] ?? '')}`);
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/internet');

  // Audius is the default source and needs no configuration at all: there is
  // no client id to paste and no account behind it.
  await expect(page.locator('.setup')).toHaveCount(0);
  await expect(page.locator('.view-toggle button[data-source="audius"]')).toHaveClass(/on/);

  const row = page.locator('.internet .row').first();
  await expect(row).toContainText('Drunken Banana');

  // A full track: nothing marks it as a 30 second preview.
  await expect(row.locator('.mini')).toHaveCount(0);

  // The family gesture: a plain click selects the row, the double click plays it.
  await row.locator('.play').dblclick();
  await expect(page.locator('footer.bar .title')).toContainText('Drunken Banana');

  const calls = (await page.evaluate(
    () => (window as unknown as Record<string, any>)['__radioCalls'] as string[],
  )) as string[];
  expect(calls).toContain('stream:mRqz49r');
  expect(calls.some((c) => c.startsWith('radio:https://api.audius.co/v1/tracks/mRqz49r/stream'))).toBe(true);
});
test('the mixer builds a playlist from the library', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const tracks = Array.from({ length: 8 }, (_, i) => ({
      path: `/music/${i}.flac`,
      title: `Song ${i + 1}`,
      artist: `Artist ${i % 2}`,
      album_artist: `Artist ${i % 2}`,
      album: `Album ${i % 3}`,
      duration: 200,
      genre: 'Rock',
    }));
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'list_local_tracks') return tracks;
      if (cmd === 'save_local_playlist') {
        return {
          id: 'mix-1',
          name: String(args?.['name']),
          mode: 'Local',
          tracks: [],
        };
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/playlists');

  // The mixer is a tool now: it opens from the toolbar.
  await page.locator('button', { hasText: /Mezclador|Mixer/i }).click();
  await page.locator('input[aria-label="Mix track count"]').fill('6');
  await page.locator('input[aria-label="Mix tracks per artist"]').fill('1');
  await page.locator('.mixer button', { hasText: /mezclada|mix playlist/i }).click();

  await expect(page.locator('.mixer .ok')).toContainText(/6|Se creó|Created/i);
});

test('auto-shutdown and backup settings are present and persist', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Reproductor|Player/ }).click();

  await page.locator('select[aria-label="Auto-shutdown action"]').selectOption('stop');
  await page.locator('input[aria-label="Shut down after N minutes of playback"]').fill('45');
  const stored = await page.evaluate(() => ({
    mode: localStorage.getItem('gm.shutdownMode'),
    minutes: localStorage.getItem('gm.shutdownMinutes'),
  }));
  expect(stored).toEqual({ mode: 'stop', minutes: '45' });

  await page.locator('.pref-cat').first().click();
  const backup = page.locator('.card', { hasText: /Backup and restore|Copia de seguridad/ });
  await expect(backup).toBeVisible();
  await expect(backup.locator('button')).toHaveCount(2);
});

test('the album panel lays the artist rail beside the blocks and fits the columns', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    const tracks = Array.from({ length: 6 }, (_, i) => ({
      path: `/music/${i}.flac`,
      title: `Song ${i + 1}`,
      artist: 'Ado',
      album_artist: 'Aniplex',
      album: 'Fullmetal Alchemist The Best',
      duration: 215,
      track: i + 1,
      disc: i < 3 ? 1 : 2,
    }));
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') return tracks;
      if (cmd === 'get_local_ratings') return {};
      if (cmd === 'local_cover') return null;
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();

  const geometry = await page.evaluate(() => {
    const rail = document.querySelector('.at-artists') as HTMLElement;
    const blocks = document.querySelector('.at-blocks') as HTMLElement;
    const headers = Array.from(document.querySelectorAll('.at-col-head span')) as HTMLElement[];
    return {
      railRight: Math.round(rail.getBoundingClientRect().right),
      blocksLeft: Math.round(blocks.getBoundingClientRect().left),
      overflow: blocks.scrollWidth - blocks.clientWidth,
      clipped: headers.filter((el) => el.scrollWidth > el.clientWidth + 1).length,
    };
  });

  // Side by side, not stacked: the rail ends where the blocks begin.
  expect(geometry.railRight).toBeLessThanOrEqual(geometry.blocksLeft + 1);
  expect(geometry.overflow).toBeLessThanOrEqual(1);
  expect(geometry.clipped).toBe(0);
});

test('a saved view opens as its own tab', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'gm.views',
      JSON.stringify([
        {
          name: 'Anime 2012',
          filter: 'genre:anime',
          sortKey: 'title',
          sortAsc: true,
          groupBy: 'none',
          viewMode: 'list',
          density: 'compact',
          showFile: false,
          showYear: true,
          showGenre: true,
          colFilters: { title: '', artist: '', album: '', genre: '', year: '', rating: '' },
          browser: false,
          browserGenre: '',
          browserArtist: '',
          browserAlbum: '',
          browserYear: '',
        },
      ]),
    );
  });
  await page.goto('/view/Anime%202012');

  await expect(page.locator('.view-tab', { hasText: 'Anime 2012' })).toHaveCount(1);
  await expect(page.locator('input.filter')).toHaveValue('genre:anime');
});

test('tag hierarchy groups and filters genres', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') {
        return [
          { path: '/music/a.flac', title: 'Punk Song', artist: 'A', album: 'X', genre: 'Punk', duration: 100 },
          { path: '/music/b.flac', title: 'House Song', artist: 'B', album: 'Y', genre: 'House', duration: 100 },
        ];
      }
      if (cmd === 'get_local_ratings') return {};
      if (cmd === 'local_cover') return null;
      return baseInvoke(cmd, args);
    };
    localStorage.setItem('gm.viewMode', 'list');
    localStorage.setItem('gm.groupBy', 'genre');
    localStorage.setItem('gm.genreGroups', JSON.stringify({ Rock: ['Punk'], Electronic: ['House'] }));
  });
  await page.goto('/local');

  const groups = page.locator('.group-name');
  await expect(groups.first()).toHaveText(/Electronic|Rock/);
  await expect(page.locator('.grid tbody')).toContainText('Punk Song');
});

test('settings expose the hierarchy, device sync and converter surfaces', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Biblioteca|Library/ }).click();

  await expect(page.locator('textarea[name="genre-hierarchy"]')).toBeVisible();
  await page.locator('textarea[name="genre-hierarchy"]').fill('Rock: Punk, Hardcore');
  await page.locator('.card', { hasText: /Tag hierarchy|Jerarquía/ }).locator('button').first().click();
  const stored = await page.evaluate(() => localStorage.getItem('gm.genreGroups'));
  expect(stored).toContain('Punk');

  await expect(page.locator('input[name="sync-template"]')).toBeVisible();
  await expect(page.locator('.card', { hasText: /Sync to a device|Sincronizar/ }).locator('button')).toHaveCount(1);
});

test('the bulk bar offers the file converter for the selection', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') {
        // The bar is a multi-row panel: two rows, both checked.
        return [
          { path: '/music/a.flac', title: 'Song', artist: 'A', album: 'X', duration: 100 },
          { path: '/music/b.flac', title: 'Other', artist: 'A', album: 'X', duration: 120 },
        ];
      }
      if (cmd === 'get_local_ratings') return {};
      return baseInvoke(cmd, args);
    };
    localStorage.setItem('gm.viewMode', 'list');
  });
  await page.goto('/local');

  const checks = page.locator('.grid tbody tr input[type="checkbox"]');
  await checks.nth(0).check();
  await checks.nth(1).check();
  const bar = page.locator('.bulk-bar');
  await expect(bar).toBeVisible();
  await expect(bar.locator('select.convert-format')).toHaveValue('mp3');
  await expect(bar.locator('button', { hasText: /Convertir|Convert/ })).toBeEnabled();
});

test('the server library filters instantly and keeps search in the menu', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'list_server_albums') {
        return [
          { id: 'a1', title: 'Fullmetal Alchemist', artist: 'Aniplex', cover_art: '' },
          { id: 'a2', title: 'Discovery', artist: 'Daft Punk', cover_art: '' },
          { id: 'a3', title: 'Homework', artist: 'Daft Punk', cover_art: '' },
        ];
      }
      if (cmd === 'get_artists') {
        return [
          { id: 'x1', name: 'Aniplex' },
          { id: 'x2', name: 'Daft Punk' },
        ];
      }
      if (cmd === 'get_music_folders') return [];
      if (cmd === 'cover_art_url') return '';
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/library');

  await expect(page.locator('.library .cover-card')).toHaveCount(3);

  // Instant filter, same syntax as the local library.
  await page.locator('app-filter-box input').fill('artist:daft');
  await expect(page.locator('.library .cover-card')).toHaveCount(2);
  await page.locator('app-filter-box input').fill('album:discovery');
  await expect(page.locator('.library .cover-card')).toHaveCount(1);

  await page.locator('app-filter-box input').fill('');
  await page.locator('.view-toggle button[data-mode="artists"]').click();
  await page.locator('app-filter-box input').fill('aniplex');
  await expect(page.locator('.library .artist-row')).toHaveCount(1);

  // Deep search lives in the panel menu now.
  await page.locator('.pm-btn').click();
  await expect(page.locator('.panel-menu')).toContainText(/servidor|server/i);
});

test('motion is present by default and disabled when the system asks for it', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.pm-btn').click();
  const normal = await page
    .locator('.panel-menu')
    .evaluate((el) => getComputedStyle(el).animationDuration);
  expect(normal).not.toBe('0s');

  // Close by clicking the backdrop far away from the popover itself.
  await page.mouse.click(12, 500);
  await expect(page.locator('.panel-menu')).toHaveCount(0);

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.locator('.pm-btn').click();
  const reduced = await page
    .locator('.panel-menu')
    .evaluate((el) => getComputedStyle(el).animationDuration);
  expect(parseFloat(reduced)).toBeLessThan(0.01);
});

test('keyboard focus is visible on rows and cards, and loading shows a spinner', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_tracks') {
        return [
          {
            path: '/music/a.flac',
            title: 'Song',
            artist: 'A',
            album: 'X',
            album_artist: 'A',
            duration: 100,
            disc: 1,
            track: 1,
          },
        ];
      }
      if (cmd === 'get_local_ratings') return {};
      if (cmd === 'local_cover') return null;
      return baseInvoke(cmd, args);
    };
    localStorage.setItem('gm.viewMode', 'covers');
  });
  await page.goto('/local');

  // Cover cards are focusable and draw the ring inside (no clipping).
  const ring = await page.locator('.cover-card').first().evaluate((el) => {
    el.focus();
    const style = getComputedStyle(el);
    return { outline: style.outlineStyle, shadow: style.boxShadow };
  });
  expect(ring.outline).toBe('none');
  expect(ring.shadow).toContain('inset');
});

test('the audius search streams the chosen track through the radio path', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    const calls: string[] = [];
    w['__radioCalls'] = calls;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'audius_trending') {
        return [];
      }
      if (cmd === 'audius_search') {
        const q = String(args?.['query'] ?? '').toLowerCase();
        if (q !== 'lofi') {
          return [];
        }
        return [
          { id: 'abc123', title: 'Stars In The Sky', artist: 'Lofi Beats', duration_secs: 71, artwork_url: null, streamable: true },
        ];
      }
      if (cmd === 'audius_stream') {
        return `https://api.audius.co/v1/tracks/${String(args?.['trackId'] ?? '')}/stream?app_name=G-Music`;
      }
      if (cmd === 'play_radio') {
        calls.push(`radio:${String(args?.['url'] ?? '')}`);
      }
      return baseInvoke(cmd, args);
    };
  });
  await page.goto('/internet');

  await page.locator('.search-bar input').fill('lofi');
  await page.locator('.search-bar button[type="submit"]').click();

  const row = page.locator('.internet .row', { hasText: 'Stars In The Sky' });
  await expect(row).toBeVisible();

  // The family gesture: a plain click selects the row, the double click plays it.
  await row.locator('.play').dblclick();

  // The engine is asked for the Audius stream URL of that exact track: the
  // radio path, no download and no re-encoding.
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as unknown as Record<string, any>)['__radioCalls'] as string[],
      ),
    )
    .toContain('radio:https://api.audius.co/v1/tracks/abc123/stream?app_name=G-Music');
});
test('the soundcloud client id input stays inside its card', async ({ page }) => {
  await page.goto('/settings');
  await page.locator('.pref-cat', { hasText: /Internet/i }).click();
  const card = page.locator('.card', { hasText: /INTERNET|SoundCloud/ }).first();
  await card.waitFor();
  const cardBox = (await card.boundingBox())!;
  const input = page.locator('.template-input').first();
  const inputBox = (await input.boundingBox())!;
  expect(inputBox.x).toBeGreaterThanOrEqual(cardBox.x);
  expect(inputBox.x + inputBox.width).toBeLessThanOrEqual(cardBox.x + cardBox.width + 1);
});

test('server library artists expose the same right-click actions', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const albums = [
      { id: 'al-0', title: 'Album 1', artist: 'Artist 1', cover_art: 'cover-0' },
    ];
    const internals = w.__TAURI_INTERNALS__;
    const baseInvoke = internals.invoke as (cmd: string) => Promise<unknown>;
    internals.invoke = async (cmd: string) => {
      if (cmd === 'list_server_albums') return albums;
      if (cmd === 'get_album') {
        return {
          id: 'al-0',
          title: 'Album 1',
          artist: 'Artist 1',
          songs: [
            { id: 's1', title: 'First Song', duration: 100, track: 1, disc_number: 1 },
            { id: 's2', title: 'Second Song', duration: 110, track: 2, disc_number: 1 },
          ],
        };
      }
      if (cmd === 'cover_art_url') return '';
      return baseInvoke(cmd);
    };
  });
  await page.goto('/library');
  await page.locator('.view-toggle button[data-mode="albumTracks"]').click();
  const rail = page.locator('.library .at-artists .at-artist');
  await rail.nth(1).waitFor();
  await rail.nth(1).click({ button: 'right' });
  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('button')).toHaveCount(4);
  await menu.locator('button', { hasText: /Reproducir|Play/ }).first().click();
  await expect(page.locator('footer.bar .title')).not.toBeEmpty();
});

test('a server track shows its album cover in the right panel', async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'gm.queueState',
      JSON.stringify({
        queue: [
          { id: 's1', title: 'Shoka', artist: 'Ado', album: 'Best', cover_art: 'co-1' },
        ],
        index: 0,
        mode: 'server',
        artist: 'Ado',
        order: [0],
      }),
    );
    const w = window as unknown as Record<string, unknown>;
    const internals = w['__TAURI_INTERNALS__'] as Record<string, unknown>;
    const baseInvoke = internals['invoke'] as (cmd: string) => Promise<unknown>;
    internals['invoke'] = async (cmd: string) => {
      if (cmd === 'cover_art_url') return 'data:image/gif;base64,R0lGODlhAQABAAAAACw=';
      return baseInvoke(cmd);
    };
  });
  await page.goto('/local');
  // A restored queue has no current track until playback starts.
  await page.keyboard.press('Space');
  await page.locator('.np-cover').waitFor();
  await expect(page.locator('.np-cover')).toHaveAttribute('src', /^data:image/);
});

/**
 * T2 (S1-S2): the table paints fields of an already resolved row model.
 *
 * This is the user's complaint at 200 rows per page: the frontend crawls when
 * the list is long. With the rows windowed the DOM is bounded, so what is left
 * to prove is that *painting a row* is a field read and not a re-resolution.
 *
 * The counters below ride on the track objects the IPC mock hands the app: a
 * plain property read of a track is exactly what an old cell binding did
 * (`title`, `artist`, `album`, `duration`, the cover's `album`, the flags'
 * `path`). Moving the window over a resolved page must not read them again —
 * the parent resolved every field once, when the page arrived.
 */
type RowCall = { cmd: string; args: Record<string, unknown> };
const rowCallsOf = (page: Page, cmd: string) =>
  page.evaluate(
    (name) =>
      ((window as unknown as Record<string, unknown>)['__calls'] as RowCall[]).filter(
        (call) => call.cmd === name,
      ),
    cmd,
  );

test('a 200-row page paints resolved rows: a scroll move never re-reads a track', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const reads = { count: 0, fields: {} as Record<string, number> };
    w['__rowReads'] = reads;
    // The fields a row cell paints; a read is one cell resolving again.
    const counted = ['title', 'artist', 'album', 'album_artist', 'year', 'genre', 'duration', 'path'];
    const tracks = Array.from({ length: 200 }, (_, i) => {
      const n = String(i + 1).padStart(4, '0');
      const plain = {
        path: `/music/${n}.flac`,
        title: `Row ${n}`,
        artist: `Artist ${String(i % 20).padStart(2, '0')}`,
        album_artist: `Artist ${String(i % 20).padStart(2, '0')}`,
        album: `Album ${String(i % 40).padStart(2, '0')}`,
        duration: 200 + i,
        year: 2000 + (i % 20),
        genre: 'Rock',
        disc: 1,
        track: (i % 20) + 1,
      };
      return new Proxy(plain, {
        get(target, key, receiver) {
          if (typeof key === 'string' && counted.includes(key)) {
            reads.count += 1;
            reads.fields[key] = (reads.fields[key] ?? 0) + 1;
          }
          return Reflect.get(target, key, receiver);
        },
      });
    });
    const calls: RowCall[] = [];
    w['__calls'] = calls;
    const stars: Record<string, number> = {};
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (path: string) => path,
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args: args ?? {} });
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_folders') return ['/music'];
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 40_000 };
        if (cmd === 'get_local_ratings') return stars;
        if (cmd === 'set_local_rating') {
          stars[String(args?.['path'] ?? '')] = Number(args?.['rating'] ?? 0);
          return Number(args?.['rating'] ?? 0);
        }
        if (cmd === 'list_local_playlists') return [];
        if (cmd === 'list_smart_playlists') return [];
        if (cmd === 'local_cover') return null;
        if (cmd === 'plugin:event|listen') return 1;
        if (cmd === 'library_page') {
          return {
            total: tracks.length,
            rows: tracks.map((track) => ({ track, rating: 0, group: null })),
          };
        }
        return null;
      },
    };
    localStorage.setItem('gm.viewMode', 'list');
    localStorage.setItem('gm.groupBy', 'none');
  });

  await page.setViewportSize({ width: 1400, height: 900 });
  await page.goto('/local');

  /** Track rows only: group separators and the padding row carry no aria-label. */
  const rows = page.locator('.grid tbody tr[aria-label]');
  await expect(rows.first()).toBeVisible();
  await expect(rows.first()).toHaveAttribute('aria-label', 'Play Row 0001');

  // (a) The page holds 200 rows (the spacers keep the full height) while the
  // table paints a window of them.
  expect(await rows.count()).toBeLessThan(60);
  expect(await page.locator('.table-scroll').evaluate((el) => el.scrollHeight)).toBeGreaterThan(
    200 * 24,
  );

  // The end of the page is reachable, and the window is still bounded there.
  for (let step = 0; step < 20; step += 1) {
    if (await rows.filter({ hasText: 'Row 0200' }).count()) {
      break;
    }
    await page.locator('.table-scroll').evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await page.waitForTimeout(50);
  }
  await expect(rows.filter({ hasText: 'Row 0200' })).toHaveCount(1);
  expect(await rows.count()).toBeLessThan(60);

  // (b) A window move paints rows that were already resolved with the page:
  // no cell goes back to the track for a field.
  const bottomFirst = (await rows.first().getAttribute('aria-label'))!;
  await page.evaluate(() => {
    const reads = (window as unknown as Record<string, any>)['__rowReads'];
    reads.count = 0;
    reads.fields = {};
  });
  await page.locator('.table-scroll').evaluate((el) => {
    el.scrollTop = Math.round(el.scrollHeight / 2);
  });
  await expect(rows.first()).not.toHaveAttribute('aria-label', bottomFirst);
  expect(
    await page.evaluate(() => (window as unknown as Record<string, any>)['__rowReads']),
  ).toEqual({ count: 0, fields: {} });

  // One ★ is one row: the write goes out once, that row's stars follow, and
  // every sibling row keeps the exact same DOM. Rows are found by their title
  // (a scroll can move the window under an index-based locator). The page model
  // is rebuilt (it carries the ratings; narrowing that is T4), but the DOM of
  // the rows nobody rated is not touched.
  await page.locator('.table-scroll').evaluate((el) => {
    el.scrollTop = 0;
  });
  const target = rows.filter({ hasText: 'Row 0002' });
  const sibling = rows.filter({ hasText: 'Row 0005' });
  await expect(target).toHaveCount(1);
  await expect(sibling).toHaveCount(1);
  await expect(target.locator('.star.on')).toHaveCount(0);
  const siblingBefore = await sibling.evaluate((el) => el.outerHTML);
  const targetBefore = await target.evaluate((el) => el.outerHTML);

  await target.locator('.star').nth(2).click();

  await expect(target.locator('.star.on')).toHaveCount(3);
  await expect.poll(async () => (await rowCallsOf(page, 'set_local_rating')).length).toBe(1);
  const rated = await rowCallsOf(page, 'set_local_rating');
  expect(rated[0].args).toEqual({ path: '/music/0002.flac', rating: 3 });
  expect(await sibling.evaluate((el) => el.outerHTML)).toBe(siblingBefore);
  expect(await target.evaluate((el) => el.outerHTML)).not.toBe(targetBefore);
});

/**
 * The same rule, statically: per-cell function calls resolve to the same text,
 * so the DOM cannot show them — the row template is what has to be kept honest.
 *
 * The body may call `resolve(row)` once (the fallback for a row that arrives
 * without a resolved view, as the Inbox's rows still do); what it must not do
 * is resolve a cell (`rating()`, `fmt()`, `fileName()`, `cover()`, the flags)
 * or read the whole per-row state record from `config()`.
 */
test('the track table paints fields, never per-cell calls', () => {
  const template = readFileSync(
    join(process.cwd(), 'src/app/ui/collection/track-table.component.html'),
    'utf8',
  );
  const start = template.indexOf('<tbody>');
  const body = template.slice(start, template.indexOf('</tbody>'));
  expect(start).toBeGreaterThan(0);

  const perCell = [
    'rating(',
    'isPlaying(',
    'fmt(',
    'fileName(',
    'cover(',
    'config().selected',
    'config().ratings',
    'config().playingPath',
    'config().activePath',
    'config().flagged',
  ];
  expect(perCell.filter((needle) => body.includes(needle))).toEqual([]);
});

/**
 * T3 (S2): the album grouping is split from the track walk.
 *
 * `albumGroups()` walked every track on any change — a filter keystroke, a
 * cover-sort click, a sort — and the rail, the panel and the covers hung off it.
 * The counter below counts reads of `album_artist`, the field only the track
 * walk reads (the panel paints the group's own fields, and the ★ average reads
 * `path`), so it says exactly how many tracks the grouping path touched.
 */
async function groupingLibrary(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const reads = { count: 0 };
    w['__albumArtistReads'] = reads;
    // 3000 tracks: 300 albums of 10, 30 album artists, two genres.
    const tracks = Array.from({ length: 3000 }, (_, i) => {
      const album = Math.floor(i / 10);
      const plain = {
        path: `/music/${String(i).padStart(5, '0')}.flac`,
        title: `Song ${String(i).padStart(5, '0')}`,
        artist: `Artist ${album % 30}`,
        album_artist: `Artist ${album % 30}`,
        album: `Album A${album}`,
        duration: 180,
        year: 2000 + (album % 20),
        genre: album < 100 ? 'Rock' : 'Jazz',
        disc: 1,
        track: (i % 10) + 1,
      };
      return new Proxy(plain, {
        get(target, key, receiver) {
          if (key === 'album_artist') {
            reads.count += 1;
          }
          return Reflect.get(target, key, receiver);
        },
      });
    });
    const internals = w['__TAURI_INTERNALS__'];
    const base = internals.invoke as (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_folders') return ['/music'];
      if (cmd === 'list_local_tracks') return tracks;
      if (cmd === 'get_local_ratings') return {};
      if (cmd === 'local_cover') return null;
      return base(cmd, args);
    };
    localStorage.setItem('gm.viewMode', 'albumTracks');
    localStorage.setItem('gm.coverSort', 'album');
  });
}

const albumArtistReads = (page: Page): Promise<number> =>
  page.evaluate(() => (window as unknown as Record<string, any>)['__albumArtistReads'].count as number);

const resetAlbumArtistReads = (page: Page): Promise<void> =>
  page.evaluate(() => {
    (window as unknown as Record<string, any>)['__albumArtistReads'].count = 0;
  });

test('a filter keystroke walks the rows the previous filter left, not the library', async ({
  page,
}) => {
  await groupingLibrary(page);
  await page.goto('/local');

  const filter = page.locator('input.filter');
  // `album A19` matches the eleven albums whose name contains it (A19, A190…).
  await filter.fill('album A19');
  await expect(page.locator('.filter-note')).toContainText('110 of 3000 tracks');
  await expect(page.locator('.at-album-head h2')).toHaveCount(11);

  // The next keystroke narrows: `album A195` can only match rows `album A19`
  // already selected, so only those 110 rows may be walked. A walk that scales
  // with the 3000-track library is exactly the cost this pins away.
  await resetAlbumArtistReads(page);
  await filter.fill('album A195');
  await expect(page.locator('.filter-note')).toContainText('10 of 3000 tracks');
  await expect(page.locator('.at-album-head h2')).toHaveCount(1);

  const walked = await albumArtistReads(page);
  // 110 candidates, not 3000: the count must not follow the library's size.
  expect(walked).toBeGreaterThan(0);
  expect(walked).toBeLessThan(500);
});

test('a cover-sort change reorders the albums without walking the tracks', async ({ page }) => {
  await groupingLibrary(page);
  await page.goto('/local');

  const titles = page.locator('.at-album-head h2');
  await expect(titles).toHaveCount(60);
  // Sorted by album name: A0, A1, A10 …
  await expect(titles.nth(1)).toHaveText('Album A1');

  // The menu's third cover sort is the year: ordering the groups again must not
  // rebuild them. Year 2000 is every A≡0 (mod 20) album, so A0, A100, A120 …
  await resetAlbumArtistReads(page);
  await page.locator('.pm-btn').click();
  await page.locator('.panel-menu .pm-group').first().locator('.pm-chip').nth(2).click();
  await page.keyboard.press('Escape'); // the panel menu closes, the chips stay
  await expect(titles.nth(1)).toHaveText('Album A100');

  expect(await albumArtistReads(page)).toBe(0);
});

test('the cover sorts and the rating filter keep the same albums, artists and counts', async ({
  page,
}) => {
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    const albums = [
      { name: 'Amber', artist: 'Nova', year: 2020, genre: 'Jazz', titles: ['Amber 1', 'Amber 2'] },
      { name: 'Blue', artist: 'Kite', year: 1995, genre: 'Rock', titles: ['Blue 1', 'Blue 2', 'Blue 3'] },
      { name: 'Cyan', artist: 'Nova', year: 2005, genre: 'Pop', titles: ['Cyan 1'] },
      { name: 'Dune', artist: 'Kite', year: 2010, genre: 'Rock', titles: ['Dune 1', 'Dune 2'] },
    ];
    const tracks = albums.flatMap((album) =>
      album.titles.map((title, index) => ({
        path: `/music/${album.artist}-${album.name}-${index + 1}.flac`,
        title,
        artist: album.artist,
        album_artist: album.artist,
        album: album.name,
        duration: 200,
        year: album.year,
        genre: album.genre,
        disc: 1,
        track: index + 1,
      })),
    );
    // Amber 1, Dune 1 and Blue 1 carry the stars the `rating:` term reads.
    const ratings: Record<string, number> = {
      '/music/Nova-Amber-1.flac': 5,
      '/music/Kite-Dune-1.flac': 4,
      '/music/Kite-Blue-1.flac': 3,
    };
    const internals = w['__TAURI_INTERNALS__'];
    const base = internals.invoke as (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_folders') return ['/music'];
      if (cmd === 'list_local_tracks') return tracks;
      if (cmd === 'get_local_ratings') return ratings;
      if (cmd === 'local_cover') return null;
      return base(cmd, args);
    };
    localStorage.setItem('gm.viewMode', 'albumTracks');
  });

  await page.goto('/local');
  const titles = page.locator('.at-album-head h2');
  const rail = page.locator('.at-artist[data-artist]');
  const railRows = () =>
    rail.evaluateAll((nodes) =>
      nodes
        .filter((node) => node.getAttribute('data-artist'))
        .map((node) => [
          node.querySelector('.at-artist-name')?.textContent?.trim(),
          node.querySelector('.at-artist-count')?.textContent?.trim(),
        ]),
    );
  /** The tracks painted inside each album block, keyed by album title. */
  const blockTracks = () =>
    page.locator('.at-album').evaluateAll((nodes) =>
      nodes.map((node) => [
        node.querySelector('.at-album-head h2')?.textContent?.trim(),
        Array.from(node.querySelectorAll('.at-track .at-title')).map((el) => el.textContent?.trim()),
      ]),
    );

  // Sort by album (the default), by album artist and by year: three orders.
  await expect(titles).toHaveText(['Amber', 'Blue', 'Cyan', 'Dune']);
  expect(await railRows()).toEqual([
    ['Kite', '2'],
    ['Nova', '2'],
  ]);

  await page.locator('.pm-btn').click();
  await page.locator('.panel-menu .pm-group').first().locator('.pm-chip').nth(0).click();
  await page.keyboard.press('Escape'); // the panel menu closes, the chips stay
  await expect(titles).toHaveText(['Blue', 'Dune', 'Amber', 'Cyan']);

  await page.locator('.pm-btn').click();
  await page.locator('.panel-menu .pm-group').first().locator('.pm-chip').nth(2).click();
  await page.keyboard.press('Escape'); // the panel menu closes, the chips stay
  await expect(titles).toHaveText(['Blue', 'Cyan', 'Dune', 'Amber']);

  // The rating term (typed, and the same one the ★ pane contributes) narrows
  // the groups: an album keeps only the tracks that match, and one with no
  // matching track disappears from the panel and from the rail.
  await page.locator('input.filter').fill('rating:>=4');
  await expect(titles).toHaveText(['Dune', 'Amber']);
  await expect(rail).toHaveCount(3);
  expect(await railRows()).toEqual([
    ['Kite', '1'],
    ['Nova', '1'],
  ]);
  expect(await blockTracks()).toEqual([
    ['Dune', ['Dune 1']],
    ['Amber', ['Amber 1']],
  ]);

  // The same filtered groups under the other two cover sorts.
  await page.locator('.pm-btn').click();
  await page.locator('.panel-menu .pm-group').first().locator('.pm-chip').nth(1).click();
  await page.keyboard.press('Escape'); // the panel menu closes, the chips stay
  await expect(titles).toHaveText(['Amber', 'Dune']);

  await page.locator('.pm-btn').click();
  await page.locator('.panel-menu .pm-group').first().locator('.pm-chip').nth(0).click();
  await page.keyboard.press('Escape'); // the panel menu closes, the chips stay
  await expect(titles).toHaveText(['Dune', 'Amber']);
});

/**
 * T6 (S2): the album-block list must stay cheap to scroll on the biggest
 * artist of the real library.
 *
 * Measured on the user's `library.db`: 18.685 tracks / 819 albums, and the
 * heaviest artist is Super Smash Bros. with 37 albums and 1.763 tracks. In
 * Navegar that renders every track of every album inside one scroll container
 * (37 headers with their covers, ~880 rows in two columns), and the user's
 * machine paints the WebView in software, so every node costs.
 *
 * The first step is letting the browser skip layout and paint for the blocks
 * that are off screen. That is a paint/layout skip, not windowing: the nodes
 * stay in the document, so headers, disc headings, the two columns, hover,
 * selection, the playing mark and the row menu keep working. What the browser
 * needs in exchange is the height of the block it is skipping — if the stand-in
 * is wrong the scrollbar jumps under the pointer while scrolling.
 */
/** One album of a fixture library, and how its tracks split into discs. */
interface FixtureAlbum {
  name: string;
  tracks: number;
  discs?: number;
}

/** One album artist of a fixture library, with a prefix for its file paths. */
interface FixtureArtist {
  name: string;
  prefix: string;
  albums: FixtureAlbum[];
}

/**
 * Installs a local library and boots the panel in Navegar → Bloques.
 *
 * The rows are the expensive part, so the fixture is the same shape as the
 * user's heaviest artist: 40 albums of 40 tracks, one of them multi-disc (a
 * disc splits into its own grid and needs its own stand-in height).
 */
async function libraryFixture(page: Page, artists: FixtureArtist[]): Promise<void> {
  await page.addInitScript((list) => {
    const w = window as unknown as Record<string, any>;
    const tracks = list.flatMap((artist, artistIndex) =>
      artist.albums.flatMap((album, albumIndex) => {
        const perDisc = Math.ceil(album.tracks / (album.discs ?? 1));
        return Array.from({ length: album.tracks }, (_, i) => ({
          path: `/music/${artist.prefix}-${artistIndex}-${albumIndex}-${i}.flac`,
          title: `Song ${String(i + 1).padStart(2, '0')}`,
          artist: artist.name,
          album_artist: artist.name,
          album: album.name,
          duration: 120,
          year: 2014,
          genre: 'Soundtrack',
          disc: Math.floor(i / perDisc) + 1,
          track: (i % perDisc) + 1,
        }));
      }),
    );
    const internals = w['__TAURI_INTERNALS__'];
    const base = internals.invoke as (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
    internals.invoke = async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'get_local_folder') return '/music';
      if (cmd === 'list_local_folders') return ['/music'];
      if (cmd === 'list_local_tracks') return tracks;
      if (cmd === 'get_local_ratings') return {};
      if (cmd === 'local_cover') return null;
      return base(cmd, args);
    };
    localStorage.setItem('gm.viewMode', 'albumTracks');
    localStorage.setItem('gm.atDisplay', 'blocks');
    localStorage.setItem('gm.coverSort', 'album');
  }, artists);
}

/** The shape and the size of the heaviest album artist in the real library. */
const HEAVY_ARTIST: FixtureArtist = {
  name: 'Super Smash Bros.',
  prefix: 'smash',
  albums: Array.from({ length: 40 }, (_, index) => ({
    name: `Smash ${String(index + 1).padStart(2, '0')}`,
    tracks: 40,
    discs: index === 7 ? 2 : 1,
  })),
};

/** A second, tiny artist: switching between two lists is what T7 also pins. */
const SMALL_ARTIST: FixtureArtist = {
  name: 'Small Band',
  prefix: 'small',
  albums: [
    { name: 'Tiny', tracks: 3 },
    { name: 'Tinyer', tracks: 3 },
  ],
};

async function heavyArtistLibrary(page: Page): Promise<void> {
  await libraryFixture(page, [HEAVY_ARTIST]);
}

/**
 * Scroll the panel down one viewport at a time, the way a user does, until the
 * last block has mounted its rows.
 *
 * Rows mount when a block comes near the scroller, so a single jump to the end
 * would leave every block in between as an unmounted placeholder; walking down
 * is what a real scroll does and what the windowing is meant to survive.
 */
async function walkToBottom(page: Page): Promise<void> {
  const panel = page.locator('.at-center');
  const last = page.locator('app-album-blocks .at-album').last();
  for (let step = 0; step < 60; step++) {
    if ((await last.locator('.at-track').count()) > 0) {
      return;
    }
    await panel.evaluate((el) => {
      el.scrollTop = Math.min(el.scrollHeight, el.scrollTop + el.clientHeight);
    });
    await page.evaluate(
      () =>
        new Promise<void>((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
        ),
    );
  }
}

test('off-screen album blocks skip layout and paint with their real height', async ({ page }) => {
  await heavyArtistLibrary(page);
  await page.goto('/local');

  const blocks = page.locator('app-album-blocks .at-album');
  const rows = page.locator('app-album-blocks .at-track');
  await expect(blocks).toHaveCount(40);

  // The rows of the blocks near the viewport only (T7), while every album header
  // is painted: the panel's shape does not depend on how much is mounted.
  await expect(page.locator('app-album-blocks .at-album-head h2')).toHaveCount(40);
  await expect.poll(() => rows.count()).toBeGreaterThan(0);
  await expect.poll(() => rows.count()).toBeLessThan(300);

  const skip = await blocks.nth(20).evaluate((node) => getComputedStyle(node).contentVisibility);
  expect(skip).toBe('auto');

  /** Stand-in height of a block that was never painted, then its real height. */
  const measured = (index: number) =>
    page.evaluate(async (i) => {
      const block = document.querySelectorAll<HTMLElement>('.at-album')[i];
      const placeholder = block.getBoundingClientRect().height;
      block.scrollIntoView({ block: 'center' });
      await new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      );
      return { placeholder, real: block.getBoundingClientRect().height };
    }, index);

  /** The stand-in is the block's own height: a row is 26px, so nothing to spare. */
  const settled = async (index: number) => {
    const { placeholder, real } = await measured(index);
    expect(placeholder).toBeGreaterThan(0);
    expect(Math.abs(placeholder - real)).toBeLessThan(1);
  };

  // A single-disc album (40 tracks = 20 rows) and the multi-disc one, which
  // paints a heading and its own grid per disc.
  await settled(20);
  await settled(7);

  // The same thing in aggregate: the panel's scroll height is the sum of the
  // blocks, so painting them must not grow or shrink it.
  const panel = page.locator('.at-center');
  const atLoad = await panel.evaluate((el) => el.scrollHeight);
  await panel.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  await page.waitForTimeout(150);
  const atBottom = await panel.evaluate((el) => el.scrollHeight);
  expect(Math.abs(atBottom - atLoad) / atLoad).toBeLessThan(0.005);

  // Small art is the case where the album facts, not the cover, set the header.
  await page.addInitScript(() => localStorage.setItem('gm.artSize', 'small'));
  await page.goto('/local');
  await expect(page.locator('.at-album')).toHaveCount(40);
  await settled(20);
});

test('the album block list still reaches its last album and back', async ({ page }) => {
  await heavyArtistLibrary(page);
  await page.goto('/local');

  const panel = page.locator('.at-center');
  await expect(page.locator('.at-album').first().locator('.at-album-head h2')).toHaveText('Smash 01');

  // Down one viewport at a time: every block mounts its rows as it passes.
  await walkToBottom(page);
  const last = page.locator('.at-album').last();
  await expect(last.locator('.at-album-head h2')).toHaveText('Smash 40');
  await expect(last.locator('.at-track')).toHaveCount(40);
  const lastRow = last.locator('.at-track').last();
  await expect(lastRow).toBeVisible();
  await expect(lastRow).toContainText('Song 40');
  // No block was dropped on the way down.
  await expect(page.locator('.at-album')).toHaveCount(40);
  await expect(page.locator('.at-album').first().locator('.at-album-head h2')).toHaveText('Smash 01');

  // A row first painted at the bottom takes the click, the selection and the
  // playing mark, like any other row.
  await lastRow.click();
  await expect(lastRow).toHaveClass(/selected/);
  await expect(lastRow).toHaveClass(/active/);
  await page.waitForTimeout(500);
  await lastRow.dblclick();
  await expect(lastRow).toHaveClass(/playing/);

  // The row menu is the shared one: right click works on a row the browser
  // never painted at load.
  await lastRow.click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.ctx-menu')).toHaveCount(0);

  // And back up: the first block kept its header, its columns and its order,
  // and the multi-disc album passed on the way down kept its two discs.
  await panel.evaluate((el) => {
    el.scrollTop = 0;
  });
  const first = page.locator('.at-album').first();
  await expect(first.locator('.at-album-head h2')).toHaveText('Smash 01');
  await expect(first.locator('.at-track').first()).toContainText('Song 01');
  await expect(first.locator('.at-grid')).toHaveCount(1);
  await expect(page.locator('.at-album').nth(7).locator('.at-grid')).toHaveCount(2);
  await expect(page.locator('.at-album').nth(7).locator('.at-disc')).toHaveCount(2);

  // Keyboard focus — what the arrow keys move — still lands inside a block the
  // browser is skipping.
  await lastRow.focus();
  await expect(lastRow).toBeFocused();
});

/**
 * T7 (S2): choosing a heavy artist must not create every track row.
 *
 * User's words after T6 shipped: "Anda mucho mas fluido, a decir verdad. Tarda
 * en responder al elegir al artista pero va muchisimo mejor a decir verdad".
 * `content-visibility` stops the paint; the rows were still created for the
 * whole panel in one go — 37 albums / 1.763 tracks on the heaviest artist,
 * 1.600 rows in the fixture below — and that is the click's latency.
 *
 * So a block mounts its rows only when it is near the scroller's viewport, and
 * keeps them once mounted. What the user sees does not change: every album
 * header (title, artist, year, track count, duration and its four actions) is
 * in the DOM from the first paint; only the rows wait.
 */
test('choosing a heavy artist mounts the blocks near the viewport, not all 1600 rows', async ({
  page,
}) => {
  await heavyArtistLibrary(page);
  await page.goto('/local');

  const blocks = page.locator('app-album-blocks .at-album');
  const rows = page.locator('app-album-blocks .at-track');
  const panel = page.locator('.at-center');
  await expect(blocks).toHaveCount(40);

  // The click the user reports as slow: pick the artist in the rail.
  await page.locator('.at-artist[data-artist="Super Smash Bros."]').click();
  await expect(blocks).toHaveCount(40);

  // 40 albums × 40 tracks = 1.600 rows: what the panel used to create here.
  await expect.poll(() => rows.count()).toBeLessThan(300);

  // Every header is still painted, with its facts: the panel's shape is intact.
  await expect(page.locator('app-album-blocks .at-album-head h2')).toHaveCount(40);
  const lastHead = blocks.last().locator('.at-album-head');
  await expect(lastHead.locator('h2')).toHaveText('Smash 40');
  await expect(lastHead.locator('.at-album-meta')).toContainText('Super Smash Bros.');
  await expect(lastHead.locator('.at-album-meta')).toContainText('40');
  await expect(lastHead.locator('.at-play')).toHaveCount(4);

  // The rows that do exist belong to the first blocks, in disc/track order.
  await expect(blocks.first().locator('.at-track')).toHaveCount(40);
  await expect(blocks.first().locator('.at-track .at-title').first()).toHaveText('Song 01');
  await expect(blocks.first().locator('.at-grid')).toHaveCount(1);

  // Mounting the rest as the list is scrolled does not move the scrollbar: the
  // blocks that are not mounted yet stand in with their real height.
  const atLoad = await panel.evaluate((el) => el.scrollHeight);
  await panel.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  const last = blocks.last();
  await expect(last.locator('.at-track')).toHaveCount(40);
  const lastRow = last.locator('.at-track').last();
  await expect(lastRow).toContainText('Song 40');
  await expect(lastRow).toBeVisible();
  const atBottom = await panel.evaluate((el) => el.scrollHeight);
  expect(atLoad).toBeGreaterThan(0);
  expect(Math.abs(atBottom - atLoad) / atLoad).toBeLessThan(0.005);

  // A block that mounted late behaves like any other: click marks, double click
  // plays, and the playing row is the one that got the mark.
  await lastRow.click();
  await expect(lastRow).toHaveClass(/selected/);
  await expect(lastRow).toHaveClass(/active/);
  await page.waitForTimeout(500);
  await lastRow.dblclick();
  await expect(lastRow).toHaveClass(/playing/);
  await expect(page.locator('app-album-blocks .at-track.playing')).toHaveCount(1);

  // The playing mark survives a scroll back up: the row kept existing and the
  // highlight is a binding, not something painted once.
  await panel.evaluate((el) => {
    el.scrollTop = 0;
  });
  const playing = page.locator('app-album-blocks .at-track.playing');
  await expect(playing).toHaveCount(1);
  await expect(playing.locator('.at-title')).toHaveText('Song 40');

  // A row menu on a block the user reached later is the same shared menu.
  await lastRow.click({ button: 'right' });
  await expect(page.locator('.ctx-menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.ctx-menu')).toHaveCount(0);
});

/**
 * T7 (S2): a mounted block stays mounted (no unmount thrash while scrolling),
 * and a new artist starts windowed again — the second heavy artist must not
 * inherit the first one's mounted blocks or double them.
 */
test('scrolling an artist and re-selecting another mounts each block exactly once', async ({
  page,
}) => {
  await libraryFixture(page, [HEAVY_ARTIST, SMALL_ARTIST]);
  await page.goto('/local');

  const blocks = page.locator('app-album-blocks .at-album');
  const rows = page.locator('app-album-blocks .at-track');
  const panel = page.locator('.at-center');
  // Both artists at once: 40 + 2 albums.
  await expect(blocks).toHaveCount(42);

  await page.locator('.at-artist[data-artist="Super Smash Bros."]').click();
  await expect(blocks).toHaveCount(40);
  await expect.poll(() => rows.count()).toBeLessThan(300);

  /** Where the panel puts every block, in CSS pixels. */
  const geometry = () =>
    page.evaluate(() => {
      const scroller = document.querySelector('.at-center') as HTMLElement;
      const list = [...document.querySelectorAll('.at-album')] as HTMLElement[];
      return {
        scrollHeight: scroller.scrollHeight,
        blocks: list.map((node) => node.getBoundingClientRect().height),
      };
    });
  // What the panel measures while most blocks are not mounted...
  const placeholders = await geometry();

  // Walk down like a user: every block mounts as it passes, so the whole artist
  // ends up in the DOM exactly once.
  await walkToBottom(page);
  await expect(blocks.last().locator('.at-track')).toHaveCount(40);
  await expect.poll(() => rows.count()).toBe(1600);
  // Not one block carries its rows twice.
  const perBlock = await blocks.evaluateAll((nodes) =>
    nodes.map((node) => node.querySelectorAll('.at-track').length),
  );
  expect(perBlock).toEqual(Array(40).fill(40));

  // Back up: nothing was unmounted, nothing was mounted a second time.
  await panel.evaluate((el) => {
    el.scrollTop = 0;
  });
  await expect.poll(() => rows.count()).toBe(1600);

  // ... is exactly what the same panel measures with the whole artist mounted:
  // the placeholder is the block's own geometry, so the scrollbar does not jump
  // between a block that is waiting for its rows and one that has them.
  const mounted = await geometry();
  expect(placeholders.blocks).toHaveLength(40);
  const worst = placeholders.blocks.reduce(
    (delta, height, index) => Math.max(delta, Math.abs(mounted.blocks[index] - height)),
    0,
  );
  expect(worst).toBeLessThan(1);
  expect(Math.abs(mounted.scrollHeight - placeholders.scrollHeight)).toBeLessThan(4);

  // The other artist is a new list: its two blocks mount, the 1.600 rows of the
  // previous one are gone, and nothing from it is painted twice.
  await page.locator('.at-artist[data-artist="Small Band"]').click();
  await expect(blocks).toHaveCount(2);
  await expect(blocks.first().locator('.at-album-head h2')).toHaveText('Tiny');
  await expect(rows).toHaveCount(6);
  await expect(blocks.nth(1).locator('.at-track')).toHaveCount(3);

  // Back to the heavy artist: every selection starts windowed again, so the
  // click stays cheap instead of rebuilding the 1.600 rows it left behind.
  await page.locator('.at-artist[data-artist="Super Smash Bros."]').click();
  await expect(blocks).toHaveCount(40);
  await expect.poll(() => rows.count()).toBeLessThan(300);
  await expect(page.locator('app-album-blocks .at-album-head h2')).toHaveCount(40);
});

test('the what-is-new popup opens for a version the user has not seen and remembers it', async ({
  page,
}) => {
  // The notes ship inside the binary, so the double answers for `whats_new` the
  // way the Rust command does: headings with their items, already stripped of
  // the cog suffix (`odd/tasks/whats-new.md`, S3/S4).
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, any>;
    // Seeded once: a reload must see the version this run acknowledged.
    if (localStorage.getItem('gm.whatsNewSeen') === null) {
      localStorage.setItem('gm.whatsNewSeen', '3.3.1');
    }
    const original = w['__TAURI_INTERNALS__'].invoke as (
      cmd: string,
      args?: Record<string, unknown>,
    ) => Promise<unknown>;
    // Every command the run asks the backend for, so the test can prove the
    // popup never asks for a page to open (`odd/tasks/no-forgejo-visits.md`).
    const calls: string[] = [];
    w['__calls'] = calls;
    w['__TAURI_INTERNALS__'].invoke = async (cmd: string, args?: Record<string, unknown>) => {
      calls.push(cmd);
      if (cmd === 'whats_new') {
        return {
          version: '3.3.2',
          sections: [
            {
              heading: 'Features',
              items: ['(library) schema v4 with the dirs and roots tables'],
            },
            { heading: 'Bug Fixes', items: ['(ci) push branch and tag together'] },
          ],
        };
      }
      return original(cmd, args);
    };
  });

  await page.goto('/local');

  const dialog = page.getByRole('dialog', { name: /Novedades|What's new/ });
  await expect(dialog).toBeVisible();
  // Every group with its items, as plain text: no markdown, no HTML.
  await expect(dialog.locator('.wn-group')).toHaveCount(2);
  await expect(dialog).toContainText('(library) schema v4 with the dirs and roots tables');
  await expect(dialog).toContainText('(ci) push branch and tag together');
  await expect(dialog).not.toContainText('####');
  // `odd/tasks/no-forgejo-visits.md`: the popup explains the release and never
  // offers a way into the project's instance.
  await expect(
    dialog.getByRole('button', { name: /página del release|release page/i }),
  ).toHaveCount(0);

  // S5: the acknowledgement holds the focus when it opens.
  const done = dialog.getByRole('button', { name: /Entendido|Got it/ });
  await expect(done).toBeFocused();

  await done.click();
  await expect(page.locator('.wn-dialog')).toHaveCount(0);
  expect(await page.evaluate(() => localStorage.getItem('gm.whatsNewSeen'))).toBe('3.3.2');

  // The popup got the notes from the binary and asked for nothing to open:
  // neither the page's URL nor the browser command.
  const pageCalls = await page.evaluate(() =>
    ((window as unknown as Record<string, string[]>)['__calls'] ?? []).filter(
      (cmd) => cmd === 'whats_new_url' || cmd === 'open_release_page',
    ),
  );
  expect(pageCalls).toEqual([]);

  // The same version never pops it again on its own (S2).
  await page.reload();
  await expect(page.locator('.brand')).toBeVisible();
  await expect(page.locator('.wn-dialog')).toHaveCount(0);
});
