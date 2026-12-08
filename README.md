# cbrec

[![CI estable](https://github.com/Duna-tools/cbrec/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Duna-tools/cbrec/actions?query=branch%3Amain)
[![CI beta](https://github.com/Duna-tools/cbrec/actions/workflows/ci.yml/badge.svg?branch=beta)](https://github.com/Duna-tools/cbrec/actions?query=branch%3Abeta)

**Canales:** [`main`](https://github.com/Duna-tools/cbrec/tree/main) es estable;
[`beta`](https://github.com/Duna-tools/cbrec/tree/beta) contiene las mejoras en prueba.
[Contribuir](CONTRIBUTING.md) · [Ramas y releases](docs/development.md) · [Cambios](CHANGELOG.md) · [Seguridad](SECURITY.md)

Grabador de streams de Chaturbate escrito en Rust, con panel interactivo en la
terminal, búsqueda por URL o usuario y vigilancia automática de salas.

## Language / Idioma

- [Español](#español)
- [English](#english)
- [Releases](https://github.com/Duna-tools/cbrec/releases)
- [Threat Model](docs/threat_model.md)
- [License](#license--licencia)

---

## Español

### Descripción

**cbrec** reúne exploración, miniaturas y controles de grabación en una TUI con
teclado y ratón. Desde Inicio puedes recorrer el catálogo, buscar por `#tag`,
`@usuario` o URL y entrar en una sala para iniciar o detener su grabación.

También puedes grabar directamente desde la CLI o usar `watch` para vigilar varias
salas y grabar cuando se conecten. FFmpeg conserva audio y vídeo sin recodificar;
los archivos y sus metadatos se mantienen cuando una grabación se interrumpe.

![Inicio de cbrec: catálogo de salas, miniatura, paginación y controles de grabación](docs/images/tui-home.png)

*Captura de la TUI real con salas ficticias y un patrón de imagen sintético.
Las miniaturas usan gráficos nativos cuando el terminal los admite; la alternativa
por celdas tiene menor detalle. La captura no muestra reproducción de vídeo.*

<details>
<summary>Ver el asistente para conectar una sesión del navegador</summary>

![Asistente de sesión: selección del navegador e instrucciones para transferir la sesión](docs/images/tui-session.png)

El asistente pide elegir el navegador y mantenerlo abierto con la sesión iniciada.
La transferencia utiliza el puente local de Violentmonkey; cbrec no lee los
perfiles del navegador automáticamente.

</details>

Las capturas se generan con la [fixture visual](examples/tui_fixture.rs), sin red,
cuentas personales ni grabaciones. Consulta los [controles del panel](docs/tui.md).

### Inicio rápido

1. Instala un binario desde [Releases](https://github.com/Duna-tools/cbrec/releases) o compila el proyecto.
2. Comprueba el entorno:

```bash
cbrec doctor
```

3. Abre el panel interactivo:

```bash
cbrec tui
```

4. O graba directamente un modelo:

```bash
cbrec nombremodelo
```

Usa `cbrec --help` para ver todas las opciones. Las grabaciones se guardan bajo
`cb_rec/<modelo>` dentro del directorio de vídeos del sistema, salvo que indiques
`--output`.

### Características

| Característica | Descripción |
|---|---|
| Grabación directa | Sin configuración previa, arranca al instante |
| Daemon `watch` | Monitoriza modelos y graba automáticamente al conectarse |
| Autenticación | Soporte de cookie de sesión para rooms privados/fan-only |
| Sesión desde navegador | Puente local y efímero para Violentmonkey |
| Polling adaptativo | Intervalo corto con actividad, largo cuando todo está offline |
| Modo confirmación | `--ask` para pedir permiso antes de grabar cada modelo |
| Grabaciones paralelas | Hasta N modelos simultáneos configurable |
| Clips cortos | `--duration SECS` para grabaciones temporizadas |
| FFmpeg flexible | PATH, `--ffmpeg-path`, `CBREC_FFMPEG` o paquete Windows con FFmpeg incluido |
| Shutdown limpio | Ctrl+C detiene grabaciones activas correctamente |
| Salida estructurada | `--json` para `check` y `discover`; metadatos junto a cada grabación |
| Interfaz opcional | Inicio, búsqueda, miniaturas y grabación con `cbrec tui` |

### Instalación

#### Binarios precompilados

Descarga el binario para tu plataforma desde la [página de releases](https://github.com/Duna-tools/cbrec/releases):

| Plataforma | Archivo |
|---|---|
| Linux x86_64 | `cbrec-linux-x86_64` |
| Linux x86_64 (Debian/Ubuntu) | `cbrec-linux-x86_64.deb` |
| Linux x86_64 (Fedora/RHEL) | `cbrec-linux-x86_64.rpm` |
| Linux (Arch) | `PKGBUILD` |
| macOS x86_64 | `cbrec-macos-x86_64.tar.gz` |
| macOS Apple Silicon | `cbrec-macos-aarch64.tar.gz` |
| Windows x86_64 | `cbrec-windows-x86_64.msi`, `cbrec-windows-x86_64-portable.zip` o `cbrec-windows-x86_64.exe` |

La tabla refleja el pipeline actual. La release `v0.0.2` es anterior a parte de estos paquetes; todos estarán disponibles a partir de la siguiente release etiquetada.

Para Arch Linux:

```bash
makepkg -si
```

#### Compilar desde fuentes

Requisitos: Rust estable y FFmpeg disponible.

```bash
git clone https://github.com/Duna-tools/cbrec.git
cd cbrec
cargo build --release
```

El binario queda en `target/release/cbrec`.

### Uso

#### Grabación directa

```bash
# Grabar un modelo con detección automática de calidad
cbrec nombremodelo

# Grabar varios modelos en paralelo
cbrec alice bob charlie

# Usar un directorio de salida personalizado
cbrec nombremodelo -o ~/mis_videos

# Elegir calidad de video
cbrec nombremodelo -q 720p

# Grabar un clip corto de 20 segundos
cbrec --duration 20 nombremodelo

# Usar una ruta personalizada a FFmpeg
cbrec nombremodelo --ffmpeg-path /usr/local/bin/ffmpeg

# Usar FFmpeg desde variable de entorno
CBREC_FFMPEG=/usr/local/bin/ffmpeg cbrec nombremodelo
```

La calidad por defecto es `best`: cbrec resuelve la variante de mayor resolución disponible y graba esa URL directa. Las variaciones de bitrate no implican por sí solas un cambio de resolución. Véanse el [diagnóstico y los límites de recuperación de red](docs/recording_recovery.md). Si usas `--duration`, el archivo se trata como clip explícito y no se marca como "archivo muy pequeño" por el umbral normal de grabaciones largas.

Las nuevas grabaciones se escriben directamente en un `.mp4` fragmentado, sin crear vídeos `.part.mp4`. Se copian audio y vídeo sin recodificar. Los fragmentos se guardan periódicamente para reducir la memoria de FFmpeg y conservar contenido legible ante una interrupción. Al terminar, también si se interrumpe, se reescribe como MP4 normal para que reproductores como VLC busquen sin bloques; si eso falla, se conserva el fragmentado.

Si ocurre un fallo, se conserva el archivo con datos y se informa su ruta. Su JSON usa `classification: "interrupted"`; el comando sigue notificando el fallo y `watch` aplica su pausa antes de reintentar con otro nombre. Un archivo que aún no tiene JSON no debe considerarse terminado. Las grabaciones menores al umbral se trasladan a `small/`, no se eliminan. Los `.part.mp4` anteriores se respetan y no se convierten automáticamente.

Cada grabación final crea un sidecar `archivo.mp4.json` con esquema v1, modelo, calidad solicitada, tiempos UTC, tamaño y clasificación. No almacena la URL del stream ni cookies.

Puedes pasar nombres de modelo o URLs de Chaturbate; cbrec normaliza ambos al mismo nombre interno antes de grabar, monitorizar o guardar en la lista.

#### Daemon de monitorización: `watch`

```bash
# Monitorizar y grabar automáticamente
cbrec watch alice bob charlie

# Pedir confirmación antes de grabar cada modelo
cbrec watch alice bob --ask

# Usar directorio y calidad personalizados
cbrec watch alice bob -o ~/grabaciones -q 1080p

# Usar cookie de sesión
cbrec watch alice bob --session-cookie "PHPSESSID=abc123; chaturbatesid=xyz"
```

Ejemplo de salida:

```text
=== cbrec watch iniciado ===
Monitorizando: alice, bob
Presiona Ctrl+C para detener

[14:30:01][alice] offline
[14:30:01][bob] offline
[14:30:01] Próximo ciclo en 60 s
[14:31:01][alice] ONLINE detectado
[14:31:01][alice] Iniciando grabacion...
```

Con `--ask`:

```text
[14:31:01][alice] ONLINE detectado
[14:31:01] ¿Grabar a alice ahora? [Y/n]: y
[14:31:02][alice] Iniciando grabacion...
```

#### Comandos auxiliares

```bash
# Verificar si un modelo está online
cbrec check nombremodelo

# Grabar explícitamente
cbrec record alice bob

# Grabar explícitamente un clip de 20 segundos
cbrec record alice --duration 20

# Listar calidades disponibles
cbrec alice -l

# Revisar FFmpeg, configuracion, salida y lista watch
cbrec doctor

# Descubrir hasta 20 modelos online por tag
cbrec discover --tag gaming

# Limitar los resultados
cbrec discover --tag gaming --limit 5

# Salida JSON para automatizacion
cbrec check alice --json
cbrec discover --tag gaming --json

# Panel TUI: inicio, búsqueda y grabación en segundo plano
cbrec tui
cbrec tui --tag gaming

# Ver ayuda
cbrec --help
cbrec watch --help
```

### Panel interactivo

Inicio carga el catálogo público del sitio. Pulsa `/` para buscar por `#tag`,
`@usuario` o URL; PgUp/PgDn o los botones recorren páginas de resultados.
`Enter` confirma la búsqueda al editar o entra en la sala seleccionada;
`o` abre vídeo y chat en el navegador;
`r` graba, `s` detiene y `g` muestra las grabaciones activas. `a` conecta una
sesión temporal con un asistente que pregunta qué navegador tienes abierto y
recuerda que debes tener tu sesión iniciada; `t` carga la miniatura, `+`/`-` hacen zoom y `f` amplía el panel.
El chat utiliza la sesión del navegador; la grabación, la sesión recibida por cbrec.
Las miniaturas conservan su resolución y usan gráficos del terminal cuando hay
soporte. Hay botones, selección con clic y navegación con rueda, además del teclado.
La detección automática consulta Kitty clásico y muestra píxeles reales cuando
el terminal responde. Verificado en Konsole 26.08.2; no hace falta cambiar de terminal.
`CBREC_IMAGE_PROTOCOL=text cbrec tui` conserva el modo de compatibilidad con detalle limitado.
Consulta [la guía del panel](docs/tui.md) para los controles y límites.

### Autenticación

Para acceder a rooms privados o fan-only, o para reducir bloqueos durante el polling, puedes usar una cookie de sesión. Para una sola ejecución, prefiere la sesión temporal de Violentmonkey: evita exponer la cookie en el shell y no la guarda en disco.

Opción persistente, archivo de configuración:

```toml
# ~/.config/cbrec/config.toml
[auth]
session_cookie = "PHPSESSID=valor; chaturbatesid=valor"
```

Opción para scripts o sesiones temporales:

```bash
CBREC_SESSION_COOKIE="PHPSESSID=valor; chaturbatesid=valor" cbrec watch alice
```

Opción compatible pero menos segura, flag en línea de comandos:

```bash
cbrec watch alice --session-cookie "PHPSESSID=valor; chaturbatesid=valor"
```

Evita `--session-cookie` cuando puedas: puede quedar visible en el historial del shell o en listados de procesos.

Cómo obtener la cookie:

1. Inicia sesión en `chaturbate.com` en tu navegador.
2. Abre DevTools con F12.
3. Ve a **Application** > **Cookies** > `https://chaturbate.com`.
4. Copia `sessionid` si está presente. También se admiten `PHPSESSID` y `chaturbatesid` para sesiones que los utilicen.

La cookie se usa para consultar el contexto de la sala en `watch`, `record` y `check`. No se envía a las playlists multimedia ni a FFmpeg: estos usan la URL autorizada devuelta por el sitio. Los streams que exijan reenviar la cookie de la cuenta al servidor multimedia no están soportados; una cookie no concede acceso que la cuenta no tenga.

#### Sesión temporal con Violentmonkey

Para evitar copiar la cookie a la terminal, usa el userscript incluido en
[`scripts/cbrec-violentmonkey.user.js`](scripts/cbrec-violentmonkey.user.js).

1. Crea un userscript nuevo en Violentmonkey y pega el contenido del archivo.
2. Ejecuta el comando que necesite la sesión:

```bash
cbrec --browser-session watch alice
```

3. En la pestaña de Chaturbate con la sesión deseada, abre el menú de
   Violentmonkey, selecciona `Enviar sesión a cbrec` y pega la dirección que
   muestra la terminal.

El receptor está limitado a `127.0.0.1`, acepta una sola sesión durante dos
minutos y la mantiene únicamente para esa ejecución de cbrec. No modifica
`config.toml` ni escribe la cookie en logs, argumentos o archivos.

Con varios navegadores, perfiles o ventanas privadas, ejecuta el userscript
desde la pestaña que contiene la sesión que quieres usar. Para cookies
`HttpOnly`, Violentmonkey 2.35.1 o posterior debe tener habilitado ese permiso
globalmente y para el script; además, la extensión debe estar permitida en modo
incógnito o privado cuando corresponda.

### Configuración

Archivo en Linux: `~/.config/cbrec/config.toml`. `CBREC_CONFIG_DIR` permite elegir otro directorio para `config.toml` y `watched.toml` en cualquier plataforma.

```toml
[general]
# Directorio base donde se guardan las grabaciones.
# Se crea cb_rec/<modelo> dentro de esta ruta.
output_root = "~/Videos"

# Tamaño mínimo de archivo en bytes.
# Archivos menores se mueven a /small. Debe ser mayor a 0.
min_file_size = 262144000

# Espacio libre minimo; 0 desactiva la proteccion.
min_free_space = 2147483648

[naming]
# Variables: {year}, {month}, {day}, {hour}, {minute}, {second}, {model}
# Debe ser una ruta relativa y no puede contener ..
template = "{year}.{month}.{day}_{hour}.{minute}.{second}_{model}.mp4"

[watch]
# Todos los intervalos deben ser mayores a 0.
poll_interval_secs = 60
poll_interval_idle_secs = 300
idle_threshold_mins = 30
# Rango seguro: 1..16
max_simultaneous = 3

[auth]
# session_cookie = "PHPSESSID=abc123; chaturbatesid=xyz"
```

### Arquitectura por responsabilidades

El código se organiza para separar reglas, orquestación, adaptadores y la interfaz
de terminal. No es necesario conocer esta estructura para usar el programa.

Para modificarlo, consulta el [mapa de dependencias y recorridos](docs/architecture.md)
y las [áreas de mantenimiento](MAINTAINERS.md).

```text
src/
├── domain/                  # Tipos validados y contratos
├── application/             # Grabación, watch y comandos
├── infrastructure/          # Chaturbate, FFmpeg, configuración y sesión local
└── presentation/            # CLI, salida y TUI opcional
```

### Desarrollo

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test
cargo build --release
```

El CI ejecuta además las pruebas en Linux, macOS y Windows, auditoría de
dependencias y cobertura en Linux. Incluye una grabación sintética con FFmpeg/ffprobe,
valida el inventario completo antes de publicar y repite los controles semanalmente.
Las pruebas HTTP requieren poder abrir puertos en localhost; si no pueden, fallan explícitamente.
Para ejecutar la prueba multimedia local: `cargo test ffmpeg_smoke_records_playable_timed_clip -- --ignored`.

#### Publicar una release

Las pruebas se ejecutan en cada push. El empaquetado y la publicación se
activan con un tag `v*`; el tag debe coincidir con la versión de `Cargo.toml`.

```bash
git tag vX.Y.Z
git push origin vX.Y.Z
```

### Troubleshooting

**El modelo no está online**

```text
[ERROR] El modelo 'nombremodelo' no esta online o no se pudo obtener el stream
Puedes verificar el estado con: cbrec check nombremodelo
```

Verifica que el nombre sea correcto y que esté transmitiendo.

**Archivo muy pequeño o movido a `/small`**

El stream duró muy poco o FFmpeg no recibió suficientes datos para una grabación normal. Ajusta `min_file_size` en la configuración si quieres cambiar ese umbral. Para clips cortos intencionales, usa `--duration`.

**Error de red o timeout**

El cliente reintenta automáticamente con backoff exponencial. Si persiste, verifica tu conexión.

**Bloqueo de Cloudflare en modo `watch`**

Una sesión válida puede ser necesaria para rooms privados o fan-only. Para una
sesión temporal, prefiere `--browser-session` con Violentmonkey.

**FFmpeg no encontrado**

```bash
cbrec nombremodelo --ffmpeg-path /ruta/a/ffmpeg
CBREC_FFMPEG=/ruta/a/ffmpeg cbrec nombremodelo
```

En Windows, el instalador `.msi` y el paquete `portable.zip` incluyen `ffmpeg.exe`. El binario `cbrec.exe` suelto requiere tener FFmpeg instalado o configurar la ruta.

### Requisitos

- FFmpeg incluido en Windows MSI/portable zip, en el PATH, especificado con `--ffmpeg-path` o con `CBREC_FFMPEG`.
- Conexión a internet.

---

## English

### Description

**cbrec** records Chaturbate streams from the command line. Pass one or more model names and recording starts immediately. With `watch`, cbrec can monitor models in the background and automatically start recording when they go online.

### Quick start

1. Install a binary from [Releases](https://github.com/Duna-tools/cbrec/releases) or build the project.
2. Check the environment:

```bash
cbrec doctor
```

3. Record a model:

```bash
cbrec modelname
```

Use `cbrec --help` to see all options. Recordings are stored under
`cb_rec/<model>` inside the system video directory unless `--output` is used.

### Features

| Feature | Description |
|---|---|
| Direct recording | No setup required, starts immediately |
| `watch` daemon | Monitors models and records automatically when they go online |
| Authentication | Session cookie support for private/fan-only rooms |
| Browser session | Ephemeral local bridge for Violentmonkey |
| Adaptive polling | Short interval when activity exists, longer interval when everything is offline |
| Confirmation mode | `--ask` asks before recording each model |
| Parallel recordings | Configurable limit for simultaneous recordings |
| Short clips | `--duration SECS` for timed recordings |
| Flexible FFmpeg | PATH, `--ffmpeg-path`, `CBREC_FFMPEG`, or Windows package with FFmpeg included |
| Clean shutdown | Ctrl+C stops active recordings properly |
| Structured output | `--json` for `check` and `discover`; metadata beside every recording |
| Optional interface | Home, search, thumbnails and recording with `cbrec tui` |

### Installation

#### Prebuilt binaries

Download the binary for your platform from the [releases page](https://github.com/Duna-tools/cbrec/releases):

| Platform | File |
|---|---|
| Linux x86_64 | `cbrec-linux-x86_64` |
| Linux x86_64 (Debian/Ubuntu) | `cbrec-linux-x86_64.deb` |
| Linux x86_64 (Fedora/RHEL) | `cbrec-linux-x86_64.rpm` |
| Linux (Arch) | `PKGBUILD` |
| macOS x86_64 | `cbrec-macos-x86_64.tar.gz` |
| macOS Apple Silicon | `cbrec-macos-aarch64.tar.gz` |
| Windows x86_64 | `cbrec-windows-x86_64.msi`, `cbrec-windows-x86_64-portable.zip`, or `cbrec-windows-x86_64.exe` |

The table reflects the current pipeline. Release `v0.0.2` predates some of these packages; all will be available starting with the next tagged release.

For Arch Linux:

```bash
makepkg -si
```

#### Build from source

Requirements: stable Rust and FFmpeg available.

```bash
git clone https://github.com/Duna-tools/cbrec.git
cd cbrec
cargo build --release
```

The binary is created at `target/release/cbrec`.

### Usage

#### Direct recording

```bash
# Record one model with automatic quality detection
cbrec modelname

# Record multiple models in parallel
cbrec alice bob charlie

# Use a custom output directory
cbrec modelname -o ~/my_videos

# Choose video quality
cbrec modelname -q 720p

# Record a short 20-second clip
cbrec --duration 20 modelname

# Use a custom FFmpeg path
cbrec modelname --ffmpeg-path /usr/local/bin/ffmpeg

# Use FFmpeg from an environment variable
CBREC_FFMPEG=/usr/local/bin/ffmpeg cbrec modelname
```

The default quality is `best`: cbrec resolves the highest available variant and records that direct URL. When `--duration` is used, the output is treated as an explicit clip and is not marked as a "small file" by the normal long-recording threshold.

New recordings are written directly to fragmented `.mp4` files without creating `.part.mp4` videos. Audio and video are copied without re-encoding. Periodically flushed fragments reduce FFmpeg memory use and retain readable content after an interruption. When it finishes, even after an interruption, it is rewritten as a regular MP4 so players such as VLC can seek without blocky artifacts; if that fails, the fragmented file is kept.

Failures preserve nonempty recordings and report their paths. Their JSON uses `classification: "interrupted"`; the command still reports failure and `watch` applies its cooldown before retrying with another name. A file without JSON must not be considered finished. Recordings below the size threshold are moved to `small/`, not deleted. Existing `.part.mp4` files are preserved and are not automatically converted.

Each completed recording creates a `file.mp4.json` sidecar with schema v1, model, requested quality, UTC timestamps, size, and classification. Stream URLs and cookies are not stored.

You can pass model names or Chaturbate URLs; cbrec normalizes both to the same internal model name before recording, watching, or saving to the list.

#### Monitoring daemon: `watch`

```bash
# Monitor and record automatically
cbrec watch alice bob charlie

# Ask before recording each model
cbrec watch alice bob --ask

# Use custom output directory and quality
cbrec watch alice bob -o ~/recordings -q 1080p

# Use a session cookie
cbrec watch alice bob --session-cookie "PHPSESSID=abc123; chaturbatesid=xyz"
```

Example output:

```text
=== cbrec watch started ===
Monitoring: alice, bob
Press Ctrl+C to stop

[14:30:01][alice] offline
[14:30:01][bob] offline
[14:30:01] Next cycle in 60 s
[14:31:01][alice] ONLINE detected
[14:31:01][alice] Starting recording...
```

With `--ask`:

```text
[14:31:01][alice] ONLINE detected
[14:31:01] Record alice now? [Y/n]: y
[14:31:02][alice] Starting recording...
```

#### Helper commands

```bash
# Check whether a model is online
cbrec check modelname

# Explicit record command
cbrec record alice bob

# Explicitly record a 20-second clip
cbrec record alice --duration 20

# List available qualities
cbrec alice -l

# Check FFmpeg, configuration, output, and watch list
cbrec doctor

# Discover online models by tag
cbrec discover --tag gaming --limit 5

# JSON output for automation
cbrec check alice --json
cbrec discover --tag gaming --json

# Interactive home and background recording
cbrec tui
cbrec tui --tag gaming

# Show help
cbrec --help
cbrec watch --help
```

### Authentication

Use a session cookie to access private or fan-only rooms, or to reduce polling blocks. For a single run, prefer the temporary Violentmonkey session: it avoids exposing the cookie in the shell and does not store it on disk.

Persistent option, configuration file:

```toml
# ~/.config/cbrec/config.toml
[auth]
session_cookie = "PHPSESSID=value; chaturbatesid=value"
```

Option for scripts or temporary sessions:

```bash
CBREC_SESSION_COOKIE="PHPSESSID=value; chaturbatesid=value" cbrec watch alice
```

Compatible but less safe option, command-line flag:

```bash
cbrec watch alice --session-cookie "PHPSESSID=value; chaturbatesid=value"
```

Avoid `--session-cookie` when possible: it may be visible in shell history or process listings.

How to get the cookie:

1. Log in to `chaturbate.com` in your browser.
2. Open DevTools with F12.
3. Go to **Application** > **Cookies** > `https://chaturbate.com`.
4. Copy `sessionid` if present. `PHPSESSID` and `chaturbatesid` are also supported for sessions that use them.

The cookie authenticates room-context requests for `watch`, `record`, and `check`. It is not forwarded to media playlists or FFmpeg, which use the authorized URL returned by the site. Streams requiring the account cookie at the media server are unsupported; a cookie cannot grant access the account does not have.

#### Temporary session with Violentmonkey

To avoid copying a cookie into the terminal, use the bundled
[`scripts/cbrec-violentmonkey.user.js`](scripts/cbrec-violentmonkey.user.js).

1. Create a new userscript in Violentmonkey and paste the file contents.
2. Run the command that needs the session:

```bash
cbrec --browser-session watch alice
```

3. In the Chaturbate tab containing the desired session, open the
   Violentmonkey menu, choose `Enviar sesión a cbrec`, and paste the address
   shown by the terminal.

The receiver is limited to `127.0.0.1`, accepts one session for two minutes,
and keeps it only for that cbrec process. It does not modify `config.toml` or
write the cookie to logs, arguments, or files.

With multiple browsers, profiles, or private windows, run the userscript from
the tab that contains the session to use. For `HttpOnly` cookies, Violentmonkey
2.35.1 or later must enable that permission globally and for the script; the
extension must also be allowed in incognito or private mode when applicable.

### Configuration

Linux file: `~/.config/cbrec/config.toml`. Set `CBREC_CONFIG_DIR` to choose another directory for `config.toml` and `watched.toml` on any platform.

```toml
[general]
# Base directory where recordings are stored.
# cb_rec/<model> is created inside this path.
output_root = "~/Videos"

# Minimum file size in bytes.
# Smaller files are moved to /small. Must be greater than 0.
min_file_size = 262144000

# Minimum free disk space; 0 disables the safeguard.
min_free_space = 2147483648

[naming]
# Variables: {year}, {month}, {day}, {hour}, {minute}, {second}, {model}
# Must be a relative path and cannot contain ..
template = "{year}.{month}.{day}_{hour}.{minute}.{second}_{model}.mp4"

[watch]
# All intervals must be greater than 0.
poll_interval_secs = 60
poll_interval_idle_secs = 300
idle_threshold_mins = 30
# Safe range: 1..16
max_simultaneous = 3

[auth]
# session_cookie = "PHPSESSID=abc123; chaturbatesid=xyz"
```

### Architecture by responsibility

The code separates validated types, orchestration, adapters, and the terminal
interface. This structure is not required to use the program.

```text
src/
├── domain/                  # Validated types and contracts
├── application/             # Recording, watch, and commands
├── infrastructure/          # Chaturbate, FFmpeg, configuration, and local session
└── presentation/            # CLI, output, and optional TUI
```

### Development

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test
cargo build --release
```

CI also runs tests on Linux, macOS, and Windows, dependency auditing, and Linux
coverage checks. It records a synthetic clip using FFmpeg/ffprobe, validates the complete
release inventory before publishing, and reruns checks weekly. HTTP tests require
localhost sockets and fail explicitly when unavailable.
Run the local media check with `cargo test ffmpeg_smoke_records_playable_timed_clip -- --ignored`.

#### Publish a release

Tests run on every push. Packaging and publishing are triggered by a `v*` tag;
the tag must match the version in `Cargo.toml`.

```bash
git tag vX.Y.Z
git push origin vX.Y.Z
```

### Troubleshooting

**The model is not online**

```text
[ERROR] Model 'modelname' is not online or the stream could not be fetched
You can check the state with: cbrec check modelname
```

Check that the model name is correct and that the model is currently broadcasting.

**Small file or moved to `/small`**

The stream was too short or FFmpeg did not receive enough data for a normal recording. Adjust `min_file_size` in the configuration if you want to change that threshold. For intentional short clips, use `--duration`.

**Network error or timeout**

The client retries automatically with exponential backoff. If it persists, check your connection.

**Cloudflare block in `watch` mode**

A valid session can be required for private or fan-only rooms. For a temporary
session, prefer `--browser-session` with Violentmonkey.

**FFmpeg not found**

```bash
cbrec modelname --ffmpeg-path /path/to/ffmpeg
CBREC_FFMPEG=/path/to/ffmpeg cbrec modelname
```

On Windows, the `.msi` installer and `portable.zip` package include `ffmpeg.exe`. The standalone `cbrec.exe` binary requires FFmpeg to be installed or configured explicitly.

### Requirements

- FFmpeg included in Windows MSI/portable zip, available in PATH, specified with `--ffmpeg-path`, or configured with `CBREC_FFMPEG`.
- Internet connection.

---

## License / Licencia

MIT
