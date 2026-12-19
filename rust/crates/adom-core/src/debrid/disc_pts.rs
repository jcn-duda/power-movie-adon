//! Relógio (PTS) de um pedaço de VOB de DVD (MPEG-2 Program Stream).
//!
//! Um DVD pode zerar o relógio no meio de um VOB: a vinheta/aviso depois do
//! filme é outra célula, com PTS recomeçando perto de 0. O ffmpeg (e o mpv
//! do app, por cima dele) estima a duração do arquivo por "último PTS −
//! primeiro PTS" e lê esse salto para trás como a volta do contador de 33
//! bits: a parte passa a "durar" ~25 h e o filme inteiro 26:31:04 (medido
//! em 2026-12-19, `Disorderlies.1987.DVD-5`, VTS_01_4.VOB).
//!
//! Aqui só a leitura dos PTS e as contas; quem baixa os pedaços (Range) é o
//! `/resolve` do servidor. Sem IO.

/// Ticks do relógio MPEG por segundo.
pub const PTS_HZ: u64 = 90_000;

/// Folga para decidir se um PTS ainda é do relógio do começo da parte: o
/// reordenamento de quadros (B-frames) e o áudio adiantado oscilam bem menos.
pub const CLOCK_TOLERANCE: u64 = 2 * PTS_HZ;

/// PTS de vídeo e de áudio achados num pedaço. A legenda (subpicture) fica
/// de fora: o PTS dela não diz onde o filme está. O DVD marca o vídeo só a
/// cada poucos quadros (64 KB do VOB real podem não ter nenhum); o áudio vem
/// marcado em todo pacote, por isso a régua do relógio usa os dois.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChunkPts {
    pub video: Vec<u64>,
    pub audio: Vec<u64>,
    /// Vídeo e áudio na ordem do arquivo.
    pub all: Vec<u64>,
}

impl ChunkPts {
    /// Menor PTS de áudio ou vídeo: o `start_time` que o ffmpeg dá à parte.
    pub fn start(&self) -> Option<u64> {
        self.all.iter().copied().min()
    }
}

/// Varre os cabeçalhos PES do pedaço. Pedaço cortado no meio de um pacote é
/// normal (Range arbitrário): o que não fecha é ignorado.
pub fn chunk_pts(bytes: &[u8]) -> ChunkPts {
    let mut out = ChunkPts::default();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        if bytes[index] != 0 || bytes[index + 1] != 0 || bytes[index + 2] != 1 {
            index += 1;
            continue;
        }
        let id = bytes[index + 3];
        match id {
            // Pack header MPEG-2: 14 bytes + enchimento.
            0xBA => {
                let Some(&stuffing) = bytes.get(index + 13) else {
                    break;
                };
                index += 14 + usize::from(stuffing & 0x07);
            }
            0xBB..=0xEF => {
                let Some(length) = pes_length(bytes, index) else {
                    break;
                };
                if let Some((kind, pts)) = pes_pts(bytes, index, id) {
                    match kind {
                        Kind::Video => out.video.push(pts),
                        Kind::Audio => out.audio.push(pts),
                    }
                    out.all.push(pts);
                }
                index += 6 + length;
            }
            _ => index += 1,
        }
    }
    out
}

enum Kind {
    Video,
    Audio,
}

fn pes_length(bytes: &[u8], index: usize) -> Option<usize> {
    let high = *bytes.get(index + 4)?;
    let low = *bytes.get(index + 5)?;
    Some(usize::from(u16::from_be_bytes([high, low])))
}

fn pes_pts(bytes: &[u8], index: usize, id: u8) -> Option<(Kind, u64)> {
    let header = bytes.get(index + 6..index + 9)?;
    // MPEG-2 PES ('10' nos bits altos) com PTS presente.
    if header[0] & 0xC0 != 0x80 || header[1] & 0x80 == 0 {
        return None;
    }
    let kind = match id {
        0xE0..=0xEF => Kind::Video,
        0xC0..=0xDF => Kind::Audio,
        // private_stream_1: AC3/DTS (0x80-0x8F) e LPCM (0xA0-0xAF) são áudio;
        // 0x20-0x3F é legenda.
        0xBD => {
            let sub = *bytes.get(index + 9 + usize::from(header[2]))?;
            if matches!(sub, 0x80..=0x8F | 0xA0..=0xAF) {
                Kind::Audio
            } else {
                return None;
            }
        }
        _ => return None,
    };
    let p = bytes.get(index + 9..index + 14)?;
    let pts = (u64::from(p[0] >> 1) & 0x07) << 30
        | u64::from(p[1]) << 22
        | u64::from(p[2] >> 1) << 15
        | u64::from(p[3]) << 7
        | u64::from(p[4] >> 1);
    Some((kind, pts))
}

/// `true` quando o PTS ainda é do relógio que abriu a parte.
pub fn on_start_clock(pts: u64, start: u64) -> bool {
    pts + CLOCK_TOLERANCE >= start
}

/// Classificação de um pedaço no meio da parte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkClock {
    /// Sem PTS de áudio nem de vídeo (legenda/enchimento): não decide.
    Unknown,
    /// Todo no relógio do começo (o valor é o último PTS dele): o salto está
    /// depois.
    Before(u64),
    /// Todo no relógio novo: o salto está antes.
    After,
    /// O salto está aqui; o valor é o último PTS do relógio do começo.
    Boundary(u64),
}

/// Onde o pedaço está em relação ao salto do relógio.
pub fn chunk_clock(chunk: &ChunkPts, start: u64) -> ChunkClock {
    let old = chunk
        .all
        .iter()
        .copied()
        .filter(|pts| on_start_clock(*pts, start))
        .max();
    let has_new = chunk.all.iter().any(|pts| !on_start_clock(*pts, start));
    match (old, has_new) {
        (None, false) => ChunkClock::Unknown,
        (Some(last), false) => ChunkClock::Before(last),
        (None, true) => ChunkClock::After,
        (Some(last), true) => ChunkClock::Boundary(last),
    }
}

/// O fim da parte voltou o relógio? Compara o último PTS do fim com o começo.
/// `None` quando falta PTS num dos dois pedaços.
pub fn clock_goes_back(head: &ChunkPts, tail: &ChunkPts) -> Option<bool> {
    let start = head.start()?;
    let last = *tail.all.last()?;
    Some(!on_start_clock(last, start))
}

/// Margem depois do último PTS do relógio antigo: o mpv corta o pacote com
/// PTS >= fim; o vídeo é marcado a cada ~0,1 s e o áudio a cada ~0,03 s.
const END_MARGIN: u64 = PTS_HZ / 5;

/// Duração tocável da parte, em segundos, contada do `start_time` dela até o
/// último quadro antes do salto. `None` quando a conta não fecha.
pub fn playable_seconds(start: u64, last_before_jump: u64) -> Option<f64> {
    let end = last_before_jump.checked_add(END_MARGIN)?;
    let ticks = end.checked_sub(start)?;
    let seconds = ticks as f64 / PTS_HZ as f64;
    // Uma parte de VOB tem no máximo 1 GB: mais de 4 h é leitura errada.
    (seconds > 0.0 && seconds < 4.0 * 3600.0).then_some(seconds)
}

#[cfg(test)]
#[path = "disc_pts_tests.rs"]
mod tests;
