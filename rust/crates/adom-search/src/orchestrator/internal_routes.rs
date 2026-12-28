//! Traits das rotas internas usadas pelo replay congelado.
//!
//! Coleta, índice de releases e banco de magnets NÃO passam mais por aqui: são
//! nativos (`Collector`/`IdxStore`/`MagnetBankStore`). O único resíduo do Node é
//! o replay congelado (`fallback_injected`), que injeta o RESULTADO gravado do
//! caso.
//!
//! Metadados e efeitos de produção são nativos. O replay congelado (`FrozenRoutes`)
//! injeta respostas gravadas sem rede ou servidor.
//!
//! Traits permitem que os testes do orquestrador não dependam de um Node no ar.

use crate::internal_types::{MetaRequest, MetaResponse};
use std::future::Future;
use std::pin::Pin;

/// Futuro das rotas internas (boxed: trait object estável sem `async_trait`).
pub type RouteFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// `POST /internal/search/meta` — SÓ o replay congelado implanta esta trait
/// (rotas gravadas em memória). O caminho de produção não consulta metadado no
/// Node desde o passo 2 do corte de 2026-10-31.
pub trait MetaRoutes: Send + Sync {
    fn meta<'a>(&'a self, req: MetaRequest) -> RouteFuture<'a, MetaResponse>;
}

/// Itens congelados da reserva 📦, exclusivos do replay de testes.
pub trait FallbackRoutes: Send + Sync {
    /// Itens da reserva 📦 gravados pelo oráculo histórico.
    ///
    /// O replay congelado usa `Some(items)` porque o
    /// caso grava o RESULTADO (`inputs/fallback.json`), não as linhas do banco
    /// — sem isto a reserva some da lista e todo item dela perde o selo 📦
    /// (medido: dragon-ball-z, dahmer, naruto).
    fn fallback_injected<'a>(&'a self) -> RouteFuture<'a, Option<Vec<serde_json::Value>>> {
        Box::pin(async { Ok(None) })
    }
}
