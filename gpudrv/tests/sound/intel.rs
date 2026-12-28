//! Una scheda Intel finta, da Ivy Bridge ad Alder Lake, nella parte che riguarda i monitor. Un registro che non conosce,
//! o letto a corrente spenta, è un errore.
use core::fmt::Arguments;

use haiku_gpudrv::intel::{sound, Card as Pci, Regs};

use super::*;

const ON: u32 = 1 << 31;

/// Un computer: nome nel catalogo, numero della scheda e del chipset, generazione, e su quali fili sta ogni porta HDMI.
struct Pc {
    name: &'static str,
    device: u16,
    pch: u16,
    ver: u32,
    pins: &'static [(u32, u32)],
}

const fn pc(name: &'static str, device: u16, pch: u16, ver: u32, pins: &'static [(u32, u32)]) -> Pc {
    Pc { name, device, pch, ver, pins }
}

const OLD: &[(u32, u32)] = &[(1, 4), (2, 3), (3, 5)];
const PCS: [Pc; 13] = [
    pc("Ivy Bridge GT2", 0x166, 0x1e55, 0, OLD),
    pc("Haswell GT3", 0xa2e, 0x9c43, 7, OLD),
    pc("Haswell GT2", 0x412, 0x8c44, 7, OLD),
    pc("Broadwell GT2", 0x1616, 0x9cc3, 8, OLD),
    pc("Skylake GT2", 0x1912, 0xa143, 9, OLD),
    pc("Coffee Lake GT2", 0x3e92, 0xa305, 9, &[(1, 1), (2, 2), (3, 4)]),
    // Un Comet Lake su una scheda madre della serie 500.
    pc("Comet Lake GT2", 0x9bc5, 0x4385, 9, &[(1, 2), (2, 9), (3, 10)]),
    pc("Gemini Lake", 0x3185, 0x31e8, 9, &[(1, 1), (2, 2)]),
    pc("Ice Lake", 0x8a52, 0x3482, 11, &[(1, 2), (2, 9), (3, 10)]),
    pc("Tiger Lake GT2", 0x9a49, 0xa082, 12, &[(1, 2), (2, 3), (3, 9), (6, 12)]),
    pc("Rocket Lake", 0x4c8a, 0x4385, 12, &[(0, 1), (1, 2), (3, 9), (4, 10)]),
    pc("Alder Lake", 0x4680, 0x7a84, 12, &[(0, 1), (3, 9), (4, 10)]),
    // Il costruttore ha scambiato i fili.
    pc("Kaby Lake GT2", 0x5912, 0xa2c5, 9, &[(1, 5), (2, 4)]),
];

#[derive(Clone, Copy)]
struct Lit {
    id: u32,
    port: u32,
    dp: bool,
}

struct Card {
    pc: &'static Pc,
    clock: Clock,
    /// Monitor, e il registro del canale di servizio.
    monitors: Vec<(u32, Monitor)>,
    regs: HashMap<u32, u32>,
    /// La tabella di ogni immagine, dov'è arrivata la scrittura, e quando è comparso il monitor.
    tables: HashMap<u32, ([u8; 84], usize)>,
    since: u64,
    log: RefCell<Vec<String>>,
}

impl Card {
    fn get(&self, at: u32) -> u32 {
        *self.regs.get(&at).unwrap_or(&0)
    }
    /// Dove stanno i registri del suono.
    fn base(&self) -> u32 {
        if self.pc.ver == 0 { 0xe_5000 } else { 0x6_5000 }
    }
    fn powered(&self) {
        let v = self.get(0x4_5404);
        let on = match self.pc.ver {
            0 => true,
            7..=9 => v >> 30 & 1 == 1,
            _ => v & (1 << 2 | 1 << 4) == 1 << 2 | 1 << 4,
        };
        assert!(on, "suono senza corrente");
    }
    fn aux(&mut self, at: u32, v: u32) -> u32 {
        let slow = match self.pc.pch >> 8 {
            0x9c => 12,
            _ => 63,
        };
        let want = match self.pc.ver {
            0 | 7 => 3 << 16 | slow,
            8 => 1 << 26 | 3 << 16 | slow,
            _ => 3 << 26 | 17 << 5 | 31,
        };
        assert_eq!(v & !(31 << 20), ON | 1 << 30 | 1 << 28 | 1 << 25 | want);
        if self.pc.ver > 9 {
            assert_eq!(self.get(0x4_5444) >> (2 * ((at - 0x6_4010) / 0x100)) & 1, 1, "canale senza corrente");
        }
        let m: Vec<u8> = (1..6).flat_map(|i| self.get(at + 4 * i).to_be_bytes()).take(v as usize >> 20 & 31).collect();
        let Some(i) = self.monitors.iter().position(|m| m.0 == at) else { return 1 << 30 | 1 << 28 };
        let (how, to) = (m[0] >> 4, (m[0] as u32 & 15) << 16 | (m[1] as u32) << 8 | m[2] as u32);
        let n = m.get(3).map_or(0, |n| *n as usize + 1);
        assert_eq!(m.len(), if n == 0 { 3 } else if how & 1 == 1 { 4 } else { 4 + n });
        let (r, b) = self.monitors[i].1.aux(how, to, m.get(4..).unwrap_or(&[]), n);
        let mut back = vec![r << 4];
        back.extend(b);
        let len = back.len() as u32;
        back.resize(20, 0xaa);
        for (i, w) in (1..).zip(back.chunks(4)) {
            self.regs.insert(at + 4 * i, u32::from_be_bytes(w.try_into().unwrap()));
        }
        1 << 30 | len << 20
    }
    /// Le immagini con una tabella che la scheda audio può leggere.
    fn eld(&self, o: Lit) -> Option<Eld> {
        let who = if self.pc.ver == 0 { o.port - 1 } else { o.id };
        (self.get(self.base() + 0xc0) >> (4 * who) & 1 == 1).then(|| Eld::parse(&self.tables[&o.id].0).unwrap())
    }
}

#[derive(Clone)]
struct Io(Rc<RefCell<Card>>);

fn channel(at: u32) -> Option<u32> {
    [0x6_4010, 0xe_4010].into_iter().find(|b| (*b..b + 0x900).contains(&at) && (at - b) & 0xff < 24).map(|_| at & !0xff | 0x10)
}

impl Regs for Io {
    fn r32(&self, at: u32) -> u32 {
        let mut c = self.0.borrow_mut();
        c.clock.tick(3);
        let ver = c.pc.ver;
        match at {
            0xc_5010..=0xc_5048 => {
                let v = c.get(at);
                let line = |s: u32| v >> (s + 1) & 1 == 0;
                let (clock, data) = c.monitors.iter_mut().find(|m| m.0 == at).map_or((line(0), line(8)), |m| m.1.look());
                v | (clock as u32) << 4 | (data as u32) << 12
            }
            0x4_5404 | 0x6_0400 | 0x6_1400 | 0x6_2400 if ver > 0 => c.get(at),
            0x6_3400 if ver == 12 => c.get(at),
            0x4_5444 if ver > 9 => c.get(at),
            0x4_8414 if ver > 9 || c.pc.name == "Gemini Lake" => c.get(at),
            0x13_0040 | 0x4_2014 if (7..9).contains(&ver) => c.get(at),
            0xc_6204 if ver < 9 => c.get(at),
            0xe_1140 | 0xe_1150 | 0xe_1160 | 0xe_0300 | 0xe_1300 | 0xe_2300 | 0xe_4100 | 0xe_4200 | 0xe_4300 if ver == 0 => c.get(at),
            _ if channel(at).is_some_and(|a| (a < 0xe_0000) == (ver > 8)) => c.get(at),
            _ if (c.base()..c.base() + 0x1000).contains(&at) => {
                c.powered();
                match at - c.base() {
                    0xc0 | 0x000 | 0x100 | 0x200 | 0x300 | 0x0b4 | 0x1b4 | 0x2b4 | 0x3b4 => {}
                    0x028 | 0x128 | 0x228 | 0x328 if ver > 0 => {}
                    0xf10 if ver > 8 => {}
                    0xef0 if ver > 9 => {}
                    0x900 if ver == 12 => {}
                    _ => panic!("lettura {at:#x}"),
                }
                c.get(at)
            }
            _ => panic!("lettura {at:#x}"),
        }
    }

    fn w32(&mut self, at: u32, mut v: u32) {
        self.r32_known(at);
        let mut c = self.0.borrow_mut();
        let now = c.clock.tick(3);
        let ver = c.pc.ver;
        match at {
            0xc_5010..=0xc_5048 => {
                assert_eq!((v & 1 << 5, v & 1 << 13), (1 << 5, 0), "bit del firmware");
                // Lasciato, o tirato giù: ognuna con le sue maschere.
                let line = |v: u32| match v & 31 {
                    1 => true,
                    7 => false,
                    _ => panic!("fili {v:#x}"),
                };
                let (clock, data) = (line(v), line(v >> 8));
                assert_eq!((c.get(0xc_5100), c.get(0xc_5110)), (0, 0), "li muove anche la scheda");
                if let Some(m) = c.monitors.iter_mut().find(|m| m.0 == at) {
                    m.1.wires(clock, data, now);
                }
            }
            // La corrente arriva subito dopo la richiesta.
            0x4_5404 | 0x4_5444 => v |= v >> 1 & 0x5555_5555,
            _ if channel(at) == Some(at) => {
                if v & ON != 0 {
                    v = c.aux(at, v);
                } else {
                    v &= !(1 << 30 | 1 << 28 | 1 << 25);
                }
            }
            0x6_0400 | 0x6_1400 | 0x6_2400 | 0x6_3400 | 0x13_0040 | 0x4_2014 | 0xc_6204 | 0xe_0300 | 0xe_1300 | 0xe_2300 => panic!("scrittura {at:#x}"),
            _ if at == c.base() + 0xc0 => {
                let new = v & !c.get(at);
                if v & 0x4444 & new != 0 {
                    c.since = now;
                }
                if new & 0x1111 != 0 {
                    assert!(ver == 0 || now - c.since > 166_000, "tabella prima del fotogramma");
                    assert!(c.tables.values().any(|t| t.1 > 0));
                }
            }
            _ if (c.base()..c.base() + 0x400).contains(&at) => {
                let id = (at - c.base()) >> 8;
                match at & 0xff {
                    0x50 => {
                        let t = c.tables.entry(id).or_insert(([0xee; 84], 99));
                        t.0[t.1..][..4].copy_from_slice(&v.to_le_bytes());
                        t.1 += 4;
                        return;
                    }
                    0xb4 if v >> 5 & 31 == 0 => c.tables.entry(id).or_insert(([0xee; 84], 0)).1 = 0,
                    _ => {}
                }
            }
            _ => {}
        }
        c.regs.insert(at, v);
    }

    fn note(&self, line: Arguments) {
        self.0.borrow().log.borrow_mut().push(line.to_string());
    }
}

impl Io {
    /// Si scrive solo dove si può leggere, più pochi altri.
    fn r32_known(&self, at: u32) {
        let extra = [0xc_5100, 0xc_5110].contains(&at) || (at & 0xff == 0x50 && (at & !0x3ff) == self.0.borrow().base());
        if !extra {
            self.r32(at);
        }
    }
}

type Seen = (usize, Option<[u16; 2]>, Rc<RefCell<Card>>, HashMap<u32, u32>);

/// Accende una scheda coi monitor dati, ognuno con la sua tabella.
fn run(pc: &'static Pc, lit: &[(Lit, Vec<u8>)], more: &[(u32, u32)]) -> Seen {
    // I canali sono come li ha lasciati il firmware; l'orologio del chipset dice la sua velocità.
    let mut regs: HashMap<u32, u32> = (0..15).map(|n| (0xc_5010 + 4 * n, 1 << 5)).collect();
    regs.extend([(0xc_6204, if pc.pch >> 8 == 0x9c { 24 } else { 125 }), (0xc_5100, 5)]);
    let mut monitors = vec![];
    for (o, e) in lit {
        let (id, port) = (o.id, o.port);
        regs.extend(match pc.ver {
            0 if o.dp => [(0xe_0300 + 0x1000 * id, ON | (port - 1) << 29), (0xe_4000 + 0x100 * port, ON)],
            0 => [(0xe_1130 + 0x10 * port, ON | id << 29 | 2 << 10 | 1 << 9 | 1 << 2), (0xe_0300 + 0x1000 * id, 3 << 29)],
            12 => [(0x6_0400 + 0x1000 * id, ON | (port + 1) << 27 | (o.dp as u32) << 25), (0x4_5444, 1 << 6)],
            _ => [(0x6_0400 + 0x1000 * id, ON | port << 28 | (o.dp as u32) << 25), (0x4_5404, 0)],
        });
        let at = match o.dp {
            true => 0x100 * port + if pc.ver < 9 { 0xe_4010 } else { 0x6_4010 },
            false => 0xc_5010 + 4 * pc.pins.iter().find(|p| p.0 == port).unwrap().1,
        };
        monitors.push((at, Monitor { lazy: 3, later: 2, ..Monitor::new(e.clone()) }));
    }
    regs.extend(more.iter().copied());
    let clock = Clock::default();
    clock.tick(1000);
    let c = Rc::new(RefCell::new(Card { pc, clock: clock.clone(), monitors, regs: regs.clone(), tables: HashMap::new(), since: 0, log: RefCell::default() }));
    let card = Pci { name: pc.name, device: pc.device, gmch: 0, bar: 0, screen: None };
    let (n, pace) = sound(clock, Io(c.clone()), card, pc.pch);
    (n, pace, c, regs)
}

/// Ogni computer, ogni porta, coi due cavi: la scheda audio riconosce il monitor, e il resto è com'era.
#[test]
fn ogni_scheda_e_ogni_cavo() {
    for pc in &PCS {
        for &(port, _) in pc.pins {
            for dp in [false, true] {
                let o = Lit { id: 1, port, dp };
                let e = edid("LG ULTRAWIDE", &[AUDIO8, SPEAKERS71, HDMI], port as usize % 3, true);
                let (n, pace, c, old) = run(pc, &[(o, e.clone())], &[]);
                let c = c.borrow();
                assert_eq!(n, 1, "{} {port} {dp} {:?}", pc.name, c.log);
                assert_eq!(pace, [7, 8].contains(&pc.ver).then_some([4, 75]));
                assert_eq!(c.eld(o), Eld::parse(&plain(&e, dp).unwrap().eld.unwrap()));
                let b = c.base();
                assert_eq!(c.get(b + 0x100) & 0x300f_0000, if dp { 1 << 29 } else { 1 << 16 });
                if pc.ver == 0 {
                    assert_eq!(c.get(if dp { 0xe_4000 + 0x100 * port } else { 0xe_1130 + 0x10 * port }) >> 6 & 1, 1);
                } else {
                    assert_eq!(c.get(b + 0xc0), 0b101 << 4);
                }
                assert_eq!((c.get(b + 0xf10) >> 15 & 1, c.get(0x4_8414) >> 31), ((pc.ver > 8) as u32, (pc.ver > 9 || pc.name == "Gemini Lake") as u32));
                assert_eq!(c.get(b + 0x900), if pc.name == "Alder Lake" { 0x8010 } else { 0 });
                for (at, v) in old.iter().filter(|(at, _)| ![0xc_5100, 0x4_5404, 0x4_5444].contains(at)) {
                    let own = if (0xc_5010..0xc_5050).contains(at) { 0x101 } else { 1 << 6 };
                    assert_eq!(c.get(*at) & !own, *v & !own, "{at:#x}");
                }
                assert!(c.monitors.iter().all(|m| m.1.clock && m.1.data));
            }
        }
    }
}

#[test]
fn due_monitor_e_uno_muto() {
    let e = |name| edid(name, &[AUDIO2, HDMI], 0, true);
    for pc in PCS.iter().filter(|p| p.pins.len() > 1) {
        for dp in [false, true] {
            if pc.name == "Kaby Lake GT2" && !dp {
                continue; // coi fili scambiati, di due HDMI non si sa quale è quale: si scambiano le tabelle
            }
            let (a, b) = (Lit { id: 0, port: pc.pins[0].0, dp: false }, Lit { id: 2, port: pc.pins[1].0, dp });
            let (n, _, c, _) = run(pc, &[(a, e("Sony")), (b, e("Dell"))], &[]);
            let c = c.borrow();
            assert_eq!((n, c.eld(a).unwrap().name, c.eld(b).unwrap().name), (2, "Sony".into(), "Dell".into()), "{}", pc.name);
        }
    }
    // Un DVI, uno senza suono, nessuno in ascolto: non cambia niente.
    let o = Lit { id: 0, port: 1, dp: false };
    for (pc, e) in [(0, edid("DVI", &[AUDIO2], 0, true)), (1, edid("Muto", &[], 0, false)), (5, vec![]), (9, vec![])] {
        let (n, pace, c, _) = run(&PCS[pc], &[(o, e)], &[]);
        assert_eq!((n, pace, c.borrow().tables.len(), c.borrow().get(0x4_5404)), (0, None, 0, 0));
    }
    // Acceso in DVI, o niente di acceso.
    for v in [0, ON | 1 << 28 | 1 << 24, ON | 1 << 28 | 3 << 24] {
        assert_eq!(run(&PCS[1], &[], &[(0x6_0400, v)]).0, 0);
    }
}

/// I due numeri di Haswell e Broadwell danno sempre 24 MHz.
#[test]
fn orologio_della_scheda_audio() {
    let o = Lit { id: 0, port: 1, dp: false };
    for (pc, v, khz) in [(1, 0, 450_000), (1, 1 << 26, 337_500), (2, 1 << 26, 540_000), (3, 0, 450_000), (3, 1 << 26, 540_000), (3, 2 << 26, 337_500), (3, 3 << 26, 675_000)] {
        let (_, pace, ..) = run(&PCS[pc], &[(o, edid("Sony", &[AUDIO2, HDMI], 0, true))], &[(0x13_0040, v)]);
        let [m, n] = pace.unwrap();
        assert_eq!(khz * m as u32 / n as u32, 24_000);
    }
}

/// Il difetto noto di alcuni firmware per Tiger Lake; un valore buono resta.
#[test]
fn fili_di_tiger_lake() {
    let o = Lit { id: 0, port: 1, dp: false };
    for (was, want) in [(0x9010, 0x8010), (0x1234, 0x1234)] {
        let (_, _, c, _) = run(&PCS[9], &[(o, edid("Sony", &[AUDIO2, HDMI], 0, true))], &[(0x6_5900, was)]);
        assert_eq!(c.borrow().get(0x6_5900), want);
    }
}
