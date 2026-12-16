//! Marca os itens cujo hash o acervo já aprovou em outras obras — a evidência do
//! corte de magnet alheio do núcleo (`RelevanceRejectReason::ForeignMagnet`).
//!
//! Só filme: em série o hash se repete de forma legítima (pack, spin-off), e a
//! medição do corte foi feita só em filme. Banco fora ou sem linha não marca:
//! nesse caso a lista segue sem o corte, em vez de perder item bom.

use std::borrow::Cow;

use super::file_sizes::hashes_of;
use super::index_source::MagnetBankSource;
use super::meta::SearchMeta;
use crate::raw_item::RawItem;

pub(super) fn mark_shared_works<'a>(
    bank: Option<&dyn MagnetBankSource>,
    items: &'a [RawItem],
    meta: &SearchMeta,
    min_works: i64,
) -> Cow<'a, [RawItem]> {
    let Some(bank) = bank.filter(|_| min_works > 0 && meta.season.is_none()) else {
        return Cow::Borrowed(items);
    };
    let hashes = hashes_of(items);
    if hashes.is_empty() {
        return Cow::Borrowed(items);
    }
    let counts = bank.other_works_passed(&hashes, &meta.imdb_id);
    if !counts.values().any(|works| *works >= min_works) {
        return Cow::Borrowed(items);
    }
    let mut out = items.to_vec();
    for item in &mut out {
        item.shared_by_other_works = counts
            .get(&item.hash())
            .is_some_and(|works| *works >= min_works);
    }
    Cow::Owned(out)
}

/// Herança do `_bankDub` pelo item VIVO de mesmo hash. A reserva 📦 homônima
/// sai do lote (o vivo é a autoridade), e com ela sumia o que o acervo sabe do
/// hash: o post BR "[1080p BLU-RAY DUBLADO]" republicado por um indexer global
/// como "PORTUGUESE 1080p BluRay" ficava fora do pool BR do Chupim (Chico
/// Xavier, 2026-12-15). A marca só alimenta origem e `_bankDub`, com as guardas
/// da reserva (`audio_proof`); o filtro de título continua lendo `is_br`.
pub(super) fn mark_bank_br_dub<'a>(
    bank: Option<&dyn MagnetBankSource>,
    items: &'a [RawItem],
) -> Cow<'a, [RawItem]> {
    let Some(bank) = bank else {
        return Cow::Borrowed(items);
    };
    let hashes: Vec<String> = items
        .iter()
        .filter(|item| !item.from_fallback)
        .map(RawItem::hash)
        .filter(|hash| !hash.is_empty())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if hashes.is_empty() {
        return Cow::Borrowed(items);
    }
    let marked = bank.br_dubbed_many(&hashes);
    if marked.is_empty() {
        return Cow::Borrowed(items);
    }
    let mut out = items.to_vec();
    for item in out.iter_mut().filter(|item| !item.from_fallback) {
        item.bank_br_dub = marked.contains(&item.hash());
    }
    Cow::Owned(out)
}

#[cfg(test)]
#[path = "shared_works_tests.rs"]
mod shared_works_tests;

#[cfg(test)]
#[path = "bank_br_dub_tests.rs"]
mod bank_br_dub_tests;
