//! Calcolatrice isolata (ring 3 / EL0): tasti e clic dal monolite (`Input`), disegno con
//! `Paint` (testo e pulsanti resi dalla scrivania). Numeri in virgola fissa (4 decimali).
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

const ONE: i64 = 10_000;
/// Tastierino, riga per riga (come sui telefoni): 8 = ⌫, 1 = ±.
const PAD: &[u8; 20] = b"C\x08%/789*456-123+\x010.=";
/// Finestra in punti (come `haiku_desk::apps::iso::PROGS`): tasti 64x52, passo 70x58.
const WW: u16 = 300;
const TOP: u16 = 64;

#[repr(C)]
struct Out {
    cmds: [u8; 2048],
    reply: [u8; 16],
}
/// Manifest: permessi chiesti (schermo e tasti), bit di `haiku-caps`. Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 2048], reply: [0; 16] };

/// Stato: accumulatore, numero in scrittura, operazione in sospeso, decimali scritti.
struct Calc {
    acc: i64,
    cur: i64,
    op: u8,
    dec: u32,
    fresh: bool,
    err: bool,
}

impl Calc {
    fn apply(&mut self) {
        let (a, b) = (self.acc, self.cur);
        let r = match self.op {
            b'+' => a.checked_add(b),
            b'-' => a.checked_sub(b),
            b'*' => a.checked_mul(b).map(|v| v / ONE),
            b'/' => (b != 0).then(|| a.saturating_mul(ONE) / b),
            _ => Some(b),
        };
        match r {
            Some(v) if v.abs() < 1_000_000_000 * ONE => self.cur = v,
            _ => self.err = true,
        }
        self.acc = self.cur;
    }

    fn key(&mut self, k: u8) {
        if self.err && k != b'C' {
            return;
        }
        match k {
            b'0'..=b'9' => {
                if self.fresh {
                    (self.cur, self.dec, self.fresh) = (0, 0, false);
                }
                let d = (k - b'0') as i64 * if self.cur < 0 { -1 } else { 1 };
                if self.dec == 0 && self.cur.abs() < 100_000_000 * ONE {
                    self.cur = self.cur * 10 + d * ONE;
                } else if (1..5).contains(&self.dec) {
                    self.cur += d * ONE / 10i64.pow(self.dec);
                    self.dec += 1;
                }
            }
            b'.' if self.dec == 0 => {
                if self.fresh {
                    (self.cur, self.fresh) = (0, false);
                }
                self.dec = 1;
            }
            b'+' | b'-' | b'*' | b'/' | b'=' => {
                self.apply();
                self.op = if k == b'=' { 0 } else { k };
                self.fresh = true;
                self.dec = 0;
            }
            8 if !self.fresh => match self.dec {
                0 => self.cur = self.cur / (10 * ONE) * ONE,
                1 => self.dec = 0,
                n => {
                    let w = ONE / 10i64.pow(n - 2);
                    (self.cur, self.dec) = (self.cur / w * w, n - 1);
                }
            },
            1 => self.cur = -self.cur,
            b'%' => {
                let p = if matches!(self.op, b'+' | b'-') { self.acc as i128 } else { ONE as i128 };
                self.cur = (p * self.cur as i128 / (100 * ONE as i128)) as i64;
                self.fresh = true;
                self.dec = 0;
            }
            b'C' => *self = Calc::new(),
            _ => {}
        }
    }

    fn new() -> Calc {
        Calc { acc: 0, cur: 0, op: 0, dec: 0, fresh: true, err: false }
    }

    /// Testo del display, allineato a destra in `buf`; restituisce l'inizio.
    fn text(&self, buf: &mut [u8; 16]) -> usize {
        fmt(self.cur, self.dec, buf)
    }
}

/// `v` con `dec` (decimali già scritti), allineato a destra in `buf`; restituisce l'inizio.
fn fmt(v: i64, dec: u32, buf: &mut [u8; 16]) -> usize {
    let mut i = buf.len();
    let mut put = |c: u8| {
        i -= 1;
        buf[i] = c;
    };
    let neg = v < 0;
    let v = v.unsigned_abs();
    let (mut int, mut frac) = (v / ONE as u64, v % ONE as u64);
    let mut n = 4;
    while n > 0 && frac % 10 == 0 && (dec == 0 || n >= dec) {
        frac /= 10;
        n -= 1;
    }
    for _ in 0..n {
        put(b'0' + (frac % 10) as u8);
        frac /= 10;
    }
    if n > 0 || dec == 1 {
        put(b'.');
    }
    loop {
        put(b'0' + (int % 10) as u8);
        int /= 10;
        if int == 0 {
            break;
        }
    }
    if neg {
        put(b'-');
    }
    i
}

fn label(ch: u8) -> &'static [u8] {
    match ch {
        b'*' => "×".as_bytes(),
        b'/' => "÷".as_bytes(),
        b'-' => "−".as_bytes(),
        b'.' => b",",
        8 => "⌫".as_bytes(),
        1 => "±".as_bytes(),
        _ => &PAD[PAD.iter().position(|&p| p == ch).unwrap_or(0)..][..1],
    }
}

fn paint(d: &mut Cmds, c: &Calc) {
    let mut buf = [0u8; 16];
    let s = if c.err {
        buf[10..].copy_from_slice(b"Errore");
        10
    } else {
        c.text(&mut buf)
    };
    for b in &mut buf[s..] {
        if *b == b'.' {
            *b = b',';
        }
    }
    if c.op != 0 && !c.err {
        // Riga piccola sopra il numero: l'operazione in sospeso, come KCalc.
        let (mut b, mut line, mut n) = ([0u8; 16], [0u8; 32], 0);
        let s = fmt(c.acc, 0, &mut b);
        for &x in &b[s..] {
            line[n] = if x == b'.' { b',' } else { x };
            n += 1;
        }
        line[n] = b' ';
        let l = label(c.op);
        line[n + 1..n + 1 + l.len()].copy_from_slice(l);
        d.text_st(16, 4, WW - 32, 14, T_TEXT2, 2, &line[..n + 1 + l.len()]);
    }
    d.text_st(16, 14, WW - 32, 40, T_TEXT, 2, &buf[s..]);
    for (i, &ch) in PAD.iter().enumerate() {
        let op = i % 4 == 3;
        d.button_h(12 + i as u16 % 4 * 70, TOP + i as u16 / 4 * 58, 64, 52, label(ch), op);
    }
}

/// Tasto premuto da un clic nella finestra.
fn hit(x: u16, y: u16) -> Option<u8> {
    let (cx, cy) = (x.checked_sub(12)? / 70, y.checked_sub(TOP)? / 58);
    (cx < 4 && cy < 5).then(|| PAD[cy as usize * 4 + cx as usize])
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Calc::new();
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &c);
            d.send(&mut out.reply);
        }
        call(&INPUT, &mut out.reply);
        if out.reply[0] != 0x85 {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        }
        let k = u32_at(&out.reply, 1);
        let key = if k & CLICK != 0 {
            hit((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16)
        } else {
            match k {
                13 | 10 => Some(b'='),
                27 | 0x63 | 0x43 => Some(b'C'),
                0x78 => Some(b'*'),
                0x2C => Some(b'.'),
                8 => Some(8),
                0x20..=0x7E => Some(k as u8),
                _ => None,
            }
        };
        if let Some(key) = key {
            c.key(key);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
