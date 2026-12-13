#!/usr/bin/env python3
"""Whole-tree audit of the state/robustness classes that already bit us.

Complements `css-audit.py` (visual) with the runtime half: panics that kill a
thread, listeners that outlive their component, commands the UI can call but
the app never registered.

Usage:
    python3 scripts/state-audit.py
    python3 scripts/state-audit.py --class locks

Exit code is always 0: this reports, it does not gate. Wire a grep into CI once
the output is zero.
"""

from __future__ import annotations

import glob
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
BASELINE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "state-audit-baseline.json")
SRC = os.path.join(ROOT, "src-tauri", "src")
APP = os.path.join(ROOT, "src", "app")


def rust_files() -> list[str]:
    return sorted(glob.glob(os.path.join(SRC, "**", "*.rs"), recursive=True))


def ts_files() -> list[str]:
    return [f for f in sorted(glob.glob(os.path.join(APP, "**", "*.ts"), recursive=True)) if ".spec." not in f]


def read(path: str) -> str:
    try:
        return open(path, encoding="utf-8").read()
    except OSError:
        return ""


def production_part(text: str) -> str:
    """Everything before the test module: `unwrap` there is fine."""
    cut = text.find("#[cfg(test)]")
    return text[:cut] if cut > 0 else text


def load_baseline() -> dict:
    if not os.path.exists(BASELINE):
        return {}
    try:
        import json

        return json.load(open(BASELINE, encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def report(title: str, rows: list[str], hint: str = "", baseline: dict | None = None) -> list[str]:
    """Print a class, separating what is already accepted from what is new.

    A raw count of swallowed rejections is useless once it reaches thirty: the
    next real one hides in the noise. The baseline records how many each file
    already had, so the report is about *new* findings — line numbers move, the
    count per file does not.
    """
    known = baseline or {}
    per_file: dict[str, list[str]] = {}
    for row in rows:
        path = row.split("  ", 1)[0].split(":")[0]
        per_file.setdefault(path, []).append(row)

    new_rows: list[str] = []
    accepted = 0
    for path, items in per_file.items():
        allowed = known.get(path, 0)
        if len(items) > allowed:
            new_rows.extend(items[allowed:])
        accepted += min(allowed, len(items))

    header = f"{len(new_rows)} new / {accepted} known"
    print(f"\n== {title} ({header})")
    if hint:
        print(f"   {hint}")
    for row in new_rows[:25]:
        print(f"   NEW  {row}")
    if len(new_rows) > 25:
        print(f"   … {len(new_rows) - 25} más")
    return new_rows


def poisoned_locks() -> list[str]:
    """A poisoned mutex must not turn every later lock into a panic."""
    rows: list[str] = []
    pattern = re.compile(r"\b(lock|read|write)\(\)\s*\.unwrap\(\)")
    for path in rust_files():
        for number, line in enumerate(production_part(read(path)).splitlines(), 1):
            if pattern.search(line):
                rows.append(f"{os.path.relpath(path, ROOT)}:{number}  {line.strip()[:70]}")
    return rows


def unregistered_commands() -> list[str]:
    """A command the frontend can invoke but `generate_handler!` never lists."""
    declared: set[str] = set()
    for path in rust_files():
        text = production_part(read(path))
        # the attribute may be followed by doc comments and other attributes
        for match in re.finditer(r"#\[tauri::command\][\s\S]{0,300}?\bfn\s+(\w+)", text):
            declared.add(match.group(1))
    lib = read(os.path.join(SRC, "lib.rs"))
    registered = set(re.findall(r"commands::(\w+)", lib))
    return sorted(f"declared but not registered: {name}" for name in declared - registered)


def leaked_listeners() -> list[str]:
    """`listen(...)` with no unlisten in the same file outlives its owner."""
    rows: list[str] = []
    for path in ts_files():
        text = read(path)
        if "listen<" not in text and "listen(" not in text:
            continue
        if "unlisten" in text or "takeUntilDestroyed" in text:
            continue
        rows.append(f"{os.path.relpath(path, ROOT)}  listen(...) sin desuscripción")
    return rows


def leaked_timers() -> list[str]:
    rows: list[str] = []
    for path in ts_files():
        text = read(path)
        if "setInterval" in text and "clearInterval" not in text:
            rows.append(f"{os.path.relpath(path, ROOT)}  setInterval sin clearInterval")
    return rows


def swallowed_errors() -> list[str]:
    """`.catch(() => undefined)` hides a failure from the user and from us."""
    rows: list[str] = []
    pattern = re.compile(r"\.catch\(\(\s*\)\s*=>\s*(undefined|void 0|\{\s*\})\s*\)")
    for path in ts_files():
        for number, line in enumerate(read(path).splitlines(), 1):
            if pattern.search(line):
                rows.append(f"{os.path.relpath(path, ROOT)}:{number}  {line.strip()[:70]}")
    return rows



INTERACTIVE_ROLES = {
    "slider", "button", "tab", "switch", "checkbox", "radio",
    "option", "menuitem", "menuitemcheckbox", "combobox", "spinbutton",
}

def fake_roles() -> list[str]:
    """An interactive `role=` on an element with no keyboard path.

    `role="slider"` on a div without `tabindex` and without a key handler is a
    promise the app cannot keep: assistive tech announces an operable control
    that nothing operates. Same for button-like roles on non-`<button>` nodes.
    """
    rows: list[str] = []
    role = re.compile(r'role="([\w-]+)"')
    for path in [f for f in glob.glob(os.path.join(ROOT, "src", "app", "**", "*.html"), recursive=True)]:
        text = read(path)
        for match in role.finditer(text):
            if match.group(1) not in INTERACTIVE_ROLES:
                continue
            # the tag that carries it, from the previous "<"
            start = text.rfind("<", 0, match.start())
            end = text.find(">", match.start())
            tag = text[start : end + 1]
            if tag.startswith("<button") or tag.startswith("<input") or tag.startswith("<select") or tag.startswith("<textarea"):
                continue
            if "tabindex" in tag or "keydown" in tag or "keyup" in tag:
                continue
            line = text[: match.start()].count("\n") + 1
            rows.append(
                f"{os.path.relpath(path, ROOT)}:{line}  role={match.group(1)} sin tabindex/teclado"
            )
    return rows


def mouse_only_clicks() -> list[str]:
    """`(click)` on a non-interactive element with no keyboard path at all.

    Not every hit is a bug — a row that also answers Enter, or a backdrop that
    Esc closes, is fine — which is why this is reported against a baseline
    instead of failing the build. The rule to apply when reviewing one: name
    the keyboard equivalent in a comment, or give the element `tabindex` plus a
    key handler.
    """
    rows: list[str] = []
    for path in glob.glob(os.path.join(ROOT, "src", "app", "**", "*.html"), recursive=True):
        text = read(path)
        for match in re.finditer(r"<(\w+)([^>]*?)\(click\)", text, re.S):
            tag, attrs = match.group(1), match.group(2)
            if tag in ("button", "a", "input", "select", "textarea", "option", "label"):
                continue
            if "tabindex" in attrs or "keydown" in attrs or 'role="button"' in attrs:
                continue
            line = text[: match.start()].count("\n") + 1
            rows.append(f"{os.path.relpath(path, ROOT)}:{line}  <{tag}> click sin teclado")
    return rows

CHECKS = {
    "locks": ("poisoned mutex would panic every later lock", poisoned_locks),
    "commands": ("registered in generate_handler!", unregistered_commands),
    "listeners": ("TS listeners without unlisten", leaked_listeners),
    "timers": ("TS intervals without clear", leaked_timers),
    "errors": ("swallowed promise rejections", swallowed_errors),
    "roles": ("interactive roles without keyboard access", fake_roles),
    "clicks": ("mouse-only clicks on non-interactive elements", mouse_only_clicks),
}


def main(argv: list[str]) -> int:
    if "--update-baseline" in argv:
        # Accept today's findings as known, with a per-file count. Run this
        # only after reviewing them: it is a decision, not a formatting step.
        import json

        snapshot: dict[str, dict[str, int]] = {}
        for name, (_hint, check) in CHECKS.items():
            counts: dict[str, int] = {}
            for row in check():
                path = row.split("  ", 1)[0].split(":")[0]
                counts[path] = counts.get(path, 0) + 1
            if counts:
                snapshot[name] = counts
        json.dump(snapshot, open(BASELINE, "w", encoding="utf-8"), indent=2, sort_keys=True)
        total = sum(sum(counts.values()) for counts in snapshot.values())
        print(f"baseline escrito: {total} hallazgos aceptados en {BASELINE}")
        return 0

    chosen = [name for name in CHECKS if f"--class={name}" in argv or f"--{name}" in argv]
    for name, (hint, check) in CHECKS.items():
        if chosen and name not in chosen:
            continue
        baseline = load_baseline().get(name, {})
        report(name, check(), hint, baseline)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
