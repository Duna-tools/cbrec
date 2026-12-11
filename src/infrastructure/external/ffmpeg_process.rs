//! Supervisa FFmpeg, la recuperación acotada de red y el cierre de grabaciones.
//!
//! Conserva los diagnósticos finales sin exponer URLs multimedia ni cookies.

use crate::infrastructure::InfrastructureError;
use std::collections::VecDeque;
use std::future;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin};
use tokio::sync::watch;
use tokio::time::{Duration, Instant};

const SHUTDOWN_GRACE_SECS: u64 = 15;
const STALL_TIMEOUT_SECS: u64 = 120;
const STALL_CHECK_SECS: u64 = 5;
const DISK_CHECK_SECS: u64 = 30;
const MAX_FFMPEG_STDERR_BYTES: usize = 64 * 1024;

async fn read_bounded_stderr<R>(reader: &mut R, input_damaged: &AtomicBool) -> Vec<u8>
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut retained = VecDeque::with_capacity(MAX_FFMPEG_STDERR_BYTES);
    let mut chunk = [0_u8; 8 * 1024];
    let mut detection = Vec::with_capacity(chunk.len() + 64);

    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        if !input_damaged.load(Ordering::Relaxed) {
            detection.extend_from_slice(&chunk[..read]);
            let damaged = [
                b"Packet corrupt".as_slice(),
                b"corrupt input packet",
                b"failed too many times, skipping",
            ]
            .iter()
            .any(|marker| detection.windows(marker.len()).any(|part| part == *marker));
            if damaged {
                input_damaged.store(true, Ordering::Relaxed);
            }
            // El solape conserva avisos partidos entre lecturas, aunque el log salga de la cola.
            let discard = detection.len().saturating_sub(64);
            detection.drain(..discard);
        }
        let overflow = (retained.len() + read).saturating_sub(MAX_FFMPEG_STDERR_BYTES);
        retained.drain(..overflow);
        retained.extend(&chunk[..read]);
    }

    retained.into_iter().collect()
}

pub(super) async fn run_ffmpeg(
    ffmpeg_path: &Path,
    stream_url: &str,
    output_path: &Path,
    max_duration_secs: Option<u64>,
    min_free_space: u64,
    cancel_rx: Option<watch::Receiver<bool>>,
) -> Result<(), InfrastructureError> {
    let _sin_suspension = impedir_suspension_automatica();
    let result = grabar_con_alternativa(
        ffmpeg_path,
        stream_url,
        output_path,
        max_duration_secs,
        min_free_space,
        cancel_rx,
    )
    .await;
    desfragmentar_mp4(ffmpeg_path, output_path, min_free_space).await;
    result
}

/// Mientras viva el proceso, el sistema no se suspende por inactividad; suspender a mano o
/// cerrar la tapa sigue funcionando. Sin systemd no hay bloqueo y se graba igual.
fn impedir_suspension_automatica() -> Option<tokio::process::Child> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    // `cat` termina al cerrarse su stdin cuando se suelta el Child: no quedan procesos huérfanos.
    tokio::process::Command::new("systemd-inhibit")
        .args([
            "--what=idle",
            "--who=cbrec",
            "--why=Grabando un stream",
            "--mode=block",
            "cat",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()
}

/// VLC busca mal en MP4 fragmentado (bloques al adelantar); al terminar se reescribe
/// como MP4 normal sin recodificar. Ante cualquier fallo se conserva el fragmentado.
async fn desfragmentar_mp4(ffmpeg_path: &Path, path: &Path, min_free_space: u64) {
    let Ok(size) = tokio::fs::metadata(path)
        .await
        .map(|metadata| metadata.len())
    else {
        return;
    };
    if recording_format_args(path).is_empty()
        || !es_mp4_fragmentado(path).await
        || ensure_disk_space(path, size.saturating_add(min_free_space)).is_err()
    {
        return;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".remux");
    let temp = PathBuf::from(temp);
    let mut command = tokio::process::Command::new(ffmpeg_path);
    configure_process_isolation(&mut command);
    let remuxed = command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args(["-hide_banner", "-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0", "-c", "copy", "-f", "mp4", "-y"])
        .arg(&temp)
        .status()
        .await
        .is_ok_and(|status| status.success());
    // shortcut: se descarta si pierde más del 5 % (o 1 MiB en clips pequeños, donde pesan los moof);
    // contar paquetes con ffprobe sería exacto si aparecen falsos rechazos.
    let tolerance = (size / 20).max(1024 * 1024);
    let complete = tokio::fs::metadata(&temp)
        .await
        .is_ok_and(|metadata| metadata.len() >= size.saturating_sub(tolerance));
    if !(remuxed && complete && tokio::fs::rename(&temp, path).await.is_ok()) {
        let _ = tokio::fs::remove_file(&temp).await;
    }
}

async fn es_mp4_fragmentado(path: &Path) -> bool {
    let Ok(file) = tokio::fs::File::open(path).await else {
        return false;
    };
    // Con empty_moov el primer moof aparece en los primeros kilobytes.
    let mut head = Vec::new();
    file.take(64 * 1024).read_to_end(&mut head).await.is_ok()
        && head.windows(4).any(|part| part == b"moof")
}

async fn grabar_con_alternativa(
    ffmpeg_path: &Path,
    stream_url: &str,
    output_path: &Path,
    max_duration_secs: Option<u64>,
    min_free_space: u64,
    cancel_rx: Option<watch::Receiver<bool>>,
) -> Result<(), InfrastructureError> {
    let result = run_ffmpeg_once(
        ffmpeg_path,
        stream_url,
        output_path,
        max_duration_secs,
        min_free_space,
        cancel_rx.clone(),
        true,
    )
    .await;
    let unsupported = matches!(&result, Err(InfrastructureError::RecordingError(message)) if message.contains("seg_max_retry") && (message.contains("Unrecognized option") || message.contains("Option not found")));
    if unsupported {
        let empty = match tokio::fs::metadata(output_path).await {
            Ok(metadata) => metadata.len() == 0,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        };
        if empty {
            // FFmpeg anterior a 6.1 no ofrece este reintento; no reabrir datos ya escritos.
            return run_ffmpeg_once(
                ffmpeg_path,
                stream_url,
                output_path,
                max_duration_secs,
                min_free_space,
                cancel_rx,
                false,
            )
            .await;
        }
    }
    result
}

async fn run_ffmpeg_once(
    ffmpeg_path: &Path,
    stream_url: &str,
    output_path: &Path,
    max_duration_secs: Option<u64>,
    min_free_space: u64,
    cancel_rx: Option<watch::Receiver<bool>>,
    segment_retry: bool,
) -> Result<(), InfrastructureError> {
    let input_damaged = Arc::new(AtomicBool::new(false));
    if cancel_rx
        .as_ref()
        .is_some_and(|receiver| *receiver.borrow())
    {
        return Err(InfrastructureError::RecordingCancelled);
    }

    ensure_disk_space(output_path, min_free_space)?;

    let mut command = tokio::process::Command::new(ffmpeg_path);
    command.kill_on_drop(true);
    configure_process_isolation(&mut command);
    command
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("warning")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    command.env_remove("CBREC_SESSION_COOKIE");
    // Medido en emisiones reales: sondear 1 MB (5 MB por defecto) y una sola arena de glibc
    // bajan la memoria de FFmpeg de ~42 MiB a ~29 MiB con los mismos paquetes grabados.
    // 500 KB ahorraba más, pero deja poco margen para reconocer el formato a alta calidad.
    command.env("MALLOC_ARENA_MAX", "1");

    let mut child = command
        .args(duration_args(max_duration_secs))
        .args(["-probesize", "1000000", "-analyzeduration", "1000000"])
        .args(input_recovery_args(stream_url, segment_retry))
        .arg("-i")
        .arg(stream_url)
        .arg("-c")
        .arg("copy")
        .args(recording_format_args(output_path))
        .arg("-y")
        .arg(output_path)
        .spawn()
        .map_err(|e| {
            InfrastructureError::RecordingError(format!("Failed to start ffmpeg: {}", e))
        })?;
    // Child::wait cierra stdin; conservarlo permite finalizar con q antes de recurrir a señales.
    let mut stdin = child.stdin.take();
    let mut stderr_task = child.stderr.take().map(|mut stderr| {
        let damaged = input_damaged.clone();
        tokio::spawn(async move { read_bounded_stderr(&mut stderr, &damaged).await })
    });

    if let Some(mut cancel_rx) = cancel_rx {
        if *cancel_rx.borrow() {
            cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
            ensure_input_integrity(&input_damaged)?;
            return Err(InfrastructureError::RecordingCancelled);
        }

        tokio::select! {
            status = child.wait() => {
                check_exit_status(status, stderr_task.take()).await?;
            }
            _ = async { cancel_rx.wait_for(|value| *value).await.ok(); } => {
                cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
                ensure_input_integrity(&input_damaged)?;
                return Err(InfrastructureError::RecordingCancelled);
            }
            _ = wait_for_duration_limit(max_duration_secs) => {
                cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
                ensure_input_integrity(&input_damaged)?;
                return Err(InfrastructureError::RecordingCancelled);
            }
            _ = wait_for_stall(
                output_path,
                Duration::from_secs(STALL_TIMEOUT_SECS),
                Duration::from_secs(STALL_CHECK_SECS),
            ) => {
                cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
                return Err(InfrastructureError::RecordingError(format!(
                    "FFmpeg no escribio datos nuevos durante {} segundos",
                    STALL_TIMEOUT_SECS
                )));
            }
            available = wait_for_low_disk(output_path, min_free_space) => {
                cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
                return Err(low_disk_error(available?, min_free_space));
            }
        }
    } else {
        tokio::select! {
            status = child.wait() => {
                check_exit_status(status, stderr_task.take()).await?;
            }
            _ = wait_for_duration_limit(max_duration_secs) => {
                cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
                ensure_input_integrity(&input_damaged)?;
                return Err(InfrastructureError::RecordingCancelled);
            }
            _ = wait_for_stall(
                output_path,
                Duration::from_secs(STALL_TIMEOUT_SECS),
                Duration::from_secs(STALL_CHECK_SECS),
            ) => {
                cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
                return Err(InfrastructureError::RecordingError(format!(
                    "FFmpeg no escribio datos nuevos durante {} segundos",
                    STALL_TIMEOUT_SECS
                )));
            }
            available = wait_for_low_disk(output_path, min_free_space) => {
                cancel_ffmpeg(&mut child, stdin.take(), stderr_task.take()).await;
                return Err(low_disk_error(available?, min_free_space));
            }
        }
    }

    ensure_input_integrity(&input_damaged)?;
    Ok(())
}

fn ensure_input_integrity(input_damaged: &AtomicBool) -> Result<(), InfrastructureError> {
    if input_damaged.load(Ordering::Relaxed) {
        return Err(InfrastructureError::RecordingError("FFmpeg detectó paquetes corruptos o segmentos perdidos; revisa la integridad de la grabación".into()));
    }
    Ok(())
}

fn input_recovery_args(stream_url: &str, segment_retry: bool) -> &'static [&'static str] {
    if !url::Url::parse(stream_url)
        .ok()
        .is_some_and(|url| matches!(url.scheme(), "http" | "https"))
    {
        return &[];
    }
    // El cliente valida HLS; reintentar segmentos evita saltos y no debe reiniciar su EOF normal.
    let args: &[&str] = &[
        "-rw_timeout",
        "15000000",
        "-reconnect",
        "1",
        "-reconnect_streamed",
        "1",
        "-reconnect_on_network_error",
        "1",
        "-reconnect_on_http_error",
        "429,500,502,503,504",
        "-reconnect_delay_max",
        "5",
        "-seg_max_retry",
        "3",
    ];
    if segment_retry {
        args
    } else {
        &args[..args.len() - 2]
    }
}

fn recording_format_args(path: &Path) -> &'static [&'static str] {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "mp4" | "m4v" | "mov"
            )
        })
    {
        // Los fragmentos limitan la memoria y conservan contenido legible ante un corte.
        &[
            "-movflags",
            "+frag_keyframe+empty_moov+default_base_moof",
            "-frag_duration",
            "5000000",
            "-flush_packets",
            "1",
        ]
    } else {
        &[]
    }
}

fn ensure_disk_space(path: &Path, required: u64) -> Result<(), InfrastructureError> {
    if required == 0 {
        return Ok(());
    }
    let available = available_disk_space(path)?;
    if available < required {
        return Err(low_disk_error(available, required));
    }
    Ok(())
}

async fn wait_for_low_disk(path: &Path, required: u64) -> Result<u64, std::io::Error> {
    if required == 0 {
        return future::pending().await;
    }

    loop {
        tokio::time::sleep(Duration::from_secs(DISK_CHECK_SECS)).await;
        let available = available_disk_space(path)?;
        if available < required {
            return Ok(available);
        }
    }
}

fn available_disk_space(path: &Path) -> Result<u64, std::io::Error> {
    fs4::available_space(path.parent().unwrap_or_else(|| Path::new(".")))
}

fn low_disk_error(available: u64, required: u64) -> InfrastructureError {
    InfrastructureError::RecordingError(format!(
        "espacio insuficiente: {available} bytes disponibles; se requieren {required}"
    ))
}

async fn check_exit_status(
    status: std::io::Result<ExitStatus>,
    stderr_task: Option<tokio::task::JoinHandle<Vec<u8>>>,
) -> Result<(), InfrastructureError> {
    let stderr = read_stderr(stderr_task).await;
    let status = status.map_err(|e| {
        InfrastructureError::RecordingError(format!("Failed to wait for ffmpeg: {}", e))
    })?;
    if !status.success() {
        return Err(InfrastructureError::RecordingError(format_ffmpeg_error(
            status, &stderr,
        )));
    }
    Ok(())
}

#[cfg(unix)]
fn configure_process_isolation(command: &mut tokio::process::Command) {
    command.process_group(0);
}

#[cfg(not(unix))]
fn configure_process_isolation(_command: &mut tokio::process::Command) {}

fn duration_args(max_duration_secs: Option<u64>) -> Vec<String> {
    match max_duration_secs {
        Some(seconds) => vec!["-t".to_string(), seconds.to_string()],
        None => Vec::new(),
    }
}

async fn wait_for_duration_limit(max_duration_secs: Option<u64>) {
    match max_duration_secs {
        Some(seconds) => tokio::time::sleep(Duration::from_secs(seconds.saturating_add(10))).await,
        None => future::pending::<()>().await,
    }
}

async fn read_stderr(stderr_task: Option<tokio::task::JoinHandle<Vec<u8>>>) -> Vec<u8> {
    match stderr_task {
        Some(mut task) => {
            // Un descendiente puede conservar el pipe abierto aunque FFmpeg ya terminó.
            match tokio::time::timeout(Duration::from_secs(1), &mut task).await {
                Ok(result) => result.unwrap_or_default(),
                Err(_) => {
                    task.abort();
                    let _ = task.await;
                    Vec::new()
                }
            }
        }
        None => Vec::new(),
    }
}

async fn cancel_ffmpeg(
    child: &mut Child,
    stdin: Option<ChildStdin>,
    stderr_task: Option<tokio::task::JoinHandle<Vec<u8>>>,
) {
    if !request_stdin_shutdown(stdin).await {
        request_process_shutdown(child);
    }
    if tokio::time::timeout(Duration::from_secs(SHUTDOWN_GRACE_SECS), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    let _ = read_stderr(stderr_task).await;
}

async fn request_stdin_shutdown(stdin: Option<ChildStdin>) -> bool {
    let Some(mut stdin) = stdin else {
        return false;
    };

    stdin.write_all(b"q\n").await.is_ok()
}

async fn wait_for_stall(path: &Path, timeout: Duration, check_interval: Duration) {
    let mut last_size = file_size(path).await;
    let mut last_change = Instant::now();

    loop {
        tokio::time::sleep(check_interval).await;
        let size = file_size(path).await;
        if file_has_stalled(
            &mut last_size,
            &mut last_change,
            size,
            Instant::now(),
            timeout,
        ) {
            return;
        }
    }
}

fn file_has_stalled(
    last_size: &mut u64,
    last_change: &mut Instant,
    size: u64,
    now: Instant,
    timeout: Duration,
) -> bool {
    if size > *last_size {
        *last_size = size;
        *last_change = now;
        return false;
    }

    now.duration_since(*last_change) >= timeout
}

async fn file_size(path: &Path) -> u64 {
    tokio::fs::metadata(path)
        .await
        .map(|metadata| metadata.len())
        .unwrap_or(0)
}

#[cfg(unix)]
fn request_process_shutdown(child: &mut Child) {
    use rustix::process::{kill_process, Pid, Signal};
    let pid = child.id().and_then(|pid| Pid::from_raw(pid as i32));
    if let Some(pid) = pid {
        let _ = kill_process(pid, Signal::INT);
    } else {
        let _ = child.start_kill();
    }
}

#[cfg(not(unix))]
fn request_process_shutdown(child: &mut Child) {
    let _ = child.start_kill();
}

fn format_ffmpeg_error(status: ExitStatus, stderr: &[u8]) -> String {
    match summarize_stderr(stderr) {
        Some(stderr) => format!("FFmpeg exited with status: {}. stderr: {}", status, stderr),
        None => format!("FFmpeg exited with status: {}", status),
    }
}

fn summarize_stderr(stderr: &[u8]) -> Option<String> {
    const MAX_CHARS: usize = 1200;
    const MAX_LINES: usize = 8;

    let text = String::from_utf8_lossy(stderr);
    let mut summary = Vec::new();

    // El error final debe aparecer antes de los avisos repetidos de una emisión larga.
    for line in text.lines().rev() {
        let line = redact_sensitive_line(line.trim());
        if line.is_empty() {
            continue;
        }
        summary.push(line);
        if summary.len() >= MAX_LINES {
            break;
        }
    }

    let mut text = summary.join(" | ");
    if text.is_empty() {
        return None;
    }
    if text.chars().count() > MAX_CHARS {
        text = text.chars().take(MAX_CHARS).collect();
        text.push_str("...");
    }
    Some(text)
}

fn redact_sensitive_line(line: &str) -> String {
    if line.to_ascii_lowercase().contains("cookie:") {
        "Cookie: [redacted]".to_string()
    } else if line.to_ascii_lowercase().contains("http://")
        || line.to_ascii_lowercase().contains("https://")
    {
        "[URL multimedia omitida]".to_string()
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests;
