//! Leitura da resposta do `checkcached` do TorBox: hashes em cache e a lista
//! de arquivos dos pedidos (saiu de `torbox_check.rs` pelo teto de linhas).

use std::collections::HashSet;

use adom_core::{dvd_title_parts, is_video, DebridFile};
use serde_json::Value;

use super::torbox_check::{file_path, file_size};
use super::CacheFile;

pub(super) struct BatchOut {
    pub(super) hashes: Vec<String>,
    pub(super) files: Vec<(String, Vec<CacheFile>)>,
}

/// Lista preserva a ordem. Mapa segue o `serde_json::Map` (chaves ordenadas).
pub(super) fn parse_cached(data: &Value, want: &HashSet<String>) -> BatchOut {
    let mut hashes = Vec::new();
    let mut files = Vec::new();
    for item in entries_of(data) {
        let hash = hash_of(&item);
        if hash.is_empty() || hashes.iter().any(|have| have == &hash) {
            continue;
        }
        let found = files_of(&item);
        // Fake "em cache" sem vídeo ("Godzilla Minus Zero 2026 1080p HD
        // h264- ETHEL", 2026-12-17): o play daria `no_video`. Sai do ⚡.
        if found.as_deref().is_some_and(without_video) {
            continue;
        }
        // Só o hash pedido: o lote pode misturar episódio avulso com pack.
        if let Some(found) = found.filter(|_| want.contains(&hash)) {
            files.push((hash.clone(), found));
        }
        hashes.push(hash);
    }
    BatchOut { hashes, files }
}

/// Nenhum arquivo de vídeo nem DVD em partes (que o play emenda): a mesma
/// conta do `NoVideo` do play. Lista vazia/ausente nunca chega aqui.
fn without_video(files: &[CacheFile]) -> bool {
    if files.iter().any(|file| is_video(&file.path)) {
        return false;
    }
    let list: Vec<DebridFile> = files
        .iter()
        .map(|file| DebridFile {
            path: file.path.clone(),
            size: file.size,
        })
        .collect();
    dvd_title_parts(&list).is_none()
}

fn entries_of(data: &Value) -> Vec<Value> {
    match data.get("data") {
        Some(Value::Array(rows)) => rows.clone(),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(hash, info)| {
                let mut obj = match info {
                    Value::Object(fields) => fields.clone(),
                    _ => serde_json::Map::new(),
                };
                obj.insert("hash".to_string(), Value::String(hash.clone()));
                Value::Object(obj)
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn hash_of(item: &Value) -> String {
    match item.get("hash") {
        Some(Value::String(text)) => text.to_lowercase(),
        Some(Value::Number(number)) => number.to_string().to_lowercase(),
        _ => String::new(),
    }
}

fn files_of(item: &Value) -> Option<Vec<CacheFile>> {
    let list = item.get("files")?.as_array()?;
    if list.is_empty() {
        return None;
    }
    Some(
        list.iter()
            .map(|file| CacheFile {
                path: file_path(file),
                size: file_size(file),
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "torbox_cached_tests.rs"]
mod tests;
