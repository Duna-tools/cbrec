//! Entrega segmentos completos a FFmpeg para evitar pérdidas por transferencias truncadas.

use super::chaturbate_client::{retry_with_backoff, RetryFailure};
use crate::infrastructure::InfrastructureError;
use lru::LruCache;
use reqwest::{Client, StatusCode, Url};
use std::{
    collections::HashMap,
    future::Future,
    num::NonZeroUsize,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Mutex,
    task::{JoinHandle, JoinSet},
};

const MAX_BODY: usize = 32 * 1024 * 1024;
const MAX_PLAYLIST: usize = 1024 * 1024;
const MAX_RESOURCES: usize = 4096;

/// Pide a la API una dirección nueva del stream: `Ok(Some((url, master)))` si sigue en vivo,
/// `Ok(None)` si ya no emite (o es privado), `Err` si no hay red o la respuesta falla.
pub(super) type Renovador = Arc<
    dyn Fn() -> Pin<
            Box<dyn Future<Output = Result<Option<(String, String)>, InfrastructureError>> + Send>,
        > + Send
        + Sync,
>;

/// Una renovación por cada 10 s como mucho: audio y vídeo fallan a la vez y no deben repetirla.
const ESPERA_ENTRE_RENOVACIONES: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Renovacion {
    /// Las listas apuntan ya a la dirección nueva.
    Lista,
    /// La sala dejó de emitir: el error llega a FFmpeg y la grabación termina con normalidad.
    SinEmision,
    /// Sin red todavía (p. ej. al despertar): se sirve la última lista para que FFmpeg espere.
    Fallida,
}

pub(super) struct HlsRelay {
    pub url: String,
    task: JoinHandle<()>,
    last_error: Arc<Mutex<Option<String>>>,
}

struct Resources {
    root: Url,
    /// Master ya descargado: su URL firmada es de un solo uso y repetirla da 403.
    master: Option<String>,
    prefix: String,
    next: u64,
    urls: LruCache<u64, Url>,
    /// Ids de las listas (variante y pistas) que FFmpeg recibió en el master, en orden.
    listas: Vec<u64>,
    /// Última versión servida de cada lista, para sostener a FFmpeg mientras vuelve la red.
    ultimas: HashMap<u64, Vec<u8>>,
    renovacion: Option<(Instant, Renovacion)>,
}

struct ResourceBody {
    status: StatusCode,
    content_type: String,
    content_range: Option<String>,
    final_url: Url,
    bytes: Vec<u8>,
}

fn error(message: &str) -> InfrastructureError {
    InfrastructureError::ExternalService(message.into())
}

impl HlsRelay {
    pub async fn start(
        client: Client,
        source: &str,
        master: Option<String>,
        renovador: Option<Renovador>,
    ) -> Result<Self, InfrastructureError> {
        let root = Url::parse(source).map_err(|_| error("URL HLS inválida"))?;
        validate_url(&root)?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let mut secret = [0; 16];
        getrandom::fill(&mut secret)
            .map_err(|_| error("No se pudo proteger el relevo HLS local"))?;
        let token: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        let prefix = format!("http://{}/{token}/", listener.local_addr()?);
        let url = format!("{prefix}0.m3u8");
        let resources = Arc::new(Mutex::new(Resources {
            root,
            master,
            prefix,
            next: 1,
            urls: LruCache::new(NonZeroUsize::new(MAX_RESOURCES).unwrap()),
            listas: Vec::new(),
            ultimas: HashMap::new(),
            renovacion: None,
        }));
        let turno_renovacion = Arc::new(Mutex::new(()));
        let path_prefix = format!("/{token}/");
        let last_error = Arc::new(Mutex::new(None));
        let errors = last_error.clone();
        let task = tokio::spawn(async move {
            let mut requests = JoinSet::new();
            loop {
                tokio::select! {
                    connection = listener.accept(), if requests.len() < 2 => {
                        let Ok((socket, _)) = connection else { break; };
                        let client = client.clone();
                        let resources = resources.clone();
                        let prefix = path_prefix.clone();
                        let errors = errors.clone();
                        let renovar = renovador.clone().map(|renovador| (renovador, turno_renovacion.clone()));
                        requests.spawn(async move {
                            if let Err(error) = serve(socket, client, resources, prefix, errors.clone(), renovar).await {
                                let mut previous = errors.lock().await;
                                if previous.is_none() { *previous = Some(error.to_string()); }
                            }
                        });
                    }
                    Some(_) = requests.join_next(), if !requests.is_empty() => {}
                }
            }
        });
        Ok(Self {
            url,
            task,
            last_error,
        })
    }

    pub async fn last_error(&self) -> Option<String> {
        self.last_error.lock().await.clone()
    }
}

impl Drop for HlsRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn validate_url(url: &Url) -> Result<(), InfrastructureError> {
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(error(
            "El recurso HLS debe usar HTTP(S) sin credenciales de usuario",
        ));
    }
    Ok(())
}

impl Resources {
    fn register(&mut self, base: &Url, uri: &str) -> Result<String, InfrastructureError> {
        let url = unir(base, uri)?;
        let Some(id) = self.id_de(&url)? else {
            return Ok(format!("{}0.m3u8", self.prefix));
        };
        let extension = url
            .path()
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'))
            .map(|(_, ext)| ext)
            .filter(|ext| ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
            .unwrap_or("ts");
        Ok(format!("{}{id}.{extension}", self.prefix))
    }

    /// Id local de una URL ya validada; `None` para la raíz (siempre 0).
    fn id_de(&mut self, url: &Url) -> Result<Option<u64>, InfrastructureError> {
        if *url == self.root {
            return Ok(None);
        }
        let existing = self
            .urls
            .iter()
            .find(|(_, value)| *value == url)
            .map(|(id, _)| *id);
        let id = if let Some(id) = existing {
            self.urls.get(&id);
            id
        } else {
            let id = self.next;
            self.next = self
                .next
                .checked_add(1)
                .ok_or_else(|| error("Se agotaron los identificadores HLS"))?;
            self.urls.put(id, url.clone());
            id
        };
        Ok(Some(id))
    }

    /// Apunta los ids de las listas ya entregadas a FFmpeg a las del master nuevo, por posición:
    /// el master filtrado conserva la misma forma (pistas y la variante elegida).
    fn reasignar(&mut self, url: &str, master: &str) -> Result<(), InfrastructureError> {
        let root = Url::parse(url).map_err(|_| error("URL HLS inválida"))?;
        validate_url(&root)?;
        let nuevas = uris(master)
            .into_iter()
            .map(|uri| unir(&root, uri))
            .collect::<Result<Vec<_>, _>>()?;
        if nuevas.len() != self.listas.len() {
            return Err(error("El master renovado no coincide con el original"));
        }
        for (id, url) in self.listas.clone().into_iter().zip(nuevas) {
            self.urls.put(id, url);
        }
        self.root = root;
        self.master = Some(master.to_string());
        Ok(())
    }

    fn rewrite(&mut self, base: &Url, text: &str) -> Result<Vec<u8>, InfrastructureError> {
        if text.len() > MAX_PLAYLIST {
            return Err(error("Playlist HLS demasiado grande"));
        }
        let mut output = String::new();
        let mut count = 0;
        for line in text.lines() {
            let line = line.trim();
            if !line.is_empty() && !line.starts_with('#') {
                count += 1;
                output.push_str(&self.register(base, line)?);
            } else {
                let mut rest = line;
                while let Some(index) = rest.find("URI=\"") {
                    count += 1;
                    output.push_str(&rest[..index + 5]);
                    rest = &rest[index + 5..];
                    let end = rest
                        .find('"')
                        .ok_or_else(|| error("Atributo URI HLS sin cerrar"))?;
                    output.push_str(&self.register(base, &rest[..end])?);
                    output.push('"');
                    rest = &rest[end + 1..];
                }
                output.push_str(rest);
            }
            if count > MAX_RESOURCES / 2 {
                return Err(error("Demasiados recursos en la playlist HLS"));
            }
            output.push('\n');
        }
        Ok(output.into_bytes())
    }
}

fn unir(base: &Url, uri: &str) -> Result<Url, InfrastructureError> {
    if uri.len() > 8192 {
        return Err(error("URI HLS demasiado larga"));
    }
    let url = base.join(uri).map_err(|_| error("URI HLS inválida"))?;
    validate_url(&url)?;
    Ok(url)
}

/// URIs de una playlist en el orden en que `rewrite` las registra.
fn uris(text: &str) -> Vec<&str> {
    let mut encontradas = Vec::new();
    for line in text.lines().map(str::trim) {
        if !line.is_empty() && !line.starts_with('#') {
            encontradas.push(line);
            continue;
        }
        let mut rest = line;
        while let Some(index) = rest.find("URI=\"") {
            rest = &rest[index + 5..];
            let Some(end) = rest.find('"') else { break };
            encontradas.push(&rest[..end]);
            rest = &rest[end + 1..];
        }
    }
    encontradas
}

async fn renovar(
    resources: &Mutex<Resources>,
    renovador: &Renovador,
    turno: &Mutex<()>,
) -> Renovacion {
    let _turno = turno.lock().await;
    if let Some((cuando, estado)) = resources.lock().await.renovacion {
        if cuando.elapsed() < ESPERA_ENTRE_RENOVACIONES {
            return estado;
        }
    }
    let estado = match renovador().await {
        Ok(Some((url, master))) => match resources.lock().await.reasignar(&url, &master) {
            Ok(()) => Renovacion::Lista,
            Err(_) => Renovacion::SinEmision,
        },
        Ok(None) => Renovacion::SinEmision,
        Err(_) => Renovacion::Fallida,
    };
    resources.lock().await.renovacion = Some((Instant::now(), estado));
    estado
}

async fn download(
    client: &Client,
    url: &Url,
    range: Option<&str>,
) -> Result<ResourceBody, InfrastructureError> {
    retry_with_backoff(|| async {
        let mut request = client
            .get(url.clone())
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if let Some(range) = range {
            request = request.header(reqwest::header::RANGE, range);
        }
        let mut response = request
            .send()
            .await
            .map_err(|e| RetryFailure::Transient(error(&e.without_url().to_string())))?;
        let status = response.status();
        if !status.is_success() {
            let error = InfrastructureError::HttpStatus(status.as_u16());
            return Err(
                if status.is_server_error() || matches!(status.as_u16(), 408 | 429 | 404) {
                    RetryFailure::Transient(error)
                } else {
                    RetryFailure::Permanent(error)
                },
            );
        }
        let length = response.content_length();
        if length.is_some_and(|n| n > MAX_BODY as u64) {
            return Err(RetryFailure::Permanent(error(
                "El recurso HLS supera 32 MiB",
            )));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let content_range = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let final_url = response.url().clone();
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| RetryFailure::Transient(error(&e.without_url().to_string())))?
        {
            if chunk.len() > MAX_BODY.saturating_sub(bytes.len()) {
                return Err(RetryFailure::Permanent(error(
                    "El recurso HLS supera 32 MiB",
                )));
            }
            bytes.extend_from_slice(&chunk);
        }
        if length.is_some_and(|n| n != bytes.len() as u64) {
            return Err(RetryFailure::Transient(error(
                "Transferencia HLS incompleta",
            )));
        }
        Ok(ResourceBody {
            status,
            content_type,
            content_range,
            final_url,
            bytes,
        })
    })
    .await
}

fn parse_request<'a>(request: &'a str, prefix: &str) -> Option<(u64, Option<&'a str>)> {
    let mut lines = request.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    if first.next()? != "GET" {
        return None;
    }
    let path = first.next()?.strip_prefix(prefix)?;
    if path.contains(['/', '?', '#']) || first.next()? != "HTTP/1.1" {
        return None;
    }
    let id = path.split_once('.')?.0.parse().ok()?;
    let mut range = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("range") {
                if range.is_some() {
                    return None;
                }
                let value = value.trim();
                let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
                if start.is_empty()
                    || !start.bytes().all(|b| b.is_ascii_digit())
                    || !end.bytes().all(|b| b.is_ascii_digit())
                {
                    return None;
                }
                range = Some(value);
            }
        }
    }
    Some((id, range))
}

async fn read_header(socket: &mut TcpStream) -> Result<Vec<u8>, InfrastructureError> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        let mut buffer = [0; 1024];
        let count = socket.read(&mut buffer).await?;
        if count == 0 || request.len() + count > 8192 {
            return Err(error("Petición local HLS inválida"));
        }
        request.extend_from_slice(&buffer[..count]);
    }
    Ok(request)
}

async fn serve(
    mut socket: TcpStream,
    client: Client,
    resources: Arc<Mutex<Resources>>,
    prefix: String,
    last_error: Arc<Mutex<Option<String>>>,
    renovar_con: Option<(Renovador, Arc<Mutex<()>>)>,
) -> Result<(), InfrastructureError> {
    let request = tokio::time::timeout(Duration::from_secs(2), read_header(&mut socket))
        .await
        .map_err(|_| error("Petición local HLS caducada"))??;
    let text = std::str::from_utf8(&request).map_err(|_| error("Petición local HLS inválida"))?;
    let Some((id, range)) = parse_request(text, &prefix) else {
        return respond(
            &mut socket,
            "403 Forbidden",
            "text/plain",
            None,
            b"Recurso no autorizado",
        )
        .await;
    };
    let (source, es_lista) = {
        let mut map = resources.lock().await;
        if let (0, Some(master)) = (id, map.master.clone()) {
            let root = map.root.clone();
            let bytes = map.rewrite(&root, &master)?;
            // `rewrite` ya registró estas URIs: aquí solo se recuperan sus ids.
            let mut listas = Vec::new();
            for uri in uris(&master) {
                if let Some(id) = map.id_de(&unir(&root, uri)?)? {
                    listas.push(id);
                }
            }
            map.listas = listas;
            drop(map);
            return respond(
                &mut socket,
                "200 OK",
                "application/vnd.apple.mpegurl",
                None,
                &bytes,
            )
            .await;
        }
        let source = if id == 0 {
            Some(map.root.clone())
        } else {
            map.urls.get(&id).cloned()
        };
        (source, map.listas.contains(&id))
    };
    let Some(source) = source else {
        return respond(
            &mut socket,
            "404 Not Found",
            "text/plain",
            None,
            b"Recurso caducado",
        )
        .await;
    };
    // No se envían cabeceras ni cookies del navegador al CDN; solo un rango validado.
    let mut resultado = download(&client, &source, range).await;
    if let (Err(_), true, Some((renovador, turno))) = (&resultado, es_lista, &renovar_con) {
        // Una lista que falla suele ser una dirección caducada (p. ej. tras suspender el equipo).
        match renovar(&resources, renovador, turno).await {
            Renovacion::Lista => {
                let nueva = resources.lock().await.urls.get(&id).cloned();
                if let Some(nueva) = nueva {
                    resultado = download(&client, &nueva, range).await;
                }
            }
            Renovacion::Fallida => {
                let anterior = resources.lock().await.ultimas.get(&id).cloned();
                if let Some(anterior) = anterior {
                    return respond(
                        &mut socket,
                        "200 OK",
                        "application/vnd.apple.mpegurl",
                        None,
                        &anterior,
                    )
                    .await;
                }
            }
            Renovacion::SinEmision => {}
        }
    }
    let mut body = match resultado {
        Ok(body) => body,
        Err(error) => {
            *last_error.lock().await = Some(error.to_string());
            let status = if let InfrastructureError::HttpStatus(code) = error {
                StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY)
            } else {
                StatusCode::BAD_GATEWAY
            };
            let status = format!(
                "{} {}",
                status.as_u16(),
                status.canonical_reason().unwrap_or("Upstream Error")
            );
            return respond(
                &mut socket,
                &status,
                "text/plain",
                None,
                b"No se pudo completar el recurso HLS",
            )
            .await;
        }
    };
    if body.bytes.starts_with(b"#EXTM3U") {
        let text = std::str::from_utf8(&body.bytes).map_err(|_| error("Playlist HLS no válida"))?;
        let mut map = resources.lock().await;
        body.bytes = map.rewrite(&body.final_url, text)?;
        if es_lista {
            map.ultimas.insert(id, body.bytes.clone());
        }
        drop(map);
        body.content_type = "application/vnd.apple.mpegurl".into();
        body.content_range = None;
        body.status = StatusCode::OK;
    }
    respond(
        &mut socket,
        if body.status == StatusCode::PARTIAL_CONTENT {
            "206 Partial Content"
        } else {
            "200 OK"
        },
        &body.content_type,
        body.content_range.as_deref(),
        &body.bytes,
    )
    .await
}

async fn respond(
    socket: &mut TcpStream,
    status: &str,
    content_type: &str,
    content_range: Option<&str>,
    body: &[u8],
) -> Result<(), InfrastructureError> {
    let range = content_range
        .map(|v| format!("Content-Range: {v}\r\n"))
        .unwrap_or_default();
    let header = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{range}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    socket.write_all(header.as_bytes()).await?;
    socket.write_all(body).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
