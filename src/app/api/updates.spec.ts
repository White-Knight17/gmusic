import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { AppUpdates } from './updates';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => undefined) }));

const RELEASE = {
  version: '9.9.9',
  url: 'https://github.com/White-Knight17/gmusic/releases/tag/v9.9.9',
  published_at: null,
  assets: [],
};

const APPIMAGE = { kind: 'appimage', command: null, can_install: true };

describe('AppUpdates install state', () => {
  let svc: AppUpdates;

  beforeEach(async () => {
    vi.mocked(listen).mockResolvedValue(() => undefined);
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return RELEASE;
        case 'update_install_action':
          return APPIMAGE;
        case 'install_app_update':
          // Resolve on a later tick so the in-flight state can be observed.
          return new Promise((resolve) => setTimeout(resolve, 5));
        default:
          return undefined;
      }
    });
    svc = new AppUpdates();
    svc.start();
    await Promise.resolve();
    await Promise.resolve();
  });

  it('offers the in-app update when nothing is running', () => {
    expect(svc.canInstall()).toBe(true);
    expect(svc.busy()).toBe(false);
  });

  it('keeps the progress button and refuses a second install while it runs', async () => {
    const done = svc.install();

    await Promise.resolve();
    expect(svc.busy()).toBe(true);
    expect(svc.canInstall()).toBe(false);

    await done;
    // "done" is still busy: the relaunch owns the next step, not a second click.
    expect(svc.busy()).toBe(true);
    expect(svc.canInstall()).toBe(false);
  });

  /**
   * R4-003 (native review): the AppImage is already replaced when `restart_app`
   * runs, so a relaunch that fails is **not** an install failure. Reporting one
   * would make the user retry and download a file that is already updated.
   */
  it('keeps the install done when only the relaunch fails', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return RELEASE;
        case 'update_install_action':
          return APPIMAGE;
        case 'restart_app':
          throw new Error('no session bus');
        default:
          return undefined;
      }
    });
    const svc = new AppUpdates();
    svc.start();
    await Promise.resolve();
    await Promise.resolve();

    await svc.install();

    expect(svc.state()).toBe('done');
    expect(svc.error()).toBeNull();
    expect(svc.restartError()).toBeTruthy();
  });

  // PRESERVE: the split above must not soften a real install failure. A
  // refused install (bad signature, foreign manifest, no key) still ends in
  // `failed` with the backend's message, and never claims a relaunch.
  it('still reports a refused install as failed, with no relaunch', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return RELEASE;
        case 'update_install_action':
          return APPIMAGE;
        case 'install_app_update':
          throw new Error('the update carries no signature');
        default:
          return undefined;
      }
    });
    const svc = new AppUpdates();
    svc.start();
    await Promise.resolve();
    await Promise.resolve();

    await svc.install();

    expect(svc.state()).toBe('failed');
    expect(svc.error()).toContain('signature');
    expect(svc.restartError()).toBeNull();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('restart_app', expect.anything());
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('restart_app');
  });
});

/**
 * The manual path (`checkNow`): the About card asks, so the answer is
 * observable. The startup path keeps its silence contract.
 */
describe('AppUpdates manual check', () => {
  let svc: AppUpdates;

  beforeEach(() => {
    vi.mocked(listen).mockResolvedValue(() => undefined);
    svc = new AppUpdates();
  });

  it('answers "up to date" and clears a previous error', async () => {
    vi.mocked(invoke).mockRejectedValue(new Error('host down'));
    await svc.checkNow();
    expect(svc.checkError()).toContain('host down');
    expect(svc.checkedUpToDate()).toBe(false);
    expect(svc.checking()).toBe(false);

    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return null;
        case 'update_install_action':
          return APPIMAGE;
        default:
          return undefined;
      }
    });
    await svc.checkNow();

    expect(svc.checkedUpToDate()).toBe(true);
    expect(svc.checkError()).toBeNull();
    expect(svc.available()).toBeNull();
    // No release means no chip, and the command names the release's own
    // package file — with nothing to update there is no action to ask for.
    expect(svc.action()).toBeNull();
  });

  it('offers a newer release and never claims to be up to date', async () => {
    let resolveCheck!: (release: unknown) => void;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return new Promise((resolve) => {
            resolveCheck = resolve;
          });
        case 'update_install_action':
          return APPIMAGE;
        default:
          return undefined;
      }
    });

    const pending = svc.checkNow();
    expect(svc.checking()).toBe(true);
    resolveCheck(RELEASE);
    await pending;

    expect(svc.checking()).toBe(false);
    expect(svc.available()?.version).toBe('9.9.9');
    expect(svc.checkedUpToDate()).toBe(false);
    expect(svc.checkError()).toBeNull();
    expect(svc.canInstall()).toBe(true);
  });

  it('reports a failed manual check and keeps no release', async () => {
    vi.mocked(invoke).mockRejectedValue(new Error('host down'));

    await svc.checkNow();

    expect(svc.checkError()).toContain('host down');
    expect(svc.available()).toBeNull();
    expect(svc.checkedUpToDate()).toBe(false);
    expect(svc.checking()).toBe(false);
  });

  it('does nothing while a download owns the card', async () => {
    let finishInstall!: () => void;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return RELEASE;
        case 'update_install_action':
          return APPIMAGE;
        case 'install_app_update':
          return new Promise<void>((resolve) => {
            finishInstall = resolve;
          });
        default:
          return undefined;
      }
    });
    svc.start();
    await vi.waitFor(() => expect(svc.available()).not.toBeNull());

    const installing = svc.install();
    await vi.waitFor(() => expect(svc.busy()).toBe(true));

    vi.mocked(invoke).mockClear();
    await svc.checkNow();

    expect(svc.checking()).toBe(false);
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('check_app_update');

    finishInstall();
    await installing;
  });

  it('runs one manual check at a time', async () => {
    let resolveCheck!: (release: unknown) => void;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return new Promise((resolve) => {
            resolveCheck = resolve;
          });
        case 'update_install_action':
          return APPIMAGE;
        default:
          return undefined;
      }
    });

    const first = svc.checkNow();
    // A second click while the first request is in flight is a no-op.
    await svc.checkNow();
    resolveCheck(RELEASE);
    await first;

    const checks = vi
      .mocked(invoke)
      .mock.calls.filter(([cmd]) => cmd === 'check_app_update');
    expect(checks).toHaveLength(1);
    expect(svc.available()?.version).toBe('9.9.9');
  });

  // PRESERVE: the startup check stays silent by contract (S2). A failure there
  // is no notice and no error — only the path the user asked for answers.
  it('keeps the startup check silent when it fails', async () => {
    vi.mocked(invoke).mockRejectedValue(new Error('host down'));

    svc.start();
    await vi.waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(svc.available()).toBeNull();
    expect(svc.checkError()).toBeNull();
    expect(svc.checkedUpToDate()).toBe(false);
    expect(svc.checking()).toBe(false);
  });
});

/**
 * `odd/tasks/no-forgejo-visits.md`: the instance is personal, so the app never
 * sends anyone to it. A newer release is announced and installed; its own page
 * is not a link anywhere.
 */
describe('AppUpdates never opens a page', () => {
  beforeEach(() => {
    vi.mocked(listen).mockResolvedValue(() => undefined);
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'check_app_update':
          return RELEASE;
        case 'update_install_action':
          return APPIMAGE;
        default:
          return undefined;
      }
    });
  });

  it('announces a newer release and offers no way to visit its page', async () => {
    const svc = new AppUpdates();

    // It knows there is a newer release...
    await svc.checkNow();
    expect(svc.available()?.version).toBe('9.9.9');

    // ...and exposes nothing that opens a browser: no `open`, and neither
    // browser command is ever invoked by any of its paths.
    expect((svc as unknown as Record<string, unknown>)['open']).toBeUndefined();
    const openers = vi
      .mocked(invoke)
      .mock.calls.filter(
        ([cmd]) => cmd === 'open_release_page' || cmd === 'open_external_url',
      );
    expect(openers).toEqual([]);
  });
});
