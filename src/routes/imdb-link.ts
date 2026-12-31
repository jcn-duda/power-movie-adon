/* GET /imdb-link/<token> -> 204 se o link fixo do IMDb vale, 404 se não.
 * Quem pergunta é o servidor do IMDb (repo imdb-proxy) a cada instalação. O
 * token tem 192 bits: não dá para varrer, e a resposta não revela nada. */

import type express from 'express';
import { imdbLinks, type ImdbLinkStore } from '../utils/imdb-links.js';

function makeImdbLinkHandler(store: Pick<ImdbLinkStore, 'has'> = imdbLinks) {
  return (req: express.Request, res: express.Response) => {
    res.set('Cache-Control', 'no-store');
    return store.has(String(req.params.token || ''))
      ? res.status(204).end()
      : res.status(404).json({ error: 'link não encontrado' });
  };
}

export { makeImdbLinkHandler };
