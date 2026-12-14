// Anti-reenchimento da conta AllDebrid (Fase 8, item 8.14).
//
// A checagem de cache da AllDebrid É um /magnet/upload. A limpeza intencional
// (varredura de não-dublados, catálogo/painel) apaga um gringo e, 15 minutos
// depois, a busca seguinte re-sobe o MESMO hash só de perguntar se ele está em cache —
// a limpeza vira esteira eterna (o davail positivo dura 900s; o interesse de
// busca dura dias). O registro durável "apagado de propósito, não re-subir"
// fecha isso SEM tocar o ⚡: ele não é davail=1, não mente quando a AllDebrid
// recicla inativos, e cobre até o gringo que nunca esteve em cache.
//
// O que o marcador NÃO é, de propósito:
//   - filtro de stream: ele tira o hash do UPLOAD (checagem e enqueue), nunca
//     do play explícito — escolha do usuário vence o marcador;
//   - condenação: expira em dias (ALLDEBRID_REUPLOAD_BLOCK_TTL_MS) e tem
//     expurgo (`scripts/clean-undubbed.js --unblock <hash>`);
//   - blindagem de acervo invertida: `brOriginMark` (8.4) NUNCA grava — se o
//     nome denuncia origem BR, o hash segue re-subível, pois um falso positivo
//     aqui esconderia para sempre o acervo que a limpeza errou ao apagar.
//
// Namespace `adrm:v1:<accountScope>:<hash>` (sem adapter na chave de propósito:
// só o AllDebrid marca, e leitura de outra conta não encontra registro).
//
// DONO ÚNICO (T2-L7): a marca mora no KV do núcleo (`NativeKv` sobre a tabela
// `cache` do mesmo `data/cache.db`), escrito por `kvSet`. O gateway lê a mesma
// linha por `DurablePeek` no INSTANTE do `/magnet/upload` — o `cache.set`
// anterior só despejava no SQLite no próximo `setImmediate`, e a marca
// recém-gravada podia não barrar o upload. A leitura é `kvPeek` (sonda
// síncrona, sem promover LRU nem contar hit/miss): o prazo da busca não pode
// pagar nada por esta consulta.
import config from '../../../src/config.js';
import { prefix } from '../../../src/utils/cache-keys.js';
import { kvForget, kvPeek, kvSet } from '../../../src/utils/native-kv.js';
import * as metrics from '../../../src/utils/metrics.js';
import { assertSafeTestDb } from '../db-guard.js';
import { brOriginMark } from './br-origin.js';
import { forget as inventoryMemoForget } from './inventory-memo.js';
import { id as adapterId } from './debrid-bodies/alldebrid-api.js';

assertSafeTestDb('alldebrid-reupload');

const adrmPrefix = prefix('adrm');

interface ReuploadBlock {
  at: number;
  /** Nome da release apagada, truncado — só diagnóstico do operador. */
  name?: string;
}

function key(account: string, hash: string) {
  return `${adrmPrefix}${String(account || '')}:${String(hash || '').toLowerCase()}`;
}

/** Kill-switch E TTL: qualquer um zerado desliga gravação e leitura. */
function enabled(): boolean {
  return config.debrid.reuploadBlock && config.debrid.alldebridReuploadBlockTtlMs > 0;
}

/**
 * O hash está bloqueado para re-upload NESTA conta? Leitura limpa (peek do KV
 * nativo): nunca rede, nunca efeito no cache. Adaptador não-AllDebrid não tem
 * quem marque, então a resposta é sempre false lá — a consulta é um peek.
 */
function reuploadBlocked(account: string, hash: string): boolean {
  if (!enabled() || !account) return false;
  const h = String(hash || '').toLowerCase();
  if (!h) return false;
  return kvPeek(key(account, h)) != null;
}

/**
 * Marca o hash como "apagado de propósito, não re-subir". Os chamadores do TS
 * são os pontos de deleção INTENCIONAL (catálogo/painel); as quatro varreduras
 * (mortos, não-dublados, reconcile e represados) são NATIVAS e gravam o mesmo
 * registro pelo `DurablePeek` do gateway. Só o hash que saiu de verdade da
 * conta — falha de delete não marca (o magnet continua lá, e o marcador o
 * esconderia da checagem à toa).
 * Idempotente: remarcar renova o TTL. Devolve true quando o registro foi
 * gravado — false nos no-ops (kill-switch, hash vazio) e na blindagem de
 * origem BR.
 *
 * Com `apiKey` presente (os chamadores PRODUTIVOS passam; os antigos de teste
 * podem omitir), a gravação bem-sucedida INVALIDA o hash no memo dinv: a
 * conta acabou de perder o magnet, e um memo stale com o hash "pronto"
 * destravaria a marca na busca seguinte (o H1 — a prova do inventário só é
 * válida enquanto o hash está de fato lá). Falha da marca (blindagem BR,
 * kill-switch) NÃO invalida: nada saiu de propósito.
 */
function markReuploadBlocked(account: string, hash: string, filename?: string, apiKey?: string): boolean {
  if (!enabled() || !account) return false;
  const h = String(hash || '').toLowerCase();
  if (!h) return false;
  // Blindagem 8.4 no caminho de escrita: origem BR no nome NUNCA marca. O
  // erro certo aqui é ABSOLVER (o pior caso é o lixo ser re-subido e a
  // limpeza pegá-lo de novo de lá a alguns dias) — nunca condenar um hash BR.
  if (brOriginMark(filename)) {
    metrics.count('debrid.reupload.skippedBr');
    return false;
  }
  const registro: ReuploadBlock = { at: Date.now() };
  const nome = String(filename || '').trim();
  if (nome) registro.name = nome.slice(0, 160);
  const gravado = kvSet(key(account, h), registro, Math.floor(config.debrid.alldebridReuploadBlockTtlMs / 1000));
  // Memo dinv não pode sobreviver à deleção: hash "pronto" no memo com o
  // magnet já fora da conta é a prova falsa que o H1 fecha aqui mesmo. Vale
  // mesmo se a marca não entrou — o magnet saiu de qualquer jeito.
  if (apiKey) inventoryMemoForget(adapterId, apiKey, h);
  if (!gravado) {
    // Núcleo ausente/falha de disco: sem a linha, a próxima checagem re-sobe o
    // hash. Contar `marked` aqui mentiria no painel.
    metrics.count('debrid.reupload.markFailed');
    return false;
  }
  metrics.count('debrid.reupload.marked');
  return true;
}

/** Expurgo do marcador (script operacional e testes). Idempotente, sem erro. */
function forgetReuploadBlock(account: string, hash: string): void {
  if (!account) return;
  const h = String(hash || '').toLowerCase();
  if (!h) return;
  kvForget(key(account, h));
}

export {
  reuploadBlocked,
  markReuploadBlocked,
  forgetReuploadBlock,
};
