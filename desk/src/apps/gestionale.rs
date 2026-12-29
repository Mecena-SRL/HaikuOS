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
use haiku_gestionale::{Base, Gestionale as Core, K_CLICK, K_MENU};

pub struct Gestionale {
    pub c: Core,
    file: Option<Id>,
    at: (i32, i32),
    sent: iso::Misure,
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
        let mut g = Gestionale { c: Core::new(base), file, at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default() };
        g.sync();
        g
    }

    /// Officina: lo stesso archivio, l'altra faccia (si disegna, il dietro si deduce).
    pub fn officina(fs: &Fs, file: Option<Id>) -> Gestionale {
        let mut g = Gestionale::new(fs, file);
        g.c.officina = true;
        g.c.posti = Default::default();
        g.c.resume();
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

    /// Scrive l'archivio nel suo file (lo crea in Documenti se manca); prima importa ed esporta se chiesto.
    fn save(&mut self, cx: &mut Ctx) {
        match self.c.want_clip.take() {
            Some(2) => {
                let clip = cx.clip.clone();
                self.c.paste(&clip);
                self.sync();
            }
            Some(k) => {
                let text = self.c.edit.clone().unwrap_or_else(|| self.c.copy_text());
                *cx.clip = text;
                if k == 1 && self.c.edit.is_none() {
                    self.c.clear_chosen();
                    self.sync();
                }
            }
            None => {}
        }
        if core::mem::take(&mut self.c.want_files) {
            let mut v = Vec::new();
            for d in [cx.fs.docs, cx.fs.downloads, cx.fs.pictures] {
                for f in cx.fs.children(d) {
                    if !cx.fs.node(f).is_dir() && !cx.fs.node(f).name.ends_with(".hbase") {
                        v.extend(cx.fs.rel(cx.fs.home, f));
                    }
                }
            }
            self.c.files = v;
            self.sync();
        }
        if let Some(path) = self.c.want_open.take() {
            let name = path.rsplit('/').next().unwrap_or(&path);
            // Spostato dopo l'allegato: si cerca per nome.
            let all = [cx.fs.docs, cx.fs.downloads, cx.fs.pictures];
            let found = all.into_iter().flat_map(|d| cx.fs.children(d)).find(|&f| cx.fs.rel(cx.fs.home, f).as_deref() == Some(path.as_str()));
            match found.or_else(|| all.into_iter().flat_map(|d| cx.fs.children(d)).find(|&f| cx.fs.node(f).name == name)) {
                Some(f) => cx.reqs.push(Req::Open(f)),
                None => super::office_files::notify(cx, AppKind::Base, &alloc::format!("Non trovo «{name}» tra i file.")),
            }
        }
        if core::mem::take(&mut self.c.want_import) {
            let mut ts = Vec::new();
            for f in cx.fs.children(cx.fs.downloads) {
                let n = cx.fs.node(f);
                let data = match &n.kind {
                    Kind::Text(t) => t.as_bytes(),
                    Kind::Office(b) => b.as_slice(),
                    _ => continue,
                };
                if let Some(rows) = table_rows(&n.name, data) {
                    let name = n.name.rsplit_once('.').map_or(n.name.as_str(), |x| x.0);
                    ts.push(haiku_archivio::from_rows(name, &rows));
                }
            }
            let k = self.c.import(ts);
            let body = if k == 0 { String::from("Niente da importare in Scaricati (.csv o .xlsx).") } else { alloc::format!("Importate {k} tabelle da Scaricati.") };
            super::office_files::notify(cx, AppKind::Base, &body);
        }
        if let (Some(2), Some(r)) = (self.c.export, self.c.sel) {
            // Fattura elettronica (FatturaPA) nei Documenti, col nome che vuole lo SDI; l'avviso dice cosa manca.
            self.c.export = None;
            let (name, xml, mancano) = haiku_archivio::sdi::fattura(&self.c.base, self.c.t, r);
            let name = cx.fs.free_name(cx.fs.docs, &name);
            if cx.office_store.is_some_and(|w| !w(&name, xml.as_bytes(), false)) {
                super::office_files::notify(cx, AppKind::Base, "Fattura non salvata: il disco non risponde.");
            } else {
                let size = xml.len() as u64;
                cx.fs.add(cx.fs.docs, &name, Kind::Text(xml), size, cx.now_min);
                let body = if mancano.is_empty() { alloc::format!("Pronta nei Documenti: {name}") } else { alloc::format!("{name} nei Documenti, ma mancano: {}", mancano.join(", ")) };
                super::office_files::notify(cx, AppKind::Base, &body);
            }
        }
        if let Some(k) = self.c.export.take() {
            let sheet = self.c.sheet();
            let (data, ext) = match k {
                0 => (pdf(&self.c.base.tables[self.c.t].name, &sheet), "pdf"),
                1 => (Some(csv(&sheet).into_bytes()), "csv"),
                _ => (xlsx(&sheet), "xlsx"),
            };
            match data.and_then(|d| super::office_files::save_copy(cx, AppKind::Base, self.file, d, ext)) {
                Some(f) => {
                    let body = alloc::format!("Esportata nei Documenti: {}", cx.fs.node(f).name);
                    super::office_files::notify(cx, AppKind::Base, &body);
                }
                None => super::office_files::notify(cx, AppKind::Base, "Vista troppo grande per il PDF."),
            }
        }
        if self.c.today.is_empty() || cx.now_min % 1440 == 0 {
            let (d, m, y, _, _) = crate::fs::date_of(cx.now_min);
            let today = alloc::format!("{y}-{:02}-{d:02}", m + 1);
            if today != self.c.today {
                // Regole a tempo (docs/costruttore.md §6): una volta al giorno, all'apertura.
                self.c.today = today;
                for a in if self.c.officina { Vec::new() } else { self.c.avvisi() } {
                    super::office_files::notify(cx, self.kind(), &a);
                }
            }
        }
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

/// Righe di testo di un CSV o di un foglio Excel o LibreOffice (il primo, come lo legge Griglia).
fn table_rows(name: &str, data: &[u8]) -> Option<Vec<Vec<String>>> {
    let low = name.to_lowercase();
    let mut rows = if low.ends_with(".csv") {
        haiku_md::import::csv(core::str::from_utf8(data).ok()?)
    } else if low.ends_with(".xlsx") || low.ends_with(".ods") {
        super::griglia::tabella(name, data)?
    } else {
        return None;
    };
    // Via le righe e le colonne vuote in fondo.
    rows.retain(|r: &Vec<String>| r.iter().any(|c| !c.trim().is_empty()));
    let w = rows.iter().map(|r| r.iter().rposition(|c| !c.trim().is_empty()).map_or(0, |i| i + 1)).max()?;
    rows.iter_mut().for_each(|r| r.truncate(w));
    (rows.len() > 1).then_some(rows)
}

/// Excel della vista: numeri e date restano tali.
fn xlsx(sheet: &[Vec<String>]) -> Option<Vec<u8>> {
    let mut b = haiku_griglia::Book::new();
    for (r, row) in sheet.iter().enumerate() {
        for (c, v) in row.iter().enumerate().filter(|x| !x.1.is_empty()) {
            // Un testo che comincia con «=» resta testo, non diventa una formula.
            let v = if v.starts_with('=') { alloc::format!("'{v}") } else { v.clone() };
            b.enter(0, r as u32, c as u16, &v, true);
        }
    }
    haiku_griglia::file::write(&b, "vista.xlsx").ok()
}

/// CSV della vista (virgolette dove servono).
fn csv(sheet: &[Vec<String>]) -> String {
    let mut o = String::new();
    for r in sheet {
        let cells: Vec<String> = r.iter().map(|c| if c.contains([',', '"', '\n']) { alloc::format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() }).collect();
        o.push_str(&cells.join(","));
        o.push('\n');
    }
    o
}

/// PDF della vista: colonne allineate, 50 righe per pagina.
fn pdf(title: &str, sheet: &[Vec<String>]) -> Option<Vec<u8>> {
    let n = sheet.first()?.len();
    let ws: Vec<usize> = (0..n).map(|c| sheet.iter().map(|r| r.get(c).map_or(0, |s| s.chars().count())).max().unwrap_or(0).clamp(4, 22)).collect();
    let line = |r: &Vec<String>| -> String {
        let mut l = String::new();
        for (c, w) in ws.iter().enumerate() {
            let s: String = r.get(c).map_or("", |s| s.as_str()).chars().take(*w).collect();
            l.push_str(&s);
            l.push_str(&" ".repeat(w - s.chars().count() + 2));
        }
        String::from(l.trim_end())
    };
    let mut pages = Vec::new();
    for chunk in sheet[1..].chunks(48) {
        let mut p = alloc::format!("# {title}\n{}\n", line(&sheet[0]));
        for r in chunk {
            p.push_str(&line(r));
            p.push('\n');
        }
        pages.push(p);
    }
    if pages.is_empty() {
        pages.push(alloc::format!("# {title}\n{}\n", line(&sheet[0])));
    }
    let refs: Vec<&str> = pages.iter().map(|p| p.trim_end()).collect();
    let mut out = alloc::vec![0; 256 * 1024 + refs.iter().map(|p| p.len() * 2).sum::<usize>()];
    let len = haiku_office::pdf::write_text(&refs, &mut out)?;
    out.truncate(len);
    Some(out)
}

impl App for Gestionale {
    fn kind(&self) -> AppKind {
        if self.c.officina { AppKind::Officina } else { AppKind::Base }
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| if self.c.officina { "Officina".into() } else { "Gestionale".into() }, |f| String::from(fs.node(f).name.trim_end_matches(".hbase")))
    }
    fn size(&self) -> (i32, i32) {
        (1180, 720)
    }
    fn typing(&self) -> bool {
        self.c.edit.is_some() || self.c.ask.is_some()
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        let old = p.clip_to(r);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        p.restore(old);
        self.sync();
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, m: Mods) {
        let k = self.pos(x, y);
        self.c.extend = m.shift;
        self.send(K_CLICK | k);
        self.save(cx);
    }
    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if self.c.drop_at(x - self.at.0, y - self.at.1) {
            self.sync();
            self.save(cx);
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    /// Ctrl+tasto prima del sistema (Ctrl+N nuova riga, Ctrl+F cerca, Ctrl+Z); Ctrl+W, Q e S al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let used = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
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

    #[test]
    fn importa_ed_esporta() {
        let rows = table_rows("Spese.csv", "Voce,Importo\nAffitto,\"1.200,00\"\nLuce,85\n,\n".as_bytes()).unwrap();
        let t = haiku_archivio::from_rows("Spese", &rows);
        assert_eq!((t.rows.len(), t.fields[1].kind.clone()), (2, haiku_archivio::Kind::Num));
        let sheet = alloc::vec![alloc::vec!["Voce".into(), "Nota".into()], alloc::vec!["Affitto".into(), "a, b".into()]];
        assert_eq!(csv(&sheet), "Voce,Nota\nAffitto,\"a, b\"\n");
        assert!(pdf("Spese", &sheet).unwrap().starts_with(b"%PDF"));
        let back = table_rows("Spese.xlsx", &xlsx(&sheet).unwrap()).unwrap();
        assert_eq!(back[1], ["Affitto", "a, b"]);
    }
}
