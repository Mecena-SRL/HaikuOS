//! Anteprime date dai programmi installati (docs/anteprima.md): il punto unico per app native, Linux,
//! Windows e Mac. Ogni strato mette qui la sua funzione: fa girare il programma **in sandbox**, senza
//! finestra, con davanti il solo file in lettura, e riporta un PNG o JPEG della prima pagina.
use crate::paint::Bitmap;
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

/// Una richiesta in corso; lasciarla cadere ferma il programma.
pub struct Richiesta(Fornitore, u32);

impl Richiesta {
    pub fn nuova(nome: &str, byte: &[u8]) -> Option<Richiesta> {
        // SAFETY: vedi `aggiungi`.
        let tutti = unsafe { *core::ptr::addr_of!(TUTTI) };
        tutti.into_iter().flatten().find_map(|f| Some(Richiesta(f, (f.avvia)(nome, byte)?)))
    }

    /// `None`: non ancora; `Some(None)`: non ce n'è una buona.
    pub fn pronta(&self) -> Option<Option<Bitmap>> {
        let b = (self.0.prendi)(self.1)?;
        // Quel che torna è di un programma non fidato: poco e di misura ragionevole.
        let ok = b.len() <= 4 << 20 && prisma::probe::probe(&b).is_some_and(|i| (1..=2048).contains(&i.w) && (1..=2048).contains(&i.h));
        Some(ok.then(|| prisma::image::decode(&b).ok()).flatten().map(|i| Bitmap { w: i.w as i32, h: i.h as i32, px: i.px.into() }))
    }
}

impl Drop for Richiesta {
    fn drop(&mut self) {
        (self.0.lascia)(self.1);
    }
}
