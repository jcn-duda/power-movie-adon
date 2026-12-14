// Compositor da configuração do operador (PLANO_MELHORIAS §5.8, Fase 2,
// item #1 do backlog). Todo process.env vira config AQUI — as seções em
// src/config/ são apenas a divisão física do arquivo único; a superfície
// pública não muda: `export default config`, mesmos nomes de campo, mesmos
// defaults. Consumidores continuam fazendo `import config from './config.js'`,
// que resolve para ESTE arquivo e não para o diretório ./config/.
// As seções são FÁBRICAS chamadas nesta montagem (e não objetos de módulo):
// módulo ESM é cacheado, e a re-avaliação deste arquivo (ex.: bust de cache
// nos testes, `import('.../config.js?bust')`) precisa reler o process.env —
// a chamada re-executa as leituras, o módulo seccionado não re-executa. A
// ordem dos imports importa: dotenv tem que carregar ANTES das chamadas.
import 'dotenv/config';

import { server } from './config/server.js';
import { jackett } from './config/jackett.js';
import { prowlarr, torrentio, mico, bludv, nzbgeek } from './config/providers.js';
import { resolvers } from './config/resolvers.js';
import { searchSettings, budgets, search } from './config/search.js';
import { cacheBase, rawCache, cache, catalog, magnetBank } from './config/cache.js';
import { debrid } from './config/debrid.js';
import { debridRust } from './config/debrid-rust.js';
import { streamStore } from './config/stream-store.js';
import { nativeMetrics } from './config/native-metrics.js';
import { releaseIndex, accountFastPath, harvest, seed, f3 } from './config/harvest.js';
import { crawl } from './config/crawl.js';
import { magnetDb, audioAudit, notify } from './config/audit.js';
import { appUpdates, flaresolverrUrl, tvCodeAftv } from './config/app-updates.js';

const config = {
  // port, host, addonName, addonId, version, provider, logging
  ...server(),
  jackett: jackett(),
  releaseIndex: releaseIndex(),
  accountFastPath: accountFastPath(),
  harvest: harvest(),
  prowlarr: prowlarr(),
  torrentio: torrentio(),
  nzbgeek: nzbgeek(),
  mico: mico(),
  resolvers: resolvers(),
  bludv: bludv(),
  // preferDubbed, streamNameStyle, streamNameShowSource, qualityFilter,
  // minSeeders, maxResults, qualityLimits, maxPerIndexer, candidatePoolFactor,
  // brReservedSlots, brReservedPerQuality, brPartialGrace
  ...searchSettings(),
  // cacheTtl, streamStaleGrace
  ...cacheBase(),
  rawCache: rawCache(),
  cache: cache(),
  catalog: catalog(),
  magnetBank: magnetBank(),
  debrid: debrid(),
  // Flags do sidecar Rust que o Node espelha (ex.: DEBRID_AL_CLEANUP).
  debridRust: debridRust(),
  // Ponte com o store nativo `streams.db` (invalidação/clear/trace).
  streamStore: streamStore(),
  // Métricas do gateway Rust que o painel lê (7000 sem token; 8710 com token).
  nativeMetrics: nativeMetrics(),
  // searchTimeout, replyDeadline, debridReserve, debridCheckFloor
  ...budgets(),
  search: search(),
  seed: seed(),
  magnetDb: magnetDb(),
  audioAudit: audioAudit(),
  notify: notify(),
  f3: f3(),
  // Raspagem total dos sites BR (desligada por padrão; ver config/crawl.ts).
  crawl: crawl(),
  // Atualização do app Power Movie (desligada sem APP_UPDATE_TOKEN).
  appUpdates: appUpdates(),
  // FlareSolverr para resolver códigos da AFTVnews no /tv-code.
  flaresolverrUrl: flaresolverrUrl(),
  // Teto da ida à AFTVnews (FlareSolverr) no /tv-code.
  tvCodeAftv: tvCodeAftv(),
};

export default config;
