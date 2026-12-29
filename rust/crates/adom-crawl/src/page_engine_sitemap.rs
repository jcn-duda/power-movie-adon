//! Sitemap `.xml` desafiado: tenta aquecer a origem HTML e refazer o GET direto.
//! Se o aquecimento falhar ou o retry continuar desafiado/inútil, cai no Flare
//! da própria URL do sitemap.
//!
//! Medido em 2026-12-29:
//! - Vaca (`vaqueirofilmes.com`): o Chrome do Flare quebra o XML sem `<html>`;
//!   a homepage HTML resolve, grava `cf_clearance`, e o GET direto do sitemap
//!   COM esse cookie volta XML.
//! - RedeTorrent: homepage via Flare termina em `altgirls.cam` (anúncio),
//!   cookies vazios — aquecer origem NÃO serve. Flare DIRETO em
//!   `sitemap.xml` funciona: viewer HTML do Chromium (`xml-viewer-style`) COM
//!   `<loc>`. Proibir o `.xml` no Flare era regressão.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use super::{fetch_error_of, response_is_challenge, CrawlPageEngine, FetchError};
use crate::flare::build_flare_headers;
use crate::net::types::retry_after_ms_from_headers;
use crate::net::{fetch_follow_redirects, FetchRedirectsOptions};
use crate::site_profiles::{self, SiteNetworkConfig};
use crate::sitemap::{sitemap_shape, SitemapShape};

/// Path termina em `.xml` (case insensitive); query e fragmento ficam de fora.
pub(super) fn is_sitemap_xml_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    parsed.path().to_ascii_lowercase().ends_with(".xml")
}

/// Origem HTML do mesmo host — o Flare precisa de documento com `<html>`.
pub(super) fn origin_html_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    let scheme = parsed.scheme();
    Some(match parsed.port() {
        Some(port) => format!("{scheme}://{host}:{port}/"),
        None => format!("{scheme}://{host}/"),
    })
}

/// `www.` e o apex são o mesmo site; anúncio em outro domínio não é.
pub(super) fn flare_stayed_on_site(requested: &str, final_url: &str) -> bool {
    fn site_host(url: &str) -> Option<String> {
        let host = url::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
        Some(host.strip_prefix("www.").unwrap_or(&host).to_string())
    }
    match (site_host(requested), site_host(final_url)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Corpo útil do sitemap: XML ou viewer reconhecido. Desafio/HTML cru não entra.
fn sitemap_body_is_useful(body: &str) -> bool {
    sitemap_shape(body) != SitemapShape::Unknown
}

impl CrawlPageEngine {
    /// Aquece `cf_clearance` na origem HTML e refaz o GET direto. Se isso
    /// falhar, o Flare da URL `.xml` (caminho antigo) lê o viewer do Rede.
    pub(super) async fn retry_challenged_sitemap(
        &self,
        url: &str,
        profile: &SiteNetworkConfig,
        accept: &str,
        cost: &Arc<AtomicU32>,
    ) -> Result<String, FetchError> {
        if let Ok(body) = self
            .try_sitemap_after_origin_warm(url, profile, accept, cost)
            .await
        {
            return Ok(body);
        }
        self.sitemap_via_flare(url, cost).await
    }

    /// Homepage HTML + retry direto. Qualquer falha (off-host, desafio, corpo
    /// inútil) devolve Err para o fallback — o chamador não usa esta mensagem.
    async fn try_sitemap_after_origin_warm(
        &self,
        url: &str,
        profile: &SiteNetworkConfig,
        accept: &str,
        cost: &Arc<AtomicU32>,
    ) -> Result<String, FetchError> {
        let origin = origin_html_url(url).ok_or_else(|| {
            FetchError::Msg(format!("sitemap sem host para aquecer sessão: {url}"))
        })?;
        // Solve sem gravar: se o Flare da homepage terminar noutro site
        // (Rede 2026-12-29 → altgirls.cam), não memorizar essa sessão como
        // se fosse do host pedido.
        let solution = self.solve_via_flare(&origin, cost).await.map_err(|e| {
            FetchError::Msg(format!("sitemap: falha ao aquecer origem {origin}: {e}"))
        })?;
        if !flare_stayed_on_site(&origin, &solution.final_url) {
            return Err(FetchError::Msg(format!(
                "sitemap: origem {origin} terminou fora do host ({})",
                solution.final_url
            )));
        }
        self.store_session(&origin, &solution);

        let response = self
            .fetch_direct_with_session(url, profile, accept, cost)
            .await?;
        if response_is_challenge(&response) {
            return Err(FetchError::Msg(
                "sitemap ainda desafiado após aquecer a origem HTML".to_string(),
            ));
        }
        if !response.is_ok() {
            return Err(fetch_error_of(
                response.status,
                retry_after_ms_from_headers(&response.headers),
            ));
        }
        if !sitemap_body_is_useful(&response.body) {
            return Err(FetchError::Msg(
                "sitemap sem XML útil após aquecer a origem HTML".to_string(),
            ));
        }
        Ok(response.body)
    }

    /// Caminho antigo: Flare na própria URL do sitemap (viewer do Rede).
    async fn sitemap_via_flare(
        &self,
        url: &str,
        cost: &Arc<AtomicU32>,
    ) -> Result<String, FetchError> {
        let body = self
            .escalate_via_flare(url, cost)
            .await
            .map_err(FetchError::Msg)?;
        if !sitemap_body_is_useful(&body) {
            return Err(FetchError::Msg(
                "sitemap sem XML útil após FlareSolverr".to_string(),
            ));
        }
        Ok(body)
    }

    /// GET direto com os headers da sessão Flare já memorizada (cookie + UA).
    async fn fetch_direct_with_session(
        &self,
        url: &str,
        profile: &SiteNetworkConfig,
        accept: &str,
        cost: &Arc<AtomicU32>,
    ) -> Result<crate::net::FetchResponse, FetchError> {
        let headers = match self.sessions.lock() {
            Ok(sessions) if profile.uses_flare => build_flare_headers(&sessions, url),
            _ => HashMap::new(),
        };
        let counter = cost.clone();
        let opts = FetchRedirectsOptions {
            timeout_ms: profile.timeout_ms,
            max_hops: profile.max_hops,
            allowlist: site_profiles::resolve_allowlist(profile),
            user_agent: profile.user_agent.clone(),
            accept: accept.to_string(),
            headers,
            cookie_jar: None,
            on_request: Some(Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            })),
        };
        fetch_follow_redirects(url, opts)
            .await
            .map_err(|e| FetchError::Msg(format!("fetch direto: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_url_de_sitemap_xml() {
        assert!(is_sitemap_xml_url(
            "https://vaqueirofilmes.com/sitemap_index.xml"
        ));
        assert!(is_sitemap_xml_url(
            "https://vaqueirofilmes.com/movie-sitemap1.XML"
        ));
        // Query não entra no path: o sufixo `.xml` continua valendo.
        assert!(is_sitemap_xml_url(
            "https://vaqueirofilmes.com/sitemap_index.xml?from=cf"
        ));
        assert!(!is_sitemap_xml_url("https://vaqueirofilmes.com/"));
        assert!(!is_sitemap_xml_url(
            "https://vaqueirofilmes.com/filme/exemplo-2024/"
        ));
        assert!(!is_sitemap_xml_url(
            "https://vaqueirofilmes.com/sitemap_index.xml.gz"
        ));
        assert!(!is_sitemap_xml_url("nao-e-url"));
    }

    #[test]
    fn origem_html_preserva_host_e_esquema() {
        assert_eq!(
            origin_html_url("https://vaqueirofilmes.com/sitemap_index.xml").as_deref(),
            Some("https://vaqueirofilmes.com/")
        );
        assert_eq!(
            origin_html_url("https://vaqueirofilmes.com:8443/a.xml").as_deref(),
            Some("https://vaqueirofilmes.com:8443/")
        );
        assert!(origin_html_url("nao-e-url").is_none());
    }

    #[test]
    fn flare_da_homepage_fora_do_host_nao_aquece() {
        assert!(flare_stayed_on_site(
            "https://vaqueirofilmes.com/",
            "https://vaqueirofilmes.com/"
        ));
        assert!(flare_stayed_on_site(
            "https://redetorrent.xyz/",
            "https://www.redetorrent.xyz/"
        ));
        // Medido 2026-12-29: homepage/page/1 do Rede termina em anúncio.
        assert!(!flare_stayed_on_site(
            "https://redetorrent.xyz/",
            "https://altgirls.cam/"
        ));
        assert!(!flare_stayed_on_site("https://redetorrent.xyz/", ""));
    }

    #[test]
    fn corpo_util_aceita_xml_e_recusa_desafio() {
        let xml = r#"<?xml version="1.0"?><sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><sitemap><loc>https://vaqueirofilmes.com/movie-sitemap1.xml</loc></sitemap></sitemapindex>"#;
        assert!(sitemap_body_is_useful(xml));
        let viewer = r#"<html><head><style id="xml-viewer-style"></style></head><body><loc>https://www.redetorrent.xyz/movies-sitemap.xml</loc></body></html>"#;
        assert!(sitemap_body_is_useful(viewer));
        let desafio = "<html><title>Just a moment...</title></html>";
        assert!(!sitemap_body_is_useful(desafio));
    }
}
