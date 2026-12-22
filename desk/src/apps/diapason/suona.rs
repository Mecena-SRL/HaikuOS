//! Il brano che suona: il motore di `suite` riempie la voce del sistema un poco in anticipo, e la
//! testina è dove la scheda dice che si sente adesso. Senza scheda resta l'orologio, muto.
use crate::suono::{apri, Cosa, Voce};
use alloc::{boxed::Box, collections::VecDeque, vec, vec::Vec};
use suite::diapason::{Bank, Engine, Song};

const FREQ: u32 = 48000;
/// Quanto si calcola per volta, quanto si sta avanti, quanto al massimo in un passo.
const BLOCCO: usize = 1024;
const SCORTA: u64 = FREQ as u64 / 5;
const PASSO: usize = 8;

/// I picchi di ogni traccia e dell'uscita, in decibel.
pub type Livelli = (Vec<[f32; 2]>, [f32; 2]);

const SILENZIO: Livelli = (Vec::new(), [-120.0; 2]);

pub struct Motore {
    bank: Bank,
    eng: Option<Engine>,
    voce: Option<Box<dyn Voce>>,
    muto: bool,
    /// Il brano è cambiato: il motore prende la modifica mentre suona.
    pub vecchio: bool,
    suona: bool,
    /// Fotogrammi dati alla voce; senza voce, quelli passati sull'orologio.
    dati: u64,
    /// Da che fotogramma si sente quale tick, coi suoi livelli.
    segni: VecDeque<(u64, u32, Livelli)>,
    pub livelli: Livelli,
}

impl Default for Motore {
    fn default() -> Motore {
        Motore { bank: Bank::default(), eng: None, voce: None, muto: false, vecchio: false, suona: false, dati: 0, segni: VecDeque::new(), livelli: SILENZIO }
    }
}

impl Motore {
    pub fn suona(&self) -> bool {
        self.suona
    }

    pub fn parti(&mut self, da: u32) {
        self.segni.clear();
        self.dati = 0;
        self.suona = true;
        self.eng = None;
        self.segni.push_back((0, da, SILENZIO));
        if let Some(v) = &mut self.voce {
            v.suona(false);
            v.vai(0);
        }
    }

    pub fn ferma(&mut self) {
        self.suona = false;
        self.eng = None;
        self.livelli = SILENZIO;
        if let Some(v) = &mut self.voce {
            v.suona(false);
        }
    }

    /// Un passo della scrivania, `dt` millisecondi dopo il precedente: il tick che si sente.
    pub fn passo(&mut self, song: &Song, dt: u32) -> Option<u32> {
        if !self.suona {
            return None;
        }
        if self.voce.is_none() && !self.muto {
            self.voce = apri(Cosa::Campioni(FREQ, 2));
            self.muto = self.voce.is_none();
        }
        let Some(v) = &mut self.voce else {
            // Muto: il tempo passa lo stesso.
            self.dati += dt as u64 * FREQ as u64 / 1000;
            let da = self.segni.front().map_or(0, |s| s.1);
            return Some(gira(song, da, da + song.tick_at(self.dati * 1000 / FREQ as u64)));
        };
        let nuovo = core::mem::take(&mut self.vecchio);
        match &mut self.eng {
            Some(e) if nuovo => e.update(song, None, &mut self.bank),
            Some(_) => {}
            None => {
                let qui = self.segni.back().map_or(0, |s| s.1);
                let e = self.eng.insert(Engine::with(song, FREQ, None, &mut self.bank));
                e.seek(gira(song, qui, qui));
            }
        }
        let e = self.eng.as_mut()?;
        let (mut pcm, mut q31) = (vec![0i16; BLOCCO * 2], Vec::with_capacity(BLOCCO * 2));
        for _ in 0..PASSO {
            let qui = v.ms() as u64 * FREQ as u64 / 1000;
            if v.posto() < BLOCCO || self.dati.saturating_sub(qui) > SCORTA {
                break;
            }
            let t = e.tick();
            e.render(&mut pcm);
            q31.clear();
            q31.extend(pcm.iter().map(|&x| (x as i32) << 16));
            v.scrivi(&q31);
            self.segni.push_back((self.dati, t, e.meters()));
            self.dati += BLOCCO as u64;
        }
        v.suona(true);
        let qui = v.ms() as u64 * FREQ as u64 / 1000;
        while self.segni.len() > 1 && self.segni[1].0 <= qui {
            self.segni.pop_front();
        }
        let s = self.segni.front()?;
        self.livelli = s.2.clone();
        Some(gira(song, s.1, s.1 + song.tick_at((qui - s.0.min(qui)) * 1000 / FREQ as u64)))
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

    struct Finta(u64, alloc::rc::Rc<core::cell::RefCell<Vec<i32>>>);
    impl Voce for Finta {
        fn posto(&self) -> usize {
            FREQ as usize
        }
        fn scrivi(&mut self, q: &[i32]) {
            self.1.borrow_mut().extend_from_slice(q);
        }
        fn ms(&mut self) -> u32 {
            self.0 as u32
        }
        fn vai(&mut self, ms: u32) {
            self.0 = ms as u64;
        }
        fn suona(&mut self, si: bool) {
            // La scheda finta va avanti di un passo ogni volta che la si fa suonare.
            self.0 += si as u64 * 16;
        }
        fn vuota(&self) -> bool {
            false
        }
    }

    #[test]
    fn suona_a_tempo_e_gira() {
        let mut s = vento::brano();
        let (bar, q) = (s.bar(), alloc::rc::Rc::default());
        let mut m = Motore { voce: Some(Box::new(Finta(0, alloc::rc::Rc::clone(&q)))), ..Motore::default() };
        // Parte mezza battuta prima della fine del ciclo e torna in cima.
        s.cycle_on = true;
        m.parti(20 * bar - bar / 2);
        let v: Vec<u32> = (0..100).filter_map(|_| m.passo(&s, 16)).collect();
        assert!(v[0] < 20 * bar && v[0] >= 20 * bar - bar / 2 && v.iter().all(|&t| (12 * bar..20 * bar).contains(&t)), "{v:?}");
        let giro = v.iter().position(|&t| t < 13 * bar).unwrap();
        assert!((70..80).contains(&giro), "mezza battuta a 100 è 1,2 secondi: {giro}");
        assert!(q.borrow().iter().any(|&x| x > 1 << 26), "si sente");
        assert!(m.livelli.1[0] > -40.0 && m.livelli.0.len() == s.tracks.len());
        // Cambiando il brano la testina non si ferma.
        let prima = *v.last().unwrap();
        s.tracks[2].mute = true;
        m.vecchio = true;
        assert!(m.passo(&s, 16).unwrap() >= prima);
        m.ferma();
        assert_eq!(m.passo(&s, 16), None);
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
