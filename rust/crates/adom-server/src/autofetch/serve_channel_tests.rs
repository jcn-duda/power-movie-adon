//! Rajada do canal do worker: com 64 vagas, 135 buscas em ~5 min (bench local
//! de 2026-12-14) perderam 53 trabalhos do Chupim — canal cheio volta ao Node,
//! que não executa mais nada desde o corte do TS.

use tokio::sync::mpsc;

use super::super::fakes::{job, SCOPE};
use super::{Message, CHANNEL_CAPACITY};

/// Cada busca emite até TRÊS trabalhos (`autofetch_batch`, `br_probe`,
/// `season_key`); a passagem em voo não esvazia o canal no meio de um lote.
#[test]
fn a_rajada_medida_cabe_no_canal_sem_o_laco_consumir() {
    let (tx, _rx) = mpsc::channel::<Message>(CHANNEL_CAPACITY);
    let searches = 135;
    let refused = (0..searches * 3)
        .filter(|_| {
            tx.try_send(Message::Batch(job(SCOPE, serde_json::Map::new())))
                .is_err()
        })
        .count();
    assert_eq!(
        refused, 0,
        "{refused} trabalho(s) do Chupim perdido(s) na rajada"
    );
}
