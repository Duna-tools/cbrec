# Registro de cambios

## Pendiente de publicación · beta

- TUI con Inicio que carga el catálogo del sitio, búsqueda por URL o `@usuario`, tags y páginas navegables.
- Conexión de sesión guiada por navegador, instrucciones de sesión abierta y cancelación del receptor.
- Búsquedas cancelables, plazo de ocho segundos y conservación de resultados ante errores.
- Miniaturas con caché HTTP y píxeles nativos cuando el terminal confirma soporte gráfico.
- Conservación de grabaciones y metadatos ante fallos y cierre de procesos.
- Validaciones de red y sesión, límites de recursos y regresiones de concurrencia.
- CI con cobertura mínima del 90 %, QA de terminal y comprobación de artefactos.
- Flujo `beta` → `main`, tags preliminares y metadatos públicos bajo Duna-tools.
- Las grabaciones incluyen el audio, que el sitio envía como pista aparte (`EXT-X-MEDIA`).
- Al terminar, el MP4 fragmentado se reescribe como MP4 normal: VLC ya no muestra bloques al adelantar.
- TUI rediseñada: pestañas, una sola fila de atajos, salas con tiempo en directo, tags y ⏺; solo se redibuja cuando algo cambia.
- Sin código `unsafe`: las llamadas al sistema usan `rustix` y `unsafe_code = "forbid"` lo impide en todo el proyecto.

Esta sección describe cambios en desarrollo; no constituye una release estable.
Las versiones publicadas se consultan en [Releases](https://github.com/Duna-tools/cbrec/releases).
