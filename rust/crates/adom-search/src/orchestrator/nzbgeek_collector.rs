//! Collect nativo via `adom_sources::NzbgeekClient`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use adom_core::looks_pt_br;
use adom_sources::{
    now_ms, NzbgeekClient, NzbgeekMediaType, NzbgeekOutcome, NzbgeekRawItem, NzbgeekSearchArgs,
    RawStore, NZBGEEK_ID,
};

use crate::internal_types::TaskScope;
use crate::orchestrator::collect::{CollectBatch, CollectJob, Collector};
use crate::orchestrator::live_state::LiveBatchState;
use crate::raw_item::{known_size, RawItem};

pub fn try_nzbgeek_collector_from_env(
    raw_store: Option<Arc<dyn RawStore>>,
) -> Option<NzbgeekCollector> {
    match NzbgeekCollector::from_env(raw_store) {
        Ok(c) => Some(c),
        Err(err) => {
            eprintln!("[nzb] NZBGeek indisponível: {err}");
            None
        }
    }
}

pub struct NzbgeekCollector {
    client: NzbgeekClient,
    raw_store: Option<Arc<dyn RawStore>>,
}

impl NzbgeekCollector {
    pub fn new(client: NzbgeekClient, raw_store: Option<Arc<dyn RawStore>>) -> Self {
        Self { client, raw_store }
    }

    pub fn from_env(raw_store: Option<Arc<dyn RawStore>>) -> Result<Self, String> {
        Ok(Self::new(NzbgeekClient::from_env()?, raw_store))
    }

    pub fn client(&self) -> &NzbgeekClient {
        &self.client
    }
}

fn live_state(failed: bool, empty: bool) -> LiveBatchState {
    let mut state = LiveBatchState::default();
    if failed {
        state.failed.insert(NZBGEEK_ID.to_string());
    }
    if empty {
        state.empty.insert(NZBGEEK_ID.to_string());
    }
    state
}

/// Grupo em que a NZBGeek consulta: o BR prioritário (ou o único, `All`).
/// No índice coberto a primeira resposta só espera o grupo prioritário — no
/// global o Usenet só chegava na 2ª busca (medido em 2026-12-15: 0,2–1,1 s por
/// consulta, cabe no prazo). Fora do global para consultar UMA vez por busca:
/// cada `t=movie` gasta a cota diária do operador.
fn runs_in_scope(scope: TaskScope) -> bool {
    !matches!(scope, TaskScope::Nonpriority)
}

impl Collector for NzbgeekCollector {
    fn collect<'a>(
        &'a self,
        job: CollectJob,
    ) -> Pin<Box<dyn Future<Output = Result<CollectBatch, String>> + Send + 'a>> {
        Box::pin(async move {
            if job.late_sweep || !runs_in_scope(job.scope) {
                return Ok(CollectBatch {
                    items: Vec::new(),
                    partial: false,
                    live: Some(LiveBatchState::default()),
                });
            }
            if !job.wants(NZBGEEK_ID) {
                return Ok(CollectBatch {
                    items: Vec::new(),
                    partial: false,
                    live: Some(LiveBatchState::default()),
                });
            }
            let media_type = if job.kind == "series" {
                NzbgeekMediaType::Series
            } else {
                NzbgeekMediaType::Movie
            };
            // Nome PURO da obra: o cliente acrescenta `SxxEyy` sozinho. A
            // `job.query` de série já vem como "Nome S01E02" e, repassada,
            // virava "Nome S01E02 S01E02" — o NZBGeek devolvia 0.
            let title = job
                .names
                .first()
                .filter(|name| !name.trim().is_empty())
                .cloned()
                .or_else(|| (!job.query.trim().is_empty()).then(|| job.query.clone()));
            let now = now_ms();
            let timeout_override_ms =
                (job.deadline_at > now).then(|| (job.deadline_at - now) as u64);
            let args = NzbgeekSearchArgs {
                media_type,
                imdb_id: job.imdb_id.clone(),
                title,
                season: job.season.and_then(|s| u32::try_from(s).ok()),
                episode: job.episode.and_then(|e| u32::try_from(e).ok()),
                timeout_override_ms,
            };
            let outcome = self
                .client
                .search_outcome(&args, self.raw_store.as_deref())
                .await;
            match outcome {
                NzbgeekOutcome::Items(items) => {
                    let live = if items.is_empty() {
                        live_state(false, true)
                    } else {
                        live_state(false, false)
                    };
                    let mapped = items.into_iter().map(raw_from_nzbgeek).collect();
                    Ok(CollectBatch {
                        items: mapped,
                        partial: false,
                        live: Some(live),
                    })
                }
                NzbgeekOutcome::Disabled
                | NzbgeekOutcome::MissingKey
                | NzbgeekOutcome::BlockedUrl
                | NzbgeekOutcome::QuotaExceeded => Ok(CollectBatch {
                    items: Vec::new(),
                    partial: false,
                    live: Some(LiveBatchState::default()),
                }),
                NzbgeekOutcome::BreakerOpen | NzbgeekOutcome::Failed => Ok(CollectBatch {
                    items: Vec::new(),
                    partial: false,
                    live: Some(live_state(true, false)),
                }),
            }
        })
    }
}

pub fn raw_from_nzbgeek(item: NzbgeekRawItem) -> RawItem {
    let is_br = looks_pt_br(&item.title);
    RawItem {
        title: Some(item.title),
        nzb_id: Some(item.guid.clone()),
        guid: Some(item.guid),
        published_at: item.published_at,
        size_bytes: known_size(item.size_bytes),
        indexer: Some(NZBGEEK_ID.to_string()),
        is_br,
        ..RawItem::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consulta_no_grupo_prioritario_e_uma_vez_so() {
        assert!(runs_in_scope(TaskScope::Priority));
        assert!(runs_in_scope(TaskScope::All));
        assert!(!runs_in_scope(TaskScope::Nonpriority));
    }

    #[test]
    fn raw_from_nzbgeek_marca_nzb_id_e_is_br() {
        let item = raw_from_nzbgeek(NzbgeekRawItem {
            title: "Filme.2024.1080p.DUAL.DUBLADO".into(),
            guid: "a08d5e832204d168af67d033ae7e2236".into(),
            size_bytes: Some(2_000_000_000.0),
            published_at: None,
        });
        assert!(item.is_nzb());
        assert!(item.is_br);
        assert_eq!(item.indexer.as_deref(), Some("nzbgeek"));
        assert_eq!(
            item.nzb_id.as_deref(),
            Some("a08d5e832204d168af67d033ae7e2236")
        );
    }
}
