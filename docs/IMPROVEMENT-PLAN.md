# Plan de mejoras — evaluación estática del proyecto en 3.9.4

Esta es la evaluación que el usuario pidió sobre el proyecto —*qué te parece, en qué debería mejorar, si le falta algo*— hecha por **inspección estática** del repositorio en la versión **3.9.4** (`src-tauri/Cargo.toml`), y se conserva **completa**: hallazgos, prioridades, funciones faltantes, orden recomendado y el alcance de la revisión, sin recortes ni ítems agregados.

**Estado:** la prioridad 1 (deriva de documentación) está **cerrada** por la reorganización de `docs/` —lo que se hizo está en la nota bajo *1. Corregir la deriva de documentación*—. Lo que queda de este plan vive en otros dos documentos: el trabajo futuro en [`ROADMAP.md`](ROADMAP.md) y las decisiones abiertas en [`PENDING.md`](PENDING.md); lo ya resuelto está en [`history/README.md`](history/README.md).

## Opinión general

**G-Music está bastante más avanzado que un reproductor “hecho con Tauri” típico.** Tiene una base seria: biblioteca SQLite con consultas paginadas, motor de audio separado por responsabilidades, reproducción local y remota, editor de tags con escritura protegida, actualizaciones firmadas, selección consistente y bastantes pruebas.

Las decisiones que más me convencen:

- **Local-first de verdad**, con Navidrome como extensión y no como dependencia.
- **La biblioteca grande no se manda completa al frontend**: paginado, filtros y orden en SQL (`src-tauri/src/library_db.rs`).
- **Escritura de archivos con cuidado**: rutas limitadas a carpetas de música, copias temporales y rename atómico; hay pruebas para symlinks y archivos fuera de la biblioteca (`src-tauri/src/tags_editor.rs`).
- **Buena separación técnica**: audio, biblioteca, comandos IPC y componentes compartidos de Angular no están metidos en un solo módulo.
- **Atención a fallos reales**: recuperación del dispositivo de audio, renderer alternativo para NVIDIA, límites en reintentos y diagnósticos.
- **CI exigente en lo básico**: build, Vitest, pruebas Rust y Clippy con warnings como errores (`.github/workflows/ci.yml`).

**No necesita una reescritura.** Lo que más necesita ahora es consolidación, verificación de extremo a extremo y ordenar la información del proyecto.

## Qué mejoraría, por prioridad

### 1. Corregir la deriva de documentación

> **Ya corregido (no es trabajo pendiente).** `ROADMAP.md` tiene sólo trabajo futuro, `PENDING.md` sólo decisiones abiertas y el material cerrado vive en [`history/`](history/README.md); ninguna de estas contradicciones sigue en pie. Las citas apuntan por eso a documentos y secciones, no a líneas: la numeración cambió con ese movimiento.

Este es el problema más evidente que encontré.

Hay documentos que contradicen el código actual:

- `PENDING.md` decía dos veces que no existe updater (las dos secciones duplicadas están hoy en [`history/decisions-3.x.md`](history/decisions-3.x.md) §1), pero está en `src-tauri/Cargo.toml:28` y configurado en `src-tauri/tauri.conf.json:27`.
- El `ROADMAP.md` dejaba Flatpak como pendiente, aunque ya está documentada su publicación (`flatpak/`, [`INSTALL.md`](INSTALL.md)); lo que sigue abierto es sólo el icono de bandeja dentro del sandbox ([`PENDING.md`](PENDING.md) §1).
- `PENDING.md` descartaba CD Ripping (hoy en [`history/decisions-3.x.md`](history/decisions-3.x.md) §2), pero existe `src-tauri/src/cdrip.rs`.
- El roadmap describía el estado de la versión 3.0 mientras el proyecto está en 3.9.4 (ese relato está hoy en [`history/decisions-3.x.md`](history/decisions-3.x.md) §9).
- Hay secciones duplicadas y decisiones históricas mezcladas con trabajo realmente pendiente.

Esto confunde tanto a personas como a agentes: podés terminar reimplementando algo o descartando una función que ya existe.

**Haría:** `ROADMAP.md` únicamente con trabajo futuro, `PENDING.md` únicamente con decisiones abiertas, y el histórico en `odd/tasks/` o un archivo de decisiones fechadas.

### 2. Llevar más verificación al CI

En `.github/workflows/ci.yml` aparecen build Angular, Vitest, `cargo test --lib`, Clippy y build Rust, pero **no aparece el e2e de Playwright**.

Agregaría:

- Un job de Playwright con Chromium y el IPC mockeado.
- Un smoke test de los paquetes generados: que AppImage/Flatpak/rpm arranquen y lleguen a la pantalla principal.
- Una pequeña matriz manual para lo que el CI no puede comprobar: dispositivo ALSA real, pérdida de salida, Navidrome real y passthrough HDMI.

No hace falta duplicar todas las pruebas: hace falta cubrir el espacio entre “las unidades pasan” y “el producto instalado funciona”.

### 3. Mejorar la resiliencia del streaming

La limitación está reconocida en `README.md`: **un corte de conexión a mitad de un tema termina la reproducción**, porque no hay un buffer completo desde el cual reintentar.

Para música de Navidrome implementaría una recuperación acotada:

1. Detectar el corte sin confundirlo con el final natural.
2. Reintentar una cantidad limitada, con backoff.
3. Reabrir usando la posición absoluta y `timeOffset`.
4. Si falla, mostrar el error y recién ahí detener o avanzar según una regla explícita.

Radio en vivo necesita otra política: reconectar sin intentar recuperar una posición temporal. Es una mejora muy visible para el usuario.

### 4. Medir los consumidores que todavía necesitan la biblioteca completa

La paginación está bien encaminada, pero todavía hay consumidores que cargan la lista completa (hoy en [`ROADMAP.md`](ROADMAP.md) §3):

- Agrupación por género.
- Estadísticas.
- Auto-DJ.
- Smart playlists.

También queda como posibilidad reemplazar las portadas por data URI con URLs servidas mediante `assetProtocol` ([`PENDING.md`](PENDING.md) §6).

**No optimizaría a ciegas.** Mediría con tu biblioteca de unas 18.000 pistas y especialmente en el i3. Después atacaría primero agregaciones SQL y consumo de memoria de portadas, si las mediciones lo justifican.

### 5. Proteger las ratings antes de una migración breaking

Las estrellas son el dato que un rescan no puede reconstruir. El propio [`PENDING.md`](PENDING.md) §6 indica que el respaldo automático antes de migraciones todavía queda para una futura migración breaking.

Antes de ese cambio agregaría:

- Backup automático de `library.db`.
- Exportación independiente de ratings.
- Una prueba de migración y restauración.
- Fallo cerrado: si no se puede respaldar, no se migra.

## Qué le falta como producto

Separando funciones realmente pendientes de las que ya están:

1. **Favoritos locales unificados.** Hoy los favoritos son del servidor; está anotado como idea futura en [`PENDING.md`](PENDING.md) §3. Para un reproductor local-first, sería mi próxima función chica de mayor valor.
2. **Autoetiquetado asistido.** Buscar coincidencias, dejar que el usuario elija y recién entonces aplicar el `TagPatch`. Empezaría con MusicBrainz y dejaría VGMdb para cuando su acceso esté resuelto.
3. **Last.fm o ListenBrainz.** Scrobbling, biografía y artistas similares; además habilitaría mejores reglas de Auto-DJ.
4. **Theater Mode.** Una vista de pantalla completa para lo que está sonando: portada, letra, cola y controles. Encaja muy bien con la tecnología que ya tenés.
5. **Sincronización con dispositivos reales.** Hoy la sincronización a carpetas está resuelta; MTP sería el salto de paridad, pero lo pondré detrás de favoritos y auto-tag.

Como mejoras opcionales, no prioritarias: visualizador, plugins DSP LV2 y resampling avanzado. Son interesantes, pero agregan bastante superficie técnica.

## Mi orden recomendado

1. Limpiar documentación.
2. Incorporar e2e al CI.
3. Hacer streaming recuperable.
4. Agregar favoritos locales.
5. Implementar auto-tag y después Last.fm/ListenBrainz.
6. Recién entonces Theater Mode, MTP o DSP avanzado.

**En resumen: la base es buena y amplia; el mayor riesgo no es que falten funciones, sino que el proyecto crezca más rápido que su documentación y su verificación integral.**

Alcance de esta revisión: inspección estática acotada; no ejecuté la aplicación ni las suites de pruebas.
