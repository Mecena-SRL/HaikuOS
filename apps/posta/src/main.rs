//! Posta isolata (ring 3 / EL0), come `desk/src/apps/mail.rs`: Arrivo con il benvenuto, In uscita,
//! lettura e scrittura. Nessun account ancora: i messaggi scritti restano in uscita, salvati nella
//! cartella dell'app. Disegno con `Paint` (testo a capo dalla scrivania), ☰ e stato con `Declare`.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::string::String;
use alloc::vec::Vec;
use kit::*;

/// Colonne (punti; finestra in `iso::PROGS`): cartelle, elenco, lettura.
const FW: u16 = 140;
const LX: u16 = 164;
const LW: u16 = 240;
const VX: u16 = 412;
const VW: u16 = 336;
const TOP: u16 = 52;
const VH: u16 = 436;
const ROW: u16 = 50;
const FILE: &[u8] = b"in-uscita";
const M_NEW: u32 = K_MENU | 1;
const M_SEND: u32 = K_MENU | 2;
const M_CANCEL: u32 = K_MENU | 3;

#[repr(C)]
struct Out {
    cmds: [u8; 4096],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 4096], reply: [0; 16] };

/// Da, a, oggetto, testo.
type Msg = [String; 4];

struct St {
    boxes: [Vec<Msg>; 2],
    folder: usize,
    open: usize,
    /// Scrittura: a, oggetto, testo e campo attivo.
    compose: Option<([String; 3], usize)>,
}

impl St {
    /// Mette il messaggio scritto in "In uscita". Falso se manca il destinatario.
    fn queue(&mut self) -> bool {
        let Some((f, _)) = self.compose.take_if(|(f, _)| f[0].contains('@')) else { return false };
        let [to, subj, body] = f;
        self.boxes[1].push([String::from("utente"), to, subj, body]);
        (self.folder, self.open) = (1, self.boxes[1].len() - 1);
        true
    }
    /// Esito: "In uscita" è cambiata (da salvare).
    fn key(&mut self, k: u32) -> bool {
        match k {
            M_NEW | N_KEY => self.compose = Some(Default::default()),
            M_SEND | SEND_KEY => return self.queue(),
            M_CANCEL | 27 => self.compose = None,
            _ => {}
        }
        let Some((f, a)) = &mut self.compose else {
            let n = self.boxes[self.folder].len();
            match k {
                K_UP => self.open = self.open.saturating_sub(1),
                K_DOWN if self.open + 1 < n => self.open += 1,
                _ => {}
            }
            return false;
        };
        match k {
            9 => *a = (*a + 1) % 3,
            13 if *a < 2 => *a += 1,
            13 => f[2].push('\n'),
            8 => drop(f[*a].pop()),
            _ => {
                if let Some(c) = char::from_u32(k).filter(|c| !c.is_control()) {
                    if f[*a].len() < if *a == 2 { 3000 } else { 120 } {
                        f[*a].push(c);
                    }
                }
            }
        }
        false
    }
    fn click(&mut self, x: u16, y: u16) -> bool {
        if (12..40).contains(&y) && x >= 648 {
            self.compose = Some(Default::default());
        } else if x < FW + 8 && y >= TOP && y < TOP + 64 {
            (self.folder, self.open, self.compose) = (((y - TOP) / 32) as usize, 0, None);
        } else if (LX..LX + LW).contains(&x) && y >= TOP {
            let i = ((y - TOP) / ROW) as usize;
            if i < self.boxes[self.folder].len() {
                (self.open, self.compose) = (i, None);
            }
        } else if let Some((_, a)) = &mut self.compose {
            if x >= VX + VW - 130 && y >= TOP + VH - 38 {
                return self.queue();
            }
            *a = (((y.saturating_sub(TOP + 10)) / 40) as usize).min(2);
        }
        false
    }
}

const N_KEY: u32 = K_CTRL | 'n' as u32;
const SEND_KEY: u32 = K_CTRL | 13;

fn field(d: &mut Cmds, y: u16, h: u16, t: &str, hint: &[u8], on: bool) {
    let x = VX + 10;
    let w = VW - 20;
    d.rect(x, y, w, h, 6, if on { T_ACCENT } else { T_SEP });
    d.rect(x + 1, y + 1, w - 2, h - 2, 5, T_FIELD);
    if t.is_empty() && !on {
        d.text(x + 9, y + 7, 0, 0, T_TEXT3, false, hint);
    } else {
        let mut s = String::from(t);
        if on {
            s.push('|');
        }
        d.para(x + 9, y + 7, w - 18, h - 10, 0, T_TEXT, s.as_bytes());
    }
}

fn paint(d: &mut Cmds, s: &St) {
    d.button_h(648, 12, 96, 28, b"Scrivi", true);
    for (i, n) in [&b"Arrivo"[..], b"In uscita"].iter().enumerate() {
        let y = TOP + i as u16 * 32;
        if s.folder == i && s.compose.is_none() {
            d.rect(8, y, FW, 28, 6, T_SEL);
        }
        d.text(20, y + 5, 0, 0, T_TEXT, false, n);
    }
    for (i, m) in s.boxes[s.folder].iter().enumerate().take(8) {
        let y = TOP + i as u16 * ROW;
        if s.open == i && s.compose.is_none() {
            d.rect(LX, y, LW, ROW - 2, 6, T_SEL);
        }
        d.text_st(LX + 10, y + 5, 0, 0, T_TEXT, 5, m[if s.folder == 0 { 0 } else { 1 }].as_bytes());
        d.text_st(LX + 10, y + 25, 0, 0, T_TEXT2, 4, m[2].as_bytes());
    }
    d.rect(VX, TOP, VW, VH, 10, T_SIDEBAR);
    if let Some((f, a)) = &s.compose {
        for (k, hint) in [&b"A (indirizzo)"[..], b"Oggetto", b"Testo"].iter().enumerate() {
            field(d, TOP + 10 + k as u16 * 40, if k == 2 { VH - 130 } else { 30 }, &f[k], hint, *a == k);
        }
        d.button_h(VX + VW - 130, TOP + VH - 38, 120, 28, b"Metti in uscita", true);
    } else if let Some(m) = s.boxes[s.folder].get(s.open) {
        d.text_st(VX + 14, TOP + 12, 0, 1, T_TEXT, 5, m[2].as_bytes());
        let who = alloc::format!("Da {} a {}", m[0], m[1]);
        d.text_st(VX + 14, TOP + 44, 0, 0, T_TEXT2, 4, who.as_bytes());
        d.para(VX + 14, TOP + 74, VW - 28, VH - 84, 0, T_TEXT, m[3].as_bytes());
    }
}

fn declare(d: &mut Cmds, s: &St, reply: &mut [u8; 16]) {
    let off = s.compose.is_none() as u8;
    d.menu(b"Messaggio");
    d.item(1, 0, b"Ctrl+N", b"Scrivi");
    d.item(2, off, b"Ctrl+Invio", b"Metti in uscita");
    d.item(3, off, b"Esc", b"Annulla");
    let t = alloc::format!("{} in uscita", s.boxes[1].len());
    d.status(t.as_bytes());
    d.declare(reply);
}

/// "In uscita" nella cartella dell'app: campi separati da 0x1F, messaggi da 0x1E.
fn load(out: &mut Out, s: &mut St) {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(false, FILE, v.len() as u32, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { break };
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            break;
        }
    }
    for r in core::str::from_utf8(&v).unwrap_or("").split('\x1e').filter(|r| !r.is_empty()) {
        let mut f = r.split('\x1f').map(String::from);
        let mut m: Msg = Default::default();
        for x in m.iter_mut() {
            *x = f.next().unwrap_or_default();
        }
        s.boxes[1].push(m);
    }
}

fn save(out: &mut Out, s: &St) {
    let t: String = s.boxes[1].iter().map(|m| m.join("\x1f") + "\x1e").collect();
    let mut off = 0;
    for part in t.as_bytes().chunks(4000) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(true, FILE, off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            break;
        }
        off += part.len() as u32;
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let hello: Msg = [
        "HaikuOS".into(),
        "utente".into(),
        "Benvenuto in Posta".into(),
        "Questa è una versione minima. Si possono leggere e scrivere messaggi; l'invio arriverà con gli account (IMAP e SMTP sopra TLS).".into(),
    ];
    let mut s = St { boxes: [alloc::vec![hello], Vec::new()], folder: 0, open: 0, compose: None };
    load(out, &mut s);
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &s);
            d.send(&mut out.reply);
            declare(&mut d, &s, &mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        };
        let changed = if k & CLICK != 0 && k & K_MENU == 0 { s.click((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16) } else { s.key(k) };
        if changed {
            save(out, &s);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
