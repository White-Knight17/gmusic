# Política de seguridad

## Reportar una vulnerabilidad

Si encontrás una vulnerabilidad en G-Music, **no abras un issue público**. Reportala por email a:

**security@white-knight17.dev**

(si el dominio no existe todavía, abrí un issue privado en GitHub con la etiqueta `security` — GitHub permite issues privados en repos con esa configuración habilitada).

## Qué incluir en el reporte

- Descripción del problema y cómo reproducirlo.
- Versión afectada (Ajustes → General → Acerca de, o el tag del release).
- Impacto: qué puede hacer un atacante con esto.
- Si ya tenés un fix propuesto, incluílo.

## Qué está en scope

- El binario de G-Music (AppImage, rpm, deb, Flatpak).
- El updater (cadena de descarga, verificación de firma, instalación).
- El manejo de credenciales (config.json, servers.json, soundcloud.json).
- La escritura de archivos del usuario (tags, carátulas, organizar, backup).
- El IPC entre el frontend y el núcleo (inyección, escalación de permisos).

## Qué NO está en scope

- Vulnerabilidades en dependencias de terceros que no sean explotables a través de G-Music.
- Ataques que requieren acceso físico o al filesystem del usuario.
- Problemas de rendimiento o disponibilidad (no es un servicio).
- Vulnerabilidades en WebKitGTK/GTK (reportalas a sus proyectos).

## Tiempos de respuesta

- Acuse de recibo: 48 horas.
- Evaluación inicial: 7 días.
- Fix para vulnerabilidades críticas: 14 días.
- Publicación del advisory: después del fix, coordinado con el reportante.

## Reconocimiento

Los reportantes que envíen vulnerabilidades válidas serán acreditados en el changelog de la versión que incluya el fix (a menos que prefieran anonimato).

## Claves de firma

La clave pública del updater está en `src-tauri/tauri.conf.json` y `src-tauri/src/updates.rs`. Si creés que la clave privada fue comprometida, reportalo con la misma urgencia que una vulnerabilidad crítica.