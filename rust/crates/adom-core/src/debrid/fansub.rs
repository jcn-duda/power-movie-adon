//! Pack de fansub numerado sem temporada: `[grupo] Título - 09 [BD 1080p].mkv`.
//!
//! Medido na VPS em 2026-12-28: dois packs de "Kusuriya no Hitorigoto" prontos
//! na TorBox davam `EpisodePick` em TODOS os episódios (31 plays em 404), porque
//! o número solto só vale com a temporada declarada.
//!
//! Divergência proposital do TS do `esm`, e estreita: só roda onde a escolha já
//! ia falhar sem prova. Sem marcador, o número só pode ser da temporada 1 — a 2
//! seria chute, e tocar o episódio errado é pior que recusar.

use std::sync::OnceLock;

use fancy_regex::Regex;

use super::text::{base_name, compile, is_extra, js_size};
use super::DebridFile;
use crate::br_origin::js_canon;

/// Um arquivo `[grupo] Título - NN(vR)`.
struct Numbered<'a> {
    file: &'a DebridFile,
    title: String,
    number: i64,
    revision: i64,
}

/// Dois a quatro dígitos: o fansub preenche com zero, e `- 9` é ambíguo. O que
/// vem depois barra faixa (`01-12`), episódio e meio (`12.5`) e `1080p`.
fn numbered_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        compile(
            r"^\[[^\]]+\][__SP__]*(.+?)[__SP__]+-[__SP__]+([0-9]{2,4})(?:V([0-9]{1,2}))?(?=[__SP__]|\[|\(|\.[A-Z0-9]{2,4}$)",
        )
    })
}

/// Título que já é de outra temporada ou parte: `Título 2`, `Título II`,
/// `Título 2nd Season`, `Título Part 2`. O número do arquivo não é da 1ª.
fn sequel_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        compile(r"(?:(?<![A-Z0-9])(?:[0-9]{1,2}|II|III|IV|V|VI)$|(?<![A-Z])(?:SEASON|PART|COUR|FINAL|TEMPORADA|PARTE)(?![A-Z]))")
    })
}

fn parse(file: &DebridFile) -> Option<Numbered<'_>> {
    let name = js_canon(&base_name(&file.path).replace('_', " "));
    let caps = numbered_re().captures(&name).ok()??;
    let number = |i: usize| caps.get(i).and_then(|m| m.as_str().parse::<i64>().ok());
    Some(Numbered {
        file,
        title: caps.get(1)?.as_str().trim().to_string(),
        number: number(2)?,
        revision: number(3).unwrap_or(1),
    })
}

/// O episódio pedido no pack numerado, ou `None` se a prova não fecha: título
/// único entre os arquivos, sem marca de continuação, e 2+ números distintos.
pub(super) fn pick_fansub_numbered<'a>(
    videos: &[&'a DebridFile],
    season: i64,
    episode: i64,
) -> Option<&'a DebridFile> {
    if season != 1 {
        return None;
    }
    let numbered: Vec<Numbered<'a>> = videos
        .iter()
        .copied()
        .filter(|file| !is_extra(&file.path))
        .filter_map(parse)
        .collect();
    let first = numbered.first()?;
    let one_title = numbered.iter().all(|item| item.title == first.title);
    let many_numbers = numbered.iter().any(|item| item.number != first.number);
    if !one_title || !many_numbers || sequel_re().is_match(&first.title).unwrap_or(true) {
        return None;
    }
    // Reupload corrigido (`01v2`) vence o original; empate fica com o maior.
    numbered
        .iter()
        .filter(|item| item.number == episode)
        .reduce(|best, next| {
            let newer = next.revision > best.revision;
            let bigger =
                next.revision == best.revision && js_size(next.file.size) > js_size(best.file.size);
            if newer || bigger {
                next
            } else {
                best
            }
        })
        .map(|item| item.file)
}
