//! Gestionale (docs/gestionale.md): il cuore `haiku_gestionale` (`apps/gestionalecore`) sopra
//! l'archivio libero `haiku_archivio`, disegnato a comandi come Appunti. L'archivio è un file `.hbase`
//! di Documenti: aperto con un file, quello; senza, il primo che c'è, o «Archivio.hbase» al primo
//! cambio. Ogni cambio torna nel file, e su disco (`Ctx::office_store`).
use super::iso;
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_gestionale::{Base, Gestionale as Core, K_CLICK, K_MENU, K_SYS, SYS_WHEEL};

pub struct Gestionale {
    pub c: Core,
    file: Option<Id>,
    at: (i32, i32),
    sent: (Rect, i32),
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Gestionale {
    pub fn new(fs: &Fs, file: Option<Id>) -> Gestionale {
        let file = file.or_else(|| fs.children(fs.docs).into_iter().find(|&c| fs.node(c).name.ends_with(".hbase")));
        let base = match file.map(|f| &fs.node(f).kind) {
            Some(Kind::Text(t)) => Base::parse(t),
            _ => Base::default(),
        };
        let mut g = Gestionale { c: Core::new(base), file, at: (0, 0), sent: (Rect::default(), 0), buf: Vec::new(), d: iso::Decl::default() };
        g.sync();
        g
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn send(&mut self, k: u32) -> bool {
        let used = self.c.key(k);
        if used {
            self.sync();
        }
        used
    }

    /// Scrive l'archivio nel suo file (lo crea in Documenti se manca).
    fn save(&mut self, cx: &mut Ctx) {
        if !core::mem::take(&mut self.c.changed) {
            return;
        }
        let text = self.c.base.write();
        let f = match self.file.filter(|&f| cx.fs.exists(f)) {
            Some(f) => f,
            None => {
                let name = cx.fs.free_name(cx.fs.docs, "Archivio.hbase");
                let f = cx.fs.add(cx.fs.docs, &name, Kind::Text(String::new()), 0, cx.now_min);
                self.file = Some(f);
                f
            }
        };
        let disk = cx.fs.node(f).parent == cx.fs.docs;
        if disk && cx.office_store.is_some_and(|w| !w(&cx.fs.node(f).name, text.as_bytes(), true)) {
            cx.reqs.push(Req::Notify { app: AppKind::Base, title: "Gestionale".into(), body: "Salvato solo in questa sessione: il disco non risponde.".into() });
        }
        let n = cx.fs.node_mut(f);
        n.size = text.len() as u64;
        n.mtime = cx.now_min;
        n.kind = Kind::Text(text);
    }

    fn pos(&self, x: i32, y: i32) -> u32 {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        x << 12 | y
    }
}

impl App for Gestionale {
    fn kind(&self) -> AppKind {
        AppKind::Base
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Gestionale".into(), |f| String::from(fs.node(f).name.trim_end_matches(".hbase")))
    }
    fn size(&self) -> (i32, i32) {
        (1180, 720)
    }
    fn typing(&self) -> bool {
        self.c.edit.is_some() || self.c.ask.is_some()
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if self.sent != (r, th.fs) {
            self.sent = (r, th.fs);
            iso::metrics(p, &th, r).into_iter().for_each(|k| _ = self.c.key(k));
        }
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        let old = p.clip_to(r);
        iso::paint_cmds(p, &th, r, &self.buf);
        p.restore(old);
        self.sync();
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let k = self.pos(x, y);
        self.send(K_CLICK | k);
        self.save(cx);
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.send(K_SYS | SYS_WHEEL | d.clamp(-127, 127) as i8 as u8 as u32);
    }
    /// Ctrl+tasto prima del sistema (Ctrl+N nuova riga, Ctrl+F cerca, Ctrl+Z); Ctrl+W, Q e S al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let used = iso::code(k, m).is_some_and(|c| self.send(c));
        self.save(cx);
        used
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            self.send(K_MENU | id as u32);
            self.save(cx);
        }
    }
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        self.save(cx);
        self.file.filter(|&f| cx.fs.exists(f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archivio_d_esempio() {
        let b = Base::parse(crate::fs::NEGOZIO);
        let o = b.table("Ordini").unwrap();
        assert!(b.tables.len() >= 3 && b.tables[o].rows.len() >= 4);
        assert_eq!(Base::parse(&b.write()), b);
        let (_, g) = b.view(o, &b.tables[o].views[0].1);
        assert!(!g[0].1.is_empty());
    }
}
