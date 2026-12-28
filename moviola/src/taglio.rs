//! I gesti del montaggio. Ognuno parte dal film com'è: chi trascina fa `film.disfa()` e lo rifà col valore nuovo.
//!
//! Due modi, gli stessi in ogni modalità. **Spinge**: sulla traccia su cui si monta ciò che viene dopo fa posto, e il buco che un
//! gesto aprirebbe si chiude. **Libero**: chi arriva copre, il resto sta fermo. In tutti e due ciò che è legato non si separa, e con
//! «Unito» le cose sulle altre tracce seguono il pezzo su cui cominciano, tranne sulle tracce ferme (la musica).
//!
//! I gesti toccano i pezzi che si dicono: per prendere anche i legati si passa da `Film::insieme` e `Film::bordi`.
use crate::{
    film::{Cosa, Effetto, Film, Id, Passaggio, Pezzo, Segno, Serie, Traccia},
    Tempo,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    vec::Vec,
};
use Lato::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modo {
    pub spinge: bool,
    pub unito: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lato {
    Testa,
    Coda,
}

/// Da dove in poi (nel film di prima), e di quanto si sposta ciò che comincia lì. In ordine di tempo.
type Tratti = Vec<(Tempo, Tempo)>;

fn di_quanto(t: &Tratti, a: Tempo) -> Tempo {
    t[..t.partition_point(|x| x.0 <= a)].last().map_or(0, |x| x.1)
}

/// Un pezzo, per quanto serve a sapere dove sta.
#[derive(Clone, Copy)]
struct Posto {
    id: Id,
    traccia: Id,
    a: Tempo,
    fine: Tempo,
    lega: Id,
    gruppo: Id,
}

impl Film {
    /// La traccia su cui si monta.
    pub fn prima(&self, serie: Id) -> Id {
        let t = self.tracce(serie);
        t.iter().find(|(_, t)| t.prima).or(t.iter().rfind(|(_, t)| t.specie == "v")).map_or(0, |t| t.0)
    }
    fn serie_di(&self, pezzo: Id) -> Option<Id> {
        Some(self.get::<Traccia>(self.get::<Pezzo>(pezzo)?.traccia)?.serie)
    }
    fn chiuso(&self, pezzo: Id) -> bool {
        self.get::<Pezzo>(pezzo).and_then(|p| self.get::<Traccia>(p.traccia)).is_none_or(|t| t.chiusa)
    }
    /// Tutti i pezzi di una sequenza, in ordine di tempo.
    fn posti(&self, serie: Id) -> Vec<Posto> {
        let sue: BTreeSet<Id> = self.tracce(serie).iter().map(|t| t.0).collect();
        let mut v: Vec<_> = self.tutti::<Pezzo>().filter(|(_, p)| p.alternativa == 0 && sue.contains(&p.traccia)).map(|(id, p)| Posto { id, traccia: p.traccia, a: p.a, fine: p.fine(), lega: p.lega, gruppo: p.gruppo }).collect();
        v.sort_by_key(|p| (p.a, p.id));
        v
    }
    /// Questi pezzi con ciò che va con loro: i legati e il gruppo. Senza quelli su una traccia chiusa.
    pub fn insieme(&self, ids: &[Id]) -> Vec<Id> {
        let mut v: BTreeSet<Id> = ids.iter().copied().collect();
        loop {
            let (quanti, di) = (v.len(), |f: fn(&Pezzo) -> Id| -> BTreeSet<Id> { v.iter().filter_map(|i| self.get(*i).map(f)).filter(|n| *n != 0).collect() });
            let (leghe, gruppi) = (di(|p| p.lega), di(|p| p.gruppo));
            v.extend(self.tutti::<Pezzo>().filter(|(_, p)| p.alternativa == 0 && (leghe.contains(&p.lega) || gruppi.contains(&p.gruppo))).map(|x| x.0));
            if v.len() == quanti {
                break;
            }
        }
        v.into_iter().filter(|i| !self.chiuso(*i)).collect()
    }
    /// Quanta ripresa resta prima e dopo un pezzo.
    pub fn resta(&self, id: Id) -> (Tempo, Tempo) {
        let Some(p) = self.get::<Pezzo>(id) else { return (0, 0) };
        let lunga = match self.cosa(p.fonte) {
            Some(Cosa::Ripresa(r)) => r.lunga,
            Some(Cosa::Serie(_)) => self.lunga(p.fonte),
            _ => 0,
        };
        let (da, a) = p.velocita.corsa(lunga);
        ((p.da - da).max(0), (a - p.da - p.lungo).max(0))
    }

    /// Sposta un bordo, e i punti dei valori che ci stavano sopra.
    fn bordo(&mut self, id: Id, lato: Lato, di: Tempo) {
        let Some(p) = self.cambia::<Pezzo>(id) else { return };
        let b = p.da + if lato == Testa { 0 } else { p.lungo };
        if lato == Testa {
            p.a += di;
            p.da += di;
            p.lungo -= di;
        } else {
            p.lungo += di;
        }
        p.valori.bordo(b, b + di);
        (p.entra, p.esce) = (p.entra.min(p.lungo), p.esce.min(p.lungo));
    }
    /// Divide un pezzo a `t`: quello di sinistra tiene il suo numero.
    fn spezza(&mut self, id: Id, t: Tempo) -> Option<Id> {
        let p = self.get::<Pezzo>(id)?;
        let x = t - p.a;
        if x <= 0 || x >= p.lungo {
            return None;
        }
        let (da, n) = (p.da + x, Pezzo { a: t, lungo: p.lungo - x, da: p.da + x, entra: 0, ..p.clone() });
        let n = self.metti(n);
        let p = self.cambia::<Pezzo>(id)?;
        (p.lungo, p.esce) = (x, 0);
        // Gli effetti stanno da tutte e due le parti; il passaggio in uscita e i segni di dopo vanno a destra.
        let e: Vec<Effetto> = self.tutti().filter(|(_, e): &(Id, &Effetto)| e.su == id).map(|(_, e)| Effetto { su: n, ..e.clone() }).collect();
        for e in e {
            self.metti(e);
        }
        for i in self.quali::<Passaggio>(|p| p.esce == id) {
            self.cambia::<Passaggio>(i)?.esce = n;
        }
        for i in self.quali::<Segno>(|s| s.su == id && s.a >= da) {
            self.cambia::<Segno>(i)?.su = n;
        }
        Some(n)
    }
    fn quali<T: crate::film::Tipo>(&self, f: impl Fn(&T) -> bool) -> Vec<Id> {
        self.tutti::<T>().filter(|(_, x)| f(x)).map(|x| x.0).collect()
    }
    /// Dà un legame nuovo alle metà appena nate: legate fra loro, non più a quelle di prima. Chi è nato da solo tiene il suo, se
    /// un legato gli sta ancora sotto.
    fn rilega(&mut self, nate: &[Id]) {
        let mut leghe: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for (n, p) in nate.iter().filter_map(|n| Some((*n, self.get::<Pezzo>(*n)?))).filter(|x| x.1.lega != 0) {
            leghe.entry(p.lega).or_default().push(n);
        }
        for (lega, v) in leghe {
            let q = self.get::<Pezzo>(v[0]).unwrap();
            let nuova = match v[..] {
                [_] if self.tutti::<Pezzo>().any(|(_, p)| p.lega == lega && p.traccia != q.traccia && p.a < q.fine() && p.fine() > q.a) => continue,
                [_] => 0,
                _ => v[0],
            };
            v.iter().for_each(|i| self.cambia::<Pezzo>(*i).unwrap().lega = nuova);
        }
    }
    /// Libera [da, a) su una traccia, tranne da questi pezzi. Torna le metà nate, da rilegare.
    fn copri(&mut self, traccia: Id, da: Tempo, a: Tempo, salvo: &[Id]) -> Vec<Id> {
        let v: Vec<_> = self.fila(traccia).iter().filter(|(i, p)| p.a < a && p.fine() > da && !salvo.contains(i)).map(|(i, p)| (*i, p.a, p.fine())).collect();
        let mut nate = Vec::new();
        for (id, inizio, fine) in v {
            match (inizio < da, fine > a) {
                (false, false) => self.togli(id),
                (false, true) => self.bordo(id, Testa, a - inizio),
                (true, dopo) => {
                    if dopo {
                        nate.extend(self.spezza(id, a));
                    }
                    self.bordo(id, Coda, da - fine.min(a));
                }
            }
        }
        nate
    }

    /// I tagli in cui il suono passa prima o dopo dell'immagine: chi esce e chi entra, coi loro suoni.
    fn sfalsati(&self, serie: Id) -> Vec<[Id; 4]> {
        let mut v = Vec::new();
        let mut suoni: BTreeMap<Id, Vec<(Id, &Pezzo)>> = BTreeMap::new();
        for (t, _) in self.tracce(serie).iter().filter(|t| t.1.specie == "a") {
            self.fila(*t).into_iter().filter(|p| p.1.lega != 0).for_each(|p| suoni.entry(p.1.lega).or_default().push(p));
        }
        for w in self.fila(self.prima(serie)).windows(2).filter(|w| w[0].1.fine() == w[1].1.a) {
            let ([(a, pa), (b, pb)], vuoto) = ([w[0], w[1]], Vec::new());
            for (sa, x) in suoni.get(&pa.lega).unwrap_or(&vuoto) {
                for (sb, y) in suoni.get(&pb.lega).unwrap_or(&vuoto) {
                    if x.traccia == y.traccia && x.fine() == y.a && y.a != pb.a {
                        v.push([a, b, *sa, *sb]);
                    }
                }
            }
        }
        v
    }

    /// Sposta il resto della sequenza: ogni cosa col tratto in cui comincia, i legati con la loro immagine. `fatti` sono già a posto,
    /// e il loro contenuto si è spostato di `loro`.
    fn segui(&mut self, serie: Id, modo: Modo, tratti: &Tratti, fatti: &[Id], loro: Tempo, mossi: &mut Vec<Id>) {
        let (prima, v) = (self.prima(serie), self.posti(serie));
        let ferme: BTreeMap<Id, (bool, bool)> = self.tracce(serie).iter().map(|(i, t)| (*i, (t.ferma, t.chiusa))).collect();
        let mut soci: BTreeMap<(bool, Id), Vec<&Posto>> = BTreeMap::new();
        for p in &v {
            for k in [(false, p.lega), (true, p.gruppo)] {
                soci.entry(k).or_default().push(p);
            }
        }
        let fatti: BTreeSet<Id> = fatti.iter().copied().collect();
        for p in v.iter().filter(|p| !fatti.contains(&p.id) && !ferme[&p.traccia].1) {
            let suoi = || [(false, p.lega), (true, p.gruppo)].into_iter().filter(|k| k.1 != 0).flat_map(|k| &soci[&k]);
            let di = if p.traccia == prima {
                di_quanto(tratti, p.a)
            } else if let Some(q) = suoi().filter(|q| q.traccia == prima).min_by_key(|q| (q.a - p.a).abs()) {
                if fatti.contains(&q.id) { loro } else { di_quanto(tratti, q.a) }
            } else if ferme[&p.traccia].0 || !modo.unito {
                0
            } else {
                di_quanto(tratti, suoi().map(|q| q.a).min().unwrap_or(p.a))
            };
            if di != 0 {
                self.cambia::<Pezzo>(p.id).unwrap().a += di;
                mossi.push(p.id);
            }
        }
    }

    /// Chiude un gesto. Dove un taglio non c'è più il suono torna pari con l'immagine; su ogni traccia sta una cosa per volta (chi
    /// è arrivato copre chi c'era, e fra chi è arrivato la seconda copre la coda della prima); i passaggi seguono chi esce.
    fn chiudi(&mut self, sfalsati: &[[Id; 4]], mossi: &[Id]) {
        let bordi = |f: &Film, i: Id| f.get::<Pezzo>(i).map(|p| (p.a, p.fine()));
        for &[a, b, sa, sb] in sfalsati {
            let (pa, pb) = (bordi(self, a), bordi(self, b));
            if pa.zip(pb).is_some_and(|(a, b)| a.1 == b.0) {
                continue;
            }
            for (p, suono, lato) in [(pa, sa, Coda), (pb, sb, Testa)] {
                let (Some(p), Some(s)) = (p, bordi(self, suono)) else { continue };
                let resta = self.resta(suono);
                match lato {
                    // Del suono non resta niente sotto la sua immagine.
                    _ if s.1 <= p.0 || s.0 >= p.1 => self.togli(suono),
                    Coda => self.bordo(suono, Coda, (p.1 - s.1).min(resta.1)),
                    Testa => self.bordo(suono, Testa, (p.0 - s.0).max(-resta.0)),
                }
            }
        }
        let mut tracce: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        for i in mossi {
            let Some((a, fine, traccia)) = self.get::<Pezzo>(*i).map(|p| (p.a, p.fine(), p.traccia)) else { continue };
            // Un suono che comincerebbe prima del film.
            if fine <= 0 {
                self.togli(*i);
            } else if a < 0 {
                self.bordo(*i, Testa, -a);
            }
            tracce.entry(traccia).or_default().push(*i);
        }
        let mut nate = Vec::new();
        for (t, ids) in tracce {
            // Quasi sempre non si tocca nessuno.
            let sopra: BTreeSet<Id> = self.fila(t).windows(2).filter(|w| w[0].1.fine() > w[1].1.a).flat_map(|w| [w[0].0, w[1].0]).collect();
            for i in ids.iter().filter(|i| sopra.contains(i)) {
                let Some((a, fine)) = bordi(self, *i) else { continue };
                nate.extend(self.copri(t, a, fine, &ids));
            }
            let v: Vec<_> = self.fila(t).iter().map(|(i, p)| (*i, p.a, p.fine())).collect();
            for w in v.windows(2).filter(|w| w[0].2 > w[1].1) {
                if w[0].1 == w[1].1 { self.togli(w[0].0) } else { self.bordo(w[0].0, Coda, w[1].1 - w[0].2) }
            }
        }
        self.rilega(&nate);
        self.pulisci();
    }
    /// Toglie ciò che è rimasto senza il suo pezzo.
    fn pulisci(&mut self) {
        let p: Vec<(Id, Passaggio)> = self.tutti::<Passaggio>().filter(|x| x.1.esce != 0 && x.1.entra != 0).map(|(i, p)| (i, p.clone())).collect();
        for (id, p) in p {
            let dopo = self.get::<Pezzo>(p.esce).and_then(|e| {
                let accanto = |x: &Pezzo| x.traccia == e.traccia && x.a == e.fine();
                if self.get(p.entra).is_some_and(accanto) { Some(p.entra) } else { self.fila(e.traccia).iter().find(|x| accanto(x.1)).map(|x| x.0) }
            });
            match dopo {
                Some(n) if n == p.entra => {}
                Some(n) => self.cambia::<Passaggio>(id).unwrap().entra = n,
                None => self.togli(id),
            }
        }
        let manca = |i: Id| i != 0 && self.cosa(i).is_none();
        let mut v = self.quali::<Passaggio>(|p| manca(p.esce) || manca(p.entra));
        v.extend(self.quali::<Effetto>(|e| manca(e.su)));
        v.extend(self.quali::<Segno>(|s| manca(s.su)));
        v.extend(self.quali::<Pezzo>(|p| manca(p.alternativa)));
        v.into_iter().for_each(|i| self.togli(i));
    }

    /// Taglia questi pezzi a `t`. Torna quelli nuovi, a destra.
    pub fn taglia(&mut self, ids: &[Id], t: Tempo) -> Vec<Id> {
        let nate: Vec<Id> = ids.iter().filter_map(|i| self.spezza(*i, t)).collect();
        self.rilega(&nate);
        // Un gruppo si divide in due.
        let gruppi: BTreeSet<Id> = nate.iter().filter_map(|i| self.get::<Pezzo>(*i)).map(|p| p.gruppo).filter(|g| *g != 0).collect();
        for g in gruppi {
            let v = self.quali::<Pezzo>(|p| p.gruppo == g && p.a >= t);
            v.iter().for_each(|i| self.cambia::<Pezzo>(*i).unwrap().gruppo = v[0]);
        }
        nate
    }

    /// Il bordo di un pezzo. Coi `legati`, anche i loro sullo stesso taglio; con `due`, anche chi sta dall'altra parte.
    pub fn bordi(&self, id: Id, lato: Lato, legati: bool, due: bool) -> Vec<(Id, Lato)> {
        let suoi = |id: Id, lato: Lato, v: &mut Vec<(Id, Lato)>| {
            let Some(p) = self.get::<Pezzo>(id) else { return };
            let dove = |p: &Pezzo| if lato == Testa { p.a } else { p.fine() };
            v.push((id, lato));
            if legati && p.lega != 0 {
                let soci: Vec<_> = self.tutti::<Pezzo>().filter(|x| x.1.lega == p.lega && x.1.alternativa == 0).collect();
                // Di un'immagine tagliata senza il suo suono, il bordo del suono è di una metà sola: la più vicina.
                let mio = |s: &Pezzo| soci.iter().filter(|x| x.1.traccia == p.traccia).min_by_key(|x| (dove(x.1) - dove(s)).abs()).is_some_and(|x| x.0 == id);
                v.extend(soci.iter().filter(|(i, s)| s.traccia != p.traccia && !self.chiuso(*i) && mio(s)).map(|x| (x.0, lato)));
            }
        };
        let mut v = Vec::new();
        suoi(id, lato, &mut v);
        if let (true, Some(p)) = (due, self.get::<Pezzo>(id)) {
            let altro = if lato == Testa { Coda } else { Testa };
            if let Some(n) = self.fila(p.traccia).iter().find(|(_, n)| if lato == Testa { n.fine() == p.a } else { n.a == p.fine() }) {
                suoi(n.0, altro, &mut v);
            }
        }
        v
    }
    /// Di quanto si possono spostare davvero dei bordi: la ripresa finisce, un pezzo dura almeno un fotogramma, e se il resto
    /// sta fermo ci sono i vicini, tranne `mossi` che si spostano anche loro.
    fn limite(&self, bordi: &[(Id, Lato)], di: Tempo, mossi: Option<&[Id]>) -> Tempo {
        let Some(serie) = bordi.first().and_then(|b| self.serie_di(b.0)) else { return 0 };
        let f = self.get::<Serie>(serie).map_or(1, |s| s.fps.fot());
        let (mut giu, mut su, mut immagini) = (Tempo::MIN / 4, Tempo::MAX / 4, false);
        for &(id, lato) in bordi {
            let Some(p) = self.get::<Pezzo>(id) else { continue };
            let (prima, dopo) = self.resta(id);
            immagini |= self.get::<Traccia>(p.traccia).is_some_and(|t| t.specie != "a");
            let (g, s) = if lato == Testa { (-prima, p.lungo - f) } else { (f - p.lungo, dopo) };
            (giu, su) = (giu.max(g), su.min(s));
            if let Some(mossi) = mossi {
                let v = self.fila(p.traccia);
                let i = v.iter().position(|x| x.0 == id).unwrap_or(0);
                if lato == Testa {
                    let q = i.checked_sub(1).map(|i| v[i]).filter(|q| !bordi.contains(&(q.0, Coda)) && !mossi.contains(&q.0));
                    giu = giu.max(q.map_or(0, |q| q.1.fine()) - p.a);
                } else if let Some(q) = v.get(i + 1).filter(|q| !bordi.contains(&(q.0, Testa)) && !mossi.contains(&q.0)) {
                    su = su.min(q.1.a - p.fine());
                }
            }
        }
        let d = di.clamp(giu.min(0), su.max(0));
        if d == di || !immagini { d } else { d - d % f }
    }
    /// Tira dei bordi insieme (`bordi`). In «Spinge», un lato solo della traccia su cui si monta sposta tutto ciò che viene dopo.
    /// Torna di quanto si sono spostati.
    pub fn tira(&mut self, bordi: &[(Id, Lato)], di: Tempo, modo: Modo) -> Tempo {
        let Some(serie) = bordi.first().and_then(|b| self.serie_di(b.0)) else { return 0 };
        let prima = self.prima(serie);
        let su_prima = bordi.iter().filter_map(|b| Some((*b, self.get::<Pezzo>(b.0)?))).find(|x| x.1.traccia == prima);
        let ((id, lato), a, fine) = su_prima.map_or((bordi[0], 0, 0), |(b, p)| (b, p.a, p.fine()));
        let spinge = modo.spinge && su_prima.is_some() && bordi.iter().all(|b| b.1 == lato);
        let di = self.limite(bordi, di, if spinge { None } else { Some(&[]) });
        if di == 0 || self.chiuso(id) {
            return 0;
        }
        let sfalsati = self.sfalsati(serie);
        let ids: Vec<Id> = bordi.iter().map(|b| b.0).collect();
        for &(i, l) in bordi {
            self.bordo(i, l, di);
            if spinge && l == Testa {
                self.cambia::<Pezzo>(i).unwrap().a -= di;
            }
        }
        let mut mossi = ids.clone();
        if spinge {
            let (tratto, loro) = if lato == Testa { ((a + di.max(0), -di), -di) } else { ((fine, di), 0) };
            self.segui(serie, modo, &Vec::from([tratto]), &ids, loro, &mut mossi);
        }
        self.chiudi(&sfalsati, &mossi);
        di
    }

    /// La traccia dei suoni della prima: la più alta.
    fn compagna(&self, serie: Id) -> Id {
        self.tracce(serie).iter().find(|(_, t)| t.specie == "a" && !t.ferma).map_or(0, |t| t.0)
    }
    /// Una traccia con [da, a) libero per ciò che si chiama `nome`: `Sopra`, `Titoli`, `Suono`, `Sottotitoli`. Se non c'è si fa.
    pub fn libera(&mut self, serie: Id, nome: &str, da: Tempo, a: Tempo, salvo: &[Id]) -> Id {
        let (specie, colore) = match nome {
            "Suono" => ("a", "sabbia"),
            "Sottotitoli" => ("t", "ardesia"),
            "Titoli" => ("v", "glicine"),
            _ => ("v", "lago"),
        };
        let fuori = [self.prima(serie), self.compagna(serie)];
        // I titoli e le riprese non si mischiano.
        let adatta = |i: Id, t: &Traccia| {
            let v = self.fila(i);
            t.specie == specie && !t.ferma && !t.chiusa && !fuori.contains(&i)
                && v.iter().all(|(i, p)| (p.genera == "titolo") == (nome == "Titoli") && (p.a >= a || p.fine() <= da || salvo.contains(i)))
                && (!v.is_empty() || t.nome.starts_with("Titoli") == (nome == "Titoli"))
        };
        let tracce = self.tracce(serie);
        if let Some(t) = tracce.iter().filter(|(i, t)| adatta(*i, t)).min_by_key(|t| t.1.posto) {
            return t.0;
        }
        let (n, mut posto) = tracce.iter().filter(|t| t.1.specie == specie).fold((1, 0), |(n, p), (_, t)| (n + t.nome.starts_with(nome) as u32, p.max(t.posto + 1)));
        // La musica resta in fondo.
        if let Some(p) = tracce.iter().filter(|t| t.1.specie == specie && t.1.ferma).map(|t| t.1.posto).min() {
            posto = p;
            let giu: Vec<Id> = tracce.iter().filter(|t| t.1.specie == specie && t.1.posto >= p).map(|t| t.0).collect();
            giu.into_iter().for_each(|i| self.cambia::<Traccia>(i).unwrap().posto += 1);
        }
        let nome = if n > 1 { format!("{nome} {n}") } else { nome.into() };
        self.metti(Traccia { serie, specie: specie.into(), posto, nome, colore: colore.into(), ..Default::default() })
    }

    /// Sposta dei pezzi di `di` e di `righe` tracce in su. In «Spinge» quelli che stanno o arrivano sulla traccia su cui si monta si
    /// infilano nel taglio più vicino. Il primo per ordine di tempo è quello che si tiene in mano.
    pub fn sposta(&mut self, ids: &[Id], di: Tempo, righe: i32, modo: Modo) {
        let Some((serie, specie)) = ids.first().and_then(|i| Some((self.serie_di(*i)?, self.get::<Traccia>(self.get::<Pezzo>(*i)?.traccia)?.specie.clone()))) else { return };
        let v: Vec<Posto> = self.posti(serie).into_iter().filter(|p| ids.contains(&p.id) && !self.chiuso(p.id)).collect();
        let Some(inizio) = v.first().map(|p| p.a) else { return };
        let (prima, compagna, sfalsati) = (self.prima(serie), self.compagna(serie), self.sfalsati(serie));
        // La traccia di arrivo: tutti di tante righe, o nessuno.
        let file: Vec<(Id, bool)> = self.tracce(serie).iter().filter(|t| t.1.specie == specie).map(|(i, t)| (*i, t.chiusa)).collect();
        let arriva = |t: Id| match file.iter().position(|x| x.0 == t) {
            Some(i) => file.get((i as i32 - righe) as usize).filter(|x| !x.1).map(|x| x.0),
            None => Some(t),
        };
        let fermi = v.iter().any(|p| arriva(p.traccia).is_none());
        let su = |p: &Posto| if fermi { p.traccia } else { arriva(p.traccia).unwrap() };

        let mut di = di.max(-inizio);
        let (via, verso): (Vec<_>, Vec<_>) = (v.iter().filter(|p| p.traccia == prima).collect(), v.iter().filter(|p| su(p) == prima).collect());
        let (mut tratti, mut arrivi) = (Tratti::new(), BTreeMap::new());
        let in_fila = modo.spinge && !(via.is_empty() && verso.is_empty());
        if in_fila {
            let fila: Vec<Posto> = self.posti(serie).into_iter().filter(|p| p.traccia == prima).collect();
            let senza = |t: Tempo| t - via.iter().filter(|p| p.fine <= t).map(|p| p.fine - p.a).sum::<Tempo>();
            let quanto: Tempo = verso.iter().map(|p| p.fine - p.a).sum();
            let mut dove = Tempo::MAX;
            if let Some(p) = verso.first() {
                let resto = fila.iter().filter(|p| !via.iter().any(|q| q.id == p.id)).flat_map(|p| [senza(p.a), senza(p.fine)]);
                dove = resto.min_by_key(|b| (b - p.a - di).abs()).unwrap_or(via.first().map_or(0, |p| p.a));
                di = dove - p.a;
            }
            let nuovo = |t: Tempo| senza(t) + if senza(t) >= dove { quanto } else { 0 };
            let mut a = dove;
            for p in &verso {
                arrivi.insert(p.id, a - p.a);
                a += p.fine - p.a;
            }
            for p in &fila {
                tratti.push((p.a, arrivi.get(&p.id).copied().unwrap_or(nuovo(p.a) - p.a)));
                tratti.push((p.fine, nuovo(p.fine) - p.fine));
            }
        } else {
            for p in via.iter().filter(|p| su(p) == prima) {
                tratti.extend([(p.a, di), (p.fine, 0)]);
            }
        }
        let fatti: Vec<Id> = v.iter().map(|p| p.id).collect();
        for p in &v {
            // I legati vanno di quanto va la loro immagine.
            let capo = v.iter().filter(|q| q.lega != 0 && q.lega == p.lega && (q.traccia == prima || su(q) == prima)).min_by_key(|q| (q.a - p.a).abs());
            let di = arrivi.get(&p.id).or(capo.and_then(|q| arrivi.get(&q.id))).copied().unwrap_or(di);
            // Il suono di chi lascia la fila non può restare lì sotto; quello di chi ci entra trova il posto fatto.
            let socio = capo.filter(|q| in_fila && (q.traccia == prima) != (su(q) == prima));
            let traccia = match socio {
                Some(q) if p.traccia != prima && su(p) != prima && self.get::<Traccia>(p.traccia).unwrap().specie == "a" => {
                    if q.traccia == prima { self.libera(serie, "Suono", p.a + di, p.fine + di, &fatti) } else { compagna }
                }
                _ => su(p),
            };
            let x = self.cambia::<Pezzo>(p.id).unwrap();
            (x.a, x.traccia) = (p.a + di, traccia);
        }
        let mut mossi = fatti.clone();
        self.segui(serie, modo, &tratti, &fatti, 0, &mut mossi);
        if modo.spinge {
            self.scosta(&fatti, prima, &mut mossi);
        }
        self.chiudi(&sfalsati, &mossi);
    }
    /// Sulle altre tracce, in «Spinge» chi verrebbe coperto si sposta in là quanto basta coi suoi legati, se non è legato al film.
    fn scosta(&mut self, ids: &[Id], prima: Id, mossi: &mut Vec<Id>) {
        let traccia = |f: &Film, i: Id| f.get::<Pezzo>(i).map_or(0, |p| p.traccia);
        let mut code: Vec<Id> = ids.iter().map(|i| traccia(self, *i)).filter(|t| *t != prima).collect();
        // Due che si spingono a vicenda non finirebbero mai: a un certo punto chi è arrivato copre.
        for _ in 0..64 {
            let Some(t) = code.pop() else { return };
            let v: Vec<(Id, Tempo, Tempo)> = self.fila(t).iter().map(|(i, p)| (*i, p.a, p.lungo)).collect();
            let mut fine = 0;
            for (id, a, lungo) in v {
                let soci = self.insieme(&[id]);
                if a < fine && !soci.iter().any(|i| traccia(self, *i) == prima) {
                    for i in soci {
                        self.cambia::<Pezzo>(i).unwrap().a += fine - a;
                        mossi.push(i);
                        code.push(traccia(self, i));
                    }
                    break;
                }
                fine = fine.max(a + lungo);
            }
        }
    }

    /// Toglie dei pezzi. In «Spinge» il film si richiude; se no resta il buco.
    pub fn elimina(&mut self, ids: &[Id], modo: Modo) {
        let Some(serie) = ids.first().and_then(|i| self.serie_di(*i)) else { return };
        let (prima, sfalsati) = (self.prima(serie), self.sfalsati(serie));
        let (mut tratti, mut tolto, mut mossi) = (Tratti::new(), 0, Vec::new());
        for i in ids.iter().filter(|i| !self.chiuso(**i)).copied().collect::<Vec<_>>() {
            let p = self.get::<Pezzo>(i).unwrap();
            if p.traccia == prima {
                tratti.push((p.a, p.fine()));
            }
            self.togli(i);
        }
        if modo.spinge {
            tratti.sort();
            let v = tratti.iter().flat_map(|(a, fine)| { let prima = tolto; tolto += fine - a; [(*a, -prima), (*fine, -tolto)] }).collect();
            self.segui(serie, modo, &v, &[], 0, &mut mossi);
        }
        self.chiudi(&sfalsati, &mossi);
    }

    /// Mette dei pezzi nuovi a `t`: i loro `a` contano da lì, e un `lega` uguale li lega fra loro. In «Spinge» il film si apre e fa
    /// posto, se qualcuno va sulla traccia su cui si monta; se no coprono.
    pub fn inserisci(&mut self, serie: Id, nuovi: Vec<Pezzo>, t: Tempo, modo: Modo) -> Vec<Id> {
        let (prima, mut mossi) = (self.prima(serie), Vec::new());
        let spinge = modo.spinge && nuovi.iter().any(|p| p.traccia == prima);
        if let Some(i) = self.fila(prima).iter().find(|(_, p)| spinge && p.a < t && p.fine() > t).map(|x| x.0) {
            self.taglia(&self.insieme(&[i]), t);
        }
        let sfalsati = self.sfalsati(serie);
        if spinge {
            let lungo = nuovi.iter().map(|p| p.fine()).max().unwrap_or(0);
            self.segui(serie, modo, &Vec::from([(t, lungo)]), &[], 0, &mut mossi);
        }
        let ids: Vec<Id> = nuovi.into_iter().map(|p| self.metti(Pezzo { a: p.a + t, ..p })).collect();
        self.rilega(&ids);
        mossi.extend(&ids);
        self.chiudi(&sfalsati, &mossi);
        ids
    }

    /// Toglie il tratto [da, a) da tutte le tracce che seguono il film. Con `richiudi` ciò che viene dopo si avvicina, e le cose
    /// lunghe che lo attraversano (un titolo, un rumore) si accorciano invece di spezzarsi.
    pub fn togli_tratto(&mut self, serie: Id, da: Tempo, a: Tempo, richiudi: bool) {
        let (prima, mut mossi) = (self.prima(serie), Vec::new());
        for t in [da, a] {
            for i in self.fila(prima).iter().map(|x| x.0).collect::<Vec<_>>() {
                self.taglia(&self.insieme(&[i]), t);
            }
        }
        let sfalsati = self.sfalsati(serie);
        let tracce: Vec<Id> = self.tracce(serie).iter().filter(|t| !t.1.ferma && !t.1.chiusa).map(|t| t.0).collect();
        let mut nate = Vec::new();
        for t in tracce {
            let lunghi: Vec<Id> = self.fila(t).iter().filter(|(_, p)| richiudi && t != prima && p.a < da && p.fine() > a).map(|x| x.0).collect();
            nate.extend(self.copri(t, da, a, &lunghi));
            lunghi.iter().for_each(|i| self.bordo(*i, Coda, da - a));
        }
        self.rilega(&nate);
        if richiudi {
            let modo = Modo { spinge: true, unito: true };
            self.segui(serie, modo, &Vec::from([(a, da - a)]), &[], 0, &mut mossi);
        }
        self.chiudi(&sfalsati, &mossi);
    }

    /// Cambia il tratto di ripresa che si vede dentro i pezzi, senza muoverli. Torna di quanto.
    pub fn scivola(&mut self, ids: &[Id], di: Tempo) -> Tempo {
        let bordi: Vec<_> = ids.iter().filter(|i| !self.chiuso(**i)).map(|i| self.resta(*i)).collect();
        let di = bordi.iter().fold(di, |d, (prima, dopo)| d.clamp(-prima, *dopo));
        for i in ids.iter().filter(|_| !bordi.is_empty()) {
            let Some(p) = self.cambia::<Pezzo>(*i) else { continue };
            let (da, a) = (p.da, p.da + p.lungo);
            p.da += di;
            p.valori.bordo(da, da + di);
            p.valori.bordo(a, a + di);
        }
        di
    }
    /// Sposta un pezzo fra i suoi vicini: uno si allunga e l'altro si accorcia, il film dura uguale. Torna di quanto.
    pub fn fra_vicini(&mut self, id: Id, di: Tempo) -> Tempo {
        let (Some(serie), io) = (self.serie_di(id), self.insieme(&[id])) else { return 0 };
        let prima = self.prima(serie);
        let traccia = |i: Id| self.get::<Pezzo>(i).map_or(0, |p| p.traccia);
        // Chi prende il suono sposta l'immagine; se i legati sono più d'uno contano il primo e l'ultimo.
        let t = if io.iter().any(|i| traccia(*i) == prima) { prima } else { traccia(id) };
        let fila = self.fila(t);
        let miei: Vec<usize> = (0..fila.len()).filter(|i| io.contains(&fila[*i].0)).collect();
        let (Some(&da), Some(&a)) = (miei.first(), miei.last()) else { return 0 };
        if a - da + 1 != miei.len() {
            return 0;
        }
        let lati = [self.bordi(fila[da].0, Testa, true, true), self.bordi(fila[a].0, Coda, true, true)];
        let attaccati = [lati[0].iter().any(|b| b.1 == Coda), lati[1].iter().any(|b| b.1 == Testa)];
        // Dove non c'è un vicino attaccato si va fin dove è libero; ma nel film si aprirebbe un buco.
        if t == prima && attaccati != [true; 2] {
            return 0;
        }
        let giu = if attaccati[0] { Tempo::MIN } else { da.checked_sub(1).map_or(0, |i| fila[i].1.fine()) - fila[da].1.a };
        let su = if attaccati[1] { Tempo::MAX } else { fila.get(a + 1).map_or(Tempo::MAX, |n| n.1.a - fila[a].1.fine()) };
        let bordi: Vec<_> = lati.concat().into_iter().filter(|b| !io.contains(&b.0)).collect();
        let di = di.clamp(giu, su);
        let di = if bordi.is_empty() { di } else { self.limite(&bordi, di, Some(&io)) };
        let sfalsati = self.sfalsati(serie);
        bordi.iter().for_each(|b| self.bordo(b.0, b.1, di));
        io.iter().for_each(|i| self.cambia::<Pezzo>(*i).unwrap().a += di);
        let mossi: Vec<Id> = io.into_iter().chain(bordi.iter().map(|b| b.0)).collect();
        self.chiudi(&sfalsati, &mossi);
        di
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{diario::tests::Dado, film::Ripresa, valori::Mappa, SECONDO};
    use alloc::string::String;
    use std::println;

    const F: Tempo = SECONDO / 25;

    /// Un'immagine col suo suono, da `da` fotogrammi per `lungo`.
    fn coppia(r: Id, da: Tempo, lungo: Tempo, tracce: (Id, Id)) -> Vec<Pezzo> {
        let p = Pezzo { traccia: tracce.0, fonte: r, da: da * F, lungo: lungo * F, lega: 9999, ..Default::default() };
        Vec::from([p.clone(), Pezzo { traccia: tracce.1, ..p }])
    }

    /// Dodici riprese in fila col loro suono, due sopra, dei titoli, un rumore lungo e la musica.
    fn film() -> (Film, Id, Vec<Id>) {
        let mut f = Film::nuovo("Prova", Serie { hz: 48000, ..Default::default() });
        let s = f.titolo().serie;
        let [v, a, m] = f.tracce(s).iter().map(|t| t.0).collect::<Vec<_>>()[..] else { panic!() };
        let mut riprese: Vec<Id> = (0..5).map(|i| f.metti(Ripresa { lunga: (400 + i * 150) * F, larga: 1920, alta: 1080, ..Default::default() })).collect();
        for i in 0..12 {
            let t = f.lunga(s);
            let c = coppia(riprese[i % 5], 60 + i as i64 * 7, 60 + (i as i64 * 37) % 90, (v, a));
            f.inserisci(s, c, t, SPINGE);
        }
        let titoli = f.metti(Traccia { serie: s, specie: "v".into(), posto: 5, nome: "Titoli".into(), ..Default::default() });
        for t in [30, 400, 700] {
            f.metti(Pezzo { traccia: titoli, a: t * F, lungo: 70 * F, genera: "titolo".into(), ..Default::default() });
        }
        for t in [200, 800] {
            let sopra = (f.libera(s, "Sopra", t * F, (t + 50) * F, &[]), f.libera(s, "Suono", t * F, (t + 50) * F, &[]));
            let c = coppia(riprese[2], 100, 50, sopra);
            f.inserisci(s, c, t * F, LIBERO);
        }
        f.metti(Pezzo { traccia: m, lungo: 1000 * F, fonte: 0, ..Default::default() });
        riprese.push(m);
        f.gesto();
        (f, s, riprese)
    }

    fn racconta(f: &Film, s: Id) -> String {
        let mut o = String::new();
        for (t, x) in f.tracce(s) {
            o += &format!("{:>14} ", x.nome);
            for (i, p) in f.fila(t) {
                o += &format!(" {i}:{}..{}@{}/{}", p.a as f64 / F as f64, p.fine() as f64 / F as f64, p.da as f64 / F as f64, p.lega);
            }
            o += "\n";
        }
        o
    }

    /// Ciò che deve valere sempre.
    fn sano(f: &Film, s: Id) -> Result<(), String> {
        for (t, x) in f.tracce(s) {
            let v = f.fila(t);
            for (i, p) in &v {
                let (prima, dopo) = f.resta(*i);
                if p.a < 0 || p.lungo <= 0 || x.specie != "a" && (p.a % F != 0 || p.lungo % F != 0 || p.lungo < F) {
                    return Err(format!("{i} fuori posto"));
                }
                if let Some(r) = f.get::<Ripresa>(p.fonte) {
                    let (q, z) = (p.quando(p.a), p.quando(p.fine()));
                    if q.min(z) < -2 || q.max(z) > r.lunga + 2 {
                        return Err(format!("{i} oltre la ripresa: {prima} {dopo}"));
                    }
                }
            }
            if let Some(w) = v.windows(2).find(|w| w[0].1.fine() > w[1].1.a) {
                return Err(format!("{} e {} uno sull'altro", w[0].0, w[1].0));
            }
        }
        for (i, p) in f.tutti::<Passaggio>() {
            let (Some(a), Some(b)) = (f.get::<Pezzo>(p.esce), f.get::<Pezzo>(p.entra)) else { return Err(format!("passaggio {i} orfano")) };
            if a.traccia != b.traccia || a.fine() != b.a {
                return Err(format!("passaggio {i} staccato"));
            }
        }
        if let Some((i, _)) = f.tutti::<Effetto>().find(|e| f.cosa(e.1.su).is_none()) {
            return Err(format!("effetto {i} orfano"));
        }
        Ok(())
    }
    /// Ogni suono con la sua immagine (la più vicina, se una sola non è), quando vanno pari.
    fn pari(f: &Film, s: Id) -> Vec<(Id, Id)> {
        let v = v_di(f, s);
        let suono = |p: &Pezzo| f.get::<Traccia>(p.traccia).unwrap().specie == "a";
        let mut o = Vec::new();
        for (i, p) in v.iter().filter(|x| x.1.lega != 0 && suono(x.1)) {
            if let Some((j, q)) = v.iter().filter(|x| x.1.lega == p.lega && !suono(x.1)).min_by_key(|x| (x.1.a - p.a).abs()) {
                if q.a - q.da == p.a - p.da {
                    o.push((*j, *i));
                }
            }
        }
        o
    }
    fn v_di(f: &Film, s: Id) -> Vec<(Id, &Pezzo)> {
        f.tracce(s).iter().flat_map(|t| f.fila(t.0)).collect()
    }

    /// Tre pezzi da 100 fotogrammi col loro suono, un titolo sul secondo, la musica sotto tutto.
    fn tre() -> (Film, Id, [Id; 5]) {
        let mut f = Film::nuovo("Prova", Serie::default());
        let s = f.titolo().serie;
        let [v, a, m] = f.tracce(s).iter().map(|t| t.0).collect::<Vec<_>>()[..] else { panic!() };
        let r = f.metti(Ripresa { lunga: 300 * F, larga: 1920, ..Default::default() });
        for i in 0..3 {
            let c = coppia(r, 100, 100, (v, a));
            f.inserisci(s, c, i * 100 * F, SPINGE);
        }
        let t = f.libera(s, "Titoli", 0, F, &[]);
        f.metti(Pezzo { traccia: t, a: 120 * F, lungo: 50 * F, genera: "titolo".into(), ..Default::default() });
        f.metti(Pezzo { traccia: m, lungo: 300 * F, ..Default::default() });
        f.gesto();
        (f, s, [v, a, m, t, r])
    }
    const SPINGE: Modo = Modo { spinge: true, unito: true };
    const LIBERO: Modo = Modo { spinge: false, unito: true };
    /// Dove comincia e dove finisce ogni pezzo di una traccia, in fotogrammi.
    fn dove(f: &Film, t: Id) -> Vec<(Tempo, Tempo)> {
        f.fila(t).iter().map(|(_, p)| (p.a / F, p.fine() / F)).collect()
    }
    fn n(f: &Film, t: Id, i: usize) -> Id {
        f.fila(t)[i].0
    }

    #[test]
    fn accorciare() {
        let (zero, _, [v, a, m, titoli, _]) = tre();
        // «Spinge»: il resto si avvicina col suo suono e il suo titolo; la musica no.
        let mut f = zero.clone();
        let b = f.bordi(n(&f, v, 0), Coda, true, false);
        assert_eq!(f.tira(&b, -30 * F, SPINGE), -30 * F);
        assert_eq!(dove(&f, v), [(0, 70), (70, 170), (170, 270)]);
        assert_eq!(dove(&f, a), dove(&f, v));
        assert_eq!((dove(&f, titoli), dove(&f, m)), (Vec::from([(90, 140)]), Vec::from([(0, 300)])));
        // Dalla testa: il pezzo resta dov'è, e il suo contenuto scorre.
        f = zero.clone();
        let b = f.bordi(n(&f, v, 1), Testa, true, false);
        f.tira(&b, 10 * F, SPINGE);
        assert_eq!((dove(&f, v), dove(&f, titoli)), (Vec::from([(0, 100), (100, 190), (190, 290)]), Vec::from([(110, 160)])));
        assert_eq!(f.fila(v)[1].1.da, 110 * F);
        // «Libero»: resta il buco, e di là si ferma contro il vicino.
        f = zero.clone();
        let b = f.bordi(n(&f, v, 0), Coda, true, false);
        assert_eq!(f.tira(&b, 40 * F, LIBERO), 0);
        f.tira(&b, -40 * F, LIBERO);
        assert_eq!((dove(&f, v)[..2].to_vec(), dove(&f, titoli)), (Vec::from([(0, 60), (100, 200)]), Vec::from([(120, 170)])));
        // La ripresa finisce: ne restano cento fotogrammi.
        f = zero.clone();
        let b = f.bordi(n(&f, v, 0), Coda, true, false);
        assert_eq!(f.tira(&b, 500 * F, SPINGE), 100 * F);
        // A metà velocità ne restano il triplo: il pezzo usa cento fotogrammi dei seicento che diventano.
        f = zero.clone();
        for i in f.insieme(&[n(&f, v, 0)]) {
            f.cambia::<Pezzo>(i).unwrap().velocita = Mappa::costante(1, 2);
        }
        let b = f.bordi(n(&f, v, 0), Coda, true, false);
        assert_eq!(f.tira(&b, 900 * F, SPINGE), 400 * F);
    }

    #[test]
    fn il_taglio_e_il_suono_prima() {
        let (mut f, _, [v, a, _, titoli, _]) = tre();
        // Tutti e due i lati: il film dura uguale.
        let b = f.bordi(n(&f, v, 0), Coda, true, true);
        assert_eq!(b.len(), 4);
        f.tira(&b, 20 * F, SPINGE);
        assert_eq!((dove(&f, v), dove(&f, titoli)), (Vec::from([(0, 120), (120, 200), (200, 300)]), Vec::from([(120, 170)])));
        // Solo il suono, 15 fotogrammi prima.
        let b = f.bordi(n(&f, a, 1), Testa, false, true);
        f.tira(&b, -15 * F, SPINGE);
        assert_eq!(dove(&f, a), [(0, 105), (105, 200), (200, 300)]);
        // Accorciando il primo l'anticipo resta; spostando il secondo in fondo quel taglio non c'è più, e il suono torna pari.
        let b = f.bordi(n(&f, v, 0), Coda, true, false);
        f.tira(&b, -20 * F, SPINGE);
        assert_eq!((dove(&f, v), dove(&f, a)), (Vec::from([(0, 100), (100, 180), (180, 280)]), Vec::from([(0, 85), (85, 180), (180, 280)])));
        let due = f.insieme(&[n(&f, v, 1)]);
        f.sposta(&due, 150 * F, 0, SPINGE);
        assert_eq!((dove(&f, v), dove(&f, a)), (Vec::from([(0, 100), (100, 200), (200, 280)]), Vec::from([(0, 100), (100, 200), (200, 280)])));
        // Il titolo è andato con lui.
        assert_eq!(dove(&f, titoli), [(200, 250)]);
    }

    #[test]
    fn spostare_mettere_togliere() {
        let (zero, s, [v, a, _, titoli, r]) = tre();
        let ids = |f: &Film| f.fila(v).iter().map(|x| x.0).collect::<Vec<_>>();
        let [uno, due, tre] = ids(&zero)[..] else { panic!() };
        // Il terzo davanti al primo.
        let mut f = zero.clone();
        f.sposta(&f.insieme(&[tre]), -190 * F, 0, SPINGE);
        assert_eq!((ids(&f), dove(&f, titoli)), (Vec::from([tre, uno, due]), Vec::from([(220, 270)])));
        // «Libero»: copre metà del primo, e lascia il posto vuoto.
        f = zero.clone();
        f.sposta(&f.insieme(&[tre]), -150 * F, 0, LIBERO);
        assert_eq!((dove(&f, v), dove(&f, a)), (Vec::from([(0, 50), (50, 150), (150, 200)]), Vec::from([(0, 50), (50, 150), (150, 200)])));
        // Su di una traccia: il film si chiude sotto, e il suo suono trova un'altra riga.
        f = zero.clone();
        f.libera(s, "Sopra", 0, 300 * F, &[]);
        let righe = f.tracce(s).iter().position(|t| t.0 == v).unwrap() - f.tracce(s).iter().position(|t| t.1.nome == "Sopra").unwrap();
        f.sposta(&f.insieme(&[due]), 0, righe as i32, SPINGE);
        assert_eq!((dove(&f, v), dove(&f, a)), (Vec::from([(0, 100), (100, 200)]), Vec::from([(0, 100), (100, 200)])));
        let per_nome = |f: &Film, x: &str| f.tracce(s).iter().find(|t| t.1.nome == x).unwrap().0;
        assert_eq!((dove(&f, per_nome(&f, "Sopra")), dove(&f, per_nome(&f, "Suono"))), (Vec::from([(100, 200)]), Vec::from([(100, 200)])));
        // E di nuovo giù, nel taglio più vicino.
        f.sposta(&f.insieme(&[due]), 90 * F, -(righe as i32), SPINGE);
        assert_eq!((ids(&f), dove(&f, a)), (Vec::from([uno, tre, due]), Vec::from([(0, 100), (100, 200), (200, 300)])));
        // Una ripresa nuova a metà del secondo: si apre lì; coi passaggi che seguono chi esce.
        f = zero.clone();
        let p = f.metti(Passaggio { esce: due, entra: tre, avanti: 5 * F, dopo: 5 * F, ..Default::default() });
        let c = coppia(r, 0, 40, (v, a));
        f.inserisci(s, c, 150 * F, SPINGE);
        assert_eq!((dove(&f, v), dove(&f, titoli)), (Vec::from([(0, 100), (100, 150), (150, 190), (190, 240), (240, 340)]), Vec::from([(120, 170)])));
        let x = f.get::<Passaggio>(p).unwrap();
        assert_eq!((x.esce, x.entra), (n(&f, v, 3), tre));
        // Tolto chi entrava, il passaggio va con chi viene dopo; tolto l'ultimo, sparisce.
        f.elimina(&f.insieme(&[tre]), SPINGE);
        assert!(f.get::<Passaggio>(p).is_none());
        // Un tratto a cavallo di due pezzi.
        f = zero.clone();
        f.togli_tratto(s, 80 * F, 110 * F, true);
        assert_eq!((dove(&f, v), dove(&f, a), dove(&f, titoli)), (Vec::from([(0, 80), (80, 170), (170, 270)]), dove(&f, v), Vec::from([(90, 140)])));
        // Fra i vicini, e dentro la ripresa.
        f = zero.clone();
        assert_eq!((f.fra_vicini(due, 30 * F), dove(&f, v)), (30 * F, Vec::from([(0, 130), (130, 230), (230, 300)])));
        assert_eq!((f.scivola(&f.insieme(&[due]), -400 * F), f.get::<Pezzo>(due).unwrap().da), (-100 * F, 0));
    }

    #[test]
    fn mille_gesti_a_caso() {
        for seme in 1..=12u64 {
            let (mut f, s, riprese) = film();
            let (mut d, sempre) = (Dado(seme * 104_729), seme % 2 == 0);
            let prima = f.prima(s);
            sano(&f, s).unwrap();
            for giro in 0..300 {
                let ids: Vec<Id> = v_di(&f, s).iter().map(|x| x.0).collect();
                let musica: Vec<(Id, Tempo)> = f.fila(riprese[5]).iter().filter(|x| x.1.lega == 0).map(|x| (x.0, x.1.a)).collect();
                let zero = f.clone();
                let modo = Modo { spinge: sempre || d.tira(2) == 0, unito: d.tira(4) != 0 };
                let mut caso = |n: i64| (d.tira(n as u64 * 2) as i64 - n) * F;
                let (di, t) = (caso(120), caso(600).abs());
                let n = d.tira(9);
                let id = if ids.is_empty() { 0 } else { ids[d.tira(ids.len() as u64) as usize] };
                let lato = if d.tira(2) == 0 { Testa } else { Coda };
                let tutti = f.insieme(&[id]);
                let che = match n {
                    0 if id != 0 => { f.taglia(&tutti, t); format!("taglia {tutti:?} a {}", t / F) }
                    1 | 2 if id != 0 => {
                        let b = f.bordi(id, lato, true, d.tira(3) == 0);
                        let n = f.tira(&b, di, modo);
                        format!("tira {b:?} di {} ({}) {modo:?}", di / F, n as f64 / F as f64)
                    }
                    3 if id != 0 => {
                        let righe = d.tira(5) as i32 - 2;
                        let righe = if righe.abs() == 2 { 0 } else { righe };
                        let altro = ids[d.tira(ids.len() as u64) as usize];
                        let v = f.insieme(&if d.tira(3) == 0 { [id, altro] } else { [id, id] });
                        f.sposta(&v, di * 4, righe, modo);
                        format!("sposta {v:?} (con {id}) di {} righe {righe} {modo:?}", di * 4 / F)
                    }
                    4 if id != 0 && ids.len() > 12 => { f.elimina(&tutti, modo); format!("elimina {tutti:?} {modo:?}") }
                    5 => {
                        let mut c = coppia(riprese[d.tira(5) as usize], 20 + d.tira(100) as i64, 10 + d.tira(200) as i64, (prima, f.compagna(s)));
                        if d.tira(4) == 0 {
                            c.iter_mut().for_each(|p| p.velocita = Mappa::costante(1, 2));
                        }
                        format!("inserisce {:?} a {} {modo:?}", f.inserisci(s, c, t, modo), t / F)
                    }
                    6 if ids.len() > 12 => { f.togli_tratto(s, t, t + di.abs() / F / 4 * F + F, sempre || modo.spinge); format!("toglie da {} per {}", t / F, di.abs() / 4 / F + 1) }
                    7 if id != 0 => format!("scivola {tutti:?} di {}, fra i vicini {}", f.scivola(&tutti, di) / F, f.fra_vicini(id, di / F / 3 * F) / F),
                    _ if id != 0 => {
                        // Solo il suono di un taglio, prima o dopo l'immagine.
                        let b = f.bordi(id, lato, false, true);
                        if f.get::<Traccia>(f.get::<Pezzo>(id).unwrap().traccia).unwrap().specie == "a" && b.len() == 2 { format!("sfalsa {b:?} di {}", f.tira(&b, di / F / 6 * F, modo) / F) } else { String::new() }
                    }
                    _ => String::new(),
                };
                let esito = sano(&f, s).and_then(|_| {
                    // Nessun gesto separa un suono dalla sua immagine.
                    let ora = pari(&f, s);
                    let legati = |(i, j): (Id, Id)| f.get::<Pezzo>(i).zip(f.get::<Pezzo>(j)).is_some_and(|(p, q)| p.lega == q.lega);
                    if let Some(x) = pari(&zero, s).into_iter().find(|x| legati(*x) && !ora.iter().any(|o| o.1 == x.1)) {
                        return Err(format!("{x:?} non vanno più pari"));
                    }
                    let v = f.fila(prima);
                    if sempre && (v.first().is_some_and(|p| p.1.a != 0) || v.windows(2).any(|w| w[0].1.fine() != w[1].1.a)) {
                        return Err("un buco nel film".into());
                    }
                    if matches!(n, 0 | 4 | 6) && musica.iter().any(|m| f.get::<Pezzo>(m.0).is_some_and(|p| p.a != m.1)) {
                        return Err("la musica si è mossa".into());
                    }
                    Ok(())
                });
                if let Err(e) = esito {
                    println!("seme {seme} giro {giro}: {e}\n{che}\nPRIMA\n{}DOPO\n{}", racconta(&zero, s), racconta(&f, s));
                    panic!();
                }
                // Ogni gesto si disfa.
                let uno = f.clone();
                if let Some(g) = f.gesto() {
                    f.applica(&g.indietro);
                    assert!(f == zero);
                    f.applica(&g.avanti);
                    assert!(f == uno);
                }
            }
        }
    }
}
