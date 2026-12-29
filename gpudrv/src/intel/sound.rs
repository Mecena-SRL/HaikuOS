//! Il suono dei monitor collegati a una scheda Intel, da Ivy Bridge a Raptor Lake. Lo schermo resta come l'ha acceso
//! il firmware: qui si chiede al monitor che cosa sa suonare, lo si scrive dove lo legge la parte audio, e si dice
//! all'uscita di mandare anche i pacchetti del suono. Dopo il sonno (S3) i monitor esterni restano spenti, e la scheda
//! audio se ne accorge da sé.
//!
//! Registri e ordine da i915 (Linux, `intel_audio.c`, `intel_gmbus.c`, `intel_hdmi.c`; Copyright © Intel Corporation,
//! licenza MIT). Mai provato su una scheda vera: `tests/sound/intel.rs` ne imita una.

use alloc::vec::Vec;

use haiku_gpu::host::Host;

use super::aux_ch::Aux;
use super::chip::{Hw, Model, BDW, CHV, GLK, HSW};
use super::{Card, Regs};
use crate::sound::{self, Sink, Wires};

const ON: u32 = 1 << 31;
/// Quali immagini hanno il suono e una tabella valida (quattro bit l'una), da Haswell in poi.
const TELL: u32 = 0x6_50c0;
/// Come si contano i campioni: a multipli del DisplayPort, a mano, e per quale orologio dell'immagine.
const COUNT: u32 = 1 << 29;
const BY_HAND: u32 = 1 << 28;
const PIXELS: u32 = 15 << 16;

struct Monitors<H, R> {
    hw: Hw<H, R>,
    card: Card,
    /// I due fili sono numerati come sui chipset fino al 2017.
    old: bool,
    /// Canali che hanno già risposto per un altro monitor.
    used: Vec<u32>,
}

/// Un'uscita accesa: quale immagine manda, da quale porta (0 = A).
#[derive(Clone, Copy)]
struct Out {
    id: u32,
    port: u32,
    dp: bool,
}

/// Dà voce ai monitor accesi: ritorna quanti ne ha trovati che suonano. `pch` = il numero del chipset (0:1f.0). Con
/// Haswell e Broadwell anche i due numeri con cui la loro scheda audio fa 24 MHz dall'orologio dello schermo.
pub fn sound<H: Host, R: Regs>(host: H, io: R, card: Card, pch: u16) -> (usize, Option<[u16; 2]>) {
    const OLD: [u16; 10] = [0x1c00, 0x1e00, 0x8c00, 0x9c00, 0x8c80, 0x9c80, 0xa100, 0x9d00, 0xa280, 0xa380];
    let Some(model) = Model::find(card.name).filter(|m| !m.is(CHV) && m.ver < 13) else { return (0, None) };
    let mut m = Monitors { hw: Hw { host, io, model, table: 0 }, card, old: OLD.contains(&(pch & 0xff80)), used: Vec::new() };
    let outs = if model.ivy() { m.chipset() } else { m.outs() };
    let on: Vec<_> = outs.into_iter().filter_map(|o| Some((o, m.eld(o)?))).collect();
    if on.is_empty() {
        return (0, None);
    }
    m.rouse();
    for (o, eld) in &on {
        if model.ivy() { m.tell_chipset(*o, eld) } else { m.tell(*o, eld) }
    }
    let pace = model.is(HSW | BDW).then(|| match m.hw.beat(m.low()) {
        270 => [4, 90],
        169 => [16, 225],
        338 => [8, 225],
        _ => [4, 75],
    });
    (on.len(), pace)
}

impl<H: Host, R: Regs> Monitors<H, R> {
    fn r(&self, at: u32) -> u32 {
        self.hw.io.r32(at)
    }

    fn set(&mut self, at: u32, clear: u32, set: u32) {
        let v = self.r(at) & !clear | set;
        self.hw.io.w32(at, v);
    }

    fn pause(&self, us: u64) {
        self.hw.until(us, |_| false);
    }

    fn low(&self) -> bool {
        self.card.device >> 8 == 0x0a
    }

    /// Le uscite accese in HDMI o DisplayPort, da Haswell in poi. In DVI non passa suono.
    fn outs(&self) -> Vec<Out> {
        let new = self.hw.model.ver == 12;
        (0..3 + new as u32)
            .filter_map(|id| {
                let v = self.r(0x6_0400 + 0x1000 * id);
                let port = if new { (v >> 27 & 15).checked_sub(1)? } else { v >> 28 & 7 };
                let dp = match v >> 24 & 7 {
                    0 => false,
                    2 => true,
                    _ => return None,
                };
                (v & ON != 0 && port < 9).then_some(Out { id, port, dp })
            })
            .collect()
    }

    /// Quelle di Ivy Bridge, che stanno nel chipset.
    fn chipset(&self) -> Vec<Out> {
        let hdmi = (1..4).map(|port| (port, self.r(0xe_1130 + 0x10 * port)));
        let hdmi = hdmi.filter(|(_, v)| v & (ON | 3 << 10 | 1 << 9) == ON | 2 << 10 | 1 << 9).map(|(port, v)| Out { id: v >> 29 & 3, port, dp: false });
        let dp = (0..3).map(|id| (id, self.r(0xe_0300 + 0x1000 * id)));
        let dp = dp.filter(|(_, v)| v & ON != 0 && v >> 29 & 3 != 3).map(|(id, v)| Out { id, port: 1 + (v >> 29 & 3), dp: true });
        hdmi.chain(dp).filter(|o| o.id < 3).collect()
    }

    /// Che cosa sa suonare il monitor di quell'uscita, se suona.
    fn eld(&mut self, o: Out) -> Option<Vec<u8>> {
        let (what, port) = (if o.dp { "DisplayPort" } else { "HDMI" }, (b'A' + o.port as u8) as char);
        let sink = self.sink(o);
        let why = match &sink {
            None => "non dice che cosa sa fare",
            Some(Sink { eld: None, .. }) => "non suona",
            _ => "suona",
        };
        self.hw.io.note(format_args!("{what} {port}: il monitor {why}"));
        sink?.eld
    }

    /// Chiede al monitor. Il costruttore del computer può aver scambiato i canali: se da quello solito non risponde
    /// nessuno, si provano gli altri. Non basta se li ha scambiati fra due HDMI accesi insieme.
    fn sink(&mut self, o: Out) -> Option<Sink> {
        let list = if o.dp { self.channels(o.port) } else { self.pins(o.port) };
        if !o.dp {
            // La scheda non muova i fili da sé.
            [0xc_5100, 0xc_5110].into_iter().for_each(|at| self.hw.io.w32(at, 0));
        }
        for at in list {
            if self.used.contains(&at) {
                continue;
            }
            let sink = if o.dp { self.ask(at, o.port) } else { sound::sink(false, |n| sound::wires(&mut Line { m: self, at }, n)) };
            if sink.is_some() {
                self.used.push(at);
                return sink;
            }
        }
        None
    }

    /// I canali di servizio di una porta DisplayPort, il primo è il suo. Fino a Broadwell stanno nel chipset.
    fn channels(&self, port: u32) -> Vec<u32> {
        let base = if self.hw.model.ver < 9 && port > 0 { 0xe_4010 } else { 0x6_4010 };
        // La porta E di Skylake non ne ha uno suo.
        let list = if self.hw.model.ver == 9 && port == 4 { &[3, 2, 1][..] } else { &[port] };
        list.iter().map(|n| base + 0x100 * n).collect()
    }

    fn ask(&mut self, at: u32, port: u32) -> Option<Sink> {
        let model = self.hw.model;
        if model.ver > 9 {
            // Ogni canale ha la sua corrente.
            self.feed(0x4_5444, port);
        }
        let beat = match () {
            _ if model.ver > 8 => 0,
            _ if port == 0 => self.hw.beat(self.low()),
            // Nel chipset l'orologio è un altro, e quanto va veloce c'è scritto.
            _ => (self.r(0xc_6204) & 0x3ff).div_ceil(2),
        };
        let ch = Aux::new(model, at, beat);
        sound::sink(true, |n| {
            sound::aux(n, |how, to, d| {
                let r = ch.ask(&mut self.hw, how, to, d);
                if !matches!(r, sound::Reply::Got(_)) {
                    self.pause(400);
                }
                r
            })
        })
    }

    /// I registri dei due fili di una porta HDMI, il primo è il suo.
    fn pins(&self, port: u32) -> Vec<u32> {
        let (own, all) = match self.hw.model.ver {
            _ if self.old => ([4, 4, 3, 5, 4].get(port as usize).copied(), &[4, 3, 5][..]),
            12 => (Some(if port < 3 { 1 + port } else { 6 + port }), &[1, 2, 3, 4, 9, 10, 11, 12, 13, 14][..]),
            11 => (Some(if port < 2 { 1 + port } else { 7 + port }), &[1, 2, 3, 9, 10, 11, 12][..]),
            _ => ([1, 1, 2, 4, 1].get(port as usize).copied(), &[1, 2, 4, 3, 9, 10][..]),
        };
        own.into_iter().chain(all.iter().copied().filter(|n| Some(*n) != own)).map(|n| 0xc_5010 + 4 * n).collect()
    }

    /// Dà corrente a una parte della scheda, se non ne ha già.
    fn feed(&mut self, at: u32, n: u32) {
        if self.r(at) >> (2 * n) & 1 == 0 {
            self.set(at, 0, 2 << (2 * n));
            self.hw.until(1_000, |r| r.r32(at) >> (2 * n) & 1 == 1);
        }
    }

    /// Sveglia la parte audio della scheda, e la fa sentire al controller.
    fn rouse(&mut self) {
        let model = self.hw.model;
        match model.ver {
            _ if model.ivy() => return,
            // Rocket Lake e Alder Lake ne hanno una sola delle due.
            11 | 12 => [1, 2].into_iter().for_each(|n| self.feed(0x4_5404, n)),
            _ => self.feed(0x4_5404, 15),
        }
        if model.ver < 9 {
            return;
        }
        if model.ver == 12 {
            // Quanti fili fra le due parti: Tiger e Rocket Lake lo sanno dal firmware, a meno di un errore noto.
            let own = ["Tiger", "Rocket"].iter().any(|n| self.card.name.starts_with(n));
            if !own || self.r(0x6_5900) == 0x9010 {
                self.hw.io.w32(0x6_5900, 0x8010);
            }
        }
        if model.ver > 9 || model.is(GLK) {
            self.set(0x4_8414, 0, ON);
        }
        // Un colpo, e resta acceso: il controller cerca chi c'è quando parte, più tardi.
        for (clear, set) in [(1 << 15, 0), (0, 1 << 15)] {
            self.set(0x6_5f10, clear, set);
            self.pause(1_000);
        }
    }

    /// Dice alla parte audio che il monitor c'è, e che cosa accetta.
    fn tell(&mut self, o: Out, eld: &[u8]) {
        let (at, bit) = (0x100 * o.id, 1 << (4 * o.id));
        if o.dp && self.hw.model.ver > 9 {
            // I pacchetti possono partire appena finisce la riga.
            self.set(0x6_5ef0, 0, 1 << if self.hw.model.ver == 11 { 20 - o.id } else { 24 + o.id });
        }
        self.set(TELL, bit, bit << 2);
        // Vale dal prossimo fotogramma.
        self.pause(20_000);
        self.table(at + 0x6_50b4, at + 0x6_5050, eld);
        self.set(TELL, 0, bit);
        self.count(at + 0x6_5000, o.dp);
        self.set(at + 0x6_5028, 3 << 20, 0);
    }

    /// Lo stesso per Ivy Bridge: la parte audio sta nel chipset, e il suono lo accende la porta.
    fn tell_chipset(&mut self, o: Out, eld: &[u8]) {
        let (at, bit) = (0x100 * o.id, 1 << (4 * (o.port - 1)));
        let port = if o.dp { 0xe_4000 + 0x100 * o.port } else { 0xe_1130 + 0x10 * o.port };
        // La prima scrittura il chipset può perderla.
        (0..2).for_each(|_| self.set(port, 0, 1 << 6));
        self.set(0xe_50c0, bit, 0);
        self.table(at + 0xe_50b4, at + 0xe_5050, eld);
        self.set(0xe_50c0, 0, bit);
        self.count(at + 0xe_5000, o.dp);
    }

    /// La tabella passa da un registro solo, che va avanti da sé.
    fn table(&mut self, ctl: u32, data: u32, eld: &[u8]) {
        self.set(ctl, 31 << 5, 0);
        for w in eld.chunks_exact(4).take(21) {
            self.hw.io.w32(data, u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        }
    }

    /// Il conto dei campioni lo fa la scheda; con l'HDMI parte dai 25,2 MHz, che vanno bene con ogni immagine.
    fn count(&mut self, at: u32, dp: bool) {
        self.set(at, COUNT | BY_HAND | PIXELS, if dp { COUNT } else { 1 << 16 });
    }
}

/// I due fili di un cavo HDMI: l'orologio negli otto bit bassi, i dati in quelli dopo.
struct Line<'a, H, R> {
    m: &'a mut Monitors<H, R>,
    at: u32,
}

impl<H: Host, R: Regs> Wires for Line<'_, H, R> {
    fn set(&mut self, clock: bool, data: bool) {
        // Lasciato, o tirato giù; i bit 5 e 13 sono del firmware.
        let bits = |up: bool| if up { 1 } else { 7 };
        let keep = self.m.r(self.at) & (1 << 13 | 1 << 5);
        self.m.hw.io.w32(self.at, keep | bits(data) << 8 | bits(clock));
    }
    fn get(&mut self) -> (bool, bool) {
        let v = self.m.r(self.at);
        (v >> 4 & 1 == 1, v >> 12 & 1 == 1)
    }
    fn pause(&mut self, us: u64) {
        self.m.pause(us);
    }
}
