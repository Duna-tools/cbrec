//! Decodificación limitada y caché efímera de imágenes públicas; no persiste sesiones.

use image::{DynamicImage, ImageReader, Limits};
use lru::LruCache;
use std::io::Cursor;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) fn decode_thumbnail(bytes: &[u8]) -> anyhow::Result<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(1280);
    limits.max_image_height = Some(720);
    limits.max_alloc = Some(16 * 1024 * 1024);
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    Ok(reader.decode()?)
}

struct CachedThumbnail {
    source: String,
    image: Arc<DynamicImage>,
    expires: Instant,
}

pub(crate) struct ThumbnailCache {
    entries: LruCache<String, CachedThumbnail>,
}

impl ThumbnailCache {
    pub fn new() -> Self {
        Self {
            entries: LruCache::new(NonZeroUsize::new(8).unwrap()),
        }
    }

    pub fn get(&mut self, model: &str, source: &str) -> Option<Arc<DynamicImage>> {
        let cached = self.entries.get(model)?;
        (cached.source == source && Instant::now() < cached.expires).then(|| cached.image.clone())
    }

    pub fn insert(
        &mut self,
        model: String,
        source: String,
        image: Arc<DynamicImage>,
        freshness: Duration,
    ) {
        let bytes = image.as_bytes().len();
        self.entries.pop(&model);
        if bytes > 16 * 1024 * 1024 || freshness.is_zero() {
            return;
        }
        while self
            .entries
            .iter()
            .map(|(_, value)| value.image.as_bytes().len())
            .sum::<usize>()
            + bytes
            > 16 * 1024 * 1024
        {
            if self.entries.pop_lru().is_none() {
                break;
            }
        }
        self.entries.put(
            model,
            CachedThumbnail {
                source,
                image,
                expires: Instant::now() + freshness.min(Duration::from_secs(15)),
            },
        );
    }
}

#[cfg(test)]
// Ruta explícita: los ejemplos incluyen este archivo con #[path].
#[path = "thumbnail/tests.rs"]
mod tests;
