//! Magnets já liberados pelo portão do BLUDV, em memória e em disco.
//!
//! Cada cadeia custa ~32 s de FlareSolverr (30 s são a espera mínima do site) e
//! só roda uma por vez. Com o cache antigo (30 min, só em memória) a espera se
//! perdia quando ninguém repetia a busca a tempo ou o container reiniciava. O
//! link do portão é estável entre aberturas do post (10 de 10 iguais, medido em
//! 2026-12-29) e vive ~um mês, daí o TTL.
//!
//! JSON e não SQLite: um único processo grava, ~1 vez a cada 30 s, e a troca
//! por `rename` nunca deixa arquivo pela metade. Falha de disco é só aviso — a
//! memória continua valendo. Falha da CADEIA nunca entra aqui.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use adom_crawl::br_core::magnet::is_valid_magnet_uri;

/// Teto de entradas: a mais velha sai primeiro (~500 bytes cada).
const MAX_ENTRIES: usize = 4_000;
const DEFAULT_TTL_MS: u64 = 30 * 24 * 60 * 60 * 1_000;
/// Mesma pasta (volume) do `cache.db` e do `crawl.db`.
const DEFAULT_PATH: &str = "data/bludv-gate-cache.json";

pub(super) static CACHE: LazyLock<GateCache> =
    LazyLock::new(|| GateCache::new(MAX_ENTRIES, ttl_from_env()));

/// `BLUDV_GATE_CACHE_TTL_MS` (default 30 dias; 0 desliga o cache).
fn ttl_from_env() -> u64 {
    std::env::var("BLUDV_GATE_CACHE_TTL_MS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(DEFAULT_TTL_MS)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Liga a gravação em disco. Só o binário chama: biblioteca e testes ficam em
/// memória, sem tocar no `data/` de ninguém. `BLUDV_GATE_CACHE_PATH` troca o
/// arquivo.
pub fn enable_persistence() {
    let path = std::env::var("BLUDV_GATE_CACHE_PATH")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_PATH.to_string());
    let loaded = CACHE.attach(PathBuf::from(path));
    println!("[resolver] bludv: {loaded} magnet(s) do portão recuperados do disco");
}

/// Magnet e o instante (epoch ms) em que foi liberado.
type Entry = (String, u64);

pub(super) struct GateCache {
    cap: usize,
    ttl_ms: u64,
    map: Mutex<HashMap<String, Entry>>,
    /// O lock também serializa as gravações: a última sempre leva o estado
    /// mais novo.
    disk: Mutex<Option<PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl GateCache {
    pub(super) fn new(cap: usize, ttl_ms: u64) -> Self {
        Self {
            cap: cap.max(1),
            ttl_ms,
            map: Mutex::new(HashMap::new()),
            disk: Mutex::new(None),
        }
    }

    fn fresh(&self, at: u64, now: u64) -> bool {
        now.saturating_sub(at) < self.ttl_ms
    }

    pub(super) fn get(&self, key: &str) -> Option<String> {
        let now = now_ms();
        lock(&self.map)
            .get(key)
            .filter(|(_, at)| self.fresh(*at, now))
            .map(|(magnet, _)| magnet.clone())
    }

    pub(super) fn set(&self, key: &str, magnet: &str) {
        self.set_at(key, magnet, now_ms());
    }

    fn set_at(&self, key: &str, magnet: &str, at: u64) {
        let mut map = lock(&self.map);
        map.insert(key.to_string(), (magnet.to_string(), at));
        while map.len() > self.cap {
            let oldest = map
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => map.remove(&k),
                None => break,
            };
        }
    }

    /// Carrega o arquivo e passa a gravar nele. Devolve quantos valeram.
    pub(super) fn attach(&self, path: PathBuf) -> usize {
        let loaded = read_file(&path);
        let now = now_ms();
        let mut count = 0;
        for (key, (magnet, at)) in loaded {
            // O arquivo é entrada externa: magnet torto não volta à busca.
            if self.fresh(at, now) && is_valid_magnet_uri(&magnet) {
                self.set_at(&key, &magnet, at);
                count += 1;
            }
        }
        *lock(&self.disk) = Some(path);
        count
    }

    /// Grava o estado atual (bloqueante). Sem disco ligado é no-op.
    pub(super) fn save(&self) {
        let disk = lock(&self.disk);
        let Some(path) = disk.as_ref() else {
            return;
        };
        let snapshot = {
            let now = now_ms();
            let mut map = lock(&self.map);
            map.retain(|_, (_, at)| self.fresh(*at, now));
            map.clone()
        };
        if let Err(err) = write_file(path, &snapshot) {
            eprintln!("[resolver] bludv: cache do portão não gravado ({err}); segue em memória");
        }
    }
}

/// Ausente é a primeira subida; ilegível vira cache vazio com aviso.
fn read_file(path: &Path) -> HashMap<String, Entry> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                eprintln!("[resolver] bludv: cache do portão não lido ({err})");
            }
            return HashMap::new();
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|err| {
        eprintln!("[resolver] bludv: cache do portão ilegível ({err}); recomeça vazio");
        HashMap::new()
    })
}

/// Temporário + `rename` na mesma pasta: queda no meio preserva o anterior.
fn write_file(path: &Path, entries: &HashMap<String, Entry>) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(entries)?)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
#[path = "bludv_gate_cache_tests.rs"]
mod tests;
