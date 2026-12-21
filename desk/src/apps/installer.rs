//! Installa: il wizard dei pacchetti `.hpk` (docs/package-format.md §5).
//! Verifica → Permessi → Dove → Fatto. Il lavoro vero (firma, rollback) è in `haiku-pkg`;
//! qui solo le schermate e l'adattatore `Store` sull'albero dei file della scrivania.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_app, AppIcon};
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
    dev: String,
    /// Permessi chiesti oltre a schermo e tastiera, e quelli che l'utente accende.
    asks: u32,
    pub allow: u32,
    pub for_all: bool,
    pub msg: &'static str,
    hits: super::mini::Hits,
}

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

impl Installer {
    pub fn new(fs: &Fs, file: Option<Id>) -> Installer {
        let bytes = file.and_then(|f| match &fs.node(f).kind {
            Kind::Office(b) => Some(b.clone()),
            _ => None,
        });
        Self::from_bytes(bytes.unwrap_or_default())
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Installer {
        let mut s = Installer { bytes, step: Step::Check, name: String::new(), id: String::new(), version: String::new(), dev: String::new(), asks: 0, allow: 0, for_all: false, msg: "", hits: Default::default() };
        let r = match root() {
            None => Err("Questo sistema non ha ancora la chiave dei pacchetti."),
            Some(k) => Package::parse(&s.bytes).and_then(|p| p.verify(&k).map(|m| (p.dev_key[..4].to_vec(), m))).map_err(why).and_then(|(d, m)| {
                if m.has_arch(ARCH) { Ok((d, m)) } else { Err(why_install(InstallError::Arch)) }
            }).map(|(d, m)| {
                let [a, b, c] = m.version;
                (format!("{:02x}{:02x}{:02x}{:02x}", d[0], d[1], d[2], d[3]), String::from(m.name), String::from(m.id), format!("{a}.{b}.{c}"), m.caps.bits())
            }),
        };
        match r {
            Ok((dev, name, id, version, caps)) => {
                (s.dev, s.name, s.id, s.version) = (dev, name, id, version);
                s.asks = caps & !Caps::FREE.bits();
            }
            Err(m) => (s.step, s.msg) = (Step::Failed, m),
        }
        s
    }

    fn base(fs: &Fs, for_all: bool) -> String {
        if for_all { "/Applications".into() } else { format!("{}/Applications", fs.path(fs.home)) }
    }

    /// Installa davvero; poi salva i permessi scelti.
    pub fn run(&mut self, fs: &mut Fs, now: u32) {
        let base = Self::base(fs, self.for_all);
        let r = root().ok_or(InstallError::Package(Error::Chain)).and_then(|k| install(&mut FsStore { fs, now }, &self.bytes, &k, &base, ARCH).map(|_| ()));
        match r {
            Ok(()) => {
                if self.asks != 0 {
                    crate::perms::set(&self.id, self.asks & self.allow, true);
                    crate::perms::set(&self.id, self.asks & !self.allow, false);
                }
                self.step = Step::Done;
            }
            Err(e) => (self.step, self.msg) = (Step::Failed, why_install(e)),
        }
    }

    fn press(&mut self, cx: &mut Ctx, id: u16) {
        match (self.step, id) {
            (_, 0) => cx.reqs.push(Req::CloseMe),
            (Step::Check, 1) => self.step = if self.asks != 0 { Step::Perms } else { Step::Where },
            (Step::Perms, 1) => self.step = Step::Where,
            (Step::Perms, 2) => self.step = Step::Check,
            (Step::Where, 2) => self.step = if self.asks != 0 { Step::Perms } else { Step::Check },
            (Step::Where, 1) => self.run(cx.fs, cx.now_min),
            (Step::Perms, b @ 100..=131) => self.allow ^= 1 << (b - 100),
            (Step::Where, 10) => self.for_all = false,
            (Step::Where, 11) if cx.user.1 => self.for_all = true,
            _ => {}
        }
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
        (460, 400)
    }
    fn min_size(&self) -> (i32, i32) {
        (300, 340)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        self.hits.clear();
        let pad = 20;
        let k = 56;
        let ir = Rect::new(r.x + pad, r.y + pad, k, k);
        draw_app(p, cx.icons, AppIcon::Archive, ir);
        let tx = ir.r() + 14;
        let tw = r.r() - pad - tx;
        let (title, sub) = match self.step {
            Step::Failed => (String::from("Impossibile installare"), String::from(self.msg)),
            Step::Done => (format!("{} è installata", self.name), String::from("La trovi tra le applicazioni.")),
            _ => (format!("Installa {}", self.name), format!("Versione {} · sviluppatore {}", self.version, self.dev)),
        };
        p.title_fit(tx, ir.y + 4, th.fs_title, &title, th.text, tw);
        p.text_fit(tx, ir.y + 8 + th.fs_title * 5 / 4, th.fs_small, &sub, th.text2, tw, Weight::Regular);
        let mut y = ir.b() + 22;
        let line = th.fs + 18;
        let body = Rect::new(r.x + pad, y, r.w - 2 * pad, 0);
        match self.step {
            Step::Check => {
                for t in ["✓ Firma verificata da HaikuOS", "✓ File integri, nessuno script", "✓ Gira nella sua sandbox"] {
                    p.text(body.x, y, th.fs, crate::lang::tr(t), th.text);
                    y += line;
                }
            }
            Step::Perms => {
                p.text_m(body.x, y, th.fs, crate::lang::tr("L'app chiede di:"), th.text);
                y += line;
                for b in 0..32u16 {
                    if self.asks >> b & 1 == 0 {
                        continue;
                    }
                    let row = Rect::new(body.x, y - 4, body.w, line);
                    let n = crate::perms::names(1 << b);
                    p.text_fit(row.x, y, th.fs, n.first().copied().unwrap_or(""), th.text, row.w - 50, Weight::Regular);
                    ui::toggle(p, Rect::new(row.r() - 34, row.y, 34, row.h), self.allow >> b & 1 != 0, th);
                    self.hits.area(row, 100 + b);
                    y += line;
                }
                p.text_fit(body.x, y + 4, th.fs_small, crate::lang::tr("Puoi cambiarli dopo in Impostazioni › Privacy e permessi."), th.text2, body.w, Weight::Regular);
            }
            Step::Where => {
                let opts = [(false, "Solo per me", "Nella tua cartella Applicazioni"), (true, "Per tutti", "Serve un amministratore")];
                for (i, (all, a, b)) in opts.into_iter().enumerate() {
                    let row = Rect::new(body.x, y - 6, body.w, line + th.fs);
                    let on = self.for_all == all;
                    let off = all && !cx.user.1;
                    if on {
                        p.rrect(row, 8, th.sel_soft);
                    }
                    p.circle(row.x + 14, row.cy(), 7, if on { th.accent } else { th.sep });
                    let c = if off { th.text3 } else { th.text };
                    p.text_m(row.x + 30, row.y + 6, th.fs, crate::lang::tr(a), c);
                    p.text(row.x + 30, row.y + 8 + th.fs + 2, th.fs_small, crate::lang::tr(b), th.text2);
                    self.hits.area(row, 10 + i as u16);
                    y += row.h + 8;
                }
            }
            Step::Done | Step::Failed => {}
        }
        let bh = th.fs + 16;
        let bw = 110;
        let by = r.b() - pad - bh;
        let main = Rect::new(r.r() - pad - bw, by, bw, bh);
        let back = Rect::new(main.x - 10 - bw, by, bw, bh);
        let tr = crate::lang::tr;
        match self.step {
            Step::Check | Step::Perms => {
                self.hits.button(p, th, main, tr("Continua"), true, 1);
                if self.step == Step::Check {
                    self.hits.button(p, th, back, tr("Annulla"), false, 0);
                } else {
                    self.hits.button(p, th, back, tr("Indietro"), false, 2);
                }
            }
            Step::Where => {
                self.hits.button(p, th, main, tr("Installa"), true, 1);
                self.hits.button(p, th, back, tr("Indietro"), false, 2);
            }
            Step::Done | Step::Failed => self.hits.button(p, th, main, tr("Chiudi"), true, 0),
        }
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
        // Seconda volta: stessa versione, rifiutata senza toccare niente.
        let mut w = Installer::new(&fs, Some(f));
        w.run(&mut fs, 6);
        assert_eq!((w.step, w.msg), (Step::Failed, why_install(InstallError::NotNewer)));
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
