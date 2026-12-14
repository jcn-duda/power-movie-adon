//! `adom-sources` — clientes de metadados e fontes da migração TS→Rust.
//!
//! ## Fase B.1 — Cinemeta / TMDB
//!
//! Porte de `src/utils/cinemeta.ts`, `tmdb.ts`, `tmdb-br-aliases.ts`,
//! `catalog-year.ts` e `tmdb-home-release.ts` (oráculo: branch `esm`), mais a
//! leitura de coleção que o `search-multiwork.ts` consome.
//!
//! O que o lookup garante:
//!
//! - **`find` duplo** (pt-BR e en-US) no MESMO prazo absoluto do caller. O
//!   canônico inglês sai SÓ de `title`/`name` da consulta en-US — nunca
//!   `original_*`, que repetiria o idioma de origem;
//! - **aliases BR** (`alternative_titles` só `iso_3166_1 = BR`) filtrados pelas
//!   travas que já moram no `adom-core` (`filter_br_aliases`, teto 2);
//! - **cache longo só com `ok:true`**: falha/timeout usa o TTL transitório
//!   curto. TTLs e store são injetáveis (`MetaStore`);
//! - **multiobra** (`belongs_to_collection` + partes, raiz do núcleo) e **data
//!   doméstica** (`tmdb-home-release`) como opt-ins de filme, sob teto próprio
//!   que nunca estende o prazo;
//! - **réguas do núcleo chamadas, não duplicadas**: `catalog_year_of`,
//!   `catalog_alt_year_of`, `filter_br_aliases`, `collection_root`,
//!   `dedupe_names`, `pre_home_release_contradicts`, `is_non_feature`;
//! - **falha de rede nunca derruba**: todo método devolve `Option`/parcial e
//!   loga `[sources]`; nada de `unwrap` em resposta de terceiro;
//! - **tipos públicos**, sem `serde_json::Value` vazando: o orquestrador
//!   consome [`MetaLookup`], [`Titles`], [`CinemetaMeta`] e [`CollectionInfo`].
//!
//! ## Fase B.2 — Jackett Torznab/JSON
//!
//! Módulo [`jackett`]: cliente HTTP alinhado a `src/providers/jackett*.ts`.
//! Globais agrupados / BR-slow isolados são responsabilidade do plano
//! (`adom-core::plan_jackett_queries`); aqui entram shaping (`strip_diacritics`
//! só sob `is_br`), breaker só em offline, `Link` com
//! `is_safe_download_url` + redirect manual, e falha → `[]` / outcome honesto.
//! Config via `JACKETT_URL` (default loopback `:9117`) e `JACKETT_API_KEY`
//! (nunca em log). A coleta é NATIVA: o orquestrador monta sempre Jackett,
//! Prowlarr, Torrentio, BLUDV e Mico (collectors em `adom-search`; exclusão
//! mútua jackett > prowlarr > torrentio > bludv > mico), sem env de seleção.
//!
//! ## Fase B — Prowlarr + Torrentio + BLUDV + Mico
//!
//! Módulos [`prowlarr`] e [`torrentio`]: clientes HTTP alinhados a
//! `src/providers/prowlarr.ts` e `torrentio.ts`. Prowlarr: `/api/v1/search`,
//! fail-open, chave fora de log, base loopback com guarda SSRF. Torrentio:
//! pool público, fail-open, breaker local, `fileIdx` preservado, fora dos
//! defaults de instalação. Coleta sempre nativa (sem opt-in).
//!
//! Módulos [`bludv`] e [`mico`]: busca por título (WordPress + protetor) e
//! busca por IMDb (addon Stremio), respectivamente. Fail-open → `[]`; gate
//! BLUDV pulado no caminho de busca; Mico com breaker local. Collectors
//! `BludvCollector` / `MicoCollector` montados sempre pelo orquestrador.
//!
//! BLUDV: identidade do Node (`tracker: "BLUDV"`, sem `indexer`/`sources`),
//! título/qualidade/fonte/áudio pelo contexto do botão, redirect `follow` com
//! SSRF em cada hop, concorrência limitada e `raw:v1` (`RawStore`) no caminho
//! vivo.
//!
//! Pendências da próxima fatia: composição multi-fonte (ex.: jackett+bludv),
//! pré-resolve BR (já no núcleo) e captura do magnet-bank.
//!
//! Fora do escopo B.1 (de propósito): busca por TÍTULO (`tmdb-search.ts`),
//! contagem de temporadas e `external_ids` da raspagem — são background-only
//! e entram com o motor de crawl.
//!
//! ```no_run
//! # async fn exemplo() -> Result<(), String> {
//! use adom_sources::{LookupOptions, MediaType, MetaSources, SourcesConfig};
//!
//! let config = SourcesConfig::default(); // preencha tmdb.api_key
//! let sources = MetaSources::with_memory_store(config)?;
//! let deadline = adom_sources::now_ms() + 1_500;
//! let meta = sources
//!     .lookup("tt0111161", MediaType::Movie, deadline, &LookupOptions::default())
//!     .await;
//! println!("{:?}", meta.title_pt);
//! # Ok(())
//! # }
//! ```

pub mod bludv;
mod cache;
mod cinemeta;
mod config;
mod http;
pub mod jackett;
pub mod mico;
pub mod nzbgeek;
pub mod prowlarr;
mod redact;
mod sources;
mod tmdb;
pub mod torrentio;
mod types;
mod wire;

pub use bludv::{
    BludvClient, BludvConfig, BludvOutcome, BludvRawItem, BludvSearchOpts, BLUDV_DEFAULT_URL,
};
pub use cache::{
    CacheValue, CollectionRead, HomeReleaseRead, MemoryMetaStore, MemoryRawStore, MetaStore,
    RawStore,
};
pub use cinemeta::CinemetaClient;
pub use config::{
    CinemetaConfig, SourcesConfig, TmdbConfig, CINEMETA_BASE, DEFAULT_USER_AGENT, TMDB_BASE,
};
pub use http::now_ms;
pub use jackett::{
    budget_for, shape_search_query, IndexerStatus, JackettClient, JackettConfig, JackettMediaType,
    JackettRawItem, QueryOutcome, SearchOptions, ALL_QUERY_INDEXER, JACKETT_DEFAULT_URL,
};
pub use mico::{
    fetch_streams, MicoClient, MicoConfig, MicoMediaType, MicoOutcome, MicoRawItem, MicoSearchArgs,
    MicoSearchOptions, MICO_DEFAULT_URL, MICO_ID,
};
pub use nzbgeek::{
    extract_nzb_guid, is_valid_nzb_guid, NzbDownloadError, NzbgeekClient, NzbgeekConfig,
    NzbgeekMediaType, NzbgeekOutcome, NzbgeekRawItem, NzbgeekSearchArgs, NZBGEEK_DEFAULT_URL,
    NZBGEEK_ID,
};
pub use prowlarr::{
    ProwlarrClient, ProwlarrConfig, ProwlarrOutcome, ProwlarrRawItem, PROWLARR_DEFAULT_URL,
    PROWLARR_USER_AGENT,
};
pub use sources::MetaSources;
pub use tmdb::TmdbClient;
// Busca por título e veredito de identificação: consumidos pelo `adom-crawl`
// (ingestão) e pelo `/find` do orquestrador. Reexportar aqui é o que dispensa o
// `#[allow(unused_imports)]` do módulo (que continua `mod tmdb;`).
pub use tmdb::{
    external_imdb_id, identify, search_by_title, select_candidate, series_started_by,
    year_within_tolerance, CandidateSelection, ExternalImdbResult, IdentifyInput, IdentifyOutcome,
    IdentifyResult, SearchByTitleOptions, SearchWorkType, TmdbSearchApi, TmdbSearchHit,
    TmdbSearchResult,
};
pub use torrentio::{
    TorrentioClient, TorrentioConfig, TorrentioMediaType, TorrentioOutcome, TorrentioRawItem,
    TorrentioSearchArgs, TORRENTIO_DEFAULT_URL,
};
pub use types::{
    CinemetaMeta, CollectionInfo, EpisodeAired, LookupOptions, MediaType, MetaLookup, Titles,
};
