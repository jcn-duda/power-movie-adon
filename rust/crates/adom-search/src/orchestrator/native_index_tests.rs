use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use adom_core::{BankRow, InstantMagnet, InstantSource, InstantWork, WorkTarget};

use crate::cache::MemorySwrStore;
use crate::internal_types::ReleaseEntry;
use crate::orchestrator::index_source::{
    BankFilterCtx, IndexedReleaseWire, MagnetBankSource, ReleaseIndexSource,
};
use crate::orchestrator::{Orchestrator, OrchestratorConfig};

use super::follow_up_count;
use crate::orchestrator::finish::SearchInput;
use crate::orchestrator::index_effects::FollowUpKind;
use crate::orchestrator::SearchMeta;

#[path = "native_index_tests_part2.rs"]
mod part2;

struct FakeIndex {
    releases: Vec<IndexedReleaseWire>,
    partial: bool,
    records: Mutex<Vec<ReleaseEntry>>,
}

impl FakeIndex {
    fn new(releases: Vec<IndexedReleaseWire>, partial: bool) -> Self {
        FakeIndex {
            releases,
            partial,
            records: Mutex::new(Vec::new()),
        }
    }
}

impl ReleaseIndexSource for FakeIndex {
    fn lookup(
        &self,
        _imdb: &str,
        _season: Option<i64>,
        _episode: Option<i64>,
        _now_ms: i64,
    ) -> Vec<IndexedReleaseWire> {
        self.releases.clone()
    }

    fn is_partial(
        &self,
        _imdb: &str,
        _season: Option<i64>,
        _episode: Option<i64>,
        _now_ms: i64,
    ) -> bool {
        self.partial
    }

    fn record(
        &self,
        entry: &ReleaseEntry,
        _now_ms: i64,
        _bank: Option<&dyn Fn(&[String]) -> Vec<BankRow>>,
    ) -> Result<usize, String> {
        self.records.lock().unwrap().push(entry.clone());
        Ok(entry.items.len())
    }
}

struct FakeBank {
    works: Vec<InstantWork>,
    sources: BTreeMap<String, Vec<InstantSource>>,
    br_row: bool,
    uris: BTreeMap<String, String>,
    marks: Mutex<Vec<(Vec<Value>, Vec<Value>)>>,
}

impl FakeBank {
    fn new(works: Vec<InstantWork>, sources: BTreeMap<String, Vec<InstantSource>>) -> Self {
        FakeBank {
            works,
            sources,
            br_row: false,
            uris: BTreeMap::new(),
            marks: Mutex::new(Vec::new()),
        }
    }
}

impl MagnetBankSource for FakeBank {
    fn works_for_obra_many(
        &self,
        _imdb: &str,
        _targets: &[WorkTarget],
        _limit_per_target: usize,
        _max_total: usize,
        _indexers: Option<&[String]>,
    ) -> Vec<InstantWork> {
        self.works.clone()
    }

    fn sources_for_many(&self, _hashes: &[String]) -> BTreeMap<String, Vec<InstantSource>> {
        self.sources.clone()
    }

    fn bank_rows_many(&self, hashes: &[String]) -> Vec<BankRow> {
        hashes
            .iter()
            .map(|hash| BankRow {
                hash: hash.clone(),
                uri: self.uris.get(hash).cloned().unwrap_or_default(),
                title: String::new(),
            })
            .collect()
    }

    fn mark_filter_outcome(
        &self,
        entered: &[Value],
        survivors: &[Value],
        _ctx: &BankFilterCtx,
        _now_ms: i64,
    ) -> bool {
        self.marks
            .lock()
            .unwrap()
            .push((entered.to_vec(), survivors.to_vec()));
        true
    }

    fn has_br_row(&self, _imdb: &str, _targets: &[WorkTarget]) -> bool {
        self.br_row
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(1_000_000)
}

fn release(
    hash: &str,
    is_br: bool,
    dubbed: bool,
    quality: &str,
    indexer: &str,
) -> IndexedReleaseWire {
    IndexedReleaseWire {
        hash: hash.to_string(),
        title: format!("Filme 2024 1080p {hash}"),
        size: Some(100),
        indexer: indexer.to_string(),
        tracker: None,
        is_br,
        dubbed,
        quality: quality.to_string(),
        seeders: 10,
        seen_at: now_ms(),
        lied: false,
        source: None,
        media_source: None,
    }
}

fn instant_work(hash: &str, title: &str, passed: i64) -> InstantWork {
    InstantWork {
        hash: hash.to_string(),
        passed_filter: passed,
        last_seen: now_ms() - 1_000,
        first_seen: now_ms() - 10_000,
        magnet: Some(InstantMagnet {
            hash: hash.to_string(),
            uri: format!("magnet:?xt=urn:btih:{hash}&dn={title}"),
            title: title.to_string(),
            size: 1_000,
            is_br: true,
            dubbed: true,
            quality: "1080p".to_string(),
            seeders_max: 5,
            seeders_last: 5,
            last_seen: now_ms() - 1_000,
            lied: false,
        }),
    }
}

fn sources(hash: &str) -> BTreeMap<String, Vec<InstantSource>> {
    let mut map = BTreeMap::new();
    map.insert(
        hash.to_string(),
        vec![InstantSource {
            indexer: "bludv".to_string(),
            tracker: "BluDV".to_string(),
            last_seen: now_ms() - 1_000,
            allowed: false, // o orquestrador recalcula
        }],
    );
    map
}

fn input(kind: &str, options: Value) -> SearchInput {
    SearchInput {
        kind: kind.to_string(),
        id: "tt1234567".to_string(),
        encoded: Some("e30".to_string()),
        prefix: "http://localhost".to_string(),
        options,
        key: "streams:v21:movie:tt1234567".to_string(),
        now_ms: now_ms(),
        deadline_at: None,
        fence: Default::default(),
    }
}

fn meta(season: Option<i64>, episode: Option<i64>) -> SearchMeta {
    SearchMeta {
        imdb_id: "tt1234567".to_string(),
        season,
        episode,
        name: "Filme".to_string(),
        names: vec!["Filme".to_string()],
        year: json!("2024"),
        ..SearchMeta::default()
    }
}

fn config() -> OrchestratorConfig {
    OrchestratorConfig::default()
}

fn orch(cfg: OrchestratorConfig, index: Option<FakeIndex>, bank: Option<FakeBank>) -> Orchestrator {
    let mut orch = Orchestrator::new(cfg, Arc::new(MemorySwrStore::new()));
    if let Some(index) = index {
        orch = orch.with_index_source(Arc::new(index));
    }
    if let Some(bank) = bank {
        orch = orch.with_bank_source(Arc::new(bank));
    }
    orch
}

#[tokio::test]
async fn indice_coberto_responde_com_a_marca_da_foto() {
    let indexed = vec![release(
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        true,
        true,
        "1080p",
        "bludv",
    )];
    let orch = orch(config(), Some(FakeIndex::new(indexed, false)), None);
    let scan = orch
        .native_index_scan(
            &input("movie", json!({"providers": ["jackett"]})),
            &meta(None, None),
        )
        .await;
    assert!(!scan.is_partial);
    assert!(scan.index_covered);
    assert_eq!(scan.index_items.len(), 1);
    assert!(scan.index_items[0].from_snapshot, "foto do índice");
    assert!(scan.index_items[0].is_br);
    // Coberto com BR dublado comprovado: nenhum follow-up.
    assert!(scan.follow_up.actions.is_empty());
}

#[tokio::test]
async fn fast_path_do_indice_leva_o_selo_da_foto() {
    let indexed = vec![release(
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        true,
        true,
        "1080p",
        "bludv",
    )];
    let orch = orch(config(), Some(FakeIndex::new(indexed, false)), None);
    let fast = orch
        .native_fast_path(
            &input("movie", json!({"providers": ["jackett"]})),
            &meta(None, None),
        )
        .await
        .expect("índice cobre");
    assert!(!fast.instant);
    assert_eq!(fast.items.len(), 1);
    // Desde 2026-11-14 a foto do índice leva 📦 até o vivo confirmar o hash.
    assert!(fast.items[0].from_snapshot, "via do índice leva 📦");
    assert!(!fast.items[0].from_fallback, "foto não é reserva bloqueada");
}

#[tokio::test]
async fn instantanea_do_banco_leva_selo_e_fallback_fetchable() {
    let bank = FakeBank::new(
        vec![instant_work(
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "Filme 2024 1080p Dublado",
            1,
        )],
        sources("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
    );
    let orch = orch(
        config(),
        Some(FakeIndex::new(Vec::new(), false)),
        Some(bank),
    );
    let scan = orch
        .native_index_scan(
            &input(
                "movie",
                json!({"providers": ["jackett"], "preferDubbed": true}),
            ),
            &meta(None, None),
        )
        .await;
    assert!(scan.instant_eligible, "acervo cobre o pool");
    assert_eq!(scan.instant_items.len(), 1);
    assert!(scan.instant_items[0].from_fallback, "selo 📦");
    assert_eq!(
        scan.instant_items[0]
            .extra
            .get("fallbackFetchable")
            .and_then(|v| v.as_bool()),
        Some(true)
    );
    assert!(
        scan.follow_up.miss,
        "índice vazio continua enfileirando miss"
    );
    assert_eq!(
        follow_up_count(&scan.follow_up, FollowUpKind::HarvesterMiss),
        1
    );
}

/// Banco primeiro: coleta de 60 dias atrás (fora do teto de 30) ainda abre do
/// acervo; o tail traz o ao vivo. Só o `_ALWAYS` desligado volta a barrar.
#[tokio::test]
async fn instantanea_com_foto_velha_responde_do_banco() {
    let scan = foto_velha_scan(config()).await;
    assert!(scan.instant_eligible, "acervo velho ainda responde");
    assert!(!scan.instant_items.is_empty());
}

#[tokio::test]
async fn instantanea_com_foto_velha_e_janela_ligada_nao_responde() {
    let mut cfg = config();
    cfg.magnet_bank_instant_always = false;
    assert!(!foto_velha_scan(cfg).await.instant_eligible);
}

async fn foto_velha_scan(
    cfg: OrchestratorConfig,
) -> crate::orchestrator::native_index::NativeIndexOutcome {
    let mut work = instant_work(
        "cccccccccccccccccccccccccccccccccccccccc",
        "Filme 2024 1080p Dublado",
        1,
    );
    work.last_seen = now_ms() - 60 * 86_400_000;
    if let Some(magnet) = work.magnet.as_mut() {
        magnet.last_seen = work.last_seen;
    }
    let bank = FakeBank::new(
        vec![work],
        sources("cccccccccccccccccccccccccccccccccccccccc"),
    );
    let orch = orch(cfg, Some(FakeIndex::new(Vec::new(), false)), Some(bank));
    orch.native_index_scan(
        &input("movie", json!({"providers": ["jackett"]})),
        &meta(None, None),
    )
    .await
}

/// "1 KB" gravado no índice é a marca de tamanho desconhecido das fontes BR.
#[test]
fn indice_nao_devolve_o_tamanho_sentinela() {
    let mut row = release("a", true, true, "1080p", "vacatorrent");
    row.size = Some(1_024);
    assert_eq!(
        super::super::native_index_wire::release_to_raw(&row, false).size_bytes,
        None
    );
    row.size = Some(2_000_000_000);
    assert_eq!(
        super::super::native_index_wire::release_to_raw(&row, false).size_bytes,
        Some(2_000_000_000.0)
    );
}
