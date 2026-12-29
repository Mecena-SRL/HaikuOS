//! Un modulo SPIR-V letto: tipi, costanti, funzioni a blocchi. Dalla specifica pubblica di Khronos (1.0-1.6).
//!
//! Le istruzioni restano parole: qui si trova dove sta ognuna, chi la chiama e come è decorata. Che cosa fanno lo sa [`crate::traduci`].
use alloc::collections::BTreeMap;
use alloc::{string::String, vec, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Errore {
    /// Il modulo non rispetta la specifica.
    Rotto(&'static str),
    /// Una cosa che non sappiamo ancora tradurre, col suo numero.
    Manca(&'static str, u32),
    /// Troppo grande per noi.
    Grande,
}
pub type Esito<T> = Result<T, Errore>;
pub(crate) const ROTTO: Errore = Errore::Rotto("nome sconosciuto");

/// Un'istruzione: il tipo del risultato e il suo nome (0 = non ci sono), e dove stanno le altre parole.
#[derive(Clone, Copy, Debug, Default)]
pub struct Istr {
    pub op: u16,
    pub tipo: u32,
    pub id: u32,
    da: u32,
    n: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Tipo {
    #[default]
    Nessuno,
    Vuoto,
    Bool,
    /// Bit, e se ha il segno.
    Intero(u32, bool),
    Virgola(u32),
    /// Tipo di un pezzo, e quanti.
    Vettore(u32, u32),
    /// Tipo di una colonna, e quante.
    Matrice(u32, u32),
    /// Tipo di un pezzo, e il nome della costante che dice quanti.
    Array(u32, u32),
    /// Lungo quanto la memoria.
    Aperto(u32),
    Struttura(Vec<u32>),
    /// Classe di memoria, e che cosa c'è.
    Puntatore(u32, u32),
    Immagine(Fatta),
    Lettore,
    /// Un'immagine col suo lettore.
    Letta(u32),
}

/// Com'è fatta un'immagine per il programma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fatta {
    /// Tipo di un valore.
    pub valore: u32,
    /// 0 = una riga, 1 = piana, 2 = a tre dimensioni, 3 = cubo, 5 = un buffer, 6 = ciò che si sta disegnando.
    pub forma: u32,
    pub fila: bool,
    pub campioni: bool,
    /// Si legge e si scrive un pixel per volta, senza lettore.
    pub diretta: bool,
    pub formato: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fusione {
    Niente,
    /// Dove si ritrovano i rami.
    Rami(u32),
    /// Dove si va usciti dal ciclo, e dove si va prima di ricominciare.
    Ciclo(u32, u32),
}

#[derive(Clone, Debug)]
pub struct Blocco {
    pub nome: u32,
    pub istr: Vec<Istr>,
    pub fusione: Fusione,
    pub fine: Istr,
}

#[derive(Clone, Debug)]
pub struct Funzione {
    pub nome: u32,
    pub ritorno: u32,
    pub parametri: Vec<u32>,
    pub blocchi: Vec<Blocco>,
}

/// Da dove si comincia: a che punto del disegno (0 = vertici, 4 = pixel, 5 = calcolo), con che funzione e che variabili.
#[derive(Clone, Debug)]
pub struct Ingresso {
    pub modello: u32,
    pub funzione: u32,
    pub nome: String,
    pub variabili: Vec<u32>,
}

/// Decorazioni: il loro numero nella specifica.
pub mod deco {
    pub const SPEC: u32 = 1;
    pub const BLOCCO_VECCHIO: u32 = 3;
    pub const RIGHE: u32 = 4;
    pub const PASSO: u32 = 6;
    pub const PASSO_MATRICE: u32 = 7;
    pub const INTERNO: u32 = 11;
    pub const SENZA_PROSPETTIVA: u32 = 13;
    pub const PIATTO: u32 = 14;
    pub const COPERTO: u32 = 16;
    pub const CAMPIONE: u32 = 17;
    pub const NON_SCRITTO: u32 = 24;
    pub const FILA: u32 = 29;
    pub const POSTO: u32 = 30;
    pub const PEZZO: u32 = 31;
    pub const SECONDO: u32 = 32;
    pub const LEGAME: u32 = 33;
    pub const GRUPPO: u32 = 34;
    pub const DA: u32 = 35;
    pub const SALVA_IN: u32 = 36;
    pub const SALVA_PASSO: u32 = 37;
    pub const SEPARATI: u32 = 42;
}
/// Classi di memoria.
pub mod classe {
    pub const RISORSA: u32 = 0;
    pub const ENTRA: u32 = 1;
    pub const UNIFORME: u32 = 2;
    pub const ESCE: u32 = 3;
    pub const BLOCCO: u32 = 4;
    pub const PRIVATA: u32 = 6;
    pub const FUNZIONE: u32 = 7;
    pub const COSTANTI: u32 = 9;
    pub const MEMORIA: u32 = 12;
}

#[derive(Debug, Default)]
pub struct Modulo {
    parole: Vec<u32>,
    /// Per nome: che cosa lo definisce.
    pub def: Vec<Istr>,
    pub tipi: Vec<Tipo>,
    /// Tipi, costanti e variabili di tutto il modulo, nell'ordine in cui stanno.
    pub globali: Vec<Istr>,
    pub funzioni: Vec<Funzione>,
    pub ingressi: Vec<Ingresso>,
    /// Funzione, modo, numeri.
    modi: Vec<(u32, u32, Vec<u32>)>,
    deco: BTreeMap<(u32, u32), Vec<(u32, u32)>>,
    /// Come si chiamano le funzioni della libreria GLSL, e le note che non fanno niente.
    pub glsl: u32,
    pub note: Vec<u32>,
}

/// Il membro di chi è decorato per intero.
const TUTTO: u32 = !0;

/// L'istruzione dà un tipo, dà un nome?
fn forma(op: u16) -> (bool, bool) {
    match op {
        7 | 11 | 19..=33 | 73 | 248 => (false, true),
        0 | 2..=6 | 8 | 10 | 14..=17 | 39 | 56 | 62..=64 | 71 | 72 | 74 | 75 | 99 | 218..=221 | 224 | 225 | 228 | 246 | 247 | 249..=255 | 317 | 319 | 330..=332 | 4416 | 5364 | 5365 | 5380 | 5630 | 5632 | 5633 => (false, false),
        _ => (true, true),
    }
}

/// Una scritta: quattro lettere per parola, uno zero alla fine. Anche quante parole occupa.
fn scritta(w: &[u32]) -> (String, usize) {
    let byte = w.iter().flat_map(|w| w.to_le_bytes()).take_while(|b| *b != 0).collect::<Vec<_>>();
    let n = byte.len() / 4 + 1;
    (String::from_utf8_lossy(&byte).into_owned(), n)
}

impl Modulo {
    pub fn leggi(mut parole: Vec<u32>) -> Esito<Modulo> {
        const MAGIA: u32 = 0x0723_0203;
        if parole.first() == Some(&MAGIA.swap_bytes()) {
            parole.iter_mut().for_each(|w| *w = w.swap_bytes());
        }
        if parole.len() < 5 || parole[0] != MAGIA {
            return Err(Errore::Rotto("non è SPIR-V"));
        }
        // Il massimo che la specifica permette.
        let nomi = parole[3] as usize;
        if nomi > 0x40_0000 {
            return Err(Errore::Grande);
        }
        let mut m = Modulo { def: vec![Istr::default(); nomi], tipi: (0..nomi).map(|_| Tipo::Nessuno).collect(), ..Modulo::default() };
        let mut aperta: Option<Funzione> = None;
        let mut blocco: Option<(u32, Vec<Istr>, Fusione)> = None;
        let mut da = 5;
        while da < parole.len() {
            let (n, op) = ((parole[da] >> 16) as usize, parole[da] as u16);
            let (tipo, nome) = forma(op);
            let capo = 1 + tipo as usize + nome as usize;
            if n < capo || da + n > parole.len() {
                return Err(Errore::Rotto("istruzione tagliata"));
            }
            let i = Istr { op, tipo: if tipo { parole[da + 1] } else { 0 }, id: if nome { parole[da + capo - 1] } else { 0 }, da: (da + capo) as u32, n: (n - capo) as u32 };
            let w = &parole[da + capo..da + n];
            da += n;
            if nome {
                *m.def.get_mut(i.id as usize).ok_or(ROTTO)? = i;
            }
            let p = |k: usize| w.get(k).copied().ok_or(Errore::Rotto("istruzione corta"));
            match op {
                54 => {
                    if aperta.is_some() {
                        return Err(Errore::Rotto("funzione dentro una funzione"));
                    }
                    aperta = Some(Funzione { nome: i.id, ritorno: i.tipo, parametri: Vec::new(), blocchi: Vec::new() });
                }
                55 => aperta.as_mut().ok_or(ROTTO)?.parametri.push(i.id),
                56 => m.funzioni.push(aperta.take().filter(|_| blocco.is_none()).ok_or(ROTTO)?),
                248 => {
                    if aperta.is_none() || blocco.is_some() {
                        return Err(Errore::Rotto("blocco non chiuso"));
                    }
                    blocco = Some((i.id, Vec::new(), Fusione::Niente));
                }
                // Righe del programma di partenza e note: non fanno niente.
                0 | 8 | 317 => {}
                246 => blocco.as_mut().ok_or(ROTTO)?.2 = Fusione::Ciclo(p(0)?, p(1)?),
                247 => blocco.as_mut().ok_or(ROTTO)?.2 = Fusione::Rami(p(0)?),
                249..=255 | 4416 => {
                    let (nome, istr, fusione) = blocco.take().ok_or(ROTTO)?;
                    aperta.as_mut().ok_or(ROTTO)?.blocchi.push(Blocco { nome, istr, fusione, fine: i });
                }
                _ if aperta.is_some() => blocco.as_mut().ok_or(ROTTO)?.1.push(i),
                _ => m.globale(i, w)?,
            }
        }
        if aperta.is_some() {
            return Err(Errore::Rotto("funzione non chiusa"));
        }
        m.parole = parole;
        Ok(m)
    }

    /// Un'istruzione fuori dalle funzioni.
    fn globale(&mut self, i: Istr, w: &[u32]) -> Esito<()> {
        let p = |k: usize| w.get(k).copied().ok_or(Errore::Rotto("istruzione corta"));
        let tipo = match i.op {
            11 => {
                let (nome, _) = scritta(w);
                match nome.as_str() {
                    "GLSL.std.450" => self.glsl = i.id,
                    _ => self.note.push(i.id),
                }
                return Ok(());
            }
            15 => {
                let (nome, n) = scritta(w.get(2..).ok_or(ROTTO)?);
                let variabili = w.get(2 + n..).ok_or(ROTTO)?.to_vec();
                self.ingressi.push(Ingresso { modello: p(0)?, funzione: p(1)?, nome, variabili });
                return Ok(());
            }
            16 | 331 => {
                self.modi.push((p(0)?, p(1)?, w[2..].to_vec()));
                return Ok(());
            }
            71 | 332 => {
                self.deco.entry((p(0)?, TUTTO)).or_default().push((p(1)?, w.get(2).copied().unwrap_or(0)));
                return Ok(());
            }
            72 => {
                self.deco.entry((p(0)?, p(1)?)).or_default().push((p(2)?, w.get(3).copied().unwrap_or(0)));
                return Ok(());
            }
            // Le decorazioni di un gruppo passano a chi ne fa parte.
            74 => {
                let di = self.deco.get(&(p(0)?, TUTTO)).cloned().unwrap_or_default();
                w[1..].iter().for_each(|&a| self.deco.entry((a, TUTTO)).or_default().extend(&di));
                return Ok(());
            }
            75 => {
                let di = self.deco.get(&(p(0)?, TUTTO)).cloned().unwrap_or_default();
                w[1..].chunks_exact(2).for_each(|a| self.deco.entry((a[0], a[1])).or_default().extend(&di));
                return Ok(());
            }
            19 => Tipo::Vuoto,
            20 => Tipo::Bool,
            21 => Tipo::Intero(p(0)?, p(1)? != 0),
            22 => Tipo::Virgola(p(0)?),
            23 => Tipo::Vettore(p(0)?, p(1)?),
            24 => Tipo::Matrice(p(0)?, p(1)?),
            25 => Tipo::Immagine(Fatta { valore: p(0)?, forma: p(1)?, fila: p(3)? != 0, campioni: p(4)? != 0, diretta: p(5)? == 2, formato: p(6)? }),
            26 => Tipo::Lettore,
            27 => Tipo::Letta(p(0)?),
            28 => Tipo::Array(p(0)?, p(1)?),
            29 => Tipo::Aperto(p(0)?),
            30 => Tipo::Struttura(w.to_vec()),
            32 => Tipo::Puntatore(p(0)?, p(1)?),
            1 | 41..=46 | 48..=52 | 59 | 4461 | 4462 => Tipo::Nessuno,
            _ => return Ok(()),
        };
        // Un tipo è fatto di tipi già visti (solo un puntatore può guardare avanti): così nessuno contiene sé stesso.
        let visto = |t: &u32| self.tipi.get(*t as usize).is_some_and(|t| *t != Tipo::Nessuno);
        let pronti = match &tipo {
            Tipo::Vettore(t, n) | Tipo::Matrice(t, n) => visto(t) && (1..=16).contains(n),
            Tipo::Array(t, _) | Tipo::Aperto(t) | Tipo::Letta(t) => visto(t),
            Tipo::Struttura(t) => t.iter().all(visto),
            _ => true,
        };
        if !pronti || tipo != Tipo::Nessuno && visto(&i.id) {
            return Err(Errore::Rotto("tipo fatto di niente"));
        }
        if i.id != 0 {
            self.tipi[i.id as usize] = tipo;
        }
        self.globali.push(i);
        Ok(())
    }

    /// Le parole di un'istruzione, dopo il tipo e il nome.
    pub fn di(&self, i: &Istr) -> &[u32] {
        &self.parole[i.da as usize..][..i.n as usize]
    }
    pub fn tipo(&self, t: u32) -> Esito<&Tipo> {
        self.tipi.get(t as usize).filter(|t| **t != Tipo::Nessuno).ok_or(Errore::Rotto("tipo sconosciuto"))
    }
    /// Il tipo di un valore.
    pub fn tipo_di(&self, id: u32) -> Esito<u32> {
        self.def.get(id as usize).map(|d| d.tipo).filter(|t| *t != 0).ok_or(ROTTO)
    }
    pub fn deco(&self, id: u32, quale: u32) -> Option<u32> {
        self.deco_di(id, TUTTO, quale)
    }
    pub fn deco_membro(&self, id: u32, membro: u32, quale: u32) -> Option<u32> {
        self.deco_di(id, membro, quale)
    }
    fn deco_di(&self, id: u32, membro: u32, quale: u32) -> Option<u32> {
        self.deco.get(&(id, membro))?.iter().find(|d| d.0 == quale).map(|d| d.1)
    }
    pub fn modo(&self, funzione: u32, quale: u32) -> Option<&[u32]> {
        self.modi.iter().find(|m| m.0 == funzione && m.1 == quale).map(|m| &m.2[..])
    }
}
