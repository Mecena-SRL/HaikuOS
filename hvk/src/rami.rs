//! Dai blocchi di una funzione SPIR-V a un albero di rami e cicli, la sola forma che la nostra lingua conosce.
//!
//! SPIR-V dice dove si ritrovano i rami e dove finiscono i cicli: ciò che sta in mezzo è un pezzo d'albero. Chi va altrove (esce da un
//! ciclo, torna dalla funzione) fa un [`Salto`], e chi traduce lo sistema.
use crate::modulo::{Blocco, Errore, Esito, Funzione, Fusione};
use alloc::collections::BTreeMap;
use alloc::{vec, vec::Vec};

/// Dove va un salto. I cicli e le scelte hanno un numero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Salto {
    Fuori(u32),
    /// Al giro dopo.
    Avanti(u32),
    /// Fine della funzione, col suo valore (0 = niente).
    Torna(u32),
    /// Il pixel si butta.
    Butta,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Nodo {
    /// Le istruzioni di un blocco.
    Blocco(usize),
    /// Si passa da un blocco all'altro, e il secondo sceglie dei valori secondo da dove si viene (`OpPhi`).
    Arco(usize, usize),
    Se { vero: u32, dopo: Option<usize>, si: Vec<Nodo>, no: Vec<Nodo> },
    Ciclo { nome: u32, testa: usize, dopo: usize, corpo: Vec<Nodo>, seguito: Vec<Nodo> },
    Scelta { nome: u32, valore: u32, dopo: usize, casi: Vec<Caso> },
    Salto(Salto),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Caso {
    pub quando: Vec<u32>,
    /// Vale anche per tutti i numeri che nessun caso nomina.
    pub altrimenti: bool,
    pub corpo: Vec<Nodo>,
    /// Finito questo si entra nel caso che segue.
    pub cade: bool,
}

/// Chi contiene il punto in cui siamo.
enum Dentro {
    Rami,
    Ciclo { nome: u32, testa: usize, dopo: usize, seguito: usize },
    Scelta { nome: u32, dopo: usize, casi: Vec<usize> },
}

/// Dove porta un arco.
enum Via {
    /// Al blocco dopo, nello stesso pezzo.
    Dritto,
    /// Alla fine del pezzo.
    Fine,
    Salto(Salto),
    /// Al caso dopo.
    Cade(usize),
}

struct Albero<'m> {
    blocchi: &'m [Blocco],
    posto: BTreeMap<u32, usize>,
    /// A quali blocchi arriva qualcuno.
    arrivi: Vec<bool>,
    dentro: Vec<Dentro>,
    /// Il caso in cui cade quello che si sta leggendo.
    cade: Option<usize>,
    nomi: u32,
    /// Blocchi scritti: due rami senza un ritrovo si scrivono due volte, e non all'infinito.
    scritti: usize,
    letterali: &'m dyn Fn(&Blocco) -> Vec<u32>,
}

/// `parole` dà le parole dell'istruzione che chiude un blocco.
pub fn albero(f: &Funzione, parole: &dyn Fn(&Blocco) -> Vec<u32>) -> Esito<Vec<Nodo>> {
    let posto = f.blocchi.iter().enumerate().map(|(k, b)| (b.nome, k)).collect();
    let mut a = Albero { blocchi: &f.blocchi, posto, arrivi: vec![false; f.blocchi.len()], dentro: Vec::new(), cade: None, nomi: 0, scritti: 0, letterali: parole };
    if f.blocchi.is_empty() {
        return Err(Errore::Rotto("funzione vuota"));
    }
    a.pezzo(0, None)
}

impl Albero<'_> {
    fn blocco(&self, nome: u32) -> Esito<usize> {
        self.posto.get(&nome).copied().ok_or(Errore::Rotto("blocco sconosciuto"))
    }

    /// Che cosa vuol dire andare al blocco `a`, se il pezzo finisce a `fine`.
    fn via(&self, a: usize, fine: Option<usize>) -> Esito<Via> {
        if fine == Some(a) {
            return Ok(Via::Fine);
        }
        for (k, d) in self.dentro.iter().rev().enumerate() {
            match *d {
                Dentro::Rami => {}
                Dentro::Ciclo { nome, dopo, .. } if dopo == a => return Ok(Via::Salto(Salto::Fuori(nome))),
                Dentro::Ciclo { nome, seguito, .. } if seguito == a => return Ok(Via::Salto(Salto::Avanti(nome))),
                Dentro::Ciclo { testa, .. } if testa == a => return Err(Errore::Manca("un giro che ricomincia da due parti", 0)),
                Dentro::Scelta { nome, dopo, .. } if dopo == a => return Ok(Via::Salto(Salto::Fuori(nome))),
                Dentro::Scelta { ref casi, .. } if casi.contains(&a) => {
                    return if k == 0 { Ok(Via::Cade(a)) } else { Err(Errore::Manca("un caso che entra in un altro a metà", 0)) };
                }
                _ => {}
            }
        }
        Ok(Via::Dritto)
    }

    /// Il pezzo che comincia andando dal blocco `da` ad `a`.
    fn ramo(&mut self, da: usize, a: usize, fine: Option<usize>) -> Esito<Vec<Nodo>> {
        let mut nodi = Vec::new();
        if self.passa(da, a, fine, &mut nodi)? {
            nodi.extend(self.pezzo(a, fine)?);
        }
        Ok(nodi)
    }
    /// L'arco da `da` ad `a`. Dà vero se il pezzo continua lì.
    fn passa(&mut self, da: usize, a: usize, fine: Option<usize>, nodi: &mut Vec<Nodo>) -> Esito<bool> {
        let via = self.via(a, fine)?;
        self.arrivi[a] = true;
        if self.blocchi[a].istr.first().is_some_and(|i| i.op == 245) {
            nodi.push(Nodo::Arco(da, a));
        }
        match via {
            Via::Dritto => return Ok(true),
            Via::Fine => {}
            Via::Salto(s) => nodi.push(Nodo::Salto(s)),
            Via::Cade(a) => self.cade = Some(a),
        }
        Ok(false)
    }

    fn pezzo(&mut self, mut b: usize, fine: Option<usize>) -> Esito<Vec<Nodo>> {
        let mut nodi = Vec::new();
        loop {
            let blocchi = self.blocchi;
            let blocco = &blocchi[b];
            if let Fusione::Ciclo(dopo, seguito) = blocco.fusione {
                // La testa di un ciclo in cui si è appena entrati è un blocco come gli altri.
                if !matches!(self.dentro.last(), Some(Dentro::Ciclo { testa, .. }) if *testa == b) {
                    let (dopo, seguito) = (self.blocco(dopo)?, self.blocco(seguito)?);
                    self.nomi += 1;
                    let nome = self.nomi;
                    self.dentro.push(Dentro::Ciclo { nome, testa: b, dopo, seguito });
                    let corpo = self.pezzo(b, Some(seguito))?;
                    // Il seguito torna in testa: da lì si può solo uscire.
                    let seguito = if seguito != b && self.arrivi[seguito] { self.pezzo(seguito, Some(b))? } else { Vec::new() };
                    self.dentro.pop();
                    nodi.push(Nodo::Ciclo { nome, testa: b, dopo, corpo, seguito });
                    if !self.arrivi[dopo] {
                        return Ok(nodi);
                    }
                    b = dopo;
                    continue;
                }
            }
            self.scritti += 1;
            if self.scritti > 4 * blocchi.len() + 64 || self.dentro.len() > 200 {
                return Err(Errore::Grande);
            }
            nodi.push(Nodo::Blocco(b));
            let w = (self.letterali)(blocco);
            let p = |k: usize| w.get(k).copied().ok_or(Errore::Rotto("istruzione corta"));
            let dopo = if let Fusione::Rami(m) = blocco.fusione { Some(self.blocco(m)?) } else { None };
            match blocco.fine.op {
                249 => {
                    let a = self.blocco(p(0)?)?;
                    if !self.passa(b, a, fine, &mut nodi)? {
                        return Ok(nodi);
                    }
                    b = a;
                }
                250 => {
                    let (vero, si, no) = (p(0)?, self.blocco(p(1)?)?, self.blocco(p(2)?)?);
                    let Some(m) = dopo else {
                        // Senza ritrovo, di solito uno dei due se ne va: il pezzo continua con l'altro.
                        let salta = |a: &Self, x: usize| Ok(matches!(a.via(x, fine)?, Via::Salto(_)));
                        let resta = if salta(self, no)? { Some(si) } else if salta(self, si)? { Some(no) } else { None };
                        let uno = if resta == Some(si) { Vec::new() } else { self.ramo(b, si, fine)? };
                        let altro = if resta == Some(no) { Vec::new() } else { self.ramo(b, no, fine)? };
                        nodi.push(Nodo::Se { vero, dopo: None, si: uno, no: altro });
                        match resta {
                            Some(a) if self.passa(b, a, fine, &mut nodi)? => b = a,
                            _ => return Ok(nodi),
                        }
                        continue;
                    };
                    self.dentro.push(Dentro::Rami);
                    let (si, no) = (self.ramo(b, si, dopo)?, self.ramo(b, no, dopo)?);
                    self.dentro.pop();
                    nodi.push(Nodo::Se { vero, dopo, si, no });
                    if !self.arrivi[m] {
                        return Ok(nodi);
                    }
                    b = m;
                }
                251 => {
                    let m = dopo.ok_or(Errore::Rotto("scelta senza ritrovo"))?;
                    let (valore, altro) = (p(0)?, self.blocco(p(1)?)?);
                    let mut casi: Vec<(usize, Vec<u32>)> = Vec::new();
                    for c in w[2..].chunks_exact(2) {
                        let a = self.blocco(c[1])?;
                        match casi.iter_mut().find(|x| x.0 == a) {
                            Some(x) => x.1.push(c[0]),
                            None => casi.push((a, vec![c[0]])),
                        }
                    }
                    if casi.iter().all(|x| x.0 != altro) {
                        casi.push((altro, Vec::new()));
                    }
                    self.nomi += 1;
                    let nome = self.nomi;
                    self.dentro.push(Dentro::Scelta { nome, dopo: m, casi: casi.iter().map(|c| c.0).filter(|c| *c != m).collect() });
                    let mut fatti = Vec::new();
                    for (a, quando) in casi {
                        // Il primo passo entra nel caso: non ci si cade.
                        let mut corpo = Vec::new();
                        self.arrivi[a] = true;
                        if self.blocchi[a].istr.first().is_some_and(|i| i.op == 245) {
                            corpo.push(Nodo::Arco(b, a));
                        }
                        self.cade = None;
                        if a != m {
                            corpo.extend(self.pezzo(a, dopo)?);
                        }
                        fatti.push((a, self.cade.take(), Caso { quando, altrimenti: a == altro, corpo, cade: false }));
                    }
                    self.dentro.pop();
                    nodi.push(Nodo::Scelta { nome, valore, dopo: m, casi: ordina(fatti)? });
                    if !self.arrivi[m] {
                        return Ok(nodi);
                    }
                    b = m;
                }
                252 | 4416 => {
                    nodi.push(Nodo::Salto(Salto::Butta));
                    return Ok(nodi);
                }
                253 => {
                    nodi.push(Nodo::Salto(Salto::Torna(0)));
                    return Ok(nodi);
                }
                254 => {
                    nodi.push(Nodo::Salto(Salto::Torna(p(0)?)));
                    return Ok(nodi);
                }
                // Qui non arriva nessuno.
                _ => return Ok(nodi),
            }
        }
    }
}

/// Un caso che cade in un altro gli va messo subito prima.
fn ordina(casi: Vec<(usize, Option<usize>, Caso)>) -> Esito<Vec<Caso>> {
    let (molti, dopo): (usize, Vec<_>) = (casi.len(), casi.iter().map(|c| c.1).collect());
    let mut casi: Vec<_> = casi.into_iter().map(Some).collect();
    let mut fatti = Vec::new();
    for k in 0..molti {
        // Chi è preceduto da un altro viene dopo di lui.
        if casi[k].as_ref().is_none_or(|c| dopo.contains(&Some(c.0))) {
            continue;
        }
        let mut ora = casi[k].take();
        while let Some((_, cade, mut caso)) = ora {
            ora = cade.and_then(|a| casi.iter_mut().find(|c| c.as_ref().is_some_and(|c| c.0 == a))).and_then(Option::take);
            caso.cade = cade.is_some();
            if caso.cade && ora.is_none() {
                return Err(Errore::Manca("due casi che entrano nello stesso", 0));
            }
            fatti.push(caso);
        }
    }
    if fatti.len() == molti { Ok(fatti) } else { Err(Errore::Rotto("casi in cerchio")) }
}
