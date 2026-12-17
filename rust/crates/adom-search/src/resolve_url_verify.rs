use super::{ResolvePlay, ResolveVerify};

/// Inverso de [`super::encode_uri_component`]: `%XX` (qualquer caixa) → byte; `+` não
/// vira espaço (query de play não usa form-urlencoded).
pub fn decode_uri_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `resolveSecret || debridApiKey || ''` — mesma precedência de `sign.ts`.
pub fn effective_resolve_secret(resolve_secret: &str, debrid_api_key: &str) -> String {
    if !resolve_secret.is_empty() {
        resolve_secret.to_string()
    } else {
        debrid_api_key.to_string()
    }
}

/// Chave de debrid do segmento de config (abre `dk` selado com o secret).
pub fn debrid_api_key_from_encoded(encoded: &str, resolve_secret: &str) -> String {
    let defaults = serde_json::Value::Object(serde_json::Map::new());
    let Some(opts) = adom_core::decode_config(encoded, &defaults, resolve_secret) else {
        return String::new();
    };
    opts.get("debridApiKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

/// Segredo efetivo para esta requisição: env `RESOLVE_SECRET` ou `dk` da URL.
pub fn resolve_secret_for(resolve_secret: &str, encoded: Option<&str>) -> String {
    if !resolve_secret.is_empty() {
        return resolve_secret.to_string();
    }
    match encoded {
        Some(enc) => debrid_api_key_from_encoded(enc, ""),
        None => String::new(),
    }
}

/// Verifica o HMAC do play. Não toca rede/debrid.
pub fn verify_resolve_play(play: &ResolvePlay, secret: &str) -> ResolveVerify {
    if play.info_hash.len() != 40 || !play.info_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return ResolveVerify::InvalidHash;
    }
    if secret.is_empty() {
        return ResolveVerify::Unsigned;
    }
    if adom_core::verify_resolve(
        &play.info_hash,
        &play.ep,
        play.sig.as_deref(),
        &play.hint,
        secret,
    ) {
        ResolveVerify::Ok
    } else {
        ResolveVerify::Forbidden
    }
}
