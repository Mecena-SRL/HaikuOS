//! Le istruzioni una per una: conti, memoria, chiamate.
use super::*;
use crate::matematica::{b, f, glsl, i, somma, spezza};
use crate::modulo::{classe, deco, Tipo};
use haiku_gpu::AtomOp;

pub(super) const CORTA: Errore = Errore::Rotto("istruzione corta");
/// Quanti numeri si possono scegliere con un indice.
const SCELTE: u32 = 4096;
/// Dei vettori nella memoria dell'app, se nessuno dice altro.
const FITTA: Forma = Forma { numeri: 4, colonne: 0, righe: false };

/// Chi cambia qualcosa, o non si può fare due volte.
fn una_volta(op: u16) -> bool {
    matches!(op, 227 | 229..=242 | 5614 | 5615 | 6035)
}

impl<'a, 'p> Giro<'a, 'p> {
    // ---- Nomi e valori.

    fn dipende(&mut self, da: u32) {
        let chi = self.corrente;
        if let Some(n) = &mut self.nota {
            if chi != 0 {
                n.archi.push((chi, da));
            }
        }
    }
    /// Un nome per chi scrive una variabile: dipendono da lui tutte quelle che tocca.
    fn inventa(&mut self) {
        self.nomi += 1;
        self.corrente = self.nomi;
    }

    pub(super) fn metti(&mut self, id: u32, punto: usize, v: Option<Valore<'a>>) -> Esito<()> {
        let k = id as usize;
        if punto > 0 {
            match &v {
                Some(v) => _ = self.valori_vicini[punto - 1].insert(id, v.clone()),
                None => _ = self.valori_vicini[punto - 1].remove(&id),
            }
        }
        let Some(mut v) = v.or_else(|| self.valori[k].clone()) else { return Ok(()) };
        // Chi serve anche fuori di qui va pure in un registro che lì vale ancora.
        if let Some(var) = self.fughe.get(&(id, punto)) {
            var.iter().zip(v.registri()).for_each(|(r, v)| r.set(*v));
        }
        if punto == 0 {
            self.nato[k] = *self.aperti.last().unwrap();
            if let Some(n) = &mut self.nota {
                n.nati.insert(id, (*self.funzioni.last().unwrap_or(&0), v.registri().len()));
            }
            self.valori[k] = Some(v);
        }
        Ok(())
    }

    pub(super) fn valore(&mut self, id: u32) -> Esito<Valore<'a>> {
        let k = id as usize;
        if let Some(c) = self.p.costanti.get(k).ok_or(ROTTO)? {
            return Ok(Valore::Numeri(c.iter().map(|v| self.g.k(*v)).collect()));
        }
        if self.valori[k].is_none() {
            return self.globale(id).map(Valore::Luogo);
        }
        self.dipende(id);
        let (mut ambito, mut aperto) = (self.nato[k], true);
        while !self.aperti.contains(&ambito) {
            let (su, cornice) = self.ambiti[ambito];
            (ambito, aperto) = (su, false);
            if let Some(n) = &mut self.nota {
                match cornice {
                    None => _ = n.fughe.insert(id),
                    Some(c) => n.sospesi.push((id, c)),
                }
            }
        }
        let vicino = if self.punto > 0 { self.valori_vicini[self.punto - 1].get(&id) } else { None };
        self.diverso |= vicino.is_some();
        let mut v = vicino.or(self.valori[k].as_ref()).cloned().ok_or(ROTTO)?;
        if !aperto && self.vero() {
            let da = self.fughe.get(&(id, if vicino.is_some() { self.punto } else { 0 })).ok_or(ROTTO)?;
            v.registri().into_iter().zip(da).for_each(|(v, r)| *v = r.live());
        }
        Ok(v)
    }
    pub(super) fn numeri(&mut self, id: u32) -> Esito<Vec<U<'a>>> {
        match self.valore(id)? {
            Valore::Numeri(v) => Ok(v),
            _ => Err(Errore::Manca("un puntatore usato come numero", id)),
        }
    }
    pub(super) fn uno(&mut self, id: u32) -> Esito<U<'a>> {
        self.numeri(id)?.first().copied().ok_or(ROTTO)
    }
    pub(super) fn luogo(&mut self, id: u32) -> Esito<Luogo<'a>> {
        match self.valore(id)? {
            Valore::Luogo(l) => Ok(l),
            _ => Err(Errore::Rotto("non è un puntatore")),
        }
    }

    /// Una variabile di tutto il programma.
    fn globale(&mut self, id: u32) -> Esito<Luogo<'a>> {
        let p = self.p;
        let x = p.m.def[id as usize];
        let Tipo::Puntatore(c, tipo) = *p.m.tipo(x.tipo)? else { return Err(Errore::Rotto("valore usato prima di nascere")) };
        let base = if let Some(s) = p.posti.get(&id) {
            Base::Posti(*s, Vec::new())
        } else if let Some(d) = p.divise.get(&id) {
            Base::Divisa(*d, None)
        } else if c == classe::COSTANTI {
            Base::App(App { mem: self.mondo.costanti(self.g)?, viva: false, piu: 0, giu: None, forma: FITTA })
        } else if x.op == 59 {
            Base::Risorsa(id, Quale::default())
        } else {
            return Err(Errore::Rotto("valore usato prima di nascere"));
        };
        Ok(Luogo { tipo, base })
    }

    // ---- Memoria.

    /// Il luogo di un pezzo: un indice per ogni livello.
    fn scendi(&mut self, mut l: Luogo<'a>, indici: &[u32]) -> Esito<Luogo<'a>> {
        let p = self.p;
        for &id in indici {
            let fisso = p.costante(id).ok();
            let mobile = if fisso.is_none() { Some(self.uno(id)?) } else { None };
            let tipo = p.m.tipo(l.tipo)?;
            if let Base::Risorsa(v, quale) = l.base {
                // Prima si sceglie quale, poi dentro quella.
                if let Tipo::Array(t, _) | Tipo::Aperto(t) = *tipo {
                    let n = if let Tipo::Array(_, n) = *tipo { p.costante(n)? } else { 1 };
                    let prima = quale.mobile.map(|q| q * n);
                    let mobile = match (prima, mobile) {
                        (Some(a), Some(b)) => Some(a + b),
                        (a, b) => a.or(b),
                    };
                    l = Luogo { tipo: t, base: Base::Risorsa(v, Quale { fisso: quale.fisso * n + fisso.unwrap_or(0), mobile }) };
                    continue;
                }
                l.base = Base::App(self.apri_risorsa(v, quale)?);
            }
            let vuoto = |t: &u32| p.larghi(*t);
            // Tipo del pezzo, quanti sono, e ogni quante parole (fra le variabili) e ogni quanti byte (nell'app).
            let mut forma = if let Base::App(a) = &l.base { a.forma } else { FITTA };
            let app = matches!(l.base, Base::App(_));
            let (nuovo, molti, passo, byte) = match *tipo {
                Tipo::Struttura(ref m) => {
                    let k = fisso.ok_or(Errore::Rotto("membro scelto mentre gira"))? as usize;
                    let t = *m.get(k).ok_or(Errore::Rotto("membro che non c'è"))?;
                    let d = |q| p.m.deco_membro(l.tipo, k as u32, q);
                    match &mut l.base {
                        Base::Posti(da, _) | Base::Divisa(da, _) => *da += m[..k].iter().map(vuoto).sum::<Esito<u32>>()?,
                        Base::App(a) => {
                            a.piu = a.piu.wrapping_add(d(deco::DA).ok_or(Errore::Manca("un membro senza posto", l.tipo))?);
                            a.forma = Forma { numeri: 4, colonne: d(deco::PASSO_MATRICE).unwrap_or(0), righe: d(deco::RIGHE).is_some() };
                        }
                        Base::Risorsa(..) | Base::Pixel(..) => return Err(ROTTO),
                    }
                    l.tipo = t;
                    continue;
                }
                Tipo::Vettore(t, n) => (t, n, 1, forma.numeri),
                Tipo::Matrice(t, n) => {
                    let byte = if forma.righe { 4 } else { forma.colonne };
                    forma.numeri = if forma.righe { forma.colonne } else { 4 };
                    (t, n, if app { 0 } else { vuoto(&t)? }, byte)
                }
                Tipo::Array(t, n) => (t, p.costante(n)?, if app { 0 } else { vuoto(&t)? }, p.m.deco(l.tipo, deco::PASSO).unwrap_or(0)),
                Tipo::Aperto(t) if app => (t, !0, 0, p.m.deco(l.tipo, deco::PASSO).unwrap_or(0)),
                _ => return Err(Errore::Rotto("indice dentro un numero")),
            };
            // Un indice fuori dal suo array non vuol dire niente: basta che non tocchi altre variabili.
            let dentro = fisso.unwrap_or(0).min(molti.saturating_sub(1));
            match &mut l.base {
                Base::Posti(da, mobili) => match mobile {
                    Some(m) => mobili.push((m, passo, molti)),
                    None => *da += dentro * passo,
                },
                Base::Divisa(da, giu) => match mobile {
                    Some(m) => *giu = Some(giu.map_or(m * passo, |g| g + m * passo)),
                    None => *da += dentro * passo,
                },
                Base::App(a) => {
                    a.forma = forma;
                    match mobile {
                        Some(m) => a.giu = Some(a.giu.map_or(m * byte, |g| g + m * byte)),
                        None => a.piu = a.piu.wrapping_add(fisso.unwrap_or(0).wrapping_mul(byte)),
                    }
                }
                Base::Risorsa(..) | Base::Pixel(..) => return Err(ROTTO),
            }
            l.tipo = nuovo;
        }
        Ok(l)
    }
    fn apri_risorsa(&mut self, v: u32, quale: Quale<'a>) -> Esito<App<'a>> {
        let (p, r) = (self.p, self.p.risorsa(v)?);
        let Tipo::Struttura(m) = p.m.tipo(r.tipo)? else { return Err(Errore::Manca("una risorsa usata come memoria", v)) };
        // Un blocco di sola lettura non cambia mentre il programma gira.
        let letto = p.m.deco(v, deco::NON_SCRITTO).is_some() || (0..m.len()).all(|k| p.m.deco_membro(r.tipo, k as u32, deco::NON_SCRITTO).is_some());
        let scritta = r.classe == classe::MEMORIA || p.m.deco(r.tipo, deco::BLOCCO_VECCHIO).is_some();
        Ok(App { mem: self.mondo.memoria(self.g, &r, quale)?, viva: scritta && !letto, piu: 0, giu: None, forma: FITTA })
    }

    fn leggi_posto(&mut self, s: u32) -> U<'a> {
        self.dipende(POSTI + s);
        if let Some(n) = &mut self.nota {
            n.letti.insert(s);
        }
        if self.punto > 0 && self.stato_vicino[self.punto - 1].contains_key(&s) {
            self.diverso = true;
        }
        self.stato_di(s, self.punto)
    }
    pub(super) fn scrivi_posto(&mut self, s: u32, v: U<'a>) {
        let chi = self.corrente;
        if let Some(n) = &mut self.nota {
            n.archi.push((POSTI + s, chi));
            n.butta |= s == 0;
            if let Some(&k) = n.aperti.last() {
                n.toccati[k].insert(s);
            }
        }
        self.imposta(s, self.punto, v);
    }

    /// Tutti i posti fra cui un luogo sceglie: per ognuno quanto dista dal primo, e quando è lui.
    fn scelte(&self, mobili: &[(U<'a>, u32, u32)]) -> Esito<Vec<(u32, Option<B<'a>>)>> {
        let mut v = vec![(0, None::<B<'a>>)];
        for &(k, passo, molti) in mobili {
            if molti.saturating_mul(v.len() as u32) > SCELTE {
                return Err(Errore::Grande);
            }
            let uguale: Vec<B<'a>> = (0..molti).map(|n| k.eq(n)).collect();
            v = v.iter().flat_map(|(da, c)| uguale.iter().enumerate().map(move |(n, u)| (da + n as u32 * passo, Some(c.map_or(*u, |c| c & *u))))).collect();
        }
        Ok(v)
    }

    /// I byte di ogni numero di un tipo, nell'ordine in cui li teniamo.
    fn byte(&self, t: u32, da: u32, forma: Forma, v: &mut Vec<u32>) -> Esito<()> {
        let p = self.p;
        if v.len() > SCELTE as usize * 4 {
            return Err(Errore::Grande);
        }
        match *p.m.tipo(t)? {
            Tipo::Intero(32, _) | Tipo::Virgola(32) => v.push(da),
            Tipo::Vettore(t, n) => (0..n).try_for_each(|k| self.byte(t, da + k * forma.numeri, forma, v))?,
            Tipo::Matrice(t, n) => {
                let (passo, numeri) = if forma.righe { (4, forma.colonne) } else { (forma.colonne, 4) };
                (0..n).try_for_each(|k| self.byte(t, da + k * passo, Forma { numeri, ..forma }, v))?;
            }
            Tipo::Array(e, n) => {
                let passo = p.m.deco(t, deco::PASSO).unwrap_or(0);
                (0..p.costante(n)?).try_for_each(|k| self.byte(e, da.wrapping_add(k.wrapping_mul(passo)), forma, v))?;
            }
            Tipo::Struttura(ref m) => {
                for (k, &e) in m.iter().enumerate() {
                    let d = |q| p.m.deco_membro(t, k as u32, q);
                    let forma = Forma { numeri: 4, colonne: d(deco::PASSO_MATRICE).unwrap_or(0), righe: d(deco::RIGHE).is_some() };
                    self.byte(e, da.wrapping_add(d(deco::DA).unwrap_or(0)), forma, v)?;
                }
            }
            _ => return Err(Errore::Manca("un numero che non è da 32 bit", t)),
        }
        Ok(())
    }
    /// Gli indirizzi, in byte, dei numeri che stanno in un luogo dell'app.
    fn indirizzi(&self, t: u32, a: &App<'a>, scrive: bool) -> Esito<Vec<U<'a>>> {
        let (g, m, zero) = (self.g, a.mem, self.mondo.zero(self.g));
        let mut v = Vec::new();
        self.byte(t, a.piu, a.forma, &mut v)?;
        let da = a.giu.map_or(m.da, |g| m.da + g);
        Ok(v.into_iter()
            .map(|k| {
                let qui = if k == 0 { da } else { da + k };
                let Some(zero) = zero else { return qui };
                let giu = a.giu.map_or_else(|| g.k(k), |g| if k == 0 { g } else { g + k });
                giu.lt(m.lunga).sel(qui, if scrive { zero + 4 } else { zero })
            })
            .collect())
    }

    fn carica(&mut self, l: &Luogo<'a>) -> Esito<Vec<U<'a>>> {
        let n = self.p.larghi(l.tipo)?;
        Ok(match &l.base {
            Base::Posti(da, mobili) => {
                let scelte = self.scelte(mobili)?;
                if scelte.len() as u32 * n > SCELTE * 16 {
                    return Err(Errore::Grande);
                }
                (0..n)
                    .map(|k| {
                        let v: Vec<_> = scelte.iter().map(|(d, c)| (self.leggi_posto(da + d + k), *c)).collect();
                        v[1..].iter().fold(v[0].0, |r, (v, c)| c.map_or(*v, |c| c.sel(*v, r)))
                    })
                    .collect()
            }
            Base::Divisa(da, giu) => {
                let mem = self.divisa.ok_or(ROTTO)?;
                (0..n).map(|k| giu.map_or_else(|| mem.at(da + k), |g| mem.at(g + (da + k)))).collect()
            }
            Base::App(a) => {
                let mem = if a.viva { a.mem.viva } else { a.mem.ferma }.bytes();
                self.indirizzi(l.tipo, a, false)?.into_iter().map(|i| mem.at(i)).collect()
            }
            Base::Risorsa(v, quale) => {
                let app = self.apri_risorsa(*v, *quale)?;
                return self.carica(&Luogo { tipo: l.tipo, base: Base::App(app) });
            }
            Base::Pixel(mem, byte, dentro) => vec![B::from_mask(*dentro).sel(mem.bytes().at(*byte), 0)],
        })
    }
    /// A che condizione una scrittura si vede, oltre a `dentro`: sulla strada giusta, e non dopo che il pixel è stato buttato, anche se
    /// va avanti.
    pub(super) fn si_vede(&self, dentro: Option<B<'a>>) -> Option<B<'a>> {
        let buttato = self.stato[0];
        let vivo = (self.vero() && self.p.studio.spegne && !buttato.same(self.g.k(0))).then(|| buttato.eq(0));
        [dentro, vivo, self.piatto].into_iter().flatten().reduce(|a, b| a & b)
    }
    pub(super) fn se_si_vede(&self, dentro: Option<B<'a>>, f: impl FnOnce()) {
        match self.si_vede(dentro) {
            Some(c) => self.g.when(c, f),
            None => f(),
        }
    }
    /// Scrive in un luogo. Fuori dalle variabili lo fa solo questo pixel.
    fn deposita(&mut self, l: &Luogo<'a>, v: &[U<'a>]) -> Esito<()> {
        if v.len() != self.p.larghi(l.tipo)? as usize {
            return Err(Errore::Rotto("un valore di un altro tipo"));
        }
        match &l.base {
            Base::Posti(da, mobili) => {
                let scelte = self.scelte(mobili)?;
                for (d, c) in scelte {
                    for (k, v) in v.iter().enumerate() {
                        let s = da + d + k as u32;
                        let v = match c {
                            Some(c) => c.sel(*v, self.leggi_posto(s)),
                            None => *v,
                        };
                        self.scrivi_posto(s, v);
                    }
                }
            }
            Base::Divisa(da, giu) if self.punto == 0 => {
                let mem = self.divisa.ok_or(ROTTO)?;
                self.se_si_vede(None, || v.iter().zip(*da..).for_each(|(v, k)| giu.map_or_else(|| mem.put(k, *v), |g| mem.put(g + k, *v))));
            }
            Base::App(a) if self.punto == 0 => {
                let (mem, dove) = (a.mem.viva.bytes(), self.indirizzi(l.tipo, a, true)?);
                self.se_si_vede(None, || dove.into_iter().zip(v).for_each(|(i, v)| mem.put(i, *v)));
            }
            Base::Risorsa(r, quale) if self.punto == 0 => {
                let app = self.apri_risorsa(*r, *quale)?;
                self.deposita(&Luogo { tipo: l.tipo, base: Base::App(app) }, v)?;
            }
            Base::Pixel(mem, byte, dentro) if self.punto == 0 => self.se_si_vede(Some(B::from_mask(*dentro)), || mem.bytes().put(*byte, v[0])),
            _ => {}
        }
        Ok(())
    }
    /// Scrive in ogni pixel in cui serve ciò che dà `valori`.
    fn scrive(&mut self, dove: u32, valori: impl Fn(&mut Self) -> Esito<Vec<U<'a>>>) -> Esito<()> {
        self.inventa();
        let chi = self.corrente;
        let (l, v) = (self.luogo(dove)?, valori(self)?);
        let servono = if let Base::Posti(da, m) = &l.base {
            // Con un indice che si sa solo mentre gira può essere uno qualunque.
            let fine = da + m.iter().map(|m| (m.2 - 1) * m.1).sum::<u32>() + v.len() as u32;
            (*da..fine).map(|s| self.punti(POSTI + s).count()).max().unwrap_or(1)
        } else {
            1
        };
        let mut altri = Vec::new();
        for punto in 1..servono {
            self.punto = punto;
            altri.push((punto, self.luogo(dove)?, valori(self)?));
        }
        self.punto = 0;
        self.corrente = chi;
        self.deposita(&l, &v)?;
        for (punto, l, v) in altri {
            self.punto = punto;
            self.deposita(&l, &v)?;
        }
        self.punto = 0;
        Ok(())
    }

    // ---- Istruzioni.

    pub(super) fn istruzione(&mut self, x: &'p Istr, ciclo: bool) -> Esito<()> {
        let (g, p) = (self.g, self.p);
        let w = p.m.di(x);
        let q = |k: usize| w.get(k).copied().ok_or(CORTA);
        self.corrente = x.id;
        match x.op {
            // Una variabile della funzione: posti nuovi, a zero o col suo primo valore.
            59 => {
                let Tipo::Puntatore(_, tipo) = *p.m.tipo(x.tipo)? else { return Err(ROTTO) };
                let (da, n) = (self.stato.len() as u32, p.larghi(tipo)?);
                if da + n > POSTI {
                    return Err(Errore::Grande);
                }
                let v = if let Some(&v) = w.get(1) { self.numeri(v)? } else { vec![g.k(0); n as usize] };
                self.stato.extend(v);
                self.metti(x.id, 0, Some(Valore::Luogo(Luogo { tipo, base: Base::Posti(da, Vec::new()) })))?;
            }
            // Il valore scelto da dove si viene. In testa a un ciclo se ne tiene una copia: alla fine del giro cambia.
            245 => {
                for punto in self.punti(x.id) {
                    let var = &self.phi.get(&(x.id, punto)).ok_or(Errore::Rotto("scelta senza strade"))?.1;
                    let v = var.iter().map(|v| if ciclo { v.get() } else { v.live() }).collect();
                    self.metti(x.id, punto, Some(Valore::Numeri(v)))?;
                }
            }
            57 => {
                let mut argomenti = Vec::new();
                let f = &p.m.funzioni[p.alberi.get(&q(0)?).ok_or(ROTTO)?.0];
                for (&id, &parametro) in w[1..].iter().zip(&f.parametri) {
                    let mut v: [Option<Valore<'a>>; 4] = Default::default();
                    for punto in self.punti(parametro) {
                        (self.corrente, self.punto, self.diverso) = (parametro, punto, false);
                        let uno = self.valore(id)?;
                        v[punto] = (punto == 0 || self.diverso).then_some(uno);
                    }
                    self.punto = 0;
                    argomenti.push(v);
                }
                self.chiama(q(0)?, x.id, argomenti)?;
            }
            62 => self.scrive(q(0)?, |t| t.numeri(q(1)?))?,
            63 => self.scrive(q(0)?, |t| {
                let da = t.luogo(q(1)?)?;
                t.carica(&da)
            })?,
            // Tutti i fili del blocco si aspettano. Se si aspettano in meno (un gruppo di uno solo) non c'è niente da fare.
            224 => {
                if p.costante(q(0)?)? <= 2 {
                    g.barrier();
                }
            }
            225 => {}
            228 => {
                let (l, v) = (self.luogo(q(0)?)?, self.numeri(q(3)?)?);
                self.deposita(&l, &v)?;
            }
            99 => self.scrivi_pixel(w)?,
            218 | 220 => {
                let fila = if x.op == 220 { p.costante(q(0)?)? } else { 0 };
                self.mondo.emette(g, fila, &p.usciti().map(|e| self.stato[e.0 as usize]).collect::<Vec<_>>());
            }
            219 => self.mondo.finisce(0),
            221 => self.mondo.finisce(p.costante(q(0)?)?),
            // Da qui in poi il pixel non conta più, ma va avanti: serve ai suoi vicini.
            5380 => {
                self.scrivi_posto(0, g.k(!0u32));
                self.nota.iter_mut().for_each(|n| n.spegne = true);
            }
            _ if x.id == 0 => return Err(Errore::Manca("un'istruzione", x.op as u32)),
            _ => {
                let v = self.valuta(x.op, x, w)?;
                self.metti(x.id, 0, Some(v))?;
                for punto in self.punti(x.id).skip(1) {
                    (self.punto, self.diverso) = (punto, false);
                    let v = if una_volta(x.op) {
                        None
                    } else {
                        let v = self.valuta(x.op, x, w)?;
                        self.diverso.then_some(v)
                    };
                    self.metti(x.id, punto, v)?;
                }
                self.punto = 0;
            }
        }
        Ok(())
    }

    /// Quanto cambia un valore andando a destra (0) o in giù (1) di un pixel, nella riga o nella colonna del pixel in cui si conta.
    fn cambia(&mut self, id: u32, asse: usize) -> Esito<Vec<F<'a>>> {
        let chi = self.corrente;
        if let Some(n) = &mut self.nota {
            n.radici.push(id);
            n.pendenze.push((chi, id));
        }
        let (punto, prima, bit) = (self.punto, self.diverso, asse + 1);
        (self.punto, self.diverso) = (punto & !bit, false);
        let qui = self.numeri(id)?;
        self.punto = punto | bit;
        let la = self.numeri(id)?;
        let cambia = self.diverso;
        (self.punto, self.diverso) = (punto, prima || cambia && punto & !bit != 0);
        let verso = self.mondo.accanto(self.g)[asse];
        Ok(qui.into_iter().zip(la).map(|(a, c)| if cambia { (f(c) - f(a)) * verso } else { self.g.k(0.0) }).collect())
    }

    /// Il valore di un'istruzione, qui o nel pixel accanto.
    pub(super) fn valuta(&mut self, op: u16, x: &Istr, w: &[u32]) -> Esito<Valore<'a>> {
        let (g, p) = (self.g, self.p);
        let q = |k: usize| w.get(k).copied().ok_or(CORTA);
        // A chi la vuole alla buona basta una differenza per tutti e quattro i pixel.
        if matches!(op, 213..=215) && self.punto > 0 {
            return self.valori[x.id as usize].clone().ok_or(ROTTO);
        }
        macro_rules! uno {
            (|$a:ident| $e:expr) => {
                self.numeri(q(0)?)?.into_iter().map(|$a: U<'a>| -> U<'a> { $e }).collect()
            };
        }
        macro_rules! due {
            (|$a:ident, $b:ident| $e:expr) => {{
                let (a, c) = (self.numeri(q(0)?)?, self.numeri(q(1)?)?);
                if a.len() != c.len() {
                    return Err(Errore::Rotto("operandi di misure diverse"));
                }
                a.into_iter().zip(c).map(|($a, $b): (U<'a>, U<'a>)| -> U<'a> { $e }).collect()
            }};
        }
        let v: Vec<U<'a>> = match op {
            1 => vec![g.k(0); p.larghi(x.tipo)? as usize],
            12 => return self.libreria(x, w).map(Valore::Numeri),
            61 => {
                let l = self.luogo(q(0)?)?;
                if let (Base::Risorsa(v, quale), Tipo::Immagine(_) | Tipo::Lettore | Tipo::Letta(_)) = (&l.base, p.m.tipo(l.tipo)?) {
                    let f = Some((*v, *quale));
                    return Ok(Valore::Figura(match p.m.tipo(l.tipo)? {
                        Tipo::Immagine(_) => [f, None],
                        Tipo::Lettore => [None, f],
                        _ => [f, f],
                    }));
                }
                self.carica(&l)?
            }
            60 => return self.pixel(x, w).map(Valore::Luogo),
            // Un'immagine e un lettore insieme, e di nuovo separati.
            86 => return Ok(Valore::Figura([self.figura(q(0)?)?[0], self.figura(q(1)?)?[1]])),
            100 => return Ok(Valore::Figura([self.figura(q(0)?)?[0], None])),
            87..=98 | 103..=107 => self.immagine(op, x, w)?,
            65 | 66 => {
                let l = self.luogo(q(0)?)?;
                return self.scendi(l, &w[1..]).map(Valore::Luogo);
            }
            // Quanti pezzi ci sono nell'array senza misura in fondo a un blocco.
            68 => {
                let (l, k) = (self.luogo(q(0)?)?, q(1)?);
                let app = match l.base {
                    Base::Risorsa(v, quale) => self.apri_risorsa(v, quale)?,
                    Base::App(a) => a,
                    _ => return Err(ROTTO),
                };
                let Tipo::Struttura(m) = p.m.tipo(l.tipo)? else { return Err(ROTTO) };
                let da = p.m.deco_membro(l.tipo, k, deco::DA).unwrap_or(0) + app.piu;
                let passo = p.m.deco(*m.get(k as usize).ok_or(ROTTO)?, deco::PASSO).filter(|p| *p > 0).ok_or(ROTTO)?;
                vec![(app.mem.lunga.max(da) - da) / passo]
            }
            77 => {
                let (v, k) = (self.numeri(q(0)?)?, self.uno(q(1)?)?);
                vec![v[1..].iter().enumerate().fold(v[0], |r, (n, v)| k.eq(n as u32 + 1).sel(*v, r))]
            }
            78 => {
                let (v, nuovo, k) = (self.numeri(q(0)?)?, self.uno(q(1)?)?, self.uno(q(2)?)?);
                v.into_iter().enumerate().map(|(n, v)| k.eq(n as u32).sel(nuovo, v)).collect()
            }
            79 => {
                let mut v = self.numeri(q(0)?)?;
                v.extend(self.numeri(q(1)?)?);
                w[2..].iter().map(|&k| if k == !0 { Ok(g.k(0)) } else { v.get(k as usize).copied().ok_or(ROTTO) }).collect::<Esito<_>>()?
            }
            80 => {
                let mut v = Vec::new();
                for id in w {
                    v.extend(self.numeri(*id)?);
                }
                v
            }
            81 => {
                let (da, n, _) = self.dentro(p.m.tipo_di(q(0)?)?, &w[1..])?;
                self.numeri(q(0)?)?.get(da..da + n).ok_or(ROTTO)?.to_vec()
            }
            82 => {
                let (da, n, _) = self.dentro(x.tipo, &w[2..])?;
                let (nuovo, mut v) = (self.numeri(q(0)?)?, self.numeri(q(1)?)?);
                v.get_mut(da..da + n).filter(|_| nuovo.len() == n).ok_or(ROTTO)?.copy_from_slice(&nuovo);
                v
            }
            83 => return self.valore(q(0)?),
            // Gli stessi numeri con un altro nome.
            124 | 400 => self.numeri(q(0)?)?,
            84 => {
                let (_, righe) = self.matrice(x.tipo)?;
                let v = self.numeri(q(0)?)?;
                let colonne = v.len() / righe;
                (0..v.len()).map(|k| v[k % righe * colonne + k / righe]).collect()
            }
            109 => uno!(|a| f(a).u()),
            110 => uno!(|a| b(f(a).i())),
            111 => uno!(|a| b(i(a).f())),
            112 => uno!(|a| b(a.f())),
            113..=115 => self.numeri(q(0)?)?,
            // Come un mezzo float: quelli troppo piccoli fanno zero.
            116 => uno!(|a| {
                let v = f(a).half();
                b(((v & 0x7C00).eq(0).sel(v & 0x8000, v)).unhalf())
            }),
            126 => uno!(|a| 0 - a),
            127 => uno!(|a| b(-f(a))),
            128 => due!(|a, c| a + c),
            129 => due!(|a, c| self.piu(x, a, c)),
            130 => due!(|a, c| a - c),
            131 => due!(|a, c| b(f(a) - f(c))),
            132 => due!(|a, c| a * c),
            133 => due!(|a, c| self.per(x, a, c)),
            134 => due!(|a, c| a / c),
            135 => due!(|a, c| b(i(a) / i(c))),
            136 => due!(|a, c| b(f(a) / f(c))),
            137 => due!(|a, c| a % c),
            138 => due!(|a, c| b(i(a) % i(c))),
            // Il resto col segno del divisore.
            139 => due!(|a, c| {
                let r = b(i(a) % i(c));
                (r.ne(0) & i(r ^ c).lt(0)).sel(r + c, r)
            }),
            140 => due!(|a, c| b(f(a) - f(c) * (f(a) / f(c)).trunc())),
            141 => due!(|a, c| b(f(a) - f(c) * (f(a) / f(c)).floor())),
            142 | 143 => {
                let k = self.uno(q(1)?)?;
                uno!(|a| self.per(x, a, k))
            }
            144..=148 => self.prodotto(op, x, q(0)?, q(1)?)?,
            // Somma e riporto, differenza e prestito; prodotto da 64 bit in due metà.
            149 => self.coppia(w, |a, c| (a + c, (a + c).lt(a).sel(1u32, 0u32)))?,
            150 => self.coppia(w, |a, c| (a - c, a.lt(c).sel(1u32, 0u32)))?,
            151 => self.coppia(w, |a, c| (a * c, a.mul_hi(c)))?,
            152 => self.coppia(w, |a, c| (a * c, b(i(a).mul_hi(i(c)))))?,
            154 => vec![self.numeri(q(0)?)?.into_iter().reduce(|a, c| a | c).ok_or(ROTTO)?],
            155 => vec![self.numeri(q(0)?)?.into_iter().reduce(|a, c| a & c).ok_or(ROTTO)?],
            156 => uno!(|a| f(a).ne(f(a)).mask()),
            157 => uno!(|a| (a & 0x7FFF_FFFF).eq(0x7F80_0000).mask()),
            164 | 170 => due!(|a, c| a.eq(c).mask()),
            165 | 171 => due!(|a, c| a.ne(c).mask()),
            166 | 197 => due!(|a, c| a | c),
            167 | 199 => due!(|a, c| a & c),
            168 | 200 => uno!(|a| !a),
            198 => due!(|a, c| a ^ c),
            169 => {
                let (c, a, no) = (self.numeri(q(0)?)?, self.numeri(q(1)?)?, self.numeri(q(2)?)?);
                if a.len() != no.len() || c.len() != 1 && c.len() != a.len() {
                    return Err(ROTTO);
                }
                let c = c.into_iter().map(B::from_mask).cycle();
                c.zip(a.into_iter().zip(no)).map(|(c, (a, no))| c.sel(a, no)).collect()
            }
            172 => due!(|a, c| a.gt(c).mask()),
            173 => due!(|a, c| i(a).gt(i(c)).mask()),
            174 => due!(|a, c| a.ge(c).mask()),
            175 => due!(|a, c| i(a).ge(i(c)).mask()),
            176 => due!(|a, c| a.lt(c).mask()),
            177 => due!(|a, c| i(a).lt(i(c)).mask()),
            178 => due!(|a, c| a.le(c).mask()),
            179 => due!(|a, c| i(a).le(i(c)).mask()),
            // Coi float ci sono due versioni: con un NaN una dice falso, l'altra vero.
            180 => due!(|a, c| f(a).eq(f(c)).mask()),
            181 => due!(|a, c| (f(a).eq(f(c)) | nan(a, c)).mask()),
            182 => due!(|a, c| (f(a).ne(f(c)) & !nan(a, c)).mask()),
            183 => due!(|a, c| f(a).ne(f(c)).mask()),
            184 => due!(|a, c| f(a).lt(f(c)).mask()),
            185 => due!(|a, c| (!f(a).ge(f(c))).mask()),
            186 => due!(|a, c| f(a).gt(f(c)).mask()),
            187 => due!(|a, c| (!f(a).le(f(c))).mask()),
            188 => due!(|a, c| f(a).le(f(c)).mask()),
            189 => due!(|a, c| (!f(a).gt(f(c))).mask()),
            190 => due!(|a, c| f(a).ge(f(c)).mask()),
            191 => due!(|a, c| (!f(a).lt(f(c))).mask()),
            194 => due!(|a, c| a >> c),
            195 => due!(|a, c| b(i(a) >> c)),
            196 => due!(|a, c| a << c),
            201 => {
                let (nuovo, da, n) = (self.numeri(q(1)?)?, self.uno(q(2)?)?, self.uno(q(3)?)?);
                let m = bassi(g, n) << da;
                let v = self.numeri(q(0)?)?;
                v.into_iter().zip(nuovo).map(|(v, x)| v & !m | (x << da) & m).collect()
            }
            202 => {
                let (da, n) = (self.uno(q(1)?)?, self.uno(q(2)?)?);
                // Prima tutto in alto, poi giù col segno. Zero bit fanno zero.
                let (su, giu) = (32 - n - da, 32 - n);
                uno!(|a| n.eq(0).sel(0, b(i(a << su) >> giu)))
            }
            203 => {
                let (da, n) = (self.uno(q(1)?)?, self.uno(q(2)?)?);
                let m = bassi(g, n);
                uno!(|a| a >> da & m)
            }
            204 => uno!(|a| a.rev()),
            205 => uno!(|a| a.ones()),
            207 | 210 | 213 => self.cambia(q(0)?, 0)?.into_iter().map(b).collect(),
            208 | 211 | 214 => self.cambia(q(0)?, 1)?.into_iter().map(b).collect(),
            209 | 212 | 215 => {
                let (dx, dy) = (self.cambia(q(0)?, 0)?, self.cambia(q(0)?, 1)?);
                dx.into_iter().zip(dy).map(|(x, y)| b(x.abs() + y.abs())).collect()
            }
            227 => {
                let l = self.luogo(q(0)?)?;
                self.carica(&l)?
            }
            229..=242 | 5614 | 5615 | 6035 => vec![self.atomica(op, w)?],
            5381 => vec![self.leggi_posto(0)],
            // Consigli per chi compila.
            5631 => self.numeri(q(0)?)?,
            _ => return Err(Errore::Manca("un'istruzione", op as u32)),
        };
        // `coppia` e `prodotto` danno già il numero giusto di valori: gli altri si controllano qui.
        if v.len() != p.larghi(x.tipo)? as usize {
            return Err(Errore::Rotto("un risultato di un altro tipo"));
        }
        Ok(Valore::Numeri(v))
    }

    /// Un prodotto; e chi lo somma può farlo insieme a lui, se il programma non chiede di tenerli separati.
    fn per(&mut self, x: &Istr, a: U<'a>, c: U<'a>) -> U<'a> {
        let r = b(f(a) * f(c));
        if self.p.m.deco(x.id, deco::SEPARATI).is_none() {
            self.prodotti.insert(r.id(), (a, c));
        }
        r
    }
    fn piu(&mut self, x: &Istr, a: U<'a>, c: U<'a>) -> U<'a> {
        let libera = self.p.m.deco(x.id, deco::SEPARATI).is_none();
        let prodotto = |v: U<'a>| self.prodotti.get(&v.id()).copied().filter(|_| libera);
        match (prodotto(a), prodotto(c)) {
            (Some((d, e)), _) => b(f(d).mad(f(e), f(c))),
            (_, Some((d, e))) => b(f(d).mad(f(e), f(a))),
            _ => b(f(a) + f(c)),
        }
    }

    fn coppia(&mut self, w: &[u32], h: impl Fn(U<'a>, U<'a>) -> (U<'a>, U<'a>)) -> Esito<Vec<U<'a>>> {
        let (a, c) = (self.numeri(*w.first().ok_or(CORTA)?)?, self.numeri(*w.get(1).ok_or(CORTA)?)?);
        let (bassi, alti): (Vec<_>, Vec<_>) = a.into_iter().zip(c).map(|(a, c)| h(a, c)).unzip();
        Ok(bassi.into_iter().chain(alti).collect())
    }

    /// Dove comincia un pezzo dentro un valore, quanti numeri ha, e di che tipo è.
    fn dentro(&self, mut t: u32, indici: &[u32]) -> Esito<(usize, usize, u32)> {
        let (p, mut da) = (self.p, 0);
        for &k in indici {
            let (nuovo, n) = match p.m.tipo(t)? {
                Tipo::Vettore(e, n) | Tipo::Matrice(e, n) => (*e, *n),
                Tipo::Array(e, n) => (*e, p.costante(*n)?),
                Tipo::Struttura(m) => {
                    da += m.iter().take(k as usize).map(|t| p.larghi(*t)).sum::<Esito<u32>>()?;
                    t = *m.get(k as usize).ok_or(ROTTO)?;
                    continue;
                }
                _ => return Err(ROTTO),
            };
            if k >= n {
                return Err(ROTTO);
            }
            da += k * p.larghi(nuovo)?;
            t = nuovo;
        }
        Ok((da as usize, p.larghi(t)? as usize, t))
    }
    /// Colonne e righe.
    fn matrice(&self, t: u32) -> Esito<(usize, usize)> {
        let Tipo::Matrice(c, n) = *self.p.m.tipo(t)? else { return Err(Errore::Rotto("non è una matrice")) };
        Ok((n as usize, self.p.larghi(c)? as usize))
    }

    /// Prodotti fra matrici e vettori, e quello scalare.
    fn prodotto(&mut self, op: u16, x: &Istr, a: u32, c: u32) -> Esito<Vec<U<'a>>> {
        let p = self.p;
        let esatta = p.m.deco(x.id, deco::SEPARATI).is_some();
        let di = |t: &Self, id: u32| p.m.tipo_di(id).and_then(|x| t.matrice(x));
        let vf = |v: Vec<U<'a>>| v.into_iter().map(f).collect::<Vec<_>>();
        let (va, vc) = (vf(self.numeri(a)?), vf(self.numeri(c)?));
        // Colonne, righe e quanti si sommano: `a` ha `righe` righe e `mezzo` colonne, `c` il contrario.
        let (colonne, righe, mezzo) = match op {
            144 => (di(self, c)?.0, 1, va.len()),
            145 => (1, di(self, a)?.1, vc.len()),
            146 => (di(self, c)?.0, di(self, a)?.1, di(self, a)?.0),
            147 => (vc.len(), va.len(), 1),
            _ => (1, 1, va.len()),
        };
        if va.len() != righe * mezzo || vc.len() != colonne * mezzo {
            return Err(Errore::Rotto("matrici di misure diverse"));
        }
        Ok((0..colonne * righe).map(|k| b(somma((0..mezzo).map(|m| (va[m * righe + k % righe], vc[k / righe * mezzo + m])), esatta))).collect())
    }

    /// Un'operazione in un colpo solo sulla memoria: dà il valore di prima.
    fn atomica(&mut self, op: u16, w: &[u32]) -> Esito<U<'a>> {
        let g = self.g;
        let q = |k: usize| w.get(k).copied().ok_or(CORTA);
        let l = self.luogo(q(0)?)?;
        let l = if let Base::Risorsa(v, quale) = l.base { Luogo { base: Base::App(self.apri_risorsa(v, quale)?), ..l } } else { l };
        let mut dentro = None;
        let (mem, dove) = match &l.base {
            Base::Divisa(da, giu) => (self.divisa.ok_or(ROTTO)?, giu.map_or(g.k(*da), |g| g + *da)),
            Base::App(a) => (a.mem.viva.bytes(), *self.indirizzi(l.tipo, a, true)?.first().ok_or(ROTTO)?),
            Base::Pixel(mem, byte, d) => {
                dentro = Some(B::from_mask(*d));
                (mem.bytes(), *byte)
            }
            _ => return Err(Errore::Manca("un'operazione atomica su una variabile", op as u32)),
        };
        let v = match op {
            230 => self.uno(q(4)?)?,
            232 | 233 => g.k(1),
            _ => self.uno(q(3)?)?,
        };
        let prima = if op == 230 { self.uno(q(5)?)? } else { v };
        let fai = || {
            let (come, v) = match op {
                229 => (AtomOp::Swap, v),
                230 => return mem.cas(dove, prima, v),
                232 | 234 => (AtomOp::Add, v),
                233 | 235 => (AtomOp::Add, 0 - v),
                236 => (AtomOp::IMin, v),
                237 => (AtomOp::Min, v),
                238 => (AtomOp::IMax, v),
                239 => (AtomOp::Max, v),
                240 => (AtomOp::And, v),
                241 => (AtomOp::Or, v),
                242 => (AtomOp::Xor, v),
                // Coi float si prova finché nessuno si è messo in mezzo.
                _ => {
                    let vecchio = g.var(mem.at(dove));
                    g.repeat(|| {
                        let ora = vecchio.get();
                        let nuovo = match op {
                            5614 => f(ora).min(f(v)),
                            5615 => f(ora).max(f(v)),
                            _ => f(ora) + f(v),
                        };
                        vecchio.set(mem.cas(dove, ora, b(nuovo)));
                        g.stop_if(vecchio.live().eq(ora));
                    });
                    return vecchio.live();
                }
            };
            mem.atom(come, dove, v)
        };
        // Un pixel fuori dall'immagine non si tocca.
        let Some(dentro) = self.si_vede(dentro) else { return Ok(fai()) };
        let vecchio = g.var(0u32);
        g.when(dentro, || vecchio.set(fai()));
        Ok(vecchio.live())
    }

    fn libreria(&mut self, x: &Istr, w: &[u32]) -> Esito<Vec<U<'a>>> {
        let q = |k: usize| w.get(k).copied().ok_or(CORTA);
        if self.p.m.note.contains(&q(0)?) {
            return Ok(Vec::new());
        }
        if q(0)? != self.p.m.glsl {
            return Err(Errore::Manca("una libreria", q(1)?));
        }
        let quale = q(1)?;
        let parte = |v: Vec<U<'a>>| -> (Vec<U<'a>>, Vec<U<'a>>) {
            v.into_iter()
                .map(|v| {
                    if quale < 37 {
                        let intero = f(v).trunc();
                        (b(f(v) - intero), b(intero))
                    } else {
                        let (r, e) = spezza(f(v));
                        (b(r), b(e))
                    }
                })
                .unzip()
        };
        match quale {
            // Divide un numero in due: la seconda parte va dove dice il puntatore, o nella stessa struttura.
            35 | 51 => {
                let (id, chi) = (q(2)?, self.corrente);
                if self.punto == 0 {
                    self.scrive(q(3)?, |t| t.numeri(id).map(|v| parte(v).1))?;
                    self.corrente = chi;
                }
                Ok(parte(self.numeri(id)?).0)
            }
            36 | 52 => {
                let (a, c) = parte(self.numeri(q(2)?)?);
                Ok(a.into_iter().chain(c).collect())
            }
            // Un numero che entra, in un altro posto del pixel.
            76..=78 => {
                let Base::Posti(da, mobili) = self.luogo(q(2)?)?.base else { return Err(ROTTO) };
                let dove = match quale {
                    76 => Dove::Coperto,
                    77 => Dove::Campione(self.uno(q(3)?)?),
                    _ => {
                        let v = self.numeri(q(3)?)?;
                        Dove::Dal(f(v[0]), f(*v.get(1).ok_or(ROTTO)?))
                    }
                };
                let (p, scelte) = (self.p, self.scelte(&mobili)?);
                let mut entra = |s| {
                    self.leggi_posto(s);
                    let (_, n) = p.entrano.iter().find(|e| e.0 == s).ok_or(ROTTO)?;
                    self.mondo.entra(self.g, n, self.punto, Some(dove))
                };
                (da..da + p.larghi(x.tipo)?)
                    .map(|k| {
                        let primo = entra(k + scelte[0].0)?;
                        scelte[1..].iter().try_fold(primo, |r, (d, c)| Ok(c.ok_or(ROTTO)?.sel(entra(k + d)?, r)))
                    })
                    .collect()
            }
            _ => {
                let v = w[2..].iter().map(|id| self.numeri(*id)).collect::<Esito<Vec<_>>>()?;
                let v = glsl(self.g, quale, &v)?;
                if v.len() == self.p.larghi(x.tipo)? as usize { Ok(v) } else { Err(ROTTO) }
            }
        }
    }
}

fn nan<'a>(a: U<'a>, c: U<'a>) -> B<'a> {
    f(a).ne(f(a)) | f(c).ne(f(c))
}
/// Gli `n` bit bassi accesi, `n` da 0 a 32.
fn bassi<'a>(g: &'a Writer, n: U<'a>) -> U<'a> {
    n.ge(32).sel(!0u32, (g.k(1u32) << n) - 1)
}
