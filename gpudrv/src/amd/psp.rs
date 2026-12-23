//! I firmware di una Navi. Sono di AMD, chiusi e firmati: li controlla e li avvia il processore di
//! sicurezza della scheda (PSP), e il driver glieli porta così come sono. Se la GPU sta in un processore, il
//! PSP è quello del computer, già acceso. Protocollo, ordine e forma dei file da amdgpu (Linux,
//! `drivers/gpu/drm/amd/amdgpu`: `psp_v11_0.c`, `psp_v13_0.c`, `amdgpu_psp.c`, `psp_gfx_if.h`,
//! `amdgpu_ucode.h`; Copyright © Advanced Micro Devices, Inc., licenza MIT).

use alloc::format;
use alloc::vec::Vec;
use core::iter::repeat;

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;

use super::chip::{Hw, CARDS, INSIDE, MDN, RDNA1, RMB, RPL};
use super::Regs;
use crate::board::PAGE;

pub const MB: u64 = 1 << 20;

/// La prima casella con cui si parla al PSP.
const BOX: u32 = 0x16040;
/// L'ultimo passo dell'accensione: da qui in poi risponde il suo sistema.
const SYSTEM: u32 = 2 << 16;

/// Dove sta un pezzo nel suo file: ciò che sta scritto a questi byte dell'intestazione.
#[derive(Clone, Copy)]
enum Piece {
    /// Tutto ciò che viene dopo l'intestazione.
    Body,
    /// Senza la tabella in fondo, che il PSP si rifà.
    Front,
    /// Lunghezza e inizio; può essere vuoto.
    At(usize),
    /// Inizio, contato dalla fine dell'intestazione, e lunghezza.
    In(usize),
    /// Tutto ciò che viene prima di quello.
    Before(usize),
}
use Piece::{At, Before, Body, Front, In};

/// Le famiglie che hanno anche la memoria di chi governa il calcolo.
const MORE: u16 = CARDS | RMB | RPL | MDN;
const ALL: u16 = RDNA1 | CARDS | INSIDE;

/// I pezzi del suo sistema, in ordine: di quali famiglie, il comando che lo avvia, dove sta.
const STEPS: [(u16, u32, Piece); 4] = [(RDNA1 | CARDS, 8 << 16, In(60)), (CARDS, 1 << 28, In(72)), (RDNA1 | CARDS, 1 << 16, Before(36)), (RDNA1 | CARDS, SYSTEM, In(36))];

/// Chi governa la corrente di una scheda, come lo chiama il PSP; e i firmware del calcolo, in ordine: di
/// quali famiglie, come li chiama, il file, il pezzo. I due processori dei comandi di calcolo hanno lo stesso.
const POWER: u32 = 18;
const PARTS: [(u16, u32, &str, Piece); 18] = [
    (ALL, 9, "sdma", Body),
    (RDNA1, 10, "sdma1", Body),
    (ALL, 3, "ce", Body),
    (ALL, 2, "pfp", Body),
    (ALL, 1, "me", Body),
    (ALL, 4, "mec", Front),
    (ALL, 4, "mec", Front),
    (CARDS, 27, "rlc", At(204)),
    (CARDS, 28, "rlc", At(212)),
    (CARDS, 29, "rlc", At(220)),
    (CARDS, 65, "rlc", At(228)),
    (CARDS, 66, "rlc", At(236)),
    (ALL, 22, "rlc", At(116)),
    (ALL, 20, "rlc", At(132)),
    (ALL, 21, "rlc", At(148)),
    (MORE, 26, "rlc", At(156)),
    (MORE, 48, "rlc", At(164)),
    (ALL, 8, "rlc", Body),
];

/// Un pezzo di un firmware, se il file non è rovinato.
fn piece(f: &[u8], p: Piece) -> Option<&[u8]> {
    let word = |at: usize| Some(u32::from_le_bytes(f.get(at..at + 4)?.try_into().ok()?) as usize);
    let (len, body) = (word(20)?, word(24)?);
    let (from, len) = match p {
        Body => (body, len),
        Front => (body, len.checked_sub(4 * word(40)?)?),
        At(at) => (word(at + 4)?, word(at)?),
        In(at) => (body + word(at)?, word(at + 4)?),
        Before(at) => (body, word(at)?),
    };
    f.get(from..from.checked_add(len)?).filter(|b| b.len() <= MB as usize && (len > 0 || matches!(p, At(_))))
}

/// I pezzi da dargli, già trovati, col loro numero; `index` è l'elenco di quelli che seguono.
pub struct Files<'f> {
    steps: Vec<(u32, &'f [u8])>,
    index: &'f [u8],
    power: Option<&'f [u8]>,
    parts: Vec<(u32, &'f [u8])>,
}

/// Ciò che si dice al PSP passa dalla memoria della scheda: una pagina di richieste in fila, una col
/// comando e la sua risposta, una dove scrive a che punto è; poi 1 MB per i firmware.
pub struct Desk {
    pub talk: u64,
    pub load: u64,
    /// Comandi già dati.
    pub n: u32,
}

impl<H: Host, R: Regs> Hw<H, R> {
    fn dead(&self, what: &str) -> Error {
        self.io.note(format_args!("il processore di sicurezza non risponde ({what})"));
        Error::Lost
    }

    /// Scrive nella memoria della scheda.
    fn lay(&mut self, at: u64, v: impl Iterator<Item = u64>) {
        for (i, v) in (0..).zip(v) {
            self.io.w64(at + 8 * i, v);
        }
    }

    /// Porta un firmware dove il PSP lo legge, e riempie di zeri fino a `size`.
    fn bring(&mut self, d: &Desk, b: &[u8], size: u64) {
        let words = b.chunks(8).map(|c| {
            let mut v = [0; 8];
            v[..c.len()].copy_from_slice(c);
            u64::from_le_bytes(v)
        });
        self.lay(d.load, words.chain(repeat(0)).take(size.max(b.len() as u64).div_ceil(8) as usize));
        self.land();
    }

    /// Dà un pezzo del suo sistema al PSP, che è ancora fermo al primo passo.
    fn wake(&mut self, d: &Desk, b: &[u8], step: u32) -> Result<(), Error> {
        let idle = |r: &R| r.r32(BOX + 35) & 0x8000_ffff == 1 << 31;
        if !self.until(2_000_000, idle) {
            return Err(self.dead("avvio"));
        }
        self.bring(d, b, MB);
        self.io.w32(BOX + 36, ((self.base + d.load) >> 20) as u32);
        self.io.w32(BOX + 35, step);
        let ok = if step == SYSTEM {
            self.pause(20_000);
            self.until(2_000_000, |r| r.r32(BOX + 81) != 0)
        } else {
            self.until(2_000_000, idle)
        };
        if ok { Ok(()) } else { Err(self.dead("sistema")) }
    }

    /// Un comando; restituisce la quinta parola della risposta.
    fn ask(&mut self, d: &mut Desk, what: u32, data: &[u32]) -> Result<u64, Error> {
        let join = |w: &[u32]| w[0] as u64 | (w[1] as u64) << 32;
        let (command, answer) = (self.base + d.talk + PAGE, self.base + d.talk + 2 * PAGE);
        let mut w = [0; 256];
        w[2] = what;
        w[7..][..data.len()].copy_from_slice(data);
        self.lay(d.talk + PAGE, w.chunks(2).map(join));
        let place = d.talk + d.n as u64 * 64 % PAGE;
        d.n += 1;
        let mut w = [0; 16];
        w[..6].copy_from_slice(&[command as u32, (command >> 32) as u32, 0, answer as u32, (answer >> 32) as u32, d.n]);
        self.lay(place, w.chunks(2).map(join));
        self.land();
        self.io.w32(BOX + 67, d.n * 16 % 1024);
        let end = self.host.now_us() + 5_000_000;
        loop {
            self.fresh();
            if self.io.r64(d.talk + 2 * PAGE) as u32 == d.n {
                break;
            }
            if self.host.now_us() > end {
                return Err(self.dead("comando"));
            }
            core::hint::spin_loop();
        }
        // Certi firmware dicono di no anche quando va bene: lo dice il motore, se manca qualcosa.
        let status = self.io.r64(d.talk + PAGE + 864) as u32;
        if status != 0 {
            self.io.note(format_args!("il processore di sicurezza dice {status:#x} al comando {what:#x}"));
        }
        Ok(self.io.r64(d.talk + PAGE + 880) as u32 as u64)
    }

    /// Cerca i firmware, senza toccare la scheda. `work`: quelli delle schede da lavoro.
    pub fn files<'f>(&self, find: &dyn Fn(&str) -> Option<&'f [u8]>, work: bool) -> Result<Files<'f>, Error> {
        let fam = self.model.fam;
        let card = fam & INSIDE == 0;
        if card && self.io.r32(BOX + 81) != 0 {
            self.io.note(format_args!("il processore di sicurezza è già acceso: serve spegnere e riaccendere il computer"));
            return Err(Error::Unsupported);
        }
        let get = |name: &str, p: Piece| {
            let tail = if work && !matches!(name, "sos" | "smc" | "sdma" | "sdma1" | "rlc") { "_wks" } else { "" };
            let name = format!("{}_{name}{tail}.bin", self.model.files);
            find(&name).and_then(|f| piece(f, p)).ok_or_else(|| {
                self.io.note(format_args!("il firmware {name} manca o è rovinato"));
                Error::Unsupported
            })
        };
        let steps = STEPS.into_iter().filter(|s| s.0 & fam != 0).map(|(_, n, p)| Ok((n, get("sos", p)?))).collect::<Result<_, _>>()?;
        let index = if card { get("sos", In(48)) } else { get("toc", Body) }?;
        let power = if card { Some(get("smc", Body)?) } else { None };
        let mut parts = Vec::new();
        for (_, n, name, p) in PARTS.into_iter().filter(|p| p.0 & fam != 0) {
            parts.push((n, get(name, p)?));
        }
        // Chi ha meno parti ha anche meno pezzi.
        parts.retain(|p| !p.1.is_empty());
        Ok(Files { steps, index, power, parts })
    }

    /// Accende il PSP, se è suo, gli dà i firmware e gli fa avviare quelli del calcolo. Restituisce dove comincia,
    /// sotto `top`, la memoria che da qui in poi è solo sua.
    pub fn boot(&mut self, f: &Files, d: &mut Desk, top: u64) -> Result<u64, Error> {
        for (step, b) in &f.steps {
            self.wake(d, b, *step)?;
        }
        // La fila delle richieste.
        let ready = |r: &R| r.r32(BOX + 64) >> 31 == 1;
        if !self.until(2_000_000, ready) {
            return Err(self.dead("fila"));
        }
        self.io.w64(d.talk + 2 * PAGE, 0);
        let ring = self.base + d.talk;
        for (at, v) in [(69, ring as u32), (70, (ring >> 32) as u32), (71, PAGE as u32), (64, 2 << 16)] {
            self.io.w32(BOX + at, v);
        }
        self.pause(20_000);
        if !self.until(2_000_000, ready) || self.io.r32(BOX + 64) & 0xffff != 0 {
            return Err(self.dead("fila"));
        }
        // Quanta memoria vuole per sé; poi, nelle schede, chi governa la corrente, che deve esserci prima di
        // dargliela.
        let load = self.base + d.load;
        let (lo, hi) = (load as u32, (load >> 32) as u32);
        self.bring(d, f.index, 0);
        let size = self.ask(d, 0x20, &[lo, hi, f.index.len() as u32])?.next_multiple_of(PAGE);
        if size == 0 || size > top / 2 {
            return Err(self.dead("memoria"));
        }
        let own = (top - size) & !(MB - 1);
        let give = |hw: &mut Self, d: &mut Desk, what, b: &[u8]| {
            hw.bring(d, b, 0);
            hw.ask(d, 6, &[lo, hi, b.len() as u32, what])
        };
        if let Some(b) = f.power {
            give(self, d, POWER, b)?;
        }
        let (seen, real) = (self.base + own, self.real + own);
        self.ask(d, 5, &[seen as u32, (seen >> 32) as u32, size as u32, 1 << 1, real as u32, (real >> 32) as u32])?;
        for (what, b) in &f.parts {
            give(self, d, *what, b)?;
        }
        self.ask(d, 0x21, &[])?;
        Ok(own)
    }
}
