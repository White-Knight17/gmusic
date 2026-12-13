# Release — contrato público

G-Music se publica en **GitHub**: <https://github.com/White-Knight17/gmusic>.
El workflow `.github/workflows/release.yml` corre en cada **push de un tag
`v*`** (o a mano desde la pestaña Actions, `workflow_dispatch`, indicando el
tag) y hace todo lo demás: compila, empaca, firma, compuerta y publica el
release con sus artefactos. Este documento fija el contrato para no romperlo
sin querer.

## 1. Cómo se hace un release (local)

El bump de versión **ya no lo calcula el CI**: lo autoría el que releasea,
sobre el historial de conventional commits (`feat` → minor, `fix`/`perf` →
patch, `!`/`BREAKING CHANGE` → major). Pasos, en el orden exacto:

1. `git checkout main && git pull` — con el job `ci` verde (frontend + rust).
2. Sincronizar la versión en los **cuatro** archivos:
   `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`
   (`[package] version`) y `src-tauri/Cargo.lock` (el bloque `name = "g-music"`).
3. Agregar la entrada a `CHANGELOG.md` (formato conventional commits, secciones
   `#### Features` / `#### Bug Fixes` / …). El diálogo *Ver novedades* de la app
   lee este archivo embebido (`src/whats_new.rs`), así que la entrada no es
   opcional.
4. `bash scripts/flatpak-version-check.sh --write --date "$(date -u +%F)"` —
   el metainfo del Flatpak lleva la misma versión; así el gate del job corre
   de verdad.
5. Un solo commit: `chore(version): vX.Y.Z` con los seis archivos.
6. `git tag -a vX.Y.Z -m "Release vX.Y.Z"` y `git push origin main vX.Y.Z`.

El workflow **verifica** ese orden (step *Version gate*): si el tag no coincide
con `package.json` / `tauri.conf.json` / `Cargo.toml`, o el metainfo no está
sincronizado, falla antes de compilar nada. Nunca reescribe esos archivos.

## 2. Qué hace el workflow (job `release`)

1. **Version gate** (arriba) + checkout del tag.
2. Instala la toolchain de empaquetado por apt (lista en
   [docs/CI.md](docs/CI.md)) y fija bun 1.4.5 / Node 22.22.3 / Rust stable.
3. **Borra `src-tauri/target/release/bundle`** y recién entonces
   `bun run tauri build --bundles rpm,appimage,deb`, con
   `TAURI_SIGNING_PRIVATE_KEY` y `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` del
   secret store (nunca se imprimen).
4. **Reempaqueta el AppImage sin librerías**: lo extrae, copia el árbol sin
   `usr/lib`, neutraliza el hook GTK del `AppRun` y lo vuelve a armar con el
   `linuxdeploy-plugin-appimage` que el propio `tauri build` deja en
   `~/.cache/tauri/`. Detalle, evidencia y motivo en
   [docs/BUILD.md](docs/BUILD.md) ("AppImage: el bundle NO lleva librerías").
5. **Compuerta de librerías**: `bash scripts/check-appimage-libs.sh <AppImage>`.
   Falla si el bundle trae `libwebkit2gtk-4.1.so*`, `libjavascriptcoregtk-4.1.so*`,
   `libgtk-3.so*`, la familia glib/gio/gobject/gdk_pixbuf/soup, los helpers de
   WebKit o cualquier otro archivo bajo `usr/lib`.
6. **Firma el updater**: reempaqueta el AppImage final en `.tar.gz`, lo firma
   con `bun run tauri signer sign` y escribe `latest.json` (ver *Firma del
   updater* abajo).
7. **Flatpak (best effort)**: intenta instalar `flatpak`/`flatpak-builder` y el
   SDK `org.gnome.Sdk//51` (≈1–2 GB); si algo falla, el release sigue sin
   Flatpak y el paso avisa con `::warning::`. Si todo está, corre
   `bash flatpak/build.sh`, que por defecto produce **solo** el bundle de un
   archivo `flatpak/out/gmusic.flatpak` (ver §4).
8. **Publica con `gh`**: crea el release como **draft** (notas = la sección del
   tag en `CHANGELOG.md`), sube los artefactos, y recién al final lo pasa a
   publicado. Si el release ya existe (re-run de `workflow_dispatch`),
   re-sube los assets con `--clobber` sin tocar el tag.

### Contrato del AppImage

El AppImage usa el **WebKitGTK del host**, como el rpm: no lleva ninguna librería
adentro. Es un requisito, no una optimización de tamaño — el 3.2.0 traía su
propio `libwebkit2gtk-4.1.so.0` compilado en el runner y sin GL/EGL, así que
`WebKitWebProcess` se encontraba con el EGL/DMABUF de NVIDIA del usuario y
abortaba en glib al arrancar (el rpm, con el WebKit del host, andaba bien).
Consecuencias del contrato:

- **Requisitos del usuario**: `webkit2gtk4.1`, `gtk3`, `alsa-lib` y
  `libayatana-appindicator3` del host — los mismos `Requires:` del rpm. Está en
  `docs/INSTALL.md`; un AppImage que no los encuentre no arranca (el loader dice
  qué `.so` falta).
- **El paso 4 es parte del release, no un extra.** Si falla (por ejemplo, sin
  `~/.cache/tauri/linuxdeploy-plugin-appimage.AppImage`, que deja el propio
  `tauri build`), el job no publica: **falla cerrado**.
- **Falla cerrada**: un AppImage con librerías host NO se publica — la compuerta
  del paso 5 corre contra el archivo final, ya reempaquetado, y el paso 6
  requiere el `.tar.gz`+`.sig` de ese archivo. Mejor sin AppImage que uno que
  crashea al arrancar. (El job completo falla antes de publicar cualquier
  asset; el Flatpak es el único tramo best-effort.)
- **No cambiar** `bundle.linux.appimage.bundleMediaFramework` a `true`:
  bundlear gstreamer reintroduce el mismo problema.

## 3. Firma del updater y sus dos secrets

La app se actualiza sola cuando corre como AppImage
(ver `docs/USER-GUIDE.md`, Actualizaciones). Para eso el release publica, además de los
paquetes:

- `G-Music_<v>_amd64.AppImage.tar.gz` — lo que la app descarga (el `.AppImage`
  suelto también queda adjunto para bajar a mano);
- `G-Music_<v>_amd64.AppImage.tar.gz.sig` — la firma minisign de ese `.tar.gz`;
- `latest.json` — versión, fecha y firma para la plataforma `linux-x86_64`.

**Cómo se produce `latest.json`:** el bundler de Tauri firma el AppImage
*original*, pero el paso 4 cambia esos bytes, así que esa firma (y el
`latest.json` que `tauri build` pudiera haber escrito) ya no corresponde a
nada: el paso 6 borra los `.tar.gz`/`.sig`/`latest.json` del bundle,
reempaqueta el AppImage ya reempaquetado-and-gateado, lo firma con
`bun run tauri signer sign` (lee los dos secrets del entorno) y escribe
`latest.json` a mano con exactamente los campos que lee el plugin:

```json
{
  "version": "X.Y.Z",
  "pub_date": "YYYY-MM-DDTHH:MM:SSZ",
  "platforms": {
    "linux-x86_64": {
      "signature": "<contenido del .sig>",
      "url": "https://github.com/White-Knight17/gmusic/releases/download/vX.Y.Z/G-Music_X.Y.Z_amd64.AppImage.tar.gz"
    }
  }
}
```

La URL es la de asset de release de GitHub (`<server>/<repo>/releases/download/
<tag>/<archivo>`), que es estable y pública; por eso el release se crea como
draft y los assets se suben **antes** de publicarlo: la URL ya es válida y
nada apunta a un release a medio armar. El manifest no lleva versión en el
nombre; `src/updates.rs` lo resuelve en runtime vía la API de releases.

Secrets (GitHub → el repo → Settings → Secrets and variables → Actions):

| Secret | Qué es | Qué se rompe sin él |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | contenido completo del archivo que generó `tauri signer generate` (la clave privada minisign, multilínea tal cual) | `tauri build` falla al crear los artefactos del updater (`bundle.createUpdaterArtifacts`), el job no produce `.tar.gz`/`.sig`, y sin firma la app **no instala**: verifica y aborta |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | la frase de paso de esa clave (vacía si se generó sin contraseña) | el firmado falla igual: la clave no se puede descifrar |

La clave **pública** no es un secret: vive en `src-tauri/tauri.conf.json`
(`plugins.updater.pubkey`) y en `src-tauri/src/updates.rs` (`UPDATER_PUBKEY`),
que un test mantiene iguales. Si la privada se regenera, la pública tiene que
cambiar en los dos archivos y **todo release anterior deja de poder
actualizarse solo**.

La publicación del release en sí usa el `GITHUB_TOKEN` del workflow con
`permissions: contents: write`; no hace falta ningún token personal.

Los `.rpm`/`.deb` no se firman con esto: la app sólo muestra el comando
(`sudo dnf upgrade ./G-Music-<v>-1.x86_64.rpm` / `sudo apt install
./G-Music_<v>_amd64.deb`, contra el paquete descargado de la release — no hay
repo dnf/apt publicado, así que un `upgrade g-music` a secas no tiene de dónde
sacar la versión nueva) y nunca ejecuta nada (S2). El Flatpak tampoco: su
update lo hace `flatpak update` sobre el bundle reinstalado.

Un build local (`bun run dist`, `bun run tauri build`) también necesita
`TAURI_SIGNING_PRIVATE_KEY` en el entorno, o falla al empaquetar; para compilar
sin firmar hay que usar `--no-bundle`.

**Por qué el paso 3 borra el bundle:** el job sube al release lo que encuentra
en `release/bundle/` filtrado por la versión del tag; empezar limpio y exigir
los seis archivos requeridos (step de publicación) hace imposible adjuntar
artefactos de otra versión o incompletos.

No se adjunta ningún `.desktop` suelto: desde 3.0 el propio AppImage escribe su
entrada de menú, sus iconos y un `Exec` que apunta a la copia que instala
(`./G-Music_<version>_amd64.AppImage --install`). El archivo estático con
`Exec=g-music` sólo servía si el binario estaba en el PATH, que es justo el paso
manual que el usuario ya no debe hacer.

## 4. Flatpak público: el bundle de un archivo

La historia pública del Flatpak es **una sola**: `gmusic.flatpak`, el bundle de
un archivo que viaja adjunto al release y se instala sin agregar ningún remote:

```bash
flatpak install --user ./gmusic.flatpak
```

El repositorio OSTree y el descriptor `repo.flatpakrepo` **no son parte del
flujo público**: `flatpak/build.sh` los dejó de emitir por defecto (el repo
queda como almacén interno del build; el descriptor sólo se escribe con
`--repo-url <url>` / `FLATPAK_REPO_URL`, para quien quiera servirse el repo
por su cuenta). Sin remote no hay `flatpak update` automático: actualizar es
bajar el bundle del release nuevo y reinstalarlo.

Si el runner no tiene flatpak o la bajada del SDK falla, el release se publica
igual **sin** Flatpak (paso best-effort con `::warning::`). Se puede generar a
mano con `bash flatpak/build.sh` y adjuntarlo desde la página del release.

El binario que se stagea es el mismo `target/release/g-music` que produjo
`tauri build` del paso 3 (por eso el Flatpak vive dentro del job, no aparte:
los runners hosted no comparten disco entre jobs).

## 5. Requisitos del entorno

Corre en `ubuntu-latest` (runners hosted de GitHub): Rust lo fija
`dtolnay/rust-toolchain@stable`, bun y Node los pasos `Setup Bun` /
`Setup Node`, y las librerías de desarrollo y de empaquetado las instala el
propio workflow. La lista exacta de paquetes y los pins:
[docs/CI.md](docs/CI.md).

## 6. Qué NO hace

- No calcula el bump ni escribe el CHANGELOG: eso es el paso 1, local. El CI
  **verifica** (Version gate) y publica lo que el tag describe.
- No publica en **Flathub**: pide cuenta y build desde fuente. El Flatpak
  propio sí se publica: `gmusic.flatpak` adjunto al release de GitHub.
- No sirve ningún repositorio OSTree ni remoto de flatpak (fuera del flujo
  público, ver §4).
- No firma los paquetes (rpm/deb/Flatpak sin GPG). El `.tar.gz` del AppImage
  que consume el updater **sí** va firmado (minisign), porque sin firma la app
  no instala nada.
- No corre la suite e2e ni los tests de audio de hardware (docs/CI.md).
- No toca el tag ni fuerza pushes: el tag es la fuente de verdad del release.
