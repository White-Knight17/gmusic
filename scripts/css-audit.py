#!/usr/bin/env python3
"""CSS audit for the Angular app: report what breaks themes, a11y or perf.

Why a script: the rules below are the ones this project already broke once
(hardcoded colours that ignored the 17 themes, a `width` transition that
relaid out every frame, classes left behind when a view moved). A reminder in
prose gets skimmed; a command that prints the offenders does not.

Usage:
    python3 scripts/css-audit.py            # everything
    python3 scripts/css-audit.py --dead     # only unused classes

Exit code is 0 always: this reports, it does not gate. Wire it into CI with a
grep on the output when the noise floor is zero.
"""

from __future__ import annotations

import glob
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src")
APP = os.path.join(ROOT, "app")


def component_files(pattern: str) -> list[str]:
    return sorted(glob.glob(os.path.join(APP, "**", pattern), recursive=True))


def read(path: str) -> str:
    try:
        return open(path, encoding="utf-8").read()
    except OSError:
        return ""


def report(title: str, rows: list[str], hint: str = "") -> None:
    print(f"\n== {title} ({len(rows)})")
    if hint:
        print(f"   {hint}")
    for row in rows[:30]:
        print(f"   {row}")
    if len(rows) > 30:
        print(f"   … {len(rows) - 30} más")


def hardcoded_colours() -> list[str]:
    """Literal colours in components: they do not follow the active theme."""
    rows: list[str] = []
    pattern = re.compile(r"#[0-9a-fA-F]{3,8}\b|rgba?\(\s*\d")
    for path in component_files("*.scss"):
        for number, line in enumerate(read(path).splitlines(), 1):
            if "var(--" in line or "url(" in line:
                continue
            if pattern.search(line):
                rows.append(f"{os.path.relpath(path, ROOT)}:{number}  {line.strip()[:70]}")
    return rows


def layout_animations() -> list[str]:
    """Transitions/animations on properties that relayout every frame."""
    rows: list[str] = []
    bad = re.compile(r"(transition|animation)[^;]*\b(width|height|top|left|right|bottom|margin|padding)\b")
    for path in component_files("*.scss") + [os.path.join(ROOT, "styles.scss")]:
        for number, line in enumerate(read(path).splitlines(), 1):
            if bad.search(line):
                rows.append(f"{os.path.relpath(path, ROOT)}:{number}  {line.strip()[:70]}")
    return rows


def important() -> list[str]:
    rows: list[str] = []
    for path in component_files("*.scss") + [os.path.join(ROOT, "styles.scss")]:
        for number, line in enumerate(read(path).splitlines(), 1):
            if "!important" in line:
                rows.append(f"{os.path.relpath(path, ROOT)}:{number}  {line.strip()[:70]}")
    return rows


def focus_removed() -> list[str]:
    """`outline: none` with no visible replacement in the same rule block."""
    rows: list[str] = []
    for path in component_files("*.scss") + [os.path.join(ROOT, "styles.scss")]:
        text = read(path)
        for match in re.finditer(r"([^{}]+)\{([^}]*)\}", text):
            selector, body = match.group(1).strip(), match.group(2)
            if "outline: none" not in body:
                continue
            if "box-shadow" in body or "outline:" in body.replace("outline: none", ""):
                continue
            # A separate `x:focus-visible` rule with a visible indicator counts.
            base = selector.split(":")[0].strip()
            if re.search(re.escape(base) + r":focus-visible[^{]*\{[^}]*(box-shadow|border|outline:(?!\s*none))", text):
                continue
            line = text[: match.start()].count("\n") + 1
            rows.append(f"{os.path.relpath(path, ROOT)}:{line}  {selector[:50]}")
    return rows


def dead_classes() -> list[str]:
    """Classes styled by a component that its own template/TS never mentions."""
    rows: list[str] = []
    for css in component_files("*.component.scss"):
        base = css[: -len(".scss")]
        source = read(base + ".html") + read(base + ".ts")
        if not source:
            continue
        for cls in sorted(set(re.findall(r"\.([a-zA-Z][\w-]+)(?=[\s,:>+~.{[])", read(css)))):
            if cls.startswith("ng-") or cls in source:
                continue
            rows.append(f"{cls:28} {os.path.relpath(css, ROOT)}")
    return rows


def global_box_sizing() -> list[str]:
    text = read(os.path.join(ROOT, "styles.scss"))
    if re.search(r"\*,\s*\n?\s*\*::before", text):
        return []
    return ["styles.css has no `*, *::before, *::after { box-sizing: border-box }` reset"]



def orphan_selectors() -> list[str]:
    """A rule that lost a selector, and the shape that causes it.

    Two signals, both from the bug that left `input` unstyled:

    - **cause**: a line ending in `,` whose next line is a comment — someone
      inserted something between two selectors of the same list;
    - **symptom**: a rule whose selector list mixes the universal selector with
      element selectors (`input, *, *::before`). A reset uses universals only,
      so a mix means a list was absorbed.

    Legitimate multi-line lists (`*,` / `*::before,`) are not flagged.
    """
    rows: list[str] = []
    files = component_files("*.scss") + [os.path.join(ROOT, "styles.scss")]
    for path in files:
        text = read(path)
        lines = text.splitlines()
        for index, line in enumerate(lines):
            stripped = line.strip()
            if stripped.endswith(","):
                following = next(
                    (candidate.strip() for candidate in lines[index + 1 :] if candidate.strip()),
                    "",
                )
                if following.startswith("/*") or following.startswith("//"):
                    rows.append(
                        f"{os.path.relpath(path, ROOT)}:{index + 1}  comment inside a selector list"
                    )
        for match in re.finditer(r"([^{}]+)\{", text):
            selector = match.group(1).strip()
            if "\n" not in selector and not selector.endswith(","):
                pass
            parts = [part.strip() for part in selector.split(",") if part.strip()]
            if not parts or not any("@" in part for part in parts):
                has_universal = any(part.startswith("*") or part.startswith("::") for part in parts)
                has_element = any(re.fullmatch(r"[a-z][a-z0-9]*", part) for part in parts)
                if has_universal and has_element:
                    line = text[: match.start()].count("\n") + 1
                    rows.append(
                        f"{os.path.relpath(path, ROOT)}:{line}  universal mixed with element: {', '.join(parts)[:60]}"
                    )
    return rows

def main(argv: list[str]) -> int:
    only_dead = "--dead" in argv
    if not only_dead:
        report(
            "hardcoded colours in components",
            hardcoded_colours(),
            "A scrim over artwork is fine (`#000`/`#fff` on a cover); anything else belongs in a token.",
        )
        report("layout-animating transitions", layout_animations(), "Only transform/opacity are compositor-friendly.")
        report("!important", important(), "Acceptable only in the prefers-reduced-motion override.")
        report("outline removed without a ring", focus_removed())
        report("global box-sizing", global_box_sizing())
        report(
            "selector lists interrupted mid-way",
            orphan_selectors(),
            "A comma followed by a comment or `*` usually means a rule lost a selector.",
        )
    report("classes styled but never used", dead_classes(), "A view that moved leaves its rules behind.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
