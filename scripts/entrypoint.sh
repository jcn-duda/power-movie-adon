#!/bin/bash
# Supervisor do container único: sobe Caddy, Jackett, FlareSolverr e o addon e
# mata o container quando QUALQUER um deles sair — o `restart: unless-stopped`
# do compose recria a stack inteira. Sem isso um crash silencioso (ex.: OOM do
# Chromium) deixaria metade da stack morta com o container "up".
#
# Precisa de bash: o busybox ash (sh padrão do alpine) não tem `wait -n`, trap
# de TERM com array de PIDs nem substituição de processo.
#
# Cada serviço escreve em `> >(awk ...)` e NÃO num pipe `| awk`. A diferença é
# o `$!`: num pipeline ele é o PID do awk, então o `kill` do shutdown mataria o
# formatador de log e deixaria Jackett e addon vivos — o encerramento pareceria
# funcionar sem encerrar nada. Com substituição de processo o `$!` é o serviço,
# e o código que o `wait -n` devolve é o dele, direto (medido: serviço saindo
# com 3 derruba o container com 3).
set -uo pipefail

# Core dump DESLIGADO para todos os subprocessos.
#
# O host tem `kernel.core_pattern=core` (arquivo, não pipe), o cwd do supervisor
# é /app e o Chromium do FlareSolverr crasha de tempos em tempos — cada crash
# despejava ~700 MB de `core.<pid>` na camada de escrita do container. Em
# 2026-09-16 isso encheu os 38 GB do disco da VPS com 364 cores: o `git fetch`
# do deploy automático passou a falhar por falta de espaço e a producao ficou
# 24h congelada num commit velho, sem nem conseguir logar o erro (o log também
# não tinha onde ser escrito).
#
# O que mascarava isso era o proprio deploy: `docker compose up -d --build`
# recria o container e joga fora a camada de escrita, entao os cores sumiam a
# cada push. Bastou passar um dia sem deploy para o disco estourar — e a partir
# dai o problema se sustentava sozinho.
#
# `ulimit -c 0` nao esconde crash nenhum: o FlareSolverr continua logando a
# falha e o supervisor continua derrubando o container se um serviço morrer. Só
# impede que a autopsia de 700 MB vire um problema de infraestrutura.
ulimit -c 0 2>/dev/null || true

# Knobs da supervisão do adom-resolvers (laço abaixo).
#
# Ficam AQUI e não em src/config.ts + .env.example porque são do entrypoint, não
# do operador: o binário Rust não lê config.ts (é outro processo, e a policy de
# restart é decisão do supervisor, não do resolvido). O interruptor que o
# operador controla já existe e é um só — BR_RESOLVER_RUST preenchido liga a
# supervisão; vazio desliga tudo (caminho TS intacto).
RESOLVERS_MAX_RESTARTS=5   # mortes seguidas toleradas; a 5ª derruba o container
RESOLVERS_BACKOFF_START=2  # segundos até o 1º reinício (dobra a cada morte)
RESOLVERS_BACKOFF_MAX=60   # teto do backoff: 2→4→8→16→32→60…

pids=()
SIDECAR_PID=""
RESOLVERS_SUPERVISOR_PID=""
GATEWAY_SUPERVISOR_PID=""
shutdown() {
  echo "[entrypoint] sinal recebido; encerrando subprocessos" >&2
  # Sidecar do raspador (se ativo): mata sem esperar, ele não está no wait -n
  [ -n "$SIDECAR_PID" ] && kill -TERM "$SIDECAR_PID" 2>/dev/null || true
  # Supervisor dos resolvers e do gateway: o trap do laço repassa o TERM ao
  # filho em andamento (variável do laço só é visível lá dentro — daqui não dá
  # para matar o binário direto). A saída deste shell derruba o container, e o
  # Docker ceifa o que sobrou.
  [ -n "$RESOLVERS_SUPERVISOR_PID" ] && kill -TERM "$RESOLVERS_SUPERVISOR_PID" 2>/dev/null || true
  [ -n "$GATEWAY_SUPERVISOR_PID" ] && kill -TERM "$GATEWAY_SUPERVISOR_PID" 2>/dev/null || true
  kill -TERM "${pids[@]}" 2>/dev/null || true
  wait "${pids[@]}" 2>/dev/null || true
  exit 0
}
trap shutdown TERM INT

mkdir -p /run/jackett-temp /caddy/data /caddy/config

# Prefixa stdout+stderr de cada processo pra manter a convenção de logs por
# subsistema ([jackett], [addon]…) mesmo com tudo misturado no mesmo stdout.
run() {
  local tag="$1"; shift
  "$@" > >(awk -v t="$tag" '{ print t " " $0; fflush() }') 2>&1 &
  pids+=("$!")
}

# Registro idempotente do Cardigann Apache no volume do Jackett.
#
# O volume /config nasce com o `apachetorrent.json` STOCK (indexer C# aposentado)
# e sem o card local `apachetorrent-cardigann.json` — o id plural que a definição
# embutida na imagem usa. Sem o card o catálogo do Jackett não expõe o id e a
# definição fica órfã; rebuild do container NÃO corrige, porque o estado mora no
# volume, não na imagem. O bootstrap roda ANTES de subir os processos: cria o
# card UMA vez (nunca sobrescreve config do operador), estaciona o resíduo stock
# num diretório irmão e é no-op no segundo boot.
#
# JACKETT_INDEXERS_DIR existe só para teste de contrato; o default é o caminho
# real do volume e NÃO é um knob público do addon.
JACKETT_INDEXERS_DIR="${JACKETT_INDEXERS_DIR:-/config/Jackett/Indexers}"

# Molde de card do Jackett (mesmo shape de redetorrent-cardigann.json), escrito
# no caminho recebido. Único lugar com o JSON: o sitelink é o que varia entre
# os cards, e duplicar o molde faria as cópias divergirem na próxima mudança.
write_indexer_card() {
  local path="$1" sitelink="$2"
  cat > "$path" <<JSON
[
  {
    "id": "sitelink",
    "type": "inputstring",
    "name": "Site Link",
    "value": "${sitelink}"
  },
  {
    "id": "cookieheader",
    "type": "hiddendata",
    "name": "CookieHeader",
    "value": ""
  },
  {
    "id": "lasterror",
    "type": "hiddendata",
    "name": "LastError",
    "value": null
  },
  {
    "id": "tags",
    "type": "inputtags",
    "name": "Tags",
    "value": ""
  }
]
JSON
}

bootstrap_jackett_indexers() {
  local dir="${JACKETT_INDEXERS_DIR%/}"
  local disabled="${dir}-disabled"
  local card="$dir/apachetorrent-cardigann.json"
  local stock="$dir/apachetorrent.json"

  mkdir -p "$dir" "$disabled" 2>/dev/null || true

  # Card ausente: grava no mesmo molde de redetorrent-cardigann.json. O temp
  # nasce no MESMO diretório para o `mv` ser atômico (o Jackett nunca lê um
  # arquivo meio escrito) e é descartado se o move falhar.
  if [ ! -e "$card" ]; then
    local tmp="$card.tmp.$$"
    if write_indexer_card "$tmp" 'https://apachetorrents.com/' && mv "$tmp" "$card" 2>/dev/null; then
      chown node:node "$card" 2>/dev/null || true
      echo "[entrypoint] indexer Cardigann apachetorrent-cardigann registrado"
    else
      rm -f "$tmp" 2>/dev/null || true
      echo "[entrypoint] aviso: falha ao instalar o card apachetorrent-cardigann; stock preservado" >&2
      return
    fi
  fi

  park_stock_indexer apachetorrent

  # HDR reativado: o resolver local (porta 8707) contorna a busca quebrada do
  # site raspando as páginas de listagem. O card ATIVO precisa do nome da
  # DEFINIÇÃO (`hdrtorrent-cardigann.json` — é o filename que vira o id no
  # Jackett), e o fluxo é o mesmo molde do Apache: reativa card estacionado do
  # id certo e cria se ausente, sem sobrescrever config do operador.
  #
  # Medido no Docker local (2026-09-19): o par `reactivate_parked_card hdrtorrent`
  # + `park_stock_indexer hdrtorrent` era ping-pong do MESMO arquivo (stock C#
  # `hdrtorrent.json`): reativava e reestacionava em seguida, e o catálogo do
  # Jackett ficava SEM o `hdrtorrent-cardigann` enquanto o addon o listava. O
  # stock C# segue estacionado; quem expõe o id novo é a definição da imagem.
  reactivate_parked_card hdrtorrent-cardigann
  local hdr_card="$dir/hdrtorrent-cardigann.json"
  if [ ! -e "$hdr_card" ]; then
    local hdr_tmp="$hdr_card.tmp.$$"
    if write_indexer_card "$hdr_tmp" 'https://hdrtorrents.net/' && mv "$hdr_tmp" "$hdr_card" 2>/dev/null; then
      chown node:node "$hdr_card" 2>/dev/null || true
      echo "[entrypoint] indexer Cardigann hdrtorrent-cardigann registrado"
    else
      rm -f "$hdr_tmp" 2>/dev/null || true
      echo "[entrypoint] aviso: falha ao instalar o card hdrtorrent-cardigann" >&2
    fi
  fi
  park_stock_indexer hdrtorrent

  # TorrentGalaxy (GLOBAL, não BR): o cliente HTTP C# do Jackett cai na página
  # de desafio do Cloudflare (medido no Docker local em 2026-10-24: HTTP 200
  # com ZERO itens). O parser stock é bom; o TRANSPORTE que não é. A correção
  # é o mesmo padrão dos sites BR: um resolver Rust local (porta 8708) busca o
  # site e o card Cardigann local aponta search.paths para ele.
  #
  # O card ATIVO precisa do nome da DEFINIÇÃO (`torrentgalaxy-cardigann.json` —
  # é o filename que vira o id no Jackett). Criado só se AUSENTE: um card
  # existente é config do operador e nunca é sobrescrito.
  local tg_card="$dir/torrentgalaxy-cardigann.json"
  if [ ! -e "$tg_card" ]; then
    local tg_tmp="$tg_card.tmp.$$"
    if write_indexer_card "$tg_tmp" 'http://127.0.0.1:8708/' && mv "$tg_tmp" "$tg_card" 2>/dev/null; then
      chown node:node "$tg_card" 2>/dev/null || true
      echo "[entrypoint] indexer Cardigann torrentgalaxy-cardigann registrado"
    else
      rm -f "$tg_tmp" 2>/dev/null || true
      echo "[entrypoint] aviso: falha ao instalar o card torrentgalaxy-cardigann" >&2
    fi
  fi
  # O stock C# sai do catálogo: ele responde (200) com a página de desafio, ou
  # seja, não devolve item nenhum e ainda consome o orçamento da busca.
  park_stock_indexer torrentgalaxyclone

  # wolfmax4k (C# nativo): quebrado (HTTP 400) e o site novo (wolftorrent.com)
  # exige Turnstile para o download — medido: não há magnet sem browser.
  # DECISÃO DO OPERADOR: estacionar o card, mas MANTER o id listado (continua
  # visível no painel e é religável). Por isso o id NÃO entra no mapa de
  # aposentados (RETIRED_INDEXERS em src/config/helpers.ts): lá o id seria
  # RENOMEADO, e o rename sumiria com o id que o operador quer manter.
  park_stock_indexer wolfmax4k

  # Chromium derrubando a aba: `rutor` e `kickasstorrents-ws` respondiam com
  # `tab crashed` no FlareSolverr e ZERO release — 28 crashes/hora medidos em
  # 2026-09-17, com o RuTor pendurando 100 SEGUNDOS por busca. O FlareSolverr
  # atende em fila serial, entao cada um desses atrasa todas as outras fontes.
  #
  # Tirar do JACKETT_INDEXERS do .env NAO basta: a lista efetiva de uma busca
  # vem do `ji` da config SELADA na URL de instalacao (collect-orchestrator lê
  # `opts().jackettIndexers`), entao quem ja instalou continua pedindo os dois.
  # Estacionar no Jackett corta na fonte, para qualquer instalacao.
  #
  # `kickasstorrents-to` fica FORA desta lista de proposito: foi revalidado e
  # esta entregando (commit d218548).
  park_stock_indexer rutor

  # magnetdownload morto (medido em 2026-12-17): Torznab ao vivo 0 itens em
  # 25 s; 28 falhas BadGateway/GatewayTimeout + 37 downloads com falha de rede
  # em 24 h. Estacionar no Jackett corta na fonte para qualquer instalação.
  park_stock_indexer magnetdownload

  # 1337x: já estava index-only, mas em 2026-12-19 o FlareSolverr não resolveu
  # o desafio (timeout após 55 s; a consulta Jackett zerou em ~57 s). O mesmo
  # timeout já aparecia no log do gateway. Estacionar tira o custo da fila do
  # colhedor; o id segue em JACKETT_INDEX_ONLY_INDEXERS para que reativar o
  # card não o traga para o /stream.
  park_stock_indexer 1337x

  # `kickasstorrents-ws` VOLTOU (Jackett v0.24.2903, medido em 2026-10-24: 84
  # releases, 13 s com o Flare frio e 1 s com a sessao quente). Continua
  # passando pelo FlareSolverr, entao entra como INDEX-ONLY
  # (JACKETT_INDEX_ONLY_INDEXERS): alimenta o indice pelo colhedor, com prazo
  # proprio, e nunca disputa a fila serial do Flare dentro do /stream. O card
  # estacionado e devolvido ao diretorio ativo (instalacao nova nao tem card).
  reactivate_parked_card kickasstorrents-ws
}

# Estaciona `<id>.json` do diretório ativo no irmão `-disabled` (senão o
# catálogo carrega um id aposentado), com nome estável e reversível. Nunca
# apaga em silêncio conteúdo divergente: só remove o ativo quando é idêntico a
# um backup já existente.
park_stock_indexer() {
  local id="$1"
  local dir="${JACKETT_INDEXERS_DIR%/}"
  local disabled="${dir}-disabled"
  local stock="$dir/$id.json"
  local backup="$disabled/$id.json"

  [ -e "$stock" ] || return 0

  if [ ! -e "$backup" ]; then
    if mv "$stock" "$backup" 2>/dev/null; then
      echo "[entrypoint] indexer stock $id estacionado em ${disabled}"
    else
      echo "[entrypoint] aviso: não foi possível estacionar o stock $id" >&2
    fi
  elif cmp -s "$stock" "$backup"; then
    rm -f "$stock" 2>/dev/null || true
    echo "[entrypoint] resíduo stock $id idêntico ao backup removido"
  elif [ ! -e "$backup.legacy" ]; then
    if mv "$stock" "$backup.legacy" 2>/dev/null; then
      echo "[entrypoint] variação stock $id estacionada em .legacy"
    else
      echo "[entrypoint] aviso: não foi possível estacionar a variação stock $id" >&2
    fi
  elif cmp -s "$stock" "$backup.legacy"; then
    rm -f "$stock" 2>/dev/null || true
    echo "[entrypoint] resíduo stock $id idêntico ao .legacy removido"
  else
    echo "[entrypoint] aviso: stock $id divergente preservado no diretório ativo" >&2
  fi
}

# Reativa um card estacionado: move `<id>.json` do diretório `-disabled` de
# volta para o ativo. Se o card já está no diretório ativo, é no-op. Se o
# operador editou o card estacionado, a edição é preservada (o mv não
# sobrescreve).
reactivate_parked_card() {
  local id="$1"
  local dir="${JACKETT_INDEXERS_DIR%/}"
  local disabled="${dir}-disabled"
  local card="$dir/$id.json"
  local parked="$disabled/$id.json"

  [ -e "$parked" ] || return 0
  [ -e "$card" ] && return 0
  if mv "$parked" "$card" 2>/dev/null; then
    echo "[entrypoint] card $id reativado de ${disabled}"
  else
    echo "[entrypoint] aviso: falha ao reativar o card $id" >&2
  fi
}

# Semeia um card JÁ estacionado (diretório `-disabled`), pronto para religar.
# Só grava se ausente: um card estacionado que o operador editou é config dele.
# Não toca no diretório ativo — semear NUNCA liga o indexer.
seed_parked_card() {
  local id="$1" sitelink="$2"
  local disabled="${JACKETT_INDEXERS_DIR%/}-disabled"
  local card="$disabled/$id.json"

  [ -e "$card" ] && return 0
  local tmp="$card.tmp.$$"
  if write_indexer_card "$tmp" "$sitelink" && mv "$tmp" "$card" 2>/dev/null; then
    chown node:node "$card" 2>/dev/null || true
    echo "[entrypoint] card $id semeado estacionado em ${disabled} (nao ligado)"
  else
    rm -f "$tmp" 2>/dev/null || true
    echo "[entrypoint] aviso: falha ao semear o card estacionado $id" >&2
  fi
}

bootstrap_jackett_indexers

# ── Isolamento de ambiente dos filhos ────────────────────────
#
# O container herda o ambiente INTEIRO do `env_file: .env` do compose, e o
# supervisor repassa isso a todo filho. Herdar é o certo para quem USA o
# segredo (gateway, Node e o sidecar — ver a nota deles abaixo) e é o errado
# para quem só precisa de porta e caminho: JACKETT_TEST_TOKEN,
# STREAM_STORE_ADMIN_TOKEN e DEBRID_INTERNAL_TOKEN autorizam as rotas
# administrativas e o disparo das varreduras destrutivas, e não têm nada a ver
# com o Caddy, com o Jackett nem com o Chromium do FlareSolverr — que navega
# site de terceiro e é o pior lugar do container para carregar esse token (basta
# ler /proc/<pid>/environ de dentro dele).
#
# Cada `*_env()` abaixo monta uma ALLOWLIST fechada (`env -i` + pares
# explícitos) e termina em `exec`: o subshell da função é SUBSTITUÍDO pelo
# binário, então o `$!` do `run`/do laço de supervisão continua sendo o PID real
# do serviço (é dele que dependem o `wait -n` e o `kill` do shutdown).
#
# Allowlist e não blacklist, de propósito: segredo novo no `.env` não vaza para
# quem não foi listado. O preço é que knob novo de um destes três processos
# precisa entrar aqui — `scripts/check-env-isolation.sh` é a catraca: ela lê
# `/proc/<pid>/environ` de cada família e reprova nome fora da lista (e nome com
# cara de segredo).
#
# `set --` e não array: é POSIX e não depende de bash. Com `set -u` ligado,
# todo opcional usa `${VAR:-}`.
#
# NÃO isolados, com motivo:
#  - gateway (`adom-server`) e Node: leem os tokens nas rotas internas
#    (`store_admin.rs` aceita STREAM_STORE_ADMIN_TOKEN/DEBRID_INTERNAL_TOKEN/
#    JACKETT_TEST_TOKEN; o Node usa o mesmo token no header X-Indexer-Test-Token).
#  - sidecar (`adom-sidecar`): sem `JACKETT_TEST_TOKEN` ele RECUSA subir
#    (`adom_sidecar.rs`: "JACKETT_TEST_TOKEN vazio; o sidecar precisa de um token").
#    Ele é o único que precisa do token sem ser servidor HTTP público; a
#    alternativa seria passar um token próprio — mudança de contrato, fora deste
#    escopo.
#  - resolvers (`adom-resolvers`): não usam segredo nenhum, mas leem `<SITE>_URL`
#    e `<SITE>_URLS` por site (`main.rs`, 9 sites) e mais 4 knobs; uma allowlist
#    aqui perderia em SILÊNCIO um espelho do operador se o site mudasse de nome.
#    Fica com o ambiente herdado até existir um contrato de knob por site.
#
# A ordem é só pra legibilidade de log: o addon já tolera o Jackett demorar
# (busca degrada e o passe tardio recacheia quando tudo chega).

# Caddy: o Caddyfile interpola exatamente UM lugar — {$ADDON_DOMAIN:localhost}
# (domínio do ACME). Sem ele o Caddy cairia no default `localhost`, emitiria
# certificado interno e o site público subiria "verde" e sem HTTPS válido; por
# isso ele vai EXPLÍCITO aqui. Os XDG são o volume do certificado.
caddy_env() {
  set -- \
    PATH="${PATH:-/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin}" \
    HOME="${HOME:-/root}" \
    TZ="${TZ:-America/Sao_Paulo}" \
    ADDON_DOMAIN="${ADDON_DOMAIN:-localhost}" \
    XDG_CONFIG_HOME=/caddy/config \
    XDG_DATA_HOME=/caddy/data
  exec env -i "$@" caddy run --config /etc/caddy/Caddyfile --adapter caddyfile
}

# Jackett: token nenhum. A API key dele mora no ServerConfig.json do volume (o
# addon a manda na query) e `--NoUpdates` já desliga o auto-update. Do ambiente
# ele só precisa de estado (XDG no volume), temp fora do /config e do TZ.
jackett_env() {
  set -- \
    PATH="${PATH:-/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin}" \
    HOME="${HOME:-/root}" \
    TZ="${TZ:-America/Sao_Paulo}" \
    XDG_CONFIG_HOME=/config \
    XDG_DATA_HOME=/config \
    TMPDIR=/run/jackett-temp \
    AUTO_UPDATE="${AUTO_UPDATE:-false}"
  # Limite de descritores: o soft herdado é 1024 e o Jackett já usa ~340 ocioso.
  # Teste de carga de 2026-11-13 (50 conexões): "No file descriptors available"
  # no /run/jackett-temp, abort 134 e o container inteiro caiu. Sobe só o soft;
  # se o hard do host for menor que o pedido, fica no hard.
  local nofile="${JACKETT_NOFILE:-65536}"
  ulimit -Sn "$nofile" 2>/dev/null || ulimit -Sn "$(ulimit -Hn)" 2>/dev/null || true
  echo "[entrypoint] jackett: limite de descritores $(ulimit -Sn)"
  exec env -i "$@" /app/Jackett/jackett --NoUpdates
}

# FlareSolverr (python -> chromedriver -> Chromium): só knob do solver.
#
# PORT é fixo: o .env define PORT=7000 pro addon e o FlareSolverr também lê PORT
# do ambiente — sem o override ele tenta subir na porta do addon e morre em
# "Address in use".
#
# PATH é OBRIGATÓRIO, não higiene: o undetected_chromedriver acha o Chromium
# varrendo o PATH (`utils.py` -> find_chrome_executable) e o Xvfb do modo
# headless sobe pelo nome. HOME mantém `~` e o perfil como antes.
#
# Os opcionais só entram quando o operador setou: ausentes, vale o default do
# próprio FlareSolverr (HEADLESS=true, LOG_HTML=false, CAPTCHA_SOLVER=none…),
# que é o mesmo default de hoje. PROXY_PASSWORD é a única credencial que este
# processo pode carregar — é do browser, não do addon (ver o probe).
flaresolverr_env() {
  set -- \
    PATH="${PATH:-/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin}" \
    HOME="${HOME:-/root}" \
    TZ="${TZ:-America/Sao_Paulo}" \
    PORT=8191 \
    HOST="${HOST:-0.0.0.0}" \
    LOG_LEVEL="${LOG_LEVEL:-info}"
  [ -n "${LANG:-}" ] && set -- "$@" LANG="$LANG"
  [ -n "${LOG_HTML:-}" ] && set -- "$@" LOG_HTML="$LOG_HTML"
  [ -n "${LOG_FILE:-}" ] && set -- "$@" LOG_FILE="$LOG_FILE"
  [ -n "${HEADLESS:-}" ] && set -- "$@" HEADLESS="$HEADLESS"
  [ -n "${DISABLE_MEDIA:-}" ] && set -- "$@" DISABLE_MEDIA="$DISABLE_MEDIA"
  [ -n "${BROWSER_WAIT_TIMEOUT:-}" ] && set -- "$@" BROWSER_WAIT_TIMEOUT="$BROWSER_WAIT_TIMEOUT"
  [ -n "${PROXY_URL:-}" ] && set -- "$@" PROXY_URL="$PROXY_URL"
  [ -n "${PROXY_USERNAME:-}" ] && set -- "$@" PROXY_USERNAME="$PROXY_USERNAME"
  [ -n "${PROXY_PASSWORD:-}" ] && set -- "$@" PROXY_PASSWORD="$PROXY_PASSWORD"
  exec env -i "$@" python3 -u /app/flaresolverr/flaresolverr.py
}

run '[caddy]' caddy_env

run '[jackett]' jackett_env

run '[flaresolverr]' flaresolverr_env

# O gateway ocupa a 7000 e o Node nasce sempre na 7100. O sidecar fala com ele
# direto (o Caddy responde 403 em /internal no vhost público).
export CRAWL_NODE_URL=http://127.0.0.1:7100

# Sidecar do raspador Rust: dono dos nove sites (o loop TS saiu), sobe sempre.
# O `CRAWL_ENGINE=rust` é a trava do próprio binário (`adom_sidecar.rs`), não
# um knob de operação.
# Fora do wait -n: falha do crawl sinaliza unhealthy sem derrubar o addon.
echo "[entrypoint] iniciando sidecar adom-crawl"
CRAWL_ENGINE=rust /app/dist/rust/adom-sidecar &
SIDECAR_PID=$!
# O Alpine já traz wget. Limite a espera mesmo se o HTTP travar.
wait_sidecar() {
  local deadline=$((SECONDS + 10))
  while (( SECONDS < deadline )) && kill -0 "$SIDECAR_PID" 2>/dev/null; do
    if wget -q -T 1 -O /dev/null "http://127.0.0.1:${CRAWL_SIDECAR_PORT:-7077}/health"; then
      echo "[entrypoint] sidecar pronto"
      return 0
    fi
    sleep 0.2
  done
  echo "[entrypoint] sidecar indisponível no boot; continuando com crawl degradado" >&2
}
wait_sidecar

# Laço de supervisão do adom-resolvers — só rodado com BR_RESOLVER_RUST não vazio.
#
# O binário serve TODOS os sites delegados num processo único
# (rust/crates/adom-resolvers/src/main.rs: um tokio::spawn por entrada do CSV).
# Morto ele, as portas 8700-8708 somem, o healthcheck do Dockerfile NÃO cobre
# essas portas, e o `wait -n` não o enxerga: o container ficaria "saudável" com
# todos os indexers BR ausentes da busca — a falha silenciosa que o contrato dos
# outros quatro processos existe para evitar.
#
# Por que laço de restart e NÃO `wait -n` direto: a delegação é parcial por
# design (BR_RESOLVER_RUST aceita subconjunto dos 8 sites — um site experimental
# derrubaria a stack inteira, Chromium e ACME inclusos, a cada crash dele), e o
# binário sai com código 0 quando o CSV é inválido (main.rs: "nenhuma entrada
# válida") — no wait -n um typo no .env viraria crash-loop instantâneo do
# container, sem nenhuma chance de recuperação local. O laço cobre o crash
# transitório (OOM, panic de um site) sem reiniciar nada; o crash PERMANENTE
# degenera para o mesmo contrato dos outros quatro: esgotadas
# RESOLVERS_MAX_RESTARTS mortes seguidas, derruba o container e o
# `restart: unless-stopped` recria a stack (o contador zera no recriar — sem
# reset por uptime de propósito: 5 quedas ao longo de semanas já justificam um
# reinício limpo, e complicar a contabilidade para evitar isso escondia o
# problema em vez de mostrá-lo).
supervise_resolvers() {
  local tentativa=0 delay="$RESOLVERS_BACKOFF_START" code RESOLVERS_CHILD_PID=""
  # Mesmo motivo do run(): substituição de processo, não pipeline — o `$!` tem
  # que ser o PID do binário (o kill do shutdown e o wait deste laço dependem
  # dele; num pipeline seria o PID do awk).
  trap 'kill "$RESOLVERS_CHILD_PID" 2>/dev/null || true; exit 143' TERM INT
  while :; do
    /app/dist/rust/adom-resolvers > >(awk -v t='[resolvers]' '{ print t " " $0; fflush() }') 2>&1 &
    RESOLVERS_CHILD_PID=$!
    wait "$RESOLVERS_CHILD_PID"
    code=$?
    tentativa=$((tentativa + 1))
    if [ "$tentativa" -ge "$RESOLVERS_MAX_RESTARTS" ]; then
      echo "[resolvers] adom-resolvers caiu $tentativa vezes seguidas (código $code); sem mais reinícios — derrubando o container para o orquestrador recriar a stack" >&2
      # $$ no laço em segundo plano é o PID do shell PAI (não BASHPID): TERM no
      # entrypoint dispara o shutdown() — o mesmo caminho de um sinal do Docker,
      # com os quatro supervisionados encerrados em ordem.
      kill -TERM "$$" 2>/dev/null || true
      exit "$code"
    fi
    echo "[resolvers] adom-resolvers saiu com código $code; recriando em ${delay}s (morte $tentativa de $((RESOLVERS_MAX_RESTARTS - 1)))" >&2
    sleep "$delay"
    delay=$((delay * 2))
    [ "$delay" -gt "$RESOLVERS_BACKOFF_MAX" ] && delay="$RESOLVERS_BACKOFF_MAX"
  done
}

# Resolvers em Rust: os nove por padrão (o addon não tem mais resolvedor TS) —
# os oito sites BR mais o TorrentGalaxy global (porta 8708, mesmo binário e
# mesmo padrão de card Cardigann). `BR_RESOLVER_RUST` restringe a lista; sem o
# binário, os cards do Jackett ficam sem resposta.
export BR_RESOLVER_RUST="${BR_RESOLVER_RUST:-bludv,comandotorrents,nerdfilmes,torrentdosfilmes,vacatorrent,redetorrent,apachetorrent,hdrtorrents,torrentgalaxy}"
echo "[entrypoint] iniciando adom-resolvers supervisionado (BR_RESOLVER_RUST=${BR_RESOLVER_RUST})"
supervise_resolvers &
RESOLVERS_SUPERVISOR_PID=$!

# Mesmo laço dos resolvers: a 1ª queda do gateway não pode derrubar Caddy,
# Jackett e Flare. A 5ª morte seguidas mata o pai. Fora do wait -n de propósito.
supervise_gateway() {
  local tentativa=0 delay="$RESOLVERS_BACKOFF_START" code GATEWAY_CHILD_PID=""
  trap 'kill "$GATEWAY_CHILD_PID" 2>/dev/null || true; exit 143' TERM INT
  while :; do
    /app/dist/rust/adom-server > >(awk -v t='[gateway]' '{ print t " " $0; fflush() }') 2>&1 &
    GATEWAY_CHILD_PID=$!
    wait "$GATEWAY_CHILD_PID"
    code=$?
    tentativa=$((tentativa + 1))
    if [ "$tentativa" -ge "$RESOLVERS_MAX_RESTARTS" ]; then
      echo "[gateway] adom-server caiu $tentativa vezes seguidas (código $code); sem mais reinícios — derrubando o container" >&2
      kill -TERM "$$" 2>/dev/null || true
      exit "$code"
    fi
    echo "[gateway] adom-server saiu com código $code; recriando em ${delay}s (morte $tentativa de $((RESOLVERS_MAX_RESTARTS - 1)))" >&2
    sleep "$delay"
    delay=$((delay * 2))
    [ "$delay" -gt "$RESOLVERS_BACKOFF_MAX" ] && delay="$RESOLVERS_BACKOFF_MAX"
  done
}

# Saída do tsc, não o fonte: a imagem de runtime recebe só `dist/` (o COPY
# --from=builder do Dockerfile), então `src/addon.js` não existe lá dentro.
# O gateway é SEMPRE o caminho: o binário ocupa a 7000 (Caddy e healthcheck) e
# o Node nasce neste processo com PORT=7100. O PORT do container continua 7000,
# senão o FlareSolverr disputa a porta. Binário ausente é erro fatal.
if [ ! -x /app/dist/rust/adom-server ]; then
  echo "[gateway] binario ausente; a imagem precisa do adom-server" >&2
  exit 1
fi
echo "[entrypoint] iniciando adom-server supervisionado (gateway na 7000)"
supervise_gateway &
GATEWAY_SUPERVISOR_PID=$!
run '[addon]' env PORT=7100 node dist/src/addon.js

wait -n "${pids[@]}"
code=$?
echo "[entrypoint] um processo saiu com código $code; derrubando o container" >&2
exit "$code"
