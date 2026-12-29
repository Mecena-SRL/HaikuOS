//! Installa: la scheda di un'app `.hpk` (docs/package-format.md §5). Una pagina sola, come il disco di
//! un'app sul Mac: l'icona si trascina su Applicazioni (o si preme Installa), oppure si apre
//! senza installarla. Firma, verifica e posto delle app sono in `pacchetti`. Senza un file si scrive il nome
//! di un programma Linux o si incolla un link GitHub: loro, i `.deb`, i `.rpm`, gli AppImage e i `.sh` li prepara l'`officina`, qui se ne vede il lavoro.
use crate::app::*;
use crate::exe::Modo;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::gruppo::{self, Fine, Riga};
use crate::icons::{draw_app, draw_sym, AppIcon, Sym};
use crate::input::Mods;
use crate::lato::Segno;
use crate::officina::{archivio, elf, pacchetto, Banco, Officina, Stato, ATTREZZI};
use crate::pacchetti::{self, App as Pacchetto};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_caps::Caps;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Il nome del programma Linux da cercare.
    Cerca,
    Lavora,
    Scheda,
    Fatto,
    Errore,
}

pub struct Installer {
    bytes: Vec<u8>,
    file: Option<Id>,
    pub step: Step,
    pub app: Option<Pacchetto>,
    /// Numero dell'app per la sua icona.
    n: u8,
    /// Versione già installata (aggiornamento) e app già installate dello stesso sviluppatore.
    prima: Option<String>,
    note: usize,
    /// La stessa versione, o una più nuova, è già in Applicazioni: si apre quella.
    gia: Option<u8>,
    /// Permessi chiesti oltre a schermo e tastiera, e quelli che l'utente accende.
    asks: u32,
    pub allow: u32,
    pub msg: String,
    /// Un programma Linux: cosa cercare, se si è appena deciso, e chi lo prepara.
    parti: bool,
    officina: Option<Officina>,
    /// Un `.exe`: il pacchetto fatto qui, senza firma, è in `bytes`.
    exe: bool,
    /// Dentro c'è tutta questa cartella, che è del programma: il nome e quanti file.
    cartella: Option<String>,
    /// Un programma di installazione che non si esegue (quanti file se ne prendono sta in `cartella`), o che si può solo avviare.
    modo: Modo,
    pub nome: ui::TextField,
    /// Il pacchetto scaricato è già nel Cestino.
    buttato: bool,
    /// Quando è comparsa la schermata: i pulsanti si armano dopo `ARM_MS` (niente clic per sbaglio).
    shown: Option<u32>,
    armed: bool,
    /// Password giusta (`go("sblocca")`): `tick` installa.
    confirmed: bool,
    /// Icona dell'app e cartella Applicazioni sullo schermo; di quanto è portata l'icona.
    posti: [Rect; 2],
    porta: Option<(i32, i32, i32, i32)>,
    hits: super::mini::Hits,
}

/// Pausa prima che Apri e Installa rispondano, come i dialoghi di sicurezza dei browser.
pub const ARM_MS: u32 = 700;

/// Permessi che meritano un avviso: rete, scrittura, fotocamera, background, altre app.
const DELICATI: u32 = Caps::NET.bits() | Caps::FS_WRITE.bits() | Caps::CAMERA.bits() | Caps::BACKGROUND.bits() | Caps::SPAWN.bits();

const CHIUDI: u16 = 0;
const INSTALLA: u16 = 1;
const APRI: u16 = 2;
const BUTTA: u16 = 3;
const MOSTRA: u16 = 4;
const CERCA: u16 = 5;
/// Un programma che pare di installazione, messo in Applicazioni come gli altri.
const COMUNQUE: u16 = 6;
const PERMESSO: u16 = 100;

fn sym_of(bit: u32) -> Sym {
    match Caps::from_bits(bit) {
        Caps::AUDIO | Caps::MUSIC => Sym::Volume,
        Caps::FS_READ => Sym::Folder,
        Caps::FS_WRITE => Sym::Edit,
        Caps::NET => Sym::Wifi,
        Caps::SPAWN => Sym::Window,
        Caps::BACKGROUND => Sym::Moon,
        Caps::CAMERA => Sym::Camera,
        Caps::PICTURES => Sym::Photo,
        _ => Sym::Info,
    }
}

impl Installer {
    pub fn new(fs: &Fs, file: Option<Id>) -> Installer {
        let pacco = file.map(|f| fs.node(f)).is_some_and(|f| pacchetto(&f.name) || archivio(&f.name) || elf(&f.kind));
        let exe = file.filter(|&f| !pacco && crate::exe::is_exe(&fs.node(f).kind, &fs.node(f).name));
        // Un `.dmg` o un `.deb` non si copia: chi lo apre lo legge da dov'è.
        let bytes = file.filter(|_| !pacco && exe.is_none()).and_then(|f| match &fs.node(f).kind {
            Kind::Office(b) => Some(b.clone()),
            Kind::Text(t) | Kind::Code(t) => Some(t.clone().into_bytes()),
            _ => None,
        });
        let step = if pacco { Step::Lavora } else if file.is_none() { Step::Cerca } else { Step::Scheda };
        let mut s = Installer {
            bytes: bytes.unwrap_or_default(), file, step, app: None, n: 0, prima: None, note: 0, gia: None, asks: 0, allow: 0, msg: String::new(), buttato: false, parti: pacco, officina: None, exe: false, cartella: None, modo: Modo::Solo, nome: Default::default(),
            shown: None, armed: false, confirmed: false, posti: Default::default(), porta: None, hits: Default::default(),
        };
        if step != Step::Scheda {
            return s;
        }
        if let Some(f) = exe {
            s.exe = true;
            match crate::exe::apri(fs, f) {
                Ok((b, modo)) => {
                    s.modo = modo;
                    s.sciolto(fs, b);
                }
                // Qui la memoria può non bastare: l'officina ne ha di più.
                Err(e) if crate::exe::da_aprire(fs, f) && [haiku_scarta::TROPPO, haiku_scarta::ROTTO, crate::exe::PIENA].contains(&&*e) && crate::officina::pronta() => (s.exe, s.step, s.parti) = (false, Step::Lavora, true),
                Err(e) => (s.step, s.msg) = (Step::Errore, crate::exe::dice(e)),
            }
            return s;
        }
        s.pacchetto(fs);
        s
    }

    /// La scheda dell'app che un programma di installazione ha lasciato nella sandbox (`exe::raccolta`).
    pub fn pronto(fs: &Fs, b: Result<Vec<u8>, String>) -> Installer {
        let mut s = Installer::new(fs, None);
        (s.exe, s.step, s.modo) = (true, Step::Scheda, Modo::Aperto);
        match b {
            Ok(b) => s.sciolto(fs, b),
            Err(e) => (s.step, s.msg) = (Step::Errore, crate::exe::dice(e)),
        }
        s
    }

    /// La scheda di un pacchetto fatto qui, senza firma.
    fn sciolto(&mut self, fs: &Fs, b: Vec<u8>) {
        let Some((_, a)) = crate::exe::leggi(&b) else {
            (self.step, self.msg) = (Step::Errore, "Il file non si legge.".into());
            return;
        };
        if let Some((f, old)) = pacchetti::installata(fs, &a.id).filter(|_| self.modo != Modo::Avvia) {
            // Senza una versione scritta non si sa quale è più nuova: si sostituisce.
            if a.version != [0; 3] && a.version <= old.version { self.gia = pacchetti::di(fs, f) } else { self.prima = Some(old.versione()) }
        }
        self.n = pacchetti::registra(a.clone(), true).unwrap_or(0);
        let altri = a.files.saturating_sub(1 + a.icon.is_some() as usize);
        self.cartella = if self.modo == Modo::Aperto { Some(format!("{} {}", crate::lang::tr(if self.file.is_some() { "Se ne prendono solo i file:" } else { "I suoi file:" }), altri + 1)) } else { self.file.and_then(|f| crate::exe::sua(fs, f)).filter(|_| altri > 0).map(|d| format!("«{}» · {} {altri}", fs.node(d).name, crate::lang::tr("altri file:"))) };
        (self.bytes, self.app) = (b, Some(a));
    }

    /// La scheda del pacchetto in `bytes`: chi è, cosa chiede, cosa c'è già.
    fn pacchetto(&mut self, fs: &Fs) {
        let (file, s) = (self.file, self);
        match pacchetti::verifica(&s.bytes).and_then(|a| file.map_or(Ok(()), |f| pacchetti::est_ok(&fs.node(f).name, &a)).map(|_| a)) {
            Ok(a) => {
                s.asks = a.caps & !Caps::FREE.bits();
                s.note = pacchetti::elenco(fs).into_iter().filter_map(pacchetti::app).filter(|o| o.dev == a.dev).count();
                if let Some((f, old)) = pacchetti::installata(fs, &a.id) {
                    match pacchetti::aggiorna_ok(&old, &a) {
                        Ok(()) => s.prima = Some(old.versione()),
                        Err(_) if old.dev == a.dev => s.gia = pacchetti::di(fs, f),
                        Err(e) => (s.step, s.msg) = (Step::Errore, e.into()),
                    }
                    // I permessi già concessi restano accesi.
                    s.allow = crate::perms::get(&a.id).1 & s.asks;
                }
                s.n = pacchetti::registra(a.clone(), true).unwrap_or(0);
                s.app = Some(a);
            }
            Err(e) => (s.step, s.msg) = (Step::Errore, e.into()),
        }
    }

    fn scelte(&self, chiave: &str) {
        crate::perms::set(chiave, self.asks & self.allow, true);
        crate::perms::set(chiave, self.asks & !self.allow, false);
    }

    /// Installa davvero (il pacchetto si verifica di nuovo) e salva i permessi scelti.
    pub fn run(&mut self, fs: &mut Fs, now: u32) {
        if let Some(o) = &mut self.officina {
            o.vai();
            self.step = Step::Lavora;
            return;
        }
        if self.exe {
            let mut b = Banco::default();
            match b.riceve(fs, &self.bytes).and_then(|_| b.finisce(fs, now)) {
                Ok(n) => (self.step, self.shown, self.armed, self.n) = (Step::Fatto, None, false, n),
                Err(e) => (self.step, self.msg) = (Step::Errore, e),
            }
            return;
        }
        match pacchetti::installa(fs, &self.bytes, now) {
            Ok(_) => {
                if let Some(a) = self.app.as_ref().filter(|_| self.asks != 0) {
                    self.scelte(&a.id);
                }
                (self.step, self.shown, self.armed) = (Step::Fatto, None, false);
            }
            Err(e) => (self.step, self.msg) = (Step::Errore, e.into()),
        }
    }

    /// L'officina va avanti. Vero se c'è qualcosa di nuovo.
    fn prepara(&mut self, cx: &mut Ctx) -> bool {
        if core::mem::take(&mut self.parti) {
            // Il link di un sito qualsiasi (non di un progetto o di un programma): diventa un'app.
            let t = self.nome.text.trim();
            if self.file.is_none() && crate::sito::indirizzo(t) && !crate::officina::link(t) {
                match crate::sito::pacco(t) {
                    Ok(b) => {
                        (self.bytes, self.step, self.shown, self.armed) = (b, Step::Scheda, None, false);
                        self.pacchetto(cx.fs);
                    }
                    Err(e) => self.fermo(e.into()),
                }
                return true;
            }
            let cosa = self.file.map_or(self.nome.text.trim().into(), |f| cx.fs.node(f).name.clone());
            match Officina::nuova(cx.fs, &cosa, self.file) {
                Ok(o) => self.officina = Some(o),
                Err(e) => self.fermo(e),
            }
            return true;
        }
        let Some(o) = &mut self.officina else { return false };
        let new = o.step(cx.fs, 10_000_000, cx.now_min);
        match o.stato.clone() {
            Stato::Chiede if self.step == Step::Lavora => (self.step, self.shown, self.armed) = (Step::Scheda, None, false),
            Stato::Fatta(n) => {
                (self.n, self.app, self.officina) = (n, pacchetti::app(n), None);
                (self.step, self.shown, self.armed) = (Step::Fatto, None, false);
                cx.reqs.push(Req::Notify { app: AppKind::Installer, title: pacchetti::nome(n).into(), body: crate::lang::tr("è in Applicazioni").into() });
            }
            Stato::Errore(e) => {
                cx.reqs.push(Req::Notify { app: AppKind::Installer, title: self.lavoro_nome(), body: crate::lang::tr(&e).into() });
                self.fermo(e);
            }
            _ => {}
        }
        new
    }

    /// Quello che sta installando: il programma se si sa già, se no com'è stato chiesto.
    fn lavoro_nome(&self) -> String {
        let s = self.officina.as_ref().and_then(|o| o.b.scheda.as_ref()).map(|s| s.nome.as_str());
        s.unwrap_or_else(|| self.nome.text.trim().trim_end_matches('/').rsplit('/').next().unwrap_or("")).into()
    }

    /// Non si può: un nome si può riscrivere, un file no.
    fn fermo(&mut self, e: String) {
        self.officina = None;
        (self.step, self.msg) = (if self.file.is_some() { Step::Errore } else { Step::Cerca }, crate::exe::dice(e));
    }

    fn press(&mut self, cx: &mut Ctx, id: u16) {
        // Ciò che fa partire o mette un'app aspetta i pulsanti armati.
        if matches!(id, INSTALLA | APRI | COMUNQUE) && self.step == Step::Scheda && !self.armed {
            return;
        }
        let id = match id {
            INSTALLA if self.modo == Modo::Avvia && self.step == Step::Scheda => APRI,
            COMUNQUE => INSTALLA,
            id => id,
        };
        match (self.step, id) {
            (_, CHIUDI) => cx.reqs.push(Req::CloseMe),
            (Step::Cerca, CERCA) if !self.nome.text.trim().is_empty() => (self.step, self.parti, self.msg) = (Step::Lavora, true, String::new()),
            (Step::Scheda, INSTALLA) if self.gia.is_some() => {
                cx.reqs.extend([Req::CloseMe, Req::Launch(AppKind::Pkg(self.gia.unwrap_or(0)))]);
            }
            // Prima la password (di chi installa, o di un amministratore): il sistema risponde con `go("sblocca")`.
            (Step::Scheda, INSTALLA) if cx.has_password || !cx.user.1 => cx.reqs.push(Req::Unlock(AppKind::Installer)),
            (Step::Scheda, INSTALLA) => self.run(cx.fs, cx.now_min),
            // Senza installare: sempre nella sandbox, coi soli permessi accesi qui, finché resta aperta.
            (Step::Scheda, APRI) if self.officina.is_none() => {
                if let (Some(f), Some(a)) = (self.file.filter(|&f| cx.fs.exists(f)), self.app.clone()) {
                    if let Some(n) = pacchetti::prova(cx.fs, f, a) {
                        self.scelte(&pacchetti::chiave(n));
                        cx.reqs.extend([Req::CloseMe, Req::Launch(AppKind::Pkg(n))]);
                    }
                }
            }
            (Step::Fatto, APRI) => {
                if let Some(n) = self.app.as_ref().and_then(|a| pacchetti::installata(cx.fs, &a.id)).and_then(|(f, _)| pacchetti::di(cx.fs, f)) {
                    cx.reqs.extend([Req::CloseMe, Req::Launch(AppKind::Pkg(n))]);
                }
            }
            (Step::Fatto, BUTTA) => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    let f = self.cartella.as_ref().filter(|_| self.modo != Modo::Aperto).and_then(|_| crate::exe::sua(cx.fs, f)).unwrap_or(f);
                    self.buttato = cx.fs.trash_it(f).is_ok();
                }
            }
            (Step::Fatto, MOSTRA) => cx.reqs.push(Req::OpenWith(AppKind::Files, cx.fs.apps)),
            (Step::Scheda, b @ PERMESSO..=131) => self.allow ^= 1 << (b - PERMESSO),
            _ => {}
        }
    }

    /// Riquadro con righe: simbolo, titolo, sottotitolo. Ritorna la y sotto.
    fn card(p: &mut Painter, cx: &mut Ctx, r: Rect, rows: &[(Sym, Color, &str, &str)]) -> i32 {
        let v: Vec<Riga> = rows.iter().map(|(sy, c, a, b)| Riga::new(*a, *b).segno(Segno::Tessera(*sy, *c))).collect();
        gruppo::righe(p, cx.icons, (r.x, r.y, r.w), &v, cx.th).1 - 18
    }

    /// Le pagine di un programma Linux: il nome, il lavoro in corso, cosa si sta per installare.
    fn linux(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, inner: Rect, by: i32) {
        let (th, tr) = (cx.th, crate::lang::tr);
        let bh = th.fs + 18;
        let k = if r.h < 340 { 48 } else { 72 };
        draw_app(p, cx.icons, AppIcon::Package, Rect::new(r.cx() - k / 2, r.y + 20, k, k));
        let scheda = self.officina.as_ref().and_then(|o| o.b.scheda.clone());
        let mut y = r.y + 32 + k;
        let titolo = match &scheda {
            Some(s) => s.nome.clone(),
            None if self.step == Step::Cerca => tr("Un programma o un sito").into(),
            None => self.file.filter(|&f| cx.fs.exists(f)).map_or(self.nome.text.trim(), |f| &cx.fs.node(f).name).into(),
        };
        p.center_ex(Rect::new(inner.x, y, inner.w, th.fs_title * 3 / 2), th.fs_title, &titolo, th.text, crate::text::Face::Title, Weight::Regular);
        y += th.fs_title * 3 / 2 + 6;
        let righe = |p: &mut Painter, y: i32, t: &str, c: Color| ui::a_capo(p, th.fs_small, t, inner.w).iter().take(3).fold(y, |y, l| {
            p.text_center(Rect::new(inner.x, y, inner.w, th.fs + 4), th.fs_small, l, c, Weight::Regular);
            y + th.fs_small + 6
        });
        let mr = Rect::new(inner.r() - 130, by, 130, bh);
        match self.step {
            Step::Cerca => {
                y = righe(p, y, tr("Scrivi il nome di un programma di Ubuntu o di Flathub, «whatsapp», o incolla il link di un sito, di un progetto GitHub o di un programma per Windows o Mac. Diventa un'app in un file solo."), th.text2) + 12;
                self.nome.campo(p, Rect::new(inner.x, y, inner.w, bh), tr("htop, vim, https://github.com/…"), false, true, th);
                righe(p, y + bh + 12, tr(&self.msg), th.seal);
                self.hits.button(p, th, mr, tr("Cerca"), true, CERCA);
            }
            Step::Lavora => {
                let (n, t) = self.officina.as_ref().map_or((0, ""), |o| (o.b.percento as i32, o.b.testo.as_str()));
                let b = Rect::new(inner.x, y + 24, inner.w, 8);
                p.rrect(b, 4, th.field);
                p.rrect(Rect::new(b.x, b.y, (b.w * n / 100).max(8), 8), 4, th.accent);
                p.text_center(Rect::new(inner.x, b.b() + 10, inner.w, th.fs + 4), th.fs_small, t, th.text2, Weight::Regular);
                self.hits.button(p, th, mr, tr("Annulla"), false, CHIUDI);
            }
            _ => {
                let Some(s) = scheda else { return };
                y = righe(p, y, tr(&s.cosa), th.text2) + 12;
                let (di_chi, sotto, col) = if self.file.is_some() {
                    (tr("Il pacchetto viene da te"), tr("Installalo solo se ti fidi di chi te l'ha dato"), th.seal)
                } else if s.da == "flathub.org" {
                    (tr("Dal catalogo Flathub"), tr("Con le firme controllate"), th.green)
                } else if !s.da.is_empty() {
                    (s.da.as_str(), tr("Installalo solo se conosci chi lo scrive"), th.seal)
                } else {
                    (tr("Dall'archivio di Ubuntu"), tr("Con le firme controllate"), th.green)
                };
                let (fare, pesa) = (s.fare(), s.pesa());
                let c = [
                    (Sym::User, col, di_chi, sotto),
                    (Sym::Shield, th.green, tr("Tutto in un file solo, nella sua sandbox"), &pesa[..]),
                    (Sym::Clock, th.accent, &fare[..], tr(ATTREZZI)),
                ];
                Self::card(p, cx, Rect::new(inner.x, y, inner.w, 0), &c[..if s.fare.is_empty() { 2 } else { 3 }]);
                self.bottone(p, th, mr, tr("Installa"));
                self.hits.button(p, th, Rect::new(mr.x - 142, by, 130, bh), tr("Annulla"), false, CHIUDI);
            }
        }
    }

    /// Il pulsante che installa, spento per una breve pausa.
    fn bottone(&mut self, p: &mut Painter, th: &crate::theme::Theme, r: Rect, t: &str) {
        if self.armed {
            self.hits.button(p, th, r, t, true, INSTALLA);
        } else {
            p.rrect(r, r.h / 2, fade(th.accent, 110));
            p.text_center(r, th.fs, t, rgb(0xFFFFFF), Weight::Bold);
        }
    }

    /// L'app e la cartella Applicazioni, con la freccia in mezzo: si trascina o si preme Installa.
    fn scena(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, k: i32) -> i32 {
        let th = cx.th;
        let fatto = self.step == Step::Fatto;
        let (y, passo) = (r.y + 20, (r.w / 4).min(130));
        let da = Rect::new(r.cx() - passo - k / 2, y, k, k);
        let a = Rect::new(r.cx() + passo - k / 2, y, k, k);
        self.posti = [da, a];
        let sopra = self.porta.is_some_and(|(_, _, x, y)| a.inset(-12).contains(x, y));
        if sopra {
            p.rrect(a.inset(-10), 18, fade(th.accent, 40));
            p.stroke(a.inset(-10), 18, 2, th.accent);
        }
        draw_app(p, cx.icons, AppIcon::Folder, a);
        let g = k * 7 / 20;
        draw_sym(p, cx.icons, Sym::Grid, Rect::new(a.cx() - g / 2, a.y + a.h * 57 / 100 - g / 2, g, g), rgba(0x8C6A2E, 200));
        // Freccia di puntini che va verso la cartella.
        if !fatto && self.gia.is_none() {
            let (x0, x1) = (da.r() + 14, a.x - 14);
            let n = ((x1 - x0) / 12).max(1);
            for i in 0..n {
                p.circle(x0 + i * 12, y + k / 2, 2, fade(th.accent, (90 + 165 * i / n) as u32));
            }
            draw_sym(p, cx.icons, Sym::Forward, Rect::new(x1 - 8, y + k / 2 - 8, 16, 16), th.accent);
        }
        let ic = AppIcon::Pkg(self.n);
        if fatto {
            // Arrivata: l'icona sta nella cartella, col segno di fatto.
            let q = k * 6 / 10;
            draw_app(p, cx.icons, ic, Rect::new(a.x - q / 3, a.b() - q, q, q));
            p.circle(a.r() - 4, a.y + 8, 12, th.green);
            draw_sym(p, cx.icons, Sym::Check, Rect::new(a.r() - 11, a.y + 1, 14, 14), rgb(0xFFFFFF));
            p.stroke(da.inset(k / 10), k / 5, 2, th.sep);
        } else {
            let (dx, dy) = self.porta.map_or((0, 0), |(x, y, a, b)| (a - x, b - y));
            draw_app(p, cx.icons, ic, Rect::new(da.x + dx, da.y + dy, k, k));
        }
        let ly = y + k + 6;
        let nome = self.app.as_ref().map_or("", |a| a.name.as_str());
        p.text_center(Rect::new(da.x - 30, ly, k + 60, th.fs + 6), th.fs, if fatto { "" } else { nome }, th.text, Weight::Regular);
        p.text_center(Rect::new(a.x - 30, ly, k + 60, th.fs + 6), th.fs, crate::lang::tr("Applicazioni"), th.text, Weight::Regular);
        ly + th.fs + 16
    }
}

impl App for Installer {
    fn kind(&self) -> AppKind {
        AppKind::Installer
    }
    fn title(&self, _fs: &Fs) -> String {
        match &self.app {
            Some(a) => a.name.clone(),
            None => match self.officina.as_ref().and_then(|o| o.b.scheda.as_ref()) {
                Some(s) => s.nome.clone(),
                None => self.kind().name().into(),
            },
        }
    }
    fn size(&self) -> (i32, i32) {
        // Alta quanto serve: una riga per permesso, e quella della cartella.
        (480, (400 + if self.cartella.is_some() || self.modo == Modo::Avvia { 48 } else { 0 } + 34 * self.asks.count_ones() as i32 + if self.asks != 0 { 20 } else { 0 }).min(700))
    }
    fn min_size(&self) -> (i32, i32) {
        (320, 380)
    }
    fn go(&mut self, to: &str) {
        self.confirmed = to == "sblocca" && self.step == Step::Scheda;
    }
    fn campi(&mut self) -> Vec<&mut ui::TextField> {
        if self.step == Step::Cerca { alloc::vec![&mut self.nome] } else { Vec::new() }
    }
    fn lavori(&self) -> Vec<Lavoro> {
        self.officina.iter().filter(|_| self.step == Step::Lavora).map(|o| Lavoro { nome: format!("{} {}", crate::lang::tr("Installa"), self.lavoro_nome()).trim_end().into(), testo: String::new(), percento: o.b.percento }).collect()
    }
    fn ferma(&mut self, _n: usize) {
        self.fermo("Fermata: non è cambiato niente.".into());
    }
    fn avanza(&mut self, fs: &mut Fs, ns: u64) -> bool {
        self.officina.as_mut().is_some_and(|o| o.avanza(fs, ns))
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if self.prepara(cx) {
            return true;
        }
        if core::mem::take(&mut self.confirmed) {
            self.run(cx.fs, cx.now_min);
            return true;
        }
        let t0 = *self.shown.get_or_insert_with(|| {
            cx.icons.scorda(); // l'icona di una prova di prima
            cx.now_ms
        });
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
        let bh = th.fs + 18;
        let by = r.b() - pad - bh;
        let k = if r.h < 340 { 56 } else { 84 };
        if self.step == Step::Errore {
            let cy = r.y + r.h / 3;
            p.circle(r.cx(), cy, 34, fade(th.seal, 36));
            p.circle(r.cx(), cy, 24, th.seal);
            draw_sym(p, cx.icons, Sym::Block, Rect::new(r.cx() - 12, cy - 12, 24, 24), rgb(0xFFFFFF));
            let t = self.app.as_ref().map_or(String::from(tr("Questa app non si può aprire")), |a| format!("{} {}", a.name, tr("non si può installare")));
            p.center_ex(Rect::new(r.x + pad, cy + 46, r.w - 2 * pad, th.fs_title * 3 / 2), th.fs_title, &t, th.text, crate::text::Face::Title, Weight::Regular);
            let righe = ui::a_capo(p, th.fs_small, tr(&self.msg), inner.w);
            for (i, (t, c)) in righe.iter().map(|l| (l.as_str(), th.text2)).chain([(tr("Non è cambiato niente."), th.text3)]).enumerate() {
                p.text_center(Rect::new(inner.x, cy + 50 + th.fs_title * 3 / 2 + 22 * i as i32, inner.w, th.fs + 6), th.fs_small, t, c, Weight::Regular);
            }
            self.hits.button(p, th, Rect::new(inner.r() - 130, by, 130, bh), tr("Chiudi"), true, CHIUDI);
            return;
        }
        if self.step != Step::Fatto && (self.step != Step::Scheda || self.officina.is_some()) {
            return self.linux(cx, p, r, inner, by);
        }
        let Some(a) = self.app.clone() else { return };
        let mut y = self.scena(cx, p, r, k);
        let da = pacchetti::origine_nome(a.origin).map_or(String::new(), |o| format!(" · {} {o}", tr("app per")));
        // Un `.exe` può non dire che versione è.
        let ver = if a.version == [0; 3] { String::new() } else { format!("{} {} · ", tr("Versione"), a.versione()) };
        let sub = format!("{ver}{}{da}", crate::fs::human_size(a.size));
        if self.step == Step::Fatto {
            y += 18;
            p.center_ex(Rect::new(inner.x, y, inner.w, th.fs_title * 3 / 2), th.fs_title, &format!("{} {}", a.name, tr("è in Applicazioni")), th.text, crate::text::Face::Title, Weight::Regular);
            y += th.fs_title * 3 / 2 + 6;
            let cmd = if a.commands.is_empty() { String::new() } else { format!("{} {}", tr("Nel Terminale si avvia con:"), a.commands.iter().take(4).map(|c| pacchetti::nome_comando(c)).collect::<Vec<_>>().join(", ")) };
            for t in [tr("La trovi anche nell'Indice e in Cerca."), &cmd, tr("Per disinstallarla portala nel Cestino.")].into_iter().filter(|t| !t.is_empty()) {
                p.text_center(Rect::new(inner.x, y, inner.w, th.fs + 6), th.fs_small, t, th.text2, Weight::Regular);
                y += th.fs_small + 8;
            }
            y += 10;
            // Il pacchetto scaricato non serve più.
            if self.file.is_some_and(|f| cx.fs.exists(f)) {
                let t = tr(match (self.cartella.is_some() && self.modo != Modo::Aperto, self.buttato) {
                    (false, true) => "Il pacchetto scaricato è nel Cestino",
                    (false, false) => "Butta il pacchetto scaricato",
                    (true, true) => "La cartella scaricata è nel Cestino",
                    (true, false) => "Butta la cartella scaricata",
                });
                let w = p.text_w(th.fs_small, t) + 36;
                let b = Rect::new(r.cx() - w / 2, y, w, th.fs_small + 14);
                let c = if self.buttato { th.text3 } else { th.accent };
                draw_sym(p, cx.icons, if self.buttato { Sym::Check } else { Sym::Trash }, Rect::new(b.x + 6, b.cy() - 7, 14, 14), c);
                p.text_fit(b.x + 26, b.y + 6, th.fs_small, t, c, w, Weight::Regular);
                if !self.buttato {
                    self.hits.area(b, BUTTA);
                }
            }
            self.hits.button(p, th, Rect::new(inner.r() - 130, by, 130, bh), tr("Apri"), true, APRI);
            self.hits.button(p, th, Rect::new(inner.r() - 270, by, 130, bh), tr("Mostra"), false, MOSTRA);
            return;
        }
        p.text_center(Rect::new(inner.x, y, inner.w, th.fs + 4), th.fs_small, &sub, th.text2, Weight::Regular);
        y += th.fs_small + 18;
        let ok = th.green;
        let dev = format!("{} {}", tr("Impronta dello sviluppatore"), a.impronta());
        let note = format!("{} {}", tr("Hai già sue app:"), self.note);
        let upd = format!("{} {} {} {}", tr("Dalla versione"), self.prima.as_deref().unwrap_or(""), tr("alla"), a.versione());
        let mut rows = Vec::new();
        if self.gia.is_some() {
            rows.push((Sym::Check, ok, tr("È già installata"), tr("Questa versione, o una più nuova")));
        } else if self.exe {
            // Nessuno l'ha firmato per noi: lo garantisce solo chi l'ha dato alla persona.
            let t = tr(if self.prima.is_some() { "Prende il posto, i file e i permessi di quella che hai" } else { "Il programma viene da te" });
            rows.push((Sym::User, th.seal, t, tr("Installa solo se ti fidi di chi te l'ha dato")));
        } else if let Some(u) = &a.site {
            // Il nome lo sceglie il sito: si mostra da dove viene davvero.
            rows.push((Sym::User, th.seal, crate::sito::host(u), tr("Installa solo se è il sito che volevi")));
        } else if a.dev == [0; 32] {
            // Un gioco di soli dati (Haiku Studio): non c'è un autore da riconoscere.
            rows.push((Sym::User, th.seal, tr("Nessun autore verificato"), tr("Installa solo se ti fidi di chi te l'ha dato")));
        } else if self.prima.is_some() {
            rows.push((Sym::Rotate, th.accent, tr("Aggiornamento, dallo stesso sviluppatore"), upd.as_str()));
        } else if self.note > 0 {
            rows.push((Sym::User, ok, tr("Sviluppatore già conosciuto"), note.as_str()));
        } else {
            rows.push((Sym::User, th.seal, tr("Sviluppatore nuovo per te"), tr("Installa solo se ti fidi di chi te l'ha dato")));
        }
        if self.exe {
            if self.modo == Modo::Avvia {
                rows.push((Sym::Download, th.accent, tr("È un programma di installazione"), tr("Quello che installa diventa un'app")));
            } else if let Some(c) = &self.cartella {
                let t = if self.modo == Modo::Solo { "Dentro c'è tutta la sua cartella" } else if self.file.is_some() { "Il programma di installazione non viene eseguito" } else { "Ecco che cosa ha installato" };
                rows.push((Sym::Folder, th.accent, tr(t), c.as_str()));
            }
            rows.push((Sym::Shield, ok, tr("Tutto in un file solo, nella sua sandbox"), tr("Vede solo i file che gli dai tu")));
        } else if a.site.is_some() {
            rows.push((Sym::Shield, ok, tr("Si apre nel Browser, con cookie e dati suoi"), tr("Dentro non c'è nessun programma")));
        } else if a.dev == [0; 32] {
            rows.push((Sym::Shield, ok, tr("Dentro c'è solo un gioco, nella sua sandbox"), tr("Nessun programma: lo esegue Haiku Studio")));
        } else {
            rows.push((Sym::Shield, ok, tr("Firmata, intera, nella sua sandbox"), dev.as_str()));
        }
        y = Self::card(p, cx, Rect::new(inner.x, y, inner.w, 0), &rows) + 14;
        if self.asks != 0 {
            let t = tr("Chiede di (tutto parte spento):");
            p.text_fit(inner.x + 2, y, th.fs_small, t, if self.asks & DELICATI != 0 { th.text } else { th.text2 }, inner.w, Weight::Regular);
            y += th.fs_small + 8;
            let n = self.asks.count_ones() as i32;
            // Se lo spazio è poco le righe si stringono, non spariscono.
            let rh = (th.fs + 20).min((by - 24 - y) / n).max(th.fs + 6);
            gruppo::riquadro(p, inner.x, y, inner.w, n, rh, th);
            for (i, b) in (0..32u16).filter(|b| self.asks >> b & 1 != 0).enumerate() {
                let row = Rect::new(inner.x, y + rh * i as i32, inner.w, rh);
                let c = if 1 << b & DELICATI != 0 { th.seal } else { th.accent };
                let v = Riga::new(crate::perms::names(1 << b).first().copied().unwrap_or(""), "").segno(Segno::Tessera(sym_of(1 << b), c)).fine(Fine::Posto(38));
                let c = gruppo::riga(p, cx.icons, row, &v, th);
                ui::toggle(p, c, self.allow >> b & 1 != 0, th);
                self.hits.area(row, PERMESSO + b);
            }
        }
        // In fondo: a destra Installa, a sinistra Apri senza installare; armati dopo una breve pausa.
        let avvia = self.modo == Modo::Avvia;
        let main = tr(if avvia { "Avvia" } else if self.gia.is_some() { "Apri" } else if self.prima.is_some() { "Aggiorna" } else { "Installa" });
        let mr = Rect::new(inner.r() - 130, by, 130, bh);
        self.bottone(p, th, mr, main);
        // «Senza installare» vuole un file da aprire.
        if self.gia.is_none() && self.file.is_some() {
            let w = (inner.w - 142).min(210);
            let (t, id) = if avvia { ("Installa così com'è", COMUNQUE) } else { ("Apri senza installare", APRI) };
            self.hits.button(p, th, Rect::new(mr.x - 12 - w, by, w, bh), tr(t), false, id);
        }
    }
    /// Invio = pulsante principale (se armato), Esc = Chiudi.
    fn key(&mut self, cx: &mut Ctx, k: crate::input::Key, m: Mods) -> bool {
        use crate::input::Key;
        let id = match (k, self.step) {
            (Key::Enter, Step::Cerca) => CERCA,
            (Key::Enter, Step::Scheda) => INSTALLA,
            (Key::Enter, Step::Fatto) => APRI,
            (Key::Enter, Step::Errore) | (Key::Esc, _) => CHIUDI,
            _ => return self.step == Step::Cerca && self.nome.key(k, m),
        };
        self.press(cx, id);
        true
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if self.step == Step::Scheda && self.gia.is_none() && self.posti[0].contains(x, y) {
            self.porta = Some((x, y, x, y));
        } else if let Some(id) = self.hits.at(x, y) {
            self.press(cx, id);
        }
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if let Some(p) = &mut self.porta {
            (p.2, p.3) = (x, y);
        }
    }
    /// L'icona lasciata su Applicazioni installa, altrove torna al suo posto.
    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if self.porta.take().is_some() && self.posti[1].inset(-12).contains(x, y) {
            self.press(cx, INSTALLA);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pacchetti::{prove::fai, sync};

    fn metti(fs: &mut Fs, b: Vec<u8>) -> Installer {
        let f = fs.add(fs.downloads, "p.hpk", Kind::Office(b), 0, 0);
        assert_eq!(app_for_file(&fs.node(f).kind, "p.hpk"), AppKind::Installer);
        Installer::new(fs, Some(f))
    }

    #[test]
    fn installa_in_applicazioni_con_i_permessi_scelti() {
        let mut fs = Fs::new();
        let b = fai("org.prova.note", "Notes", "1.0.0", "caps = [\"input\", \"net\", \"camera\"]", 2);
        let mut w = metti(&mut fs, b.clone());
        assert_eq!((w.step, w.asks), (Step::Scheda, Caps::NET.bits() | Caps::CAMERA.bits()));
        w.allow = Caps::NET.bits();
        w.run(&mut fs, 5);
        assert_eq!(w.step, Step::Fatto, "{}", w.msg);
        sync(&mut fs);
        assert!(fs.resolve(crate::fs::ROOT, "/Applications/Notes.hpk").is_some_and(|f| pacchetti::di(&fs, f).is_some()));
        assert_eq!(crate::perms::get("org.prova.note"), (Caps::NET.bits() | Caps::CAMERA.bits(), Caps::NET.bits()));
        // Seconda volta: è già lì, si apre quella.
        let w = metti(&mut fs, b);
        assert_eq!((w.step, w.gia.is_some(), w.allow), (Step::Scheda, true, Caps::NET.bits()));
    }

    #[test]
    fn aggiornamento_e_sviluppatore_conosciuto() {
        let mut fs = Fs::new();
        let caps = "caps = [\"net\", \"audio\"]";
        let mut w = metti(&mut fs, fai("org.a.uno", "Uno", "1.0.0", caps, 2));
        assert_eq!((w.note, w.prima.is_none()), (0, true));
        w.allow = Caps::NET.bits();
        w.run(&mut fs, 1);
        sync(&mut fs);
        // Stesso sviluppatore, altra app: conosciuto.
        assert_eq!(metti(&mut fs, fai("org.a.due", "Due", "1.0.0", caps, 2)).note, 1);
        // Aggiornamento: versione di prima, permessi già concessi accesi.
        let w = metti(&mut fs, fai("org.a.uno", "Uno", "1.1.0", caps, 2));
        assert_eq!((w.step, w.prima.as_deref(), w.allow, w.note), (Step::Scheda, Some("1.0.0"), Caps::NET.bits(), 1));
        // Stesso id da un altro sviluppatore: fermato subito.
        assert_eq!(metti(&mut fs, fai("org.a.uno", "Uno", "9.0.0", caps, 5)).step, Step::Errore);
    }

    #[test]
    fn pacchetto_rotto_o_non_autorizzato() {
        let mut fs = Fs::new();
        let mut b = fai("org.r.uno", "Rotta", "1.0.0", "", 2);
        let n = b.len();
        b[n - 200] ^= 1;
        assert_eq!(metti(&mut fs, b).step, Step::Errore);
        assert_eq!(metti(&mut fs, Vec::new()).step, Step::Errore);
        let altro = haiku_pkg::pack("id = \"a.b\"\nname = \"X\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"x\"\n", &[("x", b"x", 0)], &[3; 32], &[0; 64]).unwrap();
        assert_eq!(metti(&mut fs, altro).msg, pacchetti::perche(haiku_pkg::Error::Chain));
    }
}
