# Pendientes y decisiones abiertas

> Sólo lo que **sigue abierto**: decisiones por tomar, trabajo genuinamente
> pendiente y posibilidades anotadas con evidencia. Lo que ya se hizo y lo que
> describe versiones cerradas está en [`history/`](history/README.md); el plan
> de trabajo futuro está en [`ROADMAP.md`](ROADMAP.md).

## Registro — cerrado, no es trabajo pendiente

- **Auto-actualización: implementada** (`tauri-plugin-updater` en
  `src-tauri/Cargo.toml`, `createUpdaterArtifacts` en `src-tauri/tauri.conf.json`,
  `src-tauri/src/updates.rs`, La decisión
  de 2026-11-17 que la descartaba se revirtió; su historia está en
  [`history/decisions-3.x.md`](history/decisions-3.x.md) §1.
- **CD ripping: implementado** (`src-tauri/src/cdrip.rs`, UI en
  `src/app/api/cdrip.ts`). El descarte anterior está en
  `history/decisions-3.x.md` §2.
- **Letras en los tags: no**, por decisión del usuario: la letra vive en el
  `.lrc` al lado del tema y el pipeline no se toca (`history/decisions-3.x.md` §3).
- **Un backup que lleve las estrellas: implementado** (campo `ratings` del
  `Bundle` en `src-tauri/src/backup.rs`, `ratings::merge_from_bundle` en
  `src-tauri/src/ratings.rs`, glue en `backup_write`/`backup_restore`; contrato en
  [`STORAGE.md`](STORAGE.md#7-contrato-de-backup-y-restauración) §7 
  Restaurar es **merge**: una ★ que no viene en el bundle sobrevive, una que está
  en los dos lados toma el valor del bundle, y las entradas inválidas se saltean
  sin abortar el restore. El ítem que lo pedía salió de §5.
- **Favorito (♥) propio: implementado** — tal como lo pedía la idea anotada, sin
  tags ni escritura en los archivos: sidecar `favorites.json` (0600) con
  `local_favorites` / `set_local_favorite` (`src-tauri/src/favorites.rs`,
  `commands/local.rs`), el ♥ en la barra de reproducción y en el menú de fila
  actuando sobre la selección (`src/app/api/favorites.ts`), y la vista
  *Favoritos* con los dos grupos *De este equipo* y *Del servidor*, cada uno con
  su tabla y sus acciones (`src/app/views/favorites/`).

## 1. Bandeja en el Flatpak — falta la librería en el runtime

`org.gnome.Platform` no trae `libayatana-appindicator3`; la app ya **no se cae**
por eso (`isolate_tray` en `src-tauri/src/lib.rs`), pero el Flatpak queda sin
icono de bandeja.

Para tenerlo: módulo `libayatana-appindicator` (con `libayatana-indicator` y
`libdbusmenu`) en `flatpak/io.github.whiteknight17.gmusic.json`. No se agregó
porque no se puede construir ni verificar en el entorno de desarrollo; el permiso
del bus (`--talk-name=org.kde.StatusNotifierWatcher`) ya está concedido.

## 2. Multicanal y passthrough por HDMI — espera hardware (receptor/AVR)

El código está completo (downmix 5.1→estéreo documentado, canales nativos
validados contra el device, passthrough AC-3/DTS detrás del gate IEC958). Lo que
falta es un **receptor HDMI** para verificarlo: en esta máquina ningún PCM
anuncia `IEC958_SUBFRAME_LE` y el único HDMI conectado (el monitor) es estéreo y
llega a 48 kHz.

El procedimiento completo, con los comandos y el criterio de cierre, está en
[`HDMI-PASSTHROUGH-PRUEBA.md`](HDMI-PASSTHROUGH-PRUEBA.md). Único cambio de
código pendiente para probar un AC-3 desde la app: agregar `.ac3`/`.dts` a
`library.rs::SUPPORTED_EXTENSIONS`.

## 3. Autoetiquetado (auto-tag) — en investigación

MusicBee usa **dos bases de datos** para etiquetar. El usuario conoce bien
**VGMdb** (bandas sonoras de juegos/anime) y va a registrarse para probar su API.

**Estado**: el usuario investiga la API y las credenciales. Del lado nuestro el
trabajo sería: un cliente de búsqueda por álbum/artista y por pista; una pantalla
de resultados para **elegir** el match y la portada (en MusicBee el auto-tag es
una propuesta, no un volcado); escribir con el mismo `TagPatch` del editor; y
cachear resultados por álbum para no golpear la API en cada pista.

**Nota de realidad**: VGMdb no tiene API pública oficial; existen wrappers no
oficiales y el HTML es parseable. Antes de construir, confirmar qué devuelve
exactamente y bajo qué condiciones de uso.

## 4. Deezer como fuente de metadatos — posibilidad sin compromiso

Usar `api.deezer.com` (sin cuenta, sin token) para **portada, año y género** de
álbumes locales incompletos, con el mismo criterio del auto-tag: sugerir, no
volcar. No requiere iframe ni memoria extra. La evaluación completa de Deezer
como reproductor está en [`history/decisions-3.x.md`](history/decisions-3.x.md) §7.

## 5. Posibles implementaciones con evidencia (sin compromiso)

Ideas identificadas con costo medido, **no acordadas**. Se listan para no
redescubrirlas, no como deuda.

- **Keyset (bookmark) en vez de `OFFSET`.** Medido: con el índice sobre las
  claves de orden una página cuesta 0,17 ms y los offsets profundos 1,1 ms; el
  costo real de `OFFSET` hoy es el corrimiento cuando el conjunto cambia, y eso
  ya está cubierto con dedupe + reinicio por cambio de total
  (`ui/collection/page-merge.ts`). El bookmark exigiría comparación por tuplas
  con `NULL` en disco/pista y direcciones mixtas en el orden plano, y usar
  `COALESCE` para resolverlo **invalida el índice** que da esos 0,17 ms. No se
  descarta: se postpone con esta evidencia.
- **Respaldo y volcado de estrellas antes de una migración breaking.** Hoy
  `migrate()` no respalda (`src-tauri/src/library_db.rs`): la política escrita
  está en [`DB-MIGRATIONS.md`](DB-MIGRATIONS.md), y el respaldo automático de
  `library.db` más un volcado independiente de ratings llegan con esa migración,
  con fallo cerrado (si no se puede respaldar, no se migra).
- **Portadas por URL en vez de data URI.** Con las miniaturas de 300 px ya
  generadas y cacheadas por hash, el paso siguiente es servirlas por
  `assetProtocol` (scope angosto al directorio de thumbs) y que el `<img>` cargue
  por URL: menos strings en JS y caché propia de WebKit. MusicBee hace
  exactamente eso con `Artist Pictures/Thumb`. No hace falta para la memoria
  actual; sí el día que la grilla muestre muchos más álbumes a la vez.
- **Reconstruir el índice de CodeGraph.** El índice del checkout lo construyó
  CodeGraph **v1.6.2** mientras el motor instalado es **v1.6.4** (`codegraph
  status` lo advierte: *"Index was built by v1.6.2; re-index to pick up this
  engine's improvements"*), así que las consultas estructurales se pierden
  símbolos que sí existen. Es un `codegraph index` local de una sola vez, no
  trabajo del producto, y no toca `docs/`.
- **Tema del ruido de `libayatana-appindicator`.** La variante `-glib` no está
  soportada por `libappindicator-sys`, y Tauri activa `tray-icon` con la feature
  `libappindicator` de forma fija (las features de Cargo son aditivas). Sólo
  queda esperar a que upstream migre, o forzar un fork; se documenta como ruido
  esperado en `AGENTS.md`.

## 6. Límites aceptados — no son trabajo

Dos límites del editor de etiquetas se quedan como están porque el "arreglo"
sería inventar un mapeo que lofty no tiene: **MP4 no mapea el sello**
(`TPUB`/`PUBLISHER` sí funcionan en ID3v2/Vorbis) e **ID3v2 relee 0** al vaciar
el número de pista dejando su total. Detalle y tests que los pinnean:
[`history/decisions-3.x.md`](history/decisions-3.x.md) §5.