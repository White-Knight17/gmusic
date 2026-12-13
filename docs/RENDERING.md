# Renderizado (WebKitGTK) y GPUs

> Por qué la app elige el renderer que elige, y qué hacer cuando un usuario
> reporta que "va trabado", que la ventana queda en blanco o que la vista se
> muere sola.

## La decisión

Todo pasa en `src-tauri/src/renderer.rs`, antes de que Tauri (y por lo tanto
WebKit) inicialice. Tres modos:

| Modo | Variables que fija | Qué hace |
|---|---|---|
| **Acelerado** (`fast`) | ninguna (los defaults de WebKit) | DMABUF + compositing acelerado: pinta y compone en la GPU |
| **Pintado en CPU** (`cpu`) | `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` | Skia pinta en la CPU y el compositor sigue en la GPU |
| **Seguro** (`safe`) | `WEBKIT_DISABLE_DMABUF_RENDERER=1` + `WEBKIT_DISABLE_COMPOSITING_MODE=1` | sin DMABUF ni compositing acelerado (más lento) |

Y el mapeo de la preferencia guardada a modo aplicado:

| Preferencia | Máquina | Modo |
|---|---|---|
| `automatic` (por defecto) | driver **propietario NVIDIA** + vendor `0x10de` + sesión **Wayland** | **cpu** |
| `automatic` | cualquier otra combinación (AMD, Intel, nouveau, X11, GPU desconocida) | **fast** |
| `gpu` (GPU acelerado) | cualquiera, incluida NVIDIA propietario + Wayland | **fast** |
| `software` | cualquiera | **safe** |

`Automatic` sólo consulta la máquina para esa familia: `WAYLAND_DISPLAY` no
vacío, `/proc/driver/nvidia/version` presente y `/sys/class/drm/cardN/device/vendor`
igual a `0x10de`.

## La medición detrás del modo `cpu`

Con el driver **propietario de NVIDIA** en Wayland (medido en la máquina A:
GTX 1060, driver 580.196.07, webkit2gtk 2.54.2) el camino acelerado **fuga un
descriptor `anon_inode:sync_file` por frame pintado** dentro del
`WebKitWebProcess`:

- contador: `ls -l /proc/<WebKitWebProcess>/fd | grep -c sync_file`
- camino acelerado (`fast`): **~150-490/min**. Dos corridas con uso normal:
  `217 → 4160` en 5 minutos (4092 de ellos `sync_file`) y `0 → 2487` en 2 min
  30 s. No es saturación de fds (el límite del proceso es 1048576): el gatillo
  es esperar sobre esas fences dentro del driver más de 10 s, y entonces WebKit
  aborta el proceso (`crashAfter10Seconds`, stack por `SkiaGPUAtlas::uploadImages`
  y el mutex de `libnvidia-glsi`). La ventana sigue viva y **la vista queda
  muerta**.
- `WEBKIT_DISABLE_DMABUF_ATLAS=1`: **ningún efecto** (1457 → 3378 en 5 min) — no
  es el atlas de Skia.
- `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`: **peor**, ~490-1000/min con uso. La
  lectura anterior de `157 → 157` durante 5m48s era una corrida **en reposo**
  (sin uso real) y no se sostiene con la app en marcha: no es evidencia.
- `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` (composición en la GPU intacta): `5`
  fences, **plano durante 18 muestras / ~2 minutos**, con un transitorio de `6`.
- **Seguro** (`safe`, ambas variables de apagado): `0`, plano, pero visiblemente
  más lento de usar.

Conclusión: las fences las produce el **pintado** en la GPU, no el transporte de
buffers hacia el compositor. Por eso el modo intermedio es "pinta con Skia en la
CPU, compone en la GPU" y no "mueve el transporte a memoria compartida". Los
descriptores los crea el web process; la app sólo elige cómo se pinta.

**Por qué no se usa el modo seguro ahí**: se probó aplicar "por las dudas"
`WEBKIT_DISABLE_DMABUF_RENDERER` en todo Linux. En AMD/Intel (Mesa) eso apaga el
camino acelerado y la interfaz se siente trabada en **todas** las vistas, con el
mismo consumo de CPU — fue exactamente el bug reportado en la Vega 8. Por eso el
arreglo es angosto: sólo esa familia, y sólo en `automatic`.

## Escotilla de soporte

```bash
GM_RENDERER=fast ./g-music     # forzar acelerado pleno
GM_RENDERER=cpu  ./g-music     # pintado en CPU, composición en GPU
GM_RENDERER=safe ./g-music     # forzar compatibilidad (más lento, no crashea)
```

`GM_RENDERER` acepta **exactamente** esos tres valores. Cualquier otra cosa
(incluido `auto`, que no existe) cae en la preferencia guardada a propósito: una
variable mal escrita no puede impedir que la app abra.

Cambiar la preferencia guardada **no** aplica al instante: WebKit lee sus flags
antes de que la ventana exista, así que se guarda en `config.json` y aplica en
el próximo arranque (Preferencias → Apariencia → Pintado avisa y ofrece
reiniciar). `GM_RENDERER` sí vale para la ejecución actual.

## Qué mirar cuando alguien reporta lag

1. `lspci -nn | grep -Ei "vga|3d"` y `glxinfo -B | grep renderer`.
2. `echo $XDG_SESSION_TYPE` y `echo $WAYLAND_DISPLAY` (Wayland vs X11).
3. Preferencias → Apariencia → Pintado: la línea dice qué GPU ve la app, qué
   driver y **qué está pintando** (`GPU`, `GPU (pintado en CPU)` o `software`),
   más `GM_RENDERER=…` cuando hay override.
4. Confirmar que **no** haya `WEBKIT_*` de más en el entorno del proceso
   (`tr '\0' '\n' < /proc/<pid>/environ | grep WEBKIT`): el modo acelerado no
   fija ninguna.
5. Comparar con `GM_RENDERER=fast`; si empeora, el modo automático está de más
   para esa familia.
6. Si el `WebKitWebProcess` muere o la vista queda muerta, revisar la fuga:
   `ls -l /proc/<WebKitWebProcess>/fd | grep -c sync_file` dos veces con un
   minuto de uso entre medio. Si crece, `GM_RENDERER=cpu` (y `safe` si eso no
   alcanza). Medir **usando la app**: un contador plano en reposo no dice nada.

## Pendiente (2.x)

- La app todavía no maneja la muerte del `WebKitWebProcess` (no hay
  `web-process-terminated` ni recarga): la ventana sobrevive y la vista queda
  muerta. Trabajo posterior.
- Detección de **software rendering** (`llvmpipe`): hoy cae en acelerado, que es
  correcto, pero conviene avisar en Preferencias que la GPU no se está usando.
- Validar el modo `cpu` con uso intenso sostenido en la máquina A (la medición
  cubre 18 muestras / ~2 min de uso normal).
