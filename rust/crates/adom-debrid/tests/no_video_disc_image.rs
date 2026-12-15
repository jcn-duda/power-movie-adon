//! Torrent só com imagem de disco (`.ISO`): o `no_video` leva `disc:true` e o
//! gateway grava o `bad` com o TTL longo (`MAGNET_BAD_DISC_TTL`).

use adom_core::{DebridFile, PickCode};
use adom_debrid::resolve_effects::resolve_effect;
use adom_debrid::DebridError;

fn file(path: &str, size: f64) -> DebridFile {
    DebridFile {
        path: path.into(),
        size,
    }
}

#[test]
fn so_imagem_de_disco_leva_a_marca_de_disco() {
    let files = vec![
        file("Filme/Filme.BD25.ISO", 2.3e10),
        file("Filme/SEED PLEASE.txt", 10.0),
    ];
    let disc = DebridError::from_pick(PickCode::NoVideo, None, None).with_files(&files);
    assert!(disc.is_disc_image());
    let value = resolve_effect("premiumize", &disc);
    assert_eq!(value["kind"], "no_video");
    assert_eq!(value["status"], 404);
    assert_eq!(value["mark"], "bad");
    assert_eq!(value["disc"], true);
    assert_eq!(
        value["body"],
        "o torrent é uma imagem de disco (ISO), que o player não abre"
    );
}

#[test]
fn sem_iso_continua_no_video_comum() {
    let plain =
        DebridError::from_pick(PickCode::NoVideo, None, None).with_files(&[file("a.rar", 1.0)]);
    assert!(!plain.is_disc_image());
    assert!(resolve_effect("premiumize", &plain).get("disc").is_none());
}

#[test]
fn outros_erros_nao_viram_disco() {
    let files = vec![file("Filme.ISO", 2.3e10)];
    let work = DebridError::from_pick(PickCode::WorkPick, None, None).with_files(&files);
    assert_eq!(work.kind(), "work_pick");
    assert!(!work.is_disc_image());
}

#[test]
fn no_video_marca_bad_e_invalida_a_obra() {
    let value = resolve_effect("premiumize", &DebridError::NoVideo("n".into()));
    assert_eq!(value["status"], 404);
    assert_eq!(value["kind"], "no_video");
    assert_eq!(value["body"], "nenhum arquivo de vídeo no torrent");
    assert_eq!(value["mark"], "bad");
    assert_eq!(value["invalidate"], "obra");
    assert_eq!(value["noteBlocked"], false);
    assert_eq!(value["unprotect"], false);
    assert!(value["index"].is_null());
    assert!(value["evidence"].is_null());
    assert!(value.get("disc").is_none());
}
