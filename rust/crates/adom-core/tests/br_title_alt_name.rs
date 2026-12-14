//! Release BR com o segundo título depois da barra.
//!
//! Medido em 2026-12-14 (Silver Bullet, tt0090021): o HDR e o Apache publicam
//! "A Hora do Lobisomem / Bala de Prata (1985) [DUBLADO]" e o filtro estrito
//! recusava os três dublados, porque "Bala de Prata" não é nome conhecido da
//! obra (a trava de apelidos do TMDB o descarta). Divergência proposital do TS
//! do `esm`: o golden não tem esses casos.

use adom_core::{filter_relevant_raw, RelevanceItem, RelevanceQuery, RelevanceSettings};

fn keeps(names: &[&str], year: &str, is_series: bool, title: &str) -> bool {
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let query = RelevanceQuery {
        names: &names,
        year,
        alt_year: None,
        is_series,
        season: None,
        episode: None,
        multi_work_root: None,
        home_release_at: None,
    };
    let settings = RelevanceSettings {
        now_ms: 1_797_000_000_000,
        pre_home_release_cut: false,
        pre_home_release_margin_ms: 0,
        title_precision_tail_cut: true,
    };
    let item = RelevanceItem {
        title: Some(title.to_string()),
        is_br: true,
        ..Default::default()
    };
    filter_relevant_raw(&[item], &query, &settings).kept == vec![0]
}

const SILVER_BULLET: [&str; 2] = ["A Hora do Lobisomem", "Silver Bullet"];

#[test]
fn segundo_titulo_br_depois_da_barra_e_a_mesma_obra() {
    for title in [
        "A Hora do Lobisomem / Bala de Prata (1985) [DUBLADO]",
        "A Hora do Lobisomem / Bala de Prata (1985) [720p WEB-DL DUAL]",
    ] {
        assert!(keeps(&SILVER_BULLET, "1985", false, title), "{title}");
    }
    assert!(keeps(
        &["Um Guarda-Florestal"],
        "2023",
        false,
        "Um Guarda-Florestal / Na Mira (2023) [1080p BLU-RAY LEGENDADO 1.8 GB]"
    ));
}

#[test]
fn o_que_ja_passava_continua_passando() {
    assert!(keeps(
        &SILVER_BULLET,
        "1985",
        false,
        "A Hora do Lobisomem (1985) WEB-DL 720p Dual Áudio"
    ));
}

#[test]
fn a_barra_nao_abre_ano_errado_nem_titulo_sem_ano() {
    // O ano do título é conferido contra o do catálogo.
    assert!(!keeps(
        &SILVER_BULLET,
        "1985",
        false,
        "A Hora do Lobisomem / Bala de Prata (2019) [DUBLADO]"
    ));
    // Sem ano a barra não prova nada: fica como antes.
    assert!(!keeps(
        &SILVER_BULLET,
        "1985",
        false,
        "A Hora do Lobisomem / Bala de Prata [DUBLADO]"
    ));
}

#[test]
fn a_barra_nao_transforma_outra_obra_ou_pack_em_acerto() {
    // O nome procurado é o SEGUNDO: a variante tira justamente ele.
    assert!(!keeps(
        &["Bala de Prata"],
        "1985",
        false,
        "A Hora do Lobisomem / Bala de Prata (1985) [DUBLADO]"
    ));
    // Pack com o nome repetido não vira o primeiro filme.
    assert!(!keeps(
        &["Matrix"],
        "1999",
        false,
        "Matrix / Matrix Reloaded (1999) [DUBLADO]"
    ));
    // Sequência no segundo nome também não.
    assert!(!keeps(
        &["Rambo"],
        "1982",
        false,
        "Rambo / Rambo 2 (1982) [DUBLADO]"
    ));
}
