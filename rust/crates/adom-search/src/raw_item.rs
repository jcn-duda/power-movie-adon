//! Item CRU da coleta — a entrada do BUILD da lista (porte do `RawItem` de
//! `types/domain.d.ts`, limitado ao que o construtor lê).
//!
//! A janela de coleta (`collection_window`) é genérica em `T`; o build consome
//! `Vec<RawItem>`. Campos `_*` do TS NÃO existem aqui: `is_br` é CAMPO
//! (invariante 2 — origem BR nunca é regex de título como única fonte) e a
//! marca de pack multiobra admitido é refeita a cada build (o lote cru vem do
//! cache `raw:v1`, compartilhado; mutá-lo persistiria estado — o TS clona).

use adom_core::{extract_info_hash, magnet_display_name};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawItem {
    /// Título da release (Jackett/BR/índice).
    pub title: Option<String>,
    /// `Title` — variação que algumas fontes mandam.
    pub title_pascal: Option<String>,
    pub magnet: Option<String>,
    pub magnet_uri: Option<String>,
    pub guid: Option<String>,
    /// btih cru (pode vir com `magnet:?xt=...`).
    pub info_hash: Option<String>,
    /// `PublishDate` em ms desde a época (quando a fonte publica).
    pub published_at: Option<f64>,
    /// Seeders publicados. Fonte BR manda placeholder (`1`) — nunca corte por
    /// isto antes do debrid (invariante 3).
    pub seeders: Option<f64>,
    /// Tamanho em bytes quando medido (`fsz`/cabeçalho).
    pub size_bytes: Option<f64>,
    /// Id do indexer/fonte (rótulo da coluna e teto por indexer).
    pub indexer: Option<String>,
    /// Lista `tracker:...` do item P2P.
    pub sources: Vec<String>,
    /// ORIGEM BR é campo (`isBr` do provider); `looks_pt_br` também liga.
    pub is_br: bool,
    /// Item do inventário da conta do debrid.
    pub from_account: bool,
    /// Veio de reserva (fallback do banco): entra no 📦 e no `fallbackBlocked`.
    pub from_fallback: bool,
    /// Foto do índice (`fromSnapshot`): exibe 📦 até a promoção tardia, mas NÃO
    /// é reserva bloqueada (no TS, `_fromSnapshot` não entra no `fallbackBlocked`).
    pub from_snapshot: bool,
    /// Só exibição: o hash veio do banco e o vivo o confirmou. Mantém o 📦 na
    /// promoção tardia sem ser reserva (não pesa no `hasFallback`/TTL).
    pub in_bank: bool,
    /// Mentira comprovada de áudio (`DubLieError`).
    pub lied: bool,
    /// O banco de magnets da CONTA já provou o hash quebrado (bad/lie/dead/miss):
    /// corta antes da checagem do debrid (`pruneKnownBroken` do Node).
    pub broken: bool,
    /// Prova de ARQUIVO (`applyFileEvidence` do Node, vinda do índice):
    /// `Some("")` é prova de release EN, não ausência de prova.
    pub proven_audio: Option<String>,
    pub proven_name: Option<String>,
    pub proven_quality: Option<String>,
    /// Origem BR só pelo indexer, sem promessa de áudio (`brOriginOnly`).
    pub br_origin_only: bool,
    /// DUAL global que começa com o nome pt do TMDB (`ptTitleDual`): prova BR.
    pub pt_title_dual: bool,
    pub pt_original_work: bool, // obra nacional: ver `apply_pt_original_work`
    pub en_original_work: bool, // obra de título original inglês: idem
    /// Rótulo do tracker para exibição (`tracker || Tracker || Indexer` do
    /// Jackett, ex.: "Rede Torrent"); `indexer` segue sendo o id das cotas.
    pub tracker: Option<String>,
    /// Fonte gravada no índice (`mediaSource`) para raw sem magnet.
    pub media_source: Option<String>,
    /// `dn=` do acervo (`magnets.db`) para o item do índice, sem magnet. Só a
    /// origem BR lê ([`RawItem::origin_dn`]): filtros e play seguem sem `dn`.
    pub bank_dn: Option<String>,
    /// O acervo já aprovou este hash em outras obras — refeito a cada build.
    pub shared_by_other_works: bool,
    /// Hash vivo que o acervo grava como BR dublado sem mentira — refeito a cada build.
    pub bank_br_dub: bool,
    /// Pack multiobra ADMITIDO (opt-in TMDB) — refeito a cada build.
    pub multi_work_admitted: bool,
    /// Identificador NZB (guid de 32-hex) para a faixa paralela Usenet.
    pub nzb_id: Option<String>,
    /// Campos públicos preservados que o build não lê.
    pub extra: Map<String, Value>,
}

impl RawItem {
    pub fn is_nzb(&self) -> bool {
        self.nzb_id.as_deref().is_some_and(|id| !id.is_empty())
    }

    /// `item.title || item.Title || ''`.
    pub fn title_text(&self) -> &str {
        self.title
            .as_deref()
            .filter(|t| !t.is_empty())
            .or_else(|| self.title_pascal.as_deref().filter(|t| !t.is_empty()))
            .unwrap_or("")
    }

    /// `String(extractInfoHash(r.infoHash || r.magnet || '') || '').toLowerCase()`.
    pub fn hash(&self) -> String {
        let raw = self
            .info_hash
            .as_deref()
            .filter(|h| !h.is_empty())
            .or(self.magnet.as_deref());
        extract_info_hash(raw.unwrap_or("")).unwrap_or_default()
    }

    /// Hash canônico do `hashOf` do banco (`src/utils/magnet-bank-merge.ts`):
    /// tenta `infoHash`, `magnet`, `MagnetUri` e `Guid` EM ORDEM até um válido.
    /// [`RawItem::hash`] escolhe o primeiro campo preenchido antes de extrair.
    /// Já `bank_hash` tenta extrair de cada candidato até achar um válido,
    /// como o `hashOf` usado pelo `liveHashes` do Node.
    pub(crate) fn bank_hash(&self) -> String {
        [
            self.info_hash.as_deref(),
            self.magnet.as_deref(),
            self.magnet_uri.as_deref(),
            self.guid.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find_map(|candidate| {
            extract_info_hash(candidate)
                .map(|hash| hash.trim().to_lowercase())
                .filter(|hash| !hash.is_empty())
        })
        .unwrap_or_default()
    }

    /// `magnetDisplayName(r)`: o `dn=` do primeiro campo preenchido.
    pub fn dn(&self) -> String {
        magnet_display_name(
            self.magnet.as_deref(),
            self.magnet_uri.as_deref(),
            self.guid.as_deref(),
        )
    }

    /// `dn=` que a origem BR lê: o do próprio item ou, sem ele, o do acervo.
    pub fn origin_dn(&self) -> String {
        let own = self.dn();
        if own.is_empty() {
            self.bank_dn.clone().unwrap_or_default()
        } else {
            own
        }
    }

    pub fn to_relevance(&self) -> adom_core::RelevanceItem {
        adom_core::RelevanceItem {
            title: self.title.clone(),
            title_pascal: self.title_pascal.clone(),
            magnet: self.magnet.clone(),
            magnet_uri: self.magnet_uri.clone(),
            guid: self.guid.clone(),
            is_br: self.is_br,
            media_source: self.media_source.clone(),
            bank_dn: self.bank_dn.clone(),
            shared_by_other_works: self.shared_by_other_works,
        }
    }

    pub fn to_episode_filter(&self) -> adom_core::EpisodeFilterItem<'_> {
        adom_core::EpisodeFilterItem {
            title: self.title.as_deref(),
            title_pascal: self.title_pascal.as_deref(),
            magnet: self.magnet.as_deref(),
            magnet_uri: self.magnet_uri.as_deref(),
            guid: self.guid.as_deref(),
            info_hash: self.info_hash.as_deref(),
            from_account: self.from_account,
            is_br: self.is_br,
        }
    }
}

/// `Value` de um campo extra quando é string não vazia.
pub fn extra_str<'a>(item: &'a RawItem, key: &str) -> Option<&'a str> {
    item.extra
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// `Value` opaco do collect → [`RawItem`] (campos que o build lê).
pub fn raw_item_from_value(v: &Value) -> RawItem {
    let str_of = |keys: &[&str]| {
        keys.iter().find_map(|k| {
            v.get(*k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
    };
    let f64_of = |keys: &[&str]| {
        keys.iter().find_map(|k| {
            v.get(*k).and_then(|x| match x {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.parse().ok(),
                _ => None,
            })
        })
    };
    let bool_of = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    let sources = v
        .get("sources")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    // `fileIdx` do Torrentio: campo PÚBLICO que o Node preserva inteiro no
    // item cru (truncado no provider). Não é consumido no build/play, mas
    // precisa atravessar a travessia Node→Rust sem sumir (o `to_wire` do
    // index-write devolve o que a fonte publicou).
    let mut extra = Map::new();
    if let Some(file_idx) = v.get("fileIdx").filter(|x| x.is_number() || x.is_string()) {
        extra.insert("fileIdx".into(), file_idx.clone());
    }
    RawItem {
        title: str_of(&["title"]),
        title_pascal: str_of(&["Title"]),
        magnet: str_of(&["magnet"]),
        magnet_uri: str_of(&["magnetUri", "magnet_uri"]),
        guid: str_of(&["guid"]),
        nzb_id: str_of(&["nzbId", "nzb_id"]),
        info_hash: str_of(&["infoHash", "info_hash"]),
        published_at: f64_of(&["publishedAt", "PublishDate", "published_at"]),
        seeders: f64_of(&["seeders"]),
        size_bytes: known_size(f64_of(&["sizeBytes", "size", "size_bytes"])),
        indexer: str_of(&["indexer"]),
        sources,
        is_br: bool_of("isBr") || bool_of("is_br"),
        from_account: bool_of("fromAccount") || bool_of("from_account"),
        from_fallback: bool_of("fromFallback") || bool_of("from_fallback"),
        from_snapshot: bool_of("fromSnapshot") || bool_of("from_snapshot"),
        in_bank: bool_of("inBank"),
        lied: bool_of("lied"),
        broken: bool_of("broken"),
        proven_audio: v
            .get("provenAudio")
            .and_then(Value::as_str)
            .map(str::to_string),
        proven_name: str_of(&["provenName"]),
        proven_quality: str_of(&["provenQuality"]),
        br_origin_only: bool_of("brOriginOnly"),
        pt_title_dual: bool_of("ptTitleDual"),
        tracker: str_of(&["tracker", "Tracker", "Indexer"]),
        media_source: str_of(&["mediaSource"]),
        extra,
        ..RawItem::default()
    }
}

// ── Fio (rotas internas do Node) ───────────────────────────────────────────

impl RawItem {
    /// De volta ao fio, para o `index-write`: os campos originais (preservados
    /// em `extra`) com os normalizados por cima. Nada de campo interno novo —
    /// o Node grava o índice com o que a fonte publicou.
    pub fn to_wire(&self) -> Value {
        let mut map = self.extra.clone();
        let mut put = |key: &str, value: Value| {
            map.insert(key.to_string(), value);
        };
        if let Some(title) = &self.title {
            put("title", Value::String(title.clone()));
        }
        if let Some(title) = &self.title_pascal {
            put("Title", Value::String(title.clone()));
        }
        if let Some(magnet) = &self.magnet {
            put("magnet", Value::String(magnet.clone()));
        }
        if let Some(uri) = &self.magnet_uri {
            put("MagnetUri", Value::String(uri.clone()));
        }
        if let Some(guid) = &self.guid {
            put("Guid", Value::String(guid.clone()));
        }
        if let Some(hash) = &self.info_hash {
            put("infoHash", Value::String(hash.clone()));
        }
        if let Some(seeders) = self.seeders.and_then(serde_json::Number::from_f64) {
            put("seeders", Value::Number(seeders));
        }
        if let Some(size) = self.size_bytes.and_then(serde_json::Number::from_f64) {
            put("size", Value::Number(size));
        }
        if let Some(indexer) = &self.indexer {
            put("indexer", Value::String(indexer.clone()));
        }
        // O BLUDV do Node publica `tracker` (rótulo "BLUDV") e NÃO `indexer`;
        // sem o campo no fio o índice perderia a origem do item nativo.
        if let Some(tracker) = &self.tracker {
            put("tracker", Value::String(tracker.clone()));
        }
        if !self.sources.is_empty() {
            put(
                "sources",
                Value::Array(
                    self.sources
                        .iter()
                        .map(|s| Value::String(s.clone()))
                        .collect(),
                ),
            );
        }
        if self.is_br {
            put("isBr", Value::Bool(true));
        }
        if self.from_account {
            put("fromAccount", Value::Bool(true));
        }
        if self.from_fallback {
            put("fromFallback", Value::Bool(true));
        }
        if self.from_snapshot {
            put("fromSnapshot", Value::Bool(true));
        }
        if self.in_bank {
            put("inBank", Value::Bool(true));
        }
        if self.lied {
            put("lied", Value::Bool(true));
        }
        if let Some(published) = self.published_at.and_then(serde_json::Number::from_f64) {
            put("publishedAt", Value::Number(published));
        }
        Value::Object(map)
    }
}

/// Tamanho conhecido do item (`search-names.ts`: `UNKNOWN_SIZE_MAX` /
/// `IMPLAUSIBLE_SIZE_MIN`). Fontes BR mandam 1 KB quando o post não publica
/// tamanho; sem esta limpeza o nativo pintava `💾 1.00 KB` e o Node não.
///
/// Visível no crate porque o coletor NATIVO (que não passa por
/// [`raw_item_from_value`]) também precisa desta régua — senão o tamanho só
/// seria limpo no caminho do Node e a mesma release sairia diferente.
pub(crate) fn known_size(value: Option<f64>) -> Option<f64> {
    const UNKNOWN_SIZE_MAX: f64 = 1024.0;
    const IMPLAUSIBLE_SIZE_MIN: f64 = 500.0 * 1024.0 * 1024.0 * 1024.0;
    value.filter(|bytes| *bytes > UNKNOWN_SIZE_MAX && *bytes < IMPLAUSIBLE_SIZE_MIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titulo_cai_no_title_e_depois_no_title_pascal() {
        let mut item = RawItem::default();
        assert_eq!(item.title_text(), "");
        item.title_pascal = Some("Pascal".into());
        assert_eq!(item.title_text(), "Pascal");
        item.title = Some("normal".into());
        assert_eq!(item.title_text(), "normal");
    }

    #[test]
    fn hash_vem_do_info_hash_ou_do_magnet_minusculo() {
        let mut item = RawItem::default();
        assert_eq!(item.hash(), "");
        item.magnet =
            Some("magnet:?xt=urn:btih:ABCDEF0123456789ABCDEF0123456789ABCDEF01&dn=x".into());
        assert_eq!(item.hash(), "abcdef0123456789abcdef0123456789abcdef01");
        item.info_hash = Some("0123456789ABCDEF0123456789ABCDEF01234567".into());
        assert_eq!(item.hash(), "0123456789abcdef0123456789abcdef01234567");
        item.info_hash = Some("0".repeat(40));
        assert_eq!(item.hash(), "");
    }

    /// `fileIdx` do Torrentio (campo público do item cru) atravessa a travessia
    /// Node→Rust e volta no `to_wire`; valor não numérico/booleano é ignorado.
    #[test]
    fn file_idx_do_wire_fica_no_extra_e_volta() {
        let item = raw_item_from_value(&serde_json::json!({
            "title": "Filme 2024",
            "infoHash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "indexer": "torrentio",
            "fileIdx": 3,
        }));
        assert_eq!(item.extra.get("fileIdx"), Some(&serde_json::json!(3)));
        let wire = item.to_wire();
        assert_eq!(wire.get("fileIdx"), Some(&serde_json::json!(3)));
        assert_eq!(
            wire.get("indexer").and_then(Value::as_str),
            Some("torrentio")
        );

        let sem = raw_item_from_value(&serde_json::json!({
            "title": "x",
            "fileIdx": null,
        }));
        assert!(!sem.extra.contains_key("fileIdx"));
    }
}
