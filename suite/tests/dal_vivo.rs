//! Una traccia suonata o cantata adesso (`Engine::direct`): pochi fotogrammi per volta, senza ritardo e senza chiedere memoria.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;
use suite::diapason::{Bank, Direct, Engine, Kind, Slot, Song, Voice, PATCHES};

std::thread_local!(static ASKED: Cell<usize> = const { Cell::new(0) });
struct Count;
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ASKED.set(ASKED.get() + 1);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        ASKED.set(ASKED.get() + 1);
        System.dealloc(p, l)
    }
}
#[global_allocator]
static COUNT: Count = Count;

const HZ: u32 = 48_000;
/// I fotogrammi di un giro, con quattro giri per millesimo.
const TURN: usize = 12;

/// `n` giri in cui ogni campione che entra vale `x`. Ritorna il canale sinistro.
fn turns(d: &mut Direct, n: usize, x: i32) -> Vec<i32> {
    let mut out = Vec::with_capacity(n * TURN);
    let before = ASKED.get();
    for _ in 0..n {
        let mut q = [x; 2 * TURN];
        d.fill(&mut q);
        out.extend(q.chunks(2).map(|f| f[0]));
    }
    assert_eq!(ASKED.get(), before, "chi suona non chiede memoria");
    out
}

fn top(v: &[i32]) -> u32 {
    v.iter().map(|x| x.unsigned_abs()).max().unwrap()
}

/// Un brano con due tracce: un organo, e la seconda col suono `patch`, senza mandate.
fn brano(patch: &str) -> Song {
    let i = PATCHES.iter().position(|p| p.name == patch).unwrap();
    let mut s = Song::default();
    s.add_track(Kind::Inst, Some(5));
    let t = s.add_track(Kind::Inst, Some(i as u16));
    s.tracks[t].fx = Default::default();
    s
}

/// Una voce che esce com'entra.
fn voce() -> Song {
    let mut s = brano("Voce pulita");
    s.tracks[1].knobs = [50, 0, 0, 0];
    s.master.vol = 80;
    s
}

#[test]
fn ogni_strumento_risponde_nello_stesso_giro() {
    let mut bank = Bank::new();
    for p in PATCHES.iter().filter(|p| p.voice != Voice::Audio) {
        let s = brano(p.name);
        let (_far, mut d) = Engine::direct(&s, 1, HZ, &mut bank);
        assert_eq!(top(&turns(&mut d, 40, 1 << 29)), 0, "{}: con uno strumento il microfono non si sente", p.name);
        d.midi([0x90, 48, 110]);
        let t = Instant::now();
        let v = turns(&mut d, 2000, 0);
        let load = t.elapsed().as_secs_f64() / 0.5 * 100.0;
        let first = v.iter().position(|x| x.unsigned_abs() > 1 << 14).unwrap_or(v.len());
        println!("{:24} primo suono dopo {:5.2} ms, {load:.1}% di un processore", p.name, first as f64 / 48.0);
        // Il flauto ci mette 15 ms perché il fiato fa così.
        assert!(first < 960 && top(&v) > 1 << 25, "{}: {first}", p.name);
        d.midi([0x80, 48, 0]);
        turns(&mut d, 400, 0);
    }
}

#[test]
fn chi_canta_si_sente_subito() {
    let (mut s, mut bank) = (voce(), Bank::new());
    let (mut far, mut d) = Engine::direct(&s, 1, HZ, &mut bank);
    turns(&mut d, 20, 0);
    let v = turns(&mut d, 20, 1 << 28);
    assert!((v[0] - (1 << 28)).abs() < 1 << 12, "nello stesso campione: {} {}", v[0], 1 << 28);
    // Chi di solito guarda avanti ne fa a meno. Chi non può si salta, e si dice.
    s.tracks[1].fxs = ["comp", "sibilanti", "limiter", "intonazione"].iter().filter_map(|id| Slot::new(id)).collect();
    assert!(far.update(&s, Some(1), &mut bank));
    turns(&mut d, 400, 0);
    assert_eq!(far.slow(), ["Limitatore", "Intonazione"]);
    assert!(turns(&mut d, 1, 1 << 28)[0] > 1 << 26, "ancora nello stesso campione");
    // Il volume girato mentre si canta, poi un altro tempo: la voce resta.
    s.tracks[1].vol = 0;
    far.update(&s, Some(1), &mut bank);
    assert_eq!(turns(&mut d, 400, 1 << 28).pop(), Some(0));
    (s.tracks[1].vol, s.bpm) = (80, 97);
    far.update(&s, Some(1), &mut bank);
    assert!(turns(&mut d, 400, 1 << 28).pop() > Some(1 << 26));
    // Adesso tocca all'altra traccia, l'organo: il pedale tiene la nota.
    far.update(&s, Some(0), &mut bank);
    turns(&mut d, 400, 0);
    for m in [[0xB0, 64, 127], [0x90, 60, 100], [0x80, 60, 0]] {
        d.midi(m);
        turns(&mut d, 100, 0);
    }
    let held = top(&turns(&mut d, 1000, 0));
    d.midi([0xB0, 123, 0]);
    turns(&mut d, 20_000, 0);
    let after = top(&turns(&mut d, 100, 0));
    assert!(held > 1 << 22 && after < held / 50, "{held} {after}");
    assert!(far.heard(u64::MAX).is_some_and(|m| m.tracks.len() == 1));
}

/// Quanto è lungo il giro non si sente: a 12 fotogrammi per volta o a 240 esce lo stesso suono.
#[test]
fn a_giri_corti_o_lunghi_lo_stesso_suono() {
    let (s, mut bank) = (brano("Chitarra crunch"), Bank::new());
    let mut play = |turn: usize| {
        let (_far, mut d) = Engine::direct(&s, 1, HZ, &mut bank);
        d.midi([0x90, 60, 100]);
        let mut q = vec![0; 2 * 9600];
        q.chunks_mut(2 * turn).for_each(|q| d.fill(q));
        q
    };
    let (a, b) = (play(12), play(240));
    let far = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    println!("differenza massima {far}, suono {}", top(&a));
    assert!(far < top(&a) / 1000, "{far}");
}

/// La traccia dal vivo manda in sala: la sala è un canale coi suoi effetti, e anche lei non chiede memoria.
#[test]
fn la_sala_dal_vivo() {
    let mut s = voce();
    s.tracks[1].fx.reverb = 80;
    let (_far, mut d) = Engine::direct(&s, 1, HZ, &mut Bank::new());
    turns(&mut d, 400, 1 << 28);
    assert!(top(&turns(&mut d, 400, 0)) > 1 << 12, "la coda della sala si sente");
}
