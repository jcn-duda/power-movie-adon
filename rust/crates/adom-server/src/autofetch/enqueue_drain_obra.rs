//! Teto por OBRA no dreno da fila — a parte do `takeDrainCandidate`/`drainNext`
//! do TS (`autofetch-drain.ts:49`, `autofetch-recheck.ts:145-160`) que o porte
//! deixou de fora: o dreno reserva a vaga da obra ANTES de iniciar, o aceite
//! grava o registro (`commitObra`) e o marker da AllDebrid leva a meta da
//! evicção (`evictMarkerMeta`).
//!
//! Sem isso (medido em 2026-12-14 no container local) o dreno iniciava
//! downloads acima do teto da obra, o registro `autofetch:v3:o:` nunca via o
//! que saiu da fila e o marker ficava `{id}` — a evicção F6 recusa marker sem
//! `obra` (`evict-no-marker`), então o fallback drenado nunca saía da conta.
//!
//! A identidade é a MESMA do aceite imediato (`enqueue_obra::identity`): sem
//! tipo explícito, episódio vazio no pack. Por isso o lote e o dreno da mesma
//! obra dividem a vaga e caem na mesma chave do registro.

use adom_autofetch::v3::{Number, ObraLeaseV3, ObraReservationInput, QueueCandidate};
use adom_core::{ObraIdentityInput, ObraLiveConfig, ObraRecordEntry};
use adom_index::NativeKv;
use serde_json::{json, Value};

use crate::autofetch::enqueue::obra::valid_imdb;
use crate::autofetch::enqueue::Holds;

fn number(value: Option<&Number>) -> Option<f64> {
    value.and_then(|number| number.0.as_f64())
}

fn is_pack(candidate: &QueueCandidate) -> bool {
    candidate.is_pack == Some(true)
}

/// Primeira linha do rótulo (`String(next.title || next.name || '').split('\n')[0]`).
fn first_line(candidate: &QueueCandidate) -> String {
    candidate
        .title
        .as_deref()
        .filter(|title| !title.is_empty())
        .or(candidate.name.as_deref())
        .unwrap_or("")
        .split('\n')
        .next()
        .unwrap_or("")
        .chars()
        .take(120)
        .collect()
}

/// `reserveObra` do dreno (`autofetch-drain.ts:89-102`): pack usa a identidade
/// da TEMPORADA; `rare`/`slotLimit` preservam o teto do pool seeds.
pub(super) fn reservation(
    scope: (&str, &str),
    search_key: &str,
    candidate: &QueueCandidate,
) -> ObraReservationInput {
    let (adapter, account) = scope;
    ObraReservationInput {
        identity: ObraIdentityInput {
            adapter_id: adapter.to_string(),
            account: account.to_string(),
            type_: None,
            imdb_id: candidate.imdb_id.clone().filter(|id| !id.is_empty()),
            season: number(candidate.season.as_ref()),
            episode: if is_pack(candidate) {
                None
            } else {
                number(candidate.episode.as_ref())
            },
            is_pack: is_pack(candidate),
            search_key: Some(search_key.to_string()).filter(|key| !key.is_empty()),
        },
        pool: candidate.pool.clone().unwrap_or_default(),
        hash: candidate.info_hash.clone(),
        rare: candidate.rare == Some(true),
        slot_limit: number(candidate.slot_limit.as_ref()),
        quality: candidate.quality.clone(),
    }
}

/// Toma a vaga. `None` = teto da obra fechado nesta janela: o candidato fica
/// ADIADO na fila (a seleção pura o devolve à frente), nunca descartado.
#[allow(clippy::too_many_arguments)] // um dono por eixo: hold, KV, régua, escopo, busca, candidato, relógio
pub(super) fn reserve(
    holds: &Holds,
    kv: &NativeKv,
    cfg: &ObraLiveConfig,
    scope: (&str, &str),
    search_key: &str,
    candidate: &QueueCandidate,
    now_ms: i64,
) -> Result<Option<ObraLeaseV3>, String> {
    let input = reservation(scope, search_key, candidate);
    holds.obra().reserve_input(kv, &input, cfg, now_ms)
}

/// Devolve a vaga quando o dreno desiste (hold em voo, orçamento, recusa ou
/// erro do serviço). Idempotente.
pub(super) fn release(holds: &Holds, lease: &ObraLeaseV3) {
    holds.obra().release(lease);
}

/// `commitObra` do aceite drenado, com o TTL da JANELA (`autoFetchTtl`).
pub(super) fn commit(
    holds: &Holds,
    kv: &NativeKv,
    lease: &ObraLeaseV3,
    candidate: &QueueCandidate,
    transfer_id: Option<&str>,
    ttl_seconds: i64,
    now_ms: i64,
) -> Result<bool, String> {
    let entry = ObraRecordEntry {
        hash: candidate.info_hash.clone(),
        pool: candidate.pool.clone().unwrap_or_default(),
        accepted_at: 0.0,
        title: Some(first_line(candidate)).filter(|title| !title.is_empty()),
        br: candidate.br == Some(true),
        dubbed: candidate.dubbed == Some(true),
        id: transfer_id.map(str::to_string),
        quality: candidate.quality.clone(),
        overflow: false,
    };
    holds.obra().commit(kv, lease, &entry, ttl_seconds, now_ms)
}

/// `evictMarkerMeta` do dreno: SÓ AllDebrid com IMDb válido e obra conhecida
/// (é o único consumidor, a evicção F6). O `obra` é o digest do lease, o mesmo
/// da chave do registro.
pub(super) fn marker_meta(
    adapter: &str,
    candidate: &QueueCandidate,
    lease: &ObraLeaseV3,
    now_ms: i64,
) -> Option<Value> {
    let imdb = candidate.imdb_id.as_deref().unwrap_or("");
    if adapter != "alldebrid" || lease.digest.is_empty() || !valid_imdb(imdb) {
        return None;
    }
    Some(json!({
        "pool": candidate.pool.clone().unwrap_or_default(),
        "obra": lease.digest,
        "acceptedAt": now_ms,
        "title": first_line(candidate),
        "br": candidate.br == Some(true),
        "dubbed": candidate.dubbed == Some(true),
    }))
}
