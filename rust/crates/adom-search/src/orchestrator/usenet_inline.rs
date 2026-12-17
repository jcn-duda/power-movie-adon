//! Consulta Usenet da via instantânea: só a NZBGeek, com teto, antes de
//! responder. A via instantânea não espera nenhuma fonte ao vivo e o Usenet
//! (que não mora no índice nem no banco de magnets) só aparecia na 2ª busca.

use adom_sources::NZBGEEK_ID;

use crate::raw_item::RawItem;

use super::collect::{plan_jobs, RequestSelection};
use super::finish::SearchInput;
use super::meta::SearchMeta;
use super::respond::now_ms;
use super::Orchestrator;

/// Teto efetivo: o menor entre o do operador e o que sobra da coleta.
pub(super) fn usenet_cap_ms(cap_ms: i64, budget_ms: i64) -> Option<u64> {
    let cap = cap_ms.min(budget_ms);
    (cap_ms > 0 && cap > 0).then_some(cap as u64)
}

impl Orchestrator {
    /// Itens da NZBGeek para a resposta da via instantânea. Vazio quando o
    /// usuário não ligou o Usenet, sem coletor, sem prazo ou no estouro do
    /// teto (o tail continua e o Usenet entra pela promoção tardia).
    pub(super) async fn usenet_inline(
        &self,
        input: &SearchInput,
        meta: &SearchMeta,
    ) -> Vec<RawItem> {
        let Some(usenet) = self.usenet.clone() else {
            return Vec::new();
        };
        let budget = self
            .config
            .budgets
            .collection_budget(input.deadline_at, now_ms());
        let Some(cap) = usenet_cap_ms(self.config.nzb_inline_max_ms, budget) else {
            return Vec::new();
        };
        let mut selection =
            RequestSelection::from_options(&input.options, self.config.mico_default);
        if selection.debrid_service.is_empty() {
            selection.debrid_service = self
                .debrid_context(input, None)
                .service
                .trim()
                .to_ascii_lowercase();
        }
        let deadline = now_ms() + cap as i64;
        let Some(mut job) = plan_jobs(
            &self.config,
            meta,
            &input.kind,
            input.encoded.as_deref(),
            deadline,
            &selection,
        )
        .into_iter()
        .next() else {
            return Vec::new();
        };
        if !job.wants(NZBGEEK_ID) {
            return Vec::new();
        }
        job.deadline_at = deadline;
        let fut = usenet.collect(job);
        match tokio::time::timeout(std::time::Duration::from_millis(cap), fut).await {
            Ok(Ok(batch)) => batch.items.into_iter().filter(RawItem::is_nzb).collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::usenet_cap_ms;

    #[test]
    fn teto_e_o_menor_e_zero_desliga() {
        assert_eq!(usenet_cap_ms(2000, 9000), Some(2000));
        assert_eq!(usenet_cap_ms(2000, 800), Some(800));
        assert_eq!(usenet_cap_ms(0, 9000), None);
        assert_eq!(usenet_cap_ms(2000, 0), None);
        assert_eq!(usenet_cap_ms(2000, -5), None);
    }
}
