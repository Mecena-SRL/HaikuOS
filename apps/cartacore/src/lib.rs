//! Documenti come Writer (LibreOffice, KDE): pagine A4 o testo che scorre, stili di paragrafo,
//! grassetto, corsivo e sottolineato sulle parole, elenchi, struttura dei titoli, zoom.
//! Selezione, annulla, appunti e cerca vengono dal cuore di Testo (`haiku-testo`), con gli stili
//! al seguito (`rich::Rich`). Disegna a comandi come Testo (`docs/app-sandbox.md`); le larghezze
//! delle lettere le dà la scrivania (`need`, `give`). `no_std` + alloc.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

mod draw;
pub mod figure;
pub mod note;
mod pdf;
pub mod rich;
pub mod table;
mod bordi;
pub mod piedi;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::*;
pub use haiku_testo::{at, Pos};
use rich::*;


/// Pagina A4 al 100%, in punti (96 per pollice); spazio fra le pagine.
const A4W: i32 = 794;
const GAP: i32 = 16;
/// Lettere con larghezza nota oltre a 32..=255.
const EXTRA: [char; 9] = ['•', '’', '‘', '“', '”', '—', '–', '…', '€'];
/// Voci delle larghezze: `slot_char(i)` per i in 0..SLOTS.
pub const SLOTS: usize = 224 + EXTRA.len();
/// Passi dello zoom.
const ZOOMS: [i32; 11] = [50, 75, 90, 100, 110, 125, 150, 175, 200, 250, 300];
/// Voci della struttura: id da qui in su (+ riga).

pub fn slot_char(i: usize) -> char {
    if i < 224 {
        char::from_u32(i as u32 + 32).unwrap_or(' ')
    } else {
        EXTRA[i - 224]
    }
}

fn slot(c: char) -> Option<usize> {
    match c as u32 {
        32..=255 => Some(c as usize - 32),
        _ => EXTRA.iter().position(|&e| e == c).map(|i| 224 + i),
    }
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// Inizio di elenco della riga: «• » o «12. » (in caratteri, 0 se non c'è) e il numero.
pub fn prefix(l: &str) -> (usize, Option<u32>) {
    // I rientri davanti sono il livello, quattro spazi l'uno.
    let s = l.len() - l.trim_start_matches(' ').len();
    let l = &l[s..];
    if l.starts_with("• ") {
        return (s + 2, None);
    }
    let d = l.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&d) && l[d..].starts_with(". ") {
        return (s + d + 2, l[..d].parse().ok());
    }
    (0, None)
}

/// Una riga a video: pezzo `a..b` del paragrafo `row`.
#[derive(Clone, Copy, Default, Debug)]
struct Vis {
    row: usize,
    a: usize,
    b: usize,
    /// Dal bordo sinistro del testo, rientro e allineamento compresi.
    x: i32,
    /// Dall'alto del documento.
    y: i32,
    h: i32,
    /// Il corpo più grande della riga, e quello del paragrafo.
    size: i32,
    base: i32,
    /// Spazio in più per ogni spazio (giustificato), in 1/64 di punto.
    gap: i32,
    head: bool,
    page: u16,
    /// Quanto il testo sta più in basso, per le immagini della riga.
    su: i32,
    /// La cella di tabella dov'è (x e larghezza); `[0, 0]` fuori.
    cella: [i32; 2],
    /// Voce del sommario: la riga del titolo più 1.
    voce: usize,
}

/// Gli spazi in testa a un paragrafo.
fn rientro(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

pub struct Carta {
    pub t: Testo<rich::Rich>,
    /// Zoom in percento; `None`: 100, o meno se la pagina non entra.
    pub zoom: Option<i32>,
    /// Pagine A4 o testo che scorre; `None`: pagine se c'è posto.
    pub pages: Option<bool>,
    /// Si sta scrivendo fuori dal testo (`bordi`).
    scrive: Option<u16>,
    /// Il collegamento che si sta scrivendo e le parole su cui va.
    indirizzo: (String, Pos, Pos),
    /// L'indirizzo da aprire, chiesto dal menu a chi ha il Browser.
    pub apri_link: Option<String>,
    /// Le note a piè di pagina nell'ordine del testo, e dove stanno: y, nota, righe.
    ordine: Vec<usize>,
    piedi: Vec<(i32, usize, Vec<String>)>,
    /// Chiesto un grafico dalla tabella: il suo tipo (`haiku_grafici::TIPI`), da disegnare a chi ha il pittore.
    pub grafico: Option<u32>,
    /// Aperto il menu degli stili.
    popup: bool,
    /// Barra unica: la riga è salita `dx` punti a destra (il menu degli stili la segue).
    dx: i32,
    /// Da qui i comandi della riga: nell'intestazione si ridisegna solo lei, non il testo che le scorre sotto.
    pub strumenti: usize,
    scroll: i32,
    want: Option<i32>,
    /// Il clic è partito nel documento (il trascinamento sceglie solo lì).
    press_doc: bool,
    /// Larghezze a 64 punti: carattere dell'interfaccia e titoli con le grazie.
    adv: Vec<Vec<u16>>,
    /// Le famiglie installate (le dice il sistema): le larghezze della `n` sono `adv[3 + n]`.
    famiglie: Vec<String>,
    lay: Vec<Vis>,
    key: (u32, i32, i32, bool, bool, usize),
    doc_h: i32,
    npages: usize,
    btns: Vec<([i32; 4], u16)>,
    /// Il testo scelto com'è a video.
    scelta: Option<[i32; 4]>,
    /// Le immagini a video: numero, posizione nel testo, riquadro; le disegna chi ha i pixel.
    pub figure: Vec<(usize, Pos, [i32; 4])>,
    /// «Immagine…» scelta: l'app apre la finestra di File.
    pub chiedi_figura: bool,
    /// Accanto a che cosa si sceglie il colore: lo legge e lo toglie l'app (`Chiede::Colore`). `colora_qui`: il
    /// pulsante della barra o il cursore.
    pub colora: Option<[i32; 4]>,
    /// Le voci che nella barra non ci stanno, dove finisce il posto, e dove si apre il loro menu (lo toglie l'app).
    pub altri: Vec<u16>,
    fine: i32,
    pub puntini: Option<(i32, i32)>,
    colora_qui: [i32; 4],
    /// Il commento aperto; chi scrive, adesso (minuti) e come si dice da quanto tempo.
    aperta: Option<note::Aperta>,
    pub chi: String,
    pub ora: u32,
    pub quando: fn(u32, u32) -> String,
}

/// La voce «Colore del testo…».
pub const COLORE: u16 = 54;
/// I tre puntini della barra.
const ALTRI: u16 = 55;

impl Carta {
    pub fn new(lines: Vec<String>, tags: Vec<u8>, runs: Vec<Vec<Segno>>) -> Carta {
        let mut side = rich::Rich { tags, runs, ..Default::default() };
        let lines = if lines.is_empty() { alloc::vec![String::new()] } else { lines };
        side.tags.resize(lines.len(), 0);
        side.runs.resize(lines.len(), Vec::new());
        for (r, l) in side.runs.iter_mut().zip(&lines) {
            r.resize(chars(l), 0);
        }
        let mut t = Testo::with_side(&lines.join("\n"), "documento", side);
        t.rivede = true;
        t.posti = haiku_testo::Posti::lato(560).con(note::PAGINE_CARTA);
        Carta { t, zoom: None, pages: None, popup: false, dx: 0, strumenti: 0, scroll: 0, want: None, press_doc: false, adv: alloc::vec![Vec::new(); 3], famiglie: Vec::new(), scrive: None, indirizzo: Default::default(), apri_link: None, ordine: Vec::new(), piedi: Vec::new(), grafico: None, lay: Vec::new(), key: (u32::MAX, 0, 0, false, false, 0), doc_h: 0, npages: 1, btns: Vec::new(), scelta: None, figure: Vec::new(), chiedi_figura: false, colora: None, altri: Vec::new(), fine: 0, puntini: None, colora_qui: [0; 4], aperta: None, chi: String::new(), ora: 0, quando: |_, _| String::new() }
    }

    /// Dove stanno gli strumenti accanto alla scelta: il testo scelto a video, mai mentre si cerca.
    pub fn accanto(&self) -> Option<[i32; 4]> {
        self.scelta.filter(|_| self.aperta.is_none() && self.t.focus.is_none() && !self.popup && !self.t.m.cells)
    }

    pub fn from_hdoc(s: &str) -> Carta {
        let (l, q) = decode(s);
        let mut c = Carta::new(l, q.tags, q.runs);
        (c.t.side.colori, c.t.side.note, c.t.side.figure) = (q.colori, q.note, q.figure);
        (c.t.side.testa, c.t.side.piede, c.t.side.numeri, c.t.side.foglio) = (q.testa, q.piede, q.numeri, q.foglio);
        (c.t.side.link, c.t.side.piedini, c.t.side.caratteri) = (q.link, q.piedini, q.caratteri);
        c
    }

    pub fn hdoc(&self) -> String {
        encode(&self.t.lines, &self.t.side)
    }

    /// Il documento è cambiato nell'altra metà del foglio diviso e adesso è `n` (`Testo::riprendi`).
    pub fn riprendi(&mut self, mut n: Carta) {
        let (s, q) = (&mut self.t.side, &mut n.t.side);
        let nuovi = q.colori.iter().filter(|c| !s.colori.contains(c)).count();
        if s.colori.len() + nuovi > 31 || s.note.len() + q.note.len() > 255 {
            // Non c'è più posto per i numeri dei due: si riparte dal documento com'è, senza la sua storia.
            self.aperta = None;
            (self.t.lines, self.t.side) = (n.t.lines, n.t.side);
            return self.t.dimentica();
        }
        let mut runs = core::mem::take(&mut q.runs);
        runs.iter_mut().for_each(|r| s.prendi(q, r));
        q.runs = runs;
        figure::prendi(&mut s.figure, &q.figure, &mut n.t.lines);
        self.t.riprendi(&n.t, None);
    }

    /// Larghezze che mancano: 0 carattere dell'interfaccia, 1 titoli con le grazie.
    pub fn need(&self) -> Option<u8> {
        let usate = self.t.side.caratteri.iter().filter_map(|n| self.famiglie.iter().position(|f| f == n)).map(|i| 3 + i);
        (0..3).chain(usate).find(|&i| self.adv[i].len() < SLOTS).map(|i| i as u8)
    }

    /// Le famiglie installate: quando cambiano si rimisura.
    pub fn installati<'a>(&mut self, nomi: impl Iterator<Item = &'a str> + Clone) {
        if !nomi.clone().eq(self.famiglie.iter().map(|s| s.as_str())) {
            self.famiglie = nomi.take(20).map(String::from).collect();
            self.adv.truncate(3);
            self.adv.resize(3 + self.famiglie.len(), Vec::new());
            self.key.0 = u32::MAX;
        }
    }

    /// Larghezze a 64 punti (in 1/64) di `slot_char(i)`.
    pub fn give(&mut self, face: u8, w: &[u16]) {
        if let Some(a) = self.adv.get_mut(face as usize) {
            *a = w.to_vec();
            a.resize(SLOTS, 2048);
        }
    }

    // ---- misure

    fn tb_h(&self) -> i32 {
        self.t.m.lh + 12
    }

    /// Area del documento: x, y, w, h.
    pub fn view(&self) -> [i32; 4] {
        let m = self.t.m;
        let (x, y) = (self.t.sx(), self.tb_h() + self.t.riga_h());
        [x, y, (m.w - x).max(1), (m.h - y - self.t.bar_h()).max(1)]
    }

    pub fn paged(&self) -> bool {
        !self.t.m.cells && self.pages.unwrap_or(self.view()[2] >= 600)
    }

    pub fn zoom_now(&self) -> i32 {
        if self.paged() {
            self.zoom.unwrap_or(100).clamp(30, ((self.view()[2] - 24) * 100 / self.foglio().0).max(30))
        } else {
            self.zoom.unwrap_or(100).clamp(50, 300)
        }
    }

    /// Pagina: larghezza, altezza, margine (testo che scorre: la vista, margine piccolo).
    fn page(&self) -> (i32, i32, i32) {
        if self.paged() {
            let ((w, h), z) = (self.foglio(), self.zoom_now());
            // Margini di 2, 1 o 3 cm.
            let mg = [76, 38, 113][(self.t.side.foglio & 3) as usize % 3];
            (w * z / 100, h * z / 100, mg * z / 100)
        } else {
            let w = self.view()[2];
            (w, i32::MAX / 4, if self.t.m.cells { self.t.m.adv64 / 64 } else if w < 400 { 8 } else { 16 })
        }
    }

    /// A4 in punti al 100%, in piedi o sdraiato.
    pub(crate) fn foglio(&self) -> (i32, i32) {
        if self.t.side.foglio & 4 != 0 { (1123, A4W) } else { (A4W, 1123) }
    }

    fn page_top(&self, i: usize) -> i32 {
        if self.paged() { GAP + i as i32 * (self.page().1 + GAP) } else { 0 }
    }

    /// Bordo sinistro della pagina sullo schermo: al centro, o un po' in là se accanto esce un commento.
    fn page_x(&self) -> i32 {
        let (v, pw) = (self.view(), self.page().0);
        let lato = ((v[2] - pw) / 2).max(0);
        v[0] + lato - self.fa_posto(lato)
    }

    /// Bordo sinistro del testo sullo schermo.
    fn text_x(&self) -> i32 {
        self.page_x() + self.page().2
    }

    fn body(&self) -> i32 {
        let base = if self.paged() { 16 } else { self.t.m.fs * 5 / 4 };
        (base * self.zoom_now() / 100).clamp(6, 160)
    }

    fn size_of(&self, tag: u8) -> i32 {
        let b = self.body();
        match tag & HEAD {
            1 => b * 3 / 2,
            2 => b * 5 / 4,
            3 => b * 9 / 8,
            _ => b,
        }
    }

    /// Avanzo di una lettera, in 1/64 di punto (come `Fonts::width` della scrivania).
    fn cw(&self, c: char, size: i32, bold: bool, faccia: usize) -> i32 {
        if self.t.m.cells {
            return self.t.m.adv64;
        }
        if let Some((w, _)) = figure::figura(c).and_then(|n| self.misure(n)) {
            return w * 64;
        }
        if let Some(n) = nota_piede(c) {
            // Il numerino in alto, a due terzi.
            return format!("{}", self.richiamo(n)).chars().map(|d| self.cw(d, size * 2 / 3, false, faccia)).sum();
        }
        let t = &self.adv[faccia.min(self.adv.len() - 1)];
        let base = slot(c).and_then(|i| t.get(i)).or_else(|| t.get('n' as usize - 32)).map_or(2200, |&w| w as i32);
        base * size / 64 + if bold { size * 64 / 22 } else { 0 }
    }

    /// Il corpo a video di un segno, in un paragrafo di corpo `base`.
    fn px(&self, k: Segno, base: i32) -> i32 {
        match ((k & RUN_G) >> 19) as usize {
            0 => base,
            _ if self.t.m.cells => base,
            g => (CORPI[g - 1] * 4 * self.zoom_now() / 300).clamp(6, 255),
        }
    }

    /// Il carattere di un segno: 0 interfaccia, 1 con le grazie, 2 fisso, 3+n la famiglia installata `n`.
    fn faccia(&self, k: Segno, head: bool) -> usize {
        if let Some(i) = self.t.side.tipo_di(k).and_then(|n| self.famiglie.iter().position(|f| f == n)) {
            return 3 + i;
        }
        match (k & RUN_F) >> 17 {
            0 => head as usize,
            n => n as usize - 1,
        }
    }

    /// Larghezza in 1/64 della lettera `j` (`c`) della riga `r`.
    fn larg(&self, r: usize, j: usize, c: char, base: i32, head: bool) -> i32 {
        let k = self.t.side.runs[r].get(j).copied().unwrap_or(0);
        self.cw(c, self.px(k, base), head || k & RUN_B != 0, self.faccia(k, head))
    }

    /// Corpo più grande, altezza delle parole e della riga del pezzo `a..b`.
    fn alte(&self, r: usize, a: usize, b: usize, base: i32, head: bool) -> (i32, i32) {
        let runs = &self.t.side.runs[r];
        let size = runs.get(a..b.min(runs.len())).into_iter().flatten().map(|&k| self.px(k, base)).max();
        let size = size.unwrap_or_else(|| self.px(self.t.side.at(at(r, a)), base));
        let lh = if head { size * 6 / 5 } else { size * 7 / 5 };
        let interlinea = [100, 115, 150, 200][((runs.first().copied().unwrap_or(0) & RUN_L) >> 23) as usize];
        (size, lh * interlinea / 100)
    }

    /// Larghezza in 1/64 dei caratteri `a..b` della riga `r`, senza gli spazi in fondo, e gli spazi dentro.
    fn measure(&self, r: usize, a: usize, b: usize, size: i32, head: bool) -> (i32, i32) {
        let l: Vec<char> = self.t.lines[r].chars().skip(a).take(b - a).collect();
        let e = l.iter().rposition(|&c| c != ' ').map_or(0, |i| i + 1);
        let w = (0..e).map(|i| self.larg(r, a + i, l[i], size, head)).sum();
        (w, l[..e].iter().filter(|&&c| c == ' ').count() as i32)
    }

    /// Pezzi a capo del paragrafo `r`: prima riga larga `first`, le altre `next` (punti).
    fn wrap(&self, r: usize, first: i32, next: i32, size: i32, head: bool) -> Vec<(usize, usize)> {
        self.wrap_fra(r, 0, usize::MAX, first, next, size, head)
    }

    /// Come `wrap`, sul solo pezzo `da..fino` del paragrafo (una cella).
    #[allow(clippy::too_many_arguments)]
    fn wrap_fra(&self, r: usize, da: usize, fino: usize, first: i32, next: i32, size: i32, head: bool) -> Vec<(usize, usize)> {
        let mut ch: Vec<char> = self.t.lines[r].chars().collect();
        ch.truncate(fino);
        let (mut out, mut a, mut w, mut sp, mut i) = (Vec::new(), da, 0, da, da);
        while i < ch.len() {
            let c = self.larg(r, i, ch[i], size, head);
            let cap = if out.is_empty() { first } else { next } * 64;
            if w + c > cap && i > a && ch[i] != ' ' {
                let b = if sp > a { sp } else { i };
                out.push((a, b));
                (a, sp) = (b, b);
                w = (a..i).map(|j| self.larg(r, j, ch[j], size, head)).sum();
                continue;
            }
            w += c;
            if ch[i] == ' ' {
                sp = i + 1;
            }
            i += 1;
        }
        out.push((a, ch.len()));
        out
    }

    /// Righe a video di tutto il documento (rifatte solo se cambia qualcosa).
    fn layout(&mut self) {
        let v = self.view();
        let k = (self.t.ver, v[2], self.zoom_now(), self.paged(), self.t.m.cells, self.adv.iter().map(Vec::len).sum());
        if k == self.key && !self.lay.is_empty() {
            return;
        }
        self.key = k;
        self.conta_note();
        // Le note della pagina in corso, in fondo a lei.
        let mut sotto: Vec<(usize, usize, Vec<String>)> = Vec::new();
        let (pw, ph, mg) = self.page();
        let (tw, cells, paged, lh0) = ((pw - 2 * mg).max(8), self.t.m.cells, self.paged(), self.t.m.lh);
        let mut lay = Vec::new();
        let (mut page, mut y) = (0usize, self.page_top(0) + mg);
        for r in 0..self.t.lines.len() {
            let tag = self.t.side.tags[r];
            let (head, size) = (tag & HEAD != 0, self.size_of(tag));
            let lh = if cells { lh0 } else { self.alte(r, 0, chars(&self.t.lines[r]), size, head).1 };
            let (p, _) = prefix(&self.t.lines[r]);
            // Fra due voci di un elenco poco spazio, come gli elenchi di Writer.
            let list = p > 0 && self.t.lines.get(r + 1).is_some_and(|l| prefix(l).0 > 0);
            let (before, after) = match (cells, head) {
                (true, h) => (if h { lh } else { 0 }, if h { lh } else { 0 }),
                (false, true) => (size * 3 / 4, size / 4),
                _ => (0, if list { size / 6 } else { size / 2 }),
            };
            if r > 0 && paged && matches!(tag & BREAK, PAGE | SECT_NEXT) {
                page += 1;
                y = self.page_top(page) + mg;
            }
            if self.t.lines[r] == piedi::SOMMARIO {
                let mut titoli: Vec<usize> = self.titoli().map(|h| h + 1).collect();
                if titoli.is_empty() {
                    titoli.push(usize::MAX);
                }
                for voce in titoli {
                    if paged && y + lh > self.page_top(page) + ph - mg {
                        page += 1;
                        y = self.page_top(page) + mg;
                    }
                    lay.push(Vis { row: r, y, h: lh, size, base: size, page: page as u16, voce, ..Default::default() });
                    y += lh;
                }
                y += after;
                continue;
            }
            if table::riga(&self.t.lines[r]) {
                let base = Vis { row: r, y, base: size, head, page: page as u16, ..Default::default() };
                let mut righe = Vec::new();
                let mut fine = self.impagina_riga(&mut righe, base, tw);
                // La riga non si spezza fra due pagine.
                let (note, alte) = self.note_di(r, 0, chars(&self.t.lines[r]), tw);
                let occupato: i32 = sotto.iter().filter(|x| x.0 == page).map(|x| x.2.len() as i32 * (self.corpo_nota() * 7 / 5)).sum();
                if paged && fine > self.page_top(page) + ph - mg - occupato - alte && y > self.page_top(page) + mg {
                    page += 1;
                    let d = self.page_top(page) + mg - y;
                    fine += d;
                    righe.iter_mut().for_each(|v| (v.y, v.page) = (v.y + d, page as u16));
                }
                sotto.extend(note.into_iter().map(|(n, t)| (page, n, t)));
                lay.append(&mut righe);
                y = fine + if self.t.lines.get(r + 1).is_some_and(|l| table::riga(l)) { 0 } else { size / 2 };
                continue;
            }
            if y > self.page_top(page) + mg {
                y += before;
            }
            let (indent, hang) = if p > 0 { (size * 3 / 2, self.measure(r, 0, p, size, head).0 / 64 + self.larg(r, p - 1, ' ', size, head) / 64) } else { (0, 0) };
            let pieces = self.wrap(r, tw - indent, tw - indent - hang, size, head);
            let n = pieces.len();
            for (i, &(a, b)) in pieces.iter().enumerate() {
                // Le immagini stanno sulla riga del testo, che si alza per loro.
                let chars = self.t.lines[r].chars().skip(a).take(b - a);
                let alta = if cells { 0 } else { chars.filter_map(figure::figura).filter_map(|n| self.misure(n)).map(|m| m.1 + 4).max().unwrap_or(0) };
                let base = size;
                let (size, lh) = if cells { (size, lh0) } else { self.alte(r, a, b, base, head) };
                let (su, lh) = ((alta - lh).max(0), lh.max(alta));
                let (note, alte) = self.note_di(r, a, b, tw);
                let occupato: i32 = sotto.iter().filter(|x| x.0 == page).map(|x| x.2.len() as i32 * (self.corpo_nota() * 7 / 5)).sum();
                if paged && y + lh > self.page_top(page) + ph - mg - occupato - alte && y > self.page_top(page) + mg {
                    page += 1;
                    y = self.page_top(page) + mg;
                }
                sotto.extend(note.into_iter().map(|(n, t)| (page, n, t)));
                let x0 = indent + if i > 0 { hang } else { 0 };
                let (w, spaces) = self.measure(r, a, b, base, head);
                let room = (tw - x0) * 64 - w;
                let (x, gap) = match (tag >> 2) & 3 {
                    1 => (x0 + room / 128, 0),
                    2 => (x0 + room / 64, 0),
                    3 if i + 1 < n && spaces > 0 && room > 0 => (x0, room / spaces),
                    _ => (x0, 0),
                };
                lay.push(Vis { row: r, a, b, x: x.max(x0), y, h: lh, su, size, base, gap, head, page: page as u16, cella: [0, 0], voce: 0 });
                y += lh;
            }
            y += after;
        }
        self.npages = page + 1;
        // Le note: in fondo alla loro pagina (nel testo che scorre, in fondo a tutto).
        let alta = self.corpo_nota() * 7 / 5;
        self.piedi.clear();
        let mut fin = y + mg;
        for p in 0..=page {
            let tot: i32 = sotto.iter().filter(|x| x.0 == p).map(|x| x.2.len() as i32 * alta).sum();
            let mut y = if paged { self.page_top(p) + ph - mg - tot } else { fin };
            for (_, n, t) in sotto.iter().filter(|x| x.0 == p || !paged && p == 0) {
                self.piedi.push((y, *n, t.clone()));
                y += t.len() as i32 * alta;
            }
            if !paged {
                fin = y + mg;
                break;
            }
        }
        self.doc_h = if paged { self.page_top(page + 1) } else { fin };
        self.lay = lay;
    }

    /// x della colonna `col` nella riga a video `v`, dal bordo del testo.
    fn x_in(&self, v: &Vis, col: usize) -> i32 {
        let mut w = 0;
        for (j, c) in self.t.lines[v.row].chars().enumerate().skip(v.a).take(col.min(v.b).saturating_sub(v.a)) {
            w += self.larg(v.row, j, c, v.base, v.head) + if c == ' ' { v.gap } else { 0 };
        }
        v.x + (w + 32) / 64
    }

    /// Colonna più vicina a `x` (dal bordo del testo) nella riga a video `v`.
    fn col_at(&self, v: &Vis, x: i32) -> usize {
        let end = if self.fine_pezzo(v) || v.b == v.a { v.b } else { v.b - 1 };
        let mut w = v.x * 64;
        for (j, c) in self.t.lines[v.row].chars().enumerate().skip(v.a).take(end - v.a) {
            let d = self.larg(v.row, j, c, v.base, v.head) + if c == ' ' { v.gap } else { 0 };
            if w + d / 2 > x * 64 {
                return j;
            }
            w += d;
        }
        end
    }

    /// Riga a video della posizione `p`.
    fn vis_of(&self, p: Pos) -> usize {
        let i = self.lay.partition_point(|v| v.row < p.row);
        let della = self.lay[i..].iter().enumerate().take_while(|(_, v)| v.row == p.row);
        let j = i + della.filter(|(_, v)| v.a <= p.col).max_by_key(|(_, v)| v.a).map_or(0, |x| x.0);
        j.min(self.lay.len().saturating_sub(1))
    }

    /// In una riga di tabella, il pezzo della cella sotto `x` all'altezza di `i`; altrimenti `i`.
    fn nella_cella(&self, i: usize, x: i32) -> usize {
        let v = self.lay[i];
        if v.cella[1] == 0 {
            return i;
        }
        let a = self.lay.partition_point(|u| u.row < v.row);
        let della = || (a..self.lay.len()).take_while(|&j| self.lay[j].row == v.row);
        let n = della().map(|j| self.lay[j].cella[0]).max().unwrap_or(0);
        let c = (x / v.cella[1] * v.cella[1]).clamp(0, n);
        let in_c = || della().filter(|&j| self.lay[j].cella[0] == c);
        in_c().take_while(|&j| self.lay[j].y <= v.y).last().or_else(|| in_c().next()).unwrap_or(i)
    }

    /// La riga a video sopra (`d` < 0) o sotto `i`, restando nella cella o nella colonna di `x`.
    fn vicina(&self, i: usize, d: i32, x: i32) -> Option<usize> {
        let v = self.lay[i];
        let passo = |j: usize| if d < 0 { j.checked_sub(1) } else { Some(j + 1).filter(|&j| j < self.lay.len()) };
        let mut j = passo(i)?;
        if v.cella[1] > 0 {
            // Prima il resto della cella, poi fuori dalla riga di tabella.
            while self.lay[j].row == v.row {
                if self.lay[j].cella[0] == v.cella[0] {
                    return Some(j);
                }
                let Some(k) = passo(j) else { return None };
                j = k;
            }
        }
        let w = self.lay[j];
        if w.cella[1] == 0 {
            return Some(j);
        }
        let mut j = self.nella_cella(j, x);
        // Salendo si entra dall'ultima riga della cella.
        while d < 0 {
            let c = self.lay[j].cella[0];
            let Some(k) = (j + 1..self.lay.len()).take_while(|&k| self.lay[k].row == w.row).find(|&k| self.lay[k].cella[0] == c) else { break };
            j = k;
        }
        Some(j)
    }

    /// Riga a video all'altezza `y` del documento (la più vicina).
    fn vis_at(&self, y: i32) -> usize {
        self.lay.partition_point(|v| v.y + v.h <= y).min(self.lay.len().saturating_sub(1))
    }

    /// Posizione nel punto (x, y) dell'area.
    fn hit(&mut self, x: i32, y: i32) -> Pos {
        self.layout();
        let v = self.view();
        let x = x - self.text_x();
        let vi = self.lay[self.nella_cella(self.vis_at(y - v[1] + self.scroll), x)];
        // Sul sommario si va al titolo.
        if vi.voce > 0 && vi.voce <= self.t.lines.len() {
            return at(vi.voce - 1, 0);
        }
        at(vi.row, self.col_at(&vi, x))
    }

    fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.clamp(0, (self.doc_h - self.view()[3]).max(0));
    }

    /// Lo scorrimento segue il cursore.
    fn follow(&mut self) {
        self.layout();
        let (v, vi) = (self.view(), self.lay[self.vis_of(self.t.cur)]);
        let pad = vi.h / 2;
        if vi.y - pad < self.scroll {
            self.scroll = vi.y - pad - if vi.y == self.page_top(vi.page as usize) + self.page().2 { self.page().2 } else { 0 };
        } else if vi.y + vi.h + pad > self.scroll + v[3] {
            self.scroll = vi.y + vi.h + pad - v[3];
        }
        self.clamp_scroll();
    }

    /// Su e giù per righe a video (o per schermate) tenendo la x.
    fn vmove(&mut self, d: i32, screen: bool, extend: bool) {
        self.layout();
        let i = self.vis_of(self.t.cur);
        let v = self.lay[i];
        let x = *self.want.get_or_insert(self.x_in(&v, self.t.cur.col));
        let j = if screen {
            let step = self.view()[3] * 9 / 10;
            self.scroll += d * step;
            self.nella_cella(self.vis_at(v.y + d * step), x)
        } else {
            match self.vicina(i, d, x) {
                Some(j) => j,
                None if d < 0 => return self.t.go(at(0, 0), extend),
                None => {
                    let r = self.t.lines.len() - 1;
                    return self.t.go(at(r, chars(&self.t.lines[r])), extend);
                }
            }
        };
        let w = self.lay[j];
        let c = self.col_at(&w, x);
        self.t.go(at(w.row, c), extend);
    }

    // ---- stili

    /// Paragrafi toccati dalla selezione (o quello del cursore).
    fn block(&self) -> (usize, usize) {
        match self.t.sel() {
            Some((a, b)) => (a.row, if b.col == 0 && b.row > a.row { b.row - 1 } else { b.row }),
            None => (self.t.cur.row, self.t.cur.row),
        }
    }

    /// Cambia lo stile dei paragrafi toccati, in un passo da annullare.
    fn para(&mut self, f: impl Fn(u8) -> u8) {
        let (r0, r1) = self.block();
        let e = chars(&self.t.lines[r1]);
        self.t.restyle(at(r0, 0), at(r1, e), |p| p.tags.iter_mut().for_each(|t| *t = f(*t)));
    }

    /// Parola sotto il cursore, se ci è dentro.
    fn word(&self) -> Option<(Pos, Pos)> {
        let (c, l): (Pos, Vec<char>) = (self.t.cur, self.t.lines[self.t.cur.row].chars().collect());
        let w = |i: usize| l.get(i).is_some_and(|c| c.is_alphanumeric());
        if c.col == 0 || !w(c.col - 1) || !w(c.col) {
            return None;
        }
        let (mut a, mut b) = (c.col, c.col);
        while a > 0 && w(a - 1) {
            a -= 1;
        }
        while w(b) {
            b += 1;
        }
        Some((at(c.row, a), at(c.row, b)))
    }

    /// Sceglie la parola sul cursore (o il paragrafo intero): vero se c'era qualcosa da scegliere.
    pub fn scegli(&mut self, paragrafo: bool) -> bool {
        if self.t.focus.is_some() {
            return false;
        }
        let c = self.t.cur;
        let l: Vec<char> = self.t.lines[c.row].chars().collect();
        let (mut a, mut b) = (c.col, c.col);
        if paragrafo {
            (a, b) = (0, l.len());
        } else {
            while a > 0 && l[a - 1].is_alphanumeric() {
                a -= 1;
            }
            while b < l.len() && l[b].is_alphanumeric() {
                b += 1;
            }
        }
        if a == b {
            return false;
        }
        self.t.go(at(c.row, a), false);
        self.t.go(at(c.row, b), true);
        true
    }

    /// Segni dove si scrive: quelli della selezione o del cursore.
    pub fn attr(&self) -> Segno {
        match (self.t.side.typing, self.t.sel()) {
            (Some((k, p)), None) if p == self.t.cur => k,
            (_, Some((a, _))) => self.t.side.runs[a.row].get(a.col).copied().unwrap_or(0),
            _ => self.t.side.at(self.t.cur),
        }
    }

    /// Grassetto, corsivo o sottolineato: sulla selezione, sulla parola, o su quel che si scrive.
    fn toggle(&mut self, bit: Segno) {
        let on = self.attr() & bit == 0;
        self.restyle_chars(|k| if on { k | bit } else { k & !bit }, Some(bit));
    }

    /// Barrato, carattere, grandezza (`CORPI`) e interlinea dalle voci 100-113.
    fn act_carattere(&mut self, id: u16) {
        let k = self.attr();
        let (maschera, v) = match id {
            100 => (RUN_S, !k & RUN_S),
            104..=107 => (RUN_F | RUN_T, ((id - 104) as Segno) << 17),
            180..=199 => {
                let Some(n) = self.famiglie.get((id - 180) as usize).cloned() else { return };
                (RUN_F | RUN_T, self.t.side.tipo(&n))
            }
            101..=103 => {
                // Senza grandezza sua, si parte dai 12 punti del testo.
                let g = (k & RUN_G) >> 19;
                let ora = if g == 0 { 5 } else { g };
                (RUN_G, match id { 101 => (ora + 1).min(15), 102 => (ora - 1).max(1), _ => 0 })
            }
            _ => return self.interlinea((id - 110) as Segno),
        };
        let v = v << match id { 101..=103 => 19, _ => 0 };
        self.restyle_chars(|k| k & !maschera | v, Some(0));
    }

    /// L'interlinea vale per i paragrafi toccati, interi.
    fn interlinea(&mut self, n: Segno) {
        let (r0, r1) = self.block();
        let (cur, anchor) = (self.t.cur, self.t.anchor);
        let e = chars(&self.t.lines[r1]);
        self.t.restyle(at(r0, 0), at(r1, e), |p| p.runs.iter_mut().for_each(|k| *k = *k & !RUN_L | n << 23));
        (self.t.cur, self.t.anchor) = (cur, anchor);
        if e == 0 && r0 == r1 {
            self.t.side.typing = Some((self.attr() & !RUN_L | n << 23, cur));
        }
    }

    /// I colori del testo, dal primo che si incontra.
    pub fn colori(&self) -> Vec<u32> {
        let mut v = Vec::new();
        for &k in self.t.side.runs.iter().flatten().filter(|&&k| k & RUN_C > 0) {
            if let Some(c) = self.t.side.tinta(k).filter(|c| !v.contains(c)) {
                v.push(c);
            }
        }
        v
    }

    /// Il colore dove si scrive (o della scelta), e come cambiarlo: sulla scelta, sulla parola o su quel che si scrive.
    pub fn colore(&self) -> Option<u32> {
        self.t.side.tinta(self.attr())
    }

    pub fn dai_colore(&mut self, c: Option<u32>) {
        let n = self.t.side.colore(c);
        self.restyle_chars(|k| k & !RUN_C | n, Some(0));
    }

    fn restyle_chars(&mut self, f: impl Fn(Segno) -> Segno, typing: Option<Segno>) {
        match self.t.sel().or_else(|| self.word()) {
            Some((a, b)) => {
                let s = self.t.get(a, b);
                self.t.restyle(a, b, |p| {
                    for (k, c) in p.runs.iter_mut().zip(s.chars()) {
                        if c != '\n' {
                            *k = f(*k);
                        }
                    }
                });
            }
            None if typing.is_some() => self.t.side.typing = Some((f(self.attr()), self.t.cur)),
            None => self.t.side.typing = None,
        }
    }

    /// Elenco puntato o numerato sui paragrafi toccati; se ci sono già, lo toglie.
    fn list(&mut self, num: bool) {
        let (r0, r1) = self.block();
        let is = |l: &str| prefix(l).0 > 0 && prefix(l).1.is_some() == num;
        let all = (r0..=r1).all(|r| is(&self.t.lines[r]));
        let start = if r0 > 0 { prefix(&self.t.lines[r0 - 1]).1.filter(|_| num).unwrap_or(0) } else { 0 };
        let c = self.t.cur;
        let mut dc = 0i32;
        for (i, r) in (r0..=r1).rev().enumerate() {
            let p = prefix(&self.t.lines[r]).0;
            let rientro = " ".repeat(rientro(&self.t.lines[r]));
            let new = match (all, num) {
                (true, _) => String::new(),
                (_, true) => format!("{rientro}{}. ", start as usize + r - r0 + 1),
                _ => rientro + "• ",
            };
            if r == c.row {
                dc = chars(&new) as i32 - p as i32;
            }
            self.t.replace_range(at(r, 0), at(r, p), &new);
            if i > 0 {
                self.t.chain();
            }
        }
        self.t.go(at(c.row, (c.col as i32 + dc).max(0) as usize), false);
        self.renumber(r1 + 1);
    }

    /// Rinumera l'elenco intorno alla riga `r`: un conto per livello (un passo con quello prima).
    fn renumber(&mut self, mut r: usize) {
        let c = self.t.cur;
        let voce = |s: &Self, r: usize| s.t.lines.get(r).is_some_and(|l| prefix(l).0 > 0);
        r = r.min(self.t.lines.len() - 1);
        if !voce(self, r) {
            r = r.saturating_sub(1);
        }
        while r > 0 && voce(self, r - 1) {
            r -= 1;
        }
        let mut conti = [0u32; 8];
        while voce(self, r) {
            let (p, n) = prefix(&self.t.lines[r]);
            let spazi = rientro(&self.t.lines[r]);
            let l = (spazi / 4).min(7);
            conti[l + 1..].fill(0);
            if let Some(n) = n {
                // Il primo elenco può cominciare da dove vuole; i sottoelenchi da 1.
                let giusto = if conti[l] > 0 { conti[l] + 1 } else if l == 0 { n } else { 1 };
                conti[l] = giusto;
                if n != giusto {
                    self.t.replace_range(at(r, 0), at(r, p), &format!("{}{giusto}. ", " ".repeat(spazi)));
                    self.t.chain();
                }
            } else {
                conti[l] = 0;
            }
            r += 1;
        }
        self.t.go(c, false);
    }

    /// Tab (e Maiusc Tab) in una voce d'elenco: un livello più dentro (o più fuori).
    fn livello(&mut self, dentro: bool) {
        let c = self.t.cur;
        let spazi = rientro(&self.t.lines[c.row]);
        if dentro && spazi < 16 {
            self.t.replace_range(at(c.row, 0), at(c.row, 0), "    ");
        } else if !dentro && spazi >= 4 {
            self.t.replace_range(at(c.row, 0), at(c.row, 4), "");
        } else {
            return;
        }
        self.t.go(at(c.row, if dentro { c.col + 4 } else { c.col.saturating_sub(4) }), false);
        self.renumber(c.row);
    }

    /// Invio: negli elenchi continua (o finisce, sulla voce vuota); il resto come Testo.
    fn enter(&mut self) {
        let (c, l) = (self.t.cur, self.t.lines[self.t.cur.row].clone());
        let (p, n) = prefix(&l);
        if p == 0 || self.t.sel().is_some() || c.col < p {
            return self.t.type_str("\n");
        }
        if chars(&l) == p {
            return self.t.replace_range(at(c.row, 0), at(c.row, p), "");
        }
        let rientro = " ".repeat(rientro(&l));
        let next = n.map_or_else(|| format!("{rientro}• "), |n| format!("{rientro}{}. ", n + 1));
        self.t.type_str(&format!("\n{next}"));
        if n.is_some() {
            self.renumber(c.row + 2);
        }
    }

    /// Interruzione prima di un paragrafo nuovo nel cursore (Ctrl+Invio).
    fn split(&mut self, kind: u8) {
        self.t.type_str("\n");
        let r = self.t.cur.row;
        let e = chars(&self.t.lines[r]);
        let c = self.t.cur;
        self.t.restyle(at(r, 0), at(r, e), |p| p.tags[0] = p.tags[0] & !BREAK | kind);
        self.t.chain();
        self.t.go(c, false);
    }

    fn zoom_step(&mut self, up: bool) {
        let z = self.zoom_now();
        let n = if up { ZOOMS.iter().find(|&&s| s > z) } else { ZOOMS.iter().rev().find(|&&s| s < z) };
        self.zoom = Some(*n.unwrap_or(&z));
    }

    /// Voce del ☰, verbo, pulsante della barra o voce della struttura: se il testo è cambiato.
    pub fn act(&mut self, id: u16) -> Option<bool> {
        let c = |ch: char| K_CTRL | ch as u32;
        let key = match id {
            1 => c('z'),
            2 => c('y'),
            3 => c('x'),
            4 => c('c'),
            5 => c('v'),
            6 => c('a'),
            10 => c('f'),
            11 => c('h'),
            12 => K_F1 + 2,
            13 => (K_F1 + 2) | K_SHIFT,
            15 | 32 | haiku_testo::draw::CORREGGI => {
                let r = self.t.menu(id);
                self.follow();
                return r;
            }
            _ => 0,
        };
        if key != 0 {
            return self.t.key(key);
        }
        let (v, was) = (self.t.ver, core::mem::take(&mut self.popup));
        if self.act_nota(id) {
            return Some(self.t.ver != v);
        }
        match id {
            40..=43 => self.para(|t| t & !HEAD | (id - 40) as u8),
            44..=46 => self.toggle(1 << (id - 44)),
            47..=50 => self.para(|t| t & !(3 << 2) | ((id - 47) as u8) << 2),
            51 => self.list(false),
            52 => self.list(true),
            53 => self.restyle_chars(|k| k & RUN_N, None),
            ALTRI => self.puntini = self.btns.iter().find(|b| b.1 == ALTRI).map(|(r, _)| (r[0], self.tb_h())),
            COLORE => self.colora = Some(self.scelta.unwrap_or(self.colora_qui)),
            note::COMMENTA => self.commenta(),
            57 => self.chiedi_figura = true,
            100..=113 | 180..=199 => self.act_carattere(id),
            130..=133 => self.grafico = Some((id - 130) as u32),
            120 | 121 => self.scrivi_bordo(id - 120),
            150 => self.chiedi_link(),
            151 => self.apri_link = self.link_qui().map(String::from),
            152 => {
                self.chiedi_link();
                self.scrive = None;
                let (_, a, b) = core::mem::take(&mut self.indirizzo);
                self.t.restyle(a, b, |p| p.runs.iter_mut().for_each(|x| *x &= !RUN_K));
            }
            153 => {
                self.t.go(self.t.sel().map_or(self.t.cur, |s| s.1), false);
                if let Some(n) = self.t.side.nuovo_piedino(String::new()) {
                    self.t.type_str(&format!("{}", rich::segno_piede(n)));
                    self.scrivi_bordo(bordi::PIEDINO + n as u16);
                }
            }
            154 => {
                let prima = if self.t.cur.col > 0 { "\n" } else { "" };
                self.t.type_str(&format!("{prima}{}\n", piedi::SOMMARIO));
            }
            140..=142 => (self.t.side.foglio, self.pages, self.t.ver) = (self.t.side.foglio & 4 | (id - 140) as u8, Some(true), self.t.ver + 1),
            143 => (self.t.side.foglio, self.pages, self.t.ver) = (self.t.side.foglio ^ 4, Some(true), self.t.ver + 1),
            122 => (self.t.side.numeri, self.pages, self.t.ver) = (!self.t.side.numeri, Some(true), self.t.ver + 1),
            58 => self.nuova_tabella(),
            90..=93 => self.act_tabella(id),
            60 => self.split(PAGE),
            61 => self.split(SECT_NEXT),
            62 => self.split(SECT_CONT),
            63 => self.para(|t| t & !BREAK),
            70 => _ = self.t.posti.key(K_F1 + 8, &self.t.m),
            71 => self.pages = Some(!self.paged()),
            72 => self.zoom_step(true),
            73 => self.zoom_step(false),
            74 => self.zoom = Some(100),
            75 => self.zoom = None,
            80 => self.popup = !was,
            _ => return None,
        }
        Some(self.t.ver != v)
    }

    /// Clic in (x, y) punti dell'area; `extend` per Maiusc e trascinamento.
    fn click(&mut self, x: i32, y: i32, extend: bool) {
        self.want = None;
        self.t.side.typing = None;
        let inside = |r: &[i32; 4]| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3];
        if !extend {
            let b = self.btns.iter().rev().find(|(r, _)| inside(r)).map(|b| b.1);
            self.press_doc = false;
            if let Some(a) = b {
                self.act(a);
                return;
            }
            if core::mem::take(&mut self.popup) {
                return;
            }
        } else if self.scrive_nota() {
            return;
        }
        let v = self.view();
        if self.t.in_barra(y) && !self.press_doc {
            if !extend {
                self.t.click(x, y, false);
            }
            return;
        }
        if !extend && (x < v[0] || y < v[1]) || extend && !self.press_doc {
            return;
        }
        self.press_doc = true;
        self.t.focus = None;
        if !extend && self.clic_bordo(y) {
            return;
        }
        self.scrive = None;
        if !extend {
            self.tocca_nota(x, y);
        }
        let p = self.hit(x, y);
        self.t.go(p, extend);
    }

    /// Un messaggio della scrivania (tasto, clic, voce del ☰, misure): `None` se non lo usa,
    /// altrimenti se il testo è cambiato.
    pub fn key(&mut self, k: u32) -> Option<bool> {
        let (v, era) = (self.t.ver, (self.t.cur, self.t.anchor));
        if self.t.lato_key(k) {
            // Una riga della barra laterale: un titolo va in cima, un punto trovato in vista.
            if (self.t.cur, self.t.anchor) != era {
                self.layout();
                if self.t.anchor.is_none() {
                    self.scroll = self.lay[self.vis_of(self.t.cur)].y - self.page().2.min(GAP);
                    self.clamp_scroll();
                } else {
                    self.follow();
                }
                self.dal_lato();
            }
            return Some(self.t.ver != v);
        }
        if k & K_SYS != 0 {
            if k & SYS_TESTO == SYS_TESTO && self.tasto_nota(k) {
            } else if k & SYS_RIGA != 0 {
                self.dx = (k & 0xFFF) as i32;
            } else if k & SYS_WHEEL != 0 {
                self.scroll -= (k as u8 as i8 as i32) * 3 * self.body() * 7 / 5;
                self.clamp_scroll();
            } else if k & SYS_CERCA != 0 {
                self.t.key(k);
            } else {
                self.t.key(k);
                self.layout();
                self.follow();
            }
            return Some(false);
        }
        if k & K_MENU != 0 {
            let r = self.act(k as u16);
            if r.is_some() {
                self.follow();
            }
            return r;
        }
        if k & K_CLICK != 0 {
            self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32, k & K_SHIFT != 0);
            self.follow();
            return Some(self.t.ver != v);
        }
        let nel_margine = self.scrive.is_some();
        let used = self.press(k);
        if used && !nel_margine {
            self.follow();
        }
        used.then_some(self.t.ver != v)
    }

    fn press(&mut self, k: u32) -> bool {
        if self.tasto_bordo(k) || self.tasto_nota(k) {
            return true;
        }
        let (ctrl, shift) = (k & K_CTRL != 0, k & K_SHIFT != 0);
        let b = k & !(K_CTRL | K_SHIFT | K_ALT);
        let doc = self.t.focus.is_none();
        if !matches!(b, K_UP | K_DOWN | K_PGUP | K_PGDN) {
            self.want = None;
        }
        if core::mem::take(&mut self.popup) && b == 27 {
            return true;
        }
        let scrive = k & K_ALT == 0 && char::from_u32(b).is_some_and(|c| !c.is_control());
        if k & K_ALT == 0 && self.tasto_tabella(b, shift, ctrl, scrive) {
            return true;
        }
        let ch = char::from_u32(b).unwrap_or('\0').to_ascii_lowercase();
        let act = |s: &mut Self, id: u16| {
            s.act(id);
            true
        };
        match b {
            _ if b == K_F1 + 4 => return act(self, 70),
            _ if b == K_F1 + 11 => return act(self, if shift { 51 } else { 52 }),
            _ if b == K_F1 + 10 => return true,
            13 if k & K_ALT != 0 => return self.t.correggi(),
            13 if ctrl && doc => return act(self, if shift { 61 } else { 60 }),
            _ if ctrl && doc => match ch {
                'b' => return act(self, 44),
                'i' => return act(self, 45),
                'u' => return act(self, 46),
                'l' => return act(self, 47),
                'e' => return act(self, 48),
                'r' => return act(self, 49),
                'j' => return act(self, 50),
                'm' if k & K_ALT != 0 => return act(self, note::COMMENTA),
                'm' => return act(self, 53),
                'k' => return act(self, 150),
                'f' if k & K_ALT != 0 => return act(self, 153),
                'x' if shift => return act(self, 100),
                '>' | '.' if shift => return act(self, 101),
                '<' | ',' if shift => return act(self, 102),
                '0'..='3' => return act(self, 40 + ch as u16 - '0' as u16),
                '+' | '=' => return act(self, 72),
                '-' => return act(self, 73),
                'g' | 'd' => return true,
                _ => {}
            },
            K_UP | K_DOWN if doc && !ctrl => {
                self.vmove(if b == K_UP { -1 } else { 1 }, false, shift);
                return true;
            }
            K_PGUP | K_PGDN if doc && !ctrl => {
                self.vmove(if b == K_PGUP { -1 } else { 1 }, true, shift);
                return true;
            }
            K_HOME | K_END if doc && !ctrl => {
                self.layout();
                let v = self.lay[self.vis_of(self.t.cur)];
                let last = self.fine_pezzo(&v);
                let c = if b == K_HOME { v.a } else if last || v.b == v.a { v.b } else { v.b - 1 };
                self.t.go(at(v.row, c), shift);
                return true;
            }
            13 if doc => {
                self.enter();
                return true;
            }
            9 if doc => {
                if self.t.sel().is_none() && prefix(&self.t.lines[self.t.cur.row]).0 > 0 {
                    self.livello(!shift);
                } else if !shift {
                    self.t.type_str("    ");
                }
                return true;
            }
            8 if doc && !ctrl && self.t.sel().is_none() => {
                let c = self.t.cur;
                let p = prefix(&self.t.lines[c.row]).0;
                if p > 0 && c.col == p {
                    self.t.replace_range(at(c.row, 0), at(c.row, p), "");
                    return true;
                }
                if c.col == 0 && c.row > 0 && self.t.side.tags[c.row] & BREAK != 0 {
                    self.para(|t| t & !BREAK);
                    return true;
                }
            }
            32 if doc && !ctrl && self.t.sel().is_none() => {
                let c = self.t.cur;
                if c.col == 1 && matches!(self.t.lines[c.row].as_str(), "-" | "*") {
                    self.t.replace_range(at(c.row, 0), at(c.row, 1), "• ");
                    return true;
                }
            }
            _ => {}
        }
        // Il sommario è un paragrafo intero: non ci si scrive dentro, e si cancella in un colpo.
        if doc && self.t.sel().is_none() {
            let c = self.t.cur;
            let e = |r: usize| self.t.lines[r] == piedi::SOMMARIO;
            if b == 8 && (e(c.row) || c.col == 0 && c.row > 0 && e(c.row - 1)) {
                let r = c.row - !e(c.row) as usize;
                let a = if r + 1 < self.t.lines.len() { at(r + 1, 0) } else { at(r, 1) };
                self.t.replace_range(at(r, 0), a, "");
                return true;
            }
            if !ctrl && e(c.row) && char::from_u32(b).is_some_and(|c| !c.is_control()) {
                self.t.go(at(c.row, 1), false);
                self.t.type_str("\n");
            }
        }
        let before = self.t.cur;
        let typed = !ctrl && k & K_ALT == 0 && char::from_u32(b).is_some_and(|c| !c.is_control());
        let used = self.t.key(k).is_some();
        match self.t.side.typing {
            Some((s, _)) if typed && doc => self.t.side.typing = Some((s, self.t.cur)),
            _ if self.t.cur != before => self.t.side.typing = None,
            _ => {}
        }
        used
    }

    /// Stato per la riga in fondo: pagina, parole, scelta, stile, zoom.
    pub fn status(&mut self) -> String {
        self.layout();
        let p = self.lay.get(self.vis_of(self.t.cur)).map_or(0, |v| v.page as usize);
        let mut s = if self.paged() { format!("Pagina {} di {} · ", p + 1, self.npages) } else { String::new() };
        s += &format!("{} parole", self.t.words());
        if let Some((a, b)) = self.t.sel() {
            s += &format!(" · {} scelti", chars(&self.t.get(a, b)));
        }
        let tag = self.t.side.tags[self.t.cur.row];
        s + &format!(" · {} · {}%", draw::STYLES[(tag & HEAD) as usize], self.zoom_now())
    }
}
