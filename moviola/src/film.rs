//! Il film. Ogni cosa (sequenza, traccia, ripresa, pezzo, passaggio, segno, effetto) ha un numero che non cambia mai e si
//! scrive in una riga: `pezzo 41<tab>traccia=7<tab>a=0…`. Si scrivono solo i campi diversi da quelli di partenza; quelli che
//! non si conoscono si tengono e si riscrivono.
//!
//! Chi cambia il film passa da `metti`, `cambia` e `togli`: il film si ricorda com'era, e `gesto` dà le sole righe cambiate,
//! in avanti e all'indietro.
use crate::tempo::{Cadenza, Tempo};
use crate::valori::{Mappa, Valori};
use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Write;

/// Il numero di una cosa. 0 = nessuna.
pub type Id = u32;

/// Un valore che sta in un campo di una riga.
pub trait Campo: Sized {
    fn scrivi(&self, o: &mut String);
    fn leggi(s: &str) -> Option<Self>;
}

macro_rules! interi {
    ($($t:ty)*) => { $(impl Campo for $t {
        fn scrivi(&self, o: &mut String) { let _ = write!(o, "{self}"); }
        fn leggi(s: &str) -> Option<Self> { s.parse().ok() }
    })* };
}
interi!(u8 u32 i32 i64 u64);

impl Campo for f32 {
    fn scrivi(&self, o: &mut String) {
        let _ = write!(o, "{self}");
    }
    fn leggi(s: &str) -> Option<Self> {
        s.parse().ok().filter(|v: &f32| v.is_finite())
    }
}
impl Campo for bool {
    fn scrivi(&self, o: &mut String) {
        o.push(if *self { '1' } else { '0' });
    }
    fn leggi(s: &str) -> Option<Self> {
        Some(s == "1")
    }
}
impl Campo for Cadenza {
    fn scrivi(&self, o: &mut String) {
        let _ = write!(o, "{}/{}", self.n, self.d);
    }
    fn leggi(s: &str) -> Option<Self> {
        let (n, d) = s.split_once('/')?;
        let c = Cadenza { n: n.parse().ok()?, d: d.parse().ok()? };
        ((1..=1_000_000).contains(&c.n) && (1..=1001).contains(&c.d)).then_some(c)
    }
}
impl Campo for String {
    fn scrivi(&self, o: &mut String) {
        for c in self.chars() {
            match c {
                '\\' => o.push_str("\\\\"),
                '\t' => o.push_str("\\t"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                c => o.push(c),
            }
        }
    }
    fn leggi(s: &str) -> Option<Self> {
        let (mut o, mut c) = (String::with_capacity(s.len()), s.chars());
        while let Some(x) = c.next() {
            o.push(match x {
                '\\' => match c.next()? {
                    't' => '\t',
                    'n' => '\n',
                    'r' => '\r',
                    y => y,
                },
                x => x,
            });
        }
        Some(o)
    }
}

/// Una specie di cosa: si prende e si cambia dal film col suo tipo.
pub trait Tipo: Default + PartialEq {
    fn da(c: &Cosa) -> Option<&Self>;
    fn da_mut(c: &mut Cosa) -> Option<&mut Self>;
    fn in_cosa(self) -> Cosa;
}

macro_rules! cose {
    ($( $(#[$doc:meta])* $Nome:ident $parola:literal { $( $(#[$fd:meta])* $campo:ident: $T:ty, )* } )*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub enum Cosa {
            $( $Nome($Nome), )*
            /// Di una versione più nuova: la riga com'è, senza il numero.
            Ignota(String),
        }
        $(
            $(#[$doc])*
            #[derive(Clone, Debug, Default, PartialEq)]
            pub struct $Nome {
                $( $(#[$fd])* pub $campo: $T, )*
                /// Campi di una versione più nuova o di un altro programma.
                pub altro: Vec<(String, String)>,
            }
            impl Tipo for $Nome {
                fn da(c: &Cosa) -> Option<&Self> { match c { Cosa::$Nome(x) => Some(x), _ => None } }
                fn da_mut(c: &mut Cosa) -> Option<&mut Self> { match c { Cosa::$Nome(x) => Some(x), _ => None } }
                fn in_cosa(self) -> Cosa { Cosa::$Nome(self) }
            }
        )*
        impl Cosa {
            /// La riga, senza a capo.
            pub fn riga(&self, id: Id) -> String {
                let mut o = String::new();
                match self {
                    $( Cosa::$Nome(x) => {
                        let _ = write!(o, "{} {id}", $parola);
                        let zero = $Nome::default();
                        $( if x.$campo != zero.$campo {
                            o.push_str(concat!("\t", stringify!($campo), "="));
                            x.$campo.scrivi(&mut o);
                        } )*
                        for (k, v) in &x.altro {
                            let _ = write!(o, "\t{k}=");
                            v.scrivi(&mut o);
                        }
                    } )*
                    Cosa::Ignota(s) => {
                        let (p, r) = s.split_once('\t').map_or((s.as_str(), None), |(p, r)| (p, Some(r)));
                        let _ = write!(o, "{p} {id}");
                        if let Some(r) = r {
                            let _ = write!(o, "\t{r}");
                        }
                    }
                }
                o
            }
            pub fn leggi(riga: &str) -> Option<(Id, Cosa)> {
                let (capo, resto) = riga.split_once('\t').map_or((riga, None), |(a, b)| (a, Some(b)));
                let (parola, id) = capo.split_once(' ')?;
                let id: Id = id.parse().ok()?;
                let campi = resto.into_iter().flat_map(|r| r.split('\t')).filter_map(|c| c.split_once('='));
                Some((id, match parola {
                    $( $parola => {
                        let mut x = $Nome::default();
                        for (k, v) in campi {
                            match k {
                                $( stringify!($campo) => if let Some(v) = <$T as Campo>::leggi(v) { x.$campo = v; }, )*
                                _ => x.altro.push((k.to_string(), String::leggi(v).unwrap_or_default())),
                            }
                        }
                        Cosa::$Nome(x)
                    } )*
                    _ => {
                        let mut s = parola.to_string();
                        if let Some(r) = resto {
                            s.push('\t');
                            s.push_str(r);
                        }
                        Cosa::Ignota(s)
                    }
                }))
            }
        }
    };
}

cose! {
    /// Il film intero: ce n'è uno, col numero 1.
    Titolo "film" {
        nome: String,
        /// La sequenza che si sta montando.
        serie: Id,
    }
    /// Una sequenza (timeline). Un pezzo può contenerne un'altra.
    Serie "serie" {
        nome: String,
        fps: Cadenza,
        larga: u32,
        alta: u32,
        hz: u32,
        /// Il timecode del primo fotogramma.
        tc: Tempo,
        /// Il timecode salta dei numeri (29,97 e 59,94).
        df: bool,
        /// Come si leggono i colori: `709`, `2020-pq`, `p3`…; vuoto = 709.
        spazio: String,
        /// Più camere insieme: ogni traccia è una camera, e il pezzo che la usa dice quale (`Pezzo::camera`).
        camere: bool,
    }
    Traccia "traccia" {
        serie: Id,
        /// `v` immagini, `a` suono, `t` sottotitoli.
        specie: String,
        /// Dal basso: le immagini più alte coprono, i suoni più alti stanno sotto.
        posto: i32,
        nome: String,
        colore: String,
        /// Quella su cui si monta: in «Spinge» si chiude da sola, e le altre la seguono.
        prima: bool,
        /// Non segue la prima (la musica).
        ferma: bool,
        muta: bool,
        sola: bool,
        chiusa: bool,
        /// Volume e pan; i loro punti stanno sul tempo della sequenza.
        valori: Valori,
    }
    /// Una cartella del materiale.
    Raccolta "raccolta" { nome: String, dentro: Id, colore: String, }
    /// Una ripresa, un suono o un'immagine: il file sta fuori, qui c'è come ritrovarlo. Senza `file` manca ancora.
    Ripresa "ripresa" {
        nome: String,
        file: String,
        /// È una parte di un'altra ripresa, che comincia a `da`.
        madre: Id,
        da: Tempo,
        /// Byte del file e impronta del suo inizio, della sua metà e della sua fine: per ritrovarlo se si sposta.
        byte: u64,
        impronta: u64,
        /// 0 = un'immagine ferma.
        lunga: Tempo,
        fps: Cadenza,
        /// 0 = solo suono.
        larga: u32,
        alta: u32,
        canali: u32,
        hz: u32,
        tc: Tempo,
        bobina: String,
        scena: String,
        ciak: String,
        nota: String,
        colore: String,
        stelle: u8,
        raccolta: Id,
    }
    /// Un pezzo di ripresa su una traccia. Immagine e suono sono due pezzi con lo stesso `lega`.
    Pezzo "pezzo" {
        traccia: Id,
        a: Tempo,
        lungo: Tempo,
        /// Ripresa o sequenza; 0 = lo fa Moviola (`genera`).
        fonte: Id,
        /// Da dove comincia, nel tempo della ripresa prima della velocità.
        da: Tempo,
        velocita: Mappa,
        /// Quando `fonte` è una sequenza a più camere: la traccia che si vede o si sente.
        camera: Id,
        /// Un'altra scelta per quel pezzo: non si vede e non occupa posto, sta pronta.
        alternativa: Id,
        /// Se non viene da un file: `nero`, `colore`, `barre`, `titolo`, `velo` (i suoi effetti valgono per ciò che ha sotto)…
        genera: String,
        testo: String,
        /// Com'è fatto ciò che genera, una riga `nome=valore` per ognuno.
        dati: String,
        nome: String,
        colore: String,
        spento: bool,
        lega: Id,
        gruppo: Id,
        /// I canali della ripresa che suonano (`1,2`); vuoto = tutti.
        canali: String,
        /// Quanto ci mette ad apparire e a sparire (o a entrare e a uscire, se è un suono).
        entra: Tempo,
        esce: Tempo,
        /// La forma: 0 = dritta, 1 = parte forte, −1 = parte piano.
        entra_come: f32,
        esce_come: f32,
        /// Come si fonde con ciò che ha sotto (`FUSIONI`); vuoto = normale.
        fonde: String,
        /// 0 = entra tutta, 1 = riempie, 2 = grande com'è.
        adatta: u8,
        valori: Valori,
    }
    /// Un passaggio sul taglio fra due pezzi; con uno solo, il suo inizio o la sua fine.
    Passaggio "passaggio" {
        /// Chi esce e chi entra.
        esce: Id,
        entra: Id,
        /// Quanto dura prima e dopo il taglio.
        avanti: Tempo,
        dopo: Tempo,
        /// Uno di `PASSAGGI`, o il nome che aveva altrove.
        tipo: String,
        dati: String,
    }
    /// Un segno su una sequenza, un pezzo o una ripresa.
    Segno "segno" {
        su: Id,
        a: Tempo,
        lungo: Tempo,
        nome: String,
        nota: String,
        colore: String,
        chi: String,
        fatto: bool,
    }
    /// Un effetto su un pezzo, una traccia, una sequenza o una ripresa.
    ///
    /// Due sono uguali per tutti: `cdl` (`pendenza=r g b`, `spinta=r g b`, `potenza=r g b`, `sat=s`) e `lut` (`file=…`, `quanto=1`).
    Effetto "effetto" {
        su: Id,
        posto: i32,
        tipo: String,
        nome: String,
        spento: bool,
        /// Da quale programma viene, se Moviola non lo sa fare: resta com'è, e torna di là intero.
        sigillo: String,
        /// I suoi valori, una riga `nome=valore` per ognuno.
        dati: String,
    }
}

/// I passaggi di Moviola: dissolvenza, attraverso il nero, attraverso un colore, tendina, scorre, cresce.
pub const PASSAGGI: [&str; 6] = ["dissolvenza", "nero", "colore", "tendina", "scorre", "cresce"];
/// Le fusioni, nell'ordine e coi conti di PDF e W3C, più `somma`.
pub const FUSIONI: [&str; 16] = [
    "moltiplica", "scolora", "sovrapponi", "scurisci", "schiarisci", "scherma", "brucia", "intensa", "soffusa", "differenza", "esclusione", "tonalita",
    "saturazione", "colore", "luminosita", "somma",
];
/// I colori di tracce, pezzi, segni e cartelle.
pub const COLORI: [&str; 5] = ["lago", "salvia", "sabbia", "glicine", "ardesia"];

impl Pezzo {
    pub fn fine(&self) -> Tempo {
        self.a + self.lungo
    }
    /// Il tempo della ripresa che si vede (o si sente) quando la sequenza è a `t`.
    pub fn quando(&self, t: Tempo) -> Tempo {
        self.velocita.a(self.da + t - self.a)
    }
    /// Il tempo su cui stanno i punti dei suoi valori.
    pub fn dentro(&self, t: Tempo) -> Tempo {
        self.da + t - self.a
    }
}

/// Un gesto finito: le righe da applicare per farlo e per disfarlo (`+riga`, `-numero`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gesto {
    pub avanti: String,
    pub indietro: String,
}

#[derive(Clone, Debug, Default)]
pub struct Film {
    cose: BTreeMap<Id, Cosa>,
    /// Com'erano le cose toccate dal gesto in corso (`None` = non c'erano).
    prima: BTreeMap<Id, Option<Cosa>>,
    /// Il numero più alto mai dato: non si riusa nemmeno dopo un annulla.
    ultimo: Id,
    /// Cresce a ogni cambiamento: chi disegna sa se rifare i conti.
    pub versione: u64,
}

/// Il numero di `Titolo`.
pub const TITOLO: Id = 1;

impl Film {
    /// Un film nuovo: una sequenza con le immagini, il loro suono e la musica.
    pub fn nuovo(nome: &str, serie: Serie) -> Film {
        let mut f = Film::default();
        f.metti(Titolo { nome: nome.into(), ..Default::default() });
        let s = f.metti(serie);
        f.cambia::<Titolo>(TITOLO).unwrap().serie = s;
        for (specie, nome, colore, posto) in [("v", "Filmato", "lago", 0), ("a", "Presa diretta", "lago", 0), ("a", "Musica", "salvia", 1)] {
            let (prima, ferma) = (specie == "v", nome == "Musica");
            f.metti(Traccia { serie: s, specie: specie.into(), nome: nome.into(), colore: colore.into(), posto, prima, ferma, ..Default::default() });
        }
        f
    }

    pub fn cosa(&self, id: Id) -> Option<&Cosa> {
        self.cose.get(&id)
    }
    pub fn get<T: Tipo>(&self, id: Id) -> Option<&T> {
        self.cose.get(&id).and_then(T::da)
    }
    pub fn tutti<'a, T: Tipo + 'a>(&'a self) -> impl Iterator<Item = (Id, &'a T)> {
        self.cose.iter().filter_map(|(i, c)| T::da(c).map(|x| (*i, x)))
    }
    pub fn titolo(&self) -> Titolo {
        self.get::<Titolo>(TITOLO).cloned().unwrap_or_default()
    }
    /// I pezzi di una traccia, in ordine.
    pub fn fila(&self, traccia: Id) -> Vec<(Id, &Pezzo)> {
        let mut v: Vec<_> = self.tutti::<Pezzo>().filter(|(_, p)| p.traccia == traccia && p.alternativa == 0).collect();
        v.sort_by_key(|(i, p)| (p.a, *i));
        v
    }
    /// Le tracce di una sequenza: prima le immagini, dalla più alta, poi i suoni dall'alto in basso, poi i sottotitoli.
    pub fn tracce(&self, serie: Id) -> Vec<(Id, &Traccia)> {
        let mut v: Vec<_> = self.tutti::<Traccia>().filter(|(_, t)| t.serie == serie).collect();
        v.sort_by_key(|(i, t)| match t.specie.as_str() {
            "v" => (0, -t.posto, *i),
            "a" => (1, t.posto, *i),
            _ => (2, t.posto, *i),
        });
        v
    }
    pub fn lunga(&self, serie: Id) -> Tempo {
        self.tutti::<Pezzo>().filter(|(_, p)| self.get::<Traccia>(p.traccia).is_some_and(|t| t.serie == serie)).map(|(_, p)| p.fine()).max().unwrap_or(0)
    }

    fn ricorda(&mut self, id: Id) {
        self.versione += 1;
        if !self.prima.contains_key(&id) {
            self.prima.insert(id, self.cose.get(&id).cloned());
        }
    }
    pub fn metti<T: Tipo>(&mut self, c: T) -> Id {
        self.ultimo += 1;
        self.ricorda(self.ultimo);
        self.cose.insert(self.ultimo, c.in_cosa());
        self.ultimo
    }
    pub fn cambia<T: Tipo>(&mut self, id: Id) -> Option<&mut T> {
        self.get::<T>(id)?;
        self.ricorda(id);
        self.cose.get_mut(&id).and_then(T::da_mut)
    }
    pub fn togli(&mut self, id: Id) {
        if self.cose.contains_key(&id) {
            self.ricorda(id);
            self.cose.remove(&id);
        }
    }

    /// Chiude il gesto in corso. `None` se tutto è com'era.
    pub fn gesto(&mut self) -> Option<Gesto> {
        let mut g = Gesto::default();
        let riga = |o: &mut String, id: Id, c: Option<&Cosa>| match c {
            Some(c) => {
                let _ = writeln!(o, "+{}", c.riga(id));
            }
            None => {
                let _ = writeln!(o, "-{id}");
            }
        };
        for (id, prima) in core::mem::take(&mut self.prima) {
            let ora = self.cose.get(&id);
            if ora != prima.as_ref() {
                riga(&mut g.avanti, id, ora);
                riga(&mut g.indietro, id, prima.as_ref());
            }
        }
        (!g.avanti.is_empty()).then_some(g)
    }
    /// Diventa un altro film (un progetto aperto), con un gesto che si annulla come gli altri.
    pub fn diventa(&mut self, f: Film) {
        let v: Vec<Id> = self.cose.keys().chain(f.cose.keys()).copied().collect();
        v.into_iter().for_each(|i| self.ricorda(i));
        self.ultimo = self.ultimo.max(f.ultimo);
        self.cose = f.cose;
    }
    /// Butta il gesto in corso: il film torna com'era quando è cominciato.
    pub fn disfa(&mut self) {
        for (id, c) in core::mem::take(&mut self.prima) {
            self.versione += 1;
            match c {
                Some(c) => self.cose.insert(id, c),
                None => self.cose.remove(&id),
            };
        }
    }

    /// Le righe che portano da questo film a `f`.
    pub fn verso(&self, f: &Film) -> String {
        let mut o = String::new();
        for (id, c) in &f.cose {
            if self.cose.get(id) != Some(c) {
                let _ = writeln!(o, "+{}", c.riga(*id));
            }
        }
        for id in self.cose.keys().filter(|i| !f.cose.contains_key(i)) {
            let _ = writeln!(o, "-{id}");
        }
        o
    }

    /// Le righe di un gesto, già finito: non se ne ricorda. Una riga che non si capisce si salta.
    pub fn applica(&mut self, corpo: &str) {
        self.versione += 1;
        for r in corpo.lines() {
            if let Some((id, c)) = r.strip_prefix('+').and_then(Cosa::leggi) {
                self.ultimo = self.ultimo.max(id);
                self.cose.insert(id, c);
            } else if let Some(id) = r.strip_prefix('-').and_then(|r| r.parse().ok()) {
                self.ultimo = self.ultimo.max(id);
                self.cose.remove(&id);
            } else if let Some(n) = r.strip_prefix('^').and_then(|r| r.parse().ok()) {
                self.ultimo = self.ultimo.max(n);
            }
        }
    }
    /// Il film intero, come un gesto che parte da niente.
    pub fn testo(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(o, "^{}", self.ultimo);
        for (id, c) in &self.cose {
            let _ = writeln!(o, "+{}", c.riga(*id));
        }
        o
    }
    pub fn da_testo(s: &str) -> Film {
        let mut f = Film::default();
        f.applica(s);
        f
    }
}

/// Lo stesso film: stesse cose, coi loro numeri.
impl PartialEq for Film {
    fn eq(&self, o: &Film) -> bool {
        self.cose == o.cose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{valori::Par, SECONDO};

    #[test]
    fn una_riga_va_e_torna() {
        let mut p = Pezzo { traccia: 7, a: 5 * SECONDO, lungo: SECONDO, nome: "Interno\tgiorno\\ \n«2»".into(), spento: true, ..Default::default() };
        p.valori.fissa(Par::Opacita, 0.25);
        p.velocita = Mappa::costante(1, 2);
        p.altro.push(("domani".into(), "a=b\tc".into()));
        let c = Cosa::Pezzo(p);
        let r = c.riga(41);
        assert!(!r.contains('\n'), "{r}");
        assert_eq!(Cosa::leggi(&r), Some((41, c)));
        // Una specie che non conosciamo resta com'è, a meno del numero.
        let x = "ologramma 9\tx=1\ty=due";
        let (id, c) = Cosa::leggi(x).unwrap();
        assert_eq!(c.riga(id), x);
        assert_eq!(Cosa::leggi("vuota 3").map(|(i, c)| c.riga(i)).as_deref(), Some("vuota 3"));
        assert!(Cosa::leggi("rotta").is_none());
    }

    #[test]
    fn un_gesto_si_fa_e_si_disfa() {
        let mut f = Film::nuovo("Prova", Serie { larga: 1920, alta: 1080, hz: 48000, ..Default::default() });
        f.gesto().unwrap();
        let zero = f.clone();
        let tr = f.tracce(f.titolo().serie)[0].0;
        let id = f.metti(Pezzo { traccia: tr, lungo: SECONDO, ..Default::default() });
        f.cambia::<Traccia>(tr).unwrap().nome = "Immagini".into();
        let g = f.gesto().unwrap();
        let uno = f.clone();
        f.applica(&g.indietro);
        assert_eq!(f, zero);
        // Il numero tolto non si riusa.
        assert!(f.metti(Pezzo::default()) > id);
        f.disfa();
        f.applica(&g.avanti);
        assert_eq!(f, uno);
        assert_eq!(Film::da_testo(&f.testo()), f);
        // Toccare senza cambiare non è un gesto.
        f.cambia::<Traccia>(tr).unwrap();
        assert!(f.gesto().is_none());
    }
}
