//! Le uscite HDMI e DisplayPort contro un codec finto, come quelli delle schede video: la tabella del monitor, i canali
//! al loro posto nel cavo, l'avviso. Il monitor finto suona solo se tutto torna.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use haudio::eld::{slots, Eld};
use haudio::fmt::Fmt;
use haudio::hal::{rates, Bus, Card, Config, Kind, Mem};
use haudio::hda::Hda;

/// La tabella di un monitor: nome, DisplayPort, casse, formati.
fn eld(name: &str, dp: bool, speakers: u8, pcm: &[[u8; 3]]) -> Vec<u8> {
    let mut b = vec![0; 20];
    (b[0], b[4], b[5], b[7]) = (2 << 3, 3 << 5 | name.len() as u8, (pcm.len() as u8) << 4 | (dp as u8) << 2, speakers);
    b.extend(name.as_bytes());
    pcm.iter().for_each(|p| b.extend(p));
    b.resize(b.len().next_multiple_of(4), 0);
    b[2] = (b.len() / 4 - 1) as u8;
    b
}

const DESK: [u8; 3] = [0x09, 0x07, 0x07]; // 2 canali, 32-48 kHz, 16-24 bit
const AMP: [u8; 3] = [0x0F, 0x7F, 0x07]; // 8 canali, fino a 192 kHz

#[test]
fn legge_i_monitor() {
    let e = Eld::parse(&eld("DELL U2720Q", true, 1, &[DESK])).unwrap();
    assert_eq!((&*e.name, e.dp), ("DELL U2720Q", true));
    // Solo suoni compressi, nessun formato, tabella vuota o tagliata: non suona.
    for b in [eld("X", false, 1, &[[0x15, 7, 80]]), eld("X", false, 1, &[]), vec![], vec![0x10, 0, 1], vec![0; 128]] {
        assert_eq!(Eld::parse(&b), None);
    }
    let whole = eld("TV", false, 0x4F, &[DESK, AMP, [0x15, 7, 80]]);
    for n in 0..whole.len() {
        Eld::parse(&whole[..n]);
        for v in [0, 0x1F, 0x7F, 0xFF] {
            let mut b = whole.clone();
            b[n] = v;
            Eld::parse(&b);
        }
    }
}

#[test]
fn i_canali_vanno_al_loro_posto() {
    // Davanti, centro, bassi, dietro, lati: nel cavo i bassi vengono prima del centro.
    assert_eq!(slots(2), [0, 1, 15, 15, 15, 15, 15, 15]);
    assert_eq!(slots(4), [0, 1, 15, 15, 2, 3, 15, 15]);
    assert_eq!(slots(6), [0, 1, 3, 2, 4, 5, 15, 15]);
    assert_eq!(slots(8), [0, 1, 3, 2, 6, 7, 4, 5]);
}

/// nid, tipo e capacità, ingressi, presa, uso scritto dal firmware.
type Node = (u8, u32, &'static [u8], u32, u32);

/// NVIDIA Pascal: ogni uscita può prendere ogni convertitore; una non è montata.
const NVIDIA: &[Node] = &[
    (0x04, 0x0040_7381, &[8, 9, 10], 0x0B00_0094, 0x1856_00F0),
    (0x05, 0x0040_7381, &[8, 9, 10], 0x0B00_0094, 0x1856_00F0),
    (0x06, 0x0040_7381, &[8, 9, 10], 0x0B00_0094, 0x5856_00F0),
    (0x08, 0x0000_62B1, &[], 0, 0),
    (0x09, 0x0000_62B1, &[], 0, 0),
    (0x0A, 0x0000_62B1, &[], 0, 0),
];
/// Haswell: finché non glielo si chiede, delle prese ne mostra una sola.
const HASWELL: &[Node] = &[
    (0x02, 0x0000_6611, &[], 0, 0),
    (0x03, 0x0000_6611, &[], 0, 0),
    (0x04, 0x0000_6611, &[], 0, 0),
    (0x05, 0x0040_778D, &[2, 3, 4], 0x0B00_0094, 0x1856_0010),
    (0x06, 0x0040_778D, &[2, 3, 4], 0x0B00_0094, 0x1856_0020),
    (0x07, 0x0040_778D, &[2, 3, 4], 0x0B00_0094, 0x1856_0030),
    (0x08, 0x00F0_0000, &[], 0, 0),
];

/// AMD dal 2012: ogni presa ha il suo convertitore, e del monitor si parla con altri comandi.
const RADEON: &[Node] = &[
    (0x02, 0x0000_0221, &[], 0, 0),
    (0x03, 0x0040_0381, &[2], 0x94, 0x1856_00F0),
    (0x04, 0x0000_0221, &[], 0, 0),
    (0x05, 0x0040_0381, &[4], 0x94, 0x1856_00F0),
    (0x06, 0x0000_0221, &[], 0, 0),
    (0x07, 0x0040_0381, &[6], 0x94, 0x5856_00F0),
];

struct Model {
    id: u32,
    nodes: &'static [Node],
    /// Il comando che mostra tutto (Intel).
    open: u32,
    /// Quale presa ha un monitor, e la sua tabella.
    seen: HashMap<u8, Vec<u8>>,
    /// Quale immagine di quella presa: NVIDIA ne ha quattro.
    head: HashMap<u8, u32>,
    set: HashMap<(u8, u32), u32>,
    /// L'avviso di ogni presa: dove si scrive, i byte, se parte.
    notice: HashMap<u8, (usize, [u8; 32], bool)>,
    place: HashMap<u8, [u8; 8]>,
    now: u64,
    regs: HashMap<usize, u32>,
    pages: Vec<Vec<u64>>,
    rp: usize,
    run: HashMap<usize, u64>,
}

impl Model {
    fn r(&self, o: usize) -> u32 {
        *self.regs.get(&o).unwrap_or(&0)
    }
    /// I comandi delle AMD. La tabella la dà a pezzi, come ce li ha messi la scheda video (`gpudrv`).
    fn amd(&self, nid: u8, hi: u32, d: u32) -> Option<u32> {
        let get = |k| self.set.get(&(nid, k)).copied().unwrap_or(0);
        let table = self.seen.get(&nid);
        Some(match (hi, d) {
            (0xF00, 2) if nid == 0 => 0x0010_0700,
            (0xF00, 0xA) => 0x0002_0070,
            (0xF2E..=0xF2F, _) => 0,
            (0x730..=0x734, _) => panic!("comando {hi:x} a una AMD"),
            (0xF70, _) if nid % 2 == 1 => table.map_or(0, |t| t[7] as u32 | if t[5] >> 2 & 1 == 1 { 0x200 } else { 0x100 }),
            // Un formato solo, quello con più canali; in fondo le frequenze buone per due.
            (0xF76, _) => table.map_or(0, |t| {
                let sads = || t[20 + (t[4] & 31) as usize..].chunks_exact(3).take(t[5] as usize >> 4).filter(|s| s[0] >> 3 == get(0x776) as u8 >> 3);
                let two = sads().fold(0, |v, s| v | s[1]);
                sads().max_by_key(|s| s[0] & 7).map_or(0, |s| u32::from_le_bytes([s[0] & 7, s[1], s[2], two]))
            }),
            (0xF81, _) => table.map_or(0, |t| match get(0x780) as usize {
                2 => (t[4] & 31) as u32 + 1, // con lo zero in fondo
                i @ 5..23 if i - 5 < (t[4] & 31) as usize => t[15 + i] as u32,
                _ => 0,
            }),
            _ => return None,
        })
    }
    fn answer(&mut self, v: u32) -> u32 {
        let (nid, hi, d) = ((v >> 20 & 0x7F) as u8, v >> 8 & 0xFFF, v & 0xFF);
        let intel = self.id >> 16 == 0x8086;
        if let Some(v) = (self.id == AMD).then(|| self.amd(nid, hi, d)).flatten() {
            return v;
        }
        let w = self.nodes.iter().find(|w| w.0 == nid).copied();
        let w = w.map(|w| if intel && self.open & 2 == 0 && matches!(nid, 5 | 7) { (nid, 0x00F0_0000, &[][..], 0, 0) } else { w });
        let pin = w.is_some_and(|w| w.1 >> 20 & 15 == 4);
        let mine = self.set.get(&(nid, 0x735)).copied().unwrap_or(0) == self.head.get(&nid).copied().unwrap_or(0);
        let table = self.seen.get(&nid).filter(|_| mine);
        if matches!(hi, 0x730..=0x734) {
            assert!(mine, "comando all'immagine sbagliata");
        }
        match (hi, d) {
            (0xF00, 0x15) if pin => if intel { 0 } else { 3 },
            (0xF00, 0) if nid == 0 => self.id,
            (0xF00, 4) if nid == 0 => 0x0001_0001,
            (0xF00, 5) if nid == 1 => 1,
            (0xF00, 4) if nid == 1 => (self.nodes[0].0 as u32) << 16 | (self.nodes.last().unwrap().0 - self.nodes[0].0 + 1) as u32,
            (0xF00, 9) => w.map_or(0x00F0_0000, |w| w.1),
            (0xF00, 0xA) => 0x000E_07F0,
            (0xF00, 0xC) => w.map_or(0, |w| w.3),
            (0xF00, 0xE) => w.map_or(0, |w| w.2.len() as u32),
            (0xF02, i) => w.map_or(0, |w| w.2.iter().skip(i as usize).take(4).enumerate().map(|(k, n)| (*n as u32) << (8 * k)).sum()),
            (0xF1C, _) => w.map_or(0, |w| w.4),
            (0xF09, _) => table.map_or(0, |_| 3 << 30),
            (0xF2E, 8) if pin => table.map_or(0, |t| t.len() as u32),
            (0xF2E, 0) if pin => 32,
            (0xF2F, i) => table.and_then(|t| t.get(i as usize)).map_or(0, |b| 1 << 31 | *b as u32),
            (0xF81, _) if intel && nid == 8 => self.open,
            (0x781, _) if intel && nid == 8 => {
                self.open = d;
                0
            }
            (0x730, _) => {
                assert!(pin);
                self.notice.entry(nid).or_default().0 = d as usize;
                0
            }
            (0x731, _) => {
                let n = self.notice.get_mut(&nid).unwrap();
                n.1[n.0] = d as u8; // fuori dalla tabella: errore
                n.0 += 1;
                0
            }
            (0x732, _) => {
                let n = self.notice.entry(nid).or_default();
                assert_eq!(n.0 & 31, 0, "parte dal mezzo");
                n.2 = d == 0xC0;
                0
            }
            (0x734, _) => {
                assert!(pin);
                self.place.entry(nid).or_insert([15; 8])[d as usize & 15] = d as u8 >> 4;
                0
            }
            (hi, _) if hi >> 8 == 2 => {
                self.set.insert((nid, 2), v & 0xFFFF);
                0
            }
            (hi, _) if hi >> 8 == 7 => {
                self.set.insert((nid, hi), d);
                0
            }
            _ => 0,
        }
    }
    /// Che cosa sente il monitor della presa: canali, disposizione, e dove finisce ogni canale. `None` = silenzio.
    fn heard(&self, nid: u8) -> Option<(u8, u8, [u8; 8])> {
        let get = |n, k| self.set.get(&(n, k)).copied().unwrap_or(0);
        let table = self.seen.get(&nid)?;
        let conv = self.nodes.iter().find(|w| w.0 == nid)?.2[get(nid, 0x701) as usize];
        let tag = get(conv, 0x706);
        let flows = tag >> 4 != 0 && tag & 15 == 0 && self.run.keys().any(|sd| self.r(sd + 2) >> 4 == tag >> 4) && get(conv, 0x70D) & 1 != 0;
        let ch = (get(conv, 2) & 15) as u8 + 1;
        if self.id == AMD {
            assert_eq!((get(nid, 0x772), get(nid, 0x789), get(conv, 0x770)), (0, 1, 180));
            let place = [0x777, 0x785, 0x778, 0x786, 0x779, 0x787, 0x77A, 0x788].map(|k| get(nid, k)).map(|v| if v & 1 == 1 { v as u8 >> 4 } else { 15 });
            return (flows && get(nid, 0x707) & 0x40 != 0 && get(conv, 0x72D) as u8 + 1 == ch).then_some((ch, get(nid, 0x771) as u8, place));
        }
        let (_, b, on) = self.notice.get(&nid)?;
        if !flows || !on || get(nid, 0x707) & 0x40 == 0 || get(conv, 0x72D) as u8 + 1 != ch {
            return None;
        }
        let (cc, place) = if table[5] >> 2 & 3 == 1 {
            assert_eq!(b[..3], [0x84, 0x1B, 0x44]);
            (b[3], b[6])
        } else {
            assert_eq!((&b[..3], b.iter().fold(0u8, |s, v| s.wrapping_add(*v))), (&[0x84, 1, 10][..], 0));
            (b[4], b[7])
        };
        assert_eq!(cc + 1, ch);
        Some((ch, place, self.place[&nid]))
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Model>>);

impl Bus for Fake {
    fn read(&self, off: usize, _: u8) -> u32 {
        let mut m = self.0.lock().unwrap();
        m.now += 1;
        match off {
            0 => 0x4401,
            3 | 0x0E => 1,
            0x58 => m.rp as u32,
            o if o >= 0x80 && o % 0x20 == 4 => {
                let (f, size) = (m.r(o + 0xE), m.r(o + 4).max(1) as u64);
                let hz = if f >> 14 & 1 != 0 { 44_100 } else { 48_000 } * ((f as u64 >> 11 & 7) + 1) / ((f as u64 >> 8 & 7) + 1);
                let frame = ((f as u64 & 15) + 1) * if f >> 4 & 7 == 1 { 2 } else { 4 };
                m.run.get(&(o - 4)).map_or(0, |t| ((m.now - t) * hz / 1_000_000 * frame / 64 * 64 % size) as u32)
            }
            o => m.r(o),
        }
    }
    fn write(&self, off: usize, _: u8, v: u32) {
        let mut m = self.0.lock().unwrap();
        m.regs.insert(off, v);
        if off == 0x48 && m.r(0x4C) & 2 != 0 {
            // SAFETY: gli anelli stanno nella pagina data da `dma`.
            let base = m.r(0x40) as usize | (m.r(0x44) as usize) << 32;
            let cmd = unsafe { ((base + 4 * v as usize) as *const u32).read_volatile() };
            let a = m.answer(cmd);
            m.rp = (m.rp + 1) % 256;
            unsafe { ((base + 2048 + 8 * m.rp) as *mut [u32; 2]).write_volatile([a, 0]) };
        }
        if off >= 0x80 && off.is_multiple_of(0x20) {
            let now = m.now;
            if v & 2 != 0 { m.run.insert(off, now) } else { m.run.remove(&off) };
        }
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        let mut m = self.0.lock().unwrap();
        m.pages.push(vec![0; bytes / 8 + 16]);
        let at = (m.pages.last().unwrap().as_ptr() as usize).next_multiple_of(128);
        Some(Mem { at, bus: at as u64, len: bytes })
    }
    fn free(&mut self, _: Mem) {}
    fn now_us(&self) -> u64 {
        let mut m = self.0.lock().unwrap();
        m.now += 1;
        m.now
    }
}

fn card(id: u32, nodes: &'static [Node], seen: &[(u8, Vec<u8>)]) -> (Fake, Hda) {
    let f = Fake(Arc::new(Mutex::new(Model {
        id,
        nodes,
        open: 0,
        seen: seen.iter().cloned().collect(),
        head: if id >> 16 == 0x10DE { [(4, 0), (5, 2)].into() } else { HashMap::new() },
        set: HashMap::new(),
        notice: HashMap::new(),
        place: HashMap::new(),
        now: 0,
        regs: HashMap::new(),
        pages: vec![],
        rp: 0,
        run: HashMap::new(),
    })));
    let h = Hda::new(Box::new(f.clone())).expect("codec");
    (f, h)
}

const GP106: u32 = 0x10DE_0083;
const HSW: u32 = 0x8086_2807;
const AMD: u32 = 0x1002_AA01;

#[test]
fn ogni_monitor_col_suo_formato() {
    let film = Config::new(192_000, 8, Fmt::F32);
    // Tabella, che cosa si apre, disposizione delle casse e posti.
    for (t, want, place) in [
        (eld("DELL", true, 1, &[DESK]), Config::new(48_000, 2, Fmt::S32), 0),
        (eld("Vecchio", false, 1, &[[0x09, 0x07, 0x01]]), Config::new(48_000, 2, Fmt::S16), 0),
        (eld("Ampli", false, 0x4F, &[AMP, [0x15, 7, 80]]), Config::new(192_000, 8, Fmt::S32), 0x13),
        (eld("Cinque", true, 0x0F, &[[0x0D, 0x07, 0x07]]), Config::new(48_000, 6, Fmt::S32), 0x0B),
        // Otto canali, ma ha solo le casse davanti.
        (eld("Strano", false, 1, &[AMP]), Config::new(192_000, 2, Fmt::S32), 0),
        // Due formati: vale ciò che va bene con tutti i canali.
        (eld("Due", false, 0x4F, &[[0x09, 0x7F, 0x07], [0x0F, 0x07, 0x07]]), Config::new(48_000, 8, Fmt::S32), 0x13),
    ] {
        for (id, nodes) in [(GP106, NVIDIA), (AMD, RADEON)] {
            let (f, mut h) = card(id, nodes, &[(5, t.clone())]);
            let on: Vec<_> = h.ports().iter().map(|p| (p.kind, p.plugged)).collect();
            assert_eq!(on, [(Kind::Hdmi, false), (Kind::Hdmi, true)]);
            let c = h.ports()[1].fit(film).unwrap();
            assert_eq!(c, want);
            h.open(1, c).unwrap();
            assert_eq!(f.0.lock().unwrap().heard(5), Some((c.ch, place, slots(c.ch))), "{c:?}");
            h.close(1);
            let m = f.0.lock().unwrap();
            assert!(m.heard(5).is_none() && (id == AMD || !m.notice[&5].2));
        }
    }
}

/// Due monitor insieme, ognuno col suo suono; si staccano e si riattaccano.
#[test]
fn due_monitor() {
    let (f, mut h) = card(GP106, NVIDIA, &[(4, eld("A", false, 1, &[DESK])), (5, eld("B", true, 0x0F, &[[0x0D, 0x7F, 0x07]]))]);
    let c = |h: &Hda, p: usize| h.ports()[p].fit(Config::new(96_000, 6, Fmt::S24)).unwrap();
    for p in 0..2 {
        let c = c(&h, p);
        h.open(p, c).unwrap();
    }
    {
        let m = f.0.lock().unwrap();
        assert_eq!((m.heard(4).unwrap().0, m.heard(5).unwrap().0), (2, 6));
    }
    // Un altro monitor al posto del primo: prima sparisce, poi arriva coi suoi formati.
    h.close(0);
    let table = f.0.lock().unwrap().seen.remove(&4);
    let mut look = |f: &Fake| {
        (0..12).any(|_| {
            f.0.lock().unwrap().now += 100_000;
            h.poll()
        })
    };
    assert!(table.is_some() && look(&f) && !look(&f));
    f.0.lock().unwrap().seen.insert(4, eld("C", false, 1, &[[0x09, 0x04, 0x07]]));
    assert!(look(&f));
    assert_eq!((h.ports()[0].plugged, h.ports()[0].rates), (true, rates(&[48_000])));
    // Uno che non suona resta fuori.
    f.0.lock().unwrap().seen.remove(&4);
    let mut look = |f: &Fake| {
        (0..12).for_each(|_| {
            f.0.lock().unwrap().now += 100_000;
            h.poll();
        })
    };
    look(&f);
    f.0.lock().unwrap().seen.insert(4, eld("Muto", false, 1, &[]));
    look(&f);
    assert!(!h.ports()[0].plugged && h.ports()[1].plugged);
}

/// La scheda dice che c'è un monitor che suona, ma non che cosa accetta: due canali a 48 kHz li sentono tutti.
#[test]
fn monitor_senza_tabella() {
    for t in [vec![], vec![0; 84]] {
        let (f, mut h) = card(HSW, HASWELL, &[(6, t)]);
        let i = h.ports().iter().position(|p| p.plugged).unwrap();
        let c = h.ports()[i].fit(Config::new(192_000, 8, Fmt::F32)).unwrap();
        assert_eq!(c, Config::new(48_000, 2, Fmt::S16));
        h.open(i, c).unwrap();
        assert!(f.0.lock().unwrap().notice[&6].2);
    }
    let (_, h) = card(AMD, RADEON, &[(3, eld("Muto", false, 1, &[]))]);
    assert_eq!(h.ports()[0].fit(Config::new(192_000, 8, Fmt::F32)), Some(Config::new(48_000, 2, Fmt::S16)));
}

/// Le uscite nascoste compaiono, anche dopo la sospensione, e nessuna spenta sta sul convertitore di un'altra.
#[test]
fn intel_mostra_tutte_le_uscite() {
    let (f, mut h) = card(HSW, HASWELL, &[(6, eld("TV", false, 0x0F, &[AMP]))]);
    assert_eq!((h.name(), h.ports().len()), ("Intel Haswell HDMI", 3));
    let c = h.ports()[1].fit(Config::new(48_000, 6, Fmt::F32)).unwrap();
    for _ in 0..2 {
        h.open(1, c).unwrap();
        {
            let m = f.0.lock().unwrap();
            assert_eq!(m.heard(6), Some((6, 0x0B, slots(6))));
            let mut sel = [5, 6, 7].map(|n| m.set[&(n, 0x701)]);
            sel.sort();
            assert_eq!(sel, [0, 1, 2]);
        }
        h.close(1);
        let mut m = f.0.lock().unwrap();
        (m.open, m.rp) = (0, 0);
        (m.set, m.notice, m.place) = Default::default();
        drop(m);
        h.wake();
    }
    assert_eq!(f.0.lock().unwrap().open & 2, 2);
}

#[test]
fn passa_la_prova_dei_driver() {
    let (f, mut h) = card(GP106, NVIDIA, &[(4, eld("A", false, 0x4F, &[AMP])), (5, eld("B", true, 1, &[DESK]))]);
    let clock = || f.now_us();
    for port in 0..2 {
        let r = haudio::conform::run(&mut h, port, 20, &clock).unwrap();
        assert!(r.tried >= 3 && r.ppm < 10_000, "{r:?}");
    }
}
