import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import {
  CdRelease,
  CdToc,
  CdRip,
  RipOutcome,
  RipProgress,
  discTracks,
  ripRequest,
  totalFraction,
} from './cdrip';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => undefined) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));

/** The official MusicBrainz example disc, six audio tracks. */
const TOC: CdToc = {
  first_track: 1,
  track_offsets: [150, 15363, 32314, 46592, 63414, 80489],
  leadout: 95462,
};

const RELEASE: CdRelease = {
  id: 'd3dc4be9-9749-4959-99e5-133d0cb467fe',
  artist: 'Ettella Diamant',
  title: 'Ettella Diamant',
  date: '2004',
  tracks: [
    { title: 'Rysperdal Gstp', length_ms: 202840 },
    { title: 'Nicotine', length_ms: 226013 },
  ],
  has_front_cover: true,
};

/** Listeners the service registered, by event name. */
const handlers = new Map<string, (event: { payload: unknown }) => void>();

describe('the rip panel state', () => {
  let svc: CdRip;

  beforeEach(async () => {
    handlers.clear();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(String(event), handler as unknown as (event: { payload: unknown }) => void);
      return () => handlers.delete(String(event));
    });
    vi.mocked(open).mockResolvedValue(null);
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      switch (command) {
        case 'cdrip_available':
          return true;
        case 'cdrip_scan':
          return { toc: TOC, disc_id: '49HHV7Eb8UKF3aQiNmu1GR8vKTY-', releases: [RELEASE] };
        case 'cdrip_cancel':
          return true;
        case 'cdrip_start':
          return { tracks_done: 2, cancelled: false, cover_error: null };
        default:
          return undefined;
      }
    });
    svc = new CdRip();
    await svc.scan();
  });

  it('show re-reads the drive even when a TOC is already loaded', async () => {
    // R3-001: reusing the previous disc's TOC would rip the new disc with the
    // old metadata, so every open scans again.
    await svc.show();
    expect(svc.toc()).not.toBeNull();
    expect(invoke).toHaveBeenCalledWith('cdrip_scan', { device: null });

    vi.mocked(invoke).mockClear();
    await svc.close();
    await svc.show();
    expect(invoke).toHaveBeenCalledWith('cdrip_scan', { device: null });
  });

  it('ticks every track of the release the scan found', () => {
    // Two release tracks, numbered from the TOC's own first track.
    expect(svc.tracks().map((track) => track.number)).toEqual([1, 2]);
    expect(svc.selected()).toEqual([1, 2]);
    expect(svc.release()?.id).toBe(RELEASE.id);
  });

  it('sends the ticked tracks, the folder and the format to the backend', async () => {
    svc.folder.set('/music');
    svc.toggleTrack(2);

    await svc.start();

    expect(invoke).toHaveBeenCalledWith('cdrip_start', {
      request: {
        toc: TOC,
        device: null,
        release_id: RELEASE.id,
        artist: RELEASE.artist,
        album: RELEASE.title,
        date: RELEASE.date,
        format: 'flac',
        destination: '/music',
        tracks: [{ number: 1, title: 'Rysperdal Gstp' }],
      },
    });
  });

  it('paints the encoder report as this track and the whole disc', async () => {
    svc.folder.set('/music');
    const started = svc.start();

    handlers.get('cdrip-progress')?.({
      payload: {
        track: 1,
        total_tracks: 2,
        tracks_done: 0,
        bytes_us: 101_420_000,
        fraction: 0.5,
      } satisfies RipProgress,
    });
    expect(svc.progress()?.track).toBe(1);
    expect(svc.totalFraction()).toBe(0.25);

    await started;
    expect(svc.outcome()?.tracks_done).toBe(2);
    expect(svc.running()).toBe(false);
  });

  it('stops offering the rip while one runs and takes the cancel', async () => {
    svc.folder.set('/music');
    let release: (outcome: RipOutcome) => void = () => undefined;
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      if (command === 'cdrip_start') {
        return new Promise<RipOutcome>((resolve) => {
          release = resolve;
        });
      }
      return true;
    });

    const started = svc.start();
    await Promise.resolve();
    expect(svc.running()).toBe(true);
    expect(svc.canStart()).toBe(false);

    await svc.cancel();
    expect(invoke).toHaveBeenCalledWith('cdrip_cancel');
    expect(svc.cancelling()).toBe(true);

    release({ tracks_done: 0, cancelled: true, cover_error: null });
    await started;
    expect(svc.outcome()?.cancelled).toBe(true);
    expect(svc.running()).toBe(false);
  });

  it('shows the backend message as it arrived', async () => {
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      if (command === 'cdrip_scan') {
        throw new Error("ripper 'cd-paranoia' not found in PATH — install the libcdio-paranoia package");
      }
      return true;
    });
    const fresh = new CdRip();
    await fresh.scan();

    expect(fresh.error()).toContain(
      "ripper 'cd-paranoia' not found in PATH — install the libcdio-paranoia package",
    );
    expect(fresh.releases()).toEqual([]);
    expect(fresh.selected()).toEqual([]);
  });

  it('keeps the rip unreachable when the ripper is not installed', async () => {
    vi.mocked(invoke).mockImplementation(async (command: string) => {
      if (command === 'cdrip_available') {
        return false;
      }
      return { toc: TOC, disc_id: 'x', releases: [RELEASE] };
    });
    const fresh = new CdRip();
    await fresh.check();
    fresh.folder.set('/music');
    await fresh.scan();

    expect(fresh.available()).toBe(false);
    expect(fresh.canStart()).toBe(false);
  });

  it('replies nothing to start without a folder', async () => {
    await svc.start();
    expect(invoke).not.toHaveBeenCalledWith('cdrip_start', expect.anything());
  });
});

describe('the rip helpers', () => {
  it('numbers the tracks from the disc first track', () => {
    const tracks = discTracks({ ...TOC, first_track: 3 }, RELEASE);
    expect(tracks.map((track) => track.number)).toEqual([3, 4]);
  });

  it('has nothing to offer without a release or a TOC', () => {
    expect(discTracks(null, RELEASE)).toEqual([]);
    expect(discTracks(TOC, null)).toEqual([]);
  });

  it('paints the whole disc, clamped', () => {
    expect(totalFraction(null)).toBe(0);
    expect(
      totalFraction({ track: 1, total_tracks: 4, tracks_done: 1, bytes_us: 1, fraction: 0.5 }),
    ).toBe(0.375);
    expect(
      totalFraction({ track: 4, total_tracks: 4, tracks_done: 4, bytes_us: 1, fraction: 1 }),
    ).toBe(1);
  });

  it('builds no request without a folder or a pick', () => {
    const base = {
      toc: TOC,
      release: RELEASE,
      format: 'mp3' as const,
      folder: null,
      selected: [1],
      tracks: discTracks(TOC, RELEASE),
    };
    expect(ripRequest(base)).toBeNull();
    expect(ripRequest({ ...base, folder: '/music', selected: [] })).toBeNull();
    expect(ripRequest({ ...base, folder: '/music' })?.format).toBe('mp3');
  });
});
