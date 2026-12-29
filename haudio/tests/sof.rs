//! Il DSP dei portatili Intel contro uno finto: controller HDA con un codec da due altoparlanti, ROM, firmware che risponde ai
//! messaggi, microfoni digitali, chip sul bus SoundWire. È severo dove lo è quello vero (l'ordine dell'accensione, il risparmio di energia, le conferme) e
//! diverso per ogni generazione; prima dell'undicesima il firmware parla un'altra lingua (IPC3). I fatti vengono da Linux `sound/soc/sof/intel`.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use haudio::engine::*;
use haudio::fmt::Fmt;
use haudio::hal::{Bus, Card, Config, Kind, Mem};
use haudio::nhlt::Mics;
use haudio::pipe::Pipe;
use haudio::sdw::Line;
use haudio::sof::{card, Gen, Kit};

mod soundwire;
use soundwire::{Chip, Crystal, Wire};

thread_local! {
    /// Ciò che il driver scrive nel registro del sistema.
    static SAID: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
}

const INPUTS: usize = 7;
const FULL: u32 = 1 << 31;
/// Le regolazioni dei microfoni: il DSP deve riceverle intatte.
const SETUP: [u32; 5] = [1, 0xFFFF_3210, 3, 0x0038_0003, 0x1234_5678];

// Le parti facoltative del controller, in un ordine qualunque.
const ML: usize = 0xC00;
/// Nell'elenco dei collegamenti: prima i microfoni, poi SoundWire (e i registri che contano).
const DM: usize = 0xC80;
const DM20: usize = DM + 0x20;
const SW: usize = 0xCC0;
const SW4: usize = SW + 4;
const SW1C: usize = SW + 0x1C;
const PP: usize = 0x800;
const SPIB: usize = 0x700;

/// Un firmware con tre moduli: il secondo copia. 96 e 192 fotogrammi per blocco costano diverso. Nella lingua di prima il file dice
/// solo quanto è lunga la sua intestazione.
fn firmware(gen: Gen) -> Vec<u8> {
    if gen < Gen::Cavs25 {
        let mut f = [&0x6E61_4D58u32.to_le_bytes()[..], &0x400u32.to_le_bytes(), &[0; 0x3F8], b"$CPD"].concat();
        f.extend((0..0x4EFCu32).map(|i| (i * 7) as u8));
        return f;
    }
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

/// La lingua di prima: i pezzi che ci sono (numero e genere: 16 è la catena), come sono uniti, le coppie di microfoni regolate, e a che
/// punto è il flusso: 0 niente, 1 catena completa, 2 pronto, 3 va. Poi il flusso del controller.
#[derive(Default)]
struct Old {
    parts: HashMap<u32, u32>,
    links: Vec<(u32, u32)>,
    pairs: u32,
    stage: u8,
    index: usize,
    /// La risposta pronta, e da quando.
    reply: Option<(u64, i32)>,
}

struct Model {
    gen: Gen,
    was: Old,
    /// I bit dei nuclei cambiati da poco: si vedono dopo un po'.
    flip: u32,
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
    /// Da una catena a un'altra.
    bound: Vec<(u32, u32)>,
    /// Da quando si muove il suono di una coppia di catene, e quanti fotogrammi sono passati in ogni flusso.
    flowing: HashMap<u32, u64>,
    passed: HashMap<usize, u64>,
    wire: Wire,
    /// Guasti da provare: la ROM non risponde, il firmware non parte.
    deaf: bool,
    /// Niente codec HDA: come i portatili che hanno solo SoundWire.
    bare: bool,
    stuck: bool,
    /// Il firmware cade invece di presentarsi, o al primo messaggio; o rifiuta un messaggio (quanti ne passano prima).
    sick: bool,
    fragile: bool,
    refuse: Option<u32>,
    log: Vec<&'static str>,
}

impl Model {
    fn new(gen: Gen) -> Model {
        // Chi c'era prima ha lasciato un messaggio.
        let stale = if gen <= Gen::Cavs25 { HashMap::from([(0xC0, FULL | 0x1234)]) } else { HashMap::new() };
        Model {
            gen, was: Old::default(), flip: 0, outs: 9, now: 0, hda: HashMap::from([(0x1030, 1 << 13), (0x1048, 0x9A)]), dsp: stale, pci: HashMap::from([(0x48, 0x42), (0x44, 0x100)]), pages: vec![], code: vec![], rp: 0, said: vec![],
            started: HashMap::new(), asked: HashMap::new(), rom: Rom::Off, out: VecDeque::new(), unread: false, chains: HashMap::new(), bound: vec![], flowing: HashMap::new(), passed: HashMap::new(), wire: Wire::new(gen), deaf: false, bare: false, stuck: false, sick: false, fragile: false, refuse: None, log: vec![],
        }
    }
    fn old(&self) -> bool {
        self.gen <= Gen::Cavs25
    }
    fn elder(&self) -> bool {
        self.gen < Gen::Cavs25
    }
    /// I nuclei che hanno finito di accendersi: il primo è il più svelto.
    fn lit(&self) -> u32 {
        match self.asked.get(&5).map_or(1000, |t| self.now - t) { 0..50 => 0, 50..300 => 1, _ => 15 }
    }
    /// I nuclei comandati dal computer.
    fn cores(&self) -> u32 {
        match self.gen { Gen::Cavs18 | Gen::Cavs20 => 15, Gen::Cavs20n => 3, _ => 1 }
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
                (self.rom, self.unread) = (Rom::Off, false);
                self.bound.clear();
                self.flowing.clear();
                self.out.clear();
                self.chains.clear();
                self.was = Old::default();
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
                    let cores = self.cores();
                    assert!(self.lit() & cores == cores, "la ROM parte prima che i nuclei siano accesi");
                    assert_eq!((self.d(4) >> 16 & 15, self.d(4) & 15, self.d(4) >> 8 & 15), (cores, cores & !1, cores & !1), "i nuclei per la ROM");
                    let serial = if matches!(self.gen, Gen::Cavs20 | Gen::Cavs20n) { 6 } else { 3 };
                    assert!((0..serial).all(|i| self.d(0x1_0004 + 0x1000 * i) & 0x0300_0000 == 0x0300_0000));
                }
                self.rom = Rom::Asked(self.now + 3000, ask >> 9 & 15);
            }
            Rom::Asked(t, tag) if self.now > t => {
                self.dsp.insert(to[1], FULL);
                self.dsp.insert(to[0], 0);
                self.rom = Rom::Ready(tag);
            }
            // Pronta solo dopo che si è letta la sua risposta.
            Rom::Ready(tag) if self.d(to[1]) & FULL == 0 && (!self.old() || self.d(4) >> 16 & 15 == 1) => {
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
                assert!(self.stuck || !matches!(self.gen, Gen::Cavs20 | Gen::Cavs25) || steady, "manca il flusso che tiene su l'alimentazione");
                assert!(self.stuck || self.dsp_stream(INPUTS + tag as usize), "firmware interrotto a metà");
                if self.now > t && !self.stuck {
                    state(self, 5);
                    if self.gen == Gen::Cavs18 {
                        self.dsp.insert(0x8_0000, 0xABBA_C0FE); // ci ha già scritto sopra
                    }
                    self.rom = Rom::Running;
                    let hello = if self.elder() { 7 << 28 } else { 27 << 24 | 8 << 16 };
                    // Prima del saluto può arrivare un avviso che non interessa.
                    self.out.extend(if self.sick { vec![self.death()] } else if self.elder() { vec![0x600A_0000, hello] } else { vec![hello] });
                }
            }
            _ => {}
        }
        if self.rom == Rom::Running && !self.unread && self.d(from[0]) & FULL == 0 {
            if let Some(m) = self.out.pop_front() {
                self.unread = true;
                self.dsp.insert(from[0], m | FULL);
                if self.elder() {
                    self.dsp.extend([(0x8_1000, 112), (0x8_1004, m), (from[2], 0x80)]);
                }
                self.dsp.insert(from[1], if self.old() { 0 } else { FULL });
            }
        }
        if let Some((_, r)) = self.was.reply.take_if(|r| self.now > r.0) {
            self.dsp.extend([(0xA_0000, 12), (0xA_0004, 1 << 28), (0xA_0008, r as u32), (to[1], FULL), (to[0], 0)]);
        }
        self.flow();
    }

    /// Come dice che è caduto.
    fn death(&self) -> u32 {
        if self.elder() { 0x0DEA_D00B } else { 27 << 24 | 10 << 16 }
    }

    /// Il suono che attraversa il DSP, un millesimo di secondo per volta. I microfoni danno un seno piano su un fondo fisso.
    fn flow(&mut self) {
        for k in 0..8 {
            let (near, far) = (2 * k, 2 * k + 1);
            let live = [near, far].iter().all(|n| self.chains.get(n).is_some_and(|c| c.state == 4));
            let node = |m: &Model, n| m.chains.get(&n).and_then(|c| c.module.as_ref()).map_or(0, |p| p[17]);
            let (host, other) = (node(self, near), node(self, far));
            let input = host >> 8 == 1;
            let index = (host & 0xFF) as usize + if input { 0 } else { INPUTS };
            let tied = self.bound.contains(&if input { (far, near) } else { (near, far) });
            if !live || !tied || !self.dsp_stream(index) {
                self.flowing.remove(&k);
                continue;
            }
            let sd = 0x80 + 0x20 * index;
            let frame = self.frame(sd) as usize;
            let ch = self.h(sd + 0x12) as usize % 16 + 1;
            assert_eq!(self.chains[&near].module.as_ref().unwrap()[1] as usize, 48 * frame, "il flusso ha un altro formato");
            // Chi suona si riempie subito la pancia: quattro millesimi.
            let ahead = if input { 0 } else { 4 };
            let since = *self.flowing.entry(k).or_insert(self.now);
            let gates = self.gates(far);
            let mut done = *self.passed.get(&index).unwrap_or(&0);
            while done < ((self.now - since) / 1000 + ahead) * 48 {
                let size = self.h(sd + 8) as usize;
                let mut at = done as usize * frame % size;
                let mut ring = self.pieces(index);
                let half = ring[0].len();
                let v = (done as f64 * std::f64::consts::TAU / 48.0).sin();
                if input {
                    let v = if other >> 8 == 0xB { ((0.05 + 0.02 * v) * 2f64.powi(31)) as i32 } else { self.wire.hear(gates[0], index as u32 + 1, (0.2 * v * 2f64.powi(31)) as i32) };
                    let b = v.to_le_bytes();
                    for _ in 0..ch {
                        let s = if frame == 4 * ch { &b[..] } else { &b[2..] };
                        ring[at / half][at % half..][..s.len()].copy_from_slice(s);
                        at += s.len();
                    }
                } else {
                    let mut s = [0; 2];
                    for v in &mut s {
                        *v = i32::from_le_bytes(ring[at / half][at % half..][..4].try_into().unwrap());
                        at += 4;
                    }
                    drop(ring);
                    gates.iter().for_each(|g| self.wire.play(*g, (index - INPUTS) as u32 + 1, s));
                }
                done += 1;
            }
            self.passed.insert(index, done);
        }
    }

    /// Le porte del bus a cui è legata una catena: collegamento e porta.
    fn gates(&self, far: u32) -> Vec<(usize, usize)> {
        let p = self.chains[&far].module.as_ref().unwrap();
        if p[17] >> 8 == 0xB {
            return vec![];
        }
        p[22..].chunks(2).take(p[21] as usize).map(|d| {
            if self.gen >= Gen::Ace2 {
                ((d[0] >> 8) as usize, (d[0] & 0xFF) as usize)
            } else {
                assert_eq!(d[0] >> 8, p[17] >> 8);
                let (k, i) = ((d[0] & 0xF0) as usize >> 4, (d[0] & 15) as usize);
                (k, if i >= 7 { i - 5 } else { i - 3 })
            }
        }).collect()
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
                // Prima di chi manda parte chi riceve, e dalla parte del collegamento il suo flusso.
                let after = self.bound.iter().filter(|b| b.0 == n).all(|b| self.chains[&b.1].state == 4);
                let ready = n % 2 == 0 || self.linked(n);
                let Some(c) = self.chains.get_mut(&n) else { return 12 };
                let ok = match m & 0xFFFF {
                    3 => c.module.is_some(),
                    4 => c.state == 3 && after && ready,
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
                assert_eq!((p[2], p[3], block), (block, 1, 48 * ch * p[5] / 8));
                for w in [4, 10] {
                    assert_eq!((p[w], p[w + 1], p[w + 4], p[w + 5] & 0xFF), (48_000, p[5], 0, ch));
                    assert_eq!((p[w + 2], p[w + 3]), match ch { 2 => (0xFFFF_FF10, 1), 4 => (0xFFFF_3210, 4), _ => panic!() });
                }
                assert_eq!(p[0], match block { 0x180 => 777, 0x300 => 888, _ => 0 }, "cicli");
                assert_eq!((p[16], p[18], p[19] as usize, len), (0, 4 * block, len - 20, len));
                assert!(self.chains[&on].state * 4096 >= 697 + 8 * (128 + block.next_multiple_of(64)), "catena troppo piccola");
                // Tutti i 32 bit contano, o i 24 in alto: dalla parte dei chip.
                let (full, top) = (0x1_0000 | p[5] << 8 | ch, 0x1800 | ch);
                let (new, kind, node) = (self.gen >= Gen::Ace2, p[17] >> 8, p[17] & 0xFF);
                match kind {
                    0 | 1 => {
                        let last = if kind == 1 { INPUTS } else { self.outs } as u32 - 1;
                        assert!(on.is_multiple_of(2) && len == 20 && (last - 1..=last).contains(&node), "flusso verso il computer");
                        assert_eq!((p[9], p[15]), (full, full));
                    }
                    0xB => {
                        assert_eq!((on % 2, node, &p[20..25], p[9], p[15]), (1, 0, &SETUP[..], full, full), "microfoni");
                        assert_eq!(len, if new { 64 } else { 25 });
                    }
                    0x10 | 0x11 => {
                        let n = p[21] as usize;
                        assert_eq!((on % 2, p[20], len), (1, 0, 54 + if new { 39 * n } else { 0 }));
                        assert_eq!((p[9], p[15]), if kind == 0x10 { (full, top) } else { (top, full) }, "24 bit dalla parte del chip");
                        assert!(p[22..22 + 2 * n].chunks(2).all(|d| d[1] == 3) && p[22 + 2 * n..54].iter().all(|v| *v == 0));
                        assert_eq!(node, if n > 1 { 0x50 } else if new { p[22] / 256 * 16 + p[22] % 256 + 5 } else { p[22] & 0xFF }, "numero della porta");
                    }
                    n => panic!("collegamento {n:x}"),
                }
                // Dai Core Ultra 200 V: da quale flusso passa ogni collegamento.
                if new && kind >= 0xB {
                    let (from, devices) = if kind == 0xB { (25, vec![0, 0]) } else { (54, p[22..22 + 2 * p[21] as usize].to_vec()) };
                    for (t, d) in p[from..].chunks(39).zip(devices.chunks(2)) {
                        assert_eq!((t.len(), &t[..3], t[4], t[5], &t[6..8]), (39, &[0x1000, 148, 0x0101][..], t[3] + 1, 1, d), "flusso dal collegamento");
                    }
                }
                let c = self.chains.get_mut(&on).unwrap();
                assert!(c.module.is_none() && n == on);
                (c.module, c.state) = (Some(p.to_vec()), 2);
                0
            }
            (1, 5) => {
                let to = more >> 16 & 0xFF;
                assert_eq!((id, more & 0xFFFF, n / 2), (1, 1, to / 2), "da una catena alla sua compagna");
                let near = self.chains.get(&(n & !1)).and_then(|c| c.module.as_ref()).map(|p| p[17] >> 8);
                let ok = near == Some(n % 2) && self.chains.get(&to).is_some_and(|c| c.module.is_some()) && !self.bound.contains(&(n, to));
                self.bound.extend(ok.then_some((n, to)));
                !ok as u32
            }
            (1, 6) if self.bound.contains(&(n, more >> 16 & 0xFF)) => {
                let to = more >> 16 & 0xFF;
                assert!([n, to].iter().all(|n| self.chains[n].state == 2), "separati in corsa");
                self.bound.retain(|b| *b != (n, to));
                0
            }
            _ => 9,
        }
    }

    /// Un messaggio nella lingua di prima. Ritorna l'esito come lo dà il firmware: sotto zero non va.
    fn obey3(&mut self, m: &[u32]) -> i32 {
        assert!(m[0].is_multiple_of(4) && m[0] <= 384, "messaggio di {} byte", m[0]);
        let b = &m[2..m[0] as usize / 4];
        let kind = |s: &Model, id: u32| s.was.parts.get(&id).copied();
        let find = |s: &Model, k: u32| s.was.parts.iter().find(|p| *p.1 == k).map(|p| *p.0);
        let name = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).fold(0, |v, b| v << 8 | b as u128);
        assert_eq!(m[1] & 0xFFFF, 0);
        match (m[1] >> 28, m[1] >> 16 & 0xFFF) {
            // Pezzi: numero, genere, catena, nucleo.
            (3, 0x10) if self.was.parts.is_empty() => {
                assert_eq!((b.len(), &b[3..]), (10, &[0, 1000, 0, 5000, 0, 0, 1][..]), "la catena lavora un millesimo per volta");
                self.was.parts.insert(b[0], 16);
                self.was.index = b[2] as usize; // per ora chi le dà il passo
            }
            (3, 1 | 0x20) if kind(self, b[0]).is_none() => {
                assert_eq!((kind(self, b[2]), b[3]), (Some(16), 0), "pezzo fuori dalla catena");
                match (m[1] >> 16 & 0xFFF, b[1]) {
                    (1, 1) => {
                        assert_eq!(&b[4..17], [16, 36, 0, 0, 2, 0, 0, 0, 0, 0, 1, 0, 0], "verso il computer");
                        assert_eq!((b.len(), name(&b[17..])), (21, 0x0c109d8b786d8f4190a3e0e805d0852b));
                    }
                    (1, 2) => {
                        assert_eq!(&b[4..18], [16, 36, 0, 2, 0, 0, 2, 0, 0, 0, 1, 0, 2, 0], "dai microfoni");
                        assert_eq!((b.len(), name(&b[18..])), (22, 0x270db0c2bcff5041a51a245c79c5e54b));
                        assert_eq!(b[0] as usize, self.was.index, "il passo lo danno i microfoni");
                    }
                    (0x20, 12) => {
                        assert_eq!((b.len(), b[4], b[5], &b[6..]), (9, 0, 768 * self.was.pairs, &[113, 0, 0][..]), "serbatoio");
                    }
                    _ => return -22,
                }
                self.was.parts.insert(b[0], b[1]);
            }
            (3, 3) if b.len() == 2 && b[0] != b[1] => {
                let (Some(from), Some(to)) = (kind(self, b[0]), kind(self, b[1])) else { return -22 };
                if !matches!((from, to), (2, 12) | (12, 1)) || self.was.links.contains(&(b[0], b[1])) {
                    return -22;
                }
                self.was.links.push((b[0], b[1]));
            }
            (3, 0x13) if b.len() == 1 && kind(self, b[0]) == Some(16) && self.was.links.len() == 2 && self.was.stage == 0 => self.was.stage = 1,
            // Si toglie da fermo, ognuno col suo comando, e la catena per ultima.
            (3, what @ (2 | 0x11 | 0x21)) if b.len() == 1 && self.was.stage <= 1 => {
                assert!(what != 2 || kind(self, b[0]) != Some(2) || self.was.pairs == 0, "microfoni tolti senza averli lasciati");
                let ok = match kind(self, b[0]) {
                    Some(1 | 2) => what == 2,
                    Some(12) => what == 0x21,
                    Some(16) => what == 0x11 && self.was.parts.len() == 1,
                    _ => false,
                };
                if !ok {
                    return -22;
                }
                self.was.parts.remove(&b[0]);
                self.was.links.retain(|l| l.0 != b[0] && l.1 != b[0]);
                self.was.stage = 0;
            }
            // Le regolazioni dei microfoni: prima (1) e dopo (2).
            (8, 1) if find(self, 2).is_some() && self.was.stage <= 1 => {
                assert_eq!((b.len(), b[0], b[1], b[2] & 0xFF_FFFF, &b[3..11]), (52, 2, 0, 6, &[0; 8][..]));
                let pairs = b[19];
                assert_eq!(&b[11..28], [0, 1, 2_400_000, 4_800_000, 48_000, 0, 32, 40 | 60 << 16, pairs, 0, 0, 200, 0, 0, 0, 0, 0], "microfoni");
                for (i, p) in b[28..].chunks(6).enumerate() {
                    assert_eq!(p, if (i as u32) < pairs { [0, 1 << 16 | i as u32, 1, 0, 0, 0] } else { [0; 6] });
                }
                match b[2] >> 24 {
                    1 => self.was.pairs = pairs,
                    2 if self.was.pairs == pairs => self.was.pairs = 0,
                    2 => return -22,
                    n => panic!("quando? {n}"),
                }
            }
            (6, 1) if self.was.stage == 1 && Some(b[0]) == find(self, 1) => {
                let (ch, tag) = (2 * self.was.pairs, b[16] & 0xFFFF);
                let sd = 0x80 + 0x20 * (tag as usize - 1);
                let size = self.h(sd + 8);
                assert_eq!((b.len(), &b[1..6], b[7], b[8], &b[9..12]), (25, &[0, 0, 0, 84, 0][..], size.div_ceil(4096), size, &[0; 3][..]));
                assert_eq!((&b[12..16], b[16] >> 16, b[17], b[18]), (&[1, 2, 0, 48_000][..], ch, 0x4_0004, size / 2));
                assert_eq!(&b[19..], [1, 0, 0, 0, 0, 0], "niente avvisi di posizione");
                assert_eq!(b[6] as usize, self.pieces(tag as usize - 1)[0].as_ptr() as usize & 0xFFFF_FFFF);
                assert_eq!((self.h(sd + 0x12), self.h(sd + 2) >> 4), (4 << 4 | (ch - 1), tag), "formato e numero del flusso");
                (self.was.stage, self.was.index) = (2, tag as usize - 1);
            }
            (6, 4) if self.was.stage == 2 && b == [find(self, 1).unwrap()] => {
                assert!(self.dsp_stream(self.was.index), "il flusso deve girare prima del via");
                self.was.stage = 3;
                // Da qui il suono passa come nelle altre generazioni.
                let mut p = [0; 18];
                (p[1], p[17]) = (384 * self.was.pairs, 1 << 8 | self.was.index as u32);
                self.chains.insert(0, Chain { state: 4, module: Some(p.to_vec()) });
                p[17] = 0xB << 8;
                self.chains.insert(1, Chain { state: 4, module: Some(p.to_vec()) });
                self.bound.push((1, 0));
                self.out.push_back(0x600A_0000); // la posizione: non interessa
            }
            (6, 5) if self.was.stage == 3 && b == [find(self, 1).unwrap()] => {
                self.was.stage = 2;
                self.chains.clear();
                self.bound.clear();
            }
            (6, 3) if self.was.stage == 2 && b == [find(self, 1).unwrap()] => {
                assert!(!self.dsp_stream(self.was.index), "il flusso gira ancora");
                self.was.stage = 1;
            }
            _ => return -22,
        }
        0
    }

    /// Dai Core Ultra 200 V: il flusso dalla parte del collegamento gira già, e i microfoni sono lasciati al DSP.
    fn linked(&self, n: u32) -> bool {
        if self.gen < Gen::Ace2 {
            return true;
        }
        let Some(p) = self.chains.get(&n).and_then(|c| c.module.as_ref()) else { return false };
        let mics = p[17] >> 8 == 0xB;
        let tag = p[if mics { 25 } else { 54 } + 4];
        let index = tag as usize - 1 + if p[17] >> 8 == 0x10 { INPUTS } else { 0 };
        let far = PP + 0x10 + 0x10 * (INPUTS + self.outs + index);
        let ch = if p[5] == 16 { p[9] % 256 / 2 } else { p[9] % 256 };
        (!mics || self.h(DM + 4) >> 4 & 1 == 1) && self.h(far) == tag << 20 | 2 && self.h(far + 4) == 4 << 4 | (ch - 1)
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
        assert!(self.chains.is_empty() && self.was.parts.is_empty() && self.started.is_empty(), "si dorme coi flussi accesi");
        (self.hda, self.started, self.rp) = (HashMap::from([(0x1030, 1 << 13), (0x1048, 0x9A)]), HashMap::new(), 0);
        self.dsp.clear();
        (self.rom, self.unread) = (Rom::Off, false);
        self.flowing.clear();
        self.passed.clear();
        self.wire.off();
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
            // Collegamenti: codec, microfoni, SoundWire.
            0xC04 => 2,
            SW => 1 << 28,
            SW4 | SW1C if m.gen >= Gen::Ace2 => {
                m.wire.now = m.now;
                m.wire.ml_read(off - SW)
            }
            DM => 1 << 28 | (m.gen >= Gen::Ace2) as u32 * (1 << 26),
            DM20 => 0xC100_0000,
            0x0E => !m.bare as u32,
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
                (m.passed.get(&i).unwrap_or(&0) * m.frame(sd) % m.h(sd + 8).max(1) as u64) as u32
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
        if m.gen >= Gen::Ace2 && (off == SW4 || off == SW1C) {
            m.wire.now = m.now;
            m.wire.ml_write(off - SW, v);
        }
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
                m.passed.remove(&i);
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
        m.wire.now = m.now;
        if let Some(v) = m.wire.read(off) {
            return v;
        }
        let v = m.d(off);
        match off {
            // Il reset del nucleo ci mette un po' a farsi vedere.
            4 if m.old() => (v ^ if m.asked.get(&4).is_some_and(|t| m.now - t < 100) { m.flip } else { 0 }) & 0xFF_FFFF | (v >> 16 & m.lit()) << 24,
            0x1000 if !m.old() => v & !(1 << 24) | (m.settled(off, v >> 16 & 1 == 1) as u32) << 24,
            0x17_8D04 => v & !(1 << 8) | (m.settled(off, v & 1 == 1) as u32) << 8,
            0x1D1C if m.gen != Gen::Ace3 => m.settled(0x1D18, m.d(0x1D18) & 1 == 1) as u32,
            0x1D24 if m.gen == Gen::Ace3 => m.settled(0x1D20, m.d(0x1D20) & 1 == 1) as u32,
            _ => v,
        }
    }
    fn write(&self, off: usize, size: u8, v: u32) {
        let mut m = self.0.m();
        m.now += 1;
        assert!(m.awake(off), "scritto a {off:x} col DSP spento");
        m.wire.now = m.now;
        if m.wire.write(off, size, v) {
            assert!(m.old() || m.d(0x1D18) >> 9 & 1 == 1, "la parte di SoundWire può spegnersi");
            return;
        }
        assert_eq!(size, 4);
        let (from, to, mail) = m.doors();
        if off == 4 && m.old() {
            let (was, now) = (m.d(4), m.now);
            assert_eq!(v >> 16 & 15 & !m.cores(), 0, "nuclei che non ci sono");
            let slow = m.asked.get(&4).is_some_and(|t| now - t < 100);
            if (was ^ v) & 15 != 0 {
                m.asked.insert(4, now);
                m.flip = (was ^ v) & 15;
            }
            if (was ^ v) >> 16 & 15 & v >> 16 != 0 {
                m.asked.insert(5, now);
            }
            assert!(!(slow && (was ^ v) & 0xF_0F0F != 0), "il nucleo non ha ancora finito il reset");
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
                m.dsp.insert(0x8_1004, !0); // la casella è già di un altro messaggio
            }
            m.dsp.insert(off, 0);
        } else if off == to[0] && m.rom == Rom::Running && v & FULL != 0 {
            assert!(m.d(to[0]) & FULL == 0 && m.d(to[1]) & FULL == 0, "messaggio sopra un altro");
            let body: Vec<u32> = (0..1024).map(|i| m.d(mail + 4 * i)).collect();
            let more = m.d(to[2]);
            if m.fragile {
                let m = &mut *m;
                m.out.push_back(m.death());
                return m.run();
            }
            if m.elder() {
                assert_eq!((v, more, m.d(0x8_1004)), (FULL, 0, !0), "prima si legge il saluto");
                let r = if m.refuse == Some(0) { -22 } else { m.obey3(&body) };
                m.refuse = m.refuse.and_then(|n| n.checked_sub(1));
                m.was.reply = Some((m.now + 300, r));
                m.dsp.insert(to[0], v);
                return m.run();
            }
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

/// Quelle coi microfoni, e quelle che sanno parlare anche ai chip SoundWire.
const MICS: [Gen; 7] = [Gen::Cavs18, Gen::Cavs20, Gen::Cavs20n, Gen::Cavs25, Gen::Ace1, Gen::Ace2, Gen::Ace3];
const ALL: [Gen; 4] = [Gen::Cavs25, Gen::Ace1, Gen::Ace2, Gen::Ace3];

fn build(gen: Gen, ch: u8, bits: u8, spoil: impl Fn(&mut Model)) -> (Fake, Box<dyn Card>) {
    let mut model = Model::new(gen);
    spoil(&mut model);
    let fw = firmware(gen);
    model.code = fw[0x400..].to_vec();
    let f = Fake(Arc::new(Mutex::new(model)));
    let g = f.clone();
    let pci = Box::new(move |r: u8, off: u32, on: u32| {
        let mut m = g.m();
        let v = m.pci[&r] & !off | on;
        m.pci.insert(r, v);
    });
    let mics = (ch != 0).then(|| Mics { ch, bits, index: 0, setup: SETUP.to_vec() });
    let mut n: Vec<usize> = f.m().wire.chips.iter().map(|c| c.link).collect();
    n.dedup();
    let line = if f.m().wire.crystal == Crystal::Fast { Line { mclk: 24_000_000, clock: 6_000_000, rows: 125, ..Line::new(0) } } else { Line::new(0) };
    let dell = f.m().wire.dell;
    let lines = n.into_iter().map(|n| Line { n: n as u8, ..line }).collect();
    let c = card(Box::new(Ctl(f.clone())), Kit { gen, dsp: Box::new(Dsp(f.clone())), pci, firmware: fw, mics, lines, dell, log: |s| SAID.with(|l| l.borrow_mut().push(s.into())) }).expect("scheda");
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
    for gen in MICS {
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
        // Reset, fermi, accesi: uno per nucleo. Ice Lake tiene il quarto acceso ma fermo.
        let cores = match gen { Gen::Cavs18 => 0x01_0E0E, Gen::Cavs20 => 0x09_0E06, Gen::Cavs20n => 0x01_0202, _ => 0x01_0000 };
        assert!(gen > Gen::Cavs25 || f.m().d(4) & 0xF_FFFF == cores, "{gen:?} {:x}", f.m().d(4));
    }
}

/// La stessa prova di ogni scheda, su altoparlanti e microfono, con ogni forma dei microfoni.
#[test]
fn passa_la_prova_dei_driver() {
    for (gen, ch, bits) in MICS.into_iter().flat_map(|g| [(g, 2, 32), (g, 4, 32), (g, 2, 16)]) {
        let (f, mut c) = build(gen, ch, bits, |_| ());
        assert!(ready(&f, &mut *c));
        for port in [2, 0, 2] {
            let clock = || f.m().now;
            let r = haudio::conform::run(&mut *c, port, 20, &clock).unwrap_or_else(|e| panic!("{gen:?} {ch} {bits}: {e:?}"));
            assert!(r.tried >= 1 && r.ppm < 10_000, "{r:?}");
        }
        tidy(&f);
        assert!(f.m().chains.is_empty() && f.m().bound.is_empty() && f.m().was.parts.is_empty(), "il DSP resta vuoto");
    }
}

/// Dal microfono a chi registra: via il fondo, dieci volte più forte. Poi la macchina dorme e si sveglia, e chi ascoltava riprende.
#[test]
fn registra_e_riprende_dopo_il_sonno() {
    for gen in MICS {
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
    for gen in MICS {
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
    for gen in MICS {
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
    for gen in MICS {
        let (f, mut c) = build(gen, 2, 32, |_| ());
        assert!(ready(&f, &mut *c));
        c.open(2, c.ports()[2].fit(Config::new(48_000, 2, Fmt::S32)).unwrap()).unwrap();
        let last = f.m().death();
        f.m().out.push_back(last);
        f.later(1000);
        assert!(c.poll() && !c.ports()[2].plugged, "{gen:?}");
        let t = f.m().now;
        c.close(2);
        assert!(f.m().now - t < 100_000, "{gen:?}: chi chiude non aspetta un morto");
        tidy(&f);
        c.open(0, Config::new(48_000, 2, Fmt::S16)).unwrap();
    }
}

/// Cade invece di presentarsi, o mentre gli si parla: ci si accorge subito.
#[test]
fn il_firmware_che_cade_subito() {
    for gen in MICS {
        let (f, mut c) = build(gen, 2, 32, |m| m.sick = true);
        assert!(!ready(&f, &mut *c));
        let (f, mut c) = build(gen, 2, 32, |m| m.sick = true);
        while f.m().rom != Rom::Running {
            f.later(1000);
            c.poll();
        }
        (0..3).for_each(|_| _ = c.poll());
        assert!(f.m().rom == Rom::Off, "{gen:?}");
        let (f, mut c) = build(gen, 2, 32, |m| m.fragile = true);
        assert!(ready(&f, &mut *c));
        let t = f.m().now;
        assert!(c.open(2, Config::new(48_000, 2, Fmt::S32)).is_err() && !c.ports()[2].plugged);
        assert!(f.m().now - t < 100_000, "{gen:?}: aspetta un morto");
        tidy(&f);
    }
}

/// Il firmware di prima rifiuta un messaggio qualunque: chi apre lo sa, non resta niente a metà, e la volta dopo va.
#[test]
fn un_messaggio_rifiutato() {
    for n in 0..10 {
        let (f, mut c) = build(Gen::Cavs18, 4, 32, |_| ());
        assert!(ready(&f, &mut *c));
        let cfg = Config::new(48_000, 4, Fmt::S32);
        f.m().refuse = Some(n);
        assert!(c.open(2, cfg).is_err(), "{n}");
        assert!(f.m().was.parts.is_empty() && f.m().chains.is_empty(), "{n}");
        tidy(&f);
        assert!(c.open(2, cfg).is_ok() && c.ports()[2].plugged, "{n}");
        c.close(2);
        assert!(f.m().was.parts.is_empty());
    }
}

/// Un file sbagliato, o tagliato in un punto qualunque, non ferma il resto.
#[test]
fn firmware_rotto() {
    let mics = Mics { ch: 2, bits: 32, index: 0, setup: SETUP.to_vec() };
    for (gen, n) in [Gen::Ace1, Gen::Cavs18].into_iter().flat_map(|g| [0, 3, 8, 0x400, 0x2400, 0x2424, 0x2440, 0x24F0].map(|n| (g, n))) {
        let f = Fake(Arc::new(Mutex::new(Model { deaf: true, ..Model::new(gen) })));
        let g = f.clone();
        let pci = Box::new(move |r: u8, off: u32, on: u32| {
            let mut m = g.m();
            let v = m.pci[&r] & !off | on;
            m.pci.insert(r, v);
        });
        let kit = Kit { gen, dsp: Box::new(Dsp(f.clone())), pci, firmware: firmware(gen)[..n].to_vec(), mics: Some(mics.clone()), lines: vec![], dell: false, log: |_| () };
        assert_eq!(card(Box::new(Ctl(f)), kit).unwrap().ports().len(), 2, "{n}");
    }
}

/// Prima dell'undicesima generazione i microfoni vanno a coppie e sempre a 32 bit; e per i soli chip SoundWire, che lì non si sanno
/// usare, il DSP resta spento.
#[test]
fn la_generazione_di_prima() {
    for (ch, got) in [(1, 0b10), (2, 0b10), (3, 0b1000), (4, 0b1000)] {
        let (f, mut c) = build(Gen::Cavs18, ch, 16, |_| ());
        assert!(ready(&f, &mut *c));
        assert_eq!((c.ports()[2].ch, c.ports()[2].fmts), (got, Fmt::S32.bit()), "{ch}");
    }
    let (f, c) = build(Gen::Cavs20, 0, 32, |m| m.wire.chips = vec![Chip::new(0, 0x722, 0, 0x100)]);
    assert_eq!((c.ports().len(), c.late(), f.m().rom), (2, false, Rom::Off));
    assert_eq!(f.m().dsp.len(), 1, "nessuno l'ha toccato");
}

// Da qui in poi i chip sul bus SoundWire.

/// Aspetta che i chip abbiano finito e la presa sia stata guardata.
fn awake(f: &Fake, c: &mut dyn Card, ports: usize) {
    for _ in 0..4000 {
        f.later(1000);
        c.poll();
    }
    assert_eq!(c.ports().len(), 2 + ports, "{:?}", c.ports());
}

fn kinds(c: &dyn Card) -> Vec<(bool, Kind, bool)> {
    c.ports()[2..].iter().map(|p| (p.input, p.kind, p.plugged)).collect()
}

/// I computer da provare: chip e che cosa ne esce.
fn boards() -> Vec<(&'static str, Vec<Chip>)> {
    vec![
        ("ALC722", vec![Chip::new(0, 0x722, 0, 0x100)]),
        ("ALC722 prima versione", vec![Chip::new(3, 0x722, 0, 0)]),
        ("ALC721 S", vec![Chip::new(3, 0x721, 0, 0x03)]),
        ("ALC721 U", vec![Chip::new(1, 0x721, 0, 0x11)]),
        ("ALC712 B", vec![Chip::new(0, 0x712, 0, 0x7100)]),
        ("ALC711 e due ALC1316", vec![Chip::new(0, 0x711, 0, 1), Chip::new(1, 0x1316, 1, 0), Chip::new(2, 0x1316, 1, 0)]),
        ("ALC711 e due ALC1318 sullo stesso filo", vec![Chip::new(0, 0x711, 0, 0), Chip::new(1, 0x1318, 1, 0), Chip::new(1, 0x1318, 0, 0)]),
    ]
}

#[test]
fn soundwire_ogni_chip_su_ogni_generazione() {
    for gen in ALL {
        for (name, chips) in boards() {
            let amps = chips.len() > 1;
            let (f, mut c) = build(gen, 0, 32, |m| m.wire.chips = chips.clone());
            let mut want = vec![(false, Kind::Speaker, true), (false, Kind::Headphones, false), (true, Kind::Mic, false)];
            if !amps {
                want.push((true, Kind::Mic, true));
            }
            awake(&f, &mut *c, want.len());
            assert_eq!(kinds(&*c), want, "{gen:?} {name}");
            // Si infilano le cuffie col microfono, poi quelle senza, poi si tolgono.
            for (jack, on) in [(5, (true, true)), (3, (true, false)), (0, (false, false))] {
                f.m().wire.chips[0].jack = jack;
                let news = (0..60).filter(|_| { f.later(10_000); c.poll() }).count();
                assert_eq!((news, c.ports()[3].plugged, c.ports()[4].plugged), (1, on.0, on.1), "{gen:?} {name} {jack}");
            }
        }
    }
}

/// Ogni versione ha le sue parti: chi non ha altoparlanti, chi non ha microfoni, chi li lascia fare a un altro chip. E ognuna ha il
/// suo avvio: chi dice al chip che è pronto lo dice una volta sola.
#[test]
fn soundwire_ogni_versione() {
    let [speaker, phones, mic, lid] = [(false, Kind::Speaker, true), (false, Kind::Headphones, false), (true, Kind::Mic, false), (true, Kind::Mic, true)];
    let amp = |link| Chip::new(link, 0x1316, link as u8, 0);
    let cases = [
        (vec![Chip::new(0, 0x712, 0, 0x7000)], vec![speaker, phones, mic]),
        (vec![Chip::new(0, 0x713, 0, 0x7000)], vec![phones, mic]),
        (vec![Chip::new(0, 0x713, 0, 0x7100), amp(1), amp(2)], vec![speaker, phones, mic, lid]),
        (vec![Chip::new(0, 0x722, 0, 0x100), amp(1)], vec![speaker, phones, mic, lid]),
        (vec![Chip::new(0, 0x721, 0, 0x10)], vec![speaker, phones, mic, lid]),
        (vec![Chip::new(0, 0x721, 0, 0x03)], vec![speaker, phones, mic, lid]),
        (vec![amp(3)], vec![speaker]),
        (vec![Chip::new(2, 0x711, 0, 1)], vec![phones, mic]),
    ];
    for dell in [false, true] {
        for (chips, want) in &cases {
            let (f, mut c) = build(Gen::Ace1, 0, 32, |m| (m.wire.chips, m.wire.dell) = (chips.clone(), dell));
            awake(&f, &mut *c, want.len());
            assert_eq!(kinds(&*c), *want);
            for chip in &f.m().wire.chips {
                let part = u16::from_be_bytes([chip.id[3], chip.id[4]]);
                let times = [0x4048_0000, 0x4088_0000, 0x4108_0000].map(|at| chip.log.iter().filter(|l| l.0 == at).count());
                let old = chip.version == 0x7000;
                assert_eq!(times, match part { 0x721 | 0x722 => [1; 3], 0x712 | 0x713 if !old => [1; 3], _ => [0; 3] }, "{part:x} {:x}", chip.version);
                // Si cambiano solo i bit che contano.
                assert!(part != 0x722 || chip.words[&0x0610_0000] == 0x8FEE);
                // La presa dei Dell è sul secondo filo.
                assert_eq!(chip.words.get(&0x0200_0011).is_some(), dell && part == 0x711);
            }
            if want[0] == speaker {
                c.open(2, Config::new(48_000, 2, Fmt::S32)).unwrap();
                f.later(50_000);
                c.poll();
                let m = f.m();
                let who: Vec<bool> = m.wire.chips.iter().map(|c| !c.heard[0].is_empty()).collect();
                let amps = chips.iter().any(|c| c.id[3] == 0x13);
                assert_eq!(who, chips.iter().map(|c| (c.id[3] == 0x13) == amps).collect::<Vec<_>>());
                if let [alone] = &m.wire.chips.iter().filter(|c| c.id[3] == 0x13).collect::<Vec<_>>()[..] {
                    assert_eq!(alone.b(0x4100_0100 | 0x8_0000), 9, "da solo suona i due canali");
                }
            }
        }
    }
    assert!(SAID.take().contains(&"[audio] SoundWire 0: chip 025d:0712, versione 7000".into()));
}

/// Il volume con cui un canale è arrivato, se è lo stesso suono senza buchi: 1 kHz a sinistra, 500 Hz a destra.
fn clean(v: &[[i32; 2]], ch: usize, period: usize, what: &str) -> f64 {
    let v: Vec<f64> = v[v.len() - 4800..].iter().map(|s| s[ch] as f64 / 2f64.powi(31)).collect();
    let gap = (0..v.len() - period).map(|i| (v[i + period] - v[i]).abs()).fold(0.0, f64::max);
    let at = (0..v.len() - period).find(|i| (v[i + period] - v[*i]).abs() > 0.001);
    assert!(gap < 0.001, "{what}: un buco nel suono: {gap} a {at:?}");
    // Deve muoversi: mezzo periodo dopo è il contrario.
    let turn = (0..v.len() - period).map(|i| (v[i + period / 2] + v[i]).abs()).fold(0.0, f64::max);
    assert!(turn < 0.001, "{what}: non è il suono di prima: {turn}");
    v.iter().fold(0.0, |m, x| x.abs().max(m))
}

fn tone(e: &mut Engine, to: To) -> u32 {
    struct Two(usize);
    impl Play for Two {
        fn play(&mut self, out: &mut [i32], ch: usize) -> bool {
            for f in out.chunks_mut(ch) {
                let v = |p: f64, a: f64| (a * (self.0 as f64 * std::f64::consts::TAU / p).sin() * 2f64.powi(31)) as i32;
                (f[0], f[1]) = (v(48.0, 0.25), v(96.0, 0.125));
                self.0 += 1;
            }
            true
        }
    }
    e.attach(1, to, Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Two(0)))).unwrap()
}

fn spin(f: &Fake, e: &mut Engine, ms: usize) {
    for i in 0..ms {
        f.later(1000);
        e.tick(1000);
        if i % 5 == 0 {
            e.rest();
        }
    }
}

fn close_to(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 0.001, "{what}: {a} invece di {b}");
}

/// Dal motore al chip: ogni campione, senza buchi, ognuno dal suo lato. Con due amplificatori il primo fa la sinistra e il
/// secondo la destra. Infilate le cuffie il suono si sposta lì, e chi parla nel loro microfono si sente. Poi si dorme e si riprende.
#[test]
fn soundwire_suona_e_registra() {
    for gen in ALL {
        for (name, chips) in boards() {
            let amps = chips.len() > 1;
            let (f, c) = build(gen, 0, 32, |m| (m.wire.chips, m.bare) = (chips.clone(), true));
            assert_eq!((c.ports().len(), c.name()), (0, "Intel Smart Sound"));
            let mut e = Engine::new();
            e.add_card(c);
            spin(&f, &mut e, 5000);
            tone(&mut e, To::Out);
            spin(&f, &mut e, 300);
            for round in 0..2 {
                let at = |s: &str| format!("{gen:?} {name} {round} {s}");
                f.m().wire.chips.iter_mut().for_each(|c| c.heard = Default::default());
                spin(&f, &mut e, 300);
                if amps {
                    // Sullo stesso filo il primo è quello col numero più basso.
                    let (l, r) = if chips[1].link == chips[2].link { (2, 1) } else { (1, 2) };
                    let m = f.m();
                    let v = |i: usize| &m.wire.chips[i].heard[0][..];
                    for ch in 0..2 {
                        close_to(clean(v(l), ch, 48, &at("sinistra")), 0.25, &at("sinistra"));
                        close_to(clean(v(r), ch, 96, &at("destra")), 0.125, &at("destra"));
                    }
                    assert!(m.wire.chips[0].heard[1].is_empty(), "le cuffie non ci sono");
                } else {
                    let m = f.m();
                    let v = &m.wire.chips[0].heard[0];
                    close_to(clean(v, 0, 48, &at("sinistra")), 0.25, &at("sinistra"));
                    close_to(clean(v, 1, 96, &at("destra")), 0.125, &at("destra"));
                }
                // Cuffie col microfono.
                f.m().wire.chips[0].jack = 5;
                spin(&f, &mut e, 900);
                f.m().wire.chips.iter_mut().for_each(|c| c.heard = Default::default());
                let pipe = Pipe::new(48_000 * 4);
                let phone = e.ports().find(|p| p.2.input && p.2.plugged && p.0.port == 2).unwrap().0;
                let ear = e.attach(1, To::Port(phone), Config::new(48_000, 2, Fmt::S32), Source::Pipe(pipe.clone())).unwrap();
                spin(&f, &mut e, 400);
                {
                    let m = f.m();
                    close_to(clean(&m.wire.chips[0].heard[1], 0, 48, &at("cuffie")), 0.25, &at("cuffie"));
                    close_to(clean(&m.wire.chips[0].heard[1], 1, 96, &at("cuffie")), 0.125, &at("cuffie"));
                    assert!(m.wire.chips.iter().all(|c| c.heard[0].iter().all(|v| *v == [0; 2])), "altoparlanti ancora accesi");
                }
                let mut b = vec![0; 9600 * 8];
                assert_eq!(pipe.read(&mut b), b.len(), "{}", at("microfono"));
                let v: Vec<[i32; 2]> = b.chunks(8).map(|b| [0, 4].map(|i| i32::from_le_bytes(b[i..i + 4].try_into().unwrap()))).collect();
                close_to(clean(&v, 0, 48, &at("microfono")), 0.2, &at("microfono"));
                close_to(clean(&v, 1, 48, &at("microfono")), 0.2, &at("microfono"));
                e.detach(ear);
                f.m().wire.chips[0].jack = 0;
                spin(&f, &mut e, 900);
                if round == 0 {
                    e.sleep();
                    f.m().s3();
                    e.wake();
                    spin(&f, &mut e, 5000);
                }
            }
        }
    }
}

/// La prova di ogni scheda su ogni porta.
#[test]
fn soundwire_passa_la_prova_dei_driver() {
    for gen in ALL {
        for (name, chips) in boards() {
            let (f, mut c) = build(gen, 0, 32, |m| m.wire.chips = chips.clone());
            f.m().wire.chips[0].jack = 5;
            awake(&f, &mut *c, if chips.len() > 1 { 3 } else { 4 });
            for port in 2..c.ports().len() {
                let clock = || f.m().now;
                let r = haudio::conform::run(&mut *c, port, 20, &clock).unwrap_or_else(|e| panic!("{gen:?} {name} {port}: {e:?}"));
                assert!(r.tried == 1 && r.ppm < 10_000, "{r:?}");
            }
            tidy(&f);
            let m = f.m();
            assert!(m.chains.is_empty() && m.bound.is_empty() && m.wire.loose(), "il DSP resta vuoto");
            for c in &m.wire.chips {
                assert!(!c.speaks(), "{gen:?} {name}: il chip resta acceso");
            }
        }
    }
}

/// Altoparlanti, cuffie e microfono delle cuffie insieme; di più, coi flussi e i bit che ci sono, no. Chi c'era non se ne accorge.
#[test]
fn soundwire_tutto_insieme() {
    for gen in ALL {
        let (f, mut c) = build(gen, 0, 32, |m| m.wire.chips = vec![Chip::new(0, 0x722, 0, 0x100)]);
        f.m().wire.chips[0].jack = 5;
        awake(&f, &mut *c, 4);
        let cfg = Config::new(48_000, 2, Fmt::S32);
        for p in 2..5 {
            c.open(p, cfg).unwrap();
        }
        assert!(c.open(5, cfg).is_err(), "{gen:?}: non ci sta");
        f.m().wire.chips[0].heard = Default::default();
        f.later(100_000);
        c.poll();
        for v in &f.m().wire.chips[0].heard {
            assert!((4500..5000).contains(&v.len()), "{gen:?}: {}", v.len());
        }
        c.close(2);
        c.open(5, cfg).unwrap();
        (3..6).for_each(|p| c.close(p));
        tidy(&f);
    }
}

/// Coi microfoni attaccati al DSP quelli del chip non si mostrano. E ogni cosa si apre insieme alle altre.
#[test]
fn soundwire_e_microfoni_del_dsp() {
    for gen in ALL {
        let (f, mut c) = build(gen, 2, 32, |m| m.wire.chips = vec![Chip::new(0, 0x722, 0, 0x100)]);
        f.m().wire.chips[0].jack = 5;
        awake(&f, &mut *c, 4);
        assert_eq!(kinds(&*c), [(true, Kind::Mic, true), (false, Kind::Speaker, true), (false, Kind::Headphones, true), (true, Kind::Mic, true)]);
        assert_eq!([2, 3, 4, 5].map(|p| c.raw_mic(p)), [true, false, false, false]);
        for p in 2..6 {
            c.open(p, Config::new(48_000, 2, Fmt::S32)).unwrap();
        }
        c.open(0, Config::new(48_000, 2, Fmt::S16)).unwrap();
        f.later(50_000);
        for p in [0, 2, 3, 4, 5] {
            assert!(c.pos(p).unwrap() > 2000, "{gen:?} {p}");
            c.close(p);
        }
        tidy(&f);
    }
}

/// Un altro cristallo: altri orologi, altra forma del fotogramma, e ci sta un suono in meno.
#[test]
fn soundwire_col_cristallo_a_24() {
    for gen in ALL {
        let (f, mut c) = build(gen, 0, 32, |m| (m.wire.chips, m.wire.crystal) = (vec![Chip::new(0, 0x722, 0, 0x100)], Crystal::Fast));
        f.m().wire.chips[0].jack = 5;
        awake(&f, &mut *c, 4);
        let cfg = Config::new(48_000, 2, Fmt::S32);
        c.open(2, cfg).unwrap();
        c.open(4, cfg).unwrap();
        assert!(c.open(3, cfg).is_err());
        f.later(100_000);
        c.poll();
        assert!((4500..5500).contains(&f.m().wire.chips[0].heard[0].len()), "{gen:?}");
        (2..5).for_each(|p| c.close(p));
        tidy(&f);
    }
}

/// Un chip che perde il passo si ripresenta senza numero: si ricomincia da capo e chi suonava torna a suonare.
#[test]
fn soundwire_un_chip_che_si_perde() {
    for gen in ALL {
        let (f, c) = build(gen, 0, 32, |m| (m.wire.chips, m.bare) = (vec![Chip::new(0, 0x722, 0, 0x100)], true));
        let mut e = Engine::new();
        e.add_card(c);
        spin(&f, &mut e, 5000);
        tone(&mut e, To::Out);
        spin(&f, &mut e, 300);
        f.m().wire.chips[0].lose();
        spin(&f, &mut e, 5000);
        f.m().wire.chips[0].heard = Default::default();
        spin(&f, &mut e, 300);
        close_to(clean(&f.m().wire.chips[0].heard[0], 0, 48, "dopo"), 0.25, "dopo");
        // Se non torna più, le sue porte si spengono e chi c'era si ferma lì.
        f.m().wire.chips[0].slow = u64::MAX / 2;
        f.m().wire.chips[0].lose();
        spin(&f, &mut e, 5000);
        assert!(e.ports().all(|p| !p.2.plugged), "{gen:?}");
        // Chi apre mentre il chip non c'è lo sa subito.
        let (f, mut c) = build(gen, 0, 32, |m| m.wire.chips = vec![Chip::new(0, 0x722, 0, 0x100)]);
        awake(&f, &mut *c, 4);
        f.m().wire.chips[0].lose();
        assert_eq!(c.open(2, Config::new(48_000, 2, Fmt::S32)), Err(haudio::hal::Error::Lost));
        tidy(&f);
    }
}

/// Un portatile senza codec HDA non ha porte finché i chip non si presentano: un'altra scheda, intanto, non gli prende il posto.
#[test]
fn soundwire_il_posto_resta_suo() {
    let (f, c) = build(Gen::Ace2, 0, 32, |m| (m.wire.chips, m.bare) = (vec![Chip::new(0, 0x722, 0, 0x100)], true));
    let mut e = Engine::new();
    e.add_card(c);
    e.add_card(build(Gen::Ace2, 2, 32, |_| ()).1);
    spin(&f, &mut e, 5000);
    assert!(e.ports().any(|p| p.2.kind == Kind::Speaker && p.2.plugged) && e.ports().count() == 4 + 3);
}

/// Un contatto che balla nella presa non sposta il suono, e un chip che non finisce mai di tararsi si usa com'è.
#[test]
fn soundwire_presa_e_taratura() {
    for (name, mut chips) in boards() {
        chips[0].stuck = true;
        let (f, mut c) = build(Gen::Ace1, 0, 32, |m| m.wire.chips = chips.clone());
        for _ in 0..12_000 {
            f.later(1000);
            c.poll();
        }
        assert!(c.ports().len() > 4, "{name}");
        let mut news = 0;
        for i in 0..200 {
            f.m().wire.chips[0].jack = if i % 50 < 25 { 5 } else { 0 };
            f.later(10_000);
            news += c.poll() as u32;
        }
        assert_eq!(news, 0, "{name}");
    }
}

/// Il bus che tace, o nessun chip: restano i codec, e nessuno aspetta a lungo.
#[test]
fn soundwire_rotto() {
    for gen in ALL {
        let (f, mut c) = build(gen, 0, 32, |m| (m.wire.chips, m.wire.jam) = (vec![Chip::new(0, 0x722, 0, 0x100)], true));
        awake(&f, &mut *c, 0);
        // Sconosciuto: si vede e basta.
        SAID.take();
        let (f, mut c) = build(gen, 0, 32, |m| m.wire.chips = vec![Chip::new(0, 0x700, 0, 0)]);
        awake(&f, &mut *c, 0);
        assert_eq!(f.m().wire.chips[0].n, 1);
        assert_eq!(SAID.take(), ["[avviso] SoundWire 0: chip 025d:0700, versione 0: manca il driver"]);
        // Il bus che si ferma mentre si suona, e il firmware che cade.
        for firmware in [false, true] {
            let (f, mut c) = build(gen, 0, 32, |m| m.wire.chips = vec![Chip::new(0, 0x722, 0, 0x100)]);
            f.m().wire.chips[0].jack = 5;
            awake(&f, &mut *c, 4);
            c.open(2, Config::new(48_000, 2, Fmt::S32)).unwrap();
            if firmware {
                f.m().out.push_back(27 << 24 | 10 << 16);
            } else {
                f.m().wire.jam = true;
            }
            f.later(300_000);
            assert!(c.poll() && c.ports()[2..].iter().all(|p| !p.plugged), "{gen:?} {firmware}");
            let t = f.m().now;
            c.close(2);
            assert!(f.m().now - t < 100_000, "{gen:?}: chi chiude non aspetta un morto");
            tidy(&f);
        }
    }
}
