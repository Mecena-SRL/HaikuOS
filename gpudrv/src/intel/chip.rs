//! Ciò che cambia da una scheda Intel all'altra, e come si accende. Registri, valori e ordine sono
//! quelli di i915 (Linux, `drivers/gpu/drm/i915`, Copyright © Intel Corporation, licenza MIT).
//!
//! Per ora la scheda resta sveglia: il riposo profondo (RC6) arriva con le prove su quella vera.

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;

use super::Regs;

/// Famiglie, un bit l'una.
const BDW: u16 = 1; // Broadwell
const CHV: u16 = 1 << 1; // Cherry Trail
const SKL: u16 = 1 << 2; // Skylake
const BXT: u16 = 1 << 3; // Apollo Lake
const KBL: u16 = 1 << 4; // Kaby Lake
const GLK: u16 = 1 << 5; // Gemini Lake
const CFL: u16 = 1 << 6; // Coffee e Comet Lake
const ICL: u16 = 1 << 7; // Ice Lake
const EHL: u16 = 1 << 8; // Elkhart e Jasper Lake
const TGL: u16 = 1 << 9; // Tiger, Rocket, Alder e Raptor Lake
/// In più, solo Broadwell GT3.
const GT3: u16 = 1 << 10;

const G8: u16 = BDW | CHV;
const BIG9: u16 = SKL | KBL | CFL;
const LOW9: u16 = BXT | GLK;
const G9: u16 = BIG9 | LOW9;
const G11: u16 = ICL | EHL;
/// Dalla 11ª in poi.
const NEW: u16 = G11 | TGL;

/// Come cominciano i nomi nel catalogo.
const NAMES: [(&str, u16); 14] = [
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
];

/// Una correzione ai difetti di alcune famiglie: quali, registro, bit da spegnere, bit da accendere.
type Fix = (u16, u32, u32, u32);

const CREDITS: u32 = 0x1f << 19 | 0x1f << 14;

const CHIP: &[Fix] = &[
    (BDW, 0x4090, 0, 1 << 6),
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
];

/// Registri a maschera: i 16 bit alti di ciò che si scrive dicono quali dei bassi cambiano.
const ENGINE: &[Fix] = &[
    (G8, 0x2050, 0, 1 << 12),
    (G9 | NEW, 0x20e0, 0, 1 << 14),
    (BXT, 0x20e4, 0, 1 << 10),
    (G9, 0x20d4, 0, 1 << 2),
    (G11, 0x20d4, 0, 1 << 7),
    (G11, 0x2090, 0, 1 << 5),
    (NEW, 0x20ec, 0, 1 << 1),
    (NEW, 0xe18c, 0, 1),
    (TGL, 0x2050, 0, 1 << 12 | 1 << 7),
    (TGL, 0xe18c, 0, 1 << 15),
    (TGL, 0xe48c, 0, 1 << 9),
    (TGL, 0xe4f4, 0, 1 << 14 | 1 << 8),
    // Il motore legge e scrive senza cache: riga 3 della tabella MOCS.
    (TGL, 0x20c4, 0x3fff, 6 << 7 | 6),
];

/// A maschera anche questi, ma li salva il contesto: li scrive la sua prima richiesta.
const CONTEXT: &[Fix] = &[
    (G8, 0x20c0, 0, 1 << 7),
    (G8, 0x209c, 0, 1 << 14),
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

/// Registri da guardare quando la scheda si ferma; gli ultimi quattro la 12ª li ha altrove.
const WATCH: [(&str, u32); 20] = [
    ("HEAD", 0x2034),
    ("TAIL", 0x2030),
    ("CTL", 0x203c),
    ("ACTHD", 0x2074),
    ("IPEIR", 0x2064),
    ("IPEHR", 0x2068),
    ("INSTDONE", 0x206c),
    ("ESR", 0x20b8),
    ("MODE", 0x229c),
    ("MI_MODE", 0x209c),
    ("EXECLIST", 0x2234),
    ("CSB", 0x23a0),
    ("FAULT", 0x4094),
    ("FAULT0", 0x4b10),
    ("FAULT1", 0x4b14),
    ("ERROR", 0x40a0),
    ("FAULT", 0xcec4),
    ("FAULT0", 0xceb8),
    ("FAULT1", 0xcebc),
    ("DONE", 0xcf68),
];

/// Accende (o spegne) bit di un registro a maschera.
pub const fn mask(clear: u32, set: u32) -> u32 {
    (clear | set) << 16 | set
}

#[derive(Clone, Copy)]
pub struct Model {
    fam: u16,
    /// Generazione: 8, 9 (anche 9,5), 11 o 12.
    pub ver: u32,
}

impl Model {
    /// Dal nome nel catalogo («Coffee Lake GT2»). Cannon Lake non c'è: la sua GPU non è mai uscita accesa.
    pub fn find(name: &str) -> Option<Model> {
        let fam = NAMES.iter().find(|n| name.starts_with(n.0))?.1;
        let ver = if fam & G8 != 0 { 8 } else if fam & G9 != 0 { 9 } else if fam & G11 != 0 { 11 } else { 12 };
        Some(Model { fam: fam | if name == "Broadwell GT3" { GT3 } else { 0 }, ver })
    }

    fn is(self, fam: u16) -> bool {
        self.fam & fam != 0
    }

    /// La scheda può non vedere ciò che la CPU ha solo in cache: tabelle e comandi vanno portati in RAM.
    pub fn apart(self) -> bool {
        self.is(CHV | LOW9 | EHL)
    }

    pub fn mul32(self) -> bool {
        self.is(BDW | BIG9)
    }

    /// Voci della tabella globale, dalla parola GMCH (0x50) della configurazione PCI.
    pub fn globals(self, gmch: u32) -> u32 {
        let shift = if self.is(CHV) { 8 } else { 6 };
        match gmch >> shift & 3 {
            0 => 0,
            v => (1 << 17) << v,
        }
    }

    /// Codice MOCS per la memoria normale e per quella senza cache.
    pub fn mocs(self) -> [u32; 2] {
        match self.ver {
            8 => [0x78, if self.is(CHV) { 0 } else { 0x20 }],
            9 => [2 << 1, 0],
            _ => [2 << 1, 3 << 1],
        }
    }

    /// Divisione della cache L3: registro e valore, con la memoria di blocco sempre accesa.
    fn l3(self) -> (u32, u32) {
        match self.ver {
            12 => (0xb134, 104 << 25 | 16 << 1),
            11 => (0x7034, 64 << 25 | 1 << 10 | 1 << 9 | 32 << 1),
            _ => (0x7034, 48 << 25 | 16 << 1 | 1),
        }
    }

    /// Registri del contesto da scrivere una volta: (registro, valore).
    pub fn context(self) -> impl Iterator<Item = (u32, u32)> {
        CONTEXT.iter().filter(move |f| self.is(f.0)).map(|f| (f.1, mask(f.2, f.3))).chain([self.l3()])
    }
}

/// Unità di calcolo accese, lette dai fusibili.
#[derive(Clone, Copy, Default)]
pub struct Units {
    /// Prima fetta e prima sottofetta che ci sono.
    first: (u32, u32),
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

    /// Sveglia la scheda e non la lascia più dormire: solo da sveglia i registri rispondono.
    pub fn wake(&mut self) -> Result<(), Error> {
        let parts: &[(u32, u32)] = match self.model {
            m if m.is(BDW) => &[(0xa188, 0x130044)],
            m if m.is(CHV) => &[(0x1300b0, 0x1300b4), (0x1300b8, 0x1300bc)],
            m if m.is(G9) => &[(0xa278, 0xd84), (0xa188, 0x130044), (0xa270, 0xd88)],
            _ => &[(0xa278, 0xd84), (0xa188, 0x130044)],
        };
        for &(ask, ack) in parts {
            // La richiesta si può scontrare con un risveglio che la scheda fa da sé: si riprova.
            let up = (0..3).any(|_| {
                self.io.w32(ask, mask(0xffff, 0));
                self.until(10_000, |r| r.r32(ack) & 1 == 0);
                self.io.w32(ask, mask(0, 1));
                self.until(50_000, |r| r.r32(ack) & 1 != 0)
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
        self.io.w32(0xa024, ((self.model.ver < 11) as u32) << 11 | 2 << 9 | 1 << 8 | 1 << 7 | 2 << 3 | 2);
        Ok(())
    }

    pub fn units(&self) -> Units {
        let (m, r) = (self.model, |at| self.io.r32(at));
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
        self.io.w32(0x209c, mask(0, 1 << 8));
        if self.model.is(NEW) {
            // Anche chi legge i comandi in anticipo (Wa_22011802037).
            self.io.w32(0x229c, mask(0, 1 << 10));
        }
        self.until(1_000, |r| r.r32(0x209c) & 1 << 9 != 0);
        // Poi i risvegli che il motore ha chiesto e non ha ancora avuto.
        let v = if self.model.is(NEW) { self.io.r32(0x8000) } else { 0 };
        let parts = (v & v >> 16) >> 9 & 0x1f;
        if parts != 0 {
            self.until(1, |_| false);
            self.until(5_000, |r| r.r32(0xa2a0) & parts == parts);
            self.until(1, |_| false);
        }
        // Pronto? Dopo un errore grave non lo dice mai: si toglie l'errore e si va avanti lo stesso.
        if self.io.r32(0x20d0) & 4 != 0 {
            self.io.w32(0x20d0, mask(0, 4));
            self.until(700, |r| r.r32(0x20d0) & 4 == 0);
        } else {
            self.io.w32(0x20d0, mask(0, 1));
            self.until(700, |r| r.r32(0x20d0) & 2 != 0);
        }
        // Solo il motore grafico, o tutta la scheda. Due volte: la prima può dirsi finita troppo presto.
        let ok = [2, 1].iter().any(|&what| {
            (0..2).all(|_| {
                self.io.w32(0x941c, what);
                self.until(2_000, |r| r.r32(0x941c) & what == 0)
            })
        });
        self.until(50, |_| false);
        self.io.w32(0x20d0, mask(1, 0));
        if !ok {
            self.io.note(format_args!("non si riavvia"));
        }
        ok
    }

    /// Rimette ciò che il riavvio ha tolto: correzioni, tabelle delle cache, modo del motore.
    pub fn prepare(&mut self, u: &Units, status: u32) {
        let m = self.model;
        // Un registro che ogni sottofetta ha per sé si legge dalla prima che c'è.
        let (shift, slices, subs) = if m.is(NEW) { (27, 0xf, 7) } else { (26, 3, 3) };
        let steer = (G9 | NEW, 0xfdc, slices << shift | subs << 24, u.first.0 << shift | u.first.1 << 24);
        for &(_, at, clear, set) in [steer].iter().chain(CHIP).filter(|f| m.is(f.0)) {
            let v = self.io.r32(at) & !clear | set;
            self.io.w32(at, v);
            let now = self.io.r32(at);
            // Un firmware può tenersi il risparmio di corrente: non è un errore.
            if now & (clear | set) != set && at != 0x9424 {
                self.io.note(format_args!("registro {at:#x}: {now:#x} invece di {v:#x}"));
            }
        }
        for f in ENGINE.iter().filter(|f| m.is(f.0)) {
            self.io.w32(f.1, mask(f.2, f.3));
        }
        // PAT: come le voci delle tabelle usano la cache.
        if m.ver == 12 {
            for (i, v) in [3, 1, 2, 0, 3, 3, 3, 3].into_iter().enumerate() {
                self.io.w32(0x4800 + 4 * i as u32, v);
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
        // alla 12ª come la 2, salvo quelle che la scheda usa per conto suo.
        if m.ver > 8 {
            let entry = |i: u32| match i {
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
            for i in 0..64 {
                self.io.w32(if m.ver == 12 { 0x4000 } else { 0xc800 } + 4 * i, entry(i).0);
            }
            for i in 0..32 {
                self.io.w32(0xb020 + 4 * i, entry(2 * i).1 | entry(2 * i + 1).1 << 16);
            }
        }
        // Il motore prende liste di contesti e non manda interruzioni.
        self.io.w32(0x2098, !0);
        self.io.w32(0x20a8, !0);
        self.io.w32(0x229c, if m.is(NEW) { mask(1 << 10, 1 << 3) } else { mask(0, 1 << 15) });
        self.io.w32(0x209c, mask(1 << 8, 0));
        self.io.w32(0x2080, status);
        self.io.w32(0x20b4, !0);
        self.io.w32(0x20b0, !0);
        self.io.w32(0x20b4, !1);
        self.io.w32(if m.ver == 12 { 0xcec4 } else { 0x4094 }, 0);
    }

    /// Picosecondi di un tic dell'orologio dei comandi.
    pub fn tick_ps(&self) -> u32 {
        let r = |at| self.io.r32(at);
        let hz = if self.model.ver == 8 {
            12_500_000
        } else if r(0xa26c) & 1 == 1 {
            let v = r(0x44074);
            ((v & 0x3ff) + 1) * 1_000_000 + 1_000_000 / ((v >> 12 & 0xf) + 1)
        } else if self.model.is(NEW) {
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
            _ if m.is(LOW9) => (self.io.r32(0x138170), [0, 16]),
            _ => (self.io.r32(0x145998), [16, 0]),
        };
        at.map(|s| (caps >> s & 0xff) * if m.is(BDW | LOW9) { 1 } else { 3 } << if m.ver == 8 { 24 } else { 23 })
    }

    /// Scrive nel registro di avvio in che stato è rimasta.
    pub fn tell(&self) {
        let last = if self.model.ver == 12 { &WATCH[16..] } else { &WATCH[12..16] };
        for w in WATCH[..12].chunks(4).chain([last]) {
            let v = |i: usize| (w[i].0, self.io.r32(w[i].1));
            let ((a, x), (b, y), (c, z), (d, t)) = (v(0), v(1), v(2), v(3));
            self.io.note(format_args!("{a} {x:#x}, {b} {y:#x}, {c} {z:#x}, {d} {t:#x}"));
        }
    }
}
