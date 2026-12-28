//! File delle chiavette USB nella scrivania (docs/atomic-protocols.md, §8): colla tra il disco
//! (`usbhid::with_disk`), il lettore FAT ed exFAT (`haiku-fatfs`) e l'albero dei file.
//! Sola lettura. Le chiavette si collegano e si staccano a macchina accesa: di una nuova si leggono
//! nomi e misure, una cartella per giro; il contenuto di un file solo quando lo si apre o lo si
//! copia (`fetch`). Come l'ingresso, solo dal core 0.
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use haiku_desk::fs::{mins_of, Fs, Id};
use haiku_fatfs::{read_from, volumes, Blocks, Date, Disk, Entry, Error, Volume};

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

/// Una chiavetta collegata.
struct Usb {
    disk: Disk<Src>,
    /// Le cartelle dei suoi volumi, e i loro nomi.
    roots: Vec<Id>,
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
}

struct State {
    usbs: Vec<Usb>,
    /// Dischi con una misura di settore che non si sa leggere.
    odd: Vec<u32>,
    /// I file mostrati, con il numero del loro disco: il posto è il numero che la scrivania dà a
    /// `fetch`. Quelli di una chiavetta staccata diventano `None`; i posti non si riusano.
    files: Vec<Option<(u32, Volume, Entry)>>,
    /// Dove sta su disco l'ultimo file letto a pezzi (numero, tratti).
    map: (u64, Vec<(u64, u64)>),
}

static mut STATE: State = State { usbs: Vec::new(), odd: Vec::new(), files: Vec::new(), map: (u64::MAX, Vec::new()) };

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
        return crate::kfs::musica_leggi(h);
    }
    let r = load(h);
    if cfg!(feature = "usb-test") {
        let name = state().files.get(h as usize).and_then(|f| f.as_ref()).map_or("?", |f| &f.2.name);
        say(&format!("[usb] aperto dalla scrivania {name}: {:?} byte", r.as_ref().map(|b| b.len())));
    }
    r
}

/// I byte da `at` del file `h`: la catena dei cluster si percorre una volta sola.
fn fetch_at(h: u64, at: u64, out: &mut [u8]) -> Result<(), &'static str> {
    let s = state();
    let (id, v, e) = s.files.get(h as usize).and_then(|f| f.as_ref()).ok_or("La chiavetta non c'è più")?;
    let u = s.usbs.iter_mut().find(|u| u.disk.blocks.id == *id).ok_or("La chiavetta non c'è più")?;
    let err = |e| match e {
        Error::Io => "La chiavetta non risponde",
        _ => "File rovinato",
    };
    if s.map.0 != h {
        s.map = (h, v.map(&mut u.disk, e).map_err(err)?);
    }
    read_from(&mut u.disk, &s.map.1, at, out).map_err(err)
}

fn load(h: u64) -> Result<Vec<u8>, &'static str> {
    let s = state();
    let (id, v, e) = s.files.get(h as usize).and_then(|f| f.as_ref()).ok_or("La chiavetta non c'è più")?;
    let u = s.usbs.iter_mut().find(|u| u.disk.blocks.id == *id).ok_or("La chiavetta non c'è più")?;
    let free = crate::mem::heap_free();
    if e.size > MAX_FILE as u64 {
        return Err("File troppo grande (al massimo 16 MB)");
    }
    // Il file sta in memoria due volte: letto, e poi nella scrivania.
    if free < SPARE + 2 * e.size as usize {
        return Err("Memoria insufficiente");
    }
    let b = v.read(&mut u.disk, e, MAX_FILE).map_err(|e| match e {
        Error::Io => "La chiavetta non risponde",
        _ => "File rovinato",
    })?;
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
    *state() = State { usbs: Vec::new(), odd: Vec::new(), files: Vec::new(), map: (u64::MAX, Vec::new()) };
    fs.fetch = Some(fetch);
    fs.fetch_at = Some(fetch_at);
}

/// Un passo per giro: una chiavetta staccata o nuova, le sue partizioni, o una cartella. Rende il
/// testo di un avviso (titolo, corpo) quando c'è qualcosa da dire.
pub fn step(fs: &mut Fs, now: u32) -> Option<(String, String)> {
    let s = state();
    let here = crate::usbhid::disks();
    if let Some(k) = s.usbs.iter().position(|u| here.iter().all(|h| h.0 != u.disk.blocks.id)) {
        let u = s.usbs.remove(k);
        for r in u.roots {
            if fs.exists(r) {
                fs.remove(r);
            }
        }
        for f in s.files.iter_mut().filter(|f| f.as_ref().is_some_and(|f| f.0 == u.disk.blocks.id)) {
            *f = None;
        }
        let names = u.names.join(", ");
        say(&format!("[usb] staccata la chiavetta {names}"));
        return u.told.then(|| (format!("Chiavetta staccata: {names}"), "Le copie in Download restano.".into()));
    }
    if let Some(&(id, sector, sectors)) = here.iter().find(|h| !s.odd.contains(&h.0) && s.usbs.iter().all(|u| u.disk.blocks.id != h.0)) {
        match Disk::new(Src { id, sector, sectors }) {
            Some(disk) => s.usbs.push(Usb { disk, roots: Vec::new(), names: Vec::new(), todo: VecDeque::new(), files: 0, dirs: 0, cut: false, open: false, told: false }),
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
    u.told = true;
    if u.names.is_empty() {
        return Some(("Chiavetta non leggibile".into(), "Si leggono FAT32, exFAT e i FAT più vecchi. Non è stata modificata.".into()));
    }
    let names = u.names.join(", ");
    say(&format!("[usb] chiavetta {names}: {} file e {} cartelle{}", u.files, u.dirs, if u.cut { ", elenco incompleto" } else { "" }));
    let body = format!("{} file, in sola lettura. Si aprono come copie in Download.{}", u.files, if u.cut { " Elenco incompleto: troppe voci o cartelle illeggibili." } else { "" });
    if cfg!(feature = "usb-test") {
        sums(u.disk.blocks.id);
    }
    Some((format!("Chiavetta: {names}"), body))
}

impl Usb {
    fn partitions(&mut self, fs: &mut Fs, now: u32) {
        let vols = match volumes(&mut self.disk) {
            Ok(v) => v,
            Err(e) => return say(&format!("[usb] chiavetta: partizioni non lette ({e:?})")),
        };
        if vols.is_empty() {
            say("[usb] chiavetta: nessun volume riconosciuto");
        }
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
            self.todo.push_back((v, v.root(), node, 0));
        }
    }

    fn folder(&mut self, fs: &mut Fs, files: &mut Vec<Option<(u32, Volume, Entry)>>, (v, dir, node, depth): (Volume, Entry, Id, u8)) {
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
                files.push(Some((self.disk.blocks.id, v, e)));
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
        let Some((_, _, e)) = state().files[h].as_ref().filter(|f| f.0 == id) else { continue };
        let name = e.name.clone();
        match load(h as u64) {
            Ok(b) => say(&format!("[usb] letto {} byte {} somma {:08x}", name, b.len(), haiku_blk::fnv1a(haiku_blk::FNV_SEED, &b))),
            Err(e) => say(&format!("[usb] non letto {name}: {e}")),
        }
    }
}
