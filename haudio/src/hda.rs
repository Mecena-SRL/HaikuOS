//! Intel High Definition Audio (specifica pubblica Intel, 1.0a): il suono di quasi tutti i PC dal
//! 2004, delle uscite HDMI e delle macchine virtuali. Il controller muove i campioni, il codec li
//! converte. Il codec si descrive da solo: qui si legge il suo schema e si cerca la strada da ogni
//! presa al suo convertitore, senza un elenco di modelli. Fanno eccezione i Mac, che oltre al codec hanno un
//! amplificatore da accendere a parte ([`Mac`]).
//!
//! Una porta è un gruppo di prese che suonano insieme (davanti, centro, dietro). Nessun interrupt:
//! la posizione la chiede il giro del motore.

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};

use crate::catalog;
use crate::eld::{layout, slots, Eld};
use crate::fmt::Fmt;
use crate::hal::{rates, wait, Bus, Card, Config, Error, Kind, Lap, Mem, Port};

// Registri del controller.
const GCAP: usize = 0x00;
const GCTL: usize = 0x08;
const STATESTS: usize = 0x0E;
const INTCTL: usize = 0x20;
const CORB: usize = 0x40;
const RIRB: usize = 0x50;
/// Un blocco di registri per flusso, prima gli ingressi e poi le uscite.
pub(crate) const SD: usize = 0x80;
const SD_CTL: usize = 0x00;
const SD_LPIB: usize = 0x04;
const SD_CBL: usize = 0x08;
const SD_LVI: usize = 0x0C;
const SD_FIFOS: usize = 0x10;
const SD_FMT: usize = 0x12;
const SD_BDL: usize = 0x18;

/// Anello dei campioni di una porta aperta.
pub(crate) const RING: usize = 128 << 10;
/// Dove stanno le risposte nella pagina dei comandi.
const ANSWERS: usize = 2048;

// Tipi di elemento del codec.
const DAC: u32 = 0;
const ADC: u32 = 1;
const MIXER: u32 = 2;
const SELECTOR: u32 = 3;
const PIN: u32 = 4;

/// Elemento del codec, come si dichiara.
#[derive(Clone, Default)]
struct Widget {
    nid: u8,
    caps: u32,
    conn: Vec<u8>,
    /// Capacità della presa e a cosa la collega chi ha fatto la scheda madre.
    pin: u32,
    cfg: u32,
}

impl Widget {
    fn kind(&self) -> u32 {
        self.caps >> 20 & 0xF
    }
}

/// Quello che il codec Cirrus di un Mac (2009-2017) non dice da solo. Fatti raccolti da FreeBSD (`hdaa_patches.c`,
/// BSD-2-Clause), dal manuale del CS4207 e dal comportamento di Linux; il codice è nostro.
struct Mac {
    /// Quale filo del codec (GPIO) accende l'amplificatore delle cuffie e quale quello degli altoparlanti, un bit
    /// l'uno. Senza, il codec suona e non si sente niente.
    phones: u32,
    speaker: u32,
    /// Registri propri: elemento, e per ognuno numero e valore.
    vendor: u8,
    regs: &'static [(u32, u32)],
    /// Prese com'escono dalla fabbrica del codec (elemento e valore): se sono ancora così il firmware del Mac non le ha
    /// scritte, e valgono quelle di `pins`. Chi non è in elenco non è collegato.
    raw: (u8, u32),
    pins: &'static [(u8, u32)],
}

/// CS4206 e CS4207, fino all'inizio del 2013. Il registro 4 dà al microfono digitale i due piedini che divide coi fili.
const CS4206: Mac = Mac {
    phones: 1 << 1,
    speaker: 1 << 3,
    vendor: 0x11,
    regs: &[(4, 0x0F)],
    raw: (0x12, 0xB7D6_003E),
    pins: &[(0x09, 0x002B_4020), (0x0A, 0x9010_0112), (0x0B, 0x9010_0110), (0x0E, 0x90A6_0100), (0x10, 0x004B_E030)],
};

/// CS4208, dalla fine del 2013: le cuffie non hanno bisogno di niente.
const CS4208: Mac = Mac {
    phones: 0,
    speaker: 1 << 0,
    vendor: 0x24,
    regs: &[(0x33, 0x0001), (0x34, 0x1C01)],
    raw: (0x11, 0x9017_0010),
    pins: &[(0x10, 0x002B_4020), (0x12, 0x9010_0110), (0x13, 0x9010_0112), (0x18, 0x00AB_9040), (0x1C, 0x90A6_0100), (0x21, 0x004B_E030)],
};

impl Mac {
    /// Dal numero del codec e da quello del computer (Apple è 106b).
    fn find(codec: u32, board: u32) -> Option<&'static Mac> {
        match (codec, board >> 16, board >> 8 & 0xFF) {
            // iMac del 2011 e del 2013: le cuffie sono sul filo 2.
            (0x1013_4206 | 0x1013_4207, 0x106B, 0x06 | 0x09 | 0x20) => Some(&Mac { phones: 1 << 2, ..CS4206 }),
            (0x1013_4206 | 0x1013_4207, 0x106B, _) => Some(&CS4206),
            (0x1013_4208, 0x106B, _) => Some(&CS4208),
            _ => None,
        }
    }
}

/// Un passaggio della strada: elemento e quale dei suoi ingressi usare.
type Hop = (u8, u8);

/// Una presa, con la strada fino al convertitore (l'ultimo; per gli ingressi il primo).
struct Jack {
    nid: u8,
    way: Vec<Hop>,
    /// Sa dire se c'è qualcosa collegato, e se c'era l'ultima volta.
    sense: bool,
    on: bool,
}

/// Le prese di una porta.
struct Way {
    codec: u8,
    /// Il gruppo audio del codec: dà le capacità a chi non ne ha di sue.
    afg: u8,
    pins: Vec<Jack>,
    /// Altoparlanti dentro il computer: suonano tutti gli stessi due canali.
    built_in: bool,
    mac: Option<&'static Mac>,
    hdmi: Option<Screen>,
}

/// La parte di una porta che manda il suono a un monitor o a una TV.
struct Screen {
    /// Ciò che la scheda sa fare, da restringere a ciò che accetta chi è collegato.
    full: Port,
    eld: Option<Eld>,
    /// Una presa può servire più immagini (NVIDIA): quante, e quella che si guarda. I comandi vanno a quella.
    heads: u8,
    head: u8,
}

impl Way {
    /// Le prese da accendere, nell'ordine dei canali. Chi ha fatto la scheda madre le mette in fila così: davanti,
    /// centro e bassi, dietro, lati (se sono due: davanti e dietro). Dove non c'è niente non si manda niente: la
    /// voce di un film non deve finire in una presa vuota.
    fn live(&self) -> Vec<usize> {
        let n = self.pins.len();
        if self.built_in {
            return (0..n).collect();
        }
        let on = |k: &usize| self.pins[*k].on;
        let mut v = vec![0];
        let back: Vec<usize> = (if n == 2 { 1 } else { 2 }..n).filter(on).collect();
        v.extend(Some(1).filter(|k| n > 2 && on(k) && !back.is_empty()));
        v.extend(&back[..back.len().min(v.len())]);
        v
    }

    fn channels(&self) -> u32 {
        if self.built_in { 0b10 } else { 0b10 | 1 << (2 * self.live().len() - 1) }
    }
}

struct Run {
    sd: usize,
    buf: Mem,
    size: usize,
    frame: usize,
    lap: Lap,
}

pub struct Hda {
    pub(crate) bus: Box<dyn Bus>,
    name: String,
    cmd: Mem,
    bdl: Mem,
    wp: usize,
    rp: usize,
    pub(crate) ports: Vec<Port>,
    ways: Vec<Way>,
    runs: Vec<Option<Run>>,
    pub(crate) streams: (usize, usize),
    /// Quando e quale presa si guarda la prossima volta.
    polled: (u64, usize),
    /// Codec ed elemento della grafica Intel che nasconde le uscite.
    own: Option<(u8, u8)>,
    /// Codec delle schede video AMD, un bit l'uno: parlano del monitor con comandi loro.
    amd: u16,
    /// Gli ultimi flussi di ingresso e di uscita che non sono dei codec: li usa il DSP ([`crate::sof`]).
    pub(crate) kept: usize,
}

impl Hda {
    /// Accende il controller e legge i codec. `None`: non risponde o non ha prese.
    pub fn new(bus: Box<dyn Bus>) -> Option<Hda> {
        Hda::bare(bus).filter(|h| !h.ports.is_empty())
    }

    /// Lo stesso, ma va bene anche senza prese.
    pub(crate) fn bare(mut bus: Box<dyn Bus>) -> Option<Hda> {
        let cap = bus.read(GCAP, 2) as usize;
        // Versione 1: l'unica che esiste. Un byte solo: letta insieme alla minore, in QEMU viene zero.
        if cap == 0xFFFF || bus.read(GCAP + 3, 1) != 1 {
            return None;
        }
        let (cmd, bdl) = (bus.dma(4096)?, bus.dma(4096)?);
        let mut h = Hda { bus, name: String::new(), cmd, bdl, wp: 0, rp: 0, ports: vec![], ways: vec![], runs: vec![], streams: (cap >> 8 & 15, cap >> 12), polled: (0, 0), own: None, amd: 0, kept: 0 };
        let codecs = h.start()?;
        for c in (0..15).filter(|c| codecs >> c & 1 != 0) {
            h.codec(c);
        }
        h.runs = h.ports.iter().map(|_| None).collect();
        Some(h)
    }

    /// Reset e anelli dei comandi. Ritorna un bit per ogni codec presente.
    fn start(&mut self) -> Option<u32> {
        let b = &*self.bus;
        b.write(GCTL, 4, 0);
        if !wait(b, 100_000, |b| b.read(GCTL, 4) & 1 == 0) {
            return None;
        }
        let t = b.now_us();
        wait(b, 1000, |b| b.now_us() > t + 200);
        b.write(GCTL, 4, 1);
        if !wait(b, 100_000, |b| b.read(GCTL, 4) & 1 != 0) {
            return None;
        }
        // I codec si presentano entro 25 fotogrammi del bus (521 µs): si dà il doppio.
        let t = b.now_us();
        wait(b, 5000, |b| b.now_us() > t + 1100);
        let codecs = b.read(STATESTS, 2);
        b.write(INTCTL, 4, 0);
        for (r, at) in [(CORB, 0), (RIRB, ANSWERS as u64)] {
            b.write(r + 0xC, 1, 0);
            wait(b, 1000, |b| b.read(r + 0xC, 1) & 2 == 0);
            b.write(r, 4, (self.cmd.bus + at) as u32);
            b.write(r + 4, 4, (self.cmd.bus + at >> 32) as u32);
            b.write(r + 0xE, 1, 2); // 256 posti
        }
        b.write(CORB + 8, 2, 0);
        // Lettura dei comandi da capo: il bit 15 va messo, visto e tolto (QEMU e alcuni non lo mostrano).
        b.write(CORB + 0xA, 2, 0x8000);
        wait(b, 1000, |b| b.read(CORB + 0xA, 2) & 0x8000 != 0);
        b.write(CORB + 0xA, 2, 0);
        wait(b, 1000, |b| b.read(CORB + 0xA, 2) & 0x8000 == 0);
        b.write(RIRB + 8, 2, 0x8000);
        b.write(RIRB + 0xA, 2, 1);
        b.write(CORB + 0xC, 1, 2);
        // Avviso di risposta acceso (certi controller, e QEMU, se no non lasciano confermarla): alla CPU
        // non arriva niente, `INTCTL` è spento.
        b.write(RIRB + 0xC, 1, 3);
        Some(codecs)
    }

    /// Un comando di 20 bit a un elemento, con la risposta.
    fn verb(&mut self, codec: u8, nid: u8, v: u32) -> Option<u32> {
        self.wp = (self.wp + 1) % 256;
        self.cmd.put(self.wp * 4, (codec as u32) << 28 | (nid as u32) << 20 | v);
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.bus.write(CORB + 8, 2, self.wp as u32);
        loop {
            let rp = self.rp;
            if !wait(&*self.bus, 20_000, |b| b.read(RIRB + 8, 2) as usize % 256 != rp) {
                return None;
            }
            self.rp = (rp + 1) % 256;
            let at = ANSWERS + self.rp * 8;
            // Alcuni controller si fermano se non si conferma la risposta.
            self.bus.write(RIRB + 0xD, 1, 5);
            if self.cmd.get(at + 4) & 1 << 4 == 0 {
                return Some(self.cmd.get(at));
            }
        }
    }

    fn param(&mut self, codec: u8, nid: u8, p: u32) -> u32 {
        let v = self.verb(codec, nid, 0xF_0000 | p).unwrap_or(0);
        // Le AMD dichiarano da 32 a 48 kHz e 16 bit, ma arrivano a 192 e a 24.
        if p == 0xA && self.amd >> codec & 1 == 1 { v | 0xE_07F0 } else { v }
    }

    /// Legge lo schema di un codec e ne ricava le porte.
    fn codec(&mut self, c: u8) {
        let id = self.param(c, 0, 0);
        let nodes = self.param(c, 0, 4);
        if id == 0 || id == u32::MAX {
            return;
        }
        // Le prime, fino al 2011, facevano in un altro modo ancora.
        if id == 0x1002_AA01 && self.param(c, 0, 2) >> 8 & 0xFF >= 3 {
            self.amd |= 1 << c;
        }
        for afg in (nodes >> 16 & 0xFF..).take(nodes as usize & 0xFF).map(|n| n as u8) {
            if self.param(c, afg, 5) & 0xFF != 1 {
                continue;
            }
            // Acceso, e il tempo di accendersi.
            self.verb(c, afg, 0x70500);
            for _ in 0..100 {
                if self.verb(c, afg, 0xF0500).is_none_or(|p| p >> 4 & 0xF == 0) {
                    break;
                }
            }
            let n = self.param(c, afg, 4);
            let mut ws: Vec<Widget> = (n >> 16 & 0xFF..).take(n as usize & 0xFF).map(|n| self.widget(c, n as u8)).collect();
            self.show_all(c, id, afg, &mut ws);
            let mac = self.verb(c, afg, 0xF2000).and_then(|board| Mac::find(id, board));
            if let Some(m) = mac.filter(|m| ws.iter().any(|w| (w.nid, w.cfg) == m.raw)) {
                ws.iter_mut().for_each(|w| w.cfg = m.pins.iter().find(|p| p.0 == w.nid).map_or(0x4000_00F0, |p| p.1));
            }
            self.map(c, afg, &ws, mac);
        }
        // Il nome lo dà il primo codec che ha delle prese.
        if self.name.is_empty() && !self.ports.is_empty() {
            self.name = name(id);
        }
    }

    /// La grafica Intel, da Haswell in poi, mostra solo le uscite che il firmware ha usato: un comando suo le
    /// mostra tutte, e allora lo schema si rilegge.
    fn show_all(&mut self, c: u8, id: u32, afg: u8, ws: &mut Vec<Widget>) {
        // L'elemento che lo riceve: fino a Kaby Lake, Gemini Lake, da Ice Lake.
        let own = match id {
            0x8086_2807..=0x8086_280B => 8,
            0x8086_280C | 0x8086_280D => 0xB,
            0x8086_280F..=0x8086_282F => 2,
            _ => return,
        };
        self.own = Some((c, own));
        if !self.unveil() {
            return;
        }
        self.verb(c, afg, 0x70500);
        *ws = ws.iter().map(|w| w.nid).collect::<Vec<_>>().into_iter().map(|n| self.widget(c, n)).collect();
    }

    /// Vero = qualcosa era nascosto.
    fn unveil(&mut self) -> bool {
        let Some((c, own)) = self.own else { return false };
        let Some(now) = self.verb(c, own, 0xF_8100).filter(|v| v & 2 == 0) else { return false };
        self.verb(c, own, 0x7_8100 | now & 0xFF | 2);
        true
    }

    /// Le uscite dei monitor si dividono i convertitori: ognuna il suo da subito, o quella spenta suona con un'altra.
    fn apart(&mut self) {
        for i in (0..self.ways.len()).filter(|i| self.ways[*i].hdmi.is_some()).collect::<Vec<_>>() {
            let (c, (pin, sel)) = (self.ways[i].codec, self.ways[i].pins[0].way[0]);
            self.verb(c, pin, 0x70100 | sel as u32);
            if let Some(Screen { heads: 2.., head, .. }) = self.ways[i].hdmi {
                self.look(i, head);
            }
        }
    }

    /// Da qui in poi i comandi alla presa valgono per l'immagine `head`.
    fn look(&mut self, i: usize, head: u8) {
        let (c, pin) = (self.ways[i].codec, self.ways[i].pins[0].nid);
        self.verb(c, pin, 0x73500 | head as u32);
        if let Some(s) = &mut self.ways[i].hdmi {
            s.head = head;
        }
    }

    fn widget(&mut self, c: u8, nid: u8) -> Widget {
        let caps = self.param(c, nid, 9);
        let mut w = Widget { nid, caps, ..Default::default() };
        if w.kind() == PIN {
            (w.pin, w.cfg) = (self.param(c, nid, 0xC), self.verb(c, nid, 0xF1C00).unwrap_or(0));
        }
        if caps & 1 << 8 != 0 {
            let len = self.param(c, nid, 0xE);
            let (long, n) = (len & 0x80 != 0, len as usize & 0x7F);
            while w.conn.len() < n {
                let r = self.verb(c, nid, 0xF0200 | w.conn.len() as u32).unwrap_or(0);
                let bits = if long { 16 } else { 8 };
                for k in 0..32 / bits {
                    let e = r >> (k * bits) & ((1 << bits) - 1);
                    // Il bit alto vuol dire «dal precedente fino a qui».
                    let (range, e) = (e >> (bits - 1) != 0, (e & ((1 << (bits - 1)) - 1)) as u8);
                    match w.conn.last() {
                        Some(&p) if range && p < e => w.conn.extend(p + 1..=e),
                        _ => w.conn.push(e),
                    }
                }
            }
            w.conn.truncate(n.max(1));
        }
        w
    }

    /// Dalle prese collegate alle porte.
    fn map(&mut self, c: u8, afg: u8, ws: &[Widget], mac: Option<&'static Mac>) {
        let mut pins: Vec<&Widget> = ws.iter().filter(|w| w.kind() == PIN && w.cfg >> 30 != 1 && use_of(w).is_some()).collect();
        // Prima le uscite, in ordine di gruppo e di posto nel gruppo; altoparlanti e linee prima delle cuffie.
        pins.sort_by_key(|w| (use_of(w).map(|u| u.0), w.cfg >> 20 & 0xF, w.cfg & 0xFF));
        let mut used: Vec<u8> = Vec::new();
        let mut last = None;
        for w in pins {
            let Some((input, kind)) = use_of(w) else { continue };
            let found = |used: &[u8]| {
                if input {
                    ws.iter().filter(|a| a.kind() == ADC && !used.contains(&a.nid)).filter_map(|a| path(ws, a.nid, &|x| x.nid == w.nid, 6)).min_by_key(Vec::len)
                } else {
                    path(ws, w.nid, &|x| x.kind() == DAC && !used.contains(&x.nid), 6)
                }
            };
            // Più prese che convertitori: alcune ne dividono uno, e suonano una alla volta.
            let Some(way) = found(&used).or_else(|| found(&[])) else { continue };
            let conv = if input { way[0].0 } else { way[way.len() - 1].0 };
            let fresh = !used.contains(&conv);
            used.push(conv);
            let sense = w.pin & 4 != 0 && w.cfg >> 8 & 1 == 0 && w.cfg >> 30 != 2;
            // Stesso gruppo della presa prima: due canali in più.
            let group = (w.cfg >> 20 & 0xF, w.cfg >> 4 & 0xF);
            if !input && kind != Kind::Hdmi && fresh && last == Some(group) && !matches!(group.1, 0 | 0xF) {
                let y = self.ways.last_mut().unwrap();
                y.pins.push(Jack { nid: w.nid, way, sense, on: false });
                continue;
            }
            last = Some(group);
            // Frequenze e bit del convertitore, o quelli comuni a tutto il codec.
            let own = ws.iter().any(|x| x.nid == conv && x.caps & 1 << 4 != 0);
            let pcm = match self.param(c, conv, 0xA) {
                p if own && p != 0 => p,
                _ => self.param(c, afg, 0xA),
            };
            const HZ: [u32; 12] = [8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 384_000];
            let r = HZ.iter().enumerate().filter(|(i, _)| pcm >> i & 1 != 0).fold(0, |m, (_, hz)| m | rates(&[*hz]));
            let fmts = (pcm >> 17 & 1) as u8 * Fmt::S16.bit() | (pcm >> 18 & 7 != 0) as u8 * Fmt::S32.bit();
            let plugged = kind != Kind::Hdmi;
            let port = Port { input, kind, ch: 0b10, loose: false, rates: r, fmts, plugged, fifo: 0 };
            self.ports.push(port);
            // Quante immagini lo sanno solo le prese che parlano DisplayPort.
            let heads = if w.pin >> 24 & 1 == 1 { (self.param(c, w.nid, 0x15) & 0x3F) as u8 + 1 } else { 1 };
            let hdmi = (!plugged).then_some(Screen { full: port, eld: None, heads, head: 0 });
            self.ways.push(Way { codec: c, afg, pins: vec![Jack { nid: w.nid, way, sense, on: plugged }], built_in: !input && w.cfg >> 30 == 2, mac, hdmi });
        }
        self.apart();
        for (i, k) in self.jacks() {
            let heads = self.ways[i].hdmi.as_ref().map_or(1, |s| s.heads);
            let _ = (0..heads).any(|_| self.sense(i, k));
        }
    }

    /// Tutte le prese: porta e posto nella porta.
    fn jacks(&self) -> Vec<(usize, usize)> {
        self.ways.iter().enumerate().flat_map(|(i, w)| (0..w.pins.len()).map(move |k| (i, k))).collect()
    }

    /// Guarda una presa, se sa dire che cosa ha collegato. Vero: è cambiata.
    fn sense(&mut self, i: usize, k: usize) -> bool {
        let (c, Jack { nid, sense, on, .. }) = (self.ways[i].codec, &self.ways[i].pins[k]);
        let (nid, was) = (*nid, *on);
        if let Some(Screen { full, heads, head, .. }) = self.ways[i].hdmi {
            // Collegato, e la scheda video ha scritto che cosa accetta.
            let on = self.verb(c, nid, 0xF0900).is_some_and(|s| s >> 30 == 3);
            if on == was {
                if !on && heads > 1 {
                    // Forse la prossima volta, su un'altra immagine.
                    self.look(i, (head + 1) % heads);
                }
                return false;
            }
            let eld = if on { self.eld(c, nid) } else { None };
            self.ports[i] = Port { plugged: eld.is_some(), fifo: self.ports[i].fifo, ..full };
            if let Some(e) = &eld {
                e.limit(&mut self.ports[i]);
            }
            (self.ways[i].pins[k].on, self.ways[i].hdmi) = (on, Some(Screen { full, eld, heads, head }));
            return true;
        }
        if *sense {
            self.ways[i].pins[k].on = self.verb(c, nid, 0xF0900).is_some_and(|s| s >> 31 != 0);
        }
        let w = &self.ways[i];
        (self.ports[i].plugged, self.ports[i].ch) = (w.pins[0].on, w.channels());
        w.pins[k].on != was
    }

    /// Legge che cosa accetta il monitor, un byte per comando.
    fn eld(&mut self, c: u8, pin: u8) -> Option<Eld> {
        if self.amd >> c & 1 == 1 {
            return self.amd_eld(c, pin);
        }
        let n = self.verb(c, pin, 0xF2E08)? & 0xFF;
        let b: Vec<u8> = (0..n).map_while(|i| self.verb(c, pin, 0xF2F00 | i).filter(|v| v >> 31 != 0)).map(|v| v as u8).collect();
        // Nelle Intel più nuove la tabella può non passare di qui.
        if b.iter().all(|v| *v == 0) { Some(Eld::least()) } else { Eld::parse(&b) }
    }

    /// Lo stesso da una AMD, che dà un pezzo per comando: casse, suono non compresso, nome. Qui la tabella si ricompone.
    fn amd_eld(&mut self, c: u8, pin: u8) -> Option<Eld> {
        let places = self.verb(c, pin, 0xF7000)?;
        self.verb(c, pin, 0x77600 | 1 << 3);
        let pcm = self.verb(c, pin, 0xF7600)?;
        if pcm >> 8 & 0x7F == 0 {
            return Some(Eld::least());
        }
        let mut text = |i: u8| {
            self.verb(c, pin, 0x78000 | i as u32);
            self.verb(c, pin, 0xF8100).unwrap_or(0) as u8
        };
        let len = text(2).min(18);
        let mut b = vec![0; 20];
        (b[0], b[4], b[5], b[7]) = (2 << 3, len, 1 << 4 | ((places >> 9 & 1) as u8) << 2, (places as u8 & 0x7F).max(1));
        b.extend((5..5 + len).map(&mut text));
        b.extend([1 << 3 | pcm as u8 & 7, (pcm >> 8) as u8, (pcm >> 16) as u8]);
        b.resize(b.len().next_multiple_of(4), 0);
        b[2] = (b.len() / 4 - 1) as u8;
        Eld::parse(&b)
    }

    /// Dice al monitor che suono arriva, e mette ogni canale al suo posto nel cavo. Zero canali: smette.
    fn announce(&mut self, port: usize, ch: u8) {
        let w = &self.ways[port];
        let (c, pin, Some(s)) = (w.codec, w.pins[0].nid, &w.hdmi) else { return };
        if self.amd >> c & 1 == 1 {
            // L'avviso lo compone la scheda: le bastano la disposizione delle casse e un canale per posto.
            self.verb(c, pin, 0x77200);
            self.verb(c, pin, 0x77100 | layout(ch.max(1)) as u32);
            self.verb(c, pin, 0x78901);
            for (at, k) in slots(ch).into_iter().enumerate() {
                let to = if at % 2 == 0 { 0x77700 } else { 0x78500 } + ((at as u32 / 2) << 8);
                self.verb(c, pin, to | if k < 8 { (k as u32) << 4 | 1 } else { 0 });
            }
            return;
        }
        let notice = s.eld.clone().unwrap_or_default().notice(ch.max(1));
        self.verb(c, pin, 0x73000);
        self.verb(c, pin, 0x73200);
        if ch == 0 {
            return;
        }
        for (at, k) in slots(ch).into_iter().enumerate() {
            self.verb(c, pin, 0x73400 | (k as u32) << 4 | at as u32);
        }
        // Il resto della tabella va a zero.
        let room = self.verb(c, pin, 0xF2E00).map_or(0, |n| n & 0xFF) as usize;
        for b in notice.into_iter().chain(core::iter::repeat(0)).take(room.max(notice.len())) {
            self.verb(c, pin, 0x73100 | b as u32);
        }
        self.verb(c, pin, 0x73000);
        self.verb(c, pin, 0x732C0);
    }

    /// Volume a 0 dB e audio acceso su un elemento: `side` 15 uscita, 14 ingresso numero `i`.
    fn amp(&mut self, (c, afg, mac): (u8, u8, bool), nid: u8, side: u32, i: u8, on: bool) {
        let caps = self.param(c, nid, 9);
        if caps >> (side - 13) & 1 == 0 {
            return;
        }
        let range = self.param(c, if caps & 8 != 0 { nid } else { afg }, if side == 15 { 0x12 } else { 0xD });
        // I microfoni dei Mac dicono di stare a 0 dB, ma arrivano 20 dB sotto: due scatti da 10.
        let mic = mac && side == 14 && caps >> 20 & 0xF == PIN;
        let zero = if mic { (range >> 8 & 0x7F).min(2) } else { range & 0x7F };
        self.verb(c, nid, 0x3_0000 | 1 << side | 3 << 12 | (i as u32) << 8 | if on { zero } else { 0x80 });
    }

    /// Accende la strada di una presa.
    fn light(&mut self, port: usize, k: usize) {
        let (c, input, kind) = (self.ways[port].codec, self.ports[port].input, self.ports[port].kind);
        let mac = self.ways[port].mac;
        let (at, pin, way) = ((c, self.ways[port].afg, mac.is_some()), self.ways[port].pins[k].nid, self.ways[port].pins[k].way.clone());
        self.verb(c, at.1, 0x70500);
        if let Some(m) = mac {
            self.verb(c, m.vendor, 0x70301); // i registri propri contano
            for &(n, v) in m.regs {
                self.verb(c, m.vendor, 0x5_0000 | n);
                self.verb(c, m.vendor, 0x4_0000 | v);
            }
        }
        for &(nid, sel) in &way {
            let caps = self.param(c, nid, 9);
            if caps & 1 << 10 != 0 {
                self.verb(c, nid, 0x70500); // acceso
            }
            let n = if caps & 1 << 8 != 0 { self.param(c, nid, 0xE) as u8 & 0x7F } else { 0 };
            if caps >> 20 & 0xF == MIXER {
                // Un miscelatore somma tutto: resta acceso solo l'ingresso che serve.
                (0..n).for_each(|i| self.amp(at, nid, 14, i, i == sel));
            } else {
                if n > 1 {
                    self.verb(c, nid, 0x70100 | sel as u32);
                }
                self.amp(at, nid, 14, sel, true);
            }
            self.amp(at, nid, 15, 0, true);
        }
        let cap = self.param(c, pin, 0xC);
        // Microfono: alimentazione all'80% se la presa la dà.
        let ctl = match (input, kind) {
            (true, Kind::Mic) if cap >> 12 & 1 != 0 => 0x24,
            (true, _) => 0x20,
            (false, Kind::Headphones) if cap & 8 != 0 => 0xC0,
            _ => 0x40,
        };
        self.verb(c, pin, 0x70700 | ctl);
        if cap & 1 << 16 != 0 {
            self.verb(c, pin, 0x70C02); // amplificatore esterno acceso
        }
    }

    /// Accende gli amplificatori delle porte aperte su un Mac, e spegne gli altri.
    fn power(&mut self, port: usize) {
        let w = &self.ways[port];
        let (c, afg, Some(m)) = (w.codec, w.afg, w.mac) else { return };
        let on = (0..self.ports.len()).filter(|i| self.runs[*i].is_some() && self.ways[*i].codec == c).fold(0, |v, i| {
            v | match self.ports[i].kind {
                Kind::Speaker => m.speaker,
                Kind::Headphones => m.phones,
                _ => 0,
            }
        });
        // Quali fili si usano, che sono uscite, e quanto valgono.
        for v in [0x71600 | m.speaker | m.phones, 0x71700 | m.speaker | m.phones, 0x71500 | on] {
            self.verb(c, afg, v);
        }
    }

    /// Lega (o scioglie, con `tag` 0) i convertitori della porta al flusso `tag`.
    fn bind(&mut self, port: usize, tag: u32, fmt: u32, ch: u8) {
        let w = &self.ways[port];
        let (c, input) = (w.codec, self.ports[port].input);
        let (live, same) = (w.live(), w.built_in);
        let convs: Vec<u8> = w.pins.iter().map(|j| if input { j.way[0].0 } else { j.way[j.way.len() - 1].0 }).collect();
        for (k, nid) in convs.into_iter().enumerate() {
            let place = live.iter().position(|l| *l == k).map(|p| if same { 0 } else { 2 * p as u32 });
            let on = tag != 0 && place.is_some_and(|p| p < ch as u32);
            if on {
                self.verb(c, nid, 0x2_0000 | fmt);
            }
            self.verb(c, nid, 0x70600 | if on { tag << 4 | place.unwrap() } else { 0 });
            if on && self.param(c, nid, 9) & 1 << 9 != 0 {
                self.verb(c, nid, 0x70D01); // convertitore digitale acceso
                self.verb(c, nid, 0x72D00 | ch as u32 - 1);
                if self.amd >> c & 1 == 1 {
                    self.verb(c, nid, 0x77000 | 180); // quanto in fretta sale all'inizio
                }
            }
        }
        self.announce(port, if tag != 0 { ch } else { 0 });
    }

    pub(crate) fn stop(&mut self, sd: usize) {
        let ctl = self.bus.read(sd + SD_CTL, 1);
        self.bus.write(sd + SD_CTL, 1, ctl & !2);
        wait(&*self.bus, 10_000, |b| b.read(sd + SD_CTL, 1) & 2 == 0);
    }

    /// Una porta che non passa dai codec: qui sta solo in elenco.
    pub(crate) fn add(&mut self, p: Port) -> usize {
        self.runs.push(None);
        self.ports.push(p);
        self.ports.len() - 1
    }

    /// Prepara un flusso, fermo: le due metà dell'anello che comincia a `ring`, il formato, il numero.
    pub(crate) fn prime(&mut self, sd: usize, ring: u64, half: usize, word: u32, tag: u32) {
        // Il bit di reset va messo, visto, tolto e visto togliere.
        self.stop(sd);
        for v in [1, 0] {
            self.bus.write(sd + SD_CTL, 1, v);
            wait(&*self.bus, 10_000, |b| b.read(sd + SD_CTL, 1) & 1 == v);
        }
        let at = 128 * ((sd - SD) / 0x20);
        for k in 0..2 {
            let a = ring + (k * half) as u64;
            for (i, v) in [a as u32, (a >> 32) as u32, half as u32, 0].into_iter().enumerate() {
                self.bdl.put(at + 16 * k + 4 * i, v);
            }
        }
        let list = self.bdl.bus + at as u64;
        self.bus.write(sd + SD_BDL, 4, list as u32);
        self.bus.write(sd + SD_BDL + 4, 4, (list >> 32) as u32);
        self.bus.write(sd + SD_CBL, 4, 2 * half as u32);
        self.bus.write(sd + SD_LVI, 2, 1);
        self.bus.write(sd + SD_FMT, 2, word);
        self.bus.write(sd + SD_CTL + 2, 1, tag << 4);
    }

    /// Un flusso preparato parte.
    pub(crate) fn go(&mut self, sd: usize) {
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.bus.write(sd + SD_CTL, 1, 2);
    }
}

/// Uso di una presa: ingresso o uscita, e che cos'è.
fn use_of(w: &Widget) -> Option<(bool, Kind)> {
    let hdmi = w.pin & (1 << 7 | 1 << 24) != 0;
    let (out, inp) = (w.pin & 1 << 4 != 0, w.pin & 1 << 5 != 0);
    match w.cfg >> 20 & 0xF {
        0 if out => Some((false, Kind::Line)),
        1 if out => Some((false, Kind::Speaker)),
        2 if out => Some((false, Kind::Headphones)),
        4 | 5 if out => Some((false, if hdmi { Kind::Hdmi } else { Kind::Digital })),
        8 if inp => Some((true, Kind::Line)),
        0xA | 0xD if inp => Some((true, Kind::Mic)),
        0xC if inp => Some((true, Kind::Digital)),
        _ => None,
    }
}

/// La strada più corta da `from` a un elemento che va bene, passando solo da miscelatori e selettori.
fn path(ws: &[Widget], from: u8, goal: &dyn Fn(&Widget) -> bool, max: usize) -> Option<Vec<Hop>> {
    fn go(ws: &[Widget], at: u8, goal: &dyn Fn(&Widget) -> bool, left: usize) -> Option<Vec<Hop>> {
        let w = ws.iter().find(|w| w.nid == at)?;
        w.conn.iter().enumerate().find_map(|(i, &n)| {
            let next = ws.iter().find(|w| w.nid == n)?;
            let mut rest = match left {
                1 if goal(next) => vec![(n, 0)],
                2.. if matches!(next.kind(), MIXER | SELECTOR) => go(ws, n, goal, left - 1)?,
                _ => return None,
            };
            rest.insert(0, (at, i as u8));
            Some(rest)
        })
    }
    (1..=max).find_map(|n| go(ws, from, goal, n))
}

fn name(id: u32) -> String {
    let brand = match id >> 16 {
        0x1AF4 => return "HDA virtuale".into(),
        0x10EC => "Realtek ",
        0x1013 => "Cirrus Logic ",
        0x14F1 => "Conexant ",
        0x111D | 0x8384 => "IDT ",
        0x11D4 => "Analog Devices ",
        0x1102 => "Creative ",
        0x1002 => "AMD ",
        0x10DE => "NVIDIA ",
        0x8086 => "Intel ",
        _ => "",
    };
    match catalog::codec(id) {
        Some(n) => format!("{brand}{n}"),
        // Realtek mette nel numero il nome del chip così com'è.
        None if id >> 16 == 0x10EC => format!("{brand}ALC{:x}", id & 0xFFFF),
        None => format!("{brand}HDA {:04x}:{:04x}", id >> 16, id & 0xFFFF),
    }
}

/// Parola di formato della specifica (3.7.1): base, moltiplicatore, divisore, bit, canali.
pub(crate) fn format_word(c: Config, bits: u32) -> Option<u32> {
    let base = if c.rate.is_multiple_of(11_025) { 44_100 } else { 48_000 };
    let (mul, div) = (1..=8).flat_map(|m| (1..=8).map(move |d| (m, d))).find(|(m, d)| base * m == c.rate * d)?;
    let size = match (c.fmt, bits) {
        (Fmt::S16, _) => 1,
        (_, 32) => 4,
        (_, 24) => 3,
        _ => 2,
    };
    Some(((base == 44_100) as u32) << 14 | (mul - 1) << 11 | (div - 1) << 8 | size << 4 | (c.ch as u32 - 1))
}

impl Card for Hda {
    fn name(&self) -> &str {
        &self.name
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        let input = self.ports.get(port).ok_or(Error::Unsupported)?.input;
        let (first, n) = if input { (0, self.streams.0) } else { (self.streams.0, self.streams.1) };
        let sd = (first..first + n - self.kept).map(|i| SD + 0x20 * i).find(|sd| !self.runs.iter().flatten().any(|r| r.sd == *sd)).ok_or(Error::NoSpace)?;
        // Il convertitore dichiara 20, 24 o 32 bit veri: si dà il massimo che ha.
        let (codec, conv) = (self.ways[port].codec, self.ways[port].pins[0].way.iter().map(|h| h.0).collect::<Vec<_>>());
        let pcm = self.param(codec, if input { conv[0] } else { conv[conv.len() - 1] }, 0xA);
        let bits = if pcm >> 20 & 1 != 0 { 32 } else if pcm >> 19 & 1 != 0 || pcm == 0 { 24 } else { 20 };
        let word = format_word(c, bits).ok_or(Error::Unsupported)?;

        // Due metà allineate a 128 byte, con un numero intero di fotogrammi.
        let unit = 128 * c.frame() / gcd(128, c.frame());
        let half = RING / 2 / unit * unit;
        let mut buf = self.bus.dma(RING).ok_or(Error::NoSpace)?;
        buf.bytes().fill(0);
        // I numeri di flusso di ingressi e uscite sono separati, da 1 a 15.
        let tag = ((sd - SD) / 0x20 - first + 1) as u32;
        self.prime(sd, buf.bus, half, word, tag);
        for k in 0..self.ways[port].pins.len() {
            self.light(port, k);
        }
        self.bind(port, tag, word, c.ch);
        self.go(sd);
        self.ports[port].fifo = if input { 0 } else { ((self.bus.read(sd + SD_FIFOS, 2) as usize + 1) / c.frame()) as u16 };
        self.runs[port] = Some(Run { sd, buf, size: 2 * half, frame: c.frame(), lap: Lap::default() });
        self.power(port);
        Ok(())
    }

    fn close(&mut self, port: usize) {
        if let Some(r) = self.runs[port].take() {
            // Prima l'amplificatore: chi si ferma dopo non fa «toc».
            self.power(port);
            self.bind(port, 0, 0, 0);
            self.stop(r.sd);
            self.bus.free(r.buf);
        }
    }

    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.runs[port].as_mut().map_or(&mut [], |r| {
            let n = r.size;
            &mut r.buf.bytes()[..n]
        })
    }

    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        let r = self.runs[port].as_mut().ok_or(Error::Unsupported)?;
        let now = self.bus.read(r.sd + SD_LPIB, 4) as usize;
        if now > r.size {
            return Err(Error::Lost);
        }
        Ok(r.lap.go(now, r.size) / r.frame as u64)
    }

    fn wake(&mut self) {
        (self.wp, self.rp) = (0, 0);
        self.start();
        self.unveil();
        self.apart();
    }

    fn poll(&mut self) -> bool {
        // Una presa per volta: il giro del motore aspetta chi interroga il codec.
        let (now, all) = (self.bus.now_us(), self.jacks());
        if all.is_empty() || now < self.polled.0 {
            return false;
        }
        let (i, k) = all[self.polled.1 % all.len()];
        self.polled = (now + 40_000, self.polled.1 + 1);
        self.sense(i, k)
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}
