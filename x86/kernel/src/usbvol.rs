//! File delle chiavette USB nella scrivania (docs/atomic-protocols.md, §8): colla tra il disco
//! (`usbhid::with_disk`), i lettori FAT ed exFAT (`haiku-fatfs`), NTFS (`haiku-ntfs`), ext (`haiku-ext`),
//! Btrfs e XFS (`haiku-linuxfs`), HFS+ e APFS (`haiku-macfs`), e l'albero dei file.
//! La scrivania le legge soltanto; scrive solo il servizio dei file (`apri` e gli altri, in fondo),
//! su FAT32, exFAT, NTFS, ext e HFS+ sani. Le chiavette si collegano e si staccano a macchina accesa: di una nuova si leggono
//! nomi e misure, una cartella per giro; il contenuto di un file solo quando lo si apre o lo si
//! copia (`fetch`). Come l'ingresso, solo dal core 0.
//!
//! Un volume in più non sta su una chiavetta: i file di un pool Kintsugi che non si monta (`kfs::relitto`).
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use haiku_desk::fs::{mins_of, Fs, Id};
use haiku_desk::servizio::Modo;
use haiku_fatfs::{parts, read_from, volumes, Blocks, Date, Disk, Entry, Error, Volume};
use haiku_vol::Fs as Vfs;

/// Voci mostrate al massimo per chiavetta, e cartelle una dentro l'altra.
const MAX_ENTRIES: usize = 2000;
const MAX_DEPTH: u8 = 16;
/// Lo stesso limite per i file da recuperare: lì devono vedersi tutti, finché la memoria basta.
const MAX_RELITTO: usize = 100_000;
/// Il numero di disco dei file da recuperare: le chiavette contano da zero.
const RELITTO: u32 = u32::MAX;
/// Dopo quanto dall'ultimo file rovinato si dice quali sono (µs).
const QUIETE: u64 = 3_000_000;
/// File più grande che si apre.
const MAX_FILE: u32 = 16 << 20;
/// Memoria che deve restare libera dopo aver aperto un file.
const SPARE: usize = 16 << 20;

/// Un disco USB visto dal lettore.
struct Src {
    id: u32,
    sector: u32,
    sectors: u64,
}

impl Blocks for Src {
    fn sector_size(&self) -> u32 {
        self.sector
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        match crate::usbhid::with_disk(self.id, |hc, m| m.read(hc, lba, buf)) {
            Some(Ok(())) => Ok(()),
            _ => Err(Error::Io),
        }
    }
}

/// Una partizione. Senza `rw` non c'è modo di scriverci. Le scritture attaccate si uniscono e partono
/// insieme: a uno svuotamento, o quando se ne fa una altrove. L'ordine tra scritture staccate resta
/// quello di chi scrive.
struct Part {
    src: Src,
    at: u64,
    len: u64,
    rw: bool,
    /// In attesa: da dove, e i byte.
    coda: (u64, Vec<u8>),
    /// Letti in anticipo: da dove, e i byte. Un formato chiede un cluster per volta, anche da 512 byte.
    letti: (u64, Vec<u8>),
    /// Dove finiva l'ultima lettura: chi continua da lì legge in fila.
    fine: u64,
}

/// Quanto aspetta al massimo in `Part::coda`, e quanto si legge in anticipo.
const CODA: usize = 1 << 20;
const ANTICIPO: usize = 256 << 10;

impl Part {
    fn new(src: Src, at: u64, len: u64, rw: bool) -> Part {
        Part { src, at, len, rw, coda: (0, Vec::new()), letti: (0, Vec::new()), fine: u64::MAX }
    }

    /// I settori interi intorno a `off..off + n`: il primo, i byte prima di `off`, e lo spazio per tutti.
    fn intorno(&self, off: u64, n: usize) -> (u64, usize, Vec<u8>) {
        let (ss, at) = (self.src.sector as u64, self.at + off);
        let tot = (at + n as u64).div_ceil(ss) - at / ss;
        (at / ss, (at % ss) as usize, alloc::vec![0u8; (tot * ss) as usize])
    }

    fn spingi(&mut self) -> Result<(), haiku_vol::Error> {
        if self.coda.1.is_empty() {
            return Ok(());
        }
        let (off, data) = core::mem::take(&mut self.coda);
        let ss = self.src.sector as u64;
        let (first, all) = if (self.at + off) % ss == 0 && data.len() as u64 % ss == 0 {
            ((self.at + off) / ss, data)
        } else {
            // Un settore toccato a metà si rilegge.
            let (first, k, mut all) = self.intorno(off, data.len());
            Blocks::read(&mut self.src, first, &mut all).map_err(|_| haiku_vol::Error::Io)?;
            all[k..k + data.len()].copy_from_slice(&data);
            (first, all)
        };
        match crate::usbhid::with_disk(self.src.id, |hc, m| m.write(hc, first, &all)) {
            Some(Ok(())) => Ok(()),
            _ => Err(haiku_vol::Error::Io),
        }
    }
}

impl haiku_vol::Disk for Part {
    fn len(&self) -> u64 {
        self.len
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), haiku_vol::Error> {
        if off.checked_add(buf.len() as u64).is_none_or(|e| e > self.len) {
            return Err(haiku_vol::Error::Io);
        }
        if off < self.coda.0 + self.coda.1.len() as u64 && self.coda.0 < off + buf.len() as u64 {
            self.spingi()?;
        }
        let fine = off + buf.len() as u64;
        let fila = core::mem::replace(&mut self.fine, fine) == off;
        if off < self.letti.0 || fine > self.letti.0 + self.letti.1.len() as u64 {
            // In coda può esserci qualcosa oltre `fine`: in anticipo si legge solo se è vuota.
            let n = if fila && self.coda.1.is_empty() { (ANTICIPO as u64).min(self.len - off).max(buf.len() as u64) as usize } else { buf.len() };
            self.letti.1 = Vec::new(); // se la lettura fallisce non vale più
            let (first, k, mut all) = self.intorno(off, n);
            Blocks::read(&mut self.src, first, &mut all).map_err(|_| haiku_vol::Error::Io)?;
            if n == buf.len() {
                buf.copy_from_slice(&all[k..k + n]);
                return Ok(());
            }
            all.drain(..k);
            self.letti = (off, all);
        }
        let k = (off - self.letti.0) as usize;
        buf.copy_from_slice(&self.letti.1[k..k + buf.len()]);
        Ok(())
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), haiku_vol::Error> {
        if !self.rw {
            return Err(haiku_vol::Error::ReadOnly(haiku_vol::Why::NotYet));
        }
        if off.checked_add(data.len() as u64).is_none_or(|e| e > self.len) {
            return Err(haiku_vol::Error::Io);
        }
        if off != self.coda.0 + self.coda.1.len() as u64 || self.coda.1.len() + data.len() > CODA {
            self.spingi()?;
            self.coda.0 = off;
        }
        self.letti.1 = Vec::new();
        self.coda.1.extend_from_slice(data);
        Ok(())
    }
    /// Ciò che è in coda, poi la memoria del disco: tutto sul supporto quando torna.
    fn flush(&mut self) -> Result<(), haiku_vol::Error> {
        self.spingi()?;
        match crate::usbhid::with_disk(self.src.id, |hc, m| m.flush(hc)) {
            Some(Ok(())) => Ok(()),
            _ => Err(haiku_vol::Error::Io),
        }
    }
}

fn boxed<T: Vfs + 'static, E>(r: Result<T, E>) -> Option<Box<dyn Vfs>> {
    r.ok().map(|v| Box::new(v) as Box<dyn Vfs>)
}

/// Il primo lettore che riconosce la partizione.
fn open_other(part: &dyn Fn() -> Part) -> Option<Box<dyn Vfs>> {
    boxed(haiku_ntfs::Ntfs::open(part()))
        .or_else(|| boxed(haiku_ext::Ext::open(part())))
        .or_else(|| boxed(haiku_linuxfs::btrfs::Btrfs::open(part())))
        .or_else(|| boxed(haiku_linuxfs::xfs::Xfs::open(part())))
        .or_else(|| boxed(haiku_macfs::Hfs::open(part())))
        .or_else(|| boxed(haiku_macfs::Apfs::open(part())))
}

/// Come `open_other`, per il servizio: c'è anche FAT, e Btrfs, XFS e APFS non si aprono in scrittura.
fn open_volume(part: &dyn Fn() -> Part) -> Option<Box<dyn Vfs>> {
    boxed(haiku_fatfs::Vol::open(part()))
        .or_else(|| boxed(haiku_ntfs::Ntfs::open(part())))
        .or_else(|| boxed(haiku_ext::Ext::open(part())))
        .or_else(|| boxed(haiku_macfs::Hfs::open(part())))
        .or_else(|| if part().rw { None } else { open_other(part) })
}

/// I file da recuperare: li tiene `kfs`, perché restino anche se cambia la persona alla scrivania.
struct Filo(alloc::rc::Rc<core::cell::RefCell<haiku_disks::relitto::Relitto>>);

impl Vfs for Filo {
    fn info(&mut self) -> Result<haiku_vol::Info, haiku_vol::Error> {
        self.0.borrow_mut().info()
    }
    fn list(&mut self, path: &str) -> Result<Vec<haiku_vol::Entry>, haiku_vol::Error> {
        self.0.borrow_mut().list(path)
    }
    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Result<usize, haiku_vol::Error> {
        self.0.borrow_mut().read(path, off, buf)
    }
}

/// Dove sta un file mostrato.
enum At {
    Fat(Volume, Entry),
    /// Numero del volume in `Usb::others`, percorso e byte.
    Path(usize, String, u64),
}

/// Un volume mostrato: dove sta, e il lettore (o scrittore) aperto quando serve.
struct Slot {
    at: u64,
    len: u64,
    view: Option<Box<dyn Vfs>>,
    /// `view` può scrivere: aperta alla prima modifica, poi legge anche.
    rw: bool,
    free: Option<(u64, u64)>,
}

/// Una chiavetta collegata.
struct Usb {
    vols: Vec<Slot>,
    /// Cartelle dei volumi non FAT da leggere.
    paths: VecDeque<(usize, String, Id, u8)>,
    disk: Disk<Src>,
    /// Le cartelle dei suoi volumi, e i loro nomi (uno per `vols`).
    roots: Vec<Id>,
    names: Vec<String>,
    /// Espulsa: non si rimonta finché non si stacca.
    ejected: bool,
    /// Cartelle da leggere: volume, voce, nodo della scrivania, profondità.
    todo: VecDeque<(Volume, Entry, Id, u8)>,
    files: usize,
    dirs: usize,
    /// Voci non mostrate: troppe, troppo in fondo o cartelle illeggibili.
    cut: bool,
    /// Partizioni già guardate, avviso già dato.
    open: bool,
    told: bool,
}

struct State {
    usbs: Vec<Usb>,
    /// Dischi con una misura di settore che non si sa leggere.
    odd: Vec<u32>,
    /// I file mostrati, con il numero del loro disco: il posto è il numero che la scrivania dà a
    /// `fetch`. Quelli di una chiavetta staccata diventano `None`; i posti non si riusano.
    files: Vec<Option<(u32, At)>>,
    /// Dove sta su disco l'ultimo file FAT letto a pezzi (numero, tratti).
    map: (u64, Vec<(u64, u64)>),
    /// I file aperti dal servizio (la maniglia è il posto).
    open: Vec<Option<Open>>,
    error: &'static str,
    /// File recuperati a metà: quanti all'ultima occhiata, e quando sono cambiati.
    buchi: (usize, u64),
}

impl State {
    const fn new() -> State {
        State { usbs: Vec::new(), odd: Vec::new(), files: Vec::new(), map: (u64::MAX, Vec::new()), open: Vec::new(), error: "", buchi: (0, 0) }
    }
}

static mut STATE: State = State::new();

fn state() -> &'static mut State {
    // SAFETY: solo il ciclo della scrivania (core 0) arriva qui, e nessuno tiene il riferimento
    // tra una chiamata e l'altra.
    unsafe { &mut *core::ptr::addr_of_mut!(STATE) }
}

fn say(s: &str) {
    crate::console::puts(s);
    crate::console::puts("\n");
}

/// Minuti dal 1/1/2026 (il tempo dei file della scrivania); prima di allora 0.
fn minutes(d: Option<Date>) -> u32 {
    d.filter(|d| d.year >= 2026).map_or(0, |d| mins_of(d.day as u32, d.month as u32 - 1, d.year as u32, d.hour as u32, d.min as u32))
}

/// Contenuto del file numero `h`, quando la scrivania lo apre o lo copia.
fn fetch(h: u64) -> Result<Vec<u8>, &'static str> {
    if h & crate::kfs::DI_CASA != 0 {
        return crate::kfs::casa_leggi(h);
    }
    let r = load(h);
    if cfg!(feature = "usb-test") {
        let name = state().files.get(h as usize).and_then(|f| f.as_ref()).map_or("?", |f| f.1.name());
        say(&format!("[usb] aperto dalla scrivania {name}: {:?} byte", r.as_ref().map(|b| b.len())));
    }
    r
}

impl At {
    fn name(&self) -> &str {
        match self {
            At::Fat(_, e) => &e.name,
            At::Path(_, p, _) => p.rsplit('/').next().unwrap_or(p),
        }
    }
    fn size(&self) -> u64 {
        match self {
            At::Fat(_, e) => e.size,
            At::Path(_, _, n) => *n,
        }
    }
}

/// I byte da `at` del file `h`: su FAT la catena dei cluster si percorre una volta sola.
fn fetch_at(h: u64, at: u64, out: &mut [u8]) -> Result<(), &'static str> {
    if h & crate::kfs::DI_CASA != 0 {
        return crate::kfs::casa_pezzo(h, at, out);
    }
    let s = state();
    let (id, f) = s.files.get(h as usize).and_then(|f| f.as_ref()).ok_or("La chiavetta non c'è più")?;
    let u = s.usbs.iter_mut().find(|u| u.disk.blocks.id == *id).ok_or("La chiavetta non c'è più")?;
    match f {
        At::Fat(v, e) => {
            let err = |e| match e {
                Error::Io => "La chiavetta non risponde",
                _ => "File rovinato",
            };
            if s.map.0 != h {
                s.map = (h, v.map(&mut u.disk, e).map_err(err)?);
            }
            read_from(&mut u.disk, &s.map.1, at, out).map_err(err)
        }
        At::Path(k, path, _) => match u.view(*k).ok_or("La chiavetta non risponde")?.read(path, at, out) {
            Ok(n) if n == out.len() => Ok(()),
            Err(haiku_vol::Error::Io) => Err("La chiavetta non risponde"),
            _ => Err("File rovinato"),
        },
    }
}

fn load(h: u64) -> Result<Vec<u8>, &'static str> {
    let s = state();
    let (id, f) = s.files.get(h as usize).and_then(|f| f.as_ref()).ok_or("La chiavetta non c'è più")?;
    let u = s.usbs.iter_mut().find(|u| u.disk.blocks.id == *id).ok_or("La chiavetta non c'è più")?;
    let free = crate::mem::heap_free();
    let size = f.size();
    if size > MAX_FILE as u64 {
        return Err("File troppo grande (al massimo 16 MB)");
    }
    // Il file sta in memoria due volte: letto, e poi nella scrivania.
    if free < SPARE + 2 * size as usize {
        return Err("Memoria insufficiente");
    }
    let b = match f {
        At::Fat(v, e) => v.read(&mut u.disk, e, MAX_FILE).map_err(|e| match e {
            Error::Io => "La chiavetta non risponde",
            _ => "File rovinato",
        })?,
        At::Path(k, path, _) => {
            let mut b = alloc::vec![0u8; size as usize];
            match u.view(*k).ok_or("La chiavetta non risponde")?.read(path, 0, &mut b) {
                Ok(n) if n == b.len() => b,
                Err(haiku_vol::Error::Io) => return Err("La chiavetta non risponde"),
                Err(haiku_vol::Error::Unsupported(_)) => return Err("File compresso o cifrato: non si legge ancora"),
                _ => return Err("File rovinato"),
            }
        }
    };
    // Una foto si apre decodificata: 4 byte per punto, più lo spazio di lavoro.
    if let Some(i) = prisma::probe::probe(&b).filter(|i| i.kind == prisma::probe::Kind::Image) {
        if (i.w as u64 * i.h as u64).saturating_mul(8) > (free - SPARE) as u64 {
            return Err("Memoria insufficiente per questa foto");
        }
    }
    Ok(b)
}

/// Un'altra persona alla scrivania (i nodi di prima sono già stati tolti): si ricomincia.
pub fn reset(fs: &mut Fs) {
    *state() = State::new();
    fs.fetch = Some(fetch);
    fs.fetch_at = Some(fetch_at);
}

/// Un passo per giro: una chiavetta staccata o nuova, le sue partizioni, o una cartella. Rende il
/// testo di un avviso (titolo, corpo) quando c'è qualcosa da dire.
pub fn step(fs: &mut Fs, now: u32) -> Option<(String, String)> {
    let _t = crate::misure::qui(crate::misure::USB);
    let s = state();
    let here = crate::usbhid::disks();
    let gone = |u: &Usb| u.disk.blocks.id != RELITTO && here.iter().all(|h| h.0 != u.disk.blocks.id);
    if let Some(r) = crate::kfs::relitto() {
        if s.usbs.iter().all(|u| u.disk.blocks.id != RELITTO) {
            s.usbs.extend(Usb::relitto(fs, Filo(r), now));
            return None;
        }
        // Si dice alla fine della copia, non a ogni file.
        let (n, t) = (r.borrow().buchi(), crate::timer::now_us());
        if n != s.buchi.0 {
            s.buchi = (n, t);
        } else if n > 0 && t > s.buchi.1 + QUIETE {
            let v = r.borrow_mut().di_buchi();
            v.iter().for_each(|p| say(&format!("[ok] recuperato con dei buchi: {p}")));
            let names: Vec<&str> = v.iter().take(3).map(|p| p.rsplit('/').next().unwrap_or(p)).collect();
            let more = if v.len() > 3 { format!(" e altri {}", v.len() - 3) } else { String::new() };
            return Some((if n == 1 { "Un file ha perso dei pezzi".into() } else { format!("{n} file hanno perso dei pezzi") }, format!("Al loro posto ci sono zeri: {}{more}", names.join(", "))));
        }
    }
    // Staccata, o espulsa con le cartelle ancora in mostra.
    if let Some(k) = s.usbs.iter().position(|u| gone(u) || u.ejected && !u.roots.is_empty()) {
        let detached = gone(&s.usbs[k]);
        let id = s.usbs[k].disk.blocks.id;
        let roots = core::mem::take(&mut s.usbs[k].roots);
        for r in roots {
            if fs.exists(r) {
                fs.remove(r);
            }
        }
        for f in s.files.iter_mut().filter(|f| f.as_ref().is_some_and(|f| f.0 == id)) {
            *f = None;
        }
        let writing = s.open.iter().flatten().any(|o| o.id == id && o.w.is_some());
        for o in s.open.iter_mut().filter(|o| o.as_ref().is_some_and(|o| o.id == id)) {
            *o = None;
        }
        let u = &s.usbs[k];
        let names = u.names.join(", ");
        let (told, ejected) = (u.told, u.ejected);
        if detached {
            s.usbs.remove(k);
            say(&format!("[usb] staccata la chiavetta {names}"));
            if writing {
                return Some((format!("Chiavetta staccata durante la copia: {names}"), "Il file a metà non c'è, il resto è com'era.".into()));
            }
            return (told && !ejected).then(|| (format!("Chiavetta staccata: {names}"), "Le copie in Download restano.".into()));
        }
        say(&format!("[usb] espulsa la chiavetta {names}"));
        return Some((format!("Puoi staccare la chiavetta: {names}"), "Per rivederla, staccala e ricollegala.".into()));
    }
    if let Some(&(id, sector, sectors)) = here.iter().find(|h| !s.odd.contains(&h.0) && s.usbs.iter().all(|u| u.disk.blocks.id != h.0)) {
        match Disk::new(Src { id, sector, sectors }) {
            Some(disk) => s.usbs.push(Usb::new(disk)),
            None => s.odd.push(id),
        }
        return None;
    }
    let u = s.usbs.iter_mut().find(|u| !u.told && !u.ejected)?;
    if !u.open {
        u.open = true;
        u.partitions(fs, now);
        return None;
    }
    if let Some(t) = u.todo.pop_front() {
        u.folder(fs, &mut s.files, t);
        return None;
    }
    if let Some(t) = u.paths.pop_front() {
        u.path(fs, &mut s.files, t);
        return None;
    }
    u.told = true;
    if u.names.is_empty() {
        return Some(("Chiavetta non leggibile".into(), "Si leggono i formati di Windows, Linux e Mac non cifrati. Non è stata modificata.".into()));
    }
    if u.disk.blocks.id == RELITTO {
        say(&format!("[ok] da recuperare: {} file e {} cartelle{}", u.files, u.dirs, if u.cut { ", elenco incompleto" } else { "" }));
        #[cfg(feature = "usb-test")]
        sums(RELITTO);
        // Dalla chiavetta può essere anche un disco sano.
        let title = if crate::mem::live() { "Ecco i file del computer" } else { "Il disco è rovinato, ma i file si recuperano" };
        return Some((title.into(), format!("{} file in File, sotto «{}»: copiali su un altro disco{}", u.files, u.names[0], if u.cut { ". Qualche cartella non si legge" } else { "" })));
    }
    let names = u.names.join(", ");
    say(&format!("[usb] chiavetta {names}: {} file e {} cartelle{}", u.files, u.dirs, if u.cut { ", elenco incompleto" } else { "" }));
    let rw = u.roots.iter().any(|&r| fs.si_scrive(r));
    let body = format!("{} file{}{}", u.files, if rw { ". Prima di staccarla: Espelli." } else { ", in sola lettura. Si aprono come copie in Download." }, if u.cut { " Elenco incompleto: troppe voci o cartelle illeggibili." } else { "" });
    if cfg!(feature = "usb-test") {
        let (id, names, roots) = (u.disk.blocks.id, u.names.clone(), u.roots.clone());
        sums(id);
        for (n, r) in names.iter().zip(roots) {
            speed_test(fs, n, r);
            write_test(n);
            file_test(fs, n, r);
        }
    }
    Some((format!("Chiavetta: {names}"), body))
}

impl Usb {
    fn new(disk: Disk<Src>) -> Usb {
        Usb { vols: Vec::new(), paths: VecDeque::new(), disk, roots: Vec::new(), names: Vec::new(), todo: VecDeque::new(), files: 0, dirs: 0, cut: false, open: false, told: false, ejected: false }
    }

    /// I file da recuperare, come volume da leggere soltanto.
    fn relitto(fs: &mut Fs, mut r: Filo, now: u32) -> Option<Usb> {
        let i = r.info().ok()?;
        let mut u = Usb::new(Disk::new(Src { id: RELITTO, sector: 512, sectors: 0 })?);
        let node = fs.mount(&i.label, now);
        fs.montato(node, Some(if crate::mem::live() { "Da qui si copia soltanto" } else { "Da qui si copia soltanto: il disco è rovinato" }));
        u.names.push(fs.display_name(node));
        u.roots.push(node);
        u.paths.push_back((0, String::new(), node, 0));
        u.vols.push(Slot { at: 0, len: 0, view: Some(Box::new(r)), rw: false, free: None });
        u.open = true;
        Some(u)
    }

    /// Un'istanza del volume `k` per scrivere o leggere.
    fn open_slot(&self, k: usize, rw: bool) -> Option<Box<dyn Vfs>> {
        let (id, sector, sectors) = (self.disk.blocks.id, self.disk.blocks.sector, self.disk.blocks.sectors);
        let (at, len) = (self.vols[k].at, self.vols[k].len);
        open_volume(&|| Part::new(Src { id, sector, sectors }, at, len, rw))
    }

    fn view(&mut self, k: usize) -> Option<&mut Box<dyn Vfs>> {
        if self.vols[k].view.is_none() {
            self.vols[k].view = self.open_slot(k, false);
        }
        self.vols[k].view.as_mut()
    }

    /// Il volume `k` pronto a cambiare. Dopo, ciò che si era letto del disco va riletto.
    fn writer(&mut self, k: usize) -> Result<&mut Box<dyn Vfs>, &'static str> {
        if !self.vols[k].rw {
            let mut v = self.open_slot(k, true).ok_or("La chiavetta non risponde")?;
            if let Some(why) = v.info().map_err(reason)?.read_only {
                return Err(reason(haiku_vol::Error::ReadOnly(why)));
            }
            (self.vols[k].view, self.vols[k].rw) = (Some(v), true);
        }
        self.vols[k].free = None;
        let (id, sector, sectors) = (self.disk.blocks.id, self.disk.blocks.sector, self.disk.blocks.sectors);
        self.disk = Disk::new(Src { id, sector, sectors }).ok_or("La chiavetta non risponde")?;
        self.vols[k].view.as_mut().ok_or("La chiavetta non risponde")
    }

    /// Cartella del volume appena montata: File ci scrive, o sa perché no.
    fn writability(&mut self, fs: &mut Fs, node: Id) {
        let k = self.vols.len() - 1;
        // L'interruttore della chiavetta: una domanda sola (MODE SENSE), non scrive niente.
        if !crate::usbhid::with_disk(self.disk.blocks.id, |hc, m| m.enable_write(hc)).unwrap_or(false) {
            return fs.montato(node, Some("La chiavetta è protetta dalla scrittura"));
        }
        let why = match self.view(k).map(|v| v.info()) {
            Some(Ok(i)) if matches!(i.kind, "Btrfs" | "XFS" | "APFS") => Some("Questo formato si legge soltanto"),
            Some(Ok(i)) => i.read_only.map(|w| reason(haiku_vol::Error::ReadOnly(w))),
            _ => Some("Questo formato si legge soltanto"),
        };
        fs.montato(node, why);
    }

    fn partitions(&mut self, fs: &mut Fs, now: u32) {
        let vols = match volumes(&mut self.disk) {
            Ok(v) => v,
            Err(e) => return say(&format!("[usb] chiavetta: partizioni non lette ({e:?})")),
        };
        for v in vols {
            let v = match v {
                Ok(v) => v,
                Err(e) => {
                    say(&format!("[usb] chiavetta: partizione non leggibile ({e:?})"));
                    continue;
                }
            };
            let label = v.label(&mut self.disk).ok().flatten().unwrap_or_else(|| "Chiavetta USB".into());
            let node = fs.mount(&label, now);
            let label = fs.display_name(node);
            say(&format!("[usb] volume {} ({}, {} MB) in sola lettura", label, v.kind.name(), v.bytes >> 20));
            self.names.push(label);
            self.roots.push(node);
            self.vols.push(Slot { at: v.start, len: v.bytes, view: None, rw: false, free: None });
            self.writability(fs, node);
            self.todo.push_back((v, v.root(), node, 0));
        }
        self.other_volumes(fs, now);
        if self.names.is_empty() {
            say("[usb] chiavetta: nessun volume riconosciuto");
        }
    }

    /// Gli altri formati: chi non riconosce la partizione non fa nulla.
    fn other_volumes(&mut self, fs: &mut Fs, now: u32) {
        let (id, sector, sectors) = (self.disk.blocks.id, self.disk.blocks.sector, self.disk.blocks.sectors);
        for (at, len) in parts(&mut self.disk).unwrap_or_default() {
            let part = || Part::new(Src { id, sector, sectors }, at, len, false);
            let Some(mut v) = open_other(&part) else { continue };
            let Ok(info) = v.info() else { continue };
            let label = if info.label.is_empty() { info.kind } else { &info.label };
            let node = fs.mount(label, now);
            let label = fs.display_name(node);
            say(&format!("[usb] volume {} ({}, {} MB) in sola lettura", label, info.kind, info.total >> 20));
            self.names.push(label);
            self.roots.push(node);
            self.paths.push_back((self.vols.len(), String::new(), node, 0));
            self.vols.push(Slot { at, len, view: Some(v), rw: false, free: None });
            self.writability(fs, node);
        }
    }

    fn path(&mut self, fs: &mut Fs, files: &mut Vec<Option<(u32, At)>>, (k, dir, node, depth): (usize, String, Id, u8)) {
        let Some(Ok(list)) = self.view(k).map(|v| v.list(if dir.is_empty() { "/" } else { &dir })) else {
            self.cut = true;
            return;
        };
        // File di sistema di NTFS ed ext: non si mostrano.
        let relitto = self.disk.blocks.id == RELITTO;
        let max = if relitto && crate::mem::big_heap() { MAX_RELITTO } else { MAX_ENTRIES };
        for e in list.into_iter().filter(|e| relitto || !(e.name.starts_with('$') || e.name == "lost+found" || e.name == "System Volume Information")) {
            if self.files + self.dirs >= max {
                self.cut = true;
                self.todo.clear();
                self.paths.clear();
                return;
            }
            let path = format!("{dir}/{}", e.name);
            if !e.is_dir {
                self.files += 1;
                fs.add_remote(node, &e.name, Some(files.len() as u64), e.size, 0);
                files.push(Some((self.disk.blocks.id, At::Path(k, path, e.size))));
                continue;
            }
            self.dirs += 1;
            let id = fs.add_remote(node, &e.name, None, 0, 0);
            if depth < MAX_DEPTH {
                self.paths.push_back((k, path, id, depth + 1));
            } else {
                self.cut = true;
            }
        }
    }

    fn folder(&mut self, fs: &mut Fs, files: &mut Vec<Option<(u32, At)>>, (v, dir, node, depth): (Volume, Entry, Id, u8)) {
        let Ok(list) = v.list(&mut self.disk, &dir) else {
            self.cut = true;
            return;
        };
        for e in list.into_iter().filter(|e| !e.hidden) {
            if self.files + self.dirs >= MAX_ENTRIES {
                self.cut = true;
                self.todo.clear();
                return;
            }
            let t = minutes(e.modified);
            if !e.is_dir {
                self.files += 1;
                fs.add_remote(node, &e.name, Some(files.len() as u64), e.size, t);
                files.push(Some((self.disk.blocks.id, At::Fat(v, e))));
                continue;
            }
            self.dirs += 1;
            let id = fs.add_remote(node, &e.name, None, 0, t);
            if depth < MAX_DEPTH {
                self.todo.push_back((v, e, id, depth + 1));
            } else {
                self.cut = true;
            }
        }
    }
}

/// Il bit che dice «questa maniglia è di una chiavetta» (docs/servizio-file.md).
pub const MANIGLIA: u64 = 1 << 62;

/// Cartelle una dentro l'altra che `togli` percorre.
const DEEP: u8 = 32;

/// Un file aperto dal servizio.
struct Open {
    id: u32,
    k: usize,
    path: String,
    /// Misura del file letto, o byte scritti finora.
    len: u64,
    /// La scrittura in corso (una sola per volume: la seconda risponde `Busy`).
    w: Option<u64>,
}

/// La frase per la persona.
fn reason(e: haiku_vol::Error) -> &'static str {
    use haiku_vol::{Error as E, Why};
    match e {
        E::Io => "La chiavetta è stata staccata o non risponde",
        E::Full => "La chiavetta è piena",
        E::Exists => "Sulla chiavetta c'è già un elemento con questo nome",
        E::Name => "La chiavetta non accetta questo nome",
        E::Busy => "La chiavetta sta già scrivendo un file",
        E::NotFound => "Sulla chiavetta non c'è più",
        E::ReadOnly(Why::Dirty) => "In sola lettura: non è stata espulsa bene, va controllata da Dischi",
        E::ReadOnly(Why::Hibernated) => "In sola lettura: Windows è ibernato",
        E::ReadOnly(Why::Encrypted) => "In sola lettura: è cifrata",
        E::ReadOnly(_) => "La chiavetta si può solo leggere",
        E::Unsupported(_) => "Sulla chiavetta questo non si può fare",
        _ => "La chiavetta è rovinata: controllala da Dischi",
    }
}

fn failed<T>(why: &'static str) -> Result<T, &'static str> {
    state().error = why;
    if cfg!(feature = "usb-test") {
        say(&format!("[usb] errore: {why}"));
    }
    Err(why)
}

/// `volume:/percorso`: la chiavetta, il numero del volume e il percorso `/…`.
fn place(path: &str) -> Option<(&'static mut Usb, usize, String)> {
    let (volume, rest) = path.split_once(":/")?;
    if !rest.is_empty() && rest.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return None;
    }
    let u = state().usbs.iter_mut().find(|u| !u.ejected && u.names.iter().any(|n| n == volume))?;
    let k = u.names.iter().position(|n| n == volume)?;
    Some((u, k, format!("/{rest}")))
}

/// La voce di `path` nella sua cartella.
fn entry(v: &mut Box<dyn Vfs>, path: &str) -> Result<haiku_vol::Entry, haiku_vol::Error> {
    let (dir, name) = path.rsplit_once('/').ok_or(haiku_vol::Error::NotFound)?;
    v.list(if dir.is_empty() { "/" } else { dir })?.into_iter().find(|e| e.name == name).ok_or(haiku_vol::Error::NotFound)
}

/// I nomi dei volumi delle chiavette collegate.
pub fn volumi() -> Vec<String> {
    state().usbs.iter().filter(|u| !u.ejected).flat_map(|u| u.names.iter().cloned()).collect()
}

/// In lettura, in un file nuovo o al posto di uno che c'è. La cartella deve esistere; `modifica`
/// sulle chiavette non c'è.
pub fn apri(path: &str, modo: Modo) -> Option<u64> {
    let r = (|| {
        let (u, k, path) = place(path).ok_or("La chiavetta non c'è più")?;
        if modo == Modo::Modifica || path == "/" {
            return Err("Sulla chiavetta questo non si può fare");
        }
        let id = u.disk.blocks.id;
        let (len, w) = if modo == Modo::Leggi {
            let e = entry(u.view(k).ok_or("La chiavetta non risponde")?, &path).map_err(reason)?;
            (e.size, None)
        } else {
            (0, Some(u.writer(k)?.create(&path, modo == Modo::Sostituisci, None).map_err(reason)?))
        };
        Ok(Open { id, k, path, len, w })
    })();
    let s = state();
    match r {
        Ok(o) => {
            let h = s.open.iter().position(Option::is_none).unwrap_or_else(|| {
                s.open.push(None);
                s.open.len() - 1
            });
            s.open[h] = Some(o);
            Some(MANIGLIA | h as u64)
        }
        Err(why) => {
            s.error = why;
            None
        }
    }
}

/// Il file aperto `h` e il volume dove sta.
fn opened(h: u64) -> Option<(&'static mut Open, &'static mut Box<dyn Vfs>)> {
    let s = state();
    let o = s.open.get_mut((h & !MANIGLIA) as usize)?.as_mut()?;
    let u = s.usbs.iter_mut().find(|u| u.disk.blocks.id == o.id)?;
    let v = u.view(o.k)?;
    Some((o, v))
}

pub fn leggi(h: u64, off: u64, buf: &mut [u8]) -> Option<usize> {
    let (o, v) = opened(h)?;
    let n = (buf.len() as u64).min(1 << 20).min(o.len.saturating_sub(off)) as usize;
    if o.w.is_some() || n == 0 {
        return o.w.is_none().then_some(0);
    }
    v.read(&o.path, off, &mut buf[..n]).ok()
}

pub fn scrivi(h: u64, off: u64, data: &[u8]) -> bool {
    if cfg!(feature = "usb-test") && off == 1 << 20 {
        say("[usb] copia al primo MB");
    }
    let r = match opened(h) {
        Some((o, v)) => match o.w.filter(|_| off == o.len && data.len() <= 1 << 20) {
            Some(w) => v.append(w, data).map(|()| o.len += data.len() as u64).map_err(reason),
            None => Err("Sulla chiavetta questo non si può fare"),
        },
        None => Err("La chiavetta è stata staccata o non risponde"),
    };
    r.or_else(failed::<()>).is_ok()
}

pub fn misura(h: u64) -> Option<u64> {
    state().open.get((h & !MANIGLIA) as usize)?.as_ref().map(|o| o.len)
}

pub fn chiudi(h: u64, keep: bool) -> bool {
    let r = opened(h).map(|(o, v)| o.w.map_or(Ok(()), |w| v.close(w, keep).map_err(reason)));
    if let Some(o) = state().open.get_mut((h & !MANIGLIA) as usize) {
        *o = None;
    }
    r.unwrap_or(Err("La chiavetta è stata staccata o non risponde")).or_else(failed::<()>).is_ok()
}

pub fn cartella(path: &str) -> Result<(), &'static str> {
    let Some((u, k, path)) = place(path) else { return failed("La chiavetta non c'è più") };
    u.writer(k)?.mkdir(&path).map_err(reason).or_else(failed)
}

/// Dentro lo stesso volume.
pub fn rinomina(from: &str, to: &str) -> Result<(), &'static str> {
    let (Some((u, k, from)), Some((w, l, to))) = (place(from), place(to).map(|p| (p.0.disk.blocks.id, p.1, p.2))) else {
        return failed("La chiavetta non c'è più");
    };
    let id = u.disk.blocks.id;
    if (id, k) != (w, l) || from == "/" {
        return failed("Sulla chiavetta questo non si può fare");
    }
    let v = u.writer(k)?;
    // ext sostituirebbe ciò che c'è, come Unix; File non vede i nomi nascosti né quelli oltre il limite.
    if from != to && entry(v, &to).is_ok() {
        return failed(reason(haiku_vol::Error::Exists));
    }
    v.rename(&from, &to).map_err(reason).or_else(failed)?;
    // I file già mostrati si leggono dal posto nuovo.
    for f in state().files.iter_mut().flatten().filter(|f| f.0 == id) {
        if let At::Path(j, p, _) = &mut f.1 {
            if *j == k {
                if let Some(rest) = p.strip_prefix(&from[..]).filter(|r| r.is_empty() || r.starts_with('/')) {
                    *p = format!("{to}{rest}");
                }
            }
        }
    }
    Ok(())
}

fn wipe(v: &mut Box<dyn Vfs>, path: &str, deep: u8) -> Result<(), haiku_vol::Error> {
    if entry(v, path)?.is_dir {
        if deep == 0 {
            return Err(haiku_vol::Error::Unsupported("cartelle troppo in fondo"));
        }
        for e in v.list(path)? {
            wipe(v, &format!("{path}/{}", e.name), deep - 1)?;
        }
    }
    v.remove(path)
}

/// File, o cartella con tutto quello che contiene.
pub fn togli(path: &str) -> Result<(), &'static str> {
    let Some((u, k, path)) = place(path).filter(|p| p.2 != "/") else { return failed("La chiavetta non c'è più") };
    wipe(u.writer(k)?, &path, DEEP).map_err(reason).or_else(failed)
}

/// Il numero con cui la scrivania legge un file appena scritto.
pub fn voce(path: &str) -> Option<u64> {
    let (u, k, path) = place(path)?;
    let size = entry(u.view(k)?, &path).ok()?.size;
    let files = &mut state().files;
    files.push(Some((u.disk.blocks.id, At::Path(k, path, size))));
    Some(files.len() as u64 - 1)
}

/// Ogni scrittura è già sul supporto: si chiudono i volumi e la chiavetta sparisce.
pub fn espelli(volume: &str) -> bool {
    let s = state();
    let Some(u) = s.usbs.iter_mut().find(|u| u.names.iter().any(|n| volume.strip_suffix(':') == Some(n))) else { return false };
    if s.open.iter().flatten().any(|o| o.id == u.disk.blocks.id && o.w.is_some()) {
        return false;
    }
    u.vols.iter_mut().for_each(|v| v.view = None);
    u.ejected = true;
    true
}

pub fn errore() -> &'static str {
    state().error
}

/// (liberi, totali) del volume `<volume>:`.
pub fn spazio(volume: &str) -> Option<(u64, u64)> {
    let (u, k, _) = place(&format!("{volume}/"))?;
    if u.vols[k].free.is_none() {
        u.vols[k].free = u.view(k)?.info().ok().map(|i| (i.free, i.total));
    }
    u.vols[k].free
}

/// Prova in QEMU: un file di 100 000 byte in due pezzi, riletto; lo script poi controlla il disco.
fn write_test(volume: &str) {
    if !["Chiavetta è", "WINDOWS", "LINUX", "MELA", "BTR"].contains(&volume) {
        return;
    }
    let s = crate::kfs::SERVIZIO;
    let path = format!("{volume}:/scritto.bin");
    let data: Vec<u8> = (0..100_000u32).map(|i| (i / 512 + 1) as u8).collect();
    let ok = (s.apri)(&path, Modo::Nuovo).is_some_and(|h| {
        let ok = (s.scrivi)(h, 0, &data[..60_001]) && (s.scrivi)(h, 60_001, &data[60_001..]);
        (s.chiudi)(h, ok) && ok
    });
    let back = ok
        && (s.apri)(&path, Modo::Leggi).is_some_and(|h| {
            let mut got = alloc::vec![0u8; data.len()];
            let same = (s.leggi)(h, 0, &mut got) == Some(data.len()) && got == data;
            (s.chiudi)(h, false) && same
        });
    say(&format!("[usb] scrittura {volume}: {}", if back { "fatta" } else { "rifiutata" }));
}

/// Prova in QEMU (scripts/test-usb-scrivi.sh): 8 MB in pezzi da 256 KB come li manda File, tre volte; poi
/// il motivo di una chiavetta protetta.
fn speed_test(fs: &Fs, volume: &str, root: Id) {
    if volume == "PROTETTA" {
        return say(&format!("[usb] protetta: {}", if fs.si_scrive(root) { "si scrive" } else { fs.perche(root) }));
    }
    if volume != "VELOCE" {
        return;
    }
    let (s, us) = (crate::kfs::SERVIZIO, crate::timer::now_us);
    let data: Vec<u8> = (0..8u32 << 20).map(|i| (i >> 9).wrapping_mul(7) as u8 ^ i as u8).collect();
    for k in 1..=3 {
        let path = format!("VELOCE:/{k}.bin");
        let t = us();
        let ok = (s.apri)(&path, Modo::Nuovo).is_some_and(|h| {
            let ok = data.chunks(256 << 10).enumerate().all(|(i, b)| (s.scrivi)(h, (i as u64) << 18, b));
            (s.chiudi)(h, ok) && ok
        });
        let scritto = us() - t;
        let mut got = alloc::vec![0u8; data.len()];
        let t = us();
        let letto = (s.apri)(&path, Modo::Leggi).is_some_and(|h| {
            let ok = got.chunks_mut(256 << 10).enumerate().all(|(i, b)| (s.leggi)(h, (i as u64) << 18, b) == Some(b.len()));
            (s.chiudi)(h, false) && ok
        });
        let mbs = |us: u64| data.len() as u64 / us.max(1);
        say(&format!("[usb] velocita' {k}: {}, scrittura {} MB/s, lettura {} MB/s", if ok && letto && got == data { "uguale" } else { "ERRORE" }, mbs(scritto), mbs(us() - t)));
    }
}

/// Prova in QEMU di ciò che fa File, e su LINUX una copia grossa durante la quale lo script stacca.
fn file_test(fs: &mut Fs, volume: &str, root: Id) {
    if !["Chiavetta è", "WINDOWS", "LINUX", "MELA"].contains(&volume) {
        return;
    }
    let text = haiku_desk::fs::Kind::Text("copiato da File\n".into());
    let done = (|| {
        let d = fs.nuova_cartella(root, "Nuova", 0)?;
        fs.rename(d, "Foto 2")?;
        let src = fs.add(fs.downloads, "nota.txt", text, 16, 0);
        let c = fs.copy_to(src, d, 0)?;
        fs.arriva(c)?;
        let t = fs.nuovo_file(root, "via.txt", 0)?;
        fs.togli(t)
    })();
    say(&format!("[usb] da File {volume}: {}", done.err().unwrap_or("fatto")));
    if volume == "Chiavetta è" {
        say(&format!("[usb] Espelli: {}", fs.espelli(root).err().unwrap_or("fatto")));
    }
    if volume == "LINUX" {
        let big = haiku_desk::fs::Kind::Text("x".repeat(20 << 20));
        let src = fs.add(fs.downloads, "grossa.txt", big, 20 << 20, 0);
        let r = fs.copy_to(src, root, 0);
        say(&format!("[usb] copia in corso: {}", r.err().unwrap_or("avviata")));
    }
}

/// Prova in QEMU (scripts/test-usb-file.sh): legge ogni file come farebbe la scrivania.
fn sums(id: u32) {
    for h in 0..state().files.len() {
        let Some((_, f)) = state().files[h].as_ref().filter(|f| f.0 == id) else { continue };
        let name = String::from(f.name());
        match load(h as u64) {
            Ok(b) => say(&format!("[usb] letto {} byte {} somma {:08x}", name, b.len(), haiku_blk::fnv1a(haiku_blk::FNV_SEED, &b))),
            Err(e) => say(&format!("[usb] non letto {name}: {e}")),
        }
    }
}
