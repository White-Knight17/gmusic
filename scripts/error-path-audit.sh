#!/usr/bin/env bash
# Read-only audit of the error paths that have no bound.
#
# The class: an error callback or a retry loop that fires as often as it fails.
# CPAL's error callback wrote 4 million lines (350 MB of stderr) in ninety
# seconds when a dead ALSA device kept failing its poll, and the process died
# under its own logging. The fix for that one call site is `eprintln_once!` /
# `note_audio_failure`; the fix for the *class* is this report, so the next
# unbounded path is named before it ships.
#
# Rules (brace-tracked line heuristics, not a parser: they name what a human
# must read, and a miss costs one review comment, not a wrong build):
#
#   rust  eprintln-unbounded   `eprintln!` inside a block closure
#                              (`move |..| {`, `|..| {`) whose body carries no
#                              `log_once` / `note_audio_failure` /
#                              `note_ignored_seek` / `eprintln_once!`
#   rust  unbounded-loop       `loop {` or `while true` in `player/` and
#                              `commands/` — the threads nobody waits for.
#                              Accepted in writing by a comment block directly
#                              above the loop carrying
#                              `error-path-audit: bounded — <reason>`: a
#                              malformed marker (no reason) is still reported,
#                              because "accepted" without a why is silence.
#   rust  spawn-unwrap         `.unwrap()` inside `thread::spawn` or a block
#                              closure: one panic there kills the thread the
#                              app needs, and panics are the other flood
#   ts    empty-catch          `.catch(() => undefined)`, `.catch(() => {})`,
#                              `catch {}` — a rejection nobody sees
#   ts    uncleared-interval   `setInterval(` in a file with no `clearInterval`
#
# Exit code is always 0: this is a report, not a gate, and it is not wired into
# CI. `bun run audit` is the entry point; `bun run audit -- --group <name>`
# narrows the output but never the scan.
set -uo pipefail

cd "$(dirname "$0")/.." || exit 0

RUST_SRC="src-tauri/src"
TS_SRC="src"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

GROUP_FILTER=""
while [ $# -gt 0 ]; do
  case "$1" in
    --group) GROUP_FILTER="${2:-}"; shift 2 ;;
    *) shift ;;
  esac
done

# One awk pass over a Rust file: walk every block closure / thread, report the
# target lines inside it. `mode` picks the pair of patterns, never the shape.
cat >"$WORK/scan.awk" <<'AWK'
function braces(s, from,   n, k, c) {
  n = 0
  for (k = from; k <= length(s); k++) {
    c = substr(s, k, 1)
    if (c == "{") n++
    else if (c == "}") n--
  }
  return n
}

function trim(s) {
  gsub(/^[[:space:]]+|[[:space:]]+$/, "", s)
  return s
}

# Skip a test module whole (inline `mod x { .. }`) instead of truncating the
# file: this repo interleaves test modules with shipped code, and a
# `#[cfg(test)]` on a single helper is not a boundary either.
{
  if (skip_depth > 0) {
    skip_depth += braces($0, 1)
    line[NR] = ""
    next
  }
  if (pending_cfg) {
    if ($0 ~ /^[[:space:]]*(pub[[:space:]]+)?mod[[:space:]]+[a-z_]/) {
      pending_cfg = 0
      if ($0 ~ /\{/) {
        skip_depth = braces($0, index($0, "{"))
        line[NR] = ""
        next
      }
    } else if ($0 !~ /^[[:space:]]*$/) {
      pending_cfg = 0
    }
  }
  if ($0 ~ /^[[:space:]]*#\[cfg\(test\)\]/) {
    pending_cfg = 1
  }
  line[NR] = $0
}
END {
  stop = NR

  if (mode == "eprintln") {
    opener = "(move[[:space:]]+)?\\|[^|]*\\|"
    target = "eprintln!"
    guard = "log_once|note_audio_failure|note_ignored_seek|eprintln_once!"
    group = "eprintln-unbounded"
  } else {
    opener = "thread::spawn|move[[:space:]]+\\|"
    target = "\\.unwrap\\(\\)"
    guard = ""
    group = "spawn-unwrap"
  }

  for (j = 1; j <= stop; j++) {
    text = line[j]
    if (text ~ /^[[:space:]]*(\/\/|\*)/) continue
    if (!match(text, opener)) continue
    after = RSTART + RLENGTH
    if (match(substr(text, after), /\{/)) {
      from = after
    } else if (j + 1 <= stop && line[j + 1] ~ /^[[:space:]]*\{/ && trim(text) ~ /\|$/) {
      # `move |x|` then `{` on the next line: still this closure's body.
      from = length(text) + 1
    } else {
      # An expression closure (`|x| x.unwrap()`, `.map(|p| f(p))`) spans no
      # run of lines: the `{` that follows belongs to the enclosing block.
      continue
    }

    depth = 0
    seen_guard = 0
    for (k = j; k <= stop; k++) {
      if (k > j && depth > 0 && line[k] ~ target && line[k] !~ /^[[:space:]]*(\/\/|\*)/) {
        if (guard != "" && seen_guard) {
          # bounded already
        } else {
          printf "%s\t%s:%d: %s\n", group, file, k, trim(line[k])
        }
      }
      if (guard != "" && line[k] ~ guard) seen_guard = 1
      depth += braces(line[k], (k == j) ? from : 1)
      if (k > j && depth <= 0) break
    }
  }
}
AWK

rules() {
  printf 'error-path audit — read-only, exit code always 0\n\n'
  printf 'rust  eprintln-unbounded   eprintln! in a block closure with no log_once/note_audio_failure/note_ignored_seek/eprintln_once!\n'
  printf 'rust  unbounded-loop       loop { / while true in player/ and commands/, unless accepted above it with "error-path-audit: bounded — <reason>"\n'
  printf 'rust  spawn-unwrap         .unwrap() inside thread::spawn or a block closure\n'
  printf 'ts    empty-catch          .catch(() => undefined|{}), catch {}\n'
  printf 'ts    uncleared-interval   setInterval( in a file with no clearInterval\n\n'
}

# Test modules are not shipped error paths: `unwrap` in a test is the point.
rust_sources() {
  find "$RUST_SRC" -name '*.rs' -type f \
    -not -name 'tests.rs' -not -path '*/tests/*' | sort
}

rust_unbounded_loop() {
  awk -v file="$1" '
    function braces(s, from,   n, k, c) {
      n = 0
      for (k = from; k <= length(s); k++) {
        c = substr(s, k, 1)
        if (c == "{") n++
        else if (c == "}") n--
      }
      return n
    }
    function trim(s) {
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", s)
      return s
    }
    # An accepted loop carries `error-path-audit: bounded — <reason>` in the
    # comment block directly above it (no blank line, no code in between).
    # The reason is the whole point: the marker alone is not an acceptance, so
    # a truncated marker keeps the finding instead of silencing the rule.
    function accepted(n,   k, text, at, rest) {
      for (k = n - 1; k >= 1 && k >= n - 6; k--) {
        text = trim(lines[k])
        if (text == "") break
        if (substr(text, 1, 2) != "//") break
        at = index(text, "error-path-audit: bounded")
        if (at > 0) {
          rest = trim(substr(text, at + length("error-path-audit: bounded")))
          gsub(/^[—–-]+[[:space:]]*/, "", rest)
          return length(rest) >= 8
        }
      }
      return 0
    }
    { lines[NR] = $0 }
    skip_depth > 0 {
      skip_depth += braces($0, 1)
      next
    }
    pending_cfg {
      if ($0 ~ /^[[:space:]]*(pub[[:space:]]+)?mod[[:space:]]+[a-z_]/) {
        pending_cfg = 0
        if ($0 ~ /\{/) { skip_depth = braces($0, index($0, "{")); next }
      } else if ($0 !~ /^[[:space:]]*$/) {
        pending_cfg = 0
      }
    }
    /^[[:space:]]*#\[cfg\(test\)\]/ { pending_cfg = 1; next }
    /^[[:space:]]*(loop[[:space:]]*\{|while[[:space:]]+true[[:space:]]*\{)/ {
      if (accepted(NR)) next
      text = $0
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", text)
      printf "unbounded-loop\t%s:%d: %s\n", file, NR, text
    }
  ' "$1"
}

ts_files() {
  find "$TS_SRC" -name '*.ts' -type f -not -name '*.spec.ts' \
    -not -path '*/node_modules/*' | sort
}

ts_empty_catch() {
  local file="$1" line
  grep -nE '\.catch\(\s*\(\)\s*=>\s*(\{\s*\}|undefined|null)\s*\)|catch\s*\{\s*\}' "$file" 2>/dev/null \
    | cut -d: -f1 | while IFS= read -r line; do
        printf 'empty-catch\t%s:%s\n' "$file" "$line"
      done
}

ts_uncleared_interval() {
  local file="$1" line
  if grep -q 'clearInterval' "$file" 2>/dev/null; then
    return 0
  fi
  grep -n 'setInterval(' "$file" 2>/dev/null \
    | cut -d: -f1 | while IFS= read -r line; do
        printf 'uncleared-interval\t%s:%s\n' "$file" "$line"
      done
}

: >"$WORK/findings"
while IFS= read -r file; do
  awk -v file="$file" -v mode=eprintln -f "$WORK/scan.awk" "$file" >>"$WORK/findings"
  awk -v file="$file" -v mode=unwrap -f "$WORK/scan.awk" "$file" >>"$WORK/findings"
  case "$file" in
    "$RUST_SRC/player/"*|"$RUST_SRC/commands/"*) rust_unbounded_loop "$file" >>"$WORK/findings" ;;
  esac
done < <(rust_sources)

while IFS= read -r file; do
  ts_empty_catch "$file" >>"$WORK/findings"
  ts_uncleared_interval "$file" >>"$WORK/findings"
done < <(ts_files)

# Nesting reports the same line once per enclosing closure (`setup(move |app|`
# wrapping a `thread::spawn`): a human reads a site, not a depth.
awk -F'\t' '!seen[$0]++' "$WORK/findings" >"$WORK/unique"
mv "$WORK/unique" "$WORK/findings"

rules

for group in eprintln-unbounded unbounded-loop spawn-unwrap empty-catch uncleared-interval; do
  [ -n "$GROUP_FILTER" ] && [ "$group" != "$GROUP_FILTER" ] && continue
  count=$(awk -F'\t' -v g="$group" '$1 == g' "$WORK/findings" | wc -l)
  printf '%s — %s finding(s)\n' "$group" "$count"
  awk -F'\t' -v g="$group" '$1 == g { printf "  %s\n", $2 }' "$WORK/findings"
  printf '\n'
done

printf 'summary (count per rule)\n'
for group in eprintln-unbounded unbounded-loop spawn-unwrap empty-catch uncleared-interval; do
  printf '  %-20s %s\n' "$group" "$(awk -F'\t' -v g="$group" '$1 == g' "$WORK/findings" | wc -l)"
done
printf '  %-20s %s\n' total "$(wc -l <"$WORK/findings")"

exit 0
