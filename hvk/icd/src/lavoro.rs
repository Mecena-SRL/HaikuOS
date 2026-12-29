//! Il processore come scheda: i programmi compilati dal nostro compilatore, divisi su tutti i core. Le regole sono quelle di `hal::Gpu`.
//! Ogni filo dell'app ha la sua [`Processore`], e tutte sono la stessa scheda: chi compila non aspetta chi disegna.
use haiku_gpu::hal::{Class, Cmd, Error, Gpu, Heap, Info, Isa, Lines, Mem, Part, Pipe, Point, Slab, Span, Work};
use haiku_gpu::{Code, BUFS};
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

// ---- La squadra: un lavoro alla volta, a pezzi.

/// Chi aspetta qualcosa: un momento da sveglio, perché i lanci arrivano a raffica, poi dorme.
#[derive(Default)]
struct Attesa {
    dormono: AtomicU32,
    letto: Mutex<()>,
    sveglia: Condvar,
}
impl Attesa {
    fn aspetta(&self, che: impl Fn() -> bool) {
        let da = Instant::now();
        while da.elapsed() < Duration::from_micros(60) {
            for _ in 0..8 {
                if che() {
                    return;
                }
                std::hint::spin_loop();
            }
        }
        let mut g = self.letto.lock().unwrap();
        self.dormono.fetch_add(1, SeqCst);
        while !che() {
            g = self.sveglia.wait(g).unwrap();
        }
        self.dormono.fetch_sub(1, SeqCst);
    }
    /// Dopo che è successo: chi sta per dormire o lo vede, o è già contato.
    fn chiama(&self) {
        if self.dormono.load(SeqCst) > 0 {
            drop(self.letto.lock().unwrap());
            self.sveglia.notify_all();
        }
    }
}

type Pezzi<'a> = dyn Fn(u32) + Sync + 'a;
pub struct Squadra {
    /// Il lavoro in corso: lo scrive chi ha il turno, quando dentro non c'è nessuno.
    lavoro: UnsafeCell<Option<(*const Pezzi<'static>, u32)>>,
    /// Il numero del lavoro, dispari finché è aperto.
    numero: AtomicU32,
    prossimo: AtomicU32,
    dentro: AtomicU32,
    nuovo: Attesa,
    finito: Attesa,
    /// Chi dà un lavoro, uno per volta.
    turno: Mutex<()>,
    pub quanti: u32,
}
// SAFETY: `lavoro` si legge solo da dentro, a lavoro aperto.
unsafe impl Send for Squadra {}
unsafe impl Sync for Squadra {}
static SQUADRA: OnceLock<Squadra> = OnceLock::new();

pub fn squadra() -> &'static Squadra {
    let mut nuova = false;
    let s = SQUADRA.get_or_init(|| {
        nuova = true;
        Squadra {
            lavoro: UnsafeCell::new(None),
            numero: AtomicU32::new(0),
            prossimo: AtomicU32::new(0),
            dentro: AtomicU32::new(0),
            nuovo: Attesa::default(),
            finito: Attesa::default(),
            turno: Mutex::new(()),
            quanti: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
        }
    });
    if nuova {
        for _ in 1..s.quanti {
            _ = std::thread::Builder::new().name("hvk".into()).stack_size(256 << 10).spawn(|| SQUADRA.wait().aiuta());
        }
    }
    s
}
impl Squadra {
    fn aiuta(&self) {
        let mut visto = 0;
        loop {
            self.nuovo.aspetta(|| !matches!(self.numero.load(SeqCst), n if n == visto || n % 2 == 0));
            visto = self.numero.load(SeqCst);
            self.dentro.fetch_add(1, SeqCst);
            // Se è ancora aperto adesso, chi lo ha dato non torna finché `dentro` non è zero.
            if visto % 2 == 1 && self.numero.load(SeqCst) == visto {
                // SAFETY: come sopra: nessuno lo riscrive, e il riferimento vive.
                if let Some((f, n)) = unsafe { *self.lavoro.get() } {
                    self.fai(unsafe { &*f }, n);
                }
            }
            if self.dentro.fetch_sub(1, SeqCst) == 1 {
                self.finito.chiama();
            }
        }
    }
    fn fai(&self, f: &Pezzi<'_>, n: u32) {
        loop {
            let k = self.prossimo.fetch_add(1, Relaxed);
            if k >= n {
                break;
            }
            f(k);
        }
    }
    /// Esegue `f(k)` per ogni `k` prima di `n`, su tutti i core.
    pub fn dividi(&self, n: u32, f: &Pezzi<'_>) {
        if n <= 1 || self.quanti == 1 {
            return (0..n).for_each(f);
        }
        let _turno = self.turno.lock().unwrap();
        // SAFETY: dentro non c'è nessuno, e chi arriva tardi guarda prima il numero; il riferimento vive fino in fondo a questa funzione.
        unsafe { *self.lavoro.get() = Some((std::mem::transmute::<*const Pezzi<'_>, *const Pezzi<'static>>(f), n)) };
        self.prossimo.store(0, Relaxed);
        self.numero.fetch_add(1, SeqCst);
        self.nuovo.chiama();
        self.fai(f, n);
        self.numero.fetch_add(1, SeqCst);
        self.finito.aspetta(|| self.dentro.load(SeqCst) == 0);
    }
}

/// Un tratto di memoria, 64 KB per volta.
fn a_pezzi(parole: usize, f: impl Fn(std::ops::Range<usize>) + Sync) {
    const PEZZO: usize = 16 << 10;
    squadra().dividi(parole.div_ceil(PEZZO) as u32, &|k| f(k as usize * PEZZO..((k as usize + 1) * PEZZO).min(parole)));
}

// ---- I programmi.

type Corre = dyn Fn(&[u32], &[&[AtomicU32]], u32, u32) -> Result<(), haiku_gpu::Error> + Send + Sync;

struct Prog {
    corre: Box<Corre>,
    blocco: u32,
    bufs: usize,
}

extern "C" {
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn mprotect(at: *mut u8, len: usize, prot: i32) -> i32;
    fn munmap(at: *mut u8, len: usize) -> i32;
    fn madvise(at: *mut u8, len: usize, che: i32) -> i32;
}
/// Pagine nostre: si riempiono quando qualcuno le tocca.
pub struct Pagine(pub *mut u8, pub usize);
unsafe impl Send for Pagine {}
unsafe impl Sync for Pagine {}
impl Pagine {
    pub fn nuove(quante: usize) -> Option<Pagine> {
        // SAFETY: pagine nuove; MAP_PRIVATE, MAP_ANONYMOUS e MAP_NORESERVE.
        let p = unsafe { mmap(std::ptr::null_mut(), quante, 3, 0x4022, -1, 0) };
        (p as isize != -1).then_some(Pagine(p, quante))
    }
    /// Le pagine di un file che guarda anche qualcun altro.
    pub fn comuni(file: i32, quante: usize) -> Option<Pagine> {
        // SAFETY: pagine nuove; MAP_SHARED.
        let p = unsafe { mmap(std::ptr::null_mut(), quante, 3, 1, file, 0) };
        (p as isize != -1).then_some(Pagine(p, quante))
    }
    /// Le ridà al sistema: chi le tocca di nuovo le trova a zero.
    pub fn svuota(&self, da: usize, quante: usize) {
        // SAFETY: dentro le nostre pagine; MADV_DONTNEED.
        unsafe { madvise(self.0.add(da), quante, 4) };
    }
}
impl Drop for Pagine {
    fn drop(&mut self) {
        // SAFETY: le pagine di `nuove`.
        unsafe { munmap(self.0, self.1) };
    }
}

#[cfg(target_arch = "x86_64")]
fn compila(c: Code<'_>) -> Option<Box<Corre>> {
    use haiku_gpu::jit::{Level, Native};
    let n = Native::new(c, Level::here()).ok()?;
    let p = Pagine::nuove(n.code.len())?;
    // SAFETY: pagine nuove, scritte prima di renderle eseguibili.
    unsafe {
        p.0.copy_from_nonoverlapping(n.code.as_ptr(), n.code.len());
        if mprotect(p.0, p.1, 5) != 0 {
            return None;
        }
    }
    Some(Box::new(move |params, bufs, first, threads| {
        // Si tiene tutto `p`, non solo il puntatore: le pagine vivono quanto il programma.
        let p = &p;
        // SAFETY: il codice di `n`, per questo processore.
        unsafe { n.range(p.0, params, bufs, first, threads) }
    }))
}
#[cfg(not(target_arch = "x86_64"))]
fn compila(_: Code<'_>) -> Option<Box<Corre>> {
    None
}
/// Dove non c'è il compilatore, l'interprete.
fn interpreta(c: Code<'_>) -> Result<Box<Corre>, Error> {
    use haiku_gpu::opt;
    let c = opt::tune(c, opt::Target { native: |_| true, imm: |_| false, flat: false }).map_err(Error::Program)?;
    Ok(Box::new(move |params, bufs, first, threads| haiku_gpu::cpu::range(c.code(), params, bufs, first, threads)))
}

// ---- La scheda.

struct Zona {
    at: *mut u32,
    parole: usize,
    _sue: Option<Pagine>,
}
struct Dentro {
    info: Info,
    zone: RwLock<Box<Slab<Zona, 256>>>,
    programmi: RwLock<Box<Slab<Arc<Prog>, 16384>>>,
    linee: Lines,
    guasto: Mutex<Option<Error>>,
}
unsafe impl Send for Dentro {}
unsafe impl Sync for Dentro {}

#[derive(Clone)]
pub struct Processore(Arc<Dentro>);

const CODE: [Work; 1] = [Work::COPY.or(Work::COMPUTE)];

impl Processore {
    pub fn nuovo() -> Processore {
        let info = Info { name: "HaikuOS", class: Class::Cpu, isa: Isa::Cpu, units: squadra().quanti as u16, local: 0, shared: !0, queues: &CODE, waits: false, tick_ps: 1000, video: &[] };
        Processore(Arc::new(Dentro { info, zone: RwLock::new(Box::new(Slab::new())), programmi: RwLock::new(Box::new(Slab::new())), linee: Lines::new(), guasto: Mutex::new(None) }))
    }
    pub fn linee(&self) -> &Lines {
        &self.0.linee
    }
    fn parole(&self, s: Span) -> Result<&[AtomicU32], Error> {
        let z = self.0.zone.read().unwrap();
        let z = z.get(s.mem.0)?;
        // SAFETY: tratto controllato da `Cmd::check`; la zona vive fino a `free`, che chi disegna non chiama mentre un lancio gira.
        Ok(unsafe { std::slice::from_raw_parts(z.at.add(s.off as usize / 4) as *const AtomicU32, s.len as usize / 4) })
    }
    fn passo(&self, c: &Cmd<'_>) -> Result<(), Error> {
        match *c {
            Cmd::Copy { src, dst } => {
                let (s, d) = (self.parole(src)?, self.parole(dst)?);
                // SAFETY: due tratti lunghi uguali che non si toccano.
                a_pezzi(s.len(), |r| unsafe { (d[r.clone()].as_ptr() as *mut u32).copy_from_nonoverlapping(s[r.clone()].as_ptr() as *const u32, r.len()) });
            }
            Cmd::Fill { dst, value } => {
                let d = self.parole(dst)?;
                // SAFETY: ognuno riempie il suo pezzo, e intanto nessun altro lo guarda.
                a_pezzi(d.len(), |r| unsafe { std::slice::from_raw_parts_mut(d[r.clone()].as_ptr() as *mut u32, r.len()) }.fill(value));
            }
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => {
                let (s, d) = (self.parole(src)?, self.parole(dst)?);
                for y in 0..if line == 0 { 0 } else { rows as usize } {
                    let (s, d) = (&s[y * sp as usize / 4..][..line as usize / 4], &d[y * dp as usize / 4..][..line as usize / 4]);
                    // SAFETY: come sopra, riga per riga.
                    unsafe { (d.as_ptr() as *mut u32).copy_from_nonoverlapping(s.as_ptr() as *const u32, s.len()) };
                }
            }
            Cmd::Dispatch { .. } | Cmd::DispatchUpTo { .. } => self.lanci(&[*c])?,
            Cmd::Timestamp { dst } => {
                let (t, w) = (crate::coda::adesso(), self.parole(dst)?);
                w[0].store(t as u32, Relaxed);
                w[1].store((t >> 32) as u32, Relaxed);
            }
            Cmd::Barrier { .. } | Cmd::Present { .. } => {}
        }
        Ok(())
    }
    /// Lanci di fila, senza attese in mezzo: nessuno guarda ciò che fa un altro, e i loro pezzi si dividono tutti insieme.
    fn lanci(&self, cmds: &[Cmd<'_>]) -> Result<(), Error> {
        struct Lancio<'a> {
            p: Arc<Prog>,
            params: &'a [u32],
            bufs: [&'a [AtomicU32]; BUFS],
            primo: u32,
            blocchi: u32,
            /// Quanti blocchi ha un pezzo, e quanti pezzi ci sono fin qui.
            pezzo: u32,
            fine: u32,
        }
        let mut pronti: Vec<Lancio> = Vec::with_capacity(cmds.len());
        for c in cmds {
            let Cmd::Dispatch { pipe, params, bufs, first, threads } = c.plain() else { continue };
            let p = self.0.programmi.read().unwrap().get(pipe.0)?.clone();
            let mut b: [&[AtomicU32]; BUFS] = [&[]; BUFS];
            for (b, s) in b.iter_mut().zip(bufs) {
                *b = self.parole(*s)?;
            }
            let mut blocchi = threads.div_ceil(p.blocco);
            if let Cmd::DispatchUpTo { count, .. } = c {
                blocchi = blocchi.min(self.parole(*count)?[0].load(Relaxed));
            }
            // Pezzi abbastanza grandi da non perdersi nel dividerli, abbastanza piccoli da finire insieme.
            let pezzo = (blocchi.div_ceil(squadra().quanti * 8)).max(512u32.div_ceil(p.blocco)).max(1);
            let fine = pronti.last().map_or(0, |l| l.fine) + blocchi.div_ceil(pezzo);
            pronti.push(Lancio { p, params, bufs: b, primo: first, blocchi, pezzo, fine });
        }
        let guasto = AtomicUsize::new(0);
        squadra().dividi(pronti.last().map_or(0, |l| l.fine), &|k| {
            let l = &pronti[pronti.partition_point(|l| l.fine <= k)];
            let da = (k + l.blocchi.div_ceil(l.pezzo) - l.fine) * l.pezzo;
            if (l.p.corre)(l.params, &l.bufs, l.primo + da * l.p.blocco, (l.blocchi - da).min(l.pezzo) * l.p.blocco).is_err() {
                guasto.store(1, Relaxed);
            }
        });
        if guasto.load(Relaxed) == 0 { Ok(()) } else { Err(Error::Program(haiku_gpu::Error::OutOfBounds)) }
    }
}

impl Gpu for Processore {
    fn info(&self) -> &Info {
        &self.0.info
    }
    fn alloc(&mut self, bytes: u64, _: Heap) -> Result<Mem, Error> {
        let p = Pagine::nuove(bytes.next_multiple_of(4096) as usize).ok_or(Error::NoSpace)?;
        self.0.zone.write().unwrap().add(Zona { at: p.0 as *mut u32, parole: bytes as usize / 4, _sue: Some(p) }).map(Mem)
    }
    unsafe fn import(&mut self, parts: &[Part]) -> Result<Mem, Error> {
        let [p] = parts else { return Err(Error::Unsupported) };
        self.0.zone.write().unwrap().add(Zona { at: p.addr as *mut u32, parole: p.len / 4, _sue: None }).map(Mem)
    }
    fn free(&mut self, m: Mem) -> Result<(), Error> {
        self.0.zone.write().unwrap().take(m.0).map(|_| ())
    }
    fn map(&mut self, m: Mem) -> Option<&mut [u8]> {
        let z = self.0.zone.read().unwrap();
        let z = z.get(m.0).ok()?;
        // SAFETY: la zona vive fino a `free`.
        Some(unsafe { std::slice::from_raw_parts_mut(z.at as *mut u8, z.parole * 4) })
    }
    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error> {
        let corre = compila(code).map_or_else(|| interpreta(code), Ok)?;
        self.0.programmi.write().unwrap().add(Arc::new(Prog { corre, blocco: code.block(), bufs: code.bufs() })).map(Pipe)
    }
    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error> {
        self.0.programmi.write().unwrap().take(p.0).map(|_| ())
    }
    fn submit(&mut self, queue: usize, cmds: &[Cmd<'_>], wait: &[Point], signal: Point) -> Result<(), Error> {
        if queue != 0 {
            return Err(Error::Unsupported);
        }
        if !self.0.linee.all(wait) {
            return Err(Error::Busy);
        }
        for c in cmds {
            let lunga = |m: Mem| Ok(self.0.zone.read().unwrap().get(m.0)?.parole as u64 * 4);
            let prog = |p: Pipe| self.0.programmi.read().unwrap().get(p.0).map(|p| (p.blocco, p.bufs));
            c.check(lunga, prog)?;
        }
        let mut resto = cmds;
        while let Some(c) = resto.first() {
            let quanti = resto.iter().take_while(|c| matches!(c, Cmd::Dispatch { .. } | Cmd::DispatchUpTo { .. })).count();
            if let Err(e) = if quanti > 0 { self.lanci(&resto[..quanti]) } else { self.passo(c) } {
                *self.0.guasto.lock().unwrap() = Some(e);
            }
            resto = &resto[quanti.max(1)..];
        }
        self.0.linee.signal(signal);
        Ok(())
    }
    fn poll(&mut self) -> Result<(), Error> {
        self.0.guasto.lock().unwrap().take().map_or(Ok(()), Err)
    }
}
