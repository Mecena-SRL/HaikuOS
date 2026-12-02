//! Parte comune delle app nel livello utente (ring 3 su x86-64, EL0 su ARM64).
//! Ogni architettura mette solo: pagine e mappatura, ingresso/uscita, trappola. Qui: controllo dei
//! puntatori, copia dei messaggi, sandbox e registro. Regole in docs/app-sandbox.md.

use crate::bus::Bus;
use crate::ledger::{Ledger, Res};
use crate::sandbox::{AppManifest, Call, Deny, Reply, Sandboxes, CALL_BYTES};

pub const PAGE: usize = 4096;
/// Slot dell'app (una alla volta per ora).
pub const APP: u8 = 1;
/// Esito di un'app uscita da sola. Un guasto dà `1 + codice` dell'architettura.
pub const EXITED: u64 = 0;
/// Esito di una chiamata con puntatori fuori dall'app: rifiutata senza leggere.
pub const EFAULT: u64 = u64::MAX;

#[repr(C, align(4096))]
pub struct Page(pub [u8; PAGE]);

impl Page {
    pub const ZERO: Page = Page([0; PAGE]);
}

/// Memoria dell'app vista dal kernel: una pagina di codice a `base`, due di dati/stack dopo.
pub struct Space<'a> {
    pub base: u64,
    pub code: &'a mut Page,
    pub data: &'a mut [Page; 2],
}

impl Space<'_> {
    pub fn data_va(&self) -> u64 {
        self.base + PAGE as u64
    }

    pub fn stack_top(&self) -> u64 {
        self.base + 3 * PAGE as u64
    }

    /// Byte dell'app in `[va, va+len)`; `write` ammesso solo nei dati. `None` se esce dall'app.
    pub fn bytes(&mut self, va: u64, len: usize, write: bool) -> Option<&mut [u8]> {
        let off = va.checked_sub(self.base)? as usize;
        let end = off.checked_add(len)?;
        if end > 3 * PAGE || (write && off < PAGE) {
            return None;
        }
        if end <= PAGE {
            return Some(&mut self.code.0[off..end]);
        }
        if off < PAGE {
            return None; // a cavallo tra codice e dati
        }
        let (d, e) = (off - PAGE, end - PAGE);
        let (a, b) = self.data.split_at_mut(1);
        match (d < PAGE, e <= PAGE) {
            (true, true) => Some(&mut a[0].0[d..e]),
            (false, _) => Some(&mut b[0].0[d - PAGE..e - PAGE]),
            _ => None,
        }
    }

    /// Carica il programma (resto della pagina = `fill`, istruzione che fa guasto) e azzera i dati.
    pub fn load(&mut self, prog: &[u8], fill: &[u8]) {
        for (i, b) in self.code.0.iter_mut().enumerate() {
            *b = fill[i % fill.len()];
        }
        let n = prog.len().min(PAGE);
        self.code.0[..n].copy_from_slice(&prog[..n]);
        for p in self.data.iter_mut() {
            p.0 = [0; PAGE];
        }
    }
}

/// Monolite visto dalle app: registro delle quote, sandbox, canale.
pub struct Monolith {
    pub q: Ledger<4>,
    pub sb: Sandboxes<4>,
    pub bus: Bus<4, 4>,
}

impl Monolith {
    pub fn new(total: Res) -> Self {
        Self { q: Ledger::new(total, 10, Res::default()), sb: Sandboxes::default(), bus: Bus::new(4) }
    }

    /// Avvia l'app col minimo. Falso se il registro o il manifest la rifiutano.
    pub fn launch(&mut self, m: &AppManifest) -> bool {
        self.sb.launch(&mut self.q, &mut self.bus, APP, m).is_ok()
    }

    /// Chiamata di sistema: `msg` e `reply` sono indirizzi dell'app. Restituisce l'esito per l'app
    /// e `true` se l'app è uscita (il kernel non deve tornare all'app).
    pub fn call(&mut self, sp: &mut Space, msg: u64, reply: u64) -> (u64, bool) {
        let mut buf = [0u8; CALL_BYTES];
        match sp.bytes(msg, CALL_BYTES, false) {
            Some(b) => buf.copy_from_slice(b),
            None => return (EFAULT, false),
        }
        if sp.bytes(reply, CALL_BYTES, true).is_none() {
            return (EFAULT, false);
        }
        let call = Call::decode(&buf);
        let r = match call {
            Some(c) => self.sb.handle(&mut self.q, APP, c),
            None => Reply::Denied(Deny::BadCall),
        };
        if let Some(out) = sp.bytes(reply, CALL_BYTES, true) {
            out.copy_from_slice(&r.encode());
        }
        (0, call == Some(Call::Exit))
    }

    /// Guasto dell'app: si ferma, le risorse tornano al sistema.
    pub fn fault(&mut self) {
        self.sb.handle(&mut self.q, APP, Call::Exit);
    }

    /// Nessuna risorsa concessa ad app: dopo un'uscita o un guasto deve valere.
    pub fn idle(&self) -> bool {
        self.q.granted() == Res::default()
    }
}

/// Manifest dell'app di prova: minimo piccolo, tetto 4 thread, 50% GPU, 4 MB.
pub const TEST_APP: AppManifest = AppManifest {
    name: "prova-utente",
    caps: haiku_caps::Caps::DISPLAY.union(haiku_caps::Caps::INPUT),
    min: Res { cpu_threads: 0, gpu_pct: 0, ram_kb: 64, vram_kb: 0 },
    max: Res { cpu_threads: 4, gpu_pct: 50, ram_kb: 4096, vram_kb: 0 },
};

/// Esiti delle quattro app di prova (stesse su ogni architettura).
pub struct Outcome {
    /// Chiede 4 thread, 40% GPU, 1 MB, poi esce.
    pub good: Option<u64>,
    /// Legge il kernel.
    pub peek: Option<u64>,
    /// Istruzione privilegiata.
    pub privileged: Option<u64>,
    /// Puntatore nel kernel passato alla chiamata.
    pub badptr: Option<u64>,
}

/// Messaggi usati dalle app di prova (inclusi nel loro codice).
pub const WANT_MSG: [u8; CALL_BYTES] = [1, 4, 0, 40, 0x00, 0x04, 0, 0, 0, 0, 0, 0];
pub const EXIT_MSG: [u8; CALL_BYTES] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// Controlla la risposta della prima app nella pagina dati (offset 0: `Want`, 16: `Exit`).
pub fn good_reply(sp: &mut Space) -> bool {
    let want = sp.bytes(sp.data_va(), CALL_BYTES, false).and_then(|b| Reply::decode(b));
    let exit = sp.bytes(sp.data_va() + 16, CALL_BYTES, false).and_then(|b| Reply::decode(b));
    matches!(want, Some(Reply::Granted(g)) if g.ram_kb == 1024 && g.gpu_pct == 40 && g.cpu_threads <= 4)
        && exit == Some(Reply::Granted(Res::default()))
}

/// Valore a 64 bit scritto dall'app nella pagina dati a `off`.
pub fn data_u64(sp: &mut Space, off: u64) -> u64 {
    sp.bytes(sp.data_va() + off, 8, false).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puntatori_fuori_dall_app_rifiutati() {
        let (mut c, mut d) = (Page::ZERO, [Page::ZERO, Page::ZERO]);
        let mut sp = Space { base: 0x1000_0000, code: &mut c, data: &mut d };
        assert!(sp.bytes(0x1000_0000, 12, false).is_some());
        assert!(sp.bytes(0x1000_0000, 12, true).is_none(), "codice in sola lettura");
        assert!(sp.bytes(0x0fff_fff8, 12, false).is_none());
        assert!(sp.bytes(0x1000_0ffc, 12, false).is_none(), "a cavallo codice/dati");
        assert!(sp.bytes(0x1000_2ffc, 8, true).is_none(), "oltre lo stack");
        assert!(sp.bytes(0x1000_1ffc, 8, true).is_none(), "a cavallo tra le pagine dati");
        assert!(sp.bytes(0x1000_2ff8, 8, true).is_some());
        assert!(sp.bytes(u64::MAX - 4, 12, false).is_none());
    }

    #[test]
    fn chiamata_esce_e_restituisce_tutto() {
        let (mut c, mut d) = (Page::ZERO, [Page::ZERO, Page::ZERO]);
        let mut sp = Space { base: 0x1000_0000, code: &mut c, data: &mut d };
        let mut prog = [0u8; 32];
        prog[..12].copy_from_slice(&WANT_MSG);
        prog[16..28].copy_from_slice(&EXIT_MSG);
        sp.load(&prog, &[0xCC]);
        let mut m = Monolith::new(Res { cpu_threads: 8, gpu_pct: 100, ram_kb: 1 << 20, vram_kb: 0 });
        assert!(m.launch(&TEST_APP));
        assert_eq!(m.call(&mut sp, 0x1000_0000, 0x1000_1000), (0, false));
        assert_eq!(m.call(&mut sp, 0x1000_0010, 0x1000_1010), (0, true));
        assert!(good_reply(&mut sp));
        assert!(m.idle());
        assert_eq!(m.call(&mut sp, 0x4000, 0x1000_1000).0, EFAULT);
        assert_eq!(m.call(&mut sp, 0x1000_0000, 0x1000_0000).0, EFAULT, "risposta nel codice");
    }
}
