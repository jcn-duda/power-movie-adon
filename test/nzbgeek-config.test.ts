import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

test('runtime defaults NÃO injeta nzbgeek: o Usenet nasce desligado mesmo habilitado com chave', async () => {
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
    assert.equal(d.providers.includes('nzbgeek'), false);
    assert.ok(d.providers.includes('jackett'));

    cfg.provider = 'demo';
    assert.deepEqual(defaults().providers, ['demo']);
  } finally {
    cfg.nzbgeek.enabled = prevEnabled;
    cfg.nzbgeek.apiKey = prevKey;
    cfg.provider = prevProvider;
  }
});

test('nzbdl é do gateway: versionado, Rust-owned e fora do L1 do Node', async () => {
  const { NAMESPACE_VERSIONS, RUST_OWNED, isForeignKey, prefix } = await import('../src/utils/cache-keys.js');
  const { QUOTAS } = await import('../src/utils/cache-quotas.js');
  const versions = NAMESPACE_VERSIONS as Record<string, string>;
  assert.equal(versions.nzbdl, 'v1');
  assert.ok((RUST_OWNED as readonly string[]).includes('nzbdl'));
  assert.equal(isForeignKey(`${prefix('nzbdl')}premiumize:0123456789abcdef:${'a'.repeat(32)}`), true);
  // Sem leitor nem escritor: navail (não há cache de NZB no serviço) e nzbf
  // (memória do processo) não existem como namespace.
  for (const ns of ['navail', 'nzbf']) {
    assert.equal(versions[ns], undefined);
    assert.equal(QUOTAS[ns], undefined);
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
