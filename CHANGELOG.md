# Registro de cambios

## v0.0.4 · 2026-12-10

- La grabación continúa en el mismo archivo tras suspender el equipo o perder la red: se renueva la dirección caducada del stream; si la sala ya no emite, termina con normalidad.
- Mientras graba, Linux no entra en suspensión automática por inactividad (`systemd-inhibit`).
- Al terminar, el MP4 fragmentado se reescribe como MP4 normal sin recodificar para poder adelantar en VLC.
- Menos memoria: cbrec ~1,2 MiB y FFmpeg ~18 MiB por grabación (antes 5,3 y ~41 MiB); la TUI en reposo usa 4,1 MiB y casi no despierta la CPU.
- TUI: miniatura con el fotograma en vivo, sin parpadeo al moverse y sin la etiqueta del protocolo gráfico.
- Dependencias actualizadas por avisos de seguridad: `serde_json`, `url` y `quinn-udp`.

La continuación se probó congelando la grabación 100 s, no con suspensiones de horas.
Consulta los límites en [recuperación](docs/recording_recovery.md).

## v0.0.3 · 2026-11-05

- TUI con Inicio que carga el catálogo del sitio, búsqueda por URL o `@usuario`, tags y páginas navegables.
- Conexión de sesión guiada por navegador, instrucciones de sesión abierta y cancelación del receptor.
- Búsquedas cancelables, plazo de ocho segundos y conservación de resultados ante errores.
- Miniaturas con caché HTTP y píxeles nativos cuando el terminal confirma soporte gráfico.
- Recuperación de segmentos HLS truncados con reintentos y memoria acotados, sin recodificar.
- Conservación de grabaciones, metadatos y diagnósticos finales ante fallos y cierre de procesos.
- Validaciones de red y sesión, límites de recursos y regresiones de concurrencia.
- CI con cobertura mínima del 90 %, QA de terminal y comprobación de artefactos.
- Flujo `beta` → `main`, tags preliminares y metadatos públicos bajo Duna-tools.
- Las grabaciones incluyen el audio, que el sitio envía como pista aparte (`EXT-X-MEDIA`).
- Al terminar, el MP4 fragmentado se reescribe como MP4 normal: VLC ya no muestra bloques al adelantar.
- TUI rediseñada: pestañas, una sola fila de atajos, salas con tiempo en directo, tags y ⏺; solo se redibuja cuando algo cambia.
- Sin código `unsafe`: las llamadas al sistema usan `rustix` y `unsafe_code = "forbid"` lo impide en todo el proyecto.

Los reintentos no reparan una fuente dañada ni garantizan recuperar interrupciones
permanentes. No se han verificado emisiones de horas ni todos los protocolos
gráficos nativos. Consulta los límites en [recuperación](docs/recording_recovery.md)
y [miniaturas](docs/thumbnail_rendering.md).

Las versiones publicadas se consultan en [Releases](https://github.com/Duna-tools/cbrec/releases).
