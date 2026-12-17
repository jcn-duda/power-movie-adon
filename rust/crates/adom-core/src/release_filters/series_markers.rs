//! Marcadores de série/filme usados pelo corte de `filterRelevantRaw`
//! (`src/utils/release-filters.ts`): rótulo "a série"/"minissérie", anos e
//! resoluções que o TS limpa antes de ler a temporada, e o veto de release de
//! FILME homônimo de uma série (`seriesReleaseLooksLikeMovie`).
//!
//! Os regex do TS usam `\b` ASCII e `/i` sem `u`. Aqui isso vira lookaround
//! explícito (`(?<![A-Za-z0-9_])`), classes de caixa explícitas (`[eEéÉ]`) e o
//! espaço do JS (`JS_SPACE`), para que a paridade não dependa de tabelas
//! Unicode do crate `regex`.

use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use crate::matching_decisions::first_year_in;
use crate::matching_vocabulary::JS_SPACE;
use crate::title_normalization::normalize_title;
use crate::{parse_title_season_episode, ParsedSeasonEpisode};

/// `\b` do JS antes/depois de um caractere de palavra ASCII.
const WORD_BEFORE: &str = "(?<![A-Za-z0-9_])";
const WORD_AFTER: &str = "(?![A-Za-z0-9_])";

/// `/(?:19|20)\d{2}/g` (sem fronteiras, como o `replace` do TS).
fn year_any_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:19|20)[0-9]{2}").expect("regex de ano compila"))
}

/// `/\d{3,4}x\d{3,4}/gi`: resolução, que não é ano nem temporada.
fn resolution_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[0-9]{3,4}[xX][0-9]{3,4}").expect("regex de resolução compila"))
}

/// `/(?<!\d)(?:19|20)\d{2}(?!\d)/g`: ano isolado de um número maior.
fn standalone_year_re() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| {
        FancyRegex::new(r"(?<![0-9])(?:19|20)[0-9]{2}(?![0-9])")
            .expect("regex de ano isolado compila")
    })
}

/// `SERIES_LABEL_RE` do TS: `\b(?:a|the)\s+s[eé]rie\b|\bminiss[eé]rie\b`, com `/i`.
/// O grupo externo `(?:…)` é devolvido inteiro para ser reusado nas alternativas.
fn series_label_pattern() -> String {
    [
        "(?:",
        WORD_BEFORE,
        "(?:[aA]|[tT][hH][eE])",
        JS_SPACE,
        "+[sS][eEéÉ][rR][iI][eEéÉ]",
        WORD_AFTER,
        "|",
        WORD_BEFORE,
        "[mM][iI][nN][iI][sS][sS][eEéÉ][rR][iI][eEéÉ]",
        WORD_AFTER,
        ")",
    ]
    .concat()
}

fn series_label_re() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| {
        FancyRegex::new(&series_label_pattern()).expect("regex de rótulo de série compila")
    })
}

/// Rótulo de série mais `\bs[eé]ries?\b` e `\btemporadas?\b` (veto de
/// `seriesReleaseLooksLikeMovie`), com `/i`.
fn series_or_season_label_re() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = [
            series_label_pattern().as_str(),
            "|",
            WORD_BEFORE,
            "[sS][eEéÉ][rR][iI][eEéÉ][sS]?",
            WORD_AFTER,
            "|",
            WORD_BEFORE,
            "[tT][eE][mM][pP][oO][rR][aA][dD][aA][sS]?",
            WORD_AFTER,
        ]
        .concat();
        FancyRegex::new(&format!("(?:{pat})")).expect("regex de rótulo amplo compila")
    })
}

/// `replace(/(?:19|20)\d{2}/g, ' ')`.
pub(super) fn years_stripped(text: &str) -> String {
    year_any_re().replace_all(text, " ").into_owned()
}

/// `replace(/\d{3,4}x\d{3,4}/gi, ' ')`.
pub(super) fn resolutions_stripped(text: &str) -> String {
    resolution_re().replace_all(text, " ").into_owned()
}

/// Anos isolados, sem repetição, na ordem em que aparecem (o `Set` do JS).
pub(super) fn standalone_years(text: &str) -> Vec<i64> {
    let mut years: Vec<i64> = Vec::new();
    for found in standalone_year_re().find_iter(text) {
        let found = found.expect("regex de ano isolado executa");
        let year: i64 = found.as_str().parse().expect("ano de quatro dígitos");
        if !years.contains(&year) {
            years.push(year);
        }
    }
    years
}

/// `SERIES_LABEL_RE.test(text)`: "a série", "the série" ou "minissérie".
pub(super) fn series_label(text: &str) -> bool {
    series_label_re()
        .is_match(text)
        .expect("regex de rótulo executa")
}

/// Temporada, episódio ou pack ("Temporada Completa"): o `hasSeasonMarker` do TS.
/// `complete` fica de fora de propósito (série inteira, não marcador de temporada).
fn has_season_marker(parsed: &ParsedSeasonEpisode) -> bool {
    !parsed.seasons.is_empty() || !parsed.episodes.is_empty() || parsed.season_pack
}

/// Veto de FILME: a release traz marcador de temporada/episódio/pack ou rótulo
/// de série, e o nome procurado não tem o mesmo marcador (exceção do TS para
/// "S1m0ne" e "A Series of Unfortunate Events"). `display` é `${title} ${dn}`.
/// Devolve `true` para REJEITAR.
pub(super) fn movie_carries_series_marker(display: &str, names: &[String]) -> bool {
    let without_years = resolutions_stripped(&years_stripped(display));
    let has_marker = has_season_marker(&parse_title_season_episode(&without_years));
    if !(has_marker || series_label(display)) {
        return false;
    }
    let name_parsed = names.iter().any(|name| {
        let cleaned = resolutions_stripped(&years_stripped(name));
        has_season_marker(&parse_title_season_episode(&cleaned)) || series_label(name)
    });
    !name_parsed
}

/// `seriesReleaseLooksLikeMovie`: release SEM pista de série que declara UM
/// único ano depois da estreia (+1) é filme homônimo. Conservador: sem ano,
/// com o ano da estreia ou com faixa de anos a release fica. `dn` é o
/// `magnetDisplayName` do item. Devolve `true` para REJEITAR.
/// Sem temporada pedida não condena; o dígito de obra
/// ([`series_release_numbers_other_work`]) vale para o mesmo motivo.
pub(super) fn series_release_looks_like_movie(
    title: &str,
    dn: &str,
    year: &str,
    names: &[String],
    season: Option<i64>,
) -> bool {
    let Some(season) = season else {
        return false;
    };
    if series_release_numbers_other_work(title, names, season) {
        return true;
    }
    if series_release_is_movie_collection(title, dn) {
        return true;
    }
    let premiere = first_year_in(year);
    if premiere == 0 {
        return false;
    }
    let display = resolutions_stripped(&format!("{title} {dn}"));
    let years = standalone_years(&display);
    if years.len() != 1 || years[0] <= premiere + 1 {
        return false;
    }
    if series_or_season_label_re()
        .is_match(&display)
        .expect("regex de rótulo amplo executa")
    {
        return false;
    }
    let parsed = parse_title_season_episode(&years_stripped(&display));
    !(has_season_marker(&parsed) || parsed.complete)
}

/// `filmes`/`movies`/`films` como palavra: a release se declara coleção de
/// FILMES ("Todos os filmes 1979-2016", "Movie Collection").
fn movie_collection_word_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^A-Za-z0-9_])(?:filmes|movies?|films)(?:[^A-Za-z0-9_]|$)")
            .expect("regex de coleção de filmes compila")
    })
}

/// Release que se declara coleção de FILMES e não traz pista nenhuma de série
/// (temporada, episódio, pack, "série completa", rótulo "a série") não serve a
/// busca por episódio. Caso medido (2026-12-01): "Jornada Nas Estrelas (Todos
/// os filmes 1979-2016) Dublado", pronta na conta TorBox, entrava na lista de
/// Star Trek: TNG S1E2 como "BR · TorBox" e o play morria em `episode_pick`
/// 404. A faixa de anos escapa do `series_release_looks_like_movie` (que só
/// condena UM ano) de propósito, por isso a guarda é a palavra explícita.
/// Chamada por `series_release_looks_like_movie`. Devolve `true` para REJEITAR.
fn series_release_is_movie_collection(title: &str, dn: &str) -> bool {
    let display = resolutions_stripped(&format!("{title} {dn}"));
    if !movie_collection_word_re().is_match(&display) {
        return false;
    }
    if series_or_season_label_re()
        .is_match(&display)
        .expect("regex de rótulo amplo executa")
    {
        return false;
    }
    let parsed = parse_title_season_episode(&years_stripped(&display));
    !(has_season_marker(&parsed) || parsed.complete)
}

/// Release "<nome> <dígito> (<ano>)" sem marcador de série: o dígito colado ao
/// nome e seguido do ano é numeração de OBRA (filme/sequela), não temporada —
/// "Jujutsu Kaisen 0 (2021) [1080p WEB-DL DUBLADO]" é o filme e entrava em
/// Jujutsu Kaisen S3E3 (BLUDV, 2026-12-17; 2021 cabe no "+1" da estreia de
/// 2020, então o veto do ano único não pega). Só condena quando o dígito
/// difere da temporada pedida: "Cobra Kai 6 (2024)" segue servindo a S6.
/// Estreito de propósito: um dígito só (episódio absoluto de anime tem zero à
/// esquerda e vem sem ano logo depois) e o ano tem que ser o token seguinte.
/// Divergência proposital do TS do `esm`. O build filtra o título sem
/// temporada: quem aplica de fato é o `filter_series_episode`.
/// Devolve `true` para REJEITAR.
pub(crate) fn series_release_numbers_other_work(
    title: &str,
    names: &[String],
    season: i64,
) -> bool {
    if series_or_season_label_re()
        .is_match(title)
        .expect("regex de rótulo amplo executa")
    {
        return false;
    }
    let parsed = parse_title_season_episode(&years_stripped(&resolutions_stripped(title)));
    if has_season_marker(&parsed) || parsed.complete {
        return false;
    }
    let norm_title = normalize_title(title);
    names.iter().any(|name| {
        let norm_name = normalize_title(name);
        if norm_name.is_empty() {
            return false;
        }
        let Some(rest) = norm_title
            .strip_prefix(norm_name.as_str())
            .and_then(|rest| rest.strip_prefix(' '))
        else {
            return false;
        };
        let mut tokens = rest.split(' ');
        let (Some(number), Some(year)) = (tokens.next(), tokens.next()) else {
            return false;
        };
        let is_digit = number.len() == 1 && number.as_bytes()[0].is_ascii_digit();
        let is_year = year.len() == 4
            && year.bytes().all(|b| b.is_ascii_digit())
            && (year.starts_with("19") || year.starts_with("20"));
        is_digit && is_year && number.parse::<i64>().ok() != Some(season)
    })
}

#[cfg(test)]
mod numbered_work_tests {
    use super::series_release_numbers_other_work as numbered;

    #[test]
    fn digito_igual_a_temporada_pedida_nao_condena() {
        let names = ["Cobra Kai".to_string()];
        let title = "Cobra Kai 6 (2024) [1080p WEB-DL DUBLADO]";
        assert!(!numbered(title, &names, 6));
        assert!(numbered(title, &names, 5));
    }

    #[test]
    fn episodio_absoluto_e_marcador_nao_condenam() {
        let names = ["Jujutsu Kaisen".to_string()];
        assert!(!numbered(
            "[SubsPlease] Jujutsu Kaisen - 51 (1080p)",
            &names,
            3
        ));
        assert!(!numbered(
            "Jujutsu Kaisen 2 Temporada (2023) [DUBLADO]",
            &names,
            3
        ));
        assert!(!numbered("Jujutsu Kaisen (2020) S03E03 [1080p]", &names, 3));
        assert!(numbered(
            "Jujutsu Kaisen 0 (2021) [1080p WEB-DL DUBLADO]",
            &names,
            3
        ));
    }
}
