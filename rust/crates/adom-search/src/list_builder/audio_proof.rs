//! Prova de áudio do stream — o trecho de `toStremioStream`
//! (`src/utils/search-names.ts`) que decide chip, `_dubbed` e `_dubClaim`.
//!
//! O título do post é PROMESSA; só a prova de ARQUIVO (`provenAudio` /
//! `provenName`, gravada pelo play no índice e anexada pelo Node em
//! `applyFileEvidence`) vira dublado e chip DUB/DUAL/NAC. Sem prova o chip some
//! (o rótulo BR fica) e o título só conta como promessa (`dub_claim`), que o
//! `dn=` de cena EN do próprio torrent ainda pode anular.

use adom_core::{
    audio_from_title, dn_contradicts_dub_claim, dual_with_only_repeated_no, en_scene_mirror_title,
    explicit_pt_audio, foreign_lang_named_for_bucket, has_pt_signs, looks_pt_br, normalize_title,
    pt_title_dual_marks, russian_dub_dn, scene_dual_anime, strong_en_scene_mark, PtTitleDualItem,
    PtTitleDualTitles,
};

use crate::raw_item::RawItem;

/// Marca `pt_title_dual` no lote ANTES do build — a decisão é do núcleo
/// (`adom_core::pt_title_dual`), com os títulos da obra que o orquestrador
/// recebeu em `/internal/search/meta`.
///
/// É o consumo IN-PROCESS: o build não depende do flag que a rota de coleta
/// anexou ao item. Mantém uma marca já presente (o TS só adiciona `true`) e não
/// toca em nada quando não há contexto (`titles` ausente/sem `pt` o núcleo já
/// recusa).
pub fn apply_pt_title_dual(items: &mut [RawItem], titles: Option<&PtTitleDualTitles>) {
    let Some(titles) = titles else {
        return;
    };
    let marks = {
        let inputs: Vec<PtTitleDualItem<'_>> = items
            .iter()
            .map(|item| PtTitleDualItem {
                title: item.title.as_deref(),
                title_pascal: item.title_pascal.as_deref(),
                is_br: item.is_br,
                lied: item.lied,
            })
            .collect();
        pt_title_dual_marks(&inputs, Some(titles))
    };
    for (item, marked) in items.iter_mut().zip(marks) {
        if marked {
            item.pt_title_dual = true;
        }
    }
}

/// Marca [`RawItem::pt_original_work`] no lote quando o título ORIGINAL da obra
/// é o português e difere do inglês ("Ainda Estou Aqui" × "I'm Still Here"):
/// produção nacional. "Bad Monkey" (original = en) não marca.
///
/// O inverso vira [`RawItem::en_original_work`]: original igual ao inglês e
/// diferente do português ("I Play Rocky" × "Eu Sou o Rocky"). Obra nacional de
/// título único ("Tim Maia") não marca nenhum dos dois.
pub fn apply_pt_original_work(items: &mut [RawItem], titles: Option<&PtTitleDualTitles>) {
    let Some(titles) = titles else {
        return;
    };
    let norm = |t: &Option<String>| t.as_deref().map(normalize_title).unwrap_or_default();
    let (original, pt, en) = (norm(&titles.original), norm(&titles.pt), norm(&titles.en));
    if original.is_empty() || pt.is_empty() || (original == pt) == (original == en) {
        return;
    }
    for item in items.iter_mut() {
        item.pt_original_work = original == pt;
        item.en_original_work = original == en;
    }
}

/// Origem BR do stream (`isBr` do `toStremioStream`): título PT (acento,
/// vocabulário ou `ptTitleDual`) prova sozinho; o flag do indexer só vale se o
/// título não for o nome de cena EN intacto — agregador BR republica magnet
/// gringo ("Barbie (2023) 1080p WEBRip [YTS.MX]") e o flag dava vaga BR a ele.
///
/// O `dn=` de tracker russo (`russian_dub_dn`) veta ANTES do título: o post BR
/// "The Cycle [1080p WEB-DL LEGENDADO]" carregava `The.Cycle.2026.D.WEB-DL`, e o
/// "LEGENDADO" do post provava BR para um arquivo sem nada em PT. Só a prova de
/// arquivo (dublado medido no play) passa por cima do `dn`. O item do índice
/// não tem magnet: o `dn` dele vem do acervo (`origin_dn`) — o Apache é
/// index-only e era justamente por ali que a The Cycle russa chegava.
pub fn origin_is_br(item: &RawItem, title: &str, audit: &AudioAudit) -> bool {
    let proven_pt = item.proven_audio.as_deref().is_some_and(is_dub_label);
    let origin_dn = item.origin_dn();
    if !proven_pt && russian_dub_dn(&origin_dn) {
        return false;
    }
    let pt: Vec<&str> = audit.pt_markers.iter().map(String::as_str).collect();
    let en: Vec<&str> = audit.en_groups.iter().map(String::as_str).collect();
    if !proven_pt && en_scene_dn_vetoes_br(item, title, &origin_dn, &pt, &en, audit.enabled) {
        return false;
    }
    if item.pt_title_dual || looks_pt_br(title) {
        return true;
    }
    // `bank_br_dub`: o acervo viu este hash num post BR dublado; o veto de
    // espelho de cena EN abaixo vale igual.
    if !item.is_br && !item.bank_br_dub {
        return false;
    }
    if !proven_pt && scene_dual_anime(title) {
        return false;
    }
    // Flag gravado quando o `no` japonês contava como português (2026-12-28).
    if !proven_pt && !from_br_site(item) && dual_with_only_repeated_no(title) {
        return false;
    }
    !en_scene_mirror_title(title, &pt, &en)
}

/// Sites BR de verdade, pelo id ou rótulo do card. O Mico fica de fora de
/// propósito: ele republica os animes do Nyaa.
const BR_SITES: &[&str] = &[
    "apache",
    "bludv",
    "comando",
    "hdr",
    "nerdfilmes",
    "redetorrent",
    "torrentdosfilmes",
    "vaca",
];

fn from_br_site(item: &RawItem) -> bool {
    let names = item
        .indexer
        .iter()
        .chain(&item.tracker)
        .chain(&item.sources);
    names
        .map(|name| name.to_ascii_lowercase().replace(' ', ""))
        .any(|name| BR_SITES.iter().any(|site| name.contains(site)))
}

/// Grupos cujo rip guarda só a faixa ORIGINAL e que os sites BR usam como fonte
/// de filme nacional: "Ainda Estou Aqui", "Tim Maia", "Carga Máxima"… vêm do YTS com
/// áudio português. Medido no magnets.db (2026-12-21): 87 dos 91 vetos em obra
/// brasileira eram YTS/YIFY; o espelho gringo desses grupos ainda cai no play.
const ORIGINAL_AUDIO_GROUPS: &[&str] = &["yts", "yify"];

/// Veto de origem BR pelo `dn=` de cena EN, irmão do `russian_dub_dn`. O
/// NerdFilmes publicou "Bad Monkey 1ª Temporada E01 [1080p DUBLADO]" com os
/// magnets `…-FLUX[TGx]`, `…-NTb[TGx]` e `…-ETHEL[TGx]` (2026-12-21): o título
/// do post provava BR, os três ganhavam vaga reservada e só caíam um a um, no
/// play, como `dub_lie`. Critério do play (`dn_contradicts_dub_claim`: grupo de
/// cena sem marcador PT; REMUX fora), com as exceções medidas no magnets.db
/// (1.509 de 178.873 releases BR vetadas; 3 com prova de áudio estrangeiro no
/// arquivo, nenhuma com prova de PT):
/// - só contradiz quem PROMETE dublado, pelo título ou pelo acervo
///   (`bank_br_dub` — o espelho do TPB, com título EN truncado, herdava o BR
///   por ali e liderava a lista);
/// - LEGENDADO ou NACIONAL escritos no título preservam: o áudio inglês é o
///   anunciado, ou o original é português (398 "Dual Audio … [LEGENDADO]");
/// - obra nacional, `dn` com sinal de português e grupo de áudio original
///   (YTS/YIFY) preservam — menos em obra de original inglês, onde o rip YTS é
///   o áudio inglês: "Eu Sou o Rocky (2026)" do NerdFilmes era o `-YTS` gringo
///   e abria a lista como BR (2026-12-28), sem nem prometer dublado — por isso
///   o YTS dispensa a promessa e os outros grupos não (virar global com 1
///   seeder tiraria 767 posts de quem usa P2P). O `dn` com domínio de site que
///   reempacota ("VAMOSTORRENT.COM", "HIDRATORRENTS.ORG") preserva. Simulado em 219.761 releases BR do acervo: nenhuma
///   obra nacional perde a origem.
fn en_scene_dn_vetoes_br(
    item: &RawItem,
    title: &str,
    dn: &str,
    pt: &[&str],
    en: &[&str],
    enabled: bool,
) -> bool {
    if item.pt_original_work || has_pt_signs(dn) {
        return false;
    }
    let group = strong_en_scene_mark(dn, pt, en);
    let is_yts = group.is_some_and(|g| ORIGINAL_AUDIO_GROUPS.contains(&g));
    // Domínio no `dn` = site que reempacota, pode ter trocado o áudio.
    let dn_lower = dn.to_ascii_lowercase();
    let repacked = ["torrent", ".com", ".org", ".net"]
        .iter()
        .any(|mark| dn_lower.contains(mark));
    let foreign_yts = is_yts && item.en_original_work && !repacked;
    if !(is_dub_label(audio_from_title(title)) || item.bank_br_dub || foreign_yts) {
        return false;
    }
    let normalized = normalize_title(title);
    let announces_original = normalized
        .split(' ')
        .any(|t| matches!(t, "legendado" | "legendada" | "nacional"));
    if announces_original || !dn_contradicts_dub_claim(dn, enabled, pt, en) {
        return false;
    }
    foreign_yts || !is_yts
}

/// `config.audioAudit` do Node (`src/config/audit.ts`): mesmas listas e o
/// mesmo kill-switch `AUDIO_AUDIT`.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioAudit {
    pub enabled: bool,
    pub pt_markers: Vec<String>,
    pub en_groups: Vec<String>,
}

const PT_MARKERS: &str =
    "dublado,dublada,dublagem,dubbed,dual audio,dual,pt br,ptbr,portugues,portuguese,nacional,fleg";
const EN_GROUPS: &str = "rarbg,killers,ettv,afm72,tovar,evo,megusta,galaxyrg,glxrc,yts,fgt,ntb,roarb,oxy,bae,drs,huzzah,tgx,ethel,yify";

fn csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

impl Default for AudioAudit {
    fn default() -> Self {
        AudioAudit {
            enabled: true,
            pt_markers: csv(PT_MARKERS),
            en_groups: csv(EN_GROUPS),
        }
    }
}

impl AudioAudit {
    /// Valores crus do env (`AUDIO_AUDIT`, `AUDIO_AUDIT_PT_MARKERS`,
    /// `AUDIO_AUDIT_EN_GROUPS`); ausente ou vazio cai no default do Node.
    pub fn from_env_values(enabled: Option<&str>, pt: Option<&str>, en: Option<&str>) -> Self {
        let mut audit = AudioAudit::default();
        if let Some(raw) = enabled {
            audit.enabled = raw.trim() == "true";
        }
        if let Some(raw) = pt.filter(|s| !s.trim().is_empty()) {
            audit.pt_markers = csv(raw);
        }
        if let Some(raw) = en.filter(|s| !s.trim().is_empty()) {
            audit.en_groups = csv(raw);
        }
        audit
    }
}

/// Veredito de áudio de UM item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioProof {
    /// Áudio da coluna do nome (`audioForChip`): DUB/DUAL/NAC só com prova.
    pub chip_audio: String,
    /// `_dubbed`: só prova POSITIVA de arquivo, e nunca com mentira provada.
    pub dubbed: bool,
    /// `_dubClaim`: promessa do post que nenhuma evidência contradiz.
    pub dub_claim: bool,
    /// Promessa CRUA do título, antes de qualquer contradição. `_bankDub` exige
    /// que ela NÃO exista: com promessa, o `_dubClaim` já cobre o item.
    pub title_claim: bool,
    /// Contradição da promessa por prova de arquivo ou `dn=` de cena EN.
    pub claim_contradicted: bool,
    /// `_bankDub`: evidência `dubbed=1` gravada pelo classificador da captura,
    /// exclusiva da reserva 📦 BR e com as MESMAS guardas do claim (sem
    /// promessa do título, contradição de áudio, origem-da-conta ou mentira).
    /// Chip e `_dubbed` (prova de arquivo) não mudam.
    pub bank_dub: bool,
}

fn is_dub_label(audio: &str) -> bool {
    matches!(audio, "Dublado" | "Dual" | "Nacional")
}

pub fn audio_proof(item: &RawItem, title: &str, is_br: bool, audit: &AudioAudit) -> AudioProof {
    let title_audio = audio_from_title(title);
    let proven = item.proven_audio.as_deref();
    // Prova vazia (release EN) é veredito sobre DUBLADO, não sobre o rótulo:
    // "Legendado" no título concorda com ela e fica.
    let audio = match proven {
        Some(p) if !p.is_empty() => p.to_string(),
        Some(_) if title_audio == "Legendado" => "Legendado".to_string(),
        Some(_) => String::new(),
        None => title_audio.to_string(),
    };
    // `brOriginOnly` nunca promete: origem não prova áudio.
    let title_claim = if item.br_origin_only {
        false
    } else if is_br {
        is_dub_label(title_audio) && !(title_audio == "Dual" && scene_dual_anime(title))
    } else {
        explicit_pt_audio(title)
    };
    let positive_proof = match proven {
        Some(p) => is_dub_label(p),
        None => item.proven_name.as_deref().is_some_and(explicit_pt_audio),
    };
    // O `dn=` do magnet é lido nos DOIS caminhos de áudio: contradição do claim
    // e a guarda de texto do `_bankDub` (título/dn dizendo LEGENDADO ou idioma
    // estrangeiro).
    let dn = item.dn();
    let claim_contradicted = match proven {
        Some(p) => !is_dub_label(p),
        None => {
            let pt: Vec<&str> = audit.pt_markers.iter().map(String::as_str).collect();
            let en: Vec<&str> = audit.en_groups.iter().map(String::as_str).collect();
            dn_contradicts_dub_claim(&dn, audit.enabled, &pt, &en)
        }
    };
    // O banco guarda CLASSIFICAÇÃO da captura, não prova medida: LEGENDADO
    // explícito ou idioma estrangeiro nomeado sem PT explícito veta a marca.
    // DUAL+LEGENDADO é faixa dupla (`audio_from_title` devolve Dual), não veto.
    let has_explicit_pt_text = explicit_pt_audio(title) || explicit_pt_audio(&dn);
    let bank_audio_contradicted = title_audio == "Legendado"
        || audio_from_title(&dn) == "Legendado"
        || (!has_explicit_pt_text
            && (foreign_lang_named_for_bucket(title) || foreign_lang_named_for_bucket(&dn)));
    let chip_audio = if positive_proof || !is_dub_label(&audio) {
        audio
    } else {
        String::new()
    };
    // Reserva 📦 com `dubbed=1`, ou item vivo cujo hash o acervo grava como
    // BR dublado (`bank_br_dub`): mesmas guardas nos dois.
    let bank_marked = item.bank_br_dub
        || (item.from_fallback
            && item
                .extra
                .get("dubbed")
                .and_then(|value| value.as_bool())
                .unwrap_or(false));
    let bank_dub = bank_marked
        && is_br
        && !item.br_origin_only
        && !title_claim
        && !claim_contradicted
        && !bank_audio_contradicted
        && !item.lied;
    AudioProof {
        chip_audio,
        dubbed: positive_proof && !item.lied,
        dub_claim: title_claim && !claim_contradicted && !item.lied,
        title_claim,
        claim_contradicted,
        bank_dub,
    }
}

#[cfg(test)]
#[path = "audio_proof_scene_tests.rs"]
mod audio_proof_scene_tests;
#[cfg(test)]
#[path = "audio_proof_tests.rs"]
mod audio_proof_tests;
