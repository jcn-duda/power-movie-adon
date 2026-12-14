//! Cliente HTTP NZBGeek (Newznab JSON + download .nzb).
//!
//! - Chave do operador (`.env`), nunca enviada em stream, cache ou log.
//! - Cache bruto `raw:v1:nzbgeek:<imdb>[:S:E]` via `RawStore`.
//! - Cota diária `NZBGEEK_DAILY_LIMIT` e breaker local (429/5xx/rede).

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::ACCEPT;
use reqwest::{Client, Url};

use crate::cache::RawStore;

use super::breaker::{now_ms, DailyQuota, NzbBreaker};
use super::config::NzbgeekConfig;
use super::parse::{is_valid_nzb_guid, parse_newznab_json};
use super::types::{
    NzbDownloadError, NzbgeekMediaType, NzbgeekOutcome, NzbgeekRawItem, NzbgeekSearchArgs,
};

#[derive(Clone)]
pub struct NzbgeekClient {
    config: Arc<NzbgeekConfig>,
    http: Client,
    breaker: Arc<NzbBreaker>,
    quota: Arc<DailyQuota>,
}

impl NzbgeekClient {
    pub fn new(config: NzbgeekConfig) -> Result<Self, String> {
        let http = Client::builder()
            .user_agent("stremio-adom/1.0")
            .build()
            .map_err(|err| format!("cliente HTTP NZBGeek: {err}"))?;
        Ok(Self {
            config: Arc::new(config),
            http,
            breaker: Arc::new(NzbBreaker::new()),
            quota: Arc::new(DailyQuota::new()),
        })
    }

    pub fn from_env() -> Result<Self, String> {
        Self::new(NzbgeekConfig::from_env())
    }

    pub fn config(&self) -> &NzbgeekConfig {
        &self.config
    }

    pub fn breaker(&self) -> &NzbBreaker {
        &self.breaker
    }

    pub fn quota(&self) -> &DailyQuota {
        &self.quota
    }

    pub fn quota_snapshot(&self) -> (u64, u64) {
        self.quota.snapshot(self.config.daily_limit, now_ms())
    }

    pub fn reset_breaker(&self) {
        self.breaker.reset();
    }

    pub async fn search(
        &self,
        args: &NzbgeekSearchArgs,
        raw_store: Option<&dyn RawStore>,
    ) -> Vec<NzbgeekRawItem> {
        self.search_outcome(args, raw_store).await.into_items()
    }

    pub async fn search_outcome(
        &self,
        args: &NzbgeekSearchArgs,
        raw_store: Option<&dyn RawStore>,
    ) -> NzbgeekOutcome {
        if !self.config.enabled {
            return NzbgeekOutcome::Disabled;
        }
        if self.config.api_key.trim().is_empty() {
            return NzbgeekOutcome::MissingKey;
        }
        if !self.config.base_url_allowed() {
            eprintln!("[nzb] NZBGEEK_URL bloqueada pela guarda SSRF");
            return NzbgeekOutcome::BlockedUrl;
        }
        let now = now_ms();
        let cache_key = raw_cache_key(args);
        if let Some(store) = raw_store {
            if let Some(cached) = store.get(&cache_key, now) {
                if let Ok(items) = serde_json::from_value::<Vec<NzbgeekRawItem>>(cached) {
                    return NzbgeekOutcome::Items(items);
                }
            }
        }
        if self.breaker.is_open(&self.config, now) {
            return NzbgeekOutcome::BreakerOpen;
        }
        let Some(url) = build_search_url(&self.config, args) else {
            return NzbgeekOutcome::Items(Vec::new());
        };
        if !self.quota.try_consume(self.config.daily_limit, now) {
            return NzbgeekOutcome::QuotaExceeded;
        }

        let timeout_ms = args
            .timeout_override_ms
            .map(|t| t.min(self.config.timeout_ms))
            .unwrap_or(self.config.timeout_ms)
            .max(1);
        let timeout = Duration::from_millis(timeout_ms);
        let request = self
            .http
            .get(url)
            .header(ACCEPT, "application/json")
            .timeout(timeout);
        let exchange = async move {
            let response = request.send().await?;
            let status = response.status().as_u16();
            let bytes = response.bytes().await?;
            Ok::<_, reqwest::Error>((status, bytes))
        };

        match tokio::time::timeout(timeout, exchange).await {
            Ok(Ok((status, bytes))) => {
                if !(200..300).contains(&status) {
                    if status == 429 || status >= 500 {
                        self.breaker.note_failure(&self.config, now_ms());
                        eprintln!("[nzb] newznab HTTP {status} para {}", args.imdb_id);
                        return NzbgeekOutcome::Failed;
                    }
                    self.breaker.note_success();
                    return NzbgeekOutcome::Items(Vec::new());
                }
                match parse_newznab_json(&bytes) {
                    Ok(items) => {
                        self.breaker.note_success();
                        if let Some(store) = raw_store {
                            let ttl = if items.is_empty() {
                                self.config.empty_ttl_secs
                            } else {
                                self.config.raw_ttl_secs
                            };
                            if ttl > 0 {
                                if let Ok(val) = serde_json::to_value(&items) {
                                    store.set(&cache_key, &val, ttl, now_ms());
                                }
                            }
                        }
                        NzbgeekOutcome::Items(items)
                    }
                    Err(err) => {
                        self.breaker.note_failure(&self.config, now_ms());
                        eprintln!("[nzb] parse falhou para {}: {err}", args.imdb_id);
                        NzbgeekOutcome::Failed
                    }
                }
            }
            Ok(Err(_)) | Err(_) => {
                self.breaker.note_failure(&self.config, now_ms());
                eprintln!("[nzb] timeout/rede para {}", args.imdb_id);
                NzbgeekOutcome::Failed
            }
        }
    }

    /// Baixa o arquivo `.nzb` pelo `guid` (URL reconstruída com a chave do `.env`).
    pub async fn download_nzb(&self, guid: &str) -> Result<Vec<u8>, NzbDownloadError> {
        if !self.config.enabled {
            return Err(NzbDownloadError::Disabled);
        }
        if self.config.api_key.trim().is_empty() {
            return Err(NzbDownloadError::MissingKey);
        }
        if !self.config.base_url_allowed() {
            return Err(NzbDownloadError::BlockedUrl);
        }
        let clean = guid.trim().to_ascii_lowercase();
        if !is_valid_nzb_guid(&clean) {
            return Err(NzbDownloadError::InvalidGuid);
        }
        let mut url = Url::parse(&self.config.url).map_err(|_| NzbDownloadError::BlockedUrl)?;
        url.query_pairs_mut()
            .append_pair("t", "get")
            .append_pair("id", &clean)
            .append_pair("apikey", &self.config.api_key);
        let timeout = Duration::from_millis(self.config.timeout_ms.max(4_000));
        let res = tokio::time::timeout(timeout, self.http.get(url).timeout(timeout).send())
            .await
            .map_err(|_| NzbDownloadError::Transport("timeout".into()))?
            .map_err(|_| NzbDownloadError::Transport("rede".into()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(NzbDownloadError::Http(status));
        }
        let bytes = res
            .bytes()
            .await
            .map_err(|_| NzbDownloadError::Transport("leitura".into()))?
            .to_vec();
        if bytes.is_empty() || !bytes.windows(4).any(|w| w.eq_ignore_ascii_case(b"<nzb")) {
            return Err(NzbDownloadError::InvalidBody);
        }
        Ok(bytes)
    }
}

pub fn raw_cache_key(args: &NzbgeekSearchArgs) -> String {
    let imdb = args.imdb_id.trim().to_ascii_lowercase();
    match (args.media_type, args.season, args.episode) {
        (NzbgeekMediaType::Series, Some(s), Some(e)) => format!("raw:v1:nzbgeek:{imdb}:{s}:{e}"),
        _ => format!("raw:v1:nzbgeek:{imdb}"),
    }
}

/// Tira um `SxxEyy`/`Sxx` FINAL do título. O marcador é acrescentado aqui a
/// partir de `season`/`episode`; um título que já o trouxesse sairia com ele
/// duplicado ("Nome S01E02 S01E02"), e o NZBGeek devolve 0 para isso.
fn strip_episode_marker(title: &str) -> &str {
    let trimmed = title.trim();
    let Some((head, last)) = trimmed.rsplit_once(' ') else {
        return trimmed;
    };
    let bytes = last.as_bytes();
    let is_marker = bytes.len() >= 2 && bytes[0].eq_ignore_ascii_case(&b's') && {
        let rest = &last[1..];
        let (season, episode) = match rest.find(|c: char| c == 'e' || c == 'E') {
            Some(idx) => (&rest[..idx], Some(&rest[idx + 1..])),
            None => (rest, None),
        };
        !season.is_empty()
            && season.bytes().all(|b| b.is_ascii_digit())
            && episode.map_or(true, |e| {
                !e.is_empty() && e.bytes().all(|b| b.is_ascii_digit())
            })
    };
    if is_marker {
        head.trim_end()
    } else {
        trimmed
    }
}

fn build_search_url(cfg: &NzbgeekConfig, args: &NzbgeekSearchArgs) -> Option<Url> {
    let mut url = Url::parse(&cfg.url).ok()?;
    match args.media_type {
        NzbgeekMediaType::Movie => {
            let digits = args.imdb_id.trim().trim_start_matches("tt");
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            url.query_pairs_mut()
                .append_pair("t", "movie")
                .append_pair("imdbid", digits)
                .append_pair("o", "json")
                .append_pair("apikey", &cfg.api_key);
        }
        NzbgeekMediaType::Series => {
            let title = args
                .title
                .as_deref()
                .map(strip_episode_marker)
                .filter(|t| !t.is_empty())?;
            let q = match (args.season, args.episode) {
                (Some(s), Some(e)) => format!("{title} S{s:02}E{e:02}"),
                (Some(s), None) => format!("{title} S{s:02}"),
                _ => title.to_string(),
            };
            url.query_pairs_mut()
                .append_pair("t", "tvsearch")
                .append_pair("q", &q)
                .append_pair("o", "json")
                .append_pair("apikey", &cfg.api_key);
        }
    }
    Some(url)
}

#[cfg(test)]
mod query_tests {
    use super::*;

    fn series(title: &str, season: Option<u32>, episode: Option<u32>) -> String {
        let cfg = NzbgeekConfig {
            enabled: true,
            api_key: "k".into(),
            ..NzbgeekConfig::default()
        };
        let args = NzbgeekSearchArgs {
            media_type: NzbgeekMediaType::Series,
            imdb_id: "tt0903747".into(),
            title: Some(title.into()),
            season,
            episode,
            timeout_override_ms: None,
        };
        let url = build_search_url(&cfg, &args).expect("url");
        url.query_pairs()
            .find(|(k, _)| k == "q")
            .map(|(_, v)| v.into_owned())
            .expect("q")
    }

    #[test]
    fn serie_nao_duplica_marcador_de_episodio() {
        assert_eq!(
            series("Breaking Bad", Some(1), Some(1)),
            "Breaking Bad S01E01"
        );
        assert_eq!(
            series("Breaking Bad S01E01", Some(1), Some(1)),
            "Breaking Bad S01E01"
        );
        assert_eq!(
            series("Breaking Bad s01", Some(1), Some(2)),
            "Breaking Bad S01E02"
        );
        assert_eq!(
            series("Breaking Bad S01", Some(1), None),
            "Breaking Bad S01"
        );
    }

    #[test]
    fn nome_que_termina_em_token_parecido_fica_intacto() {
        // "S" sozinho, "Se7en" e "Season" não são marcador.
        assert_eq!(
            series("Agents of S", Some(1), Some(1)),
            "Agents of S S01E01"
        );
        assert_eq!(
            series("Projeto Season", Some(2), Some(3)),
            "Projeto Season S02E03"
        );
        assert_eq!(series("Se7en", Some(1), Some(1)), "Se7en S01E01");
    }
}
