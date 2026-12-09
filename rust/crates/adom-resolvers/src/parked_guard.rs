//! Guarda de domínio estacionado no corpo do fetch do resolver.
//!
//! O probe do seletor (`adom_crawl::resolver_parking`) só evita ELEGER um
//! domínio estacionado no failover. Aqui o alvo é o domínio ATIVO: uma parking
//! page responde 200 e o resolver devolvia "lista vazia" — o gateway marcava o
//! indexer como `online`, o breaker nunca abria e a perda ficava invisível.
//!
//! Aqui só a prova FORTE conta, E o corpo precisa ser pequeno. As duas metades
//! importam: sem a assinatura um site vivo pequeno ("nenhum resultado") viraria
//! erro; sem o teto de tamanho um POST legítimo que cite `dan.com`/`sedo.com` no
//! rodapé derrubaria um site vivo.
//!
//! A prova forte tem DOIS graus, e a diferença não é cosmética:
//!
//! - **Assinatura de quem serviu** (`parkingpage`, `namecheap.com`, …):
//!   decisiva, sem direito a veto. Nenhum post legítimo a contém.
//! - **Citação de marketplace** (`dan.com`, `sedo.com`, …): só vale sem marca
//!   de site real no corpo, porque um rodapé de afiliado pode tê-la.
//!
//! O veto NÃO pode valer para a primeira, e o motivo é a assimetria do erro:
//! quando `parked_error` devolve `None`, todo call-site segue para
//! `note_success()`, que zera `consecutive_fails`; o probe só roda em
//! `note_failure` e não existe probe periódico. Um falso negativo daqui é
//! **permanente e silencioso** — o domínio estacionado fica ativo para sempre
//! devolvendo 200 com lista vazia. Já um falso positivo é recuperável: o
//! seletor sonda, elege o vivo e o domínio volta.
//!
//! AVISO DE COBERTURA: os call-sites (`profile::fetch`, `flare_fetch`,
//! `flows/apache`, `flows/hdr`) não têm teste de wiring — apagar as chamadas
//! deixa a suíte verde. O que os testes fixam é a decisão (`parked_error`) e o
//! contrato com o seletor (`parked_domain:` conta como falha de rede). Ao mexer
//! num desses call-sites, confirme por leitura que a guarda continua lá.

use adom_crawl::resolver_parking::{has_citable_marker, has_live_marker, has_serving_marker};

/// Teto de corpo para a guarda do domínio ativo. Parking page é pequena (a
/// medida foi 4,7 KB); post de conteúdo é grande. Acima disto, marcador de
/// parker no corpo é citação, não evidência de domínio estacionado.
const ACTIVE_BODY_CAP: usize = 64 * 1024;

/// `Some(erro)` quando o corpo é parking page do host buscado.
///
/// O prefixo `parked_domain:` não está na lista de exclusão de
/// `is_network_error`, então conta como falha de rede: o seletor sonda os
/// candidatos e troca de domínio em vez de seguir devolvendo 200 vazio.
pub(crate) fn parked_error(body: &str, url: &str) -> Option<String> {
    if body.len() > ACTIVE_BODY_CAP {
        return None;
    }
    // Assinatura de quem serviu é decisiva; citação de marketplace só conta
    // sem marca de site real no corpo.
    let parked = has_serving_marker(body) || (has_citable_marker(body) && !has_live_marker(body));
    if !parked {
        return None;
    }
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .unwrap_or_default();
    Some(format!("parked_domain:{host}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use adom_crawl::resolver_site_selector::is_network_error;

    const PARKED: &str = r#"<html><body><a href="https://www.namecheap.com/?utm_source=parkingpage">Buy</a></body></html>"#;

    /// Corpo REAL da parking page servida por `bludv.xyz` em 2026-12-09
    /// (4.737 bytes). É a única evidência de que a assinatura de serving não
    /// precisa de corroboração — versionada aqui em vez de virar comentário.
    const MEASURED: &str = include_str!("../tests/fixtures/parking-namecheap-bludv-xyz.html");

    #[test]
    fn parking_vira_erro_com_o_host() {
        let err = parked_error(PARKED, "https://bludv.xyz/?s=teste").unwrap();
        assert_eq!(err, "parked_domain:bludv.xyz");
    }

    #[test]
    fn o_erro_conta_como_falha_de_rede() {
        // É o que faz o seletor sondar e trocar de domínio em vez de calar.
        let err = parked_error(PARKED, "https://bludv.xyz/").unwrap();
        assert!(is_network_error(&err, ""));
    }

    #[test]
    fn pagina_viva_nao_vira_erro() {
        let live = format!(
            r#"<html><body><div class="posts"><a href="https://bludv3.com/p/">p</a></div>{}</body></html>"#,
            "x".repeat(20_000)
        );
        assert!(parked_error(&live, "https://bludv3.com/?s=teste").is_none());
    }

    #[test]
    fn pagina_pequena_sem_assinatura_nao_vira_erro() {
        // O tamanho do corpo não decide aqui: derrubar um site vivo por uma
        // página de "nenhum resultado" seria pior que o silêncio.
        let body = "<html><body>nada encontrado</body></html>";
        assert!(parked_error(body, "https://site.com/?s=xyz").is_none());
    }

    #[test]
    fn url_invalida_nao_derruba_o_guard() {
        assert_eq!(parked_error(PARKED, "nao-e-url").unwrap(), "parked_domain:");
    }

    #[test]
    fn post_grande_citando_parker_nao_vira_erro() {
        // Falso positivo que derrubaria site vivo: post de conteúdo com link de
        // afiliado para um parker no rodapé. O teto de corpo é o que separa
        // citação de evidência.
        let mut post = String::from(r#"<html><body><div class="post">"#);
        post.push_str(&"x".repeat(ACTIVE_BODY_CAP));
        post.push_str(
            r#"<footer>links: <a href="https://dan.com/x">dan</a></footer></div></body></html>"#,
        );
        assert!(post.len() > ACTIVE_BODY_CAP);
        assert!(parked_error(&post, "https://bludv3.com/?s=teste").is_none());
    }

    #[test]
    fn corpo_no_teto_ainda_conta() {
        // O teto é inclusivo: parking page de exatamente 64 KB ainda é barrada.
        let filler = ACTIVE_BODY_CAP - PARKED.len();
        let body = format!("{PARKED}{}", "x".repeat(filler));
        assert_eq!(body.len(), ACTIVE_BODY_CAP);
        assert!(parked_error(&body, "https://bludv.xyz/").is_some());
    }

    #[test]
    fn post_pequeno_citando_parker_nao_vira_erro() {
        // O falso positivo que o veto fecha: post ABAIXO do teto (~200 bytes)
        // que cita um marketplace no rodapé e tem marca de post. Sem o veto,
        // isto viraria `parked_domain:` e giraria o seletor em cima de site vivo.
        let body = r#"<html><body><div class="post"><p>assistir</p><footer>parceiro: <a href="https://dan.com/x">dan</a></footer></div></body></html>"#;
        assert!(body.len() < ACTIVE_BODY_CAP);
        assert!(has_citable_marker(body));
        assert!(parked_error(body, "https://bludv3.com/?s=teste").is_none());
    }

    #[test]
    fn citacao_de_marketplace_sem_marca_viva_vira_erro() {
        // Sem marca de site real, a citação de marketplace conta como parking:
        // é o caso do template de parker que só linka o marketplace.
        let body =
            r#"<html><body><a href="https://sedo.com/search?domain=x">vender</a></body></html>"#;
        assert!(!has_live_marker(body));
        assert!(parked_error(body, "https://site.com/?s=xyz").is_some());
    }

    #[test]
    fn assinatura_de_servico_vence_marca_de_site_vivo() {
        // A assimetria do erro, fixada em teste: marca de site real NÃO pode
        // vetar a assinatura de quem serviu. Se alguém inverter (veto global),
        // um parker com `<article>` no template desligaria a guarda para sempre
        // — o `note_success()` zeraria o contador e o probe nunca mais rodaria.
        let body = r#"<html><body><article><a href="https://www.namecheap.com/?utm_source=parkingpage">Buy</a></article></body></html>"#;
        assert!(has_live_marker(body));
        assert!(has_serving_marker(body));
        assert_eq!(
            parked_error(body, "https://bludv.xyz/?s=teste").unwrap(),
            "parked_domain:bludv.xyz"
        );
    }

    #[test]
    fn parking_page_medida_ainda_vira_erro() {
        // Corpo REAL, não esqueleto: 4.737 bytes servidos por `bludv.xyz`.
        // Trava as duas metades — tem assinatura de serving e não tem marca viva.
        assert_eq!(MEASURED.len(), 4737);
        assert!(has_serving_marker(MEASURED));
        assert!(!has_live_marker(MEASURED));
        assert_eq!(
            parked_error(MEASURED, "https://bludv.xyz/?s=teste").unwrap(),
            "parked_domain:bludv.xyz"
        );
    }
}
