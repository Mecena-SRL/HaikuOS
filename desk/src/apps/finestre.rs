//! Le finestre di un programma ospitato (`linux::Run`, Windows e Linux): il programma è uno, e ogni sua finestra
//! è un foglio della scrivania. Il contenuto lo disegna lui (`haiku_cushion::screen`); titolo, posto, misura e
//! chiusura sono quelli di sempre. I menu e gli elenchi che si aprono stanno sopra la finestra che li ha aperti.
use super::files::{Files, Filo, Scelto};
use crate::app::*;
use crate::fs::{Fs, Id, Kind, ROOT};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::linux::Run;
use crate::paint::{Bitmap, Painter};
use crate::suono::{Cosa, Voce};
use crate::text::Weight;
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use haiku_cushion::screen::{Event, Head, Item, Window, MENU_NONE};

/// Misura di un foglio finché il programma non dice la sua.
const PRIMA: (i32, i32) = (640, 480);

/// Quello che scrivono i tasti di una tastiera italiana, col codice che Windows dà a ognuno.
const TASTI: [(&str, u8); 22] = [
    ("1!", 0x31), ("2\"", 0x32), ("3£", 0x33), ("4$", 0x34), ("5%€", 0x35), ("6&", 0x36), ("7/", 0x37), ("8(", 0x38), ("9)", 0x39), ("0=", 0x30), (" ", 0x20),
    ("èé[{", 0xBA), ("+*]}", 0xBB), (",;", 0xBC), ("-_", 0xBD), (".:", 0xBE), ("ù§", 0xBF), ("òç@", 0xC0), ("'?", 0xDB), ("\\|", 0xDC), ("ì^", 0xDD), ("à°#", 0xDE),
];

/// Il numero della prima voce di menu di un programma: sotto ci sono quelle del sistema.
const VOCI: u16 = 4096;
/// Le risposte alla domanda sulla rete.
const CONSENTI: u16 = VOCI;
const NEGA: u16 = VOCI - 1;
/// E quelli della fascia di un indirizzo da aprire.
const APRI: u16 = VOCI - 2;
const LASCIA: u16 = VOCI - 3;

/// Le voci da `da` in poi, più dentro del livello `sopra`, come le vuole il sistema: i menu dentro ai menu sono in fila
/// («Esporta › PNG»).
fn voci(v: &[Item], da: usize, sopra: i32) -> Vec<MenuItem> {
    let mut rami: Vec<(&str, bool)> = Vec::new();
    let mut r = Vec::new();
    for (i, x) in v.iter().enumerate().skip(da).take_while(|x| x.1.level as i32 > sopra) {
        rami.truncate((x.level as i32 - sopra - 1) as usize);
        let on = x.enabled && rami.iter().all(|r| r.1);
        if x.sub {
            rami.push((&x.label, on));
        } else if !x.line {
            let label = rami.iter().map(|r| r.0).chain([x.label.as_str()]).collect::<Vec<_>>().join(" › ");
            // «Ctrl+N» si scrive «Ctrl N», e «Ctrl++» «Ctrl +».
            let (tasti, piu) = x.key.split_at(x.key.len() - x.key.ends_with('+') as usize);
            let key = tasti.replace("Shift", crate::lang::say("Maiusc", "Shift")).replace('+', " ") + piu;
            r.push(MenuItem { label, key: super::iso::intern(&key), id: VOCI + i as u16 + 1, enabled: on, checked: x.checked, ..MenuItem::sep() });
        } else if rami.is_empty() || v[i - 1].level >= x.level && v.get(i + 1).is_some_and(|n| n.level >= x.level) {
            // Un filo dentro un altro menu, fra due delle sue voci.
            r.push(MenuItem::sep());
        }
    }
    r
}

/// La misura che si dice a una finestra che ha posto `r` e non vuole scendere sotto `least`: se non ci sta è più grande, della
/// stessa forma di `r`, e la si mostra in piccolo. Così non ne resta mai fuori un pezzo.
fn vuole(r: Rect, least: (i32, i32)) -> (i32, i32) {
    let k = (least.0 * 1024 / r.w.max(1)).max(least.1 * 1024 / r.h.max(1));
    if k <= 1024 && least.0 <= r.w && least.1 <= r.h { (r.w, r.h) } else { ((r.w * (k + 1) / 1024).max(least.0), (r.h * (k + 1) / 1024).max(least.1)) }
}

struct Programma {
    n: u8,
    dati: Vec<Id>,
    /// Riaperto mentre gira, coi file da aprire: glieli porta un altro avvio, dentro la stessa app.
    altri: Option<Vec<Id>>,
    /// Quello che la persona ha scritto nel Terminale dopo il suo nome, per il prossimo avvio.
    parole: Vec<String>,
    run: Option<Run>,
    /// Le finestre che hanno già il loro foglio.
    prese: Vec<u32>,
    /// Il fotogramma dell'ultimo turno: i fogli sono tanti, il turno uno.
    ora: Option<u32>,
    /// Da quando non ha finestre, e se ne ha mai avuta una.
    senza: u32,
    vista: bool,
    /// La sua finestra col fuoco (0: nessuna).
    davanti: u32,
    /// Dove la persona ha scelto l'ultimo file per lui.
    cartella: Option<Id>,
    /// Ha finito: se qualcosa non va, che cosa.
    fine: Option<String>,
    /// Era un programma di installazione: l'app che ha lasciato, o perché non si può fare.
    lasciata: Option<Result<Vec<u8>, String>>,
    /// La sua voce nel motore del suono, e quanti fotogrammi le ha dato.
    voce: Option<Box<dyn Voce>>,
    dati_voce: u64,
    /// I tasti che il programma sa premuti, coi modificatori (`App::su`).
    giu: Vec<u8>,
    modi: Mods,
}

/// Chi è fatto con Chromium (Chrome, Edge, WhatsApp): senza la sua sandbox (c'è la nostra) e senza l'avviso che lo dice
/// (`--test-type`), disegnato dal processore dentro il processo che ha la finestra; e i suoi processi si aspettano a
/// vicenda anche su un computer lento.
const CROMO: &str = "--no-sandbox --test-type --disable-gpu --disable-software-rasterizer --in-process-gpu --disable-crashpad-for-testing --ipc-connection-timeout=300 --no-first-run --no-default-browser-check";
/// Chrome o Edge.
fn cromo(entry: &str) -> bool {
    ["chrome.exe", "msedge.exe"].iter().any(|e| entry.ends_with(e))
}

impl Programma {
    fn turno(&mut self, cx: &mut Ctx) {
        let prima = self.ora.replace(cx.now_ms).unwrap_or(cx.now_ms.wrapping_sub(1));
        if self.fine.is_some() || prima == cx.now_ms {
            return;
        }
        if self.run.is_none() {
            self.senza = cx.now_ms;
            match self.avvia(cx) {
                Ok(r) => self.run = Some(r),
                Err(e) => self.fine = Some(e),
            }
        }
        if let Some((altri, a)) = self.altri.take().zip(crate::pacchetti::app(self.n)) {
            let (args, altri) = self.argomenti(cx.fs, &a.entry, altri);
            // Se non parte, l'app resta com'è: il file si può sempre aprire da lì.
            let _ = self.run.as_mut().map(|r| r.ancora(cx.fs, &a.entry, &altri, &args));
        }
        let Some(r) = &mut self.run else { return };
        let s = r.screen();
        s.size = (cx.screen.0 as u16, cx.screen.1 as u16);
        // Gli appunti sono suoi solo mentre è davanti: da dietro non li legge e non li cambia.
        if self.davanti != 0 && s.clip != *cx.clip {
            s.clip.clone_from(cx.clip);
        }
        r.davanti = self.davanti != 0;
        r.step(cx.fs, 10_000_000);
        self.suona(cx.now_ms.wrapping_sub(prima));
        let Some(r) = &mut self.run else { return };
        let s = r.screen();
        if core::mem::take(&mut s.copied) && self.davanti != 0 {
            cx.clip.clone_from(&s.clip);
        }
        // Quello che scrive non lo legge nessuno; degli errori si tiene il fondo, per dire com'è finita.
        r.out.clear();
        let via = r.err.len().saturating_sub(2000);
        r.err.drain(..via);
        let Some(c) = r.code() else { return };
        let e: String = String::from_utf8_lossy(&r.err).trim().into();
        self.fine = Some(match (c, self.prese.is_empty()) {
            // A chi installa può mancare un pezzo anche se dice che è andata bene: può essersi fermato un programma che ha chiamato.
            (0, _) if !(r.installa && e.contains("HaikuOS")) => String::new(),
            (_, true) if r.err.is_empty() => format!("{} ({c})", crate::lang::tr("È finito senza aprire finestre")),
            _ => e,
        });
        if r.installa {
            self.lasciata = crate::exe::raccolta(r);
            // Che cosa ne è venuto lo dice la scheda.
            if self.lasciata.is_some() { self.fine = Some(String::new()); }
        }
        self.run = None;
    }

    /// I suoni del programma, al motore del sistema. Senza una scheda passano muti, ma al loro tempo: c'è chi ci si regola.
    fn suona(&mut self, dt: u32) {
        let Some(s) = self.run.as_mut().and_then(|r| r.screen().sound.as_mut()) else { return };
        let rate = s.rate as u64;
        if core::mem::take(&mut s.fresh) {
            (self.voce, self.dati_voce) = (crate::suono::apri(Cosa::Campioni(s.rate, 2)), 0);
        }
        let pronti = s.q.len() / 2;
        if let Some(v) = &mut self.voce {
            let n = v.posto().min(pronti);
            v.scrivi(&s.q[..n * 2]);
            s.q.drain(..n * 2);
            v.suona(true);
            self.dati_voce += n as u64;
            s.late = if v.vuota() { 0 } else { self.dati_voce.saturating_sub(v.ms() as u64 * rate / 1000) };
        } else {
            s.q.drain(..pronti.min((dt.min(500) as u64 * rate / 1000) as usize) * 2);
        }
    }

    /// Quello che si scrive per avviare `entry` coi file `dati` e con le `parole`, e tutti i file che deve vedere.
    fn argomenti(&mut self, fs: &Fs, entry: &str, mut dati: Vec<Id>) -> (Vec<String>, Vec<Id>) {
        // Un programma Windows vuole i percorsi scritti a modo suo: `/Users/…` per VLC è una cartella dentro la sua.
        let windows = crate::pacchetti::origine(self.n) == haiku_pkg::Origin::Windows;
        let nome = |i: Id| if windows { format!("C:{}", fs.path(i).replace('/', "\\")) } else { fs.path(i) };
        let mut args: Vec<String> = entry.rsplit('/').next().map(Into::into).into_iter().chain(dati.iter().map(|&i| nome(i))).collect();
        for p in core::mem::take(&mut self.parole) {
            let file = fs.resolve(ROOT, &p).filter(|_| p.starts_with('/'));
            dati.extend(file);
            args.push(file.map_or(p, nome));
        }
        if cromo(entry) {
            let sito = crate::pacchetti::app(self.n).and_then(|a| a.site).map(|s| format!("--app={s}"));
            args.splice(1..1, CROMO.split(' ').map(Into::into).chain(sito));
        }
        (args, dati)
    }

    fn avvia(&mut self, cx: &mut Ctx) -> Result<Run, String> {
        let a = crate::pacchetti::app(self.n).ok_or("L'app non c'è più.")?;
        let origine = crate::pacchetti::origine(self.n);
        let windows = origine == haiku_pkg::Origin::Windows;
        let (args, dati) = self.argomenti(cx.fs, &a.entry, self.dati.clone());
        let casa = crate::linux::CASA;
        let mut env = super::sh::ambiente(cx.fs, casa, casa);
        if matches!(origine, haiku_pkg::Origin::Linux | haiku_pkg::Origin::Mac) {
            // `udev` non c'è: i controller di gioco SDL li cerca da sé in `/dev/input`.
            env.extend([("XDG_RUNTIME_DIR", crate::linux::CORSA), ("WAYLAND_DISPLAY", "wayland-0"), ("SDL_JOYSTICK_DISABLE_UDEV", "1")].map(|(k, v)| (k.into(), v.into())));
        }
        if windows {
            // Finché non c'è il 3D, i giochi con SDL disegnano da sé anche se chiedono la scheda video.
            env.push(("SDL_RENDER_DRIVER".into(), "software".into()));
        }
        if origine == haiku_pkg::Origin::Mac {
            // I programmi con Qt hanno due vesti: questa è piatta e prende i colori del sistema. Quelli di Windows chiedono a `theme.rs`.
            env.push(("QT_STYLE_OVERRIDE".into(), "Fusion".into()));
        }
        // Un programma Windows parte dalla sua cartella: c'è chi cerca lì i suoi file.
        let qui = if windows { format!("/{}", a.entry.rsplit_once('/').map_or("", |p| p.0)) } else { casa.into() };
        env.retain(|e| e.0 != "LANG");
        env.push(("LANG".into(), crate::lang::say("it_IT.UTF-8", "en_US.UTF-8").into()));
        let mut r = Run::app(cx.fs, self.n, &a.entry, &dati, &args, &env, &qui, None, Some(Vec::new()))?;
        if !windows || cromo(&a.entry) {
            r.scarica();
        }
        Ok(r)
    }

    fn tasto(&mut self, id: u32, code: u8, char: u32, down: bool, m: Mods) {
        self.manda(id, Event::Key { code, char, down, mods: m.shift as u8 | (m.ctrl as u8) << 1 | (m.alt as u8) << 2 });
    }

    /// Maiusc e Ctrl sono tasti anche loro (Alt no: apre i menu).
    fn modifica(&mut self, id: u32, m: Mods) {
        let prima = core::mem::replace(&mut self.modi, m);
        for (code, era, e) in [(16, prima.shift, m.shift), (17, prima.ctrl, m.ctrl)] {
            if era != e {
                self.tasto(id, code, 0, e, m);
            }
        }
    }

    /// Niente è più premuto: la finestra non è più davanti.
    fn lascia(&mut self, id: u32) {
        core::mem::take(&mut self.giu).into_iter().for_each(|c| self.tasto(id, c, 0, false, Mods::NONE));
        self.modifica(id, Mods::NONE);
    }

    fn finestra(&mut self, id: u32) -> Option<&mut Window> {
        self.run.as_mut()?.screen().get(id)
    }

    fn manda(&mut self, id: u32, e: Event) {
        if let Some(r) = &mut self.run {
            r.screen().send(id, e);
        }
    }

    /// La persona ha scelto (o no) i file per la finestra `id`: adesso il programma li vede.
    fn risponde(&mut self, fs: &mut Fs, id: u32, f: &Filo) {
        let Some(r) = &mut self.run else { return };
        let v: Vec<String> = match &f.scelto {
            Some(Scelto::File(v)) => v.iter().filter_map(|&i| {
                self.cartella = Some(if fs.get(i)?.is_dir() { i } else { fs.node(i).parent });
                Some(r.mostra(fs, i))
            }).collect(),
            Some(Scelto::Nuovo(d, n)) if fs.exists(*d) => {
                self.cartella = Some(*d);
                [r.concede(fs, *d, n)].into()
            }
            _ => Vec::new(),
        };
        let e = Event::Picked { n: v.len() as u16, kind: f.tipo as u16 };
        r.screen().picked = v;
        self.manda(id, e);
    }

    /// Un evento come `e` che il programma non ha ancora preso.
    fn aspetta(&mut self, id: u32, e: Event) -> bool {
        self.run.as_mut().is_some_and(|r| r.screen().waiting(id, e))
    }

    /// Menu ed elenchi aperti sopra la finestra `id`, dal più vecchio, coi loro riquadri visti da lei.
    fn sopra(&mut self, id: u32) -> Vec<(u32, Rect)> {
        let Some(r) = &mut self.run else { return Vec::new() };
        let v = &r.screen().windows;
        let di = |i: u32| v.iter().find(|w| w.id == i);
        let Some(io) = di(id) else { return Vec::new() };
        // Un sottomenu è del menu che lo apre: si risale fino alla finestra.
        let di_chi = |w: &Window| (0..8).fold(w.owner, |o, _| di(o).filter(|p| p.popup).map_or(o, |p| p.owner));
        v.iter().filter(|w| w.popup && w.w > 0 && di_chi(w) == id).map(|w| (w.id, Rect::new(w.x - io.x, w.y - io.y, w.w, w.h))).collect()
    }
}

/// Un programma ha stampato: le pagine sono un PDF in Documenti, che si apre in Anteprima con la domanda di Ctrl+P.
fn stampato(cx: &mut Ctx, nome: &str, pdf: Vec<u8>) {
    // Spesso è il percorso del documento, o ha già la sua finale.
    let nome = nome.rsplit(['/', '\\']).next().unwrap_or("").replace(|c: char| c.is_control() || c == ':', " ");
    let nome: String = nome.rsplit_once('.').map_or(&nome[..], |n| if n.1.len() < 5 { n.0 } else { &nome }).trim().chars().take(80).collect();
    let nome = cx.fs.free_name(cx.fs.docs, &format!("{}.pdf", if nome.is_empty() { crate::lang::tr("Stampa") } else { &nome }));
    if cx.office_store.is_some_and(|scrivi| !scrivi(&nome, &pdf, false)) {
        cx.reqs.push(Req::Eco(crate::lang::tr("Impossibile scrivere il file esportato su disco.").into()));
        return;
    }
    let n = pdf.len() as u64;
    let id = cx.fs.add(cx.fs.docs, &nome, Kind::Office(pdf), n, cx.now_min);
    cx.reqs.push(Req::Stampa(id));
}

pub struct Finestra {
    g: Rc<RefCell<Programma>>,
    /// La finestra del programma; 0 finché non ce n'è una.
    id: u32,
    /// Dove sta il contenuto, dall'ultimo disegno, e lo schermo sotto la barra.
    r: Rect,
    schermo: Rect,
    /// Dove si vede la finestra del programma: in `r` com'è, o in piccolo se vuole tutto lo schermo e la persona no.
    q: Rect,
    /// La misura detta al programma, e quella che aveva all'ultimo giro.
    detta: (i32, i32),
    sua: (i32, i32),
    fuoco: bool,
    /// Il puntatore, com'è stato detto al programma: finestra e punto.
    dove: (u32, i32, i32),
    /// La finestra su cui è giù il tasto del mouse.
    preso: Option<u32>,
    /// Quante volte ha disegnato, all'ultimo giro.
    visto: u32,
    chiede: Vec<Chiede>,
    /// Il programma ha aperto un menu e aspetta la scelta; vero da quando si vede.
    menu: Option<bool>,
    /// La finestra di File in cui la persona sceglie quello che il programma ha chiesto.
    scelta: Option<(u32, Rc<RefCell<Filo>>)>,
    /// Il titolo che si disegna da sé è salito nel nostro (`App::riga_su`).
    su: bool,
    /// Il programma ha voluto tutto lo schermo.
    intero: bool,
}

impl Finestra {
    /// Il primo foglio dell'app installata `n`, coi file `dati`: il programma parte al primo giro.
    pub fn app(n: u8, dati: Vec<Id>) -> Finestra {
        Finestra::nuova(Rc::new(RefCell::new(Programma { n, dati, altri: None, parole: Vec::new(), run: None, prese: Vec::new(), ora: None, senza: 0, vista: false, davanti: 0, cartella: None, fine: None, lasciata: None, voce: None, dati_voce: 0, giu: Vec::new(), modi: Mods::NONE })))
    }

    fn nuova(g: Rc<RefCell<Programma>>) -> Finestra {
        Finestra { g, id: 0, r: Rect::default(), schermo: Rect::default(), q: Rect::default(), detta: (0, 0), sua: (0, 0), fuoco: false, dove: (0, 0, 0), preso: None, visto: 0, chiede: Vec::new(), menu: None, scelta: None, su: false, intero: false }
    }

    /// Il file che il programma chiede, e la risposta della persona. Un foglio vuoto risponde a chi non ha finestre, o l'ha appena chiusa.
    fn sceglie(&mut self, cx: &mut Ctx) {
        let mut g = self.g.borrow_mut();
        let mia = |s: &mut haiku_cushion::screen::Screen, id: u32| if self.id == 0 { s.get(id).is_none() } else { id == self.id };
        if let Some((id, q)) = g.run.as_mut().map(|r| r.screen()).and_then(|s| s.pick.take().and_then(|p| if mia(s, p.0) { Some(p) } else { s.pick = Some(p); None })) {
            // La cartella che dice lui vale solo se è una di quelle della persona.
            let sua = cx.fs.resolve(ROOT, &q.dir).filter(|&d| !q.dir.is_empty() && cx.fs.node(d).is_dir() && cx.fs.is_within(d, cx.fs.home));
            let dir = sua.or(g.cartella.filter(|&d| cx.fs.exists(d))).unwrap_or(cx.fs.docs);
            let (f, filo) = Files::scegli(AppKind::Pkg(g.n), q, dir, cx.fs);
            self.scelta = Some((id, filo));
            self.chiede.push(Chiede::Apri(Box::new(f)));
        }
        if let Some((id, f)) = self.scelta.take_if(|f| Rc::strong_count(&f.1) == 1 || f.1.borrow().scelto.is_some()) {
            g.risponde(cx.fs, id, &f.borrow());
        }
    }

    /// Quello che il programma scrive nel suo titolo senza il nome dell'app, e se ce l'aveva messo.
    fn titolo(&self) -> (String, bool) {
        let nome = self.kind().name();
        let mut g = self.g.borrow_mut();
        let n = g.n;
        // Con le sue linguette nella nostra barra, il documento lo dicono loro.
        let t = g.finestra(self.id).filter(|w| w.head.as_ref().is_none_or(|h| h.from == h.to || !h.tabs.is_empty())).map_or("", |w| &w.title);
        // Un sito che non si è ancora dato un titolo mette il suo indirizzo.
        let indirizzo = |s: String| s.strip_prefix("https://").is_some_and(|s| t.starts_with(s.trim_end_matches('/')));
        let t = if t.contains('.') && crate::pacchetti::app(n).and_then(|a| a.site).is_some_and(indirizzo) { "" } else { t };
        // «Programma - [documento]» o «documento - Programma».
        let doc = |t: &str| t.strip_prefix('[').and_then(|t| t.strip_suffix(']')).map(String::from);
        if let Some(t) = t.strip_prefix(nome).and_then(|t| doc(t.strip_prefix(" - ")?)) { return (t, true) }
        t.strip_suffix(nome).and_then(|t| t.strip_suffix(" - ")).map_or((t.into(), false), |t| (doc(t).unwrap_or_else(|| t.into()), true))
    }

    fn prendi(&mut self, w: (u32, i32, i32)) {
        (self.id, self.sua, self.detta) = (w.0, (w.1, w.2), (w.1, w.2));
        // Quella di prima aveva tutto lo schermo: se ne esce, e poi si prende la misura di questa.
        if core::mem::take(&mut self.intero) {
            self.chiede.push(Chiede::Intero(false));
        }
        self.chiede.push(Chiede::Misura(w.1, w.2, true));
    }

    /// I menu e gli elenchi aperti, dove stanno sulla scrivania: sempre dentro lo schermo, e mai sopra la barra del
    /// sistema, che nessun programma può coprire o imitare.
    fn aperti(&self) -> Vec<(u32, Rect)> {
        let mut v = self.g.borrow_mut().sopra(self.id);
        let (q, (w, h)) = (self.q, self.sua);
        for (_, s) in &mut v {
            if q.w > 0 && w > 0 && h > 0 && (q.w, q.h) != (w, h) {
                (s.x, s.y) = (q.x - self.r.x + s.x * q.w / w, q.y - self.r.y + s.y * q.h / h);
            }
            s.x = (self.r.x + s.x).min(self.schermo.r() - s.w).max(self.schermo.x);
            s.y = (self.r.y + s.y).min(self.schermo.b() - s.h).max(self.schermo.y);
        }
        v
    }

    fn fuoco(&mut self, on: bool) {
        if core::mem::replace(&mut self.fuoco, on) != on {
            let mut g = self.g.borrow_mut();
            if !on {
                g.lascia(self.id);
            }
            g.manda(self.id, Event::Focus(on));
            if on {
                g.manda(self.id, Event::Menu(0));
                self.scelta.iter().for_each(|f| f.1.borrow_mut().davanti = true);
            }
            g.davanti = if on { self.id } else if g.davanti == self.id { 0 } else { g.davanti };
        }
    }

    /// La finestra del programma in (x, y) della scrivania, col punto visto da lei.
    fn sotto(&self, x: i32, y: i32) -> (u32, i32, i32) {
        let v = self.aperti();
        let su = match self.preso {
            Some(p) => v.iter().find(|s| s.0 == p),
            None => v.iter().rev().find(|s| s.1.contains(x, y)),
        };
        let (q, (w, h)) = (self.q, self.sua);
        let in_q = |v: i32, da: i32, lungo: i32, tutto: i32| if lungo == tutto || lungo < 1 { v - da } else { (v - da) * tutto / lungo };
        su.map_or((self.id, in_q(x, q.x, q.w, w), in_q(y, q.y, q.h, h)), |s| (s.0, x - s.1.x, y - s.1.y))
    }

    /// La riga che il programma si disegna al posto del titolo (`screen::Window::head`), e il colore del suo fondo.
    fn testata(&self) -> Option<(Head, u32)> {
        let mut g = self.g.borrow_mut();
        let w = g.finestra(self.id)?;
        let v = w.head.clone().filter(|v| v.keys < w.w && v.high < w.h)?;
        // Il fondo si vede fra le linguette e i tasti, o prima delle linguette.
        let x = if v.to + 2 < v.keys { v.keys - 2 } else { (v.from - 2).max(0) };
        let c = w.px[(v.high / 2 * w.w + x) as usize];
        Some((v, c))
    }

    fn dipingi(&self, p: &mut Painter, id: u32, r: Rect, rad: i32) {
        if let Some(w) = self.g.borrow_mut().finestra(id) {
            p.image(&Bitmap { w: w.w, h: w.h, px: w.px.clone() }, r, rad);
        }
    }

    fn muovi(&mut self, x: i32, y: i32) {
        let d = self.sotto(x, y);
        if core::mem::replace(&mut self.dove, d) != d {
            self.g.borrow_mut().manda(d.0, Event::Move { x: d.1, y: d.2 });
        }
    }

    fn clic(&mut self, x: i32, y: i32, which: u8, down: bool) {
        self.muovi(x, y);
        let (id, x, y) = self.dove;
        self.g.borrow_mut().manda(id, Event::Button { x, y, which, down });
    }

    /// Che cosa dire quando non c'è niente da mostrare.
    fn testo(&self, ora: u32) -> String {
        let g = self.g.borrow();
        let tr = crate::lang::tr;
        match &g.fine {
            Some(e) if !e.is_empty() => format!("{}\n{}", tr("Il programma si è fermato."), tr(e)),
            None if self.scelta.is_none() && g.run.as_ref().is_some_and(|r| !r.asks_net()) => match (g.vista, ora.wrapping_sub(g.senza)) {
                // Un programma grande su un computer lento ci mette un po'.
                (false, 800..90_000) => tr("Si sta aprendo…").into(),
                (_, 3000..) => tr("È aperto, ma non ha finestre. Chiudendo questa si ferma.").into(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }
}

/// Il codice di Windows e il carattere di un tasto.
fn tasto(k: Key, m: Mods) -> (u8, u32) {
    match k {
        Key::Char(c) => {
            let su = c.to_ascii_uppercase();
            let code = if su.is_ascii_uppercase() { su as u8 } else { TASTI.iter().find(|t| t.0.contains(c)).map_or(0, |t| t.1) };
            // Ctrl con una lettera scrive i caratteri da 1 a 26, con altro niente.
            (code, if !m.ctrl { c as u32 } else if su.is_ascii_uppercase() { su as u32 & 31 } else { 0 })
        }
        // Il sistema li tiene per sé: non arrivano.
        Key::Suono(_) => (0, 0),
        Key::Enter => (13, 13),
        Key::Esc => (27, 27),
        Key::Tab => (9, 9),
        Key::Backspace => (8, 8),
        Key::Delete => (0x2E, 0),
        Key::Up => (0x26, 0),
        Key::Down => (0x28, 0),
        Key::Left => (0x25, 0),
        Key::Right => (0x27, 0),
        Key::Home => (0x24, 0),
        Key::End => (0x23, 0),
        Key::PgUp => (0x21, 0),
        Key::PgDn => (0x22, 0),
        Key::F(n) => (0x6F + n, 0),
        Key::Print => (0x2C, 0),
        Key::Menu => (0x5D, 0),
    }
}

impl App for Finestra {
    fn kind(&self) -> AppKind {
        AppKind::Pkg(self.g.borrow().n)
    }
    fn guscio(&self) -> crate::app::Guscio {
        crate::app::Guscio::Di(crate::pacchetti::origine_nome(crate::pacchetti::origine(self.g.borrow().n)).unwrap_or("Linux"))
    }
    fn peso(&self) -> Option<(u64, u64)> {
        self.g.borrow().run.as_ref().map(Run::peso)
    }
    fn title(&self, _fs: &Fs) -> String {
        let t = self.titolo().0;
        if t.is_empty() { self.kind().name().into() } else { t }
    }
    fn solo_titolo(&self) -> bool {
        self.id != 0 && !self.titolo().1
    }
    fn size(&self) -> (i32, i32) {
        if self.id == 0 { PRIMA } else { self.sua }
    }
    fn min_size(&self) -> (i32, i32) {
        let l = self.g.borrow_mut().finestra(self.id).map_or((0, 0), |w| w.least);
        (l.0.max(160), l.1.max(80))
    }
    fn rigida(&self) -> bool {
        self.g.borrow_mut().finestra(self.id).is_some_and(|w| !w.sizable && !w.full)
    }
    fn typing(&self) -> bool {
        true
    }
    /// Le scorciatoie sono sue, come su Windows; Super, Alt e F11 (schermo intero) restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        self.id != 0 && !m.sup && !m.alt && (m.ctrl || matches!(k, Key::F(n) if n != 11))
    }
    fn chiede(&mut self) -> Option<Chiede> {
        if !self.chiede.is_empty() {
            return Some(self.chiede.remove(0));
        }
        // Senza finestra il foglio se ne va, ma l'ultimo resta finché il programma gira (chiuderlo lo ferma) o se
        // c'è da dire com'è finita.
        (self.id == 0 && (Rc::strong_count(&self.g) > 1 || self.g.borrow().fine.as_ref().is_some_and(|f| f.is_empty()))).then_some(Chiede::Chiudi)
    }
    /// Vuole la rete per la prima volta, e resta fermo finché la persona non decide; o vuole aprire un indirizzo nel
    /// Browser, che è rete anche quella: si chiede ogni volta.
    fn fascia(&self, fs: &Fs) -> Option<Fascia> {
        let nome = self.kind().name();
        let mut g = self.g.borrow_mut();
        let r = g.run.as_mut()?;
        let (sym, testo, verbo, chiudi) = if r.asks_net() {
            (Sym::Wifi, crate::lang::tr("vuole usare la rete.").into(), ("Consenti", CONSENTI), NEGA)
        } else {
            let l = r.screen().link.clone()?;
            // Dei file, solo quelli della persona.
            let cosa = if l.starts_with('/') { &fs.node(r.vero(fs, &l)?).name } else { l.split('/').nth(2).and_then(|s| s.rsplit('@').next()).unwrap_or("") };
            (if l.starts_with('/') { Sym::Doc } else { Sym::Wifi }, format!("{} {cosa}.", crate::lang::tr("vuole aprire")), ("Apri", APRI), LASCIA)
        };
        Some(Fascia {
            sym,
            testo: format!("«{nome}» {testo}"),
            avviso: false,
            verbo: Some((verbo.0.into(), verbo.1, crate::ui::Peso::Principale)),
            chiudi: Some(chiudi),
        })
    }
    /// Decide il programma, che magari chiede di salvare. Se non risponde neanche alla seconda volta si ferma.
    fn chiudi(&mut self) -> bool {
        let mut g = self.g.borrow_mut();
        if g.finestra(self.id).is_none() {
            return true;
        }
        let muto = g.aspetta(self.id, Event::Close);
        if muto {
            (g.run, g.fine) = (None, Some(String::new()));
        }
        g.manda(self.id, Event::Close);
        muto
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let mut g = self.g.borrow_mut();
        g.turno(cx);
        if let Some((nome, pdf)) = g.run.as_mut().and_then(|r| r.screen().print.take()) {
            stampato(cx, &nome, pdf);
        }
        if let Some(b) = g.lasciata.take() {
            self.chiede.push(Chiede::Apri(Box::new(super::installer::Installer::pronto(cx.fs, b))));
        }
        // Le finestre nuove: la prima in questo foglio, se è vuoto, le altre in fogli loro.
        let nuove: Vec<_> = g.run.as_mut().map_or(Vec::new(), |r| r.screen().windows.iter().filter(|w| !w.popup).map(|w| (w.id, w.w, w.h)).collect());
        g.prese.retain(|p| nuove.iter().any(|n| n.0 == *p));
        let nuove: Vec<_> = nuove.into_iter().filter(|n| !g.prese.contains(&n.0)).collect();
        g.prese.extend(nuove.iter().map(|n| n.0));
        g.vista |= !nuove.is_empty();
        if self.id != 0 && g.finestra(self.id).is_none() {
            // Il fuoco era suo: quella che prende il suo posto in questo foglio lo deve ancora sapere.
            (self.id, self.fuoco, g.senza) = (0, false, cx.now_ms);
        }
        drop(g);
        for n in nuove {
            if self.id == 0 {
                self.prendi(n);
                continue;
            }
            let mut f = Finestra::nuova(self.g.clone());
            f.prendi(n);
            self.chiede.push(Chiede::Apri(Box::new(f)));
        }
        if self.id == 0 {
            self.sceglie(cx);
            let t = self.testo(cx.now_ms).len() as u32;
            return core::mem::replace(&mut self.visto, t) != t;
        }
        let mut g = self.g.borrow_mut();
        let sopra: Vec<u32> = g.sopra(self.id).iter().map(|s| s.0).collect();
        let visto = sopra.iter().filter_map(|&s| g.finestra(s).map(|w| w.shown.wrapping_mul(31).wrapping_add(s))).fold(0, u32::wrapping_add);
        let ferma = !g.aspetta(self.id, Event::Size { w: 0, h: 0 });
        let Some(w) = g.finestra(self.id) else { return false };
        // Ha cambiato misura da sé: il foglio la segue, quando non ne ha una nostra ancora da prendere.
        let misura = (w.w, w.h);
        if core::mem::replace(&mut self.intero, w.full) != w.full {
            self.chiede.push(Chiede::Intero(w.full));
        }
        if core::mem::replace(&mut self.sua, misura) != misura && misura != self.detta && ferma && !w.full {
            self.detta = misura;
            self.chiede.push(Chiede::Misura(w.w, w.h, false));
        }
        let visto = visto.wrapping_add(w.shown);
        if let Some(f) = g.run.as_mut().map(|r| &mut r.screen().front).filter(|f| **f == self.id) {
            *f = 0;
            // Solo al posto di un'altra sua: mentre la persona usa altro, un programma non si mette davanti.
            if g.davanti != 0 {
                self.chiede.push(Chiede::Davanti);
            }
        }
        if let Some((_, su)) = g.run.as_mut().and_then(|r| r.screen().zoom.take_if(|z| z.0 == self.id)) {
            self.chiede.push(Chiede::Zoom(su));
        }
        if let Some((_, x, y, v)) = g.run.as_mut().and_then(|r| r.screen().ask.take_if(|a| a.0 == self.id)) {
            let (x0, y0) = g.finestra(self.id).map_or((0, 0), |w| (w.x, w.y));
            // Il menu di una sua scheda, premuta nel nostro titolo: sotto il puntatore.
            let su = g.finestra(self.id).and_then(|w| w.head.as_ref()).is_some_and(|h| !h.tabs.is_empty() && y - y0 < h.high);
            let (x, y) = if su { (cx.mouse.0, cx.mouse.1 + 8) } else { (self.r.x + x - x0, self.r.y + y - y0) };
            self.chiede.push(Chiede::Menu(voci(&v, 0, -1), x, y));
            self.menu = Some(false);
        } else if self.menu.is_some_and(|visto| !visto || !cx.menu) {
            // Aperto, o chiuso senza scegliere.
            self.menu = (cx.menu && self.menu == Some(false)).then_some(true);
            if self.menu.is_none() {
                g.manda(self.id, Event::Menu(MENU_NONE));
            }
        }
        drop(g);
        self.sceglie(cx);
        // Il puntatore se n'è andato.
        let (x, y) = cx.mouse;
        if self.preso.is_none() && self.dove.0 != 0 && !self.r.contains(x, y) && !self.sopra().iter().any(|s| s.contains(x, y)) {
            self.g.borrow_mut().manda(self.dove.0, Event::Move { x: -1, y: -1 });
            self.dove = (0, 0, 0);
        }
        core::mem::replace(&mut self.visto, visto) != visto
    }

    fn prende(&self, x: i32, y: i32) -> bool {
        self.r.contains(x, y) && self.g.borrow_mut().finestra(self.id).is_some_and(|w| w.drops)
    }

    fn molla(&mut self, cx: &mut Ctx, ids: &[Id], x: i32, y: i32) {
        let (id, x, y) = self.sotto(x, y);
        let mut g = self.g.borrow_mut();
        let Some(r) = &mut g.run else { return };
        // Da adesso il programma vede questi.
        r.screen().dropped = ids.iter().filter_map(|&i| cx.fs.exists(i).then(|| r.mostra(cx.fs, i))).collect();
        g.manda(id, Event::Drop { x, y });
    }

    fn give(&mut self, f: Id) -> bool {
        let mut g = self.g.borrow_mut();
        // Solo i programmi Linux sanno di essere già aperti. Il file 0 è nessun file.
        if g.fine.is_some() || crate::pacchetti::origine(g.n) != haiku_pkg::Origin::Linux {
            return false;
        }
        let v = if g.run.is_none() { &mut g.dati } else { g.altri.get_or_insert_default() };
        v.extend(Some(f).filter(|&f| f != 0));
        true
    }

    fn avanza(&mut self, fs: &mut Fs, ns: u64) -> bool {
        self.g.borrow_mut().run.as_mut().is_some_and(|r| r.avanza(fs, ns))
    }

    fn go(&mut self, parole: &str) {
        let mut g = self.g.borrow_mut();
        g.parole = parole.split('\0').map(Into::into).collect();
        if g.run.is_some() {
            g.altri.get_or_insert_default();
        }
    }

    fn background(&mut self, giu: bool) {
        if giu {
            self.fuoco(false);
        }
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = cx.th;
        p.fill(r, th.window);
        if self.id == 0 {
            let t = self.testo(cx.now_ms);
            let righe: Vec<String> = t.lines().flat_map(|l| crate::ui::a_capo(p, th.fs, l, r.w - 48)).collect();
            for (i, l) in righe.iter().enumerate() {
                let y = r.cy() + (i as i32 * 2 - righe.len() as i32) * th.fs * 3 / 4;
                p.text_center(Rect::new(r.x, y, r.w, th.fs * 3 / 2), th.fs, l, if i == 0 { th.text } else { th.text2 }, Weight::Regular);
            }
            return;
        }
        // In piccolo (si apre, si riduce, anteprime) il posto, la misura e il fuoco non contano.
        if p.s >= 200 {
            self.fuoco(focus);
            self.schermo = Rect::new(0, th.bar_h, cx.screen.0, cx.screen.1 - th.bar_h);
            let mut g = self.g.borrow_mut();
            let prima = core::mem::replace(&mut self.r, r);
            // A chi vuole tutto lo schermo non si dice che ne ha meno: lo si mostra in piccolo.
            let intero = g.finestra(self.id).is_some_and(|w| w.full);
            if !intero && (prima.x, prima.y) != (r.x, r.y) {
                g.manda(self.id, Event::Place { x: r.x, y: r.y });
            }
            let m = g.finestra(self.id).map_or((r.w, r.h), |w| vuole(r, w.least));
            if !intero && self.detta != m && g.finestra(self.id).is_some_and(|w| w.sizable) {
                self.detta = m;
                g.manda(self.id, Event::Size { w: m.0, h: m.1 });
            }
        }
        let (w, h, intero, stretta) = self.g.borrow_mut().finestra(self.id).map_or((r.w, r.h, false, false), |w| (w.w, w.h, w.full, vuole(r, w.least) != (r.w, r.h)));
        let q = if intero && (w > r.w || h > r.h) {
            p.fill(r, 0xFF00_0000);
            let largo = (r.h * w / h.max(1)).min(r.w);
            r.centered(largo, largo * h / w.max(1))
        } else if stretta && (w > r.w || h > r.h) {
            r
        } else {
            Rect::new(r.x, r.y, w, h)
        };
        if p.s >= 200 {
            self.q = q;
        }
        self.dipingi(p, self.id, q, 0);
        // I suoi tasti non servono: ci sono i nostri.
        if let Some((v, c)) = self.testata() {
            p.fill(Rect::new(r.x + v.keys, r.y, r.w - v.keys, v.high), c);
        }
    }
    /// Il titolo che si disegna da sé sale nel nostro: le schede le mostra il sistema (`schede`), se no resta quello che ci
    /// si può premere, com'è.
    fn riga(&self, _p: &mut Painter, _th: &crate::theme::Theme) -> Option<[i32; 5]> {
        self.testata().map(|(v, _)| [v.from, 0, if v.tabs.is_empty() { v.to - v.from } else { 0 }, v.high, v.high])
    }
    fn schede(&self) -> Option<(Vec<String>, usize)> {
        let (v, _) = self.testata()?;
        Some((v.tabs.into_iter().map(|t| t.0).collect(), v.front))
    }
    fn scheda(&mut self, _cx: &mut Ctx, k: usize, destro: bool) {
        let Some((x, y)) = self.testata().and_then(|(v, _)| Some((v.tabs.get(k)?.1, v.high / 2))) else { return };
        let mut g = self.g.borrow_mut();
        g.manda(self.id, Event::Move { x, y });
        [true, false].into_iter().for_each(|down| g.manda(self.id, Event::Button { x, y, which: destro as u8, down }));
    }
    fn riga_su(&mut self, su: bool, _dx: i32) {
        self.su = su;
    }
    fn draw_riga(&mut self, _cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let Some((Head { from: l, high: h, .. }, fondo)) = self.testata() else { return };
        let b = self.g.borrow_mut().finestra(self.id).map(|w| {
            let righe = w.px.chunks_exact(w.w as usize).take(h as usize);
            // Chromium si disegna anche il filo in cima alla finestra: qui non serve.
            let filo = w.px[l as usize];
            let pulita = |(y, q): (usize, &[u32])| q[l as usize..(l + r.w).min(w.w) as usize].iter().map(|&c| if c == fondo || y == 0 && c == filo { 0 } else { c }).collect::<Vec<u32>>();
            righe.enumerate().flat_map(pulita).collect::<Vec<u32>>()
        });
        if let Some(px) = b.filter(|b| r.w > 0 && b.len() == (r.w * h) as usize) {
            p.image(&Bitmap { w: r.w, h, px: px.into() }, r, 0);
        }
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let mut g = self.g.borrow_mut();
        let v = g.finestra(self.id).map_or(&[][..], |w| &w.menu);
        v.iter().enumerate().filter(|x| x.1.level == 0 && !x.1.line && !x.1.app).map(|(i, x)| {
            (super::iso::intern(&x.label), if x.sub { voci(v, i + 1, 0) } else { voci(&v[..=i], i, -1) })
        }).collect()
    }
    fn menu_nome(&self) -> Option<Vec<MenuItem>> {
        let mut g = self.g.borrow_mut();
        let v = &g.finestra(self.id)?.menu;
        v.iter().position(|x| x.app).map(|i| voci(v, i + 1, 0))
    }
    fn menu_apre(&mut self) {
        self.g.borrow_mut().manda(self.id, Event::Menu(0));
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if id == APRI || id == LASCIA {
            let mut g = self.g.borrow_mut();
            let Some(r) = &mut g.run else { return };
            let l = r.screen().link.take().filter(|_| id == APRI);
            cx.reqs.extend(l.and_then(|l| if l.starts_with('/') { r.vero(cx.fs, &l).map(Req::Open) } else { Some(Req::To(AppKind::Browser, l)) }));
        } else if id == CONSENTI || id == NEGA {
            self.g.borrow_mut().run.iter_mut().for_each(|r| r.allow_net(id == CONSENTI));
        } else if id >= SUE {
            self.scheda(cx, (id - SUE) as usize, false);
        } else if id > VOCI {
            self.menu = None;
            self.g.borrow_mut().manda(self.id, Event::Menu(id - VOCI));
        }
    }
    fn sopra(&self) -> Vec<Rect> {
        self.aperti().into_iter().map(|s| s.1).collect()
    }
    fn draw_sopra(&mut self, p: &mut Painter, n: usize, rad: i32) {
        if let Some(&(id, r)) = self.aperti().get(n) {
            self.dipingi(p, id, r, rad);
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.muovi(x, y);
        // I numeri sono quelli di Windows.
        match self.g.borrow_mut().finestra(self.id).map_or(0, |w| w.cursor) {
            32513 => Cursor::Text,
            32515 => Cursor::Cross,
            32642 => Cursor::ResizeD1,
            32643 => Cursor::ResizeD2,
            32644 => Cursor::ResizeH,
            32645 => Cursor::ResizeV,
            32649 => Cursor::Hand,
            1 => Cursor::Niente,
            _ => Cursor::Arrow,
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        let testata = self.testata().filter(|t| y - self.r.y < t.0.high);
        if testata.as_ref().is_some_and(|t| x - self.r.x >= t.0.keys) {
            return;
        }
        self.clic(x, y, 0, true);
        self.preso = Some(self.dove.0);
        // Dal nostro titolo il rilascio non arriva.
        if testata.is_some() && self.su {
            self.up(cx, x, y);
        }
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.muovi(x, y);
    }
    fn up(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.clic(x, y, 0, false);
        self.preso = None;
    }
    /// Il tasto destro va al programma: il menu, se vuole, lo apre lui.
    fn context(&mut self, _cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        self.clic(x, y, 1, true);
        self.clic(x, y, 1, false);
        None
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        self.muovi(x, y);
        let (id, x, y) = self.dove;
        // Uno scatto è 3 per la scrivania, 120 per Windows.
        self.g.borrow_mut().manda(id, Event::Wheel { x, y, by: d * 40, side: false });
    }
    fn wheel_x(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        self.muovi(x, y);
        let (id, x, y) = self.dove;
        self.g.borrow_mut().manda(id, Event::Wheel { x, y, by: -d * 40, side: true });
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.id == 0 || m.sup || k == Key::F(11) {
            return false;
        }
        let (code, char) = tasto(k, m);
        let mut g = self.g.borrow_mut();
        g.tasto(self.id, code, char, true, m);
        // Resta giù finché non lo si lascia, se si saprà.
        if cx.tiene && code != 0 {
            if !g.giu.contains(&code) {
                g.giu.push(code);
            }
        } else {
            g.tasto(self.id, code, 0, false, m);
        }
        true
    }
    fn su(&mut self, cx: &mut Ctx, k: Option<Key>, m: Mods) {
        let mut g = self.g.borrow_mut();
        if self.id == 0 || !self.fuoco || !cx.tiene {
            return;
        }
        g.modifica(self.id, m);
        let code = k.map_or(0, |k| tasto(k, m).0);
        if let Some(i) = g.giu.iter().position(|&c| c == code) {
            g.giu.remove(i);
            g.tasto(self.id, code, 0, false, m);
        }
    }
    fn spinge(&mut self, x: i32, y: i32) -> bool {
        let mut g = self.g.borrow_mut();
        let si = self.fuoco && g.finestra(self.id).is_some_and(|w| w.lock);
        if si {
            g.manda(self.id, Event::Push { x, y });
        }
        si
    }
    fn bare(&self) -> bool {
        self.g.borrow_mut().finestra(self.id).is_some_and(|w| w.full)
    }
}
