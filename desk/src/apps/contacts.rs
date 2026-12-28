//! Contatti come GNOME Contatti: lo stesso cuore dell'app isolata (`haiku_contatti`,
//! `apps/contatticore`, rubrica di `haiku-phonecore`), che disegna a comandi (`iso::paint_cmds`)
//! e dichiara ☰, verbi e riga in fondo (`iso::decl`). Un `.vcf` dato con Apri con si importa,
//! «Esporta» scrive Contatti.vcf in Documenti; la rubrica è quella di sistema (`rubrica_dati`). Cerca sta nel titolo (`SYS_CERCA`, record 10).
use super::iso;
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_contatti::{Rubrica, K_CLICK, K_MENU, K_SYS, SYS_CERCA, SYS_WHEEL};

pub struct Contacts {
    pub c: Rubrica,
    /// File `.vcf` da importare al prossimo disegno (lì c'è l'albero dei file).
    pending: Vec<Id>,
    pronto: bool,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Contacts {
    pub fn new(file: Option<Id>) -> Contacts {
        let mut c = Contacts { c: Rubrica::new(), pending: file.into_iter().collect(), pronto: false, at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default() };
        c.c.load(&crate::rubrica_dati::file());
        c.c.key(K_SYS | SYS_CERCA);
        c.sync();
        c
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    pub fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    /// Un messaggio al cuore: vero se lo usa.
    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k);
        if r == Some(true) {
            crate::rubrica_dati::put(self.c.save());
        }
        let used = r.is_some();
        if used {
            self.sync();
        }
        used
    }
}

impl App for Contacts {
    fn kind(&self) -> AppKind {
        AppKind::Contacts
    }
    fn title(&self, _fs: &Fs) -> String {
        "Contatti".into()
    }
    fn size(&self) -> (i32, i32) {
        (820, 560)
    }
    fn typing(&self) -> bool {
        self.c.ed.is_some() || self.c.finding
    }
    fn give(&mut self, f: Id) -> bool {
        self.pending.push(f);
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        self.sync();
    }
    /// Prima del disegno: la data, i `.vcf` dati da importare e l'esportazione in Documenti,
    /// così intestazione e riga in fondo sono già giuste.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let t = cx.time;
        let today = (t.year as i32, t.month, t.day);
        if !self.pronto {
            // L'intestazione si disegna prima del primo `draw`: la larghezza giusta per la forma già ora.
            (self.pronto, self.c.m.w) = (true, if cx.forma == crate::config::Forma::Tastierino { 240 } else { cx.screen.0.min(1040) });
            self.sent.1 = 0; // Se si è già disegnata, la misura vera torna al prossimo disegno.
            self.sync();
        }
        if let Some((k, to)) = self.c.go.take() {
            cx.reqs.push(Req::To([AppKind::Phone, AppKind::Messages, AppKind::Mail][k as usize % 3], to));
        }
        if self.pending.is_empty() && self.c.export.is_none() && self.c.today == today {
            return false;
        }
        self.c.today = today;
        for f in core::mem::take(&mut self.pending) {
            if let Some(Kind::Text(s)) = cx.fs.exists(f).then(|| &cx.fs.node(f).kind) {
                self.c.import(s);
                crate::rubrica_dati::put(self.c.save());
            }
        }
        if let Some(v) = self.c.export.take() {
            let (docs, len) = (cx.fs.docs, v.len() as u64);
            let n = cx.fs.free_name(docs, "Contatti.vcf");
            if cx.office_store.is_some_and(|w| !w(&n, v.as_bytes(), false)) {
                self.c.note = "Esportati solo in questa sessione: il disco non risponde".into();
            }
            cx.fs.add(docs, &n, Kind::Text(v), len, cx.now_min);
        }
        self.sync();
        true
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn pagina(&self) -> Option<String> {
        self.d.pagina.clone()
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | x << 12 | y);
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.send(K_SYS | SYS_WHEEL | d.clamp(-127, 127) as i8 as u8 as u32);
    }
    /// Ctrl+lettera (Ctrl+N nuovo, Ctrl+F cerca, Ctrl+D preferito, Ctrl+Z) prima del sistema;
    /// Ctrl+W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let f = self.d.fuoco();
        let r = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        self.d.segui(f, cx.reqs);
        r
    }
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.sent.3.casella(&self.d)
    }
    fn filtri(&self, _fs: &Fs) -> Vec<Filtro> {
        self.d.filtri.clone()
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
    fn cerca_su(&mut self, su: bool) {
        self.send(K_SYS | SYS_CERCA | su as u32);
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            let f = self.d.fuoco();
            self.send(K_MENU | id as u32);
            self.d.segui(f, cx.reqs);
        }
    }
}
