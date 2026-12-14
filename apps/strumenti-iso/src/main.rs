//! Strumenti isolati (ring 3 / EL0), come `desk/src/apps/tools.rs`: posizione, radio, bussola e
//! rete con stato e calcoli del telefono (`haiku-strumenti`). Senza sensori restano i messaggi di
//! attesa: i driver li collegheranno con chiamate apposite. Disegno con `Paint`, ☰ con `Declare`.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::format;
use alloc::string::String;
use haiku_strumenti::{rotta, sen_cos, Banda, Fase, Pagina, Strumenti};
use kit::*;

/// Finestra 460 punti di larghezza (`iso::PROGS`), contenuto alto `HH`.
const WW: u16 = 460;
const HH: u16 = 400;
const PAGES: [Pagina; 4] = [Pagina::Posizione, Pagina::Radio, Pagina::Bussola, Pagina::Rete];
const NAMES: [&[u8]; 4] = [b"Posizione", b"Radio", b"Bussola", b"Rete"];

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

fn gradi(e7: i32, pos: char, neg: char) -> String {
    let a = e7.unsigned_abs();
    format!("{}.{:05}° {}", a / 10_000_000, a % 10_000_000 / 100, if e7 < 0 { neg } else { pos })
}

fn t(d: &mut Cmds, x: u16, y: u16, title: bool, c: u8, s: &str) {
    d.text_st(x, y, 0, title as u8, c, 4, s.as_bytes());
}

fn paint(d: &mut Cmds, st: &Strumenti) {
    let bw = (WW - 24) / 4;
    for (i, n) in NAMES.iter().enumerate() {
        d.button_h(12 + i as u16 * bw, 10, bw - 6, 28, n, i == st.pagina as usize);
    }
    let (x, mut y, line) = (16u16, 56u16, 26u16);
    match st.pagina {
        Pagina::Posizione => match st.ultimo {
            None => d.text(x, y, 0, 0, T_TEXT2, false, b"In attesa dei satelliti..."),
            Some(f) => {
                t(d, x, y, true, T_TEXT, &gradi(f.lat_e7, 'N', 'S'));
                t(d, x, y + line + 8, true, T_TEXT, &gradi(f.lon_e7, 'E', 'W'));
                y += 2 * line + 24;
                for s in [f.quota_cm.map(|q| format!("Quota {} m", q / 100)), f.velocita_cms.map(|v| format!("Velocità {} km/h", (v * 36 + 500) / 1000)), f.sats.map(|s| format!("Satelliti {s}"))].into_iter().flatten() {
                    t(d, x, y, false, T_TEXT2, &s);
                    y += line;
                }
                // Mappa: traccia scalata (nord in alto), stessa scala sui due assi.
                let (aw, ah) = (WW - 32, HH.saturating_sub(y + 16));
                d.rect(x, y + 4, aw, ah, 6, T_FIELD);
                let tr = st.traccia();
                let (mut l0, mut l1, mut o0, mut o1) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
                for &(la, lo) in tr {
                    (l0, l1, o0, o1) = (l0.min(la), l1.max(la), o0.min(lo), o1.max(lo));
                }
                let span = ((l1 as i64 - l0 as i64).max(o1 as i64 - o0 as i64)).max(1);
                let side = (aw.min(ah) as i64 - 24).max(1);
                let (cx, cy) = ((x + aw / 2) as i64, (y + 4 + ah / 2) as i64);
                for (k, &(la, lo)) in tr.iter().enumerate() {
                    let px = cx + (lo as i64 - (o0 as i64 + o1 as i64) / 2) * side / span;
                    let py = cy - (la as i64 - (l0 as i64 + l1 as i64) / 2) * side / span;
                    let last = k + 1 == tr.len();
                    d.circle(px as u16, py as u16, if last { 6 } else { 2 }, if last { T_RED } else { T_TEXT3 });
                }
            }
        },
        Pagina::Radio if !st.radio_presente => d.text(x, y, 0, 0, T_TEXT2, false, b"Radio non collegata"),
        Pagina::Radio => {
            let f = st.freq as i32;
            let s = if matches!(st.banda, Banda::Fm) { format!("{}.{} MHz", f / 100, f % 100 / 10) } else { format!("{f} kHz") };
            t(d, x, y, true, T_TEXT, &s);
            if st.nome_ok {
                t(d, x, y + line + 8, false, T_TEXT2, core::str::from_utf8(&st.nome).unwrap_or(""));
            }
            y += 2 * line + 16;
            for c in st.lista().iter().take(8) {
                t(d, x, y, false, T_TEXT2, &format!("{}  ({})", c.freq, c.rssi));
                y += line;
            }
        }
        Pagina::Bussola => match st.mag {
            None => d.text(x, y, 0, 0, T_TEXT2, false, b"Sensore non collegato"),
            Some(m) => {
                let g = rotta(m);
                t(d, x, y, true, T_TEXT, &format!("{g}°"));
                let rad = ((HH - y - 60) / 2).min(WW / 2 - 20);
                let (cx, cy) = (WW / 2, y + 40 + (HH - y - 60) / 2);
                d.circle(cx, cy, rad.min(255) as u8, T_TEXT3);
                d.circle(cx, cy, (rad.min(255) - 2) as u8, T_WINDOW);
                // L'ago punta al nord: punti lungo -rotta rispetto all'alto.
                let (s, co) = sen_cos((360 - g as i32) % 360);
                for k in 1..=8 {
                    let r = rad as i32 * k / 8;
                    d.circle((cx as i32 + r * s / 1000) as u16, (cy as i32 - r * co / 1000) as u16, 3, T_RED);
                }
                t(d, x + 90, y + 6, false, T_TEXT2, &format!("Inclinazione {} {} mg", st.acc[0], st.acc[1]));
                let gi = st.giro;
                t(d, x + 90, y + 6 + line, false, T_TEXT2, &format!("Giroscopio {} {} {} gradi/s", gi[0] / 1000, gi[1] / 1000, gi[2] / 1000));
            }
        },
        Pagina::Rete => {
            let n = &st.rete;
            let on = n.fase == Fase::Attiva;
            d.text(x, y, 0, 1, if on { 7 } else { T_TEXT }, false, [&b"Spenta"[..], b"Connessione...", b"Attiva"][n.fase as usize]);
            t(d, x, y + line + 8, false, T_TEXT2, &format!("APN {}", n.apn()));
            for (k, (l, a)) in [("IP", n.ip), ("DNS", n.dns)].into_iter().enumerate() {
                if let Some([a, b, c, e]) = a {
                    t(d, x, y + (k as u16 + 2) * line + 8, false, T_TEXT2, &format!("{l} {a}.{b}.{c}.{e}"));
                }
            }
        }
    }
}

fn declare(d: &mut Cmds, st: &Strumenti, reply: &mut [u8; 16]) {
    d.menu(b"Vai");
    for (i, n) in NAMES.iter().enumerate() {
        let k = [b'C', b't', b'r', b'l', b'+', b'1' + i as u8];
        d.item(i as u16 + 1, (i == st.pagina as usize) as u8 * 2, &k, n);
    }
    d.declare(reply);
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut st = Strumenti::new();
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &st);
            d.send(&mut out.reply);
            declare(&mut d, &st, &mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        };
        let page = if k & CLICK != 0 && k & K_MENU == 0 {
            let (x, y) = ((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16);
            (10..38).contains(&y).then(|| (x.saturating_sub(12) / ((WW - 24) / 4)) as usize)
        } else {
            match k {
                _ if k & K_MENU != 0 => Some((k & 0xFFFF) as usize - 1),
                _ if k & K_CTRL != 0 => (k & 0xFF).checked_sub('1' as u32).map(|i| i as usize),
                9 | K_RIGHT => Some((st.pagina as usize + 1) % 4),
                K_LEFT => Some((st.pagina as usize + 3) % 4),
                _ => None,
            }
        };
        if let Some(&p) = page.and_then(|i| PAGES.get(i)) {
            st.pagina = p;
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
