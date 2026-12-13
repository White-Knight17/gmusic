# Contribuir — G-Music

> Para quien va a tocar este repositorio y quiere saber dónde está cada cosa
> **antes** de escribir código: qué hacen los scripts, dónde viven las pruebas,
> cómo se agrega un texto o un tema. La referencia operativa de los agentes es
> para personas, destilado y
> sin el ledger de evidencias. Si lo que querés es **usar** la app, eso está en
> [USER-GUIDE.md](USER-GUIDE.md).

## Camino rápido

1. `bun install` — bun es el gestor de paquetes y el runner de scripts; `bun.lock`
   es el único lockfile. Node ≥ 22 ejecuta las CLI (`ng`, vitest, Playwright).
2. `bun run test` (unitarias, headless) · `cd src-tauri && cargo test` (Rust).
3. `bun run tauri dev` para ver la app.
4. Antes de mandar el cambio: `bun run build`, `bun run test`, `bun run e2e`,
   `cargo clippy --all-targets -- -D warnings`.

Entorno nuevo paso a paso: [SETUP.md](SETUP.md). Qué corre en CI, en qué runner y
con qué versión de bun: [CI.md](CI.md). Si no conocés el repo:
[ARCHITECTURE.md](ARCHITECTURE.md) dice qué módulo hace qué y por dónde pasa una
reproducción.

## 1. `scripts/` — qué hay y cuándo se corre

`find scripts -type f | wc -l` da **10** archivos: **9 scripts** y un JSON que es
**dato**, no script. Dos tienen alias en `package.json`
(`bun run audit`, `bun run leak-probe`); el resto se corre con `bash` o `python3`
desde la raíz del repositorio.

| Archivo | Qué hace | Cuándo correrlo |
|---|---|---|
| `check-appimage-libs.sh` | Gate del bundle AppImage: prohíbe que traiga su propio GTK/GLib/WebKitGTK o GL y exige que los tome del host. | Al tocar el bundling, y siempre en una release. CI lo corre con `--self-test` (`.github/workflows/ci.yml:76`) y el release contra el AppImage (`.github/workflows/release.yml:408`). |
| `css-audit.py` | Auditoría estática del SCSS: colores fuera de los tokens de tema, animaciones de layout, clases muertas, focus rings ausentes. `--dead` sólo lista clases sin uso. | Después de tocar estilos o de mover una vista. |
| `error-path-audit.sh` | Lista los callbacks de error y los `loop {` sin cota — la clase que una vez escribió 350 MB de stderr y mató al proceso. | Antes de cerrar un cambio que agrega un camino de error; `bun run audit`. |
| `flatpak-version-check.sh` | Compara la versión del metainfo Flatpak con `tauri.conf.json`, escribe la entrada de release (`--write`, usado por `release.yml`), valida los permisos del sandbox (`--check`) y rechaza el archivo si no es el esperado. | Si el job `flatpak` falla en *Metadata gate* ([CI.md](CI.md)) o si cambian los permisos del sandbox. |
| `leak-probe.sh` | Muestrea desde `/proc` (sólo lectura) los fds y el RSS de la app y de `WebKitWebProcess`, y responde `flat` o `GROWING <tasa>` por serie. | Con la app abierta y **usándola**: `bun run leak-probe 300 5`. Una ventana en reposo sólo prueba los caminos que se ejercitaron. |
| `measure-rss.sh` | Muestrea el `VmRSS` del binario y de los procesos WebKit cada 5 s, con una etiqueta por muestra. | Medición rápida con la app abierta: `./scripts/measure-rss.sh 30 idle`. |
| `mem-report.py` | PSS (no RSS) de un proceso y sus descendientes: reparte las páginas compartidas en vez de contarlas por proceso. | Cuando el número tiene que ser honesto: `python3 scripts/mem-report.py g-music`. |
| `state-audit.py` | Auditoría de todo el árbol: panics que matan un hilo, listeners que sobreviven a su componente, comandos que la UI invoca y `lib.rs` no registra, timers. Compara contra el baseline. | Antes de cerrar un cambio de UI o de estado. Siempre sale 0: reporta, no bloquea. |
| `step-mem.sh` | Mediana de PSS por estado (`idle`, `portadas`, …), para que una diferencia menor al ruido (±35 MB entre lecturas del mismo estado) no se lea como real. | Al comparar dos estados de la UI. |
| `state-audit-baseline.json` | **Dato**, no script: la línea base que `state-audit.py` usa para distinguir un hallazgo nuevo de uno ya conocido. | Se actualiza a mano cuando un hallazgo se resuelve o se acepta por escrito. |

## 2. Dónde viven las pruebas

- **Unitarias — vitest, headless.** `bun run test` (que es `ng test --watch=false`).
  El builder es `@angular/build:unit-test` con `runner: vitest` (`angular.json`),
  así que no hay un `jest`/`karma` que buscar: los `*.spec.ts` viven al lado del
  código que prueban y no necesitan la app ni un backend.
- **e2e — Playwright con el IPC de Tauri mockeado.** `bun run e2e`; `testDir` es
  `./e2e` y usa el **Chromium del sistema** (busca `/usr/bin/chromium-browser`,
  `/usr/bin/chromium`, `/usr/bin/google-chrome-stable`, `/usr/bin/brave-browser`),
  no un navegador descargado. El shell de Tauri llama comandos al arrancar, así
  que cada spec instala un `__TAURI_INTERNALS__` falso **antes** de que la app
  bootee (`playwright.config.ts:4-10`). Los dobles que valen la pena reusar están
  en `e2e/ipc-page.ts` (por ejemplo el de `library_page`, que imita el contrato de
  paginación de `library_db.rs`). En una máquina de un solo núcleo:
  `bun run e2e --workers=1`.
- **Rust — `cargo test`.** `src-tauri/tests/` tiene las pruebas de audio
  (`audio_*.rs`) más `isomp4_isolation.rs`, con `tests/fixtures/` (los `sine.*`
  sintéticos y `sine-alac.m4a`) y `tests/common/` — donde vive el `AUDIO_MUTEX`
  que serializa las pruebas que abren el dispositivo real, porque CPAL/ALSA no
  tolera varios `OutputStream` en un proceso. Una repro de campo se habilita con
  `MBB_TEST_FLAC=<ruta> cargo test --test audio_flac_field -- --nocapture`.
- **Los gates de CI son la autoridad, no este documento**: [CI.md](CI.md).

## 3. i18n — agregar un texto

- Cuatro archivos en `src/app/i18n/`: `dict.ts` (el tipo `Dict` y la regla de
  placeholders), `es.ts`, `en.ts` y `i18n.service.ts`.
- Las dos tablas tienen **el mismo conjunto de claves** y ningún texto vacío:
  `dict.spec.ts` lo pinnea, así que agregar una cadena es agregarla en `es.ts`
  **y** en `en.ts` con el mismo nombre.
- El idioma vive en la clave `gm.lang` (`i18n.service.ts:18`, `setLang` en
  `:22`), por defecto `es`. `t(key, params)` cae a inglés y después a la propia
  clave, así que una cadena sin traducir nunca deja el hueco en blanco.
- Placeholders: `{name}` o `{{name}}` — se reemplazan las dos formas (las dobles
  primero, o quedaría un par suelto). Uso: `i18n.t('settings.preview')` en el
  template o en el componente.

## 4. Temas — agregar uno

Un tema son **tokens, nada más**: un bloque en el mapa `$themes` de
`src/styles.scss` (con su `"color-scheme"` y todos los `--*`) y una entrada
`{ id, label, light }` en `THEMES` (`src/app/theme/theme.service.ts`). Ningún
SCSS de componente sabe que existe un tema, así que una paleta nueva no toca
ninguna vista. Los pisos de contraste que el conjunto mantiene y qué significa
`light` (los widgets nativos siguen el tema) están en la sección **Themes** de
las reglas de trabajo del proyecto; no se copian acá.

## 5. Commits

`tipo(ámbito): acción en una línea, imperativo, sin sufijos de tarea`. Los
`(T3 completado)`, `(zz-verify)`, `(S1-S4)` y las referencias al revisor van en el
**cuerpo**, nunca en el título (regla del proyecto).

Una unidad de trabajo = un commit que se sostiene solo, con techo de ~1.000
líneas autoradas (pruebas y docs de ese comportamiento incluidas; regla 11). El
release se arma desde los conventional commits: el contrato está en
[`../RELEASE_WORKFLOW.md`](../RELEASE_WORKFLOW.md).

## 6. Regenerar las tablas de referencia

Las tablas de [IPC.md](IPC.md), [STORAGE.md](STORAGE.md) y [EVENTS.md](EVENTS.md)
no se escriben a mano: cada documento registra, dentro de sí mismo, el comando
que las vuelve a producir. Corré ese comando y compará.

- [IPC.md §5](IPC.md#5-cómo-se-regenera-este-documento) — el catálogo de comandos.
- [STORAGE.md §8](STORAGE.md#8-cómo-verificar-lo-de-arriba) — archivos, `ALLOWED` y claves `gm.*`.
- [EVENTS.md §5](EVENTS.md#5-cómo-verificar-lo-de-arriba) — los 13 eventos.

Si un número del documento no coincide con el comando, **el equivocado es el
número**: el comando es la verdad.