import express from 'express';
import { makePublicHandlers } from './public.js';
import { makeDiagnosticHandlers } from './diagnostics.js';
import { makeMagnetBankTransferHandlers } from './magnet-bank-transfer.js';
import { registerInternalActivity } from './internal-activity.js';
import { originOf } from './origin.js';
import { makeTvCodeHandlers } from './tv-code.js';
import { makeAddonPackHandlers } from './addon-pack.js';
import { makeImdbLinkHandler } from './imdb-link.js';
import { createAftvResolver } from '../utils/aftv-resolve.js';
import { makeAppUpdateHandlers } from './app-updates.js';
import { makeAddonRouter } from './addon-router.js';
import type { AddonInterface } from './addon-router.js';
import type { AppServices } from './types.js';

/**
 * Único ponto que monta rotas. A sequência abaixo é contrato: o SDK sem
 * configuração vem antes do overlay, e as rotas específicas vêm antes do SDK
 * com configuração.
 */
function registerRoutes(app: express.Express, services: AppServices, addonInterface: AddonInterface) {
  const publicHandlers = makePublicHandlers(services);
  const diagnosticHandlers = makeDiagnosticHandlers(services);
  const bankTransfer = makeMagnetBankTransferHandlers(services);

  app.get('/health', (_req, res) => res.json({ ok: true }));
  app.get('/logo.svg', (_req, res) => res.sendFile(services.publicPath('logo.svg')));
  app.get('/logo.png', (_req, res) => res.sendFile(services.publicPath('logo.png')));
  // Assets das páginas (CSS/JS extraídos do HTML inline — Fase 3, §5.9). Rotas
  // explícitas com nome em allowlist, no mesmo padrão do logo; caminho absoluto
  // no HTML porque a página responde em /configure e em /:userConfig/configure.
  for (const asset of publicHandlers.pageAssets) {
    app.get(`/${asset}`, publicHandlers.sendPageAsset(asset));
  }
  // Cliente ESM de /configure: caminhos aninhados servidos pela MESMA
  // allowlist fechada. O entry versionado é immutable; os filhos saem
  // no-cache com ETag/304 (ver sendClientAsset em public.ts).
  for (const asset of publicHandlers.clientAssets) {
    app.get(`/${asset}`, publicHandlers.sendClientAsset(asset));
  }
  app.get('/', (_req, res) => res.redirect(302, '/configure'));
  app.get('/configure', publicHandlers.sendConfigure);
  app.get('/painel', publicHandlers.sendPainel);
  // Atalhos legados: `/dashboard` deixou de existir; os dois atalhos de aba
  // continuam respondendo e ancoram o painel atual.
  app.get('/autofetch', (_req, res) => res.redirect(302, '/painel#chupim'));
  app.get('/harvester', (_req, res) => res.redirect(302, '/painel#colhedor'));
  app.get('/defaults.json', publicHandlers.defaults);
  app.post('/seal-config', express.text({ type: () => true, limit: '16kb' }), publicHandlers.seal);
  // Encurtador numérico para a TV (app Power Movie): antes do /:userConfig.
  const aftvLimits = services.config.tvCodeAftv;
  const aftvWindowMs = 10 * 60_000;
  const tvCode = makeTvCodeHandlers({
    aftv: createAftvResolver({
      flaresolverrUrl: services.config.flaresolverrUrl,
      maxConcurrent: aftvLimits.concurrent,
    }),
    aftvPerIp: { limit: aftvLimits.perIp, windowMs: aftvWindowMs },
    aftvGlobal: { limit: aftvLimits.global, windowMs: aftvWindowMs },
  });
  app.post('/tv-code', express.text({ type: () => true, limit: '16kb' }), tvCode.create);
  app.get('/tv-code/:code', tvCode.lookup);
  // Pacote da "Instalação fácil" do app: também antes do /:userConfig.
  app.get('/addon-pack/:code', makeAddonPackHandlers().lookup);
  app.get('/imdb-link/:token', makeImdbLinkHandler());
  // Atualização do app Power Movie (token obrigatório): antes do /:userConfig.
  const appUpdates = makeAppUpdateHandlers(() => services.config.appUpdates);
  app.get('/app/latest.json', appUpdates.latest);
  app.get('/app/files/:name', appUpdates.file);

  app.get('/metrics.json', diagnosticHandlers.metrics);
  app.get('/dashboard-status.json', diagnosticHandlers.dashboardStatus);
  // 16kb: o link de addon dos pacotes leva a configuração inteira na URL.
  app.post('/dashboard-action.json', express.json({ limit: '16kb' }), diagnosticHandlers.dashboardAction);
  app.get('/test-indexer.json', diagnosticHandlers.testIndexer);
  app.get('/test-resolver.json', diagnosticHandlers.testResolver);
  app.get('/debrid-status.json', diagnosticHandlers.debridStatus);
  app.get('/stream-trace.json', diagnosticHandlers.streamTrace);
  // Export/import do banco de magnets vivo: ARQUIVO em fluxo, sem body-parser
  // (o handler lê o `req` direto) — ver routes/magnet-bank-transfer.ts.
  app.get('/magnet-bank-export', bankTransfer.exportBank);
  app.post('/magnet-bank-import', bankTransfer.importBank);
  // Rotas internas do sidecar Rust (C4): antes do /:userConfig, sem config.
  // O `/internal/crawl-result` saiu na T3-L3: a ingestão da página é nativa no
  // sidecar (o motor grava no processo e nada é postado para cá).
  registerInternalActivity(app, services);
  // A rota de efeitos internos da busca foi removida: os efeitos sem dono
  // nativo são contados e registrados pelo gateway.
  // Sem rota de holds nem de resolve/facts: os fatos de limpeza da AllDebrid
  // (hold do autofetch, `knownBefore`, `adprot`) e o `held` do play são
  // calculados pelo gateway (`al_cleanup_facts`, `resolve_bridge`). O `/resolve`
  // também não é montado aqui: quem atende o cliente é o gateway.

  app.use((req, _res, next) => services.runtime.run({
    origin: originOf(req),
    replyDeadlineMs: services.runtime.clientReplyDeadline(req.get('user-agent')),
    // Os gates da sombra (`X-Adom-Shadow-*`) saíram do runtime no F4.4: o
    // `/stream` do Node está aposentado e a captura congelada virou harness de
    // teste (scripts). Nenhum header de cliente liga comportamento congelado.
  }, () => next()));
  app.use(makeAddonRouter(addonInterface));

  app.use('/:userConfig', (req, res, next) => {
    const parsed = services.runtime.decode(req.params.userConfig);
    if (!parsed) return res.status(404).send('configuração inválida');
    services.runtime.run({ opts: parsed, encoded: req.params.userConfig }, () => next());
  });

  app.get('/:userConfig/configure', publicHandlers.sendConfigure);
  app.get('/:userConfig/debrid-status.json', diagnosticHandlers.debridStatus);
  app.get('/:userConfig/painel', publicHandlers.sendPainel);
  app.get('/:userConfig/autofetch', (req, res) => res.redirect(302, `/${req.params.userConfig}/painel#chupim`));
  app.get('/:userConfig/harvester', (req, res) => res.redirect(302, `/${req.params.userConfig}/painel#colhedor`));
  app.get('/:userConfig/dashboard-status.json', diagnosticHandlers.dashboardStatus);
  app.post('/:userConfig/dashboard-action.json', express.json({ limit: '16kb' }), diagnosticHandlers.dashboardAction);
  app.get('/:userConfig/test-indexer.json', diagnosticHandlers.testIndexer);
  app.get('/:userConfig/test-resolver.json', diagnosticHandlers.testResolver);
  app.get('/:userConfig/metrics.json', diagnosticHandlers.metrics);
  // DEPOIS do middleware de decode: o opts() do handler é o da instalação, e
  // é isso que faz a chave derivada bater com a da busca daquele install.
  app.get('/:userConfig/stream-trace.json', diagnosticHandlers.streamTrace);
  app.get('/:userConfig/magnet-bank-export', bankTransfer.exportBank);
  app.post('/:userConfig/magnet-bank-import', bankTransfer.importBank);
  app.use('/:userConfig', makeAddonRouter(addonInterface));
}

export { registerRoutes };
