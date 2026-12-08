use crate::domain::value_objects::{ModelName, StreamUrl, VideoQuality};
use async_trait::async_trait;

#[async_trait]
#[allow(
    clippy::double_must_use,
    reason = "async_trait generates the redundant must_use attribute"
)]
pub trait StreamRepository: Send + Sync {
    type Error: std::error::Error + Send + Sync + 'static;

    async fn get_stream_url(
        &self,
        model_name: &ModelName,
    ) -> Result<Option<StreamUrl>, Self::Error>;

    /// `model_name` permite renovar la dirección del stream si caduca a mitad de la grabación.
    async fn download_stream(
        &self,
        model_name: &ModelName,
        stream_url: &StreamUrl,
        output_path: &std::path::Path,
        quality: VideoQuality,
    ) -> Result<(), Self::Error>;
}
