//! Parse da resposta Newznab JSON (`o=json`) do NZBGeek.

use adom_core::decode_entities;
use serde_json::Value;

use super::types::NzbgeekRawItem;

/// Extrai o ID (32-hex) de um `guid` Newznab (`https://nzbgeek.info/geekseek.php?guid=<hex>` ou bare `<hex>`).
pub fn extract_nzb_guid(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if let Some(idx) = trimmed.find("guid=") {
        let rest = &trimmed[idx + 5..];
        rest.split('&').next().unwrap_or("")
    } else if let Some(idx) = trimmed.find("id=") {
        let rest = &trimmed[idx + 3..];
        rest.split('&').next().unwrap_or("")
    } else {
        trimmed.rsplit('/').next().unwrap_or("")
    };
    let clean = candidate.trim();
    if is_valid_nzb_guid(clean) {
        Some(clean.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn is_valid_nzb_guid(guid: &str) -> bool {
    (8..=64).contains(&guid.len())
        && guid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn parse_newznab_json(bytes: &[u8]) -> Result<Vec<NzbgeekRawItem>, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| format!("json inválido: {e}"))?;
    let Some(raw_items) = value.get("channel").and_then(|c| c.get("item")) else {
        return Ok(Vec::new());
    };
    let slice: Vec<&Value> = match raw_items {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![raw_items],
        _ => return Ok(Vec::new()),
    };
    let mut out = Vec::with_capacity(slice.len());
    for item in slice {
        if let Some(mapped) = map_item(item) {
            out.push(mapped);
        }
    }
    Ok(out)
}

fn map_item(item: &Value) -> Option<NzbgeekRawItem> {
    let raw_title = item.get("title").and_then(Value::as_str)?.trim();
    if raw_title.is_empty() {
        return None;
    }
    // NZBGeek às vezes devolve `&amp;amp;` no JSON; duas passadas limpam.
    let title = decode_entities(&decode_entities(raw_title))
        .trim()
        .to_string();
    let raw_guid = match item.get("guid") {
        Some(Value::String(s)) => s.as_str(),
        Some(Value::Object(map)) => map.get("#text").and_then(Value::as_str).unwrap_or(""),
        _ => "",
    };
    let guid = extract_nzb_guid(raw_guid)?;
    let size_bytes = extract_size(item);
    let published_at = item
        .get("pubDate")
        .and_then(Value::as_str)
        .and_then(parse_pub_date);
    Some(NzbgeekRawItem {
        title,
        guid,
        size_bytes,
        published_at,
    })
}

fn extract_size(item: &Value) -> Option<f64> {
    if let Some(len) = item
        .get("enclosure")
        .and_then(|e| e.get("@attributes"))
        .and_then(|a| a.get("length"))
        .and_then(parse_f64)
    {
        return Some(len);
    }
    if let Some(len) = item.get("size").and_then(parse_f64) {
        return Some(len);
    }
    None
}

fn parse_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite() && *x > 0.0),
        Value::String(s) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite() && *x > 0.0),
        _ => None,
    }
}

fn parse_pub_date(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let normalized = if let Some(prefix) = trimmed.strip_suffix("+0000") {
        format!("{prefix}GMT")
    } else {
        trimmed.to_string()
    };
    let st = httpdate::parse_http_date(&normalized).ok()?;
    let dur = st.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(dur.as_millis() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrai_guid_de_url_e_de_hex() {
        assert_eq!(
            extract_nzb_guid(
                "https://nzbgeek.info/geekseek.php?guid=A08d5e832204d168af67d033ae7e2236"
            ),
            Some("a08d5e832204d168af67d033ae7e2236".to_string())
        );
        assert_eq!(
            extract_nzb_guid("1128b6d3766ead515850c3435dc8d61c"),
            Some("1128b6d3766ead515850c3435dc8d61c".to_string())
        );
        assert_eq!(extract_nzb_guid("../../../etc/passwd"), None);
    }

    #[test]
    fn parseia_objeto_unico_e_array_sem_vazar_link() {
        let body = br#"{
          "channel": {
            "item": {
              "title": "Deadpool.&amp;amp;.Wolverine.2024.1080p.WEB-DL",
              "guid": "https://nzbgeek.info/geekseek.php?guid=f9307f02871dad33c90cb40e0e2335e1",
              "link": "https://api.nzbgeek.info/api?t=get&id=f9307f02871dad33c90cb40e0e2335e1&apikey=SECRET",
              "enclosure": { "@attributes": { "length": "6225712000" } },
              "pubDate": "Wed, 18 Nov 2026 09:29:55 +0000"
            }
          }
        }"#;
        let items = parse_newznab_json(body).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Deadpool.&.Wolverine.2024.1080p.WEB-DL");
        assert_eq!(items[0].guid, "f9307f02871dad33c90cb40e0e2335e1");
        assert_eq!(items[0].size_bytes, Some(6225712000.0));
        assert!(items[0].published_at.is_some());
    }
}
