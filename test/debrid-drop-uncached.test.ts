// Rodada 2: checagem ligada.
import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import config from '../src/config.js';
import * as alldebrid from './helpers/pipeline-oracle/debrid-bodies/alldebrid-http.js';
import { bodies as alldebridBodies } from './helpers/pipeline-oracle/debrid-bodies/alldebrid.js';
import * as held from './helpers/pipeline-oracle/protected.js';
import * as metrics from '../src/utils/metrics.js';
import { prefix } from '../src/utils/cache-keys.js';
import { kvSet } from '../src/utils/native-kv.js';
import { accountScope } from '../src/utils/request-key.js';
import { mockAccountWith, settle, flushImmediate, type FileEntry } from './helpers/alldebrid-account-mock.js';

/** Grava um registro adprot direto na chave real, com a idade que o teste quer. */
const retain = (
  account: string,
  hash: string,
  { readyAt = null, acceptedAt = Date.now() }: { readyAt?: number | null; acceptedAt?: number } = {},
) => {
  kvSet(`${prefix('adprot')}alldebrid:${account}:${hash}`, { acceptedAt, readyAt }, 3600);
};

/**
 * A limpeza automática da AllDebrid — o único código do addon que APAGA coisa
 * na conta do usuário. O contrato dela colide de propósito com o download
 * automático da fonte BR: o dropUncached remove tudo que não está em cache, e o
 * autofetch coloca de propósito um torrent que ainda não está pronto.
 *
 * As travas de autofetch e a semântica de src/debrid/protected.js estão em
 * test/autofetch.test.js. Aqui é o adaptador: quem de fato chama /magnet/delete.
 */

const KEY = 'chave-de-teste';
const ACCOUNT = accountScope(KEY);
const READY = 'a'.repeat(40);
const COLD = 'b'.repeat(40);
const HELD = 'c'.repeat(40);

/** id do magnet na conta, por hash — é o que o /magnet/delete recebe. */
const IDS = { [READY]: 111, [COLD]: 222, [HELD]: 333 };

/**
 * Dublê da API v4.1. Só precisa de /magnet/upload (que é a própria checagem de
 * cache da AllDebrid), /magnet/status e /magnet/delete.
 */
function mockAllDebrid({ ready = [], statusOf = () => 'Ready', files = [] }: { ready?: string[]; statusOf?: (id: number) => string; files?: FileEntry[] } = {}) {
  const deleted: number[] = [];
  const uploaded: string[] = [];
  const realFetch = globalThis.fetch;
  const realTimeout = AbortSignal.timeout;
  // O AbortSignal.timeout real deixaria um timer pendurado por teste.
  AbortSignal.timeout = () => new AbortController().signal;

  globalThis.fetch = (async (input: any) => {
    const url = new URL(String(input));
    const body = (data: any) => ({ ok: true, async json() { return { status: 'success', data }; } });

    if (url.pathname.endsWith('/magnet/upload')) {
      const hashes = url.searchParams.getAll('magnets[]');
      uploaded.push(...hashes);
      return body({
        magnets: hashes.map((hash) => ({
          hash,
          ready: ready.includes(hash),
          id: IDS[hash] ?? 999,
        })),
      });
    }
    if (url.pathname.endsWith('/magnet/delete')) {
      deleted.push(Number(url.searchParams.get('id')));
      return body({ message: 'deleted' });
    }
    if (url.pathname.endsWith('/magnet/status')) {
      const id = Number(url.searchParams.get('id'));
      return body({ magnets: { id, status: statusOf(id), files } });
    }
    if (url.pathname.endsWith('/link/unlock')) {
      return body({ link: 'https://cdn.alldebrid.test/arquivo.mkv' });
    }
    throw new Error(`URL inesperada no teste: ${url.pathname}`);
  }) as unknown as typeof globalThis.fetch;

  return {
    deleted,
    uploaded,
    restore() {
      globalThis.fetch = realFetch;
      AbortSignal.timeout = realTimeout;
    },
  };
}

// A espera entre polls do resolveLink usa timer unref() — ela não segura o
// event loop. Com o fetch dublado (que resolve em microtask) não sobra nenhum
// handle vivo, o loop esvazia no meio do poll e o runner aborta os testes
// pendentes. Este handle existe só para manter o loop de pé enquanto o arquivo
// roda; não muda o comportamento do adaptador.
let keepAlive: any;
before(() => {
  keepAlive = setInterval(() => {}, 1000);
});
after(() => clearInterval(keepAlive));

test('checkCached remove da conta o que não está em cache e preserva o que está', async () => {
  const api = mockAllDebrid({ ready: [READY] });
  try {
    const result = await alldebridBodies.checkCached(KEY, [READY, COLD]);

    assert.deepEqual([...result.cached], [READY]);
    await settle();
    // Sem isto, cada busca deixa um download rodando na conta — chegaram a 226
    // fantasmas acumulados antes da limpeza existir.
    assert.deepEqual(api.deleted, [IDS[COLD]], 'só o não cacheado é removido');
  } finally {
    api.restore();
  }
});

test('hash protegido pelo autofetch sobrevive à limpeza; solto, volta a ser removido', async () => {
  const api = mockAllDebrid({ ready: [] });
  try {
    held.hold(HELD, 3600, ACCOUNT);
    await alldebridBodies.checkCached(KEY, [COLD, HELD]);
    await settle();

    // O protegido está "não pronto" justamente porque pedimos que baixasse:
    // apagá-lo joga fora o download no meio.
    assert.deepEqual(api.deleted, [IDS[COLD]], 'o protegido não entra na limpeza');

    held.release(HELD, ACCOUNT);
    await alldebridBodies.checkCached(KEY, [HELD]);
    await settle();
    assert.deepEqual(api.deleted, [IDS[COLD], IDS[HELD]], 'liberado, volta à limpeza normal');
  } finally {
    held.release(HELD, ACCOUNT);
    api.restore();
  }
});

test('a proteção é por conta: o mesmo hash em outra conta continua sendo limpo', async () => {
  const api = mockAllDebrid({ ready: [] });
  const OUTRA = 'chave-de-outra-conta';
  try {
    held.hold(HELD, 3600, ACCOUNT);
    await alldebridBodies.checkCached(OUTRA, [HELD]);
    await settle();

    assert.deepEqual(api.deleted, [IDS[HELD]], 'a proteção de uma conta não vale para a outra');
  } finally {
    held.release(HELD, ACCOUNT);
    api.restore();
  }
});

test('os dois switches desligados não apagam nada, e ainda assim informa o cache', async () => {
  const api = mockAllDebrid({ ready: [READY] });
  const origUncached = config.debrid.dropUncached;
  const origReady = config.debrid.dropReady;
  try {
    config.debrid.dropUncached = false;
    config.debrid.dropReady = false;
    const result = await alldebridBodies.checkCached(KEY, [READY, COLD]);
    await settle();

    assert.deepEqual([...result.cached], [READY]);
    assert.deepEqual(api.deleted, [], 'desligado é desligado: a conta não é tocada');
  } finally {
    config.debrid.dropUncached = origUncached;
    config.debrid.dropReady = origReady;
    api.restore();
  }
});

test('resolveLink apaga o magnet quando o torrent não fica pronto', async () => {
  // Nenhum poll devolve Ready: é o play que falha e deixaria o fantasma.
  const api = mockAllDebrid({ statusOf: () => 'Downloading' });
  try {
    const link = await alldebridBodies.resolveLink(KEY, COLD, {});

    assert.equal(link, null, 'sem link: melhor devolver nada e deixar escolher outro');
    assert.deepEqual(api.deleted, [IDS[COLD]]);
  } finally {
    api.restore();
  }
});

test('resolveLink NÃO apaga um hash protegido que ainda está baixando', async () => {
  const api = mockAllDebrid({ statusOf: () => 'Downloading' });
  try {
    held.hold(HELD, 3600, ACCOUNT);
    const link = await alldebridBodies.resolveLink(KEY, HELD, {});

    // O usuário clicou num BR que está baixando por nossa conta: apagar aqui
    // jogaria fora o progresso e a próxima busca recomeçaria do zero.
    assert.equal(link, null);
    assert.deepEqual(api.deleted, [], 'o download em andamento é preservado');
  } finally {
    held.release(HELD, ACCOUNT);
    api.restore();
  }
});

test('resolveLink em cache devolve o link e não toca na conta', async () => {
  const api = mockAllDebrid({
    statusOf: () => 'Ready',
    files: [
      { n: 'Filme.2024.1080p', e: [{ n: 'sample.mkv', s: 1024, l: 'https://ad.test/sample' }, { n: 'filme.mkv', s: 9_000_000, l: 'https://ad.test/filme' }] },
    ],
  });
  try {
    const link = await alldebridBodies.resolveLink(KEY, READY, {});

    assert.equal(link, 'https://cdn.alldebrid.test/arquivo.mkv');
    assert.deepEqual(api.deleted, [], 'torrent pronto nunca é removido');
  } finally {
    api.restore();
  }
});

test('erro da API vira exceção em vez de "nada em cache"', async () => {
  const realFetch = globalThis.fetch;
  const realTimeout = AbortSignal.timeout;
  AbortSignal.timeout = () => new AbortController().signal;
  globalThis.fetch = (async () => ({
    ok: true,
    async json() {
      return { status: 'error', error: { code: 'AUTH_BAD_APIKEY', message: 'chave inválida' } };
    },
  })) as unknown as typeof globalThis.fetch;

  try {
    // batched só deixa passar quando ALGUM lote responde; com todos falhando o
    // erro tem que subir, senão chave inválida viraria "seu debrid não tem nada"
    // e o cachedOnly apagaria a lista inteira em silêncio.
    //
    // AUTH_BAD_APIKEY sobe marcado como credencial recusada (antes vinha o
    // genérico "nenhum lote"): é o que deixa o orquestrador devolver a lista
    // como P2P em vez de prometer um debrid que não autentica.
    await assert.rejects(
      () => alldebridBodies.checkCached(KEY, [READY, COLD]),
      (err: any) => err.isAuthError === true && /chave inválida/.test(err.message),
    );
  } finally {
    globalThis.fetch = realFetch;
    AbortSignal.timeout = realTimeout;
  }
});

// --- Limpeza dos PRONTOS ---------------------------------------------------
//
// A checagem de cache é um upload, e por muito tempo ela só removia o que não
// estava pronto. Os prontos ficavam: cada busca sobe dezenas de hashes, e a
// conta chegou a 2300 magnets em quatro dias de uso — até bater o teto da
// AllDebrid, derrubar a checagem inteira e fazer o ⚡ sumir de TODOS os streams.
//
// Apagar é seguro (o cache é do serviço, não da conta; o play reenvia o hash),
// menos em dois casos: o download do autofetch (`held`) e o que o usuário já
// tinha na conta — daí o inventário de referência.

test('a primeira checagem não apaga pronto: preserva o fail-safe inicial', async () => {
  // Mesmo com inventário carregado antes do upload, a primeira checagem não
  // apaga prontos: o segundo passe é que limpa o resíduo da própria busca.
  const NOVO = 'd'.repeat(40);
  const api = mockAccountWith([], [NOVO]);
  try {
    await alldebridBodies.checkCached('chave-primeira-checagem', [NOVO]);
    await settle();
    assert.deepEqual(api.deleted, [], 'nada de pronto sai antes do inventário existir');
  } finally {
    api.restore();
  }
});

test('com o inventário pronto, o magnet da checagem sai e o do usuário fica', async () => {
  const KEY = 'chave-inventario-ok';
  const DO_USUARIO = 'e'.repeat(40);
  const DA_CHECAGEM = 'f'.repeat(40);
  const api = mockAccountWith([DO_USUARIO], [DO_USUARIO, DA_CHECAGEM]);

  try {
    // Primeira passada: dispara o inventário (e não apaga nada de pronto).
    await alldebridBodies.checkCached(KEY, [DO_USUARIO, DA_CHECAGEM]);
    await settle();
    api.deleted.length = 0;

    // Segunda: o inventário já respondeu.
    const { cached } = await alldebridBodies.checkCached(KEY, [DO_USUARIO, DA_CHECAGEM]);
    await settle();

    assert.equal(cached.has(DO_USUARIO), true, 'ambos continuam sendo reportados como em cache');
    assert.equal(cached.has(DA_CHECAGEM), true);
    // O id 2000 é o do DA_CHECAGEM, criado pela própria checagem no primeiro
    // upload; o DO_USUARIO ficou com o 1000, que o inventário protege.
    assert.deepEqual(api.deleted, [2000], 'só o que a checagem criou é removido');
  } finally {
    api.restore();
  }
});

test('o download do autofetch sobrevive à limpeza mesmo depois de ficar pronto', async () => {
  // O held existe justamente para isso: o torrent foi enfileirado de propósito
  // e apagá-lo jogaria fora o download que o usuário está esperando.
  const KEY = 'chave-autofetch';
  const ACCOUNT_AUTO = accountScope(KEY);
  const AUTO = 'a1'.repeat(20);
  const api = mockAccountWith([], [AUTO]);

  try {
    await alldebridBodies.checkCached(KEY, [AUTO]);
    await settle();
    api.deleted.length = 0;

    held.hold(AUTO, 3600, ACCOUNT_AUTO);
    await alldebridBodies.checkCached(KEY, [AUTO]);
    await settle();
    assert.deepEqual(api.deleted, [], 'hash protegido não é removido nem estando pronto');
  } finally {
    held.release(AUTO, ACCOUNT_AUTO);
    api.restore();
  }
});

test('DEBRID_DROP_READY=false devolve o comportamento antigo', async () => {
  const KEY = 'chave-drop-ready-off';
  const PRONTO = 'b1'.repeat(20);
  const api = mockAccountWith([], [PRONTO]);
  const original = config.debrid.dropReady;

  try {
    config.debrid.dropReady = false;
    await alldebridBodies.checkCached(KEY, [PRONTO]);
    await settle();
    await alldebridBodies.checkCached(KEY, [PRONTO]);
    await settle();
    assert.deepEqual(api.deleted, [], 'com a flag desligada, pronto nunca sai');
  } finally {
    config.debrid.dropReady = original;
    api.restore();
  }
});

// --- Corrida do snapshot (regressão do vazamento) --------------------------
//
// O inventário de referência é um /magnet/status disparado em background junto
// com os uploads da MESMA checagem, e no serviço real ele chega depois deles.
