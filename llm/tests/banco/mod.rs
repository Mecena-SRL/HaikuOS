//! Un sistema finto per le prove: memoria del processo, core veri, e se si vuole una scheda.
#![allow(dead_code)]

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use haiku_fusion::share::{Launch, Pages, Prog, Share, Stats, Tile};
use haiku_gpu::hal::{Error as GpuError, Lines};
use haiku_gpu::soft::Soft;
use haiku_gpu::Program;
use haiku_llm::gguf::File;
use haiku_llm::mat::Form;
use haiku_llm::model::{Load, Model, FORMS};
use haiku_llm::{gpu, Host, Job, PAGE};

/// Una scheda con memoria propria, finta: i conti li fa l'interprete.
pub struct Card {
    lines: &'static Lines,
    gpu: Soft<'static, 64, 8>,
    progs: [Prog; 2],
    share: Share,
}

pub struct Banco {
    t0: Instant,
    pub cores: usize,
    pub avx2: bool,
    /// Memoria data: forma e numero della prima pagina.
    blocks: BTreeMap<usize, (Layout, u32)>,
    given: u32,
    pub left: usize,
    card: Option<Card>,
    pub jobs: usize,
}

/// Tutto è sempre in RAM: dell'indirizzo di ogni memoria data si sa la prima pagina.
struct Zone<'a>(&'a BTreeMap<usize, (Layout, u32)>);
impl Pages for Zone<'_> {
    fn pin(&mut self, at: u32, _: u32) -> Result<usize, GpuError> {
        let b = self.0.iter().find(|(_, b)| (b.1..b.1 + (b.0.size() / PAGE) as u32).contains(&at)).unwrap();
        Ok(b.0 + (at - b.1 .1) as usize * PAGE)
    }
    fn unpin(&mut self, _: u32, _: u32, _: bool) {}
    fn used(&mut self, _: u32, _: u32) {}
    fn learned(&self, _: u32) -> Option<u8> {
        None
    }
}

impl Banco {
    pub fn new() -> Banco {
        #[cfg(target_arch = "x86_64")]
        let avx2 = std::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let avx2 = false;
        Banco { t0: Instant::now(), cores: 4, avx2, blocks: BTreeMap::new(), given: 1, left: usize::MAX, card: None, jobs: 0 }
    }
    /// Con una scheda che tiene `room` byte di copie.
    pub fn card(room: u64) -> Banco {
        let lines: &'static Lines = Box::leak(Box::new(Lines::new()));
        let ops = vec![haiku_gpu::Op::Loop; 2 * gpu::OPS].leak();
        let mut g = Soft::<64, 8>::new("scheda", vec![0u32; 4 << 20].leak(), ops, lines, || 0).apart();
        let progs = FORMS.map(|f| {
            let mut p = Program::<{ gpu::OPS }>::new();
            gpu::program(f, &mut p);
            Prog::new(&mut g, p.code().unwrap()).unwrap()
        });
        let mut share = Share::default();
        share.set_room(room);
        let mut b = Banco::new();
        b.card = Some(Card { lines, gpu: g, progs, share });
        b
    }
    pub fn has_card(&self) -> bool {
        self.card.is_some()
    }
    pub fn stats(&self) -> Stats {
        self.card.as_ref().map(|c| c.share.stats()).unwrap_or_default()
    }
}

/// Core che aspettano svegli, come quelli del kernel: aprire un thread per ogni matrice costerebbe più dei conti.
fn squadra(cores: usize, n: usize, f: &(dyn Fn(usize) + Sync)) {
    use std::sync::atomic::{AtomicU64, Ordering::*};
    #[derive(Clone, Copy)]
    struct Work(*const (dyn Fn(usize) + Sync), usize);
    struct Pool {
        turn: AtomicU64,
        work: std::cell::UnsafeCell<Work>,
        next: AtomicUsize,
        left: AtomicUsize,
        cores: AtomicUsize,
    }
    unsafe impl Sync for Pool {}
    unsafe impl Send for Pool {}
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static POOL: std::sync::OnceLock<Pool> = std::sync::OnceLock::new();
    const HELP: usize = 3;
    fn go(p: &Pool, w: Work) {
        loop {
            let i = p.next.fetch_add(1, Relaxed);
            if i >= w.1 {
                break;
            }
            unsafe { (*w.0)(i) }
        }
    }
    if cores <= 1 {
        return (0..n).for_each(f);
    }
    // Una prova alla volta usa la squadra.
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let p = POOL.get_or_init(|| {
        fn none(_: usize) {}
        Pool { turn: AtomicU64::new(0), work: std::cell::UnsafeCell::new(Work(&none, 0)), next: AtomicUsize::new(0), left: AtomicUsize::new(0), cores: AtomicUsize::new(0) }
    });
    if p.cores.swap(HELP, Relaxed) == 0 {
        for _ in 0..HELP {
            std::thread::spawn(move || {
                let (p, mut seen, mut idle) = (POOL.wait(), 0, 0u32);
                loop {
                    let t = p.turn.load(Acquire);
                    if t == seen {
                        idle += 1;
                        if idle > 20_000 { std::thread::yield_now() } else { std::hint::spin_loop() }
                        continue;
                    }
                    (seen, idle) = (t, 0);
                    go(p, unsafe { *p.work.get() });
                    p.left.fetch_sub(1, Release);
                }
            });
        }
    }
    let f: *const (dyn Fn(usize) + Sync + '_) = f;
    // SAFETY: si torna solo quando nessuno usa più `f`.
    let w = Work(unsafe { std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const (dyn Fn(usize) + Sync)>(f) }, n);
    unsafe { *p.work.get() = w };
    p.next.store(0, Relaxed);
    p.left.store(HELP, Relaxed);
    p.turn.fetch_add(1, Release);
    go(p, w);
    while p.left.load(Acquire) > 0 {
        std::hint::spin_loop();
    }
}

impl Host for Banco {
    fn alloc(&mut self, _: &str, bytes: usize) -> Option<*mut u8> {
        if bytes > self.left {
            return None;
        }
        self.left -= bytes;
        let l = Layout::from_size_align(bytes, PAGE).ok()?;
        let p = unsafe { alloc_zeroed(l) };
        self.blocks.insert(p as usize, (l, self.given));
        self.given += (bytes / PAGE) as u32 + 1;
        Some(p)
    }
    fn free(&mut self, p: *mut u8) {
        let (l, _) = self.blocks.remove(&(p as usize)).expect("memoria mai data");
        self.left = self.left.wrapping_add(l.size());
        unsafe { dealloc(p, l) }
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        squadra(self.cores.min(n), n, f);
    }
    fn avx2(&self) -> bool {
        self.avx2
    }
    fn now_us(&self) -> u64 {
        self.t0.elapsed().as_micros() as u64
    }
    fn gpu(&mut self, jobs: &[Job]) -> bool {
        let (Some(c), zone) = (&mut self.card, &mut Zone(&self.blocks)) else { return false };
        
        let tile = |(at, pages): (usize, usize)| {
            let (p, b) = self.blocks.range(..=at).next_back().unwrap();
            assert!(at + pages * PAGE <= p + b.0.size());
            Tile { at: b.1 + ((at - p) / PAGE) as u32, pages: pages as u32 }
        };
        c.share.changed(&mut c.gpu, zone, c.lines, tile(jobs[0].x)).unwrap();
        for j in jobs {
            let l = Launch {
                prog: &c.progs[(j.form == Form::Q8) as usize],
                params: &j.params,
                tiles: &[tile(j.mat), tile(j.x), tile(j.out)],
                first: 0,
                threads: j.threads,
            };
            c.share.run(&mut c.gpu, zone, c.lines, &l, c.lines.next(1)).unwrap();
            self.jobs += 1;
        }
        true
    }
}

impl Drop for Banco {
    fn drop(&mut self) {
        assert!(self.blocks.is_empty() || std::thread::panicking(), "memoria non resa");
    }
}

pub fn load(host: &mut Banco, f: &File, mut data: &[u8], ctx: usize) -> Result<Box<Model>, haiku_llm::Error> {
    let mut l = Load::new(f, &mut data, host, "prova", ctx)?;
    while !l.step(&mut data, host)? {}
    let (a, b) = l.progress();
    assert_eq!(a, b);
    l.finish()
}

/// Fa leggere `t` e dà i voti dopo l'ultima.
pub fn read(host: &mut Banco, m: &mut Model, t: &[u32]) -> Vec<f32> {
    m.feed(t).unwrap();
    loop {
        if let Some(v) = m.step(host) {
            return v;
        }
        assert!(m.pos().1 > 0);
    }
}
