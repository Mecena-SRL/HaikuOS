//! Fotocamere e telefoni USB (PTP/MTP, classe 6) sul kernel x86-64. Il protocollo è nel crate
//! `haiku-ptp`; qui ci sono il dispositivo acceso (`Ptp`, tenuto dall'host in `usbhid.rs`) e
//! l'arrivo delle ultime foto nella scrivania (`Import`). **Mai scritture sul dispositivo.**
//! Vanno bene all'avvio, a macchina accesa e dietro un hub. Un telefono va sbloccato e messo in
//! "trasferimento file": finché non mostra memorie si riprova ogni tanto.
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use haiku_ptp::client::{Client, Error};
use haiku_ptp::{PtpStr, FMT_EXIF_JPEG};
use haiku_usb::atom::AtomId;
use haiku_usb::compose::Unit;
use haiku_usb::discover::Found;
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup::Setup;

use crate::blkdev::Dma;
use crate::usbatom::Port;
use crate::xhci::{Dev, Hc, Ring, EP_RING, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// Foto da portare nella scrivania: le più recenti. Ognuna decodificata pesa circa 5 MB.
const PHOTOS: usize = 12;
/// File più grande che si legge.
const MAX_FILE: u32 = 24 << 20;
/// Oggetti di cui si chiedono i dati, in tutto, e id tenuti per cartella.
const MAX_INFOS: usize = 400;
const MAX_IDS: usize = 4096;
/// Un telefono con migliaia di file può metterci qualche secondo a rispondere.
const WAIT_US: u64 = 8_000_000;
/// All'apertura, che ferma chi collega: un dispositivo sano risponde subito.
const OPEN_US: u64 = 2_000_000;
/// Nessuna memoria (telefono bloccato): quando riprovare.
const RETRY_US: u64 = 5_000_000;
/// Buffer DMA: 64 KB allineati (ordine 4), un TRB non attraversa il confine.
const DMA_ORDER: usize = 4;
/// Memoria che deve restare libera dopo ogni passo.
const SPARE: usize = 16 << 20;

struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        crate::console::puts(s);
        Ok(())
    }
}

/// I tubi di una fotocamera: EP0 e i due bulk, con i loro anelli e il buffer DMA.
struct Tubes<'a> {
    hc: &'a mut Hc,
    d: &'a mut Dev,
    eps: [u8; 2],
    rings: &'a mut [Ring; 2],
    buf: &'a mut Dma,
    wait: u64,
}

fn dci(ep: u8) -> u32 {
    2 * (ep & 0xF) as u32 + (ep >> 7) as u32
}

impl Tubes<'_> {
    fn bulk(&mut self, ep: u8, len: usize) -> Result<usize, XferError> {
        let k = self.eps.iter().position(|&e| e == ep).ok_or(XferError::Io)?;
        let (slot, target) = (self.d.slot, dci(ep));
        self.rings[k].push(self.buf.phys, len as u32, TRB_NORMAL << 10 | ISP | IOC);
        self.hc.ring_db(slot, target);
        let mine = |e: &crate::xhci::Event| e.kind() == EVT_TRANSFER && e.slot() == slot && e.ep() == target;
        // A pezzi: chi stacca il cavo mentre si aspetta non deve fermare la scrivania fino in fondo.
        let end = crate::timer::now_us() + self.wait;
        let e = loop {
            match self.hc.wait(50_000, mine) {
                Some(e) => break e,
                None if self.hc.gone(self.d) => return Err(XferError::Io),
                None if crate::timer::now_us() > end => return Err(XferError::Timeout),
                None => {}
            }
        };
        match e.code() {
            1 | 13 => Ok(len.saturating_sub((e.status & 0xFF_FFFF) as usize)),
            6 => Err(XferError::Stall),
            _ => Err(XferError::Io),
        }
    }
}

impl Pipes for Tubes<'_> {
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Result<usize, XferError> {
        Port::control(self.hc, self.d).control(s, data)
    }
    fn bulk_in(&mut self, ep: u8, data: &mut [u8]) -> Result<usize, XferError> {
        let len = data.len().min(self.buf.len());
        let n = self.bulk(ep, len)?.min(len);
        data[..n].copy_from_slice(&self.buf.bytes()[..n]);
        Ok(n)
    }
    fn bulk_out(&mut self, ep: u8, data: &[u8]) -> Result<usize, XferError> {
        let len = data.len().min(self.buf.len());
        self.buf.bytes()[..len].copy_from_slice(&data[..len]);
        self.bulk(ep, len)
    }
    fn reset_endpoint(&mut self, ep: u8) -> Result<(), XferError> {
        let k = self.eps.iter().position(|&e| e == ep).ok_or(XferError::Io)?;
        if self.hc.reset_endpoint(self.d, dci(ep), &self.rings[k]) { Ok(()) } else { Err(XferError::Io) }
    }
}

/// Una fotocamera accesa, con la sessione aperta.
pub struct Ptp {
    pub d: Dev,
    /// Numero progressivo: un dispositivo ricollegato è un altro.
    pub id: u32,
    /// Le sue foto sono già state elencate in questa sessione.
    listed: bool,
    rings: [Ring; 2],
    eps: [u8; 2],
    buf: Dma,
    work: Vec<u8>,
    client: Client,
    /// Modello, già ripulito: è anche il nome della cartella.
    pub name: String,
}

/// Una foto sul dispositivo.
struct Photo {
    handle: u32,
    size: u32,
    name: String,
    /// Minuti dal 1/1/2026.
    mtime: u32,
}

/// Nome che viene dal dispositivo: niente percorsi, caratteri di controllo o punto iniziale.
fn clean(s: PtpStr) -> String {
    let t: String = s.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { ' ' } else { c }).take(64).collect();
    t.trim().trim_start_matches('.').into()
}

/// "20261201T101500" → minuti dal 1/1/2026; 0 se manca o è di prima.
fn minutes(s: PtpStr) -> u32 {
    let mut n = [0u32; 14];
    let mut k = 0;
    for c in s.chars().filter(|&c| c != 'T').take(14) {
        let Some(v) = c.to_digit(10) else { return 0 };
        n[k] = v;
        k += 1;
    }
    let f = |a: usize, b: usize| n[a..b].iter().fold(0, |x, y| x * 10 + y);
    let (y, m, d) = (f(0, 4), f(4, 6), f(6, 8));
    if k < 8 || !(2026..2200).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return 0;
    }
    haiku_desk::fs::mins_of(d, m - 1, y, f(8, 10).min(23), f(10, 12).min(59))
}

fn is_photo(format: u16, name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    format == FMT_EXIF_JPEG || [".jpg", ".jpeg", ".png", ".webp"].iter().any(|x| n.ends_with(x))
}

/// Configura i due bulk e apre la sessione. None (con il motivo sulla seriale) se non va.
pub fn open(hc: &mut Hc, mut d: Dev, f: &Found, u: &Unit) -> Result<Ptp, Dev> {
    let (Some(i), Some(o), Ok(cfg)) = (u.ep(AtomId::BulkIn), u.ep(AtomId::BulkOut), f.config()) else { return Err(d) };
    let rings = [Ring::new(d.at(EP_RING[0])), Ring::new(d.at(EP_RING[1]))];
    let eps = [(i.addr, 6, i.max_packet as u32, 0, rings[0].base() as u64), (o.addr, 2, o.max_packet as u32, 0, rings[1].base() as u64)];
    if !hc.configure(&mut d, cfg.value, &eps) {
        let _ = writeln!(Out, "[ptp] configurazione degli endpoint fallita");
        return Err(d);
    }
    let Some(buf) = hc.pool.alloc(DMA_ORDER) else {
        let _ = writeln!(Out, "[ptp] memoria DMA insufficiente");
        return Err(d);
    };
    let work = alloc::vec![0u8; buf.len()];
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let id = NEXT.fetch_add(1, Relaxed);
    let mut c = Ptp { d, id, listed: false, rings, eps: [i.addr, o.addr], buf, work, client: Client::new(i.addr, o.addr, i.packet()), name: String::new() };
    let mut b = alloc::vec![0u8; 8192];
    let r = c.with(hc, OPEN_US, |k, p, w| {
        k.open(p, w)?;
        let i = k.device_info(p, w, &mut b)?;
        Ok((clean(i.model), i.is_mtp(), i.operations.len()))
    });
    match r {
        Ok((model, mtp, ops)) => {
            let _ = writeln!(Out, "[ptp] \"{}\": sessione aperta, {}, {} operazioni", model, if mtp { "MTP" } else { "PTP" }, ops);
            c.name = if model.is_empty() { "Fotocamera".into() } else { model };
            Ok(c)
        }
        Err(e) => {
            let _ = writeln!(Out, "[ptp] apertura fallita ({:?})", e);
            Err(c.d)
        }
    }
}

impl Ptp {
    fn with<R>(&mut self, hc: &mut Hc, wait: u64, f: impl FnOnce(&mut Client, &mut Tubes, &mut [u8]) -> Result<R, Error>) -> Result<R, Error> {
        let Ptp { d, rings, eps, buf, work, client, .. } = self;
        let mut p = Tubes { hc, d, eps: *eps, rings, buf, wait };
        f(client, &mut p, work)
    }

    /// Le foto più recenti. Si scende solo in `DCIM` e `Pictures` (lo standard delle fotocamere,
    /// DCF, e i telefoni Android), fino a tre livelli: il resto del telefono non si guarda.
    /// None: nessuna memoria, per ora.
    fn photos(&mut self, hc: &mut Hc) -> Result<Option<Vec<Photo>>, Error> {
        self.with(hc, WAIT_US, |k, p, w| {
            let mut ids = alloc::vec![0u32; MAX_IDS];
            let mut b = [0u8; 4096];
            let mut st = [0u32; 8];
            let n = k.storages(p, w, &mut st)?;
            if n == 0 {
                return Ok(None);
            }
            let _ = writeln!(Out, "[ptp] memorie: {}", n);
            let mut out = Vec::new();
            let mut left = MAX_INFOS;
            for &s in &st[..n] {
                // (cartella, livello): la radice è 0.
                let mut todo = alloc::vec![(haiku_ptp::ALL, 0u8)];
                while let Some((dir, depth)) = todo.pop() {
                    let (n, _) = match k.handles(p, s, dir, w, &mut ids) {
                        Err(Error::Ptp(haiku_ptp::Error::Response(_))) => continue,
                        r => r?,
                    };
                    // Dagli ultimi: di solito i più recenti.
                    for &h in ids[..n].iter().rev() {
                        if left == 0 {
                            break;
                        }
                        left -= 1;
                        let i = match k.object_info(p, h, w, &mut b) {
                            Err(Error::Ptp(haiku_ptp::Error::Response(_)) | Error::TooBig) => continue,
                            r => r?,
                        };
                        let name = clean(i.filename);
                        if i.is_folder() {
                            if (1..3).contains(&depth) || depth == 0 && matches!(name.as_str(), "DCIM" | "Pictures") {
                                todo.push((h, depth + 1));
                            }
                        } else if !name.is_empty() && is_photo(i.format, &name) && i.size <= MAX_FILE {
                            out.push(Photo { handle: h, size: i.size, name, mtime: minutes(i.capture_date) });
                        }
                    }
                }
            }
            Ok(Some(out))
        })
    }

    fn read(&mut self, hc: &mut Hc, f: &Photo) -> Result<Vec<u8>, Error> {
        let mut v: Vec<u8> = Vec::new();
        v.try_reserve_exact(f.size as usize).map_err(|_| Error::TooBig)?;
        self.with(hc, WAIT_US, |k, p, w| {
            k.read_object(p, f.handle, w, &mut |b| {
                // La dimensione dichiarata è il limite: oltre, il dispositivo mente.
                let ok = v.len() + b.len() <= f.size as usize;
                if ok {
                    v.extend_from_slice(b);
                }
                ok
            })
        })?;
        Ok(v)
    }
}

/// Arrivo delle foto nella scrivania, un passo per volta e solo a sistema fermo. Vale per una
/// sessione: al cambio di persona si ricomincia (la cartella di prima è già stata tolta).
pub struct Import {
    /// Dispositivo in lavorazione, con il nome della sua cartella.
    dev: Option<(u32, String)>,
    queue: Vec<Photo>,
    done: usize,
    /// Non prima di questo momento (telefono che non mostra memorie).
    at: u64,
}

impl Import {
    pub fn new() -> Import {
        crate::usbhid::ptps(|_, c| c.listed = false);
        Import { dev: None, queue: Vec::new(), done: 0, at: 0 }
    }

    /// Un passo: elenco di un dispositivo, o una foto. Ritorna il modello e il numero di foto
    /// quando un dispositivo è finito.
    pub fn step(&mut self, fs: &mut haiku_desk::fs::Fs, now_min: u32) -> Option<(String, usize)> {
        let Some((id, name)) = self.dev.clone() else {
            self.list();
            return None;
        };
        let Some(f) = self.queue.pop() else {
            self.dev = None;
            return (self.done > 0).then_some((name, self.done));
        };
        // Dispositivo ricollegato: le foto che ci sono già non si rileggono.
        let dir = fs.mkdirs(fs.pictures, &name, now_min);
        if fs.lookup(dir, &f.name).is_some() {
            return None;
        }
        if crate::mem::heap_free() < f.size as usize + SPARE {
            let _ = writeln!(Out, "[ptp] memoria insufficiente, mi fermo a {} foto", self.done);
            self.queue.clear();
            return None;
        }
        let t = crate::timer::now_us();
        let data = match crate::usbhid::with_ptp(id, |hc, c| c.read(hc, &f)) {
            Some(Ok(v)) => v,
            Some(Err(e)) => {
                let _ = writeln!(Out, "[ptp] {}: lettura fallita ({:?})", f.name, e);
                // Conversazione persa (stallo, silenzio): le altre fallirebbero uguale.
                if !matches!(e, Error::TooBig | Error::Ptp(haiku_ptp::Error::Response(_))) {
                    self.queue.clear();
                }
                return None;
            }
            // Staccato a metà: restano le foto già arrivate.
            None => {
                self.queue.clear();
                return None;
            }
        };
        let read = crate::timer::now_us() - t;
        // La decodifica tiene i pixel e i piani: la memoria si controlla prima, qui non si può fallire.
        let need = prisma::probe::probe(&data).map_or(0, |i| i.w as usize * i.h as usize * 8);
        if crate::mem::heap_free() < need + SPARE {
            let _ = writeln!(Out, "[ptp] {}: troppo grande per la memoria libera", f.name);
            return None;
        }
        match haiku_desk::importa::import_photo(fs, dir, &f.name, &data, f.mtime) {
            Ok(_) => {
                self.done += 1;
                let _ = writeln!(Out, "[ptp] {}: {} byte in {} ms", f.name, data.len(), read / 1000);
            }
            Err(_) => {
                let _ = writeln!(Out, "[ptp] {}: formato non letto o immagine troppo grande", f.name);
            }
        }
        None
    }

    /// Elenca le foto del prossimo dispositivo non ancora guardato.
    fn list(&mut self) {
        let now = crate::timer::now_us();
        if now < self.at {
            return;
        }
        let mut next = None;
        crate::usbhid::ptps(|_, c| {
            if !c.listed && next.is_none() {
                next = Some(c.id);
            }
        });
        let Some(id) = next else { return };
        crate::usbhid::with_ptp(id, |hc, c| match c.photos(hc) {
            Ok(Some(mut v)) => {
                let _ = writeln!(Out, "[ptp] foto trovate: {}", v.len());
                // La più recente per ultima: si prende dal fondo.
                v.sort_by(|a, b| (a.mtime, a.handle).cmp(&(b.mtime, b.handle)));
                v.drain(..v.len().saturating_sub(PHOTOS));
                c.listed = true;
                (self.dev, self.queue, self.done) = (Some((id, c.name.clone())), v, 0);
            }
            Ok(None) => self.at = now + RETRY_US,
            Err(e) => {
                let _ = writeln!(Out, "[ptp] elenco fallito ({:?})", e);
                c.listed = true;
            }
        });
    }
}
