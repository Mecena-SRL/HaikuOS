//! Un programma pronto da tradurre: un ingresso del modulo, le sue costanti col loro valore, le sue funzioni in forma d'albero, ciò che
//! entra e ciò che esce.
use crate::modulo::{classe, deco, Errore, Esito, Ingresso, Istr, Modulo, Tipo, ROTTO};
use crate::rami::{albero, Nodo};
use crate::traduci::{Giro, Mondo, Studio, Vuoto};
use crate::U;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::{sync::Arc, vec, vec::Vec};
use h3d::programmi::{Forma, Geometria, Salvati, SALVATE};
use haiku_gpu::typed::{Shader, Writer};
use haiku_gpu::{cpu, GROUP};

/// Come un numero va da un vertice all'altro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sfuma {
    /// In prospettiva.
    #[default]
    Liscio,
    /// In linea retta sullo schermo.
    Dritto,
    /// Quello del primo vertice.
    Piatto,
}

/// In che punto del pixel arriva, se un pixel ha più campioni.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Punto {
    #[default]
    Centro,
    /// Uno che il triangolo copre di sicuro.
    Coperto,
    /// In ogni campione: il programma gira una volta per ognuno.
    Campione,
}

/// Un numero che entra nel programma o ne esce.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Numero {
    /// Uno di quelli che dà o riceve chi disegna: quale (`BuiltIn`), e che pezzo.
    pub interno: Option<(u32, u32)>,
    /// Se no, il suo posto: quattro numeri per `Location`.
    pub posto: u32,
    /// Di che vertice, per un programma di geometria: gli entrano quelli di tutta la figura. E di quale delle file che crea; per uno di
    /// pixel, 1 è il secondo colore, quello che pesa.
    pub vertice: u32,
    pub fila: u32,
    pub sfuma: Sfuma,
    pub punto: Punto,
}

/// Una risorsa che il programma nomina.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Risorsa {
    pub variabile: u32,
    pub gruppo: u32,
    pub legame: u32,
    /// Tipo di ciò che c'è, e quante di fila (0 = quante ne servono).
    pub tipo: u32,
    pub quante: u32,
    pub classe: u32,
}

/// I numeri che stanno in un tipo, da 32 bit l'uno. Chi non è fatto di numeri ne ha [`OPACO`].
pub(crate) const OPACO: u32 = !0;
/// Modo di un programma: ciò che esce va anche in memoria.
const SALVA: u32 = 11;
/// Che programma è quello di geometria (`ExecutionModel`).
const GEOMETRIA: u32 = 3;
/// Numeri che un programma può tenere fra le sue variabili.
const VARIABILI: u32 = 1 << 16;

pub struct Programma<'m> {
    pub(crate) m: &'m Modulo,
    pub ingresso: &'m Ingresso,
    pub(crate) costanti: Vec<Option<Arc<[u32]>>>,
    larghi: Vec<u32>,
    pub(crate) alberi: BTreeMap<u32, (usize, Vec<Nodo>)>,
    /// Ciò che entra e ciò che esce, coi posti in cui il programma lo tiene.
    pub(crate) entrano: Vec<(u32, Numero)>,
    escono: Vec<(u32, Numero)>,
    /// I posti di ciò che esce con un valore già dall'inizio.
    valgono: BTreeSet<u32>,
    /// Ciò che esce e va anche in memoria: il suo posto, in quale memoria, a che parola di ogni vertice. E di ogni memoria quante ne ha
    /// un vertice, e di che fila è.
    salvati: Vec<(u32, [u32; 2])>,
    passi: [u32; SALVATE],
    file: [u32; SALVATE],
    /// Il primo posto delle variabili di tutto il programma, e quanti posti sono.
    pub(crate) posti: BTreeMap<u32, u32>,
    pub(crate) molti: u32,
    /// Le variabili divise fra i fili di un blocco: da che parola, e quante parole in tutto.
    pub(crate) divise: BTreeMap<u32, u32>,
    pub(crate) parole_divise: u32,
    pub(crate) studio: Studio,
}

impl<'m> Programma<'m> {
    /// `valori` cambia le costanti che l'app può scegliere: numero e parola.
    pub fn nuovo(m: &'m Modulo, ingresso: &'m Ingresso, valori: &[(u32, u32)]) -> Esito<Programma<'m>> {
        let mut p = Programma {
            m,
            ingresso,
            costanti: vec![None; m.def.len()],
            larghi: vec![0; m.def.len()],
            alberi: BTreeMap::new(),
            entrano: Vec::new(),
            escono: Vec::new(),
            valgono: BTreeSet::new(),
            salvati: Vec::new(),
            passi: [0; SALVATE],
            file: [0; SALVATE],
            posti: BTreeMap::new(),
            molti: 1,
            divise: BTreeMap::new(),
            parole_divise: 0,
            studio: Studio::default(),
        };
        for i in &m.globali {
            p.globale(i, valori)?;
        }
        for (k, f) in m.funzioni.iter().enumerate() {
            // Solo quelle che servono: chi manca qualcosa può stare in un'altra.
            if p.alberi.contains_key(&f.nome) {
                return Err(Errore::Rotto("due funzioni con lo stesso nome"));
            }
            p.alberi.insert(f.nome, (k, Vec::new()));
        }
        let mut da_fare = vec![ingresso.funzione];
        while let Some(n) = da_fare.pop() {
            let k = p.alberi.get(&n).ok_or(Errore::Rotto("funzione sconosciuta"))?.0;
            if p.alberi[&n].1.is_empty() {
                let f = &m.funzioni[k];
                let a = albero(f, &|b| m.di(&b.fine).to_vec())?;
                p.alberi.insert(n, (k, a));
                da_fare.extend(f.blocchi.iter().flat_map(|b| &b.istr).filter(|i| i.op == 57).filter_map(|i| m.di(i).first()));
            }
        }
        p.studio = Giro::studia(&p)?;
        Ok(p)
    }

    /// Scrive il programma con `g`, dentro il mondo dato. Restituisce ciò che esce, nell'ordine di [`Programma::escono`], e se il
    /// pixel si butta.
    pub fn scrivi<'a>(&self, g: &'a Writer, mondo: &dyn Mondo<'a>) -> Esito<(Vec<U<'a>>, U<'a>)> {
        Giro::scrivi(self, g, mondo)
    }
    pub fn entrano(&self) -> impl Iterator<Item = Numero> + '_ {
        self.entrano.iter().filter(|e| self.studio.letto(e.0)).map(|e| e.1)
    }
    /// Tutto ciò che dice che può entrare, anche se poi non lo legge.
    pub fn dichiara(&self) -> impl Iterator<Item = Numero> + '_ {
        self.entrano.iter().map(|e| e.1)
    }
    /// Quelli a cui dà un valore: chi scrive un vertice di solito dichiara anche le distanze da chi taglia, e non le tocca.
    pub fn escono(&self) -> impl Iterator<Item = Numero> + '_ {
        self.usciti().map(|e| e.1)
    }
    pub(crate) fn usciti(&self) -> impl Iterator<Item = &(u32, Numero)> {
        self.escono.iter().filter(|e| self.valgono.contains(&e.0) || self.studio.scritto(e.0))
    }
    /// I numeri da salvare in memoria: per ognuno, quale di [`Programma::escono`] è (niente, se nessuno gli dà un valore).
    pub fn salvati(&self) -> (Vec<Option<usize>>, Salvati) {
        let quali = self.salvati.iter().map(|s| self.usciti().position(|e| e.0 == s.0)).collect();
        (quali, Salvati { quali: self.salvati.iter().map(|s| s.1).collect(), passi: self.passi, file: self.file })
    }
    /// Il programma può buttare dei pixel?
    pub fn butta(&self) -> bool {
        self.studio.butta
    }
    /// Scrive nella memoria dell'app?
    pub fn scrive(&self) -> bool {
        self.studio.scrive
    }
    /// Il suo ingresso chiede di essere eseguito in quel modo (`ExecutionMode`)?
    pub fn modo(&self, quale: u32) -> bool {
        self.m.modo(self.ingresso.funzione, quale).is_some()
    }
    /// Che cosa vuole e che cosa crea un programma di geometria, se si disegna quella fila.
    pub fn geometria(&self, disegna: u32) -> Option<Geometria> {
        let trova = |quali: &[(u32, u32)]| quali.iter().find(|q| self.modo(q.0)).map(|q| q.1);
        let numero = |q| self.m.modo(self.ingresso.funzione, q).and_then(|w| w.first().copied());
        let forma = match trova(&[(27, 1), (28, 2), (29, 3)])? {
            1 => Forma::Punti,
            2 => Forma::Linee,
            _ => Forma::Triangoli,
        };
        let entrano = trova(&[(19, 1), (20, 2), (21, 4), (22, 3), (23, 6)])?;
        // Chi dà vertici a una fila la nomina con una costante.
        let usate = self.alberi.values().filter(|a| !a.1.is_empty()).flat_map(|a| &self.m.funzioni[a.0].blocchi).flat_map(|b| &b.istr);
        let nominate = usate.filter(|i| matches!(i.op, 220 | 221)).filter_map(|i| self.costante(*self.m.di(i).first()?).ok());
        let file = nominate.fold(disegna, u32::max).checked_add(1)?;
        let e = Geometria { entrano, giri: numero(0).unwrap_or(1), vertici: numero(26)?, forma, file, disegna };
        Some(e).filter(|_| self.ingresso.modello == GEOMETRIA && file <= SALVATE as u32)
    }
    /// Fili di un blocco nelle tre direzioni, per un programma di calcolo.
    pub fn blocco(&self) -> [u32; 3] {
        // Una costante decorata vince su ciò che c'è scritto.
        let interna = self.m.globali.iter().find(|i| matches!(i.op, 44 | 51) && self.m.deco(i.id, deco::INTERNO) == Some(25));
        if let Some(Ok(v)) = interna.and_then(|i| self.costanti[i.id as usize].as_deref()).map(<[u32; 3]>::try_from) {
            return v;
        }
        let f = self.ingresso.funzione;
        let nomi = self.m.modo(f, 38).map(|w| w.iter().map(|&id| self.costante(id).unwrap_or(1)).collect::<Vec<_>>());
        let v = nomi.or_else(|| self.m.modo(f, 17).map(<[u32]>::to_vec)).unwrap_or_default();
        [0, 1, 2].map(|k| v.get(k).copied().unwrap_or(1))
    }

    /// Le risorse di tutto il modulo.
    pub fn risorse(&self) -> impl Iterator<Item = Risorsa> + '_ {
        self.m.globali.iter().filter(|i| i.op == 59).filter_map(|i| self.risorsa(i.id).ok())
    }
    pub(crate) fn risorsa(&self, id: u32) -> Esito<Risorsa> {
        let i = self.m.def.get(id as usize).filter(|i| i.op == 59).ok_or(ROTTO)?;
        let Tipo::Puntatore(c, mut tipo) = *self.m.tipo(i.tipo)? else { return Err(ROTTO) };
        if !matches!(c, classe::RISORSA | classe::UNIFORME | classe::MEMORIA) {
            return Err(ROTTO);
        }
        let mut quante = 1u32;
        loop {
            match *self.m.tipo(tipo)? {
                Tipo::Array(t, n) => (tipo, quante) = (t, quante.saturating_mul(self.costante(n)?)),
                Tipo::Aperto(t) => (tipo, quante) = (t, 0),
                _ => break,
            }
        }
        let d = |q| self.m.deco(id, q).unwrap_or(0);
        Ok(Risorsa { variabile: id, gruppo: d(deco::GRUPPO), legame: d(deco::LEGAME), tipo, quante, classe: c })
    }

    /// Una costante di una parola sola, come la lunghezza di un array.
    pub(crate) fn costante(&self, id: u32) -> Esito<u32> {
        self.costanti.get(id as usize).and_then(|c| c.as_ref()?.first().copied()).ok_or(Errore::Rotto("non è una costante"))
    }
    /// Quanti numeri ci sono in un tipo.
    pub(crate) fn larghi(&self, t: u32) -> Esito<u32> {
        self.larghi.get(t as usize).copied().filter(|n| *n != OPACO).ok_or(Errore::Manca("un valore che non è fatto di numeri", t))
    }

    fn globale(&mut self, i: &Istr, valori: &[(u32, u32)]) -> Esito<()> {
        let w = self.m.di(i);
        let scelto = || self.m.deco(i.id, deco::SPEC).and_then(|s| valori.iter().find(|v| v.0 == s)).map(|v| v.1);
        let vero = |v: bool| if v { !0 } else { 0u32 };
        let costante: Vec<u32> = match i.op {
            // I tipi.
            19..=33 => {
                let l = |t: &u32| self.larghi[*t as usize] as u64;
                let n = match self.m.tipo(i.id)? {
                    Tipo::Vuoto => 0,
                    Tipo::Bool => 1,
                    Tipo::Intero(32, _) | Tipo::Virgola(32) => 1,
                    Tipo::Vettore(t, n) | Tipo::Matrice(t, n) => l(t) * *n as u64,
                    Tipo::Array(t, n) => l(t).saturating_mul(self.costante(*n)? as u64),
                    Tipo::Struttura(t) => t.iter().map(l).fold(0, u64::saturating_add),
                    _ => OPACO as u64,
                };
                self.larghi[i.id as usize] = n.min(OPACO as u64) as u32;
                return Ok(());
            }
            41 => vec![!0],
            42 => vec![0],
            48 | 49 => vec![vero(scelto().map_or(i.op == 48, |v| v != 0))],
            43 => w.to_vec(),
            50 => {
                let mut v = w.to_vec();
                if let (Some(s), Some(v)) = (scelto(), v.first_mut()) {
                    *v = s;
                }
                v
            }
            44 | 51 => {
                let mut v = Vec::new();
                for id in w {
                    v.extend_from_slice(self.costanti.get(*id as usize).and_then(|c| c.as_deref()).ok_or(ROTTO)?);
                }
                v
            }
            1 | 46 => vec![0; self.larghi(i.tipo).unwrap_or(0).min(VARIABILI) as usize],
            4461 | 4462 => {
                let uno = self.costanti.get(*w.first().ok_or(ROTTO)? as usize).and_then(|c| c.as_deref()).filter(|u| !u.is_empty()).ok_or(ROTTO)?;
                let n = self.larghi(i.tipo)?.min(VARIABILI) as usize;
                uno.iter().copied().cycle().take(n).collect()
            }
            52 => self.conta(i)?,
            59 => return self.variabile(i),
            _ => return Ok(()),
        };
        if costante.len() != self.larghi(i.tipo)? as usize {
            // Di un tipo che non sappiamo ancora tenere: chi la usa lo dirà.
            return Ok(());
        }
        self.costanti[i.id as usize] = Some(costante.into());
        Ok(())
    }

    /// Una costante calcolata: si scrive il conto e lo si fa eseguire all'interprete.
    fn conta(&self, i: &Istr) -> Esito<Vec<u32>> {
        let n = self.larghi(i.tipo)? as usize;
        let mut esito = Ok(());
        let s = Shader::write(1, |g| {
            esito = Giro::conta(self, g, i).map(|v| v.into_iter().take(n).enumerate().for_each(|(k, v)| g.buf(0).put(k as u32, v)));
        });
        esito?;
        let mut v = vec![0; n.max(1)];
        s.code().and_then(|c| cpu::run_code(c, &[], &mut [&mut v], 1)).map_err(|_| Errore::Rotto("costante"))?;
        v.truncate(n);
        Ok(v)
    }

    fn variabile(&mut self, i: &Istr) -> Esito<()> {
        let Tipo::Puntatore(c, t) = *self.m.tipo(i.tipo)? else { return Err(ROTTO) };
        // Un modulo può avere le variabili di un altro ingresso.
        if matches!(c, classe::ENTRA | classe::ESCE) && !self.ingresso.variabili.contains(&i.id) {
            return Ok(());
        }
        match c {
            classe::ENTRA | classe::ESCE | classe::PRIVATA => {
                let (da, n) = (self.molti, self.larghi(t)?);
                self.molti = da.saturating_add(n);
                if self.molti > VARIABILI {
                    return Err(Errore::Grande);
                }
                self.posti.insert(i.id, da);
                if c != classe::PRIVATA {
                    let mut numeri = Vec::new();
                    // A un programma di geometria arriva una fila, con un vertice dopo l'altro.
                    match *self.m.tipo(t)? {
                        Tipo::Array(e, n) if c == classe::ENTRA && self.ingresso.modello == GEOMETRIA => {
                            (0..self.costante(n)?).try_for_each(|vertice| self.numera(e, i.id, vertice, &mut numeri))?;
                        }
                        _ => self.numera(t, i.id, 0, &mut numeri)?,
                    }
                    let numeri = numeri.into_iter().enumerate().map(|(k, v)| (da + k as u32, v));
                    if self.m.di(i).len() > 1 {
                        self.valgono.extend(da..da + n);
                    }
                    if c == classe::ENTRA {
                        self.entrano.extend(numeri);
                    } else {
                        self.escono.extend(numeri);
                        self.salva(i.id, t, da)?;
                    }
                }
            }
            classe::BLOCCO => {
                self.divise.insert(i.id, self.parole_divise);
                self.parole_divise = self.parole_divise.saturating_add(self.larghi(t)?);
                if self.parole_divise > GROUP {
                    return Err(Errore::Grande);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Ciò che di una variabile che esce va in memoria: chi dice da che byte comincia, un numero dopo l'altro.
    fn salva(&mut self, var: u32, t: u32, da: u32) -> Esito<()> {
        let m = self.m;
        if m.modo(self.ingresso.funzione, SALVA).is_none() || self.larghi(t)? == 0 {
            return Ok(());
        }
        let mut metti = |d: &dyn Fn(u32) -> Option<u32>, fila: u32, [posto, n]: [u32; 2]| {
            let (Some(byte), Some(passo)) = (d(deco::DA), d(deco::SALVA_PASSO).filter(|p| *p > 0)) else { return Ok(()) };
            let quale = d(deco::SALVA_IN).unwrap_or(0).saturating_add(fila);
            *self.passi.get_mut(quale as usize).ok_or(Errore::Rotto("una memoria di troppo per i vertici"))? = passo / 4;
            self.file[quale as usize] = d(deco::FILA).unwrap_or(0);
            self.salvati.extend((0..n).map(|k| (posto + k, [quale, byte / 4 + k])));
            Ok(())
        };
        let suo = |q| m.deco(var, q);
        if suo(deco::DA).is_some() {
            return metti(&suo, 0, [da, self.larghi[t as usize]]);
        }
        // Una struttura, o una fila di strutture: ognuna va nella memoria dopo.
        let (mut uno, mut quante) = (t, 1);
        while let Tipo::Array(e, n) = *m.tipo(uno)? {
            (uno, quante) = (e, quante * self.costanti[n as usize].as_ref().map_or(0, |c| c[0]));
        }
        let Tipo::Struttura(membri) = m.tipo(uno)? else { return Ok(()) };
        let mut posto = da;
        for fila in 0..quante {
            for (k, &e) in (0..).zip(membri) {
                let n = self.larghi[e as usize];
                metti(&|q| m.deco_membro(uno, k, q).or_else(|| m.deco(uno, q)).or_else(|| suo(q)), fila, [posto, n])?;
                posto += n;
            }
        }
        Ok(())
    }

    /// I numeri di una variabile che entra o esce, uno per uno.
    fn numera(&self, t: u32, id: u32, vertice: u32, numeri: &mut Vec<Numero>) -> Esito<()> {
        let d = |q| self.m.deco(id, q);
        let numero = come(d, Numero { vertice, ..Default::default() });
        match d(deco::INTERNO) {
            Some(q) => numeri.extend((0..self.larghi(t)?).map(|k| Numero { interno: Some((q, k)), ..numero })),
            None => self.cammina(t, &mut Numero { posto: d(deco::POSTO).unwrap_or(0) * 4 + d(deco::PEZZO).unwrap_or(0), ..numero }, numeri)?,
        }
        Ok(())
    }
    /// Percorre un tipo mettendo i numeri ai loro posti. `da` resta sulla prima `Location` libera.
    fn cammina(&self, t: u32, da: &mut Numero, numeri: &mut Vec<Numero>) -> Esito<()> {
        match self.m.tipo(t)? {
            Tipo::Vettore(..) | Tipo::Bool | Tipo::Intero(..) | Tipo::Virgola(_) => {
                numeri.extend((0..self.larghi(t)?).map(|k| Numero { posto: da.posto + k, ..*da }));
                da.posto = (da.posto & !3) + 4;
            }
            Tipo::Matrice(c, n) => (0..*n).try_for_each(|_| self.cammina(*c, da, numeri))?,
            Tipo::Array(e, n) => {
                let pezzo = da.posto & 3;
                for _ in 0..self.costante(*n)?.min(VARIABILI) {
                    da.posto = da.posto & !3 | pezzo;
                    self.cammina(*e, da, numeri)?;
                }
            }
            Tipo::Struttura(membri) => {
                for (k, &e) in membri.iter().enumerate() {
                    let d = |q| self.m.deco_membro(t, k as u32, q);
                    if let Some(q) = d(deco::INTERNO) {
                        let fila = d(deco::FILA).unwrap_or(da.fila);
                        numeri.extend((0..self.larghi(e)?).map(|k| Numero { interno: Some((q, k)), fila, ..*da }));
                        continue;
                    }
                    let prima = *da;
                    if let Some(l) = d(deco::POSTO) {
                        da.posto = l * 4;
                    }
                    da.posto += d(deco::PEZZO).unwrap_or(0);
                    *da = come(d, *da);
                    self.cammina(e, da, numeri)?;
                    (da.sfuma, da.punto, da.fila) = (prima.sfuma, prima.punto, prima.fila);
                }
            }
            _ => return Err(Errore::Manca("una variabile di questo tipo", t)),
        }
        Ok(())
    }
}

/// `n`, che va dai vertici ai pixel come dicono le decorazioni di chi lo dichiara, se ne ha.
fn come(d: impl Fn(u32) -> Option<u32>, n: Numero) -> Numero {
    let trova = |q: u32| d(q).is_some();
    let sfuma = if trova(deco::PIATTO) { Sfuma::Piatto } else if trova(deco::SENZA_PROSPETTIVA) { Sfuma::Dritto } else { n.sfuma };
    let punto = if trova(deco::CAMPIONE) { Punto::Campione } else if trova(deco::COPERTO) { Punto::Coperto } else { n.punto };
    Numero { sfuma, punto, fila: d(deco::FILA).or_else(|| d(deco::SECONDO)).unwrap_or(n.fila), ..n }
}

/// Un mondo in cui tutto vale zero: basta per studiare un programma e per contare le sue costanti.
pub(crate) const VUOTO: Vuoto = Vuoto;
