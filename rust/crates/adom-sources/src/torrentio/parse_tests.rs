use super::*;
use serde_json::json;

#[test]
fn parse_remove_linha_meta_e_preserva_arquivo() {
    let meta = format!("{META_USER} 1,234 {META_DISK} 2.4 GB {META_GEAR}\u{FE0F} Torrentio");
    let title = format!(
        "{meta}\nGuardiões da Galáxia Vol. 3 (2023) [4K] [Dual] [RD+]\narquivo1.mkv\narquivo2.mkv"
    );
    let parsed = parse_metadata(&title);
    assert_eq!(
        parsed.title,
        "Guardiões da Galáxia Vol. 3 (2023) [4K] [Dual] [RD+]\narquivo1.mkv\narquivo2.mkv"
    );
    assert_eq!(parsed.seeders, Some(1234.0));
    assert_eq!(parsed.size_bytes, (2.4 * 1024.0_f64.powi(3)).round());
    assert_eq!(parsed.source, "Torrentio");
}

fn with_meta(body: &str) -> String {
    format!("{body}\n{META_USER} 11 {META_DISK} 2.10 GB {META_GEAR}\u{FE0F} TokyoTosho")
}

/// Jujutsu Kaisen S03E02 (2026-11-11): anime JA+EN com legenda PT virava
/// "BR" pelo `Dubbed` e pela bandeira da linha de idiomas.
#[test]
fn linha_de_idiomas_com_multi_subs_sai_do_titulo() {
    let parsed = parse_metadata(&with_meta(
        "[Earendur] Jujutsu Kaisen - S03E02 (2160p Upscaled HEVC Dual-Audio) [Multi-Subs].mkv\n\
         Dubbed / Multi Subs / Dual Audio / 🇬🇧 / 🇷🇺 / 🇮🇹 / 🇵🇹 / 🇪🇸 / 🇲🇽",
    ));
    assert_eq!(
        parsed.title,
        "[Earendur] Jujutsu Kaisen - S03E02 (2160p Upscaled HEVC Dual-Audio) [Multi-Subs].mkv"
    );
    assert_eq!(parsed.source, "TokyoTosho");
}

/// Jujutsu Kaisen S03E03 Subeteka (2026-12-17): sem o rótulo `Multi Subs`,
/// oito bandeiras listam as legendas do release — "Dual Audio" são duas faixas
/// (JA/EN), então >2 bandeiras não provam áudio PT.
#[test]
fn linha_de_idiomas_longa_sem_multi_subs_nao_vira_pt_br() {
    let parsed = parse_metadata(&with_meta(
        "[Subeteka] Jujutsu Kaisen - S03E03 [1080p][HEVC 10bits x265][DUAL].mkv\n\
         Dubbed / Dual Audio / 🇬🇧 / 🇷🇺 / 🇵🇹 / 🇪🇸 / 🇨🇳 / 🇹🇼 / 🇫🇷 / 🇩🇪",
    ));
    assert_eq!(
        parsed.title,
        "[Subeteka] Jujutsu Kaisen - S03E03 [1080p][HEVC 10bits x265][DUAL].mkv"
    );
}

#[test]
fn linha_de_idiomas_sem_pt_sai_do_titulo() {
    for line in [
        "Dubbed / Dual Audio",
        "Dubbed / Dual Audio / 🇬🇧",
        "Multi Audio / 🇬🇧 / 🇮🇹",
    ] {
        let parsed = parse_metadata(&with_meta(&format!(
            "[Purple] JUJUTSU KAISEN - S03E02.mkv\n{line}"
        )));
        assert_eq!(
            parsed.title, "[Purple] JUJUTSU KAISEN - S03E02.mkv",
            "{line}"
        );
    }
}

/// BluDV pelo Torrentio: título só `DUAL`, a bandeira PT (1 ou 2 bandeiras) é o áudio.
#[test]
fn bandeira_pt_sem_multi_subs_vira_pt_br_explicito() {
    let parsed = parse_metadata(&with_meta(
        "Jujutsu Kaisen S03 2026 WEB-DL 1080p x265 DUAL 2.0\nDubbed / Dual Audio / 🇵🇹",
    ));
    assert_eq!(
        parsed.title,
        "Jujutsu Kaisen S03 2026 WEB-DL 1080p x265 DUAL 2.0\nPT-BR"
    );
    let dual_br = parse_metadata(&with_meta(
        "Filme 2026 WEB-DL 1080p DUAL\nDubbed / Dual Audio / 🇬🇧 / 🇧🇷",
    ));
    assert_eq!(dual_br.title, "Filme 2026 WEB-DL 1080p DUAL\nPT-BR");
}

/// Batman: Knightfall (tt32333324, 2026-11-13): release de cena com a lista
/// de faixas/legendas em bandeiras virava "BR · PT-BR" pelo 🇵🇹.
#[test]
fn linha_so_de_bandeiras_nao_prova_audio_pt() {
    for line in [
        "🇬🇧 / 🇵🇹 / 🇪🇸 / 🇫🇷 / 🇩🇪 / 🇳🇱 / 🇩🇰 / 🇸🇪 / 🇳🇴",
        "🇬🇧 / 🇵🇹",
        "🇧🇷",
    ] {
        let parsed = parse_metadata(&with_meta(&format!(
            "Batman Knightfall Part 1 Knightfall 2026 2160p MA WEB-DL DDP5.1 DV HDR H265-SCOPE\n{line}"
        )));
        assert_eq!(
            parsed.title,
            "Batman Knightfall Part 1 Knightfall 2026 2160p MA WEB-DL DDP5.1 DV HDR H265-SCOPE",
            "{line}"
        );
    }
}

#[test]
fn multi_audio_com_bandeira_pt_vira_pt_br() {
    let parsed = parse_metadata(&with_meta("Filme 2026 1080p MULTI\nMulti Audio / 🇬🇧 / 🇵🇹"));
    assert_eq!(parsed.title, "Filme 2026 1080p MULTI\nPT-BR");
}

#[test]
fn linha_comum_com_barra_nao_e_linha_de_idiomas() {
    let parsed = parse_metadata(&with_meta("Filme 2024 1080p / Dual Audio\narquivo.mkv"));
    assert_eq!(parsed.title, "Filme 2024 1080p / Dual Audio\narquivo.mkv");
}

#[test]
fn map_stream_preserva_file_idx_e_hash_lower() {
    let raw = json!({
        "title": "Filme",
        "infoHash": "A".repeat(40),
        "fileIdx": 2.9
    });
    let item = map_stream(&raw).expect("item");
    assert_eq!(item.info_hash, "a".repeat(40));
    assert_eq!(item.file_idx, Some(2));
    assert_eq!(item.indexer, "torrentio");
}

#[test]
fn map_stream_descarta_hash_invalido() {
    let raw = json!({ "title": "x", "infoHash": "abc" });
    assert!(map_stream(&raw).is_none());
}
