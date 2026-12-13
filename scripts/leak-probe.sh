#!/usr/bin/env bash
# Measure whether a running G-Music leaks, instead of promising that it does not.
#
# Why this exists: the NVIDIA proprietary + Wayland path leaked one
# `anon_inode:sync_file` descriptor per painted frame inside `WebKitWebProcess`
# (217 -> 4160 fds in five minutes, 4092 of them `sync_file`) and nobody noticed
# until the driver wedged and WebKit aborted the web process. The measurement
# that found it was hand-rolled from `/proc` in a terminal, twice, and the first
# version was taken while the app was idle — which produced a false "flat"
# (157 -> 157 over 5m48s, refuted later at ~490-1000/min under real use). This
# script makes that measurement repeatable: same windows, same numbers, a
# verdict that says which series moved and how fast.
#
# What it reads, all from /proc, read-only:
#   app   = the `g-music` process (dev binary, custom target dir, or release)
#   web   = its child `WebKitWebProcess` (the webview)
#   series= fd count, RSS, and — the finding above — the number of
#           `anon_inode:sync_file` descriptors in the web process
#
# It never kills, never signals, never writes outside $TMPDIR, never needs root,
# and never touches the app it samples.
#
# Usage:
#   bash scripts/leak-probe.sh                 # 600 s, one sample every 10 s
#   bash scripts/leak-probe.sh 300             # 5 minutes
#   bash scripts/leak-probe.sh 300 5           # 5 minutes, every 5 s
#   bun run leak-probe 300 5                   # same, via bun (no `--`)
#   bash scripts/leak-probe.sh --self-test     # exercise the verdict logic
#
# Exit codes: 0 = sampled, nothing GROWING; 1 = app not running; 2 = bad usage;
#             3 = at least one series came back GROWING.
#
# Verdict logic (per series, per uninterrupted segment):
#   GROWING  when, over the window:   growth = last - first >= min_abs
#                                and  no sample ever fell below the previous
#                                     one by more than `allow` (monotonic)
#                                and  the second half still rose
#                                     (last - middle > allow)
#            `min_abs` is 2 for fd counts and 4096 kB (4 MB) for RSS; `allow` is
#            0 for fd counts and 2048 kB for RSS, because the webview frees
#            megabytes between two reads of the same state (measured ±35 MB) and
#            a single freed descriptor is already meaningful.
#   flat     otherwise, with the reason: backed off (not monotonic), no
#            meaningful total change, or grew and then plateaued (a cache, not a
#            leak).
#   A series that a restart cut short is reported as such, never as growth.

set -uo pipefail
# Sample numbers are printed with a dot: a comma-decimal locale breaks awk.
export LC_ALL=C

DURATION=600
INTERVAL=10
LOG=""
SELFTEST=0
MODE="app"
FORCED_APP_PID=""
POS=0
LAST_VERDICT=""
LAST_DESC=""
LOG_READY=0

usage() {
  cat <<'USAGE'
leak-probe — sample a running G-Music for leaks (read-only, /proc only)

  bash scripts/leak-probe.sh [seconds] [interval]
  bun run leak-probe [seconds] [interval]

  seconds   window to sample (default 600)
  interval  seconds between samples (default 10)

Options
  --seconds N    same as the first positional
  --interval N   same as the second positional
  --log PATH     log file (default $TMPDIR/g-music-leak-probe-<stamp>.log)
  --self-test    run the verdict logic against synthetic processes
                 (an fd grower and a plain `sleep`); needs no running app
  -h, --help     this text

Columns: t(s), clock, app fds, app RSS (MB), web fds, web RSS (MB), and the
web process's `anon_inode:sync_file` fds.

Verdict per series: flat, or GROWING with the measured rate per minute.
GROWING is never inferred from a total: it needs monotonic growth, a second
half that still rises, and a minimum change.

Exit codes: 0 sampled/flat, 1 app not running, 2 bad usage, 3 GROWING.
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    --seconds) DURATION="${2:-}"; shift 2 ;;
    --interval) INTERVAL="${2:-}"; shift 2 ;;
    --log) LOG="${2:-}"; shift 2 ;;
    --self-test) SELFTEST=1; shift ;;
    -h|--help|help) usage; exit 0 ;;
    -*) echo "leak-probe: unknown option: $1" >&2; usage >&2; exit 2 ;;
    *)
      case "$POS" in
        0) DURATION="$1"; POS=1 ;;
        1) INTERVAL="$1"; POS=2 ;;
        *) echo "leak-probe: too many arguments: $1" >&2; exit 2 ;;
      esac
      shift
      ;;
  esac
done

case "$DURATION" in ''|*[!0-9]*) echo "leak-probe: seconds must be a positive integer" >&2; exit 2 ;; esac
case "$INTERVAL" in ''|*[!0-9]*) echo "leak-probe: interval must be a positive integer" >&2; exit 2 ;; esac
[ "$INTERVAL" -ge 1 ] || { echo "leak-probe: interval must be >= 1" >&2; exit 2; }
[ "$DURATION" -ge 1 ] || { echo "leak-probe: seconds must be >= 1" >&2; exit 2; }
[ "$DURATION" -ge $((INTERVAL * 3)) ] || {
  echo "leak-probe: warning: $DURATION s at one sample every $INTERVAL s gives fewer" >&2
  echo "           than 3 samples; a series needs 3 to answer anything." >&2
}

# ---------------------------------------------------------------- /proc reads

fd_count() { ls -1 "/proc/$1/fd" 2>/dev/null | wc -l; }

# The count the whole feature came from: `ls -l /proc/<pid>/fd | grep -c sync_file`.
# A descriptor's symlink target for a dma fence is exactly
# `anon_inode:sync_file`; the match is on the substring so a synthetic probe can
# produce one (a file literally named `anon_inode:sync_file`).
sync_count() { ls -l "/proc/$1/fd" 2>/dev/null | grep -c 'anon_inode:sync_file' || true; }

rss_kb() {
  local kb
  kb="$(awk '/^VmRSS:/ {print $2; hit = 1} END {if (!hit) print 0}' "/proc/$1/status" 2>/dev/null)"
  printf '%s\n' "${kb:-0}"
}

exe_of() { readlink "/proc/$1/exe" 2>/dev/null || true; }

comm_of() { cat "/proc/$1/comm" 2>/dev/null || true; }

# The app is found by its exact process name, which is the same for the release
# binary, the AppImage wrapper's child and a `tauri dev` build in a custom
# CARGO_TARGET_DIR (~/.cache/gmusic-target/debug/g-music) — the name, not the
# path, is what identifies it. The /proc/<pid>/exe fallback covers a build whose
# main thread renamed itself out of `pgrep -x`.
app_pids() {
  {
    pgrep -x g-music 2>/dev/null || true
    pgrep -x g_music 2>/dev/null || true
    local link pid
    for link in /proc/[0-9]*/exe; do
      pid="${link#/proc/}"
      pid="${pid%/exe}"
      case "$(readlink "$link" 2>/dev/null || true)" in
        */g-music|*/g_music) printf '%s\n' "$pid" ;;
      esac
    done
  } | sort -u
}

# Every descendant pid of the given roots, one level at a time (a webview is a
# direct child today, but the layout is not ours to guarantee).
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

# First WebKit web process among the app's descendants.
web_pid_of() {
  local app="$1" pid
  while read -r pid; do
    [ -z "$pid" ] && continue
    case "$(comm_of "$pid")" in
      WebKitWebProces*) printf '%s\n' "$pid"; return 0 ;;
    esac
  done < <(descendants "$app")
  return 1
}

# --------------------------------------------------------------------- output

log_init() {
  [ -n "$LOG" ] || LOG="${TMPDIR:-/tmp}/g-music-leak-probe-$(date +%Y%m%d-%H%M%S).log"
  local dir
  dir="$(dirname "$LOG")"
  [ -d "$dir" ] || mkdir -p "$dir" 2>/dev/null || true
  : >>"$LOG" 2>/dev/null || { echo "leak-probe: cannot write $LOG" >&2; exit 2; }
  LOG_READY=1
}

emit() {
  printf '%s\n' "$*"
  [ "$LOG_READY" = 1 ] && printf '%s\n' "$*" >>"$LOG"
}

table_header() {
  emit "$(printf '%-8s %-10s %8s %8s %8s %8s %9s' 't(s)' 'clock' 'app-fd' 'app-MB' 'web-fd' 'web-MB' 'web-sync')"
}

table_row() { # elapsed app_fd app_rss web_fd web_rss web_sync mark
  local mark="${7:-}" app_mb web_mb
  app_mb="$(awk -v k="$3" 'BEGIN { if (k == "") print "-"; else printf "%.1f", k / 1024 }')"
  web_mb="$(awk -v k="$5" 'BEGIN { if (k == "") print "-"; else printf "%.1f", k / 1024 }')"
  emit "$(printf '%-8s %-10s %8s %8s %8s %8s %9s%s' \
    "$1" "$(date +%H:%M:%S)" "$2" "$app_mb" "$4" "$web_mb" "$6" "$mark")"
}

note() { emit "-- $(date +%H:%M:%S)  note: $*"; }

# -------------------------------------------------------------------- verdict

# verdict label unit min_abs allow span_seconds values...
#   unit = fds | kb. Sets LAST_VERDICT (flat|GROWING|insufficient) and LAST_DESC.
verdict() {
  local label="$1" unit="$2" min_abs="$3" allow="$4" span="$5"
  shift 5
  local -a v=("$@")
  local n=${#v[@]}
  LAST_VERDICT="insufficient"
  LAST_DESC=""
  if [ "$n" -lt 3 ]; then
    emit "$(printf 'verdict  %-9s %-12s %d sample(s) over %ss: not enough to answer (needs 3)' \
      "$label" "$LAST_VERDICT" "$n" "$span")"
    return
  fi

  local first="${v[0]}" last="${v[$((n - 1))]}" mid="${v[$((n / 2))]}"
  local drops=0 i
  for ((i = 1; i < n; i++)); do
    [ "${v[i]}" -lt "$((v[i - 1] - allow))" ] && drops=$((drops + 1))
  done
  local growth=$((last - first)) still=$((last - mid))
  local rate
  rate="$(awk -v g="$growth" -v s="$span" 'BEGIN { if (s > 0) printf "%.2f", g * 60 / s; else printf "0" }')"

  local desc
  if [ "$unit" = kb ]; then
    desc="$(awk -v f="$first" -v l="$last" -v r="$rate" \
      'BEGIN { printf "%.1f MB -> %.1f MB, %+.1f MB/min", f / 1024, l / 1024, r / 1024 }')"
  else
    desc="$(printf '%s -> %s, %+.2f/min' "$first" "$last" "$rate")"
  fi

  local reason=""
  if [ "$growth" -ge "$min_abs" ] && [ "$drops" -eq 0 ] && [ "$still" -gt "$allow" ]; then
    LAST_VERDICT="GROWING"
  else
    LAST_VERDICT="flat"
    if [ "$drops" -gt 0 ]; then
      reason="backed off $drops time(s): not monotonic"
    elif [ "$growth" -lt "$min_abs" ]; then
      reason="no meaningful total change"
    elif [ "$still" -le "$allow" ]; then
      reason="grew, then plateaued: bounded, not a leak"
    fi
  fi

  LAST_DESC="$desc"
  emit "$(printf 'verdict  %-9s %-12s %s  (%d samples over %ss)%s' \
    "$label" "$LAST_VERDICT" "$desc" "$n" "$span" "${reason:+  [$reason]}")"
}

# --------------------------------------------------------------- the sampler

A_FD=() A_RSS=() A_T0=0 A_LAST=0
W_FD=() W_RSS=() W_SYNC=() W_T0=0 W_LAST=0 W_PID=""
SEEN_GROWING=0
INCOMPLETE=0

reset_app_series() { A_FD=() A_RSS=(); A_T0="$1"; A_LAST="$1"; }

reset_web_series() {
  W_FD=() W_RSS=() W_SYNC=()
  W_T0="$1"
  W_LAST="$1"
  W_PID="${2:-}"
}

flush_app_series() {
  [ ${#A_FD[@]} -eq 0 ] && return 0
  local -a fd=("${A_FD[@]}") rss=("${A_RSS[@]}")
  A_FD=() A_RSS=()
  local span=$(( A_LAST - A_T0 ))
  verdict app-fds fds 2 0 "$span" "${fd[@]}"
  [ "$LAST_VERDICT" = GROWING ] && SEEN_GROWING=1
  verdict app-rss kb 4096 2048 "$span" "${rss[@]}"
  [ "$LAST_VERDICT" = GROWING ] && SEEN_GROWING=1
  return 0
}

flush_web_series() {
  [ ${#W_FD[@]} -eq 0 ] && return 0
  local -a fd=("${W_FD[@]}") rss=("${W_RSS[@]}") sync=("${W_SYNC[@]}")
  W_FD=() W_RSS=() W_SYNC=()
  local span=$(( W_LAST - W_T0 ))
  verdict web-fds fds 2 0 "$span" "${fd[@]}"
  [ "$LAST_VERDICT" = GROWING ] && SEEN_GROWING=1
  verdict web-rss kb 4096 2048 "$span" "${rss[@]}"
  [ "$LAST_VERDICT" = GROWING ] && SEEN_GROWING=1
  verdict web-sync fds 2 0 "$span" "${sync[@]}"
  if [ "$LAST_VERDICT" = GROWING ]; then
    SEEN_GROWING=1
    emit "ALERT    web-sync   the WebKitWebProcess is accumulating anon_inode:sync_file fds ($LAST_DESC)."
    emit "                    That is the GPU painting fence leak: see docs/RENDERING.md, then"
    emit "                    re-measure with GM_RENDERER=cpu (Skia paints on the CPU) or =safe."
  fi
  return 0
}

resolve_app() {
  if [ -n "$FORCED_APP_PID" ]; then
    [ -d "/proc/$FORCED_APP_PID" ] && printf '%s\n' "$FORCED_APP_PID"
    return 0
  fi
  app_pids
}

run_probe() {
  local elapsed=0 app web mark start_epoch
  local app0=""
  local warned=0

  app="$(resolve_app | head -1)"
  if [ -z "$app" ]; then
    echo "G-Music is not running: start it with 'bun run tauri dev' or the release binary," >&2
    echo "then run this probe in another terminal. (Nothing was sampled, nothing was touched.)" >&2
    return 1
  fi
  app0="$app"
  if [ "${MODE}" = app ] && [ "$(resolve_app | wc -l)" -gt 1 ]; then
    echo "leak-probe: warning: more than one g-music process is running; sampling pid $app only" >&2
  fi

  log_init
  emit "# g-music leak probe — $(date '+%Y-%m-%d %H:%M:%S')"
  emit "# window ${DURATION}s, interval ${INTERVAL}s"
  emit "# app pid=$app exe=$(exe_of "$app")"
  web="$(web_pid_of "$app" || true)"
  if [ -n "$web" ]; then
    emit "# web pid=$web comm=$(comm_of "$web")"
  else
    emit "# web pid=none (no WebKitWebProcess yet: it appears with the first UI paint)"
  fi
  emit "# log $LOG"
  table_header

  SEEN_GROWING=0
  INCOMPLETE=0
  W_PID=""
  reset_app_series 0
  reset_web_series 0 "$web"

  start_epoch="$(date +%s)"
  while :; do
    elapsed=$(( $(date +%s) - start_epoch ))
    app="$(resolve_app | head -1)"
    if [ -z "$app" ]; then
      note "the app is gone (was pid $app0): series closed at t=${elapsed}s, no verdict from beyond this point"
      flush_app_series
      flush_web_series
      emit "# incomplete: the app closed during the window; growth is never inferred from a closed app"
      INCOMPLETE=1
      break
    fi
    if [ "$app" != "$app0" ]; then
      note "the app was restarted (pid $app0 -> $app): series restarted, not summed"
      flush_app_series
      flush_web_series
      app0="$app"
      reset_app_series "$elapsed"
      reset_web_series "$elapsed" ""
    fi

    if [ ! -r "/proc/$app/fd" ]; then
      echo "leak-probe: cannot read /proc/$app/fd (wrong owner or a sandbox); nothing sampled" >&2
      return 2
    fi

    local afd arss wfd wrss wsync
    afd="$(fd_count "$app")"
    arss="$(rss_kb "$app")"

    web="$(web_pid_of "$app" || true)"
    if [ -z "$web" ]; then
      if [ -n "$W_PID" ]; then
        note "the web process (pid $W_PID) is gone: series closed at t=${elapsed}s, restarted when a new one paints"
        flush_web_series
        reset_web_series "$elapsed" ""
      fi
      mark="  [no web process]"
      wfd="-"; wrss="-"; wsync="-"
    else
      if [ -n "$W_PID" ] && [ "$web" != "$W_PID" ]; then
        note "the web process was replaced (pid $W_PID -> $web): series restarted, not treated as growth"
        flush_web_series
        reset_web_series "$elapsed" "$web"
        warned=1
      fi
      if [ -z "$W_PID" ]; then
        reset_web_series "$elapsed" "$web"
      fi
      wfd="$(fd_count "$web")"
      wrss="$(rss_kb "$web")"
      wsync="$(sync_count "$web")"
      mark=""
      W_FD+=("$wfd")
      W_RSS+=("$wrss")
      W_SYNC+=("$wsync")
      W_LAST="$elapsed"
    fi

    A_FD+=("$afd")
    A_RSS+=("$arss")
    A_LAST="$elapsed"

    table_row "$elapsed" "$afd" "$arss" "$wfd" "$wrss" "$wsync" "$mark"

    [ "$elapsed" -ge "$DURATION" ] && break
    sleep "$INTERVAL"
  done

  emit ""
  emit "# verdicts (GROWING = monotonic over the window, second half still rising)"
  flush_app_series
  flush_web_series
  [ "$warned" = 1 ] && emit "# a restart split a series; each segment was judged on its own samples only"
  emit "# log $LOG"

  if [ "$SEEN_GROWING" = 1 ]; then
    emit "# RESULT: GROWING — at least one series climbed monotonically."
    [ "$INCOMPLETE" = 1 ] && emit "#         (the window was cut short by the app closing; the growth above is measured, not extrapolated)"
    return 3
  fi
  if [ "$INCOMPLETE" = 1 ]; then
    emit "# RESULT: incomplete — the app closed during the window, so nothing is claimed about it."
    return 0
  fi
  emit "# RESULT: flat — no series grew monotonically over ${DURATION}s of this window."
  emit "#         flat covers the paths exercised during the window, nothing else."
  return 0
}

# ------------------------------------------------------------------ self-test

# Four synthetic scenarios, no app needed. Each one is the same shape the sampler
# resolves in real life: a parent whose comm is `g-music` and a child whose comm
# is `WebKitWebProcess` (the kernel truncates it to 15 chars, exactly like the
# real one). The child either opens two descriptors every 2 s — one of them a
# file named `anon_inode:sync_file`, which is the substring the sync counter
# matches — or only sleeps, or is replaced mid-window, or the parent exits
# mid-window.
#
#   grow     verdicts must come back GROWING, with the sync_file call-out
#   flat     every series must come back flat, and the exit code must say so
#   restart  a replaced web process must restart its series, never be summed
#   closed   an app that exits mid-window must be reported, never called growth
#
# Teardown is a stop file, so this script never kills anything it did not start;
# the pids it does signal are the exact ones it spawned.
self_test() {
  local work rc=0 saved_duration="$DURATION" saved_interval="$INTERVAL"
  work="$(mktemp -d "${TMPDIR:-/tmp}/g-music-leak-probe-selftest.XXXXXX")" || return 2
  echo "# self-test scratch: $work"
  echo "# (deleted at the end; nothing is written inside the repository)"

  cat >"$work/app.sh" <<'APP'
#!/usr/bin/env bash
# $1 = web script, $2 = stop file. Restarts the child if it dies, so a
# replacement is observable as a new pid.
printf 'g-music' >/proc/self/comm
while [ ! -f "$2" ]; do
  bash "$1" &
  wait $!
done
APP
  cat >"$work/web-grow.sh" <<'WEB'
#!/usr/bin/env bash
printf 'WebKitWebProcess' >/proc/self/comm
dir="$(dirname "$0")"
while [ ! -f "$dir/stop" ]; do
  exec {fda}<>"$dir/spool/anon_inode:sync_file"
  exec {fdb}<>"$dir/spool/plain"
  sleep 2
done
WEB
  cat >"$work/web-idle.sh" <<'WEB'
#!/usr/bin/env bash
printf 'WebKitWebProcess' >/proc/self/comm
dir="$(dirname "$0")"
while [ ! -f "$dir/stop" ]; do sleep 2; done
WEB

  fail() { echo "SELFTEST FAIL: $*" >&2; rc=1; }

  scenario() { # name kind crash expectation...
    local name="$1" kind="$2" crash="$3"
    shift 3
    local dir="$work/$name" pid web out got i
    mkdir -p "$dir/spool"
    cp "$work"/app.sh "$work"/web-*.sh "$dir/"

    bash "$dir/app.sh" "$dir/web-$kind.sh" "$dir/stop" &
    pid=$!
    sleep 1
    web="$(pgrep -P "$pid" 2>/dev/null | head -1)"
    case "$crash" in
      web) [ -n "$web" ] && (sleep 3; kill "$web" 2>/dev/null) & ;;
      app) (sleep 4; kill "$pid" 2>/dev/null) & ;;
    esac

    MODE="synthetic"
    FORCED_APP_PID="$pid"
    LOG="$dir/probe.log"
    LOG_READY=0
    out="$dir/out.txt"
    echo ""
    echo "=== scenario '$name' (synthetic g-music + WebKitWebProcess) ==="
    run_probe >"$out" 2>&1
    got=$?
    cat "$out"

    touch "$dir/stop"
    for ((i = 0; i < 25; i++)); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.2
    done
    [ -n "${web:-}" ] && kill -0 "$web" 2>/dev/null && kill "$web" 2>/dev/null
    kill -0 "$pid" 2>/dev/null && kill "$pid" 2>/dev/null
    MODE="app"
    FORCED_APP_PID=""
    LOG=""
    LOG_READY=0

    local ok=1 want
    [ "$got" -eq "${EXPECT_RC:-0}" ] || { fail "'$name' exited $got, expected ${EXPECT_RC:-0}"; ok=0; }
    for want in "$@"; do
      grep -qE -- "$want" "$out" || { fail "'$name' output has no match for: $want"; ok=0; }
    done
    [ "$ok" = 1 ] && echo "SELFTEST OK: '$name' — exit $got, all expected patterns present"
  }

  DURATION=12
  INTERVAL=2

  EXPECT_RC=3
  scenario grow grow "" \
    'verdict +web-sync +GROWING' \
    'ALERT +web-sync +.*anon_inode:sync_file' \
    'verdict +app-fds +flat' \
    'RESULT: GROWING'

  EXPECT_RC=0
  scenario flat idle "" \
    'verdict +app-fds +flat' \
    'verdict +web-fds +flat' \
    'verdict +web-sync +flat' \
    'RESULT: flat'

  EXPECT_RC=3
  scenario restart grow web \
    'web process .*(was replaced|is gone)' \
    'not treated as growth'

  EXPECT_RC=0
  scenario closed idle app \
    'the app is gone' \
    'incomplete: the app closed' \
    'RESULT: incomplete'
  unset EXPECT_RC

  DURATION="$saved_duration"
  INTERVAL="$saved_interval"

  echo ""
  if [ "$rc" -eq 0 ]; then echo "# self-test passed"; else echo "# self-test FAILED"; fi
  rm -rf "$work"
  return "$rc"
}

if [ "$SELFTEST" = 1 ]; then
  self_test
  exit $?
fi

run_probe
exit $?
