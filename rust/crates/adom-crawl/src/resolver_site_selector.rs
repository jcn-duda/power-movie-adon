//! Seletor de domínio com failover para resolvers BR.
//!
//! Port de `resolvers/site-selector.ts`. Mantém lista de URLs candidatas
//! (primary + CSV do .env + fallbacks) e faz probe quando o site falha N
//! vezes consecutivas, trocando para o primeiro candidato que responder OK.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::resolver_parking::{looks_parked, PROBE_BODY_CAP};
use reqwest::{Client, Response};
use url::Url;

/// User-Agent usado no probe (mesmo do TS `USER_AGENT`).
const PROBE_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/122 Safari/537.36";

/// Timeout do probe individual (ms).
const PROBE_TIMEOUT_MS: u64 = 5_000;

/// Opções configuráveis do seletor.
#[derive(Debug, Clone)]
pub struct SiteSelectorOptions {
    /// TTL entre probes consecutivos (ms). Default: 30 min.
    pub probe_ttl_ms: u64,
    /// Falhas consecutivas antes de disparar probe. Default: 2.
    pub fails_before_probe: u32,
}

impl Default for SiteSelectorOptions {
    fn default() -> Self {
        Self {
            probe_ttl_ms: 30 * 60_000,
            fails_before_probe: 2,
        }
    }
}

/// Listener de mudança de domínio (callback injetado por `on_change`).
type ChangeListener = Box<dyn Fn(&str) + Send + Sync>;

/// Estado interno mutável do seletor (protegido por Mutex).
struct Inner {
    /// URL ativa atual.
    current: String,
    /// Contador de falhas consecutivas.
    consecutive_fails: u32,
    /// Instant do último probe (para TTL).
    last_probe_at: Option<Instant>,
    /// Listener de mudança de domínio.
    change_listeners: Vec<ChangeListener>,
}

/// Trava o estado interno sem deixar um `PoisonError` derrubar o resolver: um
/// panic em qualquer ponto que segure o lock viraria panic em TODA request
/// seguinte. Mesmo padrão do vizinho `profile.rs`.
fn lock(inner: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(|p| p.into_inner())
}

/// Seletor de domínio com failover automático.
///
/// Quando o site ativo falha N vezes consecutivas, faz probe em cada
/// candidato com `GET /?s=teste` e troca para o primeiro que responder OK.
pub struct SiteSelector {
    /// Rótulo do seletor (ex.: nome do site) para logs.
    tag: String,
    /// URLs candidatas (deduplicadas, ordem: primary, CSV, fallbacks).
    candidates: Vec<String>,
    /// Estado mutável compartilhado.
    inner: Arc<Mutex<Inner>>,
    /// TTL entre probes.
    probe_ttl_ms: u64,
    /// Falhas antes de probe.
    fails_before_probe: u32,
}

impl SiteSelector {
    /// Cria um novo seletor com a lista de candidatos deduplicada.
    ///
    /// `candidates` deve vir na ordem de preferência: primary, CSV, fallbacks.
    /// URLs vazias são ignoradas; duplicatas são removidas (mantém a primeira).
    pub fn new(tag: &str, candidates: Vec<String>, options: Option<SiteSelectorOptions>) -> Self {
        let opts = options.unwrap_or_default();

        // Deduplica candidatos mantendo ordem.
        let mut seen = std::collections::HashSet::new();
        let unique: Vec<String> = candidates
            .into_iter()
            .filter(|u| !u.is_empty() && seen.insert(u.clone()))
            .collect();

        let current = unique.first().cloned().unwrap_or_default();

        Self {
            tag: tag.to_string(),
            candidates: unique,
            inner: Arc::new(Mutex::new(Inner {
                current,
                consecutive_fails: 0,
                last_probe_at: None,
                change_listeners: Vec::new(),
            })),
            probe_ttl_ms: opts.probe_ttl_ms,
            fails_before_probe: opts.fails_before_probe,
        }
    }

    /// Retorna o domínio ativo atual.
    pub fn url(&self) -> String {
        lock(&self.inner).current.clone()
    }

    /// Retorna todos os hosts candidatos (hostnames únicos, sem esquema).
    pub fn hosts(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        self.candidates
            .iter()
            .filter_map(|u| parse_host(u))
            .filter(|h| seen.insert(h.clone()))
            .collect()
    }

    /// Registra falha. Se atingir o threshold e o TTL expirou, faz probe.
    ///
    /// Retorna a URL ativa após o processamento (pode ter mudado se o probe
    /// encontrou um candidato melhor).
    pub async fn note_failure(&self) -> String {
        // Incrementa contador.
        {
            let mut inner = lock(&self.inner);
            inner.consecutive_fails = inner.consecutive_fails.saturating_add(1);
        }

        // Verifica se deve fazer probe.
        let should_probe = {
            let inner = lock(&self.inner);
            if inner.consecutive_fails < self.fails_before_probe {
                return inner.current.clone();
            }
            if let Some(last) = inner.last_probe_at {
                if last.elapsed() < Duration::from_millis(self.probe_ttl_ms) {
                    return inner.current.clone();
                }
            }
            self.candidates.len() > 1
        };

        if !should_probe {
            return lock(&self.inner).current.clone();
        }

        // Faz probe.
        let winner = self.probe().await;
        self.apply_probe_result(winner)
    }

    /// Aplica o resultado do probe: TTL, contador e troca de domínio.
    ///
    /// Sem vencedor o contador de falhas é PRESERVADO. O TTL de 30 min é fixado
    /// nos DOIS braços, então preservar o contador não muda o silêncio dentro da
    /// janela: o efeito aparece depois que ela expira — com o contador zerado o
    /// seletor precisaria de 2 falhas novas para sondar, com ele preservado a
    /// primeira já sonda. `None` ficou bem mais alcançável com a guarda de
    /// parking (antes o probe quase sempre achava algum 2xx).
    fn apply_probe_result(&self, winner: Option<String>) -> String {
        let mut inner = lock(&self.inner);
        inner.last_probe_at = Some(Instant::now());
        match winner {
            Some(winner) => {
                inner.consecutive_fails = 0;
                if winner != inner.current {
                    let old = inner.current.clone();
                    inner.current = winner.clone();
                    // Notifica listeners fora do lock seria ideal, mas para
                    // simplicidade e segurança (evitar deadlock) notificamos aqui.
                    for listener in &inner.change_listeners {
                        listener(&winner);
                    }
                    eprintln!("[{}] domínio ativo mudou: {} → {}", self.tag, old, winner);
                }
                inner.current.clone()
            }
            None => {
                eprintln!(
                    "[{}] probe sem candidato vivo: mantendo {}",
                    self.tag, inner.current
                );
                inner.current.clone()
            }
        }
    }

    /// Registra sucesso: zera o contador de falhas consecutivas.
    pub fn note_success(&self) {
        let mut inner = lock(&self.inner);
        inner.consecutive_fails = 0;
    }

    /// Registra um callback para quando o domínio ativo mudar.
    pub fn on_domain_change(&self, listener: Box<dyn Fn(&str) + Send + Sync>) {
        let mut inner = lock(&self.inner);
        inner.change_listeners.push(listener);
    }

    /// Tenta cada candidato com `GET /?s=teste` e retorna o primeiro que
    /// responder com status OK (2xx) **e não for página de domínio estacionado**.
    ///
    /// O corpo é lido de propósito: um domínio expirado também responde 200, e
    /// sem a guarda o failover trocava de um site vivo para uma parking page —
    /// 200 com lista vazia no resolver, `online` no gateway e breaker fechado.
    async fn probe(&self) -> Option<String> {
        let client = match Client::builder()
            .timeout(Duration::from_millis(PROBE_TIMEOUT_MS))
            .build()
        {
            Ok(client) => client,
            Err(e) => {
                // Sem este log, "probe sem candidato vivo" mentiria: nada foi sondado.
                eprintln!("[{}] probe sem client: {e}", self.tag);
                return None;
            }
        };
        self.select(|url| read_probe(&client, url)).await
    }

    /// Escolhe o primeiro candidato vivo entre as leituras do probe.
    ///
    /// `read` é injetável para que o teste exercite a seleção sem rede — sem
    /// seam, remover a guarda deixava a suíte inteira verde.
    async fn select<F, Fut>(&self, mut read: F) -> Option<String>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = ProbeRead>,
    {
        for url in &self.candidates {
            let (text, final_host) = match read(url.clone()).await {
                ProbeRead::Body { text, final_host } => (text, final_host),
                ProbeRead::Unknown { reason } => {
                    // Sem este log, um 429/timeout/DNS no host VIVO abandonava o
                    // domínio por 30 min sem deixar rastro do motivo.
                    eprintln!(
                        "[{}] candidato ilegível no probe: {url} ({reason})",
                        self.tag
                    );
                    continue;
                }
            };
            if looks_parked(&text) {
                eprintln!(
                    "[{}] candidato descartado (domínio estacionado): {url} [host final: {final_host}]",
                    self.tag
                );
                continue;
            }
            return Some(url.clone());
        }
        None
    }
}

/// Resultado da leitura de um candidato no probe.
enum ProbeRead {
    /// Erro de rede, status não-2xx ou corpo ilegível: candidato desconhecido.
    /// A razão viaja para o log — sem ela o operador não distingue 429 de DNS.
    Unknown { reason: String },
    /// Corpo lido (truncado em `PROBE_BODY_CAP`) e host final após redirects.
    Body { text: String, final_host: String },
}

/// `GET /?s=teste` no candidato, com o corpo lido até o teto.
async fn read_probe(client: &Client, url: String) -> ProbeRead {
    let probe_url = format!("{}/?s=teste", url.trim_end_matches('/'));
    let resp = match client
        .get(&probe_url)
        .header("User-Agent", PROBE_USER_AGENT)
        .header("Accept", "text/html,application/xhtml+xml")
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(e) => {
            return ProbeRead::Unknown {
                reason: format!("rede: {e}"),
            }
        }
    };
    if !resp.status().is_success() {
        return ProbeRead::Unknown {
            reason: format!("http_{}", resp.status().as_u16()),
        };
    }
    // O reqwest segue redirects: o corpo pode ser de outro host (o registry do
    // BLUDV encadeia bludvfilmes.xyz → bludv2.com → bludv3.com).
    let final_host = resp.url().host_str().unwrap_or_default().to_lowercase();
    match read_capped(resp, PROBE_BODY_CAP).await {
        Ok(bytes) => ProbeRead::Body {
            text: String::from_utf8_lossy(&bytes).into_owned(),
            final_host,
        },
        Err(e) => ProbeRead::Unknown {
            reason: format!("corpo: {e}"),
        },
    }
}

/// Anexa `chunk` ao buffer respeitando o teto; `true` quando o teto foi atingido.
///
/// Separada de `read_capped` porque é a única parte da leitura que decide
/// memória, e é a que dá para testar sem rede.
fn push_capped(buf: &mut Vec<u8>, chunk: &[u8], cap: usize) -> bool {
    let falta = cap.saturating_sub(buf.len());
    if chunk.len() >= falta {
        buf.extend_from_slice(&chunk[..falta]);
        return true;
    }
    buf.extend_from_slice(chunk);
    false
}

/// Lê até `cap` bytes do corpo; o resto é descartado.
///
/// Truncar nunca transforma site vivo em parking: `looks_parked` só acusa corpo
/// pequeno, e 64 KB já passa do limiar de 8 KB.
async fn read_capped(mut resp: Response, cap: usize) -> Result<Vec<u8>, reqwest::Error> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if push_capped(&mut buf, &chunk, cap) {
            break;
        }
    }
    Ok(buf)
}

/// Extrai o hostname de uma URL (lowercase).
///
/// Porta de `parseHost` do TS (`new URL(s).hostname.toLowerCase()`).
fn parse_host(url_str: &str) -> Option<String> {
    Url::parse(url_str)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_lowercase()))
}

/// Classifica se uma mensagem de erro é erro de rede (vs. erro de lógica).
///
/// Port de `isNetworkError` do TS. Prefixos excluídos (não são rede):
/// `http_`, `blocked_host`, `unsupported_protocol`, `missing_redirect`,
/// `not_detail_page`, `no_magnet`, `too_many_redirects` + `extra_excluded`.
///
/// Retorna `true` se a mensagem NÃO começa com nenhum dos prefixos excluídos.
pub fn is_network_error(message: &str, extra_excluded: &str) -> bool {
    if message.is_empty() {
        return false;
    }

    let excluded_prefixes = [
        "http_",
        "blocked_host",
        "unsupported_protocol",
        "missing_redirect",
        "not_detail_page",
        "no_magnet",
        "too_many_redirects",
    ];

    // Verifica se começa com algum prefixo excluído fixo.
    for prefix in &excluded_prefixes {
        if message.starts_with(prefix) {
            return false;
        }
    }

    // Verifica prefixos extras (separados por '|').
    if !extra_excluded.is_empty() {
        for prefix in extra_excluded.split('|') {
            let trimmed = prefix.trim();
            if !trimmed.is_empty() && message.starts_with(trimmed) {
                return false;
            }
        }
    }

    true
}

#[cfg(test)]
#[path = "resolver_site_selector_tests.rs"]
mod tests;
