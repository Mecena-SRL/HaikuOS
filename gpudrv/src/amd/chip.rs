//! Ciò che cambia da una Navi all'altra, e come si accende e si spegne il motore di calcolo. Registri,
//! valori e ordine sono quelli di amdgpu (Linux, `drivers/gpu/drm/amd/amdgpu`: `gfx_v10_0.c`,
//! `gfxhub_v2_0.c`, `mmhub_v2_0.c`, `gmc_v10_0.c`, `hdp_v5_0.c`, `nbio_v2_3.c`,
//! `amdgpu_amdkfd_gfx_v10.c`; Copyright © Advanced Micro Devices, Inc., licenza MIT).
//!
//! I registri si contano a parole, dal primo del BAR 5. Per ora la frequenza resta quella che dà il
//! firmware della scheda: chiederne un'altra arriva con le prove su quella vera.

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;

use super::Regs;

/// Famiglie, un bit l'una.
const NV10: u8 = 1; // Radeon RX 5600 e 5700
const NV12: u8 = 2; // Radeon Pro 5600M
const NV14: u8 = 4; // Radeon RX 5500, Radeon Pro 5300M e 5500M
const ALL: u8 = NV10 | NV12 | NV14;

/// Le regolazioni di fabbrica: famiglie, registro, bit che cambiano, valore.
const GOLDEN: [(u8, u32, u32, u32); 67] = [
    (NV10 | NV14, 0x2264, 0x7ff, 0x1fe), (NV12, 0x2264, 0x7fff, 0x1fe), (NV12, 0x22cc, !0, 0x842a_4c02),
    (ALL, 0x22d0, !0, 0x800), (NV10 | NV14, 0x22dc, 0x800, 0x800), (NV12, 0x22dc, 0x820, 0x820),
    (ALL, 0x22fc, 0x3fff_ffff, 0x800_0009), (NV10 | NV14, 0x22fd, 0x40_0000, 0x40_0000), (NV12, 0x22fd, !0, 0x444_0000),
    (NV10, 0x230c, 0x100, 0x100), (NV12 | NV14, 0x230c, 0x133, 0x130), (ALL, 0x244f, 0x1f_0000, 0x7_0000),
    (ALL, 0x2542, 0xfff7_ffff, 0x103_0000), (NV10, 0x260c, 0x2000_0000, 0x2000_0000), (NV12 | NV14, 0x260c, !0, 0x2000_0000),
    (ALL, 0x260d, !0, 0x420), (NV10 | NV14, 0x260e, 0x200, 0x200), (NV12, 0x260e, !0, 0x200),
    (NV10, 0x260f, 0x790_0000, 0x490_0000), (NV12 | NV14, 0x260f, !0, 0x490_0000), (ALL, 0x261a, !0, 0x386_0204),
    (ALL, 0x2632, 0xffff, 0x3f), (NV12, 0x263e, 0xc18_00ff, 0x44), (NV12, 0x2682, 0x3e_001f, 0x3c_0014),
    (NV14, 0x2682, !0, 0x3c_0014), (NV10, 0x2682, !0, 0x40_0014), (ALL, 0x279f, !0, 0xffff_3101),
    (ALL, 0x27e3, 0x1ff0_ffff, 0x500), (NV10 | NV14, 0x27e8, 0xc0_0000, 0xc0_0000), (NV12, 0x27e8, !0, 0xc0_0000),
    (NV10 | NV14, 0x2b02, 0x6000_0010, 0x4000_0010), (NV12, 0x2b02, 0xffdf_80ff, 0x479c_0010), (NV10, 0x31b7, 0x7ff, 0x5ff),
    (NV12 | NV14, 0x31b7, 0x8000_07ff, 0x5ff), (ALL, 0xc281, 0xff0f, 0), (ALL, 0xcd10, !0, 0xe4e4_e4e4),
    (ALL, 0xcd90, !0, 0xe4e4_e4e4), (NV10 | NV14, 0xcd94, 2, 0), (NV12, 0xcd94, 3, 0),
    (ALL, 0xce01, !0, 0x1402_002f), (NV10 | NV12, 0xce03, !0, 0xffff_ffcf), (NV14, 0xce03, !0, 0xffff_ffe7),
    (NV10, 0xce0c, 0xffff_9fff, 0x1188), (NV12 | NV14, 0xce0c, 0xffff_bfff, 0x188), (NV10 | NV12, 0xce21, !0, 0xffff_ffcf),
    (NV14, 0xce21, !0, 0xffff_ffe7), (NV10 | NV12, 0xce25, 0x7777_7777, 0x1032_1032), (NV10 | NV12, 0xce26, 0x7777_7777, 0x231_0231),
    (NV10 | NV14, 0xf080, 0xcd00_0000, 0xd00_0000), (NV12, 0xf080, 0xff7f_0fff, 0xd00_0100), (ALL, 0xf084, 0xffff_8fff, 0xffff_8100),
    (NV12 | NV14, 0xf085, 0xffff_0fff, 0xffff_0100), (NV10, 0xf086, 0xfeff_8fff, 0xfeff_8100), (NV12 | NV14, 0xf086, 0xffff_8fff, 0xffff_8100),
    (NV12 | NV14, 0xf087, 0xffff_8fff, 0xffff_8100), (NV10, 0xf08c, 0x6000_0ff0, 0x6000_0100), (NV14, 0xf08c, 0xf8ff_0fff, 0x6000_0100),
    (NV12, 0xf08c, 0xffff_cfff, 0x6000_0100), (NV10, 0xf08d, 0x4000_0000, 0x4000_0000), (NV14, 0xf08d, 0x4000_0ff0, 0x4000_0100),
    (NV12, 0xf08d, 0xffff_0fff, 0x4000_0100), (ALL, 0xf08e, !0, !0), (ALL, 0xf090, !0, !0),
    (NV10, 0xf0ac, 0x1000_0000, 0x1000_0000), (NV12 | NV14, 0xf0ac, 0xffff_0fff, 0x1000_0100), (NV10, 0xf0b1, 0xfcff_8fff, 0xf800_0100),
    (NV10, 0xf0c3, 0xfeff_0fff, 0x4000_0100),
];

/// Grandezza della memoria, in MB.
const MEMSIZE: u32 = 0xde3;
/// Di quale coda (motore 1 = bit 2) o di quale spazio (dal bit 4) parlano i registri che seguono.
const SELECT: u32 = 0x2022;
/// A quale gruppo di unità parlano i registri che seguono.
const STEER: u32 = 0xc200;
const EVERYONE: u32 = 7 << 29;
/// Il processore dei comandi di calcolo: fermo o in moto.
const ENGINE: u32 = 0x208d;
const HALT: u32 = 1 << 30 | 1 << 28;
/// La coda: da qui i registri che la descrivono, e dove comincia la loro copia in RAM.
const QUEUE: u32 = 0x3209;
const COPY: usize = 0x80;
const ACTIVE: u32 = 0x320b;
const LEAVE: u32 = 0x3221;

/// I due blocchi che traducono gli indirizzi, uno per il calcolo e uno per il resto della scheda: dove
/// cominciano i loro registri.
const HUBS: [(u32, u32); 2] = [(0x2840, 0x296b), (0x1a680, 0x1a857)];

/// Registri da guardare quando la scheda si ferma.
const WATCH: [(&str, u32); 16] = [
    ("GRBM", 0x2004),
    ("CP", 0x21a0),
    ("CPC", 0x2084),
    ("CPC_BUSY", 0x2085),
    ("CPC_STALL", 0x2086),
    ("HEADER", 0x208e),
    ("RLC", 0xee8d),
    ("ACTIVE", ACTIVE),
    ("RPTR", 0x3213),
    ("WPTR", 0x323f),
    ("IB_RPTR", 0x321d),
    ("ERROR", 0x323c),
    ("FAULT", 0x284c),
    ("FAULT_LO", 0x284d),
    ("FAULT_HI", 0x284e),
    ("MM_FAULT", 0x1a68c),
];

#[derive(Clone, Copy)]
pub struct Model {
    fam: u8,
    /// Come cominciano i nomi dei suoi firmware.
    pub files: &'static str,
    /// Metà della scheda, e coppie di unità in ognuna delle loro due file.
    engines: u32,
    pairs: u32,
}

impl Model {
    /// Dal nome nel catalogo.
    pub fn find(name: &str) -> Option<Model> {
        Some(match name {
            "Navi 10" => Model { fam: NV10, files: "navi10", engines: 2, pairs: 5 },
            "Navi 12" => Model { fam: NV12, files: "navi12", engines: 2, pairs: 5 },
            "Navi 14" => Model { fam: NV14, files: "navi14", engines: 1, pairs: 6 },
            _ => return None,
        })
    }

    /// Le Navi 14 da lavoro (Radeon Pro W5500) hanno i loro firmware di calcolo.
    pub fn work(self, device: u16, revision: u8) -> bool {
        self.fam == NV14 && (device != 0x7340 || revision == 0)
    }
}

/// Dove sta ciò che serve alle tabelle delle pagine.
pub struct Roots {
    /// La tabella più alta.
    pub top: u64,
    /// Pagine a perdere: nella memoria della scheda e in RAM.
    pub scratch: u64,
    pub blank: u64,
}

/// Dove sta ciò che serve a una coda, per la scheda.
pub struct Queue {
    pub ring: u64,
    pub read: u64,
    pub write: u64,
    pub copy: u64,
    pub events: u64,
}

/// La scheda e chi la serve.
pub struct Hw<H, R> {
    pub host: H,
    pub io: R,
    pub model: Model,
    /// Byte di memoria, dove comincia per chi sta nella scheda e dove per le tabelle delle pagine.
    pub size: u64,
    pub base: u64,
    pub real: u64,
}

impl<H: Host, R: Regs> Hw<H, R> {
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

    pub fn pause(&self, us: u64) {
        self.until(us, |_| false);
    }

    fn set(&mut self, at: u32, clear: u32, set: u32) {
        let v = self.io.r32(at) & !clear | set;
        self.io.w32(at, v);
    }

    /// Un indirizzo in due registri.
    fn pair(&mut self, at: u32, v: u64) {
        self.io.w32(at, v as u32);
        self.io.w32(at + 1, (v >> 32) as u32);
    }

    /// Guarda la memoria.
    pub fn look(&mut self) -> Result<(), Error> {
        let mb = self.io.r32(MEMSIZE);
        if mb == 0 || mb == !0 {
            self.io.note(format_args!("il firmware del computer non l'ha accesa"));
            return Err(Error::Unsupported);
        }
        self.size = (mb as u64) << 20;
        let (_, mc) = HUBS[0];
        self.base = (self.io.r32(mc + 0x15) as u64 & 0xff_ffff) << 24;
        self.real = (self.io.r32(mc) as u64) << 24;
        Ok(())
    }

    /// Apre le strade fra CPU e scheda: i campanelli, e un registro da toccare per far arrivare ciò che
    /// la CPU scrive nella sua memoria (`land`).
    pub fn open(&mut self) {
        self.io.w32(0xde0, 1);
        self.io.w32(0xe4d, 0x7f000);
        self.set(0xff3, 0, 1);
    }

    /// Ciò che la CPU ha scritto nella memoria della scheda ci arriva.
    pub fn land(&mut self) {
        self.io.w32(0x7f000 / 4, 0);
        self.io.r32(MEMSIZE);
    }

    /// La CPU legge la memoria della scheda com'è adesso.
    pub fn fresh(&mut self) {
        self.io.w32(0xff1, 1);
        self.io.r32(0xff1);
    }

    /// Accende le tabelle delle pagine: per il driver (spazio 0) e per i programmi (spazio 1) sono le
    /// stesse. Lo spazio 0 vede anche la memoria della scheda così com'è, a `base`.
    pub fn tables(&mut self, r: &Roots, both: bool) -> Result<(), Error> {
        for &(vm, mc) in &HUBS[..1 + both as usize] {
            for id in 0..2 {
                self.pair(vm + 0xab + 2 * id, r.top | 1);
                self.pair(vm + 0xcb + 2 * id, 0);
                self.pair(vm + 0xeb + 2 * id, 0xf_ffff_ffff);
            }
            // Niente finestra AGP: comincia dopo dove finisce.
            for (at, v) in [(0x19, 0), (0x18, 0xff_ffff), (0x17, 0)] {
                self.io.w32(mc + at, v);
            }
            self.io.w32(mc + 0x1a, (self.base >> 18) as u32);
            self.io.w32(mc + 0x1b, ((self.base + self.size - 1) >> 18) as u32);
            // Chi sbaglia indirizzo trova le pagine a perdere.
            self.io.w32(mc + 1, (r.scratch >> 12) as u32);
            self.io.w32(mc + 2, (r.scratch >> 44) as u32);
            self.pair(vm + 0xf, r.blank >> 12);
            self.set(vm + 9, 0, 1 << 18);
            self.set(mc + 0x1c, 3 << 3 | 1 << 5 | 7 << 11, 1 | 3 << 3 | 1 << 6 | 3 << 11);
            self.set(vm, 1 << 1 | 1 << 8 | 1 << 18 | 3 << 19 | 31 << 21, 1 | 1 << 11 | 1 << 19);
            self.set(vm + 1, 0, 3);
            for (at, v) in [(2, 0x8013_0009), (0x18, 1), (0x21, 0x3fe0)] {
                self.io.w32(vm + at, v);
            }
            // Quattro livelli; ogni errore va sulla pagina a perdere e resta scritto.
            for id in 0..2 {
                self.io.w32(vm + 0x40 + id, 0x55_5407);
            }
            for (at, v) in [(0x12, 0xf_ffff_ffff), (0x14, 0), (0x16, 0)] {
                self.pair(vm + at, v);
            }
            for i in 0..18 {
                self.pair(vm + 0x87 + 2 * i, 0x1f_ffff_ffff);
            }
            self.forget(vm)?;
        }
        Ok(())
    }

    /// Le voci delle tabelle sono cambiate: le nuove arrivano nella memoria della scheda, e chi calcola
    /// dimentica quelle vecchie.
    pub fn changed(&mut self) -> Result<(), Error> {
        self.land();
        self.forget(HUBS[0].0)
    }

    fn forget(&mut self, vm: u32) -> Result<(), Error> {
        // Fuori dal calcolo prima si chiede il turno.
        let turn = vm != HUBS[0].0;
        let mut ok = !turn || self.until(100_000, |r| r.r32(vm + 0x62) & 1 != 0);
        self.io.w32(vm + 0x74, 3 | 31 << 19);
        // La prima risposta può essere quella della volta prima: rileggere la fa cadere.
        self.io.r32(vm + 0x74);
        ok &= self.until(100_000, |r| r.r32(vm + 0x86) & 3 == 3);
        if turn {
            self.io.w32(vm + 0x62, 0);
        }
        if !ok {
            self.io.note(format_args!("le tabelle delle pagine non rispondono"));
            return Err(Error::Lost);
        }
        Ok(())
    }

    /// Mette in moto il motore di calcolo, coi firmware già dentro, e conta le sue unità.
    pub fn engine(&mut self, r: &Roots) -> Result<u32, Error> {
        if !self.until(1_000_000, |r| r.r32(0x21a0) == 0 && r.r32(0xee8d) >> 31 == 1) {
            self.io.note(format_args!("il motore di calcolo non è partito"));
            self.tell();
            return Err(Error::Lost);
        }
        self.tables(r, false)?;
        for (_, at, mask, v) in GOLDEN.into_iter().filter(|g| g.0 & self.model.fam != 0) {
            let old = if mask == !0 { 0 } else { self.io.r32(at) };
            self.io.w32(at, old & !mask | v);
        }
        self.set(0x2000, 0, 0xff);
        // Indirizzi a 64 bit, letture a parole intere, le finestre speciali lontano dai nostri indirizzi.
        for id in 0..16 {
            self.io.w32(SELECT, id << 4);
            self.io.w32(0x230d, 3 << 14);
            self.io.w32(0x230a, 0x2000_1000);
        }
        self.io.w32(SELECT, 0);
        self.set(0xec71, 0, 0xf);
        self.set(0xec80, 0, 3);
        // Le coppie di unità spente non rispondono a chi svuota le cache: non vanno aspettate.
        let (n, mut pairs) = (self.model.pairs, 0);
        for part in (0..self.model.engines).flat_map(|e| [e << 16, e << 16 | 1 << 8]) {
            self.io.w32(STEER, 1 << 30 | part);
            let off = (self.io.r32(0x226f) | self.io.r32(0x2270)) >> 16;
            let (mut shared, mut own) = (0, 0);
            for k in 0..n {
                if off >> k & 1 == 0 {
                    pairs += 1;
                } else {
                    shared |= 3 << (2 * k) | 1 << (2 * n + k);
                    own |= 3 << (2 * k) | 3 << (2 * (n + k));
                }
            }
            self.set(0x27ea, (1 << (4 * n)) - 1, own);
            self.set(0x27eb, (1 << (3 * n)) - 1, shared);
        }
        self.io.w32(STEER, EVERYONE);
        self.io.w32(ENGINE, 0);
        self.pause(50);
        Ok(2 * pairs)
    }

    /// Accende la coda, da capo. `copy` è la sua descrizione in RAM: la scheda la rilegge.
    pub fn queue(&mut self, q: &Queue, copy: &mut [u32]) {
        copy.fill(0);
        copy[0] = 0xc031_0800;
        copy[0xb] = 1;
        for i in [23, 24, 26, 27] {
            copy[i] = !0;
        }
        copy[0x20] = 3;
        self.io.w32(SELECT, 1 << 2);
        // Il campanello avvisa, nessuno guarda in RAM da sé.
        self.set(0x3083, 1 << 31, 0);
        self.io.w32(0x3218, 0);
        self.pair(0x305c, 0x450 << 32);
        let pairs = [(0x322e, q.events >> 8), (QUEUE, q.copy), (0x3211, q.ring >> 8), (0x3214, q.read), (0x3216, q.write), (0x323f, 0)];
        let words = [
            (0x3230, 8),           // 2 KB di eventi
            (0x322b, 1 << 8),      // la descrizione si legge dallo spazio 0
            (0x321a, 0xd030_8909), // 1024 parole, del driver, coi suoi permessi
            (0x321e, 3 << 20),
            (0x3210, 0x111),
            (0x3213, 0),
            (0x3221, 0),
            (0x320c, 0),
            (0x320d, 0xbe0_5301),
            (0x3218, BELL << 2 | 1 << 30),
            (ACTIVE, 1),
        ];
        for (at, v) in pairs.into_iter().flat_map(|(at, v)| [(at, v as u32), (at + 1, (v >> 32) as u32)]).chain(words) {
            copy[COPY + (at - QUEUE) as usize] = v;
            self.io.w32(at, v);
        }
        self.set(0x30b8, 0, 1 << 1);
        self.io.w32(SELECT, 0);
    }

    /// Ferma la coda e butta via i lanci in corso.
    pub fn cut(&mut self) -> bool {
        self.io.w32(SELECT, 1 << 2);
        let mut ok = true;
        if self.io.r32(ACTIVE) & 1 != 0 {
            self.set(0xecaa, 0xff << 8, 0);
            self.io.w32(LEAVE, 2);
            ok = self.until(1_000_000, |r| r.r32(ACTIVE) & 1 == 0);
        }
        self.io.w32(SELECT, 0);
        ok
    }

    pub fn halt(&mut self) {
        self.io.w32(ENGINE, HALT);
    }

    /// Scrive nel registro di avvio in che stato è rimasta.
    pub fn tell(&mut self) {
        self.io.w32(SELECT, 1 << 2);
        for w in WATCH.chunks(4) {
            let v = |i: usize| (w[i].0, self.io.r32(w[i].1));
            let ((a, x), (b, y), (c, z), (d, t)) = (v(0), v(1), v(2), v(3));
            self.io.note(format_args!("{a} {x:#x}, {b} {y:#x}, {c} {z:#x}, {d} {t:#x}"));
        }
        self.io.w32(SELECT, 0);
    }
}

/// Il campanello della coda, contato a parole dall'inizio del BAR 2.
pub const BELL: u32 = 6;
