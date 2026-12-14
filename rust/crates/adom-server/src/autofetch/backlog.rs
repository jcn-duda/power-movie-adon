//! Reenvio limitado à medida que o consumidor libera vagas. O mesmo mutex
//! serializa publicação e reposição, sem I/O nem await na seção crítica.
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use tokio::sync::mpsc::{error::TryRecvError, error::TrySendError, Receiver, Sender, WeakSender};

use super::{enqueue::Job, serve::Message};

const LIMIT: usize = 256;

#[derive(Default)]
pub(super) struct Backlog(Mutex<State>);

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChannelStats {
    pending: usize,
    deferred: u64,
    retried: u64,
    rejected: u64,
    pub(super) downloads_accepted: u64,
}

#[derive(Default)]
struct State {
    pending: VecDeque<Message>,
    sender: Option<WeakSender<Message>>,
    stats: ChannelStats,
}

impl Backlog {
    pub(super) fn stats(&self) -> ChannelStats {
        let state = self.lock();
        ChannelStats {
            pending: state.pending.len(),
            ..state.stats
        }
    }

    pub(super) fn accepted(&self, count: usize) {
        self.lock().stats.downloads_accepted += count as u64;
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn publish(&self, tx: &Sender<Message>, job: Job) -> bool {
        let mut state = self.lock();
        match tx.try_send(Message::Batch(job)) {
            Ok(()) => true,
            Err(TrySendError::Full(msg)) if state.pending.len() < LIMIT => {
                state.sender.get_or_insert_with(|| tx.downgrade());
                state.pending.push_back(msg);
                state.stats.deferred += 1;
                true
            }
            Err(_) => {
                state.stats.rejected += 1;
                false
            }
        }
    }

    pub(super) fn receive(&self, rx: &mut Receiver<Message>) -> Result<Message, TryRecvError> {
        let mut state = self.lock();
        let next = rx
            .try_recv()
            .or_else(|err| state.pending.pop_front().ok_or(err))?;
        if let Some(tx) = state.sender.as_ref().and_then(WeakSender::upgrade) {
            if let Some(msg) = state.pending.pop_front() {
                match tx.try_send(msg) {
                    Ok(()) => state.stats.retried += 1,
                    Err(err) => state.pending.push_front(err.into_inner()),
                }
            }
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autofetch::fakes::job;

    #[test]
    fn repoe_em_ordem_sem_duplicar_nem_aceitar_acima_do_teto() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(2);
        let queue = Backlog::default();
        let send = |i: usize| queue.publish(&tx, job(&i.to_string(), Default::default()));
        for i in 0..LIMIT + 2 {
            assert!(send(i));
        }
        assert!(!send(999));
        for i in 0..LIMIT + 3 {
            let Message::Batch(item) = queue.receive(&mut rx).unwrap() else {
                panic!()
            };
            assert_eq!(item.scope, i.to_string());
            if i == 0 {
                assert!(send(LIMIT + 2));
            }
        }
        assert!(queue.receive(&mut rx).is_err());
        assert_eq!(queue.stats().pending, 0);
        assert_eq!(queue.stats().deferred, LIMIT as u64 + 1);
        assert_eq!(queue.stats().retried, LIMIT as u64 + 1);
        drop(rx);
        assert!(!send(1000));
        assert_eq!(queue.stats().rejected, 2);
    }
}
