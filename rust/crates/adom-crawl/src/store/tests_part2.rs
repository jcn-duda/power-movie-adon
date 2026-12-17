//! Testes da camada store (CrawlStore) — parte 2.
//!
//! Cobre: clear_site, has_due, state, runs, sum_releases, take_next_batch e
//! requeue_errors. Os helpers compartilhados (`temp_store` / `sample_url`) e a
//! primeira metade dos testes (migrate, upsert+take_next, mark_result,
//! requeue_inflight, counters) ficam em `super::tests`.

use super::tests::{sample_url, temp_store};
use super::*;

// ─── clear_site ──────────────────────────────────────────────────────────────

/// `clear_site` apaga tudo do site (URLs, estado, rodadas).
#[test]
fn clear_site_apaga_tudo() {
    let (store, _dir) = temp_store();

    store
        .upsert_urls("test-site", &[sample_url("/filme-a")])
        .expect("upsert");
    store
        .set_state("test-site", "cursor", "abc")
        .expect("set_state");
    let run_id = store.start_run("test-site").expect("start_run");
    store
        .finish_run(run_id, "{\"done\":1}")
        .expect("finish_run");

    // Outra site não deve ser afetado.
    store
        .upsert_urls("outro-site", &[sample_url("/x")])
        .expect("upsert outro");

    store.clear_site("test-site").expect("clear");

    let c = store.counters("test-site").expect("counters");
    assert_eq!(c.pending, 0, "URLs devem ter sido apagadas");

    let state = store.get_state("test-site", "cursor").expect("get_state");
    assert!(state.is_none(), "estado deve ter sido apagado");

    // Outro site intacto.
    let c2 = store.counters("outro-site").expect("counters outro");
    assert_eq!(c2.pending, 1);
}

// ─── has_due ─────────────────────────────────────────────────────────────────

/// `has_due` retorna true quando há trabalho pendente.
#[test]
fn has_due_detecta_trabalho() {
    let (store, _dir) = temp_store();

    assert!(!store.has_due("test-site").expect("has_due vazio"));

    store
        .upsert_urls("test-site", &[sample_url("/filme-a")])
        .expect("upsert");
    assert!(store.has_due("test-site").expect("has_due com pendente"));
}

// ─── state ───────────────────────────────────────────────────────────────────

/// `get_state` / `set_state` funcionam como par chave/valor.
#[test]
fn state_get_set() {
    let (store, _dir) = temp_store();

    let missing = store.get_state("test-site", "cursor").expect("get");
    assert!(missing.is_none());

    store
        .set_state("test-site", "cursor", "pagina-42")
        .expect("set");
    let val = store.get_state("test-site", "cursor").expect("get 2");
    assert_eq!(val.as_deref(), Some("pagina-42"));

    // Sobrescreve.
    store
        .set_state("test-site", "cursor", "pagina-43")
        .expect("set 2");
    let val2 = store.get_state("test-site", "cursor").expect("get 3");
    assert_eq!(val2.as_deref(), Some("pagina-43"));
}

// ─── run ─────────────────────────────────────────────────────────────────────

/// `start_run` + `finish_run` gravam rodada corretamente.
#[test]
fn run_start_finish() {
    let (store, _dir) = temp_store();

    let run_id = store.start_run("test-site").expect("start");
    assert!(run_id > 0);

    store
        .finish_run(run_id, "{\"done\":5,\"error\":1}")
        .expect("finish");

    let counters: String = store
        .conn()
        .query_row(
            "SELECT counters FROM crawl_run WHERE id = ?1",
            rusqlite::params![run_id],
            |row| row.get(0),
        )
        .expect("query");
    assert_eq!(counters, "{\"done\":5,\"error\":1}");
}

// ─── sum_releases ────────────────────────────────────────────────────────────

/// `sum_releases` soma releases de todas as URLs do site.
#[test]
fn sum_releases_soma() {
    let (store, _dir) = temp_store();

    assert_eq!(store.sum_releases("test-site").expect("sum vazio"), 0);

    let mut a = sample_url("/a");
    a.releases = 3;
    let mut b = sample_url("/b");
    b.releases = 7;
    store.upsert_urls("test-site", &[a, b]).expect("upsert");

    assert_eq!(store.sum_releases("test-site").expect("sum"), 10);
}

// ─── take_next_batch ─────────────────────────────────────────────────────────

/// `take_next_batch` reclama uma URL por site, até o limite.
#[test]
fn take_next_batch_multiplos_sites() {
    let (store, _dir) = temp_store();

    store
        .upsert_urls("site-a", &[sample_url("/1")])
        .expect("upsert a");
    store
        .upsert_urls("site-b", &[sample_url("/2")])
        .expect("upsert b");
    store
        .upsert_urls("site-c", &[sample_url("/3")])
        .expect("upsert c");

    let batch = store.take_next_batch(2, &[]).expect("batch");
    assert_eq!(batch.len(), 2, "deve retornar 2 sites (limite)");

    // Todos devem estar inflight.
    for row in &batch {
        assert_eq!(row.status, "inflight");
    }
}

/// Rodízio: o site atendido há mais tempo ganha a vaga. Antes, com a fila de
/// todos em `next_at = 0`, o desempate fixo (alfabético) servia sempre os
/// mesmos e o `site-c` (o TDF, ao vivo) nunca entrava.
#[test]
fn take_next_batch_serve_quem_esperou_mais() {
    let (store, _dir) = temp_store();
    for site in ["site-a", "site-b", "site-c"] {
        store
            .upsert_urls(site, &[sample_url("/1"), sample_url("/2")])
            .expect("upsert");
    }
    let mut served = Vec::new();
    for _ in 0..3 {
        let batch = store.take_next_batch(1, &[]).expect("batch");
        let row = &batch[0];
        served.push(row.site.clone());
        let done = MarkResult {
            status: "done".to_string(),
            imdb: None,
            title: None,
            year: None,
            releases: 1,
            error: String::new(),
            progress: String::new(),
            next_at: 0,
            request_cost: 1,
        };
        store
            .mark_result(&row.site, &row.url_key, &done)
            .expect("mark");
        // Relógio de milissegundo: garante checked_at distinto entre voltas.
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    served.sort();
    assert_eq!(
        served,
        ["site-a", "site-b", "site-c"],
        "cada site teve a vez"
    );
}

// ─── roteamento own_pace (dono: lane dedicada) ──────────────

/// Site real com ritmo próprio (o critério vem do perfil de rede, não do id).
const OWN_PACE: &str = "mico";

/// `take_next` ACEITA own_pace: quem chama é a lane dedicada do Mico
/// (`motor::mico_lane`), dona do claim e do ritmo desse site.
#[test]
fn take_next_reivindica_own_pace_para_a_lane() {
    let (store, _dir) = temp_store();
    store
        .upsert_urls(OWN_PACE, &[sample_url("/crawl/movie/tt0000001/")])
        .expect("upsert mico");

    let row = store
        .take_next(OWN_PACE)
        .expect("take mico")
        .expect("a lane precisa poder reivindicar own_pace");
    assert_eq!(row.site, OWN_PACE);
    assert_eq!(row.status, "inflight");

    let c = store.counters(OWN_PACE).expect("counters mico");
    assert_eq!(c.pending, 0);
    assert_eq!(c.inflight, 1);
}

/// `take_next_batch` exclui own_pace SEM consumir vaga do limite: o Mico tem a
/// fila mais antiga, então um recorte no SQL o põe no topo — sem o filtro, os
/// sites normais perderiam vaga para quem não vai trabalhar.
#[test]
fn take_next_batch_exclui_own_pace_sem_gastar_vaga() {
    let (store, _dir) = temp_store();
    store
        .upsert_urls(OWN_PACE, &[sample_url("/crawl/movie/tt0000001/")])
        .expect("upsert mico");
    store
        .upsert_urls("site-a", &[sample_url("/a")])
        .expect("upsert a");
    store
        .upsert_urls("site-b", &[sample_url("/b")])
        .expect("upsert b");

    let batch = store.take_next_batch(2, &[]).expect("batch");
    let sites: Vec<&str> = batch.iter().map(|r| r.site.as_str()).collect();
    assert!(
        !sites.contains(&OWN_PACE),
        "own_pace nunca entra no lote do sidecar"
    );
    assert_eq!(batch.len(), 2, "o limite é preenchido com os sites normais");
}

// ─── requeue_errors ────────────────────────────────────────────────────────

/// `requeue_errors` reenfileira URLs com status error/no-work.
#[test]
fn requeue_errors_recupera() {
    let (store, _dir) = temp_store();

    store
        .upsert_urls("test-site", &[sample_url("/a"), sample_url("/b")])
        .expect("upsert");

    // Marca /a como error, /b como no-work.
    let ra = store.take_next("test-site").expect("take").expect("row");
    store
        .mark_result(
            "test-site",
            &ra.url_key,
            &MarkResult {
                status: "error".to_string(),
                imdb: None,
                title: None,
                year: None,
                releases: 0,
                error: "oops".to_string(),
                progress: String::new(),
                next_at: 0,
                request_cost: 1,
            },
        )
        .expect("mark a");

    let rb = store.take_next("test-site").expect("take").expect("row");
    store
        .mark_result(
            "test-site",
            &rb.url_key,
            &MarkResult {
                status: "no-work".to_string(),
                imdb: None,
                title: None,
                year: None,
                releases: 0,
                error: String::new(),
                progress: String::new(),
                next_at: 0,
                request_cost: 1,
            },
        )
        .expect("mark b");

    let c = store.counters("test-site").expect("counters antes");
    assert_eq!(c.error, 1);
    assert_eq!(c.no_work, 1);

    let n = store.requeue_errors("test-site").expect("requeue");
    assert_eq!(n, 2);

    let c2 = store.counters("test-site").expect("counters depois");
    assert_eq!(c2.pending, 2);
    assert_eq!(c2.error, 0);
    assert_eq!(c2.no_work, 0);
}

// ─── reparo único do Vaca ────────────────────────────────────────────────────

/// O reparo devolve só o `no-torrent` do Vaca, e uma vez: obra sem torrent de
/// verdade não pode voltar à fila a cada boot.
#[test]
fn reparo_do_vaca_roda_uma_vez_e_so_no_site() {
    let (store, _dir) = temp_store();
    for (site, key, status) in [
        ("vacatorrent", "/a", "no-torrent"),
        ("vacatorrent", "/b", "done"),
        ("nerdfilmes", "/c", "no-torrent"),
    ] {
        store.upsert_urls(site, &[sample_url(key)]).expect("upsert");
        store
            .conn()
            .execute(
                "UPDATE crawl_url SET status=?1, tries=3, next_at=9 WHERE site=?2 AND url_key=?3",
                rusqlite::params![status, site, key],
            )
            .expect("status");
    }
    assert_eq!(store.repair_vaca_no_torrent_once().expect("reparo"), 1);
    let ler = |site: &str, key: &str| -> (String, i64) {
        store
            .conn()
            .query_row(
                "SELECT status, tries FROM crawl_url WHERE site=?1 AND url_key=?2",
                [site, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("linha")
    };
    assert_eq!(ler("vacatorrent", "/a"), ("pending".to_string(), 0));
    assert_eq!(ler("vacatorrent", "/b").0, "done");
    assert_eq!(ler("nerdfilmes", "/c").0, "no-torrent");

    // Fechou de novo como sem torrent: o segundo boot não mexe.
    store
        .conn()
        .execute(
            "UPDATE crawl_url SET status='no-torrent' WHERE site='vacatorrent' AND url_key='/a'",
            [],
        )
        .expect("refecha");
    assert_eq!(store.repair_vaca_no_torrent_once().expect("repete"), 0);
    assert_eq!(ler("vacatorrent", "/a").0, "no-torrent");
}

#[test]
fn repair_vaca_no_torrent_v2_so_reabre_janela_03_a_05_nov() {
    let (store, _dir) = temp_store();
    let nov02 = 1_793_577_600_000_i64; // 2026-11-02T00:00:00Z (fora)
    let nov04 = 1_793_750_400_000_i64; // 2026-11-04T00:00:00Z (dentro)
    let nov06 = 1_793_940_000_000_i64; // 2026-11-06T04:40:00Z (fora)
    for (site, key, status, checked_at) in [
        ("vacatorrent", "/antes", "no-torrent", nov02),
        ("vacatorrent", "/alvo", "no-torrent", nov04),
        ("vacatorrent", "/depois", "no-torrent", nov06),
        ("vacatorrent", "/done", "done", nov04),
        ("nerdfilmes", "/outro", "no-torrent", nov04),
    ] {
        store.upsert_urls(site, &[sample_url(key)]).expect("upsert");
        store
            .conn()
            .execute(
                "UPDATE crawl_url SET status=?1, tries=2, next_at=9, checked_at=?2 WHERE site=?3 AND url_key=?4",
                rusqlite::params![status, checked_at, site, key],
            )
            .expect("status");
    }
    assert_eq!(store.repair_vaca_no_torrent_v2_once().expect("v2"), 1);
    let status_of = |site: &str, key: &str| -> String {
        store
            .conn()
            .query_row(
                "SELECT status FROM crawl_url WHERE site=?1 AND url_key=?2",
                [site, key],
                |r| r.get(0),
            )
            .expect("linha")
    };
    assert_eq!(status_of("vacatorrent", "/alvo"), "pending");
    assert_eq!(status_of("vacatorrent", "/antes"), "no-torrent");
    assert_eq!(status_of("vacatorrent", "/depois"), "no-torrent");
    assert_eq!(status_of("vacatorrent", "/done"), "done");
    assert_eq!(status_of("nerdfilmes", "/outro"), "no-torrent");
    // Segunda execução não repete.
    assert_eq!(store.repair_vaca_no_torrent_v2_once().expect("v2-2"), 0);
}
