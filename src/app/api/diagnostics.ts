/**
 * The renderer's half of the `stderr` bound (`src-tauri/src/diagnostics.rs`).
 *
 * An error path with no end floods the devtools console exactly like a CPAL
 * error callback floods the terminal: the same line a million times hides the
 * real one and slows the tab down. `logOnce` is the bound: one line per key
 * per session, silence after.
 */
const written = new Set<string>();

/**
 * Write through `console.error` only when `key` is news in this session.
 *
 * Returns whether the line was written. Pass a key that names the **site**
 * (`player.queue-advance-failed`), never a value that changes per call: a key
 * built from a message or an id would defeat the bound.
 */
export function logOnce(key: string, ...args: unknown[]): boolean {
  if (written.has(key)) {
    return false;
  }
  written.add(key);
  console.error(...args);
  return true;
}
