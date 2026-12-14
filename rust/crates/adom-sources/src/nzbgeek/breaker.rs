//! Circuit breaker local + contador diário da cota NZBGeek.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use super::config::NzbgeekConfig;

const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Default)]
struct BreakerState {
    failures: u32,
    opened_at_ms: i64,
}

#[derive(Debug, Default)]
pub struct NzbBreaker {
    inner: Mutex<BreakerState>,
}

impl NzbBreaker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self, cfg: &NzbgeekConfig, now_ms: i64) -> bool {
        if cfg.breaker_failures == 0 {
            return false;
        }
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.failures < cfg.breaker_failures {
            return false;
        }
        now_ms.saturating_sub(guard.opened_at_ms) < cfg.breaker_cooldown_ms as i64
    }

    pub fn note_failure(&self, cfg: &NzbgeekConfig, now_ms: i64) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.failures = guard.failures.saturating_add(1);
        if guard.failures >= cfg.breaker_failures {
            guard.opened_at_ms = now_ms;
            if guard.failures == cfg.breaker_failures {
                eprintln!(
                    "[nzb] circuito aberto após {} falha(s) seguidas",
                    guard.failures
                );
            }
        }
    }

    pub fn note_success(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.failures == 0 {
            return;
        }
        guard.failures = 0;
        guard.opened_at_ms = 0;
    }

    pub fn reset(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        *guard = BreakerState::default();
    }

    pub fn failures(&self) -> u32 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .failures
    }
}

#[derive(Debug, Default)]
struct QuotaState {
    day: i64,
    used: u64,
    logged_limit_day: Option<i64>,
}

/// Contador diário compartilhado por todas as instalações (chave do operador).
#[derive(Debug, Default)]
pub struct DailyQuota {
    inner: Mutex<QuotaState>,
}

impl DailyQuota {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tenta consumir 1 chamada da cota do dia UTC atual.
    /// `limit == 0` significa sem teto.
    pub fn try_consume(&self, limit: u64, now_ms: i64) -> bool {
        if limit == 0 {
            return true;
        }
        let day = now_ms.div_euclid(DAY_MS);
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.day != day {
            guard.day = day;
            guard.used = 0;
            guard.logged_limit_day = None;
        }
        if guard.used >= limit {
            if guard.logged_limit_day != Some(day) {
                guard.logged_limit_day = Some(day);
                eprintln!("[nzb] cota diária atingida ({}/{})", guard.used, limit);
            }
            return false;
        }
        guard.used += 1;
        true
    }

    pub fn snapshot(&self, limit: u64, now_ms: i64) -> (u64, u64) {
        let day = now_ms.div_euclid(DAY_MS);
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let used = if guard.day == day { guard.used } else { 0 };
        (used, limit)
    }

    pub fn reset(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        *guard = QuotaState::default();
    }
}

pub fn now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}
