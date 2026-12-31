import { test } from 'node:test';
import assert from 'node:assert/strict';
import express from 'express';
import type { AddressInfo } from 'node:net';
import { makePackStore, MAX_ADDONS, type AddonPack } from '../src/utils/addon-packs.js';
import { probeManifest } from '../src/utils/addon-manifest-probe.js';
import { makeAddonPackHandlers } from '../src/routes/addon-pack.js';
import { makePackActions } from '../src/routes/dashboard-actions-packs.js';
import { makeTvCodeHandlers } from '../src/routes/tv-code.js';
import { PackCard, formatCode, hasEmbeddedConfig } from '../src/client/painel/view-pacotes.js';
import { TAB_IDS } from '../src/client/painel/app.js';
import { vnodeText } from './helpers/vnode-text.js';

// Pacotes da "Instalação fácil" do app: montagem no painel e leitura pública.

const A = 'https://a.example/manifest.json';
const B = 'https://b.example/eyJ4IjoxfQ/manifest.json';

function memoryStore(codes = ['4829135', '4829135', '7000001']) {
  let saved: string | null = null;
  let writable = true;
  const store = makePackStore({
    read: () => (saved ? JSON.parse(saved) : null),
    write: (packs: AddonPack[]) => {
      if (writable) saved = JSON.stringify(packs);
      return writable;
    },
    nextCode: () => codes.shift() || '9999999',
    now: () => 1,
  });
  return { store, block: () => { writable = false; } };
}

function call(actions: ReturnType<typeof makePackActions>, name: keyof ReturnType<typeof makePackActions>, body: object) {
  const out = { status: 200, json: null as any };
  const res: any = { status(code: number) { out.status = code; return res; }, json(data: any) { out.json = data; return res; } };
  const deps: any = {
    services: { metrics: { count() {} } },
    req: { body, get: () => 'powermovie.net' },
    res,
    action: name,
  };
  return Promise.resolve(actions[name](deps)).then(() => out);
}

test('store: cria, grava, não repete código nem addon e respeita o teto', () => {
  const { store } = memoryStore();
  const first = store.create('  Pacote   da família ');
  assert.ok(first.ok);
  assert.equal(first.pack.name, 'Pacote da família');
  const second = store.create('Outro');
  assert.ok(second.ok && second.pack.code === '7000001', 'código repetido é sorteado de novo');
  assert.equal(store.create('   ').ok, false);

  assert.ok(store.addAddon('4829135', { url: A, name: 'A', adult: false }).ok);
  assert.equal(store.addAddon('4829135', { url: A, name: 'A', adult: false }).ok, false);
  for (let i = 1; i < MAX_ADDONS; i++) store.addAddon('4829135', { url: `https://x${i}.example/manifest.json`, name: 'x', adult: null });
  assert.equal(store.addAddon('4829135', { url: B, name: 'B', adult: false }).ok, false);
  assert.ok(store.removeAddon('4829135', A).ok);
  assert.equal(store.find('4829135')?.addons.length, MAX_ADDONS - 1);
  assert.equal(store.remove('4829135'), true);
  assert.equal(store.find('4829135'), undefined);
  assert.equal(store.list().length, 1);
});

test('store: falha de gravação não é anunciada como sucesso', () => {
  const { store, block } = memoryStore();
  store.create('Pacote');
  block();
  assert.equal(store.addAddon('4829135', { url: A, name: 'A', adult: false }).ok, false);
  assert.equal(store.remove('4829135'), false);
});

test('ações: adiciona com o nome do manifest, avisa quando não confere e recusa link ruim', async () => {
  const { store } = memoryStore();
  store.create('Pacote');
  const actions = makePackActions({
    store,
    probe: async (url) => {
      if (url === A) return { ok: true, name: 'Addon A', adult: true };
      return { ok: false, reason: url === B ? 'unreachable' : 'invalid' };
    },
  });
  const ok = await call(actions, 'packAddonAdd', { code: '4829135', url: A.replace('https', 'stremio') });
  assert.equal(ok.json.unchecked, false);
  assert.deepEqual(ok.json.packs[0].addons[0], { url: A, name: 'Addon A', adult: true });

  const blind = await call(actions, 'packAddonAdd', { code: '4829135', url: B });
  assert.equal(blind.json.unchecked, true);
  assert.equal(blind.json.packs[0].addons[1].name, 'b.example');

  for (const url of ['http://a.example/manifest.json', 'https://a.example/', 'lixo', 'https://127.0.0.1/manifest.json', 'https://c.example/manifest.json']) {
    assert.equal((await call(actions, 'packAddonAdd', { code: '4829135', url })).status, 400, url);
  }
  assert.equal((await call(actions, 'packAddonAdd', { code: '0000000', url: A })).status, 400);
  const renewed = await call(actions, 'packRenew', { code: '4829135' });
  assert.equal(renewed.json.code, '7000001', 'código em uso é sorteado de novo');
  assert.equal(renewed.json.packs[0].addons.length, 2, 'a lista continua');
  assert.equal(store.find('4829135'), undefined, 'o código antigo para de funcionar');
  assert.equal((await call(actions, 'packRenew', { code: '4829135' })).status, 400);
  assert.equal((await call(actions, 'packDelete', { code: '7000001' })).json.packs.length, 0);
});

test('conferência do manifest: redireciona com guarda, HTML não reprova, JSON alheio reprova', async () => {
  const respond = (map: Record<string, () => Response>) =>
    (async (url: any) => map[String(url)]()) as unknown as typeof fetch;
  const json = (body: unknown) => () => new Response(JSON.stringify(body));
  const isSafe = (url: string) => !url.includes('127.0.0.1');
  const manifest = { id: 'x', name: 'X', behaviorHints: { adult: true } };

  assert.deepEqual(
    await probeManifest(A, { isSafe, fetchImpl: respond({ [A]: () => new Response(null, { status: 302, headers: { location: B } }), [B]: json(manifest) }) }),
    { ok: true, name: 'X', adult: true },
  );
  const inward = respond({ [A]: () => new Response(null, { status: 302, headers: { location: 'http://127.0.0.1/' } }) });
  assert.deepEqual(await probeManifest(A, { isSafe, fetchImpl: inward }), { ok: false, reason: 'unreachable' });
  assert.deepEqual(await probeManifest(A, { isSafe, fetchImpl: respond({ [A]: () => new Response('<html>') }) }), { ok: false, reason: 'unreachable' });
  assert.deepEqual(await probeManifest(A, { isSafe, fetchImpl: respond({ [A]: json({ oi: 1 }) }) }), { ok: false, reason: 'invalid' });
});

test('rotas: o app lê o pacote várias vezes; vazio, inexistente e teto têm motivo', async () => {
  const { store } = memoryStore();
  store.create('Pacote');
  store.create('Vazio');
  store.addAddon('4829135', { url: A, name: 'A', adult: null });
  const app = express();
  app.get('/addon-pack/:code', makeAddonPackHandlers({ store, perIp: 5 }).lookup);
  app.get('/tv-code/:code', makeTvCodeHandlers({ isPack: (code) => Boolean(store.find(code)) }).lookup);
  const server = app.listen(0);
  await new Promise((resolve) => server.once('listening', resolve));
  const get = async (path: string) => {
    const res = await fetch(`http://127.0.0.1:${(server.address() as AddressInfo).port}${path}`);
    return { status: res.status, json: (await res.json()) as any };
  };
  try {
    for (let i = 0; i < 3; i++) {
      assert.deepEqual((await get('/addon-pack/4829135')).json, { name: 'Pacote', addons: [{ name: 'A', url: A, adult: false }] });
    }
    assert.equal((await get('/addon-pack/7000001')).status, 409);
    assert.equal((await get('/addon-pack/1111111')).status, 404);
    assert.equal((await get('/addon-pack/4829135')).status, 429);
    const wrong = await get('/tv-code/4829135');
    assert.equal(wrong.status, 409);
    assert.match(wrong.json.error, /Instalação fácil/);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test('painel: aba, código legível e aviso de link com configuração', () => {
  assert.ok((TAB_IDS as readonly string[]).includes('pacotes'));
  assert.equal(formatCode('4829135'), '482 9135');
  assert.equal(hasEmbeddedConfig(A), false);
  assert.equal(hasEmbeddedConfig('https://a.example/power-movie/open-movies/manifest.json'), false);
  assert.equal(hasEmbeddedConfig('https://a.example/sort=size%7Crealdebrid=X/manifest.json'), true);
  assert.equal(hasEmbeddedConfig(B), true);
  const card = (url: string) => vnodeText(PackCard({
    pack: { code: '4829135', name: 'Pacote', addons: [{ url, name: 'X', adult: true }] },
    pending: false, url: '', onUrl() {}, onAdd() {}, onRemove() {}, onRenew() {}, onDelete() {},
  }));
  assert.match(card(A), /482 9135/);
  assert.match(card(A), /\+18/);
  assert.match(card(A), /Mudar código/);
  assert.doesNotMatch(card(A), /usarão a sua/);
  assert.match(card(B), /usarão a sua/);
});
