# ¿Las funciones de MusicBee existen en Linux?

Análisis pedido para decidir qué agregar a G-Music. La columna "en Linux" se
verificó contra los repositorios de la máquina de desarrollo (`dnf`/`rpm`), no de
memoria; la columna "evidencia" sale del binario de referencia, no de un blog.

## Método y límites (leer antes de citar)

- Sujeto: `~/Descargas/musicbee/MusicBee/MusicBee.exe`, sha256
  `4b08ff9f1bdbf3d9e124fefb0969f1b706cfcb8165c0be90b28a0c2c5c99488d`, PE x86,
  .NET 4.8 (confirmado por REA y por la evidencia previa del repo).
- REA `inspect_managed_members`: **2.533 tipos** inventariados con cobertura
  completa del TypeDef.
- **Límite duro 1**: el assembly está **ofuscado** — los nombres reales son
  `#=qSX$VViz7WCQ0tu8YyGLyIAz6vstdwzman7Vc0vu_KAc=`. El inventario de tipos sirve
  para contar, no para nombrar módulos.
- **Límite duro 2**: `member_refs`, `call_edges`, `field_accesses` y `user_strings`
  quedaron **incompletos** por capacidad de decodificación ("Member decoding
  exceeded capacity after the type inventory was admitted"). No se puede afirmar
  ausencia de nada desde esas colecciones.
- **Límite duro 3**: Ghidra no termina el import en 330 s en este host (i3 de 2
  núcleos); no hay descompilación nativa. Tampoco hace falta: es IL.
- Lo que **sí** es firme: el manifiesto CLI (2.533 tipos, x86) y **12.189 strings
  UTF-16** del binario (`strings -el`), que es el vocabulario real de menús,
  preferencias y mensajes. Toda la columna "evidencia" de abajo cita esos strings
  o las DLLs de la instalación.

## Bloques funcionales

| # | Función | Evidencia en el binario | ¿Existe en Linux? | Con qué |
|---|---|---|---|---|
| 1 | Salida de audio exclusiva (bit-perfect) | `ASIO`, `Asio Output Configuration`, `ASIO.msg.*`, `WASAPI` (8), `resampl` (8) | **Parcial** | ALSA `hw:` (sí, bit-perfect); PipeWire necesita configuración explícita. No hay "WASAPI-exclusive" como concepto |
| 2 | DSP de terceros | `DSP Plugins`, `.dsp` (5) | **Sí** | LV2/LADSPA (`lv2`, `lilv` en el repo); puente para VST |
| 3 | Resampling de calidad | `resampl` (8) | **Sí** | `soxr` (instalado) |
| 4 | EQ, crossfade, ReplayGain | `equalis` (21), `crossfade` (12), `replaygain` (37) | **Sí** | EQ ya propio en G-Music; ReplayGain con `rsgain` o cálculo offline |
| 5 | Códecs propios (BASS + 22 plugins) | DLLs `bass*.dll`, extensiones `.ape .ofr .tta .spx .mpc .wma .dsf` | **Sí** | ffmpeg/symphonia (G-Music ya: nativo + fallback ffmpeg) |
| 6 | Rip de CD + AccurateRip + CD-TEXT + CUE | `accurateRip`, `Accurate rip failed`, `cd ripping` (247), `cue` (31) | **Sí** | `whipper` (implementa AccurateRip), `cdparanoia`, `abcde` — los tres en el repo |
| 7 | Sincronización de dispositivos | `Device Synchronisation`, `Devices.DeviceSettings.SyncToDatabase`, `PlaylistsSyncAll`, `PodcastsSyncAll` | **Sí** | MTP: `libmtp` (instalado); iPod: `libgpod` (repo); carpetas: ya implementado en G-Music |
| 8 | Radio por internet | `radio` (49) | **Sí** | Radio Browser (ya implementado) |
| 9 | Podcasts con suscripción y sync | `podcast` (81) | **Sí** | RSS propio (ya implementado) |
| 10 | Scrobbling y biografía | `last.fm` (49) | **Sí** | API pública de Last.fm |
| 11 | Metadatos y portadas online | `musicbrainz` (10), `auto-tag` (76) | **Sí** | MusicBrainz + Cover Art Archive (ya implementado); VGMdb pendiente de decidir |
| 12 | Biblioteca: carpetas monitoreadas, Inbox, duplicados, organizar | `monitored` (29), `duplicate` (57), `organis/organiz` (120) | **Sí** | Ya implementado en G-Music |
| 13 | Auto-DJ | `auto-dj` (79) | **Sí** | Ya implementado: reglas en Ajustes → Reproductor (una sola config para la cola y para el piloto del DJ), Iniciar/Detener en Controles |
| 14 | Wave bar (forma de onda) | `wave bar/waveform` (19) | **Sí** | Hecho: picos decodificados y cacheados por archivo (`track_waveform`), pintados en la barra de reproducción y en los platos del DJ; sin picos (stream, radio, podcast, formato que nada decodifica) queda la barra sólida. La barra de reproducción se elige en **Ajustes → Apariencia** (*Forma de onda* / *Barra simple*); los platos del DJ siempre dibujan la onda |
| 14b | Calificación ★ como criterio (Top Rated, reglas) | `rating` / `Top Rated` | **Sí** | `rating:` en el filtro (SQL y en memoria con la misma regla), campo Calificación en smart playlists, columna Calificación del navegador (*Mejor valorados (N★+) · 5★ · Sin calificar*, umbral en Ajustes → Biblioteca), menú de fila con 5 estrellas, teclas `0`-`5` sobre la selección y promedio por disco en la grilla de portadas |
| 15 | Theater Mode (pantalla completa con HTML) | `theater` (7) | **Sí, y es nuestro terreno** | Ya tenemos un WebView: es la misma idea |
| 16 | Mini player / Compact player | `mini player` (33), `compact` (56) | **Sí** | Layout propio |
| 17 | Visualizador | `visuali` (42) | **Sí** | `projectM`/`libvisual` (no está empaquetado en el repo de esta máquina: habría que empaquetarlo) |
| 18 | Skins (`.xmlc` propio) | `skin` (45), `AddSkin` | **No**, y no hace falta | Formato propietario; G-Music tiene 18 temas CSS equivalentes en función |
| 19 | Integración con Windows (jump lists, Aero, taskbar, hotkeys) | `jump list/taskbar` (10), `hotkey` (40), `tray` (11) | **Parcial** | Reemplazos: MPRIS (`playerctl` en el repo), atajos globales por portal XDG, bandeja (ya hay), notificaciones libnotify |
| 20 | Interop con Windows Media Player / iTunes | DLLs de interop `AxWMPLib`, `iTunes*` | **No** | No hay equivalente ni hace falta; el motor es propio |
| 21 | DRM / PlayReady | — | **No** | Fuera de alcance por diseño (y por licencia) |
| 22 | "Send to" (dispositivo, conversor, rip) | `Send To: Inbox`/`Library`, `FileConverterAddToInbox` | **Parcial** | El **conversor** y el **sync a dispositivo** ya son alcanzables desde el menú de la fila (*Enviar a*: *Convertir copia…*, *Enviar al dispositivo…*, sobre la selección). Sigue faltando lo demás del original: los destinos *Inbox* y *Library*, el rip y el encadenado a otras vistas |

## Respuesta corta

- **Existen en Linux**: salida de audio (compartida y bit-perfect por ALSA),
  DSP (LV2), resampling (soxr), EQ/crossfade/ReplayGain, todos los códecs que
  MusicBee trae, rip de CD **con AccurateRip** (whipper), MTP e iPod, radio,
  podcasts, scrobbling, metadatos online, biblioteca/inbox/duplicados/organizar,
  Auto-DJ, wave bar, Theater Mode, mini player, visualizador, MPRIS, bandeja,
  atajos globales.
- **No existen (o son parciales)**: WASAPI-exclusive/ASIO *como API* (se
  sustituye por ALSA `hw:`), introspección con WMP/iTunes, DRM/PlayReady, skins
  `.xmlc`, jump lists/Aero/taskbar, y el motor BASS como caja (se reemplaza por
  ffmpeg/symphonia).
- **Lo que no depende de la plataforma y falta en G-Music es decisión nuestra**,
  no límite de Linux: ver `docs/PENDING.md`.
