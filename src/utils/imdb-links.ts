// Links fixos do addon IMDb Power Movie (repo imdb-proxy) para os pacotes da
// "Instalação fácil". O link normal daquele servidor é de uso único e não serve
// em pacote. Aqui fica só a lista: o servidor do IMDb pergunta em
// `GET /imdb-link/<token>` se o link vale, então cancelar tem efeito na hora.
import { randomBytes } from 'node:crypto';
import { kvPeek, kvSet } from './native-kv.js';
import { prefix } from './cache-keys.js';

const IMDB_LINKS_KEY = `${prefix('cfg')}imdbLinks`;
const IMDB_ADDON_URL = 'https://imdb.powermovie.net';
const MAX_LINKS = 50;
const MAX_NAME = 60;
/** Mesmo formato que o imdb-proxy confere antes de perguntar. */
const LINK_TOKEN = /^[0-9a-f]{48}$/;

export interface ImdbLink { token: string; name: string; createdAt: number }
export type ImdbLinkResult = { ok: true } | { ok: false; error: string };

interface ImdbLinkDeps {
  read?: () => unknown;
  write?: (links: ImdbLink[]) => boolean;
  nextToken?: () => string;
  now?: () => number;
}

const cleanName = (value: unknown) => String(value ?? '').replace(/\s+/g, ' ').trim().slice(0, MAX_NAME);

function makeImdbLinkStore(deps: ImdbLinkDeps = {}) {
  const read = deps.read ?? (() => kvPeek(IMDB_LINKS_KEY));
  const write = deps.write ?? ((links: ImdbLink[]) => kvSet(IMDB_LINKS_KEY, links));
  const nextToken = deps.nextToken ?? (() => randomBytes(24).toString('hex'));
  const now = deps.now ?? Date.now;

  const list = (): ImdbLink[] => {
    const raw = read();
    if (!Array.isArray(raw)) return [];
    return raw
      .filter((item: any) => item && LINK_TOKEN.test(String(item.token || '')))
      .map((item: any) => ({
        token: String(item.token),
        name: cleanName(item.name) || 'Link',
        createdAt: Number(item.createdAt) || 0,
      }));
  };

  const has = (token: string) => LINK_TOKEN.test(token) && list().some((link) => link.token === token);

  const create = (rawName: unknown): ImdbLinkResult => {
    const name = cleanName(rawName);
    if (!name) return { ok: false, error: 'dê um nome ao link' };
    const links = list();
    if (links.length >= MAX_LINKS) return { ok: false, error: `limite de ${MAX_LINKS} links` };
    return write([...links, { token: nextToken(), name, createdAt: now() }])
      ? { ok: true }
      : { ok: false, error: 'não foi possível gravar o link' };
  };

  const remove = (token: string): ImdbLinkResult => {
    const links = list();
    const next = links.filter((link) => link.token !== token);
    if (next.length === links.length) return { ok: false, error: 'link não encontrado' };
    return write(next) ? { ok: true } : { ok: false, error: 'não foi possível cancelar o link' };
  };

  return { list, has, create, remove };
}

export type ImdbLinkStore = ReturnType<typeof makeImdbLinkStore>;

const imdbLinks = makeImdbLinkStore();
const imdbLinkUrl = (token: string) => `${IMDB_ADDON_URL}/${token}/manifest.json`;

export { makeImdbLinkStore, imdbLinks, imdbLinkUrl };
