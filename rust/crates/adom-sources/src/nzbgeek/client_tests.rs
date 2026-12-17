use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use tokio::net::TcpListener;

use crate::cache::MemoryRawStore;

use super::*;

async fn spawn_mock(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://127.0.0.1:{}/api", addr.port())
}

fn cfg(url: String) -> NzbgeekConfig {
    NzbgeekConfig {
        enabled: true,
        api_key: "test-key-secret".into(),
        url,
        timeout_ms: 2_000,
        max_results: 3,
        daily_limit: 5,
        breaker_failures: 2,
        breaker_cooldown_ms: 60_000,
        raw_ttl_secs: 3600,
        empty_ttl_secs: 300,
        allow_private_url: true,
    }
}

#[tokio::test]
async fn busca_filme_usa_cache_bruto_sem_gastar_cota() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = hits.clone();
    let app = Router::new().route(
        "/api",
        get(move |Query(q): Query<std::collections::HashMap<String, String>>| {
            let hits_c = hits_c.clone();
            async move {
                hits_c.fetch_add(1, Ordering::SeqCst);
                assert_eq!(q.get("t").map(String::as_str), Some("movie"));
                assert_eq!(q.get("imdbid").map(String::as_str), Some("1375666"));
                r#"{"channel":{"item":[{"title":"Inception.2010.1080p","guid":"https://nzbgeek.info/geekseek.php?guid=a08d5e832204d168af67d033ae7e2236","enclosure":{"@attributes":{"length":"5000000000"}}}]}}"#
            }
        }),
    );
    let url = spawn_mock(app).await;
    let client = NzbgeekClient::new(cfg(url)).unwrap();
    let store = MemoryRawStore::new();
    let args = NzbgeekSearchArgs {
        media_type: NzbgeekMediaType::Movie,
        imdb_id: "tt1375666".into(),
        title: Some("Inception".into()),
        season: None,
        episode: None,
        timeout_override_ms: None,
    };

    let first = client.search_outcome(&args, Some(&store)).await;
    let second = client.search_outcome(&args, Some(&store)).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(client.quota_snapshot(), (1, 5));
    match (first, second) {
        (NzbgeekOutcome::Items(a), NzbgeekOutcome::Items(b)) => {
            assert_eq!(a.len(), 1);
            assert_eq!(a, b);
        }
        other => panic!("esperava Items, veio {other:?}"),
    }
}

#[tokio::test]
async fn estoura_cota_diaria_e_abre_breaker_em_500() {
    let app = Router::new().route(
        "/api",
        get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "err").into_response() }),
    );
    let url = spawn_mock(app).await;
    let mut c = cfg(url);
    c.daily_limit = 2;
    c.breaker_failures = 3;
    let client = NzbgeekClient::new(c).unwrap();
    let args = NzbgeekSearchArgs {
        media_type: NzbgeekMediaType::Series,
        imdb_id: "tt0903747".into(),
        title: Some("Breaking Bad".into()),
        season: Some(1),
        episode: Some(1),
        timeout_override_ms: None,
    };

    assert_eq!(
        client.search_outcome(&args, None).await,
        NzbgeekOutcome::Failed
    );
    assert_eq!(
        client.search_outcome(&args, None).await,
        NzbgeekOutcome::Failed
    );
    assert_eq!(
        client.search_outcome(&args, None).await,
        NzbgeekOutcome::QuotaExceeded
    );
}

#[tokio::test]
async fn baixa_nzb_por_guid_e_recusa_invalido() {
    let app = Router::new().route(
        "/api",
        get(
            |Query(q): Query<std::collections::HashMap<String, String>>| async move {
                assert_eq!(q.get("t").map(String::as_str), Some("get"));
                assert_eq!(
                    q.get("id").map(String::as_str),
                    Some("a08d5e832204d168af67d033ae7e2236")
                );
                "<nzb><file/></nzb>"
            },
        ),
    );
    let url = spawn_mock(app).await;
    let client = NzbgeekClient::new(cfg(url)).unwrap();
    assert_eq!(
        client.download_nzb("../bad").await,
        Err(NzbDownloadError::InvalidGuid)
    );
    let bytes = client
        .download_nzb("a08d5e832204d168af67d033ae7e2236")
        .await
        .unwrap();
    assert!(bytes.starts_with(b"<nzb"));
}
