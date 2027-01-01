//! Cuscinetto Linux ([docs/process-cushion.md]): programmi Linux x86-64 veri, statici o con le loro
//! librerie, dentro la sandbox di HaikuOS. Il programma gira in ring 3 e ogni sua `syscall` si ferma qui:
//! questo codice è safe Rust, vede solo la memoria del programma (`Mem`) e i file che gli si danno (`Files`).
//! La CPU la muove chi chiama (`Machine`): il kernel, o `ptrace` nelle prove sull'host.
//!
//! Ci sono: `fork`, `exec`, pipe, thread e `futex`, `mmap` di file, segnali, terminale, rete verso fuori (`net`), finestre
//! (`wayland`). Non ci sono: `ptrace`, mount, memoria System V. Una syscall sconosciuta risponde `-ENOSYS`.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod android;
pub mod input;
pub mod files;
pub mod finto;
pub mod mem;
pub mod net;
pub mod screen;
mod binder;
mod compat;
mod dbus;
mod ipc;
mod link;
mod pulse;
mod unix;
mod wayland;
mod sys;
mod win;
pub mod tty;
mod xwm;
pub use pulse::{Audio, Voice};
pub use wayland::pointers;
pub use win::known_dll;

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use files::{Files, What};
use tty::Term;
use mem::{Mem, Page, HIGH, LOW, PAGE, R, W, X};

macro_rules! errno { ($($n:ident $v:literal)*) => { $(pub const $n: i64 = $v;)* } }
errno! { EPERM 1 ENOENT 2 ESRCH 3 EINTR 4 EIO 5 ENXIO 6 E2BIG 7 ENOEXEC 8 EBADF 9 ECHILD 10 EAGAIN 11 ENOMEM 12 EACCES 13 EFAULT 14 EBUSY 16 EEXIST 17 EXDEV 18 ENODEV 19
ENOTDIR 20 EISDIR 21 EINVAL 22 EMFILE 24 ENOTTY 25 EFBIG 27 ENOSPC 28 ESPIPE 29 EROFS 30 EPIPE 32 ERANGE 34 ENAMETOOLONG 36 ENOSYS 38 ENOTEMPTY 39 ELOOP 40 EIDRM 43
ENOTSOCK 88 EOPNOTSUPP 95 EAFNOSUPPORT 97 ENETUNREACH 101 ETIMEDOUT 110 }

/// Registri nell'ordine in cui il kernel li salva: r15..r8, rbp, rdi, rsi, rdx, rcx, rbx, rax, rip, cs,
/// rflags, rsp, ss.
pub type Regs = [u64; 20];
pub const R10: usize = 5;
pub const R9: usize = 6;
pub const R8: usize = 7;
pub const RDI: usize = 9;
pub const RSI: usize = 10;
pub const RDX: usize = 11;
pub const RCX: usize = 12;
pub const RAX: usize = 14;
pub const RIP: usize = 15;
/// Il modo del processore: `CODE32`, o qualunque altro valore per i 64 bit. Un programma può cambiarlo da sé, con un salto lontano
/// fra 0x23 e 0x33: a ogni fermata qui c'è quello in cui stava.
pub const CS: usize = 16;
pub const CODE32: u64 = 0x23;
pub const RFLAGS: usize = 17;
/// In `RFLAGS`: un'istruzione sola, poi `Trap::Signal(5)`.
const TF: u64 = 0x100;
pub const RSP: usize = 18;
const R11: usize = 4;

/// Stato della FPU come lo scrive `xsave` (x87, SSE, AVX).
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub struct Fpu(pub [u8; 832]);

#[derive(Clone)]
pub struct Cpu {
    pub regs: Regs,
    /// Base di FS (dati del thread).
    pub fs: u64,
    /// Base di GS (il `TEB` dei thread di Windows).
    pub gs: u64,
    /// Selettori di FS e GS. Con 0 valgono le basi qui sopra; un programma a 32 bit ci mette 0x63, 0x6B o 0x73, le tre voci del
    /// thread (`tls`, descrittori come li legge la CPU: `segment`). Uno può avere il selettore e l'altro la base.
    pub seg: [u16; 2],
    pub tls: [u64; 3],
    pub fpu: Fpu,
}

/// Un segmento di dati a 32 bit del programma, da `base`, lungo `limit` (in pagine se il bit 3 di `attr` è acceso). `attr` è
/// G, D, L e AVL; `kind` sono i 4 bit del tipo.
pub fn segment(base: u32, limit: u32, kind: u64, attr: u64) -> u64 {
    let (b, l) = (base as u64, limit as u64);
    l & 0xFFFF | (b & 0xFF_FFFF) << 16 | (0xF1 | kind & 6) << 40 | (l >> 16 & 15) << 48 | (attr & 13) << 52 | b >> 24 << 56
}

impl Cpu {
    fn new(rip: u64, rsp: u64) -> Cpu {
        let (mut regs, mut f) = ([0; 20], [0; 832]);
        (regs[RIP], regs[RSP], regs[RFLAGS]) = (rip, rsp, 0x202);
        // Valori di partenza: controllo x87 0x37F, MXCSR 0x1F80.
        (f[0], f[1], f[24], f[25]) = (0x7F, 0x03, 0x80, 0x1F);
        Cpu { regs, fs: 0, gs: 0, seg: [0; 2], tls: [0; 3], fpu: Fpu(f) }
    }

    /// Toglie quello che la CPU non potrebbe caricare: restano segmenti di dati del programma, e selettori che ne hanno uno. Chi
    /// fa girare il programma la chiama prima.
    pub fn tidy(&mut self) {
        self.tls.iter_mut().filter(|d| **d >> 40 & 0xF8 != 0xF0).for_each(|d| *d = 0);
        for s in &mut self.seg {
            let k = (*s as usize >> 3).wrapping_sub(12);
            *s = if *s | 3 == 0x2B || self.tls.get(k).is_some_and(|d| *d != 0) && *s & 4 == 0 { *s | 3 } else { 0 };
        }
    }
}

/// Perché il programma si è fermato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trap {
    /// `syscall`: numero in rax, `rip` ancora sull'istruzione (lunga 2).
    Syscall,
    /// Guasto di pagina: indirizzo e permesso che serviva (`R`, `W`, `X`).
    Page(u64, u8),
    /// Altra eccezione della CPU, col segnale che Linux manderebbe.
    Signal(u8),
    /// Turno finito.
    Slice,
    /// Il sistema ha chiuso l'app.
    Killed,
}

/// Chi fa girare davvero il codice.
pub trait Machine {
    /// Tabelle delle pagine per un processo nuovo.
    fn space(&mut self) -> Option<u32>;
    fn drop_space(&mut self, s: u32);
    /// Mette (o toglie) una pagina. Chi chiama la tiene viva finché è nelle tabelle.
    fn map(&mut self, s: u32, va: u64, p: Option<(&Page, u8)>) -> bool;
    fn run(&mut self, s: u32, cpu: &mut Cpu) -> Trap;
    /// Quanti programmi può far girare nello stesso momento.
    fn crew(&self) -> usize {
        1
    }
    /// Li fa girare insieme: appena uno si ferma si fermano tutti, gli altri con `Trap::Slice`.
    fn together(&mut self, jobs: &mut [(u32, &mut Cpu, Trap)]) {
        jobs.iter_mut().for_each(|j| j.2 = self.run(j.0, j.1));
    }
    /// Pagine che il sistema può ancora dare.
    fn free(&self) -> usize {
        usize::MAX
    }
    /// Come `World::mono` nasce dal TSC, se i programmi possono leggerlo: cicli da aggiungere, e cicli al secondo.
    fn tsc(&self) -> Option<(u64, u64)> {
        None
    }
}

/// Byte al massimo in una chiamata (`read`, `write`): Linux ne fa di meno quando vuole.
pub(crate) const CHUNK: u64 = 4 << 20;
/// Sotto queste pagine libere (una chiamata ne può prendere `CHUNK`) il programma si ferma, non il sistema.
/// Con poca memoria, un sedicesimo di quella che la sessione può usare.
const RESERVE: usize = 2048;
/// Uscita che un turno può accumulare, circa.
const OUT_STEP: usize = 4 << 20;

/// Quello che il programma sa di fuori.
pub struct World<'a> {
    pub files: &'a mut dyn Files,
    /// Nanosecondi dall'accensione; `real` è l'ora del 1970 in cui quel conto valeva zero.
    pub mono: &'a dyn Fn() -> u64,
    pub real: u64,
    pub random: &'a mut dyn FnMut() -> u64,
    pub cores: u32,
    pub ram_mb: u32,
    /// La rete, se il programma ha il permesso.
    pub net: Option<&'a dyn net::Net>,
    /// Il suono, se il programma ha il permesso.
    pub audio: Option<Audio<'a>>,
}

/// Capo di una pipe, con il segno che lo tiene aperto.
#[derive(Clone)]
pub(crate) struct End(Rc<RefCell<Pipe>>, #[allow(dead_code)] Rc<()>);

#[derive(Default)]
pub(crate) struct Pipe {
    buf: VecDeque<u8>,
    /// Capi aperti: si contano i riferimenti.
    readers: alloc::rc::Weak<()>,
    writers: alloc::rc::Weak<()>,
    /// I capi che in una pipe con un nome teniamo aperti noi, finché non arriva chi legge o chi scrive.
    held: [Option<Rc<()>>; 2],
    /// Descrittori in viaggio, se è metà di un socket.
    fds: VecDeque<([u64; 2], Rc<RefCell<Open>>)>,
    /// Byte letti da quando c'è: i descrittori dicono con quali byte viaggiano.
    got: u64,
    /// Socket a messaggi interi: quanto è lungo ognuno e chi l'ha mandato.
    cuts: Option<VecDeque<(usize, i32)>>,
    /// L'ultimo che ci ha scritto, e se chi legge vuole saperlo (`SO_PASSCRED`).
    who: i32,
    pass: bool,
    /// È un collegamento dell'app con sé stessa in rete (`127.0.0.1`): la porta di chi legge e quella dell'altro.
    ports: Option<(bool, u16, u16)>,
}

impl Pipe {
    /// Descrittori che partono con gli ultimi `n` byte scritti, o coi prossimi.
    fn attach(&mut self, n: usize, v: impl IntoIterator<Item = Rc<RefCell<Open>>>) {
        let end = self.got + self.buf.len() as u64;
        self.fds.extend(v.into_iter().map(|o| ([end - n as u64, end], o)));
    }
}

#[derive(Clone)]
pub(crate) enum Obj {
    File(u64),
    Dir(u64),
    /// Cartella di `/proc`: il suo percorso lì dentro, vuoto per `/proc` stessa.
    Proc(String),
    /// Il terminale della sessione; vero per gli errori (`stderr`).
    Tty(bool),
    /// Un terminale aperto da un programma, e quale capo: vero per chi lo mostra.
    Pty(Rc<tty::Pty>, Rc<()>, bool),
    Null,
    Zero,
    Random,
    /// `/dev/dsp`, o senza niente `/dev/mixer`.
    Dsp(Option<Rc<RefCell<pulse::Dsp>>>),
    /// File finto col testo già pronto (`/proc/...`).
    Text(Rc<Vec<u8>>),
    /// Da dove legge e dove scrive: una pipe ha un capo solo, una `socketpair` tutti e due.
    Pipe(Option<End>, Option<End>),
    /// `eventfd`: un contatore; vero se si scala di uno alla volta.
    Event(Rc<Cell<u64>>, bool),
    /// `timerfd`: quando scatta (0: fermo), ogni quanto, e se conta l'ora vera.
    Timer(Rc<Cell<(u64, u64, bool)>>),
    /// `signalfd`: quali segnali, e di quale processo.
    Signals(Rc<Cell<(u64, i32)>>),
    /// `pidfd`: un processo, e il conto che smette di essere zero quando finisce.
    Child(i32, Rc<Cell<u64>>),
    /// `epoll`: i descrittori tenuti d'occhio.
    Watch(Rc<RefCell<BTreeMap<u64, Watch>>>),
    /// Un thread di un programma Windows, per chi ne aspetta la fine.
    Thread(i32),
    /// Memoria senza un file (`CreateFileMapping`), che può essere di più programmi: quanta.
    Area(Rc<mem::Zone>, u64),
    /// Coda di risposte (`CreateIoCompletionPort`): chiave, operazione, byte.
    Port(Rc<RefCell<VecDeque<[u64; 3]>>>),
    Sock(net::SockRef),
    /// `/dev/input`, e un controller di gioco lì dentro.
    Inputs,
    Input(Rc<input::Input>),
    /// Socket Unix non ancora collegato; dopo è una `Pipe` coi due capi.
    Unix(Rc<RefCell<unix::Name>>),
    /// Il centralino di Android (`binder.rs`).
    Binder(Rc<u32>),
    /// `logd`: dove Android scrive i suoi messaggi. Restano quelli da avviso in su.
    Log,
    /// Il servizio delle proprietà di Android: il messaggio che sta arrivando, e se c'è la risposta da leggere.
    Props(Rc<RefCell<Vec<u8>>>, Rc<Cell<bool>>),
}

/// Una cosa a cui i programmi Windows hanno dato un nome, finché qualcuno la tiene.
pub(crate) enum Named {
    Event(alloc::rc::Weak<Cell<u64>>, bool),
    Area(alloc::rc::Weak<mem::Zone>, u64),
}

pub(crate) struct Watch {
    open: alloc::rc::Weak<RefCell<Open>>,
    events: u64,
    data: u64,
    /// Ultimo avviso dato (`Session::news`): con `EPOLLET` non si ripete uguale.
    seen: (u64, u32, u64),
}

pub(crate) struct Open {
    obj: Obj,
    pos: u64,
    flags: u64,
    /// Contenuto della cartella, fotografato alla prima lettura: nome, numero, tipo.
    list: Vec<(String, u64, u64)>,
    /// Quante volte si è letto o scritto: per `EPOLLET`, dopo un tentativo l'avviso si può ripetere.
    tries: u32,
}

#[derive(Clone)]
pub(crate) struct Fd {
    open: Rc<RefCell<Open>>,
    cloexec: bool,
}

pub(crate) struct Proc {
    /// Programma Windows (`win.rs`); `None`: Linux.
    win: Option<Box<win::Win>>,
    pid: i32,
    parent: i32,
    group: i32,
    /// Dopo `setsid`, il terminale che ha preso (`tty.rs`); `None`: quello della finestra.
    own: Option<alloc::rc::Weak<tty::Pty>>,
    space: u32,
    mem: Mem,
    fds: Vec<Option<Fd>>,
    cwd: u64,
    exe: u64,
    name: String,
    args: Vec<Vec<u8>>,
    umask: u64,
    /// Segnali arrivati e non ancora consegnati; bit 0 = segnale 1.
    pending: u64,
    /// Sveglia (`alarm`): quando, e ogni quanto si ripete.
    alarm: Option<(u64, u64)>,
    /// `timer_create`: segnale, thread che lo riceve (0: uno qualsiasi), valore, quando scatta (0: fermo) e ogni quanto,
    /// se conta l'ora vera. E i segnali scattati col loro valore, per chi li aspetta (`rt_sigtimedwait`).
    timers: BTreeMap<u64, ([u64; 5], bool)>,
    fired: Vec<(u64, u64)>,
    /// Gestori dei segnali: funzione, opzioni, ritorno, segnali bloccati.
    actions: BTreeMap<u64, [u64; 4]>,
    /// Per chi tiene una maniglia Windows del processo: 0 finché gira, poi il codice d'uscita e il bit 32.
    done: Rc<Cell<u64>>,
    /// Finito, col suo stato: resta finché il padre non lo raccoglie.
    zombie: Option<i32>,
    /// `vfork`: il padre aspetta che faccia `exec` o finisca. Se `lent`, la memoria è la sua, e gli torna allora.
    vfork: Option<i32>,
    lent: bool,
    /// Quando è nato e quanto ha girato, in nanosecondi.
    born: u64,
    ran: u64,
    /// Lui e i suoi figli non vedono la rete (`unshare`).
    alone: bool,
    /// Si crede l'amministratore (`unshare(CLONE_NEWUSER)`): nel suo mondo lo è, fuori non cambia niente.
    root: bool,
}

impl Proc {
    /// È un programma Windows? Durante una sua chiamata `win` è fuori posto (`win_call`), le sue zone di memoria no.
    fn windows(&self) -> bool {
        self.mem.grain > PAGE
    }
}

#[derive(Clone)]
pub(crate) struct Task {
    tid: i32,
    pid: i32,
    cpu: Cpu,
    /// Fermo in una syscall da riprovare; fino a quando, se c'è un termine.
    waiting: bool,
    until: Option<u64>,
    /// `Session::moves` all'ultima prova andata a vuoto.
    seen: u64,
    /// Calcola a lungo senza chiedere niente: può girare insieme ad altri (`Session::drive`).
    hot: bool,
    /// Si è fermato mentre toccava a un altro: perché, e con quali registri. Se non sono più quelli, non vale più.
    trap: Option<(Trap, Regs)>,
    /// `futex` su cui dorme; `None` con `waiting` vero vuol dire svegliato.
    futex: Option<u64>,
    clear_tid: u64,
    /// Sta facendo da un'altra parte un passo solo (`Session::aside`): l'istruzione vera e la sua copia.
    step: Option<(u64, u64)>,
    /// L'elenco dei lucchetti che il thread tiene (`set_robust_list`): se muore, chi li aspetta lo viene a sapere.
    robust: u64,
    /// L'ultima chiamata, col numero che ha a 64 bit.
    nr: u64,
    pending: u64,
    /// Quali di questi ha mandato qualcuno proprio a lui (`tkill`), e chi per ultimo.
    sent: (u64, i32),
    /// Segnali bloccati; `held` è la maschera da rimettere dopo un'attesa che la cambia.
    mask: u64,
    held: Option<u64>,
    /// Stack dei gestori: indirizzo, libero, lunghezza.
    alt: [u64; 3],
    /// FPU da rimettere quando un gestore ritorna, con l'indirizzo della sua cornice.
    saved: Vec<(u64, Box<Fpu>)>,
}

impl Task {
    fn new(tid: i32, pid: i32, cpu: Cpu) -> Task {
        Task { tid, pid, cpu, waiting: false, until: None, seen: 0, hot: false, trap: None, futex: None, clear_tid: 0, step: None, robust: 0, nr: 0, pending: 0, sent: (0, 0), mask: 0, held: None, alt: [0; 3], saved: Vec::new() }
    }

    /// Ha girato per `ns`: chi non si ferma da sé, o lo fa di rado, è uno che calcola.
    fn warm(&mut self, trap: Trap, ns: u64) {
        self.hot = ns > 50_000 || self.hot && trap == Trap::Slice;
    }
}

/// Perché una syscall non dà un risultato subito.
pub(crate) enum Halt {
    E(i64),
    /// Riprovare più tardi.
    Wait,
    /// Il thread non torna da qui (`exit`, `exec`).
    Gone,
}
impl From<i64> for Halt {
    fn from(e: i64) -> Halt {
        Halt::E(e)
    }
}
pub(crate) type Out = Result<u64, Halt>;

type Cache = BTreeMap<(u64, u64), Rc<Page>>;
/// I file che i programmi tengono in memoria in comune (`MAP_SHARED`).
type Maps = BTreeMap<u64, Rc<mem::Zone>>;

/// Un programma avviato e tutti i suoi figli.
pub struct Session {
    procs: BTreeMap<i32, Proc>,
    tasks: Vec<Task>,
    turn: usize,
    /// Il thread che gira ha detto «tocca a un altro».
    pass: bool,
    /// Quante volte è successo qualcosa per cui chi aspetta deve riprovare, e quando si è riprovato comunque.
    moves: u64,
    looked: u64,
    /// `moves` quando hanno risposto i nostri servizi (finestre, D-Bus, suono).
    served: u64,
    /// L'ultimo turno ha solo calcolato, o chiesto che ore sono: non riguarda nessun altro.
    quiet: bool,
    next: i32,
    root: i32,
    /// Chi è stato aperto con `again`: finché ne resta uno, l'app non è finita.
    tops: Vec<i32>,
    /// Pagine dei file già lette: (file, pagina).
    cache: Cache,
    maps: Maps,
    /// I programmi e le librerie di Windows che qualcuno tiene in memoria.
    images: win::image::Pool,
    /// Pipe in cui è passato un socket.
    flying: Vec<alloc::rc::Weak<RefCell<Pipe>>>,
    /// Oltre queste pagine si guarda quali non usa più nessuno.
    cache_max: usize,
    /// La pagina dell'ora e i numeri che ha dentro.
    vdso: Option<Rc<Page>>,
    now: [u64; 3],
    /// Il terminale di chi l'ha aperta.
    pub term: Term,
    /// Quelli che i programmi si sono aperti (`/dev/ptmx`).
    ptys: Vec<alloc::rc::Weak<tty::Pty>>,
    /// Gli errori, quando il terminale non c'è (con il terminale stanno in `term.out`).
    pub err: Vec<u8>,
    /// Memoria al massimo per tutti i processi, in pagine.
    max_pages: usize,
    /// Tabelle da liberare.
    gone: Vec<u32>,
    /// File cancellati, da buttare quando nessuno li tiene più aperti.
    orphans: Vec<u64>,
    /// Quando si sono guardati l'ultima volta.
    swept: u64,
    /// Pagine contate più di una volta in `pages`, all'ultimo conto preciso (`over`).
    twice: usize,
    /// Socket aperti: si chiudono quando resta solo questo riferimento.
    socks: Vec<net::SockRef>,
    /// Eventi e memorie con un nome (`win.rs`).
    known: BTreeMap<String, Named>,
    pipes: win::pipe::Pipes,
    /// Chi vuole sapere quando una cartella cambia: quale, anche dentro quelle sotto, che cosa, e l'evento.
    eyes: Vec<(u64, bool, u32, alloc::rc::Weak<Cell<u64>>)>,
    /// Stato d'uscita del primo processo, quando ha finito.
    pub code: Option<i32>,
    /// Senza rete (`World::net`), chi la usa aspetta che la persona decida (`may_ask`) e lo dice (`asks_net`).
    pub may_ask: bool,
    pub asks_net: bool,
    /// Le finestre aperte dai programmi.
    pub screen: screen::Screen,
    /// I controller di gioco.
    pub pads: input::Pads,
    way: wayland::Way,
    bus: dbus::Bus,
    ipc: ipc::Ipc,
    pulse: pulse::Pulse,
    binder: binder::Binder,
    xwm: xwm::Wm,
    /// L'ambiente del primo programma, per i servizi che partono dopo.
    env: Vec<Vec<u8>>,
    /// Socket Unix con un nome: il numero del file, o il nome astratto.
    last_port: u16,
    names: Vec<(String, alloc::rc::Weak<RefCell<unix::Name>>)>,
    /// Le pipe con un nome, per file.
    fifos: BTreeMap<u64, Rc<RefCell<Pipe>>>,
    /// I sigilli dei file in memoria (`memfd_create`): cosa nessuno può più fargli.
    seals: BTreeMap<u64, u32>,
    /// Syscall mai viste, per dire cosa manca.
    pub unknown: BTreeMap<u64, u32>,
}

impl Session {
    /// Prepara `path` con `args` ed `env`. La cartella di partenza è `cwd`.
    pub fn start(m: &mut dyn Machine, w: &mut World, path: &str, args: Vec<Vec<u8>>, env: Vec<Vec<u8>>, cwd: u64, tty: Option<(u16, u16)>) -> Result<Session, i64> {
        // Ogni avvio ha numeri suoi: chi lascia scritto il suo nella casa (Steam, Firefox) e viene spento di colpo, la volta
        // dopo non deve ritrovarsi lì e credersi già aperto.
        let root = 300 + ((w.random)() % 29_700) as i32;
        let mut s = Session { procs: BTreeMap::new(), tasks: Vec::new(), turn: 0, pass: false, moves: 0, looked: 0, served: 0, quiet: false, next: root, root, tops: Vec::new(), cache: BTreeMap::new(), maps: BTreeMap::new(), images: Default::default(), flying: Vec::new(), cache_max: 8192, vdso: None, now: [0; 3], term: Term::new(tty, root), ptys: Vec::new(), err: Vec::new(), max_pages: mem::MAX_PAGES, gone: Vec::new(), orphans: Vec::new(), swept: 0, twice: 0, socks: Vec::new(), known: BTreeMap::new(), pipes: Default::default(), eyes: Vec::new(), code: None, may_ask: false, asks_net: false, screen: Default::default(), pads: Default::default(), way: Default::default(), bus: Default::default(), ipc: Default::default(), pulse: Default::default(), binder: Default::default(), xwm: Default::default(), env: env.clone(), last_port: 0, names: Vec::new(), fifos: BTreeMap::new(), seals: BTreeMap::new(), unknown: BTreeMap::new() };
        s.clock(m, w);
        let img = s.load(w, cwd, path, args, env, 0)?;
        let space = m.space().ok_or(ENOMEM)?;
        let term = |err| Rc::new(RefCell::new(Open { obj: Obj::Tty(err), pos: 0, flags: 2, list: Vec::new(), tries: 0 }));
        let io = term(false);
        let fds = [io.clone(), io, term(true)].map(|open| Some(Fd { open, cloexec: false })).into();
        s.born(img, None, fds, cwd, (w.mono)());
        s.p(0)?.space = space;
        Ok(s)
    }

    /// Un processo nuovo dal programma `img`, nel gruppo di `from`.
    pub(crate) fn born(&mut self, img: Loaded, from: Option<i32>, fds: Vec<Option<Fd>>, cwd: u64, now: u64) -> i32 {
        let pid = self.pid();
        let (group, alone) = from.and_then(|f| self.procs.get(&f)).map_or((pid, false), |p| (p.group, p.alone));
        self.procs.insert(pid, Proc { win: img.win, pid, parent: 1, group, own: None, space: u32::MAX, mem: img.mem, fds, cwd, exe: img.exe, name: img.name, args: img.args, umask: 0o22, pending: 0, alarm: None, timers: BTreeMap::new(), fired: Vec::new(), actions: BTreeMap::new(), done: Rc::default(), zombie: None, vfork: None, lent: false, born: now, ran: 0, alone, root: false });
        self.tasks.push(Task::new(pid, pid, img.cpu));
        pid
    }

    /// La pagina dell'ora (`apps/linux/vdso.s`), rifatta se il TSC o l'ora vera sono cambiati.
    fn clock(&mut self, m: &dyn Machine, w: &World) {
        const PAGINA: &[u8; PAGE as usize] = include_bytes!("../../apps/bin/linux-vdso-x86_64.elf");
        let Some((off, hz)) = m.tsc().filter(|t| t.1 > 0) else { return };
        let now = [off, ((1_000_000_000u128 << 32) / hz as u128) as u64, w.real];
        if self.now != now {
            self.now = now;
            let mut b = *PAGINA;
            now.iter().zip(b[PAGE as usize - 24..].chunks_mut(8)).for_each(|(v, d)| d.copy_from_slice(&v.to_le_bytes()));
            let p = Page::new(b);
            for q in self.procs.values_mut().filter(|q| q.mem.vdso != 0) {
                let _ = q.mem.put(q.mem.vdso, p.clone());
            }
            self.vdso = Some(p);
        }
    }

    fn pid(&mut self) -> i32 {
        self.next += 1;
        self.next - 1
    }

    /// Fa girare i processi finché finiscono, aspettano o passa `ns`. Vero se c'è altro da fare subito.
    pub fn step(&mut self, m: &mut dyn Machine, w: &mut World, ns: u64) -> bool {
        let end = (w.mono)().saturating_add(ns);
        let mut idle = 0;
        // Guardare chi tiene ogni file cancellato costa: due volte al secondo bastano.
        if end - ns > self.swept + 500_000_000 {
            self.swept = end - ns;
            self.sweep(w);
        }
        self.hang_up(w);
        self.clock(m, w);
        self.wayland_turn(w);
        self.moves += self.binder.sweep() as u64;
        self.moves += 1;
        let mut now = (w.mono)();
        while self.code.is_none() && idle < self.tasks.len() {
            self.turn = if self.turn + 1 < self.tasks.len() { self.turn + 1 } else { 0 };
            let x = &self.tasks[self.turn];
            // Da quando ha provato non è successo niente: aspetta ancora.
            if x.waiting && x.seen == self.moves && x.until.is_none_or(|u| now < u) {
                idle += 1;
                continue;
            }
            let (pid, a) = (x.pid, (w.mono)());
            now = a;
            // Sveglie e rete non passano di qui: una prova per tutti ogni 4 millesimi.
            if a > self.looked + 4_000_000 {
                (self.looked, self.moves) = (a, self.moves + 1);
            }
            self.quiet = false;
            if self.go(m, w, self.turn, end) {
                idle = 0;
                self.moves += !self.quiet as u64;
            } else {
                idle += 1;
                self.tasks[self.turn].seen = self.moves;
            }
            if self.served != self.moves {
                self.served = self.moves;
                if self.wayland(w) | self.xwm() | self.dbus(w) | self.pulse.turn(w) {
                    idle = 0;
                    self.moves += 1;
                }
            }
            if let Some(p) = self.procs.get_mut(&pid) {
                p.ran += (w.mono)() - a;
            }
            self.gone.drain(..).for_each(|s| m.drop_space(s));
            // Chi aspetta non lascia nessun file: si guarda solo dopo chi ha fatto qualcosa.
            if idle == 0 {
                self.settle(w);
            }
            // Chi lo fa girare porta via quello che ha scritto, un po' alla volta.
            if (w.mono)() >= end || self.term.out.len() > OUT_STEP {
                break;
            }
        }
        if self.code.is_some() {
            self.close(m);
            self.sweep(w);
            self.settle(w);
            return false;
        }
        idle < self.tasks.len()
    }

    /// Libera i file cancellati che nessun processo tiene più.
    fn sweep(&mut self, w: &mut World) {
        let mut v = core::mem::take(&mut self.orphans);
        v.retain(|&id| {
            let is = |o: &Rc<RefCell<Open>>| matches!(o.borrow().obj, Obj::File(i) if i == id);
            let open = |f: &Option<Fd>| f.as_ref().is_some_and(|f| is(&f.open) || matches!(&f.open.borrow().obj, Obj::Pipe(Some(End(p, _)), _) if p.borrow().fds.iter().any(|f| is(&f.1))));
            let held = self.way.holds(id) || self.procs.values().any(|p| p.exe == id || p.mem.holds(id) || p.fds.iter().any(open));
            if !held {
                self.maps.remove(&id);
                self.seals.remove(&id);
                w.files.forget(id);
            }
            held
        });
        self.orphans = v;
    }

    /// L'app è l'amministratore del suo mondo, e così i suoi figli: Android lo pretende. Fuori non cambia niente.
    pub fn admin(&mut self) {
        self.procs.values_mut().for_each(|p| p.root = true);
    }

    /// Pagine vere al massimo: tutti insieme, e ognuno.
    pub fn limit(&mut self, pages: usize) {
        self.max_pages = pages;
        self.procs.values_mut().for_each(|p| p.mem.max = pages);
    }

    /// Pagine di tutti; quelle in comune fra più processi contano per ognuno (`over`).
    fn pages(&self) -> usize {
        self.procs.values().map(|p| p.mem.own()).sum::<usize>() + self.images.borrow().iter().filter_map(|i| i.upgrade()).map(|i| i.pages()).sum::<usize>()
    }

    /// Pagine di memoria e fili di tutti i suoi processi.
    pub fn peso(&self) -> (usize, usize) {
        (self.pages().saturating_sub(self.twice), self.tasks.len())
    }

    /// Ha passato il limite. Il conto preciso, con le pagine in comune una volta sola, si fa solo quando quello svelto lo passa.
    fn over(&mut self) -> bool {
        if self.pages().saturating_sub(self.twice) <= self.max_pages {
            return false;
        }
        let mut v = Vec::with_capacity(self.pages());
        self.procs.values().for_each(|p| v.extend(p.mem.each()));
        let all = v.len();
        v.sort_unstable();
        v.dedup();
        self.twice = all - v.len();
        self.pages() - self.twice > self.max_pages
    }

    /// Un turno del thread `t`. Falso se aspetta.
    fn go(&mut self, m: &mut dyn Machine, w: &mut World, t: usize, end: u64) -> bool {
        let (tid, pid) = (self.tasks[t].tid, self.tasks[t].pid);
        // Il padre di una `vfork` non gira finché il figlio usa la sua memoria.
        if self.procs.values().any(|p| p.vfork == Some(pid)) {
            return false;
        }
        let full = |s: &mut Session, m: &dyn Machine| m.free() < RESERVE.min(s.max_pages / 16) || s.over();
        if self.cache.len() > self.cache_max || full(self, m) {
            self.images.borrow_mut().retain(|i| i.upgrade().is_some_and(|i| {
                i.trim();
                true
            }));
            self.cache.retain(|_, p| Rc::strong_count(p) > 1);
            self.cache_max = 8192.max(self.cache.len() * 2);
        }
        if full(self, m) {
            self.say(pid, "memoria finita");
            self.kill(pid, 9);
            return true;
        }
        // Se fin qui ha solo calcolato, o chiesto cose che non cambiano niente.
        let (mut did, mut still) = (false, true);
        for k in 0..2000 {
            if self.term.out.len() > OUT_STEP {
                return true;
            }
            // Con poca memoria si riparte da capo: lì si decide chi si ferma.
            if self.signals(w, t) || (k > 0 && m.free() < RESERVE.min(self.max_pages / 16)) {
                return true;
            }
            if !self.tasks[t].waiting {
                did = true;
                if !self.tables(m, w, pid) {
                    self.say(pid, "memoria finita");
                    self.kill(pid, 9);
                    return true;
                }
                let trap = self.drive(m, w, t);
                if self.tasks[t].cpu.regs[CS] == CODE32 && self.aside(t, trap) {
                    continue;
                }
                let Some(p) = self.procs.get_mut(&pid) else { return true };
                if let Trap::Page(a, _) = trap {
                    Self::fetch(&mut self.cache, &self.maps, w, &mut p.mem, a);
                }
                let (sig, at, need) = match trap {
                    Trap::Syscall => (0, 0, 0),
                    Trap::Page(a, need) if p.mem.fault(a, need) => {
                        if let Some((z, k)) = p.mem.flip.take() {
                            self.procs.values_mut().for_each(|p| p.mem.stale(&z, k));
                        }
                        continue;
                    }
                    Trap::Page(a, need) => (11, a, need),
                    Trap::Signal(s) => (s as u64, 0, 0),
                    Trap::Slice => {
                        self.quiet = still;
                        return true;
                    }
                    Trap::Killed => {
                        self.code = Some(128 + 9);
                        return true;
                    }
                };
                if sig != 0 {
                    let x = &mut self.tasks[t];
                    if let Some((real, _)) = x.step.take() {
                        (x.cpu.regs[RIP], x.cpu.regs[RFLAGS]) = (real, x.cpu.regs[RFLAGS] & !TF);
                    }
                    if self.win_fault(t, sig, at, need).unwrap_or_else(|| self.fault(t, sig, at)) {
                        return true;
                    }
                    continue;
                }
            }
            let r = self.tasks[t].cpu.regs;
            let win = self.procs.get(&pid).is_some_and(|p| p.win.is_some());
            let small = !win && r[CS] == CODE32;
            let out = if win {
                self.win_call(w, t)
            } else if small {
                self.compat(w, t)
            } else {
                self.tasks[t].nr = r[RAX];
                self.syscall(w, t, r[RAX], [r[RDI], r[RSI], r[RDX], r[R10], r[R8], r[R9]])
            };
            if let Some(p) = self.procs.get_mut(&pid).filter(|p| !p.mem.late.is_empty()) {
                for (a, b) in core::mem::take(&mut p.mem.late) {
                    Self::fetch(&mut self.cache, &self.maps, w, &mut p.mem, a);
                    let _ = p.mem.write(a, &b);
                }
                p.mem.late.clear();
            }
            #[cfg(feature = "trace")]
            if !matches!(out, Err(Halt::Wait)) {
                let dove = match r[RAX] { 2 | 4 | 6 | 21 | 59 | 83 | 87 | 89 => r[RDI], 257 | 262 | 263 | 267 | 332 => r[RSI], _ => 0 };
                let dove = self.procs.get_mut(&pid).filter(|_| dove != 0).and_then(|p| p.mem.cstr(dove, 256).ok()).unwrap_or_default();
                let o = match &out { Ok(v) => format!("{v:#x}"), Err(Halt::E(e)) => format!("-{e}"), _ => "via".into() };
                #[rustfmt::skip]
                let r = if small { let mut q = r; (q[RDI], q[RSI], q[RDX], q[R10], q[R8], q[R9]) = (r[13], r[RCX], r[RDX], r[RSI], r[RDI], r[8]); q } else { r };
                self.err.extend(format!("[{tid}] {}({:x}, {:x}, {:x}, {:x}, {:x}, {:x}) = {o} {}\n", r[RAX], r[RDI], r[RSI], r[RDX], r[R10], r[R8], r[R9], String::from_utf8_lossy(&dove)).into_bytes());
            }
            let v = match out {
                Ok(v) => v,
                Err(Halt::E(mem::LATER)) => {
                    let Some(p) = self.procs.get_mut(&pid) else { return true };
                    let a = p.mem.want;
                    Self::fetch(&mut self.cache, &self.maps, w, &mut p.mem, a);
                    continue;
                }
                Err(Halt::E(e)) => -e as u64,
                Err(Halt::Wait) => {
                    self.tasks[t].waiting = true;
                    return did;
                }
                Err(Halt::Gone) => return true,
            };
            // `exec` o `exit` possono aver tolto altri thread.
            let Some(i) = self.tasks.iter().position(|x| x.tid == tid) else { return true };
            let x = &mut self.tasks[i];
            x.mask = x.held.take().unwrap_or(x.mask);
            (x.waiting, x.until, x.futex) = (false, None, None);
            let nr = x.nr;
            let c = &mut x.cpu.regs;
            (c[RAX], c[RIP]) = (if small { v as u32 as u64 } else { v }, c[RIP] + 2);
            // `syscall` sporca due registri, `int 0x80` nessuno.
            if !small {
                (c[RCX], c[R11]) = (c[RIP], c[RFLAGS]);
            }
            did = true;
            // Dopo `clone` si riguarda chi può girare: una `vfork` ferma il padre.
            // Chi cede il posto, o chiede se un altro è ancora vivo (`kill` 0), aspetta a modo suo: tocca agli altri.
            let poll = !win && (nr == 24 || nr == 62 && r[if small { RCX } else { RSI }] == 0);
            still &= poll || !win && matches!(nr, 39 | 96 | 98 | 186 | 201 | 228);
            if core::mem::take(&mut self.pass) || i != t || poll || !win && matches!(nr, 56 | 58) || (k & 15 == 15 && (w.mono)() >= end) {
                self.quiet = still;
                return true;
            }
        }
        true
    }

    /// Le tabelle delle pagine di `pid` sono come dice la sua memoria. Falso se il sistema non ne ha più.
    fn tables(&mut self, m: &mut dyn Machine, w: &World, pid: i32) -> bool {
        let Some(p) = self.procs.get_mut(&pid) else { return false };
        if p.space == u32::MAX {
            p.space = m.space().unwrap_or(u32::MAX);
        }
        if p.win.is_some() {
            win::Win::tick(&mut p.mem, w, m.tsc());
        }
        let mut d = core::mem::take(&mut p.mem.dirty);
        d.sort_unstable();
        d.dedup();
        let ok = p.space != u32::MAX && d.iter().all(|&a| m.map(p.space, a, p.mem.entry(a)));
        if !ok {
            p.mem.dirty = d;
        }
        ok
    }

    /// A 32 bit, chi si scioglie il codice da sé (i programmi compressi) scrive anche nella pagina in cui sta girando, e una pagina o si
    /// scrive o si esegue. Quell'istruzione si copia in una pagina nostra e lì se ne fa una sola (`TF`). Vero se non resta altro da fare.
    fn aside(&mut self, t: usize, trap: Trap) -> bool {
        let x = &mut self.tasks[t];
        let r = &mut x.cpu.regs;
        match (x.step, trap) {
            (None, Trap::Page(a, W)) if a / PAGE == r[RIP] / PAGE && r[RFLAGS] & TF == 0 => {
                let Some(copy) = self.procs.get_mut(&x.pid).and_then(|p| p.mem.aside(r[RIP], x.tid as u64)) else { return false };
                x.step = Some((r[RIP], copy));
                (r[RIP], r[RFLAGS]) = (copy, r[RFLAGS] | TF);
            }
            // `rep` fa un giro alla volta, e resta lì.
            (Some((_, copy)), Trap::Signal(5)) if r[RIP] == copy => {}
            (Some((real, copy)), Trap::Signal(5)) => {
                x.step = None;
                let next = r[RIP].wrapping_sub(copy);
                (r[RIP], r[RFLAGS]) = (if next < 16 { real + next } else { r[RIP] }, r[RFLAGS] & !TF);
            }
            _ => return false,
        }
        true
    }

    /// Fa girare il thread `t` finché si ferma. Se è uno che calcola, sugli altri core girano insieme a lui quelli come lui: chi
    /// di loro si ferma per chiedere qualcosa lo dice quando gli tocca, così le richieste si servono sempre una alla volta.
    fn drive(&mut self, m: &mut dyn Machine, w: &World, t: usize) -> Trap {
        // Un indirizzo fuori dallo spazio dei programmi non deve arrivare alla CPU.
        let good = |c: &Cpu| (LOW..HIGH).contains(&c.regs[RIP]);
        let x = &mut self.tasks[t];
        if let Some((trap, _)) = x.trap.take().filter(|k| k.1 == x.cpu.regs) {
            return trap;
        }
        if !good(&x.cpu) {
            return Trap::Page(x.cpu.regs[RIP], X);
        }
        let (hot, crew, n) = (x.hot, m.crew(), self.tasks.len());
        let da = if crew > 1 { (w.mono)() } else { 0 };
        let mut team = Vec::new();
        for i in (t + 1..n).chain(0..t).filter(|_| crew > 1 && hot) {
            let x = &self.tasks[i];
            let si = team.len() + 1 < crew && x.hot && !x.waiting && x.trap.is_none() && good(&x.cpu);
            let pid = x.pid;
            if si && self.procs.get(&pid).is_some_and(|p| p.space != u32::MAX) && !self.procs.values().any(|p| p.vfork == Some(pid)) && self.tables(m, w, pid) {
                team.push(i);
            }
        }
        let x = &mut self.tasks[t];
        let space = |p: &BTreeMap<i32, Proc>, pid| p.get(&pid).map_or(u32::MAX, |p| p.space);
        if team.is_empty() {
            let trap = m.run(space(&self.procs, x.pid), &mut x.cpu);
            if crew > 1 {
                x.warm(trap, (w.mono)() - da);
            }
            return trap;
        }
        team.push(t);
        let mut jobs: Vec<_> = self.tasks.iter_mut().enumerate().filter(|x| team.contains(&x.0)).map(|(_, x)| (space(&self.procs, x.pid), &mut x.cpu, Trap::Slice)).collect();
        team.sort_unstable();
        let first = team.iter().position(|&i| i == t).unwrap_or(0);
        jobs.swap(0, first);
        m.together(&mut jobs);
        jobs.swap(0, first);
        let traps: Vec<Trap> = jobs.into_iter().map(|j| j.2).collect();
        let ns = (w.mono)() - da;
        for (&i, &trap) in team.iter().zip(&traps).filter(|x| *x.0 != t) {
            let x = &mut self.tasks[i];
            x.warm(trap, ns);
            x.trap = (trap != Trap::Slice).then_some((trap, x.cpu.regs));
            if let Some(p) = self.procs.get_mut(&x.pid) {
                p.ran += ns;
            }
        }
        self.tasks[t].warm(traps[first], ns);
        traps[first]
    }

    fn say(&mut self, pid: i32, what: &str) {
        let n = self.procs.get(&pid).map_or("", |p| &p.name);
        let (v, end) = if self.term.tty.is_some() { (&mut self.term.out, "\r\n") } else { (&mut self.err, "\n") };
        v.extend(format!("{n}: {what}{end}").into_bytes());
    }

    /// Errore del programma: al suo gestore, se ne ha uno pronto; altrimenti si chiude. Vero se è finito.
    fn fault(&mut self, t: usize, sig: u64, at: u64) -> bool {
        let x = &self.tasks[t];
        let (pid, rip, blocked) = (x.pid, x.cpu.regs[RIP], x.mask >> (sig - 1) & 1 != 0);
        if !blocked && self.procs.get(&pid).is_some_and(|p| p.actions.get(&sig).is_some_and(|a| a[0] > 1)) {
            return self.deliver(t, sig, 1, at);
        }
        #[cfg(feature = "trace")]
        if let Some(p) = self.procs.get_mut(&pid) {
            let (r, mut v) = (self.tasks[t].cpu.regs, Vec::new());
            for k in 0..400 {
                let Ok(x) = p.mem.u64(r[RSP] + k * 8) else { break };
                if p.mem.list().any(|(s, e, q)| (s..e).contains(&x) && q & X != 0) {
                    v.push(format!("{x:#x}"));
                }
            }
            self.err.extend(format!("PILA {}\n", v.join(" ")).into_bytes());
        }
        // Se c'è un padre, lo saprà da `wait`.
        if pid == self.root {
            self.say(pid, &format!("fermato dal segnale {sig} (istruzione {rip:#x}, indirizzo {at:#x})"));
        }
        self.kill(pid, sig as i32);
        true
    }

    /// Fine di un processo con lo stato come lo vede `wait`.
    fn end(&mut self, pid: i32, status: i32) {
        for t in self.tasks.iter().filter(|t| t.pid == pid && t.robust != 0).map(|t| (t.tid, t.robust)).collect::<Vec<_>>() {
            let _ = self.unlock(pid, t.0, t.1);
        }
        self.tasks.retain(|t| t.pid != pid);
        self.give_back(pid);
        let Some(p) = self.procs.get_mut(&pid) else { return };
        p.zombie = Some(status);
        if p.done.get() == 0 {
            p.done.set(1 << 32 | if status & 0x7f != 0 { 0xC000_0005 } else { status as u64 >> 8 & 0xff });
        }
        p.fds.clear();
        p.mem = Mem::default();
        self.twice = 0;
        self.screen.windows.retain(|w| w.pid != pid);
        if p.space != u32::MAX {
            self.gone.push(core::mem::replace(&mut p.space, u32::MAX));
        }
        let parent = p.parent;
        // Un programma con le finestre può aprirne un altro e andarsene: l'app è quello che resta. Su Linux vale solo per
        // chi non ha mai aperto una finestra (l'avviatore di VS Code): dopo, restano i servizi e l'app è finita.
        let avvia = status == 0 && self.way.last == 0;
        self.tops.retain(|&t| t != pid);
        let resta = self.tops.first().copied().or_else(|| self.procs.values().find(|q| self.screen.size.0 > 0 && q.zombie.is_none() && (q.win.is_some() || avvia && q.parent == pid)).map(|q| q.pid));
        if let Some(q) = resta.filter(|_| pid == self.root) {
            self.root = q;
        } else if pid == self.root {
            self.code = Some(if status & 0x7f != 0 { 128 + (status & 0x7f) } else { status >> 8 & 0xff });
        }
        // Gli orfani, e i figli di chi ignora SIGCHLD, non li aspetta nessuno.
        self.procs.values_mut().filter(|c| c.parent == pid).for_each(|c| c.parent = 1);
        let waited = self.procs.get(&parent).is_some_and(|q| q.zombie.is_none() && q.actions.get(&17).is_none_or(|a| a[0] != 1));
        if waited {
            self.post(parent, 17);
        } else if let Some(p) = self.procs.get_mut(&pid) {
            p.parent = 1;
        }
        self.procs.retain(|_, p| p.zombie.is_none() || p.parent != 1);
    }

    /// Il figlio di una `vfork` ha finito con la memoria del padre.
    fn give_back(&mut self, pid: i32) {
        let Some(p) = self.procs.get_mut(&pid) else { return };
        let Some(to) = p.vfork.take() else { return };
        if core::mem::take(&mut p.lent) {
            let (mem, space) = (core::mem::take(&mut p.mem), core::mem::replace(&mut p.space, u32::MAX));
            match self.procs.get_mut(&to).filter(|q| q.zombie.is_none()) {
                Some(q) => (q.mem, q.space) = (mem, space),
                None if space != u32::MAX => self.gone.push(space),
                None => {}
            }
        }
    }

    fn kill(&mut self, pid: i32, sig: i32) {
        self.end(pid, sig & 0x7f);
    }

    /// Segnale ai processi in primo piano.
    pub(crate) fn front(&mut self, fg: i32, sig: u64) {
        let v: Vec<i32> = self.procs.values().filter(|p| p.group == fg).map(|p| p.pid).collect();
        v.into_iter().for_each(|p| self.post(p, sig));
    }

    /// Quello che la persona scrive sulla tastiera.
    pub fn type_in(&mut self, b: &[u8]) {
        for c in b {
            for g in self.term.type_in(&[*c]) {
                // A capo dopo `^C`: qui sotto non c'è una shell Linux che lo faccia.
                self.term.out.extend(if self.term.tty.is_some() { &b"\r\n"[..] } else { b"" });
                self.front(self.term.fg, g);
            }
        }
    }

    /// La finestra ha cambiato misura.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        if self.term.tty.is_some_and(|t| t != (cols, rows)) {
            self.term.tty = Some((cols, rows));
            self.front(self.term.fg, 28);
        }
    }

    /// L'ingresso non è la tastiera ma `b`, già tutto scritto (`cat file | programma`).
    pub fn feed(&mut self, b: Vec<u8>) {
        let (r, w) = (Rc::new(()), Rc::new(()));
        let pipe = Rc::new(RefCell::new(Pipe { buf: b.into(), readers: Rc::downgrade(&r), writers: Rc::downgrade(&w), ..Default::default() }));
        let open = Open { obj: Obj::Pipe(Some(End(pipe, r)), None), pos: 0, flags: 0, list: Vec::new(), tries: 0 };
        if let Some(p) = self.procs.get_mut(&self.root) {
            p.fds[0] = Some(Fd { open: Rc::new(RefCell::new(open)), cloexec: false });
        }
    }

    /// Libera tutto.
    pub fn close(&mut self, m: &mut dyn Machine) {
        self.tasks.clear();
        self.gone.drain(..).for_each(|s| m.drop_space(s));
        for p in core::mem::take(&mut self.procs).into_values().filter(|p| p.space != u32::MAX) {
            m.drop_space(p.space);
        }
        self.cache.clear();
        // Un socket partito dentro a un altro può tenersi in vita da solo.
        self.flying.drain(..).filter_map(|p| p.upgrade()).for_each(|p| p.borrow_mut().fds.clear());
        (self.way, self.bus, self.pulse, self.xwm) = Default::default();
        self.code.get_or_insert(128 + 9);
    }

    /// Memoria vera in uso, in KB (pagine divise contate una volta per processo).
    pub fn ram_kb(&self) -> usize {
        self.pages() * 4
    }

    /// Cartella o file di `path` da `cwd`, seguendo i collegamenti (l'ultimo solo se `follow`).
    pub(crate) fn walk(w: &World, cwd: u64, path: &str, follow: bool, depth: u8) -> Result<u64, i64> {
        if depth > 16 {
            return Err(ELOOP);
        }
        if path.is_empty() {
            return Err(ENOENT);
        }
        let f = &*w.files;
        let mut at = if path.starts_with('/') { f.root() } else { cwd };
        let mut it = path.split('/').filter(|p| !p.is_empty() && *p != ".").peekable();
        while let Some(p) = it.next() {
            if f.stat(at).ok_or(ENOENT)?.what != What::Dir {
                return Err(ENOTDIR);
            }
            if p == ".." {
                at = f.parent(at);
                continue;
            }
            let i = f.child(at, p).ok_or(ENOENT)?;
            at = match f.link(i) {
                Some(to) if follow || it.peek().is_some() => Self::walk(w, at, &to, true, depth + 1)?,
                _ => i,
            };
        }
        if path.ends_with('/') && f.stat(at).ok_or(ENOENT)?.what != What::Dir {
            return Err(ENOTDIR);
        }
        Ok(at)
    }

    /// Pagine di un file in una zona. Quelle intere si dividono con gli altri processi.
    pub(crate) fn map_file(cache: &mut Cache, maps: &Maps, w: &World, mem: &mut Mem, at: u64, len: u64, file: u64, off: u64) -> Result<(), i64> {
        let size = if file == HMAC_ID { hmac(0) as u64 } else { w.files.stat(file).ok_or(EBADF)?.size };
        for k in 0..len.div_ceil(PAGE) {
            let o = off + k * PAGE;
            if o >= size {
                break;
            }
            // Un file che altri stanno scrivendo in memoria: il contenuto è lì.
            if let Some(p) = maps.get(&file).and_then(|z| z.page(o)) {
                mem.put(at + k * PAGE, Page::prova(&p).ok_or(ENOMEM)?)?;
                continue;
            }
            let p = match Some(file).filter(|&f| f != HMAC_ID).and_then(|f| w.files.page(f, o / PAGE)).filter(|_| o % PAGE == 0).or_else(|| cache.get(&(file, o / PAGE)).cloned()) {
                Some(p) => p,
                None if file == HMAC_ID => {
                    // Si scioglie un pezzo intero, e le sue pagine restano per le prossime volte.
                    let k = o / PIECE;
                    for (i, c) in piece(k).chunks(PAGE as usize).enumerate() {
                        let mut p = Page::zero();
                        if let Some(p) = Rc::get_mut(&mut p) {
                            p.0 .0.get_mut()[..c.len()].copy_from_slice(c);
                        }
                        cache.insert((file, k * PIECE / PAGE + i as u64), p);
                    }
                    cache.get(&(file, o / PAGE)).cloned().ok_or(EBADF)?
                }
                None => {
                    let mut p = Page::zero();
                    if let Some(p) = Rc::get_mut(&mut p) {
                        read(w, file, o, p.0 .0.get_mut());
                    }
                    cache.insert((file, o / PAGE), p.clone());
                    p
                }
            };
            mem.put(at + k * PAGE, p)?;
        }
        Ok(())
    }

    /// Legge da un file la pagina che manca ad `a`, con le sue vicine.
    fn fetch(cache: &mut Cache, maps: &Maps, w: &World, mem: &mut Mem, a: u64) {
        let a = a & !(PAGE - 1);
        let Some((f, off)) = mem.file(a).filter(|_| !win::image::Image::bring(w, mem, a)) else { return };
        // Le vicine sono quelle del suo pezzo del file (64 KB): il disco ne legge e ne scioglie uno intero, e uno solo.
        let da = a.saturating_sub(off % (16 * PAGE));
        for b in (da..).step_by(PAGE as usize).take(16) {
            if let Some((f, off)) = mem.file(b).filter(|x| *x == (f, off.wrapping_add(b).wrapping_sub(a))) {
                // Un file in comune: la pagina è la stessa per tutti quelli che lo tengono in memoria.
                if let Some((z, k)) = mem.zone(b) {
                    let p = z.born(k, || {
                        let mut p = Page::zero();
                        Rc::get_mut(&mut p).map(|p| w.files.read(f, k, p.0 .0.get_mut()));
                        p
                    });
                    let _ = mem.put(b, p);
                    continue;
                }
                // Dopo la fine del file ci sono zeri; se la memoria è finita, il guasto resta tale.
                if Self::map_file(cache, maps, w, mem, b, PAGE, f, off).is_ok() && mem.file(b).is_some() {
                    let _ = mem.put(b, Page::zero());
                }
            }
        }
    }

    /// Mette in memoria un ELF, dove vuole lui se è a indirizzo fisso; dà base, ingresso, intestazioni (indirizzo, quante) e interprete.
    fn elf(&mut self, w: &World, mem: &mut Mem, file: u64, near: u64) -> Result<Image, i64> {
        let mut h = [0u8; 64];
        let n = read(w, file, 0, &mut h);
        let le = |b: &[u8], o: usize, n: usize| b[o..o + n].iter().rev().fold(0u64, |a, &x| a << 8 | x as u64);
        // ELF64 x86-64, o ELF32 i386; tipo 2 a indirizzo fisso, 3 PIE o libreria.
        let small = h[4] == 1;
        let (cpu, step, phsize) = if small { (3, 32, 42) } else { (62, 56, 54) };
        if n < 64 || h[..4] != *b"\x7fELF" || !matches!(h[4..6], [1 | 2, 1]) || le(&h, 18, 2) != cpu || !matches!(le(&h, 16, 2), 2 | 3) || le(&h, phsize, 2) != step as u64 {
            return Err(ENOEXEC);
        }
        let (entry, phoff, phnum) = if small { (le(&h, 24, 4), le(&h, 28, 4), le(&h, 44, 2) as usize) } else { (le(&h, 24, 8), le(&h, 32, 8), le(&h, 56, 2) as usize) };
        let mut ph = alloc::vec![0u8; phnum * step];
        if read(w, file, phoff, &mut ph) != ph.len() {
            return Err(ENOEXEC);
        }
        // Tipo, permessi, dove nel file, dove in memoria, quanto nel file, quanto in memoria.
        let segs: Vec<[u64; 6]> = ph.chunks(step).map(|p| if small { [0, 24, 4, 8, 16, 20].map(|o| le(p, o, 4)) } else { [le(p, 0, 4), le(p, 4, 4), le(p, 8, 8), le(p, 16, 8), le(p, 32, 8), le(p, 40, 8)] }).collect();
        let load = || segs.iter().filter(|s| s[0] == 1 && s[5] > 0);
        let end = load().try_fold(0, |a: u64, s| Some(a.max(mem::up(s[3].checked_add(s[5])?)?))).filter(|&e| e > 0).ok_or(ENOEXEC)?;
        let base = if h[16] == 2 { 0 } else { mem.free(end, near)? };
        let mut head = 0;
        for &[_, fl, off, va, fs, ms] in load() {
            let prot = ((fl & 1) << 2 | (fl & 2) | (fl & 4) >> 2) as u8;
            let skew = va % PAGE;
            if off % PAGE != skew || fs > ms || off.checked_add(fs).is_none() {
                return Err(ENOEXEC);
            }
            let (at, len) = (base + va - skew, ms + skew);
            mem.map(at, len, prot | W)?;
            if prot & W == 0 && ms == fs {
                mem.back(at, file, off - skew);
            } else if fs > 0 {
                Self::map_file(&mut self.cache, &self.maps, w, mem, at, fs + skew, file, off - skew)?;
                // Dopo i byte del file, fino a fine pagina, ci sono zeri.
                let (z, e) = (base + va + fs, mem::up(base + va + fs).ok_or(ENOEXEC)?);
                if ms > fs && e > z {
                    mem.write(z, &alloc::vec![0; (e - z) as usize])?;
                }
            }
            mem.protect(at, len, prot)?;
            if (off..off.saturating_add(fs)).contains(&phoff) {
                head = base + va + (phoff - off);
            }
        }
        let interp = match segs.iter().find(|s| s[0] == 3) {
            Some(s) => {
                let mut b = alloc::vec![0; s[4].min(256) as usize];
                read(w, file, s[2], &mut b);
                Some(String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])).into_owned())
            }
            None => None,
        };
        let stack = segs.iter().find(|s| s[0] == 0x6474_E551).map(|s| s[1]);
        Ok(Image { base, end: base + end, entry: base.wrapping_add(entry), head, count: phnum as u64, interp, stack })
    }

    /// Il programma pronto a partire: memoria nuova, librerie, stack con argomenti e ambiente.
    pub(crate) fn load(&mut self, w: &mut World, cwd: u64, path: &str, args: Vec<Vec<u8>>, env: Vec<Vec<u8>>, depth: u8) -> Result<Loaded, i64> {
        let exe = Self::walk(w, cwd, path, true, 0)?;
        let st = w.files.stat(exe).ok_or(ENOENT)?;
        if st.what != What::File || !st.exec {
            return Err(EACCES);
        }
        let mut h = [0u8; 256];
        let n = w.files.read(exe, 0, &mut h);
        if h.starts_with(b"#!") {
            // Script: `#!interprete [argomento]`.
            let l = String::from_utf8_lossy(h[2..n].split(|&c| c == b'\n').next().unwrap_or(&[])).trim().to_string();
            let (i, a) = l.split_once([' ', '\t']).map_or((l.as_str(), ""), |(i, a)| (i, a.trim()));
            if depth > 3 || i.is_empty() {
                return Err(ENOEXEC);
            }
            let mut v: Vec<Vec<u8>> = alloc::vec![i.into()];
            if !a.is_empty() {
                v.push(a.into());
            }
            v.push(path.into());
            v.extend(args.into_iter().skip(1));
            return self.load(w, cwd, i, v, env, depth + 1);
        }
        if h.starts_with(b"MZ") {
            return self.load_pe(w, exe, path, args, env, None);
        }
        // Un programma del Mac lo mette in memoria il nostro `hmac`, che parte al suo posto e lo trova dal nome.
        let first = if is_mac(&h[..n]) { HMAC_ID } else { exe };
        let mut mem = Mem::default();
        // Posti a caso (ASLR): lo stack in alto, sotto le librerie, il programma più in basso con l'heap dopo.
        let mut gap = |bits: u32| ((w.random)() & ((1 << bits) - 1)) * PAGE;
        // A 32 bit tutto deve stare sotto i 4 GB: gli intervalli sono più corti.
        let small = !is_mac(&h[..n]) && h.starts_with(b"\x7fELF\x01");
        let (top, low, heap) = if small { (compat::GATE - gap(10), 0x5700_0000 + gap(12), gap(8)) } else { (mem::TOP - PAGE - gap(22), (1 << 39) + (1 << 37) + gap(24), gap(8)) };
        (mem.stack, mem.top, mem.max) = (top, top - STACK - (1 << 20), self.max_pages);
        if small {
            mem.shrink();
            mem.map(compat::GATE, PAGE, R | X)?;
            mem.poke(compat::GATE, &compat::GATE_CODE);
            // Un muro a cavallo dei 4 GB: niente cresce oltre.
            mem.map(compat::GATE + PAGE, 2 * PAGE, 0)?;
        }
        let img = self.elf(w, &mut mem, first, low)?;
        mem.loose = small && img.stack.is_none();
        mem.brk = (img.end + heap, img.end + heap);
        let (entry, base) = match &img.interp {
            Some(p) => {
                let f = Self::walk(w, cwd, p, true, 0)?;
                let near = mem.top;
                let i = self.elf(w, &mut mem, f, near)?;
                (i.entry, i.base)
            }
            None => (img.entry, 0),
        };
        if let Some(p) = self.vdso.as_ref().filter(|_| !small) {
            mem.vdso = mem.free(PAGE, mem.top)?;
            mem.map(mem.vdso, PAGE, R | X)?;
            mem.put(mem.vdso, p.clone())?;
        }
        if args.len() + env.len() > 4096 || args.iter().chain(&env).map(|x| x.len() + 1).sum::<usize>() > 1 << 20 {
            return Err(E2BIG);
        }
        mem.map(top - STACK, STACK, R | W | if small && img.stack.is_none_or(|f| f & 1 != 0) { X } else { 0 })?;
        let mut sp = top;
        let mut push = |mem: &mut Mem, b: &[u8]| -> Result<u64, i64> {
            sp -= b.len() as u64 + 1;
            mem.write(sp, b)?;
            Ok(sp)
        };
        let name = push(&mut mem, path.as_bytes())?;
        let plat = push(&mut mem, if small { b"i686" } else { b"x86_64" })?;
        let rnd = [(w.random)().to_le_bytes(), (w.random)().to_le_bytes()].concat();
        let rnd = push(&mut mem, &rnd)?;
        // Come Linux, di seguito e in salita da `argv[0]`: c'è chi ci riscrive sopra il suo nome (zygote) contando su questo.
        let mut envs = env.iter().rev().map(|e| push(&mut mem, e)).collect::<Result<Vec<_>, _>>()?;
        let mut argv = args.iter().rev().map(|e| push(&mut mem, e)).collect::<Result<Vec<_>, _>>()?;
        envs.reverse();
        argv.reverse();
        let mut v = alloc::vec![argv.len() as u64];
        v.extend(argv);
        v.push(0);
        v.extend(envs);
        v.push(0);
        // Vettore ausiliario: intestazioni, base dell'interprete, ingresso, identità, caso.
        for (k, x) in [(3, img.head), (4, if small { 32 } else { 56 }), (5, img.count), (6, PAGE), (7, base), (8, 0), (9, img.entry), (11, 1000), (12, 1000), (13, 1000), (14, 1000), (15, plat), (16, if small { CPU686 } else { 0 }), (17, 100), (23, 0), (25, rnd), (31, name), (33, mem.vdso), (0, 0)] {
            if !matches!(k, 16 | 33) || x != 0 {
                v.extend([k, x]);
            }
        }
        let long = mem.long();
        let sp = (sp - v.len() as u64 * long) & !15;
        mem.write(sp, &v.iter().flat_map(|x| x.to_le_bytes().into_iter().take(long as usize)).collect::<Vec<_>>())?;
        let name = path.rsplit('/').next().unwrap_or(path).into();
        let mut cpu = Cpu::new(entry, sp);
        cpu.regs[CS] = if small { CODE32 } else { 0 };
        Ok(Loaded { mem, cpu, exe, name, args, win: None })
    }
}

/// Caricatore e libreria di sistema dei programmi del Mac (`apps/hmac`): un programma Linux nostro, che non sta in nessun file. È compresso a
/// pezzi (`apps/build.sh`), così si scioglie solo quello che serve: quanto è lungo, dove comincia ogni pezzo, i pezzi in DEFLATE.
fn dati_hmac() -> &'static [u8] {
    haiku_sistema::grande!("../../apps/bin/hmac-x86_64.z")
}
const PIECE: u64 = 1 << 16;
fn hmac(i: usize) -> usize {
    dati_hmac().get(i * 4..i * 4 + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}
fn piece(k: u64) -> Vec<u8> {
    let mut b = alloc::vec![0; (hmac(0) as u64).saturating_sub(k * PIECE).min(PIECE) as usize];
    let n = dati_hmac().get(hmac(k as usize + 1)..hmac(k as usize + 2)).and_then(|z| haiku_office::inflate::inflate(z, &mut b));
    b.truncate(n.unwrap_or(0));
    b
}
const HMAC_ID: u64 = u64::MAX - 1;
fn read(w: &World, file: u64, off: u64, b: &mut [u8]) -> usize {
    if file == HMAC_ID { files::Source::read(&piece(off / PIECE), off % PIECE, b) } else { w.files.read(file, off, b) }
}
/// Un programma del Mac: Mach-O a 64 bit, solo o con più processori insieme (lo stesso inizio dei `.class` di Java, che però
/// lì hanno la versione, da 45 in su).
pub fn is_mac(b: &[u8]) -> bool {
    b.starts_with(b"\xCF\xFA\xED\xFE") || b.starts_with(b"\xCA\xFE\xBA") && matches!(b.get(3), Some(0xBE | 0xBF)) && matches!(b.get(4..8), Some([0, 0, 0, 1..=20]))
}

/// Stack del primo thread; le pagine nascono quando servono.
const STACK: u64 = 8 << 20;
/// Quello che i programmi a 32 bit leggono in `AT_HWCAP` (i bit di CPUID): fino a SSE2, che ogni processore a 64 bit ha.
const CPU686: u64 = 0x0783_FBFF;

struct Image {
    base: u64,
    end: u64,
    entry: u64,
    head: u64,
    count: u64,
    interp: Option<String>,
    /// I permessi che il programma vuole per la pila, se lo dice.
    stack: Option<u64>,
}

pub(crate) struct Loaded {
    mem: Mem,
    cpu: Cpu,
    exe: u64,
    name: String,
    args: Vec<Vec<u8>>,
    win: Option<Box<win::Win>>,
}

