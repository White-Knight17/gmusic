# Guía de usuario — G-Music

Reproductor de música local para Linux con acceso a Navidrome (Subsonic API).

## Primer arranque

1. **Conectar el server** (opcional): la app abre en la pestaña **Conectar**. Si la cerraste, la reabrís con el **+** de la barra de pestañas. URL estilo `navidrome.example.com:4533` (el `http://` se agrega solo y también acepta `host:puerto`), usuario y contraseña. Las credenciales quedan en `~/.config/io.github.whiteknight17.gmusic/config.json` con permisos 0600.
2. **Elegir tu música**: en **Archivos locales** → *Elegir carpeta*, o **Ajustes → Biblioteca → Carpeta de música**. Podés agregar varias carpetas y se escanean como una sola biblioteca. El escaneo es local; nada se sube.

## Navegación

La app se maneja con **barra de menús** (Archivo · Editar · Ver · Controles · Herramientas · Ayuda), **pestañas de vistas** arriba y **sin sidebar global**: cada panel trae su propio riel (el de artistas vive adentro del panel). El **+** de la barra de pestañas abre las vistas cerradas y `Ctrl+W` cierra la activa. El panel derecho (Cola · Info del tema · Letras · Carátula) se mueve a la derecha, a la izquierda o se oculta desde `Ver`.

| Pestaña | Qué hace |
|---|---|
| Conectar | Conexión al servidor y conexiones guardadas |
| Servidor Navidrome | Biblioteca del server: artistas → álbumes (con discos) → tracks. Si el server expone varias carpetas, aparece un selector arriba (se recuerda entre sesiones) |
| Archivos locales | Tu biblioteca, en tres modos: **Tabla** (lista ordenable con filtros por columna y column browser), **Navegar** (riel de artistas + bloques de álbum en dos columnas) y **Álbumes** (los mismos bloques con el switch *Bloques \| Portadas*; un click selecciona, doble click reproduce). En el riel podés sumar artistas con Ctrl+click o seleccionar un rango con Shift; **Reproducir álbumes de artistas** arma la cola con todos sus álbumes en el orden visible. Al abrir una portada con el botón de info, el expander muestra título, duración total, cantidad de temas y *Agregar a lista*. |
| Bandeja de entrada | Los archivos más nuevos de tus carpetas, con lo ya procesado fuera del camino |
| Listas | Listas del server, del dispositivo y listas inteligentes |
| Favoritos | Los ♥ de este equipo y los ★ del server, cada grupo sólo si tiene entradas |
| Radio | Directorio abierto de Radio Browser + tus emisoras: en este equipo o en el servidor |
| Internet | **Audius** (tendencias y búsqueda, tracks completos, sin cuenta) y **SoundCloud** opt-in con tu client_id (nunca descarga; un recorte *SNIP* se marca como preview) |
| DJ | Dos platos enfrentados con crossfader, corte de graves por plato y piloto automático; cada plato tiene su propia lista, su seek y **la forma de onda del archivo** (sin picos — un stream, o un formato que nada decodifica — la tira vuelve a ser la barra simple) |
| Estadísticas | Historial de reproducción y contadores de skip |
| Podcasts | Feeds RSS locales (Navidrome no tiene podcasts) |
| Ajustes | General · Reproductor · Atajos · Audio · Biblioteca · Internet · Apariencia. Las reglas de **Auto-DJ** están en Reproductor; se inicia y se detiene desde **Controles → Auto-DJ**, y lo que encolaría se ve en la propia cola |

## Preferencias (Ajustes)

`Ctrl+O` abre **Ajustes** —también **Archivo → Preferencias…**, **Editar → Preferencias…** y la
pestaña *Ajustes*—: un riel de categorías a la izquierda (General · Reproductor · Atajos · Audio ·
Biblioteca · Internet · Apariencia) y las tarjetas de esa categoría a la derecha. La app recuerda
en qué categoría quedaste (`gm.prefsSection`).

Las tarjetas que ya se explican en otra sección se enlazan acá en vez de repetirse:

| Categoría | Tarjeta | Qué resuelve |
|---|---|---|
| General | Conexiones guardadas | Cambiar de servidor o borrar perfiles ([Entre sesiones](#entre-sesiones)) |
| General | Carpeta de música | Las carpetas de tu biblioteca ([Primer arranque](#primer-arranque)) |
| General | Copia de seguridad | Guardar y restaurar el estado ([abajo](#copia-de-seguridad-y-restauración)) |
| General | Acerca de | Versión, buscar actualizaciones y *Ver novedades* ([Actualizaciones](#actualizaciones)) |
| Reproductor | Reproducción | Si ffmpeg está disponible, ReplayGain y crossfade ([ReplayGain](#replaygain), [Crossfade](#crossfade)) |
| Reproductor | Auto-DJ | Las reglas del DJ ([abajo](#auto-dj)) |
| Reproductor | Apagado automático | Qué hace la app al terminar la cola ([abajo](#apagado-automático)) |
| Reproductor | Skip Track | Saltear temas cortos o muy salteados ([abajo](#skip-track)) |
| Reproductor | Scrobbling | Mandar lo escuchado a Navidrome ([Herramientas](#herramientas)) |
| Audio | Dispositivo de salida | Dispositivo, sample rate, exclusivo y volumen ([abajo](#dispositivo-de-audio-y-volumen)) |
| Audio | Ecualizador | 10 bandas, pre-amp y presets ([Ecualizador](#ecualizador)) |
| Biblioteca | Mejor valorados | El umbral de ★ del navegador de columnas ([Herramientas](#herramientas)) |
| Biblioteca | Portadas de álbum | Buscar la portada online sin tocar los archivos ([Carátulas online](#carátulas-online)) |
| Biblioteca | Jerarquía de tags | Agrupar géneros bajo un padre ([abajo](#jerarquía-de-tags)) |
| Biblioteca | Sincronizar a un dispositivo | Copiar la biblioteca a otra carpeta ([abajo](#sincronizar-a-un-dispositivo)) |
| Biblioteca | Organizar archivos | Mover y renombrar con plantilla ([Herramientas](#herramientas)) |
| Atajos | Atajos | Reasignar combinaciones ([abajo](#atajos)) |
| Internet | Internet | `client_id` de SoundCloud y el aviso de actualizaciones ([abajo](#client_id-de-soundcloud)) |
| Apariencia | Apariencia | Tema, barra de reproducción y pintado ([abajo](#apariencia)) |

### Auto-DJ

- **Se inicia y se detiene desde Controles → Auto-DJ**, no desde acá: esta tarjeta sólo fija las
  reglas. La previsualización es tu propia cola, así que no hay una tabla aparte.
- **Tamaño inicial de la lista** (1–100, 15 de fábrica): cuántos temas encola al arrancar.
- **Mantener** (0–50, 5 de fábrica): cuántos temas futuros vuelve a dejar en la cola a medida que
  avanza la reproducción.
- **Modo de selección**: *aleatorio* (eligiendo por tema, álbum o artista), *preferir mejor
  puntuados* (usa las ★ de la biblioteca) o *Distinto ←→ preferir el mismo artista* (un solo mando
  de −100 a +100). *Preferir agregados recientemente* está deshabilitado a propósito: la
  biblioteca no guarda una fecha de alta confiable.
- **Espera antes de repetir el mismo artista** (0–20 temas).
- El origen es siempre tu biblioteca local: no consulta ningún servicio online, y los temas que
  pasaron el límite de **Skip Track** quedan fuera de sus elecciones.

### Apagado automático

- **Cuando termina la cola**: *Nada*, *Detener la reproducción* o *Cerrar G-Music* (cierra la
  ventana; si el cierre falla, detiene la música).
- **O después de N minutos de reproducción** (0–600; 0 = off). El conteo corre **sólo mientras el
  audio avanza**: si pausás, el conteo se detiene y el tiempo en pausa no suma.
- Las dos condiciones son independientes: puede apagar por minutos aunque todavía falte cola.

### Skip Track

- **Saltear temas más cortos que N segundos** (0–600; 0 = off): al empezar un tema más corto, salta
  solo al siguiente. Hay un tope de 20 saltos automáticos seguidos, para no recorrer la biblioteca
  entera de un tirón.
- **Saltear después de N saltos manuales** (0–20; 0 = off): un *siguiente* en el primer cuarto del
  tema cuenta como salto y se guarda por archivo (`skips.json`). Pasado el límite, ese tema deja de
  aparecer en las elecciones del **Auto-DJ**.
- Sólo se registran **archivos locales**: un tema del server no tiene fila propia donde contar.

### Dispositivo de audio y volumen

- **Dispositivo de salida**: la lista trae cada dispositivo con su frecuencia y sus canales
  (`nombre · 48 kHz · 2 canales`); la primera opción es el *Predeterminado del sistema*.
- **Usar el sample rate del archivo**: en modo compartido se le pide al dispositivo la frecuencia
  del tema que suena. Si otro programa tiene el dispositivo tomado, el sistema puede remuestrear
  igual, y la línea de estado lo dice: `pedido 44.1 kHz`, `el sistema está remuestreando` o
  `frecuencia del archivo respetada`.
- **Modo exclusivo (bit-perfect)**: abre el dispositivo ALSA directo (`hw:`) con la frecuencia y la
  profundidad del archivo —sin remuestreo, sin dither y sin volumen por software— y se aplica
  **por tema**, nunca a mitad de canción. Sus consecuencias están escritas en la tarjeta: el
  volumen de la app queda fijo en 1.0, el EQ, el auto-EQ y el crossfade se desactivan, y mientras
  suena ningún otro programa puede usar el dispositivo.
- Si PipeWire tiene tomado el dispositivo, la tarjeta muestra el `hw:` que iba a abrir, el error y
  un botón **Volver a modo compartido**; la música sigue sonando en compartido.
- **Volumen de la app**: 0–100 % en pasos de 5. Es volumen por software, así que se deshabilita en
  exclusivo (ahí manda el DAC).
- Las preferencias de salida se guardan en `config.json`, al lado de la conexión —que es el archivo
  que las persiste—; sin conexión guardada valen para esta sesión y la tarjeta lo avisa.

### Jerarquía de tags

- Una regla por línea: `Rock: Punk, Hardcore`. El padre agrupa **y** filtra (un filtro por `Rock`
  trae también a sus hijos), y los tags de los archivos no se tocan nunca.
- **Guardar jerarquía** la deja en `gm.genreGroups` y la biblioteca la recarga en ese momento
  (`local-view.component.ts:2702`); no hace falta reiniciar.

### Sincronizar a un dispositivo

- **Plantilla de carpetas**: usa la misma que **Organizar archivos** (`{artist}`, `{album_artist}`,
  `{album}`, `{title}`, `{track}`, `{disc}`, `{year}`, `{genre}`, `{ext}`); de fábrica
  `{album_artist}/{album}/{track} - {title}.{ext}`.
- **Elegir carpeta y sincronizar…** pide el destino (teléfono, tarjeta SD, pendrive), dice cuántos
  archivos va a copiar y copia. Lo que ya está con el mismo tamaño se saltea, y la biblioteca
  origen **sólo se lee**: no se mueve ni se reetiqueta nada.
- Al terminar informa el resumen: copiados, salteados y fallidos.
- La plantilla se guarda en `gm.syncTemplate` y es la misma que usa **Enviar al dispositivo…** del
  menú de fila ([Herramientas](#herramientas)).

### Copia de seguridad y restauración

- **Guardar copia…** escribe un único JSON con `version`, `created_at`, los archivos de estado que
  existan (playlists, smart playlists, reproducciones, saltos, marcadores, EQ, podcasts y su
  progreso, bandeja, emisoras, el último plan de organizar…), **todas** las preferencias `gm.*` del
  webview y **las ★** de la biblioteca. La contraseña del servidor y el `client_id` de SoundCloud
  nunca se incluyen, y un archivo ausente no rompe la copia.
- **Restaurar desde archivo…** escribe sólo los nombres de esa lista blanca, siempre con permisos
  0600, no borra nada que no venga en el bundle y al terminar pide reiniciar la app.
- **Las ★ se suman, no se reemplazan.** Restaurar aplica las estrellas que vienen en la copia: una ★
  que pusiste **después** del backup no está ahí y se queda como está, una que está en los dos lados
  toma el valor del bundle, y una entrada inválida del JSON (`0`, `6`, ruta vacía o en blanco) se
  saltea sin abortar el restore. El aviso al terminar dice cuántos archivos y cuántas ★ se
  aplicaron. Una copia anterior a este cambio no trae estrellas y se restaura igual, sin tocar
  ninguna. El contrato completo está en
  [STORAGE.md §7](STORAGE.md#7-contrato-de-backup-y-restauración).

### client_id de SoundCloud

- **`client_id` de SoundCloud**: el de tu propia app (soundcloud.com/you/apps). Se guarda en
  `soundcloud.json` con permisos sólo para tu usuario y se envía únicamente a SoundCloud; **Borrar**
  lo apaga en esta máquina hasta que pegues otro.
- Sin `client_id`, la búsqueda de SoundCloud en **Internet** queda apagada; Audius no necesita nada.
- En la misma tarjeta vive *Buscar actualizaciones al iniciar* ([Actualizaciones](#actualizaciones)).

### Atajos

- **Cambiar** pone la fila en espera (*Presioná una tecla…*) y la próxima combinación que toques
  queda asignada; **Esc** cancela y mientras espera los atajos globales callan. **Restablecer**
  devuelve una acción a su valor de fábrica y **Restaurar todos** devuelve todas.
- Reasignar deja **una** combinación: las acciones que de fábrica traen dos (Space y Ctrl+P, → y J,
  ← y K, `=` y `+`) quedan con la que elijas.
- Se guardan en `gm.hotkeys`. No disparan mientras escribís en un campo, ni se comen las flechas o
  el espacio cuando un control con foco los está usando.
- La tabla completa, con la combinación de fábrica de cada acción, está [abajo](#tabla-completa-de-atajos).

### Apariencia

- **Tema**: los 27 esquemas de la app; el elegido se aplica al instante y sobrevive reinicios.
- **Barra de reproducción**: *Forma de onda* o *Barra simple* ([Reproducción](#reproducción)).
- **Pintado**: cómo dibuja WebKit —*Automático (GPU)*, *GPU (acelerado)* o *Software (compatible)*—,
  con lo que detectó y lo que está pintando ahora. Cambiarlo **necesita reiniciar** y la tarjeta
  ofrece *Reiniciar ahora*; por qué existe cada modo está en [RENDERING.md](RENDERING.md).

### Tabla completa de atajos

Las 23 acciones, con su combinación de fábrica. Cualquiera se reasigna en **Atajos** (arriba).

| Acción | Combinación de fábrica | Dónde aplica |
|---|---|---|
| Reproducir / pausa | Space · Ctrl+P | La cola actual, desde cualquier vista |
| Tema siguiente | → · J | Avanza la cola (respeta crossfade) |
| Tema anterior | ← · K | Vuelve al anterior (nunca cruza) |
| Subir volumen | = · + | +5 % del volumen de la app |
| Bajar volumen | - | −5 % del volumen de la app |
| Aleatorio | S | Enciende/apaga el orden aleatorio de la cola |
| Repetir | R | Cicla off → repetir todo → repetir uno |
| Buscar en la biblioteca | / | Enfoca el buscador global |
| Filtrar temas locales | F | Enfoca el filtro de Archivos locales; si la vista no lo tiene, abre Archivos locales |
| Asistente de reproducción | Alt+J | Abre o cierra el Asistente |
| Preferencias | Ctrl+O | Abre o cierra Ajustes |
| Marcar esta posición | Ctrl+B | Guarda un marcador en la posición del tema que suena (`bookmarks.json`) |
| Atajos de teclado | ? | Muestra u oculta el overlay con esta lista |
| Salir | Ctrl+Q | Cierra la ventana |
| Abrir una pestaña nueva | Ctrl+T | Abre el menú **+** de la barra de pestañas |
| Cerrar la pestaña actual | Ctrl+W | Cierra la pestaña activa |
| Seleccionar todas las pistas visibles | Ctrl+A | La lista o grilla que tiene el foco (bibliotecas, álbum, radio…) |
| Editar las etiquetas de lo que suena | Alt+Enter | Abre el editor de tags del tema actual; sólo archivos locales |
| Calificar con 1 estrella | Alt+1 | Puntúa el tema que suena; sólo archivos locales, y no escribe en el archivo |
| Calificar con 2 estrellas | Alt+2 | Ídem 1★ |
| Calificar con 3 estrellas | Alt+3 | Ídem 1★ |
| Calificar con 4 estrellas | Alt+4 | Ídem 1★ |
| Calificar con 5 estrellas | Alt+5 | Ídem 1★ |

Las dos primeras columnas se generan desde el código; la tercera es la lectura de una rama por
acción en `runHotkey` (`src/app/app.component.ts:622-703`).

```bash
# Acción (etiqueta de la UI) y combinación de fábrica; una fila por acción: 23
python3 - <<'PY'
import re
src = open('src/app/ui/hotkeys.ts', encoding='utf-8').read()
es  = open('src/app/i18n/es.ts', encoding='utf-8').read()
labels = dict(re.findall(r"'hotkey\.(\w+)': '([^']*)'", es))
display = {'ArrowLeft': '←', 'ArrowRight': '→', 'ArrowUp': '↑', 'ArrowDown': '↓', 'Escape': 'Esc'}
block = src.split('DEFAULT_HOTKEYS: Record')[1].split('};')[0]
for action, raw in re.findall(r"^  (\w+): \[([^\]]+)\]", block, re.M):
    combos = ' · '.join(display.get(c.strip().strip("'"), c.strip().strip("'")) for c in raw.split(','))
    print(f"| {labels[action]} | {combos} |")
PY

# Y el conteo tiene que dar 23
n=$(grep -cE "^  \| '[A-Za-z0-9]+';?$" src/app/ui/hotkeys.ts); echo "$n"
```

### De dónde sale cada tarjeta

Para que nada de lo de arriba haya que creerlo: la tarjeta, y el comando o la clave que la
persiste.

| Tarjeta | Dónde vive la tarjeta | Comando / clave que la persiste |
|---|---|---|
| Auto-DJ | `src/app/views/settings/settings-view.component.html:234` | `gm.autoDjInitial`, `gm.autoDjMaint`, `gm.autoDjSep`, `gm.autoDjSel`, `gm.autoDjMix` (`src/app/api/playback-settings.ts:61-68`); el piloto, en `src/app/api/player.ts:794-896` |
| Apagado automático | `settings-view.component.html:309` | `gm.shutdownMode` (`playback-settings.ts:75`), `gm.shutdownMinutes` (`:78`); ejecución en `src/app/api/player.ts:160-175`, conteo en `:240-252` |
| Skip Track | `settings-view.component.html:331` | `gm.skipShort` (`playback-settings.ts:71`), `gm.skipAfter` (`:72`); el contador por archivo, `bump_track_skip` (`src-tauri/src/commands/settings.rs:127`) |
| Dispositivo de audio y volumen | `settings-view.component.html:359` | `list_audio_devices`, `audio_status`, `set_audio_output` (`commands/settings.rs:325`, `:336`, `:371`) y `set_volume`; `gm.exclusive` (`playback-settings.ts:22`), `gm.volume` (`:34`) |
| Jerarquía de tags | `settings-view.component.html:535` | `gm.genreGroups` (`src/app/api/tag-hierarchy.ts:11`) |
| Sincronizar a un dispositivo | `settings-view.component.html:551` | `plan_device_sync` / `apply_device_sync` (`commands/settings.rs:33`, `:51`); `gm.syncTemplate` (`src/app/api/sync-settings.ts:8`) |
| Copia de seguridad y restauración | `settings-view.component.html:72` | `backup_write` / `backup_restore` (`commands/settings.rs:64`, `:88`); la lista blanca, `src-tauri/src/backup.rs:14-27`; las ★, `ratings::merge_from_bundle` (`src-tauri/src/ratings.rs:101`) |
| `client_id` de SoundCloud | `settings-view.component.html:632` | `soundcloud_client_id` / `set_soundcloud_client_id` (`commands/settings.rs:166`, `:171`) |
| Atajos | `settings-view.component.html:605` | `gm.hotkeys` (`src/app/ui/hotkeys.ts:85`), con `rebind` (`:198`) y `reset` (`:203`) |
| Apariencia | `settings-view.component.html:670` | `renderer_status` / `set_renderer_preference` (`commands/settings.rs:403`, `:411`); `THEMES` (`src/app/theme/theme.service.ts:40`) |

## Reproducción

- Click en una fila reproduce la lista desde ese punto.
- Barra inferior: **⏮ ⏸/▶ ⏭ ⏹**, **🔀 shuffle**, **🔁/🔂 repeat**, **♥** (el favorito del tema local que suena — con un tema del server, una radio o un podcast no aparece), progreso clickeable para seek, volumen.
- El progreso dibuja la **forma de onda del tema que suena** (una consulta por archivo, cacheada durante la sesión) y el click y las flechas para el seek siguen igual. Con un tema del server, una radio, un podcast en streaming o un formato que nada decodifica, la barra vuelve a ser la sólida de siempre: nunca una onda inventada. **Ajustes → Apariencia → Barra de reproducción** elige entre *Forma de onda* y *Barra simple*; los platos del DJ no cambian.
- **Aleatorio** reordena la cola de verdad: al apretar 🔀 los temas que todavía no sonaron se mezclan y la lista los muestra en ese orden (el tema que suena no se mueve), así que lo que se ve es lo que va a sonar. Al apagarlo, lo que queda vuelve al orden en que lo encolaste; lo ya reproducido conserva su lugar.
- En la cola de **Archivos locales** se siguen viendo todos los temas: los ya reproducidos quedan atenuados, el actual se marca y los próximos conservan su orden. La lista tiene scroll propio; la cola de Navidrome sigue mostrando solo lo que viene.
- Atajos: **Ctrl+P** o **Space** play/pausa · **←/→ o j/k** anterior/siguiente · **+/-** volumen · **/** buscar · **s** shuffle · **r** repeat · **f** filtro de Archivos locales · **?** muestra/oculta esta lista. La tabla completa —las 23 acciones con su combinación y la reasignación— está en [Preferencias → Atajos](#tabla-completa-de-atajos).

## Filtros y smart playlists

- Escribí en el filtro de Archivos locales: filtra título/artista/álbum/path al instante. También acepta **prefijos por campo**: `artist:ado`, `album:best`, `genre:jazz`, `year:2012`, `title:sol`.
- **`rating:` es el único prefijo numérico**: `rating:4` son exactamente 4 estrellas, `rating:>=4` las de 4 o más, y también `>`, `<`, `<=`, `=`. Sin calificar cuenta como 0, así que `rating:0` encuentra los temas sin puntuar. La misma regla corre en la lista paginada (SQL) y en las vistas en memoria.
- **+ rule** agrega condiciones (género/artista/álbum/año/track/**calificación**, con contains/equals/≥/≤). **Save smart** guarda el filtro+reglas.
- Las listas inteligentes aparecen en *Listas* → *Listas inteligentes* y al abrirlas se evalúan contra tu biblioteca.
- ✎ en una smart playlist abre el constructor con sus reglas cargadas: cambiá filtro, reglas o nombre y **Update smart** guarda sobre la misma playlist (mismo id).

## Bandeja de entrada

- Muestra los **archivos más nuevos** de tus carpetas de música, lo último primero. Sale del catálogo de la biblioteca, así que ve todas tus carpetas a la vez y no recorre el disco en cada visita.
- **Ver procesados**: por defecto lo ya procesado no aparece; el check lo trae de vuelta (esas filas quedan marcadas como *Procesado*).
- **Marcar procesado**: el botón de check en la fila (al lado del lápiz), el de la barra de selección o el ítem del menú de click derecho. Es **sólo contabilidad interna** (`inbox.json`, 0600): el archivo no se mueve, no se reetiqueta y no se borra. **Restaurar todo** (arriba a la derecha) lo devuelve a la lista; en una fila ya procesada el menú ofrece *Devolver a la bandeja*.
- Gestos de fila: un click selecciona, doble click reproduce, **Ctrl+click** agrega o quita de la selección y **Shift+click** toma el rango. La barra de selección trae *Marcar procesado*, *Agregar a una lista…*, *Borrar del equipo…* (papelera, con confirmación), *Seleccionar todo* y *Limpiar*.
- Click derecho en una fila: Reproducir, Reproducir siguiente, Agregar a la cola, Agregar a una lista…, Editar etiquetas (abre el editor de Archivos locales, que es donde vive el diálogo), Abrir carpeta, buscar por artista/álbum y el ★ de rating, más las acciones propias de la bandeja.

## Edición de tags

- En Archivos locales, ✎ por fila abre el diálogo; **Alt+Enter** lo abre sobre el tema que suena y ← → pasan de tema sin cerrarlo. Se escribe en el archivo real (ID3v2/FLAC/MP4/etc.), con copia temporal y rename: si algo falla, el archivo queda como estaba.
- **Propiedades**: los quince campos del tema (título, artista, artista del álbum, álbum, año, agrupación, pista y disco con su total, sello, compositor, director, género, comentarios) más el ★ del tema.
- **Etiquetas**: los pares nombre/valor propios del archivo, los que no son campos fijos. Se listan, se editan, se agregan y se quitan. Sólo aparecen los ítems que ese formato puede guardar y borrar de verdad: los campos fijos se editan en Propiedades, y el sello o su `TPUB` no se listan acá porque serían el mismo dato dos veces (borrar la fila borraría el campo).
- **Orden**: los tres valores de orden (título, artista, álbum) que la biblioteca usa para ordenar, escritos en el archivo (`TITLESORT` / `ARTISTSORT` / `ALBUMSORT`, o `TSOT` / `TSOP` / `TSOA` en ID3v2). Las cajas abren con lo que el archivo ya trae; si no trae override, quedan vacías y en gris se ve el valor del que se deriva el orden (el título, el artista del álbum o el artista, el álbum). Una caja que no tocás no se escribe ni se borra, y vaciar una que tocaste quita ese override y devuelve el orden derivado. El re-escaneo que sigue al guardado lo propaga.
- **Portada**: la carátula que trae el archivo, buscarla online (MusicBrainz + Cover Art Archive) o elegir una imagen del disco, con vista previa antes de tocar nada. Se escribe en este tema **o** en todo el álbum (una pista que ya tenía portada se reemplaza: el botón significa "ahora es esta"), y se quita de este tema **o** de todo el álbum. Quitar siempre pide confirmación, y a nivel álbum dice cuántos archivos va a tocar.
- **Ajustes**: qué campos de Propiedades muestra el diálogo. Un campo oculto no se dibuja **ni se envía**, así que no se puede vaciar un tag que no ves; *Mostrar todos* lo deshace. La elección se recuerda entre sesiones.
- **No hay pestaña Letras**, y es a propósito: la letra vive en el `.lrc` al lado del tema (o en el tag, de sólo lectura) y no se escribe desde el diálogo.
- **Guardar con un campo vacío lo vacía** en el archivo: el borrado va por nombre y es explícito, así que no se confunde con "no toques este tag". La edición masiva es la excepción (ver abajo).
- **Edición masiva**: marcá checkboxes → **Bulk edit tags** (el botón de la barra; el diálogo dice *Edición masiva*). Los campos vacíos no se tocan, no se borran etiquetas propias ni los valores de orden, y las pestañas no aparecen.
- Dos límites que vienen del formato y no bugs: en un **MP4** el sello no tiene dónde escribirse (lofty no mapea publisher), así que escribirlo o borrarlo ahí no cambia el archivo; y en un **ID3v2**, si borrás el número de pista o de disco dejando su total, al releer aparece como **0**, porque el par `TRCK`/`TPOS` usa 0 para "desconocido".
- Si editás desde un gestor externo, el **watcher** detecta el cambio y refresca la biblioteca (~2s).

## Listas

- **Save local**: guarda la cola actual en el dispositivo (recuerda si era local o server).
- **Save to server**: crea la playlist en Navidrome.
- ✎ renombra, 🗑 borra; ✕ quita tracks del detalle.
- Desde un álbum del server: selector *Add album to playlist…* o *＋ New playlist…*; ＋P agrega un track suelto.

## Podcasts

- Agregá feeds RSS por URL; *Refresh episodes* trae títulos, audios e imágenes del feed.
- **Resume**: si cortás un episodio, al volver a darle play sigue donde quedó (el badge muestra el minuto). Al terminarlo se limpia solo. La posición se guarda en `podcast_progress.json` (0600).
- **⬇**: descarga el episodio a la caché local de la app y queda marcado *cached*; **▶︎⬇** lo reproduce desde disco, sin red.
- **Importar OPML**: elegí el archivo con el diálogo de siempre (el mismo del backup) y la app **agrega** los feeds del OPML que todavía no tenés — nunca borra ni duplica nada — y te dice cuántos agregó, cuántos ya existían y cuántos ignoró (las carpetas del archivo, que no traen URL). Es el puente de entrada desde gPodder, AntennaPod o Podcast Addict.
- **Exportar OPML**: escribe tus feeds en un OPML 2.0 estándar (`<outline type="rss" text=… xmlUrl=…>`, sin atributos propios) en el archivo que elijas; lo lee cualquier otra app de podcasts.

## Herramientas

- **Duplicates**: agrupa tracks con mismo título+artista. Por fila: 📂 abre la carpeta en el gestor de archivos, 🗑 manda el archivo a la **papelera del escritorio** (recuperable, nunca borrado directo). Solo se aceptan archivos dentro de tu carpeta de música.
- **Organize files** (Ajustes → Biblioteca): plantilla configurable con `{artist}`, `{album}`, `{album_artist}`, `{title}`, `{track}`, `{disc}`, `{year}`, `{genre}`, `{ext}` (los valores faltantes colapsan sin dejar carpetas vacías). *Preview plan* → **Apply** mueve recién al confirmar; **Undo last** devuelve todo a las rutas originales (el plan se persiste con permisos 0600). Solo se aceptan archivos dentro de tu carpeta de música.
- **Drag & drop**: arrastrá archivos o carpetas desde el gestor de archivos a la ventana y se copian a `<tu carpeta>/Imported/` (nunca sobrescribe: `song (2).mp3`; nunca re-importa lo que ya está en la biblioteca).
- **Scrobbling** (Ajustes → Reproductor): on/off de now-playing/played hacia Navidrome.
- **Favoritos**: ★ por track en la vista de álbum del server. La vista **Favoritos** muestra los dos orígenes como **dos grupos**, *De este equipo* (los ♥) y *Del servidor* (los ★): cada uno con su tabla y sus acciones, el grupo vacío **no se dibuja** — con un solo origen la vista se ve como siempre — y sin servidor conectado el grupo local sigue mostrando sus temas. En el grupo local el menú de fila trae *Quitar de favoritos*: desmarca toda la selección y las filas confirmadas salen de la lista; un favorito cuyo archivo ya no está en la biblioteca se muestra con su **ruta completa** como título y se puede desmarcar igual.
- **♥ Favoritos locales**: el botón **♥** de la barra de reproducción (*Favorito*) marca o desmarca el tema **local** que suena; con un tema del server, una radio o un podcast no aparece. En **Archivos locales**, en **Inbox** y en el grupo *De este equipo* de la vista **Favoritos**, el menú de fila trae *Agregar a favoritos* o *Quitar de favoritos* y actúa sobre **toda la selección marcada** (sola la fila si no hay selección): si algún tema de la selección ya está marcado, se desmarca la selección entera; si ninguno lo está, se marca entera — una selección mixta converge, nunca queda mitad marcada y mitad no. El estado vive en `favorites.json` (0600, propio de este equipo), **funciona sin servidor** y no toca los archivos de audio ni sus tags.
- **Radio**: dos destinos para guardar una emisora — **Este equipo** (`radio_favorites.json`, 0600; funciona sin servidor) o **Servidor** (Navidrome). El switch de destino aparece sólo cuando hay servidor conectado. En las filas del servidor: ✎ carga la emisora en el formulario y el botón pasa a *Actualizar*; 🗑 pide confirmación antes de borrar; click derecho abre Reproducir / Editar / Borrar. En el directorio, ★ guarda la emisora en el destino elegido.
- **Click derecho en Local** y en las filas de un álbum del server: Play, Play next, Add to queue, Open folder / Favorite y Add to playlist. En Local el menú suma **Enviar a**: *Convertir copia…* (convierte con el formato que tenga elegido la barra de selección — `mp3` si nunca elegiste otro — y pide la carpeta destino) y *Enviar al dispositivo…* (con la plantilla de Ajustes → Sincronizar a un dispositivo; avisa si no hay plantilla). Las dos actúan sobre la fila, o sobre toda la selección si la fila está seleccionada.
- **Ratings ★ (1-5)**: columna ★ en Archivos locales, click en la estrella para puntuar, click en la misma para borrar **o** desde el menú de la fila (*Calificación*, cinco estrellas y *Sin calificación*). Con filas seleccionadas, **`0`..`5`** califican toda la selección (`0` borra) — no disparan mientras escribís en un filtro o en el editor de tags. Se guardan en la base de la biblioteca (`library.db`, permisos 0600) — **no se escriben en los archivos**; al organizar/mover archivos las estrellas siguen al track. Se puede ordenar por rating desde el header.
- **El ★ sirve para elegir**: el navegador de columnas de Archivos locales suma la columna **Calificación** (*Todas · Mejor valorados (N★+) · 5★ · Sin calificar*), con el umbral N en **Ajustes → Biblioteca** (por defecto 4), y cada portada de la grilla muestra el **promedio** de sus temas (nada si no hay ninguno calificado).
- **Modo compacto** (▭ en la topbar): oculta la barra de menús, la búsqueda global, la barra de pestañas y el panel de cola, y achica la ventana a un mini-player; ▣ vuelve al tamaño anterior.
- **Tray icon** (KDE): click izquierdo muestra la ventana; menú con *Show G Music*, *Play / Pause* y *Quit*. La pausa desde el tray sincroniza la barra de transporte.

## Actualizaciones

La app **se actualiza sola, avisando**: no hay que ir a ninguna página.

- **El aviso** es un chip en la barra de estado que aparece cuando hay una release más nueva, y sólo si la búsqueda está encendida (**Ajustes → Internet → *Buscar actualizaciones al iniciar***; apagada, no se hace ninguna petición).
- **AppImage**: el chip descarga el paquete nuevo, **verifica la firma**, reemplaza el `$APPIMAGE` y ofrece reiniciar. Sólo se escribe ese archivo y el porcentaje de descarga se ve en el propio chip.
- **rpm/deb**: el chip abre un panel con el comando exacto contra el paquete de esa release (`sudo dnf upgrade ./G-Music-<v>-1.x86_64.rpm`, `sudo apt install ./G-Music_<v>_amd64.deb`) y un botón **Copiar comando**. La app **no ejecuta** el comando ni **pide root**: descargás el paquete, lo guardás y ese comando se corre en esa carpeta (no hay repo dnf/apt publicado, así que el comando nombra el archivo).
- **A mano**: **Ajustes → General → Acerca de → Buscar actualizaciones**. El resultado se informa ahí mismo: *ya tenés la última versión* o el error de la consulta.
- **Sin conexión, con timeout o con una release que no es más nueva: silencio** — ningún aviso. La app **nunca abre la página de releases**; las notas de la versión se leen en **Ver novedades**, el botón de al lado en el mismo *Acerca de*.

## Entre sesiones

- La **cola** (tracks, índice, modo local/server, orden de aleatorio) se restaura al abrir la app, sin auto-play: apretá play y sigue desde donde quedó. La cola es el orden de reproducción: con aleatorio encendido, lo que se ve listado es lo que suena después.
- El **último tab** visitado se reabre solo.
- **Multi-servidor**: cada conexión exitosa queda guardada como perfil (`servers.json` 0600). En Ajustes → General → *Conexiones guardadas* cambiás de server (la app recarga con la nueva conexión) o borrás perfiles. Las contraseñas nunca salen de Rust.
- **Actualizaciones**: el aviso es el chip de la barra de estado, que instala solo en el AppImage y muestra el comando exacto en rpm/deb. El detalle está en [Actualizaciones](#actualizaciones).
- **Instalar el AppImage a mano** (si preferís): `./G-Music_<version>_amd64.AppImage --install` copia el archivo a `~/.local/bin/g-music`, escribe la entrada de menú, el icono y refresca la caché del escritorio. `~/.local/bin/g-music --uninstall` deshace exactamente eso.
- **Dónde vive cada cosa**: config, biblioteca, contadores, cachés y preferencias, con qué entra en un backup y qué no, en [STORAGE.md](STORAGE.md).

## Streaming

- Los tracks del server y la radio se reproducen **en streaming**, sin descargar el archivo completo: arrancan casi al instante y usan mucha menos memoria.
- El **seek** sigue funcionando: al mover la barra, el reproductor reabre el stream en esa posición (`timeOffset` del protocolo Subsonic). Vas a notar un salto mínimo, y la posición se mantiene correcta.
- Si un contenedor necesita acceso aleatorio (por ejemplo un MP4 crudo), cae automáticamente al modo buffereado.

## ReplayGain

- Ajustes → **Reproductor → ReplayGain**: `off`, `per track` o `per album` (usa el gain de álbum y cae al de track si el archivo no lo trae).
- **Pre-amp** de -12 a +12 dB, se suma al gain elegido.
- Se lee de los tags `REPLAYGAIN_TRACK_GAIN` / `REPLAYGAIN_ALBUM_GAIN` (dB). Los tracks del server no traen estos tags, así que ahí no aplica.

## Carátulas online

- Si un álbum no tiene arte embebido, en el separador del modo **Álbumes** aparece un botón **⬇** y en la pestaña **Carátula** del panel derecho hay un botón para buscarla online (MusicBrainz + Cover Art Archive).
- Esas dos búsquedas son **bajo demanda** y sólo descargan a la caché de la app: no tocan tus archivos. Escribir la portada **dentro** del archivo es una acción aparte y explícita, en la pestaña **Portada** del editor de tags.

## Vistas guardadas y orden de cola

- En **Archivos locales** podés guardar la configuración completa (filtro, columnas, agrupación, vista, densidad, filtros de columna y column browser) como una **vista con nombre** desde el selector de la toolbar; se reaplica con un click y se borra con ✕.
- En el panel derecho, pestaña **Cola**, hay un selector para **ordenar la cola** por título/artista/álbum/duración (↑/↓). El tema que suena queda primero.

## Crossfade

- Ajustes → **Reproductor → Crossfade**: 0 (apagado) a 12 segundos. El track siguiente arranca antes de que termine el actual y las dos canciones se cruzan con una rampa de volumen.
- Funciona con cola local y del server. Con repeat-all vuelve al principio de la cola; con repeat-one repite el mismo track.
- Como la cola avanza unos segundos antes del final audible, el "finished" real del track anterior se descarta a propósito (si no, la cola saltaría dos veces).
- **Saltar a mano con crossfade encendido** cruza también, pero corto: el salto manual usa como máximo 3 s (el valor de Ajustes manda para las transiciones automáticas). **Anterior** nunca cruza: volver es volver.
- Si apretás **siguiente/anterior en ráfaga** (dos veces en menos de 2 s), ese salto va a corte duro para no apilar streams; la preferencia de crossfade **no se toca**, así que la próxima transición vuelve a cruzar normal.

## Ecualizador

- Ajustes → **Audio → Ecualizador**: 10 bandas (31 Hz → 16 kHz) con ±12 dB, pre-amp (-24…+12 dB) y presets (flat, rock, pop, jazz, classical, bass, vocal, treble).
- Los cambios se aplican **en vivo** mientras suena la música y se guardan en `eq.json` (0600): sobreviven reinicios.
- Si boosteás mucho, bajá el pre-amp para evitar saturación (el EQ recorta a 0 dBFS).

## Formatos

- Nativos: mp3, flac, wav, ogg/vorbis, **opus**, m4a/m4b (AAC/ALAC), aac, aiff, alac, caf, mka, adpcm.
- Vía **ffmpeg** del sistema: wma, ape, ofr, tta, spx, mpc (si falta ffmpeg, la barra avisa).
- ReplayGain por track y gapless se aplican automáticamente cuando el archivo trae los tags.

## Flatpak

G-Music también sale como Flatpak **self-hosted** (`io.github.whiteknight17.gmusic`),
servido desde el Forgejo del proyecto: no hace falta Flathub ni ninguna cuenta.

- **Instalar desde el repo publicado** (es lo que habilita `flatpak update`):

  ```bash
  flatpak remote-add --if-not-exists --no-gpg-verify gmusic <url>/repo.flatpakrepo
  flatpak install --user gmusic io.github.whiteknight17.gmusic
  ```

  `repo.flatpakrepo` viene en el release (y dentro de `gmusic-repo-<version>.tar.gz`):
  cambiale el `Url=` por la dirección donde servís `repo/`. El repo no está firmado,
  de ahí el `--no-gpg-verify`.
- **Instalar un solo archivo**: `flatpak install --user ./gmusic.flatpak`.
- **Actualizar**: `flatpak update --user io.github.whiteknight17.gmusic` (o `flatpak update`).
- **Renderer (máquina A, driver NVIDIA propietario)**: dentro del sandbox no existe
  `/proc/driver/nvidia/version`, así que la detección del renderer no ve el driver y
  puede volver el crash viejo de DMABUF. El escape es la variable que ya existe:

  ```bash
  flatpak override --user --env=GM_RENDERER=safe io.github.whiteknight17.gmusic
  ```

- **Red**: el Flatpak pide red en su sandbox, así que Navidrome, Radio Browser, Audius,
  SoundCloud, carátulas online y letras funcionan sin tocar nada.
- **Música fuera de `~/Música`**: `flatpak override --user --filesystem=/ruta/a/mi/musica:rw`
  (`:rw` para que organizar, los tags y el `.lrc` puedan escribir ahí).
- **Bandeja**: el runtime de GNOME no trae `libayatana-appindicator3`, así que en el Flatpak
  no hay icono de bandeja; la app lo informa y sigue andando (ventana y reproducción
  normales). En rpm/deb/AppImage la bandeja funciona como siempre.
- **ffmpeg no viene incluido**: wma, ape, ofr, tta, spx y mpc muestran el mismo aviso de
  siempre en la barra de transporte. Los formatos nativos de arriba se reproducen sin
  nada extra.
- **Datos**: config, `library.db` (con las ★), stats y bookmarks quedan en
  `~/.var/app/io.github.whiteknight17.gmusic/config/io.github.whiteknight17.gmusic/`. Migrar desde
  rpm/deb arranca sin ★: usá **Ajustes → General → Copia de seguridad**
  (**Guardar copia…** / **Restaurar desde archivo…**) para llevarte playlists, puntajes
  y preferencias.
