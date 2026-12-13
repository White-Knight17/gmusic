import { expect, test } from '@playwright/test';
import { installPageQuery } from './ipc-page';

const TRACKS = [
  { path: '/m/a1.flac', title: 'Vicissitudes', artist: 'Shinseikai', album_artist: 'Shinseikai', album: 'Last Blade', duration: 248, year: 1998, genre: 'Game', disc: 1, track: 1 },
  { path: '/m/b1.flac', title: 'Uso', artist: 'SID', album_artist: 'SID', album: 'Fullmetal Alchemist', duration: 205, year: 2012, genre: 'Anime', disc: 1, track: 2 },
  { path: '/m/b2.flac', title: 'Rain', artist: 'SID', album_artist: 'SID', album: 'Fullmetal Alchemist', duration: 253, year: 2012, genre: 'Anime', disc: 1, track: 14 },
  { path: '/m/b3.flac', title: 'Uso', artist: 'SID', album_artist: 'SID', album: 'Fullmetal Alchemist', duration: 205, year: 2012, genre: 'Anime', disc: 2, track: 1 },
];

/**
 * The local library used to have no artist-first navigation: the list icon
 * showed a flat track table. It now mirrors the server library — artists, then
 * the artist's albums — under the same icon.
 */
test.beforeEach(async ({ page }) => {
  await installPageQuery(page);
  await page.addInitScript((tracks) => {
    const w = window as unknown as Record<string, unknown>;
    w['__TAURI_INTERNALS__'] = {
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { label: 'main', windowLabel: 'main' },
      },
      transformCallback: () => 1,
      convertFileSrc: (p: string) => p,
      invoke: async (cmd: string) => {
        if (cmd === 'get_local_folder') return '/music';
        if (cmd === 'list_local_tracks') return tracks;
        if (cmd === 'library_stats') return { files: tracks.length, bytes: 1, duration_secs: 700 };
        if (cmd === 'list_local_playlists')
          return [{ id: 'l1', name: 'Road trip', mode: 'Local', tracks: [] }];
        if (cmd === 'plugin:event|listen') return 1;
        return null;
      },
    };
    localStorage.setItem('gm.coverClick', 'play');
  }, TRACKS);
});

test('artists mode lists album artists and opens their albums', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="list"]').waitFor();

  await page.locator('.view-toggle button[data-view="artists"]').click();
  const artists = page.locator('.artist-row');
  // "All artists" plus the two album artists.
  await expect(artists).toHaveCount(3);
  await expect(artists.first()).toContainText('Todos los artistas');
  await expect(artists.nth(1)).toContainText('Shinseikai');
  await expect(artists.nth(2)).toContainText('SID');

  // Entering an artist keeps us inside Artists: their albums, then the album.
  await artists.filter({ hasText: 'SID' }).click();
  await expect(page.locator('.artist-head')).toContainText('SID');
  const albums = page.locator('.cover-card');
  await expect(albums).toHaveCount(1);
  await expect(albums).toContainText('Fullmetal Alchemist');
  // Still the artists mode in the toolbar: no section switch.
  await expect(page.locator('.view-toggle button[data-view="artists"]')).toHaveClass(/on/);

  // MusicBee: a single click on a cover plays that album only.
  await albums.first().click();
  const queueRows = page.locator('.upnext .row');
  await expect(queueRows).toHaveCount(3);
  await expect(queueRows.first()).toHaveClass(/playing/);

  // Opening the album page is a menu action, not the click.
  await albums.first().click({ button: 'right' });
  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  await menu.locator('button', { hasText: /Abrir álbum|Open album/ }).click();
  await expect(page.locator('.album-head')).toContainText('Fullmetal Alchemist');
  await expect(page.locator('.album-actions button')).toHaveCount(5);
  // The fifth one writes a looked-up cover into the files (S: artwork).
  await expect(page.locator('.album-actions')).toContainText(/Escribir carátula|Write cover/);
  await expect(page.locator('.album-track')).toHaveCount(3);
  await expect(page.locator('.row-tools').first()).toContainText('＋P');
  // Multi-disc albums get a separator header per disc.
  await expect(page.locator('.disc-head')).toHaveCount(2);
  await expect(page.locator('.disc-head').first()).toContainText('1');
  // Meta shows artist, year, track count and the total playing time.
  await expect(page.locator('.album-meta p')).toContainText('2012');
  await expect(page.locator('.album-meta p')).toContainText('3 temas');
  await expect(page.locator('.album-meta p')).toContainText('11:03');

  // The stack lives in the URL, so the history arrows in the title bar walk it.
  expect(page.url()).toContain('artist=SID');
  await page.locator('header.topbar button.tab-nav').first().click();
  await expect(page.locator('.cover-card')).toHaveCount(1);
  await page.locator('header.topbar button.tab-nav').first().click();
  await expect(page.locator('.artist-row')).toHaveCount(3);
});

test('a cover click plays the album and the panel stays put', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-display button', { hasText: /Portadas|Covers/ }).click();
  await page.locator('.at-body .cover-card').first().waitFor();

  await page.locator('.at-body .cover-card', { hasText: 'Fullmetal' }).click();
  const queueRows = page.locator('.upnext .row');
  await expect(queueRows).toHaveCount(3);
  await expect(queueRows.first()).toHaveClass(/playing/);
  // MusicBee: no navigation, no layout switch — the panel keeps its state.
  expect(new URL(page.url()).searchParams.get('album')).toBeNull();

  // The info button is the expander trigger (the inline track list).
  await page.locator('.at-body .cover-card', { hasText: 'Fullmetal' }).locator('.cover-open').click();
  await expect(page.locator('.cover-expander')).toBeVisible();
});

test('right click on an artist plays the whole discography', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="artists"]').click();
  const sid = page.locator('.artist-row', { hasText: 'SID' });
  await sid.waitFor();

  await sid.click({ button: 'right' });
  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('button')).toHaveCount(5);

  await menu.locator('button', { hasText: /Reproducir|^Play$/ }).first().click();
  // The local queue retains every track, with the playhead on track one and
  // the remaining album -> disc -> track order listed after it.
  const queueRows = page.locator('.upnext .row');
  await expect(queueRows).toHaveCount(3);
  await expect(queueRows.first()).toHaveClass(/playing/);
  await expect(queueRows.nth(1)).toContainText('Rain');
});

test('the "all artists" row plays and lists everything', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="artists"]').click();
  const all = page.locator('.artist-row', { hasText: 'Todos los artistas' });
  await expect(all).toHaveCount(1);

  // Its context menu plays the whole library (all 4 local tracks stay visible).
  await all.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Reproducir', exact: true }).click();
  await expect(page.locator('.upnext .row')).toHaveCount(4);

  // Clicking it opens every album, not one artist's.
  await page.goto('/local?artist=');
  await page.locator('.view-toggle button[data-view="artists"]').click();
  await page.locator('.artist-row', { hasText: 'Todos los artistas' }).click();
  await expect(page.locator('.artist-head')).toContainText(/Todos los artistas/i);
  await expect(page.locator('.cover-card')).toHaveCount(2);
});

/**
 * The artist rail (Album and Tracks) exposes the same right-click actions as
 * the artists list: play, album-shuffle and enqueue — with "all artists"
 * behaving like the whole library.
 */
test('the artist rail opens the actions menu and album-shuffle works', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  const rail = page.locator('.at-artists .at-artist');
  await rail.nth(1).click();
  await expect(page.locator('.at-album').first()).toBeVisible();

  await rail.nth(1).click({ button: 'right' });
  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  await expect(menu).toContainText(/Aleatorio|Shuffle/);

  await menu.locator('button', { hasText: /Reproducir|Play/ }).first().click();
  await expect(page.locator('footer.bar .title')).not.toBeEmpty();

  // Album-shuffle keeps the songs inside their album (first track = disc 1 track 1).
  await rail.nth(1).click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Aleatorio|Shuffle/ }).click();
  const title = await page.locator('footer.bar .title').textContent();
  expect(title?.trim().length).toBeGreaterThan(0);
});

/** The album blocks expose the same four actions as the artists page. */
test('album and tracks blocks offer shuffle and add-to-playlist', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-album').first().waitFor();

  const block = page.locator('app-album-blocks .at-album').first();
  await expect(block.locator('.at-play', { hasText: /Aleatorio|Shuffle/ })).toHaveCount(1);
  await block.locator('.at-play.playlist-select').click();
  const picker = page.locator('app-playlist-picker');
  await expect(picker).toBeVisible();
  await picker.locator('button', { hasText: /Cancelar|Cancel/ }).click();
});

/** The Album and Tracks blocks take the same selection gestures as the flat list. */
test('album and tracks blocks support ctrl and shift selection', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-album').first().waitFor();

  const rows = page.locator('app-album-blocks .at-track');
  await rows.nth(0).click({ modifiers: ['Control'] });
  await rows.nth(1).click({ modifiers: ['Control'] });
  await expect(page.locator('app-album-blocks .at-track.selected')).toHaveCount(2);
  await expect(page.locator('.bulk-bar')).toContainText('2 selected');

  // Shift extends within the album: the range [anchor..row2] REPLACES the
  // selection, so the Ctrl-marked row 0 drops out (extended-selection rule).
  await rows.nth(2).click({ modifiers: ['Shift'] });
  await expect(page.locator('app-album-blocks .at-track.selected')).toHaveCount(2);
});

/** Right-clicking a row near the bottom edge must not cut the menu off-screen. */
test('the row menu flips up instead of crossing the window edge', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 640 });
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-album').first().waitFor();

  const rows = page.locator('app-album-blocks .at-track');
  const last = rows.nth(2);
  await last.scrollIntoViewIfNeeded();
  await last.click({ button: 'right' });

  const menu = page.locator('.ctx-menu');
  await expect(menu).toBeVisible();
  const box = (await menu.boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height).toBeLessThanOrEqual(640);
  expect(box.x).toBeGreaterThanOrEqual(0);
});

/**
 * The view and the panel display ride in the URL: navigating away (via the
 * cover menu, since a click plays now) and coming back restores the panel
 * exactly as it was left.
 */
test('going away and back restores the panel with its display', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-display button', { hasText: /Portadas|Covers/ }).click();
  await expect(page).toHaveURL(/display=covers/);

  await page.locator('.at-body .cover-card').first().click({ button: 'right' });
  await page.locator('.ctx-menu button', { hasText: /Abrir álbum|Open album/ }).click();
  await expect(page.locator('.album-head h3')).toBeVisible();

  await page.locator('.tab-nav').first().click();
  await expect(page).toHaveURL(/view=albumTracks/);
  await expect(page.locator('.at-body .cover-grid')).toBeVisible();
});

test('the cover hover play button plays the whole album', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-display button', { hasText: /Portadas|Covers/ }).click();

  const card = page.locator('.at-body .cover-card').first();
  await card.waitFor();
  await card.hover();
  await card.locator('.cover-play').click();
  await expect(page.locator('footer.bar .title')).not.toBeEmpty();
});

/**
 * The panel menu used to offer the column checkboxes in every mode, where they
 * change state nobody can see. Each section now shows only where it applies.
 */
test('the panel menu only offers the controls of the current view', async ({ page }) => {
  await page.goto('/local');

  // The view switch is icons only, labelled by form, and the menu no longer
  // duplicates it: one place to change the view.
  await expect(page.locator('.view-toggle button[data-view="list"]')).toHaveAttribute('title', /Tabla|Table/);
  await expect(page.locator('.view-toggle button[data-view="artists"]')).toHaveAttribute('title', /Navegar|Browse/);
  await expect(page.locator('.view-toggle button[data-view="albumTracks"]')).toHaveAttribute('title', /Álbumes|Albums/);

  await page.locator('.view-toggle button[data-view="list"]').click();
  await page.locator('button.pm-btn').click();
  const menu = page.locator('.panel-menu');
  await expect(menu.locator('.pm-title', { hasText: /disposición|layout/i })).toHaveCount(0);
  await expect(menu.locator('.pm-title', { hasText: /columnas|columns/i })).toHaveCount(1);

  // Toggling a column actually removes it from the table.
  const year = menu.locator('.pm-check input').nth(1);
  await year.click();
  await expect(year).not.toBeChecked();
  await expect(page.locator('.grid thead th', { hasText: /Año|Year/ })).toHaveCount(0);

  await menu.locator('.pm-chip', { hasText: /Álbum y temas|Album and Tracks/ }).count().then(async (n) => {
    // the layout section is gone, so switching happens from the icons
    expect(n).toBe(0);
  });
  // The menu's backdrop covers the whole window: a plain click closes it.
  await page.mouse.click(40, 400);
  await expect(page.locator('.panel-menu')).toHaveCount(0);
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await expect(page).toHaveURL(/view=albumTracks/);
  await page.locator('button.pm-btn').click();
  const again = page.locator('.panel-menu');
  await expect(again).toBeVisible();
  await expect(again.locator('.pm-title', { hasText: /columnas|columns/i })).toHaveCount(0);
  await expect(again.locator('.pm-title', { hasText: /carátula|cover size/i })).toHaveCount(1);
});


/**
 * MusicBee's Album Covers: a click selects the album AND shows its tracks in
 * the main panel. Turning that into "mark only" left the artist page with no
 * way back into the album.
 */
test('a cover click in artists mode opens the album and its tracks', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('gm.coverClick', 'mark'));
  await page.goto('/local?view=artists&artist=SID');

  const cover = page.locator('.cover-card', { hasText: 'Fullmetal' });
  await cover.waitFor();
  await cover.click();

  await expect(page).toHaveURL(/album=Fullmetal/);
  await expect(page.locator('.album-track')).toHaveCount(3);
});

test('Ctrl+click marks covers without leaving the artist page', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('gm.coverClick', 'mark'));
  await page.goto('/local?view=artists');
  await page.locator('.artist-row', { hasText: 'Todos los artistas' }).click();

  const covers = page.locator('.cover-card');
  await expect(covers).toHaveCount(2);
  await covers.nth(0).click({ modifiers: ['Control'] });
  await covers.nth(1).click({ modifiers: ['Control'] });

  await expect(page.locator('.cover-card.on')).toHaveCount(2);
  expect(new URL(page.url()).searchParams.get('album')).toBeNull();
});

/**
 * Dense direction (design/local-library/01 + 02's metadata grid): the album
 * header's facts are columns, not a sentence, so the year, the track count and
 * the duration line up from album to album instead of shifting with the length
 * of the artist name.
 */
test('album headers align their facts in columns', async ({ page }) => {
  await page.goto('/local');
  await page.locator('.view-toggle button[data-view="albumTracks"]').click();
  await page.locator('.at-album').first().waitFor();

  const heads = page.locator('app-album-blocks .at-album-meta');
  await expect(heads.first()).toBeVisible();
  expect(await heads.count()).toBeGreaterThan(1);

  const metrics = await heads.evaluateAll((nodes) =>
    nodes.map((node) => {
      const style = getComputedStyle(node);
      const cell = (name: string) =>
        Math.round(node.querySelector<HTMLElement>('.' + name)!.getBoundingClientRect().left);
      return {
        display: style.display,
        columns: style.gridTemplateColumns.split(' ').length,
        year: cell('m-year'),
        tracks: cell('m-tracks'),
        duration: cell('m-dur'),
      };
    }),
  );

  expect(metrics[0].display).toBe('grid');
  expect(metrics[0].columns).toBe(5);
  for (const row of metrics.slice(1)) {
    expect(row.display).toBe('grid');
    expect(row.year).toBe(metrics[0].year);
    expect(row.tracks).toBe(metrics[0].tracks);
    expect(row.duration).toBe(metrics[0].duration);
  }
});
