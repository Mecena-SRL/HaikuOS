//! Telefono e Messaggi isolati (ring 3 / EL0), come `desk/src/apps/phone.rs`: stessa logica del
//! telefono (`haiku-phonecore`). Il modem è quello finto finché il kernel non collega il vero.
//! Disegno con `Paint`, ☰ e stato con `Declare`.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_phonecore::phone::{CallState, Phone};
use haiku_phonecore::telephony::SimModem;
use kit::*;

/// Finestra 380 punti di larghezza (`iso::PROGS`); tasti del tastierino.
const WW: u16 = 380;
const BOTTOM: u16 = 372;
const KEYS: [char; 12] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '*', '0', '#'];
const BW: u16 = (WW - 48) / 3;
const BH: u16 = 44;
const M_PHONE: u32 = K_MENU | 1;
const M_SMS: u32 = K_MENU | 2;
const M_BACK: u32 = K_MENU | 3;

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

struct St {
    phone: Phone<SimModem>,
    /// 0 tastierino, 1 messaggi.
    tab: u8,
    peer: Option<String>,
    field: String,
}

impl St {
    fn send(&mut self) {
        let to = self.peer.clone().unwrap_or_else(|| self.phone.dial_buf.clone());
        if self.phone.send_sms(&to, &self.field).is_ok() {
            self.field.clear();
        }
    }
    fn call(&mut self) {
        if self.phone.call == CallState::Idle {
            let _ = self.phone.call();
        } else {
            self.phone.hangup();
        }
    }
    fn key(&mut self, k: u32) {
        match (self.tab, k) {
            (_, M_PHONE) => (self.tab, self.peer) = (0, None),
            (_, M_SMS) => self.tab = 1,
            (_, M_BACK) | (1, 27) => self.peer = None,
            (_, 9) => (self.tab, self.peer) = (1 - self.tab, None),
            (0, 8) => self.phone.backspace(),
            (0, 13) => self.call(),
            (1, 13) if self.peer.is_some() => self.send(),
            (1, 8) => drop(self.field.pop()),
            (1, K_UP | K_DOWN) if self.peer.is_none() => self.peer = self.phone.peers().first().map(|s| s.to_string()),
            (t, _) => {
                let Some(c) = char::from_u32(k).filter(|c| !c.is_control()) else { return };
                if t == 0 {
                    self.phone.press(c);
                } else if self.peer.is_some() && self.field.len() < 160 {
                    self.field.push(c);
                }
            }
        }
    }
    fn click(&mut self, x: u16, y: u16) {
        if (10..38).contains(&y) {
            (self.tab, self.peer) = ((x >= WW / 2) as u8, None);
        } else if self.tab == 0 {
            let (col, row) = (x.saturating_sub(16) / (BW + 8), y.saturating_sub(112) / (BH + 8));
            if y >= 112 && row < 4 && col < 3 {
                self.phone.press(KEYS[(row * 3 + col) as usize]);
            } else if y >= 112 && row == 4 {
                self.call();
            }
        } else if self.peer.is_some() {
            if (52..80).contains(&y) && x < 82 {
                self.peer = None;
            } else if y >= BOTTOM - 44 && x >= WW - 84 {
                self.send();
            }
        } else if y >= 52 {
            self.peer = self.phone.peers().get(((y - 52) / 42) as usize).map(|s| s.to_string());
        }
    }
}

fn paint(d: &mut Cmds, s: &mut St) {
    let un = s.phone.unread();
    for (i, n) in [&b"Telefono"[..], if un > 0 { b"Messaggi *" } else { b"Messaggi" }].iter().enumerate() {
        d.button_h(12 + i as u16 * (WW - 24) / 2, 10, (WW - 24) / 2 - 6, 28, n, s.tab as usize == i);
    }
    let y = 52;
    if s.tab == 0 {
        let st: &[u8] = match &s.phone.call {
            CallState::Idle => b"Pronto",
            CallState::Ringing(_) => b"Chiamata in arrivo",
            CallState::Dialing(_) => b"Composizione...",
            CallState::Active(_) => b"In chiamata",
        };
        d.text(16, y, 0, 0, T_TEXT2, false, st);
        d.text_st(16, y + 22, 0, 1, T_TEXT, 4, s.phone.dial_buf.as_bytes());
        for (k, c) in KEYS.iter().enumerate() {
            let (cx, cy) = ((k % 3) as u16, (k / 3) as u16);
            let mut b = [0u8; 4];
            d.button_h(16 + cx * (BW + 8), y + 60 + cy * (BH + 8), BW, BH, c.encode_utf8(&mut b).as_bytes(), false);
        }
        let idle = s.phone.call == CallState::Idle;
        d.button_h(16, y + 60 + 4 * (BH + 8), WW - 32, BH, if idle { b"Chiama" } else { b"Termina" }, idle);
    } else if let Some(peer) = s.peer.clone() {
        d.button_h(12, y, 70, 28, b"Indietro", false);
        d.text_st(92, y + 4, 0, 0, T_TEXT, 4, peer.as_bytes());
        let msgs = s.phone.thread(&peer);
        let mut yy = y + 40;
        for m in msgs.iter().rev().take(5).rev() {
            let x = if m.incoming { 12 } else { WW / 3 };
            d.rect(x, yy, WW * 2 / 3 - 12, 36, 8, if m.incoming { T_CONTROL } else { T_SEL });
            d.text_st(x + 8, yy + 8, 0, 0, T_TEXT, 4, m.text.as_bytes());
            yy += 42;
        }
        let (fx, fy, fw) = (12, BOTTOM - 44, WW - 104);
        d.rect(fx, fy, fw, 30, 6, T_ACCENT);
        d.rect(fx + 1, fy + 1, fw - 2, 28, 5, T_FIELD);
        let t = s.field.clone() + "|";
        d.text_st(fx + 9, fy + 7, 0, 0, T_TEXT, 4, t.as_bytes());
        d.button_h(WW - 84, BOTTOM - 44, 72, 30, b"Invia", true);
    } else {
        let peers: Vec<String> = s.phone.peers().iter().map(|p| p.to_string()).collect();
        if peers.is_empty() {
            d.text(16, y, 0, 0, T_TEXT3, false, b"Nessun messaggio");
        }
        for (i, n) in peers.iter().enumerate().take(7) {
            let yy = y + i as u16 * 42;
            d.rect(12, yy, WW - 24, 40, 6, T_SIDEBAR);
            d.text_st(24, yy + 10, 0, 0, T_TEXT, 4, n.as_bytes());
        }
    }
}

fn declare(d: &mut Cmds, s: &St, reply: &mut [u8; 16]) {
    d.menu(b"Vai");
    d.item(1, (s.tab == 0) as u8 * 2, b"", b"Telefono");
    d.item(2, (s.tab == 1) as u8 * 2, b"", b"Messaggi");
    d.sep();
    d.item(3, s.peer.is_none() as u8, b"Esc", b"Indietro");
    let t = match s.phone.unread() {
        0 => String::from("Nessun messaggio nuovo"),
        n => alloc::format!("{n} da leggere"),
    };
    d.status(t.as_bytes());
    d.declare(reply);
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut s = St { phone: Phone::new(SimModem::new()), tab: 0, peer: None, field: String::new() };
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &mut s);
            d.send(&mut out.reply);
            declare(&mut d, &s, &mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            // Il modem si interroga quando non ci sono tasti: chiamate e messaggi in arrivo.
            let (n, c) = (s.phone.sms.len(), s.phone.call.clone());
            s.phone.poll();
            dirty = n != s.phone.sms.len() || c != s.phone.call;
            call(&IDLE, &mut out.reply);
            continue;
        };
        if k & CLICK != 0 && k & K_MENU == 0 {
            s.click((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16);
        } else {
            s.key(k);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
