//! Testo come Kate (KDE): righe, selezione, annulla e ripeti, cerca e sostituisci, vai alla riga,
//! numeri di riga, a capo automatico, commenti e colori del codice. Niente disegno diretto:
//! `paint` scrive i comandi che disegna la scrivania e `declare` il ☰, i verbi dell'intestazione e
//! la riga in fondo (`docs/app-sandbox.md`). Lo usano l'app isolata `apps/testo` e la scrivania
//! (`desk/src/apps/editor.rs`), con gli stessi codici dei tasti. `no_std` + alloc.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

mod codice;
pub mod col;
use col::{col_at, larga, vcol};
pub mod diff;
pub mod draw;
pub mod forma;
mod larghi;
pub mod posti;
pub use posti::Posti;
pub mod parole;
pub mod rivedi;
mod syntax;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
pub use syntax::{spans, Aperto, Lang, Tint};

/// Tasti, come `haiku_mk::sandbox::KEY_*`; modificatori sui tasti.
pub const K_UP: u32 = 0x11_0000;
pub const K_DOWN: u32 = K_UP + 1;
pub const K_LEFT: u32 = K_UP + 2;
pub const K_RIGHT: u32 = K_UP + 3;
pub const K_PGUP: u32 = K_UP + 4;
pub const K_PGDN: u32 = K_UP + 5;
pub const K_HOME: u32 = K_UP + 6;
pub const K_END: u32 = K_UP + 7;
pub const K_DEL: u32 = K_UP + 8;
pub const K_F1: u32 = K_UP + 16;
pub const K_CTRL: u32 = 1 << 24;
pub const K_ALT: u32 = 1 << 25;
pub const K_SHIFT: u32 = 1 << 26;
/// Clic nell'area: `K_CLICK | x << 12 | y` in punti; con `K_SHIFT` estende la selezione (anche
/// il trascinamento arriva così).
pub const K_CLICK: u32 = 0x2000_0000;
/// Voce del ☰ o verbo dell'intestazione: `K_MENU | id`.
pub const K_MENU: u32 = 0x4000_0000;
/// Misure dalla scrivania (solo a chi le chiede, record 6 della dichiarazione):
/// `K_SYS | w << 12 | h` area in punti; `K_SYS | SYS_FONT | adv64 << 12 | lh << 6 | fs` carattere
/// a spaziatura fissa (`| SYS_CELLS` nel terminale: il cursore è una cella);
/// `K_SYS | SYS_WHEEL | x << 12 | d` rotella sulla colonna `x` (`d` con segno, 8 bit, su = positivo);
/// `K_SYS | SYS_RIGA | su << 12 | dx` la riga degli strumenti (record 9) è salita nell'intestazione
/// (`su` 1) o è al suo posto, con le voci `dx` punti più a destra: i menu che ne scendono le seguono,
/// e lassù le voci si fanno alte come i verbi accanto (la riga resta alta uguale);
/// `K_SYS | SYS_CERCA | su` la casella di Cerca del titolo (record 10) prende i tasti (`su` 1) o
/// li lascia al testo: dal primo messaggio la ricerca la disegna il sistema, non la barra in fondo;
/// `K_SYS | SYS_DORME | si` si scrive nell'altra metà del foglio diviso (`si` 1), o di nuovo qui: senza cursore;
/// `K_SYS | SYS_CODICE | SIGILLATO` il documento è stato sigillato: i cambiamenti si contano da qui; con `FERMO | r`
/// il programma si è fermato alla riga `r` (da 1; 0 = non è più fermo), con `ERRORE | r` lì c'è un errore;
/// `K_SYS | SYS_LATI | l << 12 | r` la persona ha tirato il bordo di barra laterale o ispettore (0 = la
/// misura di partenza): solo a chi li dichiara (record 14), la legge `Posti`.
/// `K_SYS | SYS_TESTO | n` nel testo a più righe tenuto dal sistema (`draw::riquadro`) si scrive dopo la
/// lettera `n`; con `SYS_VIA` se ne vanno le `n` lettere prima di lì. Li legge `scrivi`.
pub const K_SYS: u32 = 0x8000_0000;
pub const SYS_FONT: u32 = 1 << 24;
pub const SYS_WHEEL: u32 = 1 << 25;
pub const SYS_CELLS: u32 = 1 << 26;
pub const SYS_DITO: u32 = 1 << 30;
pub const SYS_RIGA: u32 = 1 << 27;
pub const SYS_CERCA: u32 = 1 << 28;
pub const SYS_DORME: u32 = SYS_CERCA | 2;
pub const SYS_TESTO: u32 = 1 << 29 | SYS_CELLS;
pub const SYS_CODICE: u32 = 1 << 29 | SYS_RIGA;
pub const SIGILLATO: u32 = 1 << 20;
pub const FERMO: u32 = 2 << 20;
pub const ERRORE: u32 = 3 << 20;
pub const SYS_VIA: u32 = SYS_FONT;
pub const SYS_LATI: u32 = SYS_FONT | SYS_WHEEL;

/// Backspace di una parola (Ctrl o Alt+Backspace) e di tutto (Ctrl+Maiusc+Backspace, la × di Cerca):
/// li manda il sistema già tradotti, così ogni app cancella allo stesso modo.
pub const K_PAROLA: u32 = 23;
pub const K_TUTTO: u32 = 21;

/// Cancella in un campo di una riga secondo il tasto `b`: `K_TUTTO`, `K_PAROLA` o una lettera (8).
pub fn canc(s: &mut String, b: u32) {
    let w = |c: char| c.is_alphanumeric() || c == '_';
    match b {
        K_TUTTO => s.clear(),
        K_PAROLA => s.truncate(s.trim_end_matches(|c| !w(c)).trim_end_matches(w).len()),
        _ => _ = s.pop(),
    }
}

/// I filtri in testa a una ricerca («da:Giulia non:letti pranzo») e le parole che restano. Un filtro è una
/// parola coi due punti in mezzo, chiusa da uno spazio; al suo interno lo spazio è U+00A0. Il sistema li
/// mostra come gettoni, l'app li legge da qui.
pub fn filtri(q: &str) -> (Vec<&str>, &str) {
    let (mut v, mut r) = (Vec::new(), q);
    while let Some((w, dopo)) = r.split_once(' ') {
        if !w.split_once(':').is_some_and(|(k, v)| !k.is_empty() && !v.is_empty() && k.chars().all(char::is_alphabetic)) {
            break;
        }
        v.push(w);
        r = dopo;
    }
    (v, r)
}

/// Le persone già messe in un «A:» («Giulia Rossi <giulia@esempio.it>, »), ognuna chiusa da una virgola, e quel che si
/// sta scrivendo. Il sistema le mostra come gettoni (`draw::T_PERSONE`).
pub fn persone(q: &str) -> (Vec<&str>, &str) {
    let mut v: Vec<&str> = q.split(", ").collect();
    let r = v.pop().unwrap_or("");
    (v, r)
}

/// Un filtro letto: «da:Giulia Rossi» è («da», «giulia rossi»).
pub fn filtro(w: &str) -> (&str, String) {
    let (k, v) = w.split_once(':').unwrap_or(("", w));
    (k, v.replace('\u{a0}', " ").to_lowercase())
}

/// Un tasto in un testo a più righe (`draw::riquadro`): `p` è il punto dove si scrive, in byte (parte da
/// `usize::MAX`, il fondo). Vero se il tasto era suo.
pub fn scrivi(s: &mut String, p: &mut usize, k: u32) -> bool {
    *p = (*p).min(s.len());
    let indietro = |s: &str, p: usize, n: usize| s[..p].char_indices().rev().nth(n - 1).map_or(0, |c| c.0);
    let da = match k {
        k if k & (K_SYS | SYS_TESTO) == K_SYS | SYS_TESTO => {
            let n = (k & 0xFF_FFFF) as usize;
            if k & SYS_VIA == 0 {
                *p = s.char_indices().nth(n).map_or(s.len(), |c| c.0);
                return true;
            }
            indietro(s, *p, n.max(1))
        }
        K_TUTTO => {
            s.clear();
            0
        }
        K_PAROLA => {
            let mut t = String::from(&s[..*p]);
            canc(&mut t, k);
            t.len()
        }
        8 => indietro(s, *p, 1),
        _ => {
            let Some(c) = char::from_u32(if k == 13 { 10 } else { k }).filter(|&c| c == '\n' || !c.is_control()) else { return false };
            s.insert(*p, c);
            *p += c.len_utf8();
            return true;
        }
    };
    s.replace_range(da..(*p).min(s.len()), "");
    *p = da;
    true
}

/// Riga e colonna, in caratteri.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
pub struct Pos {
    pub row: usize,
    pub col: usize,
}

pub const fn at(row: usize, col: usize) -> Pos {
    Pos { row, col }
}

/// Misure dalla scrivania: area in punti, avanzamento del carattere in 1/64 di punto, altezza di
/// riga e corpo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Metrics {
    pub w: i32,
    pub h: i32,
    pub adv64: i32,
    pub lh: i32,
    pub fs: i32,
    pub cells: bool,
    /// Si tocca col dito: righe da almeno 44 punti.
    pub dito: bool,
}

impl Metrics {
    /// Prende le misure della scrivania: il carattere (`SYS_FONT`) o l'area.
    pub fn misura(&mut self, k: u32) {
        let f = |s: u32, n: u32| (k >> s & n) as i32;
        if k & SYS_FONT != 0 {
            (self.adv64, self.lh, self.fs, self.cells, self.dito) = (f(12, 0xFFF), f(6, 63), f(0, 63), k & SYS_CELLS != 0, k & SYS_DITO != 0);
        } else {
            (self.w, self.h) = (f(12, 0xFFF), f(0, 0xFFF));
        }
    }

    /// Riga d'elenco e di barra laterale, come `desk/src/stile.rs`.
    pub fn riga(&self) -> i32 {
        if self.dito { 46 } else { self.lh + 12 }
    }

    /// Riga con anteprima (`draw::anteprima`): con l'oggetto o senza.
    pub fn anteprima(&self, oggetto: bool) -> i32 {
        self.fs * 4 / 3 * (1 + oggetto as i32) + self.fs * 85 / 100 * 4 / 3 + if self.dito { 22 } else { 16 }
    }

    /// Elenco e contenuto affiancati in `w` punti: quanto è largo l'elenco, 0 se ci sta una cosa sola
    /// (allora si entra con un clic e si torna con Indietro, `draw::pagina`).
    pub fn elenco(w: i32) -> i32 {
        if w < 560 { 0 } else { (w * 38 / 100).clamp(230, 340) }
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Metrics { w: 680, h: 440, adv64: 8 * 64, lh: 20, fs: 13, cells: false, dito: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bar {
    None,
    Find,
    Replace,
    Line,
}

/// Dati che seguono il testo, come gli stili di Documenti; il Testo semplice usa `()`.
/// Ogni cambio del testo passa da qui, così annulla, ripeti e appunti li portano con sé.
pub trait Side {
    /// Dati di un pezzo di testo.
    type Cut: Clone + Default;
    /// Dati del testo fra `a` e `b`.
    fn cut(&self, a: Pos, b: Pos) -> Self::Cut;
    /// Dati per `s` scritto al posto di `[a, b)`.
    fn fresh(&self, a: Pos, b: Pos, s: &str) -> Self::Cut;
    /// Dati per incollare in `a` un pezzo copiato con `c`.
    fn paste(&self, _a: Pos, c: &Self::Cut) -> Self::Cut {
        c.clone()
    }
    /// `[a, b)` diventa `s` coi dati `c` (prima che cambino le righe).
    fn put(&mut self, a: Pos, b: Pos, s: &str, c: &Self::Cut);
    /// `d`, scritto subito dopo, si unisce a `c` (lettere di fila).
    fn join(c: &mut Self::Cut, d: Self::Cut);
    /// Livello del titolo nella riga `r`, 0 se non lo è.
    fn titolo(&self, _r: usize) -> u8 {
        0
    }
}

impl Side for () {
    type Cut = ();
    fn cut(&self, _: Pos, _: Pos) {}
    fn fresh(&self, _: Pos, _: Pos, _: &str) {}
    fn put(&mut self, _: Pos, _: Pos, _: &str, _: &()) {}
    fn join(_: &mut (), _: ()) {}
}

/// Una modifica: in `at` il testo `old` è diventato `new`; cursore e ancora di prima; `chain` la
/// annulla insieme a quella prima (Sostituisci tutti).
struct Edit<C> {
    at: Pos,
    old: String,
    new: String,
    cur: Pos,
    anchor: Option<Pos>,
    typing: bool,
    chain: bool,
    old_side: C,
    new_side: C,
}

pub struct Testo<S: Side = ()> {
    pub lines: Vec<String>,
    /// Dati che seguono il testo (stili).
    pub side: S,
    pub cur: Pos,
    /// Altro capo della selezione.
    pub anchor: Option<Pos>,
    /// Colonna voluta andando su e giù.
    want: Option<usize>,
    undo: Vec<Edit<S::Cut>>,
    redo: Vec<Edit<S::Cut>>,
    /// Prima riga visibile (riga, pezzo a capo); prima colonna senza a capo automatico.
    top: (usize, usize),
    left: usize,
    pub m: Metrics,
    /// Le misure della scrivania e di quanti punti il foglio è ingrandito.
    m0: Metrics,
    zoom: i8,
    pub lang: Lang,
    pub numbers: bool,
    pub wrap: bool,
    pub bar: Bar,
    /// Campi della barra: cerca, sostituisci con, riga; quale ha i tasti (`None` = il testo).
    pub fields: [String; 3],
    pub focus: Option<usize>,
    /// Si scrive altrove (`SYS_DORME`): il cursore non si vede.
    pub dorme: bool,
    /// Il campo appena aperto è tutto scelto: il primo tasto lo sostituisce (come Kate).
    pick: bool,
    pub case: bool,
    /// Si cercano solo parole intere.
    pub intere: bool,
    /// Il campo di ricerca è la casella del titolo (`SYS_CERCA`): la barra non lo disegna.
    pub cerca: bool,
    pub clip: String,
    /// Gli appunti stanno fuori dal cuore (app isolata): «Incolla» si può sempre premere.
    pub appunti_fuori: bool,
    clip_side: S::Cut,
    /// Che cosa è aperto all'inizio di ogni riga, per i colori, in una versione del testo.
    aperti: (u32, Vec<Aperto>),
    /// Il clic è cominciato sulla barra di scorrimento.
    sul_scorri: bool,
    /// Com'è scritto il file (codifica, fine riga): si salva uguale.
    pub forma: forma::Forma,
    /// Il file non si è potuto aprire: si legge il perché, non si scrive e non si salva.
    pub muto: bool,
    /// Cresce a ogni modifica del testo; parole contate per una versione.
    pub ver: u32,
    words: (u32, usize),
    /// Pulsanti e campi della barra disegnati: x, y, w, h, azione.
    btns: Vec<([i32; 4], u8)>,
    /// Dove sta la barra: dalla riga di punti alla riga di punti.
    barra: (i32, i32),
    /// La barra laterale (`draw::paint_lato`): indice e trovati. Chi scrive in una scheda non ce l'ha.
    pub posti: Posti,
    /// Le sue righe: dove portano e quanti caratteri scelgono.
    voci: Vec<([i32; 4], (Pos, usize))>,
    /// L'indice di una versione del testo: riga, genere (`syntax::voce`), nome.
    indice: (u32, Vec<(usize, u8, String)>),
    /// Il clic è cominciato sulla barra laterale: trascinando non si sceglie testo.
    sul_lato: bool,
    /// Le parole che possono finire quella che si sta scrivendo (`finisci`), se l'app le vuole.
    sugg: Vec<String>,
    pub suggerisce: bool,
    /// Gli sbagli si segnano sulla riga (`rivedi`), se l'app lo vuole; l'ultimo tasto era una lettera (la parola che
    /// si sta scrivendo non è ancora sbagliata); la parentesi che non torna in una versione del testo.
    pub rivede: bool,
    batte: bool,
    parentesi: (u32, Option<(usize, rivedi::Nota)>),
    /// Lo sbaglio sotto il cursore nell'ultimo disegno: dove, che cos'è, come si scrive.
    pub sbaglio: Option<([i32; 4], rivedi::Nota)>,
    /// Dove sta il cursore nell'ultimo disegno.
    punto: [i32; 2],
    /// Le parti piegate (`codice`): la prima riga, che resta, e quante ne nasconde.
    pub pieghe: Vec<(usize, usize)>,
    capsule: Vec<([i32; 4], usize)>,
    /// Un programma che si esegue (`programma`): le righe dove si ferma, quella dov'è fermo adesso (o dove ha
    /// sbagliato) e quante volte la persona lo ha fatto partire.
    pub js: bool,
    pub soste: Vec<usize>,
    pub fermo: Option<(usize, bool)>,
    pub esegui: u8,
    /// Com'era il testo aperto o sigillato, e i pezzi cambiati in una versione del testo.
    base: Option<String>,
    cambi: (u32, Vec<diff::Pezzo>),
}

/// Le pagine della barra laterale di chi scrive.
pub const PAGINE: &[(u8, &str)] = &[(draw::S_ELENCO, "Indice"), (draw::S_CERCA, "Trovati")];

fn byte(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(b, _)| b)
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// Inizi dei pezzi di una riga a capo dopo `cols` caratteri, all'ultimo spazio se c'è.
pub fn wrap_at(s: &str, cols: usize) -> Vec<usize> {
    let mut v = alloc::vec![0];
    let (mut start, mut space, mut x) = (0, None, 0);
    for (i, c) in s.chars().enumerate() {
        if x + larga(c, x) > cols && i > start {
            start = match space {
                Some(sp) if sp > start => sp,
                _ => i,
            };
            v.push(start);
            x = s.chars().take(i).skip(start).fold(0, |v, c| v + larga(c, v));
            space = None;
        }
        x += larga(c, x);
        if c == ' ' || c == '\t' {
            space = Some(i + 1);
        }
    }
    v
}

impl Testo {
    pub fn new(text: &str, name: &str) -> Testo {
        Testo { posti: Posti::lato(560).con(PAGINE), ..Testo::with_side(text, name, ()) }
    }

    /// Dai byte di un file, nella sua forma; se non si può aprire, il perché al suo posto.
    pub fn apri(bytes: Vec<u8>, name: &str) -> Testo {
        match forma::leggi(bytes) {
            Ok((text, forma)) => Testo { forma, ..Testo::new(&text, name) },
            Err(perche) => Testo::chiuso(perche),
        }
    }

    /// Un foglio che dice solo perché il file non si apre.
    pub fn chiuso(perche: &str) -> Testo {
        Testo { muto: true, ..Testo::new(perche, "") }
    }

    /// I byte da salvare, nella forma del file.
    pub fn bytes(&mut self) -> Vec<u8> {
        let t = self.text();
        forma::scrivi(t, &mut self.forma)
    }
}

impl<S: Side> Testo<S> {
    /// Testo coi suoi dati, che devono avere le stesse righe.
    pub fn with_side(text: &str, name: &str, side: S) -> Testo<S> {
        let lines = text.split('\n').map(|l| String::from(l.strip_suffix('\r').unwrap_or(l))).collect();
        let lang = Lang::of(name);
        Testo {
            lines,
            side,
            clip_side: S::Cut::default(),
            cur: Pos::default(),
            anchor: None,
            want: None,
            undo: Vec::new(),
            redo: Vec::new(),
            top: (0, 0),
            left: 0,
            m: Metrics::default(),
            m0: Metrics::default(),
            zoom: 0,
            lang,
            numbers: true,
            wrap: !lang.code(),
            bar: Bar::None,
            fields: Default::default(),
            focus: None,
            dorme: false,
            pick: false,
            case: false,
            intere: false,
            cerca: false,
            clip: String::new(),
            appunti_fuori: false,
            aperti: (u32::MAX, Vec::new()),
            sul_scorri: false,
            forma: Default::default(),
            muto: false,
            ver: 0,
            words: (u32::MAX, 0),
            btns: Vec::new(),
            barra: (0, 0),
            posti: Posti::nessuno(),
            voci: Vec::new(),
            indice: (u32::MAX, Vec::new()),
            sul_lato: false,
            sugg: Vec::new(),
            suggerisce: false,
            rivede: false,
            batte: false,
            parentesi: (u32::MAX, None),
            sbaglio: None,
            punto: [0; 2],
            pieghe: Vec::new(),
            capsule: Vec::new(),
            js: name.rsplit_once('.').is_some_and(|e| ["js", "mjs"].iter().any(|x| e.1.eq_ignore_ascii_case(x))),
            soste: Vec::new(),
            fermo: None,
            esegui: 0,
            base: None,
            cambi: (u32::MAX, Vec::new()),
        }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn len(&self, r: usize) -> usize {
        chars(&self.lines[r])
    }

    fn end(&self) -> Pos {
        let r = self.lines.len() - 1;
        at(r, self.len(r))
    }

    /// Selezione in ordine, se non è vuota.
    pub fn sel(&self) -> Option<(Pos, Pos)> {
        let a = self.anchor?;
        (a != self.cur).then(|| if a < self.cur { (a, self.cur) } else { (self.cur, a) })
    }

    /// Testo fra due posizioni.
    pub fn get(&self, a: Pos, b: Pos) -> String {
        let (la, lb) = (&self.lines[a.row], &self.lines[b.row]);
        if a.row == b.row {
            return la[byte(la, a.col)..byte(la, b.col)].into();
        }
        let mut s = String::from(&la[byte(la, a.col)..]);
        for l in &self.lines[a.row + 1..b.row] {
            s.push('\n');
            s.push_str(l);
        }
        s.push('\n');
        s.push_str(&lb[..byte(lb, b.col)]);
        s
    }

    /// Dove finisce il testo `s` messo in `a`.
    fn after(a: Pos, s: &str) -> Pos {
        match s.rfind('\n') {
            None => at(a.row, a.col + chars(s)),
            Some(i) => at(a.row + s.matches('\n').count(), chars(&s[i + 1..])),
        }
    }

    /// Il testo fra `a` e `b` diventa `s` coi dati `c`, senza storia; restituisce quello tolto.
    fn splice(&mut self, a: Pos, b: Pos, s: &str, c: &S::Cut) -> String {
        self.side.put(a, b, s, c);
        let old = self.get(a, b);
        let tail = String::from(&self.lines[b.row][byte(&self.lines[b.row], b.col)..]);
        let ba = byte(&self.lines[a.row], a.col);
        self.lines[a.row].truncate(ba);
        self.lines.drain(a.row + 1..=b.row);
        let mut parts = s.split('\n');
        self.lines[a.row].push_str(parts.next().unwrap_or(""));
        let new: Vec<String> = parts.map(String::from).collect();
        let r = a.row + new.len();
        self.sposta_pieghe(a, b, new.len() + 1);
        self.sposta_soste(a, b, new.len() + 1);
        self.lines.splice(a.row + 1..a.row + 1, new);
        self.lines[r].push_str(&tail);
        self.ver = self.ver.wrapping_add(1);
        old
    }

    /// Modifica con storia: il testo fra `a` e `b` diventa `s`, il cursore va dopo. Le lettere
    /// scritte di fila sono un passo solo, fino a uno spazio o a capo.
    fn edit(&mut self, a: Pos, b: Pos, s: &str, typing: bool) {
        self.edit_with(a, b, s, typing, None);
    }

    /// Come `edit`, coi dati del testo nuovo già pronti (incolla, stili).
    fn edit_with(&mut self, a: Pos, b: Pos, s: &str, typing: bool, given: Option<S::Cut>) {
        if self.muto {
            return;
        }
        let (cur, anchor) = (self.cur, self.anchor);
        let old_side = self.side.cut(a, b);
        let new_side = given.unwrap_or_else(|| self.side.fresh(a, b, s));
        let old = self.splice(a, b, s, &new_side);
        self.redo.clear();
        match self.undo.last_mut() {
            Some(e) if typing && e.typing && old.is_empty() && e.old.is_empty() && Self::after(e.at, &e.new) == a && !e.new.ends_with([' ', '\n']) => {
                e.new.push_str(s);
                S::join(&mut e.new_side, new_side);
            }
            _ => {
                // Al massimo 200 passi e `MAX_FILE` byte di storia: via il più vecchio, con quelli legati a lui.
                let peso = |e: &Edit<S::Cut>| e.old.len() + e.new.len();
                let mut tot = old.len() + s.len() + self.undo.iter().map(peso).sum::<usize>();
                while !self.undo.is_empty() && (tot > forma::MAX_FILE || self.undo.iter().filter(|e| !e.chain).count() >= 200) {
                    tot -= peso(&self.undo[0]);
                    self.undo.remove(0);
                    while self.undo.first().is_some_and(|e| e.chain) {
                        tot -= peso(&self.undo[0]);
                        self.undo.remove(0);
                    }
                }
                self.undo.push(Edit { at: a, old, new: s.into(), cur, anchor, typing, chain: false, old_side, new_side });
            }
        }
        (self.cur, self.anchor) = (Self::after(a, s), None);
    }

    fn undo(&mut self) {
        while let Some(e) = self.undo.pop() {
            self.splice(e.at, Self::after(e.at, &e.new), &e.old, &e.old_side);
            (self.cur, self.anchor) = (e.cur, e.anchor);
            let chain = e.chain;
            self.redo.push(e);
            if !chain {
                break;
            }
        }
    }

    fn redo(&mut self) {
        while let Some(e) = self.redo.pop() {
            self.splice(e.at, Self::after(e.at, &e.old), &e.new, &e.new_side);
            (self.cur, self.anchor) = (Self::after(e.at, &e.new), None);
            self.undo.push(e);
            if !self.redo.last().is_some_and(|e| e.chain) {
                break;
            }
        }
    }

    /// Scrive `s` al posto della selezione o nel cursore.
    fn put(&mut self, s: &str, typing: bool) {
        self.put_with(s, typing, None);
    }

    fn put_with(&mut self, s: &str, typing: bool, given: Option<S::Cut>) {
        match self.sel() {
            Some((a, b)) => self.edit_with(a, b, s, false, given),
            None => self.edit_with(self.cur, self.cur, s, typing, given),
        }
    }

    /// Scrive `s` come un tasto (Documenti: elenchi, a capo).
    pub fn type_str(&mut self, s: &str) {
        self.put(s, false);
    }

    /// Quante righe sono uguali in testa e quante in fondo; `None` se lo sono tutte.
    fn diverse(&self, n: &Testo<S>) -> Option<(usize, usize)>
    where
        S::Cut: PartialEq,
    {
        let riga = |t: &Testo<S>, r: usize| t.side.cut(at(r, 0), at(r, t.len(r)));
        let uguale = |i: usize, j: usize| self.lines[i] == n.lines[j] && riga(self, i) == riga(n, j);
        let (l, m) = (self.lines.len(), n.lines.len());
        let su = (0..l.min(m)).take_while(|&i| uguale(i, i)).count();
        (su < l.max(m)).then(|| (su, (1..=l.min(m) - su).take_while(|&i| uguale(l - i, m - i)).count()))
    }

    /// Il documento è cambiato altrove (l'altra metà di un foglio diviso) e adesso è `n`; `base` è com'era l'ultima
    /// volta che erano uguali, se intanto si è scritto anche qui. Il cambiamento entra come una modifica da annullare,
    /// cursore e vista restano dov'erano; se le due mani hanno toccato le stesse righe resta quel che c'è qui.
    pub fn riprendi(&mut self, n: &Testo<S>, base: Option<&Testo<S>>)
    where
        S::Cut: PartialEq,
    {
        let (l, m) = (base.map_or(self.lines.len(), |b| b.lines.len()), n.lines.len());
        let Some((su, giu)) = base.map_or_else(|| self.diverse(n), |b| b.diverse(n)) else { return };
        let qui = match base.and_then(|b| b.diverse(self)) {
            Some((_, d)) if su >= l - d => su + self.lines.len() - l,
            Some((c, _)) if l - giu > c => return,
            _ => su,
        };
        // Righe intere, col loro a capo: quello dopo, o quello prima se arrivano in fondo.
        let (fine, dopo) = (qui + l - giu - su, m - giu);
        let capo = |t: &Testo<S>, r: usize| if giu > 0 { at(r, 0) } else if r == t.lines.len() { t.end() } else { r.checked_sub(1).map_or(at(0, 0), |r| at(r, t.len(r))) };
        if giu == 0 && (qui == 0) != (su == 0) {
            return;
        }
        let (a, b, c, d) = (capo(self, qui), capo(self, fine), capo(n, su), capo(n, dopo));
        let (cur, anchor, top) = (self.cur, self.anchor, self.top);
        self.edit_with(a, b, &n.get(c, d), false, Some(n.side.cut(c, d)));
        let nuove = dopo - su;
        let resta = |p: Pos, t: &Testo<S>| {
            let r = if p.row < qui { p.row } else if p.row >= fine { p.row + nuove - (fine - qui) } else { p.row.min((qui + nuove).saturating_sub(1)) };
            let r = r.min(t.lines.len() - 1);
            at(r, p.col.min(t.len(r)))
        };
        (self.cur, self.anchor) = (resta(cur, self), anchor.map(|p| resta(p, self)));
        self.top = (resta(at(top.0, 0), self).row, top.1);
        self.clamp_top();
    }

    /// Butta la storia: quel che c'è adesso è l'inizio.
    pub fn dimentica(&mut self) {
        (self.undo, self.redo) = (Vec::new(), Vec::new());
        self.ver = self.ver.wrapping_add(1);
        (self.cur, self.anchor) = (self.cur.min(self.end()), None);
        self.cur.col = self.cur.col.min(self.len(self.cur.row));
        self.clamp_top();
    }

    /// L'ultimo passo si annulla insieme a quello prima.
    pub fn chain(&mut self) {
        if let Some(e) = self.undo.last_mut() {
            e.chain = true;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Parole del testo (contate una volta per versione).
    pub fn words(&mut self) -> usize {
        if self.words.0 != self.ver {
            self.words = (self.ver, self.lines.iter().map(|l| l.split(|c: char| c.is_whitespace() || c == '\u{F100}').filter(|p| !p.is_empty()).count()).sum());
        }
        self.words.1
    }

    /// Il testo fra `a` e `b` diventa `s` in un passo da annullare (Documenti).
    pub fn replace_range(&mut self, a: Pos, b: Pos, s: &str) {
        self.edit(a, b, s, false);
    }

    /// Cambia i dati fra `a` e `b` col testo com'è: un passo da annullare; la selezione resta.
    pub fn restyle(&mut self, a: Pos, b: Pos, f: impl FnOnce(&mut S::Cut)) {
        let s = self.get(a, b);
        let mut c = self.side.cut(a, b);
        f(&mut c);
        let (cur, anchor) = (self.cur, self.anchor);
        self.edit_with(a, b, &s, false, Some(c));
        (self.cur, self.anchor) = (cur, anchor);
    }

    /// Cancella la selezione, o un carattere (una parola con Ctrl) prima o dopo il cursore.
    fn erase(&mut self, back: bool, word: bool) {
        if let Some((a, b)) = self.sel() {
            return self.edit(a, b, "", false);
        }
        let c = self.cur;
        let p = match (word, back) {
            (true, _) => self.word(c, !back),
            (false, true) => self.left_of(c),
            (false, false) => self.right_of(c),
        };
        if p != c {
            let (a, b) = if p < c { (p, c) } else { (c, p) };
            self.edit(a, b, "", false);
        }
    }

    fn left_of(&self, p: Pos) -> Pos {
        match (p.col, p.row) {
            (0, 0) => p,
            (0, r) => at(r - 1, self.len(r - 1)),
            (c, r) => at(r, c - 1),
        }
    }

    fn right_of(&self, p: Pos) -> Pos {
        if p.col < self.len(p.row) {
            at(p.row, p.col + 1)
        } else if p.row + 1 < self.lines.len() {
            at(p.row + 1, 0)
        } else {
            p
        }
    }

    /// Fine della parola dopo `p` o inizio di quella prima (Ctrl+frecce).
    fn word(&self, p: Pos, fwd: bool) -> Pos {
        let l: Vec<char> = self.lines[p.row].chars().collect();
        let kind = |c: char| if c.is_alphanumeric() || c == '_' { 2 } else if c.is_whitespace() { 0 } else { 1 };
        let mut i = p.col;
        if fwd {
            if i >= l.len() {
                return self.right_of(p);
            }
            while i < l.len() && kind(l[i]) == 0 {
                i += 1;
            }
            let k = l.get(i).map_or(0, |&c| kind(c));
            while i < l.len() && k != 0 && kind(l[i]) == k {
                i += 1;
            }
        } else {
            if i == 0 {
                return self.left_of(p);
            }
            while i > 0 && kind(l[i - 1]) == 0 {
                i -= 1;
            }
            let k = if i > 0 { kind(l[i - 1]) } else { 0 };
            while i > 0 && k != 0 && kind(l[i - 1]) == k {
                i -= 1;
            }
        }
        at(p.row, i)
    }

    /// Sposta il cursore; con `extend` la selezione parte da dov'era.
    pub fn go(&mut self, p: Pos, extend: bool) {
        let c = self.cur;
        if extend {
            self.anchor.get_or_insert(c);
        } else {
            self.anchor = None;
        }
        self.cur = p;
    }

    // ---- righe a capo e scorrimento

    /// Pezzi a capo della riga `r` (colonne d'inizio).
    fn breaks(&self, r: usize) -> Vec<usize> {
        if self.wrap {
            wrap_at(&self.lines[r], self.cols())
        } else {
            alloc::vec![0]
        }
    }

    /// Pezzo e colonna a schermo, nel pezzo, di una posizione.
    fn vpos(&self, p: Pos) -> (usize, usize) {
        let b = self.breaks(p.row);
        let s = b.iter().rposition(|&c| c <= p.col).unwrap_or(0);
        let l = &self.lines[p.row];
        (s, vcol(l, p.col) - vcol(l, b[s]))
    }

    fn next_v(&self, (r, s): (usize, usize)) -> Option<(usize, usize)> {
        if s + 1 < self.breaks(r).len() {
            Some((r, s + 1))
        } else {
            let g = self.giu(r + 1);
            (g < self.lines.len()).then_some((g, 0))
        }
    }

    fn prev_v(&self, (r, s): (usize, usize)) -> Option<(usize, usize)> {
        if s > 0 {
            Some((r, s - 1))
        } else {
            r.checked_sub(1).map(|p| self.su(p)).map(|p| (p, self.breaks(p).len() - 1))
        }
    }

    /// Colonne del pezzo: inizio e fine (esclusa) del testo che mostra.
    fn piece(&self, (r, s): (usize, usize)) -> (usize, usize) {
        if !self.wrap {
            let l = &self.lines[r];
            let a = col_at(l, self.left);
            return (a, col_at(l, self.left + self.cols()).max(a));
        }
        let b = self.breaks(r);
        (b[s], b.get(s + 1).copied().unwrap_or(self.len(r)))
    }

    /// Posizione alla colonna `x` del pezzo `v` (senza uscire dal pezzo).
    fn at_v(&self, v: (usize, usize), x: usize) -> Pos {
        let (a, e) = self.piece(v);
        let last = !self.next_v(v).is_some_and(|n| n.0 == v.0);
        let l = &self.lines[v.0];
        let da = if self.wrap { vcol(l, a) } else { 0 };
        let e = if last || !self.wrap { self.len(v.0) } else { e - 1 };
        at(v.0, col_at(l, da + x).min(e))
    }

    fn vmove(&mut self, n: usize, up: bool, extend: bool) {
        let (s, x) = self.vpos(self.cur);
        let x = *self.want.get_or_insert(x);
        let mut v = (self.cur.row, s);
        for _ in 0..n {
            match if up { self.prev_v(v) } else { self.next_v(v) } {
                Some(w) => v = w,
                // Oltre la prima o l'ultima riga: all'inizio o alla fine.
                None => return self.go(if up { at(0, 0) } else { self.end() }, extend),
            }
        }
        let p = self.at_v(v, x);
        self.go(p, extend);
    }

    fn gutter(&self) -> i32 {
        if !self.numbers {
            return 0;
        }
        let d = (self.lines.len().ilog10() as i32 + 1).max(2);
        (d + 2 + self.ha_parti() as i32) * self.m.adv64 / 64
    }

    /// Dove comincia il foglio, dopo la barra laterale.
    pub fn sx(&self) -> i32 {
        self.posti.larghi(&self.m)[0]
    }

    fn x0(&self) -> i32 {
        self.sx() + self.gutter() + self.m.adv64 / 64
    }

    /// I titoli (`Side::titolo`), le funzioni e i tipi del testo; del codice prima i tipi.
    pub fn indice(&mut self) -> Vec<(usize, u8, String)> {
        if self.indice.0 != self.ver {
            let v = self.lines.iter().enumerate().filter_map(|(r, l)| match self.side.titolo(r) {
                0 => syntax::voce(self.lang, l).map(|(g, t)| (r, g, t.into())),
                n => Some((r, n, l.clone())),
            });
            let mut v: Vec<_> = v.collect();
            if self.lang.code() {
                v.sort_by_key(|e: &(usize, u8, String)| core::cmp::Reverse(e.1));
            }
            self.indice = (self.ver, v);
        }
        self.indice.1.clone()
    }

    /// Tasti, voci e clic della barra laterale: vero se li ha usati. Un clic su una riga porta lì il cursore.
    pub fn lato_key(&mut self, k: u32) -> bool {
        let clic = k & (K_CLICK | K_MENU | K_SYS) == K_CLICK;
        if clic && k & K_SHIFT != 0 && self.sul_lato {
            return true;
        }
        let (x, y) = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
        let voce = self.voci.iter().find(|(r, _)| clic && x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).map(|v| v.1);
        self.sul_lato = clic && (self.posti.sopra(&self.m).is_some() || x < self.sx());
        if self.posti.key(k, &self.m) {
            return true;
        }
        if let Some((p, n)) = voce {
            self.go(p, false);
            if n > 0 {
                self.go(at(p.row, p.col + n), true);
            }
            self.focus = None;
            self.posti.scelto();
            self.follow();
        }
        self.sul_lato
    }

    /// Barra in fondo al foglio, per chi non ha la casella nel titolo.
    pub fn bar_h(&self) -> i32 {
        let row = self.m.lh + 12;
        match self.bar {
            _ if self.cerca => 0,
            Bar::None => 0,
            Bar::Replace => 2 * row,
            _ => row,
        }
    }

    /// Con la casella nel titolo «Sostituisci con» e «Vai alla riga» stanno lì sotto (Ivan 21/12/2026).
    pub fn riga_h(&self) -> i32 {
        match self.bar {
            Bar::Replace | Bar::Line if self.cerca => self.m.lh + if self.m.cells { 12 } else { 20 },
            _ => 0,
        }
    }

    /// Il punto alto `y` sta sulla barra disegnata.
    pub fn in_barra(&self, y: i32) -> bool {
        (self.barra.0..self.barra.1).contains(&y)
    }

    /// Righe e colonne di testo che si vedono.
    fn rows(&self) -> usize {
        ((self.m.h - 4 - self.bar_h() - self.riga_h()) / self.m.lh.max(1)).max(1) as usize
    }

    fn cols(&self) -> usize {
        ((self.m.w - self.x0() - 8) * 64 / self.m.adv64.max(1)).max(8) as usize
    }

    /// Prima riga visibile valida dopo modifiche e cambi di misura.
    fn clamp_top(&mut self) {
        self.top.0 = self.su(self.top.0.min(self.lines.len() - 1));
        self.top.1 = self.top.1.min(self.breaks(self.top.0).len() - 1);
    }

    /// Lo scorrimento segue il cursore.
    fn follow(&mut self) {
        self.mostra(self.cur.row);
        self.clamp_top();
        let c = (self.cur.row, self.vpos(self.cur).0);
        let mut lim = c;
        for _ in 1..self.rows() {
            match self.prev_v(lim) {
                Some(p) => lim = p,
                None => break,
            }
        }
        self.top = self.top.max(lim).min(c);
        let cols = self.cols();
        if self.wrap {
            self.left = 0;
        } else {
            let x = vcol(&self.lines[self.cur.row], self.cur.col);
            self.left = self.left.min(x).max((x + 1).saturating_sub(cols));
        }
    }

    /// Ctrl + e Ctrl − (0 = come il sistema): il carattere del foglio cambia di un punto.
    fn ingrandisci(&mut self, d: i8) {
        let base = self.m0;
        self.zoom = if d == 0 { 0 } else { (self.zoom + d).clamp((9 - base.fs) as i8, (32 - base.fs).max(0) as i8) };
        self.resize(base);
    }

    /// Le misure della scrivania, col carattere ingrandito di quanto si è chiesto.
    pub fn resize(&mut self, base: Metrics) {
        self.m0 = base;
        let mut m = base;
        if self.zoom != 0 {
            let fs = (base.fs + self.zoom as i32).max(9);
            (m.fs, m.adv64, m.lh) = (fs, base.adv64 * fs / base.fs.max(1), base.lh * fs / base.fs.max(1));
        }
        if m != self.m {
            self.m = m;
            self.segui();
        }
    }

    pub fn wheel(&mut self, d: i32) {
        self.clamp_top();
        for _ in 0..d.unsigned_abs() * 3 {
            match if d > 0 { self.prev_v(self.top) } else { self.next_v(self.top) } {
                Some(v) => self.top = v,
                None => break,
            }
        }
    }

    /// Che cosa è aperto all'inizio della riga `r`.
    pub(crate) fn aperto(&mut self, r: usize) -> Aperto {
        if self.aperti.0 != self.ver {
            let mut a = Aperto::No;
            let apre: &[&str] = match self.lang {
                Lang::Rust | Lang::C | Lang::Css => &["/*"],
                Lang::Web => &["<!--"],
                Lang::Python => &["\"\"\"", "'''"],
                _ => &[],
            };
            let v = self.lines.iter().map(|l| {
                let prima = a;
                // Senza niente di aperto e niente che apra, la riga non cambia niente.
                if a != Aperto::No || apre.iter().any(|s| l.contains(s)) {
                    spans(self.lang, l, &mut a);
                }
                prima
            });
            self.aperti = (self.ver, v.collect());
        }
        self.aperti.1.get(r).copied().unwrap_or_default()
    }

    /// La barra di scorrimento, se il testo non ci sta tutto: (cima, alto) del cursore nella colonna alta `h`.
    pub(crate) fn scorri(&self, h: i32) -> Option<(i32, i32)> {
        let (n, r) = (self.lines.len(), self.rows());
        if n <= r || h < 48 {
            return None;
        }
        let alto = ((h as i64 * r as i64 / n as i64) as i32).clamp(24, h);
        Some((((h - alto) as i64 * self.top.0.min(n - r) as i64 / (n - r) as i64) as i32, alto))
    }

    /// Clic in (x, y) punti dell'area; `extend` estende la selezione (Maiusc, trascinamento).
    pub fn click(&mut self, x: i32, y: i32, extend: bool) {
        let (su, h) = (self.riga_h(), self.m.h - self.bar_h() - self.riga_h());
        if !extend {
            self.sul_scorri = x >= self.m.w - 14 && y >= su && y < su + h && self.scorri(h).is_some();
        }
        if self.sul_scorri {
            if let Some((_, alto)) = self.scorri(h) {
                let n = self.lines.len() - self.rows();
                let r = (y - su - alto / 2).clamp(0, h - alto) as i64 * n as i64 / (h - alto).max(1) as i64;
                self.top = (self.su(r as usize), 0);
            }
            return;
        }
        if !extend && self.in_barra(y) {
            if let Some(&(_, a)) = self.btns.iter().find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]) {
                self.act(a);
                self.follow();
            }
            return;
        }
        self.focus = None;
        self.clamp_top();
        let (mut v, mut oltre) = (self.top, false);
        for _ in 0..(y - 4 - self.riga_h()).max(0) / self.m.lh.max(1) {
            match self.next_v(v) {
                Some(w) => v = w,
                None => {
                    oltre = true;
                    break;
                }
            }
        }
        if !extend && !oltre && self.margine(v.0, x, y) {
            return;
        }
        let x = ((x - self.x0()).max(0) * 64 + self.m.adv64 / 2) / self.m.adv64.max(1);
        let p = self.at_v(v, x as usize + if self.wrap { 0 } else { self.left });
        self.go(p, extend);
        self.want = None;
    }

    // ---- cerca, sostituisci, vai alla riga

    fn open(&mut self, b: Bar) {
        // Si sta già cercando qualcosa: con Sostituisci manca solo la parola nuova.
        let poi = self.cerca && b == Bar::Replace && self.finding() && !self.fields[0].is_empty();
        // Con una parola scelta, Ctrl+F la cerca (come Kate e GNOME); la casella del titolo invece
        // riparte vuota, come nelle altre app (non mostra la scelta: si scriverebbe in coda).
        if self.cerca {
            if !self.finding() {
                self.fields[0].clear();
            }
        } else if let Some((a, e)) = self.sel().filter(|(a, e)| a.row == e.row && b != Bar::Line) {
            self.fields[0] = self.get(a, e);
        }
        if b == Bar::Line {
            self.fields[2].clear();
        }
        self.bar = b;
        if b != Bar::Line && self.posti.aperta(&self.m) {
            self.posti.pagina = 1;
        }
        let f = if b == Bar::Line { 2 } else { poi as usize };
        (self.focus, self.pick) = (Some(f), !self.cerca && !self.fields[f].is_empty());
    }

    /// Si sta cercando: le occorrenze si vedono e la casella del titolo mostra il testo.
    pub fn finding(&self) -> bool {
        matches!(self.bar, Bar::Find | Bar::Replace)
    }

    /// La casella del titolo prende i tasti (come Ctrl+F) o li lascia: con Sostituisci aperto
    /// passano al campo «Sostituisci con» (Tab), poi un clic li dà al testo.
    fn cerca_su(&mut self, su: bool) {
        self.cerca = true;
        if su && self.focus != Some(0) {
            if self.finding() {
                self.focus = Some(0);
            } else {
                self.open(Bar::Find);
            }
        } else if !su && self.focus == Some(0) {
            self.focus = (self.bar == Bar::Replace).then_some(1);
        }
    }

    /// Colonne d'inizio delle occorrenze nella riga `r`.
    pub fn hits(&self, r: usize) -> Vec<usize> {
        let p: Vec<char> = self.fields[0].chars().collect();
        let l: Vec<char> = self.lines[r].chars().collect();
        let eq = |a: &char, b: &char| a == b || !self.case && a.to_lowercase().eq(b.to_lowercase());
        let (mut v, mut i) = (Vec::new(), 0);
        while !p.is_empty() && i + p.len() <= l.len() {
            let lettera = |i: usize| l.get(i).is_some_and(|c| c.is_alphanumeric() || *c == '_');
            if p.iter().zip(&l[i..]).all(|(a, b)| eq(a, b)) && !(self.intere && (i > 0 && lettera(i - 1) || lettera(i + p.len()))) {
                v.push(i);
                i += p.len();
            } else {
                i += 1;
            }
        }
        v
    }

    /// Sceglie l'occorrenza dopo `from` (o prima), ricominciando dall'altro capo.
    fn seek(&mut self, from: Pos, back: bool) -> bool {
        let (n, k) = (self.lines.len(), chars(&self.fields[0]));
        for i in 0..=n {
            let r = if back { (from.row + n - i % n) % n } else { (from.row + i) % n };
            let ok = |c: usize| match (i, back) {
                (0, false) => c >= from.col,
                (0, true) => c < from.col,
                (i, false) if i == n => c < from.col,
                (i, true) if i == n => c >= from.col,
                _ => true,
            };
            let h = self.hits(r);
            let c = if back { h.into_iter().rev().find(|&c| ok(c)) } else { h.into_iter().find(|&c| ok(c)) };
            if let Some(c) = c {
                (self.anchor, self.cur) = (Some(at(r, c)), at(r, c + k));
                return true;
            }
        }
        false
    }

    fn find(&mut self, back: bool) {
        let from = if back { self.sel().map_or(self.cur, |s| s.0) } else { self.cur };
        self.seek(from, back);
    }

    /// La selezione è un'occorrenza di quel che si cerca.
    pub fn on_hit(&self) -> bool {
        self.sel().is_some_and(|(a, b)| a.row == b.row && self.hits(a.row).contains(&a.col) && b.col - a.col == chars(&self.fields[0]))
    }

    /// Sostituisce l'occorrenza scelta e passa alla prossima (la prima volta la sceglie soltanto).
    fn replace(&mut self) {
        if self.on_hit() {
            let w = self.fields[1].clone();
            self.put(&w, false);
        }
        self.find(false);
    }

    /// Tutte le occorrenze, dall'ultima alla prima: un passo solo da annullare, gli stili restano.
    fn replace_all(&mut self) {
        let (k, w, c) = (chars(&self.fields[0]), self.fields[1].clone(), self.cur);
        let mut n = 0;
        for r in (0..self.lines.len()).rev() {
            for h in self.hits(r).into_iter().rev() {
                self.edit(at(r, h), at(r, h + k), &w, false);
                if let (true, Some(e)) = (n > 0, self.undo.last_mut()) {
                    e.chain = true;
                }
                n += 1;
            }
        }
        if n > 0 {
            self.cur = at(c.row.min(self.lines.len() - 1), 0);
        }
    }

    /// Occorrenze: quella scelta (da 1, 0 se nessuna) e quante in tutto.
    pub fn count(&self) -> (usize, usize) {
        let (mut i, mut n) = (0, 0);
        let at_sel = self.on_hit().then(|| self.sel().unwrap().0);
        for r in 0..self.lines.len() {
            for c in self.hits(r) {
                n += 1;
                if Some(at(r, c)) == at_sel {
                    i = n;
                }
            }
        }
        (i, n)
    }

    /// Azioni della barra (pulsanti e campi).
    fn act(&mut self, a: u8) {
        match a {
            1 => self.find(true),
            2 => self.find(false),
            3 => self.case = !self.case,
            4 => (self.bar, self.focus) = (Bar::None, None),
            5 => self.replace(),
            6 => self.replace_all(),
            7 => self.go_line(),
            8..=10 => (self.focus, self.pick) = (Some(a as usize - 8), false),
            _ => {}
        }
    }

    fn go_line(&mut self) {
        if let Ok(n) = self.fields[2].parse::<usize>() {
            self.go(at(n.clamp(1, self.lines.len()) - 1, 0), false);
        }
        (self.bar, self.focus) = (Bar::None, None);
    }

    /// Tasti ai campi della barra; `None` se il tasto va al testo.
    fn bar_key(&mut self, k: u32, ctrl: bool, shift: bool) -> Option<()> {
        let f = self.focus?;
        if core::mem::take(&mut self.pick) && (k < K_UP && !ctrl || ctrl && k == 'v' as u32) {
            self.fields[f].clear();
        }
        match k {
            27 => (self.bar, self.focus) = (Bar::None, None),
            13 if f == 2 => self.go_line(),
            13 if f == 1 && ctrl => self.replace_all(),
            13 if f == 1 => self.replace(),
            13 => self.find(shift),
            9 if self.bar == Bar::Replace => self.focus = Some(1 - f),
            8 | K_PAROLA | K_TUTTO => canc(&mut self.fields[f], k),
            _ if ctrl && k == 'v' as u32 => {
                let s = String::from(self.clip.lines().next().unwrap_or(""));
                self.fields[f].push_str(&s);
            }
            _ if !ctrl && k < K_UP => {
                let c = char::from_u32(k).filter(|c| !c.is_control() && (f != 2 || c.is_ascii_digit()))?;
                self.fields[f].push(c);
                // Si cerca mentre si scrive, dall'inizio dell'occorrenza scelta.
                if f == 0 {
                    let from = self.sel().map_or(self.cur, |s| s.0);
                    self.seek(from, false);
                }
            }
            _ => return None,
        }
        Some(())
    }

    // ---- blocchi di righe (rientro, commenti)

    /// Righe toccate dalla selezione (o quella del cursore).
    fn block(&self) -> (usize, usize) {
        match self.sel() {
            Some((a, b)) => (a.row, if b.col == 0 && b.row > a.row { b.row - 1 } else { b.row }),
            None => (self.cur.row, self.cur.row),
        }
    }

    /// Cambia ogni riga del blocco con `f` in un passo solo; poi il blocco resta scelto.
    fn each_line(&mut self, f: impl Fn(&str) -> String) {
        let (r0, r1) = self.block();
        let t: Vec<String> = self.lines[r0..=r1].iter().map(|l| f(l)).collect();
        let t = t.join("\n");
        let had = self.sel().is_some();
        let c = self.cur;
        self.edit(at(r0, 0), at(r1, self.len(r1)), &t, false);
        if had {
            self.anchor = Some(at(r0, 0));
        } else {
            self.cur = at(c.row, c.col.min(self.len(c.row)));
        }
    }

    /// La parola sotto il cursore (doppio clic), o la riga intera col suo a capo (triplo).
    fn scegli(&mut self, riga: bool) {
        let c = self.cur;
        if riga {
            let fine = if c.row + 1 < self.lines.len() { at(c.row + 1, 0) } else { at(c.row, self.len(c.row)) };
            (self.anchor, self.cur) = (Some(at(c.row, 0)), fine);
            return;
        }
        let l: Vec<char> = self.lines[c.row].chars().collect();
        let tipo = |c: char| if c.is_alphanumeric() || c == '_' { 2 } else if c.is_whitespace() { 0 } else { 1 };
        // Il clic sul bordo destro di una parola è ancora suo.
        let i = if c.col > 0 && l.get(c.col).is_none_or(|&x| tipo(x) != 2) && tipo(l[c.col - 1]) == 2 { c.col - 1 } else { c.col };
        let Some(&x) = l.get(i) else { return };
        let k = tipo(x);
        let da = l[..i].iter().rposition(|&y| tipo(y) != k).map_or(0, |p| p + 1);
        let a = l[i..].iter().position(|&y| tipo(y) != k).map_or(l.len(), |p| i + p);
        (self.anchor, self.cur) = (Some(at(c.row, da)), at(c.row, a));
    }

    /// Le righe scelte cambiano posto con quella sopra (o sotto), in un passo solo.
    fn sposta(&mut self, su: bool) {
        let (r0, r1) = self.block();
        if su && r0 == 0 || !su && r1 + 1 >= self.lines.len() {
            return;
        }
        let (a, z) = if su { (r0 - 1, r1) } else { (r0, r1 + 1) };
        let mut v = self.lines[a..=z].to_vec();
        if su {
            v.rotate_left(1);
        } else {
            v.rotate_right(1);
        }
        let (cur, anchor) = (self.cur, self.anchor);
        let d = |p: Pos| at(if su { p.row - 1 } else { p.row + 1 }, p.col);
        self.edit(at(a, 0), at(z, self.len(z)), &v.join("\n"), false);
        (self.cur, self.anchor) = (d(cur), anchor.map(d));
    }

    fn duplica(&mut self) {
        let (r0, r1) = self.block();
        let t = format!("\n{}", self.lines[r0..=r1].join("\n"));
        let c = self.cur;
        let fine = at(r1, self.len(r1));
        self.edit(fine, fine, &t, false);
        (self.cur, self.anchor) = (at(c.row + r1 - r0 + 1, c.col), None);
    }

    fn togli_righe(&mut self) {
        let (r0, r1) = self.block();
        let (a, b) = if r1 + 1 < self.lines.len() {
            (at(r0, 0), at(r1 + 1, 0))
        } else {
            (if r0 > 0 { at(r0 - 1, self.len(r0 - 1)) } else { at(0, 0) }, at(r1, self.len(r1)))
        };
        if a == b {
            return;
        }
        let col = self.cur.col;
        self.edit(a, b, "", false);
        let r = r0.min(self.lines.len() - 1);
        self.cur = at(r, col.min(self.len(r)));
    }

    /// Le righe scelte (o questa e la prossima) diventano una.
    fn unisci(&mut self) {
        let (r0, mut r1) = self.block();
        if r0 == r1 {
            r1 = (r1 + 1).min(self.lines.len() - 1);
        }
        let mut s = String::from(self.lines[r0].trim_end());
        for l in &self.lines[r0 + 1..=r1] {
            if !s.is_empty() && !l.trim().is_empty() {
                s.push(' ');
            }
            s.push_str(l.trim());
        }
        self.edit(at(r0, 0), at(r1, self.len(r1)), &s, false);
    }

    /// La scelta, o la lettera al cursore, tutta maiuscola o minuscola.
    fn maiuscole(&mut self, su: bool) {
        let (a, b, scelta) = match self.sel() {
            Some((a, b)) => (a, b, true),
            None => (self.cur, self.right_of(self.cur), false),
        };
        let s = self.get(a, b);
        let n = if su { s.to_uppercase() } else { s.to_lowercase() };
        if n != s {
            self.edit(a, b, &n, false);
        }
        if scelta {
            self.anchor = Some(a);
        }
    }

    /// Le righe scelte in ordine alfabetico, senza guardare le maiuscole.
    fn ordina(&mut self) {
        let (r0, r1) = self.block();
        let mut v = self.lines[r0..=r1].to_vec();
        v.sort_by_cached_key(|l| l.to_lowercase());
        self.edit(at(r0, 0), at(r1, self.len(r1)), &v.join("\n"), false);
        self.anchor = Some(at(r0, 0));
    }

    /// La parentesi accanto al cursore e la sua compagna (entro 2000 righe), per segnarle.
    pub(crate) fn coppia(&self) -> Option<[Pos; 2]> {
        const APRE: [char; 3] = ['(', '[', '{'];
        const CHIUDE: [char; 3] = [')', ']', '}'];
        let c = self.cur;
        let l: Vec<char> = self.lines[c.row].chars().collect();
        let (col, k, avanti) = [c.col.checked_sub(1), Some(c.col)].into_iter().flatten().find_map(|i| {
            let x = *l.get(i)?;
            APRE.iter().position(|&p| p == x).map(|k| (i, k, true)).or_else(|| CHIUDE.iter().position(|&p| p == x).map(|k| (i, k, false)))
        })?;
        let (mio, suo) = if avanti { (APRE[k], CHIUDE[k]) } else { (CHIUDE[k], APRE[k]) };
        let (mut dentro, mut r) = (0i32, c.row);
        for _ in 0..2000 {
            let n = self.len(r);
            let v: Vec<(usize, char)> = self.lines[r].chars().enumerate().collect();
            let inizio = if r == c.row { col } else if avanti { 0 } else { n };
            let trova = |&(i, x): &(usize, char), dentro: &mut i32| {
                if r == c.row && (if avanti { i < inizio } else { i > inizio }) {
                    return false;
                }
                *dentro += (x == mio) as i32 - (x == suo) as i32;
                x == suo && *dentro == 0
            };
            let q = if avanti { v.iter().find(|e| trova(e, &mut dentro)) } else { v.iter().rev().find(|e| trova(e, &mut dentro)) };
            if let Some(&(i, _)) = q {
                return Some([at(c.row, col), at(r, i)]);
            }
            r = if avanti { r + 1 } else { r.wrapping_sub(1) };
            if r >= self.lines.len() {
                break;
            }
        }
        None
    }

    fn comment(&mut self) {
        let Some(p) = self.lang.comment() else { return };
        let (r0, r1) = self.block();
        let all = self.lines[r0..=r1].iter().all(|l| l.trim().is_empty() || l.trim_start().starts_with(p));
        self.each_line(|l| {
            if l.trim().is_empty() {
                l.into()
            } else if all {
                let i = l.find(p).unwrap_or(0);
                let rest = &l[i + p.len()..];
                format!("{}{}", &l[..i], rest.strip_prefix(' ').unwrap_or(rest))
            } else {
                format!("{p} {l}")
            }
        });
    }

    /// Un livello di rientro, come è già rientrato il file: il Tab (Makefile) o quattro spazi.
    fn passo(&self) -> &'static str {
        if self.lines.iter().take(1000).any(|l| l.starts_with('\t')) { "\t" } else { "    " }
    }

    fn indent(&mut self, out: bool) {
        let p = self.passo();
        self.each_line(|l| match l.strip_prefix('\t') {
            Some(l) if out => l.into(),
            _ if out => String::from(&l[l.len() - l.trim_start_matches(' ').len().max(l.len().saturating_sub(4))..]),
            _ => format!("{p}{l}"),
        });
    }

    // ---- tasti e menu

    /// Un messaggio della scrivania (tasto, clic, voce del ☰, misure): `None` se non lo usa,
    /// altrimenti se il testo è cambiato.
    pub fn key(&mut self, k: u32) -> Option<bool> {
        let v = self.ver;
        if k & K_SYS == 0 {
            let s = core::mem::take(&mut self.sugg);
            if let Some(s) = (k & K_MENU != 0).then(|| s.get((k as u16).wrapping_sub(draw::SUGG) as usize)).flatten() {
                let da = self.parola_a_meta().map_or(s.len(), str::len);
                self.put(&s[da..], false);
                self.follow();
                return Some(true);
            }
        }
        let used = if self.lato_key(k) {
            self.follow();
            true
        } else if k & K_SYS != 0 && k & SYS_DORME == SYS_DORME {
            self.dorme = k & 1 != 0;
            true
        } else if k & (K_SYS | SYS_CODICE | SYS_CELLS) == K_SYS | SYS_CODICE {
            self.codice(k);
            true
        } else if k & K_SYS != 0 && k & SYS_CERCA != 0 {
            self.cerca_su(k & 1 != 0);
            true
        } else if k & K_SYS != 0 {
            let mut m = self.m0;
            if k & SYS_WHEEL != 0 {
                self.wheel(k as u8 as i8 as i32);
            } else {
                m.misura(k);
            }
            self.resize(m);
            true
        } else if k & K_MENU != 0 {
            return self.menu(k as u16);
        } else if k & K_CLICK != 0 {
            self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32, k & K_SHIFT != 0);
            true
        } else {
            self.press(k)
        };
        used.then_some(self.ver != v)
    }

    /// Quel che è già scritto della parola prima del cursore, se la parola finisce lì.
    fn parola_a_meta(&self) -> Option<&str> {
        let w = |c: char| c.is_alphanumeric() || c == '_';
        let (l, r) = self.lines.get(self.cur.row)?.split_at(byte(&self.lines[self.cur.row], self.cur.col));
        let p = &l[l.trim_end_matches(w).len()..];
        (chars(p) > 2 && !r.starts_with(w) && !p.starts_with(|c: char| c.is_ascii_digit())).then_some(p)
    }

    /// Le parole del testo che cominciano così, dalle righe più vicine; almeno due lettere più lunghe.
    fn finisci(&self) -> Vec<String> {
        let (mut v, r) = (Vec::<String>::new(), self.cur.row);
        let Some(p) = self.parola_a_meta() else { return v };
        for d in 0..1000 {
            for l in [r.checked_sub(d), (d > 0).then_some(r + d)].into_iter().flatten().filter_map(|r| self.lines.get(r)) {
                for t in l.split(|c: char| !c.is_alphanumeric() && c != '_') {
                    if t.starts_with(p) && chars(&t[p.len()..]) > 1 && t.len() < 80 && !v.iter().any(|x| x == t) {
                        v.push(t.into());
                    }
                }
            }
            if v.len() > 5 {
                break;
            }
        }
        v.truncate(6);
        v
    }

    /// Gli sbagli della riga `r`, tranne la parola che si sta ancora scrivendo.
    pub fn sbagli(&mut self, r: usize) -> Vec<rivedi::Nota> {
        if !self.rivede || r >= self.lines.len() {
            return Vec::new();
        }
        if !self.lang.code() {
            let mut v = rivedi::prosa(&self.lines[r]);
            v.retain(|n| !self.batte || r != self.cur.row || n.a != self.cur.col);
            return v;
        }
        if self.parentesi.0 != self.ver {
            self.parentesi = (self.ver, rivedi::parentesi(&self.lines, self.lang));
        }
        // Quella appena aperta si chiuderà.
        self.parentesi.1.iter().filter(|p| p.0 == r && (p.1.giusto.is_some() || r != self.cur.row)).map(|p| p.1.clone()).collect()
    }

    /// Lo sbaglio `n` della riga `r` tocca il cursore, e non si sta scegliendo altro.
    pub fn tocca(&self, r: usize, n: &rivedi::Nota) -> bool {
        self.focus.is_none() && self.sel().is_none() && r == self.cur.row && (n.da..=n.a).contains(&self.cur.col)
    }

    /// Alt+Invio: corregge lo sbaglio sotto il cursore, se no l'ultimo prima, se no il primo dopo. Il cursore resta
    /// dov'era nel testo.
    pub fn correggi(&mut self) -> bool {
        let (q, n) = (self.cur, self.lines.len());
        self.batte = false;
        for d in 0..n {
            // La riga del cursore, su fino in cima, poi dal fondo.
            let r = (q.row + n - d) % n;
            let Some(s) = self.sbagli(r).into_iter().filter(|s| s.giusto.is_some()).min_by_key(|s| if self.tocca(r, s) { 0 } else if r == q.row { 1 + s.da.abs_diff(q.col) } else { usize::MAX - s.da }) else { continue };
            let g = s.giusto.unwrap_or_default();
            self.edit(at(r, s.da), at(r, s.a), &g, false);
            let c = if r != q.row || q.col < s.da { q.col } else { (q.col.max(s.a) + chars(&g)).saturating_sub(s.a - s.da) };
            self.go(at(q.row, c), false);
            self.follow();
            return true;
        }
        false
    }

    fn press(&mut self, k: u32) -> bool {
        let (ctrl, shift) = (k & K_CTRL != 0, k & K_SHIFT != 0);
        self.batte = false;
        if k == K_ALT | 13 && self.rivede {
            return self.correggi();
        }
        let b = k & !(K_CTRL | K_SHIFT | K_ALT);
        if !matches!(b, K_UP | K_DOWN | K_PGUP | K_PGDN) {
            self.want = None;
        }
        if self.bar_key(b, ctrl, shift).is_some() {
            self.follow();
            return true;
        }
        let ch = char::from_u32(b).unwrap_or('\0').to_ascii_lowercase();
        let page = self.rows().saturating_sub(1).max(1);
        match b {
            _ if ctrl && ch == 'z' && !shift && b != 'Z' as u32 => self.undo(),
            _ if ctrl && (ch == 'z' || ch == 'y') => self.redo(),
            _ if ctrl && ch == 'a' => (self.anchor, self.cur) = (Some(at(0, 0)), self.end()),
            _ if ctrl && ch == 'c' => self.copy(),
            _ if ctrl && ch == 'x' => {
                self.copy();
                if self.sel().is_some() {
                    self.erase(true, false);
                }
            }
            _ if ctrl && ch == 'v' => {
                let c = self.clip.clone();
                let side = self.side.paste(self.sel().map_or(self.cur, |s| s.0), &self.clip_side);
                self.put_with(&c, false, Some(side));
            }
            _ if ctrl && ch == 'f' => self.open(Bar::Find),
            _ if ctrl && (ch == 'r' || ch == 'h') => self.open(Bar::Replace),
            _ if ctrl && ch == 'g' => self.open(Bar::Line),
            _ if ctrl && shift && ch == 'd' => self.duplica(),
            _ if ctrl && ch == 'd' => self.comment(),
            _ if ctrl && shift && ch == 'k' => self.togli_righe(),
            _ if ctrl && ch == 'j' => self.unisci(),
            _ if ctrl && ch == 'u' => self.maiuscole(!shift),
            _ if ctrl && (ch == '+' || ch == '=') => self.ingrandisci(1),
            _ if ctrl && ch == '-' => self.ingrandisci(-1),
            _ if ctrl && ch == '0' => self.ingrandisci(0),
            K_UP if ctrl && shift => self.sposta(true),
            K_DOWN if ctrl && shift => self.sposta(false),
            _ if ctrl && shift && ch == 'p' => self.piega_qui(),
            _ if ctrl && ch == 'b' && self.js => self.sosta(self.cur.row),
            K_HOME if ctrl => self.go(at(0, 0), shift),
            K_END if ctrl => self.go(self.end(), shift),
            K_LEFT if ctrl => self.go(self.in_vista(self.word(self.cur, false), false), shift),
            K_RIGHT if ctrl => self.go(self.in_vista(self.word(self.cur, true), true), shift),
            K_PAROLA => self.erase(true, true),
            // Fino all'inizio della riga.
            K_TUTTO => match self.sel() {
                Some(_) => self.erase(true, false),
                None => self.edit(at(self.cur.row, 0), self.cur, "", false),
            },
            K_DEL if ctrl => self.erase(false, true),
            _ if ctrl => return false,
            _ if b == K_F1 + 2 => self.find(shift),
            _ if b == K_F1 + 4 && self.js => self.esegui = self.esegui.wrapping_add(1),
            _ if b == K_F1 + 10 => self.numbers = !self.numbers,
            // Con una selezione le frecce la chiudono al suo capo.
            K_LEFT if !shift && self.sel().is_some() => self.go(self.sel().unwrap().0, false),
            K_RIGHT if !shift && self.sel().is_some() => self.go(self.sel().unwrap().1, false),
            K_LEFT => self.go(self.in_vista(self.left_of(self.cur), false), shift),
            K_RIGHT => self.go(self.in_vista(self.right_of(self.cur), true), shift),
            K_UP => self.vmove(1, true, shift),
            K_DOWN => self.vmove(1, false, shift),
            K_PGUP => self.vmove(page, true, shift),
            K_PGDN => self.vmove(page, false, shift),
            K_HOME => {
                // Prima al primo carattere della riga, poi all'inizio (come Kate).
                let l = &self.lines[self.cur.row];
                let first = chars(l) - chars(l.trim_start());
                self.go(at(self.cur.row, if self.cur.col == first { 0 } else { first }), shift);
            }
            K_END => self.go(at(self.cur.row, self.len(self.cur.row)), shift),
            8 => self.erase(true, false),
            K_DEL => self.erase(false, false),
            13 => {
                // A capo col rientro della riga.
                let l = &self.lines[self.cur.row];
                let mut ind: String = l.chars().take(self.cur.col).take_while(|c| *c == ' ' || *c == '\t').collect();
                // Nel codice, dopo una parentesi aperta (o i due punti di Python) si rientra di uno.
                let apre = l[..byte(l, self.cur.col)].trim_end().chars().last();
                if self.lang.code() && apre.is_some_and(|c| "([{".contains(c) || c == ':' && self.lang == Lang::Python) {
                    ind.push_str(self.passo());
                }
                self.put(&format!("\n{ind}"), false);
            }
            9 if shift || self.block().0 != self.block().1 => self.indent(shift),
            9 if self.passo() == "\t" => self.put("\t", false),
            9 => {
                let n = 4 - self.cur.col % 4;
                self.put(&"    "[..n], false);
            }
            27 if self.bar != Bar::None => (self.bar, self.focus) = (Bar::None, None),
            27 => self.anchor = None,
            _ => match char::from_u32(b).filter(|c| !c.is_control() && k & K_ALT == 0) {
                Some(c) => {
                    let mut s = [0u8; 4];
                    self.put(c.encode_utf8(&mut s), true);
                    self.batte = true;
                    if self.suggerisce {
                        self.sugg = self.finisci();
                    }
                }
                None => return false,
            },
        }
        self.follow();
        true
    }

    /// Appunti del sistema: se sono cambiati fuori (un'altra app, il vassoio), si incolla quello.
    pub fn clip_in(&mut self, sys: &str) {
        if self.clip != sys {
            self.clip = sys.into();
            self.clip_side = S::Cut::default();
        }
    }

    fn copy(&mut self) {
        if let Some((a, b)) = self.sel() {
            self.clip = self.get(a, b);
            self.clip_side = self.side.cut(a, b);
        }
    }

    /// Voce del ☰ o verbo dell'intestazione (id di `declare`), come `key`.
    pub fn menu(&mut self, id: u16) -> Option<bool> {
        let c = |ch: char| K_CTRL | ch as u32;
        let k = match id {
            1 => c('z'),
            2 => c('y'),
            3 => c('x'),
            4 => c('c'),
            5 => c('v'),
            6 => c('a'),
            10 => c('f'),
            11 => c('r'),
            12 => K_F1 + 2,
            13 => (K_F1 + 2) | K_SHIFT,
            14 => c('g'),
            7 => {
                let si = self.com_era();
                self.follow();
                return si.then_some(true);
            }
            20 => K_F1 + 10,
            22 => c('p') | K_SHIFT,
            23 => {
                self.piega_tutto();
                self.follow();
                return Some(false);
            }
            30 => c('d'),
            draw::ESEGUI => K_F1 + 4,
            41 => c('b'),
            42 => {
                self.soste.clear();
                return Some(false);
            }
            8 | 9 => {
                self.scegli(id == 9);
                self.follow();
                return Some(false);
            }
            16 => {
                self.intere = !self.intere;
                return Some(false);
            }
            24..=26 | 35..=39 | 43..=45 => {
                let v = self.ver;
                match id {
                    24..=26 => self.ingrandisci([1, -1, 0][id as usize - 24]),
                    35 => self.duplica(),
                    36 => self.togli_righe(),
                    37 | 38 => self.sposta(id == 37),
                    39 => self.unisci(),
                    45 => self.ordina(),
                    _ => self.maiuscole(id == 43),
                }
                self.follow();
                return Some(self.ver != v);
            }
            33 => {
                self.forma.crlf = !self.forma.crlf;
                self.ver = self.ver.wrapping_add(1);
                return Some(true);
            }
            34 => {
                self.forma.cod = forma::Codifica::Utf8;
                self.ver = self.ver.wrapping_add(1);
                return Some(true);
            }
            31 => {
                self.suggerisce = !self.suggerisce;
                return Some(false);
            }
            32 => {
                self.rivede = !self.rivede;
                return Some(false);
            }
            draw::CORREGGI => return self.correggi().then_some(true),
            15 => {
                self.case = !self.case;
                return Some(false);
            }
            21 => {
                self.wrap = !self.wrap;
                self.top.1 = 0;
                self.follow();
                return Some(false);
            }
            _ => return None,
        };
        self.key(k)
    }

    /// Stato per la riga in fondo.
    pub fn status(&mut self) -> String {
        let w = self.words();
        let mut s = format!("Riga {}, colonna {}", self.cur.row + 1, self.cur.col + 1);
        if let Some((a, b)) = self.sel() {
            s += &format!(" · {} scelti", chars(&self.get(a, b)));
        }
        s + &format!(" · {w} {} · {}{}", if w == 1 { "parola" } else { "parole" }, self.lang.name(), self.forma.nome())
    }
}
