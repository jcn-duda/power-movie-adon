//! Veredito de cache POR SERVIÇO — costura entre `DebridCheck` e os adaptadores.
//! Réguas ficam no `adom-core::debrid_cache_verdict`; a chave chega do caller.
//!
//! - Real-Debrid: consulta o LEDGER (`rdc:v2`, read-only via `peek_state`).
//!   `DEBRID_RD_LEDGER=off` -> `Unknown`; `DEBRID_RD_ORACLE` sem sonda -> `Unknown`;
//!   `DEBRID_RD_GATE` serializa escrita (checagem é leitura).
//! - AllDebrid: `/magnet/upload` real. Limpeza segura (`DEBRID_AL_CLEANUP=on`)
//!   exige `holds_complete` + inventário; fatos chegam via `check_service_report_with`.

use std::time::Duration;

use adom_core::{
    failure_reason, failure_verdict, normalize_cache_result, CacheAnswer, CacheVerdict,
    UnusableReason,
};
use serde_json::{json, Value};

use crate::alldebrid::AllDebrid;
use crate::alldebrid_cleanup::{CleanupMode, DurablePeek};
use crate::debridlink::DebridLink;
use crate::error::DebridError;
use crate::holds_feed::HoldsFacts;
use crate::http::HttpClient;
use crate::premiumize::Premiumize;
use crate::realdebrid::RealDebrid;
use crate::store::Store;
use crate::torbox::TorBox;

#[path = "verdict_ledger.rs"]
mod verdict_ledger;
use verdict_ledger::{now_ms, rd_ledger_known, rd_renew_hits};
pub use verdict_ledger::{
    rd_gate_enabled, rd_ledger_enabled, rd_oracle_available, rd_oracle_enabled,
};

#[path = "verdict_files.rs"]
pub(crate) mod verdict_files;
use verdict_files::{pack_files_max_from_env, spawn_reads_then_cleanup, wanted_hashes};

#[path = "verdict_opts.rs"]
mod verdict_opts;
pub(crate) use verdict_opts::alldebrid_opts;

/// Serviço desconhecido (não é erro de rede nem de conta).
pub const UNKNOWN_SERVICE: &str = "unknown_service";

/// Veredito já normalizado, no formato de `checkCached` do TS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    pub cached: Vec<String>,
    pub known: bool,
    /// `auth`/`quota` — a conta não vai responder; a lista volta P2P.
    pub unusable: Option<(UnusableKind, String)>,
}

/// Veredito + se a checagem chegou a falar com o serviço. `attempted:false`
/// libera o fallback Node sem risco de segundo upload (AllDebrid).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceCheck {
    pub outcome: CheckOutcome,
    pub attempted: bool,
}

/// Só os dois motivos que o núcleo considera `unusable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnusableKind {
    Auth,
    Quota,
}

impl UnusableKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Quota => "quota",
        }
    }
}

/// Serviço conhecido? (mesma lista do despacho da API.)
pub fn is_known_service(service: &str) -> bool {
    matches!(
        service,
        "premiumize" | "realdebrid" | "alldebrid" | "torbox" | "debridlink"
    )
}

/// Um hash do veredito está no cache? Comparação em lower-case (o adaptador
/// devolve os hashes já normalizados).
pub fn is_cached(outcome: &CheckOutcome, hash: &str) -> bool {
    let lower = hash.to_lowercase();
    outcome.cached.contains(&lower)
}

/// Checa UM serviço com a chave do caller. Erro só para serviço desconhecido;
/// falha de rede/conta vira veredito (`Unknown` ou `Unusable`), nunca pânico.
pub async fn check_service(
    service: &str,
    api_key: &str,
    hashes: &[String],
    timeout: Option<Duration>,
    store: Option<&Store>,
) -> Result<CheckOutcome, String> {
    Ok(
        check_service_report(service, api_key, hashes, timeout, store)
            .await?
            .outcome,
    )
}

/// Como [`check_service`], mas em modo silencioso (`quiet`): não grava `fsz`/`tsz`.
pub async fn check_service_quiet(
    service: &str,
    api_key: &str,
    hashes: &[String],
    timeout: Option<Duration>,
    store: Option<&Store>,
) -> Result<CheckOutcome, String> {
    Ok(
        check_service_inner(service, api_key, hashes, &[], timeout, store, None, true)
            .await?
            .outcome,
    )
}

/// Igual a [`check_service`], mas informa se a checagem chegou a falar com o
/// serviço (`attempted`). O `adom-search` usa isso para decidir o fallback
/// Node da AllDebrid: sem upload enviado, é seguro perguntar de novo; depois
/// de um upload real, um segundo só dobraria o lixo na conta.
pub async fn check_service_report(
    service: &str,
    api_key: &str,
    hashes: &[String],
    timeout: Option<Duration>,
    store: Option<&Store>,
) -> Result<ServiceCheck, String> {
    check_service_report_with(service, api_key, hashes, timeout, store, None).await
}

/// Igual a [`check_service_report`], mas recebe os fatos do feed de holds do
/// Node (AllDebrid). `None` = caminho antigo: a nativa é READ-ONLY (limpeza só
/// com `holds_complete`, que ninguém provou).
///
/// Os fatos só valem com `DEBRID_AL_CLEANUP=on`; mesmo ON, [`HoldsFacts::covers`]
/// é reconferido aqui — um `holds_complete` sem `evaluated` cobrindo o lote não
/// autoriza nada (fail-closed).
pub async fn check_service_report_with(
    service: &str,
    api_key: &str,
    hashes: &[String],
    timeout: Option<Duration>,
    store: Option<&Store>,
    facts: Option<&HoldsFacts>,
) -> Result<ServiceCheck, String> {
    // Comportamento de sempre: nenhum hash pedido para leitura de arquivos.
    check_service_report_files(service, api_key, hashes, &[], timeout, store, facts).await
}

/// Igual a [`check_service_report_with`], mas pede a LISTA DE ARQUIVOS de
/// `file_hashes` (o build escolhe packs e itens sem tamanho/resolução).
///
/// - TorBox: a lista vem na própria checagem e é gravada em `fsz`.
/// - AllDebrid: só magnets PRONTOS pedidos são lidos, até
///   `DEBRID_PACK_FILES_PER_CHECK`, em fundo e ANTES da limpeza (ver
///   `verdict_files`). A leitura não depende de `DEBRID_AL_CLEANUP`.
/// - Premiumize: os pedidos em cache são lidos por `/transfer/directdl` em
///   fundo, até 2 por checagem (`premiumize_files`).
/// - Demais serviços ignoram `file_hashes` (não expõem árvore aqui).
///
/// A resposta nunca espera a leitura: o veredito sai como antes.
pub async fn check_service_report_files(
    service: &str,
    api_key: &str,
    hashes: &[String],
    file_hashes: &[String],
    timeout: Option<Duration>,
    store: Option<&Store>,
    facts: Option<&HoldsFacts>,
) -> Result<ServiceCheck, String> {
    check_service_inner(
        service,
        api_key,
        hashes,
        file_hashes,
        timeout,
        store,
        facts,
        false,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn check_service_inner(
    service: &str,
    api_key: &str,
    hashes: &[String],
    file_hashes: &[String],
    timeout: Option<Duration>,
    store: Option<&Store>,
    facts: Option<&HoldsFacts>,
    quiet: bool,
) -> Result<ServiceCheck, String> {
    if !is_known_service(service) {
        return Err(UNKNOWN_SERVICE.to_string());
    }
    let client = match HttpClient::new() {
        Ok(client) => client,
        Err(_) => {
            return Ok(ServiceCheck {
                outcome: into_outcome(unknown_verdict()),
                attempted: false,
            })
        }
    };
    let (verdict, attempted) = match service {
        "premiumize" => match Premiumize::new(client.clone())
            .check_cached(api_key, hashes, timeout)
            .await
        {
            Ok(report) => {
                if !quiet {
                    // Lista de arquivos dos pedidos em cache, em fundo (`fsz`).
                    crate::premiumize_files::spawn_reads(
                        client,
                        api_key,
                        &report.cached,
                        file_hashes,
                        timeout,
                    );
                    // Total do torrent (`tsz`), antes do veredito: só grava, nunca espera.
                    let totals = report
                        .totals
                        .iter()
                        .map(|(hash, bytes)| (hash.clone(), *bytes as f64))
                        .collect();
                    crate::file_sizes::spawn_record(Vec::new(), totals);
                }
                (record(report.cached, report.complete), true)
            }
            Err(err) => (err_verdict(&err), true),
        },
        "torbox" => match TorBox::new(client)
            .check_cached(api_key, hashes, file_hashes, timeout)
            .await
        {
            Ok(report) => {
                if !quiet {
                    // Lista de vídeos (`fsz`) que o TorBox leu na checagem.
                    crate::file_sizes::spawn_record(
                        crate::file_sizes::torbox_files(&report.files),
                        Vec::new(),
                    );
                }
                (record(report.cached, report.complete), true)
            }
            Err(err) => (err_verdict(&err), true),
        },
        "alldebrid" => {
            // `DEBRID_AL_CLEANUP` (default OFF) é a única porta para apagar.
            // Mesmo ON, o plano só nasce com `holds_complete` + inventário. O
            // hold volátil do autofetch mora no Node: ou os fatos chegam pelo
            // feed in-process (`DEBRID_AL_HOLDS=on`), ou a nativa segue
            // read-only — nunca "completo" por omissão.
            let cleanup = CleanupMode::from_env();
            // O leitor do `cache.db` do Node serve dois papéis nesta checagem:
            // filtro de upload (`adrm`, sempre) e guarda durável da limpeza.
            let durable = DurablePeek::from_env();
            let mut opts = alldebrid_opts(cleanup, timeout, facts, hashes, api_key, &durable);
            opts.file_hashes = wanted_hashes(file_hashes);
            opts.pack_files_max = pack_files_max_from_env();
            let ad = AllDebrid::new(client);
            match ad.check_cached_report(api_key, hashes, &opts).await {
                Ok(report) => {
                    // Fire-and-forget, como o `dropMagnets` do Node: a resposta
                    // nunca espera. Leitura dos pedidos ANTES do plano (que
                    // pode apagar o magnet pronto); sem nada disso, não spawna.
                    spawn_reads_then_cleanup(
                        &ad,
                        api_key,
                        report.files_to_read.clone(),
                        report.cleanup.clone(),
                        timeout,
                    );
                    (record(report.cached, report.complete), report.attempted)
                }
                Err(failure) => (err_verdict(&failure.error), failure.attempted),
            }
        }
        "realdebrid" => {
            let ledger_on = rd_ledger_enabled();
            let peek = RealDebrid::new(client)
                .check_cached(hashes, |hash| rd_ledger_known(hash, store, ledger_on));
            let verdict = record(peek.cached, peek.complete);
            rd_renew_hits(store, &verdict.cached);
            (verdict, true)
        }
        // Debrid-Link não publica cache (`cacheCheck = false`): a lista vazia é
        // "não sei", NUNCA "nada em cache". `Set` aqui viraria `known:true` e
        // esconderia a lista inteira sob `cachedOnly`; o Node devolve
        // `known:false` e manda tudo pelo `/resolve` (degradado).
        _ => match DebridLink::new(client).check_cached().await {
            Ok(_) => (
                normalize_cache_result(CacheAnswer::Record {
                    cached: Vec::new(),
                    complete: Some(crate::debridlink::CACHE_CHECK),
                }),
                false,
            ),
            Err(err) => (err_verdict(&err), false),
        },
    };
    // Gap D4: hash VIVO medido na checagem alimenta o magnetdb com a MESMA
    // chave do play (`magnet_alive`). O Real-Debrid fica fora — o veredito
    // dele vem do ledger (evidência que o play já registrou), não de uma
    // medição no serviço; bad/lie seguem exclusivos do play.
    if attempted && service != "realdebrid" && !verdict.cached.is_empty() {
        crate::magnet_alive::spawn(service, api_key, &verdict.cached);
    }
    Ok(ServiceCheck {
        outcome: into_outcome(verdict),
        attempted,
    })
}

/// Resposta fechada de adaptador (`complete == Some(false)` é o único
/// "não sei" — ausente e `null` contam como fechado).
fn record(cached: Vec<String>, complete: bool) -> CacheVerdict {
    normalize_cache_result(CacheAnswer::Record {
        cached,
        complete: Some(complete),
    })
}

fn unknown_verdict() -> CacheVerdict {
    CacheVerdict {
        cached: Vec::new(),
        known: false,
        unusable: None,
    }
}

fn err_verdict(err: &DebridError) -> CacheVerdict {
    let is_auth = err.kind() == "auth";
    let is_quota = err.kind() == "quota";
    let is_rate = err.kind() == "rate_limit";
    failure_verdict(failure_reason(is_auth, is_quota, is_rate), err.message())
}

fn into_outcome(verdict: CacheVerdict) -> CheckOutcome {
    CheckOutcome {
        cached: verdict.cached,
        known: verdict.known,
        unusable: verdict.unusable.map(|mark| {
            let kind = match mark.reason {
                UnusableReason::Auth => UnusableKind::Auth,
                UnusableReason::Quota => UnusableKind::Quota,
            };
            (kind, mark.message)
        }),
    }
}

/// Veredito de sucesso da checagem (usado pela rota interna, que monta o
/// `CheckOpts` com os fatos de limpeza do corpo).
pub fn cached_outcome(cached: Vec<String>, complete: bool) -> CheckOutcome {
    into_outcome(record(cached, complete))
}

/// Mesma classificação de erro do adaptador: auth/quota viram `unusable`,
/// rate limit continua `known:false` (transitório, nunca condena).
pub fn error_outcome(err: &DebridError) -> CheckOutcome {
    into_outcome(err_verdict(err))
}

/// JSON da resposta da rota `/debrid/check` (mesma forma para os 5 serviços).
///
/// `blocked` sempre sai no corpo (vazio inclusive): são os hashes que o
/// anti-reenchimento (`adrm`) tirou do `/magnet/upload` na AllDebrid — o Node
/// usa a lista para o escape "pronto no inventário" e os demais serviços nunca
/// têm o que devolver. `known`/`complete` continuam intocados: bloqueado não é
/// "frio conhecido" nem ausência de resposta.
pub fn outcome_json(outcome: &CheckOutcome, blocked: &[String]) -> Value {
    json!({
        "cached": outcome.cached,
        "blocked": blocked,
        "complete": outcome.known,
        "known": outcome.known,
        "unusable": match &outcome.unusable {
            Some((kind, message)) => json!({ "reason": kind.as_str(), "message": message }),
            None => Value::Null,
        },
    })
}

#[cfg(test)]
#[path = "verdict_tests.rs"]
mod verdict_tests;
