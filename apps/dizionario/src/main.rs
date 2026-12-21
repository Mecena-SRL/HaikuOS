//! Dizionario isolato (ring 3 / EL0): italiano ↔ inglese offline, stessi dati del Dizionario
//! della scrivania. Tasti con `Input`, disegno con `Paint`.
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

/// Righe "italiano TAB inglese". Nelle pagine dati (64 KB), non nel codice (16 KB).
#[link_section = ".data.dict"]
static DICT: [u8; include_bytes!("../../../desk/src/apps/dict.txt").len()] = *include_bytes!("../../../desk/src/apps/dict.txt");

/// Finestra in punti (come `haiku_desk::apps::iso::PROGS`).
const WW: u16 = 360;
const MAX: usize = 5;
/// Prima voce e passo delle voci (punti).
const ROW0: u16 = 108;
const ROW: usize = 58;

#[repr(C)]
struct Out {
    cmds: [u8; 2048],
    reply: [u8; 16],
}
/// Manifest: schermo e tasti (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 2048], reply: [0; 16] };

/// Parola cercata (UTF-8, minuscole ASCII) e direzione.
struct Dict {
    q: [u8; 48],
    n: usize,
    it: bool,
}

impl Dict {
    /// Clic: il pulsante in alto inverte la direzione; una voce cerca la sua traduzione.
    fn click(&mut self, y: u16) {
        if y < 44 {
            self.it = !self.it;
        } else if let Some(r) = y.checked_sub(ROW0).map(|v| v as usize / ROW) {
            let hit = self.hits().nth(r).map(|h| h.1);
            if let Some(t) = hit {
                self.n = t.len().min(self.q.len());
                for (d, &c) in self.q.iter_mut().zip(t) {
                    *d = c.to_ascii_lowercase();
                }
                self.it = !self.it;
            }
        }
    }
    fn key(&mut self, k: u32) {
        match k {
            8 => {
                // Toglie l'ultimo carattere UTF-8 intero.
                while self.n > 0 {
                    self.n -= 1;
                    if self.q[self.n] & 0xC0 != 0x80 {
                        break;
                    }
                }
            }
            9 => self.it = !self.it,
            27 => self.n = 0,
            _ => {
                let Some(c) = char::from_u32(k).filter(|c| !c.is_control()) else { return };
                let c = c.to_ascii_lowercase();
                if self.n + c.len_utf8() <= self.q.len() {
                    self.n += c.encode_utf8(&mut self.q[self.n..]).len();
                }
            }
        }
    }
    /// Coppie (prima, seconda) nell'ordine mostrato: italiano per prefisso, inglese per parte.
    /// Solo byte, niente ricerca di testo della libreria: il codice resta sotto i 16 KB.
    fn hits(&self) -> impl Iterator<Item = (&'static [u8], &'static [u8])> + '_ {
        let q = &self.q[..self.n];
        // SAFETY: `DICT` non viene mai scritto.
        let dict: &'static [u8] = unsafe { &*core::ptr::addr_of!(DICT) };
        dict.split(|&b| b == b'\n')
            .filter_map(|l| {
                let t = l.iter().position(|&b| b == b'\t')?;
                Some((&l[..t], &l[t + 1..]))
            })
            .filter(move |&(i, e)| !q.is_empty() && if self.it { i.starts_with(q) } else { e.windows(q.len()).any(|w| w == q) })
            .map(|(i, e)| if self.it { (i, e) } else { (e, i) })
            .take(MAX)
    }
}

fn paint(d: &mut Cmds, s: &Dict) {
    let head: &[u8] = if s.it { "Italiano → Inglese".as_bytes() } else { "Inglese → Italiano".as_bytes() };
    d.button_h(12, 8, WW - 24, 32, head, false);
    d.rect(12, 52, WW - 24, 40, 8, T_SEP);
    d.rect(13, 53, WW - 26, 38, 7, T_FIELD);
    if s.n == 0 {
        d.text(24, 62, 0, 0, T_TEXT2, false, b"Scrivi una parola");
    } else {
        d.text(24, 62, 0, 0, T_TEXT, false, &s.q[..s.n]);
    }
    let mut y = ROW0;
    for (a, b) in s.hits() {
        d.text(16, y, 0, 20, T_TEXT, true, a);
        d.text(16, y + 26, 0, 0, T_TEXT2, false, b);
        y += ROW as u16;
    }
    if s.n > 0 && y == ROW0 {
        d.text(16, y, 0, 0, T_TEXT2, false, b"Nessuna voce");
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut s = Dict { q: [0; 48], n: 0, it: true };
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &s);
            d.send(&mut out.reply);
        }
        call(&INPUT, &mut out.reply);
        if out.reply[0] != 0x85 {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        }
        let k = u32_at(&out.reply, 1);
        if k & CLICK == 0 {
            s.key(k);
        } else {
            s.click((k & 0xFFF) as u16);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
