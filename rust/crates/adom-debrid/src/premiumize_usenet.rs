//! Play Usenet (NZB) no Premiumize: `transfer/create` + `transfer/list` + `folder/list`/`item/details`.

use std::time::Duration;

use adom_core::{pick_file, DebridFile, PickOutcome, PlayHint};
use reqwest::Method;
use serde_json::Value;

use crate::error::DebridError;
use crate::http::Call;
use crate::premiumize::Premiumize;
use crate::torbox_usenet::{multipart_nzb_body, NzbPlayOutcome};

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
    if let Some(tr_id) = cached_dl_id.filter(|s| !s.is_empty()) {
        if let Ok(Some(entry)) = find_transfer(pm, api_key, tr_id).await {
            if let Some(url) = resolve_finished(pm, api_key, &entry, hint).await? {
                return Ok(NzbPlayOutcome::Ready {
                    url,
                    download_id: tr_id.to_string(),
                });
            }
            if entry.get("status").and_then(Value::as_str) != Some("error") {
                return Ok(NzbPlayOutcome::Pending {
                    download_id: Some(tr_id.to_string()),
                });
            }
        }
    }

    let Some(nzb_bytes) = nzb_bytes else {
        return Ok(NzbPlayOutcome::NeedNzb);
    };
    let boundary = "----AdomPmNzbBoundary7MA4YWxkTrZu0gW";
    let body = multipart_nzb_body(
        boundary,
        &[("apikey", api_key)],
        &format!("{guid}.nzb"),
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
        return Ok(NzbPlayOutcome::Pending { download_id: None });
    };

    for attempt in 0..MAX_POLLS {
        if attempt > 0 && !poll_wait.is_zero() {
            tokio::time::sleep(poll_wait).await;
        }
        if let Some(entry) = find_transfer(pm, api_key, &tr_id).await? {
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
        download_id: Some(tr_id),
    })
}

async fn find_transfer(
    pm: &Premiumize,
    api_key: &str,
    tr_id: &str,
) -> Result<Option<Value>, DebridError> {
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
    let transfers = res
        .and_then(|v| v.get("transfers").cloned())
        .and_then(|v| match v {
            Value::Array(arr) => Some(arr),
            _ => None,
        })
        .unwrap_or_default();
    Ok(transfers
        .into_iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(tr_id)))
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
mod tests {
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

    async fn pm_mock() -> Premiumize {
        let app = Router::new().route("/folder/list", get(folder_list));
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
    async fn sem_download_lembrado_e_sem_nzb_pede_o_nzb_sem_rede() {
        let mut pm = Premiumize::new(HttpClient::new().expect("http"));
        pm.base = "http://127.0.0.1:9".into();
        let out = resolve_nzb(
            &pm,
            "k",
            "a08d5e832204d168af67d033ae7e2236",
            None,
            &PlayHint::default(),
            None,
            Duration::ZERO,
        )
        .await
        .expect("ok");
        assert_eq!(out, NzbPlayOutcome::NeedNzb);
    }
}
