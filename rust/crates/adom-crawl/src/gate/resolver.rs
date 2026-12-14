//! Resolver local dos portões e sonda da faixa Flare do executor de fundo.
//!
//! Separados do executor ([`super`]) para a fonte ficar abaixo da catraca de
//! 400 linhas do CI. O contrato do `/resolve` é o da rota do resolver local:
//! 200 com o magnet no corpo texto; pendência = 503 + `gate_pending`; erro =
//! outro status com corpo textual.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

/// Idade conservadora do portão BLUDV (TTL observado de 26 a 31 dias).
pub(crate) const GATE_TTL_MS: i64 = 31 * 24 * 60 * 60 * 1_000;
pub(crate) const EXPIRED_RESPONSE: &str =
    "resolver: http 502 bludv: portao de anuncio (link expirado)";
pub(super) const PENDING: &str = "pendente no resolver (cadeia em curso ou fria)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GateFailure {
    Pending,
    Expired,
    Retryable,
}

impl GateFailure {
    /// Só o veredito completo do resolver autoriza encerrar uma pendência.
    pub(super) fn classify(error: &str) -> Self {
        match error.trim() {
            PENDING => Self::Pending,
            EXPIRED_RESPONSE => Self::Expired,
            _ => Self::Retryable,
        }
    }
}

/// Futuro de UM pagamento: `Ok(magnet)` ou o motivo de tentar de novo.
pub type GateFuture<'a> = Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;

/// Quem paga um portão. Trait para os testes injetarem um resolver falso —
/// nada aqui fala com o FlareSolverr real fora do [`HttpGateResolver`].
pub trait GateResolver: Send + Sync {
    fn resolve<'a>(&'a self, gate: &'a str, post: &'a str) -> GateFuture<'a>;
}

/// Resolver local real: `GET /resolve?url=<gate>&p=<post>&wait=1` na porta do
/// bludv. O `wait=1` é o modo bloqueante documentado da rota.
pub struct HttpGateResolver {
    base_url: String,
    timeout_ms: u64,
}

impl HttpGateResolver {
    pub fn new(host: &str, port: u16, timeout_ms: u64) -> Self {
        Self {
            base_url: format!("http://{host}:{port}"),
            timeout_ms,
        }
    }
}

impl GateResolver for HttpGateResolver {
    fn resolve<'a>(&'a self, gate: &'a str, post: &'a str) -> GateFuture<'a> {
        let base = self.base_url.clone();
        let timeout = Duration::from_millis(self.timeout_ms.max(1_000));
        Box::pin(async move {
            let client = reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .map_err(|e| format!("resolver: cliente: {e}"))?;
            // Query via builder: o encoding do gate/post fica com o reqwest.
            let resp = client
                .get(format!("{base}/resolve"))
                .query(&[("url", gate), ("p", post), ("wait", "1")])
                .send()
                .await
                .map_err(|e| format!("resolver: {e}"))?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if status.as_u16() == 503 && body.trim() == "gate_pending" {
                // Pendência reservada da rota: o magnet ainda não está pronto
                // ("tentar de novo na próxima rodada", não é erro do site).
                return Err(PENDING.to_string());
            }
            if !status.is_success() {
                return Err(format!(
                    "resolver: http {} {}",
                    status.as_u16(),
                    body.trim()
                ));
            }
            let magnet = body.trim();
            // Um 200 sem magnet (HTML de erro, vazio) não vira release.
            if !magnet.starts_with("magnet:") {
                return Err("resolver: resposta sem magnet".to_string());
            }
            Ok(magnet.to_string())
        })
    }
}

/// Sonda da faixa única do solver. Implementada pelo `CrawlPageEngine`
/// (`try_lock` no `flare_gate`): ocupado = há raspagem Flare do motor em
/// curso, e o pagamento NÃO pode enfileirar atrás dela (o solver atende UM
/// pedido por vez e é o mesmo da busca ao vivo).
///
/// Desde a Fase 2.2 o freio da rodada é ocupado_local **OU** sinal EXTERNO
/// (`gate/flare_signal.rs`: `GET /flare/busy` na admin 8711 do gateway) — o
/// gateway disputa o mesmo solver com a busca ao vivo e o colhedor.
/// Interação com os tetos: ceder por esta sonda NÃO debita o teto de
/// pagamentos (`gate_hourly`/`CRAWL_GATE_HOURLY` — a rodada morre antes de
/// tomar linha, nada é pago); o teto por site do BLUDV (o "teto em 120" do
/// plano) é o RITMO do motor, régua de outro agente — esta sonda não mexe
/// nele, só garante que o portão não entre na fila do solver quando ele está
/// ocupado de verdade: enfileirado, o callback chega fora do prazo
/// (`gate_erro=too_fast`) ou com a sessão do navegador errada
/// (`gate_erro=outro_navegador`), e a rodada se perde.
pub trait FlareProbe: Send + Sync {
    fn flare_busy(&self) -> bool;
}
