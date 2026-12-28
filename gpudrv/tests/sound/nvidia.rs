//! Una scheda NVIDIA finta, da Kepler ad Ampere, nella parte che riguarda i monitor. Un registro che non conosce è un
//! errore.
use core::fmt::Arguments;

use haiku_gpudrv::nvidia::{sound, Regs};

use super::*;

/// Un'uscita accesa: numero, immagine, protocollo, presa e coppia di fili.
#[derive(Clone, Copy)]
struct Lit {
    id: u32,
    head: u32,
    proto: u32,
    port: u32,
    pair: u32,
}

struct Card {
    clock: Clock,
    boot: u32,
    lit: Vec<Lit>,
    /// Canale di servizio (due fili, canale DisplayPort) e monitor di ogni presa.
    monitors: Vec<(u32, u32, Monitor)>,
    rom: Vec<u8>,
    regs: HashMap<u32, u32>,
    /// La tabella che la scheda audio legge di ogni uscita e immagine.
    tables: HashMap<u32, [u8; 0x60]>,
    log: RefCell<Vec<String>>,
}

impl Card {
    fn new(&self) -> bool {
        self.boot >> 20 >= 0x120
    }
    fn get(&self, at: u32) -> u32 {
        *self.regs.get(&at).unwrap_or(&0)
    }
    /// Il registro di un canale di servizio, com'è sulle schede nuove.
    fn near(&self, at: u32) -> u32 {
        if self.new() { at } else { at.wrapping_sub(0xb90) }
    }
    fn dp(&self, id: u32) -> bool {
        self.lit.iter().any(|o| o.id == id && o.proto >= 8)
    }
    /// Come si chiamava prima di Volta un registro dei monitor; coi nomi di allora le schede nuove non rispondono.
    fn old(&self, at: u32) -> u32 {
        if self.boot >> 20 < 0x140 {
            return at;
        }
        let pick = |base: u32, step: u32, names: &[(u32, u32)], to: u32, wide: u32| {
            let (n, k) = ((at - base) / step, (at - base) % step);
            to + wide * n + names.iter().find(|x| x.0 == k).unwrap_or_else(|| panic!("registro {at:#x}")).1
        };
        match at {
            0x61_0060 => 0x61_2004,
            0x68_8300..=0x68_83ff => at - 0x68_8300 + 0x64_0200,
            0x68_a000..=0x68_afff => pick(0x68_a000, 0x400, &[(0x64, 0x14), (0x6c, 0x1c), (0x70, 0x20), (0x0c, 0x50)], 0x64_0400, 0x300),
            0x61_6000..=0x61_7fff => pick(0x61_6000, 0x800, &[(0x528, 0x548), (0x560, 0x618), (0x568, 0x620), (0x56c, 0x624), (0x5c0, 0x798)], 0x61_6000, 0x800),
            0x6f_0000..=0x6f_0fff => at - 0x6_0000,
            0x11_8fb0 if self.boot >> 20 == 0x140 => 0x10_ebb0,
            0x61_2004 | 0x64_0000..=0x69_ffff | 0x10_ebb0 => panic!("registro {at:#x} di una scheda vecchia"),
            _ => at,
        }
    }
    /// La presa di quel canale parla la lingua giusta.
    fn pad(&self, ch: u32, dp: bool) {
        let at = |a| self.get(if self.new() { a } else { a + 0xb90 } + 0x50 * ch);
        assert_eq!((at(0xd970) & 0xc003, at(0xd97c) & 1), (if dp { 2 } else { 0xc001 }, 0), "presa {ch}");
    }
    fn aux(&mut self, ch: u32, at: u32, v: u32) {
        let base = at - 0x54;
        let state = base + 0x58;
        let hold = if v & 1 << 20 != 0 { 1 << 24 } else { 0 };
        if v >> 16 & 1 == 1 {
            self.pad(ch, true);
            assert!(hold != 0 && self.get(at) >> 31 == 0, "canale non preso");
            if self.new() {
                assert_eq!(self.get(base + 0x68) >> 16 & 1, 0, "la scheda parla da sola");
            }
            let (how, to) = ((v >> 12 & 15) as u8, self.get(base + 0x50));
            let n = if v >> 8 & 1 == 1 { 0 } else { (v & 255) as usize + 1 };
            assert!(n <= 16);
            let give: Vec<u8> = (0..n).map(|i| (self.get(base + 0x30 + (i as u32 & !3)) >> (8 * (i % 4))) as u8).collect();
            let m = self.monitors.iter_mut().find(|m| m.1 == ch).unwrap();
            let (r, b) = m.2.aux(how, to, &give, n);
            for i in 0..4 {
                let w = b.iter().skip(4 * i).take(4).rev().fold(0, |v, b| v << 8 | *b as u32);
                self.regs.insert(base + 0x40 + 4 * i as u32, w);
            }
            self.regs.insert(state, 1 << 28 | (r as u32) << 16 | b.len() as u32);
        }
        self.regs.insert(at, v & !(1 << 16 | 7 << 24) | hold);
    }
}

#[derive(Clone)]
struct Io(Rc<RefCell<Card>>);

impl Regs for Io {
    fn r32(&self, at: u32) -> u32 {
        let mut c = self.0.borrow_mut();
        c.clock.tick(3);
        let at = c.old(at);
        let near = c.near(at);
        match at {
            0 => c.boot,
            0x2_1c04 if (0x110..0x170).contains(&(c.boot >> 20)) => c.get(at),
            0x61_2004 => 0x0f00,
            0x64_0200..=0x64_02e0 => c.lit.iter().find(|o| 0x64_0200 + 0x20 * o.id == at).map_or(0, |o| o.proto << 8 | 1 << o.head),
            0x61_2308..=0x61_26f8 if c.new() && at & 0x7f == 8 => {
                let m = (at - 0x61_2308) / 0x80;
                c.lit.iter().find(|o| 2 * o.port + o.pair == m).map_or(0, |o| o.id + 1)
            }
            0x30_0000..=0x3f_ffff => {
                assert_eq!(c.get(0x8_8050) & 1, 0, "ROM coperta");
                let i = (at - 0x30_0000) as usize;
                c.rom.get(i..i + 4).map_or(!0, |b| u32::from_le_bytes(b.try_into().unwrap()))
            }
            // Le misure di un 1920x1080 a 60 Hz.
            0x64_0400..=0x64_0fff => match (at - 0x64_0400) % 0x300 {
                0x14 => 1125 << 16 | 2200,
                0x1c => 41 << 16 | 192,
                0x20 => 1121 << 16 | 2112,
                0x50 => 1 << 31 | 148_500_000, // di una TV a 59,94 Hz
                _ => panic!("lettura {at:#x}"),
            },
            0x8_a15c if c.new() => if c.boot >> 20 < 0x160 { 0 } else { 0b1011 },
            0x10_1034 if c.new() && c.boot >> 20 < 0x130 => 0b1011,
            0x10_ebb0 if (0x130..=0x140).contains(&(c.boot >> 20)) => 0b1011 << 8,
            0xd014..=0xd0f4 if at % 0x20 == 0x14 => {
                let v = c.get(at) & 7;
                let ch = (at - 0xd014) / 0x20;
                let (clock, data) = c.monitors.iter_mut().find(|m| m.0 == ch).map_or((v & 1 != 0, v & 2 != 0), |m| m.2.look());
                v | (clock as u32) << 4 | (data as u32) << 5
            }
            _ if (0xd930..0xd980 + 0x50 * 8).contains(&near) => match (near - 0xd900) % 0x50 {
                // Stato: c'è un monitor.
                0x58 | 8 if c.get(at) == 0 && c.monitors.iter().any(|m| m.1 == (near - 0xd958) / 0x50) => 1 << 28,
                _ => c.get(at),
            },
            0x8_8050 | 0x61_6000..=0x61_7fff | 0x69_0000..=0x69_0fff | 0x10_ec00..=0x10_eccf | 0x61_c10c..=0x61_dfff | 0x61_2300..=0x61_3b00 => c.get(at),
            _ => panic!("lettura {at:#x}"),
        }
    }

    fn w32(&mut self, at: u32, v: u32) {
        let mut c = self.0.borrow_mut();
        let now = c.clock.tick(3);
        let at = c.old(at);
        let near = c.near(at);
        match at {
            0x8_8050 => {}
            0xd014..=0xd0f4 if at % 0x20 == 0x14 => {
                assert_eq!(v & 4, 4);
                let ch = (at - 0xd014) / 0x20;
                let pad = c.monitors.iter().find(|m| m.0 == ch).map(|m| m.1);
                if let Some(pad) = pad.filter(|p| *p < 8) {
                    c.pad(pad, false);
                }
                if let Some(m) = c.monitors.iter_mut().find(|m| m.0 == ch) {
                    m.2.wires(v & 1 != 0, v & 2 != 0, now);
                }
            }
            _ if (0xd930..0xd980 + 0x50 * 8).contains(&near) => {
                let ch = (near - 0xd930) / 0x50;
                if (near - 0xd930) % 0x50 == 0x24 {
                    return c.aux(ch, at, v);
                }
                if (near - 0xd930) % 0x50 == 0x28 {
                    return; // stato letto
                }
            }
            0x10_ec00..=0x10_eccf if (at - 0x10_ec00) % 0x30 < 0x10 => {
                let k = at - 0x10_ec00;
                assert!(v >> 8 < 0x60 && c.get(at + 0x10) & 1 == 1, "tabella scritta a monitor assente");
                c.tables.entry(k).or_insert([0xee; 0x60])[(v >> 8) as usize] = v as u8;
            }
            0x10_ec00..=0x10_eccf => {
                assert_eq!(v >> 31, 1);
                if v & 2 != 0 {
                    assert!(c.tables[&(at - 0x10_ec10)].iter().all(|b| *b != 0xee), "tabella a metà");
                }
            }
            0x61_6000..=0x61_7fff => match (at - 0x61_6000) % 0x800 {
                0x548 | 0x620 | 0x624 | 0x798 => {}
                0x618 => {
                    c.regs.insert(at, v & !(1 << 31)); // preso subito
                    return;
                }
                _ => panic!("scrittura {at:#x}"),
            },
            0x69_0000..=0x69_0fff => assert!([0, 8, 0xc, 0x10, 0x14, 0x18, 0x80, 0xc0, 0xcc].contains(&(at & 0x3ff))),
            _ => panic!("scrittura {at:#x}"),
        }
        c.regs.insert(at, v);
    }

    fn reach(&mut self, _: u64) -> bool {
        panic!("la memoria non serve")
    }
    fn peek(&self, _: u32) -> u32 {
        panic!("la memoria non serve")
    }
    fn poke(&mut self, _: u32, _: u32) {
        panic!("la memoria non serve")
    }
    fn note(&self, line: Arguments) {
        self.0.borrow().log.borrow_mut().push(line.to_string());
    }
}

/// Una ROM con la tabella delle uscite: per ognuna presa, coppie di fili, canale; HDMI e DisplayPort su ogni presa.
/// Da Turing ha un'intestazione davanti, da Ampere un'altra.
fn rom(chip: u32, ports: &[(u32, u32, u32, u32)]) -> Vec<u8> {
    let new = chip >= 0x120;
    let mut b = vec![0u8; 0x1000];
    let put = |b: &mut Vec<u8>, at: usize, v: u32, n: usize| b[at..at + n].copy_from_slice(&v.to_le_bytes()[..n]);
    put(&mut b, 0, 0xaa55, 2);
    put(&mut b, 0x18, 0x40, 2);
    b[0x40..0x44].copy_from_slice(b"PCIR");
    put(&mut b, 0x4a, 0x18, 2);
    put(&mut b, 0x50, 8, 2);
    put(&mut b, 0x55, 0x80, 1);
    let (dcb, ccb) = (0x200, 0x400);
    put(&mut b, 0x36, dcb as u32, 2);
    b[dcb..dcb + 4].copy_from_slice(&[if new { 0x41 } else { 0x40 }, 27, 16, 8]);
    put(&mut b, dcb + 4, ccb as u32, 2);
    put(&mut b, dcb + 6, 0x4edc_bdcb, 4);
    b[ccb..ccb + 4].copy_from_slice(&[if new { 0x41 } else { 0x40 }, 5, 16, 4]);
    // Una voce per un chip esterno, e una fine.
    let mut e = dcb + 27;
    let mut entry = |b: &mut Vec<u8>, a: u32, c: u32| {
        put(b, e, a, 4);
        put(b, e + 4, c, 4);
        e += 8;
    };
    entry(&mut b, 2 | 0xf << 24 | 1 << 20, 3 << 4);
    for (i, &(port, link, ddc, aux)) in ports.iter().enumerate() {
        // Sulle schede vecchie i due fili e il canale DisplayPort hanno ognuno la sua voce.
        let i = 2 * i as u32;
        entry(&mut b, 6 | (i + !new as u32) << 4 | 1 << (24 + port), link << 4);
        entry(&mut b, 2 | i << 4 | 1 << (24 + port), link << 4);
        let at = ccb + 5 + 4 * i as usize;
        if new {
            put(&mut b, at, ddc | aux << 5, 4);
        } else {
            put(&mut b, at, 5 << 24 | ddc | 1 << 8 | aux << 9, 4);
            put(&mut b, at + 4, 6 << 24 | aux | 1 << 8, 4);
        }
    }
    entry(&mut b, 0xe, 0);
    let words: &[(usize, u32)] = match chip {
        0x160..=0x16f => &[(0, 0x4947_564e), (4, 1 << 31 | 0x54 << 16 | 2 << 8), (0x58, 0x2400)],
        0x170.. => &[(0, 0x4947_564e), (4, 1 << 31 | 0x54 << 16 | 3 << 8), (8, 0xabf0_0500), (0x58, 0x3000), (0x500, 0x1000), (0x2000, 0x4452_4652), (0x2008, 0x2400)],
        _ => return b,
    };
    let mut all = vec![0; 0x2400];
    words.iter().for_each(|&(at, v)| put(&mut all, at, v, 4));
    all.extend(b);
    all
}

type Run = (usize, Rc<RefCell<Card>>, HashMap<u32, u32>);

/// Accende una scheda coi monitor dati: uscita e tabella.
fn run(boot: u32, lit: &[(Lit, Vec<u8>)]) -> Run {
    with(boot, lit, &[])
}

/// Lo stesso, con qualche registro già scritto.
fn with(boot: u32, lit: &[(Lit, Vec<u8>)], more: &[(u32, u32)]) -> Run {
    let new = boot >> 20 >= 0x120;
    let fast = if boot >> 20 < 0x170 { 0xa } else { 1 };
    let mut ports: Vec<(u32, u32, u32, u32)> = lit.iter().enumerate().map(|(i, (o, _))| (o.port, 1 << o.pair, 7 - i as u32, i as u32 + 1)).collect();
    ports.push((3, 3, 2, 6));
    let mut regs = HashMap::new();
    for (i, (o, _)) in lit.iter().enumerate() {
        // Le prese stanno come le ha lasciate il firmware: spente.
        let base = if new { 0xd900 } else { 0xe490 } + 0x50 * (i as u32 + 1);
        regs.extend([(base + 0x70, 0x100), (base + 0x7c, 1)]);
        if o.proto >= 8 {
            regs.extend([(0x61_c10c + 0x800 * o.id + 0x80 * o.pair, 0xf << 16 | 1 << 14), (0x61_2300 + 0x800 * o.id, fast << 18)]);
        }
    }
    regs.insert(0x8_8050, 1);
    let mut rom = rom(boot >> 20, &ports);
    for &(at, v) in more {
        match at {
            0x30_0000..=0x3f_ffff => rom[(at - 0x30_0000) as usize..][..4].copy_from_slice(&v.to_le_bytes()),
            _ => drop(regs.insert(at, v)),
        }
    }
    let clock = Clock::default();
    clock.tick(1000);
    let c = Rc::new(RefCell::new(Card {
        clock: clock.clone(),
        boot,
        lit: lit.iter().map(|l| l.0).collect(),
        monitors: lit.iter().enumerate().map(|(i, l)| (7 - i as u32, i as u32 + 1, Monitor { lazy: 3, later: 2, ..Monitor::new(l.1.clone()) })).collect(),
        rom,
        regs: regs.clone(),
        tables: HashMap::new(),
        log: RefCell::default(),
    }));
    let n = sound(&clock, &mut Io(c.clone()));
    (n, c, regs)
}

const GP106: u32 = 0x1360_00a1;
const GM204: u32 = 0x1240_00a1;
const GK106: u32 = 0x0e60_00a1;
const GV100: u32 = 0x1400_00a1;
const TU116: u32 = 0x1680_00a1;
const GA104: u32 = 0x1740_00a1;

fn eld(c: &Rc<RefCell<Card>>, o: Lit) -> Option<Eld> {
    let c = c.borrow();
    let at = 0x30 * o.id + 4 * o.head;
    (c.get(0x10_ec10 + at) & 3 == 3).then(|| Eld::parse(&c.tables[&at]).unwrap())
}

/// Un monitor per volta, su ogni generazione e con ogni cavo: la scheda audio lo riconosce, e tutto il resto è com'era.
#[test]
fn ogni_scheda_e_ogni_cavo() {
    for boot in [GP106, GM204, GK106, GV100, TU116, GA104] {
        for proto in [1, 2, 8, 9] {
            for before in [0, 2] {
                let pair = (proto & 1 == 0) as u32 ^ (proto >= 8) as u32;
                // Prima di Maxwell 2 la presa è quella dell'uscita.
                let o = Lit { id: 1, head: 2, proto, port: if boot == GK106 { 1 } else { 2 }, pair };
                let e = edid("LG ULTRAWIDE", &[AUDIO8, SPEAKERS71, HDMI], before, true);
                let (n, c, old) = run(boot, &[(o, e.clone())]);
                assert_eq!(n, 1, "{boot:x} {proto} {:?}", c.borrow().log);
                let want = plain(&e, proto >= 8).unwrap().eld.unwrap();
                assert_eq!(eld(&c, o), Eld::parse(&want));
                let c = c.borrow();
                assert_eq!(c.get(0x61_6548 + 0x1000), 2 << 4);
                if c.dp(1) {
                    // 280 + 88 punti di nero meno 7, a 270 MB/s su 148,5 MHz; 1080 righe... com'è scritto nel manuale.
                    let (row, all) = ((192 + 2200 - 2112 - 7) * 270_000 / 148_500 - 3 - 3, (1121 - 41 - 25) * 270_000 / 148_500 - 12 - 1);
                    assert_eq!((c.get(0x61_7620), c.get(0x61_7624), c.get(0x61_7618) & 1), (row, all, 1));
                    assert_eq!(c.get(0x61_7798), 0);
                } else {
                    assert_eq!(c.get(0x61_7798), 1 << 30 | 6 << 16 | 56);
                    // L'avviso dell'immagine: intero, con la somma a zero.
                    let r = |at: u32| c.get(0x69_0800 + at).to_le_bytes();
                    let b: Vec<u8> = [&r(8)[..3], &r(0xc), &r(0x10)[..3], &r(0x14), &r(0x18)[..3]].concat();
                    assert_eq!((&b[..3], b.iter().fold(0u8, |s, v| s.wrapping_add(*v)), c.get(0x69_0800) & 1), (&[0x82, 2, 13][..], 0, 1));
                }
                // ROM, prese e fili come prima.
                for (at, v) in &old {
                    assert_eq!(c.get(*at) & !(1 << 31), *v, "{at:#x}");
                }
                assert!(c.monitors.iter().all(|m| m.2.clock && m.2.data));
            }
        }
    }
}

#[test]
fn due_monitor_e_uno_muto() {
    let a = Lit { id: 0, head: 0, proto: 8, port: 1, pair: 0 };
    let b = Lit { id: 3, head: 1, proto: 1, port: 0, pair: 1 };
    let (n, c, _) = run(GP106, &[(a, edid("Dell", &[AUDIO2], 0, true)), (b, edid("Sony", &[AUDIO8, HDMI], 0, true))]);
    assert_eq!((n, eld(&c, a).unwrap().name, eld(&c, b).unwrap().name), (2, "Dell".into(), "Sony".into()));
    // Un DVI, uno senza suono, un'uscita senza la parte audio (la 2).
    let c2 = Lit { id: 2, head: 1, proto: 1, port: 0, pair: 0 };
    for boot in [GP106, GM204, GV100, TU116, GA104] {
        for (o, e) in [(b, edid("DVI", &[AUDIO2], 0, true)), (b, edid("Muto", &[], 0, false)), (c2, edid("Sony", &[AUDIO8, HDMI], 0, true))] {
            let (n, c, _) = run(boot, &[(o, e)]);
            assert_eq!((n, eld(&c, o), c.borrow().get(0x61_6f98)), (0, None, 0));
        }
    }
}

/// Le velocità di un DisplayPort: fino a Turing è scritta quella, da Ampere un numero d'ordine.
#[test]
fn quanto_va_veloce_un_displayport() {
    let speeds = [(0, 6), (1, 10), (2, 20), (3, 30), (4, 8), (5, 9), (6, 12), (7, 16)];
    for (boot, code, speed) in speeds.iter().map(|x| (GA104, x.0, x.1)).chain([6, 10, 20, 30].map(|v| (TU116, v, v))) {
        let o = Lit { id: 0, head: 3, proto: 8, port: 1, pair: 0 };
        let (n, c, _) = with(boot, &[(o, edid("Dell", &[AUDIO2], 0, true))], &[(0x61_2300, code << 18)]);
        assert_eq!((n, c.borrow().get(0x61_7e20)), (1, 273 * speed * 27_000 / 148_500 - 3 - 3), "{code}");
    }
}

/// Le schede di altre generazioni non si toccano, e nemmeno quelle coi monitor spenti in fabbrica.
#[test]
fn le_altre_schede() {
    let o = Lit { id: 0, head: 0, proto: 8, port: 1, pair: 0 };
    assert_eq!(with(TU116, &[(o, edid("Dell", &[AUDIO2], 0, true))], &[(0x2_1c04, 1)]).0, 0);
    for boot in [0x0c80_00a1, 0x0ea0_00a1, 0x15b0_00a1, 0x1700_00a1, 0x1920_00a1, !0] {
        assert_eq!(run(boot, &[(o, edid("Dell", &[AUDIO2], 0, true))]).0, 0, "{boot:x}");
    }
}

/// Una ROM che manda fuori dalla sua finestra, o dove non c'è l'indice: si dice, e non si tocca altro.
#[test]
fn una_rom_guasta() {
    let o = Lit { id: 0, head: 0, proto: 8, port: 1, pair: 0 };
    for (boot, at, v) in [(GA104, 0x500, 0xfff0_0000), (GA104, 0x500, 0x1001), (GA104, 0x2000, 0), (GA104, 4, 4 << 8), (GA104, 0x2008, 0xfff0_0000), (TU116, 0x58, 0xfff0_0000)] {
        let (n, c, _) = with(boot, &[(o, edid("Dell", &[AUDIO2], 0, true))], &[(0x30_0000 + at, v)]);
        let c = c.borrow();
        assert_eq!((n, &c.log.borrow()[..], c.get(0x8_8050)), (0, &["suono dei monitor: la ROM non si legge".to_string()][..], 1));
    }
}
