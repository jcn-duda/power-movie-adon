//! Segundo nome BR depois da barra: "A Hora do Lobisomem / Bala de Prata (1985)".
//!
//! Os sites BR (HDR, Apache) publicam o filme com os DOIS títulos que ele teve
//! no Brasil, separados por " / ". Quando o segundo não é nome conhecido da obra
//! (o TMDB lista "Bala de Prata" como título BR, mas a trava de apelidos o
//! descarta por não dividir palavra com o canônico), o portão de precisão o lê
//! como conteúdo estranho e o release dublado some. Medido em 2026-12-14:
//! Silver Bullet (tt0090021) perdia os três dublados do HDR/Apache, e
//! "Um Guarda-Florestal / Na Mira (2023)" caía do mesmo jeito.
//!
//! A variante tira o trecho entre a barra e o primeiro `(`/`[` e o release é
//! julgado de novo. Ela só ACRESCENTA (o chamador a tenta quando o original
//! reprova) e só nasce com prova:
//! - filme (em série o trecho depois da barra carrega o episódio: "… / E07");
//! - uma barra só, e o segundo nome sem dígito ("Filme 2", ano, "5.1" ficam);
//! - o segundo nome não divide palavra significativa com o primeiro — pack
//!   "Matrix / Matrix Reloaded" não vira "Matrix";
//! - o ano está no título: com a barra o nome sozinho prova pouco, e a régua de
//!   ano confere o ano contra o catálogo.
//!
//! Divergência proposital do TS do `esm` (o oráculo não tem a variante).

use crate::matching_tokens::is_year_token;
use crate::matching_vocabulary::{leading_articles, title_tokens};

/// Separador que os sites BR usam entre os dois títulos.
const SEPARATOR: &str = " / ";

/// Palavra que identifica um nome: mais de 2 letras, fora dos artigos.
fn significant(tokens: &[String]) -> Vec<&str> {
    tokens
        .iter()
        .map(String::as_str)
        .filter(|t| t.chars().count() > 2 && !leading_articles().contains(*t))
        .collect()
}

/// O título sem o segundo nome, ou `None` quando a forma não se aplica.
pub(crate) fn alt_title_variant(title: &str, is_series: bool) -> Option<String> {
    if is_series {
        return None;
    }
    let (head, rest) = title.split_once(SEPARATOR)?;
    if rest.contains(SEPARATOR) {
        return None;
    }
    let cut = rest.find(['(', '['])?;
    let (alt, tail) = rest.split_at(cut);
    let head = head.trim_end();
    let alt = alt.trim();
    if head.is_empty() || alt.is_empty() || alt.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let head_tokens = title_tokens(head);
    let alt_tokens = title_tokens(alt);
    let head_words = significant(&head_tokens);
    let alt_words = significant(&alt_tokens);
    if head_words.is_empty() || alt_words.is_empty() {
        return None;
    }
    if alt_words.iter().any(|w| head_words.contains(w)) {
        return None;
    }
    let variant = format!("{head} {tail}");
    title_tokens(&variant)
        .iter()
        .any(|t| is_year_token(t))
        .then_some(variant)
}

#[cfg(test)]
#[path = "br_title_alt_tests.rs"]
mod br_title_alt_tests;
