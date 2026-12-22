//! Documenti come Writer (LibreOffice): il cuore `haiku_carta` (`apps/cartacore`) disegna a
//! comandi (`iso::paint_cmds`) e dichiara ☰, verbi e riga in fondo (`iso::decl`), come Testo.
//! Formato nativo `.hdoc` (`Kind::Rich`, `haiku_carta::rich`): una riga per paragrafo, il primo
//! carattere è lo stile, i segni U+E000+k cambiano grassetto, corsivo e sottolineato.
//! Word e ODT si aprono e si esportano (`haiku_office::rich`).
use super::iso;
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use haiku_carta::{rich, slot_char, Carta, SLOTS};
use haiku_office::rich::{read_docx_colors, read_odt_colors, write_docx_colors, write_odt_colors};
use haiku_office::zip;
use haiku_testo::{K_CLICK, K_MENU, K_SHIFT, K_SYS, SYS_CERCA, SYS_RIGA};

/// Pacchetto docx (o odt) del documento. None se non entra nei buffer.
pub fn package(c: &Carta, odt: bool) -> Option<Vec<u8>> {
    let (text, runs) = rich::flat(&c.t.lines, &c.t.side.runs);
    let (tags, col) = (&c.t.side.tags, &c.t.side.colori);
    let turns = runs.windows(2).filter(|w| w[0] != w[1]).count();
    let cap = text.len() * 8 + (tags.len() + turns) * 256 + 16 * 1024;
    let (mut xml, mut z) = (vec![0u8; cap], vec![0u8; cap]);
    let n = if odt { write_odt_colors(text.as_bytes(), tags, &runs, col, &mut xml, &mut z) } else { write_docx_colors(text.as_bytes(), tags, &runs, col, &mut xml, &mut z) }.ok()?;
    z.truncate(n);
    Some(z)
}

/// Legge un docx o un odt. None se il file non è leggibile.
pub fn unpack(data: &[u8], odt: bool) -> Option<Carta> {
    const CAP: usize = 256 * 1024;
    let (mut xml, mut out, mut fm, mut runs) = (vec![0u8; CAP], vec![0u8; CAP], vec![0u8; CAP / 4], vec![0u8; CAP]);
    let mut col = [0u32; 31];
    let d = zip::extract(data, if odt { &b"content.xml"[..] } else { b"word/document.xml" }, &mut xml).ok()?;
    let (k, n) = if odt { read_odt_colors(&xml[..d], &mut out, &mut fm, &mut runs, &mut col) } else { read_docx_colors(&xml[..d], &mut out, &mut fm, &mut runs, &mut col) }.ok()?;
    let (mut lines, mut r) = rich::unflat(core::str::from_utf8(&out[..k]).ok()?, &runs[..k]);
    lines.truncate(n.max(1));
    r.truncate(lines.len());
    let tags = fm.iter().copied().take(lines.len()).collect();
    let mut c = Carta::new(lines, tags, r);
    c.t.side.colori = col.iter().take_while(|&&c| c > 0).map(|c| c & 0xFF_FFFF).collect();
    Some(c)
}

pub struct Documents {
    pub file: Option<Id>,
    pub c: Carta,
    pub dirty: bool,
    /// L'ultimo salvataggio è fallito: pallino corallo finché non riesce.
    pub errore: bool,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Barra unica: l'ultimo `SYS_RIGA` mandato (su, spostamento).
    su: u32,
    area: Rect,
}

impl Documents {
    pub fn new(fs: &Fs, file: Option<Id>) -> Documents {
        let mut c = match file.and_then(|f| fs.get(f)).map(|n| (&n.kind, n.name.as_str())) {
            Some((Kind::Rich(t), _)) => Carta::from_hdoc(t),
            Some((Kind::Office(d), name)) => unpack(d, name.ends_with(".odt")).unwrap_or_else(|| Carta::from_hdoc("")),
            _ => Carta::from_hdoc(""),
        };
        // Cerca sta nel titolo (record 10): sotto il titolo scende solo Sostituisci.
        c.key(K_SYS | SYS_CERCA);
        let mut d = Documents { file, c, dirty: false, errore: false, at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default(), su: 0, area: Rect::default() };
        d.sync();
        d
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn fail(cx: &mut Ctx, body: &str) {
        cx.reqs.push(Req::Notify { app: AppKind::Documents, title: "Carta".into(), body: body.into() });
    }

    /// Nome del file senza estensione.
    fn base(&self, fs: &Fs) -> String {
        let n = self.file.filter(|&f| fs.exists(f)).map_or("Senza titolo", |f| fs.node(f).name.as_str());
        String::from(n.rsplit_once('.').map_or(n, |(s, _)| s))
    }

    pub fn save(&mut self, cx: &mut Ctx) {
        let text = self.c.hdoc();
        // Un file Word/ODT aperto si salva come nuovo documento .hdoc, senza sovrascriverlo.
        let own = self.file.filter(|&f| cx.fs.exists(f) && matches!(cx.fs.node(f).kind, Kind::Rich(_)));
        let name = match own {
            Some(f) => cx.fs.node(f).name.clone(),
            None => cx.fs.free_name(cx.fs.docs, &format!("{}.hdoc", self.base(cx.fs))),
        };
        if cx.office_store.is_some_and(|write| !write(&name, text.as_bytes(), own.is_some())) {
            Self::fail(cx, "Salvataggio su disco non riuscito. Le modifiche restano nella finestra.");
            self.errore = true;
            return;
        }
        self.errore = false;
        let f = own.unwrap_or_else(|| {
            let docs = cx.fs.docs;
            let f = cx.fs.add(docs, &name, Kind::Rich(String::new()), 0, cx.now_min);
            self.file = Some(f);
            f
        });
        let node = cx.fs.node_mut(f);
        node.size = text.len() as u64;
        node.mtime = cx.now_min;
        node.kind = Kind::Rich(text);
        self.dirty = false;
    }

    /// Esporta come nuovo file docx o odt nella cartella Documenti.
    fn export(&mut self, cx: &mut Ctx, odt: bool) {
        if odt && self.c.t.side.tags.iter().any(|&t| (t & rich::BREAK) >= rich::SECT_NEXT) {
            Self::fail(cx, "ODT non conserva ancora le sezioni: salva in .hdoc o esporta in DOCX.");
            return;
        }
        let Some(data) = package(&self.c, odt) else {
            Self::fail(cx, "Esportazione non riuscita. Il documento originale è invariato.");
            return;
        };
        let n = cx.fs.free_name(cx.fs.docs, &format!("{}.{}", self.base(cx.fs), if odt { "odt" } else { "docx" }));
        if cx.office_store.is_some_and(|write| !write(&n, &data, false)) {
            Self::fail(cx, "Impossibile scrivere il file esportato su disco.");
            return;
        }
        let (docs, size) = (cx.fs.docs, data.len() as u64);
        cx.fs.add(docs, &n, Kind::Office(data), size, cx.now_min);
    }

    /// Un messaggio al cuore: vero se lo usa.
    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k);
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

impl App for Documents {
    fn stato(&self) -> Stato {
        if self.errore { Stato::Errore } else { Stato::da(self.file.is_some(), self.dirty) }
    }
    fn kind(&self) -> AppKind {
        AppKind::Documents
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| "Senza titolo".into())
    }
    fn size(&self) -> (i32, i32) {
        (920, 600)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let mut fresh = self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        // Larghezze delle lettere a 64 punti, una volta: si misurano senza disegnarle.
        while let Some(i) = self.c.need() {
            let face = if i == 0 { Face::Ui } else { Face::Title };
            let w: Vec<u16> = (0..SLOTS).map(|s| p.fonts.as_ref().map_or(2048, |f| f.adv64(face, slot_char(s), 64, Weight::Regular)) as u16).collect();
            self.c.give(i, &w);
            fresh = true;
        }
        (self.at, self.area) = ((r.x, r.y), r);
        self.c.paint(&mut self.buf);
        let old = p.clip_to(r);
        self.sent.disegna(p, &th, r, &self.buf, Some(cx.icons));
        p.restore(old);
        if fresh {
            self.sync();
        }
    }
    fn riga(&self, _p: &mut Painter, _th: &crate::theme::Theme) -> Option<[i32; 5]> {
        self.d.riga
    }
    fn draw_riga(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        if let Some(v) = self.d.riga {
            self.c.paint(&mut self.buf);
            iso::paint_riga(p, cx.th, r, self.sent.0, v, &self.buf);
        }
    }
    fn riga_su(&mut self, su: bool, dx: i32) {
        let k = (su as u32) << 12 | dx.clamp(0, 0xFFF) as u32;
        if k != self.su {
            self.su = k;
            self.send(K_SYS | SYS_RIGA | k);
        }
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn scelti(&self) -> Option<crate::app::Scelti> {
        self.d.accanto(self.at, self.area, self.c.accanto(), &[(44, None), (45, None), (46, None), (haiku_carta::COLORE, Some(Sym::Tinta)), (0, None), (51, Some(Sym::List)), (4, Some(Sym::Copy))])
    }
    fn chiede(&mut self) -> Option<Chiede> {
        let [x, y, w, h] = self.c.colora.take()?;
        Some(Chiede::Colore(Colore { sotto: Rect::new(self.at.0 + x, self.at.1 + y, w, h), ora: self.c.colore(), usati: self.c.colori(), niente: Some("Colore del testo"), id: 0 }))
    }
    fn colore(&mut self, _cx: &mut Ctx, _id: u16, c: Option<u32>) {
        let v = self.c.t.ver;
        self.c.dai_colore(c);
        self.dirty |= self.c.t.ver != v;
        self.sync();
    }
    fn sbaglio(&self) -> Option<Sbaglio> {
        let (r, n) = self.c.t.sbaglio.as_ref()?;
        Some(iso::sbaglio(self.at, *r, n.frase, &n.giusto))
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, m: Mods) {
        self.click(x, y, m.shift);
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
    /// Ctrl+tasto e tasti F prima del sistema (come Writer); Ctrl+N, W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('n' | 'w' | 'q' | 's')) || matches!(k, Key::F(_))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // Appunti condivisi con le altre app (docs/analisi-ui-ux.md): dentro e fuori dal cuore.
        self.c.t.clip_in(cx.clip);
        let f = self.d.fuoco();
        let r = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        if self.c.t.clip != *cx.clip {
            *cx.clip = self.c.t.clip.clone();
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
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let mut m = vec![(
            "Archivio",
            vec![
                MenuItem::new("Nuovo foglio", "Ctrl N", 800).sym(Sym::Plus),
                MenuItem::new("Esporta come Word (.docx)", "", 808),
                MenuItem::new("Esporta come OpenDocument (.odt)", "", 809),
            ],
        )];
        m.extend(self.d.menus.iter().cloned());
        m
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            800 => cx.reqs.push(Req::Launch(AppKind::Documents)),
            808 | 809 => self.export(cx, id == 809),
            _ => {
                if let Some(id) = id.checked_sub(iso::APP_IDS) {
                    let f = self.d.fuoco();
                    self.c.t.clip_in(cx.clip);
                    self.send(K_MENU | id as u32);
                    *cx.clip = self.c.t.clip.clone();
                    self.d.segui(f, cx.reqs);
                }
            }
        }
    }
    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        if self.dirty {
            self.save(cx);
        }
        self.file.filter(|&f| cx.fs.exists(f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_carta::rich::{PAGE, RUN_B, RUN_I, SECT_NEXT};

    #[test]
    fn interruzioni_via_scrivania_salva_e_riapri() {
        use crate::Desk;
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let mut d = Desk::new(1080, 800, 256);
        let id = d.open(AppKind::Documents, None);
        d.settle();
        for ch in "Capitolo ès".chars() {
            d.key(Key::Char(ch), Mods::NONE);
        }
        d.key(Key::Left, Mods::NONE); // divide accanto a una lettera UTF-8
        d.key(Key::Enter, ctrl);
        d.key(Key::End, Mods::NONE);
        d.key(Key::Enter, Mods { shift: true, ..ctrl });
        for ch in "Appendice".chars() {
            d.key(Key::Char(ch), Mods::NONE);
        }
        d.key(Key::Char('s'), ctrl);

        let file = d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").unwrap();
        let a = Documents::new(&d.fs, Some(file));
        assert_eq!(a.c.t.lines, ["Capitolo è", "s", "Appendice"]);
        assert_eq!(a.c.t.side.tags, [0, PAGE, SECT_NEXT]);
        let w = d.w as usize;
        let mut frame = vec![0u32; w * d.h as usize];
        d.frame(&mut frame, w);
        assert!(d.app_of(id).is_some());
        // Il primo Backspace toglie l'interruzione, non fonde i paragrafi.
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Backspace, Mods::NONE);
        d.key(Key::Char('s'), ctrl);
        let a = Documents::new(&d.fs, Some(file));
        assert_eq!(a.c.t.lines, ["Capitolo è", "s", "Appendice"]);
        assert_eq!(a.c.t.side.tags[2], 0);
    }

    #[test]
    fn errore_disco_non_finge_un_salvataggio() {
        let mut d = crate::Desk::new(1080, 800, 256);
        d.office_store = Some(|_, _, _| false);
        d.open(AppKind::Documents, None);
        d.settle();
        d.key(Key::Char('a'), Mods::NONE);
        d.key(Key::Char('s'), Mods::CMD);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").is_none());
        d.office_store = Some(|n, b, replace| n == "Senza titolo.hdoc" && b == b"@a" && !replace);
        d.key(Key::Char('s'), Mods::CMD);
        assert!(d.fs.lookup(d.fs.docs, "Senza titolo.hdoc").is_some());
    }

    #[test]
    fn esporta_e_rileggi_docx_e_odt() {
        let lines = ["Titolo", "Centro con parola forte", "Riga & <fine> corsiva"].map(String::from).to_vec();
        let mut runs: Vec<Vec<u8>> = lines.iter().map(|l| vec![0; l.chars().count()]).collect();
        runs[1][17..].fill(RUN_B);
        runs[2][14..].fill(RUN_I);
        let c = Carta::new(lines.clone(), vec![1, 1 << 2, 0], runs.clone());
        for odt in [false, true] {
            let back = unpack(&package(&c, odt).unwrap(), odt).unwrap();
            assert_eq!(back.t.lines, lines);
            assert_eq!(back.t.side.tags[..2], [1, 1 << 2]);
            assert_eq!(back.t.side.runs, runs);
        }
    }
}
