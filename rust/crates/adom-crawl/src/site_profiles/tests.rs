//! Testes dos perfis de site e da allowlist resolvida.

use super::*;

/// `vacatorrent` existe no registry e usa FlareSolverr.
#[test]
fn vacatorrent_has_flare() {
    let cfg = site_network_config("vacatorrent").expect("vacatorrent deve existir");
    assert!(cfg.uses_flare, "vacatorrent deve usar FlareSolverr");
    assert_eq!(cfg.site_id, "vacatorrent");
    assert_eq!(
        cfg.candidate_hosts,
        vec![
            "vaqueirofilmes.com",
            "vaqueirofilmes1.com",
            "vacatorrentmov.com"
        ]
    );
}

/// Host vivo do Nerd fica no topo de `candidate_hosts` (primeiro candidato).
#[test]
fn nerdfilmes_nerdtorrents2_e_primeiro_candidato() {
    let cfg = site_network_config("nerdfilmes").expect("nerdfilmes no registry");
    assert_eq!(
        cfg.candidate_hosts.first().map(String::as_str),
        Some("nerdtorrents2.net"),
        "nerdtorrents2.net deve ser o primeiro candidate_host"
    );
}

/// Os hosts do registry espelham o `FALLBACK_SITE_SUFFIXES` dos profiles TS:
/// a lista antiga (`.com`/`.tv` inventados) barrava o domínio vivo de 5 sites.
#[test]
fn registry_tem_dominio_vivo_dos_profiles_ts() {
    for (site, host) in [
        ("comandotorrents", "comandotorrents.to"),
        ("nerdfilmes", "xfilmeshd.org"),
        // 2026-10-24: xfilmeshd.org → 301 → xfilmeshd.net; bludvfilmes(1).xyz
        // → bludvfilmes2.xyz pelo desafio do Cloudflare. Sem o destino na
        // allowlist o redirect vira `blocked_host` e a fonte some.
        ("nerdfilmes", "xfilmeshd.net"),
        // 2026-11-06: xfilmeshd.net → 301 → galaxytorrents.org.
        ("nerdfilmes", "galaxytorrents.org"),
        // 2026-11-09: galaxytorrents.org → 301 → galaxyfilmes.org.
        ("nerdfilmes", "galaxyfilmes.org"),
        // 2026-11-15: galaxyfilmes.org → 301 → cinetorrents.net.
        ("nerdfilmes", "cinetorrents.net"),
        // 2026-12-01: galaxyfilmes.org/cinetorrents.net → 301 → filmetorrentshd.net.
        ("nerdfilmes", "filmetorrentshd.net"),
        // 2026-12-08: filmetorrentshd.net → 301 → flixtorrentshd.org.
        ("nerdfilmes", "flixtorrentshd.org"),
        // 2026-12-19: flixtorrentshd.org → 301 → baixefilmes.net.
        ("nerdfilmes", "baixefilmes.net"),
        // 2026-12-23: baixefilmes.net → 301 → www.terrafilmes.com.
        ("nerdfilmes", "terrafilmes.com"),
        // 2026-12-25: www.terrafilmes.com → 301 → nerdtorrents.org.
        ("nerdfilmes", "nerdtorrents.org"),
        // 2026-12-29: nerdtorrents.org → 301 → nerdtorrents2.net.
        ("nerdfilmes", "nerdtorrents2.net"),
        ("bludv-cardigann", "bludvfilmes1.xyz"),
        ("bludv-cardigann", "bludvfilmes2.xyz"),
        ("bludv-cardigann", "bludv2.com"),
        ("bludv-cardigann", "bludv3.com"),
        // 2026-12-22: bludv3.com → 301 → bludv4.com.
        ("bludv-cardigann", "bludv4.com"),
        ("torrentdosfilmesv2", "torrentdosfilmes-v2.xyz"),
        ("redetorrent-cardigann", "redetorrent.xyz"),
        ("apachetorrent-cardigann", "apachetorrents.com"),
    ] {
        let cfg = site_network_config(site).expect("site no registry");
        assert!(
            cfg.candidate_hosts.iter().any(|h| h == host),
            "{site} sem {host}"
        );
    }
}

/// `redetorrent.com` → 301 → `redestorrents.com` é OUTRO site (2026-12-13):
/// nem o domínio antigo nem o destino podem ser candidatos do redetorrent,
/// senão o failover elege uma página que o parser não lê.
#[test]
fn redetorrent_sem_dominio_que_redireciona_para_outro_site() {
    let cfg = site_network_config("redetorrent-cardigann").expect("site no registry");
    for host in ["redetorrent.com", "redestorrents.com"] {
        assert!(
            !cfg.candidate_hosts.iter().any(|h| h == host),
            "redetorrent não pode ter {host} como candidato"
        );
    }
}

/// `mico` tem ritmo próprio e gap mínimo configurado.
#[test]
fn mico_own_pace() {
    let cfg = site_network_config("mico").expect("mico deve existir");
    assert!(cfg.own_pace, "mico deve ter own_pace=true");
    assert_eq!(cfg.min_gap_ms, Some(1_000));
    assert!(
        cfg.candidate_hosts.is_empty(),
        "mico é API, não tem host de site"
    );
    assert_eq!(cfg.max_hops, 1);
}

/// Site desconhecido retorna `None`.
#[test]
fn unknown_site_returns_none() {
    assert!(site_network_config("unknown").is_none());
    assert!(site_network_config("").is_none());
}

/// `resolve_allowlist` para vacatorrent inclui `systemtech.space` (protetor extra)
/// e `t.co` (assert-only).
#[test]
fn vacatorrent_allowlist_includes_extras() {
    let cfg = site_network_config("vacatorrent").unwrap();
    let allowlist = resolve_allowlist(cfg);

    // Protetor extra do Vaca.
    assert!(
        allowlist.has_allowed_host("systemtech.space"),
        "allowlist deve incluir systemtech.space"
    );
    assert!(
        allowlist.has_allowed_host("sub.systemtech.space"),
        "allowlist deve cobrir subdomínio de systemtech.space"
    );
    // Salto atual da cadeia do protetor (2026-10-24): sem ele, `blocked_host`.
    assert!(
        allowlist.has_allowed_host("mundgostoso.site"),
        "allowlist deve incluir o salto mundgostoso.site"
    );
    assert!(
        !allowlist.has_allowed_host("evil.site"),
        "o sufixo novo não abre o TLD inteiro"
    );

    // Assert-only: t.co e vacadb.org.
    assert!(
        allowlist.is_assert_only_host("t.co"),
        "t.co deve ser assert-only"
    );
    assert!(
        allowlist.is_assert_only_host("vacadb.org"),
        "vacadb.org deve ser assert-only"
    );

    // Host do próprio site.
    assert!(
        allowlist.has_allowed_host("vaqueirofilmes1.com"),
        "allowlist deve incluir candidate_hosts"
    );
}

/// Todos os 10 sites estão no registry.
#[test]
fn all_ten_sites_registered() {
    let expected_ids = vec![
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
    ];

    let all = all_site_configs();
    assert_eq!(all.len(), 10, "devem ser 10 sites registrados");

    for id in &expected_ids {
        assert!(
            site_network_config(id).is_some(),
            "site '{id}' deve estar no registry"
        );
    }
}

/// `all_site_ids` retorna os mesmos 10 ids.
#[test]
fn all_site_ids_count() {
    let ids = all_site_ids();
    assert_eq!(ids.len(), 10);
}

/// Sites sem Flare têm `flare_session_ttl_ms = 0`.
#[test]
fn non_flare_sites_have_zero_ttl() {
    for cfg in all_site_configs() {
        if !cfg.uses_flare {
            assert_eq!(
                cfg.flare_session_ttl_ms, 0,
                "site '{}' sem Flare deve ter ttl=0",
                cfg.site_id
            );
        }
    }
}

/// BLUDV tem max_hops=6 (diferente do default 10).
#[test]
fn bludv_max_hops_is_six() {
    let cfg = site_network_config("bludv-cardigann").unwrap();
    assert_eq!(cfg.max_hops, 6);
}

/// `resolve_allowlist` para Mico é vazia (API sem hosts).
#[test]
fn mico_allowlist_is_empty() {
    let cfg = site_network_config("mico").unwrap();
    let allowlist = resolve_allowlist(cfg);
    assert!(allowlist.all_suffixes().is_empty());
}

/// Defaults globais estão corretos.
#[test]
fn default_constants() {
    assert_eq!(DEFAULT_TIMEOUT_MS, 15_000);
    assert_eq!(DEFAULT_MAX_HOPS, 10);
    assert_eq!(FLARE_SESSION_TTL_MS, 1_200_000);
    assert!(DEFAULT_USER_AGENT.contains("Mozilla"));
}

/// O TorrentGalaxy tem PERFIL DE REDE (o resolver tira host, espelho e timeout
/// daqui) mas NÃO é site do raspador: `canonical_site_id` não o conhece, então
/// `parse_crawl_page` recusaria a página e ele nunca entra na fila do motor
/// (a fila é a tabela `crawl_url`, não este registry).
///
/// Se um dia o TGx ganhar parser + descoberta, este teste avisa: a ressalva do
/// cabeçalho do registry e do `AGENTS.md` saem junto.
#[test]
fn torrentgalaxy_e_perfil_mas_nao_site_do_raspador() {
    let cfg = site_network_config("torrentgalaxy-cardigann").expect("TGx deve ter perfil");
    assert!(cfg
        .candidate_hosts
        .contains(&"torrentgalaxy.one".to_string()));
    assert!(cfg
        .candidate_hosts
        .contains(&"torrentgalaxy.info".to_string()));
    assert!(
        !cfg.uses_flare,
        "o fetch direto passa no Cloudflare; Flare é caro"
    );
    assert_eq!(
        crate::page_parser::canonical_site_id("torrentgalaxy-cardigann"),
        "unknown",
        "o TGx não pode virar site do raspador sem parser e descoberta"
    );
}
