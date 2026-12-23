//! I piccoli processori della scheda («falcon») e i loro programmi, che NVIDIA dà chiusi e firmati.
//!
//! Il primo, «ACR», gira su SEC2 in modo protetto: controlla le firme degli altri e li chiude in un pezzo
//! di memoria che da lì in poi nessuno può riscrivere. Poi SEC2 riparte col suo, e a richiesta carica FECS
//! e GPCCS, che danno al motore di calcolo lo stato di ogni programma. La CPU non esegue niente di chiuso.
//!
//! Un Maxwell non ha SEC2: l'ACR gira sul PMU, il processore che all'accensione comanda la ventola, e carica
//! lui FECS e GPCCS. Si rifà a ogni ripartenza, e ogni volta poi il PMU torna alla ventola (`rom`).
//!
//! Registri, formati e ordine da nouveau (Linux, `nvkm/falcon`, `nvkm/nvfw`, `nvkm/subdev/{acr,pmu}`,
//! `nvkm/engine/sec2`; Copyright 2016-2017 NVIDIA CORPORATION, 2019-2022 Red Hat Inc., licenza MIT).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use haiku_gpu::hal::Error;
use haiku_gpu::host::Host;

use super::chip::{Hw, POWER, WAIT};
use super::rom::{Fan, Rom};
use super::Regs;

/// Chi sono, per le firme.
const PMU: u32 = 0;
const FECS: u32 = 2;
const GPCCS: u32 = 3;
const SEC2: u32 = 7;
/// Da qui in su, per SEC2, la memoria che divide con gli altri.
const SHARED: u32 = 1 << 24;
/// Byte del pezzo di memoria chiuso, e della sua copia da controllare.
const HALF: u64 = 256 << 10;
/// Byte di un programma protetto, al massimo.
pub const ROOM: usize = 32 << 10;

/// Un piccolo processore.
#[derive(Clone, Copy)]
pub struct Falcon {
    name: &'static str,
    at: u32,
    /// Chi lo accende fra i motori, e se ha anche un tasto suo per ripartire (SEC2).
    bit: u32,
    own: bool,
    /// Il fusibile che dice quale firma vale.
    fuse: u32,
}

fn word(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn words(b: &[u8]) -> impl Iterator<Item = u32> + '_ {
    b.chunks(4).map(|c| c.iter().rev().fold(0, |v, b| v << 8 | *b as u32))
}

/// Un programma che gira in modo protetto.
struct Guard {
    image: &'static [u8],
    /// Dove va la firma: quella delle schede in vendita, o quella dei prototipi.
    spot: usize,
    signs: [&'static [u8]; 2],
    /// Parti del programma: aperta, protetta, dati. La prima comincia dal posto `base`.
    base: usize,
    open: (usize, usize),
    shut: (usize, usize),
    data: (usize, usize),
}

impl Guard {
    /// Nel formato più vecchio, quello del Maxwell, il posto della firma è scritto lì e non altrove.
    fn read(b: &'static [u8]) -> Option<Guard> {
        let (head, from, len) = (word(b, 12)?, word(b, 16)?, word(b, 20)?);
        let (h, image) = (|i: usize| word(b, head + 4 * i), b.get(from..from + len)?);
        let see = match word(b, 0)? {
            0x10de => |b, at| word(b, at),
            0x3b1d_14f0 => |_: &[u8], v| Some(v),
            _ => return None,
        };
        let (spot, signs, n, list) = (see(b, h(4)?)?, see(b, h(5)?)?, h(3)?, h(6)?);
        let sign = |skip: usize| b.get(signs + skip..signs + skip + n);
        let l = |i: usize| word(b, list + 4 * i);
        let g = Guard { image, spot, signs: [sign(h(2)?)?, sign(h(0)?)?], base: l(0)?, open: (0, l(1)?), shut: (l(5)?, l(5 + l(4)?)?), data: (l(2)?, l(3)?) };
        let fits = [g.open, g.shut, g.data, (spot, n)].iter().all(|&(at, n)| image.get(at..at + n).is_some());
        (fits && (g.open.1 | g.shut.1) % 256 == 0 && len <= ROOM).then_some(g)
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
}

/// I programmi di NVIDIA, letti e controllati.
pub struct Files {
    /// Sono di un Maxwell.
    old: bool,
    /// Chi avvia l'ACR: il suo programma e il suo posto.
    boot: (&'static [u8], usize),
    acr: Guard,
    /// Chi apre la memoria chiusa: nel Pascal quella dell'accensione, nel Maxwell quella che ha chiuso l'ACR.
    free: Guard,
    work: Vec<Work>,
    /// Ciò che si scrive nel motore di calcolo: registri fissi, stato di partenza, comandi, metodi.
    pub lists: [&'static [u8]; 4],
}

impl Files {
    /// `dirs`: le cartelle di ciò che cambia da un chip all'altro (`CHIPS`). `Err`: il nome di quello che
    /// manca o non va.
    pub fn read(get: &dyn Fn(&str) -> Option<&'static [u8]>, old: bool, [acr, boot, fecs, gpccs, own, regs]: [&str; 6]) -> Result<Files, String> {
        let open = |name: &str| get(name).ok_or_else(|| String::from(name));
        let guard = |name: &str| Guard::read(open(name)?).ok_or_else(|| String::from(name));
        let base = if old { "gm200" } else { "gp102" };
        let graph = |who, name: &str, code: &str| {
            let part = |dir: &str, what: &str| open(&format!("{dir}/gr/{name}_{what}.bin"));
            Work::graph(who, part(boot, "bl")?, part(code, "inst")?, part(own, "data")?, part(own, "sig")?).ok_or_else(|| String::from(name))
        };
        let list = |dir: &str, what: &str| open(&format!("{dir}/gr/sw_{what}.bin"));
        let mut work = alloc::vec![graph(FECS, "fecs", fecs)?, graph(GPCCS, "gpccs", gpccs)?];
        if !old {
            work.push(Work::helper(open("gp102/sec2/desc-1.bin")?, open("gp102/sec2/image-1.bin")?, open("gp102/sec2/sig-1.bin")?).ok_or("sec2")?);
        }
        let f = Files {
            old,
            boot: loader(open(&format!("{base}/acr/bl.bin"))?).ok_or("acr/bl.bin")?,
            acr: guard(&format!("{acr}/acr/ucode_load.bin"))?,
            free: guard(&if old { format!("{acr}/acr/ucode_unload.bin") } else { "gp102/nvdec/scrubber.bin".into() })?,
            work,
            lists: [list(regs, "nonctx")?, list(regs, "ctx")?, list(base, "bundle_init")?, list(base, "method_init")?],
        };
        let fits = f.work.iter().all(|w| w.sign.len() == if old { 76 } else { 192 })
            && f.work.iter().map(|w| w.size + 8192).sum::<usize>() <= HALF as usize
            && f.acr.image.len() >= f.acr.data.0 + 0x23c;
        fits.then_some(f).ok_or("misure".into())
    }

    /// Il pezzo di memoria da chiudere, che starà a `at`: chi c'è, le firme, i programmi, e per ognuno le
    /// istruzioni di chi lo avvia.
    fn book(&self, at: u64) -> Vec<u8> {
        let mut b = alloc::vec![0; HALF as usize];
        let put = |b: &mut [u8], at: usize, v: &[usize]| b[at..].chunks_mut(4).zip(v).for_each(|(b, v)| b.copy_from_slice(&(*v as u32).to_le_bytes()));
        // Undici voci davanti, anche se qui sono meno; poi le firme, più corte nel Maxwell, che non ha versioni.
        let (one, boss, mut free) = if self.old { (20, PMU, 0x100) } else { (24, SEC2, 0x300usize) };
        for (i, w) in self.work.iter().enumerate() {
            let sign = free;
            let image = (sign + 240).next_multiple_of(4096);
            let note = (image + w.size).next_multiple_of(256);
            free = note + 256;
            let helper = w.who == SEC2;
            // L'ultima parola è lo stato: da copiare. Prima, se lo carica più tardi `boss`, e la versione.
            let head = [w.who as usize, sign, boss as usize, (!helper && !self.old) as usize, word(w.sign, 0x50).unwrap_or(0), 1];
            put(&mut b, one * i, &head[..4]);
            put(&mut b, one * i + 16, if self.old { &head[5..] } else { &head[4..] });
            b[sign..][..w.sign.len()].copy_from_slice(w.sign);
            let data = w.data.0.next_multiple_of(256) + w.boot;
            put(&mut b, sign + w.sign.len(), &[image, data, w.app_size + w.boot - data, w.boot, w.boot_at, note, 256, w.app + w.code.0, w.code.1, w.app + w.data.0, w.data.1, w.flags]);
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
        put(&mut b, one * self.work.len(), &[!0]);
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
        (fits && word(self.sign, 0x48)? == self.who as usize).then_some(self)
    }

    /// FECS e GPCCS: chi li avvia, il programma, i dati.
    fn graph(who: u32, boot: &'static [u8], inst: &'static [u8], data: &'static [u8], sign: &'static [u8]) -> Option<Work> {
        let (head, from) = (word(boot, 12)?, word(boot, 16)?);
        let n = word(boot, head + 12)?.next_multiple_of(256);
        let start = boot.get(from..)?;
        let (code, rest) = (inst.len().next_multiple_of(256), data.len().next_multiple_of(256));
        let parts = [(&start[..n.min(start.len())], 0), (inst, n), (data, n + code)];
        let flags = if who == GPCCS { 8 } else { 0 };
        Work { who, sign, parts, size: n + code + rest, boot: n, boot_at: word(boot, head)? << 8, app: n, app_size: code + rest, entry: 0, code: (0, code), data: (code, rest), flags }.signed()
    }

    /// SEC2: un'immagine sola, con la sua descrizione.
    fn helper(about: &'static [u8], image: &'static [u8], sign: &'static [u8]) -> Option<Work> {
        let d = |i: usize| word(about, 0x50 + 4 * i);
        let (app, code, data) = (d(4)?, (d(9)?, d(10)?), (d(11)?, d(12)?));
        let fits = [code, data].iter().all(|&(at, n)| app + at + n <= image.len());
        let w = Work { who: SEC2, sign, parts: [(image, 0), (&[], 0), (&[], 0)], size: image.len(), boot: d(1)?.next_multiple_of(256), boot_at: d(2)?, app, app_size: d(5)?.next_multiple_of(256), entry: d(7)?, code, data, flags: 0 };
        fits.then_some(w)?.signed()
    }
}

/// Chi carica FECS e GPCCS quando il motore di calcolo riparte.
pub enum Desk {
    /// Nel Pascal SEC2, che resta acceso col suo programma: le code dei comandi e delle risposte.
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
        if self.old {
            return Some([Falcon { name: "PMU", at: 0x10_a000, bit: 1 << 13, own: false, fuse: 0xc08 }; 2]);
        }
        let (s, n) = (self.find(13)?, self.find(16)?);
        Some([
            Falcon { name: "SEC2", at: s.at, bit: s.bit, own: true, fuse: 0x408 },
            Falcon { name: "NVDEC", at: n.at, bit: n.bit, own: false, fuse: 0xd00 },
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
        self.set(POWER, 0, f.bit);
        self.io.r32(POWER);
        self.set(f.at + 0x40, 0, 0);
        if !self.until(10_000, |h| h.io.r32(f.at + 0x10c) & 6 == 0) {
            return Err(self.fail(f, "non si accende"));
        }
        let chip = self.io.r32(0);
        self.io.w32(f.at + 0x84, chip);
        Ok(())
    }

    fn sleep(&mut self, f: Falcon) {
        self.set(f.at + 0x48, 3, 0);
        self.io.w32(f.at + 0x14, !0);
        self.set(POWER, f.bit, 0);
        if f.own {
            self.set(f.at + 0x3c0, 0, 1);
            self.pause(10);
            self.set(f.at + 0x3c0, 1, 0);
        }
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

    /// Lo fa leggere dallo spazio di indirizzi di `who`.
    fn bind(&mut self, f: Falcon, who: u64) -> bool {
        self.set(f.at + 0x48, 0, 1);
        let who = 1 << 30 | (who >> 12) as u32;
        if self.old {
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
            let at = if h.old { 0x20c } else { 0xdc };
            if h.old {
                h.io.w32(f.at + 0x200, 0x30e);
            }
            h.io.r32(f.at + at) >> 12 & 7
        };
        let bound = self.until(10_000, |h| (h.old || h.io.r32(f.at + 8) & 8 != 0) && step(h) == 5);
        self.set(f.at + 4, 0, 8);
        self.set(f.at + 0x58, 0, 2);
        bound && self.until(10_000, |h| step(h) == 0)
    }

    /// Fa girare un programma in modo protetto, fino in fondo. `ram` ne tiene una copia: con `seal` se la
    /// legge lui, che la vede a `seal.va`, e se `shut` è l'ACR, che chiude la memoria.
    fn guard(&mut self, f: Falcon, g: &Guard, ram: &mut [u8], seal: Option<(&Seal, bool)>) -> Result<(), Error> {
        self.wake(f)?;
        let sign = g.signs[(self.io.r32(f.at + f.fuse) >> 20 & 1) as usize];
        let image = &mut ram[..g.image.len()];
        image.copy_from_slice(g.image);
        image[g.spot..][..sign.len()].copy_from_slice(sign);
        self.sleep(f);
        self.wake(f)?;
        let shut = g.shut.0.next_multiple_of(256);
        let start = if let Some((s, acr)) = seal {
            // Quale memoria chiudere, chi la può leggere e scrivere, dove sta la copia da controllare: il
            // Maxwell non ne vuole, e guarda un po' prima.
            let (at, n) = if self.old { (g.data.0 + 0x200, 10) } else { (g.data.0 + 0x210, 11) };
            let zone = [1, 0, 0, 2, s.zone >> 8, (s.zone + HALF) >> 8, 1, 0xf, 0xc, 2, (s.zone - HALF) >> 8];
            for (i, v) in zone.into_iter().take(if acr { n } else { 0 }).enumerate() {
                image[at + 4 * i..][..4].copy_from_slice(&(v as u32).to_le_bytes());
            }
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
            h.io.w32(0x10_0cd0, 2);
            h.io.r32(0x10_0cd0) & 0x10 != 0
        };
        if !self.old && closed(self) {
            self.guard(nvdec, &files.free, ram, None)?;
            if closed(self) {
                return Err(self.fail(nvdec, "non libera la memoria"));
            }
        }
        Ok(())
    }

    /// Prepara chi caricherà FECS e GPCCS. `at` è dove sta il pezzo da chiudere, e nel Pascal prima la sua
    /// copia da controllare; `ram`, che `f` vede a `va` nello spazio di `who`, serve solo mentre gira l'ACR.
    pub fn secure(&mut self, files: &Files, f: Falcon, at: u64, who: u64, ram: &mut [u8], va: u64) -> Result<Desk, Error> {
        let seal = Seal { boot: files.boot, va, who, zone: if self.old { at } else { at + HALF } };
        for (i, w) in (0..).zip(words(&files.book(seal.zone))) {
            self.put(at + 4 * i, w);
            if !self.old {
                self.put(seal.zone + 4 * i, 0);
            }
        }
        self.land();
        if self.old {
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
        self.io.w32(f.at + 4, 0x10);
        let edge = |h: &mut Self, i| {
            h.io.w32(0x10_0cd4, i);
            (h.io.r32(0x10_0cd4) as u64 & !0xff) << 8
        };
        let zone = (edge(self, 2), edge(self, 3) + 0x2_0000);
        if zone != (seal.zone, seal.zone + HALF) {
            self.io.note(format_args!("memoria chiusa da {:#x} a {:#x} invece che da {:#x}", zone.0, zone.1, seal.zone));
            return Err(Error::Lost);
        }
        Ok(())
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
            self.io.w32(f.at + 4, 0x10);
            *shut = done.is_err();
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
            Desk::Stays { f, .. } => self.sleep(*f),
            // Se non risponde, la scheda è già persa.
            Desk::Again { .. } => drop(self.again(desk, files, ram, false)),
        }
    }

    /// Fa partire SEC2 col suo programma, che si presenta e dice dove sono le code.
    fn desk(&mut self, f: Falcon) -> Result<Desk, Error> {
        self.io.w32(f.at + 0x14, !0);
        self.go(f.at);
        if !self.until(1_000_000, |h| h.io.r32(f.at + 0xa30) != h.io.r32(f.at + 0xa34)) {
            return Err(self.fail(f, "non si presenta"));
        }
        let read = self.io.r32(f.at + 0xa34);
        let m: [u32; 6] = self.read(f, read);
        self.io.w32(f.at + 0xa34, read + 32);
        let mut q = [Queue::default(); 2];
        for d in m[2..].chunks_exact(2) {
            let (i, answer) = (8 * (d[1] >> 16 & 0xff), d[1] >> 24 == 1);
            let from = f.at + if answer { 0xa30 } else { 0xa00 } + i;
            q[answer as usize] = Queue { wrote: from, read: from + 4, at: d[0], len: d[1] & 0xffff };
        }
        if m[0] & 0xffff != 32 << 8 | 1 || m[1] & 0xff != 0 || q.iter().any(|q| q.wrote == 0) {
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
        if at + 16 + 4 > q.at + q.len {
            self.write(f, at, [4 << 8].into_iter());
            at = q.at;
        }
        self.write(f, at, [3 << 16 | 16 << 8 | 8, 0, 0, who].into_iter());
        self.io.w32(q.wrote, at + 16);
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
