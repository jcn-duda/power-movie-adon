//! Teto, registro e meta da obra no DRENO da fila (o `takeDrainCandidate` e o
//! aceite do `drainNext` do TS). Antes desta peça o dreno passava `Some(())`
//! como reserva: iniciava acima do teto da obra, não gravava o registro
//! `autofetch:v3:o:` e deixava o marker da AllDebrid como `{id}`.

use adom_autofetch::v3::{Number, ObraStoreV3, QueueCandidate, QueueV3};
use adom_index::NativeKv;
use adom_sources::now_ms;
use serde_json::json;

use super::super::enqueue::Holds;
use super::super::fakes::{FakeDebrid, SCOPE};
use super::super::Policy;
use super::drain_one;

const SEARCH: &str = "tt1234567:1:2";
const ADAPTER: &str = "alldebrid";
const ACCOUNT: &str = "conta-de-teste";

fn hash_of(n: u32) -> String {
    format!("{n:040x}")
}

/// Config PINADA com teto de UM dublado por obra no pool `br`.
fn kv() -> NativeKv {
    let kv = NativeKv::open_memory().unwrap();
    kv.put_json(
        "cfg:v1:autofetch",
        &json!({
            "autoFetchQueue": true,
            "autoFetchQueueDepth": 6,
            "autoFetchPauseAt": 2000,
            "autoFetchMax": 1
        }),
        600,
        now_ms(),
    )
    .unwrap();
    kv
}

fn candidate(n: u32) -> QueueCandidate {
    QueueCandidate {
        info_hash: hash_of(n),
        title: Some(format!("Obra (2023) 1080p DUBLADO parte {n}\n📦 👤 3")),
        quality: Some("1080p".to_string()),
        pool: Some("br".to_string()),
        br: Some(true),
        dubbed: Some(true),
        imdb_id: Some("tt1234567".to_string()),
        season: Some(Number::from_i64(1)),
        episode: Some(Number::from_i64(2)),
        ..QueueCandidate::default()
    }
}

fn queue(kv: &NativeKv, candidates: &[QueueCandidate], now: i64) {
    QueueV3::new(kv)
        .write_queue(SEARCH, candidates, 600, 6, Some((ADAPTER, ACCOUNT)), now)
        .unwrap();
}

fn queued_hashes(kv: &NativeKv, now: i64) -> Vec<String> {
    QueueV3::new(kv)
        .read_queue(SEARCH, now)
        .unwrap()
        .into_iter()
        .map(|candidate| candidate.info_hash)
        .collect()
}

fn accepting() -> FakeDebrid {
    FakeDebrid {
        known: true,
        accept: true,
        ..FakeDebrid::default()
    }
}

#[tokio::test]
async fn dreno_grava_registro_da_obra_e_meta_da_evicao_no_marker() {
    let kv = kv();
    let now = now_ms();
    queue(&kv, &[candidate(1)], now);
    let holds = Holds::default();

    let report = drain_one(
        &kv,
        Policy::fixture(),
        &holds,
        false,
        &accepting(),
        SCOPE,
        SEARCH,
        now,
    )
    .await
    .unwrap();
    assert_eq!(report.started, Some(hash_of(1)));

    let marker = QueueV3::new(&kv)
        .marker(ADAPTER, ACCOUNT, &hash_of(1), now)
        .unwrap()
        .expect("marker do aceite");
    let obra = marker["obra"].as_str().unwrap_or("");
    assert!(
        !obra.is_empty(),
        "marker sem obra: a evicção F6 recusa ({marker})"
    );
    assert_eq!(marker["pool"], "br");
    assert_eq!(marker["title"], "Obra (2023) 1080p DUBLADO parte 1");

    // O registro é a chave que a evicção lê: o MESMO digest do marker.
    let entries = ObraStoreV3::new(&kv)
        .read(&format!("autofetch:v3:o:{obra}"), now)
        .unwrap();
    assert_eq!(
        entries.len(),
        1,
        "o aceite drenado entra no registro da obra"
    );
    assert_eq!(entries[0].hash, hash_of(1));
    assert_eq!(entries[0].pool, "br");
}

#[tokio::test]
async fn dreno_respeita_o_teto_da_obra_e_adia_sem_descartar() {
    let kv = kv();
    let now = now_ms();
    queue(&kv, &[candidate(1), candidate(2)], now);
    let holds = Holds::default();
    let debrid = accepting();

    let first = drain_one(
        &kv,
        Policy::fixture(),
        &holds,
        false,
        &debrid,
        SCOPE,
        SEARCH,
        now,
    )
    .await
    .unwrap();
    assert_eq!(first.started, Some(hash_of(1)));

    // Teto 1 no pool br: a segunda parte da MESMA obra não pode iniciar.
    let second = drain_one(
        &kv,
        Policy::fixture(),
        &holds,
        false,
        &debrid,
        SCOPE,
        SEARCH,
        now,
    )
    .await
    .unwrap();
    assert_eq!(second.started, None, "o dreno passou do teto da obra");
    assert_eq!(
        queued_hashes(&kv, now),
        vec![hash_of(2)],
        "teto fechado ADIA: o candidato continua na fila"
    );
}

#[tokio::test]
async fn recusa_do_servico_devolve_a_vaga_da_obra() {
    let kv = kv();
    let now = now_ms();
    queue(&kv, &[candidate(1)], now);
    let holds = Holds::default();
    let refusing = FakeDebrid {
        known: true,
        accept: false,
        ..FakeDebrid::default()
    };

    let refused = drain_one(
        &kv,
        Policy::fixture(),
        &holds,
        false,
        &refusing,
        SCOPE,
        SEARCH,
        now,
    )
    .await
    .unwrap();
    assert_eq!(refused.started, None);

    // A vaga voltou: com o serviço aceitando, o MESMO candidato inicia.
    let accepted = drain_one(
        &kv,
        Policy::fixture(),
        &holds,
        false,
        &accepting(),
        SCOPE,
        SEARCH,
        now,
    )
    .await
    .unwrap();
    assert_eq!(
        accepted.started,
        Some(hash_of(1)),
        "a recusa prendeu a vaga da obra"
    );
}
