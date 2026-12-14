//! Recuperação de pendências de portão sem metadados e atomicidade da marcação.

use super::ops::{CrawlStore, GatePendingRecord};
use super::tests::{sample_url, temp_store};

fn gate() -> GatePendingRecord {
    GatePendingRecord {
        gate: "https://example.com/gate".into(),
        title: "Filme 2024".into(),
        year: 2024,
        imdb: "tt1234567".into(),
        kind: "movie".into(),
    }
}

fn add(store: &CrawlStore, key: &str) {
    store
        .upsert_urls("bludv-cardigann", &[sample_url(key)])
        .unwrap();
}

#[test]
fn recovery_reenfileira_so_orfaos_preservando_dados_e_sem_limite_de_idade() {
    let (store, _dir) = temp_store();
    add(&store, "/orphan/");
    store
        .mark_gate_pending("bludv-cardigann", "/orphan/", &gate())
        .unwrap();
    store
        .conn()
        .execute("DELETE FROM crawl_gate WHERE url_key='/orphan/'", [])
        .unwrap();
    store
        .conn()
        .execute(
            "UPDATE crawl_url SET checked_at=1, tries=4, error='retido', progress='json', \
         imdb='tt7654321', lastmod='2020-01-01' WHERE url_key='/orphan/'",
            [],
        )
        .unwrap();

    add(&store, "/valid/");
    store
        .mark_gate_pending("bludv-cardigann", "/valid/", &gate())
        .unwrap();
    store
        .conn()
        .execute(
            "UPDATE crawl_url SET next_at=9999999999999 WHERE url_key='/valid/'",
            [],
        )
        .unwrap();

    assert_eq!(store.repair_orphan_gate_pending().unwrap(), 1);
    assert_eq!(store.repair_orphan_gate_pending().unwrap(), 0);
    let orphan: (String, i64, u32, String, String, String, String) = store.conn().query_row(
        "SELECT status,next_at,tries,error,progress,imdb,lastmod FROM crawl_url WHERE url_key='/orphan/'",
        [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)),
    ).unwrap();
    assert_eq!(
        orphan,
        (
            "pending".into(),
            0,
            4,
            "retido".into(),
            "json".into(),
            "tt7654321".into(),
            "2020-01-01".into()
        )
    );
    let valid: (String, i64) = store
        .conn()
        .query_row(
            "SELECT status,next_at FROM crawl_url WHERE url_key='/valid/'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(valid, ("gate-pending".into(), 9999999999999));
    let gate_count: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM crawl_gate WHERE url_key='/valid/'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gate_count, 1);
}

#[test]
fn nao_cria_portao_sem_url() {
    let (store, _dir) = temp_store();
    assert!(store
        .mark_gate_pending("bludv-cardigann", "/ausente/", &gate())
        .is_err());
    assert_eq!(
        store
            .conn()
            .query_row("SELECT COUNT(*) FROM crawl_gate", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn mark_gate_pending_faz_rollback_se_gravacao_do_gate_falhar() {
    let (store, _dir) = temp_store();
    add(&store, "/atomic/");
    store
        .conn()
        .execute(
            "UPDATE crawl_url SET status='error', tries=3 WHERE url_key='/atomic/'",
            [],
        )
        .unwrap();
    store
        .conn()
        .execute_batch(
            "CREATE TRIGGER fail_gate BEFORE INSERT ON crawl_gate \
         BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
        )
        .unwrap();
    assert!(store
        .mark_gate_pending("bludv-cardigann", "/atomic/", &gate())
        .is_err());
    let state: (String, u32) = store
        .conn()
        .query_row(
            "SELECT status,tries FROM crawl_url WHERE url_key='/atomic/'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, ("error".into(), 3));
    let gate_count: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM crawl_gate WHERE url_key='/atomic/'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gate_count, 0);
}
