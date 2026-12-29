//! Lavagna libera (file `.canvas`, JSON Canvas come Obsidian): schede di testo Markdown, note,
//! collegamenti e gruppi su un piano senza bordi, frecce a gomito fra le schede.
//! Clic = sceglie; clic sulla scheda scelta = la scrive (testo) o la apre (nota); si trascina per
//! spostare, dal pallino a destra per collegare, sul fondo per scorrere; Canc la toglie.
use super::*;
use crate::draw::*;
use haiku_md::canvas::{Canvas, NodeKind};
use haiku_testo::draw::{tinta, RED, TINTA};

/// I colori `"1"`..`"6"` di JSON Canvas (rosso, arancio, giallo, verde, azzurro, viola) coi pigmenti del manuale.
const TINT: [u32; 6] = [0xC03A20, 0xC97C14, 0xD9A441, 0x208F5A, 0x2B6FD8, 0x7653D6];

/// Una guida: la linea che allinea (verticale o no, dove, da, a) e il vuoto fra le due cose (da, a), sul piano.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Guida {
    pub ritta: bool,
    pub dove: i32,
    pub tratto: (i32, i32),
    pub vuoto: Option<(i32, i32)>,
}

/// Le guide di `r` (x, y, w, h) con gli altri: bordi e mezzi a meno di `s` si allineano. Quanto spostarla, e che cosa
/// disegnare: per ogni verso una linea sola, con la cosa più vicina.
pub(crate) fn guide(r: [i32; 4], altri: &[[i32; 4]], s: i32) -> ((i32, i32), Vec<Guida>) {
    let (mut d, mut v) = ([0; 2], Vec::new());
    for k in 0..2 {
        let j = 1 - k;
        let punti = |r: &[i32; 4]| [r[k], r[k] + r[k + 2] / 2, r[k] + r[k + 2]];
        // Quanto manca, poi quanto è lontana per l'altro verso.
        let lontana = |a: &[i32; 4]| (a[j] - r[j] - r[j + 2]).max(r[j] - a[j] - a[j + 2]);
        let Some((m, dove, a)) = altri.iter().flat_map(|a| punti(a).into_iter().flat_map(move |p| punti(&r).map(|q| (p - q, p, a)))).filter(|t| t.0.abs() <= s).min_by_key(|t| (t.0.abs(), lontana(t.2))) else { continue };
        d[k] = m;
        let (a0, a1, r0, r1) = (a[j], a[j] + a[j + 2], r[j], r[j] + r[j + 2]);
        let vuoto = if a1 < r0 { Some((a1, r0)) } else if r1 < a0 { Some((r1, a0)) } else { None };
        // Con un'altra in mezzo non è vuoto: niente numero.
        let vuoto = vuoto.filter(|v| !altri.iter().any(|b| b[k] <= dove && dove <= b[k] + b[k + 2] && b[j] < v.1 && b[j] + b[j + 2] > v.0));
        v.push(Guida { ritta: k == 0, dove, tratto: (a0.min(r0), a1.max(r1)), vuoto });
    }
    // Allineata in un verso si è spostata anche nell'altro: le misure seguono.
    for g in &mut v {
        let m = d[g.ritta as usize];
        let (r0, r1) = if g.ritta { (r[1], r[1] + r[3]) } else { (r[0], r[0] + r[2]) };
        let segui = |x: i32| if x == r0 || x == r1 { x + m } else { x };
        (g.tratto, g.vuoto) = ((segui(g.tratto.0), segui(g.tratto.1)), g.vuoto.map(|(a, b)| (segui(a), segui(b))));
    }
    ((d[0], d[1]), v)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Drag {
    Move { node: usize, from: (i32, i32), orig: (i32, i32), moved: bool, again: bool },
    Pan { from: (i32, i32), orig: (i32, i32) },
    Link { node: usize, at: (i32, i32) },
}

pub(crate) struct Board {
    pub c: Canvas,
    /// Punto del piano in alto a sinistra della vista.
    pub pan: (i32, i32),
    /// Zoom in centesimi.
    pub z: i32,
    pub sel: Option<usize>,
    /// Scheda di testo che si sta scrivendo (il testo è in `Appunti::t`).
    pub edit: Option<usize>,
    pub drag: Option<Drag>,
    /// Elenco delle note da mettere sulla lavagna.
    pub pick: bool,
    /// Area della lavagna sullo schermo.
    pub r: [i32; 4],
    /// Le guide della scheda che si sposta.
    pub guide: Vec<Guida>,
    /// Al primo disegno lo zoom si adatta perché si veda tutto.
    fit: bool,
}

impl Board {
    pub fn new(src: &str) -> Board {
        let c = Canvas::parse(src);
        let pan = (c.nodes.iter().map(|n| n.x).min().unwrap_or(0) - 40, c.nodes.iter().map(|n| n.y).min().unwrap_or(0) - 40);
        Board { c, pan, z: 100, sel: None, edit: None, drag: None, pick: false, r: [0; 4], guide: Vec::new(), fit: true }
    }
    /// Piano → schermo.
    fn sx(&self, x: i32) -> i32 {
        self.r[0] + (x - self.pan.0) * self.z / 100
    }
    fn sy(&self, y: i32) -> i32 {
        self.r[1] + (y - self.pan.1) * self.z / 100
    }
    fn screen(&self, i: usize) -> [i32; 4] {
        let n = &self.c.nodes[i];
        [self.sx(n.x), self.sy(n.y), n.w * self.z / 100, n.h * self.z / 100]
    }
    /// La scheda `i` si allinea alle altre in vista a meno di `s` punti del piano (0: solo le guide).
    fn allinea(&mut self, i: usize, s: i32) {
        let r = |n: &haiku_md::canvas::Node| [n.x, n.y, n.w, n.h];
        let (z, q) = (self.z, self.r);
        let in_vista = |j: usize| { let c = self.screen(j); c[0] < q[0] + q[2] && c[1] < q[1] + q[3] && c[0] + c[2] > q[0] && c[1] + c[3] > q[1] };
        let altri: Vec<[i32; 4]> = (0..self.c.nodes.len()).filter(|&j| j != i && self.c.nodes[j].kind != NodeKind::Group && in_vista(j)).map(|j| r(&self.c.nodes[j])).collect();
        let (d, g) = guide(r(&self.c.nodes[i]), &altri, s * 100 / z);
        let n = &mut self.c.nodes[i];
        (n.x, n.y, self.guide) = (n.x + d.0, n.y + d.1, g);
    }
}

/// Azioni della barra in alto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Tool {
    Card,
    Note,
    ZoomOut,
    ZoomIn,
}

impl Appunti {
    pub(crate) fn is_board(&self) -> bool {
        self.board.is_some()
    }

    /// Nuova lavagna con una scheda d'inizio.
    pub fn new_board(&mut self) {
        let mut n = 1;
        let name = loop {
            let s = if n == 1 { String::from("Lavagna.canvas") } else { format!("Lavagna {n}.canvas") };
            if !self.notes.iter().any(|x| x.0 == s) {
                break s;
            }
            n += 1;
        };
        let mut c = Canvas::default();
        c.nodes.push(haiku_md::canvas::Node { id: c.fresh_id(1), kind: NodeKind::Text, x: 0, y: 0, w: 260, h: 120, text: String::from("## Idea\nScrivi qui: un clic sceglie, un altro clic scrive."), color: String::new(), extra: String::new() });
        self.filter = Filter::All;
        self.create(&name, &c.write());
    }

    /// Il testo che si scrive torna nella scheda; la lavagna torna nel file.
    pub(crate) fn board_save(&mut self) {
        let (Some(i), Some(b)) = (self.cur, &mut self.board) else { return };
        if let Some(e) = b.edit {
            if let Some(n) = b.c.nodes.get_mut(e) {
                n.text = self.t.text();
            }
        }
        let s = b.c.write();
        // Solo aprirla non la riscrive: conta il contenuto, non com'è impaginato il file.
        if s != self.notes[i].1 && b.c != Canvas::parse(&self.notes[i].1) {
            self.notes[i].1 = s;
            if !self.changed.contains(&i) {
                self.changed.push(i);
            }
            // Le note sulla lavagna sono fili del grafo.
            self.reindex();
        }
    }

    fn board_edit(&mut self, e: Option<usize>) {
        self.board_save();
        let Some(b) = &mut self.board else { return };
        b.edit = e.filter(|&i| b.c.nodes.get(i).is_some_and(|n| n.kind == NodeKind::Text));
        let text = b.edit.map(|i| b.c.nodes[i].text.clone()).unwrap_or_default();
        let m = self.t.m;
        self.t = Testo::new(&text, "scheda.md");
        self.t.resize(m);
        self.t.go(self.t_end(), false);
        self.seen = self.t.ver;
    }

    /// Scheda nuova al centro della vista (e subito da scrivere), o una nota.
    fn board_add(&mut self, file: Option<String>) {
        let Some(b) = &mut self.board else { return };
        let (cx, cy) = (b.pan.0 + b.r[2] * 50 / b.z - 130, b.pan.1 + b.r[3] * 50 / b.z - 60);
        let k = b.c.nodes.len() as i32 % 5 * 24;
        let id = b.c.fresh_id(b.c.nodes.len() as u64 + 77);
        let (kind, text, h) = match &file {
            Some(f) => (NodeKind::File, format!("{f}.md"), 150),
            None => (NodeKind::Text, String::new(), 110),
        };
        b.c.nodes.push(haiku_md::canvas::Node { id, kind, x: cx + k, y: cy + k, w: 260, h, text, color: String::new(), extra: String::new() });
        let i = b.c.nodes.len() - 1;
        b.sel = Some(i);
        b.pick = false;
        if file.is_none() {
            self.board_edit(Some(i));
        }
        self.board_save();
    }

    /// Tasti sulla lavagna quando non si scrive in una scheda.
    pub(crate) fn board_key(&mut self, b0: u32, ctrl: bool, shift: bool) -> Option<bool> {
        let b = self.board.as_mut()?;
        b.guide.clear();
        if b.edit.is_some() {
            if b0 == 27 {
                self.board_edit(None);
                return Some(true);
            }
            return None;
        }
        let ch = char::from_u32(b0).unwrap_or('\0');
        match b0 {
            27 if b.pick => b.pick = false,
            27 => b.sel = None,
            8 | haiku_testo::K_DEL => {
                let i = b.sel?;
                b.c.remove(i);
                b.sel = None;
                self.board_save();
            }
            13 => {
                let i = b.sel?;
                match b.c.nodes[i].kind {
                    NodeKind::File => {
                        let f = b.c.nodes[i].text.clone();
                        self.follow(f.trim_end_matches(".md"));
                    }
                    _ => self.board_edit(Some(i)),
                }
            }
            K_UP | K_DOWN | haiku_testo::K_LEFT | haiku_testo::K_RIGHT => {
                let d = [(0, -1), (0, 1), (-1, 0), (1, 0)][(b0 - K_UP) as usize];
                // Un punto alla volta, con Maiusc venti.
                let s = if shift { 20 } else { 1 };
                match b.sel {
                    Some(i) => {
                        b.c.nodes[i].x += d.0 * s;
                        b.c.nodes[i].y += d.1 * s;
                        b.allinea(i, 0);
                        self.board_save();
                    }
                    None => b.pan = (b.pan.0 + d.0 * 60, b.pan.1 + d.1 * 60),
                }
            }
            _ if ctrl && (ch == '+' || ch == '=') => b.z = (b.z + 20).min(200),
            _ if ctrl && ch == '-' => b.z = (b.z - 20).max(40),
            _ if ctrl => return None,
            _ => return Some(false),
        }
        Some(true)
    }

    /// Clic sulla lavagna: `None` se non la riguarda.
    pub(crate) fn board_click(&mut self, x: i32, y: i32, extend: bool, release: bool) -> Option<bool> {
        let b = self.board.as_mut()?;
        // Trascinamento in corso.
        if let Some(d) = b.drag {
            if extend && !release {
                let z = b.z;
                match d {
                    Drag::Move { node, from, orig, again, .. } => {
                        let moved = (x - from.0).abs() + (y - from.1).abs() > 4;
                        if moved {
                            let n = &mut b.c.nodes[node];
                            (n.x, n.y) = (orig.0 + (x - from.0) * 100 / z, orig.1 + (y - from.1) * 100 / z);
                            b.allinea(node, 6);
                            b.drag = Some(Drag::Move { node, from, orig, moved: true, again });
                        }
                    }
                    Drag::Pan { from, orig } => b.pan = (orig.0 - (x - from.0) * 100 / z, orig.1 - (y - from.1) * 100 / z),
                    Drag::Link { node, .. } => b.drag = Some(Drag::Link { node, at: (x, y) }),
                }
                return Some(true);
            }
            b.drag = None;
            b.guide.clear();
            match d {
                Drag::Move { node, moved: false, again: true, .. } => match b.c.nodes[node].kind {
                    NodeKind::File => {
                        let f = b.c.nodes[node].text.clone();
                        self.follow(f.trim_end_matches(".md"));
                        return Some(true);
                    }
                    NodeKind::Text => self.board_edit(Some(node)),
                    _ => {}
                },
                Drag::Move { moved: true, .. } => self.board_save(),
                Drag::Link { node, .. } => {
                    let inside = |r: &[i32; 4]| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3];
                    if let Some(&(_, Hit::BNode(j))) = self.hits.iter().rev().find(|(r, h)| inside(r) && matches!(h, Hit::BNode(_))) {
                        let b = self.board.as_mut()?;
                        let (a, c) = (b.c.nodes[node].id.clone(), b.c.nodes[j].id.clone());
                        if b.c.link(&a, &c) {
                            self.board_save();
                        }
                    }
                }
                _ => {}
            }
            if release {
                return Some(true);
            }
        }
        if release {
            return None;
        }
        None
    }

    /// Clic su una zona della lavagna (dopo la ricerca nelle zone).
    pub(crate) fn board_hit(&mut self, h: &Hit, x: i32, y: i32) -> bool {
        match *h {
            Hit::BNode(i) => {
                let Some(b) = &self.board else { return false };
                if b.edit == Some(i) {
                    return false;
                }
                if b.edit.is_some() {
                    self.board_edit(None);
                }
                let Some(b) = &mut self.board else { return false };
                let n = &b.c.nodes[i];
                b.drag = Some(Drag::Move { node: i, from: (x, y), orig: (n.x, n.y), moved: false, again: b.sel == Some(i) });
                b.sel = Some(i);
                b.pick = false;
            }
            Hit::BColore(i) => {
                let Some(b) = &self.board else { return false };
                self.colora = Some(b.screen(i));
            }
            Hit::BHandle(i) => {
                if let Some(b) = &mut self.board {
                    b.drag = Some(Drag::Link { node: i, at: (x, y) });
                }
            }
            Hit::BBack => {
                if self.board.as_ref().is_some_and(|b| b.edit.is_some()) {
                    self.board_edit(None);
                }
                let Some(b) = &mut self.board else { return false };
                b.sel = None;
                b.pick = false;
                b.drag = Some(Drag::Pan { from: (x, y), orig: b.pan });
            }
            Hit::BTool(t) => {
                let Some(b) = &mut self.board else { return false };
                match t {
                    Tool::Card => self.board_add(None),
                    Tool::Note => b.pick = !b.pick,
                    Tool::ZoomOut => b.z = (b.z - 20).max(40),
                    Tool::ZoomIn => b.z = (b.z + 20).min(200),
                }
            }
            Hit::BPick(j) => {
                let p = self.notes[j].0.clone();
                self.board_add(Some(p));
            }
            _ => return false,
        }
        true
    }

    /// Disegno della lavagna nell'area `r`.
    pub(crate) fn board_pane(&mut self, o: &mut Vec<u8>, r: [i32; 4], fs: i32) {
        let Some(b) = &mut self.board else { return };
        let bar = fs * 3;
        b.r = [r[0], r[1] + bar, r[2], r[3] - bar];
        if b.fit && !b.c.nodes.is_empty() {
            b.fit = false;
            let ns = &b.c.nodes;
            let (x0, y0) = (ns.iter().map(|n| n.x).min().unwrap_or(0), ns.iter().map(|n| n.y - 40).min().unwrap_or(0));
            let (x1, y1) = (ns.iter().map(|n| n.x + n.w).max().unwrap_or(0), ns.iter().map(|n| n.y + n.h).max().unwrap_or(0));
            b.z = ((b.r[2] - 48) * 100 / (x1 - x0).max(1)).min((b.r[3] - 48) * 100 / (y1 - y0).max(1)).clamp(30, 100) / 10 * 10;
            // Al centro se ci sta tutta, se no si parte dall'angolo in alto a sinistra (sul telefono).
            let fit = |len: i32, lo: i32, hi: i32| if len * 100 / b.z >= hi - lo + 48 { lo - ((len * 100 / b.z) - (hi - lo)) / 2 } else { lo - 24 * 100 / b.z };
            b.pan = (fit(b.r[2], x0, x1), fit(b.r[3], y0, y1));
        }
        let (z, pan, br) = (b.z, b.pan, b.r);
        rect(o, br, 0, WINDOW);
        // Puntini ogni 48 punti del piano.
        let step = (48 * z / 100).max(16);
        let (ox, oy) = ((-pan.0 * z / 100).rem_euclid(step), (-pan.1 * z / 100).rem_euclid(step));
        let mut gy = br[1] + oy;
        while gy < br[1] + br[3] {
            let mut gx = br[0] + ox;
            while gx < br[0] + br[2] {
                circle(o, gx, gy, 1, SEP);
                gx += step;
            }
            gy += step;
        }
        self.hits.push((br, Hit::BBack));
        let b = self.board.as_ref().unwrap();
        let n = b.c.nodes.len();
        // Il testo cala meno delle schede: resta da leggere anche da lontano.
        let fsz = (fs * z / 100).max(fs * 3 / 4).clamp(9, 40);
        // Gruppi sotto a tutto.
        for i in 0..n {
            let nd = &b.c.nodes[i];
            if nd.kind != NodeKind::Group {
                continue;
            }
            let s = b.screen(i);
            let c = colora(o, &nd.color).unwrap_or(SIDEBAR);
            rect(o, s, 14, c);
            rect(o, [s[0] + 2, s[1] + 2, s[2] - 4, s[3] - 4], 12, WINDOW);
            user(o, s[0] + 12, s[1] - fsz - 8, s[2], fsz, TEXT2, true, &nd.text);
        }
        // Frecce a gomito: dal lato di uscita al lato d'entrata.
        for e in &b.c.edges {
            let (Some(a), Some(c)) = (b.c.node(&e.from), b.c.node(&e.to)) else { continue };
            elbow(o, b.screen(a), b.screen(c), &e.label, fsz);
        }
        // Le guide passano sotto alle schede: si vedono nel vuoto e non barrano le parole.
        for g in &b.guide {
            let (a, e) = if g.ritta { (b.sy(g.tratto.0), b.sy(g.tratto.1)) } else { (b.sx(g.tratto.0), b.sx(g.tratto.1)) };
            let p = if g.ritta { b.sx(g.dove) } else { b.sy(g.dove) };
            rect(o, if g.ritta { [p, a - 8, 1, e - a + 16] } else { [a - 8, p, e - a + 16, 1] }, 0, RED);
        }
        let sel = b.sel;
        let edit = b.edit;
        let drag = b.drag;
        // La scelta sta sopra alle altre: spostandola non ci finisce sotto.
        for i in (0..n).filter(|&i| sel != Some(i)).chain(sel) {
            let b = self.board.as_ref().unwrap();
            let nd = b.c.nodes[i].clone();
            if nd.kind == NodeKind::Group {
                continue;
            }
            let s = b.screen(i);
            if s[1] > r[1] + r[3] || s[1] + s[3] < br[1] || s[0] > r[0] + r[2] || s[0] + s[2] < r[0] {
                continue;
            }
            let on = sel == Some(i);
            rect(o, [s[0] + 1, s[1] + 3, s[2], s[3]], 12, SEP);
            rect(o, s, 12, if on { ACCENT } else { SEP });
            let th = if on { 2 } else { 1 };
            rect(o, [s[0] + th, s[1] + th, s[2] - th * 2, s[3] - th * 2], (12 - th) as u8, WINDOW);
            if let Some(c) = colora(o, &nd.color) {
                // Il bordo in alto segue l'angolo della scheda.
                let r = [s[0] + th, s[1] + th, s[2] - th * 2, s[3] - th * 2];
                rect(o, r, (12 - th) as u8, c);
                rect(o, [r[0], r[1] + 6, r[2], r[3] / 2], 0, WINDOW);
                rect(o, [r[0], r[1] + 12, r[2], r[3] - 12], (12 - th) as u8, WINDOW);
            }
            let (x, w) = (s[0] + 14, s[2] - 28);
            let mut y = s[1] + 12;
            let bottom = s[1] + s[3] - 8;
            match nd.kind {
                NodeKind::Text if edit == Some(i) => {
                    self.raw_rows(o, 0..self.t.lines.len(), x, y, w, fsz);
                }
                NodeKind::Text => {
                    let note = haiku_md::parse(&nd.text);
                    // Le righe che non entrano nella scheda non si disegnano: restano tre puntini.
                    let h = self.t.m.h;
                    let vh = h.min(s[1] + s[3] - fsz * 11 / 8);
                    self.t.m.h = vh;
                    let mut altro = false;
                    for bl in &note.blocks {
                        if y + fsz > bottom {
                            altro = true;
                            break;
                        }
                        y = match bl.kind {
                            BK::H(l) => {
                                let sp: Vec<haiku_md::Span> = bl.spans.iter().map(|s| haiku_md::Span { st: s.st | haiku_md::BOLD, ..s.clone() }).collect();
                                self.flow(o, &sp, x, y, w, if l <= 2 { fsz + 3 } else { fsz + 1 }, 0, TEXT, false)
                            }
                            BK::Item(_, _, t) => {
                                if t > 0 {
                                    circle(o, x + 5, y + fsz * 4 / 5, fsz / 3 + 1, if t == 2 { ACCENT } else { TEXT3 });
                                    if t == 1 {
                                        circle(o, x + 5, y + fsz * 4 / 5, fsz / 3 - 1, WINDOW);
                                    }
                                } else {
                                    circle(o, x + 4, y + fsz * 4 / 5, 2, TEXT2);
                                }
                                self.flow(o, &bl.spans, x + fsz + 2, y, w - fsz - 2, fsz, 0, if t == 2 { TEXT3 } else { TEXT }, t == 2)
                            }
                            _ => self.flow(o, &bl.spans, x, y, w, fsz, 0, TEXT, false),
                        } + 2;
                        altro |= y - 2 - fsz * 16 / 10 >= vh;
                    }
                    self.t.m.h = h;
                    if altro {
                        label(o, x + w, s[1] + s[3] - fsz * 7 / 4, 0, fsz as u8, TEXT3, 0, "…");
                    }
                    if nd.text.trim().is_empty() {
                        label(o, x, y, 0, fsz as u8, TEXT3, 0, "Scheda vuota");
                    }
                }
                NodeKind::File => {
                    let path = nd.text.trim_end_matches(".md");
                    match self.vault.resolve(path) {
                        Some(v) => {
                            let e = &self.vault.notes[v];
                            let t = e.note.title();
                            label(o, x, y, 0, (fsz - 3) as u8, ACCENT, 1, "NOTA");
                            y += fsz + 4;
                            user(o, x, y, w, fsz + 2, TEXT, true, if t.is_empty() { e.name() } else { &t });
                            y += fsz * 2;
                            let snip = e.note.blocks.iter().find(|b| matches!(b.kind, BK::P)).map(|b| b.spans.clone()).unwrap_or_default();
                            let mark = o.len();
                            let end = self.flow(o, &snip, x, y, w, fsz - 1, 32, TEXT2, false);
                            if end > bottom {
                                // Troppo lungo: solo le righe che entrano.
                                o.truncate(mark);
                                let mut words = String::new();
                                for sp in &snip {
                                    words.push_str(&sp.text);
                                }
                                user(o, x, y, w, fsz - 1, TEXT2, false, &words);
                            }
                        }
                        None => {
                            label(o, x, y, 0, (fsz - 3) as u8, TEXT3, 1, "NOTA MANCANTE");
                            user(o, x, y + fsz + 4, w, fsz, TEXT2, false, path);
                        }
                    }
                }
                _ => {
                    label(o, x, y, 0, (fsz - 3) as u8, ACCENT, 1, "SITO");
                    user(o, x, y + fsz + 4, w, fsz, ACCENT, false, &nd.text);
                }
            }
            if edit != Some(i) {
                self.hits.push((s, Hit::BNode(i)));
            }
            if on && edit != Some(i) {
                // Pallino per collegare.
                let (hx, hy) = (s[0] + s[2], s[1] + s[3] / 2);
                circle(o, hx, hy, 8, ACCENT);
                circle(o, hx, hy, 3, WINDOW);
                self.hits.push(([hx - 12, hy - 12, 24, 24], Hit::BHandle(i)));
                // E quello del suo colore, nell'angolo.
                let (hx, hy) = (s[0] + s[2] - 14, s[1]);
                circle(o, hx, hy, 9, ACCENT);
                circle(o, hx, hy, 7, WINDOW);
                let c = colora(o, &nd.color).unwrap_or(SEP);
                circle(o, hx, hy, 5, c);
                self.hits.push(([hx - 12, hy - 12, 24, 24], Hit::BColore(i)));
            }
        }
        // Quanti punti ci sono nel vuoto fra le schede allineate.
        let b = self.board.as_ref().unwrap();
        for g in &b.guide {
            let p = if g.ritta { b.sx(g.dove) } else { b.sy(g.dove) };
            let Some((v0, v1)) = g.vuoto else { continue };
            let t = format!("{}", v1 - v0);
            let m = (v0 + v1) / 2;
            let (cx, cy) = if g.ritta { (p, b.sy(m)) } else { (b.sx(m), p) };
            let tw = self.tw(0, fs - 1, true, &t);
            let w = tw + fs;
            rect(o, [cx - w / 2, cy - fs * 3 / 4, w, fs * 3 / 2], (fs * 3 / 4) as u8, RED);
            label(o, cx - tw / 2, cy - (fs - 1) * 5 / 8, 0, (fs - 1) as u8, 34, 1, &t);
        }
        // Freccia che si sta tirando.
        if let Some(Drag::Link { node, at }) = drag {
            let s = self.board.as_ref().unwrap().screen(node);
            elbow(o, s, [at.0, at.1, 1, 1], "", fsz);
        }
        // Barra in alto: nome, aggiungi, zoom.
        rect(o, [r[0], r[1], r[2], bar], 0, WINDOW);
        rect(o, [r[0], r[1] + bar - 1, r[2], 1], 0, SEP);
        let name = self.cur.map(|c| self.notes[c].0.trim_end_matches(".canvas").replace('/', " › ")).unwrap_or_default();
        let ty = r[1] + (bar - fs * 5 / 4) / 2;
        let narrow = self.narrow();
        // Sul telefono il nome sta già nella riga del titolo.
        if !narrow {
            user(o, r[0] + 16, ty, (r[2] / 3).max(fs * 6), fs + 1, TEXT, true, &name);
        }
        let mut tx = r[0] + r[2] - 12;
        let b = self.board.as_ref().unwrap();
        let tools: [(Tool, &str); 4] = [(Tool::ZoomIn, "+"), (Tool::ZoomOut, "−"), (Tool::Note, "+ Nota"), (Tool::Card, "+ Scheda")];
        for (t, s) in tools {
            let tw = self.tw(0, fs, true, s) + 20;
            tx -= tw + 6;
            let on = t == Tool::Note && b.pick;
            rect(o, [tx, r[1] + (bar - fs * 2) / 2, tw, fs * 2], (fs - 2) as u8, if on { PICK } else { SIDEBAR });
            label(o, tx + 10, ty, 0, fs as u8, if matches!(t, Tool::Card | Tool::Note) { ACCENT } else { TEXT }, 1, s);
            self.hits.push(([tx, r[1], tw, bar], Hit::BTool(t)));
            if t == Tool::ZoomOut {
                tx -= fs * 3;
                label(o, tx, ty, fs * 3, (fs - 1) as u8, TEXT3, 2 | 4, &format!("{}%", b.z));
            }
        }
        // Elenco delle note da aggiungere.
        if b.pick {
            let rh = fs * 2 + 4;
            let notes: Vec<usize> = (0..self.notes.len()).filter(|&j| !self.notes[j].0.ends_with(".canvas")).take(10).collect();
            let (mw, h) = (fs * 18, notes.len() as i32 * rh + 12);
            let (mx, my) = (r[0] + r[2] - mw - 12, r[1] + bar + 6);
            rect(o, [mx - 1, my - 1, mw + 2, h + 2], 12, SEP);
            rect(o, [mx, my, mw, h], 11, WINDOW);
            for (k, &j) in notes.iter().enumerate() {
                let ry = my + 6 + k as i32 * rh;
                user(o, mx + 14, ry + (rh - fs * 5 / 4) / 2, mw - 28, fs, TEXT, false, &self.notes[j].0.replace('/', " › "));
                self.hits.push(([mx + 6, ry, mw - 12, rh], Hit::BPick(j)));
            }
        }
    }
}

/// Il colore di una scheda: `"1"`..`"6"` o `"#RRGGBB"`.
fn tint(c: &str) -> Option<u32> {
    match c.strip_prefix('#') {
        Some(h) => u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6),
        None => TINT.get(c.parse::<usize>().ok()?.checked_sub(1)?).copied(),
    }
}

/// Lo prepara per il disegno.
fn colora(o: &mut Vec<u8>, c: &str) -> Option<u8> {
    tinta(o, tint(c)?);
    Some(TINTA)
}

impl Appunti {
    /// Il colore della scheda scelta, e quelli che la lavagna usa già.
    pub fn colore(&self) -> (Option<u32>, Vec<u32>) {
        let Some(b) = &self.board else { return (None, Vec::new()) };
        let mut v = Vec::new();
        for c in b.c.nodes.iter().filter_map(|n| tint(&n.color)) {
            if !v.contains(&c) {
                v.push(c);
            }
        }
        (b.sel.and_then(|i| tint(&b.c.nodes.get(i)?.color)), v)
    }

    pub fn dai_colore(&mut self, c: Option<u32>) {
        let Some((b, i)) = self.board.as_mut().and_then(|b| b.sel.map(|i| (b, i))) else { return };
        // I sei che hanno un numero restano con quello: li capiscono anche le altre app.
        b.c.nodes[i].color = c.map_or(String::new(), |c| TINT.iter().position(|&t| t == c).map_or_else(|| format!("#{c:06X}"), |k| format!("{}", k + 1)));
        self.board_save();
    }

    /// Voce «Colore della scheda…»: c'è una scheda scelta che non si sta scrivendo.
    pub(crate) fn scheda(&self) -> Option<[i32; 4]> {
        let b = self.board.as_ref().filter(|b| b.edit.is_none())?;
        Some(b.screen(b.sel?))
    }
}

/// Freccia a gomito da `a` a `b` (rettangoli sullo schermo), con la punta tonda e l'etichetta.
fn elbow(o: &mut Vec<u8>, a: [i32; 4], b: [i32; 4], lab: &str, fs: i32) {
    let (acx, acy, bcx, bcy) = (a[0] + a[2] / 2, a[1] + a[3] / 2, b[0] + b[2] / 2, b[1] + b[3] / 2);
    let side = (bcx - acx).abs() * a[3].max(1) >= (bcy - acy).abs() * a[2].max(1);
    let hl = |o: &mut Vec<u8>, x0: i32, x1: i32, y: i32| rect(o, [x0.min(x1), y - 1, (x1 - x0).abs() + 2, 2], 0, TEXT3);
    let vl = |o: &mut Vec<u8>, y0: i32, y1: i32, x: i32| rect(o, [x - 1, y0.min(y1), 2, (y1 - y0).abs() + 2], 0, TEXT3);
    let (ex, ey, mx, my);
    if side {
        // Da destra a sinistra (o viceversa): orizzontale, giù, orizzontale.
        let (x0, x1) = if bcx >= acx { (a[0] + a[2], b[0]) } else { (a[0], b[0] + b[2]) };
        let m = (x0 + x1) / 2;
        hl(o, x0, m, acy);
        vl(o, acy, bcy, m);
        hl(o, m, x1, bcy);
        (ex, ey, mx, my) = (x1, bcy, m, (acy + bcy) / 2);
    } else {
        let (y0, y1) = if bcy >= acy { (a[1] + a[3], b[1]) } else { (a[1], b[1] + b[3]) };
        let m = (y0 + y1) / 2;
        vl(o, y0, m, acx);
        hl(o, acx, bcx, m);
        vl(o, m, y1, bcx);
        (ex, ey, mx, my) = (bcx, y1, (acx + bcx) / 2, m);
    }
    circle(o, ex, ey, 5, TEXT2);
    if !lab.is_empty() {
        let w = lab.chars().count() as i32 * fs * 55 / 100 + 16;
        rect(o, [mx - w / 2, my - fs * 3 / 4, w, fs * 3 / 2], (fs * 3 / 4) as u8, SIDEBAR);
        user(o, mx - w / 2 + 8, my - fs * 5 / 8, w - 8, fs - 2, TEXT2, false, lab);
    }
}
