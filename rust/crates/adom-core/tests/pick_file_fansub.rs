//! Pack de fansub numerado sem temporada (`[grupo] Título - 09 [...]`).
//! Nomes reais dos packs `b663d714` e `b948e9f3`, que davam 404 em todo play.

use adom_core::{pick_file, DebridFile, PickCode, PickOutcome, PlayHint};

fn pick(names: &[String], season: i64, episode: i64) -> Option<String> {
    let files: Vec<DebridFile> = names
        .iter()
        .map(|path| DebridFile {
            path: path.clone(),
            size: 3e9,
        })
        .collect();
    let hint = PlayHint {
        season: Some(season),
        episode: Some(episode),
        ..PlayHint::default()
    };
    match pick_file(&files, &hint) {
        PickOutcome::File { path, .. } => Some(path),
        PickOutcome::Error {
            code: PickCode::EpisodePick,
            ..
        } => None,
        other => panic!("resultado inesperado: {other:?}"),
    }
}

fn sam(number: &str) -> String {
    format!("[sam] Kusuriya no Hitorigoto - {number} [BD 1080p FLAC] [16A362B5].mkv")
}

/// O pack de 12, fora de ordem e com abertura/encerramento no fim.
fn pack_real() -> Vec<String> {
    [
        "09", "03", "02", "08", "11", "07", "05", "01", "12", "10", "06", "04",
    ]
    .iter()
    .map(|n| sam(n))
    .chain(["NCOP 01", "NCED 01"].iter().map(|n| sam(n)))
    .collect()
}

#[test]
fn pack_numerado_sem_temporada_toca_o_episodio_pedido() {
    for episode in 1..=12 {
        assert_eq!(
            pick(&pack_real(), 1, episode),
            Some(sam(&format!("{episode:02}")))
        );
    }
    assert_eq!(pick(&pack_real(), 1, 13), None, "fora do pack");
}

#[test]
fn revisao_v2_conta_e_vence_o_original() {
    let pack = vec![sam("01"), sam("01v2"), sam("02v2"), sam("13")];
    assert_eq!(pick(&pack, 1, 1), Some(sam("01v2")));
    assert_eq!(pick(&pack, 1, 2), Some(sam("02v2")));
    assert_eq!(pick(&pack, 1, 13), Some(sam("13")));
}

#[test]
fn outra_temporada_continua_recusada() {
    assert_eq!(pick(&pack_real(), 2, 1), None);
    for title in [
        "Título 2",
        "Título II",
        "Título 2nd Season",
        "Título Part 2",
        "Título Final Season",
    ] {
        let pack: Vec<String> = ["01", "02", "03"]
            .iter()
            .map(|n| format!("[sam] {title} - {n} [1080p].mkv"))
            .collect();
        // Episódio 2: em "2nd Season - 01" a régua antiga já lê "Season - 01"
        // como temporada 1, antes desta regra.
        assert_eq!(pick(&pack, 1, 2), None, "{title}");
    }
}

#[test]
fn sem_prova_continua_recusado() {
    let named = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    // Duas obras no mesmo pack: qual "01" é o pedido?
    let two = named(&["[g] Obra A - 01 [1080p].mkv", "[g] Obra B - 02 [1080p].mkv"]);
    assert_eq!(pick(&two, 1, 1), None);
    // Sem grupo: coleção de filmes numerada tem a mesma cara.
    let films = named(&["Saga - 01 - Origem.mkv", "Saga - 02 - Retorno.mkv"]);
    assert_eq!(pick(&films, 1, 1), None);
    // Faixa e episódio e meio não são o episódio pedido.
    let odd = named(&[
        "[g] Obra - 01-12 [1080p].mkv",
        "[g] Obra - 12.5 [1080p].mkv",
        "[g] Obra - 13 [1080p].mkv",
        "[g] Obra - 14 [1080p].mkv",
    ]);
    assert_eq!(pick(&odd, 1, 1), None);
    assert_eq!(pick(&odd, 1, 12), None);
}

#[test]
fn numero_no_titulo_com_tres_digitos_nao_e_continuacao() {
    let pack: Vec<String> = ["01", "02"]
        .iter()
        .map(|n| format!("[g]_Mob_Psycho_100_-_{n}_[1080p].mkv"))
        .collect();
    assert_eq!(pick(&pack, 1, 2), Some(pack[1].clone()));
}
