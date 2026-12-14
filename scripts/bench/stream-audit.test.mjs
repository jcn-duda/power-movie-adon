import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { analyze, validate, measure, emptyIds, channelDelta, audit } from './stream-audit.mjs';

const item = { type: 'movie', year: 1999 };
const sample = JSON.parse(readFileSync(new URL('titles-100.json', import.meta.url)));
const stream = (char, details, title) => ({ infoHash: char.repeat(40),
  name: '📦 · ' + details + ' · Tracker · 👤 1', title: title + '\n💾 1 GB ⚙️ Fonte' });

test('100 obras distintas nas cinco categorias, S01E01 para séries', () => {
  validate(sample);
  assert.throws(() => validate([...sample.slice(1), sample[1]]));
  assert.throws(() => validate(sample.map(t => ({ ...t, id: t.id.split(':')[0] }))));
  assert.throws(() => validate(sample.map(t => ({ ...t, year: 2025 }))));
});

test('consulta só o loopback, sem conta na busca, e não transforma falha HTTP em lista vazia', async t => {
  const request = t.mock.method(globalThis, 'fetch', async () => new Response('', { status: 503 }));
  const result = await measure(sample[0], null);
  assert.equal(result.error, 'HTTP 503');
  assert.equal(result.count, undefined);
  const [url, opts] = request.mock.calls[0].arguments;
  const target = new URL(url);
  assert.equal(target.origin, 'http://127.0.0.1:7000');
  assert.equal(opts.redirect, 'error');
  const config = JSON.parse(Buffer.from(target.pathname.split('/')[1], 'base64url'));
  assert.deepEqual([config.ds, config.dk, config.ab], ['', '', false]);
});
test('conta hashes únicos, ignora avisos e separa alegação, DUB/DUAL e NAC', () => {
  const a = stream('a', '1080p BluRay BR', 'Filme Dublado (1999)');
  const b = stream('b', '4K DUAL BR', 'Título 1999');
  const c = stream('c', '1080p NAC BR', 'Título 2011');
  const row = analyze(item, [a, { ...a, infoHash: a.infoHash.toUpperCase() }, b, c, {url:'/notice'}],
    new Set([b.infoHash]));
  assert.equal(row.count, 3);
  assert.equal(row.dub, 1);
  assert.equal(row.national, 1);
  assert.equal(row.claimOnly, 1);
  assert.equal(row.hd, 2);
  assert.equal(row.dubUhd, 1);
  assert.equal(row.ready, 1);
  assert.equal(row.duplicates, 1);
  assert.equal(row.notices, 1);
  assert.equal(row.review, 1);
  assert.deepEqual(row.sources.Fonte, { count: 3, dub: 1 });
  assert.doesNotMatch(JSON.stringify(row), /aaaaaa|Título|Filme/);
});
test('inventário indisponível e episódio divergente não viram certeza de cache ou erro', () => {
  const row = analyze({ type:'series' }, [stream('d', '4K', 'S02E04'), stream('e', '4K', 'Pack S02E04')], null);
  assert.equal(row.ready, null);
  assert.equal(row.review, 1);
  assert.throws(() => analyze(item, [{url:'https://example.org/resolve/xyz'}], null), /debrid/);
});

test('resumo preserva denominadores, fontes exclusivas, percentis e erros no Markdown', t => {
  const dir = mkdtempSync(join(tmpdir(), 'adom-audit-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, 'sample.json');
  const rows = sample.map((data, i) => i === 0 ? { ...data, error: 'timeout' } :
    { ...data, ms: i, ...analyze(data, i === 1 ? [] : [stream('a', '1080p DUB', 'Filme')], null) });
  writeFileSync(file, JSON.stringify({ inventory: false, rows, started: 0, finished: 1 }));
  const script = fileURLToPath(new URL('audit-summary.mjs', import.meta.url));
  const result = JSON.parse(execFileSync(process.execPath, [script, file, '--markdown']));
  assert.equal(result.total.valid, 99);
  assert.equal(result.total.withStreams, 98);
  assert.equal(result.total.p50ms, 50);
  assert.equal(result.total.p95ms, 95);
  assert.equal(result.total.ready, null);
  assert.equal(result.sources[0].exclusive, 98);
  assert.equal(result.empty.length, 1);
  assert.equal(result.errors.length, 1);
  assert.match(readFileSync(file + '.md', 'utf8'), /timeout/);
  assert.deepEqual(emptyIds({ rows }), [sample[1].id]);
  const retry = join(dir, 'retry.json');
  writeFileSync(retry, JSON.stringify({ started: 2, rows: [{ ...rows[1], count: 1 }] }));
  const repeated = JSON.parse(execFileSync(process.execPath, [script, file, '--markdown', retry]));
  assert.equal(repeated.total.withStreams, 98);
  assert.deepEqual(repeated.retry, { total: 1, recovered: 1, empty: 0, errors: 0 });
  assert.match(readFileSync(file + '.md', 'utf8'), /1 de 1 retornaram/);
});

test('fontes com grafias equivalentes contam uma obra e preservam os dois resultados', t => {
  const dir = mkdtempSync(join(tmpdir(), 'adom-sources-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, 'data.json');
  const rows = sample.map(data => ({ ...data, ms: 12, ...analyze(data, [], null) }));
  rows[0].count = 2;
  rows[0].sources = { 'Fonte X': { count: 1, dub: 0 }, 'fonte-x': { count: 1, dub: 0 } };
  writeFileSync(file, JSON.stringify({ inventory: false, rows }));
  const script = fileURLToPath(new URL('audit-summary.mjs', import.meta.url));
  const result = JSON.parse(execFileSync(process.execPath, [script, file]));
  assert.deepEqual(result.sources, [{ name: 'Fonte X', titles: 1, streams: 2, dub: 0, exclusive: 1 }]);
});

test('Chupim mede diferenças, preserva a fila e ignora campos privados e resets', () => {
  const before = { pending: 2, deferred: 5, retried: 3, rejected: 1, downloadsAccepted: 7 };
  const after = { ...before, pending: 1, retried: 4, downloadsAccepted: 9, private: 'omit' };
  assert.deepEqual(channelDelta(before, after), {
    deferred: 0, retried: 1, rejected: 0, downloadsAccepted: 2, pendingBefore: 2, pendingAfter: 1,
  });
  assert.equal(channelDelta(after, before), null);
  assert.equal(channelDelta(null, after), null);
  assert.equal(channelDelta(before, {}), null);
});

test('admin fica no loopback, sem segredo nem retorno bruto no relatório', async t => {
  const old = process.env;
  process.env = { ...old, STREAM_STORE_ADMIN_TOKEN: 'teste-privado', DEBRID_SERVICE: '' };
  t.after(() => { process.env = old; });
  const calls = [];
  t.mock.method(globalThis, 'fetch', async (url, opts) => {
    calls.push({ url, opts });
    return Response.json({ status: { phase: 'active', channel: {
      deferred: 0, retried: 0, rejected: 0, downloadsAccepted: calls.length,
      pending: 0, extra: 'dado-privado',
    } } });
  });
  const report = await audit(sample, []);
  assert.equal(calls.length, 2);
  for (const { url, opts } of calls) {
    assert.equal(url, 'http://127.0.0.1:8711/autofetch');
    assert.equal(opts.redirect, 'error');
    assert.equal(opts.headers['X-Indexer-Test-Token'], 'teste-privado');
  }
  assert.equal(report.channel.downloadsAccepted, 1);
  assert.doesNotMatch(JSON.stringify(report), /privado/);
});
