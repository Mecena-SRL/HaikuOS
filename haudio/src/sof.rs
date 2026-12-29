//! Il processore audio (DSP) dei portatili Intel dall'undicesima generazione ai Core Ultra. Sta nello stesso dispositivo del
//! controller HDA e senza di lui i microfoni digitali del coperchio non si sentono. Gli si dà il firmware libero di Intel (Sound
//! Open Firmware), poi gli si parla a messaggi.
//!
//! I flussi dei codec restano com'erano, dal controller dritti al codec: il DSP non aggiunge ritardo a ciò che già suona. Se non
//! parte si perde solo ciò che dipende da lui. Il microfono si costruisce nel DSP quando qualcuno ascolta e si toglie dopo.
//!
//! Registri, messaggi e ordine delle operazioni sono quelli di Linux `sound/soc/sof` (GPL-2.0-only OR BSD-3-Clause, Copyright
//! Intel Corporation), usato secondo la BSD-3-Clause: il testo è in `haudio/LICENSE-sof`.

use alloc::{boxed::Box, vec, vec::Vec};

use crate::fmt::Fmt;
use crate::hal::{rates, wait, Bus, Card, Config, Error, Kind, Lap, Mem, Port};
use crate::hda::{format_word, Hda, RING, SD};
use crate::nhlt::Mics;

/// Generazioni del DSP: Core dall'11ª alla 14ª, Core Ultra serie 1 (e 200 H, S), 200 V, serie 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd)]
pub enum Gen {
    Cavs25,
    Ace1,
    Ace2,
    Ace3,
}

impl Gen {
    /// Prima dei Core Ultra: registri in un altro posto, e altri modi di accendersi.
    fn old(self) -> bool {
        self == Gen::Cavs25
    }

    /// Byte di registri che si usano.
    pub fn span(self) -> u64 {
        if self.old() { 0x10_0000 } else { 0x20_0000 }
    }
}

/// Generazione, archivio e file del firmware, dal numero PCI del controller (di Intel, 8086).
pub fn chip(id: u16) -> Option<(Gen, &'static str, &'static str)> {
    let (gen, file) = match id {
        0xA0C8 => (Gen::Cavs25, "sof-tgl.ri"),
        0x43C8 => (Gen::Cavs25, "sof-tgl-h.ri"),
        0x51C8..=0x51CF => (Gen::Cavs25, "sof-adl.ri"),
        0x54C8 => (Gen::Cavs25, "sof-adl-n.ri"),
        0x7AD0 | 0x7A50 => (Gen::Cavs25, "sof-adl-s.ri"),
        0x7E28 | 0x7728 => (Gen::Ace1, "sof-mtl.ri"),
        0x7F50 => (Gen::Ace1, "sof-arl-s.ri"),
        0xA828 => (Gen::Ace2, "sof-lnl.ri"),
        0xE328 | 0xE428 => (Gen::Ace3, "sof-ptl.ri"),
        0x4D28 => (Gen::Ace3, "sof-wcl.ri"),
        _ => return None,
    };
    let archive = match gen {
        Gen::Cavs25 => "cavs25",
        Gen::Ace1 => "ace1",
        Gen::Ace2 => "ace2",
        Gen::Ace3 => "ace3",
    };
    Some((gen, archive, file))
}

/// Cambia un registro PCI del controller: quale, i bit da togliere, i bit da mettere.
pub type Pci = Box<dyn Fn(u8, u32, u32) + Send>;

/// Ciò che il kernel trova sulla macchina.
pub struct Kit {
    pub gen: Gen,
    /// I registri del DSP (BAR 4).
    pub dsp: Box<dyn Bus>,
    pub pci: Pci,
    pub firmware: Vec<u8>,
    pub mics: Mics,
}

// Registri aggiunti al controller HDA. Le parti facoltative sono in una catena: numero e indirizzo della prossima.
const CHAIN: usize = 0x14;
const PP: usize = 3;
const SPIB: usize = 4;
const LINKS: usize = 2;
/// Regole del risparmio di energia sul bus, e quanto tenersi pronti (µs).
const EM2: usize = 0x1030;
const LTRP: usize = 0x1048;
/// Posizione di un flusso, uno ogni 32 byte.
const DPIB: usize = 0x1084;

/// Bit 31 di un messaggio (c'è) e di una conferma (letto).
const TOP: u32 = 1 << 31;
/// Stato della ROM: pronta a ricevere il firmware, firmware partito.
const READY: u32 = 1;
const ENTERED: u32 = 5;

/// Dove stanno i messaggi e lo stato: dal DSP e al DSP (messaggio, conferma, seconda parola), ROM, casella per il DSP.
struct Regs {
    from: [usize; 3],
    to: [usize; 3],
    rom: usize,
    mail: usize,
}

const CAVS: Regs = Regs { from: [0xC0, 0xC4, 0xC8], to: [0xD0, 0xD4, 0xD8], rom: 0x8_0000, mail: 0xA_0000 };
const ACE1: Regs = Regs { from: [0x7_3200, 0x7_3204, 0x7_3300], to: [0x7_3210, 0x7_3214, 0x7_3380], rom: 0x16_3200, mail: 0x18_8000 };
const ACE2: Regs = Regs { rom: 0x16_0200, ..ACE1 };

/// Nuclei del DSP, fino alla 14ª generazione; poi l'alimentazione del blocco e il nucleo principale.
const ADSPCS: usize = 0x04;
const BLOCK: usize = 0x1000;
const CORE: usize = 0x17_8D04;

/// Il modulo del firmware che copia campioni fra due collegamenti: l'unico che si usa.
const COPIER: [u8; 16] = [0x83, 0x0C, 0xA0, 0x9B, 0x12, 0xCA, 0x83, 0x4A, 0x94, 0x3C, 0x1F, 0xA2, 0xE8, 0x2F, 0x9D, 0xDA];

/// Il file del firmware: da dove comincia ciò che si manda, numero del copiatore, quanto lavora per ogni misura di blocco
/// (byte dentro, byte fuori, cicli).
#[derive(Debug, PartialEq, Eq)]
struct Image {
    at: usize,
    copier: u32,
    costs: Vec<[u32; 3]>,
}

impl Image {
    fn parse(f: &[u8]) -> Option<Image> {
        let u32at = |at: usize| Some(u32::from_le_bytes(f.get(at..at + 4)?.try_into().ok()?));
        let at = (u32at(0)? == 0x3145_4124).then_some(u32at(4)? as usize)?;
        let head = at.checked_add(0x2000)?;
        let (list, n) = (head + u32at(head + 4)? as usize, u32at(head + 36)? as usize);
        let k = (0..n.min(256)).find(|k| f.get(list + 116 * k + 12..).is_some_and(|m| m.starts_with(&COPIER)))?;
        let conf = u32at(list + 116 * k + 68)?;
        let costs = (conf & 0xFFFF..).take(conf as usize >> 16).map_while(|i| {
            let c = list + 116 * n + 44 * i as usize;
            Some([u32at(c + 24)?, u32at(c + 28)?, u32at(c + 36)?])
        });
        Some(Image { at, copier: k as u32, costs: costs.collect() })
    }

    fn cost(&self, inp: u32, out: u32) -> u32 {
        self.costs.iter().filter(|c| c[..2] == [inp, out]).map(|c| c[2]).max().unwrap_or(0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Off,
    /// Il firmware sta entrando; poi si aspetta che si presenti. Fino a quando.
    Loading(u64),
    Greeting(u64),
    Ready,
}

/// Il microfono aperto.
struct Tap {
    buf: Mem,
    size: usize,
    frame: usize,
    lap: Lap,
}

pub struct Sof {
    hda: Hda,
    dsp: Box<dyn Bus>,
    pci: Pci,
    gen: Gen,
    r: &'static Regs,
    /// Il firmware, come lo legge la ROM: si tiene per il risveglio. In coda una pagina per ciò che si butta.
    code: Mem,
    size: usize,
    image: Image,
    mics: Mics,
    /// Parti facoltative del controller.
    pp: usize,
    spib: usize,
    links: Option<usize>,
    state: State,
    /// La porta del microfono, in fondo a quelle dei codec.
    mic: usize,
    tap: Option<Tap>,
    /// La porta del microfono è cambiata e il motore non lo sa ancora.
    news: bool,
    /// Com'era `LTRP` prima della partenza.
    guard: u32,
}

/// Cambia i bit `mask` di un registro.
fn edit(b: &dyn Bus, at: usize, mask: u32, v: u32) {
    b.write(at, 4, b.read(at, 4) & !mask | v);
}

/// Aspetta che i bit `mask` valgano `v`.
fn until(b: &dyn Bus, us: u64, at: usize, mask: u32, v: u32) -> bool {
    wait(b, us, |b| b.read(at, 4) & mask == v)
}

/// Lascia passare il tempo.
fn rest(b: &dyn Bus, us: u64) {
    wait(b, us, |_| false);
}

/// Cambia un interruttore del blocco di alimentazione (bit 16 o altro) e aspetta la risposta. Appena dopo il cambio la risposta
/// balla: si guarda dopo un millisecondo.
fn power(b: &dyn Bus, at: usize, ask: u32, answer: (usize, u32), on: bool) -> bool {
    edit(b, at, ask, if on { ask } else { 0 });
    rest(b, 1000);
    until(b, 50_000, answer.0, answer.1, if on { answer.1 } else { 0 })
}

/// Il controller con il suo DSP, o da solo se il DSP non parte. `None`: non risponde, o non ha porte.
pub fn card(bus: Box<dyn Bus>, kit: Kit) -> Option<Box<dyn Card>> {
    // Mentre il controller si resetta il suo orologio non deve fermarsi.
    (kit.pci)(0x48, 1 << 6, 0);
    let mut hda = Hda::bare(bus)?;
    (kit.pci)(0x48, 0, 1 << 6);
    let code = Image::parse(&kit.firmware).and_then(|i| {
        let body = &kit.firmware[i.at..];
        let size = body.len().next_multiple_of(4096);
        let mut code = hda.bus.dma(size + 4096)?;
        code.bytes()[..body.len()].copy_from_slice(body);
        Some((i, code, size))
    });
    let card: Box<dyn Card> = match code {
        Some((image, code, size)) => Box::new(Sof::new(hda, kit, image, code, size)),
        None => Box::new(hda),
    };
    (!card.ports().is_empty()).then_some(card)
}

impl Sof {
    fn new(hda: Hda, Kit { gen, dsp, pci, mics, .. }: Kit, image: Image, code: Mem, size: usize) -> Sof {
        let r = match gen {
            Gen::Cavs25 => &CAVS,
            Gen::Ace1 => &ACE1,
            _ => &ACE2,
        };
        let mut s = Sof { hda, dsp, pci, gen, r, code, size, image, mics, pp: 0, spib: 0, links: None, state: State::Off, mic: usize::MAX, tap: None, news: false, guard: 0 };
        s.parts();
        // Un flusso d'ingresso e uno d'uscita per il DSP: ce ne sono sette e nove.
        if s.pp != 0 && s.spib != 0 && s.hda.streams.0 > 1 && s.hda.streams.1 > 1 {
            s.hda.kept = 1;
            if s.ignite() {
                let fmts = if s.mics.bits == 16 { Fmt::S16 } else { Fmt::S32 }.bit();
                // Quattro millesimi di secondo se li tiene il DSP.
                let port = Port { input: true, kind: Kind::Mic, ch: 1 << (s.mics.ch - 1), loose: false, rates: rates(&[48_000]), fmts, plugged: false, fifo: 192 };
                s.mic = s.hda.add(port);
            }
        }
        s
    }

    /// Percorre la catena delle parti facoltative del controller.
    fn parts(&mut self) {
        let b = &*self.hda.bus;
        let mut at = b.read(CHAIN, 2) as usize;
        for _ in 0..10 {
            if at == 0 || at >= 0x4000 {
                break;
            }
            let head = b.read(at, 4) as usize;
            match head >> 16 & 0xFFF {
                PP => self.pp = at,
                SPIB => self.spib = at,
                LINKS => self.links = Some(at),
                _ => {}
            }
            at = head & 0xFFFF;
        }
    }

    /// Il flusso del microfono (e, mentre il DSP parte, quello che lo tiene sveglio), e quello che porta il firmware.
    fn ear(&self) -> usize {
        self.hda.streams.0 - 1
    }

    fn feeder(&self) -> usize {
        self.hda.streams.0 + self.hda.streams.1 - 1
    }

    fn sd(index: usize) -> usize {
        SD + 0x20 * index
    }

    /// Il flusso `index` è del DSP (o torna del codec).
    fn part(&self, index: usize, on: bool) {
        edit(&*self.hda.bus, self.pp + 4, 1 << index, (on as u32) << index);
    }

    /// Accende il DSP e comincia a dargli il firmware; il resto lo fa `poll`. Falso: spento, si fa senza.
    fn ignite(&mut self) -> bool {
        edit(&*self.hda.bus, self.pp + 4, 0, 1 << 30);
        if self.gen >= Gen::Ace2 {
            self.yield_mics();
        }
        if self.gen.old() {
            // Finché parte, niente risparmio di energia: orologio del DSP, bus, blocco spento.
            (self.pci)(0x48, 1 << 1, 0);
            (self.pci)(0x44, 0, 1 << 2);
            edit(&*self.hda.bus, EM2, 1 << 13, 0);
            // Il consumo sale di colpo: un flusso che gira a vuoto tiene pronta l'alimentazione.
            let (ear, spare) = (self.ear(), self.code.bus + self.size as u64);
            self.part(ear, true);
            self.hda.prime(Self::sd(ear), spare, 2048, 0x40, ear as u32 + 1);
            self.guard = self.hda.bus.read(LTRP, 1);
            self.hda.bus.write(LTRP, 1, self.guard & !0x3F | 95 & 0x3F);
            self.hda.go(Self::sd(ear));
        }
        let feeder = self.feeder();
        let tag = self.hda.streams.1 as u32;
        self.part(feeder, true);
        self.hda.prime(Self::sd(feeder), self.code.bus, self.size / 2, 0x40, tag);
        // Quanto c'è da leggere: oltre non va.
        edit(&*self.hda.bus, self.spib + 4, 0, 1 << feeder);
        self.hda.bus.write(self.spib + 8 + 8 * feeder, 4, self.size as u32);
        self.down();
        if !self.block() || !(0..3).any(|_| self.rom(tag) || self.off()) {
            self.fed();
            self.fail();
            edit(&*self.hda.bus, self.pp + 4, 1 << 30, 0);
            return false;
        }
        self.hda.go(Self::sd(feeder));
        self.state = State::Loading(self.dsp.now_us() + 3_000_000);
        true
    }

    /// Core Ultra: accende il blocco del DSP e il pezzo che tiene i suoi registri.
    fn block(&self) -> bool {
        let (ask, answer) = if self.gen >= Gen::Ace3 { (0x1D20, 0x1D24) } else { (0x1D18, 0x1D1C) };
        self.gen.old() || power(&*self.dsp, BLOCK, 1 << 16, (BLOCK, 1 << 24), true) && power(&*self.dsp, ask, 1, (answer, 1), true)
    }

    /// Accende il nucleo principale e aspetta che la sua ROM chieda il firmware sul flusso `tag`.
    fn rom(&self, tag: u32) -> bool {
        let b = &*self.dsp;
        let [ask, ack, _] = self.r.to;
        let load = TOP | 0x0100_4000 | (tag - 1) << 9;
        if self.gen.old() {
            edit(b, ADSPCS, 0, 1 << 16);
            if !until(b, 50_000, ADSPCS, 1 << 24, 1 << 24) {
                return false;
            }
            // I collegamenti coi codec seriali non danno loro il passo.
            (0..3).for_each(|i| edit(b, 0x1_0004 + 0x1000 * i, 0, 0x0300_0000));
            b.write(ask, 4, load);
            edit(b, ADSPCS, 1, 0);
            if !until(b, 50_000, ADSPCS, 1, 0) {
                return false;
            }
            edit(b, ADSPCS, 1 << 8, 0);
        } else {
            b.write(ask, 4, load);
            edit(b, CORE, 3 << 24, 2 << 24); // comanda il computer
            if !power(b, CORE, 1, (CORE, 1 << 8), true) {
                return false;
            }
        }
        if !until(b, 500_000, ack, TOP, TOP) {
            return false;
        }
        b.write(ack, 4, b.read(ack, 4) | TOP);
        until(b, 300_000, self.r.rom, 0xFF_FFFF, READY)
    }

    /// Spegne il nucleo principale. Sempre falso.
    fn off(&self) -> bool {
        let b = &*self.dsp;
        if self.gen.old() {
            edit(b, ADSPCS, 0, 1 << 8);
            edit(b, ADSPCS, 0, 1);
            until(b, 50_000, ADSPCS, 1, 1);
            edit(b, ADSPCS, 1 << 16, 0);
            until(b, 50_000, ADSPCS, 1 << 24, 0);
        } else if b.read(CORE, 4) & 1 != 0 {
            power(b, CORE, 1, (CORE, 1 << 8), false);
        }
        false
    }

    /// Spegne tutto il DSP, anche se l'ha lasciato acceso qualcun altro.
    fn down(&self) {
        let b = &*self.dsp;
        if self.gen.old() {
            self.off();
        } else if b.read(BLOCK, 4) >> 16 & 1 == 1 {
            self.off();
            power(b, BLOCK, 1 << 16, (BLOCK, 1 << 24), false);
        }
    }

    /// Il firmware è entrato, o non entrerà più: i flussi della partenza si fermano e l'energia torna a risparmiarsi.
    fn fed(&mut self) {
        let feeder = self.feeder();
        self.hda.stop(Self::sd(feeder));
        edit(&*self.hda.bus, self.spib + 4, 1 << feeder, 0);
        self.hda.bus.write(self.spib + 8 + 8 * feeder, 4, 0);
        self.part(feeder, false);
        if self.gen.old() {
            let ear = self.ear();
            self.hda.stop(Self::sd(ear));
            self.part(ear, false);
            edit(&*self.hda.bus, EM2, 0, 1 << 13);
            (self.pci)(0x48, 0, 1 << 1);
            (self.pci)(0x44, 1 << 2, 0);
            self.hda.bus.write(LTRP, 1, self.guard);
        }
    }

    /// Il DSP non parte o si è rotto: spento. I codec vanno avanti da soli.
    fn fail(&mut self) {
        self.down();
        (self.state, self.news) = (State::Off, true);
        if let Some(p) = self.hda.ports.get_mut(self.mic) {
            p.plugged = false;
        }
    }

    /// Dai Core Ultra 200 V i microfoni sono del controller finché non li si lascia al DSP.
    fn yield_mics(&self) {
        if let Some(l) = self.links {
            let b = &*self.hda.bus;
            for at in (0..=b.read(l + 4, 4) as usize & 0xF).map(|i| l + 0x40 + 0x40 * i) {
                let cap = b.read(at, 4);
                if cap >> 28 & 1 == 1 && cap >> 26 & 1 == 1 && b.read(at + 0x20, 4) >> 24 == 0xC1 {
                    edit(b, at + 4, 0, 1 << 4);
                }
            }
        }
    }

    /// Il prossimo messaggio del DSP, confermato: serve prima di poterne ricevere un altro.
    fn next(&self) -> Option<(u32, u32)> {
        let b = &*self.dsp;
        let [at, ack, more] = self.r.from;
        let m = b.read(at, 4);
        if m & TOP == 0 {
            return None;
        }
        let x = b.read(more, 4);
        b.write(at, 4, m);
        edit(b, ack, TOP, if self.gen.old() { TOP } else { 0 });
        Some((m & !TOP, x))
    }

    /// Manda un messaggio e aspetta la risposta. Se il DSP tace, o è caduto, lo si spegne: chi viene dopo non aspetta.
    fn tell(&mut self, m: u32, more: u32, body: &[u32]) -> Result<(), Error> {
        if self.state != State::Ready {
            return Err(Error::Lost);
        }
        let r = self.ask(m, more, body);
        if r == Err(Error::Lost) {
            self.fail();
        }
        r
    }

    fn ask(&self, m: u32, more: u32, body: &[u32]) -> Result<(), Error> {
        let b = &*self.dsp;
        let [at, ack, ext] = self.r.to;
        if !until(b, 500_000, at, TOP, 0) {
            return Err(Error::Lost);
        }
        body.iter().enumerate().for_each(|(i, w)| b.write(self.r.mail + 4 * i, 4, *w));
        b.write(ext, 4, more);
        b.write(at, 4, m | TOP);
        let end = b.now_us() + 500_000;
        let said = loop {
            match self.next() {
                Some((r, _)) if r >> 29 & 1 == 1 => break r,
                Some(n) if crashed(n) => return Err(Error::Lost),
                _ if b.now_us() > end => return Err(Error::Lost),
                _ => core::hint::spin_loop(),
            }
        };
        if b.read(ack, 4) & TOP != 0 {
            b.write(ack, 4, b.read(ack, 4) | TOP);
        }
        if said & 0xFF_FFFF == 0 { Ok(()) } else { Err(Error::Unsupported) }
    }

    /// Un messaggio per una catena di moduli: `what` 17 creala, 18 toglila, 19 cambia stato.
    fn chain(&mut self, what: u32, n: u32, low: u32) -> Result<(), Error> {
        self.tell(what << 24 | n << 16 | low, 0, &[])
    }

    /// Un copiatore, solo nella sua catena: collegamento `node`, e le sue regolazioni.
    fn copier(&mut self, n: u32, node: u32, setup: &[u32]) -> Result<(), Error> {
        let (ch, bits) = (self.mics.ch as u32, self.mics.bits as u32);
        // Un millisecondo per volta.
        let block = 48 * ch * bits / 8;
        // La memoria della catena, in pagine: i conti sono quelli del firmware.
        self.chain(17, n, (697 + 8 * (128 + block.next_multiple_of(64))).div_ceil(4096))?;
        let shape = [48_000, bits, u32::MAX << (4 * ch) | 0x3210 & !(u32::MAX << (4 * ch)), [0, 1, 3, 4][ch as usize - 1], 0, 1 << 16 | bits << 8 | ch];
        let mut m = vec![self.image.cost(block, block), block, block, 1];
        m.extend(shape);
        m.extend(shape);
        m.extend([0, node, 4 * block, setup.len() as u32]);
        m.extend(setup);
        self.tell(1 << 30 | n << 16 | self.image.copier, n << 16 | m.len() as u32, &m)
    }

    /// Dal copiatore dei microfoni (catena 1) a quello del computer (catena 0): unisce o separa.
    fn wire(&mut self, on: bool) -> Result<(), Error> {
        let id = self.image.copier;
        self.tell(1 << 30 | if on { 5 } else { 6 } << 24 | 1 << 16 | id, id, &[])
    }

    /// I registri del flusso `index` dalla parte del collegamento.
    fn far(&self, index: usize) -> usize {
        self.pp + 0x10 + 0x10 * (self.hda.streams.0 + self.hda.streams.1 + index)
    }

    /// Costruisce il microfono nel DSP e lo mette in moto; il flusso del controller è già pronto.
    fn build(&mut self) -> Result<(), Error> {
        let (ear, tag) = (self.ear(), self.ear() as u32 + 1);
        self.copier(0, 1 << 8 | tag - 1, &[])?;
        let mut setup = self.mics.setup.clone();
        let far = self.far(ear);
        if self.gen >= Gen::Ace2 {
            // Qui i microfoni arrivano da un flusso del controller: lo si prepara, e si dice al DSP qual è.
            let b = &*self.hda.bus;
            for v in [1, 0] {
                edit(b, far, 1, v);
                until(b, 3000, far, 1, v);
            }
            edit(b, far, 0xF << 20, tag << 20);
            let ch = if self.mics.bits == 16 { self.mics.ch.div_ceil(2) } else { self.mics.ch };
            b.write(far + 4, 2, format_word(Config::new(48_000, ch, Fmt::S32), 32).ok_or(Error::Unsupported)?);
            setup.extend([0x1000, 148, 0x0101, tag - 1, tag, 1]);
            setup.resize(setup.len() + 33, 0);
        }
        self.copier(1, 0xB << 8 | self.mics.index as u32, &setup)?;
        self.wire(true)?;
        self.chain(19, 0, 3)?;
        self.chain(19, 1, 3)?;
        if self.gen >= Gen::Ace2 {
            edit(&*self.hda.bus, far, 0, 2);
        }
        self.chain(19, 0, 4)?;
        self.chain(19, 1, 4)
    }

    /// Ferma il microfono e lo toglie dal DSP. Va bene anche a metà: ciò che non c'è risponde con un errore.
    fn dismantle(&mut self) {
        let ear = self.ear();
        let _ = self.chain(19, 1, 3);
        let _ = self.chain(19, 0, 3);
        self.hda.stop(Self::sd(ear));
        if self.gen >= Gen::Ace2 {
            edit(&*self.hda.bus, self.far(ear), 2, 0);
        }
        let _ = self.chain(19, 1, 2);
        let _ = self.chain(19, 0, 2);
        let _ = self.wire(false);
        let _ = self.chain(18, 1, 0);
        let _ = self.chain(18, 0, 0);
        if self.gen >= Gen::Ace2 {
            edit(&*self.hda.bus, self.far(ear), 0xF << 20, 0);
        }
        self.part(ear, false);
        if self.gen.old() {
            edit(&*self.hda.bus, EM2, 0, 1 << 13);
        }
    }

    /// Un passo della partenza, o i messaggi arrivati da soli.
    fn step(&mut self) {
        let now = self.dsp.now_us();
        match self.state {
            State::Off => {}
            State::Loading(end) => {
                if self.dsp.read(self.r.rom, 4) & 0xFF_FFFF == ENTERED {
                    self.fed();
                    self.state = State::Greeting(now + 2_000_000);
                } else if now > end {
                    self.fed();
                    self.fail();
                }
            }
            // Il firmware si presenta: avviso numero 8.
            State::Greeting(end) => match self.next() {
                Some((m, _)) if m >> 24 == 27 && m >> 16 & 0xFF == 8 => {
                    (self.state, self.news) = (State::Ready, true);
                    self.hda.ports[self.mic].plugged = true;
                }
                None if now > end => self.fail(),
                _ => {}
            },
            State::Ready => {
                while let Some(n) = self.next() {
                    if crashed(n) {
                        return self.fail();
                    }
                }
            }
        }
    }
}

/// Avviso numero 10: il firmware si è fermato per un errore.
fn crashed((m, _): (u32, u32)) -> bool {
    m >> 24 == 27 && m >> 16 & 0xFF == 10
}

impl Card for Sof {
    fn name(&self) -> &str {
        match self.hda.name() {
            "" => "Intel Smart Sound",
            n => n,
        }
    }

    fn ports(&self) -> &[Port] {
        self.hda.ports()
    }

    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        if port != self.mic {
            return self.hda.open(port, c);
        }
        if self.state != State::Ready || self.tap.is_some() {
            return Err(Error::Lost);
        }
        let word = format_word(c, 32).ok_or(Error::Unsupported)?;
        let half = RING / 2 / (128 * c.frame()) * (128 * c.frame());
        let buf = self.hda.bus.dma(RING).ok_or(Error::NoSpace)?;
        let ear = self.ear();
        self.part(ear, true);
        if self.gen.old() {
            edit(&*self.hda.bus, EM2, 1 << 13, 0);
        }
        self.hda.prime(Self::sd(ear), buf.bus, half, word, ear as u32 + 1);
        self.tap = Some(Tap { buf, size: 2 * half, frame: c.frame(), lap: Lap::default() });
        self.build().inspect(|_| self.hda.go(Self::sd(ear))).inspect_err(|_| self.close(port))
    }

    fn close(&mut self, port: usize) {
        if port != self.mic {
            self.hda.close(port);
        } else if let Some(t) = self.tap.take() {
            self.dismantle();
            self.hda.bus.free(t.buf);
        }
    }

    fn ring(&mut self, port: usize) -> &mut [u8] {
        match &mut self.tap {
            Some(t) if port == self.mic => &mut t.buf.bytes()[..t.size],
            _ if port == self.mic => &mut [],
            _ => self.hda.ring(port),
        }
    }

    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        if port != self.mic {
            return self.hda.pos(port);
        }
        let at = DPIB + 0x20 * self.ear();
        let t = self.tap.as_mut().ok_or(Error::Unsupported)?;
        let now = self.hda.bus.read(at, 4) as usize;
        if now > t.size {
            return Err(Error::Lost);
        }
        Ok(t.lap.go(now, t.size) / t.frame as u64)
    }

    fn raw_mic(&self, port: usize) -> bool {
        port == self.mic
    }

    fn wake(&mut self) {
        (self.pci)(0x48, 1 << 6, 0);
        self.hda.wake();
        (self.pci)(0x48, 0, 1 << 6);
        if self.mic != usize::MAX {
            self.hda.ports[self.mic].plugged = false;
            self.ignite();
        }
    }

    fn poll(&mut self) -> bool {
        self.step();
        core::mem::take(&mut self.news) | self.hda.poll()
    }
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../scarta/src/lzma.rs"]
mod lzma;

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::String};
    use blake2::{Blake2s256, Digest};

    /// I file veri di `firmware/sof`, aperti come fa il kernel: ci sono tutti, sono quelli in elenco, e se ne capisce la forma.
    #[test]
    fn i_firmware_di_intel() {
        let list = include_str!("../../x86/kernel/src/fwbox.rs");
        let mut seen = 0;
        for id in 0..=0xFFFF {
            let Some((gen, archive, file)) = chip(id) else { continue };
            let b = std::fs::read(format!("../firmware/sof/{archive}.tar.lzma")).unwrap();
            assert!(list.contains(&format!("(SOF, \"{archive}.tar.lzma\", {}, \"{:x}\")", b.len(), Blake2s256::digest(&b))), "{archive}");
            let tar = lzma::apri(&[&b[..5], &b[13..]].concat(), 16 << 20).unwrap();
            let text = |at: usize| String::from_utf8(tar[at..].iter().copied().take_while(|c| *c != 0).collect()).unwrap();
            let mut at = 0;
            while text(at) != file {
                at += 512 + usize::from_str_radix(&text(at + 124), 8).unwrap().next_multiple_of(512);
            }
            let f = &tar[at + 512..][..usize::from_str_radix(&text(at + 124), 8).unwrap()];
            let i = Image::parse(f).unwrap();
            assert_eq!((f.len() - i.at) % 4096, 0, "{file}");
            assert_eq!(i.copier, [4, 5, 5, 3][gen as usize], "{file}");
            // Due microfoni a 32 bit. I firmware più vecchi non dicono quanto costa: zero vuol dire a tutta velocità.
            assert_eq!(i.cost(0x180, 0x180) == 0, gen.old(), "{file}: {:?}", i.costs);
            seen += 1;
        }
        assert_eq!(seen, 20);
    }
}
