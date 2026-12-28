//! Reserva atômica de uma chave KV com expiração.

use rusqlite::params;
use serde_json::Value;

use super::{expires_at_for, NativeKv};

impl NativeKv {
    /// `true` só para criação/renovação; disputa e TTL vencido são atômicos.
    pub fn put_json_if_absent(
        &self,
        key: &str,
        value: &Value,
        ttl_seconds: i64,
        now_ms: i64,
    ) -> Result<bool, String> {
        let encoded = serde_json::to_string(value).map_err(|err| err.to_string())?;
        let conn = self.lock();
        let inserted = conn
            .execute(
                "INSERT INTO cache (key, value, expires_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, expires_at = excluded.expires_at
                 WHERE cache.expires_at IS NOT NULL AND cache.expires_at > 0 AND cache.expires_at <= ?4",
                params![key, encoded, expires_at_for(ttl_seconds, now_ms), now_ms],
            )
            .map_err(|err| format!("reserva KV: {err}"))?;
        Ok(inserted > 0)
    }
}
