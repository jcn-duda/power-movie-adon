// Leitura mínima do `crawl_urls` no painel (C1): `emptyCounters` e
// `parseProgress`. As regras de escrita/upsert/backoff/migração moram no
// oráculo de teste (`test/helpers/pipeline-oracle/crawl/crawl-store-rules.ts`).
import type { CrawlUrlStatus, SeriesWorkProgress } from '../providers/crawl-types.js';

/**
 * Parse validado do JSON da coluna `progress`. Ilegível/fora de forma →
 * `null` (a linha é tratada como sem progresso — nunca lança, nunca adota
 * forma estranha como verdade).
 */
export function parseProgress(raw: unknown): SeriesWorkProgress | null {
  const text = String(raw ?? '').trim();
  if (!text) return null;
  let value: unknown;
  try { value = JSON.parse(text); } catch { return null; }
  const p = value as Partial<SeriesWorkProgress> | null;
  if (!p || typeof p !== 'object' || p.v !== 1 || !Array.isArray(p.doneCards)) return null;
  const doneCards = p.doneCards.map((u) => String(u || '')).filter(Boolean);
  const card = p.card && typeof p.card === 'object'
    ? { url: String((p.card as { url?: unknown }).url || ''), skip: Number((p.card as { skip?: unknown }).skip) || 0 }
    : undefined;
  const seen = Array.isArray(p.seen) ? p.seen.map((k) => String(k || '')).filter(Boolean) : [];
  return {
    v: 1,
    doneCards,
    ...(card && card.url ? { card } : {}),
    totalCards: Number(p.totalCards) || 0,
    ...(seen.length ? { seen } : {}),
    ...(p.dry === 1 ? { dry: 1 as const } : {}),
  };
}

/** Contadores zerados com TODOS os status — o painel lê a série inteira. */
export function emptyCounters(): Record<CrawlUrlStatus, number> {
  return { pending: 0, inflight: 0, done: 0, 'no-torrent': 0, 'no-work': 0, error: 0, simulated: 0, partial: 0 };
}
