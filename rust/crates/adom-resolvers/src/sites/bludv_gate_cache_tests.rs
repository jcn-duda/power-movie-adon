//! Cache do portão: sobrevive ao restart, respeita TTL/teto e aceita arquivo
//! ruim sem derrubar nada.

use super::*;

const GATE: &str = "https://bludv4.com/gate/go/5177101d4a034ef9?p=69974";
const MAGNET: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Teste";
const HOUR: u64 = 3_600_000;

/// Arquivo exclusivo do teste na pasta temporária do sistema.
struct TempFile(PathBuf);

impl TempFile {
    fn new() -> Self {
        let name = format!("adom-gate-{}.json", uuid::Uuid::new_v4());
        Self(std::env::temp_dir().join(name))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn magnet_liberado_sobrevive_ao_restart() {
    let file = TempFile::new();
    let first = GateCache::new(10, HOUR);
    assert_eq!(first.attach(file.0.clone()), 0, "primeira subida é vazia");
    first.set(GATE, MAGNET);
    first.save();

    let second = GateCache::new(10, HOUR);
    assert_eq!(second.attach(file.0.clone()), 1);
    assert_eq!(second.get(GATE).as_deref(), Some(MAGNET));
}

#[test]
fn vencido_e_magnet_torto_nao_voltam_do_disco() {
    let file = TempFile::new();
    let entries = HashMap::from([
        ("velho".to_string(), (MAGNET.to_string(), 1)),
        ("torto".to_string(), ("http://x".to_string(), now_ms())),
        (GATE.to_string(), (MAGNET.to_string(), now_ms())),
    ]);
    write_file(&file.0, &entries).unwrap();
    let cache = GateCache::new(10, HOUR);
    assert_eq!(cache.attach(file.0.clone()), 1);
    assert!(cache.get("velho").is_none() && cache.get("torto").is_none());
}

#[test]
fn arquivo_ilegivel_recomeca_vazio_e_volta_a_gravar() {
    let file = TempFile::new();
    std::fs::write(&file.0, b"{quebrado").unwrap();
    let cache = GateCache::new(10, HOUR);
    assert_eq!(cache.attach(file.0.clone()), 0);
    cache.set(GATE, MAGNET);
    cache.save();
    assert_eq!(read_file(&file.0).len(), 1);
}

#[test]
fn pasta_inexistente_nao_perde_a_memoria() {
    let cache = GateCache::new(10, HOUR);
    cache.attach(std::env::temp_dir().join("adom-nao-existe/x/gate.json"));
    cache.set(GATE, MAGNET);
    cache.save();
    assert_eq!(cache.get(GATE).as_deref(), Some(MAGNET));
}

#[test]
fn teto_descarta_o_mais_velho_e_ttl_zero_desliga() {
    let cache = GateCache::new(2, HOUR);
    let now = now_ms();
    cache.set_at("a", MAGNET, now - 3);
    cache.set_at("b", MAGNET, now - 2);
    cache.set_at("c", MAGNET, now - 1);
    assert!(cache.get("a").is_none());
    assert!(cache.get("b").is_some() && cache.get("c").is_some());

    let off = GateCache::new(2, 0);
    off.set(GATE, MAGNET);
    assert!(off.get(GATE).is_none());
}
