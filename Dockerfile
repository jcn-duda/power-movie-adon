# Container único: addon + Jackett + FlareSolverr + Caddy na mesma imagem.
# Cada stage só empresta o binário/app; o runtime é um alpine só.
#
# A base é node:22-alpine (alpine 3.24) de propósito: é o MESMO musl da imagem
# linuxserver/jackett, então o .NET self-contained do Jackett (libcoreclr.so
# embutida) roda sem risco de incompatibilidade de libc.

FROM caddy:2-alpine AS caddy

# Pin deliberado: v0.25.112-ls60 (build 2026-12-08; antes v0.24.3073-ls38, de
# 2026-11-16). O auto-update fica desligado em runtime (--NoUpdates no entrypoint),
# então subir de versão é trocar este digest e rebuildar — nunca deixar o
# `latest` mudar o deploy sozinho. Depois do rebuild confira no log que as
# definitions BR ainda carregam: "Loaded N Cardigann indexers" e os ids na lista
# (bludv-cardigann, comandotorrents, nerdfilmes, torrentdosfilmesv2, vacatorrent,
# redetorrent-cardigann, apachetorrent-cardigann, hdrtorrent-cardigann,
# torrentgalaxy-cardigann).
FROM lscr.io/linuxserver/jackett@sha256:ee7c9a3391a395673b2c743b5799df5652a3f2f63d709933248138634e38cafd AS jackett

# Atualize o digest deliberadamente; nunca deixe uma mudança em `latest` alterar
# o deploy sem revisão, como já fazemos com o Jackett acima. Pin: v3.5.2
# (2026-09-12; antes v3.5.0).
FROM ghcr.io/flaresolverr/flaresolverr@sha256:c80ae007ce2ccdcd217a12426e4f039ef763ff90738c808d38810c3e59323767 AS flaresolverr

# --- Núcleo Rust (ponte napi): compila o adom-napi como .node para o musl do
# runtime. Mesma toolchain do rust/rust-toolchain.toml (1.92.0 = Unicode 17, a
# paridade do toLowerCase com o Node depende disso). O rust-toolchain.toml não
# é copiado de propósito: os componentes clippy/rustfmt dele fariam o rustup
# baixar coisa que o build não usa. Em musl o Rust linka estático por padrão e
# recusa cdylib — o `-crt-static` é o que deixa sair a biblioteca dinâmica.
# Só é CARREGADO com RUST_CORE=shadow|on; sem isso a imagem ignora o arquivo.
FROM rust:1.92.0-alpine AS rustcore
RUN apk add --no-cache musl-dev
WORKDIR /rust
# O default 1 é o da VPS; a máquina local sobe os jobs pelo override do compose.
ARG CARGO_JOBS=1
ENV CARGO_BUILD_JOBS=$CARGO_JOBS
# Os defaults repetem o perfil release do cargo; só o override local os muda.
ARG CARGO_RELEASE_INCREMENTAL=false
ARG CARGO_RELEASE_CODEGEN_UNITS=16
ENV CARGO_PROFILE_RELEASE_INCREMENTAL=$CARGO_RELEASE_INCREMENTAL
ENV CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$CARGO_RELEASE_CODEGEN_UNITS
COPY rust/Cargo.toml rust/Cargo.lock ./
COPY rust/crates ./crates
ENV RUSTFLAGS="-C target-feature=-crt-static"
# Os cache mounts guardam dependências e artefatos entre builds: o COPY acima
# invalida a camada a cada .rs alterado, e sem eles tudo recompilaria do zero.
# O touch é obrigatório: o BuildKit reaproveita a camada do COPY com as datas
# antigas e, com o target num mount, o cargo tomaria fonte diferente por
# atualizada e entregaria o binário de outra versão. Um RUN só para o touch
# valer uma vez, sem cada cargo refazer os crates do workspace.
RUN --mount=type=cache,id=adom-cargo-registry,target=/usr/local/cargo/registry,sharing=locked     --mount=type=cache,id=adom-cargo-target,target=/rust/target,sharing=locked     find crates -type f -exec touch {} +  && cargo build --locked --release -p adom-napi  && cp target/release/libadom_napi.so /adom_napi.node  && cargo build --locked --release --bin adom-sidecar  && cp target/release/adom-sidecar /adom-sidecar  && cargo build --locked --release --bin adom-resolvers  && cp target/release/adom-resolvers /adom-resolvers  && cargo build --locked --release --bin adom-server  && cp target/release/adom-server /adom-server

# --- Build: compila .ts → .js em dist/ e copia assets estáticos.
FROM node:22-alpine AS builder
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY tsconfig.json ./
# O cliente tem os próprios tsconfigs: o `npm run build` do builder emite o
# browser (dist/src/public/client) e o Node para testes (dist/src/client).
COPY tsconfig.client.json ./
COPY tsconfig.client.test.json ./
COPY src ./src
COPY types ./types
COPY scripts ./scripts
# `test/` fica de fora de propósito: está no .dockerignore e a imagem de runtime
# não roda a suíte. O `include` do tsconfig cobre test/**, mas glob que não casa
# nada é no-op para o tsc — o build sai com dist/src, dist/scripts e os assets.
RUN npm run build

# --- Runtime.
FROM node:22-alpine

WORKDIR /app
ENV NODE_ENV=production
ENV HOST=0.0.0.0
ENV PORT=7000

# bash: o supervisor usa `wait -n`, que o busybox ash não tem (o awk dos
# prefixos de log é o do próprio busybox, já na base).
# icu-libs/icu-data-full/libstdc++/zlib: runtime .NET self-contained do Jackett.
# python3/py3-pip: FlareSolverr (deps puras-python instaladas abaixo).
# chromium/chromium-chromedriver: desafios Cloudflare (musl, não o binário glibc da imagem oficial).
# xvfb: o FlareSolverr roda o Chrome head-FULL num display virtual, igual à imagem oficial.
# tzdata: honra o TZ do compose.
RUN apk add --no-cache bash tzdata icu-libs icu-data-full libstdc++ zlib \
      python3 py3-pip chromium chromium-chromedriver xvfb

# --- Caddy: binário estático, nada mais a copiar.
COPY --from=caddy /usr/bin/caddy /usr/local/bin/caddy

# --- Jackett: deploy self-contained + definitions Cardigann BR.
# As definitions vêm da imagem (não monte /config em cima delas): o volume
# /config carrega só o estado (ServerConfig.json, Indexers/).
COPY --from=jackett /app/Jackett /app/Jackett
# Sobrescreve só a definição: os headers evitam o 403 sem migrar o card no volume.
COPY jackett-bludv/therarbg.yml /app/Jackett/Definitions/therarbg.yml
COPY jackett-bludv/bludv-cardigann.yml /app/Jackett/Definitions/bludv-cardigann.yml
COPY jackett-bludv/comandotorrents.yml /app/Jackett/Definitions/comandotorrents.yml
COPY jackett-bludv/nerdfilmes.yml /app/Jackett/Definitions/nerdfilmes.yml
COPY jackett-bludv/torrentdosfilmesv2.yml /app/Jackett/Definitions/torrentdosfilmesv2.yml
COPY jackett-bludv/vacatorrent.yml /app/Jackett/Definitions/vacatorrent.yml
COPY jackett-bludv/redetorrent-cardigann.yml /app/Jackett/Definitions/redetorrent-cardigann.yml
COPY jackett-bludv/apachetorrent-cardigann.yml /app/Jackett/Definitions/apachetorrent-cardigann.yml
COPY jackett-bludv/hdrtorrent-cardigann.yml /app/Jackett/Definitions/hdrtorrent-cardigann.yml
# TorrentGalaxy global: o cliente HTTP C# do Jackett cai no desafio do
# Cloudflare (200 com 0 itens), então a busca passa pelo resolver local
# (porta 8708) — mesmo padrão das outras definições Cardigann locais.
COPY jackett-bludv/torrentgalaxy-cardigann.yml /app/Jackett/Definitions/torrentgalaxy-cardigann.yml
# KickAss (global): o `links[0]` upstream é `kickass.ws`, que virou parking
# page da Namecheap — 200 com zero itens, sem erro. O override local tira o
# link de `links` E o põe em `legacylinks`, que é o que faz o Jackett resetar o
# `sitelink` já gravado em /config (sem isso o override não age em instalação
# existente). Medido em 2026-12-09: 0 → 85 releases em `matrix`.
COPY jackett-bludv/kickasstorrents-ws.yml /app/Jackett/Definitions/kickasstorrents-ws.yml

# --- FlareSolverr: scripts são puro python; o chromedriver glibc da imagem
# oficial NÃO roda em alpine. O código checa exatamente /app/chromedriver,
# então o binário musl do apk assume esse caminho.
COPY --from=flaresolverr /app /app/flaresolverr
RUN cp /usr/bin/chromedriver /app/chromedriver \
 && python3 -m pip install --break-system-packages --no-cache-dir \
      -r /app/flaresolverr/requirements.txt

# --- Addon compilado. Os resolvedores (8700-8708, chamados pelo Jackett) são
# o binário Rust adom-resolvers, copiado abaixo; não há mais resolver em TS.
COPY package.json package-lock.json ./
# O FlareSolverr procura package.json no diretório PAI (/app/package.json),
# que é o do addon — escrito no Windows com BOM. Python 3.14+ rejeita BOM
# no json.loads.
RUN python3 -c "p='/app/package.json';b=open(p,'rb').read();open(p,'wb').write(b[3:]if b[:3]==b'\xef\xbb\xbf'else b)"
# Usa as mesmas versões verificadas no builder e no CI.
RUN npm ci --omit=dev

# Saída do tsc: dist/src/, dist/scripts/ e dist/src/public/ (assets). Sem
# dist/test: a suíte não vai para a imagem (ver o builder).
COPY --from=builder /app/dist ./dist
# Ponte Rust: caminho default do src/utils/rust-core.ts (dist/rust/).
COPY --from=rustcore /adom_napi.node ./dist/rust/adom_napi.node
# Sidecar do raspador Rust (C4): loop de crawl em binário estático musl.
COPY --from=rustcore /adom-sidecar ./dist/rust/adom-sidecar
# Resolvers BR em Rust (BR_RESOLVER_RUST): binário que assume as portas dos sites delegados.
COPY --from=rustcore /adom-resolvers ./dist/rust/adom-resolvers
COPY --from=rustcore /adom-server ./dist/rust/adom-server

COPY scripts/entrypoint.sh /app/entrypoint.sh
RUN chmod +x /app/entrypoint.sh

# 7000 (addon/LAN), 80/443 (Caddy). Jackett e FlareSolverr ficam em loopback,
# expostos só se o compose publicar 127.0.0.1:9117/8191.
EXPOSE 7000 80 443

# Os QUATRO serviços da stack: addon, Jackett, FlareSolverr e Caddy. A API
# administrativa do Caddy fica só no loopback e confirma processo + config sem
# acoplar o healthcheck ao desafio ACME/DNS do site público. 302 do Jackett
# (login) conta como vivo.
#
#  - a sonda do Caddy vai com `Origin` explícito: a API admin faz origin check
#    e o fetch do Node não manda o header, então sem ele a resposta é
#    403 ("client is not allowed to access from origin ''") e o container
#    inteiro cairia em unhealthy com os quatro processos vivos.
#
# Escopo, pra não confiar demais nisto:
#  - o HEALTHCHECK sozinho NÃO reinicia nada aqui. `restart: unless-stopped`
#    reage à saída do container, não ao status unhealthy (só o Swarm reage a
#    ele). Quem age é o `wait -n` do entrypoint, que derruba tudo quando um
#    processo morre. Isto é sinal para `docker ps`/log, não recuperação.
#  - o GET / do FlareSolverr responde do próprio processo, sem abrir o
#    Chromium: pega processo morto ou porta fechada, NÃO pega Chromium travado
#    no meio de um desafio. Cobrir isso exigiria um request.get real a cada
#    30s — caro e falso-positivo fácil.
HEALTHCHECK --interval=30s --timeout=5s --start-period=45s --retries=3 \
  CMD node -e "Promise.all([...['http://127.0.0.1:7000/manifest.json','http://127.0.0.1:9117/','http://127.0.0.1:8191/'].map(u=>fetch(u,{redirect:'manual'})),fetch('http://127.0.0.1:2019/config/',{redirect:'manual',headers:{Origin:'http://127.0.0.1:2019'}})]).then(rs=>{for(const r of rs)if(!(r.ok||r.status<400))process.exit(1)}).catch(()=>process.exit(1))"

CMD ["/app/entrypoint.sh"]
