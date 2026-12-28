//! Disegno a comandi e dichiarazione, nel formato di `desk/src/apps/iso.rs` (`paint_cmds`,
//! `decl`): l'app dice cosa, la scrivania disegna con i suoi caratteri e colori.
use super::*;
use haiku_testo::draw::{appunti, COPIA, INCOLLA, item, label, line, menu, put_str, rect, tasto, verb, CIFRA, FIELD, INCAVATO, RED, TEXT, TEXT2, TEXT3};

/// Che cosa fa un tasto.
#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    /// Scrive un testo.
    Ins(&'static str),
    /// Scrive «nome(».
    Fun(&'static str),
    Clear,
    Back,
    Eval,
    Neg,
    Inv,
    Angle,
    /// Memoria: 0 azzera, 1 richiama, 2 aggiunge, 3 toglie.
    Mem(u8),
    /// Base del programmatore.
    Base(u32),
}
use Act::*;

/// Tastierino, per righe: etichetta, azione, tono (0 cifra, 1 operazione, 2 uguale, 3 comando).
const PAD: [(&str, Act, u8); 20] = [
    ("C", Clear, 3), ("⌫", Back, 3), ("%", Ins("%"), 3), ("÷", Ins("÷"), 1),
    ("7", Ins("7"), 0), ("8", Ins("8"), 0), ("9", Ins("9"), 0), ("×", Ins("×"), 1),
    ("4", Ins("4"), 0), ("5", Ins("5"), 0), ("6", Ins("6"), 0), ("−", Ins("−"), 1),
    ("1", Ins("1"), 0), ("2", Ins("2"), 0), ("3", Ins("3"), 0), ("+", Ins("+"), 1),
    ("±", Neg, 3), ("0", Ins("0"), 0), (",", Ins(","), 0), ("=", Eval, 2),
];

/// Tastiera scientifica: etichetta e azione, e le stesse con Inv (seconda funzione).
const SCI: [[(&str, Act); 2]; 20] = [
    [("Inv", Inv), ("Inv", Inv)], [("Gradi", Angle), ("Gradi", Angle)], [("(", Ins("(")), ("(", Ins("("))], [(")", Ins(")")), (")", Ins(")"))],
    [("sin", Fun("sin")), ("asin", Fun("asin"))], [("cos", Fun("cos")), ("acos", Fun("acos"))], [("tan", Fun("tan")), ("atan", Fun("atan"))], [("n!", Ins("!")), ("n!", Ins("!"))],
    [("ln", Fun("ln")), ("e^x", Ins("e^("))], [("log", Fun("log")), ("10^x", Ins("10^("))], [("√", Fun("√")), ("cbrt", Fun("cbrt"))], [("x²", Ins("²")), ("x³", Ins("³"))],
    [("x^y", Ins("^")), ("x^y", Ins("^"))], [("1/x", Ins("^(−1)")), ("1/x", Ins("^(−1)"))], [("π", Ins("π")), ("π", Ins("π"))], [("e", Ins("e")), ("e", Ins("e"))],
    [("MC", Mem(0)), ("MC", Mem(0))], [("MR", Mem(1)), ("MR", Mem(1))], [("M+", Mem(2)), ("M+", Mem(2))], [("M−", Mem(3)), ("M−", Mem(3))],
];

/// Le righe del programmatore: nome e base.
pub const BASES: [(&str, u32); 4] = [("HEX", 16), ("DEC", 10), ("OCT", 8), ("BIN", 2)];

/// La tastiera del programmatore, sei colonne (le lettere scrivono solo in base 16); «=» ne prende tre.
const PROG: [(&str, Act, u8); 34] = [
    ("AND", Ins(" AND "), 3), ("OR", Ins(" OR "), 3), ("XOR", Ins(" XOR "), 3), ("NOT", Ins("NOT "), 3), ("<<", Ins("<<"), 3), (">>", Ins(">>"), 3),
    ("A", Ins("A"), 0), ("B", Ins("B"), 0), ("(", Ins("("), 3), (")", Ins(")"), 3), ("mod", Ins(" mod "), 3), ("÷", Ins("÷"), 1),
    ("C", Ins("C"), 0), ("D", Ins("D"), 0), ("7", Ins("7"), 0), ("8", Ins("8"), 0), ("9", Ins("9"), 0), ("×", Ins("×"), 1),
    ("E", Ins("E"), 0), ("F", Ins("F"), 0), ("4", Ins("4"), 0), ("5", Ins("5"), 0), ("6", Ins("6"), 0), ("−", Ins("−"), 1),
    ("AC", Clear, 3), ("⌫", Back, 3), ("1", Ins("1"), 0), ("2", Ins("2"), 0), ("3", Ins("3"), 0), ("+", Ins("+"), 1),
    ("±", Neg, 3), ("00", Ins("00"), 0), ("0", Ins("0"), 0), ("=", Eval, 2),
];

/// Le conversioni del menu «Converti»: da, a, parola.
pub const CONVERT: [(&str, &str, &str); 14] = [
    ("km", "mi", "Chilometri in miglia"), ("mi", "km", "Miglia in chilometri"), ("cm", "pollici", "Centimetri in pollici"), ("pollici", "cm", "Pollici in centimetri"),
    ("kg", "lb", "Chili in libbre"), ("lb", "kg", "Libbre in chili"), ("°c", "°f", "Gradi Celsius in Fahrenheit"), ("°f", "°c", "Gradi Fahrenheit in Celsius"),
    ("l", "gal", "Litri in galloni"), ("kmh", "mph", "km/h in miglia orarie"), ("mq", "ha", "Metri quadri in ettari"), ("gb", "gib", "GB in GiB"),
    ("bar", "psi", "Bar in psi"), ("kwh", "kcal", "kWh in kcal"),
];

pub struct Cell {
    pub r: [i32; 4],
    pub act: Act,
    pub text: &'static str,
    pub tone: u8,
}

/// Dove sta tutto, in punti dell'area: lo calcolano il disegno e i clic allo stesso modo.
pub struct Lay {
    /// Il quadro con cronologia, risultato in anteprima ed espressione.
    pub card: [i32; 4],
    /// Prima riga di cronologia, quante ne stanno e l'altezza di una riga.
    pub hist_y: i32,
    pub rows: usize,
    pub row: i32,
    pub prev_y: i32,
    pub ent: [i32; 4],
    /// Corpo dell'espressione.
    pub efs: i32,
    pub keys: Vec<Cell>,
}

impl Calcolatrice {
    /// Larghezza di `k` caratteri a spaziatura fissa al corpo `size`.
    pub(crate) fn tw(&self, k: usize, size: i32) -> i32 {
        let fs = self.m.fs.max(1);
        (k as i32 * self.m.adv64 * size + 32 * fs) / (64 * fs)
    }

    pub fn lay(&self) -> Lay {
        let (w, h, fs) = (self.m.w, self.m.h, self.m.fs.max(8));
        let row = self.m.lh + 2;
        // Una o due tastiere: affiancate se c'è posto, se no una sopra l'altra.
        let side = self.view == 1 && w >= 440;
        let r = match self.view {
            1 if !side => 10,
            2 => 6,
            _ => 5,
        };
        // Margine, spazio fra i tasti, margine in alto nel quadro, margine dell'espressione e corpo
        // grande dell'espressione (l'altezza del quadro non cambia scrivendo). Se i tasti non ci
        // stanno a 16 punti si stringe tutto.
        let mut t = ((fs * 3 / 4).max(6), (fs / 2).max(4), 8, 10, if h >= 300 { fs * 2 } else { fs * 3 / 2 });
        let top = |t: (i32, i32, i32, i32, i32)| t.0 + t.2 + row + t.4 * 5 / 4 + t.3 + 4;
        if h - top(t) - t.1 - t.0 - (r - 1) * t.1 < r * 16 {
            t = (4, 2, 3, 4, fs * 3 / 2);
        }
        let (pad, gk, ip, ep, big) = t;
        let (ent_h, top0) = (big * 5 / 4 + ep, top(t));
        let inner = w - 2 * pad - 12 - 12;
        let n = self.ent.len();
        let efs = [big, fs * 3 / 2, fs].into_iter().find(|&s| self.tw(n, s) <= inner).unwrap_or(fs);
        let rest = h - top0 - gk - pad;
        let pref = fs * 3;
        let spare = rest - (r * pref + (r - 1) * gk);
        // Sei righe di cronologia se ci stanno; i tasti crescono fino al doppio, poi cresce la cronologia.
        // Il programmatore mostra sempre le quattro basi (il binario anche su due righe), se i
        // tasti restano almeno di 8 punti.
        let prog = self.view == 2 && rest - 5 * row - (r - 1) * gk >= r * 8;
        let mut rows = if prog { 5 } else if self.view != 2 && spare >= 2 * row { (spare / row).min(6) } else { 0 };
        let kh = ((rest - rows * row - (r - 1) * gk) / r).clamp(8, pref * 2);
        if kh == pref * 2 && self.view != 2 {
            rows = ((rest - r * kh - (r - 1) * gk) / row).clamp(rows, 14);
        }
        let rows = rows as usize;
        let card = [pad, pad, w - 2 * pad, top0 - pad - 4 + rows as i32 * row];
        let (hist_y, prev_y) = (pad + ip, pad + ip + rows as i32 * row);
        let ent = [pad + 6, prev_y + row, w - 2 * pad - 12, ent_h];
        // Le tastiere.
        let y0 = card[1] + card[3] + gk;
        let mut keys = Vec::new();
        let mut panel = |px: i32, py: i32, pw: i32, kind: u8, inv: bool, rad: bool| {
            let cols: usize = if kind == 2 { 6 } else { 4 };
            let n = cols as i32;
            let kw = (pw - (n - 1) * gk) / n;
            for i in 0..if kind == 2 { PROG.len() } else { 20 } {
                let (c, k) = ((i % cols) as i32, (i / cols) as i32);
                // L'ultimo di ogni riga (e l'«=» del programmatore) arriva al bordo.
                let last = c == n - 1 || kind == 2 && i + 1 == PROG.len();
                let r = [px + c * (kw + gk), py + k * (kh + gk), if last { pw - c * (kw + gk) } else { kw }, kh];
                let (text, act, tone) = match kind {
                    2 => PROG[i],
                    1 => {
                        let (text, act) = SCI[i][inv as usize];
                        let text = if act == Angle && rad { "Rad" } else { text };
                        (text, act, if act == Inv && inv { 2 } else { 3 })
                    }
                    _ => PAD[i],
                };
                keys.push(Cell { r, act, text, tone });
            }
        };
        match self.view {
            1 if side => {
                let pw = (w - 2 * pad - 2 * gk) / 2;
                panel(pad, y0, pw, 1, self.inv, self.rad);
                panel(pad + pw + 2 * gk, y0, w - 2 * pad - pw - 2 * gk, 0, false, false);
            }
            1 => {
                panel(pad, y0, w - 2 * pad, 1, self.inv, self.rad);
                panel(pad, y0 + 5 * (kh + gk), w - 2 * pad, 0, false, false);
            }
            v => panel(pad, y0, w - 2 * pad, v, false, false),
        }
        Lay { card, hist_y, rows, row, prev_y, ent, efs, keys }
    }

    /// Che parte dell'espressione si vede: da dove, quanti caratteri e dove comincia il primo.
    /// Il testo sta a destra; se non entra, la finestra segue il cursore.
    pub fn window(&self, l: &Lay) -> (usize, usize, i32) {
        let (inner, n) = (l.ent[2] - 12, self.ent.len());
        let fit = (1..=n).rev().find(|&k| self.tw(k, l.efs) <= inner).unwrap_or(0);
        let start = if n > fit { self.caret.saturating_sub(fit / 2).min(n - fit) } else { 0 };
        let shown = fit.min(n - start);
        (start, shown, l.ent[0] + l.ent[2] - 6 - self.tw(shown, l.efs))
    }

    /// Comandi di disegno dell'area (senza la lunghezza in testa).
    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        let l = self.lay();
        let fs = self.m.fs.max(8) as u8;
        let [cx, _, cw, _] = l.card;
        rect(o, l.card, 10, FIELD);
        // Cronologia: in basso la più recente; a sinistra l'espressione, a destra il risultato.
        let end = self.hist.len().saturating_sub(self.back);
        let n = if self.view == 2 { 0 } else { end.min(l.rows) };
        for (j, h) in self.hist[end - n..end].iter().enumerate() {
            let y = l.hist_y + (l.rows - n + j) as i32 * l.row + 1;
            label(o, cx + 10, y, cw * 55 / 100 - 10, fs, TEXT3, 8 | 4, &h.expr);
            label(o, cx + cw * 55 / 100, y, cw * 45 / 100 - 10, fs, TEXT2, 2 | 4, &format!("= {}", self.show(h.val, h.unit)));
        }
        // Programmatore: lo stesso valore nelle quattro basi, quella che si scrive in evidenza.
        if self.view == 2 && l.rows == 5 {
            let v = self.int();
            for (j, &(name, base)) in BASES.iter().enumerate() {
                let y = l.hist_y + j as i32 * l.row + 1;
                let c = if base == self.base { TEXT } else { TEXT3 };
                label(o, cx + 10, y, 40, fs, c, (base == self.base) as u8 | 4, name);
                let t = v.map_or_else(|| "—".into(), |v| crate::prog::grouped(v, base));
                // I 64 bit che non ci stanno vanno su due righe (il binario è l'ultima).
                let mut cut = 0;
                if base == 2 && self.tw(t.len(), self.m.fs) > cw - 62 {
                    cut = t[..t.len() / 2 + 1].rfind(' ').map_or(0, |i| i + 1);
                    label(o, cx + 52, y + l.row, cw - 62, fs, c, 2 | 4, &t[cut..]);
                }
                label(o, cx + 52, y, cw - 62, fs, c, 2 | 4, if cut > 0 { &t[..cut - 1] } else { &t });
            }
        }
        // Sopra l'espressione: l'errore, quello che ha dato il risultato, o il risultato in anteprima.
        let (msg, c, st) = match (&self.err, self.fresh) {
            (Some(e), _) => (e.text().into(), RED, 2),
            (None, true) => (format!("{} =", self.last), TEXT3, 2 | 4),
            _ => (self.preview().map_or(String::new(), |p| format!("= {p}")), TEXT, 1 | 2 | 4),
        };
        label(o, cx + 10, l.prev_y + 1, cw - 20, fs, c, st, &msg);
        // L'espressione, a destra, col cursore; vuota è uno zero.
        let (start, shown, x0) = self.window(&l);
        let ty = l.ent[1] + (l.ent[3] - l.efs * 5 / 4) / 2;
        if self.ent.is_empty() {
            label(o, l.ent[0], ty, l.ent[2] - 6, l.efs as u8, TEXT3, 2 | 4, "0");
        } else {
            let t: String = self.ent[start..start + shown].iter().collect();
            let caret = if self.fresh { u16::MAX } else { (self.caret - start.min(self.caret)).min(shown) as u16 };
            line(o, x0, ty, l.efs as u8, TEXT, 1, caret, &t);
        }
        // I tasti.
        for k in &l.keys {
            tasto(o, k.r, [CIFRA, INCAVATO, 1, INCAVATO][k.tone as usize & 3], k.text);
        }
    }

    /// Dichiarazione: chiede le misure (record 6), il ☰ (Vista, Angoli, Memoria, Cronologia,
    /// Numeri), i verbi della zona libera (Annulla, Ripeti) e la riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        let on = |b: bool| (b as u8) << 1;
        menu(o, "Modifica");
        item(o, COPIA, 0, "Ctrl C", "Copia");
        item(o, INCOLLA, 0, "Ctrl V", "Incolla");
        menu(o, "Vista");
        item(o, 1, on(self.view == 0), "Ctrl 1", "Base");
        item(o, 2, on(self.view == 1), "Ctrl 2", "Scientifica");
        item(o, 5, on(self.view == 2), "Ctrl 3", "Programmatore");
        menu(o, "Converti");
        for (i, c) in CONVERT.iter().enumerate() {
            item(o, 50 + i as u16, 0, "", c.2);
        }
        menu(o, "Angoli");
        item(o, 3, on(!self.rad), "", "Gradi");
        item(o, 4, on(self.rad), "", "Radianti");
        menu(o, "Memoria");
        item(o, 10, 0, "Ctrl M", "Aggiungi (M+)");
        item(o, 11, 0, "Ctrl Maiusc M", "Togli (M−)");
        item(o, 12, self.mem.is_zero() as u8, "Ctrl R", "Richiama (MR)");
        item(o, 13, self.mem.is_zero() as u8, "", "Azzera (MC)");
        menu(o, "Cronologia");
        item(o, 20, self.hist.is_empty() as u8, "Ctrl L", "Cancella la cronologia");
        menu(o, "Numeri");
        item(o, 30, on(self.group), "", "Punto delle migliaia");
        o.push(3);
        for (i, t) in ["Decimali quanti servono", "2 decimali", "4 decimali", "6 decimali"].into_iter().enumerate() {
            item(o, 31 + i as u16, on(self.dec == [0, 2, 4, 6][i]), "", t);
        }
        verb(o, 40, self.undo.is_empty() as u8, 0, "Ctrl Z", "Annulla");
        verb(o, 41, self.redo.is_empty() as u8, 1, "Ctrl Maiusc Z", "Ripeti");
        o.push(4);
        put_str(o, &self.status());
        appunti(o, &self.copy());
    }
}
