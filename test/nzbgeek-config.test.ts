import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

test('runtime defaults injeta nzbgeek apenas quando habilitado com chave e fora de demo', async () => {
  const { default: cfg } = await import('../src/config.js');
  const { defaults } = await import('../src/runtime.js');
  const prevEnabled = cfg.nzbgeek.enabled;
  const prevKey = cfg.nzbgeek.apiKey;
  const prevProvider = cfg.provider;
  try {
    cfg.nzbgeek.enabled = true;
    cfg.nzbgeek.apiKey = 'secret-nzb-key';
    cfg.provider = 'jackett';
    const d = defaults();
    assert.ok(d.providers.includes('nzbgeek'));
    assert.ok(d.providers.includes('jackett'));

    cfg.provider = 'demo';
    assert.deepEqual(defaults().providers, ['demo']);
  } finally {
    cfg.nzbgeek.enabled = prevEnabled;
    cfg.nzbgeek.apiKey = prevKey;
    cfg.provider = prevProvider;
  }
});

test('cache-keys e cache-quotas registram navail, nzbdl e nzbf', async () => {
  const { NAMESPACE_VERSIONS } = await import('../src/utils/cache-keys.js');
  const { QUOTAS } = await import('../src/utils/cache-quotas.js');
  for (const ns of ['navail', 'nzbdl', 'nzbf'] as const) {
    assert.equal((NAMESPACE_VERSIONS as Record<string, string>)[ns], 'v1');
    assert.ok(QUOTAS[ns] > 0);
  }
});

test('configure.html expoe nzbgeekToggle e providerChoice exige TorBox ou Premiumize', async () => {
  const html = readFileSync(path.join(ROOT, 'src', 'public', 'configure.html'), 'utf8');
  assert.ok(html.includes('id="nzbgeekToggle"'));
  const statePath = '../src/client/configure/state.js';
  const viewPath = '../src/client/configure/view.js';
  const { state, resetConfigureState } = await import(statePath);
  const { providerChoice } = await import(viewPath);
  resetConfigureState();
  state.providerBase = ['jackett'];
  state.nzbgeekOn = true;

  state.el = { debridService: { value: 'alldebrid' } };
  assert.equal(providerChoice(), 'jackett');

  state.el = { debridService: { value: 'torbox' } };
  assert.equal(providerChoice(), 'jackett,nzbgeek');

  state.el = { debridService: { value: 'premiumize' } };
  assert.equal(providerChoice(), 'jackett,nzbgeek');
});
