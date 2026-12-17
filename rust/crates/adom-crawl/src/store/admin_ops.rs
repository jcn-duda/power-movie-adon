//! Operações administrativas do `crawl.db` (ações do painel).
//!
//! Porta das duas recuperações one-shot que ainda moravam no Node:
//! `requeueSimulated` (`src/providers/crawl-recovery.ts` → `utils/crawl-store.ts`)
//! e `requeueErrors(site, 'no-work')` (`src/providers/crawl-actions.ts`).
//! A SQL é a MESMA do TS, inclusive nos detalhes que parecem excesso:
//!
//! - o passe seco zera `tries`, `error`, `progress` E `releases` — a contagem
//!   acumulada em dry-run é DESCOBERTA, não gravação; somá-la à releitura ao
//!   vivo duplicaria o total do painel;
//! - o match do dry-run é pelo PROGRESSO (`"dry":1`) em QUALQUER status, não só
//!   `simulated`: crash/falha preserva o progresso seco e o resume pularia
//!   cards nunca gravados.
//!
//! `clear_site` (o "Zerar site", com o veredito da sonda preservado) e os
//! reparos únicos de boot (Vaca no-torrent; tries de adiamento 429; filas
//! presas do Mico; portões BLUDV expirados; fantasmas e erros terminais
//! retentáveis legados) completam as ações do painel. Fica fora do `ops.rs`
//! pela catraca de 400 linhas.

use rusqlite::params;

use super::ops::{CrawlStore, PROBE_VERDICT_KEY};
use super::types::StoreError;

/// Teto de `url_key` devolvidos no relatório: a resposta é diagnóstico do
/// painel (contagem + amostra), não a lista inteira — um site varrido em
/// dry-run tem milhares de páginas e a resposta viraria megabytes.
pub const REQUEUE_IDS_LIMIT: usize = 100;

/// Chave durável do cursor de FILMES (`CURSOR_STATE_KEY.movie` do TS).
pub const CURSOR_MOVIE_KEY: &str = "cursor:movie";
/// Chave durável do cursor de SÉRIES (`CURSOR_STATE_KEY.tv_show` do TS).
pub const CURSOR_TV_SHOW_KEY: &str = "cursor:tv_show";
/// Cursor LEGADO da Fase 6 (único, antes do cursor por kind): migrado para
/// `cursor:movie` pela carga do motor e lido como fallback pelo painel.
pub const LEGACY_CURSOR_KEY: &str = "cursor";

/// O que um reenfileiramento administrativo fez.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequeueReport {
    /// Linhas efetivamente devolvidas à fila (`changes` do UPDATE).
    pub requeued: u32,
    /// Amostra das `url_key` tocadas, em ordem de fila (até
    /// [`REQUEUE_IDS_LIMIT`]).
    pub ids: Vec<String>,
}

impl CrawlStore {
    /// Dry-run desligou (true→false): `simulated` E qualquer linha com
    /// progresso seco (`"dry":1`, em qualquer status) volta a `pending` do
    /// zero. Idempotente: o reset limpa o `progress`, então repetir é no-op.
    ///
    /// NÃO toca em `done` sem progresso seco: versões antigas gravavam `done`
    /// em dry-run sem gravar acervo e não há evidência segura para separá-las
    /// de gravações reais — o operador decide com "Zerar site".
    pub fn requeue_simulated(&self, site: &str) -> Result<RequeueReport, StoreError> {
        self.requeue_matching(
            site,
            "status = 'simulated' OR progress LIKE '%\"dry\":1%'",
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '', releases = 0, progress = '' \
             WHERE site = ?1 AND (status = 'simulated' OR progress LIKE '%\"dry\":1%')",
        )
    }

    /// "Reprocessar sem obra": SÓ as `no-work` do site voltam à fila. O
    /// `no-work` é terminal (identificação negativa), então sem esta ação uma
    /// régua de identificação melhorada só valeria para página nova.
    ///
    /// `error` não entra aqui: é o "Reprocessar erros" (`requeue_errors`).
    pub fn requeue_no_work(&self, site: &str) -> Result<RequeueReport, StoreError> {
        self.requeue_matching(
            site,
            "status = 'no-work'",
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '', progress = '' WHERE site = ?1 AND status = 'no-work'",
        )
    }

    /// Crash recovery: URLs inflight voltam para pending.
    /// Retorna a quantidade de URLs reenfileiradas.
    pub fn requeue_inflight(&self, site: &str) -> Result<u32, StoreError> {
        let affected = self.conn().execute(
            "UPDATE crawl_url SET status = 'pending', next_at = 0 \
             WHERE site = ?1 AND status = 'inflight'",
            params![site],
        )?;
        Ok(affected as u32)
    }

    /// Reprocessar erros: URLs com status 'error' ou 'no-work' voltam para
    /// pending com next_at = 0. Retorna a quantidade reenfileirada.
    pub fn requeue_errors(&self, site: &str) -> Result<u32, StoreError> {
        let affected = self.conn().execute(
            "UPDATE crawl_url SET status = 'pending', next_at = 0, error = '' \
             WHERE site = ?1 AND status IN ('error', 'no-work')",
            params![site],
        )?;
        Ok(affected as u32)
    }

    /// Reparo ÚNICO do Vaca: o motor Rust lia só o post, que não publica botão,
    /// e fechou o acervo como `no-torrent` (terminal, nunca relido). Devolve essas
    /// linhas à fila uma vez; o marcador em `crawl_state` impede que obra sem
    /// torrent de verdade volte a cada boot. `done` e `error` não mudam.
    pub fn repair_vaca_no_torrent_once(&self) -> Result<u32, StoreError> {
        const SITE: &str = "vacatorrent";
        const MARK: &str = "repair:no-torrent-botoes-v1";
        if self.get_state(SITE, MARK)?.is_some() {
            return Ok(0);
        }
        let report = self.requeue_matching(
            SITE,
            "status = 'no-torrent'",
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '', progress = '' WHERE site = ?1 AND status = 'no-torrent'",
        )?;
        self.set_state(SITE, MARK, &report.requeued.to_string())?;
        Ok(report.requeued)
    }

    /// Reparo v2 do Vaca: o v1 rodou em 02/11 antes da leva ruim de 03–05/11
    /// (~9.129 filmes marcados `no-torrent` que nunca foram relidos). Devolve
    /// à fila apenas `no-torrent` com `checked_at` entre 2026-11-03 00:00Z e
    /// 2026-11-06 03:00Z (cobre 03–05/11 em UTC e BRT sem tocar 06/11+).
    pub fn repair_vaca_no_torrent_v2_once(&self) -> Result<u32, StoreError> {
        const SITE: &str = "vacatorrent";
        const MARK: &str = "repair:no-torrent-botoes-v2";
        const FROM_MS: i64 = 1_793_664_000_000; // 2026-11-03T00:00:00Z
        const TO_MS: i64 = 1_793_934_000_000; // 2026-11-06T03:00:00Z
        if self.get_state(SITE, MARK)?.is_some() {
            return Ok(0);
        }
        let affected = self.conn().execute(
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '', progress = '' \
             WHERE site = ?1 AND status = 'no-torrent' \
             AND checked_at >= ?2 AND checked_at < ?3",
            params![SITE, FROM_MS, TO_MS],
        )? as u32;
        self.set_state(SITE, MARK, &affected.to_string())?;
        Ok(affected)
    }

    /// Reparo ÚNICO das filas presas do Mico (dois danos conhecidos):
    /// - fantasma `done/releases=0`: o motor antigo concluía a série com todos
    ///   os passes vazios como `done` — conclusão falsa. Reset COMPLETO (mesma
    ///   régua da releitura do `enqueue_discovered`): a obra é relida do zero e
    ///   o motor atual dá o veredito honesto (`no-torrent` ou acervo);
    /// - `partial` LEGADO: o motor atual grava `pending` + `next_at` (contrato
    ///   do `mark_result`), então `partial` persistente é legado que o
    ///   `take_next` nunca serve. Volta à fila PRESERVANDO progresso e acervo:
    ///   a série retoma de onde parou em vez de re-sondar tudo.
    ///
    /// O marcador em `crawl_state` impede repetir a cada boot; `done` com
    /// acervo, `no-torrent` e os demais sites não se tocam.
    pub fn repair_mico_stuck_once(&self) -> Result<u32, StoreError> {
        const SITE: &str = "mico";
        const MARK: &str = "repair:mico-filas-v1";
        if self.get_state(SITE, MARK)?.is_some() {
            return Ok(0);
        }
        let fantasmas = self.requeue_matching(
            SITE,
            "status = 'done' AND releases = 0",
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '', releases = 0, progress = '' \
             WHERE site = ?1 AND status = 'done' AND releases = 0",
        )?;
        let parciais = self.requeue_matching(
            SITE,
            "status = 'partial'",
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '' WHERE site = ?1 AND status = 'partial'",
        )?;
        let total = fantasmas.requeued + parciais.requeued;
        self.set_state(SITE, MARK, &total.to_string())?;
        Ok(total)
    }

    /// Retoma séries do Mico que o motor antigo deixou em erro após um passe.
    /// Preserva o progresso confirmado e só toca o diagnóstico específico.
    pub fn repair_mico_truncated_once(&self) -> Result<u32, StoreError> {
        const SITE: &str = "mico";
        const MARK: &str = "repair:mico-truncated-v1";
        if self.get_state(SITE, MARK)?.is_some() {
            return Ok(0);
        }
        let report = self.requeue_matching(
            SITE,
            "status = 'error' AND error LIKE 'series_truncated:%'",
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '' WHERE site = ?1 AND status = 'error' \
             AND error LIKE 'series_truncated:%'",
        )?;
        self.set_state(SITE, MARK, &report.requeued.to_string())?;
        Ok(report.requeued)
    }

    /// Zera site (destrutivo): apaga todas as URLs, estado, rodadas e pendências
    /// de portão do site — EXCETO o veredito da sonda. O TS preservava (leitura
    /// antes do clear e regravação depois, `crawl-actions.ts` `resetSite`) e o
    /// gate sem veredito barra um site já autorizado: zerar a fila não pode
    /// desautorizar o que foi medido.
    pub fn clear_site(&self, site: &str) -> Result<(), StoreError> {
        let probe = self.get_state(site, PROBE_VERDICT_KEY)?;
        let tx = self.conn().unchecked_transaction()?;
        tx.execute("DELETE FROM crawl_url WHERE site = ?1", params![site])?;
        tx.execute("DELETE FROM crawl_state WHERE site = ?1", params![site])?;
        tx.execute("DELETE FROM crawl_run WHERE site = ?1", params![site])?;
        tx.execute("DELETE FROM crawl_gate WHERE site = ?1", params![site])?;
        tx.commit()?;
        // Mesma janela do TS (leitura → clear → regrava): a sonda não grava
        // veredito concorrente com o botão de zerar na prática.
        if let Some(verdict) = probe {
            self.set_state(site, PROBE_VERDICT_KEY, &verdict)?;
        }
        Ok(())
    }

    /// Reparo ÚNICO das tries de adiamento: o motor antigo debitava `tries` em
    /// 429 (Retry-After) e ~471 páginas do Vaca ficaram com tries=1 + error
    /// `http_429*` — a próxima re-429 viraria `error` terminal. Zera `tries`
    /// dessas linhas UMA vez; o marcador é global (`__global__`, o 429 é do
    /// Cloudflare na frente, não de um site) e a 2ª rodada é no-op. Só toca
    /// `tries`: status, erro e next_at ficam como o motor os gravou.
    pub fn repair_http429_once(&self) -> Result<u32, StoreError> {
        const MARK_SITE: &str = "__global__";
        const MARK: &str = "repair:http429-tries-v1";
        if self.get_state(MARK_SITE, MARK)?.is_some() {
            return Ok(0);
        }
        let affected = self.conn().execute(
            "UPDATE crawl_url SET tries = 0 \
             WHERE tries = 1 AND error LIKE 'http_429%'",
            [],
        )?;
        self.set_state(MARK_SITE, MARK, &affected.to_string())?;
        Ok(affected as u32)
    }

    /// Reparo ÚNICO dos portões BLUDV expirados persistentes: `gate-pending`
    /// com `tries >= 10`, TTL vencido e veredito exato. Medido em 2026-11-15:
    /// 351 portões assim, todos do host antigo (TTL ~26–31 dias, 3/3 sondados
    /// mortos) — contra um throughput de ~67 pagamentos/dia, a fila antiga
    /// nunca drenaria a tempo e comia o teto na frente dos portões novos.
    /// Vira `error` terminal (mesma régua do `expire_gate` do executor, que
    /// fecha os novos na 3ª expiração consecutiva); revive por `lastmod` novo
    /// ou "Reprocessar erros". Marcador global: o dano é da fila, não de um
    /// site — e a 2ª rodada é no-op.
    pub fn repair_gate_expired_once(&self) -> Result<u32, StoreError> {
        const MARK_SITE: &str = "__global__";
        const MARK: &str = "repair:gate-expired-v1";
        if self.get_state(MARK_SITE, MARK)?.is_some() {
            return Ok(0);
        }
        let cutoff = super::ops::now_ms().saturating_sub(crate::gate::GATE_TTL_MS);
        let expired = params![crate::gate::EXPIRED_RESPONSE, cutoff];
        let tx = self.conn().unchecked_transaction()?;
        tx.execute(
            "DELETE FROM crawl_gate WHERE (site, url_key) IN (\
             SELECT site, url_key FROM crawl_url \
             WHERE status = 'gate-pending' AND tries >= 10 AND error = ?1 AND checked_at BETWEEN 1 AND ?2)",
            expired,
        )?;
        let affected = tx.execute(
            "UPDATE crawl_url SET status = 'error', next_at = 0 \
             WHERE status = 'gate-pending' AND tries >= 10 AND error = ?1 AND checked_at BETWEEN 1 AND ?2",
            expired,
        )?;
        tx.commit()?;
        self.set_state(MARK_SITE, MARK, &affected.to_string())?;
        Ok(affected as u32)
    }

    /// Reparo ÚNICO das linhas presas legadas (duas classes medidas em
    /// 2026-11-15, ~780 linhas):
    /// - fantasma `done/releases=0` (5 no RedeTorrent, séries): conclusão
    ///   falsa do motor antigo — mesma régua do reparo do Mico, agora global;
    /// - erros TERMINAIS retentáveis (`status='error' AND next_at=0`, ~770):
    ///   whitelist EXATA das strings medidas — `ingest: catalogo-sem-nomes`
    ///   (catálogo fora no momento), `http_500`/`http_404` (site em obras/
    ///   migração), `entrega ao node falhou`, `step-timeout`, layout sem h1,
    ///   `TypeError:` e `flare:` legados. Ficam de fora os estruturais:
    ///   `series_truncated` (teto de passe) e `blocked_host` (registry).
    ///
    /// Reset completo (`pending`, tries/next_at/error/progress zerados);
    /// identidade (url/lastmod/imdb/kind) preservada. Marcador global fecha a
    /// 2ª rodada; `done` com acervo e os demais status não se tocam.
    pub fn repair_stuck_legacy_once(&self) -> Result<u32, StoreError> {
        const MARK_SITE: &str = "__global__";
        const MARK: &str = "repair:stuck-rows-v1";
        if self.get_state(MARK_SITE, MARK)?.is_some() {
            return Ok(0);
        }
        let fantasmas = self.conn().execute(
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '', releases = 0, progress = '' \
             WHERE status = 'done' AND releases = 0",
            [],
        )?;
        let erros = self.conn().execute(
            "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, \
             error = '', progress = '' \
             WHERE status = 'error' AND next_at = 0 AND (\
               error IN ('ingest: catalogo-sem-nomes', 'http_500', 'http_404', \
                         'entrega ao node falhou', 'step-timeout') \
               OR error LIKE 'layout: página sem <h1>%' \
               OR error LIKE 'TypeError:%' OR error LIKE 'flare:%')",
            [],
        )?;
        let total = (fantasmas + erros) as u32;
        self.set_state(MARK_SITE, MARK, &total.to_string())?;
        Ok(total)
    }

    /// Amostra as chaves e aplica o UPDATE com o MESMO predicado — SELECT e
    /// UPDATE não podem divergir, senão o relatório mente.
    fn requeue_matching(
        &self,
        site: &str,
        predicate: &str,
        update_sql: &str,
    ) -> Result<RequeueReport, StoreError> {
        let ids = {
            // `predicate` é constante do crate (nunca entrada do operador).
            let select = format!(
                "SELECT url_key FROM crawl_url WHERE site = ?1 AND ({predicate}) \
                 ORDER BY next_at, url_key LIMIT ?2"
            );
            let mut stmt = self.conn().prepare(&select)?;
            let limit = REQUEUE_IDS_LIMIT as u32;
            let rows = stmt.query_map(params![site, limit], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        let affected = self.conn().execute(update_sql, params![site])?;
        Ok(RequeueReport {
            requeued: affected as u32,
            ids,
        })
    }
}
