//! Le caselle di testo delle app a comandi (comando 12 e Cerca del titolo), tenute dal sistema: cursore in
//! mezzo, scelta, doppio clic, Copia e Incolla, Annulla, uguali in ogni app. Il cuore non lo sa: continua a
//! scrivere e cancellare solo in fondo, e il sistema gli manda i tasti che portano allo stesso testo.
use super::iso::{code, Decl};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::ui::{TextField, SCRITTO};
use alloc::string::String;
use alloc::vec::Vec;
use haiku_testo::draw::{T_MANDA, T_NUDO, T_PERSONE};
use haiku_testo::{K_SHIFT, K_SYS, K_TUTTO, SYS_TESTO, SYS_VIA};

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
    /// Testo a più righe (comando 17): quel che il cuore avrà finiti i tasti, e dov'è il suo punto se si sa.
    dato: String,
    punto: Option<usize>,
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
    /// Le righe che scorrono di lato (comando 18).
    pub righe: crate::anteprima::Righe,
}

/// Quanto si aspetta il cuore prima di credere a quel che dichiara.
const ATTESA: u32 = 300;

impl Casella {
    /// Intera nella dichiarazione e su una riga: se no scrive il cuore, in fondo, come prima.
    fn nostra(&self) -> bool {
        self.t.righe || self.detto.len() < 250 && !self.detto.contains(char::is_control)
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
            (self.t.anc, self.punto) = (None, None);
            if self.t.righe {
                self.dato = testo.into();
            }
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
            Key::Enter if m.alt => self.t.righe,
            Key::Enter => self.t.righe && !m.cmd() && (m.shift || self.t.modo & T_MANDA == 0),
            Key::Up | Key::Down | Key::PgUp | Key::PgDn => self.t.righe && n > 0,
            Key::Backspace | Key::Delete | Key::Home | Key::End => n > 0,
            Key::Left => m.shift && n > 0 || self.t.scelta().is_some() || c > 0,
            Key::Right => m.shift && n > 0 || self.t.scelta().is_some() || c < n,
            _ => false,
        }
    }
    /// I tasti che portano il cuore dal testo che ha a quello di adesso: il punto, quante lettere togliere
    /// prima di lì, le lettere nuove (`haiku_testo::scrivi`).
    fn manda(&mut self, ora: u32) -> Vec<u32> {
        let (a, b): (Vec<char>, Vec<char>) = (self.dato.chars().collect(), self.t.text.chars().collect());
        let s = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let f = a[s..].iter().rev().zip(b[s..].iter().rev()).take_while(|(x, y)| x == y).count();
        let (punto, via) = (a.len() - f, a.len() - f - s);
        let nuove = &b[s..b.len() - f];
        if via == 0 && nuove.is_empty() {
            return Vec::new();
        }
        let mut o = Vec::with_capacity(nuove.len() + 2);
        if self.punto != Some(punto) {
            o.push(K_SYS | SYS_TESTO | punto as u32);
        }
        match via {
            0 => {}
            1 => o.push(8),
            n => o.push(K_SYS | SYS_TESTO | SYS_VIA | n as u32),
        }
        let capo = if self.t.modo & T_MANDA != 0 { K_SHIFT | 13 } else { 13 };
        o.extend(nuove.iter().map(|&c| if c == '\n' { capo } else { c as u32 }));
        let prima = core::mem::replace(&mut self.dato, self.t.text.clone());
        (self.punto, self.prima, self.da, self.lunga) = (Some(b.len() - f), Some((prima, self.t.cur)), ora, true);
        o
    }
}

impl Caselle {
    /// C'è una casella nel foglio: le lettere sono sue.
    pub fn nel_foglio(&self) -> bool {
        self.n > 0
    }
    /// Da chiamare prima e dopo il disegno dei comandi.
    pub fn inizio(&mut self) {
        self.n = 0;
        self.righe.inizio();
    }
    pub fn fine(&mut self) {
        self.v.truncate(self.n);
    }
    pub fn disegna(&mut self, p: &mut Painter, r: Rect, st: u8, testo: &str, cosa: &str, th: &crate::theme::Theme) {
        self.prossima(false, st, testo, cosa).campo(p, r, crate::lang::tr(cosa), false, st & 1 != 0, th);
    }
    /// Il testo a più righe (comando 17).
    pub fn riquadro(&mut self, p: &mut Painter, r: Rect, st: u8, testo: &str, cosa: &str, th: &crate::theme::Theme) {
        self.prossima(true, st, testo, cosa).riquadro(p, r, crate::lang::tr(cosa), st & 1 != 0, th);
    }
    fn prossima(&mut self, righe: bool, st: u8, testo: &str, cosa: &str) -> TextField {
        if self.n == self.v.len() {
            self.v.push(Casella::default());
        }
        let c = &mut self.v[self.n];
        self.n += 1;
        if c.cosa != cosa || c.t.righe != righe {
            *c = Casella { cosa: cosa.into(), ..Default::default() };
            c.t.righe = righe;
        }
        c.t.modo = st & (T_NUDO | T_MANDA);
        c.t.persone = !righe && st & T_PERSONE != 0;
        c.accorda(testo, st, self.ora, self.coda);
        c.vista()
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
        let Some(c) = c.filter(|c| c.nostra() && c.sua(k, m)) else { return code(k, m).filter(|&c| c != 0).map(|c| [c].into()) };
        if c.t.righe {
            if k == Key::Enter && m.alt {
                c.t.correggi();
            } else if k != SCRITTO {
                c.t.key(k, m);
            }
            return Some(c.manda(self.ora));
        }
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
    fn il_testo_a_piu_righe_arriva_uguale() {
        let (mut k, d, mut s, mut p) = (Caselle::default(), Decl::default(), String::from("> ciao è\n\nsì"), usize::MAX);
        k.v.push(Casella::default());
        k.v[0].t.righe = true;
        k.v[0].accorda(&s, 1, 0, false);
        let (via, ctrl, su) = (Mods::NONE, Mods { ctrl: true, ..Mods::NONE }, Mods { shift: true, ..Mods::NONE });
        let tasti = [(Key::Char('a'), via), (Key::Char('è'), via), (Key::Char(' '), via), (Key::Enter, via), (Key::Backspace, via), (Key::Delete, via), (Key::Backspace, ctrl), (Key::Left, via), (Key::Left, su), (Key::Right, via), (Key::Left, ctrl), (Key::Right, Mods { shift: true, ..ctrl }), (SCRITTO, via)];
        let mut caso = 7u32;
        for giro in 0..4000 {
            caso = caso.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let (t, m) = tasti[(caso >> 16) as usize % tasti.len()];
            if t == SCRITTO {
                k.v[0].t.incolla("una\ndue");
            }
            for c in k.tasto(&d, t, m).unwrap() {
                haiku_testo::scrivi(&mut s, &mut p, c);
            }
            assert_eq!(s, k.v[0].t.text, "{giro} {t:?}");
            k.v[0].accorda(&s, 1, 0, false);
            // Ogni tanto il cuore cambia da sé.
            if giro % 97 == 0 {
                (s, p) = (String::from("nuovo\ntesto"), usize::MAX);
                k.v[0].accorda(&s, 1, 0, false);
            }
        }
    }

    #[test]
    fn alt_invio_corregge_nel_riquadro() {
        let (mut k, d, mut s, mut p) = (Caselle::default(), Decl::default(), String::from("perche no"), usize::MAX);
        k.v.push(Casella::default());
        k.v[0].t.righe = true;
        k.v[0].accorda(&s, 1, 0, false);
        for c in k.tasto(&d, Key::Enter, Mods { alt: true, ..Mods::NONE }).unwrap() {
            haiku_testo::scrivi(&mut s, &mut p, c);
        }
        assert_eq!((s.as_str(), k.v[0].t.cur), ("perché no", 9));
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
