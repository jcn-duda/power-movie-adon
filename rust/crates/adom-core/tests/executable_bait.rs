//! Título que termina em executável sai da lista (`is_executable_bait`).
//! Casos reais do acervo da produção (2026-12-17).

use adom_core::is_executable_bait;

#[test]
fn executavel_no_fim_do_nome_e_isca() {
    for title in [
        "Resident Evil (2026) 1080p AMZN WEB-DL DDP5 1 H 264-FLUX.exe",
        "Resident Evil (2026) 1080p AMZN WEB-DL DDP5 1 H 264-FLUX .exe",
        "By Any Means 2026.1080p.HQ Pre.Multi.AAC 2.0.x264  .exe  ",
        "The Odyssey (2026) 1080P HQ HD x265 MULTI.scr",
        "Lanterns 2026 S01E03 1080p HD H264-CAKES.EXE",
        "Filme 2026 1080p.lnk",
    ] {
        assert!(is_executable_bait(&[title]), "{title}");
    }
    // O `dn=` do magnet também conta.
    assert!(is_executable_bait(&[
        "Filme 2026 1080p",
        "Filme.2026.1080p.exe"
    ]));
}

#[test]
fn nome_comum_site_e_pacote_ficam() {
    for title in [
        "Godzilla Minus Zero 2026 1080p HD h264- ETHEL",
        "Filme.2026.1080p.WEB-DL.x264.mkv",
        "Filme 2024 1080p WEB-DL - LAPUMiA.com",
        "By Any Means 2026 720p AMZN WEB-DL DDP2 0.zipx",
        "Exe.Files.2024.1080p.WEB-DL",
        "Filme 2026 1080p exe",
        "",
    ] {
        assert!(!is_executable_bait(&[title]), "{title}");
    }
}
