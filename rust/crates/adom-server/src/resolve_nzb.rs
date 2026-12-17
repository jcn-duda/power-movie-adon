//! `/resolve-nzb/<guid>` nativo do gateway (TorBox + Premiumize Usenet).
//!
//! Baixa o `.nzb` do NZBGeek reconstruindo a URL pelo `guid` + `NZBGEEK_API_KEY`
//! do `.env` (nunca da URL do cliente) e sobe o buffer ao debrid.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adom_core::PlayHint;
use adom_debrid::premiumize::Premiumize;
use adom_debrid::premiumize_usenet;
use adom_debrid::torbox::TorBox;
use adom_debrid::torbox_usenet::{self, NzbPlayOutcome};
use adom_debrid::{DebridError, HttpClient};
use adom_search::{resolve_nzb_from, verify_resolve_nzb, ResolveVerify};
use adom_sources::{is_valid_nzb_guid, NzbgeekClient};
use adom_store::StreamsStore;
use axum::{body::Body, response::IntoResponse};
use http::header::{CONTENT_TYPE, LOCATION};
use http::{HeaderValue, Method, Response, StatusCode};

use crate::resolve_hint::{ep_parts, hint_imdb, parse_hint_json};
use crate::resolve_native::{debrid_config, defaults_from_env};

const NZBF_TTL_MS: i64 = 5 * 60_000;
/// Lembrança do download no debrid. Longa de propósito: o download continua
/// na conta até alguém apagar, e o id velho só custa uma consulta (o
/// adaptador não acha → `NeedNzb` → cria de novo).
const NZBDL_TTL_SECS: i64 = 3 * 24 * 3600;

type NzbFileMemo = Mutex<HashMap<String, (Vec<u8>, i64)>>;

static NZB_FILE_MEMO: OnceLock<NzbFileMemo> = OnceLock::new();
static NZB_DL_MEMO: OnceLock<Mutex<HashMap<String, (String, i64)>>> = OnceLock::new();
/// Store das listas (`streams.db`), posto no boot do gateway.
static STREAMS: OnceLock<Arc<StreamsStore>> = OnceLock::new();
/// Downloads que já viraram "pronto" neste processo (chave do memo).
static READY_SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// Liga a invalidação das listas ao play: chamado uma vez, no boot.
pub fn set_streams_store(store: Arc<StreamsStore>) {
    let _ = STREAMS.set(store);
}

/// `true` só na PRIMEIRA vez que o download aparece pronto: o play seguinte
/// do mesmo stream não apaga o cache de novo.
fn first_ready(dl_key: &str) -> bool {
    READY_SEEN
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .map(|mut seen| seen.insert(dl_key.to_string()))
        .unwrap_or(false)
}

/// A lista da obra foi montada com o ⏳ (o `transfer/list` ainda não tinha o
/// download pronto) e fica no cache: sem isto o ⚡ só aparecia quando ele
/// vencesse, com o vídeo já tocando (medido em 2026-12-15).
fn invalidate_obra_on_ready(dl_key: &str, hint: &str) {
    let imdb = hint_imdb(hint);
    if imdb.is_empty() || !first_ready(dl_key) {
        return;
    }
    if let Some(store) = STREAMS.get() {
        match store.invalidate_for_obra(&imdb) {
            Ok(n) => eprintln!("[nzb] {imdb}: download pronto, {n} lista(s) invalidada(s)"),
            Err(err) => eprintln!("[nzb] {imdb}: invalidação falhou: {err}"),
        }
    }
}

pub fn is_native_resolve_nzb(method: &Method, path: &str) -> bool {
    (*method == Method::GET || *method == Method::HEAD)
        && adom_search::parse_resolve_nzb_path(path).is_some()
}

pub async fn handle(path: &str, query: Option<&str>, resolve_secret: &str) -> Response<Body> {
    let Some(play) = resolve_nzb_from(path, query) else {
        return text_res(StatusCode::BAD_REQUEST, "guid invalido");
    };
    if !is_valid_nzb_guid(&play.info_hash) {
        return text_res(StatusCode::BAD_REQUEST, "guid invalido");
    }
    let defaults = defaults_from_env();
    let Ok(config) = debrid_config(play.encoded.as_deref(), resolve_secret, &defaults) else {
        return text_res(StatusCode::NOT_FOUND, "rota não encontrada");
    };
    if !matches!(config.service.as_str(), "torbox" | "premiumize") || config.api_key.is_empty() {
        return text_res(StatusCode::NOT_FOUND, "ainda baixando");
    }
    let secret = config.secret(resolve_secret);
    match verify_resolve_nzb(&play, &secret) {
        ResolveVerify::Ok => {}
        ResolveVerify::InvalidHash => return text_res(StatusCode::BAD_REQUEST, "guid invalido"),
        ResolveVerify::Unsigned => return text_res(StatusCode::NOT_FOUND, "ainda baixando"),
        ResolveVerify::Forbidden => return text_res(StatusCode::FORBIDDEN, "assinatura invalida"),
    }

    let guid = play.info_hash.clone();
    let (season, episode) = ep_parts(&play.ep);
    let (names, year, _multi_work, dubbed) = parse_hint_json(&play.hint);
    let hint = PlayHint {
        season,
        episode,
        work: (!names.is_empty()).then_some(adom_core::WorkHint {
            names,
            year,
            pack: false,
        }),
        dubbed,
    };

    let dl_key = dl_cache_key(&config.service, &config.api_key, &guid);
    let cached_dl_id = get_dl_memo(&dl_key);
    let Ok(http) = HttpClient::new() else {
        return text_res(StatusCode::BAD_GATEWAY, "cliente http indisponivel");
    };

    // Primeiro o download já lembrado, SEM o `.nzb`: cada `t=get` conta no
    // limite de downloads da conta do NZBGeek, e o play que volta ao mesmo
    // stream não precisa dele. Só quando o debrid não tem mais o download
    // (`NeedNzb`) o `.nzb` é baixado e o download recriado.
    let mut outcome = run_adapter(
        &config.service,
        http.clone(),
        &config.api_key,
        &guid,
        None,
        &hint,
        cached_dl_id.as_deref(),
    )
    .await;
    if matches!(outcome, Ok(NzbPlayOutcome::NeedNzb)) {
        let nzb_bytes = match fetch_nzb_cached(&guid).await {
            Ok(bytes) => bytes,
            Err(msg) => return text_res(StatusCode::BAD_GATEWAY, msg),
        };
        outcome = run_adapter(
            &config.service,
            http,
            &config.api_key,
            &guid,
            Some(&nzb_bytes),
            &hint,
            None,
        )
        .await;
    }

    log_outcome(&guid, &config.service, cached_dl_id.is_some(), &outcome);
    if matches!(outcome, Ok(NzbPlayOutcome::Ready { .. })) {
        invalidate_obra_on_ready(&dl_key, &play.hint);
    }
    let prepare = query.is_some_and(|q| q.split('&').any(|p| p == "prepare=1"));
    respond(outcome, &dl_key, cached_dl_id.as_deref(), prepare)
}

fn respond(
    outcome: Result<NzbPlayOutcome, DebridError>,
    dl_key: &str,
    remembered: Option<&str>,
    prepare: bool,
) -> Response<Body> {
    use serde_json::json;
    let status = |body| {
        (
            [(http::header::CACHE_CONTROL, "no-store")],
            axum::Json(body),
        )
            .into_response()
    };
    match outcome {
        Ok(NzbPlayOutcome::Ready { url, download_id }) => {
            set_dl_memo(dl_key, &download_id);
            if prepare {
                return status(json!({"state":"ready","url":url}));
            }
            let Ok(loc) = HeaderValue::from_str(&url) else {
                return text_res(StatusCode::BAD_GATEWAY, "url invalida");
            };
            (StatusCode::FOUND, [(LOCATION, loc)]).into_response()
        }
        Ok(NzbPlayOutcome::Pending {
            download_id,
            progress,
        }) => {
            if let Some(id) = download_id.as_deref().filter(|id| Some(*id) != remembered) {
                set_dl_memo(dl_key, id);
            }
            if prepare {
                if download_id.is_none() {
                    return status(
                        json!({"state":"failed","message":"O serviço não confirmou o download Usenet."}),
                    );
                }
                return status(json!({"state":"preparing","progress":progress}));
            }
            text_res(StatusCode::NOT_FOUND, "ainda baixando")
        }
        Ok(NzbPlayOutcome::NeedNzb) if prepare => status(json!({"state":"failed"})),
        Ok(NzbPlayOutcome::NeedNzb) => text_res(StatusCode::NOT_FOUND, "ainda baixando"),
        Err(DebridError::RateLimit { .. }) if prepare => {
            text_res(StatusCode::TOO_MANY_REQUESTS, "limite")
        }
        Err(_) if prepare => status(json!({
            "state":"failed","message":"Falha ao preparar o download Usenet."
        })),
        Err(err) => debrid_error_response(err),
    }
}

async fn run_adapter(
    service: &str,
    http: HttpClient,
    api_key: &str,
    guid: &str,
    nzb_bytes: Option<&[u8]>,
    hint: &PlayHint,
    cached_dl_id: Option<&str>,
) -> Result<NzbPlayOutcome, DebridError> {
    match service {
        "torbox" => {
            let tb = TorBox::new(http);
            torbox_usenet::resolve_nzb(
                &tb,
                api_key,
                guid,
                nzb_bytes,
                hint,
                cached_dl_id,
                Duration::from_millis(700),
            )
            .await
        }
        "premiumize" => {
            let pm = Premiumize::new(http);
            premiumize_usenet::resolve_nzb(
                &pm,
                api_key,
                guid,
                nzb_bytes,
                hint,
                cached_dl_id,
                Duration::from_millis(1000),
            )
            .await
        }
        // `handle` já recusou outro serviço antes de chegar aqui.
        _ => Ok(NzbPlayOutcome::Pending {
            download_id: None,
            progress: None,
        }),
    }
}

async fn fetch_nzb_cached(guid: &str) -> Result<Vec<u8>, &'static str> {
    let now = now_ms();
    let key = format!("nzbf:v1:{guid}");
    if let Some(bytes) = NZB_FILE_MEMO
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|m| {
            m.get(&key)
                .filter(|(_, exp)| *exp > now)
                .map(|(b, _)| b.clone())
        })
    {
        return Ok(bytes);
    }
    let client = NzbgeekClient::from_env().map_err(|_| "nzbgeek indisponivel")?;
    let bytes = client
        .download_nzb(guid)
        .await
        .map_err(|_| "falha ao baixar nzb")?;
    if let Ok(mut map) = NZB_FILE_MEMO
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        if map.len() > 200 {
            map.retain(|_, (_, exp)| *exp > now);
        }
        map.insert(key, (bytes.clone(), now + NZBF_TTL_MS));
    }
    Ok(bytes)
}

fn dl_cache_key(service: &str, api_key: &str, guid: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in api_key.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("nzbdl:v1:{service}:{hash:016x}:{guid}")
}

/// Memória do processo na frente; o KV nativo do `cache.db` atrás, para a
/// lembrança sobreviver ao deploy (o TorBox não tem como achar o download
/// pelo guid; sem isto cada deploy fazia o próximo play baixar 5 GB de novo).
fn get_dl_memo(key: &str) -> Option<String> {
    let now = now_ms();
    let local = NZB_DL_MEMO
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|m| {
            m.get(key)
                .filter(|(_, exp)| *exp > now)
                .map(|(v, _)| v.clone())
        });
    if local.is_some() {
        return local;
    }
    let kv = adom_debrid::native_kv::production_kv()?;
    let id = kv
        .get_json(key, now)
        .ok()
        .flatten()
        .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(str::to_string))
        .filter(|id| !id.is_empty())?;
    remember_local(key, &id, now);
    Some(id)
}

fn set_dl_memo(key: &str, val: &str) {
    let now = now_ms();
    remember_local(key, val, now);
    if let Some(kv) = adom_debrid::native_kv::production_kv() {
        if let Err(err) = kv.put_json(key, &serde_json::json!({ "id": val }), NZBDL_TTL_SECS, now) {
            eprintln!("[nzb] lembrança do download não persistiu: {err}");
        }
    }
}

fn remember_local(key: &str, val: &str, now: i64) {
    if let Ok(mut map) = NZB_DL_MEMO
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        if map.len() > 500 {
            map.retain(|_, (_, exp)| *exp > now);
        }
        map.insert(
            key.to_string(),
            (val.to_string(), now + NZBDL_TTL_SECS * 1000),
        );
    }
}

/// Uma linha por play: sem ela não dava para saber se o clique criou o
/// download. Só o prefixo do guid e o tipo — nunca chave, URL ou mensagem do
/// upstream (que pode carregar a chave).
fn log_outcome(
    guid: &str,
    service: &str,
    remembered: bool,
    outcome: &Result<NzbPlayOutcome, DebridError>,
) {
    eprintln!(
        "[nzb] play {} {service} {}{}",
        &guid[..guid.len().min(8)],
        outcome_label(outcome),
        if remembered {
            " (download lembrado)"
        } else {
            ""
        }
    );
}

fn outcome_label(outcome: &Result<NzbPlayOutcome, DebridError>) -> &'static str {
    match outcome {
        Ok(NzbPlayOutcome::Ready { .. }) => "pronto",
        Ok(NzbPlayOutcome::Pending { .. }) => "baixando",
        Ok(NzbPlayOutcome::NeedNzb) => "sem-download",
        Err(DebridError::Quota(_)) => "erro=quota",
        Err(DebridError::Auth(_)) => "erro=auth",
        Err(DebridError::RateLimit { .. }) => "erro=rate-limit",
        Err(DebridError::NoVideo(_) | DebridError::EpisodePick { .. }) => "erro=sem-video",
        Err(_) => "erro",
    }
}

fn debrid_error_response(err: DebridError) -> Response<Body> {
    let status = match &err {
        DebridError::Quota(_) => StatusCode::PAYMENT_REQUIRED,
        DebridError::Auth(_) => StatusCode::FORBIDDEN,
        DebridError::RateLimit { .. } => StatusCode::TOO_MANY_REQUESTS,
        DebridError::NoVideo(_) | DebridError::EpisodePick { .. } => StatusCode::NOT_FOUND,
        _ => StatusCode::BAD_GATEWAY,
    };
    text_res(status, err.message())
}

fn text_res(status: StatusCode, body: &str) -> Response<Body> {
    (
        status,
        [(CONTENT_TYPE, "text/plain; charset=utf-8")],
        body.to_string(),
    )
        .into_response()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
#[path = "resolve_nzb_tests.rs"]
mod tests;
