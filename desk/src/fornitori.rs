//! Anteprime date dai programmi installati (docs/anteprima.md): il punto unico per app native, Linux,
//! Windows e Mac. Ogni strato mette qui la sua funzione: fa girare il programma **in sandbox**, senza
//! finestra, con davanti il solo file in lettura, e riporta un PNG o JPEG della prima pagina.
use crate::fs::{Fs, Id};
use crate::linux::Run;
use crate::paint::Bitmap;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy)]
pub struct Fornitore {
    /// Comincia l'anteprima del file `nome`; `None` se nessuna app di questo strato lo conosce.
    pub avvia: fn(nome: &str, byte: &[u8]) -> Option<u32>,
    /// `None`: non ha ancora finito. Un risultato vuoto: non c'è riuscito.
    pub prendi: fn(u32) -> Option<Vec<u8>>,
    /// Non serve più: il programma si ferma.
    pub lascia: fn(u32),
}

/// Uno per strato: nativo, Linux, Windows, Mac.
static mut TUTTI: [Option<Fornitore>; 4] = [None; 4];

/// Dal kernel, prima della scrivania (un solo thread).
pub fn aggiungi(f: Fornitore) {
    // SAFETY: scritto solo all'avvio, prima che la scrivania legga.
    let tutti = unsafe { &mut *core::ptr::addr_of_mut!(TUTTI) };
    if let Some(s) = tutti.iter_mut().find(|s| s.is_none()) {
        *s = Some(f);
    }
}

/// L'immagine che c'è in `b`, se è di misura ragionevole (un punto solo vuol dire «niente»): viene da un programma o da un file non fidati.
pub fn immagine(b: &[u8]) -> Option<Bitmap> {
    let i = prisma::probe::probe(b).filter(|i| b.len() <= 8 << 20 && i.w.checked_mul(i.h).is_some_and(|n| (2..=6 << 20).contains(&n)))?;
    let g = i.w.max(i.h) as i32;
    let b = prisma::image::decode(b).ok().map(|i| Bitmap { w: i.w as i32, h: i.h as i32, px: i.px.into() })?;
    Some(if g > 1600 { b.downscale((b.w * 1600 / g).max(1), (b.h * 1600 / g).max(1)) } else { b })
}

enum Chi {
    Strato(Fornitore, u32),
    /// Le app Linux le fa girare la scrivania, un turno per fotogramma.
    Linux(Box<Run>),
}

/// Una richiesta in corso; lasciarla cadere ferma il programma. `app`: chi ci lavora, se si sa.
pub struct Richiesta {
    chi: Chi,
    pub app: String,
}

/// La prima pagina: già disegnata, o un PDF che disegna l'app isolata.
pub enum Pagina {
    Punti(Bitmap),
    Pdf(Vec<u8>),
}

/// Millisecondi che si aspettano: un programma grande ci mette a partire.
pub const ATTESA: u32 = 30_000;

impl Richiesta {
    pub fn nuova(fs: &mut Fs, f: Id) -> Option<Richiesta> {
        if let Some((r, app)) = Run::per_anteprima(fs, f) {
            return Some(Richiesta { chi: Chi::Linux(Box::new(r)), app });
        }
        let (nome, byte) = (&fs.node(f).name, crate::pacchetti::byte(fs, f)?);
        // SAFETY: vedi `aggiungi`.
        let tutti = unsafe { *core::ptr::addr_of!(TUTTI) };
        tutti.into_iter().flatten().find_map(|f| Some(Richiesta { chi: Chi::Strato(f, (f.avvia)(nome, &byte)?), app: String::new() }))
    }

    /// `None`: non ancora; `Some(None)`: non ce n'è una buona.
    pub fn pronta(&mut self, fs: &mut Fs) -> Option<Option<Pagina>> {
        let b = match &mut self.chi {
            Chi::Strato(f, n) => (f.prendi)(*n)?,
            Chi::Linux(r) => {
                r.step(fs, 10_000_000);
                r.code()?;
                r.foto().unwrap_or_default()
            }
        };
        if b.starts_with(b"%PDF") {
            return Some(Some(Pagina::Pdf(b)));
        }
        Some(immagine(&b).map(Pagina::Punti))
    }
}

impl Richiesta {
    /// Un altro turno al programma, nel tempo che avanza.
    pub fn avanza(&mut self, fs: &mut Fs, ns: u64) -> bool {
        match &mut self.chi {
            Chi::Linux(r) => r.avanza(fs, ns),
            _ => false,
        }
    }
}

impl Drop for Richiesta {
    fn drop(&mut self) {
        if let Chi::Strato(f, n) = &self.chi {
            (f.lascia)(*n);
        }
    }
}
