//! Executor de fundo das pendências de portão do BLUDV (`gate-pending`).
//!
//! O parser marca o post como pendente de portão; ESTE executor paga FORA do
//! passo de raspagem: nunca no caminho da resposta, nunca dentro do prazo do
//! passo (o pagamento usa ~30s de FlareSolverr e não cabe em `step_deadline_ms`).
//! Freios, nesta ordem (barato → caro): 1) faixa Flare ocupada pula a rodada
//! (o solver é UM por vez e é o mesmo da busca ao vivo — sonda LOCAL do motor
//! E sinal EXTERNO da admin do gateway, `gate/flare_signal.rs`); 2) teto por
//! hora (`CRAWL_GATE_HOURLY`) — estourado, os pendentes ficam para a rodada
//! seguinte; 3) ociosidade pelo MESMO critério do freio de tráfego do raspador
//! (`recent_user_traffic`, mecanismo reusado, não duplicado).
//!
//! Dedupe por portão: o magnet obtido é gravado durável no `crawl_state`
//! (`gate-magnet:<gate>`) ANTES da entrega; se a entrega falhar, a rodada
//! seguinte re-entrega SEM pagar de novo. Falha de pagamento RECÚA a linha
//! (`error_backoff_ms` do motor) antes de voltar ao lote — sem recuo, a cabeça
//! da fila comia o teto por hora para sempre; "pendente" da cadeia em curso
//! repete sem recuo. A ENTREGA recusada pela ingestão recua pela mesma régua.
//! Exceção: portão EXPIRADO persistente (3º veredito "expirado" consecutivo, ou
//! a 1ª quando a linha já passou do TTL medido ~26–31 dias) vira terminal — o
//! link morreu e pagar de novo é queimar FlareSolverr à toa (`gate/failure.rs`).
//!
//! A resolução usa o RESOLVER LOCAL ([`HttpGateResolver`], porta 8700 do
//! bludv, modo bloqueante `wait=1`). Ao resolver, a release é gravada no
//! acervo pela MESMA ingestão nativa do motor ([`PageIngest`]) — commit
//! diferido. Até 2026-10-26 a entrega ainda era o `POST /internal/crawl-result`
//! ao Node, que saiu na T3-L3: todo portão pago caía em 404 e o post voltava a
//! `gate-pending` para sempre. Sem ingestão montada a rodada não paga nada
//! (`ingest-pendente`), pela mesma razão do tick do motor.

mod config;
mod defer;
mod failure;
mod flare_signal;
mod resolver;
mod work;

pub use config::GateExecutorConfig;
pub use resolver::{FlareProbe, GateFuture, GateResolver, HttpGateResolver};
pub(crate) use resolver::{EXPIRED_RESPONSE, GATE_TTL_MS};

use std::collections::HashSet;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use tokio::sync::Mutex as AsyncMutex;
use tokio::time::interval;

use crate::ingest::IngestOptions;
use crate::motor::types::{now_ms, MotorConfig};
use crate::motor::PageIngest;
use crate::sidecar::activity::recent_user_traffic;
use crate::sidecar::http_client::SidecarHttpClient;
use crate::store::ops::{CrawlStore, GateRow, MarkResult, StoreError};

/// Prefixo do estado durável que prova que o portão JÁ FOI PAGO (o magnet está
/// lá). A cadeia do resolver tem cache, mas o dedupe evita nem chamar.
const PAID_STATE_PREFIX: &str = "gate-magnet:";

/// O que uma rodada fez (legível no log e nos testes).
#[derive(Debug, Clone, PartialEq)]
pub struct GateRoundReport {
    /// Posts tomados da fila de pendências.
    pub claimed: usize,
    /// Pagamentos concluídos (magnet gravado pela ingestão e linha fechada).
    pub paid: usize,
    /// Motivo de pular a rodada INTEIRA (antes de tomar qualquer post).
    pub skipped: Option<&'static str>,
}

/// Runtime volátil do executor (janela do teto + dedupe em memória).
struct GateRuntime {
    spent_this_hour: u32,
    hour_started_at: i64,
    /// Portões pagos NESTA janela: cinto de segurança do dedupe durável.
    paid_window: HashSet<String>,
}

/// Destino de UM post na rodada.
#[derive(Debug, Clone, Copy, PartialEq)]
enum RowOutcome {
    /// Pago e gravado no acervo.
    Paid,
    /// Continua pendente (falha do resolver ou da entrega) — sem veneno.
    Pending,
    /// Nem chegou a pagar (dedupe).
    Skipped,
    /// Portão expirado persistente: veredito terminal gravado, saiu da fila.
    Expired,
}

/// Executor de fundo: uma rodada a cada `interval_ms`, com os três freios e o
/// dedupe. O store é a MESMA régua do motor (`spawn_blocking` + Mutex padrão).
pub struct GateExecutor {
    cfg: GateExecutorConfig,
    /// Régua do motor para o `MarkResult::from_work` (o fechamento da linha
    /// paga tem que bater com o que o motor faria).
    tuning: MotorConfig,
    /// Só o freio de tráfego (`/internal/activity`); a entrega é `ingest`.
    http: Arc<SidecarHttpClient>,
    /// A MESMA ingestão do motor (`production_ingest`), plugada pela fiação.
    ingest: Option<Arc<dyn PageIngest>>,
    resolver: Arc<dyn GateResolver>,
    flare: Arc<dyn FlareProbe>,
    /// Metade EXTERNA do freio de flare (`gate/flare_signal.rs`); `None` sem
    /// credencial da admin do gateway.
    flare_signal: Option<Arc<flare_signal::ExternalFlareSignal>>,
    store: Arc<StdMutex<CrawlStore>>,
    state: AsyncMutex<GateRuntime>,
}

/// SQLite fora da thread async — mesma forma do loop do motor.
async fn with_store<T, F>(store: Arc<StdMutex<CrawlStore>>, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&CrawlStore) -> Result<T, StoreError> + Send + 'static,
{
    let dentro = tokio::task::spawn_blocking(move || -> Result<T, String> {
        let guard = store.lock().map_err(|e| format!("lock do store: {e}"))?;
        f(&guard).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("spawn_blocking: {e}"))?;
    dentro
}

/// Chave do estado durável do pagamento (por site).
fn paid_state_key(gate: &str) -> String {
    format!("{PAID_STATE_PREFIX}{gate}")
}

impl GateExecutor {
    pub fn new(
        cfg: GateExecutorConfig,
        tuning: MotorConfig,
        store: Arc<StdMutex<CrawlStore>>,
        http: Arc<SidecarHttpClient>,
        resolver: Arc<dyn GateResolver>,
        flare: Arc<dyn FlareProbe>,
    ) -> Self {
        // Ponte do sinal externo de flare: `None` sem credencial da admin.
        let flare_signal = flare_signal::ExternalFlareSignal::from_config(&cfg);
        Self {
            cfg,
            tuning,
            http,
            ingest: None,
            resolver,
            flare,
            flare_signal,
            store,
            state: AsyncMutex::new(GateRuntime {
                spent_this_hour: 0,
                hour_started_at: 0,
                paid_window: HashSet::new(),
            }),
        }
    }

    /// Liga a ingestão nativa (a mesma instância do motor). Sem isto a rodada
    /// devolve `ingest-pendente` e nenhum portão é pago.
    pub fn with_ingest(mut self, ingest: Arc<dyn PageIngest>) -> Self {
        self.ingest = Some(ingest);
        self
    }

    /// Loop do executor. Roda em task própria (`tokio::spawn`); erro de rodada
    /// é log, nunca derruba o executor.
    pub async fn run(self: Arc<Self>) {
        let mut ticker = interval(Duration::from_millis(self.cfg.interval_ms.max(1_000)));
        let mut last_skip: Option<&'static str> = None;
        loop {
            ticker.tick().await;
            match self.run_round().await {
                Ok(report) => {
                    let changed_skip = report.skipped != last_skip;
                    last_skip = report.skipped;
                    if report.claimed > 0 || (report.skipped.is_some() && changed_skip) {
                        eprintln!(
                            "[gate] rodada: pagos={} tomados={} {}",
                            report.paid,
                            report.claimed,
                            report.skipped.unwrap_or("")
                        );
                    }
                    if report.skipped == Some("teto-horario") {
                        tokio::time::sleep(Duration::from_secs(30)).await;
                    }
                }
                Err(e) => eprintln!("[gate] rodada falhou (continuando): {e}"),
            }
        }
    }

    /// UMA rodada: freios → lote → pagamento → gravação no acervo.
    pub async fn run_round(&self) -> Result<GateRoundReport, String> {
        let now = now_ms();
        self.roll_window(now).await;
        // 0. Sem quem grave, pagar só gastaria FlareSolverr e teto; BLUDV
        //    pausado/desligado pelo operador também não paga.
        let parado =
            (self.cfg.control.as_ref()).is_some_and(|c| c.site_blocked("bludv-cardigann", now));
        if self.ingest.is_none() || parado {
            return Ok(GateRoundReport {
                claimed: 0,
                paid: 0,
                skipped: Some(if parado { "pausado" } else { "ingest-pendente" }),
            });
        }
        // 1. Faixa Flare ocupada: nem consulta o Node. O solver é um por vez e
        //    é o MESMO da busca ao vivo: ocupado = raspagem Flare LOCAL do
        //    motor OU sinal EXTERNO da admin do gateway (`external_flare_busy`,
        //    fail-open — ver gate/flare_signal.rs). Ceder aqui NÃO debita o
        //    teto horário: a rodada morre antes de tomar linha.
        if self.flare.flare_busy() || self.external_flare_busy().await {
            return Ok(GateRoundReport {
                claimed: 0,
                paid: 0,
                skipped: Some("flare-ocupado"),
            });
        }
        // 2. Teto por hora: pendentes ficam para a rodada seguinte.
        let restante = {
            let rt = self.state.lock().await;
            self.cfg.hourly_cap.saturating_sub(rt.spent_this_hour)
        };
        if restante == 0 {
            return Ok(GateRoundReport {
                claimed: 0,
                paid: 0,
                skipped: Some("teto-horario"),
            });
        }
        // 3. Freio de tráfego: MESMO critério do raspador (fail-closed já
        //    embutido no `recent_user_traffic`).
        if recent_user_traffic(&self.http, self.cfg.idle_window_ms).await {
            return Ok(GateRoundReport {
                claimed: 0,
                paid: 0,
                skipped: Some("usuario-ativo"),
            });
        }

        let limite = restante as usize;
        let batch = with_store(self.store.clone(), move |db| db.take_gate_batch(limite))
            .await
            .map_err(|e| format!("store: {e}"))?;
        if batch.is_empty() {
            return Ok(GateRoundReport {
                claimed: 0,
                paid: 0,
                skipped: None,
            });
        }

        let mut paid = 0usize;
        for g in &batch {
            // Pendente/Skipped: sem veneno, a linha segue como está.
            if self.process_row(g).await == RowOutcome::Paid {
                paid += 1;
            }
        }
        Ok(GateRoundReport {
            claimed: batch.len(),
            paid,
            skipped: None,
        })
    }

    /// Fecha a janela do teto e esquece o dedupe em memória quando ela vence.
    async fn roll_window(&self, now: i64) {
        let mut rt = self.state.lock().await;
        if rt.hour_started_at == 0 || now - rt.hour_started_at >= self.cfg.hour_window_ms as i64 {
            rt.hour_started_at = now;
            rt.spent_this_hour = 0;
            rt.paid_window.clear();
        }
    }

    /// Pagamento de UM post pendente: dedupe → resolver → gravação.
    async fn process_row(&self, g: &GateRow) -> RowOutcome {
        // Dedupe em memória: pago nesta janela, nunca de novo (o estado
        // durável é consultado logo abaixo; este cobre a corrida entre o
        // take e a gravação da mesma rodada).
        if self.state.lock().await.paid_window.contains(&g.gate) {
            return RowOutcome::Skipped;
        }
        // Dedupe durável: magnet já obtido em rodada anterior (a entrega pode
        // ter falhado ou o processo morrido após o pagamento). Re-entrega SEM
        // pagar de novo — e sem consumir o teto: o FlareSolverr não é tocado.
        let site = g.row.site.clone();
        let chave = paid_state_key(&g.gate);
        let pago_antes = with_store(self.store.clone(), move |db| db.get_state(&site, &chave))
            .await
            .ok()
            .flatten()
            .filter(|m| m.starts_with("magnet:"));
        if let Some(magnet) = pago_antes {
            return match self.deliver(g, &magnet).await {
                Ok(()) => RowOutcome::Paid,
                Err(e) => self.defer_delivery(g, "re-entrega", &e, 0).await,
            };
        }

        // Pagamento pelo resolver local (FORA do passo, fora de qualquer
        // prazo do motor — este await é livre).
        let magnet = match self.resolver.resolve(&g.gate, &g.row.url).await {
            Ok(m) => m,
            Err(e) => return self.payment_failed(g, &e).await,
        };

        // Prova do pagamento ANTES da entrega: se o processo morrer entre as
        // duas, a próxima rodada re-entrega sem pagar de novo.
        let site = g.row.site.clone();
        let chave = paid_state_key(&g.gate);
        let gravado = magnet.clone();
        if let Err(e) = with_store(self.store.clone(), move |db| {
            db.set_state(&site, &chave, &gravado)
        })
        .await
        {
            eprintln!(
                "[gate] {} {}: estado do pagamento não gravado: {e}",
                g.row.site, g.row.url_key
            );
        }

        match self.deliver(g, &magnet).await {
            Ok(()) => {
                let mut rt = self.state.lock().await;
                rt.paid_window.insert(g.gate.clone());
                rt.spent_this_hour = rt.spent_this_hour.saturating_add(1);
                RowOutcome::Paid
            }
            Err(e) => {
                // Magnet pago e durável: a re-entrega (sem novo pagamento)
                // espera o recuo.
                self.state.lock().await.spent_this_hour += 1;
                self.defer_delivery(g, "entrega após pagamento", &e, 0)
                    .await
            }
        }
    }

    /// Entrega ao acervo pela MESMA ingestão nativa do motor e fechamento da
    /// linha no store (commit diferido: a ingestão primeiro, o store depois —
    /// igual ao `run_one`). Relatório `retryable` ou erro voltam como recusa:
    /// o chamador recua (`defer_delivery`), sem novo pagamento.
    async fn deliver(&self, g: &GateRow, magnet: &str) -> Result<(), String> {
        let work = work::work_of(g, magnet);
        let ingest = self.ingest.as_ref().ok_or("ingest-pendente")?;
        let options = IngestOptions { should_abort: None };
        match ingest
            .apply_page(&g.row.site, &work, now_ms(), options)
            .await
        {
            Ok(report) if !report.retryable => {}
            Ok(report) => {
                let motivo = report.reason.as_deref().unwrap_or("reentrega");
                return Err(format!("ingest: {motivo}"));
            }
            Err(e) => return Err(format!("ingest: {e}")),
        }
        let mark = MarkResult::from_work(&g.row, &work, true, &self.tuning, now_ms());
        let (site, url_key) = (g.row.site.clone(), g.row.url_key.clone());
        with_store(self.store.clone(), move |db| {
            db.mark_result(&site, &url_key, &mark)?;
            // O portão foi pago e gravado: a pendência sai da fila de portões.
            db.clear_gate(&site, &url_key)
        })
        .await
        .map_err(|e| format!("store: {e}"))
    }
}

#[cfg(test)]
#[path = "gate/support.rs"]
mod support;

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "gate_backoff_tests.rs"]
mod backoff_tests;

#[cfg(test)]
#[path = "gate_expiry_tests.rs"]
mod expiry_tests;

#[cfg(test)]
#[path = "gate_flare_signal_tests.rs"]
mod flare_signal_tests;
