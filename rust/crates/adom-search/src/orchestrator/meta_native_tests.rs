use std::sync::Arc;

use super::*;
use adom_sources::{CollectionInfo, EpisodeAired, MediaType, MetaLookup};

fn query(id: &str, kind: &str) -> MetaQuery {
    MetaQuery {
        encoded: "e30".into(),
        kind: kind.into(),
        id: id.into(),
        include_multiwork: true,
        include_home_release: true,
        deadline_at_ms: None,
    }
}

fn movie_lookup() -> MetaLookup {
    let mut lookup = MetaLookup::empty("tt1160419", MediaType::Movie);
    lookup.meta_name = Some("Duna".into());
    lookup.year = Some("2021".into());
    lookup.title_pt = Some("Duna".into());
    lookup.title_en = Some("Dune".into());
    lookup.title_original = Some("Dune".into());
    lookup.titles_year = Some("2021".into());
    lookup.aliases_br = vec!["Duna: Parte 2".into()];
    lookup.names = vec!["Duna".into(), "Dune".into(), "Duna: Parte 2".into()];
    lookup.released = Some("2021-09-15T00:00:00.000Z".into());
    lookup.home_release_at = Some(1_634_083_200_000);
    lookup.collection = Some(CollectionInfo {
        name: "Duna Collection".into(),
        root: "duna".into(),
        years: vec![2021, 2024],
    });
    lookup.episodes_by_season.insert(1, 8);
    lookup
}

#[test]
fn filme_mapeia_titulos_ano_colecao_e_home_release() {
    let meta = meta_from_lookup(&movie_lookup(), &query("tt1160419", "movie"));
    assert_eq!(meta.imdb_id, "tt1160419");
    assert_eq!(meta.name, "Duna");
    assert_eq!(
        meta.names,
        vec!["Duna".to_string(), "Dune".into(), "Duna: Parte 2".into()]
    );
    assert_eq!(meta.year_text(), "2021");
    assert_eq!(meta.query, "Duna 2021");
    // pt difere do original: query pt-BR separada, título cru e sweep.
    assert_eq!(meta.pt_query.as_deref(), Some("Duna 2021"));
    assert_eq!(meta.pt_title.as_deref(), Some("Duna"));
    assert_eq!(meta.sweep_query.as_deref(), Some("Duna"));
    assert_eq!(meta.original_query.as_deref(), Some("Dune"));
    assert_eq!(meta.multi_work_root.as_deref(), Some("duna"));
    assert_eq!(meta.multi_work_query.as_deref(), Some("duna"));
    assert_eq!(meta.home_release_at, Some(1_634_083_200_000));
    assert_eq!(meta.released.as_deref(), Some("2021-09-15T00:00:00.000Z"));
    assert_eq!(meta.episode_counts, vec![(1, 8)]);
    assert_eq!(
        meta.titles.expect("contexto DUAL").pt.as_deref(),
        Some("Duna")
    );
}

#[test]
fn colecao_sem_ano_de_catalogo_nao_vira_raiz() {
    let mut lookup = movie_lookup();
    lookup.year = None;
    let meta = meta_from_lookup(&lookup, &query("tt1160419", "movie"));
    assert!(meta.multi_work_root.is_none());
    assert!(meta.multi_work_query.is_none());
}

#[test]
fn serie_leva_data_do_episodio_e_contagem() {
    let mut lookup = MetaLookup::empty("tt0944947", MediaType::Series);
    lookup.meta_name = Some("Game of Thrones".into());
    lookup.year = Some("2011–2019".into());
    lookup.title_pt = Some("Game of Thrones".into());
    lookup.title_en = Some("Game of Thrones".into());
    lookup.title_original = Some("Game of Thrones".into());
    lookup.titles_year = Some("2011".into());
    lookup.names = vec!["Game of Thrones".into()];
    lookup.episodes_by_season.insert(8, 6);
    lookup.episode_aired.push(EpisodeAired {
        season: 8,
        episode: 3,
        date: "2019-04-29T05:00:00.000Z".into(),
    });
    let meta = meta_from_lookup(&lookup, &query("tt0944947:8:3", "series"));
    assert_eq!(meta.season, Some(8));
    assert_eq!(meta.episode, Some(3));
    assert_eq!(meta.query, "Game of Thrones S08E03");
    // Só a data do EPISÓDIO alimenta a guarda de 48h (e o unaired de 24h).
    assert_eq!(
        meta.episode_aired_at_ms,
        adom_core::parse_date_ms("2019-04-29T05:00:00.000Z")
    );
    // `meta.firstAired ?? episodeAired[S:E]`: sem firstAired da obra, vale a
    // data do episódio.
    assert_eq!(
        meta.first_aired.as_deref(),
        Some("2019-04-29T05:00:00.000Z")
    );
    assert_eq!(meta.episode_counts, vec![(8, 6)]);
    // Série não pede coleção nem data doméstica.
    assert!(meta.multi_work_root.is_none());
    assert!(meta.home_release_at.is_none());
}

#[test]
fn first_aired_da_obra_vence_a_data_do_episodio() {
    let mut lookup = MetaLookup::empty("tt0944947", MediaType::Series);
    lookup.meta_name = Some("Game of Thrones".into());
    lookup.first_aired = Some("2011-04-17".into());
    lookup.episode_aired.push(EpisodeAired {
        season: 8,
        episode: 3,
        date: "2019-04-29T05:00:00.000Z".into(),
    });
    let meta = meta_from_lookup(&lookup, &query("tt0944947:8:3", "series"));
    assert_eq!(meta.first_aired.as_deref(), Some("2011-04-17"));
    // A guarda continua com a data do EPISÓDIO.
    assert_eq!(
        meta.episode_aired_at_ms,
        adom_core::parse_date_ms("2019-04-29T05:00:00.000Z")
    );
}

#[test]
fn query_pt_usa_o_ano_do_tmdb_nao_o_ano_escolhido() {
    // Node: `buildSearchQuery({ name: titles.pt, year: titles.year })` — o ano
    // do TMDB. O nome principal usa o ano de catálogo (Cinemeta aqui).
    let mut lookup = movie_lookup();
    lookup.year = Some("2018".into());
    lookup.titles_year = Some("2021".into());
    lookup.title_pt = Some("Duna".into());
    lookup.title_original = Some("Dune".into());
    let meta = meta_from_lookup(&lookup, &query("tt1160419", "movie"));
    assert_eq!(meta.year_text(), "2018");
    assert_eq!(meta.query, "Duna 2018");
    assert_eq!(meta.pt_query.as_deref(), Some("Duna 2021"));
}

// ── episodeAired → guarda de 48h (ponta a ponta no build) ──────────────────

const PRE_AIR_HASH: &str = "0123456789abcdef0123456789abcdef01234567";

async fn streams_para(aired_at: Option<i64>, published_at: f64, now: i64) -> usize {
    use crate::orchestrator::tests::test_support as support;
    use crate::MemorySwrStore;

    let mut meta = support::meta();
    meta.season = Some(1);
    meta.episode = Some(1);
    meta.query = "Filme Teste S01E01".into();
    meta.episode_aired_at_ms = aired_at;
    let mut item = support::item(PRE_AIR_HASH);
    item.title = Some("Filme Teste S01E01 2024 1080p WEB-DL x264".into());
    item.published_at = Some(published_at);
    let collector = support::StubCollector::with(vec![item]);
    let config = support::config();
    let orch = support::orchestrator(
        config,
        Arc::new(MemorySwrStore::new()),
        collector,
        &[PRE_AIR_HASH],
    )
    .with_meta(Arc::new(support::StubMeta(meta)));
    let mut req = support::request(now);
    req.kind = "series".into();
    req.id = "tt0133093:1:1".into();
    // Lista vazia ainda traz o AVISO (`externalUrl`); só conta stream tocável.
    orch.handle(req)
        .await
        .streams
        .iter()
        .filter(|stream| stream.url.is_some() || stream.info_hash.is_some())
        .count()
}

/// O item global publicado ANTES da estreia menos a margem é falso (torrent é
/// imutável); a MESMA release publicada dentro da margem fica. Prova que a
/// data do episódio sai do metadado e chega ao `BuildContext`.
#[tokio::test]
async fn episode_aired_real_liga_a_guarda_de_pre_air() {
    let air = adom_core::parse_date_ms("2026-10-05").expect("data");
    let now = air + 86_400_000;
    let margem = 48 * 3_600_000;

    assert_eq!(
        streams_para(Some(air), (air - margem + 3_600_000) as f64, now).await,
        1,
        "release publicada 47h antes NÃO é pré-air"
    );
    assert_eq!(
        streams_para(Some(air), (air - margem - 3_600_000) as f64, now).await,
        0,
        "release publicada 49h antes da estreia tem que sair"
    );
    // Sem a data do episódio a guarda não roda (era o bug do C5).
    assert_eq!(
        streams_para(None, (air - margem - 3_600_000) as f64, now).await,
        1,
        "sem episodeAired a guarda não tem como rodar"
    );
}

fn stand_1994(year: &str, aired: &[(i64, i64, &str)]) -> MetaLookup {
    let mut lookup = MetaLookup::empty("tt0108941", MediaType::Series);
    lookup.meta_name = Some("The Stand".into());
    lookup.year = Some(year.into());
    lookup.names = vec!["The Stand".into(), "A Dança da Morte".into()];
    for (season, episode, date) in aired {
        lookup.episode_aired.push(EpisodeAired {
            season: *season,
            episode: *episode,
            date: (*date).into(),
        });
    }
    lookup
}

/// The Stand (1994): Cinemeta manda ano ÚNICO ("1994"). O fim da série sai do
/// último episódio exibido e só os filtros veem a faixa fechada — o `year` cru
/// (chave de cache) não muda.
#[test]
fn serie_encerrada_de_ano_unico_fecha_a_faixa_so_nos_filtros() {
    let lookup = stand_1994(
        "1994",
        &[
            (1, 1, "1994-05-08T00:00:00.000Z"),
            (1, 4, "1994-05-12T00:00:00.000Z"),
        ],
    );
    let meta = meta_from_lookup(&lookup, &query("tt0108941:1:1", "series"));
    assert_eq!(meta.series_end_year, Some(1994));
    assert_eq!(meta.filter_year_text(), "1994–1994");
    assert_eq!(meta.year_text(), "1994");
}

#[test]
fn sem_prova_de_fim_nao_ha_teto() {
    let aired = [(1, 1, "2024-04-10T00:00:00.000Z")];
    // Faixa aberta: em andamento.
    let open = meta_from_lookup(
        &stand_1994("2024–", &aired),
        &query("tt0108941:1:1", "series"),
    );
    assert_eq!(open.series_end_year, None);
    assert_eq!(open.filter_year_text(), "2024–");
    // Episódio pedido fora das datas do Cinemeta: lista atrasada não vira teto.
    let lag = meta_from_lookup(
        &stand_1994("2024", &aired),
        &query("tt0108941:3:1", "series"),
    );
    assert_eq!(lag.series_end_year, None);
    // Faixa fechada já vem do catálogo: nada a acrescentar.
    let closed = meta_from_lookup(
        &stand_1994("2020–2021", &aired),
        &query("tt0108941:1:1", "series"),
    );
    assert_eq!(closed.series_end_year, None);
    assert_eq!(closed.filter_year_text(), "2020–2021");
}
