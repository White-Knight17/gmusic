#!/usr/bin/env bash
# Flatpak metadata gate: the version the workflow patches, and the sandbox
# contract the user accepted.
#
# Why this exists: `flatpak build-export` publishes whatever AppStream release
# entry the metainfo carries, while the binary comes from
# `src-tauri/tauri.conf.json`. The release job bumps both, so a silent drift
# would ship a Flatpak claiming a version nobody installed. This script is the
# one place that compares them, writes the entry (`--write`, used by the
# release job) and refuses to do so when the file is not what we expect.
#
# It also pins the sandbox permissions: the finish-args below are the accepted
# set (S5 of odd/tasks/g-music-flatpak.md). Adding a permission is deliberately
# a two-file change — the manifest and this list — and that is the only thing
# keeping a "just add --filesystem=home" shortcut from reaching a release.
#
# The shipped metainfo carries a single <release> for the current version: real
# release notes live in CHANGELOG.md, so --write rewrites that entry instead of
# accumulating history nobody reads.
#
# Usage:
#   scripts/flatpak-version-check.sh                 # same as --check
#   scripts/flatpak-version-check.sh --check         # fail when versions/lists disagree
#   scripts/flatpak-version-check.sh --write [--date YYYY-MM-DD]
#                                                    # set the newest <release> to tauri.conf.json
#   scripts/flatpak-version-check.sh --print-version # the derived version, nothing else
#   scripts/flatpak-version-check.sh --help
#
# Environment:
#   GM_FLATPAK_ROOT   repo root to inspect (default: this script's parent dir).
#                     The tests point it at a synthetic checkout.
#
# Exit codes: 0 = consistent, 1 = inconsistent or unusable input.

set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="${GM_FLATPAK_ROOT:-$(cd "$HERE/.." && pwd)}"
MODE="check"
WRITE_DATE=""

usage() {
  sed -n '/^# Usage:/,/^# Exit codes:/p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
  exit "${1:-0}"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --check) MODE="check" ;;
    --write) MODE="write" ;;
    --print-version) MODE="print-version" ;;
    --date)
      shift
      [ "$#" -gt 0 ] || { echo "error: --date needs a YYYY-MM-DD value" >&2; exit 1; }
      WRITE_DATE="$1"
      ;;
    --date=*) WRITE_DATE="${1#--date=}" ;;
    -h|--help) usage 0 ;;
    *) echo "error: unknown argument: $1 (try --help)" >&2; exit 1 ;;
  esac
  shift
done

if [ "$MODE" != "write" ] && [ -n "$WRITE_DATE" ]; then
  echo "error: --date only applies to --write" >&2
  exit 1
fi

export GM_FLATPAK_ROOT="$ROOT"
export GM_FLATPAK_MODE="$MODE"
export GM_FLATPAK_DATE="$WRITE_DATE"

python3 <<'PYEOF'
import datetime
import json
import os
import re
import sys
import xml.etree.ElementTree as ET

APP_ID = "io.github.whiteknight17.gmusic"
# Accepted sandbox (S5). Order-insensitive; anything outside this list fails.
REQUIRED_FINISH_ARGS = [
    "--share=ipc",
    "--share=network",
    "--socket=wayland",
    "--socket=fallback-x11",
    "--socket=pulseaudio",
    "--device=dri",
    "--filesystem=xdg-music:rw",
    "--talk-name=org.kde.StatusNotifierWatcher",
]
FORBIDDEN_FINISH_ARGS = ["--filesystem=home", "--filesystem=host"]
RUNTIME = "org.gnome.Platform"
RUNTIME_VERSION = "51"
COMMAND = "g-music"
SEMVER = re.compile(r"^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?$")
ISO_DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

root = os.environ["GM_FLATPAK_ROOT"]
mode = os.environ["GM_FLATPAK_MODE"]
write_date = os.environ.get("GM_FLATPAK_DATE", "")

conf_path = os.path.join(root, "src-tauri", "tauri.conf.json")
manifest_path = os.path.join(root, "flatpak", APP_ID + ".json")
metainfo_path = os.path.join(root, "flatpak", APP_ID + ".metainfo.xml")

errors = []


def error(msg):
    errors.append(msg)


def fail_if_errors():
    if errors:
        for msg in errors:
            print("error: " + msg, file=sys.stderr)
        sys.exit(1)


def read_json(path, label):
    if not os.path.isfile(path):
        error("%s is missing (%s)" % (label, path))
        return None
    try:
        with open(path, encoding="utf-8") as fh:
            return json.load(fh)
    except (OSError, ValueError) as exc:
        error("%s is not valid JSON: %s" % (label, exc))
        return None


def check_date(value, label):
    if not ISO_DATE.match(value or ""):
        error('%s: "%s" is not a YYYY-MM-DD date' % (label, value))
        return False
    try:
        datetime.date.fromisoformat(value)
    except ValueError:
        error('%s: "%s" is not a real calendar date' % (label, value))
        return False
    return True


def app_version():
    conf = read_json(conf_path, "src-tauri/tauri.conf.json")
    if conf is None:
        fail_if_errors()
    version = str(conf.get("version") or "")
    if not SEMVER.match(version):
        error('src-tauri/tauri.conf.json: version "%s" is not semver' % version)
        fail_if_errors()
    return version


def local(tag):
    return tag.rsplit("}", 1)[-1]


def parse_metainfo():
    if not os.path.isfile(metainfo_path):
        error("flatpak/%s.metainfo.xml is missing" % APP_ID)
        fail_if_errors()
    try:
        tree = ET.parse(metainfo_path)
    except ET.ParseError as exc:
        error("flatpak/%s.metainfo.xml is not well-formed XML: %s" % (APP_ID, exc))
        fail_if_errors()
    releases = []
    for node in tree.getroot().iter():
        if local(node.tag) == "release":
            releases.append(node)
    if not releases:
        error("flatpak/%s.metainfo.xml has no <release> entry" % APP_ID)
        fail_if_errors()
    return releases


def first_release():
    node = parse_metainfo()[0]
    version = node.get("version") or ""
    date = node.get("date") or ""
    if not check_date(date, 'metainfo <release version="%s">' % version):
        fail_if_errors()
    return version, date


def write_release(new_version, new_date):
    with open(metainfo_path, encoding="utf-8") as fh:
        text = fh.read()
    match = re.search(r"<release\b([^>]*?)(/?)>", text)
    if match is None:
        error("metainfo has no <release ...> element to update")
        fail_if_errors()
    attrs = match.group(1)
    if 'version="' in attrs:
        new_attrs = re.sub(r'\bversion="[^"]*"', 'version="%s"' % new_version, attrs, count=1)
    else:
        new_attrs = ' version="%s"' % new_version + attrs
    if 'date="' in new_attrs:
        new_attrs = re.sub(r'\bdate="[^"]*"', 'date="%s"' % new_date, new_attrs, count=1)
    else:
        new_attrs = new_attrs + ' date="%s"' % new_date
    updated = text[: match.start(1)] + new_attrs + match.group(2) + ">" + text[match.end() :]
    if updated == text:
        print("flatpak metadata unchanged: %s %s (%s)" % (APP_ID, new_version, new_date))
        return
    with open(metainfo_path, "w", encoding="utf-8") as fh:
        fh.write(updated)
    print("flatpak metadata updated: %s %s (%s)" % (APP_ID, new_version, new_date))


def check_manifest():
    manifest = read_json(manifest_path, "flatpak/%s.json" % APP_ID)
    if manifest is None:
        fail_if_errors()
    if manifest.get("id") != APP_ID:
        error('manifest id "%s" != "%s"' % (manifest.get("id"), APP_ID))
    if manifest.get("runtime") != RUNTIME:
        error('manifest runtime "%s" != "%s"' % (manifest.get("runtime"), RUNTIME))
    if str(manifest.get("runtime-version")) != RUNTIME_VERSION:
        error('manifest runtime-version "%s" != "%s"' % (manifest.get("runtime-version"), RUNTIME_VERSION))
    if manifest.get("command") != COMMAND:
        error('manifest command "%s" != "%s"' % (manifest.get("command"), COMMAND))
    finish_args = manifest.get("finish-args")
    if not isinstance(finish_args, list):
        error("manifest has no finish-args list")
        return
    listed = set(finish_args)
    for flag in FORBIDDEN_FINISH_ARGS:
        if flag in listed:
            error("manifest grants %s, which the sandbox contract forbids" % flag)
    for flag in REQUIRED_FINISH_ARGS:
        if flag not in listed:
            error("manifest is missing required finish-arg %s" % flag)
    for flag in sorted(listed - set(REQUIRED_FINISH_ARGS)):
        error("manifest grants %s, which is not in the accepted sandbox set" % flag)


version = app_version()

if mode == "print-version":
    print(version)
    sys.exit(0)

if mode == "write":
    if not write_date:
        epoch = os.environ.get("SOURCE_DATE_EPOCH")
        if epoch:
            try:
                write_date = datetime.datetime.fromtimestamp(
                    int(epoch), datetime.timezone.utc
                ).date().isoformat()
            except (ValueError, OSError):
                error("SOURCE_DATE_EPOCH=%r is not a unix timestamp" % epoch)
                fail_if_errors()
        else:
            write_date = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
    if not check_date(write_date, "--date"):
        fail_if_errors()
    # Refuse to write over a metainfo we cannot parse or a manifest we cannot
    # satisfy: a half-updated release entry is worse than a failed job.
    check_manifest()
    parse_metainfo()
    fail_if_errors()
    write_release(version, write_date)

meta_version, meta_date = first_release()
if meta_version != version:
    error(
        'metainfo release version "%s" != tauri.conf.json version "%s" '
        "(run scripts/flatpak-version-check.sh --write)" % (meta_version, version)
    )
check_manifest()
fail_if_errors()
print("flatpak metadata OK: %s %s (%s)" % (APP_ID, version, meta_date))
PYEOF
