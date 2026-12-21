//! App installate (docs/package-format.md): ogni app è **un file solo**, il suo `.hpk` firmato in
//! `/Applications`. Metterlo lì è installare, portarlo nel Cestino è disinstallare, svuotare il
//! Cestino cancella anche dati e permessi. `sync` guarda la cartella e porta le differenze su
//! disco (`Op`); la firma si ricontrolla a ogni avvio dell'app (`apps::iso`). Un'app salvata non
//! occupa memoria: i suoi byte si rileggono dal disco quando servono (`byte`).
use crate::fs::{Fs, Id, Kind};
use crate::paint::Bitmap;
use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use haiku_pkg::{Error, Manifest, Origin, Package};

const ARCH: &str = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
/// Oltre questa misura un pacchetto non si apre: sta tutto in memoria.
const MAX: usize = 32 << 20;

/// Quel che si sa di un'app letto dal suo pacchetto.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub version: [u16; 3],
    pub origin: Origin,
    pub caps: u32,
    pub window: Option<(u16, u16)>,
    /// Chiave dello sviluppatore: un aggiornamento deve averla uguale.
    pub dev: [u8; 32],
    pub files: usize,
    pub size: u64,
    pub icon: Option<Bitmap>,
}

impl App {
    pub fn versione(&self) -> String {
        let [a, b, c] = self.version;
        alloc::format!("{a}.{b}.{c}")
    }

    /// Prime 16 cifre della chiave dello sviluppatore, a gruppi.
    pub fn impronta(&self) -> String {
        self.dev[..8].chunks(2).map(|c| alloc::format!("{:02x}{:02x}", c[0], c[1])).collect::<Vec<_>>().join(" ")
    }
}

/// Un'app dentro `/Applications` (o nel Cestino venendo da lì).
#[derive(Clone, Debug)]
pub struct Installata {
    /// Numero dell'app: `AppKind::Pkg(n)`.
    pub n: u8,
    pub file: Id,
    pub cestino: bool,
}

/// Cosa è successo dall'ultima volta, per la scrivania.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cambio {
    Messa(u8),
    /// Nel Cestino o cancellata: la finestra si chiude.
    Tolta(u8),
    /// Il disco non risponde: resta solo finché il computer è acceso.
    NonSalvata(u8),
}

/// Lavoro su disco, per id dell'app; il bool dice se il file sta nel Cestino.
pub enum Op<'a> {
    Scrivi(&'a str, &'a [u8]),
    /// Verso il Cestino (`true`) o indietro.
    Sposta(&'a str, bool),
    Togli(&'a str, bool),
    /// Dati dell'app (`/Library/Application Support/<id>`).
    Dati(&'a str),
}

struct Voce {
    app: App,
    /// Nome per `AppKind::name`: vive quanto il sistema (pochi byte per app).
    nome: &'static str,
    /// Aperta senza installarla.
    prova: bool,
}

/// Rilegge un'app dal disco: id, sta nel Cestino.
pub type Leggi = fn(&str, bool) -> Option<Vec<u8>>;

struct Stato {
    voci: Vec<Voce>,
    disco: Option<(fn(Op) -> bool, Leggi)>,
    radice: Option<[u8; 32]>,
}

struct Chiuso(AtomicBool, UnsafeCell<Stato>);
// SAFETY: allo stato si arriva solo da `con_stato`, col lucchetto.
unsafe impl Sync for Chiuso {}
static STATO: Chiuso = Chiuso(AtomicBool::new(false), UnsafeCell::new(Stato { voci: Vec::new(), disco: None, radice: None }));

/// `f` non deve richiamare questo modulo: il lucchetto non è rientrante.
fn con_stato<R>(f: impl FnOnce(&mut Stato) -> R) -> R {
    while STATO.0.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    // SAFETY: accesso esclusivo grazie al lucchetto.
    let r = f(unsafe { &mut *STATO.1.get() });
    STATO.0.store(false, Ordering::Release);
    r
}

/// Dal kernel: chi scrive le app su disco e chi le rilegge.
pub fn set_disco(f: fn(Op) -> bool, leggi: Leggi) {
    con_stato(|s| s.disco = Some((f, leggi)));
}

fn disco(o: Op) -> bool {
    con_stato(|s| s.disco).is_none_or(|d| d.0(o))
}

/// Chiave radice dei pacchetti: quella fissata a compilazione, o una di prova (anteprime, prove).
pub fn root() -> Option<[u8; 32]> {
    con_stato(|s| s.radice).or_else(haiku_pkg::root_key)
}

/// Solo per anteprime e prove: mai nel kernel di rilascio.
pub fn set_test_root(k: [u8; 32]) {
    con_stato(|s| s.radice = Some(k));
}

pub fn perche(e: Error) -> &'static str {
    match e {
        Error::Chain => "Lo sviluppatore non è autorizzato da HaikuOS.",
        Error::Signature | Error::Digest => "Il pacchetto è stato modificato dopo la firma.",
        Error::Manifest => "La descrizione dell'app non è valida.",
        Error::UnsafePath => "Il pacchetto prova a scrivere fuori dalla sua cartella.",
        Error::TooBig => "Il pacchetto è troppo grande.",
        _ => "Il file non è un pacchetto HaikuOS valido.",
    }
}

fn app_di(p: &Package, m: &Manifest) -> App {
    let icon = m.icon.and_then(|i| p.files().find(|f| f.path == i)).and_then(|f| icona(f.data));
    let (files, size) = p.files().fold((0, 0), |(n, z), f| (n + 1, z + f.data.len() as u64));
    App { id: m.id.into(), name: m.name.into(), version: m.version, origin: m.origin, caps: m.caps.bits(), window: m.window, dev: *p.dev_key, files, size, icon }
}

/// Icona del pacchetto: PNG fino a 512 punti, tenuta a 256.
fn icona(png: &[u8]) -> Option<Bitmap> {
    let i = prisma::probe::probe(png).filter(|i| png.len() <= 1 << 20 && i.w == i.h && (16..=512).contains(&i.w))?;
    let img = prisma::image::decode(png).ok()?;
    let b = Bitmap { w: img.w as i32, h: img.h as i32, px: img.px };
    Some(if i.w > 256 { b.downscale(256, 256) } else { b })
}

/// Legge e **verifica** un pacchetto: catena, firma, digest, architettura, nome.
pub fn verifica(b: &[u8]) -> Result<App, &'static str> {
    let (app, _) = apri(b)?;
    Ok(app)
}

/// Come `verifica`, col programma da avviare.
pub fn apri(b: &[u8]) -> Result<(App, &[u8]), &'static str> {
    let k = root().ok_or("Questo sistema non ha ancora la chiave dei pacchetti.")?;
    if b.len() > MAX {
        return Err(perche(Error::TooBig));
    }
    let p = Package::parse(b).map_err(perche)?;
    let m = p.verify(&k).map_err(perche)?;
    if !m.has_arch(ARCH) {
        return Err("L'app non è fatta per questo computer.");
    }
    // Nessuno si spaccia per un'app del sistema (né con lettere maiuscole, né con segni invisibili).
    let low = crate::fs::lower(m.name);
    if crate::app::ALL_APPS.iter().any(|a| crate::fs::lower(a.name()) == low) || m.name.chars().any(|c| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')) {
        return Err("Usa il nome di un'app del sistema.");
    }
    gira(m.origin)?;
    let elf = p.files().find(|f| f.path == m.entry).ok_or("Nel pacchetto manca il programma.")?.data;
    Ok((app_di(&p, &m), elf))
}

/// Descrizione senza verifica: per le app già installate, che si verificano all'avvio.
fn descrivi(b: &[u8]) -> Option<App> {
    let p = Package::parse(b).ok()?;
    let m = Manifest::parse(p.manifest).ok()?;
    Some(app_di(&p, &m))
}

/// Dà un numero all'app (sempre lo stesso per lo stesso id); `None` oltre 255.
pub fn registra(app: App, prova: bool) -> Option<u8> {
    con_stato(|s| {
        let i = s.voci.iter().position(|v| v.app.id == app.id && v.prova == prova);
        let nome = match i.map(|i| s.voci[i].nome).filter(|n| *n == app.name) {
            Some(n) => n,
            None => app.name.clone().leak(),
        };
        let v = Voce { app, nome, prova };
        let i = match i {
            Some(i) => {
                s.voci[i] = v;
                i
            }
            None if s.voci.len() < 255 => {
                s.voci.push(v);
                s.voci.len() - 1
            }
            None => return None,
        };
        Some(i as u8)
    })
}

/// L'app numero `n`.
pub fn app(n: u8) -> Option<App> {
    con_stato(|s| s.voci.get(n as usize).map(|v| v.app.clone()))
}

pub fn nome(n: u8) -> &'static str {
    con_stato(|s| s.voci.get(n as usize).map_or("App", |v| v.nome))
}

pub fn origine(n: u8) -> Origin {
    con_stato(|s| s.voci.get(n as usize).map_or(Origin::Haiku, |v| v.app.origin))
}

/// Il sistema d'origine come si legge, se non è HaikuOS.
pub fn origine_nome(o: Origin) -> Option<&'static str> {
    Some(match o {
        Origin::Haiku => return None,
        Origin::Linux => "Linux",
        Origin::Windows => "Windows",
        Origin::Android => "Android",
        Origin::Mac => "macOS",
    })
}

/// Sistemi d'origine che questo kernel sa far partire (bit `1 << Origin`), oltre a HaikuOS.
static STRATI: AtomicU8 = AtomicU8::new(0);

/// Dal kernel: c'è lo strato di compatibilità per le app di `o`.
pub fn set_strato(o: Origin) {
    STRATI.fetch_or(1 << o as u8, Ordering::Relaxed);
}

/// Le app di `o` partono qui? Se no non si installano nemmeno.
pub fn gira(o: Origin) -> Result<(), &'static str> {
    if o == Origin::Haiku || STRATI.load(Ordering::Relaxed) >> o as u8 & 1 != 0 { Ok(()) } else { Err("Questo sistema non sa ancora far partire le app di altri sistemi.") }
}

/// Icona del pacchetto (senza la copia di tutta l'app).
pub fn icona_di(n: u8) -> Option<Bitmap> {
    con_stato(|s| s.voci.get(n as usize).and_then(|v| v.app.icon.clone()))
}

/// I byte di `f`: in memoria, o dal disco se è un'app installata.
pub fn byte(fs: &Fs, f: Id) -> Option<Cow<'_, [u8]>> {
    match &fs.get(f)?.kind {
        Kind::Office(b) if b.is_empty() => {
            let a = fs.installate.iter().find(|a| a.file == f)?;
            let id = app(a.n)?.id;
            con_stato(|s| s.disco).and_then(|d| d.1(&id, a.cestino)).map(Cow::Owned)
        }
        Kind::Office(b) => Some(Cow::Borrowed(b)),
        _ => None,
    }
}

/// L'estensione di un pacchetto nel nome: `.hpk` nostro, `.hlw` Linux, `.hwin` Windows, `.hmac` Mac.
pub fn est(nome: &str) -> Option<String> {
    Some(crate::app::estensione(nome)).filter(|e| Origin::is_ext(e))
}

fn hpk(fs: &Fs, f: Id) -> bool {
    fs.get(f).is_some_and(|n| matches!(n.kind, Kind::Office(_)) && est(&n.name).is_some())
}

/// Il nome del file promette il sistema che c'è scritto dentro? Un'app Linux non si traveste da nostra.
pub fn est_ok(nome: &str, a: &App) -> Result<(), &'static str> {
    if est(nome).as_deref() == Some(a.origin.ext()) { Ok(()) } else { Err("Il nome del file dice un sistema, il pacchetto un altro.") }
}

fn nome_file(a: &App) -> String {
    alloc::format!("{}.{}", a.name, a.origin.ext())
}

/// L'app del file `f`, se è installata (anche nel Cestino).
pub fn di(fs: &Fs, f: Id) -> Option<u8> {
    fs.installate.iter().find(|a| a.file == f).map(|a| a.n)
}

/// App installate e non nel Cestino, per nome.
pub fn elenco(fs: &Fs) -> Vec<u8> {
    let mut v: Vec<u8> = fs.installate.iter().filter(|a| !a.cestino).map(|a| a.n).collect();
    v.sort_by_key(|&n| crate::fs::lower(nome(n)));
    v
}

/// Il file da cui parte l'app `n`: quello installato, o quello aperto senza installarlo.
pub fn file_di(fs: &Fs, n: u8) -> Option<Id> {
    fs.installate.iter().find(|a| a.n == n && !a.cestino).map(|a| a.file).or_else(|| fs.prove.iter().rev().find(|p| p.0 == n).map(|p| p.1)).filter(|&f| fs.exists(f))
}

/// «Apri» senza installare: l'app prende un numero suo, dati e permessi durano finché è aperta.
pub fn prova(fs: &mut Fs, f: Id, app: App) -> Option<u8> {
    let n = registra(app, true)?;
    fs.prove.retain(|p| p.0 != n);
    fs.prove.push((n, f));
    Some(n)
}

/// Vero se l'app `n` è aperta senza essere installata.
pub fn in_prova(n: u8) -> bool {
    con_stato(|s| s.voci.get(n as usize).is_some_and(|v| v.prova))
}

/// Chiave dei permessi dell'app `n`.
pub fn chiave(n: u8) -> String {
    con_stato(|s| s.voci.get(n as usize).map_or(String::new(), |v| if v.prova { alloc::format!("{} (prova)", v.app.id) } else { v.app.id.clone() }))
}

/// L'app `id` già installata (non nel Cestino).
pub fn installata(fs: &Fs, id: &str) -> Option<(Id, App)> {
    fs.installate.iter().filter(|a| !a.cestino).find_map(|a| app(a.n).filter(|p| p.id == id).map(|p| (a.file, p)))
}

/// Si può mettere al posto di quella installata? Solo più nuova e dello stesso sviluppatore.
pub fn aggiorna_ok(old: &App, new: &App) -> Result<(), &'static str> {
    if old.dev != new.dev {
        return Err("Un'altra app con lo stesso nome è già installata.");
    }
    if new.version <= old.version {
        return Err("Questa versione, o una più nuova, è già installata.");
    }
    Ok(())
}

/// Installa: verifica e mette il pacchetto in Applicazioni (o al posto della versione di prima,
/// che resta com'era se qualcosa non va). `sync` lo porta su disco.
pub fn installa(fs: &mut Fs, b: &[u8], now: u32) -> Result<Id, &'static str> {
    let a = verifica(b)?;
    if let Some((f, old)) = installata(fs, &a.id) {
        aggiorna_ok(&old, &a)?;
        if (&old.name, old.origin) != (&a.name, a.origin) {
            let name = fs.free_name(fs.apps, &nome_file(&a));
            fs.node_mut(f).name = name;
        }
        let n = fs.node_mut(f);
        (n.kind, n.size, n.mtime) = (Kind::Office(b.into()), b.len() as u64, now);
        fs.installate.retain(|x| x.file != f); // riletta da `sync`
        fs.approvata = Some(f);
        return Ok(f);
    }
    let name = fs.free_name(fs.apps, &nome_file(&a));
    let f = fs.add(fs.apps, &name, Kind::Office(b.into()), b.len() as u64, now);
    fs.approvata = Some(f);
    Ok(f)
}

/// Un'app trovata su disco all'avvio, col nome `id`: ne tiene solo la descrizione. Falso se non è
/// un pacchetto o se è di un'altra app.
pub fn carica(fs: &mut Fs, id: &str, b: &[u8], cestino: bool) -> bool {
    let Some(a) = descrivi(b).filter(|a| a.id == id) else { return false };
    let dir = if cestino { fs.trash } else { fs.apps };
    let name = fs.free_name(dir, &nome_file(&a));
    let Some(n) = registra(a, false) else { return false };
    let file = fs.add(dir, &name, Kind::Office(Vec::new()), b.len() as u64, 0);
    if cestino {
        fs.node_mut(file).from = Some(fs.apps);
    }
    fs.installate.push(Installata { n, file, cestino });
    true
}

/// Confronta Applicazioni e Cestino con quel che c'era e porta le differenze su disco. Un pacchetto
/// messo in Applicazioni a mano (trascinato) passa la stessa verifica dell'installer: se non va
/// bene resta un file qualunque e aprirlo dice perché.
pub fn sync(fs: &mut Fs) -> Vec<Cambio> {
    let mut out = Vec::new();
    // Sparite: cancellate per sempre.
    let via: Vec<Installata> = fs.installate.iter().filter(|a| !fs.exists(a.file)).cloned().collect();
    fs.installate.retain(|a| !via.iter().any(|v| v.file == a.file));
    for v in via {
        let id = app(v.n).map(|a| a.id).unwrap_or_default();
        disco(Op::Togli(&id, v.cestino));
        // Un'altra copia (una versione rimessa accanto a quella nel Cestino) tiene i dati.
        if !fs.installate.iter().any(|a| a.n == v.n) {
            disco(Op::Dati(&id));
            crate::perms::forget(&id);
        }
        out.push(Cambio::Tolta(v.n));
    }
    // Spostate fra Applicazioni e Cestino. Per ogni app c'è una copia sola in ciascuno dei due.
    for f in fs.installate.iter().map(|a| a.file).collect::<Vec<_>>() {
        let Some(a) = fs.installate.iter().find(|a| a.file == f).cloned() else { continue };
        let c = fs.node(f).parent == fs.trash;
        if c == a.cestino {
            continue;
        }
        let altra = fs.installate.iter().find(|b| b.n == a.n && b.file != f && b.cestino == c).map(|b| b.file);
        match altra {
            // Ripristinata mentre ce n'è già una installata: resta nel Cestino.
            Some(_) if !c => {
                let t = fs.trash;
                let n = fs.node_mut(f);
                (n.parent, n.from) = (t, Some(n.parent));
                continue;
            }
            Some(vecchia) => {
                fs.installate.retain(|b| b.file != vecchia);
                fs.remove(vecchia);
            }
            None => {}
        }
        if let Some(x) = fs.installate.iter_mut().find(|b| b.file == f) {
            x.cestino = c;
        }
        // Nel Cestino può esserci una versione diversa dall'ultima letta.
        let id = app(a.n).map(|a| a.id).unwrap_or_default();
        disco(Op::Sposta(&id, c));
        if let Some(d) = (!c).then(|| byte(fs, f).and_then(|b| descrivi(&b))).flatten() {
            registra(d, false);
        }
        out.push(if c { Cambio::Tolta(a.n) } else { Cambio::Messa(a.n) });
    }
    // Nuove.
    for f in fs.children(fs.apps) {
        if !hpk(fs, f) || di(fs, f).is_some() || fs.rifiutate.contains(&(f, fs.node(f).mtime)) {
            continue;
        }
        let r = byte(fs, f).ok_or("").and_then(|b| verifica(&b)).and_then(|a| {
            est_ok(&fs.node(f).name, &a)?;
            installata(fs, &a.id).map_or(Ok(()), |(_, old)| aggiorna_ok(&old, &a))?;
            Ok(a)
        });
        // Chi non è amministratore installa solo passando dall'installer, che ne chiede uno.
        let Some(a) = r.ok().filter(|_| !fs.sola_lettura || fs.approvata == Some(f)) else {
            fs.rifiutate.push((f, fs.node(f).mtime));
            continue;
        };
        let id = a.id.clone();
        if let Some((old, _)) = installata(fs, &id) {
            // Versione più nuova trascinata sopra: prende il posto di quella di prima.
            fs.installate.retain(|x| x.file != old);
            fs.remove(old);
        }
        let Some(n) = registra(a, false) else { continue };
        fs.installate.push(Installata { n, file: f, cestino: false });
        out.push(Cambio::Messa(n));
        if !byte(fs, f).is_some_and(|b| disco(Op::Scrivi(&id, &b))) {
            out.push(Cambio::NonSalvata(n));
        } else if con_stato(|s| s.disco.is_some()) {
            fs.node_mut(f).kind = Kind::Office(Vec::new());
        }
    }
    fs.approvata = None;
    out
}

#[cfg(test)]
pub mod prove {
    use super::*;

    pub const RADICE: [u8; 32] = [1; 32];

    /// Un pacchetto di prova firmato dallo sviluppatore `dev`.
    pub fn fai(id: &str, nome: &str, ver: &str, extra: &str, dev: u8) -> Vec<u8> {
        set_test_root(haiku_pkg::public_key(&RADICE));
        let m = alloc::format!("id = \"{id}\"\nname = \"{nome}\"\nversion = \"{ver}\"\narch = \"any\"\nentry = \"bin/x\"\n{extra}\n");
        let dev = [dev; 32];
        haiku_pkg::pack(&m, &[("bin/x", b"\x7fELF", haiku_pkg::EXEC)], &dev, &haiku_pkg::sign_dev_key(&RADICE, &haiku_pkg::public_key(&dev))).unwrap()
    }

    #[test]
    fn mettere_togliere_rimettere_cancellare() {
        let mut fs = Fs::new();
        let b = fai("org.ciclo.note", "Notine", "1.0.0", "caps = [\"net\"]", 2);
        let f = installa(&mut fs, &b, 5).unwrap();
        assert_eq!(fs.path(f), "/Applications/Notine.hpk");
        let n = match sync(&mut fs)[..] {
            [Cambio::Messa(n)] => n,
            ref x => panic!("{x:?}"),
        };
        assert_eq!((nome(n), elenco(&fs), file_di(&fs, n)), ("Notine", alloc::vec![n], Some(f)));
        assert!(sync(&mut fs).is_empty(), "niente di nuovo");
        crate::perms::set("org.ciclo.note", 0x20, true);
        // Nel Cestino: sparisce dall'elenco, i permessi restano per chi ci ripensa.
        fs.trash_it(f).unwrap();
        assert_eq!((&sync(&mut fs)[..], elenco(&fs).len()), (&[Cambio::Tolta(n)][..], 0));
        assert_eq!(crate::perms::get("org.ciclo.note").1, 0x20);
        fs.restore(f);
        assert_eq!((&sync(&mut fs)[..], elenco(&fs)), (&[Cambio::Messa(n)][..], alloc::vec![n]));
        // Butto, rimetto la stessa app e provo a ripristinare la copia vecchia: ne resta una.
        fs.trash_it(f).unwrap();
        sync(&mut fs);
        let g = installa(&mut fs, &fai("org.ciclo.note", "Notine", "1.1.0", "", 2), 6).unwrap();
        sync(&mut fs);
        fs.restore(f);
        assert!(sync(&mut fs).is_empty() && fs.node(f).parent == fs.trash && elenco(&fs) == [n]);
        // Anche nel Cestino ne resta una sola, l'ultima buttata.
        fs.trash_it(g).unwrap();
        sync(&mut fs);
        assert_eq!((fs.installate.len(), fs.exists(f)), (1, false));
        fs.restore(g);
        sync(&mut fs);
        let f = g;
        // Svuotare il Cestino la cancella coi suoi permessi.
        fs.trash_it(f).unwrap();
        sync(&mut fs);
        fs.empty_trash();
        assert_eq!(sync(&mut fs), [Cambio::Tolta(n)]);
        assert!(fs.installate.is_empty() && crate::perms::get("org.ciclo.note") == (0, 0));
    }

    #[test]
    fn trascinata_in_applicazioni_vale_solo_se_firmata() {
        let mut fs = Fs::new();
        let mut b = fai("org.drag.uno", "Trascinata", "1.0.0", "", 2);
        let ok = fs.add(fs.downloads, "scaricata.hpk", Kind::Office(b.clone()), 0, 0);
        let k = b.len() - 200;
        b[k] ^= 1;
        let rotta = fs.add(fs.downloads, "rotta.hpk", Kind::Office(b), 0, 0);
        for f in [ok, rotta] {
            fs.move_to(f, fs.apps).unwrap();
        }
        assert_eq!(sync(&mut fs).len(), 1);
        assert_eq!((di(&fs, ok).is_some(), di(&fs, rotta)), (true, None));
        // Una versione più nuova trascinata sopra prende il posto; una più vecchia o d'altri no.
        for (v, dev, passa) in [("1.1.0", 2, true), ("1.0.5", 2, false), ("9.0.0", 7, false)] {
            let f = fs.add(fs.apps, "p.hpk", Kind::Office(fai("org.drag.uno", "Trascinata", v, "", dev)), 0, 0);
            sync(&mut fs);
            assert_eq!(di(&fs, f).is_some(), passa, "{v}");
        }
        assert_eq!((elenco(&fs).len(), fs.exists(ok)), (1, false));
    }

    #[test]
    fn il_nome_del_file_dice_il_sistema_vero() {
        let mut fs = Fs::new();
        set_strato(Origin::Linux);
        let b = fai("org.nome.lin", "Lin", "1.0.0", "origin = \"linux\"", 2);
        let f = installa(&mut fs, &b, 1).unwrap();
        assert_eq!((sync(&mut fs).len(), fs.node(f).name.as_str(), fs.label(f)), (1, "Lin.hlw", "Lin"));
        // Un'app Linux travestita da nostra (o una nostra da Windows) non entra.
        for (n, b) in [("a.hpk", b.clone()), ("b.hwin", fai("org.nome.due", "Due", "1.0.0", "", 2))] {
            let f = fs.add(fs.apps, n, Kind::Office(b), 0, 0);
            assert!(sync(&mut fs).is_empty() && di(&fs, f).is_none(), "{n}");
        }
        // Un aggiornamento può cambiare sistema d'origine: cambia anche il nome del file.
        assert_eq!(installa(&mut fs, &fai("org.nome.lin", "Lin", "2.0.0", "", 2), 1), Ok(f));
        assert_eq!((sync(&mut fs).len(), fs.node(f).name.as_str(), di(&fs, f).is_some()), (1, "Lin.hpk", true));
    }

    #[test]
    fn chi_non_e_amministratore_passa_dall_installer() {
        let mut fs = Fs::new();
        fs.sola_lettura = true;
        let b = fai("org.solo.uno", "Solo", "1.0.0", "", 2);
        let giu = fs.add(fs.downloads, "solo.hpk", Kind::Office(b.clone()), 0, 0);
        assert!(fs.move_to(giu, fs.apps).is_err() && fs.copy_to(giu, fs.apps, 0).is_err());
        // Messo lì da un'altra strada (uno scaricamento): resta un file qualunque.
        let f = fs.add(fs.apps, "solo.hpk", Kind::Office(b.clone()), 0, 0);
        assert!(sync(&mut fs).is_empty() && di(&fs, f).is_none());
        // L'installer ha chiesto a un amministratore.
        let f = installa(&mut fs, &b, 1).unwrap();
        assert!(sync(&mut fs).len() == 1 && di(&fs, f).is_some());
        // Buttata da un amministratore, non la rimette chi non lo è.
        fs.sola_lettura = false;
        fs.trash_it(f).unwrap();
        sync(&mut fs);
        fs.sola_lettura = true;
        fs.restore(f);
        assert!(sync(&mut fs).is_empty() && elenco(&fs).is_empty());
    }

    /// Un disco finto: (id, nel Cestino) → byte.
    static DISCO: std::sync::Mutex<std::collections::BTreeMap<(String, bool), Vec<u8>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

    #[test]
    fn salvata_su_disco_non_occupa_memoria() {
        set_disco(
            |o| {
                let mut d = DISCO.lock().unwrap();
                match o {
                    Op::Scrivi(id, b) => drop(d.insert((id.into(), false), b.into())),
                    Op::Sposta(id, c) => {
                        let Some(b) = d.remove(&(id.into(), !c)) else { return false };
                        d.insert((id.into(), c), b);
                    }
                    Op::Togli(id, c) => drop(d.remove(&(id.into(), c))),
                    Op::Dati(_) => {}
                }
                true
            },
            |id, c| DISCO.lock().unwrap().get(&(id.into(), c)).cloned(),
        );
        let su = |c| DISCO.lock().unwrap().contains_key(&("org.disco.uno".into(), c));
        let (mut fs, b) = (Fs::new(), fai("org.disco.uno", "Su disco", "1.0.0", "", 2));
        let f = installa(&mut fs, &b, 1).unwrap();
        sync(&mut fs);
        assert!(su(false) && fs.node(f).kind == Kind::Office(Vec::new()) && fs.node(f).size == b.len() as u64);
        assert_eq!(byte(&fs, f).as_deref(), Some(&b[..]));
        // La copia fuori da Applicazioni è il pacchetto intero.
        let c = fs.copy_to(f, fs.docs, 2).unwrap();
        assert_eq!(fs.node(c).kind, Kind::Office(b.clone()));
        // Aggiornata, buttata, ripristinata, cancellata: il disco segue.
        let b2 = fai("org.disco.uno", "Su disco", "2.0.0", "", 2);
        installa(&mut fs, &b2, 3).unwrap();
        sync(&mut fs);
        assert_eq!(byte(&fs, f).as_deref(), Some(&b2[..]));
        fs.trash_it(f).unwrap();
        sync(&mut fs);
        assert!(!su(false) && su(true) && byte(&fs, f).as_deref() == Some(&b2[..]));
        fs.restore(f);
        sync(&mut fs);
        assert!(su(false) && !su(true));
        fs.trash_it(f).unwrap();
        fs.empty_trash();
        sync(&mut fs);
        assert!(!su(false) && !su(true));
    }

    #[test]
    fn aggiornare_e_ingannare() {
        let mut fs = Fs::new();
        let f = installa(&mut fs, &fai("org.agg.uno", "Agg", "1.0.0", "", 2), 1).unwrap();
        sync(&mut fs);
        assert!(installa(&mut fs, &fai("org.agg.uno", "Agg", "1.0.0", "", 2), 1).unwrap_err().contains("già installata"));
        assert!(installa(&mut fs, &fai("org.agg.uno", "Agg", "2.0.0", "", 3), 1).unwrap_err().contains("Un'altra app"));
        assert_eq!(installa(&mut fs, &fai("org.agg.uno", "Agg", "2.0.0", "", 2), 1), Ok(f), "stesso posto");
        sync(&mut fs);
        assert_eq!(installata(&fs, "org.agg.uno").unwrap().1.version, [2, 0, 0]);
        for n in ["impostazioni", "File", "Fi\u{200B}le"] {
            assert_eq!(verifica(&fai("org.agg.due", n, "1.0.0", "", 2)).unwrap_err(), "Usa il nome di un'app del sistema.", "{n:?}");
        }
        // Un'app di un altro sistema si installa solo dove può partire.
        let mac = fai("org.agg.mela", "Mela", "1.0.0", "origin = \"mac\"", 2);
        assert!(verifica(&mac).unwrap_err().contains("altri sistemi"));
        set_strato(Origin::Mac);
        assert_eq!(verifica(&mac).map(|a| a.origin), Ok(Origin::Mac));
    }

    #[test]
    fn protette_dal_cestino() {
        let mut fs = Fs::new();
        // Le app del sistema non si buttano né si spostano.
        let sys = fs.children(fs.apps)[0];
        assert!(fs.trash_it(sys).is_err() && fs.move_to(sys, fs.desktop).is_err() && fs.rename(sys, "x").is_err());
        let f = installa(&mut fs, &fai("org.prot.uno", "Protetta", "1.0.0", "", 2), 1).unwrap();
        sync(&mut fs);
        assert!(fs.move_to(f, fs.desktop).is_err() && fs.rename(f, "altro.hpk").is_err(), "un posto solo");
        // Chi non è amministratore non le toglie e non svuota quelle già nel Cestino.
        fs.sola_lettura = true;
        assert!(fs.trash_it(f).is_err());
        fs.sola_lettura = false;
        fs.trash_it(f).unwrap();
        sync(&mut fs);
        fs.sola_lettura = true;
        fs.empty_trash();
        assert!(fs.exists(f));
        // Dal disco all'avvio: torna com'era, senza riscrivere. Un file col nome di un'altra app no.
        let b = byte(&fs, f).unwrap().to_vec();
        let mut fs = Fs::new();
        assert!(carica(&mut fs, "org.prot.uno", &b, true) && carica(&mut fs, "org.prot.uno", &b, false) && !carica(&mut fs, "org.prot.due", &b, false));
        assert_eq!((fs.installate.len(), elenco(&fs).len(), sync(&mut fs).len()), (2, 1, 0));
    }
}
