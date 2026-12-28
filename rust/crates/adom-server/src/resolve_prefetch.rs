//! Contrato da tarefa de prefetch E+1 disparada pelo play.

use adom_core::PlayHint;
use adom_search::ResolvePlay;
use axum::body::Body;
use http::{Response, StatusCode};

use crate::resolve_hint::hint_imdb;
use crate::resolve_native::{DebridConfig, NativeContext};

#[derive(Clone)]
pub(crate) struct NextEpisodePrefetchRequest {
    pub encoded: String,
    pub service: String,
    pub api_key: String,
    pub imdb: String,
    pub season: i64,
    pub episode: i64,
    pub auto_fetch_enabled: bool,
}

/// Agendamento não bloqueante; a implementação põe a coleta em uma task.
pub(crate) trait NextEpisodePrefetch: Send + Sync {
    fn schedule(&self, request: NextEpisodePrefetchRequest);
}

pub(crate) fn schedule_after_redirect(
    ctx: &NativeContext,
    response: &Response<Body>,
    play: &ResolvePlay,
    config: &DebridConfig,
    hint: &PlayHint,
) {
    if response.status() != StatusCode::FOUND || !ctx.is_get {
        return;
    }
    let (Some(prefetch), Some(season), Some(episode)) =
        (ctx.prefetch.as_ref(), hint.season, hint.episode)
    else {
        return;
    };
    let imdb = hint_imdb(&play.hint);
    let Some(next_episode) = episode.checked_add(1) else {
        return;
    };
    if !imdb.starts_with("tt") || season < 0 || episode <= 0 {
        return;
    }
    prefetch.schedule(NextEpisodePrefetchRequest {
        encoded: play.encoded.clone().unwrap_or_default(),
        service: config.service.clone(),
        api_key: config.api_key.clone(),
        imdb,
        season,
        episode: next_episode,
        auto_fetch_enabled: config.auto_fetch_br,
    });
}
