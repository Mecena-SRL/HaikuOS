//! Atomo HID: dal report descriptor (crate `haiku-hid`) alla disposizione dei campi, poi dai
//! report agli eventi. Tastiera: tasti premuti e rilasciati (differenza tra report). Mouse:
//! spostamenti relativi e pulsanti. Traduzione facoltativa in codici PS/2 set 1, così il kernel
//! riusa un solo decodificatore di tastiera.

use haiku_hid::{parse, Field};

pub const PAGE_DESKTOP: u16 = 0x01;
pub const PAGE_KEYS: u16 = 0x07;
pub const PAGE_BUTTONS: u16 = 0x09;

/// Dove sono i dati di una tastiera nel report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KbdLayout {
    /// 0 = report senza ID; altrimenti il primo byte del report deve valere questo.
    pub report_id: u8,
    pub mods_bit: u32,
    pub keys_bit: u32,
    pub keys: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseLayout {
    pub report_id: u8,
    pub buttons_bit: u32,
    pub buttons: u8,
    pub x_bit: u32,
    pub y_bit: u32,
    /// Bit per asse (8 o 16 di solito).
    pub size: u8,
    pub wheel_bit: Option<u32>,
    /// Bit della rotella (di solito 8, anche con assi da 12 o 16).
    pub wheel_size: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Keyboard(KbdLayout),
    Mouse(MouseLayout),
    /// Report validi ma senza tastiera né mouse riconoscibili: si espongono grezzi.
    Other,
}

/// Disposizione del protocollo boot (HID 1.11, appendice B).
pub const BOOT_KBD: KbdLayout = KbdLayout { report_id: 0, mods_bit: 0, keys_bit: 16, keys: 6 };
pub const BOOT_MOUSE: MouseLayout = MouseLayout { report_id: 0, buttons_bit: 0, buttons: 3, x_bit: 8, y_bit: 16, size: 8, wheel_bit: None, wheel_size: 8 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Descriptor(haiku_hid::Error),
}

const MAX_FIELDS: usize = 64;

/// Disposizione dal report descriptor. Fail closed: se il descrittore non si legge, errore
/// (il chiamante può tornare al protocollo boot, se la sottoclasse lo dichiara).
pub fn layout(desc: &[u8]) -> Result<Layout, Error> {
    Ok(match layouts(desc)? {
        (Some(k), _) => Layout::Keyboard(k),
        (_, Some(m)) => Layout::Mouse(m),
        _ => Layout::Other,
    })
}

/// Come `layout`, per chi in un descrittore solo ha sia la tastiera sia il mouse (report con ID diversi).
pub fn layouts(desc: &[u8]) -> Result<(Option<KbdLayout>, Option<MouseLayout>), Error> {
    let mut f = [Field::default(); MAX_FIELDS];
    let n = parse(desc, &mut f).map_err(Error::Descriptor)?;
    Ok(from_fields(&f[..n]))
}

/// Come `layouts`, dai campi già letti (`haiku_hid::parse`).
pub fn from_fields(f: &[Field]) -> (Option<KbdLayout>, Option<MouseLayout>) {
    let (mut kbd, mut mouse) = (None, None);
    // Il primo bit di un report con ID è dopo il byte dell'ID.
    let off = |x: &Field| x.bit + if x.report_id != 0 { 8 } else { 0 };
    let input = |x: &&Field| x.input && !x.constant;
    let mods = f.iter().filter(input).find(|x| x.usage_page == PAGE_KEYS && x.variable && x.size == 1 && x.count == 8);
    let keys = f.iter().filter(input).find(|x| x.usage_page == PAGE_KEYS && !x.variable && x.size == 8);
    if let (Some(m), Some(k)) = (mods, keys) {
        if m.report_id == k.report_id {
            kbd = Some(KbdLayout { report_id: k.report_id, mods_bit: off(m), keys_bit: off(k), keys: k.count.min(16) as u8 });
        }
    }
    let buttons = f.iter().filter(input).find(|x| x.usage_page == PAGE_BUTTONS && x.variable);
    // Spostamenti: una posizione è la leva di un controller di gioco, o un puntatore assoluto.
    let xf = f.iter().filter(input).find(|x| x.usage_page == PAGE_DESKTOP && x.usage == 0x30 && x.variable && x.relative);
    if let (Some(b), Some(x)) = (buttons, xf) {
        if b.report_id == x.report_id && matches!(x.size, 1..=16) {
            // Y nello stesso campo (usage 0x30, 0x31 di fila) o in un campo suo.
            let y = if x.count >= 2 {
                Some(off(x) + x.size)
            } else {
                f.iter().filter(input).find(|y| y.usage == 0x31 && y.report_id == x.report_id && y.size == x.size).map(off)
            };
            let wheel = if x.count >= 3 {
                Some((off(x) + 2 * x.size, x.size))
            } else {
                f.iter().filter(input).find(|w| w.usage == 0x38 && w.report_id == x.report_id && matches!(w.size, 1..=16)).map(|w| (off(w), w.size))
            };
            if let Some(y) = y {
                mouse = Some(MouseLayout {
                    report_id: x.report_id,
                    buttons_bit: off(b),
                    buttons: (b.size * b.count).min(8) as u8,
                    x_bit: off(x),
                    y_bit: y,
                    size: x.size as u8,
                    wheel_bit: wheel.map(|w| w.0),
                    wheel_size: wheel.map_or(8, |w| w.1 as u8),
                });
            }
        }
    }
    (kbd, mouse)
}

/// ID dei report di feature dichiarati (per la scoperta con GET_REPORT, sola lettura).
pub fn feature_reports(desc: &[u8], out: &mut [u8]) -> usize {
    let mut f = [Field::default(); MAX_FIELDS];
    let Ok(n) = parse(desc, &mut f) else { return 0 };
    let mut k = 0;
    for x in f[..n].iter().filter(|x| x.feature) {
        if k < out.len() && !out[..k].contains(&x.report_id) {
            out[k] = x.report_id;
            k += 1;
        }
    }
    k
}

/// `size` bit dal bit `bit` del report (little-endian, come HID).
pub fn bits(r: &[u8], bit: u32, size: u8) -> Option<u32> {
    let mut v = 0u32;
    for k in 0..size as u32 {
        let b = bit + k;
        let byte = *r.get((b / 8) as usize)?;
        v |= ((byte >> (b % 8)) as u32 & 1) << k;
    }
    Some(v)
}

fn signed(v: u32, size: u8) -> i32 {
    let s = 32 - size as u32;
    ((v << s) as i32) >> s
}

fn id_ok(r: &[u8], id: u8) -> bool {
    id == 0 || r.first() == Some(&id)
}

/// Un tasto premuto o rilasciato. I modificatori hanno gli usage 0xE0..=0xE7.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEv {
    pub usage: u8,
    pub down: bool,
}

/// Stato della tastiera tra un report e l'altro.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keys {
    mods: u8,
    prev: [u8; 16],
}

impl Keys {
    pub const fn new() -> Keys {
        Keys { mods: 0, prev: [0; 16] }
    }

    /// Eventi del nuovo report in `out` (al massimo 8 modificatori e 32 tasti). Ordine:
    /// modificatori premuti, tasti rilasciati, tasti premuti, modificatori rilasciati:
    /// così Maiuscolo+A dà 'A' anche se arrivano nello stesso report.
    pub fn update(&mut self, l: &KbdLayout, r: &[u8], out: &mut [KeyEv; 40]) -> usize {
        if !id_ok(r, l.report_id) {
            return 0;
        }
        let Some(mods) = bits(r, l.mods_bit, 8) else { return 0 };
        let mods = mods as u8;
        let mut now = [0u8; 16];
        let n = l.keys.min(16) as usize;
        for (k, slot) in now.iter_mut().enumerate().take(n) {
            let Some(u) = bits(r, l.keys_bit + 8 * k as u32, 8) else { return 0 };
            *slot = u as u8;
        }
        // Troppi tasti insieme (ErrorRollOver = 1): il report non dice nulla di affidabile.
        if now[..n].contains(&1) {
            return 0;
        }
        let mut k = 0;
        let mut emit = |e: KeyEv| {
            if k < out.len() {
                out[k] = e;
                k += 1;
            }
        };
        for b in 0..8 {
            if mods >> b & 1 == 1 && self.mods >> b & 1 == 0 {
                emit(KeyEv { usage: 0xE0 + b, down: true });
            }
        }
        for &u in self.prev[..n].iter().filter(|&&u| u > 3) {
            if !now[..n].contains(&u) {
                emit(KeyEv { usage: u, down: false });
            }
        }
        for &u in now[..n].iter().filter(|&&u| u > 3) {
            if !self.prev[..n].contains(&u) {
                emit(KeyEv { usage: u, down: true });
            }
        }
        for b in 0..8 {
            if mods >> b & 1 == 0 && self.mods >> b & 1 == 1 {
                emit(KeyEv { usage: 0xE0 + b, down: false });
            }
        }
        self.mods = mods;
        self.prev = now;
        k
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEv {
    pub dx: i32,
    /// Positivo verso il basso (come HID).
    pub dy: i32,
    pub wheel: i32,
    pub buttons: u8,
}

pub fn mouse(l: &MouseLayout, r: &[u8]) -> Option<MouseEv> {
    if !id_ok(r, l.report_id) {
        return None;
    }
    let buttons = bits(r, l.buttons_bit, l.buttons)? as u8;
    let dx = signed(bits(r, l.x_bit, l.size)?, l.size);
    let dy = signed(bits(r, l.y_bit, l.size)?, l.size);
    let wheel = match l.wheel_bit {
        Some(b) => bits(r, b, l.wheel_size).map_or(0, |v| signed(v, l.wheel_size)),
        None => 0,
    };
    Some(MouseEv { dx, dy, wheel, buttons })
}

/// I tasti di un report qualunque nella forma del protocollo boot (modificatori, 0, sei tasti); `None` se il
/// report non è di tastiera, secondo il descrittore `d`. Vale anche per le tastiere che danno un bit per
/// tasto (NKRO): oltre i sei la forma boot non ci sta, e gli altri si perdono.
pub fn boot_keys(d: &[u8], r: &[u8]) -> Option<[u8; 8]> {
    let (mut out, mut n, mut found, mut many) = ([0u8; 8], 2, false, false);
    let mut push = |u: u32| match u {
        0xE0..=0xE7 => out[0] |= 1 << (u - 0xE0),
        1 => many = true,
        4..=0xDF if n < 8 && !out[2..n].contains(&(u as u8)) => {
            out[n] = u as u8;
            n += 1;
        }
        _ => {}
    };
    haiku_hid::walk(d, |f, usages, _, _| {
        if !f.input || f.constant || !id_ok(r, f.report_id) || !(1..=16).contains(&f.size) || f.bit > 1 << 16 {
            return Ok(());
        }
        let page = |u: u32| u >> 16 == PAGE_KEYS as u32;
        if !usages.iter().any(|u| page(u.0)) {
            return Ok(());
        }
        let off = f.bit + if f.report_id != 0 { 8 } else { 0 };
        for k in 0..f.count.min(512) {
            let Some(v) = bits(r, off + k * f.size, f.size as u8) else { break };
            found = true;
            // Variabile: il posto dice il tasto. Lista: il valore dice il tasto.
            let mut i = if f.variable { k } else { v.wrapping_sub(f.logical_min as u32) };
            if f.variable && v == 0 {
                continue;
            }
            for &(a, b) in usages {
                if i <= b - a {
                    if page(a + i) {
                        push((a + i) & 0xFFFF);
                    }
                    break;
                }
                i -= b - a + 1;
            }
        }
        Ok(())
    })
    .ok()?;
    if many {
        out = [0, 0, 1, 1, 1, 1, 1, 1];
    }
    found.then_some(out)
}

/// Un movimento in pacchetti da un byte per asse (la forma del protocollo boot, con la rotella): un mouse
/// a 16 bit può fare più di 127 passi in un report. Falso quando non ne servono altri.
pub fn boot_mouse(e: &mut MouseEv, first: bool) -> Option<[u8; 4]> {
    if !first && (e.dx, e.dy, e.wheel) == (0, 0, 0) {
        return None;
    }
    let mut take = |v: &mut i32| {
        let k = (*v).clamp(-127, 127);
        *v -= k;
        k as i8 as u8
    };
    Some([e.buttons, take(&mut e.dx), take(&mut e.dy), take(&mut e.wheel)])
}

/// Usage HID della tastiera → codice set 1 (bit 7 = prefisso E0). 0 = nessun codice.
pub fn set1(usage: u8) -> u8 {
    const T: [u8; 98] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, // a-p
        0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C, // q-z
        0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, // 1-0
        0x1C, 0x01, 0x0E, 0x0F, 0x39, 0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35, 0x3A,
        0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, // F1-F12
        0xB7, 0x46, 0, 0xD2, 0xC7, 0xC9, 0xD3, 0xCF, 0xD1, 0xCD, 0xCB, 0xD0, 0xC8, // Stamp, Ins..frecce
        0x45, 0xB5, 0x37, 0x4A, 0x4E, 0x9C, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53, // tastierino
        0x56, 0xDD,
    ];
    const MODS: [u8; 8] = [0x1D, 0x2A, 0x38, 0xDB, 0x9D, 0x36, 0xB8, 0xDC];
    match usage {
        0x04..=0x65 => T[usage as usize - 4],
        0xE0..=0xE7 => MODS[usage as usize - 0xE0],
        // Muto e volume dalla pagina della tastiera (chi usa la pagina «consumer» non è ancora letto).
        0x7F => 0xA0,
        0x80 => 0xB0,
        0x81 => 0xAE,
        _ => 0,
    }
}

/// Byte set 1 di un evento (con E0 se serve, bit 7 per il rilascio). 0 byte se senza codice.
pub fn set1_bytes(e: KeyEv, out: &mut [u8; 2]) -> usize {
    let c = set1(e.usage);
    if c == 0 {
        return 0;
    }
    let code = c & 0x7F | (!e.down as u8) << 7;
    if c & 0x80 != 0 {
        *out = [0xE0, code];
        2
    } else {
        out[0] = code;
        1
    }
}

/// I tasti multimediali di `media`, nell'ordine dei bit: usage della pagina Consumer e codice set 1
/// (bit 7 = prefisso E0): play/pausa, brano dopo, prima, stop, muto, volume su, giù.
pub const MEDIA: [(u16, u8); 7] = [(0xCD, 0xA2), (0xB5, 0x99), (0xB6, 0x90), (0xB7, 0xA4), (0xE2, 0xA0), (0xE9, 0xB0), (0xEA, 0xAE)];

/// I tasti multimediali premuti nel report `r`, un bit per voce di `MEDIA`; `None` se il report non è
/// di quelli (pagina Consumer, secondo il descrittore `d`). Il descrittore si rilegge ogni volta: è
/// corto e i tasti sono rari, e le tastiere dichiarano più usage di quanti ne tenga `haiku_hid`.
pub fn media(d: &[u8], r: &[u8]) -> Option<u8> {
    let (mut page, mut lmin, mut size, mut count, mut id) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let (mut list, mut n, mut min) = ([0u16; 32], 0usize, 0u32);
    let ids = d.windows(2).any(|w| w[0] == 0x85 && r.first() == Some(&w[1]));
    let (mut i, mut bit, mut out) = (0, if ids { 8u32 } else { 0 }, None);
    while i < d.len() {
        let tag = d[i] & 0xFC;
        let len = [0, 1, 2, 4][(d[i] & 3) as usize];
        let v = d.get(i + 1..i + 1 + len)?.iter().rev().fold(0u32, |a, &b| a << 8 | b as u32);
        i += 1 + len;
        match tag {
            0x04 => page = v,
            0x14 => lmin = v,
            0x74 => size = v,
            0x94 => count = v,
            0x84 => id = v,
            0x08 if n < list.len() => {
                list[n] = v as u16;
                n += 1;
            }
            0x18 => min = v,
            0x80 if id == 0 || r.first() == Some(&(id as u8)) => {
                if size > 32 || count > 1024 {
                    return None;
                }
                // Dati, non riempimento.
                if page == 0x0C && v & 1 == 0 {
                    let m = out.get_or_insert(0u8);
                    for k in 0..count {
                        let x = bits(r, bit + k * size, size as u8).unwrap_or(0);
                        // Variabile: un bit per usage. Array: il valore dice quale.
                        let at = if v & 2 != 0 { (x != 0).then_some(k) } else { (x != 0).then(|| x.wrapping_sub(lmin)) };
                        let Some(at) = at else { continue };
                        let u = if n > 0 { list[(at as usize).min(n - 1)] as u32 } else { min.wrapping_add(at) };
                        if let Some(b) = MEDIA.iter().position(|e| e.0 as u32 == u) {
                            *m |= 1 << b;
                        }
                    }
                }
                bit += size * count;
            }
            _ => {}
        }
        // Gli usage valgono per un elemento solo.
        if matches!(tag, 0x80 | 0x90 | 0xB0 | 0xA0 | 0xC0) {
            (n, min) = (0, 0);
        }
    }
    out
}

/// Nella configurazione `c`, un'interfaccia HID che non sia tra quelle in `skip` e abbia un endpoint
/// interrupt IN: (interfaccia, endpoint, pacchetto max, bInterval, byte del report descriptor).
pub fn extra_if(c: &[u8], skip: &[u8]) -> Option<(u8, u8, u32, u8, u16)> {
    let (mut i, mut cur) = (0, None);
    while i + 2 <= c.len() {
        let len = c[i] as usize;
        let x = c.get(i..i + len).filter(|_| len >= 2)?;
        match (x[1], cur) {
            (4, _) if len >= 9 => cur = (x[5] == 3 && !skip.contains(&x[2])).then_some((x[2], 0u16)),
            (0x21, Some((intf, _))) if len >= 9 && x[6] == 0x22 => cur = Some((intf, u16::from_le_bytes([x[7], x[8]]))),
            (5, Some((intf, n))) if len >= 7 && n > 0 && x[2] & 0x80 != 0 && x[3] & 3 == 3 => {
                return Some((intf, x[2], (u16::from_le_bytes([x[4], x[5]]) & 0x7FF).clamp(1, 64) as u32, x[6], n));
            }
            _ => {}
        }
        i += len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ricevitore senza fili: tastiera a un bit per tasto (ID 1), mouse a 16 bit con rotella (ID 2),
    /// tasti multimediali (ID 3). Lo stesso di `x86/scripts/usb-tocco-finto.py tasti`.
    #[test]
    fn una_leva_non_e_un_mouse() {
        // Controller di gioco: 8 pulsanti, X e Y in posizione. Con gli spostamenti sarebbe un mouse.
        let desc = |how| [5, 1, 9, 5, 0xA1, 1, 5, 9, 0x19, 1, 0x29, 8, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 5, 1, 9, 0x30, 9, 0x31, 0x25, 0x7F, 0x75, 8, 0x95, 2, 0x81, how, 0xC0];
        assert_eq!(layouts(&desc(2)).unwrap(), (None, None));
        assert!(layouts(&desc(6)).unwrap().1.is_some());
    }

    const COMBO: &[u8] = &[
        0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2,
        0x19, 0, 0x29, 0x77, 0x95, 0x78, 0x81, 2, 0xC0, //
        0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 2, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 5, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 5, 0x81, 2,
        0x95, 3, 0x81, 1, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x16, 1, 0x80, 0x26, 0xFF, 0x7F, 0x75, 16, 0x95, 2, 0x81, 6,
        0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 6, 0xC0, 0xC0, //
        0x05, 12, 0x09, 1, 0xA1, 1, 0x85, 3, 0x15, 0, 0x26, 0xFF, 3, 0x19, 0, 0x2A, 0xFF, 3, 0x75, 16, 0x95, 1, 0x81, 0, 0xC0,
    ];

    #[test]
    fn tastiera_e_mouse_senza_protocollo_boot() {
        // Maiuscolo sinistro + A (4) + freccia su (0x52), un bit per tasto.
        let mut r = [0u8; 17];
        (r[0], r[1]) = (1, 2);
        for u in [4usize, 0x52] {
            r[2 + u / 8] |= 1 << (u % 8);
        }
        assert_eq!(boot_keys(COMBO, &r), Some([2, 0, 4, 0x52, 0, 0, 0, 0]));
        // Otto tasti: i primi sei, senza uscire dai bordi.
        r[2..].fill(0);
        r[3] = 0xFF;
        assert_eq!(boot_keys(COMBO, &r), Some([2, 0, 8, 9, 10, 11, 12, 13]));
        // Gli altri report non sono di tastiera, e un report corto non fa danni.
        assert_eq!((boot_keys(COMBO, &[2, 0, 0, 0, 0, 0, 0]), boot_keys(COMBO, &[3, 0xE9, 0])), (None, None));
        assert_eq!(boot_keys(COMBO, &[1]), None);
        // La tastiera boot letta col suo descrittore torna uguale, anche con troppi tasti insieme.
        assert_eq!(boot_keys(&KBD, &[1, 0, 5, 6, 0, 0, 0, 0]), Some([1, 0, 5, 6, 0, 0, 0, 0]));
        assert_eq!(boot_keys(&KBD, &[0, 0, 1, 1, 1, 1, 1, 1]).unwrap()[2], 1);
        // Mouse: 300 passi a destra, 5 in su, rotella giù.
        let m = layouts(COMBO).unwrap().1.unwrap();
        let mut e = mouse(&m, &[2, 1, 0x2C, 1, 0xFB, 0xFF, 0xFF]).unwrap();
        let mut v = std::vec::Vec::new();
        while let Some(p) = boot_mouse(&mut e, v.is_empty()) {
            v.push(p);
        }
        assert_eq!(v, [[1, 127, 0xFB, 0xFF], [1, 127, 0, 0], [1, 46, 0, 0]]);
        // Fermo, ma con un pulsante cambiato: un pacchetto lo stesso.
        assert_eq!(boot_mouse(&mut MouseEv { dx: 0, dy: 0, wheel: 0, buttons: 0 }, true), Some([0; 4]));
        assert_eq!(media(COMBO, &[3, 0xE9, 0]).map(|m| m.count_ones()), Some(1));
    }

    // Report descriptor della tastiera boot (HID 1.11, B.1) e di un mouse con rotella
    // (pulsanti 3 bit + 5 di padding, X/Y/rotella da 8 bit in un campo).
    const KBD: [u8; 63] = [
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
        0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01,
        0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x15, 0x00,
        0x25, 0x65, 0x75, 0x08, 0x95, 0x06, 0x81, 0x00, 0xC0,
    ];
    const MOUSE: [u8; 52] = [
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00,
        0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30,
        0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x03, 0x81, 0x06, 0xC0, 0xC0,
    ];

    #[test]
    fn disposizione_dal_descrittore() {
        assert_eq!(layout(&KBD), Ok(Layout::Keyboard(BOOT_KBD)));
        let Ok(Layout::Mouse(m)) = layout(&MOUSE) else { panic!() };
        assert_eq!((m.buttons_bit, m.buttons, m.x_bit, m.y_bit, m.size, m.wheel_bit), (0, 3, 8, 16, 8, Some(24)));
        // Descrittore guasto: errore, non una disposizione inventata.
        assert!(layout(&KBD[..11]).is_err()); // taglio a metà di un item
        // Solo pulsanti, niente assi: "altro".
        assert_eq!(layout(&MOUSE[..26]), Ok(Layout::Other));
    }

    #[test]
    fn report_id_sposta_i_bit() {
        // Mouse con Report ID 2: pulsanti dal bit 8, X dal bit 16.
        let mut d = [0x85u8, 0x02].to_vec();
        d.extend_from_slice(&MOUSE);
        let Ok(Layout::Mouse(m)) = layout(&d) else { panic!() };
        assert_eq!((m.report_id, m.buttons_bit, m.x_bit), (2, 8, 16));
        assert_eq!(mouse(&m, &[2, 1, 0xFE, 3, 0]), Some(MouseEv { dx: -2, dy: 3, wheel: 0, buttons: 1 }));
        assert_eq!(mouse(&m, &[1, 1, 0xFE, 3, 0]), None); // report di un altro ID
    }

    #[test]
    fn tasti_premuti_e_rilasciati() {
        let mut k = Keys::new();
        let mut out = [KeyEv { usage: 0, down: false }; 40];
        // Maiuscolo sinistro + 'a' nello stesso report.
        let n = k.update(&BOOT_KBD, &[0x02, 0, 0x04, 0, 0, 0, 0, 0], &mut out);
        assert_eq!(&out[..n], &[KeyEv { usage: 0xE1, down: true }, KeyEv { usage: 0x04, down: true }]);
        // 'a' tenuto, arriva 'b'.
        let n = k.update(&BOOT_KBD, &[0x02, 0, 0x04, 0x05, 0, 0, 0, 0], &mut out);
        assert_eq!(&out[..n], &[KeyEv { usage: 0x05, down: true }]);
        // Tutto rilasciato: prima i tasti, poi il modificatore.
        let n = k.update(&BOOT_KBD, &[0; 8], &mut out);
        assert_eq!(n, 3);
        assert_eq!(out[2], KeyEv { usage: 0xE1, down: false });
        // ErrorRollOver: ignorato, lo stato non cambia.
        assert_eq!(k.update(&BOOT_KBD, &[0, 0, 1, 1, 1, 1, 1, 1], &mut out), 0);
        // Report troppo corto: ignorato.
        assert_eq!(k.update(&BOOT_KBD, &[0, 0, 4], &mut out), 0);
    }

    #[test]
    fn set1_con_prefisso_e0() {
        let mut b = [0u8; 2];
        assert_eq!(set1_bytes(KeyEv { usage: 0x04, down: true }, &mut b), 1);
        assert_eq!(b[0], 0x1E);
        assert_eq!(set1_bytes(KeyEv { usage: 0x04, down: false }, &mut b), 1);
        assert_eq!(b[0], 0x9E);
        assert_eq!(set1_bytes(KeyEv { usage: 0x52, down: true }, &mut b), 2); // freccia su
        assert_eq!(b, [0xE0, 0x48]);
        assert_eq!(set1_bytes(KeyEv { usage: 0xE3, down: false }, &mut b), 2); // Win sinistro
        assert_eq!(b, [0xE0, 0xDB]);
        assert_eq!(set1_bytes(KeyEv { usage: 0x48, down: true }, &mut b), 0); // Pausa: niente
    }

    #[test]
    fn report_di_feature() {
        // Un campo feature con ID 3 dopo il mouse.
        let mut d = MOUSE[..MOUSE.len() - 1].to_vec();
        d.extend_from_slice(&[0x85, 0x03, 0x75, 0x08, 0x95, 0x01, 0xB1, 0x02, 0xC0]);
        let mut ids = [0u8; 4];
        assert_eq!(feature_reports(&d, &mut ids), 1);
        assert_eq!(ids[0], 3);
        assert_eq!(feature_reports(&MOUSE, &mut ids), 0);
    }

    #[test]
    fn tasti_multimediali() {
        // Array a 16 bit con report id 3 (la forma più comune).
        let a = [0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x03, 0x19, 0x00, 0x2A, 0xFF, 0x03, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xC0];
        assert_eq!(media(&a, &[3, 0xCD, 0]), Some(1));
        assert_eq!(media(&a, &[3, 0xEA, 0]), Some(1 << 6));
        assert_eq!(media(&a, &[3, 0, 0]), Some(0));
        assert_eq!(media(&a, &[2, 0xCD, 0]), None);
        // Bitmap senza report id: muto, volume su, giù, poi 5 bit di riempimento.
        let b = [0x05, 0x0C, 0xA1, 0x01, 0x15, 0, 0x25, 1, 0x09, 0xE2, 0x09, 0xE9, 0x09, 0xEA, 0x75, 1, 0x95, 3, 0x81, 0x02, 0x95, 5, 0x81, 0x01, 0xC0];
        assert_eq!(media(&b, &[0b010]), Some(1 << 5));
        assert_eq!(media(&b, &[0b101]), Some(1 << 4 | 1 << 6));
        // Configurazione: tastiera boot (0), poi un'interfaccia HID qualunque (1).
        let c = [
            9, 4, 0, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0, 7, 5, 0x81, 3, 8, 0, 10,
            9, 4, 1, 0, 1, 3, 0, 0, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 101, 0, 7, 5, 0x82, 3, 16, 0, 10,
        ];
        assert_eq!(extra_if(&c, &[0]), Some((1, 0x82, 16, 10, 101)));
        assert_eq!(extra_if(&c, &[0, 1]), None);
    }
}
