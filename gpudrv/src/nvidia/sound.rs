//! Il suono dei monitor collegati a una scheda NVIDIA, da Kepler ad Ampere (dalla GTX 650 alla RTX 3090 Ti). Lo schermo
//! resta come l'ha acceso il firmware: qui si chiede al monitor che cosa sa suonare, lo si scrive dove lo legge la parte
//! audio della scheda (che è una Intel HDA), e si dice all'uscita di mandare anche i pacchetti del suono.
//!
//! Registri e ordine da nouveau (Linux, `nvkm/engine/disp/{gf119,gk104,gm200,gp100,gv100,tu102,ga102,nv50}.c`,
//! `nvkm/subdev/i2c`, `dispnv50/disp.c`; Copyright 2012-2022 Red Hat Inc., licenza MIT). Le RTX 40 le accende solo il
//! programma chiuso di NVIDIA. Mai provato su una scheda vera: `tests/sound/nvidia.rs` ne imita una.

use alloc::vec::Vec;

use haiku_gpu::host::Host;

use super::rom::{Rom, Service};
use super::Regs;
use crate::sound::{self, Reply, Sink, Wires};

/// Byte del monitor che la scheda audio può leggere.
const TABLE: u32 = 0x60;

/// Dove stanno i registri: con Volta la parte dei monitor è stata rifatta.
struct Map {
    /// Quali uscite ha la scheda.
    have: u32,
    /// Lo stato di un'uscita, e quello di un'immagine (e quanto dista la prossima): quello che si vede adesso.
    out: u32,
    head: (u32, u32),
    /// Di un'immagine: punti e righe in tutto, dove finisce il nero, dove comincia, punti al secondo.
    raster: [u32; 4],
    /// I pacchetti HDMI, e che cosa c'è dentro.
    hdmi: u32,
    info: u32,
    /// Il suono dentro un DisplayPort.
    dp: u32,
    /// A quale voce della scheda audio va un'immagine.
    entry: u32,
}

const KEPLER: Map = Map {
    have: 0x61_2004,
    out: 0x64_0200,
    head: (0x64_0400, 0x300),
    raster: [0x14, 0x1c, 0x20, 0x50],
    hdmi: 0x61_6798,
    info: 0x69_0000,
    dp: 0x61_6618,
    entry: 0x61_6548,
};
const VOLTA: Map = Map {
    have: 0x61_0060,
    out: 0x68_8300,
    head: (0x68_a000, 0x400),
    raster: [0x64, 0x6c, 0x70, 0x0c],
    hdmi: 0x61_65c0,
    info: 0x6f_0000,
    dp: 0x61_6560,
    entry: 0x61_6528,
};

struct Hw<'a, H, R> {
    host: &'a H,
    io: &'a mut R,
    chip: u32,
    map: &'static Map,
    /// Da Maxwell 2: ogni uscita può andare su ogni presa, e i canali di servizio stanno altrove.
    new: bool,
}

/// Un'uscita accesa.
#[derive(Clone, Copy)]
struct Out {
    id: u32,
    /// Quale immagine manda.
    head: u32,
    dp: bool,
    /// Su quale delle sue due coppie di fili.
    pair: u32,
}

/// Dà voce ai monitor accesi. Ritorna quanti ne ha trovati che suonano.
pub fn sound<H: Host, R: Regs>(host: &H, io: &mut R) -> usize {
    let chip = io.r32(0) >> 20 & 0x1ff;
    // Le altre generazioni si fanno in altro modo; la 0xea è quella dei tablet, la 0x170 non ha monitor, e
    // qualche altra li ha spenti in fabbrica.
    if !matches!(chip, 0xe4..=0x140 | 0x160..=0x17f) || matches!(chip, 0xea | 0x170) || matches!(chip, 0x110..=0x16f) && io.r32(0x2_1c04) & 1 == 1 {
        return 0;
    }
    let mut hw = Hw { host, io, chip, map: if chip < 0x140 { &KEPLER } else { &VOLTA }, new: chip >= 0x120 };
    let outs = hw.outs();
    if outs.is_empty() {
        return 0;
    }
    // La ROM si legge solo mentre la scheda non la usa per sé.
    hw.set(0x8_8050, 1, 0);
    let rom = Rom::start(|at| hw.io.r32(0x30_0000 + at as u32));
    hw.set(0x8_8050, 0, 1);
    let Some(rom) = rom else {
        hw.io.note(format_args!("suono dei monitor: la ROM non si legge"));
        return 0;
    };
    outs.into_iter().filter(|o| hw.out(&rom, *o)).count()
}

impl<H: Host, R: Regs> Hw<'_, H, R> {
    fn set(&mut self, at: u32, clear: u32, set: u32) {
        let v = self.io.r32(at) & !clear | set;
        self.io.w32(at, v);
    }

    fn pause(&self, us: u64) {
        let end = self.host.now_us() + us;
        while self.host.now_us() < end {
            core::hint::spin_loop();
        }
    }

    /// Aspetta fino a `us`. Falso = non è successo.
    fn until(&self, us: u64, ok: impl Fn(&R) -> bool) -> bool {
        let end = self.host.now_us() + us;
        loop {
            if ok(self.io) {
                return true;
            }
            if self.host.now_us() > end {
                return false;
            }
        }
    }

    /// Le uscite accese che possono portare suono.
    fn outs(&mut self) -> Vec<Out> {
        let have = self.io.r32(self.map.have) >> 8 & 0xff;
        (0..8)
            .filter(|id| have >> id & 1 == 1)
            .filter_map(|id| {
                let v = self.io.r32(self.map.out + 0x20 * id);
                let (dp, pair) = match v >> 8 & 15 {
                    1 => (false, 0),
                    2 => (false, 1),
                    8 => (true, 0),
                    9 => (true, 1),
                    _ => return None, // il pannello di un portatile, o un DVI doppio
                };
                (v & 15 != 0).then(|| Out { id, head: (v & 15).trailing_zeros(), dp, pair })
            })
            .collect()
    }

    fn out(&mut self, rom: &Rom, o: Out) -> bool {
        let what = if o.dp { "DisplayPort" } else { "HDMI" };
        let sink = self.service(rom, o).and_then(|s| self.sink(o.dp, s));
        let Some(Sink { hdmi, full, eld }) = sink else {
            self.io.note(format_args!("{what} {}: il monitor non dice che cosa sa fare", o.id));
            return false;
        };
        let Some(eld) = eld.filter(|e| e.len() <= TABLE as usize) else {
            self.io.note(format_args!("{what} {}: il monitor non suona", o.id));
            return false;
        };
        if !self.able(o.id) {
            self.io.note(format_args!("{what} {}: questa uscita non porta suono", o.id));
            return false;
        }
        if o.dp {
            self.fill(o);
        } else if hdmi {
            self.packets(o, full);
        }
        self.tell(o, &eld);
        self.io.note(format_args!("{what} {}: il monitor suona", o.id));
        true
    }

    /// L'uscita ha la parte audio: i fusibili, o ciò che ci ha scritto sopra il firmware.
    fn able(&self, id: u32) -> bool {
        if !self.new {
            return true;
        }
        let have = match self.io.r32(0x8_a15c) {
            v if v >> 30 & 1 == 1 || self.chip >= 0x160 => v,
            _ if self.chip < 0x130 => self.io.r32(0x10_1034),
            _ if self.chip < 0x140 => self.io.r32(0x10_ebb0) >> 8,
            _ => self.io.r32(0x11_8fb0) >> 8,
        };
        have >> id & 1 == 1
    }

    /// Da che parte si parla al monitor di questa uscita.
    fn service(&self, rom: &Rom, o: Out) -> Option<Service> {
        if !self.new {
            return rom.service(o.dp, o.id, o.pair);
        }
        // Quale presa, e quale sua coppia di fili, prende da questa uscita.
        let m = (0..8).find(|m| self.io.r32(0x61_2308 + 0x80 * m) & 15 == o.id + 1)?;
        rom.service(o.dp, m / 2, m % 2)
    }

    fn sink(&mut self, dp: bool, s: Service) -> Option<Sink> {
        // La presa che sa fare tutte e due le lingue va messa su quella giusta, e poi com'era.
        let pad = s.pad.map(|p| self.near(0xd970) + 0x50 * p);
        let old = pad.map(|p| (self.io.r32(p), self.io.r32(p + 12)));
        if let Some(p) = pad {
            self.set(p, 0xc003, if dp { 2 } else { 0xc001 });
            self.set(p + 12, 1, 0);
        }
        let sink = if dp {
            let ch = s.aux?;
            sound::sink(true, |n| sound::aux(n, |how, to, d| self.talk(ch, how, to, d)))
        } else {
            let at = 0xd014 + 0x20 * s.ddc?;
            self.io.w32(at, 7);
            sound::sink(false, |n| sound::wires(&mut Line { hw: self, at }, n))
        };
        if let (Some(p), Some(old)) = (pad, old) {
            self.io.w32(p, old.0);
            self.io.w32(p + 12, old.1);
        }
        sink
    }

    /// I canali di servizio dei DisplayPort si sono spostati con Maxwell 2.
    fn near(&self, at: u32) -> u32 {
        if self.new { at } else { at + 0xb90 }
    }

    /// Una richiesta sul canale di servizio di un DisplayPort.
    fn talk(&mut self, ch: u32, how: u8, to: u32, d: &mut [u8]) -> Reply {
        let at = self.near(0xd900) + 0x50 * ch;
        let (go, state) = (at + 0x54, at + 0x58);
        // Occupato, e chi lo sta usando: noi, il firmware della scheda.
        let (busy, who) = if self.new { (0x0701_0000, 0x0070_0000) } else { (0x0301_0000, 0x0030_0000) };
        if !self.until(1000, |r| r.r32(go) & busy == 0) {
            return Reply::No;
        }
        self.set(go, who, 1 << 20);
        let r = if self.until(1000, |r| r.r32(go) & busy & !(1 << 16) == 1 << 24) && self.io.r32(state) >> 28 & 1 == 1 {
            self.ask(at, how, to, d)
        } else {
            Reply::No
        };
        self.set(go, who | 1 << 16, 0);
        r
    }

    fn ask(&mut self, at: u32, how: u8, to: u32, d: &mut [u8]) -> Reply {
        let (go, state, read) = (at + 0x54, at + 0x58, how & 1 == 1);
        if self.new {
            self.set(at + 0x68, 1 << 16, 0); // la scheda non ci parli da sola nel frattempo
        }
        if !read {
            for (i, w) in (0..).zip(d.chunks(4)) {
                self.io.w32(at + 0x30 + 4 * i, w.iter().rev().fold(0, |v, b| v << 8 | *b as u32));
            }
        }
        let len = if d.is_empty() { 0x100 } else { d.len() as u32 - 1 };
        let v = self.io.r32(go) & !0x1_f1ff | (how as u32) << 12 | len;
        self.io.w32(at + 0x50, to);
        self.io.w32(go, 1 << 31 | v);
        self.io.w32(go, v);
        self.io.w32(go, 1 << 16 | v);
        let done = self.until(2000, |r| r.r32(go) >> 16 & 1 == 0);
        let s = self.io.r32(state);
        self.io.w32(state, s);
        // Che cosa ha risposto il monitor, se ha risposto.
        let r = match s >> 16 & 15 {
            _ if !done || s & 0xf00 != 0 => Reply::Later,
            0 if read => {
                let n = (s as usize & 31).min(d.len());
                for (i, b) in d[..n].iter_mut().enumerate() {
                    *b = (self.io.r32(at + 0x40 + (i as u32 & !3)) >> (8 * (i % 4))) as u8;
                }
                Reply::Got(n)
            }
            0 => Reply::Got(d.len()),
            2 | 8 => Reply::Later,
            _ => Reply::No,
        };
        if self.new {
            self.set(at + 0x68, 0, 1 << 16);
        }
        if let Reply::Later = r {
            self.pause(400);
        }
        r
    }

    /// Le misure dell'immagine: punti di una riga e righe in tutto, dove finisce e comincia il nero, punti al
    /// millisecondo.
    fn raster(&self, head: u32) -> ([u32; 2], [u32; 2], [u32; 2], u32) {
        let [total, end, start, hz] = self.map.raster.map(|at| self.io.r32(self.map.head.0 + self.map.head.1 * head + at));
        let two = |v: u32| [v & 0xffff, v >> 16];
        // Il bit più alto dice «meno un millesimo»: i 59,94 Hz delle TV.
        (two(total), two(end), two(start), (hz & !(1 << 31)) / 1000)
    }

    /// HDMI: oltre all'immagine, i pacchetti. Se li manda già, l'ha deciso il firmware e non si tocca niente.
    fn packets(&mut self, o: Out, full: bool) {
        let (ctl, at) = (self.map.hdmi + 0x800 * o.head, self.map.info + 0x400 * o.head);
        if self.io.r32(ctl) >> 30 & 1 == 1 {
            return;
        }
        // Quanto nero resta in fondo a ogni riga per il suono, tolto ciò che serve al resto.
        const KEY: u32 = 56;
        let (total, end, start, _) = self.raster(o.head);
        let black = (end[0] + total[0]).saturating_sub(start[0]);
        let room = (black.saturating_sub(KEY + 18) / 32).min(31);
        self.set(at + 0xc0, 1, 0);
        self.io.w32(at + 0xcc, 0x10);
        self.set(at + 0xc0, 0, 1);
        self.io.w32(at + 0x80, 0x8200_0000);
        self.set(ctl, 0x401f_007f, 1 << 30 | room << 16 | KEY);
        // Che immagine è: tre byte d'intestazione, poi sette per volta.
        let b = sound::picture(full);
        let w = |b: &[u8]| b.iter().rev().fold(0, |v, b| v << 8 | *b as u32);
        self.set(at, 1, 0);
        for (i, part) in [&b[..3], &b[3..7], &b[7..10], &b[10..14], &b[14..]].into_iter().enumerate() {
            self.io.w32(at + 8 + 4 * i as u32, w(part));
        }
        self.set(at, 0, 1);
    }

    /// DisplayPort: quanto posto c'è per il suono nel nero di ogni riga e di ogni immagine, e il via.
    fn fill(&mut self, o: Out) {
        let link = self.io.r32(0x61_c10c + 0x800 * o.id + 0x80 * o.pair);
        let speed = match self.io.r32(0x61_2300 + 0x800 * o.id) >> 18 & 31 {
            v if self.chip < 0x170 => v,
            v => [6, 10, 20, 30, 8, 9, 12, 16][v as usize & 7], // Ampere le numera
        } as i64 * 27_000;
        let lanes = (link >> 16 & 15).count_ones().max(1) as i64;
        let (total, end, start, khz) = self.raster(o.head);
        let sym = |n: i64| n * speed / khz.max(1) as i64;
        let row = sym(end[0] as i64 + total[0] as i64 - start[0] as i64 - 7) - 3 * (link >> 14 & 1) as i64 - 12 / lanes;
        let all = sym(start[1] as i64 - end[1] as i64 - 25) - (36 / lanes + 3) - 1;
        let at = self.map.dp + 0x800 * o.head;
        self.set(at + 8, 0xffff, row.clamp(0, 0xffff) as u32);
        self.set(at + 12, 0xff_ffff, all.clamp(0, 0xff_ffff) as u32);
        self.set(at, 0x8000_000d, 1 << 31 | 1);
        self.until(2000, |r| r.r32(at) >> 31 == 0);
    }

    /// Dice alla scheda audio che il monitor c'è, e che cosa accetta.
    fn tell(&mut self, o: Out, eld: &[u8]) {
        let at = 0x10_ec00 + 0x30 * o.id + 4 * o.head;
        self.set(self.map.entry + 0x800 * o.head, 0x70, o.head << 4);
        self.set(at + 0x10, 1 << 31 | 1, 1 << 31 | 1);
        for i in 0..TABLE {
            self.io.w32(at, i << 8 | eld.get(i as usize).copied().unwrap_or(0) as u32);
        }
        self.set(at + 0x10, 1 << 31 | 2, 1 << 31 | 2);
    }
}

/// I due fili di un cavo HDMI: i bit 0 e 1 li lasciano, il 4 e il 5 dicono come stanno.
struct Line<'a, 'b, H, R> {
    hw: &'a mut Hw<'b, H, R>,
    at: u32,
}

impl<H: Host, R: Regs> Wires for Line<'_, '_, H, R> {
    fn set(&mut self, clock: bool, data: bool) {
        self.hw.set(self.at, 3, clock as u32 | (data as u32) << 1);
    }
    fn get(&mut self) -> (bool, bool) {
        let v = self.hw.io.r32(self.at);
        (v >> 4 & 1 == 1, v >> 5 & 1 == 1)
    }
    fn pause(&mut self, us: u64) {
        self.hw.pause(us);
    }
}
