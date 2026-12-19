import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { indexerList, list, renameIndexerId, renameIndexerIds, RETIRED_INDEXERS } from '../src/config/helpers.js';
import * as runtime from '../src/runtime.js';

// Normalização de ids de indexer APOSENTADOS.
//
// O id vive no .env de cada ambiente (local e VPS) e o volume do Jackett não
// expõe mais o antigo: sem normalizar na leitura, cada deploy exigiria editar o
// .env na mão e o id morto voltaria ao catálogo como OFFLINE permanente. O
// teste amarra as duas metades: o helper puro e o uso dele em TODAS as listas
// de indexer de src/config/jackett.ts (uma lista esquecida é um vazamento
// silencioso do id velho).
const here = path.dirname(fileURLToPath(import.meta.url));
const root = fs.existsSync(path.join(here, '..', 'src', 'config', 'jackett.ts'))
  ? path.join(here, '..')
  : path.join(here, '..', '..');
const jackettSrc = fs.readFileSync(path.join(root, 'src', 'config', 'jackett.ts'), 'utf8');
// O Rust decide a lista EFETIVA da busca (desde o F4.4) e o TS ainda serve o
// `/configure` e as listas do env: os dois precisam mandar o MESMO id ao
// Jackett. O mapa é lido do arquivo do núcleo para amarrar os dois lados.
const retiredSrc = fs.readFileSync(
  path.join(root, 'rust', 'crates', 'adom-core', 'src', 'retired_indexers.rs'),
  'utf8',
);

const { normalize } = runtime;

/** Mapa de renames do Rust lido do fonte: `("velho", "novo")`. */
function mapaRust(): Record<string, string> {
  const out: Record<string, string> = {};
  const re = /\(\s*"([a-z0-9_-]+)"\s*,\s*"([a-z0-9_-]+)"\s*\)/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(retiredSrc)) !== null) out[m[1]] = m[2];
  return out;
}

describe('config: ids de indexer aposentados', () => {
  test('renomeia o id aposentado do Apache para o card local', () => {
    assert.deepEqual(indexerList('apachetorrent'), ['apachetorrent-cardigann']);
    assert.deepEqual(
      indexerList('apachetorrent,eztv,1337x'),
      ['apachetorrent-cardigann', 'eztv', '1337x'],
      'a ordem do operador é preservada; só o id aposentado muda',
    );
  });

  test('renomeia o id aposentado do TorrentGalaxy para o card local', () => {
    assert.deepEqual(indexerList('torrentgalaxyclone'), ['torrentgalaxy-cardigann']);
    assert.equal(renameIndexerId('torrentgalaxyclone'), 'torrentgalaxy-cardigann');
    assert.deepEqual(
      renameIndexerIds(['torrentgalaxyclone', 'eztv']),
      ['torrentgalaxy-cardigann', 'eztv'],
    );
  });

  test('deduplica quando o .env cita o velho E o novo', () => {
    // Sem isso o addon consultaria o mesmo indexer duas vezes por busca.
    assert.deepEqual(
      indexerList('apachetorrent,apachetorrent-cardigann'),
      ['apachetorrent-cardigann'],
    );
    assert.deepEqual(
      indexerList('apachetorrent-cardigann,eztv,apachetorrent'),
      ['apachetorrent-cardigann', 'eztv'],
    );
  });

  test('id não aposentado passa intacto', () => {
    // hdrtorrent está estacionado, mas NÃO é rename: se o operador escrever o
    // id (religando a fonte), sumir com a escolha dele em silêncio seria pior
    // do que deixar o indexer falhar visivelmente.
    assert.deepEqual(indexerList('hdrtorrent'), ['hdrtorrent']);
    assert.ok(!('hdrtorrent' in RETIRED_INDEXERS), 'hdrtorrent não pode virar rename');
  });

  test('mantém o contrato de list() para entrada vazia e espaços', () => {
    assert.deepEqual(indexerList(undefined), []);
    assert.deepEqual(indexerList(''), []);
    assert.deepEqual(indexerList('   '), []);
    assert.deepEqual(indexerList(' eztv , , 1337x '), ['eztv', '1337x']);
    // Mesma normalização de borda do helper original.
    assert.deepEqual(list(' eztv , , 1337x '), ['eztv', '1337x']);
  });

  test('o mapa é congelado: ninguém reescreve o rename em runtime', () => {
    assert.throws(
      () => {
        (RETIRED_INDEXERS as any).eztv = 'qualquer-coisa';
      },
      /read only|not extensible|Cannot add/i,
    );
  });

  test('TODAS as listas de indexer de jackett.ts passam pelo normalizador', () => {
    const keys = [
      'indexers',
      'resolveDownloadIndexers',
      'ptBrIndexers',
      'bareTitleIndexers',
      'slowIndexers',
      'indexOnlyIndexers',
      'liveExemptIndexers',
    ];
    for (const key of keys) {
      const re = new RegExp(`^\\s*${key}: indexerList\\(`, 'm');
      assert.match(jackettSrc, re, `${key} precisa usar indexerList, não list`);
    }
    // Nenhuma lista de indexer pode ter ficado para trás no `list(` cru.
    const plain = jackettSrc.match(/^\s*\w*[Ii]ndexers: list\(/gm);
    assert.equal(plain, null, `lista de indexer sem normalização: ${plain?.join(', ')}`);
  });

  // ── o `ji` selado na URL de quem JÁ INSTALOU ──────────────────────────────
  //
  // O `ji` é a lista que a busca consulta. Quem instalou antes do
  // aposentadoria tem o id VELHO gravado no link e o card velho é ESTACIONADO
  // (some do catálogo do Jackett): sem o rename, a instalação continua
  // consultando um id morto e o indexer simplesmente desaparece.

  test('o ji da URL vira o card substituto', () => {
    assert.deepEqual(normalize({ ji: 'torrentgalaxyclone' }).jackettIndexers, [
      'torrentgalaxy-cardigann',
    ]);
    assert.deepEqual(
      normalize({ ji: 'torrentgalaxyclone,torrentgalaxy-cardigann,eztv' }).jackettIndexers,
      ['torrentgalaxy-cardigann', 'eztv'],
      'o id velho e o novo não viram duas consultas ao mesmo card',
    );
  });

  test('prioridade e limite por indexer seguem o id renomeado', () => {
    // O `ip` e o `jl` guardam o MESMO id do `ji`: sem o rename neles, a
    // prioridade e o limite que o usuário fixou sumiriam junto com o indexer.
    assert.deepEqual(normalize({ ip: 'torrentgalaxyclone' }).indexerPriority, [
      'torrentgalaxy-cardigann',
    ]);
    assert.deepEqual(normalize({ jl: 'torrentgalaxyclone:5' }).indexerLimits, {
      'torrentgalaxy-cardigann': 5,
    });
  });

  test('o mapa do Rust é o MESMO mapa do TS', () => {
    // Divergir entre os dois lados faria o TS mandar um id ao Jackett e o Rust
    // outro — o indexer sumiria da busca sem erro visível.
    assert.deepEqual(mapaRust(), { ...RETIRED_INDEXERS });
  });
});

// ── knobs do Jackett sem leitor no Node (consumidos só pelo Rust) ────────────
//
// `indexOnlyIndexers` e `liveExemptIndexers` não têm leitor de runtime no TS
// desde o corte do `/stream`: quem decide é o Rust, que lê a MESMA env
// (`JACKETT_INDEX_ONLY_INDEXERS` / `JACKETT_LIVE_EXEMPT_INDEXERS`). Estes dois
// testes amarram o que uma limpeza futura quebraria em silêncio: o default que
// o operador vê e o operador do `||`/`??` que cada lista aceita.
describe('config: listas de indexer lidas só pelo Rust', () => {
  /** Default literal da env de uma lista do `jackett.ts`: `env <op> 'valor'`. */
  function envDefault(key: string): { envName: string; op: string; value: string } {
    const re = new RegExp(
      `^\\s*${key}: indexerList\\(\\s*process\\.env\\.([A-Z_]+)\\s*(\\|\\||\\?\\?)\\s*'([^']*)'`,
      'm',
    );
    const m = jackettSrc.match(re);
    assert.ok(m, `${key} precisa ler uma env com default literal`);
    return { envName: m[1], op: m[2], value: m[3] };
  }

  const rustSource = (rel: string) => fs.readFileSync(path.join(root, rel), 'utf8');

  test('o default do index-only é o MESMO nos três leitores do Rust', () => {
    const list = envDefault('indexOnlyIndexers');
    // `||` e não `??`: vazio volta ao default (não é kill-switch desta lista).
    assert.equal(list.op, '||', 'index-only: vazio não pode zerar a lista');
    assert.equal(
      list.value,
      'redetorrent-cardigann,apachetorrent-cardigann,hdrtorrent-cardigann,magnetdownload,1337x,kickasstorrents-ws,kickasstorrents-to,limetorrents',
    );
    for (const rel of [
      'rust/crates/adom-search/src/orchestrator/jackett_collector_env.rs',
      'rust/crates/adom-server/src/stream_config.rs',
      'rust/crates/adom-server/src/harvest/drain_shape.rs',
    ]) {
      assert.ok(
        rustSource(rel).includes(list.value),
        `${rel} precisa do MESMO default de ${list.envName}`,
      );
    }
  });

  test('o default do live-exempt é o MESMO nos dois leitores do Rust', () => {
    const list = envDefault('liveExemptIndexers');
    // `??` e não `||`: vazio é kill-switch TOTAL (documentado no campo).
    assert.equal(list.op, '??', 'live-exempt: vazio precisa zerar a lista');
    assert.equal(list.value, 'apachetorrent-cardigann');
    for (const rel of [
      'rust/crates/adom-search/src/orchestrator/jackett_collector_env.rs',
      'rust/crates/adom-server/src/harvest/drain_shape.rs',
    ]) {
      assert.ok(
        rustSource(rel).includes(list.value),
        `${rel} precisa do MESMO default de ${list.envName}`,
      );
    }
  });
});
