//! Il driver virtio contro un dispositivo finto e severo, coi due modi di trovare i registri: guarda l'ordine dei
//! comandi, la forma di ogni catena, e suona a scatti come fa chi ospita la macchina.
use std::sync::atomic::{AtomicU16, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use haudio::engine::{Engine, Source, To};
use haudio::fmt::Fmt;
use haudio::hal::{Bus, Card, Config, Kind, Mem};
use haudio::pipe::Pipe;
use haudio::virtio::{Virtio, Way};

const PCI: Way = Way::Pci { common: 0x1000, bell: 0x3000, step: 4, conf: 0x2000 };

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum State {
    #[default]
    Off,
    Set,
    Ready,
    On,
    Stopped,
}

#[derive(Default)]
struct Flow {
    state: State,
    /// Byte di un tratto e di un fotogramma, frequenza.
    part: usize,
    frame: usize,
    hz: u64,
    /// Catene in attesa: testa, dati, esito; quanto è già passato della prima.
    wait: Vec<(u16, u64, u64, Option<Vec<u8>>)>,
    gone: usize,
    heard: Vec<u8>,
}

#[derive(Default)]
struct Model {
    now: u64,
    /// Ogni quanti µs chi ospita prende il suono, e se copia i dati appena arrivano.
    beat: u64,
    early: bool,
    next: u64,
    mmio: bool,
    status: u32,
    part: [u32; 2],
    accepts: u64,
    sel: usize,
    /// Voci, accesa, indirizzi delle tre parti, catene prese.
    q: [(u32, bool, [u64; 3], u16); 4],
    flows: [Flow; 2],
    pages: Vec<Vec<u64>>,
    freed: usize,
}

fn load<T: Copy>(a: u64) -> T {
    // SAFETY: indirizzi delle pagine date da `dma`.
    unsafe { (a as *const T).read_volatile() }
}
fn store<T>(a: u64, v: T) {
    // SAFETY: come `load`.
    unsafe { (a as *mut T).write_volatile(v) }
}
fn bytes(a: u64, n: usize) -> Vec<u8> {
    (0..n as u64).map(|i| load(a + i)).collect()
}

impl Model {
    /// La prossima catena della coda: testa e pezzi (dove, quanto, da scrivere).
    fn take(&mut self, q: usize) -> Option<(u16, Vec<(u64, u32, bool)>)> {
        let (size, on, [desc, avail, _], seen) = &mut self.q[q];
        assert!(*on && self.status & 4 != 0, "campanello di una coda spenta");
        if load::<u16>(*avail + 2) == *seen {
            return None;
        }
        let head: u16 = load(*avail + 4 + 2 * (*seen as u64 % *size as u64));
        *seen = seen.wrapping_add(1);
        let (mut i, mut v) = (head, vec![]);
        loop {
            let d = *desc + 16 * i as u64;
            let f: u16 = load(d + 12);
            v.push((load(d), load(d + 8), f & 2 != 0));
            if f & 1 == 0 {
                return Some((head, v));
            }
            i = load(d + 14);
        }
    }
    fn give(&mut self, q: usize, head: u16, n: u32) {
        let (size, _, [_, _, used], _) = self.q[q];
        // SAFETY: l'indice dell'anello `used`, allineato.
        let idx = unsafe { &*((used + 2) as *const AtomicU16) };
        let k = idx.load(SeqCst);
        store(used + 4 + 8 * (k as u64 % size as u64), [head as u32, n]);
        idx.store(k.wrapping_add(1), SeqCst);
    }
    fn ring(&mut self, q: usize) {
        while let Some((head, v)) = self.take(q) {
            if q == 0 {
                let [(ask, n, false), (reply, room, true)] = v[..] else { panic!("comando: {v:?}") };
                let w: Vec<u32> = (0..n as u64 / 4).map(|i| load(ask + 4 * i)).collect();
                let n = self.obey(&w, reply, room);
                self.give(0, head, n);
                continue;
            }
            let id = q - 2;
            let [(hdr, 4, false), (data, n, w), (end, 8, true)] = v[..] else { panic!("tratto: {v:?}") };
            assert_eq!((load::<u32>(hdr) as usize, w), (id, id == 1));
            let early = self.early && id == 0;
            let f = &mut self.flows[id];
            assert!(n as usize == f.part && f.state != State::Off && f.state != State::Set, "tratto di {n} byte, {:?}", f.state);
            f.wait.push((head, data, end, early.then(|| bytes(data, n as usize))));
        }
    }
    fn obey(&mut self, w: &[u32], reply: u64, room: u32) -> u32 {
        store(reply, 0x8000u32);
        if w[0] == 0x100 {
            assert_eq!((w, room), (&[0x100, 0, 2, 32][..], 4 + 64));
            for id in 0..2u64 {
                // S16, S32, F32; 44,1 48 96 192 kHz; l'uscita da uno a otto canali.
                let hz: u64 = 1 << 6 | 1 << 7 | 1 << 10 | 1 << 12;
                store(reply + 4 + 32 * id, [0u32, 0, 1 << 5 | 1 << 17 | 1 << 19, 0, hz as u32, 0, id as u32 | 1 << 8 | [8, 2][id as usize] << 16, 0]);
            }
            return room;
        }
        let id = w[1] as usize;
        let f = &mut self.flows[id];
        use State::*;
        let next = match (w[0], f.state) {
            (0x101, Off | Set | Ready | Stopped) => {
                let (ch, fmt, hz) = (w[5] & 0xFF, w[5] >> 8 & 0xFF, w[5] >> 16);
                let frame = ch as usize * if fmt == 5 { 2 } else { 4 };
                assert!([5, 17, 19].contains(&fmt) && w[4] == 0 && w[2] % w[3] == 0 && w[3] as usize % frame == 0);
                (f.part, f.frame, f.hz) = (w[3] as usize, frame, [44_100, 48_000, 0, 0, 96_000, 0, 192_000][hz as usize - 6]);
                Set
            }
            (0x102, Set | Ready) => Ready,
            (0x104, Ready | Stopped) => On,
            (0x105, On) => Stopped,
            (0x103, Ready | Stopped) => {
                f.gone = 0;
                for (head, _, end, _) in std::mem::take(&mut f.wait) {
                    store(end, [0x8000u32, 0]);
                    self.give(2 + id, head, 8);
                }
                Off
            }
            (c, s) => panic!("comando {c:x} da {s:?}"),
        };
        self.flows[id].state = next;
        4
    }
    /// Il tempo passa; ogni `beat` chi ospita prende ciò che gli serve.
    fn pass(&mut self) {
        self.now += 1;
        if self.now < self.next {
            return;
        }
        self.next = self.now + self.beat;
        for id in 0..2 {
            let Flow { state: State::On, part, frame, hz, .. } = self.flows[id] else { continue };
            let mut need = (self.now * hz / 1_000_000 - (self.now - self.beat) * hz / 1_000_000) as usize * frame;
            while need > 0 && !self.flows[id].wait.is_empty() {
                let f = &mut self.flows[id];
                let (head, data, end, ref copy) = f.wait[0];
                let (from, n) = (f.gone, need.min(part - f.gone));
                match copy {
                    _ if id == 1 => (from..from + n).for_each(|i| store(data + i as u64, 0x40u8)),
                    Some(c) => f.heard.extend(&c[from..from + n]),
                    None => f.heard.extend(bytes(data + from as u64, n)),
                }
                (need, f.gone) = (need - n, from + n);
                if f.gone == part {
                    f.wait.remove(0);
                    f.gone = 0;
                    store(end, [0x8000, 48 * frame as u32]);
                    self.give(2 + id, head, 8);
                }
            }
            // Coda vuota: chi ascolta sente un buco.
            let f = &mut self.flows[id];
            f.heard.resize(f.heard.len() + need, 0);
        }
    }
    /// Un registro col nome che ha su virtio-mmio.
    fn reg(&self, off: usize) -> usize {
        if self.mmio {
            return off;
        }
        let pci = [(0x00, 0x14), (0x04, 0x10), (0x08, 0x24), (0x0C, 0x20), (0x14, 0x70), (0x16, 0x30), (0x18, 0x34), (0x1C, 0x44)];
        match off {
            0x101E => 0x1000,
            0x1020..0x1038 => 0x80 + (off - 0x1020) / 8 * 16 + off % 8,
            0x2000..0x2010 => off - 0x2000 + 0x100,
            0x3000.. => 0x50,
            _ => pci.iter().find(|p| p.0 + 0x1000 == off).expect("registro").1,
        }
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Model>>);

impl Bus for Fake {
    fn read(&self, off: usize, _: u8) -> u32 {
        let mut m = self.0.lock().unwrap();
        m.pass();
        match m.reg(off) {
            0x10 => [0x3000_0000, 1][m.part[0] as usize],
            0x34 => 64,
            0x70 => m.status,
            0x100 => 0,
            0x104 => 2,
            0x1000 => m.sel as u32,
            r => panic!("lettura di {r:x}"),
        }
    }
    fn write(&self, off: usize, size: u8, v: u32) {
        let mut m = self.0.lock().unwrap();
        m.pass();
        let (sel, part) = (m.sel, m.part[1]);
        match m.reg(off) {
            0x14 => m.part[0] = v,
            0x24 => m.part[1] = v,
            0x20 => m.accepts = m.accepts & !(0xFFFF_FFFF << (32 * part)) | (v as u64) << (32 * part),
            0x30 => m.sel = v as usize,
            // Su PCI massimo e scelta sono lo stesso registro.
            0x34 | 0x38 => m.q[sel].0 = v,
            0x44 => m.q[sel].1 = v == 1,
            r @ 0x80..0xA8 => {
                let a = &mut m.q[sel].2[(r - 0x80) / 16];
                *a = if r % 8 == 0 { *a & !0xFFFF_FFFF | v as u64 } else { *a & 0xFFFF_FFFF | (v as u64) << 32 };
            }
            0x70 => {
                assert!(v & 8 == 0 || m.accepts == 1 << 32, "accetta ciò che non conosce");
                if v == 0 {
                    let (now, beat, early, mmio) = (m.now, m.beat, m.early, m.mmio);
                    let (pages, freed) = (std::mem::take(&mut m.pages), m.freed);
                    *m = Model { now, beat, early, mmio, pages, freed, next: now, ..Model::default() };
                }
                m.status = v;
            }
            0x50 => {
                assert!(size == if m.mmio { 4 } else { 2 } && (m.mmio || off == 0x3000 + 4 * v as usize));
                m.ring(v as usize);
            }
            r => panic!("scrittura di {r:x}"),
        }
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        let mut m = self.0.lock().unwrap();
        m.pages.push(vec![0; bytes / 8 + 16]);
        let at = (m.pages.last().unwrap().as_ptr() as usize).next_multiple_of(128);
        Some(Mem { at, bus: at as u64, len: bytes })
    }
    fn free(&mut self, _: Mem) {
        self.0.lock().unwrap().freed += 1;
    }
    fn now_us(&self) -> u64 {
        let mut m = self.0.lock().unwrap();
        m.pass();
        m.now
    }
}

fn card(mmio: bool, beat: u64, early: bool) -> (Fake, Virtio) {
    let f = Fake(Arc::new(Mutex::new(Model { mmio, beat, early, ..Model::default() })));
    let c = Virtio::new(Box::new(f.clone()), if mmio { Way::Mmio } else { PCI }).expect("scheda");
    (f, c)
}

#[test]
fn passa_la_prova_dei_driver() {
    for mmio in [true, false] {
        let (f, mut c) = card(mmio, 2_000, false);
        let got: Vec<_> = c.ports().iter().map(|p| (p.input, p.kind, p.ch, p.fmts)).collect();
        let fmts = Fmt::S16.bit() | Fmt::S32.bit() | Fmt::F32.bit();
        assert_eq!(got, [(false, Kind::Speaker, 0xFF, fmts), (true, Kind::Mic, 0b11, fmts)]);
        for port in 0..2 {
            let r = haudio::conform::run(&mut c, port, 50, &|| f.now_us()).unwrap();
            assert!(r.tried == 4 && r.ppm < 10_000, "{r:?}");
        }
        // Tutta la memoria delle porte è tornata.
        assert_eq!(f.0.lock().unwrap().freed, 8);
    }
}

/// Un suono intero, dal tubo a chi ospita: nessun fotogramma perso, anche se lo prende a scatti di un centesimo di
/// secondo o copia i dati appena arrivano. E di nuovo dopo il risveglio della macchina.
#[test]
fn suona_senza_buchi() {
    for (mmio, beat, early) in [(true, 10_000, false), (false, 10_000, true), (false, 1_000, true), (true, 21_333, false)] {
        let (f, c) = card(mmio, beat, early);
        let mut e = Engine::new();
        e.add_card(Box::new(c));
        for turn in 1..3 {
            let p = Pipe::new(1 << 19);
            let ramp: Vec<u8> = (0..48_000u32).flat_map(|i| [(i % 30_000 + 1) as i16; 2]).flat_map(|v| v.to_le_bytes()).collect();
            p.write(&ramp);
            let id = e.attach(1, To::Out, Config::new(48_000, 2, Fmt::S16), Source::Pipe(p)).unwrap();
            let mut last = f.now_us();
            let end = last + 1_300_000;
            while last < end {
                while f.now_us() < last + 1000 {}
                let now = f.now_us();
                e.tick(now - last);
                last = now;
            }
            let mut m = f.0.lock().unwrap();
            let heard: Vec<i16> = std::mem::take(&mut m.flows[0].heard).chunks_exact(4).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            let at = heard.iter().position(|&v| v == 1).expect("silenzio");
            let bad = (0..47_000).find(|&i| heard[at + i] != (i % 30_000 + 1) as i16);
            assert_eq!(bad, None, "giro {turn}, scatti di {beat} µs");
            drop(m);
            e.detach(id);
            e.sleep();
            e.wake();
        }
    }
}
