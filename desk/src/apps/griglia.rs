//! Griglia: foglio di calcolo come LibreOffice Calc. Casella del nome, Σ e riga di immissione;
//! selezioni, copia e incolla coi riferimenti che si spostano, riempimento (Ctrl+D, Ctrl+R e la
//! maniglia), somma automatica, ordina, cerca, commenti sulle celle. Si salva da sola nei Documenti in xlsx
//! (un CSV resta CSV finché non ha commenti); un xlsx d'altri resta com'era. Celle e formule da haiku-office (64 righe, A-Z, 24 byte per cella).
use crate::app::{App, AppKind, Ctx, Cursor, Menu, MenuItem, Prima, Req, Sbaglio, Stato, Suggeriti, Suggerito};
use crate::apps::commenti::{self, Mossa, Nota};
use crate::apps::note_office::{da_xlsx, in_xlsx, Celle};
use crate::apps::office_files;
use crate::fs::{Fs, Id, Kind};
use crate::geom::{rgb, Color, Rect};
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::{say, tr, Lang};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui::{TextField, Vista};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use haiku_office::sheet::{Sheet, CELL_MAX};
use haiku_office::text::Error;

pub(crate) const ROWS: usize = 64;
pub(crate) const COLS: usize = 26;
const XML_CAP: usize = 512 * 1024;
pub(crate) type Grid = Sheet<ROWS, COLS>;
/// Area: prima riga, prima colonna, ultima riga, ultima colonna.
type Area = (usize, usize, usize, usize);
/// Una modifica (cella, prima, dopo): un gesto è un gruppo, che Annulla toglie in una volta.
type Change = (usize, usize, Vec<u8>, Vec<u8>);
/// Un passo di Annulla: le celle, e i commenti prima e dopo se sono cambiati.
type Passo = (Vec<Change>, Option<(Celle, Celle)>);
/// Celle copiate da qui: testo negli appunti, origine, larghezza, contenuti, e tagliandole i loro commenti.
type Copied = (String, (usize, usize), usize, Vec<Vec<u8>>, Celle);

// Voci dei menu: fuori dai numeri del sistema (1-52, 900-999).
const NEW: u16 = 1200;
const XLSX: u16 = 1201;
const UNDO: u16 = 1202;
const REDO: u16 = 1203;
const CUT: u16 = 1204;
const COPY: u16 = 1205;
const PASTE: u16 = 1206;
const CLEAR: u16 = 1207;
const ALL: u16 = 1208;
const DOWN: u16 = 1209;
const RIGHT: u16 = 1210;
const EDIT: u16 = 1211;
const SUM: u16 = 1212;
const ASC: u16 = 1213;
const DESC: u16 = 1214;
const FIND: u16 = 1215;
const NEXT: u16 = 1216;
const PREV: u16 = 1217;
/// Corregge la formula della cella (`rimedio`), Alt+Invio.
const FIX: u16 = 1218;
const COMMENTA: u16 = 1219;
/// Va al commento dopo.
const PROSSIMO: u16 = 1220;
const RISOLVI: u16 = 1221;
/// I suggerimenti (`finisci`), l'ultimo gruppo di voci.
const SUGG: u16 = 1300;

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Cells,
    /// Maniglia di riempimento, fin qui.
    Fill((usize, usize)),
    /// Riferimento scritto nella formula col mouse: prima cella e ultima.
    Ref((usize, usize), (usize, usize)),
    /// Testo scelto nella vista senza cursore, appena toccata.
    Testo,
}

pub struct Griglia {
    pub file: Option<Id>,
    pub sheet: Grid,
    /// Cella attiva (riga, colonna) e ancora: la selezione è il rettangolo tra le due.
    pub cur: (usize, usize),
    anchor: (usize, usize),
    top: usize,
    left: usize,
    /// Righe e colonne intere in vista.
    vis: (usize, usize),
    /// Colonna da cui è partito Tab: Invio ci torna, una riga sotto (come Calc).
    tab_col: Option<usize>,
    /// Dall'ultimo disegno: tabella con le intestazioni, celle, riga di immissione, Σ, maniglia, cella.
    area: Rect,
    cells: Rect,
    bar: Rect,
    sum_btn: Rect,
    handle: Rect,
    cell: (i32, i32),
    /// Cella in modifica; `caret`: le frecce restano nel testo (F2, doppio clic), se no la chiudono.
    edit: Option<TextField>,
    /// L'errore della cella scelta e il suo rimedio (`rimedio`).
    errore: Option<(String, Option<String>)>,
    caret: bool,
    /// Il testo in modifica si vede due volte, nella cella (0) e nella riga in alto (1); il cursore sta in `dove`.
    viste: [Rc<RefCell<Vista>>; 2],
    dove: usize,
    /// Dov'è il cursore dopo un riferimento scritto col mouse: un altro clic lo sostituisce.
    refpos: Option<usize>,
    find: Option<(TextField, Option<(usize, usize)>)>,
    drag: Drag,
    undo: Vec<Passo>,
    redo: Vec<Passo>,
    batch: Vec<Change>,
    /// I commenti, e com'erano prima del gesto che li sta cambiando.
    commenti: Celle,
    prima: Option<Celle>,
    /// La nota aperta, e la sua cella.
    nota: Option<((usize, usize), Nota)>,
    copied: Option<Copied>,
    pub dirty: bool,
    import_failed: bool,
    /// Il file è un xlsx come lo scrive Griglia: si salva al suo posto.
    own: bool,
    /// Come si chiama finché non ha un file.
    nome: &'static str,
    note: String,
    stat: String,
    /// Somma e media della selezione, ricalcolate solo se cambia la selezione o il foglio.
    ver: u32,
    sums: (Area, u32, String),
}

/// I modelli, nell'ordine di `App::modelli`: le celle di ogni riga divise da «|», coi conti già fatti.
fn modelli() -> [&'static str; 3] {
    [
        say(
            "Voce|Previsto|Speso|Resta\nCasa|700|700|=B2-C2\nSpesa|400|312.5|=B3-C3\nTrasporti|80|64|=B4-C4\nBollette|150|138.2|=B5-C5\nSalute|60|0|=B6-C6\nSvago|120|95|=B7-C7\nAltro|90|41|=B8-C8\n\nTotale|=SUM(B2:B8)|=SUM(C2:C8)|=B10-C10",
            "Item|Planned|Spent|Left\nHome|700|700|=B2-C2\nGroceries|400|312.5|=B3-C3\nTransport|80|64|=B4-C4\nBills|150|138.2|=B5-C5\nHealth|60|0|=B6-C6\nLeisure|120|95|=B7-C7\nOther|90|41|=B8-C8\n\nTotal|=SUM(B2:B8)|=SUM(C2:C8)|=B10-C10",
        ),
        say(
            "Voce|Quantità|Prezzo|Importo\nPrimo lavoro|1|500|=B2*C2\nOre in più|8|35|=B3*C3\nMateriale|2|60|=B4*C4\nTrasporto|1|45|=B5*C5\n\nImponibile|||=SUM(D2:D5)\nIVA al|22||=D7*B8/100\nTotale|||=D7+D8",
            "Item|Quantity|Price|Amount\nMain job|1|500|=B2*C2\nExtra hours|8|35|=B3*C3\nMaterials|2|60|=B4*C4\nDelivery|1|45|=B5*C5\n\nSubtotal|||=SUM(D2:D5)\nVAT at|22||=D7*B8/100\nTotal|||=D7+D8",
        ),
        say(
            "Giorno|Entrata|Uscita|Pausa|Ore\nLunedì|9|18|1|=C2-B2-D2\nMartedì|9|18|1|=C3-B3-D3\nMercoledì|9|18|1|=C4-B4-D4\nGiovedì|9|18|1|=C5-B5-D5\nVenerdì|9|17.5|0.5|=C6-B6-D6\n\nTotale||||=SUM(E2:E6)",
            "Day|In|Out|Break|Hours\nMonday|9|18|1|=C2-B2-D2\nTuesday|9|18|1|=C3-B3-D3\nWednesday|9|18|1|=C4-B4-D4\nThursday|9|18|1|=C5-B5-D5\nFriday|9|17.5|0.5|=C6-B6-D6\n\nTotal||||=SUM(E2:E6)",
        ),
    ]
}

pub(crate) fn read(sheet: &mut Grid, name: &str, data: &[u8]) -> Result<(), Error> {
    if name.to_ascii_lowercase().ends_with(".xlsx") {
        let mut xml = vec![0; XML_CAP];
        let mut shared = vec![0; XML_CAP];
        sheet.read_xlsx(data, &mut xml, &mut shared)?;
        for r in 0..ROWS {
            for c in 0..COLS { core::str::from_utf8(sheet.get(r, c)).map_err(|_| Error::Corrupt)?; }
        }
        Ok(())
    } else if name.to_ascii_lowercase().ends_with(".csv") {
        let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
        core::str::from_utf8(data).map_err(|_| Error::Corrupt)?;
        sheet.load_csv(data)
    } else {
        Err(Error::Corrupt)
    }
}

fn write(sheet: &Grid, xlsx: bool) -> Result<Vec<u8>, Error> {
    let mut out = vec![0; if xlsx { XML_CAP + 16 * 1024 } else { ROWS * COLS * (2 * CELL_MAX + 3) }];
    let n = if xlsx {
        sheet.write_xlsx(&mut vec![0; XML_CAP], &mut out)?
    } else {
        sheet.write_csv(&mut out)?
    };
    out.truncate(n);
    Ok(out)
}

/// Il foglio coi suoi commenti, in xlsx.
fn pacco(sheet: &Grid, commenti: &Celle) -> Option<Vec<u8>> {
    in_xlsx(write(sheet, true).ok()?, commenti)
}

fn it() -> bool {
    crate::lang::get() == Lang::It
}

fn name_of(r: usize, c: usize) -> String {
    format!("{}{}", (b'A' + c as u8) as char, r + 1)
}

fn range_of((r0, c0, r1, c1): Area) -> String {
    if (r0, c0) == (r1, c1) { name_of(r0, c0) } else { format!("{}:{}", name_of(r0, c0), name_of(r1, c1)) }
}

/// Numero come lo mostra Calc: fino a 6 decimali senza zeri in fondo, con la virgola in italiano
/// (a interi: la precisione di `format!` costa codice nel kernel).
fn fmt(v: f64, it: bool) -> String {
    let m = (v.abs() * 1e6 + 0.5) as u64;
    let mut s = if v.abs() >= 1e12 { format!("{v}") } else { format!("{}{}", if v < 0.0 && m > 0 { "-" } else { "" }, m / 1_000_000) };
    if v.abs() < 1e12 && !m.is_multiple_of(1_000_000) {
        s = format!("{s}.{}", format!("{:06}", m % 1_000_000).trim_end_matches('0'));
    }
    if it { s.replace('.', ",") } else { s }
}

/// Nomi delle funzioni: quelli del motore (e dei file) e quelli di Calc in italiano.
const FN: [(&str, &str); 4] = [("SUM", "SOMMA"), ("AVERAGE", "MEDIA"), ("COUNT", "CONTA.NUMERI"), ("IF", "SE")];
/// Che cosa fanno, nello stesso ordine.
const FA: [(&str, &str); 4] = [("somma le celle", "adds the cells"), ("la media delle celle", "average of the cells"), ("quanti numeri ci sono", "how many numbers"), ("se è vero, se no", "if true, otherwise")];

/// Quante lettere cambiano fra due nomi.
fn distanza(a: &[u8], b: &[u8]) -> usize {
    let mut riga: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut su = core::mem::replace(&mut riga[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let v = (su + (x != y) as usize).min(riga[j] + 1).min(riga[j + 1] + 1);
            su = core::mem::replace(&mut riga[j + 1], v);
        }
    }
    riga[b.len()]
}

/// Una formula che non torna, coi nomi di funzione più vicini e le parentesi pari.
fn raddrizza(s: &str) -> String {
    let nomi = || FN.iter().map(|n| if it() { n.1 } else { n.0 }).chain(["MIN", "MAX"]);
    let (mut o, mut rest) = (String::new(), s);
    while let Some(ch) = rest.chars().next() {
        let n = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).unwrap_or(rest.len());
        let (w, dopo) = rest.split_at(n.max(ch.len_utf8()));
        let vicino = nomi().map(|n| (distanza(w.as_bytes(), n.as_bytes()), n)).min().filter(|v| dopo.starts_with('(') && v.0 <= 2 && v.0 < w.len());
        o.push_str(vicino.map_or(w, |v| v.1));
        rest = dopo;
    }
    let (a, c) = (o.matches('(').count(), o.matches(')').count());
    (c..a).for_each(|_| o.push(')'));
    (a..c).for_each(|_| if o.ends_with(')') { o.pop(); });
    o
}

/// Formula dalla forma del motore a quella italiana (`to_it`) o ritorno: nomi, «;» e virgola.
fn swap(f: &str, to_it: bool) -> String {
    let mut o = String::new();
    let mut rest = f;
    while let Some(ch) = rest.chars().next() {
        if ch.is_ascii_alphabetic() {
            let n = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '$')).unwrap_or(rest.len());
            let w = &rest[..n];
            o.push_str(FN.iter().find(|p| w == if to_it { p.0 } else { p.1 }).map_or(w, |p| if to_it { p.1 } else { p.0 }));
            rest = &rest[n..];
            continue;
        }
        o.push(match (ch, to_it) {
            (',', true) => ';',
            ('.', true) => ',',
            (';', false) => ',',
            (',', false) => '.',
            _ => ch,
        });
        rest = &rest[ch.len_utf8()..];
    }
    o
}

/// Contenuto come si scrive (riga di immissione): in italiano =SOMMA(B2:B5;1,5) e 3,5.
fn local(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    match s.strip_prefix('=') {
        _ if !it() => s.into_owned(),
        Some(f) => format!("={}", swap(f, true)),
        None if s.trim().parse::<f64>().is_ok() => s.replace('.', ","),
        None => s.into_owned(),
    }
}

/// Quel che si è scritto, come lo legge il motore: formula in maiuscolo coi nomi inglesi, 3,5 → 3.5.
fn norm(s: &str) -> String {
    let t = s.trim();
    if let Some(f) = t.strip_prefix('=') {
        let f = f.to_ascii_uppercase();
        return format!("={}", if it() { swap(&f, false) } else { f });
    }
    let d = t.replacen(',', ".", 1);
    if it() && t.matches(',').count() == 1 && !t.contains('.') && d.parse::<f64>().is_ok() { d } else { t.into() }
}

/// Formula coi riferimenti spostati di (dr, dc), come quando Calc copia; `$` li tiene fermi.
/// Un riferimento che esce dal foglio diventa #REF!.
fn shift(s: &[u8], dr: isize, dc: isize) -> Vec<u8> {
    if s.first() != Some(&b'=') || (dr, dc) == (0, 0) { return s.to_vec(); }
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let mut o = Vec::with_capacity(s.len() + 2);
    let mut i = 0;
    while i < s.len() {
        let fc = at(i) == b'$';
        let j = i + fc as usize;
        let fr = at(j + 1) == b'$';
        let mut e = j + 1 + fr as usize;
        if !(at(j).is_ascii_uppercase() && at(e).is_ascii_digit() && (i == 0 || !s[i - 1].is_ascii_alphanumeric())) {
            o.push(s[i]);
            i += 1;
            continue;
        }
        let mut row = 0usize;
        while at(e).is_ascii_digit() {
            row = row.saturating_mul(10).saturating_add((at(e) - b'0') as usize);
            e += 1;
        }
        let c = (at(j) - b'A') as isize + if fc { 0 } else { dc };
        let r = row as isize - 1 + if fr { 0 } else { dr };
        if row > 0 && (0..COLS as isize).contains(&c) && (0..ROWS as isize).contains(&r) {
            o.extend_from_slice(format!("{}{}{}{}", if fc { "$" } else { "" }, (b'A' + c as u8) as char, if fr { "$" } else { "" }, r + 1).as_bytes());
        } else {
            o.extend_from_slice(b"#REF!");
        }
        i = e;
    }
    o
}

/// I riferimenti di una formula col loro colore, lo stesso nel testo e nella tabella; ripetuto, resta quello.
fn tinti(s: &str, th: &crate::theme::Theme) -> Vec<(Area, usize, usize, Color)> {
    let mut viste: Vec<Area> = Vec::new();
    let tinte = [th.accent, th.green, th.red, rgb(if th.dark { 0xB68CFF } else { 0x6A45D0 })];
    let r = if s.starts_with('=') { refs(s) } else { Vec::new() };
    r.into_iter().map(|(a, da, z)| {
        let k = viste.iter().position(|v| *v == a).unwrap_or_else(|| { viste.push(a); viste.len() - 1 });
        (a, da, z, tinte[k % 4])
    }).collect()
}

/// Come li vuole un campo: in caratteri.
fn colora(s: &str, th: &crate::theme::Theme) -> Vec<(usize, usize, Color)> {
    let n = |b: usize| s[..b].chars().count();
    tinti(s, th).into_iter().map(|(_, a, z, c)| (n(a), n(z), c)).collect()
}

/// Celle e intervalli citati in una formula, per vederli mentre si scrive (come Calc).
fn refs(s: &str) -> Vec<(Area, usize, usize)> {
    let b = s.as_bytes();
    let at = |k: usize| b.get(k).map_or(0, u8::to_ascii_uppercase);
    let one = |mut i: usize| -> Option<(usize, usize, usize)> {
        if i > 0 && b[i - 1].is_ascii_alphanumeric() { return None; }
        i += (at(i) == b'$') as usize;
        let c = at(i).wrapping_sub(b'A') as usize;
        i += 1 + (at(i + 1) == b'$') as usize;
        let (s0, mut r) = (i, 0usize);
        while at(i).is_ascii_digit() {
            r = r.saturating_mul(10).saturating_add((at(i) - b'0') as usize);
            i += 1;
        }
        (c < COLS && i > s0 && (1..=ROWS).contains(&r)).then(|| (r - 1, c, i))
    };
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let Some((r, c, mut e)) = one(i) else {
            i += 1;
            continue;
        };
        let (mut a, da) = ((r, c, r, c), i);
        if let Some((r2, c2, e2)) = (at(e) == b':').then(|| one(e + 1)).flatten() { (a, e) = ((r.min(r2), c.min(c2), r.max(r2), c.max(c2)), e2); }
        out.push((a, da, e));
        i = e;
    }
    out
}

/// Testo raw centrato (lettere e numeri delle intestazioni, che non si traducono).
fn mid(p: &mut Painter, r: Rect, size: i32, s: &str, c: u32, wt: Weight) {
    let w = p.width_raw(size, s, Face::Ui, wt);
    p.text_raw(r.x + (r.w - w) / 2, r.y + (r.h - size * 5 / 4) / 2, size, s, c, Face::Ui, wt);
}

impl Griglia {
    pub fn new(fs: &Fs, file: Option<Id>) -> Self {
        let mut sheet = Sheet::new();
        let (mut commenti, mut own) = (Celle::new(), false);
        let err = file.and_then(|id| {
            let Some(n) = fs.get(id) else { return Some(Error::Corrupt) };
            match &n.kind {
                Kind::Office(b) => {
                    let e = read(&mut sheet, &n.name, b).err();
                    if e.is_none() && n.name.to_ascii_lowercase().ends_with(".xlsx") {
                        commenti = da_xlsx(b);
                        own = pacco(&sheet, &commenti).as_ref() == Some(b);
                    }
                    e
                }
                Kind::Text(s) | Kind::Code(s) => read(&mut sheet, &n.name, s.as_bytes()).err(),
                _ => Some(Error::Corrupt),
            }
        });
        let note = if err.is_some() {
            say("Griglia non riesce ad aprirlo: legge fino a 64 righe e 26 colonne, 24 caratteri per cella. L'originale non cambia.", "Griglia can't open it: it reads up to 64 rows and 26 columns, 24 characters per cell. The original doesn't change.")
        } else {
            ""
        };
        Self {
            file,
            sheet: if err.is_some() { Sheet::new() } else { sheet },
            cur: (0, 0),
            anchor: (0, 0),
            top: 0,
            left: 0,
            vis: (1, 1),
            tab_col: None,
            area: Rect::default(),
            cells: Rect::default(),
            bar: Rect::default(),
            sum_btn: Rect::default(),
            handle: Rect::default(),
            cell: (1, 1),
            edit: None,
            errore: None,
            caret: false,
            viste: Default::default(),
            dove: 0,
            refpos: None,
            find: None,
            drag: Drag::None,
            undo: Vec::new(),
            redo: Vec::new(),
            batch: Vec::new(),
            commenti,
            prima: None,
            nota: None,
            copied: None,
            dirty: false,
            own,
            import_failed: err.is_some(),
            nome: "Senza titolo",
            note: note.into(),
            stat: String::new(),
            ver: 0,
            sums: ((0, 0, 0, 0), u32::MAX, String::new()),
        }
    }

    fn sel(&self) -> Area {
        let ((a, b), (c, d)) = (self.anchor, self.cur);
        (a.min(c), b.min(d), a.max(c), b.max(d))
    }

    fn go(&mut self, r: usize, c: usize, extend: bool) {
        self.cur = (r.min(ROWS - 1), c.min(COLS - 1));
        if !extend { self.anchor = self.cur; }
        self.follow();
    }

    fn follow(&mut self) {
        let (r, c) = self.cur;
        self.top = self.top.min(r).max((r + 1).saturating_sub(self.vis.0));
        self.left = self.left.min(c).max((c + 1).saturating_sub(self.vis.1));
    }

    /// Rettangolo dell'area sullo schermo (anche fuori vista: lo taglia il disegno).
    fn span(&self, (r0, c0, r1, c1): Area) -> Rect {
        let (cw, rh) = self.cell;
        let x = self.cells.x + (c0 as i32 - self.left as i32) * cw;
        let y = self.cells.y + (r0 as i32 - self.top as i32) * rh;
        Rect::new(x, y, (c1 - c0 + 1) as i32 * cw, (r1 - r0 + 1) as i32 * rh)
    }

    /// Cella sotto il punto, anche fuori dalla tabella (il trascinamento scorre).
    fn near(&self, x: i32, y: i32) -> (usize, usize) {
        let (cw, rh) = self.cell;
        let r = self.top as i32 + (y - self.cells.y).div_euclid(rh);
        let c = self.left as i32 + (x - self.cells.x).div_euclid(cw);
        (r.clamp(0, ROWS as i32 - 1) as usize, c.clamp(0, COLS as i32 - 1) as usize)
    }

    /// Ultima riga e ultima colonna usate.
    fn used(&self) -> (usize, usize) {
        let mut u = (0, 0);
        for r in 0..ROWS {
            for c in 0..COLS {
                if !self.sheet.get(r, c).is_empty() { u = (u.0.max(r), u.1.max(c)); }
            }
        }
        u
    }

    /// Testo mostrato nella cella e com'è: 0 testo (a sinistra), 1 numero, 2 errore (a destra).
    fn shown(&self, r: usize, c: usize) -> (String, u8) {
        let raw = self.sheet.get(r, c);
        match self.sheet.value(r, c) {
            Some(v) => (fmt(v, it()), 1),
            None if raw.first() == Some(&b'=') => (self.sheet.short(r, c).unwrap_or("#ERR!").into(), 2),
            None => (String::from_utf8_lossy(raw).into_owned(), 0),
        }
    }

    /// L'errore della cella scelta, e la formula raddrizzata se così dà un numero.
    fn rimedio(&mut self) -> Option<(String, Option<String>)> {
        let (r, c) = self.cur;
        let m = crate::lang::tr(self.sheet.error(r, c)?.message());
        let era = self.sheet.get(r, c).to_vec();
        let t = raddrizza(&local(&era));
        let va = self.sheet.set(r, c, norm(&t).as_bytes()).is_ok() && self.sheet.value(r, c).is_some();
        let _ = self.sheet.set(r, c, &era);
        // Col rimedio accanto basta dire che cos'è.
        Some(if va { (m.split(':').next().unwrap_or(m).into(), Some(t)) } else { (m.into(), None) })
    }

    /// Ctrl+freccia: fino in fondo al blocco pieno, o alla prossima cella piena, o al bordo.
    fn edge(&self, k: Key) -> (usize, usize) {
        let (dr, dc): (isize, isize) = match k {
            Key::Up => (-1, 0),
            Key::Down => (1, 0),
            Key::Left => (0, -1),
            _ => (0, 1),
        };
        let step = |(r, c): (usize, usize)| Some((r.checked_add_signed(dr).filter(|&r| r < ROWS)?, c.checked_add_signed(dc).filter(|&c| c < COLS)?));
        let full = |(r, c): (usize, usize)| !self.sheet.get(r, c).is_empty();
        let mut p = self.cur;
        let Some(n) = step(p) else { return p };
        if full(p) && full(n) {
            while let Some(n) = step(p).filter(|&n| full(n)) { p = n; }
        } else {
            p = n;
            while !full(p) {
                let Some(n) = step(p) else { break };
                p = n;
            }
        }
        p
    }

    fn put(&mut self, r: usize, c: usize, new: &[u8]) {
        let old = self.sheet.get(r, c).to_vec();
        if old == new { return; }
        if self.sheet.set(r, c, new).is_err() {
            self.note = say("Una cella tiene al massimo 24 caratteri.", "A cell holds at most 24 characters.").into();
            return;
        }
        self.batch.push((r, c, old, new.to_vec()));
    }

    /// Chiude il gesto: un passo da annullare.
    fn done(&mut self) {
        let note = self.prima.take().filter(|p| *p != self.commenti).map(|p| (p, self.commenti.clone()));
        if self.batch.is_empty() && note.is_none() { return; }
        self.undo.push((core::mem::take(&mut self.batch), note));
        if self.undo.len() > 100 { self.undo.remove(0); }
        self.redo.clear();
        self.dirty = true;
        self.ver += 1;
    }

    fn undo_redo(&mut self, redo: bool) {
        let Some(b) = (if redo { self.redo.pop() } else { self.undo.pop() }) else { return };
        if redo {
            for (r, c, _, new) in &b.0 { let _ = self.sheet.set(*r, *c, new); }
        } else {
            for (r, c, old, _) in b.0.iter().rev() { let _ = self.sheet.set(*r, *c, old); }
        }
        // Va dove qualcosa è cambiato: la prima cella, o il commento.
        let mut dove = b.0.first().map(|b| (b.0, b.1));
        if let Some((prima, dopo)) = &b.1 {
            let k = prima.iter().find(|x| dopo.get(x.0) != Some(x.1)).or_else(|| dopo.iter().find(|x| prima.get(x.0) != Some(x.1)));
            dove = dove.or(k.map(|k| *k.0));
            self.commenti.clone_from(if redo { dopo } else { prima });
        }
        if let Some((r, c)) = dove { self.go(r, c, false); }
        if redo { self.undo.push(b) } else { self.redo.push(b) }
        self.dirty = true;
        self.ver += 1;
    }

    /// I commenti, per cambiarli dentro un gesto (`done`).
    fn cambia_note(&mut self) -> &mut Celle {
        self.prima.get_or_insert_with(|| self.commenti.clone());
        &mut self.commenti
    }

    /// Chiude la nota; quel che si stava scrivendo resta.
    fn lascia_nota(&mut self) {
        if let Some(v) = self.nota.as_mut().and_then(|n| n.1.lascia()) { self.nota_fa(Mossa::Frase(v)); }
    }

    fn nota_fa(&mut self, m: Mossa) {
        let Some(k) = self.nota.as_ref().map(|n| n.0) else { return };
        match m {
            Mossa::Niente => return,
            Mossa::Frase(v) => self.cambia_note().entry(k).or_default().push(v),
            Mossa::Risolvi => _ = self.cambia_note().remove(&k),
        }
        self.done();
    }

    /// Commenta la cella, o risponde al commento che c'è.
    fn commenta(&mut self, cx: &Ctx) {
        self.lascia_nota();
        self.anchor = self.cur;
        self.follow();
        self.nota = Some((self.cur, Nota::apri(cx, !self.commenti.contains_key(&self.cur), true)));
    }

    /// Va al commento dopo la cella scelta, e dopo l'ultimo al primo.
    fn prossimo(&mut self, cx: &Ctx) {
        let (r, c) = self.cur;
        let Some(&k) = self.commenti.range((r, c + 1)..).next().or(self.commenti.first_key_value()).map(|x| x.0) else { return };
        self.lascia_nota();
        self.go(k.0, k.1, false);
        self.nota = Some((k, Nota::apri(cx, false, false)));
    }

    fn begin(&mut self, keep: bool) {
        if self.import_failed || self.edit.is_some() { return; }
        let mut e = if keep { TextField::new(&local(self.sheet.get(self.cur.0, self.cur.1))) } else { TextField::default() };
        self.viste[0].take();
        e.vista = self.viste[0].clone();
        self.edit = Some(e);
        (self.caret, self.dove) = (keep, 0);
        self.refpos = None;
    }

    /// Scrive la cella in modifica. Falso se non ci sta: la modifica resta aperta.
    fn commit(&mut self) -> bool {
        let Some(e) = self.edit.take() else { return true };
        let t = norm(&e.text);
        self.note.clear();
        if t.len() > CELL_MAX {
            self.note = say("Una cella tiene al massimo 24 caratteri.", "A cell holds at most 24 characters.").into();
            self.edit = Some(e);
            return false;
        }
        self.put(self.cur.0, self.cur.1, t.as_bytes());
        self.done();
        true
    }

    /// Il cursore passa alla vista `k` (la cella o la riga in alto), dove si è toccato.
    fn scrivi_in(&mut self, k: usize, x: i32, y: i32, clicks: u8, m: Mods) {
        self.begin(true);
        let Some(e) = &mut self.edit else { return };
        e.vista = self.viste[k].clone();
        e.premi(x, y, m.shift, clicks);
        (self.caret, self.dove, self.drag) = (true, k, Drag::Testo);
    }

    /// Un clic su una cella qui scrive il suo nome? In una formula, dopo un operatore.
    fn vuole_rif(&self) -> bool {
        let Some(e) = self.edit.as_ref().filter(|e| e.text.starts_with('=') && e.scelta().is_none()) else { return false };
        let v: Vec<char> = e.text.chars().collect();
        self.refpos == Some(e.cur) || e.cur > 0 && "=(+-*/;,:<>".contains(v[e.cur - 1]) && v.get(e.cur).is_none_or(|c| !c.is_alphanumeric() && *c != '(')
    }

    /// Scrive il riferimento al cursore, al posto di quello appena messo: un passo solo di Annulla.
    fn rif(&mut self, a: Area) {
        let Some(e) = &mut self.edit else { return };
        if self.refpos == Some(e.cur) {
            if let Some((t, c)) = e.passo(false) { (e.text, e.cur) = (t, c); }
        }
        e.incolla(&range_of(a));
        self.refpos = Some(e.cur);
    }

    /// Che cosa può finire quello che si scrive in fondo alla cella: quante lettere se ne vanno, e per ognuno come si
    /// legge, che cosa fa, che cosa si scrive. In una formula le funzioni, se no i testi già scritti nella colonna.
    fn finisci(&self) -> (usize, Vec<[String; 3]>) {
        let Some(e) = self.edit.as_ref().filter(|e| e.scelta().is_none() && e.cur == e.text.chars().count()) else { return Default::default() };
        let q = if e.text.starts_with('=') { &e.text[e.text.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '.').len()..] } else { &e.text };
        let (basso, mut v) = (q.to_lowercase(), Vec::new());
        if e.text.starts_with('=') {
            if !q.is_empty() && self.vuole_nome(e.text.len() - q.len()) {
                v.extend(FN.iter().zip(FA).map(|(f, fa)| (if it() { f.1 } else { f.0 }, crate::lang::say(fa.0, fa.1))).filter(|f| f.0.to_lowercase().starts_with(&basso)).map(|(f, fa)| [f.into(), fa.into(), format!("{f}(")]));
            }
        } else if q.chars().count() > 1 {
            let (r, c) = self.cur;
            for d in 1..ROWS {
                for r in [r.checked_sub(d), Some(r + d).filter(|&r| r < ROWS)].into_iter().flatten() {
                    let t = local(self.sheet.get(r, c));
                    if t.to_lowercase().starts_with(&basso) && t.len() > q.len() && !t.starts_with('=') && t.trim().replace(',', ".").parse::<f64>().is_err() && v.len() < 6 && !v.iter().any(|x| x[0] == t) {
                        v.push([t.clone(), String::new(), t]);
                    }
                }
            }
        }
        (q.chars().count(), v)
    }

    /// Alla lettera `k` della formula può cominciare una funzione: dopo l'uguale, un operatore o una parentesi.
    fn vuole_nome(&self, k: usize) -> bool {
        self.edit.as_ref().is_some_and(|e| e.text[..k].ends_with(|c| "=(+-*/;,:<> ".contains(c)))
    }

    fn copy(&mut self, cx: &mut Ctx) {
        let (r0, c0, r1, c1) = self.sel();
        let (mut text, mut cells) = (String::new(), Vec::new());
        for r in r0..=r1 {
            if r > r0 { text.push('\n'); }
            for c in c0..=c1 {
                if c > c0 { text.push('\t'); }
                text.push_str(&self.shown(r, c).0);
                cells.push(self.sheet.get(r, c).to_vec());
            }
        }
        cx.clip.clone_from(&text);
        self.copied = Some((text, (r0, c0), c1 - c0 + 1, cells, Celle::new()));
    }

    /// Celle copiate da qui (coi riferimenti spostati), o testo d'altre app a schede e righe.
    fn paste(&mut self, clip: &str) {
        let (r0, c0, ..) = self.sel();
        let mut end = (r0, c0);
        // I commenti seguono le celle tagliate, una volta sola; quelle copiate no.
        let own = self.copied.as_mut().filter(|k| k.0 == clip).map(|k| (k.1, k.2, k.3.clone(), core::mem::take(&mut k.4)));
        let cells: Vec<((usize, usize), Vec<u8>)> = match own {
            Some((at, w, raw, note)) => {
                for ((r, c), v) in note {
                    let k = (r - at.0 + r0, c - at.1 + c0);
                    if k.0 < ROWS && k.1 < COLS { self.cambia_note().insert(k, v); }
                }
                raw.into_iter().enumerate().map(|(k, s)| ((r0 + k / w, c0 + k % w), shift(&s, r0 as isize - at.0 as isize, c0 as isize - at.1 as isize))).collect()
            }
            // Un segno invisibile non è di un foglio, e l'xlsx non lo tiene.
            None => clip.replace(|c: char| c.is_control() && c != '\n' && c != '\t', "").lines().enumerate().flat_map(|(i, l)| l.split('\t').enumerate().map(move |(j, s)| ((r0 + i, c0 + j), norm(s).into_bytes())).collect::<Vec<_>>()).collect(),
        };
        for ((r, c), s) in cells {
            if r < ROWS && c < COLS {
                self.put(r, c, &s);
                end = (end.0.max(r), end.1.max(c));
            }
        }
        self.done();
        self.anchor = (r0, c0);
        self.go(end.0, end.1, true);
    }

    fn clear(&mut self) {
        let (r0, c0, r1, c1) = self.sel();
        for r in r0..=r1 {
            for c in c0..=c1 { self.put(r, c, b""); }
        }
        self.done();
    }

    /// Riempie l'area dalle prime `n` righe (o colonne): numeri scritti a mano in serie, se
    /// `series` (la maniglia, come Calc: una cella sola conta di 1 in 1), il resto copiato coi
    /// riferimenti spostati (Ctrl+D, Ctrl+R).
    fn fill(&mut self, (r0, c0, r1, c1): Area, down: bool, n: usize, series: bool) {
        let len = if down { r1 - r0 + 1 } else { c1 - c0 + 1 };
        for line in if down { c0..=c1 } else { r0..=r1 } {
            let at = |k: usize| if down { (r0 + k, line) } else { (line, c0 + k) };
            let nums: Option<Vec<f64>> = (0..n)
                .map(|k| {
                    let (r, c) = at(k);
                    (series && self.sheet.get(r, c).first() != Some(&b'=')).then(|| self.sheet.value(r, c)).flatten()
                })
                .collect();
            for k in n..len {
                let (r, c) = at(k);
                let new = match &nums {
                    Some(v) => {
                        let step = if n > 1 { (v[n - 1] - v[0]) / (n - 1) as f64 } else { 1.0 };
                        fmt(v[0] + step * k as f64, false).into_bytes()
                    }
                    None => {
                        let (sr, sc) = at(k % n);
                        shift(self.sheet.get(sr, sc), r as isize - sr as isize, c as isize - sc as isize)
                    }
                };
                self.put(r, c, &new);
            }
        }
        self.done();
    }

    /// Somma automatica: con più celle scelte, la somma sotto ogni colonna; con una, la formula
    /// sui numeri sopra (o a sinistra) da confermare con Invio, come Calc.
    fn autosum(&mut self) {
        let (r0, c0, r1, c1) = self.sel();
        if (r0, c0) != (r1, c1) {
            if r1 + 1 >= ROWS { return; }
            for c in c0..=c1 {
                self.put(r1 + 1, c, format!("=SUM({})", range_of((r0, c, r1, c))).as_bytes());
            }
            self.done();
            self.anchor = (r1 + 1, c0);
            self.go(r1 + 1, c1, true);
            return;
        }
        let num = |r: usize, c: usize| self.sheet.value(r, c).is_some();
        let (r, c) = self.cur;
        let found = if r > 0 && num(r - 1, c) {
            let a = (0..r).rev().take_while(|&a| num(a, c)).last().unwrap_or(r - 1);
            Some((a, c, r - 1, c))
        } else if c > 0 && num(r, c - 1) {
            let a = (0..c).rev().take_while(|&a| num(r, a)).last().unwrap_or(c - 1);
            Some((r, a, r, c - 1))
        } else {
            None
        };
        let f = format!("=SUM({})", found.map_or(String::new(), range_of));
        self.edit = None;
        self.begin(false);
        if let Some(e) = &mut self.edit {
            e.set(&local(f.as_bytes()));
            if found.is_none() { e.cur -= 1; }
        }
        self.caret = true;
    }

    /// Ordina le righe scelte; con una cella sola, il blocco di righe piene attorno (la riga
    /// d'intestazione resta in cima, quella dei totali in fondo). Chiave: la colonna attiva.
    fn sort(&mut self, desc: bool) {
        let (mut r0, mut c0, mut r1, mut c1) = self.sel();
        let key = self.cur.1;
        let full = |r: usize| (0..COLS).any(|c| !self.sheet.get(r, c).is_empty());
        if r0 == r1 {
            while r0 > 0 && full(r0 - 1) { r0 -= 1; }
            while r1 + 1 < ROWS && full(r1 + 1) { r1 += 1; }
            while r1 > r0 && self.sheet.get(r1, key).first() == Some(&b'=') { r1 -= 1; }
            (c0, c1) = (0, self.used().1);
            let text_row = |r: usize| (c0..=c1).all(|c| self.sheet.value(r, c).is_none());
            if r1 > r0 && text_row(r0) && !text_row(r0 + 1) { r0 += 1; }
        }
        // Chiave (numero, testo, vuota) e riga di prima: i riferimenti relativi seguono la riga.
        let w = c1 - c0 + 1;
        let old: Vec<Vec<u8>> = (r0..=r1).flat_map(|r| (c0..=c1).map(move |c| (r, c))).map(|(r, c)| self.sheet.get(r, c).to_vec()).collect();
        let mut rows: Vec<(Option<f64>, String, bool, usize)> = (r0..=r1)
            .map(|r| {
                let k = self.sheet.get(r, key);
                (self.sheet.value(r, key), String::from_utf8_lossy(k).to_lowercase(), k.is_empty(), r)
            })
            .collect();
        // Numeri prima del testo (dopo, se decrescente); le vuote sempre in fondo.
        let class = |x: &(Option<f64>, String, bool, usize)| if x.2 { 2 } else { (x.0.is_none() != desc) as u8 };
        rows.sort_by(|a, b| {
            let o = match (a.0, b.0) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(core::cmp::Ordering::Equal),
                _ => a.1.cmp(&b.1),
            };
            class(a).cmp(&class(b)).then(if desc { o.reverse() } else { o })
        });
        let note = self.commenti.clone();
        let dentro = |k: &(usize, usize)| (r0..=r1).contains(&k.0) && (c0..=c1).contains(&k.1);
        if note.keys().any(dentro) { self.cambia_note().retain(|k, _| !dentro(k)); }
        for (i, row) in rows.iter().enumerate() {
            for (k, v) in note.range((row.3, c0)..=(row.3, c1)) { self.cambia_note().insert((r0 + i, k.1), v.clone()); }
            for j in 0..w {
                let s = shift(&old[(row.3 - r0) * w + j], (r0 + i) as isize - row.3 as isize, 0);
                self.put(r0 + i, c0 + j, &s);
            }
        }
        self.done();
        self.anchor = (r0, c0);
        self.cur = (r1, c1);
    }

    /// Prossima cella col testo cercato (per righe; Maiusc: la precedente), e quante sono.
    fn find_step(&mut self, back: bool) {
        let Some(needle) = self.find.as_ref().map(|f| f.0.text.to_lowercase()).filter(|n| !n.is_empty()) else { return };
        let hits: Vec<usize> = (0..ROWS * COLS).filter(|&k| local(self.sheet.get(k / COLS, k % COLS)).to_lowercase().contains(&needle)).collect();
        let here = self.cur.0 * COLS + self.cur.1;
        let i = if back { hits.iter().rposition(|&k| k < here).or(hits.len().checked_sub(1)) } else { hits.iter().position(|&k| k > here).or((!hits.is_empty()).then_some(0)) };
        if let Some(i) = i { self.go(hits[i] / COLS, hits[i] % COLS, false); }
        if let Some(f) = &mut self.find { f.1 = Some((i.map_or(0, |i| i + 1), hits.len())); }
    }

    /// Salva nei Documenti: il proprio file al suo posto, il resto (un xlsx d'altri, un file d'altre cartelle, un CSV
    /// che adesso ha dei commenti) come foglio nuovo accanto, senza toccare l'originale. La cella in modifica ci va
    /// com'è, senza chiudere la modifica.
    fn save(&mut self, cx: &mut Ctx) {
        let (r, c) = self.cur;
        let typed = self.edit.as_ref().map(|e| norm(&e.text)).filter(|t| t.len() <= CELL_MAX && t.as_bytes() != self.sheet.get(r, c));
        let old = self.sheet.get(r, c).to_vec();
        let era = self.file.filter(|&f| cx.fs.exists(f)).map(|f| cx.fs.node(f).name.clone());
        let era_csv = era.as_ref().is_some_and(|n| n.to_ascii_lowercase().ends_with(".csv"));
        let csv = era_csv && self.commenti.is_empty();
        if let Some(t) = &typed { let _ = self.sheet.set(r, c, t.as_bytes()); }
        let data = if csv { write(&self.sheet, false).ok() } else { pacco(&self.sheet, &self.commenti) };
        let _ = self.sheet.set(r, c, &old);
        let Some(data) = data else { return };
        let docs = cx.fs.docs;
        let own = self.file.filter(|&f| era.is_some() && cx.fs.node(f).parent == docs && (csv || self.own));
        let name = match (own, &era) {
            (Some(_), Some(n)) => n.clone(),
            _ => {
                let n = era.as_deref().unwrap_or(tr(self.nome));
                cx.fs.free_name(docs, &format!("{}.{}", n.rsplit_once('.').map_or(n, |(s, _)| s), if csv { "csv" } else { "xlsx" }))
            }
        };
        if cx.office_store.is_some_and(|w| !w(&name, &data, own.is_some())) {
            office_files::notify(cx, AppKind::Griglia, "Salvataggio su disco non riuscito. Le modifiche restano nella finestra.");
            return;
        }
        let f = own.unwrap_or_else(|| {
            if self.file.is_some() {
                self.note = if era_csv && !csv {
                    format!("{} {name}: {}", say("Ora è", "Now it's"), say("un CSV non tiene i commenti.", "a CSV can't hold comments."))
                } else {
                    format!("{} {name}: {}", say("Salvato nei Documenti come", "Saved in Documents as"), say("l'originale resta com'era.", "the original stays as it was."))
                };
            }
            cx.fs.add(docs, &name, Kind::Office(Vec::new()), 0, cx.now_min)
        });
        let n = cx.fs.node_mut(f);
        (n.size, n.mtime, n.kind) = (data.len() as u64, cx.now_min, Kind::Office(data));
        (self.file, self.own) = (Some(f), !csv);
        self.dirty = typed.is_some();
    }

    /// Il documento è un CSV: si esporta in Excel; se no è già Excel, e si esporta in CSV.
    fn in_csv(&self, fs: &Fs) -> bool {
        self.file.filter(|&f| fs.exists(f)).is_some_and(|f| fs.node(f).name.to_ascii_lowercase().ends_with(".csv"))
    }

    fn export(&mut self, cx: &mut Ctx) {
        let csv = !self.in_csv(cx.fs);
        let Some(data) = (if csv { write(&self.sheet, false).ok() } else { pacco(&self.sheet, &self.commenti) }) else {
            self.note = say("Esportazione non riuscita.", "Export failed.").into();
            return;
        };
        if let Some(id) = office_files::save_copy(cx, AppKind::Griglia, self.file, data, if csv { "csv" } else { "xlsx" }) {
            self.note = format!("{} {}", say("Esportato nei Documenti:", "Exported to Documents:"), cx.fs.node(id).name);
        }
    }

    /// Tasti della cella in modifica: Invio, Tab e frecce la scrivono e si spostano.
    fn edit_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Esc => self.edit = None,
            Key::Enter | Key::Tab | Key::Up | Key::Down => {
                if self.commit() {
                    self.nav(k, Mods { shift: m.shift, ..Mods::NONE });
                }
            }
            Key::Left | Key::Right | Key::Home | Key::End if !self.caret && self.edit.as_ref().is_some_and(|e| e.scelta().is_none() && e.cur == e.text.chars().count()) => {
                if self.commit() { self.nav(k, m); }
            }
            _ => {
                let Some(e) = &mut self.edit else { return false };
                let paste = matches!(k, Key::Char('v' | 'V')) && m.cmd();
                let add: Vec<Key> = if paste { cx.clip.lines().next().unwrap_or("").chars().map(Key::Char).collect() } else { vec![k] };
                let m = if paste { Mods::NONE } else { m };
                for k in add {
                    // Il limite del motore si vede subito, non all'Invio.
                    let mut prova = TextField::new(&e.text);
                    (prova.cur, prova.anc) = (e.cur, e.anc);
                    if matches!(k, Key::Char(_)) && !m.cmd() && prova.key(k, m) && norm(&prova.text).len() > CELL_MAX {
                        self.note = say("Una cella tiene al massimo 24 caratteri.", "A cell holds at most 24 characters.").into();
                        break;
                    }
                    e.key(k, m);
                }
                self.refpos = None;
            }
        }
        true
    }

    /// Frecce, Invio, Tab, Inizio, Fine, pagine; Maiusc allarga la selezione, Ctrl va al bordo.
    fn nav(&mut self, k: Key, m: Mods) -> bool {
        let (r, c) = self.cur;
        let ctrl = m.cmd();
        let start = if k == Key::Tab { *self.tab_col.get_or_insert(c) } else { self.tab_col.take().unwrap_or(c) };
        let to = match k {
            Key::Up | Key::Down | Key::Left | Key::Right if ctrl => self.edge(k),
            Key::Up => (r.saturating_sub(1), c),
            Key::Down => (r + 1, c),
            Key::Left => (r, c.saturating_sub(1)),
            Key::Right => (r, c + 1),
            Key::Enter if m.shift => (r.saturating_sub(1), start),
            Key::Enter => (r + 1, start),
            Key::Tab if m.shift => (r, c.saturating_sub(1)),
            Key::Tab => (r, c + 1),
            Key::Home if ctrl => (0, 0),
            Key::Home => (r, 0),
            Key::End if ctrl => self.used(),
            Key::End => (r, (0..COLS).rev().find(|&c| !self.sheet.get(r, c).is_empty()).unwrap_or(0)),
            Key::PgUp => (r.saturating_sub(self.vis.0), c),
            Key::PgDn => (r + self.vis.0, c),
            _ => return false,
        };
        self.go(to.0, to.1, m.shift && !matches!(k, Key::Enter | Key::Tab));
        true
    }
}

impl App for Griglia {
    fn stato(&self) -> Stato {
        Stato::da(self.file.is_some(), self.dirty)
    }
    fn kind(&self) -> AppKind {
        AppKind::Griglia
    }

    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| self.nome.into())
    }

    fn size(&self) -> (i32, i32) {
        (760, 480)
    }

    fn min_size(&self) -> (i32, i32) {
        (345, 245)
    }

    fn modelli(&self) -> (&'static [&'static str], (i32, i32)) {
        (&["Vuoto", "Spese del mese", "Preventivo", "Ore di lavoro"], (148, 96))
    }

    fn modello(&mut self, k: usize, _ora: u32) {
        self.nome = self.modelli().0[k];
        for (r, l) in modelli()[k - 1].split('\n').enumerate() {
            for (c, t) in l.split('|').enumerate() {
                let _ = self.sheet.set(r, c, t.as_bytes());
            }
        }
    }

    /// Le prime celle: le parole a sinistra, i numeri a destra, la prima riga in testa.
    fn in_piccolo(&self, p: &mut Painter, r: Rect, th: &crate::theme::Theme) {
        let (cols, rh) = (self.used().1.clamp(3, 5) as i32 + 1, 10);
        let (w, muto) = (r.w / cols, |k| crate::geom::mix(th.window, th.text, k));
        p.fill(Rect::new(r.x + 1, r.y + 4, r.w - 2, rh), crate::geom::mix(th.window, th.accent, 40));
        for i in 0..(r.h - 6) / rh {
            let y = r.y + 4 + i * rh;
            p.fill(Rect::new(r.x + 1, y + rh - 1, r.w - 2, 1), th.sep);
            for c in 0..cols {
                let (t, tipo) = self.shown(i as usize, c as usize);
                let l = (t.chars().count() as i32 * 5 / 2).min(w - 8);
                if l > 0 {
                    p.fill(Rect::new(if tipo > 0 { r.x + (c + 1) * w - 4 - l } else { r.x + c * w + 6 }, y + 3, l, 3), muto(if i == 0 { 220 } else if c == 0 { 150 } else { 90 }));
                }
            }
        }
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = cx.th;
        let (fs, small) = (th.fs, th.fs_small);
        let (cw, rh) = (fs * 6, fs * 7 / 4 + 1);
        let rn = p.width_raw(small, "64", Face::Ui, Weight::Regular) + 14;
        self.cell = (cw, rh);
        let ty = |b: Rect, size: i32| b.y + (b.h - size * 5 / 4) / 2;
        p.fill(r, th.window);
        // Casella del nome, Σ e riga di immissione, come in Calc.
        let line = Rect::new(r.x + 6, r.y + 5, r.w - 12, rh + 2);
        let name = Rect::new(line.x, line.y, (fs * 5).min(line.w / 4), line.h);
        self.sum_btn = Rect::new(name.r() + 4, line.y, line.h, line.h);
        self.bar = Rect::new(self.sum_btn.r() + 4, line.y, (line.r() - self.sum_btn.r() - 4).max(0), line.h);
        let sel = self.sel();
        p.rrect(name, name.h / 2, th.field);
        p.stroke(name, name.h / 2, 1, th.sep);
        p.fit_raw(name.x + name.h * 2 / 5, ty(name, small), small, &range_of(sel), th.text, name.w - name.h * 4 / 5, Face::Ui, Weight::Regular);
        p.rrect(self.sum_btn, self.sum_btn.h / 2, th.control);
        mid(p, self.sum_btn, fs, "Σ", th.text, Weight::Regular);
        let mut riga = self.edit.clone().unwrap_or_else(|| TextField::new(&local(self.sheet.get(self.cur.0, self.cur.1))));
        riga.vista = self.viste[1].clone();
        if self.edit.is_some() {
            riga.tinte = colora(&riga.text, th);
        }
        riga.draw(p, self.bar, focus && self.edit.is_some() && self.dove == 1, th);

        // Tabella: intestazioni, selezione, linee, testo, cella attiva e maniglia.
        self.area = Rect::new(r.x, line.b() + 5, r.w, (r.b() - line.b() - 5).max(0));
        let a = self.area;
        self.cells = Rect::new(a.x + rn, a.y + rh, (a.w - rn).max(0), (a.h - rh).max(0));
        let vis = ((self.cells.h / rh).max(1) as usize, (self.cells.w / cw).max(1) as usize);
        if vis != self.vis {
            self.vis = vis;
            self.follow();
        }
        let (nr, nc) = ((vis.0 + 1).min(ROWS - self.top), (vis.1 + 1).min(COLS - self.left));
        let oc = p.clip_to(a);
        p.fill(a, th.field);
        let cur = self.span((self.cur.0, self.cur.1, self.cur.0, self.cur.1));
        if sel.0 != sel.2 || sel.1 != sel.3 {
            p.fill(self.span(sel), th.sel_soft);
            p.fill(cur, th.field);
        }
        for &(r, c) in self.commenti.keys().filter(|k| (self.top..self.top + nr).contains(&k.0) && (self.left..self.left + nc).contains(&k.1)) {
            p.fill(self.span((r, c, r, c)), commenti::evidenza(th.field, th));
        }
        for i in 0..=nr { p.fill(Rect::new(a.x, self.cells.y + i as i32 * rh - 1, a.w, 1), th.sep); }
        for i in 0..=nc { p.fill(Rect::new(self.cells.x + i as i32 * cw - 1, a.y, 1, a.h), th.sep); }
        for i in 0..nr {
            let row = self.top + i;
            for j in 0..nc {
                let col = self.left + j;
                if self.sheet.get(row, col).is_empty() { continue; }
                let c = self.span((row, col, row, col));
                let (s, how) = self.shown(row, col);
                let y = ty(c, fs);
                if how == 0 {
                    // Il testo passa sulle celle vuote a destra, come in Calc.
                    let more = (j + 1..nc).take_while(|&k| self.sheet.get(row, self.left + k).is_empty()).count() as i32;
                    p.fit_raw(c.x + 4, y, fs, &s, th.text, cw * (1 + more) - 8, Face::Ui, Weight::Regular);
                } else {
                    let w = p.width_raw(fs, &s, Face::Ui, Weight::Regular);
                    let (s, w) = if w > cw - 8 { (String::from("###"), p.width_raw(fs, "###", Face::Ui, Weight::Regular)) } else { (s, w) };
                    p.text_raw(c.r() - 5 - w, y, fs, &s, if how == 2 { th.red } else { th.text }, Face::Ui, Weight::Regular);
                    if how == 2 { crate::ui::onda(p, c.r() - 5 - w, y + fs * 5 / 4 + 1, w, th.red); }
                }
            }
        }
        let s = self.span(sel);
        self.handle = Rect::new(s.r() - 4, s.b() - 4, 7, 7);
        if let Drag::Fill(t) = self.drag { p.stroke(self.span((sel.0, sel.1, sel.2.max(t.0), sel.3.max(t.1))), 0, 1, th.accent); }
        if let Some(e) = &self.edit {
            // I riferimenti della formula si vedono nella tabella, a colori.
            for (a, _, _, c) in tinti(&e.text, th) { p.stroke(self.span(a), 0, 2, c); }
            // La cella in modifica si allarga col testo.
            let w = p.width_raw(fs, &e.text, Face::Ui, Weight::Regular);
            let b = Rect::new(cur.x, cur.y, (w + 12).min(a.r() - cur.x).max(cur.w), cur.h);
            p.fill(b, th.field);
            p.stroke(b, 0, 2, th.accent);
            let mut c = e.clone();
            (c.vista, c.tinte) = (self.viste[0].clone(), colora(&e.text, th));
            c.scrivi(p, b, (b.x + 4, b.w - 8), "", false, focus && self.dove == 0, th);
            // Scorrendo il foglio la cella può finire sotto le intestazioni: lì non si tocca.
            c.vista.borrow_mut().r = b.intersect(&self.cells);
        } else {
            p.stroke(cur, 0, 2, th.accent);
            p.fill(self.handle, th.accent);
        }
        // Intestazioni: lettere e numeri della selezione in evidenza.
        p.fill(Rect::new(a.x, a.y, a.w, rh), th.toolbar);
        p.fill(Rect::new(a.x, a.y, rn, a.h), th.toolbar);
        for j in 0..nc {
            let col = self.left + j;
            let h = Rect::new(self.cells.x + j as i32 * cw, a.y, cw, rh);
            let on = (sel.1..=sel.3).contains(&col);
            if on { p.fill(h, th.sel_soft); }
            p.fill(Rect::new(h.r() - 1, h.y, 1, h.h), th.sep);
            mid(p, h, small, &format!("{}", (b'A' + col as u8) as char), if on { th.text } else { th.text2 }, if on { Weight::Bold } else { Weight::Regular });
        }
        for i in 0..nr {
            let row = self.top + i;
            let h = Rect::new(a.x, self.cells.y + i as i32 * rh, rn, rh);
            let on = (sel.0..=sel.2).contains(&row);
            if on { p.fill(h, th.sel_soft); }
            p.fill(Rect::new(h.x, h.b() - 1, h.w, 1), th.sep);
            mid(p, h, small, &format!("{}", row + 1), if on { th.text } else { th.text2 }, if on { Weight::Bold } else { Weight::Regular });
        }
        p.fill(Rect::new(a.x, a.y + rh - 1, a.w, 1), th.sep);
        p.fill(Rect::new(a.x + rn - 1, a.y, 1, a.h), th.sep);
        // La nota della cella; annullato il commento, o portata la cella fuori vista, non c'è più.
        if self.nota.as_ref().is_some_and(|(k, n)| !n.nuova && n.aperta() && !self.commenti.contains_key(k)) { self.nota = None; }
        if let Some(((r, c), mut n)) = self.nota.take() {
            let q = self.span((r, c, r, c));
            // Fuori vista non si disegna.
            let zona: &[Rect] = if self.cells.contains(q.x, q.y) { &[q] } else { &[] };
            n.disegna(cx, p, a, zona, self.commenti.get(&(r, c)).map_or(&[], |v| v), true);
            self.nota = Some(((r, c), n));
        }
        p.restore(oc);

        // Riga in fondo: avviso, modifica, o somma e media della selezione. L'errore si legge accanto alla cella.
        if self.sums.0 != sel || self.sums.1 != self.ver {
            self.errore = self.rimedio();
            let (mut sum, mut n) = (0.0, 0);
            for r in sel.0..=sel.2 {
                for c in sel.1..=sel.3 {
                    if let Some(v) = self.sheet.value(r, c) {
                        sum += v;
                        n += 1;
                    }
                }
            }
            let t = if n == 0 {
                String::from(say("64 righe, colonne dalla A alla Z, celle fino a 24 caratteri", "64 rows, columns A to Z, cells up to 24 characters"))
            } else {
                format!("{} {} · {} {} · {} {n}", say("Somma:", "Sum:"), fmt(sum, it()), say("Media:", "Average:"), fmt(sum / n as f64, it()), say("Conteggio:", "Count:"))
            };
            self.sums = (sel, self.ver, t);
        }
        self.stat = match &self.edit {
            _ if !self.note.is_empty() => self.note.clone(),
            Some(e) if e.text.starts_with('=') => say("Invio conferma, Esc annulla · un clic su una cella la aggiunge", "Enter confirms, Esc cancels · a click on a cell adds it").into(),
            Some(_) => say("Invio conferma, Esc annulla", "Enter confirms, Esc cancels").into(),
            None => self.sums.2.clone(),
        };
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        if self.import_failed { return; }
        if let Some(m) = self.nota.as_mut().and_then(|n| n.1.premi(x, y)) { return self.nota_fa(m); }
        self.note.clear();
        self.tab_col = None;
        let (a, g) = (self.area, self.cells);
        if self.sum_btn.contains(x, y) { return self.menu(cx, SUM); }
        if self.bar.contains(x, y) { return self.scrivi_in(1, x, y, clicks, m); }
        if self.edit.is_some() && self.viste[0].borrow().r.contains(x, y) { return self.scrivi_in(0, x, y, clicks, m); }
        if self.edit.is_none() && self.handle.contains(x, y) {
            self.drag = Drag::Fill(self.cur);
            return;
        }
        if !a.contains(x, y) { return; }
        let (r, c) = self.near(x, y);
        if self.vuole_rif() && g.contains(x, y) {
            self.rif((r, c, r, c));
            self.drag = Drag::Ref((r, c), (r, c));
            return;
        }
        if !self.commit() { return; }
        // Un tocco sulla cella commentata apre la sua nota, un altro (o altrove) la chiude.
        let era = self.nota.as_ref().filter(|n| n.1.aperta()).map(|n| n.0);
        self.lascia_nota();
        if g.contains(x, y) && clicks < 2 && !m.shift && era != Some((r, c)) && self.commenti.contains_key(&(r, c)) {
            self.nota = Some(((r, c), Nota::apri(cx, false, false)));
        }
        match (x < g.x, y < g.y) {
            (true, true) => {
                self.anchor = (0, 0);
                self.go(ROWS - 1, COLS - 1, true);
                (self.top, self.left) = (0, 0);
            }
            (false, true) => (self.anchor, self.cur) = ((ROWS - 1, c), (0, c)),
            (true, false) => (self.anchor, self.cur) = ((r, COLS - 1), (r, 0)),
            _ => {
                self.go(r, c, m.shift);
                self.drag = Drag::Cells;
                if clicks >= 2 { self.begin(true); }
            }
        }
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        let to = self.near(x, y);
        match self.drag {
            Drag::Cells => self.go(to.0, to.1, true),
            Drag::Fill(_) => self.drag = Drag::Fill(to),
            Drag::Ref(da, a) if a != to => {
                self.rif((da.0.min(to.0), da.1.min(to.1), da.0.max(to.0), da.1.max(to.1)));
                self.drag = Drag::Ref(da, to);
            }
            Drag::Testo => if let Some(e) = &mut self.edit { e.trascina(x, y) },
            Drag::Ref(..) | Drag::None => {}
        }
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        if let Drag::Fill(t) = self.drag {
            let (r0, c0, r1, c1) = self.sel();
            let to = if t.0 > r1 {
                self.fill((r0, c0, t.0, c1), true, r1 - r0 + 1, true);
                (t.0, c1)
            } else if t.1 > c1 {
                self.fill((r0, c0, r1, t.1), false, c1 - c0 + 1, true);
                (r1, t.1)
            } else {
                self.cur
            };
            self.anchor = (r0, c0);
            self.go(to.0, to.1, true);
        }
        self.drag = Drag::None;
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.nota.as_ref().is_some_and(|n| n.1.contiene(x, y)) {
            Cursor::Arrow
        } else if self.bar.contains(x, y) || self.edit.is_some() && self.viste[0].borrow().r.contains(x, y) {
            Cursor::Text
        } else if self.edit.is_none() && self.handle.contains(x, y) {
            Cursor::Cross
        } else {
            Cursor::Arrow
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.top = (self.top as i32 - d.signum() * 3).clamp(0, (ROWS - self.vis.0.min(ROWS)) as i32) as usize;
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.import_failed { return false; }
        if let Some(q) = self.nota.as_mut().and_then(|n| n.1.tasto(k, m)) {
            self.nota_fa(q);
            return true;
        }
        let ctrl = m.cmd() && !m.alt;
        if self.edit.is_some() { return self.edit_key(cx, k, m); }
        if let Key::Char(c) = k {
            if !m.cmd() && !(m.alt && c == '=') && !c.is_control() && !(c == ' ' && m.shift) {
                self.note.clear();
                self.begin(false);
                return self.edit_key(cx, k, m);
            }
        }
        let low = match k {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            k => k,
        };
        let id = match low {
            Key::Char('z') if ctrl && m.shift => REDO,
            Key::Char('z') if ctrl => UNDO,
            Key::Char('y') if ctrl => REDO,
            Key::Char('x') if ctrl => CUT,
            Key::Char('c') if ctrl => COPY,
            Key::Char('v') if ctrl => PASTE,
            Key::Char('a') if ctrl => ALL,
            Key::Char('d') if ctrl => DOWN,
            Key::Char('r') if ctrl => RIGHT,
            Key::Char('f') if ctrl => FIND,
            Key::Char('=') if m.alt => SUM,
            Key::Char('m') if m.cmd() && m.alt => COMMENTA,
            Key::Char(' ') if ctrl => {
                (self.anchor, self.cur) = ((ROWS - 1, self.cur.1), (0, self.cur.1));
                return true;
            }
            Key::Char(' ') => {
                (self.anchor, self.cur) = ((self.cur.0, COLS - 1), (self.cur.0, 0));
                return true;
            }
            Key::F(2) => EDIT,
            Key::Enter if m.alt => FIX,
            Key::F(3) if m.shift => PREV,
            Key::F(3) => NEXT,
            Key::Delete | Key::Backspace => CLEAR,
            Key::Esc if self.anchor != self.cur => {
                self.anchor = self.cur;
                return true;
            }
            _ => return self.nav(k, m),
        };
        self.menu(cx, id);
        true
    }

    fn typing(&self) -> bool {
        !self.import_failed
    }
    fn campi(&mut self) -> Vec<&mut TextField> {
        self.edit.as_mut().into_iter().chain(self.nota.as_mut().and_then(|n| n.1.campo())).collect()
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // Spostandosi coi tasti la nota si chiude.
        if self.nota.as_ref().is_some_and(|n| n.1.aperta() && n.0 != self.cur) { self.lascia_nota(); }
        commenti::passo(&mut self.nota, cx)
    }

    /// Ctrl+lettera, Alt+= e tasti F prima del sistema (come Calc); Ctrl+N, W, Q, S, Ctrl+Spazio,
    /// Ctrl+Tab e Ctrl+PagSu/PagGiù (i fogli) restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('n' | 'w' | 'q' | 's' | ' ') | Key::Tab | Key::PgUp | Key::PgDn)
            || m.alt && matches!(k, Key::Char('=') | Key::Enter)
            || matches!(k, Key::F(_))
    }

    fn riprendi(&mut self, fs: &Fs, f: Id) {
        self.commit();
        let n = Griglia::new(fs, Some(f));
        self.file = Some(f);
        if !n.import_failed {
            *self.cambia_note() = n.commenti;
            (0..ROWS * COLS).for_each(|k| self.put(k / COLS, k % COLS, n.sheet.get(k / COLS, k % COLS)));
            self.done();
        }
        (self.dirty, self.own) = (false, n.own);
    }
    fn status(&self) -> Option<&str> {
        Some(&self.stat)
    }

    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        let typed = self.edit.as_ref().map(|e| norm(&e.text)).is_some_and(|t| t.len() <= CELL_MAX && t.as_bytes() != self.sheet.get(self.cur.0, self.cur.1));
        if !self.import_failed && (self.dirty || typed) { self.save(cx); }
        self.file.filter(|&f| cx.fs.exists(f))
    }

    fn head(&self) -> Vec<MenuItem> {
        vec![
            MenuItem::new("Somma", "Alt =", SUM).sym(Sym::Plus),
            MenuItem::new("Ordina", "", ASC).sym(Sym::List),
        ]
    }

    /// Cerca nella casella del titolo, come la barra di Calc: Invio va alla cella dopo (Maiusc+Invio
    /// a quella prima), «k di n».
    fn cerca(&self) -> Option<(TextField, String)> {
        let (f, count) = self.find.clone().unwrap_or_default();
        let stato = match count {
            Some((0, _)) => say("Nessun risultato", "No results").into(),
            Some((k, n)) => format!("{k} {} {n}", say("di", "of")),
            None => String::new(),
        };
        Some((f, stato))
    }
    fn cerca_mut(&mut self) -> Option<&mut TextField> {
        self.find.as_mut().map(|f| &mut f.0)
    }
    fn cerca_key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) {
        let f = self.find.get_or_insert_with(Default::default);
        match k {
            Key::Esc => self.find = None,
            Key::Enter | Key::F(3) => self.find_step(m.shift),
            _ => {
                if f.0.key(k, m) {
                    f.1 = None;
                }
            }
        }
    }

    fn anchor(&self) -> Option<(i32, i32)> {
        let c = self.span((self.cur.0, self.cur.1, self.cur.0, self.cur.1));
        Some((c.x + 8, c.b() - 1))
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        let (r, c) = self.near(x, y);
        let s = self.sel();
        if self.cells.contains(x, y) && !((s.0..=s.2).contains(&r) && (s.1..=s.3).contains(&c)) && self.commit() { self.go(r, c, false); }
        let all: Vec<MenuItem> = self.menus(cx.fs).into_iter().flat_map(|m| m.1).collect();
        Some([CUT, COPY, PASTE, CLEAR, 0, COMMENTA, RISOLVI, 0, SUM, ASC, DESC].iter().filter(|&&id| id != RISOLVI || self.commenti.contains_key(&self.cur)).map(|&id| all.iter().find(|i| i.id == id && id != 0).cloned().unwrap_or_else(MenuItem::sep)).collect())
    }

    fn menus(&self, fs: &Fs) -> Vec<Menu> {
        let ok = !self.import_failed;
        vec![
            (
                "Archivio",
                vec![
                    MenuItem::new("Nuovo foglio", "Ctrl N", NEW).sym(Sym::Plus),
                    MenuItem::new(if self.in_csv(fs) { "Esporta come Excel (.xlsx)" } else { "Esporta come CSV (.csv)" }, "", XLSX).enabled(ok),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new(say("Annulla", "Undo"), "Ctrl Z", UNDO).sym(Sym::Undo).enabled(!self.undo.is_empty()),
                    MenuItem::new(say("Ripeti", "Redo"), "Ctrl Y", REDO).sym(Sym::Redo).enabled(!self.redo.is_empty()),
                    MenuItem::sep(),
                    MenuItem::new("Taglia", "Ctrl X", CUT).sym(Sym::Cut).enabled(ok),
                    MenuItem::new("Copia", "Ctrl C", COPY).sym(Sym::Copy),
                    MenuItem::new("Incolla", "Ctrl V", PASTE).sym(Sym::Paste).enabled(ok),
                    MenuItem::new("Cancella il contenuto", "Canc", CLEAR).enabled(ok),
                    MenuItem::sep(),
                    MenuItem::new("Modifica la cella", "F2", EDIT).sym(Sym::Rename).enabled(ok),
                    MenuItem::new("Correggi la formula", "Alt Invio", FIX).enabled(self.errore.as_ref().is_some_and(|e| e.1.is_some())),
                    MenuItem::new("Riempi in basso", "Ctrl D", DOWN).enabled(ok),
                    MenuItem::new("Riempi a destra", "Ctrl R", RIGHT).enabled(ok),
                    MenuItem::new("Seleziona tutto", "Ctrl A", ALL),
                    MenuItem::sep(),
                    MenuItem::new("Commento", "Ctrl Alt M", COMMENTA).sym(Sym::Bubble).enabled(ok),
                    MenuItem::new("Risolvi il commento", "", RISOLVI).enabled(ok && self.commenti.contains_key(&self.cur)),
                    MenuItem::new("Prossimo commento", "", PROSSIMO).enabled(!self.commenti.is_empty()),
                ],
            ),
            (
                "Dati",
                vec![
                    MenuItem::new("Somma automatica", "Alt =", SUM).sym(Sym::Plus).enabled(ok),
                    MenuItem::new("Ordina crescente", "", ASC).enabled(ok),
                    MenuItem::new("Ordina decrescente", "", DESC).enabled(ok),
                    MenuItem::sep(),
                    MenuItem::new("Cerca", "Ctrl F", FIND).sym(Sym::Search),
                    MenuItem::new("Successivo", "F3", NEXT).enabled(self.find.is_some()),
                    MenuItem::new("Precedente", "Maiusc F3", PREV).enabled(self.find.is_some()),
                ],
            ),
        ]
    }

    fn suggeriti(&self) -> Option<Suggeriti> {
        let voci = self.finisci().1.into_iter().map(|[testo, coda, _]| Suggerito { prima: Prima::Niente, testo, coda }).collect();
        let r = self.edit.as_ref()?.vista.borrow().r;
        Some(Suggeriti { sotto: Rect { x: r.x + 4, w: self.cell.0 - 4, ..r }, id: SUGG, primo: false, voci })
    }
    fn sbaglio(&self) -> Option<Sbaglio> {
        let (r, c) = (self.cur.0.checked_sub(self.top)?, self.cur.1.checked_sub(self.left)?);
        let (frase, giusto) = self.errore.clone().filter(|_| self.edit.is_none() && r < self.vis.0 && c < self.vis.1)?;
        let dove = Rect::new(self.cells.x + c as i32 * self.cell.0, self.cells.y + r as i32 * self.cell.1, self.cell.0, self.cell.1);
        Some(Sbaglio { dove, frase, giusto, id: FIX })
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(k) = id.checked_sub(SUGG) {
            let (via, v) = self.finisci();
            if let (Some(e), Some([.., t])) = (&mut self.edit, v.get(k as usize)) {
                e.anc = Some(e.cur - via);
                e.incolla(t);
            }
            return;
        }
        if self.import_failed && id != NEW || id != EDIT && !self.commit() { return; }
        if !matches!(id, NEXT | PREV) { self.note.clear(); }
        let (r, c) = self.cur;
        match id {
            NEW => cx.reqs.push(Req::Launch(AppKind::Griglia)),
            XLSX => self.export(cx),
            UNDO | REDO => self.undo_redo(id == REDO),
            CUT | COPY => {
                self.copy(cx);
                if id == CUT {
                    let (r0, c0, r1, c1) = self.sel();
                    let dentro = |k: &(usize, usize)| (r0..=r1).contains(&k.0) && (c0..=c1).contains(&k.1);
                    let sue: Celle = self.commenti.iter().filter(|k| dentro(k.0)).map(|(k, v)| (*k, v.clone())).collect();
                    if !sue.is_empty() { self.cambia_note().retain(|k, _| !dentro(k)); }
                    if let Some(k) = &mut self.copied { k.4 = sue; }
                    self.clear();
                }
            }
            PASTE => {
                let clip = cx.clip.clone();
                self.paste(&clip);
            }
            CLEAR => self.clear(),
            ALL => {
                let u = self.used();
                self.anchor = (0, 0);
                self.go(u.0, u.1, true);
            }
            DOWN | RIGHT => {
                let (r0, c0, r1, c1) = self.sel();
                // Una cella sola: copia quella sopra (o a sinistra).
                let a = match (id, (r0, c0) == (r1, c1)) {
                    (DOWN, true) if r > 0 => (r - 1, c, r, c),
                    (RIGHT, true) if c > 0 => (r, c - 1, r, c),
                    _ => (r0, c0, r1, c1),
                };
                self.fill(a, id == DOWN, 1, false);
            }
            EDIT => self.begin(true),
            FIX => if let Some((_, Some(t))) = self.errore.take() {
                self.put(self.cur.0, self.cur.1, norm(&t).as_bytes());
                self.done();
            },
            SUM => self.autosum(),
            ASC | DESC => self.sort(id == DESC),
            FIND => cx.reqs.push(Req::Cerca(true)),
            NEXT | PREV => self.find_step(id == PREV),
            COMMENTA => self.commenta(cx),
            PROSSIMO => self.prossimo(cx),
            RISOLVI => {
                self.lascia_nota();
                let k = self.cur;
                _ = self.cambia_note().remove(&k);
                self.done();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_round_trips_csv_and_xlsx() {
        let mut grid = Grid::new();
        grid.set(0, 0, b"12").unwrap();
        grid.set(0, 1, b"=A1/3").unwrap();
        grid.set(1, 0, "Caffè, \"caldo\"".as_bytes()).unwrap();
        grid.set(ROWS - 1, COLS - 1, b"fine").unwrap();
        for (xlsx, name) in [(false, "foglio.CSV"), (true, "foglio.XLSX")] {
            let bytes = write(&grid, xlsx).unwrap();
            if xlsx {
                let mut xml = vec![0; XML_CAP];
                let n = haiku_office::zip::extract(&bytes, b"xl/worksheets/sheet1.xml", &mut xml).unwrap();
                let xml = core::str::from_utf8(&xml[..n]).unwrap();
                assert!(xml.contains("<c r=\"A1\"><v>12</v></c>"));
                assert!(xml.contains("<c r=\"B1\"><f>A1/3</f></c>"));
            }
            let mut reread = Grid::new();
            read(&mut reread, name, &bytes).unwrap();
            assert_eq!(reread.value(0, 1), Some(4.0));
            assert_eq!(reread.get(0, 1), b"=A1/3");
            assert_eq!(reread.get(1, 0), "Caffè, \"caldo\"".as_bytes());
            assert_eq!(reread.get(ROWS - 1, COLS - 1), b"fine");
        }
    }

    #[test]
    fn i_commenti_vanno_in_excel_e_seguono_le_celle() {
        use crate::apps::commenti::Voce;
        let voce = |chi: &str, t: &str| Voce { chi: chi.into(), quando: 527_040 + 75, testo: t.into() };
        let mut g = Griglia::new(&Fs::new(), None);
        for (i, t) in ["b", "c", "a"].iter().enumerate() { g.sheet.set(i, 0, t.as_bytes()).unwrap(); }
        g.commenti.insert((1, 0), vec![voce("Anna", "Da & <chi>?"), voce("Ivan", "Da me:\ndue righe")]);
        g.commenti.insert((ROWS - 1, COLS - 1), vec![voce("Anna", "Vuota, ma si può")]);
        let b = pacco(&g.sheet, &g.commenti).unwrap();
        assert!(da_xlsx(&b) == g.commenti);
        // Come lo scrive Griglia: riaperto si salva al suo posto.
        let mut fs = Fs::new();
        let f = fs.add(fs.docs, "Prova.xlsx", Kind::Office(b), 0, 0);
        assert!(Griglia::new(&fs, Some(f)).own);
        // Ordinando, il commento va con la sua riga; Annulla lo riporta, e Ripeti lo rimanda.
        (g.cur, g.anchor) = ((0, 0), (2, 0));
        g.sort(false);
        let dove = |g: &Griglia| *g.commenti.keys().next().unwrap();
        assert_eq!((g.sheet.get(2, 0), dove(&g)), (&b"c"[..], (2, 0)));
        g.undo_redo(false);
        assert_eq!((g.sheet.get(1, 0), dove(&g)), (&b"c"[..], (1, 0)));
        g.undo_redo(true);
        assert_eq!(dove(&g), (2, 0));
        // «Cancella il contenuto» lo lascia dov'è.
        (g.cur, g.anchor) = ((2, 0), (2, 0));
        g.clear();
        assert_eq!(dove(&g), (2, 0));
    }

    #[test]
    fn invalid_import_does_not_overwrite_existing_cells() {
        let mut grid = Grid::new();
        grid.set(0, 0, b"originale").unwrap();
        assert!(read(&mut grid, "foglio.xlsx", b"non uno zip").is_err());
        assert_eq!(grid.get(0, 0), b"originale");
        assert!(read(&mut grid, "foglio.csv", b"\"senza chiusura").is_err());
        assert_eq!(grid.get(0, 0), b"originale");
    }

    #[test]
    fn maniglia_e_riferimenti_col_mouse() {
        use crate::input::Event;
        let mut d = crate::Desk::new(1280, 800, 256);
        let id = d.open(AppKind::Griglia, None);
        d.settle();
        let mut buf = vec![0u32; 1280 * 800];
        let mut draw = |d: &mut crate::Desk| d.frame(&mut buf, 1280);
        let g = |d: &mut crate::Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Griglia) };
        let button = |d: &mut crate::Desk, left: bool| d.event(Event::Button { left, right: false, middle: false });
        // A1 = 1, A2 = 2: la maniglia trascinata fino ad A5 continua la serie (come Calc).
        for t in ["1", "2"] {
            d.type_text(t);
            d.key(Key::Enter, Mods::NONE);
        }
        d.key(Key::Up, Mods::NONE);
        d.key(Key::Up, Mods { shift: true, ..Mods::NONE });
        draw(&mut d);
        let h = g(&mut d).handle;
        let to = g(&mut d).span((4, 0, 4, 0));
        d.pointer(h.cx(), h.cy());
        button(&mut d, true);
        d.pointer(to.cx(), to.cy());
        button(&mut d, false);
        assert_eq!([g(&mut d).sheet.get(2, 0), g(&mut d).sheet.get(4, 0)], [b"3", b"5"]);
        assert_eq!(g(&mut d).sel(), (0, 0, 4, 0));
        // In B1 «=», clic su A2, «+», clic su A5: la formula prende le celle.
        d.key(Key::Home, Mods { ctrl: true, ..Mods::NONE });
        d.key(Key::Right, Mods::NONE);
        d.type_text("=");
        for (r, t) in [(1, "+"), (4, "")] {
            draw(&mut d);
            let c = g(&mut d).span((r, 0, r, 0));
            d.click(c.cx(), c.cy());
            d.type_text(t);
        }
        d.key(Key::Enter, Mods::NONE);
        assert_eq!((g(&mut d).sheet.get(0, 1), g(&mut d).sheet.value(0, 1)), (&b"=A2+A5"[..], Some(7.0)));
        // Ctrl+Z toglie la formula, poi la serie intera.
        d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
        d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
        assert_eq!([g(&mut d).sheet.get(0, 1), g(&mut d).sheet.get(4, 0)], [b"", b""]);
    }

    #[test]
    fn riferimenti_spostati_e_forma_italiana() {
        assert_eq!(shift(b"=SUM(B2:B5)*C1", 1, 1), b"=SUM(C3:C6)*D2");
        assert_eq!(shift(b"=B2/B$6+$A1", 2, 0), b"=B4/B$6+$A3");
        assert_eq!(shift(b"=A1+1", -1, 0), b"=#REF!+1");
        assert_eq!(shift(b"Testo A1", 3, 3), b"Testo A1");
        assert_eq!(refs("=SOMMA(b3:B6)*$C$1+ZZ9+A99"), [((2, 1, 5, 1), 7, 12), ((0, 2, 0, 2), 14, 18)]);
        crate::lang::set(Lang::It);
        assert_eq!(norm("=somma(b2:b5;1,5)"), "=SUM(B2:B5,1.5)");
        assert_eq!(norm("=conta.numeri(A1:A3)"), "=COUNT(A1:A3)");
        assert_eq!((norm("3,5"), norm("1,2,3"), norm(" Affitto ")), ("3.5".into(), "1,2,3".into(), "Affitto".into()));
        assert_eq!(local(b"=IF(A1>0,AVERAGE(B1:B2),1.5)"), "=SE(A1>0;MEDIA(B1:B2);1,5)");
        assert_eq!((local(b"3.5"), fmt(15300.0, true), fmt(0.1 + 0.2, true), fmt(-1.0 / 3.0, false)), ("3,5".into(), "15300".into(), "0,3".into(), "-0.333333".into()));
    }
}
