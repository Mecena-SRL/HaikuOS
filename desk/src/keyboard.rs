//! Tastiera virtuale: un solo motore per tre forme (PC, tablet, telefono).
//! I tasti sono dati (righe con larghezza relativa, in metà-unità); lo stato è
//! maiuscole/livello. Nessuna allocazione: posizioni in un array fisso.
use crate::geom::Rect;

/// Forma della tastiera: cambia righe e spaziatura, non il motore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    Desk,
    Tablet,
    Phone,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Letters,
    Symbols,
    /// Quelli che servono a chi programma, e a certe password.
    More,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Char(char),
    Shift,
    Del,
    Enter,
    Space,
    Layer(Layer),
    Hide,
    /// Spazio vuoto (rientro di riga): non risponde al tocco.
    Blank,
}

/// Effetto di un tasto premuto, da applicare al campo di testo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Out {
    Text(char),
    Del,
    Enter,
    Hide,
    Nothing,
}

/// Tasto: `w` è la larghezza in metà-unità (2 = una unità).
#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub w: u8,
    pub a: Action,
}

/// Tasto posizionato in pixel.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub r: Rect,
    pub a: Action,
}

/// Massimo numero di tasti in una forma.
pub const MAX_KEYS: usize = 80;

const fn k(w: u8, a: Action) -> Key {
    Key { w, a }
}
const fn c(ch: char) -> Key {
    Key { w: 2, a: Action::Char(ch) }
}

// Desktop e tablet: righe complete, come l'ISO italiana.
const NUM: &[Key] = &[
    c('1'), c('2'), c('3'), c('4'), c('5'), c('6'), c('7'), c('8'), c('9'), c('0'), c('\''), c('ì'), k(4, Action::Del),
];
const LET1: &[Key] = &[
    c('q'), c('w'), c('e'), c('r'), c('t'), c('y'), c('u'), c('i'), c('o'), c('p'), c('è'), c('+'),
];
const LET2: &[Key] = &[
    c('a'), c('s'), c('d'), c('f'), c('g'), c('h'), c('j'), c('k'), c('l'), c('ò'), c('à'), c('ù'), k(4, Action::Enter),
];
const LET3: &[Key] = &[
    k(3, Action::Shift), c('z'), c('x'), c('c'), c('v'), c('b'), c('n'), c('m'), c(','), c('.'), c('-'), k(3, Action::Shift),
];
const BOT: &[Key] = &[k(4, Action::Layer(Layer::Symbols)), k(16, Action::Space), k(4, Action::Hide)];

// Telefono: meno tasti per riga, accenti in una riga a parte.
const P1: &[Key] = &[c('q'), c('w'), c('e'), c('r'), c('t'), c('y'), c('u'), c('i'), c('o'), c('p')];
const P2: &[Key] = &[
    k(1, Action::Blank), c('a'), c('s'), c('d'), c('f'), c('g'), c('h'), c('j'), c('k'), c('l'), k(1, Action::Blank),
];
const P3: &[Key] = &[
    k(3, Action::Shift), c('z'), c('x'), c('c'), c('v'), c('b'), c('n'), c('m'), k(3, Action::Del),
];
const P4: &[Key] = &[c('è'), c('é'), c('à'), c('ò'), c('ù'), c('ì'), c('\'')];
const PBOT: &[Key] = &[
    k(3, Action::Layer(Layer::Symbols)), c(','), k(8, Action::Space), c('.'), k(3, Action::Enter),
];

// Simboli, comuni a tutte le forme.
const S1: &[Key] = &[c('1'), c('2'), c('3'), c('4'), c('5'), c('6'), c('7'), c('8'), c('9'), c('0')];
const S2: &[Key] = &[c('@'), c('#'), c('€'), c('&'), c('_'), c('-'), c('+'), c('('), c(')'), c('/')];
const S3: &[Key] = &[k(3, Action::Layer(Layer::More)), c('*'), c('"'), c('\''), c(':'), c(';'), c('!'), c('?'), c('%'), k(3, Action::Del)];
const SBOT: &[Key] = &[
    k(4, Action::Layer(Layer::Letters)), c(','), k(14, Action::Space), c('.'), k(4, Action::Enter),
];

const M1: &[Key] = &[c('['), c(']'), c('{'), c('}'), c('<'), c('>'), c('='), c('$'), c('£'), c('~')];
const M2: &[Key] = &[c('\\'), c('|'), c('^'), c('`'), c('°'), c('§'), c('«'), c('»'), c('“'), c('”')];
const M3: &[Key] = &[k(3, Action::Layer(Layer::Symbols)), c('…'), c('–'), c('•'), c('ç'), c('ñ'), c('¿'), c('¡'), k(3, Action::Del)];

const DESK_LET: &[&[Key]] = &[NUM, LET1, LET2, LET3, BOT];
const PHONE_LET: &[&[Key]] = &[P1, P2, P3, P4, PBOT];
const SYM: &[&[Key]] = &[S1, S2, S3, SBOT];
const MORE: &[&[Key]] = &[M1, M2, M3, SBOT];

#[derive(Clone, Copy, Debug)]
pub struct Keyboard {
    pub form: Form,
    pub layer: Layer,
    /// Maiuscola per una sola lettera.
    pub shift: bool,
    /// Blocco maiuscole (Maiusc premuto due volte).
    pub caps: bool,
}

impl Keyboard {
    pub const fn new(form: Form) -> Keyboard {
        Keyboard { form, layer: Layer::Letters, shift: false, caps: false }
    }

    /// Spaziatura fra tasti in pixel, per forma.
    pub const fn gap(&self) -> i32 {
        match self.form {
            Form::Desk => 4,
            Form::Tablet => 6,
            Form::Phone => 3,
        }
    }

    fn rows(&self) -> &'static [&'static [Key]] {
        match (self.layer, self.form) {
            (Layer::Symbols, _) => SYM,
            (Layer::More, _) => MORE,
            (Layer::Letters, Form::Phone) => PHONE_LET,
            (Layer::Letters, _) => DESK_LET,
        }
    }

    /// Dispone i tasti in `area`. Ogni riga riempie la larghezza. Ritorna quanti tasti.
    pub fn place(&self, area: Rect, out: &mut [Placed; MAX_KEYS]) -> usize {
        let g = self.gap();
        let rows = self.rows();
        let n = rows.len() as i32;
        let rh = (area.h - g * (n - 1)) / n;
        let mut i = 0;
        for (ri, row) in rows.iter().enumerate() {
            let tot: i32 = row.iter().map(|key| key.w as i32).sum();
            let y = area.y + ri as i32 * (rh + g);
            let mut acc = 0;
            for key in row.iter() {
                let x0 = area.x + acc * area.w / tot;
                acc += key.w as i32;
                let x1 = area.x + acc * area.w / tot;
                if i < MAX_KEYS {
                    out[i] = Placed { r: Rect::new(x0 + g / 2, y, x1 - x0 - g, rh), a: key.a };
                    i += 1;
                }
            }
        }
        i
    }

    /// Il tasto sotto il tocco (x, y), se c'è.
    pub fn hit(&self, area: Rect, x: i32, y: i32) -> Option<Action> {
        let mut out = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
        let n = self.place(area, &mut out);
        out[..n].iter().find(|p| p.a != Action::Blank && p.r.contains(x, y)).map(|p| p.a)
    }

    /// Scritta del tasto, nello stato attuale (maiuscole, livello).
    pub fn caption<'a>(&self, a: Action, buf: &'a mut [u8; 4]) -> &'a str {
        match a {
            Action::Char(ch) => {
                let ch = if self.shift || self.caps { upper(ch) } else { ch };
                ch.encode_utf8(buf)
            }
            Action::Shift => "^",
            Action::Del => "Canc",
            Action::Enter => "Invio",
            Action::Space | Action::Blank => "",
            Action::Layer(Layer::Symbols) => "123",
            Action::Layer(Layer::Letters) => "ABC",
            Action::Layer(Layer::More) => "#+=",
            Action::Hide => "v",
        }
    }

    /// Applica un tasto e dice cosa scrivere o fare nel campo di testo.
    pub fn press(&mut self, a: Action) -> Out {
        match a {
            Action::Char(ch) => {
                let up = self.shift || self.caps;
                self.shift = false;
                Out::Text(if up { upper(ch) } else { ch })
            }
            Action::Shift => {
                if self.caps {
                    self.caps = false;
                    self.shift = false;
                } else if self.shift {
                    self.caps = true;
                    self.shift = false;
                } else {
                    self.shift = true;
                }
                Out::Nothing
            }
            Action::Del => Out::Del,
            Action::Enter => Out::Enter,
            Action::Space => Out::Text(' '),
            Action::Layer(l) => {
                self.layer = l;
                Out::Nothing
            }
            Action::Hide => Out::Hide,
            Action::Blank => Out::Nothing,
        }
    }
}

/// Maiuscola per lettere latine, con le accentate italiane.
pub fn upper(ch: char) -> char {
    match ch {
        'è' => 'È',
        'é' => 'É',
        'à' => 'À',
        'ò' => 'Ò',
        'ù' => 'Ù',
        'ì' => 'Ì',
        _ => ch.to_ascii_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: [Rect; 3] = [Rect::new(0, 0, 1280, 300), Rect::new(0, 0, 1024, 400), Rect::new(0, 0, 480, 340)];

    fn kb(i: usize) -> Keyboard {
        Keyboard::new([Form::Desk, Form::Tablet, Form::Phone][i])
    }

    #[test]
    fn keys_stay_inside_area_and_do_not_overlap() {
        for i in 0..3 {
            let mut out = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
            let n = kb(i).place(AREA[i], &mut out);
            for (a, pa) in out[..n].iter().enumerate() {
                let r = pa.r;
                assert!(r.x >= 0 && r.y >= 0 && r.r() <= AREA[i].r() && r.b() <= AREA[i].b(), "fuori area");
                for pb in &out[a + 1..n] {
                    let s = pb.r;
                    let overlap = r.x < s.r() && s.x < r.r() && r.y < s.b() && s.y < r.b();
                    assert!(!overlap, "tasti sovrapposti");
                }
            }
        }
    }

    #[test]
    fn phone_targets_are_at_least_40px() {
        // Da verificare sull'hardware: obiettivo 44-48 px per lato.
        let mut out = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
        let n = kb(2).place(AREA[2], &mut out);
        for p in out[..n].iter().filter(|p| p.a != Action::Blank) {
            assert!(p.r.w >= 40 && p.r.h >= 40, "bersaglio troppo piccolo: {:?}", p.r);
        }
    }

    #[test]
    fn hit_finds_the_key_under_the_finger() {
        let k = kb(2);
        let mut out = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
        let n = k.place(AREA[2], &mut out);
        let q = out[..n].iter().find(|p| p.a == Action::Char('q')).unwrap();
        assert_eq!(k.hit(AREA[2], q.r.cx(), q.r.cy()), Some(Action::Char('q')));
        assert_eq!(k.hit(AREA[2], -1, -1), None);
    }

    #[test]
    fn shift_once_then_back_to_lowercase() {
        let mut k = kb(2);
        k.press(Action::Shift);
        assert_eq!(k.press(Action::Char('a')), Out::Text('A'));
        assert_eq!(k.press(Action::Char('a')), Out::Text('a'));
    }

    #[test]
    fn double_shift_locks_caps() {
        let mut k = kb(0);
        k.press(Action::Shift);
        k.press(Action::Shift);
        assert_eq!(k.press(Action::Char('è')), Out::Text('È'));
        assert_eq!(k.press(Action::Char('o')), Out::Text('O'));
        k.press(Action::Shift);
        assert_eq!(k.press(Action::Char('o')), Out::Text('o'));
    }

    #[test]
    fn italian_accents_and_symbols_layer() {
        let mut k = kb(1);
        assert_eq!(k.press(Action::Char('à')), Out::Text('à'));
        assert_eq!(k.press(Action::Layer(Layer::Symbols)), Out::Nothing);
        assert_eq!(k.press(Action::Char('€')), Out::Text('€'));
        assert_eq!(k.press(Action::Del), Out::Del);
    }

    /// Ogni carattere ASCII che si vede ha un tasto: se no certe password non si scrivono col dito.
    #[test]
    fn tutto_ascii_si_scrive() {
        for i in 0..3 {
            let mut all = alloc::string::String::new();
            for layer in [Layer::Letters, Layer::Symbols, Layer::More] {
                let k = Keyboard { layer, ..kb(i) };
                let mut out = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
                let n = k.place(AREA[i], &mut out);
                for p in &out[..n] {
                    if let Action::Char(c) = p.a {
                        all.push(c);
                        all.push(upper(c));
                    }
                }
            }
            let manca: alloc::string::String = ('!'..='~').filter(|c| !all.contains(*c)).collect();
            assert_eq!(manca, "", "forma {i}");
        }
    }
}
