import test from 'node:test';
import assert from 'node:assert/strict';
import { auditRows, hourlyCap, TTL_MS } from './gate-audit.mjs';

test('zero desliga o executor e só a ausência de configuração usa o padrão', () => {
  assert.equal(hourlyCap('0'), 0);
  assert.equal(hourlyCap(undefined), 4);
  assert.equal(hourlyCap('120'), 120);
});

test('limiar inclusivo e adiamento independem da idade', () => {
  const now = 2_000_000_000_000;
  const key = {site: 'a', url_key: 'x'};
  const [s] = auditRows([{...key, checked_at: now - TTL_MS, next_at: now + 1, tries: 0}],
    [{...key, expiry_streak: 0}], now);
  assert.equal(s.ttlAtRisk, 1);
  assert.equal(s.eligible, 0);
  assert.equal(s.deferred, 1);
  assert.equal(s.zeroTries, 1);
});

test('agrega idade, elegibilidade, streak, falhas categorizadas e integridade sem expor campos privados', () => {
  const now = 2_000_000_000_000;
  const urls = [
    { site: 'alpha', url_key: '/hidden-path', status: 'gate-pending', next_at: 0, checked_at: now - 5 * 86400000, error: 'HTTP 429 private detail' },
    { site: 'alpha', url_key: '/deferred', status: 'gate-pending', next_at: 0, checked_at: now - 35 * 86400000, error: 'timeout' },
    { site: 'alpha', url_key: '/exact-expiry', status: 'gate-pending', next_at: 0, checked_at: now - 40 * 86400000, error: 'resolver: http 502 bludv: portao de anuncio (link expirado)' },
    { site: 'alpha', url_key: '/ambiguous-expiry', status: 'gate-pending', next_at: 0, checked_at: now - 40 * 86400000, error: 'expired private text' },
    { site: 'beta', url_key: '/missing', status: 'gate-pending', next_at: 0, checked_at: 0, error: '' },
  ];
  const gates = [
    { site: 'alpha', url_key: '/hidden-path', expiry_streak: 3, title: 'private title', imdb: 'tt0000001' },
    { site: 'alpha', url_key: '/deferred', expiry_streak: 0 },
    { site: 'alpha', url_key: '/exact-expiry', expiry_streak: 1 },
    { site: 'alpha', url_key: '/ambiguous-expiry', expiry_streak: 0 },
    { site: 'orphan', url_key: '/secret', added_at: now, expiry_streak: 1 },
  ];
  const result = auditRows(urls, gates, now);
  assert.deepEqual(result.map(s => s.site), ['alpha', 'beta', 'orphan']);
  assert.equal(result[0].fresh, 1);
  assert.equal(result[0].ttlAtRisk, 3);
  assert.equal(result[0].eligible, 4, 'idade do TTL não remove item devido');
  assert.equal(result[0].streak['3'], 1);
  assert.equal(result[0].failures.limite, 1);
  assert.equal(result[0].failures.veredito_expirado_exato, 1);
  assert.equal(result[0].failures.outro, 1, 'texto aproximado não conta como veredito terminal');
  assert.equal(result[1].integrity.missingGate, 1);
  assert.equal(result[2].integrity.orphanGate, 1);
  const output = JSON.stringify(result);
  assert.doesNotMatch(output, /hidden-path|private title|tt0000001|private detail/);
  assert.equal(TTL_MS, 31 * 86400000);
});
