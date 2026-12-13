# Eventos — los 13 eventos que el backend emite y qué los escucha

> Para quien agrega un evento o depura "la UI no reacciona". La respuesta corta:
> el backend emite **13 eventos**; **12** tienen hoy un consumidor en
> `src/app` y **`scan-finished` no tiene ninguno** (el avance se sondea con el
> comando `scan_progress`). Tres de los 13 **no aparecen como literal** dentro de
> un `emit(...)`: viven en constantes, así que una búsqueda de literales sola los
> pierde (sección 1).
>
> Lo que **no** está acá: el catálogo de comandos ([IPC.md](IPC.md)) ni el mapa
> de módulos ([ARCHITECTURE.md](ARCHITECTURE.md)). Cada fila cita el emisor y el
> payload reales.

## Camino rápido

1. ¿Qué eventos existen? Tabla de la sección 2 (13 filas).
2. ¿Quién los emite? Columna **Emisor**, con `ruta:línea`.
3. ¿Alguien los escucha? Columna **Consumidor en `src/app`**; si dice "ninguno",
   no inventes uno: es el estado actual.
4. ¿Qué payload lleva? Columna **Payload**: la estructura Rust y su `ruta:línea`.
   `mpris-request` está congelado por spec (sección 4).

---

## 1. Las dos formas de emitir (y por qué hay que buscar ambas)

Un evento sale de `app.emit(nombre, payload)`. El nombre puede ser un **literal**
o una **constante**:

```bash
# 10 nombres como literal dentro de un emit
grep -rhoE 'emit(_to)?\(\s*"[a-z0-9-]+"' src-tauri/src | sort -u

# 3 nombres que viven en constantes
grep -rn 'pub const .*_EVENT: &str = "' src-tauri/src
```

Las tres constantes son `PROGRESS_EVENT` (`updates.rs:196`),
`INSTALLED_EVENT` (`updates.rs:197`) y `REQUEST_EVENT` (`mpris.rs:58`); se
emiten como `app.emit(crate::updates::PROGRESS_EVENT, …)`
(`commands/settings.rs:646`) o `app.emit(REQUEST_EVENT, …)` (`mpris.rs:604`).
Sumar sin deduplicar: **10 + 3 = 13**.

---

## 2. Los 13 eventos

| Evento | Emisor (`ruta:línea`) | Payload | Consumidor en `src/app` | Qué mueve |
|---|---|---|---|---|
| `cdrip-done` | `commands/local.rs:1358` | `RipOutcome { tracks_done, cancelled, cover_error }` (`cdrip.rs:1616-1624`) | `api/cdrip.ts:336` | cierra el panel de rip y muestra el resultado (la respuesta del comando sigue siendo la fuente; el evento cubre un panel reabierto) |
| `cdrip-progress` | `commands/local.rs:1347` | `RipProgress { track, total_tracks, tracks_done, bytes_us, fraction }` (`cdrip.rs:1601-1612`) | `api/cdrip.ts:333` | barra de la pista y del disco |
| `deck-state` | `commands/mod.rs:212` (`install_deck_events`, instalado en `lib.rs:321`; el tick es del motor, `player/deck.rs`) | `DeckStatus { id, meta, position_ms, paused, gain, bass_cut_db, crossfader, effective_gain, error }` (`player/deck.rs:412-431`) | `api/decks.ts:112` | posición y estado de cada plato del DJ |
| `library-changed` | `commands/local.rs:1259` (watcher, con debounce de 1500 ms) | `()` → `null` | `api/local-library.ts:69` y `views/shell/status-bar.component.ts:33` | recarga la biblioteca local y los totales de la barra |
| `player-error` | `commands/mod.rs:136`, `mod.rs:353`, `mod.rs:401`, `mod.rs:437`, `server.rs:221`, `settings.rs:305`, `local.rs:845` | `String` (el mensaje ya listo para mostrar) | `api/player.ts:238` → `PlayerService.lastError` | barra de transporte / aviso de error |
| `player-finished` | `commands/mod.rs:129`, `mod.rs:346`, `mod.rs:394`, `mod.rs:430`, `server.rs:214`, `settings.rs:298`, `local.rs:841` | `()` → `null` | `api/player.ts:237` | `advance()`: avance automático de la cola |
| `player-output-lost` | `commands/mod.rs:180` (`install_output_events`, instalado en `lib.rs:318`; lo dispara el motor) | `OutputLost { song_id, position_ms }` (`player/mod.rs:16-19`) | `api/player.ts:270` | avisa que se cayó la salida de audio y dónde iba |
| `player-paused` | `lib.rs:193` (menú de la bandeja, "toggle") | `bool` | `api/player.ts:264` | `PlayerService.paused` cuando el pause vino del escritorio |
| `player-position` | `commands/mod.rs:143`, `mod.rs:360`, `mod.rs:408`, `mod.rs:444`, `server.rs:228`, `settings.rs:312`, `local.rs:849` | `u64` — milisegundos, número desnudo | `api/player.ts:241` | posición de la barra de progreso |
| `scan-finished` | `commands/local.rs:281`, `commands/local.rs:317` | `bool` — `true` si el pase terminó bien | **ninguno** (ver sección 3) | nada hoy: queda como señal para quien la escuche |
| `update-progress` | `commands/settings.rs:646`, nombre en `updates.rs:196` | `UpdateProgress { downloaded: u64, total: Option<u64> }` (`updates.rs:199-204`) | `api/updates.ts:231` | porcentaje de descarga del update |
| `update-installed` | `commands/settings.rs:664`, nombre en `updates.rs:197` | `()` → `null` | `api/updates.ts:234` | deja el estado en `installing` (el reinicio lo pide el frontend) |
| `mpris-request` | `mpris.rs:604`, `:640`, `:648`, `:700`, `:751`, `:768`; nombre en `mpris.rs:58` | `{"action": string, "value": number \| null}` — congelado (`mpris.rs:98-110`) | `api/player.ts:277` | aplica un control del escritorio: play/pause/stop/next/previous/seek/set-position/volume/set-shuffle/set-repeat |

Detalles que la tabla no puede mostrar:

- **`player-finished` sale de tres lados**: el comando que arranca la pista
  instala el callback (`commands/mod.rs:129`), y cada modo de reproducción
  arma el suyo (`server.rs:214`, `settings.rs:298`, `local.rs:841`). No hay un
  emisor único.
- **`deck-state` y `player-output-lost` no los emite un comando**: son
  *instaladores* que el `setup` de Tauri llama una vez (`lib.rs:318`,
  `lib.rs:321`) porque el motor no tiene handle de la app
  (`commands/mod.rs:173-182`, `commands/mod.rs:207-215`).
- **`update-progress` está estrangulado**: sólo emite cuando pasaron 64 KiB
  desde el último reporte o cuando se llegó al total
  (`commands/settings.rs:640-651`).
- **`cdrip-done` lleva la estructura por referencia** (`&outcome`,
  `commands/local.rs:1358`); el JSON que llega es el mismo `RipOutcome`.

---

## 3. Consumidores: 13 sitios para 12 eventos

```bash
grep -rnE "\blisten[<(]" src/app --include=*.ts | grep -v spec
```

Devuelve **13** líneas: 12 eventos distintos con al menos un `listen`, y
`library-changed` escuchado en dos lugares (`api/local-library.ts:69` y
`views/shell/status-bar.component.ts:33`). El que falta es `scan-finished`.

**`scan-finished` no tiene consumidor hoy.** Es una observación registrada, no
un error de este documento: el evento se emite en los dos finales del pase
(`commands/local.rs:281` cuando el chequeo rápido contesta "no cambió nada", y
`commands/local.rs:317` cuando terminó el walk), pero nadie en `src/app` lo
escucha. El avance de un escaneo se consulta con el comando `scan_progress`
(sondeo), no con este evento. Queda documentado así hasta que exista una UI que
lo use; en ese momento esta sección se actualiza con el consumidor real.

---

## 4. `mpris-request`: el payload está congelado

El payload no es negociable. `mpris.rs:98-110` lo fija y lo explica:

```text
{"action": <action>, "value": <number|null>}
```

- `action` es una de las cadenas de `Action::as_str` (`mpris.rs:80-95`):
  `play`, `pause`, `stop`, `next`, `previous`, `seek`, `set-position`,
  `volume`, `set-shuffle`, `set-repeat`. Las ocho primeras son las congeladas;
  `set-shuffle`/`set-repeat` se agregaron después, de forma aditiva
  (`mpris.rs:64-65`).
- `value` son **microsegundos** para `seek` y `set-position`, `0..1` para
  `volume`, y `null` para todo lo demás (`mpris.rs:99-102`).
- "Nothing else may ride along" (`mpris.rs:102-103`): la ventana recibe un
  control, no una segunda opinión sobre la cola.

El tipo del frontend es más laxo que el payload real
(`MprisRequest.value: number | boolean | string | null`,
`api/player.ts:89-101`), así que **manda el contrato de Rust**: cualquier valor
que no sea número o `null` no lo produce este backend.

---

## 5. Cómo verificar lo de arriba

```bash
# 1. Los 10 literales
grep -rhoE 'emit(_to)?\(\s*"[a-z0-9-]+"' src-tauri/src | sort -u | wc -l

# 2. Las 3 constantes
grep -rn 'pub const .*_EVENT: &str = "' src-tauri/src

# 3. Total: la tabla de la sección 2 tiene 13 filas
grep -c '^| `[a-z]' docs/EVENTS.md

# 4. Consumidores (13 sitios, 12 eventos; scan-finished sin ninguno)
grep -rnE "\blisten[<(]" src/app --include=*.ts | grep -v spec

# 5. Emisores de un evento puntual
grep -rn '"player-error"' src-tauri/src
```