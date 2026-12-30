//! Falta de nomes no catálogo: TMDB fora × obra desconhecida × plano B.

use adom_core::WorkTarget;
use adom_store::{MagnetBankStore, ReleaseIndexStore};

use super::super::tests_harness::RecordingInvalidator;
use super::super::{
    BoxFuture, CrawlObra, IdentifyRequest, IdentifyVerdict, Ingest, IngestError, NativeStore,
    ObraCatalog, WorkKind, WorkNames,
};

type CatalogoDeTeste = Ingest<NativeStore, CatalogoSonda, RecordingInvalidator>;

/// Obra como `apply_page` monta de uma página com IMDb, título e ano.
fn obra() -> CrawlObra {
    CrawlObra {
        imdb: "tt777".to_string(),
        title: "Filme Teste".to_string(),
        year: Some(2024),
        kind: WorkKind::Movie,
    }
}

/// `names` falha sempre (como o `get_titles` fundindo miss e transitório);
/// o veredito do `identify` é configurável — é a distinção exigida.
struct CatalogoSonda {
    verdict: IdentifyVerdict,
    plano_b: Option<WorkNames>,
}

impl ObraCatalog for CatalogoSonda {
    fn identify<'a>(&'a self, _request: &'a IdentifyRequest) -> BoxFuture<'a, IdentifyVerdict> {
        let verdict = self.verdict.clone();
        Box::pin(async move { verdict })
    }

    fn names<'a>(&'a self, _obra: &'a CrawlObra) -> BoxFuture<'a, Option<WorkNames>> {
        Box::pin(async move { None })
    }

    fn fallback_names<'a>(&'a self, _obra: &'a CrawlObra) -> BoxFuture<'a, Option<WorkNames>> {
        let names = self.plano_b.clone();
        Box::pin(async move { names })
    }
}

/// `names_for` falha antes de qualquer escrita: o banco nem é tocado.
fn ingest_com(verdict: IdentifyVerdict) -> CatalogoDeTeste {
    ingest_com_plano_b(verdict, None)
}

fn ingest_com_plano_b(verdict: IdentifyVerdict, plano_b: Option<WorkNames>) -> CatalogoDeTeste {
    let store = NativeStore::new(
        MagnetBankStore::open_memory().expect("magnets.db em memória"),
        ReleaseIndexStore::open_memory().expect("idx em memória"),
    );
    Ingest::new(
        store,
        CatalogoSonda { verdict, plano_b },
        RecordingInvalidator::default(),
    )
}

/// A falha de `record` (para na primeira cerca: nomes do catálogo).
async fn falha(ingest: &CatalogoDeTeste, obra: &CrawlObra) -> IngestError {
    ingest
        .record(
            "hdr",
            obra,
            &[],
            WorkTarget {
                season: None,
                episode: None,
            },
            Default::default(),
            1_000,
        )
        .await
        .unwrap_err()
}

/// TMDB fora na falta de nomes: erro DISTINTO e retentável, sem gravar
/// veredito — a causa raiz das ~540 definitivas.
#[tokio::test]
async fn tmdb_fora_na_falta_de_nomes_e_retentavel_distinto() {
    let ingest = ingest_com(IdentifyVerdict::unavailable("tmdb-indisponivel"));
    let err = falha(&ingest, &obra()).await;
    assert_eq!(err, IngestError::CatalogUnavailable);
    assert!(err.retryable(), "TMDB fora volta com backoff");
    assert_eq!(err.as_str(), "catalogo-indisponivel");
}

/// Obra realmente sem nomes (catálogo de pé): continua como hoje.
#[tokio::test]
async fn obra_realmente_sem_nomes_continua_sem_nomes() {
    let ingest = ingest_com(IdentifyVerdict::identified("tt777"));
    let err = falha(&ingest, &obra()).await;
    assert_eq!(err, IngestError::CatalogNoNames);
    assert_eq!(err.as_str(), "catalogo-sem-nomes");
}

/// Sonda cega (sem ano): não consulta, mantém o veredito de hoje.
#[tokio::test]
async fn sonda_cega_sem_ano_nao_decide() {
    let mut obra = obra();
    obra.year = None;
    let ingest = ingest_com(IdentifyVerdict::unavailable("nao-consultado"));
    let err = falha(&ingest, &obra).await;
    assert_eq!(err, IngestError::CatalogNoNames);
}

fn nomes_do_plano_b() -> Option<WorkNames> {
    Some(WorkNames {
        names: vec!["Filme Teste".to_string()],
        year: Some(2024),
    })
}

/// TMDB de pé e sem a obra: os nomes do segundo catálogo destravam a entrega.
#[tokio::test]
async fn plano_b_destrava_obra_que_o_tmdb_nao_conhece() {
    let ingest = ingest_com_plano_b(IdentifyVerdict::identified("tt777"), nomes_do_plano_b());
    let names = ingest.names_for(&obra()).await.unwrap();
    assert_eq!(Some(names), nomes_do_plano_b());
}

/// TMDB fora é transitório: o plano B não substitui nomes melhores que voltam.
#[tokio::test]
async fn plano_b_nao_responde_por_tmdb_fora() {
    let verdict = IdentifyVerdict::unavailable("tmdb-indisponivel");
    let ingest = ingest_com_plano_b(verdict, nomes_do_plano_b());
    let err = ingest.names_for(&obra()).await.unwrap_err();
    assert_eq!(err, IngestError::CatalogUnavailable);
}
