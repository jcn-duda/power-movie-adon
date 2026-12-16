//! Herança do `_bankDub` pelo item vivo de mesmo hash (Chico Xavier,
//! 2026-12-15): o post BR "[1080p BLU-RAY DUBLADO]" chegava só pelo nome de
//! cena global "PORTUGUESE 1080p BluRay" e ficava fora do pool BR do Chupim.

use std::collections::{BTreeMap, HashSet};

use adom_core::{BankRow, InstantSource, InstantWork, WorkTarget};
use serde_json::{json, Value};

use super::mark_bank_br_dub;
use crate::list_builder::{build_stream_list, BuildContext, BuildOptions, BuiltList};
use crate::orchestrator::config::NoDebridCheck;
use crate::orchestrator::index_source::{BankFilterCtx, MagnetBankSource};
use crate::raw_item::{raw_item_from_value, RawItem};

const H1: &str = "7a2159fd65c6836ea0ad9e89a9f5ca40e187af45";
const H2: &str = "2222222222222222222222222222222222222222";

struct Fake(HashSet<String>);

impl MagnetBankSource for Fake {
    fn works_for_obra_many(
        &self,
        _: &str,
        _: &[WorkTarget],
        _: usize,
        _: usize,
        _: Option<&[String]>,
    ) -> Vec<InstantWork> {
        Vec::new()
    }
    fn sources_for_many(&self, _: &[String]) -> BTreeMap<String, Vec<InstantSource>> {
        BTreeMap::new()
    }
    fn bank_rows_many(&self, _: &[String]) -> Vec<BankRow> {
        Vec::new()
    }
    fn br_dubbed_many(&self, hashes: &[String]) -> HashSet<String> {
        hashes
            .iter()
            .filter(|h| self.0.contains(*h))
            .cloned()
            .collect()
    }
    fn mark_filter_outcome(&self, _: &[Value], _: &[Value], _: &BankFilterCtx, _: i64) -> bool {
        true
    }
    fn has_br_row(&self, _: &str, _: &[WorkTarget]) -> bool {
        false
    }
}

fn bank() -> Fake {
    Fake(HashSet::from([H1.to_string()]))
}

fn live(title: &str, hash: &str) -> RawItem {
    raw_item_from_value(&json!({
        "title": title,
        "infoHash": hash,
        "seeders": 3,
        "indexer": "torrentio",
    }))
}

fn build(items: &[RawItem]) -> BuiltList {
    let ctx = BuildContext {
        names: vec!["Chico Xavier".to_string()],
        year: "2010".to_string(),
        ..BuildContext::default()
    };
    build_stream_list(
        items,
        &ctx,
        &BuildOptions::default(),
        &mut NoDebridCheck,
        &Default::default(),
    )
}

#[test]
fn marca_so_o_vivo_cujo_hash_o_acervo_grava_br_dublado() {
    let mut reserve = live("Chico Xavier [1080p BLU-RAY DUBLADO]", H1);
    reserve.from_fallback = true;
    let items = [
        live("Chico Xavier 2010 PORTUGUESE 1080p BluRay H264", H1),
        live("Chico Xavier 2010 720p BluRay", H2),
        reserve,
    ];
    let marked = mark_bank_br_dub(Some(&bank()), &items);
    assert!(marked[0].bank_br_dub);
    assert!(!marked[1].bank_br_dub, "o acervo não grava este hash");
    assert!(!marked[2].bank_br_dub, "a reserva tem o caminho dela");
    assert!(
        !mark_bank_br_dub(None, &items)[0].bank_br_dub,
        "sem banco não marca"
    );
}

#[test]
fn vivo_herdado_vira_br_com_bank_dub_e_entra_no_lote_br_do_chupim() {
    let items = [live("Chico Xavier 2010 PORTUGUESE 1080p BluRay H264", H1)];
    let marked = mark_bank_br_dub(Some(&bank()), &items);
    let built = build(&marked);
    let stream = built.streams.first().expect("o release passa no filtro");
    assert!(stream.is_br, "o hash é de post BR");
    assert!(!stream.dubbed, "o chip continua exigindo prova de arquivo");
    let lote = &built.effect_seeds.autofetch;
    let item = lote
        .iter()
        .find(|i| i.hash == H1)
        .expect("vai ao lote do Chupim");
    assert!(item.br && item.bank_dub, "pool BR: origem + bankDub");

    let sem = build(&items);
    assert!(
        !sem.streams[0].is_br,
        "sem a herança o nome de cena é global"
    );
    assert!(sem.effect_seeds.autofetch.iter().all(|i| !i.bank_dub));
}

#[test]
fn legendado_idioma_estrangeiro_e_mentira_nao_herdam() {
    let cases = [
        live("Chico Xavier 2010 1080p BluRay LEGENDADO", H1),
        live("Chico Xavier 2010 FRENCH 1080p BluRay", H1),
        {
            let mut lied = live("Chico Xavier 2010 PORTUGUESE 1080p BluRay H264", H1);
            lied.lied = true;
            lied
        },
    ];
    for item in cases {
        let title = item.title.clone().unwrap_or_default();
        let marked = mark_bank_br_dub(Some(&bank()), std::slice::from_ref(&item));
        let built = build(&marked);
        assert!(
            built.effect_seeds.autofetch.iter().all(|i| !i.bank_dub),
            "{title}: não pode herdar o dublado do acervo"
        );
    }
}
