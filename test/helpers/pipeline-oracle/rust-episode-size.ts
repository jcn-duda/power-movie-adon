/**
 * Anotação de tamanho de episódio/filme em Rust (`annotateEpisodeSizes`,
 * `rust/crates/adom-napi/src/episode_size.rs`): fill do total do torrent
 * (`tsz`), anotação do episódio/filme pela lista de arquivos (`fsz`), guarda de
 * pack, corte do total em texto, fill de quem veio sem 💾 e dedupe de pack
 * repetido — UMA chamada napi. Esta casca TS ficou no oráculo de teste; o
 * wrapper de produção foi removido. O Rust não emite os eventos `episodeSize.*`.
 */
import { peekFileSizes, peekTorrentTotal } from './file-sizes.js';
import { requireCore } from '../../../src/utils/rust-core.js';
import * as metrics from '../../../src/utils/metrics.js';
import type { AnnotateInputNapi, EpisodeSizeCore, NapiDebridFileT } from '../../../src/utils/rust-episode-size.js';

type AnnotateOptionsLike = {
  season?: number | null;
  episode?: number | null;
  meta?: { episodes?: Record<string, number> } | null;
  work?: { n: string[]; y: number | null } | null;
  cached?: ReadonlySet<string> | null;
  stage?: 'build' | 'debrid';
};

/** Monta a entrada do napi: lê os caches `fsz`/`tsz` dos hashes presentes. */
export function buildAnnotateInput(
  streams: unknown[],
  options: AnnotateOptionsLike,
): AnnotateInputNapi {
  const filesByHash: Record<string, NapiDebridFileT[]> = {};
  const totalsByHash: Record<string, number> = {};
  const seen = new Set<string>();
  for (const raw of streams) {
    const s = raw as { infoHash?: string } | null;
    const hash = String(s?.infoHash || '').toLowerCase();
    if (!hash || seen.has(hash)) continue;
    seen.add(hash);
    const files = peekFileSizes(hash);
    if (files) {
      filesByHash[hash] = files.map((f) => ({ path: String(f.path || ''), size: Number(f.size) || 0 }));
    }
    const total = peekTorrentTotal(hash);
    if (total > 0) {
      totalsByHash[hash] = total;
    }
  }
  const meta = options.meta?.episodes || {};
  const episodesMeta = Object.keys(meta)
    .map((season) => ({ season: Number(season), episodes: Number(meta[season]) || 0 }))
    .filter((row) => row.season > 0 && row.episodes > 0);
  return dropNulls({
    streams,
    filesByHash,
    totalsByHash,
    season: options.season ?? null,
    episode: options.episode ?? null,
    episodesMeta,
    workNames: options.work?.n || [],
    workYear: options.work?.y ?? null,
    cachedHashes: options.cached ? [...options.cached] : null,
  });
}

/**
 * O napi-rs só aceita `undefined` (campo omitido) para `Option<f64>`; `null`
 * explícito falha a conversão. Campos nulos são removidos antes da chamada.
 */
function dropNulls<T extends Record<string, unknown>>(input: T): T {
  const out = { ...input };
  for (const k of Object.keys(out)) {
    if (out[k] === null) delete out[k];
  }
  return out;
}

/** Anota no Rust; erro do núcleo sobe (não há implementação TS de reserva). */
export function rustAnnotateEpisodeSizes(streams: unknown[], options: AnnotateOptionsLike): unknown[] {
  metrics.count('rust.episodeSize.calls');
  const core = requireCore() as unknown as EpisodeSizeCore;
  const out = core.annotateEpisodeSizes(buildAnnotateInput(streams, options));
  if (!out || !Array.isArray(out.streams)) throw new Error('annotateEpisodeSizes não devolveu streams');
  return out.streams;
}
