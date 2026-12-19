//! Duração tocável das partes de um DVD, medida no `/resolve` antes de
//! responder o JSON das partes ao app Power Movie.
//!
//! O app emenda os VOBs num `edl://` do mpv (ou numa fila do Media3), e os
//! dois estimam a duração de cada arquivo por "último PTS − primeiro PTS".
//! Quando o DVD zera o relógio no meio de uma parte (vinheta depois do filme,
//! outra célula), a estimativa vira a volta do contador de 33 bits: ~25 h a
//! mais (`adom_core::disc_pts`). Aqui, só para a parte em que o relógio volta,
//! acha-se o último quadro do relógio antigo e a parte ganha `duration` (o
//! app passa a `length=` do EDL / corte do Media3). Parte sem salto fica sem
//! o campo: a estimativa do player está certa e cortar seria o risco.
//!
//! Custo: dois Range de 128 KB por parte, em paralelo; na parte com salto,
//! busca de 8 em 8 pontos (5 rodadas para 1 GB). Teto total de 8 s: passou,
//! o JSON sai como antes. O resultado fica em memória por DVD.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{Mutex, OnceLock},
    time::Duration,
};

use adom_core::disc_pts::{self, ChunkClock, ChunkPts};
use adom_debrid::play::DiscPart;
use futures_util::future::join_all;

/// Tamanho de cada leitura: 64 setores de DVD, sempre com PTS de áudio.
pub const CHUNK: u64 = 128 * 1024;
const SECTOR: u64 = 2048;
/// Pontos lidos em paralelo por rodada da busca do salto.
const FANOUT: u64 = 8;
const MAX_ROUNDS: usize = 8;
const PROBE_BUDGET: Duration = Duration::from_secs(8);
const READ_TIMEOUT: Duration = Duration::from_secs(4);
const CACHE_CAP: usize = 256;

pub type ReadFuture<'a> = Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send + 'a>>;

/// Leitura de um trecho do VOB; trait para o teste não tocar rede.
pub trait RangeReader: Send + Sync {
    fn read<'a>(&'a self, url: &'a str, offset: u64, len: u64) -> ReadFuture<'a>;
}

/// Range HTTP direto no link do debrid.
pub struct HttpRange {
    client: reqwest::Client,
}

impl HttpRange {
    pub fn new() -> Option<Self> {
        let client = reqwest::Client::builder()
            .timeout(READ_TIMEOUT)
            .build()
            .ok()?;
        Some(Self { client })
    }
}

impl RangeReader for HttpRange {
    fn read<'a>(&'a self, url: &'a str, offset: u64, len: u64) -> ReadFuture<'a> {
        Box::pin(async move {
            let range = format!("bytes={}-{}", offset, offset + len - 1);
            let response = self
                .client
                .get(url)
                .header(reqwest::header::RANGE, range)
                .send()
                .await
                .ok()?;
            // 200 seria o arquivo inteiro (1 GB): só serve o 206.
            if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
                return None;
            }
            let body = response.bytes().await.ok()?;
            Some(body.to_vec())
        })
    }
}

fn cache() -> &'static Mutex<HashMap<String, Vec<Option<f64>>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Vec<Option<f64>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// O mesmo DVD (hash + nomes e tamanhos das partes) mede igual: o link do
/// debrid muda a cada play, o conteúdo não.
fn cache_key(info_hash: &str, parts: &[DiscPart]) -> String {
    let mut key = info_hash.to_ascii_lowercase();
    for part in parts {
        key.push_str(&format!("|{}:{}", part.name, part.size as u64));
    }
    key
}

/// As partes com `duration` onde o relógio volta. Falha ou estouro do teto
/// devolve as partes como vieram.
pub async fn with_durations(
    reader: &dyn RangeReader,
    info_hash: &str,
    mut parts: Vec<DiscPart>,
) -> Vec<DiscPart> {
    let key = cache_key(info_hash, &parts);
    let cached = cache().lock().ok().and_then(|map| map.get(&key).cloned());
    let durations = match cached {
        Some(durations) => durations,
        None => {
            let measured = tokio::time::timeout(PROBE_BUDGET, measure_all(reader, &parts)).await;
            let Ok(measured) = measured else {
                eprintln!(
                    "[resolve] {} dvd: medição do relógio passou de {} s",
                    short(info_hash),
                    PROBE_BUDGET.as_secs()
                );
                return parts;
            };
            // Leitura que falhou (debrid lento, link recusado) não vira "sem
            // salto" guardado: o próximo play mede de novo.
            let complete = measured.iter().all(Result::is_ok);
            let durations: Vec<Option<f64>> =
                measured.into_iter().map(|m| m.unwrap_or(None)).collect();
            if complete {
                if let Ok(mut map) = cache().lock() {
                    if map.len() >= CACHE_CAP {
                        map.clear();
                    }
                    map.insert(key, durations.clone());
                }
            }
            durations
        }
    };
    for (part, duration) in parts.iter_mut().zip(&durations) {
        if let Some(seconds) = duration {
            eprintln!(
                "[resolve] {} dvd: {} relógio volta, duração tocável {:.1} s",
                short(info_hash),
                part.name,
                seconds
            );
        }
        part.duration = *duration;
    }
    parts
}

fn short(info_hash: &str) -> &str {
    &info_hash[..info_hash.len().min(8)]
}

async fn measure_all(reader: &dyn RangeReader, parts: &[DiscPart]) -> Vec<Measure> {
    join_all(parts.iter().map(|part| part_duration(reader, part))).await
}

fn align(offset: u64) -> u64 {
    offset - offset % SECTOR
}

async fn read_pts(reader: &dyn RangeReader, url: &str, offset: u64) -> Option<ChunkPts> {
    let bytes = reader.read(url, offset, CHUNK).await?;
    Some(disc_pts::chunk_pts(&bytes))
}

/// `Ok(Some(segundos))` só para a parte cujo relógio volta; `Ok(None)` é
/// parte sem salto (definitivo); `Err` é leitura que não fechou.
type Measure = Result<Option<f64>, ()>;

async fn part_duration(reader: &dyn RangeReader, part: &DiscPart) -> Measure {
    if !(part.size.is_finite() && part.size > 0.0) {
        return Ok(None);
    }
    let size = part.size as u64;
    if size < 4 * CHUNK {
        return Ok(None);
    }
    jump_seconds(reader, part, size).await.ok_or(())
}

async fn jump_seconds(reader: &dyn RangeReader, part: &DiscPart, size: u64) -> Option<Option<f64>> {
    let tail_offset = align(size - CHUNK);
    let (head, tail) = futures_util::join!(
        read_pts(reader, &part.url, 0),
        read_pts(reader, &part.url, tail_offset)
    );
    let (head, tail) = (head?, tail?);
    if !disc_pts::clock_goes_back(&head, &tail)? {
        return Some(None);
    }
    let start = head.start()?;
    let ChunkClock::Before(head_last) = disc_pts::chunk_clock(&head, start) else {
        return None;
    };
    let last = find_jump(reader, &part.url, (0, head_last), tail_offset, start).await?;
    disc_pts::playable_seconds(start, last).map(Some)
}

/// Último PTS (áudio ou vídeo) do relógio antigo. `lo` é um pedaço todo no
/// relógio antigo (com o último PTS dele), `hi` um pedaço já no relógio novo.
async fn find_jump(
    reader: &dyn RangeReader,
    url: &str,
    lo: (u64, u64),
    hi: u64,
    start: u64,
) -> Option<u64> {
    let (mut lo, mut lo_last, mut hi) = (lo.0, lo.1, hi);
    for _ in 0..MAX_ROUNDS {
        if hi - lo <= CHUNK {
            return Some(lo_last);
        }
        let mut points: Vec<u64> = (1..FANOUT)
            .map(|k| align(lo + (hi - lo) * k / FANOUT))
            .filter(|offset| *offset > lo && *offset < hi)
            .collect();
        points.dedup();
        let chunks = join_all(points.iter().map(|offset| read_pts(reader, url, *offset))).await;
        let (old_lo, old_hi) = (lo, hi);
        for (offset, chunk) in points.iter().zip(chunks) {
            let Some(chunk) = chunk else { continue };
            match disc_pts::chunk_clock(&chunk, start) {
                ChunkClock::Unknown => {}
                ChunkClock::Before(last) => (lo, lo_last) = (*offset, last),
                ChunkClock::After => {
                    hi = *offset;
                    break;
                }
                ChunkClock::Boundary(last) => return Some(last),
            }
        }
        if (lo, hi) == (old_lo, old_hi) {
            return None;
        }
    }
    None
}

#[cfg(test)]
#[path = "disc_probe_tests.rs"]
mod tests;
