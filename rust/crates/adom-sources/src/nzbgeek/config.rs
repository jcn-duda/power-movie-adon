//! Configuração do cliente NZBGeek (Newznab) — espelha `src/config/providers.ts`.

use std::fmt;

use adom_core::is_safe_download_url;

pub const NZBGEEK_ID: &str = "nzbgeek";
pub const NZBGEEK_DEFAULT_URL: &str = "https://api.nzbgeek.info/api";
pub const NZBGEEK_DEFAULT_TIMEOUT_MS: u64 = 3_000;
pub const NZBGEEK_DEFAULT_MAX_RESULTS: usize = 3;
pub const NZBGEEK_DEFAULT_DAILY_LIMIT: u64 = 100;
pub const NZBGEEK_DEFAULT_RAW_TTL_SECS: u64 = 6 * 3600;
pub const NZBGEEK_DEFAULT_EMPTY_TTL_SECS: u64 = 1800;

#[derive(Clone, PartialEq, Eq)]
pub struct NzbgeekConfig {
    pub enabled: bool,
    pub api_key: String,
    pub url: String,
    pub timeout_ms: u64,
    pub max_results: usize,
    pub daily_limit: u64,
    pub breaker_failures: u32,
    pub breaker_cooldown_ms: u64,
    pub raw_ttl_secs: u64,
    pub empty_ttl_secs: u64,
    pub allow_private_url: bool,
}

impl Default for NzbgeekConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            api_key: String::new(),
            url: NZBGEEK_DEFAULT_URL.to_string(),
            timeout_ms: NZBGEEK_DEFAULT_TIMEOUT_MS,
            max_results: NZBGEEK_DEFAULT_MAX_RESULTS,
            daily_limit: NZBGEEK_DEFAULT_DAILY_LIMIT,
            breaker_failures: 3,
            breaker_cooldown_ms: 5 * 60_000,
            raw_ttl_secs: NZBGEEK_DEFAULT_RAW_TTL_SECS,
            empty_ttl_secs: NZBGEEK_DEFAULT_EMPTY_TTL_SECS,
            allow_private_url: false,
        }
    }
}

impl NzbgeekConfig {
    pub fn from_env() -> Self {
        let enabled = env_trim("NZBGEEK_ENABLED")
            .map(|raw| raw.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let api_key = env_trim("NZBGEEK_API_KEY").unwrap_or_default();
        let url = env_trim("NZBGEEK_URL")
            .unwrap_or_else(|| NZBGEEK_DEFAULT_URL.to_string())
            .trim_end_matches('/')
            .to_string();
        let empty_ttl = env_u64("RAW_CACHE_EMPTY_TTL").unwrap_or(NZBGEEK_DEFAULT_EMPTY_TTL_SECS);
        Self {
            enabled,
            api_key,
            url,
            timeout_ms: env_u64("NZBGEEK_TIMEOUT_MS")
                .unwrap_or(NZBGEEK_DEFAULT_TIMEOUT_MS)
                .max(1),
            max_results: env_u64("NZBGEEK_MAX_RESULTS")
                .map(|n| n.max(1) as usize)
                .unwrap_or(NZBGEEK_DEFAULT_MAX_RESULTS),
            daily_limit: env_u64("NZBGEEK_DAILY_LIMIT").unwrap_or(NZBGEEK_DEFAULT_DAILY_LIMIT),
            breaker_failures: env_u64("NZBGEEK_BREAKER_FAILURES")
                .map(|n| n.max(1) as u32)
                .unwrap_or(3),
            breaker_cooldown_ms: env_u64("NZBGEEK_BREAKER_COOLDOWN_MS").unwrap_or(5 * 60_000),
            raw_ttl_secs: env_u64("NZBGEEK_RAW_TTL").unwrap_or(NZBGEEK_DEFAULT_RAW_TTL_SECS),
            empty_ttl_secs: empty_ttl,
            allow_private_url: false,
        }
    }

    pub fn is_available(&self) -> bool {
        self.enabled && !self.api_key.trim().is_empty()
    }

    pub fn base_url_allowed(&self) -> bool {
        is_safe_download_url(&self.url, self.allow_private_url)
    }
}

impl fmt::Debug for NzbgeekConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NzbgeekConfig")
            .field("enabled", &self.enabled)
            .field("has_api_key", &(!self.api_key.is_empty()))
            .field("url", &self.url)
            .field("timeout_ms", &self.timeout_ms)
            .field("max_results", &self.max_results)
            .field("daily_limit", &self.daily_limit)
            .field("breaker_failures", &self.breaker_failures)
            .field("breaker_cooldown_ms", &self.breaker_cooldown_ms)
            .field("raw_ttl_secs", &self.raw_ttl_secs)
            .field("allow_private_url", &self.allow_private_url)
            .finish()
    }
}

fn env_trim(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn env_u64(key: &str) -> Option<u64> {
    env_trim(key).and_then(|v| v.parse::<u64>().ok())
}
