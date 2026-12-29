//! Il processore audio (DSP) dei portatili Intel dal 2018 ai Core Ultra. Sta nello stesso dispositivo del
//! controller HDA e senza di lui i microfoni digitali del coperchio non si sentono, e dove i chip sono sul bus SoundWire
//! ([`crate::sdw`]) nemmeno altoparlanti e cuffie. Gli si dà il firmware libero di Intel (Sound Open Firmware), poi gli si parla a
//! messaggi: quelli di prima dell'undicesima generazione in un'altra lingua ([`crate::ipc3`]), e solo per i microfoni.
//!
//! I flussi dei codec HDA restano com'erano, dal controller dritti al codec: il DSP non aggiunge ritardo a ciò che già suona. Se
//! non parte si perde solo ciò che dipende da lui. Ogni porta si costruisce nel DSP quando qualcuno la usa e si toglie dopo: due
//! copiatori in fila, uno dalla parte del computer e uno dalla parte del collegamento.
//!
//! Registri, messaggi e ordine delle operazioni sono quelli di Linux `sound/soc/sof` (GPL-2.0-only OR BSD-3-Clause, Copyright
//! Intel Corporation), usato secondo la BSD-3-Clause: il testo è in `haudio/LICENSE-linux`.

use alloc::{boxed::Box, vec, vec::Vec};

use crate::fmt::Fmt;
use crate::hal::{rates, wait, Bus, Card, Config, Error, Kind, Lap, Mem, Port};
use crate::hda::{format_word, Hda, RING, SD};
use crate::ipc3;
use crate::nhlt::Mics;
use crate::sdca::Codecs;
use crate::sdw::{Io, Line};

/// Generazioni del DSP: Core dall'8ª alla 10ª (Whiskey, Coffee e Comet Lake), Ice Lake, i Pentium Jasper Lake, Core dall'11ª alla 14ª,
/// Core Ultra serie 1 (e 200 H, S), 200 V, serie 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd)]
pub enum Gen {
    Cavs18,
    Cavs20,
    Cavs20n,
    Cavs25,
    Ace1,
    Ace2,
    Ace3,
}

impl Gen {
    /// Prima dei Core Ultra: registri in un altro posto, e altri modi di accendersi.
    fn old(self) -> bool {
        self <= Gen::Cavs25
    }

    /// Prima dell'undicesima generazione: altra lingua.
    fn elder(self) -> bool {
        self < Gen::Cavs25
    }

    /// Alla partenza il consumo sale di colpo.
    fn thirsty(self) -> bool {
        matches!(self, Gen::Cavs20 | Gen::Cavs25)
    }

    /// I nuclei che la ROM vuole accesi alla partenza, uno per bit. Fino alla 14ª generazione.
    fn cores(self) -> u32 {
        match self {
            Gen::Cavs18 | Gen::Cavs20 => 0xF,
            Gen::Cavs20n => 3,
            _ => 1,
        }
    }

    /// Byte di registri che si usano.
    pub fn span(self) -> u64 {
        if self.old() { 0x10_0000 } else { 0x20_0000 }
    }
}

/// Generazione, archivio e file del firmware, dal numero PCI del controller (di Intel, 8086).
pub fn chip(id: u16) -> Option<(Gen, &'static str, &'static str)> {
    let (gen, file) = match id {
        0x9DC8 | 0xA348 | 0x02C8 | 0x06C8 | 0xA3F0 => (Gen::Cavs18, "sof-cnl.ri"),
        0x34C8 | 0x3DC8 => (Gen::Cavs20, "sof-icl.ri"),
        0x38C8 | 0x4DC8 => (Gen::Cavs20n, "sof-jsl.ri"),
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
        Gen::Cavs18 => "cavs18",
        Gen::Cavs20 | Gen::Cavs20n => "cavs20",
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
    /// I microfoni attaccati al DSP.
    pub mics: Option<Mics>,
    /// I collegamenti SoundWire, e se il computer è un Dell (cambia il filo di una presa).
    pub lines: Vec<Line>,
    pub dell: bool,
    /// Il registro del sistema: ci si scrive che chip hanno risposto.
    pub log: fn(&str),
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
/// Nella lingua di prima: dove il DSP scrive i suoi messaggi.
const INBOX: usize = 0x8_1000;
const ACE1: Regs = Regs { from: [0x7_3200, 0x7_3204, 0x7_3300], to: [0x7_3210, 0x7_3214, 0x7_3380], rom: 0x16_3200, mail: 0x18_8000 };
const ACE2: Regs = Regs { rom: 0x16_0200, ..ACE1 };

/// Nuclei del DSP, fino alla 14ª generazione; poi l'alimentazione del blocco e il nucleo principale.
const ADSPCS: usize = 0x04;
const BLOCK: usize = 0x1000;
const CORE: usize = 0x17_8D04;

/// Il modulo del firmware che copia campioni fra due collegamenti: l'unico che si usa.
const COPIER: [u8; 16] = [0x83, 0x0C, 0xA0, 0x9B, 0x12, 0xCA, 0x83, 0x4A, 0x94, 0x3C, 0x1F, 0xA2, 0xE8, 0x2F, 0x9D, 0xDA];

/// Il file del firmware: da dove comincia ciò che si manda, numero del copiatore, quanto lavora per ogni misura di blocco
/// (byte dentro, byte fuori, cicli). Di quelli di prima dell'undicesima generazione conta solo da dove comincia.
#[derive(Debug, PartialEq, Eq)]
struct Image {
    at: usize,
    copier: u32,
    costs: Vec<[u32; 3]>,
}

impl Image {
    fn parse(f: &[u8]) -> Option<Image> {
        let u32at = |at: usize| Some(u32::from_le_bytes(f.get(at..at + 4)?.try_into().ok()?));
        let at = u32at(4)? as usize;
        match u32at(0)? {
            0x6E61_4D58 if at < f.len() => return Some(Image { at, copier: 0, costs: vec![] }),
            0x3145_4124 => {}
            _ => return None,
        }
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

/// Una porta che passa dal DSP. Il suo posto `k` nell'elenco dà le catene: `2k` dalla parte del computer, `2k + 1` dall'altra.
struct Gate {
    port: usize,
    to: To,
    tap: Option<Tap>,
}

/// Dall'altra parte: i microfoni del DSP, o una porta dei chip SoundWire.
#[derive(Clone, Copy, PartialEq, Eq)]
enum To {
    Mics,
    Chip(usize),
}

/// Una porta aperta.
struct Tap {
    buf: Mem,
    size: usize,
    frame: usize,
    /// Il flusso del controller.
    index: usize,
    lap: Lap,
}

/// Campioni come li vede il DSP: canali, bit, quanti contano, e da che parte stanno (0 in alto).
#[derive(Clone, Copy)]
struct Shape(u32, u32, u32, u32);

impl Shape {
    fn words(self) -> [u32; 6] {
        let Shape(ch, bits, real, side) = self;
        [48_000, bits, u32::MAX << (4 * ch) | 0x3210 & !(u32::MAX << (4 * ch)), [0, 1, 3, 4][ch as usize - 1], 0, side << 16 | real << 8 | ch]
    }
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
    mics: Option<Mics>,
    chips: Codecs,
    /// Parti facoltative del controller.
    pp: usize,
    spib: usize,
    links: Option<usize>,
    state: State,
    /// Le porte del DSP, in fondo a quelle dei codec HDA.
    gates: Vec<Gate>,
    /// Le porte sono cambiate e il motore non lo sa ancora.
    news: bool,
    log: fn(&str),
    /// Com'era `LTRP` prima della partenza.
    guard: u32,
}

/// Cambia i bit `mask` di un registro.
pub(crate) fn edit(b: &dyn Bus, at: usize, mask: u32, v: u32) {
    b.write(at, 4, b.read(at, 4) & !mask | v);
}

/// Aspetta che i bit `mask` valgano `v`.
pub(crate) fn until(b: &dyn Bus, us: u64, at: usize, mask: u32, v: u32) -> bool {
    wait(b, us, |b| b.read(at, 4) & mask == v)
}

/// Lascia passare il tempo.
pub(crate) fn rest(b: &dyn Bus, us: u64) {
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
    (!card.ports().is_empty() || card.late()).then_some(card)
}

impl Sof {
    fn new(hda: Hda, Kit { gen, dsp, pci, mut mics, mut lines, dell, log, .. }: Kit, image: Image, code: Mem, size: usize) -> Sof {
        let r = match gen {
            Gen::Ace1 => &ACE1,
            _ if gen.old() => &CAVS,
            _ => &ACE2,
        };
        if gen.elder() {
            // I microfoni vanno a coppie, sempre a 32 bit; i chip SoundWire di allora non li conosciamo.
            lines.clear();
            mics.iter_mut().for_each(|m| (m.ch, m.bits) = (if m.ch > 2 { 4 } else { 2 }, 32));
        }
        let wanted = mics.is_some() || !lines.is_empty();
        let chips = Codecs::new(gen, None, &[], dell, false);
        let mut s = Sof { hda, dsp, pci, gen, r, code, size, image, mics, chips, pp: 0, spib: 0, links: None, state: State::Off, gates: vec![], news: false, log, guard: 0 };
        s.parts();
        // Flussi per il DSP, per verso: uno, o due se ci sono le cuffie con gli altoparlanti. In tutto ce ne sono sette e nove.
        let kept = 1 + !lines.is_empty() as usize;
        if wanted && s.pp != 0 && s.spib != 0 && s.hda.streams.0 > kept && s.hda.streams.1 > kept {
            s.hda.kept = kept;
            s.chips = Codecs::new(gen, s.links, &lines, dell, s.mics.is_some());
            if s.ignite() {
                if let Some(m) = &s.mics {
                    let fmts = if m.bits == 16 { Fmt::S16 } else { Fmt::S32 }.bit();
                    // Quattro millesimi di secondo se li tiene il DSP.
                    let port = Port { input: true, kind: Kind::Mic, ch: 1 << (m.ch - 1), loose: false, rates: rates(&[48_000]), fmts, plugged: false, fifo: 192 };
                    let port = s.hda.add(port);
                    s.gates.push(Gate { port, to: To::Mics, tap: None });
                }
            } else {
                s.hda.kept = 0;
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

    /// Mentre il DSP parte: il flusso che lo tiene sveglio, e quello che porta il firmware.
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
        }
        if self.gen.thirsty() {
            // Un flusso che gira a vuoto tiene pronta l'alimentazione.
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
        if self.gen.old() {
            return true;
        }
        let ok = power(&*self.dsp, BLOCK, 1 << 16, (BLOCK, 1 << 24), true) && power(&*self.dsp, ask, 1, (answer, 1), true);
        if ok && self.hda.kept > 1 {
            edit(&*self.dsp, 0x1D18, 0, 1 << 9); // la parte di SoundWire non si spenga da sola
        }
        ok
    }

    /// Accende il nucleo principale e aspetta che la sua ROM chieda il firmware sul flusso `tag`.
    fn rom(&self, tag: u32) -> bool {
        let b = &*self.dsp;
        let [ask, ack, _] = self.r.to;
        let load = TOP | 0x0100_4000 | (tag - 1) << 9;
        let cores = self.gen.cores();
        self.next(); // l'ultimo messaggio di chi c'era prima
        if self.gen.old() {
            edit(b, ADSPCS, 0, cores << 16);
            if !until(b, 50_000, ADSPCS, cores << 24, cores << 24) {
                return false;
            }
            // I collegamenti coi codec seriali non danno loro il passo.
            (0..if matches!(self.gen, Gen::Cavs20 | Gen::Cavs20n) { 6 } else { 3 }).for_each(|i| edit(b, 0x1_0004 + 0x1000 * i, 0, 0x0300_0000));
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
        if self.gen.old() && cores > 1 {
            self.douse(cores & !1); // gli altri servivano solo alla ROM
        }
        until(b, 300_000, self.r.rom, 0xFF_FFFF, READY)
    }

    /// Fino alla 14ª generazione: spegne questi nuclei, uno per bit.
    fn douse(&self, cores: u32) {
        let b = &*self.dsp;
        edit(b, ADSPCS, 0, cores << 8);
        edit(b, ADSPCS, 0, cores);
        until(b, 50_000, ADSPCS, cores, cores);
        edit(b, ADSPCS, cores << 16, 0);
        until(b, 50_000, ADSPCS, cores << 24, 0);
    }

    /// Spegne i nuclei. Sempre falso.
    fn off(&self) -> bool {
        let b = &*self.dsp;
        if self.gen.old() {
            self.douse(self.gen.cores());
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
        if self.gen.thirsty() {
            let ear = self.ear();
            self.hda.stop(Self::sd(ear));
            self.part(ear, false);
            self.hda.bus.write(LTRP, 1, self.guard);
        }
        if self.gen.old() {
            edit(&*self.hda.bus, EM2, 0, 1 << 13);
            (self.pci)(0x48, 0, 1 << 1);
            (self.pci)(0x44, 1 << 2, 0);
        }
    }

    /// Il DSP non parte o si è rotto: spento. I codec vanno avanti da soli.
    fn fail(&mut self) {
        self.down();
        (self.state, self.news) = (State::Off, true);
        self.chips.stop();
        self.gates.iter().for_each(|g| self.hda.ports[g.port].plugged = false);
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
        let x = b.read(if self.gen.elder() { INBOX + 4 } else { more }, 4);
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
        let elder = self.gen.elder();
        if !until(b, 500_000, at, TOP, 0) {
            return Err(Error::Lost);
        }
        body.iter().enumerate().for_each(|(i, w)| b.write(self.r.mail + 4 * i, 4, *w));
        if !elder {
            b.write(ext, 4, more);
        }
        b.write(at, 4, m | TOP);
        let end = b.now_us() + 500_000;
        let said = loop {
            match self.next() {
                Some(n) if self.crashed(n) => return Err(Error::Lost),
                Some((r, _)) if !elder && r >> 29 & 1 == 1 => break r & 0xFF_FFFF,
                // La risposta è nella casella: lunghezza, comando, esito (sotto zero: no).
                None if elder && b.read(ack, 4) & TOP != 0 => break b.read(self.r.mail + 8, 4) >> 31,
                _ if b.now_us() > end => return Err(Error::Lost),
                _ => core::hint::spin_loop(),
            }
        };
        if b.read(ack, 4) & TOP != 0 {
            b.write(ack, 4, b.read(ack, 4) | TOP);
        }
        if said == 0 { Ok(()) } else { Err(Error::Unsupported) }
    }

    /// Più messaggi nella lingua di prima, fino al primo che non va.
    fn say(&mut self, all: &[Vec<u32>]) -> Result<(), Error> {
        all.iter().try_for_each(|m| self.tell(0, 0, m))
    }

    /// Un messaggio per una catena di moduli: `what` 17 creala, 18 toglila, 19 cambia stato.
    fn chain(&mut self, what: u32, n: u32, low: u32) -> Result<(), Error> {
        self.tell(what << 24 | n << 16 | low, 0, &[])
    }

    /// Un copiatore, solo nella sua catena: collegamento `node`, le sue regolazioni, campioni che entrano e che escono.
    fn copier(&mut self, n: u32, node: u32, setup: &[u32], from: Shape, to: Shape) -> Result<(), Error> {
        // Un millisecondo per volta.
        let block = 48 * from.0 * from.1 / 8;
        // La memoria della catena, in pagine: i conti sono quelli del firmware.
        self.chain(17, n, (697 + 8 * (128 + block.next_multiple_of(64))).div_ceil(4096))?;
        let mut m = vec![self.image.cost(block, block), block, block, 1];
        m.extend(from.words());
        m.extend(to.words());
        m.extend([0, node, 4 * block, setup.len() as u32]);
        m.extend(setup);
        self.tell(1 << 30 | n << 16 | self.image.copier, n << 16 | m.len() as u32, &m)
    }

    /// Dal copiatore della catena `from` a quello della catena `to`: unisce o separa.
    fn wire(&mut self, from: u32, to: u32, on: bool) -> Result<(), Error> {
        let id = self.image.copier;
        self.tell(1 << 30 | if on { 5 } else { 6 } << 24 | from << 16 | id, to << 16 | id, &[])
    }

    /// I registri del flusso `index` dalla parte del collegamento.
    fn far(&self, index: usize) -> usize {
        self.pp + 0x10 + 0x10 * (self.hda.streams.0 + self.hda.streams.1 + index)
    }

    /// La porta `k` entra? Il suo numero di flusso, e le catene: quella da cui parte il suono e quella dove arriva.
    fn road(&self, k: usize, index: usize) -> (bool, u32, u32, u32) {
        let input = index < self.hda.streams.0;
        let (near, far) = (2 * k as u32, 2 * k as u32 + 1);
        if input { (true, index as u32 + 1, far, near) } else { (false, (index - self.hda.streams.0) as u32 + 1, near, far) }
    }

    /// Ciò che il DSP deve sapere dell'altra parte: collegamento, regolazioni, campioni, e i canali da 32 bit che passano.
    fn other(&self, to: To, input: bool, tag: u32) -> Result<(u32, Vec<u32>, Shape, u8), Error> {
        // Dai Core Ultra 200 V il DSP arriva ai collegamenti da un flusso del controller: gli si dice qual è.
        let flow = |device: u32, mask: u32| {
            let mut v = vec![0x1000, 148, 0x0101, tag - 1, tag, 1, device, mask];
            v.resize(39, 0);
            v
        };
        let new = self.gen >= Gen::Ace2;
        match to {
            To::Mics => {
                let m = self.mics.as_ref().ok_or(Error::Unsupported)?;
                let mut setup = m.setup.clone();
                setup.extend(if new { flow(0, 0) } else { vec![] });
                let (ch, bits) = (m.ch as u32, m.bits as u32);
                Ok((0xB << 8 | m.index as u32, setup, Shape(ch, bits, bits, 1), if m.bits == 16 { m.ch.div_ceil(2) } else { m.ch }))
            }
            To::Chip(o) => {
                let kind = if input { 0x11 } else { 0x10 } << 8;
                let parts = &self.chips.outs[o].parts;
                let mut setup = vec![0, parts.len() as u32];
                let mut flows = vec![];
                let mut node = 0x50; // un gruppo, quando sono più di uno
                for &p in parts {
                    let (gate, link) = self.chips.gate(p);
                    let device = if new { (link as u32) << 8 | p.1 as u32 } else { kind | gate };
                    setup.extend([device, 3]);
                    flows.extend(if new { flow(device, 3) } else { vec![] });
                    node = if parts.len() == 1 { gate } else { node };
                }
                setup.resize(34, 0);
                setup.extend(flows);
                Ok((kind | node, setup, Shape(2, 32, 24, 0), 2))
            }
        }
    }

    /// Costruisce la porta `k` nel DSP e la mette in moto; il flusso del controller è già pronto.
    fn build(&mut self, k: usize, index: usize) -> Result<(), Error> {
        let (input, tag, first, last) = self.road(k, index);
        if let (true, Some(m), Some(t)) = (self.gen.elder(), &self.mics, &self.gates[k].tap) {
            let all = ipc3::open(m.ch as u32 / 2, tag, t.buf.bus as u32, t.size as u32);
            self.say(&all)?;
            self.hda.go(Self::sd(index));
            return self.say(&[ipc3::run(true)]);
        }
        let (node, setup, shape, ch) = self.other(self.gates[k].to, input, tag)?;
        let near = if let To::Mics = self.gates[k].to { shape } else { Shape(2, 32, 32, 1) };
        let host = (input as u32) << 8 | tag - 1;
        if input {
            self.copier(last, host, &[], near, near)?;
        } else {
            self.copier(first, host, &[], near, near)?;
        }
        let far = self.far(index);
        if self.gen >= Gen::Ace2 {
            let b = &*self.hda.bus;
            for v in [1, 0] {
                edit(b, far, 1, v);
                until(b, 3000, far, 1, v);
            }
            edit(b, far, 0xF << 20, tag << 20);
            b.write(far + 4, 2, format_word(Config::new(48_000, ch, Fmt::S32), 32).ok_or(Error::Unsupported)?);
        }
        if input {
            self.copier(first, node, &setup, shape, near)?;
        } else {
            self.copier(last, node, &setup, near, shape)?;
        }
        self.wire(first, last, true)?;
        if !input {
            self.hda.go(Self::sd(index));
        }
        self.chain(19, last, 3)?;
        self.chain(19, first, 3)?;
        if self.gen >= Gen::Ace2 {
            edit(&*self.hda.bus, far, 0, 2);
        }
        self.chain(19, last, 4)?;
        self.chain(19, first, 4)?;
        if input {
            self.hda.go(Self::sd(index));
        }
        Ok(())
    }

    /// Ferma la porta `k` e la toglie dal DSP. Va bene anche a metà: ciò che non c'è risponde con un errore.
    fn dismantle(&mut self, k: usize, index: usize) {
        let (_, _, first, last) = self.road(k, index);
        if let (true, Some(m)) = (self.gen.elder(), &self.mics) {
            let pairs = m.ch as u32 / 2;
            let _ = self.say(&[ipc3::run(false)]);
            self.hda.stop(Self::sd(index));
            ipc3::shut(pairs).into_iter().for_each(|m| _ = self.say(&[m]));
            return self.part(index, false);
        }
        let _ = self.chain(19, first, 3);
        let _ = self.chain(19, last, 3);
        self.hda.stop(Self::sd(index));
        if self.gen >= Gen::Ace2 {
            edit(&*self.hda.bus, self.far(index), 2, 0);
        }
        let _ = self.chain(19, first, 2);
        let _ = self.chain(19, last, 2);
        let _ = self.wire(first, last, false);
        let _ = self.chain(18, first, 0);
        let _ = self.chain(18, last, 0);
        if self.gen >= Gen::Ace2 {
            edit(&*self.hda.bus, self.far(index), 0xF << 20, 0);
        }
        self.part(index, false);
    }

    /// Un flusso libero, dal fondo: di quelli che i codec HDA non usano.
    fn spare(&self, input: bool) -> Option<usize> {
        let end = self.hda.streams.0 + if input { 0 } else { self.hda.streams.1 };
        (end - self.hda.kept..end).rev().find(|i| !self.gates.iter().filter_map(|g| g.tap.as_ref()).any(|t| t.index == *i))
    }

    /// Il posto di una porta fra quelle del DSP.
    fn gate(&self, port: usize) -> Option<usize> {
        self.gates.iter().position(|g| g.port == port)
    }

    /// Accende la strada della porta `k` dentro i chip e nel DSP.
    fn start(&mut self, k: usize, index: usize) -> Result<(), Error> {
        let (input, tag, ..) = self.road(k, index);
        let To::Chip(o) = self.gates[k].to else { return self.build(k, index) };
        let io = Io { dsp: &*self.dsp, hda: &*self.hda.bus };
        self.chips.bind(&io, o, tag);
        self.chips.light(&io, o, true).map_err(|_| Error::Lost)?;
        // Chi ascolta comincia dal chip, chi suona ci arriva per ultimo.
        if input {
            self.chips.turn(&io, o, true).map_err(|_| Error::Lost)?;
            return self.build(k, index);
        }
        self.build(k, index)?;
        let io = Io { dsp: &*self.dsp, hda: &*self.hda.bus };
        self.chips.turn(&io, o, true).map_err(|_| Error::Lost)
    }

    /// Le porte dei chip SoundWire com'è adesso ogni presa; la prima volta nascono.
    fn mirror(&mut self) {
        if self.chips.ready() && !self.gates.iter().any(|g| g.to != To::Mics) {
            self.chips.found().for_each(|c| (self.log)(&c));
        }
        for (o, out) in self.chips.outs.iter().enumerate() {
            let port = match self.gates.iter().find(|g| g.to == To::Chip(o)) {
                Some(g) => g.port,
                None => {
                    // Oltre la posizione che dichiara, il DSP ha già preso il millisecondo dopo.
                    let port = self.hda.add(Port { input: out.input, kind: out.kind, ch: 0b10, loose: false, rates: rates(&[48_000]), fmts: Fmt::S32.bit(), plugged: false, fifo: if out.input { 192 } else { 48 } });
                    self.gates.push(Gate { port, to: To::Chip(o), tap: None });
                    port
                }
            };
            self.hda.ports[port].plugged = out.plugged;
        }
        self.news = true;
    }

    /// Un passo della partenza, o i messaggi arrivati da soli.
    fn step(&mut self) {
        let now = self.dsp.now_us();
        match self.state {
            State::Off => {}
            State::Loading(end) => {
                // Si guarda di rado: può aver già parlato, e cambiato lo stato.
                if self.dsp.read(self.r.rom, 4) & 0xFF_FFFF == ENTERED || self.dsp.read(self.r.from[0], 4) & TOP != 0 {
                    self.fed();
                    self.state = State::Greeting(now + 2_000_000);
                } else if now > end {
                    self.fed();
                    self.fail();
                }
            }
            // Il firmware si presenta: avviso numero 8, o il saluto della lingua di prima.
            State::Greeting(end) => match self.next() {
                Some(n) if self.crashed(n) => self.fail(),
                Some((m, x)) if if self.gen.elder() { x == ipc3::HELLO } else { m >> 16 == 27 << 8 | 8 } => {
                    if self.gen == Gen::Cavs20 {
                        // Ice Lake vuole il quarto nucleo acceso, ma fermo.
                        let b = &*self.dsp;
                        edit(b, ADSPCS, 0, 1 << 19);
                        until(b, 50_000, ADSPCS, 1 << 27, 1 << 27);
                        edit(b, ADSPCS, 1 << 3, 0);
                        until(b, 50_000, ADSPCS, 1 << 3, 0);
                    }
                    (self.state, self.news) = (State::Ready, true);
                    if let Some(g) = self.gates.iter().find(|g| g.to == To::Mics) {
                        self.hda.ports[g.port].plugged = true;
                    }
                    self.chips.start();
                }
                None if now > end => self.fail(),
                _ => {}
            },
            State::Ready => {
                while let Some(n) = self.next() {
                    if self.crashed(n) {
                        return self.fail();
                    }
                }
                if self.chips.poll(&Io { dsp: &*self.dsp, hda: &*self.hda.bus }) {
                    self.mirror();
                }
            }
        }
    }

    /// Il firmware si è fermato per un errore: avviso numero 10, o la parola d'ordine della lingua di prima.
    fn crashed(&self, (m, _): (u32, u32)) -> bool {
        if self.gen.elder() { m & 0xFFF_F000 == 0xDEA_D000 } else { m >> 16 == 27 << 8 | 10 }
    }
}

impl Card for Sof {
    fn name(&self) -> &str {
        match self.hda.name() {
            // Il nome non cambia quando i chip si presentano; del codec, se ce n'è uno, è solo il monitor.
            n if n.is_empty() || self.hda.kept > 1 => "Intel Smart Sound",
            n => n,
        }
    }

    fn ports(&self) -> &[Port] {
        self.hda.ports()
    }

    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        let Some(k) = self.gate(port) else { return self.hda.open(port, c) };
        if self.state != State::Ready || self.gates[k].tap.is_some() || matches!(self.gates[k].to, To::Chip(_)) && !self.chips.ready() {
            return Err(Error::Lost);
        }
        let word = format_word(c, 32).ok_or(Error::Unsupported)?;
        let half = RING / 2 / (128 * c.frame()) * (128 * c.frame());
        let index = self.spare(self.hda.ports[port].input).ok_or(Error::NoSpace)?;
        let mut buf = self.hda.bus.dma(RING).ok_or(Error::NoSpace)?;
        buf.bytes().fill(0);
        self.part(index, true);
        let (input, tag, ..) = self.road(k, index);
        if self.gen.old() && input {
            edit(&*self.hda.bus, EM2, 1 << 13, 0);
        }
        self.hda.prime(Self::sd(index), buf.bus, half, word, tag);
        self.gates[k].tap = Some(Tap { buf, size: 2 * half, frame: c.frame(), index, lap: Lap::default() });
        self.start(k, index).inspect_err(|_| self.close(port))
    }

    fn close(&mut self, port: usize) {
        let Some(k) = self.gate(port) else { return self.hda.close(port) };
        let Some(t) = self.gates[k].tap.take() else { return };
        if let To::Chip(o) = self.gates[k].to {
            self.chips.hush(&Io { dsp: &*self.dsp, hda: &*self.hda.bus }, o);
        }
        self.dismantle(k, t.index);
        if let To::Chip(o) = self.gates[k].to {
            self.chips.bind(&Io { dsp: &*self.dsp, hda: &*self.hda.bus }, o, 0);
        }
        let ins = self.hda.streams.0;
        if self.gen.old() && !self.gates.iter().filter_map(|g| g.tap.as_ref()).any(|t| t.index < ins) {
            edit(&*self.hda.bus, EM2, 0, 1 << 13);
        }
        self.hda.bus.free(t.buf);
    }

    fn ring(&mut self, port: usize) -> &mut [u8] {
        match self.gate(port) {
            Some(k) => self.gates[k].tap.as_mut().map_or(&mut [], |t| &mut t.buf.bytes()[..t.size]),
            None => self.hda.ring(port),
        }
    }

    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        let Some(k) = self.gate(port) else { return self.hda.pos(port) };
        let t = self.gates[k].tap.as_mut().ok_or(Error::Unsupported)?;
        let now = self.hda.bus.read(DPIB + 0x20 * t.index, 4) as usize;
        if now > t.size {
            return Err(Error::Lost);
        }
        Ok(t.lap.go(now, t.size) / t.frame as u64)
    }

    /// Le due catene del DSP e il chip.
    fn after(&self, port: usize) -> u32 {
        if self.gate(port).is_some_and(|_| !self.hda.ports[port].input) { 8000 } else { 0 }
    }

    fn raw_mic(&self, port: usize) -> bool {
        self.gate(port).is_some_and(|k| match self.gates[k].to {
            To::Mics => true,
            To::Chip(o) => self.chips.outs[o].raw,
        })
    }

    fn late(&self) -> bool {
        self.state != State::Off && self.hda.kept > 1
    }

    fn wake(&mut self) {
        (self.pci)(0x48, 1 << 6, 0);
        self.hda.wake();
        (self.pci)(0x48, 0, 1 << 6);
        self.chips.stop();
        self.gates.iter().for_each(|g| self.hda.ports[g.port].plugged = false);
        if self.hda.kept != 0 {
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
            seen += 1;
            if gen.elder() {
                // Le caselle dei messaggi (genere, finestra, permessi, misura, posto) sono dove le cerchiamo, e i due moduli ci sono.
                assert!(f[i.at..].starts_with(b"$CPD"), "{file}");
                let head: Vec<u32> = f[..i.at].chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
                let window = |w: [u32; 5]| head.windows(5).any(|v| v == w);
                assert!(window([1, 0, 0, 4096, INBOX as u32 - 0x8_0000]) && window([0, 1, 0, 8192, CAVS.mail as u32 - 0xA_0000]), "{file}");
                assert!([ipc3::MICS_ID, ipc3::HOST_ID].iter().all(|n| f.windows(16).any(|w| w == n.map(u32::to_le_bytes).as_flattened())), "{file}");
                continue;
            }
            assert_eq!(i.copier, [4, 5, 5, 3][gen as usize - 3], "{file}");
            // Due microfoni a 32 bit. I firmware più vecchi non dicono quanto costa: zero vuol dire a tutta velocità.
            assert_eq!(i.cost(0x180, 0x180) == 0, gen.old(), "{file}: {:?}", i.costs);
        }
        assert_eq!(seen, 29);
    }
}
