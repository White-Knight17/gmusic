# Almacenamiento — qué archivos escribe G-Music y qué entra en un backup

> Para quien necesita saber **dónde vive un dato**, si es privado, si se puede
> perder y si un backup lo lleva. La respuesta corta: el estado de la app son
> **17 archivos JSON 0600 y una base SQLite** en el directorio de configuración
> (`ratings.json` existe sólo hasta la primera migración), cinco **cachés
> reconstruibles** en el de cache, y **67 claves `gm.*`** que viven en el
> almacén del webview. El backup exporta **14** de los JSON (`ALLOWED`), las
> **estrellas** (campo `ratings`, sección 7) y **nunca** las credenciales.
>
> Lo que **no** está acá: cómo migra el esquema de la base
> ([DB-MIGRATIONS.md](DB-MIGRATIONS.md)) ni qué comando escribe cada archivo
> ([IPC.md](IPC.md)). Cada fila cita su `ruta:línea`.

## Camino rápido

1. Un dato persistente está en **`config/`** o es caché en **`cache/`** (sección 1).
2. Si el archivo es estado del usuario (playlists, stats, estrellas, ajustes),
   mirá la columna **Backup** de la tabla de la sección 2 antes de decir que un
   backup lo salva.
3. Si la clave empieza con `gm.`, es una preferencia del webview: tabla de la
   sección 5.
4. Si lo que se perdió son **estrellas**, las devuelve un backup (restaurar es
   merge, sección 7); un re-escaneo no las reconstruye nunca.

---

## 1. Dónde vive todo

Dos directorios, resueltos por Tauri (`src-tauri/src/lib.rs:272-298`); en un
Linux con XDG por defecto:

| Alias | Ruta | Quién la resuelve |
|---|---|---|
| **`config/`** | `~/.config/io.github.whiteknight17.gmusic/` | `app_config_dir()` (`lib.rs:272-273`); el identificador está también en `renderer.rs:66` porque el modo de pintado se lee **antes** de que Tauri exista |
| **`cache/`** | `~/.cache/io.github.whiteknight17.gmusic/` | `app_cache_dir()` (`lib.rs:277`) |

El estado de los identificadores de bundle anteriores (los de las versiones
2.x/3.x, listados como cadena en `migrate_legacy_state`) se copia **una
vez** al arrancar, y nunca pisa lo que ya existe: `migrate_legacy_state`
(`lib.rs:66-100`). Por eso un `config.json` presente es señal de "ya migró".

---

## 2. Archivos persistentes

Todo lo que la app escribe fuera de las cachés. Los JSON se escriben truncando
el archivo en el lugar (`OpenOptions::truncate` + `write`), no con
`tmp`+`rename`: un corte de energía a mitad de escritura deja el archivo
incompleto, y un JSON ilegible se lee como "estado vacío", no como error
(p. ej. `inbox.rs:18-21`, `bookmarks.rs:47-52`).

| Archivo | Ruta | Formato | 0600 | Quién escribe | Contiene | Backup |
|---|---|---|---|---|---|---|
| `config.json` | `config/` | JSON `ServerConfig` (`config.rs:13-40`) | **sí** (`config.rs:71`) | `config::save_config` | servidor, usuario, **password**, carpetas locales, dispositivo de audio, `audio_native_rate`, `audio_exclusive`, `renderer` | **no** — credencial (excluida a propósito, `backup.rs:1-5`) |
| `servers.json` | `config/` | JSON `{active, profiles[]}` (`profiles.rs:34-39`) | **sí** (`profiles.rs:62`) | `profiles::write` | perfiles guardados, cada uno con **password** (`profiles.rs:13-21`) | **no** — no está en `ALLOWED` y lleva contraseñas |
| `library.db` | `config/` | SQLite, `PRAGMA user_version` = 4, WAL (`library_db.rs:242-260`) | **sí** (`lib.rs:315` → `ratings.rs:146-151`) | `library_db` | `tracks`, `ratings`, `dirs`, `roots` | **no** — la base no está en `ALLOWED` y se reconstruye con un re-escaneo; las ★ que guarda **sí** viajan, en el campo `ratings` del bundle (sección 7) |
| `library.db-wal`, `library.db-shm` | `config/` | sidecars del WAL (`journal_mode=WAL`, `library_db.rs:249`) | heredan del proceso | SQLite | diario del WAL | **no** |
| `playlists.json` | `config/` | JSON `LocalPlaylist[]` (`playlists_local.rs:28-35`) | **sí** (`playlists_local.rs:72`) | `playlists_local` | playlists de dispositivo (id, nombre, modo, pistas) | **sí** |
| `smart_playlists.json` | `config/` | JSON `SmartPlaylist[]` (`playlists_local.rs:246-252`) | **sí** (`playlists_local.rs:305-308`) | `playlists_local::write_smart` | smart playlists (reglas, orden) | **sí** |
| `ratings.json` | `config/` | JSON `{ratings:{ruta:★}}` (formato legacy, `ratings.rs:182-184`) | **sí** | `ratings` (sólo la migración) | **ya no es el almacén de estrellas**: al primer arranque se importa y se renombra a `ratings.json.migrated` (`lib.rs:315-316`, `ratings.rs:177`) | **sí** su nombre está en `ALLOWED`, pero en una instalación ya migrada el archivo no existe: el bundle lo salta (`backup.rs:54-72`) |
| `eq.json` | `config/` | JSON `EqSettings {enabled, preamp_db, gains_db}` (`eq.rs:25-31`) | **sí** (`eq.rs:316`) | `eq::save_settings` | ecualizador de 10 bandas | **sí** |
| `podcasts.json` | `config/` | JSON `PodcastFeed[]` (`podcasts.rs:8-12`) | **sí** (`podcasts.rs:176`) | `podcasts::write_json` | feeds RSS suscritos | **sí** |
| `podcast_progress.json` | `config/` | JSON `{url: segundos}` (`podcasts.rs:186-191`) | **sí** | `podcasts::save_progress` | posición de reanudación por episodio | **sí** |
| `podcast_cache.json` | `config/` | JSON `{url: ruta local}` (`podcasts.rs:207-218`) | **sí** | `podcasts::record_cached` | mapa episodio → archivo descargado en `cache/podcasts` | **sí** |
| `inbox.json` | `config/` | JSON `{processed:[ruta]}` (`inbox.rs:13-16`) | **sí** (`inbox.rs:34`) | `inbox::write` | rutas marcadas como procesadas | **sí** |
| `bookmarks.json` | `config/` | JSON `{bookmarks:[Bookmark]}` (`bookmarks.rs:24-28`) | **sí** (`bookmarks.rs:120`) | `bookmarks::write` | posiciones guardadas (id, ruta, título, artista, ms, nota, fecha) | **sí** |
| `stats.json` | `config/` | JSON `{tracks:{ruta:TrackStat}, recent[]}` (`stats.rs:31-36`) | **sí** (`stats.rs:132`) | `stats::write` | historial de reproducción | **sí** |
| `skips.json` | `config/` | JSON `{skips:{ruta: veces}}` (`skips.rs:13-16`) | **sí** (`skips.rs:56`) | `skips::write` | contador manual de saltos | **sí** |
| `favorites.json` | `config/` | JSON `{favorites:[ruta,…]}` ordenado (`favorites.rs:23-26`) | **sí** (`favorites.rs:73`) | `favorites::write` | el ♥ local (funciona sin servidor; nunca en tags ni en `library.db`) | **sí** |
| `radio_favorites.json` | `config/` | JSON `{stations:[Favorite]}` (`radio_browser.rs:38-42`) | **sí** (`radio_browser.rs:243`) | `radio_browser::write_favorites` | radios favoritas (funciona sin servidor) | **sí** |
| `organize_last.json` | `config/` | JSON `MoveOp[]` (`organize.rs:10-13`) | **sí** (`organize.rs:230`) | `organize::save_last_plan` | último plan aplicado, para "Deshacer" tras reiniciar | **sí** |
| `soundcloud.json` | `config/` | JSON `{client_id}` (`soundcloud.rs:61-63`) | **sí** (`soundcloud.rs:69`) | `soundcloud::save_client_id` | client id de SoundCloud | **no** — credencial (excluida a propósito, `backup.rs:1-5`) |
| bundle de backup | destino que el usuario elija (nombre sugerido `g-music-backup.json`, `settings-view.component.ts:257`) | JSON `Bundle {version, created_at, files, settings, ratings}` (`backup.rs:31-44`) | **no** (`std::fs::write` sin modo, `backup.rs:74-81`) | `backup::write_bundle` | los 14 JSON de `ALLOWED` + las claves `gm.*` del webview + las ★ de la tabla `ratings` | es el backup |

Las **`gm.*`** no están en esta tabla porque no viven en un archivo que este
proyecto escriba: están en el almacén del webview (WebKitGTK), y por eso el
backup las exporta **por la API del webview** y no leyendo un archivo
(`settings-view.component.ts:240-249`). Ver sección 5.

---

## 3. `ALLOWED`: qué entra en el backup

Las 14 entradas de `src-tauri/src/backup.rs:14-28`:

```text
playlists.json  smart_playlists.json  ratings.json  eq.json
podcasts.json   podcast_progress.json podcast_cache.json  inbox.json
bookmarks.json  stats.json  skips.json  favorites.json
radio_favorites.json  organize_last.json
```

Lo que queda fuera, con el motivo **desde el código**, no desde la intuición:

| Archivo | Motivo |
|---|---|
| `config.json` | Contiene la password del servidor. El doc del módulo lo dice explícitamente (`backup.rs:1-5`) y la prueba de ida lo fija (`backup.rs:123-153`) |
| `soundcloud.json` | Contiene el client id. Misma exclusión declarada (`backup.rs:1-5`) |
| `servers.json` | **No está en la lista**. Además lleva la password de cada perfil (`profiles.rs:13-21`), así que incluirlo rompería la regla de credenciales |
| `library.db` (+ `-wal`/`-shm`) | **No está en la lista**: el bundle es JSON y la base es SQLite, y lo reconstruible lo rehace un escaneo. Lo que no se reconstruye —las ★— no queda fuera: viaja en el campo `ratings` del bundle (sección 7) |
| el propio bundle | Es la salida, no una entrada: se escribe sin 0600 porque ya excluye credenciales (`backup.rs:69-76`) |

---

## 4. Cachés (no son dato: se regeneran)

Todo bajo `cache/`. Ninguna entra al backup y ninguna es 0600: son archivos
públicos de la app en el directorio de cache del usuario.

| Ruta | Qué guarda | Qué la regenera |
|---|---|---|
| `cache/lyrics/<fnv1a>.lrc` o `.txt` | letra de una pista ya buscada en LRCLIB; `.lrc` conserva los tiempos (`lyrics.rs:110-135`, escritura `lyrics.rs:194-198`) | otra búsqueda del usuario para esa pista (la clave es artista+título+álbum+duración) |
| `cache/covers/<fnv1a>.img` | portada de un álbum ya bajada de Cover Art Archive (`covers.rs:20-28`) | otra búsqueda online de portada (`covers::fetch`, `covers.rs:47`) |
| `cache/covers/thumbs/<hash>-<tamaño>.<ext>` | miniatura JPEG/PNG de una imagen embebida, una por (imagen, tamaño) (`library.rs:1626-1640`) | la próxima pintura que la pida; además el arranque barre lo que tenga más de 30 días (`library.rs:1663`, `lib.rs:302-310`) |
| `cache/covers/cdrip/` | portada usada al ripear un CD (`commands/local.rs:1324`) | el próximo rip que la necesite |
| `cache/podcasts/<fnv1a>.<ext>` | episodio descargado para escuchar offline (`commands/local.rs:874-902`) | la próxima descarga; el mapa vive en `podcast_cache.json`, que sí es dato |

**No hay caché de waveform en disco.** `track_waveform` decodifica el archivo
bajo demanda y devuelve los picos normalizados en memoria
(`commands/mod.rs:300-320`); si el formato no se decodifica, la UI pinta su
barra plana y no queda archivo alguno.

---

## 5. Preferencias del webview: las 67 claves `gm.*`

Se generan así (el conteo de hoy: **67**):

```bash
grep -rhoE "'gm\.[A-Za-z0-9_.-]+'|\"gm\.[A-Za-z0-9_.-]+\"" src/app | sort -u
```

Todas son cadenas; los números y los booleanos se guardan como `String` y se
parsean con clamp al leer. "Dónde" es el primer sitio que la lee o la escribe.

| Clave | Dónde | Qué guarda |
|---|---|---|
| `gm.artSize` | `views/local/local-view.component.ts:1324` | tamaño del arte en la tabla: `small`/`medium`/`large` (default `medium`) |
| `gm.atDisplay` | `views/library/library-view.component.ts:67` | Navidrome "Album and Tracks": `covers`/`blocks` (default `blocks`) |
| `gm.autoCovers` | `views/local/local-view.component.ts:237` | búsqueda automática de portadas; `'0'` la apaga |
| `gm.autoDj` | `api/playback-settings.ts:59` | Auto-DJ activo (`'1'`) |
| `gm.autoDjInitial` | `api/playback-settings.ts:67` | pistas que el Auto-DJ carga de entrada (1..100, default 15) |
| `gm.autoDjMaint` | `api/playback-settings.ts:68` | pistas que el Auto-DJ mantiene por delante (0..50, default 5); la señal se llama `autoDjMaintain` |
| `gm.autoDjMix` | `api/playback-settings.ts:66` | mezcla de artista: `-100` artista distinto, `+100` el mismo |
| `gm.autoDjSel` | `api/playback-settings.ts:63` | criterio: `random-track`/`random-album`/`random-artist` |
| `gm.autoDjSep` | `api/playback-settings.ts:61` | separación antes de repetir el mismo artista (0..20, default 0) |
| `gm.browser` | `views/local/local-view.component.ts:909` | panel navegador (rail de artistas) visible |
| `gm.col.art` | `views/local/local-view.component.ts:2282` | columna de arte visible |
| `gm.col.file` | `views/local/local-view.component.ts:2279` | columna de nombre de archivo visible |
| `gm.colFilters` | `views/local/local-view.component.ts:1236` | fila de filtros por columna visible |
| `gm.colFilters.v` | `views/local/local-view.component.ts:1343` | valores de esos filtros (JSON columna→texto) |
| `gm.col.genre` | `views/local/local-view.component.ts:2281` | columna de género visible |
| `gm.col.year` | `views/local/local-view.component.ts:2280` | columna de año visible |
| `gm.compact` | `app.component.ts:451` | ventana en modo compacto |
| `gm.compact.prev` | `app.component.ts:490` | tamaño de ventana previo al modo compacto (JSON `{w,h}`) |
| `gm.coverClick` | `views/local/local-view.component.ts:1153` | qué hace el clic en una portada: `mark`/`play` |
| `gm.coverSort` | `views/local/local-view.component.ts:1163` | orden de la rejilla de portadas: `album`/`artist`/`year` |
| `gm.crossfade` | `api/playback-settings.ts:46` | segundos de crossfade (0..12, default 0) |
| `gm.density` | `views/local/local-view.component.ts:1234` | densidad de la lista: `compact`/`comfortable` |
| `gm.djDeckA` | `views/dj/dj-view.component.ts:97` | lista guardada del plato A (JSON de filas) |
| `gm.djDeckB` | `views/dj/dj-view.component.ts:97` | lista guardada del plato B |
| `gm.djPilot` | `api/dj-pilot.ts:26` | piloto automático de transiciones del DJ |
| `gm.djTransition` | `views/dj/dj-view.component.ts:36` | segundos de transición del piloto (1..20, default 6) |
| `gm.dock` | `app.component.ts:102` | posición del dock derecho: `right`/`left`/`hidden` |
| `gm.eqAuto` | `api/eq-auto.ts:43` | ecualizador automático por género |
| `gm.eqPreset` | `views/settings/settings-view.component.ts:346` | nombre del preset de EQ elegido (`''` = ninguno) |
| `gm.exclusive` | `api/playback-settings.ts:22` | espejo del modo exclusivo (bit-perfect); la verdad está en `config.json` |
| `gm.filter` | `ui/tab-state.ts:33` | **legado**: filtro global único, sólo se lee para migrarlo a `gm.tabFilters` |
| `gm.genreGroups` | `api/tag-hierarchy.ts:11` | jerarquía de géneros padre→hijos (JSON) |
| `gm.groupBy` | `views/local/local-view.component.ts:2301` | agrupación: `none`/`artist`/`album`/`genre`/`letter` |
| `gm.hotkeys` | `ui/hotkeys.ts:85` | combinaciones reasignadas |
| `gm.internetSource` | `views/internet/internet-view.component.ts:39` | fuente de Internet: `audius`/`soundcloud` |
| `gm.lang` | `i18n/i18n.service.ts:18` | idioma: `es`/`en` |
| `gm.lastTab` | `app.component.ts:28` | pestaña activa al cerrar |
| `gm.libraryMode` | `views/library/library-view.component.ts:62` | vista de la biblioteca Navidrome: `covers`/`artists` |
| `gm.musicFolder` | `views/library/library-view.component.ts:99` | carpeta/colección del servidor elegida |
| `gm.openTabs` | `app.component.ts:347` | pestañas abiertas (JSON de identidades) |
| `gm.organizeTemplate` | `views/settings/settings-view.component.ts:856` | plantilla de "Organizar archivos" |
| `gm.prefsSection` | `views/settings/settings-view.component.ts:106` | categoría de Preferencias abierta |
| `gm.queueNumbering` | `views/shell/queue-panel.component.ts:185` | numeración de la cola: `absolute`/`relative` |
| `gm.queueState` | `api/queue.ts:112` | cola persistida `{queue,index,mode,artist,order}` (`api/queue.ts:114-120`) |
| `gm.repeat` | `api/playback-settings.ts:39` | modo de repetición: `off`/`all`/`one` |
| `gm.rgMode` | `api/playback-settings.ts:43` | ReplayGain: por pista o por álbum |
| `gm.rgPreamp` | `api/playback-settings.ts:44` | preamplificador de ReplayGain en dB |
| `gm.rightTab` | `views/shell/queue-panel.component.ts:50` | pestaña del panel derecho (cola, info, letra, portada) |
| `gm.scrobbling` | `api/player.ts:558` | scrobbling al servidor; `'0'` lo apaga |
| `gm.shuffle` | `api/playback-settings.ts:37` | aleatorio activo |
| `gm.shutdownMinutes` | `api/playback-settings.ts:78` | minutos del apagado automático (0..600) |
| `gm.shutdownMode` | `api/playback-settings.ts:76` | apagado automático: `off`/`stop`/`quit` |
| `gm.skipAfter` | `api/playback-settings.ts:72` | saltos tras los que aplica la regla de skip (0..20) |
| `gm.skipShort` | `api/playback-settings.ts:71` | segundos bajo los que cuenta como salto (0..600) |
| `gm.sortAsc` | `views/local/local-view.component.ts:2276` | orden ascendente de la tabla |
| `gm.sortKey` | `views/local/local-view.component.ts:2274` | columna de orden de la tabla |
| `gm.syncTemplate` | `api/sync-settings.ts:8` | plantilla de sincronización a dispositivo |
| `gm.tabFilters` | `ui/tab-state.ts:25` | filtro por pestaña (JSON pestaña→texto) |
| `gm.tagHidden` | `api/tag-fields.ts:97` | campos ocultos del diálogo de etiquetas (JSON) |
| `gm.theme` | `theme/theme.service.ts:38` | id del tema activo |
| `gm.topRatedStars` | `api/playback-settings.ts:85` | umbral ★ del panel "Mejor valorados" (1..5) |
| `gm.updateCheck` | `api/updates.ts:61` | consultar si hay versión nueva al arrancar |
| `gm.viewMode` | `views/local/local-view.component.ts:1082` | modo de la vista local (`covers` migra a `gm.atDisplay`, línea 1088) |
| `gm.views` | `views/local/local-view.component.ts:410` | vistas locales guardadas (`SavedView[]`, `local-view.component.ts:161-176`) |
| `gm.volume` | `api/playback-settings.ts:34` | volumen 0..1 (en exclusivo el motor lo fija en 1.0, `playback-settings.ts:88-95`) |
| `gm.waveBar` | `api/playback-settings.ts:53` | barra de progreso con waveform de la pista |
| `gm.whatsNewSeen` | `api/whats-new.ts:8` | última versión cuyas novedades se aceptaron |

---

## 6. Migración del prefijo legacy `mbb.` → `gm.`

`src/app/api/storage-migration.ts` hace la traducción **una sola vez** y se
llama antes de que ningún servicio lea preferencias (`src/main.ts:9-10`, con el
comentario "Must run before any service reads its preferences"):

- Recorre `localStorage`, copia cada `mbb.*` a `gm.*` y **borra** la clave vieja
  (`storage-migration.ts:16-36`).
- **Un valor `gm.` ya presente gana**: no se pisa (`storage-migration.ts:26-29`
  y el doc del módulo, líneas 8-9). Así una instalación que ya corrió 2.0 no
  retrocede.
- `modernKey` (`storage-migration.ts:38-40`) traduce la misma clave al aplicar
  un bundle de backup viejo (`settings-view.component.ts:305-307`).

**Nota sobre `AGENTS.md`**: la mención a `mbb.queueNumbering` describe la clave
**anterior** a esta migración. La clave que el código lee hoy es
`gm.queueNumbering` (`views/shell/queue-panel.component.ts:185`).

---

## 7. Contrato de backup y restauración

**Qué arma un backup** (`commands/settings.rs:61-79`): un `Bundle` con
`version`, `created_at`, los 14 archivos de `ALLOWED` que existan (leídos y
re-serializados como JSON, `backup.rs:54-64`), el mapa `settings` con **todas**
las claves `gm.*` que el webview tenga en ese momento
(`settings-view.component.ts:240-249`) y el mapa `ratings` (ruta absoluta → ★)
que el comando lee de la tabla `ratings` de `library.db` con `ratings::load`
(`commands/settings.rs:76`, `ratings.rs:45-56`). Los archivos ausentes se
saltan sin error: un backup sin podcasts no es un backup fallido.

**Qué hace una restauración** (`commands/settings.rs:88-100`): escribe sólo los
nombres que están en `ALLOWED` — un bundle manipulado no puede colar otro
archivo (`backup.rs:96-99`) — siempre con modo 0600 (`backup.rs:100-112`),
aplica después las estrellas y devuelve el mapa de `settings` para que el
frontend lo aplique con `modernKey` (`settings-view.component.ts:302-309`) más
la **cantidad de ★ aplicadas** (tercer elemento de la tupla). No borra nada que
no esté en el bundle.

**Las estrellas vuelven como merge, nunca como reemplazo**
(`ratings::merge_from_bundle`, `ratings.rs:92-126`): una transacción, un upsert
por entrada y **el mismo `INSERT … ON CONFLICT` que usa `set_rating`**
(`ratings.rs:63-71`: la sentencia vive en un solo lugar). De ahí salen las tres
reglas:

- Una ★ que no está en el bundle **sobrevive**: es una que el usuario puso
  después del backup, y restaurar no la toca.
- Una ★ que está en los dos lados toma el **valor del bundle**.
- Restaurar **nunca borra**: el backup sólo exporta `stars > 0`, así que un `0`
  editado a mano en el JSON es una entrada inválida, no un borrado.

Las entradas inválidas (★ fuera de `1..=5`, ruta vacía o en blanco) se saltean y
se cuentan en una línea de `stderr` (`ratings.rs:120-123`); no abortan el
restore.

**Un bundle anterior sigue abriendo** (S6): el campo `ratings` es
`#[serde(default)]` (`backup.rs:42-43`), así que un backup viejo no trae
estrellas — se restaura igual y no toca la base, porque `merge_from_bundle` no
abre nada con el mapa vacío (`ratings.rs:102-104`) — y uno nuevo se restaura en
una app anterior, que ignora el campo. La `version` del bundle sigue siendo
**1**.

**Qué no vuelve nunca.** Las ★ viven en la tabla `ratings` de `library.db`
(`library_db.rs:120-123`) y [DB-MIGRATIONS.md](DB-MIGRATIONS.md) lo dice sin
rodeos: son el único dato que **ningún re-escaneo reconstruye**. Lo que sigue
fuera de un backup, dicho entero:

- La **base en sí** (`library.db` y sus sidecars) no entra al bundle: el bundle
  es JSON y la base SQLite, y lo reconstruible lo rehace un escaneo (los
  `tracks` y las claves `sort_*` se releen de los archivos). Lo único que la
  base guardaba y no se reconstruye —las ★— viaja en el campo `ratings`.
- Restaurar es merge, así que un bundle **tampoco puede quitar** una ★: para
  descalificar un tema está la ★ de la app, no un backup.
- `ratings.json` sí está en `ALLOWED`, pero es el formato **anterior**: en una
  instalación ya migrada el archivo se llama `ratings.json.migrated` y el bundle
  lo salta. Las ★ de hoy no viajan por ahí.
- El respaldo **automático** antes de una migración breaking sigue pendiente: el
  procedimiento manual está en [DB-MIGRATIONS.md](DB-MIGRATIONS.md) ("Antes de
  una migración breaking", puntos 1-2: copiar la base y volcar las estrellas a
  JSON 0600).

---

## 8. Cómo verificar lo de arriba

```bash
# 1. Las 67 claves gm.* (la tabla de la sección 5 tiene una fila por clave)
grep -rhoE "'gm\.[A-Za-z0-9_.-]+'|\"gm\.[A-Za-z0-9_.-]+\"" src/app | sort -u | wc -l

# 2. ALLOWED: 14 entradas, y la columna Backup de la sección 2 coincide
sed -n '14,27p' src-tauri/src/backup.rs

# 3. Cada JSON de la tabla es 0600: un `0o600` por escritor
grep -rn "mode(0o600)" src-tauri/src --include=*.rs

# 4. Los directorios base
grep -n "app_config_dir()\|app_cache_dir()" src-tauri/src/lib.rs

# 5. La migración del prefijo
grep -n "LEGACY_PREFIX\|modernKey" src/app/api/storage-migration.ts

# 6. Las ★ viajan en el bundle y se fusionan (sección 7)
grep -n "pub ratings\|fn merge_from_bundle" src-tauri/src/backup.rs src-tauri/src/ratings.rs
```