//! Implementação das traits de I/O nativo do índice (`F4.5`) sobre os stores
//! SQLite. O `adom-search` define as traits para não depender deste crate; o
//! `adom-server` injeta os stores no orquestrador — índice e banco são sempre
//! nativos desde o R4.

use adom_core::{BankRow, InstantSource, InstantWork, WorkTarget};
use adom_search::orchestrator::{
    BankFilterCtx, IndexedReleaseWire, MagnetBankSource, ReleaseIndexSource,
};
use adom_search::{RawItem, ReleaseEntry};
use serde_json::Value;

use crate::magnet_bank::{MagnetBankStore, WorkCtx};
use adom_index::{IndexedRelease, RecordOptions, ReleaseIndexStore};

/// O acervo pode passar a herança do BR dublado ao item vivo de mesmo hash?
///
/// `is_br`/`dubbed` sobem por OR entre os posts que viram o hash, então um
/// post BR que chamou de "DUAL" o pack de anime JA/EN (VARYG, Jujutsu Kaisen
/// S03, 2026-12-17) deixava `dubbed=1` mesmo com o título gravado dizendo
/// LEGENDADO. O título gravado contradizendo a dublagem anula a herança: sem
/// isso o NyaaSi JA/EN saía "BR" e entrava no pool BR do Chupim.
fn bank_br_dub_eligible(magnet: &adom_core::InstantMagnet) -> bool {
    magnet.is_br
        && magnet.dubbed
        && !magnet.lied
        && adom_core::audio_from_title(&magnet.title) != "Legendado"
        && !adom_core::scene_dual_anime(&magnet.title)
}

fn work_target(season: Option<i64>, episode: Option<i64>) -> WorkTarget {
    WorkTarget { season, episode }
}

fn wire(release: IndexedRelease) -> IndexedReleaseWire {
    IndexedReleaseWire {
        hash: release.hash,
        title: release.title,
        size: release.size,
        indexer: release.indexer,
        tracker: release.tracker,
        is_br: release.is_br,
        dubbed: release.dubbed,
        quality: release.quality,
        seeders: release.seeders,
        seen_at: release.seen_at,
        lied: release.lied,
        source: release.source,
        media_source: release.media_source,
    }
}

/// Fonte do orquestrador sobre o índice nativo. Newtype porque a trait é do
/// adom-search e o `ReleaseIndexStore` agora mora no adom-index (regra de órfã).
pub struct NativeReleaseIndex(ReleaseIndexStore);

impl NativeReleaseIndex {
    pub fn from_env() -> Result<Self, String> {
        ReleaseIndexStore::from_env().map(Self)
    }

    /// Store já aberto (memória ou arquivo) — o colhedor de teste injeta.
    pub fn from_store(store: ReleaseIndexStore) -> Self {
        Self(store)
    }

    pub fn with_limits(self, ttl_seconds: u64, max_releases: usize) -> Self {
        Self(self.0.with_limits(ttl_seconds, max_releases))
    }
}

impl ReleaseIndexSource for NativeReleaseIndex {
    fn lookup(
        &self,
        imdb: &str,
        season: Option<i64>,
        episode: Option<i64>,
        now_ms: i64,
    ) -> Vec<IndexedReleaseWire> {
        ReleaseIndexStore::lookup(&self.0, imdb, work_target(season, episode), now_ms)
            .into_iter()
            .map(wire)
            .collect()
    }

    fn is_partial(
        &self,
        imdb: &str,
        season: Option<i64>,
        episode: Option<i64>,
        now_ms: i64,
    ) -> bool {
        ReleaseIndexStore::is_partial(&self.0, imdb, work_target(season, episode), now_ms)
    }

    fn missing_hashes(
        &self,
        imdb: &str,
        season: Option<i64>,
        episode: Option<i64>,
        hashes: &[String],
        now_ms: i64,
    ) -> std::collections::HashSet<String> {
        let target = work_target(season, episode);
        hashes
            .iter()
            .map(|hash| hash.to_ascii_lowercase())
            .filter(|hash| ReleaseIndexStore::is_missing(&self.0, imdb, target, hash, now_ms))
            .collect()
    }

    fn record(
        &self,
        entry: &ReleaseEntry,
        now_ms: i64,
        bank: Option<adom_search::orchestrator::BankLookup<'_>>,
    ) -> Result<usize, String> {
        ReleaseIndexStore::record(
            &self.0,
            &entry.imdb,
            work_target(entry.season, entry.episode),
            &entry.items,
            RecordOptions {
                partial: false,
                keep_partial: false,
                source: entry.source.as_deref(),
                supplemental: entry.supplemental,
            },
            self.0.ttl(),
            self.0.max_releases(),
            now_ms,
            bank,
        )
    }
}

impl MagnetBankSource for MagnetBankStore {
    fn works_for_obra_many(
        &self,
        imdb: &str,
        targets: &[WorkTarget],
        limit_per_target: usize,
        max_total: usize,
        indexers: Option<&[String]>,
    ) -> Vec<InstantWork> {
        MagnetBankStore::works_for_obra_many(
            self,
            imdb,
            targets,
            limit_per_target,
            max_total,
            indexers,
        )
        .unwrap_or_default()
    }

    fn sources_for_many(
        &self,
        hashes: &[String],
    ) -> std::collections::BTreeMap<String, Vec<InstantSource>> {
        MagnetBankStore::sources_for_many(self, hashes).unwrap_or_default()
    }

    fn bank_rows_many(&self, hashes: &[String]) -> Vec<BankRow> {
        MagnetBankStore::bank_rows_many(self, hashes).unwrap_or_default()
    }

    fn other_works_passed(
        &self,
        hashes: &[String],
        imdb: &str,
    ) -> std::collections::BTreeMap<String, i64> {
        MagnetBankStore::other_works_passed(self, hashes, imdb).unwrap_or_default()
    }

    fn br_dubbed_many(&self, hashes: &[String]) -> std::collections::HashSet<String> {
        MagnetBankStore::list_magnets_many(self, hashes)
            .unwrap_or_default()
            .into_values()
            .filter(bank_br_dub_eligible)
            .map(|magnet| magnet.hash.to_lowercase())
            .collect()
    }

    fn mark_filter_outcome(
        &self,
        entered: &[Value],
        survivors: &[Value],
        ctx: &BankFilterCtx,
        now_ms: i64,
    ) -> bool {
        self.mark_filter_outcome(
            entered,
            survivors,
            &WorkCtx {
                imdb_id: ctx.imdb_id.clone(),
                season: ctx.season,
                episode: ctx.episode,
            },
            now_ms,
        )
    }

    fn has_br_row(&self, imdb: &str, targets: &[WorkTarget]) -> bool {
        MagnetBankStore::has_br_row(self, imdb, targets)
    }

    fn capture_items(
        &self,
        items: &[RawItem],
        source: &str,
        ctx: &BankFilterCtx,
        now_ms: i64,
    ) -> Result<usize, String> {
        self.capture_items(
            items,
            source,
            &WorkCtx {
                imdb_id: ctx.imdb_id.clone(),
                season: ctx.season,
                episode: ctx.episode,
            },
            now_ms,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adom_index::ReleaseIndexStore;
    use serde_json::json;

    const NOW: i64 = 1_700_000_000_000;
    const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    impl NativeReleaseIndex {
        fn memory() -> Self {
            Self(ReleaseIndexStore::open_memory().expect("memória"))
        }
    }

    fn entry(supplemental: bool, source: Option<&str>) -> ReleaseEntry {
        ReleaseEntry {
            imdb: "tt0111161".into(),
            season: None,
            episode: None,
            items: vec![json!({
                "title": "Filme 1994 1080p Dublado",
                "infoHash": HASH,
                "isBr": true,
            })],
            entered: None,
            survivors: None,
            source: source.map(str::to_string),
            supplemental,
        }
    }

    #[test]
    fn record_transporta_suplementar_sem_inferir_fonte() {
        let index = NativeReleaseIndex::memory();
        index
            .record(&entry(true, None), NOW, None)
            .expect("suplementar");
        assert!(
            index.is_partial("tt0111161", None, None, NOW),
            "flag chega ao store"
        );

        let outro = NativeReleaseIndex::memory();
        outro
            .record(&entry(false, Some("autofetch")), NOW, None)
            .expect("autofetch");
        assert!(
            !outro.is_partial("tt0111161", None, None, NOW),
            "source/título não viram suplementar"
        );
    }

    /// True Detective (2026-11-15): a auditoria gravou `missS` da S3 para o
    /// pack da S1 e ele seguia no S3E1 — a busca nativa nunca lia o `miss`.
    #[test]
    fn missing_hashes_le_miss_do_episodio_e_da_temporada() {
        let index = NativeReleaseIndex::memory();
        let ep = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let temporada = "cccccccccccccccccccccccccccccccccccccccc";
        let alvo = WorkTarget {
            season: Some(3),
            episode: Some(1),
        };
        index
            .0
            .mark_missing("tt2356777", alvo, ep, NOW)
            .expect("miss");
        index
            .0
            .mark_missing_season("tt2356777", 3, temporada, NOW)
            .expect("missS");
        let hashes = [ep.to_uppercase(), temporada.into(), HASH.into()];
        let s3e1 = index.missing_hashes("tt2356777", Some(3), Some(1), &hashes, NOW);
        assert_eq!(
            s3e1,
            [ep.to_string(), temporada.to_string()]
                .into_iter()
                .collect()
        );
        // Outro episódio da S3: só a marca da temporada vale.
        let s3e2 = index.missing_hashes("tt2356777", Some(3), Some(2), &hashes, NOW);
        assert_eq!(s3e2, [temporada.to_string()].into_iter().collect());
        // Outra temporada não herda nada.
        assert!(index
            .missing_hashes("tt2356777", Some(1), Some(1), &hashes, NOW)
            .is_empty());
    }

    /// Piranha (1995): o play provou que a coleção 1978-2012 não contém a
    /// obra. A busca do filme (sem S/E) passa a cortar o hash.
    #[test]
    fn missing_hashes_le_miss_de_filme() {
        let index = NativeReleaseIndex::memory();
        let pack = "dddddddddddddddddddddddddddddddddddddddd";
        let filme = WorkTarget {
            season: None,
            episode: None,
        };
        index
            .0
            .mark_missing("tt0114137", filme, pack, NOW)
            .expect("miss");
        let hashes = [pack.to_uppercase(), HASH.into()];
        let cortados = index.missing_hashes("tt0114137", None, None, &hashes, NOW);
        assert_eq!(cortados, [pack.to_string()].into_iter().collect());
        assert!(index
            .missing_hashes("tt0078087", None, None, &hashes, NOW)
            .is_empty());
    }

    #[test]
    fn heranca_br_dub_cai_quando_o_titulo_gravado_diz_legendado() {
        let magnet = |title: &str| adom_core::InstantMagnet {
            hash: HASH.into(),
            uri: String::new(),
            title: title.into(),
            size: 0,
            is_br: true,
            dubbed: true,
            quality: "1080p".into(),
            seeders_max: 0,
            seeders_last: 0,
            last_seen: 0,
            lied: false,
        };
        // Vaca regravou o pack VARYG JA/EN como legendado; o `dubbed=1` veio
        // de outro post do mesmo hash (OR) e não pode virar "BR" no NyaaSi.
        assert!(!super::bank_br_dub_eligible(&magnet(
            "Jujutsu Kaisen (2020) S03E01 [1080p WEB-DL LEGENDADO 17.80 GB]"
        )));
        assert!(super::bank_br_dub_eligible(&magnet(
            "Jujutsu Kaisen 3ª Temporada E03 [1080p DUBLADO]"
        )));
        let mut lied = magnet("Chico Xavier [1080p BLU-RAY DUBLADO]");
        lied.lied = true;
        assert!(!super::bank_br_dub_eligible(&lied));
    }
}
