// Store TS do `crawl.db`, congelado como oráculo de teste: o dono em produção é o
// sidecar (`adom-crawl::store`), e o painel lê pela foto dele.
import { setCrawlReadEngineForTest } from '../../../../src/providers/crawl-read-engine.js';
import { assertSafeTestDb } from '../../db-guard.js';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import config from '../../../../src/config.js';
import { DEFAULT_CRAWL_DB_PATH } from '../../../../src/config/helpers.js';
import * as log from '../../../../src/utils/logger.js';
import type {
  CrawlErrorGroup,
  CrawlResultStatus,
  CrawlRunPhase,
  CrawlRunRow,
  CrawlUrlRow,
  ClearSiteReport,
  DiscoveredEntry,
  MarkOpts,
  MarkResultInput,
  SiteCounters,
  UpsertReport,
} from '../../../../src/providers/crawl-types.js';
import {
  URL_COLUMNS, applyResult, decideUpsert, emptyCounters, parseStatus, parseUrlRow, renderUrl,
} from './crawl-store-rules.js';
import { crawlUrlKey } from './crawl-url-key.js';
import { memoryCrawlEngine } from './crawl-store-memory.js';
import { openCrawlDatabase } from './crawl-store-migrate.js';

export type {
  CrawlErrorGroup, CrawlPageKind, CrawlResultStatus, CrawlRunPhase, CrawlRunRow, CrawlUrlRow,
  CrawlUrlStatus, ClearSiteReport, DiscoveredEntry, MarkOpts, MarkResultInput, SeriesWorkProgress,
  SiteCounters, UpsertReport,
} from '../../../../src/providers/crawl-types.js';
export { errorBackoffMs, CRAWL_GIVE_UP_MS, parseProgress, renderProgress, progressAdvanced, withDryFlag } from './crawl-store-rules.js';

/** Contrato das duas engines (SQL e memória); status terminais do requeue (`RequeueStatus`). */
export type RequeueStatus = 'error' | 'no-work';
export interface CrawlEngine {
  readonly kind: 'sql' | 'memory';
  /** Upsert idempotente das URLs descobertas (ver regras em crawl-store-rules). */
  upsertUrls(site: string, entries: readonly DiscoveredEntry[], now: number): UpsertReport;
  /** Próximo URL devido (pending; ou error com backoff vencido), em ordem
   * determinística; reivindica (→ inflight, `tries` preservado). */
  takeNext(site: string, now: number): CrawlUrlRow | null;
  /** Existe trabalho VENCIDO? EXATAMENTE a elegibilidade do `takeNext`, sem
   * reivindicar: `inflight` já foi tomado (órfã é do `requeueInflight`) e
   * linha em backoff não conta — a aproximação por contadores tratava as duas
   * como fila, o motor escolhia "item" e o `step` virava no-op. */
  hasDue(site: string, now: number): boolean;
  getUrl(site: string, url: string): CrawlUrlRow | null;
  /** Grava o resultado do processamento (terminal, ou erro com tries/backoff). */
  markResult(site: string, url: string, result: MarkResultInput, now: number, opts?: MarkOpts): void;
  /** Crash recovery: `inflight` mais velho que `olderThanMs` volta a pending. */
  requeueInflight(site: string, olderThanMs: number, now: number): number;
  /** "Reprocessar erros"/"sem obra": zera tries/next_at e reenfileira (painel). */
  requeueErrors(site: string, status?: RequeueStatus): number;
  /** Dry-run desligou (true→false): `simulated` E qualquer linha com
   * progresso seco (`"dry":1`, em qualquer status) voltam a `pending` do zero
   * (one-shot/idempotente — o reset limpa o progresso E a contagem seca de
   * releases, que era descoberta, não gravação). */
  requeueSimulated(site: string): number;
  /** Devolve UMA URL à fila (`pending`), preservando o resto — a simulação
   * usa isto para não consumir a página do ciclo de verdade. */
  requeueUrl(site: string, url: string): boolean;
  /** Contadores por status do site (progresso "x de N" no painel). */
  counters(site: string): SiteCounters;
  /** Últimas linhas num status (ordem: `checked_at` desc), para as listas do
   * painel (últimas obras, fila sem obra, erros). Teto obrigatório. */
  listByStatus(site: string, status: CrawlResultStatus, limit: number): CrawlUrlRow[];
  /** Erros agrupados por motivo, mais frequentes primeiro. */
  errorGroups(site: string, limit: number): CrawlErrorGroup[];
  /** Total de releases válidas vistas nas páginas do site (magnets gravados). */
  sumReleases(site: string): number;
  /** "Zerar site" (destrutivo): apaga SÓ o estado daquele site em `crawl.db`
   * (`crawl_url` + `crawl_run`), nunca o banco de magnets. */
  clearSite(site: string): ClearSiteReport;
  startRun(site: string, phase: CrawlRunPhase, cursor: string, now: number): number;
  finishRun(runId: number, now: number, counters?: Record<string, number>): void;
  latestRun(site: string): CrawlRunRow | null;
  /** Estado pequeno e durável por site (Fase 6: o cursor incremental).
   * `null` quando a chave nunca foi gravada. */
  getState(site: string, key: string): string | null;
  /** Grava estado do site (upsert); valor vazio é estado válido (''). */
  setState(site: string, key: string, value: string): void;
  /** Teto de linhas da engine de MEMÓRIA; `null` no SQLite (permanente). */
  memoryMax(): number | null;
  /** Evictions da engine de memória desde o boot; `0` no SQLite. */
  memoryEvictions(): number;
  clearRows(): void;
  closeEngine(): void;
}

// --- SQLite engine ---------------------------------------------------------

const _require = createRequire(import.meta.url);

function sqliteEngine(dbPath: string): CrawlEngine | null {
  try {
    fs.mkdirSync(path.dirname(dbPath), { recursive: true });
    const { DatabaseSync } = _require('node:sqlite');
    // PRAGMAs + criação/migração do schema, com o handle fechado se algo
    // falhar depois de aberto (ver `openCrawlDatabase`).
    const db = openCrawlDatabase(dbPath, DatabaseSync) as unknown as import('node:sqlite').DatabaseSync;
    const putUrlStmt = db.prepare(
      `INSERT OR REPLACE INTO crawl_url (${URL_COLUMNS.join(', ')}) VALUES (${URL_COLUMNS.map(() => '?').join(', ')})`,
    );
    // A identidade da linha é `(site, url_key)` — o CAMINHO da URL, não a URL
    // (ver `crawl-url-key.ts`): o site troca de domínio e a fila sobrevive. A
    // `url` gravada é o valor lido, sempre do host vigente.
    const getUrlStmt = db.prepare('SELECT * FROM crawl_url WHERE site = ? AND url_key = ?');
    // Elegibilidade do TRABALHO VENCIDO em UM lugar só: o `takeNext` serve o que
    // casa aqui e o `hasDue` pergunta a MESMA coisa sem reivindicar: `pending`
    // sempre, `error` só com o backoff vencido, `partial` no retry curto. O
    // `inflight` NÃO entra (trabalho já tomado; órfã é do `requeueInflight`).
    const DUE_WHERE = "site = ? AND status IN ('pending', 'error', 'partial') AND next_at <= ?";
    // `ORDER BY` = retomada determinística; o `hasDue` não ordena (basta a 1ª).
    // `added_at DESC`: NOVIDADE primeiro (ASC deixava lançamento atrás de ~34 mil de estoque, VPS 2026-09-29).
    const dueStmt = db.prepare(`SELECT * FROM crawl_url WHERE ${DUE_WHERE} ORDER BY next_at ASC, added_at DESC, url_key ASC LIMIT 1`);
    const dueExistsStmt = db.prepare(`SELECT 1 FROM crawl_url WHERE ${DUE_WHERE} LIMIT 1`);
    // Claim com guarda de status: a linha reivindicada é SEMPRE uma due
    // (pending, error com backoff vencido ou partial com retry vencido) —
    // nunca terminal.
    const claimStmt = db.prepare(
      "UPDATE crawl_url SET status = 'inflight', checked_at = ? WHERE site = ? AND url_key = ? AND status IN ('pending', 'error', 'partial')",
    );
    const requeueInflightStmt = db.prepare(
      "UPDATE crawl_url SET status = 'pending', next_at = 0 WHERE site = ? AND status = 'inflight' AND checked_at <= ?",
    );
    // "Reprocessar erros" é o escape do estagnado: limpa progresso das
    // `error` (recomeça do zero de propósito). `partial` NÃO é tocado — ele
    // se auto-retoma pelo next_at. `no-work` (sem obra) pelo mesmo caminho.
    const requeueErrorsStmt = db.prepare(
      "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, error = '', progress = '' WHERE site = ? AND status = ?",
    );
    // Dry-run desligou (true→false): qualquer linha do site que carregue
    // progresso SECO (`"dry":1`) ou status `simulated` volta a `pending` do
    // zero. Fase 7 v2 (F1/F2): o match é pelo PROGRESSO, não pelo status —
    // uma fatia seca pode ter virado `error` (falha preserva progresso),
    // `pending`/`inflight` (crash entre marcação e claim) ou `partial`; o
    // resume de qualquer uma delas pularia cards nunca gravados. One-shot por
    // natureza: o reset limpa o `progress`, então repetir é no-op; linha com
    // progresso ao vivo (sem `dry:1`) NÃO é tocada. Reset completo
    // (tries/error/progress) E `releases = 0`: a contagem acumulada no passe
    // seco é DESCOBERTA (nada foi gravado) — somá-la à releitura ao vivo
    // duplicaria o total no painel; o passe ao vivo re-acumula o real.
    const requeueSimulatedStmt = db.prepare(
      "UPDATE crawl_url SET status = 'pending', tries = 0, next_at = 0, error = '', releases = 0, progress = ''"
      + " WHERE site = ? AND (status = 'simulated' OR progress LIKE '%\"dry\":1%')",
    );
    const countersStmt = db.prepare('SELECT status, COUNT(*) AS n FROM crawl_url WHERE site = ? GROUP BY status');
    const totalStmt = db.prepare('SELECT COUNT(*) AS n FROM crawl_url WHERE site = ?');
    const requeueUrlStmt = db.prepare(
      'UPDATE crawl_url SET status = \'pending\', next_at = 0 WHERE site = ? AND url_key = ?',
    );
    const listByStatusStmt = db.prepare(
      'SELECT * FROM crawl_url WHERE site = ? AND status = ? ORDER BY checked_at DESC, url_key ASC LIMIT ?',
    );
    const errorGroupsStmt = db.prepare(
      "SELECT error, COUNT(*) AS n FROM crawl_url WHERE site = ? AND status = 'error' GROUP BY error ORDER BY n DESC, error ASC LIMIT ?",
    );
    const sumReleasesStmt = db.prepare('SELECT COALESCE(SUM(releases), 0) AS n FROM crawl_url WHERE site = ?');
    const clearSiteUrlsStmt = db.prepare('DELETE FROM crawl_url WHERE site = ?');
    const clearSiteRunsStmt = db.prepare('DELETE FROM crawl_run WHERE site = ?');
    const insertRunStmt = db.prepare(
      'INSERT INTO crawl_run (id, site, phase, cursor, started_at, finished_at, counters) VALUES (?, ?, ?, ?, ?, NULL, ?)',
    );
    const finishRunStmt = db.prepare('UPDATE crawl_run SET finished_at = ?, counters = ? WHERE id = ?');
    const latestRunStmt = db.prepare('SELECT * FROM crawl_run WHERE site = ? ORDER BY started_at DESC, id DESC LIMIT 1');
    const nextRunIdStmt = db.prepare('SELECT COALESCE(MAX(id), 0) + 1 AS id FROM crawl_run');
    const getStateStmt = db.prepare('SELECT value FROM crawl_state WHERE site = ? AND key = ?');
    const setStateStmt = db.prepare(
      'INSERT OR REPLACE INTO crawl_state (site, key, value, updated_at) VALUES (?, ?, ?, ?)',
    );
    const clearUrlsStmt = db.prepare('DELETE FROM crawl_url');
    const clearRunsStmt = db.prepare('DELETE FROM crawl_run');
    const clearStateStmt = db.prepare('DELETE FROM crawl_state');
    const clearSiteStateStmt = db.prepare('DELETE FROM crawl_state WHERE site = ?');

    const selectUrl = (site: string, url: string): CrawlUrlRow | null => {
      const r = getUrlStmt.get(String(site || ''), crawlUrlKey(url)) as Record<string, unknown> | null;
      return r ? parseUrlRow(r) : null;
    };

    const parseRun = (r: Record<string, unknown>): CrawlRunRow => {
      let counters: Record<string, number> = {};
      try { counters = JSON.parse(String(r.counters || '{}')) as Record<string, number>; } catch { /* ilegível: vazio */ }
      return {
        id: Number(r.id) || 0,
        site: String(r.site || ''),
        phase: r.phase === 'incremental' ? 'incremental' : 'initial',
        cursor: String(r.cursor || ''),
        startedAt: Number(r.started_at) || 0,
        finishedAt: r.finished_at == null ? null : Number(r.finished_at),
        counters,
      };
    };

    return {
      kind: 'sql',
      // SQLite é o estado PERMANENTE da fila: sem cota e sem eviction.
      memoryMax() { return null; },
      memoryEvictions() { return 0; },
      upsertUrls(site, entries, now) {
        const s = String(site || '');
        const report: UpsertReport = { added: 0, refreshed: 0, unchanged: 0 };
        // Uma transação por leva de descoberta (um sitemap/página de listagem):
        // ou a leva inteira entra, ou nada — a fila nunca fica pela metade.
        // `transactionStarted` guarda o que de fato abriu: se o BEGIN falhar,
        // NÃO há o que desfazer; se o COMMIT falhar e o ROLLBACK também
        // falhar, o erro ORIGINAL é o que sobe — o da limpeza não o mascara.
        let transactionStarted = false;
        try {
          // IMMEDIATE: o laço lê antes de escrever e o sidecar grava no mesmo
          // arquivo; DEFERRED nessa ordem falha sem respeitar o busy_timeout.
          db.exec('BEGIN IMMEDIATE');
          transactionStarted = true;
          for (const entry of entries) {
            const { row, outcome } = decideUpsert(s, selectUrl(s, String(entry.url || '')), entry, now);
            putUrlStmt.run(...renderUrl(row));
            report[outcome] += 1;
          }
          db.exec('COMMIT');
          transactionStarted = false;
        } catch (err) {
          if (transactionStarted) {
            try { db.exec('ROLLBACK'); } catch { /* já em transação quebrada: preserva o erro original */ }
          }
          throw err;
        }
        return report;
      },
      takeNext(site, now) {
        const r = dueStmt.get(String(site || ''), now) as Record<string, unknown> | null;
        if (!r) return null;
        const row = parseUrlRow(r);
        const claim = claimStmt.run(now, row.site, crawlUrlKey(row.url)) as { changes?: number | bigint };
        if (!claim || Number(claim.changes) === 0) return null;
        return { ...row, status: 'inflight', checkedAt: now };
      },
      hasDue(site, now) { return dueExistsStmt.get(String(site || ''), now) != null; },
      getUrl(site, url) { return selectUrl(site, url); },
      markResult(site, url, result, now, opts: MarkOpts = {}) {
        const existing = selectUrl(site, url);
        // URL desconhecida é no-op: o operador pode ter zerado o site no meio
        // de um processamento — resultado órfão não recria linha.
        if (!existing) return;
        putUrlStmt.run(...renderUrl(applyResult(existing, result, now, opts)));
      },
      requeueInflight(site, olderThanMs, now) {
        const r = requeueInflightStmt.run(String(site || ''), now - olderThanMs) as { changes?: number | bigint };
        return Number(r?.changes) || 0;
      },
      requeueErrors(site, status = 'error') {
        const r = requeueErrorsStmt.run(String(site || ''), status) as { changes?: number | bigint };
        return Number(r?.changes) || 0;
      },
      requeueSimulated(site) {
        const r = requeueSimulatedStmt.run(String(site || '')) as { changes?: number | bigint };
        return Number(r?.changes) || 0;
      },
      requeueUrl(site, url) {
        const r = requeueUrlStmt.run(String(site || ''), crawlUrlKey(url)) as { changes?: number | bigint };
        return Number(r?.changes) > 0;
      },
      counters(site) {
        const s = String(site || '');
        const byStatus = emptyCounters();
        const rows = (countersStmt.all(s) as Record<string, unknown>[]);
        for (const r of rows) byStatus[parseStatus(r.status)] = Number(r.n) || 0;
        const total = Number((totalStmt.get(s) as Record<string, unknown>)?.n) || 0;
        return { total, byStatus };
      },
      listByStatus(site, status, limit) {
        const cap = Math.max(0, Math.trunc(Number(limit) || 0));
        if (cap <= 0) return [];
        const rows = listByStatusStmt.all(String(site || ''), String(status || ''), cap) as Record<string, unknown>[];
        return rows.map(parseUrlRow);
      },
      errorGroups(site, limit) {
        const cap = Math.max(0, Math.trunc(Number(limit) || 0));
        if (cap <= 0) return [];
        const rows = errorGroupsStmt.all(String(site || ''), cap) as Record<string, unknown>[];
        return rows.map((r) => ({ reason: String(r.error || 'erro'), count: Number(r.n) || 0 }));
      },
      sumReleases(site) {
        return Number((sumReleasesStmt.get(String(site || '')) as Record<string, unknown>)?.n) || 0;
      },
      clearSite(site) {
        const s = String(site || '');
        const urls = Number((clearSiteUrlsStmt.run(s) as { changes?: number | bigint })?.changes) || 0;
        const runs = Number((clearSiteRunsStmt.run(s) as { changes?: number | bigint })?.changes) || 0;
        // Estado derivado do site (cursor incremental) também é "o estado
        // daquele site": sem isto, o Zerar site deixaria o cursor apontando
        // para um sitemap que não existe mais na fila.
        clearSiteStateStmt.run(s);
        return { urls, runs };
      },
      startRun(site, phase, cursor, now) {
        const id = Number((nextRunIdStmt.get() as Record<string, unknown>)?.id) || 1;
        insertRunStmt.run(
          id, String(site || ''),
          phase === 'incremental' ? 'incremental' : 'initial',
          String(cursor || ''), now, '{}',
        );
        return id;
      },
      finishRun(runId, now, counters) {
        finishRunStmt.run(now, JSON.stringify(counters ?? {}), runId);
      },
      latestRun(site) {
        const r = latestRunStmt.get(String(site || '')) as Record<string, unknown> | null;
        return r ? parseRun(r) : null;
      },
      getState(site, key) {
        const r = getStateStmt.get(String(site || ''), String(key || '')) as Record<string, unknown> | null;
        return r ? String(r.value ?? '') : null;
      },
      setState(site, key, value) {
        setStateStmt.run(String(site || ''), String(key || ''), String(value ?? ''), Date.now());
      },
      clearRows() {
        // MESMA regra da memória: estado por site (cursor) também sai — cada
        // teste começa limpo de verdade, sem cursor sobrevivente.
        try { clearUrlsStmt.run(); clearRunsStmt.run(); clearStateStmt.run(); } catch { /* ignore */ }
      },
      closeEngine() {
        try {
          db.exec('PRAGMA wal_checkpoint(TRUNCATE)');
          db.close();
        } catch (err) {
          log.warn('[crawl] falha ao fechar persistência:', log.errorMessage(err));
        }
      },
    };
  } catch (err: unknown) {
    log.warn('[crawl] SQLite indisponível, seguindo só em memória:', log.errorMessage(err));
    return null;
  }
}

// --- Abertura lazy e estado global -----------------------------------------

let store: CrawlEngine | null = null;

/**
 * Abre o armazenamento. Idempotente: a primeira chamada define a engine.
 * `dbPathOverride`/`forceMemory` só valem na primeira abertura (os testes
 * apontam um caminho temporário ou forçam a engine de memória).
 */
export function open(dbPathOverride?: string, opts: { forceMemory?: boolean } = {}): void {
  if (store) return;
  const dbPath = dbPathOverride ?? config.crawl.dbPath ?? DEFAULT_CRAWL_DB_PATH;
  if (opts.forceMemory) { store = memoryCrawlEngine(); return; }
  store = sqliteEngine(dbPath) ?? memoryCrawlEngine();
}

export function engine(): CrawlEngine {
  if (!store) open();
  // open() garante engine não-nula (o fallback em memória nunca retorna null).
  return store as CrawlEngine;
}

/** Engine já aberta, SEM abrir nada — deixa o status evitar SQLite à toa. */
export function currentEngine(): CrawlEngine | null {
  return store;
}

/** Fecha a engine (e o arquivo SQLite, com checkpoint de WAL). Idempotente. */
export function close(): void {
  if (store) {
    try { store.closeEngine(); } catch { /* best-effort */ }
  }
  store = null;
}

/** Teste: limpa linhas e esquece a engine — cada teste começa limpo. */
export function resetForTests(): void {
  if (store) {
    try { store.clearRows(); } catch { /* ignore */ }
    try { store.closeEngine(); } catch { /* ignore */ }
  }
  store = null;
}

assertSafeTestDb('crawl-store');

// O card do painel lê pela foto do sidecar em produção; nos testes, por este store.
setCrawlReadEngineForTest(() => currentEngine() ?? engine());
