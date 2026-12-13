# Roadmap — trabajo futuro

> G-Music está en **3.9.4** (`src-tauri/Cargo.toml`). Este documento tiene **sólo
> lo que falta**; lo cerrado vive en [`history/`](history/README.md) y las
> decisiones abiertas en [`PENDING.md`](PENDING.md). Un ítem entra acá sólo si
> se verificó que el repositorio hoy **no** lo tiene.

## Punto de partida — verificado, no es trabajo futuro

| Área | Estado hoy | Evidencia |
|---|---|---|
| Auto-actualización | **Implementada**: manifiesto resuelto en runtime, firma minisign, reemplazo de `$APPIMAGE`; en deb/rpm muestra el comando exacto y nunca pide root | `src-tauri/src/updates.rs`, `createUpdaterArtifacts` + `plugins.updater` en `src-tauri/tauri.conf.json`, `tauri-plugin-updater` en `src-tauri/Cargo.toml` |
| Flatpak | **Publicado** como bundle de un archivo en cada release de GitHub | `flatpak/`, [`INSTALL.md`](INSTALL.md), [`CI.md`](CI.md) |
| CD ripping | **Implementado**: TOC del drive → Disc ID de MusicBrainz → rip con progreso y carátula | `src-tauri/src/cdrip.rs`, `src/app/api/cdrip.ts` |
| Reproducción sin pausas (gapless) | **Implementada**: el decodificador local abre con `with_gapless(true)`, así que un álbum sin silencio entre pistas no mete el hueco artificial del cierre de sink | `src-tauri/src/player/decode.rs`, fijado por `src-tauri/src/player/tests.rs` |
| Apagado automático (sleep timer) | **Implementado** en Preferencias → Reproductor: al terminar la cola elige *nada* / *detener* / *cerrar*, o corta tras N minutos de reproducción **efectiva** (en pausa el conteo se detiene) | `src/app/views/settings/settings-view.component.html`, `src/app/api/playback-settings.ts` (`shutdownMode`/`shutdownMinutes`), `src/app/api/player.ts`, `src/app/i18n/es.ts` / `en.ts` (`shutdown.*`) |
| Favoritos locales (♥) | **Implementada**: `favorites.json` 0600 app-side, corazón en la barra y entrada en el menú que actúa sobre la selección, y la vista *Favoritos* con los dos grupos (este equipo / servidor). Sin tags ni escritura en los archivos | `src-tauri/src/favorites.rs`, `src/app/api/favorites.ts`, `src/app/views/favorites/` |
| OPML de podcasts | **Implementado**: import aditivo (agrega sin duplicar, tres números al usuario) y export OPML 2.0 estándar desde la pestaña Podcasts | `src-tauri/src/podcasts.rs` (`parse_opml`/`write_opml`/`import_opml`), `src/app/views/podcasts/` |

## 1. Verificación integral (primero)

| Ítem | Qué falta, verificado en el repositorio | Dónde |
|---|---|---|
| e2e en CI | `ci.yml` corre build Angular, Vitest, `cargo test --lib`, clippy y build Rust; el e2e de Playwright **no** está en el pipeline | `.github/workflows/ci.yml` |
| Smoke de paquetes | Nada comprueba que el AppImage/rpm/Flatpak generado **arranque** y llegue a la pantalla principal | job de release |
| Streaming recuperable | Un corte de conexión a mitad de tema termina el tema temprano; el reintento único con backoff existe sólo en la descarga bufferizada, no en el stream directo | `src-tauri/src/player/decode.rs`, `README.md` (Limitaciones conocidas) |
| Matriz manual | Dispositivo ALSA real, pérdida de salida, Navidrome real y passthrough HDMI no se pueden comprobar en CI | — |
| Validador de enlaces de docs en CI | Hoy el validador de enlaces relativos (Python, sin dependencias) vive **sólo dentro** de `odd/tasks/documentation-reorganization.md` (comprobación 2), así que un enlace roto después de mover un documento no rompe el build. Falta llevarlo a `scripts/check-docs-links.sh` y llamarlo desde CI | `scripts/` (ningún validador de enlaces), `.github/workflows/ci.yml`, `odd/tasks/documentation-reorganization.md` |
| Cobertura gradual | No hay ninguna herramienta de cobertura en el repositorio. Empezar acotado: `llvm-cov` sobre `src-tauri/src/player/` y `library_db.rs`, y cobertura de Vitest en las áreas Angular que se toquen, en vez de perseguir un porcentaje global | `src-tauri/Cargo.toml`, `package.json`, `.github/workflows/ci.yml` |

## 2. Funciones que faltan como producto

| Orden | Función | Qué implica |
|---|---|---|
| 1 | **Autoetiquetado asistido** | Buscar el match, dejar que el usuario **elija** y recién entonces escribir con el `TagPatch` del editor. Primero MusicBrainz; VGMdb cuando su acceso esté resuelto (`PENDING.md`) |
| 2 | **Edición de tags en multiselección** | Verificado: lo único por lotes en `src-tauri/src/tags_editor.rs` son las carátulas (`embed_covers`/`remove_covers`); no hay edición de campos sobre varios archivos. Paridad MusicBee: seleccionar N archivos, fijar los campos compartidos con *aplicar/mantener* por campo, reutilizando el `TagPatch` y la escritura atómica que ya existen |
| 3 | **Last.fm / ListenBrainz** | Scrobbling, biografía y artistas similares; además habilita el *"rated as more than N% similar"* del panel de Auto-DJ. No hay módulo ni cliente hoy en `src-tauri/src/` |
| 4 | **Theater Mode** | Vista a pantalla completa del tema en curso: portada, letra, cola y controles. No existe en `src/app/views/` |
| 5 | **Sincronización MTP** | La sincronización a carpetas ya existe (`device_sync.rs`); MTP sería el salto de paridad y va detrás de 1-2 |

## 3. Medir antes de optimizar

La paginación ya está cableada (`library_page` + `page-merge.ts`). Lo que todavía
pide la lista completa es el agrupado **por género** (su rótulo depende de la
jerarquía editable, que sólo conoce el front) y los consumidores que necesitan
todo: estadísticas, Auto-DJ y listas inteligentes. Antes de tocar nada: medir con
la biblioteca de ~18.000 pistas, y sobre todo en el i3. Si la medición lo
justifica, atacar primero agregaciones en SQL y después el consumo de portadas
(hoy data URI; el paso siguiente sería servirlas por `assetProtocol`).

## 4. Opcional, no prioritario

Visualizador, plugins DSP LV2, resampling avanzado y **crossfeed para auriculares**
(verificado ausente: cero coincidencias de `crossfeed` en `src-tauri/src/` y
`src/app/`; sería un filtro binaural simple tipo Bs2B montado junto al `Source`
del EQ que ya existe, `src-tauri/src/eq.rs`): interesantes, pero agregan bastante
superficie técnica y no bloquean nada.

## Fuera de alcance

Reescribir la aplicación. La base (biblioteca SQLite paginada, motor de audio
separado por responsabilidades, escritura de tags atómica, actualización firmada
y selección consistente) es sólida; el riesgo real es crecer más rápido que la
documentación y la verificación, no que falten funciones.