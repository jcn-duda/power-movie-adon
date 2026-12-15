//! Play Usenet (NZB) no TorBox: `createusenetdownload` + `mylist` + `requestdl`.

use std::time::Duration;

use adom_core::{pick_file, DebridFile, PickOutcome, PlayHint};
use reqwest::Method;
use serde_json::Value;

use crate::error::DebridError;
use crate::http::Call;
use crate::torbox::TorBox;

const CALL_TIMEOUT: Duration = Duration::from_millis(8_000);
const MAX_POLLS: u32 = 4;

#[derive(Debug, Clone, PartialEq)]
pub enum NzbPlayOutcome {
    Ready {
        url: String,
        download_id: String,
    },
    Pending {
        download_id: Option<String>,
        progress: Option<f64>,
    },
    /// O download lembrado não existe mais no debrid e não veio `.nzb` para
    /// criar outro: o chamador baixa o `.nzb` e chama de novo. Assim o play
    /// que reaproveita um download não gasta um `t=get` do NZBGeek.
    NeedNzb,
}

pub(crate) fn nzb_progress(entry: &Value) -> Option<f64> {
    let raw = entry.get("progress")?;
    let n = raw
        .as_f64()
        .or_else(|| raw.as_str()?.trim().parse::<f64>().ok())?;
    (0.0..=100.0)
        .contains(&n)
        .then_some(if n > 1.0 { n / 100.0 } else { n })
}

pub fn multipart_nzb_body(
    boundary: &str,
    fields: &[(&str, &str)],
    filename: &str,
    nzb: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(nzb.len() + 512);
    for (k, v) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes(),
        );
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/x-nzb\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(nzb);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

pub async fn resolve_nzb(
    tb: &TorBox,
    api_key: &str,
    guid: &str,
    nzb_bytes: Option<&[u8]>,
    hint: &PlayHint,
    cached_dl_id: Option<&str>,
    poll_wait: Duration,
) -> Result<NzbPlayOutcome, DebridError> {
    if tb.base.is_empty() {
        return Err(DebridError::other("TORBOX_API_BASE invalida"));
    }
    if let Some(dl_id) = cached_dl_id.filter(|s| !s.is_empty()) {
        if let Some(entry) = fetch_entry(tb, api_key, dl_id).await? {
            if is_ready(&entry) {
                if let Some(url) = request_link(tb, api_key, dl_id, &entry, hint).await? {
                    return Ok(NzbPlayOutcome::Ready {
                        url,
                        download_id: dl_id.to_string(),
                    });
                }
            }
            return Ok(NzbPlayOutcome::Pending {
                progress: nzb_progress(&entry),
                download_id: Some(dl_id.to_string()),
            });
        }
    }

    let Some(nzb_bytes) = nzb_bytes else {
        return Ok(NzbPlayOutcome::NeedNzb);
    };
    let boundary = "----AdomNzbBoundary7MA4YWxkTrZu0gW";
    let body = multipart_nzb_body(boundary, &[], &format!("{guid}.nzb"), nzb_bytes);
    let url = format!("{}/usenet/createusenetdownload", tb.base);
    let created = tb
        .client
        .json(Call {
            method: Method::POST,
            url,
            headers: vec![
                ("Authorization".into(), format!("Bearer {api_key}")),
                (
                    "Content-Type".into(),
                    format!("multipart/form-data; boundary={boundary}"),
                ),
            ],
            body: Some(body),
            timeout: CALL_TIMEOUT,
            abort_safe: false,
        })
        .await
        .map_err(map_torbox_err)?;

    let Some(dl_id) = created
        .as_ref()
        .and_then(|v| v.get("data"))
        .and_then(|d| d.get("usenetdownload_id"))
        .and_then(|v| match v {
            Value::Number(n) => Some(n.to_string()),
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            _ => None,
        })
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
        if let Some(entry) = fetch_entry(tb, api_key, &dl_id).await? {
            progress = nzb_progress(&entry).or(progress);
            if is_ready(&entry) {
                if let Some(url) = request_link(tb, api_key, &dl_id, &entry, hint).await? {
                    return Ok(NzbPlayOutcome::Ready {
                        url,
                        download_id: dl_id,
                    });
                }
            }
        }
    }

    Ok(NzbPlayOutcome::Pending {
        progress,
        download_id: Some(dl_id),
    })
}

fn map_torbox_err(err: DebridError) -> DebridError {
    if err.message().contains("PLAN_RESTRICTED_FEATURE") {
        return DebridError::Quota("TorBox Usenet requer plano Pro".into());
    }
    err
}

async fn fetch_entry(
    tb: &TorBox,
    api_key: &str,
    dl_id: &str,
) -> Result<Option<Value>, DebridError> {
    let url = format!("{}/usenet/mylist?id={dl_id}", tb.base);
    let res = tb
        .client
        .json(Call {
            method: Method::GET,
            url,
            headers: vec![("Authorization".into(), format!("Bearer {api_key}"))],
            body: None,
            timeout: CALL_TIMEOUT,
            abort_safe: false,
        })
        .await?;
    let data = res.and_then(|v| v.get("data").cloned());
    Ok(match data {
        Some(Value::Array(mut arr)) => arr.drain(..).next(),
        Some(obj @ Value::Object(_)) => Some(obj),
        _ => None,
    })
}

fn is_ready(entry: &Value) -> bool {
    entry.get("download_present").and_then(Value::as_bool) == Some(true)
        || entry.get("download_finished").and_then(Value::as_bool) == Some(true)
}

async fn request_link(
    tb: &TorBox,
    api_key: &str,
    dl_id: &str,
    entry: &Value,
    hint: &PlayHint,
) -> Result<Option<String>, DebridError> {
    let files = entry
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if files.is_empty() {
        return Ok(None);
    }
    let mut items: Vec<(String, DebridFile)> = Vec::with_capacity(files.len());
    for f in &files {
        let Some(id) = f
            .get("id")
            .map(|v| v.to_string().trim_matches('"').to_string())
        else {
            continue;
        };
        let path = f
            .get("short_name")
            .or_else(|| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let size = f.get("size").and_then(Value::as_f64).unwrap_or(0.0);
        items.push((id, DebridFile { path, size }));
    }
    let view: Vec<DebridFile> = items.iter().map(|(_, f)| f.clone()).collect();
    let chosen_id = match pick_file(&view, hint) {
        PickOutcome::File { path, .. } => items
            .into_iter()
            .find(|(_, f)| f.path == path)
            .map(|(id, _)| id),
        PickOutcome::Empty => return Ok(None),
        PickOutcome::Error {
            code,
            evidence,
            context,
        } => return Err(DebridError::from_pick(code, evidence, context)),
    };
    let Some(file_id) = chosen_id else {
        return Ok(None);
    };
    let url = format!(
        "{}/usenet/requestdl?token={api_key}&usenet_id={dl_id}&file_id={file_id}",
        tb.base
    );
    let res = tb
        .client
        .json(Call {
            method: Method::GET,
            url,
            headers: vec![("Authorization".into(), format!("Bearer {api_key}"))],
            body: None,
            timeout: CALL_TIMEOUT,
            abort_safe: false,
        })
        .await?;
    Ok(res
        .and_then(|v| v.get("data").and_then(Value::as_str).map(str::to_string))
        .filter(|u| !u.is_empty()))
}
