#!/usr/bin/env python3
"""Memory report for a process and its descendants.

Why this exists: summing RSS across a process tree overstates real usage,
because shared pages (libraries, fonts, GPU buffers) are counted once per
process. PSS divides every shared page among the processes that map it, so the
sum of PSS is the honest number to quote.

Usage:
    python3 scripts/mem-report.py chromium
    python3 scripts/mem-report.py g-music
    python3 scripts/mem-report.py chromium g-music

Names are matched case-insensitively against the process command name (Linux
truncates it to 15 characters, so `WebKit` matches `WebKitWebProcess`).
"""

from __future__ import annotations

import os
import sys


def read_proc(pid: int) -> tuple[str, int, int, int] | None:
    try:
        stat = open(f"/proc/{pid}/stat").read().rsplit(") ", 1)
        name = stat[0].split("(")[-1]
        ppid = int(stat[1].split()[1])
        rss = pss = 0
        for line in open(f"/proc/{pid}/smaps_rollup"):
            if line.startswith("Rss:"):
                rss = int(line.split()[1])
            elif line.startswith("Pss:"):
                pss = int(line.split()[1])
        return name, ppid, rss, pss
    except (OSError, IndexError, ValueError):
        return None


def main(argv: list[str]) -> int:
    if not argv:
        print(__doc__.strip())
        return 2

    procs: dict[int, tuple[str, int, int, int]] = {}
    for entry in os.listdir("/proc"):
        if entry.isdigit():
            row = read_proc(int(entry))
            if row:
                procs[int(entry)] = row

    children: dict[int, list[int]] = {}
    for pid, (_, ppid, _, _) in procs.items():
        children.setdefault(ppid, []).append(pid)

    wanted = [name.lower() for name in argv]
    matched = [
        pid
        for pid, (name, _, _, _) in procs.items()
        if any(name.lower().startswith(w) for w in wanted)
    ]
    if not matched:
        print(f"No process matched: {', '.join(argv)}")
        return 1

    # Descendants of every match, deduplicated: a renderer has the same command
    # name as its browser, so it matches on its own AND arrives as a child.
    selected: set[int] = set()

    def collect(pid: int) -> None:
        if pid in selected:
            return
        selected.add(pid)
        for child in children.get(pid, []):
            collect(child)

    for pid in matched:
        collect(pid)

    def has_selected_ancestor(pid: int) -> bool:
        parent = procs.get(pid, ("", 0, 0, 0))[1]
        while parent in procs:
            if parent in selected:
                return True
            parent = procs[parent][1]
        return False

    # Print only the top-most matches; the rest are already inside their tree.
    roots = [pid for pid in matched if not has_selected_ancestor(pid)]

    def print_tree(pid: int, depth: int = 0) -> tuple[int, int]:
        name, _, rss, pss = procs.get(pid, ("?", 0, 0, 0))
        print(f"{'  ' * depth}{pid:>7} {name:<24} RSS {rss / 1024:7.1f} MB   PSS {pss / 1024:7.1f} MB")
        total_rss, total_pss = rss, pss
        for child in sorted(children.get(pid, [])):
            if child in selected:
                child_rss, child_pss = print_tree(child, depth + 1)
                total_rss += child_rss
                total_pss += child_pss
        return total_rss, total_pss

    for pid in sorted(roots):
        print("-" * 78)
        print_tree(pid)

    # The total counts every selected process exactly once, never per tree.
    rss_sum = sum(procs[pid][2] for pid in selected)
    pss_sum = sum(procs[pid][3] for pid in selected)
    print("-" * 78)
    print(
        f"{'TOTAL':>32}              RSS {rss_sum / 1024:7.1f} MB   PSS {pss_sum / 1024:7.1f} MB"
        f"   ({len(selected)} procesos)"
    )
    print("Quote the PSS total: RSS adds shared pages once per process.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
