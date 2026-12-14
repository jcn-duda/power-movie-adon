#!/usr/bin/env node
// Auditoria somente leitura da fila de portões em crawl.db. Não exibe URL,
// título, IMDb, gate nem texto bruto de erro.
import { DatabaseSync } from 'node:sqlite';
import { pathToFileURL } from 'node:url';

export const TTL_MS = 31 * 24 * 60 * 60 * 1000;
const DEFAULT_DB = '/app/data/crawl.db';
const EXPIRED_VERDICT = 'resolver: http 502 bludv: portao de anuncio (link expirado)';

function category(error) {
  const e = String(error ?? '').toLowerCase();
  if (!e) return 'sem_erro';
  if (String(error ?? '').trim() === EXPIRED_VERDICT) return 'veredito_expirado_exato';
  if (/429|rate.?limit|too many/.test(e)) return 'limite';
  if (/timeout|timed out|deadline/.test(e)) return 'timeout';
  if (/http|status|5\d\d|4\d\d/.test(e)) return 'http';
  if (/catalog|obra|imdb|metadata/.test(e)) return 'entrega_sem_obra';
  if (/dns|connect|socket|network|fetch/.test(e)) return 'rede';
  return 'outro';
}

export function auditRows(urlRows, gateRows, now = Date.now(), ttlMs = TTL_MS) {
  const gates = new Map(gateRows.map(r => [`${r.site}\0${r.url_key}`, r]));
  const sites = new Map();
  const add = site => {
    if (!sites.has(site)) sites.set(site, { site, rows: 0, fresh: 0, ttlAtRisk: 0,
      eligible: 0, deferred: 0, zeroTries: 0, oldestAgeDays: null, streak: {}, failures: {}, integrity: { missingGate: 0, invalidCheckedAt: 0 } });
    return sites.get(site);
  };
  const rowKeys = new Set();
  for (const row of urlRows) {
    rowKeys.add(`${row.site}\0${row.url_key}`);
    const s = add(String(row.site)); s.rows++;
    const gate = gates.get(`${row.site}\0${row.url_key}`);
    if (!gate) s.integrity.missingGate++;
    const checked = Number(row.checked_at);
    if (!Number.isFinite(checked) || checked <= 0) s.integrity.invalidCheckedAt++;
    const age = Number.isFinite(checked) && checked > 0 ? Math.max(0, now - checked) : null;
    if (age !== null) {
      s.oldestAgeDays = Math.max(s.oldestAgeDays ?? 0, Math.floor(age / 86400000));
      if (age < ttlMs) s.fresh++; else s.ttlAtRisk++;
    }
    const next = Number(row.next_at) || 0;
    if (gate && next <= now) s.eligible++;
    else if (gate) s.deferred++;
    if (row.tries === 0) s.zeroTries++;
    if (gate) {
      const streak = String(gate.expiry_streak);
      s.streak[streak] = (s.streak[streak] || 0) + 1;
    }
    const c = category(row.error); s.failures[c] = (s.failures[c] || 0) + 1;
  }
  for (const gate of gateRows) {
    if (!rowKeys.has(`${gate.site}\0${gate.url_key}`)) {
      const s = add(String(gate.site)); s.integrity.orphanGate = (s.integrity.orphanGate || 0) + 1;
    }
  }
  return [...sites.values()].sort((a,b) => a.site.localeCompare(b.site));
}

export function hourlyCap(raw) {
  return /^\d+$/.test(raw ?? '') ? Number(raw) : 4;
}

export function runAudit(path = DEFAULT_DB, now = Date.now()) {
  const db = new DatabaseSync(path, { readOnly: true });
  try {
    const tables = new Set(db.prepare("SELECT name FROM sqlite_master WHERE type='table'").all().map(x => x.name));
    if (!tables.has('crawl_url') || !tables.has('crawl_gate')) throw new Error('crawl.db sem tabelas esperadas');
    db.exec('BEGIN');
    const urlRows = db.prepare("SELECT site,url_key,tries,next_at,error,checked_at FROM crawl_url WHERE status='gate-pending'").all();
    const gateRows = db.prepare('SELECT site,url_key,expiry_streak FROM crawl_gate').all();
    const sites = auditRows(urlRows, gateRows, now);
    const integrity = { gatePending: urlRows.length, gateRecords: gateRows.length,
      missingGate: sites.reduce((n,s)=>n+s.integrity.missingGate,0),
      orphanGate: sites.reduce((n,s)=>n+(s.integrity.orphanGate||0),0),
      invalidCheckedAt: sites.reduce((n,s)=>n+(s.integrity.invalidCheckedAt||0),0) };
    const hourlyLimit = hourlyCap(process.env.CRAWL_GATE_HOURLY);
    return { database: path, readOnly: true, ttlDays: 31, ttlMeaning: 'limiar conservador; só termina após veredito de expiração exato',
      dispatchOrder: 'added_at DESC, url_key ASC (mais novos primeiro)', generatedAt: new Date(now).toISOString(), sites, integrity,
      throughput: { hourlyLimit, optimisticHours: hourlyLimit > 0 ? Math.ceil((urlRows.length - integrity.missingGate) / hourlyLimit) : null,
        basis: 'uma tentativa por item com portão, sem repetição ou novas entradas' } };
  } finally { try { db.exec('ROLLBACK'); } catch {} db.close(); }
}

if (process.argv[1] === '-' || import.meta.url === pathToFileURL(process.argv[1] || '[eval1]').href) {
  try { console.log(JSON.stringify(runAudit(process.argv[2] || DEFAULT_DB), null, 2)); }
  catch (err) { console.error(`gate-audit: ${err.message}`); process.exitCode = 1; }
}
