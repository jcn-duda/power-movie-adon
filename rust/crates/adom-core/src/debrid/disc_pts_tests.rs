use super::*;

/// Setor de DVD (2048 bytes): pack header + um PES com PTS + enchimento.
fn sector(stream: u8, sub: Option<u8>, pts: u64) -> Vec<u8> {
    let mut out = vec![
        0x00, 0x00, 0x01, 0xBA, 0x44, 0, 0x04, 0, 0x04, 0x01, 0x01, 0x89, 0xC3, 0xF8,
    ];
    let mut pes = vec![0x00, 0x00, 0x01, stream, 0, 0, 0x81, 0x80, 0x05];
    pes.push(0x21 | (((pts >> 30) as u8 & 0x07) << 1));
    pes.push((pts >> 22) as u8);
    pes.push((((pts >> 15) as u8) << 1) | 1);
    pes.push((pts >> 7) as u8);
    pes.push(((pts as u8) << 1) | 1);
    if let Some(sub) = sub {
        pes.push(sub);
    }
    let length = 2048 - out.len() - 6;
    pes.resize(length + 6, 0xFF);
    pes[4..6].copy_from_slice(&(length as u16).to_be_bytes());
    out.extend(pes);
    out
}

fn secs(value: f64) -> u64 {
    (value * PTS_HZ as f64).round() as u64
}

#[test]
fn le_video_audio_e_ignora_legenda() {
    let mut bytes = sector(0xE0, None, secs(4320.0));
    bytes.extend(sector(0xBD, Some(0x80), secs(4319.9)));
    bytes.extend(sector(0xBD, Some(0x20), secs(1.0)));
    bytes.extend(sector(0xC0, None, secs(4320.5)));
    let pts = chunk_pts(&bytes);
    assert_eq!(pts.video, vec![secs(4320.0)]);
    assert_eq!(pts.audio, vec![secs(4319.9), secs(4320.5)]);
    assert_eq!(pts.start(), Some(secs(4319.9)));
    assert_eq!(pts.all, vec![secs(4320.0), secs(4319.9), secs(4320.5)]);
}

#[test]
fn pts_de_33_bits_inteiro() {
    let big = (1u64 << 33) - 1;
    assert_eq!(chunk_pts(&sector(0xE0, None, big)).video, vec![big]);
}

#[test]
fn pedaco_cortado_no_meio_nao_quebra() {
    let mut bytes = sector(0xE0, None, secs(10.0));
    bytes.extend(sector(0xE0, None, secs(11.0)));
    // Range começando no meio de um setor e terminando no meio de outro.
    let pts = chunk_pts(&bytes[700..2048 + 40]);
    assert_eq!(pts.video, vec![secs(11.0)]);
    assert!(chunk_pts(&[0, 0, 1]).video.is_empty());
}

#[test]
fn relogio_que_volta_no_fim_da_parte() {
    let head = chunk_pts(&sector(0xE0, None, secs(4320.0)));
    let tail_reset = chunk_pts(&sector(0xE0, None, secs(21.6)));
    let tail_ok = chunk_pts(&sector(0xE0, None, secs(5150.0)));
    assert_eq!(clock_goes_back(&head, &tail_reset), Some(true));
    assert_eq!(clock_goes_back(&head, &tail_ok), Some(false));
    assert_eq!(clock_goes_back(&ChunkPts::default(), &tail_ok), None);
}

#[test]
fn classifica_pedaco_em_volta_do_salto() {
    let first = secs(4320.0);
    let mut boundary = sector(0xE0, None, secs(5155.0));
    boundary.extend(sector(0xE0, None, secs(0.3)));
    assert_eq!(
        chunk_clock(&chunk_pts(&boundary), first),
        ChunkClock::Boundary(secs(5155.0))
    );
    let before = chunk_pts(&sector(0xE0, None, secs(4900.0)));
    assert_eq!(
        chunk_clock(&before, first),
        ChunkClock::Before(secs(4900.0))
    );
    let after = chunk_pts(&sector(0xE0, None, secs(9.0)));
    assert_eq!(chunk_clock(&after, first), ChunkClock::After);
    // O áudio sozinho já decide (o vídeo do DVD é marcado só a cada poucos
    // quadros); a legenda sozinha não.
    let audio_only = chunk_pts(&sector(0xC0, None, secs(9.0)));
    assert_eq!(chunk_clock(&audio_only, first), ChunkClock::After);
    let subtitle_only = chunk_pts(&sector(0xBD, Some(0x20), secs(9.0)));
    assert_eq!(chunk_clock(&subtitle_only, first), ChunkClock::Unknown);
}

#[test]
fn duracao_tocavel_ate_o_salto() {
    let seconds = playable_seconds(secs(4319.99), secs(5155.0)).expect("duração");
    assert!((seconds - 835.21).abs() < 0.01, "{seconds}");
    assert_eq!(playable_seconds(secs(5000.0), secs(10.0)), None);
    assert_eq!(playable_seconds(0, secs(5.0 * 3600.0)), None);
}
