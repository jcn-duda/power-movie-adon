//! Último recurso do Chupim: o filme que só existe em torrent sem resolução no
//! nome ("Night Life 1989 mp4").
//!
//! A régua do pool `seeds` recusa qualidade desconhecida — protege contra
//! arquivo ruim, mas filme antigo e raro muitas vezes não tem OUTRO nome, e a
//! obra nunca ficava pronta (Night Life 1989, 2026-12-28). Só entra UM, e só
//! quando o lote não oferece mais nada: nenhum dublado, nada em cache, nenhum
//! candidato com resolução aceita. Piso de seeders, teto de tamanho e o veto a
//! REMUX e a cópia de cinema continuam valendo; série fica de fora (pack sem
//! resolução é grande e ambíguo demais para um palpite).
//!
//! Rollback: `DEBRID_AUTO_FETCH_SEEDS_UNKNOWN_QUALITY=false`.

use adom_autofetch::v3::CascadePool;
use adom_core::{quality_from_title, source_from_title, UNKNOWN_QUALITY};

use super::super::gates::LivePolicy;
use super::fits_as;
use crate::autofetch::enqueue_items::Item;

const ENV: &str = "DEBRID_AUTO_FETCH_SEEDS_UNKNOWN_QUALITY";

pub(super) fn enabled() -> bool {
    enabled_from(std::env::var(ENV).ok().as_deref())
}

/// Ausente ou vazio = ligado; só o literal `true` liga (a régua dos vizinhos).
fn enabled_from(raw: Option<&str>) -> bool {
    raw.is_none_or(|value| value.is_empty() || value == "true")
}

fn unknown_quality(item: &Item) -> bool {
    match item
        .quality
        .as_deref()
        .filter(|quality| !quality.is_empty())
    {
        Some(quality) => quality == UNKNOWN_QUALITY,
        None => quality_from_title(&item.label()) == UNKNOWN_QUALITY,
    }
}

/// Por que ESTE candidato não serve; `None` = serve.
fn refusal(item: &Item, live: &LivePolicy) -> Option<&'static str> {
    if !unknown_quality(item) {
        return Some("qualidade");
    }
    if source_from_title(&item.label()) == "CAM" {
        return Some("cam");
    }
    if item.waived || item.seeders.unwrap_or(0) < live.min_seeders.max(1) {
        return Some("seeders");
    }
    (!fits_as(item, live, Some("SD"))).then_some("tamanho/remux")
}

/// O maior candidato sem resolução, ou o motivo de não haver. `items` =
/// universo vivo do lote (sem `adrm` e sem morto): qualquer dublado nele fecha
/// a porta. O maior vence porque, sem resolução, tamanho é o único sinal de
/// imagem: o mp4 de 0,26 GB tinha mais seeders que o Mkv de 1,46 GB.
pub(super) fn choose<'a>(
    items: &[&'a Item],
    any_cached: bool,
    season: Option<i64>,
    live: &LivePolicy,
) -> Result<&'a Item, String> {
    if any_cached {
        return Err("já há algo pronto".into());
    }
    if season.is_some() {
        return Err("série".into());
    }
    if items.iter().any(|item| item.pool() != CascadePool::Seeds) {
        return Err("há dublado".into());
    }
    let mut refused = Vec::new();
    let mut fit: Vec<&Item> = Vec::new();
    for item in items {
        match refusal(item, live) {
            Some(reason) => refused.push(format!(
                "{:.8} {reason} (s={:?}, {:?} bytes)",
                item.info_hash, item.seeders, item.size
            )),
            None => fit.push(item),
        }
    }
    if !fit.is_empty() && !refused.is_empty() {
        eprintln!("[autofetch] último recurso recusou: {}", refused.join(", "));
    }
    fit.into_iter()
        .max_by_key(|item| (item.size.or(item.pack_bytes), item.seeders))
        .ok_or_else(|| match refused.is_empty() {
            true => "só mortos ou apagados".into(),
            false => refused.join(", "),
        })
}

#[cfg(test)]
#[path = "enqueue_last_resort_tests.rs"]
mod tests;
