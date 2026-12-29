//! Ciò che cambia da una scheda Intel all'altra, e come si accende. Registri, valori e ordine sono
//! quelli di i915 (Linux, `drivers/gpu/drm/i915`, Copyright © Intel Corporation, licenza MIT).
//!
//! Per ora la scheda resta sveglia: il riposo profondo (RC6) arriva con le prove su quella vera.

use haiku_gpu::hal::Error;
use haiku_gpu::host::{Dma, Host};

use super::pages::{BIG, LOCAL};
use super::Regs;

/// Famiglie, un bit l'una.
pub const BDW: u32 = 1; // Broadwell
pub const CHV: u32 = 1 << 1; // Cherry Trail
const SKL: u32 = 1 << 2; // Skylake
const BXT: u32 = 1 << 3; // Apollo Lake
const KBL: u32 = 1 << 4; // Kaby Lake
pub const GLK: u32 = 1 << 5; // Gemini Lake
const CFL: u32 = 1 << 6; // Coffee e Comet Lake
const ICL: u32 = 1 << 7; // Ice Lake
const EHL: u32 = 1 << 8; // Elkhart e Jasper Lake
const TGL: u32 = 1 << 9; // Tiger, Rocket, Alder e Raptor Lake
/// In più, solo Broadwell GT3.
const GT3: u32 = 1 << 10;
pub const IVB: u32 = 1 << 11; // Ivy Bridge
pub const HSW: u32 = 1 << 12; // Haswell
/// In più, solo Ivy Bridge GT2.
const IV2: u32 = 1 << 13;
const ARC: u32 = 1 << 14; // Arc A e Flex
const ULTRA: u32 = 1 << 15; // Core Ultra di 1ª serie e Arrow Lake
/// In più, due dei tre chip delle Arc: il più grande (da A580 ad A770) e il più piccolo (A310, A380).
const LARGE: u32 = 1 << 16;
const SMALL: u32 = 1 << 17;

const G7: u32 = IVB | HSW;
const G8: u32 = BDW | CHV;
const BIG9: u32 = SKL | KBL | CFL;
const LOW9: u32 = BXT | GLK;
const G9: u32 = BIG9 | LOW9;
const G11: u32 = ICL | EHL;
/// La 11ª e la 12ª.
const NEW: u32 = G11 | TGL;
/// La 12,5.
const XE: u32 = ARC | ULTRA;

/// Come cominciano i nomi nel catalogo.
const NAMES: [(&str, u32); 19] = [
    ("Ivy Bridge", IVB),
    ("Haswell", HSW),
    ("Broadwell", BDW),
    ("Cherry Trail", CHV),
    ("Skylake", SKL),
    ("Apollo Lake", BXT),
    ("Kaby Lake", KBL),
    ("Gemini Lake", GLK),
    ("Coffee Lake", CFL),
    ("Comet Lake", CFL),
    ("Ice Lake", ICL),
    ("Elkhart Lake", EHL),
    ("Tiger Lake", TGL),
    ("Rocket Lake", TGL),
    ("Alder Lake", TGL),
    ("Raptor Lake", TGL),
    ("Arc A", ARC),
    ("Meteor Lake", ULTRA),
    ("Arrow Lake", ULTRA),
];

/// Una correzione ai difetti di alcune famiglie: quali, registro, bit da spegnere, bit da accendere.
type Fix = (u32, u32, u32, u32);

const CREDITS: u32 = 0x1f << 19 | 0x1f << 14;

const CHIP: &[Fix] = &[
    (IVB, 0xb01c, !0, 0x3c47_ff8c),
    (IVB, 0xb030, !0, 1 << 29),
    (IVB, 0xb034, 1 << 27, 0),
    (IVB, 0x9404, !0, 1 << 13),
    (IVB, 0x900c, 3 << 21, 1 << 21),
    (IVB, 0x20a0, 0x7_7070, 0),
    (HSW, 0x20a0, 1 << 15, 0),
    (G7, 0x9030, 0, 1 << 11),
    (HSW | BDW, 0x4090, 0, 1 << 6),
    (G8, 0x20a0, 1 << 19 | 1 << 15, 0),
    (G8, 0x9430, 0, 1 << 14),
    (BDW, 0x9400, 0, 1 << 16),
    (CHV, 0x9400, 0, 1 << 7),
    // Linux lo riaccende dopo i crediti della cache L3; lasciarlo spento costa solo un po' di corrente.
    (G8 | SKL, 0x9424, 1, 0),
    (BDW, 0xb100, CREDITS, 15 << 19 | 1 << 14),
    (CHV, 0xb100, CREDITS, 19 << 19 | 1 << 14),
    (SKL | KBL | LOW9, 0x4090, 0, 1 << 8),
    (G9, 0x4090, 0, 1 << 25),
    (BIG9, 0x4ddc, 0, 1 << 31 | 1 << 27),
    (BIG9, 0x940c, 0, 1 << 14),
    (BIG9, 0x4ab0, 0, 1 << 18),
    (BXT, 0x9430, 0, 1 << 28 | 1 << 14),
    (BIG9, 0xb004, 0, 1 << 7),
    (G9, 0xb11c, 1 << 8, 1 << 2),
    (G9, 0xb118, 1 << 22, 1 << 21),
    (G9, 0xb008, 1, 0),
    (LOW9, 0xb100, CREDITS, 31 << 19 | 1 << 14),
    (G11, 0x4b80, 3 << 12 | 0xf, 1 << 12 | 1),
    (G11, 0xb43c, 0, 1 << 9 | 1 << 7),
    (G11, 0x4080, 0, 1 << 7),
    (G11, 0x4ab8, 0, 1 << 31),
    (G11, 0x9434, 0, 1 << 8 | 1 << 3),
    (G11, 0x94e4, 0, 1 << 5),
    (G11, 0x9524, 0, 1 << 16),
    (ICL, 0x94d4, 0, 1 << 17 | 1 << 16),
    (G11, 0x9550, 1 << 9, 0),
    (G11, 0xb004, 0x7f, 0x3f << 22 | 1),
    (G11, 0xb404, 0x7f << 5, 1 << 5),
    (G11, 0xb118, 0, 1 << 6),
    (G11, 0xb000, 0, 1 << 30),
    (G11, 0xb140, 1 << 19, 0),
    (NEW, 0x20a0, 0, 1 << 19),
    (TGL, 0x9550, 0, 1 << 9),
    (TGL, 0x9424, 1 << 1, 0),
    (TGL, 0xb004, 1 << 7, 0),
    (LARGE, 0x9434, 0, 1 << 17),
    (LARGE, 0x9524, 0, 1 << 28),
    (ARC, 0x9424, 1 << 1, 0),
    (ARC, 0xe90c, 3 << 29, 0),
    (XE, 0xcf2c, 0, 1 << 3),
    (XE, 0xcf30, 0, 1 << 3),
    (ARC, 0xcf34, 0, 1 << 3),
    (ARC, 0xcf38, 0, 1 << 3),
    (ARC, 0xcf54, 0, 1 << 12 | 1 << 2),
    (ARC, 0xb0b4, 0, 1 << 19),
    (XE, 0xb158, 0x3ff, 0x7f),
    (XE, 0xb188, 0, 1 << 3),
    (XE, 0x8724, 0, 1 << 30),
    (ULTRA, 0x8718, 0, 1 << 23),
    (ARC, 0xe7c8, 0, 1 << 30),
    (SMALL, 0xe7c8, 0, 1 << 15),
    (ARC, 0xe7cc, 0, 1 << 26 | 1 << 23 | 1 << 4),
    (SMALL, 0xe7cc, 7 << 5, 2 << 5),
];

/// Registri a maschera: i 16 bit alti di ciò che si scrive dicono quali dei bassi cambiano.
const ENGINE: &[Fix] = &[
    // Con la tabella globale e nessun'altra; le voci si dimenticano quando lo dice un comando.
    (G7, 0x229c, 1 << 9, 1 << 13 | 1 << 11),
    (IVB, 0x7010, 1 << 10, 0),
    (IVB, 0xe4f4, 0, 1),
    (IV2, 0xf4f4, 0, 1),
    (G8, 0x2050, 0, 1 << 12),
    (G9 | NEW, 0x20e0, 0, 1 << 14),
    (BXT, 0x20e4, 0, 1 << 10),
    (G9, 0x20d4, 0, 1 << 2),
    (G11, 0x20d4, 0, 1 << 7),
    (G11, 0x2090, 0, 1 << 5),
    (NEW, 0x20ec, 0, 1 << 1),
    (NEW | XE, 0xe18c, 0, 1),
    (TGL, 0x2050, 0, 1 << 12 | 1 << 7),
    (TGL, 0xe18c, 0, 1 << 15),
    (TGL, 0xe48c, 0, 1 << 9),
    (TGL, 0xe4f4, 0, 1 << 14 | 1 << 8),
    // Il motore legge e scrive senza cache: riga 3 della tabella MOCS.
    (TGL, 0x20c4, 0x3fff, 6 << 7 | 6),
    (ARC, 0x20c4, 0x3fff, 2 << 7 | 2),
    (ULTRA, 0x20c4, 0x3fff, 18 << 7 | 18),
    (ARC, 0xe48c, 0, 1 << 11),
    // Senza, i programmi dovrebbero aspettare in più dopo certe istruzioni: `eu.rs` conta su questo bit.
    (ARC, 0xe4f4, 0, 1 << 15),
    (ARC, 0xe5f0, 7 << 11, 1 << 3),
    (ARC, 0xe18c, 0, 1 << 9),
    (SMALL, 0xe420, 0, 1 << 3),
    (ULTRA, 0xe49c, 0, 1 << 9),
    (ULTRA, 0xe4f4, 0, 1 << 1),
    (ULTRA, 0xe5f0, 0, 1 << 3),
    // Accende chi calcola soltanto; nelle Arc i suoi quarti non si scambiano il lavoro da soli.
    (XE, 0x14800, 0, 1),
    (ARC, 0x14800, 0, 1 << 1),
];

/// A maschera anche questi, ma li salva il contesto: li scrive la sua prima richiesta.
const CONTEXT: &[Fix] = &[
    (G7, 0x7000, 1, 0),
    (G7 | G8, 0x20c0, 0, 1 << 7),
    (G7 | G8, 0x209c, 0, 1 << 14),
    (G8, 0xe4f0, 0, 1 << 8 | 1 << 5),
    (G8, 0x7300, 0, 1 << 11 | 1 << 4),
    (G8, 0x7000, 1 << 2, 0),
    (G8 | G9, 0x7004, 0, 1 << 6),
    (BDW, 0xe4f4, 0, 1),
    (BDW | BIG9, 0xe184, 0, 1 << 1),
    (BDW, 0x7300, 0, 1 << 5),
    (GT3, 0x7300, 0, 1 << 14),
    (CHV, 0x7018, 0, 1 << 15),
    (BIG9, 0x7014, 0, 1 << 13),
    (BIG9, 0xe194, 0, 1 << 8),
    (G9, 0xe4f0, 0, 1 << 15 | 1 << 8),
    (BXT, 0xe4f0, 0, 1 << 5),
    (G9, 0xe194, 0, 1 << 4 | 1 << 2),
    (G9, 0x7004, 0, 1 << 1),
    (G9, 0xe188, 1 << 3, 0),
    (G9, 0x7300, 0, 1 << 15 | 1 << 5 | 1 << 4),
    (G9, 0xe180, 0, 1 << 13),
    (G9, 0x2580, 1 << 1 | 1, 1 << 2),
    (LOW9, 0x5588, 0, 1 << 9),
    (KBL | CFL | LOW9, 0x7014, 0, 1 << 8),
    (KBL | CFL, 0xe100, 0, 1 << 4),
    (G11, 0xe5f4, 0, 1 << 4),
    (G11, 0xe420, 0, 1 << 4),
    (NEW, 0x2580, 1 << 2, 1 << 1),
    (G11, 0xe18c, 0, 1 << 5),
    (G11, 0xe48c, 0, 1 << 7),
    (EHL, 0x7000, 0, 1 << 15),
    (TGL, 0x7018, 0, 1 << 13),
    (TGL, 0x7300, 0, 1 << 6),
    (TGL, 0x7304, 0, 1 << 9),
];

/// Registri da guardare quando la scheda si ferma, quattro per riga, e chi li ha.
const WATCH: [(u32, [(&str, u32); 4]); 6] = [
    (!0, [("HEAD", 0x2034), ("TAIL", 0x2030), ("CTL", 0x203c), ("ACTHD", 0x2074)]),
    (!0, [("IPEIR", 0x2064), ("IPEHR", 0x2068), ("INSTDONE", 0x206c), ("ESR", 0x20b8)]),
    (G7, [("MODE", 0x229c), ("MI_MODE", 0x209c), ("FAULT", 0x4094), ("ERROR", 0x40a0)]),
    (G8 | G9 | NEW | XE, [("MODE", 0x229c), ("MI_MODE", 0x209c), ("EXECLIST", 0x2234), ("CSB", 0x23a0)]),
    (G8 | G9 | G11, [("FAULT", 0x4094), ("FAULT0", 0x4b10), ("FAULT1", 0x4b14), ("ERROR", 0x40a0)]),
    (TGL | XE, [("FAULT", 0xcec4), ("FAULT0", 0xceb8), ("FAULT1", 0xcebc), ("DONE", 0xcf68)]),
];

/// Accende (o spegne) bit di un registro a maschera.
pub const fn mask(clear: u32, set: u32) -> u32 {
    (clear | set) << 16 | set
}

#[derive(Clone, Copy)]
pub struct Model {
    fam: u32,
    /// Generazione: 7 (anche 7,5), 8, 9 (anche 9,5), 11, 12, o 13 per la 12,5.
    pub ver: u32,
    /// Quanto è grande: 0, 1 o 2 per GT1, GT2 o GT3.
    gt: u32,
    /// Quanto dopo 0x2000 cominciano i registri del motore.
    engine: u32,
}

impl Model {
    /// Dal nome nel catalogo («Coffee Lake GT2»). Cannon Lake non c'è: la sua GPU non è mai uscita accesa.
    pub fn find(name: &str) -> Option<Model> {
        let fam = NAMES.iter().find(|n| name.starts_with(n.0))?.1;
        let ver = match fam {
            IVB | HSW => 7,
            BDW | CHV => 8,
            ICL | EHL => 11,
            TGL => 12,
            ARC | ULTRA => 13,
            _ => 9,
        };
        let more = match name {
            "Broadwell GT3" => GT3,
            "Ivy Bridge GT2" => IV2,
            _ => 0,
        };
        Some(Model { fam: fam | more, ver, gt: name.ends_with("GT2") as u32 | (name.ends_with("GT3") as u32) << 1, engine: 0 })
    }

    /// Quale dei tre chip delle Arc, dal numero PCI: non hanno gli stessi difetti.
    pub fn chip(mut self, device: u16) -> Model {
        self.fam |= match device {
            _ if self.fam != ARC => 0,
            0x5690..=0x5692 | 0x56a0..=0x56a2 | 0x56be..=0x56c0 | 0x56c2 => LARGE,
            0x5696 | 0x5697 | 0x56a3 | 0x56a4 | 0x56b2 | 0x56b3 => 0,
            _ => SMALL,
        };
        self
    }

    pub fn is(self, fam: u32) -> bool {
        self.fam & fam != 0
    }

    pub fn ivy(self) -> bool {
        self.is(IVB)
    }

    pub fn ultra(self) -> bool {
        self.is(ULTRA)
    }

    /// Una scheda a sé, con la sua memoria.
    pub fn card(self) -> bool {
        self.is(ARC)
    }

    /// La scheda può non vedere ciò che la CPU ha solo in cache: tabelle e comandi vanno portati in RAM.
    pub fn apart(self) -> bool {
        self.is(CHV | LOW9 | EHL | ULTRA)
    }

    /// Come una voce delle tabelle dice «presente, con la cache», e «senza»: questa è per lo schermo, che guarda solo
    /// la memoria.
    pub fn cached(self) -> u64 {
        if self.is(ULTRA) { 0x1b } else { 0x83 }
    }

    pub fn bare(self) -> u64 {
        if self.is(ULTRA) { 0x13 } else { 0x1b }
    }

    pub fn mul32(self) -> bool {
        self.is(BDW | BIG9)
    }

    /// Voci della tabella globale, dalla parola GMCH (0x50) della configurazione PCI; la 12,5 ne ha sempre 4 GB.
    pub fn globals(self, gmch: u32) -> u32 {
        match self.ver {
            7 => return (gmch >> 8 & 3) << 18,
            13 => return 1 << 20,
            _ => {}
        }
        let shift = if self.is(CHV) { 8 } else { 6 };
        match gmch >> shift & 3 {
            0 => 0,
            v => (1 << 17) << v,
        }
    }

    /// Codice MOCS per la memoria normale e per quella senza cache.
    pub fn mocs(self) -> [u32; 2] {
        match self.ver {
            // Nella L3 sempre; nella cache del processore decide la voce della tabella.
            7 => [1, 1],
            8 => [0x78, if self.is(CHV) { 0 } else { 0x20 }],
            9 => [2 << 1, 0],
            13 if self.is(ARC) => [3 << 1, 1 << 1],
            13 => [1 << 1, 9 << 1],
            _ => [2 << 1, 3 << 1],
        }
    }

    /// Divisione della cache L3, con la memoria di blocco sempre accesa.
    fn l3(self) -> &'static [(u32, u32)] {
        // Sedici parti l'una a memoria di blocco, registri dei lanci, dati e sola lettura.
        const SPLIT: (u32, u32) = (0xb020, 16 << 21 | 16 << 14 | 1 << 7 | 16 << 1 | 1);
        match self.ver {
            12 => &[(0xb134, 104 << 25 | 16 << 1)],
            11 => &[(0x7034, 64 << 25 | 1 << 10 | 1 << 9 | 32 << 1)],
            7 if self.ivy() => &[(0xb010, 0x73_0000), SPLIT, (0xb024, 0)],
            // Haswell fa le operazioni atomiche nella L3 solo se glielo si dice.
            7 => &[(0xb010, 0x61_0000), SPLIT, (0xb024, 0), (0xb038, 0), (0xe49c, 1 << (16 + 6))],
            _ => &[(0x7034, 48 << 25 | 16 << 1 | 1)],
        }
    }

    /// Registri del contesto da scrivere una volta: (registro, valore).
    pub fn context(self) -> impl Iterator<Item = (u32, u32)> {
        CONTEXT.iter().filter(move |f| self.is(f.0)).map(|f| (f.1, mask(f.2, f.3))).chain(self.l3().iter().copied())
    }
}

/// Unità di calcolo accese, lette dai fusibili.
#[derive(Clone, Copy, Default)]
pub struct Units {
    /// Prima fetta e prima sottofetta che ci sono; alla 12,5 le fette sono da quattro.
    first: (u32, u32),
    /// I quarti di una Arc che ci sono, un bit l'uno: ognuno ha il suo motore di calcolo.
    quarters: u32,
    slices: u32,
    subs: u32,
    pub eus: u32,
    /// Thread di tutta la scheda, e della sottofetta che ne ha meno.
    pub threads: u32,
    pub group: u32,
    /// Ciò che il contesto chiede di tenere acceso (R_PWR_CLK_STATE).
    pub power: u32,
}

/// La scheda e chi la serve.
pub struct Hw<H, R> {
    pub host: H,
    pub io: R,
    pub model: Model,
    /// Dove comincia la tabella globale, tra i registri.
    pub table: u32,
}

impl<H: Host, R: Regs> Hw<H, R> {
    /// La CPU ha scritto lì: se la scheda non guarda nella sua cache, lo porta in RAM.
    pub fn clean(&self, at: usize, len: usize) {
        if self.model.apart() {
            self.host.clean(at, len);
        }
    }

    pub fn until(&self, us: u64, ok: impl Fn(&R) -> bool) -> bool {
        let end = self.host.now_us() + us;
        while !ok(&self.io) {
            if self.host.now_us() > end {
                return ok(&self.io);
            }
            core::hint::spin_loop();
        }
        true
    }

    /// Un registro del motore, scritto come quelli di chi disegna (0x2000): la 12,5 ha un motore che calcola
    /// soltanto, coi suoi. Gli altri registri restano dove sono.
    pub fn own(&self, at: u32) -> u32 {
        at + if at >> 12 == 2 { self.model.engine } else { 0 }
    }

    /// Scrive una voce della tabella globale; `v` è fatta come quelle di `Pages`. Alla 7ª è di una parola
    /// sola: ciò che passa i 4 GB sta nei bit 4..11, e ogni famiglia dice a modo suo «con la cache». Alla 12,5
    /// la memoria della scheda è il bit 1, e l'indice della cache sta in cima.
    pub fn put(&mut self, i: u32, v: u64) {
        let (mut lo, mut hi) = (v as u32 & !0xfff | 1, (v >> 32) as u32);
        match self.model {
            m if m.ver == 7 => {
                let how = if v & 0xfff == m.cached() { 2 } else { m.ivy() as u32 };
                return self.io.w32(self.table + 4 * i, lo | hi << 4 | how << 1);
            }
            m if m.is(ARC) => lo |= ((v & LOCAL) >> 10) as u32,
            m if m.is(ULTRA) => hi |= (v as u32 >> 3 & 3) << 20,
            _ => {}
        }
        self.io.w32(self.table + 8 * i + 4, hi);
        self.io.w32(self.table + 8 * i, lo);
    }

    /// L'indirizzo in una voce della tabella globale.
    pub fn entry(&self, i: u32) -> u64 {
        let r = |at| self.io.r32(self.table + at) as u64;
        let (lo, hi) = match self.model {
            m if m.ver == 7 => (r(4 * i), r(4 * i) >> 4 & if m.ivy() { 0xff } else { 0x7f }),
            _ => (r(8 * i), r(8 * i + 4) & 0x7f),
        };
        lo & !0xfff | hi << 32
    }

    /// Le voci scritte nella tabella globale valgono da qui in poi.
    pub fn flush(&mut self) {
        self.io.w32(0x10_1008, 1);
        self.io.r32(0x10_1008);
    }

    /// Spegne la copia compressa dello schermo che il firmware può avere acceso: chi la mostra non si
    /// accorge di ciò che nello schermo scrive la scheda.
    pub fn plain(&mut self) {
        let v = if self.model.is(CHV) { 0 } else { self.io.r32(0x43208) };
        if v >> 31 != 0 {
            self.io.w32(0x43208, v & !(1 << 31));
        }
    }

    fn rouse(&mut self, ask: u32, ack: u32) -> bool {
        self.io.w32(ask, mask(0, 1));
        let up = self.until(50_000, |r| r.r32(ack) & 1 != 0);
        if self.model.ver == 7 {
            // Risponde prima di avere svegliato tutto.
            self.until(500, |r| r.r32(0x13805c) & 7 == 0);
        }
        up
    }

    /// Sveglia la scheda e non la lascia più dormire: solo da sveglia i registri rispondono.
    pub fn wake(&mut self) -> Result<(), Error> {
        // Ivy Bridge ha due richieste: quella nuova va solo se il firmware l'ha accesa, e si sa solo da svegli.
        let old = self.model.ivy() && {
            self.io.w32(0xa18c, 0);
            self.io.r32(0xa180);
            self.rouse(0xa188, 0x130040);
            self.io.r32(0xa180) & 1 << 5 == 0
        };
        let parts: &[(u32, u32)] = match self.model {
            _ if old => &[(0xa18c, 0x130090)],
            m if m.is(IVB) => &[(0xa188, 0x130040)],
            m if m.is(HSW | BDW) => &[(0xa188, 0x130044)],
            m if m.is(CHV) => &[(0x1300b0, 0x1300b4), (0x1300b8, 0x1300bc)],
            m if m.is(G9) => &[(0xa278, 0xd84), (0xa188, 0x130044), (0xa270, 0xd88)],
            m if m.is(ULTRA) => &[(0xa278, 0xd84), (0xa188, 0xdfc)],
            _ => &[(0xa278, 0xd84), (0xa188, 0x130044)],
        };
        for &(ask, ack) in parts {
            // La richiesta si può scontrare con un risveglio che la scheda fa da sé: si riprova.
            let up = (0..3).any(|_| {
                self.io.w32(ask, mask(0xffff, 0));
                self.until(10_000, |r| r.r32(ack) & 1 == 0);
                self.rouse(ask, ack)
            });
            if !up {
                self.io.note(format_args!("non si sveglia ({ask:#x})"));
                return Err(Error::Lost);
            }
        }
        // Niente riposo profondo.
        if self.model.ver > 8 {
            self.io.w32(0xa210, 0);
        }
        self.io.w32(0xa090, 0);
        self.io.w32(0xa094, 0);
        // La frequenza la chiede il driver.
        let how = if self.model.ver == 13 { 0 } else { ((self.model.ver < 11) as u32) << 11 | 1 << 8 | 1 << 7 | 2 << 3 | 2 };
        self.io.w32(0xa024, how | 2 << 9);
        Ok(())
    }

    pub fn units(&mut self) -> Units {
        let (m, r) = (self.model, |at| self.io.r32(at));
        if m.ver == 7 {
            // Ivy Bridge non dice quante unità ha: sono quelle del nome.
            let (subs, each, threads) = match m.gt {
                0 if m.ivy() => (1, 6, 6),
                _ if m.ivy() => (2, 8, 8),
                gt => (1 << gt, [10, 8, 6, 10][r(0x911c) as usize >> 16 & 3], 7),
            };
            return Units { subs, eus: subs * each, threads: subs * each * threads, group: 64.min(each * threads), ..Units::default() };
        }
        if m.ver == 13 {
            // Chi disegna e chi calcola hanno le loro sottofette; le EU sono le stesse per tutte, un bit ogni due.
            let (draw, eus) = (r(0x913c), 2 * (r(0x9134) as u8).count_ones());
            let work = if r(0x9144) == 0 { draw } else { r(0x9144) };
            let (all, subs) = (draw | work, work.count_ones());
            let quarters = (0..4).filter(|q| all >> (8 * q) & 0xff != 0).map(|q| 1 << q).sum();
            let first = all.trailing_zeros() & 31;
            self.model.engine = [0x18000, 0x1a000, 0x1c000, 0x24000][first as usize / 8];
            return Units { first: (first / 4, first % 4), quarters, subs, eus: subs * eus, threads: subs * eus * 8, group: 128.min(eus * 8), ..Units::default() };
        }
        // EU accese di ogni sottofetta, un bit l'una; alla 12ª uno ogni due.
        let mut on = [[0u8; 8]; 3];
        if m.is(CHV) {
            let f = r(0x182168);
            (0..2).filter(|s| f >> (10 + s) & 1 == 0).for_each(|s| on[0][s] = !(f >> (16 + 8 * s)) as u8);
        } else if m.ver > 9 {
            // La 11ª dice quelle che mancano, la 12ª quelle che ci sono.
            let off = if m.ver == 12 { !r(0x913c) } else { r(0x913c) };
            let n = if m.is(EHL) { 4 } else if m.ver == 12 { 6 } else { 8 };
            (0..n).filter(|s| off >> s & 1 == 0).for_each(|s| on[0][s] = !r(0x9134) as u8);
        } else {
            let f = r(0x9120);
            let (first, n, step) = if m.ver == 8 { (21, 3, 24) } else { (20, if m.is(LOW9) { 3 } else { 4 }, 32) };
            for i in (0..if m.is(LOW9) { 1 } else { 3 }).filter(|i| f >> (25 + i) & 1 == 1) {
                for s in (0..n).filter(|s| f >> (first + s) & 1 == 0) {
                    let bit = step * i + 8 * s;
                    on[i][s] = !(r(0x9134 + 4 * (bit as u32 / 32)) >> (bit % 32)) as u8;
                }
            }
        }
        let mut u = Units { group: 64, ..Units::default() };
        let each = if m.is(LOW9) { 6 } else { 7 };
        for (i, s) in on.iter().enumerate() {
            u.slices += s.iter().any(|e| *e != 0) as u32;
            for (j, e) in s.iter().enumerate().filter(|(_, e)| **e != 0) {
                if u.subs == 0 {
                    u.first = (i as u32, j as u32);
                }
                let eus = e.count_ones() << (m.ver == 12) as u32;
                u.subs += 1;
                u.eus += eus;
                u.group = u.group.min(eus * each);
            }
        }
        u.threads = u.eus * each;
        // Tutto acceso: dalla 9ª in poi bisogna dirlo. La 11ª si conta come due mezze fette.
        u.power = match m.ver {
            8 => 0,
            11 => 1 << 18 | 2 << 12,
            12 => 1 << 18 | 1 << 12,
            _ if m.is(LOW9) && u.subs > 1 => 1 << 11 | u.subs << 8,
            _ if u.slices > 1 => 1 << 18 | u.slices << 15,
            _ => 0,
        };
        if m.ver > 8 {
            u.power |= 1 << 31 | if m.ver < 12 { 8 << 4 | 8 } else { 0 };
        }
        u
    }

    /// Ferma il motore grafico e lo riporta a com'era all'accensione; lo schermo non se ne accorge.
    pub fn reset(&mut self) -> bool {
        let (stop, how, ready) = (self.own(0x209c), self.own(0x229c), self.own(0x20d0));
        self.io.w32(stop, mask(0, 1 << 8));
        if self.model.is(NEW | ARC) {
            // Anche chi legge i comandi in anticipo (Wa_22011802037).
            self.io.w32(how, mask(0, 1 << 10));
        }
        self.until(1_000, |r| r.r32(stop) & 1 << 9 != 0);
        // Poi i risvegli che il motore ha chiesto e non ha ancora avuto.
        let v = if self.model.is(NEW | ARC) { self.io.r32(0x8000) } else { 0 };
        let parts = (v & v >> 16) >> 9 & 0x1f;
        if parts != 0 {
            self.until(1, |_| false);
            self.until(5_000, |r| r.r32(0xa2a0) & parts == parts);
            self.until(1, |_| false);
        }
        // Pronto? Dopo un errore grave non lo dice mai: si toglie l'errore e si va avanti lo stesso.
        if self.model.ver == 7 {
            // Non glielo si può chiedere.
        } else if self.io.r32(ready) & 4 != 0 {
            self.io.w32(ready, mask(0, 4));
            self.until(700, |r| r.r32(ready) & 4 == 0);
        } else {
            self.io.w32(ready, mask(0, 1));
            self.until(700, |r| r.r32(ready) & 2 != 0);
        }
        // Solo il motore grafico, o tutta la scheda. Due volte: la prima può dirsi finita troppo presto.
        let ok = [2, 1].iter().any(|&what| {
            (0..2).all(|_| {
                self.io.w32(0x941c, what);
                self.until(2_000, |r| r.r32(0x941c) & what == 0)
            })
        });
        self.until(50, |_| false);
        if self.model.ver > 7 {
            self.io.w32(ready, mask(1, 0));
        }
        if !ok {
            self.io.note(format_args!("non si riavvia"));
        }
        ok
    }

    /// Alla 12,5 molti registri hanno una copia per ogni pezzo della scheda: da qui in poi si legge da un pezzo che
    /// c'è, e si scrive in tutti. Quale pezzo, lo dice l'indirizzo.
    fn steer(&mut self, u: &Units, at: u32) {
        // Prima fetta di memoria, e il suo primo banco di cache L3.
        let (part, bank) = ((self.io.r32(0x9118) & 0xf).trailing_zeros() & 3, self.io.r32(0x9114) >> 4 & 1 ^ 1);
        let (group, one) = match (at >> 8, self.model.is(ARC)) {
            (0xb0..=0xb3, true) => (2 * part, 0),
            (0xb1..=0xb3, false) => (part, 2 * bank),
            (0xe9, true) => (part, 0),
            (0x87 | 0xb0 | 0xcf, _) => (0, 0),
            _ => u.first,
        };
        let (pick, v) = if self.model.is(ARC) { (0xfdc, group << 27 | one << 24) } else { (0xfd4, group << 8 | one) };
        self.io.w32(pick, 1 << 31 | v);
    }

    /// Rimette ciò che il riavvio ha tolto: correzioni, tabelle delle cache, modo del motore.
    pub fn prepare(&mut self, u: &Units, status: u32) {
        let m = self.model;
        if m.is(ULTRA) {
            // Nei Core Ultra le copie le sceglie anche il firmware: a turno.
            self.until(100, |r| r.r32(0xfd0) & 1 == 1);
        } else if m.is(ARC) {
            self.io.w32(0xfd0, 2 << 24);
            self.io.w32(0xfd8, 2 << 24);
        }
        // Un registro che ogni sottofetta ha per sé si legge dalla prima che c'è.
        let (shift, slices, subs) = if m.is(NEW) { (27, 0xf, 7) } else { (26, 3, 3) };
        let steer = (G9 | NEW, 0xfdc, slices << shift | subs << 24, u.first.0 << shift | u.first.1 << 24);
        for &(_, at, clear, set) in [steer].iter().chain(CHIP).filter(|f| m.is(f.0)) {
            if m.ver == 13 {
                self.steer(u, at);
            }
            let v = self.io.r32(at) & !clear | set;
            self.io.w32(at, v);
            let now = self.io.r32(at);
            // Un firmware può tenersi il risparmio di corrente: non è un errore.
            if now & (clear | set) != set && at != 0x9424 {
                self.io.note(format_args!("registro {at:#x}: {now:#x} invece di {v:#x}"));
            }
        }
        for f in ENGINE.iter().filter(|f| m.is(f.0)) {
            self.io.w32(self.own(f.1), mask(f.2, f.3));
        }
        if m.is(ARC) {
            // Tutti i quarti lavorano per il nostro motore: quello del primo che c'è.
            let ours = u.quarters.trailing_zeros();
            let list = (0..4).map(|q| if u.quarters >> q & 1 == 1 { ours } else { 7 } << (3 * q)).sum();
            self.io.w32(0x14804, mask(0xfff, list));
        }
        // Niente interruzioni, e nessun errore di prima.
        self.io.w32(self.own(0x2098), !0);
        self.io.w32(self.own(0x20a8), !0);
        self.io.w32(if m.ver > 11 { 0xcec4 } else { 0x4094 }, 0);
        if m.ver == 7 {
            return;
        }
        // PAT: come le voci delle tabelle usano la cache.
        if m.ver > 11 {
            let pat: &[u32] = if m.is(ULTRA) { &[0, 4, 12, 2, 3] } else { &[3, 1, 2, 0, 3, 3, 3, 3] };
            for (i, v) in (0..).zip(pat) {
                self.io.w32(0x4800 + 4 * i, *v);
            }
        } else if m.ver == 11 {
            for (i, v) in [0x07, 0x09, 0x03, 0, 0x0b, 0x1b, 0x2b, 0x3b].into_iter().enumerate() {
                self.io.w32(0x40e0 + 4 * i as u32, v);
            }
        } else {
            let pat = match m {
                _ if m.is(CHV | LOW9) => [0x0000_0040, 0x4040_4040],
                _ if m.is(BDW) => [0x000a_0907, 0x3b2b_1b0b],
                _ => [0x0003_0907, 0x3b2b_1b0b],
            };
            self.io.w32(0x40e0, pat[0]);
            self.io.w32(0x40e4, pat[1]);
        }
        if m.ver < 12 {
            self.io.w32(0x4dd4, if m.is(CHV | LOW9) { 0x5ff1_01ff } else { 0x67f1_427f });
            self.io.w32(0x4024, 0);
        }
        // MOCS: 0 (3 dalla 11ª) senza cache, 2 con la cache, le altre come dice la tabella delle pagine;
        // alla 12ª come la 2, salvo quelle che la scheda usa per conto suo. Alla 12,5 ne bastano due, e solo i Core
        // Ultra ne hanno anche per la cache fuori dalla scheda.
        if m.ver > 8 {
            let entry = |i: u32| match i {
                1 if m.is(ARC) => (0, 0xd0),
                9 if m.is(ULTRA) => (0x10c, 0x50),
                _ if m.ver == 13 => (0x100, 0xb0),
                3 | 51 if m.ver == 12 => (0x05, 0x10),
                49 | 61 if m.ver == 12 => (0x05, 0x30),
                50 | 60 | 62 | 63 if m.ver == 12 => (0x37, 0x10),
                _ if m.ver == 12 => (0x37, 0x30),
                0 => (if m.ver == 11 { 0x05 } else { 0x09 }, 0x10),
                2 => (if m.ver == 11 { 0x37 } else if m.is(LOW9) { 0x39 } else { 0x3b }, 0x30),
                3 if m.ver == 11 => (0x05, 0x10),
                62 if m.ver == 11 => (0x37, 0x10),
                63 if !m.is(LOW9) => (0x37, 0x10),
                _ => (if m.ver == 11 { 0 } else { 0x30 }, 0x30),
            };
            let rows = if m.is(ULTRA) { 16 } else { 64 };
            for i in 0..if m.is(ARC) { 0 } else { rows } {
                self.io.w32(if m.ver > 11 { 0x4000 } else { 0xc800 } + 4 * i, entry(i).0);
            }
            for i in 0..rows / 2 {
                self.io.w32(0xb020 + 4 * i, entry(2 * i).1 | entry(2 * i + 1).1 << 16);
            }
        }
        if m.is(ULTRA) {
            self.io.w32(0xfd0, 1);
        }
        // Il motore prende liste di contesti.
        let how = if m.ver > 9 { mask(1 << 10, 1 << 3) } else { mask(0, 1 << 15) };
        for (at, v) in [(0x229c, how), (0x209c, mask(1 << 8, 0)), (0x2080, status), (0x20b4, !0), (0x20b0, !0), (0x20b4, !1)] {
            self.io.w32(self.own(at), v);
        }
    }

    /// La memoria di una Arc: dove finisce, e il pezzo del driver, il primo dopo `busy` in cui la CPU arriva.
    pub fn memory(&mut self, busy: u64, bytes: usize) -> Option<(u64, Dma)> {
        // In cima ci sono le tabelle della sua compressione, e sotto ciò che si è tenuto il firmware.
        let tables = (self.io.r32(0x4910) as u64 >> 8) << 16;
        let kept = (self.io.r32(0x10_80c4) as u64) << 32 | self.io.r32(0x10_80c0) as u64 & !(BIG - 1);
        let end = tables.min(kept) / BIG * BIG;
        let at = if busy > end { 0 } else { busy.next_multiple_of(BIG) };
        let ready = self.io.r32(0x10_1010) & 1 << 7 != 0 && at + (bytes as u64) < end;
        let cpu = if ready { self.io.reach(at, bytes) } else { None };
        if cpu.is_none() {
            self.io.note(format_args!("memoria in un posto inatteso (fino a {end:#x}, lo schermo a {busy:#x})"));
        }
        // SAFETY: `reach` mostra quel pezzo finché c'è la scheda, e da qui è solo del driver.
        cpu.map(|cpu| (end, unsafe { Dma::new(cpu, bytes, at) }))
    }

    /// Accende l'anello della 7ª, vuoto: da lì in poi la scheda legge fin dove dice TAIL (0x2030).
    pub fn start(&mut self, status: u32, ring: u32) -> bool {
        // Da pieno a vuoto, poi spento, poi da capo.
        let end = self.io.r32(0x2030);
        for (at, v) in [(0x2034, end), (0x203c, 0), (0x2034, 0), (0x2030, 0), (0x4080, status)] {
            self.io.w32(at, v);
            self.io.r32(at);
        }
        // Dimentica dov'era la pagina di stato.
        self.io.w32(0x20c0, mask(0, 1 << 9 | 1 << 5));
        self.until(2_000, |r| r.r32(0x20c0) & 1 << 5 == 0);
        self.io.r32(0x2034);
        self.io.w32(0x2038, ring);
        // La testa può non andare a zero subito.
        let ok = (0..50).any(|_| {
            self.io.w32(0x2034, 0);
            self.until(1_000, |r| r.r32(0x2034) == 0)
        });
        self.io.w32(0x2030, 0);
        // Una pagina, valido.
        self.io.w32(0x203c, 1);
        let ok = ok && self.until(5_000, |r| r.r32(0x203c) & 1 != 0);
        self.io.w32(0x209c, mask(1 << 8, 0));
        self.io.r32(0x209c);
        if !ok {
            self.io.note(format_args!("l'anello non parte"));
        }
        ok
    }

    /// Picosecondi di un tic dell'orologio dei comandi.
    pub fn tick_ps(&self) -> u32 {
        let r = |at| self.io.r32(at);
        let hz = if self.model.ver < 9 {
            12_500_000
        } else if r(0xa26c) & 1 == 1 {
            let v = r(0x44074);
            ((v & 0x3ff) + 1) * 1_000_000 + 1_000_000 / ((v >> 12 & 0xf) + 1)
        } else if self.model.ver > 9 {
            let v = r(0xd00);
            [24_000_000, 19_200_000, 38_400_000, 25_000_000][v as usize >> 3 & 3] >> (3 - (v >> 1 & 3))
        } else {
            (if self.model.is(LOW9) { 19_200_000 } else { 24_000_000 }) >> (3 - (r(0xa26c) >> 1 & 3))
        };
        (1_000_000_000_000 / hz as u64) as u32
    }

    /// Ciò che si scrive in 0xa008 per la frequenza più bassa e per la più alta; zero = resta quella
    /// del firmware (Cherry Trail la chiede per un'altra strada).
    pub fn speeds(&self) -> [u32; 2] {
        let m = self.model;
        let (caps, at) = match m {
            _ if m.is(CHV) => return [0; 2],
            _ if m.is(ULTRA) => {
                let caps = self.io.r32(0x138000);
                return [16, 0].map(|s| (caps >> s & 0x1ff) << 23);
            }
            _ if m.is(LOW9) => (self.io.r32(0x138170), [0, 16]),
            _ => (self.io.r32(0x145998), [16, 0]),
        };
        at.map(|s| (caps >> s & 0xff) * if m.is(G7 | BDW | LOW9) { 1 } else { 3 } << if m.ivy() { 25 } else if m.ver < 9 { 24 } else { 23 })
    }

    /// Scrive nel registro di avvio in che stato è rimasta.
    pub fn tell(&self) {
        for (_, w) in WATCH.iter().filter(|w| self.model.is(w.0)) {
            let [(a, x), (b, y), (c, z), (d, t)] = w.map(|(name, at)| (name, self.io.r32(self.own(at))));
            self.io.note(format_args!("{a} {x:#x}, {b} {y:#x}, {c} {z:#x}, {d} {t:#x}"));
        }
    }
}
