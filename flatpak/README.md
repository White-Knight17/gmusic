# Flatpak for G-Music

No Flathub, no account: the manifest lives here and the public artifact is the
single-file bundle `gmusic.flatpak`, built by the `release` job of
`.github/workflows/release.yml` and attached to every GitHub release. Install
and update instructions for users: [../docs/INSTALL.md](../docs/INSTALL.md#flatpak-single-file-bundle);
the release contract: [../RELEASE_WORKFLOW.md](../RELEASE_WORKFLOW.md).

The OSTree repository that `flatpak/build.sh` exports under `flatpak/out/repo/`
is the internal store `flatpak build-bundle` reads from. It is **not** part of
the public flow: no `repo.flatpakrepo` is written and no repo tarball is
attached unless you explicitly pass `--repo-url` (see *Build on a host*).

App id `io.github.whiteknight17.gmusic`, runtime `org.gnome.Platform//51` — that
runtime already ships `libwebkit2gtk-4.1.so.0`, so the Tauri 2 app runs on it
without building WebKit.

## What lands in `/app`

Nothing is compiled inside the sandbox: Tauri embeds the Angular bundle into the
release binary, so the build only stages what a package would install.

| Path | Source |
|---|---|
| `bin/g-music` | `src-tauri/target/release/g-music` (or `$CARGO_TARGET_DIR/release/g-music`) |
| `share/applications/io.github.whiteknight17.gmusic.desktop` | `io.github.whiteknight17.gmusic.desktop` |
| `share/metainfo/io.github.whiteknight17.gmusic.metainfo.xml` | `io.github.whiteknight17.gmusic.metainfo.xml` |
| `share/icons/hicolor/{32,64,128,256,512}/apps/….png` | `src-tauri/icons/{32x32,64x64,128x128,128x128@2x,icon}.png` |

`flatpak-builder` copies the files listed under `sources` into
`flatpak/build-dir/`, and `build-commands` installs them with `install -Dm…`
(no network, no package manager).

## Permissions (accepted set)

```
--share=ipc --share=network --socket=wayland --socket=fallback-x11
--socket=pulseaudio --device=dri --filesystem=xdg-music:rw
--talk-name=org.kde.StatusNotifierWatcher
```

No `--filesystem=home`, no `--filesystem=host`: other destinations go through the
desktop portal. The list is pinned in `scripts/flatpak-version-check.sh`; granting
anything else fails that gate on purpose (a two-file change, reviewable).

Two consequences are documented for users instead of being granted:

- **Network** is part of the accepted set (`--share=network`): Navidrome, Radio
  Browser, Deezer/SoundCloud, online covers and lyrics work out of the box. A
  player that cannot reach your server is broken by default, so this is granted
  and pinned like the other flags, not left to a `flatpak override`.
- **Tray icon**: the `org.gnome.Platform` runtime does **not** ship
  `libayatana-appindicator3`, so the tray is not created inside the sandbox.
  The release profile is built with `panic = "abort"`, and `libappindicator-sys`
  *panics* (it does not return an error) when the library is absent — so a
  `catch_unwind` cannot save the process: the app **probes** the library with
  `dlopen` before touching the tray and, when it is missing, prints one line
  (`[tray] unavailable: the platform tray library is missing …`) and runs
  without a tray icon. Verified: the built bundle starts and stays up. Making the tray work here means
  building `libayatana-appindicator` in the manifest — a separate task, not
  bundled unverified.
- **ffmpeg** is not bundled: wma/ape/ofr/tta/spx/mpc keep showing the transport
  bar error they already show when ffmpeg is missing. Native formats are
  unaffected. Shipping it would mean the `ffmpeg-full` extension, a separate
  step.

## Build on a host (NOT verified in the dev environment)

> **Status:** `flatpak-builder` and `org.gnome.Sdk//51` are **not installed** on
> the development machine, so the Flatpak build below is **unverified**. What was
> validated offline: the manifest is valid JSON, the metainfo is well-formed XML
> and passes `appstreamcli validate`, the desktop entry passes
> `desktop-file-validate`, the scripts pass `bash -n`, the workflow parses, and
> the metadata gate has its own tests.

Requirements, once per machine (~1-2 GB):

```bash
flatpak remote-add --if-not-exists --user flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user -y flathub org.gnome.Sdk//51 org.gnome.Platform//51
sudo apt-get install -y flatpak-builder          # or: sudo dnf install flatpak-builder
```

The build needs the binary first (in CI the full tauri build already produced
it at this point):

```bash
bun install
bun run tauri build --no-bundle        # leaves target/release/g-music
```

Then the whole chain, one command:

```bash
bash flatpak/build.sh                  # gate + stage + flatpak-builder + bundle
```

`--dry-run` prints every command it would run (and the derived version) without
touching the filesystem. `--stage-only` fills `flatpak/stage/`, which is what the
raw `flatpak-builder` invocation expects:

```bash
bash flatpak/build.sh --stage-only
flatpak-builder --repo=flatpak/out/repo --force-clean --disable-rofiles-fuse \
  flatpak/build-dir flatpak/io.github.whiteknight17.gmusic.json
flatpak build-update-repo --prune flatpak/out/repo
flatpak build-bundle flatpak/out/repo flatpak/out/gmusic.flatpak \
  io.github.whiteknight17.gmusic stable
```

`--disable-rofiles-fuse` keeps `rofiles-fuse`/fuse2 out of the host
requirements. Add `--install-deps-from=flathub` (or `build.sh --install-deps`) to
let `flatpak-builder` install the SDK itself.

## Install and test locally

```bash
flatpak install --user flatpak/out/gmusic.flatpak
flatpak run io.github.whiteknight17.gmusic

# NVIDIA proprietary host (the renderer detection cannot read /proc/driver inside
# the sandbox): GM_RENDERER already exists, no code change needed.
flatpak override --user --env=GM_RENDERER=safe io.github.whiteknight17.gmusic

flatpak uninstall --user io.github.whiteknight17.gmusic
```

State lives in `~/.var/app/io.github.whiteknight17.gmusic/{config,cache}/io.github.whiteknight17.gmusic/`,
so migrating from the rpm/deb starts empty — use the in-app backup/restore.

## Serving your own OSTree repo (not part of the public release)

By default `build.sh` produces only `flatpak/out/gmusic.flatpak`. If you want a
`flatpak update` channel for yourself, pass the URL where you will serve the
repo (`--repo-url https://host/gmusic/` or `FLATPAK_REPO_URL`); `build.sh` then
also writes a ready-to-publish `flatpak/out/repo.flatpakrepo` with that `Url=`:

```bash
# once
tar -czf gmusic-repo.tar.gz -C flatpak/out repo
# unpack into your webroot, then refresh the summaries after each release
flatpak build-update-repo --prune /srv/flatpak/gmusic/repo
```

Serve that directory over HTTP(S) and point clients at `repo.flatpakrepo`
(`flatpak remote-add --if-not-exists --no-gpg-verify gmusic <url>/repo.flatpakrepo`).
The repository is unsigned, like the rpm/AppImage. To sign instead, use
`flatpak build-sign` + `flatpak build-update-repo --gpg-sign=KEYID` and put the
public key in `GPGKey=` of the `.flatpakrepo`. The public releases attach none
of this: the supported public route is the single-file bundle.

## Checks

```bash
bash scripts/flatpak-version-check.sh --check     # metainfo version + sandbox contract
bash flatpak/tests/version-check-test.sh          # tests for that gate
python3 -m json.tool flatpak/io.github.whiteknight17.gmusic.json >/dev/null
xmllint --noout flatpak/io.github.whiteknight17.gmusic.metainfo.xml
appstreamcli validate --no-net flatpak/io.github.whiteknight17.gmusic.metainfo.xml
desktop-file-validate flatpak/io.github.whiteknight17.gmusic.desktop
```

`--write` (used by the release job, in the bump commit) sets the newest
`<release>` to `version` from `src-tauri/tauri.conf.json` and today's date. The
metainfo intentionally carries **one** release entry for the current version
(release notes live in `CHANGELOG.md`), so `--write` rewrites that entry instead
of growing a history list; older entries, if you ever add one by hand, are left
untouched.
