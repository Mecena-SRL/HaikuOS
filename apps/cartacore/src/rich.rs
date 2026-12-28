//! Stili di Documenti dentro il cuore di Testo: uno per paragrafo (`Fmt` di `haiku_office::rich`:
//! titolo, allineamento, interruzione) e un segno per lettera (grassetto, corsivo, sottolineato).
//! Formato nativo `.hdoc`: una riga per paragrafo, il primo carattere è lo stile (`0x40 + Fmt`),
//! i segni cambiano con i caratteri privati `U+E000 + segno` (i file vecchi non ne hanno), i colori si dicono con
//! `U+E100 + n` e sei cifre la prima volta, i commenti con `U+E200 + n` (la prima volta detti per intero).
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use crate::figure::{self, figura, Immagine};
use crate::note::Voce;
use haiku_testo::{Pos, Side};

pub const HEAD: u8 = 3;
pub const BOLD_P: u8 = 1 << 4;
pub const ITAL_P: u8 = 1 << 5;
pub const BREAK: u8 = 0xC0;
pub const PAGE: u8 = 0x40;
pub const SECT_NEXT: u8 = 0x80;
pub const SECT_CONT: u8 = 0xC0;
/// Il segno di una lettera.
pub type Segno = u64;
pub const RUN_B: Segno = 1;
pub const RUN_I: Segno = 2;
pub const RUN_U: Segno = 4;
/// Cinque bit: il colore, contato da 1 in `Rich::colori` (0 = quello del testo).
pub const RUN_C: Segno = 0xF8;
/// Il byte alto: il commento, contato da 1 in `Rich::note` (0 = nessuno).
pub const RUN_N: Segno = 0xFF00;
/// Barrato, poi carattere (2 bit: predefinito, Inter, con le grazie, fisso), grandezza (4 bit, `CORPI`
/// da 1) e interlinea del paragrafo (2 bit: 1, 1,15, 1,5, 2).
pub const RUN_S: Segno = 1 << 16;
pub const RUN_F: Segno = 3 << 17;
pub const RUN_G: Segno = 15 << 19;
pub const RUN_L: Segno = 3 << 23;
pub const RUN_X: Segno = RUN_S | RUN_F | RUN_G | RUN_L;
/// Il collegamento, contato da 1 in `Rich::link` (0 = nessuno).
pub const RUN_K: Segno = 0x7F << 25;
/// Il carattere installato, contato da 1 in `Rich::caratteri` (0 = quello di `RUN_F`).
pub const RUN_T: Segno = 0x3F << 32;
/// `U+EE00 + n`: da qui il carattere `n`; `U+EF00 + n`, prima che si usi, ne dice il nome.
const TIPO: u32 = 0xEE00;
const CHIAMATO: u32 = 0xEF00;
/// `U+EB00 + n`: da qui il collegamento `n`; `U+EC00 + n`, prima che si usi, ne dice l'indirizzo.
pub const LINK: u32 = 0xEB00;
const DOVE: u32 = 0xEC00;
/// `U+ED00 + n`, prima che si usi, dice il testo della nota a piè di pagina `n`.
const PIEDINO: u32 = 0xED00;
/// Le grandezze in punti.
pub const CORPI: [i32; 15] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 72];
/// `U+E600 + (segno >> 16)`: la parte alta del segno da qui in poi.
pub const ALTO: u32 = 0xE600;
/// Intestazione e piè di pagina (fino a `FINE`) e numeri di pagina, sulla prima riga.
const TESTA: char = '\u{EA00}';
const PIEDE: char = '\u{EA01}';
const NUMERI: char = '\u{EA02}';
/// `U+EA10 + pagina`: margini e verso del foglio.
const FOGLIO: u32 = 0xEA10;
const CODE: u32 = 0x40;
const MARK: u32 = 0xE000;
/// `U+E100 + n` e sei cifre: il colore `n` (da 1), prima che si usi.
const INK: u32 = 0xE100;
/// `U+E200 + n`: da qui il commento `n` (0 = nessuno). `U+E300 + n`, prima che si usi, lo dice: chi, quando e che cosa
/// divisi da `CAMPO`, gli a capo `ACAPO`, le risposte `ALTRA`, e in fondo `FINE`.
const NOTA: u32 = 0xE200;
const DETTA: u32 = 0xE300;
const FINE: char = '\u{E400}';
/// `U+E500 + n`, prima che si usi, dice l'immagine `n` (`figure::scrivi`) fino a `FINE`.
const FIGURA: u32 = 0xE500;
const CAMPO: char = '\u{E401}';
const ACAPO: char = '\u{E402}';
const ALTRA: char = '\u{E403}';

/// Il commento di un segno, da 1 (0 = nessuno).
pub fn nota(k: Segno) -> usize {
    (k >> 8 & 0xFF) as usize
}

#[derive(Default, Debug, PartialEq)]
pub struct Rich {
    /// Stile di ogni paragrafo (grassetto e corsivo di riga diventano segni sulle lettere).
    pub tags: Vec<u8>,
    /// Segni di ogni lettera di ogni paragrafo.
    pub runs: Vec<Vec<Segno>>,
    /// Segni per le lettere scritte in quel punto (Ctrl+B senza selezione).
    pub typing: Option<(Segno, Pos)>,
    /// I colori del documento (`0xRRGGBB`), al più 31.
    pub colori: Vec<u32>,
    /// I commenti: le frasi di ognuno, dalla prima. Uno tolto resta, se no Annulla non lo troverebbe.
    pub note: Vec<Vec<Voce>>,
    /// Le immagini del documento (`figure`).
    pub figure: Vec<Immagine>,
    /// Intestazione, piè di pagina e numeri di pagina: di tutte le pagine.
    pub testa: String,
    pub piede: String,
    pub numeri: bool,
    /// Il foglio: margini (bit 0-1: normali, stretti, larghi) e orizzontale (bit 2).
    pub foglio: u8,
    /// Gli indirizzi dei collegamenti e i testi delle note a piè di pagina.
    pub link: Vec<String>,
    /// I nomi dei caratteri installati usati, al più 63.
    pub caratteri: Vec<String>,
    pub piedini: Vec<String>,
}

/// Stili di un pezzo di testo: i paragrafi toccati e un segno per lettera (0 per gli a capo).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Piece {
    pub tags: Vec<u8>,
    pub runs: Vec<Segno>,
}

impl Rich {
    /// Segni per scrivere in `p`: quelli della lettera prima (della prima, a inizio paragrafo); il commento solo
    /// in mezzo alle sue parole.
    pub fn at(&self, p: Pos) -> Segno {
        let l = &self.runs[p.row];
        let prima = l.get(p.col.wrapping_sub(1)).copied();
        // In un paragrafo vuoto restano carattere, grandezza e interlinea di quello sopra.
        let sopra = || p.row.checked_sub(1).and_then(|r| self.runs[r].last()).map_or(0, |&k| k & (RUN_X | RUN_T) & !RUN_S);
        let k = prima.or(l.first().copied()).unwrap_or_else(sopra);
        // Un collegamento non si allunga scrivendoci accanto.
        let k = if prima.unwrap_or(0) & RUN_K == l.get(p.col).copied().unwrap_or(0) & RUN_K { k } else { k & !RUN_K };
        if nota(prima.unwrap_or(0)) == nota(l.get(p.col).copied().unwrap_or(0)) { k } else { k & !RUN_N }
    }

    /// Un commento nuovo: il suo numero, se ce n'è ancora uno libero.
    pub fn nuova_nota(&mut self, v: Voce) -> Option<usize> {
        if self.note.len() < 255 {
            self.note.push(vec![v]);
            return Some(self.note.len());
        }
        let n = (1..=255).find(|&n| !self.runs.iter().flatten().any(|&k| nota(k) == n))?;
        self.note[n - 1] = vec![v];
        Some(n)
    }
}

impl Rich {
    /// Il segno di un colore (0 per `None`), aggiunto all'elenco se non c'è; pieno, il più vicino.
    pub fn colore(&mut self, c: Option<u32>) -> Segno {
        let Some(c) = c else { return 0 };
        let lontano = |a: u32| [16, 8, 0].iter().map(|s| (a >> s & 255).abs_diff(c >> s & 255)).sum::<u32>();
        let i = match self.colori.iter().position(|&x| x == c) {
            Some(i) => i,
            None if self.colori.len() < 31 => {
                self.colori.push(c);
                self.colori.len() - 1
            }
            None => (0..31).min_by_key(|&i| lontano(self.colori[i])).unwrap_or(0),
        };
        (i as Segno + 1) << 3
    }

    /// Il segno di un carattere installato, aggiunto all'elenco se non c'è (0 se non c'è più posto).
    pub fn tipo(&mut self, nome: &str) -> Segno {
        let i = self.caratteri.iter().position(|x| x == nome).unwrap_or(self.caratteri.len());
        if i >= 63 || nome.is_empty() {
            return 0;
        }
        if i == self.caratteri.len() {
            self.caratteri.push(nome.into());
        }
        (i as Segno + 1) << 32
    }

    /// Il nome del carattere installato di un segno.
    pub fn tipo_di(&self, k: Segno) -> Option<&str> {
        self.caratteri.get((((k & RUN_T) >> 32) as usize).checked_sub(1)?).map(|s| s.as_str())
    }

    /// Il segno di un indirizzo, aggiunto all'elenco se non c'è (0 se vuoto o se non c'è più posto).
    pub fn collega(&mut self, u: &str) -> Segno {
        if u.is_empty() {
            return 0;
        }
        let i = self.link.iter().position(|x| x == u).unwrap_or(self.link.len());
        if i >= 127 {
            return 0;
        }
        if i == self.link.len() {
            self.link.push(u.into());
        }
        (i as Segno + 1) << 25
    }

    /// Una nota a piè di pagina nuova: il suo numero.
    pub fn nuovo_piedino(&mut self, t: String) -> Option<usize> {
        (self.piedini.len() < 256).then(|| {
            self.piedini.push(t);
            self.piedini.len() - 1
        })
    }

    /// Il colore di un segno.
    pub fn tinta(&self, k: Segno) -> Option<u32> {
        self.colori.get(((k & RUN_C) >> 3).checked_sub(1)? as usize).copied()
    }
}

impl Side for Rich {
    type Cut = Piece;

    fn cut(&self, a: Pos, b: Pos) -> Piece {
        let mut runs = Vec::new();
        for r in a.row..=b.row {
            let l = &self.runs[r];
            let (x, y) = (if r == a.row { a.col } else { 0 }, if r == b.row { b.col } else { l.len() });
            runs.extend_from_slice(&l[x.min(l.len())..y.min(l.len())]);
            if r < b.row {
                runs.push(0);
            }
        }
        Piece { tags: self.tags[a.row..=b.row].to_vec(), runs }
    }

    fn fresh(&self, a: Pos, b: Pos, s: &str) -> Piece {
        let k = match self.typing {
            Some((k, p)) if p == a => k,
            _ => self.at(a),
        };
        let runs = s.chars().map(|c| if c == '\n' { 0 } else { k }).collect();
        // Unendo a un paragrafo vuoto resta lo stile di quello dopo (come Writer).
        let t0 = if b.row > a.row && self.runs[a.row].is_empty() { self.tags[b.row] } else { self.tags[a.row] };
        let n = s.matches('\n').count();
        let tail = b.col >= self.runs[b.row].len();
        let mut tags = vec![t0];
        for i in 1..=n {
            // A capo in fondo a un titolo il paragrafo nuovo è testo normale (come Writer).
            let t = if i == n && tail && t0 & HEAD != 0 { t0 & !HEAD } else { t0 };
            tags.push(t & !BREAK);
        }
        Piece { tags, runs }
    }

    fn paste(&self, a: Pos, c: &Piece) -> Piece {
        let mut p = c.clone();
        // Un commento sta in un posto solo: spostate le parole le segue, copiate no.
        for k in p.runs.iter_mut().filter(|k| **k & RUN_N != 0) {
            if self.runs.iter().flatten().any(|q| nota(*q) == nota(*k)) {
                *k &= !RUN_N;
            }
        }
        if let Some(t) = p.tags.first_mut() {
            *t = self.tags[a.row];
        }
        p
    }

    fn put(&mut self, a: Pos, b: Pos, s: &str, c: &Piece) {
        let br = &mut self.runs[b.row];
        let tail = br.split_off(b.col.min(br.len()));
        self.runs[a.row].truncate(a.col);
        self.runs.drain(a.row + 1..=b.row);
        let mut row = a.row;
        for (ch, &k) in s.chars().zip(c.runs.iter().chain(core::iter::repeat(&0))) {
            if ch == '\n' {
                row += 1;
                self.runs.insert(row, Vec::new());
            } else {
                self.runs[row].push(k);
            }
        }
        self.runs[row].extend(tail);
        let last = c.tags.last().copied().unwrap_or(0);
        let tags: Vec<u8> = c.tags.iter().copied().chain(core::iter::repeat(last)).take(row - a.row + 1).collect();
        self.tags.splice(a.row..=b.row, tags);
    }

    fn join(c: &mut Piece, d: Piece) {
        c.runs.extend(d.runs);
        c.tags.extend(d.tags.into_iter().skip(1));
    }

    fn titolo(&self, r: usize) -> u8 {
        self.tags[r] & HEAD
    }
}

/// Testo nativo: stile del paragrafo e segni dentro le righe.
pub fn encode(lines: &[String], q: &Rich) -> String {
    let (mut s, mut detti, mut dette) = (String::new(), 0u32, [false; 256]);
    let mut viste = [false; 256];
    let (mut linkati, mut piedati) = ([false; 128], [false; 256]);
    let mut chiamati = [false; 64];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        s.push(char::from_u32(CODE + q.tags.get(i).copied().unwrap_or(0) as u32).unwrap_or('@'));
        if i == 0 {
            for (c, t) in [(TESTA, &q.testa), (PIEDE, &q.piede)] {
                if !t.is_empty() {
                    s.push(c);
                    s.push_str(t);
                    s.push(FINE);
                }
            }
            s.extend(q.numeri.then_some(NUMERI));
            s.extend(char::from_u32(FOGLIO + q.foglio as u32).filter(|_| q.foglio != 0));
        }
        let mut k = 0;
        for (j, c) in l.chars().enumerate() {
            let r = q.runs.get(i).and_then(|r| r.get(j)).copied().unwrap_or(0);
            if nota(r) != nota(k) {
                let n = nota(r);
                if n > 0 && !core::mem::replace(&mut dette[n], true) {
                    s.push(char::from_u32(DETTA + n as u32).unwrap_or(' '));
                    for (i, v) in q.note.get(n - 1).into_iter().flatten().enumerate() {
                        s.extend((i > 0).then_some(ALTRA));
                        s.push_str(&alloc::format!("{}{CAMPO}{}{CAMPO}", v.chi, v.quando));
                        s.extend(v.testo.chars().map(|c| if c == '\n' { ACAPO } else { c }));
                    }
                    s.push(FINE);
                }
                s.push(char::from_u32(NOTA + n as u32).unwrap_or(' '));
                k = k & !RUN_N | r & RUN_N;
            }
            if (r ^ k) & RUN_K != 0 {
                let n = ((r & RUN_K) >> 25) as usize;
                if n > 0 && !core::mem::replace(&mut linkati[n], true) {
                    s.push(char::from_u32(DOVE + n as u32).unwrap_or(' '));
                    s.push_str(q.link.get(n - 1).map_or("", |u| u));
                    s.push(FINE);
                }
                s.push(char::from_u32(LINK + n as u32).unwrap_or(' '));
                k = k & !RUN_K | r & RUN_K;
            }
            if (r ^ k) & RUN_T != 0 {
                let n = ((r & RUN_T) >> 32) as usize;
                if n > 0 && !core::mem::replace(&mut chiamati[n], true) {
                    s.push(char::from_u32(CHIAMATO + n as u32).unwrap_or(' '));
                    s.push_str(q.caratteri.get(n - 1).map_or("", |u| u));
                    s.push(FINE);
                }
                s.push(char::from_u32(TIPO + n as u32).unwrap_or(' '));
                k = k & !RUN_T | r & RUN_T;
            }
            if let Some((n, t)) = nota_piede(c).and_then(|n| Some((n, q.piedini.get(n)?))) {
                if !core::mem::replace(&mut piedati[n], true) {
                    s.push(char::from_u32(PIEDINO + n as u32).unwrap_or(' '));
                    s.push_str(t);
                    s.push(FINE);
                }
            }
            if r != k {
                let n = (r & RUN_C) >> 3;
                if n > 0 && detti & 1 << n == 0 {
                    detti |= 1 << n;
                    s.push(char::from_u32(INK + n as u32).unwrap_or(' '));
                    s.push_str(&alloc::format!("{:06X}", q.colori.get(n as usize - 1).copied().unwrap_or(0)));
                }
                if (r ^ k) & 0xFF != 0 {
                    s.push(char::from_u32(MARK + (r & 0xFF) as u32).unwrap_or(' '));
                }
                if (r ^ k) & RUN_X != 0 {
                    s.push(char::from_u32(ALTO + (r >> 16 & 0x1FF) as u32).unwrap_or(' '));
                }
                k = r;
            }
            if let Some((n, i)) = figura(c).and_then(|n| Some((n, q.figure.get(n)?))) {
                if !core::mem::replace(&mut viste[n], true) {
                    s.push(char::from_u32(FIGURA + n as u32).unwrap_or(' '));
                    figure::scrivi(&mut s, i);
                    s.push(FINE);
                }
            }
            s.push(c);
        }
    }
    s
}

/// Righe, stili e segni dal testo nativo; grassetto e corsivo di riga (file vecchi) vanno sulle lettere.
pub fn decode(text: &str) -> (Vec<String>, Rich) {
    let (mut lines, mut q) = (Vec::new(), Rich::default());
    for piece in text.split('\n') {
        let mut cs = piece.strip_suffix('\r').unwrap_or(piece).chars();
        let t = cs.next().map_or(0, |c| (c as u32).saturating_sub(CODE).min(255) as u8);
        let para = (t >> 4) as Segno & 3; // BOLD_P → RUN_B, ITAL_P → RUN_I
        let (mut l, mut r, mut k) = (String::new(), Vec::new(), 0 as Segno);
        while let Some(c) = cs.next() {
            match c as u32 {
                m @ MARK..=0xE0FF => k = k & !0xFF | (m - MARK) as Segno,
                m @ ALTO..=0xE7FF => k = k & !RUN_X | ((m - ALTO) as Segno) << 16,
                m @ LINK..=0xEB7F => k = k & !RUN_K | ((m - LINK) as Segno) << 25,
                m @ TIPO..=0xEE3F => k = k & !RUN_T | ((m - TIPO) as Segno) << 32,
                m @ 0xEF01..=0xEF3F => {
                    let n = (m - CHIAMATO) as usize;
                    q.caratteri.resize(q.caratteri.len().max(n), String::new());
                    q.caratteri[n - 1] = cs.by_ref().take_while(|&c| c != FINE).collect();
                }
                m @ 0xEC01..=0xEC7F => {
                    let n = (m - DOVE) as usize;
                    q.link.resize(q.link.len().max(n), String::new());
                    q.link[n - 1] = cs.by_ref().take_while(|&c| c != FINE).collect();
                }
                m @ PIEDINO..=0xEDFF => {
                    let n = (m - PIEDINO) as usize;
                    q.piedini.resize(q.piedini.len().max(n + 1), String::new());
                    q.piedini[n] = cs.by_ref().take_while(|&c| c != FINE).collect();
                }
                0xEA00 => q.testa = cs.by_ref().take_while(|&c| c != FINE).collect(),
                0xEA01 => q.piede = cs.by_ref().take_while(|&c| c != FINE).collect(),
                0xEA02 => q.numeri = true,
                m @ FOGLIO..=0xEA17 => q.foglio = (m - FOGLIO) as u8,
                m @ NOTA..=0xE2FF => k = k & !RUN_N | ((m - NOTA) as Segno) << 8,
                m @ 0xE301..=0xE3FF => {
                    let n = (m - DETTA) as usize;
                    let s: String = cs.by_ref().take_while(|&c| c != FINE).map(|c| if c == ACAPO { '\n' } else { c }).collect();
                    let voce = |v: &str| {
                        let mut v = v.splitn(3, CAMPO).map(String::from);
                        Some(Voce { chi: v.next()?, quando: v.next()?.parse().ok()?, testo: v.next()? })
                    };
                    q.note.resize(q.note.len().max(n), Vec::new());
                    q.note[n - 1] = s.split(ALTRA).filter_map(voce).collect();
                }
                m @ 0xE500..=0xE5FF => {
                    let n = (m - FIGURA) as usize;
                    let s: String = cs.by_ref().take_while(|&c| c != FINE).collect();
                    q.figure.resize(q.figure.len().max(n + 1), Immagine::default());
                    q.figure[n] = figure::leggi(&s).unwrap_or_default();
                }
                m @ 0xE101..=0xE11F => {
                    let c = cs.by_ref().take(6).fold(0, |a, c| a << 4 | c.to_digit(16).unwrap_or(0));
                    let n = (m - INK) as usize;
                    q.colori.resize(q.colori.len().max(n), 0);
                    q.colori[n - 1] = c;
                }
                _ => {
                    l.push(c);
                    r.push(k | para);
                }
            }
        }
        lines.push(l);
        q.tags.push(t & !(BOLD_P | ITAL_P));
        q.runs.push(r);
    }
    (lines, q)
}

impl Rich {
    /// Segni di un altro documento, coi suoi colori e commenti, detti coi numeri di questo.
    pub(crate) fn prendi(&mut self, da: &Rich, runs: &mut [Segno]) {
        let mut note = [0; 256];
        for k in runs {
            let n = nota(*k);
            if n > 0 && note[n] == 0 {
                note[n] = da.note.get(n - 1).and_then(|v| {
                    // Uno su più paragrafi arriva riga per riga: è sempre lui.
                    let i = self.note.iter().position(|x| x == v).unwrap_or_else(|| {
                        self.note.push(v.clone());
                        self.note.len() - 1
                    });
                    (i < 255).then_some(i + 1)
                }).unwrap_or(0);
            }
            let dove = ((*k & RUN_K) >> 25).checked_sub(1).and_then(|i| da.link.get(i as usize)).map_or(0, |u| self.collega(u));
            let tipo = da.tipo_di(*k).map_or(0, |n| self.tipo(n));
            *k = *k & !(RUN_C | RUN_N | RUN_K | RUN_T) | tipo | self.colore(da.tinta(*k)) | (note[n] as Segno) << 8 | dove;
        }
    }
}

/// Il posto di una nota a piè di pagina nel testo.
pub fn nota_piede(c: char) -> Option<usize> {
    (c as u32).checked_sub(0xF200).filter(|&n| n < 256).map(|n| n as usize)
}

pub fn segno_piede(n: usize) -> char {
    char::from_u32(0xF200 + n as u32).unwrap_or(' ')
}

/// Le note a piè di pagina di `lines` (di `da`) dette coi numeri di `a`.
fn piedini(a: &mut Rich, da: &Rich, lines: &mut [String]) {
    for l in lines.iter_mut().filter(|l| l.chars().any(|c| nota_piede(c).is_some())) {
        *l = l.chars().map(|c| {
            let Some(t) = nota_piede(c).and_then(|n| da.piedini.get(n)) else { return c };
            let i = a.piedini.iter().position(|x| x == t).or_else(|| a.nuovo_piedino(t.clone()));
            i.map_or(c, segno_piede)
        }).collect();
    }
}

/// Un testo nativo riga per riga, ognuna bastante a se stessa: colori e commenti si dicono in ogni riga e si contano
/// da lì, così due paragrafi uguali sono scritti uguali anche in due documenti.
pub fn righe(text: &str) -> Vec<String> {
    let (lines, d) = decode(text);
    let una = |(i, ((l, &t), r)): (usize, ((&String, &u8), &Vec<Segno>))| {
        let (mut q, mut r) = (Rich { tags: vec![t], ..Default::default() }, r.clone());
        if i == 0 {
            (q.testa, q.piede, q.numeri, q.foglio) = (d.testa.clone(), d.piede.clone(), d.numeri, d.foglio);
        }
        q.prendi(&d, &mut r);
        q.runs = vec![r];
        let mut l = [l.clone()];
        figure::prendi(&mut q.figure, &d.figure, &mut l);
        piedini(&mut q, &d, &mut l);
        encode(&l, &q)
    };
    lines.iter().zip(&d.tags).zip(&d.runs).enumerate().map(una).collect()
}

/// Il testo nativo dalle righe di `righe`, anche prese da più documenti.
pub fn da_righe(righe: &[String]) -> String {
    let (mut lines, mut q) = (Vec::new(), Rich::default());
    for r in righe {
        let (mut l, mut d) = decode(r);
        let mut runs = core::mem::take(&mut d.runs);
        runs.iter_mut().for_each(|r| q.prendi(&d, r));
        figure::prendi(&mut q.figure, &d.figure, &mut l);
        piedini(&mut q, &d, &mut l);
        lines.extend(l);
        if q.testa.is_empty() {
            q.testa = core::mem::take(&mut d.testa);
        }
        if q.piede.is_empty() {
            q.piede = core::mem::take(&mut d.piede);
        }
        q.numeri |= d.numeri;
        q.foglio |= d.foglio;
        q.tags.extend(d.tags);
        q.runs.extend(runs);
    }
    encode(&lines, &q)
}

/// Testo con gli a capo, stili e un segno per byte (per `haiku_office::rich`).
pub fn flat(lines: &[String], runs: &[Vec<Segno>]) -> (String, Vec<Segno>) {
    let (mut s, mut b) = (String::new(), Vec::new());
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push('\n');
            b.push(0);
        }
        for (j, c) in l.chars().enumerate() {
            s.push(c);
            b.extend(core::iter::repeat_n(runs[i].get(j).copied().unwrap_or(0), c.len_utf8()));
        }
    }
    (s, b)
}

/// Righe e segni da testo e segni per byte.
pub fn unflat(text: &str, bytes: &[Segno]) -> (Vec<String>, Vec<Vec<Segno>>) {
    let (mut lines, mut runs, mut at) = (Vec::new(), Vec::new(), 0);
    for p in text.split('\n') {
        let l = p.strip_suffix('\r').unwrap_or(p);
        runs.push(l.char_indices().map(|(i, _)| bytes.get(at + i).copied().unwrap_or(0)).collect());
        lines.push(String::from(l));
        at += p.len() + 1;
    }
    (lines, runs)
}
