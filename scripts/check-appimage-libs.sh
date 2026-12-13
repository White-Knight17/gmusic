#!/usr/bin/env bash
# check-appimage-libs.sh — enforce the AppImage bundle contract.
#
# An AppImage must NOT carry its own GTK/GLib/WebKitGTK stack. The 3.2.0
# AppImage shipped libwebkit2gtk-4.1.so.0 (94.8 MB, compiled on the CI runner)
# and no GL/EGL libraries at all, so `WebKitWebProcess` met the host's NVIDIA
# EGL/DMABUF stack from a foreign WebKit build and aborted in glib. The rpm uses
# the host WebKit and is stable; this gate keeps the AppImage on the same
# conditions (docs/BUILD.md "AppImage", RELEASE_WORKFLOW.md §2).
#
# Usage:
#   scripts/check-appimage-libs.sh <extracted squashfs-root | .AppImage file>
#   scripts/check-appimage-libs.sh --self-test
#
# Exit codes: 0 = clean, 1 = bundled host libraries found, 2 = usage error.

set -euo pipefail

# The stack that must come from the host. The first four are the ones the crash
# evidence names; the rest travel with the same ABI and would be resolved from
# the AppImage's usr/lib (it goes first on LD_LIBRARY_PATH, see AppRun) ahead of
# the copies the host WebKit itself links against.
HOST_STACK='^(libwebkit2gtk-4\.1\.so|libjavascriptcoregtk-4\.1\.so|libgtk-3\.so|libgdk-3\.so|libglib-2\.0\.so|libgio-2\.0\.so|libgobject-2\.0\.so|libgdk_pixbuf-2\.0\.so|libsoup-3\.0\.so)'

# The WebKit helper processes live next to the library and are version-locked to
# it: a WebKitWebProcess from the build host cannot drive the host's WebKit.
WEBKIT_HELPERS='^(WebKitWebProcess|WebKitNetworkProcess|libwebkit2gtkinjectedbundle\.so)$'

TMP_DIRS=()
cleanup() {
  local dir
  for dir in "${TMP_DIRS[@]:-}"; do
    [ -n "$dir" ] && [ -d "$dir" ] && rm -rf "$dir"
  done
  return 0
}
trap cleanup EXIT

usage() {
  sed -n '2,15p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
  exit "${1:-2}"
}

# Prints the tree holding ./usr/bin/g-music for an AppImage file, extracting it
# under a temp dir that the trap removes. --appimage-extract needs no FUSE.
resolve_tree() {
  local arg=$1 tmp
  if [ -d "$arg" ]; then
    printf '%s\n' "${arg%/}"
    return 0
  fi
  if [ ! -f "$arg" ]; then
    echo "FAIL: $arg is neither a directory nor a file" >&2
    return 2
  fi
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/gm-appimage-libs.XXXXXX")
  TMP_DIRS+=("$tmp")
  cp "$arg" "$tmp/app.AppImage"
  chmod +x "$tmp/app.AppImage"
  if ! ( cd "$tmp" && ./app.AppImage --appimage-extract >/dev/null 2>&1 ); then
    echo "FAIL: could not extract $arg (is it a valid AppImage?)" >&2
    return 2
  fi
  printf '%s\n' "$tmp/squashfs-root"
}

# check_tree <dir> — 0 when the tree carries no host-owned libraries.
check_tree() {
  local root=${1%/} offenders=() path base
  # Anything under usr/lib is deployed from the build host and goes first on
  # LD_LIBRARY_PATH; the bundle contract is that the AppImage ships none of it.
  while IFS= read -r path; do
    [ -n "$path" ] && offenders+=("$path")
  done < <(find "$root/usr/lib" -type f 2>/dev/null | sort)
  # Name the crash-critical ones explicitly, wherever they sit in the tree.
  while IFS= read -r path; do
    [ -n "$path" ] && offenders+=("$path")
  done < <(find "$root" -type f \
             \( -name 'libwebkit2gtk-4.1.so*' -o -name 'libjavascriptcoregtk-4.1.so*' \
                -o -name 'libgtk-3.so*' -o -name 'libgdk-3.so*' \
                -o -name 'libglib-2.0.so*' -o -name 'libgio-2.0.so*' \
                -o -name 'libgobject-2.0.so*' -o -name 'libgdk_pixbuf-2.0.so*' \
                -o -name 'libsoup-3.0.so*' \
                -o -name 'WebKitWebProcess' -o -name 'WebKitNetworkProcess' \
                -o -name 'libwebkit2gtkinjectedbundle.so' \) \
             2>/dev/null | sort)

  if [ ${#offenders[@]} -eq 0 ]; then
    echo "OK: $root bundles no host-owned libraries (GTK/GLib/WebKit come from the host)"
    return 0
  fi

  # De-duplicate while keeping order (a usr/lib file matches both scans).
  local -A seen=()
  local unique=0
  for path in "${offenders[@]}"; do
    [ -n "${seen[$path]:-}" ] && continue
    seen[$path]=1
    unique=$((unique + 1))
  done
  echo "::error::the AppImage ships its own GTK/GLib/WebKit stack: $root"
  echo "FAIL: $unique bundled entries; this AppImage has to use the host's webkit2gtk4.1/gtk3,"
  echo "      like the rpm does (WebKitWebProcess aborts on a mixed GTK/GLib/WebKit build)."
  seen=()
  for path in "${offenders[@]}"; do
    [ -n "${seen[$path]:-}" ] && continue
    seen[$path]=1
    base=${path#"$root"/}
    if [[ $(basename "$base") =~ $WEBKIT_HELPERS ]]; then
      echo "  - $base [WebKit helper, version-locked to the bundled library]"
    elif [[ $(basename "$base") =~ $HOST_STACK ]]; then
      echo "  - $base [host-owned library]"
    else
      echo "  - $base [bundled from the build host]"
    fi
  done
  echo "See docs/BUILD.md (AppImage bundle contract) and RELEASE_WORKFLOW.md §2."
  return 1
}

self_test() {
  local base dirty clean rc fail=0
  base=$(mktemp -d "${TMPDIR:-/tmp}/gm-appimage-libs-selftest.XXXXXX")
  TMP_DIRS+=("$base")
  dirty="$base/dirty"
  clean="$base/clean"

  # A tree shaped like the 3.2.0 AppImage: bundled WebKit + GTK + glib and the
  # WebKit helper processes next to them.
  mkdir -p "$dirty/usr/bin" "$dirty/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1" \
           "$dirty/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders"
  : > "$dirty/usr/bin/g-music"
  : > "$dirty/usr/lib/libwebkit2gtk-4.1.so.0"
  : > "$dirty/usr/lib/libjavascriptcoregtk-4.1.so.0"
  : > "$dirty/usr/lib/libgtk-3.so.0"
  : > "$dirty/usr/lib/libglib-2.0.so.0"
  : > "$dirty/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess"

  # The tree the release step must produce: the app, its icons and the desktop
  # entry, and no libraries at all.
  mkdir -p "$clean/usr/bin" "$clean/usr/share/applications" \
           "$clean/apprun-hooks"
  : > "$clean/usr/bin/g-music"
  : > "$clean/usr/share/applications/G-Music.desktop"
  printf '#!/usr/bin/env bash\n' > "$clean/apprun-hooks/linuxdeploy-plugin-gtk.sh"

  set +e
  check_tree "$dirty" >/dev/null 2>&1
  rc=$?
  set -e
  if [ "$rc" -eq 0 ]; then
    echo "SELF-TEST FAILED: the bundled-library tree was accepted" >&2
    fail=1
  fi

  set +e
  check_tree "$clean" >/dev/null 2>&1
  rc=$?
  set -e
  if [ "$rc" -ne 0 ]; then
    echo "SELF-TEST FAILED: a clean tree was rejected (exit $rc)" >&2
    fail=1
  fi

  [ "$fail" -eq 0 ] || return 1
  echo "SELF-TEST OK: bundled WebKit/GTK/glib rejected, library-free tree accepted"
  return 0
}

if [ $# -ne 1 ]; then
  usage
fi

case "$1" in
  --self-test) self_test ;;
  -h|--help) usage 0 ;;
  *) tree=$(resolve_tree "$1") || exit $?; check_tree "$tree" ;;
esac
