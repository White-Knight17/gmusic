# Empaquetado y release — G Music

> Cómo producir artefactos instalables. El bundler de Tauri genera el `.desktop`,
> los iconos y las dependencias compartidas automáticamente; lo que cambia por
> máquina es la herramienta de empaquetado disponible.

## Versión

La versión vive en tres lugares y debe quedar sincronizada:

| Archivo | Campo |
|---|---|
| `package.json` | `version` |
| `src-tauri/tauri.conf.json` | `version` |
| `src-tauri/Cargo.toml` | `[package] version` |

`system_status` (About) lee `CARGO_PKG_VERSION`, así que es la fuente visible en la UI.
El workflow de release (`.github/workflows/release.yml`) se dispara con el **tag**
`vX.Y.Z` que se crea localmente (junto con el CHANGELOG y la versión sincronizada
en los cuatro archivos, más `Cargo.lock`); el workflow **no reescribe ninguno**:
verifica la coincidencia en el step *Version gate* y falla antes de compilar si no
coinciden ([RELEASE_WORKFLOW.md](../RELEASE_WORKFLOW.md) §1).

## Construir

```bash
bun install
bun run dist                             # rpm + AppImage (lo que usamos en este equipo)
bun run tauri build --bundles rpm        # Fedora/Nobara (necesita rpmbuild)
bun run tauri build --bundles deb        # Debian/Ubuntu (necesita dpkg-deb)
bun run tauri build --bundles appimage
bun run tauri build                      # "all": requiere todas las herramientas
```

**Paquete y script runner: bun** (`bun.lock` es el único lockfile; no hay
`package-lock.json`). Node ≥ 22.22.3 sigue siendo el runtime de las CLIs de Node
(`ng`, vitest, Playwright) y del `beforeBuildCommand`/`beforeDevCommand` de
`src-tauri/tauri.conf.json`, que todavía invoca `npm run build` / `npm run start`:
bun corre el script, Node ejecuta la herramienta.

**Sin `--` de passthrough.** `bun run` ya reenvía todo lo que sigue al nombre del
script, así que `bun run tauri build --bundles rpm` es la forma correcta; con
`-- --bundles` el CLI de tauri recibe un `--` literal y manda sus flags a cargo
(la única excepción es un flag pegado al nombre del script: `bun run tauri --
--version`, que bun sí descarta).

Salida: `src-tauri/target/release/bundle/<formato>/`.

La primera compilación release compila todas las dependencias (10–20 min en este
equipo); las siguientes reutilizan `target/`.

### Requisitos por formato

| Formato | Herramientas | Notas |
|---|---|---|
| `rpm` | `rpmbuild` (`sudo dnf install rpm-build`) + `libappindicator-gtk3-devel` | el bundler detecta appindicator por **pkg-config**: sin el `-devel` falla con "Can't detect any appindicator library" aunque la librería de runtime esté instalada |
| `deb` | `dpkg-deb` (`dpkg` en Debian/Ubuntu) | |
| `appimage` | `patchelf` + `linuxdeploy` | el bundler descarga linuxdeploy la primera vez (necesita red); `tar` y el `linuxdeploy-plugin-appimage` que el propio bundler deja en `~/.cache/tauri/` para el reempaquetado (abajo) |

`bundle.targets` en `tauri.conf.json` está en `"all"`: en una máquina que no tenga
las herramientas, pasá `--bundles` explícito.

### AppImage: el bundle NO lleva librerías (contrato)

El AppImage **no bundlea GTK, GLib ni WebKitGTK**: usa los del host, igual que el
rpm. Es lo que lo mantiene arrancando en cualquier driver.

**Qué pasó (medido en el AppImage 3.2.0).** El bundler de Tauri corre
`linuxdeploy`, que copia todo el stack GTK/GLib/WebKit **de la máquina que
compila**: `usr/lib` quedó con 209 archivos (248 MB) — `libwebkit2gtk-4.1.so.0`
94,8 MB, `libjavascriptcoregtk-4.1.so.0` 32,5 MB, `libicu*.so.78`, `libglib-2.0`,
`libgtk-3`, `libgst*`, y los procesos auxiliares
`usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess|WebKitNetworkProcess`
(esos helpers están atados a la versión de la librería) — pero **ninguna** librería
GL/EGL. `AppRun` pone `$APPDIR/usr/lib` primero en `LD_LIBRARY_PATH`, así que el
`WebKitWebProcess` de ese build ajeno se encontraba con el EGL/DMABUF de NVIDIA
del usuario (propietario 580.x) y abortaba en glib al arrancar. El rpm, con el
WebKit del host (`/usr/lib64/libwebkit2gtk-4.1.so.0.24.5`), es estable.

**Qué expone Tauri 2 (evidencia).** Nada para excluir librerías:

- `bundle.linux.appimage` acepta sólo `bundleMediaFramework` y `files` y declara
  `additionalProperties: false`
  (`node_modules/@tauri-apps/cli/config.schema.json`, CLI 2.12.4). No hay lista de
  exclusión, ni env var equivalente.
- El binario del CLI invoca linuxdeploy con `--appdir`, `--plugin gtk|gstreamer`,
  `--output` y `--verbosity`, y **no** le pasa `--exclude-library`
  (`strings cli.linux-x64-gnu.node | grep -c -- --exclude-library` = 0, aunque
  `linuxdeploy --help` sí lo lista), ni expone un env para agregar argumentos
  (los únicos `LINUXDEPLOY*` del binario son los del plugin gtk).

**Qué hace el paso de release entonces** (`AppImage without bundled GTK/WebKit
libraries` en `.github/workflows/release.yml`), en vez de un switch que no existe:

1. `--appimage-extract` del AppImage ya construido (no necesita FUSE).
2. Copia el árbol **sin `usr/lib`**: se van las librerías desplegadas, los
   módulos de GTK/GDK/GIO/girepository y los helpers de WebKit. Queda el binario,
   los iconos, el `.desktop` y el `AppRun`.
3. Neutraliza `apprun-hooks/linuxdeploy-plugin-gtk.sh` (no lo borra: `AppRun` le
   hace `source`) para que no exporte rutas del AppDir que ya no existen
   (`GDK_PIXBUF_MODULE_FILE`, `GTK_IM_MODULE_FILE`, `GTK_DATA_PREFIX`, ...).
4. Reempaqueta con `~/.cache/tauri/linuxdeploy-plugin-appimage.AppImage`
   (`--appdir=<AppDir>`), que trae appimagetool y mksquashfs embebidos: no baja
   nada de la red. Después reemplaza el AppImage del bundle con el mismo nombre.
5. Compuerta dura: `bash scripts/check-appimage-libs.sh <AppImage>`. Si vuelve a
   haber librerías host en el bundle, el paso falla y el paso de adjuntar no
   corre: **es preferible un release sin AppImage que uno con un AppImage que
   crashea al arrancar**.

Resultado medido reempaquetando a mano el AppImage 3.2.0 con este procedimiento:
91,5 MB → **8,8 MB**, árbol con `AppRun`, `AppRun.wrapped`, `usr/bin/g-music`,
`usr/share/{applications,icons,pixmaps}` y **ningún archivo bajo `usr/lib`**.
`./G-Music_3.2.0_amd64.AppImage --help` imprime la ayuda y sale 0 usando el
GTK/WebKit del host, y `bash scripts/check-appimage-libs.sh` da OK contra el
árbol reempaquetado y FAIL (209 entradas) contra el árbol del 3.2.0.

**Consecuencia para el usuario:** el AppImage ahora **exige** `webkit2gtk4.1`,
`gtk3`, `alsa-lib` y `libayatana-appindicator3` del host (los mismos
`Requires:` que declara el rpm). Está en `docs/INSTALL.md`.

**No romper esto:** `bundle.linux.appimage.bundleMediaFramework` tiene que quedar
en `false` — bundlear gstreamer reintroduce exactamente el problema
(librerías del build host delante de las del host en `LD_LIBRARY_PATH`).

Verificación humana del AppImage de un release (fuera del runner):

```bash
# "después": debe decir que no hay ninguna, y el árbol debe traer AppRun, el
# binario y usr/share, sin usr/lib
W=$(mktemp -d) && cd "$W" && cp <AppImage> ./gm.AppImage && chmod +x gm.AppImage
./gm.AppImage --appimage-extract >/dev/null
bash /ruta/al/repo/scripts/check-appimage-libs.sh "$W/squashfs-root"   # → OK, exit 1 en el 3.2.0
find squashfs-root/usr/lib -type f 2>/dev/null | wc -l                 # → 0
./gm.AppImage --help && echo arranca                                   # → exit 0
```

### Metadata del paquete

`bundle` en `tauri.conf.json` define `publisher`, `homepage`, `copyright`, `category`
(enum de Tauri: `Music` → `Categories=AudioVideo;Audio;Music;` en el .desktop),
`shortDescription`, `longDescription` y `license`, que vale `Proprietary`; el
texto de esa licencia es [LICENSE](../LICENSE) y el inventario de los componentes
de terceros (con versión y origen) es
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md). El metadato del Flatpak
declara lo mismo en `project_license` (`LicenseRef-proprietary`,
`flatpak/io.github.whiteknight17.gmusic.metainfo.xml`).

Artefactos verificados en esta máquina (v0.15.0, licencia **Proprietary**):

```
G-Music-1.0.0-1.x86_64.rpm             5.0 MB
  /usr/bin/g-music
  /usr/share/applications/G-Music.desktop   (Name=G-Music, Exec=g-music, Categories=AudioVideo;Audio;Music;)
  /usr/share/icons/hicolor/{32x32,128x128,256x256@2}/apps/g-music.png
  Requires: libappindicator3.so.1, libgtk-3.so.0, libwebkit2gtk-4.1.so.0

G-Music_1.0.0_amd64.AppImage           112 MB
  AppRun + usr/bin/g-music + G-Music.desktop + iconos (verificado con --appimage-extract)
```

El identificador actual es `io.github.whiteknight17.gmusic`; antes lo fueron
otros dos. Como cada cambio mueve la carpeta de datos,
el arranque **copia** una vez el estado viejo desde la carpeta del identificador
anterior (config y cache, en `migrate_legacy_state` en `src-tauri/src/lib.rs`)
si todavía no hay nada en la nueva.
El nombre
visible, el binario, el paquete y el .desktop son G-Music.

## Instalar los bundles

Los artefactos publicados están en la página de releases de GitHub
(<https://github.com/White-Knight17/gmusic/releases>); ver
[docs/INSTALL.md](INSTALL.md). Desde un build local, los mismos comandos usan
las rutas de `src-tauri/target/release/bundle/`:

```bash
sudo dnf install ./src-tauri/target/release/bundle/rpm/G-Music-1.0.0-1.x86_64.rpm

# AppImage: sin instalación
chmod +x ./src-tauri/target/release/bundle/appimage/G-Music_1.0.0_amd64.AppImage
./src-tauri/target/release/bundle/appimage/G-Music_1.0.0_amd64.AppImage
```

Dependencias de runtime: `webkit2gtk4.1`, `gtk3`, `alsa-lib` (las declara el paquete
según las librerías enlazadas). `ffmpeg` es **opcional**: sin él, los formatos que no
decodifica symphonia (opus/wma/ape/ofr/tta/spx/mpc) muestran un error claro en la barra
de transporte.

## Release automático

El workflow `.github/workflows/release.yml` corre en cada push de un tag `v*`
y hace el ciclo de artefactos: build de los tres bundles, reempaque del
AppImage sin librerías, firma del updater + `latest.json`, Flatpak de un solo
archivo (best effort) y publicación del release de GitHub con todo adjunto
usando `gh`. El bump de versión y el CHANGELOG se autorían **localmente** en el
commit `chore(version)`; el workflow los verifica (Version gate). Contrato,
pasos y secrets: [RELEASE_WORKFLOW.md](../RELEASE_WORKFLOW.md).

## Verificación mínima antes de publicar

```bash
bun run build
bun run test
cd src-tauri && cargo test --lib
cd src-tauri && cargo clippy --all-targets -- -D warnings   # mismo gate que CI
cd src-tauri && cargo build --release
```

## Notas

- El renderer lo fija `renderer::apply()` en `src-tauri/src/renderer.rs` (antes de
  que WebKit inicialice), no `main.rs`, y tiene tres modos: **fast** (ninguna
  variable), **cpu** (pinta Skia en CPU y compone la GPU,
  `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`) y **safe**
  (`WEBKIT_DISABLE_DMABUF_RENDERER=1` + `WEBKIT_DISABLE_COMPOSITING_MODE=1`). El
  modo automático elige **cpu** sólo con el driver propietario de NVIDIA en
  Wayland, porque ese driver filtra una fence dma-buf por frame pintado; el resto
  de los drivers y sesiones quedan en **fast**. No cambiar sin re-probar en ese
  hardware: `docs/RENDERING.md` tiene la medición.
- Los datos del usuario quedan en `~/.config/io.github.whiteknight17.gmusic/` (todos los
  JSON con permisos 0600) y la caché de podcasts en el cache dir de la app.
- El auto-update existe para el **AppImage**: `latest.json` + `.tar.gz` firmado
  (minisign) viajan en el release de GitHub y la app los instala escribiendo
  sólo `$APPIMAGE`. En rpm/deb el chip muestra el comando exacto del gestor de
  paquetes; la app nunca lo ejecuta.
