//! Anteprima isolata, parte dei PDF (ring 3): il file è un dato non fidato e lo legge solo qui dentro, senza
//! permessi oltre a schermo e tasti. Le pagine le disegna `haiku_pdf` in una bitmap consegnata al sistema
//! (`Pixels`); testi, evidenziature e pannello sono comandi sopra di lei (docs/anteprima.md).
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
#[allow(dead_code)]
mod kit;
#[path = "../../pila.rs"]
mod pila;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_pdf::{Char, Doc, Error, Field, Heading, Kind, Link};
use kit::*;

const K_SYS: u32 = 0x8000_0000;
const SYS_FONT: u32 = 1 << 24;
const SYS_WHEEL: u32 = 1 << 25;
const SYS_CERCA: u32 = 1 << 28;
/// Stampa: il sistema chiede una fascia del foglio A4 (`dpi` << 20 | pagina << 8 | fascia).
const SYS_STAMPA: u32 = 1 << 29;
/// Righe di una fascia: le stesse di `desk/src/stampa.rs`.
const BANDA: i32 = 256;
const K_ENTER: u32 = 13;
const K_ESC: u32 = 27;
const M_IN: u32 = 30;
const M_OUT: u32 = 31;
const M_FIT: u32 = 32;
const M_PAGE: u32 = 33;
const M_THUMBS: u32 = 34;
const M_TOC: u32 = 35;
const M_COPY: u32 = 36;
const M_FIND: u32 = 37;
const M_MARK: u32 = 38;
const M_UNDO: u32 = 39;
const M_TEXT: u32 = 40;
const M_SIGN: u32 = 41;
const M_NEWSIGN: u32 = 42;
const M_TURN: u32 = 43;
const M_UP: u32 = 44;
const M_DOWN: u32 = 45;
const M_REMOVE: u32 = 46;
const M_MERGE: u32 = 47;
const M_DELETE: u32 = 48;
const M_SHRINK: u32 = 49;
const M_LOCK: u32 = 50;
const M_WORD: u32 = 51;
const K_DEL: u32 = K_UP + 8;
/// Altezza di una voce dei menu a tendina, e quante se ne vedono.
const ROW: i32 = 24;
const ROWS: usize = 8;
/// Il file più grande che si apre (e quello che un'unione può dare).
const LIMIT: usize = 16 << 20;
/// Il riquadro dove si disegna la firma, e quanto è grande quella posata (in punti del PDF).
const PAD: (i32, i32) = (360, 140);
const SIGN: (f32, f32) = (130.0, 50.0);
const K_F9: u32 = K_UP + 16 + 8;
const PIXELS: [u8; 12] = [18, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Larghezza del pannello laterale e spazio fra le pagine, in punti.
const SIDE: i32 = 140;
const GAP: i32 = 12;
const THUMB: i32 = 92;
/// Fin qui si tiene la pagina intera disegnata; oltre, solo il pezzo in vista.
const WHOLE: i64 = 2_500_000;

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
/// Manifest: schermo e tasti soltanto.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 16384], reply: [0; 16] };

/// Tratti a mano, coi punti in [0, 1] del riquadro.
type Strokes = Vec<Vec<(f32, f32)>>;

/// Quel che si sta scrivendo sulla pagina: un campo del modulo, o un testo nuovo.
struct Typing {
    page: usize,
    r: [f32; 4],
    field: Option<u32>,
    text: String,
}

/// Cosa fa il prossimo clic sulla pagina.
#[derive(Default, PartialEq)]
enum Tool {
    #[default]
    Read,
    Text,
    Sign,
    /// Il prossimo PDF aperto si aggiunge in coda a questo.
    Merge,
}

/// Come si annulla: tagliando quel che si è aggiunto in coda, o rimettendo il file di prima.
enum Undo {
    Cut(usize),
    Back(Vec<u8>),
}

/// Un pezzo di pagina già disegnato: pagina, scala, origine e misure in pixel.
struct Tile {
    page: usize,
    scale: f32,
    at: (i32, i32),
    size: (i32, i32),
    px: Vec<u32>,
}

#[derive(Default)]
struct App {
    /// Restano miniature da disegnare.
    more: bool,
    doc: Option<Doc>,
    /// Le pagine dette al sistema.
    told: usize,
    /// Il file, tenuto finché serve la password.
    data: Vec<u8>,
    name: String,
    /// Frase quando non c'è niente da mostrare.
    error: &'static str,
    ask: bool,
    /// La password che si sta chiedendo è quella nuova, per proteggere il file.
    locking: bool,
    wrong: bool,
    password: String,
    area: (i32, i32),
    /// Percento della larghezza della finestra (`fit` 0) o della pagina intera.
    zoom: i32,
    fit_page: bool,
    scroll: i32,
    pan: i32,
    /// 0 niente, 1 miniature, 2 sommario.
    side: u8,
    side_off: i32,
    toc: Vec<Heading>,
    scale: f32,
    /// Inizio di ogni pagina nel nastro, in punti dello schermo; l'ultimo è la fine.
    tops: Vec<i32>,
    widest: f32,
    tiles: Vec<Tile>,
    thumbs: BTreeMap<usize, Tile>,
    /// Lettere delle ultime pagine guardate, riquadri in punti.
    letters: Vec<(usize, String, Vec<Char>)>,
    /// Pagina, lettera dove si è cominciato e lettera dove si è arrivati.
    sel: Option<(usize, usize, usize)>,
    typing: bool,
    query: String,
    hits: Vec<(usize, u32, u32)>,
    hit: usize,
    /// Prossima pagina da cercare.
    next: usize,
    close: bool,
    /// Il file dato, e come annullare le modifiche.
    file: u16,
    undo: Vec<Undo>,
    /// La pagina scelta fra le miniature, finché non si scorre.
    chosen: Option<usize>,
    /// Frase sull'ultima cosa non riuscita.
    note: &'static str,
    edit: Option<Typing>,
    tool: Tool,
    /// I campi delle pagine guardate.
    fields: BTreeMap<usize, Vec<Field>>,
    /// Il riquadro della firma è aperto, con quel che ci si è disegnato.
    pad: Option<Strokes>,
    sign: Strokes,
    /// Quel che si è aggiunto e si è cliccato (Canc lo toglie).
    mark: Option<(usize, u32, [f32; 4])>,
    /// Menu a tendina aperto: pagina, campo, voce accesa.
    list: Option<(usize, Field, usize)>,
    /// Testo letto con l'OCR dalle pagine che non ne hanno (scansioni).
    scans: BTreeMap<usize, String>,
    /// Pagina che l'OCR sta leggendo, e se il testo va negli appunti.
    reading: Option<(usize, bool)>,
    /// La ricerca aspetta che questa pagina sia letta.
    want: Option<usize>,
}

/// I riquadri di una fila di lettere, uno per riga.
fn runs(c: &[Char]) -> Vec<[f32; 4]> {
    let mut v: Vec<[f32; 4]> = Vec::new();
    for c in c {
        match v.last_mut() {
            Some(r) if c.r[1] < r[3] && c.r[3] > r[1] && c.r[0] >= r[0] && c.r[0] - r[2] < (r[3] - r[1]) * 2.0 => r[2] = r[2].max(c.r[2]),
            _ => v.push(c.r),
        }
    }
    v
}

impl App {
    fn pages(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.pages())
    }

    fn side_w(&self) -> i32 {
        if self.side != 0 && self.area.0 > 420 { SIDE } else { 0 }
    }

    /// Scala e posizioni delle pagine dopo un cambio di area o di zoom: la pagina in vista resta lì.
    fn layout(&mut self) {
        let Some(d) = &self.doc else { return };
        let (at, part) = (self.current(), self.scroll - self.tops.get(self.current()).copied().unwrap_or(0));
        let old = self.scale;
        let (w, h) = d.size(at);
        let room = (self.area.0 - self.side_w() - 2 * GAP).max(40) as f32;
        let mut s = room / self.widest;
        if self.fit_page {
            s = (room / w).min((self.area.1 - 2 * GAP).max(40) as f32 / h);
        }
        self.scale = (s * self.zoom as f32 / 100.0).clamp(0.05, 12.0);
        self.tops.clear();
        let mut y = 0;
        for p in 0..d.pages() {
            self.tops.push(y);
            y += (d.size(p).1 * self.scale) as i32 + GAP;
        }
        self.tops.push(y);
        if old > 0.0 {
            self.scroll = self.tops[at] + (part as f32 * self.scale / old) as i32;
        }
        self.clamp();
    }

    fn clamp(&mut self) {
        let end = self.tops.last().copied().unwrap_or(0) + GAP - self.area.1;
        self.scroll = self.scroll.min(end).max(0);
        let over = ((self.widest * self.scale) as i32 - (self.area.0 - self.side_w() - 2 * GAP)).max(0) / 2;
        self.pan = self.pan.clamp(-over, over);
    }

    /// La pagina a un terzo dell'altezza.
    fn current(&self) -> usize {
        self.tops.partition_point(|&t| t <= self.scroll + self.area.1 / 3).saturating_sub(1).min(self.pages().saturating_sub(1))
    }

    /// Dove sta la pagina `p` nella finestra: angolo in alto a sinistra e misure, in punti.
    fn place(&self, p: usize) -> (i32, i32, i32, i32) {
        let (w, h) = self.doc.as_ref().map_or((1.0, 1.0), |d| d.size(p));
        let (w, h) = ((w * self.scale) as i32, (h * self.scale) as i32);
        let x0 = self.side_w();
        (x0 + (self.area.0 - x0 - w) / 2 + self.pan, GAP + self.tops[p] - self.scroll, w.max(1), h.max(1))
    }

    fn visible(&self) -> core::ops::Range<usize> {
        let first = self.tops.partition_point(|&t| t <= self.scroll - GAP).saturating_sub(1);
        let last = self.tops.partition_point(|&t| t < self.scroll + self.area.1);
        first..last.min(self.pages())
    }

    fn go(&mut self, p: usize) {
        if let Some(&t) = self.tops.get(p.min(self.pages().saturating_sub(1))) {
            self.scroll = t;
            self.clamp();
        }
    }

    fn set_zoom(&mut self, z: i32, fit_page: bool) {
        (self.zoom, self.fit_page) = (z.clamp(25, 800), fit_page);
        self.layout();
    }

    /// Le lettere della pagina `p`, tenute per le ultime quattro chieste.
    fn letters(&mut self, p: usize) -> usize {
        if let Some(i) = self.letters.iter().position(|l| l.0 == p) {
            return i;
        }
        if self.letters.len() >= 4 {
            self.letters.remove(0);
        }
        let (t, c) = self.doc.as_ref().map(|d| d.letters(p)).unwrap_or_default();
        self.letters.push((p, t, c));
        self.letters.len() - 1
    }

    /// La pagina sotto (x, y) e la lettera più vicina al punto.
    fn pick(&mut self, x: i32, y: i32) -> Option<(usize, usize, bool)> {
        let p = self.visible().find(|&p| {
            let r = self.place(p);
            y >= r.1 && y < r.1 + r.3
        })?;
        let r = self.place(p);
        let (px, py) = ((x - r.0) as f32 / self.scale, (y - r.1) as f32 / self.scale);
        let i = self.letters(p);
        let far = |c: &Char| {
            let dx = (c.r[0] - px).max(px - c.r[2]).max(0.0);
            let dy = (c.r[1] - py).max(py - c.r[3]).max(0.0);
            dx + dy * 4.0
        };
        let best = self.letters[i].2.iter().enumerate().map(|(k, c)| (k, far(c))).min_by(|a, b| a.1.total_cmp(&b.1))?;
        // Preso anche chi sfiora: fra le righe e al bordo di una lettera.
        Some((p, best.0, best.1 < 6.0))
    }

    fn copy(&mut self, out: &mut Out) {
        let (p, a, b) = match self.sel {
            Some((p, a, b)) => (p, a.min(b), a.max(b) + 1),
            None => (self.current(), 0, usize::MAX),
        };
        let i = self.letters(p);
        let (_, t, c) = &self.letters[i];
        let mut s = haiku_pdf::testo(t, &c[a.min(c.len())..b.min(c.len())]);
        if c.is_empty() {
            // Una scansione: si legge con l'OCR, poi il sistema lo mette negli appunti.
            match self.scans.get(&p) {
                Some(t) if !t.is_empty() => s.clone_from(t),
                _ => {
                    self.scans.remove(&p);
                    return self.read_page(out, p, true);
                }
            }
        }
        let mut at = 0;
        // A pezzi: la richiesta porta pochi KB.
        for k in 0..s.len().div_ceil(4000).min(64) {
            let mut end = (at + 4000).min(s.len());
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(23, 0, b"", k as u32, &s.as_bytes()[at..end], &mut out.reply);
            d.file_wait(&mut out.reply);
            at = end;
        }
    }

    /// Evidenzia la scelta, scrivendola in coda al file.
    fn highlight(&mut self, out: &mut Out) {
        let Some((p, a, b)) = self.sel else { return };
        let i = self.letters(p);
        let c = &self.letters[i].2;
        let rects = runs(&c[a.min(b).min(c.len())..(a.max(b) + 1).min(c.len())]);
        let Some(tail) = self.doc.as_ref().map(|d| d.highlight(p, &rects)) else { return };
        if self.apply(out, tail) {
            self.sel = None;
        }
    }

    /// Scrive in coda la modifica `tail` e riapre.
    fn apply(&mut self, out: &mut Out, tail: Option<Vec<u8>>) -> bool {
        let Some(d) = self.doc.as_ref() else { return false };
        let old = d.data().len();
        let Some(tail) = tail else {
            self.note = "Questo PDF protetto non si può modificare.";
            return false;
        };
        let mut data = Vec::new();
        if data.try_reserve_exact(old + tail.len()).is_err() {
            return false;
        }
        data.extend_from_slice(d.data());
        data.extend_from_slice(&tail);
        let done = self.write(out, old, &tail);
        if done {
            self.undo.push(Undo::Cut(old));
            self.reload(data);
        }
        done
    }

    /// Le pagine nell'ordine `order` (documento, pagina, gradi): un file nuovo al posto di quello di prima,
    /// che si tiene per annullare.
    fn arrange(&mut self, out: &mut Out, other: Option<&Doc>, order: &[(usize, usize, i64)]) {
        let Some(d) = self.doc.as_ref() else { return };
        let docs: Vec<&Doc> = [Some(d), other].into_iter().flatten().collect();
        let Some(data) = haiku_pdf::compose(&docs, order) else {
            self.note = "Questo PDF protetto non si può modificare.";
            return;
        };
        let old = d.data().to_vec();
        if self.write(out, 0, &data) {
            // Un file intero per volta: i tagli di prima non valgono più.
            self.undo.clear();
            self.undo.push(Undo::Back(old));
            self.reload(data);
            self.layout_new();
        }
    }

    /// Il testo di tutte le pagine in un file Word in Documenti (senza impaginazione né figure).
    fn word(&mut self, out: &mut Out) {
        let mut s = String::new();
        for p in 0..self.pages() {
            let Some((t, c)) = self.doc.as_ref().map(|d| d.letters(p)) else { return };
            s.push_str(&haiku_pdf::testo(&t, &c));
            s.push('\n');
            if s.len() > 500 << 10 {
                break;
            }
        }
        if s.trim().is_empty() {
            self.note = "Qui non c'è testo: è una scansione?";
            return;
        }
        let (mut at, mut k) = (0, 0);
        let mut ok = true;
        while ok && at < s.len() {
            let mut end = (at + 4000).min(s.len());
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(28, self.file, b"", k, &s.as_bytes()[at..end], &mut out.reply);
            ok = d.file_wait(&mut out.reply).is_some();
            (at, k) = (end, k + 1);
        }
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(28, self.file, b"", u32::MAX, &[], &mut out.reply);
        self.note = if ok && d.file_wait(&mut out.reply).is_some() { "Salvato in Documenti come file Word." } else { "Non riesco a esportarlo." };
    }

    /// Cifra il file con la password scritta; Annulla rimette quello di prima.
    fn lock(&mut self, out: &mut Out) {
        if self.password.is_empty() {
            return;
        }
        (self.ask, self.locking) = (false, false);
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(27, self.file, b"", 0, &[], &mut out.reply);
        let seed = d.file_wait(&mut out.reply).and_then(|n| <[u8; 32]>::try_from(out.cmds.get(..n)?).ok());
        let Some((data, old)) = seed.zip(self.doc.as_ref()).and_then(|(s, d)| Some((d.protect(&self.password, s)?, d.data().to_vec()))) else {
            self.password.clear();
            self.note = "Non riesco a proteggere il file.";
            return;
        };
        if self.write(out, 0, &data) {
            self.undo.clear();
            self.undo.push(Undo::Back(old));
            self.reload(data);
            self.layout_new();
            self.note = "Protetto con password. Ctrl Z torna a prima.";
        }
    }

    /// Ricomprime le foto dentro il PDF: il file si riscrive, Annulla rimette quello di prima.
    fn shrink(&mut self, out: &mut Out) {
        let Some(d) = self.doc.as_ref() else { return };
        let Some(data) = d.shrink() else {
            self.note = "Questo PDF non si può alleggerire.";
            return;
        };
        let old = d.data().to_vec();
        if self.write(out, 0, &data) {
            self.undo.clear();
            self.undo.push(Undo::Back(old));
            self.reload(data);
            self.layout_new();
            self.note = "PDF alleggerito. Ctrl Z torna a prima.";
        }
    }

    /// Cambia la pagina scelta (o quella in vista): la gira, la sposta o la toglie.
    fn page_change(&mut self, out: &mut Out, what: u32) {
        let at = self.chosen.unwrap_or_else(|| self.current());
        let mut order: Vec<(usize, usize, i64)> = (0..self.pages()).map(|p| (0, p, 0)).collect();
        let to = match what {
            M_TURN => {
                order[at].2 = 90;
                at
            }
            M_UP if at > 0 => {
                order.swap(at, at - 1);
                at - 1
            }
            M_DOWN if at + 1 < order.len() => {
                order.swap(at, at + 1);
                at + 1
            }
            M_REMOVE if order.len() > 1 => {
                order.remove(at);
                at.min(order.len() - 1)
            }
            M_REMOVE => {
                self.note = "Resta almeno una pagina.";
                return;
            }
            _ => return,
        };
        self.arrange(out, None, &order);
        self.go(to);
        self.chosen = Some(to);
    }

    /// Aggiunge in coda le pagine del PDF `h`.
    fn merge(&mut self, out: &mut Out, h: u16) {
        self.tool = Tool::Read;
        let other = read_file(out, h).and_then(|b| {
            let fits = self.doc.as_ref().is_some_and(|d| d.data().len() + b.len() <= LIMIT);
            if !fits {
                return Err("I due PDF insieme sono troppo grandi.");
            }
            Doc::open(b, "").map_err(|_| "Il PDF da aggiungere non si legge o ha la password.")
        });
        match other {
            Ok(b) => {
                let first = self.pages();
                let order: Vec<_> = (0..first).map(|p| (0, p, 0)).chain((0..b.pages()).map(|p| (1, p, 0))).collect();
                self.arrange(out, Some(&b), &order);
                self.go(first);
            }
            Err(e) => self.note = e,
        }
    }

    /// Dopo un cambio di pagine: misure, sommario e scelte si rifanno.
    fn layout_new(&mut self) {
        let Some(d) = &self.doc else { return };
        self.widest = (0..d.pages()).map(|p| d.size(p).0).fold(1.0, f32::max);
        self.toc = d.outline();
        (self.sel, self.chosen, self.scale) = (None, None, 0.0);
        self.letters.clear();
        self.query.clear();
        self.find();
        let at = self.scroll;
        self.layout();
        self.scroll = at;
        self.clamp();
    }

    /// Finito di scrivere sulla pagina.
    fn commit(&mut self, out: &mut Out) {
        let Some(e) = self.edit.take() else { return };
        let Some(d) = self.doc.as_ref() else { return };
        let tail = match e.field {
            Some(id) if d.fields(e.page).iter().any(|f| f.id == id && f.value != e.text) => d.set_field(e.page, id, &e.text),
            None if !e.text.trim().is_empty() => d.add_text(e.page, (e.r[0], e.r[1]), &e.text, 12.0),
            _ => return,
        };
        self.apply(out, tail);
    }

    /// Dove si apre il menu a tendina: angolo, larghezza e prima voce mostrata.
    fn list_at(&self) -> Option<(i32, i32, i32, usize)> {
        let (p, f, hot) = self.list.as_ref()?;
        let (x, y, ..) = self.place(*p);
        let at = |v: f32| (v * self.scale) as i32;
        let h = ROWS.min(f.options.len()) as i32 * ROW;
        let below = y + at(f.r[3]);
        let top = if below + h > self.area.1 { (y + at(f.r[1]) - h).max(0) } else { below };
        Some((x + at(f.r[0]), top, at(f.r[2] - f.r[0]).max(160), hot.saturating_sub(ROWS - 1)))
    }

    /// Sceglie la voce `i` del menu aperto.
    fn choose(&mut self, out: &mut Out, i: usize) {
        let Some((p, f, _)) = self.list.take() else { return };
        let tail = f.options.get(i).filter(|o| o.0 != f.value).and_then(|o| self.doc.as_ref()?.set_field(p, f.id, &o.0));
        if tail.is_some() {
            self.apply(out, tail);
        }
    }

    fn delete(&mut self, out: &mut Out) {
        let Some((p, id, _)) = self.mark.take() else { return };
        self.sel = None;
        // Il file si riscrive intero; Annulla rimette quello di prima.
        let Some((new, old)) = self.doc.as_ref().and_then(|d| Some((d.remove(p, id)?, d.data().to_vec()))) else { return };
        if self.write(out, 0, &new) {
            self.undo.push(Undo::Back(old));
            self.reload(new);
        }
    }

    fn fields(&mut self, p: usize) -> &[Field] {
        let d = &self.doc;
        self.fields.entry(p).or_insert_with(|| d.as_ref().map(|d| d.fields(p)).unwrap_or_default())
    }

    /// Il campo dopo quello scritto, nella stessa pagina (Tab).
    fn next_field(&mut self, out: &mut Out) {
        let Some((page, Some(id))) = self.edit.as_ref().map(|e| (e.page, e.field)) else { return };
        self.commit(out);
        let f: Vec<Field> = self.fields(page).iter().filter(|f| f.kind == Kind::Text).cloned().collect();
        let at = f.iter().position(|f| f.id == id).map_or(0, |i| (i + 1) % f.len());
        self.edit = f.get(at).map(|f| Typing { page, r: f.r, field: Some(f.id), text: f.value.clone() });
    }

    /// La firma tenuta nella cartella dell'app: per ogni tratto quanti punti (u16) e i punti (u8, u8).
    fn load_sign(&mut self, out: &mut Out) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(1, 0, b"firma", 0, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { return };
        let mut b = &d.b[..n];
        while b.len() >= 2 {
            let k = u16::from_le_bytes([b[0], b[1]]) as usize;
            let Some(points) = b.get(2..2 + k * 2) else { break };
            self.sign.push(points.chunks(2).map(|p| (p[0] as f32 / 255.0, p[1] as f32 / 255.0)).collect());
            b = &b[2 + k * 2..];
        }
    }

    fn keep_sign(&mut self, out: &mut Out) {
        let Some(pad) = self.pad.take() else { return };
        if pad.is_empty() {
            return;
        }
        self.sign = pad;
        let mut bytes = Vec::new();
        for s in &self.sign {
            // Quanto sta in una richiesta.
            let k = s.len().min((3900usize.saturating_sub(bytes.len() + 2)) / 2);
            bytes.extend_from_slice(&(k as u16).to_le_bytes());
            bytes.extend(s[..k].iter().flat_map(|p| [(p.0 * 255.0) as u8, (p.1 * 255.0) as u8]));
        }
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(2, 0, b"firma", 0, &bytes, &mut out.reply);
        d.file_wait(&mut out.reply);
        self.tool = Tool::Sign;
    }

    /// Dove sta il riquadro della firma nella finestra.
    fn pad_at(&self) -> (i32, i32) {
        ((self.area.0 - PAD.0) / 2, (self.area.1 - PAD.1) / 2)
    }

    fn start(&mut self, tool: Tool) {
        self.sel = None;
        self.tool = if self.tool == tool { Tool::Read } else { tool };
        if self.tool == Tool::Sign && self.sign.is_empty() {
            (self.tool, self.pad) = (Tool::Read, Some(Vec::new()));
        }
    }

    /// Tasti mentre si scrive sulla pagina; falso se non lo riguardano.
    fn type_key(&mut self, out: &mut Out, c: u32) -> bool {
        let Some(e) = &mut self.edit else { return false };
        match c {
            K_ENTER => self.commit(out),
            K_ESC => self.edit = None,
            8 => {
                e.text.pop();
            }
            9 => self.next_field(out),
            32..=0x10_FFFF if e.text.len() < 500 => e.text.extend(char::from_u32(c)),
            _ => return false,
        }
        true
    }

    fn undo(&mut self, out: &mut Out) {
        match self.undo.pop() {
            Some(Undo::Cut(len)) => {
                let Some(data) = self.doc.as_ref().map(|d| d.data()[..len].to_vec()) else { return };
                if self.write(out, len, &[]) {
                    self.reload(data);
                }
            }
            Some(Undo::Back(data)) => {
                if self.write(out, 0, &data) {
                    self.reload(data);
                    self.layout_new();
                }
            }
            None => {}
        }
    }

    /// Scrive `tail` nel file da `from` in poi (il resto si taglia), in un colpo solo dalla memoria (op 18).
    fn write(&mut self, out: &mut Out, from: usize, tail: &[u8]) -> bool {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(18, self.file, b"", from as u32, &region(tail.as_ptr(), tail.len()), &mut out.reply);
        let done = d.file_wait(&mut out.reply).is_some();
        if !done {
            self.note = "Il file non si può scrivere.";
        }
        done
    }

    /// Il file è cambiato: si riapre, lasciando vista e zoom dove sono.
    fn reload(&mut self, data: Vec<u8>) {
        self.doc = None;
        self.doc = Doc::open(data, &self.password).ok();
        self.tiles.clear();
        self.thumbs.clear();
        self.fields.clear();
        self.scans.clear();
        (self.reading, self.want) = (None, None);
        (self.mark, self.list) = (None, None);
        self.note = "";
    }

    /// Nuova parola da cercare: le pagine si guardano una per giro, senza fermare la finestra.
    fn find(&mut self) {
        self.hits.clear();
        (self.hit, self.next) = (0, 0);
    }

    /// Cerca in una pagina ancora da guardare; vero se ha lavorato. Spazi e maiuscole non contano.
    fn scan(&mut self) -> bool {
        if self.query.is_empty() || self.next >= self.pages() || self.hits.len() >= 2000 || self.reading.is_some() {
            return false;
        }
        let p = self.next;
        let want: String = self.query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
        let Some((t, c)) = self.doc.as_ref().map(|d| d.letters(p)) else { return false };
        if c.is_empty() && !self.scans.contains_key(&p) {
            self.want = Some(p);
            return false;
        }
        self.next += 1;
        let first = self.hits.is_empty();
        if c.is_empty() {
            // Letta con l'OCR: si sa in che pagina, non dove.
            let s: String = self.scans[&p].chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
            if !want.is_empty() {
                self.hits.extend(s.match_indices(want.as_str()).map(|_| (p, u32::MAX, u32::MAX)));
            }
        } else {
            let (mut s, mut idx) = (String::new(), Vec::new());
            for (k, ch) in c.iter().enumerate() {
                for l in t.get(ch.at as usize..ch.at as usize + ch.len as usize).unwrap_or("").chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase) {
                    s.push(l);
                    idx.resize(s.len(), k as u32);
                }
            }
            if !want.is_empty() {
                for (at, m) in s.match_indices(want.as_str()) {
                    self.hits.push((p, idx[at], idx[at + m.len() - 1]));
                }
            }
        }
        if first && !self.hits.is_empty() {
            self.show_hit();
        }
        true
    }

    /// Disegna la pagina `p` e la dà all'OCR del sistema (op 26); `copy` = il testo va negli appunti.
    fn read_page(&mut self, out: &mut Out, p: usize, copy: bool) {
        let Some(d) = self.doc.as_ref() else { return };
        let (w, h) = d.size(p);
        // Circa 150 punti per pollice, senza far scoppiare la memoria con fogli enormi.
        let k = (2.0f32).min(1700.0 / w.max(h));
        let (w, h) = ((w * k) as i32, (h * k) as i32);
        let page = d.render(p, k, 0, 0, w.max(1), h.max(1));
        let mut q = Cmds { b: &mut out.cmds, n: 0 };
        q.req16(26, self.file, &(w.max(1) as u16).to_le_bytes(), copy as u32, &region(page.px.as_ptr().cast(), page.px.len() * 4), &mut out.reply);
        let got = q.file_wait(&mut out.reply);
        if got.is_some_and(|n| n > 0) && out.cmds[0] == 0 {
            self.reading = Some((p, copy));
            self.note = "Leggo il testo della scansione...";
        } else {
            self.scans.insert(p, String::new());
            self.note = "Non riesco a leggere il testo della scansione.";
        }
    }

    /// Un passo dell'OCR: a pagina finita il testo si tiene. Vero se c'è da ridisegnare.
    fn poll(&mut self, out: &mut Out) -> bool {
        let Some((p, copy)) = self.reading else { return false };
        let mut ask = |off: u32| {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(29, self.file, b"", off, &[], &mut out.reply);
            d.file_wait(&mut out.reply).map(|n| out.cmds[..n].to_vec()).unwrap_or_default()
        };
        let first = ask(1);
        if first.first() == Some(&0) {
            return false;
        }
        let mut text = Vec::new();
        if first.first() == Some(&1) {
            for k in 2..32 {
                let part = ask(k);
                text.extend_from_slice(part.get(1..).unwrap_or_default());
                if part.len() <= 4000 {
                    break;
                }
            }
        }
        self.reading = None;
        self.note = match (first.first(), copy, text.is_empty()) {
            (Some(1), true, false) => "Testo copiato.",
            (Some(1), true, true) => "In questa pagina non trovo testo.",
            (Some(1), ..) => "",
            _ => "Non riesco a leggere il testo della scansione.",
        };
        self.scans.insert(p, String::from_utf8_lossy(&text).into_owned());
        true
    }

    fn show_hit(&mut self) {
        let Some(&(p, a, _)) = self.hits.get(self.hit) else { return };
        let i = self.letters(p);
        let y = self.letters[i].2.get(a as usize).map_or(0.0, |c| c.r[1]);
        let at = self.tops.get(p).copied().unwrap_or(0) + (y * self.scale) as i32;
        if at < self.scroll || at > self.scroll + self.area.1 - 60 {
            self.scroll = at - self.area.1 / 3;
            self.clamp();
        }
    }

    fn step_hit(&mut self, d: i32) {
        if !self.hits.is_empty() {
            self.hit = (self.hit as i32 + d).rem_euclid(self.hits.len() as i32) as usize;
            self.show_hit();
        }
    }

    fn open(&mut self) {
        match Doc::open(self.data.clone(), &self.password) {
            Ok(d) => {
                self.data = Vec::new();
                self.widest = (0..d.pages()).map(|p| d.size(p).0).fold(1.0, f32::max);
                self.toc = d.outline();
                self.doc = Some(d);
                (self.ask, self.scale, self.zoom) = (false, 0.0, 100);
                self.side = (self.pages() > 1) as u8;
                self.layout();
            }
            Err(Error::Password) => {
                self.wrong = !self.password.is_empty();
                (self.ask, self.password) = (true, String::new());
            }
            Err(Error::NotPdf) => (self.data, self.error) = (Vec::new(), "Il file non è un PDF leggibile."),
        }
    }

    /// La fascia `n` della pagina `p` sul foglio A4 a `dpi`: la pagina intera, centrata; se è larga si gira.
    fn band(&mut self, out: &mut Out, p: usize, n: i32, dpi: i32) {
        let Some(doc) = &self.doc else { return };
        // Le misure di `haiku_print::raster::Page::a4`.
        let (w, h) = (8268 * dpi / 1000, 11693 * dpi / 1000);
        let y0 = n * BANDA;
        let rows = BANDA.min(h - y0).max(0);
        let (pw, ph) = doc.size(p);
        let turn = pw > ph;
        let (sw, sh) = if turn { (ph, pw) } else { (pw, ph) };
        let z = (w as f32 / sw).min(h as f32 / sh);
        let (fw, fh) = ((sw * z) as i32, (sh * z) as i32);
        let (ox, oy) = ((w - fw) / 2, (h - fh) / 2);
        let mut px = alloc::vec![0x00FF_FFFFu32; (w * rows) as usize];
        // Il pezzo di pagina (già girata) che cade nella fascia.
        let (top, bottom) = ((y0 - oy).max(0), (y0 + rows - oy).min(fh));
        if top < bottom {
            // Girata: la colonna x del foglio è la riga fw-1-x della pagina.
            let t = if turn { doc.render(p, z, top, 0, bottom - top, fw).px } else { doc.render(p, z, 0, top, fw, bottom - top).px };
            for y in 0..bottom - top {
                let at = ((top + oy - y0 + y) * w + ox) as usize;
                for x in 0..fw {
                    px[at + x as usize] = t[if turn { ((fw - 1 - x) * (bottom - top) + y) as usize } else { (y * fw + x) as usize }];
                }
            }
        }
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(18, 0, b"", 0, &region(px.as_ptr() as *const u8, px.len() * 4), &mut out.reply);
        d.file_wait(&mut out.reply);
    }

    fn key(&mut self, out: &mut Out, k: u32) {
        if k & K_SYS != 0 {
            if k & SYS_STAMPA != 0 {
                return self.band(out, (k >> 8 & 0xFFF) as usize, (k & 0xFF) as i32, (k >> 20 & 0x1FF) as i32);
            }
            if k & SYS_WHEEL != 0 && k & (SYS_FONT | SYS_CERCA) == 0 {
                let (x, d) = (((k >> 12) & 0xFFF) as i32, k as u8 as i8 as i32);
                if x < self.side_w() {
                    self.side_off = (self.side_off - d * 48).max(0);
                } else {
                    self.scroll -= d * 48;
                    self.chosen = None;
                    self.clamp();
                }
            } else if k & SYS_CERCA != 0 && k & SYS_WHEEL == 0 {
                self.typing = k & 1 != 0;
            } else if k & 0x7F00_0000 == 0 {
                self.area = (((k >> 12) & 0xFFF) as i32, (k & 0xFFF) as i32);
                self.layout();
            }
            return;
        }
        if k & 0xF800_0000 == K_OPEN {
            let h = (k & 0xFFFF) as u16;
            return if self.tool == Tool::Merge && self.doc.is_some() && h != self.file { self.merge(out, h) } else { load(self, out, h) };
        }
        let ctrl = k & K_CTRL != 0;
        let shift = k & K_SHIFT != 0;
        let c = if k & K_MENU != 0 { k } else { k & !(K_CTRL | K_SHIFT) };
        if self.ask {
            match c {
                K_ENTER if self.locking => self.lock(out),
                K_ENTER => self.open(),
                K_ESC if self.locking => {
                    (self.ask, self.locking) = (false, false);
                    self.password.clear();
                }
                K_ESC => self.close = true,
                8 => {
                    self.password.pop();
                }
                32..=0x10_FFFF if !ctrl && self.password.len() < 127 => self.password.extend(char::from_u32(c)),
                _ => {}
            }
            return;
        }
        if self.pad.is_some() {
            match c {
                K_ENTER => self.keep_sign(out),
                K_ESC => self.pad = None,
                8 => self.pad = Some(Vec::new()),
                _ => {}
            }
            return;
        }
        if let Some((_, f, hot)) = &mut self.list {
            match c {
                K_UP => *hot = hot.saturating_sub(1),
                K_DOWN => *hot = (*hot + 1).min(f.options.len().saturating_sub(1)),
                K_ENTER => {
                    let i = *hot;
                    self.choose(out, i);
                }
                _ => self.list = None,
            }
            return;
        }
        if !ctrl && k & K_MENU == 0 && self.type_key(out, c) {
            return;
        }
        if self.typing && !ctrl && k & K_MENU == 0 {
            match c {
                K_ENTER => return self.step_hit(if shift { -1 } else { 1 }),
                K_ESC => {
                    self.typing = false;
                    self.query.clear();
                    return self.find();
                }
                8 => {
                    self.query.pop();
                    return self.find();
                }
                32..=0x10_FFFF => {
                    self.query.extend(char::from_u32(c));
                    return self.find();
                }
                _ => {}
            }
        }
        let page = self.area.1 - 40;
        let at = self.current();
        match c {
            K_UP if ctrl => self.page_change(out, M_UP),
            K_DOWN if ctrl => self.page_change(out, M_DOWN),
            114 if ctrl => self.page_change(out, M_TURN),
            100 if ctrl => self.page_change(out, M_REMOVE),
            _ if c >= K_MENU | M_TURN && c <= K_MENU | M_REMOVE => self.page_change(out, c & !K_MENU),
            117 if ctrl => self.start(Tool::Merge),
            _ if c == K_MENU | M_MERGE => self.start(Tool::Merge),
            _ if c == K_MENU | M_SHRINK => self.shrink(out),
            _ if c == K_MENU | M_WORD => self.word(out),
            _ if c == K_MENU | M_LOCK => {
                if self.doc.as_ref().is_some_and(|d| d.writable()) {
                    (self.ask, self.locking, self.wrong) = (true, true, false);
                } else {
                    self.note = "Questo PDF ha già una protezione.";
                }
            }
            43 | 61 if ctrl => self.set_zoom(self.zoom * 5 / 4, self.fit_page),
            45 if ctrl => self.set_zoom(self.zoom * 4 / 5, self.fit_page),
            48 if ctrl => self.set_zoom(100, false),
            102 if ctrl => self.typing = true,
            104 if ctrl => self.highlight(out),
            122 if ctrl => self.undo(out),
            _ if c == K_MENU | M_MARK => self.highlight(out),
            _ if c == K_MENU | M_UNDO => self.undo(out),
            116 if ctrl => self.start(Tool::Text),
            109 if ctrl => self.start(Tool::Sign),
            _ if c == K_MENU | M_TEXT => self.start(Tool::Text),
            _ if c == K_MENU | M_SIGN => self.start(Tool::Sign),
            _ if c == K_MENU | M_NEWSIGN => (self.pad, self.tool) = (Some(Vec::new()), Tool::Read),
            K_ESC if self.tool != Tool::Read => self.tool = Tool::Read,
            K_DEL | 8 if self.mark.is_some() => self.delete(out),
            _ if c == K_MENU | M_DELETE => self.delete(out),
            K_ESC if self.mark.is_some() => self.mark = None,
            99 if ctrl => self.copy(out),
            97 if ctrl => {
                let i = self.letters(at);
                self.sel = self.letters[i].2.len().checked_sub(1).map(|n| (at, 0, n));
            }
            K_F9 => self.panel(if self.side == 0 { 1 } else { 0 }),
            K_ESC if self.sel.is_some() || !self.query.is_empty() => {
                self.sel = None;
                self.query.clear();
                self.find();
            }
            K_ESC => self.close = true,
            K_UP | K_DOWN | K_PGUP | K_PGDN | 32 | K_HOME | K_END | K_LEFT | K_RIGHT if {
                self.chosen = None;
                false
            } => {}
            K_UP => self.scroll -= 48,
            K_DOWN => self.scroll += 48,
            K_PGUP => self.scroll -= page,
            K_PGDN => self.scroll += page,
            32 => self.scroll += if shift { -page } else { page },
            K_LEFT | K_RIGHT if (self.widest * self.scale) as i32 > self.area.0 - self.side_w() => self.pan += if c == K_LEFT { 48 } else { -48 },
            K_LEFT => return self.go(at.saturating_sub(1)),
            K_RIGHT => return self.go(at + 1),
            K_HOME => self.scroll = 0,
            K_END => self.scroll = i32::MAX / 2,
            _ if c == K_MENU | M_IN => self.set_zoom(self.zoom * 5 / 4, self.fit_page),
            _ if c == K_MENU | M_OUT => self.set_zoom(self.zoom * 4 / 5, self.fit_page),
            _ if c == K_MENU | M_FIT => self.set_zoom(100, false),
            _ if c == K_MENU | M_PAGE => self.set_zoom(100, true),
            _ if c == K_MENU | M_THUMBS => self.panel(if self.side == 1 { 0 } else { 1 }),
            _ if c == K_MENU | M_TOC => self.panel(if self.side == 2 { 0 } else { 2 }),
            _ if c == K_MENU | M_COPY => self.copy(out),
            _ if c == K_MENU | M_FIND => self.typing = true,
            _ => {}
        }
        self.clamp();
    }

    fn panel(&mut self, side: u8) {
        (self.side, self.side_off) = (side, 0);
        self.layout();
    }

    fn click(&mut self, out: &mut Out, x: i32, y: i32, extend: bool) {
        self.note = "";
        if self.ask || self.doc.is_none() {
            return;
        }
        if self.pad.is_some() {
            // Il dito giù comincia un tratto, trascinando (clic con Maiusc) si allunga.
            let (px, py) = self.pad_at();
            let at = (((x - px) as f32 / PAD.0 as f32).clamp(0.0, 1.0), ((y - py) as f32 / PAD.1 as f32).clamp(0.0, 1.0));
            let inside = x >= px && x < px + PAD.0 && y >= py && y < py + PAD.1;
            if let Some(pad) = &mut self.pad {
                match pad.last_mut() {
                    Some(s) if extend => s.push(at),
                    _ if inside => pad.push(alloc::vec![at]),
                    _ => self.keep_sign(out),
                }
            }
            return;
        }
        if let Some((lx, ly, w, first)) = self.list_at() {
            if !extend {
                let inside = x >= lx && x < lx + w && y >= ly && y < ly + ROWS as i32 * ROW;
                match inside {
                    true => self.choose(out, first + ((y - ly) / ROW) as usize),
                    false => self.list = None,
                }
            }
            return;
        }
        if !extend {
            self.mark = None;
        }
        if x < self.side_w() {
            if extend {
            } else if self.side == 2 {
                if let Some(p) = self.toc.get(((y + self.side_off - 8).max(0) / 30) as usize).map(|h| h.page) {
                    self.go(p);
                }
            } else {
                let mut top = 8 - self.side_off;
                for p in 0..self.pages() {
                    top += self.thumb_h(p) + 24;
                    if y < top {
                        self.chosen = Some(p);
                        return self.go(p);
                    }
                }
            }
            return;
        }
        if !extend {
            self.commit(out);
            if self.page_click(out, x, y) {
                return;
            }
        }
        let Some((p, i, inside)) = self.pick(x, y) else { return };
        if extend {
            if let Some(s) = self.sel.as_mut().filter(|s| s.0 == p) {
                s.2 = i;
            }
            return;
        }
        let r = self.place(p);
        let (px, py) = ((x - r.0) as f32 / self.scale, (y - r.1) as f32 / self.scale);
        let link = self.doc.as_ref().and_then(|d| d.links(p).into_iter().find(|(a, _)| px >= a[0] && px <= a[2] && py >= a[1] && py <= a[3]));
        match link {
            Some((_, Link::Page(to))) => self.go(to),
            // Un clic a vuoto lascia la scelta; sul testo ne comincia una nuova.
            _ => self.sel = inside.then_some((p, i, i)),
        }
    }

    /// Strumenti e campi sotto il clic; vero se se ne è occupato uno di loro.
    fn page_click(&mut self, out: &mut Out, x: i32, y: i32) -> bool {
        let Some(page) = self.visible().find(|&p| {
            let r = self.place(p);
            x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
        }) else {
            return false;
        };
        let r = self.place(page);
        let (px, py) = ((x - r.0) as f32 / self.scale, (y - r.1) as f32 / self.scale);
        match core::mem::take(&mut self.tool) {
            Tool::Text => self.edit = Some(Typing { page, r: [px, py - 8.0, px + 160.0, py + 8.0], field: None, text: String::new() }),
            Tool::Sign => {
                let at = [px - SIGN.0 / 2.0, py - SIGN.1 / 2.0, px + SIGN.0 / 2.0, py + SIGN.1 / 2.0];
                let tail = self.doc.as_ref().and_then(|d| d.add_ink(page, at, &self.sign));
                self.apply(out, tail);
            }
            t @ (Tool::Read | Tool::Merge) => {
                self.tool = t;
                let hit = |r: &[f32; 4]| px >= r[0] && px <= r[2] && py >= r[1] && py <= r[3];
                let Some(f) = self.fields(page).iter().find(|f| hit(&f.r)).cloned() else {
                    // L'ultima aggiunta sta sopra. Il clic vale anche per il testo sotto: si può sceglierlo.
                    let marks = self.doc.as_ref().map(|d| d.marks(page)).unwrap_or_default();
                    self.mark = marks.iter().rev().find(|m| hit(&m.0)).map(|&(r, id)| (page, id, r));
                    return false;
                };
                if f.kind == Kind::Choice {
                    let hot = f.options.iter().position(|o| o.0 == f.value).unwrap_or(0);
                    self.list = Some((page, f, hot));
                } else if f.kind == Kind::Text {
                    self.edit = Some(Typing { page, r: f.r, field: Some(f.id), text: f.value });
                } else {
                    let tail = self.doc.as_ref().and_then(|d| d.set_field(page, f.id, ""));
                    self.apply(out, tail);
                }
            }
        }
        self.sel = None;
        true
    }

    fn thumb_h(&self, p: usize) -> i32 {
        let (w, h) = self.doc.as_ref().map_or((1.0, 1.0), |d| d.size(p));
        ((h * THUMB as f32 / w) as i32).clamp(8, 240)
    }

    /// Il pezzo disegnato della pagina `p` che serve adesso: quello tenuto, o uno nuovo.
    fn tile(&mut self, p: usize) -> Option<usize> {
        let (x, y, w, h) = self.place(p);
        let (at, size) = if w as i64 * h as i64 <= WHOLE {
            ((0, 0), (w, h))
        } else {
            // A blocchi di 256: scorrendo poco il pezzo resta buono.
            let snap = |v: i32| v.max(0) / 256 * 256;
            let at = (snap(-x), snap(-y));
            (at, ((w - at.0).min(self.area.0 + 256), (h - at.1).min(self.area.1 + 256)))
        };
        if size.0 <= 0 || size.1 <= 0 {
            return None;
        }
        if let Some(i) = self.tiles.iter().position(|t| t.page == p && t.scale == self.scale && t.at == at && t.size == size) {
            return Some(i);
        }
        let shown = self.visible();
        let scale = self.scale;
        self.tiles.retain(|t| t.scale == scale && t.page != p && (shown.contains(&t.page) || t.page.abs_diff(shown.start) < 2));
        let px = self.doc.as_ref()?.render(p, self.scale, at.0, at.1, size.0, size.1).px;
        self.tiles.push(Tile { page: p, scale: self.scale, at, size, px });
        Some(self.tiles.len() - 1)
    }

    /// Le pagine in vista (e le miniature) nella bitmap, trasparente dove c'è la finestra.
    fn compose(&mut self, px: &mut [u32]) {
        px.fill(0);
        self.more = false;
        let (w, h) = self.area;
        if self.doc.is_none() {
            return;
        }
        let side = self.side_w();
        for p in self.visible() {
            let Some(i) = self.tile(p) else { continue };
            let (x, y, ..) = self.place(p);
            let t = &self.tiles[i];
            blit(px, (w, h), side, &t.px, t.size, (x + t.at.0, y + t.at.1));
        }
        if side != 0 && self.side == 1 {
            self.compose_thumbs(px);
        }
        if let Some(pad) = &self.pad {
            let (x0, y0) = self.pad_at();
            let mut dot = |x: i32, y: i32, c: u32| {
                if x >= 0 && y >= 0 && x < w && y < h {
                    px[(y * w + x) as usize] = c;
                }
            };
            for y in 0..PAD.1 {
                for x in 0..PAD.0 {
                    let edge = x < 1 || y < 1 || x > PAD.0 - 2 || y > PAD.1 - 2;
                    dot(x0 + x, y0 + y, if edge || (y == PAD.1 - 34 && x > 30 && x < PAD.0 - 30) { 0xFF99_9999 } else { 0xFFFF_FFFF });
                }
            }
            for s in pad {
                let at = |p: (f32, f32)| (p.0 * PAD.0 as f32, p.1 * PAD.1 as f32);
                for k in 0..s.len() {
                    let (a, b) = (at(s[k]), at(s[(k + 1).min(s.len() - 1)]));
                    let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) as i32).max(1);
                    for i in 0..=n {
                        let t = i as f32 / n as f32;
                        let (x, y) = (x0 + (a.0 + (b.0 - a.0) * t) as i32, y0 + (a.1 + (b.1 - a.1) * t) as i32);
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            dot(x + dx, y + dy, 0xFF10_1C50);
                        }
                    }
                }
            }
        }
    }

    fn compose_thumbs(&mut self, px: &mut [u32]) {
        let (w, h) = self.area;
        // Una miniatura nuova per giro: con le scansioni ognuna costa, e la finestra non deve fermarsi.
        let mut made = false;
        let mut y = 8 - self.side_off;
        for p in 0..self.pages() {
            let th = self.thumb_h(p);
            if y + th > 0 && y < h {
                if !self.thumbs.contains_key(&p) && made {
                    self.more = true;
                    blit(px, (w, h), 0, &alloc::vec![0xFFFF_FFFF; (THUMB * th) as usize], (THUMB, th), ((SIDE - THUMB) / 2, y));
                } else if !self.thumbs.contains_key(&p) {
                    made = true;
                    if self.thumbs.len() >= 80 {
                        self.thumbs.clear();
                    }
                    let d = self.doc.as_ref();
                    let s = d.map_or(1.0, |d| THUMB as f32 / d.size(p).0);
                    let px = d.map(|d| d.render(p, s, 0, 0, THUMB, th).px).unwrap_or_default();
                    self.thumbs.insert(p, Tile { page: p, scale: s, at: (0, 0), size: (THUMB, th), px });
                }
                if let Some(t) = self.thumbs.get(&p) {
                    blit(px, (w, h), 0, &t.px, t.size, ((SIDE - THUMB) / 2, y));
                }
            }
            y += th + 24;
            if y >= h {
                break;
            }
        }
    }
}

/// Copia `src` in `dst` con l'angolo in `at`, tagliando ai bordi e a sinistra di `left`.
fn blit(dst: &mut [u32], (w, h): (i32, i32), left: i32, src: &[u32], (sw, sh): (i32, i32), at: (i32, i32)) {
    let (x0, x1) = (at.0.max(left), (at.0 + sw).min(w));
    if x1 <= x0 {
        return;
    }
    for y in at.1.max(0)..(at.1 + sh).min(h) {
        let s = ((y - at.1) * sw + x0 - at.0) as usize;
        let d = (y * w + x0) as usize;
        for (d, s) in dst[d..d + (x1 - x0) as usize].iter_mut().zip(&src[s..]) {
            *d = s | 0xFF00_0000;
        }
    }
}

/// Dove sta un pezzo di memoria dell'app, per le richieste che la leggono o la riempiono (op 17 e 18).
fn region(p: *const u8, len: usize) -> [u8; 12] {
    let mut r = [0u8; 12];
    r[..8].copy_from_slice(&(p as u64).to_le_bytes());
    r[8..].copy_from_slice(&(len as u32).to_le_bytes());
    r
}

/// Il file `h` intero in memoria con una richiesta sola (op 17).
fn read_file(out: &mut Out, h: u16) -> Result<Vec<u8>, &'static str> {
    let mut read = |into: &mut [u8]| -> Result<usize, &'static str> {
        let req = region(into.as_mut_ptr(), into.len());
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(17, h, b"", 0, &req, &mut out.reply);
        d.file_wait(&mut out.reply).filter(|&n| n >= 4).ok_or("Il file non si legge.")?;
        Ok(u32::from_le_bytes([d.b[0], d.b[1], d.b[2], d.b[3]]) as usize)
    };
    // Prima a mani vuote, per sapere quanto è grande.
    let len = read(&mut [])?;
    let mut data = Vec::new();
    // Il file e una sua copia (per riprovare la password) devono stare nella memoria dell'app.
    if len > LIMIT || data.try_reserve_exact(len).is_err() {
        return Err("Il PDF è troppo grande per Anteprima.");
    }
    data.resize(len, 0);
    if read(&mut data)? != len {
        return Err("Il file non si legge.");
    }
    Ok(data)
}

/// Il file dato dal sistema, col suo nome.
fn load(a: &mut App, out: &mut Out, h: u16) {
    *a = App { area: a.area, ..App::default() };
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req16(3, h, b"", 0, &[], &mut out.reply);
    if let Some(n) = d.file_wait(&mut out.reply) {
        a.name = String::from_utf8_lossy(&d.b[..n]).into_owned();
    }
    a.file = h;
    a.load_sign(out);
    match read_file(out, h) {
        Ok(data) => {
            a.data = data;
            a.open();
        }
        Err(e) => a.error = e,
    }
}

/// Pannello, evidenziature e, se serve, la richiesta della password.
fn paint(d: &mut Cmds, a: &mut App) {
    let (w, h) = (a.area.0.max(0) as u16, a.area.1.max(0) as u16);
    d.rect(0, 0, w, h, 0, T_SIDEBAR);
    if a.ask {
        let x = (w.saturating_sub(280)) / 2;
        let y = h / 3;
        d.text(x, y, 280, 1, T_TEXT, true, if a.locking { "Scegli una password".as_bytes() } else { "Il PDF è protetto".as_bytes() });
        d.rect(x, y + 36, 280, 32, 6, T_FIELD);
        let dots: String = a.password.chars().map(|_| '•').collect();
        if dots.is_empty() {
            d.text(x, y + 44, 280, 0, T_TEXT3, false, b"Password, poi Invio");
        } else {
            d.text(x, y + 44, 280, 0, T_TEXT, false, dots.as_bytes());
        }
        if a.locking {
            d.text(x, y + 76, 280, 0, T_TEXT3, false, b"Se la perdi, il file non si apre");
        }
        if a.wrong {
            d.text(x, y + 76, 280, 0, T_RED, false, "Password sbagliata".as_bytes());
        }
        return;
    }
    if a.doc.is_none() {
        d.vuoto([0, 0, w, h], 41, if a.error.is_empty() { "Nessun documento" } else { "Non si apre" }, a.error);
        return;
    }
    d.image(0, 0, w, h, 0, 0, false);
    let shown = a.visible();
    let mark = |d: &mut Cmds, a: &mut App, p: usize, from: usize, to: usize, color: u8| {
        if !shown.contains(&p) {
            return;
        }
        let (x, y, ..) = a.place(p);
        let i = a.letters(p);
        let side = a.side_w();
        let c = &a.letters[i].2;
        for r in runs(&c[from.min(c.len())..(to + 1).min(c.len())]) {
            let s = a.scale;
            let (x0, y0) = ((x + (r[0] * s) as i32).max(side), (y + (r[1] * s) as i32).max(0));
            let (x1, y1) = (x + (r[2] * s) as i32, y + (r[3] * s) as i32);
            if x1 > x0 && y1 > y0 && y0 < h as i32 && x0 < w as i32 {
                d.rect(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16, 0, color);
            }
        }
    };
    if let Some((p, x, y)) = a.sel {
        mark(d, a, p, x.min(y), x.max(y), 14);
    }
    for k in 0..a.hits.len() {
        let (p, x, y) = a.hits[k];
        mark(d, a, p, x as usize, y as usize, if k == a.hit { 14 } else { 13 });
    }
    overlays(d, a);
    side_panel(d, a, h);
    let hint = match a.tool {
        _ if a.pad.is_some() => "Disegna la firma, poi Invio",
        Tool::Text => "Clicca dove scrivere",
        Tool::Sign => "Clicca dove firmare",
        Tool::Merge => "Ora apri il PDF da aggiungere",
        Tool::Read => "",
    };
    if !hint.is_empty() {
        d.rect(a.side_w() as u16 + 8, h.saturating_sub(40), 260, 32, 6, T_FIELD);
        d.text(a.side_w() as u16 + 8, h.saturating_sub(32), 260, 0, T_TEXT, false, hint.as_bytes());
    }
    popup(d, a);
    if !a.note.is_empty() {
        d.rect(a.side_w() as u16 + 8, h.saturating_sub(40), 340, 32, 6, T_FIELD);
        d.text(a.side_w() as u16 + 8, h.saturating_sub(32), 340, 0, T_RED, false, a.note.as_bytes());
    }
}

/// La cornice di quel che si è scelto (Canc lo toglie) e il menu a tendina aperto.
fn popup(d: &mut Cmds, a: &App) {
    let (w, h, side) = (a.area.0, a.area.1, a.side_w());
    let mut bar = |x: i32, y: i32, bw: i32, bh: i32, rad: u8, c: u8| {
        let (x1, y1) = ((x + bw).min(w), (y + bh).min(h));
        let (x, y) = (x.max(side), y.max(0));
        if x1 > x && y1 > y {
            d.rect(x as u16, y as u16, (x1 - x) as u16, (y1 - y) as u16, rad, c);
        }
    };
    if let Some((p, _, r)) = a.mark {
        let (x, y, ..) = a.place(p);
        let at = |v: f32| (v * a.scale) as i32;
        let (x0, y0, x1, y1) = (x + at(r[0]) - 2, y + at(r[1]) - 2, x + at(r[2]) + 2, y + at(r[3]) + 2);
        for (x, y, w, h) in [(x0, y0, x1 - x0, 2), (x0, y1 - 2, x1 - x0, 2), (x0, y0, 2, y1 - y0), (x1 - 2, y0, 2, y1 - y0)] {
            bar(x, y, w, h, 0, T_RED);
        }
    }
    let (Some((x, y, bw, first)), Some((_, f, hot))) = (a.list_at(), &a.list) else { return };
    let shown = f.options.iter().enumerate().skip(first).take(ROWS);
    bar(x, y, bw, shown.len() as i32 * ROW, 4, T_FIELD);
    bar(x, y + (*hot - first) as i32 * ROW, bw, ROW, 4, 14);
    for (i, (_, (_, o))) in shown.enumerate() {
        let ty = y + i as i32 * ROW + 4;
        if x >= side && ty >= 0 && ty + 16 < h {
            d.text(x as u16 + 8, ty as u16, (bw - 16) as u16, 0, T_TEXT, false, o.as_bytes());
        }
    }
}

/// I campi da riempire, tinti, e quello che si sta scrivendo.
fn overlays(d: &mut Cmds, a: &mut App) {
    if a.pad.is_some() {
        return;
    }
    let (w, h, side, s) = (a.area.0, a.area.1, a.side_w(), a.scale);
    let place = |a: &App, p: usize, r: [f32; 4]| {
        let (x, y, ..) = a.place(p);
        let (x0, y0) = (x + (r[0] * s) as i32, y + (r[1] * s) as i32);
        let (x1, y1) = (x + (r[2] * s) as i32, y + (r[3] * s) as i32);
        (x0 >= side && y0 >= 0 && x1 <= w && y1 <= h && x1 > x0 && y1 > y0).then(|| (x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16))
    };
    for p in a.visible() {
        a.fields(p);
        for f in a.fields.get(&p).into_iter().flatten().take(100) {
            if let Some((x, y, w, h)) = place(a, p, f.r) {
                d.rect(x, y, w, h, 2, 14);
            }
        }
    }
    let Some(e) = &a.edit else { return };
    let mut text = e.text.clone();
    text.push('|');
    let width = (text.chars().count() as f32 * 7.0 + 12.0) / s;
    let r = if e.field.is_some() { e.r } else { [e.r[0], e.r[1], e.r[0] + width.max(e.r[2] - e.r[0]), e.r[3]] };
    if let Some((x, y, w, h)) = place(a, e.page, r) {
        let h = h.max(22);
        d.rect(x, y, w, h, 3, T_FIELD);
        d.text_st(x + 4, y + h.saturating_sub(18) / 2, w.saturating_sub(8), 0, T_TEXT, 4 | 8, text.as_bytes());
    }
}

fn side_panel(d: &mut Cmds, a: &App, h: u16) {
    if a.side_w() == 0 {
        return;
    }
    let cur = a.chosen.unwrap_or_else(|| a.current());
    d.rect(SIDE as u16 - 1, 0, 1, h, 0, T_SEP);
    if a.side == 2 {
        if a.toc.is_empty() {
            d.text(0, 12, SIDE as u16, 0, T_TEXT3, false, b"Nessun sommario");
        }
        let first = (a.side_off / 30) as usize;
        for (k, t) in a.toc.iter().enumerate().skip(first).take(h as usize / 30 + 2) {
            let y = 8 + k as i32 * 30 - a.side_off;
            if y >= 0 {
                let x = 8 + t.level.min(4) as u16 * 10;
                d.text_st(x, y as u16 + 6, SIDE as u16 - x - 6, 0, if t.page == cur { T_ACCENT } else { T_TEXT }, 4 | 8, t.title.as_bytes());
            }
        }
        return;
    }
    let mut y = 8 - a.side_off;
    for p in 0..a.pages() {
        let th = a.thumb_h(p);
        if y >= 0 && y + th + 20 <= h as i32 {
            let mut b = [0u8; 10];
            let n = num(&mut b, 0, p as u32 + 1, 1);
            d.text(0, (y + th + 4) as u16, SIDE as u16, 0, if p == cur { T_ACCENT } else { T_TEXT2 }, p == cur, &b[..n]);
        }
        y += th + 24;
        if y >= h as i32 {
            break;
        }
    }
}

fn declare(d: &mut Cmds, a: &App) {
    d.sys();
    d.menu(b"Vista");
    d.item(M_IN as u16, 0, b"Ctrl +", b"Zoom avanti");
    d.item(M_OUT as u16, 0, b"Ctrl -", b"Zoom indietro");
    d.item(M_FIT as u16, if a.fit_page || a.zoom != 100 { 0 } else { 2 }, b"Ctrl 0", "Adatta alla larghezza".as_bytes());
    d.item(M_PAGE as u16, if a.fit_page && a.zoom == 100 { 2 } else { 0 }, b"", "Pagina intera".as_bytes());
    d.sep();
    d.item(M_THUMBS as u16, if a.side == 1 { 2 } else { 0 }, b"F9", b"Miniature");
    d.item(M_TOC as u16, if a.side == 2 { 2 } else { 0 }, b"", b"Sommario");
    d.menu(b"Pagine");
    d.item(M_TURN as u16, 0, b"Ctrl R", b"Ruota a destra");
    d.item(M_UP as u16, 0, "Ctrl ↑".as_bytes(), b"Sposta prima");
    d.item(M_DOWN as u16, 0, "Ctrl ↓".as_bytes(), b"Sposta dopo");
    d.item(M_REMOVE as u16, (a.pages() < 2) as u8, b"Ctrl D", b"Togli la pagina");
    d.sep();
    d.item(M_MERGE as u16, if a.tool == Tool::Merge { 2 } else { 0 }, b"Ctrl U", "Unisci un PDF…".as_bytes());
    d.item(M_SHRINK as u16, 0, b"", "Riduci il peso".as_bytes());
    d.item(M_LOCK as u16, 0, b"", "Proteggi con password…".as_bytes());
    d.item(M_WORD as u16, 0, b"", b"Esporta in Word");
    d.menu(b"Modifica");
    d.item(M_COPY as u16, 0, b"Ctrl C", if a.sel.is_some() { b"Copia" } else { b"Copia il testo della pagina" });
    d.item(M_FIND as u16, 0, b"Ctrl F", b"Cerca");
    d.sep();
    d.item(M_MARK as u16, a.sel.is_none() as u8, b"Ctrl H", b"Evidenzia");
    d.item(M_UNDO as u16, a.undo.is_empty() as u8, b"Ctrl Z", b"Annulla");
    d.item(M_DELETE as u16, a.mark.is_none() as u8, b"Canc", b"Togli quel che hai scelto");
    let on = |t: Tool| if a.tool == t { 2 } else { 0 };
    d.item(M_TEXT as u16, on(Tool::Text), b"Ctrl T", b"Aggiungi testo");
    d.item(M_SIGN as u16, on(Tool::Sign), b"Ctrl M", b"Firma");
    d.item(M_NEWSIGN as u16, 0, b"", b"Nuova firma");
    if a.doc.is_some() {
        // Segni dei verbi: 11 la matita, 12 + k il segno k del sistema (41 «Testo», 15 la persona).
        d.verb(M_MARK as u16, a.sel.is_none() as u8, 11, b"Ctrl H", b"Evidenzia");
        d.verb(M_TEXT as u16, on(Tool::Text), 53, b"Ctrl T", b"Aggiungi testo");
        d.verb(M_SIGN as u16, on(Tool::Sign), 27, b"Ctrl M", b"Firma");
    }
    d.page(a.name.as_bytes());
    if a.doc.is_none() {
        return;
    }
    let mut b = [0u8; 32];
    let mut i = num(&mut b, 0, a.current() as u32 + 1, 1);
    b[i] = b'/';
    i = num(&mut b, i + 1, a.pages() as u32, 1);
    b[i..i + 4].copy_from_slice(" · ".as_bytes());
    i = num(&mut b, i + 4, (a.scale * 100.0) as u32, 1);
    b[i] = b'%';
    d.status(&b[..i + 1]);
    let mut st = [0u8; 24];
    let mut n = 0;
    if !a.hits.is_empty() {
        n = num(&mut st, 0, a.hit as u32 + 1, 1);
        st[n] = b'/';
        n = num(&mut st, n + 1, a.hits.len() as u32, 1);
    } else if !a.query.is_empty() && a.next >= a.pages() {
        st[0] = b'0';
        n = 1;
    }
    d.cerca(a.typing, a.query.as_bytes(), &st[..n]);
}

#[no_mangle]
extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut a = App::default();
    let mut surf = [Vec::<u32>::new(), Vec::new()];
    let (mut back, mut dirty) = (0, true);
    let mut handled = 0;
    loop {
        // Prima si prendono i tasti in coda (al più 8) e poi si disegna una volta sola: su una
        // macchina lenta ridimensionare e scorrere restano pronti.
        if let Some(k) = if handled < 8 { next_key(&mut out.reply) } else { None } {
            if k & CLICK != 0 && k & K_SYS == 0 {
                a.click(out, ((k >> 12) & 0xFFF) as i32, (k & 0xFFF) as i32, k & K_SHIFT != 0);
            } else {
                a.key(out, k);
            }
            (handled, dirty) = (handled + 1, true);
            continue;
        }
        // Il sistema deve sapere quante pagine sono, per la stampa.
        if a.told != a.pages() {
            a.told = a.pages();
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(18, 0, b"", a.told as u32, &region(core::ptr::null(), 0), &mut out.reply);
            d.file_wait(&mut out.reply);
        }
        if dirty {
            let (w, h) = a.area;
            if w > 0 && h > 0 && a.doc.is_some() {
                let buf = &mut surf[back];
                buf.resize((w * h) as usize, 0);
                a.compose(buf);
                out.cmds[..8].copy_from_slice(&(buf.as_ptr() as u64).to_le_bytes());
                out.cmds[8..12].copy_from_slice(&(w as u32).to_le_bytes());
                out.cmds[12..14].copy_from_slice(&(w as u16).to_le_bytes());
                out.cmds[14..16].copy_from_slice(&(h as u16).to_le_bytes());
                call(&PIXELS, &mut out.reply);
                back ^= 1;
            }
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            declare(&mut d, &a);
            d.declare(&mut out.reply);
            paint(&mut d, &mut a);
            d.send(&mut out.reply);
        }
        if a.close {
            a.close = false;
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(15, 0, b"", 0, &[], &mut out.reply);
            d.file_wait(&mut out.reply);
        }
        if a.reading.is_some() {
            // Ogni giro una riga; i tasti arrivati intanto si prendono al giro dopo.
            dirty = a.poll(out);
            handled = 0;
        } else if let Some(p) = a.want.take().filter(|_| handled == 0) {
            a.read_page(out, p, false);
            dirty = true;
        } else if handled == 0 {
            let before = a.hits.len();
            dirty = a.scan() && (a.hits.len() != before || a.next >= a.pages()) || a.more;
            call(&IDLE, &mut out.reply);
        } else {
            (handled, dirty) = (0, false);
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    let mut r = [0u8; 16];
    call(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &mut r);
    loop {}
}
