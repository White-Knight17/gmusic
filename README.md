<p align="center">
  <img src="src-tauri/icons/icon.png" width="140" alt="G-Music" />
</p>

# G-Music

[![CI](https://github.com/White-Knight17/gmusic/actions/workflows/ci.yml/badge.svg)](https://github.com/White-Knight17/gmusic/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/White-Knight17/gmusic)](https://github.com/White-Knight17/gmusic/releases)

Reproductor de música **nativo para Linux**: local-first, con **Navidrome**
(Subsonic/OpenSubsonic) como extensión. La referencia de producto es
**MusicBee** — se copia su estructura y su comportamiento, nunca su código ni
sus assets.

Tauri 2 (Rust) + Angular 22 (signals, standalone) + rodio/symphonia + lofty.

> **La regla que ordena la UI**: sin sidebar global. Se navega con la **barra de
> pestañas** y cada panel trae su propio riel, su índice A-Z y su menú — como el
> original. Tabla de tracks ordenable, panel de cola a la derecha y barra de
> reproducción abajo.

## Qué hace hoy

| Área | Funcionalidad |
|---|---|
| Biblioteca local | Escaneo de varias carpetas con tags (lofty) y base SQLite con **paginado, filtro, orden y agrupación en SQL**; filtro instantáneo con prefijos por campo (`artist:`, `album:`…), orden por columnas con columnas configurables, agrupación por artista/álbum/género con jerarquía editable de géneros, índice A-Z, ratings ★ 0-5 en tabla propia (no se escriben en los archivos y un re-escaneo no los borra), estadísticas de reproducción y skips |
| Reproducción | Cola con play-next/enqueue, reordenar, quitar, seek, shuffle, repeat off/all/one; **EQ de 10 bandas** con presets y modo automático por género; **crossfade 0-12 s**; ReplayGain track/album con pre-amp; **la barra de progreso dibuja la forma de onda del tema** (sin picos —un stream, una radio, un podcast en streaming— vuelve a la barra sólida); volumen, cola y última pestaña persistidos; **si se muere el dispositivo de audio, el tema se reanuda solo** en la posición donde estaba |
| Audio | Elección de **dispositivo de salida** (con caída al default si el guardado ya no existe); **rate nativo** del archivo cuando el dispositivo lo anuncia; **modo exclusivo** por ALSA `hw:` (sin mixer, sin resample, sin EQ: bit-perfect de verdad); **multicanal** con downmix documentado a estéreo y passthrough AC-3/DTS sólo si el dispositivo anuncia IEC 958; la verdad del flujo (dispositivo, rate, canales, si hubo conversión) se muestra en Preferencias → Audio |
| Formatos | mp3, flac, wav, ogg/oga, **opus** (nativo), m4a/m4b (aac/alac), aac, aiff, caf, mka; wma/ape/ofr/tta/spx/mpc vía ffmpeg del sistema |
| DJ | Dos platos con **crossfader de curva equal-power**, corte de graves por plato, lista propia por plato (temas o listas hechas), **forma de onda del archivo** por plato y un **piloto automático** que elige con las reglas de Auto-DJ y cruza solo, sin tocar tu cola |
| Playlists | Del server (crear, renombrar, agregar/quitar) y del dispositivo (crear, renombrar, quitar, borrar); **smart playlists** con reglas por tag, crear y editar |
| Server | Artistas → álbumes (con discos) → tracks; multi-library (`getMusicFolders`); **perfiles** de servidor guardados con uno activo; búsqueda; carátulas; favoritos ★; scrobble con la regla Subsonic (50% del tema o 4 minutos); radio del server |
| Organización | **Bandeja de entrada** (lo más nuevo de tus carpetas) con marcar procesado/restaurar; **duplicados** con abrir carpeta y mover a papelera; **organizar archivos** con plantilla configurable y **undo**; **editor de tags** por fila o con `Alt+Enter` sobre el tema en curso, con cinco pestañas: **Propiedades** (los quince campos, y lo que ocultes no se muestra ni se envía), **Etiquetas** (los pares nombre/valor propios del archivo), **Orden** (los tres valores de orden, escritos en el archivo), **Portada** (ver, buscar online, elegir archivo, escribir o quitar en el tema **o** en todo el álbum) y **Ajustes** (qué campos se ven); sin pestaña de letras, la letra es un `.lrc` por decisión; vaciar un campo **borra** el tag; **Enviar a** en el menú de la fila (convertir copia · enviar al dispositivo, sobre la selección); **escribir la carátula buscada dentro de los archivos** (copia temporal y rename atómico, nunca sola); drag & drop del gestor de archivos |
| Letras | Pipeline propio: un `.lrc` al lado del tema gana sobre el tag y conserva sus marcas de tiempo; búsquedas a LRCLIB a pedido del usuario, cacheadas |
| Internet | **Audius** (tracks completos, sin cuenta: tendencias + búsqueda) y **SoundCloud** opt-in con tu propio client_id (HLS se reproduce entero vía ffmpeg; sólo un recorte real *SNIP* se marca como preview; nada se descarga); **Radio Browser** con favoritos locales que funcionan sin server |
| Podcasts | Feeds RSS locales con progreso y resume, imágenes y caché offline |
| Extras | 27 temas, **selección extendida en todas las listas** (click marca, Ctrl alterna, Shift arma rango, Ctrl+A, Esc; el menú contextual actúa sobre el conjunto: descargar episodios, quitar/guardar emisoras, sacar de favoritos), panel de cola/info/letras/carátula con pestañas, mini-player, tray icon, bookmarks de posición, convertidor a copias, sincronización a dispositivo, backup del estado, **↑ ↓ y ← → en todas las listas**, atajos configurables, persistencia de tamaño y posición de ventana |

## Capturas

Del propio e2e del proyecto (`bun run e2e e2e/screenshots.spec.ts`), con una
biblioteca sembrada: lo que ves es la app real corriendo.

**Biblioteca local (Tabla)** — navegador de columnas, filtro por campo
(`year:20` aplicado: 11 de 15 temas) y ratings ★ que no tocan los archivos.

<img src="docs/screenshots/01-biblioteca-tabla.png" alt="Biblioteca local en modo Tabla con el navegador de columnas, el filtro year:20 aplicado y la columna de ratings" width="820">

**Favoritos** — los ♥ del equipo y los ★ del server, cada uno bajo su
encabezado: nunca una lista fusionada.

<img src="docs/screenshots/02-favoritos.png" alt="Vista Favoritos con los grupos De este equipo y Del servidor" width="820">

**Reproduciendo** — la barra de transporte dibuja la forma de onda del archivo
local (picos reales del decodificador), con la cola a la derecha y, de fondo,
el modo **Navegar** (bloques de álbum + riel de artista del álbum).

<img src="docs/screenshots/03-transporte.png" alt="Barra de transporte reproduciendo Usseewa con la forma de onda del tema local" width="820">

**Podcasts** — feeds RSS locales, import/export OPML, badge de *resume* y de
episodio descargado para oír offline.

<img src="docs/screenshots/04-podcasts.png" alt="Vista Podcasts con feeds suscriptos y episodios con resume y caché" width="820">

**Preferencias** — la forma de MusicBee: riel de categorías a la izquierda, la
página a la derecha (Reproductor: ReplayGain, crossfade, Auto-DJ, apagado
automático).

<img src="docs/screenshots/05-ajustes.png" alt="Preferencias en la página Reproductor con ReplayGain, crossfade y reglas de Auto-DJ" width="820">

## Instalar

Los artefactos (`.rpm`, `.deb`, `.AppImage` y el Flatpak de un archivo
`gmusic.flatpak`) están en la página de releases del proyecto:
<https://github.com/White-Knight17/gmusic/releases>.

```bash
# Fedora / Nobara
sudo dnf install ./G-Music-<version>-1.x86_64.rpm

# Debian / Ubuntu
sudo apt install ./G-Music_<version>_amd64.deb

# AppImage (sin instalar)
chmod +x G-Music_<version>_amd64.AppImage && ./G-Music_<version>_amd64.AppImage

# Flatpak (sin remote)
flatpak install --user ./gmusic.flatpak
```

Detalle por distribución, entrada de escritorio e icono: [docs/INSTALL.md](docs/INSTALL.md).
Los bundles se generan con `bun run dist` (rpm + AppImage).

**Actualizaciones**: si hay una release más nueva, la barra de estado muestra un
chip. En el AppImage, el chip **descarga, verifica la firma e instala** la
actualización solo (sólo se escribe `$APPIMAGE`). En rpm/deb, el chip abre un
panel con el comando exacto del gestor de paquetes y un botón para copiarlo —
la app nunca lo corre ni pide root. La app nunca abre la página de releases.

## Requisitos (Fedora 44)

```bash
sudo dnf install -y cargo rustfmt clippy webkit2gtk4.1-devel gtk3-devel alsa-lib-devel libsoup3-devel
```

- Node >= 22.22.3 (el CI fija 22.22.3)
- `ffmpeg` en PATH sólo para los formatos que symphonia no decodifica (wma/ape/ofr/tta/spx/mpc)
- **Renderer**: se elige por familia de GPU antes de que arranque Tauri
  (`src-tauri/src/renderer.rs`). Con el driver **propietario de NVIDIA** en
  Wayland se pinta con Skia en la CPU y compone la GPU, porque ese driver fuga
  una fence `dma-buf` por frame pintado hasta matar la vista de WebKit; AMD e
  Intel, incluida ARC, van acelerados. La preferencia está en **Ajustes →
  Apariencia → Pintado** (aplica al reiniciar) y para soporte hay override de
  una corrida: `GM_RENDERER=fast|cpu|safe`. Medición y contexto en
  [docs/RENDERING.md](docs/RENDERING.md).

## Desarrollo

```bash
bun install
bun run tauri dev          # app completa
bun run build              # build Angular
bun run test               # unit tests de Angular (vitest, headless)
bun run e2e                # e2e con Playwright (Chromium del sistema + IPC mockeado)
cd src-tauri && cargo test # suite Rust (lib + fixtures de audio)
cd src-tauri && cargo clippy --all-targets -- -D warnings
```

Entorno nuevo paso a paso: [docs/SETUP.md](docs/SETUP.md). CI y runners:
[docs/CI.md](docs/CI.md). Release y convención de commits:
[RELEASE_WORKFLOW.md](RELEASE_WORKFLOW.md).

> Si la máquina tiene **un solo núcleo**, corré `bun run e2e --workers=1` y no
> compiles nada en paralelo: el renderer de Chromium se cae por carga y parece un
> fallo de la app.

## Documentación

- [Guía de usuario](docs/USER-GUIDE.md) — qué hay en cada pestaña y cómo se usa
- [Arquitectura](docs/ARCHITECTURE.md) — qué módulo hace qué y por dónde pasa una reproducción
- [Catálogo IPC](docs/IPC.md) — los 153 comandos Tauri con sus argumentos, su retorno y su `archivo:línea`
- [Almacenamiento](docs/STORAGE.md) — qué archivos escribe la app, las claves `gm.*` y qué entra en un backup
- [Eventos](docs/EVENTS.md) — los 13 eventos que emite el backend y quién los escucha
- [Contribuir](docs/CONTRIBUTING.md) — scripts, pruebas, i18n, temas y convención de commits
- [Instalación](docs/INSTALL.md) · [Empaquetado y release](docs/BUILD.md) · [CI](docs/CI.md)
- [Roadmap](docs/ROADMAP.md) · [Pendientes y decisiones abiertas](docs/PENDING.md)
- [Plan de mejoras](docs/IMPROVEMENT-PLAN.md) — la evaluación del proyecto con sus prioridades y lo que falta como producto
- [Migraciones de la base de la biblioteca](docs/DB-MIGRATIONS.md) — qué reconstruye un re-escaneo y qué no
- [MusicBee vs Linux: qué se puede hacer y qué no](docs/MUSICBEE-FEATURES-LINUX.md)

## Limitaciones conocidas

- **Opus** decodifica nativo; wma/ape/ofr/tta/spx/mpc necesitan **ffmpeg** en PATH
  (se transcodifica a WAV temporal al vuelo; los archivos originales nunca se
  re-encodan).
- El server y la radio **streamean el HTTP directo al decodificador** (sin buffer
  completo). Los contenedores que necesitan acceso aleatorio (MP4 crudo) caen a
  una descarga bufferizada. El seek sobre un stream reabre con `timeOffset`: hay
  un salto corto y la posición sigue siendo absoluta. Un corte de conexión a
  mitad de tema termina el tema temprano, no hay cola de la cual reintentar.
- **Una cuenta/instancia activa por vez** (los perfiles se cambian desde Ajustes).
- El **bit-perfect no siempre es posible**: si PipeWire tiene tomado el PCM, el
  exclusivo devuelve un error claro y ofrece volver al modo compartido; y si el
  HDMI del equipo sólo acepta 32–48 kHz, un 24-bit/96 kHz no puede ser exacto en
  ningún dispositivo.
- El **passthrough AC-3/DTS** está implementado y cubierto por tests, pero sólo se
  activa si el dispositivo anuncia IEC 958: sin receptor no se puede probar de oído
  ([procedimiento](docs/HDMI-PASSTHROUGH-PRUEBA.md)).
- Los podcasts usan almacenamiento propio con feeds RSS (Navidrome no expone
  `getPodcasts`).
- **Dos límites del editor de tags**, de mapeo de formato y no bugs: lofty no
  mapea el **sello en MP4**, así que escribir o borrar el sello en un `.m4a` no
  cambia el archivo (simétrico: tampoco hay nada que borrar); y en **ID3v2**
  borrar el número de pista o de disco conservando su total se relee como **0**,
  porque el par `TRCK`/`TPOS` usa 0 para "desconocido".

## Legal

Código original, licencia **Proprietary**, © White Knight: el texto legal está en
[LICENSE](LICENSE). Los componentes de terceros conservan **su** licencia y están
inventariados con versión y origen en
[docs/THIRD-PARTY-LICENSES.md](docs/THIRD-PARTY-LICENSES.md). La instalación de
referencia de MusicBee se usó **sólo** como mapa de funcionalidades y estructura
por análisis estático; su código, assets y skins son propietarios y no forman
parte de este proyecto.
