//! Come si avvia e si ferma una GPU Adreno 320. Registri dai file di Mesa
//! (`src/freedreno/registers/adreno/{a3xx,adreno_common}.xml`, Copyright (C) 2013-2017 Rob Clark, licenza
//! MIT); valori e ordine, non codice, da Linux (`drivers/gpu/drm/msm/adreno/{a3xx,adreno}_gpu.c`, GPL-2.0) e
//! dal kernel Android (`drivers/gpu/msm/adreno.c`, GPL-2.0).

use haiku_gpu::host::Host;

use super::Regs;

/// Dove stanno i registri della GPU nell'APQ8064: si contano a parole.
const GPU: u32 = 0x0430_0000;

/// La fila degli invii: dove comincia, quanto è lunga, fin dove la GPU ha letto e la CPU ha scritto.
const BASE: u32 = 0x1c0;
const SHAPE: u32 = 0x1c1;
const GET: u32 = 0x1c4;
const PUT: u32 = 0x1c5;
/// Parole della fila.
pub const RING: usize = 1024;

/// Chi legge i comandi: fermo o no, e la sua memoria.
const HALTED: u32 = 0x1f6;
const MAIN: (u32, u32) = (0x1f8, 0x1fa);
const AHEAD: (u32, u32) = (0x1c9, 0x1ca);

const BUSY: u32 = 0x30;
/// L'orologio, che gira sempre: metà bassa e metà alta.
pub const CLOCK: (u32, u32) = (0x92, 0x93);

/// La porta sulla RAM: chi si deve fermare, e chi è fermo.
const STOP: u32 = 0x3080;
const STOPPED: u32 = 0x3081;
const DOORS: u32 = 0x3f;

const START: [(u32, u32); 25] = [
    // La porta sulla RAM è aperta. Quante letture e scritture tiene aperte verso la RAM, coi numeri della 320.
    (STOP, 0),
    (0x302c, 0x1010_1010),
    (0x302d, 0x1010_1010),
    (0x3034, 0x1010_1010),
    (0x3035, 0x1010_1010),
    (0x3036, 0x303),
    (0x3030, 0x1010_1010),
    (0x3031, 0x1010_1010),
    (0x302a, 0xff),
    (0x303c, 0x30),
    (0x305e, 0x3c),
    (0x305f, 0x3c_003c),
    (0x301c, 0xff),
    (0x301d, 0xa4),
    // Di che cosa si dice occupata, e quanto aspetta prima di dirsi ferma.
    (0x88, !0),
    (0x12, 0x10),
    (0x33, 0x10),
    // Dice degli errori sui suoi registri, invece di aspettare per sempre.
    (0x20, 1),
    (0x21, 0xa6ff_ffff),
    // I contatori.
    (0x100, 3 << 16),
    (0x80, 1),
    (0x86, 0),
    // La cache a righe da 64 byte.
    (0xe82, 1),
    // Chi non lavora si ferma da solo, tranne ciò che serve ai calcoli.
    (0x10, 0xbffd_ffff),
    // Niente interruzioni.
    (0x63, 0),
];

/// Registri da guardare quando la GPU si ferma.
const WATCH: [(&str, u32); 8] = [
    ("occupata", BUSY),
    ("fila letta", GET),
    ("fila scritta", PUT),
    ("comandi", 0x458),
    ("parole rimaste", 0x459),
    ("errori", 0x64),
    ("chi legge", 0x47f),
    ("chi esegue", 0x1f7),
];

/// La scheda e chi la serve.
pub struct Hw<H, R> {
    pub host: H,
    pub io: R,
}

impl<H: Host, R: Regs> Hw<H, R> {
    pub fn until(&mut self, us: u64, mut ok: impl FnMut(&mut Self) -> bool) -> bool {
        let end = self.host.now_us() + us;
        loop {
            // Prima l'ora: chi guarda tardi guarda ancora una volta.
            let late = self.host.now_us() > end;
            let fine = ok(self);
            if fine || late {
                return fine;
            }
            core::hint::spin_loop();
        }
    }

    pub fn pause(&mut self, us: u64) {
        self.until(us, |_| false);
    }

    pub fn set(&mut self, at: u32, clear: u32, set: u32) {
        let v = self.io.r32(at) & !clear | set;
        self.io.w32(at, v);
    }

    fn rd(&self, reg: u32) -> u32 {
        self.io.r32(GPU + 4 * reg)
    }

    fn wr(&mut self, reg: u32, v: u32) {
        self.io.w32(GPU + 4 * reg, v)
    }

    /// Avvia chi legge i comandi, con la fila a `ring`: `main` e `ahead` sono i suoi due programmi.
    pub fn start(&mut self, ring: u32, main: &[u8], ahead: &[u8]) {
        for (r, v) in START {
            self.wr(r, v);
        }
        // La fila si misura a coppie di parole; dice a che punto è ogni otto parole, e solo nel registro.
        self.wr(SHAPE, (RING / 2).ilog2() | 2 << 8 | 1 << 27);
        self.wr(BASE, ring);
        self.wr(0x1fc, 1 << 27 | 1 << 25);
        for ((at, data), code) in [(MAIN, main), (AHEAD, ahead)] {
            self.wr(at, 0);
            // La prima parola è una versione.
            code.chunks_exact(4).skip(1).for_each(|w| self.wr(data, u32::from_le_bytes([w[0], w[1], w[2], w[3]])));
        }
        // Come si divide ciò che legge in anticipo.
        self.wr(0x1d5, 0x000e_0602);
        self.wr(HALTED, 0);
    }

    /// La CPU ha scritto la fila fino a `put`.
    pub fn ring(&mut self, put: usize) {
        self.wr(PUT, (put % RING) as u32);
    }

    /// Se ha letto tutta la fila, entro `us`.
    pub fn reads(&mut self, us: u64) -> bool {
        self.until(us, |h| h.rd(GET) == h.rd(PUT))
    }

    /// Chiude la porta sulla RAM: niente resta a metà.
    pub fn close(&mut self) {
        self.wr(STOP, DOORS);
        if !self.until(100_000, |h| h.rd(STOPPED) & DOORS == DOORS) {
            self.io.note(format_args!("la porta sulla RAM non si chiude"));
        }
    }

    pub fn tell(&mut self) {
        for (name, r) in WATCH {
            let v = self.rd(r);
            self.io.note(format_args!("{name} {v:#x}"));
        }
    }
}
