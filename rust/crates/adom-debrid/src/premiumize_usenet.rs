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
    nzb_bytes: &[u8],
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
        let mut items: Vec<(DebridFile, String)> = Vec::new();
        for f in content
            .iter()
            .filter(|item| item.get("type").and_then(Value::as_str) == Some("file"))
        {
            let path = f
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let size = f.get("size").and_then(Value::as_f64).unwrap_or(0.0);
            let link = f
                .get("link")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            items.push((DebridFile { path, size }, link));
        }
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
