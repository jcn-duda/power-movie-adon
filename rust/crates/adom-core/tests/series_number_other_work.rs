//! Release "<nome> <dígito> (<ano>)" numa busca de episódio.
//!
//! Medido em 2026-12-17 (Jujutsu Kaisen, tt12343534): o BLUDV publica o filme
//! como "Jujutsu Kaisen 0 (2021) [1080p WEB-DL DUBLADO]" e ele entrava DUAS
//! vezes (dois hashes) na lista do S3E3, com ⚡ na TorBox — o play morreria no
//! `pickFile`. 2021 cabe na tolerância "+1" da estreia de 2020, então o veto do
//! ano único não pegava. Divergência proposital do TS do `esm`.

use adom_core::{filter_relevant_raw, RelevanceItem, RelevanceQuery, RelevanceSettings};

fn keeps(names: &[&str], year: &str, season: i64, episode: i64, title: &str, is_br: bool) -> bool {
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    let query = RelevanceQuery {
        names: &names,
        year,
        alt_year: None,
        is_series: true,
        season: Some(season),
        episode: Some(episode),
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
        is_br,
        ..Default::default()
    };
    filter_relevant_raw(&[item], &query, &settings).kept == vec![0]
}

const JJK: [&str; 2] = ["Jujutsu Kaisen", "呪術廻戦"];

#[test]
fn filme_numerado_nao_entra_no_episodio() {
    for (season, episode) in [(3, 3), (1, 1), (2, 5)] {
        assert!(
            !keeps(
                &JJK,
                "2020–",
                season,
                episode,
                "Jujutsu Kaisen 0 (2021) [1080p WEB-DL DUBLADO]",
                true
            ),
            "S{season}E{episode}"
        );
    }
}

#[test]
fn o_que_era_do_episodio_continua_passando() {
    for title in [
        "Jujutsu Kaisen 3ª Temporada (2026) E03 [1080p DUBLADO]",
        "Jujutsu Kaisen S03 2026 WEB-DL 1080p x265 DUAL 2.0",
        "Jujutsu Kaisen (2020) S03E03 [1080p WEB-DL DUAL]",
    ] {
        assert!(keeps(&JJK, "2020–", 3, 3, title, true), "{title}");
    }
}

#[test]
fn digito_de_outra_temporada_sai() {
    assert!(!keeps(
        &["Cobra Kai"],
        "2018–",
        5,
        1,
        "Cobra Kai 6 (2024) [1080p WEB-DL DUBLADO]",
        true
    ));
}

/// O caminho real do build: título filtrado SEM temporada e episódio no
/// `filter_series_episode` (onde o filme passava como pack BR sem marcador).
#[test]
fn filtro_de_episodio_do_build_tira_o_filme() {
    use adom_core::{filter_series_episode, EpisodeFilterItem};
    let item = |title: &'static str| EpisodeFilterItem {
        title: Some(title),
        title_pascal: None,
        magnet: None,
        magnet_uri: None,
        guid: None,
        info_hash: None,
        from_account: false,
        is_br: true,
    };
    let names: Vec<String> = JJK.iter().map(|n| n.to_string()).collect();
    let items = [
        item("Jujutsu Kaisen 0 (2021) [1080p WEB-DL DUBLADO]"),
        item("Jujutsu Kaisen 3ª Temporada (2026) E03 [1080p DUBLADO]"),
    ];
    let outcome = filter_series_episode(&items, 3, 3, &[], &names, false, &[], true);
    assert_eq!(outcome.kept, vec![1]);
}
