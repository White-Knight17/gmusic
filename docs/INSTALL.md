# Installing G-Music

G-Music ships in four formats, all attached to each
[GitHub release](https://github.com/White-Knight17/gmusic/releases): `.deb`,
`.rpm`, `.AppImage` and the single-file Flatpak `gmusic.flatpak`. Pick the one
your distribution prefers.

## Debian / Ubuntu / Mint (.deb)

```bash
sudo apt install ./G-Music_<version>_amd64.deb
```

The package installs the binary, the icon and a desktop entry, so the player
appears in the applications menu and can be picked from "Open with" for audio
files.

## Fedora / Nobara / openSUSE (.rpm)

```bash
sudo dnf install ./G-Music-<version>-1.x86_64.rpm
```

Same contents as the .deb: binary, icon and desktop entry.

## Any distribution (.AppImage)

```bash
chmod +x G-Music_<version>_amd64.AppImage
./G-Music_<version>_amd64.AppImage --install
```

The file carries the player and nothing else: **GTK 3, WebKitGTK 4.1 and ALSA
come from your distribution**, exactly as they already do for the .rpm. A
WebKitGTK compiled on the build machine cannot drive the GPU stack of yours —
the 3.2.0 AppImage shipped its own `libwebkit2gtk-4.1.so.0` next to your EGL
and aborted in `WebKitWebProcess` on start, so the AppImage now bundles no
libraries at all. Install them once:

| Distribution | Command |
| --- | --- |
| Fedora / Nobara | `sudo dnf install webkit2gtk4.1 gtk3 alsa-lib libayatana-appindicator-gtk3` |
| Debian / Ubuntu / Mint | `sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0 libasound2 libayatana-appindicator3-1` (the `t64` variants on Ubuntu 24.04+) |
| openSUSE | `sudo zypper install libwebkit2gtk-4_1-0 libgtk-3-0 libasound2 libayatana-appindicator3-1` |

Those are the same three libraries the .rpm declares: `libwebkit2gtk-4.1.so.0`,
`libgtk-3.so.0` and `libayatana-appindicator3.so.1` (the tray icon), plus ALSA
for the audio engine. With one of them missing the loader stops the app with
`error while loading shared libraries` naming the exact file. `ffmpeg` remains
optional, for the formats symphonia does not decode.

An AppImage is not installed, so the desktop entry and the icon that live inside
the file are invisible until something puts them in place. `--install` is that
something: the app does the integration itself, with no extra tool and nothing to
copy by hand. In this order it

1. copies the AppImage to `~/.local/bin/g-music`, mode `0755` (the menu launches
   that copy, so the file you downloaded can be moved or deleted);
2. writes `~/.local/share/applications/g-music.desktop` with
   `Exec="<installed path>" %U`, `Icon=g-music`, the audio MIME types and
   `StartupWMClass=g-music`;
3. writes the icons **from the PNGs embedded in the binary** into
   `~/.local/share/icons/hicolor/{32x32,64x64,128x128,256x256,512x512}/apps/g-music.png`;
4. refreshes `update-desktop-database` and `gtk-update-icon-cache` when those
   tools are installed (and still works when they are not).

It prints every path it writes and exits 0. Run it again after downloading a new
version: it overwrites the same locations instead of adding a second menu entry.
Launching the AppImage with no argument just starts the player.

`--install` takes the path from the `APPIMAGE` variable the AppImage runtime
exports, so run it from the AppImage itself. Outside one (rpm, deb) there is
nothing to integrate: the package manager already installed the binary, the icon
and the entry.

To undo it:

```bash
~/.local/bin/g-music --uninstall
```

That removes exactly the copy, the desktop entry and the five icons — nothing
else in those directories — and exits 0 even when nothing is installed.
`--help` lists both flags.

[AppImageLauncher](https://github.com/TheAssassin/AppImageLauncher) is still an
alternative if you prefer a third-party tool to move the file and write its own
entry the first time you open it; it is no longer required.

## Flatpak (single-file bundle)

G-Music is also published as a Flatpak. It is built by the project — no Flathub
account is involved and nothing is built from source inside the sandbox (the
release binary is staged into the sandbox image, with the Angular frontend
embedded in it by Tauri).

Download `gmusic.flatpak` from the release page and install it:

```bash
flatpak install --user ./gmusic.flatpak
flatpak run io.github.whiteknight17.gmusic
```

Updating is the same two commands with the bundle of the newer release
(`flatpak install --user ./gmusic.flatpak` overwrites the app); to remove it:
`flatpak uninstall --user io.github.whiteknight17.gmusic`.

The sandbox is deliberately narrow: display (Wayland or X11), audio, GPU, your
music folder, and the tray. Nothing else — server, radio and internet features
need one `flatpak override` each, listed in the
[user guide](USER-GUIDE.md#flatpak).

## First run

The first launch asks for nothing: the local library works offline. If you
come from G-Music 1.x / MusicBee-Beat, the old configuration, ratings and
playlists are migrated automatically — nothing to do.

## Where your data lives

| What | Path |
| --- | --- |
| Configuration (server, music folders) | `~/.config/io.github.whiteknight17.gmusic/config.json` |
| Ratings, stats, skips, bookmarks | same folder, one JSON file each |
| Cover and lyrics cache | `~/.cache/io.github.whiteknight17.gmusic/` |

With the Flatpak those paths live inside the sandbox:
`~/.var/app/io.github.whiteknight17.gmusic/config/io.github.whiteknight17.gmusic/` and
`~/.var/app/io.github.whiteknight17.gmusic/cache/io.github.whiteknight17.gmusic/`. Moving from
the rpm/deb to the Flatpak (or back) starts empty, so use the in-app
**Copia de seguridad** (Settings → General, *Guardar copia…* / *Restaurar desde
archivo…*) to carry playlists, ratings, stats and preferences across.

The configuration file is created with mode `0600`; the server password is
never sent to the interface or written anywhere else.
