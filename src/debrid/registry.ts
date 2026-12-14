import { opts } from '../runtime.js';
import type { DebridAdapter } from '../../types/domain.js';
import config from '../config.js';
import * as log from '../utils/logger.js';
import * as rdOracle from './rd-oracle.js';
import { RustWriteError, wrap as wrapRust, type BridgedAdapter } from './rust-remote.js';

/**
 * Registry de serviços de debrid (metadados apenas).
 *
 * Os corpos HTTP dos adaptadores saíram de `src/` (D1/D2/D3) e vivem só no
 * oráculo de teste (`test/helpers/pipeline-oracle/debrid-bodies/`): em
 * produção, busca, play, conta e live-check passam todos pelo gateway/8710.
 *
 * `accountStatus` nos quatro serviços suportados marca a capacidade na
 * tabela; chamadas sem a ponte `wrapRust` falham fechado com `RustWriteError`.
 */
const unbridgedAccountStatus = (): Promise<never> =>
  Promise.reject(new RustWriteError('debrid rust não leu a conta (sem ponte)'));

const ADAPTERS: DebridAdapter[] = [
  {
    id: 'premiumize',
    label: 'Premiumize',
    short: 'PM',
    cacheCheck: true,
    keyUrl: 'https://www.premiumize.me/account',
    accountStatus: unbridgedAccountStatus,
  },
  {
    id: 'realdebrid',
    label: 'Real-Debrid',
    short: 'RD',
    cacheCheck: false,
    autofetchSource: true,
    keyUrl: 'https://real-debrid.com/apitoken',
    accountStatus: unbridgedAccountStatus,
  },
  {
    id: 'alldebrid',
    label: 'AllDebrid',
    short: 'AD',
    cacheCheck: true,
    abortSafeCacheCheck: false,
    keyUrl: 'https://alldebrid.com/apikeys',
    accountStatus: unbridgedAccountStatus,
  },
  {
    id: 'torbox',
    label: 'TorBox',
    short: 'TB',
    cacheCheck: true,
    enqueueHourlyLimit: 50,
    keyUrl: 'https://torbox.app/settings',
    accountStatus: unbridgedAccountStatus,
  },
  {
    id: 'debridlink',
    label: 'Debrid-Link',
    short: 'DL',
    cacheCheck: false,
    autofetchSource: true,
    keyUrl: 'https://debrid-link.com/webapp/apikey',
  },
];

const BY_ID = new Map(ADAPTERS.map((a) => [a.id, a]));

/** Metadados para a página de configuração — sem nada sensível. */
const SERVICES = ADAPTERS.map(({ id, label, short, cacheCheck, keyUrl }) => ({
  id,
  label,
  // Sigla para onde não cabe o nome inteiro (badge do cabeçalho). O nome
  // completo continua no seletor: sigla sozinha não se explica.
  short,
  cacheCheck,
  keyUrl,
}));

/**
 * Adaptador da requisição corrente, ou null quando o usuário está em P2P puro.
 *
 * Checagem, conta e link SEMPRE passam pela ponte nativa (8710, `rust-remote.ts`):
 * não existe modo TS para escolher. O corpo TS dos adaptadores só é usado pelo
 * oráculo de teste, que monta o adaptador cru por conta própria.
 */
function current(): BridgedAdapter | null {
  const { debridService, debridApiKey } = opts();
  if (!debridService || !debridApiKey) return null;
  let adapter = BY_ID.get(debridService);
  if (!adapter) {
    log.warn(`[debrid] serviço desconhecido: ${debridService}`);
    return null;
  }
  // RD só passa a prometer cacheCheck quando o ledger pode conservar a prova e
  // existe pelo menos uma fonte externa. O clone evita mudar a semântica dos
  // outros serviços nem congelar o kill-switch no carregamento do módulo.
  if (adapter.id === 'realdebrid') {
    // available() exige fonte utilizável COM a credencial efetiva da instalação;
    // sem apiKey (P2P puro) o RD honesto não promete cacheCheck.
    adapter = { ...adapter, cacheCheck: config.debrid.rdLedger.enabled && rdOracle.available(debridApiKey) };
  }
  return wrapRust(adapter);
}

export { ADAPTERS, BY_ID, SERVICES, current };
