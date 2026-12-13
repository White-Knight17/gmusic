# Migraciones de `library.db` — reglas y qué se puede perder

> Escrito porque el esquema ya migró una vez (`user_version` 1 → 2) y la próxima
> vez que alguien lo toque tiene que saber **qué es reconstruible y qué no**, y
> cuándo ese cambio obliga a un `feat!` (breaking) en el release.

## El marcador

`library.db` es SQLite (`src-tauri/src/library_db.rs`) y su versión vive en
**`PRAGMA user_version`**; hoy está en **4**. `LibraryDb::open` crea el esquema,
corre `migrate()` y recién después aplica los índices de orden. `migrate()`
evalúa el marcador una vez y aplica los pasos que falten, cada uno con su
versión al final: una base que ya está en 4 se abre sin hacer nada.

La migración 1 → 2 agregó `sort_title` / `sort_artist` / `sort_album` y las
rellenó en **una sola transacción** (con `album_artist` como clave de artista,
que es lo que muestra el rótulo del grupo), y escribió `user_version = 2` al
final. Es el patrón a copiar: **agregar, rellenar en transacción, marcar la
versión última**.

La migración 2 → 3 agregó **`dirs`** (`path TEXT PRIMARY KEY, mtime_ns INTEGER
NOT NULL, dev INTEGER NOT NULL`): una fila por carpeta que recorrió el último
escaneo, con el `mtime_ns` que tenía la carpeta cuando se listaron sus entradas
y el `st_dev` del sistema de archivos donde vive. La tabla se crea y se marca
`user_version = 3` en **una transacción**; las filas existentes —y con ellas las
estrellas— no se tocan.

La migración 3 → 4 separó las **dos** cosas que la 2 → 3 había mezclado, y en
consecuencia **reconstruye `dirs`** (`DROP` + `CREATE`, misma forma) y crea
**`roots`**:

| Tabla | Quién la escribe | Para qué |
|---|---|---|
| `dirs` | un recorrido **completo cuya identidad se pudo comparar** (podó o no) | caché del chequeo rápido de arranque y **autoridad del `dev` por carpeta**: `path`, `mtime_ns`, `dev` por carpeta recorrida |
| `roots` (`path`, `dev`, `mtime_ns`, `files`) | un recorrido completo: el **manual** reemplaza el conjunto; el **automático** sólo agrega la raíz que no tenía registro y que encontró archivos | identidad de cada raíz configurada; es lo que el pase automático no puede reescribir |

El motivo de la separación es un borrado reproducido: un pase **bloqueado**
seguía escribiendo `dirs` con el `dev` que veía —el del padre, con el disco
desmontado—, así que un arranque después un archivo suelto en el punto de
montaje desactivaba la condición (d), el `dev` ya coincidía y el prune borraba
las filas del disco. La identidad tiene que sobrevivir a un pase bloqueado; la
caché del walk no.

El `DROP` de `dirs` no es un capricho: el build v3 anterior escribió la tabla
**sin** `dev` sobre el mismo marcador 3, así que una base v3 no se distingue de
una actual por la versión y leerla fallaba (`no such column: dev`) en cada pase
—nada se borraba, pero las bajas nunca llegaban al catálogo—. `dirs` es caché
reconstruible, así que reconstruirla es todo el arreglo: arranca **vacía**, el
primer arranque paga un walk y escribe `roots`. La migración 2 → 3 sigue
funcionando y una base 2 pasa por 3 y 4 en la misma apertura. Sigue siendo **no
breaking**: `tracks` y `ratings` no se tocan, y un binario viejo ignora las
tablas que no conoce.

## Qué se puede reconstruir y qué no

| Dato | Dónde vive | ¿Se reconstruye? |
|---|---|---|
| Pistas y tags (`tracks`) | `library.db` | **Sí**: un re-escaneo los vuelve a leer de los archivos |
| Claves de orden (`sort_*`) | `library.db` | **Sí**: se recalculan desde los tags |
| **Estrellas (`ratings`)** | `library.db` | **NO. Es dato del usuario**: no está en los tags y ningún re-escaneo lo devuelve |
| Carpetas escaneadas (`dirs`) | `library.db` | **Sí**: un recorrido completo la reemplaza por lo que caminó; si está vacía o falta, el arranque paga un recorrido completo y nada más |
| Identidad de raíces (`roots`) | `library.db` | **Sí**: la escribe un recorrido completo —el manual reemplaza, el automático sólo agrega una raíz sin registro—; si falta, el primer arranque la graba y las condiciones de la poda siguen cubriendo un disco ausente |
| Playlists y smart playlists | `playlists.json` / `smart_playlists.json` | No, pero la migración de la base no las toca |
| Stats, skips, bookmarks, progreso de podcasts | `*.json` (0600) | No, y tampoco las toca |
| Portadas cacheadas (thumbs) | `~/.cache/…/covers/thumbs` | Sí: se regeneran |

`dirs` es **caché, no dato**: perderla cuesta tiempo de arranque (un walk), no
biblioteca. `roots` también es caché (se reconstruye con un walk), pero es la
caché que **protege** los datos: por eso vive aparte y no la toca ni un pase
bloqueado ni un walk incompleto. Por eso sus migraciones son agregados y no
breaking.

Las dos tablas son lo que hace segura la poda. Las reglas de escritura, una por
resultado del pase (`ScanMode` decide, no lo que el walk parece):

| Resultado del pase | `dirs` | `roots` | prune |
|---|---|---|---|
| **arranque automático** (`ScanMode::Startup`), walk completo y comparable | se reemplaza | sólo se **agrega** una raíz sin registro que encontró archivos; nunca se reescribe | **nunca** |
| **arranque automático**, walk incompleto (`failed > 0`: carpeta ilegible, symlink colgando) | **se vacía** | intacta | no |
| **arranque automático**, walk completo pero bloqueado | intacta | intacta | no |
| **escaneo manual** (`ScanMode::Full`), walk completo y comparable | se reemplaza | se **reemplaza** (el usuario afirma "esta es mi biblioteca ahora") | sí |
| **escaneo manual**, walk incompleto | **se vacía** | intacta | no |
| **escaneo manual**, walk completo pero bloqueado | intacta | intacta | no (y el motivo queda en el log) |

`remove_missing` tiene **un solo llamador** (`library::prune_rows`) y ese llamador
lo primero que hace es rechazar un pase automático: borrar no se decide por cómo
se ve el walk, porque una pasada que cumpliera todas las condiciones seguiría
borrando una biblioteca que nadie pidió tocar. Un arranque que borra es una
superficie de pérdida de datos que no hace falta; **el escaneo manual es la
afirmación del usuario**.

El escaneo manual pruna sólo con un recorrido **completo** (`failed == 0`: sin
carpetas ilegibles ni subárboles inalcanzables) y **con la identidad
coincidente**: cada carpeta registrada en `dirs` que cuelga de una raíz
configurada sigue existiendo y en el mismo `dev` —el `dev` por carpeta de `dirs`
es la autoridad para un montaje anidado: si cambió, ese subárbol no es el mismo
árbol y sus filas no están borradas, están ausentes—. Una raíz que de golpe no
encuentra **ningún** archivo mientras la base todavía tiene filas bajo su
prefijo tampoco pruna. Las raíces se comparan en **una sola forma léxica**
(`library::normalize_root`): separador final, separadores dobles, `.` y `..` se
resuelven **sin tocar el disco**, y un symlink **nunca** se resuelve — la clave es
la ruta bajo la que están guardados `tracks` y `ratings`, así que canonicalizar
una carpeta configurada por enlace renombraría las filas y dejaría huérfanas las
estrellas, que ningún re-escaneo reconstruye. Un `.../disk/` escrito a mano
construía el prefijo `.../disk//`, que no matchea ninguna fila y desactivaba la
condición de raíz vacía. Un walk
parcial **vacía** `dirs` en vez de reemplazarla, para que el arranque siguiente
no conteste "no cambió nada" con un conjunto que nunca vio esos subárboles:
correctitud antes que velocidad.

Precio explícito de la política: una baja que un arranque ve no llega al
catálogo hasta el próximo escaneo manual (o el que dispara el watcher, que
fuerza la pasada); mientras tanto el chequeo rápido contesta con el catálogo que
tiene. Es el intercambio que se eligió a cambio de que ningún arranque borre.

La consecuencia práctica: **perder `library.db` cuesta las estrellas**, no la
biblioteca. Por eso la regla de abajo no es ceremonia.

## Cuándo un cambio de esquema es breaking

- **Menor (no breaking)**: agregar una tabla o una columna con `DEFAULT`,
  agregar un índice, o re-rellenar una columna derivada — lo que hace un
  binario viejo sobre la base nueva es ignorar lo que no conoce.
- **Breaking (`feat!:` → major)**: **renombrar, quitar o reinterpretar** una
  columna, o cambiar la codificación de un valor guardado (por ejemplo, otro
  criterio de `sort_key`). Ahí una versión anterior **no puede leer** la base y
  el usuario que baja de versión se queda sin biblioteca y sin estrellas.

Marcar breaking de más también tiene costo: quema el número mayor y le miente
al CHANGELOG. La prueba es concreta — *¿un binario de la versión anterior puede
abrir esta base?* Si la respuesta es sí, no es breaking.

## Antes de una migración breaking

1. **Copiar la base**: `library.db` → `library.db.bak-v<n>` en el mismo
   directorio, antes de tocar nada. Hoy `migrate()` **no** lo hace; si se
   escribe la próxima migración breaking, esto va primero.
2. **Volcar las estrellas** a un JSON con fecha (`ratings.backup-<v>.json`,
   0600) usando el formato que el importador de `ratings.json` ya sabe leer.
   Es barato y es lo único que no se puede regenerar.
3. **Correr todo en una transacción** y escribir `user_version` **solo** si
   terminó bien.
4. **Nunca arrancar con la biblioteca vacía en silencio** si la migración falla:
   conservar el archivo viejo y devolver el error a la UI. Un arranque "limpio"
   después de un fallo es indistinguible de un usuario que perdió las estrellas.

## Verificación que ya existe

`library_db.rs` tiene tests de las migraciones (agregado de columnas, relleno y
`user_version`), incluido el ida de 2 → 3 y 2 → 3 → 4 con filas reales (una pista
y una estrella), el de una base ya en 4 que se abre sin migrar nada y el de una
base v3 escrita **sin** `dev` en `dirs` (el build anterior) que se reconstruye y
sigue propagando bajas. L191/L192 del logbook documentan el cambio 1 → 2 con su
evidencia y `odd/tasks/library-quick-scan.md` el 2 → 3 y el 3 → 4. La próxima
migración lleva su test de ida (base v<n> → v<n+1> con filas reales, no vacías)
y, si es breaking, uno que pruebe que el respaldo se creó antes de escribir.
