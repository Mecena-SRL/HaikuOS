//! SoundWire: il bus a due fili che nei portatili Intel dal 2020 porta il suono ad altoparlanti, cuffie e microfoni al posto del
//! collegamento HDA. Ogni collegamento ha un controller suo dentro il processore; i chip si presentano da soli e ricevono un numero.
//!
//! Il tempo è diviso in fotogrammi, uno per campione: la prima colonna porta i comandi (uno per fotogramma), le altre il suono. Chi
//! parla e dove sta scritto in due tabelle uguali («banchi») su ogni chip e sul controller: si prepara quella ferma, poi un solo
//! comando a tutti la mette in uso nello stesso istante. Qui sempre 48 kHz, due canali, 24 bit.
//!
//! Registri e ordine delle operazioni sono quelli di Linux `drivers/soundwire/{intel*,cadence_master,bus,stream}.c` e
//! `sound/soc/sof/intel/hda-mlink.c` (GPL-2.0-only OR BSD-3-Clause, Copyright Intel Corporation), usati secondo la BSD-3-Clause: il
//! testo è in `haudio/LICENSE-linux`.

use alloc::{format, vec, vec::Vec};

use crate::hal::{wait, Bus};
use crate::sof::{edit, rest, until, Gen};

/// Un collegamento come lo descrive il firmware del computer (ACPI): numero, orologio che entra e orologio del bus (Hz), righe di
/// un fotogramma, e da ACE2 in poi i tempi del segnale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub n: u8,
    pub mclk: u32,
    pub clock: u32,
    pub rows: u16,
    pub act: u16,
}

impl Line {
    /// Quello di quasi tutti, per chi non lo dice.
    pub const fn new(n: u8) -> Line {
        Line { n, mclk: 19_200_000, clock: 4_800_000, rows: 50, act: 1 << 1 | 3 << 3 | 1 << 5 }
    }

    /// Dai valori che il firmware dà al collegamento `n` (`_DSD`, norma MIPI DisCo). `None`: è spento.
    pub fn read(n: u8, get: impl Fn(&str) -> Option<u64>) -> Option<Line> {
        // I tempi del segnale: primo bit e quanti sono.
        const ACT: [(&str, u16, u16); 9] = [
            ("dods", 1, 1), ("dodse", 2, 1), ("doais", 3, 2), ("doaise", 5, 1), ("clss", 6, 1), ("clds", 7, 5), ("dodse2", 12, 2), ("doaise2", 14, 1), ("clde", 15, 1),
        ];
        if get("intel-quirk-mask").unwrap_or(0) & 2 != 0 {
            return None;
        }
        let l = Line::new(n);
        let num = |name, or| get(name).map_or(or, |v| v.min(1 << 30) as u32);
        let act = ACT.iter().fold(l.act, |a, &(name, at, len)| {
            let mask = (1 << len) - 1;
            get(&format!("intel-sdw-{name}")).map_or(a, |v| a & !(mask << at) | (v as u16 & mask) << at)
        });
        // L'orologio che entra è scritto doppio.
        Some(Line { n, mclk: num("intel-sdw-ip-clock", 2 * l.mclk) / 2, clock: num("mipi-sdw-max-clock-frequency", l.clock), rows: num("mipi-sdw-default-frame-row-size", l.rows as u32) as u16, act })
    }

    /// Righe e colonne di un fotogramma: un campione ogni fotogramma.
    fn shape(&self) -> Option<(u16, u16)> {
        if self.clock == 0 || self.mclk == 0 || self.mclk % self.clock != 0 {
            return None;
        }
        let bits = 2 * self.clock / 48_000;
        let cols = |r: &u16| bits.checked_div(*r as u32).filter(|c| c * *r as u32 == bits && c % 2 == 0 && (2..=16).contains(c));
        let all = ROWS.iter().filter(|r| cols(r).is_some());
        let r = *all.min_by_key(|r| (**r != self.rows, r.abs_diff(50)))?;
        Some((r, cols(&r)? as u16))
    }
}

/// Le righe possibili: il posto è il loro codice (il 15 non c'è).
const ROWS: [u16; 24] = [48, 50, 60, 64, 75, 80, 125, 147, 96, 100, 120, 128, 150, 160, 250, 0, 192, 200, 240, 256, 72, 144, 90, 180];

fn code((rows, cols): (u16, u16)) -> u32 {
    let r = ROWS.iter().position(|r| *r == rows).unwrap_or(0) as u32;
    r << 3 | (cols as u32 / 2 - 1)
}

/// I registri da cui si passa: quelli del DSP (BAR 4) e quelli del controller HDA (BAR 0).
pub struct Io<'a> {
    pub dsp: &'a dyn Bus,
    pub hda: &'a dyn Bus,
}

/// Un comando andato male.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss {
    /// Nessuno ha risposto, o il chip l'ha rifiutato.
    No,
    /// Il controller non manda più niente.
    Dead,
}

// Registri di un controller.
const CONFIG: usize = 0x00;
const CONTROL: usize = 0x04;
const SHAPE: usize = 0x14;
const UPDATE: usize = 0x18;
const SSP: [usize; 2] = [0x20, 0x28];
const CLOCK: [usize; 2] = [0x30, 0x38];
const MASK: usize = 0x48;
const STAT: usize = 0x50;
const COUNT: usize = 0x7C;
const FIFO: usize = 0x80;
const PORT: usize = 0x100;
const PDI: usize = 0x1100;

/// Il numero che ascoltano tutti i chip.
const ALL: u8 = 15;

fn read(n: u8, reg: u16) -> u32 {
    2 << 28 | (n as u32) << 24 | (reg as u32) << 8
}

fn write(n: u8, reg: u16, v: u8) -> u32 {
    3 << 28 | (n as u32) << 24 | (reg as u32) << 8 | v as u32
}

/// Un registro del chip fuori dai primi 32 KB: due comandi scelgono la pagina, poi si va al posto dentro di lei.
fn page(n: u8, at: u32) -> (Vec<u32>, u16) {
    if at < 0x8000 {
        return (vec![], at as u16);
    }
    (vec![write(n, 0x48, (at >> 23) as u8), write(n, 0x49, (at >> 15) as u8)], 0x8000 | (at & 0x7FFF) as u16)
}

/// Il byte alto di un registro da 16 bit sta qui: scritto prima, letto dopo.
const HIGH: u16 = 1 << 13;

/// Suono che passa su un collegamento: quale, porta del controller, verso (vero = verso il computer), e chi ci sta (numero, porta).
pub struct Lane {
    pub link: usize,
    pub pdi: u8,
    pub input: bool,
    pub on: bool,
    pub ends: Vec<(u8, u8)>,
}

struct Link {
    line: Line,
    /// Dove comincia il controller, e quanto più in là stanno alcuni dei suoi registri.
    base: usize,
    more: usize,
    shape: (u16, u16),
    /// Il banco in uso.
    bank: u16,
}

pub struct Links {
    gen: Gen,
    /// L'elenco dei collegamenti nel controller HDA, e in quell'elenco (da ACE2) quello di SoundWire.
    list: Option<usize>,
    own: Option<usize>,
    v: Vec<Link>,
    /// Hanno già corrente: da qui in poi basta resettare chi c'è attaccato.
    pub lit: bool,
}

impl Links {
    pub fn new(gen: Gen, list: Option<usize>, lines: &[Line]) -> Links {
        let v = lines.iter().filter_map(|l| {
            let i = l.n as usize;
            let (base, more) = if gen >= Gen::Ace2 { (0x3_0100 + 0x8000 * i, 0x4000) } else { (0x3_0000 + 0x1_0000 * i, 0) };
            Some(Link { line: *l, base, more, shape: l.shape().filter(|_| i < 4)?, bank: 0 })
        });
        Links { gen, list, own: None, v: v.collect(), lit: false }
    }

    pub fn len(&self) -> usize {
        self.v.len()
    }

    /// Il numero vero di un collegamento.
    pub fn number(&self, k: usize) -> u8 {
        self.v[k].line.n
    }

    /// I registri di contorno, uguali per tutti i collegamenti o (da ACE2) uno per ognuno.
    fn shim(&self, k: usize) -> usize {
        match self.gen {
            Gen::Cavs25 => 0x2_C000,
            Gen::Ace1 => 0x3_8000,
            _ => 0x3_0000 + 0x8000 * self.v[k].line.n as usize,
        }
    }

    /// Dove si danno i tempi a tutti insieme: registro, bit che arma un collegamento, bit che li fa partire.
    fn sync(&self) -> Option<(usize, u32, u32)> {
        if self.gen >= Gen::Ace2 { Some((self.own? + 0x1C, 24, 1 << 23)) } else { Some((self.shim(0) + 0xC, 16, 1 << 24)) }
    }

    fn arm(&self, io: &Io, k: usize) {
        if let Some((at, arm, _)) = self.sync() {
            edit(if self.gen >= Gen::Ace2 { io.hda } else { io.dsp }, at, 0, 1 << (arm + self.v[k].line.n as u32));
        }
    }

    fn go(&self, io: &Io) {
        if let Some((at, _, go)) = self.sync() {
            edit(if self.gen >= Gen::Ace2 { io.hda } else { io.dsp }, at, 0, go);
        }
    }

    /// Accende i collegamenti e i loro controller, e resetta i chip. Falso: non rispondono.
    pub fn start(&mut self, io: &Io) -> bool {
        if self.gen >= Gen::Ace2 {
            // Fra i collegamenti nuovi del controller HDA quello di SoundWire è il numero 0.
            let Some(l) = self.list else { return false };
            self.own = (0..=io.hda.read(l + 4, 4) as usize & 0xF).map(|i| l + 0x40 + 0x40 * i).find(|at| io.hda.read(*at, 4) >> 28 & 1 == 1 && io.hda.read(at + 0x20, 4) >> 24 == 0);
        }
        self.lit = self.lit || !self.v.is_empty() && if self.gen >= Gen::Ace2 { self.power(io) } else { self.power_old(io) };
        self.lit && (0..self.v.len()).all(|k| self.begin(io, k))
    }

    /// Da dove prendere l'orologio, e ogni quanti dei suoi battiti c'è un punto comune (4 kHz).
    fn beat(&self, k: usize) -> (u32, u32) {
        match self.v[k].line.mclk {
            m if m % 6_000_000 == 0 => (2, 96_000),
            m if m % 2_400_000 == 0 => (0, 38_400),
            _ => (1, 24_576),
        }
    }

    fn power(&self, io: &Io) -> bool {
        let Some(at) = self.own else { return false };
        (0..self.v.len()).all(|k| {
            let n = self.v[k].line.n as u32;
            edit(io.hda, at + 4, 0, 1 << (16 + n));
            if !until(io.hda, 10_000, at + 4, 1 << (23 + n), 1 << (23 + n)) {
                return false;
            }
            let (source, khz) = self.beat(k);
            let side = self.shim(k) + 0x6000;
            edit(io.dsp, side + 4, 7 << 27, source << 27);
            if k == 0 {
                edit(io.hda, at + 0x1C, 0xF_FFFF, khz / 4 - 1 | 1 << 20);
                if !until(io.hda, 10_000, at + 0x1C, 1 << 20, 0) {
                    return false;
                }
            }
            io.dsp.write(side + 0xE, 2, self.v[k].line.act as u32 | 1);
            rest(io.dsp, 10);
            true
        })
    }

    fn power_old(&self, io: &Io) -> bool {
        let (b, shim) = (io.dsp, self.shim(0));
        let choice = b.read(shim, 4) >> 8 & 1 == 1;
        let (mut source, mut khz) = self.beat(0);
        if !choice && source == 2 {
            (source, khz) = (0, 24_000);
        }
        let all = self.v.iter().fold(0, |m, l| m | 1 << l.line.n);
        edit(b, shim + 0xC, 0x7FFF, khz / 4 - 1 | 1 << 15);
        edit(b, shim + 4, 0, all);
        if !until(b, 10_000, shim + 4, all << 8, all << 8) || !until(b, 10_000, shim + 0xC, 1 << 15, 0) {
            return false;
        }
        if choice {
            edit(b, shim + 4, 7 << 27, source << 27);
        }
        for l in &self.v {
            let at = shim + 0x60 * l.line.n as usize;
            // I due fili passano dalle mani del contorno a quelle del controller, un interruttore per volta.
            let (mut v, steps) = (b.read(at + 0x6C, 2), [(0, 1 << 5), (0, 1 << 6), (0, 1 << 3), (0, 1 << 4), (1 << 4, 0), (1 << 3, 0), (0, 1), (1 << 5 | 1 << 2, 0)]);
            for (off, on) in steps {
                v = v & !off | on;
                b.write(at + 0x6C, 2, v);
                rest(b, 10);
            }
            let v = b.read(at + 0x6E, 2) & !(3 << 3);
            b.write(at + 0x6E, 2, v | 1 << 3 | 1 | 2);
            rest(b, 10);
        }
        true
    }

    /// Rende validi i registri appena scritti.
    fn update(&self, io: &Io, k: usize) -> bool {
        let at = self.v[k].base + UPDATE;
        io.dsp.write(at, 4, 1);
        until(io.dsp, 10_000, at, 1, 0)
    }

    /// Mette in moto un controller e resetta i chip che ha attaccati.
    fn begin(&mut self, io: &Io, k: usize) -> bool {
        let Link { line, base, more, shape, .. } = self.v[k];
        let b = io.dsp;
        edit(b, base + CONTROL, 0, 1 << 6);
        if !self.update(io, k) || !until(b, 10_000, base + CONTROL, 1 << 6, 0) {
            return false;
        }
        self.arm(io, k);
        for i in 0..2 {
            edit(b, base + CLOCK[i], 0xFF, line.mclk / line.clock - 1);
            b.write(base + SSP[i], 4, 48_000 / 4000);
        }
        b.write(base + SHAPE, 4, code(shape));
        b.write(base + MASK, 4, 0);
        edit(b, base + CONTROL, 0, 1 << 7); // code vuote
        edit(b, base + more + CONTROL, 1, 1 << 1);
        edit(b, base + CONFIG, 1 << 6, 0);
        edit(b, base + more + CONFIG, 1 << 5 | 1 << 3 | 7, 1 << 7);
        b.write(base + UPDATE, 4, 1);
        self.go(io);
        if !until(b, 10_000, base + UPDATE, 1, 0) {
            return false;
        }
        edit(b, base + CONTROL, 0, 1 << 4);
        self.v[k].bank = 0;
        self.update(io, k) && until(b, 10_000, base + CONTROL, 1 << 4, 0)
    }

    /// Mette in coda fino a otto comandi.
    fn queue(&self, io: &Io, k: usize, cmds: &[u32]) {
        let Link { base, more, .. } = self.v[k];
        cmds.iter().enumerate().for_each(|(i, c)| io.dsp.write(base + more + FIFO + 4 * i, 4, *c));
    }

    /// Aspetta `n` risposte: un fotogramma l'una (21 µs).
    fn answers(&self, io: &Io, k: usize, n: usize) -> Result<[u8; 8], Miss> {
        let Link { base, more, .. } = self.v[k];
        if !wait(io.dsp, 5000, |b| b.read(base + COUNT, 4) as usize & 0x3F >= n) {
            return Err(Miss::Dead);
        }
        let (mut out, mut ok) = ([0; 8], true);
        for (i, o) in out.iter_mut().enumerate().take(n) {
            let r = io.dsp.read(base + more + FIFO + 4 * i, 4);
            ok &= r & 3 == 1;
            *o = (r >> 8) as u8;
        }
        if ok { Ok(out) } else { Err(Miss::No) }
    }

    fn send(&self, io: &Io, k: usize, cmds: &[u32]) -> Result<[u8; 8], Miss> {
        self.queue(io, k, cmds);
        self.answers(io, k, cmds.len())
    }

    /// Un registro da un byte del chip `n`.
    pub fn get(&self, io: &Io, (k, n): (usize, u8), at: u32) -> Result<u8, Miss> {
        let (mut c, at) = page(n, at);
        c.push(read(n, at));
        self.send(io, k, &c).map(|r| r[c.len() - 1])
    }

    pub fn put(&self, io: &Io, (k, n): (usize, u8), at: u32, v: u8) -> Result<(), Miss> {
        let (mut c, at) = page(n, at);
        c.push(write(n, at, v));
        self.send(io, k, &c).map(|_| ())
    }

    /// Un registro da 16 bit.
    pub fn get16(&self, io: &Io, (k, n): (usize, u8), at: u32) -> Result<u16, Miss> {
        let (mut c, at) = page(n, at);
        c.extend([read(n, at), read(n, at | HIGH)]);
        self.send(io, k, &c).map(|r| u16::from_le_bytes([r[c.len() - 2], r[c.len() - 1]]))
    }

    pub fn put16(&self, io: &Io, (k, n): (usize, u8), at: u32, v: u16) -> Result<(), Miss> {
        let (mut c, at) = page(n, at);
        c.extend([write(n, at | HIGH, (v >> 8) as u8), write(n, at, v as u8)]);
        self.send(io, k, &c).map(|_| ())
    }

    /// Un chip senza numero sta aspettando su questo collegamento.
    pub fn knock(&self, io: &Io, k: usize) -> bool {
        io.dsp.read(self.v[k].base + STAT, 4) & 3 != 0
    }

    /// Chi è. Se aspettano in tanti rispondono insieme, e a ogni byte chi perde si ritira: ne resta uno.
    pub fn who(&self, io: &Io, k: usize) -> Result<[u8; 6], Miss> {
        let r = self.send(io, k, &[0x50, 0x51, 0x52, 0x53, 0x54, 0x55].map(|r| read(0, r)))?;
        Ok(r[..6].try_into().unwrap())
    }

    /// Gli dà il numero `n` e, se è di quelli che lo chiedono, gli dice che orologio c'è.
    pub fn name(&self, io: &Io, k: usize, n: u8, class: u8) -> Result<(), Miss> {
        self.send(io, k, &[write(0, 0x46, n)])?;
        if class != 0 {
            let Line { mclk, clock, .. } = self.v[k].line;
            let (base, hz) = match mclk {
                m if m % 6_000_000 == 0 => (2, 24_000_000),
                m if m % 2_400_000 == 0 => (1, 19_200_000),
                _ => (3, 24_576_000),
            };
            let scale = (hz / clock).max(1).ilog2() as u8 + 1;
            self.send(io, k, &[write(n, 0x4D, base), write(n, 0x62, scale), write(n, 0x72, scale)])?;
        }
        // Gli errori di quando non c'era ancora un passo comune.
        self.send(io, k, &[write(n, 0x40, 7)]).map(|_| ())
    }

    /// Una porta libera del controller: le prime due sono riservate, poi quelle nei due versi, d'ingresso, d'uscita.
    pub fn port(&self, io: &Io, k: usize, input: bool, used: &[u8]) -> Option<u8> {
        let at = if self.gen >= Gen::Ace2 { self.shim(k) + 0x10 } else { self.shim(k) + 0x20 + 0x60 * self.v[k].line.n as usize };
        let cap = io.dsp.read(at, 2) as u8 as u16 | (io.dsp.read(at, 2) as u16 & 0x1F00);
        let [ins, outs, both] = [cap & 15, cap >> 4 & 15, cap >> 8].map(|n| n as u8);
        let own = if input { both..both + ins } else { both + ins..both + ins + outs };
        (0..both).chain(own).find(|p| *p > 1 && *p < 16 && !used.contains(p))
    }

    /// Il numero di una porta del controller per il DSP.
    pub fn gate(&self, k: usize, pdi: u8) -> u32 {
        self.v[k].line.n as u32 * 16 + pdi as u32 + if pdi >= 2 { 5 } else { 3 }
    }

    /// Lega una porta del controller al DSP: da ACE2 passando dal flusso `tag` del controller HDA. Zero: la scioglie.
    pub fn bind(&self, io: &Io, k: usize, pdi: u8, input: bool, tag: u32) {
        let (b, i, y) = (io.dsp, self.v[k].line.n as usize, pdi as usize);
        let map = 1 << 4 | (input as u32) << 15;
        if self.gen >= Gen::Ace2 {
            b.write(self.shim(k) + 0x16 + 4 * y, 2, if tag == 0 { 0 } else { map | tag << 8 });
        } else if tag != 0 {
            b.write(self.shim(k) + 0x60 * i + 0x22 + 2 * y, 2, map | self.gate(k, pdi) << 8);
            let alh = if self.gen == Gen::Ace1 { 0x2_4000 } else { 0x2_C800 };
            edit(b, alh + 4 * self.gate(k, pdi) as usize, 0xF_00FF, 1 << 16 | 3);
        }
        if tag != 0 {
            let base = self.v[k].base;
            edit(b, base + PORT + 0x80 * y + 0x30, 1 << 7, (input as u32) << 7);
            b.write(base + PDI + 16 * y, 4, 1 << 24 | 3 << 8 | pdi as u32);
        }
    }

    /// Mette in vigore `lanes` sui collegamenti `on` (un bit l'uno), tutti nello stesso istante.
    pub fn turn(&mut self, io: &Io, on: u32, lanes: &[Lane]) -> Result<(), Miss> {
        let links: Vec<usize> = (0..self.v.len()).filter(|k| on >> k & 1 == 1).collect();
        for &k in &links {
            self.plan(io, k, lanes)?;
        }
        links.iter().for_each(|k| self.arm(io, *k));
        for &k in &links {
            let Link { shape, bank, .. } = self.v[k];
            // Bit 31: al punto comune, non subito.
            self.queue(io, k, &[1 << 31 | write(ALL, 0x60 + 0x10 * (bank ^ 1), code(shape) as u8)]);
        }
        self.go(io);
        for &k in &links {
            self.answers(io, k, 1)?;
            self.v[k].bank ^= 1;
        }
        Ok(())
    }

    /// Riempie il banco fermo di un collegamento.
    fn plan(&self, io: &Io, k: usize, lanes: &[Lane]) -> Result<(), Miss> {
        const BITS: u16 = 2 * 24;
        let Link { base, bank, shape: (rows, cols), .. } = self.v[k];
        let next = bank ^ 1;
        // I flussi stanno uno dietro l'altro nelle ultime colonne, quante ne servono; il primo bit resta libero.
        let need = 1 + BITS * lanes.iter().filter(|l| l.link == k && l.on).count() as u16;
        let width = need.div_ceil(rows);
        if width >= cols {
            return Err(Miss::No);
        }
        let (every, span) = (rows * cols - 1, (cols - width) << 4 | (cols - 1));
        let mut at = 1;
        for l in lanes.iter().filter(|l| l.link == k) {
            let mine = base + PORT + 0x80 * l.pdi as usize + 0x18 * next as usize;
            if l.on {
                for (r, v) in [(0, 23 << 8), (8, every), (0xC, at), (0x10, span)] {
                    io.dsp.write(mine + r, 4, v as u32);
                }
            }
            io.dsp.write(mine + 4, 4, if l.on { 3 } else { 0 });
            for &(n, dp) in &l.ends {
                let port = 0x100 * dp as u16;
                let to = port + 0x20 + 0x10 * next;
                if !l.on {
                    // Se non c'è più non parla di sicuro.
                    if self.send(io, k, &[write(n, to, 0)]) == Err(Miss::Dead) {
                        return Err(Miss::Dead);
                    }
                    continue;
                }
                let [every, at] = [every, at].map(u16::to_le_bytes);
                self.send(io, k, &[
                    write(n, port + 3, 23),
                    write(n, to + 2, every[0]),
                    write(n, to + 3, every[1]),
                    write(n, to + 4, at[0]),
                    write(n, to + 5, at[1]),
                    write(n, to + 6, span as u8),
                    write(n, to + 7, 0),
                    write(n, to, 3),
                ])?;
            }
            at += if l.on { BITS } else { 0 };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_forma_del_fotogramma() {
        let line = Line::new(0);
        assert_eq!(line.shape(), Some((50, 4)));
        assert_eq!(code((50, 4)), 1 << 3 | 1);
        assert_eq!(Line { mclk: 12_288_000, clock: 6_144_000, rows: 64, ..line }.shape(), Some((64, 4)));
        assert_eq!(Line { clock: 9_600_000, ..line }.shape(), Some((50, 8)));
        // Righe che non stanno con l'orologio: le più vicine che ci stanno.
        assert_eq!(Line { rows: 77, ..line }.shape(), Some((50, 4)));
        assert_eq!(Line { clock: 4_810_000, ..line }.shape(), None);
        // Orologi che non si dividono, o che non ci sono.
        assert_eq!(Line { mclk: 24_000_000, clock: 9_600_000, ..line }.shape(), None);
        assert_eq!(Line { mclk: 0, ..line }.shape().or(Line { clock: 0, ..line }.shape()), None);
    }

    #[test]
    fn i_valori_del_firmware() {
        let of = |v: &'static [(&str, u64)]| Line::read(2, |name| v.iter().find(|p| p.0 == name).map(|p| p.1));
        assert_eq!(of(&[]), Some(Line::new(2)));
        assert_eq!(of(&[("intel-quirk-mask", 2)]), None);
        assert_eq!(of(&[("intel-quirk-mask", 1), ("intel-sdw-ip-clock", 24_576_000), ("mipi-sdw-max-clock-frequency", 6_144_000), ("mipi-sdw-default-frame-row-size", 64)]), Some(Line { mclk: 12_288_000, clock: 6_144_000, rows: 64, ..Line::new(2) }));
        // Registro 0x0E: DODS 1, DODSE 2, DOAIS 3-4, DOAISE 5, CLSS 6, CLDS 7-11, DODSE2 12-13, DOAISE2 14, CLDE 15.
        assert_eq!(of(&[("intel-sdw-doais", 1), ("intel-sdw-dods", 0), ("intel-sdw-clds", 0x15), ("intel-sdw-dodse2", 7)]).map(|l| l.act), Some(1 << 3 | 1 << 5 | 0x15 << 7 | 3 << 12));
    }
}
