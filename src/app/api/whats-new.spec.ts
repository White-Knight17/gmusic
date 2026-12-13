import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { SEEN_KEY, WhatsNew, shouldAnnounce, type WhatsNewNotes } from './whats-new';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => undefined) }));

const NOTES: WhatsNewNotes = {
  version: '3.3.2',
  sections: [
    { heading: 'Bug Fixes', items: ['(ci) push branch and tag together'] },
    { heading: 'Features', items: ['(library) schema v4', '(updates) notify a newer release'] },
  ],
};

/** The `whats_new` command as the backend answers it. */
function backend(notes: WhatsNewNotes | null): void {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'whats_new':
        return notes;
      default:
        return undefined;
    }
  });
}

describe('shouldAnnounce', () => {
  it('announces a version the user has not seen', () => {
    expect(shouldAnnounce(NOTES, '')).toBe(true);
    expect(shouldAnnounce(NOTES, '3.3.1')).toBe(true);
  });

  it('stays quiet for the version already acknowledged', () => {
    expect(shouldAnnounce(NOTES, '3.3.2')).toBe(false);
    expect(shouldAnnounce(NOTES, ' 3.3.2 ')).toBe(false);
  });

  it('never announces silence', () => {
    expect(shouldAnnounce(null, '')).toBe(false);
    expect(shouldAnnounce({ version: '3.3.2', sections: [] }, '')).toBe(false);
  });
});

describe('WhatsNew', () => {
  beforeEach(() => {
    localStorage.clear();
    vi.mocked(invoke).mockReset();
  });

  it('shows the notes when the stored version is a different one', async () => {
    backend(NOTES);
    localStorage.setItem(SEEN_KEY, '3.3.1');

    const svc = new WhatsNew();
    await svc.start();

    expect(svc.open()).toBe(true);
    expect(svc.notes()?.version).toBe('3.3.2');
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'whats_new')).toHaveLength(1);
  });

  it('does not show twice for the same version', async () => {
    backend(NOTES);
    localStorage.setItem(SEEN_KEY, '3.3.2');

    const svc = new WhatsNew();
    await svc.start();

    expect(svc.open()).toBe(false);
    // The notes are read (the About card may want them) but never pop up.
    expect(svc.notes()?.version).toBe('3.3.2');
  });

  it('marks the version as seen and keeps it closed after that', async () => {
    backend(NOTES);

    const svc = new WhatsNew();
    await svc.start();
    expect(svc.open()).toBe(true);

    svc.markSeen();
    svc.close();

    expect(svc.open()).toBe(false);
    expect(localStorage.getItem(SEEN_KEY)).toBe('3.3.2');

    // The next launch of the same version has nothing new to say.
    vi.mocked(invoke).mockClear();
    const next = new WhatsNew();
    await next.start();
    expect(next.open()).toBe(false);
  });

  it('never shows anything when the release has no notes', async () => {
    backend(null);
    localStorage.setItem(SEEN_KEY, '3.3.1');

    const svc = new WhatsNew();
    await svc.start();

    expect(svc.open()).toBe(false);
    expect(svc.notes()).toBeNull();
  });

  it('reopens the running version from the About card', async () => {
    backend(NOTES);
    localStorage.setItem(SEEN_KEY, '3.3.2');

    const svc = new WhatsNew();
    await svc.start();
    expect(svc.open()).toBe(false);

    // S2: the button shows the notes the startup pass kept quiet.
    await svc.show();
    expect(svc.open()).toBe(true);
    expect(svc.notes()?.sections[0].heading).toBe('Bug Fixes');
  });

  // `odd/tasks/no-forgejo-visits.md`: the popup explains the release and never
  // sends anyone to the project's instance.
  it('explains the release and offers no way to visit its page', async () => {
    backend(NOTES);

    const svc = new WhatsNew();
    await svc.start();
    expect(svc.notes()?.version).toBe('3.3.2');

    expect(
      (svc as unknown as Record<string, unknown>)['openReleasePage'],
    ).toBeUndefined();
    const commands = vi.mocked(invoke).mock.calls.map(([cmd]) => cmd);
    expect(commands).not.toContain('whats_new_url');
    expect(commands).not.toContain('open_release_page');
  });
});
