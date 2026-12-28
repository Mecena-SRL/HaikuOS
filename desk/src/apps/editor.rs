//! Testo come Kate: lo stesso cuore dell'app isolata (`haiku_testo`, `apps/testocore`), che
//! disegna a comandi (`iso::paint_cmds`) e dichiara ☰, verbi e riga in fondo (`iso::decl`).
//! Il lavoro si salva da solo (`App::autosave`); i file in Documenti vanno anche su disco
//! (`Ctx::office_store`). Cerca sta nel titolo (`SYS_CERCA`, record 10), Sostituisci scende lì sotto.
use super::iso;
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use haiku_testo::{Testo, K_CLICK, K_MENU, K_SHIFT, K_SYS, SYS_CERCA, SYS_CODICE, SYS_DORME};

pub struct Editor {
    pub file: Option<Id>,
    pub t: Testo,
    pub dirty: bool,
    /// L'ultimo salvataggio su disco è fallito: pallino corallo finché non riesce.
    pub errore: bool,
    /// Codice (`Kind::Code`): lo era il file o lo dice il nome.
    code: bool,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Editor {
    pub fn new(fs: &Fs, file: Option<Id>) -> Editor {
        let node = file.and_then(|f| fs.get(f));
        let (text, code) = match node.map(|n| &n.kind) {
            Some(Kind::Text(t)) => (t.as_str(), false),
            Some(Kind::Code(t)) => (t.as_str(), true),
            _ => ("", false),
        };
        let name = node.map_or("Senza titolo.txt", |n| &n.name);
        let mut t = match node.map(|n| &n.kind) {
            // Un testo in un'altra codifica sta a byte: si apre e si salva com'è.
            Some(Kind::Office(b)) => Testo::apri(b.clone(), name),
            _ => Testo::new(text, name),
        };
        t.key(K_SYS | SYS_CERCA);
        t.segna(t.text());
        (t.suggerisce, t.rivede) = (true, true);
        let mut e = Editor { file, code: code || t.lang.code(), t, dirty: false, errore: false, at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default() };
        e.sync();
        e
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    fn sync(&mut self) {
        self.t.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    pub fn save(&mut self, cx: &mut Ctx) {
        if self.t.muto {
            return;
        }
        let bytes = self.t.bytes();
        let f = match self.file {
            Some(f) if cx.fs.exists(f) => f,
            _ => {
                let n = cx.fs.free_name(cx.fs.docs, "Senza titolo.txt");
                let docs = cx.fs.docs;
                let f = cx.fs.add(docs, &n, Kind::Text(String::new()), 0, cx.now_min);
                self.file = Some(f);
                f
            }
        };
        let disk = cx.fs.node(f).parent == cx.fs.docs && cx.fs.node(f).name.ends_with(".txt");
        self.errore = disk && cx.office_store.is_some_and(|write| !write(&cx.fs.node(f).name, &bytes, true));
        if self.errore {
            cx.reqs.push(Req::Notify { app: AppKind::Editor, title: "Testo".into(), body: "Salvato solo in questa sessione: il disco non risponde.".into() });
        }
        let node = cx.fs.node_mut(f);
        node.size = bytes.len() as u64;
        node.mtime = cx.now_min;
        node.kind = match String::from_utf8(bytes) {
            Err(e) => Kind::Office(e.into_bytes()),
            Ok(text) if self.code => Kind::Code(text),
            Ok(text) => Kind::Text(text),
        };
        self.dirty = false;
    }

    /// Un messaggio al cuore: vero se lo usa.
    fn send(&mut self, k: u32) -> bool {
        let r = self.t.key(k);
        self.dirty |= r == Some(true);
        if r.is_some() {
            self.sync();
        }
        r.is_some()
    }

    /// Clic (o trascinamento, che estende la selezione) nell'area.
    fn click(&mut self, x: i32, y: i32, extend: bool) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | if extend { K_SHIFT } else { 0 } | x << 12 | y);
    }
}

impl App for Editor {
    fn stato(&self) -> Stato {
        if self.errore { Stato::Errore } else { Stato::da(self.file.is_some(), self.dirty) }
    }
    fn kind(&self) -> AppKind {
        AppKind::Editor
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| "Senza titolo".into())
    }
    fn size(&self) -> (i32, i32) {
        (680, 480)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if self.sent.di(p, &th, r, &self.d, |k| _ = self.t.key(k)) {
            self.sync();
        }
        self.at = (r.x, r.y);
        self.t.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, Some(cx.icons));
        if self.d.propone() {
            self.sync();
        }
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, c: u8, m: Mods) {
        self.click(x, y, m.shift);
        if c > 1 {
            self.send(K_MENU | if c == 2 { 8 } else { 9 });
        }
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.click(x, y, true);
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    /// Ctrl+lettera e tasti F prima del sistema (come Kate); Ctrl+N, W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('n' | 'w' | 'q' | 's')) || matches!(k, Key::F(_))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // Appunti condivisi con le altre app (docs/analisi-ui-ux.md): dentro e fuori dal cuore.
        self.t.clip_in(cx.clip);
        let f = self.d.fuoco();
        let r = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        if self.t.clip != *cx.clip {
            *cx.clip = self.t.clip.clone();
        }
        self.d.segui(f, cx.reqs);
        r
    }
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.sent.3.casella(&self.d)
    }
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        self.sent.3.titolo(&self.d)
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        self.key(cx, k, m);
    }
    fn cerca_ferma(&self) -> bool {
        self.d.ferma
    }
    fn cerca_su(&mut self, su: bool) {
        self.send(K_SYS | SYS_CERCA | su as u32);
    }
    fn dorme(&mut self, si: bool) {
        self.send(K_SYS | SYS_DORME | si as u32);
    }
    fn codice(&mut self, k: u32) {
        self.send(K_SYS | SYS_CODICE | k);
    }
    fn esegue(&mut self) -> bool {
        core::mem::take(&mut self.t.esegui) > 0
    }
    fn soste(&self) -> Vec<u32> {
        self.d.soste.clone()
    }
    fn riprendi(&mut self, fs: &Fs, f: Id) {
        self.file = Some(f);
        if let Some(Kind::Text(t) | Kind::Code(t)) = fs.get(f).map(|n| &n.kind) {
            self.t.riprendi(&Testo::new(t, ""), None);
            self.sync();
        }
    }
    fn suggeriti(&self) -> Option<Suggeriti> {
        self.d.suggeriti(self.at)
    }
    fn sbaglio(&self) -> Option<Sbaglio> {
        let (r, n) = self.t.sbaglio.as_ref()?;
        Some(iso::sbaglio(self.at, *r, n.frase, &n.giusto))
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let mut m = vec![("Archivio", vec![MenuItem::new("Nuovo foglio", "Ctrl N", 800).sym(Sym::Plus)])];
        m.extend(self.d.menus.iter().cloned());
        m
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if id == 800 {
            cx.reqs.push(Req::Launch(AppKind::Editor));
        } else if let Some(id) = id.checked_sub(iso::APP_IDS) {
            let f = self.d.fuoco();
            self.t.clip_in(cx.clip);
            self.send(K_MENU | id as u32);
            *cx.clip = self.t.clip.clone();
            self.d.segui(f, cx.reqs);
        }
    }
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        if self.dirty {
            self.save(cx);
        }
        self.file.filter(|&f| cx.fs.exists(f))
    }
}
