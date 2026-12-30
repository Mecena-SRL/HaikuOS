//! Ingressi HID: dal descrittore e dai rapporti di un dispositivo qualunque (tastiere anche a mappe di bit, tasti
//! multimediali, mouse, gamepad) a ciò che il sistema sa usare. Un gamepad che `haiku-gamepad` non sa leggere fa da tastiera: leva e croce sono le
//! frecce, i pulsanti Invio, Esc, Spazio, Tab, Pagina su e giù.
use alloc::vec::Vec;

use haiku_hid::{walk, Field};
use haiku_usb::hid::bits;

/// Cosa fa la persona.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// Rapporto boot USB: modificatori, 0, sei tasti.
    Keys([u8; 8]),
    /// Rapporto boot USB: pulsanti, x, y, rotella.
    Mouse([u8; 8]),
    /// Tasto multimediale (usage della pagina 0x0C), giù o su.
    Media(u16, bool),
}

struct Item {
    f: Field,
    usages: Vec<(u32, u32)>,
    app: u32,
    relative: bool,
}

impl Item {
    /// L'usage numero `i`: chi ne dichiara meno dei valori ripete l'ultimo.
    fn usage(&self, mut i: u32) -> u32 {
        for &(a, b) in &self.usages {
            if i <= b - a {
                return a + i;
            }
            i -= b - a + 1;
        }
        self.usages.last().map_or(0, |u| u.1)
    }

    fn value(&self, r: &[u8], i: u32) -> Option<i32> {
        let v = bits(r, self.f.bit + i * self.f.size, self.f.size as u8)?;
        let s = 32 - self.f.size;
        Some(if self.f.logical_min < 0 { ((v << s) as i32) >> s } else { v as i32 })
    }
}

/// Un descrittore letto.
pub struct Map {
    items: Vec<Item>,
    /// Tutti i campi di un gamepad, come li vuole `haiku-gamepad`.
    pub fields: Vec<Field>,
}

const KEYS: u32 = 7;
const LEDS: u32 = 8;
const BUTTONS: u32 = 9;
const MEDIA: u32 = 0x0C;
const PADS: [u32; 2] = [0x1_0004, 0x1_0005];

impl Map {
    /// `None` se non si legge o non c'è niente che sappiamo usare.
    pub fn new(desc: &[u8]) -> Option<Map> {
        let mut items = Vec::new();
        walk(desc, |f, u, app, relative| {
            // Un campo da più di 32 bit è roba del produttore.
            if !f.constant && !f.feature && matches!(f.size, 1..=32) && f.count <= 512 && !u.is_empty() && items.len() < 256 {
                items.push(Item { f, usages: u.to_vec(), app, relative });
            }
            Ok(())
        })
        .ok()?;
        let mut m = Map { items, fields: Vec::new() };
        if m.pad() {
            m.fields.resize(256, Field::default());
            let n = haiku_hid::parse(desc, &mut m.fields).unwrap_or(0);
            m.fields.truncate(n);
        }
        (m.keyboard() || m.mouse() || m.pad() || m.has(MEDIA)).then_some(m)
    }

    fn has(&self, page: u32) -> bool {
        self.items.iter().any(|i| i.f.input && i.usages.iter().any(|u| u.0 >> 16 == page))
    }

    pub fn keyboard(&self) -> bool {
        self.has(KEYS)
    }

    pub fn mouse(&self) -> bool {
        self.items.iter().any(|i| i.f.input && i.relative && i.usages.iter().any(|u| u.0 == 0x1_0030))
    }

    pub fn pad(&self) -> bool {
        self.items.iter().any(|i| i.f.input && PADS.contains(&i.app))
    }

    /// I rapporti hanno un numero.
    pub fn numbered(&self) -> bool {
        self.items.iter().any(|i| i.f.report_id != 0)
    }

    /// Il rapporto che accende le luci (bit: Bloc Num, Maiusc, Scorr): numero e byte.
    pub fn leds(&self, on: u8) -> Option<(u8, Vec<u8>)> {
        let is = |i: &&Item| !i.f.input && i.f.variable && i.f.size == 1 && i.usages.iter().any(|u| u.0 >> 16 == LEDS);
        let id = self.items.iter().find(is)?.f.report_id;
        let mut r = Vec::new();
        for i in self.items.iter().filter(|i| !i.f.input && i.f.report_id == id) {
            let end = (i.f.bit + i.f.size * i.f.count).div_ceil(8) as usize;
            if r.len() < end.min(64) {
                r.resize(end.min(64), 0);
            }
            for k in (0..i.f.count).filter(|_| is(&i)) {
                let (u, at) = (i.usage(k), i.f.bit + k);
                if let (LEDS, n @ 1..=3, Some(b)) = (u >> 16, u & 0xFFFF, r.get_mut(at as usize / 8)) {
                    *b |= (on >> (n - 1) & 1) << (at % 8);
                }
            }
        }
        Some((id, r))
    }
}

/// Un dispositivo in uso: i suoi descrittori e cosa è giù adesso.
#[derive(Default)]
pub struct Inputs {
    pub maps: Vec<Map>,
    /// Tasti giù per rapporto (descrittore, numero): chi ha più rapporti ne manda uno alla volta.
    held: Vec<(usize, u8, Vec<u8>)>,
    media: Vec<(usize, u8, u16)>,
    keys: [u8; 8],
    buttons: u8,
    /// Leva di un gamepad in riposo e il suo scarto, per asse: chi parte storto non deve scrivere da solo.
    stuck: bool,
}

impl Inputs {
    /// Un rapporto senza il suo numero, da `maps[map]`.
    pub fn read(&mut self, map: usize, id: u8, r: &[u8], out: &mut Vec<Input>) {
        let Some(m) = self.maps.get(map) else { return };
        let (mut keys, mut media, mut buttons) = (Vec::new(), Vec::new(), 0u8);
        let (mut dx, mut dy, mut wheel) = (0, 0, 0);
        let (mut has_keys, mut has_media, mut has_mouse) = (false, false, false);
        for i in m.items.iter().filter(|i| i.f.input && i.f.report_id == id) {
            let pad = PADS.contains(&i.app);
            for k in 0..i.f.count {
                // Rapporto più corto del dichiarato: succede; ciò che manca non c'è.
                let Some(v) = i.value(r, k) else { break };
                let (u, v) = if i.f.variable {
                    (i.usage(k), v)
                } else {
                    // Elenco: il valore dice quale usage è giù.
                    let n = v.wrapping_sub(i.f.logical_min);
                    if n < 0 || v > i.f.logical_max && i.f.logical_max > 0 {
                        continue;
                    }
                    (i.usage(n as u32), 1)
                };
                let (page, n) = (u >> 16, (u & 0xFFFF) as u16);
                match page {
                    KEYS => {
                        has_keys = true;
                        // Troppi tasti insieme: il rapporto non dice niente.
                        if n == 1 && v != 0 {
                            return;
                        }
                        if v != 0 && (4..=0xE7).contains(&n) {
                            keys.push(n as u8);
                        }
                    }
                    MEDIA if n == 0x238 => {}
                    MEDIA => {
                        has_media = true;
                        if v != 0 && n != 0 {
                            media.push(n);
                        }
                    }
                    BUTTONS if pad => {
                        has_keys = true;
                        // Invio, Esc, Spazio, Tab, Pagina su e giù, poi indietro e avanti.
                        const TO: [u8; 10] = [0x28, 0x29, 0x2C, 0x2B, 0x4B, 0x4E, 0x4B, 0x4E, 0x29, 0x28];
                        if let (true, Some(&t)) = (v != 0, TO.get(n.wrapping_sub(1) as usize)) {
                            keys.push(t);
                        }
                    }
                    BUTTONS => {
                        has_mouse |= m.mouse();
                        if v != 0 && (1..=8).contains(&n) {
                            buttons |= 1 << (n - 1);
                        }
                    }
                    1 if pad => {
                        has_keys = true;
                        let (lo, hi) = (i.f.logical_min, if i.f.logical_max <= i.f.logical_min { i.f.logical_min.saturating_add(255) } else { i.f.logical_max });
                        let far = |v: i32| {
                            let (v, mid, span) = (v as i64, (lo as i64 + hi as i64) / 2, hi as i64 - lo as i64);
                            // Oltre la metà della corsa.
                            if (v - mid) * 4 > span { 1 } else if (mid - v) * 4 > span { -1 } else { 0 }
                        };
                        match n {
                            0x30 => keys.extend([(1, 0x4F), (-1, 0x50)].iter().find(|x| x.0 == far(v)).map(|x| x.1)),
                            0x31 => keys.extend([(1, 0x51), (-1, 0x52)].iter().find(|x| x.0 == far(v)).map(|x| x.1)),
                            // Croce: otto direzioni in senso orario dall'alto; fuori scala è ferma.
                            0x39 if (lo..=hi).contains(&v) => {
                                let d = (v - lo) * 8 / (hi - lo + 1);
                                keys.extend([(0x52, [7, 0, 1]), (0x4F, [1, 2, 3]), (0x51, [3, 4, 5]), (0x50, [5, 6, 7])].iter().filter(|x| x.1.contains(&d)).map(|x| x.0));
                            }
                            0x90..=0x93 if v != 0 => keys.push([0x52, 0x51, 0x4F, 0x50][n as usize - 0x90]),
                            _ => {}
                        }
                    }
                    1 if i.relative => match n {
                        0x30 => (dx, has_mouse) = (dx + v, true),
                        0x31 => (dy, has_mouse) = (dy + v, true),
                        0x38 => (wheel, has_mouse) = (wheel + v, true),
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        if has_keys && self.pad_ready(map, &keys) {
            self.held.retain(|h| (h.0, h.1) != (map, id));
            self.held.push((map, id, keys));
            let mut k = [0; 8];
            let mut n = 2;
            for &u in self.held.iter().flat_map(|h| &h.2) {
                if u >= 0xE0 {
                    k[0] |= 1 << (u - 0xE0);
                } else if n < 8 && !k[2..].contains(&u) {
                    k[n] = u;
                    n += 1;
                }
            }
            if k != self.keys {
                self.keys = k;
                out.push(Input::Keys(k));
            }
        }
        if has_media {
            let here = |x: &(usize, u8, u16)| (x.0, x.1) == (map, id);
            out.extend(self.media.iter().filter(|x| here(x) && !media.contains(&x.2)).map(|x| Input::Media(x.2, false)));
            out.extend(media.iter().filter(|u| !self.media.contains(&(map, id, **u))).map(|&u| Input::Media(u, true)));
            self.media.retain(|x| !here(x));
            self.media.extend(media.iter().map(|&u| (map, id, u)));
        }
        if has_mouse {
            self.strokes(dx, dy, wheel, buttons, out);
        }
    }

    /// Un gamepad che si presenta con la leva o un pulsante giù aspetta di stare fermo una volta.
    fn pad_ready(&mut self, map: usize, keys: &[u8]) -> bool {
        if !self.maps[map].pad() || self.held.iter().any(|h| h.0 == map) {
            return true;
        }
        self.stuck = !keys.is_empty();
        !self.stuck
    }

    /// Rapporti boot di un mouse: uno spostamento lungo si divide.
    fn strokes(&mut self, mut dx: i32, mut dy: i32, mut w: i32, buttons: u8, out: &mut Vec<Input>) {
        let was = core::mem::replace(&mut self.buttons, buttons);
        if (dx, dy, w) == (0, 0, 0) && was == buttons {
            return;
        }
        for _ in 0..32 {
            let c = |v: &mut i32, m: i32| {
                let x = (*v).clamp(-m, m);
                *v -= x;
                x as i8 as u8
            };
            out.push(Input::Mouse([buttons, c(&mut dx, 127), c(&mut dy, 127), c(&mut w, 7), 0, 0, 0, 0]));
            if (dx, dy, w) == (0, 0, 0) {
                break;
            }
        }
    }

    /// Se ne va: ciò che teneva giù si alza.
    pub fn lift(&mut self, out: &mut Vec<Input>) {
        if self.keys != [0; 8] {
            out.push(Input::Keys([0; 8]));
        }
        if self.buttons != 0 {
            out.push(Input::Mouse([0; 8]));
        }
        out.extend(self.media.drain(..).map(|x| Input::Media(x.2, false)));
        (self.keys, self.buttons) = ([0; 8], 0);
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(i: &mut Inputs, id: u8, r: &[u8]) -> Vec<Input> {
        let mut v = Vec::new();
        i.read(0, id, r, &mut v);
        v
    }

    #[test]
    fn mappa_di_bit_media_e_luci() {
        // Rapporto 1: modificatori e 104 tasti un bit l'uno; 2: elenco multimediale da 16 bit; 1 in uscita: 3 luci.
        let d = [
            0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x19, 0, 0x29, 0x67, 0x95, 104, 0x81, 2, 0x05, 8,
            0x19, 1, 0x29, 3, 0x95, 3, 0x91, 2, 0x95, 5, 0x91, 1, 0xC0, 0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 2, 0x19, 0, 0x2A, 0xFF, 3, 0x15, 0, 0x26, 0xFF, 3, 0x75, 16, 0x95, 1,
            0x81, 0, 0xC0,
        ];
        let m = Map::new(&d).unwrap();
        assert!(m.keyboard() && !m.mouse() && !m.pad());
        assert_eq!(m.leds(0b010), Some((1, vec![2])));
        let mut i = Inputs { maps: vec![m], ..Default::default() };
        // Maiuscolo sinistro, A e F1 (0x3A).
        let mut r = [0; 14];
        (r[0], r[1], r[8]) = (2, 0x10, 4);
        assert_eq!(got(&mut i, 1, &r), [Input::Keys([2, 0, 4, 0x3A, 0, 0, 0, 0])]);
        assert_eq!(got(&mut i, 1, &r), []);
        assert_eq!(got(&mut i, 2, &[0xE9, 0]), [Input::Media(0xE9, true)]);
        assert_eq!(got(&mut i, 2, &[0xCD, 0]), [Input::Media(0xE9, false), Input::Media(0xCD, true)]);
        let mut v = Vec::new();
        i.lift(&mut v);
        assert_eq!(v, [Input::Keys([0; 8]), Input::Media(0xCD, false)]);
    }

    #[test]
    fn gamepad_come_frecce() {
        // Due leve da 8 bit, croce da 4, 12 pulsanti.
        let d = [
            0x05, 1, 0x09, 5, 0xA1, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2, 0x09, 0x39, 0x15, 0, 0x25, 7, 0x75, 4, 0x95, 1, 0x81, 0x42, 0x05, 9,
            0x19, 1, 0x29, 12, 0x25, 1, 0x75, 1, 0x95, 12, 0x81, 2, 0xC0,
        ];
        let mut i = Inputs { maps: vec![Map::new(&d).unwrap()], ..Default::default() };
        // Al primo rapporto è storto: aspetta il riposo.
        assert_eq!(got(&mut i, 0, &[255, 128, 8, 0]), []);
        assert_eq!(got(&mut i, 0, &[128, 127, 8, 0]), []);
        assert_eq!(got(&mut i, 0, &[255, 128, 8, 0]), [Input::Keys([0, 0, 0x4F, 0, 0, 0, 0, 0])]);
        // Croce in basso a sinistra e pulsante 1.
        assert_eq!(got(&mut i, 0, &[128, 128, 0x15, 0]), [Input::Keys([0, 0, 0x51, 0x50, 0x28, 0, 0, 0])]);
    }

    #[test]
    fn descrittori_a_caso() {
        let mut x = 1u32;
        for _ in 0..20_000 {
            let d: Vec<u8> = (0..40)
                .map(|_| {
                    x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (x >> 24) as u8
                })
                .collect();
            if let Some(m) = Map::new(&d) {
                m.leds(7);
                let mut i = Inputs { maps: vec![m], ..Default::default() };
                got(&mut i, 0, &d);
            }
        }
    }
}
