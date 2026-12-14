import { test } from 'node:test';
import assert from 'node:assert';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import * as metrics from '../src/utils/metrics.js';
import {
  NAMESPACE_VERSIONS, LEGACY_PREFIXES, AUTOFETCH_NATIVE_PREFIXES, RUST_OWNED, prefix,
} from '../src/utils/cache-keys.js';
import { quotaFor, QUOTAS } from '../src/utils/cache-quotas.js';

// Balde vivo do Node e pequeno, usado nos testes de estouro/LRU desde que o
// `rdt` saiu na F2 da guilhotina do cache L1 (o formato do invariante é o mesmo).
const NOTIFY_QUOTA = 100;
const TTL_S = 3600;

let hasNodeSqlite = true;
try {
  await import('node:sqlite');
} catch {
  hasNodeSqlite = false;
}

// Caminho absoluto do módulo compilado. Cada teste recarrega com query única
// para nascer limpo: o cache.ts é dono de todo o estado mutável, e o cache-db
// vive numa closure criada a cada instância. Sem query para os filhos, quando
// eles precisam compartilhar a instância com o magnetdb.
const CACHE_URL = new URL('../src/utils/cache.js', import.meta.url).href;
let cacheSeq = 0;
const freshCache = (): Promise<any> => import(`${CACHE_URL}?fresh=${Date.now()}-${cacheSeq++}`);

test('estouro de notify despeja só o próprio namespace e preserva outro balde', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();

    // `streams` saiu do L1 no F4.2(c) (Rust-owned), `davail`/`mag` saíram na
    // T2-L5b e `rdt` saiu na F2: o vizinho agora é um balde vivo do Node. O
    // invariante é o mesmo — cota de um não despeja o outro.
    cache.set('meta:movie:tt-vizinho', { available: true }, TTL_S);
    for (let i = 0; i < NOTIFY_QUOTA; i++) cache.set(`notify:url-${i}`, { n: i }, TTL_S);
    cache.set('notify:overflow', { n: 'overflow' }, TTL_S);

    assert.deepEqual(cache.get('meta:movie:tt-vizinho'), { available: true });
    assert.equal(cache.get('notify:url-0'), null, 'LRU de notify sai na própria cota');
    assert.deepEqual(cache.get('notify:overflow'), { n: 'overflow' });
    assert.equal(cache.snapshot().namespaces.notify.entries, NOTIFY_QUOTA);
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('cotas: split RD (rdc ledger, rdq fila) preserva a folga do UNIVERSO sob o teto', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();
    assert.equal(cache.QUOTAS.raw, 800);
    assert.equal(cache.QUOTAS.streams, 2000);
    assert.equal(cache.QUOTAS.davail, 1000);
    assert.equal(cache.QUOTAS.mag, 50000);
    assert.equal(cache.QUOTAS.rdc, 14000);
    assert.equal(cache.QUOTAS.rdq, 500);
    assert.equal(cache.QUOTAS.adprot, 2000);
    assert.equal(cache.QUOTAS.idx, 2000);
    assert.equal(cache.QUOTAS.fsz, 3000);
    // Fase 2 do Chupim: o teto por obra (`autofetch:v3:o:`) divide o balde com
    // markers/dead/queues/prefetch/sup, então a cota dobrou e o teto global
    // subiu junto — sempre estritamente acima da soma.
    assert.equal(cache.QUOTAS.autofetch, 4000);
    // `muri` foi aposentado: a URI por hash saiu do cache para o banco
    // permanente, a cota (20.000) saiu do universo e o teto voltou a 93.000.
    assert.equal(cache.QUOTAS.muri, undefined, 'muri não é mais namespace de cache');
    assert.equal('muri' in NAMESPACE_VERSIONS, false, 'muri não é mais versionado');
    assert.ok(LEGACY_PREFIXES.includes('muri:'), 'prefixo legado é descartado no boot');
    // `tsj` saiu com o runtime Jev: julgamento órfão não pode ficar no disco.
    assert.equal('tsj' in NAMESPACE_VERSIONS, false, 'tsj não é mais versionado');
    assert.ok(LEGACY_PREFIXES.includes('tsj:'), 'julgamento do Jev é descartado no boot');
    // F2 da guilhotina: `rdt` (cache Torrentio do oráculo) e `dinv` (memo do
    // inventário RD) não têm escritor no Node — cota e versão saíram e o órfão
    // no disco é podado no boot pelo LEGACY_PREFIXES.
    assert.equal(cache.QUOTAS.rdt, undefined, 'rdt não é mais cota do Node');
    assert.equal('rdt' in NAMESPACE_VERSIONS, false, 'rdt não é mais versionado');
    assert.ok(LEGACY_PREFIXES.includes('rdt:'), 'rdt órfão é descartado no boot');
    assert.equal(cache.QUOTAS.dinv, undefined, 'dinv não é mais cota do Node');
    assert.equal('dinv' in NAMESPACE_VERSIONS, false, 'dinv não é mais versionado');
    assert.ok(LEGACY_PREFIXES.includes('dinv:'), 'dinv órfão é descartado no boot');
    assert.equal(cache.MAX_ENTRIES, 93000);
    // A conta que o teto tem que cobrir mudou com o corte do L1 (fatia F4):
    // os 16 namespaces RUST_OWNED (`RUST_OWNED` em cache-keys.ts) têm dono único
    // no gateway e as guardas do motor (isRustOwned/isForeignKey) recusam a
    // chave ANTES de contar no store (`set`/`forget`/`forgetMany`/`persist` em
    // cache.ts) — nenhuma linha deles entra no L1. A cota que a tabela ainda
    // carrega para esses baldes é o contrato do porte/golden
    // (`adom-core::cache_quotas` + rust/golden/cache-quotas.jsonl), não verba
    // do Node. O universo ALCANÇÁVEL é a união dos dois registros MENOS os
    // Rust-owned, mais o balde `__default` das chaves sem `:`. E o que pode
    // entrar no L1 continua sem viver de fallback: `quotaFor` devolve
    // `__default` para todo nome sem entrada própria — foi assim que o teto
    // ficou abaixo da conta real sem nenhum teste reclamar.
    const universo = new Set([...Object.keys(cache.QUOTAS), ...Object.keys(NAMESPACE_VERSIONS)]);
    universo.delete('__default');
    const rustOwned = new Set(RUST_OWNED);
    const noL1 = [...universo].filter((ns) => !rustOwned.has(ns));
    // A lista de donos no gateway está fechada em 16: surgiu um 17º, a conta
    // abaixo muda e tem que ser refeita aqui.
    assert.equal(universo.size - noL1.length, RUST_OWNED.length, 'RUST_OWNED é fechado');
    const deFallback = noL1.filter((ns) => cache.QUOTAS[ns] === undefined);
    assert.deepEqual(
      deFallback,
      [],
      `namespace sem cota explícita soma ${cache.QUOTAS.__default} cada ao universo: ${deFallback.join(', ')}`,
    );
    const somaUniverso =
      noL1.reduce((sum, ns) => sum + cache.QUOTAS[ns], 0) + cache.QUOTAS.__default;
    // Conta fechada de hoje: indexer-status 200, notify 100, cfg 50, seed 20
    // = 370 nomeados, + 500 do `__default` = 870 contra o teto de 93.000. Os
    // 82.801 dos 16 Rust-owned (mag 50.000, rdc 14.000, autofetch 4.000…)
    // saíram da conta do L1; rdt 2.500 e dinv 50 saíram na F2 (baldes sem
    // escritor no Node); tmdb/tmdbc/meta (500×3) saíram no passo 4 do corte do
    // fallback.
    // Mexeu em cota de namespace que ainda tem leitor/escritor no Node,
    // reconta aqui. (`nzbdl` é Rust-owned: fora do L1, fora da conta.)
    assert.equal(somaUniverso, 870);
    assert.ok(
      somaUniverso < cache.MAX_ENTRIES,
      `soma do universo (${somaUniverso}, ${noL1.length} namespaces no L1 + __default) < teto (${cache.MAX_ENTRIES})`,
    );
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('raw é dono no gateway: o set do Node recusa o namespace inteiro e não monta balde', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();
    const RAW_QUOTA = cache.QUOTAS.raw;

    cache.set('meta:movie:tt-vizinho', { available: true }, TTL_S);
    // A cota de raw (800) passou a ser aplicada pelo RawCacheStore no gateway
    // (`raw_tests.rs`); no Node nem a primeira linha entra — segundo escritor
    // deixaria o `forget`/prune apagar linha fresca do Rust.
    for (let i = 0; i < RAW_QUOTA + 1; i += 1) {
      cache.set(`raw:v1:jackett:yts:movie:t-${i}`, { items: [] }, TTL_S);
    }

    assert.deepEqual(cache.get('meta:movie:tt-vizinho'), { available: true });
    assert.equal(cache.get('raw:v1:jackett:yts:movie:t-0'), null, 'linha raw não sobe no L1');
    assert.equal(cache.snapshot().namespaces.raw, undefined, 'balde raw não é montado no Node');
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('LRU de notify é escolhido dentro do namespace, não pela ordem global', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();

    cache.set('meta:movie:tt-vizinho', { title: 'vizinho antigo' }, TTL_S);
    for (let i = 0; i < NOTIFY_QUOTA; i++) cache.set(`notify:lru-${i}`, { n: i }, TTL_S);
    assert.deepEqual(cache.get('notify:lru-0'), { n: 0 }, 'renova o LRU de notify');
    cache.set('notify:overflow', { n: 'overflow' }, TTL_S);

    assert.deepEqual(cache.get('meta:movie:tt-vizinho'), { title: 'vizinho antigo' });
    assert.deepEqual(cache.get('notify:lru-0'), { n: 0 }, 'entrada renovada sobrevive');
    assert.equal(cache.get('notify:lru-1'), null, 'próximo LRU do notify é expulso');
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('hit/miss por namespace: contadores globais ganham o sufixo do balde', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();
    metrics.reset();

    cache.set('meta:movie:tt-coringa', { itens: [] }, TTL_S);
    assert.deepEqual(cache.get('meta:movie:tt-coringa'), { itens: [] });
    cache.get('meta:movie:tt-faltante');
    cache.get('sem-prefixo');

    const counters = metrics.snapshot().counters;
    assert.equal(counters['cache.hit'], 1, 'contador global de hit preservado');
    assert.equal(counters['cache.hit.meta'], 1, 'hit ganha o sufixo do namespace');
    assert.equal(counters['cache.miss'], 2, 'contador global de miss preservado');
    assert.equal(counters['cache.miss.meta'], 1, 'miss ganha o sufixo do namespace');
    assert.equal(counters['cache.miss.__default'], 1, 'chave sem prefixo cai no balde padrão');
  } finally {
    metrics.reset();
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('modo sem persistência (CACHE_PERSIST="false"): operações puras em memória com statements nulos', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  const originalDbPath = process.env.CACHE_DB_PATH;
  try {
    process.env.CACHE_PERSIST = 'false';
    delete process.env.CACHE_DB_PATH;
    const cache = await freshCache();

    cache.set('mem-1', { a: 1 }, 3600);
    cache.set('mem-2', { b: 2 }, 3600);
    assert.strictEqual(cache.size(), 2);
    assert.deepStrictEqual(cache.get('mem-1'), { a: 1 });

    cache.forget('mem-1');
    assert.strictEqual(cache.get('mem-1'), null);
    assert.strictEqual(cache.size(), 1);

    cache.forgetMany(['mem-2']);
    assert.strictEqual(cache.get('mem-2'), null);
    assert.strictEqual(cache.size(), 0);

    cache.set('mem-3', { c: 3 }, 3600);
    cache.clear();
    assert.strictEqual(cache.size(), 0);
    assert.strictEqual(cache.get('mem-3'), null);
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
    if (originalDbPath === undefined) delete process.env.CACHE_DB_PATH;
    else process.env.CACHE_DB_PATH = originalDbPath;
  }
});

test('close() libera o SQLite sem derrubar o L1 e aceita chamada repetida', {
  skip: !hasNodeSqlite && 'node:sqlite indisponível — precisa de Node 22+',
}, async () => {
  const originalDbPath = process.env.CACHE_DB_PATH;
  const originalPersist = process.env.CACHE_PERSIST;
  const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'adom-cache-close-'));
  const dbPath = path.join(tempDir, 'cache.db');

  try {
    delete process.env.CACHE_PERSIST;
    process.env.CACHE_DB_PATH = dbPath;
    const cache = await freshCache();

    cache.set('antes', { n: 1 }, TTL_S);
    cache.close();

    assert.deepEqual(cache.get('antes'), { n: 1 }, 'leitura pós-close continua valendo');
    assert.doesNotThrow(() => cache.set('depois', { n: 2 }, TTL_S));
    assert.deepEqual(cache.get('depois'), { n: 2 });
    assert.doesNotThrow(() => cache.close(), 'close() repetido é seguro');

    assert.equal(fs.existsSync(`${dbPath}-wal`), false, 'o -wal tem que sumir no close');
  } finally {
    if (originalDbPath === undefined) delete process.env.CACHE_DB_PATH;
    else process.env.CACHE_DB_PATH = originalDbPath;
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
    fs.rmSync(tempDir, { recursive: true, force: true });
  }
});

test('teto global despeja e termina: prune não pode repetir a mesma chave', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();

    const porNamespace = cache.QUOTAS.__default;
    const namespaces = Math.ceil(cache.MAX_ENTRIES / porNamespace) + 1;
    for (let ns = 0; ns < namespaces; ns += 1) {
      for (let i = 0; i < porNamespace; i += 1) {
        cache.set(`teto${ns}:${i}`, { i }, TTL_S);
      }
    }

    assert.ok(
      cache.size() <= cache.MAX_ENTRIES,
      `store parou em ${cache.size()}, acima do teto ${cache.MAX_ENTRIES}`,
    );
    cache.set('teto-final:1', { ok: true }, TTL_S);
    assert.deepEqual(cache.get('teto-final:1'), { ok: true });
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

const sleep = (ms: any) => new Promise((resolve) => setTimeout(resolve, ms));

test('getWithStale: três estados — fresco, expirado na graça, fora da janela', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();

    cache.set('swr:fresh', { n: 1 }, TTL_S);
    assert.deepEqual(cache.getWithStale('swr:fresh', 300), { value: { n: 1 }, stale: false });

    cache.set('swr:grace', { n: 2 }, 0.05);
    cache.set('swr:gone', { n: 3 }, 0.05);
    await sleep(120);

    assert.deepEqual(cache.getWithStale('swr:grace', 300), { value: { n: 2 }, stale: true });
    assert.deepEqual(
      cache.getWithStale('swr:grace', 300),
      { value: { n: 2 }, stale: true },
      'leitura stale não chama forget: a segunda leitura vê a mesma entrada',
    );

    assert.equal(cache.getWithStale('swr:gone', 0.02), null);
    assert.equal(cache.getWithStale('swr:gone', 300), null, 'a entrada foi apagada, não só escondida');

    assert.equal(cache.getWithStale('swr:inexistente', 300), null);
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('cache.set de chave idx não entra no L1 (dono é o Rust)', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();
    cache.set('idx:v14:should-not-land', { x: 1 }, TTL_S);
    cache.set('idx:dashboard-scope', { ok: 1 }, TTL_S);
    assert.equal(cache.get('idx:v14:should-not-land'), null);
    assert.equal(cache.get('idx:dashboard-scope'), null);
    assert.equal(cache.snapshot().namespaces.idx, undefined);
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('cache.set de chave streams não entra no L1 (dono é o streams.db) e a leitura devolve null', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();
    // F4.2(c): o único escritor de `streams:v21` é o gateway Rust. A escrita do
    // Node vira no-op — e é isso que libera o caminho vivo a cair na ponte.
    cache.set('streams:v21:movie:tt123:{}:account:a', { streams: [{ name: 'x' }] }, TTL_S);
    assert.equal(cache.get('streams:v21:movie:tt123:{}:account:a'), null, 'L1 nasce vazio');
    // A LEITURA não é bloqueada por `isRustOwned` (só escrita/forget/persist):
    // devolve null em vez de lançar, que é o sinal para a rota consultar a ponte.
    assert.equal(cache.snapshot().namespaces.streams, undefined, 'nenhum balde criado');
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('cache.set de chave de obra (o:) não entra no L1: o registro é do KV nativo', async () => {
  const originalPersist = process.env.CACHE_PERSIST;
  try {
    process.env.CACHE_PERSIST = 'false';
    const cache = await freshCache();
    const obraPrefix = `${prefix('autofetch')}o:`;
    const key = `${obraPrefix}${'a'.repeat(64)}`;
    // O registro F2 nasce no núcleo (`enqueue_obra.rs`; a família TS `obra`
    // saiu na L6). `o:` entrou em
    // `AUTOFETCH_NATIVE_PREFIXES` porque o Node gravava a MESMA linha no L1 e o
    // `forget` dele podia apagar a linha fresca do nativo: quem lê (a evicção)
    // podia ver registro mais velho que o commit nativo. Dono único = nativo.
    assert.ok(AUTOFETCH_NATIVE_PREFIXES.includes(obraPrefix), 'o: é prefixo nativo');
    cache.set(key, { entries: [{ hash: 'h', pool: 'br', acceptedAt: 1 }] }, TTL_S);
    assert.equal(cache.get(key), null, 'o segundo escritor não chega ao L1');
    assert.equal(cache.peek(key), null, 'nem a leitura quieta vê a escrita');
    assert.equal(cache.snapshot().namespaces.autofetch, undefined, 'nenhum balde criado');
    // `forget` do Node também é no-op: a poda é da ponte.
    cache.set(key, { entries: [] }, TTL_S);
    assert.equal(cache.has(key), false, 'nada ficou no store para o forget alcançar');
  } finally {
    if (originalPersist === undefined) delete process.env.CACHE_PERSIST;
    else process.env.CACHE_PERSIST = originalPersist;
  }
});

test('quotaFor: cota declarada vale como está, inclusive 0', () => {
  // Com `||`, um namespace declarado com 0 (nada retido) ganhava o fallback de
  // 500 em silêncio — o oposto do pedido, e invisível para a soma do universo,
  // que leria 0. Nome desconhecido continua caindo no `__default`.
  // `QUOTAS` é congelado e `quotaFor` o lê direto, então não dá para injetar um
  // namespace com 0 daqui: o que este teste prende é o contrato observável —
  // cota declarada é devolvida como está (o `mag_meta: 1` é a menor que existe)
  // e só nome AUSENTE cai no fallback.
  assert.equal(quotaFor('mag_meta'), QUOTAS.mag_meta);
  assert.notEqual(quotaFor('mag_meta'), QUOTAS.__default, 'cota pequena não vira fallback');
  assert.equal(quotaFor('__nao_existe__'), QUOTAS.__default);
  assert.equal(quotaFor('__default'), QUOTAS.__default);
});
