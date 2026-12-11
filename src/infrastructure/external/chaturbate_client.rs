use crate::domain::repositories::StreamRepository;
use crate::domain::value_objects::VideoQuality;
use crate::domain::value_objects::{ModelName, StreamUrl};
use crate::infrastructure::external::ffmpeg_process::run_ffmpeg;
use crate::infrastructure::external::hls_relay::{HlsRelay, Renovador};
use crate::infrastructure::InfrastructureError;
use async_trait::async_trait;
use quick_m3u8::config::ParsingOptionsBuilder;
use quick_m3u8::tag::{hls, KnownTag};
use quick_m3u8::{HlsLine, Reader};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::watch;
use tokio::time::{Duration, Instant};

const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36";
const HTTP_TIMEOUT_SECS: u64 = 10;
const HTTP_RETRY_BASE_MS: u64 = 200;
const HTTP_RETRY_MAX_INTERVAL_SECS: u64 = 2;
const HTTP_RETRY_MAX_ELAPSED_SECS: u64 = 10;
const MAX_RESPONSE_BODY_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub(super) enum RetryFailure<E> {
    Transient(E),
    Permanent(E),
}

fn retry_budget_exceeded(elapsed: Duration, delay: Duration, max_elapsed: Duration) -> bool {
    elapsed.saturating_add(delay) > max_elapsed
}

fn response_body_too_large() -> InfrastructureError {
    InfrastructureError::ExternalService(format!(
        "La respuesta HTTP excede el limite de {} bytes",
        MAX_RESPONSE_BODY_BYTES
    ))
}

fn append_body_chunk(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), InfrastructureError> {
    if chunk.len() > MAX_RESPONSE_BODY_BYTES.saturating_sub(body.len()) {
        return Err(response_body_too_large());
    }
    body.extend_from_slice(chunk);
    Ok(())
}

async fn read_limited_text(
    mut response: reqwest::Response,
) -> Result<String, RetryFailure<InfrastructureError>> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BODY_BYTES as u64)
    {
        return Err(RetryFailure::Permanent(response_body_too_large()));
    }

    let capacity = response
        .content_length()
        .unwrap_or_default()
        .min(MAX_RESPONSE_BODY_BYTES as u64) as usize;
    let mut body = Vec::with_capacity(capacity);
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        RetryFailure::Transient(InfrastructureError::ExternalService(format!(
            "No se pudo leer la respuesta HTTP: {}",
            error.without_url()
        )))
    })? {
        append_body_chunk(&mut body, &chunk).map_err(RetryFailure::Permanent)?;
    }

    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Retries transient HTTP failures with bounded deterministic exponential delays.
///
/// ponytail: add jitter only if synchronized clients create measurable upstream load spikes.
pub(super) async fn retry_with_backoff<T, F, Fut>(
    mut operation: F,
) -> Result<T, InfrastructureError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, RetryFailure<InfrastructureError>>>,
{
    let started = Instant::now();
    let max_elapsed = Duration::from_secs(HTTP_RETRY_MAX_ELAPSED_SECS);
    let max_interval = Duration::from_secs(HTTP_RETRY_MAX_INTERVAL_SECS);
    let mut delay = Duration::from_millis(HTTP_RETRY_BASE_MS);

    loop {
        let result = tokio::time::timeout_at(started + max_elapsed, operation())
            .await
            .map_err(|_| {
                InfrastructureError::ExternalService(
                    "Se agotó el plazo total de la consulta HTTP".to_string(),
                )
            })?;
        match result {
            Ok(value) => return Ok(value),
            Err(RetryFailure::Permanent(error)) => return Err(error),
            Err(RetryFailure::Transient(error)) => {
                if retry_budget_exceeded(started.elapsed(), delay, max_elapsed) {
                    return Err(error);
                }
                tokio::time::sleep(delay).await;
                delay = delay.saturating_mul(2).min(max_interval);
            }
        }
    }
}

#[derive(Debug, Deserialize)]
struct ChatVideoContext {
    hls_source: Option<String>,
    room_status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RoomListResponse {
    #[serde(default)]
    rooms: Vec<RoomListEntry>,
    total_count: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct RoomListEntry {
    username: Option<String>,
    room_subject: Option<String>,
    tags: Option<Vec<String>>,
    num_users: Option<u64>,
    current_show: Option<String>,
    img: Option<String>,
    start_timestamp: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct DiscoveredRoom {
    #[serde(skip)]
    pub(crate) thumbnail_url: Option<String>,
    pub(crate) username: String,
    pub(crate) subject: String,
    pub(crate) viewers: u64,
    pub(crate) show: String,
    #[serde(skip)]
    pub(crate) etiquetas: Vec<String>,
    /// Inicio de la emisión (segundos Unix) según el catálogo.
    #[serde(skip)]
    pub(crate) inicio: Option<i64>,
}

pub(crate) struct RoomPage {
    pub rooms: Vec<DiscoveredRoom>,
    pub total: Option<usize>,
    pub has_more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EstadoStream {
    Online { stream_url: StreamUrl },
    Offline,
    RequiereSesion { detalle: String },
    RateLimited,
    Bloqueado { detalle: String },
    RespuestaInesperada { detalle: String },
}

#[derive(Clone)]
pub struct ChaturbateClient {
    client: Client,
    base_url: String,
    ffmpeg_path: Option<PathBuf>,
    cancel_rx: Option<watch::Receiver<bool>>,
    session_cookie: Option<String>,
    max_duration_secs: Option<u64>,
    min_free_space: u64,
}

impl ChaturbateClient {
    pub fn new() -> Result<Self, InfrastructureError> {
        let client = Client::builder()
            .user_agent(DEFAULT_USER_AGENT)
            .timeout(std::time::Duration::from_secs(HTTP_TIMEOUT_SECS))
            .build()
            .map_err(|e| {
                InfrastructureError::ExternalService(format!("Failed to create HTTP client: {}", e))
            })?;

        Ok(Self {
            client,
            base_url: "https://chaturbate.com".to_string(),
            ffmpeg_path: None,
            cancel_rx: None,
            session_cookie: None,
            max_duration_secs: None,
            min_free_space: 0,
        })
    }

    async fn cancel_http<T>(
        &self,
        operation: impl Future<Output = Result<T, InfrastructureError>>,
    ) -> Result<T, InfrastructureError> {
        let Some(mut receiver) = self.cancel_rx.clone() else {
            return operation.await;
        };
        if *receiver.borrow() {
            return Err(InfrastructureError::RecordingCancelled);
        }
        tokio::select! {
            result = operation => result,
            _ = receiver.wait_for(|cancelled| *cancelled) => Err(InfrastructureError::RecordingCancelled),
        }
    }

    pub(crate) async fn thumbnail(
        &self,
        model: &ModelName,
        source: Option<&str>,
    ) -> Result<super::thumbnail::ThumbnailResponse, InfrastructureError> {
        let url = super::thumbnail::thumbnail_url(model, source)?;
        let fotograma = super::thumbnail::frame_url(model, chrono::Utc::now().timestamp_millis())?;
        // Sin emisión pública el fotograma responde 204: se usa la miniatura del catálogo.
        match self
            .cancel_http(super::thumbnail::download(&self.client, fotograma))
            .await
        {
            Err(InfrastructureError::RecordingCancelled) => {
                Err(InfrastructureError::RecordingCancelled)
            }
            Ok(respuesta) => Ok(respuesta),
            Err(_) => {
                self.cancel_http(super::thumbnail::download(&self.client, url))
                    .await
            }
        }
    }

    pub fn with_ffmpeg_path(mut self, path: PathBuf) -> Self {
        self.ffmpeg_path = Some(path);
        self
    }

    pub fn with_cancel_receiver(mut self, cancel_rx: watch::Receiver<bool>) -> Self {
        self.cancel_rx = Some(cancel_rx);
        self
    }

    pub fn with_session_cookie(mut self, cookie: String) -> Self {
        self.session_cookie = Some(cookie);
        self
    }

    pub fn with_max_duration_secs(mut self, seconds: u64) -> Self {
        self.max_duration_secs = Some(seconds);
        self
    }

    pub fn with_min_free_space(mut self, bytes: u64) -> Self {
        self.min_free_space = bytes;
        self
    }

    fn get_request(&self, url: &str) -> reqwest::RequestBuilder {
        let mut req = self.client.get(url);
        if let Some(cookie) = &self.session_cookie {
            req = req.header(reqwest::header::COOKIE, cookie.as_str());
        }
        req
    }

    pub async fn consultar_estado(
        &self,
        model_name: &ModelName,
    ) -> Result<EstadoStream, InfrastructureError> {
        let url = format!(
            "{}/api/chatvideocontext/{}/",
            self.base_url,
            model_name.as_str()
        );

        self.cancel_http(retry_with_backoff(|| async {
            let response = self.get_request(&url).send().await.map_err(|e| {
                RetryFailure::Transient(InfrastructureError::ExternalService(format!(
                    "HTTP request failed: {}",
                    e.without_url()
                )))
            })?;

            match clasificar_status_http(response.status()) {
                EstadoHttp::Ok => {}
                EstadoHttp::NoEncontrado => {
                    return Err(RetryFailure::Permanent(InfrastructureError::Domain(
                        crate::domain::errors::DomainError::ModelNotFound(
                            model_name.as_str().to_string(),
                        ),
                    )));
                }
                EstadoHttp::RateLimited => return Ok(EstadoStream::RateLimited),
                EstadoHttp::RequiereSesion => {
                    return Ok(EstadoStream::RequiereSesion {
                        detalle: format!("HTTP {}", response.status()),
                    });
                }
                EstadoHttp::Reintentable => {
                    return Err(RetryFailure::Transient(error_status_http(
                        response.status(),
                    )));
                }
                EstadoHttp::Permanente => {
                    return Ok(EstadoStream::Bloqueado {
                        detalle: format!("HTTP {}", response.status()),
                    });
                }
            }

            let contenido = read_limited_text(response).await?;

            Ok(clasificar_chat_video_context(&contenido))
        }))
        .await
    }

    pub(crate) async fn discover_rooms_by_tag(
        &self,
        tag: &str,
        limit: usize,
    ) -> Result<Vec<DiscoveredRoom>, InfrastructureError> {
        Ok(self
            .discover_room_page(Some(tag), limit, 0)
            .await?
            .rooms
            .into_iter()
            .take(limit)
            .collect())
    }

    pub(crate) async fn discover_room_page(
        &self,
        tag: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<RoomPage, InfrastructureError> {
        let url = format!("{}/api/ts/roomlist/room-list/", self.base_url);

        self.cancel_http(retry_with_backoff(|| async {
            let mut request = self.client.get(&url);
            if let Some(tag) = tag {
                request = request.query(&[("hashtags", tag)]);
            }
            let response = request
                .query(&[("limit", limit), ("offset", offset)])
                .send()
                .await
                .map_err(|error| {
                    RetryFailure::Transient(InfrastructureError::ExternalService(format!(
                        "HTTP request failed: {}",
                        error.without_url()
                    )))
                })?;

            match clasificar_status_http(response.status()) {
                EstadoHttp::Ok => {}
                EstadoHttp::RateLimited | EstadoHttp::Reintentable => {
                    return Err(RetryFailure::Transient(error_status_http(
                        response.status(),
                    )));
                }
                EstadoHttp::NoEncontrado | EstadoHttp::RequiereSesion | EstadoHttp::Permanente => {
                    return Err(RetryFailure::Permanent(error_status_http(
                        response.status(),
                    )));
                }
            }

            let content = read_limited_text(response).await?;
            let response: RoomListResponse = serde_json::from_str(&content).map_err(|error| {
                RetryFailure::Permanent(InfrastructureError::ExternalService(format!(
                    "Invalid room list response: {error}"
                )))
            })?;

            let has_more = response
                .total_count
                .map_or(response.rooms.len() >= limit, |total| {
                    offset.saturating_add(limit) < total
                });
            let total = response.total_count;
            let rooms = response
                .rooms
                .into_iter()
                .filter_map(|room| {
                    let tags = room.tags.unwrap_or_default();
                    if tag.is_some_and(|tag| {
                        !tags.iter().any(|value| value.eq_ignore_ascii_case(tag))
                    }) {
                        return None;
                    }
                    let username = ModelName::try_from(room.username?).ok()?;
                    let thumbnail_url = room.img.filter(|source| {
                        super::thumbnail::thumbnail_url(&username, Some(source)).is_ok()
                    });
                    Some(DiscoveredRoom {
                        thumbnail_url,
                        username: username.as_str().to_string(),
                        subject: room.room_subject.unwrap_or_default(),
                        viewers: room.num_users.unwrap_or_default(),
                        show: room.current_show.unwrap_or_else(|| "unknown".to_string()),
                        etiquetas: tags,
                        inicio: room.start_timestamp,
                    })
                })
                .collect();
            Ok(RoomPage {
                rooms,
                total,
                has_more,
            })
        }))
        .await
    }
}

#[async_trait]
impl StreamRepository for ChaturbateClient {
    type Error = InfrastructureError;

    async fn get_stream_url(
        &self,
        model_name: &ModelName,
    ) -> Result<Option<StreamUrl>, InfrastructureError> {
        match self.consultar_estado(model_name).await? {
            EstadoStream::Online { stream_url } => Ok(Some(stream_url)),
            EstadoStream::Offline => Ok(None),
            EstadoStream::RateLimited => Err(InfrastructureError::HttpStatus(429)),
            EstadoStream::RequiereSesion { detalle } => Err(InfrastructureError::ExternalService(
                format!("stream requiere sesion o acceso privado: {detalle}"),
            )),
            EstadoStream::Bloqueado { detalle } => Err(InfrastructureError::ExternalService(
                format!("respuesta bloqueada por Chaturbate: {detalle}"),
            )),
            EstadoStream::RespuestaInesperada { detalle } => {
                Err(InfrastructureError::ExternalService(format!(
                    "respuesta inesperada de Chaturbate: {detalle}"
                )))
            }
        }
    }

    async fn download_stream(
        &self,
        model_name: &ModelName,
        stream_url: &StreamUrl,
        output_path: &Path,
        quality: VideoQuality,
    ) -> Result<(), InfrastructureError> {
        let master = self.master_elegido(stream_url, quality).await?;
        // Si la dirección caduca a mitad (equipo suspendido, red caída), el relevo pide otra para
        // la misma sala y calidad, y FFmpeg sigue escribiendo el mismo archivo.
        let renovador = master
            .is_some()
            .then(|| self.renovador_para(model_name, quality));

        let ffmpeg_path = self
            .ffmpeg_path
            .as_deref()
            .unwrap_or_else(|| Path::new("ffmpeg"));
        let relay =
            HlsRelay::start(self.client.clone(), stream_url.as_str(), master, renovador).await?;
        let result = run_ffmpeg(
            ffmpeg_path,
            &relay.url,
            output_path,
            self.max_duration_secs,
            self.min_free_space,
            self.cancel_rx.clone(),
        )
        .await;
        match result {
            Err(InfrastructureError::RecordingCancelled) => {
                Err(InfrastructureError::RecordingCancelled)
            }
            Err(error) => match relay.last_error().await {
                Some(detail) => Err(InfrastructureError::RecordingError(format!(
                    "{error}; último error HLS: {detail}"
                ))),
                None => Err(error),
            },
            Ok(()) => Ok(()),
        }
    }
}

impl ChaturbateClient {
    /// El audio llega como pista aparte (EXT-X-MEDIA): FFmpeg recibe el master con solo la
    /// variante elegida. Una playlist de medios (sin variantes) se refresca en vivo: no se cachea.
    async fn master_elegido(
        &self,
        stream_url: &StreamUrl,
        quality: VideoQuality,
    ) -> Result<Option<String>, InfrastructureError> {
        let master = self.obtener_playlist(stream_url.as_str()).await?;
        let variantes = parsear_variantes(&master)?;
        Ok(seleccionar_variante(&variantes, quality)
            .or_else(|| seleccionar_variante(&variantes, VideoQuality::Best))
            .map(|elegida| master_con_variante(&master, &elegida.url)))
    }

    fn renovador_para(&self, model: &ModelName, quality: VideoQuality) -> Renovador {
        let cliente = self.clone();
        let modelo = model.clone();
        Arc::new(move || {
            let cliente = cliente.clone();
            let modelo = modelo.clone();
            Box::pin(async move { cliente.renovar_master(&modelo, quality).await })
                as Pin<Box<dyn Future<Output = _> + Send>>
        })
    }

    /// Dirección nueva para seguir grabando: `None` si la sala ya no emite en público.
    async fn renovar_master(
        &self,
        model: &ModelName,
        quality: VideoQuality,
    ) -> Result<Option<(String, String)>, InfrastructureError> {
        let stream_url = match self.consultar_estado(model).await? {
            EstadoStream::Online { stream_url } => stream_url,
            EstadoStream::Offline
            | EstadoStream::RequiereSesion { .. }
            | EstadoStream::Bloqueado { .. } => return Ok(None),
            EstadoStream::RateLimited => return Err(InfrastructureError::HttpStatus(429)),
            EstadoStream::RespuestaInesperada { detalle } => {
                return Err(InfrastructureError::ExternalService(detalle))
            }
        };
        Ok(self
            .master_elegido(&stream_url, quality)
            .await?
            .map(|master| (stream_url.as_str().to_string(), master)))
    }

    pub async fn listar_calidades(
        &self,
        master_url: &StreamUrl,
    ) -> Result<Vec<CalidadDisponible>, InfrastructureError> {
        let variantes = self.obtener_variantes(master_url).await?;
        let mut calidades: Vec<CalidadDisponible> = variantes
            .into_iter()
            .map(|v| CalidadDisponible {
                height: v.height,
                bandwidth: v.bandwidth,
            })
            .collect();
        calidades.sort_by_key(|c| (c.height.unwrap_or(0), c.bandwidth.unwrap_or(0)));
        Ok(calidades)
    }

    async fn obtener_variantes(
        &self,
        master_url: &StreamUrl,
    ) -> Result<Vec<VarianteStream>, InfrastructureError> {
        let contenido = self.obtener_playlist(master_url.as_str()).await?;
        parsear_variantes(&contenido)
    }

    async fn obtener_playlist(&self, url: &str) -> Result<String, InfrastructureError> {
        self.cancel_http(retry_with_backoff(|| async {
            // Media URLs carry their own authorization; never forward website cookies.
            let response = self.client.get(url).send().await.map_err(|e| {
                RetryFailure::Transient(InfrastructureError::ExternalService(format!(
                    "HTTP request failed: {}",
                    e.without_url()
                )))
            })?;

            match clasificar_status_http(response.status()) {
                EstadoHttp::Ok => {}
                EstadoHttp::RateLimited => {
                    return Err(RetryFailure::Transient(InfrastructureError::HttpStatus(
                        429,
                    )));
                }
                EstadoHttp::RequiereSesion => {
                    return Err(RetryFailure::Permanent(error_status_http(
                        response.status(),
                    )));
                }
                EstadoHttp::Reintentable => {
                    return Err(RetryFailure::Transient(error_status_http(
                        response.status(),
                    )));
                }
                EstadoHttp::NoEncontrado | EstadoHttp::Permanente => {
                    return Err(RetryFailure::Permanent(error_status_http(
                        response.status(),
                    )));
                }
            }

            read_limited_text(response).await
        }))
        .await
    }
}

#[derive(Clone, Debug)]
struct VarianteStream {
    url: String,
    bandwidth: Option<u64>,
    height: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct CalidadDisponible {
    pub height: Option<u32>,
    pub bandwidth: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EstadoHttp {
    Ok,
    NoEncontrado,
    RateLimited,
    RequiereSesion,
    Reintentable,
    Permanente,
}

fn clasificar_status_http(status: StatusCode) -> EstadoHttp {
    if status.is_success() {
        return EstadoHttp::Ok;
    }
    if status == StatusCode::NOT_FOUND {
        return EstadoHttp::NoEncontrado;
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        return EstadoHttp::RateLimited;
    }
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return EstadoHttp::RequiereSesion;
    }
    if status.is_server_error() {
        return EstadoHttp::Reintentable;
    }
    EstadoHttp::Permanente
}

fn error_status_http(status: StatusCode) -> InfrastructureError {
    InfrastructureError::HttpStatus(status.as_u16())
}

fn clasificar_chat_video_context(contenido: &str) -> EstadoStream {
    let context = match serde_json::from_str::<ChatVideoContext>(contenido) {
        Ok(context) => context,
        Err(e) if parece_html_o_bloqueo(contenido) => {
            return EstadoStream::Bloqueado {
                detalle: format!("respuesta no JSON: {}", e),
            };
        }
        Err(e) => {
            return EstadoStream::RespuestaInesperada {
                detalle: format!("respuesta no JSON: {}", e),
            };
        }
    };

    let room_status = context.room_status.as_deref().map(str::trim);

    if let Some(url) = context.hls_source {
        let url = url.trim();
        if !url.is_empty() {
            return match StreamUrl::try_from(url) {
                Ok(stream_url) => EstadoStream::Online { stream_url },
                Err(e) => EstadoStream::RespuestaInesperada {
                    detalle: format!("hls_source invalido: {}", e),
                },
            };
        }
    }

    match room_status.map(|status| status.to_ascii_lowercase()) {
        Some(status) if status == "offline" => EstadoStream::Offline,
        Some(status)
            if status.contains("private")
                || status.contains("fan")
                || status.contains("password")
                || status.contains("hidden") =>
        {
            EstadoStream::RequiereSesion {
                detalle: format!("room_status={status} sin hls_source"),
            }
        }
        Some(status) => EstadoStream::RespuestaInesperada {
            detalle: format!("room_status={status} sin hls_source"),
        },
        None => EstadoStream::RespuestaInesperada {
            detalle: "sin hls_source ni room_status".to_string(),
        },
    }
}

fn parece_html_o_bloqueo(contenido: &str) -> bool {
    let inicio = contenido.trim_start().to_ascii_lowercase();
    inicio.starts_with('<') || inicio.contains("cloudflare") || inicio.contains("access denied")
}

fn parsear_variantes(contenido: &str) -> Result<Vec<VarianteStream>, InfrastructureError> {
    if !contenido.trim_start().starts_with("#EXTM3U") {
        return Err(InfrastructureError::ExternalService(
            "Invalid playlist: missing #EXTM3U header".to_string(),
        ));
    }

    let opciones = ParsingOptionsBuilder::new()
        .with_parsing_for_stream_inf()
        .build();
    let mut reader = Reader::from_str(contenido, opciones);
    let mut variantes = Vec::new();
    let mut pendiente: Option<VarianteStream> = None;

    loop {
        match reader.read_line() {
            Ok(Some(linea)) => match linea {
                HlsLine::KnownTag(KnownTag::Hls(hls::Tag::StreamInf(tag))) => {
                    let height = tag
                        .resolution()
                        .and_then(|res| u32::try_from(res.height).ok());
                    pendiente = Some(VarianteStream {
                        url: String::new(),
                        bandwidth: Some(tag.bandwidth()),
                        height,
                    });
                }
                HlsLine::Uri(uri) => {
                    if let Some(mut variante) = pendiente.take() {
                        let url = uri.trim();
                        if !url.is_empty() {
                            variante.url = url.to_string();
                            variantes.push(variante);
                        }
                    }
                }
                _ => {}
            },
            Ok(None) => break,
            Err(err) => {
                return Err(InfrastructureError::ExternalService(format!(
                    "Invalid playlist: {}",
                    err
                )))
            }
        }
    }

    Ok(variantes)
}

fn seleccionar_variante(
    variantes: &[VarianteStream],
    quality: VideoQuality,
) -> Option<&VarianteStream> {
    if variantes.is_empty() {
        return None;
    }

    if quality == VideoQuality::AudioOnly {
        // streams sin RESOLUTION son pistas de audio puro
        let audio = variantes
            .iter()
            .filter(|v| v.height.is_none())
            .min_by_key(|v| v.bandwidth.unwrap_or(0));
        if let Some(a) = audio {
            return Some(a);
        }
        // fallback: video de menor calidad
        return variantes
            .iter()
            .filter(|v| v.height.is_some())
            .min_by_key(|v| (v.height.unwrap_or(u32::MAX), v.bandwidth.unwrap_or(0)));
    }

    let objetivo = quality.target_height();

    if let Some(objetivo) = objetivo {
        // mejor variante en o por debajo del objetivo
        let bajo = variantes
            .iter()
            .filter(|v| v.height.is_some_and(|h| h <= objetivo))
            .max_by_key(|v| (v.height.unwrap_or(0), v.bandwidth.unwrap_or(0)));
        if let Some(sel) = bajo {
            return Some(sel);
        }
        // fallback: la más cercana por encima
        let sobre = variantes
            .iter()
            .filter(|v| v.height.is_some_and(|h| h > objetivo))
            .min_by_key(|v| (v.height.unwrap_or(u32::MAX), v.bandwidth.unwrap_or(0)));
        if let Some(sel) = sobre {
            return Some(sel);
        }
    }

    // Best o sin coincidencia: mayor resolución, luego mayor bandwidth
    variantes
        .iter()
        .filter(|v| v.height.is_some())
        .max_by_key(|v| (v.height.unwrap_or(0), v.bandwidth.unwrap_or(0)))
        .or_else(|| variantes.iter().max_by_key(|v| v.bandwidth.unwrap_or(0)))
}

/// Deja en el master solo la variante elegida (y las pistas EXT-X-MEDIA), para que FFmpeg
/// no descargue ni analice las demás calidades.
fn master_con_variante(master: &str, url_elegida: &str) -> String {
    let mut salida = String::new();
    let mut stream_inf: Option<&str> = None;
    for linea in master.lines() {
        if linea.starts_with("#EXT-X-STREAM-INF") {
            stream_inf = Some(linea);
        } else if let (Some(inf), false) = (
            stream_inf,
            linea.trim().is_empty() || linea.starts_with('#'),
        ) {
            if linea.trim() == url_elegida {
                salida.push_str(inf);
                salida.push('\n');
                salida.push_str(linea);
                salida.push('\n');
            }
            stream_inf = None;
        } else if !linea.starts_with("#EXT-X-I-FRAME-STREAM-INF") {
            salida.push_str(linea);
            salida.push('\n');
        }
    }
    salida
}

#[cfg(test)]
mod tests;
