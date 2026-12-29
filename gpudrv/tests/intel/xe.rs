//! Ciò che la scheda finta ha di diverso quando imita la 12,5 (Arc A, Core Ultra, Arrow Lake): un motore che
//! calcola soltanto, coi suoi registri; registri in più copie, da scegliere prima; la memoria della scheda, che la
//! CPU vede da una finestra; un comando che lancia tutto da solo. Da `xe`, i915 e Mesa, riletti: non dal driver.

use super::*;
use haiku_gpu::hal::Class;

/// Da qui in su, per la scheda finta, la memoria che non è RAM: quella di una Arc, o quella che il firmware di un
/// Core Ultra ha tolto al computer.
pub const CARD: u64 = 1 << 60;

pub const ARC: Kind = Kind {
    name: "Arc A770",
    device: 0x56a0,
    ver: 13,
    gmch: 0,
    fixed: &[(0x913c, !0), (0x9144, !0), (0x9134, 0xff), (0x9114, 0xf << 16), (0x9118, 0x5f), (0xd00, 0x1c), (0x145998, 6 << 16 | 48), (0x4910, 0x3_f000 << 8 | 1), (0x10_80c0, 0xf800_0001), (0x10_80c4, 3), (0x10_1010, 0x88)],
    eus: 512,
    threads: 4096,
    team: 128,
    power: 0,
    tick: 80000,
    speeds: [18 << 23, 144 << 23],
    apart: false,
    window: 16 << 30,
};
/// La più piccola: la CPU ne vede solo i primi 256 MB.
pub const SMALL: Kind = Kind {
    name: "Arc A380",
    device: 0x56a5,
    fixed: &[(0x913c, 0xff), (0x9144, 0xff), (0x9134, 0xff), (0x9114, 1 << 16), (0x9118, 3), (0xd00, 0x1c), (0x145998, 6 << 16 | 49), (0x4910, 0x1_7a91 << 8), (0x10_80c0, 0x7b00_0000), (0x10_80c4, 1), (0x10_1010, 0x80)],
    eus: 128,
    threads: 1024,
    speeds: [18 << 23, 147 << 23],
    window: 256 << 20,
    ..ARC
};
/// Sottofette spente qua e là, un'unità su otto spenta in ognuna, e niente nel primo pezzo di memoria.
pub const HOLES: Kind = Kind {
    name: "Arc A570M",
    device: 0x5696,
    fixed: &[(0x913c, 0xfbf6), (0x9144, 0xfbf6), (0x9134, 0x7f), (0x9114, 3 << 16), (0x9118, 0xe), (0xd00, 0x1c), (0x145998, 6 << 16 | 41), (0x4910, 0x1_f800 << 8), (0x10_80c0, 0xf710_0001), (0x10_80c4, 1), (0x10_1010, 0x80)],
    eus: 182,
    threads: 1456,
    team: 112,
    speeds: [18 << 23, 123 << 23],
    window: 8 << 30,
    ..ARC
};
/// Manca tutto il primo quarto, e del secondo ci sono solo le ultime due sottofette, che possono calcolare e non
/// disegnare.
pub const LATER: Kind = Kind {
    name: "Arc A730M",
    device: 0x5691,
    fixed: &[(0x913c, 0xffff_0000), (0x9144, 0xffff_c000), (0x9134, 0xff), (0x9114, 0xe << 16), (0x9118, 0xc), (0xd00, 0x1c), (0x145998, 6 << 16 | 41), (0x4910, 0x2_f400 << 8), (0x10_80c0, 0xf600_0000), (0x10_80c4, 2), (0x10_1010, 0x80)],
    eus: 288,
    threads: 2304,
    speeds: [18 << 23, 123 << 23],
    window: 12 << 30,
    ..ARC
};
/// Lo schermo sta in cima, nella memoria che il firmware si è tenuto.
pub const HIGHEST: Kind = Kind {
    name: "Arc A750",
    device: 0x56a1,
    fixed: &[(0x913c, 0x0fff_ffff), (0x9144, 0x0fff_ffff), (0x9134, 0xff), (0x9114, 0xf << 16), (0x9118, 0xf), (0xd00, 0x1c), (0x145998, 6 << 16 | 48), (0x4910, 0x1_f800 << 8), (0x10_80c0, 0xfa80_0000), (0x10_80c4, 1), (0x10_1010, 0x80)],
    eus: 448,
    threads: 3584,
    window: 8 << 30,
    ..ARC
};
pub const ULTRA: Kind = Kind {
    name: "Meteor Lake",
    device: 0x7d55,
    fixed: &[(0x913c, 0xff), (0x9144, 0xff), (0x9134, 0xff), (0x9114, 1 << 16), (0x9118, 3), (0xd00, 0x14), (0x138000, 6 << 16 | 135)],
    eus: 128,
    threads: 1024,
    tick: 52083,
    speeds: [6 << 23, 135 << 23],
    apart: true,
    window: 0,
    ..ARC
};
/// Manca la prima sottofetta, e chi calcola non dice le sue.
pub const ARROW: Kind = Kind {
    name: "Arrow Lake",
    device: 0x7d67,
    fixed: &[(0x913c, 0xe), (0x9144, 0), (0x9134, 0xff), (0x9114, 1 << 16 | 5 << 4), (0x9118, 2), (0xd00, 0x14), (0x138000, 6 << 16 | 120)],
    eus: 48,
    threads: 384,
    speeds: [6 << 23, 120 << 23],
    ..ULTRA
};

/// Come devono stare i registri quando si lancia: chi li ha (1 Arc grandi, 2 medie, 4 piccole, 8 Core Ultra),
/// registro, bit da spegnere, bit da accendere. Prima, sono al contrario; gli altri bit restano com'erano.
const FIXED: &[(u8, u32, u32, u32)] = &[
    (1, 0x9434, 0, 1 << 17),
    (1, 0x9524, 0, 1 << 28),
    (7, 0x9424, 1 << 1, 0),
    (7, 0xe90c, 3 << 29, 0),
    (15, 0xcf2c, 0, 1 << 3),
    (15, 0xcf30, 0, 1 << 3),
    (7, 0xcf34, 0, 1 << 3),
    (7, 0xcf38, 0, 1 << 3),
    (7, 0xcf54, 0, 1 << 12 | 1 << 2),
    (7, 0xb0b4, 0, 1 << 19),
    (15, 0xb188, 0, 1 << 3),
    (15, 0x8724, 0, 1 << 30),
    (8, 0x8718, 0, 1 << 23),
    (15, 0xb158, 0x380, 0x7f),
    (7, 0xe7cc, 0, 1 << 26 | 1 << 23 | 1 << 4),
    (4, 0xe7cc, 5 << 5, 2 << 5),
    (7, 0xe7c8, 0, 1 << 30),
    (4, 0xe7c8, 0, 1 << 15),
    // Da qui a maschera.
    (7, 0xe48c, 0, 1 << 11),
    (8, 0xe49c, 0, 1 << 9),
    (7, 0xe4f4, 0, 1 << 15),
    (8, 0xe4f4, 0, 1 << 1),
    (7, 0xe5f0, 7 << 11, 1 << 3),
    (8, 0xe5f0, 0, 1 << 3),
    (15, 0xe18c, 0, 1),
    (7, 0xe18c, 0, 1 << 9),
    (4, 0xe420, 0, 1 << 3),
    (15, 0x14800, 0, 1),
    (7, 0x14800, 0, 1 << 1),
    // Niente riposo, e la frequenza la chiede il driver.
    (15, 0xa210, !0, 0),
    (15, 0xa090, !0, 0),
    (15, 0xa094, !0, 0),
    (15, 0xa024, !(2 << 9), 2 << 9),
    // Nessuna interruzione.
    (15, 0x2098, 0, !0),
    (15, 0x20a8, 0, !0),
];
pub const MASKED: &[u32] = &[0x209c, 0x20c4, 0x20d0, 0x229c, 0xe18c, 0xe420, 0xe48c, 0xe49c, 0xe4f4, 0xe5f0, 0x14800];
const FREE: &[u32] = &[0x2030, 0x2034, 0x203c, 0x2064, 0x2068, 0x206c, 0x2074, 0x2080, 0x20b0, 0x20b4, 0x20b8, 0x2234, 0x23a0, 0xa008, 0xceb8, 0xcebc, 0xcec4, 0xcf68, 0xa26c, 0xfd0];

pub fn arc(k: &Kind) -> bool {
    k.name.starts_with("Arc")
}

fn who(k: &Kind) -> u8 {
    match k.device {
        0x56a0 | 0x56a1 | 0x5691 => 1,
        0x5696 => 2,
        0x56a5 => 4,
        _ => 8,
    }
}

fn fuse(k: &Kind, at: u32) -> u32 {
    k.fixed.iter().find(|f| f.0 == at).map_or(0, |f| f.1)
}

/// Le sottofette che ci sono, per chi disegna o per chi calcola.
fn subs(k: &Kind) -> u32 {
    fuse(k, 0x913c) | fuse(k, 0x9144)
}

fn quarter(k: &Kind, q: u32) -> bool {
    subs(k) >> (8 * q) & 0xff != 0
}

/// Il primo motore di calcolo che c'è: ogni quarto di sottofette ha il suo.
fn first(k: &Kind) -> u32 {
    (0..4).find(|q| quarter(k, *q)).unwrap()
}

/// Dove finisce la memoria di una Arc per chi la usa: sopra, le tabelle della compressione e ciò che si è tenuto il
/// firmware.
fn usable(k: &Kind) -> u64 {
    let kept = (fuse(k, 0x10_80c4) as u64) << 32 | (fuse(k, 0x10_80c0) & 0xfff0_0000) as u64;
    kept.min((fuse(k, 0x4910) as u64 >> 8) << 16) >> 21 << 21
}

/// Righe della tabella MOCS per la memoria normale e per lo schermo.
fn rows(k: &Kind) -> [u32; 2] {
    if arc(k) { [3, 1] } else { [1, 9] }
}

/// Le stesse, com'è scritto nei comandi.
pub fn mocs(k: &Kind) -> [u32; 2] {
    rows(k).map(|r| r << 1)
}

pub fn wakes(k: &Kind) -> &'static [(u32, u32)] {
    if arc(k) { &[(0xa278, 0xd84), (0xa188, 0x130044)] } else { &[(0xa278, 0xd84), (0xa188, 0xdfc)] }
}

/// I registri com'erano prima del driver.
pub fn regs(k: &Kind) -> HashMap<u32, u32> {
    let mut m: HashMap<u32, u32> = FREE.iter().chain(MASKED).map(|r| (*r, 0)).collect();
    for f in FIXED.iter().filter(|f| f.0 & who(k) != 0) {
        let junk = f.1.wrapping_mul(0x9e37_79b9) & if MASKED.contains(&f.1) { 0xffff } else { !0 };
        let v = m.entry(f.1).or_insert(0);
        *v = if *v == 0 { junk } else { *v };
    }
    for f in FIXED.iter().filter(|f| f.0 & who(k) != 0) {
        let v = m.get_mut(&f.1).unwrap();
        *v = (*v | f.2 & if MASKED.contains(&f.1) { 0xffff } else { !0 }) & !f.3;
    }
    m.extend(k.fixed.iter().copied());
    m
}

pub fn known(k: &Kind, at: u32) -> bool {
    let arc = arc(k);
    match at {
        0xfdc | 0xfd8 | 0x8000 | 0xa2a0 | 0x14804 => arc,
        0xfd4 => !arc,
        0x2510..=0x251c | 0x2550 | 0x44074 => true,
        // La cache dice i suoi modi in tabelle più corte, sui Core Ultra; e solo lì quella fuori dalla scheda.
        0x4800..=0x481f => arc || at < 0x4814,
        0xb020..=0xb09f => arc || at < 0xb040,
        0x4000..=0x403f => !arc,
        _ => FREE.contains(&at) || MASKED.contains(&at) && at < 0x3000 || k.fixed.iter().any(|f| f.0 == at) || FIXED.iter().any(|f| f.1 == at && f.0 & who(k) != 0),
    }
}

impl Dev {
    /// Un registro del motore, col numero che avrebbe in quello che disegna; quelli degli altri motori non si toccano.
    pub fn inner(&self, at: u32) -> u32 {
        const HOME: [u32; 4] = [0x1a000, 0x1c000, 0x1e000, 0x26000];
        if self.k.ver < 13 {
            return at;
        }
        let mine = HOME[first(self.k) as usize];
        assert!(at >> 12 == mine >> 12 || at >> 12 != 2 && at >> 12 != 0x22 && !HOME.iter().any(|h| at >> 12 == h >> 12), "un registro di un altro motore: {at:#x}");
        if at >> 12 == mine >> 12 { at - mine + 0x2000 } else { at }
    }

    /// Un registro che c'è in più copie: chi legge ne ha scelta una che esiste, chi scrive le vuole tutte.
    pub fn chosen(&self, at: u32, write: bool) {
        let (k, arc, parts) = (self.k, arc(self.k), fuse(self.k, 0x9118) & 0xf);
        let v = self.reg(if arc { 0xfdc } else { 0xfd4 });
        let (group, one) = if arc { (v >> 27 & 15, v >> 24 & 7) } else { (v >> 8 & 31, v & 15) };
        let sub = one < 4 && group < 8 && subs(k) >> (4 * group + one) & 1 == 1;
        let ok = match at {
            0x9524 | 0xe000..=0xe8ff => sub,
            0xb100..=0xb3ff if arc => parts >> (group / 2) & 1 == 1 && one < 4,
            0xb000..=0xb0ff if arc => parts >> (group / 2) & 1 == 1,
            0xe900..=0xefff if arc => parts >> group & 1 == 1,
            // Di queste ne risponde sempre una buona.
            0x4000..=0x4aff | 0x8700..=0x87ff | 0xc800..=0xcfff if arc => true,
            0xb100..=0xb3ff => parts >> group & 1 == 1 && one == if fuse(k, 0x9114) >> 4 & 1 == 1 { 0 } else { 2 },
            0x4000..=0x48ff | 0x8700..=0x87ff | 0xb000..=0xb0ff | 0xc800..=0xcfff => (group, one) == (0, 0),
            _ => return,
        };
        // Quella che ha segnato un errore si legge come capita.
        assert!(ok || matches!(at, 0xceb8..=0xcec7 | 0xcf68) || write && v >> 31 == 1, "{at:#x} in una copia che non c'è ({v:#x})");
        assert!(!write || v >> 31 == 1, "{at:#x} scritto in una copia sola");
        assert!(arc || self.sem || matches!(at, 0xceb8..=0xcec7 | 0xcf68), "{at:#x} mentre le copie può sceglierle un altro");
    }

    /// Ciò che la CPU ha scritto nella memoria della scheda ci arriva, al più tardi, quando legge un registro.
    pub fn land(&mut self) {
        if let Some(b) = self.blocks.get_mut(&(CARD + self.own.0)) {
            // SAFETY: l'inizio del blocco del driver, che è vivo.
            unsafe { std::ptr::copy_nonoverlapping(b.cpu as *const u32, b.ram.as_mut_ptr(), b.ram.len()) };
        }
    }

    /// La finestra sulla memoria della scheda: il pezzo del driver, coi resti di chi c'era prima.
    pub fn reach(&mut self, at: u64, len: usize) -> Option<usize> {
        const MAIL: usize = 4 << 12;
        assert!(self.own.1 == 0 && at % PAGE == 0, "un pezzo solo");
        if at + len as u64 > self.k.window {
            return None;
        }
        let mut m = vec![0xdead_beef_0bad_f00d_u64; len / 8];
        let cpu = m.as_mut_ptr() as usize;
        self.card.push(m);
        self.blocks.insert(CARD + at, Block { cpu, len: MAIL, ram: vec![0; MAIL / 4] });
        self.blocks.insert(CARD + at + MAIL as u64, Block { cpu: cpu + MAIL, len: len - MAIL, ram: vec![] });
        self.own = (at, len as u64);
        Some(cpu)
    }

    /// Una pagina della memoria della scheda, la prima volta che qualcuno la tocca. In cima non è di nessuno.
    pub fn fetch(&mut self, bus: u64) {
        if self.blocks.range(..=bus).next_back().is_some_and(|(at, b)| bus - at < b.len as u64) {
            return;
        }
        let page = bus / PAGE * PAGE;
        assert!(arc(self.k) && page - CARD < usable(self.k), "memoria di un altro: {:#x}", bus - CARD);
        let mut m: Vec<u64> = (0..PAGE / 8).map(|i| (page + i).wrapping_mul(0x9e37_79b9_7f4a_7c15)).collect();
        self.blocks.insert(page, Block { cpu: m.as_mut_ptr() as usize, len: PAGE as usize, ram: vec![] });
        self.card.push(m);
    }

    /// Una voce della tabella globale. La memoria di una Arc si mostra solo a pezzi da 64 KB; un Core Ultra dice in
    /// cima come usare la cache.
    pub fn global13(&self, at: u32) -> u64 {
        assert!(self.flushed, "una voce che la scheda può non vedere ancora");
        let entry = |i: usize| self.table[2 * i] as u64 | (self.table[2 * i + 1] as u64) << 32;
        let (i, off) = ((at / 4096) as usize, (at % 4096) as u64);
        let e = entry(i);
        let to = (e & (1 << 46) - 1) & !0xfff;
        if arc(self.k) && e & 0xfff == 3 {
            let from = entry(i & !15);
            assert!(from & 0xffff == 3 && (0..16).all(|j| entry((i & !15) + j) == from + j as u64 * PAGE), "voce {i:#x} della tabella globale fuori da un pezzo da 64 KB");
            return CARD + to + off;
        }
        assert_eq!((e & 0xfff, e >> 46), (1, if arc(self.k) { 0 } else { 3 << 6 }), "voce {i:#x} della tabella globale");
        to + off
    }

    /// Una pagina per la scheda: dove sta, e se chi la tocca salta la cache. Le tabelle di una Arc sono nella sua memoria.
    pub fn walk13(&mut self, va: u64) -> u64 {
        assert!(va < 1 << 48);
        let arc = arc(self.k);
        let (home, mut level) = (if arc { CARD } else { 0 }, 3);
        let mut t = self.root + home;
        let e = loop {
            let at = t + (va / PAGE >> (9 * level) & 511) * 8;
            let e = self.peek(at) as u64 | (self.peek(at + 4) as u64) << 32;
            if level == 0 || e & 1 << 7 != 0 {
                break e;
            }
            assert!(e & 0xfff == 3 && e < 1 << 46, "voce {e:#x} al livello {level} per {va:#x}");
            (t, level) = ((e & !0xfff) + home, level - 1);
        };
        let size = PAGE << (9 * level);
        assert!(e < 1 << 46 && (e & !0xfff) % size == 0, "voce {e:#x} al livello {level} per {va:#x}");
        let (to, f) = ((e & !0xfff) + va % size / PAGE * PAGE, frame(self.k));
        let shown = (f.at / PAGE..(f.at + (PITCH * HIGH as u32) as u64).div_ceil(PAGE)).contains(&(to / PAGE));
        let e = match (e & 0xfff, level, arc) {
            (0x83, 0, true) | (0x1b, 0, false) => to | 0x83,
            (0x883, 1, true) if !shown => CARD + to | 0x83,
            (0x883, 1, true) | (0x813, 0, false) if shown => CARD + to | 0x1b,
            (how, ..) => panic!("voce {how:#x} al livello {level} per {va:#x}"),
        };
        self.tlb.insert(va / PAGE, e);
        e
    }

    /// Un programma non deve poter vedere il pezzo del driver.
    pub fn private(&self, e: u64) {
        let (at, len) = self.own;
        assert!(!(at..at + len).contains(&(e & !0xfff)), "i programmi vedono il pezzo del driver");
    }

    /// Un avviso: ciò che la scheda vuole trovare a posto prima di un lavoro.
    pub fn ask13(&mut self, low: u32, high: u32) {
        let (k, arc) = (self.k, arc(self.k));
        assert_eq!(low & 0xfff, 1 | 3 << 3 | 1 << 8);
        assert!(high & !(0xffff << 7) == 0 && high != 0, "numero di contesto {high:#x}");
        assert!(self.ctx.is_none() && (self.stuck || self.reg(0x2234) & 1 << 7 == 0), "una lista nuova mentre l'altra è in corso");
        assert_eq!((self.reg(0x229c), self.reg(0x209c) & 1 << 8, self.sem), (1 << 3, 0, false));
        let mut want = regs(k);
        for f in FIXED.iter().filter(|f| f.0 & who(k) != 0) {
            let v = want.get_mut(&f.1).unwrap();
            *v = *v & !f.2 | f.3;
        }
        // Un firmware può tenersi il risparmio di corrente.
        *want.entry(0x9424).or_insert(0) |= if k.name == "Arc A380" { 2 } else { 0 };
        for f in FIXED.iter().filter(|f| f.0 & who(k) != 0) {
            assert_eq!(self.reg(f.1), want[&f.1], "registro {:#x}", f.1);
        }
        // Il motore legge e scrive senza cache.
        let [row, bare] = rows(k);
        assert_eq!(self.reg(0x20c4) & 0x3fff, bare << 8 | bare << 1);
        let l3 = |i: u32| self.reg(0xb020 + i / 2 * 4) >> (16 * (i % 2)) & 0xffff;
        if arc {
            assert_eq!([0xfd0, 0xfd8].map(|r| self.reg(r)), [2 << 24; 2]);
            assert_eq!([0, 1, 2, 3, 4, 5, 6, 7].map(|i| self.reg(0x4800 + 4 * i)), [3, 1, 2, 0, 3, 3, 3, 3]);
            assert!((0..64).all(|i| l3(i) == if i == bare { 0xd0 } else { 0xb0 }), "tabella MOCS");
            // Ogni quarto che c'è lavora per il nostro motore.
            for q in 0..4 {
                assert_eq!(self.reg(0x14804) >> (3 * q) & 7, if quarter(k, q) { first(k) } else { 7 });
            }
            assert_eq!(self.reg(0x14804) >> 16, 0xfff);
        } else {
            assert_eq!([0, 1, 2, 3, 4].map(|i| self.reg(0x4800 + 4 * i)), [0, 4, 0xc, 2, 3]);
            assert!((0..16).all(|i| (self.reg(0x4000 + 4 * i), l3(i)) == if i == bare { (0x10c, 0x50) } else { (0x100, 0xb0) }) && row == 1, "tabella MOCS");
        }
        self.asked = Some(low);
        *self.regs.entry(0x2234).or_insert(0) |= 1 << 7;
    }

    /// Prende un contesto. Non sa se troverà lo stato di prima o niente: dipende da cosa ha salvato.
    pub fn take13(&mut self, ctx: u32) {
        let regs = self.image(ctx);
        let v = |r: u32| regs[&r].0;
        assert!([0x2168, 0x2140, 0x21c0, 0x21c4, 0x21c8, 0x2180, 0x22b4, 0x2120, 0x2124].iter().all(|r| regs.contains_key(r)) && !regs.contains_key(&0x20c8));
        assert_eq!((v(0x2110), v(0x203c)), (1 << 5, 1));
        assert!(self.saved || Self::masked(0, v(0x2244)) == 1 << 3 | 1, "la prima volta non c'è niente da caricare");
        if !self.saved || self.dice.next() % 2 == 0 {
            self.st = State::default();
        }
        self.root = (v(0x2274) as u64) << 32 | v(0x2270) as u64;
        (self.ctx, self.ring, self.head, self.tail) = (Some(ctx), v(0x2038), v(0x2034), v(0x2030));
        assert!(self.ring % 4096 == 0 && self.tail < 4096 && self.tail % 8 == 0);
        self.tlb.clear();
        // Lavori dati insieme, perché la scheda era occupata.
        self.lite += (self.tail.wrapping_sub(self.head) % 4096 > 256) as u32;
        self.noise();
    }

    /// Il contesto torna in memoria, tutto: quattordici pagine, di cui il driver conosce solo i primi registri. E
    /// quello che dice se c'è qualcosa da caricare può cambiare.
    pub fn leave13(&mut self, ctx: u32) {
        for page in 2..14 {
            let (at, v) = (self.dice.next() as u32 % 1024, self.dice.next() as u32);
            let at = self.global(ctx + 4096 * page + 4 * at);
            self.poke(at, v);
        }
        let at = self.global(ctx + 4096 + 3 * 4);
        let v = self.peek(at);
        let v = [v, v & 0xffff, v & 0xfffe][self.dice.next() as usize % 3];
        self.poke(at, v);
        // La lista risulta finita solo un po' dopo.
        if !self.stuck {
            let when = self.now + self.dice.next() as u64 % 60;
            self.later.push((when, 0x2234, 1 << 7, 0));
        }
        self.noise();
    }

    /// Eventi che il driver non guarda: Linux li aspetta in un posto della pagina di stato, il manuale in un altro.
    fn noise(&mut self) {
        let page = self.reg(0x2080);
        for (from, n) in [(0x10, 24), (0x2f, 1), (0x28, 24), (0x47, 1)] {
            let (i, v) = (self.dice.next() as u32 % n, self.dice.next() as u32);
            let at = self.global(page + 4 * (from + i));
            self.poke(at, v);
        }
    }

    /// I comandi che la 12,5 ha di suo; falso = uno di quelli di sempre.
    pub fn command13(&mut self, ring: bool, w: &[u32], last: u32) -> bool {
        /// Dimenticare stati, costanti, tessiture; e, sulle Arc, istruzioni (Wa_16013000631).
        const FORGET: u32 = 1 << 2 | 1 << 3 | 1 << 10;
        let (arc, m, waits) = (arc(self.k), mocs(self.k)[0], last & 1 << 20 != 0);
        match w[0] {
            0x7a00_0004 | 0x7a00_0a04 => self.pipe13(ring, w, last),
            _ if ring => return false,
            0x6904_9312 => self.st.gpgpu = true,
            0x6105_0000 => {
                assert!(self.st.gpgpu && waits && last & FORGET == FORGET && (!arc || last & 1 << 11 != 0), "STATE_COMPUTE_MODE senza aspettare");
                assert_eq!(w[1], if arc { 0x0387_0000 } else { 0x039f_0000 });
                self.st.mode = true;
            }
            0x1100_0001 => {
                assert_eq!(w[1..], [0xb134, 1 << 9]);
                self.st.regs.insert(w[1], w[2]);
            }
            0x6101_0014 => {
                assert!(self.st.gpgpu && waits, "indirizzi cambiati senza aspettare");
                let mut want = [0; 22];
                [1, 4, 6, 8, 10, 16, 19].iter().for_each(|i| want[*i] = m << 4 | 1);
                want[3] = m << 16;
                want[12..16].fill(0xffff_f001);
                assert_eq!(w[1..], want[1..]);
                self.st.based = true;
                self.st.forget |= FORGET | (arc as u32) << 11;
            }
            0x7919_0002 => {
                assert!(self.st.based && waits, "tabelle cambiate senza aspettare");
                assert!(w[1] & 0xfff == m && w[3] & 0xfff == 0 && w[3] > 0);
                (self.st.base, self.st.pool) = (w[1] & !0xfff, w[3]);
                assert_eq!(w[2], 0);
                self.st.forget |= 1 << 2 | 1 << 10;
            }
            0x7200_0004 => {
                assert!(self.st.gpgpu && waits, "CFE_STATE senza aspettare");
                self.st.alone = w[3] >> 6 & 1 == 1;
                assert_eq!((w[1], w[2], w[3] & !(1 << 6), w[4], w[5]), (0, 0, self.k.threads << 16 | 2 << 14 | 1 << 3, 0, 0));
                self.st.vfe = self.k.threads;
            }
            0x7208_0025 => self.launch13(w),
            0 | 0x0500_0000 => return false,
            c => panic!("comando {c:#x}"),
        }
        true
    }

    fn pipe13(&mut self, ring: bool, w: &[u32], last: u32) {
        let (f, at, v) = (w[1], w[2] as u64 | (w[3] as u64) << 32, w[4] as u64 | (w[5] as u64) << 32);
        let null = std::mem::take(&mut self.null);
        if f == 1 {
            // Uno finto, che dice solo di svuotare la profondità: ci vuole prima di quello vero (Wa_14016712196).
            self.null = true;
            return assert_eq!((w[0], at, v), (0x7a00_0004, 0, 0));
        }
        // Ciò che scrivono i programmi si svuota con due bit della prima parola. Di chi disegna, niente.
        let known = 1 << 2 | 1 << 3 | 1 << 5 | 1 << 7 | 1 << 10 | 1 << 11 | 3 << 14 | 1 << 18 | 1 << 20 | 1 << 21 | 1 << 24 | 1 << 29;
        assert!(w[0] == 0x7a00_0a04 && f & !known == 0 && f & 1 << 20 != 0, "PIPE_CONTROL {:#x} {f:#x}", w[0]);
        self.last = f;
        if f & 1 << 5 != 0 {
            assert!(!ring || null && f & 1 << 7 != 0, "manca quello finto di prima");
            self.dirty = false;
        }
        if f & 1 << 18 != 0 {
            self.tlb.clear();
        }
        self.st.forget &= !f;
        let all = 1 << 2 | 1 << 3 | 1 << 10 | 1 << 11 | 1 << 18 | 1 << 29;
        self.clean |= f & all == all && !self.eager;
        // Chi scrive un numero vuole prima uno che aspetti e basta (Wa_14014966230); Linux non lo mette dove dimentica.
        assert!(f >> 14 & 3 == 0 || ring && f & all == all || last & (1 << 20 | 3 << 14) == 1 << 20, "scrivere senza prima aspettare");
        self.post(f, at, v)
    }

    /// Il lancio, che porta tutto con sé.
    fn launch13(&mut self, w: &[u32]) {
        let k = self.k;
        assert!(self.st.gpgpu && self.st.based && self.st.mode && self.st.pool > 0 && self.st.vfe > 0 && self.clean, "non è pronta");
        assert!(self.st.regs.contains_key(&0xb134) && self.st.forget == 0, "ricorda ancora gli indirizzi di prima: {:#x}", self.st.forget);
        if self.burnt() {
            return;
        }
        for i in [1, 2, 3, 11, 12, 13, 14, 15, 16, 17, 19, 21, 25, 27, 28, 29, 30] {
            assert_eq!(w[i], 0, "parola {i}");
        }
        // Quante corsie, i posti in fila di ognuna, otto parole nei registri.
        let (lanes, width, teams) = (8 << (w[4] >> 30), w[6] + 1, w[23] & 0x3ff);
        assert!(lanes < 32 && w[4] & 0x3fff_ffff == 1 << 29 | 1 << 26 | 1 << 25 | (w[4] >> 30) << 17, "parola 4: {:#x}", w[4]);
        assert!(width <= 1024 && teams == width.div_ceil(lanes) && teams <= k.team, "{width} fili in {teams} thread");
        let (from, to, on) = (w[10], w[7], w[5]);
        assert!(from < to && (w[8], w[9]) == (1, 1) && on == !0 >> (31 - (width - 1) % lanes), "gruppi da {from} a {to}, corsie {on:#x}");
        self.lanes = lanes;
        // I numeri piccolissimi li decide il programma; niente soste a metà.
        assert_eq!((w[20], w[26]), (1 << 20 | 1 << 19, mocs(k)[0] << 4));
        let (code, base) = (self.text(w[18] as u64), self.st.base);
        let waits = code.iter().any(|i| i.op == SYNC && i.cond == 14);
        let slm = [0, 1, 2, 4, 8, 16, 32, 64][(w[23] >> 16 & 31) as usize] << 10;
        let few = if teams <= 16 { 0 } else if teams <= 32 { 1 } else { 2 };
        assert_eq!(w[23] >> 21, few << 5 | (waits as u32) << 7, "parola 23: {:#x}", w[23]);
        assert_eq!(w[23] & 0xfc00, 0);
        // Memoria del blocco per tutti i gruppi che stanno insieme in una sottofetta.
        let need = (k.team / teams * slm).min(128 << 10);
        assert_eq!(w[24], [(0, 8), (16, 9), (32, 10), (64, 11), (96, 12), (128, 13)].iter().find(|t| need <= t.0 << 10).unwrap().1, "{need} byte");
        self.slm = slm;
        let table = w[22];
        assert!(table & !0x1f_ffe0 == 0 && table + 4 * 9 <= self.st.pool, "tabella a {table:#x}");
        let mut views = [None; 9];
        for i in code.iter().filter(|i| matches!(i.op, 49 | 51) && i.cond == 15 && i.desc & 63 != 31) {
            let b = i.row as usize;
            if views[b].is_none() {
                let s = self.load((base + table + 4 * b as u32) as u64);
                assert!(s % 64 == 0 && s > 0);
                views[b] = Some(self.view(s));
            }
        }
        assert!(!self.st.alone || waits, "unità ognuna per sé senza bisogno");
        self.single += self.st.alone as u32;
        for group in from..to {
            let mut all: Vec<Thread> = (0..teams)
                .map(|t| {
                    let mut r: Vec<u8> = (0..4096u32).map(|b| (b * 37 + 11 * t) as u8).collect();
                    let mut set = |at: u32, v: u32| r[at as usize..][..4].copy_from_slice(&v.to_le_bytes());
                    set(4, group);
                    set(8, teams << 24 | 0x77);
                    (0..8).for_each(|i| set(64 + 4 * i, w[31 + i as usize]));
                    for l in (0..lanes).filter(|l| t * lanes + l < width) {
                        r[32 + 2 * l as usize..][..2].copy_from_slice(&((t * lanes + l) as u16).to_le_bytes());
                    }
                    let on = if t + 1 == teams { on } else { !0 };
                    let new = Thread::new(r, on & ((1u64 << lanes) - 1) as u32, group % 2 == 0);
                    let pair = if self.st.alone { 0 } else { ((group * 256 + t + 1) as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) };
                    new.late(pair, !arc(k))
                })
                .collect();
            let mut m = Seen { slm: vec![0xbad0_bad0; slm as usize / 4], views, d: self };
            sim::group(&code, &mut all, &mut m);
        }
    }
}

fn leak(k: Kind, change: &[(u32, u32)]) -> &'static Kind {
    let mut fixed: Vec<_> = k.fixed.iter().copied().filter(|f| change.iter().all(|c| c.0 != f.0)).collect();
    fixed.extend(change);
    Box::leak(Box::new(Kind { fixed: fixed.leak(), ..k }))
}

/// Una Arc usa la sua memoria dal pezzo del driver fino a dove può. Se il firmware non l'ha accesa, o la CPU non ci
/// arriva, il driver rinuncia; come davanti a una scheda della stessa famiglia che nessuno ha studiato.
#[test]
fn memoria_della_scheda() {
    for k in KINDS.iter().filter(|k| arc(k)) {
        let f = Fake::new(k);
        let g = banco::Fake::power(&f, lines()).unwrap();
        let (at, len) = f.0.borrow().own;
        assert_eq!((g.info().class, g.info().local), (Class::Discrete, usable(k) - at - len), "{}", k.name);
        banco::Fake::held(&f);
    }
    for k in [leak(ARC, &[(0x10_1010, 0)]), leak(Kind { window: 8 << 20, ..ARC }, &[]), leak(ARC, &[(0x4910, 0)])] {
        let f = Fake::new(k);
        assert_eq!(banco::Fake::power(&f, lines()).err(), Some(Error::Unsupported));
        assert!(f.0.borrow().notes[0].contains("memoria"));
    }
    let f = Fake::new(&ARC);
    let card = Card { name: "Ponte Vecchio", device: 0x0bd5, gmch: 0, bar: 16 << 20, screen: None };
    assert_eq!(G::new(f.clone(), f, lines(), card).err(), Some(Error::Unsupported));
}

/// Ogni quarto di una Arc ha il suo motore: si usa il primo che c'è.
#[test]
fn ogni_quarto() {
    for q in 0..4 {
        let f = Fake::new(leak(Kind { eus: 128, threads: 1024, ..ARC }, &[(0x913c, 0xff << (8 * q)), (0x9144, 0xff << (8 * q))]));
        let lines = lines();
        let mut g = banco::Fake::power(&f, lines).unwrap();
        assert_eq!(haiku_gpu::conform::run(&mut g, lines, 1, &|| f.now_us()), Ok(()));
    }
}

/// Una scheda che dice sempre «lista in corso», anche quando ha finito: più lenta, ma va.
#[test]
fn lista_che_non_finisce() {
    for k in [&ARC, &ULTRA] {
        let (f, lines) = (Fake::new(k), lines());
        f.0.borrow_mut().stuck = true;
        let mut g = banco::Fake::power(&f, lines).unwrap();
        assert_eq!(haiku_gpu::conform::run(&mut g, lines, 1, &|| f.now_us()), Ok(()));
        assert_eq!(banco::Fake::restarts(&f), 0);
    }
}

/// Le tabelle di una Arc stanno nel pezzo del driver, che finisce: chi mostra troppa RAM se lo sente dire, e gli altri
/// continuano.
#[test]
fn tabelle_finite() {
    let (f, lines) = (Fake::new(&ARC), lines());
    let mut g = banco::Fake::power(&f, lines).unwrap();
    // Gli stessi 16 MB, un giga alla volta.
    let ram = banco::Fake::lend(&f, 4 << 20);
    let part = Part { addr: ram.as_ptr() as usize, len: 16 << 20 };
    // SAFETY: `ram` resta fino alla fine.
    let mems: Vec<_> = std::iter::from_fn(|| unsafe { g.import(&[part; 64]) }.ok()).collect();
    assert!((4..6).contains(&mems.len()), "{}", mems.len());
    // SAFETY: come sopra; rifiutata, non la usa nessuno.
    assert_eq!(unsafe { g.import(&[part; 64]) }, Err(Error::NoSpace));
    for m in &mems {
        run(&mut g, lines, &[Cmd::Fill { dst: Span { mem: *m, off: 1 << 29, len: 4096 }, value: 5 }]);
    }
    assert!(ram[..1024].iter().all(|v| *v == 5));
    mems.into_iter().for_each(|m| g.free(m).unwrap());
    assert_eq!(haiku_gpu::conform::run(&mut g, lines, 1, &|| f.now_us()), Ok(()));
}
