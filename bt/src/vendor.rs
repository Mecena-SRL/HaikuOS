//! Il firmware del produttore. Quasi tutti i controller dentro i portatili si accendono con un programma minimo in
//! ROM e vogliono il resto a ogni accensione, prima di `Init`: qui c'è come lo vuole ogni marca. Senza hardware: i
//! byte li sposta il driver USB (`Ask`), i file glieli dà chi li custodisce (`Files`). Ogni procedura si legge
//! dall'alto in basso, come i collegamenti di `host`.
//!
//! Da dove viene. Intel: `iwmbtfw`; Realtek: `rtlbtfw`, tutti e due di FreeBSD (BSD-2-Clause, Copyright (c) 2013
//! Adrian Chadd, 2019 Vladimir Kondratyev, 2023 Future Crew LLC), con qualche riscontro in bumble di Google (Apache
//! 2.0). MediaTek: `btmtk.c` di Linux (ISC, Copyright (C) 2021 MediaTek Inc.). Qualcomm: codice nostro, dal
//! comportamento osservato. Testi delle licenze in `firmware/bluetooth/SOURCE.md`. I Broadcom dei Mac hanno già tutto
//! dentro; quelli dei PC vorrebbero un file che nessuno può ridistribuire, e vanno avanti con la loro ROM.
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};

use crate::{event, op, Event};

/// Il numero USB di Intel: mentre prende il firmware risponde sulla pipe dei dati, non su quella degli eventi.
pub const INTEL: u16 = 0x8087;
/// Chi monta moduli MediaTek: a loro si può chiedere il numero del chip.
const MEDIATEK: [u16; 7] = [0x0E8D, 0x0489, 0x13D3, 0x04CA, 0x043E, 0x2C7C, 0x35F5];

/// Una richiesta di controllo: tipo, richiesta, valore, indice.
pub type Setup = (u8, u8, u16, u16);

/// Che cosa deve fare il driver USB, una cosa dopo l'altra.
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// Un comando HCI.
    Command(Vec<u8>),
    /// Byte così come sono sulla pipe dei dati, in uscita. Non aspettano risposta.
    Bulk(Vec<u8>),
    /// Richieste di controllo: a ognuna segue `Loader::answer`.
    Write(Setup, Vec<u8>),
    Read(Setup, usize),
}

/// I file di un archivio: nome e contenuto. Vuoto se non c'è.
pub type Files = fn(&str) -> Vec<(String, Vec<u8>)>;
/// Il firmware caricato (`None`: non gliene serve), o perché no.
pub type Done = Result<Option<String>, String>;

#[derive(Default)]
struct State {
    /// Microsecondi.
    now: u64,
    asks: VecDeque<Ask>,
    heard: VecDeque<Vec<u8>>,
    answer: Option<Option<Vec<u8>>>,
}

struct Port {
    s: RefCell<State>,
    files: Files,
}

pub struct Loader {
    p: Rc<Port>,
    task: Pin<Box<dyn Future<Output = Done>>>,
}

impl Loader {
    pub fn new(vid: u16, pid: u16, files: Files) -> Loader {
        let p = Rc::new(Port { s: RefCell::default(), files });
        Loader { task: Box::pin(run(p.clone(), vid, pid)), p }
    }

    /// Un evento, da qualunque pipe.
    pub fn event(&self, e: &[u8]) {
        let h = &mut self.p.s.borrow_mut().heard;
        if h.len() == 32 {
            h.pop_front();
        }
        h.push_back(e.to_vec());
    }

    /// Com'è finita la `Write` o la `Read` appena presa: i byte letti, o niente se è stata rifiutata.
    pub fn answer(&self, a: Option<Vec<u8>>) {
        self.p.s.borrow_mut().answer = Some(a);
    }

    /// La prossima cosa da fare, se `free` lo permette: ciò che non è `Bulk` aspetta che i `Bulk` siano usciti.
    pub fn ask(&self, free: impl Fn(&Ask) -> bool) -> Option<Ask> {
        let a = &mut self.p.s.borrow_mut().asks;
        a.front().is_some_and(free).then(|| a.pop_front())?
    }

    /// Un giro, all'istante `now` (microsecondi). Quando dice com'è andata, ha finito.
    pub fn turn(&mut self, now: u64) -> Option<Done> {
        self.p.s.borrow_mut().now = now;
        match self.task.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(r) => Some(r),
            Poll::Pending => None,
        }
    }
}

fn packet(op: u16, p: &[u8]) -> Vec<u8> {
    let mut c = vec![0; 3 + p.len()];
    crate::command(&mut c, op, p);
    c
}

fn u16at(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

impl Port {
    async fn wait<T>(&self, us: u64, mut f: impl FnMut(&mut State) -> Option<T>) -> Option<T> {
        let end = self.s.borrow().now + us;
        core::future::poll_fn(|_| {
            let mut s = self.s.borrow_mut();
            match f(&mut s) {
                Some(v) => Poll::Ready(Some(v)),
                None if s.now >= end => Poll::Ready(None),
                None => Poll::Pending,
            }
        })
        .await
    }

    async fn pause(&self, us: u64) {
        self.wait(us, |_| None::<()>).await;
    }

    fn send(&self, a: Ask) {
        self.s.borrow_mut().asks.push_back(a);
    }

    /// Il primo evento che va bene a `f`; gli altri restano per chi li aspetta.
    async fn heard<T>(&self, us: u64, f: impl Fn(&[u8]) -> Option<T>) -> Option<T> {
        self.wait(us, |s| {
            let (k, v) = s.heard.iter().enumerate().find_map(|(k, e)| Some((k, f(e)?)))?;
            s.heard.remove(k);
            Some(v)
        })
        .await
    }

    /// La risposta al comando `op`: quanti altri ne può prendere, e i parametri dopo lo stato.
    async fn reply(&self, op: u16) -> Result<(u8, Vec<u8>), String> {
        let r = self.heard(2_000_000, |e| match event(e)? {
            Event::Complete { op: o, status, ret } if o == op => Some((e[2], status, ret.to_vec())),
            Event::Status { op: o, status } if o == op && status != 0 => Some((1, status, Vec::new())),
            _ => None,
        });
        match r.await {
            Some((room, 0, ret)) => Ok((room, ret)),
            Some((_, status, _)) => Err(format!("comando {op:04x} rifiutato ({status:02x})")),
            None => Err(format!("nessuna risposta al comando {op:04x}")),
        }
    }

    async fn command(&self, op: u16, p: &[u8]) -> Result<Vec<u8>, String> {
        self.send(Ask::Command(packet(op, p)));
        Ok(self.reply(op).await?.1)
    }

    async fn read(&self, s: Setup, n: usize) -> Option<Vec<u8>> {
        self.send(Ask::Read(s, n));
        self.wait(5_000_000, |s| s.answer.take()).await?
    }

    async fn write(&self, s: Setup, d: &[u8]) -> Result<(), String> {
        self.send(Ask::Write(s, d.to_vec()));
        self.wait(5_000_000, |s| s.answer.take()).await.flatten().map(|_| ()).ok_or_else(|| "richiesta USB rifiutata".into())
    }

    /// Il primo dei `names` che c'è nell'archivio.
    fn file(&self, archive: &str, names: &[&str]) -> Result<(String, Vec<u8>), String> {
        let mut v = (self.files)(archive);
        let k = names.iter().find_map(|n| v.iter().position(|f| f.0 == *n));
        k.map(|k| v.swap_remove(k)).ok_or_else(|| format!("manca {}", names[0]))
    }
}

async fn run(p: Rc<Port>, vid: u16, pid: u16) -> Done {
    if vid == INTEL {
        return intel(&p, pid).await;
    }
    // MediaTek senza firmware non sa che cos'è un comando HCI: prima il numero del chip. Gli altri rifiutano.
    if MEDIATEK.contains(&vid) {
        // I primi lo tengono altrove.
        let first = chip(&p, 0x8000_0008).await.filter(|c| matches!(c, 0x7663 | 0x7668));
        match if first.is_some() { first } else { chip(&p, 0x7001_0200).await } {
            Some(chip @ (0x7663 | 0x7668)) => return mediatek_old(&p, chip).await,
            Some(chip @ (0x7902 | 0x7922 | 0x7925 | 0x7961)) => return mediatek(&p, chip).await,
            _ => {}
        }
    }
    let _ = p.command(op::RESET, &[]).await;
    // I Broadcom rispondono prima di aver finito: 100 ms.
    p.pause(100_000).await;
    match p.command(op::READ_LOCAL_VERSION, &[]).await {
        Ok(v) if u16at(&v, 4) == Some(0x5D) => realtek(&p, &v).await,
        Ok(v) if !matches!(u16at(&v, 4), Some(0x1D | 0x45)) => Ok(None),
        _ => qualcomm(&p).await,
    }
}

/// Gli archivi Intel, col nome che il controller chiede e il file che vale per lui: molti sono uguali.
const SFI: [(&str, &str, &[&str]); 20] = [
    ("intel-8", "ibt-11-5", &[]),
    ("intel-8", "ibt-12-16", &[]),
    ("intel-9", "ibt-17-0-1", &["ibt-18-0-1"]),
    ("intel-9", "ibt-17-16-1", &["ibt-18-16-1"]),
    (
        "intel-ax200",
        "ibt-19-0-4",
        &["ibt-19-0-0", "ibt-19-0-1", "ibt-19-0-3", "ibt-19-16-4", "ibt-19-32-0", "ibt-19-32-1", "ibt-19-32-4", "ibt-19-240-1", "ibt-19-240-4"],
    ),
    ("intel-ax200", "ibt-20-1-3", &["ibt-20-0-3"]),
    ("intel-ax200", "ibt-20-1-4", &[]),
    ("intel-ax210", "ibt-0041-0041", &[]),
    ("intel-ax210", "ibt-0040-0041", &["ibt-0040-1050", "ibt-0040-4150", "ibt-1040-0041", "ibt-1040-1050", "ibt-1040-4150"]),
    ("intel-ax210", "ibt-0180-0041", &["ibt-0180-1050", "ibt-0180-4150"]),
    ("intel-be200", "ibt-0291-0291", &[]),
    ("intel-ax211", "ibt-0093-0041", &["ibt-0093-1050", "ibt-0093-4150"]),
    ("intel-ax211", "ibt-0040-1020", &["ibt-0040-2120", "ibt-1040-1020", "ibt-1040-2120"]),
    ("intel-be201", "ibt-0093-0291", &[]),
    // In due tempi: prima un programma che sa solo prendere l'altro.
    ("intel-0190", "ibt-0190-0041-iml", &["ibt-1190-0041-iml"]),
    ("intel-0190", "ibt-0190-0041-usb", &["ibt-0190-0041", "ibt-1190-0041-usb", "ibt-1190-0041"]),
    ("intel-0190", "ibt-0190-0291-iml", &[]),
    ("intel-0190", "ibt-0190-0291-usb", &["ibt-0190-0291"]),
    ("intel-02a2", "ibt-02a2-01a1-iml", &[]),
    ("intel-02a2", "ibt-02a2-01a1", &["ibt-02a2-01a1-usb"]),
];

async fn intel(p: &Port, pid: u16) -> Done {
    // I primi (7260, 7265) contano male i comandi finché non ripartono.
    if matches!(pid, 0x07DC | 0x0A2A | 0x0AA7) {
        p.command(op::RESET, &[]).await?;
    }
    let v = p.command(0xFC05, &[0xFF]).await?;
    // Fino agli AX200 la versione è di nove byte; dopo, un elenco di campi.
    let (told, conf) = if v.len() == 9 && v[0] == 0x37 {
        if v[1] < 0x0B {
            return patch(p, &v).await;
        }
        if v[3] == 0x23 {
            return Ok(None);
        }
        let boot = p.command(0xFC0D, &[]).await?;
        let n = if v[1] < 0x11 { format!("ibt-{}-{}", v[1], u16at(&boot, 3).unwrap_or(0)) } else { format!("ibt-{}-{}-{}", v[1], v[2], v[4]) };
        program(p, &n, 644, false).await?
    } else {
        let mut about = Fields(v);
        let mut last = None;
        // In piedi (3); se no gli manca un programma, o due: quello di mezzo (2) prende l'altro.
        while about.number(0x1C) != 3 {
            if last.is_some() && about.number(0x1C) != 2 {
                return Err("il controller non è partito".into());
            }
            last = Some(program(p, &about.name(), 964, about.number(0x2F) == 1).await?);
            if !about.halves() || about.number(0x1C) == 2 {
                break;
            }
            about = Fields(p.command(0xFC05, &[0xFF]).await?);
        }
        let Some(last) = last else { return Ok(None) };
        last
    };
    // Regolazioni della scheda: ognuna comincia con quanto è lunga.
    let mut d = &conf[..];
    while let Some(x) = d.first().and_then(|n| d.get(..1 + *n as usize)) {
        p.command(0xFC8B, x).await?;
        d = &d[x.len()..];
    }
    Ok(Some(told))
}

/// Come si presenta un Intel dagli AX210 in poi: campi (tipo, lunghezza, valore).
struct Fields(Vec<u8>);

impl Fields {
    fn get(&self, t: u8) -> &[u8] {
        let mut d = &self.0[..];
        while let [k, n, rest @ ..] = d {
            let Some(x) = rest.get(..*n as usize) else { break };
            if *k == t {
                return x;
            }
            d = &rest[x.len()..];
        }
        &[]
    }

    fn number(&self, t: u8) -> u32 {
        self.get(t).iter().take(4).rev().fold(0, |a, b| a << 8 | *b as u32)
    }

    /// Vero per chi prende il programma in due tempi.
    fn halves(&self) -> bool {
        self.number(0x12) >> 16 & 0x3F >= 0x1E
    }

    /// Il programma che vuole adesso.
    fn name(&self) -> String {
        let top = |t| {
            let x = self.number(t);
            (x & 0xF00_0000) >> 16 | (x & 0xF) << 12 | (x & 0xFF0) >> 4
        };
        let n = format!("ibt-{:04x}-{:04x}", top(0x10), top(0x11));
        // Quello di mezzo sa come è collegato, e lo dice.
        let id = self.get(0x50).split(|c| *c == 0).next().and_then(|x| core::str::from_utf8(x).ok()).unwrap_or("");
        match self.number(0x1C) {
            1 if self.halves() => n + "-iml",
            2 if !id.is_empty() => format!("{n}-{id}"),
            _ => n,
        }
    }
}

/// Manda il programma `name`, che comincia a `body`, e lo fa partire. Dà il nome del file e le regolazioni che ha
/// accanto. `ecdsa`: come vuole la firma chi ne accetta due.
async fn program(p: &Port, name: &str, body: usize, ecdsa: bool) -> Result<(String, Vec<u8>), String> {
    let (archive, real, _) = SFI.iter().find(|s| s.1 == name || s.2.contains(&name)).ok_or_else(|| format!("manca {name}"))?;
    let (sfi, ddc) = (format!("{real}.sfi"), format!("{real}.ddc"));
    let mut files = (p.files)(archive);
    let mut take = |n: &str| files.iter().position(|f| f.0 == n).map(|k| files.swap_remove(k).1);
    let b = take(&sfi).ok_or_else(|| format!("manca {sfi}"))?;
    // Il programma di mezzo non ne ha.
    let conf = take(&ddc).unwrap_or_default();
    drop(files);

    // Intestazione, chiave e firma (i più nuovi ne hanno due), poi il programma: comandi interi, a gruppi lunghi un
    // multiplo di 4 byte.
    let mut s = Sender { p, flying: 0, room: 1 };
    let (head, body): (&[_], usize) = match (u32at(&b, 8), ecdsa) {
        (Some(0x6_9700), _) => (&[(0, 0, 128), (3, 128, 96), (2, 224, 96), (5, 320, 52), (4, 372, 1744)], 2116),
        (_, true) => (&[(0, 644, 128), (3, 772, 96), (2, 868, 96)], body),
        _ => (&[(0, 0, 128), (3, 128, 256), (2, 388, 256)], body),
    };
    for &(kind, at, n) in head {
        s.send(kind, b.get(at..at + n).ok_or("file troppo corto")?).await?;
    }
    let (mut from, mut at, mut start) = (body, body, 0);
    while at + 3 <= b.len() {
        // Uno dei comandi dice da dove si parte.
        if u16at(&b, at) == Some(0xFC0E) {
            start = u32at(&b, at + 3).unwrap_or(0);
        }
        at += 3 + b[at + 2] as usize;
        if (at - from) % 4 == 0 {
            s.send(1, b.get(from..at).ok_or("file troncato")?).await?;
            from = at;
        }
    }
    s.drain(0).await?;
    let told = |what: u8, e: &[u8]| (e.len() > 2 && e[0] == 0xFF && e[2] == what).then(|| *e.get(3).unwrap_or(&0));
    match p.heard(5_000_000, |e| told(6, e)).await {
        Some(0) => {}
        Some(e) => return Err(format!("{sfi} rifiutato ({e:02x})")),
        None => return Err(format!("{sfi}: il controller non dice di averlo")),
    }
    let mut go = vec![0, 1, 0, 1];
    go.extend(start.to_le_bytes());
    p.send(Ask::Command(packet(0xFC01, &go)));
    p.heard(5_000_000, |e| told(2, e)).await.ok_or_else(|| format!("{sfi} non è partito"))?;
    Ok((sfi, conf))
}

/// Il programma Intel, un pezzo dopo l'altro sulla pipe dei dati: quanti insieme lo dice il controller.
struct Sender<'a> {
    p: &'a Port,
    flying: usize,
    room: usize,
}

impl Sender<'_> {
    async fn send(&mut self, kind: u8, b: &[u8]) -> Result<(), String> {
        for c in b.chunks(252) {
            self.drain(self.room - 1).await?;
            self.p.send(Ask::Bulk(packet(0xFC09, &[&[kind], c].concat())));
            self.flying += 1;
        }
        Ok(())
    }

    /// Aspetta che ne restino al più `n` senza risposta.
    async fn drain(&mut self, n: usize) -> Result<(), String> {
        while self.flying > n {
            self.room = self.p.reply(0xFC09).await?.0.clamp(1, 8) as usize;
            self.flying -= 1;
        }
        Ok(())
    }
}

/// Intel 7260 e 7265: il programma è in ROM e il file sono comandi, ognuno con le risposte da avere.
async fn patch(p: &Port, v: &[u8]) -> Done {
    if v[8] != 0 {
        return Ok(None);
    }
    let names = [
        format!("ibt-hw-{:x}.{:x}.{:x}-fw-{:x}.{:x}.{:x}.{:x}.{:x}.bseq", v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]),
        format!("ibt-hw-{:x}.{:x}.bseq", v[0], v[1]),
    ];
    let (name, b) = p.file("intel-7", &[&names[0], &names[1]])?;
    // Modo del produttore: si esce tenendo la correzione (2), buttandola (1), o senza che ce ne fosse una (0).
    p.command(0xFC11, &[1, 0]).await?;
    let r = play(p, &b).await;
    p.command(0xFC11, &[0, r.as_ref().map_or(1, |on| 2 * *on as u8)]).await?;
    r.map(|_| Some(name))
}

/// Vero se fra i comandi c'era quello che accende la correzione.
async fn play(p: &Port, b: &[u8]) -> Result<bool, String> {
    // Quello che comincia ad `at`: `head` byte, l'ultimo dei quali dice quanti ne seguono.
    let part = |at: usize, head: usize| b.get(at + head - 1).and_then(|n| b.get(at..at + head + *n as usize)).ok_or("file troncato");
    let (mut at, mut on) = (0, false);
    while at < b.len() {
        if b[at] != 1 {
            return Err("file rovinato".into());
        }
        let c = part(at + 1, 3)?;
        on |= c[..2] == [0x8E, 0xFC];
        p.send(Ask::Command(c.to_vec()));
        at += 1 + c.len();
        while b.get(at) == Some(&2) {
            let want = part(at + 1, 2)?;
            p.heard(2_000_000, |e| (e == want).then_some(())).await.ok_or("risposta diversa da quella attesa")?;
            at += 1 + want.len();
        }
    }
    Ok(on)
}

/// Chip Realtek (numero LMP, revisione e versione HCI della ROM; versione 0: qualunque), programma e regolazioni.
const REALTEK: [(usize, usize, u8, &str, &str); 16] = [
    (0x1200, 0x0B, 0x06, "rtl8723a_fw.bin", ""),
    (0x8723, 0x0B, 0x06, "rtl8723b_fw.bin", "rtl8723bs_config.bin"),
    (0x8723, 0x0D, 0x08, "rtl8723d_fw.bin", "rtl8821c_config.bin"),
    (0x8821, 0x0A, 0x06, "rtl8821a_fw.bin", "rtl8821c_config.bin"),
    (0x8821, 0x0C, 0x08, "rtl8821c_fw.bin", "rtl8821c_config.bin"),
    (0x8761, 0x0A, 0x06, "rtl8761a_fw.bin", "rtl8761bu_config.bin"),
    (0x8761, 0x0B, 0x0A, "rtl8761bu_fw.bin", "rtl8761bu_config.bin"),
    (0x8761, 0x0E, 0x00, "rtl8761cu_fw.bin", "rtl8761cu_config.bin"),
    (0x8822, 0x0B, 0x07, "rtl8822b_fw.bin", "rtl8822b_config.bin"),
    (0x8822, 0x0C, 0x0A, "rtl8822cu_fw.bin", "rtl8761bu_config.bin"),
    (0x8852, 0x0A, 0x0B, "rtl8852au_fw.bin", "rtl8761bu_config.bin"),
    (0x8852, 0x0B, 0x0B, "rtl8852bu_fw.bin", "rtl8761bu_config.bin"),
    (0x8852, 0x0C, 0x0C, "rtl8852cu_fw_v2.bin", "rtl8761bu_config.bin"),
    (0x8852, 0x87, 0x0C, "rtl8852btu_fw.bin", "rtl8761bu_config.bin"),
    (0x8851, 0x0B, 0x0C, "rtl8851bu_fw.bin", "rtl8761bu_config.bin"),
    (0x8922, 0x0A, 0x0C, "rtl8922au_fw.bin", "rtl8922au_config.bin"),
];

async fn realtek(p: &Port, v: &[u8]) -> Done {
    // Chi ha già il firmware dice altri numeri.
    let is = |r: &&(usize, usize, u8, &str, &str)| Some(r.0) == u16at(v, 6) && Some(r.1) == u16at(v, 1) && (r.2 == 0 || r.2 == v[0]);
    let Some(&(_, _, _, name, conf)) = REALTEK.iter().find(is) else { return Ok(None) };
    let (_, mut fw) = p.file("realtek", &[name])?;
    if !fw.starts_with(b"RTBTCore") && !fw.starts_with(b"Realtech") {
        // Il primo di tutti: si manda com'è.
        return download(p, &fw).await.map(|_| Some(name.into()));
    }
    let rom = *p.command(0xFC6D, &[]).await?.first().ok_or("versione della ROM assente")?;
    let key = if fw[0..2] == *b"RT" { *p.command(0xFC61, &[0x10, 0xA4, 0x0D, 0, 0xB0]).await?.first().unwrap_or(&0) } else { 0 };
    fw = pick(&fw, rom, key).ok_or_else(|| format!("{name}: niente per questa ROM ({rom})"))?;
    fw.extend(p.file("realtek", &[conf])?.1);
    download(p, &fw).await.map(|_| Some(name.into()))
}

/// La parte del file fatta per la ROM `rom` (con la chiave `key`).
fn pick(b: &[u8], rom: u8, key: u8) -> Option<Vec<u8>> {
    if b.starts_with(b"Realtech") {
        // Tre tabelle di `n`: per quale ROM, quanto, dove. Gli ultimi quattro byte li prende la versione del file.
        let n = u16at(b, 12)?;
        let k = (0..n).find(|k| u16at(b, 14 + 2 * k) == Some(rom as usize + 1))?;
        let (len, at) = (u16at(b, 14 + 2 * (n + k))?, u32at(b, 14 + 4 * (n + k))? as usize);
        let mut v = b.get(at..at + len.max(4))?.to_vec();
        v[len.max(4) - 4..].copy_from_slice(&b[8..12]);
        return Some(v);
    }
    // Sezioni (tipo, lunghezza) di pezzi (ROM, ordine, chiave, lunghezza).
    let (mut at, mut parts) = (20, Vec::new());
    for _ in 0..u32at(b, 16)? {
        let (kind, len) = (u32at(b, at)?, u32at(b, at + 4)? as usize);
        let s = b.get(at + 8..(at + 8).checked_add(len)?)?;
        at += 8 + len;
        if !matches!(kind, 1..=3) || kind == 3 && key == 0 {
            continue;
        }
        let mut o = 4;
        for _ in 0..u16at(s, 0)? {
            let (h, len) = (s.get(o..o + 8)?, u32at(s, o + 4)? as usize);
            let d = s.get(o + 8..(o + 8).checked_add(len)?)?;
            o += 8 + len;
            if h[0] == rom + 1 && (kind != 3 || h[2] == key) {
                parts.push((h[1], d));
            }
        }
    }
    // A pari ordine, prima l'ultimo.
    parts.reverse();
    parts.sort_by_key(|x| x.0);
    (!parts.is_empty()).then(|| parts.iter().flat_map(|x| x.1).copied().collect())
}

/// Pezzi da 252 byte numerati 0..127, 1..127, 1..; l'ultimo ha un segno, e può essere vuoto.
async fn download(p: &Port, b: &[u8]) -> Result<(), String> {
    for k in 0..=b.len() / 252 {
        let last = k == b.len() / 252;
        let n = if k < 128 { k } else { (k - 1) % 127 + 1 } as u8 | (last as u8) << 7;
        p.command(0xFC20, &[&[n], &b[k * 252..b.len().min((k + 1) * 252)]].concat()).await?;
    }
    Ok(())
}

/// Un registro del chip MediaTek.
async fn chip(p: &Port, at: u32) -> Option<u32> {
    u32at(&p.read((0xC0, 0x63, (at >> 16) as u16, at as u16), 4).await?, 0)
}

/// Un comando MediaTek: la risposta si va a prendere con una richiesta di controllo, finché non c'è.
/// Dà il suo segno, e i due byte dopo se ci sono.
async fn wmt(p: &Port, op: u8, flag: u8, d: &[u8]) -> Result<(u8, Option<usize>), String> {
    let n = (d.len() as u16 + 1).to_le_bytes();
    p.send(Ask::Command(packet(0xFC6F, &[&[1, op, n[0], n[1], flag], d].concat())));
    for _ in 0..4000 {
        let e = p.read((0xC0, 1, 48, 0), 64).await.ok_or("richiesta USB rifiutata")?;
        match e[..] {
            [0xE4, _, _, o, _, _, r, ..] if o == op => return Ok((r, u16at(&e, 7))),
            [] => p.pause(500).await,
            _ => return Err(format!("risposta strana al passo {op:02x}")),
        }
    }
    Err(format!("nessuna risposta al passo {op:02x}"))
}

/// Un pezzo di programma MediaTek a 250 byte per volta: il primo, quelli in mezzo e l'ultimo hanno segni diversi.
/// Falso se il controller lo rifiuta (`no`).
async fn pieces(p: &Port, d: &[u8], no: Option<u8>) -> Result<bool, String> {
    let n = d.len().div_ceil(250);
    for (i, c) in d.chunks(250).enumerate() {
        let place = if i == 0 { 1 } else if i + 1 == n { 3 } else { 2 };
        if Some(wmt(p, 1, place, c).await?.0) == no {
            return Ok(false);
        }
    }
    Ok(true)
}

/// MediaTek MT7663 e MT7668 (2018-2020): un file solo, e un'accensione che si può dover aspettare.
async fn mediatek_old(p: &Port, id: u32) -> Done {
    let mut told = None;
    // 2: non ha ancora il programma.
    if wmt(p, 0x17, 1, &[]).await?.0 == 2 {
        let (name, b) = p.file("mt7668", &[&format!("mt{id:x}pr2h.bin")])?;
        // Prima la corrente alla memoria che lo riceve.
        wmt(p, 6, 3, &[1]).await?;
        pieces(p, b.get(30..).ok_or("file troppo corto")?, None).await?;
        wmt(p, 7, 4, &[]).await?;
        p.pause(12_000).await;
        told = Some(name);
    }
    // Acceso (0404), si sta accendendo (0420), o spento. I byte arrivano dal più alto.
    let mut on = Some(0x2004);
    for _ in 0..1000 {
        on = wmt(p, 6, 4, &[0]).await?.1;
        if on != Some(0x2004) {
            break;
        }
        p.pause(5_000).await;
    }
    match on {
        Some(0x0404) => {}
        Some(0x2004) => return Err("il chip non finisce di accendersi".into()),
        _ => wmt(p, 6, 0, &[1]).await.map(|_| ())?,
    }
    // Quando può dormire fra un comando e l'altro: senza, va lo stesso.
    let _ = p.command(0xFC7A, &[5, 0x40, 6, 0x40, 6, 0, 0]).await;
    Ok(told)
}

/// MediaTek MT7902, MT7920, MT7921, MT7922, MT7925.
async fn mediatek(p: &Port, id: u32) -> Done {
    let (ver, kind) = (chip(p, 0x8002_1004).await.unwrap_or(0) as u8, chip(p, 0x7001_0020).await.unwrap_or(0));
    // L'MT7920 dice di essere un MT7921.
    let (archive, first) = if id == 0x7961 && kind & 0x80 != 0 { ("mt7920".into(), "1a") } else { (format!("mt{id:04x}"), "1") };
    let (name, b) = p.file(&archive, &[&format!("BT_RAM_CODE_MT{id:04X}_{first}_{:x}_hdr.bin", ver as u32 + 1)])?;
    let mut sent = false;
    // Intestazione (32), descrizione (64: quante sezioni a 12), poi 64 byte per sezione.
    'section: for k in 0..u32at(&b, 44).unwrap_or(0) as usize {
        let m = b.get(96 + 64 * k..160 + 64 * k).ok_or("file troncato")?;
        let (at, len) = (u32at(m, 4).unwrap_or(0) as usize, u32at(m, 16).unwrap_or(0) as usize);
        let d = b.get(at..at.saturating_add(len)).ok_or("file troncato")?;
        if d.is_empty() {
            continue;
        }
        // Ce l'ha già (2), la sta prendendo dal Wi-Fi, che sta nello stesso chip (1), o la vuole.
        let mut tries = 20;
        loop {
            match wmt(p, 1, 0, &[&[0], &m[12..]].concat()).await?.0 {
                2 => continue 'section,
                1 if tries > 0 => p.pause(100_000).await,
                1 => return Err("il chip è occupato".into()),
                _ => break,
            }
            tries -= 1;
        }
        if !pieces(p, d, Some(1)).await? {
            return Err(format!("{name} rifiutato"));
        }
        sent = true;
    }
    p.pause(100_000).await;
    // Le pipe ripartono con lui; poi il Bluetooth si accende.
    p.write((0x5E, 2, 0x7401, 0x1890), &[1, 0, 1, 0]).await?;
    wmt(p, 6, 0, &[1]).await?;
    Ok(sent.then_some(name))
}

/// Qualcomm QCA6174 e QCA9377 (ROM 2.0, 3.0, 3.2), WCN6855, WCN7850: un programma e le regolazioni, ognuno con l'inizio in
/// una richiesta di controllo e il resto sulla pipe dei dati.
async fn qualcomm(p: &Port) -> Done {
    // ROM, programma e RAM (4 byte ognuno), chip, macchina, segni (2). Chi non è Qualcomm rifiuta.
    let about = |v: Option<Vec<u8>>| v.filter(|v| v.len() >= 12).map(|mut v| (v.resize(20, 0), v).1);
    let Some(v) = about(p.read((0xC0, 9, 0, 0), 20).await) else { return Ok(None) };
    let rom = u32at(&v, 0).unwrap_or(0);
    let (archive, head) = match rom {
        0x200 | 0x201 | 0x300 => ("qualcomm-2", 28),
        0x302 => ("qualcomm", 28),
        0x13_0200 | 0x13_0201 | 0x19_0200 => ("qualcomm", 40),
        _ => return Ok(None),
    };
    // La 2.1 usa i file della 2.0.
    let same = if rom == 0x201 { 0x200 } else { rom };
    let done = *p.read((0xC0, 5, 0, 0), 1).await.as_ref().and_then(|s| s.first()).ok_or("non dice a che punto è")?;
    let load = async |name: &str, b: &[u8], head: usize| {
        let (h, body) = b.split_at_checked(head).ok_or("file troppo corto")?;
        p.write((0x40, 1, 0, 0), h).await.map_err(|e| format!("{name}: {e}"))?;
        // La pipe cambia mestiere.
        p.pause(20_000).await;
        body.chunks(2048).for_each(|c| p.send(Ask::Bulk(c.to_vec())));
        p.wait(5_000_000, |s| s.asks.is_empty().then_some(())).await.ok_or_else(|| format!("{name}: non lo prende"))
    };
    let mut told = None;
    if done & 0x80 == 0 {
        let (name, b) = p.file(archive, &[&format!("rampatch_usb_{same:08x}.bin")])?;
        // Quello del file, dopo la ROM per cui è fatto, dev'essere più nuovo.
        if u16at(&b, 20) > u32at(&v, 4).map(|n| n as usize) {
            load(&name, &b, head).await?;
            told = Some(name);
        }
    }
    let v = about(p.read((0xC0, 9, 0, 0), 20).await).ok_or("non dice più chi è")?;
    if done & 0x40 == 0 {
        let base = format!("nvm_usb_{same:08x}{}", if matches!(u32at(&v, 8), Some(0x400C_1200 | 0x400C_1211)) { "_gf" } else { "" });
        // Con più regolazioni per lo stesso chip decide la macchina; quelle uguali stanno in un file solo.
        let board = if v[15] == 0x80 { (v[12] as u16) << 8 | v[13] as u16 } else { 0 };
        let board = match (rom, board) {
            (0x13_0200, 0x105 | 0x110) | (0x19_0200, 0x106 | 0x109 | 0x10A | 0x10C) => 0x104,
            (_, b) => b,
        };
        let (name, b) = p.file(archive, &[&format!("{base}_{board:04x}.bin"), &format!("{base}.bin")])?;
        load(&name, &b, 4).await?;
        if rom >= 0x13_0201 {
            // Riparte da sé.
            p.pause(100_000).await;
        }
        told = told.or(Some(name));
    }
    Ok(told)
}
