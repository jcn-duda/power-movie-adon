//! Agendamento e deduplicação do prefetch E+1 após play resolvido.

use std::sync::Arc;

use adom_autofetch::v3::prefetch_key;
use adom_core::account_scope;
use adom_index::NativeKv;
use adom_search::orchestrator::Orchestrator;
use serde_json::{json, Value};

use crate::resolve_prefetch::{NextEpisodePrefetch, NextEpisodePrefetchRequest};

const DEFAULT_TTL_SECONDS: i64 = 43_200;

#[derive(Clone, Copy, Debug)]
struct PrefetchConfig {
    enabled: bool,
    worker_enabled: bool,
    ttl_seconds: i64,
}

impl PrefetchConfig {
    fn from_env() -> Self {
        Self::parse(
            std::env::var("DEBRID_PREFETCH_NEXT_EP").ok().as_deref(),
            std::env::var("AUTOFETCH_WORKER").ok().as_deref(),
            std::env::var("DEBRID_PREFETCH_TTL").ok().as_deref(),
        )
    }

    fn parse(enabled: Option<&str>, worker: Option<&str>, ttl: Option<&str>) -> Self {
        Self {
            enabled: enabled == Some("true"),
            worker_enabled: worker == Some("on"),
            ttl_seconds: ttl
                .and_then(|value| value.parse::<i64>().ok())
                .filter(|value| *value > 0)
                .unwrap_or(DEFAULT_TTL_SECONDS),
        }
    }
}

fn eligible(config: PrefetchConfig, request: &NextEpisodePrefetchRequest) -> bool {
    config.enabled
        && config.worker_enabled
        && request.auto_fetch_enabled
        && adom_core::cache_check_honest(&request.service)
        && !request.api_key.is_empty()
        && request.imdb.starts_with("tt")
        && request.season >= 0
        && request.episode > 0
}

pub(crate) struct NativeNextEpisodePrefetch {
    config: PrefetchConfig,
    kv: Arc<NativeKv>,
    orchestrator: Orchestrator,
}

impl NativeNextEpisodePrefetch {
    pub(crate) fn from_env(
        orchestrator: Orchestrator,
        worker_active: bool,
    ) -> Option<Arc<dyn NextEpisodePrefetch>> {
        let config = PrefetchConfig::from_env();
        if !config.enabled || !config.worker_enabled || !worker_active {
            return None;
        }
        let kv = match NativeKv::open(&adom_store::default_cache_db_path()) {
            Ok(kv) => Arc::new(kv),
            Err(err) => {
                eprintln!("[resolve] prefetch E+1 indisponível: KV não abriu ({err})");
                return None;
            }
        };
        Some(Arc::new(Self {
            config,
            kv,
            orchestrator,
        }))
    }
}

impl NextEpisodePrefetch for NativeNextEpisodePrefetch {
    fn schedule(&self, request: NextEpisodePrefetchRequest) {
        if !eligible(self.config, &request) {
            return;
        }
        let account = account_scope(&Value::String(request.api_key.clone()));
        if account == "none" {
            return;
        }
        let key = prefetch_key(&account, &request.imdb, request.season, request.episode);
        let kv = self.kv.clone();
        let ttl = self.config.ttl_seconds;
        let orchestrator = self.orchestrator.clone();
        tokio::spawn(async move {
            let key_for_write = key.clone();
            let claim = tokio::task::spawn_blocking(move || {
                kv.put_json_if_absent(&key_for_write, &json!(true), ttl, now_ms())
            })
            .await;
            match claim {
                Ok(Ok(true)) => {
                    orchestrator
                        .prefetch_episode(
                            request.encoded,
                            request.imdb,
                            request.season,
                            request.episode,
                        )
                        .await
                }
                Ok(Ok(false)) => {}
                Ok(Err(err)) => eprintln!("[resolve] prefetch E+1 não reservado ({err})"),
                Err(err) => eprintln!("[resolve] reserva do prefetch E+1 falhou ({err})"),
            }
        });
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_default_desligado_ttl_doze_horas_e_valor_positivo() {
        assert_eq!(
            PrefetchConfig::parse(None, Some("on"), None).ttl_seconds,
            DEFAULT_TTL_SECONDS
        );
        assert!(!PrefetchConfig::parse(None, Some("on"), None).enabled);
        assert_eq!(
            PrefetchConfig::parse(Some("true"), Some("on"), Some("7")).ttl_seconds,
            7
        );
        assert_eq!(
            PrefetchConfig::parse(Some("true"), Some("on"), Some("0")).ttl_seconds,
            DEFAULT_TTL_SECONDS
        );
        assert_eq!(DEFAULT_TTL_SECONDS, 43_200);
    }

    #[test]
    fn gates_respeitam_worker_ab_servico_cache_e_identidade_de_episodio() {
        let config = PrefetchConfig {
            enabled: true,
            worker_enabled: true,
            ttl_seconds: DEFAULT_TTL_SECONDS,
        };
        let request = NextEpisodePrefetchRequest {
            encoded: "e30".to_string(),
            service: "torbox".to_string(),
            api_key: "secret".to_string(),
            imdb: "tt0903747".to_string(),
            season: 1,
            episode: 2,
            auto_fetch_enabled: true,
        };
        assert!(eligible(config, &request));
        assert!(!eligible(
            PrefetchConfig {
                worker_enabled: false,
                ..config
            },
            &request
        ));
        assert!(!eligible(
            config,
            &NextEpisodePrefetchRequest {
                auto_fetch_enabled: false,
                ..request.clone()
            }
        ));
        assert!(!eligible(
            config,
            &NextEpisodePrefetchRequest {
                service: "debridlink".to_string(),
                ..request.clone()
            }
        ));
        assert!(eligible(
            config,
            &NextEpisodePrefetchRequest {
                season: 0,
                ..request.clone()
            }
        ));
        assert!(!eligible(
            config,
            &NextEpisodePrefetchRequest {
                season: -1,
                ..request
            }
        ));
    }

    #[test]
    fn chave_usa_conta_digest_obra_e_episodio() {
        let account = account_scope(&Value::String("secret".to_string()));
        assert_ne!(account, "secret");
        assert_eq!(
            prefetch_key(&account, "tt0903747", 1, 2),
            format!("autofetch:v3:pf:{account}:tt0903747:1:2")
        );
    }
}
