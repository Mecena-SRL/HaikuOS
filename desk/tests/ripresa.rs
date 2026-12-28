//! Da sola: la webcam e il microfono finti valgono per tutto il programma.
use haiku_desk::app::AppKind;
use haiku_desk::apps::camera::{self, Camera, Fotogramma, Sorgente};
use haiku_desk::fs::Kind;
use haiku_desk::suono::{self, Cosa, Voce};
use haiku_desk::Desk;
use prisma::container::{demux, Codec};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

static ORA: AtomicU32 = AtomicU32::new(0);
static APERTI: AtomicU32 = AtomicU32::new(0);
static VISTI: AtomicU32 = AtomicU32::new(0);
static FILE: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());

/// Un microfono che ci mette 300 ms ad accendersi e poi conta: il campione n vale n + 1.
struct Mic {
    da: u32,
    dati: u64,
}

impl Voce for Mic {
    fn posto(&self) -> usize {
        0
    }
    fn scrivi(&mut self, _: &[i32]) {}
    fn ms(&mut self) -> u32 {
        0
    }
    fn vai(&mut self, _: u32) {}
    fn suona(&mut self, _: bool) {}
    fn vuota(&self) -> bool {
        true
    }
    fn raccogli(&mut self, q31: &mut Vec<i32>) -> Option<(u64, u32)> {
        // L'ultimo campione è entrato 10 ms fa.
        let ora = (ORA.load(Relaxed) - self.da).saturating_sub(310) as u64 * 48;
        q31.extend((self.dati..ora).flat_map(|n| [(n as i32 + 1) << 8; 2]));
        self.dati = ora;
        Some((ora, 10_000))
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        APERTI.fetch_sub(1, Relaxed);
    }
}

fn apri(c: Cosa) -> Option<Box<dyn Voce>> {
    let Cosa::Ascolta(48_000) = c else { return None };
    APERTI.fetch_add(1, Relaxed);
    Some(Box::new(Mic { da: ORA.load(Relaxed), dati: 0 }))
}

/// Un'immagine ogni 67 ms, più piccola di quella chiesta.
fn frame() -> Option<Fotogramma> {
    let n = ORA.load(Relaxed) / 67;
    (VISTI.swap(n, Relaxed) != n).then(|| Fotogramma { w: 64, h: 48, px: vec![0xFF80_8080; 64 * 48], jpeg: vec![] })
}

#[test]
fn il_video_ha_il_suono_a_tempo() {
    suono::set_apri(apri);
    camera::set_sorgente(Sorgente {
        modo: |_, _, _| true,
        frame,
        fps: |_, _| 30,
        regola: |_| {},
        archivio: |n, d| {
            FILE.lock().unwrap().push((n.into(), d.into()));
            true
        },
    });
    haiku_desk::setup::finish();
    let mut d = Desk::new(1280, 800, 256);
    let id = d.open(AppKind::Camera, None);
    let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Camera) };
    let gira = |d: &mut Desk, ms: u32| {
        for _ in 0..ms / 16 {
            d.tick(ORA.fetch_add(16, Relaxed) + 16);
        }
    };
    gira(&mut d, 160);
    c.c.key(9);
    for (canali, copia) in [(2u8, false), (1, true)] {
        (c.c.imp.canali, c.c.imp.wav_a_parte) = (canali, copia);
        c.c.key(32);
        gira(&mut d, 3200);
        assert_eq!(APERTI.load(Relaxed), 1, "il microfono è acceso mentre si gira");
        c.c.key(32);
        gira(&mut d, 160);
        assert_eq!(APERTI.load(Relaxed), 0, "e si spegne quando si smette");
        let file = std::mem::take(&mut *FILE.lock().unwrap());
        assert_eq!(file.len(), 1 + copia as usize);
        if let Ok(p) = std::env::var("AVI_OUT") {
            std::fs::write(format!("{p}/{}", file[0].0), &file[0].1).unwrap();
        }
        let m = demux(&file[0].1).unwrap();
        let (v, a) = (&m.tracks[0], &m.tracks[1]);
        assert_eq!((v.w, v.h), (64, 48), "la misura è quella delle immagini");
        assert_eq!((v.codec, a.codec, a.rate, a.channels as u8, a.bits), (Codec::Mjpeg, Codec::Pcm, 48_000, canali, 24));
        assert!(v.duration_ms.abs_diff(a.duration_ms) < 40, "video {} ms, suono {} ms", v.duration_ms, a.duration_ms);
        assert!((3180..3240).contains(&v.duration_ms), "{} ms", v.duration_ms);
        // Il campione n è entrato a 300 ms più n: nel file sta lì, dopo il silenzio.
        let pcm: Vec<u8> = m.packets.iter().filter(|p| p.track == 1).flat_map(|p| p.data.clone()).collect();
        let v: Vec<i32> = pcm.chunks_exact(3 * canali as usize).map(|b| i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8).collect();
        let muti = v.iter().take_while(|x| **x == 0).count();
        assert!(muti.abs_diff(300 * 48) <= 17 * 48, "{} ms di silenzio davanti", muti / 48);
        assert!(v[muti..].iter().enumerate().all(|(i, x)| x.abs_diff(i as i32 + 1) < 2), "nessun campione perso");
        if copia {
            assert!(file[1].0.ends_with(".wav") && file[1].1[44..] == pcm[..], "la copia WAV ha lo stesso suono");
            let w = d.fs.lookup(d.fs.pictures, "Fotocamera").and_then(|c| d.fs.lookup(c, &file[1].0)).unwrap();
            assert!(matches!(&d.fs.node(w).kind, Kind::Audio { dati, secs: 3, .. } if dati[..] == file[1].1[..]));
        }
    }
}
