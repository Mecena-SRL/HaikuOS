//! Il suono dei monitor contro schede e monitor finti. Il monitor risponde solo a chi parla coi tempi e nell'ordine
//! giusti; alla fine si guarda che cosa la scheda audio (`haudio`) capisce di lui.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use haiku_gpu::host::{Dma, Host};
use haiku_gpudrv::sound::{sink, Block};
use haudio::eld::Eld;

#[path = "sound/amd.rs"]
mod amd;
#[path = "sound/intel.rs"]
mod intel;
#[path = "sound/nvidia.rs"]
mod nvidia;

/// Un orologio finto: va avanti a ogni sguardo.
#[derive(Clone, Default)]
pub struct Clock(Rc<Cell<u64>>);

impl Clock {
    /// Decimi di microsecondo.
    fn tick(&self, n: u64) -> u64 {
        self.0.set(self.0.get() + n);
        self.0.get()
    }
}

impl Host for Clock {
    fn dma(&mut self, _: usize) -> Option<Dma> {
        None
    }
    fn free(&mut self, _: Dma) {}
    fn bus(&self, _: usize, _: usize) -> Option<u64> {
        None
    }
    fn now_us(&self) -> u64 {
        self.tick(2) / 10
    }
}

fn seal(b: &mut [u8]) {
    let n = b.len() - 1;
    b[n] = b[..n].iter().fold(0u8, |s, v| s.wrapping_sub(*v));
}

/// La tabella di un monitor: nome, i pezzi del blocco di CTA-861, blocchi vuoti prima di quello, e il minimo di suono.
pub fn edid(name: &str, parts: &[&[u8]], before: usize, basic: bool) -> Vec<u8> {
    let mut b = vec![0u8; 128];
    b[1..7].fill(0xff);
    b[8..12].copy_from_slice(&[0x10, 0xac, 0x34, 0x12]);
    b[54..57].copy_from_slice(&[1, 2, 3]); // un modo video
    b[72..77].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
    b[77..90].fill(b' ');
    b[77..77 + name.len()].copy_from_slice(name.as_bytes());
    if name.len() < 13 {
        b[77 + name.len()] = b'\n';
    }
    b[126] = before as u8 + !parts.is_empty() as u8;
    seal(&mut b);
    for _ in 0..before {
        let mut more = vec![0x70; 128];
        seal(&mut more);
        b.extend(more);
    }
    if !parts.is_empty() {
        let mut more = vec![2, 3, 0, (basic as u8) << 6];
        parts.iter().for_each(|p| more.extend(*p));
        more[2] = more.len() as u8;
        more.resize(128, 0);
        seal(&mut more);
        b.extend(more);
    }
    b
}

pub const AUDIO2: &[u8] = &[0x23, 0x09, 0x07, 0x07];
pub const AUDIO8: &[u8] = &[0x26, 0x0f, 0x7f, 0x07, 0x15, 0x07, 0x50];
pub const SPEAKERS71: &[u8] = &[0x83, 0x4f, 0, 0];
pub const HDMI: &[u8] = &[0x65, 0x03, 0x0c, 0x00, 0x10, 0x00];
pub const RANGE: &[u8] = &[0xe2, 0x00, 0x40];

/// La memoria di un monitor, coi due modi di leggerla.
pub struct Monitor {
    pub edid: Vec<u8>,
    page: u8,
    at: u8,
    // Coi due fili: come stanno, da quando l'orologio sta così, che cosa si sta facendo.
    clock: bool,
    data: bool,
    since: u64,
    state: Wire,
    bits: u32,
    byte: u8,
    /// Tiene giù i dati, e per quanti sguardi l'orologio.
    pull: bool,
    pub lazy: u32,
    // Col canale DisplayPort: il discorso aperto, e quante volte ha detto «più tardi».
    open: Option<u32>,
    pub later: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Wire {
    Idle,
    Address,
    Page,
    Offset,
    /// Ha detto di sì a una lettura: comincia a dare al battito dopo.
    Ready,
    Read,
}

impl Monitor {
    pub fn new(edid: Vec<u8>) -> Self {
        Monitor { edid, page: 0, at: 0, clock: true, data: true, since: 0, state: Wire::Idle, bits: 0, byte: 0, pull: false, lazy: 0, open: None, later: 0 }
    }

    fn next(&mut self) -> u8 {
        let v = self.edid.get(self.page as usize * 256 + self.at as usize).copied().unwrap_or(0xff);
        self.at = self.at.wrapping_add(1);
        v
    }

    /// Chi parla muove i fili. `now` in decimi di microsecondo.
    pub fn wires(&mut self, clock: bool, data: bool, now: u64) {
        assert!(clock == self.clock || data == self.data, "orologio e dati insieme");
        if clock != self.clock {
            assert!(now - self.since >= 40, "troppo in fretta: {}", now - self.since);
            self.since = now;
        }
        match (self.clock, clock) {
            (true, true) if data != self.data => {
                assert!(now - self.since >= 40, "inizio o fine troppo presto");
                self.since = now;
                self.pull = false;
                self.bits = 0;
                if data {
                    (self.state, self.page) = (Wire::Idle, 0);
                } else {
                    self.state = Wire::Address;
                }
            }
            (false, true) => self.rise(data),
            (true, false) => self.fall(),
            _ => {}
        }
        (self.clock, self.data) = (clock, data);
    }

    fn rise(&mut self, data: bool) {
        self.bits += 1;
        match self.state {
            Wire::Idle => self.bits = 0,
            Wire::Read if self.bits == 9 && data => self.state = Wire::Idle, // non confermato: basta così
            Wire::Read => {}
            _ if self.bits <= 8 => self.byte = self.byte << 1 | data as u8,
            _ => {}
        }
    }

    fn fall(&mut self) {
        match (self.state, self.bits) {
            (Wire::Idle, _) => self.pull = false,
            (Wire::Read | Wire::Ready, 9) => {
                (self.bits, self.state) = (0, Wire::Read);
                self.byte = self.next();
                self.pull = self.byte >> 7 == 0;
            }
            (Wire::Read, 8) => self.pull = false,
            (Wire::Read, n) => self.pull = self.byte >> (7 - n) & 1 == 0,
            (s, 8) => {
                self.pull = true;
                self.state = match (s, self.byte) {
                    (Wire::Address, 0x60) if self.edid.len() > 256 => Wire::Page,
                    (Wire::Address, 0xa0) => Wire::Offset,
                    (Wire::Address, 0xa1) => Wire::Ready,
                    (Wire::Page, p) => {
                        self.page = p;
                        s
                    }
                    (Wire::Offset, at) => {
                        self.at = at;
                        s
                    }
                    _ => {
                        self.pull = false;
                        Wire::Idle
                    }
                };
            }
            (Wire::Address | Wire::Page | Wire::Offset, 9) => (self.bits, self.pull) = (0, false),
            _ => {}
        }
    }

    /// Come stanno i fili: giù se qualcuno li tira.
    pub fn look(&mut self) -> (bool, bool) {
        if self.clock && self.lazy > 0 {
            self.lazy -= 1;
            return (false, self.data && !self.pull);
        }
        (self.clock, self.data && !self.pull)
    }

    /// Una richiesta del canale DisplayPort: la risposta (0 = fatto, 4 = no, 8 = più tardi) e i byte.
    pub fn aux(&mut self, how: u8, to: u32, give: &[u8], want: usize) -> (u8, Vec<u8>) {
        if self.later > 0 {
            self.later -= 1;
            return (8, vec![]);
        }
        let (read, more) = (how & 1 == 1, how & 4 != 0);
        match (to, read) {
            (0x30, false) if self.edid.len() > 256 => self.page = give[0],
            (0x50, false) => self.at = give[0],
            (0x50, true) => assert_eq!(self.open, Some(0x50), "lettura senza dire da dove"),
            _ => return (4, vec![]),
        }
        // Un adattatore lento dà al massimo otto byte per volta.
        let b = if read { (0..want.min(8)).map(|_| self.next()).collect() } else { vec![] };
        self.open = more.then_some(to);
        if !more {
            self.page = 0;
        }
        (0, b)
    }
}

/// La stessa tabella letta senza scheda.
fn plain(e: &[u8], dp: bool) -> Option<haiku_gpudrv::sound::Sink> {
    sink(dp, |n| e.get(n as usize * 128..)?.get(..128).map(|b| Block::try_from(b).unwrap()))
}

#[test]
fn legge_la_tabella_del_monitor() {
    let of = |e: &[u8], dp| plain(e, dp).unwrap().eld.map(|e| Eld::parse(&e).unwrap());
    let tv = edid("TV SAMSUNG", &[AUDIO8, SPEAKERS71, HDMI, RANGE], 0, true);
    let s = plain(&tv, false).unwrap();
    assert!(s.hdmi && s.full);
    let e = of(&tv, false).unwrap();
    assert_eq!((&*e.name, e.dp), ("TV SAMSUNG", false));
    // Il blocco che conta può non essere il primo, e i formati possono mancare.
    assert_eq!(of(&edid("TV SAMSUNG", &[AUDIO8, SPEAKERS71, HDMI, RANGE], 2, true), false), Some(e));
    assert!(of(&edid("Minimo", &[HDMI], 0, true), false).is_some());
    // Senza suono: niente CTA-861, un DVI, uno che non lo dice.
    for (e, dp) in [(edid("Vecchio", &[], 0, false), true), (edid("DVI", &[AUDIO2], 0, true), false), (edid("Muto", &[HDMI], 0, false), false)] {
        assert_eq!(of(&e, dp), None);
    }
    // Rotta in un punto qualsiasi: non si legge, o si legge senza quel blocco; mai un errore.
    for i in 0..tv.len() {
        let mut bad = tv.clone();
        bad[i] ^= 0x15;
        assert!(plain(&bad, false).is_none_or(|s| s.eld.is_none()));
        seal(&mut bad[i / 128 * 128..][..128]);
        plain(&bad, false);
    }
}
