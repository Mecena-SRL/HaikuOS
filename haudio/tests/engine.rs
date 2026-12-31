//! Il motore sopra la scheda di riferimento: tempo finto, un giro ogni millisecondo.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use haudio::engine::*;
use haudio::fmt::{Dither, Fmt};
use haudio::hal::{Card, Config, Error, Port};
use haudio::pipe::Pipe;
use haudio::soft::{Soft, Wired};

struct Bench {
    now: Arc<AtomicU64>,
    e: Engine,
    heard: Arc<Mutex<Vec<u8>>>,
}

const OUT: Dev = Dev { card: 0, port: 0 };
const IN: Dev = Dev { card: 0, port: 1 };

impl Bench {
    fn new(ppm: i64, burst: u64, mouth: impl FnMut(u64, &mut [u8]) + Send + 'static) -> Bench {
        let mut b = Bench { now: Arc::default(), e: Engine::new(), heard: Arc::default() };
        b.card(ppm, burst, mouth);
        b
    }
    fn card(&mut self, ppm: i64, burst: u64, mouth: impl FnMut(u64, &mut [u8]) + Send + 'static) {
        let h = self.heard.clone();
        let ear = Box::new(move |f: &[u8]| h.lock().unwrap().extend_from_slice(f));
        self.e.add_card(Box::new(Wired { soft: Soft::new(self.now.clone(), ppm, burst), ear, mouth: Box::new(mouth) }));
    }
    fn tick(&mut self, us: u64) {
        self.now.fetch_add(us, Relaxed);
        self.e.tick(us);
    }
    fn heard(&self, f: Fmt) -> Vec<i32> {
        let b = std::mem::take(&mut *self.heard.lock().unwrap());
        let mut v = vec![0; b.len() / f.bytes()];
        f.read(&b, &mut v);
        v
    }
}

fn bytes(f: Fmt, v: &[i32]) -> Vec<u8> {
    let mut b = vec![0; v.len() * f.bytes()];
    f.write(v, &mut b, &mut Dither::new());
    b
}

fn noise(n: usize) -> Vec<i32> {
    let mut x = 1u32;
    (0..n).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); x as i32 }).collect()
}

/// Un suono solo esce identico, bit per bit, in ogni formato intero e a ogni frequenza.
#[test]
fn intatto_bit_per_bit() {
    for (fmt, hz) in [(Fmt::S16, 44_100), (Fmt::S24, 96_000), (Fmt::S32, 192_000), (Fmt::S32, 768_000), (Fmt::U8, 8_000)] {
        let mut b = Bench::new(0, 1, |_, _| ());
        let raw = bytes(fmt, &noise(20_000));
        let p = Pipe::new(raw.len());
        p.write(&raw);
        b.e.attach(1, To::Port(OUT), Config::new(hz, 2, fmt), Source::Pipe(p)).unwrap();
        while b.heard.lock().unwrap().len() < raw.len() + 4000 * fmt.bytes() {
            b.tick(1000);
        }
        let got = std::mem::take(&mut *b.heard.lock().unwrap());
        assert!(got.windows(raw.len()).any(|w| w == raw), "{fmt:?} {hz}");
        assert_eq!(b.e.health(OUT).unwrap().xruns, 0);
    }
}

/// Latenza del motore: dal campione scritto dall'app al campione che esce dalla scheda.
#[test]
fn latenza_sotto_i_tre_millisecondi() {
    let mut b = Bench::new(0, 16, |_, _| ());
    let p = Pipe::new(4096);
    b.e.attach(1, To::Port(OUT), Config::new(48_000, 2, Fmt::S16), Source::Pipe(p.clone())).unwrap();
    // L'anticipo parte largo e si stringe: si dà il tempo che serve (tempo finto).
    (0..60_000).for_each(|_| b.tick(1000));
    b.heard(Fmt::S16);
    p.write(&bytes(Fmt::S16, &[1 << 30; 2]));
    (0..20).for_each(|_| b.tick(1000));
    let at = b.heard(Fmt::S16).iter().position(|v| *v != 0).unwrap() / 2;
    let h = b.e.health(OUT).unwrap();
    println!("dal tubo alla scheda {:.2} ms, anticipo {} fotogrammi, dichiarati {} us", at as f64 / 48.0, h.lead, h.delay_us);
    assert!(at < 3 * 48 && h.xruns == 0, "{at}");
}

/// Chi tiene i conti del tempo sa per chi lavora il giro: uno solo, o il sistema se suonano in tanti.
#[test]
fn il_giro_e_di_chi_suona() {
    let mut b = Bench::new(0, 1, |_, _| ());
    let mut voce = |app| b.e.attach(app, To::Port(OUT), Config::new(48_000, 2, Fmt::S16), Source::Pipe(Pipe::new(4096))).unwrap();
    let (uno, due) = (voce(0), voce(0));
    assert_eq!(b.e.whose(), 0, "nessuno ha detto di chi sono");
    b.e.own(uno, 13);
    b.e.own(due, 14);
    assert_eq!(b.e.whose(), 0, "in due: è del sistema");
    b.e.hold(due, true);
    (0..100).for_each(|_| b.tick(1000));
    assert_eq!(b.e.whose(), 13, "chi è in pausa non conta");
    b.e.detach(uno);
    (0..100).for_each(|_| b.tick(1000));
    assert_eq!(b.e.whose(), 0);
    b.e.attach(3, To::Port(OUT), Config::new(48_000, 2, Fmt::S16), Source::Pipe(Pipe::new(4096))).unwrap();
    assert_eq!(b.e.whose(), 3, "un'app isolata è sé stessa");
}

/// Una pausa lunga del sistema: un buco solo, poi l'anticipo è più largo e la stessa pausa non si sente.
#[test]
fn dopo_una_pausa_si_allarga() {
    let mut b = Bench::new(0, 1, |_, _| ());
    struct Dc;
    impl Play for Dc {
        fn play(&mut self, out: &mut [i32], _: usize) -> bool {
            out.fill(1 << 28);
            true
        }
    }
    b.e.attach(1, To::Port(OUT), Config::new(48_000, 2, Fmt::S32), Source::Live(Box::new(Dc))).unwrap();
    (0..30_000).for_each(|_| b.tick(1000));
    assert_eq!(b.e.health(OUT).unwrap().xruns, 0);
    b.tick(12_000);
    assert_eq!(b.e.health(OUT).unwrap().xruns, 1);
    (0..100).for_each(|_| b.tick(1000));
    b.heard(Fmt::S32);
    b.tick(12_000);
    (0..100).for_each(|_| b.tick(1000));
    assert_eq!(b.e.health(OUT).unwrap().xruns, 1);
    assert!(b.heard(Fmt::S32).iter().all(|v| *v == 1 << 28));
}

/// Un brano ha 25 ms di scorta e la stessa pausa non lo buca; appena si suona dal vivo si torna stretti.
#[test]
fn un_brano_ha_piu_scorta() {
    let mut b = Bench::new(0, 1, |_, _| ());
    let c = Config::new(48_000, 2, Fmt::S32);
    let p = Pipe::new(1 << 20);
    p.write(&bytes(Fmt::S32, &[1 << 28; 48_000 * 2]));
    let id = b.e.attach(1, To::Port(OUT), c, Source::Pipe(p)).unwrap();
    b.e.calm(id);
    (0..400).for_each(|_| b.tick(1000));
    assert_eq!(b.e.health(OUT).unwrap().lead, 1200);
    b.heard(Fmt::S32);
    b.tick(20_000);
    (0..50).for_each(|_| b.tick(1000));
    assert_eq!(b.e.health(OUT).unwrap().xruns, 0);
    assert!(b.heard(Fmt::S32).iter().all(|v| *v == 1 << 28));
    b.e.attach(1, To::Port(OUT), c, Source::Pipe(Pipe::new(4096))).unwrap();
    (0..30_000).for_each(|_| b.tick(1000));
    assert!(b.e.health(OUT).unwrap().lead < 3 * 48);
}

/// Tre app insieme, con formati, canali e frequenze diverse; volumi e instradamento.
#[test]
fn mescola_e_instrada() {
    let mut b = Bench::new(0, 1, |_, _| ());
    let dc = |v: i32, ch: u8, fmt, hz: u32| {
        let p = Pipe::new(1 << 18);
        p.write(&bytes(fmt, &vec![v; hz as usize / 10 * ch as usize]));
        (Config::new(hz, ch, fmt), Source::Pipe(p))
    };
    let (c, s) = dc(1 << 24, 2, Fmt::S32, 48_000);
    let a = b.e.attach(1, To::Port(OUT), c, s).unwrap();
    let (c, s) = dc(1 << 25, 1, Fmt::F32, 44_100);
    b.e.attach(2, To::Port(OUT), c, s).unwrap();
    let (c, s) = dc(1 << 26, 2, Fmt::S16, 48_000);
    let r = b.e.attach(3, To::Port(OUT), c, s).unwrap();
    b.e.volume(a, UNITY / 2);
    b.e.route(r, &[Link { from: 0, to: 1, gain: UNITY }]);
    (0..60).for_each(|_| b.tick(1000));
    let v = b.heard(Fmt::S32);
    let near = |x: i32, want: i32| (x - want).abs() < 300;
    let (l, r) = (v[2 * 2000], v[2 * 2000 + 1]);
    assert!(near(l, (1 << 23) + (1 << 25)) && near(r, (1 << 23) + (1 << 25) + (1 << 26)), "{l} {r}");
}

/// Ogni canale va al suo posto o in quelli vicini, e niente va fuori scala.
#[test]
fn ogni_canale_al_suo_posto() {
    let to = |a, b, c| links(a, b).iter().filter(|l| l.from == c).map(|l| l.to).collect::<Vec<_>>();
    for a in 1..=8 {
        for b in 1..=8 {
            let (l, bass) = (links(a, b), |c| a >= 6 && c == 3);
            let sum = |t: u8| l.iter().filter(|l| l.to == t).map(|l| l.gain).sum::<i32>();
            assert!((0..b).all(|t| sum(t) <= UNITY) && (0..b).any(|t| sum(t) >= UNITY - 9), "{a} {b}");
            assert!((0..a).all(|c| bass(c) || l.iter().any(|l| l.from == c)), "{a} {b}: un canale si perde");
            assert!(b == 1 || sum(0) == sum(1), "{a} {b}: più forte da una parte");
        }
    }
    // Quadrifonia, 5.1, 6.1 e 7.1: dietro resta dietro, il centro sta al centro.
    assert_eq!([to(4, 6, 2), to(4, 6, 3), to(4, 2, 2), to(4, 2, 3)], [[4], [5], [0], [1]]);
    assert_eq!([to(6, 4, 4), to(6, 8, 4), to(6, 8, 5), to(8, 6, 4), to(8, 6, 6), to(8, 4, 7)], [[2], [6], [7], [4], [4], [3]]);
    assert_eq!([to(6, 2, 2), to(7, 6, 4), to(7, 8, 4), to(1, 6, 0)], [[0, 1], [4, 5], [4, 5], [0, 1]]);
    assert!(links(1, 6).iter().all(|l| l.gain == UNITY) && links(32, 32).len() == 32);
}

/// Un tono di 1 kHz dall'ingresso, a tutto volume o quasi.
fn tono(k: u64, f: &mut [u8]) {
    let v = ((k as f64 * 2.0 * std::f64::consts::PI / 48.0).sin() * 1e9) as i32;
    f.chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&v.to_le_bytes()));
}

/// Il salto più grande fra due campioni vicini. Un tono pulito cambia poco: qui 131 milioni.
fn salto(v: &[i32]) -> i64 {
    v.windows(3).map(|w| (w[2] as i64 - w[0] as i64).abs()).max().unwrap()
}

const HIFI: Config = Config::new(48_000, 2, Fmt::S32);

/// Due schede con orologi diversi (300 milionesimi, 1 secondo ogni ora): l'ascolto diretto non fa un vuoto
/// né uno scatto per due minuti (36 ms di scarto).
#[test]
fn due_orologi_diversi() {
    for ppm in [300, -300] {
        let mut b = Bench::new(0, 48, |_, _| ());
        // La seconda scheda è l'ingresso.
        b.card(ppm, 48, tono);
        let id = b.e.monitor(1, To::Port(Dev { card: 1, port: 1 }), To::Port(OUT), HIFI, Box::new(Thru)).unwrap();
        (0..60_000).for_each(|_| b.tick(1000));
        b.heard(Fmt::S32);
        for _ in 0..120 {
            (0..1000).for_each(|_| b.tick(1000));
            let v = b.heard(Fmt::S32);
            assert!(salto(&v) < 140_000_000, "salto {}", salto(&v));
            assert!(v.chunks(96).all(|w| w.iter().any(|x| *x > 900_000_000)));
        }
        let hz = b.e.health(Dev { card: 1, port: 1 }).unwrap().real_hz.unwrap() as i64;
        assert!((hz - 48_000 - ppm * 48 / 1000).abs() <= 1, "{hz}");
        println!("{ppm} ppm: scheda misurata a {hz} Hz, ritardo {} us", b.e.status(id).unwrap().delay_us);
    }
}

/// Chi si ascolta mentre canta: dal campione che entra allo stesso che esce, sulla stessa scheda, con giri di un
/// millesimo e di un quarto. Il ritardo dichiarato è quello vero.
#[test]
fn chi_si_ascolta() {
    for (burst, us, most) in [(1, 1000, 2.6), (16, 1000, 2.9), (1, 250, 1.0), (16, 250, 1.4)] {
        // Ogni campione dice il suo numero.
        let mut b = Bench::new(0, burst, |k, f| f.chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&((k as i32) << 4).to_le_bytes())));
        let id = b.e.monitor(1, To::In, To::Out, HIFI, Box::new(Thru)).unwrap();
        (0..60_000_000 / us).for_each(|_| b.tick(us));
        let v = b.heard(Fmt::S32);
        let ms = (v.len() as i64 / 2 - (v[v.len() - 1] >> 4) as i64) as f64 / 48.0;
        let said = b.e.status(id).unwrap().delay_us as f64 / 1000.0;
        println!("scatti {burst}, giro {us} us: {ms:.2} ms, dichiarati {said:.2}");
        assert!(ms < most && (ms - said).abs() < us as f64 / 1000.0, "{ms} {said}");
        // Anche dall'inizio: niente si ripete e niente manca se non pochi campioni per volta.
        b.e.detach(id);
        (0..10).for_each(|_| b.tick(us));
        b.e.rest();
        assert!(b.e.status(id).is_none());
        (0..4_000_000 / us).for_each(|_| b.tick(us));
        b.e.rest();
        assert!(!b.e.busy(), "l'ingresso si chiude con lei");
    }
}

/// Giri che arrivano quando capita e una pausa ogni tanto: chi si ascolta sente al massimo una sbavatura, mai uno scatto.
#[test]
fn giri_storti() {
    let mut b = Bench::new(0, 16, tono);
    b.e.monitor(1, To::In, To::Out, HIFI, Box::new(Thru)).unwrap();
    let mut x = 7u32;
    let mut go = |b: &mut Bench, n: usize| {
        for _ in 0..n {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            b.tick(150 + (x >> 16) as u64 % 200);
        }
    };
    go(&mut b, 80_000);
    b.heard(Fmt::S32);
    for _ in 0..50 {
        b.tick(450);
        go(&mut b, 4000);
        let v = b.heard(Fmt::S32);
        assert!(salto(&v) < 300_000_000, "salto {}", salto(&v));
    }
    assert_eq!(b.e.health(OUT).unwrap().xruns, 0);
}

/// Registrazione a un'altra frequenza e con altri canali rispetto alla scheda.
#[test]
fn registra() {
    let mut b = Bench::new(0, 1, |_, f| f.chunks_exact_mut(f.len()).for_each(|f| f[1] = 0x40));
    let hold = Pipe::new(1 << 16);
    b.e.attach(1, To::Port(IN), Config::new(48_000, 1, Fmt::S16), Source::Pipe(hold)).unwrap();
    let p = Pipe::new(1 << 16);
    b.e.attach(2, To::Port(IN), Config::new(16_000, 2, Fmt::F32), Source::Pipe(p.clone())).unwrap();
    (0..100).for_each(|_| b.tick(1000));
    let mut raw = vec![0; p.len()];
    p.read(&mut raw);
    let mut v = vec![0; raw.len() / 4];
    Fmt::F32.read(&raw, &mut v);
    assert!((v.len() as i32 / 2 - 1600).abs() < 40, "{}", v.len());
    assert!(v[400..].iter().all(|x| (x - (1 << 30)).abs() < 1 << 16), "{:?}", &v[400..404]);
}

/// Quote dal monolite, porte che si chiudono da sole, suoni che finiscono.
#[test]
fn quote_e_riposo() {
    let mut b = Bench::new(0, 1, |_, _| ());
    b.e.grant(7, Quota { streams: 1, bytes: 4096 });
    let c = Config::new(48_000, 2, Fmt::S16);
    let id = b.e.attach(7, To::Port(OUT), c, Source::Pipe(Pipe::new(4096))).unwrap();
    assert_eq!(b.e.attach(7, To::Port(OUT), c, Source::Pipe(Pipe::new(4096))), Err(Error::NoSpace));
    b.e.detach(id);
    assert_eq!(b.e.attach(7, To::Port(OUT), c, Source::Pipe(Pipe::new(8192))), Err(Error::NoSpace));
    (0..10).for_each(|_| b.tick(1000));
    b.e.rest();
    assert!(b.e.status(id).is_none() && b.e.busy());
    (0..3100).for_each(|_| b.tick(1000));
    b.e.rest();
    assert!(!b.e.busy());
}

/// Una porta che riposa da un pezzo non si chiude in faccia a chi l'ha appena ripresa, prima ancora di un giro.
#[test]
fn ripresa_all_ultimo_momento() {
    for d in [OUT, IN] {
        let mut b = Bench::new(0, 1, |_, _| ());
        let c = Config::new(48_000, 2, Fmt::S16);
        let id = b.e.attach(1, To::Port(d), c, Source::Pipe(Pipe::new(4096))).unwrap();
        b.e.detach(id);
        (0..3100).for_each(|_| b.tick(1000));
        let id = b.e.attach(1, To::Port(d), c, Source::Pipe(Pipe::new(4096))).unwrap();
        b.e.rest();
        assert!(b.e.status(id).is_some(), "porta {}", d.port);
        // Lo stesso per chi era in pausa.
        b.e.hold(id, true);
        (0..3100).for_each(|_| b.tick(1000));
        b.e.hold(id, false);
        b.e.rest();
        assert!(b.e.status(id).is_some(), "porta {} dopo la pausa", d.port);
    }
}

/// La scheda di riferimento passa la prova dei driver, anche storta e a scatti.
#[test]
fn conformita() {
    let now = Arc::new(AtomicU64::new(0));
    let t = now.clone();
    let clock = move || t.fetch_add(7, Relaxed);
    let f = haudio::conform::run(&mut Soft::new(now.clone(), 200, 32), 0, 50, &clock).unwrap();
    assert_eq!((f.tried, f.jump), (16, 32));
    let bad = haudio::conform::run(&mut Soft::new(now, 20_000, 32), 0, 50, &clock);
    assert_eq!(bad, Err(("frequenza", None)));
}

/// Una scheda che ogni tanto resta ferma 140 ms, ne recupera 100 e perde gli altri, come quella USB di QEMU
/// dopo la sospensione. Il secondo campo è l'ora vera, il terzo quella che la scheda vede.
/// Il quarto dice ogni quanti microsecondi si ferma.
struct Pause(Soft, Arc<AtomicU64>, Arc<AtomicU64>, u64);

impl Card for Pause {
    fn name(&self) -> &str {
        "pause"
    }
    fn ports(&self) -> &[Port] {
        self.0.ports()
    }
    fn open(&mut self, port: usize, cfg: Config) -> Result<(), Error> {
        self.0.open(port, cfg)
    }
    fn close(&mut self, port: usize) {
        self.0.close(port)
    }
    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.0.ring(port)
    }
    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        let t = self.1.load(Relaxed);
        let every = self.3;
        self.2.store(t / every * (every - 40_000) + (t % every).min(every - 140_000), Relaxed);
        self.0.pos(port)
    }
    fn commit(&mut self, port: usize, at: u64) {
        self.0.commit(port, at)
    }
}

/// Il tempo perso in una pausa non fa sembrare sbagliata una frequenza giusta, e una sbagliata (44,1 kHz al
/// posto di 48 e viceversa) resta sbagliata.
#[test]
fn conformita_con_pause() {
    for from in 0..40u64 {
        for (ppm, ok, every) in [(0, true), (300, true), (-300, true), (-81_250, false), (88_435, false), (-20_000, false)].iter().flat_map(|&(p, o)| [(p, o, 700_000), (p, o, 400_000)]) {
            let (now, seen) = (Arc::new(AtomicU64::new(from * 1_234_567)), Arc::new(AtomicU64::new(0)));
            let t = now.clone();
            let mut c = Pause(Soft::new(seen.clone(), ppm, 192), now, seen, every);
            c.pos(0).ok(); // l'ora della scheda parte da quella vera
            let r = haudio::conform::run(&mut c, 0, 300, &move || t.fetch_add(97, Relaxed));
            assert_eq!(r.map_err(|e| e.0).err(), (!ok).then_some("frequenza"), "{from} {ppm} {every} {r:?}");
        }
    }
}

/// Una scheda che cambia da accesa: `on` arriva alla sua uscita con l'ultima funzione, che dice se è cambiata.
struct Plug(Wired, Arc<AtomicBool>, [Port; 2], fn(&mut Port, bool) -> bool);

/// La spina delle cuffie.
fn spina(p: &mut Port, on: bool) -> bool {
    core::mem::replace(&mut p.plugged, on) != on
}

impl Card for Plug {
    fn name(&self) -> &str {
        "cuffie"
    }
    fn ports(&self) -> &[Port] {
        &self.2
    }
    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        self.0.open(port, c)
    }
    fn close(&mut self, port: usize) {
        self.0.close(port)
    }
    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.0.ring(port)
    }
    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        self.0.pos(port)
    }
    fn poll(&mut self) -> bool {
        self.3(&mut self.2[0], self.1.load(Relaxed))
    }
}

#[test]
fn segue_le_cuffie_e_il_risveglio() {
    let mut b = Bench::new(0, 1, |_, _| ());
    let (on, heard) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(0)));
    let h = heard.clone();
    let ear = Box::new(move |f: &[u8]| *h.lock().unwrap() += f.iter().any(|&x| x != 0) as u32);
    let soft = Soft::new(b.now.clone(), 0, 1);
    let mut ports = [soft.ports()[0], soft.ports()[1]];
    (ports[0].kind, ports[0].plugged) = (haudio::hal::Kind::Headphones, false);
    b.e.add_card(Box::new(Plug(Wired { soft, ear, mouth: Box::new(|_, _| ()) }, on.clone(), ports, spina)));
    let c = Config::new(48_000, 2, Fmt::S16);
    let p = Pipe::new(1 << 20);
    p.write(&bytes(Fmt::S16, &vec![1 << 29; 2 * 48_000]));
    let id = b.e.attach(1, To::Out, c, Source::Pipe(p)).unwrap();
    let run = |b: &mut Bench, ms| (0..ms).for_each(|_| b.tick(1000));
    let loud = |b: &Bench| b.heard(Fmt::S16).iter().filter(|x| **x != 0).count();
    run(&mut b, 200);
    assert!(loud(&b) > 9_000 && *heard.lock().unwrap() == 0);
    // Cuffie messe: il suono si sposta lì.
    on.store(true, Relaxed);
    assert!(b.e.rest());
    loud(&b);
    run(&mut b, 200);
    assert!(loud(&b) < 3_000 && *heard.lock().unwrap() > 9_000);
    // Sospensione: al risveglio riprende dov'era.
    b.e.sleep();
    b.now.fetch_add(5_000_000, Relaxed);
    b.e.wake();
    *heard.lock().unwrap() = 0;
    run(&mut b, 200);
    assert!(*heard.lock().unwrap() > 9_000);
    // Svuotato, tace.
    b.e.flush(id);
    run(&mut b, 100);
    *heard.lock().unwrap() = 0;
    run(&mut b, 100);
    assert_eq!(*heard.lock().unwrap(), 0);
}

/// La persona sceglie un'altra uscita: il suono ci va subito, resta dov'era quando la si stacca, e ci torna da sé.
#[test]
fn la_porta_scelta() {
    let mut b = Bench::new(0, 1, |_, _| ());
    let (on, heard) = (Arc::new(AtomicBool::new(true)), Arc::new(Mutex::new(0)));
    let h = heard.clone();
    let soft = Soft::new(b.now.clone(), 0, 1);
    let mut ports = [soft.ports()[0], soft.ports()[1]];
    // Da sola non la userebbe nessuno: viene dopo.
    ports[0].kind = haudio::hal::Kind::Digital;
    let ear = Box::new(move |f: &[u8]| *h.lock().unwrap() += f.iter().any(|&x| x != 0) as u32);
    b.e.add_card(Box::new(Plug(Wired { soft, ear, mouth: Box::new(|_, _| ()) }, on.clone(), ports, spina)));
    let p = Pipe::new(1 << 20);
    p.write(&bytes(Fmt::S16, &vec![1 << 29; 2 * 48_000]));
    b.e.attach(1, To::Out, Config::new(48_000, 2, Fmt::S16), Source::Pipe(p)).unwrap();
    let there = |b: &mut Bench| {
        *heard.lock().unwrap() = 0;
        (0..200).for_each(|_| b.tick(1000));
        let n = *heard.lock().unwrap();
        n > 5_000
    };
    assert_eq!((b.e.default_port(false), there(&mut b)), (Some(OUT), false));
    b.e.choose(false, Some(("cuffie", 0)));
    assert_eq!((b.e.default_port(false), b.e.default_port(true), there(&mut b)), (Some(Dev { card: 1, port: 0 }), Some(IN), true));
    on.store(false, Relaxed);
    assert!(b.e.rest() && !there(&mut b));
    on.store(true, Relaxed);
    assert!(b.e.rest() && there(&mut b));
    b.e.choose(false, Some(("mai vista", 0)));
    assert!(!there(&mut b));
    b.e.choose(false, None);
    assert_eq!(b.e.default_port(false), Some(OUT));
}

/// Un 5.1 dove di canali non ce ne sono abbastanza si riduce; collegate le altre casse, ognuna ha il suo; tolte, si
/// riduce di nuovo. E un'interfaccia con quattro uscite numerate non è un impianto: suonano le prime due.
#[test]
fn casse_collegate_e_uscite_numerate() {
    let b = Bench::new(0, 1, |_, _| ());
    let (soft, frame) = (Soft::new(b.now.clone(), 0, 1), Arc::new(Mutex::new(vec![])));
    let (mut e, f) = (Engine::new(), frame.clone());
    let mut ports = [soft.ports()[0], soft.ports()[1]];
    ports[0].ch = 0b10;
    let on = Arc::new(AtomicBool::new(false));
    let ear = Box::new(move |x: &[u8]| *f.lock().unwrap() = x.to_vec());
    let casse = |p: &mut Port, on| {
        let ch = [0b10, 0b10_0010][on as usize];
        core::mem::replace(&mut p.ch, ch) != ch
    };
    e.add_card(Box::new(Plug(Wired { soft, ear, mouth: Box::new(|_, _| ()) }, on.clone(), ports, casse)));
    let play = |e: &mut Engine| {
        let p = Pipe::new(1 << 20);
        let one: Vec<i32> = [0, 0, 0, 0, 1 << 29, 0].repeat(20_000);
        p.write(&bytes(Fmt::S16, &one));
        e.attach(1, To::Out, Config::new(48_000, 6, Fmt::S16), Source::Pipe(p)).unwrap()
    };
    // Dietro a sinistra, da solo: le uscite che suonano.
    let heard = |e: &mut Engine| {
        for _ in 0..100 {
            b.now.fetch_add(1000, Relaxed);
            e.tick(1000);
        }
        let x = frame.lock().unwrap();
        x.chunks_exact(2).map(|s| s != [0, 0]).collect::<Vec<_>>()
    };
    let id = play(&mut e);
    assert_eq!(heard(&mut e), [true, false]);
    for (v, want) in [(true, &[false, false, false, false, true, false][..]), (false, &[true, false])] {
        on.store(v, Relaxed);
        assert!(e.rest());
        assert_eq!(heard(&mut e), want);
    }
    e.detach(id);
    let (soft, f) = (Soft::new(b.now.clone(), 0, 1), frame.clone());
    (ports[0].ch, ports[0].loose, ports[0].kind) = (0b1000, true, haudio::hal::Kind::Usb);
    let ear = Box::new(move |x: &[u8]| if x.len() == 8 { *f.lock().unwrap() = x.to_vec() });
    e.add_card(Box::new(Plug(Wired { soft, ear, mouth: Box::new(|_, _| ()) }, on, ports, |_, _| false)));
    play(&mut e);
    assert_eq!(heard(&mut e), [true, false, false, false]);
}

/// Dal microfono agli altoparlanti dello stesso computer non si ascolta: fischierebbe. Con le cuffie sì, da sé.
#[test]
fn senza_cuffie_non_fischia() {
    use haudio::hal::Kind::*;
    let mut b = Bench::new(0, 1, |_, _| ());
    let on = Arc::new(AtomicBool::new(false));
    let kinds = |k: [_; 2]| {
        let s = Soft::new(Arc::default(), 0, 1);
        let mut p = [s.ports()[0], s.ports()[1]];
        (p[0].kind, p[1].kind) = (k[0], k[1]);
        p
    };
    let heard = b.heard.clone();
    let wire = |b: &Bench, loud: bool| {
        let h = heard.clone();
        Wired { soft: Soft::new(b.now.clone(), 0, 1), ear: Box::new(move |f| if loud { h.lock().unwrap().extend_from_slice(f) }), mouth: Box::new(tono) }
    };
    let (laptop, phones) = (wire(&b, true), wire(&b, true));
    b.e = Engine::new();
    b.e.add_card(Box::new(Plug(laptop, Arc::new(AtomicBool::new(true)), kinds([Speaker, Mic]), spina)));
    let mut p = kinds([Headphones, Mic]);
    (p[0].plugged, p[1].plugged) = (false, false);
    b.e.add_card(Box::new(Plug(phones, on.clone(), p, spina)));
    let id = b.e.monitor(1, To::In, To::Out, HIFI, Box::new(Thru)).unwrap();
    (0..500).for_each(|_| b.tick(1000));
    assert!(b.e.howls(id) && b.heard(Fmt::S32).iter().all(|x| *x == 0));
    on.store(true, Relaxed);
    b.e.rest();
    (0..500).for_each(|_| b.tick(1000));
    assert!(!b.e.howls(id) && b.heard(Fmt::S32).iter().any(|x| *x > 900_000_000));
}

/// In pausa il suono resta dov'è, la porta riposa, e poi riprende dal campione dopo. Il volume del
/// computer vale anche per una porta aperta dopo.
#[test]
fn pausa_e_volume_del_computer() {
    let mut b = Bench::new(0, 1, |_, _| ());
    let p = Pipe::new(1 << 20);
    p.write(&bytes(Fmt::S32, &vec![1 << 30; 96_000 * 2]));
    let id = b.e.attach(1, To::Out, Config::new(48_000, 2, Fmt::S32), Source::Pipe(p.clone())).unwrap();
    (0..100).for_each(|_| b.tick(1000));
    b.e.hold(id, true);
    b.tick(1000);
    let at = b.e.status(id).unwrap().frames;
    for _ in 0..4000 {
        b.tick(1000);
        b.e.rest();
    }
    assert!(b.e.health(OUT).is_none(), "la porta doveva chiudersi");
    b.e.loud(UNITY / 2);
    b.heard(Fmt::S32);
    b.e.hold(id, false);
    (0..100).for_each(|_| b.tick(1000));
    let now = b.e.status(id).unwrap().frames;
    assert!((at..at + 7000).contains(&now) && now > at + 4000, "{at} {now}");
    let h = b.heard(Fmt::S32);
    assert_eq!(h[h.len() - 2000], 1 << 29);
    // In pausa e svuotato: aspetta che la scorta sia piena, e non ne perde un campione.
    b.e.hold(id, true);
    b.e.flush(id);
    let at = b.e.status(id).unwrap().frames;
    p.write(&bytes(Fmt::S32, &[1 << 29; 960 * 2]));
    (0..30).for_each(|_| b.tick(1000));
    assert_eq!((b.e.status(id).unwrap().frames, p.is_empty()), (at, false));
    b.e.hold(id, false);
    // Staccato mentre è in pausa: se ne va senza rumore.
    b.e.hold(id, true);
    (0..50).for_each(|_| b.tick(1000));
    b.e.detach(id);
    b.e.rest();
    assert!(b.e.status(id).is_none());
}
