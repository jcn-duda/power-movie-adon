//! Contratos de gatilho do prefetch E+1 na resposta do `/resolve`.

use std::sync::Arc;

use adom_debrid::play::PlayOutcome;
use http::StatusCode;

use super::*;

#[tokio::test]
async fn play_series_get_com_link_agenda_e_mais_um_sem_esperar_prefetch() {
    let (path, query) = signed("torbox");
    let prefetch = Arc::new(RecordingPrefetch::default());
    let ctx = NativeContext {
        resolve_secret: SECRET.into(),
        resolver: FixedResolver::new(Ok(PlayOutcome {
            url: Some("https://cdn.test/play.mkv".into()),
            ..PlayOutcome::default()
        })),
        bridge: RecordingBridge::new(false),
        effects: Arc::new(RecordingEffects::default()),
        is_get: true,
        prefetch: Some(prefetch.clone()),
    };
    let response = resolve_native::handle(&path, query.as_deref(), &ctx).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    let calls = prefetch.0.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].imdb, "tt0944947");
    assert_eq!((calls[0].season, calls[0].episode), (2, 6));
    assert_eq!(calls[0].service, "torbox");
}

#[tokio::test]
async fn prefetch_nao_dispara_em_head_sem_link_ou_sem_contexto() {
    for (is_get, url, has_prefetch) in [
        (false, Some("https://cdn.test/a.mkv"), true),
        (true, None, true),
        (true, Some("https://cdn.test/a.mkv"), false),
    ] {
        let (path, query) = signed("torbox");
        let prefetch = Arc::new(RecordingPrefetch::default());
        let ctx = NativeContext {
            resolve_secret: SECRET.into(),
            resolver: FixedResolver::new(Ok(PlayOutcome {
                url: url.map(str::to_string),
                ..PlayOutcome::default()
            })),
            bridge: RecordingBridge::new(false),
            effects: Arc::new(RecordingEffects::default()),
            is_get,
            prefetch: has_prefetch.then(|| prefetch.clone() as Arc<dyn NextEpisodePrefetch>),
        };
        let _ = resolve_native::handle(&path, query.as_deref(), &ctx).await;
        assert!(prefetch.0.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn filme_location_invalido_e_episodio_zero_nao_agendam() {
    let (movie_path, movie_query) = signed_movie("torbox");
    assert!(
        adom_search::resolve_play_from(&movie_path, movie_query.as_deref())
            .unwrap()
            .ep
            .is_empty()
    );
    for (path, query, url) in [
        (movie_path, movie_query, "https://cdn.test/movie.mkv"),
        {
            let (path, query) = signed("torbox");
            (path, query, "invalid\nlocation")
        },
        {
            let (path, query) = signed_episode("torbox", 2, 0);
            (path, query, "https://cdn.test/episode.mkv")
        },
    ] {
        let prefetch = Arc::new(RecordingPrefetch::default());
        let ctx = NativeContext {
            resolve_secret: SECRET.into(),
            resolver: FixedResolver::new(Ok(PlayOutcome {
                url: Some(url.to_string()),
                ..PlayOutcome::default()
            })),
            bridge: RecordingBridge::new(false),
            effects: Arc::new(RecordingEffects::default()),
            is_get: true,
            prefetch: Some(prefetch.clone()),
        };
        let response = resolve_native::handle(&path, query.as_deref(), &ctx).await;
        assert_eq!(
            response.status(),
            if url == "invalid\nlocation" {
                StatusCode::BAD_GATEWAY
            } else {
                StatusCode::FOUND
            }
        );
        assert!(prefetch.0.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn episodio_especial_s00e01_agenda_s00e02() {
    let (path, query) = signed_episode("torbox", 0, 1);
    let prefetch = Arc::new(RecordingPrefetch::default());
    let ctx = NativeContext {
        resolve_secret: SECRET.into(),
        resolver: FixedResolver::new(Ok(PlayOutcome {
            url: Some("https://cdn.test/episode.mkv".into()),
            ..PlayOutcome::default()
        })),
        bridge: RecordingBridge::new(false),
        effects: Arc::new(RecordingEffects::default()),
        is_get: true,
        prefetch: Some(prefetch.clone()),
    };
    assert_eq!(
        resolve_native::handle(&path, query.as_deref(), &ctx)
            .await
            .status(),
        StatusCode::FOUND
    );
    let calls = prefetch.0.lock().unwrap();
    assert_eq!((calls[0].season, calls[0].episode), (0, 2));
}
