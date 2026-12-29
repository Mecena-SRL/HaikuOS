//! Contratto tra il motore e i driver delle GPU (docs/gpu-driver.md). Ogni scheda, vera, virtuale
//! o di riferimento (`soft`), è un `Gpu`; lo è anche un gruppo di schede che lavorano insieme.
//!
//! Regole:
//! - Niente attese: `submit` accoda o risponde `Busy`. La fila la tiene il monolite.
//! - L'unica sincronia è la linea del tempo (`Lines`): numeri in RAM che crescono e basta, gli
//!   stessi per tutte le schede. Un invio parte quando i suoi punti sono arrivati e, finito,
//!   segnala il proprio. Un punto arrivato rende le scritture visibili a CPU e altre schede.
//! - Nella stessa coda gli invii partono in ordine e possono sovrapporsi: chi legge ciò che un
//!   altro comando ha scritto mette in mezzo un `Barrier`. I loro punti arrivano in ordine.
//! - Un errore di `submit` vuol dire che niente è partito; un invio troppo lungo dà `NoSpace`, e
//!   chi lo manda lo divide. Un errore di `poll` vuol dire che la scheda si è fermata: gli invii
//!   non ancora segnalati sono persi e li rifà il monolite.
//! - Fa eccezione `Program`: un programma è uscito dai suoi buffer (dove legge zero e non scrive)
//!   o girava senza fine. La scheda va avanti e il punto arriva lo stesso; `poll` lo dice una volta,
//!   se la scheda se ne accorge.
//! - Niente heap. I riferimenti hanno una generazione: uno scaduto dà `Handle`, mai la cosa di
//!   un altro.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::{shape::Uso, surface::Rect, Code, BUFS, PARAMS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Coda piena, o un punto da aspettare non è ancora arrivato: riprovare dopo `poll`.
    Busy,
    /// Memoria o tabelle piene.
    NoSpace,
    /// Riferimento scaduto.
    Handle,
    /// Fuori dalla memoria, o non allineato a 4 byte.
    Range,
    Unsupported,
    Program(crate::Error),
    /// La scheda non risponde più.
    Lost,
}

/// Riferimento a qualcosa che sta nel driver: posto e generazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id(u32);

/// Memoria di una scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mem(pub Id);

/// Programma tradotto per una scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipe(pub Id);

/// Tabella fissa con riferimenti a generazione, per le memorie e i programmi dei driver.
pub struct Slab<T, const N: usize>([(u16, Option<T>); N]);

impl<T, const N: usize> Default for Slab<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> Slab<T, N> {
    pub const fn new() -> Self {
        Slab([const { (1, None) }; N])
    }

    pub fn add(&mut self, t: T) -> Result<Id, Error> {
        let i = self.0.iter().position(|s| s.1.is_none()).ok_or(Error::NoSpace)?;
        self.0[i].1 = Some(t);
        Ok(Id(i as u32 | (self.0[i].0 as u32) << 16))
    }

    pub fn get(&self, id: Id) -> Result<&T, Error> {
        match self.0.get(id.0 as usize & 0xffff) {
            Some((g, Some(t))) if *g as u32 == id.0 >> 16 => Ok(t),
            _ => Err(Error::Handle),
        }
    }

    pub fn get_mut(&mut self, id: Id) -> Result<&mut T, Error> {
        match self.0.get_mut(id.0 as usize & 0xffff) {
            Some((g, Some(t))) if *g as u32 == id.0 >> 16 => Ok(t),
            _ => Err(Error::Handle),
        }
    }

    pub fn take(&mut self, id: Id) -> Result<T, Error> {
        self.get(id)?;
        let s = &mut self.0[id.0 as usize & 0xffff];
        s.0 = s.0.checked_add(1).unwrap_or(1);
        s.1.take().ok_or(Error::Handle)
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.0.iter().filter_map(|s| s.1.as_ref())
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut().filter_map(|s| s.1.as_mut())
    }
}

/// Spazio di indirizzi (VRAM, indirizzi virtuali di una scheda): prima zona libera che basta.
pub struct Space<const N: usize> {
    /// Zone usate (inizio, lunghezza), in ordine.
    used: [(u64, u64); N],
    n: usize,
    size: u64,
}

impl<const N: usize> Space<N> {
    pub const fn new(size: u64) -> Self {
        Space { used: [(0, 0); N], n: 0, size }
    }

    pub fn alloc(&mut self, len: u64, align: u64) -> Option<u64> {
        let (mut at, mut i) = (0u64, 0);
        while i < self.n && at.checked_add(len)? > self.used[i].0 {
            at = (self.used[i].0 + self.used[i].1).next_multiple_of(align);
            i += 1;
        }
        if len == 0 || self.n == N || at.checked_add(len)? > self.size {
            return None;
        }
        self.used.copy_within(i..self.n, i + 1);
        self.used[i] = (at, len);
        self.n += 1;
        Some(at)
    }

    pub fn free(&mut self, at: u64) {
        if let Ok(i) = self.used[..self.n].binary_search_by_key(&at, |z| z.0) {
            self.used.copy_within(i + 1..self.n, i);
            self.n -= 1;
        }
    }

    pub fn used(&self) -> u64 {
        self.used[..self.n].iter().map(|z| z.1).sum()
    }
}

/// Linee del tempo disponibili nel sistema.
pub const LINES: usize = 64;

/// Un istante di una linea: arrivato quando la linea vale almeno `value`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub line: u8,
    pub value: u64,
}

/// Le linee del tempo, in RAM. Le scrivono la CPU e le schede (`cell` dà l'indirizzo).
pub struct Lines([AtomicU64; LINES]);

impl Default for Lines {
    fn default() -> Self {
        Self::new()
    }
}

impl Lines {
    pub const fn new() -> Lines {
        Lines([const { AtomicU64::new(0) }; LINES])
    }

    pub fn cell(&self, line: u8) -> &AtomicU64 {
        &self.0[line as usize % LINES]
    }

    pub fn signal(&self, p: Point) {
        self.cell(p.line).fetch_max(p.value, Ordering::Release);
    }

    pub fn reached(&self, p: Point) -> bool {
        self.cell(p.line).load(Ordering::Acquire) >= p.value
    }

    pub fn all(&self, w: &[Point]) -> bool {
        w.iter().all(|&p| self.reached(p))
    }

    /// Il punto dopo l'ultimo arrivato: una linea ripresa da un altro non torna mai indietro.
    pub fn next(&self, line: u8) -> Point {
        Point { line, value: self.cell(line).load(Ordering::Acquire) + 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Cpu,
    /// GPU di una macchina virtuale.
    Virtual,
    /// Nello stesso chip della CPU: usa la RAM.
    Integrated,
    /// Con memoria propria, sul bus.
    Discrete,
}

/// Lingua macchina in cui il driver traduce i programmi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isa {
    /// Interprete o codice della CPU.
    Cpu,
    /// Testo TGSI per virgl.
    Tgsi,
    /// NVIDIA Maxwell e Pascal.
    Sm50,
    /// NVIDIA dalle Turing in poi.
    Sm70,
    /// Intel dall'8ª all'11ª generazione.
    Eu,
    /// AMD GCN, dalle Radeon HD 7000 alle Vega.
    Gcn,
    /// AMD RDNA 1 e 2.
    Rdna,
    /// Qualcomm Adreno 3xx.
    Ir3,
    /// Più schede insieme, ognuna con la sua.
    Mixed,
}

/// Tipi di lavoro: ciò che una coda sa fare, e le fasi di una barriera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work(pub u8);

impl Work {
    pub const COPY: Work = Work(1);
    pub const COMPUTE: Work = Work(2);
    pub const DRAW: Work = Work(4);
    pub const VIDEO: Work = Work(8);
    pub const ALL: Work = Work(15);

    pub const fn or(self, o: Work) -> Work {
        Work(self.0 | o.0)
    }
    pub const fn has(self, o: Work) -> bool {
        self.0 & o.0 == o.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Jpeg,
    Mpeg2,
    Mpeg4,
    Vc1,
    H264,
    H265,
    H266,
    Vp8,
    Vp9,
    Av1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chroma {
    C420,
    C422,
    C444,
}

/// Un formato che il motore video sa leggere (o scrivere, con `encode`). Bit e croma dicono il
/// profilo; `w`×`h` è la misura massima.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Video {
    pub codec: Codec,
    pub encode: bool,
    pub bits: u8,
    pub chroma: Chroma,
    pub w: u16,
    pub h: u16,
}

/// Ciò che la scheda dichiara. Le velocità non stanno qui: si misurano.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub name: &'static str,
    pub class: Class,
    pub isa: Isa,
    /// Unità di calcolo (SM, CU, EU, core).
    pub units: u16,
    /// Byte di memoria propria; 0 = usa la RAM, e allora `Heap::Local` è come `Heap::Shared`.
    pub local: u64,
    /// Byte di RAM che può vedere.
    pub shared: u64,
    /// Una voce per coda.
    pub queues: &'static [Work],
    /// Sa aspettare un punto da sola: `submit` accetta anche punti non ancora arrivati.
    pub waits: bool,
    /// Picosecondi per ogni tic di `Timestamp`; 0 = niente orologio.
    pub tick_ps: u32,
    pub video: &'static [Video],
}

/// Uno schermo attaccato alla scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heap {
    /// La memoria più veloce per la scheda. La CPU ci arriva con una copia (o con `map`, se c'è).
    Local,
    /// RAM vista da CPU e scheda.
    Shared,
}

/// Pezzo di RAM del monolite da mostrare a una scheda: indirizzo (nel kernel fisico e virtuale
/// coincidono) e byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub addr: usize,
    pub len: usize,
}

/// `len` byte di una memoria da `off`; inizio e lunghezza multipli di 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub mem: Mem,
    pub off: u64,
    pub len: u64,
}

impl Span {
    pub fn end(&self) -> u64 {
        self.off + self.len
    }
    pub fn overlaps(&self, o: &Span) -> bool {
        self.mem == o.mem && self.off < o.end() && o.off < self.end()
    }
}

/// I buffer di un lancio cominciano a un multiplo di questi byte (il massimo chiesto da Vulkan).
pub const ALIGN: u64 = 256;

#[derive(Clone, Copy, Debug)]
pub enum Cmd<'a> {
    /// Stessa lunghezza da una parte e dall'altra; i due tratti non si toccano.
    Copy { src: Span, dst: Span },
    /// Riempie con una parola a 32 bit.
    Fill { dst: Span, value: u32 },
    /// `rows` righe di `line` byte; `sp` e `dp` sono i passi tra una riga e l'altra.
    CopyRect { src: Span, sp: u32, dst: Span, dp: u32, line: u32, rows: u32 },
    /// I fili `first .. first + threads`, arrotondati al blocco. `first` è multiplo del blocco:
    /// dividere un lancio tra due schede vuol dire farne due.
    Dispatch { pipe: Pipe, params: &'a [u32], bufs: &'a [Span], first: u32, threads: u32 },
    /// Come `Dispatch` dal filo 0, ma quanti blocchi lanciare lo dice `count`, letto quando il lancio
    /// comincia: tre parole (blocchi, 1, 1) a un multiplo di 32 byte, come le vogliono le schede.
    /// Chi le scrive non supera mai `threads`, perché le schede non lo controllano; il programma ha
    /// blocchi di 64 fili o di una potenza di due più grande, e si ferma da sé oltre quel numero:
    /// chi non sa leggerlo li lancia tutti ([`Cmd::plain`]).
    DispatchUpTo { pipe: Pipe, params: &'a [u32], bufs: &'a [Span], threads: u32, count: Span },
    /// Ciò che hanno scritto i lavori `after` è pronto prima che comincino i lavori `before`.
    Barrier { after: Work, before: Work },
    /// Scrive l'orologio della scheda (64 bit, a un multiplo di 8 byte) quando i comandi prima sono
    /// finiti.
    Timestamp { dst: Span },
    /// Porta il rettangolo `rect` di un'immagine a 32 bit (B, G, R, X) su uno schermo. L'immagine
    /// resta in uso finché non è arrivato il punto di un `Present` successivo.
    Present { screen: u8, src: Span, pitch: u32, rect: Rect },
}

impl Code<'_> {
    /// Buffer che il lancio deve avere: il più alto che il programma tocca, più uno.
    pub fn bufs(&self) -> usize {
        self.ops().iter().filter_map(|o| if let Some(crate::Mem::Buf(b)) = o.mem() { Some(b as usize + 1) } else { None }).max().unwrap_or(0)
    }
}

impl Uso {
    /// I fili `first .. first + threads` stanno ognuno nel suo tratto, uno dopo l'altro.
    pub fn apart(self, first: u32, threads: u64) -> bool {
        matches!(self, Uso::Suo { passo } if passo % 4 == 0 && (first as u64 + threads) * passo as u64 <= 1 << 32)
    }

    /// Quali dei `len` byte di un buffer toccano i fili `first .. first + threads`: da, a.
    pub fn range(self, first: u32, threads: u64, len: u64) -> (u64, u64) {
        match self {
            Uso::Nessuno => (0, 0),
            Uso::Suo { passo } if self.apart(first, threads) => {
                let at = |t: u64| (t * passo as u64).min(len);
                (at(first as u64), at(first as u64 + threads))
            }
            _ => (0, len),
        }
    }
}

/// Byte presi da `rows` righe di `line` byte, una ogni `pitch`.
pub fn rows_len(pitch: u32, line: u32, rows: u32) -> u64 {
    if rows == 0 || line == 0 { 0 } else { (rows - 1) as u64 * pitch as u64 + line as u64 }
}

impl<'a> Cmd<'a> {
    /// Per chi non sa leggere da una memoria quanti blocchi lanciare.
    pub fn plain(self) -> Cmd<'a> {
        match self {
            Cmd::DispatchUpTo { pipe, params, bufs, threads, .. } => Cmd::Dispatch { pipe, params, bufs, first: 0, threads },
            c => c,
        }
    }

    /// I controlli uguali per tutte le schede. `len` dà i byte di una memoria; `prog` i fili per
    /// blocco di un programma e quanti buffer vuole. Se non ci sono, `Handle`.
    pub fn check(&self, len: impl Fn(Mem) -> Result<u64, Error>, prog: impl Fn(Pipe) -> Result<(u32, usize), Error>) -> Result<(), Error> {
        let span = |s: Span| match s.off.checked_add(s.len) {
            Some(end) if (s.off | s.len) % 4 == 0 && end <= len(s.mem)? => Ok(()),
            _ => len(s.mem).and(Err(Error::Range)),
        };
        let ok = match *self {
            Cmd::Copy { src, dst } => {
                span(src).and(span(dst))?;
                src.len == dst.len && !src.overlaps(&dst)
            }
            Cmd::Fill { dst, .. } => {
                span(dst)?;
                true
            }
            Cmd::CopyRect { src, sp, dst, dp, line, rows } => {
                span(src).and(span(dst))?;
                (sp | dp | line) % 4 == 0 && rows_len(sp, line, rows) <= src.len && rows_len(dp, line, rows) <= dst.len
            }
            Cmd::Dispatch { pipe, params, bufs, .. } | Cmd::DispatchUpTo { pipe, params, bufs, .. } => {
                bufs.iter().try_for_each(|b| span(*b))?;
                let (block, need) = prog(pipe)?;
                let threads = match *self {
                    Cmd::DispatchUpTo { count, .. } => {
                        span(count)?;
                        count.len == 12 && count.off % 32 == 0 && block >= 64 && block.is_power_of_two()
                    }
                    Cmd::Dispatch { first, .. } => first % block == 0,
                    _ => true,
                };
                threads && (need..=BUFS).contains(&bufs.len()) && params.len() <= PARAMS && bufs.iter().all(|b| b.off % ALIGN == 0)
            }
            Cmd::Barrier { .. } => true,
            Cmd::Timestamp { dst } => {
                span(dst)?;
                dst.len == 8 && dst.off % 8 == 0
            }
            Cmd::Present { src, pitch, rect, .. } => {
                span(src)?;
                let line = (rect.x as u32 + rect.w as u32) * 4;
                pitch % 4 == 0 && line <= pitch && rows_len(pitch, line, rect.y as u32 + rect.h as u32) <= src.len
            }
        };
        if ok { Ok(()) } else { Err(Error::Range) }
    }
}

pub trait Gpu {
    fn info(&self) -> &Info;

    fn screens(&self) -> &[Screen] {
        &[]
    }

    /// Memoria nuova, a zero: mai i resti di un'altra app.
    fn alloc(&mut self, bytes: u64, heap: Heap) -> Result<Mem, Error>;

    /// RAM del monolite vista dalla scheda, senza copie: finestre, fotogrammi, dati di un'altra
    /// scheda.
    ///
    /// # Safety
    /// I pezzi restano validi e di nessun altro uso fino a `free`.
    unsafe fn import(&mut self, parts: &[Part]) -> Result<Mem, Error>;

    /// Da chiamare quando è arrivato il punto dell'ultimo invio che la usa.
    fn free(&mut self, m: Mem) -> Result<(), Error>;

    /// La memoria vista dalla CPU, se si può. Sempre per `Heap::Shared`.
    fn map(&mut self, m: Mem) -> Option<&mut [u8]>;

    /// Traduce un programma nella lingua della scheda.
    fn pipeline(&mut self, code: Code<'_>) -> Result<Pipe, Error>;

    fn drop_pipeline(&mut self, p: Pipe) -> Result<(), Error>;

    fn submit(&mut self, queue: usize, cmds: &[Cmd<'_>], wait: &[Point], signal: Point) -> Result<(), Error>;

    /// Guarda che cosa è finito e segnala i punti che la scheda non segnala da sola.
    fn poll(&mut self) -> Result<(), Error>;

    /// Il computer va a dormire (S3): la scheda finisce ciò che ha cominciato, poi dimenticherà tutto tranne la
    /// RAM.
    fn sleep(&mut self) {}

    /// È sveglio: la scheda riparte con tutto ciò che sapeva, o è persa.
    fn wake(&mut self) -> Result<(), Error> {
        Err(Error::Lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riferimenti_scaduti() {
        let mut s = Slab::<u32, 2>::new();
        let a = s.add(10).unwrap();
        s.add(20).unwrap();
        assert_eq!(s.add(30), Err(Error::NoSpace));
        assert_eq!(s.take(a), Ok(10));
        let c = s.add(40).unwrap(); // stesso posto, altra generazione
        assert_eq!(s.get(a), Err(Error::Handle));
        assert_eq!(s.take(a), Err(Error::Handle));
        assert_eq!(s.get(c), Ok(&40));
        assert_eq!(s.iter().sum::<u32>(), 60);
    }

    #[test]
    fn spazio_e_buchi() {
        let mut s = Space::<4>::new(1000);
        let a = s.alloc(100, 64).unwrap();
        let b = s.alloc(100, 64).unwrap();
        let c = s.alloc(100, 64).unwrap();
        assert_eq!([a, b, c], [0, 128, 256]);
        s.free(b);
        assert_eq!(s.alloc(129, 64), Some(384)); // il buco è di 128
        assert_eq!(s.alloc(128, 64), Some(128));
        assert_eq!(s.used(), 457);
        assert_eq!(s.alloc(1, 64), None); // tabella piena
        s.free(384);
        assert_eq!(s.alloc(700, 64), None);
        assert_eq!(s.alloc(0, 64), None);
        assert_eq!(s.alloc(u64::MAX, 64), None);
    }

    #[test]
    fn linea_del_tempo() {
        let l = Lines::new();
        let p = l.next(3);
        assert!(!l.reached(p) && l.all(&[]));
        l.signal(Point { line: 3, value: 5 });
        l.signal(p); // non torna indietro
        assert!(l.reached(Point { line: 3, value: 5 }) && l.next(3).value == 6);
        assert!(!l.all(&[p, Point { line: 4, value: 1 }]));
    }
}
