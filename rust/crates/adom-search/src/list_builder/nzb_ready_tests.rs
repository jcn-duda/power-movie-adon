//! ⚡ da faixa Usenet: só o que o debrid diz que JÁ está baixado na conta.

use std::collections::HashSet;

use super::tests::test_common::*;

const PRONTO: &str = "a08d5e832204d168af67d033ae7e2236";
const FRIO: &str = "1128b6d3766ead515850c3435dc8d61c";

/// Debrid sem torrent em cache e com um NZB pronto na conta.
struct UsenetStub {
    ready: HashSet<String>,
    asked: Vec<String>,
}

impl DebridCheck for UsenetStub {
    fn check(&mut self, _stream: &RankingStream) -> DebridAnswer {
        DebridAnswer::Unknown
    }

    fn nzb_ready(&mut self, guids: &[String]) -> HashSet<String> {
        self.asked.extend(guids.iter().cloned());
        self.ready.clone()
    }
}

fn nzb(title: &str, guid: &str) -> RawItem {
    RawItem {
        title: Some(title.into()),
        nzb_id: Some(guid.into()),
        indexer: Some("nzbgeek".into()),
        size_bytes: Some(4_000_000_000.0),
        ..RawItem::default()
    }
}

#[test]
fn nzb_pronto_na_conta_ganha_cached_e_sobe_na_faixa() {
    let ctx = base_ctx();
    let opts = BuildOptions {
        nzb_max_results: 3,
        dubbed_only: false,
        ..BuildOptions::default()
    };
    let raw = vec![
        nzb("Filme.Teste.2024.2160p.WEB-DL", FRIO),
        nzb("Filme.Teste.2024.1080p.WEB-DL", PRONTO),
    ];
    let mut debrid = UsenetStub {
        ready: HashSet::from([PRONTO.to_string()]),
        asked: Vec::new(),
    };
    let out = build(raw, &ctx, &opts, &mut debrid);
    let usenet: Vec<_> = out.streams.iter().filter(|s| s.nzb_id.is_some()).collect();
    assert_eq!(usenet.len(), 2, "{:?}", out.streams);
    assert_eq!(usenet[0].nzb_id.as_deref(), Some(PRONTO));
    assert!(usenet[0].cached);
    assert!(!usenet[1].cached);
    // Uma pergunta só, com os guids da faixa já cortada.
    assert_eq!(debrid.asked.len(), 2);
}

#[test]
fn debrid_sem_consulta_de_usenet_nunca_inventa_raio() {
    let ctx = base_ctx();
    let opts = BuildOptions {
        nzb_max_results: 3,
        dubbed_only: false,
        ..BuildOptions::default()
    };
    // `StubDebrid::all()` diz "em cache" para TODO hash: o NZB não tem hash e
    // não pode herdar isso — o default de `nzb_ready` é nenhum.
    let out = build(
        vec![nzb("Filme.Teste.2024.1080p.WEB-DL", PRONTO)],
        &ctx,
        &opts,
        &mut StubDebrid::all(),
    );
    let usenet: Vec<_> = out.streams.iter().filter(|s| s.nzb_id.is_some()).collect();
    assert_eq!(usenet.len(), 1);
    assert!(!usenet[0].cached);
}
