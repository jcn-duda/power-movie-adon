/// Fatos da limpeza AllDebrid lidos do KV do próprio processo (feed de holds e
/// `held` do play), sem a rota do Node.
mod al_cleanup_facts;
/// Varreduras destrutivas da AllDebrid (agendador + fatos): nasce desligado e
/// só age com inventário e hold provados.
mod al_sweeps;
/// Worker do Chupim em modo preparado (sem dreno até a fase B).
mod autofetch;
/// Catálogo de indexers do Jackett no gateway (F4.2): cache/refresh + rota.
mod br_coverage;
/// Parte de I/O da cobertura BR (leitores do cache.db, laço e rota admin).
mod br_coverage_io;
mod catalog_admin;
mod config;
/// Duração tocável das partes de DVD cujo relógio volta (`/resolve`).
mod disc_probe;
/// Interrogatório de áudio do tail (T3-L7a): fila e veredito sem o Node.
mod dub_audit;
mod dub_audit_writes;
mod file_evidence_source;
mod file_sizes_source;
/// Colhedor nativo (`adom-harvest`) rodando DENTRO do gateway (Fase 5).
mod harvest;
mod harvest_effect;
/// Rotas do banco de magnets (import no boot/admin) — ver o módulo.
mod magnet_bank_admin;
/// `GET /magnet-bank/export`: streaming NDJSON do acervo (o Node vira proxy).
mod magnet_bank_export;
mod magnet_bank_status_memo;
/// Flush dos contadores `meta.*` no KV nativo: a janela de medição do
/// fallback sobrevive ao deploy (Fatia 0 do corte dos metadados).
mod meta_metrics_flush;
mod next_episode_prefetch;
/// Chave AllDebrid do operador para as rotinas de fundo (varreduras/inventário).
mod operator_account;
mod ownership_admin;
mod play_effects_native;
mod proxy;
/// Aquecimento do Real-Debrid (T3-L7b): fila em RAM + sonda com gate AIMD.
mod rd_warmer;
mod resolve_bridge;
mod resolve_hint;
mod resolve_native;
mod resolve_nzb;
mod resolve_prefetch;
mod store_admin;
mod stream;
mod tail_effects;

/// Duplos do interrogatório de áudio, compartilhados pelos testes do crate.
#[cfg(test)]
#[path = "dub_audit_fakes.rs"]
mod dub_audit_fakes;

#[cfg(test)]
mod tests;

/// `GATEWAY=on` ocupa a 7000. Qualquer outro valor serve só a API interna
/// do debrid e não chama o proxy.
fn gateway_on(value: &str) -> bool {
    value == "on"
}

#[tokio::main]
async fn main() {
    let gateway = std::env::var("GATEWAY").unwrap_or_default();
    if gateway_on(&gateway) {
        run_gateway().await;
    } else {
        run_debrid_api().await;
    }
}

async fn run_gateway() {
    let config = match config::Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("[gateway] {err}");
            std::process::exit(1);
        }
    };
    // Falha da API não derruba a 7000: painel e rotas do Node seguem no proxy.
    // (O `/stream` e o `/resolve` já são deste processo.)
    match adom_debrid::api::config_from_env() {
        Ok(internal) => {
            tokio::spawn(async move {
                if let Err(err) = adom_debrid::api::serve(internal).await {
                    eprintln!("[debrid] {err}");
                }
            });
        }
        Err(err) => eprintln!("[debrid] API interna não sobe: {err}"),
    }
    // Faxina do cache.db em thread própria: o WAL pode segurar o DELETE e a
    // porta 7000 não espera por ele. Falha só adia para o próximo boot.
    std::thread::spawn(|| {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as i64);
        let done = adom_store::NativeKv::open(&adom_store::default_cache_db_path())
            .and_then(|kv| kv.boot_housekeeping(now_ms));
        match done {
            Ok(done) => println!("[gateway] faxina do cache.db: {done:?}"),
            Err(err) => eprintln!("[gateway] faxina do cache.db falhou: {err}"),
        }
    });
    // Flush dos contadores `meta.*`: reidrata o deploy anterior e grava por
    // minuto. Independente do proxy — a 8710 pura não precisa dele.
    meta_metrics_flush::spawn_from_env();
    // Cobertura BR da coorte popular (F3.1): laço de fundo, só leitura do cache.db.
    br_coverage_io::spawn_from_env();
    // O warmer, o worker do Chupim e o agendador das varreduras da AllDebrid
    // são construídos no boot do gateway, junto com o tail que os recebe
    // (`proxy::run`): o gateway é o dono único do spawn.
    if let Err(err) = proxy::run(config).await {
        eprintln!("[gateway] {err}");
        std::process::exit(1);
    }
}

/// Sem o gateway este processo é só a 8710. Config ou serve que falham
/// encerram o processo; o proxy da 7000 não entra neste caminho.
async fn run_debrid_api() {
    let internal = match adom_debrid::api::config_from_env() {
        Ok(internal) => internal,
        Err(err) => {
            eprintln!("[debrid] {err}");
            std::process::exit(1);
        }
    };
    if let Err(err) = adom_debrid::api::serve(internal).await {
        eprintln!("[debrid] {err}");
        std::process::exit(1);
    }
}
