//! Le istruzioni sulle immagini. Chi legge e chi scrive un pixel è il motore 3D ([`h3d::immagini`]): qui si dice che cosa si vuole.
use super::conti::CORTA;
use super::*;
use crate::matematica::{b, f, i};
use crate::modulo::{deco, Fatta, Tipo};
use h3d::formati::{Formato, Numeri};
use h3d::immagini::{self, Domanda, Lettore, Lontana, Vista};
use h3d::parola::Parola;

/// Le forme: con quante coordinate si trova un pixel, senza contare il numero dello strato.
const BUFFER: u32 = 5;
const DISEGNO: u32 = 6;
fn coordinate(forma: u32) -> usize {
    [1, 2, 3, 3, 2, 1, 2][forma as usize]
}

/// Il formato che un programma dice di un'immagine, coi numeri della specifica: canali, bit e che numeri sono.
fn scritto(n: u32) -> Option<Formato> {
    use Numeri::*;
    const DIECI: [(u8, u8); 4] = [(0, 10), (10, 10), (20, 10), (30, 2)];
    let float = [(4, 32, Float), (4, 16, Float), (1, 32, Float), (4, 8, Unorm), (4, 8, Snorm), (2, 32, Float), (2, 16, Float), (0, 0, Float), (1, 16, Float)];
    let fissi = [(4, 16), (0, 0), (2, 16), (2, 8), (1, 16), (1, 8)];
    let interi = [(4, 32), (4, 16), (4, 8), (1, 32), (2, 32), (2, 16), (2, 8), (1, 16), (1, 8)];
    let (canali, bit, numeri) = match n {
        8 => return Some(Formato { canali: [(0, 11), (11, 11), (22, 10), (0, 0)], numeri: Float }),
        11 => return Some(Formato { canali: DIECI, numeri: Unorm }),
        34 => return Some(Formato { canali: DIECI, numeri: Uint }),
        1..=9 => float[n as usize - 1],
        10..=15 => (fissi[n as usize - 10].0, fissi[n as usize - 10].1, Unorm),
        16..=20 => ([4, 2, 2, 1, 1][n as usize - 16], [16, 16, 8, 16, 8][n as usize - 16], Snorm),
        21..=29 => (interi[n as usize - 21].0, interi[n as usize - 21].1, Sint),
        30..=33 => (interi[n as usize - 30].0, interi[n as usize - 30].1, Uint),
        35..=39 => (interi[n as usize - 31].0, interi[n as usize - 31].1, Uint),
        _ => return None,
    };
    Some(Formato { canali: [0, 1, 2, 3].map(|k| if k < canali { (k * bit, bit) } else { (0, 0) }), numeri })
}

/// Ciò che si può aggiungere a una lettura: i nomi, 0 se non c'è.
struct Aggiunte {
    piu: u32,
    livello: u32,
    cambia: [u32; 2],
    sposta: u32,
    quattro: u32,
    campione: u32,
    minimo: u32,
}
fn aggiunte(w: &[u32]) -> Esito<Aggiunte> {
    let maschera = w.first().copied().unwrap_or(0);
    let mut resto = w.iter().skip(1).copied();
    // Stanno nell'ordine dei loro bit.
    let mut uno = |bit: u32| if maschera & bit != 0 { resto.next().ok_or(CORTA) } else { Ok(0) };
    Ok(Aggiunte { piu: uno(1)?, livello: uno(2)?, cambia: [uno(4)?, uno(4)?], sposta: uno(8)?.max(uno(16)?), quattro: uno(32)?, campione: uno(64)?, minimo: uno(128)? })
}

impl<'a> Giro<'a, '_> {
    pub(super) fn figura(&mut self, id: u32) -> Esito<[Option<(u32, Quale<'a>)>; 2]> {
        match self.valore(id)? {
            Valore::Figura(v) => Ok(v),
            _ => Err(Errore::Rotto("non è un'immagine")),
        }
    }
    fn vista(&mut self, (chi, quale): (u32, Quale<'a>)) -> Esito<(Vista<'a>, Fatta)> {
        use immagini::Forma::*;
        let (g, p, r) = (self.g, self.p, self.p.risorsa(chi)?);
        let t = if let Tipo::Letta(t) = *p.m.tipo(r.tipo)? { t } else { r.tipo };
        let Tipo::Immagine(f) = *p.m.tipo(t)? else { return Err(Errore::Rotto("non è un'immagine")) };
        let forma = *[Riga, Piana, Solida, Cubo, Piana, Memoria, Piana].get(f.forma as usize).ok_or(Errore::Manca("un'immagine di questa forma", f.forma))?;
        let figura = self.mondo.immagine(g, &r, quale)?;
        // Chi scrive un'immagine di solito ne dice il formato.
        let detto = || {
            let q = scritto(f.formato).filter(|_| f.diretta)?;
            let bit = q.canali.iter().map(|c| (c.0 + c.1) as u32).max()?;
            immagini::come(&q, if forma == Memoria { bit.div_ceil(8) } else { q.parole() * 4 }, [0, 1, 2, 3], false, false)
        };
        let come = figura.nota.or_else(detto).map_or_else(|| Parola::Viva(figura.ferma.at(figura.posto + immagini::COME)), Parola::Nota);
        let scritta = f.diretta && f.forma != DISEGNO && p.m.deco(chi, deco::NON_SCRITTO).is_none();
        let intera = matches!(p.m.tipo(f.valore)?, Tipo::Intero(..));
        Ok((Vista { g, mem: if scritta { figura.viva } else { figura.ferma }, chi: figura.ferma, posto: figura.posto, come, forma, fila: f.fila, intera }, f))
    }
    fn lettore(&mut self, (chi, quale): (u32, Quale<'a>)) -> Esito<Lettore<'a>> {
        let r = self.p.risorsa(chi)?;
        let q = self.mondo.lettore(self.g, &r, quale)?;
        Ok(Lettore { stato: q.nota.map_or_else(|| Parola::Viva(q.ferma.at(q.posto)), Parola::Nota), resto: Some((q.ferma, q.posto)) })
    }

    /// Fino a quattro numeri, gli altri zero.
    fn quattro(&mut self, id: u32) -> Esito<[U<'a>; 4]> {
        let v = self.numeri(id)?;
        Ok(core::array::from_fn(|k| v.get(k).copied().unwrap_or(self.g.k(0))))
    }
    fn float(&mut self, id: u32) -> Esito<Option<F<'a>>> {
        if id == 0 { Ok(None) } else { self.uno(id).map(|v| Some(f(v))) }
    }
    /// Il punto dove si legge un'immagine. `proietta`: diviso per il numero che viene dopo le coordinate, che si dà a parte.
    fn punto(&mut self, id: u32, forma: u32, proietta: bool) -> Esito<([F<'a>; 4], Option<F<'a>>)> {
        let mut v = self.quattro(id)?.map(f);
        if !proietta {
            return Ok((v, None));
        }
        let n = coordinate(forma);
        let q = *v.get(n).ok_or(ROTTO)?;
        v[..n].iter_mut().for_each(|v| *v = *v / q);
        Ok((v, Some(q)))
    }
    /// Quanto cambia il punto andando di lato e in giù di un pixel. Nei pixel accanto vale la risposta di questo.
    fn cambiano(&mut self, x: &Istr, id: u32, forma: u32, proietta: bool) -> Esito<[[F<'a>; 3]; 2]> {
        if let (true, (chi, Some(c))) = (self.punto > 0, self.cambiata) {
            if chi == x.id {
                return Ok(c);
            }
        }
        if let Some(n) = &mut self.nota {
            n.radici.push(id);
        }
        let prima = (self.punto, self.diverso);
        self.punto = 0;
        let (qui, _) = self.punto(id, forma, proietta)?;
        let mut c = [[self.g.k(0.0); 3]; 2];
        for (asse, c) in c.iter_mut().enumerate() {
            (self.punto, self.diverso) = (asse + 1, false);
            let (la, _) = self.punto(id, forma, proietta)?;
            if self.diverso {
                *c = [0, 1, 2].map(|k| la[k] - qui[k]);
            }
        }
        (self.punto, self.diverso) = prima;
        self.cambiata = (x.id, Some(c));
        Ok(c)
    }
    /// Il pixel che dice un'istruzione, e il suo campione.
    fn intero(&mut self, id: u32, fatta: &Fatta, sposta: u32, campione: u32) -> Esito<([U<'a>; 4], Option<U<'a>>)> {
        let mut v = self.quattro(id)?;
        if sposta != 0 {
            let s = self.quattro(sposta)?;
            (0..coordinate(fatta.forma)).for_each(|k| v[k] = v[k] + s[k]);
        }
        if fatta.forma == DISEGNO {
            // Il pixel che si sta colorando.
            for (k, v) in v.iter_mut().enumerate().take(2) {
                let qui = self.mondo.entra(self.g, &Numero { interno: Some((15, k as u32)), ..Numero::default() }, self.punto, None)?;
                *v = *v + f(qui).i().bits::<u32>();
            }
        }
        let campione = if fatta.campioni && campione != 0 { Some(self.uno(campione)?) } else { fatta.campioni.then(|| self.g.k(0)) };
        Ok((v, campione))
    }

    pub(super) fn immagine(&mut self, op: u16, x: &Istr, w: &[u32]) -> Esito<Vec<U<'a>>> {
        let (g, p) = (self.g, self.p);
        let q = |k: usize| w.get(k).copied().ok_or(CORTA);
        let [chi, lettore] = self.figura(q(0)?)?;
        let (vista, fatta) = self.vista(chi.ok_or(ROTTO)?)?;
        let n = coordinate(fatta.forma);
        let molti = p.larghi(x.tipo)? as usize;
        let mut v = match op {
            95 | 98 => {
                let a = aggiunte(w.get(2..).unwrap_or(&[]))?;
                let (dove, campione) = self.intero(q(1)?, &fatta, a.sposta, a.campione)?;
                let livello = if a.livello != 0 && fatta.forma != BUFFER { Some(self.uno(a.livello)?) } else { None };
                if !self.vero() { Vec::new() } else { vista.pixel(dove, livello, campione).to_vec() }
            }
            103 | 104 => {
                let livello = if op == 103 { Some(self.uno(q(1)?)?) } else { None };
                // Ogni livello ha almeno un pixel, ma non quelli di un'immagine che non c'è.
                let c_e = livello.map(|_| vista.lati(None)[0].ne(0));
                let lati = vista.lati(livello).map(|v| c_e.map_or(v, |c| c.sel(v, 0)));
                let mut v = lati[..if fatta.forma == 3 { 2 } else { n }].to_vec();
                v.extend(fatta.fila.then(|| vista.strati()));
                v
            }
            106 => vec![vista.livelli()],
            107 => vec![vista.campioni()],
            _ => {
                let (raccoglie, proietta, confronta) = (matches!(op, 96 | 97), matches!(op, 91..=94), matches!(op, 89 | 90 | 93 | 94 | 97));
                let a = if op == 105 { aggiunte(&[])? } else { aggiunte(w.get(if raccoglie || confronta { 3 } else { 2 }..).unwrap_or(&[]))? };
                let lettore = self.lettore(lettore.ok_or(ROTTO)?)?;
                let (punto, diviso) = self.punto(q(1)?, fatta.forma, proietta)?;
                let riferimento = if confronta { self.float(q(2)?)?.map(|r| diviso.map_or(r, |q| r / q)) } else { None };
                let lontana = if matches!(op, 87 | 89 | 91 | 93 | 105) {
                    Some(Lontana::Cambia(self.cambiano(x, q(1)?, fatta.forma, proietta)?))
                } else if a.cambia[0] != 0 {
                    let [dx, dy] = [self.quattro(a.cambia[0])?, self.quattro(a.cambia[1])?].map(|c| [0, 1, 2].map(|k| f(c[k])));
                    Some(Lontana::Cambia([dx, dy]))
                } else {
                    self.float(a.livello)?.map(Lontana::Livello)
                };
                let mut sposta = Vec::new();
                for id in [a.sposta, a.quattro].into_iter().filter(|id| *id != 0) {
                    // Uno solo, o uno per ognuno dei quattro pixel che si raccolgono.
                    let v = self.numeri(id)?;
                    let largo = if id == a.quattro { 2 } else { v.len() };
                    sposta.extend(v.chunks(largo).map(|c| core::array::from_fn(|k| c.get(k).map_or(g.k(0), |v| i(*v)))));
                }
                let d = Domanda { punto, lontana, piu: self.float(a.piu)?, minimo: self.float(a.minimo)?, sposta: sposta.first().copied() };
                if !self.vero() {
                    Vec::new()
                } else if raccoglie {
                    let campo = if confronta { 0 } else { p.costante(q(2)?)? & 3 };
                    if a.quattro == 0 {
                        vista.quattro(&lettore, &d, campo, riferimento).to_vec()
                    } else {
                        sposta.into_iter().map(|s| vista.quattro(&lettore, &Domanda { sposta: Some(s), ..d }, campo, riferimento)[3]).collect()
                    }
                } else if op == 105 {
                    vista.quale_livello(&lettore, &d).map(b).to_vec()
                } else if let Some(r) = riferimento {
                    vec![b(vista.ombra(&lettore, &d, r))]
                } else {
                    vista.leggi(&lettore, &d).to_vec()
                }
            }
        };
        v.resize(molti, g.k(0));
        Ok(v)
    }

    /// Il posto in memoria di un pixel, per le operazioni in un colpo solo.
    pub(super) fn pixel(&mut self, x: &Istr, w: &[u32]) -> Esito<Luogo<'a>> {
        let q = |k: usize| w.get(k).copied().ok_or(CORTA);
        let Tipo::Puntatore(_, tipo) = *self.p.m.tipo(x.tipo)? else { return Err(ROTTO) };
        let Base::Risorsa(chi, quale) = self.luogo(q(0)?)?.base else { return Err(Errore::Rotto("non è un'immagine")) };
        let (vista, fatta) = self.vista((chi, quale))?;
        let (dove, campione) = self.intero(q(1)?, &fatta, 0, q(2)?)?;
        let (byte, dentro) = vista.dove(dove, None, campione);
        Ok(Luogo { tipo, base: Base::Pixel(vista.mem, byte, dentro.mask()) })
    }
    pub(super) fn scrivi_pixel(&mut self, w: &[u32]) -> Esito<()> {
        let q = |k: usize| w.get(k).copied().ok_or(CORTA);
        let [chi, _] = self.figura(q(0)?)?;
        let (vista, fatta) = self.vista(chi.ok_or(ROTTO)?)?;
        let (dove, _) = self.intero(q(1)?, &fatta, 0, 0)?;
        let colore = self.quattro(q(2)?)?;
        match &mut self.nota {
            Some(n) => n.scrive = true,
            None => self.se_si_vede(None, || vista.scrivi(dove, colore)),
        }
        Ok(())
    }
}
