//! Scrivania: icone, finestre, menu, pannello, regole di input. Nessun disegno qui.
use crate::apps::{Calc, Chess, Disk, FileView, Term, FILES, HOME, SCRIPT, TEXT_ROWS, THEMES};
use crate::appmenu::{self, Act};
use crate::console::Console;
use crate::files::Fm;
use crate::settings::{Prefs, Settings, SysInfo, Target, PREFS_LEN};
use sysapps::vfs::{Id, Vfs, ROOT};
use crate::chess;
use sysapps::browser::{parse_line, Browser, Line};
use sysapps::editor::Editor;
use sysapps::Store;
use crate::input::Key;
use crate::layout::*;
use crate::wm::Wm;

/// Icone per pagina: 3 righe da 4. La quarta riga finirebbe con l'etichetta fuori dallo schermo.
pub const PER_PAGE: usize = 12;
/// Lunghezza massima della ricerca nel menu.
pub const QMAX: usize = 12;
/// Lunghezza massima del banner di notifica.
pub const NMAX: usize = 32;
/// Voci mostrate nel menu.
pub const MENU_MAX: usize = 10;
/// Nodi del file system della scrivania (cartelle e file).
pub const FS_N: usize = 64;
/// Id delle app di sistema con logica propria.
pub const APP_FILE: u8 = 1;
pub const APP_TERM: u8 = 2;
pub const APP_SET: u8 = 6;
/// Apertura animata delle finestre: durata, passi e spostamento iniziale (px logici).
pub const OPEN_MS: u32 = 200;
pub const OPEN_STEPS: u32 = 5;
pub const OPEN_DY: i32 = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Icon {
    pub label: &'static str,
    pub app: u8,
    pub title: &'static str,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    None,
    /// Un'app è stata aperta o portata in primo piano.
    Launch(u8),
    /// Una finestra è stata chiusa.
    Closed(u8),
    /// Tasto inoltrato all'app della finestra attiva.
    ToApp(Key),
    /// Tocco dentro il contenuto dell'app attiva (coordinate relative).
    Tap { app: u8, x: i32, y: i32 },
}

pub struct Shell {
    pub icons: &'static [Icon],
    pub sel: usize,
    pub wm: Wm,
    pub w: i32,
    pub h: i32,
    /// true: il fuoco è sul desktop; false: sulla finestra attiva.
    pub desk: bool,
    /// Orologio della barra "HH:MM".
    pub clock: [u8; 5],
    /// Menu applicazioni aperto.
    pub menu: bool,
    pub query: [u8; QMAX],
    pub qlen: usize,
    /// Banner di notifica in alto (vuoto = nessun banner). Sparisce al prossimo clic o tasto.
    pub notice: [u8; NMAX],
    pub nlen: usize,
    /// Voce evidenziata nel menu (indice tra le voci filtrate).
    pub msel: usize,
    /// Trascinamento in corso: app, offset del puntatore dall'angolo della finestra
    /// (o dall'angolo in basso a destra se `resize`), ridimensionamento.
    drag: Option<(u8, i32, i32, bool)>,
    /// Menu dell'app attiva aperto, con la voce evidenziata.
    pub amenu: Option<usize>,
    /// Tempo corrente (ms, da `tick`) e apertura animata in corso: app e inizio.
    now: u32,
    opening: Option<(u8, u32)>,
    pub calc: Calc,
    /// File system in memoria condiviso da FILE e TERMINALE.
    pub fs: Vfs<FS_N>,
    /// Vero dopo ogni azione che può cambiare `fs`: il kernel lo salva su Kintsugi.
    pub fs_dirty: bool,
    /// Terminale (scrollback, cronologia, cartella corrente).
    pub con: Console,
    /// File manager (cartella, selezione, appunti).
    pub fm: Fm,
    /// Preferenze salvate (lingua, fuso, utente, mouse, animazioni) e app Impostazioni.
    pub prefs: Prefs,
    pub set: Settings,
    /// Dati del sistema per il pannello SISTEMA (li imposta il kernel).
    pub sys: SysInfo,
    pub files: FileView,
    /// File mostrati da FILE: quelli incorporati, o quelli letti dal disco.
    pub files_list: &'static [(&'static str, &'static str)],
    pub browser: Browser<8>,
    /// Collegamento selezionato nella pagina.
    pub bsel: usize,
    pub editor: Editor<7, 27>,
    /// Buffer dell'app IDE (id 9): stesso editor, F5 esegue lo script.
    pub ide: Editor<7, 27>,
    /// File mostrato dall'IDE (indice in `FILES`), cambiato con L.
    pub ide_sel: usize,
    /// Prima riga visibile del browser, del lettore e uscita dell'ultimo script.
    pub bscroll: usize,
    pub rscroll: usize,
    pub eout: Term,
    /// Tema di colore (0..THEMES): usato dal disegno x86 e scelto da IMPOST o F2.
    pub theme: u8,
    /// Testi dei documenti (DOC) passati dal kernel, e quello scelto.
    pub docs: [&'static [u8]; 4],
    pub doc_sel: usize,
    /// Partita (CHESS) e cursore.
    pub board: chess::Board,
    pub chess: Chess,
}

impl Shell {
    pub fn new(icons: &'static [Icon], w: i32, h: i32) -> Shell {
        let mut s = Shell {
            icons,
            sel: 0,
            wm: Wm::new(),
            w,
            h,
            desk: true,
            clock: *b"00:00",
            menu: false,
            query: [0; QMAX],
            qlen: 0,
            notice: [0; NMAX],
            nlen: 0,
            msel: 0,
            drag: None,
            amenu: None,
            now: 0,
            opening: None,
            calc: Calc::new(),
            fs: Vfs::new(),
            fs_dirty: false,
            con: Console::new(),
            fm: Fm::new(),
            prefs: Prefs::new(),
            set: Settings::new(),
            sys: SysInfo { screen_w: w, screen_h: h, scale: 1, ram_mb: 0, cpu_mhz: 0, disk: false, storage: false },
            files: FileView::new(),
            files_list: FILES,
            browser: Browser::new(),
            bsel: 0,
            editor: Editor::new(),
            ide: Editor::new(),
            ide_sel: 0,
            bscroll: 0,
            rscroll: 0,
            eout: Term::new(),
            theme: 0,
            docs: [&[]; 4],
            doc_sel: 0,
            board: chess::Board::empty(),
            chess: Chess::new(),
        };
        s.seed_fs();
        s
    }

    /// Albero iniziale: /home con i file di sistema e due cartelle vuote, /sistema.
    fn seed_fs(&mut self) {
        let fs = &mut self.fs;
        let home = fs.mkdir(ROOT, "home").unwrap_or(ROOT);
        for (name, body) in FILES {
            let _ = fs.add_file(home, name, body);
        }
        let _ = fs.mkdir(home, "documenti");
        let _ = fs.mkdir(home, "immagini");
        if let Ok(sys) = fs.mkdir(ROOT, "sistema") {
            let _ = fs.add_file(sys, "versione.txt", "HaikuOS 0.1\nx86_64, desktop haiku-gui");
        }
        self.con.cwd = home;
        self.fm.dir = home;
    }

    /// Cartella `/kintsugi`: i file salvati su disco, con percorsi relativi (`docs/nota.txt`).
    /// Le cartelle intermedie si creano al volo; nomi non validi si saltano.
    pub fn mount_store(&mut self, files: &'static [(&'static str, &'static str)]) {
        let Ok(root) = self.fs.mkdir(ROOT, "kintsugi") else { return };
        for (path, body) in files {
            let mut dir = root;
            let mut parts = path.split('/').filter(|p| !p.is_empty()).peekable();
            while let Some(part) = parts.next() {
                if parts.peek().is_none() {
                    let _ = self.fs.add_file(dir, part, body);
                    break;
                }
                dir = match self.fs.lookup(dir, part) {
                    Some(d) => d,
                    None => match self.fs.mkdir(dir, part) {
                        Ok(d) => d,
                        Err(_) => break,
                    },
                };
            }
        }
    }

    /// File letti dal disco: vanno in `/disco` (FILE, TERMINALE) e nel lettore.
    pub fn mount_files(&mut self, files: &'static [(&'static str, &'static str)]) {
        if files.is_empty() {
            return;
        }
        self.files_list = files;
        let Ok(d) = self.fs.mkdir(ROOT, "disco") else { return };
        for (name, body) in files {
            let _ = self.fs.add_file(d, name, body);
        }
    }

    /// Titolo da mostrare per la finestra `i`: il terminale aggiunge la cartella corrente.
    pub fn title<'b>(&self, i: usize, buf: &'b mut [u8; 48]) -> &'b str {
        let Some(w) = self.wm.get(i) else { return "" };
        let mut n = w.title.len().min(buf.len());
        buf[..n].copy_from_slice(&w.title.as_bytes()[..n]);
        if w.app == APP_TERM {
            let mut pb = [0u8; 40];
            let p = self.fs.path(self.con.cwd, &mut pb);
            for &b in b" - ".iter().chain(p.as_bytes()) {
                if n < buf.len() {
                    buf[n] = b;
                    n += 1;
                }
            }
        }
        core::str::from_utf8(&buf[..n]).unwrap_or("")
    }

    /// Righe di testo visibili nel contenuto della finestra dell'app.
    pub fn rows_of(&self, app: u8) -> usize {
        self.wm.find_app(app).and_then(|i| self.wm.get(i)).map_or(0, |w| (content(w.frame).h / crate::apps::LINE_H).max(0) as usize)
    }

    /// Cartella corrente del terminale (per il file manager e i test).
    pub fn term_cwd(&self) -> Id {
        self.con.cwd
    }

    /// Area del contenuto della finestra dell'app, con origine (0, 0): per layout e clic.
    pub fn area_of(&self, app: u8) -> Rect {
        self.wm.find_app(app).and_then(|i| self.wm.get(i)).map_or(Rect::new(0, 0, 0, 0), |w| {
            let c = content(w.frame);
            Rect::new(0, 0, c.w, c.h)
        })
    }

    /// L'app attiva vuole Esc (annulla una rinomina, una conferma...) invece di tornare al desktop.
    fn captures_esc(&self, app: u8) -> bool {
        (app == APP_FILE && self.fm.captures_esc()) || (app == APP_SET && self.set.captures_esc())
    }

    /// Preferenze lette dallo storage. False se il formato non è valido (restano i predefiniti).
    pub fn load_prefs(&mut self, b: &[u8]) -> bool {
        match Prefs::decode(b) {
            Some((p, theme)) => {
                self.prefs = p;
                self.theme = theme;
                true
            }
            None => false,
        }
    }

    /// Preferenze codificate per lo storage (tema compreso).
    pub fn prefs_bytes(&self, out: &mut [u8; PREFS_LEN]) -> usize {
        self.prefs.encode(self.theme, out)
    }

    /// Richiesta di salvataggio dalle Impostazioni (Salva o Ctrl+S): il kernel la prende una volta.
    pub fn take_save(&mut self) -> bool {
        core::mem::take(&mut self.set.save_req)
    }

    /// Esito del salvataggio, con banner.
    pub fn saved(&mut self, ok: bool) {
        self.set.saved(ok);
        let l = self.prefs.lang;
        self.notify(crate::settings::tr(l, if ok { "Impostazioni salvate" } else { "Salvataggio non riuscito" }, if ok { "Settings saved" } else { "Save failed" }));
    }

    /// Orologio della barra da ora UTC (RTC), con il fuso delle preferenze.
    pub fn set_clock_utc(&mut self, h: u8, m: u8) {
        let (h, m) = self.prefs.local(h, m);
        self.set_clock(h, m);
    }

    /// F2: rinomina nel file manager attivo, altrove cambia tema.
    pub fn f2(&mut self) {
        match self.wm.top() {
            Some(w) if !self.desk && w.app == APP_FILE => self.fm.start_rename(&self.fs),
            _ => self.next_theme(),
        }
    }

    pub fn next_theme(&mut self) {
        self.theme = (self.theme + 1) % THEMES;
    }

    pub fn set_clock(&mut self, h: u8, m: u8) {
        self.clock = [b'0' + h / 10, b'0' + h % 10, b':', b'0' + m / 10, b'0' + m % 10];
    }

    pub fn query(&self) -> &str {
        core::str::from_utf8(&self.query[..self.qlen]).unwrap_or("")
    }

    pub fn pages(&self) -> usize {
        self.icons.len().div_ceil(PER_PAGE).max(1)
    }

    pub fn page(&self) -> usize {
        self.sel / PER_PAGE
    }

    /// Icone visibili nella pagina corrente: indice assoluto della prima e numero.
    pub fn visible(&self) -> (usize, usize) {
        let start = self.page() * PER_PAGE;
        (start, (self.icons.len() - start).min(PER_PAGE))
    }

    /// Voci del menu: icone la cui etichetta o titolo contiene la ricerca (maiuscole).
    pub fn match_count(&self) -> usize {
        let q = self.query();
        self.icons.iter().filter(|ic| ic.title.contains(q) || ic.label.contains(q)).count()
    }

    /// k-esima icona tra quelle che corrispondono alla ricerca.
    pub fn nth_match(&self, k: usize) -> Option<usize> {
        let q = self.query();
        self.icons.iter().enumerate().filter(|(_, ic)| ic.title.contains(q) || ic.label.contains(q)).nth(k).map(|(i, _)| i)
    }

    pub fn toggle_menu(&mut self) {
        self.menu = !self.menu;
        self.qlen = 0;
        self.msel = 0;
    }

    /// Caratteri: nel menu e nelle app della finestra attiva; Invio apre l'icona sul desktop.
    /// Esc torna al desktop.
    pub fn text(&mut self, c: u8) -> Event {
        if self.menu {
            return self.menu_text(c);
        }
        if self.desk || self.wm.top().is_none() {
            return if c == 0x0D && !self.icons.is_empty() { self.launch(self.sel) } else { Event::None };
        }
        let app = self.wm.top().map_or(0, |w| w.app);
        if self.amenu.is_some() {
            return self.amenu_text(c);
        }
        if c == crate::input::ch::CLOSE {
            return self.close_active();
        }
        if c == 0x1B && !self.captures_esc(app) {
            self.desk = true;
        } else if let Some(w) = self.wm.top() {
            if c == crate::input::ch::TAB && !self.wants_tab(w.app) {
                // Tab che l'app non usa: cambia finestra, come Select.
                return self.key(Key::Select);
            }
            self.app_text(w.app, c);
        }
        Event::None
    }

    fn menu_text(&mut self, c: u8) -> Event {
        match c {
            0x1B => self.menu = false,
            0x0D => {
                if let Some(i) = self.nth_match(self.msel) {
                    self.menu = false;
                    return self.launch(i);
                }
            }
            0x08 => {
                self.qlen = self.qlen.saturating_sub(1);
                self.msel = 0;
            }
            b' ' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' if self.qlen < QMAX => {
                self.query[self.qlen] = c.to_ascii_uppercase();
                self.qlen += 1;
                self.msel = 0;
            }
            _ => {}
        }
        Event::None
    }

    /// App che usano Tab (completamento, cambio riquadro): le altre lo lasciano al cambio finestra.
    fn wants_tab(&self, app: u8) -> bool {
        app == APP_TERM || app == APP_SET
    }

    /// Stato iniziale di un'app appena aperta.
    fn init_app(&mut self, app: u8) {
        match app {
            4 => {
                let _ = self.browser.open(&Disk, HOME);
                self.bsel = 0;
                self.bscroll = 0;
            }
            8 | 10 => self.rscroll = 0,
            11 => {
                self.board = chess::Board::start();
                self.chess = Chess::new();
            }
            5 => {
                if let Some(text) = Disk.file(SCRIPT) {
                    let _ = self.editor.load(text);
                }
            }
            9 => {
                let _ = self.ide.load(FILES[self.ide_sel].1);
            }
            _ => {}
        }
    }

    /// Invio nelle scacchi: prima la casa di partenza, poi quella d'arrivo.
    fn chess_enter(&mut self) {
        let cur = self.chess.cur;
        if self.chess.sel < 64 && self.board.play(chess::Move { from: self.chess.sel, to: cur }) {
            self.chess.sel = 64;
            return;
        }
        let p = self.board.sq[cur as usize];
        self.chess.sel = if p != 0 && p >> 3 == self.board.turn { cur } else { 64 };
    }

    /// Editor dell'app: 5 (editor) o 9 (IDE).
    fn ed_mut(&mut self, app: u8) -> &mut Editor<7, 27> {
        if app == 9 { &mut self.ide } else { &mut self.editor }
    }

    fn app_text(&mut self, app: u8, c: u8) {
        self.fs_dirty = true;
        match app {
            11 if c == 0x0D => self.chess_enter(),
            APP_FILE => {
                let a = self.area_of(app);
                self.fm.text(c, &mut self.fs, a);
            }
            APP_TERM => self.con.text(c, &mut self.fs),
            3 => self.calc.key(c),
            APP_SET => {
                let a = self.area_of(app);
                self.set.text(c, &mut Target { prefs: &mut self.prefs, theme: &mut self.theme }, a);
            }
            4 => match c {
                0x0D => {
                    if self.browser.follow(&Disk, self.bsel).is_ok() {
                        self.bsel = 0;
                        self.bscroll = 0;
                    }
                }
                0x08 => {
                    if self.browser.back().is_some() {
                        self.bsel = 0;
                        self.bscroll = 0;
                    }
                }
                _ => {}
            },
            5 | 9 => match c {
                0x0D => {
                    let _ = self.ed_mut(app).newline();
                }
                0x08 => {
                    let _ = self.ed_mut(app).backspace();
                }
                0x05 => {
                    // F5: esegue il buffer; l'uscita va nel pannello sotto il testo.
                    self.eout = Term::new();
                    let eout = &mut self.eout;
                    let mut out = |s: &str| eout.add(s.as_bytes());
                    let r = if app == 5 {
                        self.editor.run(&Disk, &mut out)
                    } else {
                        self.ide.run(&Disk, &mut out)
                    };
                    if r.is_err() {
                        self.eout.add(b"ERRORE SCRIPT");
                    }
                }
                b' '..=b'~' => {
                    let _ = self.ed_mut(app).insert(c);
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// Frecce nell'app FILE: scelgono il file.
    fn app_key(&mut self, app: u8, k: Key) {
        self.fs_dirty = true;
        if app == APP_TERM {
            let rows = self.rows_of(app);
            self.con.key(k, rows);
            return;
        }
        if app == APP_FILE {
            let a = self.area_of(app);
            self.fm.key(k, &mut self.fs, a);
            return;
        }
        if app == APP_SET {
            let a = self.area_of(app);
            self.set.key(k, &mut Target { prefs: &mut self.prefs, theme: &mut self.theme }, a);
            return;
        }
        match (app, k) {
            (4, Key::Up) if self.bsel > 0 => {
                self.bsel -= 1;
                self.follow_sel();
            }
            (4, Key::Down) if self.bsel + 1 < self.link_count() => {
                self.bsel += 1;
                self.follow_sel();
            }
            (8, Key::Left) if self.files.sel > 0 => {
                self.files.sel -= 1;
                self.rscroll = 0;
            }
            (8, Key::Right) if self.files.sel + 1 < self.files_list.len() => {
                self.files.sel += 1;
                self.rscroll = 0;
            }
            (10, Key::Up) if self.rscroll > 0 => self.rscroll -= 1,
            (10, Key::Left) if self.doc_sel > 0 => {
                self.doc_sel -= 1;
                self.rscroll = 0;
            }
            (10, Key::Right) if self.doc_sel + 1 < self.docs.len() => {
                self.doc_sel += 1;
                self.rscroll = 0;
            }
            (10, Key::Down) if self.rscroll + 1 < self.docs[self.doc_sel].split(|&b| b == b'\n').count() => self.rscroll += 1,
            (11, Key::Up) if self.chess.cur < 56 => self.chess.cur += 8,
            (11, Key::Down) if self.chess.cur >= 8 => self.chess.cur -= 8,
            (11, Key::Left) if self.chess.cur % 8 > 0 => self.chess.cur -= 1,
            (11, Key::Right) if self.chess.cur % 8 < 7 => self.chess.cur += 1,
            (8, Key::Up) if self.rscroll > 0 => self.rscroll -= 1,
            (8, Key::Down) if self.rscroll + 1 < self.file_lines() => self.rscroll += 1,
            (5 | 9, Key::Up) => self.ed_mut(app).up(),
            (5 | 9, Key::Down) => self.ed_mut(app).down(),
            (9, Key::L) => {
                // IDE: L passa al file successivo di FILES.
                self.ide_sel = (self.ide_sel + 1) % FILES.len();
                self.ide = Editor::new();
                let _ = self.ide.load(FILES[self.ide_sel].1);
            }
            (5 | 9, Key::Left) => self.ed_mut(app).left(),
            (5 | 9, Key::Right) => self.ed_mut(app).right(),
            _ => {}
        }
    }

    /// Riporta in vista il collegamento selezionato.
    fn follow_sel(&mut self) {
        let Some(body) = self.browser.current() else { return };
        let line = body.lines().enumerate().filter(|(_, l)| matches!(parse_line(l), Line::Link { .. })).nth(self.bsel).map(|(i, _)| i);
        if let Some(li) = line {
            if li < self.bscroll {
                self.bscroll = li;
            } else if li >= self.bscroll + TEXT_ROWS {
                self.bscroll = li + 1 - TEXT_ROWS;
            }
        }
    }

    /// Righe del file scelto in FILE (per il lettore).
    pub fn file_lines(&self) -> usize {
        self.files_list[self.files.sel].1.lines().count()
    }

    /// Collegamenti della pagina corrente del browser.
    pub fn link_count(&self) -> usize {
        self.browser.current().map_or(0, |b| b.lines().filter(|l| matches!(parse_line(l), Line::Link { .. })).count())
    }

    /// Apre l'app `i` o la porta in primo piano: mai due copie.
    fn launch(&mut self, i: usize) -> Event {
        let ic = self.icons[i];
        if let Some(j) = self.wm.find_app(ic.app) {
            self.wm.restore(j);
            self.desk = false;
            return Event::Launch(ic.app);
        }
        if self.wm.open(ic.app, ic.title, ic.w, ic.h, self.w, self.h) {
            self.desk = false;
            self.amenu = None;
            if self.prefs.anim {
                self.opening = Some((ic.app, self.now));
            }
            self.init_app(ic.app);
            Event::Launch(ic.app)
        } else {
            Event::None
        }
    }

    /// Tasto. Con il menu aperto: frecce scelgono, Enter apre, il resto va alla ricerca.
    /// Con una finestra aperta: B chiude, Select cambia finestra, il resto va all'app.
    /// Sul desktop: croce sceglie l'icona, A la apre.
    pub fn key(&mut self, k: Key) -> Event {
        self.nlen = 0;
        if self.menu {
            let n = self.match_count();
            return match k {
                Key::Up if self.msel > 0 => {
                    self.msel -= 1;
                    Event::None
                }
                Key::Down if self.msel + 1 < n => {
                    self.msel += 1;
                    Event::None
                }
                Key::Start => match self.nth_match(self.msel) {
                    Some(i) => {
                        self.menu = false;
                        self.launch(i)
                    }
                    None => Event::None,
                },
                _ => Event::None, // A e B sono anche lettere della ricerca
            };
        }
        if !self.desk && self.wm.top().is_some() {
            if k == Key::Menu || self.amenu.is_some() {
                return self.amenu_key(k);
            }
            if let Some(w) = self.wm.top() {
                self.app_key(w.app, k);
            }
            return match k {
                Key::B => match self.wm.active() {
                    Some(i) => match self.wm.close(i) {
                        Some(app) => Event::Closed(app),
                        None => Event::None,
                    },
                    None => Event::None,
                },
                Key::Select | Key::R => {
                    self.wm.cycle();
                    Event::None
                }
                Key::Start => {
                    self.desk = true;
                    Event::None
                }
                _ => Event::ToApp(k),
            };
        }
        if matches!(k, Key::B | Key::Start) && self.wm.top().is_some() {
            self.desk = false;
            return Event::None;
        }
        if k == Key::Select && self.wm.top().is_some() && self.icons.len() <= PER_PAGE {
            self.desk = false;
            return Event::None;
        }
        let n = self.icons.len();
        let local = self.sel % PER_PAGE;
        match k {
            Key::Left if !local.is_multiple_of(COLS) => self.sel -= 1,
            Key::Right if local % COLS + 1 < COLS && self.sel + 1 < n => self.sel += 1,
            Key::Up if local >= COLS => self.sel -= COLS,
            Key::Down if local + COLS < PER_PAGE && self.sel + COLS < n => self.sel += COLS,
            Key::Select if n > PER_PAGE => {
                // Select sul desktop (nessuna finestra): pagina successiva.
                self.sel = ((self.page() + 1) % self.pages()) * PER_PAGE;
            }
            Key::A if n > 0 => return self.launch(self.sel),
            _ => {}
        }
        Event::None
    }

    /// Pulsante della finestra `i` nella barra: entra prima dell'orologio.
    fn task_fits(&self, i: usize) -> bool {
        task_button(i).x + TASK_W <= clock_x(self.w) - 2
    }

    /// Puntatore premuto (x86). Barra: menu e pulsanti finestra. Menu: voce. Finestre: pulsanti,
    /// trascinamento dal titolo, contenuto. Desktop: icone.
    /// Mostra un banner di notifica (testo ASCII, troncato a `NMAX`).
    pub fn notify(&mut self, msg: &str) {
        let n = msg.len().min(NMAX);
        self.notice[..n].copy_from_slice(&msg.as_bytes()[..n]);
        self.nlen = n;
    }

    /// Testo del banner, vuoto se non c'è.
    pub fn notice(&self) -> &str {
        core::str::from_utf8(&self.notice[..self.nlen]).unwrap_or("")
    }

    pub fn press(&mut self, x: i32, y: i32) -> Event {
        self.nlen = 0;
        if y < BAR_H {
            if menu_button().contains(x, y) {
                self.toggle_menu();
                return Event::None;
            }
            for i in 0..self.wm.len() {
                if self.task_fits(i) && task_button(i).contains(x, y) {
                    let Some(w) = self.wm.get(i) else { break };
                    if w.min {
                        self.wm.restore(i);
                    } else if self.wm.active() == Some(i) {
                        self.wm.minimize(i);
                    } else {
                        self.wm.raise(i);
                    }
                    self.desk = self.wm.top().is_none();
                    break;
                }
            }
            return Event::None;
        }
        if self.menu {
            let rows = self.match_count().min(MENU_MAX);
            let r = menu_rect(rows);
            if r.contains(x, y) && y >= BAR_H + MENU_ROW {
                let k = ((y - BAR_H) / MENU_ROW - 1) as usize;
                if let Some(i) = self.nth_match(k) {
                    self.menu = false;
                    return self.launch(i);
                }
            }
            self.menu = false; // click fuori dal menu: lo chiude
            return Event::None;
        }
        if self.amenu.take().is_some() {
            // Menu dell'app aperto: clic su una voce la esegue, altrove lo chiude.
            if let Some(w) = self.wm.top() {
                let items = appmenu::items(w.app);
                let r = app_menu_rect(w.frame, items.len());
                if r.contains(x, y) {
                    let k = ((y - r.y - 1) / MENU_ROW) as usize;
                    if k < items.len() {
                        return self.run(items[k].2);
                    }
                }
                if app_menu_button(w.frame).contains(x, y) {
                    return Event::None;
                }
            }
        }
        if let Some(i) = self.wm.hit(x, y) {
            let Some(w) = self.wm.get(i) else { return Event::None };
            let f = w.frame;
            self.desk = false;
            if self.wm.active() == Some(i) && app_menu_button(f).contains(x, y) {
                self.amenu = Some(0);
                return Event::None;
            }
            if !w.max && resize_grip(f).contains(x, y) {
                self.wm.raise(i);
                self.drag = Some((w.app, f.x + f.w - x, f.y + f.h - y, true));
                return Event::None;
            }
            if self.wm.close_hit(i, x, y) {
                return match self.wm.close(i) {
                    Some(app) => Event::Closed(app),
                    None => Event::None,
                };
            }
            if self.wm.max_hit(i, x, y) {
                self.wm.toggle_max(i, self.w, self.h);
                self.wm.raise(i);
                return Event::None;
            }
            if self.wm.min_hit(i, x, y) {
                self.wm.minimize(i);
                self.desk = self.wm.top().is_none();
                return Event::None;
            }
            if title_bar(f).contains(x, y) {
                self.wm.raise(i);
                self.drag = Some((w.app, x - f.x, y - f.y, false));
                return Event::None;
            }
            if self.wm.active() != Some(i) {
                self.wm.raise(i);
                return Event::None;
            }
            let c = content(f);
            if c.contains(x, y) {
                let (tx, ty) = (x - c.x, y - c.y);
                self.app_tap(w.app, tx, ty);
                return Event::Tap { app: w.app, x: tx, y: ty };
            }
            return Event::None;
        }
        let (start, count) = self.visible();
        for k in 0..count {
            if icon_cell_in(k, self.w).contains(x, y) {
                self.sel = start + k;
                return self.launch(start + k);
            }
        }
        Event::None
    }

    /// Clic nel contenuto dell'app (coordinate relative al contenuto).
    fn app_tap(&mut self, app: u8, x: i32, y: i32) {
        self.fs_dirty = true;
        if app == APP_FILE {
            let a = self.area_of(app);
            self.fm.tap(x, y, &mut self.fs, a);
        } else if app == APP_SET {
            let a = self.area_of(app);
            self.set.tap(x, y, &mut Target { prefs: &mut self.prefs, theme: &mut self.theme }, a);
        }
    }

    /// Puntatore trascinato con il tasto premuto: sposta la finestra afferrata.
    pub fn drag(&mut self, x: i32, y: i32) {
        if let Some((app, dx, dy, resize)) = self.drag {
            if let Some(i) = self.wm.find_app(app) {
                if resize {
                    let Some(f) = self.wm.get(i).map(|w| w.frame) else { return };
                    self.wm.resize_win(i, x + dx - f.x, y + dy - f.y, self.w, self.h);
                    self.after_resize(app);
                } else {
                    self.wm.move_win(i, x - dx, y - dy, self.w, self.h);
                }
            }
        }
    }

    /// Dopo un cambio di misura: le app tengono visibile la selezione.
    fn after_resize(&mut self, app: u8) {
        if app == APP_FILE {
            let a = self.area_of(app);
            self.fm.follow(crate::files::layout(a).list);
        }
    }

    /// Chiude la finestra attiva (Ctrl+W, menu).
    fn close_active(&mut self) -> Event {
        self.amenu = None;
        match self.wm.active().and_then(|i| self.wm.close(i)) {
            Some(app) => {
                self.desk = self.wm.top().is_none();
                Event::Closed(app)
            }
            None => Event::None,
        }
    }

    fn amenu_key(&mut self, k: Key) -> Event {
        let Some(w) = self.wm.top() else { return Event::None };
        let n = appmenu::items(w.app).len();
        match (k, self.amenu) {
            (Key::Menu | Key::B, Some(_)) => self.amenu = None,
            (Key::Menu, None) => self.amenu = Some(0),
            (Key::Up, Some(i)) => self.amenu = Some((i + n - 1) % n),
            (Key::Down, Some(i)) => self.amenu = Some((i + 1) % n),
            (Key::Home, Some(_)) => self.amenu = Some(0),
            (Key::End, Some(_)) => self.amenu = Some(n - 1),
            (Key::A | Key::Start, Some(i)) => return self.run(appmenu::items(w.app)[i].2),
            _ => {}
        }
        Event::None
    }

    fn amenu_text(&mut self, c: u8) -> Event {
        match (c, self.amenu, self.wm.top()) {
            (0x0D, Some(i), Some(w)) => self.run(appmenu::items(w.app)[i].2),
            (0x1B, _, _) => {
                self.amenu = None;
                Event::None
            }
            _ => Event::None,
        }
    }

    /// Esegue un'azione del menu sull'app attiva.
    pub fn run(&mut self, act: Act) -> Event {
        self.fs_dirty = true;
        self.amenu = None;
        let Some(i) = self.wm.active() else { return Event::None };
        let Some(w) = self.wm.get(i) else { return Event::None };
        let area = self.area_of(w.app);
        match act {
            Act::Minimize => {
                self.wm.minimize(i);
                self.desk = self.wm.top().is_none();
            }
            Act::Maximize => {
                self.wm.toggle_max(i, self.w, self.h);
                self.after_resize(w.app);
            }
            Act::Close => return self.close_active(),
            Act::NewDir => self.fm.new_folder(&mut self.fs),
            Act::Rename => self.fm.start_rename(&self.fs),
            Act::Copy => self.fm.copy(&self.fs, false),
            Act::Cut => self.fm.copy(&self.fs, true),
            Act::Paste => self.fm.paste(&mut self.fs),
            Act::Delete => self.fm.ask_delete(&self.fs),
            Act::ToggleView => self.fm.text(0x07, &mut self.fs, area),
            Act::Clear => self.con.clear(),
            Act::Save => self.set.save(),
        }
        Event::None
    }

    /// Tempo corrente in ms (dal kernel, a ogni giro). Serve alle animazioni.
    pub fn tick(&mut self, now_ms: u32) {
        self.now = now_ms;
        if let Some((_, start)) = self.opening {
            if now_ms.wrapping_sub(start) >= OPEN_MS {
                self.opening = None;
            }
        }
    }

    /// Animazione in corso: il kernel ridisegna a ogni frame finché è vero.
    pub fn animating(&self) -> bool {
        self.opening.is_some()
    }

    /// Spostamento verticale di ogni finestra in questo istante (apertura morbida in 5 passi,
    /// bibbia §13): la finestra appena aperta sale di `OPEN_DY` px fino al suo posto.
    pub fn motion(&self, dy: &mut [i32; crate::wm::MAX_WIN]) {
        *dy = [0; crate::wm::MAX_WIN];
        let Some((app, start)) = self.opening else { return };
        let Some(i) = self.wm.find_app(app) else { return };
        let el = self.now.wrapping_sub(start).min(OPEN_MS);
        let step = (el * OPEN_STEPS / OPEN_MS).min(OPEN_STEPS) as i32;
        let p = crate::anim::ease(crate::anim::Ease::OutCubic, step * 1000 / OPEN_STEPS as i32);
        dy[i] = OPEN_DY * (1000 - p) / 1000;
    }

    /// Puntatore rilasciato.
    pub fn release(&mut self) {
        self.drag = None;
    }

    /// Clic completo (premi e rilascia).
    pub fn click(&mut self, x: i32, y: i32) -> Event {
        let e = self.press(x, y);
        self.release();
        e
    }
}
