#!/usr/bin/env bash
# Sample G-Music's PSS a few times and print one labelled number per state.
#
# Why: a single reading swings ±35 MB between consecutive reads of the *same*
# state (the webview garbage-collects and decodes images while you look at it),
# so a per-step difference smaller than that is invisible in one shot. Take the
# median of a few samples instead.
#
# Usage:
#   ./scripts/step-mem.sh idle
#   ./scripts/step-mem.sh portadas
#   ./scripts/step-mem.sh portadas 5      # more samples, slower but steadier
#
# Run it from anywhere: it resolves the repo root itself.

set -euo pipefail

# Sample numbers are printed with a dot: a comma-decimal locale breaks both
# `sort -n` and `printf %f` further down.
export LC_ALL=C

LABEL="${1:-state}"
SAMPLES="${2:-3}"
cd "$(dirname "$0")/.."

if [ "$SAMPLES" -lt 1 ]; then
  echo "samples must be >= 1" >&2
  exit 2
fi

pss_of() {
  python3 scripts/mem-report.py g-music 2>/dev/null \
    | awk '/TOTAL/ {for (i = 1; i < NF; i++) if ($i == "PSS") print $(i + 1)}'
}

values=()
for ((i = 0; i < SAMPLES; i++)); do
  value="$(pss_of)"
  if [ -z "$value" ]; then
    echo "G-Music is not running: start it with 'bun run tauri dev'." >&2
    exit 1
  fi
  values+=("$value")
  [ "$i" -lt $((SAMPLES - 1)) ] && sleep 2
done

median="$(
  printf '%s\n' "${values[@]}" \
    | sort -n \
    | awk '{v[NR] = $1} END {print (NR % 2) ? v[(NR + 1) / 2] : (v[NR / 2] + v[NR / 2 + 1]) / 2}'
)"

printf '%-16s PSS %8.1f MB   (muestras: %s)\n' "$LABEL" "$median" "${values[*]}"
