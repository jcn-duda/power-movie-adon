//! Faixa paralela NZB (Usenet): não passa por dedupe-por-hash, davail,
//! magnetdb, autofetch, índice nem reserva de vagas BR.

use std::collections::HashSet;

use adom_core::{
    decode_entities, filter_relevant_raw, filter_series_episode, normalize_title, sort_and_limit,
    RankingStream, RelevanceQuery, RelevanceSettings, SortInput, SortOptions, StreamDisplayConfig,
};

use crate::raw_item::RawItem;

use super::helpers::to_stream_item;
use super::stream_map::map_stream;
use super::types::{BuildContext, BuildOptions, BuiltStream, DebridCheck};

pub(super) fn build_nzb_streams(
    nzb_raw: &[RawItem],
    ctx: &BuildContext,
    opts: &BuildOptions,
    display: &StreamDisplayConfig,
) -> Vec<BuiltStream> {
    if nzb_raw.is_empty() || opts.nzb_max_results == 0 || ctx.is_demo {
        return Vec::new();
    }

    let mut items: Vec<RawItem> = nzb_raw
        .iter()
        .map(|item| {
            let title = item.title_text();
            if !title.contains('&') {
                return item.clone();
            }
            let limpo = decode_entities(title);
            let mut novo = item.clone();
            if limpo != title && item.title.is_some() {
                novo.title = Some(limpo);
            }
            novo
        })
        .collect();

    if !ctx.names.is_empty() {
        let query = RelevanceQuery {
            names: &ctx.names,
            year: &ctx.year,
            alt_year: ctx.alt_year.as_deref(),
            is_series: ctx.season.is_some(),
            season: None,
            episode: None,
            multi_work_root: ctx.multi_work_root.as_deref(),
            home_release_at: ctx.home_release_at,
        };
        let settings = RelevanceSettings {
            now_ms: ctx.now_ms,
            pre_home_release_cut: opts.pre_home_release_cut,
            pre_home_release_margin_ms: opts.pre_home_release_margin_ms,
            title_precision_tail_cut: opts.title_precision_tail_cut,
        };
        let rel: Vec<adom_core::RelevanceItem> = items.iter().map(RawItem::to_relevance).collect();
        let kept = filter_relevant_raw(&rel, &query, &settings);
        items = kept.kept.into_iter().map(|i| items[i].clone()).collect();
    }

    if let (Some(season), Some(episode)) = (ctx.season, ctx.episode) {
        let universe: Vec<String> = ctx
            .names
            .iter()
            .flat_map(|n| {
                normalize_title(n)
                    .split(' ')
                    .filter(|t| !t.is_empty())
                    .map(String::from)
                    .collect::<Vec<_>>()
            })
            .collect();
        let ep_items: Vec<adom_core::EpisodeFilterItem> =
            items.iter().map(RawItem::to_episode_filter).collect();
        let kept = filter_series_episode(
            &ep_items,
            season,
            episode,
            &universe,
            &ctx.names,
            false,
            &[],
            opts.title_precision_tail_cut,
        );
        items = kept
            .kept
            .into_iter()
            .map(|i| items[i as usize].clone())
            .collect();
    }

    // Dedupe por nzb_id (primeiro vence).
    let mut seen = HashSet::new();
    items.retain(|r| {
        r.nzb_id
            .as_deref()
            .map(|id| seen.insert(id.to_ascii_lowercase()))
            .unwrap_or(false)
    });
    if items.is_empty() {
        return Vec::new();
    }

    // `map_stream` exige 40-hex sintético só durante a formatação; limpamos logo depois.
    let mapped: Vec<RankingStream> = items
        .iter()
        .enumerate()
        .filter_map(|(idx, r)| {
            let nzb_id = r.nzb_id.as_deref()?;
            let mut clone = r.clone();
            clone.seeders = Some(1.0);
            clone.info_hash = Some(format!("{:040x}", idx + 1));
            let mut rs = map_stream(&clone, display, &opts.audio_audit)?;
            rs.extra.insert("_nzbId".into(), nzb_id.to_string().into());
            Some(rs)
        })
        .collect();

    let sort = sort_and_limit(&SortInput {
        streams: mapped,
        options: SortOptions {
            min_seeders: 0.0,
            max_results: opts.nzb_max_results as f64,
            quality_filter: opts.qualities.clone(),
            season: ctx.season,
            episode: ctx.episode,
            prefer_dubbed: opts.prefer_dubbed,
            dubbed_only: opts.dubbed_only,
            exclude_cam: opts.exclude_cam,
            max_size_gb: opts.max_size_gb,
            quality_limits: opts.quality_limits.clone(),
            br_reserved_slots: 0.0,
            br_reserved_per_quality: 0.0,
            candidate_factor: 1.0,
            br_first: opts.br_first,
            indexer_priority: Vec::new(),
            quality_relax_below: opts.quality_relax_below,
        },
        instant_hashes: HashSet::new(),
    });

    sort.streams
        .into_iter()
        .filter_map(|s| {
            let nzb_id = s
                .extra
                .get("_nzbId")
                .and_then(|v| v.as_str())
                .map(str::to_string)?;
            let mut item = to_stream_item(&s);
            item.sources = None;
            Some(BuiltStream {
                item,
                is_br: s.br.unwrap_or(false),
                notice: false,
                cached: false,
                info_hash: None,
                dubbed: s.dubbed.unwrap_or(false) || s.dub_claim.unwrap_or(false),
                multi_work_admitted: false,
                p2p: false,
                multi_work: false,
                nzb_id: Some(nzb_id),
            })
        })
        .collect()
}

pub(super) fn merge_nzb_streams(
    built: &mut Vec<BuiltStream>,
    nzb_raw: &[RawItem],
    ctx: &BuildContext,
    opts: &BuildOptions,
    display: &StreamDisplayConfig,
    debrid: &mut dyn DebridCheck,
) {
    let mut nzb_built = build_nzb_streams(nzb_raw, ctx, opts, display);
    if nzb_built.is_empty() {
        return;
    }
    // ⚡ do Usenet = já baixado na conta. Pronto sobe dentro da faixa:
    // é o único que toca na hora; os outros esperam minutos.
    let guids: Vec<String> = nzb_built.iter().filter_map(|s| s.nzb_id.clone()).collect();
    let ready = debrid.nzb_ready(&guids);
    for stream in &mut nzb_built {
        stream.cached = stream
            .nzb_id
            .as_deref()
            .is_some_and(|g| ready.contains(&g.to_ascii_lowercase()));
    }
    nzb_built.sort_by_key(|s| !s.cached);
    if built.len() == 1 && built[0].notice {
        built.clear();
    }
    built.extend(nzb_built);
}

#[cfg(test)]
mod tests {
    use super::*;
    use adom_core::StreamDisplayConfig;

    #[test]
    fn faixa_nzb_filtra_relevancia_dedupe_e_limita_sem_tocar_torrents() {
        let ctx = BuildContext {
            names: vec!["Inception".into()],
            year: "2010".into(),
            ..BuildContext::default()
        };
        let opts = BuildOptions {
            nzb_max_results: 2,
            dubbed_only: false,
            ..BuildOptions::default()
        };
        let display = StreamDisplayConfig::default();
        let make = |title: &str, guid: &str| RawItem {
            title: Some(title.into()),
            nzb_id: Some(guid.into()),
            indexer: Some("nzbgeek".into()),
            size_bytes: Some(4_000_000_000.0),
            ..RawItem::default()
        };
        let raw = vec![
            make(
                "Inception.2010.2160p.BluRay",
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ),
            make(
                "Inception.2010.1080p.BluRay",
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            ),
            make(
                "Inception.2010.720p.BluRay",
                "cccccccccccccccccccccccccccccccc",
            ),
            make(
                "Inception.2010.1080p.Dup",
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            ),
            make("Outro.Filme.2020.1080p", "dddddddddddddddddddddddddddddddd"),
        ];
        let out = build_nzb_streams(&raw, &ctx, &opts, &display);
        assert_eq!(out.len(), 2, "got: {out:?}");
        assert!(out.iter().all(|s| s.nzb_id.is_some()));
    }
}
