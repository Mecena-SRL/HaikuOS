//! I comandi: una tabella sola per tasti, menu e pulsanti, coi nomi e i tasti della prova. Un comando che non c'è ancora non si scrive qui.
use crate::{banco::TUTTE, Moviola, Uscita};
use alloc::{format, string::String, vec, vec::Vec};
use haiku_moviola::{
    film::{Cosa, Film, Id, Passaggio, Pezzo, Ripresa, Segno, Serie, Traccia},
    taglio::{Lato, Modo},
    tempo::{Tempo, SECONDO},
    valori::{Mappa, Par},
};

/// Nome per i pulsanti, che cosa fa, tasto.
pub const COMANDI: &[(&str, &str, &str)] = &[
    ("suona", "Riproduci o ferma", "Spazio"),
    ("indietro", "Va all'indietro", "J"),
    ("fermo", "Ferma", "K"),
    ("avanti", "Va più in fretta", "L"),
    ("dividi", "Dividi alla testina", "Ctrl+B"),
    ("elimina", "Elimina", "Canc"),
    ("vuoto", "Togli e lascia il vuoto", "Maiusc+Canc"),
    ("duplica", "Duplica", "Ctrl+D"),
    ("copia", "Copia", "Ctrl+C"),
    ("ritaglia", "Taglia e porta via", "Ctrl+X"),
    ("incolla", "Incolla", "Ctrl+V"),
    ("scegli", "Freccia", "A"),
    ("taglia", "Taglia", "T"),
    ("scivola", "Scivola dentro il pezzo", "Y"),
    ("aggancio", "Aggancio", "N"),
    ("unito", "Tieni insieme titoli e rumori", "U"),
    ("segnalibro", "Metti un segno", "M"),
    ("entrata", "Entrata qui", "I"),
    ("uscita", "Uscita qui", "O"),
    ("senza-segni", "Senza entrata e uscita", "Alt+X"),
    ("taglio-1", "Taglio: un fotogramma prima", ","),
    ("taglio+1", "Taglio: un fotogramma dopo", "."),
    ("taglio-10", "Taglio: dieci fotogrammi prima", "Maiusc+,"),
    ("taglio+10", "Taglio: dieci fotogrammi dopo", "Maiusc+."),
    ("taglioqui", "Porta il taglio alla testina", "E"),
    ("viaprima", "Via quello che c'è prima della testina", "Q"),
    ("viadopo", "Via quello che c'è dopo la testina", "W"),
    ("meno1", "Un fotogramma indietro", "←"),
    ("piu1", "Un fotogramma avanti", "→"),
    ("menosec", "Un secondo indietro", "Maiusc+←"),
    ("piusec", "Un secondo avanti", "Maiusc+→"),
    ("inizio", "Al taglio prima", "↑"),
    ("prossimo", "Al taglio dopo", "↓"),
    ("capo", "All'inizio", "Inizio"),
    ("coda", "Alla fine", "Fine"),
    ("annulla", "Annulla", "Ctrl+Z"),
    ("ripeti", "Ripeti", "Maiusc+Ctrl+Z"),
    ("zoom+", "Ingrandisci il tempo", "+"),
    ("zoom-", "Rimpicciolisci il tempo", "-"),
    ("tutto", "Tutto in vista", "Maiusc+Z"),
    ("tuttoscelto", "Scegli tutto", "Ctrl+A"),
    ("arr0", "Entra", "1"),
    ("arr1", "Copri", "2"),
    ("arr2", "Sopra", "3"),
    ("arr3", "In coda", "4"),
    ("arr4", "Al posto di", "5"),
    ("arr5", "A misura", "6"),
    ("ancora", "Come l'ultima volta", "Invio"),
    ("passaggio", "Un passaggio qui", "Ctrl+T"),
    ("titolo", "Un titolo qui", "Alt+T"),
    ("spento-c", "Accendi o spegni", "V"),
    ("raggruppa", "Raggruppa", "Alt+G"),
    ("sciogli", "Sciogli il gruppo", "Maiusc+Alt+G"),
    ("contrario", "Al contrario", ""),
    ("velmezza", "Velocità a metà", ""),
    ("veldoppia", "Velocità doppia", ""),
    ("vel1", "Velocità normale", ""),
    ("suono-1", "Volume: un decibel in meno", "Alt+↓"),
    ("suono+1", "Volume: un decibel in più", "Alt+↑"),
    ("modo0", "Moviola Semplice", "Ctrl+Alt+1"),
    ("modo1", "Moviola Avanzata", "Ctrl+Alt+2"),
    ("modo2", "Moviola Pro", "Ctrl+Alt+3"),
    ("importa", "Aggiungi filmati…", "Ctrl+I"),
    ("esporta", "Esporta il filmato…", "Ctrl+E"),
    ("salva", "Una copia del film…", "Ctrl+S"),
];

pub fn tasto_di(c: &str) -> &'static str {
    COMANDI.iter().find(|x| x.0 == c).map_or("", |x| x.2)
}
pub fn nome_di(c: &str) -> &'static str {
    COMANDI.iter().find(|x| x.0 == c).map_or("", |x| x.1)
}

/// Un'immagine ferma entra lunga così.
const FERMA: Tempo = 4 * SECONDO;
/// Quanto dura un passaggio appena messo.
const PASSA: Tempo = SECONDO;

impl Moviola {
    /// Un tasto premuto. Vero se era per Moviola.
    pub fn tasto(&mut self, tasto: &str) -> bool {
        if self.campo.is_some() {
            return self.tasto_nel_campo(tasto);
        }
        if tasto == "Esc" {
            self.lascia();
            return true;
        }
        if self.menu.is_some() {
            return true;
        }
        // Il «−» lungo e il tasto che cancella all'indietro valgono come i loro fratelli.
        let t = tasto.replace('−', "-").replace('⌫', "Canc");
        let Some(c) = COMANDI.iter().find(|c| c.2 == t && !t.is_empty()) else { return false };
        self.fai(c.0, 0);
        true
    }

    pub(crate) fn modo_taglio(&self) -> Modo {
        Modo { spinge: self.v.spinge, unito: self.v.unito }
    }
    pub(crate) fn serie(&self) -> Id {
        self.film.titolo().serie
    }
    pub(crate) fn fot(&self) -> Tempo {
        self.formato().fps.fot()
    }
    pub(crate) fn formato(&self) -> Serie {
        self.film.get::<Serie>(self.serie()).cloned().unwrap_or_default()
    }
    /// Un gesto intero: lo fa e lo scrive.
    pub(crate) fn gesto(&mut self, nome: &str, f: impl FnOnce(&mut Self)) {
        f(self);
        self.segna(nome);
    }
    /// Il pezzo di `traccia` sotto la testina.
    pub(crate) fn sotto(&self, traccia: Id, t: Tempo) -> Option<Id> {
        self.film.fila(traccia).iter().find(|(_, p)| p.a <= t && t < p.fine()).map(|x| x.0)
    }
    /// I pezzi su cui agisce un comando: quelli scelti, o quello del film sotto la testina.
    pub(crate) fn bersagli(&self) -> Vec<Id> {
        if !self.v.scelti.is_empty() {
            return self.v.scelti.clone();
        }
        self.sotto(self.film.prima(self.serie()), self.v.t).into_iter().collect()
    }
    /// Gli istanti dove un pezzo del film finisce o comincia.
    fn tagli(&self) -> Vec<Tempo> {
        let mut v: Vec<_> = self.film.fila(self.film.prima(self.serie())).iter().flat_map(|(_, p)| [p.a, p.fine()]).collect();
        v.sort();
        v.dedup();
        v
    }
    /// Il bordo scelto, o il taglio più vicino alla testina.
    fn bordo_scelto(&mut self) -> Option<(Id, Lato, bool)> {
        if self.v.taglio.is_none_or(|t| self.film.get::<Pezzo>(t.0).is_none()) {
            let fila = self.film.fila(self.film.prima(self.serie()));
            let i = fila.windows(2).map(|w| (w[1].0, w[1].1.a)).min_by_key(|x| (x.1 - self.v.t).abs())?;
            self.v.taglio = Some((i.0, Lato::Testa, true));
        }
        self.v.taglio
    }
    /// Dove sta un bordo.
    pub(crate) fn dove_sta(&self, (id, lato, _): (Id, Lato, bool)) -> Tempo {
        self.film.get::<Pezzo>(id).map_or(0, |p| if lato == Lato::Testa { p.a } else { p.fine() })
    }
    fn ritocca(&mut self, di: Tempo) {
        let Some((id, lato, due)) = self.bordo_scelto() else { return };
        let bordi = self.film.bordi(id, lato, self.v.unito, due);
        // Un lato solo in «Spinge» tira a sé il resto: il bordo resta dov'è e la testina con lui.
        self.film.tira(&bordi, di, self.modo_taglio());
        let t = self.dove_sta((id, lato, due));
        self.segna("Taglio");
        self.vai(t);
    }
    fn via(&mut self, lato: Lato) {
        let t = self.v.t;
        for id in self.bersagli() {
            let Some(p) = self.film.get::<Pezzo>(id).filter(|p| p.a < t && t < p.fine()) else { continue };
            let di = if lato == Lato::Testa { t - p.a } else { t - p.fine() };
            let a = p.a;
            let bordi = self.film.bordi(id, lato, true, false);
            self.film.tira(&bordi, di, self.modo_taglio());
            if lato == Lato::Testa && self.v.spinge {
                self.v.t = a;
            }
        }
        self.segna("Accorcia");
    }

    /// I pezzi per mettere un tratto di una ripresa nel film: l'immagine e il suo suono, legati.
    pub(crate) fn pezzi_di(&self, id: Id, tratto: Option<(Tempo, Tempo)>) -> Vec<Pezzo> {
        let Some(r) = self.film.get::<Ripresa>(id) else { return Vec::new() };
        let (s, fps) = (self.serie(), self.formato().fps);
        let (da, a) = tratto.unwrap_or((0, if r.lunga > 0 { r.lunga } else { FERMA }));
        let lungo = fps.posa(a - da + 1).max(fps.fot());
        let tracce = self.film.tracce(s);
        let suoni = tracce.iter().filter(|t| t.1.specie == "a");
        let mut v = Vec::new();
        if r.larga > 0 {
            v.push(Pezzo { traccia: self.film.prima(s), lungo, fonte: id, da, lega: 1, ..Default::default() });
        }
        if r.canali > 0 {
            // Un suono lungo senza immagine è musica: non segue i tagli.
            let musica = r.larga == 0 && r.lunga > 45 * SECONDO;
            let t = suoni.clone().find(|t| t.1.ferma == musica).or(suoni.clone().next()).map_or(0, |t| t.0);
            v.push(Pezzo { traccia: t, lungo, fonte: id, da, lega: if r.larga > 0 { 1 } else { 0 }, ..Default::default() });
        }
        v
    }
    /// Il primo filmato decide il quadro e la cadenza.
    pub(crate) fn adatta_serie(&mut self, r: Id) {
        let s = self.serie();
        let vuota = !self.film.tutti::<Pezzo>().any(|(_, p)| self.film.get::<Traccia>(p.traccia).is_some_and(|t| t.serie == s));
        if let (true, Some(r)) = (vuota, self.film.get::<Ripresa>(r).filter(|r| r.larga > 0 && r.lunga > 0).cloned()) {
            let x = self.film.cambia::<Serie>(s).unwrap();
            (x.fps, x.larga, x.alta) = (r.fps, r.larga, r.alta);
        }
    }
    /// Mette la ripresa scelta nel film: 0 entra, 1 copre, 2 sopra, 3 in coda, 4 al posto di quello scelto, 5 a misura.
    pub(crate) fn arriva(&mut self, come: i64) {
        let Some(r) = self.v.ripresa.filter(|r| self.film.get::<Ripresa>(*r).is_some()) else { return };
        self.adatta_serie(r);
        self.v.arrivo = come;
        let (s, mut modo) = (self.serie(), self.modo_taglio());
        let segni = self.v.segni.get(&r).copied().unwrap_or_default();
        let lunga = self.film.get::<Ripresa>(r).map_or(0, |r| r.lunga);
        let mut tratto = (segni != (None, None)).then(|| (segni.0.unwrap_or(0), segni.1.unwrap_or(lunga)));
        // Entrata e uscita del film dicono dove, e quanto.
        let (mut t, fine) = (self.v.entrata.unwrap_or(self.v.t), self.v.uscita);
        if let (Some(f), true) = (fine, lunga > 0 && come != 5) {
            let da = tratto.map_or(0, |x| x.0);
            if self.v.entrata.is_none() {
                t = (f - tratto.map_or(lunga, |x| x.1 - x.0)).max(0);
            }
            tratto = Some((da, (da + f - t).min(lunga)));
        }
        if come == 4 {
            return self.al_posto(r, tratto.map_or(0, |x| x.0));
        }
        let mut v = self.pezzi_di(r, tratto);
        let lungo = v.iter().map(|p| p.lungo).max().unwrap_or(0);
        match come {
            1 | 5 => modo.spinge = false,
            2 => {
                let (sopra, suono) = (self.film.libera(s, "Sopra", t, t + lungo, &[]), self.film.libera(s, "Suono", t, t + lungo, &[]));
                let prima = self.film.prima(s);
                v.iter_mut().for_each(|p| p.traccia = if p.traccia == prima { sopra } else { suono });
                modo.spinge = false;
            }
            3 => t = self.film.fila(self.film.prima(s)).last().map_or(0, |p| p.1.fine()),
            _ => modo.spinge = true,
        }
        if let (5, Some(a), Some(b)) = (come, self.v.entrata, fine) {
            let k = self.fot();
            for p in &mut v {
                // Da qui in poi il tempo del pezzo è un altro: si riscrive da dove comincia.
                let (per, su) = (p.lungo / k, ((b - a) / k).max(1));
                p.velocita = Mappa::costante(per, su);
                p.da = (p.da as i128 * su as i128 / per as i128) as Tempo;
                p.lungo = b - a;
            }
        }
        let solo_suono = v.iter().all(|p| self.film.get::<Traccia>(p.traccia).is_some_and(|t| t.specie == "a"));
        if solo_suono && come == 0 {
            modo.spinge = false;
        }
        let nati = self.film.inserisci(s, v, t, modo);
        self.v.scelti = nati.first().copied().into_iter().collect();
        let fine = self.film.get::<Pezzo>(self.v.scelti.first().copied().unwrap_or(0)).map(Pezzo::fine);
        self.segna(nome_di(["arr0", "arr1", "arr2", "arr3", "arr4", "arr5"][come.clamp(0, 5) as usize]));
        if let Some(f) = fine {
            self.vai(f);
        }
    }
    fn al_posto(&mut self, r: Id, da: Tempo) {
        let v = self.film.insieme(&self.bersagli());
        for i in v {
            if let Some(p) = self.film.cambia::<Pezzo>(i) {
                (p.fonte, p.da, p.velocita) = (r, da, Mappa::default());
            }
        }
        self.segna("Al posto di");
    }

    /// Una dissolvenza (o un altro passaggio) sul taglio scelto; se c'è già cambia tipo.
    pub(crate) fn passaggio(&mut self, tipo: &str) {
        let Some((id, lato, _)) = self.bordo_scelto() else { return };
        let Some((traccia, a, fine)) = self.film.get::<Pezzo>(id).map(|p| (p.traccia, p.a, p.fine())) else { return };
        let fila = self.film.fila(traccia);
        let vicino = fila.iter().find(|(_, p)| if lato == Lato::Testa { p.fine() == a } else { p.a == fine }).map_or(0, |x| x.0);
        let (esce, entra) = if lato == Lato::Testa { (vicino, id) } else { (id, vicino) };
        let gia = self.film.tutti::<Passaggio>().find(|(_, p)| p.esce == esce && p.entra == entra).map(|x| x.0);
        if let Some(p) = gia {
            self.film.cambia::<Passaggio>(p).unwrap().tipo = tipo.into();
            self.v.passa = Some(p);
        } else {
            // Mai più lungo della metà del pezzo più corto.
            let corto = [esce, entra].iter().filter_map(|i| self.film.get::<Pezzo>(*i)).map(|p| p.lungo).min().unwrap_or(0);
            let m = self.formato().fps.posa((PASSA / 2).min(corto / 2));
            let p = Passaggio { esce, entra, avanti: if esce != 0 { m } else { 0 }, dopo: if entra != 0 { m } else { 0 }, tipo: tipo.into(), ..Default::default() };
            self.v.passa = Some(self.film.metti(p));
        }
        self.v.scelti.clear();
        self.segna("Passaggio");
    }
    /// Un titolo di quattro secondi alla testina, pronto da scrivere.
    fn titolo(&mut self, n: i64) {
        let (s, t, (nome, dati)) = (self.serie(), self.v.t, Self::stile_titolo(n));
        let traccia = self.film.libera(s, "Titoli", t, t + FERMA, &[]);
        let id = self.film.metti(Pezzo { traccia, a: t, lungo: FERMA, genera: "titolo".into(), testo: nome.into(), dati: dati.into(), entra: SECONDO * 2 / 5, esce: SECONDO * 2 / 5, ..Default::default() });
        self.v.scelti = vec![id];
        self.segna("Titolo");
        self.vai(t + SECONDO);
        self.fai("scrivi", 0);
    }

    /// Cambia un valore a tutti i bersagli che lo hanno.
    fn velocita(&mut self, per: i64, su: i64, gira: bool) {
        let ids = self.film.insieme(&self.bersagli());
        let modo = self.v.spinge.then_some(self.modo_taglio());
        crate::aspetto::velocita(&mut self.film, &ids, per, su, gira, modo);
        self.segna("Velocità");
    }

    /// Quando si guarda una ripresa da sola, la testina e i segni sono i suoi. Vero se il comando era per lei.
    fn fai_ripresa(&mut self, c: &str) -> bool {
        let Some(s) = &self.spia else { return false };
        let (id, t, serie) = (s.ripresa, s.t, s.film.titolo().serie);
        let (f, lunga) = (s.film.get::<Serie>(serie).map_or(1, |x| x.fps.fot()), s.film.lunga(serie));
        let segni = self.v.segni.entry(id).or_default();
        match c {
            "suona" | "fermo" | "indietro" | "avanti" => return false,
            "meno1" => self.vai(t - f),
            "piu1" => self.vai(t + f),
            "menosec" => self.vai(t - SECONDO),
            "piusec" => self.vai(t + SECONDO),
            "inizio" | "capo" => self.vai(0),
            "prossimo" | "coda" => self.vai(lunga - f),
            "entrata" => *segni = (if segni.0 == Some(t) { None } else { Some(t) }, segni.1.filter(|x| *x > t)),
            "uscita" => *segni = (segni.0.filter(|x| *x < t), if segni.1 == Some(t + f) { None } else { Some(t + f) }),
            "senza-segni" => *segni = (None, None),
            // Ciò che riguarda il film torna a farlo vedere.
            _ if c.starts_with("arr") || matches!(c, "dividi" | "titolo" | "annulla" | "ripeti" | "incolla") => {
                self.ferma();
                self.spia = None;
                return false;
            }
            _ => return false,
        }
        if self.v.segni.get(&id) == Some(&(None, None)) {
            self.v.segni.remove(&id);
        }
        self.rifai = TUTTE;
        true
    }

    pub(crate) fn fai(&mut self, c: &str, n: i64) {
        if self.fai_ripresa(c) {
            return;
        }
        let (s, t, f) = (self.serie(), self.v.t, self.fot());
        match c {
            "suona" => self.suona_o_ferma(),
            "fermo" => self.ferma(),
            "indietro" | "avanti" => {
                let v = if c == "avanti" { 1 } else { -1 };
                let ora = self.suona.as_ref().map_or(0, |s| s.velo);
                self.va(if ora * v > 0 { (ora * 2).clamp(-8, 8) } else { v });
            }
            "dividi" => {
                let prima = self.film.prima(s);
                let taglia = |v: &Vec<Id>| v.iter().copied().filter(|i| self.film.get::<Pezzo>(*i).is_some_and(|p| p.a < t && t < p.fine())).collect::<Vec<_>>();
                let mut v = taglia(&self.v.scelti);
                if v.is_empty() {
                    v = self.sotto(prima, t).into_iter().collect();
                }
                let v = self.film.insieme(&v);
                self.gesto("Dividi", |m| drop(m.film.taglia(&v, t)));
            }
            "elimina" | "vuoto" => {
                if let Some(p) = self.v.passa.take() {
                    return self.gesto("Togli il passaggio", |m| m.film.togli(p));
                }
                if self.v.scelti.is_empty() {
                    if let (Some(a), Some(b)) = (self.v.entrata, self.v.uscita) {
                        (self.v.entrata, self.v.uscita) = (None, None);
                        self.v.t = a;
                        return self.gesto("Togli il tratto", |m| m.film.togli_tratto(s, a, b, c == "elimina"));
                    }
                }
                let v = self.film.insieme(&self.v.scelti);
                let modo = Modo { spinge: c == "elimina", ..self.modo_taglio() };
                self.gesto("Elimina", |m| m.film.elimina(&v, modo));
            }
            "copia" | "ritaglia" => {
                let v: Vec<Pezzo> = self.film.insieme(&self.v.scelti).iter().filter_map(|i| self.film.get::<Pezzo>(*i).cloned()).collect();
                let Some(a) = v.iter().map(|p| p.a).min() else { return };
                self.appunti = v.into_iter().map(|p| Pezzo { a: p.a - a, ..p }).collect();
                if c == "ritaglia" {
                    self.fai("elimina", 0);
                }
            }
            "incolla" | "duplica" => {
                let v = if c == "incolla" { self.appunti.clone() } else {
                    self.fai("copia", 0);
                    core::mem::take(&mut self.appunti)
                };
                let dove = if c == "incolla" { t } else { self.v.scelti.iter().filter_map(|i| self.film.get::<Pezzo>(*i)).map(Pezzo::fine).max().unwrap_or(t) };
                if v.is_empty() {
                    return;
                }
                let v = v.into_iter().map(|p| Pezzo { gruppo: 0, ..p }).collect();
                let modo = self.modo_taglio();
                self.gesto(if c == "incolla" { "Incolla" } else { "Duplica" }, |m| m.v.scelti = m.film.inserisci(s, v, dove, modo));
            }
            "scegli" | "taglia" | "scivola" => {
                self.v.attrezzo = ["scegli", "taglia", "scivola"].iter().position(|x| *x == c).unwrap() as u8;
            }
            "aggancio" => self.v.aggancio ^= true,
            "unito" => self.v.unito ^= true,
            "come-sposta" => self.v.spinge = n == 0,
            "segnalibro" => {
                let gia = self.film.tutti::<Segno>().find(|(_, x)| x.su == s && x.a == t).map(|x| x.0);
                self.gesto("Segno", |m| match gia {
                    Some(i) => m.film.togli(i),
                    None => drop(m.film.metti(Segno { su: s, a: t, nome: "Segno".into(), colore: "glicine".into(), ..Default::default() })),
                });
            }
            "entrata" => {
                self.v.entrata = if self.v.entrata == Some(t) { None } else { Some(t) };
                self.v.uscita = self.v.uscita.filter(|x| *x > t);
            }
            "uscita" => {
                self.v.uscita = if self.v.uscita == Some(t) || t == 0 { None } else { Some(t) };
                self.v.entrata = self.v.entrata.filter(|x| *x < t);
            }
            "senza-segni" => (self.v.entrata, self.v.uscita) = (None, None),
            "taglio-1" => self.ritocca(-f),
            "taglio+1" => self.ritocca(f),
            "taglio-10" => self.ritocca(-10 * f),
            "taglio+10" => self.ritocca(10 * f),
            "taglioqui" => {
                if let Some(b) = self.bordo_scelto() {
                    self.ritocca(t - self.dove_sta(b));
                }
            }
            "viaprima" => self.via(Lato::Testa),
            "viadopo" => self.via(Lato::Coda),
            "meno1" => self.vai(t - f),
            "piu1" => self.vai(t + f),
            "menosec" => self.vai(t - SECONDO),
            "piusec" => self.vai(t + SECONDO),
            "inizio" => self.vai(self.tagli().into_iter().rfind(|x| *x < t).unwrap_or(0)),
            "prossimo" => self.vai(self.tagli().into_iter().find(|x| *x > t).unwrap_or(self.film.lunga(s))),
            "capo" => self.vai(0),
            "coda" => self.vai(self.film.lunga(s)),
            "annulla" | "ripeti" => {
                self.ferma();
                let (ora, carta) = (self.data, &mut *self.carte[0]);
                let _ = if c == "annulla" { self.diario.annulla(&mut self.film, ora, carta) } else { self.diario.ripeti(&mut self.film, ora, carta) };
                self.dopo_un_gesto();
            }
            "zoom+" => self.ingrandisci(1.35, None),
            "zoom-" => self.ingrandisci(1.0 / 1.35, None),
            "tutto" => self.tutto_in_vista(),
            "tuttoscelto" => {
                let sue: Vec<Id> = self.film.tracce(s).iter().map(|t| t.0).collect();
                self.v.scelti = self.film.tutti::<Pezzo>().filter(|(_, p)| p.alternativa == 0 && sue.contains(&p.traccia)).map(|x| x.0).collect();
            }
            "arr" => self.arriva(n),
            "ancora" => self.arriva(self.v.arrivo),
            "arr0" | "arr1" | "arr2" | "arr3" | "arr4" | "arr5" => self.arriva(c.as_bytes()[3] as i64 - 48),
            "passaggio" => self.passaggio(haiku_moviola::film::PASSAGGI[n as usize]),
            "titolo" => self.titolo(n),
            "spento-c" => {
                let v = self.film.insieme(&self.bersagli());
                let su = v.iter().any(|i| self.film.get::<Pezzo>(*i).is_some_and(|p| p.spento));
                self.gesto(if su { "Accendi" } else { "Spegni" }, |m| v.iter().for_each(|i| m.film.cambia::<Pezzo>(*i).unwrap().spento = !su));
            }
            "raggruppa" | "sciogli" => {
                let v = self.film.insieme(&self.v.scelti);
                let g = if c == "raggruppa" { v.first().copied().unwrap_or(0) } else { 0 };
                self.gesto(nome_di(c), |m| v.iter().for_each(|i| m.film.cambia::<Pezzo>(*i).unwrap().gruppo = g));
            }
            "contrario" => self.velocita(1, 1, true),
            "velmezza" => self.velocita(1, 2, false),
            "veldoppia" => self.velocita(2, 1, false),
            "vel1" => self.velocita(1, 1, false),
            "suono-1" | "suono+1" => {
                let di = if c == "suono+1" { 1.0 } else { -1.0 };
                let v: Vec<Id> = self.film.insieme(&self.bersagli()).into_iter().filter(|i| self.suona_da_se(*i)).collect();
                self.gesto("Volume", |m| v.iter().for_each(|i| {
                    let p = m.film.cambia::<Pezzo>(*i).unwrap();
                    let ora = p.valori.a(Par::Volume, p.da);
                    p.valori.fissa(Par::Volume, (ora + di).clamp(-96.0, 12.0));
                }));
            }
            "modo0" | "modo1" | "modo2" => self.fai("modo", c.as_bytes()[4] as i64 - 48),
            "modo" => {
                self.v.modo = n as usize;
                self.v.scelti.truncate(1);
                self.ricalcola();
            }
            "veduta" => {
                self.v.veduta[self.v.modo] = n as usize;
                self.v.giu = 0;
            }
            "scheda-m" => (self.v.scheda_m, self.v.mat_giu) = (n as u8, 0),
            "scheda-a" => (self.v.scheda_a, self.v.asp_giu) = (n as u8, 0),
            "chiudi-gruppo" => self.v.chiusi ^= 1 << n,
            "importa" => self.uscite.push(Uscita::Scegli),
            "salva" => {
                let n = self.carte[0].lunga();
                let b = self.carte[0].leggi(0, n as usize);
                self.uscite.push(Uscita::Salva(format!("{}.moviola", self.film.titolo().nome), b));
            }
            "muta" | "sola" | "chiusa" => {
                let nome = ["Muta", "Sola", "Chiudi la traccia"][["muta", "sola", "chiusa"].iter().position(|x| *x == c).unwrap()];
                self.gesto(nome, |m| {
                    if let Some(t) = m.film.cambia::<Traccia>(n as Id) {
                        let x = match c { "muta" => &mut t.muta, "sola" => &mut t.sola, _ => &mut t.chiusa };
                        *x = !*x;
                    }
                });
            }
            _ => self.fai_altro(c, n),
        }
        self.rifai = TUTTE;
    }

    /// È un pezzo che si sente.
    pub(crate) fn suona_da_se(&self, id: Id) -> bool {
        self.film.get::<Pezzo>(id).and_then(|p| self.film.get::<Traccia>(p.traccia)).is_some_and(|t| t.specie == "a")
    }
    /// Esc: lascia prima il menu, poi il gesto, poi ciò che è scelto.
    fn lascia(&mut self) {
        if self.menu.take().is_none() && !self.molla() {
            self.v.scelti.clear();
            (self.v.passa, self.v.taglio) = (None, None);
            self.v.attrezzo = 0;
        }
        self.rifai = TUTTE;
    }
    /// Il nome con cui si parla di un pezzo.
    pub(crate) fn detto(&self, id: Id) -> String {
        detto(&self.film, id)
    }
}
pub(crate) fn detto(film: &Film, id: Id) -> String {
    let Some(p) = film.get::<Pezzo>(id) else { return String::new() };
    if !p.nome.is_empty() {
        return p.nome.clone();
    }
    match film.cosa(p.fonte) {
        Some(Cosa::Ripresa(r)) => r.nome.clone(),
        Some(Cosa::Serie(s)) => s.nome.clone(),
        _ if p.genera == "titolo" => p.testo.lines().next().unwrap_or("Titolo").into(),
        _ => match p.genera.as_str() { "nero" => "Nero", "colore" => "Colore", "barre" => "Barre", _ => "Pezzo" }.into(),
    }
}
