//! Cuore del Monitor attività: che cosa sta facendo il computer, detto in due modi. Il cruscotto con gli elenchi (app,
//! servizi, microkernel) e le pagine delle risorse; la mappa a strati, dall'hardware alle app, dove scegliendo una cosa
//! si accende tutto quello che usa. La modalità avanzata mostra storia, tempi e richieste per chi deve ottimizzare.
//!
//! I numeri arrivano dal sistema come testo (`foto`), con contatori che crescono: qui si fanno le differenze. Quel che
//! il sistema non misura resta «–». Disegno a comandi come `haiku-testo`; no_std + alloc, usato da `apps/monitor`
//! (isolata), dalla scrivania (`desk/src/apps/monitor.rs`) e dal comando `monitor` del Terminale (`rapporto`).
#![cfg_attr(not(test), no_std)]
extern crate alloc;
/// Le prove leggono la macchina finta delle anteprime, che ci chiama per nome.
#[cfg(test)]
extern crate self as haiku_monitor;

mod draw;
pub mod foto;
mod mappa;
mod pagine;
pub mod rapporto;
pub mod strati;
#[cfg(test)]
mod tests;

use alloc::string::String;
use alloc::vec::Vec;
use foto::*;
use haiku_testo::draw::{S_ARCHIVIO, S_CRUSCOTTO, S_FINESTRA, S_INGRANAGGIO, S_INVIA, S_MEMORIA, S_OROLOGIO, S_PROCESSORE, S_SCHEDA, S_STRATI, S_TABELLA, S_TUTTO, S_WIFI};
use haiku_testo::posti::Posti;
pub use haiku_testo::{Metrics, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_END, K_HOME, K_MENU, K_PGDN, K_PGUP, K_SHIFT, K_SYS, K_UP, SYS_CERCA, SYS_FONT, SYS_LATI, SYS_RIGA, SYS_WHEEL};
use strati::Strato;

/// Quante letture si ricordano (una al secondo: dieci minuti), e quante di ogni app.
pub const STORIA: usize = 600;
pub const STORIA_APP: usize = 120;
/// Le serie della storia: millesimi per le prime tre, poi KB al secondo.
pub const SERIE: [&str; 5] = ["Processore", "Memoria", "Grafica", "Dischi", "Rete"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vista {
    Cruscotto,
    Mappa,
    App,
    Servizi,
    Micro,
    /// Una risorsa di `SERIE`.
    Risorsa(u8),
    /// Avanzate: la storia lunga, i tempi, le richieste.
    Storia,
    Tempi,
    Richieste,
}

pub const VISTE: [(Vista, &str, u8); 13] = [
    (Vista::Cruscotto, "Cruscotto", S_CRUSCOTTO),
    (Vista::Mappa, "Mappa del sistema", S_STRATI),
    (Vista::App, "App e programmi", S_FINESTRA),
    (Vista::Servizi, "Servizi", S_INGRANAGGIO),
    (Vista::Micro, "Microkernel", S_TUTTO),
    (Vista::Risorsa(0), "Processore", S_PROCESSORE),
    (Vista::Risorsa(1), "Memoria", S_MEMORIA),
    (Vista::Risorsa(2), "Grafica", S_SCHEDA),
    (Vista::Risorsa(3), "Dischi", S_ARCHIVIO),
    (Vista::Risorsa(4), "Rete", S_WIFI),
    (Vista::Storia, "Storia", S_OROLOGIO),
    (Vista::Tempi, "Tempi", S_TABELLA),
    (Vista::Richieste, "Richieste", S_INVIA),
];

/// Quello che l'ispettore racconta.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Sel {
    /// Il computer intero.
    Tutto,
    /// Una riga `app`, con la sua sigla.
    App(String),
    Strato(Strato),
    /// Un pezzo di uno strato (`strati::PEZZI`).
    Pezzo(Strato, &'static str),
}

/// Quello che il cuore chiede al suo guscio.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Fai {
    /// Chiudi la finestra (come la ×: chiede di salvare).
    Chiudi(u32),
    /// Ferma subito, senza salvare.
    Ferma(u32),
    /// Porta davanti la finestra.
    Mostra(u32),
    /// Un file di testo in Documenti: nome e contenuto.
    Salva(String, String),
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Hit {
    Vista(Vista),
    Sel(Sel),
    /// Un'app nell'elenco: `Sel` e riga.
    Ordina(u8),
    Chiudi(u32),
    Ferma(u32),
    Conferma(bool),
    Avanzata,
}

pub struct Monitor {
    pub m: Metrics,
    pub posti: Posti,
    pub vista: Vista,
    pub sel: Sel,
    pub avanzata: bool,
    /// Questo sistema non dà misure: si dice, invece di aspettarle.
    pub muto: bool,
    /// In pausa le letture non si guardano più: la foto resta ferma.
    pub pausa: bool,
    pub foto: Foto,
    pub prima: Foto,
    storia: [Vec<u16>; 5],
    storie: Vec<(String, Vec<u16>)>,
    /// La colonna che ordina l'elenco, e se al contrario.
    ordine: (u8, bool),
    /// Quanto è scorsa la pagina, e quanto può.
    giu: i32,
    fondo: i32,
    /// La domanda prima di fermare: finestra e nome.
    chiede: Option<(u32, String)>,
    pub fai: Vec<Fai>,
    /// Quanti file esportati, per il biglietto.
    fatti: u8,
    pub(crate) hits: Vec<([i32; 4], Hit)>,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor::new()
    }
}

/// Le voci del ☰.
const V_VISTA: u16 = 1;
const V_CHIUDI: u16 = 30;
const V_FERMA: u16 = 31;
const V_MOSTRA: u16 = 32;
const V_AVANZATA: u16 = 40;
const V_PAUSA: u16 = 41;
const V_ESPORTA: u16 = 42;

impl Monitor {
    pub fn new() -> Monitor {
        Monitor {
            m: Metrics::default(),
            posti: Posti::default(),
            vista: Vista::Cruscotto,
            sel: Sel::Tutto,
            avanzata: false,
            muto: false,
            pausa: false,
            foto: Foto::default(),
            prima: Foto::default(),
            storia: Default::default(),
            storie: Vec::new(),
            ordine: (1, false),
            giu: 0,
            fondo: 0,
            chiede: None,
            fai: Vec::new(),
            fatti: 0,
            hits: Vec::new(),
        }
    }

    pub(crate) fn passo(&self) -> Passo<'_> {
        Passo { ora: &self.foto, prima: &self.prima }
    }

    /// Una lettura nuova. Falso se non cambia niente (in pausa, o la stessa di prima).
    pub fn leggi(&mut self, t: &str) -> bool {
        let f = Foto::leggi(t);
        if self.pausa || f.ora <= self.foto.ora {
            return false;
        }
        self.prima = core::mem::replace(&mut self.foto, f);
        if self.prima.ora == 0 {
            return true;
        }
        let p = Passo { ora: &self.foto, prima: &self.prima };
        let v = [p.cpu(), p.memoria(), p.gpu(), p.flusso(Tipo::Disco), p.flusso(Tipo::Rete)];
        for (s, v) in self.storia.iter_mut().zip(v) {
            metti(s, v, STORIA);
        }
        self.storie.retain(|s| self.foto.una(Tipo::App, &s.0).is_some());
        for a in self.foto.di(Tipo::App) {
            let i = self.storie.iter().position(|s| s.0 == a.sigla).unwrap_or_else(|| {
                self.storie.push((a.sigla.clone(), Vec::new()));
                self.storie.len() - 1
            });
            metti(&mut self.storie[i].1, p.di_tutto(a), STORIA_APP);
        }
        if matches!(&self.sel, Sel::App(s) if self.foto.una(Tipo::App, s).is_none()) {
            self.sel = Sel::Tutto;
        }
        true
    }

    /// Ogni quanti ms conviene una lettura.
    pub fn ogni(&self) -> u32 {
        1000
    }

    /// Le app nell'ordine scelto.
    pub(crate) fn app(&self) -> Vec<&Voce> {
        let p = self.passo();
        let mut v: Vec<&Voce> = self.foto.di(Tipo::App).collect();
        let (c, giro) = self.ordine;
        v.sort_by(|a, b| {
            let k = |x: &Voce| match c {
                2 => x.o0(APP_KB),
                3 => p.di(x, APP_GPU).unwrap_or(0),
                4 => self.richieste(x).unwrap_or(0),
                _ => p.di(x, US).unwrap_or(0),
            };
            let o = if c == 0 { a.nome.cmp(&b.nome) } else { k(b).cmp(&k(a)).then_with(|| b.o0(APP_KB).cmp(&a.o0(APP_KB))) };
            if giro { o.reverse() } else { o }
        });
        v
    }

    /// Le richieste al sistema di un'app, al secondo; un'app dentro il sistema non ne fa.
    pub(crate) fn richieste(&self, a: &Voce) -> Option<u64> {
        (0..RICHIESTE.len()).map(|i| self.passo().al_secondo(a, APP_R + i)).sum()
    }

    pub fn vai(&mut self, v: Vista) {
        if matches!(v, Vista::Storia | Vista::Tempi | Vista::Richieste) {
            self.avanzata = true;
        }
        if v != self.vista {
            (self.vista, self.giu) = (v, 0);
        }
        self.posti.scelto();
    }

    /// La finestra dell'app scelta, se si può chiudere: finestra, nome.
    fn chiudibile(&self) -> Option<(u32, String)> {
        let Sel::App(s) = &self.sel else { return None };
        let a = self.foto.una(Tipo::App, s)?;
        (a.o0(APP_STATO) & AL_SISTEMA == 0 && a.o0(APP_FIN) > 0).then(|| (a.o0(APP_FIN) as u32, a.nome.clone()))
    }

    fn voce(&mut self, id: u16) -> bool {
        match id {
            V_CHIUDI => {
                let Some(c) = self.chiudibile() else { return false };
                self.fai.push(Fai::Chiudi(c.0));
            }
            V_FERMA => {
                let Some(c) = self.chiudibile() else { return false };
                self.chiede = Some(c);
            }
            V_MOSTRA => {
                let Some(c) = self.chiudibile() else { return false };
                self.fai.push(Fai::Mostra(c.0));
            }
            V_AVANZATA => {
                self.avanzata = !self.avanzata;
                if !self.avanzata && matches!(self.vista, Vista::Storia | Vista::Tempi | Vista::Richieste) {
                    self.vai(Vista::Cruscotto);
                }
            }
            V_PAUSA => self.pausa = !self.pausa,
            V_ESPORTA => {
                self.fatti = self.fatti.wrapping_add(1);
                let t = rapporto::intero(&self.passo(), &self.storia);
                self.fai.push(Fai::Salva("Monitor attività.txt".into(), t));
            }
            i => match VISTE.get((i as usize).wrapping_sub(V_VISTA as usize)) {
                Some(v) => self.vai(v.0),
                None => return false,
            },
        }
        true
    }

    /// Un tasto, un clic o una misura: `None` = non è suo.
    pub fn key(&mut self, k: u32) -> Option<bool> {
        if self.posti.key(k, &self.m) {
            return Some(false);
        }
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 && k & SYS_LATI != SYS_LATI {
                self.giu = (self.giu - k as u8 as i8 as i32 * 40).clamp(0, self.fondo);
            } else if k & (SYS_RIGA | SYS_CERCA) == 0 {
                self.m.misura(k);
            }
            return Some(false);
        }
        if let Some((fin, _)) = self.chiede.clone() {
            let si = match k {
                13 | 10 => Some(true),
                27 => Some(false),
                _ if k & (K_CLICK | K_MENU) == K_CLICK => self.sotto(k).and_then(|h| if let Hit::Conferma(b) = h { Some(b) } else { None }),
                _ => None,
            };
            if let Some(si) = si {
                self.chiede = None;
                if si {
                    self.fai.push(Fai::Ferma(fin));
                }
            }
            return Some(false);
        }
        if k & (K_CLICK | K_MENU) == K_CLICK {
            match self.sotto(k)? {
                Hit::Vista(v) => self.vai(v),
                Hit::Sel(s) => self.scegli(s),
                Hit::Ordina(c) => self.ordine = (c, self.ordine == (c, false)),
                Hit::Chiudi(f) => self.fai.push(Fai::Chiudi(f)),
                Hit::Ferma(_) => _ = self.voce(V_FERMA),
                Hit::Avanzata => _ = self.voce(V_AVANZATA),
                Hit::Conferma(_) => {}
            }
            return Some(false);
        }
        if k & K_MENU != 0 {
            return self.voce(k as u16).then_some(false);
        }
        let pagina = (self.m.h - 80).max(40);
        match k {
            K_UP => self.passa(-1),
            K_DOWN => self.passa(1),
            K_PGUP => self.giu = (self.giu - pagina).max(0),
            K_PGDN => self.giu = (self.giu + pagina).min(self.fondo),
            K_HOME => self.giu = 0,
            K_END => self.giu = self.fondo,
            27 if self.sel != Sel::Tutto => self.sel = Sel::Tutto,
            K_DEL => return self.voce(V_CHIUDI).then_some(false),
            32 => _ = self.voce(V_PAUSA),
            _ if k & !0xFF == K_ALT => {
                let i = (k as u8).wrapping_sub(b'1') as usize;
                self.vai(VISTE.get(i).filter(|_| i < 9)?.0);
            }
            _ => return None,
        }
        Some(false)
    }

    fn sotto(&self, k: u32) -> Option<Hit> {
        let (x, y) = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
        self.hits.iter().rev().find(|(r, _)| (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y)).map(|h| h.1.clone())
    }

    /// Sceglie una cosa; premuta di nuovo si torna al computer intero.
    fn scegli(&mut self, s: Sel) {
        self.sel = if s == self.sel { Sel::Tutto } else { s };
    }

    /// Frecce: la cosa prima o dopo in quel che si sta guardando.
    fn passa(&mut self, d: i32) {
        let v: Vec<Sel> = match self.vista {
            Vista::App | Vista::Cruscotto | Vista::Tempi | Vista::Richieste => self.app().iter().map(|a| Sel::App(a.sigla.clone())).collect(),
            Vista::Servizi => strati::di(Strato::Servizi).map(|p| Sel::Pezzo(p.strato, p.sigla)).collect(),
            Vista::Micro => strati::di(Strato::Micro).map(|p| Sel::Pezzo(p.strato, p.sigla)).collect(),
            Vista::Mappa => self.app().iter().map(|a| Sel::App(a.sigla.clone())).chain(strati::STRATI[1..].iter().flat_map(|&s| strati::di(s)).filter(|p| p.col != strati::C_NO).map(|p| Sel::Pezzo(p.strato, p.sigla))).collect(),
            _ => {
                self.giu = (self.giu + d * 40).clamp(0, self.fondo);
                return;
            }
        };
        if v.is_empty() {
            return;
        }
        let i = v.iter().position(|s| *s == self.sel).map_or(if d > 0 { 0 } else { v.len() as i32 - 1 }, |i| (i as i32 + d).clamp(0, v.len() as i32 - 1));
        self.sel = v[i as usize].clone();
    }
}

/// Aggiunge un valore a una serie lunga al più `n`; quel che non si misura è `u16::MAX`.
fn metti(s: &mut Vec<u16>, v: Option<u64>, n: usize) {
    if s.len() >= n {
        s.remove(0);
    }
    s.push(v.map_or(u16::MAX, |v| v.min(u16::MAX as u64 - 1) as u16));
}
