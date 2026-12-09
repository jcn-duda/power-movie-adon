import { list, num } from './helpers.js';

// Fábricas (não objetos prontos): módulo ESM é cacheado, e cada re-avaliação
// do compositor src/config.ts (ex.: bust de cache nos testes) precisa reler o
// process.env — a chamada re-executa, o objeto de módulo não.
// Preferências de resultado (cotas, vagas BR, estilo do nome do stream).
export const searchSettings = () => ({
  // Dublado antes de legendado DENTRO da mesma qualidade. Ligado por padrão: o
  // diferencial do addon é conteúdo BR dublado, e desligado as cotas por
  // qualidade (max1080p e cia.) não distinguem áudio — três releases legendadas
  // do mesmo post enchiam a cota do 1080p e empurravam a DUAL para fora.
  preferDubbed: String(process.env.PREFER_DUBBED || 'true') === 'true',
  // Default da instalação cuja URL não traz o `c`; o gateway lê a mesma env.
  excludeCam: String(process.env.EXCLUDE_CAM || 'true') === 'true',
  // `compact` deixa na coluna estreita do Stremio só qualidade/áudio/BR/seeds;
  // a release inteira fica no `title`, que é a coluna larga. `full` duplica a
  // release nas duas — só faz sentido em cliente que ignora o `title`, e custa
  // ~11 linhas de altura por stream no Stremio.
  streamNameStyle: process.env.STREAM_NAME_STYLE === 'full' ? 'full' : 'compact',
  // Mostra o indexer no `name`, além da linha de metadados. Alguns clientes
  // só exibem a fonte se ela vier neste campo, sem reconhecer o marcador ⚙️.
  streamNameShowSource: String(process.env.STREAM_NAME_SHOW_SOURCE || 'true') !== 'false',
  // Sem 480p e SD por padrão (decisão do operador, 2026-09-24). Env AUSENTE usa
  // este padrão; `QUALITY_FILTER=` vazio de propósito volta a aceitar todas. O
  // BR sem resolução passa pelo balde próprio, e o último recurso do
  // sortAndLimit reabre SD/480p quando nada mais sobra.
  qualityFilter: list(process.env.QUALITY_FILTER ?? '2160p,1080p,720p'),
  minSeeders: num(process.env.MIN_SEEDERS, 1),
  // 10 (era 40): padrão = a config que o app Power Movie usa em produção
  // (2026-12). Lista curta cabe na tela da TV sem rolagem; as vagas BR
  // (BR_RESERVED_SLOTS) continuam garantidas dentro dela.
  maxResults: num(process.env.MAX_RESULTS, 10),
  // 2 em todas (era 3; antes 6): decisão do operador em 2026-09-24 por lista
  // mais curta — duas fontes gerais por qualidade.
  // A página tem UM controle para as seis cotas, então o número desce junto no
  // balde "unknown" — o das fontes BR, que não publicam resolução no título.
  // O que segura o BR aí é a reserva (BR_RESERVED_SLOTS), que atravessa a cota
  // por qualidade e NÃO a consome; o corte alcança só o BR excedente à reserva.
  qualityLimits: {
    '2160p': num(process.env.MAX_STREAMS_2160P, 2),
    '1080p': num(process.env.MAX_STREAMS_1080P, 2),
    '720p': num(process.env.MAX_STREAMS_720P, 2),
    '480p': num(process.env.MAX_STREAMS_480P, 2),
    SD: num(process.env.MAX_STREAMS_SD, 2),
    unknown: num(process.env.MAX_STREAMS_UNKNOWN, 2),
  },
  // Teto de streams por indexador no resultado final (0 = sem limite). Impede
  // que uma fonte com muitos resultados ocupe quase todas as vagas. As vagas
  // reservadas BR não contam para esta cota.
  maxPerIndexer: num(process.env.MAX_STREAMS_PER_INDEXER, 0),
  // Quantos candidatos considerar antes do filtro do debrid.
  candidatePoolFactor: num(process.env.CANDIDATE_POOL_FACTOR, 4),
  // Vagas garantidas para fontes BR dubladas no resultado final. "Garantidas"
  // ao pé da letra: elas atravessam a cota por qualidade E o teto por indexador,
  // e não consomem a cota -- as globais ficam com o balde inteiro delas. Só o
  // MAX_RESULTS as corta.
  brReservedSlots: num(process.env.BR_RESERVED_SLOTS, 6),
  // Reserva BR POR FAIXA de qualidade: com a reserva global, 1080p BR
  // abundante tomava todas as vagas e a faixa 4K/720p ficava sem BR mesmo
  // quando existia fonte. Garante até N BR (dublado primeiro) por balde de
  // qualidade antes de a cota da faixa ser preenchida por globais.
  // 0 restaura o comportamento de reserva única global.
  brReservedPerQuality: num(process.env.BR_RESERVED_PER_QUALITY, 1),
  // Se o orçamento normal terminou só com globais, espera um pouco pela
  // primeira fonte BR. Algumas UIs não repetem a resposta parcial, então o
  // passe tardio sozinho não torna o dublado visível na lista já aberta.
  brPartialGrace: num(process.env.BR_PARTIAL_GRACE_MS, 1500),
});

// Orçamento de tempo da busca — o invariante 1 é sagrado: o cliente Stremio
// aborta em 10s e toda a cadeia deriva destes prazos.
export const budgets = () => ({
  // Menor que o limite de 10s do cliente Stremio.
  searchTimeout: num(process.env.SEARCH_TIMEOUT_MS, 8000),
  // 10s é o teto dos DOIS clientes: o Stremio aborta a requisição de stream
  // nesse prazo e o Power Movie declara o mesmo (kStreamReceiveTimeoutSeconds).
  // 9200 usa a folga que sobrava e ainda deixa 800ms para rede e parse —
  // passar de ~9500 troca "lista parcial" por "erro de timeout", que é pior.
  replyDeadline: num(process.env.REPLY_DEADLINE_MS, 9200),
  // O app Power Movie passou a esperar 17s (2026-10-04): com o prazo do
  // Stremio a 1ª busca saía parcial e o usuário precisava abrir de novo. Só
  // o cliente cujo User-Agent casa `APP_CLIENT_UA` (o app é Dart) ganha este
  // prazo; 2s de folga até os 17s para rede e parse. 0 desliga.
  appReplyDeadline: num(process.env.APP_REPLY_DEADLINE_MS, 15000),
  appClientUa: String(process.env.APP_CLIENT_UA || '^Dart/'),
  // Fatia do deadline reservada pra checagem no debrid depois da coleta. O
  // 2800 antigo era dimensionado pela AllDebrid (270-290ms medidos) — mas quem
  // manda no prazo é o serviço mais lento da casa: Premiumize medido em
  // 1,9-4,7s no passo de resposta (mediana ~3,2s), e 2800 perdia a corrida na
  // maioria das buscas, degradando a lista inteira para known:false (sem ⚡
  // nenhum). 4500 cobre a mediana com folga e chega perto do pior caso; os
  // outliers de 6,5-7,5s ficam para o passe tardio, que re-checa sem teto
  // curto e regrava o cache. O custo é direto: a coleta cai de 6400 para
  // 4700ms, e fonte BR lenta passa a cair mais no passe tardio — que já é o
  // caminho dela (orçamento próprio de 20s). NÃO compense subindo o
  // REPLY_DEADLINE: o cliente Stremio aborta perto de 10s.
  debridReserve: num(process.env.DEBRID_RESERVE_MS, 4500),
  // Piso que a graça BR nunca invade: o que a checagem de cache precisa ter
  // sobrado, aconteça o que acontecer. Era literal (2000) dentro do cálculo da
  // graça, e por isso baixar a reserva encolhia a janela BR em vez de ampliá-la.
  debridCheckFloor: num(process.env.DEBRID_CHECK_FLOOR_MS, 1500),
});

export const search = () => ({
  // Episódio datado pelo Cinemeta a mais que isto no futuro: pack da
  // temporada publicado antes dele não pode contê-lo e sai da lista (só fica
  // release que nomeia o episódio). A margem cobre fuso e a estreia no
  // streaming antes da TV. 0 desliga a trava.
  unairedMarginMs: num(process.env.SEARCH_UNAIRED_MARGIN_MS, 24 * 3600 * 1000),
  // Release global que já existia (PublishDate do Jackett ou first_seen do
  // acervo) mais que isto ANTES da estreia do episódio não o contém: pack é
  // antigo, e a que nomeia o episódio é falsa. 0 desliga.
  preAirReleaseMarginMs: num(process.env.SEARCH_PREAIR_RELEASE_MARGIN_MS, 48 * 3600 * 1000),
  // Resposta do índice/acervo sem NENHUM stream tocável (tudo fora do cache
  // com cachedOnly): se ainda sobra pelo menos isto do prazo, a coleta ao vivo
  // roda na hora em vez de ir para o tail. 0 desliga.
  indexRescueMinMs: num(process.env.SEARCH_INDEX_RESCUE_MIN_MS, 2500),
  // Com debrid que checa cache e "só em cache" ligado, o mínimo de seeders não
  // corta antes da checagem: release pronta toca sem swarm. false desliga.
  // Filme antes do 1º lançamento doméstico no TMDB (digital/físico/TV): release
  // WEB/BluRay/HDTV/DVD não é ele (The Odyssey: as WEB-DL eram outro filme).
  // A margem cobre vazamento de véspera; TTL curto porque a data muda.
  preHomeReleaseCut: String(process.env.SEARCH_PRE_HOME_RELEASE_CUT || 'true') === 'true',
  preHomeReleaseMarginMs: num(process.env.SEARCH_PRE_HOME_RELEASE_MARGIN_MS, 48 * 3600 * 1000),
  preHomeReleaseTtl: num(process.env.SEARCH_PRE_HOME_RELEASE_TTL, 86400),
  cachedOnlyIgnoresSeeds: String(process.env.SEARCH_CACHED_ONLY_IGNORES_SEEDS || 'true') === 'true',
  // Suporte a packs multiobra BR, NATIVO por padrão (default true). O addon
  // descobre a coleção pelo `belongs_to_collection` do TMDB, emite a query de
  // franquia no caminho BR e admite o pack de coleção; o pack nunca vai P2P
  // inteiro e não entra no índice público. `BR_MULTIWORK_PACKS=false` é o
  // kill-switch explícito: desligado, todo o caminho é no-op e o comportamento
  // é o anterior.
  multiWorkPacks: String(process.env.BR_MULTIWORK_PACKS || 'true') === 'true',
  // Sem uma fonte tocável, explica ao cliente por que a lista não ficou vazia.
  noticeStream: String(process.env.SEARCH_NOTICE_STREAM || 'true') === 'true',
  // Ledger observacional do pipeline de busca (P5): cada corte fica registrado
  // na entrada `streams` do cache e o /stream-trace.json lê o rastro offline.
  // Zero efeito no comportamento — desligar aqui custa o diagnóstico E cega a
  // LEITURA de traces históricos (serializeTrace devolve null também na rota;
  // entradas antigas só voltam a ser explicáveis com o knob ligado de novo).
  // Os valores "0" e "false" desligam (a gravação fica com trace:null).
  streamTrace: !['0', 'false'].includes(String(process.env.STREAM_TRACE || 'true').trim().toLowerCase()),
  // P5 recompute offline: entrada sem trace é explicada pela matéria-prima
  // local (idx/raw/inventário) com peeks quiet — nunca rede, nunca reescreve.
  // Desligar só faz o endpoint responder entrada-sem-trace sem recompute.
  streamTraceRecompute: !['0', 'false'].includes(String(process.env.STREAM_TRACE_RECOMPUTE || 'true').trim().toLowerCase()),
  // P5 live — CSV de serviços que PODEM responder à checagem ao vivo. Default
  // VAZIO = desligado. O live-chck rejeita alldebrid/debridlink SEMPRE por
  // construção (AllDebrid: checar É upload; Debrid-Link: sem cacheCheck).
  streamTraceLive: String(process.env.STREAM_TRACE_LIVE || '').split(',').map((s) => s.trim()).filter(Boolean),
  streamTraceLiveTimeoutMs: num(process.env.STREAM_TRACE_LIVE_TIMEOUT_MS, 1500),
  streamTraceLiveMaxHashes: Math.max(1, Math.min(300, num(process.env.STREAM_TRACE_LIVE_MAX_HASHES, 100))),
  // Corte da cauda (ano/STOP_AT) na medição de precisão de título. Default true.
  // TITLE_PRECISION_TAIL_CUT=false restaura o cálculo sobre o título inteiro
  // e o piso de filme em 0.65.
  titlePrecisionTailCut: String(process.env.TITLE_PRECISION_TAIL_CUT || 'true') !== 'false',
});
