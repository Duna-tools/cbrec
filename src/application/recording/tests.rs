use super::*;
use crate::domain::value_objects::ModelName;
use async_trait::async_trait;
use std::time::{SystemTime, UNIX_EPOCH};

struct RepoCancelado;
struct RepoCanceladoConParcial;
struct RepoCanceladoConMp4Valido;
/// `true`: deja un MP4 finalizado; `false`: ffmpeg salió bien pero sin `moov`.
struct RepoOkConParcial(bool);
struct RepoErrorConParcial;

#[tokio::test]
async fn recording_reserves_mp4_without_creating_part_file() {
    let root = ruta_temporal("direct_mp4");
    let base = root.join("alice.mp4");
    let chosen = preparar_ruta_grabacion(base.clone()).await.unwrap();
    assert_eq!(chosen, base);
    assert!(chosen.exists());
    assert!(!ruta_parcial(&chosen).exists());
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[tokio::test]
async fn concurrent_recordings_reserve_distinct_mp4_files() {
    let root = ruta_temporal("concurrent_mp4");
    let base = root.join("alice.mp4");
    let (first, second) = tokio::join!(
        preparar_ruta_grabacion(base.clone()),
        preparar_ruta_grabacion(base)
    );
    let (first, second) = (first.unwrap(), second.unwrap());
    assert_ne!(first, second);
    assert!(first.exists());
    assert!(second.exists());
    assert!(std::fs::read_dir(&root).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .contains(".part")));
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[async_trait]
impl StreamRepository for RepoCancelado {
    type Error = InfrastructureError;

    async fn get_stream_url(
        &self,
        _model_name: &ModelName,
    ) -> Result<Option<StreamUrl>, Self::Error> {
        Ok(None)
    }

    async fn download_stream(
        &self,
        _model_name: &ModelName,
        _stream_url: &StreamUrl,
        _output_path: &Path,
        _quality: VideoQuality,
    ) -> Result<(), Self::Error> {
        Err(InfrastructureError::RecordingCancelled)
    }
}

#[async_trait]
impl StreamRepository for RepoCanceladoConParcial {
    type Error = InfrastructureError;

    async fn get_stream_url(
        &self,
        _model_name: &ModelName,
    ) -> Result<Option<StreamUrl>, Self::Error> {
        Ok(None)
    }

    async fn download_stream(
        &self,
        _model_name: &ModelName,
        _stream_url: &StreamUrl,
        output_path: &Path,
        _quality: VideoQuality,
    ) -> Result<(), Self::Error> {
        tokio::fs::write(output_path, b"parcial").await?;
        Err(InfrastructureError::RecordingCancelled)
    }
}

#[async_trait]
impl StreamRepository for RepoCanceladoConMp4Valido {
    type Error = InfrastructureError;

    async fn get_stream_url(
        &self,
        _model_name: &ModelName,
    ) -> Result<Option<StreamUrl>, Self::Error> {
        Ok(None)
    }

    async fn download_stream(
        &self,
        _model_name: &ModelName,
        _stream_url: &StreamUrl,
        output_path: &Path,
        _quality: VideoQuality,
    ) -> Result<(), Self::Error> {
        tokio::fs::write(output_path, mp4_minimo_valido()).await?;
        Err(InfrastructureError::RecordingCancelled)
    }
}

#[async_trait]
impl StreamRepository for RepoErrorConParcial {
    type Error = InfrastructureError;

    async fn get_stream_url(
        &self,
        _model_name: &ModelName,
    ) -> Result<Option<StreamUrl>, Self::Error> {
        Ok(None)
    }

    async fn download_stream(
        &self,
        _model_name: &ModelName,
        _stream_url: &StreamUrl,
        output_path: &Path,
        _quality: VideoQuality,
    ) -> Result<(), Self::Error> {
        tokio::fs::write(output_path, b"parcial").await?;
        Err(InfrastructureError::RecordingError("fallo".to_string()))
    }
}

#[async_trait]
impl StreamRepository for RepoOkConParcial {
    type Error = InfrastructureError;

    async fn get_stream_url(
        &self,
        _model_name: &ModelName,
    ) -> Result<Option<StreamUrl>, Self::Error> {
        Ok(None)
    }

    async fn download_stream(
        &self,
        _model_name: &ModelName,
        _stream_url: &StreamUrl,
        output_path: &Path,
        _quality: VideoQuality,
    ) -> Result<(), Self::Error> {
        let mut bytes = mp4_minimo_valido();
        if !self.0 {
            bytes.truncate(bytes.len() - 9);
        }
        tokio::fs::write(output_path, bytes).await?;
        Ok(())
    }
}

fn ruta_temporal(nombre: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!("cbrec_test_{}_{}.mp4", nombre, nanos))
}

fn mp4_minimo_valido() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&16_u32.to_be_bytes());
    bytes.extend_from_slice(b"ftyp");
    bytes.extend_from_slice(b"isom0000");
    bytes.extend_from_slice(&8_u32.to_be_bytes());
    bytes.extend_from_slice(b"moov");
    bytes.extend_from_slice(&9_u32.to_be_bytes());
    bytes.extend_from_slice(b"mdat");
    bytes.push(0);
    bytes
}

#[test]
fn ruta_parcial_conserva_extension_para_ffmpeg() {
    let ruta = PathBuf::from("/tmp/alice.mp4");

    assert_eq!(ruta_parcial(&ruta), PathBuf::from("/tmp/alice.part.mp4"));
}

#[tokio::test]
async fn preparar_ruta_grabacion_crea_dir_y_reserva_parcial() {
    let dir = ruta_temporal("preflight_dir");
    let ruta = dir.join("alice.mp4");

    let preparada = preparar_ruta_grabacion(ruta.clone())
        .await
        .expect("prepara ruta");

    assert_eq!(preparada, ruta);
    assert!(preparada.exists());
    let _ = tokio::fs::remove_dir_all(dir).await;
}

#[tokio::test]
async fn preparar_ruta_grabacion_no_pisa_archivo_existente() {
    let dir = ruta_temporal("preflight_final");
    tokio::fs::create_dir_all(&dir).await.expect("crea dir");
    let ruta = dir.join("alice.mp4");
    tokio::fs::write(&ruta, b"existente")
        .await
        .expect("crea archivo existente");

    let preparada = preparar_ruta_grabacion(ruta)
        .await
        .expect("prepara ruta alternativa");

    assert_eq!(preparada, dir.join("alice_001.mp4"));
    assert!(preparada.exists());
    let _ = tokio::fs::remove_dir_all(dir).await;
}

#[tokio::test]
async fn preparar_ruta_grabacion_no_pisa_parcial_existente() {
    let dir = ruta_temporal("preflight_partial");
    tokio::fs::create_dir_all(&dir).await.expect("crea dir");
    let ruta = dir.join("alice.mp4");
    tokio::fs::write(ruta_parcial(&ruta), b"parcial")
        .await
        .expect("crea parcial existente");

    let preparada = preparar_ruta_grabacion(ruta)
        .await
        .expect("prepara ruta alternativa");

    assert_eq!(preparada, dir.join("alice_001.mp4"));
    assert!(preparada.exists());
    let _ = tokio::fs::remove_dir_all(dir).await;
}

#[tokio::test]
async fn recording_path_does_not_overwrite_existing_metadata() {
    let dir = ruta_temporal("preflight_metadata");
    tokio::fs::create_dir_all(&dir).await.expect("crea dir");
    let ruta = dir.join("alice.mp4");
    tokio::fs::write(path_with_suffix(&ruta, ".json"), b"{}")
        .await
        .expect("crea metadata existente");

    let preparada = preparar_ruta_grabacion(ruta)
        .await
        .expect("prepara ruta alternativa");

    assert_eq!(preparada, dir.join("alice_001.mp4"));
    assert!(preparada.exists());
    let _ = tokio::fs::remove_dir_all(dir).await;
}

#[tokio::test]
async fn descargar_grabacion_devuelve_cancelado_si_repo_cancela() {
    let repo = RepoCancelado;
    let stream_url = StreamUrl::try_from("https://example.com/stream.m3u8").unwrap();
    let ruta = ruta_temporal("cancelado");

    let resultado = descargar_grabacion(
        &repo,
        &alice(),
        &stream_url,
        ruta,
        VideoQuality::Best,
        Some(1),
    )
    .await;

    assert!(matches!(resultado, Ok(ResultadoGrabacion::Cancelado)));
}

#[tokio::test]
async fn descargar_grabacion_conserva_parcial_sin_renombrar_si_se_cancela() {
    let repo = RepoCanceladoConParcial;
    let stream_url = StreamUrl::try_from("https://example.com/stream.m3u8").unwrap();
    let ruta = ruta_temporal("cancelado_con_parcial");
    let parcial = ruta.clone();

    let resultado = descargar_grabacion(
        &repo,
        &alice(),
        &stream_url,
        ruta.clone(),
        VideoQuality::Best,
        Some(1024),
    )
    .await;

    let Ok(ResultadoGrabacion::Interrupted(path, reason)) = resultado else {
        panic!("la interrupcion debe conservar su estado y su archivo");
    };
    assert_eq!(path, ruta);
    assert!(reason.contains(&parcial.display().to_string()));
    assert_eq!(tokio::fs::read(&parcial).await.unwrap(), b"parcial");
    assert!(ruta.exists());
    let _ = tokio::fs::remove_file(parcial).await;
}

#[tokio::test]
async fn descargar_grabacion_guarda_mp4_finalizado_si_se_cancela() {
    let repo = RepoCanceladoConMp4Valido;
    let stream_url = StreamUrl::try_from("https://example.com/stream.m3u8").unwrap();
    let ruta = ruta_temporal("cancelado_mp4_valido");

    let resultado = descargar_grabacion(
        &repo,
        &alice(),
        &stream_url,
        ruta.clone(),
        VideoQuality::Best,
        None,
    )
    .await;

    let Ok(ResultadoGrabacion::Guardado(destino)) = resultado else {
        panic!("se esperaba archivo guardado");
    };
    assert_eq!(destino, ruta);
    assert!(destino.exists());
    let _ = tokio::fs::remove_file(destino).await;
}

#[tokio::test]
async fn descargar_grabacion_conserva_parcial_si_falla_descarga() {
    let repo = RepoErrorConParcial;
    let stream_url = StreamUrl::try_from("https://example.com/stream.m3u8").unwrap();
    let ruta = ruta_temporal("error_con_parcial");
    let parcial = ruta.clone();

    let resultado = descargar_grabacion(
        &repo,
        &alice(),
        &stream_url,
        ruta,
        VideoQuality::Best,
        Some(1),
    )
    .await;

    assert!(matches!(
        resultado,
        Ok(ResultadoGrabacion::Interrupted(_, _))
    ));
    assert_eq!(tokio::fs::read(&parcial).await.unwrap(), b"parcial");
    let _ = tokio::fs::remove_file(parcial).await;
}

#[tokio::test]
async fn descargar_grabacion_sin_umbral_guarda_clip_corto() {
    let repo = RepoOkConParcial(true);
    let stream_url = StreamUrl::try_from("https://example.com/stream.m3u8").unwrap();
    let ruta = ruta_temporal("clip_corto");

    let resultado = descargar_grabacion(
        &repo,
        &alice(),
        &stream_url,
        ruta.clone(),
        VideoQuality::Best,
        None,
    )
    .await;

    let Ok(ResultadoGrabacion::Guardado(destino)) = resultado else {
        panic!("se esperaba archivo guardado");
    };
    assert_eq!(destino, ruta);
    assert!(destino.exists());
    let _ = tokio::fs::remove_file(destino).await;
}

#[tokio::test]
async fn recording_metadata_is_versioned_and_adjacent() {
    let path = ruta_temporal("metadata");
    tokio::fs::write(&path, b"video")
        .await
        .expect("crea grabacion");
    let result = ResultadoGrabacion::Guardado(path.clone());
    let started_at = "2026-08-02T12:00:00Z".parse().expect("fecha valida");

    write_recording_metadata(&result, "alice", VideoQuality::P720, started_at)
        .await
        .expect("escribe metadatos");

    let sidecar = path_with_suffix(&path, ".json");
    let content = tokio::fs::read_to_string(&sidecar)
        .await
        .expect("lee metadatos");
    let metadata: serde_json::Value = serde_json::from_str(&content).expect("metadatos validos");
    assert_eq!(metadata["schema_version"], 1);
    assert_eq!(metadata["model"], "alice");
    assert_eq!(metadata["requested_quality"], "720p");
    assert_eq!(metadata["started_at"], "2026-08-02T12:00:00Z");
    assert_eq!(metadata["file_size_bytes"], 5);
    assert_eq!(metadata["classification"], "saved");
    assert!(metadata["finished_at"].as_str().is_some());
    assert_eq!(
        sidecar.file_name().unwrap().to_string_lossy(),
        format!("{}.json", path.file_name().unwrap().to_string_lossy())
    );

    let _ = tokio::fs::remove_file(sidecar).await;
    let _ = tokio::fs::remove_file(path).await;
}

#[tokio::test]
async fn mp4_tiene_moov_detecta_mp4_finalizado() {
    let ruta = ruta_temporal("moov");
    tokio::fs::write(&ruta, mp4_minimo_valido())
        .await
        .expect("crea mp4 minimo");

    assert!(archivo_finalizable(&ruta).await);

    let _ = tokio::fs::remove_file(ruta).await;
}

#[tokio::test]
async fn mp4_tiene_moov_rechaza_parcial_sin_moov() {
    let ruta = ruta_temporal("sin_moov");
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&16_u32.to_be_bytes());
    bytes.extend_from_slice(b"ftyp");
    bytes.extend_from_slice(b"isom0000");
    bytes.extend_from_slice(&16_u32.to_be_bytes());
    bytes.extend_from_slice(b"mdat");
    bytes.extend_from_slice(b"datosxxx");
    tokio::fs::write(&ruta, bytes)
        .await
        .expect("crea mp4 parcial");

    assert!(!archivo_finalizable(&ruta).await);

    let _ = tokio::fs::remove_file(ruta).await;
}

#[tokio::test]
async fn mp4_rejects_truncated_moov() {
    let path = ruta_temporal("truncated_moov");
    let mut bytes = 100_u32.to_be_bytes().to_vec();
    bytes.extend_from_slice(b"moov");
    tokio::fs::write(&path, bytes).await.unwrap();
    assert!(!archivo_finalizable(&path).await);
    let _ = tokio::fs::remove_file(path).await;
}

#[tokio::test]
async fn mp4_header_without_media_is_not_finalized() {
    let path = ruta_temporal("empty_moov");
    let mut bytes = mp4_minimo_valido();
    bytes.truncate(bytes.len() - 9);
    tokio::fs::write(&path, bytes).await.unwrap();
    assert!(!archivo_finalizable(&path).await);
    tokio::fs::remove_file(path).await.unwrap();
}

#[tokio::test]
async fn metadata_failure_preserves_media_and_reports_its_path() {
    let root = ruta_temporal("metadata_failure");
    tokio::fs::create_dir_all(&root).await.unwrap();
    let path = root.join("alice.mp4");
    tokio::fs::write(&path, b"video").await.unwrap();
    tokio::fs::create_dir(path_with_suffix(&path, ".json.part"))
        .await
        .unwrap();
    let error = write_recording_metadata(
        &ResultadoGrabacion::Guardado(path.clone()),
        "alice",
        VideoQuality::Best,
        Utc::now(),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains(&path.display().to_string()));
    assert_eq!(tokio::fs::read(&path).await.unwrap(), b"video");

    // Si lo que falla es el paso final (el destino está ocupado por una carpeta con contenido),
    // el temporal ya escrito se borra: no quedan `.json.part` sueltos junto al vídeo.
    tokio::fs::remove_dir(path_with_suffix(&path, ".json.part"))
        .await
        .unwrap();
    let ocupado = path_with_suffix(&path, ".json");
    tokio::fs::create_dir(&ocupado).await.unwrap();
    tokio::fs::write(ocupado.join("contenido"), b"x")
        .await
        .unwrap();
    let error = write_recording_metadata(
        &ResultadoGrabacion::Guardado(path.clone()),
        "alice",
        VideoQuality::Best,
        Utc::now(),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains(&path.display().to_string()));
    assert!(!path_with_suffix(&path, ".json.part").exists());
    assert_eq!(tokio::fs::read(&path).await.unwrap(), b"video");
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[tokio::test]
async fn recording_preserves_orphan_small_metadata() {
    for suffix in [".json", ".json.part"] {
        let root = ruta_temporal("small_metadata");
        let base = root.join("alice.mp4");
        let small = root.join("small");
        tokio::fs::create_dir_all(&small).await.unwrap();
        let existing = path_with_suffix(&small.join("alice.mp4"), suffix);
        tokio::fs::write(&existing, b"previous metadata")
            .await
            .unwrap();

        let chosen = preparar_ruta_grabacion(base.clone()).await.unwrap();

        assert_ne!(chosen, base);
        assert_eq!(
            tokio::fs::read(existing).await.unwrap(),
            b"previous metadata"
        );
        tokio::fs::remove_dir_all(root).await.unwrap();
    }
}

#[tokio::test]
async fn recording_probe_preserves_colliding_file() {
    let root = ruta_temporal("probe_collision");
    tokio::fs::create_dir_all(&root).await.unwrap();
    let existing = root.join(format!(".cbrec_write_test_{}_0", std::process::id()));
    tokio::fs::write(&existing, b"previous data").await.unwrap();

    probar_directorio_escribible(&root).await.unwrap();

    assert_eq!(tokio::fs::read(existing).await.unwrap(), b"previous data");
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[tokio::test]
async fn failed_recording_preserves_bytes_and_next_recording_uses_another_path() {
    let root = ruta_temporal("failure_retry");
    let base = root.join("alice.mp4");
    let chosen = preparar_ruta_grabacion(base.clone()).await.unwrap();
    let partial = chosen.clone();
    let url = StreamUrl::new("https://example.com/stream.m3u8").unwrap();

    let result = descargar_grabacion(
        &RepoErrorConParcial,
        &alice(),
        &url,
        chosen,
        VideoQuality::Best,
        Some(1),
    )
    .await;

    let Ok(ResultadoGrabacion::Interrupted(path, reason)) = result else {
        panic!("se esperaba grabacion interrumpida");
    };
    assert_eq!(path, base);
    assert!(reason.contains(&partial.display().to_string()));
    write_recording_metadata(
        &ResultadoGrabacion::Interrupted(path, reason),
        "alice",
        VideoQuality::Best,
        Utc::now(),
    )
    .await
    .unwrap();
    let metadata: serde_json::Value = serde_json::from_slice(
        &tokio::fs::read(path_with_suffix(&base, ".json"))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(metadata["classification"], "interrupted");
    let retry = preparar_ruta_grabacion(base.clone()).await.unwrap();
    assert_ne!(retry, base);
    assert_eq!(tokio::fs::read(partial).await.unwrap(), b"parcial");
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[tokio::test]
async fn mp4_acepta_cajas_de_64_bits_y_hasta_el_final() {
    // Tras reescribir a MP4 normal, un mdat de más de 4 GB usa tamaño extendido (size32 == 1).
    let ruta = ruta_temporal("mdat_64");
    let mut bytes = mp4_minimo_valido();
    bytes.truncate(bytes.len() - 9);
    bytes.extend_from_slice(&1_u32.to_be_bytes());
    bytes.extend_from_slice(b"mdat");
    bytes.extend_from_slice(&17_u64.to_be_bytes());
    bytes.push(0);
    tokio::fs::write(&ruta, &bytes).await.unwrap();
    assert!(archivo_finalizable(&ruta).await);

    // Tamaño 0: la caja llega hasta el final del archivo.
    bytes.truncate(bytes.len() - 17);
    bytes.extend_from_slice(&0_u32.to_be_bytes());
    bytes.extend_from_slice(b"mdat");
    bytes.extend_from_slice(b"datos");
    tokio::fs::write(&ruta, &bytes).await.unwrap();
    assert!(archivo_finalizable(&ruta).await);

    // Cabecera extendida cortada: no se da por finalizado.
    bytes.truncate(bytes.len() - 13);
    bytes.extend_from_slice(&1_u32.to_be_bytes());
    bytes.extend_from_slice(b"mdat");
    bytes.extend_from_slice(&[0, 0]);
    tokio::fs::write(&ruta, &bytes).await.unwrap();
    assert!(!archivo_finalizable(&ruta).await);

    let _ = tokio::fs::remove_file(ruta).await;
}

#[test]
fn ruta_parcial_sin_extension_ni_nombre() {
    assert_eq!(
        ruta_parcial(Path::new("/tmp/alice")),
        PathBuf::from("/tmp/alice.part")
    );
    assert_eq!(ruta_parcial(Path::new("/")), PathBuf::from("/output.part"));
}

#[tokio::test]
async fn descargar_grabacion_sin_moov_se_conserva_como_interrumpida() {
    let stream_url = StreamUrl::try_from("https://example.com/stream.m3u8").unwrap();
    let ruta = ruta_temporal("sin_finalizar");

    let resultado = descargar_grabacion(
        &RepoOkConParcial(false),
        &alice(),
        &stream_url,
        ruta.clone(),
        VideoQuality::Best,
        Some(1),
    )
    .await;

    let Ok(ResultadoGrabacion::Interrupted(destino, motivo)) = resultado else {
        panic!("un MP4 sin finalizar no es una grabación guardada");
    };
    assert_eq!(destino, ruta);
    assert!(destino.exists(), "los bytes se conservan");
    assert!(motivo.contains("MP4 sin finalizar"), "{motivo}");
    let _ = tokio::fs::remove_file(destino).await;
}

fn alice() -> ModelName {
    ModelName::new("alice").unwrap()
}
