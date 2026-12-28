//! File delle chiavette USB nella scrivania (docs/atomic-protocols.md, §8): colla tra il disco
//! (`usbhid::with_disk`), i lettori FAT ed exFAT (`haiku-fatfs`), NTFS (`haiku-ntfs`), ext (`haiku-ext`),
//! Btrfs e XFS (`haiku-linuxfs`), HFS+ e APFS (`haiku-macfs`), e l'albero dei file.
//! Si scrive solo su richiesta di chi usa la scrivania (`volume`): alla prima modifica il volume si
//! riapre in scrittura (FAT16, FAT32, exFAT, ext4, HFS+; NTFS no, vedi `sa_scrivere`), se il disco non è protetto e il volume è
//! in ordine; se no resta in sola lettura. Le chiavette si collegano e si staccano a macchina accesa: di una nuova si leggono
//! nomi e misure, una cartella per giro; il contenuto di un file solo quando lo si apre o lo si
//! copia (`fetch`). Come l'ingresso, solo dal core 0.
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use haiku_desk::fs::{mins_of, Fs, Id, VolOp, ESISTE};
use haiku_fatfs::{parts, read_from, volumes, Blocks, Date, Disk, Entry, Error, Volume};
use haiku_vol::{Error as VErr, Fs as Vfs, Why};

/// Voci mostrate al massimo per chiavetta, e cartelle una dentro l'altra.
const MAX_ENTRIES: usize = 2000;
const MAX_DEPTH: u8 = 16;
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

impl Src {
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        match crate::usbhid::with_disk(self.id, |hc, m| m.write(hc, lba, buf)) {
            Some(Ok(())) => Ok(()),
            _ => Err(Error::Io),
        }
    }
    fn flush(&mut self) -> Result<(), Error> {
        match crate::usbhid::with_disk(self.id, |hc, m| m.flush(hc)) {
            Some(Ok(())) => Ok(()),
            _ => Err(Error::Io),
        }
    }
}

/// Una partizione, a byte. Le scritture attaccate si uniscono e partono insieme: a uno svuotamento, o
/// quando se ne fa una altrove. L'ordine tra scritture staccate resta quello di chi scrive.
struct Part {
    src: Src,
    at: u64,
    len: u64,
    /// Se si può scrivere: aprire un volume per guardarlo non deve cambiarlo (ext ripassa il giornale).
    scrive: bool,
    /// In attesa: da dove, e i byte.
    coda: (u64, Vec<u8>),
}

const CODA: usize = 1 << 20;

impl Part {
    /// Settori interi intorno a `off..off + n`: il primo, e quanti byte prima di `off`.
    fn intorno(&self, off: u64, n: usize) -> (u64, usize, Vec<u8>) {
        let (ss, at) = (self.src.sector as u64, self.at + off);
        let tot = (at + n as u64).div_ceil(ss) - at / ss;
        (at / ss, (at % ss) as usize, alloc::vec![0u8; (tot * ss) as usize])
    }

    fn spingi(&mut self) -> Result<(), VErr> {
        if self.coda.1.is_empty() {
            return Ok(());
        }
        let (off, dati) = core::mem::take(&mut self.coda);
        let io = |_| VErr::Io;
        let ss = self.src.sector as u64;
        if (self.at + off) % ss == 0 && dati.len() as u64 % ss == 0 {
            return self.src.write((self.at + off) / ss, &dati).map_err(io);
        }
        let (lba, k, mut all) = self.intorno(off, dati.len());
        Blocks::read(&mut self.src, lba, &mut all).map_err(io)?;
        all[k..k + dati.len()].copy_from_slice(&dati);
        self.src.write(lba, &all).map_err(io)
    }
}

impl haiku_vol::Disk for Part {
    fn len(&self) -> u64 {
        self.len
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), VErr> {
        if off.checked_add(buf.len() as u64).is_none_or(|e| e > self.len) {
            return Err(VErr::Io);
        }
        if off < self.coda.0 + self.coda.1.len() as u64 && self.coda.0 < off + buf.len() as u64 {
            self.spingi()?;
        }
        let (lba, k, mut all) = self.intorno(off, buf.len());
        Blocks::read(&mut self.src, lba, &mut all).map_err(|_| VErr::Io)?;
        buf.copy_from_slice(&all[k..k + buf.len()]);
        Ok(())
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), VErr> {
        if !self.scrive {
            return Err(VErr::ReadOnly(Why::NotYet));
        }
        if off.checked_add(data.len() as u64).is_none_or(|e| e > self.len) {
            return Err(VErr::Io);
        }
        if off != self.coda.0 + self.coda.1.len() as u64 || self.coda.1.len() + data.len() > CODA {
            self.spingi()?;
            self.coda.0 = off;
        }
        self.coda.1.extend_from_slice(data);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), VErr> {
        self.spingi()?;
        self.src.flush().map_err(|_| VErr::Io)
    }
}

/// I formati che la scrivania scrive. NTFS no: quando la libreria rifiuta una modifica può non riuscire
/// ad annullarla, e il volume resta da controllare (`fatfs/tests/modello.rs`).
fn sa_scrivere(i: &haiku_vol::Info) -> bool {
    i.read_only.is_none() && i.kind != "NTFS"
}

/// Un volume aperto. FAT ed ext vogliono sapere che ora è.
enum Aperto {
    Fat(haiku_fatfs::Vol<Part>),
    Ext(haiku_ext::Ext<Part>),
    Altro(Box<dyn Vfs>),
}

impl Aperto {
    fn vfs(&mut self) -> &mut dyn Vfs {
        match self {
            Aperto::Fat(v) => v,
            Aperto::Ext(v) => v,
            Aperto::Altro(v) => &mut **v,
        }
    }

    fn adesso(&mut self) {
        match self {
            Aperto::Fat(v) => {
                let (y, mo, d, h, mi, s) = crate::rtc::datetime();
                v.stamp = (y.clamp(1980, 2107) - 1980) << 25 | mo << 21 | d << 16 | h << 11 | mi << 5 | s / 2;
            }
            Aperto::Ext(v) => v.now = crate::rtc::unix() as u32,
            Aperto::Altro(_) => {}
        }
    }
}

/// Il primo lettore che riconosce la partizione.
fn open_other(part: &dyn Fn() -> Part) -> Option<Aperto> {
    fn boxed<T: Vfs + 'static, E>(r: Result<T, E>) -> Option<Aperto> {
        r.ok().map(|v| Aperto::Altro(Box::new(v)))
    }
    boxed(haiku_ntfs::Ntfs::open(part()))
        .or_else(|| haiku_ext::Ext::open(part()).ok().map(Aperto::Ext))
        .or_else(|| boxed(haiku_linuxfs::btrfs::Btrfs::open(part())))
        .or_else(|| boxed(haiku_linuxfs::xfs::Xfs::open(part())))
        .or_else(|| boxed(haiku_macfs::Hfs::open(part())))
        .or_else(|| boxed(haiku_macfs::Apfs::open(part())))
}

/// Un volume mostrato.
struct Mostrato {
    node: Id,
    at: u64,
    len: u64,
    /// Il lettore dei FAT: per i nomi e i contenuti non serve la tabella in memoria.
    fat: Option<Volume>,
    /// Aperto per leggere (non i FAT) o, dopo la prima modifica, per scrivere.
    aperto: Option<Aperto>,
    scrive: bool,
    /// Non si può scrivere: lo si dice alla scrivania al prossimo giro.
    guasto: bool,
}

impl Mostrato {
    fn part(&self, src: &Src, scrive: bool) -> Part {
        Part { src: Src { id: src.id, sector: src.sector, sectors: src.sectors }, at: self.at, len: self.len, scrive, coda: (0, Vec::new()) }
    }

    /// Per leggere, anche dopo una scrittura andata male.
    fn legge(&mut self, src: &Src) -> Result<&mut dyn Vfs, &'static str> {
        if self.aperto.is_none() {
            self.aperto = open_other(&|| self.part(src, false));
        }
        self.aperto.as_mut().map(Aperto::vfs).ok_or("File rovinato")
    }

    /// Per scrivere: la prima volta il volume si riapre, si controlla ed ext ripassa il suo giornale.
    fn per_scrivere(&mut self, src: &Src) -> Result<&mut dyn Vfs, VErr> {
        if !self.scrive {
            if crate::mem::heap_free() < SPARE + self.fat.map_or(0, |v| v.clusters() as usize * 13) {
                return Err(VErr::Unsupported("Memoria insufficiente"));
            }
            self.aperto = None;
            let mut a = match self.fat {
                Some(_) => Aperto::Fat(haiku_fatfs::Vol::open(self.part(src, true))?),
                None => open_other(&|| self.part(src, true)).ok_or(VErr::Corrupt)?,
            };
            if let Some(w) = a.vfs().info()?.read_only {
                return Err(VErr::ReadOnly(w));
            }
            (self.aperto, self.scrive) = (Some(a), true);
        }
        let a = self.aperto.as_mut().ok_or(VErr::Io)?;
        a.adesso();
        Ok(a.vfs())
    }
}

/// Dove sta un file mostrato.
enum At {
    Fat(Volume, Entry),
    /// Numero del volume in `Usb::vols`, percorso e byte.
    Path(usize, String, u64),
}

/// Una chiavetta collegata.
struct Usb {
    vols: Vec<Mostrato>,
    /// Cartelle dei volumi non FAT da leggere.
    paths: VecDeque<(usize, String, Id, u8)>,
    disk: Disk<Src>,
    names: Vec<String>,
    /// Cartelle da leggere: volume, voce, nodo della scrivania, profondità.
    todo: VecDeque<(Volume, Entry, Id, u8)>,
    files: usize,
    dirs: usize,
    /// Voci non mostrate: troppe, troppo in fondo o cartelle illeggibili.
    cut: bool,
    /// Partizioni già guardate, avviso già dato.
    open: bool,
    told: bool,
    /// Il disco si lascia scrivere.
    scrive: bool,
    /// Chi la usa l'ha espulsa.
    espulsa: bool,
}

struct State {
    usbs: Vec<Usb>,
    /// Dischi da non guardare: misura di settore che non si sa leggere, o espulsi.
    odd: Vec<u32>,
    /// Ultimo controllo delle copie da riportare.
    visto: u64,
    /// I file mostrati, con il numero del loro disco: il posto è il numero che la scrivania dà a
    /// `fetch`. Quelli di una chiavetta staccata diventano `None`; i posti non si riusano.
    files: Vec<Option<(u32, At)>>,
    /// Dove sta su disco l'ultimo file FAT letto a pezzi (numero, tratti).
    map: (u64, Vec<(u64, u64)>),
}

static mut STATE: State = State { usbs: Vec::new(), odd: Vec::new(), visto: 0, files: Vec::new(), map: (u64::MAX, Vec::new()) };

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
        return if h & crate::kfs::DI_FOTO != 0 { crate::kfs::foto_leggi(h, usize::MAX) } else { crate::kfs::musica_leggi(h) };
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
        At::Path(k, path, _) => match u.vols[*k].legge(&u.disk.blocks)?.read(path, at, out) {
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
            match u.vols[*k].legge(&u.disk.blocks)?.read(path, 0, &mut b) {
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

fn dire(e: VErr) -> &'static str {
    match e {
        VErr::Io => "La chiavetta non risponde",
        VErr::Full => "La chiavetta è piena",
        VErr::Exists | VErr::IsDir => ESISTE,
        VErr::NotFound | VErr::NotDir => "Sulla chiavetta non c'è più",
        VErr::NotEmpty => "La cartella non è vuota",
        VErr::Name => "Nome non valido per questa chiavetta",
        VErr::Busy => "La chiavetta è occupata",
        VErr::Unsupported("Memoria insufficiente") => "Memoria insufficiente",
        VErr::ReadOnly(Why::Dirty) | VErr::Corrupt | VErr::Format => "La chiavetta non è in ordine: si può solo leggere",
        VErr::ReadOnly(_) => "Il volume è in sola lettura",
        VErr::Unsupported(_) => "Questa chiavetta non lo permette",
    }
}

/// La voce FAT di `path`, com'è adesso sul disco.
fn voce(d: &mut Disk<Src>, v: &Volume, path: &[String]) -> Result<Entry, Error> {
    path.iter().try_fold(v.root(), |e, n| v.list(d, &e)?.into_iter().find(|c| c.name == *n).ok_or(Error::Corrupt))
}

/// Un'operazione chiesta dalla scrivania sul volume `node`. Rende il numero per `fetch` (`Write`).
fn volume(node: Id, path: &[String], op: VolOp) -> Result<u64, &'static str> {
    let s = state();
    let via = "La chiavetta non c'è più";
    let u = s.usbs.iter_mut().find(|u| u.vols.iter().any(|v| v.node == node)).ok_or(via)?;
    if matches!(op, VolOp::Eject) {
        // Ogni operazione ha già svuotato la cache: qui solo la conferma.
        u.disk.blocks.flush().map_err(|_| "La chiavetta non risponde")?;
        u.espulsa = true;
        return Ok(0);
    }
    let k = u.vols.iter().position(|v| v.node == node).ok_or(via)?;
    let (disk, w) = (&mut u.disk, &mut u.vols[k]);
    let intero = |p: &[String]| p.iter().fold(String::new(), |a, n| a + "/" + n);
    let p = intero(path);
    let r = w.per_scrivere(&disk.blocks).and_then(|v| match &op {
        VolOp::New(b) => {
            let h = v.create(&p, false, Some(b.len() as u64))?;
            let r = v.append(h, b);
            let fine = v.close(h, r.is_ok());
            r.and(fine)
        }
        VolOp::Write(b) => v.write(&p, b),
        VolOp::Mkdir => v.mkdir(&p),
        VolOp::Remove => togli(v, &p, 0),
        VolOp::Rename(to) => {
            // NTFS ed ext4 sostituirebbero ciò che c'è: qui no, nemmeno se cambiano solo le maiuscole.
            let (n, su) = to.split_last().ok_or(VErr::Name)?;
            let (vecchio, casa) = path.split_last().ok_or(VErr::Name)?;
            let su = if su.is_empty() { "/".into() } else { intero(su) };
            let casa = if casa.is_empty() { "/".into() } else { intero(casa) };
            if v.list(&su)?.iter().any(|e| e.name.to_lowercase() == n.to_lowercase() && !(su == casa && e.name == *vecchio)) {
                return Err(VErr::Exists);
            }
            v.rename(&p, &intero(to))
        }
        VolOp::Eject => Ok(()),
    });
    // Il lettore dei FAT e i tratti ricordati sono di prima della scrittura.
    disk.changed();
    s.map.0 = u64::MAX;
    if let Err(e) = r {
        // Quello che c'è davvero sul disco non è più certo: alla prossima si riapre e si controlla.
        if matches!(e, VErr::Io | VErr::Corrupt) {
            (w.aperto, w.scrive) = (None, false);
        }
        w.guasto |= matches!(e, VErr::Corrupt | VErr::ReadOnly(_));
        say(&format!("[usb] scrittura non riuscita ({e:?})"));
        return Err(dire(e));
    }
    let id = disk.blocks.id;
    match op {
        VolOp::New(b) | VolOp::Write(b) => {
            let f = match w.fat {
                Some(v) => At::Fat(v, voce(disk, &v, path).map_err(|_| "La chiavetta non risponde")?),
                None => At::Path(k, p, b.len() as u64),
            };
            s.files.push(Some((id, f)));
            Ok(s.files.len() as u64 - 1)
        }
        VolOp::Rename(to) => {
            // Chi si legge per percorso segue il nome nuovo, suo o di una cartella sopra.
            let to = intero(to);
            for f in s.files.iter_mut().flatten().filter(|f| f.0 == id) {
                if let At::Path(n, q, _) = &mut f.1 {
                    if let Some(resto) = q.strip_prefix(p.as_str()).filter(|r| *n == k && (r.is_empty() || r.starts_with('/'))) {
                        *q = format!("{to}{resto}");
                    }
                }
            }
            Ok(0)
        }
        _ => Ok(0),
    }
}

/// Toglie una voce con tutto quello che contiene, anche i file nascosti.
fn togli(v: &mut dyn Vfs, path: &str, depth: u8) -> Result<(), VErr> {
    match v.remove(path) {
        Err(VErr::NotEmpty) if depth < 2 * MAX_DEPTH => {
            for c in v.list(path)? {
                togli(v, &format!("{path}/{}", c.name), depth + 1)?;
            }
            v.remove(path)
        }
        r => r,
    }
}

/// Un'altra persona alla scrivania (i nodi di prima sono già stati tolti): si ricomincia.
pub fn reset(fs: &mut Fs) {
    *state() = State { usbs: Vec::new(), odd: Vec::new(), visto: 0, files: Vec::new(), map: (u64::MAX, Vec::new()) };
    fs.fetch = Some(fetch);
    fs.fetch_at = Some(fetch_at);
    fs.volume = Some(volume);
}

/// Una copia cambiata torna sulla chiavetta. Un avviso solo se non riesce.
fn riporta(fs: &mut Fs, now: u32) -> Option<Option<(String, String)>> {
    let (name, r) = fs.riporta(false, now)?;
    say(&format!("[usb] riportato {name}: {r:?}"));
    Some(r.err().map(|e| ("Non salvato sulla chiavetta".into(), format!("{name}: {}. La copia in Download è aggiornata.", haiku_desk::lang::tr(e)))))
}

/// Un passo per giro: una chiavetta staccata o nuova, le sue partizioni, o una cartella. Rende il
/// testo di un avviso (titolo, corpo) quando c'è qualcosa da dire.
pub fn step(fs: &mut Fs, now: u32) -> Option<(String, String)> {
    let s = state();
    let here = crate::usbhid::disks();
    if let Some(k) = s.usbs.iter().position(|u| here.iter().all(|h| h.0 != u.disk.blocks.id)) {
        let u = s.usbs.remove(k);
        u.smonta(fs);
        for f in s.files.iter_mut().filter(|f| f.as_ref().is_some_and(|f| f.0 == u.disk.blocks.id)) {
            *f = None;
        }
        let names = u.names.join(", ");
        say(&format!("[usb] staccata la chiavetta {names}"));
        return u.told.then(|| (format!("Chiavetta staccata: {names}"), "Le copie in Download restano.".into()));
    }
    if let Some(k) = s.usbs.iter().position(|u| u.espulsa) {
        let u = s.usbs.remove(k);
        u.smonta(fs);
        s.odd.push(u.disk.blocks.id);
        s.files.iter_mut().filter(|f| f.as_ref().is_some_and(|f| f.0 == u.disk.blocks.id)).for_each(|f| *f = None);
        let names = u.names.join(", ");
        say(&format!("[usb] espulsa la chiavetta {names}"));
        return Some(("Chiavetta espulsa".into(), format!("Ora puoi staccare {names}.")));
    }
    for w in s.usbs.iter_mut().flat_map(|u| &mut u.vols).filter(|w| w.guasto) {
        w.guasto = false;
        fs.solo_leggere(w.node);
    }
    let t = crate::timer::now_us();
    if t > s.visto + 2_000_000 {
        s.visto = t;
        // Qui dentro si passa da `volume`, che usa lo stesso stato: `s` si riprende dopo.
        if let Some(r) = riporta(fs, now) {
            return r;
        }
    }
    let s = state();
    if let Some(&(id, sector, sectors)) = here.iter().find(|h| !s.odd.contains(&h.0) && s.usbs.iter().all(|u| u.disk.blocks.id != h.0)) {
        match Disk::new(Src { id, sector, sectors }) {
            Some(disk) => s.usbs.push(Usb { vols: Vec::new(), paths: VecDeque::new(), disk, names: Vec::new(), todo: VecDeque::new(), files: 0, dirs: 0, cut: false, open: false, told: false, scrive: false, espulsa: false }),
            None => s.odd.push(id),
        }
        return None;
    }
    let u = s.usbs.iter_mut().find(|u| !u.told)?;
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
    for w in &u.vols {
        fs.raccogli(w.node);
    }
    if u.names.is_empty() {
        return Some(("Chiavetta non leggibile".into(), "Si leggono i formati di Windows, Linux e Mac non cifrati. Non è stata modificata.".into()));
    }
    let names = u.names.join(", ");
    say(&format!("[usb] chiavetta {names}: {} file e {} cartelle{}", u.files, u.dirs, if u.cut { ", elenco incompleto" } else { "" }));
    let si = u.vols.iter().any(|w| !fs.read_only(w.node));
    let body = format!("{} file{}. Si aprono come copie in Download{}.{}", u.files, if si { "" } else { ", in sola lettura" }, if si { ", e le modifiche tornano qui" } else { "" }, if u.cut { " Elenco incompleto: troppe voci o cartelle illeggibili." } else { "" });
    if cfg!(feature = "usb-test") {
        let (id, node) = (u.disk.blocks.id, u.vols[0].node);
        sums(id);
        prova(fs, node, &names, now);
    }
    Some((format!("Chiavetta: {names}"), body))
}

impl Usb {
    fn smonta(&self, fs: &mut Fs) {
        for w in self.vols.iter().filter(|w| fs.exists(w.node)).map(|w| w.node).collect::<Vec<_>>() {
            fs.remove(w);
        }
    }

    fn partitions(&mut self, fs: &mut Fs, now: u32) {
        // Solo una domanda al disco (MODE SENSE): non scrive niente.
        self.scrive = crate::usbhid::with_disk(self.disk.blocks.id, |hc, m| m.enable_write(hc)).unwrap_or(false);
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
            // FAT12 si legge soltanto. Il resto lo dice il controllo, alla prima scrittura.
            let node = self.mostra(fs, &label, (v.kind.name(), v.bytes), v.kind != haiku_fatfs::Kind::Fat12, now);
            self.vols.push(Mostrato { node, at: v.start, len: v.bytes, fat: Some(v), aperto: None, scrive: false, guasto: false });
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
            let part = || Part { src: Src { id, sector, sectors }, at, len, scrive: false, coda: (0, Vec::new()) };
            let Some(mut v) = open_other(&part) else { continue };
            let Ok(info) = v.vfs().info() else { continue };
            let label = if info.label.is_empty() { info.kind } else { &info.label };
            let node = self.mostra(fs, label, (info.kind, info.total), sa_scrivere(&info), now);
            self.paths.push_back((self.vols.len(), String::new(), node, 0));
            self.vols.push(Mostrato { node, at, len, fat: None, aperto: Some(v), scrive: false, guasto: false });
        }
    }

    /// Mette il volume in File, con l'etichetta ripulita.
    fn mostra(&mut self, fs: &mut Fs, label: &str, (kind, bytes): (&str, u64), sa_scrivere: bool, now: u32) -> Id {
        let scrive = self.scrive && sa_scrivere;
        let node = fs.mount(label, scrive, now);
        let label = fs.display_name(node);
        say(&format!("[usb] volume {} ({}, {} MB) {}", label, kind, bytes >> 20, if scrive { "in lettura e scrittura" } else { "in sola lettura" }));
        self.names.push(label);
        node
    }

    fn path(&mut self, fs: &mut Fs, files: &mut Vec<Option<(u32, At)>>, (k, dir, node, depth): (usize, String, Id, u8)) {
        let Ok(list) = self.vols[k].legge(&self.disk.blocks).and_then(|v| v.list(if dir.is_empty() { "/" } else { &dir }).map_err(dire)) else {
            self.cut = true;
            return;
        };
        // File di sistema di NTFS ed ext: non si mostrano.
        for e in list.into_iter().filter(|e| !(e.name.starts_with('$') || e.name == "lost+found" || e.name == "System Volume Information")) {
            if self.files + self.dirs >= MAX_ENTRIES {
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

/// Prova di scrittura in QEMU (scripts/test-usb-scrivi.sh), con le stesse chiamate di File. Solo sulle
/// chiavette dai nomi fatti per questo: SCRIVI (tutto il giro, poi si espelle) e STRAPPO (scrive finché
/// non la staccano).
fn prova(fs: &mut Fs, v: Id, name: &str, now: u32) {
    let big = |k: usize| (0..8usize << 20).map(|i| (i >> 9).wrapping_mul(k + 7) as u8 ^ i as u8).collect::<Vec<u8>>();
    match name {
        "SCRIVI" if fs.lookup(v, "Prova").is_none() => {
            let r = giro(fs, v, &big(0), now);
            say(&format!("[usb] prova di scrittura: {r:?}"));
        }
        "STRAPPO" if fs.lookup(v, "strappo.bin").is_none() => {
            let Ok(f) = fs.crea(v, "strappo.bin", Some(big(0)), now) else { return say("[usb] strappo: non scrive") };
            say("[usb] strappo: scrivo finche' non mi staccano");
            for k in 1..200 {
                if let Err(e) = fs.riscrivi(f, &big(k), now) {
                    return say(&format!("[usb] strappo: fermato alla scrittura {k}: {e}"));
                }
            }
            say("[usb] strappo: nessuno mi ha staccato");
        }
        "PROTETTA" => say(&format!("[usb] prova su protetta: {:?}", fs.crea(v, "x", None, now))),
        _ => {}
    }
}

fn giro(fs: &mut Fs, v: Id, big: &[u8], now: u32) -> Result<(), &'static str> {
    let dir = fs.crea(v, "Prova", None, now)?;
    let us = crate::timer::now_us;
    // Prima la preparazione (bitmap, controllo): non conta nella velocità.
    let t = us();
    let f = fs.crea(dir, "Un file grande.bin", Some(big.to_vec()), now)?;
    let scritto = us() - t;
    let t = us();
    let letto = fs.leggi(f).ok_or("non si rilegge")?;
    let dt = us() - t;
    if letto != big {
        return Err("riletto diverso");
    }
    let mbs = |us: u64| big.len() as u64 / us.max(1);
    say(&format!("[usb] velocita' su {} MB: scrittura {} MB/s, lettura {} MB/s", big.len() >> 20, mbs(scritto), mbs(dt)));
    // Dalla scrivania alla chiavetta, un nome accentato, una riscrittura piu' corta.
    let doc = fs.add(fs.docs, "Perché no.txt", haiku_desk::fs::Kind::Text("dalla scrivania\n".into()), 16, now);
    fs.copy_to(doc, dir, now)?;
    fs.trash_it(doc)?;
    let t = fs.crea(v, "testo.txt", Some(b"prima versione, lunga".to_vec()), now)?;
    fs.riscrivi(t, b"seconda\n", now)?;
    fs.rename(t, "Testo rinominato.txt")?;
    fs.move_to(t, dir)?;
    // Buttato e ripreso; buttato e svuotato.
    let via = fs.crea(v, "via.txt", Some(b"via".to_vec()), now)?;
    fs.trash_it(via)?;
    fs.restore(via);
    fs.rename(via, "ripreso.txt")?;
    let addio = fs.crea(v, "Addio", None, now)?;
    fs.crea(addio, "dentro.txt", Some(b"dentro".to_vec()), now)?;
    fs.trash_it(addio)?;
    fs.empty_trash();
    fs.espelli(v, now)
}
