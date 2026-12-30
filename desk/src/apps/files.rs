//! File: gestore di file come Dolphin (KDE), in Carta e luce. A sinistra Luoghi a sezioni (F9) e
//! Cartelle (F7); a destra Informazioni con etichette, valutazione e commento (Alt+Invio); sotto il
//! Terminale (F4). Schede (Ctrl+T, Ctrl+W, Ctrl+Maiusc+T), vista divisa (F3) con una barra del
//! percorso per riquadro e copia o spostamento nell'altra vista (Maiusc+F5/F6); le frecce delle
//! briciole aprono le sottocartelle. Menu al rilascio (Sposta, Copia), annulla e ripeti a più
//! livelli, rinomina multipla (F2 con più file), gruppi indipendenti dall'ordine, ricerca per nome
//! o contenuto con i tipi, filtro (Ctrl+I), anteprime (F12), file nascosti (Ctrl+H), vista
//! ricordata per cartella, segno «+» per selezionare col mouse. Invio apre, Spazio mostra.
use crate::app::*;
use crate::fs::{date_str, human_size, Fs, Id, Kind, Sort, ROOT, TAGS};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, AppIcon, Sym};
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::paint::Painter;
use crate::text::Weight;
use crate::elenco::{self, Colonne, Testa};
use crate::lato::{El, Lato, Segno, Voce};
use crate::ui::{self, TextField};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

mod copie;
mod scelta;
pub use scelta::{Filo, Scelto};

/// Cartelle virtuali (Dolphin): File recenti, Posizioni recenti, Cerca per tipo, Etichette.
/// In una colonna precedente: un clic la apre.
const NAVIGA: Id = 1 << (usize::BITS - 2);
const VIRT: Id = usize::MAX - 64;
const RECENTS: Id = VIRT;
const RECENT_DIRS: Id = VIRT + 1;
const FIND0: Id = VIRT + 2;
/// I file cancellati che le copie automatiche hanno ancora.
const COPIE: Id = VIRT + 6;
const TAG0: Id = VIRT + 8;
/// `hot` sui Luoghi, non su un riquadro.
const SIDE: usize = usize::MAX;
/// Disco usato, in percento (Dispositivi e barra di stato).

/// Tipi di «Cerca» (Dolphin): Documenti, Immagini, Audio, Video.
/// I filtri della ricerca (`App::filtri`).
const FILTRI: [(&str, Sym); 8] = [("tipo:documenti", Sym::Doc), ("tipo:immagini", Sym::Photo), ("ultima:settimana", Sym::Clock), ("tipo:video", Sym::Film), ("tipo:audio", Sym::Music), ("tipo:cartelle", Sym::Folder), ("di:oggi", Sym::Sun), ("oltre:10\u{a0}MB", Sym::Disk)];
const KINDS: [(&str, Sym); 4] = [("Documenti", Sym::Doc), ("Immagini", Sym::Photo), ("Audio", Sym::Music), ("Video", Sym::Film)];

fn of_kind(k: &Kind, i: usize) -> bool {
    match i {
        0 => matches!(k, Kind::Text(_) | Kind::Code(_) | Kind::Rich(_) | Kind::Office(_) | Kind::Doc),
        1 => matches!(k, Kind::Image { .. }),
        2 => matches!(k, Kind::Audio { .. }),
        _ => matches!(k, Kind::Video { .. }),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Icons,
    /// Compatta (Dolphin): icone piccole e nomi in colonne.
    Compact,
    /// Dettagli con cartelle espandibili ad albero (Dolphin).
    List,
    /// Colonne di Miller (Dolphin 26.12): dal menu Vista.
    Columns,
}

/// Le prime tre stanno nella barra (Dolphin: Icone, Compatta, Dettagli).
/// I pezzi della barra che si possono togliere dal titolo, nel loro ordine («Dividi» è la voce del menu Vista).
const PEZZI: [(u16, &str, Sym); 4] = [(190, "Indietro e avanti", Sym::Back), (191, "Vista", Sym::Grid), (138, "Dividi la vista", Sym::Split), (192, "Percorso", Sym::Folder)];
const VIEWS: [View; 4] = [View::Icons, View::Compact, View::List, View::Columns];

/// Raggruppa per (Dolphin 26.08: indipendente dall'ordine).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    None,
    Name,
    Kind,
    Date,
    Size,
}

const GROUPS: [(Group, &str); 5] = [
    (Group::None, "Nessun gruppo"),
    (Group::Name, "Raggruppa per nome"),
    (Group::Kind, "Raggruppa per tipo"),
    (Group::Date, "Raggruppa per data"),
    (Group::Size, "Raggruppa per dimensione"),
];

/// Operazione annullabile (Ctrl+Z, Ctrl+Maiusc+Z): l'inversa va nell'altra pila.
#[derive(Clone, Debug)]
enum Op {
    /// Messi nel Cestino: annullare li ripristina.
    Trash(Vec<Id>),
    /// Creati o ripristinati: annullare li rimette nel Cestino.
    Made(Vec<Id>),
    /// (file, nome da rimettere).
    Rename(Vec<(Id, String)>),
    /// (file, cartella da rimettere).
    Move(Vec<(Id, Id)>),
}

/// Voce del menu interno (frecce delle briciole, rilascio).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    Go(Id),
    /// «Invia a…»: una copia della scelta in questa cartella.
    Send(Id),
    /// «Sposta in…»: la scelta va in questa cartella.
    Move(Id),
    /// Il tipo di file, scegliendone uno per un programma.
    Tipo(usize),
}

/// Le voci di un menu aperto da File (`Files::apri_menu`).
const VOCE: u16 = 4096;

#[derive(Clone, Debug)]
pub struct Pane {
    pub dir: Id,
    back: Vec<Id>,
    fwd: Vec<Id>,
    pub sel: Vec<Id>,
    anchor: Option<Id>,
    scroll: i32,
    pub view: View,
    rename: Option<(Id, TextField)>,
    /// Ultima disposizione: (file, rettangolo) per i clic.
    cells: Vec<(Id, Rect)>,
    content_h: i32,
    rect: Rect,
    /// Cartelle aperte ad albero nella vista Dettagli.
    expanded: Vec<Id>,
}

impl Pane {
    fn new(dir: Id) -> Pane {
        Pane { dir, back: Vec::new(), fwd: Vec::new(), sel: Vec::new(), anchor: None, scroll: 0, view: View::Icons, rename: None, cells: Vec::new(), content_h: 0, rect: Rect::default(), expanded: Vec::new() }
    }
}

#[derive(Clone, Debug)]
struct Tab {
    panes: Vec<Pane>,
    active: usize,
}

#[derive(Clone, Copy, Debug)]
enum FDrag {
    None,
    /// Possibile trascinamento di file dalla posizione iniziale.
    Item { x: i32, y: i32, moving: bool },
    Band { x: i32, y: i32 },
}

pub struct Files {
    tab: Tab,
    pub sort: Sort,
    pub desc: bool,
    pub group: Group,
    /// Lato delle icone in punti.
    pub icon: i32,
    /// Pannelli: Informazioni (Alt+Invio), Luoghi (F9), Cartelle (F7); anteprime (F12), nascosti.
    pub info: bool,
    pub places: bool,
    pub folders: bool,
    pub previews: bool,
    pub hidden: bool,
    /// Testo della casella di Cerca del titolo (`App::cerca`).
    search: TextField,
    /// Barra della ricerca (Dolphin) sotto gli strumenti: nome o contenuto, da qui o ovunque, tipo.
    searching: bool,
    /// Elementi trovati all'ultimo disegno, per lo stato della casella.
    trovati: usize,
    s_all: bool,
    s_body: bool,
    /// Ci sono file da incollare (`Ctx::file_clip`, comune con la scrivania): per il ☰, che non ha `cx`.
    incolla: bool,
    /// Si guarda il Cestino.
    cestino: bool,
    /// I due documenti scelti, se si possono confrontare: il più vecchio e il più recente.
    paragonabili: Option<(Id, Id)>,
    /// Quanto è alta la riga del totale.
    tot_h: i32,
    drag: FDrag,
    band: Option<Rect>,
    /// Portati col puntatore: i file, prima quello preso, e il riquadro da cui viene.
    preso: (Vec<Id>, Rect),
    mouse: (i32, i32),
    // Rettangoli per i clic (ultimo disegno).
    side: Vec<(Rect, Id)>,
    pub lato: Lato<Id>,
    tree_r: Vec<(Rect, Id)>,
    tree_open: Vec<Id>,
    tool: Vec<(Rect, u8)>,
    /// Colonne della vista Dettagli; gruppi piegati, e dove si toccano i loro titoli.
    pub colonne: Colonne,
    chiusi: Vec<String>,
    gruppi_r: Vec<(Rect, String)>,
    /// Briciole: (rettangolo, cartella, freccia, riquadro).
    crumbs: Vec<(Rect, Id, bool, usize)>,
    sbar: Vec<(Rect, u8)>,
    /// Stato per la riga in fondo del sistema: conteggio e dimensione della scelta.
    status: String,
    last_key: (u32, String),
    err: Option<(String, u32)>,
    /// Barra del percorso in modifica (Dolphin Ctrl+L, F6).
    loc_edit: Option<TextField>,
    /// I pezzi della barra che la persona ha tolto dal titolo (`App::pezzi`).
    tolti: Vec<u16>,
    /// Barra del filtro (Dolphin Ctrl+I) e rinomina multipla (F2 con più file).
    filter: Option<TextField>,
    brename: Option<TextField>,
    /// Terminale integrato (Dolphin F4), segue la cartella.
    term: Option<crate::apps::terminal::Terminal>,
    term_focus: bool,
    term_r: Rect,
    term_x: Rect,
    undo: Vec<Op>,
    redo: Vec<Op>,
    /// Avviso in basso con «Annulla» dopo il Cestino.
    toast: Option<(String, u32)>,
    toast_r: Rect,
    /// (arrivato, c'era già): tenuti entrambi, il biglietto offre «Sostituisci».
    doppi: Vec<(Id, Id)>,
    /// Ricerca nei testi già fatta, per (`Fs::gen`, parole): `elenca` passa di qui a ogni disegno.
    nel_testo: core::cell::RefCell<(u32, String, Vec<Id>)>,
    /// Pannello Informazioni: pallini, stelle e commento del file mostrato.
    tag_r: Vec<(Rect, u8)>,
    star_r: Vec<(Rect, u8)>,
    note_r: Rect,
    note: Option<TextField>,
    info_id: Option<Id>,
    /// × dell'ispettore.
    info_x: Rect,
    /// Foglio stretto (niente barra laterale accanto) e barra laterale aperta sopra il contenuto.
    stretto: bool,
    side_over: bool,
    /// L'ispettore è aperto ma non ci sta a fianco: si vede sopra il contenuto.
    info_sopra: bool,
    info_rect: Rect,
    /// Barra unica: gli strumenti sono saliti nel titolo (il percorso arriva a 15 punti dalla lente).
    su: bool,
    /// Il menu da aprire, e che cosa fanno le sue voci.
    voci: (Option<Chiede>, Vec<Act>),
    /// Sotto il puntatore: (riquadro o `SIDE`, file); segno «+» del file sotto il puntatore.
    hot: Option<(usize, Id)>,
    mark_r: Option<(Rect, Id)>,
    dirty: bool,
    /// Vista per cartella, posizioni recenti, luoghi aggiunti, voce del menu contestuale.
    views: Vec<(Id, View)>,
    visited: Vec<Id>,
    user_places: Vec<Id>,
    ctx_id: Option<Id>,
    /// Minuti dal 2026 (gruppi per data).
    now: u32,
    /// Aperta da un programma che vuole un file.
    scelta: Option<scelta::Scelta>,
    /// La ricerca fra i cancellati, e il tasto che la offre quando nel Cestino non c'è altro.
    copie: copie::Copie,
    copie_r: Rect,
}

impl Files {
    /// File su `dir`; se `dir` è un file («Mostra in File») la sua cartella, col file scelto.
    pub fn new(dir: Id, fs: &Fs) -> Files {
        let (dir, sel) = match fs.get(dir) {
            Some(n) if !n.is_dir() => (n.parent, vec![dir]),
            _ => (dir, Vec::new()),
        };
        Files {
            tab: Tab { panes: vec![Pane { sel, ..Pane::new(dir) }], active: 0 },
            sort: Sort::Name,
            desc: false,
            group: Group::None,
            icon: 64,
            info: false,
            places: true,
            folders: false,
            previews: true,
            hidden: false,
            search: TextField { filtri: true, ..Default::default() },
            searching: false,
            trovati: 0,
            s_all: false,
            s_body: false,
            incolla: false,
            cestino: false,
            paragonabili: None,
            tot_h: 0,
            drag: FDrag::None,
            band: None,
            preso: (Vec::new(), Rect::default()),
            mouse: (0, 0),
            side: Vec::new(),
            lato: Lato::default(),
            tree_r: Vec::new(),
            tree_open: Vec::new(),
            tool: Vec::new(),
            colonne: Colonne::new(&[440, 240, 140, 180]),
            chiusi: Vec::new(),
            gruppi_r: Vec::new(),
            crumbs: Vec::new(),
            sbar: Vec::new(),
            status: String::new(),
            last_key: (0, String::new()),
            err: None,
            loc_edit: None,
            tolti: Vec::new(),
            filter: None,
            brename: None,
            term: None,
            term_focus: false,
            term_r: Rect::default(),
            term_x: Rect::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            toast: None,
            toast_r: Rect::default(),
            doppi: Vec::new(),
            nel_testo: Default::default(),
            tag_r: Vec::new(),
            star_r: Vec::new(),
            note_r: Rect::default(),
            note: None,
            info_id: None,
            info_x: Rect::default(),
            stretto: false,
            su: false,
            side_over: false,
            info_sopra: false,
            info_rect: Rect::default(),
            voci: (None, Vec::new()),
            hot: None,
            mark_r: None,
            dirty: false,
            copie: Default::default(),
            copie_r: Rect::default(),
            views: Vec::new(),
            visited: Vec::new(),
            user_places: Vec::new(),
            ctx_id: None,
            now: 0,
            scelta: None,
        }
    }

    fn tab(&self) -> &Tab {
        &self.tab
    }
    pub fn pane(&self) -> &Pane {
        let t = self.tab();
        &t.panes[t.active]
    }
    fn pane_mut(&mut self) -> &mut Pane {
        let t = &mut self.tab;
        &mut t.panes[t.active]
    }

    /// Quali pezzi della barra si vedono; il percorso torna mentre lo si scrive.
    fn mostra(&self) -> [bool; 4] {
        let m = PEZZI.map(|p| !self.tolti.contains(&p.0));
        [m[0], m[1], m[2], m[3] || self.loc_edit.is_some()]
    }

    pub fn split(&self) -> bool {
        self.tab().panes.len() > 1
    }

    pub fn toggle_split(&mut self) {
        self.hot = None;
        let t = &mut self.tab;
        if t.panes.len() > 1 {
            t.panes.remove(1 - t.active);
            t.active = 0;
        } else {
            let p = Pane { sel: Vec::new(), rename: None, ..t.panes[0].clone() };
            t.panes.push(p);
            t.active = 1;
        }
    }

    /// Per le prove e le anteprime: riquadro attivo della vista divisa.
    pub fn focus_pane(&mut self, i: usize) {
        let t = &mut self.tab;
        t.active = i.min(t.panes.len() - 1);
    }

    /// Una scheda è un altro foglio di File nel fascicolo, su `d`, coi pannelli e la vista di questo.
    fn open_tab(&self, cx: &mut Ctx, d: Id) {
        let v = self.view_of(d).unwrap_or(self.pane().view);
        let k = VIEWS.iter().position(|&x| x == v).unwrap_or(0);
        cx.reqs.push(Req::Tab(AppKind::Files, format!("{d} {k} {} {} {} {}", self.places as u8, self.info as u8, self.folders as u8, self.icon)));
    }

    fn view_of(&self, d: Id) -> Option<View> {
        self.views.iter().find(|v| v.0 == d).map(|v| v.1)
    }

    pub fn set_view(&mut self, v: View) {
        let p = self.pane_mut();
        p.view = v;
        p.scroll = 0;
        let d = p.dir;
        // Dolphin ricorda la vista di ogni cartella.
        self.views.retain(|x| x.0 != d);
        self.views.push((d, v));
        if self.views.len() > 200 {
            self.views.remove(0);
        }
    }

    /// Entrata in `d` (clic, indietro, avanti): vista ricordata, ricerca chiusa, recenti, terminale.
    fn arrive(&mut self, d: Id) {
        let v = self.view_of(d);
        let p = self.pane_mut();
        if let Some(v) = v {
            p.view = v;
        }
        p.sel.clear();
        p.scroll = 0;
        p.rename = None;
        self.hot = None;
        self.search.set("");
        self.searching = false;
        if d < VIRT {
            self.visited.retain(|&x| x != d);
            self.visited.push(d);
            if self.visited.len() > 12 {
                self.visited.remove(0);
            }
            if let Some(t) = self.term.as_mut() {
                t.cd(d);
            }
        }
    }

    pub fn go(&mut self, d: Id) {
        let p = self.pane_mut();
        if p.dir != d {
            p.back.push(p.dir);
            p.fwd.clear();
            p.dir = d;
        }
        self.arrive(d);
    }

    /// I file cancellati, con ciò che si stava cercando nel Cestino.
    pub fn vai_copie(&mut self) {
        let testo = core::mem::take(&mut self.search.text);
        self.go(COPIE);
        self.search.set(&testo);
        self.searching = !testo.is_empty();
    }

    fn go_up(&mut self, fs: &Fs) {
        let d = self.pane().dir;
        if d < VIRT && d != ROOT && fs.exists(d) {
            self.go(fs.node(d).parent);
            self.select_only(d);
        }
    }

    fn back(&mut self) {
        let p = self.pane_mut();
        let Some(d) = p.back.pop() else { return };
        p.fwd.push(p.dir);
        p.dir = d;
        self.arrive(d);
    }

    fn forward(&mut self) {
        let p = self.pane_mut();
        let Some(d) = p.fwd.pop() else { return };
        p.back.push(p.dir);
        p.dir = d;
        self.arrive(d);
    }

    fn edit_location(&mut self, fs: &Fs) {
        let d = self.pane().dir;
        let path = if d < VIRT && fs.exists(d) { fs.path(d) } else { "/".into() };
        self.loc_edit = Some(TextField::new(&path));
    }

    fn commit_location(&mut self, cx: &mut Ctx) {
        if let Some(tf) = self.loc_edit.take() {
            let t = tf.text.trim();
            let base = if self.pane().dir < VIRT { self.pane().dir } else { cx.fs.home };
            match cx.fs.resolve(base, t) {
                Some(id) if cx.fs.node(id).is_dir() => self.go(id),
                Some(id) => {
                    self.go(cx.fs.node(id).parent);
                    self.select_only(id);
                }
                None => self.err = Some((format!("Percorso non trovato: {}", t), cx.now_ms)),
            }
        }
    }

    /// Da dove si cerca: la cartella in vista, o tutta la casa.
    fn da(&self, fs: &Fs) -> Id {
        let d = self.pane().dir;
        if d < VIRT && fs.exists(d) && !self.s_all { d } else { fs.home }
    }

    /// L'elemento risponde al filtro della ricerca (già letto da [`haiku_testo::filtro`])?
    fn passa(&self, fs: &Fs, id: Id, (chiave, t): &(&str, String)) -> bool {
        let n = fs.node(id);
        let giorni = |g: u32| self.now.saturating_sub(n.mtime) < g * 1440;
        match (*chiave, t.as_str()) {
            ("tipo", t) if t == "cartelle" => n.is_dir(),
            ("tipo", t) => KINDS.iter().position(|k| k.0.eq_ignore_ascii_case(t)).is_some_and(|k| of_kind(&n.kind, k)),
            ("di", t) if t == "oggi" => giorni(1),
            ("ultima", t) if t == "settimana" => giorni(7),
            ("oltre", t) if t == "10 mb" => !n.is_dir() && fs.size(id) > 10_000_000,
            _ => false,
        }
    }

    /// Elementi della vista: cartella, ricerca, recenti, tipo o etichetta; poi filtro e gruppi.
    fn items_of(&self, fs: &Fs, p: &Pane) -> Vec<Id> {
        self.elenca(fs, p).0
    }

    /// Gli elementi in vista, i gruppi (posto del titolo fra gli elementi, nome, quanti ne ha dentro) e gli
    /// elementi nei gruppi piegati.
    fn elenca(&self, fs: &Fs, p: &Pane) -> (Vec<Id>, Vec<(usize, String, usize)>, Vec<Id>) {
        let (filtri, q) = haiku_testo::filtri(&self.search.text);
        let q = q.trim();
        let mut v = if p.dir == COPIE {
            Vec::new()
        } else if self.searching && (!q.is_empty() || !filtri.is_empty()) {
            let base = self.da(fs);
            let mut v = if q.is_empty() { fs.all_of(base, |_| true) } else { fs.search(base, q, 300) };
            if self.s_body && !q.is_empty() {
                let mut c = self.nel_testo.borrow_mut();
                if c.0 != fs.gen || c.1 != q {
                    *c = (fs.gen, q.into(), fs.search_content(q, usize::MAX).into_iter().map(|h| h.0).collect());
                }
                v.extend(c.2.iter().copied().filter(|&i| fs.is_within(i, base)).take(300));
            }
            let filtri: Vec<_> = filtri.iter().map(|f| haiku_testo::filtro(f)).collect();
            v.retain(|&i| filtri.iter().all(|f| self.passa(fs, i, f)));
            v
        } else if p.dir == RECENTS {
            fs.recents.iter().rev().copied().filter(|&i| fs.exists(i)).collect()
        } else if p.dir == RECENT_DIRS {
            self.visited.iter().rev().copied().filter(|&i| fs.exists(i)).collect()
        } else if (FIND0..FIND0 + 4).contains(&p.dir) {
            fs.all_of(fs.home, |k| of_kind(k, p.dir - FIND0))
        } else if p.dir >= TAG0 {
            fs.tagged(p.dir - TAG0)
        } else if fs.exists(p.dir) {
            self.in_ordine(fs, p.dir)
        } else {
            Vec::new()
        };
        if !self.hidden {
            v.retain(|&i| !fs.hidden(i));
        }
        if let Some(s) = &self.scelta {
            v.retain(|&i| fs.node(i).is_dir() || s.va(fs, i));
        }
        // Barra del filtro (Dolphin): solo i nomi che contengono il testo.
        if let Some(f) = self.filter.as_ref().filter(|f| !f.text.is_empty()) {
            let q = crate::fs::lower(&f.text);
            v.retain(|&i| crate::fs::lower(fs.label(i)).contains(&q));
        }
        // Albero nella vista Dettagli: figli subito sotto le cartelle aperte.
        let rami = p.view == View::List && !p.expanded.is_empty();
        let grouped = self.group != Group::None && matches!(p.view, View::Icons | View::List);
        if !rami && !grouped {
            return (v, Vec::new(), Vec::new());
        }
        // Gruppi vicini; dentro il gruppo resta l'ordine scelto (sort_by è stabile). Piegato, resta il titolo.
        let mut k: Vec<((u32, String), Id)> = v.into_iter().map(|i| (if grouped { self.group_key(fs, i) } else { (0, String::new()) }, i)).collect();
        k.sort_by(|a, b| a.0.cmp(&b.0));
        let (mut out, mut gruppi, mut fuori) = (Vec::new(), Vec::<(usize, String, usize)>::new(), Vec::new());
        for ((_, g), id) in k {
            if grouped {
                match gruppi.last_mut() {
                    Some(u) if u.1 == g => u.2 += 1,
                    _ => gruppi.push((out.len(), g.clone(), 1)),
                }
                if self.chiusi.contains(&g) {
                    fuori.push(id);
                    continue;
                }
            }
            if rami { self.rami(fs, id, &p.expanded, &mut out) } else { out.push(id) }
        }
        (out, gruppi, fuori)
    }

    /// Il contenuto di `dir` nell'ordine scelto, cartelle sempre prima (Dolphin).
    fn in_ordine(&self, fs: &Fs, dir: Id) -> Vec<Id> {
        let mut v = fs.sorted_ex(dir, self.sort, self.desc, self.hidden);
        v.sort_by_key(|&i| !fs.node(i).is_dir());
        v
    }

    /// `id` e, se è una cartella aperta, quello che ha dentro.
    fn rami(&self, fs: &Fs, id: Id, aperte: &[Id], out: &mut Vec<Id>) {
        out.push(id);
        if aperte.contains(&id) && fs.node(id).is_dir() {
            for c in self.in_ordine(fs, id) {
                self.rami(fs, c, aperte, out);
            }
        }
    }

    /// Gruppo di `id`: (ordine, titolo).
    fn group_key(&self, fs: &Fs, id: Id) -> (u32, String) {
        let n = fs.node(id);
        let (r, s) = match self.group {
            Group::None => return (0, String::new()),
            Group::Name => {
                let c = fs.label(id).chars().next().unwrap_or(' ').to_uppercase().next().unwrap_or(' ');
                return (c as u32, c.into());
            }
            Group::Kind => return (!n.is_dir() as u32, n.type_name().into()),
            Group::Date => match (self.now / 1440).saturating_sub(n.mtime / 1440) {
                0 => (0, "Oggi"),
                1 => (1, "Ieri"),
                2..=6 => (2, "Questa settimana"),
                7..=30 => (3, "Questo mese"),
                31..=364 => (4, "Quest'anno"),
                _ => (5, "Più vecchi"),
            },
            Group::Size if n.is_dir() => (0, "Cartelle"),
            Group::Size if n.size < 1 << 20 => (1, "Piccoli, meno di 1 MB"),
            Group::Size if n.size < 100 << 20 => (2, "Medi, fino a 100 MB"),
            Group::Size => (3, "Grandi, oltre 100 MB"),
        };
        (r, s.into())
    }

    /// Profondità di `id` sotto la cartella della vista (0 = figlio diretto).
    fn depth(fs: &Fs, p: &Pane, id: Id) -> i32 {
        let mut d = 0;
        let mut c = fs.node(id).parent;
        while c != p.dir && c != ROOT && fs.exists(c) && d < 12 {
            d += 1;
            c = fs.node(c).parent;
        }
        d
    }

    pub fn items(&self, fs: &Fs) -> Vec<Id> {
        self.items_of(fs, self.pane())
    }

    /// Per le prove e le anteprime: cartelle aperte ad albero, e dove è il titolo del gruppo `i` (nell'app).
    pub fn apri_rami(&mut self, v: &[Id]) {
        self.pane_mut().expanded = v.to_vec();
    }
    pub fn gruppi_r(&self) -> &[(Rect, String)] {
        &self.gruppi_r
    }

    /// Per le prove e le anteprime: dove è disegnato `id` nella vista attiva.
    pub fn cell(&self, id: Id) -> Option<Rect> {
        self.pane().cells.iter().find(|c| c.0 == id).map(|c| c.1)
    }

    fn dir_name(fs: &Fs, d: Id) -> String {
        match d {
            RECENTS => "File recenti".into(),
            RECENT_DIRS => "Posizioni recenti".into(),
            COPIE => "File cancellati".into(),
            _ if (FIND0..FIND0 + 4).contains(&d) => KINDS[d - FIND0].0.into(),
            _ if d >= TAG0 => TAGS[(d - TAG0).min(TAGS.len() - 1)].1.into(),
            _ if d == fs.home => "Casa".into(),
            _ if fs.exists(d) => fs.display_name(d),
            _ => "?".into(),
        }
    }

    fn open_item(&mut self, cx: &mut Ctx, id: Id) {
        if !cx.fs.exists(id) {
            return;
        }
        // Un archivio si apre estraendolo qui (GNOME File); se ne esce un altro archivio, resta scelto.
        let zip = !crate::apps::iso::ready() && self.scelta.is_none() && crate::archivi::zip(cx.fs, id);
        let Some(id) = (if zip { self.estrai(cx, id, false) } else { Some(id) }) else { return };
        if cx.fs.node(id).is_dir() {
            self.go(id);
        } else if self.scelta.is_some() {
            self.select_only(id);
            self.conferma(cx);
        } else if !zip || !crate::archivi::zip(cx.fs, id) {
            cx.reqs.push(Req::Open(id));
        }
    }

    /// Estrae l'archivio `z` qui e sceglie quel che n'esce (Ctrl+Z lo toglie); se non si legge lo dice.
    fn estrai(&mut self, cx: &mut Ctx, z: Id, a_pezzi: bool) -> Option<Id> {
        let fai = if a_pezzi { crate::archivi::estrai_a_pezzi } else { crate::archivi::estrai };
        let n = fai(cx.fs, z, cx.now_min);
        match n {
            Some(n) => {
                self.record(Op::Made(vec![n]));
                self.select_only(n);
            }
            None => cx.reqs.push(Req::Notify { app: AppKind::Files, title: "Archivio illeggibile".into(), body: cx.fs.node(z).name.clone() }),
        }
        n
    }

    fn select_only(&mut self, id: Id) {
        let p = self.pane_mut();
        p.sel = vec![id];
        p.anchor = Some(id);
    }

    fn start_rename(&mut self, fs: &Fs) {
        let sel = self.pane().sel.clone();
        if sel.len() > 1 {
            // Rinomina multipla (Dolphin): «#» diventa il numero, l'estensione resta.
            let n = &fs.node(sel[0]).name;
            let stem = n.rfind('.').filter(|&i| i > 0 && !fs.node(sel[0]).is_dir()).map_or(n.as_str(), |i| &n[..i]);
            self.brename = Some(TextField::new(&format!("{} #", stem)));
            return;
        }
        if let Some(&id) = sel.first() {
            if fs.exists(id) && (fs.bloccato(id).is_none() || fs.si_scrive(id) && !fs.mounted().contains(&id)) && crate::pacchetti::di(fs, id).is_none() {
                let name = fs.node(id).name.clone();
                let mut tf = TextField::new(&name);
                // Scelto il nome senza estensione: scrivendo lo si cambia subito (Dolphin, Explorer, Finder).
                tf.tutto();
                if let Some(dot) = name.rfind('.') {
                    if dot > 0 && !fs.node(id).is_dir() {
                        tf.cur = name[..dot].chars().count();
                    }
                }
                self.pane_mut().rename = Some((id, tf));
            }
        }
    }

    fn commit_rename(&mut self, cx: &mut Ctx) {
        if let Some((id, tf)) = self.pane_mut().rename.take() {
            let old = cx.fs.node(id).name.clone();
            match cx.fs.rename(id, &tf.text) {
                Err(e) => self.err = Some((e.into(), cx.now_ms)),
                Ok(()) if old != cx.fs.node(id).name && !cx.fs.si_scrive(id) => self.record(Op::Rename(vec![(id, old)])),
                Ok(()) => {}
            }
        }
    }

    /// Rinomina multipla: la prima serie di «#» diventa 1, 2, 3… con tante cifre quanti «#».
    fn batch_rename(&mut self, cx: &mut Ctx) {
        let Some(tf) = self.brename.take() else { return };
        let pat = tf.text.trim();
        let (a, run) = match pat.find('#') {
            Some(a) => (a, pat[a..].chars().take_while(|&c| c == '#').count()),
            None => (pat.len(), 0),
        };
        let mut done = Vec::new();
        for (k, id) in self.pane().sel.clone().into_iter().enumerate() {
            let old = cx.fs.node(id).name.clone();
            let ext = if cx.fs.node(id).is_dir() { "" } else { old.rfind('.').filter(|&i| i > 0).map_or("", |i| &old[i..]) };
            let num = format!("{:0w$}", k + 1, w = run.max(1));
            let name = if run > 0 { format!("{}{}{}{}", &pat[..a], num, &pat[a + run..], ext) } else { format!("{} {}{}", pat, num, ext) };
            match cx.fs.rename(id, &name) {
                Ok(()) if !cx.fs.si_scrive(id) => done.push((id, old)),
                Ok(()) => {}
                Err(e) => self.err = Some((e.into(), cx.now_ms)),
            }
        }
        if !done.is_empty() {
            self.record(Op::Rename(done));
        }
    }

    /// Per sempre (Maiusc+Canc, o Canc nel Cestino): il sistema chiede prima.
    fn elimina(&mut self, cx: &mut Ctx) {
        if !self.pane().sel.is_empty() {
            cx.reqs.push(Req::Elimina(self.pane().sel.clone()));
        }
    }

    fn trash_sel(&mut self, cx: &mut Ctx) {
        // Nel Cestino Canc elimina (Dolphin, Explorer, GNOME).
        // Sulle chiavette il Cestino non c'è: si elimina, dopo la domanda.
        if self.pane().sel.iter().any(|&i| cx.fs.exists(i) && (cx.fs.nel_cestino(i) || cx.fs.si_scrive(i))) {
            return self.elimina(cx);
        }
        let sel = core::mem::take(&mut self.pane_mut().sel);
        let moved: Vec<Id> = sel.into_iter().filter(|&id| cx.fs.trash_it(id).map_err(|e| self.err = Some((e.into(), cx.now_ms))).is_ok()).collect();
        if !moved.is_empty() {
            let t = if moved.len() == 1 { format!("«{}» nel Cestino", cx.fs.label(moved[0])) } else { format!("{} elementi nel Cestino", moved.len()) };
            self.toast = Some((t, cx.now_ms));
            self.doppi.clear();
            self.record(Op::Trash(moved));
        }
    }

    fn record(&mut self, op: Op) {
        self.undo.push(op);
        if self.undo.len() > 30 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Fa l'inversa di `op`, seleziona i file toccati e la restituisce per l'altra pila.
    fn invert(&mut self, cx: &mut Ctx, op: Op) -> Op {
        let fs = &mut *cx.fs;
        let (inv, ids) = match op {
            Op::Trash(v) => {
                v.iter().for_each(|&i| fs.restore(i));
                (Op::Made(v.clone()), v)
            }
            Op::Made(v) => {
                v.iter().for_each(|&i| {
                    let _ = fs.trash_it(i);
                });
                (Op::Trash(v), Vec::new())
            }
            Op::Rename(v) => {
                let w: Vec<(Id, String)> = v.into_iter().map(|(i, n)| (i, core::mem::replace(&mut fs.node_mut(i).name, n))).collect();
                let ids = w.iter().map(|x| x.0).collect();
                (Op::Rename(w), ids)
            }
            Op::Move(v) => {
                let w: Vec<(Id, Id)> = v.into_iter().map(|(i, d)| {
                    let o = fs.node(i).parent;
                    let _ = fs.move_to(i, d);
                    (i, o)
                }).collect();
                let ids = w.iter().map(|x| x.0).collect();
                (Op::Move(w), ids)
            }
        };
        self.pane_mut().sel = ids;
        self.toast = None;
        self.doppi.clear();
        inv
    }

    fn undo(&mut self, cx: &mut Ctx) {
        if let Some(op) = self.undo.pop() {
            let inv = self.invert(cx, op);
            self.redo.push(inv);
        }
    }

    fn redo(&mut self, cx: &mut Ctx) {
        if let Some(op) = self.redo.pop() {
            let inv = self.invert(cx, op);
            self.undo.push(inv);
        }
    }

    /// Copia o sposta in `dir` (Incolla, rilascio, Maiusc+F5/F6) e lo ricorda per Ctrl+Z.
    fn transfer(&mut self, cx: &mut Ctx, ids: &[Id], dir: Id, copy: bool) -> Vec<Id> {
        let (mut out, mut moved) = (Vec::new(), Vec::new());
        self.doppi.clear();
        // Da o verso una chiavetta si copia: l'originale resta.
        let copy = copy || dir != cx.fs.trash && ids.first().is_some_and(|&i| cx.fs.altro_disco(i, dir));
        for &id in ids {
            if !cx.fs.exists(id) || (!copy && cx.fs.node(id).parent == dir) {
                continue;
            }
            let from = cx.fs.node(id).parent;
            let gia = cx.fs.lookup(dir, &cx.fs.node(id).name).filter(|_| from != dir);
            let r = if copy { cx.fs.copy_to(id, dir, cx.now_min) } else { cx.fs.move_to(id, dir).map(|_| id) };
            match r {
                Ok(n) => {
                    out.push(n);
                    if !cx.fs.si_scrive(n) {
                        moved.push((n, from));
                    }
                    self.doppi.extend(gia.map(|g| (n, g)));
                }
                Err(e) => self.err = Some((e.into(), cx.now_ms)),
            }
        }
        // Ciò che è andato su una chiavetta non si annulla.
        if !moved.is_empty() {
            self.record(if copy { Op::Made(moved.iter().map(|m| m.0).collect()) } else { Op::Move(moved) });
        }
        if let Some(&(_, g)) = self.doppi.first() {
            let t = if self.doppi.len() == 1 { format!("«{}» c'era già: tenuti entrambi", cx.fs.label(g)) } else { format!("{} c'erano già: tenuti entrambi", self.doppi.len()) };
            self.toast = Some((t, cx.now_ms));
        }
        out
    }

    /// Il vecchio va nel Cestino e il nuovo prende il suo nome: Ctrl+Z, due volte, rimette tutto.
    fn sostituisci(&mut self, cx: &mut Ctx) {
        let (mut vecchi, mut nomi) = (Vec::new(), Vec::new());
        for (nuovo, vecchio) in core::mem::take(&mut self.doppi) {
            if !cx.fs.exists(nuovo) || !cx.fs.exists(vecchio) {
                continue;
            }
            let nome = cx.fs.node(vecchio).name.clone();
            if let Err(e) = cx.fs.trash_it(vecchio) {
                self.err = Some((e.into(), cx.now_ms));
                continue;
            }
            vecchi.push(vecchio);
            let era = cx.fs.node(nuovo).name.clone();
            match cx.fs.rename(nuovo, &nome) {
                Ok(()) => nomi.push((nuovo, era)),
                Err(e) => self.err = Some((e.into(), cx.now_ms)),
            }
        }
        if !vecchi.is_empty() {
            self.record(Op::Trash(vecchi));
        }
        if !nomi.is_empty() {
            self.record(Op::Rename(nomi));
        }
        self.toast = None;
    }

    fn paste(&mut self, cx: &mut Ctx) {
        let dir = self.pane().dir;
        if dir >= VIRT || !cx.fs.exists(dir) {
            return;
        }
        let (clip, cut) = cx.file_clip.clone();
        let copiato = cut && clip.first().is_some_and(|&i| cx.fs.altro_disco(i, dir));
        let new = self.transfer(cx, &clip, dir, !cut);
        if copiato && !new.is_empty() {
            self.err = Some(("Copiato: l'originale resta dov'era".into(), cx.now_ms));
        }
        if cut {
            cx.file_clip.0.clear();
        }
        self.pane_mut().sel = new;
    }

    /// Copia o sposta la selezione nella cartella dell'altra vista (Dolphin Maiusc+F5/F6).
    fn cross(&mut self, cx: &mut Ctx, copy: bool) {
        let t = self.tab();
        if t.panes.len() < 2 {
            return;
        }
        let other = t.panes[1 - t.active].dir;
        if other < VIRT && cx.fs.exists(other) {
            let sel = self.pane().sel.clone();
            self.transfer(cx, &sel, other, copy);
        }
    }

    /// Nuova cartella (F10) o nuovo file di testo, subito da rinominare.
    fn create(&mut self, cx: &mut Ctx, folder: bool) {
        let dir = self.pane().dir;
        if dir >= VIRT || !cx.fs.exists(dir) {
            return;
        }
        if cx.fs.si_scrive(dir) {
            let r = if folder { cx.fs.nuova_cartella(dir, "Cartella senza titolo", cx.now_min) } else { cx.fs.nuovo_file(dir, "Testo senza titolo.txt", cx.now_min) };
            match r {
                Ok(id) => {
                    self.select_only(id);
                    self.start_rename(cx.fs);
                }
                Err(e) => self.err = Some((e.into(), cx.now_ms)),
            }
            return;
        }
        if cx.fs.read_only(dir) {
            self.err = Some((cx.fs.perche(dir).into(), cx.now_ms));
            return;
        }
        if cx.fs.sigillata(dir) {
            self.err = Some((crate::fs::SIGILLATA.into(), cx.now_ms));
            return;
        }
        let id = if folder {
            cx.fs.mkdir(dir, "Cartella senza titolo", cx.now_min)
        } else {
            let n = cx.fs.free_name(dir, "Testo senza titolo.txt");
            cx.fs.add(dir, &n, Kind::Text(String::new()), 0, cx.now_min)
        };
        self.record(Op::Made(vec![id]));
        self.select_only(id);
        self.start_rename(cx.fs);
    }

    fn move_sel(&mut self, cx: &mut Ctx, dx: i32, dy: i32, extend: bool) {
        let items = self.items(cx.fs);
        if items.is_empty() {
            return;
        }
        let p = self.pane();
        let cur = p.sel.last().and_then(|s| items.iter().position(|i| i == s));
        let ni = match cur {
            None => if dx > 1 { items.len() - 1 } else { 0 },
            Some(c) if dy != 0 && p.view == View::Icons => {
                // Su e giù nella griglia, anche tra i gruppi: la cella più vicina della riga accanto.
                let r = p.cells.iter().find(|x| x.0 == items[c]).map_or(Rect::default(), |x| x.1);
                p.cells
                    .iter()
                    .filter(|x| if dy > 0 { x.1.y > r.y } else { x.1.y < r.y })
                    .min_by_key(|x| ((x.1.y - r.y).abs(), (x.1.x - r.x).abs()))
                    .and_then(|x| items.iter().position(|&i| i == x.0))
                    .unwrap_or(c)
            }
            Some(c) => (c as i32 + dx + dy).clamp(0, items.len() as i32 - 1) as usize,
        };
        if extend {
            self.fino_a(&items, ni);
        } else {
            self.select_only(items[ni]);
        }
        self.ensure_visible(items[ni]);
    }

    /// Maiusc: l'intervallo dall'àncora a `items[ni]`, che resta in coda (è da lì che si riparte).
    fn fino_a(&mut self, items: &[Id], ni: usize) {
        let p = self.pane_mut();
        let a = p.anchor.filter(|a| p.sel.contains(a)).or(p.sel.last().copied()).and_then(|a| items.iter().position(|&i| i == a)).unwrap_or(ni);
        p.anchor = Some(items[a]);
        p.sel = items[a.min(ni)..=a.max(ni)].to_vec();
        if ni < a {
            p.sel.reverse();
        }
    }

    /// Pag↑ e Pag↓: quante righe stanno in una schermata, meno una.
    fn pagina(&mut self, cx: &mut Ctx, dy: i32, extend: bool) {
        let p = self.pane();
        let n = p.cells.first().map_or(1, |c| p.rect.h / c.1.h.max(1) - 1).max(1);
        for _ in 0..n {
            self.move_sel(cx, 0, dy, extend);
        }
    }

    fn ensure_visible(&mut self, id: Id) {
        let p = self.pane_mut();
        if let Some((_, r)) = p.cells.iter().find(|c| c.0 == id) {
            let top = p.rect.y;
            if r.y < top {
                p.scroll -= top - r.y;
            } else if r.b() > p.rect.b() {
                p.scroll += r.b() - p.rect.b();
            }
            p.scroll = p.scroll.max(0);
        }
    }

    fn type_select(&mut self, cx: &mut Ctx, c: char) {
        if cx.now_ms.wrapping_sub(self.last_key.0) > 900 {
            self.last_key.1.clear();
        }
        self.last_key.0 = cx.now_ms;
        self.last_key.1.push(c);
        let pre = crate::fs::lower(&self.last_key.1);
        let items = self.items(cx.fs);
        if let Some(&id) = items.iter().find(|&&i| crate::fs::lower(cx.fs.label(i)).starts_with(&pre)) {
            self.select_only(id);
            self.ensure_visible(id);
        }
    }

    /// Frecce di lato nell'albero: a destra apre la cartella e poi ci entra, a sinistra la chiude o sale a quella
    /// che la contiene.
    fn ramo_key(&mut self, cx: &mut Ctx, id: Id, destra: bool) {
        let aperta = self.pane().expanded.iter().position(|&e| e == id);
        match aperta {
            Some(_) if destra => self.move_sel(cx, 0, 1, false),
            Some(i) => _ = self.pane_mut().expanded.remove(i),
            None if destra && cx.fs.node(id).is_dir() => self.pane_mut().expanded.push(id),
            None if !destra && Self::depth(cx.fs, self.pane(), id) > 0 => {
                let su = cx.fs.node(id).parent;
                self.select_only(su);
                self.ensure_visible(su);
            }
            None => {}
        }
    }

    /// Chiude la ricerca: il testo nella casella e il tipo se ne vanno.
    fn close_search(&mut self) {
        self.searching = false;
        self.search.set("");
    }

    /// Per le anteprime: barra della ricerca aperta con testo e tipo.
    pub fn search_for(&mut self, q: &str, kind: Option<usize>) {
        self.searching = true;
        let tipo = kind.map_or(String::new(), |k| format!("tipo:{} ", crate::fs::lower(KINDS[k].0)));
        self.search.set(&format!("{tipo}{q}"));
    }

    /// Freccia delle briciole (Dolphin): le sottocartelle di `d` in un menu.
    fn subdirs(&mut self, fs: &Fs, d: Id, at: Rect) {
        let items: Vec<(String, Act)> = fs
            .sorted(d, Sort::Name, false)
            .into_iter()
            .filter(|&c| fs.node(c).is_dir() && (self.hidden || !fs.hidden(c)))
            .take(18)
            .map(|c| (Self::dir_name(fs, c), Act::Go(c)))
            .collect();
        let cur = self.pane().dir;
        let sel = items.iter().position(|it| matches!(it.1, Act::Go(c) if fs.is_within(cur, c)));
        if !items.is_empty() {
            self.apri_menu(items, Some(Sym::Folder), sel, (at.x, at.b() + 2));
        }
    }

    /// Un menu del sistema sotto `at`; `sel` è la voce di adesso.
    fn apri_menu(&mut self, items: Vec<(String, Act)>, segno: Option<Sym>, sel: Option<usize>, at: (i32, i32)) {
        let v = items.iter().enumerate().map(|(k, it)| MenuItem { sym: segno, ..MenuItem::vera(it.0.clone(), VOCE + k as u16).on(sel == Some(k)) }).collect();
        self.voci = (Some(Chiede::Menu(v, at.0, at.1)), items.into_iter().map(|it| it.1).collect());
    }

    /// Per le anteprime: menu delle sottocartelle della cartella corrente.
    pub fn show_subdirs(&mut self, fs: &Fs) {
        let d = self.pane().dir;
        let r = self.crumbs.iter().rev().find(|c| c.2).map_or(Rect::new(300, 20, 10, 30), |c| c.0);
        self.subdirs(fs, d, r);
    }

    fn act(&mut self, cx: &mut Ctx, a: Act) {
        match a {
            Act::Go(d) => self.go(d),
            Act::Send(d) | Act::Move(d) => {
                let ids = self.pane().sel.clone();
                self.transfer(cx, &ids, d, matches!(a, Act::Send(_)));
            }
            Act::Tipo(i) => _ = self.scelta.as_mut().map(|s| s.q.kind = i),
        }
    }

    /// Etichette, valutazione e commento valgono per la selezione, o per la cartella mostrata.
    fn targets(&self) -> Vec<Id> {
        let s = &self.pane().sel;
        if s.is_empty() { self.info_id.into_iter().collect() } else { s.clone() }
    }

    fn commit_note(&mut self, fs: &mut Fs) {
        if let Some(tf) = self.note.take() {
            for i in self.targets() {
                fs.node_mut(i).note = tf.text.trim().into();
            }
        }
    }

    fn add_place(&mut self, fs: &Fs, d: Id) {
        if d < VIRT && fs.exists(d) && fs.node(d).is_dir() && !self.place_list(fs).iter().any(|p| p.1 == d) {
            self.user_places.push(d);
        }
    }

    // ------------------------------------------------------------ disegno

    /// Luoghi come Dolphin: Luoghi, Recenti, Cerca, Dispositivi, poi le etichette in uso.
    fn place_list(&self, fs: &Fs) -> Vec<(Option<&'static str>, Id)> {
        let mut v = vec![(Some("Luoghi"), fs.home)];
        v.extend([fs.apps, fs.desktop, fs.docs, fs.downloads, fs.pictures, fs.music, fs.movies].into_iter().chain(self.user_places.iter().copied().filter(|&d| fs.exists(d))).map(|d| (None, d)));
        v.push((None, fs.trash));
        // Con una chiavetta montata i Dispositivi salgono: è lì che si va a cercarla.
        let up = !fs.mounted().is_empty();
        if up {
            v.push((Some("Dispositivi"), ROOT));
            v.extend(fs.mounted().iter().map(|&d| (None, d)));
        }
        v.extend([(Some("Recenti"), RECENTS), (None, RECENT_DIRS), (Some("Cerca"), FIND0), (None, FIND0 + 1), (None, FIND0 + 2), (None, FIND0 + 3)]);
        if !up {
            v.push((Some("Dispositivi"), ROOT));
        }
        let used = fs.used_tags();
        let mut head = Some("Etichette");
        for i in (0..TAGS.len()).filter(|i| used & (1 << i) != 0) {
            v.push((head.take(), TAG0 + i));
        }
        v
    }

    /// Icona a colori dei Luoghi e delle schede (Dolphin), simbolo per le voci virtuali.
    fn place_icon(&self, cx: &mut Ctx, p: &mut Painter, id: Id, r: Rect) {
        let th = *cx.th;
        if id == ROOT || cx.fs.mounted().contains(&id) {
            draw_app(p, cx.icons, AppIcon::Disk, r);
        } else if id == cx.fs.trash {
            draw_app(p, cx.icons, if cx.fs.count(id) > 0 { AppIcon::TrashFull } else { AppIcon::Trash }, r);
        } else if id >= TAG0 {
            p.circle(r.cx(), r.cy(), r.w / 4 + 1, rgb(TAGS[(id - TAG0).min(TAGS.len() - 1)].0));
        } else if id >= VIRT {
            let s = match id {
                RECENTS | COPIE => Sym::Clock,
                RECENT_DIRS => Sym::Folder,
                _ => KINDS[(id - FIND0).min(3)].1,
            };
            draw_sym(p, cx.icons, s, r.inset(r.w / 8), th.accent);
        } else if cx.fs.exists(id) {
            self.draw_icon(cx, p, id, r);
        }
    }

    fn draw_sidebar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        self.side.clear();
        self.tree_r.clear();
        let cur = self.pane().dir;
        let bottom = if self.folders { r.y + r.h * 11 / 20 } else { r.b() };
        let mut els: Vec<El<Id>> = Vec::new();
        for (head, id) in self.place_list(cx.fs) {
            if let Some(h) = head {
                els.push(El::Aria(6));
                els.push(El::Occhiello(h.into()));
            }
            let v = Voce::new(id, Segno::Altro, &Self::dir_name(cx.fs, id), cur == id).fitta();
            // La barra c'è solo se il dato è vero.
            let uso = (id == ROOT).then(crate::sysinfo::disco).flatten();
            els.push(El::Voce(match uso {
                Some((_, pct)) => v.barra(pct as i32),
                None => v,
            }));
        }
        let mut lato = core::mem::take(&mut self.lato);
        lato.sul(r);
        lato.fino(bottom);
        let hot = self.hot;
        lato.righe_con(cx, p, r.y + 6, &els, &|&id| hot == Some((SIDE, id)), &mut |cx, p, id, ir| self.place_icon(cx, p, id, ir));
        self.side.extend(lato.aree().iter().map(|&(a, id)| (a, id)));
        self.lato = lato;
        if self.folders {
            self.draw_tree(cx, p, Rect::new(r.x, bottom, r.w, r.b() - bottom));
        }
    }

    /// Pannello Cartelle (Dolphin F7): albero dalla casa, aperto fino alla cartella corrente.
    fn draw_tree(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        ui::occhiello(p, r.x + 14, r.y + 8, r.w - 28, "Cartelle", &th);
        let row = th.row_h - 4;
        let k = row - 6;
        let cur = self.pane().dir;
        let chain = if cur < VIRT && cx.fs.exists(cur) { cx.fs.chain(cur) } else { Vec::new() };
        let mut y = r.y + th.fs_small + 18;
        let mut stack = vec![(cx.fs.home, 0)];
        while let Some((d, dep)) = stack.pop() {
            if y + row > r.b() {
                break;
            }
            let kids: Vec<Id> = cx.fs.sorted(d, Sort::Name, false).into_iter().filter(|&c| cx.fs.node(c).is_dir() && (self.hidden || !cx.fs.hidden(c))).collect();
            // Aperta da sola se sta sul percorso corrente; il triangolo la inverte.
            let open = (d == cx.fs.home || (chain.contains(&d) && d != cur)) != self.tree_open.contains(&d);
            let ir = Rect::new(r.x + 6, y, r.w - 12, row);
            let fg = ui::riga(p, ir, d == cur, self.hot == Some((SIDE, d)), &th);
            let (tr, x) = elenco::ramo(p, cx.icons, ir, dep, (!kids.is_empty()).then_some(open), d == cur, if d == cur { fg } else { th.text2 }, &th);
            if !kids.is_empty() {
                self.tree_r.push((tr, d));
            }
            let x = x - 15;
            self.draw_icon(cx, p, d, Rect::new(x + 15, ir.y + 3, k, k));
            p.text_fit(x + k + 20, ir.y + (row - th.fs * 5 / 4) / 2, th.fs, &Self::dir_name(cx.fs, d), fg, ir.r() - x - k - 28, Weight::Regular);
            self.side.push((ir, d));
            y += row;
            if open {
                stack.extend(kids.into_iter().rev().map(|c| (c, dep + 1)));
            }
        }
    }

    /// Barra del percorso di un riquadro (Dolphin): briciole da «Casa» e frecce con le sottocartelle.
    fn draw_crumbs(&mut self, cx: &mut Ctx, p: &mut Painter, lr: Rect, pi: usize, active: bool) {
        let th = *cx.th;
        let dir = self.tab().panes[pi].dir;
        p.rrect(lr, lr.h / 2, if active { th.sel_soft } else { fade(th.sel_soft, 90) });
        let fg = if active { th.text } else { th.text2 };
        let ty = lr.y + (lr.h - th.fs * 5 / 4) / 2;
        let mut chain = if dir < VIRT && cx.fs.exists(dir) { cx.fs.chain(dir) } else { Vec::new() };
        if let Some(k) = chain.iter().position(|&c| c == cx.fs.home) {
            chain.drain(..k);
        }
        if chain.is_empty() {
            let t = if self.searching && !self.search.text.is_empty() { format!("Ricerca: {}", self.search.text) } else { Self::dir_name(cx.fs, dir) };
            p.text_fit(lr.x + 10, ty, th.fs, &t, fg, lr.w - 20, Weight::Regular);
            return;
        }
        // Le ultime briciole che stanno nel campo.
        let names: Vec<String> = chain.iter().map(|&c| Self::dir_name(cx.fs, c)).collect();
        let ws: Vec<i32> = names.iter().map(|n| p.text_w(th.fs, n) + 20).collect();
        let mut first = 0;
        while ws[first..].iter().sum::<i32>() + 24 > lr.w && first + 1 < ws.len() {
            first += 1;
        }
        let mut x = lr.x + 8;
        if first == 0 && chain[0] == cx.fs.home {
            draw_sym(p, cx.icons, Sym::Home, Rect::new(x, lr.cy() - 6, 12, 12), fg);
            x += 16;
        }
        for (k, &c) in chain.iter().enumerate().skip(first) {
            let last = c == dir;
            let w = p.text_fit(x, ty, th.fs, &names[k], fg, lr.r() - x - 8, if last { Weight::Bold } else { Weight::Regular });
            self.crumbs.push((Rect::new(x - 4, lr.y, w + 7, lr.h), c, false, pi));
            x += w + 3;
            if x + 14 > lr.r() {
                break;
            }
            if !last || cx.fs.sorted(c, Sort::Name, false).iter().any(|&s| cx.fs.node(s).is_dir()) {
                let ar = Rect::new(x, lr.y, 14, lr.h);
                draw_sym(p, cx.icons, Sym::Chevron, ar.centered(8, 8), th.text3);
                self.crumbs.push((ar, c, true, pi));
            }
            x += 17;
        }
    }

    /// Il terminale nel posto sotto: si apre nella cartella che si guarda, o si chiude.
    fn terminale(&mut self, fs: &Fs) {
        let d = self.pane().dir;
        self.term_focus = self.term.take().is_none();
        self.term = self.term_focus.then(|| crate::apps::terminal::Terminal::panel(fs, if d < VIRT { d } else { fs.home }));
    }

    /// Il titolo del gruppo `g` in `r`, dentro `area`.
    fn titolo(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, area: Rect, g: &(usize, String, usize)) {
        if r.b() > area.y && r.y < area.b() {
            elenco::gruppo(p, cx.icons, r, &g.1, g.2, !self.chiusi.contains(&g.1), cx.th);
            self.gruppi_r.push((r.intersect(&area), g.1.clone()));
        }
    }

    /// Quanti sono e quanto pesano: quelli scelti, o tutti.
    fn totale(&self, fs: &Fs, p: &Pane, items: &[Id]) -> (String, String) {
        let v = if p.sel.is_empty() { items } else { &p.sel[..] };
        let size: u64 = v.iter().filter(|&&i| fs.exists(i) && (!p.sel.is_empty() || !fs.node(i).is_dir())).map(|&i| fs.size(i)).sum();
        let nd = items.iter().filter(|&&i| fs.node(i).is_dir()).count();
        let conto = if !p.sel.is_empty() {
            format!("{} di {} selezionati", v.len(), items.len())
        } else if p.dir == fs.apps {
            format!("{} app", items.len() - nd)
        } else {
            format!("{} {}, {} file", nd, if nd == 1 { "cartella" } else { "cartelle" }, items.len() - nd)
        };
        (conto, human_size(size))
    }

    fn draw_pane(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, pi: usize, active: bool) {
        if self.tab.panes[pi].dir == COPIE {
            return self.draw_copie(cx, p, r, pi);
        }
        let th = *cx.th;
        let pane = self.tab.panes[pi].clone();
        let (items, gruppi, fuori) = self.elenca(cx.fs, &pane);
        let mut teste = gruppi.iter().peekable();
        let mut cells = Vec::new();
        let old = p.clip_to(r);
        let area = r;
        let scroll = pane.scroll;
        let mut content_h;
        let sopra = self.hot;
        let hot = |id: Id| sopra == Some((pi, id));
        // Dove stava ciò che si porta resta l'incavo.
        let portati = self.carried().map_or(Vec::new(), |c| c.0);
        let via = |p: &mut Painter, id: Id, r: Rect| {
            let si = portati.contains(&id);
            if si {
                p.rrect(r, 8, ui::incavo(&th));
                p.stroke(r, 8, 1, th.sep);
            }
            si
        };
        match pane.view {
            View::Compact => {
                // Colonne di voci con icona piccola, scorrimento verticale (Dolphin «Compatta»).
                let rh = th.row_h;
                let colw = 220.min(area.w - 16).max(120);
                let cols = ((area.w - 16) / colw).max(1);
                let rows_per = ((items.len() as i32 + cols - 1) / cols).max(1);
                for (i, &id) in items.iter().enumerate() {
                    let (c, rr) = (i as i32 / rows_per, i as i32 % rows_per);
                    let row = Rect::new(area.x + 8 + c * colw, area.y + 8 + rr * rh - scroll, colw - 8, rh);
                    cells.push((id, row));
                    if row.b() < area.y || row.y > area.b() || via(p, id, row) {
                        continue;
                    }
                    ui::scelta(p, row, &th, pane.sel.contains(&id), active, hot(id));
                    let k = rh - 6;
                    self.draw_icon(cx, p, id, Rect::new(row.x + 4, row.y + 3, k, k));
                    if let Some((rid, tf)) = &pane.rename {
                        if *rid == id {
                            tf.draw(p, Rect::new(row.x + k + 8, row.y + 2, row.w - k - 10, rh - 4), true, &th);
                            continue;
                        }
                    }
                    p.text_fit(row.x + k + 10, row.y + (rh - th.fs * 5 / 4) / 2, th.fs, cx.fs.label(id), th.text, row.w - k - 14, Weight::Regular);
                }
                content_h = rows_per * rh + 16;
            }
            View::Icons => {
                let isz = self.icon;
                let ch = isz + th.fs * 3 + 10;
                let cols = ((area.w - 16) / (isz + 40)).max(1);
                let cw = (area.w - 16) / cols;
                let (mut col, mut y) = (0, area.y + 10 - scroll);
                for i in 0..=items.len() {
                    while let Some(g) = teste.next_if(|g| g.0 == i) {
                        if col > 0 {
                            col = 0;
                            y += ch;
                        }
                        self.titolo(cx, p, Rect::new(area.x + 8, y, area.w - 16, th.row_h), area, g);
                        y += th.row_h + 4;
                    }
                    let Some(&id) = items.get(i) else { break };
                    let cell = Rect::new(area.x + 8 + col * cw, y, cw, ch);
                    col += 1;
                    if col == cols {
                        col = 0;
                        y += ch;
                    }
                    cells.push((id, cell));
                    if cell.b() < area.y || cell.y > area.b() {
                        continue;
                    }
                    let sel = pane.sel.contains(&id);
                    let ir = Rect::new(cell.x + (cell.w - isz) / 2, cell.y + 4, isz, isz);
                    let lr = Rect::new(cell.x + 2, ir.b() + 6, cell.w - 4, th.fs + 6);
                    // Un solo riquadro per icona e nome (Dolphin).
                    let box_r = Rect::new(cell.x + 4, cell.y, cell.w - 8, lr.b() - cell.y + 3);
                    if via(p, id, box_r) {
                        continue;
                    }
                    ui::scelta(p, box_r, &th, sel, active, hot(id));
                    self.draw_icon(cx, p, id, ir);
                    // Segno per selezionare senza Ctrl, sul file sotto il puntatore (Dolphin).
                    if self.hot == Some((pi, id)) && isz >= 48 {
                        let mr = Rect::new(box_r.x + 4, box_r.y + 4, 18, 18);
                        p.circle(mr.cx(), mr.cy(), 9, if sel { th.accent } else { th.window });
                        p.ring(mr.cx(), mr.cy(), 9, 1, th.accent);
                        draw_sym(p, cx.icons, if sel { Sym::Minus } else { Sym::Plus }, mr.inset(5), if sel { th.window } else { th.accent });
                        self.mark_r = Some((mr, id));
                    }
                    if let Some((rid, tf)) = &pane.rename {
                        if *rid == id {
                            tf.draw(p, Rect::new(cell.x - 4, lr.y - 2, cell.w + 8, lr.h + 4), true, &th);
                            continue;
                        }
                    }
                    let name = cx.fs.label(id);
                    let tw = p.text_w(th.fs, name).min(lr.w - 4);
                    p.text_fit(lr.x + (lr.w - tw) / 2, lr.y + 2, th.fs, name, th.text, lr.w - 4, Weight::Regular);
                }
                content_h = y + if col > 0 { ch } else { 0 } + 10 + scroll - area.y;
            }
            View::List => {
                let rh = th.row_h;
                let (hdr, body) = area.split_top(rh);
                let (tot, body) = body.split_bottom(rh);
                self.tot_h = rh;
                let ordine = SORTS.iter().position(|s| *s == self.sort).map(|k| (k, self.desc));
                let celle = self.colonne.testa(p, cx.icons, hdr, &[("Nome", false), ("Data di modifica", false), ("Dimensione", true), ("Tipo", false)], ordine, &th);
                let (a, b) = self.totale(cx.fs, &pane, &[&items[..], &fuori].concat());
                self.colonne.totale(p, tot, &[(0, &a, false), (2, &b, true)], &th);
                let oc = p.clip_to(body);
                let mut y = body.y - scroll;
                for i in 0..=items.len() {
                    while let Some(g) = teste.next_if(|g| g.0 == i) {
                        self.titolo(cx, p, Rect::new(body.x + 6, y, body.w - 12, rh), body, g);
                        y += rh;
                    }
                    let Some(&id) = items.get(i) else { break };
                    let row = Rect::new(body.x, y, body.w, rh);
                    y += rh;
                    cells.push((id, row));
                    if row.b() < body.y || row.y > body.b() {
                        continue;
                    }
                    let sel = pane.sel.contains(&id);
                    let rr = row.inset_xy(6, 1);
                    if via(p, id, rr) {
                        continue;
                    }
                    if !sel && !hot(id) && i % 2 == 1 {
                        p.rrect(rr, 5, if th.dark { rgba(0xFFFFFF, 8) } else { rgba(0, 8) });
                    }
                    ui::scelta(p, rr, &th, sel, active, hot(id));
                    let n = cx.fs.node(id).clone();
                    let aperto = n.is_dir().then(|| pane.expanded.contains(&id));
                    let (_, x) = elenco::ramo(p, cx.icons, Rect::new(row.x + 2, row.y, row.w, rh), Self::depth(cx.fs, &pane, id), aperto, sel, th.text2, &th);
                    let k = rh - 8;
                    self.draw_icon(cx, p, id, Rect::new(x + 2, row.y + 4, k, k));
                    let c = |k: usize| Rect { y: row.y, ..celle[k] };
                    let nome = Rect::new(x + k + 2, row.y, celle[0].r() - x - k - 2, rh);
                    match &pane.rename {
                        Some((rid, tf)) if *rid == id => tf.draw(p, nome.inset_xy(2, 2), true, &th),
                        _ => Colonne::dato(p, nome, th.fs, cx.fs.label(id), th.text, false),
                    }
                    let sz = if n.is_dir() { format!("{} elementi", cx.fs.count(id)) } else { human_size(n.size) };
                    for (k, t, destra) in [(1, date_str(n.mtime, cx.now_min).as_str(), false), (2, sz.as_str(), true), (3, n.type_name(), false)] {
                        Colonne::dato(p, c(k), th.fs_small, t, th.text2, destra);
                    }
                }
                p.restore(oc);
                // Il riquadro conta anche i titoli e il totale, che non scorrono.
                content_h = y + scroll - body.y + 2 * rh;
            }
            View::Columns => {
                // Colonne di Miller dalla cartella utente (o dalla radice) fino alla cartella corrente.
                let mut chain: Vec<Id> = if pane.dir < VIRT && cx.fs.exists(pane.dir) { cx.fs.chain(pane.dir) } else { vec![cx.fs.home] };
                if chain.len() > 1 && cx.fs.is_within(pane.dir, cx.fs.home) {
                    let k = chain.iter().position(|&c| c == cx.fs.home).unwrap_or(0);
                    chain.drain(..k);
                }
                let colw = 200.min(area.w / 2).max(120);
                let total = (chain.len() as i32 + 1) * colw;
                let x0 = area.x - (total - area.w).max(0);
                let rh = th.row_h;
                for (ci, &d) in chain.iter().enumerate() {
                    let cr = Rect::new(x0 + ci as i32 * colw, area.y, colw, area.h);
                    let next = chain.get(ci + 1).copied();
                    let last = ci == chain.len() - 1;
                    let oc = p.clip_to(cr);
                    let kids: Vec<Id> = cx.fs.sorted(d, self.sort, self.desc).into_iter().filter(|&i| self.hidden || !cx.fs.hidden(i)).collect();
                    for (i, id) in kids.into_iter().enumerate() {
                        let row = Rect::new(cr.x, cr.y + 4 + i as i32 * rh, cr.w, rh);
                        if row.y > cr.b() {
                            break;
                        }
                        if last && via(p, id, row.inset_xy(5, 1)) {
                            cells.push((id, row));
                            continue;
                        }
                        let sel = if last { pane.sel.contains(&id) } else { Some(id) == next };
                        ui::scelta(p, row.inset_xy(5, 1), &th, sel, last && active, last && hot(id));
                        let k = rh - 8;
                        self.draw_icon(cx, p, id, Rect::new(row.x + 10, row.y + 4, k, k));
                        p.text_fit(row.x + k + 16, row.y + (rh - th.fs * 5 / 4) / 2, th.fs, cx.fs.label(id), th.text, cr.w - k - 40, Weight::Regular);
                        if cx.fs.node(id).is_dir() {
                            draw_sym(p, cx.icons, Sym::Chevron, Rect::new(row.r() - 18, row.cy() - 5, 10, 10), th.text3);
                        }
                        // Colonna precedente.
                        cells.push((if last { id } else { id | NAVIGA }, row));
                    }
                    p.restore(oc);
                    p.fill(Rect::new(cr.r() - 1, cr.y, 1, cr.h), th.sep);
                }
                // Ultima colonna: anteprima della selezione.
                let px = x0 + chain.len() as i32 * colw;
                if let Some(&s) = pane.sel.last().filter(|&&s| cx.fs.exists(s) && !cx.fs.node(s).is_dir()) {
                    self.draw_info(cx, p, Rect::new(px, area.y, colw.max(area.r() - px), area.h).inset(12), s);
                }
                content_h = area.h;
            }
        }
        if pane.sel.len() > 1 {
            content_h += ui::scelti_h(&th);
        }
        if items.is_empty() && gruppi.is_empty() && pane.view != View::Columns {
            let (s, t, f) = match () {
                _ if self.searching => (Sym::Search, "Nessun risultato", "Prova con meno parole, o cerca in un'altra cartella."),
                _ if pane.dir == cx.fs.trash => (Sym::Trash, "Il Cestino è vuoto", "Quello che butti resta qui finché non lo svuoti."),
                _ => (Sym::Folder, "Cartella vuota", "Trascina qui un file, o creane uno col tasto destro."),
            };
            let copie = pane.dir == cx.fs.trash && self.scelta.is_none();
            self.copie_r = ui::vuoto(p, cx.icons, area, s, t, f, copie.then_some("Cerca nelle copie"), &th);
        }
        if let Some(b) = self.band.filter(|_| active) {
            p.rrect(b, 2, fade(th.accent, 50));
            p.stroke(b, 2, 1, th.accent);
        }
        ui::scrollbar(p, area.inset(2), content_h, area.h, scroll, &th);
        p.restore(old);
        let pn = &mut self.tab.panes[pi];
        pn.cells = cells;
        pn.content_h = content_h;
        // La barra disegna un percorso per riquadro allineato a questi: se si spostano, ancora un giro.
        self.dirty |= core::mem::replace(&mut pn.rect, area).x != area.x;
    }

    /// Icona o miniatura vera (foto, fotogramma, copertina); solo icone con le anteprime spente.
    fn draw_icon(&self, cx: &mut Ctx, p: &mut Painter, id: Id, r: Rect) {
        let n = cx.fs.node(id);
        match n.kind {
            Kind::Image { .. } | Kind::Video { .. } if self.previews && r.w >= 20 => {
                let (aw, ah) = aspect(cx.fs, id);
                let (w, h) = if aw >= ah { (r.w, r.w * ah / aw) } else { (r.h * aw / ah, r.h) };
                let tr = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w.max(2), h.max(2));
                let d = p.dev(tr);
                let video = matches!(n.kind, Kind::Video { .. });
                p.shadow(tr, 2, 3, 1, rgba(0, 60));
                let b = cx.thumbs.get(cx.fs, id, d.w, d.h);
                p.image(b, tr, if r.w > 40 { 3 } else { 1 });
                if video && r.w >= 40 {
                    let k = r.w / 4;
                    p.circle(tr.cx(), tr.cy(), k / 2 + 3, rgba(0, 120));
                    draw_sym(p, cx.icons, Sym::Play, Rect::new(tr.cx() - k / 4 + 1, tr.cy() - k / 4, k / 2, k / 2), rgb(0xFFFFFF));
                }
            }
            Kind::Audio { .. } if self.previews && r.w >= 40 => {
                let d = p.dev(r.inset(r.w / 10));
                let b = cx.thumbs.get(cx.fs, id, d.w, d.h);
                p.shadow(r.inset(r.w / 10), 3, 3, 1, rgba(0, 60));
                p.image(b, r.inset(r.w / 10), 3);
                draw_sym(p, cx.icons, Sym::Music, r.inset(r.w * 35 / 100), rgba(0xFFFFFF, 220));
            }
            _ => {
                draw_app(p, cx.icons, icona_di(cx.fs, id), r);
                // Cartella di sistema: simbolo inciso sul davanti (più grande sulle icone piccole).
                if let Some(g) = cx.fs.glyph(id).filter(|_| r.w >= 16) {
                    let k = if r.w < 32 { r.w / 2 } else { r.w * 7 / 20 };
                    draw_sym(p, cx.icons, g, Rect::new(r.cx() - k / 2, r.y + r.h * 57 / 100 - k / 2, k, k), rgba(0x8C6A2E, 200));
                }
            }
        }
    }

    /// Pannello Informazioni (Dolphin): anteprima, dati, etichette, valutazione e commento.
    fn draw_info(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, id: Id) {
        let th = *cx.th;
        self.info_id = Some(id);
        let sel = self.pane().sel.clone();
        let many = sel.len() > 1;
        let k = (r.w - 60).min(r.h / 2).min(180);
        self.draw_icon(cx, p, id, Rect::new(r.cx() - k / 2, r.y + 8, k, k));
        let n = cx.fs.node(id).clone();
        let mut y = r.y + k + 20;
        let title = if many { format!("{} elementi selezionati", sel.len()) } else { Self::dir_name(cx.fs, id) };
        let tw = p.text_w(th.fs, &title).min(r.w);
        p.text_fit(r.cx() - tw / 2, y, th.fs, &title, th.text, r.w, Weight::Bold);
        y += th.fs + 16;
        let size = if many { human_size(sel.iter().filter(|&&s| cx.fs.exists(s)).map(|&s| cx.fs.size(s)).sum()) } else if n.is_dir() { format!("{} elementi", cx.fs.count(id)) } else { human_size(n.size) };
        let mut rows: Vec<(&str, String)> = vec![("Dimensione", size)];
        if !many {
            rows.insert(0, ("Tipo", n.type_name().into()));
            rows.push(("Modificato", date_str(n.mtime, cx.now_min)));
            rows.push(("Posizione", Self::dir_name(cx.fs, n.parent)));
            match &n.kind {
                Kind::Image { w, h, .. } => rows.push(("Dimensioni", format!("{} × {}", w, h))),
                Kind::Audio { artist, album, secs, .. } => {
                    rows.push(("Artista", artist.clone()));
                    rows.push(("Album", album.clone()));
                    rows.push(("Durata", format!("{}:{:02}", secs / 60, secs % 60)));
                }
                Kind::Video { secs, .. } => rows.push(("Durata", format!("{}:{:02}", secs / 60, secs % 60))),
                _ => {}
            }
        }
        // Campi dell'ispettore di sistema: etichetta piccola sopra il valore.
        for (a, b) in rows {
            if y + th.fs_small + th.fs + 4 > r.b() {
                return;
            }
            y = ui::campo(p, r.x, y, r.w, a, &b, &th);
        }
        let x = r.x;
        let lh = th.fs_small + 6;
        let label = |p: &mut Painter, y: i32, a: &str| {
            p.text(r.x, y, th.fs_small, a, th.text3);
        };
        let d = th.fs_small + 2;
        if y + 3 * lh + d * 2 + th.row_h + 16 > r.b() {
            return;
        }
        // Etichette, valutazione e commento: un clic li cambia per tutta la selezione.
        label(p, y, "Etichette");
        y += lh;
        for (i, (c, _)) in TAGS.iter().enumerate() {
            let cr = Rect::new(x + i as i32 * (d + 3), y, d, d);
            p.circle(cr.cx(), cr.cy(), d / 2, rgb(*c));
            if n.tags & (1 << i) == 0 {
                p.circle(cr.cx(), cr.cy(), d / 2 - 2, th.window);
            }
            self.tag_r.push((cr, i as u8));
        }
        y += d + 12;
        label(p, y, "Valutazione");
        y += lh;
        for s in 1..=5u8 {
            let sr = Rect::new(x + (s as i32 - 1) * (d + 4), y - 1, d + 2, d + 2);
            draw_sym(p, cx.icons, Sym::Star, sr, if n.rating >= s { th.accent } else { th.sep });
            self.star_r.push((sr, s));
        }
        y += d + 12;
        label(p, y, "Commento");
        y += lh;
        let nr = Rect::new(x - 4, y - 5, r.r() - x + 4, th.row_h);
        match &self.note {
            Some(tf) => tf.draw(p, nr, true, &th),
            None if n.note.is_empty() => {
                p.text_fit(x, y, th.fs_small, "Aggiungi un commento…", th.accent, r.r() - x, Weight::Regular);
            }
            None => {
                p.text_fit(x, y, th.fs_small, &n.note, th.text, r.r() - x, Weight::Regular);
            }
        }
        self.note_r = nr;
        y += th.row_h + 6;
        if let (false, Kind::Text(t) | Kind::Code(t)) = (many, &n.kind) {
            let tr = Rect::new(r.x, y, r.w, (r.b() - y).max(0));
            p.rrect(tr, 6, th.field);
            let oc = p.clip_to(tr.inset(6));
            for (i, l) in t.lines().take(20).enumerate() {
                p.text_ex(tr.x + 8, tr.y + 6 + i as i32 * (th.fs_small + 4), th.fs_small, l, th.text2, crate::text::Face::Mono, Weight::Regular);
            }
            p.restore(oc);
        }
    }

    /// Barra della ricerca (Dolphin) sotto gli strumenti: nome o contenuto, da qui o ovunque, tipo.
    /// Il testo si scrive nella casella del titolo.
    fn draw_search(&mut self, cx: &mut Ctx, p: &mut Painter, sb: Rect) {
        let th = *cx.th;
        self.sbar.clear();
        p.fill(sb, th.toolbar);
        p.fill(Rect::new(sb.x, sb.b() - 1, sb.w, 1), th.sep);
        let h = th.row_h;
        let fy = sb.y + (sb.h - h) / 2;
        let chips = [
            ("Nome", 1, !self.s_body),
            ("Contenuto", 2, self.s_body),
            ("Da qui", 3, !self.s_all),
            ("Ovunque", 4, self.s_all),
        ];
        let mut x = sb.x + 10;
        for (i, (label, id, on)) in chips.into_iter().enumerate() {
            x += if i == 2 { 10 } else { 0 };
            let w = p.text_w(th.fs_small, label) + 20;
            if x + w > sb.r() - 8 {
                break;
            }
            let cr = Rect::new(x, fy + 2, w, h - 4);
            p.rrect(cr, cr.h / 2, if on { fade(th.accent, 60) } else { th.sel_soft });
            p.text_center(cr, th.fs_small, label, th.text, if on { Weight::Bold } else { Weight::Regular });
            self.sbar.push((cr, id));
            x += w + 4;
        }
    }

    fn pane_at(&self, x: i32, y: i32) -> Option<usize> {
        self.tab().panes.iter().position(|p| p.rect.inset_xy(0, -40).contains(x, y))
    }

    fn hit(&self, x: i32, y: i32) -> Option<Id> {
        self.pane().cells.iter().find(|(_, r)| r.contains(x, y)).map(|c| c.0)
    }

    /// File sotto il puntatore in uno qualsiasi dei riquadri.
    fn hit_any(&self, x: i32, y: i32) -> Option<(usize, Id)> {
        self.tab().panes.iter().enumerate().filter(|(_, p)| p.rect.contains(x, y)).find_map(|(i, p)| p.cells.iter().find(|c| c.1.contains(x, y)).map(|c| (i, c.0)))
    }
}

/// Titolo di un gruppo (Dolphin): nome e filo.
/// L'ordine delle colonne nella vista Dettagli.
const SORTS: [Sort; 4] = [Sort::Name, Sort::Date, Sort::Size, Sort::Kind];

impl App for Files {
    fn carried(&self) -> Option<(Vec<Id>, Rect)> {
        matches!(self.drag, FDrag::Item { moving: true, .. }).then(|| self.preso.clone())
    }
    fn si_porta(&self, x: i32, y: i32) -> bool {
        self.hit_any(x, y).is_some()
    }
    fn paint_carried(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let (th, id) = (*cx.th, self.preso.0[0]);
        let nome = String::from(cx.fs.label(id));
        if self.pane().view == View::Icons {
            let tw = p.text_w(th.fs, &nome).min(r.w - 8);
            self.draw_icon(cx, p, id, Rect::new(r.x + (r.w - self.icon) / 2, r.y + 4, self.icon, self.icon));
            p.text_fit(r.x + (r.w - tw) / 2, r.y + self.icon + 12, th.fs, &nome, th.text, r.w - 8, Weight::Regular);
        } else {
            let k = r.h - 8;
            self.draw_icon(cx, p, id, Rect::new(r.x + 8, r.y + 4, k, k));
            p.text_fit(r.x + k + 16, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &nome, th.text, r.w - k - 24, Weight::Regular);
        }
    }
    /// Un luogo, la cartella sotto il puntatore, o quella mostrata nel riquadro (Dolphin).
    fn posa(&self, fs: &Fs, x: i32, y: i32) -> Option<(Rect, Id, bool)> {
        let dir = |d: Id| d < VIRT && fs.exists(d) && fs.node(d).is_dir();
        if let Some(&(r, d)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            return dir(d).then_some((r.inset(4), d, false));
        }
        let pn = &self.tab().panes[self.pane_at(x, y)?];
        let cella = pn.cells.iter().find(|c| c.1.contains(x, y)).map(|c| (c.0 & !NAVIGA, c.1)).filter(|c| dir(c.0) && !self.preso.0.contains(&c.0));
        match cella {
            Some((d, r)) => Some((r.intersect(&pn.rect).inset(4), d, false)),
            None => dir(pn.dir).then_some((pn.rect.inset(8), pn.dir, true)),
        }
    }
    fn riceve(&mut self, cx: &mut Ctx, ids: &[Id], dir: Id, copia: bool) {
        if dir == cx.fs.trash {
            self.pane_mut().sel = ids.to_vec();
            return self.trash_sel(cx);
        }
        let copia = copia || ids.first().is_some_and(|&i| cx.fs.altro_disco(i, dir));
        let new = self.transfer(cx, ids, dir, copia);
        // Sulle chiavette non c'è «Annulla», quindi nemmeno il biglietto che lo offre.
        if !new.is_empty() && self.doppi.is_empty() && !cx.fs.si_scrive(dir) {
            self.toast = Some((crate::desk::spostati(new.len(), copia), cx.now_ms));
        }
        if self.pane().dir == dir {
            self.pane_mut().sel = new;
        }
    }
    /// Fermandosi su una cartella con qualcosa in mano: si apre.
    fn give(&mut self, d: Id) -> bool {
        self.go(d);
        true
    }

    fn kind(&self) -> AppKind {
        self.scelta.as_ref().map_or(AppKind::Files, |s| s.app)
    }
    fn chiede(&mut self) -> Option<Chiede> {
        if let Some(m) = self.voci.0.take() {
            return Some(m);
        }
        let mut f = self.scelta.as_ref()?.filo.borrow_mut();
        // Scelto, o il programma non c'è più.
        if f.scelto.is_some() || alloc::rc::Rc::strong_count(&self.scelta.as_ref()?.filo) == 1 {
            return Some(Chiede::Chiudi);
        }
        core::mem::take(&mut f.davanti).then_some(Chiede::Davanti)
    }
    fn chiudi(&mut self) -> bool {
        self.rispondi(Scelto::Niente);
        true
    }
    /// La cartella anche mentre si cerca: il testo è nella casella (e il titolo non si allunga
    /// facendo scendere gli strumenti saliti).
    fn title(&self, fs: &Fs) -> String {
        match &self.scelta {
            Some(s) if !s.q.title.is_empty() => s.q.title.clone(),
            Some(s) => if s.q.save { say("Salva", "Save") } else if s.q.folder { say("Scegli una cartella", "Choose a folder") } else { say("Apri", "Open") }.into(),
            None => Self::dir_name(fs, self.pane().dir),
        }
    }
    fn qui(&self) -> Option<Id> {
        Some(self.pane().dir)
    }
    fn segno(&self, fs: &Fs) -> Option<Sym> {
        Some(match self.pane().dir {
            d if d == fs.home => Sym::Home,
            d if d == fs.trash => Sym::Trash,
            RECENTS | COPIE => Sym::Clock,
            _ => Sym::Folder,
        })
    }
    /// Una scheda nuova o riaperta: cartella, vista, pannelli, icone (`open_tab`).
    fn restore(&mut self, saved: &str) {
        let v: Vec<usize> = saved.split(' ').filter_map(|n| n.parse().ok()).collect();
        if let &[d, k, places, info, folders, icon] = &v[..] {
            self.tab.panes = vec![Pane { view: VIEWS.get(k).copied().unwrap_or(View::Icons), ..Pane::new(d) }];
            (self.places, self.info, self.folders, self.icon) = (places == 1, info == 1, folders == 1, icon as i32);
        }
    }
    fn size(&self) -> (i32, i32) {
        if self.scelta.is_some() { (760, 500) } else { (920, 560) }
    }
    fn min_size(&self) -> (i32, i32) {
        (360, 240)
    }
    fn typing(&self) -> bool {
        self.campo_aperto() || self.scelta.as_ref().is_some_and(|s| s.q.save)
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // L'avviso con «Annulla» se ne va da solo dopo 8 s; Ctrl+Z resta valido.
        let gone = self.toast.as_ref().is_some_and(|t| cx.now_ms.wrapping_sub(t.1) >= 8000);
        if gone {
            self.toast = None;
        }
        // Se ciò che si poteva sostituire non c'è più, il suo biglietto se ne va.
        let vano = !self.doppi.is_empty() && !self.doppi.iter().any(|d| cx.fs.exists(d.0) && !cx.fs.nel_cestino(d.0));
        if vano {
            self.doppi.clear();
            self.toast = None;
        }
        let copie = self.passo_copie(cx);
        core::mem::take(&mut self.dirty) | gone | vano | copie
    }
    /// Barra laterale (Luoghi, F9) e ispettore (Informazioni, Ctrl+Alt+I): i tasti li mette il sistema;
    /// sul foglio stretto l'ispettore non ci sta e il tasto non c'è.
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [Some((144, if self.stretto { self.side_over } else { self.places })), Some((125, self.info)), Some((141, self.term.is_some()))]
    }
    fn filtri(&self, fs: &Fs) -> Vec<Filtro> {
        let gia = haiku_testo::filtri(&self.search.text).0;
        let gia: Vec<_> = gia.iter().map(|f| haiku_testo::filtro(f)).collect();
        let v = fs.all_of(self.da(fs), |_| true).into_iter().filter(|&i| (self.hidden || !fs.hidden(i)) && gia.iter().all(|f| self.passa(fs, i, f))).collect::<Vec<_>>();
        FILTRI.iter().map(|&(f, s)| (f, s, haiku_testo::filtro(f))).map(|(f, s, letto)| Filtro::new(f, s, v.iter().filter(|&&i| self.passa(fs, i, &letto)).count())).collect()
    }
    /// Cerca nel titolo (Ivan 21/12/2026): sotto gli strumenti restano nome o contenuto, e dove; il tipo è un filtro.
    fn cerca(&self) -> Option<(TextField, String)> {
        let stato = match self.trovati {
            _ if !self.searching || self.search.text.is_empty() => String::new(),
            0 => crate::lang::say("Nessun risultato", "No results").into(),
            n => format!("{n} {}", crate::lang::say(if n == 1 { "trovato" } else { "trovati" }, "found")),
        };
        Some((self.search.clone(), stato))
    }
    fn cerca_mut(&mut self) -> Option<&mut TextField> {
        Some(&mut self.search)
    }
    fn campi(&mut self) -> Vec<&mut TextField> {
        if self.term_focus {
            return Vec::new();
        }
        let t = &mut self.tab;
        let r = t.panes[t.active].rename.as_mut().map(|r| &mut r.1);
        let nome = self.scelta.as_mut().filter(|s| s.q.save).map(|s| &mut s.nome);
        r.into_iter().chain(&mut self.loc_edit).chain(&mut self.filter).chain(&mut self.brename).chain(&mut self.note).chain(nome).collect()
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        if k == Key::Esc {
            self.close_search();
        } else {
            self.searching = true;
            self.search.key(k, m);
            // Il titolo si disegna prima della vista: il conto si fa subito.
            self.trovati = if self.pane().dir == COPIE { self.conta_copie() } else { self.items(cx.fs).len() };
        }
    }
    fn cerca_su(&mut self, su: bool) {
        self.searching |= su;
    }
    /// Tasti di Dolphin prima del sistema: F3 divisa, F4 terminale, F5 ricarica, F6 percorso, F7
    /// cartelle, F9 luoghi, F10 nuova cartella, F12 anteprime, Ctrl+H nascosti.
    fn claims(&self, k: Key, m: Mods) -> bool {
        matches!(k, Key::F(3..=7 | 9 | 10 | 12))
            || (m.ctrl && !m.sup && !m.alt && matches!(k, Key::Char('h' | 'H')))
    }
    fn selected(&self) -> Option<Id> {
        self.pane().sel.last().copied()
    }
    fn status(&self) -> Option<&str> {
        // Nella vista Dettagli lo dice già la riga del totale.
        Some(self.status.as_str()).filter(|_| self.pane().view != View::List)
    }

    fn scelti(&self) -> Option<Scelti> {
        let p = self.pane();
        if p.sel.len() < 2 || self.scelta.is_some() {
            return None;
        }
        let v = |n, k, id, s| MenuItem::new(n, k, id).sym(s);
        let mut verbi = if self.cestino {
            vec![v("Ripristina", "", 208, Sym::Back)]
        } else {
            vec![v("Sposta in…", "", 215, Sym::Folder), v("Invia a…", "", 210, Sym::Share), v("Copia", "Ctrl C", 206, Sym::Copy), v("Comprimi", "", 211, Sym::Archivio), v("Rinomina…", "F2", 203, Sym::Rename), v("Sposta nel Cestino", "Canc", 205, Sym::Trash)]
        };
        if self.paragonabili.is_some() {
            verbi.insert(4, v("Confronta", "", 216, Sym::Split));
        }
        let sotto = if p.view == View::List { self.tot_h } else { 0 };
        Some(Scelti { area: p.rect.split_bottom(sotto).1, conto: format!("{} {}", p.sel.len(), say("scelti", "selected")), verbi, lascia: 214, accanto: None })
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    fn riga_su(&mut self, su: bool, _dx: i32) {
        self.su = su;
    }
    /// Barra di Dolphin: indietro, avanti, viste, Dividi, percorso (uno per riquadro); Cerca è la
    /// casella del titolo.
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        self.crumbs.clear();
        let b = (th.title_h * 6 / 10).max(14);
        let y = r.y + (r.h - b) / 2;
        let mut x = r.x + 8;
        let pn = self.pane().clone();
        let [nav, viste, dividi, percorso] = self.mostra();
        for (s, id, on) in [(Sym::Back, 1u8, !pn.back.is_empty()), (Sym::Forward, 2, !pn.fwd.is_empty())].into_iter().filter(|_| nav) {
            let br = Rect::new(x, y, b, b);
            if on {
                ui::icon_button(p, cx.icons, br, s, false, &th);
            } else {
                draw_sym(p, cx.icons, s, br.inset(b * 9 / 40), th.spento);
            }
            self.tool.push((br, id));
            x += b + 2;
        }
        x += if nav { 8 } else { 0 };
        let rx = r.r() - if self.su { 4 } else { 6 };
        let segw = b * 3 + 6;
        let resto = if percorso { 300 } else { 0 };
        if viste && rx - x >= segw + resto {
            let seg = Rect::new(x, y, segw, b);
            ui::segmented(p, cx.icons, seg, &[Sym::Grid, Sym::Tabs, Sym::List], VIEWS.iter().position(|v| *v == pn.view).unwrap_or(0), &th);
            for i in 0..3 {
                self.tool.push((ui::seg_rect(seg, 3, i), 20 + i as u8));
            }
            x = seg.r() + 8;
        }
        // Dividi a sola icona, come gli altri tasti (Ivan 21/12/2026): la parola nel cartellino.
        if dividi && rx - x >= b + resto * 4 / 5 {
            let br = Rect::new(x, y, b, b);
            ui::icon_button(p, cx.icons, br, Sym::Split, self.split(), &th);
            self.tool.push((br, 12));
            x = br.r() + 8;
        }
        if !percorso {
            return;
        }
        // Percorso: nella vista divisa uno per riquadro, allineati ai riquadri (Dolphin 22.08).
        let loc = Rect::new(x, y - 2, (rx - x).max(40), b + 4);
        let t = self.tab();
        let (active, n) = (t.active, t.panes.len());
        let mid = if n > 1 { t.panes[1].rect.x } else { 0 };
        let navs: Vec<(Rect, usize)> = if n > 1 && mid - 8 - loc.x >= 110 && loc.r() - mid - 4 >= 110 {
            vec![(Rect::new(loc.x, loc.y, mid - 8 - loc.x, loc.h), 0), (Rect::new(mid + 4, loc.y, loc.r() - mid - 4, loc.h), 1)]
        } else {
            vec![(loc, active)]
        };
        for (lr, pi) in navs {
            match &self.loc_edit {
                Some(tf) if pi == active => tf.draw(p, lr, true, &th),
                _ => self.draw_crumbs(cx, p, lr, pi, pi == active || n == 1),
            }
            self.tool.push((lr, 30 + pi as u8));
        }
    }

    fn fascia(&self, fs: &Fs) -> Option<Fascia> {
        if self.scelta.is_some() {
            return self.fascia_scelta(fs);
        }
        if self.pane().dir == COPIE {
            return Some(Fascia {
                sym: Sym::Clock,
                testo: "Non sono più nel Cestino, ma le copie automatiche li hanno ancora.".into(),
                avviso: false,
                verbo: Some(("Torna al Cestino".into(), 137, ui::Peso::Normale)),
                chiudi: None,
            });
        }
        (self.pane().dir == fs.trash && !fs.trash_items().is_empty()).then(|| Fascia {
            sym: Sym::Trash,
            testo: "Quello che butti resta qui finché non lo svuoti.".into(),
            avviso: false,
            verbo: Some(("Svuota il Cestino".into(), 157, ui::Peso::Grave)),
            chiudi: None,
        })
    }
    fn riga(&self, _p: &mut Painter, th: &crate::theme::Theme) -> Option<[i32; 5]> {
        // Come `toolbar`: le viste vengono se restano 300 punti al percorso, Dividi se ne restano 240.
        // Lassù è alta quanto l'intestazione lascia (i pulsanti restano centrati).
        let b = (th.title_h * 6 / 10).max(14);
        let largo = self.mostra().into_iter().zip([2 * b + 12, 3 * b + 14, b + 8, 306]).map(|(si, w)| if si { w } else { 0 }).sum::<i32>();
        Some([0, 0, 8 + largo, th.title_h.min(th.head_h - 8), th.title_h])
    }

    fn pezzi(&self) -> Vec<MenuItem> {
        PEZZI.iter().map(|&(id, l, s)| MenuItem::new(l, "", id).sym(s)).collect()
    }
    fn senza(&mut self, tolti: &[u16]) {
        if self.tolti != tolti {
            self.tolti = tolti.into();
        }
    }
    fn pezzo_in(&self, x: i32, y: i32) -> Option<u16> {
        let id = self.tool.iter().find(|(r, _)| r.contains(x, y))?.1;
        Some(PEZZI[match id {
            1 | 2 => 0,
            20..=23 => 1,
            12 => 2,
            _ => 3,
        }].0)
    }

    /// I tasti della barra sono a sola icona: nome e tasto nel cartellino.
    fn cartellino(&self, x: i32, y: i32) -> Option<(Rect, String)> {
        let &(r, id) = self.tool.iter().find(|(r, _)| r.contains(x, y))?;
        let (l, k) = match id {
            1 => ("Indietro", "Alt ←"),
            2 => ("Avanti", "Alt →"),
            12 => ("Dividi la vista", "F3"),
            20 => ("Icone", "Ctrl 1"),
            21 => ("Compatta", "Ctrl 2"),
            22 => ("Dettagli", "Ctrl 3"),
            _ => return None,
        };
        Some((r, format!("{} · {}", crate::lang::tr(l), crate::lang::tr(k))))
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else {
            return false;
        };
        match id {
            1 => self.back(),
            2 => self.forward(),
            12 => self.toggle_split(),
            20..=23 => self.set_view(VIEWS[(id - 20) as usize]),
            30 | 31 => {
                self.focus_pane((id - 30) as usize);
                match self.crumbs.iter().find(|c| c.0.contains(x, y)).copied() {
                    Some((r, d, true, _)) => self.subdirs(cx.fs, d, r),
                    Some((_, d, false, _)) => self.go(d),
                    None => self.edit_location(cx.fs),
                }
            }
            _ => {}
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = *cx.th;
        self.now = cx.now_min;
        // Una chiavetta staccata o espulsa si porta via le sue cartelle: si torna a Casa.
        for p in self.tab.panes.iter_mut().filter(|p| p.dir < VIRT && !cx.fs.exists(p.dir)) {
            p.dir = cx.fs.home;
            p.sel.clear();
        }
        self.cestino = self.pane().dir == cx.fs.trash;
        self.paragonabili = match self.pane().sel[..] {
            [a, b] if !self.cestino => {
                let t = |f: Id| cx.fs.get(f).and_then(|n| super::confronto::tipo(&n.kind, &n.name).map(|t| (t, n.mtime)));
                t(a).zip(t(b)).filter(|(x, y)| x.0 == y.0).map(|(x, y)| if x.1 <= y.1 { (a, b) } else { (b, a) })
            }
            _ => None,
        };
        self.incolla = !cx.file_clip.0.is_empty();
        self.tag_r.clear();
        self.star_r.clear();
        self.note_r = Rect::default();
        self.mark_r = None;
        self.gruppi_r.clear();
        self.colonne.via();
        self.info_id = None;
        // Dolphin: la barra va da bordo a bordo; sotto, la barra laterale di sistema (isola).
        self.stretto = !crate::stile::lato_a_fianco(r.w);
        self.side_over &= self.stretto;
        // Ispettore (regola di sistema): a fianco se ci sta, se no sopra il contenuto da destra (più sotto).
        let barra = !self.stretto && (self.places || self.folders);
        self.info_sopra = self.info && r.w - if barra { ui::LATO } else { 0 } < ui::ISPETTORE + crate::stile::CONTENUTO_MIN;
        let [sb, iw] = ui::larghi(p, r.w, [barra, self.info && !self.info_sopra]);
        if sb > 0 {
            let sr = ui::posto(p, 0, Rect::new(r.x, r.y + 1, sb, r.h - 1), &th);
            self.draw_sidebar(cx, p, sr);
        } else {
            self.side.clear();
            self.lato.togli();
            self.tree_r.clear();
        }
        let mut body = Rect::new(r.x + sb, r.y + 1, r.w - sb, r.h - 1);
        self.sbar.clear();
        self.copie_r = Rect::default();
        if self.searching && self.pane().dir != COPIE {
            let (sbr, rest) = body.split_top(th.row_h + 14);
            body = rest;
            self.draw_search(cx, p, sbr);
        }
        // Filtro, rinomina multipla e terminale integrato in basso (Dolphin); lo stato va nella riga
        // in fondo che disegna il sistema.
        let mut main = self.riga_scelta(cx, p, body);
        for k in 0..2 {
            let (tf, label) = match k {
                0 => (self.filter.as_ref(), String::from("Filtro:")),
                _ => (self.brename.as_ref(), format!("Rinomina {} elementi:", self.pane().sel.len())),
            };
            let Some(tf) = tf else { continue };
            let (fb, rest) = main.split_bottom(th.row_h + 8);
            main = rest;
            p.fill(fb, th.toolbar);
            p.fill(Rect::new(fb.x, fb.y, fb.w, 1), th.sep);
            let w = p.text_fit(fb.x + 12, fb.y + (fb.h - th.fs * 5 / 4) / 2, th.fs, &label, th.text2, 200, Weight::Regular);
            let fr = Rect::new(fb.x + 22 + w, fb.y + 4, (fb.w - w - 250).clamp(80, 360), fb.h - 8);
            tf.draw(p, fr, !self.term_focus, &th);
            if k == 1 {
                p.text_fit(fr.r() + 12, fb.y + (fb.h - th.fs_small * 5 / 4) / 2, th.fs_small, "«#» diventa 1, 2, 3", th.text3, fb.r() - fr.r() - 20, Weight::Regular);
            }
        }
        (self.term_r, self.term_x) = (Rect::default(), Rect::default());
        if self.term.is_some() {
            // Il posto sotto, dalla barra laterale al bordo, con lo stesso vuoto attorno.
            let (tr, rest) = main.split_bottom(ui::alto(p, main.h));
            main = rest;
            let k = if sb > 0 { ui::ISOLA } else { 0 };
            (self.term_r, self.term_x) = ui::sotto(p, cx.icons, Rect::new(tr.x - k, tr.y, tr.w + k, tr.h), crate::lang::tr("Terminale"), &th);
            let tf = focus && self.term_focus;
            if let Some(t) = self.term.as_mut() {
                t.draw(cx, p, self.term_r, tf);
            }
        }
        let (mut info_r, main) = main.split_right(iw);
        if self.term.is_some() && iw > 0 {
            // Il terminale a tutta altezza copre anche l'ispettore.
            info_r = if main.h > 0 { Rect { h: info_r.h + ui::ISOLA, ..info_r } } else { Rect::default() };
        }
        let np = self.tab().panes.len();
        let active = self.tab().active;
        for i in 0..np {
            let pw = main.w / np as i32;
            let pr = Rect::new(main.x + i as i32 * pw, main.y, pw - if i + 1 < np { 1 } else { 0 }, main.h);
            self.draw_pane(cx, p, pr, i, focus && i == active);
            if i + 1 < np {
                p.fill(Rect::new(pr.r(), pr.y, 1, pr.h), th.sep);
            }
        }
        // Selezione: solo ciò che si vede (ricerca, filtro, nascosti cambiano l'elenco).
        let (mut items, _, fuori) = self.elenca(cx.fs, self.pane());
        self.pane_mut().sel.retain(|s| items.contains(s));
        // Ispettore di sistema (isola a destra, con la ×).
        self.info_x = Rect::default();
        if !info_r.is_empty() {
            let ir = ui::posto(p, 1, info_r, &th);
            let d = self.pane().dir;
            match self.pane().sel.last().copied().filter(|&s| cx.fs.exists(s)).or(Some(d).filter(|&d| d < VIRT && cx.fs.exists(d))) {
                Some(s) => self.draw_info(cx, p, ir.inset(16), s),
                None => p.text_center(ir, th.fs_small, "Nessuna selezione", th.text3, Weight::Regular),
            }
            self.info_x = ui::chiudi(p, cx.icons, ir, &th);
        }
        // Stato: conteggio e dimensione (Dolphin).
        items.extend(fuori);
        let copie = self.pane().dir == COPIE;
        self.trovati = if copie { self.conta_copie() } else { items.len() };
        let (conto, peso) = self.totale(cx.fs, self.pane(), &items);
        self.status = if self.pane().sel.is_empty() { if copie { self.stato_copie() } else { conto } } else { format!("{conto} ({peso})") };
        // Spazio libero (Dolphin); su una chiavetta in sola lettura si dice quello.
        let d = self.pane().dir;
        let su_volume = d < VIRT && cx.fs.read_only(d);
        if su_volume && self.pane().sel.is_empty() && !cx.fs.si_scrive(d) {
            self.status = format!("{} · {}", self.status, crate::lang::tr(cx.fs.perche(d)));
        }
        let libero = || if su_volume { cx.fs.spazio_di(d).filter(|_| cx.fs.si_scrive(d)).map(|x| x.0) } else { crate::sysinfo::disco().map(|x| x.0) };
        if let Some(liberi) = self.pane().sel.is_empty().then(libero).flatten() {
            self.status = format!("{} · {} {}", self.status, human_size(liberi), crate::lang::say("liberi", "free"));
        }
        // Foglio stretto: F9 apre la barra laterale sopra il contenuto, con un velo.
        let sotto_riga = Rect::new(r.x, r.y + 1, r.w, r.h - 1);
        if self.side_over {
            let (_, sr) = ui::sopra(p, sotto_riga, 0, &th);
            self.draw_sidebar(cx, p, sr);
        }
        // Foglio stretto: l'ispettore si apre sopra il contenuto, da destra, con un velo e l'ombra.
        self.info_x = if self.info_sopra { Rect::default() } else { self.info_x };
        self.info_rect = Rect::default();
        if self.info_sopra {
            let (col, ir) = ui::sopra(p, sotto_riga, 1, &th);
            let d = self.pane().dir;
            match self.pane().sel.last().copied().filter(|&s| cx.fs.exists(s)).or(Some(d).filter(|&d| d < VIRT && cx.fs.exists(d))) {
                Some(s) => self.draw_info(cx, p, ir.inset(16), s),
                None => p.text_center(ir, th.fs_small, "Nessuna selezione", th.text3, Weight::Regular),
            }
            self.info_x = ui::chiudi(p, cx.icons, ir, &th);
            self.info_rect = col;
        }
        // Avviso con «Annulla» dopo il Cestino, d'inchiostro sulla carta.
        self.toast_r = Rect::default();
        if let Some((t, _)) = &self.toast {
            self.toast_r = if self.doppi.is_empty() {
                ui::biglietto(p, main, t, true, &th)
            } else {
                ui::biglietto_verbo(p, main, t, Some(crate::lang::tr("Sostituisci")), &th)
            };
        }
        // Errore temporaneo.
        if let Some((e, t)) = &self.err {
            if cx.now_ms.wrapping_sub(*t) < 3000 {
                ui::biglietto(p, main, e, false, &th);
            }
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        self.mouse = (x, y);
        self.now = cx.now_min;
        if self.toast_r.contains(x, y) {
            if self.doppi.is_empty() {
                self.undo(cx);
            } else {
                self.sostituisci(cx);
            }
            return;
        }
        if self.tipo_giu(x, y) {
            return;
        }
        if self.info_x.contains(x, y) || (self.info_sopra && !self.info_rect.contains(x, y)) {
            self.info = false;
            return;
        }
        if self.side_over {
            if let Some(&(_, d)) = self.tree_r.iter().find(|(r, _)| r.contains(x, y)) {
                if let Some(i) = self.tree_open.iter().position(|&e| e == d) {
                    self.tree_open.remove(i);
                } else {
                    self.tree_open.push(d);
                }
                return;
            }
            if self.lato.piega(x, y) {
                return;
            }
            self.side_over = false;
            if let Some(&(_, id)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
                self.go(id);
            }
            return;
        }
        // Pannello Informazioni: etichette, valutazione e commento per tutta la selezione.
        if let Some(&(_, k)) = self.tag_r.iter().find(|(r, _)| r.contains(x, y)) {
            let t = self.targets();
            let on = t.iter().all(|&i| cx.fs.node(i).tags & (1 << k) != 0);
            for i in t {
                let n = cx.fs.node_mut(i);
                n.tags = if on { n.tags & !(1 << k) } else { n.tags | 1 << k };
            }
            return;
        }
        if let Some(&(_, s)) = self.star_r.iter().find(|(r, _)| r.contains(x, y)) {
            let t = self.targets();
            let same = t.iter().all(|&i| cx.fs.node(i).rating == s);
            for i in t {
                cx.fs.node_mut(i).rating = if same { 0 } else { s };
            }
            return;
        }
        if self.note_r.contains(x, y) {
            if let Some(id) = self.info_id.filter(|_| self.note.is_none()) {
                self.note = Some(TextField::new(&cx.fs.node(id).note));
            }
            return;
        }
        self.commit_note(cx.fs);
        if let Some(&(_, k)) = self.sbar.iter().find(|(r, _)| r.contains(x, y)) {
            match k {
                1 | 2 => self.s_body = k == 2,
                _ => self.s_all = k == 4,
            }
            self.trovati = if self.pane().dir == COPIE { self.conta_copie() } else { self.items(cx.fs).len() };
            return;
        }
        self.ctx_id = None;
        if self.term_x.contains(x, y) {
            return self.terminale(cx.fs);
        }
        self.term_focus = self.term_r.contains(x, y);
        if self.term_focus {
            return;
        }
        self.loc_edit = None;
        if self.pane().rename.is_some() {
            self.commit_rename(cx);
        }
        if let Some(&(_, d)) = self.tree_r.iter().find(|(r, _)| r.contains(x, y)) {
            if let Some(i) = self.tree_open.iter().position(|&e| e == d) {
                self.tree_open.remove(i);
            } else {
                self.tree_open.push(d);
            }
            return;
        }
        if self.lato.piega(x, y) {
            return;
        }
        if let Some(&(_, id)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            self.go(id);
            return;
        }
        if let Some(pi) = self.pane_at(x, y) {
            self.focus_pane(pi);
        }
        if self.copie_r.contains(x, y) {
            return self.vai_copie();
        }
        if self.giu_copie(cx, x, y, clicks) {
            return;
        }
        match self.colonne.premi(x, y, clicks) {
            Some(Testa::Ordina(k)) => {
                self.desc = self.sort == SORTS[k] && !self.desc;
                self.sort = SORTS[k];
                return;
            }
            Some(Testa::Bordo) => return,
            None => {}
        }
        if let Some((_, g)) = self.gruppi_r.iter().find(|(r, _)| r.contains(x, y)) {
            match self.chiusi.iter().position(|c| c == g) {
                Some(i) => _ = self.chiusi.remove(i),
                None => self.chiusi.push(g.clone()),
            }
            return;
        }
        // Segno «+»: aggiunge o toglie dalla selezione senza Ctrl (Dolphin).
        if let Some((mr, id)) = self.mark_r.filter(|(mr, _)| mr.contains(x, y)) {
            let _ = mr;
            let p = self.pane_mut();
            match p.sel.iter().position(|&s| s == id) {
                Some(i) => {
                    p.sel.remove(i);
                }
                None => p.sel.push(id),
            }
            return;
        }
        // Triangolo dell'albero nella vista Dettagli.
        if self.pane().view == View::List {
            if let Some(&(id, row)) = self.pane().cells.iter().find(|(_, r)| r.contains(x, y)) {
                let dep = Self::depth(cx.fs, self.pane(), id);
                if cx.fs.node(id).is_dir() && x < row.x + dep * elenco::RAMO + 26 {
                    let p = self.pane_mut();
                    match p.expanded.iter().position(|&e| e == id) {
                        Some(i) => {
                            p.expanded.remove(i);
                        }
                        None => p.expanded.push(id),
                    }
                    return;
                }
            }
        }
        match self.hit(x, y) {
            Some(id) if id & NAVIGA != 0 => {
                // Colonna precedente: apri quella cartella.
                let id = id & !NAVIGA;
                if cx.fs.node(id).is_dir() {
                    self.go(id);
                } else {
                    self.go(cx.fs.node(id).parent);
                    self.select_only(id);
                }
            }
            Some(id) => {
                if clicks >= 2 {
                    self.open_item(cx, id);
                    return;
                }
                if m.cmd() {
                    let p = self.pane_mut();
                    match p.sel.iter().position(|&s| s == id) {
                        Some(i) => {
                            p.sel.remove(i);
                        }
                        None => {
                            p.sel.push(id);
                            p.anchor = Some(id);
                        }
                    }
                } else if m.shift {
                    let items = self.items(cx.fs);
                    if let Some(b) = items.iter().position(|&i| i == id) {
                        self.fino_a(&items, b);
                    }
                } else {
                    if !self.pane().sel.contains(&id) {
                        self.select_only(id);
                    }
                    // Colonne: un clic su cartella apre la colonna successiva.
                    if self.pane().view == View::Columns && cx.fs.node(id).is_dir() {
                        self.go(id);
                        return;
                    }
                }
                self.drag = FDrag::Item { x, y, moving: false };
            }
            None => {
                if !m.cmd() && !m.shift {
                    self.pane_mut().sel.clear();
                }
                if matches!(self.pane().view, View::Icons | View::List) {
                    self.drag = FDrag::Band { x, y };
                }
            }
        }
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        self.mouse = (x, y);
        if self.colonne.tira(x) {
            return;
        }
        match self.drag {
            FDrag::Item { x: sx, y: sy, moving } => {
                if moving || !crate::stile::mosso(x - sx, y - sy) {
                    return;
                }
                // Prima quello preso: è lui che si vede. Una riga lunga si porta corta.
                let Some(id) = self.hit(sx, sy) else { return };
                let mut v = self.pane().sel.clone();
                v.retain(|&i| i != id);
                v.insert(0, id);
                let icone = self.pane().view == View::Icons;
                let c = self.pane().cells.iter().find(|c| c.0 == id).map_or(Rect::default(), |c| c.1);
                let r = if icone { Rect::new(c.x + 4, c.y, c.w - 8, self.icon + cx.th.fs + 19) } else { Rect::new(c.x.max(sx - 200), c.y, c.w.min(260), c.h) };
                self.preso = (v, r);
                self.drag = FDrag::Item { x: sx, y: sy, moving: true };
            }
            FDrag::Band { x: sx, y: sy } => {
                let b = Rect::new(sx.min(x), sy.min(y), (x - sx).abs(), (y - sy).abs());
                self.band = Some(b);
                let sel: Vec<Id> = self.pane().cells.iter().filter(|(_, r)| !r.intersect(&b).is_empty()).map(|c| c.0).collect();
                self.pane_mut().sel = sel;
            }
            FDrag::None => {}
        }
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.band = None;
        self.drag = FDrag::None;
        self.colonne.lascia();
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.lato.wheel(x, y, d) {
            return;
        }
        if let Some(pi) = self.pane_at(x, y) {
            let pn = &mut self.tab.panes[pi];
            let max = (pn.content_h - pn.rect.h).max(0);
            pn.scroll = (pn.scroll - d * 16).clamp(0, max);
        }
    }

    /// Passaggio del puntatore (Dolphin): luogo o file sotto il puntatore.
    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.mouse = (x, y);
        let mut hot = None;
        if let Some(&(_, id)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            hot = Some((SIDE, id));
        } else {
            hot = self.hit_any(x, y);
        }
        if hot != self.hot {
            self.hot = hot;
            self.dirty = true;
        }
        if self.term_focus || self.campi().iter().any(|c| c.sotto(x, y)) {
            Cursor::Text
        } else if self.colonne.sul_bordo(x, y) {
            Cursor::ResizeH
        } else {
            Cursor::Arrow
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.now = cx.now_min;
        if self.side_over && k == Key::Esc {
            self.side_over = false;
            return true;
        }
        if self.info_sopra && k == Key::Esc {
            self.info = false;
            return true;
        }
        if self.tasto_scelta(cx, k, m) {
            return true;
        }
        // Terminale integrato: riceve i tasti finché ha il fuoco (Esc lo lascia).
        if self.term_focus {
            if k == Key::Esc || k == Key::F(4) {
                self.term_focus = false;
                if k == Key::F(4) {
                    self.term = None;
                }
                return true;
            }
            if let Some(t) = self.term.as_mut() {
                return t.key(cx, k, m);
            }
        }
        // Campi a riga: commento, rinomina multipla, percorso.
        if let Some(tf) = self.note.as_mut() {
            match k {
                Key::Enter => self.commit_note(cx.fs),
                Key::Esc => self.note = None,
                _ => {
                    tf.key(k, m);
                }
            }
            return true;
        }
        if let Some(tf) = self.brename.as_mut() {
            match k {
                Key::Enter => self.batch_rename(cx),
                Key::Esc => self.brename = None,
                _ => {
                    tf.key(k, m);
                }
            }
            return true;
        }
        if let Some(tf) = self.loc_edit.as_mut() {
            match k {
                Key::Enter => self.commit_location(cx),
                Key::Esc => self.loc_edit = None,
                _ => {
                    tf.key(k, m);
                }
            }
            return true;
        }
        if let Some(tf) = self.filter.as_mut() {
            match k {
                Key::Esc => {
                    self.filter = None;
                    return true;
                }
                Key::Char(_) | Key::Backspace | Key::Delete if !m.cmd() => {
                    tf.key(k, m);
                    return true;
                }
                _ => {}
            }
        }
        if self.tasto_copie(cx, k, m) {
            return true;
        }
        // Scorciatoie di Dolphin (e alcune del Finder), non mentre si scrive.
        let cmd = m.cmd();
        if self.pane().rename.is_none() {
            let done = match k {
                Key::F(3) if m.ctrl => {
                    let n = self.tab().panes.len();
                    let a = self.tab().active;
                    self.focus_pane((a + 1) % n);
                    true
                }
                Key::F(3) => {
                    self.toggle_split();
                    true
                }
                Key::F(5) if m.shift => {
                    self.cross(cx, true);
                    true
                }
                Key::F(6) if m.shift => {
                    self.cross(cx, false);
                    true
                }
                Key::F(5) => true,
                Key::F(6) => {
                    self.edit_location(cx.fs);
                    true
                }
                Key::F(7) => {
                    self.folders = !self.folders;
                    true
                }
                Key::F(9) => {
                    if self.stretto {
                        self.side_over = !self.side_over;
                        self.info &= !self.side_over;
                    } else {
                        self.places = !self.places;
                    }
                    true
                }
                Key::F(10) => {
                    self.create(cx, true);
                    true
                }
                Key::F(12) => {
                    self.previews = !self.previews;
                    true
                }
                Key::Enter if m.alt => {
                    let p = self.pane();
                    cx.reqs.push(Req::Proprieta(p.sel.first().copied().unwrap_or(p.dir)));
                    true
                }
                Key::Char('h' | 'H') if m.ctrl && !m.shift => {
                    self.hidden = !self.hidden;
                    true
                }
                Key::Char('.') if m.alt => {
                    self.hidden = !self.hidden;
                    true
                }
                Key::Char('z' | 'Z') if cmd && m.shift => {
                    self.redo(cx);
                    true
                }
                Key::Char('z' | 'Z') if cmd => {
                    self.undo(cx);
                    true
                }
                Key::Char('t' | 'T') if cmd && m.shift => {
                    cx.reqs.push(Req::Riapri);
                    true
                }
                Key::Home if m.alt => {
                    self.go(cx.fs.home);
                    true
                }
                Key::Char('l') if cmd => {
                    self.edit_location(cx.fs);
                    true
                }
                Key::Char('g' | 'G') if cmd && m.shift => {
                    self.edit_location(cx.fs);
                    true
                }
                // L'ispettore come quello del Finder (Cmd+Opt+I): Alt+Invio è il foglio Proprietà.
                Key::Char('i') if m.ctrl && m.alt => {
                    self.info = !self.info;
                    self.side_over &= !self.info;
                    true
                }
                Key::Char('i') if m.ctrl && !m.sup => {
                    self.filter = Some(TextField::default());
                    true
                }
                Key::F(4) => {
                    self.terminale(cx.fs);
                    true
                }
                Key::Char(c) if cmd && m.shift && "dDhHoOaA".contains(c) => {
                    let d = match c.to_ascii_lowercase() {
                        'd' => cx.fs.desktop,
                        'h' => cx.fs.home,
                        'o' => cx.fs.docs,
                        _ => cx.fs.apps,
                    };
                    self.go(d);
                    true
                }
                Key::Char('l') if cmd && m.alt => {
                    self.go(cx.fs.downloads);
                    true
                }
                Key::Char('[') | Key::Char('è') if cmd => {
                    self.back();
                    true
                }
                Key::Char(']') if cmd => {
                    self.forward();
                    true
                }
                Key::Char('o') if cmd => {
                    if let Some(&s) = self.pane().sel.first() {
                        self.open_item(cx, s);
                    }
                    true
                }
                Key::Char('y') if cmd => {
                    if let Some(&s) = self.pane().sel.first() {
                        cx.reqs.push(Req::QuickLook(s));
                    }
                    true
                }
                Key::Backspace if cmd && m.shift => {
                    cx.reqs.push(Req::Svuota);
                    true
                }
                _ => false,
            };
            if done {
                return true;
            }
        }
        if let Some((_, tf)) = &mut self.pane_mut().rename {
            match k {
                Key::Enter => self.commit_rename(cx),
                Key::Esc => self.pane_mut().rename = None,
                _ => {
                    tf.key(k, m);
                }
            }
            return true;
        }
        let sel = self.pane().sel.clone();
        match k {
            Key::Left if cmd || m.alt => self.back(),
            Key::Right if cmd || m.alt => self.forward(),
            Key::Up if cmd || m.alt => self.go_up(cx.fs),
            Key::Down if cmd => {
                if let Some(&s) = sel.first() {
                    self.open_item(cx, s);
                }
            }
            Key::Left | Key::Right if self.pane().view == View::List && sel.len() == 1 => self.ramo_key(cx, sel[0], k == Key::Right),
            Key::Left => self.move_sel(cx, -1, 0, m.shift),
            Key::Right => self.move_sel(cx, 1, 0, m.shift),
            Key::Up => self.move_sel(cx, 0, -1, m.shift),
            Key::Down => self.move_sel(cx, 0, 1, m.shift),
            Key::Home => self.move_sel(cx, -(1 << 20), 0, m.shift),
            Key::End => self.move_sel(cx, 1 << 20, 0, m.shift),
            Key::PgUp => self.pagina(cx, -1, m.shift),
            Key::PgDn => self.pagina(cx, 1, m.shift),
            Key::Enter => {
                if let Some(&s) = sel.first() {
                    self.open_item(cx, s);
                }
            }
            Key::Esc if sel.len() > 1 => self.pane_mut().sel.clear(),
            Key::Esc if self.searching => self.close_search(),
            Key::F(2) => self.start_rename(cx.fs),
            Key::Char(' ') if !cmd => {
                if let Some(&s) = sel.first() {
                    cx.reqs.push(Req::QuickLook(s));
                }
            }
            Key::Delete if m.shift => self.elimina(cx),
            Key::Backspace | Key::Delete if cmd || k == Key::Delete => self.trash_sel(cx),
            // Indietro (Dolphin, Windows).
            Key::Backspace => self.back(),
            Key::Char('a' | 'A') if cmd && m.shift => {
                let all = self.items(cx.fs);
                self.pane_mut().sel = all.into_iter().filter(|i| !sel.contains(i)).collect();
            }
            Key::Char('a') if cmd => {
                let all = self.items(cx.fs);
                self.pane_mut().sel = all;
            }
            Key::Char('c' | 'x') if cmd => *cx.file_clip = (sel, k == Key::Char('x')),
            Key::Char('v') if cmd => self.paste(cx),
            Key::Char('d') if cmd => {
                let dir = self.pane().dir;
                if dir < VIRT {
                    self.transfer(cx, &sel, dir, true);
                }
            }
            Key::Char('N') if cmd => self.create(cx, true),
            Key::Char('n') if cmd && m.shift => self.create(cx, true),
            Key::Char('t') if cmd => self.open_tab(cx, self.pane().dir),
            Key::Char('f') if cmd => {
                self.searching = true;
                cx.reqs.push(Req::Cerca(true));
            }
            Key::Char(c @ '1'..='4') if cmd => self.set_view(VIEWS[c as usize - '1' as usize]),
            Key::Char('+') if cmd => self.icon = (self.icon + 16).min(128),
            Key::Char('-') if cmd => self.icon = (self.icon - 16).max(32),
            Key::Char('0') if cmd => self.icon = 64,
            Key::Char(c) if !cmd && c.is_alphanumeric() => self.type_select(cx, c),
            Key::Tab if self.split() => {
                let a = self.tab().active;
                self.focus_pane(1 - a);
            }
            _ => return false,
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let v = self.pane().view;
        let sp = self.split();
        let mut vista = vec![
            MenuItem::new("Icone", "Ctrl 1", 120).on(v == View::Icons),
            MenuItem::new("Compatta", "Ctrl 2", 121).on(v == View::Compact),
            MenuItem::new("Dettagli", "Ctrl 3", 122).on(v == View::List),
            MenuItem::new("Colonne", "Ctrl 4", 123).on(v == View::Columns),
            MenuItem::new("Zoom avanti", "Ctrl +", 168),
            MenuItem::new("Zoom indietro", "Ctrl -", 169),
            MenuItem::sep(),
            MenuItem::new("Ordina per nome", "", 126).on(self.sort == Sort::Name),
            MenuItem::new("Ordina per data", "", 127).on(self.sort == Sort::Date),
            MenuItem::new("Ordina per dimensione", "", 128).on(self.sort == Sort::Size),
            MenuItem::new("Ordina per tipo", "", 129).on(self.sort == Sort::Kind),
            MenuItem::new("Ordine inverso", "", 172).on(self.desc),
            MenuItem::sep(),
        ];
        vista.extend(GROUPS.iter().enumerate().map(|(i, (g, n))| MenuItem::new(n, "", 161 + i as u16).on(self.group == *g)));
        vista.extend([
            MenuItem::sep(),
            MenuItem::new("Anteprime", "F12", 158).on(self.previews),
            MenuItem::new("Mostra i file nascosti", "Ctrl H", 143).on(self.hidden),
            MenuItem::sep(),
            MenuItem::new("Dividi la vista", "F3", 138).on(sp),
            MenuItem::new("Luoghi", "F9", 144).on(self.places),
            MenuItem::new("Cartelle", "F7", 159).on(self.folders),
            MenuItem::new("Informazioni", "Ctrl Alt I", 125).on(self.info),
            MenuItem::new("Terminale", "F4", 141).on(self.term.is_some()),
        ]);
        vec![
            (
                "File",
                vec![
                    MenuItem::new("Nuova finestra", "Ctrl N", 100),
                    MenuItem::new("Nuova scheda", "Ctrl T", 101),
                    MenuItem::new("Riapri la scheda chiusa", "Ctrl Maiusc T", 167),
                    MenuItem::sep(),
                    MenuItem::new("Nuova cartella…", "F10", 102),
                    MenuItem::new("Nuovo file di testo…", "", 166),
                    MenuItem::sep(),
                    MenuItem::new("Apri", "Invio", 103),
                    MenuItem::new("Anteprima rapida", "Spazio", 104),
                    MenuItem::new("Rinomina…", "F2", 105),
                    MenuItem::new("Duplica qui", "Ctrl D", 106),
                    MenuItem::new("Sposta nel Cestino", "Canc", 107),
                    MenuItem::sep(),
                    MenuItem::new("Aggiungi ai Luoghi", "", 155),
                    MenuItem::new("Proprietà", "Alt Invio", 146),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new(say("Annulla", "Undo"), "Ctrl Z", 115).enabled(!self.undo.is_empty()),
                    MenuItem::new(say("Ripeti", "Redo"), "Ctrl Maiusc Z", 150).enabled(!self.redo.is_empty()),
                    MenuItem::sep(),
                    MenuItem::new("Taglia", "Ctrl X", 110),
                    MenuItem::new("Copia", "Ctrl C", 111),
                    MenuItem::new("Incolla", "Ctrl V", 112).enabled(self.incolla),
                    MenuItem::sep(),
                    MenuItem::new("Copia nell'altra vista", "Maiusc F5", 151).enabled(sp),
                    MenuItem::new("Sposta nell'altra vista", "Maiusc F6", 152).enabled(sp),
                    MenuItem::sep(),
                    MenuItem::new("Seleziona tutto", "Ctrl A", 113),
                    MenuItem::new("Inverti la selezione", "Ctrl Maiusc A", 160),
                    MenuItem::sep(),
                    MenuItem::new("Cerca", "Ctrl F", 114),
                    MenuItem::new("Filtro", "Ctrl I", 140).on(self.filter.is_some()),
                ],
            ),
            ("Vista", vista),
            (
                "Vai",
                vec![
                    MenuItem::new("Indietro", "Alt ←", 130),
                    MenuItem::new("Avanti", "Alt →", 131),
                    MenuItem::new("Cartella superiore", "Alt ↑", 132),
                    MenuItem::new("Modifica percorso", "Ctrl L", 142),
                    MenuItem::sep(),
                    MenuItem::new("Casa", "Alt Home", 139),
                    MenuItem::new("File recenti", "", 133),
                    MenuItem::new("Posizioni recenti", "", 145),
                    MenuItem::new("Documenti", "", 134),
                    MenuItem::new("Scrivania", "", 135),
                    MenuItem::new("Download", "", 136),
                    MenuItem::new("Cestino", "", 137),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.now = cx.now_min;
        let sel = self.pane().sel.clone();
        let first = sel.first().copied();
        let dir = self.pane().dir;
        match id {
            VOCE.. => {
                if let Some(a) = self.voci.1.get((id - VOCE) as usize).copied() {
                    self.act(cx, a);
                }
            }
            scelta::FATTO => self.conferma(cx),
            scelta::NIENTE => self.rispondi(Scelto::Niente),
            100 => cx.reqs.push(Req::Launch(AppKind::Files)),
            101 => self.open_tab(cx, self.pane().dir),
            102 | 200 => self.create(cx, true),
            166 => self.create(cx, false),
            168 => self.icon = (self.icon + 16).min(128),
            169 => self.icon = (self.icon - 16).max(32),
            103 | 201 => {
                if let Some(s) = first {
                    self.open_item(cx, s);
                }
            }
            104 | 202 => {
                if let Some(s) = first {
                    cx.reqs.push(Req::QuickLook(s));
                }
            }
            105 | 203 => self.start_rename(cx.fs),
            106 | 204 if dir < VIRT => {
                self.transfer(cx, &sel, dir, true);
            }
            107 | 205 => self.trash_sel(cx),
            110 | 111 | 206 => *cx.file_clip = (sel, id == 110),
            112 | 207 => self.paste(cx),
            113 => self.pane_mut().sel = self.items(cx.fs),
            160 => self.pane_mut().sel = self.items(cx.fs).into_iter().filter(|i| !sel.contains(i)).collect(),
            114 => {
                self.searching = true;
                cx.reqs.push(Req::Cerca(true));
            }
            115 => self.undo(cx),
            150 => self.redo(cx),
            151 | 152 => self.cross(cx, id == 151),
            120..=123 => self.set_view(VIEWS[(id - 120) as usize]),
            161..=165 => {
                self.group = GROUPS[(id - 161) as usize].0;
                self.chiusi.clear();
            }
            139 => self.go(cx.fs.home),
            143 => self.hidden = !self.hidden,
            // Luoghi, anche dal tasto di sistema: sul foglio stretto si apre sopra il contenuto (F9).
            144 if self.stretto => {
                self.side_over = !self.side_over;
                self.info &= !self.side_over;
            }
            144 => self.places = !self.places,
            159 => self.folders = !self.folders,
            158 => self.previews = !self.previews,
            // «Proprietà»: il foglio del sistema, del file scelto o della cartella (Dolphin).
            146 => cx.reqs.push(Req::Proprieta(first.unwrap_or(dir))),
            153 | 171 => {
                if let Some(d) = self.ctx_id.take().or(first) {
                    self.open_tab(cx, d);
                }
            }
            154 => {
                if let Some(d) = self.ctx_id.take().or(first) {
                    cx.reqs.push(Req::Open(d));
                }
            }
            170 => {
                if let Some(d) = self.ctx_id.take() {
                    self.go(d);
                }
            }
            155 => {
                let d = self.ctx_id.take().or(first.filter(|&f| cx.fs.node(f).is_dir())).unwrap_or(dir);
                self.add_place(cx.fs, d);
            }
            156 => {
                let d = self.ctx_id.take();
                self.user_places.retain(|&p| Some(p) != d);
            }
            157 => cx.reqs.push(Req::Svuota),
            219 => self.vai_copie(),
            167 => {
                cx.reqs.push(Req::Riapri);
            }
            140 => self.filter = if self.filter.is_some() { None } else { Some(TextField::default()) },
            141 => self.terminale(cx.fs),
            142 => self.edit_location(cx.fs),
            138 => self.toggle_split(),
            125 => {
                self.info = !self.info;
                self.side_over &= !self.info;
            }
            126..=129 => self.sort = [Sort::Name, Sort::Date, Sort::Size, Sort::Kind][(id - 126) as usize],
            172 => self.desc = !self.desc,
            130 => self.back(),
            131 => self.forward(),
            132 => self.go_up(cx.fs),
            133 => self.go(RECENTS),
            145 => self.go(RECENT_DIRS),
            134 => self.go(cx.fs.docs),
            135 => self.go(cx.fs.desktop),
            136 => self.go(cx.fs.downloads),
            137 => self.go(cx.fs.trash),
            208 => {
                for &s in &sel {
                    cx.fs.restore(s);
                }
                self.record(Op::Made(sel));
            }
            217 => self.elimina(cx),
            221 => {
                let v = self.ctx_id.filter(|v| cx.fs.mounted().contains(v));
                if let Some(Err(e)) = v.map(|v| cx.fs.espelli(v)) {
                    self.err = Some((e.into(), cx.now_ms));
                }
            }
            218 => {
                if let Some(s) = first.filter(|&s| cx.fs.exists(s)) {
                    self.close_search();
                    self.go(cx.fs.node(s).parent);
                    self.select_only(s);
                }
            }
            216 => {
                if let Some((a, b)) = self.paragonabili {
                    cx.reqs.push(Req::Confronta(a, b));
                }
            }
            211 if crate::apps::iso::ready() => cx.reqs.push(Req::Comprimi(sel.clone())),
            211 => {
                if let Some(n) = crate::archivi::comprimi(cx.fs, &sel, self.now) {
                    self.record(Op::Made(vec![n]));
                    self.select_only(n);
                } else if sel.first().is_some_and(|&f| cx.fs.sigillata(f)) {
                    self.err = Some((crate::fs::SIGILLATA.into(), cx.now_ms));
                }
            }
            212 => {
                if let Some(s) = first {
                    self.estrai(cx, s, true);
                }
            }
            214 => self.pane_mut().sel.clear(),
            // «Invia a…» e «Sposta in…»: l'altra vista e i luoghi di casa.
            210 | 215 => {
                let atto = if id == 210 { Act::Send } else { Act::Move };
                let here = self.pane().dir;
                let t = self.tab();
                let other = (t.panes.len() > 1).then(|| t.panes[1 - t.active].dir).filter(|&d| d < VIRT && d != here);
                let mut items: Vec<(String, Act)> = other.map(|d| ("Altra vista".into(), atto(d))).into_iter().collect();
                let fs = &*cx.fs;
                items.extend([fs.desktop, fs.docs, fs.downloads, fs.pictures, fs.music, fs.movies].into_iter().filter(|&d| d != here).map(|d| (Self::dir_name(fs, d), atto(d))));
                self.apri_menu(items, Some(Sym::Folder), None, self.mouse);
            }
            _ => {}
        }
    }

    /// Tasto Menu: sul file scelto, altrimenti sul vuoto in fondo alla vista.
    fn anchor(&self) -> Option<(i32, i32)> {
        let p = self.pane();
        let r = p.sel.last().and_then(|s| p.cells.iter().find(|c| c.0 == *s)).map_or(Rect::new(p.rect.r() - 8, p.rect.b() - 8, 1, 1), |c| c.1);
        Some((r.cx(), r.cy()))
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        // Luoghi e Cartelle: apri, apri in una scheda, togli, svuota il Cestino (Dolphin).
        if let Some(&(_, id)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            self.ctx_id = Some(id);
            let mut v = vec![MenuItem::new("Apri", "", 170).sym(Sym::Folder), MenuItem::new("Apri in una nuova scheda", "", 171).sym(Sym::Tabs)];
            if id == cx.fs.trash {
                v.push(MenuItem::new("Svuota il Cestino", "", 157).sym(Sym::Trash));
                v.push(MenuItem::new("File cancellati", "", 219).sym(Sym::Clock));
            }
            if cx.fs.mounted().contains(&id) {
                v.push(MenuItem::new("Espelli", "", 221).sym(Sym::Minus));
            }
            if self.user_places.contains(&id) {
                v.push(MenuItem::new("Togli dai Luoghi", "", 156).sym(Sym::Minus));
            }
            return Some(v);
        }
        if let Some(pi) = self.pane_at(x, y) {
            self.focus_pane(pi);
        }
        let in_trash = self.pane().dir == cx.fs.trash;
        match self.hit(x, y).map(|i| i & !NAVIGA) {
            Some(id) => {
                if !self.pane().sel.contains(&id) {
                    self.select_only(id);
                }
                let dir = cx.fs.node(id).is_dir();
                self.ctx_id = dir.then_some(id);
                // Verbi del sistema al loro posto (docs/carta-e-luce.md §4): «Apri» in cima; Taglia,
                // Copia, Rinomina, Invia a e Cestino nella fila di segni (come Windows 11); «Proprietà»
                // in fondo; al massimo 12 voci.
                // «Apri con ›», «Imposta come sfondo», «Copia percorso» e «Proprietà» sono del
                // sistema (come sulla scrivania): l'app gli dice di quale file è il menu.
                cx.reqs.push(Req::MenuDi(id));
                let mut v = vec![MenuItem::new("Apri", "Invio", 201).sym(Sym::Folder)];
                if dir {
                    v.push(MenuItem::new("Apri in una nuova scheda", "", 153).sym(Sym::Tabs));
                    v.push(MenuItem::new("Apri in una nuova finestra", "", 154).sym(Sym::Window));
                } else {
                    v.push(MenuItem::new("Apri con", "", crate::desk::APRI_CON).sym(Sym::Grid));
                    v.push(MenuItem::new("Anteprima rapida", "Spazio", 202).sym(Sym::Eye));
                }
                v.push(MenuItem::sep());
                if in_trash {
                    v.push(MenuItem::new("Ripristina", "", 208).sym(Sym::Back));
                    v.push(MenuItem::new("Elimina per sempre", "Canc", 217).sym(Sym::Trash));
                } else {
                    v.push(MenuItem::new("Taglia", "Ctrl X", 110).sym(Sym::Cut));
                    v.push(MenuItem::new("Copia", "Ctrl C", 206).sym(Sym::Copy));
                    v.push(MenuItem::new("Rinomina…", "F2", 203).sym(Sym::Rename));
                    v.push(MenuItem::new("Invia a…", "", 210).sym(Sym::Share));
                    v.push(MenuItem::new("Sposta nel Cestino", "Canc", 205).sym(Sym::Trash));
                }
                // Al massimo 12 voci: Duplica qui resta a Ctrl+D e nel menu Modifica, il terminale a F4,
                // «Sigilla ora» nelle Proprietà. Comprimi vale per tutti i file scelti.
                // In Cerca e nei Recenti: andare dove sta (Dolphin «Apri percorso»), al posto di Comprimi.
                let altrove = self.searching || self.pane().dir >= VIRT;
                if altrove {
                    v.push(MenuItem::new("Mostra nella cartella", "", 218).sym(Sym::Folder));
                }
                if !in_trash {
                    if matches!(cx.fs.node(id).kind, Kind::Image { .. }) {
                        v.push(MenuItem::new("Imposta come sfondo", "", crate::desk::SFONDO).sym(Sym::Desktop));
                    }
                    if self.paragonabili.is_some() {
                        v.push(MenuItem::new("Confronta", "", 216).sym(Sym::Split));
                    }
                    if !altrove {
                        if crate::archivi::zip(cx.fs, id) {
                            v.push(MenuItem::new("Estrai qui", "", 212).sym(Sym::Archivio));
                        } else if !crate::apps::iso::ready() {
                            v.push(MenuItem::new("Comprimi", "", 211).sym(Sym::Archivio));
                        } else if !crate::archivi::archivio(&cx.fs.node(id).name) {
                            v.push(MenuItem::new("Comprimi…", "", 211).sym(Sym::Archivio));
                        }
                    }
                }
                v.push(MenuItem::new("Copia percorso", "", crate::desk::COPIA_PERCORSO).sym(Sym::Copy));
                if dir && !self.place_list(cx.fs).iter().any(|p| p.1 == id) {
                    v.push(MenuItem::new("Aggiungi ai Luoghi", "", 155).sym(Sym::Plus));
                }
                v.push(MenuItem::sep());
                v.push(MenuItem::new("Proprietà", "Alt Invio", crate::desk::PROPRIETA).sym(Sym::Info));
                Some(v)
            }
            None => {
                let view = self.pane().view;
                let dir = self.pane().dir;
                if dir == COPIE {
                    return None;
                }
                self.ctx_id = Some(dir).filter(|&d| d < VIRT);
                let mut v = vec![
                    MenuItem::new("Nuova cartella…", "F10", 200).sym(Sym::Folder),
                    MenuItem::new("Nuovo file di testo…", "", 166).sym(Sym::Doc),
                    MenuItem::new("Incolla", "Ctrl V", 207).sym(Sym::Paste).enabled(!cx.file_clip.0.is_empty()),
                    MenuItem::sep(),
                    MenuItem::new("Icone", "", 120).sym(Sym::Grid).on(view == View::Icons),
                    MenuItem::new("Compatta", "", 121).sym(Sym::Tabs).on(view == View::Compact),
                    MenuItem::new("Dettagli", "", 122).sym(Sym::List).on(view == View::List),
                    MenuItem::new("Colonne", "", 123).sym(Sym::Columns).on(view == View::Columns),
                    MenuItem::sep(),
                    MenuItem::new("Raggruppa per tipo", "", if self.group == Group::Kind { 161 } else { 163 }).sym(Sym::Grid).on(self.group == Group::Kind),
                    MenuItem::new("Mostra i file nascosti", "Ctrl H", 143).sym(Sym::Eye).on(self.hidden),
                    MenuItem::sep(),
                ];
                if in_trash {
                    v.push(MenuItem::new("File cancellati", "", 219).sym(Sym::Clock));
                }
                if dir < VIRT && !self.place_list(cx.fs).iter().any(|p| p.1 == dir) {
                    v.push(MenuItem::new("Aggiungi ai Luoghi", "", 155).sym(Sym::Plus));
                }
                v.push(MenuItem::new("Apri il terminale qui", "F4", 141).sym(Sym::Keyboard));
                if dir < VIRT {
                    cx.reqs.push(Req::MenuDi(dir));
                    v.push(MenuItem::new("Proprietà", "Alt Invio", crate::desk::PROPRIETA).sym(Sym::Info));
                }
                Some(v)
            }
        }
    }
}

/// Per i test: cartella della vista attiva.
pub fn current_dir(f: &Files) -> Id {
    f.pane().dir
}

/// Per le prove: righe della barra laterale disegnata e × dell'ispettore.
pub fn side_rows(f: &Files) -> &[(Rect, Id)] {
    &f.side
}
pub fn info_close(f: &Files) -> Rect {
    f.info_x
}
