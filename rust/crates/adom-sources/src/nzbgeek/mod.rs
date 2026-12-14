//! Cliente Newznab NZBGeek.

mod breaker;
mod client;
mod config;
mod parse;
mod types;

#[cfg(test)]
mod client_tests;

pub use breaker::{DailyQuota, NzbBreaker};
pub use client::{raw_cache_key, NzbgeekClient};
pub use config::{
    NzbgeekConfig, NZBGEEK_DEFAULT_DAILY_LIMIT, NZBGEEK_DEFAULT_MAX_RESULTS,
    NZBGEEK_DEFAULT_TIMEOUT_MS, NZBGEEK_DEFAULT_URL, NZBGEEK_ID,
};
pub use parse::{extract_nzb_guid, is_valid_nzb_guid, parse_newznab_json};
pub use types::{
    NzbDownloadError, NzbgeekMediaType, NzbgeekOutcome, NzbgeekRawItem, NzbgeekSearchArgs,
};
