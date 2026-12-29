//! Il DSP dei portatili Intel contro uno finto: controller HDA con un codec da due altoparlanti, ROM, firmware che risponde ai
//! messaggi, microfoni digitali. È severo dove lo è quello vero (l'ordine dell'accensione, il risparmio di energia, le conferme) e
//! diverso per ognuna delle quattro generazioni. I fatti vengono da Linux `sound/soc/sof/intel`.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use haudio::engine::*;
use haudio::fmt::Fmt;
use haudio::hal::{Bus, Card, Config, Kind, Mem};
use haudio::nhlt::Mics;
use haudio::pipe::Pipe;
use haudio::sof::{card, Gen, Kit};

const INPUTS: usize = 7;
const FULL: u32 = 1 << 31;
/// Le regolazioni dei microfoni: il DSP deve riceverle intatte.
const SETUP: [u32; 5] = [1, 0xFFFF_3210, 3, 0x0038_0003, 0x1234_5678];

// Le parti facoltative del controller, in un ordine qualunque.
const ML: usize = 0xC00;
const PP: usize = 0x800;
const SPIB: usize = 0x700;

/// Un firmware con tre moduli: il secondo copia. 96 e 192 fotogrammi per blocco costano diverso.
fn firmware() -> Vec<u8> {
    let at = 0x400;
    let mut f = vec![0u8; at + 0x4F00];
    let mut put = |o: usize, v: u32| f[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put(0, 0x3145_4124);
    put(4, at as u32);
    let head = at + 0x2000;
    put(head, 0x314D_4124);
    put(head + 4, 64);
    put(head + 36, 3);
    let list = head + 64;
    put(list + 116 + 68, 1 | 2 << 16);
    for (i, (block, cycles)) in [(1, 1), (0x180, 777), (0x300, 888)].into_iter().enumerate() {
        let c = list + 3 * 116 + 44 * i;
        put(c + 24, block);
        put(c + 28, block);
        put(c + 36, cycles);
    }
    f[list + 116 + 12..][..16].copy_from_slice(&0xDA9D_2FE8_A21F_3C94_4A83_CA12_9BA0_0C83u128.to_le_bytes());
    for (i, b) in f.iter_mut().enumerate().skip(at + 0x3000) {
        *b = (i * 7) as u8;
    }
    f
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Rom {
    Off,
    /// Ha letto la richiesta: risponde a quest'ora.
    Asked(u64, u32),
    Ready(u32),
    /// Il firmware sta entrando, e a quest'ora parte.
    Filling(u64, u32),
    Running,
}

#[derive(Default)]
struct Chain {
    state: u32,
    module: Option<Vec<u32>>,
}

struct Model {
    gen: Gen,
    /// Flussi d'uscita del controller.
    outs: usize,
    now: u64,
    hda: HashMap<usize, u32>,
    dsp: HashMap<usize, u32>,
    pci: HashMap<u8, u32>,
    pages: Vec<Vec<u64>>,
    code: Vec<u8>,
    // Codec.
    rp: usize,
    said: Vec<u32>,
    /// Quando è partito ogni flusso.
    started: HashMap<usize, u64>,
    /// Quando un'alimentazione è stata chiesta: finché balla la risposta non vale.
    asked: HashMap<usize, u64>,
    rom: Rom,
    /// Messaggi del DSP non ancora consegnati; e se aspetta la conferma dell'ultimo.
    out: VecDeque<u32>,
    unread: bool,
    chains: HashMap<u32, Chain>,
    bound: bool,
    /// Fotogrammi già scritti nell'anello, e da quando.
    flowing: Option<u64>,
    wrote: u64,
    /// Guasti da provare: la ROM non risponde, il firmware non parte.
    deaf: bool,
    stuck: bool,
    log: Vec<&'static str>,
}

impl Model {
    fn new(gen: Gen) -> Model {
        Model {
            gen, outs: 9, now: 0, hda: HashMap::from([(0x1030, 1 << 13), (0x1048, 0x9A)]), dsp: HashMap::new(), pci: HashMap::from([(0x48, 0x42), (0x44, 0x100)]), pages: vec![], code: vec![], rp: 0, said: vec![],
            started: HashMap::new(), asked: HashMap::new(), rom: Rom::Off, out: VecDeque::new(), unread: false, chains: HashMap::new(), bound: false, flowing: None, wrote: 0, deaf: false, stuck: false, log: vec![],
        }
    }
    fn old(&self) -> bool {
        self.gen == Gen::Cavs25
    }
    fn h(&self, o: usize) -> u32 {
        *self.hda.get(&o).unwrap_or(&0)
    }
    fn d(&self, o: usize) -> u32 {
        *self.dsp.get(&o).unwrap_or(&0)
    }
    /// Messaggi al computer, dal computer, casella.
    fn doors(&self) -> ([usize; 3], [usize; 3], usize) {
        if self.old() { ([0xC0, 0xC4, 0xC8], [0xD0, 0xD4, 0xD8], 0xA_0000) } else { ([0x7_3200, 0x7_3204, 0x7_3300], [0x7_3210, 0x7_3214, 0x7_3380], 0x18_8000) }
    }
    /// Un flusso staccato dal codec, che gira.
    fn dsp_stream(&self, i: usize) -> bool {
        let pp = self.h(PP + 4);
        self.h(8) & 1 == 1 && pp >> 30 & 1 == 1 && pp >> i & 1 == 1 && self.started.contains_key(&(0x80 + 0x20 * i))
    }
    /// Byte per fotogramma di un flusso.
    fn frame(&self, sd: usize) -> u64 {
        let w = self.h(sd + 0x12) as u64;
        (w % 16 + 1) * if w >> 4 & 7 == 1 { 2 } else { 4 }
    }
    /// Risposta di un'alimentazione: per un po' balla, poi vale ciò che si è chiesto.
    fn settled(&self, at: usize, on: bool) -> bool {
        match self.asked.get(&at).map_or(1000, |t| self.now - t) {
            0..200 => on,
            200..700 => !on,
            _ => on,
        }
    }
    /// Il blocco del DSP risponde solo da acceso.
    fn awake(&self, at: usize) -> bool {
        let gate = if self.gen == Gen::Ace3 { 0x1D20 } else { 0x1D18 };
        self.old() || at < 0x2000 || self.d(0x1000) >> 16 & 1 == 1 && self.settled(0x1000, true) && self.d(gate) & 1 == 1 && self.settled(gate, true)
    }
    fn memory(&self, at: u64, n: usize) -> &mut [u8] {
        let at = at as usize;
        assert!(self.pages.iter().any(|p| (p.as_ptr() as usize..=p.as_ptr() as usize + 8 * p.len()).contains(&(at + n)) && at >= p.as_ptr() as usize), "la scheda esce dalla memoria");
        // SAFETY: dentro una pagina data da `dma`, che resta fino alla fine della prova.
        unsafe { std::slice::from_raw_parts_mut(at as *mut u8, n) }
    }
    /// I pezzi di memoria di un flusso.
    fn pieces(&self, i: usize) -> Vec<&mut [u8]> {
        let sd = 0x80 + 0x20 * i;
        let list = self.h(sd + 0x18) as u64 | (self.h(sd + 0x1C) as u64) << 32;
        let v: Vec<_> = (0..=self.h(sd + 0xC) as u64).map(|k| {
            let e = self.memory(list + 16 * k, 16);
            let w = |i: usize| u32::from_le_bytes(e[i..i + 4].try_into().unwrap());
            self.memory(w(0) as u64 | (w(4) as u64) << 32, w(8) as usize)
        }).collect();
        assert!(v.len() >= 2 && v.iter().map(|p| p.len()).sum::<usize>() == self.h(sd + 8) as usize, "lunghezza dell'anello");
        v
    }

    /// Fa passare il tempo dentro il DSP.
    fn run(&mut self) {
        let (from, to, _) = self.doors();
        let lit = if self.old() { self.d(4) & 0x0001_0101 == 1 << 16 } else { self.d(0x17_8D04) & 1 == 1 && self.d(0x17_8D04) >> 24 & 3 == 2 };
        if !lit {
            if self.rom != Rom::Off {
                (self.rom, self.unread, self.bound, self.flowing) = (Rom::Off, false, false, None);
                self.out.clear();
                self.chains.clear();
                [from[0], to[1], to[0]].iter().for_each(|r| _ = self.dsp.remove(r));
            }
            return;
        }
        let state = |m: &mut Model, v: u32| m.dsp.insert(if m.old() { 0x8_0000 } else if m.gen == Gen::Ace1 { 0x16_3200 } else { 0x16_0200 }, 0x5A00_0000 | v);
        match self.rom {
            Rom::Off if !self.deaf => {
                let ask = self.d(to[0]);
                assert_eq!(ask & !(15 << 9), FULL | 0x0100_4000, "la ROM non trova la richiesta");
                if self.old() {
                    assert!(self.pci[&0x48] & 2 == 0 && self.pci[&0x44] & 4 == 4 && self.h(0x1030) >> 13 & 1 == 0, "parte col risparmio di energia acceso");
                    assert!((0..3).all(|i| self.d(0x1_0004 + 0x1000 * i) & 0x0300_0000 == 0x0300_0000));
                }
                self.rom = Rom::Asked(self.now + 3000, ask >> 9 & 15);
            }
            Rom::Asked(t, tag) if self.now > t => {
                self.dsp.insert(to[1], FULL);
                self.dsp.insert(to[0], 0);
                self.rom = Rom::Ready(tag);
            }
            // Pronta solo dopo che si è letta la sua risposta.
            Rom::Ready(tag) if self.d(to[1]) & FULL == 0 => {
                state(self, 1);
                let i = INPUTS + tag as usize;
                if self.dsp_stream(i) {
                    let size = self.h(0x80 + 0x20 * i + 8);
                    assert_eq!((self.h(0x80 + 0x20 * i + 0x12), self.h(0x80 + 0x20 * i + 2) >> 4), (0x40, tag + 1), "formato e numero del flusso");
                    assert_eq!((self.h(SPIB + 4), self.h(SPIB + 8 + 8 * i)), (1 << i, size), "limite del flusso");
                    let got = self.pieces(i).concat();
                    assert!(got.len().is_multiple_of(4096) && got[..self.code.len()] == self.code[..], "il firmware non è lui");
                    self.rom = Rom::Filling(self.now + 30_000, tag);
                }
            }
            Rom::Filling(t, tag) => {
                let spare = 0x80 + 0x20 * (INPUTS - 1);
                let steady = self.dsp_stream(INPUTS - 1) && self.h(spare + 8) == 4096 && self.h(0x1048) & 0x3F == 95 & 0x3F;
                assert!(self.stuck || !self.old() || steady, "manca il flusso che tiene su l'alimentazione");
                assert!(self.stuck || self.dsp_stream(INPUTS + tag as usize), "firmware interrotto a metà");
                if self.now > t && !self.stuck {
                    state(self, 5);
                    self.rom = Rom::Running;
                    self.out.push_back(27 << 24 | 8 << 16);
                }
            }
            _ => {}
        }
        if self.rom == Rom::Running && !self.unread && self.d(from[0]) & FULL == 0 {
            if let Some(m) = self.out.pop_front() {
                self.unread = true;
                self.dsp.insert(from[0], m | FULL);
                self.dsp.insert(from[1], if self.old() { 0 } else { FULL });
            }
        }
        self.flow();
    }

    /// I microfoni: un seno piano su un fondo fisso, un millesimo di secondo per volta.
    fn flow(&mut self) {
        let ear = INPUTS - 1;
        let live = self.bound && (0..2).all(|n| self.chains.get(&n).is_some_and(|c| c.state == 4)) && self.dsp_stream(ear);
        if !live {
            self.flowing = None;
            return;
        }
        let since = *self.flowing.get_or_insert(self.now);
        let frame = self.frame(0x80 + 0x20 * ear) as usize;
        let ch = self.h(0x80 + 0x20 * ear + 0x12) as usize % 16 + 1;
        let wide = frame == 4 * ch;
        assert_eq!(self.chains[&0].module.as_ref().unwrap()[1] as usize, 48 * frame, "il flusso ha un altro formato");
        while self.wrote < (self.now - since) / 1000 * 48 {
            let size = self.h(0x80 + 0x20 * ear + 8) as usize;
            let mut at = self.wrote as usize * frame % size;
            let v = 0.05 + 0.02 * (self.wrote as f64 * std::f64::consts::TAU / 48.0).sin();
            let b = ((v * 2f64.powi(31)) as i32).to_le_bytes();
            let mut ring = self.pieces(ear);
            let half = ring[0].len();
            for _ in 0..ch {
                let s = if wide { &b[..] } else { &b[2..] };
                ring[at / half][at % half..][..s.len()].copy_from_slice(s);
                at += s.len();
            }
            self.wrote += 1;
        }
    }

    /// Un messaggio del computer al firmware. Ritorna l'esito.
    fn obey(&mut self, m: u32, more: u32, mail: &[u32]) -> u32 {
        let (n, id) = (m >> 16 & 0xFF, m & 0xFFFF);
        match (m >> 30 & 1, m >> 24 & 0x1F) {
            (0, 17) => {
                if self.chains.contains_key(&n) {
                    return 11;
                }
                self.log.push("catena");
                self.chains.insert(n, Chain { state: m & 0x7FF, ..Chain::default() }); // per ora le pagine
                0
            }
            (0, 18) if self.chains.get(&n).is_some_and(|c| c.state < 3) => {
                self.log.push("via");
                self.chains.remove(&n);
                0
            }
            (0, 19) => {
                let dai = n == 1;
                let sink = self.chains.get(&0).map_or(0, |c| c.state);
                let mics_ok = self.mics_wired();
                let Some(c) = self.chains.get_mut(&n) else { return 12 };
                let ok = match m & 0xFFFF {
                    3 => c.module.is_some(),
                    4 => c.state == 3 && (!dai || sink == 4 && mics_ok),
                    2 => c.state == 3,
                    _ => false,
                };
                if !ok {
                    return 13;
                }
                c.state = m & 0xFFFF;
                0
            }
            (1, 0) => {
                assert_eq!(id, 1, "non è il copiatore");
                let (len, on) = (more as usize & 0xFFFF, more >> 16 & 0xFF);
                let p = &mail[..len];
                let (block, ch) = (p[1], p[9] & 0xFF);
                assert_eq!((p[2], p[3], &p[4..10]), (block, 1, &p[10..16]));
                assert_eq!((p[4], p[8], p[9] >> 8), (48_000, 0, 0x100 | p[5]));
                assert_eq!(block, 48 * ch * p[5] / 8);
                assert_eq!((p[6], p[7]), match ch { 2 => (0xFFFF_FF10, 1), 4 => (0xFFFF_3210, 4), _ => panic!() });
                assert_eq!(p[0], match block { 0x180 => 777, 0x300 => 888, _ => 0 }, "cicli");
                assert_eq!((p[16], p[18], p[19] as usize, len), (0, 4 * block, len - 20, len));
                assert!(self.chains[&on].state * 4096 >= 697 + 8 * (128 + block.next_multiple_of(64)), "catena troppo piccola");
                match p[17] >> 8 {
                    1 => assert_eq!((p[17] & 0xFF, len), (INPUTS as u32 - 1, 20), "flusso verso il computer"),
                    0xB => {
                        assert_eq!((p[17] & 0xFF, &p[20..25]), (0, &SETUP[..]), "microfoni");
                        let tag = INPUTS as u32;
                        if self.gen >= Gen::Ace2 {
                            assert_eq!((len, &p[25..31]), (64, &[0x1000, 148, 0x0101, tag - 1, tag, 1][..]), "flusso dal collegamento");
                        } else {
                            assert_eq!(len, 25);
                        }
                    }
                    n => panic!("collegamento {n:x}"),
                }
                let c = self.chains.get_mut(&on).unwrap();
                assert!(c.module.is_none() && n == on);
                (c.module, c.state) = (Some(p.to_vec()), 2);
                0
            }
            (1, 5) => {
                assert_eq!((n, id, more), (1, 1, 1), "dai microfoni al computer");
                self.bound = self.chains.values().filter(|c| c.module.is_some()).count() == 2 && !self.bound;
                !self.bound as u32
            }
            (1, 6) if self.bound => {
                assert!(self.chains.values().all(|c| c.state == 2), "separati in corsa");
                self.bound = false;
                0
            }
            _ => 9,
        }
    }

    /// Dai Core Ultra 200 V: i microfoni sono lasciati al DSP e il loro flusso gira già.
    fn mics_wired(&self) -> bool {
        let far = PP + 0x10 + 0x10 * (INPUTS + self.outs + INPUTS - 1);
        let ch = self.chains.get(&1).and_then(|c| c.module.as_ref()).map_or(0, |m| m[9]);
        let link = if ch >> 8 & 0xFF == 16 { ch % 256 / 2 } else { ch % 256 };
        self.gen < Gen::Ace2 || self.h(ML + 0xC4) >> 4 & 1 == 1 && self.h(far) == (INPUTS as u32) << 20 | 2 && self.h(far + 4) == 4 << 4 | (link - 1)
    }

    fn codec(&mut self, v: u32) -> u32 {
        let (nid, v) = (v >> 20 & 0x7F, v & 0xF_FFFF);
        match (nid, v) {
            (0, 0xF_0000) => 0x10EC_0287,
            (0, 0xF_0004) => 0x0001_0001,
            (1, 0xF_0005) => 1,
            (1, 0xF_0004) => 0x0002_0004,
            (_, 0xF_000A) => 0x000E_0560,
            // Due convertitori: uno per gli altoparlanti, uno per le cuffie.
            (2 | 4, 0xF_0009) => 0x0000_0411,
            (3 | 5, 0xF_0009) => 0x0040_0181,
            (3 | 5, 0xF_000C) => 0x10,
            (3 | 5, 0xF_000E) => 1,
            (3 | 5, 0xF_0200) => nid - 1,
            (3, 0xF_1C00) => 0x9017_0110,
            (5, 0xF_1C00) => 0x0321_1020,
            _ => {
                self.said.push(nid << 20 | v);
                0
            }
        }
    }

    fn s3(&mut self) {
        assert!(self.chains.is_empty() && self.started.is_empty(), "si dorme coi flussi accesi");
        (self.hda, self.started, self.rp) = (HashMap::from([(0x1030, 1 << 13), (0x1048, 0x9A)]), HashMap::new(), 0);
        self.dsp.clear();
        (self.rom, self.unread, self.flowing, self.wrote) = (Rom::Off, false, None, 0);
        self.out.clear();
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Model>>);
struct Ctl(Fake);
struct Dsp(Fake);

impl Fake {
    fn m(&self) -> std::sync::MutexGuard<'_, Model> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn later(&self, us: u64) {
        self.m().now += us;
    }
}

impl Bus for Ctl {
    fn read(&self, off: usize, size: u8) -> u32 {
        let mut m = self.0.m();
        m.now += 1;
        m.run();
        let awake = m.h(8) & 1 == 1;
        match off {
            0 => (m.outs << 12 | INPUTS << 8 | 1) as u32,
            3 => 1,
            // La catena si vede solo a controller acceso.
            0x14 => if awake { ML as u32 } else { 0 },
            ML => 2 << 16 | PP as u32,
            PP => 3 << 16 | SPIB as u32,
            SPIB => 4 << 16 | 0x500,
            0x500 => 1 << 16,
            // Collegamenti: codec, SoundWire, microfoni.
            0xC04 => 2,
            0xC80 => 1 << 28,
            0xCC0 => 1 << 28 | (m.gen >= Gen::Ace2) as u32 * (1 << 26),
            0xCE0 => 0xC100_0000,
            0x0E => 1,
            0x58 => m.rp as u32,
            0x5C => m.h(0x5C) & 1,
            _ if (0x80..0x80 + 0x20 * 16).contains(&off) && off % 0x20 == 4 => {
                // Un flusso staccato dal codec qui non dice dov'è.
                let coupled = m.h(PP + 4) >> ((off - 0x80) / 0x20) & 1 == 0;
                let t = m.started.get(&(off - 4)).filter(|_| coupled).map_or(0, |t| m.now - t);
                let f = m.h(off + 0xE) as u64;
                let hz = if f >> 14 & 1 == 1 { 44_100 } else { 48_000 } * ((f >> 11 & 7) + 1) / ((f >> 8 & 7) + 1);
                (t * hz / 1_000_000 * m.frame(off - 4) / 64 * 64 % m.h(off + 4).max(1) as u64) as u32
            }
            _ if (0x1084..0x1084 + 0x200).contains(&off) && (off - 0x1084).is_multiple_of(0x20) => {
                let i = (off - 0x1084) / 0x20;
                let sd = 0x80 + 0x20 * i;
                if i == INPUTS - 1 && m.flowing.is_some() { (m.wrote * m.frame(sd) % m.h(sd + 8) as u64) as u32 } else { 0 }
            }
            _ => m.h(off) & if size == 1 { 0xFF } else { !0 },
        }
    }
    fn write(&self, off: usize, size: u8, v: u32) {
        let mut m = self.0.m();
        if size == 2 && off >= PP && off & 3 == 0 && m.gen < Gen::Ace2 {
            panic!("registro a 16 bit che non c'è");
        }
        if off == 8 {
            assert_eq!(m.pci[&0x48] & 0x40, 0, "reset con l'orologio che può fermarsi");
            if v & 1 == 0 {
                for i in 0..3 {
                    m.hda.remove(&(ML + 0x44 + 0x40 * i));
                }
                m.hda.retain(|o, _| *o < PP || *o >= ML);
                m.started.clear();
            }
        }
        m.hda.insert(off, v);
        if off == 0x48 && v != 0 {
            let base = m.h(0x40) as u64 | (m.h(0x44) as u64) << 32;
            let cmd = u32::from_le_bytes(m.memory(base + 4 * v as u64, 4).try_into().unwrap());
            let a = m.codec(cmd);
            m.rp = (m.rp + 1) % 256;
            let at = base + 2048 + 8 * m.rp as u64;
            m.memory(at, 8).copy_from_slice(&(a as u64).to_le_bytes());
        }
        if (0x80..0x80 + 0x20 * 16).contains(&off) && off.is_multiple_of(0x20) {
            if v & 2 == 0 {
                m.started.remove(&off);
            } else {
                let i = (off - 0x80) / 0x20;
                assert!(m.h(off + 2) >> 4 != 0, "flusso senza numero");
                if m.h(PP + 4) >> i & 1 == 1 && i == INPUTS - 1 {
                    m.wrote = 0;
                }
                let now = m.now;
                m.started.insert(off, now);
            }
        }
        m.run();
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        let mut m = self.0.m();
        m.pages.push(vec![0; bytes / 8 + 16]);
        let at = (m.pages.last().unwrap().as_ptr() as usize).next_multiple_of(128);
        Some(Mem { at, bus: at as u64, len: bytes })
    }
    fn free(&mut self, g: Mem) {
        let m = self.0.m();
        for sd in m.started.keys() {
            let list = m.h(sd + 0x18) as u64 | (m.h(sd + 0x1C) as u64) << 32;
            let at = u32::from_le_bytes(m.memory(list, 4).try_into().unwrap());
            assert_ne!(at, g.bus as u32, "memoria resa mentre la scheda la usa");
        }
    }
    fn now_us(&self) -> u64 {
        let mut m = self.0.m();
        m.now += 1;
        m.now
    }
}

impl Bus for Dsp {
    fn read(&self, off: usize, _: u8) -> u32 {
        let mut m = self.0.m();
        m.now += 1;
        m.run();
        if !m.awake(off) {
            return !0;
        }
        let v = m.d(off);
        match off {
            // Il reset del nucleo ci mette un po' a farsi vedere.
            4 if m.old() => (v ^ m.asked.get(&4).is_some_and(|t| m.now - t < 100) as u32) & !(1 << 24) | (v >> 16 & 1) << 24,
            0x1000 if !m.old() => v & !(1 << 24) | (m.settled(off, v >> 16 & 1 == 1) as u32) << 24,
            0x17_8D04 => v & !(1 << 8) | (m.settled(off, v & 1 == 1) as u32) << 8,
            0x1D1C if m.gen != Gen::Ace3 => m.settled(0x1D18, m.d(0x1D18) & 1 == 1) as u32,
            0x1D24 if m.gen == Gen::Ace3 => m.settled(0x1D20, m.d(0x1D20) & 1 == 1) as u32,
            _ => v,
        }
    }
    fn write(&self, off: usize, size: u8, v: u32) {
        let mut m = self.0.m();
        assert!(size == 4 && m.awake(off), "scritto a {off:x} col DSP spento");
        let (from, to, mail) = m.doors();
        if off == 4 && m.old() {
            let (was, now) = (m.d(4), m.now);
            if (was ^ v) & 1 == 1 {
                m.asked.insert(4, now);
            }
            let slow = m.asked.get(&4).is_some_and(|t| now - t < 100);
            assert!(!(slow && (was ^ v) & 0x1_0100 != 0), "il nucleo non ha ancora finito il reset");
        }
        if [0x1000, 0x1D18, 0x1D20, 0x17_8D04].contains(&off) && !m.old() {
            let bit = if off == 0x1000 { 1 << 16 } else { 1 };
            if (m.d(off) ^ v) & bit != 0 {
                let now = m.now;
                m.asked.insert(off, now);
                if v & bit == 0 && off == 0x1000 {
                    assert!(m.d(0x17_8D04) & 1 == 0, "blocco spento prima del nucleo");
                    m.dsp.clear();
                }
            }
        }
        if off == from[0] || off == to[1] {
            // Questi si azzerano scrivendoci 1.
            let left = m.d(off) & !(v & FULL);
            m.dsp.insert(off, left);
        } else if off == from[1] {
            assert_eq!(m.d(from[0]) & FULL, 0, "conferma prima di aver letto");
            if v & FULL == if m.old() { FULL } else { 0 } {
                m.unread = false;
            }
            m.dsp.insert(off, 0);
        } else if off == to[0] && m.rom == Rom::Running && v & FULL != 0 {
            assert!(m.d(to[0]) & FULL == 0 && m.d(to[1]) & FULL == 0, "messaggio sopra un altro");
            let body: Vec<u32> = (0..1024).map(|i| m.d(mail + 4 * i)).collect();
            let more = m.d(to[2]);
            let r = m.obey(v & !FULL, more, &body);
            m.dsp.insert(to[1], FULL);
            m.out.push_back(v & 0x5F00_0000 | 1 << 29 | r);
        } else {
            m.dsp.insert(off, v);
        }
        m.run();
    }
    fn dma(&mut self, _: usize) -> Option<Mem> {
        None
    }
    fn free(&mut self, _: Mem) {}
    fn now_us(&self) -> u64 {
        let mut m = self.0.m();
        m.now += 1;
        m.now
    }
}

const ALL: [Gen; 4] = [Gen::Cavs25, Gen::Ace1, Gen::Ace2, Gen::Ace3];

fn build(gen: Gen, ch: u8, bits: u8, spoil: impl Fn(&mut Model)) -> (Fake, Box<dyn Card>) {
    let mut model = Model::new(gen);
    spoil(&mut model);
    let fw = firmware();
    model.code = fw[0x400..].to_vec();
    let f = Fake(Arc::new(Mutex::new(model)));
    let g = f.clone();
    let pci = Box::new(move |r: u8, off: u32, on: u32| {
        let mut m = g.m();
        let v = m.pci[&r] & !off | on;
        m.pci.insert(r, v);
    });
    let mics = Mics { ch, bits, index: 0, setup: SETUP.to_vec() };
    let c = card(Box::new(Ctl(f.clone())), Kit { gen, dsp: Box::new(Dsp(f.clone())), pci, firmware: fw, mics }).expect("scheda");
    (f, c)
}

/// Aspetta che il microfono ci sia.
fn ready(f: &Fake, c: &mut dyn Card) -> bool {
    (0..60).any(|_| {
        f.later(100_000);
        c.poll() && c.ports().last().unwrap().plugged
    })
}

/// Dopo la partenza tutto torna com'era: energia, limiti, flussi.
fn tidy(f: &Fake) {
    let m = f.m();
    assert_eq!((m.pci[&0x48], m.pci[&0x44]), (0x42, 0x100));
    assert_eq!((m.h(0x1030) >> 13 & 1, m.h(0x1048), m.h(SPIB + 4)), (1, 0x9A, 0));
    assert!(m.h(PP + 4) & 0xFFFF == 0 && m.started.is_empty(), "flussi ancora del DSP");
}

#[test]
fn parte_su_ogni_generazione() {
    for gen in ALL {
        let (f, mut c) = build(gen, 2, 32, |_| ());
        let got: Vec<_> = c.ports().iter().map(|p| (p.input, p.kind, p.plugged)).collect();
        assert_eq!(got, [(false, Kind::Speaker, true), (false, Kind::Headphones, true), (true, Kind::Mic, false)], "{gen:?}: il microfono c'è ma non è pronto");
        let cfg = c.fit(2, Config::new(44_100, 1, Fmt::S16)).unwrap();
        assert_eq!(cfg, Config::new(48_000, 2, Fmt::S32));
        assert!(c.open(2, cfg).is_err(), "prima del tempo");
        // Intanto gli altoparlanti suonano.
        c.open(0, Config::new(48_000, 2, Fmt::S16)).unwrap();
        assert!(ready(&f, &mut *c), "{gen:?}");
        c.close(0);
        tidy(&f);
        assert_eq!(c.name(), "Realtek ALC287");
    }
}

/// La stessa prova di ogni scheda, su altoparlanti e microfono, con ogni forma dei microfoni.
#[test]
fn passa_la_prova_dei_driver() {
    for (gen, ch, bits) in ALL.into_iter().flat_map(|g| [(g, 2, 32), (g, 4, 32), (g, 2, 16)]) {
        let (f, mut c) = build(gen, ch, bits, |_| ());
        assert!(ready(&f, &mut *c));
        for port in [2, 0, 2] {
            let clock = || f.m().now;
            let r = haudio::conform::run(&mut *c, port, 20, &clock).unwrap_or_else(|e| panic!("{gen:?} {ch} {bits}: {e:?}"));
            assert!(r.tried >= 1 && r.ppm < 10_000, "{r:?}");
        }
        tidy(&f);
        assert!(f.m().chains.is_empty() && !f.m().bound, "il DSP resta vuoto");
    }
}

/// Dal microfono a chi registra: via il fondo, dieci volte più forte. Poi la macchina dorme e si sveglia, e chi ascoltava riprende.
#[test]
fn registra_e_riprende_dopo_il_sonno() {
    for gen in ALL {
        let (f, c) = build(gen, 2, 32, |_| ());
        let mut e = Engine::new();
        e.add_card(c);
        for _ in 0..10 {
            f.later(100_000);
            e.rest();
        }
        let pipe = Pipe::new(48_000 * 4);
        e.attach(1, To::In, Config::new(48_000, 1, Fmt::S32), Source::Pipe(pipe.clone())).unwrap();
        for round in ["prima", "dopo il sonno"] {
            for i in 0..600 {
                f.later(1000);
                e.tick(1000);
                if i % 10 == 0 {
                    e.rest();
                }
                if i == 400 {
                    pipe.clear();
                }
            }
            let mut b = vec![0; 4800 * 4];
            assert_eq!(pipe.read(&mut b), b.len(), "{gen:?} {round}");
            let mut v = vec![0; 4800];
            Fmt::S32.read(&b, &mut v);
            let x: Vec<f64> = v.iter().map(|v| *v as f64 / 2f64.powi(31)).collect();
            let mean = x.iter().sum::<f64>() / 4800.0;
            let rms = (x.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / 4800.0).sqrt();
            assert!(mean.abs() < 0.002, "{gen:?} {round}: fondo {mean}");
            assert!((rms - 0.2 / 2f64.sqrt()).abs() < 0.002, "{gen:?} {round}: volume {rms}");
            e.sleep();
            f.m().s3();
            e.wake();
        }
    }
}

/// Il flusso che porta il firmware non è di nessun altro, anche quando i flussi sono pochi.
#[test]
fn pochi_flussi() {
    let c48 = Config::new(48_000, 2, Fmt::S16);
    for gen in ALL {
        let (f, mut c) = build(gen, 2, 32, |m| m.outs = 2);
        c.open(0, c48).unwrap();
        assert!(c.open(1, c48).is_err(), "{gen:?}");
        assert!(ready(&f, &mut *c), "{gen:?}");
        // Con uno solo non c'è posto per il DSP.
        assert_eq!(build(gen, 2, 32, |m| m.outs = 1).1.ports().len(), 2);
    }
}

/// Se la ROM tace, o il firmware non entra, restano gli altoparlanti e tutto torna com'era.
#[test]
fn senza_dsp_restano_i_codec() {
    for gen in ALL {
        let (f, mut c) = build(gen, 2, 32, |m| m.deaf = true);
        assert_eq!(c.ports().len(), 2, "{gen:?}");
        assert_eq!(f.m().h(PP + 4), 0);
        tidy(&f);
        c.open(0, Config::new(48_000, 2, Fmt::S16)).unwrap();
        let (f, mut c) = build(gen, 2, 32, |m| m.stuck = true);
        assert!(!ready(&f, &mut *c), "{gen:?}");
        tidy(&f);
        c.open(0, Config::new(48_000, 2, Fmt::S16)).unwrap();
        f.later(5000);
        assert!(c.pos(0).unwrap() > 100);
    }
}

/// Il firmware cade mentre si registra: il microfono sparisce, il resto va avanti, nessuno aspetta.
#[test]
fn il_firmware_che_cade() {
    for gen in ALL {
        let (f, mut c) = build(gen, 2, 32, |_| ());
        assert!(ready(&f, &mut *c));
        c.open(2, c.ports()[2].fit(Config::new(48_000, 2, Fmt::S32)).unwrap()).unwrap();
        f.m().out.push_back(27 << 24 | 10 << 16);
        f.later(1000);
        assert!(c.poll() && !c.ports()[2].plugged, "{gen:?}");
        let t = f.m().now;
        c.close(2);
        assert!(f.m().now - t < 100_000, "{gen:?}: chi chiude non aspetta un morto");
        tidy(&f);
        c.open(0, Config::new(48_000, 2, Fmt::S16)).unwrap();
    }
}

/// Un file sbagliato, o tagliato in un punto qualunque, non ferma il resto.
#[test]
fn firmware_rotto() {
    let (whole, mics) = (firmware(), Mics { ch: 2, bits: 32, index: 0, setup: SETUP.to_vec() });
    for n in [0, 3, 8, 0x400, 0x2400, 0x2424, 0x2440, 0x24F0] {
        let f = Fake(Arc::new(Mutex::new(Model { deaf: true, ..Model::new(Gen::Ace1) })));
        f.m().pci.insert(0x48, 0);
        let kit = Kit { gen: Gen::Ace1, dsp: Box::new(Dsp(f.clone())), pci: Box::new(|_, _, _| ()), firmware: whole[..n].to_vec(), mics: mics.clone() };
        assert_eq!(card(Box::new(Ctl(f)), kit).unwrap().ports().len(), 2, "{n}");
    }
}
