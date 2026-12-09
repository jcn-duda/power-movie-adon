//! Guarda contra domínio estacionado no probe do seletor de domínio.
//!
//! Um domínio expirado responde 200 na busca `/?s=teste`, então o probe que só
//! olhava o status trocava de um site vivo para uma página de venda de domínio:
//! o resolver devolvia 200 com lista vazia, o gateway marcava o indexer como
//! `online` e o breaker nunca abria. Medido em 2026-12-08: `bludv.xyz` e
//! `kickass.ws` servem a mesma parking page de 4,7 KB, enquanto `bludv3.com`
//! devolve 167 KB com os posts da busca.

/// Assinaturas de quem SERVIU a página (o corpo veio do estacionador).
///
/// Nenhuma delas aparece num post legítimo, então são decisivas nos dois
/// caminhos: no probe e na guarda do domínio ativo.
const SERVING_MARKERS: [&str; 8] = [
    "parkingpage",
    "sedoparking",
    "namecheap.com",
    "hugedomains.com",
    "parkingcrew.net",
    "bodis.com",
    "domain is for sale",
    "buy this domain",
];

/// Marketplaces de domínio que um POST legítimo pode citar como link de rodapé
/// ou de afiliado. Aqui a assinatura sozinha não decide: um post pequeno
/// citando `dan.com` derrubaria um site vivo.
///
/// `sedoparking` fica em `SERVING_MARKERS` SEM o `.com` de propósito: a
/// fronteira de nome de `contains_word` impede `sedo.com` de casar
/// `sedoparking.com`, e a Sedo é um dos maiores parkers do mundo. Medido em
/// 2026-12-09: `nerdfilmes.com` responde 302 para `hugedomains.com`, então a
/// HugeDomains também entra.
const CITABLE_MARKERS: [&str; 4] = ["sedo.com", "dan.com", "afternic.com", "domainmarket.com"];

/// Sinais de site real que derrubam a prova do tamanho: página pequena de
/// manutenção ou de "nenhum resultado" com marca de WordPress/post não é parking.
const LIVE_MARKERS: [&str; 4] = ["wp-content", "wp-includes", "<article", "class=\"post"];

/// Abaixo disso (em BYTES, não em caracteres), e sem mencionar o próprio host,
/// a página é placeholder.
const MIN_LIVE_BODY_BYTES: usize = 8 * 1024;

/// Teto de bytes lidos do corpo no probe. Atingir o teto já responde à prova do
/// tamanho (corpo grande = site vivo) e evita bufferizar centenas de MB.
pub const PROBE_BODY_CAP: usize = 64 * 1024;

/// Teto de bytes VARREDOS na procura de marcadores. Um post de 30 MB não pode
/// custar uma cópia inteira só para baixar a caixa: parking page é pequena e põe
/// a assinatura no `<head>`/rodapé, então o começo do corpo basta. Limitação
/// aceita: parker com assinatura só depois de 64 KB passa como vivo.
const SCAN_CAP: usize = 64 * 1024;

/// Caractere que pode compor um nome de host ou de palavra.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

/// `true` se `needle` aparece com fronteira de nome dos dois lados.
///
/// Sem isso `dan.com` casava `jordan.com`/`sedan.com` e `sedo.com` casava
/// `basedo.com`: um post legítimo citando esses domínios descartava um site vivo
/// como se fosse parking page.
fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(idx) = haystack[from..].find(needle) {
        let start = from + idx;
        let end = start + needle.len();
        let before_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_name_char(c));
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !is_name_char(c));
        if before_ok && after_ok {
            return true;
        }
        from = end;
    }
    false
}

/// Fatia do corpo que será varrida, sem cortar caractere multibyte no meio.
fn scan_slice(body: &str) -> &str {
    if body.len() <= SCAN_CAP {
        return body;
    }
    let mut end = SCAN_CAP;
    while end > 0 && !body.is_char_boundary(end) {
        end -= 1;
    }
    &body[..end]
}

/// Caixa baixa da fatia varrida. `to_ascii_lowercase` e não `to_lowercase`:
/// todo marcador é ASCII, e o Unicode-aware custa o dobro sem ganhar nada.
fn lower_scan(body: &str) -> String {
    scan_slice(body).to_ascii_lowercase()
}

fn has_marker_in(lower: &str, markers: &[&str]) -> bool {
    markers.iter().any(|marker| contains_word(lower, marker))
}

fn has_live_in(lower: &str) -> bool {
    LIVE_MARKERS.iter().any(|marker| lower.contains(marker))
}

/// `true` se o corpo traz QUALQUER assinatura de parking page.
///
/// É a prova usada no probe de failover (`looks_parked`).
pub fn has_parking_marker(body: &str) -> bool {
    let lower = lower_scan(body);
    has_marker_in(&lower, &SERVING_MARKERS) || has_marker_in(&lower, &CITABLE_MARKERS)
}

/// `true` se o corpo traz assinatura de quem SERVIU a página.
///
/// É a única prova decisiva na guarda do domínio ATIVO: não pode ser vetada por
/// marca de site real, porque um falso negativo ali é permanente (ver
/// `adom_resolvers::parked_guard`).
pub fn has_serving_marker(body: &str) -> bool {
    has_marker_in(&lower_scan(body), &SERVING_MARKERS)
}

/// `true` se o corpo só cita um marketplace de domínio (link de rodapé).
pub fn has_citable_marker(body: &str) -> bool {
    has_marker_in(&lower_scan(body), &CITABLE_MARKERS)
}

/// `true` se o corpo traz marca de site real (WordPress/post).
///
/// Medido em 2026-12-09 na fixture `parking-namecheap-bludv-xyz.html` (4.737
/// bytes, a parking page real servida por `bludv.xyz`): tem `parkingpage` e
/// `namecheap.com` (6× cada) e NENHUM destes marcadores.
pub fn has_live_marker(body: &str) -> bool {
    has_live_in(&lower_scan(body))
}

/// `true` se o corpo do probe é página de domínio estacionado.
///
/// Prova forte (assinatura) ou, no probe de failover, corpo pequeno SEM marca
/// de site real.
///
/// Citar o próprio host não salva, de propósito: página de venda de domínio
/// lista o nome no `<title>` e nos "domínios relacionados", e era isso que
/// deixava o parker ser eleito. O trade-off é consciente — um site vivo
/// não-WordPress com página de busca minúscula seria descartado no failover.
/// Mitigação parcial: nem todo `site_id` do registry é WordPress
/// (`apachetorrent`, `hdrtorrents` e `torrentgalaxy` são PHP próprio), então
/// para esses a prova do tamanho vale sozinha; na prática as páginas de busca
/// deles passam de 8 KB, o que já as salva.
pub fn looks_parked(body: &str) -> bool {
    let lower = lower_scan(body);
    if has_marker_in(&lower, &SERVING_MARKERS) || has_marker_in(&lower, &CITABLE_MARKERS) {
        return true;
    }
    body.len() < MIN_LIVE_BODY_BYTES && !has_live_in(&lower)
}
#[cfg(test)]
mod tests {
    use super::*;

    const PARKING: &str = r#"<html><head><link href="/assets/index.css"></head><body><a href="https://www.namecheap.com/?utm_source=parkingpage&utm_medium=referral">Buy</a></body></html>"#;

    /// Corpo GRANDE de site vivo: passa do limiar de tamanho.
    fn live(host: &str) -> String {
        format!(
            r#"<html><body><div class="posts"><a href="https://{host}/post/">post</a></div>{}</body></html>"#,
            "x".repeat(20_000)
        )
    }

    /// Corpo PEQUENO de site vivo: só a marca de post o salva da prova do tamanho.
    fn small_live(host: &str) -> String {
        format!(
            r#"<html><body><div class="post"><a href="https://{host}/p/">p</a></div></body></html>"#
        )
    }

    #[test]
    fn cada_marcador_dispara_sozinho() {
        for marker in SERVING_MARKERS.iter().chain(CITABLE_MARKERS.iter()) {
            let body = format!("<html><body>{marker}</body></html>");
            assert!(
                has_parking_marker(&body),
                "marcador sem cobertura: {marker}"
            );
        }
    }

    #[test]
    fn servico_e_citavel_separam_os_marcadores() {
        // A separação é o que permite ao domínio ativo tratar `parkingpage`
        // como decisivo sem deixar `dan.com` derrubar um post pequeno.
        assert!(has_serving_marker("<p>utm_source=parkingpage</p>"));
        assert!(!has_citable_marker("<p>utm_source=parkingpage</p>"));
        assert!(has_citable_marker(r#"<a href="https://dan.com/x">x</a>"#));
        assert!(!has_serving_marker(r#"<a href="https://dan.com/x">x</a>"#));
        // Toda assinatura de serving também é parking (o probe não distingue).
        assert!(has_parking_marker("<p>utm_source=parkingpage</p>"));
        assert!(has_parking_marker(r#"<a href="https://dan.com/x">x</a>"#));
    }

    #[test]
    fn assinatura_vence_corpo_grande() {
        // Só a assinatura pode decidir aqui: corpo de 20 KB, com `wp-content` e
        // citando o host. Se alguém inverter a ordem em `looks_parked` (tamanho
        // antes de assinatura), este teste cai.
        let body = format!("{}<p>buy this domain</p>", live("bludv.xyz"));
        assert!(looks_parked(&body));
    }

    #[test]
    fn parking_por_assinatura() {
        assert!(looks_parked(PARKING));
    }

    #[test]
    fn pagina_real_com_posts_nao_e_parking() {
        assert!(!looks_parked(&live("bludv3.com")));
    }

    #[test]
    fn corpo_pequeno_so_citando_o_host_ainda_e_parking() {
        // Página de venda de domínio lista o próprio nome no `<title>`: a
        // auto-referência sozinha não derruba a prova do tamanho.
        let body = r#"<html><head><title>bludv.xyz</title></head><body><a href="/related">bludv.xyz</a></body></html>"#;
        assert!(looks_parked(body));
    }

    #[test]
    fn corpo_pequeno_com_marca_de_post_e_vivo() {
        assert!(!looks_parked(&small_live("site.com")));
    }

    #[test]
    fn corpo_pequeno_sem_marca_de_post_e_parking() {
        assert!(looks_parked("<html><body>em breve</body></html>"));
    }

    #[test]
    fn comparacao_insensivel_a_caixa() {
        assert!(has_parking_marker(
            "<html><body>DOMAIN IS FOR SALE</body></html>"
        ));
        assert!(looks_parked("<html><body>DOMAIN IS FOR SALE</body></html>"));
    }

    #[test]
    fn marcador_nao_casa_dentro_de_outro_nome() {
        // Fronteira de nome, testada na função da assinatura: por `looks_parked`
        // um corpo pequeno sem marca de post já acusaria parking por tamanho, e o
        // assert passaria sem nunca chegar em `contains_word`.
        assert!(!has_parking_marker(
            "<html><body>jordan.com sedan.com basedo.com</body></html>"
        ));
        assert!(has_parking_marker("<html><body>dan.com</body></html>"));
    }

    #[test]
    fn pagina_viva_pequena_com_marca_de_post_nao_e_parking() {
        let body = r#"<html><body><div class="post"><a href="/post/1">p</a></div></body></html>"#;
        assert!(!looks_parked(body));
    }

    #[test]
    fn limite_do_tamanho_e_estrito_em_bytes() {
        let mut body = String::from("<html>");
        body.push_str(&"a".repeat(MIN_LIVE_BODY_BYTES - 7));
        assert_eq!(body.len(), MIN_LIVE_BODY_BYTES - 1);
        assert!(looks_parked(&body));
        body.push('a');
        assert_eq!(body.len(), MIN_LIVE_BODY_BYTES);
        assert!(!looks_parked(&body));
    }

    #[test]
    fn assinatura_depois_do_teto_de_varredura_nao_e_vista() {
        // Limitação aceita e documentada: marcador além de `SCAN_CAP` escapa.
        let mut body = "x".repeat(SCAN_CAP + 10);
        body.push_str("<p>buy this domain</p>");
        assert!(!has_parking_marker(&body));
    }

    #[test]
    fn caractere_multibyte_no_teto_nao_panica() {
        // `scan_slice` não pode cortar um char no meio ao truncar em `SCAN_CAP`.
        let mut body = "a".repeat(SCAN_CAP - 1);
        body.push('ç'); // 2 bytes: cruza a fronteira do teto
        body.push_str("<p>buy this domain</p>");
        assert_eq!(body.len(), SCAN_CAP + 1 + 22);
        assert!(!has_parking_marker(&body));
        assert!(!looks_parked(&body));
    }
}
