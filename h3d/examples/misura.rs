//! Quanto costa ogni programma su un processore solo: `cargo run --release --example misura`.
#[path = "../tests/banco/mod.rs"]
mod banco;
#[path = "../tests/scene/mod.rs"]
mod scene;

use banco::{Banco, TEMPI};
use h3d::formati::Formato;
use h3d::immagini::{Bordo, Lettura};
use h3d::miscela::Uscita;
use h3d::programmi::*;
use h3d::quadro::*;
use scene::*;

fn main() {
    let [w, h] = [1920u32, 1080];
    let come = Lettura { bordo: [Bordo::Ripete; 3], ..Lettura::default() };
    for (nome, lontano, quanti) in [("un cubo grande", 2.6, 1u32), ("mille cubi", 40.0, 1000), ("8000 cubi", 80.0, 8000)] {
        TEMPI.lock().unwrap().clear();
        let pixel = (w.next_multiple_of(8) * h.next_multiple_of(8)) as usize;
        let (colore, fondo, immagine) = (1 << 22, 1 << 23, 1 << 16);
        let mut b = Banco::nuovo(1 << 24, 1 << 26, true);
        let p = Programma::nuovo(&mut b.gpu, &Cubo(come), &[Uscita::nuova(Formato::BGRA8)], Modo::default()).unwrap();
        let mem = b.mem();
        let d = scacchiera(mem, immagine, 128);
        mem[..16].copy_from_slice(&matrice(0.7, 0.5, lontano, w as f32 / h as f32).map(f32::to_bits));
        mem[16..CUBI as usize].copy_from_slice(&d);
        mem[CUBI as usize] = (quanti as f32).cbrt().round() as u32;
        cubo().iter().zip(&mut mem[CUBI as usize + 1..]).for_each(|(v, m)| *m = v.to_bits());
        mem[colore as usize..][..pixel].fill(0xFF30_2820);
        mem[fondo as usize..][..pixel].fill(1.0f32.to_bits());
        let mut r = Registro::nuovo(Tela { larga: w, alta: h, colori: vec![colore], fondo: Some(fondo), ..Tela::default() }, Misure::default());
        r.disegna(&p, &Disegno { facce: facce(false, true, false), istanze: quanti, ..disegno(36, 0, [w, h]) });
        r.chiudi();
        // Il giro più svelto di ognuno: gli altri li disturba il resto del computer.
        let mut meglio = [u64::MAX; 4];
        for _ in 0..12 {
            TEMPI.lock().unwrap().iter_mut().for_each(|t| *t = (0, 0));
            b.mem()[fondo as usize..][..pixel].fill(1.0f32.to_bits());
            b.manda(&r);
            meglio.iter_mut().zip(TEMPI.lock().unwrap().iter()).for_each(|(m, t)| *m = t.0.min(*m));
        }
        let ms: Vec<String> = meglio.iter().zip(["vertici", "colori", "triangoli", "visibile"]).map(|(t, n)| format!("{n} {:.2}", *t as f64 / 1e6)).collect();
        println!("{nome}: {} ms", ms.join(", "));
    }
}
