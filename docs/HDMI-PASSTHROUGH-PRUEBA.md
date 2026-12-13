# Probar multicanal y passthrough por HDMI (pendiente de hardware)

> Anotado para cuando haya un **receptor/AVR o soundbar por HDMI**. Todo el código
> ya está: esto es el procedimiento de verificación. No hace falta tocar nada más
> que lo que dice el paso 0.

## Estado de partida (medido en esta máquina, 2026-11-17)

| cosa | dato |
|---|---|
| HDMI conectado | `hw:CARD=NVidia,DEV=3` = monitor **C27F390**, `CHANNELS: 2`, `RATE: 32000–48000` |
| HDMI que sí acepta surround | `hw:CARD=NVidia,DEV=7` y `DEV=8`: `CHANNELS: [2 8]`, `RATE: 32000–192000`, `S16_LE S32_LE` |
| IEC958 (`IEC958_SUBFRAME_LE`) | **ningún PCM de esta máquina lo anuncia** → hoy el passthrough siempre cae a PCM |
| analógico | `hw:CARD=PCH,DEV=0`, 2 canales, hasta 192 kHz, **siempre EBUSY** porque PipeWire lo tiene abierto |

## Paso 0 — lo único que falta en código

`.ac3` y `.dts` **no** están en `library.rs::SUPPORTED_EXTENSIONS`, así que la
biblioteca no los escanea. Para probar un archivo AC-3/DTS desde la app hay que
agregarlos ahí (dos líneas). Los FLAC 5.1 sí se escanean y se pueden probar ya.

## Paso 1 — averiguar qué expone el receptor

```bash
aplay -l                                  # ¿aparece un nuevo HDMI? anotá card/device
aplay -D hw:CARD=NVidia,DEV=7 --dump-hw-params /dev/zero
```

Mirá en la salida:

- `CHANNELS: [2 8]` → acepta 6/8 canales (podés probar **canales directos**).
- que `FORMAT` incluya **`IEC958_SUBFRAME_LE`** → recién ahí el passthrough
  AC3/DTS es posible de verdad.

Si el device no está listo porque PipeWire lo tiene tomado: `pactl list short sinks`
y elegí el perfil surround desde tu panel de sonido (o `pavucontrol`).

## Paso 2 — probar 6 canales SIN la app (aísla el hardware del software)

```bash
# Un sweep por canal, para oír que cada uno sale por su parlante
speaker-test -D hw:CARD=NVidia,DEV=7 -c 6 -r 48000 -t wav -l 1
```

El receptor debería mostrar **"Multi In" / "PCM 5.1"** y el barrido debería
recorrer los seis. Si acá falla, el problema no es G-Music.

## Paso 3 — probar el passthrough SIN la app

```bash
# AC-3 de prueba (5.1, 48 kHz)
ffmpeg -f lavfi -i "sine=frequency=440:duration=5" -af "pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0" \
       -c:a ac3 -b:a 448k -ar 48000 -ac 6 /tmp/test51.ac3
ffmpeg -i /tmp/test51.ac3 -c:a copy -f ac3 - | aplay -D hw:CARD=NVidia,DEV=7
```

El receptor debe mostrar **"Dolby Digital"** (no "PCM"). Si muestra PCM, el
bitstream no está pasando y el passthrough no es viable en ese device.

## Paso 4 — la app

1. Preferencias → Audio → elegí el dispositivo HDMI del receptor.
2. Reproducí un FLAC **5.1** (los de `GAMES/Namco Sounds/tekken 7/`).
   - Esperado en compartido: `5.1 · downmix a estéreo`.
   - Activá **Modo exclusivo** y esperá: `exclusive · hw:CARD=NVidia,DEV=7 ·
     48 kHz · 16-bit · 6 canales · sin conversión` y en la tarjeta
     `6 canales directos`. El receptor debe mostrar "Multi In".
3. Si agregaste `.ac3` al escaneo (paso 0), reproducí el archivo AC-3.
   - Con IEC958: `passthrough ac3 · activo` y el receptor en "Dolby Digital".
   - Sin IEC958: la app dice **"does not advertise IEC 958 … decoding it to PCM"**
     y el receptor queda en PCM. **Eso es lo correcto**, no un bug.

## Criterio para dar la tarea por cerrada

- [ ] `speaker-test` de 6 canales audible en el orden correcto (paso 2).
- [ ] El AC-3 suena como "Dolby Digital" en el receptor (paso 3).
- [ ] La app, en exclusivo, reporta `6 canales directos` y **no** hay error.
- [ ] Con un AC-3, la app reporta `passthrough active` **y** el receptor lo muestra.

## Lo que ya está probado sin receptor (no hace falta repetirlo)

- Downmix 5.1→estéreo con coeficientes documentados (ITU-R BS.775 / ATSC A/52),
  con tests: centro audible en ambos lados, surrounds a su lado, LFE −6 dB, clamp.
- Canales nativos por `hw:` con validación de cantidad y de channel map, con
  caída al downmix si el device o el mapa no acompañan.
- Framing IEC 61937/60958 (preámbulo B/M/W, paridad par, bit de no-audio, Pc/Pd,
  orden de bytes, padding) cubierto por tests unitarios — **sin escuchar**.
