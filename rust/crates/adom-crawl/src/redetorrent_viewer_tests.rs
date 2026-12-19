//! Descoberta do RedeTorrent pelo viewer HTML do Google XML Sitemap Generator.
//!
//! O teste de integração fica aqui (fora do `discovery_service_tests.rs`, que
//! está na catraca de 400 linhas): o caminho é índice → locs → arquivo de obra
//! → URLs com lastmod, com o mesmo `SitemapDiscovery` de produção.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::discovery::fetch::SitemapFuture;
use crate::discovery::{DiscoveryOptions, SitemapDiscovery, SitemapFetch};

const REDE: &str = "redetorrent-cardigann";

struct FakeFetch(HashMap<String, String>);

impl SitemapFetch for FakeFetch {
    fn fetch<'a>(&'a self, _site: &'a str, url: &'a str) -> SitemapFuture<'a> {
        let body = self.0.get(url).cloned();
        Box::pin(async move { body.ok_or_else(|| format!("HTTP 404: {url}")) })
    }
}

#[tokio::test]
async fn redetorrent_google_viewer_index_e_obra_sao_lidos() {
    let index =
        include_str!("../../../../test/fixtures/redetorrent/sitemap-index-google-viewer.html");
    let work =
        include_str!("../../../../test/fixtures/redetorrent/movies-sitemap-google-viewer.html");
    let mut bodies = HashMap::new();
    bodies.insert(
        "https://redetorrent.xyz/sitemap.xml".to_string(),
        index.to_string(),
    );
    // O viewer devolve os locs com `www.`; o fetch segue a URL do índice.
    for path in ["/movies-sitemap.xml", "/movies-sitemap8.xml"] {
        bodies.insert(
            format!("https://www.redetorrent.xyz{path}"),
            work.to_string(),
        );
    }
    let disc = SitemapDiscovery::new(Arc::new(FakeFetch(bodies)), Duration::from_secs(5));
    let opts = DiscoveryOptions {
        emit_series: false,
        ..Default::default()
    };
    let report = disc
        .discover(REDE, &opts)
        .await
        .expect("viewer novo do índice e da obra precisa ser lido");
    assert!(report.complete_movie, "falhas: {:?}", report.failures);
    let tenet = report
        .urls
        .iter()
        .find(|u| u.url.ends_with("/tenet-2020/"))
        .expect("obra do movies-sitemap");
    assert_eq!(tenet.lastmod, "2021-09-17T07:28:38+00:00");
}
