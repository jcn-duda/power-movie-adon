//! Play Usenet (NZB) no Premiumize: `transfer/create` + `transfer/list` + `folder/list`/`item/details`.

use std::collections::HashSet;
use std::time::Duration;

use adom_core::{pick_file, DebridFile, PickOutcome, PlayHint};
use reqwest::Method;
use serde_json::Value;

use crate::error::DebridError;
use crate::http::Call;
use crate::premiumize::Premiumize;
use crate::torbox_usenet::{multipart_nzb_body, nzb_progress, NzbPlayOutcome};

const CALL_TIMEOUT: Duration = Duration::from_millis(8_000);
const MAX_POLLS: u32 = 4;

pub async fn resolve_nzb(
    pm: &Premiumize,
    api_key: &str,
    guid: &str,
    nzb_bytes: Option<&[u8]>,
    hint: &PlayHint,
    cached_dl_id: Option<&str>,
    poll_wait: Duration,
) -> Result<NzbPlayOutcome, DebridError> {
    if pm.base.is_empty() {
        return Err(DebridError::other("PREMIUMIZE_API_BASE invalida"));
    }
    // Download já existente na conta: pelo id lembrado OU pelo nome do
    // transfer. O Premiumize nomeia o transfer com o nome do arquivo enviado
    // (`<guid>.nzb`, medido em 2026-12-14), então a conta é a memória — vale
    // depois de deploy e para download iniciado por outra instância.
    let wanted = cached_dl_id.filter(|s| !s.is_empty());
    if let Some(entry) = find_transfer(pm, api_key, wanted, guid).await? {
        let tr_id = entry
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(url) = resolve_finished(pm, api_key, &entry, hint).await? {
            return Ok(NzbPlayOutcome::Ready {
                url,
                download_id: tr_id,
            });
        }
        if wanted == Some(tr_id.as_str())
            && entry.get("status").and_then(Value::as_str) == Some("error")
        {
            return Err(DebridError::other("falha no transfer usenet"));
        }
        if entry.get("status").and_then(Value::as_str) != Some("error") {
            return Ok(NzbPlayOutcome::Pending {
                progress: nzb_progress(&entry),
                download_id: (!tr_id.is_empty()).then_some(tr_id),
            });
        }
    }

    let Some(nzb_bytes) = nzb_bytes else {
        return Ok(NzbPlayOutcome::NeedNzb);
    };
    let boundary = "----AdomPmNzbBoundary7MA4YWxkTrZu0gW";
    let body = multipart_nzb_body(
        boundary,
        &[("apikey", api_key)],
        &transfer_name(guid),
        nzb_bytes,
    );
    let url = format!("{}/transfer/create", pm.base);
    let created = pm
        .client
        .json(Call {
            method: Method::POST,
            url,
            headers: vec![(
                "Content-Type".into(),
                format!("multipart/form-data; boundary={boundary}"),
            )],
            body: Some(body),
            timeout: CALL_TIMEOUT,
            abort_safe: false,
        })
        .await?;

    let Some(tr_id) = created
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    else {
        return Ok(NzbPlayOutcome::Pending {
            download_id: None,
            progress: None,
        });
    };

    let mut progress = None;
    for attempt in 0..MAX_POLLS {
        if attempt > 0 && !poll_wait.is_zero() {
            tokio::time::sleep(poll_wait).await;
        }
        if let Some(entry) = find_transfer(pm, api_key, Some(&tr_id), guid).await? {
            progress = nzb_progress(&entry).or(progress);
            if let Some(url) = resolve_finished(pm, api_key, &entry, hint).await? {
                return Ok(NzbPlayOutcome::Ready {
                    url,
                    download_id: tr_id,
                });
            }
            if entry.get("status").and_then(Value::as_str) == Some("error") {
                let msg = entry
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("falha no transfer usenet");
                return Err(DebridError::other(msg));
            }
        }
    }

    Ok(NzbPlayOutcome::Pending {
        progress,
        download_id: Some(tr_id),
    })
}

/// Nome do arquivo enviado — e, por consequência, do transfer na conta.
pub fn transfer_name(guid: &str) -> String {
    format!("{}.nzb", guid.trim().to_ascii_lowercase())
}

/// `guid` de um transfer criado por este addon (`<guid>.nzb`); `None` para
/// qualquer outro transfer da conta (torrent, NZB enviado à mão…).
pub fn guid_of_transfer(entry: &Value) -> Option<String> {
    let name = entry.get("name").and_then(Value::as_str)?.trim();
    let stem = name
        .strip_suffix(".nzb")
        .or_else(|| name.strip_suffix(".NZB"))?;
    let ok = (8..=64).contains(&stem.len())
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| stem.to_ascii_lowercase())
}

async fn list_transfers(pm: &Premiumize, api_key: &str) -> Result<Vec<Value>, DebridError> {
    let url = format!("{}/transfer/list?apikey={api_key}", pm.base);
    let res = pm
        .client
        .json(Call {
            method: Method::GET,
            url,
            headers: Vec::new(),
            body: None,
            timeout: CALL_TIMEOUT,
            abort_safe: false,
        })
        .await?;
    Ok(res
        .and_then(|v| v.get("transfers").cloned())
        .and_then(|v| match v {
            Value::Array(arr) => Some(arr),
            _ => None,
        })
        .unwrap_or_default())
}

/// O transfer pelo id (quando lembrado) ou, sem ele, pelo nome `<guid>.nzb`.
/// Entre vários do mesmo guid, o que não falhou vence.
async fn find_transfer(
    pm: &Premiumize,
    api_key: &str,
    tr_id: Option<&str>,
    guid: &str,
) -> Result<Option<Value>, DebridError> {
    let transfers = list_transfers(pm, api_key).await?;
    if let Some(id) = tr_id {
        if let Some(hit) = transfers
            .iter()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(id))
        {
            return Ok(Some(hit.clone()));
        }
    }
    let guid = guid.trim().to_ascii_lowercase();
    let mut same: Vec<&Value> = transfers
        .iter()
        .filter(|t| guid_of_transfer(t).as_deref() == Some(guid.as_str()))
        .collect();
    same.sort_by_key(|t| t.get("status").and_then(Value::as_str) == Some("error"));
    Ok(same.first().map(|t| (*t).clone()))
}

/// Guids (dentre `guids`) com transfer TERMINADO na conta: o único ⚡
/// verdadeiro do Usenet no Premiumize. O serviço não tem cache de NZB — o
/// `cache/check` diz "não" para qualquer identificador e reenviar o mesmo
/// `.nzb` baixa tudo de novo (medido em 2026-12-14) —, então "pronto" só pode
/// ser "já baixado nesta conta". Uma chamada por busca.
pub async fn ready_guids(
    pm: &Premiumize,
    api_key: &str,
    guids: &[String],
) -> Result<HashSet<String>, DebridError> {
    if pm.base.is_empty() || guids.is_empty() {
        return Ok(HashSet::new());
    }
    let wanted: HashSet<String> = guids
        .iter()
        .map(|g| g.trim().to_ascii_lowercase())
        .collect();
    let transfers = list_transfers(pm, api_key).await?;
    Ok(transfers
        .iter()
        .filter(|t| t.get("status").and_then(Value::as_str) == Some("finished"))
        .filter_map(guid_of_transfer)
        .filter(|g| wanted.contains(g))
        .collect())
}

async fn resolve_finished(
    pm: &Premiumize,
    api_key: &str,
    entry: &Value,
    hint: &PlayHint,
) -> Result<Option<String>, DebridError> {
    if entry.get("status").and_then(Value::as_str) != Some("finished") {
        return Ok(None);
    }
    if let Some(folder_id) = entry
        .get("folder_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        let items = list_folder_files(pm, api_key, folder_id).await?;
        if items.is_empty() {
            return Ok(None);
        }
        let view: Vec<DebridFile> = items.iter().map(|(f, _)| f.clone()).collect();
        return match pick_file(&view, hint) {
            PickOutcome::File { path, .. } => Ok(items
                .into_iter()
                .find(|(f, _)| f.path == path)
                .and_then(|(_, link)| (!link.is_empty()).then_some(link))),
            PickOutcome::Empty => Ok(None),
            PickOutcome::Error {
                code,
                evidence,
                context,
            } => Err(DebridError::from_pick(code, evidence, context)),
        };
    }
    if let Some(file_id) = entry
        .get("file_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        let url = format!("{}/item/details?apikey={api_key}&id={file_id}", pm.base);
        let res = pm
            .client
            .json(Call {
                method: Method::GET,
                url,
                headers: Vec::new(),
                body: None,
                timeout: CALL_TIMEOUT,
                abort_safe: false,
            })
            .await?;
        return Ok(res
            .and_then(|v| v.get("link").and_then(Value::as_str).map(str::to_string))
            .filter(|u| !u.is_empty()));
    }
    Ok(None)
}

/// Até onde descer nas subpastas do transfer. O NZB costuma extrair numa
/// pasta própria (às vezes duas: release/Sample); mais fundo que isso é lixo.
const MAX_FOLDER_DEPTH: usize = 3;
/// Teto de `folder/list` por play: cada chamada custa ~8s no pior caso.
const MAX_FOLDER_CALLS: usize = 6;

/// Arquivos do transfer, descendo nas subpastas. Ler só o primeiro nível
/// deixava o play em "ainda baixando" para sempre quando o NZB extraía numa
/// subpasta: a raiz não tinha vídeo e a lista vazia vira `None`.
/// O `path` leva a subpasta na frente (`pasta/arquivo.mkv`), como no torrent:
/// o `pick_file` decide pelo nome do arquivo e só cai no caminho se precisar.
async fn list_folder_files(
    pm: &Premiumize,
    api_key: &str,
    root_id: &str,
) -> Result<Vec<(DebridFile, String)>, DebridError> {
    let mut items: Vec<(DebridFile, String)> = Vec::new();
    let mut pending: Vec<(String, String, usize)> = vec![(root_id.to_string(), String::new(), 0)];
    let mut calls = 0;
    while let Some((folder_id, prefix, depth)) = pending.pop() {
        if calls >= MAX_FOLDER_CALLS {
            break;
        }
        calls += 1;
        let url = format!("{}/folder/list?apikey={api_key}&id={folder_id}", pm.base);
        let res = pm
            .client
            .json(Call {
                method: Method::GET,
                url,
                headers: Vec::new(),
                body: None,
                timeout: CALL_TIMEOUT,
                abort_safe: false,
            })
            .await?;
        let content = res
            .and_then(|v| v.get("content").cloned())
            .and_then(|v| match v {
                Value::Array(arr) => Some(arr),
                _ => None,
            })
            .unwrap_or_default();
        for entry in &content {
            let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
            let path = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            match entry.get("type").and_then(Value::as_str) {
                Some("file") => {
                    let size = entry.get("size").and_then(Value::as_f64).unwrap_or(0.0);
                    let link = entry
                        .get("link")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    items.push((DebridFile { path, size }, link));
                }
                Some("folder") if depth + 1 < MAX_FOLDER_DEPTH => {
                    if let Some(id) = entry
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        pending.push((id.to_string(), path, depth + 1));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(items)
}

#[cfg(test)]
#[path = "premiumize_usenet_tests.rs"]
mod tests;
