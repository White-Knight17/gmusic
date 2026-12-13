#!/usr/bin/env bash
# Behaviour tests for scripts/flatpak-version-check.sh.
#
# Why a test and not a paragraph: the metainfo version is the only thing that
# ties the Flatpak metadata to the binary Tauri compiled, and the workflow
# patches that version automatically. If the patch silently stops matching, the
# bundle ships with a release entry for a version nobody installed. Every case
# below runs the real script against a synthetic repo in a temp dir (never this
# checkout), so the test cannot fight the release job.
#
# Usage: bash flatpak/tests/version-check-test.sh
# Exit code 0 = all cases passed.

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
SCRIPT="$ROOT/scripts/flatpak-version-check.sh"
APP_ID="io.github.whiteknight17.gmusic"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

REPO="$TMP/repo"
CONF="$REPO/src-tauri/tauri.conf.json"
METAINFO="$REPO/flatpak/$APP_ID.metainfo.xml"
MANIFEST="$REPO/flatpak/$APP_ID.json"

FAILS=0
CASES=0

fail() {
  FAILS=$((FAILS + 1))
  echo "not ok - $1"
  if [ -n "${2:-}" ]; then
    printf '%s\n' "$2" | sed 's/^/    /'
  fi
}

ok() { echo "ok - $1"; }

# Fresh synthetic repo for one case. Arguments keep the fixture boring: the
# point is the relationship between the two versions, not a rich file.
make_repo() {
  local app_version="${1:-1.2.3}"
  local meta_version="${2:-1.2.3}"
  local meta_date="${3:-2026-01-01}"
  local finish_args="${4:-}"
  if [ -z "$finish_args" ]; then
    finish_args='"--share=ipc", "--share=network", "--socket=wayland", "--socket=fallback-x11", "--socket=pulseaudio", "--device=dri", "--filesystem=xdg-music:rw", "--talk-name=org.kde.StatusNotifierWatcher"'
  fi
  rm -rf "$REPO"
  mkdir -p "$REPO/src-tauri" "$REPO/flatpak"
  cat > "$CONF" <<JSON
{
  "productName": "G-Music",
  "version": "$app_version",
  "identifier": "io.github.whiteknight17.gmusic"
}
JSON
  cat > "$MANIFEST" <<JSON
{
  "id": "$APP_ID",
  "branch": "stable",
  "runtime": "org.gnome.Platform",
  "runtime-version": "51",
  "sdk": "org.gnome.Sdk",
  "command": "g-music",
  "finish-args": [$finish_args],
  "modules": [{ "name": "g-music", "buildsystem": "simple", "build-commands": [] }]
}
JSON
  cat > "$METAINFO" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>$APP_ID</id>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>LicenseRef-proprietary</project_license>
  <name>G-Music</name>
  <summary>Native Linux music player</summary>
  <releases>
    <release version="$meta_version" date="$meta_date">
      <description><p>Current release.</p></description>
    </release>
    <release version="0.9.0" date="2025-01-01">
      <description><p>Previous release.</p></description>
    </release>
  </releases>
</component>
XML
}

run() { # run <args...>; leaves stdout+stderr in $OUT, exit code in $RC
  OUT="$(GM_FLATPAK_ROOT="$REPO" bash "$SCRIPT" "$@" 2>&1)"
  RC=$?
}

expect_rc() { # expect_rc <case> <expected> <actual>
  CASES=$((CASES + 1))
  if [ "$2" -eq "$3" ]; then ok "$1"; else fail "$1" "expected exit $2, got $3
$OUT"; fi
}

expect_output_has() { # expect_output_has <case> <needle>
  CASES=$((CASES + 1))
  case "$OUT" in
    *"$2"*) ok "$1" ;;
    *) fail "$1" "output does not mention '$2'
$OUT" ;;
  esac
}

expect_file_has() { # expect_file_has <case> <file> <needle>
  CASES=$((CASES + 1))
  if grep -qF -- "$3" "$2"; then ok "$1"; else fail "$1" "$(basename "$2") does not contain '$3'"; fi
}

expect_file_lacks() { # expect_file_lacks <case> <file> <needle>
  CASES=$((CASES + 1))
  if grep -qF -- "$3" "$2"; then fail "$1" "$(basename "$2") still contains '$3'"; else ok "$1"; fi
}

if [ ! -f "$SCRIPT" ]; then
  fail "script exists" "$SCRIPT is missing"
  echo "# $CASES cases, $FAILS failed"
  exit 1
fi

# --- derived version -------------------------------------------------------
make_repo 1.2.3 1.2.3
run --print-version
expect_rc "print-version exits 0" 0 "$RC"
CASES=$((CASES + 1))
if [ "$OUT" = "1.2.3" ]; then ok "print-version prints only the derived version"; else fail "print-version prints only the derived version" "$OUT"; fi

# --- in sync ---------------------------------------------------------------
make_repo 1.2.3 1.2.3
run --check
expect_rc "check passes when metainfo matches tauri.conf.json" 0 "$RC"
expect_output_has "check reports the version it compared" "1.2.3"

# --- mismatch --------------------------------------------------------------
make_repo 1.2.3 1.2.2
run --check
expect_rc "check fails when the metainfo is stale" 1 "$RC"
expect_output_has "mismatch names the app version" "1.2.3"
expect_output_has "mismatch names the metainfo version" "1.2.2"
CASES=$((CASES + 1))
if grep -qF 'version="1.2.2"' "$METAINFO"; then ok "check never rewrites the metainfo"; else fail "check never rewrites the metainfo"; fi

# --- missing files ---------------------------------------------------------
make_repo 1.2.3 1.2.3
rm -f "$METAINFO"
run --check
expect_rc "check fails when the metainfo is missing" 1 "$RC"

make_repo 1.2.3 1.2.3
rm -f "$CONF"
run --check
expect_rc "check fails when tauri.conf.json is missing" 1 "$RC"

# --- permission contract (S5) ---------------------------------------------
make_repo 1.2.3 1.2.3 2026-01-01 '"--share=ipc", "--socket=wayland", "--socket=fallback-x11", "--socket=pulseaudio", "--device=dri", "--filesystem=xdg-music:rw", "--talk-name=org.kde.StatusNotifierWatcher", "--filesystem=home"'
run --check
expect_rc "check fails on --filesystem=home" 1 "$RC"
expect_output_has "forbidden home access is named" "--filesystem=home"

make_repo 1.2.3 1.2.3 2026-01-01 '"--share=ipc", "--socket=wayland", "--socket=fallback-x11", "--socket=pulseaudio", "--device=dri", "--filesystem=xdg-music:rw", "--talk-name=org.kde.StatusNotifierWatcher", "--filesystem=host"'
run --check
expect_rc "check fails on --filesystem=host" 1 "$RC"
expect_output_has "forbidden host access is named" "--filesystem=host"

make_repo 1.2.3 1.2.3 2026-01-01 '"--socket=wayland", "--socket=fallback-x11", "--socket=pulseaudio", "--device=dri", "--filesystem=xdg-music:rw", "--talk-name=org.kde.StatusNotifierWatcher"'
run --check
expect_rc "check fails when a required permission is missing" 1 "$RC"
expect_output_has "missing permission is named" "--share=ipc"

make_repo 1.2.3 1.2.3 2026-01-01 '"--share=ipc", "--share=network", "--socket=wayland", "--socket=fallback-x11", "--socket=pulseaudio", "--device=dri", "--filesystem=xdg-music:rw", "--talk-name=org.kde.StatusNotifierWatcher", "--filesystem=xdg-download"'
run --check
expect_rc "check rejects a permission outside the accepted set" 1 "$RC"
expect_output_has "unexpected permission is named" "--filesystem=xdg-download"

# --- app identity ----------------------------------------------------------
make_repo 1.2.3 1.2.3
python3 - "$MANIFEST" <<'PY'
import json, sys
path = sys.argv[1]
manifest = json.load(open(path))
manifest["id"] = "org.example.Other"
json.dump(manifest, open(path, "w"), indent=2)
PY
run --check
expect_rc "check fails when the manifest id differs from the metainfo id" 1 "$RC"
expect_output_has "wrong manifest id is named" "org.example.Other"

make_repo 1.2.3 1.2.3
python3 - "$MANIFEST" <<'PY'
import json, sys
path = sys.argv[1]
manifest = json.load(open(path))
manifest["runtime-version"] = "50"
json.dump(manifest, open(path, "w"), indent=2)
PY
run --check
expect_rc "check fails when the runtime version is not 51" 1 "$RC"
expect_output_has "wrong runtime version is named" 'runtime-version "50"'

# --- bad dates -------------------------------------------------------------
make_repo 1.2.3 1.2.3 2026-13-40
run --check
expect_rc "check fails on an impossible date" 1 "$RC"

# --- write -----------------------------------------------------------------
make_repo 2.0.1 1.2.2
BEFORE="$(cat "$METAINFO")"
run --write --date 2031-02-03
expect_rc "write syncs the metainfo" 0 "$RC"
expect_file_has "write sets the derived version" "$METAINFO" 'version="2.0.1"'
expect_file_has "write sets the requested date" "$METAINFO" 'date="2031-02-03"'
expect_file_has "write keeps the release description" "$METAINFO" 'Current release.'
expect_file_has "write keeps older releases" "$METAINFO" 'version="0.9.0"'
expect_file_lacks "write replaces the stale version" "$METAINFO" 'version="1.2.2"'
CASES=$((CASES + 1))
if [ "$(cat "$METAINFO")" != "$BEFORE" ]; then ok "write only edits the attributes it owns"; else fail "write only edits the attributes it owns" "file unchanged"; fi

run --check
expect_rc "check passes right after write" 0 "$RC"

# --- write refuses invalid input and leaves the file intact ---------------
make_repo 2.0.1 1.2.2
BEFORE="$(cat "$METAINFO")"
run --write --date 03-02-2031
expect_rc "write rejects a non ISO date" 1 "$RC"
CASES=$((CASES + 1))
if [ "$(cat "$METAINFO")" = "$BEFORE" ]; then ok "rejected write leaves the metainfo untouched"; else fail "rejected write leaves the metainfo untouched"; fi

make_repo not-a-version 1.2.3
run --write --date 2031-02-03
expect_rc "write rejects a non semver app version" 1 "$RC"

echo "# $CASES cases, $FAILS failed"
[ "$FAILS" -eq 0 ]
