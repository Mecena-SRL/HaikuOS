//! Le caselle di testo delle app a comandi (comando 12 e Cerca del titolo), tenute dal sistema: cursore in
//! mezzo, scelta, doppio clic, Copia e Incolla, Annulla, uguali in ogni app. Il cuore non lo sa: continua a
//! scrivere e cancellare solo in fondo, e il sistema gli manda i tasti che portano allo stesso testo.
use super::iso::{code, Decl};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::ui::TextField;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::K_TUTTO;

#[derive(Default)]
struct Casella {
    t: TextField,
    /// Quel che il cuore ha dichiarato l'ultima volta: testo, segnaposto, stato (bit 0 fuoco, 1 tutto scelto).
    detto: String,
    cosa: String,
    st: u8,
    /// Il testo prima dell'ultima modifica, finché il cuore non risponde, e da quando si aspetta.
    prima: Option<(String, usize)>,
    da: u32,
    /// La modifica costa più tasti: intanto si mostra già com'è dopo.
    lunga: bool,
}

/// Le caselle disegnate l'ultima volta, nell'ordine, e quella di Cerca.
#[derive(Default)]
pub struct Caselle {
    v: Vec<Casella>,
    n: usize,
    titolo: Casella,
    /// Millisecondi, se il cuore risponde più tardi (app isolata); 0 se risponde subito.
    pub ora: u32,
    /// Ci sono ancora tasti da mandare.
    pub coda: bool,
}

/// Quanto si aspetta il cuore prima di credere a quel che dichiara.
const ATTESA: u32 = 300;

impl Casella {
    /// Intera nella dichiarazione e su una riga: se no scrive il cuore, in fondo, come prima.
    fn nostra(&self) -> bool {
        self.detto.len() < 250 && !self.detto.contains(char::is_control)
    }
    fn aspetta(&self, ora: u32, coda: bool) -> bool {
        self.prima.is_some() && ora != 0 && (coda || ora.wrapping_sub(self.da) < ATTESA)
    }
    /// Il cuore dichiara `testo`: è quello atteso, o ha rifiutato o corretto la modifica, o è un altro.
    fn accorda(&mut self, testo: &str, st: u8, ora: u32, coda: bool) {
        if self.detto != testo {
            self.detto = testo.into();
        }
        if self.t.text == testo {
            self.prima = None;
        } else if !self.aspetta(ora, coda) {
            let in_fondo = self.t.cur >= self.t.text.chars().count();
            match self.prima.take() {
                Some((t, c)) => {
                    let c = if t == testo { c } else if in_fondo { usize::MAX } else { self.t.cur };
                    (self.t.text, self.t.cur) = (testo.into(), c.min(testo.chars().count()));
                }
                None => self.t.set(testo),
            }
            self.t.anc = None;
        }
        if st & 2 != 0 && self.st & 2 == 0 {
            self.t.tutto();
        } else if st & 3 == 0 {
            self.t.anc = None;
        }
        (self.st, self.t.fisso) = (st, st & 4 != 0);
    }
    /// Com'è adesso: finché si aspetta una lettera sola, quello che il cuore ha già.
    fn vista(&self) -> TextField {
        let mut t = self.t.clone();
        if t.text != self.detto && !self.lunga {
            t.text = self.detto.clone();
            (t.cur, t.anc) = (t.cur.min(t.text.chars().count()), None);
        }
        t
    }
    /// Il tasto è della casella? Le frecce ai capi e le cancellature nel vuoto restano all'app.
    fn sua(&self, k: Key, m: Mods) -> bool {
        let (n, c) = (self.t.text.chars().count(), self.t.cur);
        match k {
            Key::Char('a' | 'A') if m.cmd() => n > 0,
            Key::Char(_) => !m.cmd() && !m.alt,
            Key::Backspace | Key::Delete | Key::Home | Key::End => n > 0,
            Key::Left => m.shift && n > 0 || self.t.scelta().is_some() || c > 0,
            Key::Right => m.shift && n > 0 || self.t.scelta().is_some() || c < n,
            _ => false,
        }
    }
}

impl Caselle {
    /// Da chiamare prima e dopo il disegno dei comandi.
    pub fn inizio(&mut self) {
        self.n = 0;
    }
    pub fn fine(&mut self) {
        self.v.truncate(self.n);
    }
    pub fn disegna(&mut self, p: &mut Painter, r: Rect, st: u8, testo: &str, cosa: &str, th: &crate::theme::Theme) {
        if self.n == self.v.len() {
            self.v.push(Casella::default());
        }
        let c = &mut self.v[self.n];
        self.n += 1;
        if c.cosa != cosa {
            *c = Casella { cosa: cosa.into(), ..Default::default() };
        }
        c.accorda(testo, st, self.ora, self.coda);
        c.vista().campo(p, r, crate::lang::tr(cosa), false, st & 1 != 0, th);
    }
    pub fn campi(&mut self) -> Vec<&mut TextField> {
        self.v.iter_mut().filter(|c| c.nostra()).map(|c| &mut c.t).collect()
    }
    /// La casella di Cerca del titolo, per `App::cerca_mut` e `App::cerca`.
    pub fn titolo(&mut self, d: &Decl) -> Option<&mut TextField> {
        let c = d.cerca.as_ref()?;
        self.titolo.accorda(&c.1, c.0 as u8, self.ora, self.coda);
        self.titolo.t.filtri = !d.filtri.is_empty();
        self.titolo.nostra().then_some(&mut self.titolo.t)
    }
    pub fn casella(&self, d: &Decl) -> Option<(TextField, String)> {
        let c = d.cerca.as_ref()?;
        let t = if self.titolo.detto == c.1 { self.titolo.vista() } else { TextField::new(&c.1) };
        let t = TextField { filtri: !d.filtri.is_empty(), ..t };
        Some((t, c.2.clone()))
    }
    /// Il tempo dell'attesa è finito senza risposta: si ridisegna com'è davvero.
    pub fn scaduta(&self) -> bool {
        self.v.iter().chain([&self.titolo]).any(|c| c.prima.is_some() && !c.aspetta(self.ora, self.coda))
    }
    /// Il tasto alla casella che ha il fuoco: i tasti da mandare al cuore (nessuno se si muove solo il
    /// cursore), `None` se il tasto non è di nessuno.
    pub fn tasto(&mut self, d: &Decl, k: Key, m: Mods) -> Option<Vec<u32>> {
        let cerca = d.fuoco();
        if cerca {
            self.titolo(d);
        }
        let c = if cerca { Some(&mut self.titolo) } else { self.v.iter_mut().find(|c| c.st & 1 != 0) };
        let Some(c) = c.filter(|c| c.nostra() && c.sua(k, m)) else { return code(k, m).map(|c| [c].into()) };
        let prima = (c.t.text.clone(), c.t.cur);
        c.t.key(k, m);
        if c.t.text == prima.0 {
            return Some(Vec::new());
        }
        let comuni = prima.0.chars().zip(c.t.text.chars()).take_while(|(a, b)| a == b).count();
        let via = prima.0.chars().count() - comuni;
        // Da capo quando il cuore ha tutto scelto (il primo tasto cancella) o costa meno.
        let capo = via > 0 && (comuni == 0 || cerca) && via > 1 || c.st & 2 != 0;
        let mut o: Vec<u32> = if capo { [K_TUTTO].into() } else { core::iter::repeat_n(8, via).collect() };
        o.extend(c.t.text.chars().skip(if capo { 0 } else { comuni }).map(|c| c as u32));
        (c.prima, c.da, c.lunga) = (Some(prima), self.ora, o.len() > 1);
        Some(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un cuore com'è: scrive e cancella in fondo; accetta solo `si`.
    fn cuore(s: &mut String, k: Vec<u32>, si: fn(char) -> bool) {
        for k in k {
            match k {
                8 | K_TUTTO => haiku_testo::canc(s, k),
                _ => s.extend(char::from_u32(k).filter(|&c| si(c))),
            }
        }
    }

    #[test]
    fn il_cuore_arriva_allo_stesso_testo() {
        let (mut k, d, mut s) = (Caselle::default(), Decl::default(), String::from("Mario Rossi"));
        let giro = |k: &mut Caselle, s: &str| {
            k.v.resize_with(1, Default::default);
            k.v[0].accorda(s, 1, k.ora, k.coda);
        };
        giro(&mut k, &s);
        let (via, si) = (Mods::NONE, |_| true);
        for (t, m, dopo, cur) in [
            (Key::Char('!'), via, "Mario Rossi!", 12),
            (Key::Home, via, "Mario Rossi!", 0),
            (Key::Delete, via, "ario Rossi!", 0),
            (Key::Char('D'), via, "Dario Rossi!", 1),
            (Key::Right, Mods { ctrl: true, ..via }, "Dario Rossi!", 5),
            (Key::Char('o'), via, "Darioo Rossi!", 6),
            (Key::Backspace, via, "Dario Rossi!", 5),
            (Key::End, Mods { shift: true, ..via }, "Dario Rossi!", 12),
            (Key::Char('.'), via, "Dario.", 6),
            (Key::Char('a'), Mods { ctrl: true, ..via }, "Dario.", 6),
            (Key::Char('B'), via, "B", 1),
        ] {
            let v = k.tasto(&d, t, m).unwrap();
            cuore(&mut s, v, si);
            giro(&mut k, &s);
            assert_eq!((s.as_str(), k.v[0].t.text.as_str(), k.v[0].t.cur), (dopo, dopo, cur), "{t:?}");
        }
        // Nel vuoto e ai capi il tasto resta all'app.
        assert_eq!(k.tasto(&d, Key::Right, via), code(Key::Right, via).map(|c| [c].into()));
    }

    #[test]
    fn una_lettera_rifiutata_non_resta() {
        let (mut k, d, mut s) = (Caselle { ora: 1000, ..Default::default() }, Decl::default(), String::from("0730"));
        k.v.push(Casella::default());
        k.v[0].accorda(&s, 1, 1000, false);
        k.v[0].t.cur = 2;
        let v = k.tasto(&d, Key::Char('x'), Mods::NONE).unwrap();
        // L'app risponde dopo: intanto si vede il testo nuovo, poi quello vero col cursore dov'era.
        assert_eq!(k.v[0].vista().text, "07x30");
        cuore(&mut s, v, |c| c.is_ascii_digit());
        k.v[0].accorda(&s, 1, 1100, false);
        assert_eq!(k.v[0].t.text, "07x30");
        k.ora = 1400;
        assert!(k.scaduta());
        k.v[0].accorda(&s, 1, 1400, false);
        assert_eq!((k.v[0].t.text.as_str(), k.v[0].t.cur, k.scaduta()), ("0730", 2, false));
        // In fondo costa un tasto solo, e si aspetta senza mostrarla.
        k.v[0].t.cur = 4;
        assert_eq!(k.tasto(&d, Key::Char('x'), Mods::NONE).unwrap(), ['x' as u32]);
        assert_eq!(k.v[0].vista().text, "0730");
    }
}
