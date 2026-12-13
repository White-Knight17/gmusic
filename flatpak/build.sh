#!/usr/bin/env bash
# Build the G-Music Flatpak from the already-compiled binary.
#
# Why staging instead of building inside the sandbox: the Flatpak is our own
# distribution channel, not a Flathub submission, so it does not have to compile
# from source. Tauri embeds the Angular bundle into the Rust binary, so the only
# inputs are that binary plus the desktop entry, the AppStream metainfo and the
# icons. Building npm/cargo inside the sandbox would mean vendoring the whole
# JS/Rust dependency tree offline for no benefit.
#
# The whole chain: stage -> `flatpak-builder` (export the OSTree repo with
# --repo; it is the internal store `build-bundle` reads from) -> `flatpak
# build-update-repo` -> `flatpak build-bundle` (single file). The public
# artifact is the single-file bundle: `repo.flatpakrepo` (a remote descriptor)
# is only written when `--repo-url`/`FLATPAK_REPO_URL` names where the OSTree
# repo is served — the public release flow ships no OSTree remote.
#
# Usage:
#   bash flatpak/build.sh                    # stage + build + single-file bundle
#   bash flatpak/build.sh --dry-run          # print the commands, touch nothing
#   bash flatpak/build.sh --stage-only       # only fill flatpak/stage/
#   bash flatpak/build.sh --install-deps     # let flatpak-builder install the SDK
#   bash flatpak/build.sh --repo-url https://host/gmusic/
#                                            # also write flatpak/out/repo.flatpakrepo
#   bash flatpak/build.sh --binary /path/to/g-music --out /tmp/out
#
# Environment:
#   CARGO_TARGET_DIR   where `tauri build` left release/g-music
#                      (default fallback: src-tauri/target/release/g-music)
#   FLATPAK_REPO_URL   same as --repo-url
#
# Requirements on the host: flatpak + flatpak-builder, and the GNOME 51 SDK
# (org.gnome.Sdk//51) plus its platform. `--install-deps` asks flatpak-builder to
# install them from Flathub; without it they must already be installed.
#
# Exit codes: 0 = built (or dry run printed), 1 = missing input/tool.

set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
APP_ID="io.github.whiteknight17.gmusic"
MANIFEST="$HERE/$APP_ID.json"
METAINFO="$HERE/$APP_ID.metainfo.xml"
DESKTOP="$HERE/$APP_ID.desktop"
TEMPLATE="$HERE/repo.flatpakrepo"
ICONS="$ROOT/src-tauri/icons"
VERSION_CHECK="$ROOT/scripts/flatpak-version-check.sh"

STAGE="$HERE/stage"
BUILD_DIR="$HERE/build-dir"
OUT="$HERE/out"
BINARY=""
REPO_URL="${FLATPAK_REPO_URL:-}"
DRY_RUN=0
STAGE_ONLY=0
INSTALL_DEPS=0
MAKE_BUNDLE=1

usage() {
  sed -n '/^# Usage:/,/^# Exit codes:/p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
  exit "${1:-0}"
}

die() {
  echo "error: $*" >&2
  exit 1
}

run() {
  if [ "$DRY_RUN" -eq 1 ]; then
    printf '  %s\n' "$*"
    return 0
  fi
  "$@"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --dry-run) DRY_RUN=1 ;;
    --stage-only) STAGE_ONLY=1 ;;
    --install-deps) INSTALL_DEPS=1 ;;
    --no-bundle) MAKE_BUNDLE=0 ;;
    --binary)
      shift
      [ "$#" -gt 0 ] || die "--binary needs a path"
      BINARY="$1"
      ;;
    --binary=*) BINARY="${1#--binary=}" ;;
    --out)
      shift
      [ "$#" -gt 0 ] || die "--out needs a directory"
      OUT="$1"
      ;;
    --out=*) OUT="${1#--out=}" ;;
    --build-dir)
      shift
      [ "$#" -gt 0 ] || die "--build-dir needs a directory"
      BUILD_DIR="$1"
      ;;
    --build-dir=*) BUILD_DIR="${1#--build-dir=}" ;;
    --repo-url)
      shift
      [ "$#" -gt 0 ] || die "--repo-url needs a URL"
      REPO_URL="$1"
      ;;
    --repo-url=*) REPO_URL="${1#--repo-url=}" ;;
    -h|--help) usage 0 ;;
    *) die "unknown argument: $1 (try --help)" ;;
  esac
  shift
done

# 1. The metadata must describe the same version the binary carries, and the
#    sandbox contract must still hold. This is the gate the release job relies
#    on; it reads only.
bash "$VERSION_CHECK" --check
VERSION="$(bash "$VERSION_CHECK" --print-version)"

# 2. Which binary? `tauri build` leaves it next to the crate's target dir; the
#    CI job exports CARGO_TARGET_DIR so the cache is shared with the other jobs.
if [ -n "$BINARY" ]; then
  BIN="$BINARY"
elif [ -n "${CARGO_TARGET_DIR:-}" ] && [ -f "$CARGO_TARGET_DIR/release/g-music" ]; then
  BIN="$CARGO_TARGET_DIR/release/g-music"
else
  BIN="$ROOT/src-tauri/target/release/g-music"
fi
if [ "$DRY_RUN" -eq 0 ]; then
  [ -f "$BIN" ] || die "no binary at $BIN — build it first: npm ci && npm run tauri build -- --no-bundle"
fi

for required in "$MANIFEST" "$METAINFO" "$DESKTOP" "$TEMPLATE" \
  "$ICONS/32x32.png" "$ICONS/64x64.png" "$ICONS/128x128.png" \
  "$ICONS/128x128@2x.png" "$ICONS/icon.png"; do
  [ -f "$required" ] || die "missing $required"
done

BRANCH="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("branch") or "stable")' "$MANIFEST")"

echo "flatpak $APP_ID $VERSION (runtime $(python3 -c 'import json,sys; m=json.load(open(sys.argv[1])); print(m["runtime"] + "//" + str(m["runtime-version"]))' "$MANIFEST"))"
echo "binary: $BIN"

# 3. Stage exactly what goes into /app. The icon sizes are the ones the Tauri
#    icon set already ships; 128x128@2x is a 256px PNG, icon.png is 512px.
echo "staging into $STAGE"
run mkdir -p "$STAGE/icons"
run rm -f "$STAGE/g-music" "$STAGE/icons/32x32.png" "$STAGE/icons/64x64.png" \
  "$STAGE/icons/128x128.png" "$STAGE/icons/256x256.png" "$STAGE/icons/512x512.png"
run install -m755 "$BIN" "$STAGE/g-music"
run install -m644 "$ICONS/32x32.png" "$STAGE/icons/32x32.png"
run install -m644 "$ICONS/64x64.png" "$STAGE/icons/64x64.png"
run install -m644 "$ICONS/128x128.png" "$STAGE/icons/128x128.png"
run install -m644 "$ICONS/128x128@2x.png" "$STAGE/icons/256x256.png"
run install -m644 "$ICONS/icon.png" "$STAGE/icons/512x512.png"

if [ "$STAGE_ONLY" -eq 1 ]; then
  echo "staged only; now run: flatpak-builder --repo=$OUT/repo --force-clean --disable-rofiles-fuse $BUILD_DIR $MANIFEST"
  exit 0
fi

# 4. Build in the sandbox (install only, no compilation) and export the OSTree
#    repo. --disable-rofiles-fuse keeps rofiles-fuse/fuse2 out of the host
#    requirements: slower, same result.
BUILDER_ARGS=("--repo=$OUT/repo" "--force-clean" "--disable-rofiles-fuse")
if [ "$INSTALL_DEPS" -eq 1 ]; then
  BUILDER_ARGS+=("--install-deps-from=flathub")
fi
echo "building the OSTree repo in $OUT/repo"
run mkdir -p "$OUT"
run flatpak-builder "${BUILDER_ARGS[@]}" "$BUILD_DIR" "$MANIFEST"
run flatpak build-update-repo --prune "$OUT/repo"

# 5. Single-file bundle: what a user installs without adding any remote.
if [ "$MAKE_BUNDLE" -eq 1 ]; then
  echo "bundling $OUT/gmusic.flatpak"
  run flatpak build-bundle "$OUT/repo" "$OUT/gmusic.flatpak" "$APP_ID" "$BRANCH"
fi

# 6. The remote descriptor, only for whoever serves the repo themselves: it
#    needs a URL, so it is opt-in (`--repo-url` / FLATPAK_REPO_URL). Without it
#    the output is bundle-only, which is what the public release attaches.
if [ -n "$REPO_URL" ]; then
  echo "writing $OUT/repo.flatpakrepo with Url=$REPO_URL"
  run python3 - "$TEMPLATE" "$OUT/repo.flatpakrepo" "$REPO_URL" <<'PY'
import re
import sys

src, dst, url = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(src, encoding="utf-8").read()
text = re.sub(r"(?m)^Url=.*$", "Url=" + url.rstrip("/") + "/", text, count=1)
with open(dst, "w", encoding="utf-8") as fh:
    fh.write(text)
PY
fi

cat <<EOF

artefactos en $OUT:
  gmusic.flatpak          flatpak install --user $OUT/gmusic.flatpak
EOF
if [ -n "$REPO_URL" ]; then
  cat <<EOF
  repo/                   servir por HTTP en $REPO_URL
  repo.flatpakrepo        flatpak remote-add --if-not-exists --no-gpg-verify gmusic <url>/repo.flatpakrepo
EOF
fi
