//! I microfoni dei portatili AMD contro un controller finto, severo dove lo è quello vero: spento non risponde, riparte solo
//! nell'ordine giusto, passa dalla tabella delle pagine, e se scrive in RAM quando non deve la prova cade. I fatti vengono da Linux
//! `sound/soc/amd`.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use haudio::acp::{Acp, Said, SPAN};
use haudio::engine::*;
use haudio::fmt::Fmt;
use haudio::hal::{Bus, Card, Config, Error, Kind, Mem};
use haudio::pipe::Pipe;

const REVS: [u8; 8] = [1, 0x60, 0x62, 0x6F, 0x63, 0x70, 0x71, 0x72];
const YES: Said = Said { mics: true, wov: Some(true) };

/// Che cosa arriva dal filo dei microfoni.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Wire {
    /// Un seno a 1 kHz su un fondo fisso, a destra al contrario.
    Voice,
    /// Solo il canale destro, e pianissimo.
    Whisper,
    /// Niente attaccato: fermo, dopo una coda che scende.
    Dead,
}

struct Model {
    rev: u8,
    now: u64,
    reg: HashMap<usize, u32>,
    /// Quando ha finito di accendersi, di azzerarsi, di partire o fermarsi.
    powered: Option<u64>,
    reset: Option<(bool, u64)>,
    turn: Option<(bool, u64)>,
    live: bool,
    /// Fotogrammi scritti dalla partenza, e da quando.
    done: u64,
    since: u64,
    pages: Vec<(u64, usize)>,
    wire: Wire,
    /// Resta qualcosa di vecchio nella coda.
    dirty: bool,
    /// Guasti: non c'è RAM, non si accende, non si azzera, non parte, non si ferma.
    poor: bool,
    dark: bool,
    stuck: bool,
    mute: bool,
    endless: bool,
    log: Vec<(usize, u32)>,
}

impl Model {
    fn new(rev: u8) -> Model {
        let pins = if rev == 1 { 0 } else { 5 };
        Model {
            rev, now: 0, reg: HashMap::from([(0x1440, pins), (0x2C1C, u32::MAX - 100_000)]), powered: None, reset: None, turn: None, live: false,
            done: 0, since: 0, pages: vec![], wire: Wire::Voice, dirty: false, poor: false, dark: false, stuck: false, mute: false, endless: false, log: vec![],
        }
    }
    fn r(&self, o: usize) -> u32 {
        *self.reg.get(&o).unwrap_or(&0)
    }
    fn power(&self) -> usize {
        if self.rev == 1 { 0x141C } else { 0x1024 }
    }
    fn mux(&self) -> Option<usize> {
        match self.rev {
            1 => Some(0x1424),
            0x60..=0x62 | 0x6F => Some(0x102C),
            _ => None,
        }
    }
    /// Acceso, sveglio e fuori dall'azzeramento.
    fn up(&self) -> bool {
        self.powered.is_some_and(|t| self.now >= t) && self.r(0x1004) == 1 && self.reset.is_none() && (self.rev < 0x70 || self.r(0x1014) == 0)
    }
    fn go(&mut self, us: u64) {
        self.now += us;
        if let Some((on, t)) = self.turn.filter(|t| self.now >= t.1) {
            self.turn = None;
            self.pump(t);
            self.live = on;
            (self.done, self.since) = (0, t);
        }
        self.pump(self.now);
    }
    /// Scrive in RAM ciò che i microfoni hanno sentito fino a `t`, sedici byte per volta.
    fn pump(&mut self, t: u64) {
        if !self.live {
            return;
        }
        let upto = (t - self.since) * 48 / 1000 / 2 * 2;
        let len = self.r(0x2C10) as u64;
        while self.done < upto {
            let n = self.done;
            let x = (n as f64 * std::f64::consts::TAU / 48.0).sin();
            let [l, r] = match self.wire {
                // I microfoni ci mettono un po' a svegliarsi.
                Wire::Voice | Wire::Whisper if n < 60 * 48 => [0.0; 2],
                Wire::Voice => [0.05 + 0.02 * x, 0.05 - 0.02 * x],
                Wire::Whisper => [0.0, 0.1 + 0.00001 * x],
                Wire::Dead => [-0.9 * (-(n as f64) / 9000.0).exp(), 0.0],
            };
            for (i, v) in [l, r].into_iter().enumerate() {
                let off = (n * 8) % len + 4 * i as u64;
                let at = self.at(self.r(0x2C0C) as u64 + off);
                unsafe { (at as *mut i32).write_volatile((v * 2f64.powi(31)) as i32 >> 8 << 8) };
            }
            self.done += 1;
            let c = self.r(0x2C1C) as u64 | (self.r(0x2C18) as u64) << 32;
            self.reg.insert(0x2C1C, (c + 8) as u32);
            self.reg.insert(0x2C18, ((c + 8) >> 32) as u32);
        }
    }
    /// Un indirizzo del blocco, tradotto con la tabella nella sua memoria.
    fn at(&self, a: u64) -> usize {
        let base = if self.rev == 1 { 0x0205_0000 } else { 0x0380_0000 };
        assert_eq!((self.r(0xC04), self.r(0xC00), self.r(0xC40)), (1 << 31 | base, 2, 1), "traduzione spenta");
        let page = a.checked_sub(0x400_0000).expect("fuori dal primo gruppo") as usize / 4096;
        let (lo, hi) = (self.r(0x10000 + 8 * page), self.r(0x10004 + 8 * page));
        assert!(hi >> 31 == 1, "pagina {page} senza tabella");
        let bus = lo as u64 | ((hi & 0x7FFF_FFFF) as u64) << 32;
        self.pages.iter().find(|p| p.0 == bus).unwrap_or_else(|| panic!("scrive a {bus:#x}: non è sua")).1 + a as usize % 4096
    }
    fn write(&mut self, o: usize, v: u32) {
        assert!(o < SPAN, "{o:#x} fuori dai registri");
        self.log.push((o, v));
        let (power, control) = (self.power(), 0x1004);
        if o == power {
            assert!(v == !0 && self.powered.is_none(), "si sta già accendendo");
            if !self.dark {
                self.powered = Some(self.now + 200);
            }
            return;
        }
        if self.dark {
            return;
        }
        assert!(self.powered.is_some_and(|t| self.now >= t), "{o:#x} = {v:#x} a blocco spento");
        if o == control || o == 0x1014 {
            assert!(o == control || self.rev >= 0x70, "registro che non c'è");
            assert!(!self.live, "spento mentre scrive in RAM");
            self.reg.insert(o, v);
        } else if o == 0x1000 {
            assert_eq!(self.r(control), 1, "azzerato a orologi fermi");
            assert!(v == 1 || self.stuck || self.reset.is_some_and(|r| r.0 && self.now >= r.1), "smette di azzerare prima del tempo");
            assert!(v == 0 || !self.dirty, "microfoni accesi, o coda piena");
            if v == 1 {
                // Tutto torna com'era, tranne il conto dei byte e l'orologio.
                (self.live, self.turn) = (false, None);
                self.reg.retain(|r, _| [0x1004, 0x1014, 0x1424, 0x102C, 0x1440, 0x2C18, 0x2C1C].contains(r));
            }
            self.reset = Some((v == 1, self.now + if self.stuck { u64::MAX / 2 } else { 20 }));
        } else {
            assert!(self.up(), "{o:#x} = {v:#x} mentre dorme");
            assert!(![0x1424, 0x102C].contains(&o) || self.mux() == Some(o), "registro che non c'è");
            match o {
                0x2C08 if v == 1 => {
                    assert_eq!(self.r(0x2C04), 1, "i microfoni prima della copia");
                    assert_eq!((self.r(0x2C28), self.r(0x2C2C), self.r(0x2C60), self.r(0x2C5C) & 0x18), (0, 2, 7, 0x18));
                    assert!(self.mux().is_none_or(|m| self.r(m) == 3), "orologio sbagliato");
                    assert!(self.r(0x2C10) > 0 && self.r(0x2C10).is_multiple_of(self.r(0x2C20)));
                    self.turn = (!self.mute).then_some((true, self.now + 30));
                    self.dirty = true;
                }
                0x2C08 if !self.endless => self.turn = Some((false, self.now + 30)),
                0x2C04 if v == 0 => assert!(!self.live || self.endless, "prima si ferma la copia"),
                0x2C24 if self.r(0x2C04) == 0 => self.dirty = false,
                _ => {}
            }
            self.reg.insert(o, v);
        }
    }
    fn read(&mut self, o: usize) -> u32 {
        assert!(o < SPAN);
        if o == self.power() + 4 {
            return match self.powered {
                Some(t) if self.now >= t => 0,
                Some(_) => 1,
                None => 2,
            };
        }
        if self.powered.is_none_or(|t| self.now < t) {
            return !0;
        }
        if o == 0x1000 {
            return match self.reset {
                Some((on, t)) if self.now >= t => {
                    if on { 0x1_0001 } else { self.reset = None; 0 }
                }
                Some((on, _)) => if on { 0 } else { 0x1_0001 },
                None => 0,
            };
        }
        if o == 0x2C08 {
            return self.r(o) & 1 | (self.live as u32) << 1;
        }
        self.r(o)
    }
    /// Una notte in S3: tutto spento.
    fn s3(&mut self) {
        (self.live, self.dirty, self.turn, self.reset, self.powered) = (false, false, None, None, None);
        self.reg.retain(|r, _| *r == 0x1440);
    }
    /// Nessuno ascolta: spento, e la RAM resa.
    fn idle(&self) -> bool {
        !self.live && self.pages.is_empty() && self.mux().is_none_or(|m| self.r(m) == 0) && if self.rev >= 0x70 { self.r(0x1014) == 1 } else { self.r(0x1004) == 0 }
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Model>>);

impl Fake {
    fn m(&self) -> std::sync::MutexGuard<'_, Model> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn later(&self, us: u64) {
        self.m().go(us);
    }
}

impl Bus for Fake {
    fn read(&self, off: usize, size: u8) -> u32 {
        assert_eq!((size, off % 4), (4, 0));
        self.m().read(off)
    }
    fn write(&self, off: usize, size: u8, v: u32) {
        assert_eq!((size, off % 4), (4, 0));
        self.m().write(off, v);
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        if self.m().poor {
            return None;
        }
        let l = std::alloc::Layout::from_size_align(bytes, 4096).unwrap();
        let at = unsafe { std::alloc::alloc_zeroed(l) } as usize;
        // Sopra i 4 GB: le due metà dell'indirizzo contano.
        let bus = 0x12_3450_0000;
        self.m().pages.extend((0..bytes / 4096).map(|i| (bus + i as u64 * 4096, at + i * 4096)));
        Some(Mem { at, bus, len: bytes })
    }
    fn free(&mut self, m: Mem) {
        let mut g = self.m();
        assert!(!g.live, "la RAM è ancora sua");
        g.pages.retain(|p| p.1 < m.at || p.1 >= m.at + m.len);
    }
    fn now_us(&self) -> u64 {
        self.m().go(1);
        self.m().now
    }
}

fn build(rev: u8, said: Said, spoil: impl Fn(&mut Model)) -> (Fake, Option<Acp>) {
    let mut m = Model::new(rev);
    spoil(&mut m);
    let f = Fake(Arc::new(Mutex::new(m)));
    let c = Acp::new(Box::new(f.clone()), rev, said);
    (f, c)
}

const C48: Config = Config::new(48_000, 2, Fmt::S32);

#[test]
fn ogni_generazione() {
    for rev in REVS {
        // Una volta il firmware lo sta già accendendo.
        let (f, c) = build(rev, YES, |m| m.powered = (rev % 2 == 0).then_some(300));
        let mut c = c.unwrap_or_else(|| panic!("{rev:#x}"));
        assert!(f.m().idle(), "{rev:#x}: acceso senza motivo");
        let p = c.ports()[0];
        assert_eq!((p.input, p.kind, p.plugged, c.raw_mic(0)), (true, Kind::Mic, true, true));
        assert_eq!(c.fit(0, Config::new(44_100, 1, Fmt::S16)), Some(C48));
        assert!(!c.poll());
        for _ in 0..2 {
            let clock = || f.now_us();
            let r = haudio::conform::run(&mut c, 0, 20, &clock).unwrap_or_else(|e| panic!("{rev:#x}: {e:?}"));
            assert!(r.tried == 1 && r.ppm < 3000 && r.jump <= 2, "{rev:#x}: {r:?}");
            assert!(f.m().idle(), "{rev:#x}: resta acceso");
        }
        assert_eq!(c.open(1, C48), Err(Error::Unsupported));
        c.open(0, C48).unwrap();
        assert_eq!(c.open(0, C48), Err(Error::Unsupported), "già aperto");
        assert!(!c.poll());
        f.later(1000);
        assert!((40..60).contains(&c.pos(0).unwrap()));
        c.close(0);
        c.close(0);
        assert_eq!((c.pos(0), c.ring(0).len()), (Err(Error::Unsupported), 0));
    }
}

/// Ciò che si legge è ciò che è stato detto, anche quando il conto dei byte passa i 32 bit, e di nuovo dopo il sonno.
#[test]
fn registra_e_riprende_dopo_il_sonno() {
    for rev in REVS {
        let (f, c) = build(rev, YES, |_| ());
        let mut e = Engine::new();
        e.add_card(Box::new(c.unwrap()));
        let pipe = Pipe::new(48_000 * 8);
        e.attach(1, To::In, C48, Source::Pipe(pipe.clone())).unwrap();
        for round in ["prima", "dopo il sonno"] {
            for i in 0..600 {
                f.later(1000);
                e.tick(1000);
                if i % 10 == 0 {
                    e.rest();
                }
                if i == 400 {
                    pipe.clear();
                }
            }
            let mut b = vec![0; 4800 * 8];
            assert_eq!(pipe.read(&mut b), b.len(), "{rev:#x} {round}");
            let v: Vec<f64> = b.as_chunks::<4>().0.iter().map(|b| i32::from_le_bytes(*b) as f64 / 2f64.powi(31)).collect();
            for ch in 0..2 {
                let x: Vec<f64> = v.iter().skip(ch).step_by(2).copied().collect();
                let top = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
                assert!((top - 0.2).abs() < 0.002, "{rev:#x} {round} {ch}: {top}");
                // Lo stesso seno dall'inizio alla fine: un giro dopo è uguale, mezzo giro dopo è il contrario.
                assert!((48..x.len()).all(|i| (x[i] - x[i - 48]).abs() < 0.001 && (x[i] + x[i - 24]).abs() < 0.002), "{rev:#x} {round} {ch}: un buco");
            }
            // Il destro è il contrario del sinistro: non si sono scambiati né mescolati.
            assert!(v.chunks(2).all(|p| (p[0] + p[1]).abs() < 0.002));
            e.sleep();
            f.m().s3();
            e.wake();
        }
    }
}

/// Che cosa dice il firmware, e a che cosa servono i piedini del processore.
#[test]
fn quando_ci_sono() {
    let said = |mics, wov| Said { mics, wov };
    let on = |rev, s, pins: u32| build(rev, s, |m| _ = m.reg.insert(0x1440, pins)).1.map(|c| c.ports()[0].plugged);
    // Dal 2020: basta il metodo, che vince anche sulla descrizione.
    for (s, want) in [(said(false, Some(true)), Some(true)), (said(true, None), Some(true)), (said(true, Some(false)), None), (said(false, None), None)] {
        assert_eq!(on(1, s, 0), want, "{s:?}");
    }
    // Dal 2022: se non lo dice chiaramente si ascolta; dal 2023 no.
    for (s, sure) in [(YES, true), (said(true, None), true), (said(true, Some(false)), false), (said(false, Some(true)), false), (said(false, None), false)] {
        assert_eq!(on(0x6F, s, 5), Some(sure), "{s:?}");
        for rev in [0x63, 0x70, 0x72] {
            assert_eq!(on(rev, s, 5), sure.then_some(true), "{rev:#x} {s:?}");
        }
    }
    for pins in 0..=25 {
        let (six, new) = ((4..=8).contains(&pins), (17..=20).contains(&pins));
        let ten = (10..=14).contains(&pins);
        for (rev, want) in [(1, true), (0x62, six), (0x60, six || ten), (0x6F, six || ten), (0x63, six || ten), (0x70, six || ten || new), (0x72, six || ten || new)] {
            assert_eq!(on(rev, YES, pins), want.then_some(true), "{rev:#x} {pins}");
        }
    }
    // Schede che non conosciamo: non si toccano.
    for rev in [0, 2, 0x50, 0x61, 0x64, 0x73, 0x7F] {
        let (f, c) = build(rev, YES, |_| ());
        assert!(c.is_none() && f.m().log.is_empty(), "{rev:#x}");
    }
}

/// Il firmware non lo dice: un microfono vero si sente, un filo staccato no.
#[test]
fn nel_dubbio_si_ascolta() {
    for (wire, there) in [(Wire::Voice, true), (Wire::Whisper, true), (Wire::Dead, false)] {
        let (f, c) = build(0x60, Said::default(), |m| m.wire = wire);
        let mut c = c.unwrap();
        assert_eq!(c.open(0, C48), Err(Error::Unsupported), "non si sa ancora");
        let first = (0..100).find(|_| {
            f.later(10_000);
            c.poll()
        });
        assert_eq!(first.is_some(), there, "{wire:?}");
        assert_eq!(c.ports()[0].plugged, there);
        assert!(f.m().idle(), "{wire:?}: ha finito di ascoltare");
        assert_eq!(c.open(0, C48).is_ok(), there);
        c.close(0);
        // I microfoni erano chiusi col tasto: al risveglio ci si riprova. E il sonno può arrivare a metà.
        for _ in 0..2 {
            f.m().s3();
            f.m().wire = Wire::Voice;
            c.wake();
        }
        assert_eq!(f.m().idle(), there);
        f.later(200_000);
        assert_eq!(c.poll(), !there);
        assert!(c.ports()[0].plugged && f.m().idle());
        c.open(0, C48).unwrap();
        c.close(0);
    }
}

/// Un blocco che non risponde non ferma nessuno e non tiene occupata la RAM, tranne quella in cui può ancora scrivere.
#[test]
fn guasti() {
    for rev in REVS {
        for spoil in [|m: &mut Model| m.dark = true, |m: &mut Model| m.stuck = true] {
            let (f, c) = build(rev, YES, spoil);
            assert!(c.is_none() && f.m().now < 20_000, "{rev:#x}");
        }
        // Si rompe dopo.
        for spoil in [|m: &mut Model| m.mute = true, |m: &mut Model| m.stuck = true, |m: &mut Model| (m.dark, m.powered) = (true, None)] {
            let (f, c) = build(rev, YES, |_| ());
            let mut c = c.unwrap();
            spoil(&mut f.m());
            let t = f.m().now;
            assert_eq!(c.open(0, C48), Err(Error::Lost), "{rev:#x}");
            assert!(f.m().now - t < 50_000);
            assert!(!f.m().live && f.m().pages.is_empty());
        }
        let (f, c) = build(rev, YES, |m| m.poor = true);
        assert_eq!(c.unwrap().open(0, C48), Err(Error::NoSpace));
        assert!(f.m().idle(), "{rev:#x}: resta acceso");
        // La copia non si ferma da sola: la ferma l'azzeramento.
        let (f, c) = build(rev, YES, |m| m.endless = true);
        let mut c = c.unwrap();
        c.open(0, C48).unwrap();
        c.close(0);
        assert!(f.m().idle(), "{rev:#x}");
        // Non si ferma in nessun modo: la RAM resta sua.
        c.open(0, C48).unwrap();
        f.m().stuck = true;
        c.close(0);
        assert_eq!(f.m().pages.len(), 4);
    }
}
