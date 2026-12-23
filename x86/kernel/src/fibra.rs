//! Una fibra: un lavoro che aspetta girando a vuoto (l'avvio e il collegamento dei driver Wi-Fi PCI, che
//! leggono l'orologio finché la scheda risponde) su una pila sua. Quando ha usato il suo tempo cede il
//! posto, e chi l'ha avviata va avanti; al giro dopo riprende da dove era. Solo dal core 0.
use alloc::boxed::Box;
use alloc::rc::Rc;
use core::cell::Cell;
use core::future::Future;
use core::ptr::{addr_of_mut, null_mut};
use core::sync::atomic::Ordering;
use core::task::Poll;

use crate::blkdev::Dma;
use crate::timer::now_us;
use crate::usbradio::CALM;

/// Al più tanto alla volta.
const TURN: u64 = 1_000;
/// Pila da 2^6 pagine (256 KB): ci girano sopra anche gli interrupt.
const ORDER: usize = 6;
/// In fondo alla pila: se cambia, la fibra è uscita dal suo posto.
const MARK: u64 = 0x4649_4252_415F_4649;

struct Ctx {
    /// Pila della fibra, finché non gira.
    sp: usize,
    /// Pila di chi l'ha ripresa.
    back: usize,
    since: u64,
    job: Option<Box<dyn FnOnce()>>,
    done: bool,
    stack: Dma,
}

/// La fibra che sta girando.
static mut NOW: *mut Ctx = null_mut();

core::arch::global_asm!(
    // Salva i registri che una funzione deve ritrovare e la pila in [rdi], poi passa a quella in rsi.
    "fibra_scambia:",
    "push rbp",
    "push rbx",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov [rdi], rsp",
    "mov rsp, rsi",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbx",
    "pop rbp",
    "ret",
    // Primo giro: il contesto è in rbx.
    "fibra_inizio:",
    "mov rdi, rbx",
    "call {corpo}",
    "ud2",
    corpo = sym corpo,
);

extern "C" {
    fn fibra_scambia(save: *mut usize, to: usize);
    fn fibra_inizio();
}

extern "C" fn corpo(c: *mut Ctx) {
    // SAFETY: `c` è il contesto che `resume` ha appena avviato, vivo finché la fibra gira.
    unsafe {
        if let Some(f) = (*c).job.take() {
            f();
        }
        (*c).done = true;
        fibra_scambia(addr_of_mut!((*c).sp), (*c).back);
    }
}

impl Ctx {
    fn new(job: Box<dyn FnOnce()>) -> Option<Box<Ctx>> {
        let stack = Dma::new(ORDER)?;
        let (low, top) = (stack.phys as usize, stack.phys as usize + stack.len());
        let mut c = Box::new(Ctx { sp: top - 72, back: 0, since: 0, job: Some(job), done: false, stack });
        // Come se `fibra_scambia` avesse salvato: r15, r14, r13, r12, rbx, rbp, ritorno. Dopo il `ret` la pila
        // è a `top - 16`: allineata a 16 prima della `call`, come vogliono le istruzioni SSE.
        // SAFETY: la pila è nostra e nessuno la usa ancora.
        unsafe {
            (low as *mut u64).write(MARK);
            let p = c.sp as *mut usize;
            p.add(4).write(&mut *c as *mut Ctx as usize);
            p.add(6).write(fibra_inizio as *const () as usize);
        }
        Some(c)
    }

    /// Un giro. Vero se è finita.
    fn resume(&mut self) -> bool {
        if !self.done {
            self.since = now_us();
            // SAFETY: solo dal core 0, e una fibra non ne avvia un'altra; la pila è viva quanto `self`.
            unsafe {
                *addr_of_mut!(NOW) = self;
                fibra_scambia(addr_of_mut!(self.back), self.sp);
                *addr_of_mut!(NOW) = null_mut();
                assert!((self.stack.phys as *const u64).read() == MARK, "pila della fibra finita");
            }
        }
        self.done
    }
}

/// Chi aspetta passa di qui: se la fibra ha usato il suo tempo (`now`, adesso) si ferma fino al prossimo giro.
/// Fuori da una fibra non fa niente. Mai con un lucchetto in mano.
pub fn pass(now: u64) {
    // SAFETY: `NOW` non è nullo solo mentre gira una fibra, e chi chiama è il driver che ci gira sopra: gli
    // interrupt non usano una radio al lavoro (`wifi::BUSY`).
    unsafe {
        let c = *addr_of_mut!(NOW);
        if !c.is_null() && now.saturating_sub((*c).since) >= TURN {
            fibra_scambia(addr_of_mut!((*c).sp), (*c).back);
        }
    }
}

/// `f` su una fibra; `None` se manca la memoria. Lasciata a metà si ferma dov'è, e ciò che teneva resta
/// occupato.
pub async fn run<T: 'static>(f: impl FnOnce() -> T + 'static) -> Option<T> {
    let out = Rc::new(Cell::new(None));
    let to = out.clone();
    let mut c = Ctx::new(Box::new(move || to.set(Some(f()))))?;
    core::future::poll_fn(|_| {
        if c.resume() {
            return Poll::Ready(());
        }
        CALM.store(true, Ordering::Relaxed);
        Poll::Pending
    })
    .await;
    out.take()
}

/// Prova (`radio-test`): conti in virgola mobile e memoria attraverso le pause. Ritorna quante pause.
pub fn selftest() -> Option<u32> {
    let mut f = core::pin::pin!(run(|| {
        // Come lo vuole una `movaps` nella pila.
        #[repr(align(16))]
        struct Wide([u8; 16]);
        let w = Wide([1; 16]);
        let even = core::hint::black_box(&w) as *const Wide as usize % 16 == 0 && w.0[0] == 1;
        let (end, mut x, mut v) = (now_us() + 20_000, 1.0f64, alloc::vec::Vec::new());
        while now_us() < end {
            x = x * 1.5 % 7.0 + 0.25;
            v.push(x);
            pass(now_us());
            if v.len() == 4096 {
                break;
            }
            crate::blkdev::wait_until(50, || false);
        }
        let mut y = 1.0f64;
        even && v.iter().all(|&a| {
            y = y * 1.5 % 7.0 + 0.25;
            a == y
        })
    }));
    let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
    let mut pauses = 0;
    loop {
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(ok) => return ok?.then_some(pauses),
            Poll::Pending => pauses += 1,
        }
    }
}
