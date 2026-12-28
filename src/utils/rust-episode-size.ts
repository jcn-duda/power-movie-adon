/**
 * Anotação de tamanho de episódio/filme em Rust (`annotateEpisodeSizes`,
 * `rust/crates/adom-napi/src/episode_size.rs`): fill do total do torrent
 * (`tsz`), anotação do episódio/filme pela lista de arquivos (`fsz`), guarda de
 * pack, corte do total em texto, fill de quem veio sem 💾 e dedupe de pack
 * repetido — UMA chamada napi. O TS dessa decisão saiu do branch (o oráculo é
 * o `esm`). Este arquivo mantém apenas os tipos da fronteira NAPI usados por
 * `rust-core.ts`; o adaptador de leitura de cache fica no oráculo de teste.
 */
export type NapiDebridFileT = { path: string; size: number };

export type AnnotateInputNapi = {
  streams: unknown[];
  filesByHash: Record<string, NapiDebridFileT[]>;
  totalsByHash: Record<string, number>;
  season: number | null;
  episode: number | null;
  episodesMeta: Array<{ season: number; episodes: number }>;
  workNames: string[];
  workYear: number | null;
  cachedHashes: string[] | null;
};

export type EpisodeSizeCore = {
  annotateEpisodeSizes(input: AnnotateInputNapi): { streams: unknown[] };
};
