//! Camada de acesso ao `crawl.db` (SQLite via rusqlite).
//!
//! Responsabilidades:
//! - **schema**: DDL das tabelas `crawl_url`, `crawl_run`, `crawl_state` e
//!   migração idempotente.
//! - **ops**: `CrawlStore` com todas as operações (upsert, take_next,
//!   mark_result, counters, state, runs, etc.).
//! - **gate_ops**: operações de portão (`crawl_gate` + status `gate-pending`).
//! - **admin_ops**: ações administrativas do painel — `clear_site` (com o
//!   veredito da sonda preservado), reenfileiragens (`inflight`, `errors`,
//!   `no-work`, `simulated`) e reparos únicos de boot, com a mesma SQL do
//!   `crawl-store.ts`/`crawl-actions.ts`.
//!
//! Port Rust do TypeScript `utils/crawl-store-migrate.ts` + `utils/crawl-store.ts`.

mod admin_ops;
mod gate_ops;
/// Enfileiramento/consulta da lane do Mico (descoberta própria).
pub mod mico_ops;
pub mod ops;
/// Leituras do painel (`/crawl/site-snapshot`): só SELECT, em `impl CrawlStore`.
pub mod read_ops;
pub mod schema;
pub mod types;
/// Identidade de página (`url_key` = caminho da URL) — porta de `crawl-url-key.ts`.
pub mod url_key;

#[cfg(test)]
mod read_ops_tests;
#[cfg(test)]
mod tests;
// Segunda metade dos testes da camada store: separada para a fonte .rs ficar
// abaixo da catraca de 400 linhas do CI Rust; reusa os helpers de `tests`.
#[cfg(test)]
mod tests_part2;
// Terceira metade: regras novas da fila (skip_sites, prioridade por IMDb,
// adiamento 429/503, reparo das tries) e a sonda no `clear_site` — mantém a
// fonte de teste sob a catraca de 400 linhas do CI Rust.
#[cfg(test)]
mod tests_part3;
// Quarta metade: melhorias medidas em 2026-11-15 (fresh-first dos portões,
// terminal de expirado, reparos de boot e revisita de no-torrent) — catraca.
#[cfg(test)]
mod gate_ops_tests;
#[cfg(test)]
mod tests_repairs;

// Re-exports para conveniência do consumidor.
pub use admin_ops::{RequeueReport, CURSOR_MOVIE_KEY, CURSOR_TV_SHOW_KEY, LEGACY_CURSOR_KEY};
pub use mico_ops::EnqueueReport;
pub use ops::{CrawlStore, MarkResult, StatusCounters, StoreError, UrlRow};
