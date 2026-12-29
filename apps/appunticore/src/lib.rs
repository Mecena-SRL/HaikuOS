//! Appunti (docs/appunti.md): note Markdown che restano file `.md`. Il testo si scrive col cuore di
//! Testo (selezione, annulla, appunti); si legge col cuore Markdown (`haiku-md`) e si disegna
//! formattato, tranne il blocco dove sta il cursore che mostra i suoi segni («scrittura viva»).
//! Barra laterale (Diario di oggi, tutte, task, cartelle, etichette), elenco, nota; sul telefono
//! una colonna alla volta. Disegna a comandi come Testo; le larghezze delle lettere le dà la
//! scrivania (`need`, `give`). `no_std` + alloc.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

mod board;
mod draw;
mod graph;
mod nomi;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_md::{vault::Vault, Kind as BK};
pub use haiku_testo::{at, Pos, K_CLICK, K_CTRL, K_MENU, K_SHIFT, K_SYS, SYS_CERCA, SYS_WHEEL};
use haiku_testo::draw::SUGG;
use haiku_testo::{canc, Posti, Testo, K_ALT, K_DOWN, K_PAROLA, K_TUTTO, K_UP};

/// Voci delle larghezze: lettere 32..=255 e qualche segno.
const EXTRA: [char; 8] = ['•', '’', '“', '”', '—', '–', '…', '€'];
pub const SLOTS: usize = 224 + EXTRA.len();

pub fn slot_char(i: usize) -> char {
    if i < 224 { char::from_u32(i as u32 + 32).unwrap_or(' ') } else { EXTRA[i - 224] }
}

fn slot(c: char) -> Option<usize> {
    match c as u32 {
        32..=255 => Some(c as usize - 32),
        _ => EXTRA.iter().position(|&e| e == c).map(|i| 224 + i),
    }
}

/// Cosa mostra l'elenco.
#[derive(Clone, PartialEq, Debug)]
pub enum Filter {
    All,
    /// Note con task aperti.
    Tasks,
    Folder(String),
    Tag(String),
    /// Ricerca (Ctrl+K): le parole scritte.
    Search(String),
}

/// Zona cliccabile: cosa succede.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Hit {
    New,
    Filter(Filter),
    Today,
    Note(usize),
    /// Riga del sorgente, x del clic dall'inizio del testo (riga a vista grezza) o -1 (fine riga).
    Row(usize, i32, i32),
    Task(usize),
    Link(String),
    Back,
    /// Il nome sopra la nota: si cambia.
    Rename,
    /// La riga di «Trova»: il clic non va alla nota sotto.
    Find,
    /// Voce del menu `/` (indice in `SLASH`).
    /// Carta della lavagna (nota): si apre, o si trascina in un'altra colonna.
    Card(usize),
    /// Colonna della lavagna: campo e valore che prende la carta lasciata qui.
    Column(String, String),
    /// Lavagna libera: scheda, pallino per collegare, fondo, barra, nota da aggiungere.
    BNode(usize),
    BHandle(usize),
    BColore(usize),
    BBack,
    BTool(board::Tool),
    BPick(usize),
    /// Grafo: apre o chiude la vista; nota del grafo.
    Graph,
    GNode(usize),
    /// Immagine o allegato nella nota (nome del file): la scrivania lo apre.
    Attach(String),
    /// File da allegare scelto nell'elenco.
    Pick(String),
}

/// L'editor di una nota: il correttore segna gli sbagli mentre si scrive.
fn nota(testo: &str) -> Testo {
    let mut t = Testo::new(testo, "nota.md");
    t.rivede = true;
    t
}

/// Il dito o il tasto si alza (dopo `K_CLICK` e i trascinamenti con `K_SHIFT`).
pub const K_RELEASE: u32 = K_CLICK | K_ALT;
/// Segno delle note cifrate (lo scrive la scrivania): `%%haiku-cifrata <esadecimale>%%` sotto la testata.
pub const LOCK: &str = "%%haiku-cifrata ";

/// Nota chiusa a chiave: qui c'è solo il testo cifrato.
pub fn locked(src: &str) -> bool {
    src.contains(LOCK)
}

/// Carta presa: nota, dove sta il puntatore, se si è mossa, da dove è partita.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grab {
    pub note: usize,
    pub at: (i32, i32),
    pub moved: bool,
    from: (i32, i32),
}

/// Menu `/`: nome a schermo e testo da inserire (`\u{1}` = dove resta il cursore, `{oggi}` = data).
pub const SLASH: [(&str, &str, &str); 15] = [
    ("#", "Titolo", "# \u{1}"),
    ("##", "Sottotitolo", "## \u{1}"),
    ("[ ]", "Task", "- [ ] \u{1}"),
    ("-", "Elenco puntato", "- \u{1}"),
    ("1.", "Elenco numerato", "1. \u{1}"),
    (">", "Citazione", "> \u{1}"),
    ("[!]", "Riquadro", "> [!tip] \u{1}\n> "),
    ("[[", "Collegamento a una nota", "[[\u{1}]]"),
    ("|", "Tabella", "| \u{1} |  |\n|---|---|\n|  |  |"),
    ("|=|", "Vista a tabella", "```view\nfrom: \u{1}\nshow: name\nas: table\n```"),
    ("|||", "Lavagna", "```view\nfrom: \u{1}\ngroup: stato: da fare, in corso, fatto\nas: board\n```"),
    ("```", "Codice", "```\n\u{1}\n```"),
    ("$$", "Formula", "$$\n\u{1}\n$$"),
    ("---", "Linea", "---\n\u{1}"),
    ("31", "Data di oggi", "{oggi}\u{1}"),
];

pub struct Appunti {
    /// Note: percorso senza `.md` (cartelle con `/`) e testo. Lo carica e lo salva la scrivania.
    pub notes: Vec<(String, String)>,
    /// Note cambiate da salvare (indici in `notes`); la scrivania le svuota.
    pub changed: Vec<usize>,
    /// Nota aperta.
    pub cur: Option<usize>,
    /// Il testo scelto com'è a video.
    pub(crate) scelta: Option<[i32; 4]>,
    /// Accanto a che cosa si sceglie il colore: lo legge e lo toglie l'app (`Chiede::Colore`).
    pub colora: Option<[i32; 4]>,
    pub t: Testo,
    pub filter: Filter,
    /// Oggi, `AAAA-MM-GG` (per il Diario).
    pub today: String,
    /// Tutto il sorgente a vista (Ctrl+/).
    pub raw: bool,
    /// Telefono: true = la nota, false = l'elenco.
    pub page_note: bool,
    /// Ricerca in corso (Ctrl+K): i tasti vanno alla domanda.
    pub searching: bool,
    /// La Cerca la disegna il sistema nel titolo (`SYS_CERCA`): niente campo sopra l'elenco.
    pub cerca: bool,
    pub(crate) adv: [Vec<u16>; 2],
    pub(crate) vault: Vault,
    pub(crate) note: haiku_md::Note,
    pub(crate) seen: u32,
    pub(crate) scroll: [i32; 2],
    pub(crate) hits: Vec<([i32; 4], Hit)>,
    /// Altezza della nota disegnata e y del cursore (per tenerlo in vista).
    pub(crate) doc_h: i32,
    pub(crate) caret_y: Option<(i32, i32)>,
    pub(crate) sel_list: usize,
    /// Versione, cursore e nota dell'ultimo inseguimento del cursore.
    pub(crate) followed: (u32, usize, usize, usize),
    /// Modalità Focus: solo la pagina.
    pub focus: bool,
    /// Menu `/` aperto: dove sta la `/` e la voce scelta.
    pub(crate) slash: Option<Pos>,
    /// Dove comincia, nell'ultimo disegno.
    pub(crate) slash_r: [i32; 4],
    pub(crate) grab: Option<Grab>,
    /// Lavagna libera aperta (nota `.canvas`).
    pub(crate) board: Option<board::Board>,
    /// Grafo a vista al posto della nota.
    pub show_graph: bool,
    /// Posizioni del grafo e per quali collegamenti sono state calcolate.
    pub(crate) graph: (u64, Vec<(i32, i32)>),
    /// Esportazione chiesta (la fa la scrivania): 0 PDF, 1 Word, 2 Presentazione.
    pub export: Option<u8>,
    /// Importazione da Scaricati chiesta (la fa la scrivania, poi `import`).
    pub want_import: bool,
    /// Password che si sta scrivendo: 0 per aprire la nota cifrata, 1 per cifrarla; e se l'ultima era sbagliata.
    pub pw: Option<(u8, String)>,
    pub pw_err: bool,
    /// Per la scrivania: (0 apri, 1 cifra, 2 richiudi, 3 togli la cifratura; nota; password).
    pub want_crypt: Option<(u8, usize, String)>,
    /// Note cifrate aperte: in chiaro qui, cifrate nel file.
    pub unlocked: Vec<usize>,
    /// Riquadri dove la scrivania disegna le immagini (coordinate dell'area, nome del file).
    pub images: Vec<([i32; 4], String)>,
    posti: Posti,
    /// Per la scrivania: apri questo file; dammi i file da allegare.
    pub want_open: Option<String>,
    pub want_files: bool,
    /// File che si possono allegare (li dà la scrivania): l'elenco è aperto finché c'è.
    pub pick: Option<Vec<String>>,
    /// L'elenco aperto è quello dei modelli, non dei file.
    pub models: bool,
    /// Nome che si sta scrivendo per la nota aperta, e se non va bene.
    pub ren: Option<String>,
    pub(crate) ren_err: bool,
    /// Per la scrivania: il file della nota segue il suo nome nuovo; la nota va nel Cestino.
    pub want_move: Vec<usize>,
    pub want_trash: Option<usize>,
    /// Data di modifica di ogni nota (la dà la scrivania); chi non l'ha ancora è appena nata.
    pub when: Vec<u32>,
    /// Elenco per nome; di norma le più recenti stanno in cima.
    pub by_name: bool,
    /// «Trova» nella nota aperta: quel che si cerca.
    pub find: Option<String>,
}

/// Modelli pronti: nome, nota nuova (`{{data}}` = oggi, `{{titolo}}` = nome). Quelli dell'utente stanno in `Modelli/`.
/// Cosa c'è dentro, per l'elenco dei modelli.
pub const MODELLI_DI: [&str; 4] = ["Presenti, ordine del giorno, decisioni, da fare", "Obiettivo, passi, stato e scadenza", "Autore, citazioni, cosa mi porto via", "Obiettivi e un titolo per giorno"];

/// `2026-12-01` → `1 dicembre 2026`.
pub fn giorno(d: &str) -> String {
    const M: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
    let n = |r: core::ops::Range<usize>| d.get(r).and_then(|x| x.parse::<usize>().ok());
    match (n(0..4), n(5..7), n(8..10)) {
        (Some(y), Some(m @ 1..=12), Some(g)) => format!("{g} {} {y}", M[m - 1]),
        _ => String::from(d),
    }
}

const MODELLI: [(&str, &str); 4] = [
    ("Riunione", "---\ntags: [riunione]\ndata: {{data}}\n---\n# Riunione del {{giorno}}\n\n**Presenti:** \n\n## Ordine del giorno\n\n- \n\n## Decisioni\n\n- \n\n## Da fare\n\n- [ ] \n"),
    ("Progetto", "---\ntags: [progetto]\nstato: da fare\nscadenza: \n---\n# {{titolo}}\n\n> [!note] Obiettivo\n> \n\n## Passi\n\n- [ ] \n\n## Note collegate\n\n"),
    ("Libro", "---\ntags: [libro]\nautore: \nstato: da leggere\nvoto: \n---\n# {{titolo}}\n\n## In breve\n\n## Citazioni\n\n> \n\n## Cosa mi porto via\n\n- \n"),
    ("Settimana", "---\ntags: [settimana]\n---\n# Settimana del {{giorno}}\n\n## Obiettivi\n\n- [ ] \n\n## Lunedì\n\n## Martedì\n\n## Mercoledì\n\n## Giovedì\n\n## Venerdì\n\n## Com'è andata\n\n"),
];

/// Il file si mostra come immagine.
pub fn is_image(name: &str) -> bool {
    let l = name.to_lowercase();
    [".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp"].iter().any(|e| l.ends_with(e))
}

impl Appunti {
    pub fn new(notes: Vec<(String, String)>, today: &str) -> Appunti {
        let mut a = Appunti {
            notes,
            changed: Vec::new(),
            cur: None,
            t: nota(""),
            filter: Filter::All,
            today: String::from(today),
            raw: false,
            page_note: false,
            searching: false,
            cerca: false,
            adv: [Vec::new(), Vec::new()],
            vault: Vault::default(),
            note: haiku_md::Note::default(),
            seen: u32::MAX,
            scroll: [0, 0],
            hits: Vec::new(),
            doc_h: 0,
            caret_y: None,
            sel_list: 0,
            followed: (u32::MAX, 0, 0, 0),
            focus: false,
            slash: None,
            slash_r: [0; 4],
            grab: None,
            board: None,
            show_graph: false,
            graph: (0, Vec::new()),
            export: None,
            want_import: false,
            pw: None,
            pw_err: false,
            want_crypt: None,
            unlocked: Vec::new(),
            images: Vec::new(),
            posti: Posti::lato(860),
            want_open: None,
            want_files: false,
            pick: None,
            models: false,
            ren: None,
            ren_err: false,
            want_move: Vec::new(),
            want_trash: None,
            when: Vec::new(),
            by_name: false,
            find: None,
            scelta: None,
            colora: None,
        };
        a.reindex();
        if let Some(&i) = a.list().first() {
            a.open(i);
        }
        // Sul telefono si parte dall'elenco.
        a.page_note = false;
        a
    }

    /// Larghezze che mancano: 0 interfaccia, 1 lettura con le grazie.
    pub fn need(&self) -> Option<u8> {
        (0..2).find(|&i| self.adv[i].len() < SLOTS).map(|i| i as u8)
    }

    /// Larghezze a 64 punti (in 1/64) di `slot_char(i)`.
    pub fn give(&mut self, face: u8, w: &[u16]) {
        if let Some(a) = self.adv.get_mut(face as usize) {
            *a = w.to_vec();
            a.resize(SLOTS, 2048);
        }
    }

    /// Larghezza di `s` nel carattere `face` a corpo `size`.
    pub fn tw(&self, face: usize, size: i32, bold: bool, s: &str) -> i32 {
        let a = &self.adv[face.min(1)];
        // Ogni lettera si arrotonda al punto, come la disegna la scrivania.
        let w: i32 = s.chars().map(|c| (slot(c).and_then(|i| a.get(i)).map_or(2048, |&v| v as i32) * size + 2048) / 4096).sum();
        if bold { w * 106 / 100 } else { w }
    }

    pub fn narrow(&self) -> bool {
        self.t.m.w < 560
    }

    /// Cartelle ed etichette: a fianco, o sopra le note; non nel Focus né sopra una nota a tutta pagina.
    pub(crate) fn posti(&self) -> Posti {
        self.posti.se(!self.focus && self.pick.is_none() && !(self.narrow() && self.page_note && self.cur.is_some()))
    }

    pub(crate) fn reindex(&mut self) {
        self.vault = Vault::default();
        for (p, s) in &self.notes {
            // Le lavagne entrano col nome e con le note che portano (fili del grafo), senza il loro testo.
            if p.ends_with(".canvas") {
                let c = haiku_md::canvas::Canvas::parse(s);
                let links: String = c.nodes.iter().filter(|n| n.kind == haiku_md::canvas::NodeKind::File).map(|n| format!("[[{}]] ", n.text.trim_end_matches(".md"))).collect();
                self.vault.add(p, &links);
            } else {
                self.vault.add(p, s);
            }
        }
    }

    /// Note dell'elenco, nell'ordine: per la ricerca chi ha le parole nel nome prima; il Diario in cima.
    pub fn list(&self) -> Vec<usize> {
        let v = &self.vault.notes;
        let mut l: Vec<usize> = match &self.filter {
            Filter::Search(q) => return self.vault.search(q),
            Filter::All => (0..v.len()).collect(),
            Filter::Tasks => (0..v.len()).filter(|&i| v[i].open > 0).collect(),
            Filter::Folder(f) => (0..v.len()).filter(|&i| v[i].path.rsplit_once('/').is_some_and(|p| p.0 == f)).collect(),
            Filter::Tag(t) => (0..v.len()).filter(|&i| v[i].tags.iter().any(|x| x == t || x.starts_with(&format!("{t}/")))).collect(),
        };
        // Prima le fissate; poi le più recenti, o per nome (col Diario davanti).
        let name = |i: usize| v[i].name().to_lowercase();
        l.sort_by(|&a, &b| {
            self.pinned(b).cmp(&self.pinned(a)).then_with(|| {
                if !self.by_name {
                    let t = |i: usize| self.when.get(i).copied().unwrap_or(u32::MAX);
                    return t(b).cmp(&t(a)).then_with(|| name(a).cmp(&name(b)));
                }
                let d = |i: usize| v[i].name().starts_with("Diario ");
                d(b).cmp(&d(a)).then_with(|| if d(a) && d(b) { v[b].path.cmp(&v[a].path) } else { name(a).cmp(&name(b)) })
            })
        });
        l
    }

    /// Cartelle (prima parte del percorso) con quante note.
    pub fn folders(&self) -> Vec<(String, usize)> {
        let mut f: Vec<(String, usize)> = Vec::new();
        for e in &self.vault.notes {
            if let Some((d, _)) = e.path.rsplit_once('/') {
                match f.iter_mut().find(|x| x.0 == d) {
                    Some(x) => x.1 += 1,
                    None => f.push((String::from(d), 1)),
                }
            }
        }
        f.sort();
        f
    }

    /// Apre la nota `i` (quella aperta è già salvata a ogni tasto).
    pub fn open(&mut self, i: usize) {
        if i >= self.notes.len() {
            return;
        }
        if self.cur.is_some_and(|c| c != i) {
            self.autoname();
        }
        (self.ren, self.find) = (None, None);
        self.cur = Some(i);
        self.show_graph = false;
        let m = self.t.m;
        let board = self.notes[i].0.ends_with(".canvas");
        self.board = board.then(|| board::Board::new(&self.notes[i].1));
        self.t = nota(if board { "" } else { &self.notes[i].1 });
        self.t.resize(m);
        // Il cursore in fondo alla testata e al primo titolo: si scrive subito sotto.
        let n = haiku_md::parse(&self.notes[i].1);
        let row = if board { 0 } else { n.blocks.first().filter(|b| matches!(b.kind, BK::H(_))).map_or(0, |b| self.notes[i].1[..b.at.start].matches('\n').count()) };
        self.t.go(at(row, self.t.lines[row].chars().count()), false);
        self.seen = u32::MAX;
        self.scroll[1] = 0;
        self.page_note = true;
        self.searching = false;
        self.slash = None;
        self.pw = locked(&self.notes[i].1).then(String::new).map(|s| (0, s));
        self.pw_err = false;
        self.sync();
    }

    /// La scrivania ha aperto (o appena cifrato) la nota `i`: `text` è in chiaro.
    pub fn reveal(&mut self, i: usize, text: String) {
        self.notes[i].1 = text;
        if !self.unlocked.contains(&i) {
            self.unlocked.push(i);
        }
        self.reindex();
        if self.cur == Some(i) {
            self.open(i);
        }
    }

    /// Torna chiusa: nella nota resta il testo cifrato del file.
    pub fn conceal(&mut self, i: usize, cipher: String) {
        self.notes[i].1 = cipher;
        self.unlocked.retain(|&x| x != i);
        self.reindex();
        if self.cur == Some(i) {
            self.open(i);
        }
    }

    /// Dopo ogni cambio del testo: nota, indice, da salvare.
    fn sync(&mut self) {
        if self.seen == self.t.ver {
            return;
        }
        self.seen = self.t.ver;
        if self.is_board() {
            return self.board_save();
        }
        let Some(i) = self.cur else { return };
        let s = self.t.text();
        if s != self.notes[i].1 {
            self.notes[i].1 = s;
            if !self.changed.contains(&i) {
                self.changed.push(i);
            }
            let p = self.notes[i].0.clone();
            self.vault.add(&p, &self.notes[i].1);
        }
        self.note = haiku_md::parse(&self.notes[i].1);
    }

    /// Nuova nota (o quella che c'è già con quel nome).
    pub fn create(&mut self, name: &str, body: &str) -> usize {
        let i = match self.notes.iter().position(|n| n.0.eq_ignore_ascii_case(name)) {
            Some(i) => i,
            None => {
                self.notes.push((String::from(name), String::from(body)));
                self.changed.push(self.notes.len() - 1);
                self.reindex();
                self.notes.len() - 1
            }
        };
        self.open(i);
        i
    }

    /// Mette `![[nome]]` in una riga sua sotto il cursore: l'immagine o l'allegato si vede nella nota.
    pub fn attach(&mut self, name: &str) {
        if self.cur.is_none() || self.is_board() {
            return;
        }
        let row = self.t.cur.row;
        let end = self.t.lines[row].chars().count();
        self.t.go(at(row, end), false);
        let pre = if self.t.lines[row].trim().is_empty() { "" } else { "\n\n" };
        for c in format!("{pre}![[{name}]]\n").chars() {
            self.t.key(if c == '\n' { 13 } else { c as u32 });
        }
        self.sync();
    }

    /// Aggiunge le note importate (salta i nomi che ci sono già) e apre la prima: quante sono.
    pub fn import(&mut self, v: Vec<(String, String)>) -> usize {
        let start = self.notes.len();
        for (name, body) in v {
            if !self.notes.iter().any(|n| n.0.eq_ignore_ascii_case(&name)) {
                self.notes.push((name, body));
                self.changed.push(self.notes.len() - 1);
            }
        }
        let n = self.notes.len() - start;
        if n > 0 {
            self.reindex();
            self.filter = Filter::All;
            self.open(start);
        }
        n
    }

    /// `base`, o `base 2`, `base 3`… se c'è già.
    fn free_name(&self, base: &str) -> String {
        let mut n = 1;
        loop {
            let s = if n == 1 { String::from(base) } else { format!("{base} {n}") };
            if !self.notes.iter().any(|x| x.0.eq_ignore_ascii_case(&s)) {
                return s;
            }
            n += 1;
        }
    }

    pub fn new_note(&mut self) {
        // In una cartella la nota nasce lì.
        let dir = match &self.filter {
            Filter::Folder(f) => format!("{f}/"),
            _ => {
                self.filter = Filter::All;
                String::new()
            }
        };
        let name = self.free_name(&format!("{dir}Senza titolo"));
        self.create(&name, "# \n");
        self.t.go(at(0, 2), false);
    }

    /// Nomi dei modelli: i pronti, poi le note della cartella `Modelli`.
    pub fn model_names(&self) -> Vec<String> {
        let mut v: Vec<String> = MODELLI.iter().map(|m| String::from(m.0)).collect();
        v.extend(self.notes.iter().filter(|n| n.0.starts_with("Modelli/") && !n.0.ends_with(".canvas")).map(|n| n.0.clone()));
        v
    }

    /// Nota nuova da un modello; il cursore va in fondo al primo titolo.
    pub fn from_model(&mut self, m: &str) {
        let body = match MODELLI.iter().find(|x| x.0 == m) {
            Some(x) => String::from(x.1),
            None => match self.notes.iter().find(|n| n.0 == m) {
                Some(n) => n.1.clone(),
                None => return,
            },
        };
        let short = m.rsplit('/').next().unwrap_or(m);
        let dated = body.lines().any(|l| l.starts_with("# ") && (l.contains("{{data}}") || l.contains("{{giorno}}")));
        let name = self.free_name(&if dated { format!("{short} {}", self.today) } else { format!("{short} nuovo") });
        let body = body.replace("{{giorno}}", &giorno(&self.today)).replace("{{data}}", &self.today).replace("{{date}}", &self.today).replace("{{titolo}}", &name).replace("{{title}}", &name);
        self.filter = Filter::All;
        self.create(&name, &body);
        if let Some(r) = self.t.lines.iter().position(|l| l.starts_with("# ")) {
            let c = self.t.lines[r].chars().count();
            self.t.go(at(r, c), false);
        }
    }

    /// Il Diario di oggi, creato al primo uso con i task aperti del giorno prima.
    pub fn today_note(&mut self) {
        let name = format!("Diario {}", self.today);
        if self.notes.iter().any(|n| n.0 == name) {
            let i = self.notes.iter().position(|n| n.0 == name).unwrap();
            self.open(i);
            return;
        }
        let mut body = format!("# {}\n\n", giorno(&self.today));
        // Task non fatti dell'ultimo Diario: si portano avanti.
        if let Some(prev) = self.notes.iter().filter(|n| n.0.starts_with("Diario ")).max_by(|a, b| a.0.cmp(&b.0)) {
            let n = haiku_md::parse(&prev.1);
            for (b, done) in n.tasks() {
                if !done {
                    body.push_str(&format!("- [ ] {}\n", n.blocks[b].text()));
                }
            }
        }
        body.push('\n');
        self.create(&name, &body);
        self.t.go(self.t_end(), false);
    }

    fn t_end(&self) -> Pos {
        let r = self.t.lines.len() - 1;
        at(r, self.t.lines[r].chars().count())
    }

    /// Spunta o toglie la spunta del task sulla riga `row`.
    pub fn toggle_row(&mut self, row: usize) -> bool {
        let l = &self.t.lines[row];
        let Some(p) = l.find("[ ]").or_else(|| l.find("[x]")).or_else(|| l.find("[X]")) else { return false };
        if !l[..p].trim_start().trim_start_matches(['-', '*', '+', ' ']).trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')').trim().is_empty() {
            return false;
        }
        let c = l[..p + 1].chars().count();
        let new = if &l[p + 1..p + 2] == " " { "x" } else { " " };
        let cur = self.t.cur;
        self.t.replace_range(at(row, c), at(row, c + 1), new);
        self.t.go(cur, false);
        self.sync();
        true
    }

    /// Segue un collegamento `[[x]]`: apre la nota, o la crea se non c'è.
    pub fn follow(&mut self, target: &str) {
        if target.contains("://") {
            return;
        }
        match self.vault.resolve(target) {
            Some(i) => {
                let p = self.vault.notes[i].path.clone();
                let j = self.notes.iter().position(|n| n.0 == p).unwrap_or(i);
                self.open(j);
            }
            None => {
                let name = String::from(target.split('#').next().unwrap_or(target).trim());
                self.create(&name, &format!("# {name}\n\n"));
                self.t.go(self.t_end(), false);
            }
        }
    }

    /// Chi porta alla nota aperta: (nota, frase con il collegamento).
    pub fn backlinks(&self) -> Vec<(usize, String)> {
        let Some(c) = self.cur else { return Vec::new() };
        let Some(me) = self.vault.notes.iter().position(|e| e.path == self.notes[c].0) else { return Vec::new() };
        let mut v = Vec::new();
        for i in self.vault.backlinks(me) {
            let e = &self.vault.notes[i];
            let line = e.note.blocks.iter().find(|b| b.spans.iter().any(|s| s.st & (haiku_md::WIKI | haiku_md::EMBED) != 0 && self.vault.resolve(&s.link) == Some(me))).map(|b| b.text()).unwrap_or_default();
            let j = self.notes.iter().position(|n| n.0 == e.path).unwrap_or(i);
            v.push((j, line));
        }
        v
    }

    /// A capo in un elenco: la voce continua; su una voce vuota l'elenco finisce.
    fn enter(&mut self) -> bool {
        let Pos { row, col } = self.t.cur;
        let l = self.t.lines[row].clone();
        if col != l.chars().count() || self.t.sel().is_some() {
            return false;
        }
        let ind: String = l.chars().take_while(|c| *c == ' ').collect();
        let t = &l[ind.len()..];
        let (mark, rest) = if let Some(r) = t.strip_prefix("- [ ] ").or(t.strip_prefix("- [x] ")) {
            (String::from("- [ ] "), r)
        } else if let Some(r) = t.strip_prefix("- ").or(t.strip_prefix("* ")) {
            (String::from(&t[..2]), r)
        } else if let Some(r) = t.strip_prefix("> ") {
            (String::from("> "), r)
        } else {
            let d = t.bytes().take_while(u8::is_ascii_digit).count();
            match t.get(d..d + 2) {
                Some(". ") if d > 0 => (format!("{}. ", t[..d].parse::<u32>().unwrap_or(0) + 1), &t[d + 2..]),
                _ => return false,
            }
        };
        if rest.trim().is_empty() {
            self.t.replace_range(at(row, 0), at(row, l.chars().count()), "");
            self.t.go(at(row, 0), false);
        } else {
            self.t.type_str(&format!("\n{ind}{mark}"));
        }
        true
    }

    /// Le voci che finiscono quel che si scrive dopo la «/» (i blocchi) o dopo «[[» (le note): lettere, nome e che
    /// cosa si scrive.
    pub fn slash_items(&self) -> Vec<(&str, &str, String)> {
        let Some(p) = self.slash else { return Vec::new() };
        let l: String = self.t.lines[p.row].chars().skip(p.col).take(self.t.cur.col.saturating_sub(p.col)).collect::<String>().to_lowercase();
        if let Some(q) = l.strip_prefix("[[") {
            let qui = self.cur.map(|i| self.notes[i].0.as_str());
            let mut v: Vec<&str> = self.notes.iter().map(|n| n.0.as_str()).filter(|n| Some(*n) != qui).map(|n| n.rsplit('/').next().unwrap_or(n)).filter(|n| n.to_lowercase().contains(q)).collect();
            // Prima quelle che cominciano così.
            v.sort_by_key(|n| (!n.to_lowercase().starts_with(q), n.to_lowercase()));
            v.dedup();
            return v.into_iter().take(12).map(|n| ("[[", n, format!("[[{n}]]\u{1}"))).collect();
        }
        let q = l.get(1..).unwrap_or("");
        SLASH.iter().filter(|v| v.1.to_lowercase().split(' ').any(|w| w.starts_with(q))).map(|v| (v.0, v.1, v.2.replace("{oggi}", &self.today))).collect()
    }

    /// Mette la voce `k` al posto di quel che si era scritto.
    pub fn slash_put(&mut self, k: usize) {
        let Some(s) = self.slash_items().into_iter().nth(k).map(|v| v.2) else { return };
        let Some(p) = self.slash.take() else { return };
        let (pre, _) = s.split_once('\u{1}').unwrap_or((&s, ""));
        let (dr, dc) = (pre.matches('\n').count(), pre.rsplit('\n').next().map_or(0, |l| l.chars().count()));
        // Un collegamento già chiuso non si chiude due volte.
        let chiuso = s.starts_with("[[") && self.t.lines[p.row].chars().skip(self.t.cur.col).take(2).eq("]]".chars());
        self.t.replace_range(p, at(p.row, self.t.cur.col + 2 * chiuso as usize), &s.replace('\u{1}', ""));
        self.t.go(at(p.row + dr, if dr == 0 { p.col } else { 0 } + dc), false);
        // Scelto «Collegamento a una nota», subito le note.
        self.slash = pre.ends_with("[[").then_some(at(p.row, p.col + dc.saturating_sub(2)));
    }

    /// Dove stanno gli strumenti accanto alla scelta: il testo scelto a video.
    pub fn accanto(&self) -> Option<[i32; 4]> {
        self.scelta.filter(|_| self.find.is_none() && self.slash.is_none() && self.pick.is_none() && self.pw.is_none())
    }

    /// Le righe scelte: riga, da, a.
    fn tratti(&self) -> Vec<(usize, usize, usize)> {
        let Some((a, b)) = self.t.sel() else { return Vec::new() };
        (a.row..=b.row)
            .map(|r| (r, if r == a.row { a.col } else { 0 }, if r == b.row { b.col } else { self.t.lines[r].chars().count() }))
            .filter(|t| t.1 < t.2)
            .collect()
    }

    /// La scelta è già fra due segni `s` («**», «*», «==»)?
    pub(crate) fn segnato(&self, s: &str) -> bool {
        let c = s.chars().next().unwrap_or(' ');
        let t = self.tratti();
        !t.is_empty() && t.iter().all(|&(r, a, b)| {
            let l: Vec<char> = self.t.lines[r].chars().collect();
            let n = l[..a].iter().rev().take_while(|&&x| x == c).count().min(l[b..].iter().take_while(|&&x| x == c).count());
            // Con gli asterischi uno è corsivo, due grassetto, tre tutti e due.
            if s == "*" { n % 2 == 1 } else { n >= s.len() }
        })
    }

    /// Mette la scelta fra `pre` e `post`, o li toglie se ci sono già; resta scelto lo stesso testo.
    fn segna(&mut self, pre: &str, post: &str) -> bool {
        let (via, t) = (self.segnato(pre), self.tratti());
        let (Some(&(r0, a0, _)), Some(&(r1, _, b1))) = (t.first(), t.last()) else { return false };
        let n = pre.chars().count();
        let mut righe: Vec<Vec<char>> = self.t.lines[r0..=r1].iter().map(|l| l.chars().collect()).collect();
        for &(r, a, b) in &t {
            let l = &mut righe[r - r0];
            if via {
                l.drain(b..b + n);
                l.drain(a - n..a);
            } else {
                l.splice(b..b, post.chars());
                l.splice(a..a, pre.chars());
            }
        }
        let s = righe.iter().map(|l| l.iter().collect::<String>()).collect::<Vec<_>>().join("\n");
        let fine = self.t.lines[r1].chars().count();
        self.t.replace_range(at(r0, 0), at(r1, fine), &s);
        let sposta = |c: usize| if via { c - n } else { c + n };
        self.t.go(at(r0, sposta(a0)), false);
        self.t.go(at(r1, sposta(b1)), true);
        true
    }

    // ---- tasti

    /// Un messaggio della scrivania: `None` se non lo usa, altrimenti se le note sono cambiate.
    pub fn key(&mut self, k: u32) -> Option<bool> {
        let n = self.changed.len();
        let before = self.notes.get(self.cur.unwrap_or(usize::MAX)).map(|x| x.1.len());
        let used = self.press(k);
        self.sync();
        let after = self.notes.get(self.cur.unwrap_or(usize::MAX)).map(|x| x.1.len());
        used.then_some(self.changed.len() != n || before != after || self.t.ver != self.seen)
    }

    fn press(&mut self, k: u32) -> bool {
        self.posti = self.posti();
        if self.posti.key(k, &self.t.m) {
            return true;
        }
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 {
                let d = k as u8 as i8 as i32;
                let pane = (self.narrow() && !self.page_note) as usize ^ 1;
                self.scroll[pane] = (self.scroll[pane] - d * 40).max(0);
                return true;
            }
            if k & SYS_CERCA != 0 {
                // La casella del titolo prende i tasti (bit 0) o li lascia.
                self.cerca = true;
                if k & 1 != 0 {
                    self.searching = true;
                    if !matches!(self.filter, Filter::Search(_)) {
                        self.filter = Filter::Search(String::new());
                    }
                    self.page_note = false;
                } else {
                    self.searching = false;
                    if matches!(&self.filter, Filter::Search(q) if q.is_empty()) {
                        self.filter = Filter::All;
                    }
                }
                return true;
            }
            return self.t.key(k).is_some();
        }
        if k & K_MENU != 0 {
            return self.menu(k as u16);
        }
        if self.pick.is_some() && k & K_CLICK == 0 {
            if k & 0xFFFF == 27 {
                self.pick = None;
                self.models = false;
            }
            return true;
        }
        if k & K_CLICK != 0 {
            return self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32, k & K_SHIFT != 0, k & K_ALT != 0);
        }
        let (ctrl, alt) = (k & K_CTRL != 0, k & K_ALT != 0);
        let b = k & !(K_CTRL | K_SHIFT | K_ALT);
        let ch = char::from_u32(b).unwrap_or('\0').to_ascii_lowercase();
        let in_note = self.cur.is_some() && !self.is_board() && self.pw.is_none() && !(self.narrow() && !self.page_note);
        if ctrl && ch == 'f' && in_note {
            self.ask_find();
            return true;
        }
        if let Some(q) = &mut self.find {
            match b {
                27 => self.find = None,
                13 => self.seek(if k & K_SHIFT != 0 { -1 } else { 1 }),
                8 | K_PAROLA | K_TUTTO => {
                    canc(q, b);
                    self.seek(0);
                }
                _ => match char::from_u32(b).filter(|c| !c.is_control() && !ctrl) {
                    Some(c) => {
                        q.push(c);
                        self.seek(0);
                    }
                    None => return false,
                },
            }
            return true;
        }
        if ctrl && ch == 'k' || ctrl && ch == 'f' {
            self.searching = true;
            self.filter = Filter::Search(String::new());
            self.page_note = false;
            return true;
        }
        if let Some(s) = &mut self.ren {
            match b {
                27 => self.ren = None,
                8 | K_PAROLA | K_TUTTO => canc(s, b),
                13 => {
                    let s = s.clone();
                    self.ren_err = !self.rename(&s);
                    if !self.ren_err {
                        self.ren = None;
                    }
                }
                _ => match char::from_u32(b).filter(|c| !c.is_control() && !ctrl) {
                    Some(c) => s.push(c),
                    None => return false,
                },
            }
            return true;
        }
        if self.searching {
            let Filter::Search(q) = &mut self.filter else { return false };
            match b {
                27 => {
                    self.searching = false;
                    self.filter = Filter::All;
                }
                8 | K_PAROLA | K_TUTTO => canc(q, b),
                13 => {
                    if let Some(&i) = self.list().get(self.sel_list) {
                        self.open(i);
                    }
                }
                K_UP => self.sel_list = self.sel_list.saturating_sub(1),
                K_DOWN => self.sel_list += 1,
                _ => match char::from_u32(b).filter(|c| !c.is_control() && !ctrl) {
                    Some(c) => {
                        q.push(c);
                        self.sel_list = 0;
                    }
                    None => return false,
                },
            }
            return true;
        }
        if ctrl && !alt && ch == 'g' {
            self.show_graph = !self.show_graph;
            self.page_note = true;
            return true;
        }
        if self.show_graph && b == 27 {
            self.show_graph = false;
            return true;
        }
        if ctrl && !alt && (ch == 'n' || ch == 'd') {
            if ch == 'n' { self.new_note() } else { self.today_note() }
            return true;
        }
        // Password: le lettere vanno nel campo, Invio la manda alla scrivania.
        if self.pw.is_some() && !(self.narrow() && !self.page_note) {
            let narrow = self.narrow();
            let Some((mode, s)) = &mut self.pw else { return false };
            match b {
                27 if *mode == 1 => self.pw = None,
                27 if narrow => self.page_note = false,
                27 => s.clear(),
                8 | K_PAROLA | K_TUTTO => canc(s, b),
                13 if !s.is_empty() => {
                    let (m, s) = self.pw.take().unwrap();
                    if let Some(i) = self.cur {
                        self.want_crypt = Some((m, i, s));
                    }
                }
                _ => match char::from_u32(b).filter(|c| !c.is_control() && !ctrl) {
                    Some(c) => s.push(c),
                    None => return false,
                },
            }
            return true;
        }
        // Elenco a vista (telefono): frecce, Conferma apre.
        if self.narrow() && !self.page_note {
            let n = self.list().len();
            match b {
                K_UP => self.sel_list = self.sel_list.saturating_sub(1),
                K_DOWN => self.sel_list = (self.sel_list + 1).min(n.saturating_sub(1)),
                13 => {
                    if let Some(&i) = self.list().get(self.sel_list) {
                        self.open(i);
                    }
                }
                _ => return false,
            }
            return true;
        }
        if let Some(r) = self.board_key(b, ctrl, k & K_SHIFT != 0) {
            return r;
        }
        match b {
            _ if ctrl && ch == '.' => self.focus = !self.focus,
            27 if self.focus => self.focus = false,
            _ if ctrl && ch == '/' => self.raw = !self.raw,
            13 if ctrl => return self.toggle_row(self.t.cur.row),
            _ if ctrl && !alt && ch == 'b' => return self.segna("**", "**"),
            _ if ctrl && !alt && ch == 'i' => return self.segna("*", "*"),
            27 if self.narrow() => self.page_note = false,
            27 if self.t.sel().is_none() => return false,
            13 if alt => return self.t.correggi(),
            13 if self.enter() => {}
            _ if self.cur.is_none() => return false,
            _ => {
                let before = self.t.cur;
                let start = before.col == 0 || self.t.lines[before.row].chars().nth(before.col - 1) == Some(' ');
                let used = self.t.key(k).is_some();
                let c = self.t.cur;
                let l = |k: usize| self.t.lines[c.row].chars().nth(k);
                if b == '/' as u32 && !ctrl && start && self.slash.is_none() {
                    self.slash = Some(before);
                } else if b == '[' as u32 && c.col > 1 && l(c.col - 2) == Some('[') {
                    self.slash = Some(at(c.row, c.col - 2));
                } else if let Some(p) = self.slash {
                    // Si chiude se il cursore esce dalla parola o nessuna voce risponde.
                    let ok = c.row == p.row && match l(p.col) {
                        Some('/') => c.col > p.col,
                        Some('[') => c.col > p.col + 1 && (p.col + 2..c.col).all(|k| l(k) != Some(']')),
                        _ => false,
                    };
                    self.slash = self.slash.filter(|_| ok && !self.slash_items().is_empty());
                }
                return used;
            }
        }
        true
    }

    /// Voci del ☰ e verbi (id di `declare`).
    pub fn menu(&mut self, id: u16) -> bool {
        match id {
            1 => self.new_note(),
            2 => self.today_note(),
            3 => return self.press(K_CTRL | 'k' as u32),
            4 => self.raw = !self.raw,
            5 => return self.toggle_row(self.t.cur.row),
            6 => self.page_note = false,
            7 => self.focus = !self.focus,
            8 => self.new_board(),
            13 => self.ask_name(),
            14 => self.want_trash = self.cur,
            15 => self.pin(),
            16 => self.ask_find(),
            17 => self.by_name = !self.by_name,
            28 => {
                self.pick = Some(self.model_names());
                self.models = true;
            }
            9 => return self.press(K_CTRL | 'g' as u32),
            23 => self.want_import = true,
            27 if self.cur.is_some() && !self.is_board() && self.pw.is_none() => self.want_files = true,
            24 if self.can_lock() => self.pw = Some((1, String::new())),
            25 | 26 if self.cur.is_some_and(|i| self.unlocked.contains(&i)) => self.want_crypt = Some((id as u8 - 23, self.cur.unwrap(), String::new())),
            20..=22 if self.cur.is_some_and(|i| !locked(&self.notes[i].1)) && !self.is_board() => self.export = Some(id as u8 - 20),
            29 => self.colora = self.scheda(),
            30 => return self.segna("**", "**"),
            31 => return self.segna("*", "*"),
            32 => return self.segna("==", "=="),
            33 => return self.segna("[[", "]]"),
            SUGG..=999 => self.slash_put((id - SUGG) as usize),
            10..=12 => return self.t.key(K_CTRL | ['z', 'y', 'a'][id as usize - 10] as u32).is_some(),
            _ => return false,
        }
        true
    }

    /// Si può cifrare: nota di testo aperta, non già cifrata.
    pub fn can_lock(&self) -> bool {
        self.cur.is_some_and(|i| !locked(&self.notes[i].1) && !self.unlocked.contains(&i)) && !self.is_board() && self.pw.is_none()
    }

    /// La carta `i` passa nella colonna dove `field` vale `val`: cambia la testata della nota.
    pub fn move_card(&mut self, i: usize, field: &str, val: &str) {
        let new = haiku_md::props::set(&self.notes[i].1, field, val);
        if self.cur == Some(i) {
            let c = self.t.cur;
            self.t.replace_range(at(0, 0), self.t_end(), &new);
            self.t.go(c, false);
            self.sync();
            return;
        }
        self.notes[i].1 = new;
        if !self.changed.contains(&i) {
            self.changed.push(i);
        }
        let p = self.notes[i].0.clone();
        self.vault.add(&p, &self.notes[i].1);
    }

    /// Prima i collegamenti e i task, poi le righe sotto.
    fn sotto(&self, x: i32, y: i32) -> Option<&([i32; 4], Hit)> {
        let inside = |r: &[i32; 4]| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3];
        let v = || self.hits.iter().rev().filter(|(r, h)| inside(r) && !matches!(h, Hit::Column(..)));
        v().find(|(_, h)| !matches!(h, Hit::Row(..))).or_else(|| v().next())
    }

    /// Cosa fa un clic lì, per la forma del puntatore: scrive (1), segue un collegamento (2), altro (0).
    pub fn puntatore(&self, x: i32, y: i32) -> u8 {
        self.sotto(x, y).map_or(0, |(_, h)| match h {
            Hit::Row(..) => 1,
            Hit::Link(_) | Hit::Attach(_) => 2,
            _ => 0,
        })
    }

    fn click(&mut self, x: i32, y: i32, extend: bool, release: bool) -> bool {
        if let Some(r) = self.board_click(x, y, extend, release) {
            return r;
        }
        let inside = |r: &[i32; 4]| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3];
        // Carta presa: si sposta col puntatore; lasciata su una colonna cambia campo, ferma si apre.
        if let Some(g) = &mut self.grab {
            if release || !extend {
                let g = *g;
                self.grab = None;
                if !g.moved {
                    self.open(g.note);
                } else if let Some((_, Hit::Column(f, v))) = self.hits.iter().rev().find(|(r, h)| inside(r) && matches!(h, Hit::Column(..))).cloned() {
                    self.move_card(g.note, &f, &v);
                }
                if release {
                    return true;
                }
            } else {
                g.at = (x, y);
                g.moved |= (x - g.from.0).abs() + (y - g.from.1).abs() > 6;
                return true;
            }
        }
        if release {
            return false;
        }
        let Some((rc, h)) = self.sotto(x, y).cloned() else { return false };
        self.searching = false;
        self.posti.scelto();
        if matches!(h, Hit::BNode(_) | Hit::BHandle(_) | Hit::BColore(_) | Hit::BBack | Hit::BTool(_) | Hit::BPick(_)) {
            return self.board_hit(&h, x, y);
        }
        if let Hit::Pick(n) = h {
            self.pick = None;
            if core::mem::take(&mut self.models) {
                self.from_model(&n);
            } else {
                self.attach(&n);
            }
            return true;
        }
        if let Hit::Attach(n) = h {
            self.want_open = Some(n);
            return true;
        }
        if let Hit::Card(i) = h {
            self.grab = Some(Grab { note: i, at: (x, y), moved: false, from: (x, y) });
            return true;
        }
        self.slash = None;
        if h == Hit::Find {
            return true;
        }
        self.find = None;
        if h != Hit::Rename {
            self.ren = None;
        }
        match h {
            Hit::Rename => self.ask_name(),
            Hit::Filter(f) => {
                self.searching = matches!(f, Filter::Search(_));
                self.filter = f;
                self.scroll[0] = 0;
                self.sel_list = 0;
                self.page_note = false;
            }
            Hit::New => self.new_note(),
            Hit::Today => self.today_note(),
            Hit::Graph => {
                self.show_graph = !self.show_graph;
                self.page_note = true;
            }
            Hit::GNode(j) => self.open(j),
            Hit::Note(i) => self.open(i),
            Hit::Back => self.page_note = false,
            Hit::Task(row) => return self.toggle_row(row),
            Hit::Link(t) => self.follow(&t),
            Hit::Row(row, dx, size) => {
                let l = &self.t.lines[row];
                let dx = if dx < 0 { -1 } else { x - rc[0] - 40 + dx };
                let col = if dx < 0 {
                    l.chars().count()
                } else {
                    // Colonna più vicina al clic, con le larghezze vere.
                    let mut acc = 0;
                    let mut c = 0;
                    for ch in l.chars() {
                        let w = self.tw(0, size, false, ch.encode_utf8(&mut [0; 4]));
                        if acc + w / 2 > dx {
                            break;
                        }
                        acc += w;
                        c += 1;
                    }
                    c
                };
                self.t.go(at(row, col), extend);
            }
            _ => {}
        }
        true
    }

    /// Riga in fondo.
    pub fn status(&self) -> String {
        let Some(i) = self.cur else { return format!("{} note", self.notes.len()) };
        if let Some(b) = &self.board {
            return format!("{} schede · {} frecce", b.c.nodes.len(), b.c.edges.len());
        }
        let words: usize = self.notes[i].1.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
        let (open, done) = self.note.tasks().iter().fold((0, 0), |a, t| if t.1 { (a.0, a.1 + 1) } else { (a.0 + 1, a.1) });
        let mut s = format!("{} parole · {} min", words, words.div_ceil(230));
        if open + done > 0 {
            s.push_str(&format!(" · task {} di {}", done, open + done));
        }
        let back = self.backlinks().len();
        if back > 0 {
            s.push_str(&format!(" · collegata da {back}"));
        }
        s
    }
}
