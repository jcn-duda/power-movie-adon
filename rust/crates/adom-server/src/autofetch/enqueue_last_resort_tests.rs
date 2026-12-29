//! O último recurso pelo escritor de verdade (`enqueue::run`): o que se prova é
//! o que chega ao serviço, não a escolha isolada. Nomes, tamanhos e seeders do
//! caso real (Night Life, 1989).

use adom_index::NativeKv;
use serde_json::{json, Value};

use super::enabled_from;
use crate::autofetch::enqueue::{run, Holds};
use crate::autofetch::fakes::{job, FakeDebrid, SCOPE};
use crate::autofetch::Policy;

const NOW: i64 = 1_800_000_000_000;

fn hash(n: u32) -> String {
    format!("{n:040x}")
}

/// A forma do lote real: tamanho em `f64` e seeders SÓ no rótulo (`👤 ~4`), sem
/// `_seeders`. Com inteiros e `_seeders` o teste passava e a produção não.
fn item(n: u32, title: &str, quality: &str, seeders: i64, gb: f64) -> Value {
    json!({
        "infoHash": hash(n), "title": title, "_quality": quality,
        "name": format!("[PM download] 📦 · MagnetDL · 👤 ~{seeders}"),
        "_size": gb * 1e9, "_br": false, "_dubbed": false
    })
}

const NONE: &str = "sem resolução";

fn mp4() -> Value {
    item(1, "Night Life 1989 mp4", NONE, 13, 0.26)
}

fn mkv() -> Value {
    item(2, "Night Life (1989) Mkv", NONE, 4, 1.46)
}

/// Roda o lote e devolve os hashes que o serviço recebeu.
async fn lote(items: Vec<Value>, extra: Value) -> Vec<String> {
    lote_em(FakeDebrid::accepting(), items, extra).await
}

async fn lote_em(debrid: FakeDebrid, items: Vec<Value>, extra: Value) -> Vec<String> {
    let kv = NativeKv::open_memory().unwrap();
    lote_kv(&kv, &debrid, items, extra).await;
    debrid.accepted()
}

async fn lote_kv(kv: &NativeKv, debrid: &FakeDebrid, items: Vec<Value>, extra: Value) {
    let live = json!({
        "autoFetchBr": true, "autoFetchMax": 3, "autoFetchTopSeeds": true,
        "autoFetchTopSeedsMax": 2, "autoFetchMinSeeders": 3, "autoFetchRareThreshold": 6,
        "autoFetchRareMaxSeeders": 10, "autoFetchRareMax": 4, "autoFetchQueue": false,
        "autoFetchPauseAt": 0, "autoFetchTtl": 21_600, "autoFetchSeedsMaxGb": 8,
        "autoFetchSeedsMaxQuality": "1080p", "autoFetchAnyDubbed": true
    });
    kv.put_json("cfg:v1:autofetch", &live, 86_400, NOW).unwrap();
    let mut payload =
        json!({"searchKey": "movie:tt0097972", "imdbId": "tt0097972", "items": items});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    let payload = serde_json::from_value(payload).unwrap();
    let holds = Holds::default();
    let job = job(SCOPE, payload);
    run(kv, Policy::fixture(), &holds, false, debrid, &job, NOW)
        .await
        .unwrap();
}

#[tokio::test]
async fn filme_so_com_torrent_sem_resolucao_baixa_um_o_maior() {
    assert_eq!(lote(vec![mp4(), mkv()], json!({})).await, vec![hash(2)]);
    assert_eq!(lote(vec![mp4()], json!({})).await, vec![hash(1)]);
}

#[tokio::test]
async fn havendo_opcao_melhor_o_sem_resolucao_fica_de_fora() {
    let hd = item(3, "Night Life 1989 720p", "720p", 5, 2.0);
    assert_eq!(lote(vec![mkv(), hd], json!({})).await, vec![hash(3)]);
    let mut dubbed = item(4, "Vida Noturna 1989 Dublado", NONE, 1, 1.0);
    dubbed["_br"] = json!(true);
    dubbed["_dubbed"] = json!(true);
    assert_eq!(lote(vec![mkv(), dubbed], json!({})).await, vec![hash(4)]);
}

#[tokio::test]
async fn segunda_busca_nao_baixa_o_outro() {
    let kv = NativeKv::open_memory().unwrap();
    let debrid = FakeDebrid::accepting();
    lote_kv(&kv, &debrid, vec![mp4()], json!({})).await;
    lote_kv(&kv, &debrid, vec![mp4(), mkv()], json!({})).await;
    assert_eq!(debrid.accepted(), vec![hash(1)]);
}

#[tokio::test]
async fn com_algo_pronto_no_debrid_nao_baixa_palpite() {
    let debrid = FakeDebrid::accepting().cached(&hash(1));
    let accepted = lote_em(debrid, vec![mp4(), mkv()], json!({})).await;
    assert!(accepted.is_empty(), "{accepted:?}");
}

#[tokio::test]
async fn limites_do_ultimo_recurso_continuam_valendo() {
    for (title, seeders, gb) in [
        ("Night Life (1989) Mkv", 2, 1.46),
        ("Night Life (1989) Mkv", 4, 9.5),
        ("Night Life (1989) REMUX", 4, 5.0),
        ("Night Life 1989 HDCAM", 40, 1.4),
    ] {
        let only = vec![item(5, title, NONE, seeders, gb)];
        assert!(
            lote(only, json!({})).await.is_empty(),
            "{title} {seeders} {gb}"
        );
    }
    let series = json!({"season": 1, "episode": 1});
    assert!(lote(vec![mkv()], series).await.is_empty(), "série não");
    let dubbed_only = json!({"policy": {"dubbedOnly": true}});
    assert!(
        lote(vec![mkv()], dubbed_only).await.is_empty(),
        "somente dublado"
    );
}

#[test]
fn chave_de_rollback() {
    for (raw, on) in [
        (None, true),
        (Some(""), true),
        (Some("true"), true),
        (Some("false"), false),
    ] {
        assert_eq!(enabled_from(raw), on, "{raw:?}");
    }
}
