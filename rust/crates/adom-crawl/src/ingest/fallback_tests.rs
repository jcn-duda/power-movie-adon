//! Plano B do Cinemeta com os casos REAIS da fila (2026-12-29).

use adom_sources::MediaType;

use super::super::WorkKind;
use super::*;

fn meta(name: &str, year: &str) -> CinemetaMeta {
    CinemetaMeta {
        name: Some(name.to_string()),
        year: Some(year.to_string()),
        media_type: MediaType::Movie,
        episodes_by_season: Default::default(),
        released: None,
        first_aired: None,
        episode_aired: Vec::new(),
    }
}

fn obra(title: &str, year: Option<i64>, kind: WorkKind) -> CrawlObra {
    CrawlObra {
        imdb: "tt26198528".to_string(),
        title: title.to_string(),
        year,
        kind,
    }
}

#[test]
fn ano_confirmado_soma_o_titulo_em_portugues() {
    let obra = obra("Duro de Atuar", Some(2023), WorkKind::Movie);
    let names = fallback_names(&obra, &meta("Die Hart: The Movie", "2023")).unwrap();
    assert_eq!(names.names, ["Die Hart: The Movie", "Duro de Atuar"]);
    assert_eq!(names.year, Some(2023));
}

#[test]
fn imdb_de_outra_obra_e_recusado_pelo_ano() {
    let obra = obra("Pica Pau", Some(1957), WorkKind::Movie);
    assert!(fallback_names(&obra, &meta("Swap", "2015")).is_none());
}

#[test]
fn ficha_duplicada_nao_e_nome() {
    let obra = obra("Força Maior", Some(2015), WorkKind::Movie);
    assert!(fallback_names(&obra, &meta("#DUPE#", "2014")).is_none());
}

#[test]
fn serie_aceita_temporada_posterior_mas_nao_anterior_a_estreia() {
    let later = obra("Only Murders in the Building", Some(2025), WorkKind::Series);
    let catalog = meta("Only Murders in the Building", "2021–");
    let names = fallback_names(&later, &catalog).unwrap();
    assert_eq!(names.names.len(), 1, "nome repetido não duplica");
    let earlier = obra("Outra", Some(2010), WorkKind::Series);
    assert!(fallback_names(&earlier, &catalog).is_none());
}

#[test]
fn sem_ano_nao_confirma_e_chave_de_url_nao_vira_nome() {
    let sem_ano = obra("Duro de Atuar", None, WorkKind::Movie);
    assert!(fallback_names(&sem_ano, &meta("Die Hart", "2023")).is_none());
    let sem_titulo = obra("/duro-de-atuar-2023", Some(2023), WorkKind::Movie);
    let names = fallback_names(&sem_titulo, &meta("Die Hart", "2023")).unwrap();
    assert_eq!(names.names, ["Die Hart"]);
}
