//! Busca em fundo do episódio seguinte, solicitada somente pelo play.

use crate::request::{encoded_for_internal, request_cache_key};

use super::finish::SearchInput;
use super::respond::now_ms;
use super::respond::{as_ms, StreamRequest};
use super::Orchestrator;

impl Orchestrator {
    pub(super) async fn run_background_search(&self, input: SearchInput) {
        let key = input.key.clone();
        self.in_flight
            .coalesce(&key, || {
                let this = self.clone();
                async move { this.run_search(input).await }
            })
            .await;
    }

    /// Busca E+1 com a mesma config de instalação do play. O caller já faz o
    /// gatilho em tarefa própria; esta função mantém SWR/fence/coalescing e não
    /// cria uma segunda cadeia de prefetch.
    pub async fn prefetch_episode(&self, encoded: String, imdb: String, season: i64, episode: i64) {
        let req = StreamRequest {
            kind: "series".to_string(),
            id: format!("{imdb}:{season}:{episode}"),
            encoded: Some(encoded),
            ..StreamRequest::default()
        };
        let options = self.resolve_options(&req.encoded);
        let key = request_cache_key(&req.kind, &req.id, &self.key_options(&options));
        let now = now_ms();
        let (hit, fence) = self
            .store
            .get_fenced(&key, self.config.stale_grace_seconds, as_ms(now));
        if hit.is_some_and(|hit| !hit.stale) {
            return;
        }
        if self.config.live_slots.is_pending(&key) {
            return;
        }
        eprintln!(
            "[search] prefetch E+1 iniciando imdb={} S{:02}E{:02}",
            imdb, season, episode
        );
        let input = SearchInput {
            kind: req.kind.clone(),
            id: req.id.clone(),
            encoded: Some(encoded_for_internal(req.encoded.as_deref())),
            prefix: req.prefix(),
            options,
            key: key.clone(),
            now_ms: now,
            deadline_at: None,
            fence,
        };
        self.run_background_search(input).await;
    }
}
