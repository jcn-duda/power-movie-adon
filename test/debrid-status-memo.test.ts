import { viaAccountBridge } from './helpers/rust-remote-stub.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as runtime from '../src/runtime.js';
import debrid from '../src/debrid/index.js';
import { resetAccountStatusMemo } from '../src/debrid/account-status.js';
import config from '../src/config.js';

// A ponte da conta exige token (post sem token nem chama a 8710).
config.jackett.testToken = config.jackett.testToken || 'token-de-teste';

interface AccountStatusResult {
  ok: boolean;
  service: string | null;
  label?: string;
  supported?: boolean;
  reason?: string;
  error?: string;
  warn?: boolean;
  warnAt?: number;
  warnAtUnit?: string;
  magnets?: number;
  ready?: number;
  active?: number;
  limitUsed?: number | null;
  premiumUntil?: number | null;
  oldestAt?: number | string | null;
  usedPct?: number;
  cached?: boolean;
  fetchedAt?: number;
  fix?: string | null;
}

// A conta passa pela ponte (8710): o dublê dela responde com o corpo TS do
// adaptador, por cima do mock de API que cada teste instalou (o `mocked`).
const withKey = (fn: () => unknown) =>
  viaAccountBridge(() => runtime.run(
    {
      opts: { ...runtime.defaults(), debridService: 'alldebrid', debridApiKey: 'chave-de-teste' },
      encoded: 'cfg',
    },
    fn,
  )) as Promise<AccountStatusResult>;

function mockAccountCounting(payload: () => any) {
  const realFetch = globalThis.fetch;
  const realTimeout = AbortSignal.timeout;
  AbortSignal.timeout = () => new AbortController().signal;
  let calls = 0;
  globalThis.fetch = (async (url: any, init: any) => {
    if (String(url).includes('127.0.0.1')) return realFetch(url, init);
    calls += 1;
    return { ok: true, status: 200, json: async () => payload() };
  }) as unknown as typeof globalThis.fetch;
  return {
    count: () => calls,
    restore: () => {
      globalThis.fetch = realFetch;
      AbortSignal.timeout = realTimeout;
    },
  };
}

const okPayload = () => ({
  status: 'success',
  data: {
    magnets: Array.from({ length: 5 }, (_, i) => ({
      id: i,
      ready: true,
      size: 1024,
      uploadDate: 1_700_000_000 + i,
    })),
  },
});

const authPayload = () => ({
  status: 'error',
  error: { code: 'AUTH_BAD_APIKEY', message: 'The auth apikey is invalid' },
});

test('memo: duas leituras dentro do TTL = 1 consulta; corpo traz fetchedAt e cached', async () => {
  const savedTtl = config.debrid.dashboardAccountTtlMs;
  config.debrid.dashboardAccountTtlMs = 60_000;
  resetAccountStatusMemo();
  const mock = mockAccountCounting(okPayload);
  try {
    const first = await withKey(() => debrid.accountStatus());
    const oneFlight = mock.count();
    assert.ok(oneFlight > 0, 'a primeira leitura foi à rede');
    assert.equal(first.cached, false);
    assert.equal(typeof first.fetchedAt, 'number');
    const second = await withKey(() => debrid.accountStatus());
    assert.equal(mock.count(), oneFlight, 'segunda leitura veio do memo');
    assert.equal(second.cached, true);
    assert.equal(second.fetchedAt, first.fetchedAt, 'fetchedAt marca a consulta, não a leitura');
    assert.equal(second.magnets, first.magnets);
  } finally {
    config.debrid.dashboardAccountTtlMs = savedTtl;
    mock.restore();
  }
});

test('memo: TTL expirado reconsulta, e TTL=0 desliga o memo', async () => {
  const savedTtl = config.debrid.dashboardAccountTtlMs;
  resetAccountStatusMemo();
  const mock = mockAccountCounting(okPayload);
  try {
    config.debrid.dashboardAccountTtlMs = 25;
    await withKey(() => debrid.accountStatus());
    const oneFlight = mock.count();
    await new Promise((resolve) => setTimeout(resolve, 60));
    const depois = await withKey(() => debrid.accountStatus());
    assert.equal(mock.count(), oneFlight * 2, 'TTL vencido foi à rede de novo');
    assert.equal(depois.cached, false);

    config.debrid.dashboardAccountTtlMs = 0;
    resetAccountStatusMemo();
    await withKey(() => debrid.accountStatus());
    const base = mock.count();
    await withKey(() => debrid.accountStatus());
    assert.equal(mock.count(), base + oneFlight, 'com 0 cada leitura consulta');
    const direto = await withKey(() => debrid.accountStatus());
    assert.equal(direto.cached, false, 'memo desligado nunca diz cached');
  } finally {
    config.debrid.dashboardAccountTtlMs = savedTtl;
    mock.restore();
  }
});

test('memo: chaves distintas nunca dividem entrada', async () => {
  const savedTtl = config.debrid.dashboardAccountTtlMs;
  config.debrid.dashboardAccountTtlMs = 60_000;
  resetAccountStatusMemo();
  const mock = mockAccountCounting(okPayload);
  try {
    const primeira = await withKey(() => debrid.accountStatus());
    const umaChave = mock.count();
    const outra = await viaAccountBridge(() => runtime.run(
      { opts: { ...runtime.defaults(), debridService: 'alldebrid', debridApiKey: 'outra-chave' }, encoded: 'cfg' },
      () => debrid.accountStatus(),
    )) as AccountStatusResult;
    assert.equal(outra.cached, false, 'chave nova não herda memo da anterior');
    assert.equal(mock.count(), umaChave * 2, 'cada conta pagou a própria consulta');
    const repetida = await withKey(() => debrid.accountStatus());
    assert.equal(repetida.cached, true);
    assert.equal(repetida.fetchedAt, primeira.fetchedAt);
    assert.equal(mock.count(), umaChave * 2, 'memo da primeira chave continua valendo');
  } finally {
    config.debrid.dashboardAccountTtlMs = savedTtl;
    mock.restore();
  }
});

test('memo: chamada concorrente é coalescida em uma consulta só', async () => {
  const savedTtl = config.debrid.dashboardAccountTtlMs;
  config.debrid.dashboardAccountTtlMs = 60_000;
  resetAccountStatusMemo();
  const mock = mockAccountCounting(okPayload);
  try {
    await withKey(() => debrid.accountStatus());
    const umVoo = mock.count();
    resetAccountStatusMemo();
    const antes = mock.count();
    const [a, b] = await Promise.all([
      withKey(() => debrid.accountStatus()),
      withKey(() => debrid.accountStatus()),
    ]);
    assert.equal(mock.count() - antes, umVoo, 'duas leituras concorrentes = 1 consulta');
    assert.equal(a.cached, false);
    assert.equal(b.cached, false, 'quem participou da consulta em voo viu dado novo');
    assert.equal(a.fetchedAt, b.fetchedAt);
  } finally {
    config.debrid.dashboardAccountTtlMs = savedTtl;
    mock.restore();
  }
});

test('memo: falha auth preserva reason/fix e não congela além do TTL', async () => {
  const savedTtl = config.debrid.dashboardAccountTtlMs;
  config.debrid.dashboardAccountTtlMs = 60_000;
  resetAccountStatusMemo();
  const mock = mockAccountCounting(authPayload);
  try {
    const primeira = await withKey(() => debrid.accountStatus());
    assert.equal(primeira.ok, false);
    assert.equal(primeira.reason, 'auth');
    assert.ok(primeira.fix, 'o conserto viaja no corpo da falha');
    const memoizada = await withKey(() => debrid.accountStatus());
    assert.equal(memoizada.cached, true);
    assert.equal(memoizada.reason, primeira.reason);
    assert.equal(memoizada.fix, primeira.fix, 'reason/fix sobrevivem ao memo');
    config.debrid.dashboardAccountTtlMs = 25;
    await new Promise((resolve) => setTimeout(resolve, 60));
    const renovada = await withKey(() => debrid.accountStatus());
    assert.equal(renovada.cached, false, 'TTL curto é o teto do congelamento da falha');
    assert.equal(renovada.reason, 'auth');
  } finally {
    config.debrid.dashboardAccountTtlMs = savedTtl;
    mock.restore();
  }
});

test('dashboardAccounts: timeout sem service ainda entra no espelho com service/label/fix', async () => {
  resetAccountStatusMemo();
  const saved = {
    service: config.debrid.service,
    apiKey: config.debrid.apiKey,
    allowEnvKey: config.debrid.allowEnvKey,
    ttl: config.debrid.dashboardAccountTtlMs,
  };
  config.debrid.service = 'alldebrid';
  config.debrid.apiKey = 'chave-op';
  config.debrid.allowEnvKey = true;
  config.debrid.dashboardAccountTtlMs = 60_000;
  try {
    const accounts = await runtime.run(
      {
        opts: { ...runtime.defaults(), debridService: 'alldebrid', debridApiKey: 'chave-ativa' },
        encoded: 'cfg',
      },
      () => debrid.dashboardAccounts({
        ok: false,
        reason: 'timeout',
        error: 'timeout consultando o debrid',
      }),
    ) as Record<string, any>;
    assert.ok(accounts.alldebrid, 'timeout sem service não some do espelho');
    assert.equal(accounts.alldebrid.service, 'alldebrid');
    assert.equal(accounts.alldebrid.label, 'AllDebrid');
    assert.equal(accounts.alldebrid.reason, 'timeout');
    assert.ok(accounts.alldebrid.fix);
  } finally {
    config.debrid.service = saved.service;
    config.debrid.apiKey = saved.apiKey;
    config.debrid.allowEnvKey = saved.allowEnvKey;
    config.debrid.dashboardAccountTtlMs = saved.ttl;
    resetAccountStatusMemo();
  }
});

test('dashboardAccounts reutiliza o memo para a conta do operador', async () => {
  resetAccountStatusMemo();
  const saved = {
    service: config.debrid.service,
    apiKey: config.debrid.apiKey,
    allowEnvKey: config.debrid.allowEnvKey,
    ttl: config.debrid.dashboardAccountTtlMs,
  };
  const mock = mockAccountCounting(okPayload);
  config.debrid.service = 'alldebrid';
  config.debrid.apiKey = 'chave-do-operador';
  config.debrid.allowEnvKey = true;
  config.debrid.dashboardAccountTtlMs = 60_000;
  try {
    const ler = () =>
      viaAccountBridge(() => runtime.run(
        { opts: { ...runtime.defaults(), debridService: 'premiumize', debridApiKey: 'chave-pm' }, encoded: 'cfg' },
        () => debrid.dashboardAccounts({ ok: true, service: 'premiumize' }),
      )) as Promise<Record<string, any>>;
    const first = await ler();
    const umVoo = mock.count();
    assert.ok(first.alldebrid, 'conta do operador entra no mapa');
    assert.equal(first.alldebrid.cached, false);
    const second = await ler();
    assert.equal(mock.count(), umVoo, 'segunda leitura do operador veio do memo');
    assert.equal(second.alldebrid.cached, true);
    assert.equal(second.alldebrid.fetchedAt, first.alldebrid.fetchedAt);
  } finally {
    mock.restore();
    config.debrid.service = saved.service;
    config.debrid.apiKey = saved.apiKey;
    config.debrid.allowEnvKey = saved.allowEnvKey;
    config.debrid.dashboardAccountTtlMs = saved.ttl;
  }
});

test('memo: consulta pendurada para sempre não prende o inFlight — teto libera e a próxima reconsulta', async () => {
  // Produção (2026-10-07): um fetch da AllDebrid ficou pendente sem socket e
  // todo poll do painel se pendurou na mesma promessa até reiniciar.
  const saved = {
    ttl: config.debrid.dashboardAccountTtlMs,
    timeout: config.debrid.timeout,
    dash: config.debrid.dashboardAccountTimeoutMs,
  };
  config.debrid.dashboardAccountTtlMs = 20;
  config.debrid.timeout = 10;
  config.debrid.dashboardAccountTimeoutMs = 10;
  resetAccountStatusMemo();
  const realFetch = globalThis.fetch;
  let hang = true;
  let calls = 0;
  globalThis.fetch = (async (url: any, init: any) => {
    if (String(url).includes('127.0.0.1')) return realFetch(url, init);
    calls += 1;
    if (hang) return new Promise(() => {});
    return { ok: true, status: 200, json: async () => okPayload() };
  }) as unknown as typeof globalThis.fetch;
  // O teto usa timer com unref (não segura o processo); aqui o loop precisa viver.
  const keepAlive = setInterval(() => {}, 5);
  try {
    const travada = await withKey(() => debrid.accountStatus());
    assert.equal(travada.ok, false);
    assert.equal(travada.reason, 'timeout');
    hang = false;
    await new Promise((resolve) => setTimeout(resolve, 40));
    const depois = await withKey(() => debrid.accountStatus());
    assert.equal(depois.ok, true, 'slot em voo foi liberado e a conta volta');
    assert.equal(calls, 2);
  } finally {
    clearInterval(keepAlive);
    globalThis.fetch = realFetch;
    config.debrid.dashboardAccountTtlMs = saved.ttl;
    config.debrid.timeout = saved.timeout;
    config.debrid.dashboardAccountTimeoutMs = saved.dash;
    resetAccountStatusMemo();
  }
});

test('dashboardAccounts consulta a conta do operador pela ponte 8710', async () => {
  resetAccountStatusMemo();
  const saved = {
    service: config.debrid.service,
    apiKey: config.debrid.apiKey,
    allowEnvKey: config.debrid.allowEnvKey,
  };
  config.debrid.service = 'alldebrid';
  config.debrid.apiKey = 'chave-operador-d1';
  config.debrid.allowEnvKey = true;
  const realFetch = globalThis.fetch;
  const realTimeout = AbortSignal.timeout;
  AbortSignal.timeout = () => new AbortController().signal;
  const hits: string[] = [];
  const base = (process.env.DEBRID_INTERNAL_URL || 'http://127.0.0.1:8710').replace(/\/$/, '');
  globalThis.fetch = (async (url: any, init: any) => {
    const str = String(url);
    if (str === `${base}/debrid/account`) {
      hits.push(str);
      const body = JSON.parse(String(init?.body ?? '{}'));
      assert.equal(body.service, 'alldebrid');
      assert.equal(body.apiKey, 'chave-operador-d1');
      return new Response(JSON.stringify({ magnets: 15, ready: 12, active: 3, error: 0 }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      });
    }
    throw new Error(`chamada direta inesperada: ${str}`);
  }) as unknown as typeof globalThis.fetch;
  try {
    const accounts = await runtime.run(
      { opts: { ...runtime.defaults(), debridService: 'premiumize', debridApiKey: 'chave-pm' }, encoded: 'cfg' },
      () => debrid.dashboardAccounts({ ok: true, service: 'premiumize' }),
    ) as Record<string, AccountStatusResult>;
    assert.equal(hits.length, 1);
    assert.equal(accounts.alldebrid?.ok, true);
    assert.equal(accounts.alldebrid?.magnets, 15);
  } finally {
    globalThis.fetch = realFetch;
    AbortSignal.timeout = realTimeout;
    config.debrid.service = saved.service;
    config.debrid.apiKey = saved.apiKey;
    config.debrid.allowEnvKey = saved.allowEnvKey;
    resetAccountStatusMemo();
  }
});
