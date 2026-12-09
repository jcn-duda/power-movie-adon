//! Testes do seletor de domínio. Fora do arquivo do seletor pela catraca de 400
//! linhas; `#[path]` mantém o acesso aos campos privados (`inner`).

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn url_returns_first_candidate() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://site1.com".into(), "https://site2.com".into()],
        None,
    );
    assert_eq!(selector.url(), "https://site1.com");
}

#[test]
fn note_success_resets_counter() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://site1.com".into()],
        Some(SiteSelectorOptions {
            fails_before_probe: 3,
            ..Default::default()
        }),
    );

    // Simula falhas (sem probe real, só 1 candidato).
    let inner = selector.inner.clone();
    {
        let mut i = inner.lock().unwrap();
        i.consecutive_fails = 2;
    }
    selector.note_success();
    let i = inner.lock().unwrap();
    assert_eq!(i.consecutive_fails, 0);
}

#[tokio::test]
async fn note_failure_below_threshold_no_probe() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://site1.com".into(), "https://site2.com".into()],
        Some(SiteSelectorOptions {
            fails_before_probe: 3,
            probe_ttl_ms: 1000,
        }),
    );

    // Primeira falha: não deve fazer probe (threshold = 3).
    let result = selector.note_failure().await;
    assert_eq!(result, "https://site1.com");

    let inner = selector.inner.lock().unwrap();
    assert_eq!(inner.consecutive_fails, 1);
    assert!(inner.last_probe_at.is_none());
}

#[test]
fn hosts_returns_unique_hosts() {
    let selector = SiteSelector::new(
        "test",
        vec![
            "https://site1.com".into(),
            "https://site2.com".into(),
            "https://site1.com".into(), // duplicata
        ],
        None,
    );
    let hosts = selector.hosts();
    assert_eq!(hosts.len(), 2);
    assert!(hosts.contains(&"site1.com".to_string()));
    assert!(hosts.contains(&"site2.com".to_string()));
}

#[test]
fn is_network_error_classifies_correctly() {
    // http_404 NÃO é erro de rede (é erro HTTP de lógica).
    assert!(!is_network_error("http_404 not found", ""));

    // ECONNRESET É erro de rede.
    assert!(is_network_error("ECONNRESET connection reset", ""));

    // blocked_host NÃO é erro de rede.
    assert!(!is_network_error("blocked_host not allowed", ""));

    // Timeout genérico É erro de rede.
    assert!(is_network_error("timeout exceeded", ""));

    // Mensagem vazia não é erro de rede.
    assert!(!is_network_error("", ""));

    // Prefixo extra personalizado.
    assert!(!is_network_error("custom_error something", "custom_error"));
    assert!(is_network_error("other_error something", "custom_error"));
}

#[test]
fn on_domain_change_registers_listener() {
    let selector = SiteSelector::new("test", vec!["https://site1.com".into()], None);
    selector.on_domain_change(Box::new(|_url| {}));
    let inner = selector.inner.lock().unwrap();
    assert_eq!(inner.change_listeners.len(), 1);
}

#[test]
fn empty_candidates_handled_gracefully() {
    let selector = SiteSelector::new("test", vec![], None);
    assert_eq!(selector.url(), "");
    assert!(selector.hosts().is_empty());
}

#[test]
fn parse_host_extracts_hostname() {
    assert_eq!(
        parse_host("https://Example.COM/path"),
        Some("example.com".into())
    );
    assert_eq!(
        parse_host("http://sub.site.org:8080"),
        Some("sub.site.org".into())
    );
    assert_eq!(parse_host("not-a-url"), None);
}

const PARKED_HTML: &str = r#"<html><body><a href="https://www.namecheap.com/?utm_source=parkingpage">Buy</a></body></html>"#;

fn live_html(host: &str) -> String {
    format!(
        r#"<html><body><div class="posts"><a href="https://{host}/post/">post</a></div>{}</body></html>"#,
        "x".repeat(20_000)
    )
}

fn read_body(text: String, final_host: &str) -> ProbeRead {
    ProbeRead::Body {
        text,
        final_host: final_host.to_string(),
    }
}

fn read_unknown(reason: &str) -> ProbeRead {
    ProbeRead::Unknown {
        reason: reason.to_string(),
    }
}

#[tokio::test]
async fn probe_pula_estacionado_e_elege_o_vivo() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://a.test".into(), "https://b.test".into()],
        None,
    );
    let winner = selector
        .select(|url| async move {
            if url.starts_with("https://a.test") {
                read_body(PARKED_HTML.to_string(), "a.test")
            } else {
                read_body(live_html("b.test"), "b.test")
            }
        })
        .await;
    assert_eq!(winner.as_deref(), Some("https://b.test"));
}

#[tokio::test]
async fn probe_devolve_none_quando_todos_sao_estacionados() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://bludv.xyz".into(), "https://kickass.ws".into()],
        None,
    );
    let winner = selector
        .select(|_url| async move { read_body(PARKED_HTML.to_string(), "parked.test") })
        .await;
    assert!(winner.is_none());
    assert_eq!(selector.url(), "https://bludv.xyz");
}

#[tokio::test]
async fn probe_ignora_candidato_ilegivel_e_elege_o_vivo() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://a.test".into(), "https://b.test".into()],
        None,
    );
    let winner = selector
        .select(|url| async move {
            if url.starts_with("https://a.test") {
                read_unknown("http_429")
            } else {
                read_body(live_html("b.test"), "b.test")
            }
        })
        .await;
    assert_eq!(winner.as_deref(), Some("https://b.test"));
}

#[tokio::test]
async fn probe_devolve_none_quando_todos_sao_ilegiveis() {
    // 429 em cadeia no BLUDV é o caso real: sem vencedor, o domínio ativo fica.
    let selector = SiteSelector::new(
        "test",
        vec!["https://a.test".into(), "https://b.test".into()],
        None,
    );
    let winner = selector
        .select(|_url| async move { read_unknown("http_429") })
        .await;
    assert!(winner.is_none());
    assert_eq!(selector.url(), "https://a.test");
}

#[tokio::test]
async fn probe_para_no_primeiro_vivo() {
    // O 3º candidato faz panic se for lido: o probe não pode continuar depois
    // de eleger um vivo.
    let selector = SiteSelector::new(
        "test",
        vec![
            "https://a.test".into(),
            "https://b.test".into(),
            "https://c.test".into(),
        ],
        None,
    );
    let winner = selector
        .select(|url| async move {
            match url.as_str() {
                "https://a.test" => read_body(PARKED_HTML.to_string(), "a.test"),
                "https://b.test" => read_body(live_html("b.test"), "b.test"),
                _ => panic!("o 3º candidato não deveria ser lido"),
            }
        })
        .await;
    assert_eq!(winner.as_deref(), Some("https://b.test"));
}

#[tokio::test]
async fn probe_aceita_vivo_quando_o_corpo_vem_do_host_final() {
    // Cadeia de redirect do BLUDV: o candidato é bludvfilmes.xyz, o corpo veio
    // do bludv3.com (grande, com posts) — o host final não muda a decisão.
    let selector = SiteSelector::new("test", vec!["https://bludvfilmes.xyz".into()], None);
    let winner = selector
        .select(|_url| async move { read_body(live_html("bludv3.com"), "bludv3.com") })
        .await;
    assert_eq!(winner.as_deref(), Some("https://bludvfilmes.xyz"));
}

#[test]
fn sem_vencedor_o_contador_de_falhas_nao_zera() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://a.test".into(), "https://b.test".into()],
        None,
    );
    selector.inner.lock().unwrap().consecutive_fails = 4;
    assert_eq!(selector.apply_probe_result(None), "https://a.test");
    let inner = selector.inner.lock().unwrap();
    assert_eq!(inner.consecutive_fails, 4);
    assert!(inner.last_probe_at.is_some());
}

#[test]
fn vencedor_zera_contador_e_notifica_a_troca() {
    let selector = SiteSelector::new(
        "test",
        vec!["https://a.test".into(), "https://b.test".into()],
        None,
    );
    let changed = Arc::new(AtomicBool::new(false));
    let flag = changed.clone();
    selector.on_domain_change(Box::new(move |url| {
        if url == "https://b.test" {
            flag.store(true, Ordering::SeqCst);
        }
    }));
    selector.inner.lock().unwrap().consecutive_fails = 3;
    assert_eq!(
        selector.apply_probe_result(Some("https://b.test".into())),
        "https://b.test"
    );
    assert_eq!(selector.inner.lock().unwrap().consecutive_fails, 0);
    assert!(changed.load(Ordering::SeqCst));
}

#[test]
fn vencedor_igual_ao_atual_nao_notifica() {
    let selector = SiteSelector::new("test", vec!["https://a.test".into()], None);
    let changed = Arc::new(AtomicBool::new(false));
    let flag = changed.clone();
    selector.on_domain_change(Box::new(move |_url| flag.store(true, Ordering::SeqCst)));
    assert_eq!(
        selector.apply_probe_result(Some("https://a.test".into())),
        "https://a.test"
    );
    assert!(!changed.load(Ordering::SeqCst));
}

#[test]
fn push_capped_respeita_o_teto() {
    // Corpo menor que o teto: nada é truncado e o laço continua.
    let mut buf = Vec::new();
    assert!(!push_capped(&mut buf, b"abc", 10));
    assert_eq!(buf, b"abc");
    // Chunk que estoura o teto: corta no que falta e sinaliza parar.
    assert!(push_capped(&mut buf, b"defghij", 10));
    assert_eq!(buf, b"abcdefghij");
    // Teto já atingido: nada entra.
    assert!(push_capped(&mut buf, b"z", 10));
    assert_eq!(buf.len(), 10);
    // Teto zero não faz panic com o chunk maior.
    let mut empty = Vec::new();
    assert!(push_capped(&mut empty, b"abc", 0));
    assert!(empty.is_empty());
}

#[test]
fn push_capped_no_limite_exato() {
    let mut buf = Vec::new();
    assert!(push_capped(&mut buf, b"abcd", 4));
    assert_eq!(buf, b"abcd");
}
