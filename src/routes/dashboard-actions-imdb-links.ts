import type express from 'express';
import type { AppServices } from './types.js';
import { imdbLinks, imdbLinkUrl, type ImdbLinkResult, type ImdbLinkStore } from '../utils/imdb-links.js';

/** Links fixos do IMDb na aba Pacotes. O token do operador já foi conferido no
 * despacho; toda resposta traz a lista inteira, como nos pacotes. */

type ActionDeps = {
  services: AppServices;
  req: express.Request;
  res: express.Response;
  action: string;
};

function makeImdbLinkActions(store: ImdbLinkStore = imdbLinks) {
  const links = () => store.list().map(({ token, name }) => ({ token, name, url: imdbLinkUrl(token) }));

  const reply = ({ services, res, action }: ActionDeps, result: ImdbLinkResult, metric: string) => {
    if (!result.ok) return res.status(400).json({ ok: false, action, error: result.error });
    services.metrics.count(`dashboard.imdb_links.${metric}`);
    return res.json({ ok: true, action, links: links() });
  };

  return {
    imdbLinksGet: ({ res, action }: ActionDeps) => res.json({ ok: true, action, links: links() }),
    imdbLinkCreate: (deps: ActionDeps) => reply(deps, store.create(deps.req.body?.name), 'create'),
    imdbLinkDelete: (deps: ActionDeps) => reply(deps, store.remove(String(deps.req.body?.token ?? '')), 'delete'),
  };
}

const { imdbLinksGet, imdbLinkCreate, imdbLinkDelete } = makeImdbLinkActions();

export { makeImdbLinkActions, imdbLinksGet, imdbLinkCreate, imdbLinkDelete };
