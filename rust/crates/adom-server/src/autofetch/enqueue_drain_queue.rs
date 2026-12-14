//! Escrita da fila e rótulos do dreno — separado de `enqueue_drain.rs` pela
//! catraca de linhas (split mecânico, sem mudança de comportamento).

use adom_autofetch::v3::{DrainBlock, QueueCandidate, QueueV3};
use adom_core::SkipReason;

use crate::autofetch::Policy;

pub(super) fn persist(
    queue: &QueueV3<'_>,
    policy: Policy,
    scope: (&str, &str),
    search_key: &str,
    candidates: &[QueueCandidate],
    now_ms: i64,
) -> Result<(), String> {
    if candidates.is_empty() {
        queue.drop_queue(search_key)?;
        return Ok(());
    }
    queue
        .write_queue(
            search_key,
            candidates,
            policy.queue_ttl_seconds,
            policy.queue_depth,
            Some(scope),
            now_ms,
        )
        .map(|_| ())
}

pub(super) fn block_label(reason: DrainBlock) -> &'static str {
    match reason {
        DrainBlock::Disabled => "drain-disabled",
        DrainBlock::Paused => SkipReason::Paused.as_str(),
        DrainBlock::Empty => "empty",
        DrainBlock::NoAdapter => "no-adapter",
        DrainBlock::Budget => SkipReason::Budget.as_str(),
        DrainBlock::RdCooldown => "rd-cooldown",
        DrainBlock::Account => SkipReason::AccountGate.as_str(),
        DrainBlock::Refusals => "refusals",
    }
}
