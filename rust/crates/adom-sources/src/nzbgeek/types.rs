//! Tipos públicos do cliente NZBGeek.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NzbgeekMediaType {
    Movie,
    Series,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NzbgeekSearchArgs {
    pub media_type: NzbgeekMediaType,
    pub imdb_id: String,
    pub title: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub timeout_override_ms: Option<u64>,
}

/// Item cru devolvido pelo NZBGeek. Nunca carrega `link` nem `apikey`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NzbgeekRawItem {
    pub title: String,
    pub guid: String,
    pub size_bytes: Option<f64>,
    pub published_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NzbgeekOutcome {
    Items(Vec<NzbgeekRawItem>),
    Disabled,
    MissingKey,
    BlockedUrl,
    QuotaExceeded,
    BreakerOpen,
    Failed,
}

impl NzbgeekOutcome {
    pub fn into_items(self) -> Vec<NzbgeekRawItem> {
        match self {
            Self::Items(items) => items,
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NzbDownloadError {
    InvalidGuid,
    Disabled,
    MissingKey,
    BlockedUrl,
    InvalidBody,
    Http(u16),
    Transport(String),
}
