//! File delle chiavette USB nella scrivania (docs/atomic-protocols.md, §8): colla tra il disco
//! (`usbhid::with_disk`), il lettore FAT ed exFAT (`haiku-fatfs`) e l'albero dei file.
//! Si scrive solo su richiesta di chi usa la scrivania (`volume`), e solo se il disco non è
//! protetto e il volume è in ordine; se no resta in sola lettura. Le chiavette si collegano e si staccano a macchina accesa: di una nuova si leggono
//! nomi e misure, una cartella per giro; il contenuto di un file solo quando lo si apre o lo si
//! copia (`fetch`). Come l'ingresso, solo dal core 0.
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use haiku_desk::fs::{mins_of, Fs, Id, VolOp, ESISTE};
use haiku_fatfs::{volumes, Blocks, BlocksMut, Date, Disk, Entry, Error, Rw, Volume};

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

impl BlocksMut for Src {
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

/// Un volume mostrato.
struct Vol {
    node: Id,
    v: Volume,
    /// Aperto in scrittura alla prima modifica: una chiavetta che si guarda soltanto non si tocca.
    rw: Option<Rw>,
    /// Non è in ordine: lo si dice alla scrivania al prossimo giro.
    guasto: bool,
}

/// Una chiavetta collegata.
struct Usb {
    disk: Disk<Src>,
    vols: Vec<Vol>,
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
    files: Vec<Option<(u32, Volume, Entry)>>,
}

static mut STATE: State = State { usbs: Vec::new(), odd: Vec::new(), visto: 0, files: Vec::new() };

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
    let r = load(h);
    if cfg!(feature = "usb-test") {
        let name = state().files.get(h as usize).and_then(|f| f.as_ref()).map_or("?", |f| &f.2.name);
        say(&format!("[usb] aperto dalla scrivania {name}: {:?} byte", r.as_ref().map(|b| b.len())));
    }
    r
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

fn adesso() -> Date {
    let (y, mo, d, h, mi, _) = crate::rtc::datetime();
    Date { year: y as u16, month: mo as u8, day: d as u8, hour: h as u8, min: mi as u8 }
}

fn dire(e: Error) -> &'static str {
    match e {
        Error::Io => "La chiavetta non risponde",
        Error::NoSpace => "La chiavetta è piena",
        Error::Exists => ESISTE,
        Error::NotFound => "Sulla chiavetta non c'è più",
        Error::NotEmpty => "La cartella non è vuota",
        Error::Name => "Nome non valido per questa chiavetta",
        Error::ReadOnly => "Il file sulla chiavetta è protetto",
        Error::TooBig => "File troppo grande",
        _ => "La chiavetta non è in ordine: si può solo leggere",
    }
}

/// Un'operazione chiesta dalla scrivania sul volume `node`. Rende il numero per `fetch` (`Write`).
fn volume(node: Id, path: &[String], op: VolOp) -> Result<u64, &'static str> {
    let s = state();
    let u = s.usbs.iter_mut().find(|u| u.vols.iter().any(|v| v.node == node)).ok_or("La chiavetta non c'è più")?;
    if matches!(op, VolOp::Eject) {
        // Ogni operazione ha già svuotato la cache: qui solo la conferma.
        u.disk.blocks.flush().map_err(dire)?;
        u.espulsa = true;
        return Ok(0);
    }
    let id = u.disk.blocks.id;
    let (disk, Some(w)) = (&mut u.disk, u.vols.iter_mut().find(|v| v.node == node)) else { return Err("La chiavetta non c'è più") };
    let (name, dir) = path.split_last().ok_or("Il volume è in sola lettura")?;
    if w.rw.is_none() {
        // Un bit per cluster, due volte se è da controllare, e la tabella delle maiuscole.
        if crate::mem::heap_free() < SPARE + w.v.clusters() as usize / 4 + (256 << 10) {
            return Err("Memoria insufficiente");
        }
        match w.v.writable(disk) {
            Ok(rw) => w.rw = Some(rw),
            Err(e) => {
                w.guasto = e == Error::Corrupt;
                say(&format!("[usb] volume non apribile in scrittura ({e:?})"));
                return Err(dire(e));
            }
        }
    }
    let Some(rw) = w.rw.as_mut() else { return Err("Il volume è in sola lettura") };
    let r = match op {
        VolOp::Write(b) => rw.write(disk, dir, name, b, adesso()).and_then(|()| rw.entry(disk, dir, name)).map(|e| {
            s.files.push(Some((id, w.v, e)));
            s.files.len() as u64 - 1
        }),
        VolOp::Mkdir => rw.mkdir(disk, dir, name, adesso()).map(|()| 0),
        VolOp::Remove => togli(rw, disk, &mut dir.to_vec(), name, 0).map(|()| 0),
        VolOp::Rename(to) => to.split_last().map_or(Err(Error::Name), |(n, d)| rw.rename(disk, dir, name, d, n)).map(|()| 0),
        VolOp::Eject => Ok(0),
    };
    if let Err(e @ (Error::Io | Error::Corrupt)) = r {
        // Quello che c'è davvero sul disco non è più certo: alla prossima si rilegge e si controlla.
        w.rw = None;
        w.guasto |= e == Error::Corrupt;
    }
    r.map_err(dire)
}

/// Toglie una voce con tutto quello che contiene, anche i file nascosti.
fn togli(rw: &mut Rw, d: &mut Disk<Src>, dir: &mut Vec<String>, name: &str, depth: u8) -> Result<(), Error> {
    let e = rw.entry(d, dir, name)?;
    if e.is_dir {
        if depth >= 2 * MAX_DEPTH {
            return Err(Error::NotEmpty);
        }
        dir.push(name.into());
        let list = rw.v.list(d, &e);
        let r = list.and_then(|l| l.iter().try_for_each(|c| togli(rw, d, dir, &c.name, depth + 1)));
        dir.pop();
        r?;
    }
    rw.remove(d, dir, name)
}

/// Un'altra persona alla scrivania (i nodi di prima sono già stati tolti): si ricomincia.
pub fn reset(fs: &mut Fs) {
    *state() = State { usbs: Vec::new(), odd: Vec::new(), visto: 0, files: Vec::new() };
    fs.fetch = Some(fetch);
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
            Some(disk) => s.usbs.push(Usb { disk, vols: Vec::new(), names: Vec::new(), todo: VecDeque::new(), files: 0, dirs: 0, cut: false, open: false, told: false, scrive: false, espulsa: false }),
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
    for w in &u.vols {
        fs.raccogli(w.node);
    }
    if u.names.is_empty() {
        return Some(("Chiavetta non leggibile".into(), "Si leggono FAT32, exFAT e i FAT più vecchi. Non è stata modificata.".into()));
    }
    let names = u.names.join(", ");
    say(&format!("[usb] chiavetta {names}: {} file e {} cartelle{}", u.files, u.dirs, if u.cut { ", elenco incompleto" } else { "" }));
    let body = format!("{} file{}. Si aprono come copie in Download{}.{}", u.files, if u.scrive { "" } else { ", in sola lettura" }, if u.scrive { ", e le modifiche tornano qui" } else { "" }, if u.cut { " Elenco incompleto: troppe voci o cartelle illeggibili." } else { "" });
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
            let node = fs.mount(&label, self.scrive, now);
            let label = fs.display_name(node);
            say(&format!("[usb] volume {} ({}, {} MB) {}", label, v.kind.name(), v.bytes >> 20, if self.scrive { "in lettura e scrittura" } else { "in sola lettura" }));
            self.names.push(label);
            self.vols.push(Vol { node, v, rw: None, guasto: false });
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
