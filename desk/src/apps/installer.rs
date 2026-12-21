//! Installa: il wizard dei pacchetti `.hpk` (docs/package-format.md §5).
//! Verifica → Permessi → Dove → Fatto. Il lavoro vero (firma, rollback) è in `haiku-pkg`;
//! qui solo le schermate e l'adattatore `Store` sull'albero dei file della scrivania.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::Mods;
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;
use haiku_caps::Caps;
use haiku_pkg::install::{install, DiskError, InstallError, Store};
use haiku_pkg::{Package, Error};

static mut ROOT_OVERRIDE: Option<[u8; 32]> = None;

/// Chiave radice dei pacchetti: quella fissata a compilazione, o una di prova (anteprime, prove).
pub fn root() -> Option<[u8; 32]> {
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { *addr_of_mut!(ROOT_OVERRIDE) }.or_else(haiku_pkg::root_key)
}

/// Solo per anteprime e prove: mai nel kernel di rilascio.
pub fn set_test_root(k: [u8; 32]) {
    unsafe { *addr_of_mut!(ROOT_OVERRIDE) = Some(k) }
}

const ARCH: &str = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };

/// L'albero dei file della scrivania visto come disco. I file sono byte (`Kind::Office`).
pub struct FsStore<'a> {
    pub fs: &'a mut Fs,
    pub now: u32,
}

impl FsStore<'_> {
    fn id(&self, p: &str) -> Option<Id> {
        self.fs.resolve(crate::fs::ROOT, p)
    }
    fn split(p: &str) -> (&str, &str) {
        p.rsplit_once('/').map_or(("/", p), |(a, b)| (if a.is_empty() { "/" } else { a }, b))
    }
}

impl Store for FsStore<'_> {
    fn read(&self, p: &str) -> Option<Vec<u8>> {
        match &self.fs.node(self.id(p)?).kind {
            Kind::Office(b) => Some(b.clone()),
            _ => None,
        }
    }
    fn exists(&self, p: &str) -> bool {
        self.id(p).is_some()
    }
    fn mkdir(&mut self, p: &str) -> Result<(), DiskError> {
        let (dir, name) = Self::split(p);
        let d = self.id(dir).ok_or(DiskError)?;
        if self.fs.lookup(d, name).is_some() {
            return Err(DiskError);
        }
        self.fs.add(d, name, Kind::Folder, 0, self.now);
        Ok(())
    }
    fn write(&mut self, p: &str, data: &[u8]) -> Result<(), DiskError> {
        let (dir, name) = Self::split(p);
        let d = self.id(dir).ok_or(DiskError)?;
        if let Some(o) = self.fs.lookup(d, name) {
            self.fs.remove(o);
        }
        self.fs.add(d, name, Kind::Office(data.into()), data.len() as u64, self.now);
        Ok(())
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), DiskError> {
        let (src, (dir, name)) = (self.id(from).ok_or(DiskError)?, Self::split(to));
        let d = self.id(dir).ok_or(DiskError)?;
        if self.id(to).is_some() || self.fs.node(src).parent != d {
            return Err(DiskError);
        }
        self.fs.node_mut(src).name = name.into();
        Ok(())
    }
    fn remove_all(&mut self, p: &str) -> Result<(), DiskError> {
        let id = self.id(p).ok_or(DiskError)?;
        self.fs.remove(id);
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Check,
    Perms,
    Where,
    Done,
    Failed,
}

pub struct Installer {
    bytes: Vec<u8>,
    pub step: Step,
    name: String,
    id: String,
    version: String,
    /// Impronta dello sviluppatore, a gruppi di 4 cifre.
    dev: String,
    dev_key: [u8; 32],
    ver: [u16; 3],
    files: usize,
    size: u64,
    /// I primi file del pacchetto (percorso, byte), per «Mostra i file».
    list: Vec<(String, u64)>,
    pub show_files: bool,
    /// Versione già installata (aggiornamento) e app già installate dallo stesso sviluppatore.
    prev: Option<String>,
    known: usize,
    /// Permessi chiesti oltre a schermo e tastiera, e quelli che l'utente accende.
    asks: u32,
    pub allow: u32,
    pub for_all: bool,
    pub msg: &'static str,
    /// Quando è comparsa la schermata: i pulsanti si armano dopo `ARM_MS` (niente clic per sbaglio).
    shown: Option<u32>,
    armed: bool,
    /// Password giusta (`go("sblocca")`): `tick` installa.
    confirmed: bool,
    hits: super::mini::Hits,
}

/// Pausa prima che Continua/Installa rispondano, come i dialoghi di sicurezza dei browser.
pub const ARM_MS: u32 = 700;

/// Permessi che meritano un avviso: rete, scrittura, fotocamera, background, altre app.
const DELICATI: u32 = Caps::NET.bits() | Caps::FS_WRITE.bits() | Caps::CAMERA.bits() | Caps::BACKGROUND.bits() | Caps::SPAWN.bits();

fn why(e: Error) -> &'static str {
    match e {
        Error::Chain => "Lo sviluppatore non è autorizzato da HaikuOS.",
        Error::Signature | Error::Digest => "Il pacchetto è stato modificato dopo la firma.",
        Error::Manifest => "La descrizione dell'app non è valida.",
        Error::UnsafePath => "Il pacchetto prova a scrivere fuori dalla sua cartella.",
        _ => "Il file non è un pacchetto HaikuOS valido.",
    }
}

fn why_install(e: InstallError) -> &'static str {
    match e {
        InstallError::Package(e) => why(e),
        InstallError::Arch => "L'app non è fatta per questo computer.",
        InstallError::NotNewer => "Questa versione, o una più nuova, è già installata.",
        InstallError::OtherDeveloper => "Un'altra app con lo stesso nome è già installata.",
        InstallError::Disk => "Il disco non ha accettato i file: non è cambiato niente.",
    }
}

fn sym_of(bit: u32) -> Sym {
    match Caps::from_bits(bit) {
        Caps::AUDIO => Sym::Volume,
        Caps::FS_READ => Sym::Folder,
        Caps::FS_WRITE => Sym::Edit,
        Caps::NET => Sym::Wifi,
        Caps::SPAWN => Sym::Window,
        Caps::BACKGROUND => Sym::Moon,
        Caps::CAMERA => Sym::Camera,
        _ => Sym::Info,
    }
}

impl Installer {
    pub fn new(fs: &Fs, file: Option<Id>) -> Installer {
        let bytes = file.and_then(|f| match &fs.node(f).kind {
            Kind::Office(b) => Some(b.clone()),
            _ => None,
        });
        let mut s = Self::from_bytes(bytes.unwrap_or_default());
        if s.step == Step::Check {
            s.inspect(fs);
        }
        s
    }

    /// Guarda le app già installate (per me e per tutti): stesso sviluppatore? stessa app?
    /// Un aggiornamento vecchio o di un altro sviluppatore si ferma qui, prima di chiedere altro.
    pub fn inspect(&mut self, fs: &Fs) {
        use haiku_pkg::install::{DEV_FILE, MANIFEST_FILE};
        let bytes = |d: Id, n: &str| match fs.lookup(d, n).map(|f| &fs.node(f).kind) {
            Some(Kind::Office(b)) => Some(b.clone()),
            _ => None,
        };
        for all in [false, true] {
            let Some(base) = fs.resolve(crate::fs::ROOT, &Self::base(fs, all)) else { continue };
            for app in fs.children(base) {
                let mine = bytes(app, DEV_FILE).as_deref() == Some(&self.dev_key[..]);
                self.known += mine as usize;
                if fs.node(app).name != self.id {
                    continue;
                }
                if !mine {
                    (self.step, self.msg) = (Step::Failed, why_install(InstallError::OtherDeveloper));
                    return;
                }
                let old = bytes(app, MANIFEST_FILE).and_then(|b| {
                    let t = core::str::from_utf8(&b).ok()?;
                    haiku_pkg::Manifest::parse(t).ok().map(|m| m.version)
                });
                if let Some(v) = old {
                    if v >= self.ver {
                        (self.step, self.msg) = (Step::Failed, why_install(InstallError::NotNewer));
                        return;
                    }
                    self.prev = Some(format!("{}.{}.{}", v[0], v[1], v[2]));
                    self.for_all = all;
                    // Aggiornamento: i permessi già concessi restano accesi.
                    self.allow = crate::perms::get(&self.id).1 & self.asks;
                }
            }
        }
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Installer {
        let mut s = Installer {
            bytes, step: Step::Check, name: String::new(), id: String::new(), version: String::new(), dev: String::new(),
            dev_key: [0; 32], ver: [0; 3], list: Vec::new(), show_files: false, prev: None, known: 0,
            files: 0, size: 0, asks: 0, allow: 0, for_all: false, msg: "", shown: None, armed: false, confirmed: false, hits: Default::default(),
        };
        let r = root().ok_or("Questo sistema non ha ancora la chiave dei pacchetti.").and_then(|k| {
            let p = Package::parse(&s.bytes).map_err(why)?;
            let m = p.verify(&k).map_err(why)?;
            if !m.has_arch(ARCH) {
                return Err(why_install(InstallError::Arch));
            }
            let d = p.dev_key;
            let dev = (0..4).map(|i| format!("{:02x}{:02x}", d[2 * i], d[2 * i + 1])).collect::<Vec<_>>().join(" ");
            let [a, b, c] = m.version;
            let (n, z) = p.files().fold((0, 0u64), |(n, z), f| (n + 1, z + f.data.len() as u64));
            let list = p.files().take(8).map(|f| (String::from(f.path), f.data.len() as u64)).collect();
            Ok((dev, String::from(m.name), String::from(m.id), format!("{a}.{b}.{c}"), m.caps.bits(), n, z, (*d, m.version, list)))
        });
        match r {
            Ok((dev, name, id, version, caps, n, z, (key, ver, list))) => {
                (s.dev, s.name, s.id, s.version, s.files, s.size) = (dev, name, id, version, n, z);
                (s.dev_key, s.ver, s.list) = (key, ver, list);
                s.asks = caps & !Caps::FREE.bits();
            }
            Err(m) => (s.step, s.msg) = (Step::Failed, m),
        }
        s
    }

    fn base(fs: &Fs, for_all: bool) -> String {
        if for_all { "/Applications".into() } else { format!("{}/Applications", fs.path(fs.home)) }
    }

    /// Installa davvero (il pacchetto si verifica di nuovo qui); poi salva i permessi scelti.
    pub fn run(&mut self, fs: &mut Fs, now: u32) {
        let base = Self::base(fs, self.for_all);
        let r = root().ok_or(InstallError::Package(Error::Chain)).and_then(|k| install(&mut FsStore { fs, now }, &self.bytes, &k, &base, ARCH).map(|_| ()));
        match r {
            Ok(()) => {
                if self.asks != 0 {
                    crate::perms::set(&self.id, self.asks & self.allow, true);
                    crate::perms::set(&self.id, self.asks & !self.allow, false);
                }
                self.go_to(Step::Done);
            }
            Err(e) => (self.step, self.msg) = (Step::Failed, why_install(e)),
        }
    }

    fn go_to(&mut self, st: Step) {
        (self.step, self.shown, self.armed) = (st, None, false);
    }

    fn press(&mut self, cx: &mut Ctx, id: u16) {
        // Avanti e Installa solo a pulsanti armati.
        if id == 1 && !self.armed {
            return;
        }
        match (self.step, id) {
            (_, 0) => cx.reqs.push(Req::CloseMe),
            (Step::Check, 1) => self.go_to(if self.asks != 0 { Step::Perms } else { Step::Where }),
            (Step::Perms, 1) => self.go_to(Step::Where),
            (Step::Perms, 2) => self.go_to(Step::Check),
            (Step::Where, 2) => self.go_to(if self.asks != 0 { Step::Perms } else { Step::Check }),
            // Prima la password della persona (se ne ha una): il sistema risponde con `go("sblocca")`.
            (Step::Where, 1) if cx.has_password => cx.reqs.push(Req::Unlock(AppKind::Installer)),
            (Step::Where, 1) => self.run(cx.fs, cx.now_min),
            (Step::Check, 4) => self.show_files = !self.show_files,
            (Step::Perms, b @ 100..=131) => self.allow ^= 1 << (b - 100),
            (Step::Where, 10) => self.for_all = false,
            (Step::Where, 11) if cx.user.1 => self.for_all = true,
            (Step::Done, 3) => {
                let base = Self::base(cx.fs, self.for_all);
                if let Some(d) = cx.fs.resolve(crate::fs::ROOT, &format!("{base}/{}", self.id)) {
                    cx.reqs.push(Req::Open(d));
                }
            }
            _ => {}
        }
    }

    /// Riquadro con righe: simbolo, titolo, sottotitolo. Ritorna la y sotto.
    fn card(p: &mut Painter, cx: &mut Ctx, r: Rect, rows: &[(Sym, Color, &str, &str)]) -> i32 {
        let th = cx.th;
        let rh = th.fs * 2 + 22;
        let box_ = Rect::new(r.x, r.y, r.w, rh * rows.len() as i32);
        p.rrect(box_, 10, th.field);
        for (i, (sy, c, a, b)) in rows.iter().enumerate() {
            let y = r.y + rh * i as i32;
            if i > 0 {
                p.fill(Rect::new(r.x + 48, y, r.w - 60, 1), th.sep);
            }
            let k = 26;
            let ic = Rect::new(r.x + 12, y + (rh - k) / 2, k, k);
            p.circle(ic.cx(), ic.cy(), k / 2, fade(*c, 40));
            draw_sym(p, cx.icons, *sy, ic.centered(15, 15), *c);
            p.text_fit(r.x + 50, y + 9, th.fs, a, th.text, r.w - 62, Weight::Medium);
            p.text_fit(r.x + 50, y + 13 + th.fs, th.fs_small, b, th.text2, r.w - 62, Weight::Regular);
        }
        box_.b()
    }
}

impl App for Installer {
    fn kind(&self) -> AppKind {
        AppKind::Installer
    }
    fn title(&self, _fs: &Fs) -> String {
        String::new()
    }
    fn size(&self) -> (i32, i32) {
        (480, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (320, 420)
    }
    fn go(&mut self, to: &str) {
        self.confirmed = to == "sblocca" && self.step == Step::Where;
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if core::mem::take(&mut self.confirmed) {
            self.run(cx.fs, cx.now_min);
            return true;
        }
        let t0 = *self.shown.get_or_insert(cx.now_ms);
        let arm = cx.now_ms.wrapping_sub(t0) >= ARM_MS;
        let changed = arm != self.armed;
        self.armed = arm;
        changed || !arm
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        let tr = crate::lang::tr;
        self.hits.clear();
        let pad = 22;
        let inner = Rect::new(r.x + pad, r.y, r.w - 2 * pad, r.h);
        // Intestazione: tessera del pacchetto su un fondo caldo, nome grande, versione e peso.
        let k = 60;
        let ir = Rect::new(inner.x, r.y + 18, k, k);
        // Tessera del pacchetto: scatola in accento con la freccia che entra.
        p.shadow(ir, 14, 10, 3, rgba(0, 50));
        p.rrect_grad(ir, 14, mix(th.accent, rgb(0xFFFFFF), 60), th.accent);
        draw_sym(p, cx.icons, Sym::Download, ir.centered(30, 30), rgb(0xFFFFFF));
        let tx = ir.r() + 16;
        let tw = inner.r() - tx;
        let (title, sub) = match self.step {
            Step::Failed if self.name.is_empty() => (String::from(tr("Pacchetto non valido")), String::from(tr("Non è stato installato niente."))),
            Step::Failed => (self.name.clone(), format!("{} {}", tr("Versione"), self.version)),
            _ => (self.name.clone(), format!("{} {} · {} · {} file", tr("Versione"), self.version, crate::fs::human_size(self.size), self.files)),
        };
        p.title_fit(tx, ir.y + 6, th.fs_title * 5 / 4, &title, th.text, tw);
        p.text_fit(tx, ir.y + 14 + th.fs_title * 3 / 2, th.fs_small, &sub, th.text2, tw, Weight::Regular);
        let mut y = ir.b() + 18;
        // Passi: tre tacche con il nome, quella corrente in accento.
        if matches!(self.step, Step::Check | Step::Perms | Step::Where) {
            let names = ["Verifica", "Permessi", "Dove"];
            let cur = match self.step { Step::Check => 0, Step::Perms => 1, _ => 2 };
            let w = (inner.w - 16) / 3;
            for (i, n) in names.iter().enumerate() {
                let x = inner.x + i as i32 * (w + 8);
                let c = if i <= cur { th.accent } else { th.sep };
                p.rrect(Rect::new(x, y, w, 4), 2, c);
                p.text_fit(x, y + 9, th.fs_small, tr(n), if i == cur { th.text } else { th.text3 }, w, if i == cur { Weight::Medium } else { Weight::Regular });
            }
            y += th.fs_small + 24;
        }
        let body = Rect::new(inner.x, y, inner.w, 0);
        let ok = th.green;
        match self.step {
            Step::Check => {
                if self.show_files {
                    let rh = th.fs + 10;
                    let n = self.list.len() as i32;
                    p.rrect(Rect::new(body.x, y, body.w, rh * n + 12), 10, th.field);
                    for (i, (f, z)) in self.list.iter().enumerate() {
                        let ry = y + 6 + rh * i as i32 + 3;
                        let zs = crate::fs::human_size(*z);
                        let zw = p.text_w(th.fs_small, &zs);
                        p.text_fit(body.x + 14, ry, th.fs_small, f, th.text, body.w - zw - 40, Weight::Regular);
                        p.text(body.r() - 14 - zw, ry, th.fs_small, &zs, th.text2);
                    }
                    y += rh * n + 12;
                } else {
                    let dev = format!("{} {}", tr("Impronta"), self.dev);
                    let known = format!("{} {}", tr("Hai già sue app:"), self.known);
                    let upd = format!("{} {} → {}", tr("Da"), self.prev.as_deref().unwrap_or(""), self.version);
                    let mut rows = Vec::new();
                    if self.prev.is_some() {
                        rows.push((Sym::Rotate, th.accent, tr("Aggiornamento"), upd.as_str()));
                    }
                    rows.push((Sym::Shield, ok, tr("Firmato e autorizzato da HaikuOS"), dev.as_str()));
                    rows.push(if self.prev.is_some() {
                        (Sym::User, ok, tr("Stesso sviluppatore di prima"), tr("Lo stesso della versione installata"))
                    } else if self.known > 0 {
                        (Sym::User, ok, tr("Sviluppatore già conosciuto"), known.as_str())
                    } else {
                        (Sym::User, th.seal, tr("Sviluppatore nuovo per te"), tr("Installa solo se ti fidi di chi te l'ha dato"))
                    });
                    rows.push((Sym::Check, ok, tr("Integro"), tr("Ogni file corrisponde alla firma")));
                    rows.push((Sym::Lock, ok, tr("Nessuno script, nella sua sandbox"), tr("Non può cambiare il sistema")));
                    y = Self::card(p, cx, body, &rows);
                }
                let more = self.files.saturating_sub(self.list.len());
                let l = if self.show_files { String::from(tr("Nascondi i file")) } else if more > 0 { format!("{} ({})", tr("Mostra i file"), self.files) } else { String::from(tr("Mostra i file")) };
                let lw = p.text_w(th.fs_small, &l);
                p.text_ex(body.x, y + 8, th.fs_small, &l, th.accent, crate::text::Face::Ui, Weight::Medium);
                self.hits.area(Rect::new(body.x, y + 4, lw, th.fs_small + 8), 4);
            }
            Step::Perms => {
                p.text_m(body.x, y, th.fs, tr("L'app chiede di:"), th.text);
                y += th.fs + 12;
                let rh = th.fs + 22;
                let n = self.asks.count_ones() as i32;
                p.rrect(Rect::new(body.x, y, body.w, rh * n), 10, th.field);
                for (i, b) in (0..32u16).filter(|b| self.asks >> b & 1 != 0).enumerate() {
                    let row = Rect::new(body.x, y + rh * i as i32, body.w, rh);
                    if i > 0 {
                        p.fill(Rect::new(row.x + 44, row.y, row.w - 56, 1), th.sep);
                    }
                    let c = if 1 << b & DELICATI != 0 { th.seal } else { th.accent };
                    draw_sym(p, cx.icons, sym_of(1 << b), Rect::new(row.x + 14, row.cy() - 9, 18, 18), c);
                    let name = crate::perms::names(1 << b).first().copied().unwrap_or("");
                    p.text_fit(row.x + 44, row.y + (rh - th.fs * 5 / 4) / 2, th.fs, name, th.text, row.w - 100, Weight::Regular);
                    ui::toggle(p, Rect::new(row.r() - 46, row.y, 34, row.h), self.allow >> b & 1 != 0, th);
                    self.hits.area(row, 100 + b);
                }
                y += rh * n + 12;
                if self.asks & DELICATI != 0 {
                    let w = Rect::new(body.x, y, body.w, th.fs_small * 2 + 16);
                    p.rrect(w, 8, fade(th.seal, 30));
                    draw_sym(p, cx.icons, Sym::Info, Rect::new(w.x + 10, w.y + 8, 14, 14), th.seal);
                    p.text_fit(w.x + 32, w.y + 7, th.fs_small, tr("Accendi solo ciò che ti serve: tutto parte spento."), th.text, w.w - 42, Weight::Medium);
                    p.text_fit(w.x + 32, w.y + 9 + th.fs_small + 2, th.fs_small, tr("Puoi cambiarli in Impostazioni › Privacy e permessi."), th.text2, w.w - 42, Weight::Regular);
                }
            }
            Step::Where => {
                let opts = [(false, Sym::User, "Solo per me", "Nella tua cartella Applicazioni"), (true, Sym::Home, "Per tutti", "Solo un amministratore, con la password")];
                for (i, (all, sy, a, b)) in opts.into_iter().enumerate() {
                    let row = Rect::new(body.x, y, body.w, th.fs * 2 + 26);
                    let on = self.for_all == all;
                    let off = all && !cx.user.1;
                    p.rrect(row, 10, if on { fade(th.accent, 26) } else { th.field });
                    if on {
                        p.stroke(row, 10, 2, th.accent);
                    }
                    let c = if off { th.text3 } else if on { th.accent } else { th.text2 };
                    draw_sym(p, cx.icons, sy, Rect::new(row.x + 14, row.cy() - 10, 20, 20), c);
                    p.text_fit(row.x + 46, row.y + 10, th.fs, tr(a), if off { th.text3 } else { th.text }, row.w - 80, Weight::Medium);
                    p.text_fit(row.x + 46, row.y + 14 + th.fs, th.fs_small, tr(b), th.text2, row.w - 80, Weight::Regular);
                    p.ring(row.r() - 22, row.cy(), 8, 2, if on { th.accent } else { th.sep });
                    if on {
                        p.circle(row.r() - 22, row.cy(), 4, th.accent);
                    }
                    self.hits.area(row, 10 + i as u16);
                    y += row.h + 10;
                }
                if cx.has_password {
                    draw_sym(p, cx.icons, Sym::Lock, Rect::new(body.x + 2, y + 4, 13, 13), th.text2);
                    p.text_fit(body.x + 22, y + 2, th.fs_small, tr("Prima di installare ti chiederò la password."), th.text2, body.w - 22, Weight::Regular);
                }
            }
            Step::Done | Step::Failed => {
                let done = self.step == Step::Done;
                let c = if done { ok } else { th.seal };
                let cy = y + 46;
                p.circle(r.cx(), cy, 34, fade(c, 36));
                p.circle(r.cx(), cy, 24, c);
                draw_sym(p, cx.icons, if done { Sym::Check } else { Sym::Block }, Rect::new(r.cx() - 12, cy - 12, 24, 24), rgb(0xFFFFFF));
                let (a, b) = if done {
                    (format!("{} {}", self.name, tr("è installata")), String::from(tr(if self.for_all { "In Applicazioni, per tutti." } else { "Nella tua cartella Applicazioni." })))
                } else {
                    (String::from(tr("Impossibile installare")), String::from(tr(self.msg)))
                };
                p.center_ex(Rect::new(r.x, cy + 46, r.w, th.fs_title * 3 / 2), th.fs_title, &a, th.text, crate::text::Face::Title, Weight::Regular);
                p.text_center(Rect::new(r.x + pad, cy + 50 + th.fs_title * 3 / 2, r.w - 2 * pad, th.fs + 6), th.fs_small, &b, th.text2, Weight::Regular);
            }
        }
        // Pulsanti in fondo: il principale a destra, armato dopo una breve pausa.
        let bh = th.fs + 18;
        let bw = 120;
        let by = r.b() - pad - bh;
        let main = Rect::new(inner.r() - bw, by, bw, bh);
        let back = Rect::new(main.x - 10 - bw, by, bw, bh);
        p.fill(Rect::new(r.x, by - 14, r.w, 1), th.sep);
        let primary = |p: &mut Painter, hits: &mut super::mini::Hits, label: &str, armed: bool| {
            if armed {
                hits.button(p, th, main, label, true, 1);
            } else {
                p.rrect(main, 6, fade(th.accent, 110));
                p.text_center(main, th.fs, label, rgb(0xFFFFFF), Weight::Medium);
            }
        };
        match self.step {
            Step::Check => {
                primary(p, &mut self.hits, tr("Continua"), self.armed);
                self.hits.button(p, th, back, tr("Annulla"), false, 0);
            }
            Step::Perms => {
                primary(p, &mut self.hits, tr("Continua"), self.armed);
                self.hits.button(p, th, back, tr("Indietro"), false, 2);
            }
            Step::Where => {
                primary(p, &mut self.hits, tr("Installa"), self.armed);
                self.hits.button(p, th, back, tr("Indietro"), false, 2);
            }
            Step::Done => {
                self.hits.button(p, th, main, tr("Fine"), true, 0);
                self.hits.button(p, th, back, tr("Mostra"), false, 3);
            }
            Step::Failed => self.hits.button(p, th, main, tr("Chiudi"), true, 0),
        }
    }
    /// Invio = pulsante principale (se armato), Esc = Annulla / Indietro / Chiudi.
    fn key(&mut self, cx: &mut Ctx, k: crate::input::Key, _m: Mods) -> bool {
        use crate::input::Key;
        let id = match (k, self.step) {
            (Key::Enter, Step::Done | Step::Failed) | (Key::Esc, Step::Check | Step::Done | Step::Failed) => 0,
            (Key::Enter, _) => 1,
            (Key::Esc, _) => 2,
            _ => return false,
        };
        self.press(cx, id);
        true
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if let Some(id) = self.hits.at(x, y) {
            self.press(cx, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hpk(caps: &str, dev: [u8; 32]) -> Vec<u8> {
        let m = format!("id = \"org.prova.note\"\nname = \"Note\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"bin/note\"\ncaps = [{caps}]\n");
        let chain = haiku_pkg::sign_dev_key(&[1; 32], &haiku_pkg::public_key(&dev));
        haiku_pkg::pack(&m, &[("bin/note", b"\x7fELF", haiku_pkg::EXEC)], &dev, &chain).unwrap()
    }

    #[test]
    fn installa_nella_casa_con_i_permessi_scelti() {
        set_test_root(haiku_pkg::public_key(&[1; 32]));
        let mut fs = Fs::new();
        let f = fs.add(fs.downloads, "note.hpk", Kind::Office(hpk("\"input\", \"net\", \"camera\"", [2; 32])), 0, 0);
        assert_eq!(crate::app::app_for_file(&fs.node(f).kind, "note.hpk"), AppKind::Installer);
        let mut w = Installer::new(&fs, Some(f));
        assert_eq!((w.step, w.name.as_str(), w.asks), (Step::Check, "Note", Caps::NET.bits() | Caps::CAMERA.bits()));
        w.allow = Caps::NET.bits();
        w.run(&mut fs, 5);
        assert_eq!(w.step, Step::Done, "{}", w.msg);
        let home = fs.path(fs.home);
        let bin = fs.resolve(crate::fs::ROOT, &format!("{home}/Applications/org.prova.note/bin/note")).unwrap();
        assert_eq!(fs.node(bin).kind, Kind::Office(b"\x7fELF".to_vec()));
        assert_eq!(crate::perms::get("org.prova.note"), (Caps::NET.bits() | Caps::CAMERA.bits(), Caps::NET.bits()));
        // Seconda volta: stessa versione, fermata subito alla verifica.
        let w = Installer::new(&fs, Some(f));
        assert_eq!((w.step, w.msg), (Step::Failed, why_install(InstallError::NotNewer)));
    }

    fn hpk_v(id: &str, ver: &str, dev: [u8; 32]) -> Vec<u8> {
        let m = format!("id = \"{id}\"\nname = \"N\"\nversion = \"{ver}\"\narch = \"any\"\nentry = \"x\"\ncaps = [\"net\", \"audio\"]\n");
        let chain = haiku_pkg::sign_dev_key(&[1; 32], &haiku_pkg::public_key(&dev));
        haiku_pkg::pack(&m, &[("x", b"x", 0)], &dev, &chain).unwrap()
    }

    #[test]
    fn aggiornamento_e_sviluppatore_conosciuto() {
        set_test_root(haiku_pkg::public_key(&[1; 32]));
        let mut fs = Fs::new();
        let mut put = |fs: &mut Fs, b: Vec<u8>| {
            let f = fs.add(fs.downloads, "p.hpk", Kind::Office(b), 0, 0);
            Installer::new(fs, Some(f))
        };
        let mut w = put(&mut fs, hpk_v("org.a.uno", "1.0.0", [2; 32]));
        assert_eq!((w.known, w.prev.is_none()), (0, true));
        w.allow = Caps::NET.bits();
        w.run(&mut fs, 1);
        assert_eq!(w.step, Step::Done);
        // Stesso sviluppatore, altra app: conosciuto.
        assert_eq!(put(&mut fs, hpk_v("org.a.due", "1.0.0", [2; 32])).known, 1);
        // Aggiornamento: versione di prima, permessi già concessi accesi.
        let w = put(&mut fs, hpk_v("org.a.uno", "1.1.0", [2; 32]));
        assert_eq!((w.step, w.prev.as_deref(), w.allow, w.known), (Step::Check, Some("1.0.0"), Caps::NET.bits(), 1));
        // Stesso id da un altro sviluppatore: fermato alla verifica.
        let w = put(&mut fs, hpk_v("org.a.uno", "9.0.0", [5; 32]));
        assert_eq!((w.step, w.msg), (Step::Failed, why_install(InstallError::OtherDeveloper)));
    }

    #[test]
    fn pacchetto_rotto_o_non_autorizzato() {
        set_test_root(haiku_pkg::public_key(&[1; 32]));
        let mut b = hpk("", [2; 32]);
        let n = b.len();
        b[n - 200] ^= 1;
        assert_eq!(Installer::from_bytes(b).step, Step::Failed);
        let w = Installer::from_bytes(Vec::new());
        assert_eq!(w.step, Step::Failed);
        let other = haiku_pkg::pack("id = \"a.b\"\nname = \"X\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"x\"\n", &[("x", b"x", 0)], &[3; 32], &[0; 64]).unwrap();
        assert_eq!(Installer::from_bytes(other).msg, why(Error::Chain));
    }
}
