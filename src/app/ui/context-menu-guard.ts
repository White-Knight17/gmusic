/**
 * The WebView's own context menu ("Inspect Element", "Reload") has no place in
 * a desktop music player: right-click either belongs to the app or does
 * nothing. It used to appear on every surface without a handler of its own —
 * the header, the empty list area, the queue panel — while track rows worked.
 *
 * Editable fields are the exception: there the native Cut/Copy/Paste menu is
 * genuinely useful, so the default is left alone.
 */
export function installContextMenuGuard(): void {
  document.addEventListener('contextmenu', (event) => {
    const target = event.target as HTMLElement | null;
    if (target?.closest('input, textarea, [contenteditable="true"]')) {
      return;
    }
    event.preventDefault();
  });
}
