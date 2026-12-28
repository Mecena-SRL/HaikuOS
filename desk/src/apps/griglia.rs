//! Griglia: foglio di calcolo come LibreOffice Calc. Il foglio sta in `apps/grigliacore` (fogli, formule, formati,
//! file); qui c'è la vista: barra degli strumenti, casella del nome e riga di immissione, tabella con colonne da
//! allargare e righe bloccate, linguette dei fogli, selezioni, copia e riempimento, ordina, cerca e sostituisci,
//! commenti. Si salva da sola nei Documenti in xlsx (un CSV resta CSV finché regge); un file d'altri resta com'era.
use crate::app::{App, AppKind, Chiede, Colore, Ctx, Cursor, Menu, MenuItem, Prima, Req, Sbaglio, Stato, Suggeriti, Suggerito};
use crate::apps::commenti::{self, Mossa, Nota};
use crate::apps::note_office::{da_xlsx, in_xlsx, Celle};
use crate::apps::office_files;
use crate::fs::{Fs, Id, Kind};
use crate::geom::{mix, rgb, Color, Rect};
use crate::grafico::{self, Tipo, NOMI, TIPI};
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lang::{say, tr, Lang};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui::{TextField, Vista};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use haiku_griglia::file::{self, fits_csv};
use haiku_griglia::formula::{self, cell_name, col_name, translate, Dir, Tok, FUNCS};
use crate::apps::griglia_carta::faccia;
use haiku_griglia::{font_id, numfmt, Align, Book, Cell, Extra, Filtro, Fmt, Grafico, Regola, REGOLE, Kind as Formato, Style, Value, Voce, MAXC, MAXR};

/// Area: prima riga, prima colonna, ultima riga, ultima colonna.
type Area = (u32, u16, u32, u16);
/// Celle copiate da qui: testo negli appunti, origine, larghezza, celle, e se erano tagliate.
type Copied = (String, (u32, u16), u16, Vec<Option<Cell>>, bool);
/// Dove si stava su un foglio: cella, ancora, prima riga e colonna in vista.
type Posto = ((u32, u16), (u32, u16), u32, u16);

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
const ODS: u16 = 1222;
const CSV: u16 = 1223;
const REPLACE: u16 = 1224;
// Formato; i primi stanno anche nella barra.
const BOLD: u16 = 1230;
const ITALIC: u16 = 1231;
const UNDER: u16 = 1232;
const A_LEFT: u16 = 1233;
const A_CENTER: u16 = 1234;
const A_RIGHT: u16 = 1235;
const NUMERI: u16 = 1236;
const EURO: u16 = 1237;
const PERCENT: u16 = 1238;
const DEC_PIU: u16 = 1239;
const DEC_MENO: u16 = 1240;
const TINTA: u16 = 1241;
const FONDO: u16 = 1242;
const BORDI: u16 = 1243;
const ALTRI: u16 = 1244;
const AUTO_W: u16 = 1245;
const NORMALE: u16 = 1246;
/// I formati dei numeri, nell'ordine di `FORMATI`.
const F_BASE: u16 = 1250;
// Righe, colonne e fogli.
const ROW_ABOVE: u16 = 1260;
const ROW_BELOW: u16 = 1261;
const COL_LEFT: u16 = 1262;
const COL_RIGHT: u16 = 1263;
const ROW_DEL: u16 = 1264;
const COL_DEL: u16 = 1265;
const FREEZE: u16 = 1266;
const S_NEW: u16 = 1270;
const S_RENAME: u16 = 1271;
const S_COPY: u16 = 1272;
const S_DEL: u16 = 1273;
const S_LEFT: u16 = 1274;
const S_RIGHT: u16 = 1275;
/// I suggerimenti (`finisci`), l'ultimo gruppo di voci.
const SUGG: u16 = 1300;
/// Un grafico nuovo (o il tipo di quello scelto), nell'ordine di `TIPI`; poi toglierlo, e il tasto della barra.
const G_TIPO: u16 = 1280;
const G_DEL: u16 = 1284;
const GRAFICO: u16 = 1285;
const FILTRO: u16 = 1286;
const UNISCI: u16 = 1287;
/// Il menu di una colonna del filtro, e le sue voci: ordina, tutto, poi un valore ognuna.
const F_MENU: u16 = 1288;
const F_TUTTI: u16 = 1289;
const F_VAL: u16 = 1400;
/// «Carattere normale», poi uno per ogni carattere installato (al più 20).
const CARATTERE: u16 = 1500;
/// Le evidenziazioni, nell'ordine di `REGOLE`, poi toglierle e il tasto della barra.
const E_REGOLA: u16 = 1290;
const E_VIA: u16 = 1296;
const EVIDENZIA: u16 = 1297;
const REGOLE_NOMI: [&str; 6] = ["Negativi in rosso", "Sopra la media in verde", "Sotto la media in giallo", "Doppioni", "Scala di colori", "Barre nel valore"];

const FORMATI: [(&str, Fmt); 8] = [
    ("Standard", Fmt::new(Formato::General, 0, false)),
    ("Numero (1.234,50)", Fmt::new(Formato::Number, 2, true)),
    ("Valuta (1.234,50 €)", Fmt::new(Formato::Currency, 2, true)),
    ("Percentuale (12%)", Fmt::new(Formato::Percent, 0, false)),
    ("Data (31/12/2026)", Fmt::new(Formato::Date, 0, false)),
    ("Ora (14:30)", Fmt::new(Formato::Time, 0, false)),
    ("Scientifico (1,23E+03)", Fmt::new(Formato::Scientific, 2, false)),
    ("Testo", Fmt::new(Formato::Text, 0, false)),
];

/// La barra degli strumenti: voce e larghezza (0: un filo di separazione).
const BARRA: [(u16, i32); 26] = [
    (UNDO, 30), (REDO, 30), (0, 9), (BOLD, 30), (ITALIC, 30), (UNDER, 30), (0, 9), (A_LEFT, 30), (A_CENTER, 30), (A_RIGHT, 30), (0, 9),
    (NUMERI, 46), (EURO, 30), (PERCENT, 30), (DEC_MENO, 34), (DEC_PIU, 34), (0, 9), (TINTA, 30), (FONDO, 30), (BORDI, 30), (0, 9), (UNISCI, 30), (FILTRO, 30), (EVIDENZIA, 30), (GRAFICO, 30), (0, 4),
];
const BARRA_H: i32 = 38;

/// Larghezza normale di una colonna, nelle unità dei file (caratteri × 256).
const LARGA: u32 = 2890;

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Cells,
    /// Scelta di colonne o righe intere dall'intestazione.
    Cols,
    Rows,
    /// Larghezza di una colonna: quale, e dove comincia.
    Width(u16, i32),
    /// Maniglia di riempimento, fin qui.
    Fill((u32, u16)),
    /// Riferimento scritto nella formula col mouse: prima cella e ultima.
    Ref((u32, u16), (u32, u16)),
    /// Un grafico che si sposta (dove lo si tiene) o che si allarga dall'angolo.
    Grafico(usize, i32, i32),
    Misura(usize),
    /// Testo scelto nella vista senza cursore, appena toccata.
    Testo,
}

pub struct Griglia {
    pub file: Option<Id>,
    pub book: Book,
    /// Foglio davanti, e dove si stava sugli altri.
    pub s: usize,
    posti: Vec<Posto>,
    /// Cella attiva (riga, colonna) e ancora: la selezione è il rettangolo tra le due.
    pub cur: (u32, u16),
    anchor: (u32, u16),
    top: u32,
    left: u16,
    /// Colonna da cui è partito Tab: Invio ci torna, una riga sotto (come Calc).
    tab_col: Option<u16>,
    /// Dall'ultimo disegno: tabella con le intestazioni, celle, colonne (numero, x, larghezza) e righe (numero, y)
    /// in vista, riga di immissione, Σ, maniglia.
    area: Rect,
    cells: Rect,
    cols: Vec<(u16, i32, i32)>,
    rows: Vec<(u32, i32)>,
    bar: Rect,
    sum_btn: Rect,
    handle: Rect,
    /// Misure: corpo, altezza di riga, larghezza di una colonna normale.
    fs: i32,
    rh: i32,
    cw: i32,
    /// La barra degli strumenti: i pulsanti dove si cliccano, e se è salita nel titolo.
    tools: Vec<(u16, Rect)>,
    su: bool,
    /// Che cosa chiede al sistema, e il tasto da cui scende.
    ask: Option<u16>,
    /// Le linguette dei fogli, il «+», e il nome che si sta riscrivendo.
    tabs: Vec<Rect>,
    plus: Rect,
    rinomina: Option<TextField>,
    /// «Sostituisci con»: il campo, se ha i tasti, e dove stanno campo, Sostituisci, Tutti e ×.
    sost: Option<(TextField, bool)>,
    sost_r: [Rect; 4],
    /// La colonna del filtro di cui si è aperto il menu, e i suoi valori.
    fcol: u16,
    fvalori: Vec<String>,
    /// I caratteri installati, per il menu Carattere.
    famiglie: Vec<String>,
    /// La colonna da stringere al contenuto, al prossimo disegno.
    stringi: Option<u16>,
    /// Celle appena scritte o formattate: le loro colonne, se hanno la misura normale, si allargano ai numeri.
    allarga: Option<Area>,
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
    /// La nota aperta, e la sua cella.
    nota: Option<((u32, u16), Nota)>,
    /// Il grafico scelto, e dove stanno i grafici del foglio.
    grafico: Option<usize>,
    grafici_r: Vec<Rect>,
    copied: Option<Copied>,
    /// La versione del foglio che è sul disco.
    salvato: u32,
    import_failed: bool,
    /// Il file è come lo scrive Griglia: si salva al suo posto.
    own: bool,
    /// Come si chiama finché non ha un file.
    nome: &'static str,
    note: String,
    stat: String,
    /// Somma e media della selezione, ricalcolate solo se cambia la selezione o il foglio.
    sums: (usize, Area, u32, String),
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
    let nomi = || FUNCS.iter().map(|n| if it() { n.1 } else { n.0 });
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

fn it() -> bool {
    crate::lang::get() == Lang::It
}

fn range_of((r0, c0, r1, c1): Area) -> String {
    if (r0, c0) == (r1, c1) {
        cell_name(r0, c0)
    } else if r0 == 0 && r1 == MAXR - 1 {
        format!("{}:{}", col_name(c0), col_name(c1))
    } else if c0 == 0 && c1 == MAXC - 1 {
        format!("{}:{}", r0 + 1, r1 + 1)
    } else {
        format!("{}:{}", cell_name(r0, c0), cell_name(r1, c1))
    }
}

fn voce(v: &Voce) -> commenti::Voce {
    commenti::Voce { chi: v.chi.clone(), quando: v.quando, testo: v.testo.clone() }
}

/// I commenti di un foglio come li vuole l'xlsx.
fn celle(b: &Book, s: usize) -> Celle {
    b.notes(s).map(|((r, c), v)| ((r as usize, c as usize), v.iter().map(voce).collect())).collect()
}

/// Il foglio coi suoi commenti, nel formato del nome.
pub(crate) fn pacco(b: &Book, name: &str) -> Option<Vec<u8>> {
    let mut data = file::write(b, name).ok()?;
    if name.to_ascii_lowercase().ends_with(".xlsx") {
        for s in 0..b.sheets.len() {
            data = in_xlsx(data, s + 1, &celle(b, s))?;
        }
    }
    Some(data)
}

/// Legge un file, coi commenti dell'xlsx (l'ods li porta da sé).
fn apri(name: &str, data: &[u8]) -> Option<Book> {
    let mut b = file::read(name, data).ok()?;
    if name.to_ascii_lowercase().ends_with(".xlsx") {
        for s in 0..b.sheets.len() {
            for ((r, c), v) in da_xlsx(data, s + 1) {
                b.set_note(s, r as u32, c as u16, v.into_iter().map(|v| Voce { chi: v.chi, quando: v.quando, testo: v.testo }).collect());
            }
        }
        // I commenti letti non sono un gesto da annullare.
        b = b.senza_storia();
    }
    Some(b)
}

/// Le righe del primo foglio come si vedono (Gestionale).
pub(crate) fn tabella(name: &str, data: &[u8]) -> Option<Vec<Vec<String>>> {
    let b = file::read(name, data).ok()?;
    let (r1, c1) = b.sheets[0].used();
    Some((0..=r1.min(9999)).map(|r| (0..=c1.min(63)).map(|c| b.shown(0, r, c, it())).collect()).collect())
}

/// I riferimenti di una formula scritta, col loro colore (lo stesso nel testo e nella tabella): foglio, area, byte.
fn tinti(s: &str, th: &Theme) -> Vec<(Option<String>, Area, usize, usize, Color)> {
    let Some(f) = s.strip_prefix('=') else { return Vec::new() };
    let tinte = [th.accent, th.green, th.red, rgb(if th.dark { 0xB68CFF } else { 0x6A45D0 })];
    // Mentre si scrive la formula può non stare in piedi: si legge fin dove si può.
    let toks = (0..=f.len()).rev().filter(|&n| f.is_char_boundary(n)).find_map(|n| formula::lex(&f[..n])).unwrap_or_default();
    let mut viste: Vec<Area> = Vec::new();
    toks.into_iter().filter_map(|(t, a, z)| {
        let Tok::Ref(r) = t else { return None };
        let area = r.area();
        let k = viste.iter().position(|v| *v == area).unwrap_or_else(|| {
            viste.push(area);
            viste.len() - 1
        });
        Some((r.sheet, area, a + 1, z + 1, tinte[k % 4]))
    }).collect()
}

/// Come li vuole un campo: in caratteri.
fn colora(s: &str, th: &Theme) -> Vec<(usize, usize, Color)> {
    let n = |b: usize| s[..b].chars().count();
    tinti(s, th).into_iter().map(|t| (n(t.2), n(t.3), t.4)).collect()
}

/// Nomi che si continuano riempiendo, come gli elenchi di Calc.
const SERIE: [&[&str]; 4] = [
    &["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"],
    &["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
    &["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"],
    &["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"],
];

/// Il testo `k` posti dopo `t` in un elenco, o col numero in fondo cresciuto di `k`.
fn segue(t: &str, k: i64) -> Option<String> {
    let low = t.to_lowercase();
    for s in SERIE {
        if let Some(i) = s.iter().position(|n| *n == low) {
            let n = s[(i as i64 + k).rem_euclid(s.len() as i64) as usize];
            let big = t.chars().next().is_some_and(char::is_uppercase);
            return Some(n.chars().enumerate().map(|(i, c)| if i == 0 && big { c.to_uppercase().next().unwrap_or(c) } else { c }).collect());
        }
    }
    let base = t.trim_end_matches(|c: char| c.is_ascii_digit());
    let n: i64 = t[base.len()..].parse().ok()?;
    (!base.is_empty()).then(|| format!("{base}{}", (n + k).max(0)))
}

/// Testo raw centrato (lettere e numeri delle intestazioni, che non si traducono).
fn mid(p: &mut Painter, r: Rect, size: i32, s: &str, c: u32, wt: Weight) {
    let w = p.width_raw(size, s, Face::Ui, wt);
    p.text_raw(r.x + (r.w - w) / 2, r.y + (r.h - size * 5 / 4) / 2, size, s, c, Face::Ui, wt);
}

impl Griglia {
    pub fn new(fs: &Fs, file: Option<Id>) -> Self {
        let (mut book, mut failed, mut own) = (Book::new(), false, false);
        if let Some(id) = file {
            let loaded = fs.get(id).and_then(|n| {
                let data = match &n.kind {
                    Kind::Office(b) => &b[..],
                    Kind::Text(s) | Kind::Code(s) => s.as_bytes(),
                    _ => return None,
                };
                let b = apri(&n.name, data)?;
                Some((pacco(&b, &n.name).as_deref() == Some(data), b))
            });
            match loaded {
                Some((o, b)) => (own, book) = (o, b),
                None => failed = true,
            }
        }
        let note = if failed { say("Griglia non riesce ad aprirlo: il file è rotto o troppo grande. L'originale non cambia.", "Griglia can't open it: the file is damaged or too large. The original doesn't change.") } else { "" };
        let freeze = book.sheets[0].freeze;
        Self {
            file,
            salvato: book.version,
            posti: Vec::new(),
            book,
            s: 0,
            cur: (0, 0),
            anchor: (0, 0),
            top: freeze.0,
            left: freeze.1,
            tab_col: None,
            area: Rect::default(),
            cells: Rect::default(),
            cols: Vec::new(),
            rows: Vec::new(),
            bar: Rect::default(),
            sum_btn: Rect::default(),
            handle: Rect::default(),
            fs: 13,
            rh: 23,
            cw: 78,
            tools: Vec::new(),
            su: false,
            ask: None,
            tabs: Vec::new(),
            plus: Rect::default(),
            rinomina: None,
            sost: None,
            sost_r: Default::default(),
            stringi: None,
            fcol: 0,
            fvalori: Vec::new(),
            famiglie: Vec::new(),
            allarga: None,
            edit: None,
            errore: None,
            caret: false,
            viste: Default::default(),
            dove: 0,
            refpos: None,
            find: None,
            drag: Drag::None,
            nota: None,
            grafico: None,
            grafici_r: Vec::new(),
            copied: None,
            own,
            import_failed: failed,
            nome: "Senza titolo",
            note: note.into(),
            stat: String::new(),
            sums: (0, (0, 0, 0, 0), u32::MAX, String::new()),
        }
    }

    pub fn dirty(&self) -> bool {
        self.book.version != self.salvato
    }

    fn sel(&self) -> Area {
        let ((a, b), (c, d)) = (self.anchor, self.cur);
        (a.min(c), b.min(d), a.max(c), b.max(d))
    }

    /// La selezione fermata dove finisce quel che c'è: una colonna intera non fa un milione di celle.
    fn corta(&self) -> Area {
        let (r0, c0, mut r1, mut c1) = self.sel();
        let used = self.book.sheets[self.s].used();
        if r1 == MAXR - 1 { r1 = used.0.max(r0); }
        if c1 == MAXC - 1 { c1 = used.1.max(c0); }
        (r0, c0, r1, c1)
    }

    fn px(&self, c: u16) -> i32 {
        let w = self.book.sheets[self.s].widths.get(&c).map_or(LARGA, |&w| w as u32);
        ((w * self.cw as u32 / LARGA) as i32).max(8)
    }

    fn go(&mut self, r: u32, c: u16, extend: bool) {
        let (mut r, mut c) = (r.min(MAXR - 1), c.min(MAXC - 1));
        // Le righe filtrate si saltano, una cella unita si prende dal suo angolo.
        let extra = &self.book.sheets[self.s].extra;
        let su = r < self.cur.0;
        while extra.hidden.contains(&r) && r < MAXR - 1 {
            if su && r == 0 { break; }
            r = if su { r - 1 } else { r + 1 };
        }
        if let Some(a) = extra.unita(r, c).filter(|_| !extend) { (r, c) = (a.0, a.1); }
        self.cur = (r, c);
        if !extend { self.anchor = self.cur; }
        self.follow();
    }

    /// Righe intere che scorrono in vista.
    fn pagina(&self) -> u32 {
        ((self.cells.h / self.rh) as u32).saturating_sub(self.book.sheets[self.s].freeze.0).max(1)
    }

    fn follow(&mut self) {
        let (r, c) = self.cur;
        let (fr, fc) = self.book.sheets[self.s].freeze;
        if r >= fr {
            // La prima riga da cui `r` si vede ancora, contando solo quelle in vista.
            let hidden = &self.book.sheets[self.s].extra.hidden;
            let (mut t, mut n) = (r, 1);
            while n < self.pagina() && t > fr {
                t -= 1;
                n += !hidden.contains(&t) as u32;
            }
            self.top = self.top.min(r).max(t).max(fr);
        }
        if c >= fc {
            self.left = self.left.min(c).max(fc);
            let libero = (self.cells.w - (0..fc).map(|c| self.px(c)).sum::<i32>()).max(self.cw);
            while self.left < c && (self.left..=c).map(|c| self.px(c)).take(200).sum::<i32>() > libero { self.left += 1; }
        }
    }

    /// Colonne e righe in vista: prima quelle bloccate, poi quelle che scorrono.
    fn disponi(&mut self) {
        let (fr, fc) = self.book.sheets[self.s].freeze;
        let g = self.cells;
        let mut cols = Vec::new();
        let (mut x, mut c) = (g.x, 0u16);
        while x < g.r() && c < MAXC {
            if c == fc && self.left > c { c = self.left; }
            let w = self.px(c);
            cols.push((c, x, w));
            (x, c) = (x + w, c + 1);
        }
        let mut rows = Vec::new();
        let (mut y, mut r) = (g.y, 0u32);
        while y < g.b() && r < MAXR {
            if r == fr && self.top > r { r = self.top; }
            if !self.book.sheets[self.s].extra.hidden.contains(&r) {
                rows.push((r, y));
                y += self.rh;
            }
            r += 1;
        }
        (self.cols, self.rows) = (cols, rows);
    }

    /// Rettangolo dell'area sullo schermo, per quel che se ne vede.
    fn span(&self, (r0, c0, r1, c1): Area) -> Rect {
        let mut x = self.cols.iter().filter(|k| (c0..=c1).contains(&k.0));
        let mut y = self.rows.iter().filter(|k| (r0..=r1).contains(&k.0));
        let (Some(a), Some(b)) = (x.next(), y.next()) else { return Rect::default() };
        let (xr, yb) = (x.next_back().map_or(a.1 + a.2, |k| k.1 + k.2), y.next_back().map_or(b.1, |k| k.1) + self.rh);
        Rect::new(a.1, b.1, xr - a.1, yb - b.1)
    }

    /// Il riquadro di un grafico sullo schermo, anche se è fuori vista.
    fn riquadro(&self, g: &Grafico) -> Rect {
        let (fr, fc) = self.book.sheets[self.s].freeze;
        let (r, c) = g.pos;
        let largo = |a: u16, b: u16| (a..b).take(500).map(|c| self.px(c)).sum::<i32>();
        let x = self.cells.x + if c < fc { largo(0, c) } else { largo(0, fc) + if c >= self.left { largo(self.left, c) } else { -largo(c.max(fc), self.left) } };
        let nascoste = if r > self.top { self.book.sheets[self.s].extra.hidden.range(self.top..r).count() as i64 } else { 0 };
        let riga = if r < fr { r as i64 } else { fr as i64 + r as i64 - self.top as i64 - nascoste };
        let y = self.cells.y + riga.clamp(-10_000, 10_000) as i32 * self.rh;
        Rect::new(x, y, g.misura.0 as i32 * self.cw / 78, g.misura.1 as i32 * self.rh / 23)
    }

    /// Un grafico dai numeri scelti (o dal blocco attorno alla cella), accanto ai dati; con uno scelto, ne cambia il tipo.
    fn grafico_nuovo(&mut self, tipo: Tipo) {
        let mut tutti = self.book.sheets[self.s].grafici.clone();
        if let Some(g) = self.grafico.and_then(|i| tutti.get_mut(i)) {
            g.tipo = tipo;
        } else {
            let area = self.blocco();
            let (r0, c0, r1, _) = area;
            if self.book.serie(self.s, area, it()).serie.is_empty() || tutti.len() >= 16 {
                self.note = say("Scegli prima le celle coi numeri da mostrare.", "First select the cells with the numbers to show.").into();
                return;
            }
            let mut g = Grafico { tipo, area, titolo: String::new(), pos: (r0, self.book.sheets[self.s].used().1.saturating_add(2).min(MAXC - 1)), misura: (468, 276) };
            // Se di fianco non si vede, va sotto.
            if self.riquadro(&g).x + 200 > self.cells.r() { g.pos = (r1 + 2, c0); }
            tutti.push(g);
            self.grafico = Some(tutti.len() - 1);
        }
        self.book.set_grafici(self.s, tutti);
        self.done();
    }

    /// Le celle scelte; con una riga sola, il blocco di righe piene attorno (senza la riga dei totali).
    fn blocco(&self) -> Area {
        let (mut r0, mut c0, mut r1, mut c1) = self.corta();
        if r0 == r1 {
            let cells = &self.book.sheets[self.s].cells;
            let full = |r: u32| cells.range((r, 0)..=(r, MAXC - 1)).any(|x| !x.1.input.is_empty());
            while r0 > 0 && full(r0 - 1) { r0 -= 1; }
            while r1 + 1 < MAXR && full(r1 + 1) { r1 += 1; }
            (c0, c1) = (0, self.book.sheets[self.s].used().1);
            // Un titolo da solo sopra la tabella non ne fa parte.
            let piene = |r: u32| cells.range((r, 0)..=(r, MAXC - 1)).filter(|x| !x.1.input.is_empty()).count();
            while r0 < r1 && piene(r0) == 1 && piene(r0 + 1) > 1 { r0 += 1; }
            if r1 > r0 && (c0..=c1).any(|c| self.book.input(self.s, r1, c).to_ascii_uppercase().starts_with("=SUM(")) { r1 -= 1; }
        }
        (r0, c0, r1, c1)
    }

    fn extra(&mut self, f: impl FnOnce(&Book, &mut Extra)) {
        let mut e = self.book.sheets[self.s].extra.clone();
        f(&self.book, &mut e);
        self.book.set_extra(self.s, e);
        self.done();
    }

    /// Mette il filtro sul blocco (la prima riga sono i titoli), o lo toglie.
    fn filtro(&mut self) {
        let area = self.blocco();
        self.extra(|_, e| {
            e.hidden.clear();
            e.filtro = if e.filtro.is_some() { None } else { Some(Filtro { area, tieni: Default::default() }) };
        });
    }

    /// Spunta o toglie un valore della colonna del filtro (`None`: tutti).
    fn filtra(&mut self, k: Option<usize>) {
        let (s, col, tutti) = (self.s, self.fcol, self.fvalori.clone());
        let scelto = k.and_then(|k| tutti.get(k).cloned());
        self.extra(|book, e| {
            let Some(f) = &mut e.filtro else { return };
            match scelto {
                None => _ = f.tieni.remove(&col),
                Some(v) => {
                    let set = f.tieni.entry(col).or_insert_with(|| tutti.iter().cloned().collect());
                    if !set.remove(&v) { set.insert(v); }
                    if tutti.iter().all(|v| set.contains(v)) { f.tieni.remove(&col); }
                }
            }
            book.filtra(s, e, it());
        });
        self.go(self.cur.0, self.cur.1, false);
    }

    fn unisci(&mut self) {
        let sel = self.sel();
        let tocca = |a: &Area| a.0 <= sel.2 && a.2 >= sel.0 && a.1 <= sel.3 && a.3 >= sel.1;
        if self.book.sheets[self.s].extra.unite.iter().any(tocca) {
            return self.extra(|_, e| e.unite.retain(|a| !tocca(a)));
        }
        let (r0, c0, r1, c1) = sel;
        if (r0, c0) == (r1, c1) || r1 - r0 > 1000 || c1 - c0 > 100 {
            self.note = say("Scegli prima le celle da unire.", "First select the cells to merge.").into();
            return;
        }
        // Come Excel resta solo quel che c'è nell'angolo (o la prima cella piena), al centro.
        let piene: Vec<(u32, u16)> = self.book.sheets[self.s].cells.range((r0, 0)..=(r1, MAXC - 1)).filter(|x| (c0..=c1).contains(&x.0 .1) && !x.1.input.is_empty()).map(|x| *x.0).collect();
        let primo = piene.first().map(|&(r, c)| String::from(self.book.input(self.s, r, c))).unwrap_or_default();
        for (r, c) in piene { self.book.set(self.s, r, c, ""); }
        let style = Style { align: Align::Center, ..self.book.style(self.s, r0, c0) };
        self.book.put(self.s, r0, c0, &primo, style);
        self.extra(|_, e| e.unite.push(sel));
        self.go(r0, c0, false);
    }

    fn evidenzia(&mut self, k: Option<Regola>) {
        let (r0, c0, r1, c1) = self.corta();
        // Con una cella sola: la sua colonna nel blocco.
        let area = if (r0, c0) == (r1, c1) {
            let b = self.blocco();
            (b.0, c0, b.2.max(r0), c0)
        } else {
            (r0, c0, r1, c1)
        };
        self.extra(|_, e| {
            e.regole.retain(|&(a, q)| !(a.0 <= area.2 && a.2 >= area.0 && a.1 <= area.3 && a.3 >= area.1 && k.is_none_or(|k| k == q)));
            if let Some(k) = k { e.regole.push((area, k)); }
        });
    }

    fn regole_menu(&self) -> Vec<MenuItem> {
        let e = &self.book.sheets[self.s].extra;
        let mut v: Vec<MenuItem> = REGOLE_NOMI.iter().enumerate().map(|(i, n)| MenuItem::new(n, "", E_REGOLA + i as u16).on(e.regole.iter().any(|x| x.1 == REGOLE[i])).enabled(!self.import_failed)).collect();
        v.extend([MenuItem::sep(), MenuItem::new("Togli le evidenziazioni", "", E_VIA).enabled(!e.regole.is_empty())]);
        v
    }

    fn grafico_via(&mut self) {
        let mut tutti = self.book.sheets[self.s].grafici.clone();
        if let Some(i) = self.grafico.take().filter(|&i| i < tutti.len()) {
            tutti.remove(i);
            self.book.set_grafici(self.s, tutti);
            self.done();
        }
    }

    fn paint_grafici(&mut self, p: &mut Painter, th: &Theme) {
        let tutti = &self.book.sheets[self.s].grafici;
        let riquadri: Vec<Rect> = tutti.iter().map(|g| self.riquadro(g)).collect();
        let old = p.clip_to(self.cells);
        for (i, (g, &r)) in tutti.iter().zip(&riquadri).enumerate() {
            if r.intersect(&self.cells).w <= 0 || r.intersect(&self.cells).h <= 0 { continue; }
            p.rrect(r, 10, th.window);
            let (row, col) = (g.area.0, g.area.3);
            let fmt = self.book.style(self.s, row + 1, col).fmt;
            grafico::disegna(p, r, &g.titolo, g.tipo, &self.book.serie(self.s, g.area, it()), th, &|v| numfmt::format(v, fmt, it()));
            if self.grafico == Some(i) {
                p.stroke(r, 10, 2, th.accent);
                p.circle(r.r() - 3, r.b() - 3, 6, th.accent);
            } else {
                p.stroke(r, 10, 1, th.sep);
            }
        }
        p.restore(old);
        self.grafici_r = riquadri;
    }

    /// Il grafico sotto il punto, il più in alto.
    fn grafico_a(&self, x: i32, y: i32) -> Option<usize> {
        self.grafici_r.iter().rposition(|r| self.cells.contains(x, y) && r.inset(-6).contains(x, y))
    }

    /// Cella sotto il punto, anche appena fuori dalla tabella (il trascinamento scorre).
    fn near(&self, x: i32, y: i32) -> (u32, u16) {
        let c = if x < self.cells.x {
            self.left.saturating_sub(1)
        } else {
            self.cols.iter().find(|k| x < k.1 + k.2).map_or_else(|| self.cols.last().map_or(0, |k| k.0 + 1), |k| k.0)
        };
        let r = if y < self.cells.y {
            self.top.saturating_sub(1)
        } else {
            self.rows.iter().find(|k| y < k.1 + self.rh).map_or_else(|| self.rows.last().map_or(0, |k| k.0 + 1), |k| k.0)
        };
        (r.min(MAXR - 1), c.min(MAXC - 1))
    }

    /// Quel che si legge nella cella e com'è: 0 testo (a sinistra), 1 numero (a destra), 2 errore, 3 al centro.
    fn shown(&self, r: u32, c: u16) -> (String, u8) {
        let how = match self.book.value(self.s, r, c) {
            Value::Num(_) => 1,
            Value::Error(_) => 2,
            Value::Bool(_) => 3,
            _ => 0,
        };
        (self.book.shown(self.s, r, c, it()), how)
    }

    fn local(&self, r: u32, c: u16) -> String {
        self.book.local(self.s, r, c, it())
    }

    /// L'errore della cella scelta, e la formula raddrizzata se così dà un numero.
    fn rimedio(&mut self) -> Option<(String, Option<String>)> {
        let (r, c) = self.cur;
        let Value::Error(e) = self.book.value(self.s, r, c) else { return None };
        let m = say(e.message().0, e.message().1);
        if !self.book.input(self.s, r, c).starts_with('=') { return Some((m.into(), None)); }
        let t = raddrizza(&self.local(r, c));
        self.book.commit();
        self.book.enter(self.s, r, c, &t, it());
        let va = !matches!(self.book.value(self.s, r, c), Value::Error(_));
        self.book.rollback();
        // Col rimedio accanto basta dire che cos'è.
        Some(if va { (m.split(':').next().unwrap_or(m).into(), Some(t)) } else { (m.into(), None) })
    }

    /// Ctrl+freccia: fino in fondo al blocco pieno, o alla prossima cella piena, o al bordo.
    fn edge(&self, k: Key) -> (u32, u16) {
        let (r, c) = self.cur;
        let down = matches!(k, Key::Up | Key::Down);
        let fwd = matches!(k, Key::Down | Key::Right);
        let cells = &self.book.sheets[self.s].cells;
        // Le celle piene della stessa riga (o colonna), in ordine.
        let line: Vec<u32> = cells.iter().filter(|(k, v)| !v.input.is_empty() && if down { k.1 == c } else { k.0 == r }).map(|(k, _)| if down { k.0 } else { k.1 as u32 }).collect();
        let at = if down { r } else { c as u32 };
        let max = if down { MAXR - 1 } else { MAXC as u32 - 1 };
        let full = |v: u32| line.binary_search(&v).is_ok();
        let next = |v: u32| if fwd { (v < max).then(|| v + 1) } else { v.checked_sub(1) };
        let to = match next(at) {
            None => at,
            Some(n) if full(at) && full(n) => {
                let mut p = n;
                while let Some(n) = next(p).filter(|&n| full(n)) { p = n; }
                p
            }
            Some(_) => if fwd { line.iter().copied().find(|&v| v > at).unwrap_or(max) } else { line.iter().rev().copied().find(|&v| v < at).unwrap_or(0) },
        };
        if down { (to, c) } else { (r, to as u16) }
    }

    /// Segna le celle di cui guardare la larghezza al prossimo disegno.
    fn allarga(&mut self, a: Area) {
        let b = self.allarga.unwrap_or(a);
        self.allarga = Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
    }

    /// Chiude il gesto: un passo da annullare.
    fn done(&mut self) {
        self.book.commit();
    }

    fn undo_redo(&mut self, redo: bool) {
        let Some((s, r, c)) = self.book.undo(redo) else { return };
        self.vai_al_foglio(s.min(self.book.sheets.len() - 1));
        self.go(r, c, false);
    }

    fn vai_al_foglio(&mut self, s: usize) {
        if s != self.s {
            self.grafico = None;
            self.lascia_nota();
            self.posti.resize(self.posti.len().max(self.s + 1), ((0, 0), (0, 0), 0, 0));
            self.posti[self.s] = (self.cur, self.anchor, self.top, self.left);
            self.s = s;
            (self.cur, self.anchor, self.top, self.left) = self.posti.get(s).copied().unwrap_or_default();
            self.cols.clear();
            self.disponi();
            self.follow();
        }
    }

    /// Chiude la nota; quel che si stava scrivendo resta.
    fn lascia_nota(&mut self) {
        if let Some(v) = self.nota.as_mut().and_then(|n| n.1.lascia()) { self.nota_fa(Mossa::Frase(v)); }
    }

    fn nota_fa(&mut self, m: Mossa) {
        let Some((r, c)) = self.nota.as_ref().map(|n| n.0) else { return };
        let mut v = self.book.note(self.s, r, c).to_vec();
        match m {
            Mossa::Niente => return,
            Mossa::Frase(f) => v.push(Voce { chi: f.chi, quando: f.quando, testo: f.testo }),
            Mossa::Risolvi => v.clear(),
        }
        self.book.set_note(self.s, r, c, v);
        self.done();
    }

    /// Commenta la cella, o risponde al commento che c'è.
    fn commenta(&mut self, cx: &Ctx) {
        self.lascia_nota();
        self.anchor = self.cur;
        self.follow();
        self.nota = Some((self.cur, Nota::apri(cx, self.book.note(self.s, self.cur.0, self.cur.1).is_empty(), true)));
    }

    /// Va al commento dopo la cella scelta, e dopo l'ultimo al primo.
    fn prossimo(&mut self, cx: &Ctx) {
        let all: Vec<(u32, u16)> = self.book.notes(self.s).map(|x| x.0).collect();
        let Some(&k) = all.iter().find(|&&k| k > self.cur).or(all.first()) else { return };
        self.lascia_nota();
        self.go(k.0, k.1, false);
        self.nota = Some((k, Nota::apri(cx, false, false)));
    }

    fn begin(&mut self, keep: bool) {
        if self.import_failed || self.edit.is_some() { return; }
        let mut e = if keep { TextField::new(&self.local(self.cur.0, self.cur.1)) } else { TextField::default() };
        self.viste[0].take();
        e.vista = self.viste[0].clone();
        self.edit = Some(e);
        (self.caret, self.dove) = (keep, 0);
        self.refpos = None;
    }

    /// Scrive la cella in modifica.
    fn commit(&mut self) {
        let Some(e) = self.edit.take() else { return };
        self.note.clear();
        let (r, c) = self.cur;
        if e.text != self.local(r, c) {
            self.book.enter(self.s, r, c, &e.text, it());
            self.done();
            self.allarga((r, c, r, c));
        }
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
        self.refpos == Some(e.cur) || e.cur > 0 && "=(+-*/;,:<>&^".contains(v[e.cur - 1]) && v.get(e.cur).is_none_or(|c| !c.is_alphanumeric() && *c != '(')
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
            if !q.is_empty() && e.text[..e.text.len() - q.len()].ends_with(|c| "=(+-*/;,:<>&^ ".contains(c)) {
                v.extend(FUNCS.iter().map(|f| (if it() { f.1 } else { f.0 }, say(f.2, f.3))).filter(|f| f.0.to_lowercase().starts_with(&basso)).take(8).map(|(f, fa)| [f.into(), fa.into(), format!("{f}(")]));
            }
        } else if q.chars().count() > 1 {
            let (r, c) = self.cur;
            let cells = &self.book.sheets[self.s].cells;
            for (k, x) in cells.iter().filter(|(k, _)| k.1 == c && k.0 != r) {
                let t: &str = &x.input;
                if v.len() < 6 && t.len() > q.len() && !t.starts_with('=') && t.parse::<f64>().is_err() && t.to_lowercase().starts_with(&basso) && !v.iter().any(|x: &[String; 3]| x[0] == t) {
                    let _ = k;
                    v.push([t.into(), String::new(), t.into()]);
                }
            }
        }
        (q.chars().count(), v)
    }

    fn copy(&mut self, cx: &mut Ctx, cut: bool) {
        let (r0, c0, r1, c1) = self.corta();
        let (mut text, mut cells) = (String::new(), Vec::new());
        for r in r0..=r1 {
            if r > r0 { text.push('\n'); }
            for c in c0..=c1 {
                if c > c0 { text.push('\t'); }
                text.push_str(&self.book.shown(self.s, r, c, it()));
                // I commenti seguono le celle tagliate; quelle copiate no.
                let mut x = self.book.cell(self.s, r, c).cloned();
                if let (Some(x), false) = (&mut x, cut) { x.note = None; }
                cells.push(x);
            }
        }
        cx.clip.clone_from(&text);
        self.copied = Some((text, (r0, c0), c1 - c0 + 1, cells, cut));
    }

    /// Celle copiate da qui (coi riferimenti spostati e i formati), o testo d'altre app a schede e righe.
    /// Un'area scelta più grande di quel che si incolla si riempie a ripetizione, come in Calc.
    fn paste(&mut self, clip: &str) {
        let (r0, c0, r1, c1) = self.corta();
        let mut end = (r0, c0);
        if let Some((_, at, w, cells, cut)) = self.copied.as_ref().filter(|k| k.0 == clip).cloned() {
            let h = cells.len() as u32 / w as u32;
            let volte = |sel: u32, n: u32| if sel % n == 0 && !cut { sel / n } else { 1 };
            let (ky, kx) = (volte(r1 - r0 + 1, h), volte((c1 - c0) as u32 + 1, w as u32));
            for k in 0..cells.len() as u32 * ky * kx {
                let (dr, dc) = (k / (w as u32 * kx), k % (w as u32 * kx));
                let (sr, sc) = (dr % h, (dc % w as u32) as u16);
                let (r, c) = (r0.saturating_add(dr), c0.saturating_add(dc as u16));
                if r >= MAXR || c >= MAXC { continue; }
                let src = cells[(sr * w as u32 + sc as u32) as usize].as_ref();
                let new = if cut { src.cloned() } else { src.map(|x| Book::moved(x, r as i64 - (at.0 + sr) as i64, c as i64 - (at.1 + sc) as i64)) };
                // Il commento di dove si incolla resta, se non ne arriva un altro.
                let mut new = new;
                if let Some(old) = self.book.cell(self.s, r, c).and_then(|x| x.note.clone()) {
                    new.get_or_insert_with(Cell::default).note.get_or_insert(old);
                }
                self.book.place(self.s, r, c, new);
                end = (end.0.max(r), end.1.max(c));
            }
            // Le celle tagliate si incollano una volta sola.
            if cut { self.copied = None; }
        } else {
            let t = clip.replace(|c: char| c.is_control() && c != '\n' && c != '\t', "");
            for (i, l) in t.lines().enumerate().take(100_000) {
                for (j, v) in l.split('\t').enumerate().take(1000) {
                    let (r, c) = (r0 + i as u32, c0.saturating_add(j as u16));
                    if r < MAXR && c < MAXC {
                        self.book.enter(self.s, r, c, v, it());
                        end = (end.0.max(r), end.1.max(c));
                    }
                }
            }
        }
        self.done();
        self.allarga((r0, c0, end.0, end.1));
        self.anchor = (r0, c0);
        self.go(end.0, end.1, true);
    }

    /// Svuota le celle scelte; formati e commenti restano, come «Cancella il contenuto».
    fn clear(&mut self) {
        let (r0, c0, r1, c1) = self.corta();
        let full: Vec<(u32, u16)> = self.book.sheets[self.s].cells.range((r0, 0)..=(r1, MAXC - 1)).map(|k| *k.0).filter(|k| (c0..=c1).contains(&k.1)).collect();
        for (r, c) in full {
            self.book.set(self.s, r, c, "");
        }
        self.done();
    }

    /// Cambia lo stile delle celle scelte (anche vuote; una colonna intera si ferma a un migliaio di righe).
    fn stile(&mut self, f: impl Fn(&mut Style)) {
        self.commit();
        let (r0, c0, mut r1, mut c1) = self.sel();
        let used = self.book.sheets[self.s].used();
        if r1 == MAXR - 1 { r1 = used.0.max(999); }
        if c1 == MAXC - 1 { c1 = used.1.max(51); }
        if (r1 - r0 + 1) as u64 * (c1 - c0 + 1) as u64 > 200_000 {
            (r1, c1) = (r1.min(used.0.max(r0)), c1.min(used.1.max(c0)));
        }
        for r in r0..=r1 {
            for c in c0..=c1 {
                let mut s = self.book.style(self.s, r, c);
                f(&mut s);
                let input = String::from(self.book.input(self.s, r, c));
                self.book.put(self.s, r, c, &input, s);
            }
        }
        self.done();
        self.allarga((r0, c0, r1, c1));
    }

    /// Riempie l'area dalle prime `n` righe (o colonne): con `series` (la maniglia, come Calc) numeri, date e nomi
    /// continuano la serie; il resto si copia coi riferimenti spostati (Ctrl+D, Ctrl+R).
    fn fill(&mut self, (r0, c0, r1, c1): Area, down: bool, n: u32, series: bool) {
        let len = if down { r1 - r0 + 1 } else { (c1 - c0) as u32 + 1 };
        let lines = if down { (c1 - c0) as u32 + 1 } else { r1 - r0 + 1 };
        for line in 0..lines.min(16_384) {
            let at = |k: u32| if down { (r0 + k, c0 + line as u16) } else { (r0 + line, c0 + k as u16) };
            let src: Vec<Option<Cell>> = (0..n).map(|k| self.book.cell(self.s, at(k).0, at(k).1).cloned()).collect();
            // Numeri scritti a mano: la serie ha il passo tra il primo e l'ultimo (una cella sola: un giorno per le
            // date, un numero in più per i numeri).
            let nums: Option<Vec<f64>> = src.iter().map(|x| x.as_ref().filter(|x| series && !x.input.starts_with('=')).and_then(|x| x.input.parse().ok())).collect();
            let data = src.first().and_then(|x| x.as_ref()).is_some_and(|x| matches!(x.style.fmt.kind, Formato::Date));
            for k in n..len.min(100_000) {
                let (r, c) = at(k);
                let from = (k % n) as usize;
                let (sr, sc) = at(k % n);
                let mut new = src[from].as_ref().map(|x| Book::moved(x, r as i64 - sr as i64, c as i64 - sc as i64));
                if let Some(x) = &mut new {
                    x.note = None;
                    match &nums {
                        Some(v) if n > 1 || data || series => {
                            let step = if n > 1 { (v[v.len() - 1] - v[0]) / (n - 1) as f64 } else { 1.0 };
                            x.input = format!("{}", ((v[0] + step * k as f64) * 1e9 + 0.5f64.copysign(v[0] + step * k as f64)) as i64 as f64 / 1e9).into();
                        }
                        _ if series && !x.input.starts_with('=') => {
                            if let Some(t) = segue(&x.input, (k - from as u32) as i64 / n as i64 * if n == 1 { 1 } else { n as i64 }) { x.input = t.into(); }
                        }
                        _ => {}
                    }
                }
                self.book.place(self.s, r, c, new);
            }
        }
        self.done();
    }

    /// Somma automatica: con più celle scelte, la somma sotto ogni colonna; con una, la formula
    /// sui numeri sopra (o a sinistra) da confermare con Invio, come Calc.
    fn autosum(&mut self) {
        let (r0, c0, r1, c1) = self.corta();
        if (r0, c0) != (r1, c1) {
            if r1 + 1 >= MAXR { return; }
            for c in c0..=c1 {
                let style = Style { bold: false, ..self.book.style(self.s, r1, c) };
                self.book.put(self.s, r1 + 1, c, &format!("=SUM({})", range_of((r0, c, r1, c))), style);
            }
            self.done();
            self.anchor = (r1 + 1, c0);
            self.go(r1 + 1, c1, true);
            return;
        }
        let num = |r: u32, c: u16| matches!(self.book.value(self.s, r, c), Value::Num(_));
        let (r, c) = self.cur;
        let found = if r > 0 && num(r - 1, c) {
            let mut a = r - 1;
            while a > 0 && num(a - 1, c) { a -= 1; }
            Some((a, c, r - 1, c))
        } else if c > 0 && num(r, c - 1) {
            let mut a = c - 1;
            while a > 0 && num(r, a - 1) { a -= 1; }
            Some((r, a, r, c - 1))
        } else {
            None
        };
        let f = translate(&format!("=SUM({})", found.map_or(String::new(), range_of)), if it() { Dir::ToIt } else { Dir::Tidy });
        self.edit = None;
        self.begin(false);
        if let Some(e) = &mut self.edit {
            e.set(&f);
            if found.is_none() { e.cur -= 1; }
        }
        self.caret = true;
    }

    /// Ordina le righe scelte; con una cella sola, il blocco di righe piene attorno (la riga
    /// d'intestazione resta in cima, quella dei totali in fondo). Chiave: la colonna attiva.
    fn sort(&mut self, desc: bool) {
        let key = self.cur.1;
        let filtro = self.book.sheets[self.s].extra.filtro.as_ref().map(|f| f.area);
        let (mut r0, c0, mut r1, c1) = match filtro {
            // Col filtro si ordina la sua tabella, titoli e totali fermi.
            Some(a) => (a.0 + 1, a.1, a.2.min(self.book.sheets[self.s].used().0), a.3),
            None => self.blocco(),
        };
        if self.corta().0 == self.corta().2 {
            let riga_somma = |r: u32| (c0..=c1).any(|c| self.book.input(self.s, r, c).to_ascii_uppercase().starts_with("=SUM("));
            while r1 > r0 && riga_somma(r1) { r1 -= 1; }
            let text_row = |r: u32| (c0..=c1).all(|c| !matches!(self.book.value(self.s, r, c), Value::Num(_)));
            if filtro.is_none() && r1 > r0 && text_row(r0) && !text_row(r0 + 1) { r0 += 1; }
        }
        self.book.sort(self.s, (r0, c0, r1, c1), key, desc);
        if filtro.is_some() {
            let s = self.s;
            self.extra(|book, e| book.filtra(s, e, it()));
        }
        self.anchor = (r0, c0);
        self.cur = (r1, c1);
    }

    /// Le celle col testo cercato, per righe.
    fn trovate(&self, needle: &str) -> Vec<(u32, u16)> {
        let n = needle.to_lowercase();
        self.book.sheets[self.s].cells.iter().filter(|(_, x)| !x.input.is_empty()).map(|x| *x.0).filter(|&(r, c)| self.local(r, c).to_lowercase().contains(&n) || self.book.shown(self.s, r, c, it()).to_lowercase().contains(&n)).collect()
    }

    /// Prossima cella col testo cercato (Maiusc: la precedente), e quante sono.
    fn find_step(&mut self, back: bool) {
        let Some(needle) = self.find.as_ref().map(|f| f.0.text.clone()).filter(|n| !n.is_empty()) else { return };
        let hits = self.trovate(&needle);
        let i = if back { hits.iter().rposition(|&k| k < self.cur).or(hits.len().checked_sub(1)) } else { hits.iter().position(|&k| k > self.cur).or((!hits.is_empty()).then_some(0)) };
        if let Some(i) = i { self.go(hits[i].0, hits[i].1, false); }
        if let Some(f) = &mut self.find { f.1 = Some((i.map_or(0, |i| i + 1), hits.len())); }
    }

    /// Sostituisce il testo cercato nella cella scelta (e va alla prossima), o in tutte.
    fn sostituisci(&mut self, tutte: bool) {
        let Some(needle) = self.find.as_ref().map(|f| f.0.text.to_lowercase()).filter(|n| !n.is_empty()) else { return };
        let Some(with) = self.sost.as_ref().map(|s| s.0.text.clone()) else { return };
        let hits = self.trovate(&needle);
        let which: Vec<(u32, u16)> = if tutte { hits.clone() } else { hits.iter().copied().filter(|&k| k == self.cur).collect() };
        let mut n = 0;
        for (r, c) in which {
            let old = self.local(r, c);
            // Senza badare alle maiuscole.
            let (mut new, mut rest) = (String::new(), &old[..]);
            while let Some(ch) = rest.chars().next() {
                let k = needle.chars().count();
                let end = rest.char_indices().nth(k).map_or(rest.len(), |x| x.0);
                if rest[..end].to_lowercase() == needle {
                    new.push_str(&with);
                    rest = &rest[end..];
                } else {
                    new.push(ch);
                    rest = &rest[ch.len_utf8()..];
                }
            }
            if new != old {
                self.book.enter(self.s, r, c, &new, it());
                n += 1;
            }
        }
        self.done();
        if tutte { self.note = format!("{} {n}", say("Sostituite:", "Replaced:")); } else { self.find_step(false); }
    }

    /// Salva nei Documenti: il proprio file al suo posto, il resto (un file d'altri, di un'altra cartella, un CSV che
    /// adesso ha formati o commenti) come foglio nuovo accanto, senza toccare l'originale. La cella in modifica ci va
    /// com'è, senza chiudere la modifica.
    fn save(&mut self, cx: &mut Ctx) {
        let (r, c) = self.cur;
        let typed = self.edit.as_ref().map(|e| e.text.clone()).filter(|t| *t != self.local(r, c));
        self.done();
        let era = self.file.filter(|&f| cx.fs.exists(f)).map(|f| cx.fs.node(f).name.clone());
        let ext = |n: &String| n.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_lowercase());
        let era_ext = era.as_ref().map(ext).unwrap_or_default();
        if let Some(t) = &typed { self.book.enter(self.s, r, c, t, it()); }
        let kind = match &*era_ext {
            "csv" if fits_csv(&self.book) => "csv",
            // In ods non scriviamo grafici, filtri, unioni ed evidenziazioni: con uno di questi si salva in xlsx.
            "ods" if self.book.sheets.iter().all(|s| s.grafici.is_empty() && s.extra == Extra::default()) => "ods",
            _ => "xlsx",
        };
        let data = pacco(&self.book, &format!("x.{kind}"));
        if typed.is_some() { self.book.rollback(); }
        let Some(data) = data else {
            self.note = say("Non riesco a scriverlo: è troppo grande.", "Can't write it: it's too large.").into();
            return;
        };
        let docs = cx.fs.docs;
        let own = self.file.filter(|&f| era.is_some() && cx.fs.node(f).parent == docs && kind == era_ext && (kind == "csv" || self.own));
        let name = match (own, &era) {
            (Some(_), Some(n)) => n.clone(),
            _ => {
                let n = era.as_deref().unwrap_or(tr(self.nome));
                cx.fs.free_name(docs, &format!("{}.{kind}", n.rsplit_once('.').map_or(n, |(s, _)| s)))
            }
        };
        if cx.office_store.is_some_and(|w| !w(&name, &data, own.is_some())) {
            office_files::notify(cx, AppKind::Griglia, "Salvataggio su disco non riuscito. Le modifiche restano nella finestra.");
            return;
        }
        let f = own.unwrap_or_else(|| {
            if self.file.is_some() {
                self.note = if era_ext == "csv" && kind != "csv" {
                    format!("{} {name}: {}", say("Ora è", "Now it's"), say("un CSV non tiene formati e commenti.", "a CSV can't hold formats and comments."))
                } else {
                    format!("{} {name}: {}", say("Salvato nei Documenti come", "Saved in Documents as"), say("l'originale resta com'era.", "the original stays as it was."))
                };
            }
            cx.fs.add(docs, &name, Kind::Office(Vec::new()), 0, cx.now_min)
        });
        let n = cx.fs.node_mut(f);
        (n.size, n.mtime, n.kind) = (data.len() as u64, cx.now_min, Kind::Office(data));
        (self.file, self.own) = (Some(f), kind != "csv");
        if typed.is_none() { self.salvato = self.book.version; }
    }

    fn export(&mut self, cx: &mut Ctx, ext: &str) {
        let Some(data) = pacco(&self.book, &format!("x.{ext}")) else {
            self.note = say("Esportazione non riuscita.", "Export failed.").into();
            return;
        };
        if let Some(id) = office_files::save_copy(cx, AppKind::Griglia, self.file, data, ext) {
            self.note = format!("{} {}", say("Esportato nei Documenti:", "Exported to Documents:"), cx.fs.node(id).name);
        }
    }

    /// Tasti della cella in modifica: Invio, Tab e frecce la scrivono e si spostano.
    fn edit_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Esc => self.edit = None,
            Key::Enter | Key::Tab | Key::Up | Key::Down => {
                self.commit();
                self.nav(k, Mods { shift: m.shift, ..Mods::NONE });
            }
            Key::Left | Key::Right | Key::Home | Key::End if !self.caret && self.edit.as_ref().is_some_and(|e| e.scelta().is_none() && e.cur == e.text.chars().count()) => {
                self.commit();
                self.nav(k, m);
            }
            _ => {
                let Some(e) = &mut self.edit else { return false };
                let paste = matches!(k, Key::Char('v' | 'V')) && m.cmd();
                let add: Vec<Key> = if paste { cx.clip.lines().next().unwrap_or("").chars().take(4096).map(Key::Char).collect() } else { vec![k] };
                let m = if paste { Mods::NONE } else { m };
                for k in add {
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
        // Da una cella unita si esce dal lato giusto.
        let (r, c) = match self.book.sheets[self.s].extra.unita(r, c) {
            Some(a) if !ctrl && matches!(k, Key::Down | Key::Enter) && !m.shift => (a.2, c),
            Some(a) if !ctrl && matches!(k, Key::Right | Key::Tab) && !m.shift => (r, a.3),
            _ => (r, c),
        };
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
            Key::End if ctrl => self.book.sheets[self.s].used(),
            Key::End => (r, self.book.sheets[self.s].cells.range((r, 0)..=(r, MAXC - 1)).rev().find(|x| !x.1.input.is_empty()).map_or(0, |x| x.0 .1)),
            Key::PgUp => (r.saturating_sub(self.pagina()), c),
            Key::PgDn => (r + self.pagina(), c),
            _ => return false,
        };
        self.go(to.0, to.1, m.shift && !matches!(k, Key::Enter | Key::Tab));
        true
    }

    /// La riga della barra degli strumenti, da `x`, `y`, larga al più `w`: quel che non sta va sotto «⋯».
    fn paint_tools(&mut self, p: &mut Painter, x: i32, y: i32, w: i32, hit_y: i32, th: &Theme, ic: &mut crate::icons::Icons) {
        self.tools.clear();
        let st = self.book.style(self.s, self.cur.0, self.cur.1);
        let full: i32 = BARRA.iter().map(|b| b.1).sum();
        let limit = if full <= w { x + w } else { x + w - 32 };
        let (mut at, mut tagliata) = (x, false);
        for (id, bw) in BARRA {
            if at + bw > limit {
                tagliata = true;
                break;
            }
            let r = Rect::new(at, y, bw, 30);
            at += bw;
            if id == 0 {
                if bw > 4 { p.fill(Rect::new(r.cx(), r.y + 7, 1, 16), th.sep); }
                continue;
            }
            let on = match id {
                BOLD => st.bold,
                ITALIC => st.italic,
                UNDER => st.underline,
                A_LEFT => st.align == Align::Left,
                A_CENTER => st.align == Align::Center,
                A_RIGHT => st.align == Align::Right,
                EURO => st.fmt.kind == Formato::Currency,
                PERCENT => st.fmt.kind == Formato::Percent,
                BORDI => st.border,
                GRAFICO => self.grafico.is_some(),
                FILTRO => self.book.sheets[self.s].extra.filtro.is_some(),
                UNISCI => self.book.sheets[self.s].extra.unita(self.cur.0, self.cur.1).is_some(),
                _ => false,
            };
            let off = id == UNDO && !self.book.can_undo() || id == REDO && !self.book.can_redo();
            let hot = !off && p.tocco(r) > 0;
            if on || hot { p.rrect(r, 8, if on { th.sel_soft } else { th.hover }); }
            let ink = if off { th.spento } else if on { th.accent } else { th.text };
            let fs = self.fs + 2;
            let ty = r.y + (r.h - fs * 5 / 4) / 2;
            let word = |p: &mut Painter, s: &str, size: i32, wt: Weight| {
                let lw = p.width_raw(size, s, Face::Ui, wt);
                p.text_raw(r.cx() - lw / 2, r.y + (r.h - size * 5 / 4) / 2, size, s, ink, Face::Ui, wt);
                lw
            };
            match id {
                UNDO => draw_sym(p, ic, Sym::Undo, r.centered(18, 18), ink),
                REDO => draw_sym(p, ic, Sym::Redo, r.centered(18, 18), ink),
                BOLD => _ = word(p, say("G", "B"), fs, Weight::Bold),
                ITALIC => {
                    p.slant = 200;
                    word(p, say("C", "I"), fs, Weight::Regular);
                    p.slant = 0;
                }
                UNDER => {
                    let lw = word(p, say("S", "U"), fs, Weight::Regular);
                    p.fill(Rect::new(r.cx() - lw / 2, ty + fs * 5 / 4, lw, 1), ink);
                }
                A_LEFT | A_CENTER | A_RIGHT => {
                    for (i, lw) in [16, 10, 14, 8].into_iter().enumerate() {
                        let lx = match id { A_LEFT => r.cx() - 8, A_CENTER => r.cx() - lw / 2, _ => r.cx() + 8 - lw };
                        p.fill(Rect::new(lx, r.y + 8 + i as i32 * 4, lw, 2), ink);
                    }
                }
                NUMERI => _ = word(p, "123 ▾", self.fs, Weight::Regular),
                EURO => _ = word(p, "€", fs, Weight::Regular),
                PERCENT => _ = word(p, "%", fs, Weight::Regular),
                DEC_MENO => _ = word(p, say(",0 −", ".0 −"), self.fs - 1, Weight::Regular),
                DEC_PIU => _ = word(p, say(",00 +", ".00 +"), self.fs - 2, Weight::Regular),
                TINTA => {
                    word(p, "A", fs, Weight::Bold);
                    p.fill(Rect::new(r.cx() - 8, r.b() - 6, 16, 3), if st.color == 0 { th.text } else { rgb(st.color & 0xFF_FFFF) });
                }
                FONDO => {
                    let q = r.centered(16, 16);
                    p.rrect(q, 4, if st.fill == 0 { th.field } else { rgb(st.fill & 0xFF_FFFF) });
                    p.stroke(q, 4, 1, ink);
                }
                GRAFICO => {
                    for (k, h) in [8, 14, 11].into_iter().enumerate() {
                        p.fill(Rect::new(r.cx() - 8 + k as i32 * 6, r.cy() + 7 - h, 4, h), ink);
                    }
                }
                UNISCI => {
                    p.stroke(Rect::new(r.cx() - 9, r.cy() - 6, 18, 12), 2, 1, ink);
                    p.fill(Rect::new(r.cx() - 6, r.cy() - 1, 12, 2), ink);
                }
                // L'imbuto.
                FILTRO => {
                    for (k, w) in [16, 12, 8, 3, 3].into_iter().enumerate() {
                        p.fill(Rect::new(r.cx() - w / 2, r.cy() - 7 + k as i32 * 3, w, 2), ink);
                    }
                }
                EVIDENZIA => {
                    for (k, c) in [0xF8696B, 0xFFCF40, 0x63BE7B].into_iter().enumerate() {
                        p.rrect(Rect::new(r.cx() - 8, r.cy() - 8 + k as i32 * 6, 16, 4), 2, rgb(c));
                    }
                }
                _ => {
                    let q = r.centered(16, 16);
                    p.stroke(q, 1, 1, ink);
                    p.fill(Rect::new(q.cx(), q.y, 1, q.h), ink);
                    p.fill(Rect::new(q.x, q.cy(), q.w, 1), ink);
                }
            }
            if !off { self.tools.push((id, Rect::new(r.x, hit_y, r.w, r.h))); }
        }
        if tagliata {
            let r = Rect::new(x + w - 30, y, 30, 30);
            if p.tocco(r) > 0 { p.rrect(r, 8, th.hover); }
            for k in 0..3 { p.circle(r.cx() - 6 + k * 6, r.cy(), 2, th.text); }
            self.tools.push((ALTRI, Rect::new(r.x, hit_y, r.w, r.h)));
        }
    }

    /// Le linguette dei fogli e il «+», in basso.
    fn paint_tabs(&mut self, p: &mut Painter, r: Rect, focus: bool, th: &Theme) {
        p.fill(r, th.window);
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        let small = th.fs_small;
        let h = r.h - 6;
        let widths: Vec<i32> = self.book.sheets.iter().map(|s| p.width_raw(small, &s.name, Face::Ui, Weight::Bold) + 24).collect();
        // Se non ci stanno tutte, si parte da quella che fa vedere la scelta.
        let room = r.w - h - 16;
        let mut first = 0;
        while first < self.s && widths[first..=self.s].iter().map(|w| w + 2).sum::<i32>() > room { first += 1; }
        let mut x = r.x + 6;
        self.tabs = vec![Rect::default(); self.book.sheets.len()];
        for (i, sheet) in self.book.sheets.iter().enumerate().skip(first) {
            let w = widths[i].min(room);
            if x + w > r.x + 6 + room { break; }
            let t = Rect::new(x, r.y + 3, w, h);
            let on = i == self.s;
            if on || p.tocco(t) > 0 { p.rrect(t, h / 2, if on { th.sel_soft } else { th.hover }); }
            match &self.rinomina {
                Some(f) if on => f.draw(p, t, focus, th),
                _ => mid(p, t, small, &sheet.name, if on { th.text } else { th.text2 }, if on { Weight::Bold } else { Weight::Regular }),
            }
            self.tabs[i] = t;
            x += w + 2;
        }
        self.plus = Rect::new(x + 2, r.y + 3, h, h);
        if p.tocco(self.plus) > 0 { p.rrect(self.plus, h / 2, th.hover); }
        mid(p, self.plus, th.fs, "+", th.text2, Weight::Regular);
    }

    fn rinomina_fine(&mut self, tieni: bool) {
        if let Some(f) = self.rinomina.take() {
            if tieni && !self.book.rename_sheet(self.s, &f.text) {
                self.note = say("Quel nome non va: è vuoto, già usato, o ha : \\ / ? * [ ].", "That name won't do: empty, taken, or has : \\ / ? * [ ].").into();
            }
        }
    }

    /// Lo strumento premuto: quelli che chiedono un menu o un colore passano dal sistema.
    fn strumento(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            NUMERI | TINTA | FONDO | ALTRI | GRAFICO | EVIDENZIA => {
                self.commit();
                self.ask = Some(id);
            }
            _ => self.menu(cx, id),
        }
    }

    fn tipi_menu(&self) -> Vec<MenuItem> {
        let ora = self.grafico.and_then(|i| self.book.sheets[self.s].grafici.get(i)).map(|g| g.tipo);
        TIPI.iter().zip(NOMI).enumerate().map(|(i, (&t, n))| MenuItem::new(n, "", G_TIPO + i as u16).on(ora == Some(t)).enabled(!self.import_failed)).collect()
    }

    fn formato_menu(&self) -> Vec<MenuItem> {
        let now = self.book.style(self.s, self.cur.0, self.cur.1).fmt.kind;
        FORMATI.iter().enumerate().map(|(i, f)| MenuItem::new(f.0, "", F_BASE + i as u16).on(f.1.kind == now)).collect()
    }
}

impl App for Griglia {
    fn stato(&self) -> Stato {
        Stato::da(self.file.is_some(), self.dirty())
    }
    fn kind(&self) -> AppKind {
        AppKind::Griglia
    }

    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| self.nome.into())
    }

    fn size(&self) -> (i32, i32) {
        (860, 540)
    }

    fn min_size(&self) -> (i32, i32) {
        (345, 245)
    }

    fn modelli(&self) -> (&'static [&'static str], (i32, i32)) {
        (&["Vuoto", "Spese del mese", "Preventivo", "Ore di lavoro"], (148, 96))
    }
    fn modello(&mut self, k: usize, _ora: u32) {
        self.nome = self.modelli().0[k];
        // Le colonne coi soldi, per modello.
        let soldi: [(u16, u16); 3] = [(1, 3), (2, 3), (9, 9)];
        for (r, l) in modelli()[k - 1].split('\n').enumerate() {
            for (c, t) in l.split('|').enumerate() {
                let mut style = Style { bold: r == 0 || l.starts_with(say("Totale", "Total")), ..Style::default() };
                if r > 0 && (soldi[k - 1].0..=soldi[k - 1].1).contains(&(c as u16)) && !(k == 2 && l.starts_with(say("IVA", "VAT"))) { style.fmt = FORMATI[2].1; }
                self.book.put(0, r as u32, c as u16, t, style);
            }
        }
        // Il modello è il punto di partenza: non si annulla.
        self.book = core::mem::take(&mut self.book).senza_storia();
        self.book.version = self.book.version.wrapping_add(1);
    }

    /// Le prime celle: le parole a sinistra, i numeri a destra, la prima riga in testa.
    fn in_piccolo(&self, p: &mut Painter, r: Rect, th: &Theme) {
        let (cols, rh) = (self.book.sheets[0].used().1.clamp(3, 5) as i32 + 1, 10);
        let (w, muto) = (r.w / cols, |k| mix(th.window, th.text, k));
        p.fill(Rect::new(r.x + 1, r.y + 4, r.w - 2, rh), mix(th.window, th.accent, 40));
        for i in 0..(r.h - 6) / rh {
            let y = r.y + 4 + i * rh;
            p.fill(Rect::new(r.x + 1, y + rh - 1, r.w - 2, 1), th.sep);
            for c in 0..cols {
                let (t, tipo) = self.shown(i as u32, c as u16);
                let l = (t.chars().count() as i32 * 5 / 2).min(w - 8);
                if l > 0 {
                    p.fill(Rect::new(if tipo > 0 { r.x + (c + 1) * w - 4 - l } else { r.x + c * w + 6 }, y + 3, l, 3), muto(if i == 0 { 220 } else if c == 0 { 150 } else { 90 }));
                }
            }
        }
    }

    fn riga(&self, _p: &mut Painter, _th: &Theme) -> Option<[i32; 5]> {
        Some([8, 4, BARRA.iter().map(|b| b.1).sum(), 30, BARRA_H])
    }
    fn riga_su(&mut self, su: bool, _dx: i32) {
        self.su = su;
    }
    fn draw_riga(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        // Salita nel titolo, i clic arrivano dove starebbe: sopra il contenuto.
        let hit = self.area.y - (self.fs * 7 / 4 + 1) - 12 - BARRA_H + 4;
        self.paint_tools(p, r.x, r.y, r.w, hit, &th, cx.icons);
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        if let Some(f) = p.fonts.as_ref().filter(|f| !f.famiglie().iter().take(20).map(|f| &f.nome).eq(&self.famiglie)) {
            self.famiglie = f.famiglie().iter().take(20).map(|f| f.nome.clone()).collect();
        }
        let th = *cx.th;
        let (fs, small) = (th.fs, th.fs_small);
        self.book.now = numfmt::serial(2026, 1, 1) + cx.now_min as f64 / 1440.0;
        (self.fs, self.cw, self.rh) = (fs, fs * 6, fs * 7 / 4 + 1);
        let (cw, rh) = (self.cw, self.rh);
        let ty = |b: Rect, size: i32| b.y + (b.h - size * 5 / 4) / 2;
        p.fill(r, th.window);
        // Salita nel titolo, il sistema allarga `r` verso l'alto di quanto è alta la riga: il resto sta dov'era.
        if !self.su {
            self.paint_tools(p, r.x + 8, r.y + 4, r.w - 16, r.y + 4, &th, cx.icons);
        }
        let top = r.y + BARRA_H;
        // Casella del nome, Σ e riga di immissione, come in Calc.
        let line = Rect::new(r.x + 6, top + 5, r.w - 12, rh + 2);
        let name = Rect::new(line.x, line.y, (fs * 6).min(line.w / 4), line.h);
        self.sum_btn = Rect::new(name.r() + 4, line.y, line.h, line.h);
        self.bar = Rect::new(self.sum_btn.r() + 4, line.y, (line.r() - self.sum_btn.r() - 4).max(0), line.h);
        let sel = self.sel();
        p.rrect(name, name.h / 2, th.field);
        p.stroke(name, name.h / 2, 1, th.sep);
        p.fit_raw(name.x + name.h * 2 / 5, ty(name, small), small, &range_of(sel), th.text, name.w - name.h * 4 / 5, Face::Ui, Weight::Regular);
        p.rrect(self.sum_btn, self.sum_btn.h / 2, th.control);
        mid(p, self.sum_btn, fs, "Σ", th.text, Weight::Regular);
        let mut riga = self.edit.clone().unwrap_or_else(|| TextField::new(&self.local(self.cur.0, self.cur.1)));
        riga.vista = self.viste[1].clone();
        if self.edit.is_some() { riga.tinte = colora(&riga.text, &th); }
        riga.draw(p, self.bar, focus && self.edit.is_some() && self.dove == 1, &th);

        // In fondo: le linguette dei fogli e, se si sostituisce, la sua riga.
        let tabs = Rect::new(r.x, r.b() - rh - 6, r.w, rh + 6);
        let mut bottom = tabs.y;
        self.sost_r = Default::default();
        if self.sost.is_some() {
            bottom -= rh + 10;
            let y = bottom + 4;
            let h = rh + 2;
            let label = say("Sostituisci con", "Replace with");
            let lw = p.width_raw(small, label, Face::Ui, Weight::Regular);
            p.fill(Rect::new(r.x, bottom, r.w, rh + 10), th.window);
            p.text_raw(r.x + 8, ty(Rect::new(0, y, 0, h), small), small, label, th.text2, Face::Ui, Weight::Regular);
            let words = [say("Sostituisci", "Replace"), say("Tutti", "All"), "×"];
            let ws: Vec<i32> = words.iter().map(|w| p.width_raw(small, w, Face::Ui, Weight::Regular) + 20).collect();
            let fw = (r.w - 32 - lw - ws.iter().map(|w| w + 6).sum::<i32>()).clamp(40, 260);
            self.sost_r[0] = Rect::new(r.x + 16 + lw, y, fw, h);
            let mut x = self.sost_r[0].r() + 6;
            for (k, w) in words.iter().enumerate() {
                let b = Rect::new(x, y, ws[k], h);
                let hot = p.tocco(b) > 0;
                p.rrect(b, h / 2, if hot { th.hover } else { th.control });
                mid(p, b, small, w, th.text, Weight::Regular);
                self.sost_r[k + 1] = b;
                x = b.r() + 6;
            }
            if let Some((f, on)) = &self.sost { f.draw(p, self.sost_r[0], focus && *on, &th); }
        }

        // Tabella: intestazioni, selezione, linee, testo, cella attiva e maniglia.
        self.area = Rect::new(r.x, line.b() + 5, r.w, (bottom - line.b() - 5).max(0));
        let a = self.area;
        let last = self.top.saturating_add((a.h / rh) as u32 + 1);
        let rn = p.width_raw(small, &format!("{}", last.max(99)), Face::Ui, Weight::Bold) + 14;
        let g = Rect::new(a.x + rn, a.y + rh, (a.w - rn).max(0), (a.h - rh).max(0));
        if g != self.cells {
            self.cells = g;
            self.disponi();
            self.follow();
        }
        if let Some(c) = self.stringi.take() {
            let used = self.book.sheets[self.s].used().0.min(2000);
            let w = (0..=used).map(|row| {
                let st = self.book.style(self.s, row, c);
                p.width_raw(fs, &self.book.shown(self.s, row, c, it()), faccia(p, &self.book, st), if st.bold { Weight::Bold } else { Weight::Regular })
            }).max().unwrap_or(0);
            let w = (w > 0).then(|| ((w + 12).max(fs * 2) as u32 * LARGA / cw as u32).min(60_000) as u16);
            self.book.width(self.s, c, w);
            self.done();
        }
        // Come Excel: un numero che non sta allarga la colonna, se nessuno le ha dato una misura (al più 40 caratteri).
        if let Some((r0, c0, r1, c1)) = self.allarga.take() {
            let used = self.book.sheets[self.s].used();
            for c in c0..=c1.min(used.1) {
                if self.book.sheets[self.s].widths.contains_key(&c) { continue; }
                let mut most = 0;
                for row in r0..=r1.min(used.0).min(r0.saturating_add(2000)) {
                    if matches!(self.book.value(self.s, row, c), Value::Num(_)) {
                        let st = self.book.style(self.s, row, c);
                        let wt = if st.bold { Weight::Bold } else { Weight::Regular };
                        most = most.max(p.width_raw(fs, &self.book.shown(self.s, row, c, it()), faccia(p, &self.book, st), wt));
                    }
                }
                let w = ((most + 12) as u32 * LARGA / cw as u32).min(40 * 256) as u16;
                if most > 0 && w as u32 > LARGA { self.book.sheets[self.s].widths.insert(c, w); }
            }
        }
        self.disponi();
        let oc = p.clip_to(a);
        p.fill(a, th.field);
        let unite = self.book.sheets[self.s].extra.unite.clone();
        let cur = self.span(self.book.sheets[self.s].extra.unita(self.cur.0, self.cur.1).unwrap_or((self.cur.0, self.cur.1, self.cur.0, self.cur.1)));
        let regole = self.book.condizioni(self.s);
        let (cols, rows) = (self.cols.clone(), self.rows.clone());
        // Il fondo delle celle: colori scelti, commenti, selezione.
        for &(row, y) in &rows {
            for &(col, x, w) in &cols {
                let st = self.book.style(self.s, row, col);
                let q = Rect::new(x, y, w, rh);
                let tinta = self.book.tinta(self.s, row, col, &regole);
                if let Some(f) = tinta.fondo.or((st.fill != 0).then_some(st.fill & 0xFF_FFFF)) { p.fill(q, rgb(f)); }
                if let Some(n) = tinta.barra { p.rrect(Rect::new(x + 2, y + 2, (w - 5) * n as i32 / 1000, rh - 5), 3, crate::geom::rgba(0x4C86D8, 90)); }
                if !self.book.note(self.s, row, col).is_empty() { p.fill(q, commenti::evidenza(th.field, &th)); }
            }
        }
        if sel.0 != sel.2 || sel.1 != sel.3 {
            let q = self.span(sel);
            p.fill(q, crate::geom::rgba(th.accent & 0xFF_FFFF, 36));
        }
        for &(_, y) in &rows { p.fill(Rect::new(a.x, y + rh - 1, a.w, 1), th.sep); }
        for &(_, x, w) in &cols { p.fill(Rect::new(x + w - 1, a.y, 1, a.h), th.sep); }
        // Le celle unite coprono le linee di mezzo.
        for &u in &unite {
            let q = self.span(u);
            if q.w > 0 {
                let st = self.book.style(self.s, u.0, u.1);
                p.fill(Rect::new(q.x, q.y, q.w - 1, q.h - 1), if st.fill != 0 { rgb(st.fill & 0xFF_FFFF) } else { th.field });
            }
        }
        let titoli = self.book.sheets[self.s].extra.filtro.as_ref().map(|f| (f.area, f.tieni.clone()));
        for &(row, y) in &rows {
            for (j, &(col, x, w)) in cols.iter().enumerate() {
                if self.book.input(self.s, row, col).is_empty() && !self.book.style(self.s, row, col).border { continue; }
                let st = self.book.style(self.s, row, col);
                let unita = unite.iter().find(|a| (a.0..=a.2).contains(&row) && (a.1..=a.3).contains(&col));
                if unita.is_some_and(|a| (a.0, a.1) != (row, col)) { continue; }
                let c = unita.map_or(Rect::new(x, y, w, rh), |&a| self.span(a));
                let (w, x) = (c.w, c.x);
                if st.border { p.stroke(Rect::new(x - 1, y - 1, w + 1, rh + 1), 0, 1, th.text); }
                let (s, how) = self.shown(row, col);
                if s.is_empty() { continue; }
                let fondo = self.book.tinta(self.s, row, col, &regole).fondo.or((st.fill != 0).then_some(st.fill));
                let ink = if how == 2 { th.red } else if st.color != 0 { rgb(st.color & 0xFF_FFFF) } else if let Some(v) = fondo {
                    // Su un fondo chiaro il testo resta scuro anche la sera.
                    if ((v >> 16 & 255) * 3 + (v >> 8 & 255) * 6 + (v & 255)) > 1280 { rgb(0x1A1A1A) } else { rgb(0xF4F4F4) }
                } else { th.text };
                let wt = if st.bold { Weight::Bold } else { Weight::Regular };
                let y = ty(c, fs);
                let face = faccia(p, &self.book, st);
                p.slant = if st.italic { 200 } else { 0 };
                let tw = p.width_raw(fs, &s, face, wt);
                let align = match st.align { Align::Auto => match how { 0 => Align::Left, 3 => Align::Center, _ => Align::Right }, a => a };
                // Il testo passa sulle celle vuote a destra, come in Calc.
                let mut room = w;
                if how == 0 && align == Align::Left {
                    for &(k, _, kw) in &cols[j + 1..] {
                        if room >= tw + 8 || !self.book.input(self.s, row, k).is_empty() { break; }
                        room += kw;
                    }
                }
                // Un numero che non sta: meno decimali se è Standard, se no «###».
                let mut s = s;
                let mut tw = tw;
                if matches!(how, 1) && tw > w - 8 {
                    if let (Value::Num(v), Formato::General) = (self.book.value(self.s, row, col), st.fmt.kind) {
                        for d in (0..8).rev() {
                            s = numfmt::format(v, Fmt::new(Formato::Number, d, false), it());
                            tw = p.width_raw(fs, &s, face, wt);
                            if tw <= w - 8 { break; }
                        }
                    }
                    if tw > w - 8 {
                        s = String::from("###");
                        tw = p.width_raw(fs, &s, face, wt);
                    }
                }
                let tx = match align { Align::Center => c.x + ((w - tw) / 2).max(2), Align::Right => c.r() - 5 - tw.min(w - 8), _ => c.x + 4 };
                p.fit_raw(tx, y, fs, &s, ink, if align == Align::Left { room - 8 } else { w - 6 }, face, wt);
                p.slant = 0;
                if st.underline { p.fill(Rect::new(tx, y + fs * 5 / 4, tw.min(room - 8), 1), ink); }
                if how == 2 { crate::ui::onda(p, tx, y + fs * 5 / 4 + 1, tw.min(w - 8), th.red); }
            }
        }
        // Le frecce dei titoli filtrati, piene se la colonna sta filtrando.
        if let Some((a, tieni)) = &titoli {
            for &(col, x, w) in cols.iter().filter(|k| (a.1..=a.3).contains(&k.0)) {
                let Some(&(_, y)) = rows.iter().find(|r| r.0 == a.0) else { continue };
                let q = Rect::new(x + w - 17, y + (rh - 15) / 2, 15, 15);
                let on = tieni.contains_key(&col);
                p.rrect(q, 4, if on { th.accent } else { th.control });
                for k in 0..4 { p.fill(Rect::new(q.cx() - 4 + k, q.cy() - 2 + k, 8 - 2 * k, 1), if on { th.field } else { th.text2 }); }
            }
        }
        // La linea delle righe e colonne bloccate.
        let (fr, fc) = self.book.sheets[self.s].freeze;
        if let Some(k) = rows.iter().take_while(|k| k.0 < fr).last() { p.fill(Rect::new(a.x, k.1 + rh - 1, a.w, 2), th.text3); }
        if let Some(k) = cols.iter().take_while(|k| k.0 < fc).last() { p.fill(Rect::new(k.1 + k.2 - 1, a.y, 2, a.h), th.text3); }
        let s = self.span(sel);
        self.handle = if s.w > 0 { Rect::new(s.r() - 4, s.b() - 4, 7, 7) } else { Rect::default() };
        if let Drag::Fill(t) = self.drag { p.stroke(self.span((sel.0, sel.1, sel.2.max(t.0), sel.3.max(t.1))), 0, 1, th.accent); }
        if let Some(e) = &self.edit {
            // I riferimenti della formula si vedono nella tabella, a colori.
            for (sheet, area, _, _, c) in tinti(&e.text, &th) {
                if sheet.is_none_or(|n| self.book.sheet_index(&n) == Some(self.s)) { p.stroke(self.span(area), 0, 2, c); }
            }
            if cur.w > 0 {
                // La cella in modifica si allarga col testo.
                let w = p.width_raw(fs, &e.text, Face::Ui, Weight::Regular);
                let b = Rect::new(cur.x, cur.y, (w + 12).min(a.r() - cur.x).max(cur.w), cur.h);
                p.fill(b, th.field);
                p.stroke(b, 0, 2, th.accent);
                let mut c = e.clone();
                (c.vista, c.tinte) = (self.viste[0].clone(), colora(&e.text, &th));
                c.scrivi(p, b, (b.x + 4, b.w - 8), "", false, focus && self.dove == 0, &th);
                // Scorrendo il foglio la cella può finire sotto le intestazioni: lì non si tocca.
                c.vista.borrow_mut().r = b.intersect(&self.cells);
            }
        } else if cur.w > 0 {
            p.stroke(cur, 0, 2, th.accent);
            p.fill(self.handle, th.accent);
        }
        // Intestazioni: lettere e numeri della selezione in evidenza.
        p.fill(Rect::new(a.x, a.y, a.w, rh), th.toolbar);
        p.fill(Rect::new(a.x, a.y, rn, a.h), th.toolbar);
        for &(col, x, w) in &cols {
            let h = Rect::new(x, a.y, w, rh);
            let on = (sel.1..=sel.3).contains(&col);
            if on { p.fill(h, th.sel_soft); }
            p.fill(Rect::new(h.r() - 1, h.y, 1, h.h), th.sep);
            mid(p, h, small, &col_name(col), if on { th.text } else { th.text2 }, if on { Weight::Bold } else { Weight::Regular });
        }
        for &(row, y) in &rows {
            let h = Rect::new(a.x, y, rn, rh);
            let on = (sel.0..=sel.2).contains(&row);
            if on { p.fill(h, th.sel_soft); }
            p.fill(Rect::new(h.x, h.b() - 1, h.w, 1), th.sep);
            mid(p, h, small, &format!("{}", row + 1), if on { th.text } else { th.text2 }, if on { Weight::Bold } else { Weight::Regular });
        }
        p.fill(Rect::new(a.x, a.y + rh - 1, a.w, 1), th.sep);
        p.fill(Rect::new(a.x + rn - 1, a.y, 1, a.h), th.sep);
        self.paint_grafici(p, &th);
        // La nota della cella; annullato il commento, o portata la cella fuori vista, non c'è più.
        if self.nota.as_ref().is_some_and(|(k, n)| !n.nuova && n.aperta() && self.book.note(self.s, k.0, k.1).is_empty()) { self.nota = None; }
        if let Some(((row, col), mut n)) = self.nota.take() {
            let q = self.span((row, col, row, col));
            // Fuori vista non si disegna.
            let zona = [q];
            let voci: Vec<commenti::Voce> = self.book.note(self.s, row, col).iter().map(voce).collect();
            n.disegna(cx, p, a, if q.w > 0 { &zona } else { &[] }, &voci, true);
            self.nota = Some(((row, col), n));
        }
        p.restore(oc);
        self.paint_tabs(p, tabs, focus, &th);

        // Riga in fondo: avviso, modifica, o somma e media della selezione. L'errore si legge accanto alla cella.
        if self.sums.0 != self.s || self.sums.1 != sel || self.sums.2 != self.book.version {
            self.errore = self.rimedio();
            let (mut sum, mut n, mut money) = (0.0, 0, None);
            let found: Vec<(u32, u16)> = self.book.sheets[self.s].cells.range((sel.0, 0)..=(sel.2, MAXC - 1)).map(|k| *k.0).filter(|k| (sel.1..=sel.3).contains(&k.1)).collect();
            for (row, col) in found {
                if let Value::Num(v) = self.book.value(self.s, row, col) {
                    sum += v;
                    n += 1;
                    let f = self.book.style(self.s, row, col).fmt;
                    money = Some(money.map_or(f, |m| if m == f { m } else { Fmt::default() }));
                }
            }
            // La somma ha il formato delle celle, se è lo stesso per tutte.
            let f = money.unwrap_or_default();
            let t = if n == 0 {
                String::new()
            } else {
                format!("{} {} · {} {} · {} {n}", say("Somma:", "Sum:"), numfmt::format(sum, f, it()), say("Media:", "Average:"), numfmt::format(((sum / n as f64) * 1e6 + 0.5f64.copysign(sum)) as i64 as f64 / 1e6, f, it()), say("Conteggio:", "Count:"))
            };
            self.sums = (self.s, sel, self.book.version, t);
        }
        self.stat = match &self.edit {
            _ if !self.note.is_empty() => self.note.clone(),
            Some(e) if e.text.starts_with('=') => say("Invio conferma, Esc annulla · un clic su una cella la aggiunge", "Enter confirms, Esc cancels · a click on a cell adds it").into(),
            Some(_) => say("Invio conferma, Esc annulla", "Enter confirms, Esc cancels").into(),
            None => self.sums.3.clone(),
        };
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        if self.import_failed { return; }
        if let Some(m) = self.nota.as_mut().and_then(|n| n.1.premi(x, y)) { return self.nota_fa(m); }
        self.note.clear();
        self.tab_col = None;
        if let Some(i) = self.tabs.iter().position(|t| t.contains(x, y)) {
            self.commit();
            if i == self.s && clicks >= 2 {
                return self.menu(cx, S_RENAME);
            }
            if i != self.s {
                self.rinomina_fine(true);
                self.vai_al_foglio(i);
            }
            return;
        }
        self.rinomina_fine(true);
        if self.plus.contains(x, y) { return self.menu(cx, S_NEW); }
        if let Some((_, on)) = &mut self.sost {
            *on = self.sost_r[0].contains(x, y);
            if *on {
                if let Some((f, _)) = &mut self.sost { f.premi(x, y, m.shift, clicks); }
                return;
            }
            if self.sost_r[1].contains(x, y) { return self.sostituisci(false); }
            if self.sost_r[2].contains(x, y) { return self.sostituisci(true); }
            if self.sost_r[3].contains(x, y) {
                self.sost = None;
                return;
            }
        }
        if let Some(&(id, _)) = self.tools.iter().find(|t| t.1.contains(x, y)) { return self.strumento(cx, id); }
        let (a, g) = (self.area, self.cells);
        if self.sum_btn.contains(x, y) { return self.menu(cx, SUM); }
        if self.bar.contains(x, y) { return self.scrivi_in(1, x, y, clicks, m); }
        if self.edit.is_some() && self.viste[0].borrow().r.contains(x, y) { return self.scrivi_in(0, x, y, clicks, m); }
        if self.edit.is_none() && self.handle.contains(x, y) {
            self.drag = Drag::Fill(self.cur);
            return;
        }
        if !a.contains(x, y) { return; }
        // Il bordo destro di una lettera: si allarga, o col doppio clic si stringe al contenuto.
        if y < g.y && x >= g.x {
            if let Some(&(c, cx0, _)) = self.cols.iter().find(|k| (x - (k.1 + k.2)).abs() <= 4) {
                if clicks >= 2 { self.stringi = Some(c); } else { self.drag = Drag::Width(c, cx0); }
                return;
            }
        }
        let (r, c) = self.near(x, y);
        if self.vuole_rif() && g.contains(x, y) {
            self.rif((r, c, r, c));
            self.drag = Drag::Ref((r, c), (r, c));
            return;
        }
        self.commit();
        // La freccia di un titolo del filtro.
        if let Some(a) = self.book.sheets[self.s].extra.filtro.as_ref().map(|f| f.area) {
            let q = self.span((a.0, c, a.0, c));
            if g.contains(x, y) && r == a.0 && (a.1..=a.3).contains(&c) && x >= q.r() - 18 {
                self.go(r, c, false);
                (self.fcol, self.fvalori) = (c, self.book.valori(self.s, c, it()));
                self.ask = Some(F_MENU);
                return;
            }
        }
        self.grafico = self.grafico_a(x, y);
        if let Some(i) = self.grafico {
            let q = self.grafici_r[i];
            self.drag = if (x - q.r()).abs() <= 14 && (y - q.b()).abs() <= 14 { Drag::Misura(i) } else { Drag::Grafico(i, x - q.x, y - q.y) };
            return;
        }
        // Un tocco sulla cella commentata apre la sua nota, un altro (o altrove) la chiude.
        let era = self.nota.as_ref().filter(|n| n.1.aperta()).map(|n| n.0);
        self.lascia_nota();
        if g.contains(x, y) && clicks < 2 && !m.shift && era != Some((r, c)) && !self.book.note(self.s, r, c).is_empty() {
            self.nota = Some(((r, c), Nota::apri(cx, false, false)));
        }
        match (x < g.x, y < g.y) {
            (true, true) => {
                (self.anchor, self.cur) = ((MAXR - 1, MAXC - 1), (0, 0));
            }
            (false, true) => {
                let from = if m.shift { self.anchor.1 } else { c };
                (self.anchor, self.cur) = ((MAXR - 1, from), (0, c));
                self.drag = Drag::Cols;
            }
            (true, false) => {
                let from = if m.shift { self.anchor.0 } else { r };
                (self.anchor, self.cur) = ((from, MAXC - 1), (r, 0));
                self.drag = Drag::Rows;
            }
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
            Drag::Cols => self.cur.1 = to.1,
            Drag::Rows => self.cur.0 = to.0,
            Drag::Width(c, from) => {
                let w = ((x - from).max(12) as u32 * LARGA / self.cw as u32).min(60_000) as u16;
                // Un gesto solo: la misura di prima si riprende e si riscrive.
                self.book.rollback();
                self.book.width(self.s, c, Some(w));
            }
            Drag::Fill(_) => self.drag = Drag::Fill(to),
            Drag::Grafico(i, dx, dy) => {
                // La cella più vicina all'angolo; un gesto solo, come per le larghezze.
                let pos = self.near(x - dx + self.cw / 2, y - dy + self.rh / 2);
                self.book.rollback();
                let mut tutti = self.book.sheets[self.s].grafici.clone();
                if let Some(g) = tutti.get_mut(i) { g.pos = pos; }
                self.book.set_grafici(self.s, tutti);
            }
            Drag::Misura(i) => {
                let Some(&q) = self.grafici_r.get(i) else { return };
                let m = (((x - q.x) * 78 / self.cw).clamp(160, 2000) as u16, ((y - q.y) * 23 / self.rh).clamp(120, 1500) as u16);
                self.book.rollback();
                let mut tutti = self.book.sheets[self.s].grafici.clone();
                if let Some(g) = tutti.get_mut(i) { g.misura = m; }
                self.book.set_grafici(self.s, tutti);
            }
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
            let (r0, c0, r1, c1) = self.corta();
            let to = if t.0 > r1 {
                self.fill((r0, c0, t.0, c1), true, r1 - r0 + 1, true);
                (t.0, c1)
            } else if t.1 > c1 {
                self.fill((r0, c0, r1, t.1), false, (c1 - c0) as u32 + 1, true);
                (r1, t.1)
            } else {
                self.cur
            };
            self.anchor = (r0, c0);
            self.go(to.0, to.1, true);
        }
        if matches!(self.drag, Drag::Width(..) | Drag::Grafico(..) | Drag::Misura(_)) { self.done(); }
        self.drag = Drag::None;
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.nota.as_ref().is_some_and(|n| n.1.contiene(x, y)) {
            Cursor::Arrow
        } else if self.bar.contains(x, y) || self.edit.is_some() && self.viste[0].borrow().r.contains(x, y) || self.sost.is_some() && self.sost_r[0].contains(x, y) {
            Cursor::Text
        } else if self.edit.is_none() && self.handle.contains(x, y) {
            Cursor::Cross
        } else if y >= self.area.y && y < self.cells.y && self.cols.iter().any(|k| (x - (k.1 + k.2)).abs() <= 4) {
            Cursor::Cross
        } else {
            Cursor::Arrow
        }
    }

    fn wheel_x(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.left = (self.left as i32 - d.signum()).clamp(self.book.sheets[self.s].freeze.1 as i32, MAXC as i32 - 1) as u16;
        self.disponi();
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, y: i32, d: i32) {
        // Sulle lettere o sulle linguette la rotella scorre di lato.
        if y < self.cells.y && y >= self.area.y || y >= self.area.b() {
            self.left = (self.left as i32 - d.signum()).clamp(self.book.sheets[self.s].freeze.1 as i32, MAXC as i32 - 1) as u16;
        } else {
            self.top = (self.top as i64 - d.signum() as i64 * 3).clamp(self.book.sheets[self.s].freeze.0 as i64, MAXR as i64 - self.pagina() as i64) as u32;
        }
        self.disponi();
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.import_failed { return false; }
        if let Some(q) = self.nota.as_mut().and_then(|n| n.1.tasto(k, m)) {
            self.nota_fa(q);
            return true;
        }
        if let Some(f) = &mut self.rinomina {
            match k {
                Key::Enter => self.rinomina_fine(true),
                Key::Esc => self.rinomina_fine(false),
                _ => _ = f.key(k, m),
            }
            return true;
        }
        if let Some((f, true)) = &mut self.sost {
            match k {
                Key::Enter => self.sostituisci(m.shift),
                Key::Esc => self.sost = None,
                _ => _ = f.key(k, m),
            }
            return true;
        }
        let ctrl = m.cmd() && !m.alt;
        if self.grafico.is_some() && self.edit.is_none() && !ctrl {
            match k {
                Key::Delete | Key::Backspace => self.grafico_via(),
                _ => self.grafico = None,
            }
            if matches!(k, Key::Delete | Key::Backspace | Key::Esc) { return true; }
        }
        if m.alt && matches!(k, Key::PgUp | Key::PgDn) {
            self.commit();
            let n = self.book.sheets.len();
            self.vai_al_foglio(if k == Key::PgUp { self.s.saturating_sub(1) } else { (self.s + 1).min(n - 1) });
            return true;
        }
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
            Key::Char('h') if ctrl => REPLACE,
            Key::Char('b' | 'g') if ctrl => BOLD,
            Key::Char('i') if ctrl => ITALIC,
            Key::Char('u') if ctrl => UNDER,
            Key::Char('l') if ctrl && m.shift => FILTRO,
            Key::Char('l') if ctrl => A_LEFT,
            Key::Char('e') if ctrl => A_CENTER,
            Key::Char('j') if ctrl => A_RIGHT,
            Key::Char(';') if ctrl => {
                let oggi = numfmt::format(numfmt::serial(2026, 1, 1) + (cx.now_min / 1440) as f64, FORMATI[4].1, it());
                self.book.enter(self.s, self.cur.0, self.cur.1, &oggi, it());
                self.done();
                return true;
            }
            Key::Char('=') if m.alt => SUM,
            Key::Char('m') if m.cmd() && m.alt => COMMENTA,
            Key::Char(' ') if ctrl => {
                (self.anchor, self.cur) = ((MAXR - 1, self.cur.1), (0, self.cur.1));
                return true;
            }
            Key::Char(' ') => {
                (self.anchor, self.cur) = ((self.cur.0, MAXC - 1), (self.cur.0, 0));
                return true;
            }
            Key::F(2) => EDIT,
            Key::Enter if m.alt => FIX,
            Key::F(3) if m.shift => PREV,
            Key::F(3) => NEXT,
            Key::Delete | Key::Backspace => CLEAR,
            Key::Esc if self.sost.is_some() => {
                self.sost = None;
                return true;
            }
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
        let s = self.sost.as_mut().filter(|s| s.1).map(|s| &mut s.0);
        self.edit.as_mut().into_iter().chain(self.nota.as_mut().and_then(|n| n.1.campo())).chain(self.rinomina.as_mut()).chain(s).collect()
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // Spostandosi coi tasti la nota si chiude.
        if self.nota.as_ref().is_some_and(|n| n.1.aperta() && n.0 != self.cur) { self.lascia_nota(); }
        commenti::passo(&mut self.nota, cx)
    }

    fn chiede(&mut self) -> Option<Chiede> {
        let id = self.ask.take()?;
        let r = self.tools.iter().find(|t| t.0 == id).map(|t| t.1).unwrap_or(self.sum_btn);
        let st = self.book.style(self.s, self.cur.0, self.cur.1);
        let usati = |fill: bool| {
            let mut v: Vec<u32> = Vec::new();
            for c in self.book.sheets[self.s].cells.values() {
                let k = if fill { c.style.fill } else { c.style.color };
                if k != 0 && !v.contains(&(k & 0xFF_FFFF)) && v.len() < 8 { v.push(k & 0xFF_FFFF); }
            }
            v
        };
        Some(match id {
            TINTA | FONDO => {
                let fill = id == FONDO;
                let ora = if fill { st.fill } else { st.color };
                Chiede::Colore(Colore { sotto: r, ora: (ora != 0).then_some(ora & 0xFF_FFFF), usati: usati(fill), niente: Some(if fill { "Nessun colore di fondo" } else { "Colore del testo" }), id })
            }
            NUMERI => Chiede::Menu(self.formato_menu(), r.x, r.b() + 4),
            GRAFICO => Chiede::Menu(self.tipi_menu(), r.x, r.b() + 4),
            EVIDENZIA => Chiede::Menu(self.regole_menu(), r.x, r.b() + 4),
            F_MENU => {
                let tieni = self.book.sheets[self.s].extra.filtro.as_ref().and_then(|f| f.tieni.get(&self.fcol));
                let mut v = vec![MenuItem::new("Ordina crescente", "", ASC), MenuItem::new("Ordina decrescente", "", DESC), MenuItem::sep(), MenuItem::new("Mostra tutto", "", F_TUTTI).on(tieni.is_none())];
                v.extend(self.fvalori.iter().take(40).enumerate().map(|(i, t)| MenuItem::vera(if t.is_empty() { "(vuote)".into() } else { t.clone() }, F_VAL + i as u16).on(tieni.is_none_or(|s| s.contains(t)))));
                v.push(MenuItem::sep());
                v.push(MenuItem::new("Togli il filtro", "", FILTRO));
                let q = self.span((self.cur.0, self.cur.1, self.cur.0, self.cur.1));
                Chiede::Menu(v, q.x, q.b() + 2)
            }
            _ => {
                let mut v = vec![MenuItem::new("Grassetto", "Ctrl B", BOLD), MenuItem::new("Corsivo", "Ctrl I", ITALIC), MenuItem::new("Sottolineato", "Ctrl U", UNDER), MenuItem::sep(), MenuItem::new("Allinea a sinistra", "", A_LEFT), MenuItem::new("Al centro", "", A_CENTER), MenuItem::new("Allinea a destra", "", A_RIGHT), MenuItem::sep(), MenuItem::new("Valuta", "", EURO), MenuItem::new("Percentuale", "", PERCENT), MenuItem::new("Più decimali", "", DEC_PIU), MenuItem::new("Meno decimali", "", DEC_MENO), MenuItem::new("Bordi", "", BORDI), MenuItem::new("Grafico a colonne", "", G_TIPO), MenuItem::new("Unisci celle", "", UNISCI), MenuItem::new("Filtro", "", FILTRO), MenuItem::new("Negativi in rosso", "", E_REGOLA)];
                v.retain(|i| !self.tools.iter().any(|t| t.0 == i.id));
                Chiede::Menu(v, r.x, r.b() + 4)
            }
        })
    }
    fn colore(&mut self, _cx: &mut Ctx, id: u16, c: Option<u32>) {
        let v = c.map_or(0, |c| 0x0100_0000 | c);
        self.stile(|s| if id == FONDO { s.fill = v } else { s.color = v });
    }

    /// Ctrl+lettera, Alt+= e tasti F prima del sistema (come Calc); Ctrl+N, W, Q, S, Ctrl+Spazio,
    /// Ctrl+Tab e Ctrl+PagSu/PagGiù (i fogli della scrivania) restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('n' | 'w' | 'q' | 's' | ' ') | Key::Tab | Key::PgUp | Key::PgDn)
            || m.alt && matches!(k, Key::Char('=') | Key::Enter | Key::PgUp | Key::PgDn)
            || matches!(k, Key::F(_))
    }

    fn riprendi(&mut self, fs: &Fs, f: Id) {
        let n = Griglia::new(fs, Some(f));
        self.file = Some(f);
        if !n.import_failed {
            self.edit = None;
            self.nota = None;
            self.book = n.book;
            self.s = self.s.min(self.book.sheets.len() - 1);
            self.own = n.own;
            self.salvato = self.book.version;
            self.sums.2 = u32::MAX;
        }
    }
    fn status(&self) -> Option<&str> {
        Some(&self.stat)
    }

    fn autosave(&mut self, cx: &mut Ctx) -> Option<Id> {
        let typed = self.edit.as_ref().is_some_and(|e| e.text != self.local(self.cur.0, self.cur.1));
        if !self.import_failed && (self.dirty() || typed) { self.save(cx); }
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
        if let Some(i) = self.tabs.iter().position(|t| t.contains(x, y)) {
            self.commit();
            self.vai_al_foglio(i);
            let n = self.book.sheets.len();
            return Some(vec![
                MenuItem::new("Rinomina", "", S_RENAME).sym(Sym::Rename),
                MenuItem::new("Duplica", "", S_COPY).sym(Sym::Copy),
                MenuItem::new("Sposta a sinistra", "", S_LEFT).enabled(i > 0),
                MenuItem::new("Sposta a destra", "", S_RIGHT).enabled(i + 1 < n),
                MenuItem::sep(),
                MenuItem::new("Elimina il foglio", "", S_DEL).sym(Sym::Trash).enabled(n > 1),
            ]);
        }
        if let Some(i) = self.grafico_a(x, y) {
            self.commit();
            self.grafico = Some(i);
            let mut v = self.tipi_menu();
            v.extend([MenuItem::sep(), MenuItem::new("Elimina il grafico", "", G_DEL).sym(Sym::Trash)]);
            return Some(v);
        }
        let (r, c) = self.near(x, y);
        let s = self.sel();
        let all: Vec<MenuItem> = self.menus(cx.fs).into_iter().flat_map(|m| m.1).collect();
        let pick = |ids: &[u16]| -> Vec<MenuItem> { ids.iter().map(|&id| all.iter().find(|i| i.id == id && id != 0).cloned().unwrap_or_else(MenuItem::sep)).collect() };
        if self.area.contains(x, y) && y < self.cells.y && x >= self.cells.x {
            if !((s.1..=s.3).contains(&c) && s.0 == 0 && s.2 == MAXR - 1) {
                self.commit();
                (self.anchor, self.cur) = ((MAXR - 1, c), (0, c));
            }
            return Some(pick(&[CUT, COPY, PASTE, CLEAR, 0, COL_LEFT, COL_RIGHT, COL_DEL, AUTO_W, FREEZE]));
        }
        if self.area.contains(x, y) && x < self.cells.x && y >= self.cells.y {
            if !((s.0..=s.2).contains(&r) && s.1 == 0 && s.3 == MAXC - 1) {
                self.commit();
                (self.anchor, self.cur) = ((r, MAXC - 1), (r, 0));
            }
            return Some(pick(&[CUT, COPY, PASTE, CLEAR, 0, ROW_ABOVE, ROW_BELOW, ROW_DEL, FREEZE]));
        }
        if self.cells.contains(x, y) && !((s.0..=s.2).contains(&r) && (s.1..=s.3).contains(&c)) {
            self.commit();
            self.go(r, c, false);
        }
        let mut ids = vec![CUT, COPY, PASTE, CLEAR, 0, COMMENTA];
        if !self.book.note(self.s, self.cur.0, self.cur.1).is_empty() { ids.push(RISOLVI); }
        ids.extend([0, SUM, ASC, DESC]);
        Some(pick(&ids))
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let ok = !self.import_failed;
        let st = self.book.style(self.s, self.cur.0, self.cur.1);
        let frozen = self.book.sheets[self.s].freeze != (0, 0);
        let mut menus = vec![
            (
                "Archivio",
                vec![
                    MenuItem::new("Nuovo foglio", "Ctrl N", NEW).sym(Sym::Plus),
                    MenuItem::new("Esporta come Excel (.xlsx)", "", XLSX).enabled(ok),
                    MenuItem::new("Esporta come LibreOffice (.ods)", "", ODS).enabled(ok),
                    MenuItem::new("Esporta come CSV (.csv)", "", CSV).enabled(ok),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new(say("Annulla", "Undo"), "Ctrl Z", UNDO).sym(Sym::Undo).enabled(self.book.can_undo()),
                    MenuItem::new(say("Ripeti", "Redo"), "Ctrl Y", REDO).sym(Sym::Redo).enabled(self.book.can_redo()),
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
                    MenuItem::new("Risolvi il commento", "", RISOLVI).enabled(ok && !self.book.note(self.s, self.cur.0, self.cur.1).is_empty()),
                    MenuItem::new("Prossimo commento", "", PROSSIMO).enabled(self.book.notes(self.s).next().is_some()),
                ],
            ),
            (
                "Formato",
                vec![
                    MenuItem::new("Grassetto", "Ctrl B", BOLD).on(st.bold).enabled(ok),
                    MenuItem::new("Corsivo", "Ctrl I", ITALIC).on(st.italic).enabled(ok),
                    MenuItem::new("Sottolineato", "Ctrl U", UNDER).on(st.underline).enabled(ok),
                    MenuItem::sep(),
                    MenuItem::new("Allinea a sinistra", "Ctrl L", A_LEFT).on(st.align == Align::Left).enabled(ok),
                    MenuItem::new("Al centro", "Ctrl E", A_CENTER).on(st.align == Align::Center).enabled(ok),
                    MenuItem::new("Allinea a destra", "Ctrl J", A_RIGHT).on(st.align == Align::Right).enabled(ok),
                    MenuItem::sep(),
                    MenuItem::new("Valuta", "", EURO).enabled(ok),
                    MenuItem::new("Percentuale", "", PERCENT).enabled(ok),
                    MenuItem::new("Più decimali", "", DEC_PIU).enabled(ok),
                    MenuItem::new("Meno decimali", "", DEC_MENO).enabled(ok),
                    MenuItem::new("Bordi", "", BORDI).on(st.border).enabled(ok),
                    MenuItem::new("Unisci celle", "", UNISCI).enabled(ok),
                    MenuItem::new("Larghezza adatta al testo", "", AUTO_W).enabled(ok),
                    MenuItem::new("Togli la formattazione", "", NORMALE).enabled(ok),
                ],
            ),
            (
                "Foglio",
                vec![
                    MenuItem::new("Inserisci riga sopra", "", ROW_ABOVE).enabled(ok),
                    MenuItem::new("Inserisci riga sotto", "", ROW_BELOW).enabled(ok),
                    MenuItem::new("Inserisci colonna a sinistra", "", COL_LEFT).enabled(ok),
                    MenuItem::new("Inserisci colonna a destra", "", COL_RIGHT).enabled(ok),
                    MenuItem::new("Elimina righe", "", ROW_DEL).enabled(ok),
                    MenuItem::new("Elimina colonne", "", COL_DEL).enabled(ok),
                    MenuItem::new(if frozen { "Sblocca righe e colonne" } else { "Blocca fino a qui" }, "", FREEZE).enabled(ok && (frozen || self.cur != (0, 0))),
                    MenuItem::sep(),
                    MenuItem::new("Nuovo foglio nel file", "", S_NEW).enabled(ok),
                    MenuItem::new("Rinomina il foglio", "", S_RENAME).sym(Sym::Rename).enabled(ok),
                    MenuItem::new("Duplica il foglio", "", S_COPY).enabled(ok),
                    MenuItem::new("Elimina il foglio", "", S_DEL).enabled(ok && self.book.sheets.len() > 1),
                ],
            ),
            ("Evidenzia", self.regole_menu()),
            ("Grafico", {
                let mut v = self.tipi_menu();
                v.extend([MenuItem::sep(), MenuItem::new("Elimina il grafico", "", G_DEL).sym(Sym::Trash).enabled(self.grafico.is_some())]);
                v
            }),
            (
                "Dati",
                vec![
                    MenuItem::new("Somma automatica", "Alt =", SUM).sym(Sym::Plus).enabled(ok),
                    MenuItem::new("Ordina crescente", "", ASC).enabled(ok),
                    MenuItem::new("Ordina decrescente", "", DESC).enabled(ok),
                    MenuItem::new("Filtro", "Ctrl Maiusc L", FILTRO).on(self.book.sheets[self.s].extra.filtro.is_some()).enabled(ok),
                    MenuItem::sep(),
                    MenuItem::new("Cerca", "Ctrl F", FIND).sym(Sym::Search),
                    MenuItem::new("Sostituisci", "Ctrl H", REPLACE).enabled(ok),
                    MenuItem::new("Successivo", "F3", NEXT).enabled(self.find.is_some()),
                    MenuItem::new("Precedente", "Maiusc F3", PREV).enabled(self.find.is_some()),
                ],
            ),
        ];
        if !self.famiglie.is_empty() {
            let suo = self.book.font_name(st.font);
            let mut v = vec![MenuItem::new("Carattere normale", "", CARATTERE).on(suo.is_none()).enabled(ok), MenuItem::sep()];
            v.extend(self.famiglie.iter().enumerate().map(|(i, n)| MenuItem::vera(n.clone(), CARATTERE + 1 + i as u16).on(suo == Some(n)).enabled(ok)));
            menus.insert(3, ("Carattere", v));
        }
        menus
    }

    fn suggeriti(&self) -> Option<Suggeriti> {
        let voci = self.finisci().1.into_iter().map(|[testo, coda, _]| Suggerito { prima: Prima::Niente, testo, coda }).collect();
        let r = self.edit.as_ref()?.vista.borrow().r;
        Some(Suggeriti { sotto: Rect { x: r.x + 4, w: self.cw - 4, ..r }, id: SUGG, primo: false, voci })
    }
    fn sbaglio(&self) -> Option<Sbaglio> {
        let dove = self.span((self.cur.0, self.cur.1, self.cur.0, self.cur.1));
        let (frase, giusto) = self.errore.clone().filter(|_| self.edit.is_none() && dove.w > 0)?;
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
        if self.import_failed && id != NEW { return; }
        if id != EDIT { self.commit(); }
        if !matches!(id, NEXT | PREV) { self.note.clear(); }
        let (r, c) = self.cur;
        let (r0, c0, r1, c1) = self.sel();
        let st = self.book.style(self.s, r, c);
        match id {
            NEW => cx.reqs.push(Req::Launch(AppKind::Griglia)),
            XLSX => self.export(cx, "xlsx"),
            ODS => self.export(cx, "ods"),
            CSV => self.export(cx, "csv"),
            UNDO | REDO => self.undo_redo(id == REDO),
            CUT | COPY => {
                self.copy(cx, id == CUT);
                if id == CUT {
                    let (a0, b0, a1, b1) = self.corta();
                    for row in a0..=a1 {
                        for col in b0..=b1 { self.book.place(self.s, row, col, None); }
                    }
                    self.done();
                }
            }
            PASTE => {
                let clip = cx.clip.clone();
                self.paste(&clip);
            }
            CLEAR => self.clear(),
            ALL => {
                let u = self.book.sheets[self.s].used();
                self.anchor = (0, 0);
                self.go(u.0, u.1, true);
            }
            DOWN | RIGHT => {
                let (r0, c0, r1, c1) = self.corta();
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
                self.book.enter(self.s, r, c, &t, it());
                self.done();
            },
            SUM => self.autosum(),
            ASC | DESC => self.sort(id == DESC),
            FIND => cx.reqs.push(Req::Cerca(true)),
            REPLACE => {
                self.sost = Some((TextField::default(), self.find.is_some()));
                if self.find.is_none() { cx.reqs.push(Req::Cerca(true)); }
            }
            NEXT | PREV => self.find_step(id == PREV),
            COMMENTA => self.commenta(cx),
            PROSSIMO => self.prossimo(cx),
            RISOLVI => {
                self.lascia_nota();
                self.book.set_note(self.s, r, c, Vec::new());
                self.done();
            }
            CARATTERE..=1520 => {
                let k = (id - CARATTERE).checked_sub(1).and_then(|i| self.famiglie.get(i as usize)).map_or(0, |n| font_id(&mut self.book.fonts, n));
                self.stile(|s| s.font = k);
            }
            BOLD => self.stile(|s| s.bold = !st.bold),
            ITALIC => self.stile(|s| s.italic = !st.italic),
            UNDER => self.stile(|s| s.underline = !st.underline),
            BORDI => self.stile(|s| s.border = !st.border),
            A_LEFT | A_CENTER | A_RIGHT => {
                let a = match id { A_LEFT => Align::Left, A_CENTER => Align::Center, _ => Align::Right };
                self.stile(|s| s.align = if st.align == a { Align::Auto } else { a });
            }
            EURO | PERCENT => {
                let f = FORMATI[if id == EURO { 2 } else { 3 }].1;
                self.stile(|s| s.fmt = if st.fmt.kind == f.kind { Fmt::default() } else { f });
            }
            DEC_PIU | DEC_MENO => {
                // Da «Standard» si parte dai decimali che si vedono.
                let shown = self.book.shown(self.s, r, c, false);
                let ora = if st.fmt.kind == Formato::General { shown.split_once('.').map_or(0, |x| x.1.len() as u8) } else { st.fmt.decimals };
                let d = if id == DEC_PIU { (ora + 1).min(10) } else { ora.saturating_sub(1) };
                self.stile(|s| {
                    if s.fmt.kind == Formato::General { s.fmt.kind = Formato::Number; }
                    s.fmt.decimals = d;
                });
            }
            NORMALE => self.stile(|s| *s = Style::default()),
            _ if (G_TIPO..G_TIPO + 4).contains(&id) => self.grafico_nuovo(TIPI[(id - G_TIPO) as usize]),
            G_DEL => self.grafico_via(),
            FILTRO => self.filtro(),
            UNISCI => self.unisci(),
            F_TUTTI => self.filtra(None),
            _ if (F_VAL..F_VAL + 40).contains(&id) => self.filtra(Some((id - F_VAL) as usize)),
            _ if (E_REGOLA..E_REGOLA + 6).contains(&id) => self.evidenzia(Some(REGOLE[(id - E_REGOLA) as usize])),
            E_VIA => self.evidenzia(None),
            AUTO_W => self.stringi = Some(c),
            _ if (F_BASE..F_BASE + 8).contains(&id) => {
                let f = FORMATI[(id - F_BASE) as usize].1;
                self.stile(|s| s.fmt = f);
            }
            ROW_ABOVE | ROW_BELOW => {
                let n = if r1 == MAXR - 1 { 1 } else { (r1 - r0 + 1) as i64 };
                self.book.splice(self.s, true, if id == ROW_ABOVE { r0 } else { r1.saturating_add(1) }, n);
            }
            COL_LEFT | COL_RIGHT => {
                let n = if c1 == MAXC - 1 { 1 } else { (c1 - c0 + 1) as i64 };
                self.book.splice(self.s, false, if id == COL_LEFT { c0 as u32 } else { c1 as u32 + 1 }, n);
            }
            ROW_DEL if r1 - r0 < MAXR - 1 => self.book.splice(self.s, true, r0, -((r1 - r0 + 1) as i64)),
            COL_DEL if c1 - c0 < MAXC - 1 => self.book.splice(self.s, false, c0 as u32, -((c1 - c0 + 1) as i64)),
            FREEZE => {
                let f = &mut self.book.sheets[self.s].freeze;
                *f = if *f != (0, 0) {
                    (0, 0)
                } else if c0 == 0 && c1 == MAXC - 1 {
                    (r, 0)
                } else if r0 == 0 && r1 == MAXR - 1 {
                    (0, c)
                } else {
                    (r, c)
                };
                (self.top, self.left) = (self.book.sheets[self.s].freeze.0, self.book.sheets[self.s].freeze.1);
                self.book.version = self.book.version.wrapping_add(1);
                self.follow();
            }
            S_NEW | S_COPY => {
                let at = self.book.add_sheet(self.s, (id == S_COPY).then_some(self.s));
                self.posti.clear();
                self.vai_al_foglio(at);
            }
            S_RENAME => self.rinomina = Some(TextField::new(&self.book.sheets[self.s].name)),
            S_DEL => {
                let gone = self.s;
                self.book.remove_sheet(gone);
                self.posti.clear();
                self.s = usize::MAX;
                self.s = gone.min(self.book.sheets.len() - 1);
                (self.cur, self.anchor, self.top, self.left) = Default::default();
            }
            S_LEFT | S_RIGHT => {
                let to = if id == S_LEFT { self.s.saturating_sub(1) } else { (self.s + 1).min(self.book.sheets.len() - 1) };
                self.book.move_sheet(self.s, to);
                self.posti.clear();
                self.s = to;
            }
            _ => {}
        }
        self.disponi();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::commenti::Voce as V;

    #[test]
    fn i_commenti_vanno_in_excel_su_piu_fogli() {
        let mut g = Griglia::new(&Fs::new(), None);
        g.book.set(0, 0, 0, "a");
        g.book.add_sheet(0, None);
        let v = |t: &str| vec![Voce { chi: "Anna".into(), quando: 527_115, testo: t.into() }];
        g.book.set_note(0, 1, 0, v("Da & <chi>?"));
        g.book.set_note(1, 70, 30, v("Vuota, ma si può"));
        // Un grafico sullo stesso foglio: i legami del foglio si sommano.
        g.book.set(0, 1, 1, "3");
        g.book.set_grafici(0, vec![Grafico { tipo: Tipo::Linee, area: (0, 0, 1, 1), titolo: String::new(), pos: (3, 3), misura: (390, 230) }]);
        let data = pacco(&g.book, "x.xlsx").unwrap();
        let b = apri("x.xlsx", &data).unwrap();
        assert_eq!((b.note(0, 1, 0), b.note(1, 70, 30)), (&v("Da & <chi>?")[..], &v("Vuota, ma si può")[..]));
        assert_eq!(b.sheets[0].grafici, g.book.sheets[0].grafici);
        // Come lo scrive Griglia: riaperto si salva al suo posto.
        let mut fs = Fs::new();
        let f = fs.add(fs.docs, "Prova.xlsx", Kind::Office(data), 0, 0);
        assert!(Griglia::new(&fs, Some(f)).own);
        let _: V = voce(&b.note(0, 1, 0)[0]);
    }

    #[test]
    fn maniglia_formati_e_riferimenti_col_mouse() {
        use crate::input::Event;
        let mut d = crate::Desk::new(1280, 800, 256);
        let id = d.open(AppKind::Griglia, None);
        d.settle();
        let mut buf = vec![0u32; 1280 * 800];
        let mut draw = |d: &mut crate::Desk| d.frame(&mut buf, 1280);
        let g = |d: &mut crate::Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Griglia) };
        let button = |d: &mut crate::Desk, left: bool| d.event(Event::Button { left, right: false, middle: false });
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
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
        assert_eq!([g(&mut d).book.input(0, 2, 0), g(&mut d).book.input(0, 4, 0)], ["3", "5"]);
        assert_eq!(g(&mut d).sel(), (0, 0, 4, 0));
        // In B1 «=», clic su A2, «+», clic su A5: la formula prende le celle.
        d.key(Key::Home, ctrl);
        d.key(Key::Right, Mods::NONE);
        d.type_text("=");
        for (r, t) in [(1, "+"), (4, "")] {
            draw(&mut d);
            let c = g(&mut d).span((r, 0, r, 0));
            d.click(c.cx(), c.cy());
            d.type_text(t);
        }
        d.key(Key::Enter, Mods::NONE);
        assert_eq!((g(&mut d).book.input(0, 0, 1), g(&mut d).book.value(0, 0, 1)), ("=A2+A5", Value::Num(7.0)));
        // Ctrl+Z toglie la formula, poi la serie intera.
        d.key(Key::Char('z'), ctrl);
        d.key(Key::Char('z'), ctrl);
        assert_eq!([g(&mut d).book.input(0, 0, 1), g(&mut d).book.input(0, 4, 0)], ["", ""]);
        // Il grassetto dalla barra, un foglio nuovo dal «+», e la formula che guarda l'altro.
        d.key(Key::Home, ctrl);
        draw(&mut d);
        let b = g(&mut d).tools.iter().find(|t| t.0 == BOLD).unwrap().1;
        d.click(b.cx(), b.cy());
        assert!(g(&mut d).book.style(0, 0, 0).bold);
        draw(&mut d);
        let plus = g(&mut d).plus;
        d.click(plus.cx(), plus.cy());
        d.type_text("=Foglio1!A1*10");
        d.key(Key::Enter, Mods::NONE);
        assert_eq!((g(&mut d).s, g(&mut d).book.value(1, 0, 0)), (1, Value::Num(10.0)));
    }

    #[test]
    fn serie_di_nomi() {
        assert_eq!(segue("Lunedì", 2).as_deref(), Some("Mercoledì"));
        assert_eq!(segue("Voce 9", 1).as_deref(), Some("Voce 10"));
        assert_eq!(segue("casa", 1), None);
    }

    #[test]
    fn filtro_unione_e_ordine() {
        let mut g = Griglia::new(&Fs::new(), None);
        for (r, row) in [["Titolo", "", ""], ["Voce", "Zona", "Costo"], ["a", "Nord", "3"], ["b", "Sud", "1"], ["c", "Nord", "2"], ["Totale", "", "=SUM(C3:C5)"]].iter().enumerate() {
            for (c, t) in row.iter().enumerate() {
                g.book.set(0, r as u32, c as u16, t);
            }
        }
        (g.cur, g.anchor) = ((2, 1), (2, 1));
        g.filtro();
        assert_eq!(g.book.sheets[0].extra.filtro.as_ref().unwrap().area, (1, 0, 4, 2));
        (g.fcol, g.fvalori) = (1, g.book.valori(0, 1, false));
        g.filtra(Some(1));
        assert_eq!(g.book.sheets[0].extra.hidden.iter().copied().collect::<Vec<_>>(), [3]);
        g.go(2, 0, false);
        g.go(3, 0, false);
        assert_eq!(g.cur.0, 4, "la riga nascosta si salta");
        (g.cur, g.anchor) = ((2, 2), (2, 2));
        g.sort(false);
        assert_eq!([2, 3, 4, 5].map(|r| g.book.input(0, r, 0).to_string()), ["b", "c", "a", "Totale"]);
        assert_eq!(g.book.sheets[0].extra.hidden.iter().copied().collect::<Vec<_>>(), [2]);
        (g.cur, g.anchor) = ((0, 2), (0, 0));
        g.unisci();
        assert_eq!(g.book.sheets[0].extra.unite, [(0, 0, 0, 2)]);
        let b = apri("x.xlsx", &pacco(&g.book, "x.xlsx").unwrap()).unwrap();
        assert_eq!(b.sheets[0].extra, g.book.sheets[0].extra);
        // Ctrl+P: il sistema ne sa le pagine.
        let mut fs = Fs::new();
        let f = fs.add(fs.docs, "Conti.xlsx", Kind::Office(pacco(&g.book, "x.xlsx").unwrap()), 0, 0);
        assert_eq!(crate::stampa::pagine(&fs, f, &mut crate::text::Fonts::new()), Some(1));
    }
}
