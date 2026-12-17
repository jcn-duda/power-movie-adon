use super::*;
use serde_json::json;

#[test]
fn opcoes_do_usuario_sobrepoem_o_default() {
    let fallback = BuildOptions::default();
    let opts = json!({
        "maxResults": 12,
        "qualities": ["1080p"],
        "preferDubbed": true,
        "max1080p": 5,
        "maxSd": 3,
        "brReservedPerQuality": 2,
        "candidatePoolFactor": 3,
        "indexerLimits": { "bludv": 3 },
        "indexerPriority": ["bludv"],
    });
    let out = build_options_from(&opts, &fallback);
    assert_eq!(out.max_results, 12.0);
    assert_eq!(out.qualities, vec!["1080p".to_string()]);
    assert!(out.prefer_dubbed);
    assert_eq!(out.quality_limits.get("1080p"), Some(&5.0));
    assert_eq!(
        out.quality_limits.get("SD"),
        Some(&3.0),
        "maxSd (SCHEMA), não maxSD"
    );
    assert_eq!(out.br_reserved_per_quality, 2.0);
    assert_eq!(out.candidate_pool_factor, 3.0);
    assert_eq!(out.indexer_limits.get("bludv"), Some(&3.0));
    assert_eq!(out.indexer_priority, vec!["bludv".to_string()]);
    // Campo ausente mantém o default do operador.
    assert_eq!(out.br_first, fallback.br_first);
    assert_eq!(out.br_reserved_slots, 6.0);
}

#[test]
fn defaults_do_operador_carregam_cotas_node_like() {
    let b = BuildOptions::default();
    assert_eq!(b.quality_limits.get("1080p"), Some(&2.0));
    assert_eq!(b.br_reserved_slots, 6.0);
    assert_eq!(b.br_reserved_per_quality, 1.0);
    assert_eq!(b.candidate_pool_factor, 4.0);
    assert_eq!(b.qualities, vec!["2160p", "1080p", "720p"]);
    let schema = b.to_schema_defaults();
    assert_eq!(schema["max1080p"], json!(2.0));
    assert_eq!(schema["brReservedSlots"], json!(6.0));
    assert_eq!(schema["brReservedPerQuality"], json!(1.0));
    assert_eq!(schema["maxSd"], json!(2.0));
    let cfg = OrchestratorConfig::default();
    assert_eq!(cfg.defaults["max1080p"], json!(2.0));
    assert_eq!(cfg.defaults["brReservedSlots"], json!(6.0));
    assert_eq!(cfg.defaults["brReservedPerQuality"], json!(1.0));
    // `dubbedOnly` nasce de `BLUDV_DUBBED_ONLY` (default TRUE) e é o MESMO
    // valor que o coletor BLUDV recebe para filtrar LEGENDADO no scrape.
    assert_eq!(cfg.defaults["dubbedOnly"], json!(true));
    let selection =
        crate::orchestrator::collect::RequestSelection::from_options(&cfg.defaults, false);
    assert!(
        selection.dubbed_only,
        "default do operador chega ao BludvSearchOpts"
    );
    // O `d=false` da URL vence o default (o Node faz o mesmo overlay).
    let off = crate::orchestrator::collect::RequestSelection::from_options(
        &json!({"dubbedOnly": false}),
        false,
    );
    assert!(!off.dubbed_only);
}

#[test]
fn fabrica_sem_chave_nao_liga_debrid() {
    let factory = AdapterDebridFactory::default();
    let ctx = DebridContext {
        service: "alldebrid".into(),
        api_key: String::new(),
        ..DebridContext::default()
    };
    assert!(!ctx.is_active());
    // Sem debrid ativo o check é no-op (Unknown): a entrada conta como
    // `debridKnown` no orquestrador.
    let mut check = factory.make(&ctx);
    assert_eq!(
        check.check(&RankingStream::default()),
        DebridAnswer::Unknown
    );
}

/// A janela da via instantânea cresce com a estabilidade da obra: estável
/// fica no teto, com release recente no piso, lançamento no teto curto.
#[test]
fn janela_instantanea_cresce_com_a_estabilidade() {
    use adom_core::{instant_window, InstantMeta, WorkRow};
    let cfg = OrchestratorConfig::default();
    let dia = 86_400_000;
    let hora = 3_600_000;
    let agora = 1_800_000_000_000;
    let janela = |coletada_ha: i64, estabilidade: i64, year: &str| {
        let works = [Some(WorkRow {
            passed_filter: 1,
            last_seen: agora - coletada_ha,
            first_seen: agora - coletada_ha - estabilidade,
        })];
        instant_window(
            &works,
            &InstantMeta {
                year,
                released: "",
                first_aired: "",
            },
            agora,
            cfg.magnet_bank_instant_min_ms,
            cfg.magnet_bank_instant_max_ms,
            cfg.magnet_bank_instant_fresh_max_ms,
        )
    };
    // Obra estável (sem release nova há 60 d): coleta de 20 d atrás ainda vale.
    let estavel = janela(20 * dia, 60 * dia, "2001");
    assert_eq!(estavel.window_ms, 30 * dia);
    // Obra com release nova há 1 d: fica no piso de 7 d.
    assert_eq!(janela(0, dia, "2001").window_ms, 7 * dia);
    assert_eq!(janela(0, 20 * dia, "2001").window_ms, 10 * dia);
    // Lançamento (ano corrente): teto curto de 5 h vence a estabilidade.
    assert_eq!(janela(0, 60 * dia, "2027").window_ms, 5 * hora);
}
