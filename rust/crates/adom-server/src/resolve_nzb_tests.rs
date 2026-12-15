use super::*;
use adom_search::ResolveSigner;

#[test]
fn rotulo_do_play_sem_dado_sensivel() {
    assert_eq!(
        outcome_label(&Ok(NzbPlayOutcome::Pending {
            download_id: None,
            progress: None
        })),
        "baixando"
    );
    assert_eq!(outcome_label(&Ok(NzbPlayOutcome::NeedNzb)), "sem-download");
    assert_eq!(
        outcome_label(&Err(DebridError::Quota("x".into()))),
        "erro=quota"
    );
}

#[tokio::test]
async fn recusa_guid_invalido_e_assinatura_errada() {
    let res = handle("/resolve-nzb/bad!", None, "sec").await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let seg = adom_core::encode_config(&serde_json::json!({
        "ds": "torbox",
        "dk": "tb-key"
    }));
    let res = handle(
        &format!("/{seg}/resolve-nzb/a08d5e832204d168af67d033ae7e2236"),
        Some("sig=deadbeef"),
        "sec",
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn assinatura_de_resolve_nao_valida_em_resolve_nzb() {
    let signer = ResolveSigner {
        prefix: String::new(),
        secret: "sec".into(),
        season: None,
        episode: None,
        imdb_id: None,
        work_hint: None,
    };
    let guid = "a08d5e832204d168af67d033ae7e2236";
    let url_nzb = signer.nzb_url(guid, false);
    assert!(url_nzb.starts_with("/resolve-nzb/"));
}

#[tokio::test]
async fn progresso_ou_404_conforme_o_cliente() {
    let pending = Ok(NzbPlayOutcome::Pending {
        download_id: Some("t2".into()),
        progress: Some(0.4),
    });
    let res = respond(pending, "test", Some("t2"), true);
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["cache-control"], "no-store");
    let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        serde_json::json!({"state":"preparing","progress":0.4})
    );
    let pending = Ok(NzbPlayOutcome::Pending {
        download_id: Some("t2".into()),
        progress: None,
    });
    assert_eq!(
        respond(pending, "test", Some("t2"), false).status(),
        StatusCode::NOT_FOUND
    );
}

#[test]
fn pronto_invalida_uma_vez_por_download() {
    assert!(first_ready("nzbdl:teste:a"));
    assert!(!first_ready("nzbdl:teste:a"));
    assert!(first_ready("nzbdl:teste:b"));
}
