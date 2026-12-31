import type express from 'express';
import type { AppServices } from './types.js';
import { acceptableUrl } from './tv-code.js';
import { packs, type PackResult, type PackStore } from '../utils/addon-packs.js';
import { probeManifest } from '../utils/addon-manifest-probe.js';
import { isSafeDownloadUrl } from '../utils/net-safety.js';

/**
 * Aba Pacotes do painel: monta as listas da "Instalação fácil" do app. O token
 * do operador já foi conferido no despacho. Toda resposta traz a lista inteira
 * para a tela nunca mostrar um estado que o banco não tem.
 */

type ActionDeps = {
  services: AppServices;
  req: express.Request;
  res: express.Response;
  action: string;
};

interface PackActionDeps {
  store?: PackStore;
  probe?: typeof probeManifest;
}

const field = (req: express.Request, name: string) =>
  (typeof req.body?.[name] === 'string' ? req.body[name].trim() : '');

function makePackActions({ store = packs, probe = probeManifest }: PackActionDeps = {}) {
  const reply = ({ services, res, action }: ActionDeps, result: PackResult, metric: string, extra = {}) => {
    if (!result.ok) return res.status(400).json({ ok: false, action, error: result.error });
    services.metrics.count(`dashboard.packs.${metric}`);
    return res.json({ ok: true, action, code: result.pack.code, packs: store.list(), ...extra });
  };

  const packsGet = ({ res, action }: ActionDeps) => res.json({ ok: true, action, packs: store.list() });

  const packCreate = (deps: ActionDeps) => reply(deps, store.create(deps.req.body?.name), 'create');

  const packAddonAdd = async (deps: ActionDeps) => {
    const { req, res, action } = deps;
    // `stremio://` é como o botão "instalar" dos addons copia o link.
    const raw = field(req, 'url').replace(/^stremio:\/\//i, 'https://');
    const url = acceptableUrl(raw, req.get('host'));
    if (!url) {
      return res.status(400).json({ ok: false, action, error: 'cole o link do addon, em https e terminado em /manifest.json' });
    }
    // Endereço da rede de casa não abre no aparelho de quem recebe o código.
    if (!isSafeDownloadUrl(url)) {
      return res.status(400).json({ ok: false, action, error: 'esse link é de uma rede interna e não abre para outras pessoas' });
    }
    const code = field(req, 'code');
    if (!store.find(code)) return res.status(400).json({ ok: false, action, error: 'pacote não encontrado' });
    const found = await probe(url);
    if (!found.ok && found.reason === 'invalid') {
      return res.status(400).json({ ok: false, action, error: 'o link respondeu, mas não é um manifest de addon' });
    }
    // Alguns addons barram servidores e atendem só aparelho de casa: entra com
    // o nome do host e um aviso, em vez de impedir o operador.
    const addon = found.ok
      ? { url, name: found.name, adult: found.adult }
      : { url, name: new URL(url).host, adult: null };
    return reply(deps, store.addAddon(code, addon), 'addon_add', { unchecked: !found.ok });
  };

  const packAddonRemove = (deps: ActionDeps) =>
    reply(deps, store.removeAddon(field(deps.req, 'code'), field(deps.req, 'url')), 'addon_remove');

  const packRenew = (deps: ActionDeps) => reply(deps, store.renewCode(field(deps.req, 'code')), 'renew');

  const packDelete = ({ services, req, res, action }: ActionDeps) => {
    if (!store.remove(field(req, 'code'))) {
      return res.status(400).json({ ok: false, action, error: 'não foi possível apagar o pacote' });
    }
    services.metrics.count('dashboard.packs.delete');
    return res.json({ ok: true, action, packs: store.list() });
  };

  return { packsGet, packCreate, packAddonAdd, packAddonRemove, packRenew, packDelete };
}

const { packsGet, packCreate, packAddonAdd, packAddonRemove, packRenew, packDelete } = makePackActions();

export { makePackActions, packsGet, packCreate, packAddonAdd, packAddonRemove, packRenew, packDelete };
