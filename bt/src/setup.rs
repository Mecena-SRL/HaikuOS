//! Programma del controller: quasi tutti i portatili e molte chiavette nascono con una memoria vuota, o vecchia,
//! da riempire a ogni accensione prima di parlare Bluetooth. Come nel resto del crate qui si leggono e si
//! scrivono solo byte; i file li dà chi chiama, che ne ha già guardato l'impronta.
//! Formati e comandi: osservati nei driver liberi di Linux (`btrtl`, `btintel`, `btmtk`, `btusb`), codice nostro.

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::future::{poll_fn, Future};
use core::pin::Pin;
use core::task::{Context, Poll, Waker};

pub type Why = &'static str;
/// Un file del produttore, per nome (`rtl_bt/…`, `intel/…`).
pub type Files = fn(&str) -> Option<&'static [u8]>;

/// Un comando ha risposta entro tanto; un programma nuovo parte entro tanto.
const REPLY_MS: u64 = 3_000;
const BOOT_MS: u64 = 5_000;

const SILENT: Why = "il controller non risponde al caricamento";
const REFUSED: Why = "il controller ha rifiutato il programma";
const BROKEN: Why = "il file del programma non è come dovrebbe";

/// Una cosa da mandare. Escono in ordine: niente parte finché i dati di prima non sono arrivati.
#[derive(Clone, PartialEq, Debug)]
pub enum Send {
    /// Comando HCI.
    Command(Vec<u8>),
    /// Byte sulla strada dei dati.
    Bulk(Vec<u8>),
    /// Richiesta di controllo che legge: tipo, richiesta, valore e indice, byte. La risposta in `Setup::read`.
    Read(u8, u8, u32, u16),
    /// Richiesta di controllo che scrive.
    Write(u8, u8, u32, Vec<u8>),
}

#[derive(Default)]
struct Wire {
    now: u64,
    out: VecDeque<Send>,
    events: VecDeque<Vec<u8>>,
    /// Risposta a `Send::Read`: `None` se il controller l'ha rifiutata.
    read: Option<Option<Vec<u8>>>,
}

#[derive(Clone)]
struct Chip {
    w: Rc<RefCell<Wire>>,
    files: Files,
}

type Task = Pin<Box<dyn Future<Output = Result<Option<String>, Why>>>>;

/// Il caricamento in corso.
pub struct Setup {
    w: Rc<RefCell<Wire>>,
    task: Task,
}

impl Setup {
    /// `vendor`, `product`: come si presenta su USB.
    pub fn new(vendor: u16, product: u16, files: Files) -> Setup {
        let w = Rc::new(RefCell::new(Wire::default()));
        let c = Chip { w: w.clone(), files };
        let id = (vendor as u32) << 16 | product as u32;
        let task: Task = match vendor {
            INTEL => Box::pin(c.intel()),
            _ if vendor == MEDIATEK || MEDIATEKS.contains(&id) => Box::pin(c.mediatek()),
            _ if QUALCOMMS.contains(&id) => Box::pin(c.qualcomm()),
            _ => Box::pin(c.other()),
        };
        Setup { w, task }
    }

    pub fn event(&mut self, e: &[u8]) {
        let mut w = self.w.borrow_mut();
        if w.events.len() < 64 {
            w.events.push_back(e.into());
        }
    }

    /// Risposta all'ultimo `Send::Read`.
    pub fn read(&mut self, r: Option<Vec<u8>>) {
        self.w.borrow_mut().read = Some(r);
    }

    pub fn out(&mut self) -> Option<Send> {
        self.w.borrow_mut().out.pop_front()
    }

    /// Un passo. `Some`: finito, col nome del file caricato (se ne serviva uno).
    pub fn tick(&mut self, now: u64) -> Option<Result<Option<String>, Why>> {
        self.w.borrow_mut().now = now;
        match self.task.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(r) => Some(r),
            Poll::Pending => None,
        }
    }
}

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Comando HCI con i suoi parametri (al più 255 byte).
fn command(op: u16, p: &[u8]) -> Vec<u8> {
    [&op.to_le_bytes()[..], &[p.len() as u8], p].concat()
}

impl Chip {
    /// Aspetta che `f` riconosca un evento; quelli che non riconosce si buttano.
    async fn wait<T>(&self, ms: u64, mut f: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
        let end = self.w.borrow().now + ms;
        poll_fn(|_| {
            let mut w = self.w.borrow_mut();
            while let Some(e) = w.events.pop_front() {
                if let Some(t) = f(&e) {
                    return Poll::Ready(Some(t));
                }
            }
            if w.now >= end { Poll::Ready(None) } else { Poll::Pending }
        })
        .await
    }

    fn send(&self, s: Send) {
        self.w.borrow_mut().out.push_back(s);
    }

    /// La risposta (stato e resto) al comando `op`.
    async fn done(&self, op: u16) -> Result<Vec<u8>, Why> {
        self.wait(REPLY_MS, |e| {
            let [a, b] = op.to_le_bytes();
            match e {
                [0x0E, _, _, x, y, rest @ ..] if [*x, *y] == [a, b] => Some(rest.to_vec()),
                // «Ricevuto» con un errore: non ne arriva altro.
                [0x0F, _, s, _, x, y, ..] if [*x, *y] == [a, b] && *s != 0 => Some(alloc::vec![*s]),
                _ => None,
            }
        })
        .await
        .ok_or(SILENT)
    }

    /// Un comando riuscito: ciò che dice dopo lo stato.
    async fn ask(&self, op: u16, p: &[u8]) -> Result<Vec<u8>, Why> {
        self.send(Send::Command(command(op, p)));
        let r = self.done(op).await?;
        if r.first() == Some(&0) { Ok(r[1..].to_vec()) } else { Err(REFUSED) }
    }

    async fn sleep(&self, ms: u64) {
        self.wait(ms, |_| None::<()>).await;
    }

    /// Legge `len` byte: `None` se rifiutati.
    async fn read(&self, kind: u8, req: u8, at: u32, len: u16) -> Option<Vec<u8>> {
        self.w.borrow_mut().read = None;
        self.send(Send::Read(kind, req, at, len));
        let end = self.w.borrow().now + REPLY_MS;
        poll_fn(|_| {
            let mut w = self.w.borrow_mut();
            match w.read.take() {
                Some(r) => Poll::Ready(r),
                None if w.now >= end => Poll::Ready(None),
                None => Poll::Pending,
            }
        })
        .await
    }

    /// Un controller che non dice chi è via USB: lo dice coi comandi.
    async fn other(self) -> Result<Option<String>, Why> {
        self.ask(0x0C03, &[]).await?;
        let v = self.ask(0x1001, &[]).await?;
        // Versione HCI, revisione, versione LMP, produttore, sottoversione.
        if le16(&v, 4) == Some(REALTEK) {
            return self.realtek(v).await;
        }
        Ok(None)
    }
}

// ---- Realtek

const REALTEK: usize = 0x5D;

/// Sottoversione, revisione e versione HCI di un chip vergine; il suo file; il numero del
/// progetto scritto in fondo al file.
const CHIPS: [(usize, usize, u8, &str, u8); 16] = [
    (0x8723, 0x0B, 6, "rtl8723b", 1),
    (0x8723, 0x0D, 8, "rtl8723d", 9),
    (0x8821, 0x0A, 6, "rtl8821a", 2),
    (0x8821, 0x0C, 8, "rtl8821c", 10),
    (0x8761, 0x0A, 6, "rtl8761a", 3),
    (0x8761, 0x0B, 10, "rtl8761bu", 14),
    (0x8761, 0x0E, 0, "rtl8761cu", 51),
    (0x8822, 0x0B, 7, "rtl8822b", 8),
    (0x8822, 0x0C, 10, "rtl8822cu", 13),
    (0x8852, 0x0A, 11, "rtl8852au", 18),
    (0x8852, 0x0B, 11, "rtl8852bu", 20),
    (0x8852, 0x0C, 12, "rtl8852cu", 25),
    (0x8852, 0x87, 12, "rtl8852btu", 47),
    (0x8851, 0x0B, 12, "rtl8851bu", 36),
    (0x8922, 0x0A, 12, "rtl8922au", 44),
    // Il più vecchio non ha un formato: il file si manda com'è.
    (0x1200, 0x0B, 6, "rtl8723a", 0),
];

impl Chip {
    async fn realtek(&self, mut v: Vec<u8>) -> Result<Option<String>, Why> {
        let find = |v: &[u8]| CHIPS.iter().find(|c| Some(c.0) == le16(v, 6) && Some(c.1) == le16(v, 1) && v[0] == c.2);
        let mut chip = find(&v);
        if chip.is_none() {
            // Ha già un programma dentro (riavvio a caldo): si fa dimenticare, e si guarda di nuovo.
            self.send(Send::Command(command(0xFC66, &[])));
            self.sleep(200).await;
            v = self.ask(0x1001, &[]).await?;
            chip = find(&v);
        }
        // Un chip che non conosciamo si prova così com'è.
        let Some(&(_, _, _, name, project)) = chip else { return Ok(None) };
        let load = |s: &str| (self.files)(&format!("rtl_bt/{name}{s}.bin"));
        let file = load("_fw_v2").or_else(|| load("_fw")).ok_or("manca il programma del controller Realtek")?;
        let mut all = if project == 0 {
            file.to_vec()
        } else {
            let rom = *self.ask(0xFC6D, &[]).await?.first().ok_or(BROKEN)?;
            // Chiave con cui il chip pretende il programma firmato: i vecchi non sanno cosa sia.
            let key = self.ask(0xFC61, &[0x10, 0xA4, 0xAD, 0x00, 0xB0]).await.ok().and_then(|k| k.first().copied()).unwrap_or(0);
            let mut all = pick(file, project, rom, key).ok_or(BROKEN)?;
            if key == 0 {
                all.extend_from_slice(load("_config").unwrap_or(&[]));
            }
            all
        };
        // Sempre un ultimo pezzo, anche vuoto, che dice «finito».
        let last = all.len() / 252;
        all.push(0);
        for (i, c) in all[..].chunks(252).take(last + 1).enumerate() {
            let c = if i == last { &c[..(all.len() - 1) % 252] } else { c };
            // Numero del pezzo: 0..=127, poi riparte da 1.
            let n = if i < 128 { i } else { (i - 1) % 127 + 1 } as u8;
            self.ask(0xFC20, &[&[n | if i == last { 0x80 } else { 0 }], c].concat()).await?;
        }
        self.ask(0x1001, &[]).await?;
        Ok(Some(format!("{name}_fw.bin")))
    }
}

/// La parte di un file Realtek per la versione `rom` del chip.
fn pick(f: &[u8], project: u8, rom: u8, key: u8) -> Option<Vec<u8>> {
    // In fondo, da leggere al contrario: di che chip è. Ogni nota è dati, lunghezza, tipo.
    let mut at = f.len().checked_sub(4)?;
    if f[at..] != [0x51, 0x04, 0xFD, 0x77] {
        return None;
    }
    loop {
        let [data, len, op] = f.get(at.checked_sub(3)?..at)? else { return None };
        match (op, len) {
            (0, 1) if *data == project => break,
            (0, 1) | (0xFF, _) | (_, 0) => return None,
            _ => at = at.checked_sub(3 + *len as usize)?,
        }
    }
    let eco = rom.checked_add(1)?;
    match f.get(..8)? {
        b"Realtech" => {
            // Versione, quanti pezzi; poi tutti i chip, tutte le lunghezze, tutti i posti.
            let n = le16(f, 12)?;
            let k = (0..n).find(|k| le16(f, 14 + 2 * k) == Some(eco as usize))?;
            let (len, from) = (le16(f, 14 + 2 * (n + k))?, le32(f, 14 + 4 * n + 4 * k)? as usize);
            let mut p = f.get(from..from.checked_add(len)?)?.to_vec();
            let end = len.checked_sub(4)?;
            p[end..].copy_from_slice(&f[8..12]);
            Some(p)
        }
        b"RTBTCore" => {
            let (mut at, mut parts) = (20, Vec::new());
            for _ in 0..le32(f, 16)? {
                let (Some(kind), Some(len)) = (le32(f, at), le32(f, at + 4)) else { break };
                let Some(s) = f.get(at + 8..(at + 8).checked_add(len as usize)?) else { break };
                at += 8 + len as usize;
                // Pezzi, intestazioni finte, intestazioni firmate (solo con la chiave giusta).
                if !matches!(kind, 1..=3) || kind == 3 && key == 0 {
                    continue;
                }
                let mut i = 4;
                for _ in 0..le16(s, 0)? {
                    let (Some(h), Some(len)) = (s.get(i..i + 4), le32(s, i + 4)) else { break };
                    let Some(d) = s.get(i + 8..(i + 8).checked_add(len as usize)?) else { break };
                    i += 8 + len as usize;
                    if h[0] == eco && (kind != 3 || h[2] == key) {
                        parts.push((h[1], d));
                    }
                }
            }
            // Per priorità; a pari priorità l'ultimo letto va prima.
            parts.reverse();
            parts.sort_by_key(|p| p.0);
            let all: Vec<u8> = parts.iter().flat_map(|p| p.1).copied().collect();
            (!all.is_empty()).then_some(all)
        }
        _ => None,
    }
}

// ---- Intel

pub const INTEL: u16 = 0x8087;

/// Chi è un Intel nuovo (dal Typhoon Peak): valori con un nome.
#[derive(Default, Clone)]
struct Tlv {
    top: (u32, u32),
    bt: u32,
    /// 1 vergine, 2 programma intermedio, 3 programma vero.
    image: u8,
    /// Firma che vuole: 0 RSA, 1 ECDSA.
    engine: u8,
    id: String,
}

impl Tlv {
    fn read(mut b: &[u8]) -> Tlv {
        let mut t = Tlv::default();
        while let [k, n, rest @ ..] = b {
            let Some(v) = rest.get(..*n as usize) else { break };
            match (k, v) {
                (0x10, _) => t.top.0 = le32(v, 0).unwrap_or(0),
                (0x11, _) => t.top.1 = le32(v, 0).unwrap_or(0),
                (0x12, _) => t.bt = le32(v, 0).unwrap_or(0),
                (0x1C, [x, ..]) => t.image = *x,
                (0x2F, [x, ..]) => t.engine = *x,
                (0x50, _) => t.id = String::from_utf8_lossy(v).trim_end_matches('\0').into(),
                _ => {}
            }
            b = &rest[v.len()..];
        }
        t
    }

    fn variant(&self) -> u8 {
        (self.bt >> 16 & 0x3F) as u8
    }

    /// Nome del file, senza estensione.
    fn name(&self) -> String {
        let one = |x: u32| (((x & 0xFFF) << 4 | x >> 24 & 0xF) as u16).swap_bytes();
        let n = format!("intel/ibt-{:04x}-{:04x}", one(self.top.0), one(self.top.1));
        match (self.variant() >= 0x1E, self.image, self.id.as_str()) {
            (true, 1, _) => n + "-iml",
            (true, _, id) if !id.is_empty() => format!("{n}-{id}"),
            _ => n,
        }
    }
}

const NO_INTEL: Why = "manca il programma del controller Intel";

impl Chip {
    async fn intel(self) -> Result<Option<String>, Why> {
        let v = match self.ask(0xFC05, &[0xFF]).await {
            Ok(v) => v,
            // Alcuni, spenti dal sistema di prima, si svegliano solo con un reset.
            Err(_) => {
                _ = self.ask(0x0C03, &[]).await;
                self.ask(0xFC05, &[0xFF]).await?
            }
        };
        // Vecchio modo: 0x37, variante, revisione, programma, sua revisione, versione, toppa.
        if v.len() == 9 && v[0] == 0x37 {
            return match v[1] {
                7 | 8 => self.rom(&v).await,
                0x0B | 0x0C | 0x11..=0x14 => self.sfi(&v).await,
                _ => Err("controller Intel che non conosciamo"),
            };
        }
        let mut t = Tlv::read(&v);
        match (t.bt >> 8 & 0xFF, t.variant()) {
            (0x37, 0x11..=0x14) => {
                let v = self.ask(0xFC05, &[]).await?;
                if v.len() == 9 { self.sfi(&v).await } else { Err(REFUSED) }
            }
            (0x37, 0x17..=0x23) => {
                let mut name = None;
                // Al più due programmi: l'intermedio, poi quello vero.
                for _ in 0..2 {
                    if t.image == 3 {
                        break;
                    }
                    let n = t.name();
                    let f = (self.files)(&format!("{n}.sfi")).ok_or(NO_INTEL)?;
                    let at = self.header(f, t.variant(), t.engine).await?;
                    self.program(f, at).await?;
                    name = Some(n);
                    t = Tlv::read(&self.ask(0xFC05, &[0xFF]).await?);
                }
                if t.image != 3 {
                    return Err(REFUSED);
                }
                if let Some(n) = &name {
                    self.tune(n).await;
                }
                self.mask().await;
                Ok(name.map(|n| n + ".sfi"))
            }
            _ => Err("controller Intel che non conosciamo"),
        }
    }

    /// Quali avvisi suoi ci interessano: nessuno di prova.
    async fn mask(&self) {
        _ = self.ask(0xFC52, &[0x87, 0x0C, 0, 0, 0, 0, 0, 0]).await;
    }

    /// Le regolazioni di quel modello: senza, funziona lo stesso.
    async fn tune(&self, name: &str) {
        let mut f = (self.files)(&format!("{name}.ddc")).unwrap_or(&[]);
        while let Some(r) = f.first().and_then(|&n| f.get(..n as usize + 1)).filter(|r| r.len() >= 3) {
            _ = self.ask(0xFC8B, r).await;
            f = &f[r.len()..];
        }
    }

    /// Un pezzo di programma, dalla strada dei dati; a ognuno risponde.
    async fn secure(&self, kind: u8, b: &[u8]) -> Result<(), Why> {
        for c in b.chunks(252) {
            self.send(Send::Bulk(command(0xFC09, &[&[kind], c].concat())));
            if self.done(0xFC09).await?.first().is_some_and(|s| *s != 0) {
                return Err(REFUSED);
            }
        }
        Ok(())
    }

    /// Intestazione, chiave e firma; dà dove cominciano i comandi.
    async fn header(&self, f: &[u8], variant: u8, engine: u8) -> Result<usize, Why> {
        const RSA: usize = 644;
        // Tipo del pezzo, da dove, quanto.
        const OLD: [(u8, usize, usize); 3] = [(0, 0, 128), (3, 128, 256), (2, 388, 256)];
        const NEW: [(u8, usize, usize); 3] = [(0, RSA, 128), (3, RSA + 128, 96), (2, RSA + 224, 96)];
        const BOTH: [(u8, usize, usize); 5] = [(0, 0, 128), (3, 128, 96), (2, 224, 96), (5, 320, 52), (4, 372, 1744)];
        let (parts, at): (&[_], usize) = match (le32(f, 8), variant, engine) {
            (Some(0x1_0000), ..=0x14, 0) => (&OLD, RSA),
            (Some(0x1_0000), 0x17.., 0) => (&OLD, RSA + 320),
            (Some(0x1_0000), 0x17.., 1) if le32(f, RSA + 8) == Some(0x2_0000) => (&NEW, RSA + 320),
            (Some(0x6_9700), 0x20.., _) => (&BOTH, 2116),
            _ => return Err(BROKEN),
        };
        for &(kind, from, n) in parts {
            self.secure(kind, f.get(from..from + n).ok_or(BROKEN)?).await?;
        }
        Ok(at)
    }

    /// Il resto del file: comandi uno dietro l'altro, da mandare a gruppi lunghi un multiplo di 4. Poi si parte.
    async fn program(&self, f: &[u8], at: usize) -> Result<(), Why> {
        let (mut from, mut to, mut boot) = (at, at, 0);
        while to < f.len() {
            let end = to + 3 + *f.get(to + 2).ok_or(BROKEN)? as usize;
            let c = f.get(to..end).ok_or(BROKEN)?;
            if c[..2] == [0x0E, 0xFC] {
                boot = le32(c, 3).ok_or(BROKEN)?;
            }
            to = end;
            if (to - from) % 4 == 0 {
                self.secure(1, &f[from..to]).await?;
                from = to;
            }
        }
        // «Ricevuto tutto», con l'esito.
        let ok = self.wait(BOOT_MS, |e| matches!(e, [0xFF, _, 6, ..]).then(|| e.get(3) == Some(&0) && e.get(6) == Some(&0))).await;
        if !ok.ok_or(SILENT)? {
            return Err(REFUSED);
        }
        // A questo comando non risponde: risponde il programma nuovo, quando è pronto.
        self.send(Send::Command(command(0xFC01, &[&[0, 1, 0, 1][..], &boot.to_le_bytes()].concat())));
        self.wait(BOOT_MS, |e| matches!(e, [0xFF, _, 2, ..]).then_some(())).await.ok_or(SILENT)
    }

    /// Dal 2015 al 2020: un solo programma.
    async fn sfi(&self, v: &[u8]) -> Result<Option<String>, Why> {
        let mut out = None;
        if v[3] != 0x23 {
            let p = self.ask(0xFC0D, &[]).await?;
            // Uno che non risponde a ogni pezzo non lo sappiamo caricare.
            if p.get(20).is_none_or(|x| *x != 0) {
                return Err("controller Intel che non conosciamo");
            }
            let n = if v[1] < 0x11 { format!("intel/ibt-{}-{}", v[1], le16(&p, 3).unwrap_or(0)) } else { format!("intel/ibt-{}-{}-{}", v[1], v[2], v[4]) };
            let f = (self.files)(&format!("{n}.sfi")).ok_or(NO_INTEL)?;
            let at = self.header(f, v[1], 0).await?;
            self.program(f, at).await?;
            self.tune(&n).await;
            out = Some(n + ".sfi");
        }
        self.mask().await;
        Ok(out)
    }

    /// I primi (fino al 2015) hanno già un programma: il file sono comandi di correzione, ognuno con la risposta
    /// che deve avere. Senza file, o già corretto, va bene com'è.
    async fn rom(&self, v: &[u8]) -> Result<Option<String>, Why> {
        let full = format!("intel/ibt-hw-{:x}.{:x}.{:x}-fw-{:x}.{:x}.{:x}.{:x}.{:x}.bseq", v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]);
        let plain = format!("intel/ibt-hw-{:x}.{:x}.bseq", v[0], v[1]);
        let f = [full, plain].into_iter().find_map(|n| (self.files)(&n).map(|f| (n, f)));
        let Some((name, mut f)) = f.filter(|_| v[8] == 0) else { return Ok(None) };
        self.ask(0xFC11, &[1, 0]).await?;
        let (mut patched, mut ok) = (false, true);
        while ok && !f.is_empty() {
            let [1, a, b, n, rest @ ..] = f else { break };
            let Some(c) = rest.get(..*n as usize) else { break };
            patched |= [*a, *b] == [0x8E, 0xFC];
            f = &rest[c.len()..];
            // Conta l'ultimo degli eventi promessi.
            let mut want: &[u8] = &[];
            while let [2, _, n, ..] = f {
                let Some(e) = f.get(1..3 + *n as usize) else { return Err(BROKEN) };
                (want, f) = (e, &f[3 + *n as usize..]);
            }
            self.send(Send::Command(command(u16::from_le_bytes([*a, *b]), c)));
            ok = self.wait(REPLY_MS, |e| (e[0] == want[0]).then(|| e == want)).await.unwrap_or(false);
        }
        ok &= f.is_empty();
        // Fuori dal modo di fabbrica: con un riavvio che accende le correzioni, o le butta.
        self.ask(0xFC11, &[0, if !ok { 1 } else if patched { 2 } else { 0 }]).await?;
        Ok(ok.then_some(name))
    }
}

// ---- MediaTek

const MEDIATEK: u16 = 0x0E8D;
const NO_MEDIATEK: Why = "manca il programma del controller MediaTek";
/// Che cosa fa un comando suo.
const PATCH: u8 = 1;
const FUNCTION: u8 = 6;
const RESTART: u8 = 7;
const SEMAPHORE: u8 = 0x17;

impl Chip {
    /// Un comando suo; la risposta non arriva da sola: si chiede finché c'è. Dà il suo segno e il resto.
    async fn wmt(&self, op: u8, flag: u8, d: &[u8]) -> Result<(u8, Vec<u8>), Why> {
        let n = (d.len() as u16 + 1).to_le_bytes();
        self.send(Send::Command(command(0xFC6F, &[&[1, op, n[0], n[1], flag], d].concat())));
        let end = self.w.borrow().now + REPLY_MS;
        while self.w.borrow().now < end {
            // Evento, lunghezza, verso, comando, lunghezza, segno.
            if let Some(&[0xE4, _, _, o, _, _, f, ref rest @ ..]) = self.read(0xC0, 1, 48 << 16, 64).await.as_deref() {
                return if o == op { Ok((f, rest.to_vec())) } else { Err(REFUSED) };
            }
            self.sleep(1).await;
        }
        Err(SILENT)
    }

    async fn register(&self, at: u32) -> Result<u32, Why> {
        self.read(0xC0, 0x63, at, 4).await.and_then(|b| le32(&b, 0)).ok_or(SILENT)
    }

    async fn mediatek(self) -> Result<Option<String>, Why> {
        let old = self.register(0x8000_0008).await?;
        if matches!(old, 0x7663 | 0x7668) {
            return self.mediatek_old(old).await;
        }
        let (mut id, version, flavor) = (self.register(0x7001_0200).await?, self.register(0x8002_1004).await?, self.register(0x7001_0020).await?);
        // Il 7927 non sa dire chi è.
        if id == 0 {
            id = 0x6639;
        }
        let v = (version & 0xFF) + 1;
        let name = match id {
            0x6639 => format!("mediatek/mt7927/BT_RAM_CODE_MT6639_2_{v:x}_hdr.bin"),
            0x7925 => format!("mediatek/mt7925/BT_RAM_CODE_MT7925_1_{v:x}_hdr.bin"),
            0x7961 if flavor & 0x80 != 0 => format!("mediatek/BT_RAM_CODE_MT7961_1a_{v:x}_hdr.bin"),
            0x7961 | 0x7922 | 0x7902 => format!("mediatek/BT_RAM_CODE_MT{id:04x}_1_{v:x}_hdr.bin"),
            _ => return Err("controller MediaTek che non conosciamo"),
        };
        let f = (self.files)(&name).ok_or(NO_MEDIATEK)?;
        // Intestazione, descrizione (in fondo alla sua prima riga quanti pezzi), poi 64 byte per pezzo.
        for k in 0..le32(f, 44).ok_or(BROKEN)? as usize {
            let m = f.get(96 + 64 * k..160 + 64 * k).ok_or(BROKEN)?;
            let word = |at| le32(m, at).unwrap_or(0) as usize;
            let (from, len) = (word(4), word(16));
            // Sul 7927 gli altri pezzi sono del Wi-Fi.
            if len == 0 || id == 0x6639 && word(32) & 0xFF != 1 {
                continue;
            }
            let d = f.get(from..from.checked_add(len).ok_or(BROKEN)?).ok_or(BROKEN)?;
            let ask = [&[0], &m[12..]].concat();
            let mut state = 1;
            for _ in 0..20 {
                state = self.wmt(PATCH, 0, &ask).await?.0;
                if state != 1 {
                    break;
                }
                // Lo sta già caricando qualcun altro (il Wi-Fi dello stesso chip).
                self.sleep(100).await;
            }
            match state {
                2 => {}
                1 => return Err(SILENT),
                _ => self.pieces(d, 1).await?,
            }
        }
        self.sleep(100).await;
        self.send(Send::Write(0x5E, 2, 0x7401_1890, 0x0001_0001u32.to_le_bytes().to_vec()));
        self.wmt(FUNCTION, 0, &[1]).await?;
        Ok(Some(name))
    }

    /// Un pezzo di programma: primo, in mezzo, ultimo. `busy`: il segno che vuol dire «non adesso».
    async fn pieces(&self, d: &[u8], busy: u8) -> Result<(), Why> {
        let n = d.chunks(250).count();
        for (i, c) in d.chunks(250).enumerate() {
            let flag = if i == 0 { 1 } else if i + 1 == n { 3 } else { 2 };
            if self.wmt(PATCH, flag, c).await?.0 == busy {
                return Err(REFUSED);
            }
        }
        Ok(())
    }

    /// Prima del 2020.
    async fn mediatek_old(&self, id: u32) -> Result<Option<String>, Why> {
        let mut name = None;
        if self.wmt(SEMAPHORE, 1, &[]).await?.0 == 2 {
            let n = format!("mediatek/mt{id:x}pr2h.bin");
            let f = (self.files)(&n).ok_or(NO_MEDIATEK)?;
            self.wmt(FUNCTION, 3, &[1]).await?;
            self.pieces(f.get(30..).ok_or(BROKEN)?, 0xFF).await?;
            self.wmt(RESTART, 4, &[]).await?;
            self.sleep(12).await;
            name = Some(n);
        }
        let end = self.w.borrow().now + BOOT_MS;
        let on = loop {
            match self.wmt(FUNCTION, 4, &[0]).await?.1.first_chunk() {
                Some([4, 4]) => break true,
                Some([4, 0x20]) if self.w.borrow().now < end => self.sleep(2).await,
                _ => break false,
            }
        };
        if !on {
            self.wmt(FUNCTION, 0, &[1]).await?;
        }
        // Quando può dormire fra un comando e l'altro.
        _ = self.ask(0xFC7A, &[5, 0x40, 6, 0x40, 6, 0, 0]).await;
        Ok(name)
    }
}

// ---- Qualcomm

const NO_QUALCOMM: Why = "manca il programma del controller Qualcomm";

/// Versione della memoria fissa, e quanta intestazione hanno le correzioni.
const ROMS: [(u32, usize); 10] = [(0x100, 20), (0x101, 20), (0x200, 28), (0x201, 28), (0x300, 28), (0x302, 28), (0x13_0100, 40), (0x13_0200, 40), (0x13_0201, 40), (0x19_0200, 40)];

impl Chip {
    async fn qualcomm(self) -> Result<Option<String>, Why> {
        let version = || async { self.read(0xC0, 9, 0, 24).await.filter(|v| v.len() >= 20).ok_or(SILENT) };
        let mut v = version().await?;
        let rom = le32(&v, 0).unwrap_or(0);
        // Uno più nuovo di questi si prova così com'è.
        let Some(&(_, head)) = ROMS.iter().find(|r| r.0 == rom) else {
            return if rom >> 16 != 0 { Ok(None) } else { Err("controller Qualcomm che non conosciamo") };
        };
        let state = *self.read(0xC0, 5, 0, 1).await.as_ref().and_then(|s| s.first()).ok_or(SILENT)?;
        let mut name = None;
        if state & 0x80 == 0 {
            let n = format!("qca/rampatch_usb_{rom:08x}.bin");
            let f = (self.files)(&n).ok_or(NO_QUALCOMM)?;
            // Dev'essere per lui, e più nuovo di ciò che ha: versione alta, bassa, numero.
            let at = if head == 20 { 8 } else { 16 };
            let word = |i: usize| le16(f, at + i).unwrap_or(0) as u32;
            let hi = if rom >> 16 != 0 { word(0) << 16 } else { 0 };
            if hi | word(2) != rom || word(4) <= le32(&v, 4).unwrap_or(0) {
                return Err(BROKEN);
            }
            self.dfu(f, head).await?;
            v = version().await?;
            name = Some(n);
        }
        if state & 0x40 == 0 {
            let mut n = format!("qca/nvm_usb_{rom:08x}");
            let plain = format!("{n}.bin");
            // Più schede con lo stesso chip: ognuna le sue regolazioni.
            if le16(&v, 14).unwrap_or(0) >> 8 == 0x80 {
                if matches!(le32(&v, 8), Some(0x400C_1200 | 0x400C_1211)) {
                    n += "_gf";
                }
                if v[12] | v[13] != 0 {
                    n = format!("{n}_{:02x}{:02x}", v[12], v[13]);
                }
            }
            let f = (self.files)(&(n + ".bin")).or_else(|| (self.files)(&plain)).ok_or(NO_QUALCOMM)?;
            self.dfu(f, 4).await?;
            // I nuovi ripartono.
            self.sleep(if rom >= 0x13_0201 { 200 } else { 20 }).await;
        }
        Ok(name)
    }

    /// Intestazione come richiesta di controllo, il resto come dati.
    async fn dfu(&self, f: &[u8], head: usize) -> Result<(), Why> {
        let (h, body) = f.split_at_checked(head).ok_or(BROKEN)?;
        self.send(Send::Write(0x40, 1, 0, h.to_vec()));
        self.sleep(20).await;
        self.send(Send::Bulk(body.to_vec()));
        Ok(())
    }
}

/// Schede con un chip loro ma vendute da altri (elenco: `btusb` di Linux 7.3).
#[rustfmt::skip]
const MEDIATEKS: [u32; 80] = [
    0x043E_3109, 0x043E_310C, 0x0489_E0C8, 0x0489_E0CD, 0x0489_E0D8, 0x0489_E0D9, 0x0489_E0E0, 0x0489_E0E2, 0x0489_E0E4,
    0x0489_E0F1, 0x0489_E0F2, 0x0489_E0F5, 0x0489_E0F6, 0x0489_E0FA, 0x0489_E102, 0x0489_E10F, 0x0489_E110, 0x0489_E111,
    0x0489_E113, 0x0489_E116, 0x0489_E118, 0x0489_E11D, 0x0489_E11E, 0x0489_E124, 0x0489_E134, 0x0489_E135, 0x0489_E139,
    0x0489_E13A, 0x0489_E14E, 0x0489_E14F, 0x0489_E150, 0x0489_E151, 0x0489_E152, 0x0489_E153, 0x0489_E156, 0x0489_E158,
    0x0489_E170, 0x0489_E174, 0x04CA_3801, 0x04CA_3802, 0x04CA_3804, 0x04CA_3807, 0x04CA_38E4, 0x13D3_3560, 0x13D3_3563,
    0x13D3_3564, 0x13D3_3567, 0x13D3_3568, 0x13D3_3576, 0x13D3_3578, 0x13D3_3579, 0x13D3_3580, 0x13D3_3583, 0x13D3_3584,
    0x13D3_3585, 0x13D3_3588, 0x13D3_3594, 0x13D3_3596, 0x13D3_3602, 0x13D3_3603, 0x13D3_3604, 0x13D3_3605, 0x13D3_3606,
    0x13D3_3607, 0x13D3_3608, 0x13D3_3609, 0x13D3_3610, 0x13D3_3613, 0x13D3_3614, 0x13D3_3615, 0x13D3_3620, 0x13D3_3621,
    0x13D3_3622, 0x13D3_3625, 0x13D3_3627, 0x13D3_3628, 0x13D3_3630, 0x13D3_3633, 0x2C7C_7009, 0x35F5_7922,
];
#[rustfmt::skip]
const QUALCOMMS: [u32; 75] = [
    0x0489_E092, 0x0489_E09F, 0x0489_E0A2, 0x0489_E0C7, 0x0489_E0C9, 0x0489_E0CA, 0x0489_E0CB, 0x0489_E0CC, 0x0489_E0CE,
    0x0489_E0D0, 0x0489_E0D6, 0x0489_E0DE, 0x0489_E0DF, 0x0489_E0E1, 0x0489_E0E3, 0x0489_E0EA, 0x0489_E0EC, 0x0489_E0F3,
    0x0489_E0FC, 0x0489_E100, 0x0489_E103, 0x0489_E10A, 0x0489_E10D, 0x0489_E11B, 0x0489_E11C, 0x0489_E11F, 0x0489_E141,
    0x0489_E14A, 0x0489_E14B, 0x0489_E14D, 0x04CA_3011, 0x04CA_3015, 0x04CA_3016, 0x04CA_301A, 0x04CA_3021, 0x04CA_3022,
    0x04CA_3023, 0x04CA_3024, 0x04CA_3A22, 0x04CA_3A24, 0x04CA_3A26, 0x04CA_3A27, 0x0CF3_535B, 0x0CF3_E007, 0x0CF3_E009,
    0x0CF3_E010, 0x0CF3_E300, 0x0CF3_E301, 0x0CF3_E360, 0x0CF3_E500, 0x0CF3_E600, 0x0CF3_E700, 0x10AB_9108, 0x10AB_9109,
    0x10AB_9208, 0x10AB_9209, 0x10AB_9308, 0x10AB_9309, 0x10AB_9408, 0x10AB_9409, 0x10AB_9508, 0x10AB_9509, 0x10AB_9608,
    0x10AB_9609, 0x10AB_9F09, 0x13D3_3491, 0x13D3_3496, 0x13D3_3501, 0x13D3_3503, 0x13D3_3623, 0x13D3_3624, 0x28DE_1401,
    0x2C7C_0130, 0x2C7C_0131, 0x2C7C_0132,
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    /// Un chip finto: risponde ai comandi e mette da parte il programma. `boot`: gli avvii fatti.
    #[derive(Default)]
    struct Fake {
        version: Vec<u8>,
        tlv: Vec<Vec<u8>>,
        stage: usize,
        got: Vec<u8>,
        kinds: Vec<(u8, usize)>,
        other: Vec<u16>,
        boot: Vec<u8>,
        end: bool,
    }

    impl Fake {
        fn answer(&mut self, s: &Send) -> Vec<Vec<u8>> {
            let (c, bulk) = match s {
                Send::Command(c) => (c, false),
                Send::Bulk(c) => (c, true),
                _ => panic!("{s:?}"),
            };
            let (op, p) = (u16::from_le_bytes([c[0], c[1]]), &c[3..]);
            assert_eq!((c[2] as usize, bulk), (p.len(), op == 0xFC09));
            let ok = |r: &[u8]| vec![[&[0x0E, 4 + r.len() as u8, 1, c[0], c[1], 0], r].concat()];
            match op {
                0x1001 => ok(&self.version),
                0xFC05 if !self.tlv.is_empty() && !p.is_empty() => ok(&self.tlv[self.stage]),
                0xFC05 => ok(&self.version),
                0xFC6D => ok(&[1]),
                0xFC61 => vec![vec![0x0F, 4, 1, 1, c[0], c[1]]],
                0xFC20 => {
                    let i = self.kinds.len();
                    assert!(!self.end && p[0] & 0x7F == if i < 128 { i } else { (i - 1) % 127 + 1 } as u8);
                    self.end = p[0] & 0x80 != 0;
                    self.kinds.push((p[0], p.len() - 1));
                    self.got.extend_from_slice(&p[1..]);
                    ok(&p[..1])
                }
                0xFC0D => ok(&[0, 0, 0, 16, 0, 1, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 0, 0, 0, 0, 0]),
                0xFC09 => {
                    self.kinds.push((p[0], p.len() - 1));
                    if p[0] == 1 {
                        self.got.extend_from_slice(&p[1..]);
                    }
                    ok(&[])
                }
                0xFC01 => {
                    (self.boot, self.stage) = (p.to_vec(), self.stage + 1);
                    vec![vec![0xFF, 7, 2, 0, 1, 0, 0, 0, 0]]
                }
                _ => {
                    self.other.push(op);
                    ok(&[])
                }
            }
        }
    }

    /// Fa girare un caricamento col chip finto; `done`: dopo quanti byte di programma il chip dice «tutto».
    fn run(vendor: u16, files: Files, f: &mut Fake, done: usize) -> Result<Option<String>, Why> {
        let mut s = Setup::new(vendor, 0, files);
        for t in 0..40_000 {
            if let Some(r) = s.tick(t) {
                return r;
            }
            while let Some(x) = s.out() {
                let was = f.got.len();
                f.answer(&x).iter().for_each(|e| s.event(e));
                if vendor == INTEL && was < done * (f.stage + 1) && f.got.len() >= done * (f.stage + 1) {
                    s.event(&[0xFF, 5, 6, 0, 9, 0xFC, 0]);
                }
            }
        }
        panic!("non finisce")
    }

    fn realtek(name: &str) -> Option<&'static [u8]> {
        let mut f = Vec::new();
        match name {
            "rtl_bt/rtl8761bu_fw.bin" => {
                f.extend_from_slice(b"Realtech\x11\x22\x33\x44\x02\0\x01\0\x02\0");
                f.extend_from_slice(&[10, 0, 0x40, 0x9C]);
                f.extend_from_slice(&[30, 0, 0, 0, 40, 0, 0, 0]);
                f.resize(40, 9);
                f.extend((0..40_000).map(|i| i as u8));
            }
            "rtl_bt/rtl8852cu_fw_v2.bin" => {
                f.extend_from_slice(b"RTBTCore\0\0\0\0\0\0\0\0\x02\0\0\0");
                // Due pezzi nostri con priorità al contrario, uno di un altro chip; poi una firma da saltare.
                let mut s = vec![3, 0, 0, 0];
                for (eco, prio, d) in [(2, 9, b"dopo"), (1, 1, b"noi!"), (2, 3, b"pri ")] {
                    s.extend_from_slice(&[eco, prio, 0, 0, 4, 0, 0, 0]);
                    s.extend_from_slice(d);
                }
                f.extend_from_slice(&[1, 0, 0, 0, s.len() as u8, 0, 0, 0]);
                f.extend_from_slice(&s);
                f.extend_from_slice(&[3, 0, 0, 0, 12, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
            }
            n if n.ends_with("_config.bin") => return Some(&[0x55, 0xAB, 0x23, 0x87, 0, 0]),
            _ => return None,
        }
        let id = if name.contains("8761") { 14 } else { 25 };
        f.extend_from_slice(&[7, 7, 0, 2, 5, id, 1, 0, 0x51, 4, 0xFD, 0x77]);
        // Nota in più, da saltare: due byte di dati, un dato, lunghezza 2, tipo 5.
        let n = f.len() - 12;
        f[n..n + 8].copy_from_slice(&[id, 1, 0, 7, 7, 0, 2, 5]);
        Some(f.leak())
    }

    #[test]
    fn realtek_nei_due_formati() {
        let mut f = Fake { version: vec![10, 0x0B, 0, 10, 0x5D, 0, 0x61, 0x87], ..Default::default() };
        assert_eq!(run(0x0BDA, realtek, &mut f, 0), Ok(Some("rtl8761bu_fw.bin".into())));
        // La versione al posto degli ultimi 4 byte, poi la configurazione.
        assert!(f.end && f.got.len() == 40_006 && f.got[5] == 5 && f.got[39_996..] == [0x11, 0x22, 0x33, 0x44, 0x55, 0xAB, 0x23, 0x87, 0, 0]);
        let mut f = Fake { version: vec![12, 0x0C, 0, 12, 0x5D, 0, 0x52, 0x88], ..Default::default() };
        assert!(run(0x0BDA, realtek, &mut f, 0).is_ok() && f.got[..8] == *b"pri dopo");
        // Senza file, o di un altro produttore.
        let mut f = Fake { version: vec![10, 0x0A, 0, 10, 0x5D, 0, 0x61, 0x87], ..Default::default() };
        assert_eq!(run(0x0BDA, |_| None, &mut f, 0), Ok(None));
        assert_eq!(f.other, [0x0C03, 0xFC66]);
        let mut f = Fake { version: vec![10, 0, 0, 10, 0x0A, 0, 0, 0], ..Default::default() };
        assert_eq!(run(0x0A12, |_| None, &mut f, 0), Ok(None));
        // File tagliati o rovinati: mai un guasto.
        for name in ["rtl_bt/rtl8761bu_fw.bin", "rtl_bt/rtl8852cu_fw_v2.bin"] {
            let b = realtek(name).unwrap();
            for i in 0..b.len().min(400) {
                let mut x = b.to_vec();
                x[i] ^= 0xFF;
                pick(&x, 14, 1, 1);
                pick(&x, 25, 1, 2);
                x.drain(i..i + 1);
                pick(&x, 14, 1, 0);
            }
        }
    }

    const CODE: usize = 600;

    fn intel(name: &str) -> Option<&'static [u8]> {
        let two = name.contains("0040") || name.contains("0190");
        let mut f = vec![1; if two { 964 } else { 644 }];
        f[8..12].copy_from_slice(&0x1_0000u32.to_le_bytes());
        if two {
            f[652..656].copy_from_slice(&0x2_0000u32.to_le_bytes());
        }
        match name {
            "intel/ibt-18-16-1.sfi" | "intel/ibt-0040-0041.sfi" | "intel/ibt-0190-0041-iml.sfi" | "intel/ibt-0190-0041-usb.sfi" => {}
            "intel/ibt-hw-37.8.bseq" => {
                return Some(&[1, 0x8E, 0xFC, 2, 7, 7, 2, 0x0E, 4, 1, 0x8E, 0xFC, 0, 1, 0x8B, 0xFC, 0, 2, 0x0E, 4, 1, 0x8B, 0xFC, 0]);
            }
            n if n.ends_with(".ddc") => return Some(&[3, 1, 2, 3, 2, 4, 5]),
            _ => return None,
        }
        // Dove si parte, un comando storto da unire al prossimo, poi il resto.
        let at = f.len();
        f.extend_from_slice(&[0x0E, 0xFC, 9, 0, 0x10, 0x04, 0, 1, 2, 3, 0, 0, 0x02, 0xFC, 1, 0]);
        while f.len() < at + CODE {
            f.extend_from_slice(&[0x8E, 0xFC, 5, 1, 2, 3, 4, 5]);
        }
        Some(f.leak())
    }

    #[test]
    fn intel_di_ogni_epoca() {
        // Dal 2015: variante 0x12, bootloader.
        let mut f = Fake { version: vec![0x37, 0x12, 16, 6, 1, 0, 0, 0, 0], ..Default::default() };
        assert_eq!(run(INTEL, intel, &mut f, CODE), Ok(Some("intel/ibt-18-16-1.sfi".into())));
        assert_eq!(f.kinds[..5], [(0, 128), (3, 252), (3, 4), (2, 252), (2, 4)]);
        assert_eq!((f.got.len(), &f.boot[..], &f.other[..]), (CODE, &[0, 1, 0, 1, 0, 0x10, 4, 0][..], &[0xFC8B, 0xFC8B, 0xFC52][..]));
        // Già acceso: niente da fare.
        let mut f = Fake { version: vec![0x37, 0x12, 16, 0x23, 1, 0, 0, 0, 0], ..Default::default() };
        assert_eq!((run(INTEL, intel, &mut f, CODE), f.got.len()), (Ok(None), 0));
        // I nuovi: nomi dai due chip, firma ECDSA, uno o due programmi.
        let tlv = |bt: u8, top: u8, image: u8, id: &[u8]| {
            let mut v = vec![0x10, 4, top, 4, 0, 0, 0x11, 4, 0x10, 4, 0, 1, 0x12, 4, 0, 0x37, bt, 0, 0x1C, 1, image, 0x2F, 1, 1];
            v[2..6].copy_from_slice(&match top { 0 => [0, 4, 0, 0], _ => [0x00, 0x09, 0, 1] });
            v[8..12].copy_from_slice(&[0x10, 4, 0, 0]);
            v.extend_from_slice(id);
            v
        };
        let mut f = Fake { tlv: vec![tlv(0x17, 0, 1, &[]), tlv(0x17, 0, 3, &[])], ..Default::default() };
        assert_eq!(run(INTEL, intel, &mut f, CODE), Ok(Some("intel/ibt-0040-0041.sfi".into())));
        assert_eq!(f.kinds[..3], [(0, 128), (3, 96), (2, 96)]);
        let usb = [0x50, 4, b'u', b's', b'b', 0];
        let mut f = Fake { tlv: vec![tlv(0x1E, 1, 1, &[]), tlv(0x1E, 1, 2, &usb), tlv(0x1E, 1, 3, &usb)], ..Default::default() };
        assert_eq!(run(INTEL, intel, &mut f, CODE), Ok(Some("intel/ibt-0190-0041-usb.sfi".into())));
        assert_eq!(f.stage, 2);
        // Il file manca.
        let mut f = Fake { tlv: vec![tlv(0x17, 1, 1, &[])], ..Default::default() };
        assert_eq!(run(INTEL, |_| None, &mut f, CODE), Err(NO_INTEL));
        // Prima del 2015: correzioni, e fuori dal modo di fabbrica.
        let mut f = Fake { version: vec![0x37, 8, 0x10, 0x22, 0x50, 0x19, 0x14, 0x0F, 0], ..Default::default() };
        assert_eq!(run(INTEL, intel, &mut f, CODE), Ok(Some("intel/ibt-hw-37.8.bseq".into())));
        assert_eq!(f.other, [0xFC11, 0xFC8E, 0xFC8B, 0xFC11]);
    }

    /// Porta avanti `s` finché finisce: `f` risponde alle letture.
    fn drive(mut s: Setup, mut f: impl FnMut(&Send) -> Option<Vec<u8>>) -> Result<Option<String>, Why> {
        for t in 0..60_000 {
            if let Some(r) = s.tick(t) {
                return r;
            }
            while let Some(x) = s.out() {
                let a = f(&x);
                match x {
                    Send::Read(..) => s.read(a),
                    Send::Command(c) if c[..2] != [0x6F, 0xFC] => s.event(&[0x0E, 4, 1, c[0], c[1], 0]),
                    _ => {}
                }
            }
        }
        panic!("non finisce")
    }

    #[test]
    fn mediatek_vecchi_e_nuovi() {
        // Due pezzi utili (600 byte e 10) e uno del Wi-Fi; il secondo c'è già.
        let new = |name: &str| -> Option<&'static [u8]> {
            if !name.ends_with("MT6639_2_1_hdr.bin") {
                return None;
            }
            let mut f = vec![0; 96 + 64 * 3];
            f[44] = 3;
            for (k, (from, len, kind)) in [(288u32, 600u32, 1u8), (888, 10, 2), (898, 10, 1)].into_iter().enumerate() {
                let m = &mut f[96 + 64 * k..];
                m[4..8].copy_from_slice(&from.to_le_bytes());
                (m[12], m[32]) = (k as u8, kind);
                m[16..20].copy_from_slice(&len.to_le_bytes());
            }
            f.extend((0..620).map(|i| i as u8));
            Some(f.leak())
        };
        let (mut got, mut flags, mut last, mut empty, mut on) = (Vec::new(), Vec::new(), Vec::new(), 0, 0);
        let r = drive(Setup::new(0x0489, 0xE13A, new), |s| match s {
            Send::Command(c) => {
                assert_eq!((&c[..2], c[2] as usize, c[3], c[5] as usize), (&[0x6F, 0xFC][..], c.len() - 3, 1, c.len() - 7));
                (last, empty) = (c.clone(), 1);
                None
            }
            // Il chip che non si riconosce dice zero.
            Send::Read(0xC0, 0x63, ..) => Some(vec![0; 4]),
            Send::Read(0xC0, 1, 0x30_0000, 64) if empty > 0 => {
                empty -= 1;
                Some(vec![])
            }
            Send::Read(0xC0, 1, 0x30_0000, 64) => {
                let (op, flag, d) = (last[4], last[7], &last[8..]);
                let mut f = 0;
                match (op, flag) {
                    (1, 0) => {
                        assert_eq!(d.len(), 53);
                        f = if d[1] == 2 { 2 } else { 0 };
                        flags.push(d[1]);
                    }
                    (1, k) => {
                        flags.push(10 + k);
                        got.extend_from_slice(d);
                    }
                    (6, 0) => on += d[0],
                    _ => panic!(),
                }
                Some(vec![0xE4, 5, 2, op, 1, 0, f])
            }
            Send::Write(0x5E, 2, 0x7401_1890, d) => {
                assert_eq!(d[..], [1, 0, 1, 0]);
                None
            }
            _ => panic!("{s:?}"),
        });
        assert_eq!(r, Ok(Some("mediatek/mt7927/BT_RAM_CODE_MT6639_2_1_hdr.bin".into())));
        assert_eq!((flags, on, got.len(), got[599]), (vec![0, 11, 12, 13, 2], 1, 600, 87));
        // Di prima: chiede, carica, aspetta e accende.
        let old = |name: &str| (name == "mediatek/mt7668pr2h.bin").then_some(&[7u8; 630][..]);
        let (mut last, mut seen, mut asked) = (Vec::new(), Vec::new(), 0);
        let r = drive(Setup::new(MEDIATEK, 0x7668, old), |s| match s {
            Send::Command(c) => {
                last = c.clone();
                None
            }
            Send::Read(_, 0x63, ..) => Some(0x7668u32.to_le_bytes().to_vec()),
            Send::Read(..) => {
                let (op, flag) = (last[4], last[7]);
                seen.push((op, flag));
                asked += (op == 6 && flag == 4) as u8;
                let state: &[u8] = if op == 6 && flag == 4 { if asked == 1 { &[4, 0x20] } else { &[0, 0] } } else { &[] };
                Some([&[0xE4, 5, 2, op, 1, 0, if op == 0x17 { 2 } else { 0 }], state].concat())
            }
            _ => panic!("{s:?}"),
        });
        assert_eq!(r, Ok(Some("mediatek/mt7668pr2h.bin".into())));
        assert_eq!(seen, [(0x17, 1), (6, 3), (1, 1), (1, 2), (1, 3), (7, 4), (6, 4), (6, 4), (6, 0)]);
        assert_eq!(drive(Setup::new(MEDIATEK, 1, |_| None), |_| None), Err(SILENT));
    }

    #[test]
    fn qualcomm_con_le_sue_regolazioni() {
        let files = |name: &str| -> Option<&'static [u8]> {
            match name {
                "qca/rampatch_usb_00130201.bin" => {
                    let mut f = vec![5; 5000];
                    f[16..22].copy_from_slice(&[0x13, 0, 1, 2, 9, 0]);
                    Some(f.leak())
                }
                "qca/nvm_usb_00130201_gf_010a.bin" => Some(&[1; 100]),
                "qca/nvm_usb_00130201.bin" => Some(&[2; 100]),
                _ => None,
            }
        };
        let run = |board: u8, state: u8, patch: u8| {
            let mut sent = Vec::new();
            let r = drive(Setup::new(0x0489, 0xE0C7, files), |s| match s {
                Send::Read(0xC0, 9, 0, 24) => {
                    let mut v = vec![0; 24];
                    v[..4].copy_from_slice(&0x13_0201u32.to_le_bytes());
                    v[4] = patch;
                    v[8..12].copy_from_slice(&0x400C_1211u32.to_le_bytes());
                    (v[12], v[13], v[15]) = (1, board, 0x80);
                    Some(v)
                }
                Send::Read(0xC0, 5, 0, 1) => Some(vec![state]),
                Send::Write(0x40, 1, 0, d) | Send::Bulk(d) => {
                    sent.push((d[0], d.len()));
                    None
                }
                _ => panic!("{s:?}"),
            });
            (r, sent)
        };
        let name = || Ok(Some("qca/rampatch_usb_00130201.bin".into()));
        assert_eq!(run(10, 0, 3), (name(), vec![(5, 40), (5, 4960), (1, 4), (1, 96)]));
        // Una scheda sconosciuta usa le regolazioni comuni; una già a posto non riceve niente.
        assert_eq!(run(77, 0x80, 3), (Ok(None), vec![(2, 4), (2, 96)]));
        assert_eq!(run(10, 0xC0, 3), (Ok(None), vec![]));
        assert_eq!(run(10, 0, 9), (Err(BROKEN), vec![]));
    }
}
