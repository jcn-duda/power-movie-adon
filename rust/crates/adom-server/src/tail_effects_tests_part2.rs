//! Lote do Chupim no tail (`autofetch_batch`/`br_probe`/`season_key`) e a
//! costura genérica de donos (`NativeEffectSink`).
//!
//! Regra sob teste: com o worker LIGADO o trabalho não chega ao destino final;
//! sem dono ligado o destino registra o kind, e recusas de escopo/canal contam
//! como rejeitadas — o caminho bem-sucedido nunca duplica trabalho.

use std::sync::Arc;

use adom_search::orchestrator::{EffectsBatch, TailEffects};
use serde_json::json;

use super::super::{NativeTailEffects, AUTOFETCH_BATCH, BR_PROBE, SEASON_KEY};
use super::{
    autofetch_payload, br_probe_payload, dub_audit_payload, encoded_key, entry, season_key_payload,
    worker_tail, FakeQueue, RecordingSink, RecordingTail,
};
use crate::autofetch::Vault;
use crate::dub_audit_fakes::{audit, hash_of, FakeWrites};

/// (a) Worker em `prepared`: os três kinds são contados pelo destino final.
#[tokio::test]
async fn worker_desligado_conta_os_tres_kinds_sem_dono() {
    let target = Arc::new(RecordingTail::new(true));
    let queue = Arc::new(FakeQueue::new(false));
    let native = worker_tail(target.clone(), queue.clone(), 2);
    let batch = EffectsBatch {
        encoded: encoded_key("chave-do-worker-7"),
        effects: vec![
            entry(AUTOFETCH_BATCH, autofetch_payload(&hash_of(1))),
            entry(BR_PROBE, br_probe_payload()),
            entry(SEASON_KEY, season_key_payload()),
        ],
    };
    let response = native.effects(batch).await.unwrap();
    assert!(response.ok);
    assert_eq!(response.accepted, 3);
    assert_eq!(response.rejected, 0);
    assert!(
        queue.jobs().is_empty(),
        "worker em prepared não recebe lote"
    );
    let batches = target.batches();
    assert_eq!(batches.len(), 1);
    let kinds: Vec<&str> = batches[0]
        .effects
        .iter()
        .map(|effect| effect.kind.as_str())
        .collect();
    assert_eq!(kinds, [AUTOFETCH_BATCH, BR_PROBE, SEASON_KEY]);
}

/// (b) Worker ligado: o lote NÃO chega ao destino final e o job chega ao canal
/// com o escopo da conta e o payload intacto.
#[tokio::test]
async fn worker_ligado_enfileira_com_escopo_e_payload_intacto() {
    let target = Arc::new(RecordingTail::new(true));
    let queue = Arc::new(FakeQueue::new(true));
    let native = worker_tail(target.clone(), queue.clone(), 2);
    let autofetch = autofetch_payload(&hash_of(1));
    let batch = EffectsBatch {
        encoded: encoded_key("chave-do-worker-7"),
        effects: vec![
            entry(AUTOFETCH_BATCH, autofetch.clone()),
            entry(BR_PROBE, br_probe_payload()),
            entry(SEASON_KEY, season_key_payload()),
        ],
    };
    let response = native.effects(batch).await.unwrap();
    assert!(response.ok);
    assert_eq!(response.accepted, 3);
    assert_eq!(response.rejected, 0);
    assert!(
        target.batches().is_empty(),
        "o lote foi consumido pelo worker"
    );
    let jobs = queue.jobs();
    assert_eq!(jobs.len(), 3);
    // `autofetch_batch` e `br_probe` não trazem conta: o escopo vem do `encoded`.
    let scope = Vault::scope_of("alldebrid", "chave-do-worker-7").expect("escopo do cofre");
    assert_eq!(jobs[0].1, scope);
    assert_eq!(jobs[1].1, scope);
    // `season_key` carrega `adapter_id` + `account`: o escopo sai do payload.
    assert_eq!(jobs[2].1, "alldebrid:digest-da-conta");
    // O kind viaja junto: sem ele a passagem trataria tudo como lote.
    assert_eq!(jobs[0].0, AUTOFETCH_BATCH);
    assert_eq!(jobs[1].0, BR_PROBE);
    assert_eq!(jobs[2].0, SEASON_KEY);
    // Payload intacto (o worker monta o `Job` com ele como veio).
    assert_eq!(jobs[0].2, *autofetch.as_object().unwrap());
    assert_eq!(jobs[2].2, *season_key_payload().as_object().unwrap());
}

/// (c) Sem `encoded` (nem conta no payload) o escopo não se deriva: o efeito
/// é rejeitado e conta em `rejected`.
#[tokio::test]
async fn encoded_ausente_rejeita_o_kind_sem_dono() {
    let target = Arc::new(RecordingTail::new(true));
    let queue = Arc::new(FakeQueue::new(true));
    let native = worker_tail(target.clone(), queue.clone(), 2);
    let batch = EffectsBatch {
        encoded: String::new(),
        effects: vec![entry(AUTOFETCH_BATCH, autofetch_payload(&hash_of(1)))],
    };
    let response = native.effects(batch).await.unwrap();
    assert!(response.ok);
    assert_eq!(response.rejected, 1, "sem escopo conta em rejected");
    assert_eq!(response.accepted, 0);
    assert!(queue.jobs().is_empty());
    assert!(target.batches().is_empty());
}

/// Canal cheio/ausente rejeita com log: trabalho nunca some calado.
#[tokio::test]
async fn canal_recusando_rejeita_o_kind_com_contagem() {
    let target = Arc::new(RecordingTail::new(true));
    let queue = Arc::new(FakeQueue::refusing());
    let native = worker_tail(target.clone(), queue.clone(), 2);
    let batch = EffectsBatch {
        encoded: encoded_key("chave-do-worker-7"),
        effects: vec![entry(BR_PROBE, br_probe_payload())],
    };
    let response = native.effects(batch).await.unwrap();
    assert_eq!(response.accepted, 0);
    assert_eq!(response.rejected, 1);
    assert!(queue.jobs().is_empty());
    assert!(target.batches().is_empty());
}

/// (d) `dub_audit` continua no gateway junto do lote do Chupim, e o que não tem
/// dono nativo segue ao destino final para contagem.
#[tokio::test]
async fn dub_audit_convive_com_o_lote_do_chupim() {
    let target = Arc::new(RecordingTail::new(true));
    let queue = Arc::new(FakeQueue::new(true));
    let (_resolver, audit) = audit(vec![], Arc::new(FakeWrites::default()), 2, false);
    let vault = Arc::new(Vault::new(60_000, 4, ""));
    let native = Arc::new(
        NativeTailEffects::with_vault(target.clone(), audit.clone(), Some(vault))
            .with_queue(queue.clone()),
    );
    let batch = EffectsBatch {
        encoded: encoded_key("chave-do-worker-7"),
        effects: vec![
            entry(AUTOFETCH_BATCH, autofetch_payload(&hash_of(1))),
            entry("dub_audit", dub_audit_payload(&[hash_of(2)])),
            entry("harvester_enqueue", json!({ "imdbId": "tt123" })),
        ],
    };
    let response = native.effects(batch).await.unwrap();
    assert_eq!(response.accepted, 3);
    assert_eq!(response.rejected, 0);
    assert_eq!(queue.jobs().len(), 1);
    assert_eq!(audit.pending(), 1);
    let effects = target.batches()[0].effects.clone();
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].kind, "harvester_enqueue");
}

/// (e) Dono registrado por outro módulo recebe o `kind` dele sem mudar a ordem
/// dos demais.
#[tokio::test]
async fn sink_registrado_recebe_rd_warmer_sem_mudar_a_ordem() {
    let target = Arc::new(RecordingTail::new(true));
    let queue = Arc::new(FakeQueue::new(true));
    let sink = Arc::new(RecordingSink {
        accept: true,
        ..RecordingSink::default()
    });
    let (_resolver, audit) = audit(vec![], Arc::new(FakeWrites::default()), 2, false);
    let vault = Arc::new(Vault::new(60_000, 4, ""));
    let native = Arc::new(
        NativeTailEffects::with_vault(target.clone(), audit, Some(vault))
            .with_queue(queue.clone())
            .with_sink("rd_warmer", sink.clone()),
    );
    let warmer = json!({ "releases": [{ "title": "Titulo", "infoHash": hash_of(3) }] });
    let batch = EffectsBatch {
        encoded: encoded_key("chave-do-worker-7"),
        effects: vec![
            entry(AUTOFETCH_BATCH, autofetch_payload(&hash_of(1))),
            entry("rd_warmer", warmer.clone()),
            entry("harvester_enqueue", json!({ "imdbId": "tt123" })),
            entry(BR_PROBE, br_probe_payload()),
        ],
    };
    let response = native.effects(batch).await.unwrap();
    assert_eq!(response.accepted, 4);
    assert_eq!(response.rejected, 0);
    assert_eq!(queue.jobs().len(), 2);
    // O sink recebeu o payload do warmer e nada dele foi ao Node.
    let offers = sink.offers();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].0, "rd_warmer");
    assert_eq!(offers[0].1, warmer);
    // A ordem relativa do que sobra é a de chegada.
    let rest: Vec<String> = target.batches()[0]
        .effects
        .iter()
        .map(|effect| effect.kind.clone())
        .collect();
    assert_eq!(rest, ["harvester_enqueue"]);
}

#[tokio::test]
async fn sink_que_recusa_rejeita_o_efeito_com_contagem() {
    let target = Arc::new(RecordingTail::new(true));
    let (_resolver, audit) = audit(vec![], Arc::new(FakeWrites::default()), 2, false);
    let sink = Arc::new(RecordingSink {
        accept: false,
        ..RecordingSink::default()
    });
    let native = NativeTailEffects::with_vault(
        target.clone(),
        audit,
        Some(Arc::new(Vault::new(60_000, 4, ""))),
    )
    .with_sink("rd_warmer", sink);
    let effect = entry("rd_warmer", json!({ "releases": [] }));
    let response = native
        .effects(EffectsBatch {
            encoded: encoded_key("chave-nao-rd"),
            effects: vec![effect],
        })
        .await
        .unwrap();

    assert_eq!(response.accepted, 0);
    assert_eq!(response.rejected, 1);
    assert!(target.batches().is_empty());
}
