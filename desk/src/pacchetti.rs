//! App installate (docs/package-format.md): ogni app è **un file solo**, il suo `.hpk` firmato in
//! `/Applications`. Metterlo lì è installare, portarlo nel Cestino è disinstallare, svuotare il
//! Cestino cancella anche dati e permessi. `sync` guarda la cartella e porta le differenze su
//! disco (`Op`); la firma si ricontrolla a ogni avvio dell'app (`apps::iso`). Un'app salvata non
//! occupa memoria: i suoi byte si rileggono dal disco quando servono (`byte`). Le app Linux, che possono
//! pesare centinaia di MB, si scrivono e si leggono solo a pezzi (`SuDisco`): le prepara questo computer
//! (`officina`) e le firma con una chiave sua.
use crate::fs::{Fs, Id, Kind};
use crate::paint::Bitmap;
use alloc::borrow::Cow;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{RefCell, UnsafeCell};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use haiku_cushion::files::Store;
use haiku_pkg::capo::{capo_len, Capo, START};
use haiku_pkg::{Error, Manifest, Origin, Package, TAIL};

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
    /// Programma che parte, e quelli che il Terminale trova per nome (percorsi, da `usr/bin`).
    pub entry: String,
    pub commands: Vec<String>,
    /// Le anteprime che sa fare: estensioni separate da spazi, comando (`Manifest::previews`).
    pub anteprime: Vec<(String, String)>,
    /// Le estensioni dei file che apre, separate da spazi (`opens`).
    pub apre: String,
    /// L'app è questo sito: chi parte lo apre, e basta.
    pub site: Option<String>,
    /// Si legge a pezzi (`SuDisco`): non sta mai tutta in memoria.
    pub a_pezzi: bool,
}

impl App {
    pub fn versione(&self) -> String {
        let [a, b, c] = self.version;
        alloc::format!("{a}.{b}.{c}")
    }

    /// Prime 16 cifre della chiave dello sviluppatore, a gruppi.
    pub fn impronta(&self) -> String {
        if self.a_pezzi {
            return crate::lang::say("questo computer, coi pacchetti di Ubuntu", "this computer, from Ubuntu packages").into();
        }
        if self.site.is_some() && self.dev == [0; 32] {
            return crate::lang::say("nessuna firma: è il collegamento a un sito", "unsigned: it is a link to a site").into();
        }
        if self.dev == [0; 32] {
            return crate::lang::say("nessuna firma: dentro c'è solo un gioco", "unsigned: it only holds a game").into();
        }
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
    /// Un'app a pezzi: da che byte (0: si comincia), i byte. Finché non arriva `Metti` non si vede.
    Pezzo(&'a str, u64, &'a [u8]),
    /// I pezzi ci sono tutti: diventa l'app, al posto di quella di prima. `Lascia`: non se ne fa niente.
    Metti(&'a str),
    Lascia(&'a str),
    /// I file di `Disco::vecchia` sono passati in `Disco::casa`: il pezzo di prima si toglie.
    Casa(&'a str),
}

struct Voce {
    app: App,
    /// Nome per `AppKind::name`: vive quanto il sistema (pochi byte per app).
    nome: &'static str,
    /// Aperta senza installarla.
    prova: bool,
}

/// Il disco delle app, dal kernel.
#[derive(Clone, Copy)]
pub struct Disco {
    pub fai: fn(Op) -> bool,
    /// Un tratto di un'app: id, sta nel Cestino, da che byte, quanti al massimo.
    pub leggi: fn(&str, bool, u64, usize) -> Option<Vec<u8>>,
    /// I file che un'app Linux, Windows o Mac tiene per sé (`linux::Run`), uno per uno.
    pub casa: fn(&str) -> Option<Rc<dyn Store>>,
    /// Fino a dicembre 2026 stavano tutti in un pezzo solo.
    pub vecchia: fn(&str) -> Option<Vec<u8>>,
    /// Seme della chiave con cui questo computer firma le app che prepara lui.
    pub seme: fn() -> Option<[u8; 32]>,
}

struct Stato {
    voci: Vec<Voce>,
    disco: Option<Disco>,
    radice: Option<[u8; 32]>,
}

/// Un valore di tutti con un lucchetto: nel kernel la scrivania ha un thread solo, le prove ne hanno tanti.
pub(crate) struct Chiuso<T>(AtomicBool, UnsafeCell<T>);
// SAFETY: al valore si arriva solo da `con`, col lucchetto.
unsafe impl<T: Send> Sync for Chiuso<T> {}
impl<T> Chiuso<T> {
    pub(crate) const fn new(t: T) -> Self {
        Chiuso(AtomicBool::new(false), UnsafeCell::new(t))
    }
    /// `f` non deve tornare qui: il lucchetto non è rientrante.
    pub(crate) fn con<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        while self.0.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        // SAFETY: accesso esclusivo grazie al lucchetto.
        let r = f(unsafe { &mut *self.1.get() });
        self.0.store(false, Ordering::Release);
        r
    }
}
static STATO: Chiuso<Stato> = Chiuso::new(Stato { voci: Vec::new(), disco: None, radice: None });

/// `f` non deve richiamare questo modulo.
fn con_stato<R>(f: impl FnOnce(&mut Stato) -> R) -> R {
    STATO.con(f)
}

/// Dal kernel: chi scrive le app su disco e chi le rilegge.
pub fn set_disco(d: Disco) {
    con_stato(|s| s.disco = Some(d));
}

fn il_disco() -> Option<Disco> {
    con_stato(|s| s.disco)
}

pub(crate) fn disco(o: Op) -> bool {
    il_disco().is_none_or(|d| (d.fai)(o))
}

/// I file che l'app `id` tiene per sé.
pub fn casa(id: &str) -> Option<Rc<dyn Store>> {
    il_disco().and_then(|d| (d.casa)(id))
}
pub(crate) fn casa_vecchia(id: &str) -> Option<Vec<u8>> {
    il_disco().and_then(|d| (d.vecchia)(id))
}

/// Un'app installata, sul disco, letta a pezzi: gli ultimi restano in memoria.
pub struct SuDisco {
    id: String,
    cestino: bool,
    len: u64,
    leggi: fn(&str, bool, u64, usize) -> Option<Vec<u8>>,
    pezzi: RefCell<Vec<(u64, Vec<u8>)>>,
}

/// Quanto è grande un pezzo, e quanti ne restano in memoria.
const PEZZO: usize = 65536;
const PEZZI: usize = 48;

impl SuDisco {
    pub fn new(id: &str, cestino: bool, len: u64) -> Option<SuDisco> {
        Some(SuDisco { id: id.into(), cestino, len, leggi: il_disco()?.leggi, pezzi: RefCell::default() })
    }
    /// Il capo com'è scritto, e com'è fatto. `None` se non è un'app da leggere a pezzi.
    fn capo(&self) -> Option<(Vec<u8>, Capo)> {
        let n = capo_len(&self.tratto(0, START)?)?.ok()?;
        let b = self.tratto(0, n)?;
        let c = Capo::parse(&b, self.len).ok()?;
        Some((b, c))
    }
    /// `n` byte da `at`, tutti o niente.
    pub fn tratto(&self, at: u64, n: usize) -> Option<Vec<u8>> {
        (self.leggi)(&self.id, self.cestino, at, n).filter(|b| b.len() == n)
    }
}

impl haiku_cushion::files::Source for SuDisco {
    fn read(&self, off: u64, buf: &mut [u8]) -> usize {
        let mut p = self.pezzi.borrow_mut();
        let mut n = 0;
        while n < buf.len() {
            let (k, o) = ((off + n as u64) / PEZZO as u64, (off + n as u64) as usize % PEZZO);
            let i = match p.iter().position(|x| x.0 == k) {
                Some(i) => i,
                None => {
                    let Some(b) = (self.leggi)(&self.id, self.cestino, k * PEZZO as u64, PEZZO) else { break };
                    p.truncate(PEZZI - 1);
                    p.push((k, b));
                    p.len() - 1
                }
            };
            // L'ultimo usato in testa: se ne va il più vecchio.
            p[..=i].rotate_right(1);
            let b = p[0].1.get(o..).filter(|b| !b.is_empty()).unwrap_or(&[]);
            let m = b.len().min(buf.len() - n);
            if m == 0 {
                break;
            }
            buf[n..n + m].copy_from_slice(&b[..m]);
            n += m;
        }
        n
    }
}

/// Coda di un'app preparata qui, dal suo capo.
pub fn coda(capo: &[u8]) -> Option<[u8; TAIL]> {
    let seme = (il_disco()?.seme)()?;
    Some(haiku_pkg::tail(capo, &seme, &haiku_pkg::sign_dev_key(&seme, &haiku_pkg::public_key(&seme))))
}

/// L'app installata `n`, da leggere a pezzi. La firma si controlla **ora**, a ogni avvio.
pub fn a_pezzi(fs: &Fs, n: u8) -> Result<(SuDisco, Capo), &'static str> {
    let (a, f) = app(n).zip(file_di(fs, n)).ok_or("L'app non c'è più.")?;
    let d = SuDisco::new(&a.id, false, fs.node(f).size).ok_or("L'app non c'è più.")?;
    let (b, c) = d.capo().ok_or("Il file non è un pacchetto HaikuOS valido.")?;
    let coda: [u8; TAIL] = d.tratto(d.len - TAIL as u64, TAIL).and_then(|t| t.try_into().ok()).ok_or("Il file non è un pacchetto HaikuOS valido.")?;
    let seme = il_disco().and_then(|d| (d.seme)()).ok_or(perche(Error::Chain))?;
    let m = c.verify(&b, &coda, &haiku_pkg::public_key(&seme)).map_err(perche)?;
    if m.id != a.id {
        return Err(perche(Error::Signature));
    }
    Ok((d, c))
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
    // Un gioco o un sito non hanno uno sviluppatore: la firma non c'entra.
    let dev = if m.entry.ends_with(".hgame") || m.entry == "sito" && m.site.is_some() { [0; 32] } else { *p.dev_key };
    App { files, size, icon, ..del_manifest(m, dev) }
}

fn del_manifest(m: &Manifest, dev: [u8; 32]) -> App {
    let commands = m.commands().map(String::from).collect();
    App { id: m.id.into(), name: m.name.into(), version: m.version, origin: m.origin, caps: m.caps.bits(), window: m.window, dev, files: 0, size: 0, icon: None, entry: m.entry.into(), commands, anteprime: m.previews().map(|(e, c)| (e.into(), c.into())).collect(), apre: m.opens.into(), site: m.site.map(Into::into), a_pezzi: false }
}

/// Com'è un'app dal suo capo; l'icona, se c'è, si legge con `leggi`.
pub fn app_del_capo(c: &Capo, leggi: impl Fn(u64, usize) -> Option<Vec<u8>>) -> Option<App> {
    let m = Manifest::parse(&c.manifest).ok()?;
    // Senza un disco non si installa, ma un `.exe` si apre lo stesso.
    let dev = il_disco().and_then(|d| (d.seme)()).map_or([0; 32], |s| haiku_pkg::public_key(&s));
    let icon = m.icon.and_then(|i| c.files.iter().find(|f| f.path == i && f.size <= 1 << 20)).and_then(|f| leggi(f.at, f.size as usize)).and_then(|b| icona(&b));
    Some(App { files: c.files.len(), size: c.files.iter().map(|f| f.size).sum(), icon, a_pezzi: true, ..del_manifest(&m, dev) })
}

/// Icona del pacchetto: PNG fino a 512 punti, tenuta a 256, o un disegno SVG.
pub(crate) fn icona(png: &[u8]) -> Option<Bitmap> {
    if !png.starts_with(b"\x89PNG") {
        const L: i32 = 256;
        let m = web::mem::Meter::new(crate::apps::web::libera(), (L * L) as usize);
        let mut px = web::svg::Svg::load(png, &web::layout::ApproxMeasure, m.limit)?.paint((L as f32, L as f32), (0, 0), L, L, &m)?;
        // Una `Bitmap` non ha i colori già moltiplicati per la trasparenza.
        px.iter_mut().for_each(|p| *p = [16, 8, 0].iter().fold(*p & 0xFF00_0000, |o, s| o | ((*p >> s & 255) * 255 / (*p >> 24).max(1)).min(255) << s));
        return px.iter().any(|p| *p != 0).then_some(Bitmap { w: L, h: L, px: px.into() });
    }
    let i = prisma::probe::probe(png).filter(|i| png.len() <= 1 << 20 && i.w == i.h && (16..=512).contains(&i.w))?;
    let img = prisma::image::decode(png).ok()?;
    let b = Bitmap { w: img.w as i32, h: img.h as i32, px: img.px.into() };
    Some(if i.w > 256 { b.downscale(256, 256) } else { b })
}

/// Legge e **verifica** un pacchetto: catena, firma, digest, architettura, nome.
pub fn verifica(b: &[u8]) -> Result<App, &'static str> {
    let (app, _) = apri(b)?;
    Ok(app)
}

/// Come `verifica`, col programma da avviare.
pub fn apri(b: &[u8]) -> Result<(App, &[u8]), &'static str> {
    if capo_len(b).is_some() {
        return Err("È stata preparata su un altro computer: qui si installa col suo nome.");
    }
    if b.len() > MAX {
        return Err(perche(Error::TooBig));
    }
    let p = Package::parse(b).map_err(perche)?;
    let m = match p.gioco().or_else(|| p.sito()) {
        Some(m) => m,
        None => p.verify(&root().ok_or("Questo sistema non ha ancora la chiave dei pacchetti.")?).map_err(perche)?,
    };
    if !m.has_arch(ARCH) {
        return Err("L'app non è fatta per questo computer.");
    }
    // Nessuno si spaccia per un'app del sistema (né con lettere maiuscole, né con segni invisibili).
    if del_sistema(m.name) || m.name.chars().any(|c| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')) {
        return Err("Usa il nome di un'app del sistema.");
    }
    gira(m.origin)?;
    let elf = match p.files().find(|f| f.path == m.entry) {
        Some(f) => f.data,
        None if m.entry == "sito" && m.site.is_some() => &[],
        None => return Err("Nel pacchetto manca il programma."),
    };
    Ok((app_di(&p, &m), elf))
}

/// È il nome di un'app del sistema?
fn del_sistema(nome: &str) -> bool {
    nomi_del_sistema().any(|a| a == crate::fs::lower(nome))
}
pub fn nomi_del_sistema() -> impl Iterator<Item = String> {
    crate::app::ALL_APPS.iter().map(|a| crate::fs::lower(a.name()))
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
    if let Some(b) = fs.dal_disco(f) {
        return b.ok().map(Cow::Owned);
    }
    match &fs.get(f)?.kind {
        Kind::Office(b) if b.is_empty() => {
            let a = fs.installate.iter().find(|a| a.file == f)?;
            let app = app(a.n).filter(|a| !a.a_pezzi)?;
            il_disco().and_then(|d| (d.leggi)(&app.id, a.cestino, 0, MAX + 1)).map(Cow::Owned)
        }
        Kind::Office(b) => Some(Cow::Borrowed(b)),
        Kind::Audio { dati, .. } if !dati.is_empty() => Some(Cow::Borrowed(dati)),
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

/// Le app installate che aprono i file `.est`.
pub fn che_aprono(fs: &Fs, est: &str) -> Vec<u8> {
    let apre = |n: u8| con_stato(|s| s.voci.get(n as usize).is_some_and(|v| v.app.apre.split(' ').any(|e| e == est)));
    if est.is_empty() { Vec::new() } else { elenco(fs).into_iter().filter(|&n| apre(n)).collect() }
}

/// L'app installata con questa `chiave`.
pub fn con_chiave(fs: &Fs, id: &str) -> Option<u8> {
    elenco(fs).into_iter().find(|&n| chiave(n) == id)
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

/// Nome dell'app installata con questo id.
pub fn nome_di(id: &str) -> Option<&'static str> {
    con_stato(|s| s.voci.iter().find(|v| v.app.id == id && !v.prova).map(|v| v.nome))
}

/// Chiave dei permessi dell'app `n`.
pub fn chiave(n: u8) -> String {
    con_stato(|s| s.voci.get(n as usize).map_or(String::new(), |v| if v.prova { alloc::format!("{} (prova)", v.app.id) } else { v.app.id.clone() }))
}

/// L'app `id` già installata (non nel Cestino).
pub fn installata(fs: &Fs, id: &str) -> Option<(Id, App)> {
    fs.installate.iter().filter(|a| !a.cestino).find_map(|a| app(a.n).filter(|p| p.id == id).map(|p| (a.file, p)))
}

/// Come si chiama nel Terminale il programma `p` di un'app: senza cartelle, e senza `.exe`.
pub fn nome_comando(p: &str) -> &str {
    let n = p.rsplit('/').next().unwrap_or(p);
    n.strip_suffix(".exe").unwrap_or(n)
}

/// L'app installata che porta il comando `c`, e dove sta il programma dentro di lei. Vince chi si chiama
/// come il comando.
pub fn comando(fs: &Fs, c: &str) -> Option<(u8, String)> {
    let v = elenco(fs).into_iter().filter_map(|n| Some((n, app(n)?))).filter(|(_, a)| a.a_pezzi);
    let c = nome_comando(c);
    v.filter_map(|(n, a)| a.commands.iter().find(|x| nome_comando(x) == c).map(|x| (n, if x.contains('/') { x.clone() } else { alloc::format!("usr/bin/{x}") }, nome_comando(&a.entry) == c)))
        .max_by_key(|x| x.2)
        .map(|x| (x.0, x.1))
}

/// Un'app preparata qui può entrare in Applicazioni? Al posto di sé stessa sempre, anche uguale.
pub fn puo_entrare(fs: &Fs, a: &App) -> Result<(), &'static str> {
    if del_sistema(&a.name) {
        return Err("Usa il nome di un'app del sistema.");
    }
    match installata(fs, &a.id) {
        Some((_, old)) if !old.a_pezzi || old.dev != a.dev => Err("Un'altra app con lo stesso nome è già installata."),
        _ => Ok(()),
    }
}

/// Un'app preparata qui e già scritta tutta sul disco (`Op::Metti`) entra in Applicazioni, al posto di
/// quella con lo stesso id se c'era. `len`: byte del suo file.
pub fn metti(fs: &mut Fs, a: App, len: u64, now: u32) -> Option<u8> {
    let vecchia = installata(fs, &a.id).map(|x| x.0);
    let file = match vecchia {
        Some(f) => {
            fs.installate.retain(|x| x.file != f);
            let n = fs.node_mut(f);
            (n.kind, n.size, n.mtime) = (Kind::Office(Vec::new()), len, now);
            f
        }
        None => {
            let name = fs.free_name(fs.apps, &nome_file(&a));
            fs.add(fs.apps, &name, Kind::Office(Vec::new()), len, now)
        }
    };
    let n = registra(a, false)?;
    fs.installate.push(Installata { n, file, cestino: false });
    fs.messe.push(n);
    Some(n)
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

/// Un'app trovata su disco all'avvio, col nome `id` e lunga `len`: ne tiene solo la descrizione. Falso
/// se non è un pacchetto o se è di un'altra app.
pub fn carica(fs: &mut Fs, id: &str, len: u64, cestino: bool) -> bool {
    let Some(a) = rileggi(id, len, cestino).filter(|a| a.id == id) else { return false };
    let dir = if cestino { fs.trash } else { fs.apps };
    let name = fs.free_name(dir, &nome_file(&a));
    let Some(n) = registra(a, false) else { return false };
    let file = fs.add(dir, &name, Kind::Office(Vec::new()), len, 0);
    if cestino {
        fs.node_mut(file).from = Some(fs.apps);
    }
    fs.installate.push(Installata { n, file, cestino });
    true
}

/// La descrizione di un'app dal suo file sul disco.
pub(crate) fn rileggi(id: &str, len: u64, cestino: bool) -> Option<App> {
    let d = SuDisco::new(id, cestino, len)?;
    match d.capo() {
        Some((_, c)) => app_del_capo(&c, |at, n| d.tratto(at, n)),
        None => (len <= MAX as u64).then(|| d.tratto(0, len as usize)).flatten().and_then(|b| descrivi(&b)),
    }
}

/// Confronta Applicazioni e Cestino con quel che c'era e porta le differenze su disco. Un pacchetto
/// messo in Applicazioni a mano (trascinato) passa la stessa verifica dell'installer: se non va
/// bene resta un file qualunque e aprirlo dice perché.
pub fn sync(fs: &mut Fs) -> Vec<Cambio> {
    let mut out: Vec<Cambio> = core::mem::take(&mut fs.messe).into_iter().map(Cambio::Messa).collect();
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
        if let Some(d) = (!c).then(|| rileggi(&id, fs.node(f).size, false)).flatten() {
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
        } else if il_disco().is_some() {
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

    pub fn disco_finto() {
        set_disco(Disco {
            fai: |o| {
                let mut d = DISCO.lock().unwrap();
                match o {
                    Op::Pezzo(id, at, b) => {
                        let v = d.entry((alloc::format!(".{id}"), false)).or_default();
                        v.truncate(at as usize);
                        assert_eq!(v.len(), at as usize, "i pezzi arrivano in fila");
                        v.extend(b);
                    }
                    Op::Metti(id) => {
                        let Some(b) = d.remove(&(alloc::format!(".{id}"), false)) else { return false };
                        d.insert((id.into(), false), b);
                    }
                    Op::Lascia(id) => drop(d.remove(&(alloc::format!(".{id}"), false))),
                    Op::Scrivi(id, b) => drop(d.insert((id.into(), false), b.into())),
                    Op::Sposta(id, c) => {
                        let Some(b) = d.remove(&(id.into(), !c)) else { return false };
                        d.insert((id.into(), c), b);
                    }
                    Op::Togli(id, c) => drop(d.remove(&(id.into(), c))),
                    Op::Casa(_) | Op::Dati(_) => {}
                }
                true
            },
            leggi: |id, c, at, n| DISCO.lock().unwrap().get(&(id.into(), c)).map(|b| b.iter().skip(at as usize).take(n).copied().collect()),
            casa: |_| None,
            vecchia: |_| None,
            seme: || Some([9; 32]),
        });
    }

    #[test]
    fn salvata_su_disco_non_occupa_memoria() {
        disco_finto();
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

    /// Un'app Linux come la fa l'officina, senza la coda.
    pub fn linux(nome: &str, entry: &[u8], file: &[(&str, &[u8], u32)]) -> Vec<u8> {
        use haiku_pkg::capo::Voce;
        let all: Vec<_> = core::iter::once(("usr/bin/prog", entry, haiku_pkg::EXEC)).chain(file.iter().copied()).collect();
        let mut v: Vec<Voce> = all.iter().map(|f| Voce { path: f.0.into(), at: 0, size: f.1.len() as u64, sha256: [0; 32], flags: f.2 }).collect();
        let m = alloc::format!("id = \"linux.{nome}\"\nname = \"{nome}\"\nversion = \"1.0.0\"\narch = \"x86_64\"\nentry = \"usr/bin/prog\"\norigin = \"linux\"\ncommands = \"prog, sbin/altro\"\n");
        let (mut o, fine) = Capo::build(&m, &mut v).unwrap();
        for (v, f) in v.iter().zip(&all) {
            o.resize(v.at as usize, 0);
            o.extend(f.1);
        }
        assert_eq!(o.len() as u64, fine);
        o
    }

    #[test]
    fn preparata_qui_e_letta_a_pezzi() {
        use crate::officina::Banco;
        use haiku_cushion::files::Source;
        disco_finto();
        let mut fs = Fs::new();
        let grande: Vec<u8> = (0..300_000u32).map(|i| (i / 7) as u8).collect();
        let b = linux("finta", b"\x7fELF programma", &[("usr/lib/libgrande.so", &grande, haiku_pkg::EXEC), ("usr/lib/libg.so", b"libgrande.so", haiku_pkg::LINK)]);
        let prepara = |fs: &mut Fs, b: &[u8], quanto: usize| -> Result<u8, String> {
            let mut o = Banco::default();
            o.dice("#finta\t1.0-2\t3\t1000\tgithub.com/chi/finta\tRust\tuna prova\n@40 Scar".as_bytes());
            o.dice(b"ico\n");
            assert_eq!((o.scheda.as_ref().map(|s| (s.pezzi, s.da.as_str(), s.fare.as_str(), s.cosa.as_str())), o.percento, o.testo.as_str()), (Some((3, "github.com/chi/finta", "Rust", "una prova")), 40, "Scarico"));
            for c in b[..quanto].chunks(7001) {
                o.riceve(fs, c)?;
            }
            o.finisce(fs, 5)
        };
        // Interrotta, o con byte di troppo: non resta niente.
        assert!(prepara(&mut fs, &b, b.len() - 1).is_err());
        assert!(prepara(&mut fs, &[&b[..], b"x"].concat(), b.len() + 1).is_err());
        assert!(!DISCO.lock().unwrap().keys().any(|k| k.0.contains("linux.finta")));
        let n = prepara(&mut fs, &b, b.len()).unwrap();
        assert_eq!((sync(&mut fs), fs.node(file_di(&fs, n).unwrap()).name.clone()), (alloc::vec![Cambio::Messa(n)], "finta.hlw".into()));
        assert_eq!((comando(&fs, "prog"), comando(&fs, "altro"), comando(&fs, "boh")), (Some((n, "usr/bin/prog".into())), Some((n, "sbin/altro".into())), None));
        // A pezzi si leggono gli stessi byte, anche a cavallo.
        let (d, c) = a_pezzi(&fs, n).unwrap();
        let v = c.files.iter().find(|f| f.path.ends_with("libgrande.so")).unwrap();
        let mut x = alloc::vec![0; 200_000];
        assert_eq!((d.read(v.at + 65_000, &mut x), v.at % 65536), (200_000, 0));
        assert_eq!(x, grande[65_000..265_000]);
        // La copia fuori da Applicazioni non si fa; rifarla la sostituisce; un byte cambiato nel capo la ferma.
        let f = file_di(&fs, n).unwrap();
        assert!(fs.copy_to(f, fs.docs, 1).is_err());
        assert_eq!((prepara(&mut fs, &b, b.len()), sync(&mut fs).len(), elenco(&fs).len()), (Ok(n), 1, 1));
        fs.trash_it(f).unwrap();
        assert_eq!(sync(&mut fs), [Cambio::Tolta(n)]);
        fs.restore(f);
        assert_eq!(sync(&mut fs), [Cambio::Messa(n)]);
        DISCO.lock().unwrap().get_mut(&("linux.finta".into(), false)).unwrap()[60] ^= 1;
        assert!(a_pezzi(&fs, n).is_err());
        // Il nome di un'app del sistema no.
        assert!(prepara(&mut fs, &linux("file", b"x", &[]), 100).is_err());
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
        disco_finto();
        let b = byte(&fs, f).map_or_else(|| fai("org.prot.uno", "Protetta", "1.0.0", "", 2), |b| b.to_vec());
        for (id, c) in [("org.prot.uno", true), ("org.prot.uno", false), ("org.prot.due", false)] {
            DISCO.lock().unwrap().insert((id.into(), c), b.clone());
        }
        let (mut fs, n) = (Fs::new(), b.len() as u64);
        assert!(carica(&mut fs, "org.prot.uno", n, true) && carica(&mut fs, "org.prot.uno", n, false) && !carica(&mut fs, "org.prot.due", n, false));
        assert_eq!((fs.installate.len(), elenco(&fs).len(), sync(&mut fs).len()), (2, 1, 0));
    }
}
