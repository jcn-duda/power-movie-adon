//! Pack BR "Saga Completa" cujo arquivo traduz o título diferente do TMDB:
//! nenhum nome chega à cobertura mínima, e o ano único decide (medido em
//! 2026-12-15, hash 3c4abd10…, Premiumize: o play caía em `work_pick`).
//! Divergência proposital do TS do `esm`.

use adom_core::{pick_work_file, DebridFile};

const ROOT: &str = "Star Wars - A Saga Completa (1977-2005) 1080p 5.1Ch Dublado - Alan_680";

fn saga() -> Vec<DebridFile> {
    [
        ("Episódio IV - Uma Nova Esperança (1977)", 2.24e9),
        ("Episódio I - A Ameaça Fantasma (1999)", 2.47e9),
        ("Episódio VI - O Retorno do Jedi (1983)", 2.46e9),
        ("Episódio III - A Vingança dos Sith (2005)", 2.52e9),
        ("Episódio II - Ataque dos Clones (2002)", 2.57e9),
        ("Episódio V - O Império Contra-Ataca (1980)", 2.32e9),
    ]
    .iter()
    .map(|(name, size)| DebridFile {
        path: format!(
            "{ROOT}/{name} 1080p 5.1Ch Dublado - Alan_680/{name} 1080p Dublado - Alan_680.mp4"
        ),
        size: *size,
    })
    .collect()
}

fn names() -> Vec<String> {
    vec![
        "Star Wars: Episode VI - Return of the Jedi".into(),
        "Return of the Jedi".into(),
        "Guerra nas Estrelas: O Retorno de Jedi".into(),
    ]
}

#[test]
fn ano_unico_com_nome_mais_casado_escolhe_o_filme() {
    let picked = pick_work_file(&saga(), &names(), Some(1983)).expect("escolhe");
    assert!(
        picked.path.contains("O Retorno do Jedi (1983)"),
        "{}",
        picked.path
    );
}

#[test]
fn ano_unico_sem_palavra_do_nome_nao_escolhe() {
    let files = vec![
        DebridFile {
            path: "Pack/Scarface (1983).mp4".into(),
            size: 3e9,
        },
        DebridFile {
            path: "Pack/Rambo (1982).mp4".into(),
            size: 2e9,
        },
    ];
    assert!(pick_work_file(&files, &names(), Some(1983)).is_none());
}

#[test]
fn ano_unico_empatado_com_outro_nao_escolhe() {
    // "star wars" casa nos dois: o ano sozinho não basta.
    let files = vec![
        DebridFile {
            path: "Star Wars/Star Wars Holiday Special (1983).mp4".into(),
            size: 3e9,
        },
        DebridFile {
            path: "Star Wars/Star Wars Rebels (2014).mp4".into(),
            size: 2e9,
        },
    ];
    assert!(pick_work_file(&files, &names(), Some(1983)).is_none());
}
