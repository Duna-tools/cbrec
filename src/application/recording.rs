//! Coordinates recording file finalization and its local metadata sidecar.
//!
//! This module owns output reservation, partial-file recovery, MP4 validation,
//! and metadata persistence. It does not resolve streams or start FFmpeg.

use crate::domain::repositories::StreamRepository;
use crate::domain::value_objects::{ModelName, StreamUrl, VideoQuality};
use crate::infrastructure::InfrastructureError;
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::ffi::OsStr;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tokio::fs::OpenOptions;
use tokio::task::JoinHandle;

pub(crate) enum ResultadoGrabacion {
    Guardado(PathBuf),
    Pequeno(PathBuf, u64),
    Cancelado,
    Interrupted(PathBuf, String),
}

#[derive(Serialize)]
struct RecordingMetadata<'a> {
    schema_version: u8,
    model: &'a str,
    requested_quality: String,
    started_at: DateTime<Utc>,
    finished_at: DateTime<Utc>,
    file_size_bytes: u64,
    classification: &'static str,
}

// Solo reconoce nombres anteriores para evitar colisiones con grabaciones existentes.
pub(crate) fn ruta_parcial(ruta: &Path) -> PathBuf {
    let nombre = match (
        ruta.file_stem().and_then(|n| n.to_str()),
        ruta.extension().and_then(|n| n.to_str()),
    ) {
        (Some(stem), Some(extension)) => format!("{stem}.part.{extension}"),
        (Some(stem), None) => format!("{stem}.part"),
        _ => "output.part".to_string(),
    };
    ruta.with_file_name(nombre)
}

pub(crate) async fn preparar_ruta_grabacion(
    ruta_base: PathBuf,
) -> Result<PathBuf, InfrastructureError> {
    let parent = ruta_base.parent().ok_or_else(|| {
        InfrastructureError::RecordingError("ruta de salida sin directorio padre".to_string())
    })?;
    tokio::fs::create_dir_all(parent).await?;
    probar_directorio_escribible(parent).await?;

    for intento in 0..1000 {
        let ruta = ruta_con_sufijo(&ruta_base, intento);
        if ruta_disponible(&ruta).await? && reserve_recording_file(&ruta).await? {
            return Ok(ruta);
        }
    }

    Err(InfrastructureError::RecordingError(
        "no se pudo encontrar un nombre de archivo disponible".to_string(),
    ))
}

pub(crate) async fn descargar_grabacion<R>(
    client: &R,
    model: &ModelName,
    stream_url: &StreamUrl,
    ruta: PathBuf,
    quality: VideoQuality,
    min_file_size: Option<u64>,
) -> Result<ResultadoGrabacion, InfrastructureError>
where
    R: StreamRepository<Error = InfrastructureError>,
{
    let download_error = client
        .download_stream(model, stream_url, &ruta, quality)
        .await
        .err();
    let size = match tokio::fs::metadata(&ruta).await {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    if size == 0 {
        remove_empty_file(&ruta).await;
        return match download_error {
            Some(InfrastructureError::RecordingCancelled) => Ok(ResultadoGrabacion::Cancelado),
            Some(error) => Err(error),
            None => Err(InfrastructureError::RecordingError(
                "la grabacion no contiene datos".to_string(),
            )),
        };
    }

    let finalized = archivo_finalizable(&ruta).await;
    if let Some(error) = download_error {
        if !matches!(error, InfrastructureError::RecordingCancelled) || !finalized {
            return Ok(ResultadoGrabacion::Interrupted(
                ruta.clone(),
                format!(
                    "{error}; grabacion interrumpida conservada en {}",
                    ruta.display()
                ),
            ));
        }
    }
    if !finalized {
        return Ok(ResultadoGrabacion::Interrupted(
            ruta.clone(),
            format!(
                "MP4 sin finalizar; grabacion conservada en {}",
                ruta.display()
            ),
        ));
    }

    if min_file_size.is_some_and(|minimum| size < minimum) {
        let small_dir = ruta
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("small");
        tokio::fs::create_dir_all(&small_dir).await?;
        let destination =
            small_dir.join(ruta.file_name().unwrap_or_else(|| OsStr::new("cbrec.mp4")));
        tokio::fs::rename(&ruta, &destination).await?;
        Ok(ResultadoGrabacion::Pequeno(destination, size))
    } else {
        Ok(ResultadoGrabacion::Guardado(ruta))
    }
}

/// Registra el resultado sin incluir URLs, cookies ni el detalle del error.
pub(crate) async fn write_recording_metadata(
    result: &ResultadoGrabacion,
    model: &str,
    quality: VideoQuality,
    started_at: DateTime<Utc>,
) -> Result<(), InfrastructureError> {
    let (path, classification) = match result {
        ResultadoGrabacion::Guardado(path) => (path, "saved"),
        ResultadoGrabacion::Pequeno(path, _) => (path, "small"),
        ResultadoGrabacion::Cancelado => return Ok(()),
        ResultadoGrabacion::Interrupted(path, _) => (path, "interrupted"),
    };
    let metadata = RecordingMetadata {
        schema_version: 1,
        model,
        requested_quality: quality.to_string(),
        started_at,
        finished_at: Utc::now(),
        file_size_bytes: tokio::fs::metadata(path).await?.len(),
        classification,
    };
    let mut content = serde_json::to_vec_pretty(&metadata).map_err(|error| {
        InfrastructureError::RecordingError(format!(
            "no se pudieron serializar los metadatos: {error}"
        ))
    })?;
    content.push(b'\n');

    let destination = path_with_suffix(path, ".json");
    let temporary = path_with_suffix(&destination, ".part");
    if let Err(error) = tokio::fs::write(&temporary, content).await {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(InfrastructureError::RecordingError(format!(
            "no se pudieron guardar los metadatos; video conservado en {}: {error}",
            path.display()
        )));
    }
    if let Err(error) = tokio::fs::rename(&temporary, &destination).await {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(InfrastructureError::RecordingError(format!(
            "no se pudieron guardar los metadatos; video conservado en {}: {error}",
            path.display()
        )));
    }

    Ok(())
}

fn path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) async fn probar_directorio_escribible(dir: &Path) -> Result<(), InfrastructureError> {
    for attempt in 0..1000 {
        let probe = dir.join(format!(
            ".cbrec_write_test_{}_{attempt}",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .await
        {
            Ok(file) => {
                drop(file);
                tokio::fs::remove_file(&probe).await?;
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(InfrastructureError::RecordingError(
        "no se pudo reservar un archivo de prueba".to_string(),
    ))
}

async fn ruta_disponible(ruta: &Path) -> Result<bool, InfrastructureError> {
    let metadata = path_with_suffix(ruta, ".json");
    if existe(ruta).await?
        || existe(&ruta_parcial(ruta)).await?
        || existe(&metadata).await?
        || existe(&path_with_suffix(&metadata, ".part")).await?
    {
        return Ok(false);
    }

    let small = ruta
        .parent()
        .map(|p| p.join("small"))
        .unwrap_or_else(|| PathBuf::from("small"));
    let destino_small = small.join(ruta.file_name().unwrap_or_else(|| OsStr::new("cbrec.mp4")));

    let metadata_small = path_with_suffix(&destino_small, ".json");
    Ok(!existe(&destino_small).await?
        && !existe(&metadata_small).await?
        && !existe(&path_with_suffix(&metadata_small, ".part")).await?)
}

async fn reserve_recording_file(ruta: &Path) -> Result<bool, InfrastructureError> {
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(ruta)
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e.into()),
    }
}

async fn existe(path: &Path) -> Result<bool, InfrastructureError> {
    match tokio::fs::metadata(path).await {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn ruta_con_sufijo(ruta: &Path, intento: usize) -> PathBuf {
    if intento == 0 {
        return ruta.to_path_buf();
    }

    let stem = ruta
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("output");
    let nombre = match ruta.extension().and_then(|n| n.to_str()) {
        Some(extension) => format!("{stem}_{intento:03}.{extension}"),
        None => format!("{stem}_{intento:03}"),
    };
    ruta.with_file_name(nombre)
}

async fn remove_empty_file(path: &Path) {
    if tokio::fs::metadata(path)
        .await
        .is_ok_and(|metadata| metadata.len() == 0)
    {
        let _ = tokio::fs::remove_file(path).await;
    }
}

async fn archivo_finalizable(path: &Path) -> bool {
    if !requiere_validacion_mp4(path) {
        return true;
    }

    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || mp4_tiene_moov(&path))
        .await
        .unwrap_or(false)
}

fn requiere_validacion_mp4(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "mp4" | "m4v" | "mov"))
        .unwrap_or(false)
}

fn mp4_tiene_moov(path: &Path) -> bool {
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(_) => return false,
    };
    let total = match file.metadata() {
        Ok(meta) => meta.len(),
        Err(_) => return false,
    };
    let mut offset = 0_u64;
    let mut has_moov = false;
    let mut has_media = false;

    while offset.saturating_add(8) <= total {
        if file.seek(SeekFrom::Start(offset)).is_err() {
            return false;
        }

        let mut header = [0_u8; 8];
        if file.read_exact(&mut header).is_err() {
            return false;
        }

        let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as u64;
        let atom = &header[4..8];
        let mut header_size = 8_u64;
        let size = if size32 == 1 {
            let mut extended = [0_u8; 8];
            if file.read_exact(&mut extended).is_err() {
                return false;
            }
            header_size = 16;
            u64::from_be_bytes(extended)
        } else if size32 == 0 {
            total.saturating_sub(offset)
        } else {
            size32
        };

        if size < header_size || size > total - offset {
            return false;
        }
        if atom == b"moov" {
            has_moov = true;
        }
        if atom == b"mdat" && size > header_size {
            has_media = true;
        }

        offset = match offset.checked_add(size) {
            Some(next) if next > offset => next,
            _ => return false,
        };
    }

    offset == total && has_moov && has_media
}

pub(crate) struct RecordingProgress(pub(crate) JoinHandle<()>);

impl Drop for RecordingProgress {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) async fn detener_tarea_progreso(mut task: RecordingProgress) {
    task.0.abort();
    let _ = (&mut task.0).await;
}

#[cfg(test)]
mod tests;
