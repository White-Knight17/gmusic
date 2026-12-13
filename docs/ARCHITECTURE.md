# Arquitectura — G-Music

> Para quien va a tocar este código por primera vez (o dentro de seis meses y ya
> no se acuerda). Responde tres preguntas: **qué pieza hace qué**, **por dónde
> pasa una reproducción** y **qué invariantes no se pueden romper**. Todo lo que
> dice acá se puede comprobar contra `src-tauri/src/` y `src/app/`; al final está
> el comando con el que se comprobó.
>
> Lo que **no** está acá: el detalle del renderer (`RENDERING.md`), las reglas
> de migración del esquema (`DB-MIGRATIONS.md`) ni cómo empaquetar
> (`BUILD.md`). Este documento las enlaza en vez de repetirlas.

## La app en una imagen

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Ventana Tauri 2 (WebKitGTK)                                          │
│                                                                      │
│  Angular 22 (signals)          ┌───────────────┐                     │
│  ┌────────────────────────┐    │  IPC (invoke) │  ~153 comandos      │
│  │ views/  (una carpeta por│◄──┤  + 13 eventos │◄── commands/*.rs    │
│  │          superficie)   │    │               │                     │
│  │ ui/     (tabla, grilla,│    └───────┬───────┘                     │
│  │          filtro, menú) │            │                             │
│  │ api/    (PlayerService)│            ▼                             │
│  └────────────────────────┘     ┌────────────────────────────┐       │
└─────────────────────────────────│ Núcleo Rust (crate g-music)│───────┘
                                  │                            │
   biblioteca local ─────────────►│ library.rs ─► library.db   │
   Navidrome (Subsonic) ─────────►│ subsonic/                  │
   radio / Audius / SoundCloud ──►│ player/decode.rs           │
                                  │        │                   │
                                  │        ▼                   │
                                  │ player/mod.rs (sinks,      │
                                  │  crossfade, cola, EQ)      │
                                  └────────┬───────────────────┘
                                           ▼
                                   salida ALSA/PipeWire
```

Todo lo que se reproduce **termina en el mismo motor** (`src-tauri/src/player/`),
cualquiera sea el origen. Lo que cambia entre orígenes es de dónde salen los
bytes, no quién los empuja a la tarjeta.

---

## 1. Visión general

| Capa | Tecnología | Dónde |
|---|---|---|
| Shell | Tauri 2 sobre GTK3/WebKit2GTK | `src-tauri/tauri.conf.json`, `src-tauri/src/lib.rs` |
| Núcleo | Rust (crate `g-music`, lib `g_music_lib`) | `src-tauri/src/` |
| Interfaz | Angular 22, standalone components, signals, sin NgModules | `src/app/` |
| Audio | `rodio` 0.21 + `symphonia` + `opus-pure` + ffmpeg de sistema | `src-tauri/src/player/`, `opus_source.rs` |
| Metadatos | `lofty` | `library.rs`, `tags_editor.rs` |
| Catálogo | SQLite (`rusqlite`) | `library_db.rs` |
| Punto de entrada | `src-tauri/src/main.rs` → `g_music_lib::run()` en `lib.rs` | — |

**Local-first, servidor como extensión.** La app arranca y funciona con las
carpetas del disco: `~/.config/io.github.whiteknight17.gmusic/library.db` es la fuente de
verdad de la biblioteca local y ningún comando de reproducción local depende de
que haya un servidor configurado (`config.rs` devuelve `None` sin
`config.json`). Navidrome entra por la misma interfaz cuando hay
`server_url`+credenciales, y hay superficies que **sólo** existen con servidor
(Favoritos, listas del server) conviviendo con superficies que **no** lo
necesitan (Radio con `radio_favorites.json`, Internet, Podcasts, Archivos
locales).

### La decisión de navegación: barra de pestañas, no sidebar global

No es gusto visual, es una decisión de arquitectura:

- **Una sola navegación global** — la barra de pestañas — vive en
  `src/app/app.component.ts` (`VIEW_KEYS`, `openTabs`, persistida en
  `gm.openTabs`). Cada pestaña es una ruta con carga diferida
  (`src/app/app.routes.ts`); las rutas de detalle (`artist/:id`, `album/:id`)
  declaran a qué pestaña pertenecen (`DETAIL_PARENT`).
- **Cada panel es dueño de su propio estado de navegación.** El riel de artistas
  vive adentro del panel de Archivos locales, no en un árbol compartido; un
  filtro, un orden o una selección no se filtran a otra vista.
- **Consecuencia práctica:** agregar una superficie es *una ruta + una vista*,
  no una rama nueva de un árbol global. Y ninguna vista puede "saber" de la
  biblioteca por otro camino que su propia API (`api/local.ts`,
  `api/subsonic.ts`).

Esto replica la estructura de MusicBee (pestañas arriba, paneles autónomos) y es
la razón por la que `src/app/views/` tiene una carpeta por superficie y no un
componente de layout central que lo sepa todo.

---

## 2. Mapa del núcleo Rust (`src-tauri/src/`)

`lib.rs` declara los módulos (líneas 2-42) y `run()` es el único lugar donde se
arman: estado (`AppState`), motor (`Player`), MPRIS, bandeja y la lista de
comandos registrados. Los módulos que no aparecen en la lista de viñetas de
el mapa de módulos también registran: `appimage.rs`, `diagnostics.rs`, `opus_source.rs`,
`playlists_m3u.rs`, `whats_new.rs` y el directorio `subsonic/`.

### 2.1 El motor de audio — `player/`

| Módulo | Qué hace | Invariante que no se rompe |
|---|---|---|
| `player/mod.rs` | Los sinks, el crossfade de dos sinks, la cola que el motor conoce, el EQ y `Playing` (lo que la ventana "oye"). ~4.700 líneas. | `Sink` **no** es `Clone`: se comparte como `Arc<Sink>` (`:747`). `Sink::clear()` termina en `pause()`, así que siempre se re-arma con `reset_sink()` (`:2223`). La salida se abre con `OutputStreamBuilder::open_default_stream()` (`:714`) y el `OutputStream` vive junto al sink. |
| `player/decode.rs` | Decodificación: archivos locales (symphonia), Opus nativo, streams HTTP y el fallback ffmpeg. | Local/bufferizado exige `.with_seekable(true)` **y** `.with_byte_len(len)` (`mod.rs:1474-1475`), o el sniffer de MP4/M4A falla con `UnrecognizedFormat`. `is_hls()` (`:469`) manda un `.m3u8` al fallback ffmpeg: es reproducción completa, no preview. |
| `player/deck.rs` | Los dos platos del DJ: sinks propios sobre el mismo mixer, crossfader y corte de graves por plato. | La cola nunca entra acá. `Board` (máquina de estados) es puro, sin rodio ni dispositivo, para poder testearlo sin placa de sonido. Tick de 250 ms (`DECK_TICK`). |
| `player/waveform.rs` | Envolvente de un plato: picos del archivo local, agrupados en buckets y normalizados. | Se calcula **en el motor**, fuera del hilo de UI (comando `track_waveform`); usa el mismo camino de decodificación que la reproducción, así que `.opus` y los formatos con ffmpeg se comportan igual. No es un beat grid ni un BPM. |
| `player/prefetch.rs` | Pre-roll: decodifica por adelantado la ventana que el callback de audio va a leer. | `PREROLL = 800 ms`. El callback de rodio decodifica: sin pre-roll, el arranque en frío del códec se oye como micro-cortes. Un seek descarta lo pre-decodificado. |
| `player/tests.rs` | Las pruebas del motor (`#[cfg(test)] mod tests;`). | Existe para que `mod.rs` siga siendo legible. |

### 2.2 Biblioteca y catálogo

| Módulo | Qué hace | Invariante |
|---|---|---|
| `library.rs` | Escaneo del árbol de carpetas, etiquetas con `lofty` y respaldo por nombre de archivo. `SUPPORTED_EXTENSIONS` tiene 20 entradas. | **Chequeo rápido de arranque** (`quick_check`, `:578`): si el conjunto de carpetas registradas no está vacío y cada una (raíz incluida) conserva su `mtime_ns`, responde `ScanOutcome::Unchanged` sin recorrer ni leer etiquetas. Un archivo nuevo, un subdirectorio nuevo, un archivo borrado o una carpeta ausente caen al recorrido completo. Un escaneo pedido por el usuario es `ScanMode::Full` y **siempre** recorre (un re-tag en el lugar no cambia el mtime de la carpeta: sólo el escaneo manual lo ve). `prune_blocker` (`:904`) impide podar cuando una raíz configurada no está en disco. |
| `library_db.rs` | La base de la biblioteca: SQLite con `page`, filtro, orden y agrupación **en SQL**, más `sort_title`/`sort_artist`/`sort_album` precalculados. ~2.000 líneas. | El esquema versiona en `PRAGMA user_version` y migra en `migrate()`: las reglas (qué reconstruye un re-escaneo y qué no) están en [DB-MIGRATIONS.md](DB-MIGRATIONS.md). La UI pide una página (`PageQuery`, `:787`; `page()`, `:913`), nunca la biblioteca entera. |
| `ratings.rs` | Estrellas 0-5 en **su propia tabla**, nunca en las etiquetas. | La tabla sobrevive a un re-escaneo; `rename_paths` las sigue cuando *Organizar* mueve un archivo; el `ratings.json` viejo se importa una vez y se renombra. |

### 2.3 El servidor — `subsonic/`

| Archivo | Qué hace |
|---|---|
| `subsonic/mod.rs` | Cliente Subsonic/OpenSubsonic (`ping`, `getArtists`, `getArtist`, `getAlbum`, `search3`, playlists, favoritos, `scrobble`, radio) y los constructores de URL de `stream`/`getCoverArt`. Autenticación por token: `t = md5(password + salt)`, enviado como `u`, `t`, `s` con `v=1.16.1`, `c=g-music`, `f=json`. |
| `subsonic/dto.rs` | Modelos serde y conversiones. Acá vive la regla **wire vs IPC**: los `rename` de serde valen en las dos direcciones, así que el payload que sale por IPC usa los DTO (`AlbumDto`, `PlaylistSummaryDto`, `PlaylistDto`) y la ventana recibe claves en snake_case. |
| `subsonic/tests.rs` | Mock del wire: las formas exactas contra las que se conectó la app (incluido el `getArtist` de Navidrome que manda `name` y no `title`, resuelto con `alias = "name"`). |

Es un cliente **Subsonic**, no un cliente Navidrome: cualquier servidor que
cumpla la especificación entra. Los endpoints de escritura (favoritos,
scrobble) son los únicos que necesitan credenciales; `getCoverArt` y `stream`
aceptan las opciones de transcodificación.

### 2.4 La capa IPC — `commands/`

Dividida por dominio, no por tamaño. `commands/mod.rs` **re-exporta** todos los
comandos, así que `lib.rs` sigue registrando `commands::<nombre>` y las rutas de
IPC no cambiaron al partir el archivo original.

| Archivo | Comandos (`#[tauri::command]`) | Dominio |
|---|---|---|
| `commands/local.rs` | 59 | Biblioteca local, `library_page`, playlists locales y M3U, podcasts, organizar, bandeja de entrada, estrellas, listas inteligentes, rip de CD |
| `commands/mod.rs` | 26 | Conexión, ajustes del reproductor, `play_song`, `play_radio`, parar/pausar, instaladores de eventos |
| `commands/settings.rs` | 48 | Convertidores, sync a dispositivo, backup, estadísticas, skips, bookmarks, Audius, SoundCloud, EQ, chequeo e instalación de updates |
| `commands/server.rs` | 16 | Favoritos del server, scrobble, perfiles, playlists del server, `play_local_track` |
| `commands/radio.rs` | 4 | Emisoras del server, directorio abierto, favoritas locales |
| **Total** | **153** | |

Dos cosas que se aprendieron con usuarios de por medio:

- **El nombre del argumento es parte del contrato.** Tauri v2 falla la
  invocación si el nombre no coincide (`play_local_track` toma `path`,
  `play_song` toma `songId`); el síntoma que ve el usuario es "la app no hace
  nada". Antes de invocar, leer la firma del comando.
- **Las funciones concretas se testean sin runtime.** `connect_impl` y compañía
  son funciones normales; el macro es pegamento fino encima.

### 2.5 Sistema, escritorio y estado app-side

| Módulo | Qué hace | Dónde importa |
|---|---|---|
| `renderer.rs` | Elige el renderer de WebKitGTK **antes** de que Tauri inicialice, con tres modos (`fast`, `cpu`, `safe`) y la variable `GM_RENDERER` como override de una corrida. | Sólo `automatic` + NVIDIA propietario + Wayland elige `cpu`, porque el camino acelerado filtra un `anon_inode:sync_file` por frame. La medición y el mapeo completo están en [RENDERING.md](RENDERING.md). |
| `mpris.rs` | Servicio MPRIS en el bus de sesión: nombre `org.mpris.MediaPlayer2.gmusic`. | No ejecuta controles: los traduce al evento `mpris-request` y la ventana decide. Ver §7. |
| `lib.rs` (`build_tray`, `isolate_tray`) | Icono de bandeja. | La librería de bandeja se sondea antes (`tray_library_available`): `libappindicator-sys` **entra en pánico** si falta y el perfil de release es `panic = "abort"`. `isolate_tray` envuelve la construcción para que una sesión sin bandeja no tumbe el arranque. |
| `appimage.rs` | `--install` / `--uninstall` de la AppImage: copia a `~/.local/bin/g-music`, escribe el `.desktop` y los iconos. | Corre **antes** de Tauri; devuelve un código de salida y, si lo hay, la ventana no se abre. |
| `updates.rs` | Aviso de actualización: un `GET` anónimo a la API pública de releases, 4 s de timeout, `None` ante cualquier fallo. Además decide qué artefacto es instalable y cómo se instala. | Silencio por contrato: un update que no se puede verificar no se anuncia. |
| `whats_new.rs` | `CHANGELOG.md` embebido con `include_str!`; parsea la sección de la versión en curso. | Sin red. Sólo las secciones dirigidas al usuario llegan al diálogo. |
| `cdrip.rs` | Rip de CD: Disc ID de MusicBrainz (SHA-1 sobre el TOC), lookup, `cd-paranoia` + `ffmpeg`, nombres, etiquetado y portada. ~3.100 líneas. | El acceso a la unidad es sólo por los binarios `cd-paranoia`/`ffmpeg`; el cálculo del Disc ID es Rust puro y está fijado por los dos discos de ejemplo de MusicBrainz. |
| `diagnostics.rs` | `eprintln_once!` / `log_once`: una línea por sitio de llamada y por proceso. | Es el límite de los callbacks de error y los bucles de reintento. |
| `config.rs` | `config.json` (servidor + carpetas locales) en el directorio de config, **modo 0600**. | La contraseña nunca cruza el puente hacia la ventana. |
| `profiles.rs` | Perfiles multi-servidor en `servers.json` (0600); `config.json` sigue siendo el activo. | La ventana recibe resúmenes, nunca contraseñas. |
| `stats.rs` / `skips.rs` | Historial de reproducción (`stats.json`) y contador manual de skips (`skips.json`), ambos 0600 y con clave por ruta. | Alimentan Estadísticas y las reglas de skip. No tocan los archivos de audio. |
| `lyrics.rs` | Un `.lrc` al lado del tema gana sobre la etiqueta (USLT) y conserva sus marcas; LRCLIB es a pedido y se cachea. | Guardar escribe un `.lrc` nuevo; nunca modifica el audio ni sus etiquetas. |
| `radio_browser.rs` | Directorio abierto (Radio Browser) y `radio_favorites.json` (0600). | Las favoritas funcionan sin servidor. |
| `bookmarks.rs` | Posiciones guardadas en `bookmarks.json` (0600). | Un bookmark por tema; guardar de nuevo mueve la posición. |
| `converter.rs` | Transcodifica **copias** con ffmpeg a una carpeta elegida. | Nunca sobrescribe y nunca modifica el origen. |
| `device_sync.rs` | Copia la biblioteca a una carpeta de dispositivo con la plantilla de *Organizar*. | Sólo lee el origen; saltea lo que ya está con el mismo tamaño. |
| `organize.rs` | *Organizar archivos*: plan (`MoveOp`) y aplicación de movimientos a `<artista>/<álbum>/<NN - título>.<ext>`, con deshacer. | Nada toca el disco hasta `apply_moves`. |
| `backup.rs` | Un JSON con los archivos de estado más los ajustes de la ventana. `ALLOWED` tiene 13 entradas. | `config.json` y `soundcloud.json` quedan fuera a propósito; `library.db` y `servers.json` no están en la lista. |
| `audius.rs` / `soundcloud.rs` | Búsqueda y streaming opcionales. | Audius es público (sólo manda `app_name=G-Music`); SoundCloud usa el `client_id` del usuario. Nada se descarga ni se cachea. |
| `covers.rs` / `tags_editor.rs` | Portadas online a pedido (MusicBrainz + Cover Art Archive) y edición de etiquetas. | Las portadas van a la caché de la app, nunca a los archivos. La edición reescribe el archivo en el lugar preservando el arte embebido. |
| `playlists_local.rs` / `playlists_m3u.rs` | Listas del dispositivo en JSON junto a la config, y su copia portable M3U/M3U8. | `playlists_m3u.rs` es puro: no lee ni escribe `playlists.json`. |
| `podcasts.rs` | Feeds RSS locales y episodios, con progreso. | Navidrome no tiene API de podcasts: es puramente local. |
| `file_ops.rs` | Acciones de disco que expone el panel de duplicados (revelar, papelera). | Borrar es recuperable (`gio trash`, nunca `unlink`) y se rechaza cualquier ruta fuera de las carpetas de música. |
| `inbox.rs` | Rutas marcadas como procesadas en `inbox.json` (0600). | Sólo guarda rutas: no mueve, no re-etiqueta, no borra. |
| `eq.rs` | Ecualizador gráfico de 10 bandas como `Source` de rodio; ajustes en `eq.json`. | Los coeficientes se recalculan por contador de versión, no por muestra leída. |

---

## 3. Mapa del frontend Angular (`src/app/`)

### 3.1 `api/` — estado, transporte y lógica pura

Es la mitad "sin plantilla" de la app. Todo lo que se puede probar sin renderizar
vive acá, y por eso hay un `*.spec.ts` al lado de casi cada archivo.

| Archivo | Qué hace |
|---|---|
| `player.ts` | `PlayerService`: la cola, el tema actual, `mode: 'local' \| 'server'`, shuffle, repeat, Auto-DJ, MPRIS, posición y errores. Es el **único dueño** de la cola y del modo; next/prev/auto-avance re-invocan el comando correcto según `mode`. |
| `queue-store.ts` / `queue.ts` | Estado de la cola (clase plana, sin DI, para poder construir `PlayerService` en un test) y su álgebra pura. La cola **es** el orden de reproducción: aleatorio la reordena de verdad. |
| `subsonic.ts` | Cliente IPC tipado del servidor. `SavedConfig` no incluye la contraseña. |
| `local.ts` / `local-library.ts` | Diálogos de carpeta y biblioteca local: escaneo, progreso, `library_page`, etiquetas, artistas. |
| `local-library-cache.ts` | Caché de sesión de la biblioteca y las estrellas (nada persistido). |
| `playback-settings.ts` | Todas las preferencias de reproducción persistidas, con su *clamp* y su `localStorage` en un solo lugar. |
| `decks.ts` / `cdrip.ts` | Superficie IPC de los platos (`player/deck.rs`) y del rip de CD. |
| `updates.ts` / `whats-new.ts` | El chip de actualización y el diálogo de novedades. |
| `splash.ts` | El overlay de arranque: piso de 400 ms, techo de 4 s, se va una sola vez. |
| `storage-migration.ts` | Migración única del prefijo legacy `mbb.` → `gm.`; si la clave `gm.` ya existe, gana esa. |
| `filter.ts`, `sort-key.ts`, `tag-hierarchy.ts`, `autodj.ts`, `mixer.ts`, `seek.ts`, `lyrics.ts`, `eq-auto.ts`, `radio.ts`, `dj-pilot.ts`, `tag-fields.ts`, `sync-settings.ts`, `diagnostics.ts` | Lógica pura (filtro, clave de orden, jerarquía de géneros, elección de Auto-DJ, mezclador, *clamp* del seek, letras, presets de EQ, radios, piloto del DJ, campos de etiqueta, ajustes de sync, `logOnce`). |

Dos de esas piezas merecen un párrafo porque explican decisiones visibles:

- **`sort-key.ts` es la misma clave que guarda SQLite.** La lista paginada pinta
  el orden de SQLite mientras la reproducción armaba el "siguiente" con
  `localeCompare`; difieren en acentos y en japonés, así que la fila de abajo no
  era el tema siguiente. Una sola clave en los dos lados.
- **`filter.ts` y la consulta SQL hacen el mismo filtro.** `PageQuery` (`rating:`
  incluido) replica el lenguaje de `filter.ts` para que la lista y el motor
  seleccionen las mismas filas.

### 3.2 `ui/` — presentación compartida

`ui/collection/` es la capa que comparten las dos bibliotecas (local y
Navidrome). **Nunca se reimplementa una vista de colección en una página.**

| Archivo | Qué hace |
|---|---|
| `collection/filter-box.component.ts` | Filtro instantáneo con prefijos por campo. |
| `collection/cover-grid.component.ts` | Grilla de portadas (MusicBee *Album Covers*). |
| `collection/album-blocks.component.ts` | *Album and Tracks* con grupos por disco. |
| `collection/track-table.component.ts` | La tabla de temas: selección, filas, barra de acciones masivas. |
| `collection/page-merge.ts` | Une una página nueva a la lista pintada: descarta duplicados y avisa `reset` si el conjunto del servidor cambió. |
| `collection/models.ts` | `CollectionAlbum`, `CollectionTrack`, `discGroups`, `splitColumns`. |
| `collection/artist-rail.component.ts`, `collection/cover-store.ts`, `collection/grid-window.ts` | Riel de artistas, caché de portadas de la grilla, ventana de celdas visibles. |
| `hotkeys.ts` | `HotkeyAction` (23 acciones), `HOTKEY_ACTIONS` y los atajos por defecto, reasignables. |
| `ui-state.ts` | Estado de UI cruzado, deliberadamente chico: preferencias y avisos. |
| `ctx-clamp.ts`, `context-menu-guard.ts`, `list-nav.ts`, `key-claims.ts`, `format.ts`, `tab-state.ts`, `playlist-picker.component.ts`, `prompt-dialog.component.ts`, `track-menu.component.ts`, `waveform.component.ts`, `icon.component.ts` | Menú contextual dentro de la ventana, guardas de teclado, navegación de listas, quién reclama una tecla, formateo, estado de pestañas, selectores y diálogos compartidos, menú de fila, forma de onda e iconos. |

### 3.3 `views/` — una carpeta por superficie

`connect`, `library` (Navidrome), `artist`, `album`, `local` (Tabla ·
Navegar · Álbumes), `inbox`, `playlists`, `favorites`, `radio`, `podcasts`,
`internet` (Audius · SoundCloud), `dj`, `statistics`, `assistant`,
`settings`, y `shell/` con lo que no es una ruta: `queue-panel` (panel derecho:
Cola · Info · Letras · Carátula), `status-bar`, `whats-new-dialog` y
`rip-panel`. La barra de transporte es `views/player/`. El mapa funcional de
cada una está en [USER-GUIDE.md](USER-GUIDE.md).

### 3.4 `theme/` e `i18n/`

- **`theme/`**: un tema son **sólo tokens**. Un bloque en el mapa `$themes` de
  `src/styles.scss` (con `color-scheme` y todos los `--*`) y una entrada en
  `ThemeId`/`THEMES` de `theme.service.ts` (`{ id, label, light }`). Ningún SCSS
  de componente sabe que existe un tema, así que una paleta nueva no toca una
  vista. `light` es lo que hace que los widgets nativos (popup de `<select>`,
  scrollbars) sigan al tema.
- **`i18n/`**: `es.ts`/`en.ts` sobre el tipo `Dict`, servidos por un servicio
  con signals y sin *wiring* de build. El idioma vive en `gm.lang` (por defecto
  `es`); una clave faltante cae al inglés y después a la clave misma, así que
  nada queda en blanco. Las vistas se traducen de a poco: un texto sin traducir
  conserva su literal.

---

## 4. Flujos de datos

### 4.1 Biblioteca local: del disco a la fila

```text
carpetas (config.local_folders)
   │  scan_all_with_progress  (library.rs)
   │   · arranque → quick_check: ¿mismas carpetas, mismos mtime_ns? → Unchanged, no hay recorrido
   │   · manual   → ScanMode::Full: recorre siempre
   ▼
lofty (etiquetas) + nombre de archivo de respaldo → LocalTrack
   ▼
library.db (SQLite)  upsert por mtime/size · dirs/roots para el chequeo rápido
   ▼
library_page(PageQuery)  filtro + orden + grupo en SQL, una página por vez
   ▼
api/local.ts → page-merge.ts → tabla / bloques  (la lista se completa al scrollear)
```

El evento `scan-finished` marca el final del escaneo y `library-changed` avisa
que el catálogo cambió, para que las vistas se refresquen sin recargar la app.
El avance en vivo, en cambio, la ventana lo **sondea** con `scan_progress`:
`scan-finished` se emite pero hoy nadie lo escucha (ver §6).

**Reglas que este flujo impone:** un escaneo de arranque **nunca** poda (una
unidad desmontada no puede borrar sus filas), la poda sólo ocurre desde un
recorrido completo cuyas carpetas registradas siguen en sus dispositivos, y un
archivo borrado con la app cerrada sigue listado hasta el próximo escaneo manual
(o el que fuerza el watcher). El precio está aceptado y documentado en
[DB-MIGRATIONS.md](DB-MIGRATIONS.md).

### 4.2 Navidrome: del servidor a la vista

```text
config.json (server_url, user, password)
   ▼  md5(password + salt) → u, t, s, v=1.16.1, c=g-music, f=json
subsonic/mod.rs  → getArtists · getArtist · getAlbum · getAlbumList2 · search3
   ▼
subsonic/dto.rs  → DTO con serde rename (wire e IPC comparten los nombres)
   ▼
api/subsonic.ts  → views/library · views/artist · views/album
```

Diferencias con el flujo local que hay que tener presentes: el servidor pagina y
ordena del lado suyo (la vista no tiene un SQLite local que consultar), los ids
son **strings** siempre (nunca coerciones a número), y la portada y el audio son
URLs firmadas que se piden con `getCoverArt`/`stream`.

### 4.3 Reproducción: cuatro entradas, un motor

| Origen | Comando | Lo que llega al motor |
|---|---|---|
| Archivo local | `play_local_track` | una ruta; se decodifica del disco |
| Servidor | `play_song` | URL firmada de `stream` (con `format` si se pidió transcodificar) |
| Radio / Audius / SoundCloud | `play_radio` | una URL http(s); el cuerpo se decodifica a medida que llega |
| Podcast | `play_podcast` | URL del episodio, con reanudación por progreso |

Todos terminan en el mismo `Player`: sink (o dos, si hay crossfade), EQ,
volumen y la misma línea de eventos hacia la ventana.

**Streaming vs bufferizado** (`player/decode.rs`): el caso normal es **streamear
el cuerpo HTTP directo al decodificador**, sin buffer completo. Los contenedores
que necesitan acceso aleatorio (MP4 crudo) caen solos a una descarga bufferizada
(`decode_buffered`) y ahí el seek es en memoria. En un stream, un seek reabre la
petición con `timeOffset` de Subsonic: hay un hueco corto y la posición sigue
siendo absoluta. **Limitación conocida:** un corte de conexión a mitad de tema
termina el tema ahí; no hay buffer completo del que reintentar. Está en las
limitaciones del [README](../README.md) y no se "arregla" con un buffer
completo sin decidir antes el costo en memoria.

### 4.4 Ciclo de vida de una reproducción

```text
invoke(play_*) ─► Player: sink + source (decode) + prefetch 800 ms
                        │
                        ├─► player-position  (~4 Hz)  ─► barra de progreso / forma de onda
                        ├─► player-paused             ─► estado del botón
                        ├─► player-finished           ─► PlayerService avanza la cola
                        └─► player-error              ─► PlayerService.lastError (barra)
```

El avance de cola lo decide **la ventana**, no Rust: `PlayerService` escucha
`player-finished` y vuelve a invocar el comando del modo activo. Eso es lo que
permite que el mismo evento sirva para local, servidor, radio y podcasts, y por
lo que Auto-DJ, shuffle y repeat viven en un solo lugar.

---

## 5. Pipeline de decodificación

| Formato / origen | Camino | Módulo |
|---|---|---|
| mp3, flac, wav, ogg/oga, m4a/m4b/aac, aiff/alac, caf, mka | `symphonia` vía `rodio::Decoder` | `player/decode.rs` |
| `.opus` (Ogg Opus) | decodificador nativo `opus-pure` (paquetes decodificados en proceso) | `opus_source.rs` |
| wma, ape, ofr, tta, spx, mpc | transcodificación a **WAV temporal** con el `ffmpeg` del sistema; se borra al terminar o al reemplazar el tema | `player/decode.rs` (`transcode_to_wav`) |
| HLS (`.m3u8`, SoundCloud) | mismo fallback ffmpeg; es reproducción completa, no preview | `player/decode.rs` (`is_hls`) |
| Stream HTTP (servidor, radio, Audius) | cuerpo HTTP directo al decodificador; bufferizado sólo si el contenedor pide acceso aleatorio | `player/decode.rs` |

Sin `ffmpeg` en PATH el error nombra el binario
(`transcoder 'ffmpeg' not found in PATH — install it to play this format`):
la causa real, no un "no se pudo reproducir".

### Las reglas de rodio 0.21 que dieron forma al diseño

Cuatro cosas de la librería que no se redescubren sin pelear. Cada una ya está
resuelta en el código; cambiarlas **rompe la reproducción**, no el estilo.

| Regla | Por qué | Dónde |
|---|---|---|
| `Sink::clear()` termina en `pause()` | después de limpiar hay que re-armar con `play()` | `reset_sink()`, `player/mod.rs:2223` |
| `Decoder::builder()` necesita `.with_seekable(true)` **y** `.with_byte_len(len)` | los defaults son "streaming"; el sniffer de MP4/M4A sin eso falla | `player/mod.rs:1474-1475` |
| `Sink` no es `Clone` | se comparte como `Arc<Sink>` | `player/mod.rs:747` |
| La salida se abre con `OutputStreamBuilder::open_default_stream()`; los sinks con `Sink::connect_new(stream.mixer())`, y el `OutputStream` vive al lado | soltar el stream cierra el dispositivo | `player/mod.rs:714` |

---

## 6. Diseño por eventos

La app es **unidireccional en los eventos**: Rust emite, la ventana escucha y
decide. Ningún comando de Rust toca la cola, el modo ni Auto-DJ; y ningún evento
transporta la orden de "hacer esto", salvo `mpris-request`, que es justamente el
pedido de un tercero que la ventana traduce a sus propios métodos.

Los 13 eventos, con quién los emite y quién los escucha hoy:

| Evento | Emisor | Consumidor en la ventana |
|---|---|---|
| `player-position` | `commands/{mod,local,server,settings}.rs` | `api/player.ts` |
| `player-finished` | idem | `api/player.ts` (avanza la cola) |
| `player-error` | idem | `api/player.ts` (`lastError`) |
| `player-paused` | `lib.rs:193` | `api/player.ts` |
| `player-output-lost` | `commands/mod.rs:180` | `api/player.ts` (cadena de reanudación) |
| `deck-state` | `commands/mod.rs:212` | `api/decks.ts` |
| `scan-finished` | `commands/local.rs:281,317` | *(sin consumidor: el avance se sondea con `scan_progress`)* |
| `library-changed` | `commands/local.rs:1259` | `api/local-library.ts`, `views/shell/status-bar.component.ts` |
| `cdrip-progress` | `commands/local.rs:1347` | `api/cdrip.ts` |
| `cdrip-done` | `commands/local.rs:1358` | `api/cdrip.ts` |
| `mpris-request` | `mpris.rs` (constante `REQUEST_EVENT`) | `api/player.ts` |
| `update-progress` | `commands/settings.rs` (constante `updates::PROGRESS_EVENT`) | `api/updates.ts` |
| `update-installed` | `commands/settings.rs` (constante `updates::INSTALLED_EVENT`) | `api/updates.ts` |

Tres de esos nombres **no** aparecen como literal en una llamada a `emit`: viven
como constantes (`updates.rs:196-197`, `mpris.rs:58`). Un `grep` que sólo busque
literales encuentra 10 de los 13.

**La cadena de reanudación** merece nombrarse porque es el caso más delicado:
cuando el dispositivo de salida muere, el motor no puede seguir; emite
`player-output-lost` con el tema y la posición (`OutputLost`), y la ventana
decide reabrir y reanudar. El motor no reintenta solo, y no hay bucle: una
ráfaga de errores no relanza el tema dos veces.

El catálogo con el payload real de cada evento y su comando de regeneración es
[EVENTS.md](EVENTS.md), que es la referencia: esta tabla es el resumen.

---

## 7. MPRIS y la bandeja

`mpris.rs` publica `org.mpris.MediaPlayer2.gmusic` en el bus de sesión desde su
propio hilo con un runtime `tokio` de un solo hilo (`spawn`, `:852`).

- **Lectura (lo que hace el módulo):** muestrea el motor cada **500 ms** y emite
  `PropertiesChanged` sólo cuando una propiedad muestreada cambió respecto de la
  muestra anterior. No hay gancho en el hilo de audio: ese callback pagaría un
  lock por buffer por un valor que el escritorio lee dos veces por segundo.
- **Escritura (lo que no hace):** `Play`, `Pause`, `Stop`, `Next`, `Previous`,
  `Seek`, `SetPosition`, `Volume`, `Shuffle` y `LoopStatus` **no** se ejecutan
  acá. Emiten `mpris-request` con el payload congelado de la spec del módulo, y
  `PlayerService` es el único dueño de la cola, del modo local/servidor y de
  Auto-DJ. Reproducir esa lógica en Rust sería un segundo dueño de la
  reproducción. Las teclas multimedia del escritorio llegan por el mismo camino.
- **Degradación silenciosa:** sin bus de sesión, o con el nombre ya tomado por
  otra instancia, el servicio simplemente no está. Una línea de log acotada, sin
  reintentos, y la app intacta. **No se roba el nombre** a otra instancia: un
  `gmusic` viejo que todavía lo tiene deja a esta instancia sin servicio de
  escritorio hasta que se cierre.
- **La bandeja es independiente y también opcional.** `lib.rs` sondea la
  librería de bandeja antes de construirla y la envuelve en `isolate_tray`, así
  que una sesión sin bandeja (o sin `libayatana-appindicator3`) arranca igual,
  con un mensaje que dice qué falta.

---

## 8. Qué leer después

| Si vas a… | Leé |
|---|---|
| Correr el proyecto en una máquina nueva | [SETUP.md](SETUP.md) |
| Empaquetar, generar el AppImage o el rpm | [BUILD.md](BUILD.md) |
| Tocar el renderer o diagnosticar "va trabado" / pantalla en blanco | [RENDERING.md](RENDERING.md) |
| Cambiar el esquema de `library.db` | [DB-MIGRATIONS.md](DB-MIGRATIONS.md) |
| Usar la app, no programarla | [USER-GUIDE.md](USER-GUIDE.md) |
| Ver qué falta como producto | [PENDING.md](PENDING.md), [ROADMAP.md](ROADMAP.md) |
| Trabajar con un agente en este repo | este documento más [CONTRIBUTING.md](CONTRIBUTING.md) |

---

## Cómo se verificó este documento

Cada lista y cada número de arriba se contrastó contra el árbol en el commit en
que se escribió. Los comandos, para poder repetirlo:

```bash
# 1. Los módulos que se listan existen (Rust y Angular)
ls src-tauri/src src-tauri/src/player src-tauri/src/subsonic \
   src-tauri/src/commands src/app src/app/api src/app/ui src/app/views
grep -n '^pub mod\|^mod ' src-tauri/src/lib.rs      # declaración de cada módulo

# 2. El reparto de comandos por archivo (total 153)
for f in src-tauri/src/commands/*.rs; do
  printf "%s %s\n" "$f" "$(grep -c '^#\[tauri::command\]' "$f")"
done
# local.rs 59 · mod.rs 26 · settings.rs 48 · server.rs 16 · radio.rs 4
# Ojo: `grep -c 'tauri::command'` (sin ancla) da 60 en local.rs porque cuenta
# también un comentario en la línea 133. La forma honesta es la de arriba.

# 3. Nombres registrados: 155, de los cuales 153 son comandos
grep -oE 'commands::[a-z0-9_]+' src-tauri/src/lib.rs | sort -u | wc -l
# la diferencia son install_deck_events e install_output_events (instaladores)

# 4. Los 13 eventos (10 literales + 3 constantes)
grep -rhoE 'emit(_to)?\(\s*"[a-z0-9-]+"' src-tauri/src | sort -u
grep -rn '_EVENT *[:=] *"' src-tauri/src

# 5. Las 13 entradas de backup (y las dos que quedan fuera a propósito)
sed -n '14,27p' src-tauri/src/backup.rs
```

Lo que se aprende de ese ejercicio, y que conviene que sobreviva a este archivo:
**los conteos en prosa envejecen**. Si al leer esto un número no coincide con el
comando que lo produce, el equivocado es el número — el comando es la verdad.

## Pendiente

- Los documentos hermanos ya existen y son la referencia: [IPC.md](IPC.md) para el
  catálogo de comandos, [EVENTS.md](EVENTS.md) para los eventos con su payload y
  [STORAGE.md](STORAGE.md) para los archivos y las claves `gm.*`. Las tablas de
  arriba se quedan como resumen honesto, con su comando de verificación al lado.
- El mapeo módulo ↔ comando de cada dominio está detallado en
  [IPC.md](IPC.md); acá alcanza con el reparto y el total.