//! La gara fra il processore e una scheda video: lo stesso foglio di prova, con un po' di tutto, dipinto da tutti e due. Dice se
//! i pixel sono gli stessi e quanto costa a ognuno, così a ogni fotogramma dipinge chi ci mette meno.
use crate::film::Film;
use crate::geom::Rect;
use crate::lista::Lista;
use crate::px::Bitmap;
use crate::raster::Mask;
use crate::scheda::{Aspetta, Scheda};
use crate::tela::{Come, Cosa};
use alloc::{sync::Arc, vec, vec::Vec};
use haiku_gpu::hal::{Error, Gpu, Part};
use hvideo::Team;

/// Quanto costa dipingere, in nanosecondi: comunque, e per ogni tessera da 64 pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Costo {
    pub fisso: u64,
    pub tessera: u64,
}

impl Costo {
    pub fn di(&self, tessere: usize) -> u64 {
        self.fisso + self.tessera * tessere as u64
    }

    /// Da due misure: tante tessere in tanto tempo.
    fn da([(n, t), (m, u)]: [(usize, u64); 2]) -> Costo {
        let tessera = u.saturating_sub(t) / (m.saturating_sub(n) as u64).max(1);
        Costo { fisso: t.saturating_sub(tessera * n as u64), tessera }
    }
}

const LATO: i32 = 512;
const TUTTO: Rect = Rect { x: 0, y: 0, w: LATO, h: LATO };

/// Una finestra con la sua ombra, immagini, parole e fili sopra una foto, una barra di vetro e un filmato. Ogni `giro` è diverso in `dove`.
fn foglio(l: &mut Lista, foto: &Bitmap, film: &Film, lettere: &[Arc<Mask>], giro: u32, dove: Rect) {
    let (f, barra) = (Rect::new(40, 40, 380, 330), Rect::new(70, 390, 372, 56));
    let piena = |r, a, b| Cosa::Piena { r, rad: 0, c: [a, b] };
    let immagine = |r, rad, come| Cosa::Immagine { b: foto.clone(), r, rad, come, opaca: false };
    let segno = piena(TUTTO, giro.wrapping_mul(0x9E37_79B1) | 0xFF << 24, giro << 20 | 0xFF << 24);
    l.comincia(LATO, LATO);
    l.metti(TUTTO, 255, immagine(TUTTO, 0, Come::Da(0, 0)));
    l.metti(dove, 40, segno.clone());
    l.metti(TUTTO, 255, Cosa::Ombra { r: f.offset(0, 8), rad: 14, b: 28, buco: f.inset(14), c: 0x5000_0000 });
    l.prendi(TUTTO, f, 14);
    l.metti(f, 255, piena(f, 0xFFFF_FCF7, 0xFFFF_FCF7));
    l.metti(f.intersect(&dove), 40, segno);
    l.metti(f, 255, piena(Rect { h: 40, ..f }, 0xFFF4_F0E8, 0xFFE8_E2D8));
    for (x, y) in (0..6).map(|i| (f.x + 16 + 120 * (i % 3), f.y + 50 + 70 * (i / 3))) {
        l.metti(f, 255, immagine(Rect::new(x, y, 108, 60), 8, Come::Stira));
        l.metti(f, 255, Cosa::Filo { r: Rect::new(x, y, 108, 60), rad: 8, w: 1, c: 0x4000_0000 });
        l.metti(f, 255, Cosa::Segmento { a: (16 * x, 16 * y), d: (108 * 16, 60 * 16), rag: 20, c: 0x80D0_4020 });
    }
    for riga in 0..9 {
        (0..44).for_each(|i| l.lettera(lettere[(7 * i + 3 * riga) as usize % lettere.len()].clone(), f.x + 16 + 8 * i));
        l.scritta(f, 255, f.y + 196 + 14 * riga, 0, 0, 0xFF1B_2A3E);
    }
    l.rendi(TUTTO);
    l.metti(TUTTO, 255, Cosa::Vetro { r: barra, rad: 18, tinta: 0xA0FF_FFFF, f: 6, passate: 2, n: 0 });
    // A grandezza naturale e no, in tessere tutte loro e no.
    for r in [Rect::new(448, 448, 64, 64), Rect::new(330, 448, 118, 64)] {
        l.metti(TUTTO, 255, Cosa::Film { f: film.clone(), r, rad: 0 });
    }
}

impl Scheda {
    /// Quanto costa dipingere al processore e a questa scheda; niente se la scheda sbaglia anche un pixel solo. `ora` in
    /// nanosecondi.
    pub fn gara(&mut self, gpu: &mut dyn Gpu, aspetta: Aspetta, team: &dyn Team, ora: &dyn Fn() -> u64) -> Result<Option<[Costo; 2]>, Error> {
        let n = (LATO * LATO) as usize;
        let foto = Bitmap { w: LATO, h: LATO, px: (0..n as u32).map(|i| (i ^ i >> 9).wrapping_mul(0x1_0307) | 0xFF << 24).collect::<Vec<_>>().into() };
        let film = Film { w: 64, h: 64, passo: 64, bt709: true, pieni: false, px: foto.px[..Film::parole(64, 64)].to_vec().into(), pieghe: None };
        let lettere: Vec<_> = (1..40).map(|k: u32| Arc::new(Mask::new(0, 0, 7, 11, (0..77).map(|i| (i * k * 37 >> 2) as u8).collect()))).collect();
        let (mut a, mut b, mut mie, mut sue) = (vec![0u32; n], vec![0u32; n], Lista::default(), Lista::default());
        // SAFETY: `b` c'è finché c'è `uscita`, e la si guarda solo quando la scheda ha finito.
        let uscita = unsafe { gpu.import(&[Part { addr: b.as_mut_ptr() as usize, len: 4 * n }]) }?;
        // Quattro tessere, e tutte: il più svelto di tre giri. Il primo non conta, porta lettere e foto.
        let mut misure = [[(0, u64::MAX); 2]; 2];
        let mut corri = || {
            for giro in 0..7 {
                let k = (giro > 3) as usize;
                for l in [&mut mie, &mut sue] {
                    foglio(l, &foto, &film, &lettere, giro, [Rect::new(128, 128, 128, 128), TUTTO][k]);
                }
                let (quante, t0) = (mie.quante(self)[0], ora());
                mie.dipingi(&mut a, LATO as usize, team);
                let t1 = ora();
                sue.dipingi_su(self, gpu, aspetta, Some(uscita))?;
                self.consegna(gpu, aspetta, &mut sue)?;
                let t2 = ora();
                if a != b {
                    return Ok(false);
                }
                if giro > 0 {
                    misure.iter_mut().zip([t1 - t0, t2 - t1]).for_each(|(m, t)| m[k] = (quante, m[k].1.min(t)));
                }
            }
            Ok(true)
        };
        let uguali = corri();
        gpu.free(uscita)?;
        Ok(uguali?.then(|| misure.map(Costo::da)))
    }
}
