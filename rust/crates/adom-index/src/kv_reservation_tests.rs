//! Reserva atômica com TTL, usada pelo dedupe do prefetch E+1.

use std::sync::{Arc, Barrier};
use std::thread;

use serde_json::json;

use super::NativeKv;

#[test]
fn reserva_if_absent_serializa_disputa_e_renova_expirada_sem_sweeper() {
    let kv = Arc::new(NativeKv::open_memory().unwrap());
    let barrier = Arc::new(Barrier::new(9));
    let threads = (0..8)
        .map(|_| {
            let kv = kv.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                kv.put_json_if_absent("pf:test", &json!(true), 12, 1_000)
                    .unwrap()
            })
        })
        .collect::<Vec<_>>();
    barrier.wait();
    assert_eq!(
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .filter(|inserted| *inserted)
            .count(),
        1
    );
    assert_eq!(kv.get_json("pf:test", 12_999).unwrap(), Some(json!(true)));
    // Renovação direta: não depende de leitura nem do sweeper.
    assert!(kv
        .put_json_if_absent("pf:test", &json!("renovada"), 12, 13_000)
        .unwrap());
    assert_eq!(
        kv.get_json("pf:test", 13_001).unwrap(),
        Some(json!("renovada"))
    );
    // TTL zero significa permanente.
    assert!(kv
        .put_json_if_absent("pf:permanente", &json!(true), 0, 1_000)
        .unwrap());
    assert!(!kv
        .put_json_if_absent("pf:permanente", &json!(true), 12, 99_000)
        .unwrap());
}
