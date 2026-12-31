// Pacotes de addons da "Instalação fácil" do app Power Movie: o operador monta
// a lista no painel e entrega um código de 7 dígitos; o app mostra a lista e
// instala tudo de uma vez.
//
// Diferente do /tv-code (30 min, 2 usos, só memória), o pacote é para muita
// gente e vale até o operador apagar: por isso vai para o SQLite pela mesma
// ponte dos outros `cfg:v1:*` do painel. A lista é PÚBLICA para quem tem o
// código — link com chave de debrid dentro dela é chave compartilhada.
import { randomInt } from 'node:crypto';
import { kvPeek, kvSet } from './native-kv.js';
import { prefix } from './cache-keys.js';

const PACKS_KEY = `${prefix('cfg')}addonPacks`;
const MAX_PACKS = 50;
const MAX_ADDONS = 20;
const MAX_NAME = 60;
const PACK_CODE = /^\d{7}$/;

export interface PackAddon {
  url: string;
  name: string;
  /** `behaviorHints.adult` do manifest; `null` = não deu para conferir. */
  adult: boolean | null;
}

export interface AddonPack {
  code: string;
  name: string;
  createdAt: number;
  addons: PackAddon[];
}

export type PackResult = { ok: true; pack: AddonPack } | { ok: false; error: string };

interface PackStoreDeps {
  read?: () => unknown;
  write?: (packs: AddonPack[]) => boolean;
  nextCode?: () => string;
  now?: () => number;
}

const text = (value: unknown, max: number) => String(value ?? '').replace(/\s+/g, ' ').trim().slice(0, max);

function parseAddon(raw: any): PackAddon | null {
  if (!raw || typeof raw.url !== 'string' || !raw.url) return null;
  return {
    url: raw.url,
    name: text(raw.name, MAX_NAME) || 'Addon',
    adult: typeof raw.adult === 'boolean' ? raw.adult : null,
  };
}

function parsePack(raw: any): AddonPack | null {
  if (!raw || !PACK_CODE.test(String(raw.code || ''))) return null;
  return {
    code: String(raw.code),
    name: text(raw.name, MAX_NAME) || 'Pacote',
    createdAt: Number(raw.createdAt) || 0,
    addons: Array.isArray(raw.addons)
      ? raw.addons.map(parseAddon).filter((addon: PackAddon | null): addon is PackAddon => Boolean(addon))
      : [],
  };
}

/** Lê do banco a cada chamada: são poucas linhas e não há cópia para divergir. */
function makePackStore(deps: PackStoreDeps = {}) {
  const read = deps.read ?? (() => kvPeek(PACKS_KEY));
  const write = deps.write ?? ((packs: AddonPack[]) => kvSet(PACKS_KEY, packs));
  const nextCode = deps.nextCode ?? (() => String(randomInt(1_000_000, 10_000_000)));
  const now = deps.now ?? Date.now;

  const list = (): AddonPack[] => {
    const raw = read();
    if (!Array.isArray(raw)) return [];
    return raw.map(parsePack).filter((pack): pack is AddonPack => Boolean(pack));
  };

  const find = (code: string) => list().find((pack) => pack.code === code);

  /** Aplica `change` ao pacote e grava; `change` devolve o erro, se houver. */
  const update = (code: string, change: (pack: AddonPack) => string | null): PackResult => {
    const packs = list();
    const pack = packs.find((item) => item.code === code);
    if (!pack) return { ok: false, error: 'pacote não encontrado' };
    const error = change(pack);
    if (error) return { ok: false, error };
    return write(packs) ? { ok: true, pack } : { ok: false, error: 'não foi possível gravar o pacote' };
  };

  /** Código ainda não usado, ou '' se o sorteio não achou um livre. */
  const freeCode = (packs: AddonPack[]): string => {
    for (let attempt = 0; attempt < 20; attempt++) {
      const candidate = nextCode();
      if (PACK_CODE.test(candidate) && !packs.some((pack) => pack.code === candidate)) return candidate;
    }
    return '';
  };

  const create = (rawName: unknown): PackResult => {
    const name = text(rawName, MAX_NAME);
    if (!name) return { ok: false, error: 'dê um nome ao pacote' };
    const packs = list();
    if (packs.length >= MAX_PACKS) return { ok: false, error: `limite de ${MAX_PACKS} pacotes` };
    const code = freeCode(packs);
    if (!code) return { ok: false, error: 'não foi possível gerar o código' };
    const pack: AddonPack = { code, name, createdAt: now(), addons: [] };
    return write([...packs, pack]) ? { ok: true, pack } : { ok: false, error: 'não foi possível gravar o pacote' };
  };

  const addAddon = (code: string, addon: PackAddon) => update(code, (pack) => {
    if (pack.addons.some((item) => item.url === addon.url)) return 'esse addon já está no pacote';
    if (pack.addons.length >= MAX_ADDONS) return `limite de ${MAX_ADDONS} addons por pacote`;
    pack.addons.push(addon);
    return null;
  });

  const removeAddon = (code: string, url: string) => update(code, (pack) => {
    const next = pack.addons.filter((item) => item.url !== url);
    if (next.length === pack.addons.length) return 'addon não encontrado no pacote';
    pack.addons = next;
    return null;
  });

  /** Troca o código e mantém a lista; o código antigo deixa de funcionar. */
  const renewCode = (code: string) => update(code, (pack) => {
    const next = freeCode(list());
    if (!next) return 'não foi possível gerar o código';
    pack.code = next;
    return null;
  });

  const remove = (code: string): boolean => {
    const packs = list();
    const next = packs.filter((pack) => pack.code !== code);
    return next.length !== packs.length && write(next);
  };

  return { list, find, create, addAddon, removeAddon, renewCode, remove };
}

export type PackStore = ReturnType<typeof makePackStore>;

const packs = makePackStore();

export { makePackStore, packs, PACKS_KEY, PACK_CODE, MAX_ADDONS };
