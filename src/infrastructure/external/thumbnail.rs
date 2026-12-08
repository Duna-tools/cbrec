//! Acceso acotado a las miniaturas públicas del CDN, sin cookies de cuenta.

use crate::domain::value_objects::ModelName;
use crate::infrastructure::InfrastructureError;
use reqwest::{Client, Response, Url};
use std::time::Duration;

pub(crate) struct ThumbnailResponse {
    pub bytes: Vec<u8>,
    pub freshness: Duration,
}

fn invalid_thumbnail() -> InfrastructureError {
    InfrastructureError::ExternalService("URL de miniatura no permitida".into())
}

pub(crate) fn thumbnail_url(
    model: &ModelName,
    source: Option<&str>,
) -> Result<Url, InfrastructureError> {
    let fallback = Url::parse(&format!("https://thumb.live.mmcdn.com/riw/{model}.jpg"))
        .map_err(|_| invalid_thumbnail())?;
    let Some(source) = source else {
        return Ok(fallback);
    };
    if source.len() > 2048 {
        return Err(invalid_thumbnail());
    }
    let url = Url::parse(source).map_err(|_| invalid_thumbnail())?;
    if url.scheme() != "https"
        || url.host_str() != fallback.host_str()
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != fallback.path()
        || url.fragment().is_some()
        || url.query().is_some_and(|query| {
            query.is_empty() || !query.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return Err(invalid_thumbnail());
    }
    Ok(url)
}

/// Fotograma en vivo a la resolución de la emisión (854x480 frente a 480x270 de `riw`).
/// `marca` evita que un caché intermedio devuelva un fotograma viejo.
pub(crate) fn frame_url(model: &ModelName, marca: i64) -> Result<Url, InfrastructureError> {
    Url::parse_with_params(
        "https://jpeg.live.mmcdn.com/stream",
        [("room", model.as_str()), ("f", &marca.to_string())],
    )
    .map_err(|_| invalid_thumbnail())
}

pub(crate) async fn download(
    client: &Client,
    url: Url,
) -> Result<ThumbnailResponse, InfrastructureError> {
    tokio::time::timeout(Duration::from_secs(5), async {
        let response = client
            .get(url)
            .header(reqwest::header::ACCEPT, "image/jpeg,image/png")
            .send()
            .await
            .map_err(|error| {
                InfrastructureError::ExternalService(error.without_url().to_string())
            })?;
        read_image_response(response).await
    })
    .await
    .map_err(|_| {
        InfrastructureError::ExternalService("La miniatura no respondió en 5 segundos".into())
    })?
}

async fn read_image_response(
    mut response: Response,
) -> Result<ThumbnailResponse, InfrastructureError> {
    const MAX_BYTES: usize = 1024 * 1024;
    if !response.status().is_success() {
        return Err(InfrastructureError::HttpStatus(response.status().as_u16()));
    }
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    if !matches!(kind, "image/jpeg" | "image/png") {
        return Err(InfrastructureError::ExternalService(
            "El CDN no devolvió una imagen JPEG/PNG".into(),
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BYTES as u64)
    {
        return Err(InfrastructureError::ExternalService(
            "La miniatura supera 1 MiB".into(),
        ));
    }
    let control = response
        .headers()
        .get(reqwest::header::CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let mut age_limit = 0;
    let mut no_cache = false;
    for part in control
        .split(',')
        .map(|part| part.trim().to_ascii_lowercase())
    {
        if matches!(part.as_str(), "no-store" | "no-cache" | "private") {
            no_cache = true;
        }
        if let Some(value) = part.strip_prefix("max-age=") {
            age_limit = value.parse::<u64>().unwrap_or(0).min(15);
        }
    }
    let age = response
        .headers()
        .get(reqwest::header::AGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let freshness = Duration::from_secs(if no_cache {
        0
    } else {
        age_limit.saturating_sub(age)
    });
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| InfrastructureError::ExternalService(error.without_url().to_string()))?
    {
        if chunk.len() > MAX_BYTES.saturating_sub(bytes.len()) {
            return Err(InfrastructureError::ExternalService(
                "La miniatura supera 1 MiB".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(ThumbnailResponse { bytes, freshness })
}

#[cfg(test)]
mod tests;
