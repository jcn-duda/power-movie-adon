//! Montagem dos coletores NATIVOS do `/stream`.
//!
//! As cinco fontes migradas são tentadas SEMPRE — `jackett`, `prowlarr`,
//! `torrentio`, `bludv`, `mico` — e a lista devolvida é a UNIÃO do que montou.
//! Não há mais env de seleção de fontes: fonte que falha no boot loga e
//! fica fora, e quem chama decide se ainda há coleta possível (lista vazia =
//! boot do gateway falha, sem queda silenciosa).
//!
//! Múltiplas fontes são compostas por [`super::CompositeCollector`], que
//! executa todas em paralelo e combina os lotes.

use std::sync::Arc;

use adom_sources::RawStore;

use super::bludv_collector::try_bludv_collector_from_env_with_store;
use super::collect::Collector;
use super::jackett_collector::try_jackett_collector_from_env;
use super::mico_collector::try_mico_collector_from_env;
use super::nzbgeek_collector::try_nzbgeek_collector_from_env;
use super::prowlarr_collector::try_prowlarr_collector_from_env;
use super::torrentio_collector::try_torrentio_collector_from_env;

/// Coletores nativos que montaram, na ordem fixa das fontes.
///
/// `raw_store` é o `raw:v1` (`cache.db` do Node) injetado só no BLUDV; as
/// outras fontes ignoram o parâmetro. Cada `try_*` loga a própria falha de
/// boot — aqui não há mais token de skip nem seleção por env.
pub fn try_native_collectors_with_bludv_store(
    raw_store: Option<Arc<dyn RawStore>>,
) -> Vec<Arc<dyn Collector>> {
    try_native_collectors_split(raw_store).0
}

/// Coletores gerais + coletor Usenet separado para a via instantânea.
pub type SplitCollectors = (Vec<Arc<dyn Collector>>, Option<Arc<dyn Collector>>);

/// Mesma lista, mais o coletor Usenet à parte (o MESMO `Arc` que está na
/// lista): a via instantânea o consulta sozinho antes de responder.
pub fn try_native_collectors_split(raw_store: Option<Arc<dyn RawStore>>) -> SplitCollectors {
    let mut native: Vec<Arc<dyn Collector>> = Vec::new();
    if let Some(collector) = try_jackett_collector_from_env() {
        native.push(Arc::new(collector));
    }
    if let Some(collector) = try_prowlarr_collector_from_env() {
        native.push(Arc::new(collector));
    }
    if let Some(collector) = try_torrentio_collector_from_env() {
        native.push(Arc::new(collector));
    }
    if let Some(collector) = try_bludv_collector_from_env_with_store(raw_store.clone()) {
        native.push(Arc::new(collector));
    }
    if let Some(collector) = try_mico_collector_from_env() {
        native.push(Arc::new(collector));
    }
    let mut usenet: Option<Arc<dyn Collector>> = None;
    if let Some(collector) = try_nzbgeek_collector_from_env(raw_store) {
        let collector: Arc<dyn Collector> = Arc::new(collector);
        usenet = Some(collector.clone());
        native.push(collector);
    }
    (native, usenet)
}
