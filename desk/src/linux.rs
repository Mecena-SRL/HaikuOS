//! Programmi Linux nella scrivania: un programma avviato (`Run`) gira a piccoli turni, un fotogramma alla
//! volta, dentro il layer `haiku-cushion`. Vede solo una radice sua (`Root`): poche cartelle finte in
//! memoria, più le cartelle e i file che la persona ha nominato, montati al loro posto vero.
//! Il kernel dà la macchina con `set_hooks`; senza, i programmi Linux non partono e lo dicono.
use crate::fs::{Fs, Id, Kind};
use crate::vt::Vt;
use crate::pacchetti;
use crate::suono;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, Ordering};
use haiku_cushion::files::{Files, Source, Stat, Store, Tree, What};
use haiku_cushion::mem::Page;
use haiku_cushion::input::Pad;
use haiku_cushion::net::Net;
use haiku_cushion::{Machine, Session, World, EACCES, EEXIST, EIO, ENOENT, ENOEXEC, ENOMEM, ENOSPC, ENOTEMPTY, EPERM, EXDEV};
use haiku_pkg::capo::{capo_len, Capo};
use haiku_pkg::manifest::Origin;

#[derive(Clone, Copy)]
pub struct Hooks {
    /// La CPU per i programmi; `None` se questo computer non può.
    pub machine: fn() -> Option<&'static mut dyn Machine>,
    /// Nanosecondi dall'accensione, e l'ora del 1970 in cui quel conto valeva zero.
    pub mono: fn() -> u64,
    pub real: fn() -> u64,
    pub random: fn() -> u64,
    /// Memoria libera: pagine per i programmi, byte per i loro file.
    pub free: fn() -> (usize, usize),
    /// La rete per un programma che ha il permesso. Buttarla chiude le sue connessioni.
    /// La rete per il programma con questa chiave (`Run::chi`), con la sua preferenza (`crate::vie`).
    pub net: fn(&str) -> Box<dyn Net>,
    /// I controller di gioco, col loro numero. Vero: li usa un programma, e finché lo ripete non fanno da tastiera e mouse.
    pub pads: fn(bool) -> Vec<(u32, Pad)>,
    /// La vibrazione del controller: motore grande e piccolo.
    pub rumble: fn(u32, u16, u16),
    /// Il programma che prepara le app dai pacchetti (`apps/officina`), in gzip; vuoto se non c'è.
    pub officina: &'static [u8],
    /// Un GitHub finto, solo per le prove (`x86/scripts/github-finto.py`); vuoto: quello vero.
    pub github: &'static str,
}

/// Sopra le finestre c'è qualcosa della scrivania (l'Indice, il blocco): i controller servono a lei.
static COPERTA: AtomicBool = AtomicBool::new(false);

pub(crate) fn coperta(si: bool) {
    COPERTA.store(si, Ordering::Relaxed);
}

static mut HOOKS: Option<Hooks> = None;

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_hooks(h: Hooks) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { HOOKS = Some(h) };
}
/// Perché non si può, dove il kernel non dà la macchina.
pub const MANCA: &str = "i programmi Linux e Windows non partono su questo computer";

pub(crate) fn hooks() -> Option<Hooks> {
    // SAFETY: vedi `set_hooks`.
    unsafe { *core::ptr::addr_of!(HOOKS) }
}

/// Permesso di rete, e il nome con cui lo tengono tutti i programmi del Terminale.
const NET: u32 = haiku_caps::Caps::NET.bits();
pub const TERMINALE: &str = "Programmi Linux del Terminale";

/// I numeri dei file della scrivania, per il programma, partono da qui.
const FS: u64 = 1 << 32;
/// Un file della persona sta tutto in memoria.
pub(crate) const FILE_MAX: usize = 32 << 20;
/// Uscita verso un file o un altro comando.
const OUT_MAX: usize = 16 << 20;
/// Secondi fra il 1970 e il 1/1/2026, da cui la scrivania conta i minuti.
const Y2026: u64 = 1_767_225_600;
/// Dove un'app installata tiene i suoi file: solo lei li vede, e restano fra una volta e l'altra.
pub const CASA: &str = "/home/user";
/// Dove un'app Linux con le finestre trova la presa dello schermo.
pub const CORSA: &str = "/run/user/1000";
/// Le app Linux con le finestre scrivono coi caratteri del sistema; gli altri che hanno servono per i segni che mancano.
const CARATTERI: &str = "<fontconfig><dir>/usr/share/fonts</dir>\
<alias binding=\"same\"><family>sans-serif</family><prefer><family>Inter</family></prefer></alias>\
<alias binding=\"same\"><family>serif</family><prefer><family>Source Serif 4</family></prefer></alias>\
<alias binding=\"same\"><family>monospace</family><prefer><family>JetBrains Mono</family></prefer></alias></fontconfig>";
/// La cartella di un programma Windows, nel suo pacchetto; quello che ci scrive (molti tengono lì le impostazioni) resta
/// con i suoi file, sotto questo nome, e la volta dopo torna al suo posto.
pub use haiku_scarta::app::APP;
const SCRITTI: &str = ".programma";

/// Quello che il programma vede.
pub struct Root {
    pub tree: Tree,
    /// Cartella finta, nome lì dentro, cartella o file vero.
    mounts: Vec<(u64, String, Id)>,
    /// I nomi che può creare per davvero: cartella finta, nome, cartella vera. Quelli dei file che vede, e quelli
    /// scelti dalla persona per salvare.
    posti: Vec<(u64, String, Id)>,
    /// File cambiati e non ancora riportati nella scrivania, o cancellati ma ancora aperti.
    open: BTreeMap<Id, Vec<u8>>,
    /// Ora precisa e permesso di esecuzione, che la scrivania non tiene.
    times: BTreeMap<Id, u64>,
    exec: BTreeMap<Id, bool>,
    dirty: BTreeSet<Id>,
    /// Le cose della persona le legge e basta.
    solo: bool,
    /// Foto appena scritte: tornano foto quando il programma ha finito di scriverle.
    foto: BTreeSet<Id>,
    /// L'ultimo tratto letto di un file che sta sul disco: quale, a che punto era la scrivania, da dove, i byte.
    tratto: RefCell<(Id, u32, u64, Vec<u8>)>,
    /// La sua cartella dei file scaricati, se quelli finiti vanno in Download della persona.
    scarichi: Option<u64>,
}

impl Root {
    /// Le cartelle che ogni programma si aspetta.
    pub fn new(user: &str, home: &str) -> Root {
        let mut tree = Tree::default();
        for d in ["/tmp", "/dev/shm", "/etc", "/usr/bin", "/usr/lib", "/var/tmp", "/run", home] {
            let _ = tree.dirs(d);
        }
        for d in ["bin", "sbin", "lib", "lib64"] {
            let _ = tree.put(&format!("/{d}"), What::Link, format!("usr/{d}").into_bytes(), false);
        }
        for (p, t) in [
            ("passwd", format!("root:x:0:0::/:/bin/sh\n{user}:x:1000:1000::{home}:/bin/sh\n")),
            ("group", format!("root:x:0:\n{user}:x:1000:\n")),
            ("hosts", "127.0.0.1 localhost\n".into()),
            // Molti programmi chiedono un numero del computer: è lo stesso per tutti, e non dice chi sei.
            ("machine-id", "6861696b756f736861696b756f736861\n".into()),
            ("nsswitch.conf", "passwd: files\ngroup: files\nhosts: files dns\n".into()),
            ("os-release", "NAME=\"HaikuOS\"\nID=haikuos\nID_LIKE=debian\nVERSION_ID=\"0.1\"\nPRETTY_NAME=\"HaikuOS\"\n".into()),
        ] {
            let _ = tree.put(&format!("/etc/{p}"), What::File, t.into_bytes(), false);
        }
        Root { tree, mounts: Vec::new(), posti: Vec::new(), open: BTreeMap::new(), times: BTreeMap::new(), exec: BTreeMap::new(), dirty: BTreeSet::new(), foto: BTreeSet::new(), tratto: Default::default(), solo: false, scarichi: None }
    }

    /// Il mondo di un'app installata: i file del suo pacchetto, letti dal disco man mano, e quelli suoi, che stanno in `casa`.
    /// `vecchia`: quelli che teneva in un pezzo solo, da portare lì.
    pub fn app(user: &str, d: Rc<dyn Source>, c: &Capo, casa: Option<&Rc<dyn Store>>, vecchia: Option<Vec<u8>>) -> Root {
        let mut r = Root::new(user, CASA);
        r.metti("", &d, c);
        if let Some(s) = casa {
            let mut sue: BTreeSet<&str> = c.files.iter().filter_map(|v| v.path.split_once('/')).map(|p| p.0).filter(|p| *p != "home").collect();
            // Il pacchetto di un setup che ha girato (`exe::raccolta`) ha più cartelle, coi percorsi veri.
            if sue.contains(APP) { sue = [APP].into(); } else if !c.manifest.contains("\norigin = \"windows\"") { sue.clear(); }
            let posti: Vec<_> = sue.iter().map(|d| (format!("/{d}"), if *d == APP { SCRITTI.into() } else { format!("{SCRITTI}/{d}") })).collect();
            r.tree.attach(s.clone(), &[(CASA, "")].into_iter().chain(posti.iter().map(|p| (&*p.0, &*p.1))).collect::<Vec<_>>());
        }
        if let Some(b) = vecchia {
            if let Some(Ok(c)) = capo_len(&b).map(|n| n.and_then(|n| Capo::parse(b.get(..n).unwrap_or(&[]), (b.len() + haiku_pkg::TAIL) as u64))) {
                r.metti(CASA, &(Rc::new(b) as Rc<dyn Source>), &c);
            }
        }
        r
    }

    fn metti(&mut self, base: &str, d: &Rc<dyn Source>, c: &Capo) {
        for v in &c.files {
            let p = match v.path.strip_prefix(SCRITTI).filter(|p| base == CASA && p.starts_with('/')) {
                Some(p) => format!("/{APP}{p}"),
                None => format!("{base}/{}", v.path),
            };
            // Un file che non trova posto manca e basta: se serviva lo dirà il programma.
            let _ = if v.flags & haiku_pkg::LINK != 0 {
                let mut to = alloc::vec![0; v.size.min(4096) as usize];
                let n = d.read(v.at, &mut to);
                to.truncate(n);
                self.tree.put(&p, What::Link, to, false)
            } else {
                self.tree.put_part(&p, d, v.at, v.size, v.flags & haiku_pkg::EXEC != 0).inspect(|&i| if let Some(s) = haiku_pkg::data(v.flags) { self.tree.touch(i, s * 1_000_000_000) })
            };
        }
    }

    /// Mostra al programma `id`, al suo percorso vero. La radice intera no: vedrebbe tutto.
    pub fn mount(&mut self, fs: &Fs, id: Id) {
        if id == crate::fs::ROOT || self.mounts.iter().any(|m| fs.is_within(id, m.2)) {
            return;
        }
        let path = fs.path(id);
        let Some((dir, name)) = path.rsplit_once('/') else { return };
        if let Ok(d) = self.tree.dirs(dir) {
            self.mounts.retain(|m| !fs.is_within(m.2, id));
            self.mounts.push((d, name.into(), id));
        }
        if !fs.node(id).is_dir() {
            self.posto(fs, fs.node(id).parent, name);
        }
    }

    /// Come `mount`, ma il programma lo legge e basta.
    pub fn mostra(&mut self, fs: &Fs, id: Id) {
        self.mount(fs, id);
        self.posti.clear();
        self.solo = true;
    }

    /// Il programma può creare `name` nella cartella vera `dir`, e nient'altro lì.
    pub fn posto(&mut self, fs: &Fs, dir: Id, name: &str) {
        if self.mounts.iter().any(|m| fs.is_within(dir, m.2)) {
            return;
        }
        if let Ok(d) = self.tree.dirs(&fs.path(dir)) {
            self.posti.retain(|p| (p.0, p.1.as_str()) != (d, name));
            self.posti.push((d, name.into(), dir));
        }
    }

    /// Riporta nella scrivania i file cambiati.
    fn flush(&mut self, fs: &mut Fs, finito: bool) {
        let cambiati = core::mem::take(&mut self.dirty);
        let ferme: Vec<Id> = self.foto.iter().copied().filter(|i| finito || !cambiati.contains(i)).collect();
        for i in cambiati {
            if fs.exists(i) {
                if let Some(b) = self.open.remove(&i) {
                    // Da qui il contenuto è questo, non più quello sul disco.
                    fs.suo(i);
                    if crate::importa::di_foto(&fs.node(i).name) {
                        self.foto.insert(i);
                    }
                    let n = fs.node_mut(i);
                    n.size = b.len() as u64;
                    n.kind = match &n.kind {
                        Kind::Rich(_) => String::from_utf8(b).map_or_else(|e| Kind::Office(e.into_bytes()), Kind::Rich),
                        _ => match crate::apps::sh::kind_for(&n.name, b) {
                            Kind::Office(b) => crate::suono::riconosci(&n.name, b),
                            k => k,
                        },
                    };
                }
            }
        }
        for i in if finito { core::mem::take(&mut self.foto).into_iter().collect() } else { ferme } {
            self.foto.remove(&i);
            crate::importa::torna_foto(fs, i);
        }
    }
}

/// L'ora di Linux come la tiene la scrivania.
fn minuti(ns: u64) -> u32 {
    ((ns / 1_000_000_000).saturating_sub(Y2026) / 60) as u32
}

/// I byte di un file della scrivania, se sono in memoria. Un disegno del sistema o un'app non sono file veri.
pub fn body(fs: &Fs, i: Id) -> Option<&[u8]> {
    match &fs.get(i)?.kind {
        Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => Some(t.as_bytes()),
        Kind::Office(b) if !b.is_empty() || fs.node(i).size == 0 => Some(b),
        Kind::Audio { dati, .. } if !dati.is_empty() && !fs.is_remote(i) => Some(dati),
        Kind::Image { .. } => fs.originali.get(&i).map(|b| &b[..]),
        _ => None,
    }
}

/// Un programma ospitato cambia solo le cose della persona: mai le cartelle di sistema né le app.
pub fn puo(fs: &Fs, i: Id) -> bool {
    let c = fs.chain(i);
    c.iter().any(|&x| x == fs.home) || !c.get(1).is_some_and(|&t| ["System", "Library", "Applications", "Users"].contains(&fs.node(t).name.as_str()))
}

/// Il file `i` è vero: un programma ospitato lo può leggere.
pub fn reale(fs: &Fs, i: Id) -> bool {
    body(fs, i).is_some() || fs.a_tratti(i)
}

/// `Root` e la scrivania insieme, per la durata di un turno.
struct View<'a> {
    r: &'a mut Root,
    fs: &'a mut Fs,
}

impl View<'_> {
    fn bytes(&self, i: Id) -> Option<&[u8]> {
        self.r.open.get(&i).map(|v| &v[..]).or_else(|| body(self.fs, i))
    }
    /// Quanto è lungo il file `i`, in memoria o sul disco; niente se non è un file vero.
    fn lungo(&self, i: Id) -> Option<u64> {
        self.bytes(i).map(|b| b.len() as u64).or_else(|| self.fs.a_tratti(i).then(|| self.fs.node(i).size))
    }
    /// Un file che resta sul disco (un film, una foto) si legge a tratti; le letture piccole vengono dall'ultimo.
    fn dal_disco(&self, i: Id, off: u64, buf: &mut [u8]) -> usize {
        const TRATTO: usize = 128 << 10;
        let n = self.lungo(i).unwrap_or(0).saturating_sub(off).min(buf.len() as u64) as usize;
        if n >= TRATTO {
            return if self.fs.pezzo(i, off, &mut buf[..n]).is_ok() { n } else { 0 };
        }
        let mut fatti = 0;
        let mut t = self.r.tratto.borrow_mut();
        while fatti < n {
            let (at, o) = (off + fatti as u64, (off as usize + fatti) % TRATTO);
            let da = at - o as u64;
            if (t.0, t.1, t.2) != (i, self.fs.gen, da) || t.3.len() <= o {
                let mut b = alloc::vec![0; (self.fs.node(i).size - da).min(TRATTO as u64) as usize];
                if self.fs.pezzo(i, da, &mut b).is_err() {
                    break;
                }
                *t = (i, self.fs.gen, da, b);
            }
            let k = (t.3.len() - o).min(n - fatti);
            buf[fatti..fatti + k].copy_from_slice(&t.3[o..o + k]);
            fatti += k;
        }
        fatti
    }
    fn mount(&self, id: u64) -> Option<&(u64, String, Id)> {
        self.r.mounts.iter().find(|m| id == FS + m.2 as u64)
    }
    fn may(&self, i: Id) -> bool {
        !self.r.solo && puo(self.fs, i) && !self.fs.read_only(i)
    }
    /// La cartella vera in cui può creare `name`, se `dir` è finta e qualcuno gliel'ha concesso.
    fn posto(&self, dir: u64, name: &str) -> Option<Id> {
        self.r.posti.iter().find(|p| p.0 == dir && p.1 == name && self.fs.exists(p.2)).map(|p| p.2)
    }
    /// Un file nuovo accanto a uno che vede, con lo stesso nome e un'altra finale (`nota.wav` → `nota.flac`): chi converte
    /// lo lascia lì, e la persona deve trovarlo. La cartella vera, e un nome libero: quello che c'è già non si tocca.
    /// Provvisori e copie restano fra i suoi; quello che si aprirebbe come un programma anche, o passerebbe per un file della persona.
    fn accanto(&self, dir: u64, name: &str) -> Option<(Id, String)> {
        if self.r.scarichi == Some(dir) {
            // Finché non è finito, il nome lo dice.
            const FINTI: [&str; 6] = [".tmp", ".crdownload", ".part", ".download", ".opdownload", ".wkdownload"];
            return (!FINTI.iter().any(|e| name.ends_with(e))).then(|| (self.fs.downloads, self.fs.free_name(self.fs.downloads, name)));
        }
        const NO: &str = " tmp bak lock part swp new old hpk hlw hwin hmac exe msi com scr bat cmd ps1 vbs jar sh run deb rpm dmg pkg app command desktop lnk ";
        let (s, e) = name.rsplit_once('.')?;
        if !(1..=5).contains(&e.len()) || !e.bytes().all(|b| b.is_ascii_alphanumeric()) || NO.contains(&format!(" {} ", e.to_ascii_lowercase())) {
            return None;
        }
        let suo = |p: &&(u64, String, Id)| {
            let base = p.1.rsplit_once('.').map_or(&p.1[..], |x| x.0);
            p.0 == dir && !base.is_empty() && s.strip_prefix(base).is_some_and(|r| !r.starts_with(char::is_alphanumeric) && !r.contains('.')) && self.fs.exists(p.2)
        };
        let d = self.r.posti.iter().find(suo)?.2;
        (self.r.mounts.iter().filter(|m| m.0 == dir).count() < 256).then(|| (d, self.fs.free_name(d, name)))
    }
    /// Un file scaricato troppo grande per la memoria passa in Download dal disco.
    fn grande(&mut self, id: u64, dir: u64, name: &str) -> Option<Result<(), i64>> {
        let s = self.stat(id).filter(|s| id < FS && self.r.scarichi == Some(dir) && s.what == What::File && s.size > FILE_MAX as u64)?;
        let (d, vero) = self.accanto(dir, name)?;
        let i = match self.fs.consegna(d, &vero, s.size, minuti(s.mtime), || self.r.tree.give(id))? {
            Ok(i) => i,
            Err(_) => return Some(Err(ENOSPC)),
        };
        self.r.mounts.retain(|m| (m.0, m.1.as_str()) != (dir, name));
        self.r.mounts.push((dir, name.into(), i));
        Some(Ok(()))
    }
    /// Il contenuto da cambiare di `i`.
    fn edit(&mut self, i: Id) -> Result<&mut Vec<u8>, i64> {
        if self.fs.exists(i) && !self.may(i) {
            return Err(EACCES);
        }
        self.r.dirty.insert(i);
        if !self.r.open.contains_key(&i) {
            let b = match body(self.fs, i) {
                Some(b) => b.to_vec(),
                None if self.fs.node(i).size > FILE_MAX as u64 => return Err(ENOSPC),
                None => self.fs.dal_disco(i).and_then(Result::ok).ok_or(EIO)?,
            };
            self.r.open.insert(i, b);
        }
        self.r.open.get_mut(&i).ok_or(EIO)
    }
}

impl Files for View<'_> {
    fn root(&self) -> u64 {
        0
    }
    fn parent(&self, id: u64) -> u64 {
        match self.mount(id) {
            Some(m) => m.0,
            None if id >= FS => self.fs.get((id - FS) as Id).map_or(0, |n| FS + n.parent as u64),
            None => self.r.tree.parent(id),
        }
    }
    fn child(&self, dir: u64, name: &str) -> Option<u64> {
        if dir >= FS {
            let i = self.fs.lookup((dir - FS) as Id, name)?;
            return (self.fs.node(i).is_dir() || self.lungo(i).is_some()).then_some(FS + i as u64);
        }
        self.r.mounts.iter().find(|m| m.0 == dir && m.1 == name && self.fs.exists(m.2)).map(|m| FS + m.2 as u64).or_else(|| self.r.tree.child(dir, name))
    }
    fn name(&self, id: u64) -> String {
        if id < FS {
            return self.r.tree.name(id);
        }
        self.fs.get((id - FS) as Id).map_or(String::new(), |n| n.name.clone())
    }
    fn stat(&self, id: u64) -> Option<Stat> {
        if id < FS {
            return self.r.tree.stat(id);
        }
        let i = (id - FS) as Id;
        let (b, size) = (self.bytes(i), self.lungo(i));
        let (dir, min) = self.fs.get(i).map_or((false, 0), |n| (n.is_dir(), n.mtime));
        if !dir && size.is_none() {
            return None;
        }
        // Chi non ha mai detto niente: si esegue quello che è un programma o uno script.
        let exec = dir || self.r.exec.get(&i).copied().unwrap_or_else(|| b.is_some_and(|b| b.starts_with(b"\x7fELF") || b.starts_with(b"#!") || b.starts_with(b"MZ") || haiku_cushion::is_mac(b)));
        let mtime = self.r.times.get(&i).copied().unwrap_or((Y2026 + min as u64 * 60) * 1_000_000_000);
        Some(Stat { what: if dir { What::Dir } else { What::File }, size: size.unwrap_or(0), mtime, exec })
    }
    fn list(&self, dir: u64) -> Vec<(String, u64)> {
        if dir >= FS {
            return self.fs.children((dir - FS) as Id).into_iter().filter(|&i| self.fs.node(i).is_dir() || self.lungo(i).is_some()).map(|i| (self.fs.node(i).name.clone(), FS + i as u64)).collect();
        }
        let mut v = self.r.tree.list(dir);
        for m in self.r.mounts.iter().filter(|m| m.0 == dir) {
            v.retain(|x| x.0 != m.1);
            v.push((m.1.clone(), FS + m.2 as u64));
        }
        v
    }
    fn link(&self, id: u64) -> Option<String> {
        if id < FS { self.r.tree.link(id) } else { None }
    }
    fn read(&self, id: u64, off: u64, buf: &mut [u8]) -> usize {
        if id < FS {
            return self.r.tree.read(id, off, buf);
        }
        let Some(b) = self.bytes((id - FS) as Id) else { return self.dal_disco((id - FS) as Id, off, buf) };
        let b = &b[(off as usize).min(b.len())..];
        let n = buf.len().min(b.len());
        buf[..n].copy_from_slice(&b[..n]);
        n
    }
    fn page(&self, id: u64, n: u64) -> Option<Rc<Page>> {
        if id < FS { self.r.tree.page(id, n) } else { None }
    }
    fn write(&mut self, id: u64, off: u64, data: &[u8]) -> Result<(), i64> {
        if id < FS {
            return self.r.tree.write(id, off, data);
        }
        let e = (off as usize).checked_add(data.len()).filter(|&e| e <= FILE_MAX).ok_or(ENOSPC)?;
        let v = self.edit((id - FS) as Id)?;
        if v.len() < e {
            v.try_reserve(e - v.len()).map_err(|_| ENOSPC)?;
            v.resize(e, 0);
        }
        v[off as usize..e].copy_from_slice(data);
        Ok(())
    }
    fn resize(&mut self, id: u64, len: u64) -> Result<(), i64> {
        if id < FS {
            return self.r.tree.resize(id, len);
        }
        if len as usize > FILE_MAX {
            return Err(ENOSPC);
        }
        if len == 0 && self.may((id - FS) as Id) {
            // Chi riscrive da capo non deve prima rileggerlo tutto.
            self.r.open.insert((id - FS) as Id, Vec::new());
        }
        let v = self.edit((id - FS) as Id)?;
        v.try_reserve((len as usize).saturating_sub(v.len())).map_err(|_| ENOSPC)?;
        v.resize(len as usize, 0);
        Ok(())
    }
    fn create(&mut self, dir: u64, name: &str, what: What) -> Result<u64, i64> {
        if dir < FS {
            let Some((d, vero)) = self.posto(dir, name).map(|d| (d, name.into())).or_else(|| self.accanto(dir, name)).filter(|_| what == What::File) else { return self.r.tree.create(dir, name, what) };
            let id = self.create(FS + d as u64, &vero, what)?;
            self.r.mounts.retain(|m| (m.0, m.1.as_str()) != (dir, name));
            self.r.mounts.push((dir, name.into(), (id - FS) as Id));
            return Ok(id);
        }
        let d = (dir - FS) as Id;
        if self.fs.lookup(d, name).is_some() {
            return Err(EEXIST);
        }
        if !self.may(d) {
            return Err(EACCES);
        }
        let kind = match what {
            What::Dir => Kind::Folder,
            What::File => crate::apps::sh::kind_for(name, Vec::new()),
            // La scrivania non ha collegamenti.
            What::Link => return Err(EPERM),
        };
        let i = self.fs.add(d, name, kind, 0, 0);
        self.r.exec.insert(i, false);
        Ok(FS + i as u64)
    }
    fn remove(&mut self, id: u64) -> Result<(), i64> {
        if id < FS {
            return self.r.tree.remove(id);
        }
        let i = (id - FS) as Id;
        if !self.may(i) || self.fs.bloccato(i).is_some() || self.mount(id).is_some_and(|_| self.fs.node(i).is_dir()) {
            return Err(EACCES);
        }
        if !self.fs.children(i).is_empty() {
            return Err(ENOTEMPTY);
        }
        // Chi l'ha aperto lo legge ancora, fino a `forget`.
        if let Some(b) = self.bytes(i).map(<[u8]>::to_vec) {
            self.r.open.insert(i, b);
        }
        self.fs.remove(i);
        Ok(())
    }
    fn rename(&mut self, id: u64, dir: u64, name: &str) -> Result<(), i64> {
        if let Some(r) = self.grande(id, dir, name) {
            return r;
        }
        if id < FS && dir < FS && self.posto(dir, name).is_none() && self.accanto(dir, name).filter(|_| self.stat(id).is_some_and(|s| s.what == What::File && s.size <= FILE_MAX as u64)).is_none() {
            return self.r.tree.rename(id, dir, name);
        }
        // Fra il suo mondo e la scrivania un file si copia (così salva chi scrive prima da un'altra parte); con una
        // cartella `mv` fa da sé.
        if id < FS || dir < FS {
            let s = self.stat(id).filter(|s| s.what == What::File && s.size <= FILE_MAX as u64).ok_or(EXDEV)?;
            let mut b = vec![0; s.size as usize];
            self.read(id, 0, &mut b);
            let new = self.create(dir, name, What::File)?;
            return self.write(new, 0, &b).inspect_err(|_| _ = self.remove(new)).and_then(|_| self.remove(id));
        }
        let (i, d) = ((id - FS) as Id, (dir - FS) as Id);
        if !self.may(i) || !self.may(d) || self.fs.bloccato(i).is_some() {
            return Err(EACCES);
        }
        let n = self.fs.node_mut(i);
        (n.parent, n.name) = (d, name.into());
        Ok(())
    }
    fn set_exec(&mut self, id: u64, on: bool) {
        if id < FS {
            return self.r.tree.set_exec(id, on);
        }
        self.r.exec.insert((id - FS) as Id, on);
    }
    fn writable(&self, id: u64) -> bool {
        id < FS || self.may((id - FS) as Id)
    }
    fn touch(&mut self, id: u64, ns: u64) {
        if id < FS {
            return self.r.tree.touch(id, ns);
        }
        let i = (id - FS) as Id;
        self.r.times.insert(i, ns);
        if self.fs.exists(i) {
            self.fs.node_mut(i).mtime = minuti(ns);
        }
    }
    fn forget(&mut self, id: u64) {
        if id < FS {
            return self.r.tree.forget(id);
        }
        self.r.open.remove(&((id - FS) as Id));
    }
    fn room(&self) -> Option<(u64, u64)> {
        self.r.tree.room()
    }
}

/// Un programma in corso, con i suoi figli. Chiuderlo (`drop`) li ferma tutti.
pub struct Run {
    s: Session,
    root: Root,
    /// Lo schermo, se scrive nella finestra; altrimenti `out` ed `err` raccolgono quello che scrive.
    pub vt: Option<Vt>,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    flushed: u64,
    /// Chi risponde dei permessi (`perms`), e la rete se ce l'ha.
    chi: String,
    net: Option<Box<dyn Net>>,
    /// È del sistema (l'officina): la rete non si chiede.
    pub di_sistema: bool,
    /// Fa solo un'anteprima: niente rete e niente suono, e non si chiede.
    muto: bool,
    /// App installata: dove stanno i file suoi, e quando sono andati sul disco l'ultima volta.
    casa: Option<Rc<dyn Store>>,
    salvata: u64,
    /// Alla fine del suo turno aveva ancora da fare.
    lavora: bool,
    /// Può essere un programma di installazione: alla fine si guarda che cosa ha lasciato.
    pub installa: bool,
    /// È il programma che la persona sta usando: i controller di gioco sono suoi.
    pub davanti: bool,
    /// Quelli che sta facendo vibrare.
    tremano: Vec<u32>,
}

impl Run {
    /// `path` e `cwd` sono percorsi come li vede il programma. `input`: quello che legge al posto della tastiera.
    /// `chi`: il nome sotto cui la persona gli concede i permessi.
    pub fn start(fs: &mut Fs, mut root: Root, chi: &str, path: &str, args: &[String], env: &[(String, String)], cwd: &str, tty: Option<(u16, u16)>, input: Option<Vec<u8>>) -> Result<Run, String> {
        let h = hooks().ok_or(MANCA)?;
        let m = (h.machine)().ok_or(MANCA)?;
        let (pages, _) = (h.free)();
        let bytes = |v: &str| v.as_bytes().to_vec();
        let args = args.iter().map(|a| bytes(a)).collect();
        let env = env.iter().map(|(k, v)| bytes(&format!("{k}={v}"))).collect();
        let (mono, real) = (h.mono, (h.real)());
        root.tree.born = real;
        let mut files = View { r: &mut root, fs };
        let at = cwd.split('/').filter(|p| !p.is_empty()).try_fold(0, |d, p| files.child(d, p)).unwrap_or(0);
        let mut w = World { files: &mut files, mono: &mono, real, random: &mut || (h.random)(), cores: m.crew() as u32, ram_mb: (pages / 256) as u32, net: None, audio: None };
        let mut s = Session::start(m, &mut w, path, args, env, at, tty).map_err(|e| match e {
            ENOENT => "mancano le sue librerie: va installato come app, che le porta dentro".into(),
            ENOEXEC => "non è un programma per questo computer (serve x86-64 a 64 bit)".into(),
            haiku_cushion::ENOSYS => "non è un programma che si apre: è un pezzo di Windows".into(),
            ENOMEM => "memoria finita".into(),
            EACCES => "non è un programma".into(),
            e => format!("non parte (errore {e})"),
        })?;
        s.limit(pages / 4 * 3);
        if let Some(b) = input {
            s.feed(b);
        }
        Ok(Run { s, root, vt: tty.map(|(c, r)| Vt::new(c as usize, r as usize)), out: Vec::new(), err: Vec::new(), flushed: 0, chi: chi.into(), net: None, di_sistema: false, muto: false, casa: None, salvata: 0, lavora: false, installa: false, davanti: false, tremano: Vec::new() })
    }

    /// Avvia il programma `path` (un percorso nel pacchetto) dell'app installata `n`; `monta`: i file e le
    /// cartelle della persona che vede.
    pub fn app(fs: &mut Fs, n: u8, path: &str, monta: &[Id], args: &[String], env: &[(String, String)], cwd: &str, tty: Option<(u16, u16)>, input: Option<Vec<u8>>) -> Result<Run, String> {
        let (mut root, id, casa, avvia) = Run::mondo(fs, n, true)?;
        monta.iter().for_each(|&i| (crate::importa::rifai(fs, i), root.mount(fs, i)).1);
        let (mut env, windows, prova) = (env.to_vec(), pacchetti::origine(n) == Origin::Windows, pacchetti::in_prova(n));
        let setup = windows && if prova { avvia } else { haiku_scarta::app::installatore(path.rsplit('/').next().unwrap_or(path), None) };
        if setup { env.push(("__COMPAT_LAYER".into(), "RunAsAdmin".into())); }
        let mut r = Run::start(fs, root, &id, &format!("/{path}"), args, &env, cwd, tty, input)?;
        (r.casa, r.installa) = (casa, windows && (setup || prova));
        Ok(r)
    }

    /// Un'app installata fa l'anteprima del file `f`, senza finestre, in un mondo che poi sparisce: vede quel file e basta,
    /// nemmeno i suoi. `None` se nessuna sa farla. Dà anche il nome dell'app; finito, si guarda `foto`.
    pub fn per_anteprima(fs: &mut Fs, f: Id) -> Option<(Run, String)> {
        hooks()?;
        let est = crate::app::estensione(&fs.node(f).name);
        let (n, a, cmd) = pacchetti::elenco(fs).into_iter().filter(|&n| pacchetti::origine(n) == Origin::Linux).find_map(|n| {
            let a = pacchetti::app(n)?;
            let c = a.anteprime.iter().find(|p| !est.is_empty() && p.0.split(' ').any(|e| e == est))?.1.clone();
            Some((n, a, c))
        })?;
        let (mut root, ..) = Run::mondo(fs, n, false).ok()?;
        let nome = format!("a.{est}");
        if reale(fs, f) {
            let tmp = root.tree.dirs("/tmp").ok()?;
            root.mounts.push((tmp, nome.clone(), f));
            root.solo = true;
        } else {
            let b = pacchetti::byte(fs, f)?.into_owned();
            root.tree.put(&format!("/tmp/{nome}"), What::File, b, false).ok()?;
        }
        let cmd = cmd.replace("%i", &format!("/tmp/{nome}")).replace("%u", &format!("file:///tmp/{nome}")).replace("%o", "/tmp/a.png").replace("%s", "1024");
        let mut env = crate::apps::sh::ambiente(fs, "/tmp", "/tmp");
        env.push(("XDG_RUNTIME_DIR".into(), CORSA.into()));
        let mut args: Vec<String> = cmd.split(' ').map(Into::into).collect();
        // Un'app con le finestre ha una partenza che le prepara il posto; un comando no.
        let path = if a.entry.ends_with("haiku/avvia") {
            env.push(("ANTEPRIMA".into(), cmd));
            args.truncate(1);
            format!("/{}", a.entry)
        } else if args[0].starts_with('/') {
            args[0].clone()
        } else {
            format!("/usr/bin/{}", args[0])
        };
        let mut r = Run::start(fs, root, "", &path, &args, &env, "/tmp", None, Some(Vec::new())).ok()?;
        r.muto = true;
        Some((r, a.name))
    }

    /// L'anteprima che ha lasciato: una PNG o un PDF.
    pub fn foto(&self) -> Option<Vec<u8>> {
        let t = &self.root.tree;
        let tmp = t.child(0, "tmp")?;
        ["a.png", "a.pdf"].iter().find_map(|n| {
            let i = t.child(tmp, n)?;
            let mut b = vec![0; t.stat(i).filter(|s| s.what == What::File && (1..=8 << 20).contains(&s.size))?.size as usize];
            t.read(i, 0, &mut b);
            Some(b)
        })
    }

    /// Quello che l'app `n` vede: il suo pacchetto e, se `sue`, i file che tiene da una volta all'altra. Poi il suo nome fra
    /// i permessi, dove stanno quei file, e se è un programma di installazione da avviare (`Modo::Avvia`).
    fn mondo(fs: &mut Fs, n: u8, sue: bool) -> Result<(Root, String, Option<Rc<dyn Store>>, bool), String> {
        // Aperto senza installarlo: il pacchetto si fa adesso, in memoria, e di suo non resta niente.
        let (prova, mut avvia) = (pacchetti::in_prova(n), false);
        let (d, c): (Rc<dyn Source>, Capo) = if prova {
            let (b, modo) = crate::exe::apri(fs, pacchetti::file_di(fs, n).ok_or("Il file non c'è più.")?)?;
            avvia = modo == crate::exe::Modo::Avvia;
            let c = crate::exe::leggi(&b).ok_or("Il file non si legge.")?.0;
            (Rc::new(b), c)
        } else {
            let (d, c) = pacchetti::a_pezzi(fs, n)?;
            (Rc::new(d), c)
        };
        let id = pacchetti::chiave(n);
        let vecchia = if prova || !sue { None } else { pacchetti::casa_vecchia(&id) };
        let larga = vecchia.as_ref().map(|b| b.len() as u64);
        // Se quella di prima non ci sta, resta dov'è e per questa volta non si salva: meglio che perderne un pezzo.
        let casa = if prova || !sue { None } else { pacchetti::casa(&id) }.filter(|c| larga.is_none_or(|n| c.room().0 > n * 2));
        let mut root = Root::app(&fs.node(fs.home).name, d, &c, casa.as_ref(), vecchia);
        if let (Some(c), Some(_)) = (&casa, larga) {
            c.sync();
            pacchetti::disco(pacchetti::Op::Casa(&id));
        }
        let o = pacchetti::origine(n);
        let (linux, windows) = (o == Origin::Linux, o == Origin::Windows);
        if windows || o != Origin::Haiku && pacchetti::app(n).is_some_and(|a| a.window.is_some()) {
            let dir = if windows { "/Windows/Fonts" } else { "/usr/share/fonts/haiku" };
            for d in ["/Windows/System32", "/Windows/SysWOW64", "/Windows/Temp", "/Program Files/Common Files", "/Program Files (x86)", "/ProgramData"] {
                let _ = root.tree.dirs(d);
            }
            for (nome, b) in crate::text::per_windows() {
                let _ = root.tree.put_part(&format!("{dir}/{nome}.ttf"), &(Rc::new(b) as Rc<dyn Source>), 0, b.len() as u64, false);
            }
        }
        if !windows {
            let _ = root.tree.dirs(CORSA);
        }
        if linux {
            // Con `C.UTF-8` le traduzioni non si cercano nemmeno: le lingue ci sono, coi numeri scritti come in quella.
            for l in ["it_IT", "en_US"] {
                let _ = root.tree.put(&format!("/usr/lib/locale/{l}.utf8"), What::Link, "C.utf8".into(), false);
            }
            for (p, b) in haiku_cushion::pointers() {
                let _ = root.tree.put(&format!("/usr/share/icons/haiku/cursors/{p}"), What::File, b, false);
            }
            let _ = root.tree.put("/etc/fonts/local.conf", What::File, CARATTERI.into(), false);
        }
        Ok((root, id, casa, avvia))
    }

    /// Da adesso vede il file `id`; ridà il percorso con cui lo trova.
    pub fn mostra(&mut self, fs: &mut Fs, id: Id) -> String {
        crate::importa::rifai(fs, id);
        self.root.mount(fs, id);
        fs.path(id)
    }

    /// Da adesso può creare `name` nella cartella `dir`.
    pub fn concede(&mut self, fs: &Fs, dir: Id, name: &str) -> String {
        self.root.posto(fs, dir, name);
        format!("{}/{name}", fs.path(dir).trim_end_matches('/'))
    }

    /// Quello che finisce di scaricare va nella cartella Download della persona.
    pub fn scarica(&mut self) {
        self.root.scarichi = self.root.tree.dirs(&format!("{CASA}/Downloads")).ok();
    }

    /// I file che il programma, finito, ha lasciato fuori dalle cartelle provvisorie, coi percorsi dalla radice.
    pub fn lascia(&mut self) -> Vec<(String, Vec<u8>)> {
        let t = &mut self.root.tree;
        let (mut v, mut da) = (Vec::new(), Vec::from([(0, String::new())]));
        while let Some((d, pre)) = da.pop() {
            for (n, i) in t.list(d) {
                let p = format!("{pre}{n}");
                match t.stat(i).map(|s| s.what) {
                    Some(What::Dir) if !["tmp", "dev", "etc", "usr", "var", "run", "Windows/Temp", "home/user/AppData/Local/Temp"].contains(&&*p) => da.push((i, p + "/")),
                    Some(What::File) if t.changed(i) => {
                        v.push((p, t.data(i)));
                        // Così non sta due volte in memoria.
                        let _ = t.remove(i);
                        t.forget(i);
                    }
                    _ => {}
                }
            }
        }
        v
    }

    /// Il file della persona che il programma chiama `path`, se lo vede.
    pub fn vero(&self, fs: &Fs, path: &str) -> Option<Id> {
        let (Root { tree, mounts, .. }, (dir, name)) = (&self.root, path.rsplit_once('/')?);
        let dir = dir.split('/').filter(|p| !p.is_empty()).try_fold(0, |d, p| tree.child(d, p));
        let suo = mounts.iter().find(|m| Some(m.0) == dir && m.1 == name && fs.exists(m.2)).map(|m| m.2);
        suo.or_else(|| fs.resolve(crate::fs::ROOT, path).filter(|&i| mounts.iter().any(|m| fs.is_within(i, m.2))))
    }

    /// L'app viene riaperta mentre gira (`Session::again`), coi file `monta`.
    pub fn ancora(&mut self, fs: &mut Fs, path: &str, monta: &[Id], args: &[String]) -> Result<(), String> {
        let h = hooks().ok_or(MANCA)?;
        let m = (h.machine)().ok_or(MANCA)?;
        monta.iter().for_each(|&i| (crate::importa::rifai(fs, i), self.root.mount(fs, i)).1);
        let mut files = View { r: &mut self.root, fs };
        let mut w = World { files: &mut files, mono: &h.mono, real: (h.real)(), random: &mut || (h.random)(), cores: m.crew() as u32, ram_mb: ((h.free)().0 / 256) as u32, net: None, audio: None };
        self.s.again(&mut w, &format!("/{path}"), args.iter().map(|a| a.as_bytes().to_vec()).collect()).map_err(|e| format!("non parte (errore {e})"))
    }

    /// Fa girare il programma per `ns`. Vero se ha scritto qualcosa o ha finito.
    pub fn step(&mut self, fs: &mut Fs, ns: u64) -> bool {
        let _t = crate::misure::qui(crate::misure::luogo::GUSCIO);
        let Some(h) = hooks() else { return false };
        let Some(m) = (h.machine)() else { return false };
        let (mono, real) = (h.mono, (h.real)());
        // Il permesso si può dare e togliere mentre gira.
        let (decisi, concessi) = crate::perms::get(&self.chi);
        self.s.may_ask = decisi & NET == 0 && !self.muto;
        if self.muto || concessi & NET == 0 && !self.di_sistema {
            self.net = None;
        } else {
            self.net.get_or_insert_with(|| (h.net)(&self.chi));
        }
        self.giochi(&h);
        let end = mono() + ns;
        // I file che scrive stanno in memoria: al massimo tre quarti di quella libera adesso.
        self.root.tree.max = self.root.tree.used() + (h.free)().0 * 3072;
        let mut files = View { r: &mut self.root, fs };
        loop {
            let net = self.net.as_deref();
            let mut w = World { files: &mut files, mono: &mono, real, random: &mut || (h.random)(), cores: m.crew() as u32, ram_mb: ((h.free)().0 / 256) as u32, net, audio: if self.muto { None } else { Some(&voce) } };
            // Fermo ad aspettare, ma la rete sta portando qualcosa: non si aspetta il prossimo fotogramma.
            self.lavora = self.s.step(m, &mut w, ns);
            if self.lavora || mono() >= end || self.s.code.is_some() || !net.is_some_and(|n| n.busy()) {
                break;
            }
        }
        let new = !self.s.term.out.is_empty() || !self.s.err.is_empty();
        match &mut self.vt {
            Some(v) => {
                v.feed(&core::mem::take(&mut self.s.term.out));
                let r = core::mem::take(&mut v.reply);
                self.s.type_in(&r);
            }
            None => self.out.append(&mut self.s.term.out),
        }
        self.err.append(&mut self.s.err);
        if self.out.len() + self.err.len() > OUT_MAX && self.s.code.is_none() {
            self.err.extend(b"ha scritto troppo: fermato\n");
            self.s.close(m);
        }
        let now = mono();
        if self.s.code.is_some() || now.saturating_sub(self.flushed) > 500_000_000 {
            self.flushed = now;
            self.root.flush(fs, self.s.code.is_some());
        }
        // Quello che ha scritto è già sul disco, ma di una corrente che manca si perde ciò che viene dopo questo.
        if self.s.code.is_some() || now.saturating_sub(self.salvata) > 10_000_000_000 {
            self.salvata = now;
            self.casa.iter().for_each(|c| c.sync());
        }
        new || self.s.code.is_some()
    }

    /// I controller di gioco: chi non è davanti li vede fermi, e quello che faceva vibrare smette.
    fn giochi(&mut self, h: &Hooks) {
        let davanti = self.davanti && !COPERTA.load(Ordering::Relaxed);
        let mut v = (h.pads)(self.s.pads.used() && davanti);
        if !davanti {
            v.iter_mut().for_each(|p| p.1 = Pad::default());
            self.tremano.drain(..).for_each(|id| (h.rumble)(id, 0, 0));
        }
        self.s.pads.set(&v, (h.mono)());
        for (id, a, b) in core::mem::take(&mut self.s.pads.rumble) {
            if davanti {
                (h.rumble)(id, a, b);
                self.tremano.retain(|&t| t != id);
                if (a, b) != (0, 0) {
                    self.tremano.push(id);
                }
            }
        }
    }

    /// KB di memoria e fili, per il Monitor attività.
    pub fn peso(&self) -> (u64, u64) {
        let (pagine, fili) = self.s.peso();
        (pagine as u64 * 4, fili as u64)
    }

    /// Un altro turno prima del prossimo fotogramma, per chi ha ancora da fare o si è svegliato. Falso se non gli serve.
    pub fn avanza(&mut self, fs: &mut Fs, ns: u64) -> bool {
        let Some(h) = hooks() else { return false };
        let si = self.code().is_none() && self.out.len() + self.err.len() < OUT_MAX / 4 && (self.lavora || self.s.alarm().is_some_and(|a| a <= (h.mono)()));
        if si {
            self.step(fs, ns);
        }
        si
    }

    /// Lo fa girare finché finisce, al massimo per `ns`: lo stato d'uscita, se ce l'ha fatta.
    pub fn finish(&mut self, fs: &mut Fs, ns: u64) -> Option<i32> {
        let mono = hooks()?.mono;
        let end = mono() + ns;
        while self.code().is_none() && mono() < end {
            self.step(fs, 50_000_000);
        }
        self.code()
    }

    /// Il programma è fermo: vuole la rete e la persona non ha ancora deciso.
    pub fn asks_net(&self) -> bool {
        self.s.asks_net && crate::perms::get(&self.chi).0 & NET == 0
    }
    pub fn domanda(&self) -> String {
        let chi = (self.chi != TERMINALE).then(|| pacchetti::nome_di(&self.chi)).flatten();
        match chi {
            Some(n) => format!("«{n}» {}", crate::lang::tr("vuole usare la rete. La permetti? s = sì, n = no")),
            None => crate::lang::tr("Questo programma vuole usare la rete. La permetti ai programmi Linux del Terminale? s = sì, n = no").into(),
        }
    }
    pub fn allow_net(&mut self, yes: bool) {
        self.s.asks_net = false;
        crate::perms::set(&self.chi, NET, yes);
    }

    /// Stato d'uscita, quando ha finito.
    pub fn code(&self) -> Option<i32> {
        self.s.code
    }
    pub fn type_in(&mut self, b: &[u8]) {
        self.s.type_in(b);
    }
    pub fn resize(&mut self, cols: usize, rows: usize) {
        if let Some(v) = self.vt.as_mut().filter(|v| (v.cols, v.rows) != (cols.max(2), rows.max(2))) {
            v.resize(cols, rows);
            self.s.resize(v.cols as u16, v.rows as u16);
        }
    }
    /// Le finestre del programma.
    pub fn screen(&mut self) -> &mut haiku_cushion::screen::Screen {
        &mut self.s.screen
    }
    /// Chiamate che il programma ha fatto e il layer non ha.
    pub fn missing(&self) -> String {
        self.s.missing()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.casa.iter().for_each(|c| c.sync());
        if let Some(m) = hooks().and_then(|h| (h.machine)()) {
            self.s.close(m);
        }
    }
}

/// Un suono di un'app nel motore del sistema.
struct Suona(Box<dyn suono::Voce>);

fn voce(hz: u32, canali: u8) -> Option<Box<dyn haiku_cushion::Voice>> {
    Some(Box::new(Suona(suono::apri(suono::Cosa::Campioni(hz, canali))?)))
}

impl haiku_cushion::Voice for Suona {
    fn room(&self) -> usize {
        self.0.posto()
    }
    fn write(&mut self, q31: &[i32]) {
        self.0.scrivi(q31);
    }
    fn ms(&mut self) -> u32 {
        self.0.ms()
    }
    fn flush(&mut self) {
        self.0.vai(0);
    }
    fn play(&mut self, on: bool) {
        self.0.suona(on);
    }
}

#[cfg(test)]
mod prove {
    use super::*;

    /// Una foto e un film che stanno sul disco si leggono; la foto cambiata torna una foto, coi byte del programma.
    #[test]
    fn foto_e_film() {
        use prisma::{image::{encode, Format}, Image};
        let foto = |c: u32| encode(&Image { w: 40, h: 30, px: vec![0xFF00_0000 | c; 1200] }, Format::Png, 90).unwrap();
        let mut fs = Fs::default();
        let mut r = Root::new("user", CASA);
        let (film_dir, foto_dir) = (fs.movies, fs.pictures);
        let film = fs.add_casa(film_dir, "film.mkv", Vec::new(), 5, 40 << 20, 0);
        fs.fetch_at = Some(|h, at, o| {
            assert_eq!(h, 5);
            o.iter_mut().enumerate().for_each(|(i, b)| *b = ((at + i as u64) >> 9) as u8);
            Ok(())
        });
        let gatto = crate::importa::import_photo(&mut fs, foto_dir, "gatto.png", &foto(0x336699), 0).unwrap();
        fs.originali.clear();
        crate::importa::rifai(&mut fs, gatto);
        [film, gatto].iter().for_each(|&i| r.mount(&fs, i));
        let (df, dg) = (r.mounts[0].0, r.mounts[1].0);
        let mut v = View { r: &mut r, fs: &mut fs };
        let f = v.child(df, "film.mkv").unwrap();
        assert_eq!(v.stat(f).unwrap().size, 40 << 20);
        let mut b = vec![0; 300_000];
        for (at, n) in [(0, 10), (131_000, 200), (1 << 20, 300_000), ((40 << 20) - 7, 100)] {
            let k = v.read(f, at, &mut b[..n]);
            assert_eq!(k as u64, (n as u64).min((40 << 20) - at));
            assert!(b[..k].iter().enumerate().all(|(i, &x)| x == ((at + i as u64) >> 9) as u8), "{at}");
        }
        assert_eq!(v.write(f, 0, b"x"), Err(ENOSPC));
        let g = v.child(dg, "gatto.png").unwrap();
        let k = v.read(g, 0, &mut b);
        assert!(k > 60 && b.starts_with(b"\x89PNG"));
        // Riscritta da capo, in due volte.
        let (nuova, i) = (foto(0xCC2200), (g - FS) as Id);
        v.resize(g, 0).unwrap();
        v.write(g, 0, &nuova[..50]).unwrap();
        r.flush(&mut fs, false);
        let mut v = View { r: &mut r, fs: &mut fs };
        v.write(g, 50, &nuova[50..]).unwrap();
        r.flush(&mut fs, false);
        r.flush(&mut fs, false);
        assert!(matches!(fs.node(i).kind, Kind::Image { w: 40, h: 30, .. }) && !fs.is_remote(i));
        assert_eq!(fs.originali[&i], nuova);
    }

    /// Un file scaricato arriva in Download col nome giusto; quello grande ci passa dal disco, anche a programma chiuso.
    #[test]
    fn scaricati() {
        use crate::custodia::prove::{casa_finta, Finto};
        let (casa, s) = casa_finta(true);
        let mut fs = Fs::new();
        crate::custodia::carica(&mut fs, Box::new(Finto(casa.clone(), Vec::new())));
        fs.servizio = Some(s);
        fs.fetch_at = Some(|_, _, _| Ok(()));
        let store = Rc::new(haiku_cushion::finto::Finto::new(1 << 30));
        let mut r = Root::new("user", CASA);
        r.tree.attach(store.clone(), &[(CASA, "")]);
        let dir = r.tree.dirs(&format!("{CASA}/Downloads")).unwrap();
        r.scarichi = Some(dir);
        let mut v = View { r: &mut r, fs: &mut fs };
        let giu = v.fs.downloads;
        // Firefox: prima il posto, vuoto, poi il file vero sopra.
        let posto = v.create(dir, "nota.txt", What::File).unwrap();
        let f = v.create(dir, "nota.txt.part", What::File).unwrap();
        assert!(posto >= FS && f < FS);
        v.write(f, 0, b"ciao").unwrap();
        v.remove(posto).unwrap();
        v.rename(f, dir, "nota.txt").unwrap();
        let n = v.fs.lookup(giu, "nota.txt").unwrap();
        assert_eq!(v.lungo(n), Some(4));
        // Uno grande.
        let f = v.create(dir, "disco.iso.crdownload", What::File).unwrap();
        let grande: Vec<u8> = (0..(33u32 << 20) + 5).map(|i| (i >> 10) as u8).collect();
        v.write(f, 0, &grande).unwrap();
        v.rename(f, dir, "disco.iso").unwrap();
        let i = v.fs.lookup(giu, "disco.iso").unwrap();
        assert_eq!(v.child(dir, "disco.iso"), Some(FS + i as u64));
        assert_eq!(v.stat(FS + i as u64).unwrap().size, grande.len() as u64);
        drop(r);
        let mut giri = 0;
        while fs.in_arrivo(i) {
            crate::custodia::custodisci(&mut fs).unwrap();
            assert_eq!(fs.arrivi_passo(), None);
            giri += 1;
        }
        assert_eq!(giri, 34);
        assert!(casa.borrow()["Downloads/disco.iso"].as_deref() == Some(&grande[..]));
        assert!(!store.all().iter().any(|x| x.path.starts_with(".tolti/+")));
        // Da qui è un file di casa come gli altri: cambia nome anche sul disco.
        fs.rename(i, "linux.iso").unwrap();
        crate::custodia::custodisci(&mut fs).unwrap();
        assert!(casa.borrow().contains_key("Downloads/linux.iso") && !casa.borrow().contains_key("Downloads/disco.iso"));
    }

    /// Un programma vede solo il file scelto; quello che gli scrive accanto col suo nome arriva alla persona, senza toccare
    /// i file che ci sono già, e i provvisori restano fra i suoi.
    #[test]
    fn accanto() {
        let mut fs = Fs::default();
        let docs = fs.docs;
        let f = |n: &str| Kind::Text(n.into());
        let nota = fs.add(docs, "nota.wav", f("la"), 2, 0);
        fs.add(docs, "nota.mp3", f("mia"), 3, 0);
        let mut r = Root::new("user", CASA);
        r.mount(&fs, nota);
        let dir = r.mounts[0].0;
        let mut v = View { r: &mut r, fs: &mut fs };
        assert!(v.child(dir, "nota.mp3").is_none());
        for (n, vero) in [("nota.flac", "nota.flac"), ("nota (1).aiff", "nota (1).aiff"), ("nota.mp3", "nota 2.mp3")] {
            let i = v.create(dir, n, What::File).unwrap();
            v.write(i, 0, b"suono").unwrap();
            assert_eq!(v.child(dir, n), Some(i));
            assert!(v.fs.lookup(docs, vero).is_some(), "{vero}");
        }
        for n in ["nota.wav.tmp", "nota.wav.AbC12", "nota.flac~", "nota.exe", "nota.HMAC", "notare.txt", "altro.flac"] {
            let i = v.create(dir, n, What::File).unwrap();
            assert!(i < FS && v.fs.lookup(docs, n).is_none(), "{n}");
        }
        // Chi scrive altrove e poi dà il nome giusto.
        let i = v.child(dir, "altro.flac").unwrap();
        v.rename(i, dir, "nota.ogg").unwrap();
        assert!(v.fs.lookup(docs, "nota.ogg").is_some());
        assert_eq!(body(v.fs, v.fs.lookup(docs, "nota.mp3").unwrap()), Some(&b"mia"[..]));
        // Un brano appena scritto è un brano: con la sua icona, e lo apre Musica.
        let n = |v: u32| v.to_le_bytes();
        let wav = [&b"RIFF"[..], &n(16036), b"WAVEfmt ", &n(16), &[1, 0, 1, 0], &n(8000), &n(16000), &[2, 0, 16, 0], b"data", &n(16000), &[0; 16000]].concat();
        let i = v.create(dir, "nota (2).wav", What::File).unwrap();
        v.write(i, 0, &wav).unwrap();
        r.flush(&mut fs, true);
        assert!(matches!(&fs.node(fs.lookup(docs, "nota (2).wav").unwrap()).kind, Kind::Audio { secs: 1, .. }));
    }
}
