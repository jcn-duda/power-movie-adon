//! Plano B dos nomes da obra: Cinemeta quando o TMDB está de pé mas não
//! conhece o IMDb.
//!
//! Medido em 2026-12-29: 63 posts do BLUDV com o magnet JÁ liberado repetiam a
//! entrega sem fim (até 79 vezes) por `catalogo-sem-nomes`, e o Cinemeta
//! conhecia 56 deles.
//!
//! O Cinemeta devolve o nome ORIGINAL ("Die Hart") e a release BR vem em
//! português ("Duro de Atuar"): só com ele o filtro estrito descartaria a
//! release. Por isso o título da página entra como segundo nome — mas só quando
//! o ano confirma que o IMDb do post é daquela obra. O post do "Pica Pau"
//! (1957) apontava para um filme de 2015: sem a conferência iria para a obra
//! errada.

use adom_core::dedupe_names;
use adom_sources::CinemetaMeta;

use super::catalog::WorkNames;
use super::CrawlObra;

/// Mesma folga de ano do filtro BR (lançamento brasileiro atrasa).
const YEAR_SLACK: i64 = 2;

/// Nomes para o filtro a partir do Cinemeta, ou `None` sem confirmação.
pub(super) fn fallback_names(obra: &CrawlObra, meta: &CinemetaMeta) -> Option<WorkNames> {
    let name = meta.name.as_deref().map(str::trim)?;
    // `#DUPE#` é a ficha de um IMDb fundido em outro: não é nome, e gravar sob
    // o id morto não serviria a ninguém.
    if name.is_empty() || name.starts_with('#') {
        return None;
    }
    let year = meta.year.as_deref().and_then(leading_year)?;
    let page_year = obra.year?;
    let confirmed = if obra.kind.is_series() {
        // O ano do post de série é o da temporada: só não pode vir ANTES.
        page_year >= year - YEAR_SLACK
    } else {
        (page_year - year).abs() <= YEAR_SLACK
    };
    if !confirmed {
        return None;
    }
    // Sem título a página cai na chave da URL (`/filme-…`), que não é nome.
    let title = Some(obra.title.trim()).filter(|t| !t.is_empty() && !t.starts_with('/'));
    Some(WorkNames {
        names: dedupe_names(&[Some(name), title]),
        year: Some(year),
    })
}

/// Primeiro ano do texto do catálogo (`"2024–"`, `"2021-2023"`).
fn leading_year(raw: &str) -> Option<i64> {
    let digits: String = raw.trim().chars().take(4).collect();
    digits.parse().ok().filter(|year| *year > 1_800)
}

#[cfg(test)]
#[path = "fallback_tests.rs"]
mod tests;
