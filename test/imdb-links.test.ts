import { test } from 'node:test';
import assert from 'node:assert/strict';
import express from 'express';
import type { AddressInfo } from 'node:net';
import { makeImdbLinkStore, type ImdbLink } from '../src/utils/imdb-links.js';
import { makeImdbLinkHandler } from '../src/routes/imdb-link.js';
import { makeImdbLinkActions } from '../src/routes/dashboard-actions-imdb-links.js';
import { ImdbLinksCard } from '../src/client/painel/view-imdb-links.js';
import { vnodeText } from './helpers/vnode-text.js';

// Links fixos do addon IMDb: criar e cancelar no painel, conferir pela rota.

function memoryStore() {
  let saved: string | null = null;
  let writable = true;
  const store = makeImdbLinkStore({
    read: () => (saved ? JSON.parse(saved) : null),
    write: (links: ImdbLink[]) => {
      if (writable) saved = JSON.stringify(links);
      return writable;
    },
  });
  return { store, block: () => { writable = false; } };
}

function call(actions: any, name: string, body: object) {
  const out = { status: 200, json: null as any };
  const res: any = { status(code: number) { out.status = code; return res; }, json(data: any) { out.json = data; return res; } };
  actions[name]({ services: { metrics: { count() {} } }, req: { body }, res, action: name });
  return out;
}

test('painel cria e cancela; a rota acompanha na hora', async () => {
  const { store } = memoryStore();
  const actions = makeImdbLinkActions(store);
  const app = express();
  app.get('/imdb-link/:token', makeImdbLinkHandler(store));
  const server = app.listen(0);
  await new Promise((resolve) => server.once('listening', resolve));
  const status = async (token: string) =>
    (await fetch(`http://127.0.0.1:${(server.address() as AddressInfo).port}/imdb-link/${token}`)).status;
  try {
    const [first] = call(actions, 'imdbLinkCreate', { name: ' Família ' }).json.links;
    const [, second] = call(actions, 'imdbLinkCreate', { name: 'Amigos' }).json.links;
    assert.equal(first.name, 'Família');
    assert.match(first.url, /^https:\/\/imdb\.powermovie\.net\/[0-9a-f]{48}\/manifest\.json$/);
    assert.notEqual(first.token, second.token);
    assert.equal(await status(first.token), 204);
    assert.equal(await status('f'.repeat(48)), 404);
    assert.equal(await status('curto'), 404);

    assert.deepEqual(call(actions, 'imdbLinkDelete', { token: first.token }).json.links, [second]);
    assert.equal(await status(first.token), 404);
    assert.equal(await status(second.token), 204, 'cancelar um não mexe nos outros');
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
});

test('nome vazio, link desconhecido e falha de gravação são recusados', () => {
  const { store, block } = memoryStore();
  const actions = makeImdbLinkActions(store);
  assert.equal(call(actions, 'imdbLinkCreate', { name: ' ' }).status, 400);
  assert.equal(call(actions, 'imdbLinkDelete', { token: 'x' }).status, 400);
  const [link] = call(actions, 'imdbLinkCreate', { name: 'A' }).json.links;
  block();
  assert.equal(call(actions, 'imdbLinkDelete', { token: link.token }).status, 400);
  assert.equal(store.has(link.token), true);
});

test('cartão mostra o link, copiar e desativar', () => {
  const text = vnodeText(ImdbLinksCard({
    links: [{ token: 't', name: 'Família', url: 'https://imdb.powermovie.net/t/manifest.json' }],
    pending: false, name: '', copied: 't', onName() {}, onCreate() {}, onCopy() {}, onCancel() {},
  }));
  assert.match(text, /Família/);
  assert.match(text, /Copiado/);
  assert.match(text, /Desativar link/);
});
