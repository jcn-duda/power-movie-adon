use std::collections::HashMap;

use axum::extract::Query;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tokio::net::TcpListener;

use super::*;
use crate::HttpClient;

async fn folder_list(Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    // Raiz: só um .nfo e a pasta da release; o vídeo mora na subpasta.
    match q.get("id").map(String::as_str) {
        Some("root") => Json(json!({"status": "success", "content": [
            {"type": "file", "name": "info.nfo", "size": 2000, "link": "https://cdn/nfo"},
            {"type": "folder", "name": "Filme.2024.1080p", "id": "sub"}
        ]})),
        Some("sub") => Json(json!({"status": "success", "content": [
            {"type": "file", "name": "Filme.2024.1080p.mkv", "size": 4_000_000_000u64, "link": "https://cdn/filme"}
        ]})),
        _ => Json(json!({"status": "success", "content": []})),
    }
}

const PRONTO: &str = "a08d5e832204d168af67d033ae7e2236";
const BAIXANDO: &str = "1128b6d3766ead515850c3435dc8d61c";

async fn transfer_list() -> Json<Value> {
    // Nomes como o Premiumize devolve: o do arquivo enviado. O torrent da
    // conta do usuário e o NZB enviado à mão não podem virar ⚡.
    Json(json!({"status": "success", "transfers": [
        {"id": "t1", "name": format!("{PRONTO}.nzb"), "status": "finished", "folder_id": "root"},
        {"id": "t2", "name": format!("{BAIXANDO}.nzb"), "status": "running", "progress": 0.4},
        {"id": "t3", "name": "Algum.Filme.2020.1080p", "status": "finished", "folder_id": "x"},
        {"id": "t4", "name": "release qualquer.nzb", "status": "finished", "folder_id": "y"}
    ]}))
}

async fn pm_mock() -> Premiumize {
    let app = Router::new()
        .route("/folder/list", get(folder_list))
        .route("/transfer/list", get(transfer_list));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let mut pm = Premiumize::new(HttpClient::new().expect("http"));
    pm.base = format!("http://{addr}");
    pm
}

#[tokio::test]
async fn transfer_pronto_acha_video_dentro_de_subpasta() {
    let pm = pm_mock().await;
    let entry = json!({"status": "finished", "folder_id": "root"});
    let url = resolve_finished(&pm, "k", &entry, &PlayHint::default())
        .await
        .expect("ok");
    assert_eq!(url.as_deref(), Some("https://cdn/filme"));
}

#[tokio::test]
async fn guid_fora_da_conta_e_sem_nzb_pede_o_nzb() {
    let pm = pm_mock().await;
    let out = resolve_nzb(
        &pm,
        "k",
        "deadbeefdeadbeefdeadbeefdeadbeef",
        None,
        &PlayHint::default(),
        None,
        Duration::ZERO,
    )
    .await
    .expect("ok");
    assert_eq!(out, NzbPlayOutcome::NeedNzb);
}

#[test]
fn guid_do_transfer_so_para_nome_que_o_addon_cria() {
    let nome = |n: &str| json!({ "name": n });
    assert_eq!(
        guid_of_transfer(&nome(&transfer_name(PRONTO))).as_deref(),
        Some(PRONTO)
    );
    assert_eq!(guid_of_transfer(&nome("Algum.Filme.2020.1080p")), None);
    assert_eq!(guid_of_transfer(&nome("release qualquer.nzb")), None);
}

#[tokio::test]
async fn pronto_na_conta_e_so_o_transfer_terminado_do_guid_pedido() {
    let pm = pm_mock().await;
    let pedidos = vec![
        PRONTO.to_uppercase(),
        BAIXANDO.to_string(),
        "deadbeefdeadbeef".into(),
    ];
    let prontos = ready_guids(&pm, "k", &pedidos).await.expect("ok");
    assert_eq!(prontos, HashSet::from([PRONTO.to_string()]));
}

#[tokio::test]
async fn play_sem_memoria_acha_o_transfer_pelo_nome_e_nao_pede_nzb() {
    let pm = pm_mock().await;
    // Pronto na conta: toca sem `.nzb` e sem id lembrado (deploy apagou a memória).
    let out = resolve_nzb(
        &pm,
        "k",
        PRONTO,
        None,
        &PlayHint::default(),
        None,
        Duration::ZERO,
    )
    .await
    .expect("ok");
    assert_eq!(
        out,
        NzbPlayOutcome::Ready {
            url: "https://cdn/filme".into(),
            download_id: "t1".into()
        }
    );
    // Ainda baixando na conta: espera, sem baixar o `.nzb` de novo.
    let out = resolve_nzb(
        &pm,
        "k",
        BAIXANDO,
        None,
        &PlayHint::default(),
        None,
        Duration::ZERO,
    )
    .await
    .expect("ok");
    assert_eq!(
        out,
        NzbPlayOutcome::Pending {
            download_id: Some("t2".into()),
            progress: Some(0.4),
        }
    );
}
