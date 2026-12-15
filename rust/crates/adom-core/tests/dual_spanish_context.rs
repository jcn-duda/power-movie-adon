//! `Dual` de site espanhol não é BR dublado: "Temporada"/"Capítulo" também
//! são castelhanos. Divergência proposital do TS do `esm` (2026-12-15).

use adom_core::looks_pt_br;

#[test]
fn dual_de_site_espanhol_nao_vira_br() {
    for t in [
        "Tulsa King - Temporada 1 [WEB-DL 1080p][Cap.101][Dual DDP5.1 + Subs][www.AtomoHD.HOW]",
        "Tulsa King - Temporada 1 [WEB-DL 1080p][Cap.102][Dual DDP5.1 + Subs][www.AtomoHD.HOW]",
        "La Casa de Papel Temporada 1 Completa [1080p] Castellano Dual",
        "Serie - Temporada 2 [HDTV 720p][Cap.201][Dual][www.pctnew.com]",
        "Pelicula Version Extendida Dual (wolfmax4k.com)",
    ] {
        assert!(!looks_pt_br(t), "{t}");
    }
}

#[test]
fn dual_br_com_vocabulario_comum_continua_br() {
    for t in [
        "Tulsa King 1ª Temporada Completa 1080p WEB-DL Dual",
        "Serie 2ª Temporada Dual 5.1 Completa",
        "Serie Temporada 1 Cap.101 Dual Dublado",
        "A Missão Final Dual [Cap.101]",
        // `ESP` não entra no contexto: o `\b` ASCII vê fronteira antes do `Í`.
        "Espírito Assassino (1987) [1080p DUAL 2.25 GB]",
        "Motoqueiro Fantasma Espírito de Vingança (2011) [720p BLU-RAY DUAL 955 MB]",
    ] {
        assert!(looks_pt_br(t), "{t}");
    }
}
