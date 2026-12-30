//! Registro dos sites com suas configs de rede.
//!
//! São os 9 sites BR do raspador (8 cards do Jackett + o Mico) mais o
//! TorrentGalaxy, que é GLOBAL (en-US) e entra aqui só como PERFIL DE REDE:
//! o `adom-resolvers` tira daqui host, espelho, timeout e User-Agent (o
//! `profile.rs` do resolver lê este registry — nada é duplicado). O raspador
//! NÃO cobre o TGx: ele não tem parser nem trilha de descoberta, logo nunca
//! entra na fila do motor (`crawl_url` é a fila; a lista do registry não a
//! decide). Ver `tests.rs::torrentgalaxy_e_perfil_mas_nao_site_do_raspador`.
//!
//! A tabela é construída uma vez (via `OnceLock`) e consultada por `site_id`.
//! Os dados foram extraídos dos profiles TS equivalentes.

use std::sync::OnceLock;

use super::config::{SiteNetworkConfig, BASE_PROTECTOR_SUFFIXES, FLARE_SESSION_TTL_MS};

/// Constrói a lista de configs de todos os sites conhecidos.
fn build_site_table() -> Vec<SiteNetworkConfig> {
    vec![
        build_vacatorrent(),
        build_redetorrent(),
        build_bludv(),
        build_nerdfilmes(),
        build_comandotorrents(),
        build_torrentdosfilmes(),
        build_hdrtorrent(),
        build_apachetorrent(),
        build_torrentgalaxy(),
        build_mico(),
    ]
}

/// Tabela global de configs — inicializada uma vez, imutável depois.
static SITE_TABLE: OnceLock<Vec<SiteNetworkConfig>> = OnceLock::new();

/// Retorna a config de rede de um site pelo `site_id`.
pub fn site_network_config(site_id: &str) -> Option<&'static SiteNetworkConfig> {
    let table = SITE_TABLE.get_or_init(build_site_table);
    table.iter().find(|c| c.site_id == site_id)
}

/// Retorna as configs de todos os sites registrados.
pub fn all_site_configs() -> Vec<&'static SiteNetworkConfig> {
    let table = SITE_TABLE.get_or_init(build_site_table);
    table.iter().collect()
}

/// O site tem ritmo próprio (ex.: Mico)?
///
/// Roteamento single-owner: o dono de um site `own_pace` é a lane dedicada do
/// motor Rust (`motor::mico_lane`), com adaptador e ritmo próprios. O lote
/// paralelo o exclui em `store::ops::take_next_batch` (não divide vaga nem
/// teto agregado) e o `RoutedPageEngine` manda a página para a engine dele.
pub fn is_own_pace(site_id: &str) -> bool {
    site_network_config(site_id).is_some_and(|c| c.own_pace)
}

/// Lista de todos os `site_id` conhecidos — perfis de rede registrados, NÃO a
/// lista de sites do raspador: o TorrentGalaxy aparece aqui (perfil do
/// resolver) sem ser coberto pela raspagem.
pub fn all_site_ids() -> Vec<&'static str> {
    vec![
        "vacatorrent",
        "redetorrent-cardigann",
        "bludv-cardigann",
        "nerdfilmes",
        "comandotorrents",
        "torrentdosfilmesv2",
        "hdrtorrent-cardigann",
        "apachetorrent-cardigann",
        "torrentgalaxy-cardigann",
        "mico",
    ]
}

// ─── Helpers de construção ──────────────────────────────────────────────────

/// Protetores base + sufixos extras como `Vec<String>`.
fn protector_suffixes(extras: &[&str]) -> Vec<String> {
    BASE_PROTECTOR_SUFFIXES
        .iter()
        .chain(extras.iter())
        .map(|s| s.to_string())
        .collect()
}

/// Vec<String> a partir de slice de &str.
fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// ─── Builders por site ──────────────────────────────────────────────────────
//
// `candidate_hosts` espelha o `FALLBACK_SITE_SUFFIXES` de cada profile TS
// (`resolvers/profiles/*`). Domínio de site BR muda: ao trocar lá, troque aqui.

/// VacaTorrent: base + systemtech.space + mundgostoso.site; assert-only: t.co,
/// vacadb.org. O `mundgostoso.site` é um SALTO da cadeia do protetor (o botão
/// segue em systemtech.space): medido em 2026-10-24, sem ele todo `/resolve` do
/// Vaca dava `blocked_host` e o dublado sumia da lista.
fn build_vacatorrent() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "vacatorrent".into(),
        candidate_hosts: strings(&[
            "vaqueirofilmes.com",
            "vaqueirofilmes1.com",
            "vacatorrentmov.com",
        ]),
        // Fonte única dos hosts do protetor do Vaca (botão + saltos).
        protector_suffixes: protector_suffixes(
            crate::shared::protector_suffixes::VACA_EXTRA_PROTECTOR_SUFFIXES,
        ),
        assert_only_suffixes: strings(&["t.co", "vacadb.org"]),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: true,
        flare_session_ttl_ms: FLARE_SESSION_TTL_MS,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// RedeTorrent: magnet direto + token systemads (base64).
fn build_redetorrent() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "redetorrent-cardigann".into(),
        // `redetorrent.com` saiu (2026-12-13): responde 301 para
        // `redestorrents.com`, OUTRO site (tema Bootstrap, URL
        // `/<slug>-torrent-…-download/`, magnet no HTML) que o parser daqui não
        // lê. Como candidato, o failover só gastava tentativa e logava
        // `blocked_host` sempre que o `.xyz` piscava (cooldown do Flare).
        candidate_hosts: strings(&["redetorrent.xyz"]),
        protector_suffixes: protector_suffixes(&["systemads.free.nf"]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: true,
        flare_session_ttl_ms: FLARE_SESSION_TTL_MS,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// BLUDV: systemads → 302 → videosad → magnet. Dois saltos.
fn build_bludv() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "bludv-cardigann".into(),
        candidate_hosts: strings(&[
            "bludvfilmes.xyz",
            "bludvfilmes1.xyz",
            "bludvfilmes2.xyz",
            // 2026-11-26: bludvfilmes.xyz e bludvfilmes2.xyz → 301 → bludv2.com
            // (tema novo, sem desafio no fetch direto). Fora daqui o redirect
            // vira `blocked_host:bludv2.com` e o resolver inteiro cai em 502.
            "bludv2.com",
            // 2026-12-08: bludv2.com → 301 → bludv3.com.
            "bludv3.com",
            // 2026-12-22: bludv3.com → 301 → bludv4.com (mesmo tema e portão).
            "bludv4.com",
            // 2026-12-09: bludv.xyz virou parking page da Namecheap (4,7 KB, 200
            // em `/?s=`); bludv.net e bludv.to ainda resolvem (162.4.84.239) mas
            // a cadeia do certificado não valida e o que servem é uma página de
            // redirecionamento, não a busca. Fora daqui (a guarda de
            // `resolver_parking` também barra parking page no probe, mas host
            // morto não precisa de vaga).
            //
            // ATENÇÃO: o failover NÃO cobre rate-limit. `http_429`/`403`/`500`
            // não passam por `is_network_error`, então `account_failure` chama
            // `note_success()` e o contador zera — com todos os candidatos em
            // 429 (medido em 2026-12-09) o probe nem roda, e quando roda o
            // `Client` cru não passa em desafio Cloudflare. Débito pré-existente,
            // fora do escopo deste conserto.
        ]),
        // TODO: confirmar hosts específicos do TS (bludv usa systemads/videosad da base)
        protector_suffixes: protector_suffixes(&[]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 6,
        uses_flare: true,
        flare_session_ttl_ms: FLARE_SESSION_TTL_MS,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// NerdFilmes: sem Flare, protetor embutido `/link.php`.
fn build_nerdfilmes() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "nerdfilmes".into(),
        candidate_hosts: strings(&[
            // 2026-12-29: nerdtorrents.org → 301 → nerdtorrents2.net. No topo:
            // é o host vivo.
            "nerdtorrents2.net",
            // 2026-12-25: www.terrafilmes.com → 301 → nerdtorrents.org (mesmo
            // WordPress, tema Nerdfilmes, busca /?s= com poster-link, sitemap
            // AIOSEO, magnet direto no post). O salto intermediário e os
            // espelhos velhos ficam na lista para o redirect não virar
            // blocked_host.
            "nerdtorrents.org",
            // 2026-12-23: baixefilmes.net → 301 → www.terrafilmes.com (mesma
            // marcação de busca e magnet direto no post; sitemap agora é do
            // Yoast).
            "terrafilmes.com",
            // 2026-12-19: flixtorrentshd.org → 301 → baixefilmes.net
            // (mesmo WordPress, busca /?s= e sitemap AIOSEO v5.0.7; post de
            // amostra retornou 4 magnets).
            "baixefilmes.net",
            // 2026-12-08: filmetorrentshd.net → 301 → www.flixtorrentshd.org
            // (mesmo WordPress, busca /?s= e sitemap AIOSEO).
            "flixtorrentshd.org",
            "xnerdfilmes.net",
            "nerdfilmestorrent.com",
            "nerdfilmestorrent.org",
            "nerdfilmestorrent.net",
            "nerdviatorrents.net",
            "filmesviatorrents.net",
            "filmesviatorrenthd.org",
            "filmesviatorrenthd.net",
            "xfilmeshd.org",
            "xfilmeshd.net",
            // 2026-11-06: xfilmeshd.net → 301 → www.galaxytorrents.org (mesmo
            // WordPress, tema "GalaxyTorrents", marcação de busca igual).
            "galaxytorrents.org",
            // 2026-11-09: galaxytorrents.org → 301 → www.galaxyfilmes.org (mesmo
            // WordPress, temas Galaxytorrents/XFilmeshd, sitemap AIOSEO).
            "galaxyfilmes.org",
            // 2026-11-15: galaxyfilmes.org → 301 → www.cinetorrents.net (mesmo
            // WordPress; sitemap AIOSEO redireciona /sitemap_index.xml →
            // /sitemap.xml). Medido: sitemap OK e obra com 5 magnets no host novo.
            "cinetorrents.net",
            // 2026-12-01: galaxyfilmes.org e cinetorrents.net → 301 →
            // www.filmetorrentshd.net (mesmo WordPress, busca `/?s=` igual).
            // Fora da lista, toda busca caía em `blocked_host` e o breaker abria.
            "filmetorrentshd.net",
        ]),
        protector_suffixes: protector_suffixes(&[]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: false,
        flare_session_ttl_ms: 0,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// ComandoTorrents: régua compartilhada de protetor. Flare desde 2026-11-26:
/// a home abre direto, mas `/?s=` devolve 403 "Just a moment..." do Cloudflare
/// e o resolver caía em 502 em TODA busca. O fetch continua direto primeiro;
/// o FlareSolverr só entra no desafio, e a sessão (`cf_clearance`) é reusada.
fn build_comandotorrents() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "comandotorrents".into(),
        candidate_hosts: strings(&[
            "comandotorrents.to",
            "comandotorrents.net",
            "comandotorrents.org",
        ]),
        protector_suffixes: protector_suffixes(&[]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: true,
        flare_session_ttl_ms: FLARE_SESSION_TTL_MS,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// TorrentDosFilmes: sem Flare, magnet por prefixo ou protetor absoluto.
fn build_torrentdosfilmes() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "torrentdosfilmesv2".into(),
        candidate_hosts: strings(&[
            "torrentdosfilmes-v2.xyz",
            "torrentdosfilmes.com",
            "torrentdosfilmes.net",
        ]),
        protector_suffixes: protector_suffixes(&[]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: false,
        flare_session_ttl_ms: 0,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// HDRTorrent: sem Flare, catálogo PHP próprio.
fn build_hdrtorrent() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "hdrtorrent-cardigann".into(),
        candidate_hosts: strings(&["hdrtorrents.net"]),
        protector_suffixes: protector_suffixes(&[]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: false,
        flare_session_ttl_ms: 0,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// ApacheTorrent: sem Flare, catálogo PHP próprio.
fn build_apachetorrent() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "apachetorrent-cardigann".into(),
        candidate_hosts: strings(&["apachetorrents.com", "apachetorrent.com"]),
        protector_suffixes: protector_suffixes(&[]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: false,
        flare_session_ttl_ms: 0,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// TorrentGalaxy: SEM FlareSolverr. Medido em 2026-10-24: o cliente HTTP do
/// Jackett (.NET HttpClient/SChannel) cai na página de desafio do Cloudflare e
/// devolve 200 com ZERO itens, com resposta byte-idêntica para qualquer
/// User-Agent (node, Chrome, `Jackett/1.0`, curl e vazio: 381.622 B, 50 linhas,
/// `server: cloudflare`) — não é header, é transporte. O `reqwest` 0.12 com
/// rustls (HTTP/1.1) passa limpo: 10/10 requisições com as 50 linhas em
/// 0,22–0,61 s, no host e no container. O FlareSolverr também passa, mas custa
/// 2,7–3,8 s por chamada — não pode ser o caminho quente. Por isso
/// `uses_flare: false`: o fetch direto é o caminho, e a detecção de desafio do
/// `is_cloudflare_challenge` NÃO entra (ela dá falso positivo aqui: marca
/// desafio numa página de 200 com 50 linhas).
fn build_torrentgalaxy() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "torrentgalaxy-cardigann".into(),
        // `.one` responde 302 para `.online` desde 2026-11: host fora daqui é
        // `blocked_host` no redirect, e o resolver inteiro cai em 502.
        candidate_hosts: strings(&[
            "torrentgalaxy.online",
            "torrentgalaxy.one",
            "torrentgalaxy.info",
        ]),
        protector_suffixes: protector_suffixes(&[]),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 10,
        uses_flare: false,
        flare_session_ttl_ms: 0,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: false,
        min_gap_ms: None,
    }
}

/// Mico: API própria, ritmo próprio, sem host de site.
fn build_mico() -> SiteNetworkConfig {
    SiteNetworkConfig {
        site_id: "mico".into(),
        candidate_hosts: Vec::new(),
        protector_suffixes: Vec::new(),
        assert_only_suffixes: Vec::new(),
        timeout_ms: 15_000,
        max_hops: 1,
        uses_flare: false,
        flare_session_ttl_ms: 0,
        user_agent: super::config::DEFAULT_USER_AGENT.to_string(),
        own_pace: true,
        min_gap_ms: Some(1_000),
    }
}
