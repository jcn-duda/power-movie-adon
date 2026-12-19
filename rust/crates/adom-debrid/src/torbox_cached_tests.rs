use std::collections::HashSet;

use serde_json::json;

use super::parse_cached;

/// Godzilla Minus Zero "1080p HD h264- ETHEL" (2026-12-17): o TorBox diz "em
/// cache", mas só há executável/texto — o play daria `no_video`. Sai do ⚡.
/// DVD em partes (o play emenda), lista vazia ou ausente e o vídeo comum ficam.
#[test]
fn em_cache_sem_video_sai_do_raio() {
    let vob = |n: u32| json!({"short_name": format!("VIDEO_TS/VTS_01_{n}.VOB"), "size": 1_073_741_824u64});
    let data = json!({"success": true, "data": [
        {"hash": "AAAA", "files": [
            {"short_name": "Godzilla.Minus.Zero.2026.1080p.exe", "size": 1_181_116_006u64},
            {"short_name": "LEIA-ME.txt", "size": 120}
        ]},
        {"hash": "bbbb", "files": [{"short_name": "Filme.2026.1080p.mkv", "size": 2_000_000_000u64}]},
        {"hash": "cccc", "files": [vob(1), vob(2)]},
        {"hash": "dddd", "files": []},
        {"hash": "eeee"},
        {"hash": "ffff", "files": [{"short_name": "Filme.2026.iso", "size": 4_000_000_000u64}]}
    ]});
    let want: HashSet<String> = ["aaaa", "bbbb"].iter().map(|h| h.to_string()).collect();
    let out = parse_cached(&data, &want);
    assert_eq!(out.hashes, vec!["bbbb", "cccc", "dddd", "eeee"]);
    // A lista só é guardada para os pedidos, e nunca a do fake.
    assert_eq!(out.files.len(), 1);
    assert_eq!(out.files[0].0, "bbbb");
}
