use crate::domain::errors::DomainError;
use serde::{Deserialize, Serialize};
use std::fmt;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamUrl(String);

impl StreamUrl {
    pub fn new(url: impl Into<String>) -> Result<Self, DomainError> {
        let url = url.into().trim().to_string();

        let parsed = Url::parse(&url)
            .map_err(|_| DomainError::InvalidStreamUrl("Invalid URL format".to_string()))?;

        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(DomainError::InvalidStreamUrl(
                "URL must use http or https".to_string(),
            ));
        }

        if parsed.host().is_none() {
            return Err(DomainError::InvalidStreamUrl(
                "URL must have a host".to_string(),
            ));
        }

        Ok(Self(url))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for StreamUrl {
    type Error = DomainError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl TryFrom<String> for StreamUrl {
    type Error = DomainError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl fmt::Display for StreamUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests;
