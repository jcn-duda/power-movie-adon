//! Porte de `hasPtSigns` e `brOriginMark` (`src/utils/br-origin.ts`), o
//! predicado de origem BR que protege acervo na limpeza da conta.
//!
//! O `/i` do JS (sem `u`) não é o case folding do Unicode. Ele compara
//! `Canonicalize(c)`: a maiúscula de um caractere, exceto quando a maiúscula é
//! ASCII e o original não é (assim `ſ` e `ı` NÃO casam com `s` e `i`). Por isso
//! o texto passa por `js_canon` e os padrões são escritos em maiúscula, sem
//! `(?i)`. Os `\b` são ASCII (`(?-u:\b)`), como no JS.

use std::sync::OnceLock;

use regex::Regex;

/// `Canonicalize` do JS sem a flag `u`, aplicado caractere a caractere.
pub(crate) fn js_canon(text: &str) -> String {
    // ASCII sobe para ASCII de um char só: a guarda abaixo nunca se aplica.
    if text.is_ascii() {
        return text.to_ascii_uppercase();
    }
    text.chars()
        .map(|c| {
            let mut up = c.to_uppercase();
            match (up.next(), up.next()) {
                (Some(u), None) if !((c as u32) >= 128 && (u as u32) < 128) => u,
                _ => c,
            }
        })
        .collect()
}

fn compile(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("padrão de origem BR compila"))
}

// `/[ãõ]/i` e `/ç/i`: acento de pt-BR, em maiúscula depois do canon.
fn accent_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(&RE, "[ÃÕÇ]")
}

// `PT_VOCAB`: vocabulário de post BR, com fronteira ASCII.
fn pt_vocab_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(
        &RE,
        "(?-u:\\b)(TEMPORADAS?|EPIS[OÓ]DIOS?|DUBLAD[OA]S?|DUBLAGEM|NACIONAL|COMPLET[OA]S?|COLE[CÇ][AÃ]O|VERS[OÕ]ES?|ESTENDID[OA]S?|GUERRA|MUNDIAL|ESTREIA|CAP[IÍ]TULOS?|CAMINHO|CIDADE|NOITE|VINGAN[CÇ]A|CORA[CÇ][AÃ]O|PAIX[AÃ]O|F[UÚ]RIA|SELVAGEM|ASSASSINO|ASSASSINA|MALDI[CÇ][AÃ]O)(?-u:\\b)",
    )
}

// `PT_STOP_TWO`: preposições e artigos. Precisa de 2 ocorrências.
fn pt_stop_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(
        &RE,
        "(?-u:\\b)(DAS?|DE|DOS?|N[AO]S?|UMAS?|PARA|COM|ENTRE|SOBRE|ATR[AÁ]S)(?-u:\\b)",
    )
}

// `BR_MARK` do ranking, e `BR_SITE_MARKS` da limpeza (acrescenta os dois
// domínios de The Pirate Filmes). As fronteiras de `bthd` ficam iguais.
const BR_MARK_ALTERNATION: &str = "COMANDOTORRENTS|BLUDV|NERDFILMES|TORRENTDOSFILMES|WOLVERDON|ANDRETPF|LAPUMIA|MEGATORRENTS|HDTORRENT|TORRENTBR|(?:^|[^A-Z0-9])BTHD(?:$|[^A-Z0-9])";

fn br_mark_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(&RE, &format!("(?:{BR_MARK_ALTERNATION})"))
}

fn br_site_marks_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(
        &RE,
        &format!("(?:{BR_MARK_ALTERNATION}|THEPIRATEFILMES|PIRATEFILMES)"),
    )
}

// `/\bfilmes?\b/i` da limpeza.
fn filmes_word_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(&RE, "(?-u:\\b)FILMES?(?-u:\\b)")
}

/// `hasPtSigns`: sinal de português no título, sem marca de áudio.
pub fn has_pt_signs(title: &str) -> bool {
    has_pt_signs_canon(&js_canon(title))
}

/// `has_pt_signs` sobre o `js_canon` do título, já calculado.
pub(crate) fn has_pt_signs_canon(t: &str) -> bool {
    accent_re().is_match(t)
        || pt_vocab_re().is_match(t)
        || pt_stop_re().find_iter(t).count() >= 2
        || br_mark_re().is_match(t)
}

// Contexto francês. `Ç` e as preposições também são franceses ("Le Garçon",
// "Leçons de vie", "Française"), e no `looks_pt_br` o sinal PT PROMOVE a
// release (`_br` + `_dubbed` + vaga + autofetch).
fn fr_context_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(
        &RE,
        "(?-u:\\b)(LE|LES|DU|DES|UNE|ET|AUX?|AVEC|DANS|SUR|VF[FIQ2]?|VOSTFR|TRUEFRENCH|FRENCH|FRAN[CÇ]AISE?)(?-u:\\b)|[ÈËÎÏÛÙŒ]",
    )
}

// Contexto espanhol. "Temporada", "Completa", "Capítulo" e "Versión" também
// são espanhóis, e o `Dual` dos sites de Espanha (Wolfmax4k, AtomoHD, pctnew)
// é castelhano + inglês: "Tulsa King - Temporada 1 [WEB-DL 1080p][Cap.101]
// [Dual DDP5.1 + Subs]" saía como BR dublado (medido em 2026-12-15).
fn es_context_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(
        &RE,
        "(?-u:\\b)(CASTELLANO|ESPA[NÑ]OL|LATINO|VOSE|CAP\\.? ?[0-9]{3,4})(?-u:\\b)|Ñ|ATOMOHD|PCTNEW|PCTRELOAD|PCTMIX|NEWPCT|WOLFMAX|DESCARGAS2020|DONTORRENT|MEJORTORRENT|ELITETORRENT",
    )
}

// Vocabulário que só o português tem (o espanhol diz "doblado"/"doblaje").
fn pt_only_vocab_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(&RE, "(?-u:\\b)(DUBLAD[OA]S?|DUBLAGEM)(?-u:\\b)")
}

/// Sinal PT para o caso `Dual` do `looks_pt_br`, que PROMOVE a release a BR
/// dublada. Mais estreito que `has_pt_signs`, que absolve na limpeza e não
/// pode encolher: Ã/Õ e site BR valem sempre; o vocabulário PT só fora de
/// contexto espanhol (lá só o que não é espanhol); `Ç` e as preposições só
/// fora de contexto francês e espanhol.
pub(crate) fn has_pt_signs_for_dual(title: &str) -> bool {
    let t = js_canon(title);
    let strong = |c: char| c == 'Ã' || c == 'Õ';
    if t.contains(strong) || br_mark_re().is_match(&t) {
        return true;
    }
    if es_context_re().is_match(&t) {
        return pt_only_vocab_re().is_match(&t);
    }
    if pt_vocab_re().is_match(&t) {
        return true;
    }
    if fr_context_re().is_match(&t) {
        return false;
    }
    t.contains('Ç') || pt_stops_prove_pt(&t)
}

/// Duas preposições bastam, menos quando TODAS são `NO`: em anime é a partícula
/// japonesa ("Chinmoku no Majo no Kakushigoto") e em inglês é "não" ("No Way
/// Home [No LOGO]"). Medido no magnets.db em 2026-12-28: 145 releases `Dual`
/// viravam BR só por isso. `DE`/`NA` seguem contando: tirá-los mexeria em
/// título PT de verdade.
fn pt_stops_prove_pt(t: &str) -> bool {
    let (mut total, mut only_no) = (0usize, true);
    for found in pt_stop_re().find_iter(t) {
        total += 1;
        only_no &= found.as_str() == "NO";
    }
    total >= 2 && !only_no
}

/// `brOriginMark`: origem BR pelo nome, para NÃO apagar. Marca de site, a
/// palavra "filme(s)" ou qualquer sinal de `hasPtSigns`.
pub fn br_origin_mark(title: &str) -> bool {
    let t = js_canon(title);
    br_origin_mark_canon(&t, has_pt_signs_canon(&t))
}

/// `br_origin_mark` sobre o `js_canon` do título, com o `has_pt_signs` dele.
pub(crate) fn br_origin_mark_canon(t: &str, has_pt_signs: bool) -> bool {
    br_site_marks_re().is_match(t) || filmes_word_re().is_match(t) || has_pt_signs
}

fn scene_dual_audio_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(&RE, "(?-u:\\b)DUAL[-_ ]+AUDIO(?-u:\\b)")
}

fn scene_multi_subs_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(&RE, "(?-u:\\b)MULTI[-_ ]+SUBS?(?-u:\\b)")
}

fn scene_multi_audio_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(&RE, "(?-u:\\b)MULTI(?:[-_ ]*AUDIO)?(?-u:\\b)")
}

// Preposições/artigos PT excluindo `DE`/`NO`/`NA` soltos, que colidem com as
// partículas romaji japonesas (`Kuro no Tsuki - Tsuki no Saidan`, `JoJo no
// Kimyou na Bouken`, `Nazotoki wa Dinner no Ato de`) nos títulos da CR/Nyaa.
fn pt_stop_non_romaji_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    compile(
        &RE,
        "(?-u:\\b)(DAS?|DOS?|N[AO]S|UMAS?|PARA|COM|ENTRE|SOBRE|ATR[AÁ]S)(?-u:\\b)",
    )
}

/// Anime de cena JA+EN republicado com a anotação inglesa de faixas
/// (`Dual-Audio`/`Dual Audio` + `Multi-Subs`/`Multi Subs`) e sem sinal de
/// português. `MULTi`/`Multi-Audio` fica de fora (inclusive `Multi-Audio /
/// Dual-Audio`): release da CR com várias faixas pode trazer pt-BR de verdade.
pub fn scene_dual_anime(title: &str) -> bool {
    let t = js_canon(title);
    if !scene_dual_audio_re().is_match(&t) || !scene_multi_subs_re().is_match(&t) {
        return false;
    }
    let without_subs = scene_multi_subs_re().replace_all(&t, " ");
    if scene_multi_audio_re().is_match(&without_subs) {
        return false;
    }
    let pt_signs = accent_re().is_match(&t)
        || pt_vocab_re().is_match(&t)
        || pt_stop_non_romaji_re().find_iter(&t).count() >= 2
        || br_site_marks_re().is_match(&t)
        || filmes_word_re().is_match(&t);
    !pt_signs && !crate::pt_audio_guards::explicit_pt_audio(title)
}

/// `Dual` cujo único "português" é o `no` repetido (ver [`pt_stops_prove_pt`]).
/// A captura gravou `is_br` nessas releases antes da correção e a marca do
/// acervo e do índice só sobe: quem lê o flag precisa desmenti-lo pelo título.
/// `MULTi` fica de fora, como em [`scene_dual_anime`].
pub fn dual_with_only_repeated_no(title: &str) -> bool {
    let t = js_canon(title);
    let without_subs = scene_multi_subs_re().replace_all(&t, " ");
    t.contains("DUAL")
        && pt_stop_re().find_iter(&t).count() >= 2
        && !pt_stops_prove_pt(&t)
        && !scene_multi_audio_re().is_match(&without_subs)
        && !accent_re().is_match(&t)
        && !pt_vocab_re().is_match(&t)
        && !br_site_marks_re().is_match(&t)
        && !filmes_word_re().is_match(&t)
        && !crate::pt_audio_guards::explicit_pt_audio(title)
}

#[cfg(test)]
mod tests {
    use super::scene_dual_anime;

    #[test]
    fn scene_dual_anime_detecta_ja_en_mesmo_com_romaji_e_poupa_pt_e_multi() {
        assert!(scene_dual_anime(
            "JUJUTSU KAISEN S03E01 1080p CR WEB-DL DUAL AAC2.0 H 264 -VARYG (Dual-Audio, Multi-Subs)"
        ));
        // Romaji com partículas `no`/`na`/`de` (DARK MOON, JoJo, Dinner Table Detective):
        assert!(scene_dual_anime(
            "DARK MOON THE BLOOD ALTAR S01E11 1080p CR WEB-DL DUAL AAC2.0 H 264-VARYG (DARK MOON: Kuro no Tsuki - Tsuki no Saidan, Dual-Audio, Multi-Subs)"
        ));
        assert!(scene_dual_anime(
            "[ToonsHub] JoJos Bizarre Adventure S06E01 1080p NF WEB-DL DUAL AAC2.0 H.264 (Steel Ball Run: JoJo no Kimyou na Bouken, Dual-Audio, Multi-Subs)"
        ));
        assert!(scene_dual_anime(
            "The Dinner Table Detective S01E03 1080p AMZN WEB-DL DDP2.0 H 264-VARYG (Nazotoki wa Dinner no Ato de, Dual-Audio, Multi-Subs)"
        ));
        // MULTi / Multi-Audio pode trazer faixa pt-BR (mesmo junto com `/ Dual-Audio`): fica fora.
        assert!(!scene_dual_anime(
            "JUJUTSU KAISEN S03E01 1080p CR WEB-DL MULTi AAC2.0 H 264 -VARYG (Multi-Audio, Multi-Subs)"
        ));
        assert!(!scene_dual_anime(
            "JoJos Bizarre Adventure (2012) S06E01 1080p NF WEB-DL MULTi AAC2.0 AV1 (Multi-Audio / Dual-Audio, Multi-Subs) [Trix]"
        ));
        // BluDV DUAL legítimo e título com sinal/marca PT ficam fora.
        assert!(!scene_dual_anime(
            "Coração.Selvagem.2026.WEB-DL.1080p.x264.DUAL.5.1-STARCKFILMES"
        ));
        assert!(!scene_dual_anime(
            "Anime S01E01 1080p PT-BR (Dual-Audio, Multi-Subs)"
        ));
    }
}
