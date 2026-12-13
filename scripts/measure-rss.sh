#!/usr/bin/env bash
# Sample the resident memory of G-Music while it runs.
#
# The app is a Tauri shell, so the footprint is three processes:
#   - the Rust binary (g-music)
#   - WebKitWebProcess (the webview running the Angular UI)
#   - WebKitNetworkProcess
#
# The first version of this script matched the project name, which is also the
# Angular project name — so it measured the Vite dev server instead of
# the app (618 MB that had nothing to do with playback). It now matches the
# binary by its exact comm name and only sums the WebKit children of that pid,
# so other apps' webviews never leak into the number.
#
# Usage: ./scripts/measure-rss.sh [seconds] [label]
#   1) start the app:  bun run tauri dev    (or the release binary)
#   2) run this script in another terminal

set -euo pipefail

SECONDS_TO_SAMPLE="${1:-30}"
LABEL="${2:-idle}"
INTERVAL=5

rss_kb() {
  awk '/VmRSS/ {print $2}' "/proc/$1/status" 2>/dev/null || echo 0
}

# Exact binary names (comm is capped at 15 chars, both fit).
app_pids() {
  ps -eo pid=,comm= | awk '$2 == "g-music" || $2 == "g_music" {print $1}'
}

# Every descendant pid of the given roots, one level at a time.
descendants() {
  local frontier=("$@") next=()
  while [ ${#frontier[@]} -gt 0 ]; do
    next=()
    for pid in "${frontier[@]}"; do
      while read -r child; do
        [ -n "$child" ] && next+=("$child")
      done < <(pgrep -P "$pid" 2>/dev/null || true)
    done
    [ ${#next[@]} -eq 0 ] && break
    printf '%s\n' "${next[@]}"
    frontier=("${next[@]}")
  done
}

mapfile -t roots < <(app_pids)
if [ ${#roots[@]} -eq 0 ]; then
  echo "G-Music is not running: start it with 'bun run tauri dev' or the release binary." >&2
  exit 1
fi

if [ ${#roots[@]} -gt 1 ]; then
  echo "warning: ${#roots[@]} G-Music instances running (${roots[*]}); summing all of them." >&2
fi

echo "label=$LABEL app_pids=${roots[*]} sampling=${SECONDS_TO_SAMPLE}s"
printf '%-8s %-12s %-12s %-14s %-10s\n' "t(s)" "app(MB)" "webview(MB)" "network(MB)" "total(MB)"

elapsed=0
while [ "$elapsed" -le "$SECONDS_TO_SAMPLE" ]; do
  app_kb=0
  web_kb=0
  net_kb=0
  for root in "${roots[@]}"; do
    app_kb=$((app_kb + $(rss_kb "$root")))
  done
  while read -r pid; do
    [ -z "$pid" ] && continue
    comm="$(ps -o comm= -p "$pid" 2>/dev/null || true)"
    case "$comm" in
      WebKitWebProces*) web_kb=$((web_kb + $(rss_kb "$pid"))) ;;
      WebKitNetworkPr*) net_kb=$((net_kb + $(rss_kb "$pid"))) ;;
    esac
  done < <(descendants "${roots[@]}")

  total_kb=$((app_kb + web_kb + net_kb))
  printf '%-8s %-12s %-12s %-14s %-10s\n' \
    "$elapsed" "$((app_kb / 1024))" "$((web_kb / 1024))" "$((net_kb / 1024))" "$((total_kb / 1024))"
  sleep "$INTERVAL"
  elapsed=$((elapsed + INTERVAL))
done
