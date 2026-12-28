//! Il suono dei monitor collegati a una scheda AMD, dalla prima GCN (Radeon HD 7700) alle RDNA 3 (RX 7000), coi Mac dal
//! 2013 e i Ryzen. Lo schermo resta come l'ha acceso il firmware: qui si chiede al monitor che cosa sa suonare, lo si
//! scrive dove lo legge la parte audio della scheda, e si dice all'uscita di mandare anche i pacchetti del suono.
//!
//! In undici anni i registri si sono spostati, ma quasi niente è cambiato: cinque mappe bastano per tutte. Le due
//! generazioni più nuove (RX 9000, Ryzen AI) contano le uscite in un altro modo, e per ora restano fuori.
//!
//! Registri e ordine da amdgpu (Linux, `display/dc/dce/{dce_audio,dce_stream_encoder,dce_aux,dce_clock_source}.c`,
//! `display/dc/dio/dcn{10,20,30}`, `display/dc/gpio/hw_ddc.c`, `amdgpu/{dce_v6_0,dce_v8_0,dce_v10_0,amdgpu_i2c}.c`;
//! Copyright © Advanced Micro Devices, Inc., licenza MIT). Mai provato su una scheda vera: `tests/sound/amd.rs` ne
//! imita una.

use alloc::vec::Vec;

use haiku_gpu::host::Host;

use super::Regs;
use crate::sound::{self, Reply, Sink, Wires};

/// Dove sta ogni registro, contato a parole. Quelli di un'uscita e di un'immagine, dal loro primo.
struct Map {
    outs: [u32; 7],
    /// Quale immagine manda; com'è fatta la presa, e se è accesa.
    front: u32,
    back: u32,
    /// I pacchetti dell'HDMI, e il passo fra il suo orologio e quello del suono.
    hdmi: u32,
    acr: u32,
    /// L'orologio dei pacchetti, da quale presa della parte audio vengono, come sono fatti.
    clock: u32,
    from: u32,
    send: u32,
    shape: u32,
    info: u32,
    marks: u32,
    /// I pacchetti del DisplayPort.
    sec: u32,
    avi: Avi,
    heads: [u32; 6],
    lines: u32,
    lit: u32,
    row: u32,
    /// Le prese della parte audio: la prima, il passo, e che cosa dichiara a tutti.
    ends: (u32, u32),
    says: u32,
    /// I canali di servizio: i due fili, il DisplayPort, e chi sceglie fra i due (0 = non serve).
    pins: u32,
    aux: [u32; 6],
    pads: u32,
}

/// Come si manda l'avviso dell'immagine.
#[derive(Clone, Copy)]
enum Avi {
    /// Ha i suoi registri.
    Own(u32),
    /// È un pacchetto come gli altri, coi suoi registri o da una porta sola.
    Any,
    Door,
}

const fn row<const N: usize>(at: u32, step: u32, n: usize) -> [u32; N] {
    let (mut r, mut i) = ([0; N], 0);
    while i < n {
        r[i] = at + step * i as u32;
        i += 1;
    }
    r
}

/// Radeon HD 7000 e R9 290, e i processori dello stesso tempo.
const OLD: Map = Map {
    outs: [0x1c00, 0x1f00, 0x4200, 0x4500, 0x4800, 0x4b00, 0x4e00],
    front: 0, back: 0x50, hdmi: 0xc, acr: 0x37, clock: 0, from: 0x4f, send: 0x4b, shape: 0x17, info: 0x4d, marks: 0x41,
    sec: 0xa0, avi: Avi::Own(0x21),
    heads: [0x1b80, 0x1e80, 0x4180, 0x4480, 0x4780, 0x4a80], lines: 7, lit: 0x1c, row: 0x24,
    ends: (0x1780, 6), says: 0x17d8,
    pins: 0x194c, aux: [0x1880, 0x1894, 0x18a8, 0x18c0, 0x18d4, 0x18e8], pads: 0,
};
/// Radeon R9 285 e Fury, e le RX 400 e 500.
const POLARIS: Map = Map {
    outs: [0x4a00, 0x4b00, 0x4c00, 0x4d00, 0x4e00, 0x4f00, 0x5400],
    back: 0x47, hdmi: 9, acr: 0x2e, clock: 0x7e, from: 0x45, send: 0x42, shape: 0x14, info: 0x44, marks: 0x38,
    sec: 0xc3, avi: Avi::Own(0x1e),
    heads: [0x1b80, 0x1d80, 0x1f80, 0x4180, 0x4380, 0x4580],
    ends: (0x17a8, 4), says: 0x182d,
    pins: 0x4868, aux: row(0x5c00, 0x1c, 6), ..OLD
};
/// Vega 56 e 64, Radeon VII, Radeon Pro Vega 16 e 20.
const VEGA: Map = Map {
    outs: row(0x4d3e, 0x100, 6), heads: row(0x3b93, 0x200, 6), ends: (0x3940, 6), says: 0x39c5,
    pins: 0x55a6, aux: row(0x4c26, 0x1c, 6), ..POLARIS
};
/// Ryzen dal 2000 al 5000, e le RX 5000.
const NAVI: Map = Map {
    outs: row(0x5528, 0x100, 6), avi: Avi::Any, heads: row(0x4fea, 0x80, 6), lines: 5, lit: 0x17, row: 0x20,
    ends: (0x3846, 6), says: 0x38cb,
    pins: 0x5d90, aux: row(0x5410, 0x1c, 6), pads: 0x5ddd, ..VEGA
};
/// RX 6000, Steam Deck, Ryzen dal 6000.
const NAVI2: Map = Map {
    front: 0x23, back: 0x48, hdmi: 0x2b, acr: 0x3f, clock: 0x47, from: 0x1d, send: 0x1a, shape: 0xd, info: 0x1b, marks: 0x10,
    avi: Avi::Door, ..NAVI
};
/// RX 7000 e Ryzen 7040 e 8040.
const NAVI3: Map = Map { back: 0x49, hdmi: 0x2c, acr: 0x40, clock: 0x48, ..NAVI2 };

/// La mappa di una scheda, dal nome del chip.
fn map(name: &str) -> Option<Map> {
    Some(match name {
        "Tahiti" | "Pitcairn" | "Verde" | "Oland" | "Bonaire" | "Hawaii" | "Kaveri" | "Kabini" | "Mullins" => OLD,
        "Tonga" | "Fiji" => Map { clock: 0, ..POLARIS },
        "Carrizo" | "Stoney" | "Polaris 10" | "Polaris 11" | "Polaris 12" | "Vegam" => POLARIS,
        "Vega 10" | "Vega 12" | "Vega 20" => VEGA,
        "Raven" => Map { pads: 0, ..NAVI },
        "Renoir" | "Navi 10" | "Navi 12" | "Navi 14" => NAVI,
        "Navi 21" | "Navi 22" | "Navi 23" | "Navi 24" | "VanGogh" | "Sephiroth" | "Rembrandt" | "Raphael" | "Granite Ridge" | "Mendocino" => NAVI2,
        "Phoenix" | "HawkPoint" | "Navi 31" | "Navi 32" | "Navi 33" => NAVI3,
        _ => return None,
    })
}

/// L'orologio di un'immagine DisplayPort: se si conta, quanto, e su quanto.
const DOT: u32 = 0x140;
/// Da dove la parte audio prende i suoi 24 MHz: l'immagine di un HDMI (il primo conto) o l'orologio del DisplayPort.
const BEAT: u32 = 0x16b;
/// Quanto prima di `pads` sta chi regola l'ascolto dei due fili.
const READ: u32 = 0x1e;
/// 24 MHz, in centinaia di Hz come tutti questi conti.
const AUDIO: u32 = 240_000;

/// Un'uscita accesa: l'immagine, i registri di chi fa i pacchetti, la presa da cui il monitor avverte che c'è.
#[derive(Clone, Copy)]
struct Out {
    id: u32,
    at: u32,
    back: u32,
    front: u32,
    head: u32,
    plug: u32,
    dp: bool,
    /// Accesa come un DVI: solo l'immagine.
    dvi: bool,
}

struct Hw<H, R> {
    host: H,
    io: R,
    map: Map,
    /// La prima GCN, che ha qualche registro altrove.
    first: bool,
    /// Canali di servizio che hanno già risposto, e prese della parte audio già date: un bit l'uno.
    heard: u32,
    given: u32,
}

/// Dà voce ai monitor accesi. Ritorna quanti ne ha trovati che suonano.
pub fn sound<H: Host, R: Regs>(host: H, io: R, name: &str) -> usize {
    let Some(map) = map(name) else { return 0 };
    let first = matches!(name, "Tahiti" | "Pitcairn" | "Verde" | "Oland");
    let mut hw = Hw { host, io, map, first, heard: 0, given: 0 };
    // Prima i DisplayPort: così chi cerca un HDMI non tocca i canali su cui parlano loro.
    let mut outs = hw.outs();
    outs.sort_by_key(|o| !o.dp);
    let on: Vec<_> = outs.into_iter().filter_map(|o| hw.sink(o)).collect();
    // Tutti seguono lo stesso orologio: quello di un HDMI, se ce n'è uno.
    let Some(lead) = on.iter().find(|(o, ..)| !o.dp).or(on.first()) else { return 0 };
    hw.beat(lead.0, lead.2);
    // La parte audio va da 32 a 48 kHz, e non si addormenta.
    hw.set(hw.map.says, 0, 0x70);
    hw.set(hw.map.says + 2, 0, 3 << 30);
    on.iter().filter(|(o, sink, hz)| hw.play(*o, sink, *hz)).count()
}

impl<H: Host, R: Regs> Hw<H, R> {
    fn r(&self, at: u32) -> u32 {
        self.io.r32(at)
    }

    fn set(&mut self, at: u32, clear: u32, set: u32) {
        let v = self.r(at) & !clear | set;
        self.io.w32(at, v);
    }

    /// Aspetta fino a `us`. Falso = non è successo.
    fn until(&self, us: u64, ok: impl Fn(&R) -> bool) -> bool {
        let end = self.host.now_us() + us;
        while !ok(&self.io) {
            if self.host.now_us() > end {
                return ok(&self.io);
            }
            core::hint::spin_loop();
        }
        true
    }

    fn pause(&self, us: u64) {
        self.until(us, |_| false);
    }

    /// Le uscite accese che possono portare suono. Più monitor sullo stesso DisplayPort, per ora no.
    fn outs(&self) -> Vec<Out> {
        let m = &self.map;
        let one = |(id, &at): (usize, &u32)| {
            let v = self.r(at + m.back);
            let front = (v >> 8 & 0x7f).trailing_zeros();
            let mode = v >> 16 & 7;
            if at == 0 || v == !0 || self.r(at + m.back + 1) & 1 == 0 || ![0, 2, 3].contains(&mode) {
                return None;
            }
            let (back, at) = (at + m.back, *m.outs.get(front as usize).filter(|at| **at > 0)?);
            let head = self.r(at + m.front) & 7;
            let lit = self.r(m.heads.get(head as usize)? + m.lit) & 1 == 1;
            lit.then_some(Out { id: id as u32, at, back, front, head, plug: v >> 28 & 7, dp: mode == 0, dvi: mode == 2 })
        };
        m.outs.iter().enumerate().filter_map(one).collect()
    }

    /// Che cosa sa suonare il monitor di quell'uscita, se suona, e quanti punti al secondo riceve.
    fn sink(&mut self, o: Out) -> Option<(Out, Sink, u64)> {
        let sink = self.ask(o);
        let hz = if let Some(Sink { eld: Some(_), .. }) = sink { self.pace(o.head) } else { None };
        let why = match (&sink, hz) {
            (None, _) => "non dice che cosa sa fare",
            (Some(Sink { eld: None, .. }), _) => "non suona",
            (_, None) => "è fermo",
            // Oltre, l'HDMI va acceso in un altro modo.
            (_, Some(hz)) if o.dvi && hz > 340_000_000 => "è acceso come un DVI",
            _ => "suona",
        };
        self.io.note(format_args!("{} {}: il monitor {why}, {} kHz", if o.dp { "DisplayPort" } else { "HDMI" }, o.id + 1, hz.unwrap_or(0) / 1000));
        (why == "suona").then_some((o, sink?, hz?))
    }

    /// Chiede al monitor. Quale canale di servizio va con quale presa lo sa solo il costruttore della scheda: si comincia
    /// da quello che il firmware ha legato allo stesso avviso, poi quello con lo stesso numero, poi gli altri. Non basta
    /// se due HDMI accesi insieme li hanno scambiati.
    fn ask(&mut self, o: Out) -> Option<Sink> {
        let mut list: Vec<u32> = (0..6).filter(|n| self.heard >> n & 1 == 0).collect();
        list.sort_by_key(|n| {
            let v = self.r(self.map.aux[*n as usize]);
            if v & 1 == 1 && v >> 20 & 7 == o.plug { 0 } else { 1 + (*n != o.id) as u32 }
        });
        list.into_iter().find_map(|n| {
            // Dopo, la presa torna com'era.
            let (pin, aux, pads) = (self.map.pins + 4 * n, self.map.aux[n as usize], self.map.pads);
            let old = [pin, aux, pads, pads.saturating_sub(READ)].map(|at| (at, if at > 0 { self.r(at) } else { 0 }));
            self.turn(n, o.dp);
            let sink = if o.dp {
                self.wake(aux, o.plug);
                sound::sink(true, |b| {
                    sound::aux(b, |how, to, d| {
                        let r = self.talk(aux, how, to, d);
                        if !matches!(r, Reply::Got(_)) {
                            self.pause(400);
                        }
                        r
                    })
                })
            } else {
                self.set(pin + 1, 0x101, 0);
                self.set(pin + 2, 0x101, 0);
                self.set(pin, 0, 0x101);
                sound::sink(false, |b| sound::wires(&mut Line { hw: self, pin }, b))
            };
            old.into_iter().filter(|(at, _)| *at > 0).for_each(|(at, v)| self.io.w32(at, v));
            self.heard |= (sink.is_some() as u32) << n;
            sink
        })
    }

    /// I due fili fanno anche da canale del DisplayPort: qui si sceglie.
    fn turn(&mut self, n: u32, dp: bool) {
        let (pin, pads) = (self.map.pins + 4 * n, self.map.pads);
        if !dp && self.r(pin) >> 16 & 1 == 1 {
            self.pause(2_000); // che i fili salgano
        }
        self.set(pin, 1 << 16, (dp as u32) << 16);
        if pads > 0 {
            self.set(pads, 1 << (12 + n), (!dp as u32) << (12 + n));
            if !dp {
                self.set(pads - READ, 3 << (10 + 2 * n), 1 << (10 + 2 * n));
            }
        }
    }

    /// Accende un canale DisplayPort, se il firmware non l'ha già fatto, e gli dice da quale presa guardare se c'è qualcuno.
    fn wake(&mut self, aux: u32, plug: u32) {
        if self.r(aux) & 1 == 1 {
            return;
        }
        let again = if self.map.clock > 0 { 1 << 4 } else { 0 };
        self.set(aux, 7 << 20, plug << 20 | again | 1);
        if again > 0 {
            self.until(20, |r| r.r32(aux) >> 5 & 1 == 1);
            self.set(aux, again, 0);
            self.until(20, |r| r.r32(aux) >> 5 & 1 == 0);
        }
    }

    /// Una richiesta sul canale DisplayPort. Lo stesso canale lo usa anche il firmware della scheda: ci si dà il turno.
    fn talk(&mut self, aux: u32, how: u8, to: u32, d: &mut [u8]) -> Reply {
        if self.r(aux + 2) >> 2 & 3 != 2 {
            self.set(aux + 2, 1 << 17, 1 << 16);
        }
        if self.r(aux + 2) >> 2 & 3 != 1 {
            return Reply::Later;
        }
        let r = self.say(aux, how, to, d);
        self.set(aux + 2, 1 << 16, 1 << 17);
        r
    }

    fn say(&mut self, aux: u32, how: u8, to: u32, d: &mut [u8]) -> Reply {
        const FIRST: u32 = 1 << 31; // si ricomincia dal primo byte; poi vanno avanti da sé
        let read = how & 1 == 1;
        self.set(aux + 3, 0, 1 << 1);
        self.until(1_000, |r| r.r32(aux + 4) & 1 == 0);
        let head = [(how as u32) << 4 | to >> 16 & 15, to >> 8 & 255, to & 255, d.len().wrapping_sub(1) as u32 & 255];
        let head = &head[..3 + !d.is_empty() as usize];
        let give = if read { &[][..] } else { &*d };
        self.set(aux + 1, 0x1f << 16 | 15 << 4 | 1, ((head.len() + give.len()) as u32) << 16);
        for (i, v) in head.iter().copied().chain(give.iter().map(|b| *b as u32)).enumerate() {
            self.io.w32(aux + 6, v << 8 | if i == 0 { FIRST } else { 0 });
        }
        self.set(aux + 1, 0, 1);
        let done = self.until(5_000, |r| r.r32(aux + 4) & 1 == 1);
        let v = self.r(aux + 4);
        if v >> 9 & 1 == 1 {
            return Reply::No; // non c'è nessuno
        }
        let n = v >> 24 & 31;
        // Scaduto, o arrivato storto.
        if !done || v & (1 << 23 | 1 << 22 | 1 << 20 | 1 << 14 | 0xf << 4) != 0 || n == 0 {
            return Reply::Later;
        }
        self.io.w32(aux + 6, FIRST | 1);
        match self.r(aux + 6) >> 12 & 15 {
            0 => {
                let n = (n as usize - 1).min(if read { d.len() } else { 0 });
                d.iter_mut().take(n).for_each(|b| *b = (self.r(aux + 6) >> 8) as u8);
                Reply::Got(n)
            }
            2 | 8 => Reply::Later,
            _ => Reply::No,
        }
    }

    /// Quanti punti al secondo manda un'immagine: si guarda ogni quanto ricomincia.
    fn pace(&self, head: u32) -> Option<u64> {
        let (m, at) = (&self.map, self.map.heads[head as usize]);
        let size = |n: u32| (self.r(at + n) & 0x7fff) as u64 + 1;
        let (all, half) = (size(0) * size(m.lines), size(m.lines) as u32 / 2);
        let start = self.host.now_us();
        let (mut last, mut first, mut turns) = (0, None, 0);
        loop {
            let (now, row) = (self.host.now_us(), self.r(at + m.row) & 0x7fff);
            if row + half < last {
                let from = *first.get_or_insert(now);
                if now - from > 50_000 {
                    return Some(all * (turns * 1_000_000) / (now - from));
                }
                turns += 1;
            }
            last = row;
            if now - start > 300_000 {
                return None;
            }
        }
    }

    /// I 24 MHz della parte audio: dall'immagine di un HDMI, o dall'orologio che fa quelle dei DisplayPort.
    fn beat(&mut self, o: Out, hz: u64) {
        if !o.dp {
            self.set(BEAT, 0x77, o.head);
            self.io.w32(BEAT + 2, (hz / 100) as u32);
            self.io.w32(BEAT + 1, AUDIO);
            return;
        }
        // Di solito i due numeri del conto sono in Hz, e il secondo è già quello che si cerca.
        let at = DOT + 4 * o.head;
        let (up, on) = (self.r(at + 1) as u64, self.r(at + 2) as u64);
        let base = if self.r(at) >> 4 & 1 == 0 || up == 0 { 600_000_000 } else { hz * on / up };
        let base = if on.abs_diff(base) < base >> 8 { on } else { base };
        self.io.note(format_args!("orologio dei DisplayPort: {} kHz", base / 1000));
        let to = if self.first { 0x170 } else { 0x16e };
        self.set(BEAT, 0x70, 1 << 4);
        self.io.w32(to + 1, (base / 100) as u32);
        self.io.w32(to, AUDIO);
        if !self.first {
            self.set(BEAT, 0, 1 << 20);
        }
    }

    /// Dà al monitor una presa della parte audio, e accende i pacchetti. Falso = non ce ne sono più.
    fn play(&mut self, o: Out, sink: &Sink, hz: u64) -> bool {
        let Some(eld) = &sink.eld else { return false };
        let given = self.given;
        let own = (0..6).map(|n| (o.front + n) % 6).filter(|n| given >> n & 1 == 0);
        // Quelle che la scheda non ha danno zero, o tutti uno; quelle spente dicono «niente filo».
        let Some(end) = { own }.find(|n| {
            let v = self.look(*n, 0x56);
            ![0, !0].contains(&v) && v >> 30 != 1
        }) else {
            return false;
        };
        self.given |= 1 << end;
        self.tell(end, o.dp, eld);
        if self.map.clock > 0 {
            self.set(o.at + self.map.clock, 0, 1);
        }
        if o.dvi {
            self.dress(o, sink.full);
        }
        self.packets(o, end, hz);
        true
    }

    /// Un registro di una presa della parte audio.
    fn look(&mut self, end: u32, reg: u32) -> u32 {
        let at = self.map.ends.0 + self.map.ends.1 * end;
        self.io.w32(at, reg);
        self.r(at + 1)
    }

    fn put(&mut self, end: u32, reg: u32, v: u32) {
        let at = self.map.ends.0 + self.map.ends.1 * end;
        self.io.w32(at, reg | (self.first as u32) << 8);
        self.io.w32(at + 1, v);
    }

    /// Dice alla parte audio che il monitor c'è, e che cosa accetta.
    fn tell(&mut self, end: u32, dp: bool, eld: &[u8]) {
        const PLUG: u32 = 0x54;
        const HERE: u32 = 1 << 31;
        let awake = !self.first as u32;
        self.put(end, PLUG, awake);
        self.put(end, 0x25, eld[7] as u32 & 0x7f | if dp { 1 << 17 } else { 1 << 16 });
        let (name, sads) = eld[20..].split_at((eld[4] & 31) as usize);
        // C'è posto per un formato solo: quello con più canali, e le frequenze di tutti per chi ne vuole due.
        let pcm = || sads.chunks_exact(3).take(eld[5] as usize >> 4).filter(|s| s[0] >> 3 == 1);
        let best = pcm().max_by_key(|s| s[0] & 7).unwrap_or(&[1, 7, 1]);
        let both = pcm().fold(best[1], |v, s| v | s[1]);
        self.put(end, 0x28, u32::from_le_bytes([best[0] & 7, best[1], best[2], both]));
        (0x29..0x36).for_each(|r| self.put(end, r, 0));
        self.put(end, 0x37, 0);
        self.put(end, 0x3a, u32::from_le_bytes([eld[16], eld[17], eld[18], eld[19]]));
        self.put(end, 0x3b, name.len() as u32 + 1);
        for i in 0..5 {
            let four = name.iter().skip(4 * i).take(4).rev().fold(0, |v, b| v << 8 | *b as u32);
            self.put(end, 0x3e + i as u32, four);
        }
        self.put(end, PLUG, HERE | awake);
        self.put(end, PLUG, HERE);
    }

    /// Da DVI a HDMI: la stessa immagine, con l'avviso di com'è fatta.
    fn dress(&mut self, o: Out, full: bool) {
        let hdmi = o.at + self.map.hdmi;
        let b = sound::picture(full);
        let word = |i: usize| (0..4).rev().fold(0, |v, k| v << 8 | b.get(3 + 4 * i + k).map_or(0, |b| *b as u32));
        let head = u32::from_le_bytes([b[0], b[1], b[2], 0]);
        match self.map.avi {
            Avi::Own(at) => {
                (0..4).for_each(|i| self.io.w32(o.at + at + i as u32, word(i) | if i == 3 { (b[1] as u32) << 24 } else { 0 }));
                self.set(hdmi + 6, 0x3f, 2);
                self.set(hdmi + 5, 0, 3);
            }
            Avi::Any => {
                self.set(o.at + 0x43, 15 << 28, 1 << 17);
                self.io.w32(o.at + 0x24, head);
                (0..8).for_each(|i| self.io.w32(o.at + 0x25 + i as u32, word(i)));
                self.set(o.at + 0x7f, 0, 1 << 2);
                self.set(hdmi + 0x24, 0xffff, 2);
                self.set(hdmi + 7, 0, 3);
            }
            Avi::Door => {
                self.set(o.at + 5, 1 << 4, 1); // la sua memoria dorme
                self.set(o.at + 4, 0, 1 << 4);
                self.set(o.at, 0xff, 0);
                self.io.w32(o.at + 1, head);
                (0..8).for_each(|i| self.io.w32(o.at + 1, word(i)));
                self.set(o.at + 3, 0, 1);
                self.set(hdmi + 0xb, 0xffff, 2);
                self.set(hdmi + 7, 0, 3);
            }
        }
        self.set(hdmi, 0, 1 << 4 | 1);
        self.set(hdmi + 10, 1, 0);
        self.set(hdmi + 4, 0, 0x31);
        self.set(o.back, 7 << 16, 3 << 16);
    }

    /// Accende i pacchetti del suono: per ultimi i campioni.
    fn packets(&mut self, o: Out, end: u32, hz: u64) {
        let Map { hdmi, acr, from, send, shape, info, marks, sec, avi, .. } = self.map;
        let at = o.at;
        if let Avi::Door = avi {
            // Anche la memoria dei pacchetti dorme.
            self.set(at + 0x1f, 3 << 4, 1);
        }
        self.io.w32(at + from, end);
        self.set(at + shape, 1 << 28 | 1, 0xff << 8);
        self.set(at + send, 0, 1 << 26);
        // Il numero di ogni canale, da 1 a 8.
        self.set(at + marks, 15 << 20 | 3 << 28, 1 << 20);
        self.set(at + marks + 1, 15 << 20, 2 << 20);
        self.set(at + marks + 7, 0xff_ffff, 0x87_6543);
        if o.dp {
            self.set(at + info, 0, 1 << 7);
            let next = at + sec + (sec != OLD.sec) as u32;
            self.io.w32(next + 5, 0x8000);
            self.io.w32(next + 9, 1);
            [1 << 4, 0x11 << 8, 1].into_iter().for_each(|bit| self.set(at + sec, 0, bit));
        } else {
            let hdmi = at + hdmi;
            // Quanti pacchetti per riga: le più nuove lo sanno da sé.
            let few = if let Avi::Door = avi { 0 } else { 3 << 16 };
            self.set(hdmi + 2, 3 << 4 | few, 1 << 4 | few);
            // Il rapporto fra i due orologi lo misura la scheda, e lo manda da sé.
            self.set(hdmi + 3, 1 << 31 | 1 << 8, 1 << 12);
            for (i, (n, per)) in [(4096, 1000), (6272, 900), (6144, 1000)].into_iter().enumerate() {
                let acr = at + acr + 2 * i as u32;
                self.set(acr, 0xf_ffff << 12, ((hz / per) as u32) << 12);
                self.set(acr + 1, 0xf_ffff, n);
            }
            self.set(hdmi + 4, 0, 0x31);
            self.set(hdmi + 6, 0x3f << 8, 2 << 8);
            self.set(hdmi + 5, 0, 3 << 4);
            self.set(at + info, 0, 1 << 7);
        }
        self.set(at + send, 0, 1);
    }
}

/// I due fili di un cavo HDMI: l'orologio nel primo bit, i dati nel nono.
struct Line<'a, H, R> {
    hw: &'a mut Hw<H, R>,
    pin: u32,
}

impl<H: Host, R: Regs> Wires for Line<'_, H, R> {
    fn set(&mut self, clock: bool, data: bool) {
        self.hw.set(self.pin + 2, 0x101, !clock as u32 | (!data as u32) << 8);
    }
    fn get(&mut self) -> (bool, bool) {
        let v = self.hw.r(self.pin + 3);
        (v & 1 == 1, v >> 8 & 1 == 1)
    }
    fn pause(&mut self, us: u64) {
        self.hw.pause(us);
    }
}
