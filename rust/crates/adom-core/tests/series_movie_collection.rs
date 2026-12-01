//! Coleção de FILMES na conta não pode virar fonte de episódio de série.
//! Caso medido em 2026-12-01: "Jornada Nas Estrelas (Todos os filmes
//! 1979-2016) Dublado" pronta no TorBox aparecia como "BR · TorBox" em
//! Star Trek: TNG S1E2 e o play morria em `episode_pick` 404.

use adom_core::{filter_inventory_relevant, RelevanceItem, RelevanceQuery, RelevanceSettings};

fn kept(title: &str) -> bool {
    let names = vec![
        "Star Trek: The Next Generation".to_string(),
        "Jornada nas Estrelas: A Nova Geração".to_string(),
    ];
    let items = vec![RelevanceItem {
        title: Some(title.into()),
        is_br: true,
        ..Default::default()
    }];
    let query = RelevanceQuery {
        names: &names,
        year: "1987–1994",
        alt_year: None,
        is_series: true,
        season: Some(1),
        episode: Some(2),
        multi_work_root: None,
        home_release_at: None,
    };
    let settings = RelevanceSettings {
        now_ms: 1_796_000_000_000,
        pre_home_release_cut: true,
        pre_home_release_margin_ms: 0,
        title_precision_tail_cut: true,
    };
    !filter_inventory_relevant(&items, &query, &settings)
        .kept
        .is_empty()
}

#[test]
fn colecao_de_filmes_sai_da_busca_por_episodio() {
    assert!(!kept(
        "Jornada Nas Estrelas (Todos os filmes 1979-2016) Dublado Portugues Brasil."
    ));
    assert!(!kept(
        "Star Trek The Next Generation Movies Collection 1994-2002 1080p"
    ));
}

#[test]
fn pack_de_temporada_e_episodio_continuam() {
    assert!(kept(
        "Star Trek The Next Generation 1a Temporada dublado PT-BR"
    ));
    assert!(kept(
        "Jornada nas Estrelas A Nova Geração S01E02 Dublado 1080p"
    ));
    // "filmes" no nome do site não condena quando há marcador de temporada.
    assert!(kept(
        "Jornada nas Estrelas A Nova Geração 1ª Temporada Completa NerdFilmes Dublado"
    ));
}

mod play {
    use adom_core::{pick_file, DebridFile, PickCode, PickOutcome, PlayHint};

    fn file(path: &str) -> DebridFile {
        DebridFile {
            path: path.to_string(),
            size: 1800.0 * 1024.0 * 1024.0,
        }
    }

    fn hint() -> PlayHint {
        PlayHint {
            season: Some(1),
            episode: Some(2),
            ..PlayHint::default()
        }
    }

    /// `true` quando o 404 sai COM prova (o efeito grava `missing` e a lista cai).
    fn proved(files: &[DebridFile]) -> bool {
        match pick_file(files, &hint()) {
            PickOutcome::Error {
                code: PickCode::EpisodePick,
                evidence,
                ..
            } => evidence.is_some(),
            other => panic!("esperava episode_pick, veio {other:?}"),
        }
    }

    #[test]
    fn colecao_de_filmes_vira_prova() {
        // Arquivos reais do 564645a7 (fsz:v1 da produção, 2026-12-01).
        let files = vec![
            file("01 - Jornada nas Estrelas - O Filme - 1979.mp4"),
            file("02 - Jornada nas Estrelas - A Ira de Khan - 1982.mp4"),
            file("03 - Jornada nas Estrelas - A Procura de Spock - 1984.mp4"),
            file("04 - Jornada nas Estrelas - A Volta Para Casa - 1986.mp4"),
        ];
        assert!(proved(&files));
    }

    #[test]
    fn ano_repetido_ou_ausente_fica_sem_prova() {
        // Episódios sem marcador no mesmo ano da temporada: o pack pode ter o
        // episódio com outro nome, então não condena.
        let same_year = vec![
            file("Encounter at Farpoint (1987).mkv"),
            file("The Naked Now (1987).mkv"),
        ];
        assert!(!proved(&same_year));
        let no_year = vec![file("Encounter at Farpoint.mkv"), file("The Naked Now.mkv")];
        assert!(!proved(&no_year));
        // 1080p não é ano.
        let resolution = vec![file("Encounter 1080p.mkv"), file("Naked 2160p.mkv")];
        assert!(!proved(&resolution));
    }
}
