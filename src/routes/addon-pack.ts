/* Leitura pública do pacote pelo app Power Movie ("Instalação fácil"):
 * GET /addon-pack/<código> -> { name, addons: [{ name, url, adult }] }.
 * Quem monta o pacote é o painel (dashboard-actions-packs.ts). O código não
 * gasta uso nem expira; o teto por IP e global segura varredura.
 */

import type express from 'express';
import { packs, type PackStore } from '../utils/addon-packs.js';
import { clientIp, createRateLimiter } from './tv-code.js';

interface AddonPackOptions {
  store?: Pick<PackStore, 'find'>;
  now?: () => number;
  perIp?: number;
  global?: number;
}

function makeAddonPackHandlers(options: AddonPackOptions = {}) {
  const store = options.store ?? packs;
  const now = options.now ?? Date.now;
  const allowIp = createRateLimiter({ limit: options.perIp ?? 20, windowMs: 60_000 }, now);
  const allowGlobal = createRateLimiter({ limit: options.global ?? 300, windowMs: 60_000 }, now);

  const lookup = (req: express.Request, res: express.Response) => {
    res.set('Cache-Control', 'no-store');
    if (!allowIp(clientIp(req)) || !allowGlobal('global')) {
      return res.status(429).json({ error: 'Muitas tentativas. Aguarde um minuto.' });
    }
    const pack = store.find(String(req.params.code || ''));
    if (!pack) return res.status(404).json({ error: 'Pacote não encontrado. Confira o código.' });
    if (!pack.addons.length) return res.status(409).json({ error: 'Este pacote ainda está vazio.' });
    return res.json({
      name: pack.name,
      addons: pack.addons.map(({ name, url, adult }) => ({ name, url, adult: adult === true })),
    });
  };

  return { lookup };
}

export { makeAddonPackHandlers };
