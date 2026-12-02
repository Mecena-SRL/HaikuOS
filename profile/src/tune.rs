//! Scelta tra varianti già scritte e testate ("manopole"). Due fasi:
//!
//! 1. **Calibrazione** (`calibrate`): al primo avvio si misura ogni variante una volta, entro un
//!    budget. Una variante che sbaglia o va oltre il limite (la misura torna `None`) è scartata.
//! 2. **Adattamento** (`pick` + `report`): durante l'uso si sceglie quasi sempre la variante
//!    migliore; ogni tanto se ne prova un'altra, pagando con i gettoni concessi dal monolite.
//!
//! Regole (docs/machine-profile.md §3): menu finito, la variante 0 è la base e non si scarta mai,
//! un guasto riporta alla base, senza gettoni non si esplora, il profilo si può congelare.
//! I costi sono numeri interi nell'unità scelta dal chiamante (cicli, µs): più basso è meglio.

pub const MAX_VARIANTS: usize = 8;
pub const MAX_KNOBS: usize = 8;
/// Una variante sostituisce la scelta corrente solo se costa almeno il 3% in meno (rumore).
pub const MARGIN_PCT: u64 = 3;
/// Misure minime in uso prima che una variante possa vincere durante l'adattamento.
pub const MIN_SAMPLES: u16 = 4;

/// Indice di una manopola.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobId(pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Tabella delle manopole piena.
    Full,
    /// Numero di varianti fuori da 1..=MAX_VARIANTS.
    BadVariants,
    /// Nome già usato.
    Exists,
}

#[derive(Clone, Copy, Debug)]
struct Knob {
    name: &'static str,
    n: u8,
    chosen: u8,
    /// Bit per variante scartata. Il bit 0 (base) non si accende mai.
    dead: u8,
    cost: [u32; MAX_VARIANTS],
    samples: [u16; MAX_VARIANTS],
    /// Prossima variante da provare in esplorazione (giro).
    next: u8,
}

/// Esito di una calibrazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calib {
    pub chosen: u8,
    /// Varianti misurate (base compresa).
    pub tested: u8,
    /// Varianti scartate perché sbagliano o superano il limite.
    pub discarded: u8,
    /// Costo totale speso, nell'unità del chiamante.
    pub spent: u64,
    /// La base non ha dato una misura: si resta sulla base comunque.
    pub base_failed: bool,
}

/// Statistiche dell'adattamento, per il log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub explored: u32,
    pub switched: u32,
    pub fallbacks: u32,
}

pub struct Tuner {
    knobs: [Option<Knob>; MAX_KNOBS],
    frozen: bool,
    /// Gettoni per esplorare, nell'unità dei costi. Li concede e li revoca il monolite.
    tokens: u64,
    /// Si esplora una volta ogni `explore_every` scelte (0 = mai).
    explore_every: u32,
    tick: u32,
    stats: Stats,
}

impl Tuner {
    /// `explore_every`: 16 vuol dire al più una scelta su 16 in esplorazione (6,25%).
    pub const fn new(explore_every: u32) -> Tuner {
        Tuner { knobs: [None; MAX_KNOBS], frozen: false, tokens: 0, explore_every, tick: 0, stats: Stats { explored: 0, switched: 0, fallbacks: 0 } }
    }

    /// Registra una manopola con `n` varianti; parte dalla base (0).
    pub fn add(&mut self, name: &'static str, n: u8) -> Result<KnobId, Error> {
        if n == 0 || n as usize > MAX_VARIANTS {
            return Err(Error::BadVariants);
        }
        if self.find(name).is_some() {
            return Err(Error::Exists);
        }
        let i = self.knobs.iter().position(|k| k.is_none()).ok_or(Error::Full)?;
        self.knobs[i] = Some(Knob { name, n, chosen: 0, dead: 0, cost: [0; MAX_VARIANTS], samples: [0; MAX_VARIANTS], next: 0 });
        Ok(KnobId(i as u8))
    }

    pub fn find(&self, name: &str) -> Option<KnobId> {
        self.knobs.iter().position(|k| matches!(k, Some(k) if k.name == name)).map(|i| KnobId(i as u8))
    }

    fn k(&self, id: KnobId) -> &Knob {
        self.knobs[id.0 as usize].as_ref().expect("manopola non registrata")
    }

    fn km(&mut self, id: KnobId) -> &mut Knob {
        self.knobs[id.0 as usize].as_mut().expect("manopola non registrata")
    }

    pub fn name(&self, id: KnobId) -> &'static str {
        self.k(id).name
    }

    pub fn variants(&self, id: KnobId) -> u8 {
        self.k(id).n
    }

    pub fn chosen(&self, id: KnobId) -> u8 {
        self.k(id).chosen
    }

    pub fn dead(&self, id: KnobId) -> u8 {
        self.k(id).dead
    }

    /// Costo medio misurato di una variante (0 = mai misurata).
    pub fn cost(&self, id: KnobId, v: u8) -> u32 {
        self.k(id).cost[v as usize]
    }

    pub fn ids(&self) -> impl Iterator<Item = KnobId> + '_ {
        self.knobs.iter().enumerate().filter(|(_, k)| k.is_some()).map(|(i, _)| KnobId(i as u8))
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Imposta scelta e scartate (caricamento del profilo). Valori non validi: resta la base.
    pub fn restore(&mut self, id: KnobId, chosen: u8, dead: u8) -> bool {
        let k = self.km(id);
        let all = ((1u16 << k.n) - 1) as u8;
        // Le varianti già non disponibili (`unavailable`) restano scartate.
        let dead = (dead & all & !1) | k.dead;
        if chosen >= k.n || dead & (1 << chosen) != 0 {
            return false;
        }
        k.chosen = chosen;
        k.dead = dead;
        true
    }

    /// Varianti che questa macchina non può eseguire (istruzioni assenti o non abilitate).
    /// Si segnano come scartate prima di misurare; la base resta sempre.
    pub fn unavailable(&mut self, id: KnobId, mask: u8) {
        let k = self.km(id);
        let all = ((1u16 << k.n) - 1) as u8;
        k.dead |= mask & all & !1;
        if k.dead & (1 << k.chosen) != 0 {
            k.chosen = 0;
        }
    }

    /// Congela: `pick` torna sempre la scelta corrente e `report` non cambia nulla.
    pub fn freeze(&mut self, on: bool) {
        self.frozen = on;
    }

    pub fn frozen(&self) -> bool {
        self.frozen
    }

    /// Il monolite concede gettoni per esplorare (si sommano).
    pub fn grant(&mut self, tokens: u64) {
        self.tokens = self.tokens.saturating_add(tokens);
    }

    /// Il monolite revoca la quota: da ora niente esplorazione.
    pub fn revoke(&mut self) {
        self.tokens = 0;
    }

    pub fn tokens(&self) -> u64 {
        self.tokens
    }

    /// Misura ogni variante una volta. La base si misura sempre; le altre finché c'è budget.
    /// `measure(v)` torna il costo, oppure `None` se la variante sbaglia o supera il limite.
    pub fn calibrate(&mut self, id: KnobId, budget: u64, mut measure: impl FnMut(u8) -> Option<u32>) -> Calib {
        let n = self.k(id).n;
        let mut c = Calib { chosen: 0, tested: 0, discarded: 0, spent: 0, base_failed: false };
        for v in 0..n {
            if v > 0 && c.spent >= budget {
                break;
            }
            if self.k(id).dead & (1 << v) != 0 {
                continue;
            }
            c.tested += 1;
            let r = measure(v);
            let k = self.km(id);
            match r {
                Some(cost) => {
                    k.cost[v as usize] = cost;
                    k.samples[v as usize] = 1;
                    c.spent += cost as u64;
                }
                None if v == 0 => c.base_failed = true,
                None => {
                    k.dead |= 1 << v;
                    c.discarded += 1;
                }
            }
        }
        let k = self.km(id);
        k.chosen = if c.base_failed { 0 } else { best(k, 0, 1) };
        c.chosen = k.chosen;
        c
    }

    /// Variante da usare ora. Quasi sempre la scelta corrente; ogni `explore_every` scelte,
    /// se ci sono gettoni e il profilo non è congelato, un'altra variante viva a giro.
    pub fn pick(&mut self, id: KnobId) -> u8 {
        self.tick = self.tick.wrapping_add(1);
        let explore = !self.frozen && self.tokens > 0 && self.explore_every > 0 && self.tick.is_multiple_of(self.explore_every);
        let k = self.km(id);
        if !explore {
            return k.chosen;
        }
        for step in 1..=k.n {
            let v = (k.next + step) % k.n;
            if v != k.chosen && k.dead & (1 << v) == 0 {
                k.next = v;
                self.stats.explored += 1;
                return v;
            }
        }
        k.chosen
    }

    /// Risultato di un uso della variante `v`. Le prove fuori dalla scelta corrente consumano
    /// gettoni. `None` = la variante ha sbagliato: si scarta e, se era la scelta, si torna alla base.
    pub fn report(&mut self, id: KnobId, v: u8, cost: Option<u32>) {
        if self.frozen {
            return;
        }
        let chosen = self.k(id).chosen;
        if v != chosen {
            self.tokens = self.tokens.saturating_sub(cost.unwrap_or(0) as u64);
        }
        let k = self.km(id);
        if v >= k.n {
            return;
        }
        let Some(c) = cost else {
            if v != 0 {
                k.dead |= 1 << v;
                if k.chosen == v {
                    k.chosen = 0;
                    self.stats.fallbacks += 1;
                }
            }
            return;
        };
        let i = v as usize;
        k.cost[i] = if k.samples[i] == 0 { c } else { k.cost[i] - k.cost[i] / 8 + c / 8 };
        k.samples[i] = k.samples[i].saturating_add(1);
        let b = best(k, k.chosen, MIN_SAMPLES);
        if b != k.chosen {
            k.chosen = b;
            self.stats.switched += 1;
        }
    }
}

/// `a` batte `b` se costa almeno MARGIN_PCT in meno.
fn beats(a: u32, b: u32) -> bool {
    (a as u64) * 100 < (b as u64) * (100 - MARGIN_PCT)
}

/// Migliore variante viva con abbastanza misure, partendo da `cur` (vince a pari merito).
fn best(k: &Knob, cur: u8, min_samples: u16) -> u8 {
    let mut b = cur;
    for v in 0..k.n {
        let i = v as usize;
        if v == b || k.dead & (1 << v) != 0 || k.samples[i] < min_samples {
            continue;
        }
        if k.samples[b as usize] == 0 || beats(k.cost[i], k.cost[b as usize]) {
            b = v;
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrazione() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 3).unwrap();
        assert_eq!(t.add("blit", 2), Err(Error::Exists));
        assert_eq!(t.add("x", 0), Err(Error::BadVariants));
        assert_eq!(t.add("x", 9), Err(Error::BadVariants));
        assert_eq!(t.chosen(a), 0);
        assert_eq!(t.find("blit"), Some(a));
        for i in 1..MAX_KNOBS {
            let name: &'static str = ["a", "b", "c", "d", "e", "f", "g"][i - 1];
            t.add(name, 1).unwrap();
        }
        assert_eq!(t.add("h", 1), Err(Error::Full));
    }

    #[test]
    fn calibrazione_sceglie_la_piu_veloce() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 3).unwrap();
        let c = t.calibrate(a, u64::MAX, |v| Some([100, 60, 80][v as usize]));
        assert_eq!(c, Calib { chosen: 1, tested: 3, discarded: 0, spent: 240, base_failed: false });
        assert_eq!(t.chosen(a), 1);
    }

    #[test]
    fn rumore_non_cambia_la_base() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 2).unwrap();
        // 2% in meno: sotto il margine, resta la base.
        assert_eq!(t.calibrate(a, u64::MAX, |v| Some([100, 98][v as usize])).chosen, 0);
    }

    #[test]
    fn variante_sbagliata_scartata() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 3).unwrap();
        let c = t.calibrate(a, u64::MAX, |v| [Some(100), None, Some(90)][v as usize]);
        assert_eq!((c.chosen, c.discarded), (2, 1));
        assert_eq!(t.dead(a), 0b010);
    }

    #[test]
    fn base_mai_scartata() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 2).unwrap();
        let c = t.calibrate(a, u64::MAX, |v| [None, Some(10)][v as usize]);
        assert!(c.base_failed);
        assert_eq!((c.chosen, t.dead(a)), (0, 0));
    }

    #[test]
    fn budget_ferma_la_calibrazione() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 4).unwrap();
        let mut seen = 0;
        let c = t.calibrate(a, 150, |v| {
            seen |= 1 << v;
            Some(100)
        });
        // Base (100) + una variante (200 >= 150): le ultime due non si misurano.
        assert_eq!((c.tested, seen), (2, 0b0011));
    }

    #[test]
    fn senza_gettoni_non_si_esplora() {
        let mut t = Tuner::new(2);
        let a = t.add("blit", 3).unwrap();
        for _ in 0..10 {
            assert_eq!(t.pick(a), 0);
        }
        t.grant(1000);
        let picks: Vec<u8> = (0..6).map(|_| t.pick(a)).collect();
        assert_eq!(picks, [0, 1, 0, 2, 0, 1]);
        t.revoke();
        assert!((0..6).all(|_| t.pick(a) == 0));
    }

    #[test]
    fn adattamento_passa_alla_migliore_e_paga_gettoni() {
        let mut t = Tuner::new(2);
        let a = t.add("blit", 2).unwrap();
        t.calibrate(a, u64::MAX, |v| Some([100, 100][v as usize]));
        t.grant(10_000);
        for _ in 0..40 {
            let v = t.pick(a);
            t.report(a, v, Some([100, 50][v as usize]));
        }
        assert_eq!(t.chosen(a), 1);
        assert_eq!(t.stats().switched, 1);
        assert!(t.tokens() < 10_000);
    }

    #[test]
    fn guasto_torna_alla_base() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 2).unwrap();
        t.calibrate(a, u64::MAX, |v| Some([100, 50][v as usize]));
        assert_eq!(t.chosen(a), 1);
        t.report(a, 1, None);
        assert_eq!((t.chosen(a), t.dead(a), t.stats().fallbacks), (0, 0b10, 1));
        // Una variante scartata non torna in esplorazione.
        t.grant(1000);
        assert!((0..64).all(|_| t.pick(a) == 0));
    }

    #[test]
    fn congelato_non_cambia() {
        let mut t = Tuner::new(1);
        let a = t.add("blit", 2).unwrap();
        t.grant(1000);
        t.freeze(true);
        for _ in 0..20 {
            let v = t.pick(a);
            assert_eq!(v, 0);
            t.report(a, 1, Some(1));
            t.report(a, 1, None);
        }
        assert_eq!((t.chosen(a), t.dead(a), t.tokens()), (0, 0, 1000));
    }

    #[test]
    fn varianti_non_disponibili() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 5).unwrap();
        t.unavailable(a, 0b1_1001); // base protetta: restano scartate 3 e 4
        assert_eq!(t.dead(a), 0b1_1000);
        let mut seen = 0u8;
        let c = t.calibrate(a, u64::MAX, |v| {
            seen |= 1 << v;
            Some(100 - v as u32 * 10)
        });
        assert_eq!((seen, c.tested, c.discarded, c.chosen), (0b0111, 3, 0, 2));
        // Otto varianti: la maschera copre tutti i bit.
        let b = t.add("fill", 8).unwrap();
        t.unavailable(b, 0xFF);
        assert_eq!(t.dead(b), 0xFE);
    }

    #[test]
    fn ripristino_valida() {
        let mut t = Tuner::new(16);
        let a = t.add("blit", 3).unwrap();
        assert!(!t.restore(a, 3, 0)); // fuori intervallo
        assert!(!t.restore(a, 1, 0b010)); // scelta scartata
        assert!(t.restore(a, 2, 0b011)); // il bit della base si ignora
        assert_eq!((t.chosen(a), t.dead(a)), (2, 0b010));
    }
}
