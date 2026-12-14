//! Dreno do PRÓXIMO candidato de uma busca (o `drainNext` do Node).
//!
//! Chamado depois de um terminal do recheck (`dead`, parado ou progresso): uma
//! fila que só cresce nunca mais baixa nada. A decisão é PURA
//! (`adom_autofetch::v3::drain_next` + `finish_drain_selection`); aqui moram o
//! I/O e a fila, com a MESMA ordem do Node:
//!
//! 1. portões ANTES de tocar a fila (`DrainGates`);
//! 2. obsoleto sai (hash morto ou já aceito — o marker é a prova do aceite);
//! 3. hold ANTES do `enqueue`, marker só depois do aceite;
//! 4. aceito sai da fila; falha devolve o candidato na FRENTE (nunca se perde).
//!
//! Sem `searchKey`/escopo não há o que drenar: a resposta é vazia, sem escrita.

use adom_autofetch::v3::{
    drain_next, finish_drain_selection, marker_value, DrainBlock, DrainDecision, DrainGates,
    DrainNext, ObraLeaseV3, QueueCandidate, QueueV3,
};
use adom_index::NativeKv;

use std::collections::BTreeMap;

use super::enqueue::user_policy::{record, QualityGate};
use super::enqueue::{retention, Holds};
use super::recheck;
use super::Policy;

/// Resultado de um dreno: o que começou, o que bloqueou e o tamanho da fila.
/// `blocked`/`remaining` são diagnóstico: só o painel da leva do flip os lê.
#[allow(dead_code)]
#[derive(Debug, Default)]
pub(crate) struct DrainReport {
    pub(crate) started: Option<String>,
    /// Id da transferência do iniciado (vai para o lote do recheck).
    pub(crate) transfer: Option<String>,
    pub(crate) blocked: Option<&'static str>,
    pub(crate) remaining: usize,
}

/// Dreno com os fatos desta leva: conta (pelo memo KV de `pauseRefreshMs`) e
/// orçamento SÃO medidos; o cooldown do RD ainda não é (entra desbloqueado).
/// O que barra de verdade é a pausa, a fila vazia e o obsoleto.
#[allow(clippy::too_many_arguments)] // um dono por eixo: KV, réguas, hold, pausa, adaptador, escopo, busca, relógio
pub(crate) async fn drain_one(
    kv: &NativeKv,
    policy: Policy,
    holds: &Holds,
    paused: bool,
    debrid: &dyn adom_autofetch::v3::AutofetchDebrid<Error = String>,
    scope: &str,
    search_key: &str,
    now_ms: i64,
) -> Result<DrainReport, String> {
    let Some((adapter, account)) = scope.split_once(':') else {
        return Ok(DrainReport::default());
    };
    if adapter.is_empty() || account.is_empty() {
        return Ok(DrainReport::default());
    }
    let live_policy = super::enqueue::gates::LivePolicy::load(kv, adapter, now_ms)?;
    if !live_policy.queue_enabled || live_policy.queue_depth == 0 {
        return Ok(DrainReport {
            blocked: Some("drain-disabled"),
            ..DrainReport::default()
        });
    }
    let mut policy = policy;
    policy.queue_depth = live_policy.queue_depth;
    let queue = QueueV3::new(kv);
    let queue_items = queue.read_queue(search_key, now_ms)?;
    // Fila vazia encerra ANTES da sonda de conta e do orçamento: o report é o
    // MESMO que o `drain_next` produziria (ordem dos portões: disabled →
    // paused → empty), sem escrita na fila e sem HTTP pago à toa.
    if queue_items.is_empty() {
        let reason = match (search_key.is_empty(), paused) {
            (true, _) => DrainBlock::Disabled,
            (_, true) => DrainBlock::Paused,
            _ => DrainBlock::Empty,
        };
        return Ok(DrainReport {
            blocked: Some(block_label(reason)),
            ..DrainReport::default()
        });
    }
    // Teto por qualidade e `dubbedOnly` do lote (a política do último aceite).
    let mut quality = QualityGate::load(kv, None, (adapter, account), search_key, now_ms)?;
    // Conta pelo MESMO memo KV do enqueue (`account::gate_usage`): cada HTTP à
    // conta que pode ser memo é uma pergunta paga duas vezes. Erro/None =
    // fail-open (`account_is_blocked` sem medição não bloqueia); erro nunca vira
    // memo.
    let used =
        super::enqueue::account::gate_usage(kv, adapter, account, debrid, &live_policy, now_ms)
            .await;
    let account_blocked = super::enqueue::gates::account_is_blocked(used, live_policy.pause_at);
    let budget_blocked = super::enqueue::gates::budget_count(kv, adapter, account, now_ms)?
        >= live_policy.hourly_limit;
    let gates = DrainGates {
        search_key_present: !search_key.is_empty(),
        queue_enabled: true,
        paused,
        adapter_available: true,
        budget_blocked,
        rd_cooldown: false,
        account_blocked,
        refusals: 0,
        max_refusals: 3,
    };
    // Teto por obra (`takeDrainCandidate`): obra cheia ADIA o candidato.
    let obra_cfg = super::enqueue::obra::live_config(&live_policy);
    let selected = drain_next::<ObraLeaseV3, String>(
        &gates,
        queue_items,
        |candidate| {
            Ok(quality.obsolete(candidate)
                || queue.is_dead(adapter, account, &candidate.info_hash, now_ms)?
                || queue
                    .marker(adapter, account, &candidate.info_hash, now_ms)?
                    .is_some())
        },
        |candidate| Ok(quality.defers(candidate)),
        |candidate| {
            obra::reserve(
                holds,
                kv,
                &obra_cfg,
                (adapter, account),
                search_key,
                candidate,
                now_ms,
            )
        },
    )?;
    let selection = match selected {
        DrainNext::Blocked { reason, queue } => {
            return Ok(DrainReport {
                blocked: Some(block_label(reason)),
                remaining: queue.len(),
                ..DrainReport::default()
            })
        }
        DrainNext::Selected(selection) => selection,
    };
    match finish_drain_selection(*selection, true, true) {
        DrainDecision::Start {
            candidate,
            remaining,
            lease,
        } => {
            let started = start(
                kv,
                &queue,
                policy,
                holds,
                debrid,
                (adapter, account),
                search_key,
                (&candidate, &lease),
                remaining,
                (live_policy.hourly_limit, live_policy.obra_ttl_seconds),
                now_ms,
            )
            .await;
            // Qualquer saída sem aceite devolve a vaga (o commit já a soltou).
            if !matches!(&started, Ok(report) if report.started.is_some()) {
                obra::release(holds, &lease);
            }
            let started = started?;
            if let Some(hash) = started.started.clone() {
                // Como o `drainNext` do TS (`lot.hashes.add`): o iniciado entra
                // no recheck — sem isso a morte dele nunca era vista.
                let enqueued = [(hash, started.transfer.clone())];
                recheck::schedule(
                    kv,
                    policy,
                    search_key,
                    (adapter, account),
                    &enqueued,
                    &BTreeMap::new(),
                    now_ms,
                )?;
                let mut accepted = BTreeMap::new();
                quality.accept_queued(&candidate, &mut accepted);
                record(kv, policy, search_key, quality.user(), &accepted, now_ms)?;
            }
            Ok(started)
        }
        DrainDecision::Empty { remaining } => {
            persist(
                &queue,
                policy,
                (adapter, account),
                search_key,
                &remaining,
                now_ms,
            )?;
            Ok(DrainReport {
                blocked: Some("empty"),
                remaining: remaining.len(),
                ..DrainReport::default()
            })
        }
        DrainDecision::Requeue {
            queue: rest, lease, ..
        } => {
            obra::release(holds, &lease);
            persist(
                &queue,
                policy,
                (adapter, account),
                search_key,
                &rest,
                now_ms,
            )?;
            Ok(DrainReport {
                blocked: Some("requeue"),
                remaining: rest.len(),
                ..DrainReport::default()
            })
        }
        DrainDecision::InvalidSelection { queue: rest } => {
            persist(
                &queue,
                policy,
                (adapter, account),
                search_key,
                &rest,
                now_ms,
            )?;
            Ok(DrainReport {
                blocked: Some("invalid-selection"),
                remaining: rest.len(),
                ..DrainReport::default()
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn start(
    kv: &NativeKv,
    queue: &QueueV3<'_>,
    policy: Policy,
    holds: &Holds,
    debrid: &dyn adom_autofetch::v3::AutofetchDebrid<Error = String>,
    scope: (&str, &str),
    search_key: &str,
    (candidate, lease): (&QueueCandidate, &ObraLeaseV3),
    remaining: Vec<QueueCandidate>,
    (hourly_limit, obra_ttl_seconds): (usize, i64),
    now_ms: i64,
) -> Result<DrainReport, String> {
    let (adapter, account) = scope;
    // Hold ANTES do enqueue: hold é por conta e somente quem o adquiriu pode
    // disparar ou soltar. Se já existe, a fila conserva a cabeça.
    if !holds.acquire(account, &candidate.info_hash) {
        let mut next = Vec::with_capacity(remaining.len() + 1);
        next.push(candidate.clone());
        next.extend(remaining);
        persist(queue, policy, scope, search_key, &next, now_ms)?;
        return Ok(DrainReport {
            blocked: Some("in-flight"),
            remaining: next.len(),
            ..DrainReport::default()
        });
    }
    // Hold DURÁVEL antes do enqueue (`held.hold` do dreno no TS): é o que a
    // limpeza da checagem lê; sem ele o download drenado era apagado da conta.
    if let Err(err) = retention::hold(
        kv,
        account,
        &candidate.info_hash,
        policy.marker_ttl_seconds,
        now_ms,
    ) {
        holds.release(account, &candidate.info_hash);
        return Err(format!("hold durável: {err}"));
    }
    match super::enqueue::gates::reserve_budget(kv, adapter, account, hourly_limit, now_ms) {
        Ok(true) => {}
        Ok(false) => {
            retention::release(kv, account, &candidate.info_hash);
            holds.release(account, &candidate.info_hash);
            let mut next = Vec::with_capacity(remaining.len() + 1);
            next.push(candidate.clone());
            next.extend(remaining);
            persist(queue, policy, scope, search_key, &next, now_ms)?;
            return Ok(DrainReport {
                blocked: Some("budget"),
                remaining: next.len(),
                ..DrainReport::default()
            });
        }
        Err(err) => {
            retention::release(kv, account, &candidate.info_hash);
            holds.release(account, &candidate.info_hash);
            return Err(err);
        }
    }
    let outcome = debrid.enqueue(candidate).await;
    let transfer = match &outcome {
        Ok(evidence) if evidence.accepted => evidence.transfer_id.clone(),
        _ => None,
    };
    let started = matches!(&outcome, Ok(evidence) if evidence.accepted);
    if started {
        if let Err(err) = queue.set_marker(
            adapter,
            account,
            &candidate.info_hash,
            &marker_value(
                true,
                transfer.as_deref(),
                obra::marker_meta(adapter, candidate, lease, now_ms).as_ref(),
                now_ms,
            ),
            policy.marker_ttl_seconds,
            now_ms,
        ) {
            holds.release(account, &candidate.info_hash);
            return Err(err);
        }
        let committed = obra::commit(
            holds,
            kv,
            lease,
            candidate,
            transfer.as_deref(),
            obra_ttl_seconds,
            now_ms,
        );
        if let Err(err) = committed {
            holds.release(account, &candidate.info_hash);
            return Err(err);
        }
        retention::protect_br(
            kv,
            adapter,
            account,
            &candidate.info_hash,
            &retention::BrFacts {
                pool_br: candidate.pool.as_deref() == Some("br"),
                br: candidate.br == Some(true),
                dubbed: candidate.dubbed == Some(true) || candidate.bank_dub == Some(true),
                lied: candidate.lied == Some(true),
            },
            now_ms,
        );
    } else {
        retention::release(kv, account, &candidate.info_hash);
    }
    holds.release(account, &candidate.info_hash);
    let mut next = Vec::with_capacity(remaining.len() + 1);
    if !started {
        next.push(candidate.clone());
    }
    next.extend(remaining);
    persist(queue, policy, scope, search_key, &next, now_ms)?;
    Ok(DrainReport {
        started: started.then(|| candidate.info_hash.clone()),
        transfer: transfer.filter(|_| started),
        blocked: (!started).then_some("enqueue-error"),
        remaining: next.len(),
    })
}

#[path = "enqueue_drain_queue.rs"]
mod queue_io;
use queue_io::{block_label, persist};

#[path = "enqueue_drain_obra.rs"]
mod obra;

// Memo da conta e early-return da fila vazia: arquivo próprio pela catraca.
#[cfg(test)]
#[path = "enqueue_drain_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "enqueue_drain_obra_tests.rs"]
mod obra_tests;
