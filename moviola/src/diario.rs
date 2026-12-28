//! Il diario: il file di un film. Ogni gesto si aggiunge in fondo, niente si riscrive e niente si cancella.
//!
//! ```text
//! moviola 1
//! =g 12 11 1798453466 187 5f3a1c2b Taglio
//! +pezzo 41<tab>traccia=7…
//! -38
//! ```
//!
//! Dopo `=` la specie della voce, il suo numero, da quale voce parte, l'ora, i byte del corpo, l'impronta, il nome. Le specie:
//! - `g` un gesto: le righe cambiate;
//! - `t` si torna alla voce scritta come partenza (annulla, ripeti, una versione di prima): le righe per arrivarci;
//! - `v` un nome dato alla voce di partenza;
//! - `f` punto fermo: il film intero com'è alla voce di partenza.
//!
//! Il corpo di ogni voce si applica nell'ordine del file, qualunque sia il ramo: per avere il film basta leggere dall'ultimo
//! punto fermo. Una voce rovinata, o scritta a metà quando è mancata la corrente, si salta.
use crate::film::Film;
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

/// Il file, come lo dà chi usa il diario.
pub trait Carta {
    fn lunga(&mut self) -> u64;
    /// Fino a `n` byte da `da`; meno solo alla fine del file, o se non si legge.
    fn leggi(&mut self, da: u64, n: usize) -> Vec<u8>;
    /// Aggiunge in fondo. `false` se non è riuscito: il diario riprova col gesto dopo.
    fn aggiungi(&mut self, b: &[u8]) -> bool;
    /// Tiene solo i primi `n` byte: serve a riparare la seconda copia.
    fn taglia(&mut self, n: u64) -> bool;
}

/// Il file in memoria.
impl Carta for Vec<u8> {
    fn lunga(&mut self) -> u64 {
        self.len() as u64
    }
    fn leggi(&mut self, da: u64, n: usize) -> Vec<u8> {
        let da = (da as usize).min(self.len());
        self[da..(da + n).min(self.len())].to_vec()
    }
    fn aggiungi(&mut self, b: &[u8]) -> bool {
        self.extend_from_slice(b);
        true
    }
    fn taglia(&mut self, n: u64) -> bool {
        self.truncate(n as usize);
        true
    }
}

const CAPO: &str = "moviola 1\n";
/// Quanto si legge per volta, e quanto pesa almeno il diario fra un punto fermo e l'altro.
const PASSO: usize = if cfg!(test) { 1 << 10 } else { 256 << 10 };
const MINIMO: usize = if cfg!(test) { 4 << 10 } else { 64 << 10 };
/// Un'intestazione è più corta di così: il nome si taglia.
const TESTATA: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Specie {
    Gesto,
    Torna,
    Versione,
    Fermo,
}

/// Una voce del diario, senza il corpo.
#[derive(Clone, Debug, PartialEq)]
pub struct Voce {
    pub specie: Specie,
    pub n: u32,
    pub da: u32,
    /// Secondi dal 1970.
    pub ora: u64,
    pub nome: String,
    corpo: u64,
    byte: u32,
}

/// CRC-32 di `b`, che continua da `c`: mezzo byte per volta.
fn impronta(c: u32, b: &[u8]) -> u32 {
    const T: [u32; 16] = {
        let (mut t, mut i) = ([0; 16], 0);
        while i < 16 {
            let (mut c, mut k) = (i as u32, 0);
            while k < 4 {
                c = c >> 1 ^ 0xEDB8_8320 & (c & 1).wrapping_neg();
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !b.iter().fold(!c, |c, x| {
        let c = c ^ *x as u32;
        let c = c >> 4 ^ T[c as usize & 15];
        c >> 4 ^ T[c as usize & 15]
    })
}

impl Voce {
    /// Il gesto a cui il film è fermo dopo questa voce.
    pub fn gesto(&self) -> u32 {
        if self.specie == Specie::Gesto { self.n } else { self.da }
    }
    fn scrivi(&self, corpo: &str) -> String {
        let c = match self.specie {
            Specie::Gesto => 'g',
            Specie::Torna => 't',
            Specie::Versione => 'v',
            Specie::Fermo => 'f',
        };
        let capo = format!("{c} {} {} {} {}", self.n, self.da, self.ora, corpo.len());
        let mut nome = self.nome.replace(char::is_control, " ");
        while nome.len() > 200 {
            nome.pop();
        }
        let i = [capo.as_str(), &nome, corpo].iter().fold(0, |c, x| impronta(c, x.as_bytes()));
        format!("\n={capo} {i:08x} {nome}\n{corpo}")
    }
    /// La voce intera che comincia a `b[0]`, un `=` che nel file sta a `dove`, e quanti byte prende.
    fn leggi(b: &[u8], dove: u64) -> Option<(Voce, usize)> {
        let l = b.iter().take(TESTATA).position(|c| *c == b'\n')?;
        let r = core::str::from_utf8(b.get(1..l)?).ok()?;
        let v: Vec<&str> = r.splitn(7, ' ').collect();
        let [specie, n, da, ora, byte, i, nome] = v[..] else { return None };
        let specie = match specie {
            "g" => Specie::Gesto,
            "t" => Specie::Torna,
            "v" => Specie::Versione,
            "f" => Specie::Fermo,
            _ => return None,
        };
        let byte: u32 = byte.parse().ok()?;
        let fine = l + 1 + byte as usize;
        let capo = &r[..r.len() - nome.len() - i.len() - 2];
        let vera = [capo.as_bytes(), nome.as_bytes(), b.get(l + 1..fine)?].iter().fold(0, |c, x| impronta(c, x));
        if u32::from_str_radix(i, 16) != Ok(vera) {
            return None;
        }
        Some((Voce { specie, n: n.parse().ok()?, da: da.parse().ok()?, ora: ora.parse().ok()?, nome: nome.into(), corpo: dove + l as u64 + 1, byte }, fine))
    }
}

/// Le voci intere di `b`, che nel file sta a `dove`.
fn voci(b: &[u8], dove: u64) -> Vec<Voce> {
    let (mut v, mut i) = (Vec::new(), 0);
    while let Some(k) = b[i..].windows(2).position(|w| w == b"\n=").map(|k| i + k + 1) {
        i = k;
        if let Some((x, n)) = Voce::leggi(&b[k..], dove + k as u64) {
            // L'ultimo byte di una voce può essere l'a capo che apre la prossima.
            i += n - 1;
            // Una scritta due volte vale una.
            if v.last().is_none_or(|u: &Voce| u.n < x.n) {
                v.push(x);
            }
        }
    }
    v
}

pub struct Diario {
    /// Le voci lette finora, in ordine di file: sempre almeno quelle dall'ultimo punto fermo.
    voci: Vec<Voce>,
    /// Dove comincia la parte letta.
    dal: u64,
    /// La voce che dice com'è il film adesso (0 = niente).
    capo: u32,
    /// Le righe per disfare i gesti di questa volta.
    contro: BTreeMap<u32, String>,
    /// Dove finisce il file, contando anche ciò che aspetta di essere scritto.
    fondo: u64,
    attesa: Vec<u8>,
    /// Byte dall'ultimo punto fermo, e quanto pesava.
    da_fermo: usize,
    peso: usize,
}

impl Diario {
    /// Un diario nuovo, per un file vuoto.
    pub fn nuovo() -> Diario {
        let attesa = Vec::from(CAPO);
        Diario { voci: Vec::new(), dal: 0, capo: 0, contro: BTreeMap::new(), fondo: attesa.len() as u64, attesa, da_fermo: 0, peso: 0 }
    }

    /// Apre un film. `None` se non è un diario di Moviola.
    pub fn apri(c: &mut dyn Carta) -> Option<(Diario, Film)> {
        if c.leggi(0, CAPO.len()) != CAPO.as_bytes() {
            return None;
        }
        let mut d = Diario { fondo: c.lunga(), attesa: Vec::new(), dal: c.lunga(), ..Diario::nuovo() };
        while d.indietro(c) {
            if d.voci.iter().any(|v| v.specie == Specie::Fermo) {
                break;
            }
        }
        let film = d.voci.last().map(|v| v.n).and_then(|n| d.stato(n, c)).unwrap_or_default();
        let ultima = d.voci.last()?;
        d.capo = ultima.gesto();
        if ultima.corpo + ultima.byte as u64 != d.fondo {
            // L'ultima è a metà: si chiude, che l'a capo della prossima non la completi.
            d.attesa.push(b'~');
            d.fondo += 1;
        }
        if let Some(f) = d.voci.iter().rfind(|v| v.specie == Specie::Fermo) {
            d.peso = f.byte as usize;
            d.da_fermo = (d.fondo - f.corpo) as usize - d.peso;
        }
        Some((d, film))
    }

    /// Legge un altro tratto di diario, all'indietro, fino a un punto fermo o all'inizio. `false` se è già tutto letto.
    fn indietro(&mut self, c: &mut dyn Carta) -> bool {
        if self.dal == 0 {
            return false;
        }
        let (mut da, mut b) = (self.dal, Vec::new());
        while da > 0 {
            let n = (PASSO as u64).min(da);
            da -= n;
            let mut t = c.leggi(da, n as usize);
            let nuovi = t.len();
            t.extend_from_slice(&b);
            b = t;
            // Il punto fermo più vicino alla fine che si legge intero.
            let da_qui = b[..(nuovi + 4).min(b.len())].windows(4).enumerate().rev().filter(|(_, w)| *w == b"\n=f ").map(|(i, _)| i);
            if let Some(i) = da_qui.into_iter().find(|i| Voce::leggi(&b[i + 1..], 0).is_some()) {
                da += i as u64;
                b.drain(..i);
                break;
            }
        }
        let mut v = voci(&b, da);
        v.retain(|x| self.voci.first().is_none_or(|p| x.n < p.n));
        v.append(&mut self.voci);
        (self.voci, self.dal) = (v, da);
        true
    }

    /// Quante voci sono rovinate, nella parte letta: i numeri che mancano. Una scritta a metà non conta, la dopo ne prende il numero.
    fn mancano(&self) -> u32 {
        self.voci.last().map_or(0, |v| v.n + 1 - self.voci[0].n - self.voci.len() as u32)
    }

    /// La voce numero `n`, leggendo più indietro se serve.
    fn trova(&mut self, n: u32, c: &mut dyn Carta) -> Option<usize> {
        while self.voci.first().is_none_or(|v| v.n > n) && self.indietro(c) {}
        self.posto(n)
    }
    fn posto(&self, n: u32) -> Option<usize> {
        self.voci.binary_search_by_key(&n, |v| v.n).ok()
    }

    /// Il film com'era appena scritta la voce `n`.
    pub fn stato(&mut self, n: u32, c: &mut dyn Carta) -> Option<Film> {
        self.svuota(c);
        let mut i = self.trova(n, c)?;
        let mut j = self.voci[..=i].iter().rposition(|v| v.specie == Specie::Fermo);
        while j.is_none() && self.dal > 0 {
            // Il punto fermo sta prima di ciò che si è letto.
            self.indietro(c);
            i = self.posto(n)?;
            j = self.voci[..=i].iter().rposition(|v| v.specie == Specie::Fermo);
        }
        let v = &self.voci[j.unwrap_or(0)..=i];
        let (da, a) = (v[0].corpo, v.last()?.corpo + v.last()?.byte as u64);
        let b = c.leggi(da, (a - da) as usize);
        let mut film = Film::default();
        for x in v {
            let q = (x.corpo - da) as usize;
            film.applica(core::str::from_utf8(b.get(q..q + x.byte as usize)?).ok()?);
        }
        Some(film)
    }

    /// Scrive ciò che aspettava. `false` se ancora non si riesce.
    pub fn svuota(&mut self, c: &mut dyn Carta) -> bool {
        if !self.attesa.is_empty() {
            // Una scrittura fallita a metà può aver spostato il fondo.
            let (pensato, vero) = (self.fondo - self.attesa.len() as u64, c.lunga());
            for v in self.voci.iter_mut().rev().take_while(|v| v.corpo >= pensato) {
                v.corpo = v.corpo - pensato + vero;
            }
            self.fondo = vero + self.attesa.len() as u64;
            if c.aggiungi(&self.attesa) {
                self.attesa.clear();
            }
        }
        self.attesa.is_empty()
    }

    fn scrivi(&mut self, specie: Specie, da: u32, ora: u64, nome: &str, corpo: &str, c: &mut dyn Carta) -> u32 {
        let n = self.voci.last().map_or(0, |v| v.n) + 1;
        let mut v = Voce { specie, n, da, ora, nome: nome.into(), corpo: 0, byte: corpo.len() as u32 };
        let t = v.scrivi(corpo);
        self.attesa.extend_from_slice(t.as_bytes());
        self.fondo += t.len() as u64;
        v.corpo = self.fondo - corpo.len() as u64;
        self.voci.push(v);
        if specie == Specie::Fermo {
            (self.da_fermo, self.peso) = (0, corpo.len());
        } else {
            self.da_fermo += t.len();
        }
        self.svuota(c);
        n
    }
    fn torna(&mut self, film: &mut Film, n: u32, corpo: &str, ora: u64, nome: &str, c: &mut dyn Carta) {
        film.applica(corpo);
        self.capo = n;
        self.scrivi(Specie::Torna, n, ora, nome, corpo, c);
    }

    /// Finisce il gesto in corso e lo scrive. `false` se non ha cambiato niente.
    pub fn segna(&mut self, film: &mut Film, nome: &str, ora: u64, c: &mut dyn Carta) -> bool {
        let Some(g) = film.gesto() else { return false };
        self.capo = self.scrivi(Specie::Gesto, self.capo, ora, nome, &g.avanti, c);
        self.contro.insert(self.capo, g.indietro);
        if self.da_fermo > self.peso.max(MINIMO) {
            self.scrivi(Specie::Fermo, self.capo, ora, "", &film.testo(), c);
        }
        true
    }

    /// Che cosa si annullerebbe: la voce a cui si arriva e il nome del gesto. `None` se si è all'inizio.
    pub fn prima(&mut self, c: &mut dyn Carta) -> Option<(u32, String)> {
        let i = self.trova(self.capo, c)?;
        let v = &self.voci[i];
        (v.da != 0).then(|| (v.da, v.nome.clone()))
    }
    /// Che cosa si ripeterebbe: fra i gesti partiti da qui, quello in cui si è stati per ultimo.
    pub fn dopo(&mut self, c: &mut dyn Carta) -> Option<(u32, String)> {
        // Chi nasce da una voce viene dopo: letta quella, ci sono tutti.
        self.trova(self.capo, c)?;
        let v = self.voci.iter().rev().filter_map(|v| self.voci.get(self.posto(v.gesto())?)).find(|v| v.da == self.capo)?;
        Some((v.n, v.nome.clone()))
    }
    /// Annulla l'ultimo gesto. `false` se non ce n'è.
    pub fn annulla(&mut self, film: &mut Film, ora: u64, c: &mut dyn Carta) -> bool {
        film.disfa();
        let Some((n, nome)) = self.prima(c) else { return false };
        let corpo = match self.contro.remove(&self.capo) {
            Some(x) => x,
            None => match self.stato(n, c) {
                Some(f) => film.verso(&f),
                None => return false,
            },
        };
        self.torna(film, n, &corpo, ora, &nome, c);
        true
    }
    pub fn ripeti(&mut self, film: &mut Film, ora: u64, c: &mut dyn Carta) -> bool {
        film.disfa();
        let Some((n, nome)) = self.dopo(c) else { return false };
        let Some(f) = self.stato(n, c) else { return false };
        self.contro.insert(n, f.verso(film));
        let corpo = film.verso(&f);
        self.torna(film, n, &corpo, ora, &nome, c);
        true
    }
    /// Porta il film com'era alla voce `n`. Ciò che è venuto dopo resta nel diario.
    pub fn vai(&mut self, film: &mut Film, n: u32, ora: u64, nome: &str, c: &mut dyn Carta) -> bool {
        film.disfa();
        let Some(f) = self.stato(n, c) else { return false };
        let n = self.voci[self.posto(n).unwrap()].gesto();
        let corpo = film.verso(&f);
        self.torna(film, n, &corpo, ora, nome, c);
        true
    }
    /// Dà un nome a com'è il film adesso.
    pub fn versione(&mut self, nome: &str, ora: u64, c: &mut dyn Carta) {
        self.scrivi(Specie::Versione, self.capo, ora, nome, "", c);
    }

    pub fn capo(&self) -> u32 {
        self.capo
    }
    /// La storia, dalla più vecchia. La prima volta legge tutto il diario.
    pub fn storia(&mut self, c: &mut dyn Carta) -> &[Voce] {
        while self.indietro(c) {}
        &self.voci
    }
}

/// Apre la migliore delle copie e dice quale: senza voci rovinate, e la più avanti.
pub fn apri(copie: &mut [&mut dyn Carta]) -> Option<(usize, Diario, Film)> {
    let aperte = copie.iter_mut().enumerate().filter_map(|(i, c)| Diario::apri(*c).map(|(d, f)| (i, d, f)));
    aperte.min_by_key(|(_, d, _)| (d.mancano(), u32::MAX - d.voci.last().map_or(0, |v| v.n)))
}

/// Porta `copia` in pari con `buona`. `false` se non si riesce a scriverla.
pub fn allinea(buona: &mut dyn Carta, copia: &mut dyn Carta) -> bool {
    let (l, mut n) = (buona.lunga(), copia.lunga());
    let k = n.min(4096);
    if n > l || buona.leggi(n - k, k as usize) != copia.leggi(n - k, k as usize) {
        // Non è l'inizio dell'altra: se ne tiene la parte uguale.
        n = 0;
        loop {
            let (a, b) = (buona.leggi(n, PASSO), copia.leggi(n, PASSO));
            let uguali = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
            n += uguali as u64;
            if uguali < PASSO {
                break;
            }
        }
        if !copia.taglia(n) {
            return false;
        }
    }
    while n < l {
        let b = buona.leggi(n, PASSO);
        if b.is_empty() || !copia.aggiungi(&b) {
            return false;
        }
        n += b.len() as u64;
    }
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::film::{Pezzo, Serie, Traccia};

    /// Numeri a caso, sempre gli stessi.
    pub struct Dado(pub u64);
    impl Dado {
        pub fn tira(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    fn gesto(f: &mut Film, d: &mut Dado) {
        let v: Vec<u32> = f.tutti::<Pezzo>().map(|(i, _)| i).collect();
        let quale = (!v.is_empty()).then(|| v[d.tira(v.len().max(1) as u64) as usize]);
        match (d.tira(4), quale) {
            (0, Some(i)) => f.togli(i),
            (1 | 2, Some(i)) => {
                let p = f.cambia::<Pezzo>(i).unwrap();
                p.a = d.tira(1 << 40) as i64;
                p.nome = ["Alba", "Mare\n=f 1 1", "Città", ""][d.tira(4) as usize].into();
            }
            _ => {
                f.metti(Pezzo { a: d.tira(1 << 40) as i64, lungo: 1 + d.tira(1 << 38) as i64, ..Default::default() });
            }
        }
    }

    /// Mille mosse a caso: il file, e dopo ognuna quanto è lungo e com'è il film.
    fn mille(seme: u64) -> (Vec<u8>, Vec<(usize, Film)>) {
        let (mut d, mut c, mut dado) = (Diario::nuovo(), Vec::new(), Dado(seme));
        let mut f = Film::nuovo("Prova", Serie::default());
        assert!(d.segna(&mut f, "Nuovo film", 1, &mut c));
        let mut passi = alloc::vec![(c.len(), f.clone())];
        for ora in 2..1002 {
            match dado.tira(10) {
                0 | 1 => drop(d.annulla(&mut f, ora, &mut c)),
                2 => drop(d.ripeti(&mut f, ora, &mut c)),
                3 if dado.tira(8) == 0 => {
                    let v = d.storia(&mut c);
                    let (n, quando) = { let v = &v[dado.tira(v.len() as u64) as usize]; (v.n, v.ora) };
                    assert!(d.vai(&mut f, n, ora, "Ritorno", &mut c));
                    // La storia non mente: il film torna com'era allora.
                    assert_eq!(f, passi[quando as usize - 1].1);
                }
                3 => d.versione("Primo montaggio", ora, &mut c),
                _ => {
                    gesto(&mut f, &mut dado);
                    d.segna(&mut f, "Gesto", ora, &mut c);
                }
            }
            passi.push((c.len(), f.clone()));
        }
        (c, passi)
    }

    /// Il film di un file lungo `l`: quello dell'ultima mossa scritta tutta, o della dopo se manca solo il suo punto fermo.
    fn giusto(passi: &[(usize, Film)], l: usize, f: &Film) -> bool {
        let i = passi.iter().rposition(|p| p.0 <= l).unwrap();
        *f == passi[i].1 || passi.get(i + 1).is_some_and(|p| *f == p.1)
    }

    #[test]
    fn non_si_perde_niente() {
        for seme in 1..6 {
            let (c, passi) = mille(seme * 7919);
            let mut dado = Dado(seme);
            assert!(voci(&c, 0).iter().filter(|v| v.specie == Specie::Fermo).count() > 5);
            for k in 0..300 {
                // Manca la corrente a metà di una scrittura, in un punto qualsiasi.
                let taglio = if k == 0 { c.len() } else { passi[0].0 + dado.tira((c.len() - passi[0].0) as u64) as usize };
                let mut rotto = c[..taglio].to_vec();
                let (mut d, mut f) = Diario::apri(&mut rotto).unwrap();
                assert!(giusto(&passi, taglio, &f), "seme {seme}, taglio {taglio}");
                // E si continua: annulla, ripeti, un gesto nuovo, e si riapre.
                let prima = f.clone();
                if d.annulla(&mut f, 2000, &mut rotto) {
                    assert!(d.ripeti(&mut f, 2000, &mut rotto));
                }
                assert!(f == prima);
                gesto(&mut f, &mut dado);
                d.segna(&mut f, "Dopo", 2001, &mut rotto);
                assert!(Diario::apri(&mut rotto).unwrap().1 == f);
            }
        }
    }

    #[test]
    fn si_annulla_fino_all_inizio_anche_domani() {
        let (mut c, passi) = mille(42);
        let (mut d, mut f) = Diario::apri(&mut c).unwrap();
        let fine = f.clone();
        let mut n = 0;
        while d.annulla(&mut f, 3000, &mut c) {
            n += 1;
        }
        assert!(n > 20, "{n}");
        assert_eq!(f, passi[0].1);
        // Riaperto, ripetendo si torna dov'eravamo.
        let (mut d, mut f) = Diario::apri(&mut c).unwrap();
        for _ in 0..n {
            assert!(d.ripeti(&mut f, 3001, &mut c));
        }
        assert!(f == fine);
    }

    #[test]
    fn due_copie_si_riparano() {
        let (a, passi) = mille(7);
        let mut dado = Dado(9);
        let ultima = a.windows(2).rposition(|w| w == b"\n=").unwrap();
        for _ in 0..200 {
            let (mut x, mut y) = (a.clone(), a.clone());
            // Un byte guasto in una, l'altra ferma a prima.
            let k = dado.tira(x.len() as u64) as usize;
            x[k] ^= 1 << dado.tira(8);
            y.truncate(a.len() - dado.tira(300) as usize);
            let (quale, _, f) = apri(&mut [&mut x, &mut y]).unwrap();
            // Se il guasto è nell'ultima voce, è come se mancasse.
            assert!(giusto(&passi, if quale == 1 { y.len() } else if k > ultima { k } else { a.len() }, &f));
            if quale == 0 { assert!(allinea(&mut x, &mut y)) } else { assert!(allinea(&mut y, &mut x)) }
            assert!(quale == 0 || x == y);
            assert!([x, y].iter_mut().all(|c| Diario::apri(c).unwrap().1 == f));
        }
    }

    #[test]
    fn il_disco_pieno_non_perde_il_gesto() {
        /// Dice di no: la prima volta dopo aver scritto metà, la seconda dopo aver scritto tutto.
        struct Pieno(Vec<u8>, usize);
        impl Carta for Pieno {
            fn lunga(&mut self) -> u64 {
                self.0.lunga()
            }
            fn leggi(&mut self, da: u64, n: usize) -> Vec<u8> {
                self.0.leggi(da, n)
            }
            fn aggiungi(&mut self, b: &[u8]) -> bool {
                self.0.aggiungi(&b[..if self.1 == 1 { b.len() / 2 } else { b.len() }]) && self.1 == 0
            }
            fn taglia(&mut self, n: u64) -> bool {
                self.0.taglia(n)
            }
        }
        let (mut d, mut c, mut f) = (Diario::nuovo(), Pieno(Vec::new(), 0), Film::nuovo("Prova", Serie::default()));
        d.segna(&mut f, "Nuovo film", 1, &mut c);
        for i in 1..=300 {
            c.1 = i % 3;
            f.metti(Traccia { nome: format!("{i}"), ..Default::default() });
            d.segna(&mut f, "Traccia", 2, &mut c);
        }
        assert!(d.svuota(&mut c));
        let (mut e, g) = Diario::apri(&mut c).unwrap();
        assert!(g == f && e.mancano() == 0);
        // Il primo diario e quello riaperto raccontano la stessa storia.
        assert!(e.storia(&mut c).iter().map(|v| v.n).eq(d.voci.iter().map(|v| v.n)));
        let ultima = d.voci.last().unwrap().n;
        assert!(d.stato(ultima, &mut c).unwrap() == f);
    }
}
