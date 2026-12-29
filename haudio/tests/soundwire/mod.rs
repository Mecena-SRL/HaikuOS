//! Un bus SoundWire finto: collegamenti da accendere, un controller per ognuno, chip Realtek che si presentano, si tarano e
//! suonano solo se ogni cosa è al suo posto. Un comando dura un fotogramma; i due banchi, la pagina dei registri, i byte alti da
//! scrivere prima e i bit che si pestano i piedi sono controllati uno per uno. I fatti vengono da Linux `drivers/soundwire`.
use std::collections::{HashMap, VecDeque};

use haudio::sof::Gen;

/// Un fotogramma in µs.
const FRAME_US: u64 = 21;

/// Il cristallo del computer: fino a che punto cambia la forma di tutto.
#[derive(Clone, Copy, PartialEq)]
pub enum Crystal {
    /// 38,4 MHz: bus a 4,8 MHz, 50 righe e 4 colonne.
    Usual,
    /// 24 MHz: bus a 6 MHz, 125 righe e 2 colonne.
    Fast,
}

impl Crystal {
    /// Righe, colonne, il loro codice.
    fn shape(self) -> (u32, u32, u32) {
        if self == Crystal::Fast { (125, 2, 6 << 3) } else { (50, 4, 1 << 3 | 1) }
    }
}

/// Una cosa che un chip sa fare: porta, verso (vero = ingresso), funzione, orologi, alimentazioni, muto.
struct Role(u8, bool, u32, &'static [u32], &'static [u32], u32);

fn roles(part: u16) -> &'static [Role] {
    match part {
        0x722 => &[Role(1, false, 1, &[1, 0x11], &[0x40], 5), Role(2, true, 1, &[1, 0x11], &[0x12], 0xF), Role(3, false, 4, &[0x31], &[0x23], 6), Role(6, true, 2, &[0x1F], &[0x2A], 0x1E)],
        0x721 => &[Role(1, false, 1, &[1, 0x11], &[0x40], 5), Role(2, true, 1, &[1, 0x11], &[0x12], 0xF), Role(3, false, 4, &[0x31], &[0x41], 6), Role(6, true, 2, &[0x1F], &[0x2A], 0x1E)],
        0x712 => &[Role(1, false, 1, &[1, 0x11], &[0x40], 5), Role(4, true, 1, &[1, 0x11], &[0x12], 0xF), Role(3, false, 4, &[0x31], &[0x23], 6), Role(8, true, 2, &[0x1F, 0x1C], &[0x11], 0x1E)],
        0x713 => &[Role(1, false, 1, &[1, 0x11], &[0x40], 5), Role(4, true, 1, &[1, 0x11], &[0x12], 0xF), Role(8, true, 2, &[0x1F, 0x1C], &[0x11], 0x1E)],
        0x711 => &[Role(3, false, 1, &[1, 0x11], &[0x28], 5), Role(2, true, 1, &[1, 0x11], &[0x29], 0xF)],
        0x1316 => &[Role(1, false, 4, &[], &[0x31, 0x32, 0x33], 3)],
        0x1318 => &[Role(1, false, 4, &[0x21], &[0x31], 3)],
        _ => &[],
    }
}

/// Un elemento e un comando di un indirizzo SDCA.
fn parts(at: u32) -> (u32, u32, u32) {
    (at >> 22 & 7, at >> 7 & 0x3F | at >> 15 & 0x40, at >> 3 & 0xF | at >> 15 & 0x30)
}

fn ctl(f: u32, e: u32, c: u32, ch: u32) -> u32 {
    1 << 30 | f << 22 | (e & 0x40) << 15 | (e & 0x3F) << 7 | (c & 0x30) << 15 | (c & 15) << 3 | ch
}

/// Ciò che passa da una porta: bit, intervallo, primo posto, colonne.
type Slot = (u32, u32, u32, u32);

#[derive(Clone)]
pub struct Chip {
    pub link: usize,
    pub id: [u8; 6],
    /// Quanto ci mette a presentarsi dopo il reset (µs).
    pub slow: u64,
    /// Versione, come sta nel registro del produttore.
    pub version: u16,
    /// Che cosa c'è nella presa.
    pub jack: u8,
    pub n: u8,
    from: u64,
    won: bool,
    bank: u32,
    pub bytes: HashMap<u32, u8>,
    pub words: HashMap<u32, u16>,
    /// Byte alto in attesa del basso; valore letto a metà.
    high: Option<(u32, u8)>,
    half: Option<(u32, u8)>,
    /// La taratura non finisce mai.
    pub stuck: bool,
    /// Quando finisce una taratura, per registro.
    busy: HashMap<u32, u64>,
    /// Ciò che ha suonato: dagli altoparlanti, dalle cuffie.
    pub heard: [Vec<[i32; 2]>; 2],
    /// Ogni registro scritto dopo l'ultimo reset, in ordine.
    pub log: Vec<(u32, u32)>,
}

impl Chip {
    pub fn new(link: usize, part: u16, unique: u8, version: u16) -> Chip {
        let p = part.to_be_bytes();
        Chip { link, id: [0x30 | unique, 2, 0x5D, p[0], p[1], 1], slow: 3000, version, jack: 0, n: 0, from: u64::MAX, won: false, bank: 0, bytes: HashMap::new(), words: HashMap::new(), high: None, half: None, stuck: false, busy: HashMap::new(), heard: Default::default(), log: vec![] }
    }
    fn part(&self) -> u16 {
        u16::from_be_bytes([self.id[3], self.id[4]])
    }
    pub fn b(&self, at: u32) -> u8 {
        *self.bytes.get(&at).unwrap_or(&0)
    }
    /// Perde il passo: torna senza numero, tutto da rifare.
    pub fn lose(&mut self) {
        self.reset(0);
        self.from = 0;
    }
    /// Qualcosa è ancora acceso.
    pub fn speaks(&self) -> bool {
        roles(self.part()).iter().any(|r| self.slot(r.0, self.bank).is_some() || r.4.iter().any(|p| self.b(ctl(r.2, *p, 1, 0)) != 3) || self.b(ctl(r.2, r.5, 1, 1)) != 1)
    }
    fn reset(&mut self, now: u64) {
        let old = self.clone();
        let new = Chip::new(old.link, old.part(), old.id[0] & 15, old.version);
        *self = Chip { from: now + old.slow, id: old.id, heard: old.heard, slow: old.slow, jack: old.jack, stuck: old.stuck, ..new };
        // Tutto muto e spento.
        for Role(_, _, f, _, power, mute) in roles(self.part()) {
            power.iter().for_each(|p| _ = self.bytes.insert(ctl(*f, *p, 1, 0), 3));
            (1..3).for_each(|ch| _ = self.bytes.insert(ctl(*f, *mute, 1, ch), 1));
            // Volumi a caso.
            (1..3).for_each(|ch| _ = self.words.insert(ctl(*f, *mute, 2, ch), 0xE000));
        }
        // Errori di quando il bus non aveva ancora un passo.
        self.bytes.insert(0x40, 7);
        self.words.insert(0x0200_0000, self.version);
    }
    fn place(&self, reg: u16) -> u32 {
        if reg < 0x8000 { reg as u32 } else { (self.b(0x48) as u32) << 23 | (self.b(0x49) as u32) << 15 | (reg & 0x7FFF) as u32 }
    }
    /// Registri da 16 bit: quelli del produttore, i volumi e i guadagni.
    fn wide(at: u32) -> bool {
        let (_, e, c) = parts(at);
        (0x10_0000..1 << 30).contains(&at) || at >> 30 == 1 && (c == 2 && e != 0x49 || c == 0xB)
    }
    fn write(&mut self, now: u64, reg: u16, v: u8) {
        let at = self.place(reg);
        if at == 0x40 {
            self.bytes.insert(at, self.b(at) & !v);
            return;
        }
        let of = |r: &&Role| at >> 30 == 1 && parts(at) == (r.2, parts(at).1, 1);
        if self.part() == 0x722 && v == 0 {
            let up = |c: &Chip, r: &Role| r.4.iter().all(|p| c.busy.get(&ctl(r.2, *p, 0x10, 0)).is_some_and(|t| now >= *t));
            if roles(0x722).iter().filter(of).any(|r| r.4.contains(&parts(at).1)) {
                self.busy.insert(ctl(parts(at).0, parts(at).1, 0x10, 0), now + 3000);
            }
            for r in roles(0x722).iter().filter(of).filter(|r| parts(at).1 == r.5) {
                assert!(up(self, r), "si toglie il muto quando la corrente è salita");
            }
        }
        if !Chip::wide(at) {
            if !matches!(at, 0x48 | 0x49 | 0x100..0x1000) {
                self.log.push((at, v as u32));
            }
            self.bytes.insert(at, v);
            return;
        }
        if at >> 13 & 1 == 1 {
            self.high = Some((at & !(1 << 13), v));
            return;
        }
        let high = self.high.take().filter(|h| h.0 == at).unwrap_or_else(|| panic!("{at:x}: il byte alto va prima")).1;
        let v = u16::from_be_bytes([high, v]);
        self.log.push((at, v as u32));
        self.words.insert(at, v);
        match (self.part(), at, v) {
            (0x711..0x714, 0x580_0000, _) if v >> 15 == 1 => _ = self.busy.insert(at, now + 15_000),
            (0x722, 0x580_0003, 0x8D) => _ = self.busy.insert(at, now + 25_000),
            (0x721, 0x581_0100, _) if v >> 15 == 1 => _ = self.busy.insert(at, now + 25_000),
            (0x721, 0xB0_0001, 0) => _ = self.busy.insert(0x581_003A, now + 40_000),
            (0x711, 0x5F0_0001, _) if v >> 4 & 1 == 1 => _ = self.busy.insert(0x320C, now + 30_000),
            _ => {}
        }
    }
    fn read(&mut self, now: u64, reg: u16) -> u8 {
        let at = self.place(reg);
        let busy = |at: u32| self.busy.get(&at).map(|t| now < *t || self.stuck && at >> 30 == 0);
        if !Chip::wide(at) {
            return match at {
                0x4060_0490 => self.jack,
                0x320C => ((busy(0x320C) == Some(false)) as u8) << 6,
                // L'alimentazione vera sale dopo un po'.
                _ if at >> 30 == 1 && parts(at).2 == 0x10 && self.part() == 0x722 && roles(0x722).iter().any(|r| r.4.contains(&parts(at).1)) => {
                    if busy(at) == Some(true) { 3 } else { self.b(at & !(1 << 19) | 1 << 3) }
                }
                _ => self.b(at),
            };
        }
        if at >> 13 & 1 == 1 {
            return self.half.take().filter(|h| h.0 == at & !(1 << 13)).unwrap_or_else(|| panic!("{at:x}: il byte basso si legge prima")).1;
        }
        // Dove nessuno ha scritto c'è già qualcosa.
        let w = *self.words.get(&at).unwrap_or(&0xFFFF);
        let v = match (self.part(), at) {
            (0x711..0x714, 0x580_0000) if busy(at) == Some(false) => w & 0x7FFF,
            (0x722, 0x580_0003) if busy(at) == Some(false) => w & !0x40,
            (0x721, 0x581_0100) if busy(at) == Some(false) => w & 0x7FFF,
            // Le due misure si muovono finché non ha finito.
            (0x721, 0x581_003A | 0x581_003B) => match busy(0x581_003A) {
                Some(true) => (now / 1000) as u16,
                Some(false) => 0x1234,
                None => 0,
            },
            _ => w,
        };
        self.half = Some((at, (v >> 8) as u8));
        v as u8
    }
    /// Come questa porta sta sul bus, se è accesa nel banco `bank`.
    fn slot(&self, dp: u8, bank: u32) -> Option<Slot> {
        let p = 0x100 * dp as u32;
        let r = |i: u32| self.b(p + 0x20 + 0x10 * bank + i) as u32;
        (r(0) == 3).then(|| (self.b(p + 3) as u32 + 1, (r(2) | r(3) << 8) + 1, r(4) | r(5) << 8, r(6)))
    }
    /// La porta `dp` è accesa, tarata, e niente la tiene muta.
    fn alive(&self, r: &Role) -> bool {
        let on = |f: u32, e: u32, c: u32, ch: u32, v: u8| self.b(ctl(f, e, c, ch)) == v;
        let presa = r.2 != 1 || self.jack != 0 && self.b(0x4060_0488) == self.jack;
        // Volume a 0 dB nei due canali, e 20 dB in più al microfono delle cuffie.
        let level = self.part() >> 8 == 0x13 || (1..3).all(|ch| self.words.get(&ctl(r.2, r.5, 2, ch)) == Some(&0) && (!r.1 || r.2 != 1 || self.words.get(&ctl(1, 0x44, 0xB, ch)) == Some(&0x1400)));
        assert_eq!(self.b(0x40), 0, "errori vecchi mai tolti");
        presa && level && r.3.iter().all(|c| on(r.2, *c, 0x10, 0, 9)) && r.4.iter().all(|p| on(r.2, *p, 1, 0, 0)) && (1..3).all(|ch| on(r.2, r.5, 1, ch, 0))
    }
}

#[derive(Default)]
struct Link {
    /// Quando ha avuto corrente.
    lit: Option<u64>,
    regs: HashMap<usize, u32>,
    /// Comandi in fila, quando finisce quello in corso, risposte.
    queue: VecDeque<u32>,
    until: u64,
    answers: VecDeque<u32>,
    bank: u32,
    armed: bool,
    /// Registri appena scritti che aspettano il segnale comune; se sono validi.
    wait: bool,
    started: bool,
    /// Gli interruttori dei due fili uno dopo l'altro, e quando l'ultimo.
    pads: (Vec<u32>, u64),
}

pub struct Wire {
    gen: Gen,
    pub now: u64,
    links: [Link; 4],
    shim: HashMap<usize, u32>,
    pub chips: Vec<Chip>,
    /// Il registro dei tempi comuni, e quello che accende i collegamenti (da ACE2 sono nel controller HDA).
    sync: u32,
    power: u32,
    /// Il controller non risponde più ai comandi.
    pub jam: bool,
    pub crystal: Crystal,
    /// Il computer è un Dell.
    pub dell: bool,
    pub turns: u32,
}

impl Wire {
    pub fn new(gen: Gen) -> Wire {
        Wire { gen, now: 0, links: Default::default(), shim: HashMap::new(), chips: vec![], sync: 0, power: 0, jam: false, crystal: Crystal::Usual, dell: false, turns: 0 }
    }
    fn new_kind(&self) -> bool {
        self.gen >= Gen::Ace2
    }
    pub fn off(&mut self) {
        let chips = std::mem::take(&mut self.chips);
        let (now, jam, crystal) = (self.now, self.jam, self.crystal);
        *self = Wire { now, jam, crystal, chips, ..Wire::new(self.gen) };
        self.chips.iter_mut().for_each(|c| (c.n, c.from) = (0, u64::MAX));
    }
    /// Di chi è un registro: i registri di contorno, o un controller (collegamento e posto).
    fn whose(&self, at: usize) -> Option<(Option<usize>, usize)> {
        match self.gen {
            Gen::Ace2 | Gen::Ace3 => (0x3_0000..0x5_0000).contains(&at).then(|| {
                let (i, r) = ((at - 0x3_0000) / 0x8000, (at - 0x3_0000) % 0x8000);
                if (0x100..0x6000).contains(&r) { (Some(i), r - 0x100) } else { (None, at) }
            }),
            _ => {
                let shim = if self.gen == Gen::Ace1 { [0x3_8000, 0x2_4000] } else { [0x2_C000, 0x2_C800] };
                if shim.iter().any(|s| (*s..*s + 0x800).contains(&at)) {
                    return Some((None, at));
                }
                (0x3_0000..0x7_0000).contains(&at).then(|| (Some((at - 0x3_0000) / 0x1_0000), at % 0x1_0000))
            }
        }
    }
    /// Il segnale comune: parte tutto ciò che era armato.
    fn go(&mut self) {
        for k in 0..4 {
            if std::mem::take(&mut self.links[k].armed) && std::mem::take(&mut self.links[k].wait) {
                self.apply(k);
            }
        }
    }
    fn set_sync(&mut self, v: u32, bits: [u32; 2]) {
        let [arm, go] = bits;
        self.sync = v;
        for k in 0..4 {
            self.links[k].armed |= v >> (arm + k as u32) & 1 == 1;
        }
        if v >> go & 1 == 1 {
            self.sync &= !(1 << go | 0xF << arm);
            self.go_marked();
            self.go();
        }
    }
    /// I cambi di banco armati avvengono adesso, tutti insieme.
    fn go_marked(&mut self) {
        for k in 0..4 {
            if !self.links[k].armed {
                continue;
            }
            self.drain(k, u64::MAX);
            if let Some(c) = self.links[k].queue.pop_front() {
                assert_eq!(c >> 31, 1);
                let r = self.obey(k, c & !(1 << 31), true);
                self.links[k].answers.push_back(r);
                self.links[k].until = self.now + FRAME_US;
            }
        }
        self.audit();
    }
    fn get_sync(&self, cpu: u32) -> u32 {
        let lit = self.links.iter().any(|l| l.lit.is_some_and(|t| self.now > t));
        self.sync & !((lit as u32) << cpu)
    }
    fn light(&mut self, v: u32, first: u32) {
        self.power = v;
        for k in 0..4 {
            let on = v >> (first + k as u32) & 1 == 1;
            let l = &mut self.links[k];
            l.lit = if on { l.lit.or(Some(self.now + 40)) } else { None };
        }
    }
    fn lit(&self, first: u32) -> u32 {
        (0..4).filter(|k| self.links[*k].lit.is_some_and(|t| self.now > t)).fold(0, |m, k| m | 1 << (first + k as u32))
    }

    /// Un registro del controller HDA nel blocco di SoundWire (da ACE2).
    pub fn ml_read(&self, r: usize) -> u32 {
        match r {
            4 => self.power | self.lit(23),
            0x1C => self.get_sync(20),
            _ => 0,
        }
    }
    pub fn ml_write(&mut self, r: usize, v: u32) {
        match r {
            4 => self.light(v & 0x7F_FFFF, 16),
            0x1C => self.set_sync(v, [24, 23]),
            _ => {}
        }
    }

    pub fn read(&mut self, at: usize) -> Option<u32> {
        let (k, r) = self.whose(at)?;
        self.run();
        let Some(k) = k else {
            return Some(match (self.new_kind(), at) {
                (false, 0x2_C000 | 0x3_8000) => 4 | ((self.gen == Gen::Ace1) as u32) << 8,
                (false, 0x2_C004 | 0x3_8004) => self.power | self.lit(8),
                (false, 0x2_C00C | 0x3_800C) => self.get_sync(15),
                // Sette porte nei due versi.
                (false, _) if at < 0x2_C800 && at >= 0x2_C020 && (at - 0x2_C020).is_multiple_of(0x60) => 7 << 8,
                (false, _) if at >= 0x3_8020 && (at - 0x3_8020).is_multiple_of(0x60) => 7 << 8,
                // Qui due nei due versi, poi tre che entrano e tre che escono.
                (true, _) if (at - 0x3_0000) % 0x8000 == 0x10 => 2 << 8 | 3 << 4 | 3,
                _ => *self.shim.get(&at).unwrap_or(&0),
            });
        };
        assert!(self.links[k].lit.is_some_and(|t| self.now > t), "controller {k} letto da spento");
        let more = if self.new_kind() { 0x4000 } else { 0 };
        let now = self.now;
        Some(match r {
            0x50 => self.chips.iter().filter(|c| c.link == k && c.from <= now).fold(0, |m, c| m | 1 << (2 * c.n as u32)),
            0x7C => if self.jam { 0 } else { self.links[k].answers.len() as u32 },
            _ if (more + 0x80..more + 0xA0).contains(&r) => self.links[k].answers.pop_front().expect("risposta letta due volte"),
            _ => *self.links[k].regs.get(&r).unwrap_or(&if r == 0 { 1 << 6 } else { 0 }),
        })
    }

    pub fn write(&mut self, at: usize, size: u8, v: u32) -> bool {
        let Some((k, r)) = self.whose(at) else { return false };
        self.run();
        let Some(k) = k else {
            let old = !self.new_kind();
            match at {
                0x2_C004 | 0x3_8004 if old => self.light(v & !(0xF << 8), 0),
                0x2_C00C | 0x3_800C if old => self.set_sync(v, [16, 24]),
                _ => {
                    let base = if self.gen == Gen::Ace1 { 0x3_8000 } else { 0x2_C000 };
                    let small = if old { (base + 0x20..base + 0x200).contains(&at) } else { (at - 0x3_0000) % 0x8000 < 0x100 || (at - 0x3_0000) % 0x8000 == 0x600E };
                    assert_eq!(size, if small { 2 } else { 4 }, "{at:x}: misura del registro");
                    if old && small && at >= base + 0x6C && (at - base - 0x6C).is_multiple_of(0x60) {
                        let l = &mut self.links[(at - base - 0x6C) / 0x60];
                        assert!(self.now >= l.pads.1 + 8, "i due fili: con calma");
                        l.pads.0.push(v);
                        l.pads.1 = self.now;
                    }
                    self.shim.insert(at, v);
                }
            }
            return true;
        };
        assert!(size == 4 && self.links[k].lit.is_some_and(|t| self.now > t), "controller {k} scritto da spento");
        let more = if self.new_kind() { 0x4000 } else { 0 };
        if (more + 0x80..more + 0xA0).contains(&r) {
            let l = &mut self.links[k];
            assert!(l.started, "comando prima dell'avvio");
            assert_eq!(l.regs.get(&(more + 4)).unwrap_or(&0) & 3, 2, "comandi non accettati");
            assert_eq!(r - more - 0x80, 4 * (l.queue.len() % 8), "fila dei comandi");
            assert!(l.queue.len() < 8 && l.answers.is_empty(), "fila piena");
            if l.queue.is_empty() {
                l.until = self.now + FRAME_US;
            }
            l.queue.push_back(v);
            return true;
        }
        self.links[k].regs.insert(r, v);
        match r {
            0x18 if v & 1 == 1 => {
                if self.links[k].armed { self.links[k].wait = true } else { self.apply(k) }
            }
            // La coda si svuota subito.
            4 => {
                self.links[k].regs.insert(4, v & !(1 << 7));
                if v >> 7 & 1 == 1 {
                    self.links[k].queue.clear();
                    self.links[k].answers.clear();
                }
            }
            _ => {}
        }
        true
    }

    /// I registri del controller diventano validi.
    fn apply(&mut self, k: usize) {
        let more = if self.new_kind() { 0x4000 } else { 0 };
        let now = self.now;
        let pads = self.new_kind() || self.links[k].pads.0 == [0x20, 0x60, 0x68, 0x78, 0x68, 0x60, 0x61, 0x41];
        let base = if self.gen == Gen::Ace1 { 0x3_8000 } else { 0x2_C000 };
        let act = if self.new_kind() { (0x3_600E + 0x8000 * k, 0x3B) } else { (base + 0x6E + 0x60 * k, 0xB) };
        let act = self.shim.get(&act.0).is_some_and(|v| *v == act.1);
        // Da dove viene l'orologio, dove si può scegliere, e il punto comune a 4 kHz.
        let source = match self.gen {
            Gen::Cavs25 => None,
            Gen::Ace1 => Some(self.power >> 27 & 7),
            _ => Some(self.shim.get(&(0x3_6004 + 0x8000 * k)).unwrap_or(&0) >> 27 & 7),
        };
        let want = match (self.crystal, source) {
            (Crystal::Usual, s) => (s.map(|_| 0), 38_400),
            (Crystal::Fast, None) => (None, 24_000),
            (Crystal::Fast, _) => (Some(2), 96_000),
        };
        let (_, _, code) = self.crystal.shape();
        let period = self.sync & if self.new_kind() { 0xF_FFFF } else { 0x7FFF };
        let l = &mut self.links[k];
        l.regs.insert(0x18, 0);
        let g = |l: &Link, r: usize| *l.regs.get(&r).unwrap_or(&0);
        let ctl = g(l, 4);
        if ctl >> 6 & 1 == 1 {
            // Reset del controller: tutto da capo.
            *l = Link { lit: l.lit, pads: l.pads.clone(), ..Link::default() };
            return;
        }
        if ctl >> 4 & 1 == 1 {
            l.regs.insert(4, ctl & !(1 << 4));
            l.bank = 0;
            assert!(l.started, "reset dei chip prima dell'avvio");
            self.chips.iter_mut().filter(|c| c.link == k).for_each(|c| c.reset(now));
            return;
        }
        assert!(pads && act, "collegamento {k}: segnale non preparato");
        assert_eq!((source, period), (want.0, want.1 / 4 - 1), "orologio e punto comune");
        assert_eq!((g(l, 0x14), g(l, 0x20), g(l, 0x28), g(l, 0x30) & 0xFF, g(l, 0x38) & 0xFF), (code, 12, 12, 3, 3), "forma e orologio");
        assert_eq!((g(l, 0) >> 6 & 1, g(l, more) & 0xAF), (0, 1 << 7), "modo di lavoro");
        l.started = true;
    }

    /// Esegue i comandi in fila che sono già passati sul bus.
    pub fn run(&mut self) {
        (0..4).for_each(|k| self.drain(k, self.now));
    }
    fn drain(&mut self, k: usize, until: u64) {
        while !self.jam && self.links[k].until <= until && self.links[k].queue.front().is_some_and(|c| c >> 31 == 0) {
            let c = self.links[k].queue.pop_front().unwrap();
            let r = self.obey(k, c, false);
            let l = &mut self.links[k];
            l.answers.push_back(r);
            l.until += FRAME_US;
        }
    }
    /// Un comando a uno o più chip, e la risposta: bit 0 fatto, bit 1 rifiutato, dato.
    fn obey(&mut self, k: usize, c: u32, common: bool) -> u32 {
        let (op, n, reg, v, now) = (c >> 28 & 7, (c >> 24 & 15) as u8, (c >> 8) as u16, c as u8, self.now);
        let (_, _, code) = self.crystal.shape();
        let mut to: Vec<&mut Chip> = self.chips.iter_mut().filter(|c| c.link == k && c.from <= now && (c.n == n || n == 15)).collect();
        if op == 2 && n == 0 {
            let i = (reg as usize).checked_sub(0x50).filter(|i| *i < 6).expect("da un chip senza numero si legge solo chi è");
            to.iter_mut().for_each(|c| c.won |= i == 0);
            let best = to.iter().filter(|c| c.won).map(|c| c.id[i]).max();
            to.iter_mut().for_each(|c| c.won &= Some(c.id[i]) == best);
            return best.map_or(0, |b| (b as u32) << 8 | 1);
        }
        if to.is_empty() {
            return 0;
        }
        match op {
            2 => (to[0].read(now, reg) as u32) << 8 | 1,
            3 => {
                for c in to {
                    match reg {
                        0x46 if n == 0 => c.n = if std::mem::take(&mut c.won) { v } else { 0 },
                        0x60 | 0x70 => {
                            assert_eq!((c.bank ^ 1, v as u32, common), ((reg as u32 >> 4) & 1, code, true), "banco, forma e punto comune");
                            c.bank ^= 1;
                        }
                        _ => c.write(now, reg, v),
                    }
                }
                if matches!(reg, 0x60 | 0x70) {
                    assert_eq!(n, 15);
                    self.links[k].bank ^= 1;
                    self.turns += 1;
                }
                1
            }
            _ => panic!("comando {c:x}"),
        }
    }

    /// Come una porta del controller sta sul bus, se è accesa.
    fn slot(&self, k: usize, p: usize) -> Option<Slot> {
        let l = &self.links[k];
        let r = |o: usize| *l.regs.get(&(0x100 + 0x80 * p + 0x18 * l.bank as usize + o)).unwrap_or(&0);
        (r(4) == 3).then(|| ((r(0) >> 8 & 31) + 1, r(8) + 1, r(0xC) & 0xFF | r(0xC) >> 8 << 8, r(0x10)))
    }
    fn input(&self, k: usize, p: usize) -> bool {
        self.links[k].regs.get(&(0x130 + 0x80 * p)).unwrap_or(&0) >> 7 & 1 == 1
    }
    /// Dopo un cambio di banco: nessun bit di due suoni, chi parla e chi ascolta d'accordo.
    fn audit(&self) {
        let (rows, cols, _) = self.crystal.shape();
        for k in 0..4 {
            let mut bus = vec![false; (rows * cols) as usize];
            let on: Vec<_> = (0..16).filter_map(|p| Some((p, self.slot(k, p)?))).collect();
            for (p, (bits, every, first, span)) in &on {
                assert_eq!((*bits, *every), (24, rows * cols), "un campione da 24 bit ogni fotogramma");
                let (start, stop) = (span >> 4 & 15, span & 15);
                assert!(start > 0 && start <= stop && stop < cols, "colonne {start}-{stop}");
                assert_eq!(self.links[k].regs.get(&(0x1100 + 16 * p)), Some(&(1 << 24 | 3 << 8 | *p as u32)), "porta {p} non legata");
                let wide = stop - start + 1;
                for b in *first..first + 2 * bits {
                    assert!(b < wide * rows, "il suono esce dal fotogramma");
                    let at = b / wide * cols + start + b % wide;
                    assert!(!std::mem::replace(&mut bus[at as usize], true), "due suoni sullo stesso bit");
                }
                assert!(self.chips.iter().filter(|c| c.link == k && c.n != 0).any(|c| roles(c.part()).iter().any(|r| r.1 == self.input(k, *p) && c.slot(r.0, c.bank).as_ref() == Some(&on.iter().find(|o| o.0 == *p).unwrap().1))), "porta {p} senza nessuno");
            }
            for c in self.chips.iter().filter(|c| c.link == k && c.n != 0) {
                assert_eq!(c.bank, self.links[k].bank);
                for r in roles(c.part()) {
                    if let Some(s) = c.slot(r.0, c.bank) {
                        assert!(on.iter().any(|(p, o)| *o == s && self.input(k, *p) == r.1), "chip {:x} porta {} da solo", c.part(), r.0);
                    }
                }
            }
        }
    }

    /// Il DSP è legato a questa porta del controller? Prima dei Core Ultra 200 V per numero, poi per flusso.
    fn tied(&self, (k, p): (usize, usize), input: bool, tag: u32) -> bool {
        let dir = (input as u32) << 15 | 1 << 4;
        let gate = (k * 16 + p + if p > 1 { 5 } else { 3 }) as u32;
        let r = |at: usize| *self.shim.get(&at).unwrap_or(&0);
        match self.gen {
            Gen::Ace2 | Gen::Ace3 => r(0x3_0016 + 0x8000 * k + 4 * p) == dir | tag << 8,
            _ => {
                let (shim, alh) = if self.gen == Gen::Ace1 { (0x3_8000, 0x2_4000) } else { (0x2_C000, 0x2_C800) };
                r(shim + 0x22 + 0x60 * k + 2 * p) == dir | gate << 8 && r(alh + 4 * gate as usize) == 1 << 16 | 3
            }
        }
    }

    /// Da ACE2: nessuna porta del controller resta legata a un flusso.
    pub fn loose(&self) -> bool {
        !self.new_kind() || self.shim.iter().all(|(at, v)| !(0x16..0x56).contains(&((at - 0x3_0000) % 0x8000)) || *v == 0)
    }

    /// Un campione che esce dal DSP: lo sente chi è acceso su quella porta.
    pub fn play(&mut self, at: (usize, usize), tag: u32, s: [i32; 2]) {
        let Some(slot) = self.slot(at.0, at.1).filter(|_| self.tied(at, false, tag)) else { return };
        for c in self.chips.iter_mut().filter(|c| c.link == at.0 && c.n != 0) {
            for r in roles(c.part()).iter().filter(|r| !r.1) {
                if c.slot(r.0, c.bank).as_ref() != Some(&slot) || !c.alive(r) {
                    continue;
                }
                assert_eq!([0x4D, 0x62, 0x72].map(|a| c.b(a)), [1 + (self.crystal == Crystal::Fast) as u8, 3, 3], "orologio del chip");
                let s = s.map(|v| v & !0xFF);
                // Gli amplificatori suonano i canali che gli si dice.
                c.heard[(r.2 == 1) as usize].push(match (c.part() >> 8 == 0x13, c.b(ctl(4, 2, 0x10, 0))) {
                    (false, _) => s,
                    (_, 1) => [s[0], s[0]],
                    (_, 5) => [s[1], s[1]],
                    (_, 9) => [s[0] / 2 + s[1] / 2; 2],
                    x => panic!("canali {x:?}"),
                });
            }
        }
    }

    /// Un campione che entra nel DSP: `v` dal chip che parla su quella porta, se c'è.
    pub fn hear(&self, at: (usize, usize), tag: u32, v: i32) -> i32 {
        let Some(slot) = self.slot(at.0, at.1).filter(|_| self.tied(at, true, tag)) else { return 0 };
        let on = self.chips.iter().filter(|c| c.link == at.0 && c.n != 0).any(|c| roles(c.part()).iter().any(|r| r.1 && c.slot(r.0, c.bank).as_ref() == Some(&slot) && c.alive(r)));
        if on { v } else { 0 }
    }
}
