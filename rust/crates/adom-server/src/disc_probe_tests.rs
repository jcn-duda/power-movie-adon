use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

const HZ: u64 = adom_core::disc_pts::PTS_HZ;

/// VOB sintético gerado por setor: vídeo a cada setor par, áudio nos ímpares.
/// Do setor `reset_at` em diante o relógio recomeça perto de 0.
struct FakeVob {
    sectors: u64,
    start: u64,
    step: u64,
    reset_at: Option<u64>,
    reads: AtomicUsize,
}

impl FakeVob {
    fn new(sectors: u64, reset_at: Option<u64>) -> Self {
        Self {
            sectors,
            start: 4320 * HZ,
            step: HZ / 50,
            reset_at,
            reads: AtomicUsize::new(0),
        }
    }

    fn pts(&self, index: u64) -> u64 {
        match self.reset_at {
            Some(reset) if index >= reset => (index - reset) * self.step,
            _ => self.start + index * self.step,
        }
    }

    fn sector(&self, index: u64) -> Vec<u8> {
        let stream = if index.is_multiple_of(2) { 0xE0 } else { 0xC0 };
        let pts = self.pts(index);
        let mut out = vec![
            0x00, 0x00, 0x01, 0xBA, 0x44, 0, 0x04, 0, 0x04, 0x01, 0x01, 0x89, 0xC3, 0xF8,
        ];
        let mut pes = vec![0x00, 0x00, 0x01, stream, 0, 0, 0x81, 0x80, 0x05];
        pes.push(0x21 | (((pts >> 30) as u8 & 0x07) << 1));
        pes.push((pts >> 22) as u8);
        pes.push((((pts >> 15) as u8) << 1) | 1);
        pes.push((pts >> 7) as u8);
        pes.push(((pts as u8) << 1) | 1);
        let length = 2048 - out.len() - 6;
        pes.resize(length + 6, 0xFF);
        pes[4..6].copy_from_slice(&(length as u16).to_be_bytes());
        out.extend(pes);
        out
    }

    fn size(&self) -> f64 {
        (self.sectors * SECTOR) as f64
    }
}

impl RangeReader for FakeVob {
    fn read<'a>(&'a self, _url: &'a str, offset: u64, len: u64) -> ReadFuture<'a> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            let first = offset / SECTOR;
            let last = ((offset + len).div_ceil(SECTOR)).min(self.sectors);
            let mut bytes = Vec::new();
            for index in first..last {
                bytes.extend(self.sector(index));
            }
            let skip = (offset - first * SECTOR) as usize;
            let end = (skip + len as usize).min(bytes.len());
            Some(bytes[skip..end].to_vec())
        })
    }
}

fn part(name: &str, size: f64) -> DiscPart {
    DiscPart {
        url: format!("https://cdn.test/{name}"),
        size,
        name: name.into(),
        duration: None,
    }
}

#[tokio::test]
async fn parte_com_relogio_que_volta_ganha_a_duracao_ate_o_salto() {
    // 300 mil setores (~600 MB), salto no setor 287_431.
    let vob = FakeVob::new(300_000, Some(287_431));
    let parts = with_durations(
        &vob,
        "a1".repeat(20).as_str(),
        vec![part("VTS_01_4.VOB", vob.size())],
    )
    .await;
    let seconds = parts[0].duration.expect("duração");
    let expected = (vob.pts(287_430) - vob.start) as f64 / HZ as f64 + 0.2;
    assert!((seconds - expected).abs() < 0.05, "{seconds} vs {expected}");
    assert!(vob.reads.load(Ordering::Relaxed) <= 2 + 7 * MAX_ROUNDS);
}

#[tokio::test]
async fn parte_sem_salto_fica_sem_duracao() {
    let vob = FakeVob::new(200_000, None);
    let parts = with_durations(
        &vob,
        "b2".repeat(20).as_str(),
        vec![part("VTS_01_1.VOB", vob.size())],
    )
    .await;
    assert_eq!(parts[0].duration, None);
    assert_eq!(vob.reads.load(Ordering::Relaxed), 2, "só começo e fim");
}

#[tokio::test]
async fn mesmo_dvd_usa_a_medicao_guardada() {
    let vob = FakeVob::new(100_000, Some(90_000));
    let hash = "c3".repeat(20);
    let first = with_durations(&vob, &hash, vec![part("VTS_01_2.VOB", vob.size())]).await;
    let reads = vob.reads.load(Ordering::Relaxed);
    let again = with_durations(&vob, &hash, vec![part("VTS_01_2.VOB", vob.size())]).await;
    assert_eq!(first[0].duration, again[0].duration);
    assert!(first[0].duration.is_some());
    assert_eq!(vob.reads.load(Ordering::Relaxed), reads, "sem nova leitura");
}

#[tokio::test]
async fn leitura_que_falha_devolve_as_partes_como_vieram() {
    struct Down;
    impl RangeReader for Down {
        fn read<'a>(&'a self, _: &'a str, _: u64, _: u64) -> ReadFuture<'a> {
            Box::pin(async { None })
        }
    }
    let parts = with_durations(&Down, &"d4".repeat(20), vec![part("VTS_01_1.VOB", 1e9)]).await;
    assert_eq!(parts[0].duration, None);
    assert_eq!(parts[0].url, "https://cdn.test/VTS_01_1.VOB");
}

#[tokio::test]
async fn falha_de_leitura_nao_fica_guardada() {
    struct Down;
    impl RangeReader for Down {
        fn read<'a>(&'a self, _: &'a str, _: u64, _: u64) -> ReadFuture<'a> {
            Box::pin(async { None })
        }
    }
    let vob = FakeVob::new(100_000, Some(90_000));
    let hash = "f6".repeat(20);
    let down = with_durations(&Down, &hash, vec![part("VTS_01_3.VOB", vob.size())]).await;
    assert_eq!(down[0].duration, None);
    let up = with_durations(&vob, &hash, vec![part("VTS_01_3.VOB", vob.size())]).await;
    assert!(up[0].duration.is_some(), "o play seguinte mede de novo");
}

#[test]
fn json_so_leva_duration_quando_medida() {
    let mut measured = part("VTS_01_4.VOB", 1.0);
    measured.duration = Some(835.1);
    let plain = serde_json::to_value(part("VTS_01_1.VOB", 1.0)).unwrap();
    assert!(plain.get("duration").is_none());
    let with = serde_json::to_value(measured).unwrap();
    assert_eq!(with["duration"], 835.1);
}
