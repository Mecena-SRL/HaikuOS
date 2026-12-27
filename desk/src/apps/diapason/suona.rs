//! Il brano che suona: il motore di `suite` diviso in due. Qui resta chi prepara le modifiche; chi suona lo
//! tiene il sistema su un altro processore (`Cosa::Fonte`), e la testina è dove la scheda dice che si sente
//! adesso. Senza scheda resta l'orologio, muto.
//!
//! Il brano è pronto 40 millesimi prima: per chi suona o canta sarebbero troppi. Perciò la traccia accesa dal vivo
//! (`vivo`) ha un motore solo suo che calcola dentro il giro della scheda (`Cosa::Viva`), coi suoi effetti.
use crate::suono::{apri, Apri, Cosa, Fonte, Voce};
use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use haudio::{engine::Play, midi::Msg};
use prisma::audio::dsp::Probe;
use suite::diapason::{Bank, Direct, Engine, Queue, Remote, Song, Stage, Track, Voice, Watch, TPQ};

pub(super) const FREQ: u32 = 48000;

/// I picchi di ogni traccia e dell'uscita, in decibel.
pub type Livelli = (Vec<[f32; 2]>, [f32; 2]);

const SILENZIO: Livelli = (Vec::new(), [-120.0; 2]);

struct Palco(Stage);

impl Fonte for Palco {
    fn riempi(&mut self, q31: &mut [i32]) {
        self.0.fill(q31);
    }
}

/// Ciò che la scheda dice a chi disegna mentre si suona dal vivo.
struct Filo {
    /// I tasti giù, da qualunque tastiera: un bit per nota.
    giu: [AtomicU32; 4],
    /// Quanti fotogrammi ha già calcolato: l'orologio dei colpi. Ricomincia da capo dopo un giorno.
    ora: AtomicU32,
    /// I messaggi arrivati, e quando.
    colpi: Queue<(u32, [u8; 3])>,
}

/// Chi c'è davvero sui due canali di un ingresso: su un'interfaccia da studio il microfono è attaccato a uno solo.
#[derive(Default)]
struct Canali {
    /// Quanto è forte ognuno, sull'ultimo secondo, e se finora sono stati diversi.
    e: [f32; 2],
    diversi: bool,
}

impl Canali {
    fn senti(&mut self, q31: &[i32]) {
        let n = q31.len() / 2;
        let mut e = [0.0; 2];
        for f in q31.chunks_exact(2) {
            self.diversi |= f[0] != f[1];
            (0..2).for_each(|c| e[c] += (f[c] as f32 / 2147483648.0) * (f[c] as f32 / 2147483648.0));
        }
        let k = (n as f32 / FREQ as f32).min(1.0);
        (0..2).for_each(|c| self.e[c] += e[c] / FREQ as f32 - self.e[c] * k);
    }
    /// È già entrato qualcosa più forte di −60 dB: di chi è si può dire.
    fn si_sente(&self) -> bool {
        self.e[0].max(self.e[1]) > 1e-6
    }
    /// Il canale solo, se è uno: l'altro è uguale, o è più debole di trenta decibel.
    fn solo(&self) -> Option<usize> {
        (0..2).find(|&c| !self.diversi || self.e[c] > 1000.0 * self.e[1 - c])
    }
}

/// Chi suona dal vivo; per una voce, i canali di ciò che entra e quanto si è già messa in mezzo.
struct Mani(Direct, Arc<Filo>, Option<(Canali, f32)>);

impl Play for Mani {
    fn play(&mut self, q31: &mut [i32], _: usize) -> bool {
        if let Some((c, m)) = &mut self.2 {
            c.senti(q31);
            let solo = c.solo();
            let da = solo.unwrap_or((c.e[1] > c.e[0]) as usize);
            for f in q31.chunks_exact_mut(2) {
                *m += (solo.is_some() as u32 as f32 - *m) * 0.01;
                f[1 - da] += ((f[da] as f32 - f[1 - da] as f32) * *m) as i32;
            }
        }
        self.0.fill(q31);
        self.1.ora.fetch_add(q31.len() as u32 / 2, Relaxed);
        true
    }
    fn midi(&mut self, m: Msg) {
        let b = m.bytes();
        let b = [b[0], b.get(1).copied().unwrap_or(0), b.get(2).copied().unwrap_or(0)];
        let (g, bit) = (&self.1.giu[b[1] as usize >> 5 & 3], 1 << (b[1] & 31));
        match (b[0] >> 4, b[1]) {
            (9, _) if b[2] > 0 => drop(g.fetch_or(bit, Relaxed)),
            (8 | 9, _) => drop(g.fetch_and(!bit, Relaxed)),
            (11, 120 | 123) => self.1.giu.iter().for_each(|g| g.store(0, Relaxed)),
            _ => {}
        }
        self.1.colpi.push((self.1.ora.load(Relaxed), b));
        self.0.midi(b);
    }
}

/// La traccia che si suona o si canta adesso.
struct Vivo {
    traccia: usize,
    voce: Box<dyn Voce>,
    capo: Remote,
    filo: Arc<Filo>,
    /// Di quanto l'orologio del brano è avanti su quello dei colpi: la media degli ultimi passi.
    scarto: Option<i32>,
    /// Il suo suono è una voce o una chitarra vera: ciò che entra, da registrare.
    canta: Option<Orecchio>,
}

/// Ciò che entra dal microfono, intero, dalla parte di chi registra.
struct Orecchio {
    voce: Box<dyn Voce>,
    canali: Canali,
    picco: [f32; 2],
    /// Quanti fotogrammi se ne sono presi, e di quanto il brano è avanti su di loro: la media degli ultimi passi.
    presi: i64,
    scarto: Option<(f64, f64)>,
}

/// Un tratto di ciò che è entrato: a che punto del brano comincia (come `sentito`), sinistro e destro.
pub struct Entrato {
    pub da: i64,
    pub q31: Vec<i32>,
    /// Il canale solo, se è uno; `None` finché non si è sentito abbastanza per dirlo.
    pub solo: Option<Option<usize>>,
}

pub struct Motore {
    pub bank: Bank,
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
    /// Quanto dura la battuta di conteggio prima di partire, e quanto si è sentito finora, in fotogrammi.
    conta: u64,
    sentito: u64,
    pub livelli: Livelli,
    /// I picchi di sala ed eco, e ciò che passa nell'effetto guardato.
    pub bus: [[f32; 2]; 2],
    pub probe: Option<Probe>,
    guardato: Option<Watch>,
    vivo: Option<Vivo>,
}

impl Default for Motore {
    fn default() -> Motore {
        Motore { bank: Bank::default(), apri, voce: None, muto: false, vecchio: false, chiede: true, suona: false, da: 0, passati: 0, conta: 0, sentito: 0, livelli: SILENZIO, bus: [[-120.0; 2]; 2], probe: None, guardato: None, vivo: None }
    }
}

impl Motore {
    pub fn suona(&self) -> bool {
        self.suona
    }

    /// Apre un campione registrato per passo, finché il brano ha i suoi e la traccia `intera`, che qualcuno suona, ha
    /// tutti i suoi tasti; uno strumento pronto entra anche mentre si suona. Vero se ne ha aperto uno.
    pub fn prepara(&mut self, song: &Song, intera: Option<usize>, suoni: &mut super::suoni::Suoni) -> bool {
        let mut leggi = |p: &str| suoni.leggi(p);
        if core::mem::take(&mut self.chiede) {
            self.bank.record(song, intera, &mut leggi);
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

    /// Un motore a parte per i conti sul brano intero, coi suoni che ci sono.
    pub fn fuori_linea(&mut self, song: &Song, freq: u32) -> Engine {
        Engine::with(song, freq, None, &mut self.bank)
    }

    /// L'effetto che si sta guardando, e che cosa farne sentire.
    pub fn guarda(&mut self, w: Option<Watch>) {
        self.guardato = w;
        self.probe = None;
        if let Some((_, r)) = &mut self.voce {
            r.guarda(w);
        }
    }

    pub fn parti(&mut self, da: u32) {
        self.ferma();
        (self.suona, self.da, self.passati, self.conta, self.sentito) = (true, da, 0, 0, 0);
        if let Some(v) = &mut self.vivo {
            v.scarto = None;
            v.canta.iter_mut().for_each(|o| o.scarto = None);
        }
        if let Some((v, r)) = &mut self.voce {
            r.seek(da);
            v.vai(0);
        }
    }
    /// Parte da `da` dopo una battuta di solo metronomo.
    pub fn conta(&mut self, song: &Song, da: u32) {
        self.parti(da);
        self.conta = battito(song) * song.sig.0.max(1) as u64;
        if let Some((_, r)) = &mut self.voce {
            r.count_in();
        }
    }
    /// Il movimento del conteggio che si sente adesso, da 1.
    pub fn contando(&self, song: &Song) -> Option<u32> {
        (self.suona && self.sentito < self.conta).then(|| (self.sentito / battito(song)) as u32 + 1)
    }
    /// Quanto brano si è sentito da quando si è partiti, in fotogrammi; prima di zero si sta ancora contando.
    pub fn sentito(&self) -> i64 {
        self.sentito as i64 - self.conta as i64
    }
    /// Che cosa si è suonato dal vivo dal passo prima, e a che punto del brano (come `sentito`): non quando la finestra se
    /// ne accorge, ma quando il tasto è sceso. A brano fermo il tempo è quello dell'orologio della scheda.
    pub fn colpi(&mut self) -> Vec<(i64, [u8; 3])> {
        let Some(v) = &mut self.vivo else { return Vec::new() };
        if self.suona {
            let s = (self.sentito as u32).wrapping_sub(v.filo.ora.load(Relaxed)) as i32;
            // Un salto è la scheda che si è fermata un momento.
            v.scarto = Some(v.scarto.filter(|o| o.abs_diff(s) < FREQ / 10).map_or(s, |o| o + (s - o) / 8));
        }
        let (scarto, conta) = if self.suona { (v.scarto.unwrap_or(0) as u32, self.conta as i64) } else { (0, 0) };
        core::iter::from_fn(|| v.filo.colpi.pop()).map(|(t, m)| (t.wrapping_add(scarto) as i32 as i64 - conta, m)).collect()
    }

    /// Che cosa è entrato dal microfono dal passo prima.
    pub fn entrato(&mut self) -> Option<Entrato> {
        let o = self.vivo.as_mut()?.canta.as_mut()?;
        let mut q31 = Vec::new();
        let (n, us) = o.voce.raccogli(&mut q31)?;
        o.canali.senti(&q31);
        let mut p = [0u32; 2];
        q31.chunks_exact(2).for_each(|f| (0..2).for_each(|c| p[c] = p[c].max(f[c].unsigned_abs())));
        if !q31.is_empty() {
            o.picco = p.map(|p| prisma::audio::math::to_db(p as f32 / 2147483648.0));
        }
        // Il fotogramma `n` è entrato `us` fa; adesso si sente `sentito`.
        if self.suona {
            let s = (self.sentito as i64 - us as i64 * FREQ as i64 / 1_000_000 - n as i64) as f64;
            // La scheda dice il tempo a millesimi: la media lo dice meglio.
            o.scarto = Some(match o.scarto {
                Some((k, o)) if (o - s).abs() < FREQ as f64 / 10.0 => (k + 1.0, o + (s - o) / (k + 1.0).min(400.0)),
                _ => (1.0, s),
            });
        }
        let da = o.presi + o.scarto.map_or(0, |s| s.1 as i64) - self.conta as i64;
        o.presi += q31.len() as i64 / 2;
        Some(Entrato { da, q31, solo: o.canali.si_sente().then(|| o.canali.solo()) })
    }

    pub fn ferma(&mut self) {
        self.suona = false;
        (self.livelli, self.bus, self.probe) = (SILENZIO, [[-120.0; 2]; 2], None);
        if let Some((v, _)) = &mut self.voce {
            v.suona(false);
        }
    }

    /// Accende dal vivo la traccia `t`, o spegne. Uno strumento risponde alle tastiere MIDI e a `nota`; una voce o una
    /// chitarra vera a ciò che entra. Falso: non si può (non c'è la scheda, o non c'è un ingresso).
    pub fn vivo(&mut self, song: &Song, t: Option<usize>) -> bool {
        let Some(t) = t.filter(|&t| t < song.tracks.len()) else {
            self.vivo = None;
            return true;
        };
        let canta = canta(song, t);
        if let Some(v) = self.vivo.as_mut().filter(|v| v.canta.is_some() == canta) {
            v.traccia = t;
            return self.segui(song);
        }
        self.vivo = None;
        let orecchio = |voce| Orecchio { voce, canali: Canali::default(), picco: [-120.0; 2], presi: 0, scarto: None };
        let orecchio = if canta { (self.apri)(Cosa::Ascolta(FREQ)).map(orecchio) } else { None };
        if canta && orecchio.is_none() {
            return false;
        }
        let (capo, d) = Engine::direct(song, t, FREQ, &mut self.bank);
        let filo = Arc::new(Filo { giu: Default::default(), ora: AtomicU32::new(0), colpi: Queue::new(1024) });
        self.vivo = (self.apri)(Cosa::Viva(FREQ, Box::new(Mani(d, filo.clone(), canta.then(Default::default))), canta)).map(|voce| Vivo { traccia: t, voce, capo, filo, scarto: None, canta: orecchio });
        self.vivo.is_some()
    }

    /// A ogni passo, anche da fermi: la traccia dal vivo prende le modifiche del brano. Falso: si è spenta.
    pub fn segui(&mut self, song: &Song) -> bool {
        let Some(v) = &mut self.vivo else { return false };
        if v.traccia >= song.tracks.len() || v.canta.is_some() != canta(song, v.traccia) {
            let t = Some(v.traccia).filter(|&t| t < song.tracks.len());
            return self.vivo(song, t) && t.is_some();
        }
        v.capo.update(song, Some(v.traccia), &mut self.bank);
        true
    }

    /// Un tasto suonato nella finestra sulla traccia dal vivo; con forza zero si alza.
    pub fn nota(&mut self, tasto: u8, forza: u8) {
        if let Some(v) = &mut self.vivo {
            v.voce.nota(Msg::new(&[0x90, tasto & 127, forza & 127]));
        }
    }

    /// Le note giù adesso sulla traccia dal vivo, da qualunque tastiera: un bit per nota.
    pub fn giu(&self) -> u128 {
        self.vivo.as_ref().map_or(0, |v| v.filo.giu.iter().rev().fold(0, |n, g| n << 32 | g.load(Relaxed) as u128))
    }

    /// La latenza misurata adesso, in milionesimi di secondo: da ciò che entra, o dal tasto, alla scheda. `None`: spento,
    /// o messo a tacere perché il microfono sentirebbe gli altoparlanti (servono le cuffie).
    pub fn ritardo(&mut self) -> Option<u32> {
        self.vivo.as_mut()?.voce.ritardo()
    }

    /// Il picco di ciò che si suona o che entra, in decibel, e gli effetti saltati perché farebbero aspettare.
    pub fn dal_vivo(&mut self) -> Option<([f32; 2], &[&'static str])> {
        let v = self.vivo.as_mut()?;
        let l = v.capo.heard(u64::MAX).and_then(|m| m.tracks.first().copied()).unwrap_or([-120.0; 2]);
        // Di una voce conta quanto è forte ciò che si registra, anche se per non fischiare non si riascolta.
        Some((v.canta.as_ref().map_or(l, |o| o.picco), v.capo.slow()))
    }

    /// Un passo della scrivania, `dt` millisecondi dopo il precedente: il tick che si sente.
    pub fn passo(&mut self, song: &Song, dt: u32) -> Option<u32> {
        if !self.suona {
            return None;
        }
        if self.voce.is_none() && !self.muto {
            let mut e = Engine::with(song, FREQ, None, &mut self.bank);
            e.seek(gira(song, self.da, self.da));
            if self.conta > 0 {
                e.count_in();
            }
            let (mut r, s) = e.split();
            r.guarda(self.guardato);
            self.voce = (self.apri)(Cosa::Fonte(FREQ, 2, Box::new(Palco(s)))).map(|v| (v, r));
            (self.muto, self.vecchio) = (self.voce.is_none(), false);
        }
        let Some((v, r)) = &mut self.voce else {
            // Muto: il tempo passa lo stesso.
            self.passati += dt as u64;
            self.sentito = self.passati * FREQ as u64 / 1000;
            return Some(gira(song, self.da, self.da + song.tick_at(self.sentito.saturating_sub(self.conta) * 1000 / FREQ as u64)));
        };
        if self.vecchio {
            self.vecchio = !r.update(song, None, &mut self.bank);
        }
        v.suona(true);
        let qui = v.ms() as u64 * FREQ as u64 / 1000;
        self.sentito = qui;
        let Some(m) = r.heard(qui) else { return Some(self.da) };
        self.livelli = (m.tracks.clone(), m.master);
        (self.bus, self.probe) = (m.bus, m.probe);
        if qui < self.conta {
            return Some(self.da);
        }
        Some(gira(song, m.tick, m.tick + song.tick_at(qui.saturating_sub(m.at) * 1000 / FREQ as u64)))
    }
}

/// Un movimento in fotogrammi, contato come fa il motore.
fn battito(song: &Song) -> u64 {
    (song.beat() as u64 * FREQ as u64 * 60 / (song.bpm.max(1) as u64 * TPQ as u64)).max(1)
}

/// I tick di `f` fotogrammi del brano, anche prima di zero.
pub(super) fn tick(song: &Song, f: i64) -> i64 {
    f * song.bpm as i64 * TPQ as i64 / (60 * FREQ as i64)
}

/// E il contrario.
pub(super) fn fotogrammi(song: &Song, t: i64) -> i64 {
    t * 60 * FREQ as i64 / (song.bpm as i64 * TPQ as i64)
}

/// Il suono della traccia `t` viene da un ingresso.
pub(super) fn canta(song: &Song, t: usize) -> bool {
    let t = &song.tracks[t];
    t.sampler.is_none() && t.patch().voice == Voice::Audio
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
pub(super) mod tests {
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

    /// La scheda finta di chi suona dal vivo: tiene chi calcola, e la prova fa i giri.
    struct Diretta(bool);
    std::thread_local!(static MANI: core::cell::RefCell<Option<Box<dyn Play>>> = const { core::cell::RefCell::new(None) });
    impl Voce for Diretta {
        fn posto(&self) -> usize {
            0
        }
        fn scrivi(&mut self, _: &[i32]) {}
        fn ms(&mut self) -> u32 {
            0
        }
        fn vai(&mut self, _: u32) {}
        fn suona(&mut self, _: bool) {}
        fn vuota(&self) -> bool {
            false
        }
        fn nota(&mut self, m: Msg) {
            MANI.with_borrow_mut(|d| d.as_mut().unwrap().midi(m));
        }
        fn ritardo(&mut self) -> Option<u32> {
            Some(self.0 as u32)
        }
    }

    pub fn diretta() -> Motore {
        let apri: Apri = |c| {
            if let Cosa::Ascolta(FREQ) = c {
                return Some(Box::new(Microfono(i64::MAX, 0)));
            }
            let Cosa::Viva(FREQ, d, ear) = c else { return None };
            MANI.set(Some(d));
            Some(Box::new(Diretta(ear)))
        };
        Motore { apri, ..Motore::default() }
    }

    std::thread_local!(static ADESSO: core::cell::Cell<i64> = const { core::cell::Cell::new(0) });
    /// Quanto ci mette ciò che entra ad arrivare al programma, in millesimi.
    const ARRIVA: i64 = 5;
    /// Il microfono finto, attaccato al secondo canale: qualcuno che sente il brano e batte un colpo a ogni mezzo secondo.
    struct Microfono(i64, u64);
    impl Voce for Microfono {
        fn posto(&self) -> usize {
            0
        }
        fn scrivi(&mut self, _: &[i32]) {}
        fn ms(&mut self) -> u32 {
            0
        }
        fn vai(&mut self, _: u32) {}
        fn suona(&mut self, _: bool) {}
        fn vuota(&self) -> bool {
            false
        }
        fn raccogli(&mut self, q31: &mut Vec<i32>) -> Option<(u64, u32)> {
            let ora = (ADESSO.get() - ARRIVA) * FREQ as i64 / 1000;
            // Prima che il brano partisse era già aperto.
            if self.0 > ora {
                self.0 = ora - 777;
            }
            let colpo = |f: i64| if f.rem_euclid(FREQ as i64 / 2) < 96 { 1 << 29 } else { (f as i32 & 7) << 8 };
            q31.extend((self.0..ora).flat_map(|f| [0, colpo(f)]));
            self.1 += (ora - self.0) as u64;
            self.0 = ora;
            Some((self.1, ARRIVA as u32 * 1000))
        }
    }

    /// Tutte e due insieme, sullo stesso orologio: il brano, e chi suona o canta sopra.
    pub fn insieme() -> Motore {
        struct Banda(Finta);
        impl Voce for Banda {
            fn posto(&self) -> usize {
                0
            }
            fn scrivi(&mut self, _: &[i32]) {}
            fn ms(&mut self) -> u32 {
                self.0.ms()
            }
            fn vai(&mut self, ms: u32) {
                self.0.vai(ms);
                ADESSO.set(ms as i64);
            }
            fn suona(&mut self, si: bool) {
                self.0.suona(si);
                ADESSO.set(self.0 .0 as i64);
                MANI.with_borrow_mut(|d| if let (true, Some(d)) = (si, d) { (0..64).for_each(|_| _ = d.play(&mut [0; 24], 2)) });
            }
            fn vuota(&self) -> bool {
                false
            }
        }
        let apri: Apri = |c| match c {
            Cosa::Fonte(_, _, f) => Some(Box::new(Banda(Finta(0, 0, Some(f))))),
            Cosa::Ascolta(FREQ) => Some(Box::new(Microfono(i64::MAX, 0))),
            c => (diretta().apri)(c),
        };
        Motore { apri, ..Motore::default() }
    }

    #[test]
    fn dal_vivo() {
        let mut s = vento::brano();
        let v = s.add_track(suite::diapason::Kind::Audio, None);
        let mut m = diretta();
        let giri = |x: i32| {
            let mut q = [x; 4800];
            MANI.with_borrow_mut(|d| q.chunks_mut(24).for_each(|q| assert!(d.as_mut().unwrap().play(q, 2))));
            q.iter().map(|x| x.unsigned_abs()).max().unwrap()
        };
        assert!(!m.segui(&s) && m.ritardo().is_none());
        // Uno strumento: suona coi tasti, non col microfono. E il brano è fermo.
        let t = (0..v).find(|&t| s.tracks[t].kind == suite::diapason::Kind::Inst && !canta(&s, t)).unwrap();
        assert!(m.vivo(&s, Some(t)) && m.ritardo() == Some(0));
        assert_eq!(giri(1 << 28), 0);
        m.nota(60, 100);
        m.dal_vivo(); // la finestra legge a ogni passo
        assert!(giri(0) > 1 << 24 && m.giu() == 1 << 60);
        m.nota(60, 0);
        assert!(m.giu() == 0);
        assert!(m.dal_vivo().unwrap().0[0] > -60.0);
        // La voce: l'ingresso si apre adesso, e la manopola girata si sente.
        assert!(m.vivo(&s, Some(v)) && m.ritardo() == Some(1));
        assert!(giri(1 << 28) > 1 << 24);
        (s.tracks[v].vol, s.tracks[v].fx.reverb) = (0, 0);
        assert!(m.segui(&s));
        (0..60).for_each(|_| _ = giri(1 << 28));
        assert!(giri(1 << 28) < 1 << 18, "resta solo la fine della coda del riverbero");
        // La traccia sparisce, e con lei il vivo.
        s.tracks.truncate(v);
        assert!(!m.segui(&s) && m.dal_vivo().is_none());
        assert!(m.vivo(&s, None));
    }

    #[test]
    fn senza_scheda_il_tempo_passa_lo_stesso() {
        let s = Song { bpm: 100, ..vento::brano() };
        let mut m = Motore { muto: true, ..Motore::default() };
        m.parti(0);
        let t = (0..150).filter_map(|_| m.passo(&s, 16)).last().unwrap();
        assert_eq!(t, s.bar(), "due secondi e quattro decimi, una battuta a 100");
    }
}
