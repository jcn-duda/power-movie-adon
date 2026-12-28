# AGENTS.md — Adom Power-Movie

Guia para agentes de código trabalhando neste repositório. Assume que você já
leu o `README.md` (que é voltado ao **usuário**); este arquivo é sobre **como o
código funciona e como mexer nele sem quebrar**.

Documentos irmãos, quando o assunto for só deles: `DEBRID.md` (conta, ⚡,
limpeza), `PLANO_CACHE.md` (fases 0–2 já estão no código), `TEST_INFRA.md`
(harness e2e). Em conflito, o código e este arquivo vencem.

---

## O que é

Addon Stremio self-hosted que devolve streams de torrent, com foco em **conteúdo
brasileiro dublado** — que é o diferencial do projeto e a origem de quase toda a
complexidade do código.

Não há segundo addon na stack. O que sobe é só o **Adom** (`src/`), em container
único com Jackett + FlareSolverr + Caddy. Play é P2P puro ou via debrid
(Premiumize, AllDebrid, TorBox, Real-Debrid, Debrid-Link).

Praticamente todo trabalho de código acontece no **Adom**.

---

## Stack

- **Node ≥ 20, TypeScript + ESM** (`import`, não `require`), com build: o `tsc`
  compila `src/` e `test/` para `dist/`, e é `dist/` que roda — `npm start` é
  `node dist/src/addon.js`. A imagem de produção é `node:22-alpine` (é ela que
  tem `node:sqlite`).
  - **`noEmitOnError: true`**: build com erro de tipo não gera `dist/`. O
    `npm run build` limpa `dist/` antes do `tsc`, então uma compilação vermelha
    deixa a saída ausente ou incompleta — nunca tente executar esse `dist/`.
  - **Tipo em JSDoc é ignorado em `.ts`.** `@param {T}` e `/** @type {T} */`
    viram comentário inerte; o que vale é a sintaxe TS. Sobrou JSDoc de tipo
    pelo código — ele **descreve**, não verifica.
  - Rigor atual: `strictNullChecks` **e** `noImplicitAny` ligados. Parâmetro sem
    anotação é erro (TS7006) — o `any` continua permitido, mas só **explícito**,
    como decisão registrada. Onde o dado vem de API de terceiro (`m: any` num
    `.map` sobre resposta de debrid), `any` é a resposta honesta; onde o tipo é
    conhecido, use o tipo.
- **Duas dependências de produção**: `express`, `dotenv`. O
  `stremio-addon-sdk` ficou em `devDependencies` apenas como referência dos e2e;
  o protocolo em produção usa router Express próprio. Sem lodash, sem axios,
  sem cheerio — HTTP é `fetch` nativo e HTML é parseado com regex.
  **Não adicione dependências sem necessidade real.**
- **Dois módulos de processo, papéis distintos:**
  - `src/app.ts` — fábrica do Express (`createApp()`): manifest, stream
    handler e o registro das rotas (a montagem em si mora em `src/routes/`).
    Sem `listen`, sem warmup, sem carregar resolvers. É o que os testes
    importam.
  - `src/addon.ts` — processo: `listen`, resolvers embutidos, selo, catálogo,
    inventário do `.env`, varredura de magnets mortos, shutdown. **Importar
    este arquivo sobe o servidor.**
- **Docker: container único.** O `Dockerfile` raiz (multi-stage) embute addon +
  Jackett + FlareSolverr + Caddy, e o `docker-compose.yml` tem um serviço só
  (`adom`). Todos conversam por `127.0.0.1` — **nenhum hostname de container
  sobreviveu**: `JACKETT_URL`, `BR_RESOLVERS_HOST` (compose), os yml Cardigann
  (`http://127.0.0.1:870X`), o `Caddyfile` (`reverse_proxy 127.0.0.1:7000`) e o
  `FlareSolverrUrl` do `ServerConfig.json` foram rewired para loopback. Se
  adicionar um serviço novo, siga o mesmo padrão.

### Stack Docker (o que mora no container)

- `scripts/entrypoint.sh` supervisiona caddy → jackett → flaresolverr →
  addon (Node, 7100) com `wait -n` + `pipefail`: qualquer um que morrer
  derruba o container e o `restart: unless-stopped` recria tudo. O gateway
  (`adom-server`, 7000) é **sempre** iniciado, em laço próprio de reinício
  (como o `adom-resolvers`): após 5 mortes seguidas ele derruba o container. O
  sidecar do crawl fica fora do `wait -n`. Sua queda sinaliza unhealthy
  sem derrubar o container e sem reinício próprio.
  Logs saem prefixados `[caddy]`, `[jackett]`, `[flaresolverr]`, `[addon]`,
  `[gateway]`.
- Os nove `*-resolver` **não são containers** e **não são mais TS**: quem serve
  os sites é o binário Rust `adom-resolvers` (um processo, uma porta por site:
  8700–8708), supervisionado pelo entrypoint (`BR_RESOLVER_RUST`). O
  `src/br-resolvers.ts` só lista e testa (o painel usa a lista e o `probe`).
  A arquitetura anterior — oito profiles TS importados **estaticamente** no
  processo do addon, cada um na própria porta (8700–8707), via factory com
  config explícita, sem ler `PORT`/`SITE_URL` no import e sem mutar/restaurar o
  ambiente, com shims `*-resolver/server.ts` para o modo standalone — ficou no
  branch `esm`. O `resolvers/` ainda existe, mas só com o que o provider do
  BLUDV e o Mico usam.
- O healthcheck (`scripts/docker-health.ts`) verifica `/manifest.json` na 7000
  e 7100, `/health` do sidecar e dos resolvers ativos, Jackett na 9117,
  FlareSolverr na 8191 e admin do Caddy na 2019 em paralelo.
  A API do Caddy fica em loopback e prova processo+config
  sem depender de ACME/DNS; healthcheck que olha só o addon deixa os demais
  serviços mortos passarem despercebidos. **A sonda do Caddy vai com `Origin`
  explícito** (`http://127.0.0.1:2019`): a API admin faz origin check e o
  `fetch` do Node não manda o header, então sem ele a resposta é 403
  (`client is not allowed to access from origin ''`) e o container inteiro cai
  em unhealthy com os quatro processos vivos. Trocar `127.0.0.1` por
  `localhost` não resolve — é o header, não o host.
- **`ServerConfig.json` vive no volume** `./docker-data/jackett`, não na
  imagem: trocar a imagem não corrige nada lá. O `FlareSolverrUrl` precisa ser
  `http://127.0.0.1:8191` (sed de migração documentado no cabeçalho do
  compose); hostname errado = indexers com Cloudflare morrem silenciosamente.
- **FlareSolverr lê a env `PORT`**, que o `.env` define como `7000` pro addon
  — o entrypoint força `env PORT=8191` na linha dele por isso.
- As definitions Cardigann vêm da **imagem** (`jackett-bludv/*.yml` copiados
  para `/app/Jackett/Definitions`); o volume `/config` é só estado. Nunca
  monte volume sobre as definitions.
- **O entrypoint registra o Cardigann Apache no volume, antes de subir o
  Jackett.** O `/config` nasce com o `apachetorrent.json` STOCK (C# aposentado)
  e sem o card local — e o estado do volume sobrevive a rebuild, então a imagem
  sozinha não expõe o id `apachetorrent-cardigann`. O bootstrap idempotente cria
  `Indexers/apachetorrent-cardigann.json` (mesmo molde do redetorrent, sitelink
  `https://apachetorrents.com/`) com escrita atômica (temp no próprio diretório +
  `mv`) e arquiva o stock em `Indexers-disabled/`. **Config do operador vence**:
  o card só é criado se ausente (nunca sobrescreve) e o stock só sai do
  diretório ativo por `mv` — se o backup já existir, o ativo é removido apenas
  quando idêntico (divergência vai para `.legacy` ou é preservada). No segundo
  boot é no-op e não loga. `JACKETT_INDEXERS_DIR` existe só para teste do
  contrato; o default é o caminho real do volume.
- **Id de indexer aposentado se normaliza no código, não no `.env`.** O `.env`
  é gitignored e vive por ambiente: o deploy automático da VPS nunca o toca, então
  um id renomeado exigiria editar cada servidor na mão e voltaria ao catálogo
  como OFFLINE permanente. `RETIRED_INDEXERS` (`src/config/helpers.ts`) mapeia o
  id velho para o novo e `indexerList()` aplica isso em TODAS as listas de
  `src/config/jackett.ts`, deduplicando quando o `.env` cita os dois. O mapa é só
  de RENAME: um id que o operador escreve por decisão própria (religar o
  hdrtorrent) nunca entra ali.
- **Indexer só sai da busca pelo Jackett, não pelo `.env`.** A lista efetiva de
  uma busca vem do `ji` da config SELADA na URL de instalação: o gateway Rust lê
  `jackettIndexers` do `encoded` da request (`orchestrator/collect.rs`, com o
  default do operador quando o `ji` não vem) e o Node aplica a mesma regra em
  `effectiveJackettIndexers` (`src/providers/jackett.ts`) na coleta de fundo.
  `JACKETT_INDEXERS` do `.env` é só o DEFAULT de instalações novas. Tirar um id
  do `.env` não muda nada
  para quem já instalou — em 2026-09-17, `rutor` e `kickasstorrents-ws` seguiram
  sendo consultados depois de removidos de lá, com `tab crashed` no FlareSolverr
  e o RuTor pendurando 100s por busca numa fila serial. Para cortar de verdade,
  estacione o card no Jackett (`park_stock_indexer` no entrypoint): vale para
  qualquer instalação e é reversível por um `mv`.
- **O HDR está ATIVO pelo card Cardigann, não pelo scraper do site.** Em
  2026-09-17 `hdrtorrents.net` (domínio novo do antigo `hdrtorrent.com`)
  devolvia a homepage para toda variante de busca — a busca direta do Jackett
  segue quebrada. O resolver local (porta 8707) contorna isso raspando as
  páginas de listagem, e o id `hdrtorrent-cardigann` está de volta às listas
  de `src/config/jackett.ts`. O entrypoint reativa/cria
  `Indexers/hdrtorrent-cardigann.json` (mesmo molde do Apache) e estaciona o
  `hdrtorrent.json` stock C#: o card ATIVO precisa do nome da DEFINIÇÃO, é o
  filename que vira o id no Jackett. Medido no Docker local (2026-09-19): sem
  a linha `COPY … hdrtorrent-cardigann.yml` no Dockerfile e sem esse
  bootstrap, o par antigo `reactivate_parked_card hdrtorrent` +
  `park_stock_indexer hdrtorrent` era ping-pong do MESMO arquivo stock e o
  catálogo do Jackett ficava SEM o id enquanto o addon o listava. Confirme com
  `/test-indexer.json?id=hdrtorrent-cardigann` ANTES de considerar a fonte
  viva — o sintoma antigo (homepage sem filtrar) aparece como `ok:true` com
  releases irrelevantes, não como erro.
- `shm_size: 1gb` (Chromium) e `mem_limit: 3g` no compose: no container único
  um OOM do FlareSolverr reinicia a stack inteira — é o trade-off inerente da
  unificação, mitigado pelo restart.
- Cache do addon persiste em `./docker-data/addon` (`CACHE_DB_PATH` /
  `data/cache.db`). Sem o volume, toda rebuild esfria o L2.

---

## Comandos

```bash
npm run build             # tsc -> dist/ (inclui resolvers/ e *-resolver/) + emits do cliente + copia assets (src/public, fixtures)
npm start                 # sobe o addon de dist/ em http://127.0.0.1:7000/manifest.json
npm run dev               # idem, com --watch
npm test                  # node:test sobre dist/test/, lista explícita em package.json (sem rede)
npm run test:complete     # cobra que todo test/**/*.test.ts esteja nessa lista
npm run typecheck         # tsc --noEmit nos três programas (raiz + cliente browser + cliente Node) — ZERO
npm run smoke             # valida o pipeline de ponta a ponta (rede de verdade)
npm run docker:up         # stack completa
npm run docker:logs       # logs do addon
node dist/scripts/magnets.js  # ocupação da conta do debrid (--apply para limpar)
```

**O `npm test` roda `dist/`, então build antes.** Editar `.ts` e rodar teste
direto exercita a compilação anterior — foi assim que erro de tipo passou
despercebido enquanto o build engolia a falha do `tsc`.

A lista do `npm test` é explícita (não é glob) porque `node --test` só expande
padrão a partir do Node 21. Arquivo `.test.ts` novo que não entra no
`package.json` passa despercebido e o CI fica verde à toa — por isso existe o
`test:complete`.

**Seis scripts de harness não passam pelo `npm test`** — `test:stress`,
`test:adversarial`, `test:adversarial-m1`, `test:protector-m1`,
`test:challenger-m2` e `test:ranking-challenger` — e juntos executam **10
arquivos** de bancada que o CI nunca roda. Quebra neles só aparece no dia em
que você precisar deles; rode antes de mexer em `test/` para ter linha de base.

Quando "o ⚡ sumiu de todos os streams", comece por aqui — é diagnóstico, não
adivinhação:

```bash
curl -H "X-Indexer-Test-Token: $JACKETT_TEST_TOKEN" http://127.0.0.1:7000/debrid-status.json
```

O mesmo token abre `/metrics.json`, `/test-indexer.json`,
`/test-resolver.json`, `/dashboard-status.json` e `/dashboard-action.json`.
Sem `JACKETT_TEST_TOKEN`
no `.env` a rota fica desligada (503, mesmo com header correto); com o token
configurado, header errado ou ausente devolve 401 — o token vale só no
header `X-Indexer-Test-Token`, nunca como `?token=` (a página `/painel` em
si é pública e estática; o dado consolidado é que não).

Para checar o código sem subir servidor (importar `src/addon.ts` **abre a porta**
e fica pendurado — não use isso como smoke test), use o `npm run typecheck`: ele
substituiu o `node --check`, que só via sintaxe.

CI (`.github/workflows/ci.yml`) roda build + suíte em Node 20 e 22, e o
`typecheck` só na 22 (não depende da versão de runtime). `npm audit --omit=dev`
é bloqueante: falha na auditoria de produção reprova o job.
O workflow `docker.yml` cobre Dockerfile, compose, `.dockerignore`, fontes,
tipos, scripts, cards, `resolvers/**`, todos os `*-resolver/**` e manifests npm.
Ao adicionar um `COPY`, confira os filtros de push **e** pull request.
Builder e runtime usam o lockfile; no runtime, `npm ci --omit=dev` evita
resolver versões diferentes das testadas. Build de imagem não prova saúde
nem versão implantada: confira esses estados separadamente no deploy.

---

## Arquitetura do fluxo de busca

> **Nota F4.4 + R0–R8:** a descrição abaixo é a do pipeline **Node** que existiu
> até o F4.4. Desde o corte, o `/stream` é do gateway Rust (`adom-server` →
> `adom-search`, com SWR em `data/streams.db`); o Node responde 410 nele e
> ficou com a rota do sidecar (`/internal/activity`), painel/config,
> autofetch e raspador. A rota `/internal/search/effects` também foi removida
> na Etapa 4: o tail nativo não faz POST ao Node, e efeitos sem dono nativo
> são contabilizados localmente. (O feed de holds e as rotas `/internal/resolve/*` saíram em 2026-10-30; o fallback de metadados e a rota `POST /internal/search/meta` saíram no corte de 2026-10-31.) As rotas
> `/internal/search/state|config|collect|index|index-write|fallback` e
> `/internal/debrid/check` saíram; `GATEWAY=on`/`ROUTES_RUST=stream` são fixos
> no `docker-compose.yml` e o entrypoint sempre sobe o gateway (7000, Node na
> 7100). Os módulos citados (`search-cache`, `search-orchestrator`,
> `stream-builder*`, `debrid-pipeline*`) foram removidos; o histórico fica aqui
> pela rastreabilidade das decisões.
>
> As fases posteriores (R0–R8) removeram do branch as flags de modo e as
> sombras por fatia. O mapa do que saiu × o que ficou, os gates vigentes e a
> regra de rollback (commit/imagem anterior) estão em
> [`migracao-stream-rust.md`](migracao-stream-rust.md) §R.

Um `stream` request do Stremio percorre exatamente este caminho:

```
addon.ts  processo (listen, warmup)
   └─ app.ts  defineStreamHandler
        └─ providers/index.ts  findStreams
             ├─ cache SWR (streams:v21)          ← só lista completa + debridKnown + tocável
             ├─ coalescing inFlight
             └─ doSearch
                  ├─ cinemeta.getMeta  ─┐ paralelo
                  ├─ tmdb.getTitles    ─┘  (pt-BR + inglês canônico via `/find` en-US)
                  ├─ collectRaw          ← search-plan + collection-window + graça BR
                  │    ├─ jackett.search (globais EN, agrupados)
                  │    ├─ jackett.search (BR/slow isolados, query em pt-BR nos BR)
                  │    ├─ prowlarr.search
                  │    ├─ torrentio.search  (pool global público, sem config/debrid)
                  │    ├─ bludv.search   (scraper direto, se BLUDV_ENABLED)
                  │    └─ account.search (inventário pronto AllDebrid/TorBox)
                  ├─ buildStreams        ← latest-writer; parcial e tardio
                  │    ├─ filtro por título    ← filterRelevantRaw (EN + PT; BR estrito)
                  │    ├─ pack multi-obra      ← só com debrid + ano (pickFile no play)
                  │    ├─ filtro por episódio  ← matchesEpisode (série)
                  │    ├─ sortAndLimit         ← pool ampliado + limites por qualidade
                  │    ├─ applyDebrid          ← cache/check + autofetch + HMAC
                  │    ├─ limitReservingBr     ← corte final, vagas BR + teto por indexer
                  │    └─ notice stream        ← lista vazia explica o estado, não some
                  └─ enqueueTail (serial, fora da resposta)
                       ├─ pack complementar (série fraca, mescla no lote)
                       ├─ refresh debrid (needsFullRefresh)
                       └─ varredura pt-BR nos globais (se não rodou inline)
```

**O aviso de lista vazia e o play `/resolve` montam o host na resposta, de
propósito.** O `buildStreams` cria só o **texto** do aviso (`{ name, notice:
true }`); o `viaDebrid` bakeia a URL de play **relativa**
(`` `${prefix()}/resolve/…` ``, sem host). Ambos viajam no cache. O **host**
sai no `applyNoticeOrigin`, já na resposta, com o origin daquela requisição
(`PUBLIC_URL` canônico ou o `Host` que o cliente usou). Montar o host antes
gravaria na entrada compartilhada o endereço de quem perguntou primeiro — a TV
que chama `192.168.0.23` deixaria esse link para o celular que chama pelo
domínio, e um `Host` forjado envenenaria o cache do próximo. Listas antigas com
URL absoluta de resolve também são reescritas na egressão (só o origin muda;
query/`sig` intactos). Sem origin nenhum o aviso e o resolve sem `infoHash` são
**descartados**: stream sem `url`/`infoHash`/`externalUrl` não é renderizado
por cliente nenhum e só ocuparia a resposta. Há um quarto texto que **não**
nasce no `buildStreams`: o fallback do `raceWithDeadline`, para quando a busca
estoura o prazo e continua em background — só ali existe a garantia que a
promessa "reabra em instantes" descreve.

Série sem resultado por episódio tem fallback de pack no caminho crítico
(`"Nome S01"`, com a variante pt-BR junto) — as fontes BR só publicam
temporada inteira. Fora isso, **toda** busca de série roda o **pack tardio**
(`SEARCH_PACK_TAIL`), que mescla em vez de substituir — inclusive a servida
pelo índice. Ele já foi condicionado a episódio "fraco" (ninguém com 3+
seeders) e isso deixava de fora exatamente o caso comum: em Goliath S03E01
havia release de 43 seeders, nenhuma em cache na AllDebrid, e os packs
"Goliath S03" — mais semeados e mais prováveis de já estarem em cache — nunca
eram consultados, porque tracker titula pack sem `SxxEyy`. O custo fica
limitado pelo cache cru por indexer+query (`RAW_CACHE_TTL`): uma consulta por
temporada por janela, reaproveitada pelos outros episódios.

A varredura pt-BR (`JACKETT_PT_SWEEP_GLOBAL`) consulta os indexers **globais**
com a raiz do título em português (`franchiseRoot`: sem subtítulo, sem ano,
sem SxxEyy). O dublado titulado em PT mora nesses trackers e a query em
inglês não o encontra. Ela tem **dois caminhos, e eles não são iguais**:

- **inline**, quando o `search-plan` consegue anexá-la ao plano crítico: vai
  com `recordStatus:false` (a variante pt-BR não pode marcar como offline um
  indexer que a busca principal viu de pé), mas **não** passa `ignoreBreaker` —
  ela divide orçamento com a resposta e respeita o circuito aberto;
- **tardia**, na fila de cauda quando a coleta saiu parcial ou a inline não
  rodou (`raw.sweepInline`): `recordStatus:false` **e** `ignoreBreaker:true`.
  Fora do caminho da resposta ela não disputa orçamento com ninguém, então
  pode acordar indexer recém-derrubado.

Não "uniformize" os dois passando `ignoreBreaker` na inline: o breaker existe
justamente para o indexer morto não comer o prazo da resposta.

**Quem é a varredura inline é uma marca ESTRUTURAL do plano, não texto.** O
`planJackettQueries` rotula a task agrupada com `sweep:true` e o `collectRaw` usa
só esse campo. Comparar `planned.query === sweepQuery` era frágil: no filme sem
ano a raiz pt da varredura coincide com o `ptQuery`, e a task BR ISOLADA — que é
consulta PRINCIPAL — era tratada como varredura, perdia
`recordStatus`/`onQueryResult` e não alimentava o fallback do banco vivo. A
task BR com a mesma query continua principal (`recordStatus` default e
`onQueryResult`); a agrupada mantém `recordStatus:false` e não contamina o
estado vivo. Cobertura: `test/sweep-inline-identity.test.ts`.

### Título canônico inglês (b223ffd)

Quando o original da obra não é inglês (ex.: "Django Kill: Se Eu Vivo Spara" em
italiano), o nome que os trackers globais publicam só existe na variante en-US.
Sem ele, um timeout do Cinemeta prendia a busca ao título estrangeiro e perdia
releases em inglês (recall medido 12 vs 43).

O addon faz uma **SEGUNDA consulta `/find` em en-US** dentro do MESMO prazo
(`deadlineAt`) da consulta pt-BR. Extrai SÓ o título canônico de `movie_results`/
`tv_results` — o `title` do filme ou `name` da série já localizados em en-US.

NUNCA `original_*` (que repetiria o idioma de origem) nem as `alternative_titles`,
cujas grafias arbitrárias abririam matching genérico.

**Exceção: aliases BR (`tmdb-br-aliases.ts`).** O pt-BR do TMDB às vezes não é o
nome que os sites brasileiros publicam: Lioness volta "Lioness" e todo post BR
diz "Operação Lioness" — a regra de prefixo do filtro BR cortava todos. Os
`alternative_titles` entram em `names` (nunca como query) com três travas:
só `iso_3166_1 = BR`, no máximo 2, e o alias precisa CONTER todas as palavras
significativas de um nome canônico (pt/original/en) — "Kill" não contém "Django
Kill… If You Live, Shoot!" e continua fora. Medido no acervo local (129 obras):
15 com alias aceito, 108 releases recuperadas em 3 obras, 0 perdidas. Caveat:
alias com número ("Todo Mundo em Pânico 6") carrega o marcador de sequência
para aquela obra — certo quando o alias é da própria obra, que é o que o TMDB
lista.

**Cache:** TTL longo (TMDB_CACHE_TTL, default 7 dias) só quando a consulta en-US
e a de aliases BR responderam com `ok:true`. Falha/timeout recebe TTL curto (`enRetryTtl()` = mínimo
entre `TMDB_CACHE_TTL` e `TMDB_TRANSIENT_MISS_TTL`, com piso de 1s): degradação
precisa de releitura curta, não congelar por 7 dias.

### Packs BR multiobra ativos por padrão (d8bd23b)

Suporte nativo a packs de coleção BR (ativo por padrão; `BR_MULTIWORK_PACKS`
assume `true` quando ausente). Com `BR_MULTIWORK_PACKS=false` o caminho inteiro
é no-op e o comportamento é o anterior — é o kill-switch explícito. Quando
ativo, o addon descobre a coleção pelo `belongs_to_collection` do TMDB, emite
query de franquia no caminho BR e admite o pack quando ele cobre o ano do filme.

**Critérios de admissão:**
1. `multiWork` não nulo (TMDB respondeu com coleção) e nomes da obra presentes —
   sem eles o play não monta a dica `w` e o `pickFile` cairia no maior arquivo
2. Filme (não série)
3. Ano de catálogo conhecido
4. Texto de evidência reconhecido como coleção (`isMultiWorkCollection`)
5. Raiz da coleção aparece como sequência contígua de tokens no texto de evidência
6. O texto de evidência declara o ano — faixa que o inclui, ou ano avulso com
   tolerância de ±2

O **texto de evidência** é um só (`packYearSource`): título do post mais o `dn=`
real do magnet decodificado, quando há magnet — URL de protetor não tem `dn=` e
não carrega evidência de release. Os itens 4–6 leem o MESMO texto: post com título
de filme isolado pode declarar a coleção só no `dn=`, e a admissão precisa dessa
evidência inteira. Todas as demais travas (filme, nomes da obra, ano de catálogo,
debrid ativo) seguem exigidas.

**Comportamento:**
- Pack nunca vai P2P inteiro
- Pack nunca entra no índice público (`idx:v14`)
- Pack nunca entra no autofetch nem no warmer RD
- HMAC do `/resolve` inclui `p:1` para TODO pack admitido: no Stream, `_multiWork`
  é `isMultiWorkCollection(título) || _multiWorkAdmitted`, então o pack cuja
  coleção só o `dn=` do magnet denuncia também recebe a dica (`p`) e o
  `pickWorkFile` escolhe a obra em vez do maior arquivo
- `pickWorkFile` usa a dica de obra para escolher o filme correto no pack
- `_multiWorkAdmitted` separa a admissão da feature da heurística legada `_multiWork`

**Configuração:**
- `BR_MULTIWORK_PACKS` no `.env` (default true; `false` é o kill-switch explícito)
- `TMDB_COLLECTION_TIMEOUT_MS` no `.env` (default 2500ms; é teto `min` com o
  deadline absoluto da requisição — cap, não soma)
- `multiWorkPacks` em `src/config/search.ts`

### Configuração por usuário (`src/runtime.ts`)

Modelo Torrentio: as preferências viajam **codificadas na URL de instalação**
(`/<base64url>/manifest.json`), não em banco. O servidor é stateless.

- `config.ts` = padrões do **operador** (`.env`), estáticos, carregados uma vez.
- `runtime.ts` = overlay do **usuário**, por requisição, em `AsyncLocalStorage`.

**Regra:** o que o usuário pode escolher lê-se por `opts()`; o resto (URLs de
indexer, timeouts, credenciais de infra) continua vindo de `config`. Nunca leia
`config.maxResults` / `config.provider` / `config.debrid.apiKey` direto no
caminho de busca — esses foram movidos para `opts()` e ler o estático de volta
faz a config do usuário ser silenciosamente ignorada.

Timers e promises que disparam **depois** da request (recheck do autofetch,
refresh SWR, `enqueueTail`) saem do `AsyncLocalStorage`. Capture o contexto
com `runtime.capture()` **dentro** da request e restaure com `runtime.run()`
— senão `opts()` lê o `.env` e regrava o cache com a config errada.

Para expor uma opção nova: adicione em `SCHEMA` + `defaults()` (chave **curta**,
ela ocupa espaço na URL), consuma via `opts()`, e adicione o controle no cliente
de `/configure` (`src/client/configure/`) — o mapa `KEYS`
(`src/client/configure/keys.ts`) **precisa bater** com o `SCHEMA` do back.

Schema atual (chave curta → campo):

| chave | campo | nota |
|---|---|---|
| `p` | `providers` | jackett / prowlarr / torrentio / demo — `+` também separa lista |
| `q` | `qualities` | |
| `m` / `s` | `maxResults` / `minSeeders` | |
| `q4`/`q1`/`q7`/`q5`/`qs`/`qn` | cotas 4K…unknown | `qn` é balde próprio, não SD |
| `qi` | `maxPerIndexer` | teto global; 0 = sem limite |
| `b`/`bf`/`o` | vagas BR / BR primeiro / só BR | |
| `d`/`a`/`c`/`z` | dublado / preferir dublado / sem CAM / tamanho | |
| `ji`/`ip`/`jl` | indexers / prioridade / limites por id | |
| `ds`/`dk`/`dc` | serviço / chave / só cache | `dk` é `secret` (selo AES) |
| `bu` | `showUncachedBr` | BR fora do cache como P2P |
| `ab` | `autoFetchBr` | |

### Pool global Torrentio (Fase 1)

`src/providers/torrentio.ts` consulta a **API pública** do Torrentio
(`/stream/movie/<id>.json` e `/stream/series/<id>:<S>:<E>.json`) como mais uma
fonte no mesmo balde dos indexers — **sem segmento de config, sem apiKey, sem
debrid**; nenhuma chave do usuário sai do processo. Falha NUNCA derruba a busca:
fail-open (`[]`), com **circuit breaker local** (não é o do Jackett) cujo
timeout é `TORRENTIO_TIMEOUT_MS` e que abre em `TORRENTIO_BREAKER_FAILURES`
falhas seguidas por `TORRENTIO_BREAKER_COOLDOWN_MS`, meia-abrindo depois do
cooldown — só 429/5xx alimentam o breaker; 4xx (inclusive 400) pertencem à
obra/requisição e não provam o host caído. O `fileIdx` que o Torrentio propaga
por stream é **preservado inteiro** no `RawItem` (campo atravessa o pipeline com
`indexer: 'torrentio'`, `tracker` = rótulo após o ⚙️), mas **ainda não é
consumido** no play — nenhum toque em file-selector/HMAC.

Na configuração a fonte é um **toggle específico** (`torrentioToggle` na
configure), jamais um seletor genérico: liga/desliga só a presença de
`torrentio` na chave `p`, preservando base e ordem (jackett/prowlarr/demo vêm
do link salvo ou dos defaults). O `defaults()` só injeta `torrentio` na base
real com `TORRENTIO_ENABLED=true` **e** `TORRENTIO_DEFAULT=true` — o padrão é
`false` desde 2026-09-24 (decisão do operador: instalação nova nasce só com
Jackett; o toggle liga por instalação, e `TORRENTIO_ENABLED` continua sendo o
que desliga a fonte de vez); o modo **demo é isolado** — sem rede, não mistura com o pool e o
toggle sequer é oferecido.

`jackettIndexers` aceita qualquer string vinda da URL — o caminho de busca
valida cada id contra `SAFE_INDEXER_ID` antes de montar a query. Qualidade
desconhecida tem balde próprio (`qn`), separado do SD: as fontes BR não
publicam resolução, e zerar o SD não pode desligar a prioridade brasileira
junto.

`indexerLimits` (`jl`) é um mapa compacto `id:limite` separado por vírgulas —
um card por indexador na página. Id fora do mapa herda o teto global
`maxPerIndexer`; `0` explícito significa sem limite, e o schema só aceita 0..20
(1..20 é o teto por indexador). A cota roda no corte final, na mesma passada da
qualidade; as vagas reservadas BR passam sem serem barradas, mas continuam
contando — a reserva fura o teto, não o amplia.

`indexerPriority` (`ip`) só desempatá no `sortAndLimit` / `dedupeByHash`; não
é ordem de consulta.

Com `RESOLVE_SECRET` definido, a página manda o segmento para `POST /seal-config`
e recebe o `dk` cifrado (`enc.v1.` + AES-256-GCM). Sem o segredo a chave viaja
em texto puro no base64url. URL antiga (chave crua) continua abrindo. Trocar o
`RESOLVE_SECRET` invalida os selos já emitidos — o usuário refaz o install em
`/configure`. O selo protege a credencial, não o acesso: `/configure` e
`/defaults.json` são públicos no Caddy (qualquer um gera install URL nesta
instância). A chave do `.env` continua sem herança anônima se
`DEBRID_ALLOW_ENV_KEY=false`. O token de diagnóstico (`X-Indexer-Test-Token`)
não autentica a página de configurar.

`prefix()` devolve o segmento de config da requisição corrente. A rota
`/resolve` depende dele: o link de play tem que voltar carregando a mesma
config, senão o debrid do usuário some na hora do play.

Ordem das rotas em `app.ts` é significativa: as rotas sem config vêm **antes**
de `app.use('/:userConfig', ...)`, senão `/manifest.json` seria interpretado como
segmento de configuração. Segmento que não decodifica devolve 404 — sem isso,
qualquer caminho de um segmento viraria um manifest válido servindo o `.env`.

---

## Camada de debrid (`src/debrid/`)

Registry de adaptadores; nada no resto do código conhece um serviço específico.
Cada adaptador exporta a mesma forma:

```js
{ id, label, short, cacheCheck, keyUrl, checkCached(apiKey, hashes), resolveLink(apiKey, hash, ep) }
```

**`cacheCheck` é a distinção que mais importa.** Declare com honestidade;
declarar `true` sem endpoint funcional é o pior dos mundos.

| Serviço | `cacheCheck` | Como sabe |
|---|---|---|
| Premiumize | `true` | lote instantâneo |
| TorBox | `true` | lote instantâneo |
| AllDebrid | `true` | `ready` do `/magnet/upload` (o `/magnet/instant` morreu) |
| Real-Debrid | ⚠️ dinâmico | `rdLedger.enabled && rdOracle.available()`. Com as duas, o `current()` do registry devolve `true` num clone; senão `false` (sem consulta; o play adiciona o magnet) |
| Debrid-Link | `false` | idem |

**A ponte nativa (`src/debrid/rust-remote.ts`).** O `wrap()` substitui
`checkCached`/`resolveLink` e, quando o adaptador tem, `accountStatus` por
chamadas à API interna do debrid em `127.0.0.1:8710` (`X-Indexer-Test-Token`;
`DEBRID_INTERNAL_URL`/`DEBRID_INTERNAL_TOKEN` só sobrescrevem o default de
endereço/token). **`501` não é mais "ainda
não portado"**: na checagem devolve `unchecked()` — `cached` vazio e
`complete:false`, que vira `known:false` — porque o prazo da resposta já foi
gasto e, na AllDebrid, repetir a pergunta custaria outro upload real; na conta
sobe `RustWriteError`, sem segunda pergunta ao TS. Só `auth`/`quota`/`rate_limit`
(`isAccountRefusal`, `rust-remote-kinds.ts`) sobem como erro do serviço — recusa
é veredito do debrid, não falha da ponte. Falha sem veredito (fora recusa e
501) conta `rust.debrid.check.unreachable` (uma por checagem) e
`rust.debrid.account.unreachable` (o 501 não conta), e a conta sem veredito
sempre termina em `RustWriteError`. `GET /debrid-status.json`
(`src/routes/diagnostics.ts`) responde **200** com
`{ok:false, reason:'debrid-bridge', error}` nesse caso, e o bloco `general` do
painel (`src/routes/dashboard-status-blocks.ts`, `getAccount`) também não deixa
o erro da conta subir: marca `debrid:false` e os outros blocos seguem.

**Banco de magnets por conta (`src/utils/magnetdb.ts`).** Histórico durável POR
HASH, escopado por serviço+conta (`mag:v1:<lado>:<adapterId>:<sha256(apiKey)>:<hash>`) —
nunca vaza credencial, não cruza contas. `magnetdb.ts` é a fachada de LEITURA
(`forgetBadOf`, `status()`); a família
tem `mag-davail-sweep.ts` (relógio de 10 min da poda nativa de `mag`/`davail`),
`magnetdb-counts.ts` (`MAG_SIDES`/`MagSide` + `isSupportedHash`) e
`magnetdb-inspect.ts` (ações do painel). A ESCRITA saiu do Node: evidência e
agregado são do gateway (`bump_counts`), e a régua de escrita TS ficou
congelada no oráculo (`test/helpers/pipeline-oracle/play/magnetdb-writes.ts`).
Alimenta três decisões da listagem: o
filtro pré-checagem do `applyDebrid` (descarta o que provou estar quebrado,
antes de gastar lote — ou upload, na AllDebrid), o desempate `instant` do
`sortAndLimit` (quem provou tocar na hora sobe acima dos seeders, DEPOIS de
episódio/qualidade/dublado/prioridade — histórico desempata, não reordena) e o
rebaixamento das releases que **mentiram o áudio** (`lie`, ver abaixo — toca,
mas não é o que o post prometia). Regra de ouro: só evidência MEDIDA entra, e
falso negativo (descartar magnet bom) é pior que falso positivo.

- **`alive`** (TTL `MAGNET_ALIVE_TTL`, 7 dias): positivo confirmado na checagem
  de cache ou play que resolveu de verdade no `/resolve`. O atalho do davail
  (resposta toda servida do L1) também renova — mesma evidência, servida da
  memória; sem isso, título muito buscado matava o desempate no meio do TTL.
- **`bad`** (TTL `MAGNET_BAD_TTL`, 24h): ÚNICA origem é o `NoVideoError` do
  `pickFile` — a listagem veio com arquivos e nenhum é vídeo. `null` do
  `resolveLink` NÃO grava: ele cobre "ainda baixando", upload recusado e
  transferência fria na maioria dos adaptadores; condenar por null blacklists
  torrent bom por 24h (pior caso: o próprio autofetch baixa o torrent e o
  banco esconde o resultado pronto por um dia). `WorkPickError`/
  `EpisodePickError` também não — o pack pode servir outra obra/episódio.
  `bad` vence o `alive` do mesmo hash na leitura (precedência do núcleo:
  `state()` devolve um veredito único), senão o instantSet
  empurrava ao topo um hash que o filtro ia cortar.

  **Recusa legal do Real-Debrid NÃO é `bad`.** Um ramo antigo do `rd-warmer`
  marcava `bad` no hash cuja sonda voltava `blocked` (HTTP 451 / error_code 35)
  — o serviço recusando o magnet por infringimento, não um torrent sem vídeo.
  Hoje o ramo `blocked` só alimenta o LEDGER (gravação do gateway,
  `rd_warmer_ledger`; dedupe da sonda + corte
  ternário do `cachedOnly`) e nenhum `bad`. Os bads legados desse ramo são
  recuperados de forma seletiva: o fingerprint é `bad` do adapter `realdebrid` +
  ledger `blocked` no `rdc:v2` (NoVideoError legítimo nunca grava
  `blocked`). A varredura roda uma vez por processo no boot do warmer nativo
  (`scanBlockedRdBads`, idempotente, sem clear amplo nem bump de namespace) e o
  reparo invalida o namespace `streams` uma vez quando encontra dano — as listas
  prontas foram construídas sem esses hashes e não se corrigiriam só apagando o
  `bad`. O índice/raw permanece quente para reconstruí-las. O self-healing por
  entrada continua (`bad+blocked` → remoção física do `bad` via `forgetBadOf`, o
  stream permanece; em `cachedOnly` o corte remove pelo ledger; fora dele volta
  P2P/sem ⚡). Métrica própria: `magnetdb.bad.clearedBlocked` — **não** conta
  como `magnetdb.dropped.bad`.
- **`lie`** (TTL `MAGNET_LIE_TTL`, 7 dias; `MAGNET_LIE=false` desliga): há vídeo,
  mas o play provou release EN num post que prometia áudio PT — origem é o
  `DubLieError` do `pickFile` (a auditoria de áudio), nunca a checagem de cache.
  Não é `bad`: o torrent toca, só que entrega outra coisa. O `lie` torna a
  release **inelegível para a lista**: o hash sai do `instantSet` (não ganha ⚡
  por memória), o merge do
  `dedupeByHash` prefere a listagem limpa ao clone mentiroso do MESMO hash e
  zera o `_dubbed` do vencedor; se o hash continuar marcado `_lied`, o
  `sortAndLimit` o remove antes de `preferDubbed`, prioridade de indexador,
  seeders e desempate ⚡ — com ou sem `dubbedOnly` (a chave `d` do usuário).
  A mesma escrita destrava a retenção
  `adprot` do hash e marca `markLied` no índice de releases (efeitos do play
  nativo, gravados no Node) — o
  post que mentiu uma vez não reconquista a vaga BR pela janela do `alive`.

  **Antes do play, o `dn=` já desmente a PROMESSA** (`dnContradictsDubClaim`,
  `audio-cleanup.ts`): o `dn` é o nome do próprio torrent, e mesmo hash com nome
  de cena EN (`…-KILLERS[ettv]`, `…-RARBG`, grupos de `AUDIO_AUDIT_EN_GROUPS`)
  sem marca PT É aquela release. Em `toStremioStream` isso vira
  `claimContradicted` → `_dubClaim:false` — o item perde a prioridade de dublado
  mas continua na lista e com `_br`; não grava `lie`, não apaga nada (o `lie`
  segue exigindo os arquivos reais). REMUX fica fora (copia as faixas do disco,
  que pode ter PT). Medido no acervo local: 8 de 1.413 posts BR com promessa de
  dublado, 7 mentiras (NerdFilmes True Detective S02: "E01 [1080p DUBLADO]" com
  magnet RARBG/KILLERS no topo da lista) e o REMUX excluído.

A fronteira **bad × dead**: mesmo TTL de 24h, mesmo ponto de filtro
(`applyDebrid`, pré-checagem), origens diferentes — bad é play sem vídeo
(banco de magnets), dead é estado terminal observado no recheck do autofetch
(blacklist própria, `autofetch:v3:dead:`). Manter separados: as evidências são
distintas e as métricas (`magnetdb.dropped.bad` / `magnetdb.dropped.dead`)
separam para o diagnóstico não culpar o lado errado. Unificar só se um
terceiro consumidor aparecer.

**Banco de magnets VIVO (acervo do gateway Rust; a família TS `magnet-bank*`
saiu no corte de 2026-11-01).** Clone PERMANENTE de tudo que o Jackett devolveu
— o site some, o acervo fica. É irmão, não sinônimo, do `magnetdb` acima: aquele
é histórico POR CONTA (`mag:alive/bad/lie`, com TTL e cota), este é o acervo
PÚBLICO por hash, sem credencial, sem TTL, sem cota e sem versão de namespace.
Alimenta duas coisas: a URI rica do play (via `magnetForPlay`, abaixo) e o
fallback quando o indexer falha (Etapa 4). A `magnetForPlay(hash)` (`common.ts`)
lê pela ponte read-only (`bankLookupUriNative` de `magnet-bank-native.ts` →
`adom-napi/src/bank_read.rs`) e cai no `magnetFor` quando o banco está
desligado, não tem o hash ou falha — a leitura nunca derruba o play. Os
adaptadores que mandam URI ao serviço (Real-Debrid, TorBox, Premiumize,
Debrid-Link) seguem usando ela no `resolveLink`/`enqueue`. A **AllDebrid não
usa**: seu `cacheCheck` é upload do HASH, não da URI.

- **Armazenamento do gateway.** SQLite em `data/magnets.db`
  (`MAGNET_BANK_DB_PATH`, default em `DEFAULT_MAGNET_BANK_DB_PATH`, no volume
  `/app/data` — o mesmo do `cache.db`), WAL. O dono do ciclo de vida é o
  gateway (`MagnetBankStore::open`, que roda o `SCHEMA` — CREATE TABLE IF NOT
  EXISTS); o Node NEM ABRE o arquivo: lê pela ponte napi (conexão POR CHAMADA,
  `bank_read.rs`) e pela admin 8711. A fotografia TS das regras puras
  (`inputFromItem`, `isRicherUri`, `parseSeeders`, `hashOf`) vive no oráculo
  `test/helpers/pipeline-oracle/magnet-bank-merge.ts`; a semente de teste
  INSERTa por `node:sqlite` (`test/helpers/magnet-bank-seed.ts`, guard
  `hasNodeSqlite`). A engine TS (`magnet-bank-rows`/`-schema`/`-memory`, com o
  LRU de `MAGNET_BANK_MEMORY_MAX`) e a fachada saíram com a família.
- **Três tabelas.** `magnet` (PK `hash`): `uri` sanitizada, `title`, `size`,
  `is_br`, `dubbed`, `quality`, `seeders_max`, `seeders_last`, `first_seen`,
  `last_seen`, `lied`. `magnet_source` (PK `hash,indexer`): `tracker`,
  `first_seen`, `last_seen`, `seeders_last`. `magnet_work` (PK
  `hash,imdb,season,episode`): `first_seen`, `last_seen`, `passed_filter`.
  `season`/`episode` nulos viram `-1` (parte da PK). Índices por obra e por
  `indexer,last_seen`.
- **Merge (régua viva em `adom-store::magnet_bank_capture`, oráculo
  `magnet-bank-merge.ts`).** `first_seen` é fixo; `seeders_max` é máximo e
  `seeders_last` é a
  última observação (item sem seeders PRESERVA a anterior; `0` é medição);
  `title`/`size` ficam os primeiros não vazios — exceto o título sem episódio,
  que troca pelo que o NOMEIA (`episodeUpgrade`; o botão "EPISÓDIOS 03" da
  NerdFilmes visto antes do parser ler o plural ficava "1ª Temporada" para
  sempre e o acervo o servia em todo episódio); `is_br`/`dubbed`/`lied` só sobem
  (OR, como no índice); a `uri` só troca por outra MAIS RICA (`dn=` ou mais
  trackers) e nunca rebaixa para o magnet padrão; e `passed_filter` NÃO é OR —
  reflete a última observação da obra (a captura nasce 0, o resultado do filtro
  da mesma busca escreve 0/1; captura de FUNDO preserva o existente).
- **`dubbed`/`quality` saem do TÍTULO na captura** (`inputFromItem`, mesma régua
  do `release-index`: em site BR o rótulo Dublado/Dual/Nacional, fora dele só PT
  explícito). O item cru do Jackett não traz os dois campos, e até 2026-09-30
  eles ficaram vazios em 182 mil magnets. "sem resolução" é ausência: no merge
  não bloqueia a qualidade real que chega depois. O acervo antigo é preenchido
  no boot do gateway (`adom-store::magnet_bank_import`, `backfill_classification`;
  a régua TS antiga ficou no oráculo `test/helpers/pipeline-oracle/magnet-bank-backfill.ts`)
  (lotes, idempotente por `quality = ''`): local, 182.161 em ~2 min no volume do Windows, 50.661
  dublados em 120 mil BR. É a PROMESSA do post — a lista servida reclassifica
  pelo título de todo modo, então isto muda o dado guardado, não o stream.
  A busca das pendentes usa o índice PARCIAL `magnet_quality_pending`
  (`WHERE quality = ''`): sem ele todo boot varria a tabela inteira de forma
  síncrona — local (330 MB, volume do Windows) o addon ficou ~5 min sem
  responder nem o manifest para classificar 16 magnets (2026-10-01).
- **`lied` é GLOBAL.** A união de `mag:v1:lie:` de QUALQUER conta promovia o
  hash no merge (`magnet-bank-lie.ts`, fixture da captura TS) — o módulo saiu
  no corte; a promoção do `lied` no merge é do gateway
  (`magnet_bank_capture`) e a evidência por conta continua só no `mag`. `bad`
  por conta NUNCA é lido aqui.
- **Captura total, NATIVA.** O fim do tail da busca grava a leva
  (`capture_items`; regras em `adom-store::magnet_bank_capture`): entra tudo
  que tem hash — inclusive hit do cache bruto. Item de CONTA (`fromAccount`),
  de FALLBACK (`fromFallback`) e FOTO do índice (`fromSnapshot`) ficam de fora.
  A escrita é transação por lote (`magnetbank.upsert`) e a busca NUNCA espera o
  disco (fila do gateway; `magnetbank.queue.dropped` no estouro
  `MAGNET_BANK_QUEUE_MAX`).
- **Obra da release.** `release-work.ts` (`releaseWorkTargets`) espelha o
  `destinoDe` do índice: o pack de temporada achado na busca de um episódio fica
  recuperável para a temporada inteira. A obra do PEDIDO só entra quando a
  release cabe nela (`releaseFitsRequest`, título×`dn=` pela mesma
  especificidade): os indexers BR buscam só o nome da série e devolvem todas as
  temporadas, e gravar tudo no pedido deixou 217 de 419 works de OUTRA
  temporada no True Detective S01E01 (2026-09-24). Release de outra obra vai
  para a dela. O fallback repete o teste ANTES dos tetos
  (`fallback.items.cut.episode-mismatch`), o que também neutraliza as linhas
  legadas. A captura nativa (`capture_items`, no fim da busca) grava o
  `passed_filter` de `magnet_work` — é o filtro de TÍTULO, não o de episódio;
  a marcação avulsa (`markBankFilterOutcome`) saiu com o hook TS.

**Fallback do acervo (Etapa 4).** (Registro histórico: desde o F4.4 a
reserva é do orquestrador Rust e o TS abaixo saiu do `src/`.) O então
`live-indexer-state.ts` (apagado na F3) acompanhava o
`onQueryResult` das consultas PRINCIPAIS do Jackett (a varredura pt-BR e o
caminho de fundo ficam de fora, de propósito): `error`/`breaker`/`source` marcam
o indexer como falho e **pendente NO PRAZO também conta como falho**; quando a
resposta tardia chega (mesmo `[]` válido), o indexer sai do conjunto e o
fallback dele deixa de ser injetado. O ramo `/all` não tem falha por indexer e
emite o evento sintético `*all*`; em erro/pendente, `allFailed` deriva os
candidatos das SOURCES do banco para a obra — nunca de uma config vazia.

**Vazio suspeito.** O `onQueryResult` também publica `relevant` — quantos
itens daquele indexer passaram no filtro de título da obra (o Jackett mede
com o `matchContext`; o Mico, idem). Resposta válida com `relevant: 0` não é
falha (`hasAnyFailure` continua só com falha provada), mas marca o indexer em
`suspectIndexers()`: é o sintoma do site BR que trocou de domínio/layout e
passou a responder vazio (ou a homepage) sem erro. `needsFallback()` = falha
OU suspeito, e é ele que decide consultar o banco e manter a reserva no
`search-late-promoter`. O suspeito é coberto SÓ com `passed_filter=1` daquele
indexer para a obra (acervo que uma busca viva já validou), nunca com o
palpite do site; qualquer resposta com item relevante na mesma coleta desfaz a
suspeita, e a foto instantânea de indexer suspeito segue 📦. Métrica
`fallback.items.suspectEmpty`.

`collectFallbackForBuild` (chamado no `finish` do `search-orchestrator`; o TS
saiu do `src/` depois do F4.4, a reserva é do orquestrador Rust) só
consulta o banco quando o estado vivo aponta falha ou vazio suspeito. Em filme alvo é a obra raiz;
em série são até três alvos — o episódio pedido, o pack da temporada e a série
completa —, a mesma cobertura que o `release-work.ts` gravou. A leitura filtra
pelas FONTES dos indexers falhos antes do `LIMIT` (sem `allFailed`) e ordena
`passed_filter DESC, last_seen DESC`: a janela por recência enchia de globais
recém-vistos e o site BR devolve a franquia inteira para a busca — no Star Trek
Into Darkness (2026-09-24), 339 obras, nenhum BR entre as 80 lidas, e 102 posts
de outra obra Star Trek contra 4 do filme. `passed_filter` só ORDENA; o build
refiltra. As travas:

- **Vivo vence sempre:** hash presente no lote vivo é cortado ANTES do build,
  independentemente de seeders; o lote tardio reconstrói sem a reserva daquele
  hash.
- **`passed_filter` não é elegibilidade:** `1` é dado auxiliar; o item sempre
  passa pelo filtro de título ATUAL no `buildStreams`.
- **Mesma validação, sem bypass:** o item entra pelo MESMO `buildStreams`
  (título/episódio/multiobra, `mag` bad/lie, debrid, cotas, `MIN_SEEDERS`) — a
  reserva só acrescenta o selo e a origem.
- **Zero auto-perpetuação:** `fromFallback` é excluído da captura do banco, do
  `releaseIndex.record`, do warmer e da auditoria de áudio. A reserva não
  realimenta o acervo que a originou. **Exceção do Chupim** (2026-10-01): a
  reserva ELEGÍVEL (`fallbackFetchable` → `_fallbackFetchable`: linha com
  `passed_filter=1` ou fonte index-only — o mesmo critério do instantâneo)
  entra nos candidatos/pools do autofetch (`fallbackBlocked`, em
  `autofetch-pools.ts`). Motivo medido: o índice guarda 2.000 obras contra
  ~27 mil raspadas, então o dublado dos sites index-only só chegava à lista
  como reserva e nunca era baixado — com "só cache" ficava invisível para
  sempre (Show Bar 1080p DUAL, tt0200550), com o aviso prometendo "reabra em
  alguns minutos". O aviso agora só promete quando há download em curso
  ("⏳ Baixando BR dublado no debrid"); sem download, diz só que está fora do
  cache.
- **Seeders reais:** o número medido (`seeders_last`) atravessa inteiro e é o
  que ranking e `MIN_SEEDERS` usam — o `~` é só exibição.
- **Selo:** `📦` e `👤 ~N` no `name`/`title` (`stream-display.ts` e
  `search-names.ts`); `_fromFallback` é marca INTERNA e sai em
  `applyNoticeOrigin` antes do protocolo.
- **TTL curto:** lista com reserva é `partial` (o handler responde
  `cacheMaxAge: 0`) e é cacheada por `FALLBACK_STREAMS_TTL` (default 120s) —
  nunca acima do `CACHE_TTL`; `CACHE_TTL <= 0` não grava. A próxima abertura
  reconsulta o vivo.

Knobs: `MAGNET_BANK` (kill-switch), `MAGNET_BANK_DB_PATH`,
`MAGNET_BANK_QUEUE_MAX`, `MAGNET_BANK_MEMORY_MAX` (teto de linhas da engine de
memória; default 20000, mínimo 1), `MAGNET_BANK_STATUS_TTL_MS` (memo do painel,
default 60s), `MAGNET_BANK_FALLBACK`, `MAGNET_BANK_FALLBACK_MAX` (1..40, por
indexer), `MAGNET_BANK_FALLBACK_GLOBAL_MAX` (1..500) e `FALLBACK_STREAMS_TTL`.
Métricas: `magnetbank.engine.sql|memory`, `magnetbank.upsert`,
`magnetbank.queue.dropped`, `magnetbank.memory.evicted` (despejos LRU, só na
engine de memória), `magnetbank.flush.failed`, `fallback.error`,
`fallback.items.injected`, `fallback.items.cut.<motivo>`
(`lied`/`no-hash`/`episode-mismatch`/`live-dedupe`/`no-source`/`cap-indexer`/`cap-global`) e
`fallback.indexer.<id>` (cobertura por indexer). No `/stream-trace.json` a fase
`fallback` tem stage e motivo próprios.

**Painel (aba Magnets + Saúde).** O card "Banco de Magnets Vivo (Jackett)"
(`view-magnet-bank.ts` sobre `bank-model.ts`) lê o bloco `magnetBank` do
`/dashboard-status.json` — totais (`magnets`/`sources`/`works`), engine
(`SQLite`/`MEMÓRIA`/`DESLIGADO`), fila, a quebra por indexer e, na engine de
memória, `memoryMax`/`memoryEvictions` —, e a busca
read-only `magnet-bank-search` (hash de 40 hex OU substring de título; vazio =
recentes; teto de 100) mostra URI copiável, fontes, obras e o selo de `lied`. É
separada do `magnet-summary` (estoque por conta). O card traz um aviso explícito
da engine: **MEMÓRIA com teto de N magnets · despejos desde o boot** (destaque
de atenção) versus **SQLite permanente — sem teto e sem despejo**; o
`memoryMax`/`memoryEvictions` do bloco é o mesmo dado. O status é MEMOIZADO por
`MAGNET_BANK_STATUS_TTL_MS` (60s) e invalidado a cada escrita efetiva (e a
qualquer eviction), então o
poll repete a mesma foto sem pagar `COUNT/MAX/GROUP BY` por ciclo. Como a
captura escreve o tempo todo, na prática quase todo poll recalcula — e o cálculo
é SÍNCRONO, trava o addon junto. Por isso a quebra por indexer conta `COUNT(*)`,
não `COUNT(DISTINCT hash)` (a PK `(hash, indexer)` torna os dois iguais): 958 ms
→ 67 ms na VPS, 37 s → 7 s no volume do Windows. Na aba Saúde,
cada indexer mostra `MEM N` (`fallback.indexer.<id>` acumulado desde o boot) — é
HISTÓRICO de cobertura, não o estado online.

**Cópia de segurança do banco (card na aba Magnets).** `GET /magnet-bank-export`
devolve o acervo inteiro num `.ndjson.gz` (cabeçalho `{"t":"meta","format":
"adom-magnet-bank","v":1}` + uma linha por magnet/fonte/obra, `t`=`m`/`s`/`w`) e
`POST /magnet-bank-import` recebe o mesmo arquivo e **MESCLA** — nunca substitui
(decisão do operador, 2026-09-29): datas nas pontas, seeders máximos,
`is_br`/`dubbed`/`lied` só sobem, URI só troca por outra mais rica; importar de
novo não muda nada e nada local é apagado. O caso de uso é pane de disco na VPS
e levar o acervo da VPS para o Docker local. Travas
(`src/routes/magnet-bank-transfer.ts` + `src/utils/magnet-bank-transfer.ts`):
mesmo token no header, mas **fora do gate de diagnóstico** (que admite uma
operação por vez — segurá-lo minutos deixaria o poll do painel em 429) e com
trava própria (uma transferência por processo, a segunda é 409); fora do
`/dashboard-action.json` (JSON de 4 KB) porque é arquivo em fluxo; cabeçalho
obrigatório (arquivo de outro formato/versão é 400 sem gravar nada); registro
validado linha a linha (hash, `imdb`, URI que não é `magnet:` vira vazia) e
fonte/obra sem o magnet é rejeitada em vez de virar órfã; teto de bytes
DESCOMPACTADOS `MAGNET_BANK_IMPORT_MAX_BYTES` (2 GiB). O import grava em lotes
de 200 magnets (uma transação cada) e devolve a vez ao event loop entre lotes:
medido no Docker do Windows (volume montado, fsync lento), lote de 500 travava
o processo até 647 ms. Números reais (2026-09-29): 41 mil magnets = 9 MB de
arquivo, export em 3–13 s; import do mesmo arquivo em 3,4 s em disco do
container e ~45–55 s no volume montado do Windows, com a busca ao vivo
respondendo durante (2,5 s contra 1,6 s sem import). Lote já gravado fica se a
importação falhar no meio — a mescla é idempotente, reimportar termina.

Limitações honestas: o contador `MEM`/`fallback.indexer.<id>` zera no restart; o
banco cresce para sempre (sem TTL/cota — é acervo, por desenho) e vive no volume
`/app/data`, então o rebuild do container o preserva; a engine de MEMÓRIA
(fallback) é limitada por `MAGNET_BANK_MEMORY_MAX` e pode despejar o mais
antigo; e `pending` no prazo pode
ativar o fallback por um instante — a resposta tardia do indexer derruba a
reserva dele na reconstrução, mas uma lista já servida com reserva fica
parcial/curta até a próxima abertura. Validar localmente:
`npm run build && npm test` (`test/magnet-bank*.test.ts`,
`test/dashboard-magnet-bank.test.ts`, `test/painel-magnet-bank.test.ts`) e, com o
servidor de pé, `magnet-bank-summary`/`magnet-bank-search` na aba Magnets.

Kill-switches no `.env`: `MAGNET_DB=false` desliga o banco inteiro;
`MAGNET_ALIVE_TTL=0`, `MAGNET_BAD_TTL=0` e `MAGNET_LIE_TTL=0` desligam cada lado;
`MAGNET_LIE=false` fecha só a gravação/leitura do `lie` sem tocar em alive/bad.

**Alive como cache no degradado (`DEBRID_ALIVE_AS_CACHE`, default `false`).**
Evolução da sessão de limpeza de 2026-08-30, implementada em
`src/providers/debrid-pipeline-steps.ts` (gancho `enrichInstantWithoutCacheCheck`,
que o núcleo chama para todo adaptador). O problema que ela ataca: na AllDebrid
a checagem é upload, e quando ela degrada (prazo estourado, lote que não voltou,
hash omitido na resposta) a lista perde o ⚡ de hashes que o banco provou vivos
há menos de 7 dias. Com o knob ligado, `mag:alive` pode virar ⚡ **apenas** quando
a `cacheCheck` degradou ou omitiu aquele hash E nenhum `davail` `0` fresco o
contradiz (o veto do negativo só vale com `availNegTtl > 0` — 0 desliga a
leitura/escrita negativa por contrato). Vale para TODO adaptador com
`cacheCheck` (AllDebrid, Premiumize, TorBox e o RD dinâmico quando degradado —
sem escrever no ledger, e o `blocked` continua purgado depois da inflação). Métrica
própria `debrid.instant.fromAliveAsCache` (distinta do histórico legado RD/DL).
As travas do desenho não são negociáveis:

- a checagem viva continua autoridade: o que ela medir na busca vale sobre a
  memória — positivo confirma, negativo derruba o atalho;
- o atalho **não** satisfaz `accountKnown`/`debridKnown`, nem habilita o corte
  `cachedOnly`, nem trava o autofetch, nem conta na medição ⚡ do sampler F3 —
  esses consumidores exigem evidência medida, não memória com TTL;
- play que se apoiou no atalho e voltou não-ready grava negativo de 120s no
  `davail` (o mesmo `DEBRID_AVAIL_NEG_TTL`): o erro do atalho custa uma janela,
  não 7 dias;
- não é ledger eterno: o atalho morre com o TTL do `alive` e **não** estica
  `DEBRID_AVAIL_POS_TTL` — esticar o positivo foi a alternativa rejeitada,
  porque a AllDebrid recicla inativos em ~3 dias e um `1` velho mentiria para
  sempre.

**Retenção durável do acervo BR (`adprot:v1`, `src/debrid/protected.ts`).** O
`held` volátil morre no restart e é liberado no ready — sozinho, ele deixava o
`dropReady` da busca seguinte apagar da conta justamente o BR dublado que o
autofetch subiu (o conteúdo caro de aquecer, sem cache no serviço). A camada
durável grava `{acceptedAt, readyAt}` por `adapter:conta:hash` (AllDebrid,
TTL ~10 anos, cota `adprot: 2000`) **só** quando o enqueue do pool `br`
real (`_br`+`_dubbed`, não `_lied`) é aceito — `any`/`seeds` nunca entram.
`dropReady`, `dropUncached` e `resolveLink` não-pronto consultam
`isCleanupProtected` (volátil OU durável) e contam
`debrid.cleanup.protectedBrSkipped`; as varreduras NATIVAS leem o MESMO
registro do `cache.db` (a varredura de não-dublados inicialmente só saía pelos
holds). A retenção **não é eterna cega**: a varredura nativa de mortos remove
estado terminal (unprotect antes do delete), `pruneMissing` cata registro de
hash que saiu da conta, o `DubLieError` do play destrava a liberação, e o
`reconcile` da posse — hoje NATIVO (`al_sweeps`), não mais agendado pelo TS —
destrava pending mais velho que o settle (`autoFetchTtl`) e acervo pronto que
regrediu a não-pronto. Kill-switch: `DEBRID_AUTO_FETCH_PROTECT_BR=false`
(restaura a limpeza sobre registro retido).

**Panorama no painel** (`/dashboard-status.json` → `magnetdb`): além dos
totais, o status agrega **por adapter** (`byAdapter`) os tamanhos de
alive/bad/lie e o TTL médio restante de cada lado (com o qualificador de base
`ttlRemainingBasis`, ver abaixo), e mostra a **taxa ⚡**
(`debrid.check.cached` / `debrid.check.hashes`). Ambos contam exclusivamente
hashes enviados à rede: o numerador são positivos de resposta completa, e o
denominador são consultas reais. Hit local de `davail` fica separado em
`davail.servedHashes`; nunca entra na taxa, que assim não ultrapassa 100%.

**Contadores duráveis O(1) (`mag_meta:v1`).** As contagens por adapter/side do
GATEWAY vêm de um único agregado (`mag_meta:v1:counts`, cota 1) com UM escritor
— o GATEWAY, que sobe os deltas O(1) pela régua `bump_counts`
(`rust/crates/adom-index/src/magnet_meta.rs`) nos marks do play, do tail e da
checagem. O Node NÃO grava e (fechamento do mag, 2026-11-01) NÃO LÊ: a amostra
dele não enxergava os bumps do dono e regravá-la os apagava — a AMOSTRA que
restaurava o agregado com sentinela de divergência (`ensureCountsLoaded`,
`ttlRemainingBasis`, `_origem`) saiu INTEIRA, junto com o hook `cache.onForget`
que alimentava seu decremento (só a telemetria `usageByNamespace` do L1
sobrou). O `status()` do painel RECONTA O FÍSICO a cada leitura pela ponte
(`summary`/`liveCount` em `magnetdb.ts`): contagens e restante de TTL são
sempre o que está no núcleo agora — a deriva medida em produção (agregado
dizia 77 `alive` com 190 chaves, adapter sumido) fica impossível por
construção. O reconto é O(namespace `mag`): medido em 50 mil chaves (cota
cheia do namespace), 29,6 ms, a cada leitura — nunca no caminho de busca e sem
gravar de volta (o dono é o gateway); `status()` segue O(adapters). Aceitável
na cota atual — **remedir se a cota `mag` crescer**. Os contadores de
*eventos* (`magnetdb.*.set`, `dropped`) são do processo e a escrita que os
inflam saiu — ficam em 0, porque quem grava a evidência é o gateway. A limpeza
de `bad` do painel usa o `forgetBadOf`: remoção FÍSICA no núcleo por par
(adapter, hash), em todas as contas, sem tocar o agregado — a próxima leitura
já nasce recontada.

**Ações do banco no painel** (`POST /dashboard-action.json`, atrás do mesmo
token): `magnet-inspect` e `magnet-summary` são leitura; `magnet-clear-bad` é
destrutiva (entra em `DESTRUCTIVE_ACTIONS`, exige `{"confirm": true}`) e apaga
só o lado `bad`, preservando `alive`/`lie` do mesmo hash. Todas leem a PONTE
NATIVA (`magnetState().entries`/`summary` — sem namespace `mag` no L1, nenhuma
query síncrona no SQLite do processo), com teto de **100 itens** por
resposta/passagem (default 50) e filtros `adapterId`/`side`/`hash` validados
(valor inválido é 400, não ignorado em silêncio). O `clear-bad` é idempotente:
repetir devolve `cleared: 0` — o `forgetBadOf` reporta a remoção física do par
(e reporta a vencida ainda não podada se chamado direto por hash: a enumeração
ignora vencida, quem a apaga é o `sweep` do relógio). A lógica mora em
`src/utils/magnetdb-inspect.ts` e os handlers em
`src/routes/dashboard-actions-magnet.ts`. Segurança de payload: o parse das
chaves `mag` é **um só**, em `src/utils/magnetdb-counts.ts` (`008eecd` removeu
a segunda cópia que o inspect mantinha — divergiria em silêncio na próxima
versão do namespace), e **descarta o digest da conta** (`accountScope`) na
origem — nenhuma resposta expõe apiKey, scope nem a chave completa; o hash
devolvido é o de conteúdo (40-hex).

AllDebrid **mede** ⚡, mas a consulta é um upload e **não é abortável**
(`abortSafeCacheCheck: false`). A corrida da resposta não cancela o trabalho:
abortar depois do upload perderia os ids necessários para a limpeza.

`debrid.checkCached()` devolve `{ cached, known, unusable? }`:

- `known: true` → dá pra confiar; cacheados ganham ⚡ e o filtro `cachedOnly` vale.
- `known: false` → **não é "nada em cache"**. Todos os streams passam pelo
  debrid, sem ⚡ nos não-confirmados, e `cachedOnly` é ignorado. O passe tardio
  tenta de novo (`needsFullRefresh`) e regrava o cache com o ⚡ quando a
  consulta completa.
- `unusable: { reason }` → o serviço não vai funcionar agora, por um motivo que
  só o usuário conserta. A lista volta como **P2P**.

Confundir os dois primeiros esconde a lista inteira. Foi por isso que `batched()`
(em `common.ts`) **propaga o erro quando todos os lotes falham**: token inválido
retornando "nenhum cacheado" com `cachedOnly` ligado zerava o resultado sem
nenhuma pista do motivo.

`partial:false` **não** prova que o debrid foi perguntado. A entrada do cache
carrega `debridKnown`. Sem esse campo o passe tardio promovia a lista sem ⚡ a
completa e o refresh desistia — raio nenhum pelo `CACHE_TTL` inteiro.
Entrada antiga sem o campo cai em `false` de propósito e paga uma checagem.

**Serviço inutilizável ≠ serviço instável.** Duas condições não são
transitórias e chegam à tela do mesmo jeito — o ⚡ some de TODOS os streams:

| `reason` | Como aparece | Conserto |
|---|---|---|
| `auth` | `AUTH_BAD_APIKEY` (AllDebrid responde com **HTTP 200**), 401/403 nos outros | chave nova + refazer a URL de instalação |
| `quota` | `Magnets limit reached (1000 accross all tabs)` | apagar magnets: `node dist/scripts/magnets.js` |

As duas barram o `/magnet/upload`, que é como a AllDebrid **checa cache** e
**resolve o play**. Prometer debrid nesse estado entrega uma lista em que nenhum
play funciona, então `applyDebrid` devolve os streams como torrent puro e o log
diz qual é o conserto. Elas também não pedem `needsFullRefresh`: como o conserto
é manual, revalidar a cada request só refazia Jackett + resolvers BR para chegar
na mesma lista (7s por busca, cache nunca assentando). Autofetch também não
roda — enfileirar download numa conta que recusa upload só gera erro em série.

Causas **misturadas** (um lote com auth, outro com timeout) não afirmam nada e
caem no genérico — classificar pela primeira faria a lista virar P2P por engano.

**A checagem SUJA a conta — e por isso ela também limpa.** Na AllDebrid não
existe consulta de disponibilidade (o `/magnet/instant` foi removido), então
checar cache é dar `/magnet/upload` de verdade em todos os hashes da busca.
`dropUncached` remove os que voltam não-prontos e `dropReady` remove os que
voltam prontos — sem o segundo, cada busca deixava dezenas de magnets na conta
para sempre (2300 em quatro dias, até estourar o teto e derrubar a checagem
inteira). Apagar o pronto é seguro: o cache é do SERVIÇO, não da conta, e o
play reenvia o hash na hora.

Três coisas nunca entram na limpeza por busca: o hash do autofetch
(`protected.ts`), o que **já era do usuário** (`knownBefore`) e, enquanto o
inventário não carrega, **ninguém** — o `null` é o fail-safe. Como o
`/magnet/upload` é idempotente e a resposta não diz se criou ou reaproveitou
(`{magnet, hash, name, size, ready, id}`, sem data), o adaptador inventaria a
conta uma vez por processo.

O fail-safe vale para as **duas** listas. O `dropDownload` não o tinha: ele
apagava por `!skipCleanup` apenas, sem consultar o snapshot — magnet que o
**usuário** pôs para baixar era removido pela nossa checagem de cache. Hoje as
duas passam pela mesma regra (`preexistentes && !has`; `null` nunca autoriza), e
por isso o snapshot é adquirido quando **qualquer** das duas limpezas está ativa,
não só o `dropReady`: desligar uma não pode desligar a autoridade da outra.

Distinguir **decisão** de **supressão** importa no diagnóstico. Não apagar
porque o snapshot prova que é do usuário é uma decisão; não apagar porque o
snapshot não chegou (primeira checagem do processo, refresh em voo) é falta de
autoridade — a rodada não decidiu nada, e o hash fica na conta sem que ninguém
volte para buscá-lo. O segundo caso conta `debrid.drop.suppressedReady`
separado. Somar os dois num número só foi o que escondeu o vazamento por
semanas.

**Posse durável (`adsub:v1`).** `submitted` era `Map` em memória: sumia no
restart, e o snapshot seguinte lia `/magnet/status` e classificava **tudo que
estivesse na conta** como acervo do usuário, imune ao `sweepUndubbed`. Como o
container reinicia a cada deploy, *o addon lavava a própria sujeira como acervo
do usuário a cada deploy* — a conta saiu de ~0 para 904 magnets em 8 dias com o
autofetch gateado. A etiqueta agora é persistida (TTL 7d,
`ALLDEBRID_SUBMITTED_TTL_MS`) e só com **prova de criação** (hash ausente do
snapshot): posse mal atribuída autorizaria apagar acervo, então a etiqueta se
recusa a existir na dúvida. É purgada quando o magnet sai de verdade da conta —
falha de delete não purga, porque o magnet continua lá e continua sendo nosso.

**Anti-reenchimento (`adrm:v1`).** A limpeza deletava e não registrava nada,
enquanto a memória de cache dura 900s (`availPosTtl`): 15 minutos depois, a
busca seguinte re-subia o mesmo gringo para checar cache e a conta reenchia com
o que acabara de sair — limpeza virava esteira. O marcador (TTL 3d,
`DEBRID_REUPLOAD_BLOCK`) é gravado **só** por deleção intencional bem-sucedida e
tira o hash do `/magnet/upload`. Deliberadamente **não** é um `davail=1` eterno:
ele não toca o ⚡, então não mente quando a AllDebrid reciclar. Nunca bloqueia
play explícito.

**Reconcile da posse.** Sobra um canto que nenhuma varredura pegava: hash
etiquetado como nosso que a limpeza da própria checagem **não alcançou** (lote
que estourou o prazo, delete recusado com 503, hash omitido no eco do upload).
Ele não está morto (escapa do `sweepDead`) nem provado estrangeiro (escapa do
`sweepUndubbed`), e ficava pronto na conta para sempre. O `reconcile` varre
exatamente esses, disparado pela checagem — que é quem deposita e quem limpa.
**Depois do corte do TS ele é NATIVO** (o `alldebrid-reconcile.ts` foi apagado):
quem monta o plano e aplica é o agendador do gateway (`al_sweeps`), atrás do
gate `DEBRID_AL_SWEEP_APPLY`. As sete regras de seleção valem **em conjunção**,
e a que menos se adivinha é o anti-re-add: `uploadDate` **posterior** à etiqueta
significa que o usuário readicionou o hash depois, e aí ele nunca sai; sem
`uploadDate` também não sai. Ausência de dado nunca autoriza remoção, aqui como
no resto.
Aplicação: só com `DEBRID_AL_SWEEP_APPLY=on` (default do código OFF; compose ON)
— por apagar pronto sem eco da busca, a rodada nasce read-only.

Lixo que a limpeza por busca nunca alcança (magnet morto que ninguém pesquisa)
é a varredura periódica `sweepDead`, hoje **nativa** (`al_sweeps`). Ao contrário
do `dropReady`, ela **não** poupa o inventário do usuário: estado terminal não é
escolha de ninguém. Sem isso, mortos ocupam vaga até a AllDebrid recusar até
o `/magnet/delete` com 503.

Lixo **tocável** tem a própria varredura: `sweepUndubbed` (também **nativa**,
com defaults próprios — 7 dias de idade e teto de 100 por rodada) remove magnets
cujo título o `foreignVerdict` **condena** — prova positiva de idioma
estrangeiro (a lista mínima `hasExplicitForeignAudio`) ou grupo de cena EN sem
dublagem declarada. O critério já foi o balde `lixo` do `audioBucket` e foi
aposentado: ausência de
marca PT condenava qualquer release nórdica e a conta inchou. Por apagar
conteúdo que toca, as travas andam juntas — idade mínima, `held`, inventário
`knownBefore` — e inventário frio pula a rodada inteira (mesmo fail-safe do
`dropReady`). O balde `lixo` continua sendo a mira do CLI `clean-undubbed`, que
o operador roda à mão.

Para comparação: o Comet/StremThru na AllDebrid **não mede** nada (o
`/magnets/check` devolve palpite de base colaborativa) e só toca a conta no
play, sem remover depois. O nosso ⚡ é medido; o preço é essa limpeza.

**Verificador (`/debrid-status.json`).** Encher a conta é invisível até estourar,
e aí o sintoma não aponta para a causa. O endpoint mostra a ocupação antes disso,
atrás do mesmo token do diagnóstico. Com a config na frente
(`/<config>/debrid-status.json`) ele usa a chave **daquela instalação** — que é
a que o app manda, e pode ser diferente da do `.env`. Acima de
`DEBRID_ACCOUNT_WARN_TOTAL` (800 magnets) ele devolve `warn: true` e registra
aviso. Premiumize usa `limit_used` (aviso em `DEBRID_ACCOUNT_WARN_LIMIT_USED`,
default 0.8); TorBox conta o `mylist`. Rate limit (`rate_limit_reached`) chega
como `reason: rate` — transitório, a lista **não** vira P2P. Na AllDebrid não
existe percentual: ela tem dois tetos que não batem entre si (30 "ativos" na
doc oficial, 1000 na mensagem de erro real) e nenhum é consultável — a versão
anterior dizia "231% ocupado" para uma conta que respondia normalmente.

**Painel (`/painel`).** A superfície operacional interativa substituiu o
dashboard legado (`/dashboard`). A página é pública e estática, com cliente ESM
nativo em `src/client/painel/*.ts` (Preact vendorizado); os dados vêm de
`/dashboard-status.json` e as ações de `POST /dashboard-action.json`, ambos
atrás do mesmo token de diagnóstico — só no header `X-Indexer-Test-Token`,
`?token=` nunca autentica. O status consolida serviços, métricas, cache, debrid
e resolvers para as abas montarem (Saúde, Conta Debrid, Gate, Colhedor,
Sonda BR, Chupim, Cache, Limpeza, Magnets e Diagnóstico — dez ao todo); a
configuração ao vivo do Chupim e do Colhedor, as rotinas de
catálogo/limpeza/magnets e o diagnóstico (teste de indexadores, validação de
chave e leitura do `stream-trace`) moram nessas abas. O diff do gate é
navegável ponta a ponta: cada chave traz o dono (`owner`/`fieldOwner` no bloco
`gate`, derivado da config que listou o override) e o clique abre a aba
Chupim/Colhedor e foca o `cfg-field` correspondente. Os
atalhos `/autofetch` e `/harvester` (e as variantes `/:userConfig/...`)
redirecionam 302 para `/painel#chupim` e `/painel#colhedor`. As rotas de backend
mantêm o nome histórico (`/dashboard-status.json`, `/dashboard-action.json`,
`src/routes/dashboard-actions*.ts`) e o `dashboard-tokens.css` segue na
allowlist dos assets. As duas ações de estado (`clear-cache`,
`sweep-dead`) são **globais**: agem sobre o estado do operador inteiro, não
sobre a config de uma instalação — limpar o cache esfria a instância toda de
uma vez.

A saúde da conta no painel sai de uma consulta com **memo curto**
(`DEBRID_DASHBOARD_ACCOUNT_TTL_MS`, default 60s; 0 desliga) e coalescing: abas
concorrentes dividem a mesma leitura — na AllDebrid consultar saúde É um
upload, e N abas em rajada empurravam a conta para o rate limit que o painel
existe para diagnosticar. Falha transiente (rate/timeout) também entra no memo,
mas nunca fica congelada além do TTL; o corpo viaja com `fetchedAt`/`cached`
para a página mostrar a idade da leitura. A evidência que já vinha na resposta
(conta `ok:false`, catálogo indisponível, breaker aberto, processo morto) agora
é **visível**: banner persistente com `reason` + `fix`/`hint`, que some sozinho
quando a rodada volta saudável, e o pill combina o status declarado com o pior
estado local — `auth`/`quota` derrubam para erro, `rate`/`timeout` ficam em
atenção. Um "online" declarado não pode mais abafar um `ok:false` da mesma
resposta (era o buraco que escondia o incidente de 2026-08-30).

`POST /dashboard-action.json` também aceita `debrid-account-test` (Fase 1 do
debrid configurável): valida `{service, key}` contra o registry e consulta a
saúde daquela chave **sem memo, sem persistir nada e sem trocar config de
instalação** — é diagnóstico de credencial ANTES de salvar, não aplicação dela;
por isso não é destrutiva (não pede `confirm`). O payload nunca contém a chave:
só `last4` e 8 chars do fingerprint, campos do status por allowlist fechada, e
mensagem de erro de terceiro mascarada porque ela pode ecoar a credencial.
`GET /test-resolver.json` testa um resolvedor BR embutido **direto** (`?id=`,
`?q=` opcional; teto `RESOLVERS_PROBE_TIMEOUT_MS`, default 25s, mínimo 1s) pelo
mesmo caminho do card Cardigann, sem passar pelo Jackett — separa "o site
caiu" de "o Jackett caiu". De propósito não toca `indexerStatus` nem o breaker
(medida avulsa não abre circuito); o último probe vive em memória, por
instância de app, e aparece no card do resolver no `/dashboard-status.json` —
ausente significa "nunca medido neste processo", não medição falha.

**Funil por item (`/stream-trace.json`, P5).** Responde "por que aquele stream
sumiu?" sem refazer a busca: o ledger observacional viaja **dentro** da entrada
`streams:v21`, a rota é só leitura (`getWithStale`), e o recompute offline
explica entrada sem trace com peeks quiet (idx/raw/inventário). Live
(`mode=live`) só TorBox/Premiumize via método cru do adaptador — AllDebrid é
hard-block (`ad-hard-blocked`: consulta = upload e detona limpeza); RD é
recusado (`rd-live-refused`). Kill-switch `STREAM_TRACE=false` desliga captura,
leitura, recompute **e** live. A leitura do funil continua em
`/stream-trace.json`, consumida pelo cliente do `/painel` (`fetchStreamTrace`
em `src/client/painel/api.ts`) e pelos modelos de `diagnostico-model.ts`.
Detalhe operacional e contratos: Fase 9 do
`PLANO_MELHORIAS.md`. O ledger ganhou também o campo `chupim` — resumo do
autofetch da build (pool/seeds/sonda), documentado na Fase 7 do Chupim abaixo.

Para adicionar um serviço: crie o adaptador, registre em `ADAPTERS` e pronto —
`SERVICES` alimenta o seletor da página automaticamente.

**Paridade Real-Debrid (fases F1–F5).** O RD aposentou o
`/torrents/instantAvailability` (erro `37`), então o `cacheCheck` passou a ser
**dinâmico** em vez de `false` fixo. Três módulos próprios em `src/debrid/`
sustentam isso:

- **`rd-gate.ts` — governador único de escrita, por conta.** Serializa o
  `addMagnet`/escritas (concorrência 1) com filas por prioridade
  `play > cleanup > autofetch > probe`. AIMD no intervalo entre admissões: 429
  dobra o gap e, com `Retry-After` no erro, honra o cooldown sugerido; cinco
  sucessos consecutivos reduzem o gap em 10%. `cleanup` (DELETE) **fura o
  cooldown** — liberar vaga na conta não consome o recurso que o cooldown
  protege; play fura gap/cooldown só após `playMaxWaitMs`, e nem outro job em
  voo é preemptado. A sonda delega o cooldown ao gate. Motivo: o RD tem teto de
  250 req/min e bruteforce = bloqueio por tempo indefinido — é o serviço onde
  rajada de escrita é mais cara. Kill-switch: `DEBRID_RD_GATE=false` restaura o
  fluxo anterior (inclusive gap/cooldown locais da sonda). **Fase 2 fatia 2**:
  este arquivo sai do TS e o gate nativo (`RdGateExecutor`, o mesmo do warmer e
  do autofetch) assume — ver o registro do warmer RD.
- **`rd-ledger.ts` — ledger global e durável, sem escopo de conta.** O CDN do
  RD pertence ao SERVIÇO, não à conta que observou o resultado, então a chave
  `rdc:v2:<hash>` não leva `apiKey` nem `accountScope` — uma confirmação de uma
  instalação vale para todas. Estados `hit`/`miss`/`blocked` (`blocked` vence
  hit: 451 legal não pode ser apagado por caminho atrasado). Miss usa **backoff
  exponencial** (`DEBRID_RD_LEDGER_MISS_BACKOFF_MS`, 30min→3d) e **nunca
  condena**: falso negativo é pior que falso positivo, então serve só para a
  sonda não martelar e para o filtro do `cachedOnly`. Quem ESCREVE é o gateway
  (`rd_renew_hits` na renovação de hit, `note_rd_blocked` no `blocked` do play,
  `rd_warmer_ledger` nos sinais do warmer); o Node ficou com a LEITURA
  (`peek`/`peekQuiet` pela ponte `native-kv.ts`, sem L1) e o VOCABULÁRIO
  (`nextOnHit`/`nextOnMiss`/`nextOnBlocked`, que delegam ao Rust). Os sinais
  continuam os mesmos: inventário, `magnetdb.isAlive`, play/downloaded no
  `/resolve`, 451, `enqueue`
  pronto, recheck pronto, `torrentStatus` e o warmer RD — a simulação de
  escrita dos testes mora no oráculo
  (`test/helpers/pipeline-oracle/rd-ledger.ts`, com o `noteHit` que migrou do
  `src/`). O oráculo consulta o
  ledger ANTES da rede (dedupe) — hash já resolvido não paga chamada. Convive
  com o `mag:alive` (por conta, play que funcionou naquela credencial).
  Kill-switch: `DEBRID_RD_LEDGER=false`.
- **`rd-oracle.ts` — gate de disponibilidade.** O despachante TS (`check`/
  `checkStremthru`/`checkTorrentio`) saiu na Fase 1 do corte "mais Rust, menos
  TS": o único chamador era o `applyDebrid`, que deixou o `src/` no F4.4. O que
  sobra é `available()`, consultado pelo registry para decidir se o RD promete
  `cacheCheck` dinâmico. **Fontes opt-in por padrão**: o gate liga (`enabled`
  true), mas `stremthruUrl` nasce **vazio** e `torrentio` nasce **`false`** —
  nenhuma credencial sai para terceiro sem endpoint/flag explícito (o URL do
  Torrentio permanece como default apenas para documentar o alvo; o `false` é o
  opt-in). Habilitada a fonte, token/key explícitos têm precedência; vazios,
  usam a apiKey efetiva da instalação — atenção: isso envia a chave à fonte
  (terceiro a vê). `available()` exige fonte realmente utilizável.
  No `docker-compose.yml` o StremThru é **opt-in por profile**
  (`profiles: ["stremthru"]`): só sobe com `COMPOSE_PROFILES=stremthru` no
  `.env`, e a URL `http://stremthru:8080` mora no MESMO interruptor — as duas
  linhas do `.env` andam juntas (descomentar as duas liga; comentar as duas
  desliga). O motivo é que `available()` decide pela configuração, não por
  alcançabilidade: URL setada com o container parado faz toda busca em RD
  gastar o prazo do oráculo num host morto. Por isso o compose não injeta URL
  default e o `depends_on` do `adom` saiu — `depends_on` para serviço com
  profile inativo invalida o projeto inteiro. O default vazio do código vale
  fora do compose. Kill-switch: `DEBRID_RD_ORACLE=false`.

Com ledger+oráculo ativos, o oráculo roda ANTES do `checkCached` no
`applyDebrid` e grava os veredictos no ledger; o `checkCached` do adaptador só
afirma `complete` quando todo hash tem evidência. **Filtro ternário do
`cachedOnly` para RD**: em vez de "tudo ou nada", remove **apenas o miss
confirmado** (`peek` = `miss`/`blocked`); o **desconhecido sobrevive** (abaixo
na ordenação). AllDebrid/Premiumize/TorBox não passam `missHashes` e mantêm o
comportamento antigo. No ranking, `debrid.knownInstant()` (via `rdLedger.isHit`)
entra ao lado de `magnetdb.isAlive` e `inventoryReady` — o ⚡ real sobrevive às
cotas de qualidade mesmo com seeders baixos. **cacheMaxAge real:** quando o
ledger cobriu o top-N (`debridKnown: true`), `streamsNeedRevalidation` devolve
`false` e a resposta sai com TTL completo (900s) em vez de 60s — a garantia do
`cachedOnly` passa a ser "confiar no ledger até expirar", não re-perguntar a
cada reabertura. Os três kill-switches juntos (`DEBRID_RD_GATE` /
`DEBRID_RD_LEDGER` / `DEBRID_RD_ORACLE`) derrubam a paridade e devolvem o RD ao
comportamento honesto de "não sei".

**Warmer do Real-Debrid: o dono é o gateway (Fase 1, `4b640cbb`; fatia 1 da
Fase 2, `b5b2fb8e`, 2026-10-29).** `src/providers/rd-warmer.ts` e
`harvest-warmer.ts` saíram; `rdWarmer.start()`/timer local não existem e o kind
`rd_warmer` era `nativeOnly` na antiga `internal-search-effects.ts` (aceito na
forma, somado em `nativeOnly`, sem executor; o lote saía com um `warn`). A rota
foi removida na Etapa 4; quem aquece é
`rust/crates/adom-server/src/rd_warmer*.rs`: a régua do enqueue (score 80/40/5,
melhor score por hash, top-10 por efeito, descarte pelo ledger `rdc:v2`, teto
`DEBRID_RD_WARM_QUEUE_MAX`), a fila `rdq:v1:wq` e a quota `rdq:v1:hour` no
`NativeKv` (relidas no boot), o intent/posse duráveis
`rdq:v1:uncertain:<conta>:<hash>`/`rdq:v1:owned:<conta>:<hash>`, o tick ocioso,
a sonda e o magnetdb (`mag:v1`: pula `bad`, `mark_alive` no hit e
`scanBlockedRdBads` no boot — `bad` de recusa legal 451 não é magnet quebrado).
O tick só trabalha fora do tráfego: o `stream_traffic` é o `AtomicI64` escrito
pelo `dispatch` do `/stream`, com `DEBRID_RD_WARM_IDLE_WINDOW_MS` e
`DEBRID_RD_WARM_INTERVAL_MS`. O gate AIMD é o `RdGateExecutor` de
`autofetch::shared_gate()` — a MESMA instância do worker do Chupim (dois
serializadores fariam o AIMD mentir sobre gap/cooldown); `DEBRID_RD_GATE*` é
lido pelo Rust.

**Contrato da admin (`127.0.0.1:8711`, token no header).** `GET /rd-warm`:
fila, quota, pausa, `accountSource` e contadores; responde **200** mesmo
desligado (`enabled:false` + `reason:"disabled"`) e nunca faz I/O na conta.
`POST /rd-warm/pause|resume|drain`: exige a credencial DESTRUTIVA
(`STREAM_STORE_ADMIN_TOKEN` → `DEBRID_INTERNAL_TOKEN`) — sem ela 409, com a de
diagnóstico 403, warmer desligado 409 — e o dreno ainda exige
`{"confirm":true}` (`max` 1..500 é o teto da rodada; a resposta é
`{ok, processed, queueRemaining}`). **Credencial do operador**: cofre em RAM por
escopo (TTL 6 h), painel (`cfg:v1:harvesterDebrid`, selo aberto por
`adom_core::unseal_dk` com `RESOLVE_SECRET`; painel com outro serviço DESLIGA o
warm e não cai no `.env`) ou `.env`
(`DEBRID_ALLOW_ENV_KEY`/`DEBRID_OPERATOR_ENV_ACCOUNT`). A chave nunca vai a log
nem ao status.

**O que ficou no Node.** Só a ponte `src/utils/rd-warm-native.ts`: `GET` aceita
o token próprio ou o de diagnóstico, `POST` só o destrutivo, poll de 30 s e
espelho síncrono para o painel (`warm-pause`/`warm-resume`/`warm-drain` em
`dashboard-actions.ts`) e o `/debrid-status.json` (`rd.warm` com
`source:'rust'`). Sem snapshot as ações devolvem `reason:'native-unavailable'`
— não há fallback local, porque dois donos da mesma fila sondariam a mesma
conta. **`rd-ledger.ts` fica** no Node como LEITURA e vocabulário (efeito do
play é da ponte nativa, cobertura BR e o `checkCached` do diagnóstico); a
ESCRITA do `rdc:v2` é toda do gateway. A **Fase 2 fatia 2** é o corte de
`rd-gate.ts` e
`realdebrid-play.ts`: play, checagem e conta do RD são nativos, e os testes TS
do assunto vão para o oráculo `E:/adom-esm`.

Resolução acontece **só no play** (rota `/resolve`), nunca na listagem: é uma
sequência de chamadas por torrent e não caberia no orçamento de busca. A
assinatura HMAC cobre `infoHash` + temporada/episódio + dica de obra (`w`).
Sem dica a string assinada é idêntica à antiga (URLs já cacheadas nos clientes
continuam verificando). Dica adulterada mudaria o arquivo tocado dentro de um
pack multi-obra.

`pickFile` escolhe o episódio (série) ou o maior vídeo (filme único). Pack
multi-obra (`_multiWork`) manda `work` assinado; `pickWorkFile` casa nomes +
ano contra o **basename**. Falha explícita (`WorkPickError` → 404) em vez de
tocar o filme errado. Em P2P o cliente baixaria o torrent inteiro — esses packs
são retidos na listagem quando não há debrid ou não há ano de catálogo.

Em série a escolha de episódio também é **explícita**: os padrões do `pickFile`
cobrem os formatos que os sites BR publicam — `S01E01`, `1x04`, `SSEE`, o `E02`
solto das releases BR ("1ª Temporada (2022) WEB-DL E02") e as variantes
`Episódio`/`capítulo`/`ep`/`cap`. Com **vários vídeos** e nenhum casando com o
episódio pedido, ele **lança `EpisodePickError` → 404** em vez de cair no maior
arquivo e tocar outro episódio em silêncio (o bug do True Detective: o post
anunciava S04 dublado e continha S03 em inglês — ali o "não casou o episódio" é
prova de conteúdo errado). Vídeo único continua compatível com torrent de
episódio sem nome técnico.

`DEBRID_RESOLVE_UNCACHED` (operador, não está no schema) manda o não-cacheado
pelo `/resolve` marcado `[AD download]`. Default off: escreve na conta a cada
play de fonte fria. `showUncachedBr` (`bu`) é outra coisa — deixa as vagas BR
como P2P enquanto o debrid baixa.

O registry também expõe `enqueue()` para o **autofetch**. Sem fonte dublada
tocável em cache, o addon manda o debrid baixar candidatos para o play da
próxima vez. Travas e arquitetura atuais (invariante 6):

- desligável (`autoFetchBr` / `ab`);
- suportado em todos os 5 serviços: nos adaptadores com `cacheCheck: true`
  (Premiumize, TorBox, AllDebrid) usa a disponibilidade; nos sem `cacheCheck`
  (Real-Debrid e Debrid-Link) habilita via `autofetchSource: true` com dedupe
  pelo inventário pronto da conta (NATIVO; sem rede na resposta — o corpo TS
  do Chupim e o memo `dinv` vivem no oráculo);
- até `DEBRID_AUTO_FETCH_MAX` (1..12) torrents imediatos por busca, com os
  excedentes indo para a **fila persistente** (`readQueue`/`writeQueue`, chave
  `autofetch:v3:q:sha256(searchKey)`);
- pools em cascata `br > any > seeds`: BR dublado primeiro; se vazio, dublada
  global (`DEBRID_AUTO_FETCH_ANY` / `autoFetchAnyDubbed`); se ainda vazio (ou
  `any` desligado), o pool de melhores seeders (`DEBRID_AUTO_FETCH_TOP_SEEDS` /
  `autoFetchTopSeeds`) continua — **desligar `autoFetchAnyDubbed` não corta
  seeds**, desde que `autoFetchTopSeeds=true` (teto próprio `autoFetchTopSeedsMax`
  1..4);
- no pool `br` a cobertura é **por qualidade-alvo**, não global: 1 candidato para
  cada faixa de `AUTOFETCH_TARGET_QUALITIES` (`1080p`, `720p`, `2160p`), e só as
  três cobertas param o Chupim. Antes, QUALQUER BR dublado em cache parava tudo —
  um 720 Dual ⚡ bloqueava o upgrade para 1080/4K. Unknown/SD não abrem nem fecham
  vaga; pool sem nenhuma faixa-alvo cai no pick clássico, senão fonte BR sem
  resolução no título deixaria de ser esquentada. Consequência de dimensionamento:
  são no máximo 3 candidatos, então com `autoFetchMax=3` (default) `immediate`
  consome todos e a **fila persistente do pool BR nasce vazia** — o dreno
  (`rust/crates/adom-autofetch/src/v3/drain.rs`) não tem o que drenar quando um
  torrent morre. Com `autoFetchMax` menor (preset
  Conservador) a fila volta a receber os excedentes;
- hold **por candidato imediato, antes** da checagem; marker só depois do aceite;
- recheck em fundo (`DEBRID_AUTO_FETCH_RECHECK_MS`) com detecção de **torrent
  morto** (`adapter.torrentStatus`): duas observações consecutivas de estado terminal
  removem o torrent da conta (`removeTorrent`), registram blacklist por 24h
  (`autofetch:v3:dead:`) e drenam automaticamente o próximo item da fila (`takeNext`),
  respeitando o orçamento horário (`DEBRID_AUTO_FETCH_ENQUEUE_MAX_HOUR` ou
  `adapter.enqueueHourlyLimit`). **Orçamento cheio não é recusa do torrent**:
  o dreno nativo pausa a drenagem daquele `adapter:conta` por
  `DEBRID_AUTO_FETCH_DRAIN_BACKOFF_MS` (60s) em vez de reenfileirar a mesma
  cabeça e reprocessá-la a cada recheck — o giro infinito era bug real;
- downloads lentos migram para o ciclo de **settle** (`DEBRID_AUTO_FETCH_SETTLE_MS`)
  até o TTL (`autoFetchTtl`), limitado por LRU (`DEBRID_AUTO_FETCH_SETTLE_MAX_LOTS`);
- **prefetch de série** — após GET de play resolvido em 302, o gateway pode
  buscar E+1 em fundo (`DEBRID_PREFETCH_NEXT_EP`, default OFF). Exige worker
  `AUTOFETCH_WORKER=on`, `ab` ligado e serviço com cacheCheck honesto; a busca
  preserva a config do usuário, respeita SWR/coalescing e não dispara outra.
  `autofetch:v3:pf:` deduplica por conta/obra/episódio com TTL configurável
  (`DEBRID_PREFETCH_TTL`, default 12h); cache fresco não é coletado de novo.
- nunca entra no caminho da resposta — erro só vira log.

**`torrentStatus` é honesto por serviço, como o `cacheCheck`.** O recheck pede a
cada adaptador o estado real do torrent (`state` em
`ready`/`downloading`/`dead`/`unknown`) e, quando há sinal objetivo, `stalled`.
A diferença entre **morto** e **parado** decide o desfecho: dead colapsa em 2
rechecks consecutivos; um parado merece limiar próprio
(`DEBRID_AUTO_FETCH_STALL_STREAK`, default 3) porque falta de pares pode ser
transitória e matar na 1ª observação descartaria um download que ainda
esquentava. `0` desliga o stall — parado nunca derruba o download. Movimento
(progresso > 0 ou estado que não é dead nem stalled) **zera** a contagem: só
observações consecutivas derrubam.

| Serviço | `stalled` de onde vem | Limite honesto |
|---|---|---|
| Premiumize | **heurística**: `running` + progresso 0/ausente + mensagem atascada ("0 Bytes of 0 Bytes"/"from 0 peer") | a API não tem estado nativo de parada |
| TorBox | **nativo**: `download_state === "stalled"` | nenhuma — campo objetivo da API |
| AllDebrid / Real-Debrid / Debrid-Link | **nunca** — a API não expõe o sinal | sem `stalled`, só ready/downloading/dead |

O Premiumize ainda precisa **casar** a transferência a um hash antes de
indexá-la no lote (`transferHash`), em cascata: `src` com `btih:` → nome cru
com 40 hex → campo direto `hash`/`info_hash`. `src` sem btih (magnet só com
nome) cai nos campos seguintes; quem não casa com nenhum dos três volta `null`
e é contado como órfã (`debrid.pm.status.unmatched`), em vez de o recheck
inventar um hash com o qual limpar a conta por engano.

A cascata sozinha **não basta**, e é aqui que ela falha: post de agregador
entra na conta com nome humano (`[WWW.BLUDV.TV] ... [DUBLADO]`) — sem `btih`,
sem 40 hex, sem campo `hash`. Por isso existe a ponte `id -> hash`: o recheck
a monta a partir do lote (`markerTransferId`) e a varredura a reconstrói dos
markers persistidos (`markerIdIndex`), porque o lote é de memória e o restart
é justamente o cenário para o qual a varredura existe. Sem ela o `sweepDead`
não conseguia sequer consultar o `held` e deixava essas transferências
ocupando vaga para sempre — com `DEBRID_CACHED_ONLY=true` isso é a UI vazia,
medido em produção em 2026-09-08. **Continua em aberto:** transferência
travada no meio (`progress != 0`) escapa da varredura, e a varredura periódica
não alcança conta de serviço diferente do `.env` (ver a seção da conta do
operador).

**Season Pack Fill só promete o que o recheck pode conferir.** Quando um pack
de temporada enfileirado por autofetch fica pronto, o addon invalida as buscas
da mesma temporada/conta e semeia a disponibilidade (`noteAvailable`) para o ⚡
voltar sem esperar o `CACHE_TTL`. Tudo isso roda **só** com `cacheCheck: true`
(Premiumize, TorBox, AllDebrid) — é o recheck do cache que prova ready. Em
Real-Debrid e Debrid-Link (`cacheCheck: false`) não existe essa prova: pack
pronto não marca nem semeia nada, sem promessa de ⚡, e a constatação fica para
o `resolveLink` do play. Não "conserte" ligando o fill nesses dois.

**Evicção dirigida dos fallbacks da mesma obra (Fase 6 do Chupim 2.0).**
Quando um BR dublado aceito pelo Chupim fica `ready`, os `any`/`seeds` que o
próprio Chupim baixou para a MESMA obra viram redundância e podem sair da conta
AllDebrid. Nasce **OFF** (`DEBRID_AUTO_FETCH_EVICT_FALLBACK=false`) e é
**AllDebrid-only** — OFF significa zero rede, zero leitura de status e zero
delete. A idade mínima é `DEBRID_AUTO_FETCH_EVICT_FALLBACK_MIN_AGE_MS`
(default 30 min), configurada em `src/config/debrid-evict.ts` (bloco extraído
do compositor pela catraca de linhas, como `debrid-autofetch-seeds.ts`).

A política **viveu** em `src/providers/autofetch-evict.ts` (**sem chamador no Node
desde a B4** — quem decide e apaga é o passo nativo `evict_job.rs`/`evict_step.rs`;
o painel lê `hasBrReady`) e só removia quando TODAS as provas existiam: o BR
ready está no registro F2
(`autofetch-obra`) como pool `br`+`dubbed`; o candidato está no MESMO registro
com pool `any`/`seeds`; o marker do Chupim está no formato NOVO (`markerValue`
com `{pool, obra, acceptedAt, title, br, dubbed}`, `obra` = digest seguro da
identidade, nunca imdbId cru) — marker legado `1`/`{id}` é **inelegível**; a
posse durável `adsub:v1` existe (`hasDurableOwnership`, a mesma prova do 8.15);
não há `held` nem `adprot`; `acceptedAt` existe e já passou da idade mínima; e o
`uploadDate` REAL do magnet não é POSTERIOR à etiqueta `adsub` + margem
(`reconcileAgeMarginMs`, mesma regra/margem do `alldebrid-reconcile`) — upload
depois da etiqueta é re-add do usuário (`readded`), e sem `uploadDate` legível
não há prova de que é o mesmo magnet (`no-upload-date`); ausência nunca autoriza.
Ausência de qualquer prova pula o hash.

A prova de **BR ready** nasce do EVENTO ready (nunca de "BR aceito"): o recheck
chama isto DEPOIS de `cleanLotHash`/`held.release` do próprio hash, para o
fallback que fica pronto agora estar livre. O hash ready comprovadamente
`br`+`dubbed` grava a prova da obra (`autofetch:v3:er:<digest>`, TTL da janela,
sem segredo, só com o knob ON); qualquer ready da obra reavalia os fallbacks já
liberados. É o que fecha a corrida "BR ready antes do fallback ainda held": o
fallback que chega pronto depois é removido pela prova, em vez de pular held
para sempre. Sem prova BR ready, ready de fallback é no-op (`ready-not-br`).

A última milha é o executor `src/debrid/alldebrid-fallback-evict.ts`
(`adapter.evictFallbacks?`, método OPCIONAL do registry, irmão do `-evict.ts` do
8.16) — **saiu na leva B4**; quem apaga hoje é o passo nativo `evict_job.rs`, e o
método do `DebridAdapter` ficou sem implementação de propósito. O que aquele
executor exigia continua valendo como régua:
filename com `brOriginMark` (a mesma blindagem destrutiva do `sweepUndubbed`) e
apaga pelo gate GLOBAL `deleteMagnets` (fila serializada por conta, retry de
503) — **é proibido** `adapter.removeTorrent` nesse caminho. Só o que saiu de
verdade (`removedIds`) recebe `adrm` com o filename real, tem a posse `adsub`
purgada e o marker/registro esquecidos; falha/503 não purga prova nem marca.
Não remover o BR ready atual, outro pool, outra obra nem hash preexistente do
usuário: `adsub` é a autoridade durável criada só com prova de ausência no
snapshot (`rememberSubmitted`), e a regra de proveniência do 8.15 permanece
intacta. Entrada marcada `overflow: true` (a vaga extra de upgrade do C11)
NUNCA é evictada — não há prova de que o BR ready cobre a faixa-alvo da reserva,
e removê-la reverteria o corretivo. O caminho `via:'hash'`/posse do expirado
(terminal/settle) é outro fluxo e não cruza com esta fase, que só dispara no
ramo `ready`.
Métricas `autofetch.evict.removed`, `autofetch.evict.brReady` e
`autofetch.evict.skipped.<motivo>`
(`ready-not-br`, `no-hint`, `no-fallback`, `overflow`, `marker-missing`, `no-ownership`,
`held`, `protected`, `too-young`, `coalesced`; do executor: `status-error`,
`not-in-account`, `no-id`, `no-filename`, `br-name`, `no-upload-date`, `readded`,
`delete-failed`). **Removidos na B4**: nenhum emissor de `autofetch.evict.*` existe
em `rust/` (sobra só a citação de proveniência em
`adom-autofetch/src/v3/evict.rs:63-64`) — o passo devolve o `PassReport`
(`requested`/`removed`/`marked`/`skips`/`errors`, `autofetch/evict_job.rs:112-121`)
com os motivos do crate
(`no-br-proof`, `pool-br`, `overflow`, `other-work`, `no-ownership`, `held`,
`br-retained`, `protected`, `no-accepted-at`, `too-young`, `veto`, `duplicate`,
`over-limit`, `no-transfer-id`, `no-name`, `not-attempted` —
`adom-autofetch/src/v3/evict.rs:66-116`) prefixados `evict-` (`evict_job.rs:129-134`)
mais `evict-off`/`evict-ownership-off`/`evict-no-marker`/`evict-no-record`/
`evict-no-br-proof`/`evict-budget` do próprio passo (`:148`, `:155`, `:165`, `:187`,
`:205`, `:173`); os nomes acima são a taxonomia histórica do TS.
Limitação residual: o fallback que continua held até o TTL
(ou que nunca fica ready) não é reavaliado depois que a prova BR-ready expira
com a janela — a próxima busca recomputa o registro e a evicção volta a valer.
**Removidos na B4**: o coalescing por `adapter:account:obra` (`runCoalesced`) e o
teste `test/autofetch-evict.test.ts` (com o harness) saíram de `src/`/`test/`.
No nativo a passagem percorre as obras do lote em série e o teto da rodada é
compartilhado (`autofetch/evict_job.rs:170`, `:171`, `:240`); repetição e teto
saem rotulados (`duplicate`/`over-limit`, `evict_step.rs:263`, `:288`). A
cobertura é nativa: `evict_job_tests.rs`, `evict_job_tests_owner.rs`,
`evict_job_tests_rules.rs` (as regras lidas do KV no passo) e
`evict_step_tests.rs`, mais o golden de 29 casos
`rust/golden/autofetch-evict-step.jsonl`; o executor (gate B-4 de deleção) segue
com prova em `test/alldebrid-delete-gate.test.ts`. F7 fará o painel completo.

**Observabilidade do Chupim no painel e no trace (Fase 7).** Duas leituras
quiet fecham o que faltava ver — o bloco `obras` do `/dashboard-status.json` e
o campo `chupim` do `/stream-trace.json`:

- **`obras` (status do runner).** Uma entrada por registro ativo do teto por
  obra (`autofetch:v3:o:`) com digest de 12 chars do `sha256` da identidade
  (NUNCA imdbId/conta/chave), pools contados `{br, any, seeds}`, prova durável
  de BR ready (Fase 6) e idade da entrada mais recente; limitado a
  `OBRA_SUMMARY_MAX` (12) mais recentes. A varredura é `keysMatching` + `peek`
  (L1, sem promover LRU nem contar `cache.hit`), só no status, nunca no caminho
  de busca. Render na aba `[Chupim]` (`src/client/painel/view-chupim.ts`).
  Módulo: `src/providers/autofetch-obra-summary.ts`.
- **`chupim` (ledger do trace).** Resumo de UMA linha do autofetch daquela
  build, gravado por `setTraceChupim` nos dois pontos de decisão (seleção em
  `autofetch-candidates.ts`; despacho em `autoFetchBrDubbed`) — **os dois saíram
  na B4**: hoje não há escritor de `chupim` em `src/` nem no Rust, então o campo
  não é produzido e o painel mostra lista vazia por falta de fonte. O formato
  histórico, serializado no MESMO payload do trace, era:
  `pool=br|any|seeds|none; seeds=allowed|blocked:<motivo>|n/a;
  probe=pending|found|empty|failed|capped|off` — nunca hash/imdb/conta. Estado
  da sonda é leitura quiet (`probeState`, que vivia em `br-probe.ts` — o módulo
  saiu na B4 e o estado passou a ser do laço nativo; `pending` com lease
  vencido sai como `failed`). Entrada antiga sem o campo segue servindo e
  `STREAM_TRACE=false` não grava nem devolve. O módulo que montava o resumo
  (`src/providers/autofetch-chupim-trace.ts`) **saiu na B4**.

**Painel e configuração ao vivo do chupim (`src/utils/autofetch-live.ts`).**
Configuração em nível de **operador** (afeta a conta de debrid do operador,
enquanto `ab` na URL continua o opt-out individual). Mudanças aplicam ao vivo,
persistidas no SQLite sob `cfg:v1:autofetch` com cópia em memória, sem restart.
Integrado na aba `[Chupim]` do `/painel#chupim` (as rotas
`/autofetch` e `/:userConfig/autofetch` redirecionam 302 para lá).
- `effective()` junta defaults do `.env` com overrides gravados;
- `set(patch)` valida cada campo com os mesmos clamps do `config.ts` (`autoFetchMax` 1..12, `queueDepth` 0..12, etc.) e rejeita chaves desconhecidas (400);
- `reset()` restaura os padrões do `.env`;
- `setPaused(bool)` / `isPaused()` permite pausar novos downloads de emergência mantendo a infra viva;
- `drainQueues()` esvazia todas as filas pendentes.
Ações protegidas atrás de `JACKETT_TEST_TOKEN` (`POST /dashboard-action.json`): `autofetch-pause`, `autofetch-drain`, `autofetch-config-get`, `autofetch-config-set`, `autofetch-config-reset`.

**Painel e configuração ao vivo do colhedor (`src/utils/harvester-live.ts`).**
Configuração em nível de **operador** para o colhedor em segundo plano e sementes populares do IMDb (`config.harvest` e `config.seed`). Mudanças aplicam ao vivo, persistidas no SQLite sob `cfg:v1:harvester` com cópia em memória, sem restart. Integrado na aba `[Colhedor]` do `/painel#colhedor` (as rotas `/harvester` e `/:userConfig/harvester` redirecionam 302 para lá).
- `effective()` reúne defaults do `.env` com overrides gravados;
- `set(patch)` valida cada campo com os mesmos clamps do `config.ts` (`harvestMaxPerHour` 1..1000, `harvestQueueMax` 10..1000, `harvestDrainMaxWorks` 1..50, `harvestIdleWindowMs` 0..3600000, `seedMaxPerCycle` 1..100, `seedMinVotes` 0..100000, `seedIntervalH` 1..168, etc.) e rejeita chaves desconhecidas (400);
- `reset()` restaura os padrões do `.env`;
- `setPaused(bool)` / `isPaused()` pausa operacionalmente a colheita em segundo plano;
- `clearQueue()` esvazia a fila de obras pendentes de colheita.
Ações protegidas atrás de `JACKETT_TEST_TOKEN` (`POST /dashboard-action.json`): `harvest-config-get`, `harvest-config-set`, `harvest-config-reset`, `harvester-pause`, `harvester-drain`, `harvester-clear-queue`.

**Fase 3 — cobertura BR ⚡ (hoje no gateway, `adom-server::br_coverage`; o módulo TS `br-coverage.ts` ficou só no oráculo de teste; knobs `harvestBrFirst`/`harvestBrMaxWaitMs`).**

A **3.1** torna a cadeia mensurável: o sampler `f3.br` (`start`) varre periodicamente a **coorte popular
persistida** — as mesmas listas IMDb que alimentam o colhedor (`src/providers/imdb-seed.ts`, chave
`seed:v1:cohort`), com o **top `F3_BR_TOP_PER_TYPE` por tipo** (default 100, clamp 1..100), incluindo
obras **já conhecidas** no índice e as **novas** enfileiradas. A coorte **exige a semente ativa**
(`seedEnabled` + `config.seed.apiKey` RAPIDAPI + `releaseIndex.enabled`); **sem coorte não há o que
medir** — `baselineAt=0` e `latest=null`, e a baseline só começa no primeiro sample com coorte. O
mesmo vale se a coorte expirar: gauges/latest são limpos e a janela de 48h recomeça, para a 3.3 nunca
decidir vazão com um alvo obsoleto. O
denominador é a coorte, **não o índice inteiro** (medir tudo dizia o que o addon já viu, não o que as
pessoas estão prestes a abrir). Candidatas são releases **BR dubladas e não-`lied`** (o post que mentiu o
áudio é ruído, não candidata; na obra, hit se qualquer hit; miss só se TODAS são miss; senão unknown).

O ⚡ é medido **no Real-Debrid**, por release, só com leituras quietas: ledger RD (`hit`/`miss`/`blocked`)
mais `davail`/`magnetdb.alive` **somente da conta do operador** — e só quando o serviço ativo é mesmo
`realdebrid` com `allowEnvKey` + `apiKey`. **`blocked` (451 legal) vence**: um davail/alive antigo não
ressuscita hash bloqueado, e volta `miss`. Sem conta do operador configurada, só o ledger decide. `miss`
e `unknown` ficam **separados** (positivo vence miss — falso negativo é o erro que a decisão de vazão
pagaria). Observabilidade pura: **zero rede e zero escrita no debrid** — nenhuma chamada a
`checkCached`/`enqueue`/`addMagnet` no sampler. Métricas/gauges ficam em memória (`metrics.ts`); só a
coorte persiste (SQLite pela semente). No `dashboard-status.json` o bloco `f3` expõe
`baselineAt`/`samples`/`latest` (com `cohortAt`, `targetWorks`, `indexedWorks`, `worksWithBr`,
`worksCached`, `worksKnownMiss`, `worksUnknown`, `releasesWithBr`/`releasesCached`, e os `TypeCounts`
de movie/series) e as razões `popularCoverage` (cached/target), `discoveryRate` (withBr/target) e
`brWarmRate` (cached/withBr). Em `/metrics.json` os gauges `f3.br.popular.*` publicam
`target`/`indexed`/`withBr`/`cached`/`knownMiss`/`unknown` (+ releases e as três razões). Kill-switches:
`F3_ENABLED=false` desliga a fase inteira; `F3_BR_ENABLED=false` desliga só o sampler, e
`F3_BR_TOP_PER_TYPE` regula o tamanho da coorte.

A **3.2/5** prioriza a fila do colhedor **só com evidência já conhecida, sem pré-sonda** e com duas
**urgências operacionais incondicionais** no topo: `next-episode` (play real) acima de `br-gap`
recente (<1h — a lacuna de dublado recém-provada, rede de segurança da sonda dirigida). Abaixo delas
vem o **tier regular**: release BR dublada **não-`lied`** já no índice (rank 2) sai antes do FIFO e
`harvestBrMaxWaitMs` (default 6h) é o bound de fome que impede a obra pedida de morrer atrás de
conteúdo BR. **`lied` não prioriza.** São flip ao vivo no painel
(`harvestBrFirst`/`harvestBrMaxWaitMs`, aba `[Colhedor]`); desligar `harvestBrFirst`
restaura FIFO **apenas entre as entradas regulares** — não desarma `next-episode`/`br-gap recente`.
O anti-fome opera **dentro do tier regular**: sob vazão sustentada ≥ capacidade dos urgentes, o
backlog regular pode esperar (decisão consciente), e a janela de 1h limita cada `br-gap` individual —
não é promessa de bound duro global. A promoção no enqueue sobe o motivo de identidade já na fila
(`demais`→`br-gap`→`next-episode`, sem rebaixar) e grava o dedupe de 12h só depois da promoção aceita;
ela **NÃO zera o `enqueuedAt`** (a fome do pedido original continua contando) — a janela própria do
`br-gap` usa `priorityAt`, gravado no enqueue/promoção, com fallback para `enqueuedAt` em entrada
antiga. Formato da fila `harvest:v1:q` NÃO muda (a priorização é só reordenação no consumo, e a janela
de capacidade preserva a cabeça prioritária já na fila). Só o trabalho **dirigido** `brProbe` (~3
consultas na interseção) fura o gate de inatividade/`recentUserTraffic` no `tick` e no `drain`;
`next-episode` é colheita COMPLETA (~30 consultas) e voltou a respeitar o freio — teto horário,
intervalo por indexer, breaker, timeout dedicado e worker único continuam valendo para ambos. Sob
tráfego a sonda roda **FORA DE TURNO** (`takeProbe`): a ordenação põe `next-episode` acima de
`br-gap`, então exigir que a sonda fosse a CABEÇA nunca dispararia com a fila cheia de plays; a
colheita completa da cabeça espera a janela ociosa.

A **3.3** é um **gate de decisão documentado**, não auto-tuning: após ≥48h do baseline no ar, o operador
decide a vazão com o bloco `f3` + `harvest.*` + `debrid.rd.warm.*` + `rdGate` (sobe colheita só se o
warmer drena; sobe warmer só sem 429/quota e com conta abaixo do teto). A 3.3 **não muda vazão nem faz
tuning sozinha** — nenhum knob dela ajusta nada automaticamente. Nunca subir a colheita além do que o
warmer absorve — fila `rdq` crescendo é backlog, não valor.

**Fase 4 revisada — sonda dirigida (`src/providers/br-probe.ts`, removido na B4;
o porte vive em `autofetch/probe_job.rs` + `probe_step.rs`).** Quando o pool BR do Chupim fica
vazio (não existe BR dublada, ou todas foram cortadas pelo piso de seeders/viabilidade), a cascata caía
direto no pool de melhores sementes — enquanto o dublado podia existir nos index-only BR, que não entram
pela busca viva. A sonda procura esse BR **antes** de liberar seeds, mas **não cria um segundo worker
Jackett**: ela agenda uma entrada `br-gap` com a flag `brProbe` na fila existente (`harvest:v1:q`) e o
colhedor consome em **modo dirigido** — só a interseção `JACKETT_INDEX_ONLY_INDEXERS ∩
JACKETT_PT_BR_INDEXERS`, um indexer por vez, pelos mesmos controles (`getMeta`/TMDB, `recentUserTraffic`,
`harvestMaxPerHour`, `awaitIndexerGap`, breaker, `JACKETT_INDEX_ONLY_HARVEST_TIMEOUT_MS`,
`filterRelevantRaw`/`applyPtTitleDual`) e o mesmo desfecho de registro (`releaseIndex.record`, `brTransition`,
`invalidateStreamsForObra`). Nada de orçamento é furado; a varredura pt-BR agrupada e o bludv não rodam no
modo dirigido. **A sonda nunca declara cobertura completa sozinha:** o subset indexOnly∩pt-BR não é a obra
inteira, então o registro dirigido preserva o `partial` de um registro existente e, quando não havia
registro algum, nasce `partial:true` — nunca limpa o flag só porque o subset respondeu.

**Gate de plausibilidade (dois call sites).** A sonda só é agendada quando o índice já tem **alguma
evidência `isBr`** (mesmo legendada ou sem faixa-alvo) — o que cobre o upgrade (já há BR dublado) e a
ausência de dublado DENTRO de uma obra com prova BR. Obra **sem vestígio BR não enfileira nada**: um
`br-gap` ali era colheita completa prioritizada (~30 consultas, tier por 1h) para todo filme gringo
aberto, mais caro que a sonda recusada — o caminho regular de miss/gap cuida da descoberta; no
`autoFetchCandidates` o índice é consultado quiet pela
obra/location e o pool vazio NÃO dispara sonda sozinho.

**Observabilidade por consulta (B1).** `jackett.search` engole falha e devolve `[]`; vazio sozinho não
prova sucesso. `JackettSearchOptions.onQueryResult` (opcional, não muda a API pública nem o breaker)
publica por consulta `responded: true` para resposta VÁLIDA (HTTP + envelope do Jackett sadios, mesmo
`[]`) e `responded: false` com `reason: 'error'` (timeout/aborto/HTTP ruím) ou `'breaker'` (nem
consultado). O modo dirigido conta `responded` e só finaliza `empty` com `responded > 0`; sem nenhuma
resposta real, `failed` (retry curto) — nunca `empty` por falha engolida.

Estado/orquestração vivia em `br-probe.ts` (nenhuma rede; o módulo saiu na B4): identidade GLOBAL por obra
`<type>:<imdbId>:<season>:<episode>` (filme sem S/E; série por episódio), chave
`autofetch:v3:probe:<sha256>` — **sem config, conta ou segredo**. Estados `pending`/`found`/`empty`/
`failed`/`capped` com timestamps. **Só `pending`** (lease curto de 10min, órfão por crash expira sozinho)
bloqueia seeds; `found` mantém o dedupe do estado por 12h mas **NÃO** segura swarm (a lista/índice decide na
próxima abertura); `empty` libera na hora mantendo o dedupe do estado, `failed`/`capped` liberam com retry
curto (5min). `requestBrProbe` só grava `pending` **sincronamente**
quando a entrada realmente existe na fila com a flag dirigida — se o enqueue foi dedupe (12h) ou o
colhedor está desligado, registra `skipped.<motivo>` e **não bloqueia** seeds. A flag é OR-aderente no
`HarvestWork` (enqueue/`head`/`tail`): uma obra já na fila aceita o probe sem rebaixar um motivo mais
forte (`next-episode` permanece no topo e a execução passa a ser dirigida). **Coalescing em voo** (módulo
`harvest-inflight.ts`) é GENÉRICO por obra: qualquer enqueue que chega enquanto a MESMA identidade já é
colhida funde o motivo de maior precedência e a flag `brProbe`, sem criar segunda entrada. Colheita completa
bem-sucedida satisfaz tudo; falha/cap/preempção reenfileira UMA intenção fundida. Um run dirigido que recebeu
pedido completo devolve só esse pedido à fila, porque o subset da sonda não cobre a colheita inteira — e,
enquanto o FULL estiver pendente, a sonda DEIXA de furar o freio de tráfego (a colheita completa que ela
gera cobre o subset, então o tráfego pode preemptá-la sem perder nada). Entrada FULL que recebe a flag por
promoção (`fullBase`) tem o mesmo desfecho. O colhedor finaliza o estado
depois do `harvestOne` **nesta ordem**: `found` quando há **evidência nova e viável** (upgrade exige BR
dublada nova na faixa alvo 1080p; ausência exige `seeders > 0` — placeholder BR é 1 e 0 é inviável; BR
antiga de 0 seeders NÃO fecha found), `capped`
quando o teto horário cortou, `empty` quando `responded > 0` (dirigido) ou `ok` (coalescido) e não há BR
nova viável, `failed` em falha real; em todos
**invalida as listas prontas da obra** para o aviso não congelar. Preempção por tráfego NÃO finaliza —
(e só o `brProbe` furava o gate de inatividade; `next-episode` volta a ser preemptível) — e
renova o lease.

**Preempção intradrain por rank.** Além da preempção por tráfego, uma obra NOVA
de rank maior aceita no `enqueue` acorda o `Inner::preempt`
(`harvest/enqueue.rs`, `PreemptSignal::outranks`, que compara com o rank da obra
em voo) e o `serve.rs` derruba o future do `drain_one` no `tokio::select!` — a
fila não espera o último indexer. `finish_preempted` devolve a entrada à CABEÇA
com `resumed:true` (a intenção efetiva do slot: motivo, flag `brProbe` e FULL
pendente; `enqueuedAt` é o ORIGINAL), debita só `take_spent()` (as consultas já
gastas), renova o lease da sonda (`settler.note_preempted`, só quando
`br_probe`) e **não** roda o `Settler::settle`: preempção não é desfecho de
falha. O rank em voo é lido/escrito sob o lock da fila
(`Inner::set_inflight_rank`/`current_inflight_rank`) porque o enqueue decide por
ele; a MESMA obra em voo coalesce e não preempta. Cobertura:
`harvest/preempt_tests.rs`.

Na política F1 do pool seeds, `br-probe-pending` é bloqueio **transitório**: barra seleção (`seedsSelectionBlock`),
**o fallback PERSISTIDO** (`pickLowerPoolFallbacks`), despacho (`autoFetchBrDubbed`) e dreno (`deferFn` do
`takeDrainCandidate`) **mantendo/deferindo a fila, nunca purgando**. `dubbedOnly` continua barrando seeds
como sempre — a sonda ainda é solicitada para achar BR. O `QueueCandidate` guarda a identidade da sonda
(`probeSeason`/`probeEpisode`) separada da identidade de obra-cap: o pack tem `episode` nulo para cap, mas
o dreno defere pelo EPISÓDIO solicitado (entrada antiga cai no `episode`). Durante o `pending` o `buildStreams` emite o aviso
`⏳ Busca de dublado BR na fila — aguarde a colheita`; como a lista só-tem-aviso é
`complete:false` (TTL 60s) e a finalização invalida a obra, o aviso nunca sobrevive ao lease.
Toggle de operador `AUTOFETCH_BR_PROBE` (default `true`, ajustável ao vivo em `autofetch-live.ts` e no
painel, aba `[Chupim]`); TTL estático `BR_PROBE_TTL_S` (default 43200). Exige
`RELEASE_INDEX=true` e interseção não vazia — desligado não agenda nem bloqueia. Métricas
`autofetch.brProbe.run/transition/found/empty/failed/capped/skipped.<motivo>`,
`scheduled.<upgrade|evidence>`, `found.unviable`, `orphan`, `coalesced` e histogramas
`autofetch.brProbe.ms` / `runWaitMs` (idade scheduled→run). O estado e a
política da sonda são do laço nativo (`autofetch/probe_job.rs`,
`probe_step.rs`); os testes TS do `br-probe.ts` (`test/br-probe*.test.ts`)
saíram junto com o módulo na B4.

**Teto por OBRA no dreno (Fase 2 / C10 / C11).** O candidato que o cap da obra fecha NESTA janela é
**deferido** — permanece na fila (`autofetch.drain.obra-cap-deferred`) enquanto a seleção procura outro
elegível; descartá-lo apagava um BR que voltaria a caber assim que a vaga liberasse. O cap normal segue
invariável; o **overflow de upgrade** concede UMA reserva extra (`cap+1`, `autofetch.obra.overflow-upgrade`)
apenas quando o candidato é faixa-alvo AUSENTE no registro F2 e superior ao pior BR registrado (persiste
`quality` por entrada; `overflow:true` marca a extra e limita a uma por janela). Não remove magnet antigo
nem finge que foi removido; sem qualidade registrada o overflow degrada para conservador (não concede).

**Fase 3 revisada — progresso real da AllDebrid (régua nativa em
`rust/crates/adom-autofetch/src/v3/recheck.rs`; o `autofetch-progress.ts` do Node
saiu na B4).** A AllDebrid não
publica `stalled`/dead objetivo por item, então o lote ficava "downloading" até o TTL sem repor nada quando a
parada não era detectável. A medição read-only do `/magnet/status` (2026-09-15) confirmou os campos reais:
`downloaded` (bytes), `size` (total, sempre presente), `downloadSpeed`/`uploadSpeed` (bytes/s), `seeders` e
`processingPerc`, presentes SÓ em magnet ativo; **não existe campo `progress`**. O `torrentStatus` do adaptador
(`alldebrid-play.ts`) só anexa `{ bytes, total, speed, seeders }` quando o status CRU é exatamente
`"Downloading"` E os quatro campos são `typeof number && Number.isFinite` (null/''/false/ausente NÃO viram
zero), com `total>0` e `bytes<total`. Marca `via:'hash'` — o status sai da listagem autoritativa por hash e
é o que permite ao recheck remover dead/expired/`expired-unready` SEM depender de `DEBRID_REMOVE_BY_ID`
(default false); o `id` continua sendo a âncora do `removeTorrent`. O ramo **progress-stalled** NÃO usa
este campo (é sempre represado). O adaptador **não deriva `stalled`**: a derivação é conservadora e mora no
recheck.

O predicado compartilhado `DEAD` (`alldebrid-api.ts`) reconhece a frase exata **"Download took more than
3 days"** (statusCode 10 MEDIDO) e vale para `torrentStatus` E `sweepDead`. O `statusCode` é
documentado como medido mas **não decide**: `isDeadMagnet` condena pelo TEXTO apenas — `10` com texto
`Downloading` NÃO é dead (e `ready` vence o DEAD nos dois consumidores).

`deriveStall` (memória por `adapter:account:hash`) marca parada APENAS com state `downloading`, `bytes<total` e
bytes parados com velocidade NÃO positiva (`speed>0` é movimento e zera o streak mesmo com `seeders:0`; seeders
zero nunca sobrepõe velocidade positiva) por `DEBRID_AUTO_FETCH_STALL_STREAK` rechecks CONSECUTIVOS. Bytes
crescendo zera; regressão de bytes ou troca do id da transferência reiniciam; `total<=0`, `bytes>=total`, campo
ausente/não numérico, `progress` ausente ou state `queued/processing/unknown/ready/dead` são SEM sinal (mantêm
o legado). O hash derivado entra num ramo próprio que **nunca** chama `removeTorrent` direto: blacklista, limpa
o registro da obra, libera holds e **registra a transferência na fila de represados** (`autofetch-suppressed`)
para o knob/painel cobrar depois. O caminho `expired-unready` também exige **posse provada** antes de
remover direto: proteção vigente (`held`/`adprot`) bloqueia, e na AllDebrid o hash só é apagado com prova
de que o addon o subiu (marker do enqueue ou etiqueta durável `adsub`) E com o snapshot de pré-existentes
carregado sem ele — a mesma autoridade do `dropReady`/`dropUncached`; snapshot ausente fecha o fail-safe
(não remove) e o caso não provado vai para represados. O ramo progress-stalled continua represado
(derivação é prova de parada, não autorização de delete). A revalidação de
represados **saiu do Node** no corte das varreduras: quem lê a conta, remove
pelo texto terminal e cura `ready` é o agendador NATIVO (`al_sweeps`), que
varre a fila `sup:` inteira (todas as origens), respeita idade mínima e re-add
(`uploadDate` × `adsub`) e só aplica com `DEBRID_AL_SWEEP_APPLY`. Com o TS fora
não existe mais a rodada BYO por busca (`scheduleSuppressedRevalidate`): a
varredura é da conta do OPERADOR, a que o gateway usa. O estado é
limpo em `cleanLotHash`, no fim do lote e na evicção do LRU de settle — que usa o `adapterId` DO PRÓPRIO lote,
nunca `debrid.current()` de outra request. É o mesmo espírito do contrato `responded` do B1: o que não foi
medido não condena.

O **settle NÃO drena** — política conservadora da Fase 0 preservada: lote sem dead/stalled nativo e sem parada
derivada comprovada espera o TTL; drenar por "estar em settle" era o dreno cego removido. A F3 serve para o
AllDebrid repor uma cabeça SÓ quando a parada derivada é comprovada; adapter sem progresso mantém o
comportamento pós-F0 (sem dreno). Métricas `autofetch.progress.signals` (hashes com progresso válido na
passagem) e `autofetch.progress.stalled` (colapsos derivados), mais `autofetch.progress.suppressed`. Sem knob
novo — o limiar é o `DEBRID_AUTO_FETCH_STALL_STREAK`; `0` desliga a derivação. Testes:
`test/autofetch-progress.test.ts` (unit + settle conservador + LRU + AllDebrid) e
`test/autofetch-stalls-drain.test.ts` (adapter AllDebrid com progress + limite de uma cabeça por evidência).

O que já está **pronto** na conta (AllDebrid/TorBox/RD/DL) entra na busca como
mais uma fonte — NATIVA: a coleta é do gateway, o memo `dinv:v1:` não tem
escritor nem leitor de produção no Node (a cópia viva dele é o oráculo
`test/helpers/pipeline-oracle/inventory-memo.ts`) e `src/providers/account.ts`
saiu. A leitura do painel vai pela ponte
`src/providers/debrid-inventory-native.ts` (`GET /debrid/inventory` na admin
8711); em `src/debrid/inventory.ts` sobrou só o `refreshInventory`, backend do
botão "invalidar inventário". A
relevância de inventário (`filterInventoryRelevant`) aceita também **pack de
franquia** da mesma obra — coisa na conta é escolha do usuário, sinal que
resultado de tracker não tem; por isso essa exceção NÃO vale no caminho dos
indexers. O pack só entra se a faixa de anos do título COBRIR o filme
(mesma régua do `magnetYearContradicts`; sem ano, a franquia decide): "Resident
Evil Saga Completa (2002-2017)" saía no Resident Evil de 2026 e o play morria
em `WorkPickError` (2026-10-01). O build não re-aplica o filtro estrito em item
de conta (`fromAccount`). Item de inventário é preexistente por definição: o
`knownBefore` (foto que o gateway guarda) já o protege do `dropReady`. O
teto curto de leitura (`DEBRID_INVENTORY_TIMEOUT_MS`) segue na config; o
aquecimento no boot (`warmupEnv`) saiu com o memo do Node.

---

## Cache multi-nível (fases 0–2 no código)

A chave `streams:v21` isola config do usuário + digest da conta
(`request-key.ts`). A versão de cada namespace vive em `src/utils/cache-keys.ts`
— bumpar lá invalida o formato antigo no boot (`loadFromDisk` apaga no disco o
que não bate com a versão corrente). `idx` está em **v14** porque o classificador
de áudio/origem persiste no índice (merge OR-aderente): v9 fechou DUB genérico +
cirílico; v10 fechou `ENGLISH|ENG` no mesmo predicado; e v11 fechou a FAIXA de
anos do bloco rutracker transliterado (`[1999-2003, País, …] Dub`), que a v13
deixava escapar; v12 pôs o grupo russo `seleZen` na mesma guarda; v13, o `LAT.DUB`. `streams` chegou à **v21**:
v11 removeu do `title` entregue ao cliente o blob de qualidades do HDRTorrent;
v12 cortou série/pack fora do intervalo e TS/PreDVD da lista de filme; v13
deixou de promover `DUB` genérico de release rutracker transliterada; v14
separou `_dubClaim` (promessa no título/post) de `_dubbed` (áudio confirmado
pela evidência de arquivo); v15 acompanhou o overlay Jev (já removido); e v16 aplicou à lista a MESMA faixa de anos da
guarda rutracker do idx (medida no corpus do container, 2026-09-22:
`The Matrix: Trilogy [1999-2003, …] Dub` vinha como DUB BR); v17 fez o mesmo
com `seleZen` (`…DUB.NF.WEB-DLRip…seleZen`: DUB russo, 11 releases BR falsas
no acervo, 2026-09-24); v18 fez o mesmo com `LAT.DUB` e tirou a vaga BR do
nome de cena EN republicado por site BR; v19 pôs `tgx`/`ethel` nos grupos EN; v20, `yify`; v21 (com idx v14), os `[Azerbaijan|Mongolian|Uzbek|Kazakh|Soviet… Dubbed]` da TPB, que viravam BR. **Limitação:** o `magnets.db` (banco vivo) guarda
`is_br` OR-aderente e **sem versão** — o rótulo antigo permanece lá. O fallback
não o usa: recalcula a origem com a regra do Jackett (fonte em
`JACKETT_PT_BR_INDEXERS` OU `looksPtBr` do título). Quando a fonte não decide
(`brSource` indefinido — o instantâneo do banco), vale o rótulo gravado, mas
ele CEDE a idioma estrangeiro no título (`namesForeignDubLanguage`) sem nenhum
sinal PT (acento, Temporada, LEGENDADO/DUBLADO/NACIONAL): o "Coyote Ugly
[2000, USA, …] Dub" russo saía BR (2026-10-01). Medido no banco local: 199 de
120.767 rótulos BR cedem, todos estrangeiros. A guarda ampla compara SEM
acento: `\bESP\b`/`\bRUS\b` casavam dentro de "ESPÍRITOS"/"VÍRUS".
Duas instalações do mesmo título **não** compartilham a lista — ela
carrega URLs de play assinadas. O trabalho caro (Jackett + scrapers) é
compartilhado mais abaixo.

| camada | chave | o que guarda | kill-switch |
|---|---|---|---|
| L1+L2 streams | `streams:v21:…` | lista já cortada, com HMAC | `CACHE_TTL=0` implícito via TTL curto / graça 0 |
| bruto por indexer | `raw:v1:jackett:…` | resultado cru, **sem** credencial | `RAW_CACHE_MAX_ITEMS=0` |
| SWR | `getWithStale` | serve expirada e revalida em fundo | `STREAM_STALE_GRACE_SECONDS=0` |

**O KV nativo (`NativeKv`).** É o mesmo desenho do
`RawCacheStore`: um store no `adom-index` (`rust/crates/adom-index/src/kv.rs`)
sobre a tabela `cache` do `data/cache.db`, com o schema e a semântica de TTL do
`cache` do Node (`ttl_seconds <= 0` = permanente; expirado é apagado na leitura).
Mora no `adom-index` e não no `adom-store` porque o `.node` já depende do crate
leve; o `adom-store` só reexporta (`pub use adom_index::{kv, NativeKv}`). O
binding napi é a classe `NativeKv` de `rust/crates/adom-napi/src/kv.rs`
(`get_json`/`keys_matching`/`put_json`) e a ponte do Node é
`src/utils/native-kv.ts` (`kvPeek`/`kvKeys`/`kvSet`/`kvForget`): abre o mesmo `config.cache.dbPath`
(`:memory:` quando `CACHE_PERSIST=false`), não mantém L1 e não regrava no
SQLite. A escrita é do gateway/worker; a fila, o marker e a blacklist (`dead`)
do Chupim já vão por ele (`kvSet`/`kvForget` na ponte), e o Node só espia
(`kvPeek`/`kvKeys`).

**Estado do Chupim no KV nativo.** Fila (`autofetch:v3:q:`), marker
(`autofetch:v3:m:`) e blacklist (`autofetch:v3:dead:`) estão em
`RUST_OWNED_PREFIXES` (`AUTOFETCH_NATIVE_PREFIXES`): o Node não os sobe no L1
nem os grava/poda no SQLite — lê e escreve pela ponte (`native-kv.ts`; os
consumidores são `autofetch.ts`, `autofetch-marker.ts`, `autofetch-keys.ts`).
`pf:` (prefetch E+1), `sup:` (represados) e os registros de obra (`o:`/`er:`)
também estão no KV nativo: o namespace `autofetch` entrou INTEIRO em
`RUST_OWNED` (L6) — `pf:` é reservado pelo gateway
(`rust/crates/adom-server/src/next_episode_prefetch.rs`), `sup:` é escrita e
drenada no Rust e `o:`/`er:` não tocam o L1. `cache.clear()` e
`clearNamespace('autofetch')` apagam o namespace inteiro
(`clearAutofetchNative`) e o resto pelo `clearWhere`. O dado antigo do
`cache.db` continua legível: é a MESMA tabela `cache`, a MESMA chave e o MESMO
valor/TTL — só o transporte mudou, sem migração.

**Worker nativo do Chupim (estado real, `rust` @ `97f9240f` + leva C1).** O
ciclo inteiro está no gateway e liga com `AUTOFETCH_WORKER=on` — o compose traz
`${AUTOFETCH_WORKER:-on}` (`docker-compose.yml:68`), o `.env` da VPS vence a
interpolação e o `env_file`, e `worker_enabled()` aceita só o literal `on`
(`autofetch/mod.rs:128-130`). `scripts/check-autofetch.sh` confere
`enabled`/`phase` pela admin de loopback
(o log de boot não distingue `prepared` de `active`). Arquivos-âncora, todos sob
`rust/crates/adom-server/src/autofetch/`: `vault.rs` (cofre em RAM por
`adapter:conta`, TTL `DEBRID_AUTO_FETCH_TTL` default 6 h, LRU
`DEBRID_AUTO_FETCH_VAULT_MAX` default 64, `Debug` redigido, buffer zerado no
`Drop`), `enqueue.rs` (com `enqueue_items.rs` e `enqueue_drain.rs`: **escritor
único** da fila v3), `recheck.rs` (com `recheck_expire.rs`, que escreve a
represa `sup:`), `serve.rs` (laço `current_thread` sobre canal `mpsc`, timers
lidos dos lotes), `ports.rs` (adaptador `PortedDebrid` sobre o `adom-debrid` e a
**fábrica por conta** `factory(vault, build)`), `build.rs` (fábrica de
**PRODUÇÃO**: os cinco serviços, um `RdGateExecutor` por processo e os fatos da
AllDebrid lidos do `cache.db`; `boot::production_factory` só a monta com a trava
ligada e o cofre vivo) e `worker.rs` (config `autofetch-worker:v1:config`, canal
e painel: `GET /autofetch` e `POST /autofetch/config|pause|drain|suppressed-drain`,
em loopback + token). Fora dessa pasta: `tail_effects.rs` é a **porta única** —
alimenta o cofre com o `encoded` de cada lote e entrega `adapter:sha256(chave)`
ao sink (sem escopo derivável, o efeito volta ao Node), `rd_warmer*.rs` é o
aquecimento do RD nativo e `adom-debrid/src/alldebrid_sweeps*.rs` são as
varreduras de conteúdo da AllDebrid (agendador em
`adom-server/src/al_sweeps.rs` + `al_sweeps_env.rs::spawn`, chamado UMA vez por
`proxy::run` — `rust/crates/adom-server/src/proxy.rs:99-102` — e mantido vivo
até o fim do `axum::serve`; o `main.rs` não monta nada).

Já é nativo: fila/marker/blacklist (`autofetch:v3:q|m|dead`), as decisões puras
(cascata, `recheck_step`/`lot_outcome`/settle LRU), o cofre, o enfileiramento, o
recheck, o laço, o painel do worker, o `dub_audit`, o `rd_warmer` (sonda com
chave do cofre e ledger `rdc:v2`) e o **executor** das quatro varreduras da
AllDebrid (decisão pura + `apply_plan` com `may_delete` fail-closed).

Continua no Node (ver a subseção seguinte): `adsub`/`adprot` (marcas de posse e
retenção que o nativo só LÊ) e o `harvester_enqueue` — o agendamento das
varreduras da AllDebrid **não** está mais nessa lista (é o `al_sweeps` citado
acima). Sonda, Season Pack Fill, represa e evicção **saíram** dessa lista
na leva C1 — e o despacho por `kind` (`serve_jobs.rs:57-65`) é o que as liga ao
canal: `BR_PROBE`/`SEASON_KEY`/`AUTOFETCH_BATCH`. O corte do TS do Chupim foi
**executado** na leva B4 (2026-10-28): ver "Corte do TS do Chupim" abaixo.

#### Leva C1 — o que o worker nativo já consome (2026-10-28)

- **`autofetch_batch`** — `serve_jobs.rs::Engine::batch` → `enqueue::run` (hold antes
  da checagem, cascata, portões e o **escritor único** da fila
  `autofetch:v3:q:`) → `recheck::schedule`; o dreno do lote terminal é
  `enqueue_drain::drain_one`. Sem escopo no cofre o passo é pulado com
  `no-credential`: a fila espera, não morre.
- **Represa `sup:`** — escrita por `recheck_expire.rs` e agora **drenada de
  verdade** por `suppressed_step::drain` (`DrainReport` com
  `retried`/`dropped`/`kept`/`failed`/`operations`/`depth`/`at`). O
  `POST /autofetch/suppressed-drain` chama o passo e devolve `effect:"applied"`
  quando houve chamada de serviço; o `GET /autofetch` publica `suppressed`,
  `suppressedSource` e `lastSuppressedDrain`. O id é RELIDO imediatamente antes
  do `remove` — o Node usava o id do começo da passagem, que outro ator pode ter
  trocado. Desde 2026-10-29 a ação do painel **não tem dreno local**: com
  `worker-disabled`/`kv-unavailable`/`factory-unavailable`/`drain-failed` (ou
  admin fora) ela responde `ok:false` + `native-unavailable`; `empty`/
  `nothing-eligible` é sucesso com zero. O fallback antigo era segundo dono da
  represa e, no RD, apagava fora do `shared_gate`. O `drainSuppressed` TS virou
  oráculo (`test/helpers/pipeline-oracle/autofetch-suppressed-drain.ts`).
- **Evicção F6** — `evict_step` (política pura: a régua do crate decide QUEM
  pode sair, com vetos fail-closed de `transfer_id`, nome autoritativo, retenção
  BR, marker de outra obra e `overflow`) + `evict_job.rs` (produção: lê os fatos
  do KV e grava o `adrm`). `mod evict_step;` está declarado
  (`autofetch/mod.rs:55-56`) e `serve.rs::timers` chama a passagem com teto por
  RODADA (`evict_left = gates.max_per_run`, `:175-176`). A porta `evict` só
  existe na AllDebrid (`adom-debrid/src/autofetch_ports_evict.rs`) e o
  kill-switch nasce OFF (`DEBRID_AUTO_FETCH_EVICT_FALLBACK`, com
  `DEBRID_AL_CLEANUP_KILL` por cima); `may_delete` vale nas DUAS camadas.
- **Despacho por `kind`** — `serve_jobs.rs::Engine::batch` (`:57-65`) roteia
  `BR_PROBE`/`SEASON_KEY`/`AUTOFETCH_BATCH`; `Job.kind` viaja no canal
  (`enqueue.rs:46-57`, `tail_effects.rs:63-70`) e kind desconhecido vira
  `Skip("unknown-kind")`. `br_probe` sem colhedor é recusado no `submit`
  (`mod.rs:105-107`) e fica no `NativeTailEffects` como `Routed::Deferred` (conta em
  `rejected`, sem transporte Node): não fica na fila, mas também não é executado.
- **Sonda `br_probe`** — `probe_job::run` → `probe_step::{plan,execute}`: alvo
  index-only ∩ pt-BR, KV `autofetch:v3:probe:<sha256>`, `pending` só depois de a
  fila do colhedor confirmar; `BR_PROBE_TTL_S` lido a cada job e lease com piso
  de 10 min (`PENDING_LEASE_MS`). Quem finaliza o estado é o colhedor
  (`harvest/settle.rs:99-107`), na ordem `found` > `capped` > `empty` >
  `failed`: corte do teto (`DrainOutcome::truncated` → `Settlement::capped`)
  grava `capped`, nunca `empty` (que vale 12 h).
- **Season Pack Fill** — `season_step` registra no KV e `season_fill.rs`
  preenche: pack pronto consome o índice (`autofetch:v3:season:`) e invalida o
  `streams.db` na ordem `peek` → `sink` → `take` — só consome depois de
  invalidar. `is_pack` é DERIVADO do título (o Node persiste o booleano) e
  `cache_check_honest` é estático ⇒ RD não preenche (falha fechada).
- **Goldens de contrato** — `rust/golden/autofetch-{probe,season,evict,suppressed}-step.jsonl`
  (+ `.manifest.json`) com `kind: "contract"` e `oracle: null`, gerados à mão
  por `scripts/golden/contract-autofetch-steps.mjs` (o `--check` é read-only).
  O `expected` documenta a decisão do contrato, não paridade com o TS.

#### Riscos conhecidos e fatos que ainda são do Node (2026-10-28)

| Divergência/risco | Efeito |
|---|---|
| **divergência conhecida** — `cache_check_honest` estático para RD (`season_fill.rs:114`) x `cacheCheck` dinâmico no Node (`src/debrid/registry.ts:66`) | lote de RD nunca preenche: falha fechada, cobertura menor que o TS |
| **divergência conhecida** — `readded` só na porta (`autofetch_ports_evict.rs:332`); o lado TS que o contava (`alldebrid-fallback-evict.ts`) saiu na B4; segue ausente de `evict_step::plan` (`evict_step.rs:175`) e do veto `may_delete` (`:63-73`) | anti-re-add não aparece no contador do plano/painel |
| **resolvida** — `DEBRID_AUTO_FETCH_SETTLE_MS`/`_STALL_STREAK` agora têm consumidor: `due_at` escolhe o intervalo pelo modo do lote (`recheck.rs:193-198`) e o passo recebe `stall_threshold` (`recheck.rs:277-279` → `adom-autofetch/src/v3/recheck.rs:66-88`) | os dois knobs voltam a mover o laço; `.env.example` não os lista mais como "não lidas" |
| **divergência conhecida** — `env_flag` da sonda faz `trim()` (`probe_job.rs:104`) x régua sem `trim` do pool (`enqueue_gates.rs:109-117`) e do Node (`String(env \|\| 'true') === 'true'`) | `AUTOFETCH_BR_PROBE=" true "` liga a sonda e desliga os pools |
| **resolvida** — o marker do aceite nativo passou a carregar `obra` (`enqueue.rs:299-316` via `obra::marker_meta`) e o registro F2 é gravado no próprio commit (`enqueue_obra.rs:294-295`) | a evicção não depende mais do Node para `evict-no-marker`/`evict-no-record` |
| **resolvida pelo corte** — `is_pack` derivado do título (`season_fill.rs:119-122`) x booleano persistido no Node (`autofetch-lot-state.ts`, removido na B4) | não há mais escritor de lote no Node: o lote que o nativo lê é o dele |

Nenhuma das divergências de paridade foi resolvida lendo o código: o nativo é
fail-closed em todas (não preenche, não apaga, não aceita), então o custo é
cobertura menor — nunca perda de acervo. A exceção é o `trim()` do
`AUTOFETCH_BR_PROBE`, que LIGA a sonda onde os pools ficam desligados.

Fatos que o nativo NÃO produz — e que por isso continuam no Node depois do
corte: `adsub`/`adprot` (marcas de posse e retenção que o nativo só LÊ) e o
`harvester_enqueue`. O marker com `obra` e o registro F2
`autofetch:v3:o:<digest>` saíram dessa lista: o aceite nativo grava os dois
(`enqueue.rs:299-316`, `enqueue_obra.rs:294-295`) e a ponte napi grava o mesmo
marker. O agendamento das varreduras da
AllDebrid segue `ReadOnly` até as provas por linha.

#### Corte do TS do Chupim (leva B4, 2026-10-28)

O corpo TS do Chupim **saiu**: os **19** arquivos da classe (a) — cascata e pools
(`autofetch-candidates|seeds-pool|policy|fallback`), laço e fila
(`autofetch-runner|batch|drain|recheck|settle|expired|terminal`), estado do lote
(`autofetch-index|lot-state|progress|season-index`), os portões do lote
(`autofetch-gates`), a sonda (`br-probe.ts`) e o resumo do trace
(`autofetch-chupim-trace.ts`) — mais a evicção de fallback do
AllDebrid (`alldebrid-fallback-evict.ts`) saíram de `src/`;
`services.autofetchRunner` saiu do registro de serviços e `evictFallbacks` saiu
de `alldebrid.ts`. O método opcional do `DebridAdapter` fica **sem
implementação de propósito**: `autofetch-evict.ts` lê a ausência e não tenta
outra via, então nada é apagado por omissão.
**Registro histórico da ponte removida na Etapa 4:** antes dela,
`/internal/search/effects` executava apenas `harvester_enqueue`
(`rd_warmer` foi para o gateway na fatia 1 da Fase 2); `rd_warmer` e os três
efeitos de trabalho (`autofetch_batch`, `br_probe`, `season_key`) eram aceitos
e somados em `nativeOnly`, sem executor Node. A rota e o cliente Rust foram
apagados; o tail atual usa `UnownedTailEffects` local, sem POST.

Por que o corte pôde ser feito: o `docker-compose.yml` traz
`AUTOFETCH_WORKER: "${AUTOFETCH_WORKER:-on}"` (o `.env` da VPS vence) e o laço nativo despacha os três
kinds por `Job.kind` — lote, sonda e season —, de modo que o TS só recebia o
efeito quando o canal recusava. Manter os dois era manter dois donos do mesmo
lote.

Rollback: **imagem/commit anterior**. `AUTOFETCH_WORKER=off` deixou de ser
rollback — desliga o laço e o efeito de trabalho segue ao Node, onde a forma é
aceita, o `kind` só soma em `nativeOnly` e nada executa (o lote morre; o 202
volta com `nativeOnly` e sem `rejected`). O degrau de
env do `DEPLOY.md` §8.3 saiu junto com o TS; o checklist de medição é o §8.4.

SWR só serve o que o `finish` promoveria a completa: `partial === false`,
`debridKnown === true` e pelo menos um stream **tocável** (`url` ou
`infoHash`). Item de aviso (`name` + `externalUrl`) não conta — senão a
janela de graça estenderia o estado ruim.

Hit de `raw` **não** pinta o card de status: medição ~0ms mentiria "online"
com o indexer no chão. `/all` do Jackett (sem `JACKETT_INDEXERS`) não passa
por `queryIndexer` e **não** usa o cache bruto — fora de escopo de propósito.

TTL de resultado vazio é curto (`RAW_CACHE_EMPTY_TTL`): 200 com zero itens
pode ser rate-limit, e herdar o TTL cheio congelaria o vazio.

Cotas do L1 (`cache-quotas.ts`): `streams` 2000, `raw` 800, `dlmag` 4000,
`idx` 2000, `rdc` 14000, `autofetch` 4000, `mag` 50000, `mag_meta` 1 (o agregado
único dos contadores duráveis do banco de magnets), teto global 93000. `raw` é o namespace
gordo (~100 KB no pior caso); não suba a cota sem refazer a conta de memória do
container de 3g. O `mag` é o oposto — entrada minúscula (`1` + chave de ~70 B,
~400 B com o overhead do Map), então 50.000 custa ~19 MB. A conta que fecha NÃO
é a soma das chaves nomeadas de `QUOTAS` (91.721): `quotaFor` devolve `__default` (500)
para todo nome sem entrada própria, então o universo honesto é a **união** de
`QUOTAS` com `NAMESPACE_VERSIONS`, mais o balde `__default` das chaves sem `:`
— 92.221 contra o teto de 93.000, folga de 779 (cabe ~1 balde `__default` de
500; um segundo namespace novo sem cota própria estouraria o teto).
Essa conta é refeita no teste (`cache-namespaces.test.ts`), que também
exige **cota explícita para todo namespace versionado** — sem a segunda guarda,
`dinv`, `harvest`, `notify` e `seed` viveram de fallback e a soma real passou do
teto em 1.051 sem nenhum teste reclamar (medido no container: `cache.evicted =
1051` com todos os namespaces dentro da própria cota). Teto global **igual ou
abaixo** da soma do universo reintroduz o despejo global antes da repartição por
namespace (foi bug real).

O banco de magnets VIVO (`data/magnets.db`) NÃO entra nesta conta: é SQLite
próprio, sem cota, sem TTL e sem versão de namespace. A URI por hash que antes
morava no cache (`muri:`) agora é do banco — não há namespace `muri` em `QUOTAS`
nem em `NAMESPACE_VERSIONS`, e o prefixo legado é descartado no boot; o teto
global segue **93.000**.

Cota é capacidade, não permanência: quem tira registro do `mag` no dia a dia é
o TTL (`MAGNET_ALIVE_TTL`/`MAGNET_LIE_TTL` 7 dias, `MAGNET_BAD_TTL` 24 h).
Despejo por cota apaga do L1 **e do L2** (`forgetMany` roda `DELETE`), e o
`loadFromDisk` descarta o que passa da cota no boot — não existe reservatório
maior no SQLite esperando.

Fase 3 (cache de disponibilidade por hash) **está** no código, com o dono
invertido pelo corte Rust: o namespace `davail:v1` é **RUST_OWNED** e o store é
o `DavailStore` (`rust/crates/adom-index/src/davail_state.rs`), na mesma tabela
`cache` do `data/cache.db` — chave `davail:v1:<adapter>:<conta>:<hash>`,
veredito `1`/`0`. Quem grava em produção é **só o play nativo**:
`note_unavailable` (`play_effects_native_writes.rs`) grava o NEGATIVO com o TTL
lido do env `DEBRID_AVAIL_NEG_TTL` (default 120 s), e o gate `ttl<=0` desliga a
janela. O positivo medido de produção é o `mag:alive` (`mark_alive`, mesmo
aplicador do play) — não existe `put(true)` de produção: o davail=1 só nasce no
oráculo de teste (`test/helpers/pipeline-oracle/play/davail.ts`). Detalhes que
não são óbvios lendo só a chamada:

- os **guards de prazo voltam antes** de qualquer evidência guardada, de
  propósito: a resposta é do prazo, não do cache;
- serviço `unusable` **não grava nada** — a culpa é da conta, não do hash, e
  gravar `0` congelaria o erro por todo o TTL negativo;
- o **leitor** de produção é o gateway, fora do build de busca: ele resolve o
  `releaseStatus` do catálogo com ledger RD → davail → `mag` Alive (positivo
  vence negativo, `account_catalog_facts.rs`). O Node não lê davail: pela ponte
  napi (`debrid-state-native.ts`) só faz sweep e clear. O veredito do check da busca vive em memo RAM
  (`debrid_seam.rs`) — **o build de busca NÃO lê davail do disco**;
- o `alive-as-cache` da fase (o `mag:alive` pintar ⚡ quando a checagem
  degradou ou omitiu o hash) sobreviveu SÓ no oráculo de teste
  (`test/helpers/pipeline-oracle/debrid-instant-steps.ts`, atrás de
  `DEBRID_ALIVE_AS_CACHE`, default off) — não há caminho de produção;
- manutenção: o sweep é nativo (vencidas + teto por ordem de escrita),
  disparado pelo relógio de 10 min do Node (`mag-davail-sweep.ts`), e o clear
  do dashboard passa pela ponte (`dashboard-actions-cache.ts` → `cache.ts`).
  Não há rota de clear na admin 8711 para davail (e não vale criar — ver mag).

O gate de 30% (`debrid.check.repeated / debrid.check.hashes` em 15 min) era o
critério para *implementar*. Já está implementado; hoje esse par de métricas
serve para **calibrar os TTLs**, não para decidir se a fase existe.

**O Real-Debrid tem três namespaces irmãos, separados de propósito (G1).** O
antigo `rdc:v1` nasceu **misturado** — a mesma chave `rdc:v1:<hash>` convivia
com o cache por título do Torrentio (`rdc:v1:trt:...`) e com a fila do warmer
(`rdc:v1:wq`) sob o MESMO prefixo. Cada um migrou para o próprio balde:

- **`rdc:v2:<hash>`, ledger de hashes.** Veredicto `hit`/`miss`/`blocked` por
  hash, sem `adapter`/`apiKey`/`accountScope` (o CDN do RD é do serviço, não da
  conta). É o namespace irmão do `davail` no MESMO L1/L2: herda a cotação do
  cache global, tem backoff exponencial no miss e precisa que `blocked`
  sobreviva a caminhos atrasados. `davail` grava `0`/`1` por conta e envelhece
  rápido no negativo — não "consolide" os dois em um só.
- **`rdt:v1:trt:<type>:<id>`, cache por título do Torrentio.** Guarda a resposta
  do oráculo por **Obra**, não por hash, com TTL próprio (~6h). Separado do
  ledger para o histórico por título não disputar cota com o veredicto por hash.
- **`rdq:v1:wq`, fila persistente do warmer.** Uma única chave que carrega o
  array de trabalho pendente. Isolado do ledger porque a fila não é histórico
  reconstructivo — é estado vivo; o bump do `rdc` tem que sobreviver ao contrário.
  Desde a Fase 1 (`4b640cbb`) o namespace `rdq` inteiro é `RUST_OWNED` e ganhou
  irmãs: `rdq:v1:hour` é a quota e `rdq:v1:uncertain|owned` são o intent/posse
  duráveis do warmer nativo — ver o registro na seção de debrid.

O bump de `rdc` v1→v2 (via `cache-keys.ts`, `NAMESPACE_VERSIONS`) executa uma
limpeza **one-shot e idempotente** no boot: descarrega, numa única passada,
**todos** os `rdc:v1:*` — misses suspeitos históricos (inflados pelo eco antigo
do oráculo) e os legados `trt`/`wq` embutidos. Na segunda subida a versão já é
v2, então a passada não se repete, e nada se perde funcionalmente: o Torrentio
é reconsultado e a fila é re-enfileirada sob demanda. `rdc:v2`, `rdt:v1` e
`rdq:v1` sobrevivem ao bump.

---

## Índice de releases e o addon como servidor (`idx:v14`, PLANO_MAGNETDB... ver
## PLANO no repo)

O addon responde do PRÓPRIO índice quando ele cobre a obra, e usa o Jackett
como alimentador assíncrono. Dois caminhos que não compartilham relógio:

```
RESPOSTA (<500ms):  /stream → idx + dinv → checagem no debrid → lista
COLHEITA (fundo):   fila de obras → Jackett com orçamento largo → filtro → idx
```

- **Dono do `idx:v14` (F3.1):** o Rust é o único escritor. `release-index.ts` é fachada sobre o `IdxStore` (`release-index-store.ts`, napi síncrono; store em `rust/crates/adom-index`). O Node não grava o `idx:` no L1 nem no SQLite; o boot não carrega, não expira e não descarta versão velha; `set`/`persist`/`forget` recusam o namespace; `clear-cache` do `idx` e `cache.clear()` chamam `clearIdxStore()`. Prefixo morto some no `open` do `adom-index`; expirado some na leitura e no `enforce_quota`. Perdas: `search.idx.routed` e `search.idx.protCap` não contam mais. Sem `INDEX_OWNER=node`: rollback = commit/imagem anterior. Detalhe em `docs/rust-index-bank-contract.md` (F3.1).
- **`src/utils/release-index.ts`** guarda por obra (`idx:v14:<imdbId>[:S:E]`) o
  mínimo da release `{ hash, title, size, indexer, isBr, quality, seeders,
  seenAt }`. Invariantes: sem config/credencial na chave (compartilhado entre
  instalações DE PROPÓSITO — guarda o que EXISTE, nunca o que está pronto em
  qual conta); só o que passou pelo filtro de relevância; dedupe por hash;
  item `fromAccount` NUNCA entra (é conhecimento da conta, não evidência
  pública). `seeders` é foto datada — quem ordena é o `sortAndLimit` sobre o
  estado atual.
- **Fast-path da conta** (`ACCOUNT_FAST_PATH`): inventário suficiente
  (`minReleases`) dispara `stopWhen` no `collectWithinWindow` — resposta sai
  na hora `partial` e o passe tardio de sempre promove. Não confundir: a
  resposta parcial com `cacheMaxAge: 0` é o que impede o cliente de segurar
  lista pobre.
- **Leitura do índice (Fase 3):** `idxPoolCovered` decide "índice cobre" com a
  MESMA noção de pool do autofetch (BR dublado → dublado global → melhor
  swarm). **Contagem pura nunca decide**: temporada só com legendado não pode
  impedir a busca BR dublada de rodar. Lacuna → caminho atual inteiro +
  colhedor enfileira a obra.
- **Fast-path coberto consulta só BR/prioritários.** Quando o índice cobre a
  obra, a janela crítica chama `collectRaw` com `taskScope:'priority'`: só as
  tarefas BR isoladas rodam (elas já viram o `score` do índice; a fonte viva
  atualiza a evidência). Os **globais já cobertos não são consultados nem
  marcados falhos** — eles ficam no enriquecimento de fundo
  (`taskScope:'nonpriority'`), que alimenta o índice e promove pelo mesmo
  `latest-writer`, sem transformar um hit do índice em espera pelo caminho
  inteiro. O `/all` agregado não participa desse caminho.
- **`pending`/`slow` no contrato atual.** Como a resposta pode sair antes de
  indexer lento terminar, o lote tardio pode gerar lista `partial` e itens de
  fallback do acervo (selo 📦). O medidor para decidir calibração futura é
  `fallback.items.injected` (acumulado desde o boot) no `/metrics.json` da VPS:
  se ele estiver alto de forma sustentada, a próxima decisão pode ser ignorar
  `JACKETT_SLOW_INDEXERS` quando o único motivo for `pending` (lento que ainda
  não respondeu). **Não altere essa política agora** — é diagnóstico, não
  auto-tuning; nenhum caminho lê esse contador para mudar comportamento.
- **Colhedor** (`harvest:*`): fila persistente numa chave única
  (`harvest:v1:q`), alimentada por busca com lacuna e episódio seguinte
  (dedupe TTL 12h). Freio de atividade em JANELA DESLIZANTE
  (`activity.recentUserTraffic`) — diferente do `hasUserTraffic()` de boot que
  o warmup usa. Consulta sequencial com intervalo mínimo por indexer e teto
  horário: reduz carga total, mas não pode virar crawler. Correções de
  2026-08-30 (`1062ef8` — tarefas M1–M6 do **plano do colhedor**
  (`docs/superpowers/plans/2026-08-30-colhedor-correcoes-cobertura-br.md`),
  rótulos do plano, não os milestones do `PROJECT.md`): o `harvestOne` captura
  UM snapshot do `harvesterLive.effective()` por obra — knob mexido no painel
  vale para a colheita em fundo, não só para o tick; as releases enviadas ao
  warmer RD saem ordenadas por score (BR dublado 80 / dublado 40 / resto 5,
  melhor score por hash) ANTES do corte top-10; o quota-warn da conta respeita
  cooldown (`HARVEST_QUOTA_WARN_COOLDOWN_MS`, default 6h) em vez de consultar
  a API a cada vez; o bludv cai na query original quando a pt-BR é nula; a
  varredura pt-BR processa a fatia que couber no teto horário em vez de
  tudo-ou-nada (conta `harvest.sweep.partial`); e obra descartada após 3
  retentativas conta `harvest.capped.dropped` em vez de sumir sem rastro.
- **O colhedor pula o card que o RASPADOR já cobre** (`crawl-coverage.ts`,
  2026-09-30; kill-switch `CRAWL_COVER_HARVEST`). Os dois alimentam o mesmo
  acervo e o raspador lê o site inteiro; consultar o mesmo card pelo Jackett
  obra por obra era trabalho em dobro. Coberto = motor e site ligados, FORA de
  simulação, carga inicial concluída (cursor de sitemap gravado, ou listagem em
  `sweep`) e fila até `CRAWL_COVER_MAX_PENDING` (50) — `error` fora da conta, é
  página que o site quebra. Só a colheita COMPLETA pula; a sonda dirigida e a
  busca ao vivo seguem consultando o site. Memo de 60 s (2–4 ms por cálculo no
  `crawl.db` real). Métrica `harvest.skipped.crawlCovered`.
- **Index-only** (`JACKETT_INDEX_ONLY_INDEXERS`, default:
  `redetorrent-cardigann`, `apachetorrent-cardigann`, `hdrtorrent-cardigann`,
  `1337x`): ficam FORA do caminho da resposta e
  DENTRO do sistema via colhedor. Latência medida de 8–31s contra orçamento
  total de 20s os derrubava no breaker a cada busca, e o retry PT→título
  original consumia o MESMO orçamento. O 1337x entrou por medição própria:
  busca fria de 12,2–19s (Cloudflare re-resolvido) e redirect `/dl/` de
  1,8–6,5s contra orçamento de 4s. O filtro roda antes do plano de busca —
  vale MESMO quando o usuário seleciona o indexer na config; se todos os
  selecionados forem index-only, NÃO há fallback `/all` — a obra entra na
  fila do colhedor pelo caminho de sempre (miss/gap). Index-only também ficam
  FORA das varreduras pt-BR (tardia da busca e do colhedor): eles já são
  consultados individualmente pela fila, com orçamento TOTAL dedicado
  (`JACKETT_INDEX_ONLY_HARVEST_TIMEOUT_MS`, default 90000, aplicado SÓ no
  colhedor/fundo — nunca na busca viva nem em indexer comum); a resolução do
  magnet permanece em `JACKETT_RESOLVE_DOWNLOAD_INDEXERS`. Separado de
  `JACKETT_SLOW_INDEXERS`: lá o problema é o agrupamento do plano; aqui é
  PRESENÇA na resposta. O `hdrtorrent-cardigann` entrou nesse tier em
  2026-09-19, junto com o resolver local (porta 8707) que contorna a busca
  direta quebrada do site (`hdrtorrents.net` devolvia a homepage). A fonte
  NÃO volta ao caminho AO VIVO sem medir de novo — o breaker aberto era o
  sintoma, não a causa.
- **Mico Leão Dublado V2** (`src/providers/mico.ts`) é um **card virtual** de
  indexer: id `mico` no catálogo da `/configure` (`jackett-catalog.ts` o anexa),
  governado por `ji`/`ip`/`jl` como os do Jackett, mas consultado por IMDb fora
  do Jackett (o Cardigann só manda texto). Por isso `jackettOnly` o retira de
  toda lista que vira consulta ao Jackett (`effectiveJackettIndexers`, plano da
  coleta, varredura de cauda) — `ji` só com ele NÃO cai no ramo "sem seleção".
  Na busca viva é tarefa BR prioritária (como o bludv); no colhedor só com
  `MICO_HARVEST`. Matching fraco (medido 5/48 hashes úteis): sempre passa pelo
  `filterRelevantRaw`. Como os indexers, grava TUDO que devolve no banco vivo
  (`captureItems`, fonte `mico`, antes do filtro) com um magnet montado dos
  trackers de `sources` — sem `dn=`, porque o título do Mico é texto do post,
  não nome de torrent — e entra no estado vivo da coleta (`noteStart`/
  `onQueryResult`), então a reserva 📦 cobre o Mico quando ele cai. `/test-indexer.json
  ?id=mico` usa `mico-diag.test(q, type)`: `q=tt…` para filme e
  `q=tt…:S:E&type=series` para episódio; sem `q`, mantém o filme padrão.
  Knobs: `MICO_ENABLED` (default true, some o card),
  `MICO_DEFAULT` (default false, entra no `ji` de instalação nova). Desde a
  **Fase 1 do raspador** (2026-10-02) o Mico é também o NONO site da raspagem
  (`crawl-sites/mico.ts`, ver o bloco do motor multi-site): quando o raspador
  já o cobre (`crawl-coverage.ts`), o colhedor **pula a consulta de FILME e de
  SÉRIE** (métrica `harvest.skipped.crawlCovered.mico`) — o catálogo foi lido
  inteiro direto na API (a **Fase 2** emite `tv_show` também). A busca AO VIVO
  não muda. O núcleo de fetch é compartilhado (`fetchMicoStreams`, que devolve
  `{items, ok}` — o `ok` é sinal do breaker AO VIVO e o raspador o ignora), mas
  o raspador tem throttle PRÓPRIO e NUNCA reutiliza o breaker da busca ao vivo.
- Kill-switches: `RELEASE_INDEX=false` / `RELEASE_INDEX_TTL=0` (índice),
  `ACCOUNT_FAST_PATH=false`, `HARVEST_ENABLED=false`.
- Critério de aceitação do plano: busca responde com o Jackett FORA do ar —
  coberto pelo teste "Fase 3: Jackett FORA DO AR" em
  `test/index-fast-path.test.ts`.

---

## Raspagem de sites BR — motor multi-site (Fase 8, itens 8.0–8.4)

O colhedor de indexers responde a `/stream`. O **raspador** é o outro
sentido: ele próprio visita o site BR, pagina por página, e alimenta o acervo.
Hoje ele roda **multi-site em PARALELO limitado** (`crawl-dispatch.ts`, desde
2026-09-30) — até `CRAWL_MAX_PARALLEL` sites (default 3; 1 = o serial antigo),
UM passo por site por vez, e só com o app ocioso. Cada site segue o PRÓPRIO
ritmo (`delayMs` contra o `lastActiveAt` dele): nenhum site recebe mais
requisições por minuto que no serial, só deixa de esperar o vizinho. Os sites
de `CRAWL_FLARE_SITES` (RedeTorrent, BLUDV) formam uma faixa ÚNICA — o
FlareSolverr atende um pedido por vez e é o mesmo da busca. Motivo medido na
VPS: com o motor serial rodando, 9,5% de CPU e 379 MB de 3 GB — o tempo era
espera de rede. No Docker local, 3 sites em paralelo deram ~390 páginas em
8 min (~2.900/h) com taxa de erro igual à do serial (1–2,5%, timeout do site
ou HTTP 500 dele). O `tick` espera só os passos que iniciou; o timer é
`setInterval` e não espera, então a vaga de quem terminou é ocupada no ciclo
seguinte. Restart retoma do ponto (cursor da listagem, fila e `inflight`
recolocado na fila — medido: Apache página 41 → seguiu, 583 pendentes intactas). O transporte, porém, deixou de ser uniforme: os sites sem
desafio vão por fetch direto, e o RedeTorrent (medido 100% atrás de
Cloudflare) passa pelo FlareSolverr — que atende uma requisição por vez e é o
MESMO que a busca usa, o que só fecha porque os dois correm em janelas ociosas.

**O registro é uma tabela fechada** (`crawl-sites/registry.ts`): os oito cards
BR do Jackett mais o addon **Mico Leão Dublado** (nove no total), cada um com
`id` (é o do CARD do Jackett — é ele que amarra o item raspado à reserva por
indexer; no Mico é o id do card VIRTUAL), rótulo e o par `module`/`exportName` — a
fábrica lazy e o export nomeado, ou `null` + `note` quando não há adaptador. A
ordem da tabela é a dos CARDS, não a de rollout (que é do operador:
Nerd→TDF→Comando→Rede→Apache→HDR→BLUDV→Mico). `vacatorrent`, `nerdfilmes`,
`torrentdosfilmesv2`, `comandotorrents` e `redetorrent-cardigann` começaram
por sitemap; `bludv-cardigann`, `hdrtorrent-cardigann` e
`apachetorrent-cardigann` são os três que entraram depois, sendo os dois
últimos os **primeiros sem sitemap**. Quatro cards não herdam o
nome do profile (`torrentdosfilmesv2`↔`torrentdosfilmes`,
`redetorrent-cardigann`↔`redetorrent`, `bludv-cardigann`↔`bludv`,
`hdrtorrent-cardigann`↔`hdrtorrents`): a ponte é o próprio adaptador, que
pergunta a instância pelo NOME (ver o bloco de cada um). `ensureSite(id)`
resolve e memoiza **por id** (Map) e devolve `null` explícito com warn — id
fora da tabela nunca vira adaptador. **Não "varra `Object.values` chamando
função desconhecida"**: o registro só carrega o export que ele mesmo nomeia.

**Um card sem adaptador aparece no status como "adaptador pendente"** — que é
diagnóstico, não sumiço. O `module: null` é o estado CORRETO de um site que
ainda não foi escrito; ele não é placeholder para "ligar depois". A ordem de
escrita dos adaptadores foi BLUDV (sitemap Yoast) → HDRTorrent (listagem) →
ApacheTorrent (listagem), e o `SITE_TABLE` mantém o card com `module: null`
até existir o módulo. **Hoje os NOVE cards têm adaptador** (oito BR do Jackett
mais o Mico) — a trava que
sobra para o catálogo do painel exercitar é a de "fora da tabela", e
`registry.adapterIds()` é igual a `tableIds()`; se um dia divergirem de novo,
um site entrou na rotação sem adaptador.

**O Mico é o NONO site e o único que NÃO é card do Jackett**
(`crawl-sites/mico.ts`, Fase 1 do raspador, 2026-10-02; o homônimo
`../mico.ts` é a busca ao vivo). É um addon Stremio público consultado por
IMDb, e por isso o adaptador difere dos outros oito em três pontos:

- **URL sintética + IMDb pronto.** A identidade na fila é
  `<host do Mico>/crawl/movie/<tt>/` (o `url_key` é só o caminho e sobrevive à
  troca de host). O `fetchWork` devolve o `imdb` PRONTO, então o `crawl-page`
  **pula a identificação por TMDB/Cinemeta** (`identifyWork`) — a parte mais
  cara e frágil dos outros sites. O `title`/`year` que o adaptador devolve são
  SÓ diagnóstico: o recorder monta o contexto pelo IMDb (`crawl-recorder.ts`).
- **`lastmod` sintético como BALDE DE RELEITURA** (`bucketLastmod`, função
  pura). O catálogo não publica data, então cada obra é relida a cada
  `MICO_CRAWL_REREAD_DAYS` dias (default 14) e ~1/14 do catálogo "vira" por
  dia, espalhado pelo hash FNV-1a do IMDb (sem pico único de
  reenfileiramento). Propriedades garantidas e testadas: estável dentro do
  período, muda no período seguinte, espalha as obras e tem **máximo
  monotônico** (o cursor `advanceCursors` exige que o `max` não ande para
  trás).
- **Descoberta por PAGINAÇÃO SIMPLES — ARMADILHAS (medidas em 2026-10-02).** O
  filtro de gênero da API está QUEBRADO (`genre=<G>` devolve `metas: []`); a
  descoberta usa `GET /catalog/<type>/<MicoFilmes|MicoSeries>/skip=N.json`. Três
  fatos que a primeira versão errou (achou 334 filmes/155 séries de ~20 mil por
  tipo): (1) o `skip` é um índice BRUTO e `metas.length` NÃO o mede (a página volta
  deduplicada, 12–98 metas no começo, 50 depois), então o passo é FIXO — 25 abaixo
  de 1000 e 50 depois (`strideAt`). **Superado em 2026-11-14 (`6ff5cf97`)**: no
  Rust (`mico_discovery::walk_catalog`) o `skip` avança pelo `count` BRUTO da
  página viva (vazia/falha repete o último tamanho). Medido: o passo fixo sobrepunha
  70–75% (3–4× requisições) e, com página de 14 metas, pulava obras que nunca
  entravam na fila. Avançar pelo tamanho só sub-avança (sobreposição, deduplicada
  pelo `seen`), nunca abre lacuna; `stride_at` ficou como vocabulário do golden
  `crawl-parsers`; (2) a API devolve página VAZIA de forma
  INTERMITENTE (o mesmo `skip` ora vem 0, ora 50), então a vazia é reconsultada
  (`MICO_CRAWL_EMPTY_RETRIES`, 2) e o fim só vale após `MICO_CRAWL_END_AFTER_EMPTIES`
  (4) vazias seguidas — nunca a primeira; (3) o catálogo tem ~20 mil obras por tipo
  (~450 páginas), então o teto é `MICO_CRAWL_MAX_PAGES` (700) e sair por ele marca a
  descoberta TRUNCADA (`complete:false`). Tudo isso mora em `walkCatalog`
  (`mico-shared.ts`), usado por filme e série. Falha de UMA página é best-effort
  (`failures`, `complete:false`); falha TOTAL (primeira página cai ou nenhuma obra)
  **lança** com `withRequestCost`. Séries entram no `discover` SÓ com
  `opts.series.enabled` e emitem `tv_show` com `lastmod` de **30 dias**
  (`SERIES_REREAD_DAYS`); falha TOTAL de série NÃO derruba a de filme.
- **Descoberta incremental** (2026-10-06, `discoverKind` em `mico-shared.ts`).
  Medido na VPS: cada página do catálogo leva 2 a 2,7 s, mais o intervalo
  mínimo de 1 s, então a varredura completa dos dois tipos levava ~50 min e
  rodava a cada rodada incremental de 60 min. O Mico passava o tempo
  redescobrindo e a fila de séries ficou com 8.803 vencidas sem andar. Agora a
  completa roda por tipo no máximo a cada `MICO_CRAWL_FULL_SWEEP_HOURS` (24); a
  hora fica em `crawl_state` (`full-sweep:movie`/`full-sweep:series`) e só é
  gravada pela completa que VIU o fim (truncada ou com falha, a próxima tenta de
  novo). Entre elas a rodada lê do topo (o catálogo vem do mais novo para o mais
  antigo) e para após `MICO_CRAWL_KNOWN_PAGES_TO_STOP` (2) páginas seguidas só com
  obras já na fila. A incremental sai `complete:true` (sem falha, para não cair no
  retry curto da descoberta parcial) com `completeByKind` falso, então não move o
  cursor (que andaria para trás com o `max` de um pedaço do catálogo). Uma por
  dia basta para a releitura: o balde vira por DIA e o `lastmod` novo vale por
  14/30 dias. Fila zerada com a hora recente se corrige sozinha: nada é
  conhecido, a incremental lê até o fim. Medido contra a API real com a fila da
  VPS: 2 páginas por tipo, ~3 s no total.
- **Ritmo próprio** (2026-10-07, `ownPace` em `crawl-sites/registry.ts`). Medido
  no local: o Mico andava a 1 obra/s, batia o teto de 3.000/h em ~50 min e
  parava o resto da hora; além disso parava sempre que o app era usado (janela
  de ociosidade) e pulava um tique a cada página (espera do `delayMs` com o
  tique também de 500 ms). Esses três freios existem para proteger Jackett e
  FlareSolverr, que a busca ao vivo divide com o raspador; o Mico não usa
  nenhum dos dois e tem o próprio limitador (`MICO_CRAWL_MIN_GAP_MS`, isolado
  do breaker da busca). Por isso `isOwnPace` o tira de `teto-horario`
  (`assessSites`), da checagem de tráfego (`crawler.ts`) e do `pacedOut`
  (`crawl-dispatch.ts`), e o `onCost` não soma o custo dele no teto agregado,
  senão o Mico rápido pararia os outros sites. Teste de carga da API: 60
  chamadas a 4/s, todas 200, p50 63 ms. Com `MICO_CRAWL_MIN_GAP_MS=250` no
  local o ritmo foi a ~92 obras/min (uma a cada ~504 ms), contra ~52 antes; o
  limite agora é o tique do motor (menor `delayMs`, 500 ms). Depois do deploy, na VPS
  (9 sites na rotação, 3 vagas), o Mico ficou em `aguarda-rodizio` atrás de
  passos longos dos sites HTML; por isso o `pickBatch` escolhe o site de ritmo
  próprio antes e por fora das vagas, e ele em voo não conta no `maxParallel`.
- **Séries: episódios pela Cinemeta, progresso retomável** (Fase 2,
  `crawl-sites/mico-series.ts`; extraído pela catraca de 400 linhas — `mico.ts`
  orquestra e `mico-shared.ts` guarda as primitivas puras/throttle/página de
  catálogo, sem ciclo). O stream de série é POR EPISÓDIO
  (`/stream/series/<tt>:<S>:<E>.json`), então `fetchWork` lista os
  episódios-alvo pela meta da Cinemeta (`getMeta('series', tt)`): só as
  `MICO_CRAWL_SERIES_MAX_SEASONS` temporadas mais recentes (default 2), da mais
  nova para trás, e só os episódios **JÁ EXIBIDOS** (`episodeAired["S:E"]`
  presente e data ≤ agora — sem data é "não confirmado" e fica FORA). Cada
  episódio é uma chamada com o throttle PRÓPRIO (nunca o breaker ao vivo), até
  `opts.series.maxButtons` por passe; cada um vira um grupo
  `{season, episode, releases}` na locação certa (pack que serve vários
  episódios cai em cada locação — o `releaseWorkTargets` do recorder resolve). O
  que sobra vira `partial` com `SeriesWorkProgress` (`doneCards = "S:E"`
  MONOTÔNICO + `totalCards`, retoma do `resume`); estagnar viraria
  `series_stall`. Sem episódio-alvo → `no-torrent` (custo 0); **sem meta da
  Cinemeta → erro RETENTÁVEL** (custo 0), nunca `no-torrent` — que dormiria a
  obra por 30 dias numa falha transitória. 429/5xx/rede num episódio → `throw
  withRequestCost` com o custo já gasto.
- **Throttle PRÓPRIO** (`MICO_CRAWL_MIN_GAP_MS`, default 1000): o raspador
  NUNCA reutiliza o breaker da busca ao vivo — o erro do crawler não pode
  abrir o circuito da resposta. 429 honra o `Retry-After`; falha de rede vira
  `throw withRequestCost` (o motor faz o backoff), nunca exceção crua sem
  custo. A entrada só existe com `config.mico.enabled` (desligado, a fábrica
  lança e `ensureSite('mico')` devolve `null`), e o site **nasce DESLIGADO**
  (fora do `CRAWL_SITES`; liga pelo painel).
- **Prazos duros e posse do passo** (2026-10-08): streams e catálogo usam
  `fetchJsonWithin`, que limita fetch e leitura do corpo independentemente de o
  transporte respeitar o abort. O motor limita o processamento de uma obra por
  `CRAWL_STEP_DEADLINE_MS` (default derivado dos botões, timeout e gap do Mico:
  700000 ms nos defaults). A descoberta tem prazo separado,
  `CRAWL_DISCOVERY_DEADLINE_MS` (default 7200000 ms), para não cortar os dois
  catálogos completos legítimos. (No sidecar Rust esse knob ficou com 5 min e
  vale só para sitemap/listagem; o Mico ganhou `MICO_CRAWL_DISCOVERY_DEADLINE_MS`,
  2 h, depois de a lane ficar ~18 h presa numa descoberta sem prazo em
  2026-10-26 — ver `motor/mico_lane.rs`.) Ao expirar, a geração perde a posse, a obra
  recebe `step-timeout` retentável com progresso preservado e resultados
  tardios não podem gravar fila, índice ou banco. O motor pede `deferCommit`:
  marcadores `full-sweep:*` do Mico e cursores de listagem HDR/Apache só são
  confirmados pelo callback `commit` após enfileirar as URLs, com a posse ainda
  válida. `noPersist` da sonda continua sem gravar esses checkpoints.
  Sites da faixa Flare (`CRAWL_FLARE_SITES`) usam `CRAWL_FLARE_STEP_DEADLINE_MS`
  (default botões × (`FLARE_TIMEOUT_MS` + 10s) + 60s ≈ 44 min, nunca abaixo do
  global; `stepDeadlineFor`): a conta do Mico mataria uma série boa num site
  lento, perdendo a fatia e queimando `tries`. A cerca também vai ao
  `fetchWork` (`isAborted`): os laços de botão/episódio (Mico, Vaca, BLUDV,
  Comando, Nerd, TDF) param de pedir rede quando o passo expira — o passo
  velho não disputa o Flare nem o throttle com o novo.

**São duas FORMAS de descoberta, e a escolha é do site.** Com sitemap (Vaca,
NerdFilmes, TorrentDosFilmes, ComandoTorrents, RedeTorrent, BLUDV): ler o
índice devolve o acervo inteiro e o cursor de data decide o que é novo. Sem
sitemap (HDRTorrent e ApacheTorrent): a descoberta é a **própria listagem
paginada** (`/pagina/N/`, 20 cards), e uma listagem não tem essa propriedade
— é uma janela deslizante sobre um acervo ordenado, e o fim dela é um FATO
OBSERVADO, não uma declaração do site.

O núcleo comum aos dois é `crawl-sites/listing-discover.ts`: ele não conhece
o HTML de ninguém (`readPage` é injetado, `expectedPerPage` é medido no
site), e mora nele só paginação, fim e custo. Três regras, todas medidas no
HDRTorrent e no ApacheTorrent em 2026-09-29 (os dois catálogos com 2123 páginas,
`/pagina/1..2122` reais com 20 cards, `/pagina/2123` a última com 15, e
`/pagina/2124..99999` devolvendo **sempre** a 2123; não existe `rel="last"`):

- **FIM de catálogo pela CONTAGEM** — página inteira tem 20, a calcanhar tem
  15. A contagem é dos cards BRUTOS da página (`cardCount`), nunca dos aceitos:
  um card pulado (tipo fora do acervo, host) fazia a página parecer calcanhar.
  Em 2026-10-01 o Apache "terminou" a carga na página 211 de 2123 porque
  "(Clássica de 1960)", no NOME de uma obra, foi lido como tipo do card; só um
  tipo de fato fora do acervo (Música, Jogo, software…) pula o card agora. O
  marcador do cursor carrega a versão da regra (`1:r2`): cursor da regra
  anterior que já virou incremental é descartado uma vez e a carga recomeça. A trava secundária é a página cheia e toda repetida na rodada, porque a
  contagem sozinha não impede a inversão de página: uma página cheia repetida
  passaria como avanço e o round gastaria o teto inteiro achando que andou.
- **`lastmod` sai VAZIO, de propósito.** O card traz `datePublished`, mas o
  valor é o ANO DA OBRA ("Presidente Curtis" 2026), não a data de
  publicação: usá-lo faria o motor cortar o acervo pela ordem do ano em vez
  da ordem de publicação, e parar no posto errado. Data inventada é pior que
  data ausente.
- **Página sem NENHUM card reconhecido é FALHA**, nunca "vazio e completo" — a
  mesma regra do RedeTorrent: `urls: []` com `complete: true` faz o cursor
  avançar por cima de acervo nunca lido, e isso é silencioso por definição.

O teto de páginas por rodada (`CRAWL_LISTING_MAX_PAGES_PER_ROUND`, 20) é o
que impede uma única rodada de afirmar que cobriu 2123 páginas: a primeira
fica `complete: false` e continua na seguinte. Na conta: a varredura INICIAL
de cada site de listagem leva ~106 rodadas (2123 ÷ 20), e cada uma sai no
`crawl-step` como "descoberta parcial" — `crawl.discovery.partial` + `warn`
com a lista de falhas VAZIA e releitura no prazo curto de retry. É o
comportamento esperado da janela, não falha do site: falha de verdade traz
`failures` preenchido.

**A âncora só vale no INCREMENTAL** (`crawl-listing-read.ts`, 2026-09-30). Na
carga inicial o cursor só avança, e a âncora do round anterior reaparece na
próxima página por DESLIZAMENTO (post novo no topo empurra a listagem): na VPS o
Apache fechou "completo" na página 42 e esperou 1 h por rodada — a carga levaria
~4,5 dias. Agora a carga ignora a âncora (rodada parcial, retry de 60 s) e, ao
chegar ao FIM, o cursor volta à página 1 em modo `sweep` com a âncora no post
mais NOVO da passada (`head`, o primeiro da página 1). Cada passada incremental
lê do topo até reencontrar essa âncora — antes não havia volta à página 1 e post
novo nunca seria lido depois da carga. Cursor antigo (sem `head`) vira
incremental SEM âncora, e aí o teto do round é a cobertura (relê só o topo).
Validado ao vivo no apachetorrents.com: carga a partir da página 61 anda
(`round-cap`, `complete:false`); fim em 2121+ volta à página 1 com a âncora no
post mais novo; a passada seguinte fecha na 1ª página (`anchor-found`).
A FASE da rodada (`crawl_run.phase`, o "Carga inicial" do painel) vem do
`initialLoadDone` (`crawl-coverage.ts`) para os sites de listagem — o
`discoveryCuts` só conhece o `cursor:movie` de sitemap, e o Apache seguia
"Carga inicial 99%" com o cursor já em `sweep`.

**O estado é POR SITE** (`crawl-site-runtime.ts`): cursores, rodada aberta,
`nextDiscoverAt`, política de pausa, hora/custo, `lastRequestAt`,
`lastActiveAt`, flags de recuperação. O que é GLOBAL continua global por
desenho: um `busy` (uma operação em voo), o freio de tráfego e o `delayMs`
mínimo. (Desde 2026-10-25 o estado e a seleção são do sidecar Rust:
`adom-crawl::policy::crawl_site_select`; o `crawl-site-runtime.ts` ficou só com
o que o card do painel lê, e o `crawl-site-select.ts` saiu.) A **seleção** é
pura e a ordem das regras é a
ordem do código: desligado → pausado → auto-pausa → teto (por site **e**
global agregado) → **gate da sonda** → adaptador em janela de retry → sem
trabalho. Entre os elegíveis vence o mais antigo por `lastActiveAt`, e a
prioridade de CLASSE é **item vencido antes de descoberta vencida** — sem isso
um site com fila infinita empurraria a descoberta dos outros para o próximo
ciclo. `hasDue(site, now)` é exato (existe `next_at <= now`), nunca a
aproximação por contador: uma linha em backoff de 6 h contada como devida
monopolizaria a seleção.

**A precedência de item tem LIMITE DE FOME.** Pura, ela deixava sem vez para
sempre o site cuja única pendência é a descoberta, enquanto qualquer outro
tivesse fila: na VPS (2026-09-30) Apache, HDR, Vaca e NerdFilmes estavam com
`lastActiveAt` 0, atrás das ~34 mil páginas do Comando e do TorrentDosFilmes.
Descoberta vencida de site que nunca rodou, ou sem vez há mais que o próprio
`incrementalIntervalMin`, passa na frente dos itens; dentro do intervalo a
precedência segue (`crawl_site_select/select.rs`, `tests_starvation.rs`).
Medido no Docker local com o Vaca a 1.866 pendentes: em 90 s o Apache descobriu
389 páginas e o HDR 20, e os três passaram a revezar. O "sem torrent" alto do
acervo antigo de HDR/Apache é real: esses posts só publicam MEGA, TeraBox,
GoFile, 1fichier e afins, nenhum magnet.

**Dentro do site, a fila serve NOVIDADE primeiro** (`next_at ASC, added_at
DESC, url_key`, igual nas duas engines): página descoberta agora e post
ATUALIZADO (`lastmod` novo re-enfileira com `added_at = now`) furam o estoque
da carga inicial. Com `added_at ASC`, medido na VPS em 2026-09-29, as séries
recém-ligadas e todo lançamento do dia esperavam atrás de ~34 mil filmes
(Comando + TorrentDosFilmes), 3–4 dias no ritmo do teto por hora. O estoque
não passa fome: a incremental entrega dezenas de páginas por hora e o teto
processa centenas.

**Ajuste por site** (`crawler-live-site.ts`): `siteOverrides[id]` com
`enabled`, `dryRun`, `delayMs` e `maxPerHour`, aplicados sobre o global com
clamp — o site **nunca** fica mais rápido que o `delayMs` global nem passa do
`maxPerHour` global. Site desligado no override continua desligado com o global
ligado; ligado no override não ressuscita com o global desligado (o global é o
kill-switch). Ações: `crawl-site-config-set` (só o delta), `crawl-site-config-reset`
(destrutiva, `confirm`) e `crawl-site-pause`.

**Ações por site validam contra os sites do MOTOR (`knownSites`), não contra o
`.env`.** Simular, Reprocessar Erros, Reprocessar Sem Obra e Zerar Site
(`crawl-actions.ts`) usavam só o `CRAWL_SITES`, e todo site ligado pelo painel
era recusado em silêncio ("0 URL(s)" com HTTP 200 — medido no NerdFilmes com 28
páginas sem obra). Site fora do motor agora é `ok:false` + motivo, e a rota
responde 400. **`crawl-reprocess-no-work`** devolve o `no-work` do site à fila
(não é destrutiva, sem `confirm`): o `no-work` é TERMINAL, então sem ela uma
régua de identificação melhor só valia para página nova. A página é raspada de
novo pelo motor, com ritmo/tetos/freio valendo; no banco é o mesmo
`requeueErrors(site, status)` do Reprocessar Erros, com `'no-work'`.

**`CRAWL_SITES` é só o padrão; o painel liga qualquer site com adaptador.** Os
sites do motor são `knownSites()` = `CRAWL_SITES` ∪ ids com override gravado.
Site do `.env` nasce ligado; site do catálogo (tabela com adaptador, fora do
`.env`) nasce DESLIGADO e entra com `enabled:true` no override — o `.env` da
VPS não é tocado pelo deploy, e exigir editá-lo para ligar um site era
restart manual por servidor. "Voltar ao global" num site fora do `.env` o tira
do motor. Site sem adaptador é recusado (viraria card `sem-adaptador`
eterno). O status expõe `crawl.catalog` (tabela inteira, liga/desliga efetivo
e origem) e o painel desenha um toggle por site (`raspagens-catalog.ts`): o RÓTULO é
ligado/desligado e a COR é a saúde do site (verde no ar, âmbar instável,
vermelho caído, neutro sem medição). A saúde (`siteHealth`) vem da própria
raspagem primeiro — pausa automática = caído, erro seguido = instável, página
servida sem erro em 30 min = no ar — e só depois da última busca do card no
Jackett. Nada medido nunca vira "no ar".

**Título original como segundo nome da identificação** (hoje no `TmdbCatalog`
nativo, `adom-crawl/src/ingest/native.rs`).
O NerdFilmes publica `<span class="movie-original">Título original: …</span>`
sob o `<h1>`; o ComandoTorrents e o TorrentDosFilmes, na FICHA
(`<b>Título Original:</b> Nome<br>`) — `parseOriginalTitle`, núcleo
compartilhado; o Vaca não publica. Ele entra com a MESMA régua estrita: casa o
`original_title`/título do candidato, dispara uma 2ª busca quando o `<h1>` não
casa ninguém (a busca do TMDB é aproximada e quase sempre devolve ALGO — exigir
zero hits perdeu o "The Uprising" certo), e desempata homônimo só quando
exatamente um candidato tem o original declarado ("A Besta" 2024 = "La bête",
não o "A BESTA" do mesmo ano). Ficha com DOIS nomes ("Paradox / Sha po lang")
não vira original: o primeiro era o inglês e casou o "Paradoxo" de 2018 no lugar
do "Comando Final 3: Paradoxo" de HK. A ficha repetida no `alt` de imagem vem
sem quebras — o valor para na aspa e no primeiro rótulo de ficha colado. Medido
ao vivo (2026-09-28): 6 de 10 páginas "sem obra" do NerdFilmes recuperadas,
motivo `casamento-titulo-original`; homônimo com o mesmo original segue ambíguo.
No ComandoTorrents, o link do PLUGIN de nota do IMDb (`?ref_=tt_plg_rt`) não é
âncora: é widget colado de outro post (`tt1959490` "Noé" em "Busca Implacável 3").

**O TorrentDosFilmes V2 tem TRÊS regras que não cabem na régua compartilhada**
(`crawl-sites/torrentdosfilmes{,-discovery,-buttons}.ts` + o `fetchTextDirect`
novo no profile). Todas medidas em 2026-09-28, com 11 requisições sequenciais
em `torrentdosfilmes-v2.xyz` (fetch direto, sem FlareSolverr: o site responde
200 sem desafio). O card é `torrentdosfilmesv2` e o PROFILE é
`torrentdosfilmes` — a ponte é o próprio adaptador, que pergunta a instância
por NOME (`br-resolvers.instance`); usar o id do card ali devolveria `null` e a
raspagem seria declarada indisponível em produção.

   1. **O `<h1>` tem o ANO NO MEIO** ("Exterminador As Crônicas de Sarah Connor 1ª
   Temporada Bluray 720p (2008) Dublado", "Lanternas 1ª Temporada Torrent (2026)
   Dual Áudio 5.1 WEB-DL 1080p"). O `parseTitleYear` compartilhado só aceita
   parêntese FINAL, então devolveria `year: null` em TODA página deste site — e
   página sem ano não chega a consultar o TMDB (`pagina-sem-ano`), ou seja, o
   site inteiro cairia em `no-work`. Por isso a régua do NOME é própria dos
   WordPress desta rede — hoje em `work-name.ts` (`readWorkTitle`), compartilhada
   com o ComandoTorrents, que publica o `<h1>` no mesmo molde, e com o
   RedeTorrent (ver o bloco dele abaixo): ano do PRIMEIRO
   parêntese de 4 dígitos (sem ele, o "Lançamento:" da ficha; o ano SOLTO no
   título nunca — "Blade Runner 2049" prova que é indistinguível de dígito do
   nome) e nome com o ruído de vitrine fora (fonte, codec, canais de áudio,
   "Torrent", "GDRIVE", "1ª/9° Temporada Completa Mini Série", "DVD-R Oficial",
   "Legendas Fixas"). Três palavras são **proibidas** SOZINHAS porque são parte
   de nome real: `3D` ("Sea Rex 3D" só casa no TMDB com ele — só o PAR "3D
   HSBS/SBS/HOU", formato de arquivo, sai), `original` ("Original Sin") e
   `mirrors` ("Mirrors"). A borda
   das regras com acento é espaço/pontuação explícita, **não** `\b`: em JS `\b`
   é `[A-Za-z0-9_]`, acento não é caractere de palavra, e `\b[aá]udio` nunca
   casaria em "Dual Áudio" — que é a forma que o site publica. O `:` fica de
   FORA dos separadores órfãos (é separador de NOME: "Chainsaw Man – O Filme:
   Arco da Reze") e o colapsamento de espaço vem ANTES da regra do conector final
   (a limpeza deixa cauda de espaço, e `\s+e$` não casaria).
2. **O IMDb desta página é ARMADILHA e não se lê.** O site não publica ficha
   técnica: publica um plugin de RECOMENDAÇÃO (`<span data-title="tt0340163"
   data-user="…">`) cujo link do IMDb é de obra ALEATÓRIA — medido, na página de
   "Como Viajar com o Mala do seu Pai (2008)" o único `imdb.com/title/` é
   `tt1959490` ("Refém (2005)", confirmado pelo `alt` da imagem). A regra de
   unicidade do NerdFilmes (um tt só = o da obra) cairia nesse widget e gravaria
   a obra ERRADA no acervo. Então `CrawlWorkResult.imdb` é **sempre `null`** e a
   identificação é por título+ano, que é o caminho real deste site. O teste fixa
   o caso com o fixture que tem o widget.
3. **O magnet é DIRETO no post** (`<a href="magnet:?…&amp;dn=…">`, 1 a 3 por
   página, sem salto de protetor) e o botão não tem TEXTO (imagem
   `botao.png`): qualidade/fonte/áudio vêm do contexto do botão e o
   `releaseTitle` do profile monta `[1080p BLURAY DUBLADO]`. O laço do núcleo
   devolve a URI sem gastar rede quando a entrada já é `magnet:`, então **a
   página de filme deste site custa 1 request**, contra "página + 1 por botão"
   no NerdFilmes — e é o `requestCost` que diz isso ao motor. O título da
   release é o MESMO do card vivo (inclusive o resíduo "GDRIVE" que o cleaner do
   profile não conhece): quem limpa é o profile, com o `<h1>` CRU, e a suíte
   fixa a string inteira para uma segunda limpeza no adaptador não criar uma
   terceira régua.

Descoberta: índice **Yoast** em `/sitemap_index.xml` (45 entradas: 27
`post-sitemap*` + 2 `category-sitemap*` + 16 `post_tag-sitemap*`, filtrados pelo
NOME do arquivo), **sem CDATA** (por isso o parser aceita os dois formatos) e
`/sitemap.xml` como reserva (é 301 para o canônico). `post-sitemap.xml` tem
1.001 entradas e a **primeira é a home `/`** — o índice de obra do site inclui a
página inicial, e é a regra do caminho (`isWorkPath`, um segmento com barra
final) que a recusa; os blocos trazem `image:loc`, que não é obra. Os 27
`post-sitemap*` dão **22.631 obras de filme** (descoberta completa, 0 falhas,
`requestCost` 28) — custo por rodada bem maior que o do NerdFilmes, e ele é
contado no teto por hora como qualquer outro.

**A sonda 40 mediu NO-GO, e o culpado era a régua de título** (2026-09-28).
Primeira rodada: 40/40 válidas, 40/40 com release, 1,575 magnet/página e custo
de 1 request/página (latência média 953 ms) — mas **25/40 = 62,5%** de
identificação, cujo limite inferior de Wilson 95% (47,0%) ficou ABAIXO do alvo
de 50%. O porquê não é do site: das 15 falhas, 8 eram vazamento da régua, nos
quatro defeitos que a suíte agora fixa com o `<h1>` literal de cada uma —
  - `ORPHAN_SEP_RE` exigia **dois** separadores seguidos (`(…)+`), e a forma
    DOMINANTE do site é o separador ÚNICO cercado de espaço: "Deadpool – Rip"
    e "Noturno / FULL" carregavam o "–" e o "/" para o nome;
  - `Rip` (fonte, "Bluray Rip") e `FULL` (vitrine) sobreviviam: entram numa
    lista **case-sensitive** própria, porque é a caixa que denuncia a vitrine
    ("Mirrors" e "Full Metal Jacket" continuam de pé);
  - o conector final "e" sobrava de "720p e 1080p" e "Dublado e Legendado"
    (só o "e" FINAL sai — "Deuses e Monstros" não é tocado).
Depois das correções: **29/40 = 72,5%**, limite inferior 57,2% ≥ 50% → **GO**,
`classes` 29 identificada / 11 no-work, 0 tmdb-down, 0 erro, 0 fora do site,
latência média 686 ms e p95 755 ms. As 11 que faltam são **limite do acervo e
do catálogo, não da régua**: 4 `tmdb-sem-resultado` (três são post de
SOFTWARE/CRACK — "Open Media Video Downloader Portable", "Windows Loader 2.2.1 –
Ativador" — e duas obras raras que o TMDB não tem), 3 `pagina-sem-ano` (o site
NÃO declara ano no `<h1>` dessas, e ano só sai de parênteses por decisão), 1
`homonimo-ambiguo` ("Contra o Tempo" tem dois filmes de 2011 no catálogo — recusa
correta: obra errada é pior que obra nenhuma), 2 `nome-sem-casamento` (título do
catálogo diferente) e 1 `obra-sem-imdb` (entrada sem `imdb_id`).

**A lição que fica para os outros sites**: a sonda 40 não mede só o site, mede a
régua do adaptor também — e os 4 defeitos acima eram TODOS do meu lado, invisíveis
para leitura de código. Foi a tabela por página (`reason` de cada uma, com o `<h1>`
cru ao lado) que os isolou; a taxa agregada só dizia "62,5%".

**O BLUDV tem sitemap Yoast, e o seu filtro é o NOME do arquivo**
(`crawl-sites/bludv-discovery.ts` + `bludv-discover.ts`; card
`bludv-cardigann` pelo profile `bludv`, a mesma ponte pelo NOME). Medido em
2026-09-29: `robots.txt` declara `/sitemap_index.xml` com 54 entradas, das
quais só **18 são de obra** (`post-sitemap*`, ~1.000 linhas cada, 17.860
posts) — as outras 33 `post_tag-sitemap*` e a `category-sitemap.xml` (826
listagens de `/generos/…`, `/series/<obra>/`) saem pelo nome do arquivo. O
`post-sitemap*` é **MISTO** (3.236 linhas, 18,1%, são pack de temporada), então
o tipo vem do slug e **não há arquivo de série a pular** — diferente do
RedeTorrent. Duas regras de `bludv-discovery.ts` que valem como regra geral:
o `IMDB` é ancorado no rótulo da ficha e não filtrado por `ref_=tt_` (aqui o
`?ref_=tt_plg_rt` é o plugin de nota da PRÓPRIA ficha — os `tt` conferidos no
IMDb são das obras), e `parseOriginalTitle` é chamado depois de remover
`<em>`, porque o helper compartilhado devolve `":"` na forma
`<strong><em>Título Original:</em></strong>` (5 de 12 posts) — normalizar a
marcação e delegar, nunca copiar a régua.

**O slug do BLUDV não basta para o tipo, e o post desempata** (`99d01ed`).
Além de `temporada`, o slug reconhece `minisserie` e `serie-completa` como
série ("Redenção Minissérie Completa", "Mr. Bean Série Completa") — `serie`
SOLTO não, porque "Assassino em Série", "A Série Divergente" e "Uma Noite
Fora de Série" são filmes. E há série sem nada disso no caminho: "Boneca Russa
1ª Temporada" mora em `boneca-russa-torrent-web-dl-720p-1080p-dual-audio-download/`
e a descoberta a enfileira como filme. Por isso o `fetchWork` lê as
categorias do PRÓPRIO post (`rel="category tag"`, `postDeclaresSeries`): na
categoria `/series/` e sem `/filmes/`, a página pedida como filme é recusada
(`serie_com_kind_movie`, com o custo da página) em vez de ser identificada
como filme e casar um homônimo no TMDB. Medido em 85 páginas: a categoria
separou as 5 séries dos 80 filmes sem falso positivo; post com as DUAS
categorias (anime) não afirma nada.

**O RedeTorrent entrou com adaptador de verdade** (`crawl-sites/redetorrent.ts`,
o card `redetorrent-cardigann` pelo profile `redetorrent` — a ponte pelo NOME é
a mesma do TorrentDosFilmes: `instance('redetorrent')`, porque o id do card não
existe lá). Ele não está no default de `CRAWL_SITES` (que nasce só com
`vacatorrent`), então é site de CATÁLOGO: entra pelo painel com `enabled:true` e
nasce desligado, pelo caminho já documentado acima. Três diferenças medidas em
2026-09-28/29, e a primeira é do SITE, não escolha nossa: **tudo passa pelo
Cloudflare** — fetch direto de `robots.txt`, `/sitemap.xml` e
`/movies-sitemap.xml` devolve 403 "Just a moment..." nos três, então descoberta
e leitura usam o `fetchText` do profile (direto → FlareSolverr, sessão de
20 min reaproveitada por host), enquanto os outros quatro (Vaca, NerdFilmes,
TorrentDosFilmes e ComandoTorrents) usam o `fetchTextDirect`. **A página de obra
custa 1 request** (medido, não assumido — é o `requestCost` que informa o teto
por hora ao motor): o magnet é direto na tabela `tbl-mv-list`, sem salto de
protetor a pagar, e o `parsePostLinks` aceita as DUAS formas que o site publica
(`magnet:` direto e o token `systemads` que o JS do tema escreve no DOM já
renderizado — que é exatamente o HTML que a raspagem recebe). E o `<h1>` TERMINA
no ano ("Coringa: Delírio a Dois (2024)"), a forma do ComandoTorrents: a régua
compartilhada de `work-name.ts` serve inteira e a regra PRÓPRIA do
TorrentDosFilmes (ano no meio) não é copiada — duas cópias divergiriam em
silêncio. A descoberta mora em `redetorrent-discover.ts` e as regras puras em
`redetorrent-discovery.ts` (a fábrica do `CrawlSite` é um arquivo só e as duas
metades já não cabiam no teto de linhas, o mesmo motivo do `vaca-series.ts`).

**A descoberta do RedeTorrent lê o sitemap nos DOIS formatos do site, e "vazio"
é FALHA.** O índice é o AIOSEO `/sitemap.xml` (é o que o `robots.txt` declara;
o Yoast `sitemap_index.xml` é a reserva) com 96 entradas, das quais só 8 são de
obra: `movies-sitemap*.xml` (7) e `tvshows-sitemap.xml` (1). Os 18
`post-sitemap*.xml` do índice são posts `baixar-<slug>-torrent` na RAIZ do site
— a medição não achou NENHUM deles sob `/filmes/` ou `/series/`, então filtrar
por NOME de arquivo sem conferir o CAMINHO traz URLs que a régua de obra reprova
uma a uma (`isWorkPath`), e o corte incremental tem que ser pelo TIPO DA LINHA,
não pelo nome do arquivo (o `tvshows-sitemap` traz uma linha em `/filmes/`).

Os dois formatos legítimos alternam conforme o estado da sessão do Chromium do
FlareSolverr (medido em 2026-09-29, chamadas em sequência no mesmo endpoint): a
**1ª requisição de cada sessão** vai pelo browser (~11 s) e volta como **HTML
renderizado** pelo XSL do AIOSEO — a tabela, com data em locale inglês ("16 de
September de 2026") e zero `<loc>`; o `cf_clearance` que ela deixa faz as
seguintes irem pela via **direta** (~0,25 s) e voltarem como **XML cru**
(`<loc>`/`<lastmod>` em CDATA, `lastmod` ISO). A sessão expira em 20 min
(`FLARE_SESSION_TTL_MS`), então a janela do viewer reabre a cada processo novo:
os dois formatos são permanentes neste site. Medido: `/movies-sitemap.xml` com
390.513 B pelo viewer e 308.220 B em XML, 1.000 linhas nos dois. As regras que
daí saem:

- o formato se decide pelo **conteúdo** da resposta (`sitemapShape`:
  `xml` | `viewer` | `unknown`), **nunca pelo status 200**, que é 200 nos dois —
  e comentário é removido antes de decidir, porque um cabeçalho que nomeia
  `<loc>` classificaria a tabela como XML. O caminho XML lê `<url>`/`<sitemap>`
  com CDATA opcional e nunca aceita o `<image:loc>` do AIOSEO como loc da
  página; resposta **mistura** funde por URL e fica com o `lastmod` MAIOR;
- **"nada reconhecido" é FALHA, nunca "vazio e completo"**: formato
  desconhecido, sitemap sem NENHUMA entrada, arquivo sem URL do tipo que ele
  alimenta e índice sem fonte de obra viram `failures` + `completeByKind` do
  kind afetado em `false`, e sem fonte nenhuma a descoberta é exceção. O
  `urls: []` com `complete: true` é a combinação que faz o cursor do crawler
  avançar por cima de 6.737 páginas de filme e 705 de série nunca lidas, e ela
  é silenciosa por definição — foi exatamente o que saía quando o parser só
  sabia ler a tabela: metade das rodadas perdia sitemaps inteiros ao acaso. O
  mesmo vale para o ARQUIVO de série: com séries desligadas ele é pulado inteiro
  (uma requisição a menos por rodada), e índice que só tem sitemap de série com
  as séries desligadas é FALHA, não resposta vazia;
- a contagem de falha é feita **ANTES** do corte incremental, senão uma rodada
  em que tudo já foi processado acusaria falha em todos os arquivos; o corte é
  **por kind** (`sinceByKind`), porque o tipo vem do caminho e os cursores de
  filme e de série andam separados. Cada sitemap que falha marca o KIND que
  ficou sem fonte — o cursor de filme não vira refém do arquivo de série;
- o `lastmod` renderizado sai ~3 h atrás do ISO do site (fuso do Chromium:
  `16:32` contra `19:32:39Z`), e o corte é `lastmod <= since` — o desvio é para
  o lado SEGURO: re-admite linhas, não pula acervo (um lastmod MAIOR as pularia).

Medição depois do conserto, nas três combinações de formato (índice viewer +
7 movies em XML; os 8 em viewer; os 8 em XML): as três entregaram a MESMA lista
— **6.737 URLs, `complete=true`, custo 8**, idênticas byte a byte (sha256
`ff837bb2a2cc2c88`, registrado no commit `0a02f40`). Com as séries ligadas, as
três combinações seguiram entregando as duas espécies de cursor andando (filme
e série sem se misturar). A taxa de URL 0 só pode voltar se o site passar a
devolver um TERCEIRO formato, ou um interstitial 200 que não é challenge do
Cloudflare — aí ela vira `failures`, nunca `urls: []` com `complete: true`.

**A régua do nome (`work-name.ts`) é COMPARTILHADA: mexer nela mexe em todos
os sites que a usam** — NerdFilmes (`cleanWorkName`), TorrentDosFilmes e
ComandoTorrents (`readWorkTitle`), RedeTorrent, BLUDV, HDRTorrent e
ApacheTorrent. Duas correções medidas em 2026-09-29 no RedeTorrent, com
efeito em todos:

- a regra de TEMPORADA apagava **um** ordinal e deixava o resto no nome
  ("Carmen Sandiego 1ª 2ª 3ª 4ª Temporada" virava "Carmen Sandiego 1ª 2ª 3ª",
  que o TMDB não resolve). Ela apaga a **lista inteira** agora: união ("1ª e
  2ª", "1ª, 2ª e 3ª"), lista solta ("1ª 2ª 3ª 4ª 5ª 6ª") e **faixa** — "1ª à
  11ª Temporada" e "1ª à 33ª Temporada", a forma DOMINANTE das páginas que
  publicam a série inteira, medida ao vivo. O PRIMEIRO ordinal só vale sozinho
  se tem marca (`1ª`): sem ela o número é parte do nome ("Stranger Things:
  Histórias de 85 1ª e 2ª Temporada" — o "85" é da obra, e a lista começa no
  "1ª"). Sem essa régua o `<h1>` com ano e lista de ordinais não resolvia no
  TMDB e a página ia para `no-work`;
- o `&` saiu do `ORPHAN_SEP_RE`: ele é parte de nome de obra, não conector de
  vitrine — "Superman & Lois" virava "Superman Lois". Ele **continua** no
  `EDGE_SEP_RE`, que é o que limpa o `&` órfão da vitrine ("Dublado &
  Legendado 1080p"), e o `normalizeTitle` da identificação já reduz `&` e
  espaço ao mesmo token, então a busca no TMDB é a mesma com ou sem ele.

E quatro medidas no BLUDV (`735a758`, 80 páginas reais), todas só ACEITANDO
forma nova — nenhuma regra que já casava ficou mais larga:

- **o ano da ficha com `<em>`**: o site escreve `<strong><em>Lançamento:</em>
  </strong> 2022`, e o `FICHA_TAG` do `fichaYear` não aceitava `em`/`i`.
  Metade das páginas do BLUDV não tem ano no `<h1>` (39 de 80 só o têm na
  ficha) e iam para `pagina-sem-ano`; com a ficha lida, as 80 ganham ano e a
  identificação subiu de ~33 para 72 de 80, com zero nome errado. `option`
  continua FORA: o menu do site lista `<option>Lançamento</option><option>1918`;
- **faixa de ordinais com AGUDO** ("Homeland: Segurança Nacional 1ª á 8ª
  Temporada"): sem o `á` no conector sobrava "1ª á" no nome;
- **faixa de ANOS entre parênteses** ("(2011-2020)") sai do nome — é o período
  da série publicada inteira, nunca nome, e o ano da página vem da ficha;
- **"Todas Temporadas" sem o "as"** ("Elite Histórias Breves Todas
  Temporadas") sai como "Todas as Temporadas" já saía.

Limite conhecido: "Nacional" é marca de áudio para a régua, então "Homeland:
Segurança Nacional" vira "Homeland: Segurança" — a página ainda identifica
pelo título original. Não tire "Nacional" da vitrine: "Arábia Torrent (2018)
Nacional WEB-DL" é a forma dominante.

**Cursor carrega também quando o site liga DEPOIS do boot**
(`crawl-cursor-load.ts`). Antes, só o `start()` com o motor ligado lia o
`crawl_state`: container subindo desligado + enable no painel saía `initial`
e relia o sitemap inteiro. A carga é única por processo (`cursorsLoaded`) —
recarregar por cima de um "Zerar site" traria de volta o cursor descartado —
e o card de site nunca ativo lê o cursor quiet, sem migrar o legado.
Desde 2026-10-25 a carga (`primeCursors`) e o avanço saíram com o motor TS:
o `crawl-cursor-load.ts` só monta a vista do card (ponte do sidecar →
leitura local do `crawl_state`), e o `crawl-cursor.ts` foi apagado.

**A identidade da página é `(site, url_key)`** e `url_key` é o **caminho**
(`crawl-url-key.ts`): sem esquema, sem host, sem query, sem fragmento, barra
final canônica. Motivo: os sites BR trocam de domínio com frequência e a chave
com host faria o acervo inteiro ser re-raspado. `url` guarda o último endereço
visto e é atualizada a cada redescoberta (`decideUpsert` no ramo `unchanged`),
então a fila atravessa a troca de domínio sem perder `done`/`imdb`/`releases`.
A migração é um **rebuild transacional único** que serve três causas (CHECK
legada, coluna `progress` ausente, identidade nova) e funde as linhas que viraram
a mesma página pela ordem de maturidade. Limitação conhecida: página
distinguível só por query colapsa na vizinha — nenhum site BR rastreado usa
essa forma, e o conserto é na chave, não no motor.

**A sonda de 40 é o portão** (`crawl-site-probe.ts` puro + `scripts/crawl-site-probe.ts`).
Ela usa o **adaptador real** em `noPersist` + `dryRun`, tira a amostra
**direto do `discover()`** (linha sintética na memória: não consome nem devolve
trabalho da fila), com `CACHE_PERSIST=false` para nem abrir o `cache.db`, e
grava **uma única chave**: `crawl_state[<site>]["probe:verdict"]`. Os
denominadores são explícitos e **não** dividem pela amostra toda: páginas
válidas ÷ amostra; páginas com release e magnets/página ÷ **páginas com botão
de torrent**; identificadas ÷ **páginas com release** que receberam resposta
do TMDB. `no-work` é resposta negativa e ENTRA no denominador; só
`tmdb-indisponivel` sai em `tmdbDown`, porque mediria a nossa dependência, não
o site. `PageOutcome.releases` preserva a contagem observada mesmo no
`no-work`, mas o store persiste `releases: 0` (nada gravado). O `go` exige o
**limite inferior de Wilson 95%**, não a taxa bruta — com 40 páginas, 22 acertos
dariam 55% e passariam em qualquer limiar razoável. A CLI recusa gravar o
veredito com amostra ≠ 40, limiares diferentes dos defaults ou tipo de página
≠ filme. A autorização é por TIPO, e a trava é `kind !== 'movie'` (não
`mixed`): a série pura de `--series` mede a população que o TMDB não resolve por
título, e um GO dela autorizaria o site inteiro com um número de metade do
acervo.

**O gate tem UM codec** (`crawl-probe-gate.ts` importa `parseProbeVerdict` da
sonda; não re-deriva chave nem JSON — dois parsers aceitam veredito velho,
forjado ou de outro site). `verdictFor` falha FECHADO em toda exceção:
chave ausente, JSON quebrado, engine fechada, `site` diferente, `v`
diferente, `sample != 40`, `stop != 'amostra-completa'` ou `verdict != 'go'`.
O codec está em **v2**: v1 tinha denominadores errados e não autoriza mais a
rotação. `classes` separa `no-work` de `tmdb-down`; `cost` mede média e p95
de requisições/latência por página (não deriva p95 de agregado).
O `ProbeGate` que o status expõe leva as MEDIDAS do veredito (`rates`,
`counts`, `reasons`) porque o painel tem UI para elas: ausente é `null`, e
`null` só sai quando o veredito é mesmo deste site na versão vigente — a
medição de outro site explica a não liberação sem virar número neste card.
`CRAWL_REQUIRE_PROBE` é **por site** e default `false` (o piloto já foi medido
em produção; ligar exigiria re-medir o Vaca). O painel mostra "sonda não rodada"
para veredito ausente — nunca "GO" por omissão.
`CRAWL_PROBE_SITE`/`CRAWL_PROBE_SAMPLE`/`CRAWL_PROBE_OFFSET`/`CRAWL_PROBE_DELAY_MS` são o
default da CLI, não config do motor. **A escrita do veredito é opt-in por
`--write`**: sem a flag a rodada é de observação e nada é gravado, porque o
veredito gravado é a autorização de entrada na rotação. `--help` responde sem
carregar `config.ts`, sem abrir o `crawl.db` e sem resolver adaptador;
flag desconhecida é erro, nunca é ignorada em silêncio.

O Mico também é aceito por `--site=mico`, sem superfície HTML. A descoberta
da sonda passa `noPersist: true`: preserva a escolha completa/incremental,
mas não grava o marcador `full-sweep:*`. `--write` continua autorizando
somente o veredito; a descoberta normal do motor mantém sua persistência.
A leitura ainda abre o `crawl.db` e pode inicializar seu esquema/WAL; para
medição isolada, use um banco descartável. A amostra incremental lê o topo
conhecido, e o IMDb pronto não comprova relevância nem reprodução das releases.

**Séries nos quatro WordPress BR com adaptador entram pela opção de SÉRIES do
painel** (NerdFilmes, TorrentDosFilmes, ComandoTorrents e RedeTorrent;
`opts.series.enabled`, a mesma do Vaca; `seriesProbe` segue como passagem da
sonda). O `kind` vem do slug; desligada, o `discover` não emite
`tv_show` e o `fetchWork(kind:'tv_show')` é erro com zero rede; season page com
`kind:'movie'` continua recusada. A premissa antiga ("não se separa pack de
episódio") caiu na medição de 2026-09-28: o `dn=` declara episódio ou pack em 92
de 97 botões no TorrentDosFilmes e 49 de 50 no ComandoTorrents, sem contradizer
a temporada do post, e no NerdFilmes o episódio está no rótulo do botão (o `dn=`
dele vinha CORTADO no primeiro espaço — o gate publica o magnet num `href` com
espaço cru, consertado no `magnet-extract.ts`, o que valia também para filme e
busca ao vivo). Nessas três páginas o post declara UMA temporada, e
`seasonPageGroups` (`season-page.ts`) decide a locação de cada botão com a régua
do Vaca (`declaredSeriesLocation` + `groupSeriesReleases`): `dn` > rótulo >
temporada do post. O "E01" solto do Comando (título da release sem a temporada)
é lido COM a temporada do post — sem isso o episódio caía no grupo da temporada
inteira e aparecia como pack de todo episódio.

**O portão de séries é LIGADO por padrão** (`CRAWL_SERIES_ENABLED`, `src/config/crawl.ts`): a raspagem tem que cobrir filme E série, e desligada ela cobre só filme — silêncio que não se distingue de "este site não tem série". A chave desliga explicitamente e o painel desliga ao vivo, mas **só no global**: `SITE_OVERRIDE_KEYS` (`crawler-live-site.ts`) é um subset fechado (`enabled`, `dryRun`, `delayMs`, `maxPerHour`) e `seriesEnabled` não está nele — não prometa override de série por site. O motor repassa o MESMO `seriesLimitsOf(cfg)` ao `discover` e ao `processCrawlPage` (`crawl-step.ts`), e é esse fio que `test/crawl-series-gate.test.ts` prende: um `assert` dentro do dublê de `fetchWork` viraria `error` na fila e o teste passaria com a página vermelha.

**Na descoberta por LISTAGEM, o portão de séries faz parte da IDENTIDADE do cursor** (`crawl-listing-series.ts`) — e é o único lugar onde o descarte é irreversível. A página de listagem é MISTA; com séries desligadas a URL de série é lida (o request foi gasto) e **descartada**, e mesmo assim a página é consumida pelo cursor (`page + 1`, `seen + posts`, `anchor` = último post no fechamento). Sem o marcador, a âncora declararia cobertura de série que ninguém tem e ligar séries depois não recuperaria nada — só o "Zerar site" apagaria, jogando junto o que já foi enfileirado. Daí a regra: gravar o estado do portão junto do cursor, e quando o valor atual diferir do gravado, **apagar o cursor** e recomeçar da página 1. O marcador é gravado ANTES do cursor (um crash entre as duas escritas deixa o cursor antigo com marcador novo — releitura barata — em vez do contrário, que faria a próxima rodada jogar a varredura fora), e cursor sem marcador (instalação anterior) é descartado uma vez só. **Não "conserte" parando a varredura enquanto houver série descartada**: com séries desligadas para sempre ela releria as mesmas páginas para sempre.

O `completeByKind` da listagem tem `tv_show: false` com séries desligadas, **e isso diverge dos sites com sitemap de propósito**: lá o `true` significa "fonte de série não consultada"; aqui a listagem é a MESMA fonte dos dois kinds e as URLs foram lidas e descartadas, então `true` seria a afirmação mentirosa.

**BLUDV, HDRTorrent e ApacheTorrent também têm série**, pelo mesmo portão
(`seriesProbe || opts.series.enabled`), e os três declaram UMA temporada no
post — `seasonPageGroups`, nunca `seriesRowGroups`. No BLUDV o tipo vem do
slug (`temporada` no slug é pack de temporada, medido em 3.236 das 17.860
linhas do sitemap; mais `minisserie`/`serie-completa`) com a categoria do post
como segunda trava (ver o bloco do BLUDV acima), e nos dois de listagem é
**por card** (badge/ficha do site primeiro, slug como reserva), porque a
página 1 real é mista: 11 filmes e 9 séries no HDR.

**No HDR a release leva o magnet INTEIRO, não só o `infoHash`** (`b8d2190`).
O `dn=` é a única evidência de episódio deste site — o rótulo do profile sai
"Futurama [1080p WEB-DL DUAL]", sem temporada nem episódio —, e o
`seasonPageGroups` lê o `dn` pelo `magnetDisplayName(release)`, que precisa
do campo `magnet`. Só com o hash, TODO botão caía no grupo da temporada:
medido em 20 páginas de temporada reais, Futurama S14 com os 9 episódios no
grupo `S14`, listados como pack em todo episódio. Com o magnet cada um vai para
o seu (`S14E3`…`E10`), o arquivo de dois episódios (`E01-02`) fica na
temporada e os packs de verdade (Black Mirror S7) seguem pack. Vale para
todo adaptador novo: release sem `magnet` perde a locação E a URI rica do
banco de magnets.

No Apache a coerência de tipo é de **duas fases** e a segunda precisa do
post: `temporada_com_kind_movie` sai antes de qualquer rede (o slug com
temporada prova o pack), mas `filme_com_kind_tv_show` **não pode** sair pelo
slug — em 120 cards reais, 2 declaram `(Série de …)` **sem** temporada no
slug e são séries de verdade; recusá-los produziria fila de erro que nunca se
resolve. A segunda coerência vem do `<p class="item-lead">` do próprio post
(`… Download Torrent Filme de 2019 …`), e a rede gasta entra no
`requestCost`. É a diferença real entre este site e o HDR, onde a recusa
antes da rede é segura.


**O RedeTorrent é o CASO OPOSTO: a página AGREGA temporadas** — e é por isso
que `season-page.ts` tem DUAS formas convivendo. `/series/<slug>/` do
RedeTorrent traz o pack de S01 e os episódios de S02 na MESMA página
("Superman & Lois 1ª e 2ª Temporada"), então **a temporada vem de cada LINHA,
nunca do `<h1>`**, que publica listas de ordinais. `seasonPageGroups` continua
sendo a página que declara UMA temporada no post (os três sites acima);
`seriesRowGroups` é a da página que agrega, e nenhuma das duas inventa regra
nova — a locação sai da MESMA `declaredSeriesLocation`. Precedência na linha:
`dn` do magnet > coluna `S0N` (`link.season`); linha sem evidência nenhuma é
**DESCARTADA**, não vai para a raiz, e `cardTitle` entra **VAZIO de propósito**,
porque o título da página declara várias temporadas e mandaria tudo para a raiz.
O HDR tem as DUAS formas: post de temporada (slug com `-Na-temporada`) usa
`seasonPageGroups`, e a série SEM temporada no slug (`castle-torrent-download/`)
é página que agrega a série inteira, um magnet por temporada — `seriesRowGroups`
só pelo `dn=` (2026-10-01; antes era recusada como `filme_com_kind_tv_show`, e
1.624 séries ficaram fora do acervo na VPS). Linha sem temporada no `dn=`
nunca vai à raiz: o adaptador a entrega em `unlocated` e o `crawl-page`, depois
de identificar a obra, consulta `tvSeasonCount` (TMDB `/find` + `/tv`). Com UMA
temporada o pack vira pack da S1; com mais, fica fora; TMDB fora do ar é erro
retentável; sem grupo nem pack aceito = `no-torrent` (2026-10-06, `200aec1`:
nas 20 séries em erro medidas na VPS, 7 viraram S1 — Hellsing, Shaman King,
Fullmetal Alchemist 2003 — e 4 ficaram fora por ter 2 a 4 temporadas). O
Stremio numera pelo IMDb: série com 1 temporada no TMDB e mais no IMDb só
aparece na S1. A ficha `TVSeries` numa linha pedida como filme (card sem
badge) segue por este mesmo caminho em vez de virar erro (`4bb7ce9`); com
séries desligadas, a recusa `serie_com_kind_movie` fica.
O agrupamento é por `byDeclaredLocation` (opção nova do `groupSeriesReleases`):
sem ela o `releaseWorkTargets` leria a lista de ordinais do `<h1>` que o profile
copia para o título da release e devolveria a linha na raiz ALÉM da temporada —
as outras três páginas seguem pelo caminho de antes.

Medição de 12 páginas `/series/` reais (2026-09-29): 79 linhas, `dn` declarando
a locação em 77, coluna `S0N` em 1, sem evidência em 1, **zero contradição**
entre as duas — a coluna `S0N` fica como reserva para o `dn` mudo. Travas do
adaptador: página de série pedida como filme é recusada antes de qualquer fetch,
e página cujas linhas não declaram locação nenhuma é `no-torrent` (nada
atribuível), nunca gravação na raiz. O portão é `seriesProbe ||
opts.series.enabled`, o mesmo dos outros três: antes, a página `/series/` deste
site só era lida em modo amostra e nunca entrava no motor, mesmo com séries
ligadas no painel.

Verificação ao vivo (container reconstruído, sem rodar o motor): zero página sem
obra na raiz nas 12, zero nome errado e zero episódio errado — Superman & Lois
saiu em 9 grupos (S1 pack + S2E1..E8, nada na raiz), The Walking Dead em 24
(S1..S10 packs + S11E1..E14) e Os Simpsons em 45 (S1..S32 + S33E1..E15). Uma
recusa por homônimo: "Fallout" casou com o Fallout (2024) e com o Fallout
(2006) e a identificação marcou ambíguo, sem gravar — os grupos S1/S2 estão
certos; o que falta é título original, que a página não publica.

**Identificação do post de temporada: o ano é o da TEMPORADA.** "Better Call Saul
4ª Temporada (2018)" é de uma série de 2015, e o ±1 recusava toda temporada
depois da primeira. Com `season ≥ 2`, a busca aceita série que estreou até o ano
da página (+1), num teto de 40 anos (`seriesStartedBy`); temporada 1 mantém o ±1
e homônimo na janela continua ambíguo (Arrow, The Fix). Medido em 36 temporadas
reais: 33 identificadas, zero nome errado (conferido no TMDB). A ficha repetida
no `alt` de imagem (valor colado no rótulo seguinte) e o ordinal com grau (`9°`)
eram as duas perdas de nome restantes.

**No RedeTorrent a identificação DEPENDE do `season` que as LINHAS declaram.**
O `season` do resultado NÃO vem do `<h1>` (que lista ordinais): é a **maior
temporada declarada nas linhas**. Com N≥2 a janela `seriesStartedBy` abre, e ela
cobre o ano da estreia (Community, 2009 — "1ª 2ª 3ª 4ª 5ª 6ª Temporada") e o de
temporada posterior (Grown-ish, 3ª temporada, ano distinto da estreia); sem a
janela, o ±1 recusaria a obra certa e a página iria para `no-work`. Com N=1 ou
nenhuma linha declarando, o ±1 de sempre — é o mesmo campo do `identify` (hoje
nativo), agora alimentado pela evidência de cada linha.

**O card por site existe MESMO com o crawler desligado.** O `status` abre a
engine quando ainda não há nenhuma e há site configurado (`statusEngine`): sem
isso o painel responderia `sites: []` e o site novo nunca apareceria como
"sonda não rodada", que é o estado inicial de todo site. A abertura é o schema
vazio (~32 KB, volume existente) e a migração idempotente; sem `CRAWL_SITES`
o arquivo não nasce. A leitura não grava veredito nem mexe na fila.

**O ETA do status leva a fração ociosa medida**: `rateFor` sozinho assume 100%
do tempo disponível, e na VPS o Vaca parou com 38 páginas pela janela de 10 min
do tráfego. Sem fração medida o ETA não é número; é `null`.

**O ETA também usa o custo do PRÓPRIO site** (`avgCostFor`): o custo médio é
medido por site, e o estado escalar que o `buildCrawlerStatus` monta (visão do
site ATIVO) é só o fallback do caminho legado de site único. Passar esse
custo para todos os cards fazia o site inativo prometer o ETA do ativo — com o
Vaca a 1 req/página, o NerdFilmes (página de série, ~9) aparecia com 1 h no
lugar das 9 h. Site sem custo medido não pega o do vizinho: ETA `null` com
`etaBasis` explícito, nunca um número emprestado de outra obra.

**Identificação TMDB: NATIVA desde a T3-L3** (este parágrafo foi corrigido em
2026-10-27 — ele afirmava que a fiação não existia; ela fechou em `54209dc8`,
"sidecar identifica e grava a página nativamente").
`rust/crates/adom-sources/src/tmdb/` tem a busca por título (`search.rs`), o
veredito (`identify.rs`) e o cache próprio (`search_cache.rs`), com
`TmdbClient::identify` público. O `adom-crawl` declara `adom-sources` no
`Cargo.toml` e a fiação de produção é `ingest/native.rs`
(`impl ObraCatalog for TmdbCatalog`): `identify` + `get_titles` do cliente, com
store no `cache.db` de metadados (memória quando o SQLite não abre — perde a
persistência, nunca a consulta). O sidecar identifica e GRAVA a página no
próprio processo; `src/providers/crawl-identify.ts` e
`src/routes/internal-crawl-result.ts` foram apagados, e o que sobrou em
`register.ts` é o comentário do motivo (o motor grava e nada é postado para o
Node). Sem `TMDB_API_KEY` a fiação não liga a ingestão (sem nomes o `record`
queimaria `tries` de toda página). A invalidação do `streams.db` do gateway sai
do sidecar pela API admin (`POST /streams/invalidate`), fail-open: a página já
foi gravada e o pior caso é servir dado velho até o TTL.

---

## Os seis invariantes que mais quebram

**1. O orçamento de tempo é sagrado.**
O cliente Stremio aborta em 10s. A cadeia é:

```
tempo QUE SOBROU do deadline − DEBRID_RESERVE_MS (4500) = orçamento da coleta
REPLY_DEADLINE_MS (9200)               prazo absoluto da resposta
BR_PARTIAL_GRACE_MS (1500), sem invadir DEBRID_CHECK_FLOOR_MS (1500)
JACKETT_INDEXER_TIMEOUT_MS (4000)      teto por indexer global, dentro do orçamento
JACKETT_BR_INDEXER_TIMEOUT_MS (20000)  total BR — PODE passar do deadline
JACKETT_DOWNLOAD_TIMEOUT_MS (8000)     teto por salto DENTRO do orçamento BR
DEBRID_CHECK_FORMAT_MARGIN_MS (500)    o que a checagem pode gastar na resposta
```

O orçamento da coleta é **dinâmico**: `collectRaw` recebe o `deadlineAt` da
requisição e calcula `remainingCheckBudget(deadlineAt) − debridReserve`, com
piso de 500ms. Não é uma fatia fixa de `replyDeadline`. Isso importa porque os
metadados rodam **antes** da coleta (Cinemeta 2500ms + TMDB 5000ms no pior
caso): com a fatia fixa, um Cinemeta lento empurrava a coleta para além do
deadline e o usuário via "reabra em instantes" em vez de lista parcial. Quem
mexer aqui tem que rodar `test/search-budget-metadata.test.ts`, que fixa esse
contrato com metadados lentos e assert no prazo.

Os indexers globais precisam caber no orçamento da coleta; os BR **não**.
`brIndexerTimeout` é o orçamento **total** de um indexer BR: busca **mais**
resolução de magnets. `resolveCardigannDownloads` recebe um `deadline` absoluto
e cada salto de protetor de link usa só o que sobrou.

`search-plan` **isola** BR e `JACKETT_SLOW_INDEXERS` em tarefas próprias: um
NerdFilmes de 7s não pode segurar o TPB fora do balde. Globais de teto curto
continuam agrupados.

A resposta não espera pelas fontes lentas: `collectWithinWindow` despeja num
balde compartilhado e devolve o que chegou no prazo. Se só chegaram globais,
concede a graça BR — algumas UIs não repetem a resposta parcial, então o passe
tardo sozinho não torna o dublado visível. Em **série** a graça só roda com
itens no balde: balde vazio cai no fallback de pack, e gastar a graça nessa
hora rouba o tempo dele.

Quando o resto termina, o passe tardio reescreve o cache com o lote completo
(`createLatestWriter` descarta escrita velha se o pack assumiu). Na busca fria
a raspagem sozinha leva 5–6s e ainda faltam os saltos do protetor — cortar no
meio descartava os BR por falta de infoHash. Por isso `buildStreams` foi
extraído de `doSearch`: os dois passes (parcial e tardio) rodam o mesmo
pós-processamento.

A checagem de cache no passo de resposta usa o que **sobrou** do deadline
(`remainingCheckBudget`). Coleta fria que come o orçamento inteiro degrada
para `known:false` e a lista sai não-vazia; o fundo repete sem teto curto.

Se você adicionar mais uma etapa de rede num provider **global**, ela precisa
caber no orçamento da coleta — foi exatamente esse o bug de resolves rodando
fora do `AbortSignal` da busca e somando o próprio timeout por cima.

Quando o deadline estoura, `findStreams` devolve `{ streams: [], partial: true }`
**mas a busca continua em background**. Resultado vazio ou parcial é cacheado
por pouco tempo (≤ 60s): pode ser só indexer fora do ar, e o Stremio precisa
poder perguntar de novo em breve. Handler HTTP: lista que precisa de
revalidação sai com `cacheMaxAge: 0` (vazio, parcial, debrid desconhecido).

**2. Origem BR é um campo, nunca um regex de título como única fonte.**
Providers marcam `isBr: true` no resultado cru. `looksPtBr(title)` **também**
liga o flag — tracker global hospeda dublado titulado em português, e sem isso
o item era julgado contra o nome em inglês e morria antes das vagas BR.
`toStremioStream` converte em `_br`; `limitReservingBr` usa esse campo e o
remove antes de entregar ao Stremio.

**Dual + título em português.** "Dual" sozinho continua não bastando — é o
invariante do 8.12, e vale nos dois sentidos: dual nunca condena (limpeza) nem
promove (vagas BR) por si só. Mas exigir PT **explícito** (`DUBLADO`, `PT-BR`)
deixava de fora a release brasileira que escreve **"Dual Áudio"**, e o efeito
não era cosmético: sem `_br` ela não recebe vaga reservada nem a prioridade do
`brFirst`, vira um stream comum e disputa a cota da faixa contra gringo de
100–170 seeds — com o 1 seed que uma fonte da conta tem. Ela perde e some.

Medido: `Trilogia - Se Beber, Não Case! (2009-2013) 5.1 BluRay Dual Áudio
1080p` sumia da lista enquanto a irmã 720p, idêntica exceto por escrever
"Dublado", aparecia. O sintoma na tela era "o 1080p dublado não existe".

Por isso `looksPtBr` aceita `Dual` com `hasPtSigns` — título em português é a
mesma **prova positiva de origem** que o `brOriginMark` do 8.4 e a rede de
segurança do ranking já usavam; não é palpite sobre o áudio. Nos 853 magnets da
conta do operador, 42 dos 291 duals não reconhecidos viram BR, e 41 são
inequívocos (site BR nomeado, "1ª Temporada", título em português).

**Dual + idioma nomeado é o lado oposto da mesma moeda.** `audioBucket` aceitava
`Dual`/`MULTI` sem olhar QUAL idioma acompanhava a faixa: `Serenity … [Dual
Audio] [Hindi DD 5.1]` ficava no balde ambíguo `dual` (misturado aos ~452 duals
BR do painel) e o marcador `dual` de `hasPtAudioMark` **absolvia** o título no
`foreignVerdict`, então `foreignProof` saía vazio e nem a Limpeza BR nem o sweep
enxergavam o item. Hoje: Dual + idioma nomeado cai em `lixo` (predicado
`foreignLangNamedForBucket` — o núcleo da guarda **ampla** sem `MULTI` e sem
`ENGLISH|ENG`, porque MULTI afirma «faixas», não idioma, e English/ENG em
torrents BR significa PT+EN — o caso comum, não "só inglês"; o Hindi/Tamil/etc
é que são os falsos duals), e o marcador `dual`/`dual audio` passou a sofrer a
mesma guarda do `dub`/`dubbed` (idioma estrangeiro ou cirílico no path desmentem
a promessa genérica). O que NÃO mudou: `audioFromTitle` devolve `'Dual'`
(rótulo de áudio), o `…AMZN.WEB-DL.DUAL.5.1…` sem idioma continua absolvendo, e
a **condenação destrutiva** segue exigindo a lista **mínima** — Dual+Tamil/Korean/
cirílico são `lixo` de triagem e `unknown` no veredito, nunca apagam. Travado por
`test/dual-foreign-language.test.ts`. Consequência operacional: as linhas do
catálogo são **persistidas**, então o balde/`foreignProof` só recalcula no
"Atualizar Catálogo" do painel.

O caminho do **inventário da conta** é o mais exposto, e vale saber por quê:
`src/providers/account.ts` decide `isBr` **só** por este predicado. Não há
indexer BR ali para carimbar a origem pelo campo do provider, então o título é
a única evidência que existe — o oposto do caso do Jackett, onde o flag do
provider já resolve.

**Extensão contextual (`ptTitleDual`).** Quando o título pt-BR do TMDB **difere**
do original/en, um DUAL literal cujo título **começa** com esse pt vira BR via
`ptTitleDual` / `applyPtTitleDual` — mesmo sem acento nem marca `DUBLADO`/`PT-BR`
(`Lanternas Verdes…DUAL`, `A.Rocha…DUAL`). Sem o contexto da obra, Dual sozinho
continua ambíguo (EN+qualquer idioma) e `looksPtBr` falha de propósito. Medido
no índice de produção: **67/100** releases recuperáveis; MULTI e LAT/cena
francesa ficam fora (30 MULTI franceses medidos — faixa multiidioma de cena,
não dublagem BR). No dedupe, a herança (`inheritsBr`) usa a guarda **ampla**
`namesForeignDubLanguage` (LATINO, LAT, ESP, Eng-Spa, cirílico, VFF/HDLight…)
porque a decisão só **nega** BR — falso negativo de herança custa uma vaga, não
apaga da conta. A lista **mínima** `hasExplicitForeignAudio` continua exclusiva
dos caminhos destrutivos (sweep/limpeza): assimetria travada — não "uniformize"
as duas listas.

Não volte a inferir origem por `/BLUDV|DUBLADO/i` no título **no lugar** do
flag do provider — releases de `comandotorrents`, `nerdfilmes` e
`torrentdosfilmesv2` não citam nenhum dos dois, e mesmo assim são BR.

Campos com prefixo `_` (`_br`, `_seeders`, `_quality`, `_multiWork`, …) são
**internos**. Se um deles vazar no objeto entregue ao Stremio, o player pode
rejeitar o stream.

Agregadores BR podem espelhar magnets globais: origem e áudio ficam com a
listagem que vence o merge, **exceto** quando o espelho global declara DUAL e
herda BR do post BR do mesmo hash (`inheritsBr` em a81de23), com a guarda ampla
de idioma estrangeiro (`namesForeignDubLanguage`) — sem ela, LAT/ESP/VFF
emprestavam a vaga reservada. DUAL sem PT/contexto (nem `looksPtBr`, nem
`ptTitleDual`, nem herança) não ganha vaga, prioridade nem autofetch só porque
o post veio de site BR ou porque o título diz Dual genérico.

O flag do indexer BR cede em UM caso, com prova contrária: o título é o nome de
cena EN intacto (grupo de `AUDIO_AUDIT_EN_GROUPS`: `[YTS.MX]`, `-NTb`,
`-GalaxyRG`, `[rarbg]`…) **e** não tem nenhum sinal PT (`hasPtSigns`:
acento, Temporada, dublado/dual/legendado). É o agregador republicando o
magnet gringo (`enSceneMirrorTitle`, aplicado no `toStremioStream`). Medido no
magnets.db (2026-09-24): 42 de 1.353 BR-só-pelo-indexer, todos EN. `tgx`/`ethel` entraram
depois, medidos: 11 espelhos EN perdem o selo, nenhum dn/`lie` muda. Na mesma rodada, `LAT` (abreviação de LATINO) passou a
desmentir o DUB genérico (`LAT.DUB` do Cinecalidad), só no título/path, sem
condenar.

**3. Fontes BR não publicam seeders.**
Elas entram com `seeders: 1` (0 seria descartado por `MIN_SEEDERS`). Consequência:
na ordenação elas ficam sempre por último e seriam eliminadas por releases de
centenas de seeders. Por isso:

- `sortAndLimit` corta num pool **ampliado** (`maxResults * CANDIDATE_POOL_FACTOR`),
  não no número final;
- o corte real é `limitReservingBr`, **depois** do debrid, com `BR_RESERVED_SLOTS`
  vagas garantidas.
- o teto por indexador (`jl`, fallback no `maxPerIndexer` / `qi`) roda na mesma
  passada da qualidade, dentro de `limitReservingBr`; as vagas reservadas BR
  estouram o teto sem serem cortadas, mas contam na cota — a reserva fura o
  teto, não o amplia.

Inverter essa ordem faz as fontes BR sumirem silenciosamente.

E o corolário que já custou uma correção: **`_seeders` de fonte BR é
placeholder, não medição** — não o use como sinal de saúde. Um "piso saudável"
(do tipo "só relaxa a regra se ninguém tiver ≥ 3 seeders") nunca é alcançado
numa busca dominada por agregador BR, e a regra acaba relaxada em toda busca
normal em vez de no caso raro. Quando precisar de um gatilho de último recurso
no ranking, use **conjunto vazio**, não conjunto fraco: é o que
`sortAndLimit` faz para reabrir SD/480p/sem-resolução quando o filtro de
qualidade do usuário não deixa nenhum candidato de pé
(`search.qualityFilter.relaxed`, teste em `test/format-quality-last-resort.test.ts`).

**4. Sites BR indexam por título em português.**
"Coringa", não "Joker". `tmdb.getTitles` resolve isso e a busca dispara **duas
queries**: a em inglês para indexers globais e a em pt-BR para os listados em
`JACKETT_PT_BR_INDEXERS` (default: os oito cards locais, incluindo
`apachetorrent-cardigann` e `hdrtorrent-cardigann`). Todo caminho de busca precisa carregar as duas
— inclusive fallbacks de pack. O filtro `matchesName` também aceita qualquer
um dos nomes, senão a release dublada seria descartada por não bater com o
título em inglês.

`redetorrent-cardigann` e `apachetorrent-cardigann` também **zeram** com token
extra: além do SxxEyy, o ano do filme sai. Os próprios resolvers normalizam a
query como defesa dupla; os demais resolvers locais ficam fora dessa lista,
porque neles o ano ajuda a relevância.
Sequência em romano vira variante arábica (`numeralSearchVariant`) no mesmo
indexer, dentro do deadline original.

A varredura pt-BR nos globais é o terceiro caminho, não um substituto das duas
queries. Query da varredura = `franchiseRoot(título pt)` — "Jornada nas
Estrelas: O Filme 1979" devolve 1 resultado, "Jornada nas Estrelas" devolve 13.

**5. Release BR passa por filtro de título ESTRITO, em duas camadas.**
Os sites BR são buscadores WordPress que devolvem posts "parecidos" para query
curta: buscar "Fallout" trazia "Missão: Impossível – Efeito Fallout", "Fallout
4 (PC)" e "Cesium Fallout" — todos aprovados por `matchesName` (palavra inteira)
e `matchesEpisode` (sem pista de temporada, passa), e o lixo tomava as vagas
reservadas do item 3. `matchesBrTitle` (format.ts) endurece com regra de
prefixo (primeiro token relevante do título = primeiro do nome procurado) e
regra de ano por tipo (lógica do pacote BRDUB): filme aceita ±2 (ano do
lançamento BR) e série só condena quando TODOS os anos do post são anteriores
à estreia −2 — o ano do post de série é o da temporada, então "Fallout 2ª
Temporada (2025)" passa contra catálogo 2024. 2+ anos no título é ambíguo e
passa. Ele roda DUAS vezes:
- no pré-filtro de `resolveCardigannDownloads`, ANTES de pagar o protetor de
  link — o ano vem da própria query de filme ("Coringa 2019"), e é isso que
  corta "Coringa: Delírio a Dois (2024)" sem gastar um magnet;
- no filtro de título de `buildStreams` (`filterRelevantRaw`), com o
  `meta.year` do catálogo — sem essa segunda passada o jogo ("Fallout 4 (PC)")
  passaria pelo pré-filtro (query de série não tem ano) e só morreria no debrid.

`meta.year` vem sujo do cinemeta ("2024–" para série em andamento): extraia o
primeiro token de 4 dígitos antes de comparar, senão `Number("2024–")` é NaN e
a regra de ano condena TODAS as releases reais.

Homônimo escondido no MESMO post é outra família de falso positivo, e o título
não a pega: HDRTorrent publica "O Corvo The Crow e Dual" com magnets de três
filmes (The Crow 1994, The Raven 2012, The Crow 2024 — todos "O Corvo" em PT).
Para FILME, a guarda do magnet (`magnetYearContradicts`) decodifica o `dn=` e,
se ele cita exatamente UM ano que contradiz o catálogo por mais de ±2, corta a
release mesmo com o título casando. Só roda fora de série/pack (o ano do pack é
o da temporada) e DEPOIS do titleMatches — falso negativo aqui descartaria
release boa por ruído de ano no nome; por isso exige um único ano contraditório.

O espelho em SÉRIE é o veto `series-is-movie` (`seriesReleaseLooksLikeMovie`):
"Sobrenatural" é o pt-BR de Supernatural (2005) e de Insidious (2010), e o post
do filme — sem marcador de episódio e com ano posterior à estreia — passava por
`matchesEpisode` e `yearContradicts` e virava o 1º stream de S01E01 (item pronto
na conta). Com temporada pedida, release SEM pista de série (SxxEyy, temporada,
pack, "série"/"minissérie", no título e no `dn=`) e com UM único ano > estreia+1
sai. Sem ano, ano da estreia ou faixa de anos ficam. Medido no magnets.db
(2026-09-26): 9 de 6.165 releases de série cortadas, todas lixo.

Em FILME, o mesmo vazamento vem do SUBTÍTULO a mais: na busca do nome nu
("Resident Evil", 2026), "Resident Evil Vendetta (… BD 1080p …)" — o anime de
2017, sem ano no título — passava com ⚡ (2026-10-02).
`franchiseExtensionContradicts` (porte em `adom-core::franchise`; o oráculo TS
`franchise-base.ts` fica congelado no branch `esm`, com a guarda de obra-base)
corta quando o título começa pelo nome inteiro, NÃO tem ano nenhum
e a palavra seguinte não é ruído, edição (Unrated, Director's Cut, Netflix…),
pack ou palavra de outro nome da obra. Com ano no título, decidem as regras de
ano e de `named-sequel`. Só o caminho global: release BR passa pelo
`matchesBrTitle`. Medido em 198 releases globais do índice da VPS: 4 cortadas,
as 4 do Vendetta. Fica de fora o pack sem ano ("Resident Evil coleção 4
filmes dublado"): sem ano no título não há prova de quais filmes ele contém.

A exceção de franquia do inventário da conta (`filterInventoryRelevant`) **não**
se aplica aos indexers. Globais usam `matchesName` + estrutura + identidade de
obra delimitada pelo marcador de episódio (`matchesEpisodeWorkIdentity`) —
spin-off com o mesmo token no título não pode herdar a vaga.

**6. Autofetch BR e `dropUncached` são forças opostas.**
`dropUncached` apaga da conta do debrid o que não está em cache (sem isso cada
busca deixa download fantasma); `autoFetchBrDubbed` faz o oposto de propósito —
enfileira as melhores fontes dubladas quando nada tocável está em cache. A ponte
é `src/debrid/protected.ts`: cada hash escolhido entra em `hold` **antes** da
checagem de cache e só é liberado se o download não acontecer. Inverter essa
ordem deixa a limpeza matar o download no meio da mesma busca — na AllDebrid a
própria checagem apaga da conta o que não está pronto.

Já não é "um torrent por busca": o teto é `DEBRID_AUTO_FETCH_MAX` (1..12), com
uma vaga por candidato compartilhada entre os passes (`acquireSearchSlot`).
`cachedOnly` deixou de ser trava — mesmo no modo misto, sem dublada em cache o
play da próxima vez depende do download. O resto das travas (known, toggle,
fire-and-forget) continua.

---

## Mapa dos arquivos

| Arquivo | Responsabilidade |
|---|---|
| `src/addon.ts` | Processo: listen, warmup, resolvers, shutdown |
| `src/routes/services.ts` | `buildServices()`: monta o `AppServices` (config, debrid, cache, metrics, jackett, …) que os handlers de rota recebem |
| `src/routes/register.ts` | `registerRoutes()` — único ponto que monta as rotas (contrato de ordem: router do addon sem config, específicas, depois router com config) |
| `src/routes/tv-code.ts` | `makeTvCodeHandlers`: `POST /tv-code` (manifest → código de 7 dígitos, 30 min, 2 usos, em memória; só manifest desta instância ou `https://.../manifest.json` de outro addon) e `GET /tv-code/:code` (código nosso, ou 3-9 dígitos resolvidos na AFTVnews pelo `aftv`); tetos por IP e global; falhas do solver respondem 503 com `{error}` |
| `src/utils/aftv-resolve.ts` | `createAftvResolver`: resolve `go.aftvnews.com/<código>` pelo FlareSolverr (o site exige desafio do Cloudflare desde 2026-11-12); destino em `solution.url` ou no `window.location` da página; cache 24 h, 2 em paralelo, 3 tentativas em "under heavy load" |
| `src/routes/app-updates.ts` | `makeAppUpdateHandlers`: `GET /app/latest.json` e `GET /app/files/:name` (APK/EXE/TPK) de `APP_UPDATE_DIR`, só com `Authorization: Bearer APP_UPDATE_TOKEN`; sem token tudo é 404 |
| `src/routes/stream.ts` | `createStreamHandler`: o handler de `/stream` por cima do `findStreams` |
| `src/routes/public.ts` / `diagnostics.ts` / `stream-trace.ts` | `makePublicHandlers` (`/configure`, `/painel`, `/defaults.json`, `/seal-config`, os assets do painel pela allowlist **fechada** `PAGE_ASSETS` (HTML/CSS/imagens) e os módulos ESM dos clientes de `/configure` e `/painel` pela allowlist `CLIENT_ASSETS` — nome vindo da URL abriria traversal. O HTML sai da memória com `?v=<hash do conteúdo>` injetado nas referências, e por isso o asset pode ir com `maxAge` de 30d: a URL muda quando o arquivo muda, o que elimina o skew de deploy (HTML novo × módulo velho do cache). O entry do cliente, com o `?v=` corrente, é `immutable`; os filhos importados sem query saem `no-cache` e revalidam por ETag/304. A rota casa pelo path — o `?v=` não entra na allowlist), `makeDiagnosticHandlers` (`/metrics.json`, `/dashboard-status.json`, `/dashboard-action.json`, `/test-indexer.json`, `/test-resolver.json`, `/debrid-status.json`, `/stream-trace.json`) |
| `src/routes/addon-router.ts` | Router do protocolo Stremio que substituiu o `stremio-addon-sdk` no runtime (6.1): `createAddonInterface` + `makeAddonRouter` (manifest, `/stream`, CORS, `Cache-Control`). Lê o último segmento **cru** de `req.url`: `req.params` vem decodificado e quebraria a divisão dos extras |
| `src/routes/origin.ts` / `async.ts` / `types.ts` / ~~`state.ts`~~ | `originOf`/`streamsNeedRevalidation`; `asyncRoute` (wrapper do Express 4); `AppServices`/`HandlerFactory`. ~~`state.ts`~~ (`prefetchInFlight`) **removido na B4**: era um `Set` registrado no ctx que nenhum handler populava nem lia, e saiu do contrato junto (`routes/types.ts:73`) |
| `src/app.ts` | Fábrica Express (`createApp()`): manifest, `createStreamHandler`, `registerRoutes` — só compõe; reexporta `asyncRoute`, `originOf`, `streamsNeedRevalidation` |
| `src/config.ts` | Padrões do operador: todo `process.env` vira config **aqui** |
| `src/runtime.ts` | Config por usuário: schema, encode/decode/selo da URL, `opts()`, `capture()`/`run()` |
| `src/br-resolvers.ts` | Carrega os oito profiles no processo do addon (factory com config explícita, sem mutar env); `probe()` é o teste direto do painel (`/test-resolver.json`), que não toca `indexerStatus` nem o breaker |
| `src/public/configure.html` | Página de configuração: HTML + CSS + um único `<script type="module" src="/client/configure/entry.js">` (o `?v=<fingerprint>` é injetado no servidor). O JS saiu do HTML para `src/client/configure/*.ts` (ESM nativo, imports reais, sem AMD/loader/bundle): `keys.ts` tem o `KEYS`, `view.ts` o `collect`/`render`/`presets`, `init.ts` o `apply`/`fromUrl`/boot. O browser recebe o emit de `tsconfig.client.json` em `dist/src/public/client/`; os testes importam o segundo emit NodeNext de `dist/src/client/` via `test/helpers/client.ts` |
| `src/public/painel.html` | Painel de operação (superfície atual, substituiu o dashboard legado): HTML + CSS estáticos e um ÚNICO `<script type="module" src="/client/painel/entry.js">` (o `?v=<fingerprint>` é injetado no servidor). O cliente saiu de `src/public/` para `src/client/painel/*.ts` (ESM nativo, imports reais, sem AMD/loader/bundle): `entry.ts`/`app.ts` montam as dez abas (Saúde, Conta Debrid, Gate, Colhedor, Sonda BR, Chupim, Cache, Limpeza, Magnets e Diagnóstico) e a navegação por hash (`TAB_IDS`/`tabFromHash`/`selectTab`, com `#chupim`/`#colhedor` preservados), `store.ts`/`poll.ts`/`api.ts` fazem o poll de `/dashboard-status.json` e o `postAction` de `/dashboard-action.json` (além do `fetchStreamTrace`), `action.ts`/`form.ts`/`confirm.ts`/`toast.ts` concentram a UI de ação (com `useAction`/`actionFailure`) e `limpeza-model.ts`/`config-model.ts`/`diagnostico-model.ts` os modelos puros. A configuração ao vivo é o card reutilizável `view-config.ts` montado em `view-chupim.ts`/`view-colhedor.ts` (dirigido pelo schema do backend), a conta de fundo do colhedor vive em `view-harvest-debrid.ts`, o diagnóstico em `view-diagnostico.ts` e o catálogo/limpeza em `src/client/painel/limpeza/`. A aba Magnets (`view-magnets.ts`) monta o card do banco vivo (`view-magnet-bank.ts` sobre o modelo puro `bank-model.ts`), separado do estoque por conta. O browser recebe o emit de `tsconfig.client.json` em `dist/src/public/client/painel/`; os testes importam o segundo emit NodeNext de `dist/src/client/painel/` via `test/painel-*.test.ts` (sem `new Function` para ESM), com `test/painel-esm.test.ts` amarrando o grafo à allowlist |
| `src/providers/index.ts` | Fachada pós F4.4: `autofetchStatus` (snapshot **parcial** do Chupim depois do corte — config ao vivo, pausa, obras do F2 e `lastSkips`, que fica VAZIO desde a B4 por falta de escritor; os lotes vêm do worker pela admin 8711), cobertura de pool (`poolCovered`/`idxPoolCovered`) e o observador de primeira resposta; não guarda estado próprio |
| ~~`src/providers/crawl-identify.ts`~~ | **Removido na T3-L3** (`54209dc8`). A identificação é nativa: `TmdbCatalog` (`adom-crawl/src/ingest/native.rs`) liga `adom_sources::identify`/`get_titles` à costura `ObraCatalog`, e o sidecar grava a página no próprio processo |
| ~~`src/providers/collect-orchestrator.ts`~~ | **Removido no R5.** A coleta é nativa (cinco fontes + conta); `POST /internal/search/collect` e `NodeCollector` saíram. `collection-budget`/`collection-window`/`source-selection` e `stream-file-evidence` foram junto |
| ~~`src/providers/search-index-path.ts`~~ | **Removido no R4.** Índice/banco têm dono único no Rust; `POST /internal/search/index|index-write|fallback` saíram |
| ~~`src/providers/magnet-bank-instant.ts`~~ | **Removido no R4.** Instantânea/reserva 📦 e a leitura do índice são nativas (`adom-search/orchestrator/fast_path.rs`, `index_source.rs`, `native_index.rs`) |
| `test/helpers/pipeline-oracle/{debrid-instant-steps,episode-size,debrid-apply-types}.ts` | Etapas de debrid do pipeline congelado (complemento de ⚡ sem `cacheCheck`, anotação de tamanho, tipos do `applyDebrid`) — saíram de `src/providers/` em 2026-10-28: só o oráculo as consome desde a B4. O `dub-audit.ts` de produção saiu na T3-L7a (nativo em `adom-server/src/dub_audit.rs`) |
| ~~`search-cache`/`search-orchestrator`/`stream-builder*`/`debrid-pipeline*`~~ | **Removidos no F4.4.** `applyDebrid`/`play-guard` vivem em `test/helpers/pipeline-oracle/` como oráculo congelado; a decisão de produção é do núcleo Rust |
| ~~`src/providers/autofetch-{runner,candidates,batch,drain,recheck,settle,expired,terminal,index,lot-state,progress,season-index,seeds-pool,policy,gates,fallback}.ts`~~ | **Removidos na B4.** Cascata, fila, recheck, settle, pools, portões e sonda são do worker nativo (`adom-server/src/autofetch/`). A antiga ponte `/internal/search/effects` foi removida na Etapa 4; o tail atual não encaminha efeitos ao Node. Ver "Corte do TS do Chupim" |
| ~~`src/providers/br-probe.ts`~~ / ~~`src/debrid/alldebrid-fallback-evict.ts`~~ | **Removidos na B4.** A sonda é `autofetch/probe_job.rs` (`Job.kind = br_probe`) e a evicção de fallback é o passo nativo `evict_job.rs` |
| `src/providers/autofetch-obra.ts` | Teto por obra (F2): reserva volátil + registro persistido por hash (pool/acceptedAt/título/br/dubbed/id) e `obraDigest` — a identidade segura que o marker novo da Fase 6 guarda |
| `src/providers/autofetch-evict.ts` | **Só leitura da prova** BR-ready (`autofetch:v3:er:<digest>`), via `hasBrReady`, para o painel. A política e o executor saíram na B4 (passo nativo `evict_job.rs` + régua `evict_step.rs`, com os testes em `evict_job_tests*.rs`); o `adapter.evictFallbacks` ficou sem implementação de propósito, nada é apagado por omissão |
| `src/providers/autofetch-obra-summary.ts` | Resumo por obra do teto F2 para o painel (Fase 7): `keysMatching`+`peek` quiet sobre `autofetch:v3:o:`, digest de 12 chars, pools `{br, any, seeds}`, prova BR-ready e idade; nunca expõe identidade |
| ~~`src/providers/autofetch-chupim-trace.ts`~~ | **Removido na B4.** Montava `pool=…; seeds=…; probe=…` e gravava via `setTraceChupim` nos pontos de decisão que também saíram; hoje não há escritor do campo `chupim` do trace (o anel `utils/autofetch-trace.ts` fica vazio) |
| `src/providers/search-plan.ts` | **APAGADO (Fase 5)**: o plano de queries mora no núcleo Rust (`adom-search::search_plan`) |
| `src/providers/collection-window.ts` | Balde compartilhado + graça da primeira fonte BR + `stopWhen` (fast-path da conta) |
| `src/providers/harvester.ts` | **APAGADO (Fase 5)**: fila, freio de atividade, teto horário e drain são do gateway (`adom-harvest` + `adom-server::harvest`); o Node tem só a ponte `src/utils/harvest-native.ts` |
| `src/utils/harvester-live.ts` | Camada de configuração ao vivo do Colhedor e Sementes IMDb persistida em SQLite |
| `src/utils/release-index.ts` | Índice de releases por obra (`idx:v14`): fachada sobre o `IdxStore` (Rust) — record/lookup/status; o que faz o addon responder sem Jackett |
| `src/utils/release-index-store.ts` | Handle único do `IdxStore` (napi), criado sob demanda; `clearIdxStore()` para a limpeza do namespace |
| `src/utils/native-kv.ts` | Ponte do `NativeKv` (napi) sobre a tabela `cache` do `cache.db`: `kvPeek`/`kvKeys`/`kvSet`/`kvForget`/`kvRemaining`/`kvClearPrefix`, sem L1 e sem escrita direta no SQLite |
| `src/utils/stream-trace.ts` / `trace-recompute.ts` | Funil por item (P5): ledger observacional na entrada `streams`, recompute offline com peeks quiet |
| `src/debrid/live-check.ts` | Live read-only TorBox/Premiumize para `/stream-trace.json?mode=live` — AllDebrid/RD hard-block |
| `src/providers/jackett.ts` | **APAGADO (Fase 5)**: consulta, cache `raw`, breaker e resolução Cardigann são nativos (`adom-sources::jackett`); `jackett-catalog.ts` e `indexer-status.ts` ficaram |
| `src/providers/jackett-catalog.ts` | Catálogo de indexers (torznab) pra `/configure`, TTL e fallback do `.env` |
| `src/providers/indexer-status.ts` | Card online/slow/offline + `failStreak` do breaker (não sonda ao abrir a página) |
| `src/providers/prowlarr.ts` | Alternativa ao Jackett |
| `src/providers/torrentio.ts` | Pool global público da API Torrentio (Fase 1): fail-open, breaker local, `fileIdx` preservado |
| `src/providers/bludv.ts` | **APAGADO (Fase 5)**: coletor BLUDV é nativo (`adom-sources::bludv`) |
| `src/providers/crawl-sites/registry.ts` | Tabela FECHADA dos oito sites BR do motor de raspagem (`id` do card, rótulo, módulo lazy + export, `note`); `ensureSite(id)` memoiza por id e devolve `null` explícito |
| `src/providers/crawl-sites/redetorrent.ts` / `redetorrent-discover.ts` / `redetorrent-discovery.ts` | Adaptador do RedeTorrent: leitura da página (`fetchWork`, 1 request, temporada POR LINHA), descoberta (índice AIOSEO → `movies-sitemap*`/`tvshows-sitemap`, DOIS formatos de resposta, "vazio" é falha) e as regras puras de sitemap/caminho/`<h1>` |
| `src/providers/crawl-sites/season-page.ts` | As DUAS formas de página de série, ambas pela régua do Vaca: `seasonPageGroups` (post declara UMA temporada — NerdFilmes/TorrentDosFilmes/ComandoTorrents/BLUDV/HDRTorrent/ApacheTorrent) e `seriesRowGroups` (post AGREGA temporadas — RedeTorrent, `dn` > coluna `S0N`, `cardTitle` vazio) |
| `src/providers/crawl-sites/listing-discover.ts` | Núcleo da descoberta por LISTAGEM paginada (HDRTorrent e ApacheTorrent): paginação, fim de catálogo por contagem + página repetida, teto de rodada, `failures`; o HTML é do site (`readPage` injetado) |
| `src/providers/crawl-listing-series.ts` | Identidade do portão de séries no cursor de listagem: grava o estado do portão junto do cursor e o descarta quando o valor atual difere — sem isso, ligar séries depois não recuperava o acervo que a rodada com séries desligadas leu e descartou |
| `src/providers/crawl-sites/bludv.ts` / `bludv-discover.ts` / `bludv-discovery.ts` | Adaptador do BLUDV: sitemap Yoast filtrado por NOME (`post-sitemap*`, arquivo misto → tipo pelo slug), `completeByKind` por kind, "vazio" é falha; o `requestCost` é contado na chamada porque o `fetchText` deste profile não aceita hook |
| `src/providers/crawl-sites/hdrtorrents.ts` / `hdrtorrents-discovery.ts` | Adaptador do HDRTorrent (listagem, card `media-card-link`): tipo POR CARD, cursor com a identidade do portão de séries, ficha `<dt>/<dd>`, `completeByKind` com `tv_show` honesto |
| `src/providers/crawl-sites/apachetorrent.ts` / `apachetorrent-discovery.ts` | Adaptador do ApacheTorrent (listagem, card `capa-item` com href ABSOLUTO e dedupe por URL): coerência de tipo em DUAS fases, a segunda lida do post; tipo por card, cursor com a identidade do portão de séries |
| `src/providers/crawl-sites/work-name.ts` | Régua COMPARTILHADA do `<h1>` dos sites que terminam no ano (ano + vitrine fora; lista/faixa de ordinais; `&` fora do `ORPHAN_SEP_RE`): mexer aqui mexe em NerdFilmes, TorrentDosFilmes, ComandoTorrents, RedeTorrent, BLUDV, HDRTorrent e ApacheTorrent — a régua do TorrentDosFilmes (ano NO MEIO) é a única própria |
| `src/providers/account.ts` | Inventário pronto da conta como fonte (`fromAccount`) |
| `src/providers/autofetch.ts` | Marker, lock e vaga por busca do autofetch |
| `src/providers/demo.ts` | Big Buck Bunny — valida o pipeline sem indexer nenhum |
| `src/debrid/index.ts` | Registry + seleção por request + checagem com teto dinâmico + inventário |
| `src/debrid/rust-remote.ts` | Ponte do adaptador para a API interna do debrid (`127.0.0.1:8710`): `501` na checagem = `known:false` (`unchecked()`), na conta = `RustWriteError` — sem segunda pergunta ao TS |
| `src/debrid/file-selector.ts` | Seleção de arquivo no play: `pickFile`/`pickWorkFile`, `workCoverage`, `baseName`, erros (`WorkPickError`/`EpisodePickError`/`NoVideoError`/`DubLieError`) — extraído em 5.2, `common.ts` reexporta |
| `src/debrid/common.ts` | `magnetFor`/`magnetForPlay` (URI rica do banco via `magnet-bank.lookup`, com fallback ao magnet padrão), fetch JSON, lotes, `AuthError`/`QuotaError` — reexporta o file-selector |
| `src/debrid/protected.ts` | Hashes protegidos da limpeza durante o autofetch |
| `src/debrid/alldebrid*.ts` | A AllDebrid não é um arquivo, é uma família: `alldebrid.ts` é fachada; `-api`, `-check`, `-inventory`, `-cleanup`, `-reupload`, `-evict`, `-reconcile`, `-suppressed-revalidate` (terminal autoritativo de BYO) e `-play` separam consulta, posse e caminhos destrutivos. O `-fallback-evict` saiu na B4 — a evicção F6 é o passo nativo `evict_job.rs` |
| `src/debrid/*.ts` | Um adaptador por serviço |
| `src/utils/format.ts` | Barrel pós split 5.3: reexporta os mesmos 58 nomes dos 7 submódulos (ver abaixo) |
| `src/utils/stream-display.ts` | Coluna estreita do `name` do Stremio (`streamDisplayName`), com o selo `📦`/`👤 ~N` do fallback do banco; extraído de `search-names.ts` pela catraca |
| `src/utils/indexer-priority.ts` (oráculo no branch `esm`) | `priorityMap`/`compareIndexerPriority`; o porte Rust fica em `adom-core::indexer_priority` |
| `src/utils/tmdb.ts` / `cinemeta.ts` | Título pt-BR / título-ano do ecossistema Stremio |
| `src/utils/cache.ts` | L1 memória + L2 SQLite; cotas por namespace; `getWithStale` |
| `src/utils/cache-keys.ts` | Fonte única de versão de namespace (`NAMESPACE_VERSIONS`), prefixos legados (`raw1:`/`dinv1:`/`muri:`) e `prefix(ns)` |
| `src/utils/request-key.ts` | `streams:v21` + digest da conta (nunca a chave crua) |
| `src/utils/secret-box.ts` | AES-256-GCM do `dk` no install URL |
| `src/utils/sign.ts` | HMAC do `/resolve` (hash + ep + dica `w`) |
| `src/utils/deadline.ts` | `raceWithDeadline`, `remainingCheckBudget` |
| `src/utils/latest-writer.ts` | Só a escrita mais nova do passe tardio vence |
| `src/utils/logger.ts` | Níveis via `ADDON_LOG_LEVEL` (não `LOG_LEVEL` — essa é do FlareSolverr) |
| `src/utils/metrics.ts` | Contadores/histogramas do `/metrics.json` |
| `src/utils/diagnostic-guard.ts` | Token + rate limit das rotas operacionais |
| `src/utils/magnetdb.ts` | Fachada de LEITURA do banco de magnets por hash/adapter (alive/bad/lie): `forgetBadOf` (remoção física no núcleo) e `status()` (panorama do painel: tamanhos por adapter com média de TTL restante e taxa ⚡ — `debrid.check.cached`/`hashes`), RECONTO DIRETO do físico pela ponte (`summary`/`liveCount`) a cada leitura. A ESCRITA saiu (gateway + oráculo `play/magnetdb-writes.ts`); reexporta o relógio de poda; nenhuma rota importa os módulos internos direto |
| `src/utils/mag-davail-sweep.ts` | Dono do relógio de 10 min (`setInterval` + `unref`) da poda NATIVA de `mag` (magnetdb por conta) e `davail` (⚡ por hash/conta): `sweepNativeNamespaces()` devolve o par de remoções reportado pelo núcleo (`magnet_state_sweep.rs`/`davail_state.rs`, via ponte napi). O Rust não faz sweep próprio; sem este relógio o `cache.db` cresce sem teto |
| `src/utils/magnetdb-counts.ts` | `MAG_SIDES`/`MagSide` e `isSupportedHash` (régua de hash recusada antes de chamar o núcleo). O dono das linhas é o núcleo; sem ciclo com o `magnetdb` |
| `src/utils/magnetdb-inspect.ts` | Leitura/limpeza operacional do banco para o painel (Fase 3): `magInspect`/`magSummary`/`magClearBads` pela ponte nativa (`magnetState().entries`/`summary`), sem namespace `mag` no L1. Handlers em `src/routes/dashboard-actions-magnet.ts` (`magnet-inspect`/`magnet-summary`/`magnet-clear-bad`; clear-bad é destrutiva, teto 100) |
| ~~`src/utils/magnet-bank.ts`~~ | **Removido no corte da família (2026-11-01).** Era a fachada do banco VIVO: `captureItems`/`markFilterResult`, fila assíncrona, `lookup`/`findByWork`/`findByIndexer`, `status()` memoizado, `openIfEnabled`/`close` (flush+checkpoint) e `inspectHash`. A leitura é a ponte (`magnet-bank-native.ts`) e o acervo é do gateway |
| ~~`src/utils/magnet-bank-rows.ts` / `magnet-bank-schema.ts` / `magnet-bank-memory.ts`~~ | **Removidos no corte.** Eram as linhas/engines (`sqliteEngine` lazy, WAL; LRU de memória `MAGNET_BANK_MEMORY_MAX`) + tipos/codec. O dono é o `MagnetBankStore` do `adom-store` |
| ~~`src/utils/magnet-bank-merge.ts`~~ | **Removido no corte.** Eram as regras PURAS (`hashOf`, `inputFromItem`, `merge*`, `workTuple`, `parseSeeders`, `isRicherUri`); a fotografia vive no oráculo `test/helpers/pipeline-oracle/magnet-bank-merge.ts` e a régua viva em `adom-store::magnet_bank_capture` |
| ~~`src/utils/magnet-bank-search.ts`~~ | **Removido na Fase 1 (`57afd760`).** Busca READ-ONLY do painel (hash/título/recentes, allowlist de campos, teto 100) — leitura pela admin (`GET /magnet-bank/search`). O `magnet-bank-query.ts` (lote por obra da sonda TS do autofetch) saiu em 2026-10-28, sem consumidor desde a B4 |
| ~~`src/utils/magnet-bank-lie.ts`~~ | **Removido no corte.** Lie GLOBAL (união de `mag:v1:lie:` de qualquer conta) que promovia `lied` no merge do banco — promoção agora em `magnet_bank_capture` |
| `src/utils/magnet-uri.ts` | Regras puras da URI do post: `sanitizeMagnet` (valida `xt=urn:btih:`, remove credencial, teto de 2048 B, piso de `TRACKERS`, devolve `null` se equivale ao padrão) e `defaultMagnet`; alimenta o banco, não mais o cache |
| ~~`src/utils/release-work.ts`~~ | **Removido no corte.** `releaseWorkTargets`: em quais obras (pedido + pack/série declarada) uma release é recuperável — mesma régua do `destinoDe` do índice. SEM chamador de produção desde a obra nativa: a obra é gravada pelo commit nativo (`enqueue_obra.rs`). Golden `release-work` CONGELADO em 2026-11-02: registry e gerador saíram (não há mais TS para regenerar), mas corpus/jsonl/manifest e `release_work_golden.rs` ficam, porque o `cargo test --workspace` do CI os roda e o porte `adom-core::release_work` segue em produção (banco, crawl, fallback) sem testes próprios |
| `src/utils/metric-id.ts` | `safeMetricId`/`indexerFallbackMetricKey`: fonte única da chave `fallback.indexer.<id>` entre produtor e painel |
| ~~`src/providers/magnet-bank-hook.ts`~~ | **Removido.** Era a ponte stream-builder → banco (hashes não-conta/não-fallback e `targetsFor` escrevendo o `passed_filter` da obra); a obra é gravada pelo commit nativo (`enqueue_obra.rs`) |
| `jackett-bludv/*.yml` | Definitions Cardigann dos indexers BR |
| `resolvers/` | Núcleo comum dos resolvers (**TypeScript/ESM puro**, sem `package.json` na pasta). Config explícita: `env-config.ts` (monta a config por chamada; único ponto que lê env dos knobs do profile) e `shim-instance.ts` (Proxy lazy genérico dos shims). `is-main.ts` (helper import-safe de `import.meta.url` × `argv[1]`, com fallback Windows, que substitui `require.main === module`). Processo: `runtime.ts`, `site-selector.ts` (failover de host, knobs injetáveis), `cache.ts`, `http-server.ts`, `flare.ts` (defaults de env só como fallback de quem chama sem opções). Rede e segurança: `transport.ts` (`followProtectedUrl` — laço único para quem usa protetor), `protector.ts` (allowlist de host), `nested-url.ts`. Conteúdo: `text.ts`, `matching.ts`, `search-posts.ts`, `torznab.ts`, `concurrency.ts`, `release-rules.ts`, `release-format.ts`, `magnet-extract.ts`, `types.ts`. Perfis por site em `profiles/*.ts` (cada um exporta `createResolver`/`DEFAULTS`/`META`) |
| `*-resolver/` | Shims de compatibilidade/standalone (**TypeScript/ESM**, sem `package.json` de override): `<nome>/server.ts` constrói uma instância lazy de `../resolvers/profiles/<nome>.js` (via `shim-instance.ts`) e a publica como `export default` (o shape que todos os consumidores já importavam); no modo processo-separado lê env explicitamente no ponto de entrada e sobe com `isMain(import.meta.url)`. Os `server.d.ts` foram removidos — a implementação TS é o contrato; `nerdfilmes-resolver/test.ts` e `torrentdosfilmes-resolver/smoke-test.ts` também são compilados pelo tsc |
| `types/domain.d.ts` | Tipos do domínio: `Stream` (união que exige ação), `ParsedSeasonEpisode`, `DebridAdapter`, `AccountStatus`, `MatchContext` |
| `test/helpers/stub.ts` | Dublê de `fetch`, `patch()` de módulo e `testOpts()` — o cast mora aqui, não espalhado |
| `test/e2e/e2e-harness.ts` | App real (`createApp`) + fetch dublê; zero rede externa |
| `Dockerfile` / `scripts/entrypoint.sh` / `docker-compose.yml` | Imagem única, supervisor, loopback |
| `scripts/magnets.ts` | Inventário/limpeza da conta |
| `scripts/check-test-list.ts` | Cobra a lista explícita do `npm test` |
| `scripts/build-assets.ts` | Copia para `dist/` só assets não-compiláveis (`src/public`, `test/fixtures`, `jackett-bludv`); `resolvers/` e os oito `*-resolver/` são emitidos pelo próprio `tsc` e não são mais copiados |

Pós split 5.3, `src/utils/format.ts` virou um barrel que reexporta os mesmos
58 nomes de antes; a lógica mora nos 7 submódulos em `src/utils/` (sem ciclo,
cada um só importa dos que vêm antes): `title-normalization.ts` (base),
`episode-matching.ts` (episódio/temporada), `release-matching.ts`
(título/estrutura/filtros puros: `matchesName`, `matchesBrTitle`,
`filterRelevantRaw`, `magnetYearContradicts`, …), `audio-quality.ts`
(qualidade e áudio: `qualityFromTitle`, `looksPtBr`, …), `stream-quotas.ts`
(cotas: `limitByQualityAndIndexer`, `limitReservingBr`, …),
`search-names.ts` (queries de busca + `toStremioStream`) e
`stream-ranking.ts` (ordenação: `sortAndLimit`, `dedupeByHash`, pools do
autofetch). É o melhor lugar para testar comportamento sem subir rede.

---

## Convenções

**O typecheck é portão, não enfeite: `npm run typecheck` fica em ZERO.** Não há
mais `@ts-check` nem `@ts-nocheck` no repositório — todo `.ts` é verificado, e o
`noEmitOnError` impede build sujo. Se o contador subir, conserte antes de seguir:
1.661 erros abertos foi o estado em que o portão deixou de servir para qualquer
coisa, porque ninguém lê essa lista para achar o que importa.

**O teto de 400 linhas por arquivo é portão, com catraca: `npm run lint:lines`,**
baseline commitado em `.line-budget.json`. Arquivo NOVO acima de 400 reprova
sempre, sem escape; legado só reprova se CRESCER além do baseline — o escape é
`npm run lint:lines -- --bless`, que regrava o baseline daquele arquivo e o diff
do JSON entra no commit, visível na revisão. Quando o arquivo diminui, o script
regrava o baseline para baixo sozinho: a folga não acumula. A extração do JS/CSS
inline dos HTML do painel (§5.9) e o cutover C3 do dashboard já foram feitos: os
clientes de `/configure` e `/painel` vivem em `src/client/<nome>/*.ts` (ESM
nativo, imports com `.js`, fora de `src/public`), o `test/helpers/client.ts` e
os testes do painel (`test/painel-*.test.ts`) também são varridos, e o
`painel.html` não tem
mais JS inline (só um `<script type="module">`). Os `.html` seguem fora da
varredura (o filtro lê `.ts`/`.js`/`.css` — os módulos e o CSS estão sob a
catraca). Sem o gatilho, arquivo novo nasce com mil linhas e ninguém percebe até
a extração ficar cara: `vacatorrent.js` entrou com 1.025 linhas e nada reclamou.

**Tipe o que a função PRODUZ, não só o que ela recebe.** O valor está aí: por
muito tempo as anotações eram todas de entrada e nada cobrava o retorno — foi
assim que `parseTitleSeasonEpisode` ganhou um campo novo e quebrou oito
`deepEqual` que só apareceram ao rodar a suíte. Os contratos de domínio ficam em
`types/domain.d.ts`, e três merecem cuidado especial:

- **`Stream` é uma união que exige AÇÃO** (`url`, `infoHash`, `externalUrl` ou a
  marca interna `notice`). Um `{ name }` puro é reprovado na origem — ele não é
  renderizado por cliente nenhum e some da tela sem erro. Anotar a fábrica
  (`toStremioStream`) é o que faz esse erro aparecer em compilação.
- **`ParsedSeasonEpisode`** distingue `complete` (série inteira) de `seasonPack`
  (uma temporada nomeada). Mexer no retorno sem mexer no typedef falha na hora.
- **`DebridAdapter`** é o contrato dos cinco serviços. Foi anotando
  `debrid.current()` que apareceu um `accountStatus: Promise<unknown>` enquanto
  o código lia `status.limitUsed` — contrato subespecificado que nenhum teste
  pegaria.

**Falso positivo do compilador se resolve tornando o código verificável, não com
cast.** `Number.isFinite(x)` guardado num booleano intermediário não estreita
tipo; extrair a variável (`const fairUse = … ? Number(x) : null`) mantém o mesmo
comportamento e dispensa a mentira. Cast é último recurso, e quando for
inevitável, concentre num helper com comentário — como o dublê de `fetch` em
`test/helpers/stub.ts`, que guarda o cast num lugar só em vez de espalhar 180.

**Leitura de campo inexistente NÃO é pega** (em `.ts` como era em `.js`): o que
o portão cobre é construção de objeto fora do contrato e argumento de tipo
errado. Para a classe de bug que mais dói aqui — como tracker brasileiro escreve
título — quem protege continua sendo teste com dado real, não o compilador.

**Idioma.** Comentários, logs e mensagens em **português**. Nomes de variáveis e
funções em **inglês**. Mantenha assim.

**Comentários explicam o porquê, não o quê.** O padrão do repositório é comentar
a decisão não óbvia e a consequência de desfazê-la:

```js
// O site não publica seeds. 0 faria o filtro MIN_SEEDERS descartar a
// release antes de consultar o swarm; 1 é o valor neutro.
seeders: 1,
```

Não escreva `// itera sobre os resultados`.

**Logs são prefixados por subsistema**: `[search]`, `[jackett]`, `[bludv]`,
`[debrid]`, `[autofetch]`, `[account]`, `[cache]`, `[tmdb]`, `[resolve]`,
`[br]`. Use `console.warn` / `log.warn` para degradação esperada (indexer fora
do ar) e `error` só para falha real. Nível do addon: `ADDON_LOG_LEVEL`, nunca
`LOG_LEVEL`.

**Nada de config hardcoded.** Todo número ajustável entra em `src/config.ts` com
default e comentário, e no `.env.example` com a mesma explicação. Timeouts
literais espalhados pelo código são bug em potencial — eles escapam da cadeia de
orçamento do item 1.

**Falha de rede nunca derruba a busca.** Todo fan-out usa `Promise.allSettled`
(ou o equivalente no `collection-window`); todo provider tem `try/catch` que
devolve `[]` e loga. Um indexer fora do ar significa menos resultados, nunca
erro para o usuário.

**Circuit breaker** (`JACKETT_BREAKER_*`): indexer `offline` em N amostras
seguidas deixa de receber orçamento até o cooldown. `slow`/`degraded` não
abrem o circuito. `/test-indexer.json` ignora o breaker — é ele quem repara.
A varredura pt-BR **tardia** também ignora (`ignoreBreaker: true`): o dublado
raro mora justamente no indexer recém-derrubado, e fora do caminho da resposta
ela não gasta prazo de ninguém. A varredura **inline** não ignora — ela divide
o orçamento com a resposta.

---

## Armadilhas conhecidas

- **Importar `src/addon.ts` sobe o servidor.** Testes usam `createApp()` de
  `src/app.ts`. Não copie rotas no harness — o e2e já instancia o app real.
- **Caminho relativo mudou de profundidade com o `dist/`.** O código roda de
  `dist/src/...`, então `__dirname` e `require`/`import` relativos apontam para
  dentro de `dist/`. Dois casos já mordidos: o `DB_PATH` do cache precisa subir
  **três** níveis para achar `data/cache.db`, e os oito profiles são importados
  estaticamente de `resolvers/profiles/<nome>.ts` (import com a extensão do
  emit, `../resolvers/profiles/<nome>.js`; os shims
  `*-resolver/server.ts` seguem existindo para os testes e o modo standalone, e
  importam o mesmo profile mais `resolvers/shim-instance.ts`) — no container o
  `resolvers/` e os `*-resolver/` têm que chegar a **`/app/dist/resolvers/`** e
  **`/app/dist/*-resolver/`**, o que o `tsc` faz (o build-assets parou de copiar
  `resolvers/` e `*-resolver/`; só assets não-compiláveis passam por ele).
  **Localmente isso passa
  despercebido** porque o `npm run build` já compila os resolvers para `dist/`;
  só o `docker run` revela. Mesma armadilha vale para
  asset: o `tsc` não copia `src/public/`, quem copia é o passo do
  `npm run build`.
- **"Temporada Completa" no singular é pack de UMA temporada, não da série.**
  `2ª Temporada Completa` cobre só a 2ª; `Todas as Temporadas`, `Série Completa`
  e `Temporadas Completas` (plural) é que cobrem tudo. Tratar o singular como
  cobertura total fazia S01/S02 entrarem na lista do S04E06. O parser também lê
  **lista de ordinais antes do plural** (`1ª 2ª 3ª … 7ª Temporadas`), que a regra
  de temporada única enxergava como só a última. Varredura em 3.794 títulos reais
  dos sete indexers BR: 470 passaram a ser cortados em alguma temporada, nenhum
  falso corte. O padrão mais comum entre eles é o post "Todas as Temporadas"
  cujo arquivo é **uma** temporada (`… Dual 3ª TEMPORADA … 8.27 GB`).
- **Pack pode mentir na descrição, e o `pickFile` entrega o maior arquivo.**
  Medido em True Detective: dois posts do NerdFilmes anunciados como "4ª
  Temporada (2024) DUBLADO", com ⚡, continham a **3ª temporada em inglês** —
  `pickFile(S4E6)` não achou `S04E06` e caiu no fallback do maior vídeo,
  devolvendo `S03E04`. Nenhum filtro de título pega isso: o título casa
  perfeitamente. O único ponto que vê a verdade é o `resolveLink`, onde os
  arquivos reais são listados. Ao mexer no `pickFile`, lembre que "não casou o
  episódio" e "não há episódio no nome" são casos **diferentes**: o primeiro é
  prova de conteúdo errado.
- **A PASTA do torrent carrega o `SxxEyy`, então todo arquivo dentro dela casa
  o episódio pelo caminho.** Medido em House of the Dragon S01E01 (fonte
  dublada do comandotorrents): a pasta era
  `House.of.the.Dragon.S01E01.1080p.FULL.WEB-DL.DUAL.5.1/` e os três arquivos
  dentro dela — propaganda de 22 MB, um `.mp4` de 65 MB e o episódio de 4,6 GB
  — casavam igual. O desempate era `strong[0]`, a **ordem do torrent**, que não
  diz nada sobre conteúdo: o player abria
  `1XBET.COM_promo_SHREK_dinheiro_livre.mp4` com a legenda certa por cima.
  Por isso o casamento mede primeiro o **nome do arquivo** (onde está a
  informação que distingue) e só cai para o caminho inteiro quando nenhum nome
  traz o marcador; empate real entre arquivos do MESMO episódio é decidido por
  tamanho. Não volte a decidir isso por ordem.
- **`isSiteAd` precisa pegar domínio COM texto depois.** Ele nasceu casando só
  o nome que é o domínio inteiro (`www.BLUDV.com.mp4`) e deixava passar
  `1XBET.COM_promo_SHREK_dinheiro_livre.mp4`. O separador exigido depois do TLD
  é `_`/`-`/espaço, **nunca ponto**: com ponto, `Filme.se.algo.mkv` (nome
  legítimo cujo token do meio é um TLD) viraria propaganda e o arquivo real
  sairia do pool. Ao afrouxar esse regex, rode
  `test/debrid-pick-work.test.ts` — o caso do TLD acidental está lá.
- **`matchesName` é o único portão de TÍTULO do caminho global de série — e a
  razão 0.6 é frágil em nome curto.** No caminho BR, `matchesBrTitle` encadeia
  três guardas por cima dele (precisão, prefixo, ano); no global de série, as
  guardas seguintes abstêm-se — `matchesEpisodeWorkIdentity` só decide quando o
  título carrega marcador de episódio (release de filme não carrega), e o
  prefixo/sequência de filme são pulados de propósito ("S01E02.From"). Caso
  medido: "Shaun of the Dead (2004)" entrava na busca de "The Walking Dead:
  Dead City" porque o nome pedia [the, walking, dead, dead, city] e o candidato
  marcava the + dead + dead = 3/5 = 0.600, exatamente o corte. Duas regras
  consertaram e **não podem voltar atrás**: `wanted` deduplicado (token
  repetido no nome não vale acerto dobrado) e artigo inglês fora do conjunto
  significativo (o filtro de comprimento `> 2` foi calibrado para ruído pt-BR
  de 1–2 letras e não pegava "the"; use o `LEADING_ARTICLES` existente, não
  uma lista nova — e preserve o fallback de nome curto que É artigo: "The
  Bear", "From"). Para a lacuna de ano, a série global ganhou a metade do ANO
  da `matchesTitleStructure` (helper `yearContradicts`, mesma regra que o BR
  já aplicava: só condena quando TODOS os anos do título são anteriores à
  estreia −2). Quanto mais curto o nome, mais exposta a razão: série-mãe
  "The Walking Dead" fazia 2/3 = 0.667 — pior que o spin-off.
- **Nome de 1–2 tokens não tem cobertura que discrimine: a identidade vira
  POSIÇÃO** (`matchesShortNameIdentity`, em `release-title-rules.ts`, ligado no
  `filterRelevantRaw` só no ramo `!isBr`). Com a base da cobertura em um ou dois
  tokens, o corte de 0,6 já é "todos os tokens presentes" — e o ARTIGO contava
  como acerto, então qualquer release que trouxesse `the` + `boys` passava de
  "The Boys": "The Hardy Boys S01 1080p" e "Detective Conan Movie 22 The
  Detective Boys" (medido em tt1520211, 2026-09-28; "Trailer Park Boys" escapava
  do mesmo furo sempre que o índice publicasse o artigo no nome). As guardas de
  precisão NÃO cobriam nenhum desses casos: `matchesEpisodeWorkIdentity` só mede
  quando a release traz o par SxxEyy num token só, e `matchesGlobalSeriesNoMarker`
  só roda no pedido de Episódio E com o título sem marcador nenhum — **pack de
  temporada e busca de série inteira ficavam sem portão nenhum** depois do
  `matchesName`. A regra exige que o primeiro token que NOMEIA a obra
  (`firstWorkToken`, que pula ruído de release, artigo, marcador de episódio e a
  etiqueta de uploader do começo) seja o do nome procurado — a mesma régua que a
  `matchesTitleStructure` já aplica no caminho de FILME. Três invariantes: ela se
  abstém para nome de 3+ tokens (aí a cobertura discrimina), NÃO roda no caminho
  BR (`matchesBrTitle` tem portão próprio) e fica dentro do `names.some` para que
  um alias que não prefixa jamais condene o release que casa pelo outro nome.
  Duas saídas estreitas para o prefixo legítimo, além do `dn=` real: depois de
  um SEPARADOR explícito (` - `, `: `, `|`, `/`, `(`) o trecho começa pelo nome
  inteiro de 2+ tokens que nomeiam ("Shingeki no Kyojin - Attack on Titan"), e
  a posse EXPLÍCITA com apóstrofo antes do nome ("Marvel's Daredevil", "Noah
  Hawley's Fargo"). A sequência contínua SEM separador não basta: "Fear the
  Walking Dead S04E01" entrou em The Walking Dead S04E01 no teste real do
  Docker (2026-09-28) quando ela bastava. Por isso "Boku no Hero Academia" e
  "Marvels.Daredevil" de cena dependem do `dn=`, e nome de um token que nomeia
  ("The Boys", "Fallout") não tem saída pelo separador — "Detective Conan - The
  Detective Boys" seria o homônimo. Cobertura e portão dividem a MESMA régua de base (`nameCoverageTokens`) — duas
  cópias desse cálculo divergiriam em silêncio quando a régua mudasse. **Não troque
  isso por lista de títulos proibidos:** a mesma classe com nome de 1 token
  (busca "Fallout" × "Thirst Trap The Fallout", "The Boss" × "Shes The Boss")
  fecha pelo mesmo portão, e o homônimo LEGÍTIMO do padrão — "Hawaii Five O" na
  busca "Hawaii" — só morre na guarda de PRECISÃO de sempre, não neste.
  Cobertura: `test/format-short-name-identity.test.ts`.
- **"Sumiu o ⚡ de todos os streams" quase nunca é bug de código.** No fluxo
  normal, stream fora do cache sai **sem prefixo nenhum** (P2P); ver
  `[AD download]` em 100% dos itens significa que a checagem de cache não
  completou. Causas medidas, em ordem de frequência: conta do debrid no teto de
  magnets, chave recusada, e só então prazo. Cheque `/debrid-status.json` antes
  de investigar o pipeline — foi um caso real em que o "culpado" aparente era um
  commit de formatação de título.
- **"A primeira resposta veio sem dublado" também costuma ser config/prazo, não
  matching.** O BR existe e chega; o problema é quando (depois do deadline, no
  passe tardio) e o que o `cachedOnly` faz com os que chegam frios. Com
  `DEBRID_SHOW_UNCACHED_BR=false` (default), BR fora do cache é ocultado pelo
  corte — e `limitReservingBr` só traz de volta o que veio a tempo. Um log
  `[debrid]` distinto avisa "N fonte(s) BR fora do cache ocultada(s) pelo
  cachedOnly" apontando a página; a métrica que separa "veio e foi ocultado" de
  "nunca veio" é o bloco `searchFirst` do `/dashboard-status.json`. Ela mede
  sobre a primeira resposta **fria** de uma busca síncrona real e conta
  **fontes, não buscas**: `responses` é o denominador — uma resposta por
  primeira build COLD CONCLUÍDA DENTRO DO PRAZO (a que estourou o deadline cai
  no `search.deadline`, não conta aqui); `brFound`/`brCached`/`brHidden` veem o
  que entrou e o que o corte tirou (funil no buildStreams + corte no debrid);
  `brVisible` é quanto foi realmente entregue na abertura; e `brLate` soma só o
  **delta** positivo que os recaches tardios agregam acima do máximo já visto,
  nunca o total repetido (um recache não re-cobra o que o anterior já cobrou, e
  um recache que correu enquanto o first ainda não confirmou não conta nada).
  SWR, prefetch e o `observeFirstPass`/`observeLatePass` do `finish` separam a
  primeira resposta dos recaches. Não "consertar" trocando o default de
  `showUncachedBr` para `true` antes de medir — muda de comportamento
  silenciosamente para quem escolheu `cachedOnly` e o próprio log + métrica
  existem justamente para decidir com base na janela de dados.
- **Fase 2 de timing da primeira resposta (métricas em `/metrics.json`).** Onde
  o bloco `searchFirst` do painel conta **fontes**, cinco timers registram
  o **tempo** da mesma abertura: `search.first.metadata`, `search.first.collect.global`,
  `search.first.collect.br`, `search.first.debrid` e `search.first.total`. Os
  cinco são emitidos **atomicamente no mesmo bloco** e só quando o
  `search.first.responses` conta — ou seja, apenas quando a primeira build
  COLD de uma busca síncrona real terminou **dentro do deadline**. Corte por
  prazo não gera bloco: cai em `search.deadline`; `search.response` e
  `search.metadata` continuam registrando a execução quando ela termina em
  background, fora deste bloco.
  Global e BR são **envelopes paralelos** da janela de coleta: cada um mede o
  próprio orçamento e **não se somam** — o cheque não aprovaria `total ≈
  metadata + global + br + debrid`. Invocações **sequenciais** da mesma obra
  (episódio + pack complementar) **acumulam**: a abertura verdadeira é a do
  primeiro call; os demais entram juntos no mesmo `search.first`. Inventário da
  conta e leitura do índice aparecem como **residual no `total`** (não têm
  envelope próprio). O `search.first.total` mede a **execução fria**; quando o
  prefetch é promovido, ele inclui o **head-start** já feito em background.
- **A chave do `.env` e a da URL de instalação são independentes.** O app manda
  a dele selada no segmento de config; trocar só o `.env` não muda nada para
  quem já instalou, e uma pode estar quebrada enquanto a outra funciona.
- **AllDebrid tem `cacheCheck: true`.** Não trate como Real-Debrid. A consulta
  é upload, não aborta, e precisa da limpeza. README da tabela "consulta de
  cache = não" fala do endpoint instantâneo aposentado, não do comportamento
  atual do adaptador.
- **O snapshot que protege o acervo do usuário EXPIRA, e o refresh nunca é
  aguardado.** `ALLDEBRID_PREEXISTING_TTL_MS` (300s) existe porque o usuário
  também administra a conta fora do addon: uma referência congelada por
  processo autorizava apagar o que ele adicionou depois do boot. Duas regras
  que não podem ser invertidas ao mexer em `knownBefore`/`checkCached`:
  1. **Fail-safe fecha.** Enquanto `hashes` for `null` — refresh em voo,
     inventário que falhou, primeiro carregamento — os prontos ficam
     **protegidos**. Ausência de referência nunca autoriza remoção.
  2. **O refresh por TTL roda em fundo.** Só o PRIMEIRO inventário da conta é
     esperado, e mesmo esse com teto (`waitInventory`, limitado pelo
     `DEBRID_CHECK_FLOOR_MS`). Aguardar o refresh dentro do `checkCached` era
     um bug real: colocava um `/magnet/status` (timeout padrão de 6s, contra
     uma reserva de 4500ms) dentro do prazo da resposta uma vez a cada TTL —
     e, com o endpoint fora do ar, em TODA busca, porque a falha limpa o
     registro e a passada seguinte tentava de novo. Testes:
     `test/debrid-drop-uncached.test.ts`, que mede o tempo gasto.
- **`DEBRID_DROP_READY` e `DEBRID_DROP_UNCACHED` são switches independentes.**
  São dois lotes separados (`dropReady` e `dropDownload`) com métrica própria
  (`debrid.dropped.download`). Já foram um `if` só, e desligar o de download
  desligava silenciosamente a limpeza dos prontos.
- **O Link do indexer é input de terceiro.** `resolveDownloadMagnet` passa por
  `isSafeDownloadUrl` (`src/utils/net-safety.ts`) antes do fetch: bloqueia
  esquema não-http(s), loopback, RFC1918, CGNAT, link-local (incluindo o
  `169.254.169.254` de metadado de nuvem), multicast, reservados e os
  equivalentes IPv6 — ULA, link-local, IPv4-mapeado, 6to4, NAT64. O `fetch`
  usa `redirect: 'manual'`, então não há bypass por 302. **A proteção é sobre
  o literal**: hostname público que resolve para IP privado passaria, e fechar
  isso exigiria validar DNS antes do fetch — resíduo aceito de propósito, para
  não transformar indisponibilidade de DNS em falso bloqueio. `JACKETT_ALLOW_
  PRIVATE_DOWNLOAD_IPS=true` é o escape para quem roda resolvedor em rede
  privada nesse caminho.
- **Rota async no Express 4 precisa do `asyncRoute`.** O Express 4 não
  encaminha rejeição de handler `async` para o middleware de erro: sem
  wrapper, a requisição pendura até o cliente desistir. Toda rota async de
  `src/app.ts` vai embrulhada em `asyncRoute` (loga e responde 500 JSON). O
  `process.on('unhandledRejection')` do `src/addon.ts` é a rede de baixo, para
  promessa de fundo — **não** substitui o wrapper, e usá-lo como desculpa para
  não embrulhar uma rota troca crash ruidoso por requisição pendurada.
- **`cache.db` corrompido é renomeado, transiente não.** `openDatabase` só
  move para `.corrupt` e recria quando o erro é corrupção de verdade
  (`SQLITE_CORRUPT`/`SQLITE_NOTADB`, "malformed", "not a database"). `SQLITE_
  BUSY` (segunda instância no mesmo volume), stall de I/O e `EACCES` caem em
  memória e tentam de novo na próxima subida — renomear neles apagaria cache
  vivo por um glitch.
- **Mudou regra de matching? O rebuild do container NÃO invalida o cache.**
  `data/cache.db` é volume: sobrevive a `docker compose up -d --build`, e o
  `streams:v21` (lista pronta) e o `idx:v14` (acervo de releases já aprovadas)
  continuam servindo o que o filtro **antigo** deixou passar. Custou uma
  validação falsa: a correção estava no container, o teste isolado passava, e
  a resposta HTTP continuava trazendo o item errado. Depois de mexer em
  filtro/matching, zere antes de reconsultar:

  ```
  curl -s -X POST http://127.0.0.1:7000/dashboard-action.json \
    -H 'Content-Type: application/json' \
    -H "X-Indexer-Test-Token: $JACKETT_TEST_TOKEN" \
    -d '{"action":"clear-cache","confirm":true}'
  ```

  O header é `X-Indexer-Test-Token` (não `Authorization`) e `confirm: true` é
  obrigatório. Escopo por namespace (`{"scope":{"namespace":"streams"}}`) NÃO
  basta quando a regra afeta o índice — o `idx:v14` reentrega o item por outro
  caminho. Use o escopo global.
- **Correção de RELEVÂNCIA não é correção de CLASSIFICADOR — o bump de namespace
  é para o outro caso.** A relevância é REFEITA a cada busca: o `buildStreams`
  refiltra o que sai do `idx:v14` e o que a reserva do banco devolve
  (`stream-builder-pipeline` chama `filterRelevantRaw` em tudo que não é
  inventário), então a linha velha morre no filtro sem nenhum bump. O que sobra é
  a CONTABILIDADE do índice (`idxPoolCovered` pode achar que a obra já tem
  cobertura BR e pular a busca viva) e a lista já montada no `streams:v21`, que
  vive até o `CACHE_TTL` — invalide as OBRAS afetadas (é o que o reparo do
  crawl faz por obra, com `idx:v14:<imdb>*` e `streams:%:series:<imdb>:%`). Bumpe
  `idx`/`streams` só quando o que mudou é um RÓTULO persistido na linha
  (`dubbed`, `quality`): aí o conserto não aparece em obra já indexada, porque o
  classificador roda uma vez na gravação.
- **Ação destrutiva do painel exige `{"confirm": true}`.** `clear-cache` e
  `sweep-dead` devolvem 400 `confirmation_required` sem ele. São globais: não
  há escopo por instalação hoje.
- **Os sites BR trocam de domínio com frequência.** `BLUDV_URL`,
  `COMANDOTORRENTS_URL`, `NERDFILMES_URL`, `TORRENTDOSFILMES_URL`,
  `VACATORRENT_URL` e `REDETORRENT_URL` são configuráveis. Os resolvers ainda têm failover interno por saúde de **rede**
  (DNS/conexão/timeout — 0 resultados não troca de host). Parser quebrado
  geralmente é mudança de layout do WordPress, não bug de lógica.
- **Redirect permanente para domínio fora da allowlist vira fonte morta
  silenciosa.** O nerdfilmes migrou `xnerdfilmes.net` → `nerdviatorrents.net`
  → `filmesviatorrents.net` (301 em cada salto; o último em 2026-09) e o host
  novo não estava em `FALLBACK_SITE_SUFFIXES`: toda busca caía
  em `blocked_host` — que o `isNetworkError` exclui de propósito (erro de
  aplicação prova que o host respondeu), então o failover nunca sondava e o
  sintoma era "0 resultados" para sempre. O domínio novo precisa entrar em
  TRÊS lugares: a allowlist (`FALLBACK_SITE_SUFFIXES` no profile
  `resolvers/profiles/<nome>.ts`; no redetorrent e no vacatorrent, em
  `<nome>-parsers.ts`),
  o default em `src/config/resolvers.ts` (`resolvers.<nome>Url`), que o
  carregador embutido passa como `siteUrl` explícito à factory do profile, e o
  `.env.example` — **a env VENCE o default**, então
  deixar o exemplo no domínio velho faz a correção não chegar em quem copiou
  o arquivo (foi o que sobrou por corrigir na migração de 2026-09).
  Até 2026-08 esse default não era lido por ninguém e o
  modo embutido caía no default hardcoded do server.js: editar config.ts era
  um no-op silencioso. O painel também passou a mostrar o host EFETIVO
  (`activeSite`, do seletor) em vez da env crua.
  O erro agora viaja com o host (`blocked_host:<host>`) e a busca loga warn
  distinto citando-o — fonte BR que só devolve vazio: procure esse warn antes
  de culpar o parser.
- **O bludv VOLTOU (2026-08-28), atrás de challenge do Cloudflare.** A queda
  por copyright (ACE) de agosto/2026 durou semanas: `bludvfilmes.xyz` → 301 →
  `bludvfilmes1.xyz`, que respondia 522 (origin morto) — e `bludvfilmes.org`
  ainda cai na página "Website is no Longer Available" da **Alliance for
  Creativity and Entertainment (ACE)**. Na revalidação de 2026-08-28 o
  `bludvfilmes1.xyz` passou a responder **403 "Just a moment..."** (origin
  vivo, só CF) e a passagem pelo FlareSolverr acima resolveu sem nenhuma
  mudança de código: busca real devolveu 11 resultados com magnet em ~2s
  (sessão quente) e o `/test-indexer.json` do card ficou verde. Os magnets
  voltaram a ser **diretos no HTML do post** (sem protetor). `bludvfilmes.net`
  e `bludv.to` continuam parkeados (ParkLogic) — inúteis como fallback.
- **O BLUDV fechou no portão de anúncio (2026-10-13).** Os botões `Magnet-Link`
  do post deixaram de publicar o link do protetor e passaram a apontar para
  `https://bludvfilmes1.xyz/gate/go/<16 hex>?p=<id do post>` — hub que exige
  ver/clicar um anúncio. Captura pelo FlareSolverr do container (a mesma sessão
  do resolvedor): nos dois posts medidos (`batman-a-queda-do-morcego-parte-1…`
  e `batman-cruzado-encapuzado-2a-temporada…`) não há UMA âncora
  `systemads`/`videosad` e nenhum `magnet:` no HTML. A lista cai a 0 e o
  sintoma é indistinguível de "site sem o título" — por isso o portão é
  detectado e vira MOTIVO (warn no provider em processo, log do drop no
  `/search` e 502 com `bludv: portão de anúncio` no `/resolve`), nunca 0
  silencioso. **NÃO automatizar** o portão (é medição de clique/anúncio, fora
  do escopo do addon). Detalhe que quebrou a primeira regex: o `<a>` real tem o
  overlay do player injetado DENTRO dele
  (`Magnet-Link<div class="eas-video-overlay-wrapper">…</div></a>`), então
  exigir `</a>` logo após o rótulo casava só metade dos posts medidos. A
  fixture `test/fixtures/bludv-gate-post.html` é trecho literal dessa captura.
- **Erro de UM post do resolvedor BR não sobe até o HTTP.** O
  `mapLimit` de `resolvers/concurrency.ts` captura a exceção, loga (`onError`, só
  o bludv usa) e filtra o item — um post sem botão é rotina nos WordPress BR e
  custaria os outros N-1. No port Rust o mesmo ramo é `post_error_is_empty`
  (`sites/mod.rs`). Deixar a falha subir faz o `/search` devolver 502 e o
  Jackett marcar o card como "The tracker seems to be down", que é pior que o
  silêncio original: a fonte some da busca e do breaker como se estivesse morta.
- **O feed `/api` do resolvedor existe em SEIS sites, não oito (2026-10-13).**
  Só bludv, torrentdosfilmes, apachetorrent, hdrtorrents, redetorrent e nerdfilmes
  importam `createApiRoute` (`resolvers/resolver-http.ts`) no seu mapa de rotas;
  `comandotorrents.ts` e `vacatorrent.ts` não registram a rota — o TS devolve
  `404 not_found` ali. O golden do port tem `rss` nesses seis e é fronteira
  assumida nos outros dois (comentário no próprio oráculo). Medido ao vivo no
  container: o binário Rust registra `/api` para todos os oito e, onde o perfil não
  tem feed, cai no `empty_xml`/`caps_xml` genéricos de `adom-resolvers/src/callbacks.rs`
  (inclusive com `\n` literal dentro da *raw string*, ou seja, XML com
  barra-n-back barra-n) e devolve 200 onde o TS daria 404. Nenhum consumidor cai
  aí: os cards Cardigann (`jackett-bludv/*.yml`) apontam apenas `/search` e
  `/resolve`. É frente de trabalho aberta, não bug do pipeline — e o `caps` do TS
  é por perfil (o do bludv/tdf difere da string genérica).
- **O resolver bludv ganhou passagem pelo FlareSolverr** (para quando o site
  voltar): `fetchText` agora, ao receber 403 do Cloudflare, re-resolve via
  `POST <FLARE_SOLVERR_URL>/v1` e memoriza a sessão (`cf_clearance` + userAgent)
  por host em `flareSessions` (TTL `FLARE_SESSION_TTL_MS`, 20min). O fetch
  direto seguinte do MESMO host reusa o cookie sem pagar os ~20s do browser;
  `onDomainChange` limpa a sessão (o cf_clearance é por host). Só o domínio
  precisa estar na allowlist/candidatos — `bludvfilmes1.xyz` já entrou em
  `FALLBACK_SITE_SUFFIXES`.
- **Os protetores de link também trocam de host.** O torrentdosfilmes migrou
  de `systemads.net` para `systemads1.com` e TODO magnet passou a ser barrado
  porque só o host antigo estava na lista permitida. Magnet que some de um
  resolver só: cheque a allowlist do protetor antes de culpar o parser.
- **Vaca Torrent (vaqueirofilmes1.com) tem protetor de múltiplos saltos.** A
  cadeia é `systemtech.space` → `t.co` → relay → landing `vacadb.org`
  (`URL_ETAPA2`) → gate-2 com o magnet em base64 no atributo `data-link` do
  body. Os contadores de 50s/clique/nova-aba são teatro client-side — o
  resolvedor replica tudo via HTTP, com seedCookies `enc_liberado` e
  `enc_etapa1_visto`, e decodifica o `data-link` (~7 saltos, ~1-2s em sessão
  quente). `vacadb.org` e `t.co` são hosts **assert-only** (endpoint do
  protetor, nunca descoberta). Os domínios históricos `vacatorrentmov.com` e
  `vaqueirofilmes.com` ficam na allowlist do perfil para o redirect não virar
  `blocked_host`. Em 2026-10-01 o site mudou para `vaqueirofilmes1.com` e os
  dois antigos passaram a servir só uma página "Novo Endereço" — 200, sem
  sitemap e sem busca. O sintoma foi 502 no resolver (8704) e "nenhum
  movie-sitemap no índice" na raspagem, sem erro de rede nenhum: página que
  responde 200 com o aviso não aciona o failover. Troca de domínio = os três
  lugares de sempre (allowlist, `src/config/resolvers.ts`, `.env.example`).
- **O crawl do Vaca escalona ao FlareSolverr SÓ com desafio (2026-10-02).** O
  `fetchTextDirect` do profile nunca aciona o Flare (desenho da Fase 1: raspagem em
  massa não pode detonar o Chromium único). Com a troca para `vaqueirofilmes1.com`
  o fetch direto frio passou a ser desafiado (403, `cf-mitigated: challenge`) e o
  motor pausou o site sozinho (`error-streak`, 5 falhas: "desafio Cloudflare no
  caminho direto"), enquanto a busca ao vivo seguia ok (ela usa `fetchText`, com
  Flare). Agora o adaptador usa `crawlFetch` (`vaca-fetch.ts`) → `fetchTextCrawl` do
  profile: direto primeiro e, só com o desafio, UMA resolução pelo FlareSolverr (que
  memoriza o `cf_clearance` por host, então os fetches seguintes voltam a ir diretos
  por ~20 min). `vacatorrent` entrou no default de `CRAWL_FLARE_SITES` (faixa única,
  nunca dois Flare-sites juntos) e a resolução conta 1 requisição em `onRequest`.
  O sitemap lido pelo Flare chega como a TABELA do viewer do Yoast (sem `<loc>`);
  `parseSitemapEntries` cai em `parseViewerEntries` (`vaca-sitemap-viewer.ts`, lastmod
  sem segundos = `:00`, lado seguro). Medido local: 10.135 URLs, completa, 0 falhas.
  Flare devolvendo o desafio de novo é erro "desafio Cloudflare não resolvido"
  (limpa a sessão, sem laço). Testes: `test/crawl-vaca-flare-escalation.test.ts`;
  `crawl-vaca-direct-fetch`/`-hardening` agora esperam UMA resolução, não zero.

- **O laço de saltos do protetor é UM só, em `resolvers/transport.ts`.** Os
  perfis que seguem protetor chamam `followProtectedUrl`; nenhum tem laço próprio. Isso
  importa porque é ele que chama `assertAllowedUrl` a cada salto — o mutante
  MUT-06 do harness adversarial cobre esses perfis por esse caminho. Se algum
  perfil voltar a escrever o próprio laço, ele sai da cobertura sem que teste
  nenhum reclame. O teste do scheme é case-insensitive e a saída sai
  normalizada em `magnet:` minúsculo: o NerdFilmes publica `MAGNET:` em parte
  dos botões, e foi só por causa disso que ele teve laço próprio um dia.
- **Pack que repete o arquivo do avulso sai da lista.** `duplicate-pack.ts`,
  chamado pelo `annotateEpisodeSizes` só com a checagem conhecida (`cached`):
  o arquivo que o play tocaria no pack (`fsz` + `pickFile`) com os MESMOS bytes
  de uma release avulsa da lista é o mesmo arquivo — sai o pack, fica o avulso,
  e só se o avulso estiver tão pronto quanto ele (nunca troca ⚡ por download).
  Byte exato, nunca rótulo arredondado; pack sem lista de arquivos nunca é
  medido. O avulso sem `fsz` usa `_bytes` (total exato do torrent), campo
  interno que sobrevive ao `sortAndLimit` e sai no `limitReservingBr`. Medido:
  22 de 2.377 vídeos em packs tinham avulso idêntico, todos o mesmo arquivo
  (Star Trek Beyond na coleção, The Last of Us 1ª Temporada × E01). Motivo
  `duplicate-file`; métrica `search.duplicatePack.dropped`.
- **Item sem resolução também pede a lista de arquivos.**
  `packHashesMissingFiles` inclui `_quality === 'sem resolução'` além de pack e
  item sem 💾: o nome do arquivo é a fonte da resolução (`probed-quality.ts`).
  A Premiumize, que só sabia sim/não no `/cache/check`, lia os arquivos dos
  pedidos PRONTOS por `/transfer/directdl` em fundo
  (`premiumize-files.ts`, 2 por checagem, desligava com `DEBRID_QUALITY_PROBE`);
  a busca seguinte já mostrava a resolução. O arquivo saiu na Task 0.3 (ficou
  sem chamador quando a checagem nativa assumiu a lista). Medido em Widow's
  Bay (2026-10-04):
  "S01.Dub E01-E08", 10 GB, ⚡ e sem resolução. Os arquivos também não diziam
  ("…S01.Dub.EP-1.mp4"), a medição do cabeçalho (`video-quality.ts`) chegou a
  existir só para a AllDebrid (`/link/unlock`) e foi removida do Node: não
  restou chamador vivo de `adapter.fileLink` (o método saiu do tipo e da
  Premiumize em 2026-10-23). A rota `/debrid/files` do gateway ficou sem
  consumidor e só sai no corte da Fase 3.4.
  Conferido em produção: a leitura não cria transferência na conta.
- **⚡ não prova que há filme.** A AllDebrid guarda em cache o que qualquer um
  sobe: release FALSA de filme ainda no cinema ganha ⚡ e só o play descobre
  que não há vídeo (`bad`, por hash — o gêmeo seguinte escapa). A rede medida
  publica `…1080p AMZN WEB-DL…-FLUX.exe` no magnetdownload e o MESMO nome sem
  extensão no LimeTorrents. `src/providers/fake-release.ts` corta, antes do
  filtro de título, o executável no título/`dn=` e o irmão de mesmo nome da
  mesma obra (lote ou acervo) — este só quando o hash circula por UM indexer,
  porque o falso copia nome de release real. Motivo `fake-release` no funil;
  métricas `search.fake.executable`/`search.fake.twin`. Descartado como regra:
  "WEB-DL antes do digital do TMDB" (The Odyssey tinha WEB-DL legítimo com
  14.983 seeders e digital só em novembro no TMDB). O executável **da conta**
  (`fromAccount`) também sai: o nome é o do arquivo real, prova e não
  palpite (Lanterns S01E08, dois `…CAKES.exe` prontos com ⚡). A isenção da
  conta vale só para o corte do irmão, que é heurística.
- **Episódio que ainda não foi ao ar não lista pack.** Pack da temporada ou
  série completa publicado antes do episódio não pode contê-lo, e na conta ele
  sai com ⚡ para morrer no `EpisodePickError`. Com o `episodeAired` do
  Cinemeta a mais de `SEARCH_UNAIRED_MARGIN_MS` (24h, `0` desliga) no futuro,
  `filterSeriesEpisodeRaw` só deixa a release que NOMEIA o episódio
  (vazamento existe). Sem data, nada muda. No mesmo caso (Lanterns S01E08,
  2026-09-30), "S01 EP 07"/"S01 EP (01-07)" das releases indianas saía só com a
  temporada e virava pack em todo episódio — o parser lê o `EP` ancorado no
  `Sxx`.
- **Piso de seeders não corta antes do ⚡ com cachedOnly.** Boat Trip
  (2026-10-05): "O Cruzeiro das Loucas" (0 seeds) caía em `min-seeders` e
  nunca era perguntado à Premiumize. `seedFloorFor` (stream-builder-pipeline)
  manda `minSeeders: 0` ao `sortAndLimit` quando o adaptador tem `cacheCheck`,
  há chave e `debridCachedOnly`; o não pronto some pelo cachedOnly e o pronto
  toca sem swarm. Sem cachedOnly (lista P2P) o piso continua. Chupim segue com
  o próprio piso (`DEBRID_AUTO_FETCH_MIN_SEEDERS`). Kill-switch
  `SEARCH_CACHED_ONLY_IGNORES_SEEDS=false`.
- **Prazo por cliente.** O app Power Movie passou a esperar 17s (2026-10-04);
  o middleware de origin põe `replyDeadlineMs` no contexto quando o
  User-Agent casa `APP_CLIENT_UA` (`^Dart/`) e o `findStreams` usa
  `runtime.replyDeadline()` (15000 para o app, `REPLY_DEADLINE_MS` para o
  resto; `APP_REPLY_DEADLINE_MS=0` desliga). Medido local em 14 buscas frias:
  13 responderam em 1,7–4,2s (índice/instantâneo), só 1 bateu nos 9,2s — o
  que falta na 1ª resposta chega no TAIL (BR lento, Chupim), não por prazo.
  Ganho real pequeno; preenchimento progressivo no app (repetir a busca
  enquanto `cacheMaxAge` for 0) cobre o resto.
- **Dois anos de catálogo e nome de um token.** Monster (2018), tt2850272,
  2026-10-04: Cinemeta 2018 (Sundance), TMDB 2021 (Netflix). O
  `catalogYearOf` escolhia 2021 (regra do "A Fistful of Dollars") e cortava o
  global "Monster (2018) YTS"; com 2021, "Monster Hunter 2021", "Monster
  Hospital 2021" e "Monster Pets … (2021)" passavam. Medido no Jackett: global
  publica 2018, BR publica "Monstro (2021)". Agora `catalogAltYearOf` guarda o
  ano descartado (só com divergência > 2) em `matchContext.altYear`, e o
  `filterRelevantRaw` aceita o item que passa por QUALQUER um dos dois anos.
  E `shortNameTailContradicts` (filme, não BR, nome com UM token que nomeia)
  corta palavra que nomeia entre o nome e o primeiro ano do título — rótulo,
  número, outro script e token de outro nome da obra não contam; sem ano no
  título não julga; nome de dois tokens ("Resident Evil") fica com o
  `namedSequelContradicts`. Varredura local de dez filmes de nome curto
  (Joker, Alien, Heat, Tenet, Barbie, Oppenheimer, Coco, Gladiator, Dune,
  Monster): nenhuma release legítima cortada por título.
- **Resposta do índice que não toca nada vira coleta ao vivo.** A Grande
  Aposta (2026-10-04, Premiumize + cachedOnly): o instantâneo do acervo trouxe
  8 dublados BR, 0/8 em cache, todos ocultos — a 1ª resposta foi só o aviso e
  os globais prontos (⚡) só vieram na 2ª busca, pelo tail.
  `rescueEmptyIndexAnswer` (search-index-path) roda `collectRaw('all')` com o
  prazo da resposta quando o resultado do índice não tem stream com
  url/infoHash e sobra `SEARCH_INDEX_RESCUE_MIN_MS` (2500, `0` desliga);
  mescla os itens do índice e reconstrói. O tail de enriquecimento segue igual
  e reaproveita o cache cru. Local: Monster (2018) com `dc:1` respondeu com 3
  globais ⚡ + aviso de dublado baixando, em vez de só o aviso.
- **Sigla com ponto é uma palavra.** G.O.R.A. (2004), 2026-10-04: a consulta
  "G.O.R.A. 2004" não achava nada nos trackers ("GORA 2004" acha 8: YTS, TPB,
  kickass) e o `normalizeTitle` lia "g o r a", que nunca casa com "GORA 2004
  1080p". `collapseAcronyms` (title-normalization) junta duas ou mais
  letras-ponto seguidas ("S.W.A.T." → "SWAT", "U.S.Marshals" → "US Marshals")
  no `normalizeTitle` (os dois lados do filtro) e no `shapeSearchQuery` SÓ dos
  indexers globais: o WordPress dos BR casa o literal (BLUDV: "S.W.A.T." → 127,
  "SWAT" → 0). "H.264", "Once.Upon.a.Time" e "V.for" não são sigla.
- **Antes do lançamento doméstico, WEB/BluRay não é o filme; trailer nunca é.**
  The Odyssey (Nolan, tt33764258), 2026-10-05: em cartaz desde 15/07, digital
  só em 15/11 (TMDB `release_dates`, tipos 4/5/6). Todas as WEB-DL/WEBRip da
  lista eram o OUTRO "The Odyssey (2026)" (tt41605854, Tubi, 86 min — o
  TheRARBG marcava a release com esse IMDb), e dois trailers 4K saíam com ⚡.
  `tmdb-home-release.ts` lê a menor data doméstica (find → release_dates, em
  paralelo com a coleção, teto `TMDB_COLLECTION_TIMEOUT_MS`, cache 1 dia em
  `tmdbh:`); `non-feature-release.ts` corta fonte doméstica antes dela menos
  `SEARCH_PRE_HOME_RELEASE_MARGIN_MS` (48h) — marcador de cinema vence
  ("TS-V2-WEB.DL" é TS) — e trailer/teaser/soundtrack/OST sempre (featurette
  não). Motivos `pre-home-release`/`non-feature`. O `buildStreams` remonta o
  contexto do filtro: lê a data por `peekHomeReleaseAt` (cache que a busca já
  aqueceu) e agora também o `altYear` — antes a reserva 📦 do acervo passava
  por fora das duas regras. Kill-switch `SEARCH_PRE_HOME_RELEASE_CUT=false`.
  Docker local: The Odyssey de 6 WEB/trailers para 1 item sem fonte declarada;
  Barbie (lançado) intacto.
- **NerdFilmes mudou de novo de domínio e a busca da Apache quebrou no site.**
  2026-10-05, painel com os dois vermelhos ("busca no Jackett falhou"):
  `filmesviatorrenthd.net` → 301 → `www.xfilmeshd.org`; o guard recusava o
  host novo e o resolver devolvia 502. `xfilmeshd.org` entrou na allowlist e
  virou default (profile + `src/config/resolvers.ts` + `.env.example`; a VPS
  não sobrescreve `NERDFILMES_URL`). O site novo titula "… (2026) Dublado e
  Legendado Download": o `cleanPostTitle` tira a expressão inteira (antes
  sobrava "(2026) e E03"). A Apache (`apachetorrents.com`) passou a servir o
  HTML pelo cache do Cloudflare: a home cacheada não manda `PHPSESSID` e o token
  do formulário não casa sessão nenhuma — a busca volta 302 para a home até em
  navegador comum (testado com cookie do browser e token fresco). Defeito do
  site, sem contorno no resolver; o raspador (listagem) segue alimentando o
  acervo da Apache.
- **Botão de episódio da NerdFilmes/TDF é plural e às vezes intervalo.**
  "EPISÓDIOS 03" e "EPISÓDIOS 01/02" (Widow's Bay, 2026-10-04): o
  `NARROW_EPISODE_RE` só aceitava o singular, os 9 botões saíam com o título
  da temporada e cada torrent de um episódio virava pack em TODO episódio. O
  plural entrou na regex e o grupo 2 (`epRangeGroup`) dá `episodeLast`; o
  título sai `E01-E02` (o addon lê esse intervalo; `E01E02` não).
- **Release que já existia antes da estreia não contém o episódio.** A trava
  acima depende do relógio de AGORA (some a menos de 24h da estreia e depois
  dela) e o corte do `.exe` depende da conta mostrar o nome do arquivo. Em
  Lanterns S01E08 (2026-10-04), sem a conta AllDebrid, passavam RAWR/CAKES do
  LimeTorrents e MeGusta/CAKES do acervo, todos publicados 2–6 dias antes, e o
  pack velho da conta voltava com ⚡. `preAirReleases` corta todo hash global
  (não BR; na conta só vale o `first_seen`) cuja data mais antiga — `publishedAt` (PublishDate do
  Jackett) ou `first_seen` do acervo — é anterior a estreia −
  `SEARCH_PREAIR_RELEASE_MARGIN_MS` (48h, `0` desliga). Vale para sempre, não
  só antes da estreia. BR fica de fora: o post é datado pela página da
  temporada. Data < 2000 é lixo do indexer e não condena. Custo aceito: um
  vazamento real com mais de 48h de antecedência some.
- **Ano da Cinemeta pode ser o da estreia americana.** "A Fistful of Dollars"
  sai 1967; TMDB e posts dizem 1964, e o ±2 do filtro de filme cortava tudo.
  `resolveSearchNames` usa o ano do TMDB quando os dois divergem por MAIS de 2
  anos (até 2 o ±2 cobre e a Cinemeta manda). Medido em 130 filmes do acervo:
  nenhum divergia, então a regra é rara por construção.
  Dentro do ±2 o filtro aceita, mas a QUERY ainda leva o ano: em tt1117533
  (2007 na Cinemeta, 2006 em todo torrent) os 16 globais devolviam 0. O degrau
  "título sem ano" da cascata (`jackett-query-indexer.ts`) vale para TODO
  indexer desde 2026-09-30, não só os BR — abre só com a primária sem nada
  relevante, no mesmo prazo.
- **Metadado com prazo DURO (`fetchJsonWithin`, `deadline.ts`).** O
  `AbortSignal.timeout` no `fetch` não bastou: no Docker local (2026-09-30), 8
  consultas à Cinemeta ficaram pendentes para sempre, e como a promessa mora no
  `inFlight` do `getMeta`, a obra (e o episódio seguinte do prefetch) respondia
  "Procurando fontes" até o restart — 15 de 69 obras numa varredura. Cinemeta
  e TMDB (`/find`, en-US, aliases, coleção) usam o timer próprio que aborta E
  rejeita. Não volte ao `fetch` cru em nada que viva num `inFlight`.
- **Item de conta/BR sem marcador de série que abre com artigo ausente dos
  nomes é outra obra** (`foreignArticle`, `stream-builder-episode-filter.ts`):
  From é "Origem" e "A Origem 4k" (Inception) pronto na conta saía no S01E02 —
  conta e BR pulam a guarda de precisão e a comparação de nome descarta o
  artigo. "O Urso" (The Bear) passa porque o nome pt tem o artigo. No acervo:
  51 de 1.711 releases BR de série se expõem, e as que caem são todas de outra
  obra. O parser também lê o ordinal por extenso ("Primeira Temporada").
- **Fontes BR não publicam tamanho por botão.** Os resolvedores mandam o
  sentinela "1 KB" (o Jackett exige o campo, e "0 B" invalida a release
  inteira no filtro de tamanho do cardigann); o addon trata ≤ 1 KB como
  desconhecido em vez de exibir valor inventado. Não "conserte" isso.
- **Post BR publica o blob de todas as qualidades como tag, e o prefixo diz
  "Dublada e Dual" mesmo no botão legendado.** Títulos REAIS do hdrtorrent:
  `"Fallout 1ª Temporada Dublada e Dual 1ª TEMPORADA LEGENDADA 720P 1080p,
  2160p, 720p, HD, WEB-DL"` — o sufixo separado por vírgula lista TODAS as
  qualidades do post, e o prefixo é convenção do site, não descrição do botão.
  Sem cortar o blob (`stripQualityTagBlob`), `qualityFromTitle` casava o
  "2160p" e classificava um botão 720P como 4K; sem a regra do **marcador mais
  específico vence**, `audioFromTitle` devolvia Dual para LEGENDADA. Duas
  consequências que não podem voltar: (1) o rótulo errado ocupava vaga BR
  reservada, enchia a cota de 4K com não-4K e dirigia o autofetch; (2) o
  índice de releases PERSISTE `dubbed`/`quality` com os mesmos classificadores
  e vive semanas — **corrigir classificador exige bump da versão do namespace
  (`idx:v14`), senão o conserto não aparece em obra já indexada**.
- **Reserva BR é POR FAIXA, e pack cobre faixa sem dublado próprio.**
  `BR_RESERVED_PER_QUALITY` garante até N fontes BR por balde de qualidade —
  a reserva global antiga deixava o 1080p BR abundante consumir tudo e a faixa
  4K/720p sem BR mesmo existindo fonte. Quando a faixa não tem release
  dublada PRÓPRIA, o pack dublado da temporada preenche a vaga dela (Fallout
  real: 720p/4K só legendado, dublado só no pack 1080p) — o áudio PT existe
  dentro do arquivo e o `pickFile` extrai o episódio. O pack nunca desloca
  dublado próprio nem ocupa duas vagas.
- **Não adicione indexers com FlareSolverr a `JACKETT_SLOW_INDEXERS`**
  (kickasstorrents, limetorrents…). O desafio Cloudflare é re-resolvido a cada
  busca (20–24s medidos só pra abrir a primeira página); eles abortariam
  igual, só mais tarde e gastando Chromium. Fora da lista de indexers é o
  lugar deles. O 1337x também usa FlareSolverr, mas o isolamento dele é mais
  forte: index-only (nenhuma consulta ao vivo, só colhedor com orçamento
  dedicado) — não o traga de volta nem para slow nem para a resposta.
- **FlareSolverr atende uma requisição por vez — indexer morto atrasa todos.**
  O Chromium do FlareSolverr é único e as requisições entram em fila. Um
  indexer cujo desafio quebra (`tab crashed`) ocupa a fila ~10s por tentativa e
  empurra 1337x, tokyotosho e os demais para trás; um teste do Jackett chega a
  estourar os 100s do `HttpClient` só por estar na fila, sem defeito no indexer
  testado. Medido em 2026-09-12: os 18 domínios do `kickasstorrents-ws`
  (links + legacylinks do definition) estavam inúteis — 10 com `tab crashed`,
  4 sem DNS, 4 estacionados — e ele saiu do `JACKETT_INDEXERS`; o
  `kickasstorrents-to` voltou com sitelink `kickass.torrentsbay.org`.
  Revalidado em 2026-09-17: TO vivo (Flare ok no torrentsbay; filtra de
  verdade) e religado no `JACKETT_INDEXERS` do operador; WS ainda `tab
  crashed` nos espelhos testados — continua fora. Update do Jackett
  (v0.24.2531 → v0.24.2601) não conserta o WS (só cats cosméticas no TO).
  Crash de aba aqui não é memória (o 1337x resolve desafio no mesmo
  FlareSolverr): teste os espelhos do definition antes de culpar a infra e
  tire da lista o que não tem espelho vivo.
  Em 2026-10-01 a imagem subiu para Jackett v0.24.2748 e FlareSolverr v3.5.2
  (ambos por digest no `Dockerfile`; a imagem do Jackett segue no Alpine 3.24,
  o mesmo musl do `node:22-alpine`). Validação: `/test-indexer.json` nos 23
  indexers antes e depois — os 17 que respondiam seguem respondendo, os 6
  mortos seguem mortos (wolfmax4k, torrent9, therarbg, torrentgalaxyclone,
  tokyotosho e a busca quebrada do próprio Apache). Duas armadilhas da
  medição: logo depois do boot o catálogo do addon pode ler o Jackett antes
  dele subir (`catálogo indisponível` → "indexador desconhecido" nos
  globais), e a 1ª busca do rutracker pós-restart refaz o login (~31 s, depois
  0,6–0,9 s). Meça de novo antes de concluir que a versão quebrou algo.
- **O LimeTorrents classifica filme dublado como "Other" (8000).** Com
  `Category[]=2000` na URL o Jackett escondia o release ANTES de chegar ao
  addon — "Interestelar (2014) BluRay 1080p Dublado" (114 seeders) e o
  "Apocalypse Now … 720p Dublado AndreTPF" (30) nunca apareciam.
  `OTHER_AS_UNKNOWN_INDEXERS` (`jackett-results.ts`) manda a consulta sem
  categoria e o filtro local trata Other como tipo desconhecido; áudio, jogo,
  livro e o tipo errado seguem fora. Medido em 18 filmes: 0 relevante perdido,
  16 a mais nas buscas EN e 11 dublados PT vivos. Mesma família do TPB
  (`CATEGORY_UNFILTERED_INDEXERS`) e do MagnetDownload
  (`UNRELIABLE_CATEGORY_INDEXERS`); a isenção é nominal de propósito.
- **Título pt igual ao original não tem varredura pt — o colhedor usa
  "<título> dublado".** `ptSweepQueryFor` devolve `null` quando pt ==
  original ("Apocalypse Now"), e o dublado titulado só "Nome Dublado" ficava
  atrás das edições gringas. `dubbedSweepQueryFor` (`search-plan.ts`) ocupa o
  lugar dela SÓ no colhedor (`harvest-sweep.ts`, mesmo orçamento e alvos;
  kill-switch `HARVEST_DUBBED_QUERY`; métrica `harvest.sweep.dubbed`) — nunca
  na busca viva: p90 de 4,4s por consulta e o kickass disputa o FlareSolverr.
  Medido em 15 filmes: 2 dublados reais e tocáveis só por ela.
- **Buscador WordPress engasga com `:`** — `bludv.search` remove antes de
  consultar. Sintomas: título com subtítulo volta vazio.
- **Buscador WordPress BR devolve 0 para QUALQUER query acentuada.** Medido
  ao vivo em 5 títulos × 5 indexers BR: "Extermínio" → 0, "Exterminio" →
  8–16; com acento sempre 0. Por isso o `shapeSearchQuery` aplica
  `stripDiacritics` sob `isBr` — tira SÓ o diacrítico (caixa e pontuação
  ficam; `normalizeTitle` destruiria a query). Não "uniformize" aplicando aos
  globais: eles casam bem com acento (TPB achou 6 para "Extermínio") e a
  varredura pt-BR roda neles. O filtro pós-indexer não precisou mudar —
  `normalizeTitle` normaliza os dois lados.
- **`node:sqlite` não existe no Node 20.** `engines` declara `>=20` e o CI roda
  a matriz 20/22; o `openDatabase` faz `require` lazy dentro de `try/catch` (via
  `createRequire`, porque `import` estático quebraria o carregamento) e cai só
  em memória quando o módulo não existe. Não troque esse lazy por import
  estático: derruba o addon inteiro na versão sem o módulo.
- **HMAC do `/resolve` cobre a dica `w`.** Mudar o formato da rota ou os
  parâmetros do play exige manter todos eles dentro da assinatura. Sem `w` a
  string é a antiga.
- **Instalação sem config usa a `DEBRID_API_KEY` do `.env` por padrão.** Numa
  instância pública isso significa terceiros gastando a conta do operador.
  Defina `DEBRID_ALLOW_ENV_KEY=false` para transformar instalação sem `dk` em
  P2P puro; a chave explícita e selada do usuário continua funcionando.
  **Esse flag é SÓ a herança.** As features de operador sobre a conta do
  `.env` (catálogo/limpeza do painel, `sweepDead`/`sweepUndubbed`, warmer RD,
  quota-warn do colhedor, conta no painel, sampler F3) têm gate próprio:
  `DEBRID_OPERATOR_ENV_ACCOUNT=true` as liga sem herdar a chave — o gate
  efetivo é `config.debrid.envOperatorAccount` (OU dos dois). Instância
  pública completa = `ALLOW_ENV_KEY=false` + `OPERATOR_ENV_ACCOUNT=true`:
  painel funciona, anônimo fica em P2P. Não re-acople os dois flags: o motivo
  do catálogo quando a chave existe mas o gate está fechado é
  `chave-operador-desativada` (com `hint`), distinto de `sem-conta-operador`.
  **E as varreduras automáticas são da conta do OPERADOR:** quem as agenda é o
  gateway (`al_sweeps`), com a chave do `.env`; quem instala com outro `ds` na
  URL e chave própria **não** é varrido por elas. O botão do painel pede a
  rodada nativa (`runNativeSweep('sweepDead')`) e recusa a conta BYO; para
  serviço não-AllDebrid resta o dispatch legado do adaptador. Medido em
  produção 2026-09-08 (antes do corte): `.env` em `alldebrid`, instalação em
  premiumize, fila de paradas crescendo sem timer nenhum alcançá-la.
- **`src/public/` não passa por build.** É HTML/CSS/imagens servido cru. O
  painel e o `/configure` NÃO têm mais JS clássico ali: ambos são clientes
  ESM nativo em `src/client/<nome>/*.ts`, emitidos por `tsconfig.client.json`
  para `dist/src/public/client/`. Mexer neles é editar o `.ts`, nunca o `.js`
  emitido; nenhum bundler, loader ou sintaxe clássica é esperado — o cutover C3
  abandonou o suporte obrigatório a WebViews sem ESM.
- **O cache persiste em SQLite** (`data/cache.db` via `node:sqlite`,
  experimental no Node 22). Se o runtime não tiver o módulo o addon segue só
  em memória sem derrubar nada; `CACHE_PERSIST=false` desliga de propósito.
  Entrada antiga que era só um array ainda é lida (`findStreams`).
- **Suíte de testes cobre o que é puro e o e2e com fetch dublê.** `npm test`
  é a lista explícita; `npm run test:complete` cobra que nada tenha ficado de
  fora — e também que os 10 arquivos de harness (nos 6 scripts de bancada)
  existam, compilem para `dist/` e estejam referenciados em algum script do
  `package.json` (eles ficam fora do CI, e
  sem essa checagem apodreciam sem ninguém notar). `npm run test:nerdfilmes`
  cobre um resolver contra a rede. Ao mexer em matching, debrid, cache,
  runtime, rotas ou o fluxo de busca, estenda `test/` (incluindo o tier e2e se
  o contrato HTTP mudou). Para o resto, `npm run smoke` ou um script pontual
  em `node -e`.
- **O harness adversarial MUTA o `dist/`.** `test/empirical-e2e-challenger.ts`
  injeta defeitos nos arquivos construídos para provar que a suíte os pega.
  Ele guarda o conteúdo original em memória e restaura em `finally` **e** nos
  handlers de `SIGINT`/`SIGTERM`/`uncaughtException`/`exit`. Se você adicionar
  uma mutação, ela tem que entrar na mesma lista de snapshot — mutação fora
  dela deixa o `dist/` corrompido quando o harness é interrompido, e o sintoma
  seguinte é um teste "falhando" que não tem nada a ver com o seu commit.
- **Split de módulo exige realinhar o `testFile` do mutante.** Quando o símbolo
  muda de arquivo em `dist/`, o `testFile` que apontava para a suíte antiga
  pode continuar passando **com a mutação injetada** — verde por vacuidade, não
  por captura. Foi o estado do challenger após os splits 5.1/5.3/5.5: **8 das
  10 mutações** estavam vacuamente verdes porque os alvos haviam saído dos
  arquivos que aqueles e2e exercitavam. `9a8c6dd` realinhou 7 `testFile` para
  as suítes que de fato alcançam o símbolo movido (tier1-title-cache,
  tier2-invariants-security, tier2-providers-debrid, tier3-pipeline) e a
  oitava exigiu teste novo: o **Step 5** do tier4-application-scenarios reabre
  a MESMA chave dentro do TTL e exige `max-age=900` do cache completo — o
  contrato que a MUT-10 (finish gravando `partial:true`) ataca e nenhuma
  asserção anterior verificava. Cobertura voltou a 10/10. Ao mover um símbolo
  entre arquivos de `dist/`, rode o challenger e confirme que o `testFile`
  ainda o alcança — o harness verde à toa é pior que o vermelho.
- **`assert.deepEqual` do `node:assert/strict` estreita o tipo.** A assinatura
  é `asserts actual is T`: depois de `assert.deepEqual(lista, [])`, o TS trata
  `lista` como `never[]` e qualquer uso posterior (`.includes(n)`) vira erro de
  compilação. Em asserção intermediária use `assert.equal(lista.length, 0)`.
- **`BR_RESOLVERS_HOST` é o único jeito de alcançar os resolvers.** Os cards
  Cardigann chamam `http://{{ ... }}/...` montado com essa env; no container
  único ela é `127.0.0.1`. Os resolvers escutam em 8700–8708 **só dentro do
  container** — nenhuma dessas portas é publicada no host.
- **Jackett no alpine é self-contained** (binário com libcoreclr embutida):
  precisa de `icu-libs`/`zlib`/`libstdc++` e das envs `XDG_CONFIG_HOME=/config`
  + `TMPDIR=/run/jackett-temp`. O FlareSolverr é python puro + chromium/chromedriver
  do apk (chromedriver precisa estar em `/app/chromedriver`, caminho hardcoded
  no código dele) + `xvfb`. Tudo isso já está no Dockerfile — se trocar a base,
  revalide a lista de pacotes.
- **Logo do addon é PNG.** O Stremio pede 256×256 png; SVG na lista de addons
  cai no ícone de engrenagem. `/configure` continua usando o SVG.
- **Item de aviso não é stream tocável.** Não use `streams.length > 0` como
  prova de lista boa (SWR, `complete` do finish, `hasPlayableStream`).
- **Antes de mudar matching, palavra, lista de indexer ou classificação
  BR/dublado**, meça no Jackett de verdade (saúde, query pt-BR vs título nu vs
  SxxEyy, varredura, breaker). Chute de regex nesse caminho é a forma mais
  cara de "consertar" um falso positivo.
- **`overrides.path-to-regexp` no `package.json` fecha um ReDoS de verdade,
  não ruído de `npm audit`.** O Express 4 depende diretamente de
  `path-to-regexp@~0.1.12` (`<=0.1.12` é vulnerável — 3 advisories de
  backtracking catastrófico), e o router próprio expõe
  `/stream/:type/:id/:extra?.json` sem `basic_auth` por padrão. O override
  força `^0.1.13` (mesma major, já corrigida) em toda a árvore. O
  `stremio-addon-sdk` ficou apenas em `devDependencies`, como referência nos
  três e2e que constroem um addon sintético; a cadeia
  `inquirer → external-editor → tmp` não entra na imagem nem em
  `npm audit --omit=dev`. Não faça `npm audit fix --force`.
- **`overrides.qs` mantém Express 4 com o parser corrigido.** Express 4.22.2
  e body-parser 1.20.6 pedem `~6.15.1`; o override `^6.16.0` fecha os
  advisories `GHSA-x5fp-wj9c-mxmx` e `GHSA-4mjr-xmp4-gh2g` sem migrar
  Express de major. Preserve o lockfile e valide suíte + audit de produção
  ao atualizar ou remover o override.
- **`overrides.proxy-addr` é o único dos três que NÃO fecha um buraco deste
  addon** — e é honesto dizer por quê. O `GHSA-jqcg-44mw-7w3h` (crítico,
  `<=2.0.7`) é spoofing de IP via subrede confiada em IPv4 mapeado em IPv6
  (`::ffff:a.b.c.d`): quem confia num proxy aceitaria o `X-Forwarded-For`
  forjado. Aqui nada exercita esse caminho — `trust proxy` nunca é setado
  (então `req.ip` não consulta a lista de confiança) e o rate limit do
  `diagnostic-guard` chaveia na string literal `'global'`, não no IP. O
  override existe porque o `npm audit --omit=dev` é gate BLOQUEANTE do CI e o
  conserto é grátis: o Express 4.22.2 pede `~2.0.7`, faixa que já admite o
  `2.0.8` corrigido, então o override só torna explícito em toda a árvore o
  que a resolução faria sozinha (mesma major, sem migrar Express). Se algum
  dia o addon passar a ler IP de cliente (rate limit por IP, allowlist,
  log de origem), aí o advisory deixa de ser teórico — e a trava já estará
  no lugar. Preserve o lockfile e valide suíte + `npm audit --omit=dev` ao
  atualizar ou remover.
- **O cliente HTTP do Jackett é .NET/SChannel: ele não passa em todo site.**
  Medido no Docker local (2026-10-24) com o `torrentgalaxyclone` stock: HTTP
  **200 com ZERO itens** — a página de desafio do Cloudflare (381.622 B, 50
  linhas, `server: cloudflare`), **byte-idêntica** para qualquer User-Agent
  (node, Chrome, `Jackett/1.0`, curl e vazio). Não é header, é **transporte**.
  O `reqwest` 0.12 com rustls (HTTP/1.1) passa limpo (10/10, 0,22–0,61 s) e o
  FlareSolverr passa mas custa 2,7–3,8 s por chamada (demais para o caminho
  quente). O `is_cloudflare_challenge` dá **falso positivo** nesse site (marca
  desafio numa página de 200 com 50 linhas): use `is_direct_challenge`.
  Antes de culpar o parser, meça o TRANSPORTE.
- **Resolver Rust novo sem entrada em `DEFAULT_PORTS`/`DEFAULT_URLS` sobe
  “saudável” e devolve 200 com ZERO itens.** O binário `adom-resolvers` sobe
  uma porta por entrada do CSV `BR_RESOLVER_RUST`; site sem URL registrada
  fica sem candidato e a listagem sai vazia **sem erro** — o zero silencioso
  que a sonda de 40 (e o `probe` do painel) existe para pegar. Cadastre o
  site nos DOIS arrays (`main.rs`) e confira o `/health` + `/search?q=` da
  porta nova antes de ligar o card.
- **Cardigann local apontando para o resolver: o contrato é o `div.posts >
  div.release` e o magnet em texto puro.** O `search.rows.selector` do YAML
  casa as linhas do HTML sintético que o resolver monta; o `download.before`
  (`inputs.url: {{ .DownloadUri.AbsoluteUri }}`) chama o `/resolve` e extrai o
  magnet por regexp no corpo (`selector: body` + `usebeforeresponse: true`).
  Se o seletor divergir do HTML que o resolver emite, o indexer responde
  **200 com zero releases** — e parece site quebrado, não card errado.
- **Id de indexer aposentado: o `ji` selado na URL NÃO passa por
  `indexerList()`.** O `RETIRED_INDEXERS` do TS cobre a lista padrão; o
  `ji` que vem **selado** na URL de instalação é normalizado em
  `src/runtime.ts` e, no Rust, em `adom-core::retired_indexers`. Sem os dois
  lados, uma instalação existente perde o indexer na URL (o card existe, mas
  a busca não o pede). `test/config-indexer-aliases.test.ts` amarra os dois
  mapas lendo o arquivo Rust.
- **`wolfmax4k` não tem caminho sem browser.** O Wolftorrent exige Turnstile
  (`POST /api/descargas` → 403 sem token) e o download final é blob cifrado
  (`enlacito.com`): o FlareSolverr não resolve o desafio e sem token não há
  magnet. O card foi **estacionado** e o id **mantido listado** (aparece
  offline no painel, religável) — por isso ele NÃO entra no mapa de
  aposentados (lá o id seria renomeado, e o rename o sumiria).

## Git

Branch de trabalho: `esm`. Commits em português, prefixo
convencional (`feat:`, `fix:`). `adon-power-movie` é a linha antiga
(pré-migração TS/ESM) — o deploy e o cron que ainda a observam precisam ser
realinhados ou a `esm` precisa ser merged. `.env` é ignorado e **contém chaves
reais** — nunca faça commit dele nem cole seu conteúdo em output.
