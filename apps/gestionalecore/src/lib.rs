//! Gestionale (docs/gestionale.md): un archivio libero (`haiku-archivio`). A sinistra le tabelle e le
//! loro viste, al centro la griglia (o la lavagna della vista), a destra la scheda della riga scelta con
//! «Collegata da». Si scrive nella cella scelta: Invio o una lettera la apre, Invio scrive, Tab passa
//! alla prossima, Esc lascia stare. Sul telefono: elenco delle righe, poi la scheda. Disegna a comandi
//! come Testo e Appunti; il file lo legge e lo salva la scrivania. `no_std` + alloc.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

mod draw;
mod screen;
pub mod officina;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
pub use haiku_archivio::{Bad, Base, Kind};
use haiku_md::vault::Layout;
use haiku_md::Val;
use haiku_testo::{canc, K_PAROLA, K_TUTTO};
pub use haiku_testo::{Metrics, Posti, K_CLICK, K_CTRL, K_MENU, K_SHIFT, K_SYS, SYS_FONT, SYS_WHEEL};
use haiku_testo::{K_DEL, K_DOWN, K_LEFT, K_RIGHT, K_UP};

/// Tipi dei campi come si chiamano a schermo, nell'ordine della scelta.
pub const KINDS: [&str; 12] = ["Testo", "Numero", "Data", "Sì o no", "Scelta", "Collegamento", "Formula", "Testo lungo", "Numero progressivo", "Somma dai collegati", "Importo in euro", "Allegato"];
/// I tipi (indici di `KINDS`) che un campo può diventare rileggendo i suoi valori.
pub(crate) const RETYPE: [usize; 8] = [0, 1, 10, 2, 3, 4, 7, 8];
pub const MESI: [&str; 12] = ["Gennaio", "Febbraio", "Marzo", "Aprile", "Maggio", "Giugno", "Luglio", "Agosto", "Settembre", "Ottobre", "Novembre", "Dicembre"];

/// Cosa si sta scrivendo in basso o in mezzo (oltre alle celle).
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    NewTable,
    RenameTable,
    FieldName,
    /// Nome scelto, ora il tipo (si sceglie con un clic o un numero).
    FieldKind(String),
    LinkTable(String),
    Formula(String),
    Rollup(String),
    RenameField(usize),
    /// Tipo nuovo per un campo che c'è già.
    Retype(usize),
    /// Conferma: togliere la tabella aperta.
    DropTable,
    /// Quali file allegare alla riga e al campo (scrivendo si cerca per nome).
    Attach(usize, usize),
    ViewName,
    /// Regole della vista `k` (più righe; Ctrl+Invio salva).
    ViewRules(usize),
    Find,
    /// Modello pronto da aggiungere (`haiku_archivio::MODELLI`).
    Model,
    /// Costruttore: la frase (docs/costruttore.md), poi la proposta da confermare.
    Build,
    Confirm,
    /// Officina: nome della schermata nuova, nome dell'elemento (`ELEMENTI`).
    NewScreen,
    Element(usize),
    /// Officina: una nota tua nel Filo.
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Hit {
    Table(usize),
    View(Option<usize>),
    NewTable,
    NewView,
    Cell(usize, usize),
    Head(usize),
    NewField,
    NewRow,
    Kind(usize),
    Pick(usize),
    /// Una riga di un'altra tabella (dalla scheda): ci si va.
    Go(usize, usize),
    Back,
    Close,
    Model(usize),
    Screen(usize),
    Rule(usize),
    NewScreen,
    Element(usize),
    Answer(usize),
    /// Officina: un elemento posato sulla schermata (si sceglie, si trascina).
    Piece(usize),
    /// Calendario: mese prima, dopo, o di oggi.
    Month(i32),
    /// Calendario: un giorno (`AAAAMMGG`) del campo data; scelto due volte, riga nuova.
    Date(u32),
    /// Allegati: scegliere, aprire, staccare, mettere o togliere dall'elenco.
    AttachFile,
    OpenFile(String),
    Detach(String),
    Toggle(String),
    /// Officina: apre o chiude la mappa del programma.
    Map,
    /// Cruscotto: un gruppo toccato (tabella, campo, valore) filtra tutti i pezzi di quella tabella.
    Filter(usize, String, String),
    Unfilter,
    /// Piano di lavorazione: una striscia (tabella, riga) da trascinare, e il giorno dove lasciarla (0 = da fissare).
    Strip(usize, usize),
    Day(u32),
    /// Scheda: riga nuova nella tabella figlia, già collegata alla riga aperta.
    NewChild(usize),
    /// I pulsanti di una domanda: Annulla e il verbo.
    No,
    Yes,
}

pub struct Gestionale {
    pub base: Base,
    /// Si disegna la scheda: i numeri vanno a sinistra come il resto.
    pub(crate) in_card: bool,
    /// Da salvare (la scrivania lo rimette a falso).
    pub changed: bool,
    pub m: Metrics,
    /// Barra laterale e ispettore di Officina.
    pub posti: Posti,
    pub t: usize,
    /// Vista salvata della tabella, o tutte le righe.
    pub view: Option<usize>,
    /// Schermata del Costruttore aperta al posto della tabella.
    pub screen: Option<usize>,
    /// Quel che si scrive nella casella di una schermata (un messaggio nuovo).
    pub draft: String,
    /// Oggi, `AAAA-MM-GG` (lo mette la scrivania): per la Prova delle regole e la data dei messaggi.
    pub today: String,
    /// Officina al posto del Gestionale (stesso file, altra faccia).
    pub officina: bool,
    /// Domande di Officina in attesa (la prima si mostra).
    pub domande: Vec<haiku_archivio::deduci::Domanda>,
    /// Officina: elemento scelto sulla schermata (frecce lo spostano, Canc lo toglie).
    pub piece: Option<usize>,
    /// Officina: la mappa di tutto il programma al posto della schermata.
    pub map: bool,
    /// Filtro del cruscotto: (tabella, campo, valore).
    pub filtro: Option<(usize, String, String)>,
    /// Striscia presa col mouse (tabella, riga), finché non si lascia.
    pub drag: Option<(usize, usize)>,
    /// Si sta scrivendo in una pagina: un solo Annulla per tutta la frase (si azzera a ogni clic).
    writing: bool,
    /// Riga (indice nella tabella) e campo scelti.
    pub sel: Option<usize>,
    pub col: usize,
    /// Cella aperta: quel che c'è scritto.
    pub edit: Option<String>,
    pub ask: Option<(Ask, String)>,
    /// Righe che contengono queste parole (Ctrl+F).
    pub find: String,
    /// Telefono: la scheda al posto dell'elenco.
    pub page: bool,
    /// Ultimo avviso (numero sbagliato…).
    pub msg: String,
    /// Per la scrivania: importa da Scaricati; esporta la vista (0 PDF, 1 CSV) o la fattura scelta (2 XML SDI).
    pub want_import: bool,
    pub export: Option<u8>,
    undo: Vec<Base>,
    /// Ordine e filtro al volo (un clic sull'intestazione, ☰): non si salvano finché non diventano una vista.
    pub order: Option<(usize, bool)>,
    pub only: Option<(usize, String)>,
    /// Calendario: mesi avanti o indietro da oggi, e giorno scelto.
    pub month: i32,
    pub day: u32,
    /// Scheda della riga: di quanto è scorsa, di quale riga, e da che punto a destra sta.
    pub(crate) card_scroll: i32,
    pub(crate) card_of: (usize, usize),
    pub(crate) panel_x: i32,
    /// Celle scelte oltre a quella corrente: da questa (riga, campo) fino a lei.
    pub anchor: Option<(usize, usize)>,
    /// Maiusc tenuto mentre si tocca una cella (lo mette la scrivania).
    pub extend: bool,
    /// Copia (0), taglia (1), incolla (2): gli Appunti li ha la scrivania.
    pub want_clip: Option<u8>,
    /// Allegati: la scrivania riempie `files` (percorsi nella casa) e apre `want_open`.
    pub want_files: bool,
    pub files: Vec<String>,
    pub want_open: Option<String>,
    /// Pezzi proposti dal Costruttore, in attesa del sì.
    pub plan: Vec<haiku_archivio::piano::Pezzo>,
    pub(crate) scroll: i32,
    /// La riga scelta coi tasti va tenuta in vista.
    pub(crate) segui: bool,
    pub(crate) hits: Vec<([i32; 4], Hit)>,
}

/// Numero all'italiana: 1.234,5.
pub fn numero(n: f64) -> String {
    let neg = n < 0.0;
    let c = ((if neg { -n } else { n }) * 100.0 + 0.5) as u64;
    let (int, dec) = (c / 100, c % 100);
    let s = format!("{int}");
    let mut o = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push('.');
        }
        o.push(ch);
    }
    if dec > 0 {
        o.push_str(&if dec % 10 == 0 { format!(",{}", dec / 10) } else { format!(",{dec:02}") });
    }
    if neg {
        o.insert(0, '-');
    }
    o
}

/// Importo in euro: sempre coi centesimi.
pub fn euro(n: f64) -> String {
    let s = numero(n);
    let cents = match s.split_once(',') {
        Some((_, d)) if d.len() == 1 => "0",
        Some(_) => "",
        None => ",00",
    };
    format!("{s}{cents} €")
}

/// Come si mostra un valore.
pub fn show(v: &Val) -> String {
    match v {
        Val::Num(n) => numero(*n),
        Val::Date(d) => format!("{:02}/{:02}/{}", d % 100, d / 100 % 100, d / 10000),
        Val::Bool(b) => String::from(if *b { "sì" } else { "no" }),
        Val::List(l) => l.join(", "),
        Val::Text(t) => t.clone(),
    }
}

impl Gestionale {
    pub fn new(base: Base) -> Gestionale {
        let mut base = base;
        if base.tables.is_empty() {
            base.add_table("Tabella 1");
        }
        Gestionale { base, in_card: false, changed: false, m: Metrics { w: 900, h: 560, ..Metrics::default() }, posti: Posti::lato(560), t: 0, view: None, screen: None, draft: String::new(), today: String::new(), officina: false, domande: Vec::new(), piece: None, map: false, filtro: None, drag: None, writing: false, sel: None, col: 0, edit: None, ask: None, find: String::new(), page: false, msg: String::new(), want_import: false, export: None, undo: Vec::new(), order: None, only: None, month: 0, day: 0, card_scroll: 0, card_of: (0, 0), panel_x: i32::MAX, anchor: None, extend: false, want_clip: None, want_files: false, files: Vec::new(), want_open: None, plan: Vec::new(), scroll: 0, segui: false, hits: Vec::new() }
    }

    pub fn narrow(&self) -> bool {
        self.m.w < 560
    }

    fn snap(&mut self) {
        if self.undo.len() >= 20 {
            self.undo.remove(0);
        }
        self.undo.push(self.base.clone());
        self.changed = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Sorgente della vista aperta (vuota = tutte le righe).
    pub fn src(&self) -> &str {
        self.view.and_then(|v| self.base.tables[self.t].views.get(v)).map_or("", |v| v.1.as_str())
    }

    /// Gruppi di righe della vista aperta, già filtrati dalla ricerca.
    pub fn groups(&self) -> (haiku_md::vault::View, Vec<(String, Vec<usize>)>) {
        let tb = &self.base.tables[self.t];
        let mut src = String::from(self.src());
        if let Some((f, desc)) = self.order.filter(|o| o.0 < tb.fields.len()) {
            src.push_str(&format!("\nsort: {}{}", if desc { "-" } else { "" }, tb.fields[f].name));
        }
        // Il calendario sul telefono è un elenco: in ordine di data.
        if let Some(f) = self.calendar().filter(|_| self.narrow() && self.order.is_none()) {
            src.push_str(&format!("\nsort: {}", tb.fields[f].name));
        }
        let (v, mut g) = self.base.view(self.t, &src);
        if let Some((f, want)) = self.only.as_ref().filter(|o| o.0 < tb.fields.len()) {
            for x in &mut g {
                x.1.retain(|&r| self.text(self.t, r, *f) == *want);
            }
        }
        if !self.find.is_empty() {
            let q = self.find.to_lowercase();
            let tb = &self.base.tables[self.t];
            for x in &mut g {
                x.1.retain(|&r| tb.rows[r].cells.iter().any(|c| c.to_lowercase().contains(&q)));
            }
        }
        (v, g)
    }

    /// Righe in fila, come le mostra la griglia.
    pub fn rows(&self) -> Vec<usize> {
        self.groups().1.into_iter().flat_map(|g| g.1).collect()
    }

    /// Colonne: i campi di `show` (tutti se non c'è).
    pub fn cols(&self) -> Vec<usize> {
        let (v, _) = self.base.view(self.t, self.src());
        let tb = &self.base.tables[self.t];
        let c: Vec<usize> = v.show.iter().filter_map(|n| if n == "name" || n == "nome" { Some(0) } else { tb.field(n) }).collect();
        if c.is_empty() { (0..tb.fields.len()).collect() } else { c }
    }

    /// La vista aperta a grafico.
    pub fn chart(&self) -> bool {
        self.base.view(self.t, self.src()).0.layout == Layout::Chart
    }

    /// Tabelle arrivate da un import: si aggiungono e si apre la prima.
    pub fn import(&mut self, ts: Vec<haiku_archivio::Table>) -> usize {
        let n = ts.len();
        if n > 0 {
            self.snap();
            let t = self.base.add_tables(ts);
            self.open_table(t);
        }
        n
    }

    /// La vista aperta come testo: intestazione e righe, i valori come si mostrano (per PDF e CSV).
    pub fn sheet(&self) -> Vec<Vec<String>> {
        let cols = self.cols();
        let tb = &self.base.tables[self.t];
        let mut out = alloc::vec![cols.iter().map(|&f| tb.fields[f].name.clone()).collect::<Vec<_>>()];
        for r in self.rows() {
            out.push(cols.iter().map(|&f| self.text(self.t, r, f)).collect());
        }
        out
    }

    /// Il valore come si mostra: gli importi con l'euro.
    pub fn text(&self, t: usize, r: usize, f: usize) -> String {
        match self.base.value(t, r, f) {
            Some(Val::Num(n)) if self.base.is_money(t, f) => euro(n),
            Some(v) => show(&v),
            None => String::new(),
        }
    }

    /// Le colonne e le righe (in vista) del rettangolo scelto.
    pub(crate) fn chosen(&self) -> (Vec<usize>, Vec<usize>) {
        let (rows, cols) = (self.rows(), self.cols());
        let Some(r) = self.sel else { return Default::default() };
        let (ar, af) = self.anchor.unwrap_or((r, self.col));
        let span = |v: &[usize], a: usize, b: usize| -> Vec<usize> {
            match (v.iter().position(|&x| x == a), v.iter().position(|&x| x == b)) {
                (Some(a), Some(b)) => v[a.min(b)..=a.max(b)].to_vec(),
                _ => Vec::new(),
            }
        };
        (span(&rows, ar, r), span(&cols, af, self.col))
    }

    /// Le celle scelte a schede e righe, come le leggono Griglia ed Excel; tutta la tabella, coi nomi dei campi.
    pub fn copy_text(&self) -> String {
        let (rows, cols) = self.chosen();
        let clean = |s: String| s.replace(['\t', '\n'], " ");
        let mut out: Vec<String> = Vec::new();
        if rows.len() > 1 && rows.len() == self.rows().len() && cols == self.cols() {
            out.push(cols.iter().map(|&f| clean(self.base.tables[self.t].fields[f].name.clone())).collect::<Vec<_>>().join("\t"));
        }
        for r in rows {
            out.push(cols.iter().map(|&f| clean(self.text(self.t, r, f))).collect::<Vec<_>>().join("\t"));
        }
        out.join("\n")
    }

    /// Svuota le celle scelte (dopo «taglia»).
    pub fn clear_chosen(&mut self) {
        let (rows, cols) = self.chosen();
        if rows.is_empty() {
            return;
        }
        self.snap();
        for r in rows {
            for &f in &cols {
                let _ = self.base.set(self.t, r, f, "");
            }
        }
    }

    /// Incolla righe e schede (da Griglia, Excel, o di qui) dalla cella scelta in giù; quel che non ci sta fa
    /// righe nuove. Un valore solo su più celle scelte le riempie tutte.
    pub fn paste(&mut self, clip: &str) {
        let mut lines: Vec<Vec<&str>> = clip.trim_end_matches(['\n', '\r']).split('\n').take(10_000).map(|l| l.trim_end_matches('\r').split('\t').collect()).collect();
        if clip.trim().is_empty() {
            return;
        }
        if let Some(s) = &mut self.edit {
            s.push_str(lines[0][0]);
            return;
        }
        if let Some((_, s)) = &mut self.ask {
            s.push_str(lines[0][0]);
            return;
        }
        let t = self.t;
        let cols = self.cols();
        let (sel_rows, sel_cols) = self.chosen();
        let rows = self.rows();
        let at_r = sel_rows.first().and_then(|r| rows.iter().position(|x| x == r)).unwrap_or(rows.len());
        let at_c = sel_cols.first().and_then(|f| cols.iter().position(|x| x == f)).unwrap_or(0);
        // La riga dei nomi (copiata con tutta la tabella) non è un dato.
        let head = lines.len() > 1 && lines[0].iter().enumerate().all(|(k, v)| cols.get(at_c + k).is_some_and(|&f| self.base.tables[t].fields[f].name == *v));
        if head {
            lines.remove(0);
        }
        let fill = lines.len() == 1 && lines[0].len() == 1 && (sel_rows.len() > 1 || sel_cols.len() > 1);
        if fill {
            let v = lines[0][0];
            lines = alloc::vec![alloc::vec![v; sel_cols.len()]; sel_rows.len()];
        }
        self.snap();
        let mut lost = 0;
        let mut last = self.sel;
        for (i, l) in lines.iter().enumerate() {
            let r = match rows.get(at_r + i) {
                Some(&r) => r,
                None => self.base.add_row(t),
            };
            for (k, v) in l.iter().enumerate() {
                let Some(&f) = cols.get(at_c + k) else { break };
                if !matches!(self.base.tables[t].fields[f].kind, Kind::Formula(_) | Kind::Rollup(_) | Kind::File) {
                    lost += self.base.set(t, r, f, v).is_err() as usize;
                }
            }
            if i == 0 {
                self.sel = Some(r);
                self.col = cols[at_c];
            }
            last = Some(r);
        }
        let width = lines.iter().map(|l| l.len()).max().unwrap_or(1);
        self.anchor = self.sel.map(|r| (r, self.col));
        (self.sel, self.col) = (last, cols[(at_c + width - 1).min(cols.len() - 1)]);
        self.msg = if lost > 0 { format!("{lost} valori non andavano bene per il loro campo.") } else { String::new() };
    }

    /// Aggiunge o toglie un file dagli allegati della cella.
    fn toggle(&mut self, r: usize, f: usize, path: &str) {
        self.snap();
        let c = &mut self.base.tables[self.t].rows[r].cells[f];
        let mut v: Vec<&str> = c.split('|').filter(|x| !x.is_empty()).collect();
        match v.iter().position(|&x| x == path) {
            Some(i) => _ = v.remove(i),
            None => v.push(path),
        }
        *c = v.join("|");
    }

    pub fn board(&self) -> bool {
        let (v, _) = self.base.view(self.t, self.src());
        v.layout == Layout::Board && !self.narrow()
    }

    /// La vista aperta a calendario: il campo data che la regola (il gruppo, o il primo).
    pub fn calendar(&self) -> Option<usize> {
        let (v, _) = self.base.view(self.t, self.src());
        let tb = &self.base.tables[self.t];
        let date = |f: &usize| tb.fields[*f].kind == Kind::Date;
        (v.layout == Layout::Calendar).then(|| tb.field(&v.group).filter(date).or_else(|| (0..tb.fields.len()).find(date)))?
    }

    /// Scrive la riga `key: value` nella vista aperta; se non c'è una vista, ne fa una che si chiama `name`.
    fn view_line(&mut self, name: &str, key: &str, value: &str) {
        self.snap();
        let tb = &mut self.base.tables[self.t];
        let k = match self.view.filter(|&k| k < tb.views.len()) {
            Some(k) => k,
            None => {
                tb.views.push((String::from(name), String::new()));
                tb.views.len() - 1
            }
        };
        let src = &mut tb.views[k].1;
        let mut lines: Vec<String> = src.lines().filter(|l| l.split(':').next().map(str::trim) != Some(key)).map(String::from).collect();
        lines.push(format!("{key}: {value}"));
        *src = lines.join("\n");
        self.view = Some(k);
    }

    /// Mostra la vista come tabella, lavagna, calendario o grafico, scegliendo da sé il campo che serve.
    fn show_as(&mut self, k: usize) {
        let tb = &self.base.tables[self.t];
        let pick = |want: fn(&Kind) -> bool| (want(&tb.fields[self.col].kind).then_some(self.col)).or_else(|| tb.fields.iter().position(|f| want(&f.kind))).map(|f| tb.fields[f].name.clone());
        let (name, layout, group) = match k {
            1 => ("Lavagna", "board", pick(|k| matches!(k, Kind::Choice(_))).or_else(|| pick(|k| matches!(k, Kind::Link(_) | Kind::Bool)))),
            2 => ("Calendario", "calendar", pick(|k| *k == Kind::Date)),
            3 => ("Grafico", "chart", pick(|k| matches!(k, Kind::Choice(_) | Kind::Link(_) | Kind::Bool))),
            _ => return if self.view.is_some() { self.view_line("", "as", "table") },
        };
        let Some(group) = group else {
            self.msg = String::from(if k == 2 { "Per il calendario serve un campo data." } else { "Serve un campo scelta o collegamento." });
            return;
        };
        self.view_line(name, "group", &group);
        self.view_line(name, "as", layout);
    }

    /// Via ordine e filtro al volo (dopo un cambio ai campi gli indici non valgono più).
    fn unfilter(&mut self) {
        (self.order, self.only) = (None, None);
    }

    /// Ordine al volo sul campo `f`: su, giù, niente.
    fn sort_by(&mut self, f: usize) {
        self.order = match self.order {
            Some((g, false)) if g == f => Some((f, true)),
            Some((g, true)) if g == f => None,
            _ => Some((f, false)),
        };
    }

    /// Testo da modificare per la cella (come la si scrive, non come si mostra).
    pub fn edit_text(&self, r: usize, f: usize) -> String {
        let tb = &self.base.tables[self.t];
        match &tb.fields[f].kind {
            Kind::Num | Kind::Money | Kind::Date | Kind::Link(_) => self.base.value(self.t, r, f).map(|v| show(&v)).unwrap_or_default(),
            _ => tb.rows[r].cells[f].clone(),
        }
    }

    pub fn open_table(&mut self, t: usize) {
        if t < self.base.tables.len() {
            (self.t, self.view, self.sel, self.col, self.edit, self.scroll, self.page, self.screen) = (t, None, None, 0, None, 0, false, None);
            (self.month, self.day, self.anchor) = (0, 0, None);
            self.unfilter();
        }
    }

    pub fn new_row(&mut self) {
        self.snap();
        let r = self.base.add_row_oggi(self.t, &self.today);
        (self.sel, self.col) = (Some(r), 0);
        self.edit = Some(String::new());
        self.page = self.narrow();
        self.segui = true;
    }

    /// Scrive la cella aperta. Falso se il valore non va (l'avviso dice perché).
    pub fn commit(&mut self) -> bool {
        let (Some(r), Some(text)) = (self.sel, self.edit.clone()) else { return true };
        if self.base.tables[self.t].rows[r].cells[self.col] == text {
            self.edit = None;
            return true;
        }
        let before = self.base.clone();
        match self.base.set(self.t, r, self.col, &text) {
            Ok(()) => {
                let prima = before.tables[self.t].rows[r].cells[self.col].clone();
                self.undo.push(before);
                self.changed = true;
                self.edit = None;
                self.msg.clear();
                self.fire(r, self.col, &prima);
                true
            }
            Err(e) => {
                self.msg = String::from(match e {
                    Bad::NotNumber => "Qui va un numero, per esempio 1.250,50.",
                    Bad::NotDate => "Qui va una data, per esempio 20/12/2026.",
                    Bad::Formula => "Questo campo si calcola da solo.",
                });
                false
            }
        }
    }

    /// Il campo `f` della riga `r` è cambiato: le regole `becomes` scattano, il Filo lo annota, l'avviso lo dice.
    fn fire(&mut self, r: usize, f: usize, prima: &str) {
        let done = haiku_archivio::regole::dopo(&mut self.base, self.t, r, f, prima, &show);
        if !done.is_empty() {
            self.msg = done.join(" · ");
            for d in done {
                self.note(d);
            }
        }
    }

    /// Avvisi delle regole a tempo per oggi (la scrivania li mostra una volta al giorno).
    pub fn avvisi(&self) -> Vec<String> {
        haiku_archivio::regole::avvisi(&self.base, &self.today, &show)
    }

    fn start_edit(&mut self) {
        let Some(r) = self.sel else { return };
        self.anchor = None;
        match self.base.tables[self.t].fields[self.col].kind {
            Kind::File => {
                self.want_files = true;
                self.ask = Some((Ask::Attach(r, self.col), String::new()));
            }
            Kind::Formula(_) | Kind::Rollup(_) => self.msg = "Questo campo si calcola da solo.".into(),
            Kind::Bool => {
                self.snap();
                let prima = self.base.tables[self.t].rows[r].cells[self.col].clone();
                let _ = self.base.set(self.t, r, self.col, if prima.is_empty() { "sì" } else { "" });
                self.fire(r, self.col, &prima);
            }
            _ => self.edit = Some(self.edit_text(r, self.col)),
        }
    }

    /// Sposta la scelta di `dr` righe e `dc` colonne.
    fn step(&mut self, dr: i32, dc: i32) {
        let (rows, cols) = (self.rows(), self.cols());
        if rows.is_empty() {
            return;
        }
        let at = self.sel.and_then(|r| rows.iter().position(|&x| x == r)).unwrap_or(0) as i32;
        let c = cols.iter().position(|&x| x == self.col).unwrap_or(0) as i32;
        self.sel = Some(rows[(at + dr).clamp(0, rows.len() as i32 - 1) as usize]);
        self.col = cols[(c + dc).clamp(0, cols.len() as i32 - 1) as usize];
        self.segui = true;
    }

    fn remove_row(&mut self) {
        if let Some(r) = self.sel {
            self.snap();
            self.base.remove_row(self.t, r);
            (self.sel, self.edit, self.page) = (None, None, false);
        }
    }

    /// Fine di una domanda: fa quel che chiedeva.
    fn answer(&mut self, a: Ask, s: String) {
        let s = String::from(s.trim());
        if s.is_empty() && !matches!(a, Ask::Find | Ask::ViewRules(_) | Ask::Confirm | Ask::DropTable | Ask::Attach(..)) {
            return;
        }
        let t = self.t;
        match a {
            // Invio con una parola scritta mette o toglie il primo file trovato; a vuoto chiude.
            Ask::Attach(r, f) if !s.is_empty() => {
                if let Some(p) = self.found(&s).first().cloned() {
                    self.toggle(r, f, &p);
                }
                self.ask = Some((Ask::Attach(r, f), String::new()));
            }
            Ask::NewTable => {
                self.snap();
                let t = self.base.add_table(&s);
                self.open_table(t);
            }
            Ask::RenameTable => {
                self.snap();
                self.base.rename_table(t, &s);
            }
            Ask::FieldName => self.ask = Some((Ask::FieldKind(s), String::new())),
            Ask::FieldKind(_) | Ask::Model | Ask::Retype(_) | Ask::Attach(..) => {}
            Ask::DropTable => {
                self.snap();
                if self.base.remove_table(t, &show) {
                    self.open_table(t.min(self.base.tables.len() - 1));
                }
            }
            Ask::NewScreen => self.new_screen(&s),
            Ask::Element(k) => self.add_element(k, &s),
            Ask::Note => self.note(format!("nota: {s}")),
            Ask::Build => {
                self.plan = haiku_archivio::piano::proponi(&s, &self.base);
                if self.plan.is_empty() {
                    self.msg = "Non ho capito: prova «un registro clienti con fatture e scadenze».".into();
                } else {
                    self.ask = Some((Ask::Confirm, String::new()));
                }
            }
            Ask::Confirm => {
                self.snap();
                let n = self.base.tables.len();
                haiku_archivio::piano::applica(&mut self.base, &core::mem::take(&mut self.plan));
                self.open_table(n.min(self.base.tables.len() - 1));
            }
            Ask::LinkTable(n) => self.add_field(&n, Kind::Link(s)),
            Ask::Formula(n) => self.add_field(&n, Kind::Formula(s)),
            Ask::Rollup(n) => self.add_field(&n, Kind::Rollup(s)),
            Ask::RenameField(f) => {
                self.snap();
                self.base.rename_field(t, f, &s);
            }
            Ask::ViewName => {
                self.snap();
                self.base.tables[t].views.push((s, String::new()));
                let k = self.base.tables[t].views.len() - 1;
                self.view = Some(k);
                self.ask = Some((Ask::ViewRules(k), String::from("sort: Nome\n")));
            }
            Ask::ViewRules(k) => {
                self.snap();
                self.base.tables[t].views[k].1 = s;
            }
            Ask::Find => self.find = s,
        }
    }

    fn add_field(&mut self, name: &str, kind: Kind) {
        self.snap();
        self.col = self.base.add_field(self.t, name, kind);
    }

    /// Tipo scelto per il campo nuovo `n`.
    fn pick_kind(&mut self, n: String, k: usize) {
        let kind = match k {
            1 => Kind::Num,
            2 => Kind::Date,
            3 => Kind::Bool,
            4 => Kind::Choice(Vec::new()),
            5 => return self.ask = Some((Ask::LinkTable(n), String::new())),
            6 => return self.ask = Some((Ask::Formula(n), String::new())),
            7 => Kind::Long,
            8 => Kind::Serial,
            9 => return self.ask = Some((Ask::Rollup(n), String::new())),
            10 => Kind::Money,
            11 => Kind::File,
            _ => Kind::Text,
        };
        self.ask = None;
        self.add_field(&n, kind);
    }

    /// Tipo nuovo per il campo `f` (le celle si rileggono; quelle che non vanno si svuotano, Ctrl+Z torna).
    fn retype(&mut self, f: usize, k: usize) {
        let kind = match k {
            0 => Kind::Text,
            1 => Kind::Num,
            2 => Kind::Date,
            3 => Kind::Bool,
            4 => Kind::Choice(Vec::new()),
            7 => Kind::Long,
            8 => Kind::Serial,
            10 => Kind::Money,
            _ => {
                self.msg = "Per questo tipo fai un campo nuovo.".into();
                return;
            }
        };
        self.ask = None;
        self.snap();
        self.unfilter();
        let lost = self.base.set_kind(self.t, f, kind, &show);
        if lost > 0 {
            self.msg = format!("{lost} valori non andavano bene e sono vuoti: Ctrl Z per tornare.");
        }
    }

    /// Un messaggio della scrivania: se l'ha usato.
    pub fn key(&mut self, k: u32) -> bool {
        if (self.ask.is_none() || k & K_SYS != 0) && self.posti.key(k, &self.m) {
            return true;
        }
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 {
                let d = (k as u8 as i8 as i32) * 40;
                let card = (self.narrow() && self.page) || (k >> 12 & 0xFFF) as i32 >= self.panel_x;
                let s = if card { &mut self.card_scroll } else { &mut self.scroll };
                *s = (*s - d).max(0);
            } else {
                self.m.misura(k);
            }
            return true;
        }
        if k & K_MENU != 0 {
            return self.menu(k as u16);
        }
        if k & K_CLICK != 0 {
            return self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
        }
        let ctrl = k & K_CTRL != 0;
        let shift = k & K_SHIFT != 0;
        let b = k & !(K_CTRL | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| !c.is_control());
        if let Some((a, mut s)) = self.ask.take() {
            let multi = matches!(a, Ask::ViewRules(_));
            match b {
                27 => return true,
                13 if multi && !ctrl => s.push('\n'),
                13 => {
                    self.answer(a, s);
                    return true;
                }
                8 | K_PAROLA | K_TUTTO => canc(&mut s, b),
                _ => match (ch, &a) {
                    (Some(c), Ask::FieldKind(_) | Ask::Retype(_)) => {
                        if let Some(d) = c.to_digit(10) {
                            self.ask = Some((a, s));
                            return self.click_hit(Hit::Kind((d as usize + 9) % 10));
                        }
                    }
                    (Some(c), Ask::Model) => {
                        if let Some(d) = c.to_digit(10).filter(|&d| (1..=haiku_archivio::MODELLI.len() as u32).contains(&d)) {
                            self.ask = Some((Ask::Model, String::new()));
                            return self.click_hit(Hit::Model(d as usize - 1));
                        }
                    }
                    (Some(c), _) if !ctrl => s.push(c),
                    _ => {}
                },
            }
            self.ask = Some((a, s));
            return true;
        }
        if !ctrl && self.write_screen(b, ch) {
            return true;
        }
        if ctrl {
            match ch.map(|c| c.to_ascii_lowercase()) {
                Some('n') => self.new_row(),
                Some('d') => return self.menu(19),
                Some('c') => return self.menu(57),
                Some('x') => return self.menu(58),
                Some('v') => return self.menu(59),
                Some('a') => return self.menu(60),
                Some('z') => return self.menu(10),
                Some('f') => self.ask = Some((Ask::Find, self.find.clone())),
                Some('b') => self.ask = Some((Ask::Build, String::new())),
                _ => return false,
            }
            return true;
        }
        if let Some(s) = &mut self.edit {
            match b {
                27 => {
                    self.edit = None;
                    self.msg.clear();
                }
                13 => {
                    if self.commit() && !self.narrow() {
                        self.step(1, 0);
                    }
                }
                9 => {
                    if self.commit() {
                        self.step(0, 1);
                    }
                }
                8 | K_PAROLA | K_TUTTO => canc(s, b),
                _ => match ch {
                    Some(c) => s.push(c),
                    None => return false,
                },
            }
            return true;
        }
        if self.officina && self.piece.is_some() && self.piece_key(b) {
            return true;
        }
        if matches!(b, K_UP | K_DOWN | K_LEFT | K_RIGHT) {
            self.anchor = if shift { self.anchor.or(self.sel.map(|r| (r, self.col))) } else { None };
        }
        match b {
            K_UP => self.step(-1, 0),
            K_DOWN => self.step(1, 0),
            K_LEFT => self.step(0, -1),
            K_RIGHT | 9 => self.step(0, 1),
            13 | 32 if self.sel.is_some() => self.start_edit(),
            13 => self.step(0, 0),
            27 if self.page => self.page = false,
            27 if !self.find.is_empty() => self.find.clear(),
            27 if self.anchor.is_some() => self.anchor = None,
            27 => self.sel = None,
            K_DEL | 8 if self.sel.is_some() => {
                if !matches!(self.base.tables[self.t].fields[self.col].kind, Kind::Formula(_) | Kind::Rollup(_)) {
                    self.edit = Some(String::new());
                    self.commit();
                }
            }
            _ => match ch {
                // Una lettera sulla cella scelta la riscrive da capo.
                Some(c) if self.sel.is_some() && !matches!(self.base.tables[self.t].fields[self.col].kind, Kind::Formula(_) | Kind::Rollup(_) | Kind::Bool) => {
                    self.edit = Some(String::from(c));
                }
                _ => return false,
            },
        }
        true
    }

    /// Voci del ☰ (id di `declare`).
    pub fn menu(&mut self, id: u16) -> bool {
        let t = self.t;
        match id {
            1 => self.new_row(),
            2 => self.ask = Some((Ask::FieldName, String::new())),
            3 => self.ask = Some((Ask::NewTable, String::new())),
            4 => self.ask = Some((Ask::ViewName, String::new())),
            5 => self.remove_row(),
            6 if self.base.tables[t].fields.len() > 1 && self.col > 0 => {
                self.snap();
                self.base.remove_field(t, self.col);
                self.col = 0;
                self.unfilter();
            }
            7 => self.ask = Some((Ask::RenameField(self.col), self.base.tables[t].fields[self.col].name.clone())),
            8 => self.ask = Some((Ask::RenameTable, self.base.tables[t].name.clone())),
            9 if self.view.is_some() => {
                let k = self.view.unwrap();
                self.ask = Some((Ask::ViewRules(k), self.base.tables[t].views[k].1.clone()));
            }
            10 => match self.undo.pop() {
                Some(b) => {
                    self.base = b;
                    self.changed = true;
                    self.unfilter();
                    self.t = self.t.min(self.base.tables.len() - 1);
                    self.view = self.view.filter(|&v| v < self.base.tables[self.t].views.len());
                    self.sel = self.sel.filter(|&r| r < self.base.tables[self.t].rows.len());
                    self.col = self.col.min(self.base.tables[self.t].fields.len() - 1);
                    self.edit = None;
                }
                None => return false,
            },
            11 if self.view.is_some() => {
                self.snap();
                self.base.tables[t].views.remove(self.view.take().unwrap());
            }
            12 => self.ask = Some((Ask::Find, self.find.clone())),
            13 => self.ask = Some((Ask::Model, String::new())),
            19 => {
                let Some(r) = self.sel else { return false };
                self.snap();
                self.sel = Some(self.base.copy_row(t, r));
                self.segui = true;
            }
            20 if self.base.tables.len() > 1 => self.ask = Some((Ask::DropTable, String::new())),
            21 if self.col > 0 => self.ask = Some((Ask::Retype(self.col), String::new())),
            22 | 23 => {
                let g = if id == 22 { self.col.wrapping_sub(1) } else { self.col + 1 };
                if self.col > 0 && g > 0 && g < self.base.tables[t].fields.len() {
                    self.snap();
                    self.unfilter();
                    self.base.swap_fields(t, self.col, g);
                    self.col = g;
                }
            }
            24 if self.col > 0 => {
                let names: Vec<String> = self.cols().into_iter().filter(|&f| f != self.col).map(|f| self.base.tables[t].fields[f].name.clone()).collect();
                self.view_line("Campi scelti", "show", &names.join(", "));
                self.col = 0;
            }
            25 if self.view.is_some() => self.view_line("", "show", ""),
            26 => self.order = Some((self.col, false)),
            27 => self.order = Some((self.col, true)),
            28 => {
                let Some(r) = self.sel else { return false };
                self.only = Some((self.col, self.base.value(t, r, self.col).map(|v| show(&v)).unwrap_or_default()));
                self.scroll = 0;
            }
            29 => {
                self.unfilter();
                self.find.clear();
            }
            50 if self.order.is_some() => {
                let (f, desc) = self.order.take().unwrap();
                let name = self.base.tables[t].fields[f].name.clone();
                self.view_line(&format!("Per {name}"), "sort", &format!("{}{name}", if desc { "-" } else { "" }));
            }
            51..=54 => self.show_as(id as usize - 51),
            57 | 58 if self.sel.is_some() || self.edit.is_some() => self.want_clip = Some(id as u8 - 57),
            59 => self.want_clip = Some(2),
            60 => {
                let (rows, cols) = (self.rows(), self.cols());
                let (Some(&a), Some(&z), Some(&c0), Some(&c1)) = (rows.first(), rows.last(), cols.first(), cols.last()) else { return false };
                (self.anchor, self.sel, self.col) = (Some((a, c0)), Some(z), c1);
            }
            55 => {
                let name = self.base.tables[t].fields[self.col].name.clone();
                self.view_line(&format!("Per {name}"), "group", &name);
            }
            14 => self.want_import = true,
            17 => self.ask = Some((Ask::Build, String::new())),
            30 => self.ask = Some((Ask::NewScreen, String::new())),
            31 | 32 => self.answer_q(0, (id == 31) as usize),
            34 => self.map = !self.map,
            33 => self.ask = Some((Ask::Note, String::new())),
            40..=47 => return self.click_hit(Hit::Element(id as usize - 40)),
            15 | 16 => self.export = Some(id as u8 - 15),
            56 => self.export = Some(3),
            18 if self.sel.is_some() => self.export = Some(2),
            100..=199 => self.open_table(id as usize - 100),
            200 => {
                self.view = None;
                self.unfilter();
            }
            201..=299 if (id as usize - 201) < self.base.tables[t].views.len() => {
                self.view = Some(id as usize - 201);
                self.unfilter();
            }
            _ => return false,
        }
        true
    }

    fn click(&mut self, x: i32, y: i32) -> bool {
        let Some(h) = self.hits.iter().rev().find(|(r, _)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|h| h.1.clone()) else {
            return false;
        };
        self.click_hit(h)
    }

    pub(crate) fn click_hit(&mut self, h: Hit) -> bool {
        self.writing = false;
        self.posti.scelto();
        if self.edit.is_some() && !matches!(h, Hit::Cell(..)) && !self.commit() {
            return true;
        }
        match h {
            Hit::No => return self.key(27),
            Hit::Yes => return self.key(13 | K_CTRL),
            Hit::Table(t) => self.open_table(t),
            Hit::Screen(k) => (self.screen, self.sel, self.piece, self.map, self.scroll, self.filtro) = (Some(k), None, None, false, 0, None),
            Hit::Rule(k) => self.msg = self.rule_test(k),
            Hit::NewScreen => self.ask = Some((Ask::NewScreen, String::new())),
            Hit::Element(k) if self.screen.is_some() => self.ask = Some((Ask::Element(k), String::new())),
            Hit::Element(_) => self.ask = Some((Ask::NewScreen, String::new())),
            Hit::Answer(c) => self.answer_q(0, c),
            Hit::Piece(i) => self.piece = Some(i),
            Hit::Map => (self.map, self.scroll) = (!self.map, 0),
            Hit::Filter(t, f, v) => {
                let new = Some((t, f, v));
                self.filtro = if self.filtro == new { None } else { new };
            }
            Hit::Unfilter => self.filtro = None,
            Hit::Strip(t, r) => self.drag = Some((t, r)),
            Hit::Day(_) => {}
            Hit::View(v) => {
                (self.view, self.sel, self.scroll, self.month, self.day) = (v, None, 0, 0, 0);
                self.unfilter();
            }
            Hit::Month(d) => self.month = if d == 0 { 0 } else { self.month + d },
            Hit::Date(d) => {
                if self.day == d {
                    if let Some(f) = self.calendar() {
                        self.new_row();
                        let r = self.sel.unwrap_or(0);
                        self.base.tables[self.t].rows[r].cells[f] = format!("{:04}-{:02}-{:02}", d / 10000, d / 100 % 100, d % 100);
                        self.col = 0;
                    }
                } else {
                    (self.day, self.sel, self.edit) = (d, None, None);
                }
            }
            Hit::NewTable => return self.menu(3),
            Hit::NewView => return self.menu(4),
            Hit::NewField => return self.menu(2),
            Hit::NewRow => self.new_row(),
            Hit::Head(f) => {
                self.col = f;
                self.sort_by(f);
            }
            Hit::Cell(r, f) => {
                if self.extend && self.sel.is_some() {
                    self.anchor = self.anchor.or(self.sel.map(|s| (s, self.col)));
                    (self.sel, self.col) = (Some(r), f);
                    return true;
                }
                self.anchor = None;
                if self.edit.is_some() && (self.sel, self.col) != (Some(r), f) && !self.commit() {
                    return true;
                }
                let again = (self.sel, self.col) == (Some(r), f);
                (self.sel, self.col) = (Some(r), f);
                if self.narrow() && !self.page {
                    self.page = true;
                } else if again && self.edit.is_none() || matches!(self.base.tables[self.t].fields[f].kind, Kind::Bool) {
                    self.start_edit();
                }
            }
            Hit::Kind(k) => {
                match self.ask.clone() {
                    Some((Ask::FieldKind(n), _)) => self.pick_kind(n, k),
                    Some((Ask::Retype(f), _)) => self.retype(f, k),
                    _ => {}
                }
            }
            Hit::Pick(t) => {
                if let Some((a @ Ask::LinkTable(_), _)) = self.ask.take() {
                    let n = self.base.tables[t].name.clone();
                    self.answer(a, n);
                }
            }
            Hit::NewChild(ct) => {
                let (Some(p), t) = (self.sel, self.t) else { return true };
                let id = self.base.tables[t].rows[p].id;
                let name = self.base.tables[t].name.clone();
                self.snap();
                let r = self.base.add_row_oggi(ct, &self.today);
                let tb = &mut self.base.tables[ct];
                if let Some(k) = tb.fields.iter().position(|f| f.kind == Kind::Link(name.clone())) {
                    tb.rows[r].cells[k] = format!("{id}");
                }
                let first = tb.fields.iter().position(|f| matches!(f.kind, Kind::Text | Kind::Long | Kind::Num)).unwrap_or(0);
                self.open_table(ct);
                (self.sel, self.col, self.page) = (Some(r), first, self.narrow());
                self.edit = Some(String::new());
            }
            Hit::AttachFile => self.start_edit(),
            Hit::OpenFile(p) => self.want_open = Some(p),
            Hit::Detach(p) => {
                if let Some(r) = self.sel {
                    self.toggle(r, self.col, &p);
                }
            }
            Hit::Toggle(p) => {
                if let Some((Ask::Attach(r, f), _)) = self.ask {
                    self.toggle(r, f, &p);
                }
            }
            Hit::Go(t, r) => {
                self.open_table(t);
                self.sel = Some(r);
                self.page = self.narrow();
            }
            Hit::Model(k) => {
                self.ask = None;
                self.snap();
                let t = self.base.add_tables(Base::parse(haiku_archivio::MODELLI[k].1).tables);
                self.open_table(t);
            }
            Hit::Back => self.page = false,
            Hit::Close => self.sel = None,
        }
        true
    }

    /// Riga in fondo: tabella, righe, avviso.
    /// Nome di una riga a parole: chi si chiama col numero (fatture) dice anche a chi è collegata.
    pub(crate) fn row_name(&self, t: usize, r: usize) -> String {
        let tb = &self.base.tables[t];
        let name = String::from(tb.title(r));
        match tb.fields.iter().position(|f| matches!(f.kind, Kind::Link(_))) {
            Some(l) if tb.fields[0].kind == Kind::Serial => format!("N. {name} · {}", self.base.value(t, r, l).map(|v| show(&v)).unwrap_or_default()),
            _ => name,
        }
    }

    /// La Prova di una regola, a parole: su quali righe scatterebbe oggi.
    pub fn rule_test(&self, k: usize) -> String {
        let (n, src) = &self.base.rules[k];
        match haiku_archivio::regole::prova(&self.base, src, &self.today) {
            None => format!("«{n}» scatta quando succede: non si prova sui dati di oggi."),
            Some(v) if v.is_empty() => format!("«{n}» oggi non scatterebbe."),
            Some(v) => {
                let names: Vec<String> = v.iter().take(4).map(|&(t, r)| self.row_name(t, r)).collect();
                format!("«{n}» oggi scatterebbe {} {}: {}.", v.len(), if v.len() == 1 { "volta" } else { "volte" }, names.join(", "))
            }
        }
    }

    /// Scrittura in una schermata con `thread Tabella of Collegamento` e `input`: Invio aggiunge il messaggio
    /// alla prima conversazione, come mio (senza «Da») e con la data di oggi.
    fn write_screen(&mut self, b: u32, ch: Option<char>) -> bool {
        let Some(src) = self.screen.and_then(|k| self.base.screens.get(k)).map(|s| s.1.clone()) else { return false };
        let Some(th) = src.split(['\t', '\n']).find_map(|e| e.strip_prefix("thread ")) else {
            // Pagina (Lettere) o copione: si scrive in fondo al testo, Invio va a capo.
            let Some((t, r, f)) = src.split(['\t', '\n']).find_map(|e| e.strip_prefix("editor ").or(e.strip_prefix("script "))).and_then(|e| self.page_row(e)) else { return false };
            let cell = self.base.tables[t].rows[r].cells[f].clone();
            let new = match (b, ch) {
                (8, _) => cell.chars().take(cell.chars().count().saturating_sub(1)).collect(),
                (13, _) => cell + "\n",
                (_, Some(c)) => format!("{cell}{c}"),
                _ => return false,
            };
            if !self.writing {
                self.snap();
                self.writing = true;
            }
            self.base.tables[t].rows[r].cells[f] = new;
            self.changed = true;
            return true;
        };
        if !src.contains("input ") {
            return false;
        }
        match (b, ch) {
            (8 | K_PAROLA | K_TUTTO, _) => canc(&mut self.draft, b),
            (13, _) if !self.draft.trim().is_empty() => {
                let (tn, of) = th.split_once(" of ").unwrap_or((th, ""));
                let Some(t) = self.base.table(tn) else { return false };
                self.snap();
                let tb = &self.base.tables[t];
                let text = tb.fields.iter().position(|f| f.kind == Kind::Long).unwrap_or(0);
                let (link, when) = (tb.field(of.trim()), tb.fields.iter().position(|f| f.kind == Kind::Date));
                let first = link.and_then(|f| tb.rows.first().map(|r| r.cells[f].clone()));
                let r = self.base.add_row(t);
                let cells = &mut self.base.tables[t].rows[r].cells;
                cells[text] = core::mem::take(&mut self.draft).trim().into();
                if let (Some(f), Some(v)) = (link, first) {
                    cells[f] = v;
                }
                if let Some(f) = when {
                    cells[f] = self.today.clone();
                }
            }
            (_, Some(c)) => self.draft.push(c),
            _ => return false,
        }
        true
    }

    pub fn status(&self) -> String {
        if !self.msg.is_empty() {
            return self.msg.clone();
        }
        let tb = &self.base.tables[self.t];
        let n = self.rows().len();
        let mut s = format!("{} · {} {} · {} campi", tb.name, n, if n == 1 { "riga" } else { "righe" }, tb.fields.len());
        if !self.find.is_empty() {
            s.push_str(&format!(" · cerca «{}»", self.find));
        }
        if let Some((f, v)) = self.only.as_ref().filter(|o| o.0 < tb.fields.len()) {
            s.push_str(&format!(" · solo {} = {}", tb.fields[*f].name, if v.is_empty() { "vuoto" } else { v }));
        }
        s
    }
}
