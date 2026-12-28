//! Fila tardia: o trabalho que NÃO entra na resposta.
//!
//! Estrutura (e só a estrutura) do `enqueueTail` do TS: uma fila SERIAL por
//! busca, disparada em `tokio::spawn` depois que a resposta já foi montada.
//! Os três trabalhos do TS estão nomeados:
//!
//! - **enriquecimento do índice** — o que a coleta provou vai para o índice
//!   NATIVO (`IdxStore`, com a marca no `magnets.db`). É o único que roda em
//!   TODA busca;
//! - **refresh do debrid** — quando a checagem saiu `Unknown`, reconstrói a
//!   lista sem prazo de cliente (`finish` de novo) e reescreve o cache;
//! - **varredura pt-BR** nos globais — quando a coleta foi PARCIAL (o inline
//!   da janela já rodou a varredura quando ela terminou).
//!
//! Os EFEITOS em si (autofetch, warmer, auditoria de áudio, sonda BR,
//! colhedor, chave de temporada) são entregues por [`TailEffects`]. O gateway
//! executa os que têm dono nativo e registra os restantes localmente.
//!
//! Regra que a fila carrega do TS: um trabalho que falha não derruba os
//! outros e nunca afeta quem já recebeu a lista.

use crate::internal_types::{EffectEntry, EffectsResponse, ReleaseEntry};
use crate::orchestrator::internal_routes::RouteFuture;
use crate::orchestrator::meta::SearchMeta;

/// Lote de escrita do índice (uma ou mais obras/episódios).
#[derive(Debug, Clone)]
pub struct IndexBatch {
    pub encoded: String,
    pub releases: Vec<ReleaseEntry>,
}

/// Lote de efeitos (fire-and-forget).
#[derive(Debug, Clone)]
pub struct EffectsBatch {
    pub encoded: String,
    pub effects: Vec<EffectEntry>,
}

/// Efeitos tardios. O gateway executa os efeitos com dono nativo; os demais
/// são tratados por quem implementa esta trait.
pub trait TailEffects: Send + Sync {
    fn effects<'a>(&'a self, batch: EffectsBatch) -> RouteFuture<'a, EffectsResponse>;
}

/// Sem efeitos: o orquestrador funciona (resposta e cache) e nada é entregue ao
/// Sem efeitos. Default do crate e usado pelo replay congelado.
pub struct NoopTailEffects;

impl TailEffects for NoopTailEffects {
    fn effects<'a>(&'a self, _batch: EffectsBatch) -> RouteFuture<'a, EffectsResponse> {
        Box::pin(async {
            Ok(EffectsResponse {
                ok: true,
                accepted: 0,
                rejected: 0,
            })
        })
    }
}

/// Um trabalho tardio. A ordem de execução é a da lista.
#[derive(Debug, Clone)]
pub enum TailJob {
    /// Grava o lote pós-filtro no índice de releases.
    IndexEnrich { releases: Vec<ReleaseEntry> },
    /// Refaz a checagem do debrid sem prazo de cliente e regrava o cache.
    DebridRefresh,
    /// Varredura pt-BR nos globais (só quando a coleta foi parcial).
    PtSweep {
        /// Prazo absoluto do passe tardio (sem deadline de cliente).
        deadline_at: i64,
    },
}

/// Tudo que o trabalho tardio precisa, já estabilizado (nada de referência à
/// requisição que morreu). O LOTE completo chega pelo `completion` da janela.
#[derive(Debug, Clone)]
pub struct TailPlan {
    pub encoded: String,
    pub meta: SearchMeta,
    pub jobs: Vec<TailJob>,
}

impl TailPlan {
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }
}
