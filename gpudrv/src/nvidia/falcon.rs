//! I piccoli processori della scheda («falcon») e i loro programmi, che NVIDIA dà chiusi e firmati.
//!
//! Il primo, «ACR», gira su SEC2 in modo protetto: controlla le firme degli altri e li chiude in un pezzo
//! di memoria che da lì in poi nessuno può riscrivere. Poi SEC2 riparte col suo, e a richiesta carica FECS
//! e GPCCS, che danno al motore di calcolo lo stato di ogni programma. La CPU non esegue niente di chiuso.
//!
//! Un Maxwell non ha SEC2: l'ACR gira sul PMU, il processore che all'accensione comanda la ventola, e carica
//! lui FECS e GPCCS. Si rifà a ogni ripartenza, e ogni volta poi il PMU torna alla ventola (`rom`).
//!
//! Dalle Turing l'ACR è in due: il primo, su SEC2, chiude la memoria; il secondo, sul GSP, carica SEC2. Nelle
//! Ampere un programma protetto se lo prende il processore dalla RAM, e quale delle sue firme vale lo dice un
//! fusibile della scheda.
//!
//! Registri, formati e ordine da nouveau (Linux, `nvkm/falcon`, `nvkm/nvfw`, `nvkm/subdev/{acr,pmu,gsp}`,
//! `nvkm/engine/{sec2,nvdec}`; Copyright 2016-2017 NVIDIA CORPORATION, 2019-2022 Red Hat Inc., licenza MIT),
//! per le Ampere anche da `open-gpu-kernel-modules` di NVIDIA (`kernel_falcon_ga102.c`, licenza MIT).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{fence, Ordering};

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;
use haiku_nvgr::topo::Gen::{self, *};

use super::chip::{Hw, WAIT};
use super::rom::{Fan, Rom};
use super::Regs;

/// Chi sono, per le firme.
const PMU: u32 = 0;
const GSP: u32 = 1;
const FECS: u32 = 2;
const GPCCS: u32 = 3;
const SEC2: u32 = 7;
/// Da qui in su, per SEC2, la memoria che divide con gli altri.
const SHARED: u32 = 1 << 24;
/// Byte del pezzo di memoria chiuso, e della sua copia da controllare.
const HALF: u64 = 256 << 10;
/// Byte di un programma protetto, al massimo.
pub const ROOM: usize = 64 << 10;
/// Nelle Ampere, dentro alla scheda di un programma da caricare: quanto è lunga la sua firma, quanto tutta la
/// scheda, e dove sta la firma di chi lo avvia.
const LONG: usize = 2248;
const CARD: usize = 4944;
const FIRST: usize = 2328;

/// Un piccolo processore.
#[derive(Clone, Copy)]
pub struct Falcon {
    name: &'static str,
    at: u32,
    /// Chi lo accende fra i motori, e se ha anche un tasto suo per ripartire (SEC2; il GSP ha solo quello).
    bit: u32,
    own: bool,
    /// Il fusibile che dice quale firma vale: dove non c'è, quella delle schede in vendita. Nelle Ampere ce n'è
    /// uno per programma: vedi `sign`.
    fuse: u32,
}

impl Falcon {
    /// Nelle Ampere, i suoi registri nuovi.
    fn side(&self) -> u32 {
        self.at + if self.own { 0x1000 } else { 0x1c00 }
    }
}

/// Chi dalle Turing carica SEC2: non si accende né si spegne coi motori, e non ha un fusibile.
const GSP_UNIT: Falcon = Falcon { name: "GSP", at: 0x11_0000, bit: 0, own: true, fuse: 0 };

fn word(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.chunks(4).map(|c| c.iter().rev().fold(0, |v, b| v << 8 | *b as u32))
}

/// Un pezzo di `NET_img`, il file che nelle Ampere ne raccoglie tanti, ognuno col suo numero: da `a` a `z`, che
/// stanno di seguito.
fn part(b: &'static [u8], a: usize, z: usize) -> Option<&'static [u8]> {
    let find = |id| b.get(8..)?.chunks_exact(12).take(word(b, 4)?).find(|c| word(c, 0) == Some(id));
    let (a, z) = (find(a)?, find(z)?);
    b.get(word(a, 8)?..word(z, 8)? + word(z, 4)?)
}

/// Le firme di un programma: quella delle schede in vendita e quella dei prototipi. Nelle Ampere una per ogni
/// versione, dalla più nuova, e per scegliere servono la versione del programma, chi lo esegue e il suo numero.
struct Signs {
    list: Vec<&'static [u8]>,
    about: [u32; 3],
}

impl Signs {
    /// Nel formato delle Ampere.
    fn read(b: &'static [u8]) -> Option<Signs> {
        let head = word(b, 12)?;
        let h = |i: usize| word(b, head + 4 * i);
        let (from, len, n, m) = (h(0)? + word(b, h(3)?)?, h(1)?, word(b, h(6)?)?, h(4)?);
        let each = len.checked_div(n).filter(|n| *n > 0)?;
        let about = [word(b, m)? as u32, word(b, m + 4)? as u32, word(b, m + 8)? as u32];
        let known = about[1] & 0x405 != 0 && (1..=16).contains(&about[2]);
        known.then_some(Signs { list: b.get(from..from + len)?.chunks_exact(each).collect(), about })
    }
}

/// Un programma che gira in modo protetto.
struct Guard {
    image: &'static [u8],
    /// Dove va la firma, e quali ha.
    spot: usize,
    signs: Signs,
    /// Parti del programma: aperta, protetta, dati. La prima comincia dal posto `base`.
    base: usize,
    open: (usize, usize),
    shut: (usize, usize),
    data: (usize, usize),
}

impl Guard {
    fn read(b: &'static [u8], gen: Gen) -> Option<Guard> {
        let (head, from, len) = (word(b, 12)?, word(b, 16)?, word(b, 20)?);
        let (h, image) = (|i: usize| word(b, head + 4 * i), b.get(from..from + len)?);
        let l = |list: usize, i: usize| word(b, list + 4 * i);
        let (g, even) = if gen >= Ampere {
            // Non ha una parte aperta; ciò che ha se lo prende il processore, a pezzi da 256 byte.
            let list = h(7)?;
            let g = Guard { image, spot: word(b, h(2)?)?, signs: Signs::read(b)?, base: 0, open: (0, 0), shut: (l(list, 5)?, l(list, 6)?), data: (l(list, 2)?, l(list, 3)?) };
            let even = if g.spot < g.data.0 { 1 } else { g.shut.0 | g.shut.1 | g.data.0 | g.data.1 };
            (g, even)
        } else {
            // Nel formato più vecchio, quello del Maxwell, il posto della firma è scritto lì e non altrove.
            let see = match word(b, 0)? {
                0x10de => |b, at| word(b, at),
                0x3b1d_14f0 => |_: &[u8], v| Some(v),
                _ => return None,
            };
            let (spot, signs, n, list) = (see(b, h(4)?)?, see(b, h(5)?)?, h(3)?, h(6)?);
            let sign = |skip: usize| b.get(signs + skip..signs + skip + n);
            let signs = Signs { list: [sign(h(2)?)?, sign(h(0)?)?].into(), about: [0; 3] };
            let g = Guard { image, spot, signs, base: l(list, 0)?, open: (0, l(list, 1)?), shut: (l(list, 5)?, l(list, 5 + l(list, 4)?)?), data: (l(list, 2)?, l(list, 3)?) };
            let even = g.open.1 | g.shut.1;
            (g, even)
        };
        let fits = [g.open, g.shut, g.data, (g.spot, g.signs.list.first()?.len())].iter().all(|&(at, n)| image.get(at..at + n).is_some());
        (fits && even % 256 == 0 && len <= ROOM).then_some(g)
    }
}

/// Un programma che l'ACR controlla e carica: la firma, i pezzi e il loro posto, e ciò che serve a chi lo
/// avvia (dove comincia lui, quanto è lungo, dove va; poi programma e dati, da `app` in poi).
struct Work {
    who: u32,
    sign: &'static [u8],
    parts: [(&'static [u8], usize); 3],
    size: usize,
    boot: usize,
    boot_at: usize,
    app: usize,
    app_size: usize,
    entry: usize,
    code: (usize, usize),
    data: (usize, usize),
    flags: usize,
    /// Nelle Ampere le firme di chi lo avvia, se gira in modo protetto anche lui.
    first: Option<Signs>,
}

/// I programmi di NVIDIA, letti e controllati.
pub struct Files {
    gen: Gen,
    /// Chi avvia l'ACR: il suo programma e il suo posto.
    boot: (&'static [u8], usize),
    acr: Guard,
    /// La seconda metà dell'ACR, dalle Turing.
    last: Option<Guard>,
    /// Chi apre la memoria chiusa: quella dell'accensione, o nel Maxwell quella che ha chiuso l'ACR.
    free: Guard,
    work: Vec<Work>,
    /// Ciò che si scrive nel motore di calcolo: registri fissi, stato di partenza, comandi, metodi; dalle
    /// Turing i comandi per ognuno dei 64 spazi di una coda, e nelle Ampere altri con due parole.
    pub lists: [&'static [u8]; 6],
}

impl Files {
    /// Quelli di `chip`. `Err`: il nome di quello che manca o non va.
    pub fn read(get: &dyn Fn(&str) -> Option<&'static [u8]>, gen: Gen, chip: &str) -> Result<Files, String> {
        let dir = chip.to_ascii_lowercase();
        let open = |name: &str| get(&format!("{dir}/{name}.bin")).ok_or_else(|| String::from(name));
        let guard = |name: &str| Guard::read(open(name)?, gen).ok_or_else(|| String::from(name));
        let new = gen >= Ampere;
        let net = if new { open("gr/NET_img")? } else { &[] };
        let net = |a, z| part(net, a, z).ok_or_else(|| String::from("gr/NET_img"));
        let graph = |who, name: &str, id: usize| {
            let file = |what: &str| open(&format!("gr/{name}_{what}"));
            let (inst, data) = if new { (net(id + 1, id + 1)?, net(id, id)?) } else { (file("inst")?, file("data")?) };
            Work::graph(who, file("bl")?, inst, data, file("sig")?, new).ok_or_else(|| String::from(name))
        };
        let list = |what: &str| open(&format!("gr/sw_{what}"));
        let mut work = alloc::vec![graph(FECS, "fecs", 0)?, graph(GPCCS, "gpccs", 2)?];
        if gen > Maxwell {
            let first = if new { Some(Signs::read(open("sec2/hs_bl_sig")?).ok_or("sec2/hs_bl_sig")?) } else { None };
            work.push(Work::helper(open("sec2/desc")?, open("sec2/image")?, open("sec2/sig")?, first).ok_or("sec2")?);
        }
        let two = gen >= Turing;
        let f = Files {
            gen,
            boot: if new { (&[], 0) } else { loader(open("acr/bl")?).ok_or("acr/bl")? },
            acr: guard(if two { "acr/ucode_ahesasc" } else { "acr/ucode_load" })?,
            last: if two { Some(guard("acr/ucode_asb")?) } else { None },
            free: guard(if gen == Maxwell { "acr/ucode_unload" } else { "nvdec/scrubber" })?,
            work,
            lists: if new {
                [net(48, 51)?, net(5, 5)?, net(4, 4)?, net(7, 7)?, net(28, 28)?, net(34, 34)?]
            } else {
                [list("nonctx")?, list("ctx")?, list("bundle_init")?, list("method_init")?, if two { list("veid_bundle_init")? } else { &[] }, &[]]
            },
        };
        let fits = f.work.iter().all(|w| w.sign.len() == if gen == Maxwell { 76 } else if new { LONG } else { 192 })
            && f.work.iter().map(|w| w.size + (10 << 10)).sum::<usize>() <= HALF as usize
            && f.work.iter().filter_map(|w| w.first.as_ref()).all(|s| s.list[0].len() <= 512)
            && f.acr.image.len() >= f.acr.data.0 + 0x23c;
        fits.then_some(f).ok_or("misure".into())
    }

    /// Il pezzo di memoria da chiudere, che starà a `at`: chi c'è, le firme, i programmi, e per ognuno le
    /// istruzioni di chi lo avvia. `first` è la firma di chi avvia SEC2, se ne ha una.
    fn book(&self, at: u64, first: &[u8]) -> Vec<u8> {
        let mut b = alloc::vec![0; HALF as usize];
        let put = |b: &mut [u8], at: usize, v: &[usize]| b[at..].chunks_mut(4).zip(v).for_each(|(b, v)| b.copy_from_slice(&(*v as u32).to_le_bytes()));
        // Voci in più davanti, qui vuote; poi le firme, più corte nel Maxwell, che non ha versioni. Nelle Ampere
        // ogni pezzo comincia dicendo cos'è e quanto è lungo, in due parole.
        let (old, new) = (self.gen == Maxwell, self.gen >= Ampere);
        let (one, boss, mut free) = match self.gen {
            Maxwell => (20, PMU, 0x100),
            Pascal => (24, SEC2, 0x300usize),
            Turing => (24, GSP, 0x300),
            Ampere => (32, GSP, 0x400),
        };
        // Le parti da dividere con altri: nessuna.
        match self.gen {
            Turing => put(&mut b, 0x200, &[!0]),
            Ampere => put(&mut b, 0x300, &[2 << 16 | 3, 20, !0]),
            _ => {}
        }
        let ahead = if new { 8 } else { 0 };
        for (i, w) in self.work.iter().enumerate() {
            let sign = free;
            let image = (sign + if new { CARD } else { 240 }).next_multiple_of(4096);
            let note = (image + w.size).next_multiple_of(256);
            free = note + 256;
            let helper = w.who == SEC2;
            // L'ultima parola è lo stato: da copiare. Prima, se resta da caricare a richiesta, e la versione.
            let later = self.gen >= Turing || self.gen == Pascal && !helper;
            let version = word(w.sign, if new { 2176 } else { 0x50 }).unwrap_or(0);
            let head = [w.who as usize, sign, boss as usize, later as usize, version, 1];
            put(&mut b, one * i + ahead, &head[..4]);
            put(&mut b, one * i + ahead + 16, if old { &head[5..] } else { &head[4..] });
            if new {
                put(&mut b, one * i, &[2 << 16 | 2, one]);
                put(&mut b, sign, &[2 << 16 | 4, CARD]);
                if helper {
                    let [version, who, id] = w.first.as_ref().map_or([0; 3], |s| s.about.map(|v| v as usize));
                    put(&mut b, sign + FIRST, &[1, 1 << 16, who, id, version]);
                    b[sign + FIRST + 20..][..first.len()].copy_from_slice(first);
                }
            }
            b[sign + ahead..][..w.sign.len()].copy_from_slice(w.sign);
            let data = w.data.0.next_multiple_of(256) + w.boot;
            let tail = [image, data, w.app_size + w.boot - data, w.boot, w.boot_at, note, 256];
            let app = [w.app + w.code.0, w.code.1, w.app + w.data.0, w.data.1];
            let to = sign + ahead + w.sign.len();
            put(&mut b, to, &tail);
            if new {
                // Misure intere, e i posti dove vanno, che sono da 0.
                put(&mut b, to + 32, &[app[0], app[1].next_multiple_of(256), app[2], app[3].next_multiple_of(256), 0, 0, w.flags]);
            } else {
                put(&mut b, to + 28, &app);
                put(&mut b, to + 44, &[w.flags]);
            }
            for (part, skip) in w.parts {
                b[image + skip..][..part.len()].copy_from_slice(part);
            }
            // SEC2 riceve anche dove gli scrive chi lo comanda.
            let real = |skip: usize| at + (image + w.app + skip) as u64;
            let how = Note { room: if helper { 6 } else { 0 }, code: real(0), open: (w.code.0, w.code.1), shut: (0, 0), entry: w.entry, data: (real(w.data.0), w.data.1) };
            put(&mut b, note, &how.words());
            if helper {
                put(&mut b, note + 0x4c, &[1, SHARED as usize]);
            }
        }
        let end = one * self.work.len();
        if new {
            put(&mut b, end, &[2 << 16 | 2, one]);
        }
        put(&mut b, end + ahead, &[!0]);
        b
    }
}

/// Ciò che dice a un programma d'avvio cosa caricare, e da dove.
struct Note {
    /// Da quale spazio di indirizzi.
    room: usize,
    code: u64,
    open: (usize, usize),
    shut: (usize, usize),
    entry: usize,
    data: (u64, usize),
}

impl Note {
    /// Le ultime due parole sono per il programma, se vuole altro.
    fn words(&self) -> [usize; 21] {
        let mut w = [0; 21];
        w[8..19].copy_from_slice(&[
            self.room,
            self.code as u32 as usize,
            (self.code >> 32) as usize,
            self.open.0,
            self.open.1,
            self.shut.0,
            self.shut.1,
            self.entry,
            self.data.0 as u32 as usize,
            (self.data.0 >> 32) as usize,
            self.data.1,
        ]);
        w
    }
}

/// Un programma d'avvio, e il numero del suo primo pezzo.
fn loader(b: &'static [u8]) -> Option<(&'static [u8], usize)> {
    let (head, from) = (word(b, 12)?, word(b, 16)? + word(b, word(b, 12)? + 8)?);
    let code = b.get(from..from + word(b, head + 12)?)?;
    (!code.is_empty() && code.len() % 256 == 0).then_some((code, word(b, head)?))
}

impl Work {
    fn signed(self) -> Option<Work> {
        let fits = self.parts.iter().all(|(p, at)| at + p.len() <= self.size);
        (fits && word(self.sign, if self.sign.len() == LONG { 8 } else { 0x48 })? == self.who as usize).then_some(self)
    }

    /// FECS e GPCCS: chi li avvia, il programma, i dati.
    fn graph(who: u32, boot: &'static [u8], inst: &'static [u8], data: &'static [u8], sign: &'static [u8], new: bool) -> Option<Work> {
        let (head, from) = (word(boot, 12)?, word(boot, 16)?);
        // Chi li avvia: da dove, quanto, e dove va. Nelle Ampere il posto non è scritto nel file.
        let (from, n, boot_at) = if new {
            (head, from, if who == GPCCS { 0x3400 } else { 0x7e00 })
        } else {
            (from, word(boot, head + 12)?, word(boot, head)? << 8)
        };
        let (start, n) = (boot.get(from..)?, n.next_multiple_of(256));
        let (code, rest) = (inst.len().next_multiple_of(256), data.len().next_multiple_of(256));
        let parts = [(&start[..n.min(start.len())], 0), (inst, n), (data, n + code)];
        let flags = if who == GPCCS { 8 } else { 0 };
        Work { who, sign, parts, size: n + code + rest, boot: n, boot_at, app: n, app_size: code + rest, entry: 0, code: (0, code), data: (code, rest), flags, first: None }.signed()
    }

    /// SEC2: un'immagine sola, con la sua descrizione; se chi lo avvia ha delle firme, comincia dicendolo.
    fn helper(about: &'static [u8], image: &'static [u8], sign: &'static [u8], first: Option<Signs>) -> Option<Work> {
        let skip = first.is_some() as usize;
        let d = |i: usize| word(about, 0x50 + 4 * (i + skip));
        let (app, code, data) = (d(4)?, (d(9)?, d(10)?), (d(11)?, d(12)?));
        let fits = [code, data].iter().all(|&(at, n)| app + at + n <= image.len());
        let w = Work { who: SEC2, sign, parts: [(image, 0), (&[], 0), (&[], 0)], size: image.len(), boot: d(1)?.next_multiple_of(256), boot_at: d(2)?, app, app_size: d(5)?.next_multiple_of(256), entry: d(7)?, code, data, flags: 0, first };
        fits.then_some(w)?.signed()
    }
}

/// Chi carica FECS e GPCCS quando il motore di calcolo riparte.
pub enum Desk {
    /// Dal Pascal SEC2, che resta acceso col suo programma: le code dei comandi e delle risposte.
    Stays { f: Falcon, ask: Queue, answer: Queue },
    /// Nel Maxwell l'ACR, ogni volta: chi lo esegue, se ha già chiuso la memoria, e ciò che dice la ROM.
    Again { f: Falcon, seal: Seal, shut: bool, fan: Option<Fan>, calm: Vec<(u32, u32)> },
}

/// Registri fin dove ha scritto chi manda e letto chi riceve, dove comincia e quanto è lunga.
#[derive(Clone, Copy, Default)]
pub struct Queue {
    wrote: u32,
    read: u32,
    at: u32,
    len: u32,
}

impl<H: Host, R: Regs> Hw<H, R> {
    /// Chi esegue l'ACR, e chi al massimo libera la memoria all'inizio: SEC2 e NVDEC, o il PMU.
    pub fn falcons(&self) -> Option<[Falcon; 2]> {
        if self.gen == Maxwell {
            return Some([Falcon { name: "PMU", at: 0x10_a000, bit: 1 << 13, own: false, fuse: 0xc08 }; 2]);
        }
        let (s, n) = (self.find(13)?, self.find(16)?);
        Some([
            // Dalle Turing si sono spostati, e la tabella dei motori non sempre lo sa.
            Falcon { name: "SEC2", at: if self.gen >= Turing { 0x84_0000 } else { s.at }, bit: s.bit, own: true, fuse: 0x408 },
            Falcon { name: "NVDEC", at: if self.gen >= Ampere { 0x84_8000 } else { n.at }, bit: n.bit, own: false, fuse: 0xd00 },
        ])
    }

    /// Qualcosa non va: lo scrive, con lo stato del processore.
    fn fail(&self, f: Falcon, what: &str) -> Error {
        let r = |at| self.io.r32(f.at + at);
        self.io.note(format_args!("{} {what}: {:#x}, {:#x}, {:#x}, {:#x}", f.name, r(0x100), r(0x240), r(0x40), r(0x44)));
        Error::Lost
    }

    /// Lo accende, e aspetta che le sue memorie siano a zero.
    fn wake(&mut self, f: Falcon) -> Result<(), Error> {
        self.motors(f.bit, true);
        self.set(f.at + 0x40, 0, 0);
        let (at, busy) = if self.gen >= Ampere { (0xf4, 1 << 12) } else { (0x10c, 6) };
        if !self.until(20_000, |h| h.io.r32(f.at + at) & busy == 0) {
            return Err(self.fail(f, "non si accende"));
        }
        self.choose(f);
        let chip = self.io.r32(0);
        self.io.w32(f.at + 0x84, chip);
        Ok(())
    }

    fn sleep(&mut self, f: Falcon) {
        self.choose(f);
        self.set(f.at + 0x48, 3, 0);
        self.io.w32(f.at + 0x14, !0);
        if self.gen >= Ampere {
            // Il tempo di finire ciò che fa; non sempre dice che ha finito.
            self.io.r32(f.at + 0xf4);
            self.until(150, |h| h.io.r32(f.at + 0xf4) >> 31 != 0);
        }
        self.motors(f.bit, false);
        if f.own {
            self.set(f.at + 0x3c0, 0, 1);
            self.pause(10);
            self.set(f.at + 0x3c0, 1, 0);
        }
    }

    /// Nelle Ampere SEC2 e GSP hanno dentro due processori diversi: serve il falcon.
    fn choose(&mut self, f: Falcon) {
        let at = f.side() + 0x668;
        if self.gen >= Ampere && f.own && self.io.r32(at) & 1 << 4 != 0 {
            self.io.w32(at, 0);
            self.until(10_000, |h| h.io.r32(at) & 1 != 0);
        }
    }

    /// La firma che vale per questa scheda. Nelle Ampere un fusibile per programma dice da quale versione in poi
    /// sono buoni; nelle altre, se la scheda è un prototipo.
    fn sign(&mut self, f: Falcon, s: &Signs) -> Result<&'static [u8], Error> {
        let i = if self.gen >= Ampere {
            let [version, who, id] = s.about;
            let at = if who & 1 != 0 { 0x82_4140 } else if who & 4 != 0 { 0x82_4100 } else { 0x82_41c0 };
            match 32 - self.io.r32(at + 4 * (id - 1)).leading_zeros() {
                0 => s.list.len() - 1,
                v => version.wrapping_sub(v) as usize,
            }
        } else if f.fuse != 0 {
            self.wake(f)?;
            (self.io.r32(f.at + f.fuse) >> 20 & 1) as usize
        } else {
            0
        };
        s.list.get(i).copied().ok_or_else(|| self.fail(f, "non ha una firma per questa scheda"))
    }

    /// Un processore delle Ampere si prende da sé `len` byte di RAM, da `bus` + `from`, 256 per volta, e li
    /// mette in una delle sue memorie, da 0. Ogni pezzo di programma ha il numero del suo posto in RAM.
    fn haul(&mut self, f: Falcon, bus: u64, from: usize, len: usize, how: u32) -> Result<(), Error> {
        self.io.w32(f.at + 0x110, (bus >> 8) as u32);
        self.io.w32(f.at + 0x128, (bus >> 40) as u32);
        for i in (0..len as u32).step_by(256) {
            for (at, v) in [(0x114, i), (0x11c, from as u32 + i), (0x118, 6 << 8 | how)] {
                self.io.w32(f.at + at, v);
            }
            if !self.until(WAIT, |h| h.io.r32(f.at + 0x118) & 2 != 0) {
                return Err(self.fail(f, "non legge la RAM"));
            }
        }
        Ok(())
    }

    /// Scrive un pezzo di programma, 256 byte per volta, sempre interi, ognuno col suo numero.
    fn text(&mut self, f: Falcon, at: usize, code: &[u8], tag: usize, shut: bool) {
        self.io.w32(f.at + 0x180, (shut as u32) << 28 | 1 << 24 | at as u32);
        for (i, b) in (tag as u32..).zip(code.chunks(256)) {
            self.io.w32(f.at + 0x188, i);
            words(b).chain(core::iter::repeat(0)).take(64).for_each(|w| self.io.w32(f.at + 0x184, w));
        }
    }

    /// Dove si legge o si scrive la memoria dei dati, da `at` in poi.
    fn port(&mut self, f: Falcon, at: u32, way: u32) -> u32 {
        let (p, at) = if at < SHARED { (0x1c0, at) } else { (0xac0, at - SHARED) };
        self.io.w32(f.at + p, 1 << way | at);
        f.at + p + 4
    }

    fn write(&mut self, f: Falcon, at: u32, v: impl Iterator<Item = u32>) {
        let p = self.port(f, at, 24);
        v.for_each(|w| self.io.w32(p, w));
    }

    fn read<const N: usize>(&mut self, f: Falcon, at: u32) -> [u32; N] {
        let p = self.port(f, at, 25);
        core::array::from_fn(|_| self.io.r32(p))
    }

    /// Lo fa leggere dallo spazio di indirizzi di `who`. Le Ampere non lo usano.
    fn bind(&mut self, f: Falcon, who: u64) -> bool {
        self.set(f.at + 0x48, 0, 1);
        let (who, old) = (1 << 30 | (who >> 12) as u32, self.gen == Maxwell);
        if old {
            for (at, v) in [(0xe00, 4), (0xe04, 0), (0xe08, 4), (0xe0c, 5), (0xe10, 6)] {
                self.io.w32(f.at + at, v);
            }
            self.set(f.at + 0x90, 0, 1 << 16);
            self.io.w32(f.at + 0x480, who);
        } else {
            self.set(f.at + 0x604, 7, 0);
            self.io.w32(f.at + 0x54, who);
            self.set(f.at + 0x90, 0, 1 << 16);
            self.set(f.at + 0xa4, 0, 8);
        }
        // A che punto è: 5 = fatto, 0 = pronto.
        let step = |h: &mut Self| {
            let at = if old { 0x20c } else { 0xdc };
            if old {
                h.io.w32(f.at + 0x200, 0x30e);
            }
            h.io.r32(f.at + at) >> 12 & 7
        };
        let bound = self.until(10_000, |h| (old || h.io.r32(f.at + 8) & 8 != 0) && step(h) == 5);
        self.set(f.at + 4, 0, 8);
        self.set(f.at + 0x58, 0, 2);
        bound && self.until(10_000, |h| step(h) == 0)
    }

    /// Fa girare un programma in modo protetto, fino in fondo. `ram` ne tiene una copia: con `seal` se la
    /// legge lui, che la vede a `seal.va`, e se `shut` è l'ACR, che chiude la memoria.
    fn guard(&mut self, f: Falcon, g: &Guard, ram: &mut [u8], seal: Option<(&Seal, bool)>) -> Result<(), Error> {
        let sign = self.sign(f, &g.signs)?;
        let image = &mut ram[..g.image.len()];
        image.copy_from_slice(g.image);
        image[g.spot..][..sign.len()].copy_from_slice(sign);
        self.sleep(f);
        self.wake(f)?;
        let shut = g.shut.0.next_multiple_of(256);
        if let Some((s, true)) = seal {
            // Quale memoria chiudere, chi la può leggere e scrivere, dove sta la copia da controllare: il
            // Maxwell non ne vuole, e guarda un po' prima.
            let (at, n) = if self.gen == Maxwell { (g.data.0 + 0x200, 10) } else { (g.data.0 + 0x210, 11) };
            let zone = [1, 0, 0, 2, s.zone >> 8, (s.zone + HALF) >> 8, 1, 0xf, 0xc, 2, (s.zone - HALF) >> 8];
            for (i, v) in zone.into_iter().take(n).enumerate() {
                image[at + 4 * i..][..4].copy_from_slice(&(v as u32).to_le_bytes());
            }
        }
        // La copia in RAM è finita, prima che la legga lui.
        fence(Ordering::SeqCst);
        let start = if self.gen >= Ampere {
            self.set(f.at + 0x624, 0, 1 << 7);
            self.io.w32(f.at + 0x10c, 0);
            self.set(f.at + 0x600, 0x1_0007, 5); // la RAM com'è, senza tabelle
            self.haul(f, self.tray, g.shut.0, g.shut.1, 0x14)?;
            self.haul(f, self.tray + g.data.0 as u64, 0, g.data.1, 0)?;
            let [_, who, id] = g.signs.about;
            for (at, v) in [(0x210, (g.spot - g.data.0) as u32), (0x19c, who), (0x198, id), (0x180, 1)] {
                self.io.w32(f.side() + at, v);
            }
            g.shut.0
        } else if let Some((s, _)) = seal {
            let (code, tag) = s.boot;
            let top = ((self.io.r32(f.at + 0x108) & 0x1ff) << 8) as usize;
            if !self.bind(f, s.who) || top < code.len() {
                return Err(self.fail(f, "non legge le tabelle"));
            }
            self.text(f, top - code.len(), code, tag, false);
            let how = Note { room: 1, code: s.va, open: (g.base, g.open.1), shut: (shut, g.shut.1), entry: 0, data: (s.va + g.data.0 as u64, g.data.1) };
            self.write(f, 0, how.words().into_iter().map(|w| w as u32));
            tag << 8
        } else {
            self.set(f.at + 0x624, 0, 1 << 7);
            self.io.w32(f.at + 0x10c, 0);
            self.text(f, g.base, &image[..g.open.1], g.base >> 8, false);
            self.text(f, shut, &image[g.shut.0..][..g.shut.1], shut >> 8, true);
            self.write(f, 0, words(&image[g.data.0..][..g.data.1]));
            g.base
        };
        self.io.w32(f.at + 0x40, 0xcafe_beef);
        self.io.w32(f.at + 0x104, start as u32);
        self.io.w32(f.at + 0x100, 2);
        if !self.until(WAIT, |h| h.io.r32(f.at + 0x100) & 0x10 != 0) || self.io.r32(f.at + 0x40) != 0 {
            return Err(self.fail(f, "rifiuta il programma firmato"));
        }
        Ok(())
    }

    /// Dopo l'accensione un pezzo di memoria può essere ancora chiuso, e ciò che ci si scrive va perso: lo
    /// libera un programma protetto. `ram` serve solo qui.
    pub fn unlock(&mut self, files: &Files, nvdec: Falcon, ram: &mut [u8]) -> Result<(), Error> {
        let closed = |h: &mut Self| {
            if h.gen >= Turing {
                return h.io.r32(0x1f_a80c) & 0x10 != 0;
            }
            h.io.w32(0x10_0cd0, 2);
            h.io.r32(0x10_0cd0) & 0x10 != 0
        };
        if self.gen > Maxwell && closed(self) {
            self.guard(nvdec, &files.free, ram, None)?;
            if closed(self) {
                return Err(self.fail(nvdec, "non libera la memoria"));
            }
        }
        Ok(())
    }

    /// Prepara chi caricherà FECS e GPCCS. `at` è dove sta il pezzo da chiudere, e dal Pascal prima la sua
    /// copia da controllare; `ram`, che `f` vede a `va` nello spazio di `who`, serve solo mentre gira l'ACR.
    pub fn secure(&mut self, files: &Files, f: Falcon, at: u64, who: u64, ram: &mut [u8], va: u64) -> Result<Desk, Error> {
        let old = self.gen == Maxwell;
        let seal = Seal { boot: files.boot, va, who, zone: if old { at } else { at + HALF } };
        let first = match files.work.iter().find_map(|w| w.first.as_ref()) {
            Some(s) => self.sign(f, s)?,
            None => &[],
        };
        for (i, w) in (0..).zip(words(&files.book(seal.zone, first))) {
            self.put(at + 4 * i, w);
            if !old {
                self.put(seal.zone + 4 * i, 0);
            }
        }
        self.land();
        if old {
            // La ROM si legge solo mentre la scheda non la usa per sé.
            self.set(0x8_8050, 1, 0);
            let rom = Rom::read(|at| self.io.r32(0x30_0000 + at as u32));
            self.set(0x8_8050, 0, 1);
            let fan = rom.as_ref().and_then(Rom::fan);
            if fan.is_none() {
                self.io.note(format_args!("la ventola resta com'è: nella ROM non c'è chi la comanda"));
            }
            return Ok(Desk::Again { f, seal, shut: false, fan, calm: rom.map(|r| r.calm()).unwrap_or_default() });
        }
        self.shut(files, f, &seal, ram)?;
        self.desk(f)
    }

    /// L'ACR: controlla le firme e chiude la memoria di `seal`.
    fn shut(&mut self, files: &Files, f: Falcon, seal: &Seal, ram: &mut [u8]) -> Result<(), Error> {
        self.guard(f, &files.acr, ram, Some((seal, true)))?;
        if self.gen < Turing {
            self.io.w32(f.at + 4, 0x10);
        }
        let edge = |h: &mut Self, i| {
            let at = if h.gen >= Ampere { 0x1f_a814 + 4 * i } else { 0x10_0cd4 };
            if h.gen < Ampere {
                h.io.w32(at, i);
            }
            (h.io.r32(at) as u64 & !0xff) << 8
        };
        let zone = (edge(self, 2), edge(self, 3) + 0x2_0000);
        if zone != (seal.zone, seal.zone + HALF) {
            self.io.note(format_args!("memoria chiusa da {:#x} a {:#x} invece che da {:#x}", zone.0, zone.1, seal.zone));
            return Err(Error::Lost);
        }
        files.last.as_ref().map_or(Ok(()), |g| self.guard(GSP_UNIT, g, ram, Some((seal, false))))
    }

    /// Carica FECS e GPCCS, che il motore di calcolo spegnendosi ha perso. `ram`: vedi `secure`.
    pub fn helpers(&mut self, desk: &mut Desk, files: &Files, ram: &mut [u8]) -> Result<(), &'static str> {
        match desk {
            Desk::Stays { f, ask, answer } => [FECS, GPCCS].into_iter().try_for_each(|who| self.fetch(*f, *ask, *answer, who)),
            Desk::Again { calm, .. } => {
                calm.iter().for_each(|&(at, v)| self.io.w32(at, v));
                self.again(desk, files, ram, true).map_err(|_| "l'ACR non va")
            }
        }
    }

    /// Il PMU apre la memoria, se l'aveva chiusa; se `on` la richiude, coi due processori caricati. Poi
    /// torna alla ventola.
    fn again(&mut self, desk: &mut Desk, files: &Files, ram: &mut [u8], on: bool) -> Result<(), Error> {
        let Desk::Again { f, seal, shut, fan, .. } = desk else { return Ok(()) };
        let f = *f;
        let mut done = Ok(());
        if *shut {
            done = self.guard(f, &files.free, ram, Some((seal, false)));
        }
        if on && done.is_ok() {
            done = self.shut(files, f, seal, ram);
            *shut = done.is_ok();
        }
        self.sleep(f);
        if let Some(p) = fan {
            self.wake(f)?;
            let [open, shut, data] = &p.parts;
            self.text(f, open.0, &open.1, open.0 >> 8, false);
            self.text(f, shut.0, &shut.1, shut.0 >> 8, true);
            self.write(f, data.0 as u32, words(&data.1));
            for (at, v) in [(0x104, p.entry), (0x10c, 0), (0x100, 2)] {
                self.io.w32(f.at + at, v);
            }
        }
        done
    }

    /// Lascia tutto com'era prima di `secure`, per quanto si può. Il motore di calcolo è già spento.
    pub fn leave(&mut self, desk: &mut Desk, files: &Files, ram: &mut [u8]) {
        match desk {
            Desk::Stays { f, .. } => {
                self.sleep(*f);
                // Fermo dall'accensione, ma vede ancora le nostre tabelle.
                if self.gen >= Turing {
                    self.sleep(GSP_UNIT);
                }
            }
            // Se non risponde, la scheda è già persa.
            Desk::Again { .. } => drop(self.again(desk, files, ram, false)),
        }
    }

    /// Fa partire SEC2 col suo programma, che si presenta e dice dove sono le code.
    fn desk(&mut self, f: Falcon) -> Result<Desk, Error> {
        let [asks, says] = if self.gen >= Turing { [0xc00, 0xc80] } else { [0xa00, 0xa30] }.map(|at| f.at + at);
        self.io.w32(f.at + 0x14, !0);
        self.go(f.at);
        if !self.until(1_000_000, |h| h.io.r32(says) != h.io.r32(says + 4)) {
            return Err(self.fail(f, "non si presenta"));
        }
        let read = self.io.r32(says + 4);
        let m: [u32; 6] = self.read(f, read);
        let size = if self.gen >= Ampere { 64 } else { 32 };
        self.io.w32(says + 4, read + size);
        let mut q = [Queue::default(); 2];
        for d in m[2..].chunks_exact(2) {
            let (i, answer) = (8 * (d[1] >> 16 & 0xff), d[1] >> 24 == 1);
            let from = if answer { says } else { asks } + i;
            q[answer as usize] = Queue { wrote: from, read: from + 4, at: d[0], len: d[1] & 0xffff };
        }
        if m[0] & 0xffff != size << 8 | 1 || m[1] & 0xff != 0 || q.iter().any(|q| q.wrote == 0) {
            return Err(self.fail(f, "si presenta male"));
        }
        Ok(Desk::Stays { f, ask: q[0], answer: q[1] })
    }

    /// Fa partire un processore già carico.
    fn go(&mut self, at: u32) {
        let r = if self.io.r32(at + 0x100) & 1 << 6 != 0 { 0x130 } else { 0x100 };
        self.io.w32(at + r, 2);
    }

    /// Chiede a SEC2 di caricare FECS o GPCCS.
    fn fetch(&mut self, f: Falcon, q: Queue, answer: Queue, who: u32) -> Result<(), &'static str> {
        // SEC2 risponde a ogni comando prima di quello dopo: la coda è vuota, può solo essere finito il
        // giro.
        let mut at = self.io.r32(q.wrote);
        let (acr, size) = match self.gen {
            Ampere => (7, 24),
            Turing => (7, 16),
            _ => (8, 16),
        };
        if at + size + 4 > q.at + q.len {
            self.write(f, at, [4 << 8].into_iter());
            at = q.at;
        }
        self.write(f, at, [3 << 16 | size << 8 | acr, 0, 0, who, 0, 0].into_iter().take(size as usize / 4));
        self.io.w32(q.wrote, at + size);
        let q = answer;
        if !self.until(1_000_000, |h| h.io.r32(q.wrote) != h.io.r32(q.read)) {
            return Err("SEC2 non risponde");
        }
        let (wrote, mut at) = (self.io.r32(q.wrote), self.io.r32(q.read));
        if wrote < at {
            at = q.at;
        }
        let m: [u32; 3] = self.read(f, at);
        self.io.w32(q.read, at + (m[0] >> 8 & 0xff).next_multiple_of(4));
        if m[2] != 0 {
            return Err("SEC2 non carica i suoi processori");
        }
        Ok(())
    }
}

/// Ciò che serve all'ACR oltre a sé: chi lo avvia, dove vede la sua copia e con le tabelle di chi, la
/// memoria da chiudere.
pub struct Seal {
    boot: (&'static [u8], usize),
    va: u64,
    who: u64,
    zone: u64,
}
