use std::sync::Arc;

use super::internal_routes::InternalRoutes;

use super::account::{try_native_account_source, AccountInventorySource};
use super::{KnownBroken, Orchestrator, SharedBank, SharedIndex};

impl Orchestrator {
    /// Injeta explicitamente as rotas internas (metadados/efeitos/tail).
    pub fn with_internal_routes(mut self, routes: Arc<dyn InternalRoutes>) -> Self {
        self.routes = Some(routes);
        self
    }

    /// Injeta a fonte do inventário da conta (teste ou integração própria).
    pub fn with_account_source(mut self, source: Arc<dyn AccountInventorySource>) -> Self {
        self.account = Some(source);
        self
    }

    /// Monta a fonte NATIVA do inventário. É a única fonte da conta; sem ela
    /// (não chamado) a conta fica fora da busca.
    pub fn with_native_account(mut self) -> Self {
        self.account = try_native_account_source(&self.config);
        self
    }

    /// Fonte atual do inventário (`None` = sem injeção).
    pub fn account_source(&self) -> Option<&Arc<dyn AccountInventorySource>> {
        self.account.as_ref()
    }

    /// Injeta o índice de releases nativo.
    pub fn with_index_source(mut self, index: SharedIndex) -> Self {
        self.index = Some(index);
        self
    }

    /// Injeta o banco de magnets nativo.
    pub fn with_bank_source(mut self, bank: SharedBank) -> Self {
        self.bank = Some(bank);
        self
    }

    /// O índice nativo injetado, quando houver.
    pub fn index_source(&self) -> Option<&SharedIndex> {
        self.index.as_ref()
    }

    /// `true` quando o banco nativo foi injetado.
    pub fn bank_source(&self) -> Option<&SharedBank> {
        self.bank.as_ref()
    }

    /// Injeta a evidência `bad`/`lie` da conta (o `cache.db` do Node lido pelo
    /// gateway). `None` mantém o build sem poda — o caminho Node continua
    /// marcando `broken` nos itens que ELE coleta.
    pub fn with_known_broken(mut self, source: Arc<dyn KnownBroken>) -> Self {
        self.known_broken = Some(source);
        self
    }

    /// `true` quando a poda `bad`/`lie` nativa está ativa (diagnóstico).
    pub fn known_broken_source(&self) -> Option<&Arc<dyn KnownBroken>> {
        self.known_broken.as_ref()
    }
}
