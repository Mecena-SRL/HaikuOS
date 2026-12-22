//! Il brano che suona: il motore di `suite` diviso in due. Qui resta chi prepara le modifiche; chi suona lo
//! tiene il sistema su un altro processore (`Cosa::Fonte`), e la testina è dove la scheda dice che si sente
//! adesso. Senza scheda resta l'orologio, muto.
use crate::suono::{apri, Apri, Cosa, Fonte, Voce};
use alloc::{boxed::Box, vec::Vec};
use suite::diapason::{Bank, Engine, Remote, Song, Stage, Track};

const FREQ: u32 = 48000;

/// I picchi di ogni traccia e dell'uscita, in decibel.
pub type Livelli = (Vec<[f32; 2]>, [f32; 2]);

const SILENZIO: Livelli = (Vec::new(), [-120.0; 2]);

struct Palco(Stage);

impl Fonte for Palco {
    fn riempi(&mut self, q31: &mut [i32]) {
        self.0.fill(q31);
    }
}

pub struct Motore {
    bank: Bank,
    apri: Apri,
    voce: Option<(Box<dyn Voce>, Remote)>,
    muto: bool,
    /// Il brano è cambiato: il motore prende la modifica mentre suona.
    pub vecchio: bool,
    /// Il brano chiede forse altri campioni registrati.
    pub chiede: bool,
    suona: bool,
    /// Il tick da cui si è partiti, e senza voce i millisecondi passati.
    da: u32,
    passati: u64,
    pub livelli: Livelli,
}

impl Default for Motore {
    fn default() -> Motore {
        Motore { bank: Bank::default(), apri, voce: None, muto: false, vecchio: false, chiede: true, suona: false, da: 0, passati: 0, livelli: SILENZIO }
    }
}

impl Motore {
    pub fn suona(&self) -> bool {
        self.suona
    }

    /// Apre un campione registrato per passo, finché il brano ha i suoi; uno strumento pronto entra anche mentre
    /// si suona. Vero se ne ha aperto uno.
    pub fn prepara(&mut self, song: &Song, suoni: &mut super::suoni::Suoni) -> bool {
        let mut leggi = |p: &str| suoni.leggi(p);
        if core::mem::take(&mut self.chiede) {
            self.bank.record(song, &mut leggi);
        }
        let fatto = self.bank.step(&mut leggi);
        self.vecchio |= fatto == Some(true);
        fatto.is_some()
    }
    /// Gli strumenti che prima non si sono aperti si riprovano.
    pub fn riprova(&mut self) {
        self.bank.retry();
        self.chiede = true;
    }
    pub fn manca(&self, t: &Track) -> bool {
        self.bank.failed(t)
    }
    /// La traccia suona registrazioni vere.
    pub fn registrata(&self, t: &Track) -> bool {
        self.bank.zones(t).is_some()
    }

    pub fn parti(&mut self, da: u32) {
        self.ferma();
        (self.suona, self.da, self.passati) = (true, da, 0);
        if let Some((v, r)) = &mut self.voce {
            r.seek(da);
            v.vai(0);
        }
    }

    pub fn ferma(&mut self) {
        self.suona = false;
        self.livelli = SILENZIO;
        if let Some((v, _)) = &mut self.voce {
            v.suona(false);
        }
    }

    /// Un passo della scrivania, `dt` millisecondi dopo il precedente: il tick che si sente.
    pub fn passo(&mut self, song: &Song, dt: u32) -> Option<u32> {
        if !self.suona {
            return None;
        }
        if self.voce.is_none() && !self.muto {
            let mut e = Engine::with(song, FREQ, None, &mut self.bank);
            e.seek(gira(song, self.da, self.da));
            let (r, s) = e.split();
            self.voce = (self.apri)(Cosa::Fonte(FREQ, 2, Box::new(Palco(s)))).map(|v| (v, r));
            (self.muto, self.vecchio) = (self.voce.is_none(), false);
        }
        let Some((v, r)) = &mut self.voce else {
            // Muto: il tempo passa lo stesso.
            self.passati += dt as u64;
            return Some(gira(song, self.da, self.da + song.tick_at(self.passati)));
        };
        if self.vecchio {
            self.vecchio = !r.update(song, None, &mut self.bank);
        }
        v.suona(true);
        let qui = v.ms() as u64 * FREQ as u64 / 1000;
        let Some(m) = r.heard(qui) else { return Some(self.da) };
        self.livelli = (m.tracks.clone(), m.master);
        Some(gira(song, m.tick, m.tick + song.tick_at(qui.saturating_sub(m.at) * 1000 / FREQ as u64)))
    }
}

/// Il tick `t` di chi è partito da `da`, riportato dentro il ciclo come fa il motore.
fn gira(song: &Song, da: u32, t: u32) -> u32 {
    let (a, b) = (song.cycle.0 * song.bar(), song.cycle.1 * song.bar());
    if !song.cycle_on || b <= a || t < b {
        t
    } else if da >= b {
        a + (t - da) % (b - a)
    } else {
        a + (t - b) % (b - a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use suite::diapason::vento;

    /// La scheda finta: va avanti di un passo ogni volta che la si fa suonare, e calcola come farebbe il sistema.
    struct Finta(u64, usize, Option<Box<dyn Fonte>>);
    std::thread_local!(static SENTITO: core::cell::RefCell<Vec<i32>> = const { core::cell::RefCell::new(Vec::new()) });
    impl Voce for Finta {
        fn posto(&self) -> usize {
            0
        }
        fn scrivi(&mut self, _: &[i32]) {}
        fn ms(&mut self) -> u32 {
            let mut q = [0; 512];
            while (self.1 as u64) < (self.0 + 40) * FREQ as u64 / 1000 {
                self.2.as_mut().unwrap().riempi(&mut q);
                SENTITO.with_borrow_mut(|s| s.extend(q));
                self.1 += 256;
            }
            self.0 as u32
        }
        fn vai(&mut self, ms: u32) {
            (self.0, self.1) = (ms as u64, 0);
        }
        fn suona(&mut self, si: bool) {
            self.0 += si as u64 * 16;
        }
        fn vuota(&self) -> bool {
            false
        }
    }
    fn finta(c: Cosa) -> Option<Box<dyn Voce>> {
        let Cosa::Fonte(_, _, f) = c else { return None };
        Some(Box::new(Finta(0, 0, Some(f))))
    }

    #[test]
    fn suona_a_tempo_e_gira() {
        let mut s = vento::brano();
        let bar = s.bar();
        let mut m = Motore { apri: finta, ..Motore::default() };
        // Parte mezza battuta prima della fine del ciclo e torna in cima.
        s.cycle_on = true;
        m.parti(20 * bar - bar / 2);
        let v: Vec<u32> = (0..100).filter_map(|_| m.passo(&s, 16)).collect();
        assert!(v[0] < 20 * bar && v[0] >= 20 * bar - bar / 2 && v.iter().all(|&t| (12 * bar..20 * bar).contains(&t)), "{v:?}");
        let giro = v.iter().position(|&t| t < 13 * bar).unwrap();
        assert!((70..80).contains(&giro), "mezza battuta a 100 è 1,2 secondi: {giro}");
        assert!(SENTITO.with_borrow(|q| q.iter().any(|&x| x > 1 << 26)), "si sente");
        assert!(m.livelli.1[0] > -40.0 && m.livelli.0.len() == s.tracks.len());
        // Cambiando il brano la testina non si ferma.
        let prima = *v.last().unwrap();
        s.tracks[2].mute = true;
        m.vecchio = true;
        assert!(m.passo(&s, 16).unwrap() >= prima);
        m.ferma();
        assert_eq!(m.passo(&s, 16), None);
        // E si riparte da dove si vuole, con le modifiche fatte da fermi.
        s.tracks[0].vol = 30;
        m.vecchio = true;
        m.parti(14 * bar);
        assert_eq!(m.passo(&s, 16).map(|t| t / bar), Some(14));
        assert!(!m.vecchio && m.livelli.0.len() == s.tracks.len());
    }

    #[test]
    fn senza_scheda_il_tempo_passa_lo_stesso() {
        let s = vento::brano();
        let mut m = Motore { muto: true, ..Motore::default() };
        m.parti(0);
        let t = (0..150).filter_map(|_| m.passo(&s, 16)).last().unwrap();
        assert_eq!(t, s.bar(), "due secondi e quattro decimi, una battuta a 100");
    }
}
