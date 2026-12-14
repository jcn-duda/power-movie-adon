import type { AppServices } from './types.js';
import { brCoverageStatus } from '../utils/br-coverage-native.js';
import { releaseIndexStatus, jackettServiceFlag, nzbgeekBlock, panelMetrics, searchFirstBlock, type MetricSnapshot } from './dashboard-status-helpers.js';
import { pullNativeMetrics, type NativeMetrics } from '../utils/native-metrics.js';
import { crawlBlock } from './dashboard-crawl-block.js';
// Bloco `harvest`: extraído pela catraca de 400 linhas e porque a fonte mudou
// (snapshot do gateway nativo, leitura síncrona).
import { harvestBlock } from './dashboard-harvest-block.js';
// Bloco `autofetch`: ponte da admin do Chupim nativo, Node como fallback.
import { autofetchBlock } from './dashboard-autofetch-block.js';
// Bloco `debrid` (inclui a foto das varreduras nativas da AllDebrid): extraído
// pela catraca, o arquivo estava exatamente no teto de 400 linhas.
import { debridBlock } from './dashboard-debrid-block.js';
// Bloco `cache` (C4): extraído pela catraca; a foto nativa do `streams.db`
// entra pela ponte de leitura `GET /streams/stats`.
import { cacheBlock } from './dashboard-cache-block.js';
import { magnetBankBlock } from './dashboard-magnet-bank-block.js';
import { fetchNativeStreamsStats, type NativeStreamsStats } from '../utils/streams-stats-native.js';
import { breakerFor, refreshNativeIndexerStatus } from '../providers/indexer-status-native.js';
import { loadNativeCatalog } from '../providers/catalog-native.js';

export const ALL_BLOCKS = [
  'general',
  'searchFirst',
  'metrics',
  'cache',
  'debrid',
  'autofetch',
  'releaseIndex',
  'harvest',
  'crawl',
  'f3',
  'magnetdb',
  'magnetBank',
  'catalog',
  'indexers',
  'resolvers',
  'conta',
  'gate',
] as const;

export type BlockName = (typeof ALL_BLOCKS)[number];
const BLOCK_SET = new Set<string>(ALL_BLOCKS);

interface TimeoutPayload {
  ok: false;
  reason: 'timeout';
  error: string;
  service?: string;
  label?: string;
  fix?: string;
}

/**
 * Corre `operation` contra o prazo do painel e LIMPA o timer quando a operação
 * vence. Sem o clear, o timeout continuava armado (unref só evita segurar o
 * processo, não o disparo) e um `accountStatus` que responde rápido deixava
 * um timer pendente por requisição.
 */
export function accountTimeout<T>(services: AppServices, operation: Promise<T>): Promise<T | TimeoutPayload> {
  const adapter = services.debrid.current?.() || null;
  return new Promise<T | TimeoutPayload>((resolve, reject) => {
    const timer = setTimeout(
      () => resolve({
        ok: false,
        reason: 'timeout',
        error: 'timeout consultando o debrid',
        ...(adapter ? {
          service: adapter.id,
          label: adapter.label,
          fix: 'o serviço não respondeu dentro do prazo do painel; tente de novo — persistindo, o serviço está instável ou a rede está lenta',
        } : {}),
      }),
      services.config.debrid.dashboardAccountTimeoutMs,
    );
    timer.unref?.();
    operation.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (err) => {
        clearTimeout(timer);
        reject(err);
      },
    );
  });
}

export interface BlockContext {
  services: AppServices;
  lastResolverProbes: Map<string, any>;
  requestedBlocks?: Set<string>;
}

export interface ContaBlockOptions {
  cap: number;
  warnAt: number;
  service?: string | null;
  label?: string | null;
}

/**
 * Bloco `conta` (puro, para teste). `oldestAt` é o magnet mais antigo da CONTA
 * inteira — prontos incluídos. É contexto de ocupação, NÃO prova de download
 * preso: um magnet pronto e antigo tem a mesma idade de um download travado.
 * Derivar "preso >24h" daqui (como a versão anterior fazia com `stuckCount`)
 * acendia o alerta em conta saudável; a evidência ativa por item não existe
 * neste contrato sem consulta extra, então o bloco não afirma nada disso.
 */
export function contaBlock(account: any, opts: ContaBlockOptions) {
  const total = Number(account?.magnets || 0);
  const ready = Number(account?.ready || 0);
  const downloading = Number(account?.active || 0);
  const dead = Number(account?.error || 0);

  return {
    ok: Boolean(account?.ok),
    service: account?.service || opts.service || null,
    label: account?.label || opts.label || null,
    total,
    ready,
    downloading,
    dead,
    cap: opts.cap,
    warnAt: opts.warnAt,
    usagePercent: opts.cap > 0 ? Math.round((total / opts.cap) * 100) : 0,
    oldestAt: account?.oldestAt || null,
  };
}

export async function computeStatusPayload(
  ctx: BlockContext,
  blocosParam?: string | null,
): Promise<{ ok: true; data: Record<string, any> } | { ok: false; status: number; error: string; allowed: readonly string[] }> {
  const { services, lastResolverProbes } = ctx;

  let requested: string[] | null = null;
  if (blocosParam != null && String(blocosParam).trim() !== '') {
    const rawList = String(blocosParam)
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);

    for (const name of rawList) {
      if (!BLOCK_SET.has(name)) {
        return {
          ok: false,
          status: 400,
          error: `bloco desconhecido: "${name}"`,
          allowed: ALL_BLOCKS,
        };
      }
    }
    requested = rawList;
  }

  const reqSet = requested ? new Set<string>(requested) : null;
  const isReq = (name: string) => reqSet === null || reqSet.has(name);

  // Snapshot de métricas memoizado por ciclo de requisição: cada bloco que lê
  // contadores/timers chamava `snapshot()` de novo (até 5 vezes por request
  // completo, cada uma ordenando os anéis de amostra). Os blocos são coerentes
  // o suficiente dividindo a MESMA foto, e o custo cai para uma leitura.
  let memoMetrics: MetricSnapshot | null = null;
  const getMetrics = (): MetricSnapshot => {
    if (!memoMetrics) memoMetrics = services.metrics.snapshot();
    return memoMetrics;
  };

  // Leitura nativa memoizada (Fase 0.7): as duas superfícies do Rust vão em
  // paralelo com prazo curto e fail-open. `null` = nenhuma respondeu.
  let memoNative: Promise<NativeMetrics | null> | null = null;
  const getNative = () => (memoNative ??= pullNativeMetrics());

  // Foto do `streams.db` nativo memoizada (C4): mesmo prazo curto e fail-open
  // das outras pontes. `null` = gateway velho/fora (a rota não existe ou não
  // responde) — o bloco `cache` segue só com o L1 local e SEM `native`, nunca
  // zero inventado. A leitura não alimenta backoff nenhum (é stateless), então
  // não congela a invalidação por obra.
  let memoStats: Promise<NativeStreamsStats | null> | null = null;
  const getStreamsStats = () => (memoStats ??= fetchNativeStreamsStats());

  // Lazy loaders memoizados por ciclo de requisição
  let memoAccount: Promise<any> | null = null;
  const getAccount = () => {
    // A conta é NATIVA: sem braço no gateway (501/queda) não há segunda pergunta
    // ao TS e o painel não pode morrer — `general` segue com `debrid: false`.
    if (!memoAccount) {
      memoAccount = accountTimeout(services, services.debrid.accountStatus()).catch((err) => ({
        ok: false, reason: 'debrid-bridge', error: String((err as Error)?.message || err),
      })) as Promise<any>;
    }
    return memoAccount;
  };

  let memoIndexers: Promise<any> | null = null;
  const getIndexers = () => {
    // O status vivo é medido no gateway: lê o placar antes de decorar o catálogo.
    // O catálogo também só sai do gateway (ponte nativa, F4.6); sem ela, lista vazia.
    if (!memoIndexers) memoIndexers = refreshNativeIndexerStatus().then(() => loadNativeCatalog()).then((native) => native ?? []);
    return memoIndexers;
  };

  const out: Record<string, any> = {
    generatedAt: new Date().toISOString(),
  };

  if (requested) {
    out.blocos = requested;
  }

  // Bloco: general. Vem ANTES do searchFirst de propósito: `getIndexers()` lê o
  // catálogo e essa leitura conta `cache.miss`; o snapshot memoizado precisa
  // nascer DEPOIS dela para o bloco `cache` continuar enxergando a leitura que
  // a própria requisição fez — como enxergava quando cada bloco tirava a
  // própria foto.
  if (isReq('general')) {
    const memory = process.memoryUsage();
    const [account, indexers] = await Promise.all([getAccount(), getIndexers()]);
    const metricSnapshot = getMetrics();
    const resolvers = services.brResolvers.RESOLVERS;
    const metadataTiming = metricSnapshot.timers['search.metadata'];

    out.general = {
      ok: true,
      version: services.config.version,
      uptimeS: metricSnapshot.uptimeS,
      memory: { rss: memory.rss, heapUsed: memory.heapUsed, heapTotal: memory.heapTotal },
      services: {
        addon: true,
        jackett: jackettServiceFlag(indexers),
        debrid: Boolean(account?.ok),
        resolvers: services.config.resolvers.embedded ? resolvers.length : 0,
      },
      search: {
        deadlineMetadata: metricSnapshot.counters['search.deadline.metadata'] || 0,
        deadlineProviders: metricSnapshot.counters['search.deadline.providers'] || 0,
        metadataAvgMs: metadataTiming?.avgMs ?? null,
        metadataP95Ms: metadataTiming?.p95Ms ?? null,
        metadataMaxMs: metadataTiming?.maxMs ?? null,
      },
    };
  }

  // Bloco: searchFirst (KPI I0). Sem produtor nativo, o bloco se declara NÃO
  // MEDIDO — ver `searchFirstBlock`.
  if (isReq('searchFirst')) {
    out.searchFirst = searchFirstBlock(getMetrics().counters);
  }

  // Bloco: metrics — `native` é ADITIVO: sem fonte Rust, a chave não existe.
  if (isReq('metrics')) {
    out.metrics = panelMetrics(getMetrics(), await getNative());
  }

  // Bloco: cache — L1 local + foto nativa do `streams.db` (aditiva, C4).
  if (isReq('cache')) {
    out.cache = cacheBlock(services, getMetrics(), await getStreamsStats());
  }

  // Bloco: debrid — `sweeps` é a foto síncrona das varreduras NATIVAS.
  if (isReq('debrid')) {
    out.debrid = await debridBlock(services, await getAccount());
  }

  // Bloco: autofetch — a ponte da admin decide a fonte (`source`).
  if (isReq('autofetch')) {
    out.autofetch = await autofetchBlock(services);
  }

  // Bloco: releaseIndex — valores nativos (`index.rust.*`) vencem quando medidos.
  if (isReq('releaseIndex')) {
    out.releaseIndex = releaseIndexStatus(services, getMetrics().counters, await getNative());
  }

  // Bloco: harvest — estado do colhedor NATIVO (gateway). Sem `await`: o bloco
  // lê o espelho do poll; `null` vira o estado neutro com `ok:false`.
  if (isReq('harvest')) {
    out.harvest = harvestBlock(services);
  }

  // Bloco: crawl (Fase 4). Um card por site + config ao vivo (o painel monta o
  // LiveConfigCard sem outra chamada). `crawler.status()` só LÊ o `crawl.db`, mas
  // ABRE o que não estiver aberto (idempotente, sem gravar veredito nem fila).
  if (isReq('crawl')) {
    out.crawl = await crawlBlock(services, services.crawlerLive.snapshot());
  }

  // Bloco: f3
  if (isReq('f3')) {
    out.f3 = await brCoverageStatus();
  }

  // Bloco: magnetdb
  if (isReq('magnetdb')) {
    out.magnetdb = services.magnetdb.status();
  }

  // Bloco: magnetBank (banco vivo do Jackett) — separado do `magnetdb` (estoque
  // por conta). O gateway é o único escritor do acervo: o bloco ecoa a admin
  // (F3.3), sem agregação local nem varredura por indexer no poll.
  if (isReq('magnetBank')) {
    out.magnetBank = await magnetBankBlock();
  }

  // Bloco: catalog
  if (isReq('catalog')) {
    out.catalog = await services.debrid.catalogStatusEnv();
  }

  // Bloco: indexers
  if (isReq('indexers')) {
    const indexers = await getIndexers();
    out.indexers = indexers.map((indexer: any) => ({
      ...indexer,
      // O circuito por indexer é do coletor NATIVO (gateway, pela ponte). Sem
      // foto, objeto vazio = "não medido" (a view não inventa 0).
      breaker: breakerFor(indexer.id) || {},
      flagSlow: indexer.status == null ? null : indexer.status.state === 'slow',
      // `fallbackServed` vinha do contador `fallback.indexer.<id>`, que não tem
      // produtor (o fallback 📦 é do gateway e não conta por indexer). Ausência
      // é "não medido" — nunca 0, que passaria por medida.
      fallbackServed: null,
    }));
  }

  // Bloco: resolvers
  if (isReq('resolvers')) {
    out.resolvers = services.brResolvers.RESOLVERS.map((resolver) => {
      const last = lastResolverProbes.get(resolver.name);
      return {
        id: resolver.name,
        label: resolver.name,
        port: resolver.port + services.config.resolvers.portOffset,
        embedded: services.config.resolvers.embedded,
        domain: services.brResolvers.activeSite(resolver.name),
        ...(last ? {
          status: last.status,
          checkedAt: last.checkedAt,
          lastMs: last.lastMs,
          lastError: last.lastError,
          results: last.results,
        } : {}),
      };
    });
  }

  // Bloco novo: conta (total, ready, downloading, dead, cap, warnAt, idade do
  // magnet mais antigo). Sem inferência de "preso" — ver contaBlock.
  if (isReq('conta')) {
    const account = await getAccount();
    const adapter = services.debrid.current();
    out.conta = contaBlock(account, {
      cap: services.config.debrid.accountCap || 1000,
      warnAt: services.config.debrid.accountWarnTotal || 800,
      service: adapter?.id || null,
      label: adapter?.label || null,
    });
  }

  // Bloco gate: divergências ao vivo do Chupim E do Colhedor, cada uma com o
  // dono (`owner`) para o painel abrir a aba certa e focar o `cfg-field`. O dono
  // vem da config que listou a chave — nada hardcoded no cliente. `paused`/
  // `pausedSince` são estado de controle (botão), não campo de formulário.
  if (isReq('gate')) {
    const afSnap = services.autofetchLive.snapshot();
    const hSnap = services.harvesterLive.snapshot();
    const diffs: Array<{ key: string; owner: string; effective: unknown; envDefault: unknown }> = [];
    const seenKeys = new Set<string>();
    for (const [owner, snap] of [['chupim', afSnap], ['colhedor', hSnap]] as const) {
      for (const key of snap.overriddenKeys) {
        if (key === 'paused' || key === 'pausedSince' || seenKeys.has(key)) continue;
        seenKeys.add(key);
        diffs.push({
          key,
          owner,
          effective: (snap.effective as any)[key],
          envDefault: (snap.envDefaults as any)[key],
        });
      }
    }

    out.gate = {
      effective: afSnap.effective,
      envDefaults: afSnap.envDefaults,
      overriddenKeys: afSnap.overriddenKeys,
      diffs: diffs.sort((a, b) => a.key.localeCompare(b.key)),
      fieldOwner: Object.fromEntries(diffs.map((d) => [d.key, d.owner] as const)),
      paused: afSnap.paused,
      pausedSince: afSnap.pausedSince,
      autoFetchPauseAt: afSnap.effective.autoFetchPauseAt,
      envAutoFetchPauseAt: afSnap.envDefaults.autoFetchPauseAt,
      isAutoFetchPauseAtOverridden: afSnap.overriddenKeys.includes('autoFetchPauseAt'),
    };
  }
  if (isReq('nzbgeek')) out.nzbgeek = nzbgeekBlock(services);

  return { ok: true, data: out };
}
