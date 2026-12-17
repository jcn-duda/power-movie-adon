//! Notação dos sites de Espanha: "[Cap.101]" = T1E01, "[Cap. 101_113]" faixa.
//!
//! Caso medido (2026-12-15, Wolfmax4k/AtomoHD): "Tulsa King - Temporada 1
//! [WEB-DL 1080p][Cap.101]" virava pack da T1 e aparecia no episódio 2.

use adom_core::{matches_episode, parse_title_season_episode};

#[test]
fn cap_espanhol_vira_s_e() {
    for (title, season, episodes) in [
        (
            "Tulsa King - Temporada 1 [WEB-DL 1080p][Cap.101][Dual DDP5.1 + Subs][www.AtomoHD.HOW]",
            1,
            vec![1],
        ),
        (
            "The Expanse - Temporada 6 [4KWebRip][Cap.601][Dual DD5.1 + Subs]",
            6,
            vec![1],
        ),
        (
            "The Wire - Temporada 1 Completa [BluRay Rip 720p][Cap. 101_113][DTS 2.0 Español]",
            1,
            (1..=13).collect(),
        ),
        (
            "Grey's Anatomy - Temporada 19 [HDTV 720p][Cap.1912][AC3 5.1 Castellano]",
            19,
            vec![12],
        ),
    ] {
        let parsed = parse_title_season_episode(title);
        assert_eq!(parsed.seasons, vec![season], "{title}");
        assert_eq!(parsed.episodes, episodes, "{title}");
    }
}

#[test]
fn cap_espanhol_so_serve_ao_proprio_episodio() {
    let ep1 =
        "Tulsa King - Temporada 1 [WEB-DL 1080p][Cap.101][Dual DDP5.1 + Subs][www.AtomoHD.HOW]";
    assert!(matches_episode(ep1, Some(1), Some(1)));
    assert!(!matches_episode(ep1, Some(1), Some(2)));
}

#[test]
fn capitulo_de_novela_e_cap_sem_ponto_ficam_como_estavam() {
    // "Capítulo 120" e "Cap 120" (sem ponto) não são T1E20.
    for title in ["Novela Capitulo 120 HDTV", "Novela Cap 120 HDTV"] {
        let parsed = parse_title_season_episode(title);
        assert!(
            !parsed.seasons.contains(&1) || !parsed.episodes.contains(&20),
            "{title}"
        );
    }
}
