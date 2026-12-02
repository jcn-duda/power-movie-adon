//! Teto de ano em série ENCERRADA: o remake homônimo posterior não entra na
//! obra original.
//!
//! Medido em 2026-12-01 no app: The Stand (1994, `tt0108941`, Cinemeta
//! `year: "1994"`, status Ended) listava SÓ o remake de 2020 — "The Stand (A
//! Dança da Morte) 1ª Temporada (2021) E01" do comandotorrents e "The Stand
//! 2020 S01E01" dos globais. A regra de série só cortava ano ANTERIOR à
//! estreia; o ano do post é o da temporada, então qualquer ano posterior
//! passava. O fim da faixa (`"1994–1994"`, montado pelo orquestrador a partir
//! do último episódio exibido) vira teto +2.

use adom_core::{
    filter_relevant_raw, series_end_year, RelevanceItem, RelevanceQuery, RelevanceSettings,
};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn settings() -> RelevanceSettings {
    RelevanceSettings {
        now_ms: 0,
        pre_home_release_cut: false,
        pre_home_release_margin_ms: 0,
        title_precision_tail_cut: true,
    }
}

fn keeps(names: &[String], year: &str, title: &str, is_br: bool) -> bool {
    let query = RelevanceQuery {
        names,
        year,
        alt_year: None,
        is_series: true,
        season: None,
        episode: None,
        multi_work_root: None,
        home_release_at: None,
    };
    let item = RelevanceItem {
        title: Some(title.to_string()),
        is_br,
        ..Default::default()
    };
    filter_relevant_raw(&[item], &query, &settings()).kept == [0]
}

const REMAKE_BR: &str =
    "The Stand (A Dança da Morte) 1ª Temporada (2021) E01 [720p WEB-DL DUBLADO opção 41]";
const REMAKE_GLOBAL: &str = "The Stand 2020 S01E01 2160p WEB h265 Ginnungagap";

#[test]
fn fim_da_faixa_le_so_faixa_fechada() {
    assert_eq!(series_end_year("1994–1994"), 1994);
    assert_eq!(series_end_year("2008–2013"), 2013);
    assert_eq!(series_end_year("2024–"), 0, "em andamento não tem teto");
    assert_eq!(
        series_end_year("1994"),
        0,
        "ano único sozinho não prova fim"
    );
    assert_eq!(series_end_year(""), 0);
}

#[test]
fn serie_encerrada_corta_remake_posterior_br_e_global() {
    let n = names(&["The Stand", "A Dança da Morte"]);
    assert!(!keeps(&n, "1994–1994", REMAKE_BR, true));
    assert!(!keeps(&n, "1994–1994", REMAKE_GLOBAL, false));
}

#[test]
fn serie_encerrada_mantem_a_propria_obra_e_post_sem_ano() {
    let n = names(&["The Stand", "A Dança da Morte"]);
    assert!(keeps(
        &n,
        "1994–1994",
        "A Danca da Morte (1994) Completo DVDRip 720p DUBLADO",
        true
    ));
    // Sem ano no título não há prova: segue passando.
    assert!(keeps(
        &n,
        "1994–1994",
        "The Stand S01E01 La Fine iTALiAN MULTi 1080p WEB x264-MeM mkv",
        false
    ));
    // Folga de 2 anos para o lançamento BR atrasado.
    assert!(keeps(
        &n,
        "1994–1994",
        "The Stand 1996 DVDRip Dublado",
        true
    ));
}

#[test]
fn sem_fim_explicito_o_comportamento_antigo_vale() {
    let n = names(&["The Stand"]);
    // Ano único cru: nada prova que a série acabou.
    assert!(keeps(&n, "1994", REMAKE_GLOBAL, false));
    // Série em andamento: temporada nova anos depois da estreia é legítima.
    let fallout = names(&["Fallout"]);
    assert!(keeps(
        &fallout,
        "2024–",
        "Fallout 3ª Temporada (2028) WEB-DL 1080p Dublado",
        true
    ));
}

#[test]
fn faixa_encerrada_aceita_temporada_dentro_e_pack_que_cobre() {
    let n = names(&["Breaking Bad"]);
    assert!(keeps(
        &n,
        "2008–2013",
        "Breaking Bad 5ª Temporada (2012) Dublado",
        true
    ));
    assert!(keeps(
        &n,
        "2008–2013",
        "Breaking Bad Todas as Temporadas (2008-2013) Dublado",
        true
    ));
    // Um ano dentro do teto basta, mesmo com outro depois.
    assert!(keeps(
        &n,
        "2008–2013",
        "Breaking Bad (2013) Remaster 2020",
        false
    ));
    assert!(!keeps(
        &n,
        "2008–2013",
        "Breaking Bad (2025) Reboot S01E01",
        false
    ));
}
