use super::indexer_list;

#[test]
fn lista_de_indexers_trim_e_default() {
    assert_eq!(
        indexer_list(Some(" bludv-cardigann, ,nerdfilmes "), ""),
        vec!["bludv-cardigann".to_string(), "nerdfilmes".to_string()]
    );
    let ab = vec!["a".to_string(), "b".to_string()];
    // Valor presente: split simples (sem default envolvido).
    assert_eq!(indexer_list(Some("a,b"), "x"), ab);
    // Ausente e `""` são falsy: caem no default (que pode ser vazio — ji
    // automático NÃO é replicado no nativo).
    assert_eq!(indexer_list(None, ""), Vec::<String>::new());
    assert_eq!(indexer_list(None, "a,b"), ab);
    assert_eq!(indexer_list(Some(""), "a,b"), ab);
    // `"   "` é TRUTHY no Node: `list()` apara e devolve `[]` — lista
    // VAZIA, nunca o default (mesma régua da sonda do colhedor).
    assert!(indexer_list(Some("   "), "a,b").is_empty());
    assert!(indexer_list(Some(" , , "), "a,b").is_empty());
}

/// Sem env, a janela instantânea do gateway é a do `adom-search`: é ela
/// que decide em produção, não os números do `config/cache.ts` do Node.
#[test]
fn janela_instantanea_sem_env_vem_do_adom_search() {
    let cfg = super::orchestrator_config_from_env();
    assert_eq!(cfg.magnet_bank_instant_min_ms, 7 * 86_400_000);
    assert_eq!(cfg.magnet_bank_instant_max_ms, 30 * 86_400_000);
    assert_eq!(cfg.magnet_bank_instant_fresh_max_ms, 5 * 3_600_000);
}
