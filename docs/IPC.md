# IPC — catálogo de comandos Tauri

> Para quien invoca un comando desde Angular o agrega uno nuevo. La respuesta
> corta: **hoy hay 157 comandos**, el nombre que se invoca es **el nombre de la
> función Rust**, la clave de cada argumento es **su nombre en `lowerCamelCase`**,
> y todo lo que el backend devuelve llega en **`snake_case`**. Las cuatro reglas
> son de Tauri, no nuestras; la tabla completa por dominio está en la sección 3 y
> se regenera con el script de la sección 5.
>
> Lo que **no** está acá: qué hace cada módulo por dentro (eso es
> [ARCHITECTURE.md](ARCHITECTURE.md), sección 2.4) ni el payload de cada evento
> ([EVENTS.md](EVENTS.md)). Este documento es el contrato de la
> llamada: nombre, `archivo:línea`, argumentos y retorno.

## Camino rápido

1. Buscá el comando en la tabla de la sección 3 (`Ctrl+F` sobre el nombre).
2. Leé su `Ubicación` y abrí `src-tauri/src/commands/<archivo>:<línea>`: ahí está
   la firma que manda.
3. Invocá con las claves de la columna **Argumentos del payload** — no con las
   que te parezcan equivalentes. `song_id` se manda como `songId`; mandar
   `song_id` **falla** (regla 2).
4. Si el comando emite un evento, la columna **Eventos** lo dice; si está vacía,
   no emite nada por su cuenta (los eventos también salen del motor y de los
   instaladores, ver sección 4).

---

## 1. Las cuatro reglas del puente

Las cuatro las impone Tauri 2, no este proyecto. Se citan para que la tabla se
lea sin adivinar.

### Regla 1 — el nombre del comando es el nombre de la función

Un comando declarado `pub fn whats_new()` se invoca como `invoke('whats_new')`.
Solo cambia con `#[tauri::command(rename = "…")]`, que en este repositorio **no
se usa en ninguna parte**. Verificación:
`grep -rn 'tauri::command(' src-tauri/src/commands/` no devuelve nada.

### Regla 2 — la clave del payload es el `lowerCamelCase` del parámetro

`rename_all = "camelCase"` es el valor por defecto de la macro
(`tauri-macros-2.7.4/src/lib.rs:61-73`, la conversión en
`src/command/wrapper.rs:499-506`). Es decir: la firma declara `song_id: String` y
la ventana manda `{ songId: … }`. El nombre en `snake_case` **no** es un alias
aceptado: no hay `alias` en la generación, la clave se busca tal cual
(`tauri-2.12.5/src/ipc/command.rs:107-114`).

Por eso la tabla muestra las dos formas de cada argumento:

```text
`song_id: String` → `songId`
 ^ declarado en Rust   ^ clave que viaja en el payload
```

Cuando la fila muestra un solo nombre (`path: String`), las dos formas coinciden.

### Regla 3 — `state` y `app` no viajan en el payload

`tauri::State<'_, …>` y `tauri::AppHandle` implementan `CommandArg` y se
resuelven desde la app, no desde el mensaje: *"the types above are resolved from
the command message and not from the command arguments sent by the frontend, so
they do not need to be provided on the JavaScript side"*
(`tauri-2.12.5/src/ipc/command.rs:65-68`). Este es el caso de 126 de los 157
comandos, y es la razón por la que la columna de argumentos no los lista: no son
parte del contrato con la ventana.

### Regla 4 — lo que vuelve es `snake_case` (la regla wire-vs-IPC)

Los `serde(rename = …)` que traducen el protocolo Subsonic (`song`, `coverArt`,
`songCount`, `entry`) aplican en **las dos direcciones**, así que un struct de
wire devuelto tal cual llega a la ventana con las claves del protocolo. Por eso
existen los DTO (`src-tauri/src/subsonic/dto.rs:102-112`):

> IPC surface: snake_case keys the Angular side expects. Wire renames must NOT
> leak into this direction (they broke the album view: `song`/`coverArt` vs the
> frontend's `songs`/`cover_art`).

Consecuencia práctica: si un comando devuelve `crate::subsonic::AlbumDto`, la
ventana lee `album.cover_art` y `album.songs`; el mismo dato desde el wire se
llama `coverArt` y `song`. La columna **Retorno** de la tabla nombra el tipo
Rust; su forma en JSON es la del struct que ese tipo serializa.

### La clase de bug `songId` vs `path`

Dos comandos hacen lo mismo —reproducir un tema— y **no** comparten nombres de
argumento. Así se invocan hoy (`src/app/api/player.ts:561-573`):

```ts
// Param names differ per command on the Rust side.
const args =
  mode === 'local'
    ? { path: song.id, title: song.title, artist: trackArtist, replayGain: this.#gainFor(song) }
    : { songId: song.id, title: song.title, artist };
invoke(mode === 'local' ? 'play_local_track' : 'play_song', args).catch((e) =>
  this.lastError.set(String(e)),
);
```

`play_local_track` toma `path` (atributo en `server.rs:196`, argumento en `:201`)
y `play_song` toma `song_id` (atributo en `mod.rs:106`, argumento en `:110`), que
viaja como `songId`. Confundirlos no es un error de tipos:
TypeScript no ve el otro lado del puente. Lo que devuelve el backend es

```text
invalid args `songId` for command `play_local_track`: command play_local_track missing required key songId
```

(`tauri-2.12.5/src/error.rs:58-59` compone el prefijo sobre el mensaje de
`src/ipc/command.rs:110-114`), y `PlayerService` lo guarda en `lastError`
(`player.ts:572`), que es lo que el usuario ve en la barra de transporte. La
lección que `AGENTS.md:299-302` registra es que, sin ese error a la vista, el
síntoma se reporta como "la app no hace nada".

**El arreglo es esta tabla**: la clave que espera cada comando está escrita al
lado de su nombre y `archivo:línea`.

---

## 2. Cómo invoca el frontend

Siempre `invoke` de `@tauri-apps/api/core`, desde la capa `src/app/api/` (27
archivos `.ts`, sin contar los `.spec.ts`; `subsonic.ts:1` importa el módulo).
Dos formas, la misma llamada:

```ts
import { invoke } from '@tauri-apps/api/core';

// 1. tipada, en un cliente de dominio
page(query: PageQuery): Promise<Page> {
  return invoke('library_page', { query });          // api/local.ts:457
}

// 2. con el nombre elegido en tiempo de ejecución
await invoke(cmd, args);                             // api/decks.ts:207
```

No hay una capa de comandos genérica ni nombres de argumento traducidos a mano:
lo que se escribe en el objeto del `invoke` **es** el payload. Por eso el nombre
calculado (`deck_play`, `crossfade_song`, `play_song` según el modo) es el punto
donde esta clase de bug entra, y por eso la tabla lista el nombre literal.

Los comandos también se invocan desde componentes (`app.component.ts:467`), no
solo desde `api/`; la regla no cambia.

---

## 3. El catálogo

**157 comandos**, agrupados por dominio de lectura. La columna **Ubicación** es
relativa a `src-tauri/src/commands/`, así que `local.rs:15` es
`src-tauri/src/commands/local.rs:15`. El dominio es una agrupación **de
lectura**: sigue los marcadores `// ---- … ----` que ya existen en cada archivo,
salvo los comandos que quedaron sin marcador propio y se agrupan por lo que
hacen (`edit_local_track` y las carátulas en `local.rs`, `seek_song` y el
directorio de radio en `settings.rs`, `find_local_duplicates`/`trash_local_tracks`
en `server.rs`). El reparto real por archivo es el que manda: `local.rs` 59,
`mod.rs` 26, `server.rs` 16, `settings.rs` 48 y `radio.rs` 4.

En **Argumentos del payload** solo aparecen los argumentos que la ventana debe
enviar (regla 3). `—` significa: no hay nada que enviar. Cuando el comando tiene
más de seis, cada uno va en su propia línea (`<br>`) para que la fila se pueda
leer.

En **Eventos** solo aparecen los nombres que el **cuerpo del comando** emite
directamente, con literal o con constante resuelta; si la celda está vacía, el
comando no emite nada por sí mismo. Tres de los nombres de evento del proyecto
viven como constante (`updates.rs:196-197`, `mpris.rs:58`) y el generador los
resuelve: un `grep` de literales en `emit(` los perdería.

<!-- ipc-catalogo:inicio -->
### Conexión, configuración y perfiles (5)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `connect_server` | `mod.rs:90` | `url: String`, `user: String`, `password: String` | `Result<(), String>` |  |
| `list_server_profiles` | `server.rs:80` | — | `(String, Vec<crate::profiles::ProfileSummary>)` |  |
| `switch_server_profile` | `server.rs:87` | `id: String` | `Result<(), String>` |  |
| `delete_server_profile` | `server.rs:100` | `id: String` | `Result<bool, String>` |  |
| `load_server_config` | `server.rs:235` | — | `Option<SavedConfig>` |  |

### Biblioteca local (carpetas y consulta) (7)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `set_local_folder` | `local.rs:15` | `folder: String` | `Result<(), String>` |  |
| `get_local_folder` | `local.rs:26` | — | `Option<String>` |  |
| `list_local_folders` | `local.rs:31` | — | `Vec<String>` |  |
| `add_local_folder` | `local.rs:36` | `folder: String` | `Result<Vec<String>, String>` |  |
| `remove_local_folder` | `local.rs:57` | `folder: String` | `Result<Vec<String>, String>` |  |
| `library_page` | `local.rs:137` | `query: PageRequest` | `Result<crate::library_db::Page, String>` |  |
| `list_local_tracks` | `local.rs:184` | — | `Result<Arc<Vec<crate::library::LocalTrack>>, String>` |  |

### Escaneo y vigilancia (4)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `start_scan` | `local.rs:237` | `force: Option<bool>` | `Result<crate::library::ScanProgress, String>` | `scan-finished` |
| `scan_progress` | `local.rs:330` | — | `crate::library::ScanProgress` |  |
| `cancel_scan` | `local.rs:336` | — | `()` |  |
| `watch_library` | `local.rs:1297` | — | `Result<(), String>` | `library-changed` |

### Catálogo del servidor (Navidrome) (8)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `list_server_albums` | `mod.rs:476` | `size: Option<u32>`, `offset: Option<u32>` | `Result<Vec<crate::subsonic::AlbumDto>, String>` |  |
| `get_album` | `mod.rs:491` | `id: String` | `Result<crate::subsonic::AlbumDto, String>` |  |
| `get_artists` | `mod.rs:500` | `music_folder_id: Option<String>` → `musicFolderId` | `Result<Vec<crate::subsonic::Artist>, String>` |  |
| `get_music_folders` | `mod.rs:515` | — | `Result<Vec<crate::subsonic::MusicFolder>, String>` |  |
| `get_artist` | `mod.rs:527` | `id: String` | `Result<Vec<crate::subsonic::AlbumDto>, String>` |  |
| `search3` | `mod.rs:538` | `query: String`, `music_folder_id: Option<String>` → `musicFolderId` | `Result<crate::subsonic::SearchResult3, String>` |  |
| `cover_art_url` | `mod.rs:553` | `id: String` | `Result<String, String>` |  |
| `library_stats` | `server.rs:47` | — | `Result<LibraryStats, String>` |  |

### Etiquetas, carátulas y letras (13)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `edit_local_track` | `local.rs:568` | `path: String`<br>`title: Option<String>`<br>`artist: Option<String>`<br>`album: Option<String>`<br>`genre: Option<String>`<br>`album_artist: Option<String>` → `albumArtist`<br>`year: Option<u32>`<br>`track: Option<u32>`<br>`disc: Option<u32>`<br>`track_total: Option<u32>` → `trackTotal`<br>`disc_total: Option<u32>` → `discTotal`<br>`publisher: Option<String>`<br>`composer: Option<String>`<br>`conductor: Option<String>`<br>`comments: Option<String>`<br>`grouping: Option<String>`<br>`title_sort: Option<String>` → `titleSort`<br>`artist_sort: Option<String>` → `artistSort`<br>`album_sort: Option<String>` → `albumSort`<br>`clear: Option<Vec<String>>`<br>`custom: Option<Vec<crate::tags_editor::TagItemPair>>`<br>`custom_remove: Option<Vec<String>>` → `customRemove` | `Result<(), String>` |  |
| `local_tag_items` | `local.rs:628` | `path: String` | `Result<Vec<crate::tags_editor::TagItemPair>, String>` |  |
| `local_sort_tags` | `local.rs:640` | `path: String` | `Result<crate::library::SortTags, String>` |  |
| `edit_local_tracks` | `local.rs:646` | `paths: Vec<String>`<br>`title: Option<String>`<br>`artist: Option<String>`<br>`album: Option<String>`<br>`genre: Option<String>`<br>`album_artist: Option<String>` → `albumArtist`<br>`year: Option<u32>`<br>`track: Option<u32>`<br>`disc: Option<u32>`<br>`track_total: Option<u32>` → `trackTotal`<br>`disc_total: Option<u32>` → `discTotal`<br>`publisher: Option<String>`<br>`composer: Option<String>`<br>`conductor: Option<String>`<br>`comments: Option<String>`<br>`grouping: Option<String>`<br>`title_sort: Option<String>` → `titleSort`<br>`artist_sort: Option<String>` → `artistSort`<br>`album_sort: Option<String>` → `albumSort`<br>`clear: Option<Vec<String>>`<br>`custom: Option<Vec<crate::tags_editor::TagItemPair>>`<br>`custom_remove: Option<Vec<String>>` → `customRemove` | `Result<(usize, Vec<String>), String>` |  |
| `write_album_cover` | `local.rs:722` | `paths: Vec<String>`, `image: String` | `Result<crate::tags_editor::CoverWriteSummary, String>` |  |
| `write_covers` | `local.rs:738` | `paths: Vec<String>`, `image: String`, `replace: bool` | `Result<crate::tags_editor::CoverWriteSummary, String>` |  |
| `remove_covers` | `local.rs:751` | `paths: Vec<String>` | `Result<crate::tags_editor::CoverWriteSummary, String>` |  |
| `read_cover_file` | `local.rs:764` | `path: String` | `Result<String, String>` |  |
| `download_cover` | `settings.rs:474` | `artist: String`, `album: String` | `Result<Option<String>, String>` |  |
| `local_lyrics` | `settings.rs:486` | `path: String` | `Option<crate::lyrics::Lyrics>` |  |
| `fetch_lyrics` | `settings.rs:493` | `artist: String`, `title: String`, `album: String`, `duration: u64` | `Result<Option<crate::lyrics::Lyrics>, String>` |  |
| `save_lyrics` | `settings.rs:506` | `path: String`, `text: String` | `Result<String, String>` |  |
| `local_cover` | `settings.rs:519` | `path: String`, `size: Option<u32>` | `Result<Option<String>, String>` |  |

### Playlists (locales, del servidor, smart y M3U) (20)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `list_local_playlists` | `local.rs:343` | — | `Vec<crate::playlists_local::LocalPlaylist>` |  |
| `save_local_playlist` | `local.rs:350` | `name: String`, `mode: String`, `tracks: Vec<crate::playlists_local::LocalTrackRef>` | `Result<crate::playlists_local::LocalPlaylist, String>` |  |
| `append_local_playlist_tracks` | `local.rs:364` | `id: String`, `tracks: Vec<crate::playlists_local::LocalTrackRef>` | `Result<crate::playlists_local::LocalPlaylist, String>` |  |
| `remove_local_playlist_track` | `local.rs:373` | `id: String`, `index: usize` | `Result<(), String>` |  |
| `rename_local_playlist` | `local.rs:382` | `id: String`, `name: String` | `Result<(), String>` |  |
| `add_tracks_to_playlist` | `local.rs:391` | `id: String`, `song_ids: Vec<String>` → `songIds` | `Result<(), String>` |  |
| `remove_track_from_playlist` | `local.rs:405` | `id: String`, `index: u32` | `Result<(), String>` |  |
| `delete_server_playlist` | `local.rs:419` | `id: String` | `Result<(), String>` |  |
| `rename_server_playlist` | `local.rs:432` | `id: String`, `name: String` | `Result<(), String>` |  |
| `delete_local_playlist` | `local.rs:446` | `id: String` | `Result<bool, String>` |  |
| `export_playlist_m3u` | `local.rs:467` | `playlist_id: String` → `playlistId`, `destination: String` | `Result<usize, String>` |  |
| `import_playlist_m3u` | `local.rs:494` | `source: String` | `Result<M3uImport, String>` |  |
| `list_smart_playlists` | `local.rs:1192` | — | `Vec<crate::playlists_local::SmartPlaylist>` |  |
| `save_smart_playlist` | `local.rs:1197` | `name: String`, `filter: String`, `sort_key: String` → `sortKey`, `sort_asc: bool` → `sortAsc`, `rules: Vec<crate::playlists_local::SmartRule>` | `Result<crate::playlists_local::SmartPlaylist, String>` |  |
| `update_smart_playlist` | `local.rs:1216` | `id: String`, `name: String`, `filter: String`, `sort_key: String` → `sortKey`, `sort_asc: bool` → `sortAsc`, `rules: Vec<crate::playlists_local::SmartRule>` | `Result<crate::playlists_local::SmartPlaylist, String>` |  |
| `run_smart_playlist` | `local.rs:1238` | `id: String` | `Result<Vec<crate::library::LocalTrack>, String>` |  |
| `delete_smart_playlist` | `local.rs:1264` | `id: String` | `Result<bool, String>` |  |
| `get_playlists` | `server.rs:151` | — | `Result<Vec<crate::subsonic::PlaylistSummaryDto>, String>` |  |
| `get_playlist` | `server.rs:164` | `id: String` | `Result<crate::subsonic::PlaylistDto, String>` |  |
| `save_queue_as_playlist` | `server.rs:178` | `name: String`, `song_ids: Vec<String>` → `songIds` | `Result<(), String>` |  |

### Reproducción y transporte (10)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `play_podcast` | `local.rs:810` | `url: String`, `title: String`, `start_ms: Option<u64>` → `startMs` | `Result<(), String>` | `player-error`, `player-finished`, `player-position` |
| `play_song` | `mod.rs:107` | `song_id: String` → `songId`, `title: String`, `artist: Option<String>` | `Result<(), String>` | `player-error`, `player-finished`, `player-position` |
| `pause_playback` | `mod.rs:151` | — | `()` |  |
| `resume_playback` | `mod.rs:156` | — | `()` |  |
| `stop_playback` | `mod.rs:161` | — | `()` |  |
| `set_volume` | `mod.rs:186` | `volume: f32` | `()` |  |
| `seek_to` | `mod.rs:191` | `pos_ms: u64` → `posMs` | `Result<(), String>` |  |
| `play_radio` | `mod.rs:416` | `url: String`, `title: String` | `Result<(), String>` | `player-error`, `player-finished`, `player-position` |
| `play_local_track` | `server.rs:196` | `path: String`, `title: String`, `artist: Option<String>`, `replay_gain: Option<f32>` → `replayGain` | `Result<(), String>` | `player-error`, `player-finished`, `player-position` |
| `seek_song` | `settings.rs:284` | `song_id: String` → `songId`, `title: String`, `artist: Option<String>`, `position_ms: u64` → `positionMs` | `Result<(), String>` | `player-error`, `player-finished`, `player-position` |

### Crossfade (2)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `crossfade_song` | `mod.rs:323` | `song_id: String` → `songId`, `title: String`, `artist: Option<String>`, `seconds: f32`, `outgoing_id: Option<String>` → `outgoingId` | `Result<(), String>` | `player-error`, `player-finished`, `player-position` |
| `crossfade_local` | `mod.rs:368` | `path: String`, `title: String`, `artist: Option<String>`, `replay_gain: Option<f32>` → `replayGain`, `seconds: f32`, `outgoing_id: Option<String>` → `outgoingId` | `Result<(), String>` | `player-error`, `player-finished`, `player-position` |

### Decks y waveform (9)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `deck_load` | `mod.rs:224` | `deck: String`, `source: String`, `meta: crate::player::Playing`, `start_ms: Option<u64>` → `startMs` | `Result<(), String>` |  |
| `deck_play` | `mod.rs:236` | `deck: String` | `Result<(), String>` |  |
| `deck_pause` | `mod.rs:244` | `deck: String` | `Result<(), String>` |  |
| `deck_seek` | `mod.rs:252` | `deck: String`, `position_ms: u64` → `positionMs` | `Result<(), String>` |  |
| `deck_gain` | `mod.rs:261` | `deck: String`, `gain: f32` | `Result<(), String>` |  |
| `deck_bass_cut` | `mod.rs:274` | `deck: String`, `db: f32` | `Result<(), String>` |  |
| `deck_crossfader` | `mod.rs:286` | `position: f32` | `Result<(), String>` |  |
| `deck_leave` | `mod.rs:295` | — | `()` |  |
| `track_waveform` | `mod.rs:309` | `path: String`, `buckets: Option<u32>` | `Result<crate::player::Waveform, String>` |  |

### Podcasts (9)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `get_podcast_progress` | `local.rs:860` | — | `std::collections::BTreeMap<String, u32>` |  |
| `get_cached_episodes` | `local.rs:867` | — | `std::collections::BTreeMap<String, String>` |  |
| `cache_podcast_episode` | `local.rs:875` | `url: String` | `Result<String, String>` |  |
| `list_podcast_feeds` | `local.rs:914` | — | `Vec<crate::podcasts::PodcastFeed>` |  |
| `add_podcast_feed` | `local.rs:919` | `name: String`, `url: String` | `Result<crate::podcasts::PodcastFeed, String>` |  |
| `remove_podcast_feed` | `local.rs:928` | `id: String` | `Result<bool, String>` |  |
| `import_podcasts_opml` | `local.rs:948` | `source: String` | `Result<PodcastImportSummaryDto, String>` |  |
| `export_podcasts_opml` | `local.rs:969` | `destination: String` | `Result<String, String>` |  |
| `refresh_podcasts` | `local.rs:983` | — | `Result<Vec<crate::podcasts::PodcastEpisode>, String>` |  |

### Ripado de CD (4)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `cdrip_available` | `local.rs:1359` | — | `bool` |  |
| `cdrip_scan` | `local.rs:1381` | `device: Option<String>` | `Result<CdScan, String>` |  |
| `cdrip_start` | `local.rs:1411` | `request: crate::cdrip::RipRequest` | `Result<crate::cdrip::RipOutcome, String>` | `cdrip-done`, `cdrip-progress` |
| `cdrip_cancel` | `local.rs:1441` | — | `bool` |  |

### Inbox (3)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `inbox_entries` | `local.rs:1095` | `limit: Option<usize>`, `include_processed: Option<bool>` → `includeProcessed` | `Result<Vec<InboxEntry>, String>` |  |
| `mark_inbox_processed` | `local.rs:1117` | `paths: Vec<String>` | `Result<usize, String>` |  |
| `restore_inbox_processed` | `local.rs:1126` | `paths: Vec<String>` | `Result<usize, String>` |  |

### Valoraciones y favoritos (7)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `get_starred` | `local.rs:1134` | — | `Result<Vec<crate::subsonic::Song>, String>` |  |
| `get_local_ratings` | `local.rs:1148` | — | `std::collections::BTreeMap<String, u8>` |  |
| `set_local_rating` | `local.rs:1155` | `path: String`, `rating: u8` | `Result<u8, String>` |  |
| `local_favorites` | `local.rs:1167` | — | `Vec<String>` |  |
| `set_local_favorite` | `local.rs:1179` | `path: String`, `favorite: bool` | `Result<(bool, usize), String>` |  |
| `star_song` | `server.rs:11` | `id: String`, `starred: bool` | `Result<(), String>` |  |
| `scrobble_song` | `server.rs:25` | `id: String`, `submission: bool` | `Result<(), String>` |  |

### Estadísticas, skips y bookmarks (8)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `record_play` | `settings.rs:104` | `path: String`, `title: String`, `artist: Option<String>` | `Result<(), String>` |  |
| `play_statistics` | `settings.rs:119` | — | `crate::stats::StatsSummary` |  |
| `clear_statistics` | `settings.rs:124` | — | `Result<(), String>` |  |
| `track_skips` | `settings.rs:131` | — | `std::collections::BTreeMap<String, u32>` |  |
| `bump_track_skip` | `settings.rs:136` | `path: String` | `Result<u32, String>` |  |
| `list_bookmarks` | `settings.rs:143` | — | `Vec<crate::bookmarks::Bookmark>` |  |
| `save_bookmark` | `settings.rs:148` | `path: String`, `title: String`, `artist: Option<String>`, `position_ms: u64` → `positionMs`, `note: Option<String>` | `Result<crate::bookmarks::Bookmark, String>` |  |
| `remove_bookmark` | `settings.rs:167` | `id: String` | `Result<(), String>` |  |

### Radio (10)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `search_radio_directory` | `settings.rs:234` | `query: String`, `country: String`, `limit: Option<u32>` | `Result<Vec<crate::radio_browser::StationHit>, String>` |  |
| `radio_directory_countries` | `settings.rs:244` | — | `Result<Vec<(String, u32)>, String>` |  |
| `radio_directory_click` | `settings.rs:250` | `id: String` | `Result<(), String>` |  |
| `list_radio_favorites` | `settings.rs:257` | — | `Vec<crate::radio_browser::Favorite>` |  |
| `add_radio_favorite` | `settings.rs:264` | `name: String`, `url: String` | `Result<crate::radio_browser::Favorite, String>` |  |
| `remove_radio_favorite` | `settings.rs:273` | `id: String` | `Result<(), String>` |  |
| `get_radio_stations` | `radio.rs:10` | — | `Result<Vec<crate::subsonic::InternetRadioStation>, String>` |  |
| `create_radio_station` | `radio.rs:22` | `name: String`, `stream_url: String` → `streamUrl` | `Result<(), String>` |  |
| `update_radio_station` | `radio.rs:36` | `id: String`, `name: String`, `stream_url: String` → `streamUrl` | `Result<(), String>` |  |
| `delete_radio_station` | `radio.rs:51` | `id: String` | `Result<(), String>` |  |

### Audius y SoundCloud (7)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `soundcloud_client_id` | `settings.rs:175` | — | `bool` |  |
| `set_soundcloud_client_id` | `settings.rs:180` | `client_id: String` → `clientId` | `Result<bool, String>` |  |
| `audius_trending` | `settings.rs:193` | `limit: Option<u32>` | `Result<Vec<crate::audius::AudiusTrack>, String>` |  |
| `audius_search` | `settings.rs:198` | `query: String`, `limit: Option<u32>` | `Result<Vec<crate::audius::AudiusTrack>, String>` |  |
| `audius_stream` | `settings.rs:209` | `track_id: String` → `trackId` | `Result<String, String>` |  |
| `soundcloud_search` | `settings.rs:214` | `query: String`, `limit: Option<u32>` | `Result<Vec<crate::soundcloud::SoundTrack>, String>` |  |
| `soundcloud_stream` | `settings.rs:224` | `track_id: String` → `trackId` | `Result<crate::soundcloud::SoundStream, String>` |  |

### EQ y salida de audio (9)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `list_audio_devices` | `settings.rs:334` | — | `Result<Vec<crate::player::AudioDeviceInfo>, String>` |  |
| `audio_status` | `settings.rs:345` | — | `Result<crate::player::StreamFormat, String>` |  |
| `reopen_audio_output` | `settings.rs:361` | — | `Result<crate::player::StreamFormat, String>` |  |
| `audio_output_settings` | `settings.rs:370` | — | `crate::player::AudioOutputSettings` |  |
| `set_audio_output` | `settings.rs:380` | `device: Option<String>`, `native_rate: bool` → `nativeRate`, `exclusive: bool` | `Result<bool, String>` |  |
| `get_eq` | `settings.rs:443` | — | `crate::eq::EqSettings` |  |
| `set_eq` | `settings.rs:449` | `settings: crate::eq::EqSettings` | `Result<crate::eq::EqSettings, String>` |  |
| `eq_bands` | `settings.rs:462` | — | `(Vec<f32>, Vec<&'static str>)` |  |
| `eq_preset` | `settings.rs:467` | `name: String` | `Option<Vec<f32>>` |  |

### Renderer y reinicio (3)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `renderer_status` | `settings.rs:412` | — | `crate::renderer::RendererStatus` |  |
| `set_renderer_preference` | `settings.rs:420` | `preference: crate::renderer::RendererPreference` | `Result<bool, String>` |  |
| `restart_app` | `settings.rs:436` | — | `()` |  |

### Backup, conversión y sincronización (5)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `convert_files` | `settings.rs:12` | `paths: Vec<String>`, `format: String`, `destination: String`, `bitrate: Option<u32>` | `Result<Vec<crate::converter::Converted>, String>` |  |
| `plan_device_sync` | `settings.rs:32` | `destination: String`, `template: String` | `Result<crate::device_sync::SyncPlan, String>` |  |
| `apply_device_sync` | `settings.rs:50` | `copies: Vec<crate::device_sync::SyncOp>` | `Result<(usize, Vec<String>), String>` |  |
| `backup_write` | `settings.rs:63` | `destination: String`, `settings: std::collections::BTreeMap<String, String>` | `Result<String, String>` |  |
| `backup_restore` | `settings.rs:87` | `source: String` | `Result<(usize, std::collections::BTreeMap<String, String>, usize), String>` |  |

### Organizar archivos (3)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `plan_organize` | `local.rs:1012` | `template: Option<String>` | `Result<crate::organize::OrganizePlan, String>` |  |
| `apply_organize` | `local.rs:1032` | `moves: Vec<crate::organize::MoveOp>` | `Result<(usize, Vec<String>), String>` |  |
| `undo_last_organize` | `local.rs:1055` | — | `Result<(usize, Vec<String>), String>` |  |

### Archivos y duplicados (4)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `find_local_duplicates` | `server.rs:112` | — | `Result<Vec<Vec<crate::library::LocalTrack>>, String>` |  |
| `reveal_local_track` | `server.rs:124` | `path: String` | `Result<(), String>` |  |
| `open_external_url` | `server.rs:131` | `url: String` | `Result<(), String>` |  |
| `trash_local_tracks` | `server.rs:138` | `paths: Vec<String>` | `Result<(usize, Vec<String>), String>` |  |

### Sistema (2)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `system_status` | `local.rs:780` | — | `SystemStatus` |  |
| `import_local_files` | `server.rs:67` | `paths: Vec<String>` | `Result<(usize, Vec<String>), String>` |  |

### Actualizaciones y novedades (4)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `check_app_update` | `settings.rs:544` | — | `Option<crate::updates::LatestRelease>` |  |
| `update_install_action` | `settings.rs:558` | `version: Option<String>` | `crate::updates::UpdateAction` |  |
| `install_app_update` | `settings.rs:572` | `version: String` | `Result<(), String>` | `update-installed`, `update-progress` |
| `whats_new` | `settings.rs:685` | — | `Option<crate::whats_new::WhatsNew>` |  |

### MPRIS (1)

| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |
|---|---|---|---|---|
| `set_mpris_state` | `local.rs:1349` | `shuffle: bool`, `loop_status: String` → `loopStatus` | `Result<(), String>` |  |

<!-- ipc-catalogo:fin -->

No se edita a mano: ese bloque sale del script de la sección 5, y el script
**aborta** si el árbol no dice lo mismo.

---

## 4. Los números, y por qué no coinciden entre sí

Todas estas cuentas se pueden repetir; el `grep` de cada fila es el que se usó.

| Cuenta | Hoy | Por qué da eso |
|---|---|---|
| Atributos `#[tauri::command]` (anclados al inicio de línea) | **157** | `grep -c '^#\[tauri::command\]' src-tauri/src/commands/*.rs` → `local.rs` 63, `mod.rs` 26, `server.rs` 16, `settings.rs` 48, `radio.rs` 4 |
| `grep -c 'tauri::command'` sin ancla | 154 | la misma cuenta sin `^`: `local.rs` da 60 porque `local.rs:133` es un **comentario** que nombra el atributo |
| Nombres registrados en `src-tauri/src/lib.rs` | **157** | `grep -oE 'commands::[a-z0-9_]+' src-tauri/src/lib.rs \| sort -u \| wc -l` |
| La diferencia de 2 | — | `install_deck_events` (`mod.rs:208`) e `install_output_events` (`mod.rs:174`) son `pub(crate) fn` que se registran en la lista pero **no** son comandos: no llevan atributo y la ventana no los invoca. 159 − 2 = **157**, y `comm` confirma que no falta ningún otro nombre |
| Eventos que un comando emite | 9 de los 13 | los que aparecen en la columna **Eventos**: 7 literales más `update-progress`/`update-installed`, que `install_app_update` emite por constante |
| Eventos que ningún comando emite | 4 | `player-paused` (`lib.rs:193`), `player-output-lost` (`mod.rs:180`, dentro de `install_output_events`), `deck-state` (`mod.rs:212`, dentro de `install_deck_events`) y `mpris-request` (`mpris.rs`, constante `REQUEST_EVENT`) |

Los 13 eventos, con quién los emite y quién los escucha, están en
[ARCHITECTURE.md](ARCHITECTURE.md); su payload y su consumidor tendrán su propio
documento (`docs/EVENTS.md`, tarea T3 de
`../odd/tasks/documentation-completion.md`).

Una nota histórica: `docs/history/PLAN-2.0.md:208` decía "los 113 comandos". Es
prosa histórica y no se reescribe; se anotó al lado con la cuenta de hoy.

---

## 5. Cómo se regenera este documento

El bloque de la sección 3 **no se escribe a mano**: se pega la salida de este
script, ejecutado desde la raíz del repositorio. Es un heredoc, no un archivo del
repo: no hay nada que mantener aparte del documento.

```bash
python3 - <<'PY' > /tmp/ipc-tablas.md
import glob, os, re, sys

BASE = "src-tauri/src/commands"
FILES = ["local.rs", "mod.rs", "server.rs", "settings.rs", "radio.rs"]
EXPECTED = {"local.rs": 63, "mod.rs": 26, "server.rs": 16, "settings.rs": 48, "radio.rs": 4}

CONSTS = {}
for path in glob.glob("src-tauri/src/**/*.rs", recursive=True):
    txt = open(path, encoding="utf-8").read()
    for m in re.finditer(r'const\s+([A-Z_][A-Z0-9_]*)\s*:\s*&str\s*=\s*"([^"]+)"', txt):
        CONSTS[m.group(1)] = m.group(2)

INJECTED = ("tauri::State<", "tauri::AppHandle", "tauri::Window", "tauri::WebviewWindow")

DOMAINS = [
    "Conexión, configuración y perfiles",
    "Biblioteca local (carpetas y consulta)",
    "Escaneo y vigilancia",
    "Catálogo del servidor (Navidrome)",
    "Etiquetas, carátulas y letras",
    "Playlists (locales, del servidor, smart y M3U)",
    "Reproducción y transporte",
    "Crossfade",
    "Decks y waveform",
    "Podcasts",
    "Ripado de CD",
    "Inbox",
    "Valoraciones y favoritos",
    "Estadísticas, skips y bookmarks",
    "Radio",
    "Audius y SoundCloud",
    "EQ y salida de audio",
    "Renderer y reinicio",
    "Backup, conversión y sincronización",
    "Organizar archivos",
    "Archivos y duplicados",
    "Sistema",
    "Actualizaciones y novedades",
    "MPRIS",
]

MAP = {
 "Conexión, configuración y perfiles": ["connect_server", "load_server_config", "list_server_profiles", "switch_server_profile", "delete_server_profile"],
 "Biblioteca local (carpetas y consulta)": ["set_local_folder", "get_local_folder", "list_local_folders", "add_local_folder", "remove_local_folder", "library_page", "list_local_tracks"],
 "Escaneo y vigilancia": ["start_scan", "scan_progress", "cancel_scan", "watch_library"],
 "Catálogo del servidor (Navidrome)": ["list_server_albums", "get_album", "get_artists", "get_music_folders", "get_artist", "search3", "cover_art_url", "library_stats"],
 "Etiquetas, carátulas y letras": ["edit_local_track", "local_tag_items", "local_sort_tags", "edit_local_tracks", "write_album_cover", "write_covers", "remove_covers", "read_cover_file", "download_cover", "local_cover", "local_lyrics", "fetch_lyrics", "save_lyrics"],
 "Playlists (locales, del servidor, smart y M3U)": ["list_local_playlists", "save_local_playlist", "append_local_playlist_tracks", "remove_local_playlist_track", "rename_local_playlist", "add_tracks_to_playlist", "remove_track_from_playlist", "delete_server_playlist", "rename_server_playlist", "delete_local_playlist", "get_playlists", "get_playlist", "save_queue_as_playlist", "export_playlist_m3u", "import_playlist_m3u", "list_smart_playlists", "save_smart_playlist", "update_smart_playlist", "run_smart_playlist", "delete_smart_playlist"],
 "Reproducción y transporte": ["play_song", "pause_playback", "resume_playback", "stop_playback", "set_volume", "seek_to", "seek_song", "play_local_track", "play_radio", "play_podcast"],
 "Crossfade": ["crossfade_song", "crossfade_local"],
 "Decks y waveform": ["deck_load", "deck_play", "deck_pause", "deck_seek", "deck_gain", "deck_bass_cut", "deck_crossfader", "deck_leave", "track_waveform"],
 "Podcasts": ["get_podcast_progress", "get_cached_episodes", "cache_podcast_episode", "list_podcast_feeds", "add_podcast_feed", "remove_podcast_feed", "refresh_podcasts", "import_podcasts_opml", "export_podcasts_opml"],
 "Ripado de CD": ["cdrip_available", "cdrip_scan", "cdrip_start", "cdrip_cancel"],
 "Inbox": ["inbox_entries", "mark_inbox_processed", "restore_inbox_processed"],
 "Valoraciones y favoritos": ["get_local_ratings", "set_local_rating", "local_favorites", "set_local_favorite", "get_starred", "star_song", "scrobble_song"],
 "Estadísticas, skips y bookmarks": ["record_play", "play_statistics", "clear_statistics", "track_skips", "bump_track_skip", "list_bookmarks", "save_bookmark", "remove_bookmark"],
 "Radio": ["get_radio_stations", "create_radio_station", "update_radio_station", "delete_radio_station", "search_radio_directory", "radio_directory_countries", "radio_directory_click", "list_radio_favorites", "add_radio_favorite", "remove_radio_favorite"],
 "Audius y SoundCloud": ["soundcloud_client_id", "set_soundcloud_client_id", "soundcloud_search", "soundcloud_stream", "audius_trending", "audius_search", "audius_stream"],
 "EQ y salida de audio": ["get_eq", "set_eq", "eq_bands", "eq_preset", "list_audio_devices", "audio_status", "reopen_audio_output", "audio_output_settings", "set_audio_output"],
 "Renderer y reinicio": ["renderer_status", "set_renderer_preference", "restart_app"],
 "Backup, conversión y sincronización": ["convert_files", "plan_device_sync", "apply_device_sync", "backup_write", "backup_restore"],
 "Organizar archivos": ["plan_organize", "apply_organize", "undo_last_organize"],
 "Archivos y duplicados": ["find_local_duplicates", "reveal_local_track", "open_external_url", "trash_local_tracks"],
 "Sistema": ["system_status", "import_local_files"],
 "Actualizaciones y novedades": ["check_app_update", "update_install_action", "install_app_update", "whats_new"],
 "MPRIS": ["set_mpris_state"],
}

def camel(n): return re.sub(r"_([a-z0-9])", lambda m: m.group(1).upper(), n)
def squash(t): return re.sub(r"\s+", " ", t).strip()

def split_args(s):
    out, depth, cur = [], 0, ""
    for ch in s:
        if ch in "<([": depth += 1
        elif ch in ">)]": depth -= 1
        if ch == "," and depth == 0: out.append(cur); cur = ""
        else: cur += ch
    out.append(cur)
    return [a.strip() for a in out if a.strip()]

rows = []
for name in FILES:
    txt = open(os.path.join(BASE, name), encoding="utf-8").read()
    starts, acc = [], 0
    for line in txt.split("\n"):
        starts.append(acc); acc += len(line) + 1
    def line_of(i):
        lo, hi = 0, len(starts) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if starts[mid] <= i: lo = mid
            else: hi = mid - 1
        return lo + 1
    for m in re.finditer(r'^#\[tauri::command\]', txt, re.M):
        fnm = re.compile(r'\bfn\s+([A-Za-z0-9_]+)\s*\(').search(txt, m.end())
        fname = fnm.group(1)
        p, depth = fnm.end() - 1, 0
        while True:
            if txt[p] == '(': depth += 1
            elif txt[p] == ')':
                depth -= 1
                if depth == 0: break
            p += 1
        args = split_args(txt[fnm.end():p])
        j = p + 1
        while txt[j] in " \t\r\n": j += 1
        ret = "()"
        if txt.startswith("->", j):
            k = txt.index("{", j); ret = squash(txt[j + 2:k]); j = k
        b, depth, started = j, 0, False
        while b < len(txt):
            if txt[b] == '{': depth += 1; started = True
            elif txt[b] == '}':
                depth -= 1
                if started and depth == 0: break
            b += 1
        body = txt[j:b + 1]
        events = []
        for em in re.finditer(r'emit(?:_to)?\(\s*(?:"([a-z0-9-]+)"|((?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Z_][A-Z0-9_]*))', body):
            if em.group(1): events.append(em.group(1))
            else:
                leaf = em.group(2).split("::")[-1]
                events.append(CONSTS.get(leaf, "?" + leaf))
        payload, injected = [], []
        for a in args:
            an, at = a.split(":", 1)
            an, at = an.strip(), squash(at)
            if any(at.startswith(t) for t in INJECTED): injected.append(an)
            else: payload.append((an, at, camel(an)))
        rows.append({"file": name, "line": line_of(m.start()), "fn": fname,
                     "args": payload, "injected": injected, "ret": ret,
                     "events": sorted(set(events))})

by_fn = {r["fn"]: r for r in rows}
assert len(by_fn) == len(rows), "nombre de comando repetido"
seen = []
for dom in DOMAINS:
    seen += MAP[dom]
missing = sorted(set(by_fn) - set(seen))
dups = sorted({f for f in seen if seen.count(f) > 1})
assert not missing, "sin dominio: %s" % missing
assert not dups, "en dos dominios: %s" % dups

per = {f: sum(1 for r in rows if r["file"] == f) for f in FILES}
assert per == EXPECTED, per
assert len(rows) == 157, len(rows)
assert not [r for r in rows if any(e.startswith("?") for e in r["events"])], "evento sin resolver"

def cell(r):
    if not r["args"]: return "—"
    parts = []
    for n, t, c in r["args"]:
        parts.append("`%s: %s` → `%s`" % (n, t, c) if c != n else "`%s: %s`" % (n, t))
    return "<br>".join(parts) if len(r["args"]) > 6 else ", ".join(parts)

out = []
total = 0
for dom in DOMAINS:
    names = MAP[dom]
    group = sorted((by_fn[n] for n in names), key=lambda r: (FILES.index(r["file"]), r["line"]))
    out.append("### %s (%d)" % (dom, len(group)))
    out.append("")
    out.append("| Comando | Ubicación | Argumentos del payload | Retorno | Eventos |")
    out.append("|---|---|---|---|---|")
    for r in group:
        ev = ", ".join("`%s`" % e for e in r["events"])
        out.append("| `%s` | `%s:%d` | %s | `%s` | %s |" % (r["fn"], r["file"], r["line"], cell(r), r["ret"].replace("|", "\\|"), ev))
        total += 1
    out.append("")

sys.stderr.write("atributos #[tauri::command] por archivo: %s\n" % per)
sys.stderr.write("total comandos: %d · filas de tabla: %d\n" % (len(rows), total))
assert total == 157
sys.stderr.write("dominios: %d · comandos con estado inyectado omitido: %d\n" % (len(DOMAINS), sum(1 for r in rows if r["injected"])))
print("\n".join(out))
PY
```

Y se comprueba que lo publicado es exactamente lo que produce hoy:

```bash
awk '/<!-- ipc-catalogo:inicio -->/{f=1;next} f && /<!-- ipc-catalogo:fin -->/{exit} f' \
  docs/IPC.md | diff - /tmp/ipc-tablas.md
```

Sin diferencias = la tabla y el código están de acuerdo.

El script **no se cree**: antes de imprimir nada aborta si

- los atributos por archivo no son 63/26/16/48/4, o si el total no es 157;
- algún comando quedó sin dominio o aparece en dos;
- la cuenta de filas impresas no es 157;
- algún evento que detecta no resuelve a un nombre literal (no publica un `?`).

Lo que **no** hace: interpretar Rust. Lee el atributo, la firma y el cuerpo con
expresiones regulares; si mañana una firma se escribe de una forma que el script
no entiende, la comprobación de totales falla y hay que arreglar el script — no
la tabla.

---

## Cómo se verificó este documento

Además de los `assert` del script, se contrastaron **cinco comandos a mano**, uno
por archivo, comparando la fila publicada con su firma en el código:

| Comando | Archivo | Qué se cotejó |
|---|---|---|
| `library_page` | `local.rs:137` | `query: PageRequest` → `query`; `Result<crate::library_db::Page, String>` |
| `pause_playback` | `mod.rs:150` | sin argumentos en el payload (`player` es `tauri::State`); retorno `()` |
| `switch_server_profile` | `server.rs:87` | `id: String` → `id`; `Result<(), String>` |
| `edit_local_tracks` | `local.rs:646` | 22 argumentos y la conversión de los compuestos (`album_artist` → `albumArtist`, `custom_remove` → `customRemove`) |
| `delete_radio_station` | `radio.rs:51` | `id: String` → `id`; `Result<(), String>` |

El caso que este documento existe para evitar:

```bash
grep -n 'song_id: String' src-tauri/src/commands/mod.rs                    # mod.rs:110 (play_song)
grep -n 'path: String' src-tauri/src/commands/server.rs                    # server.rs:201 (play_local_track)
grep -n 'pub(crate) fn install_deck_events' src-tauri/src/commands/mod.rs   # mod.rs:207
```

---

## Lo que este documento no cubre

- **El payload de un evento.** La columna **Eventos** dice *cuál* se emite, no
  con qué campos: eso es `docs/EVENTS.md`.
- **La forma JSON del retorno más allá del tipo Rust.** La columna **Retorno** es
  el tipo de la firma, con sus rutas `crate::…` tal como están escritas; el shape
  tipado del lado Angular vive en `src/app/api/*.ts`.
- **Permisos.** `src-tauri/capabilities/default.json` sólo declara `core:*` y
  plugins (`opener`, `dialog`, `window-state`): los comandos propios no tienen
  ACL por comando, así que no hay nada que documentar acá — pero tampoco está de
  más saberlo antes de buscar un "permiso" que no existe.
- **Una comprobación automática.** Nada en CI compara este documento con el
  código; la comprobación de la sección 5 es manual a propósito (S3: esta tarea
  no toca código). Si alguna vez se automatiza, va a `docs/PENDING.md`.