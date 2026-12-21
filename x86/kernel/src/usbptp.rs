//! Fotocamere e telefoni USB (PTP/MTP, classe 6) sul kernel x86-64. Il protocollo è nel crate
//! `haiku-ptp`; qui ci sono il dispositivo acceso (`Ptp`, tenuto dall'host in `usbhid.rs`) e
//! l'arrivo delle ultime foto nella scrivania (`Import`). **Mai scritture sul dispositivo.**
//! Limiti: dispositivi presenti all'avvio, niente hub; un telefono va sbloccato e messo in
//! "trasferimento file" prima, altrimenti non mostra memorie.
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

use haiku_ptp::client::{Client, Error};
use haiku_ptp::{PtpStr, FMT_EXIF_JPEG};
use haiku_usb::atom::AtomId;
use haiku_usb::compose::Unit;
use haiku_usb::discover::Found;

use crate::blkdev::Dma;
use crate::usbatom::{Out, Port};
use crate::xhci::{Dev, Hc, Ring, EP_RING};

/// Foto da portare nella scrivania: le più recenti. Ognuna decodificata pesa circa 5 MB.
const PHOTOS: usize = 12;
/// File più grande che si legge.
const MAX_FILE: u32 = 24 << 20;
/// Oggetti di cui si chiedono i dati, in tutto, e id tenuti per cartella.
const MAX_INFOS: usize = 400;
const MAX_IDS: usize = 4096;
/// Un telefono con migliaia di file può metterci qualche secondo a rispondere.
const WAIT_US: u64 = 8_000_000;
/// Buffer DMA: 64 KB allineati (ordine 4), un TRB non attraversa il confine.
const DMA_ORDER: usize = 4;
/// Memoria che deve restare libera dopo ogni passo.
const SPARE: usize = 16 << 20;

/// Una fotocamera accesa, con la sessione aperta.
pub struct Ptp {
    d: Dev,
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
    let Some(buf) = Dma::new(DMA_ORDER) else {
        let _ = writeln!(Out, "[ptp] memoria DMA insufficiente");
        return Err(d);
    };
    let work = alloc::vec![0u8; buf.len()];
    let mut c = Ptp { d, rings, eps: [i.addr, o.addr], buf, work, client: Client::new(i.addr, o.addr, i.packet()), name: String::new() };
    let mut b = alloc::vec![0u8; 8192];
    let r = c.with(hc, |k, p, w| {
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
    fn with<R>(&mut self, hc: &mut Hc, f: impl FnOnce(&mut Client, &mut Port, &mut [u8]) -> Result<R, Error>) -> Result<R, Error> {
        let Ptp { d, rings, eps, buf, work, client, .. } = self;
        let mut p = Port::new(hc, d, Some((*eps, rings)), (buf.phys, buf.len()), WAIT_US);
        f(client, &mut p, work)
    }

    /// Le foto più recenti. Si scende solo in `DCIM` e `Pictures` (lo standard delle fotocamere,
    /// DCF, e i telefoni Android), fino a tre livelli: il resto del telefono non si guarda.
    fn photos(&mut self, hc: &mut Hc) -> Result<Vec<Photo>, Error> {
        self.with(hc, |k, p, w| {
            let mut ids = alloc::vec![0u32; MAX_IDS];
            let mut b = [0u8; 4096];
            let mut st = [0u32; 8];
            let n = k.storages(p, w, &mut st)?;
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
            Ok(out)
        })
    }

    fn read(&mut self, hc: &mut Hc, f: &Photo) -> Result<Vec<u8>, Error> {
        let mut v: Vec<u8> = Vec::new();
        v.try_reserve_exact(f.size as usize).map_err(|_| Error::TooBig)?;
        self.with(hc, |k, p, w| {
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
    /// Dispositivo (host e posto) in lavorazione, e i prossimi.
    dev: Option<(usize, usize)>,
    todo: Vec<(usize, usize)>,
    queue: Vec<Photo>,
    done: usize,
}

impl Import {
    pub fn new() -> Import {
        Import { dev: None, todo: crate::usbhid::ptp_list(), queue: Vec::new(), done: 0 }
    }

    /// Un passo: elenco di un dispositivo, o una foto. Ritorna il modello e il numero di foto
    /// quando un dispositivo è finito.
    pub fn step(&mut self, fs: &mut haiku_desk::fs::Fs, now_min: u32) -> Option<(String, usize)> {
        let Some((h, k)) = self.dev else {
            let (h, k) = self.todo.pop()?;
            match crate::usbhid::with_ptp(h, k, |hc, c| c.photos(hc))? {
                Ok(mut v) => {
                    let _ = writeln!(Out, "[ptp] foto trovate: {}", v.len());
                    // La più recente per ultima: si prende dal fondo.
                    v.sort_by(|a, b| (a.mtime, a.handle).cmp(&(b.mtime, b.handle)));
                    v.drain(..v.len().saturating_sub(PHOTOS));
                    (self.dev, self.queue, self.done) = (Some((h, k)), v, 0);
                }
                Err(e) => {
                    let _ = writeln!(Out, "[ptp] elenco fallito ({:?})", e);
                }
            }
            return None;
        };
        let name = crate::usbhid::with_ptp(h, k, |_, c| c.name.clone())?;
        let Some(f) = self.queue.pop() else {
            self.dev = None;
            return (self.done > 0).then_some((name, self.done));
        };
        if crate::mem::heap_free() < f.size as usize + SPARE {
            let _ = writeln!(Out, "[ptp] memoria insufficiente, mi fermo a {} foto", self.done);
            self.queue.clear();
            return None;
        }
        let t = crate::timer::now_us();
        let data = match crate::usbhid::with_ptp(h, k, |hc, c| c.read(hc, &f))? {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(Out, "[ptp] {}: lettura fallita ({:?})", f.name, e);
                // Conversazione persa (cavo staccato, stallo): le altre fallirebbero uguale.
                if !matches!(e, Error::TooBig | Error::Ptp(haiku_ptp::Error::Response(_))) {
                    self.queue.clear();
                }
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
        let dir = fs.mkdirs(fs.pictures, &name, now_min);
        if fs.lookup(dir, &f.name).is_some() {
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
}
