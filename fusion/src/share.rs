//! Memoria dei programmi usata dalle schede senza copie sue (docs/fusion-memory.md, sezione 8): le
//! pagine restano dove il monolite le tiene, tra RAM, RAM compressa e disco, e una scheda le usa a
//! tratti. Così un lavoro può essere più grande della memoria della scheda, e anche della RAM.
//!
//! - Un **tratto** è un gruppo di pagine che un lavoro usa insieme (qualche riga di una matrice). Per il
//!   tempo di un lavoro sta fermo in RAM (`Pages::pin`) e la scheda lo guarda lì.
//! - Di ciò che si legge più spesso resta una copia nella memoria della scheda, finché c'è posto: da
//!   allora il tratto non passa più dal bus, e le sue pagine possono lasciare la RAM.
//! - Chi scalda di più prende il posto di chi è chiaramente più freddo, mai a parità: un giro che passa
//!   su tutto un modello tiene fissa la parte che ci sta, invece di rincorrersi.
//! - Ciò che cambia di continuo (i numeri in ingresso a ogni passo) si legge dalla RAM: una copia usata una
//!   volta sola non fa risparmiare niente, e toglierebbe il posto a chi resta.
//! - Al primo uso il calore viene da ciò che si è imparato nelle esecuzioni di prima
//!   (`Pages::learned`): le parti giuste salgono subito.
//!
//! La copia buona è sempre quella del monolite: chi scrive un tratto (una scheda, o la CPU che lo dice
//! con `changed`) fa buttare le copie. Se la scheda si ferma o si spegne non si perde niente.

use alloc::{collections::BTreeMap, vec::Vec};

use haiku_gpu::hal::{Cmd, Error, Gpu, Heap, Lines, Mem, Part, Pipe, Point, Span, Work};
use haiku_gpu::shape::{self, Uso};
use haiku_gpu::{Code, BUFS};

/// Byte di una pagina.
pub const PAGE: u64 = 4096;
/// Calore di un uso, e usi tra un dimezzamento e l'altro per ogni tratto conosciuto.
const USE: u32 = 16;
const ROUNDS: usize = 8;
/// Letture di fila senza che i dati cambino, prima di farne una copia.
const CALM: u8 = 4;

/// La memoria dei programmi, tenuta dal monolite.
pub trait Pages {
    /// Porta in RAM `n` pagine da `at` e le ferma: l'indirizzo dove si vedono di seguito. `Busy` se ce ne
    /// sono già ferme troppe, `NoSpace` se non ci staranno mai.
    fn pin(&mut self, at: u32, n: u32) -> Result<usize, Error>;
    /// La scheda ha finito. `cold`: ha una copia sua, quindi possono uscire dalla RAM per prime.
    fn unpin(&mut self, at: u32, n: u32, cold: bool);
    /// Un lavoro le ha usate, anche dalla copia.
    fn used(&mut self, at: u32, n: u32);
    /// Uso da parte delle schede nelle esecuzioni di prima, 64 = media; `None` se non si sa.
    fn learned(&self, at: u32) -> Option<u8>;
}

/// `pages` pagine da `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tile {
    pub at: u32,
    pub pages: u32,
}

impl Tile {
    fn bytes(self) -> u64 {
        self.pages as u64 * PAGE
    }
    fn overlaps(self, o: Tile) -> bool {
        (self.at as u64) < o.at as u64 + o.pages as u64 && (o.at as u64) < self.at as u64 + self.pages as u64
    }
}

/// Un programma e quali buffer scrive: lo dice il programma, non chi lo lancia.
#[derive(Clone, Copy, Debug)]
pub struct Prog {
    pub pipe: Pipe,
    writes: u16,
    bufs: usize,
}

impl Prog {
    pub fn new(gpu: &mut dyn Gpu, code: Code<'_>) -> Result<Prog, Error> {
        let writes = shape::uses(code).iter().enumerate().fold(0, |m, (i, u)| m | (matches!(u, Uso::Suo { .. } | Uso::Ovunque) as u16) << i);
        Ok(Prog { pipe: gpu.pipeline(code)?, writes, bufs: code.bufs() })
    }
}

/// Un lancio i cui buffer sono tratti interi.
#[derive(Clone, Copy, Debug)]
pub struct Launch<'a> {
    pub prog: &'a Prog,
    pub params: &'a [u32],
    pub tiles: &'a [Tile],
    pub first: u32,
    pub threads: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub jobs: u64,
    /// Byte letti dalla copia nella scheda, e byte passati dalla RAM.
    pub local: u64,
    pub ram: u64,
    /// Copie fatte e copie lasciate per fare posto.
    pub copies: u64,
    pub evicted: u64,
}

#[derive(Default)]
struct State {
    heat: u32,
    /// Letture ancora da aspettare prima di farne una copia: zero finché nessuno l'ha cambiato.
    calm: u8,
    /// La RAM ferma vista dalla scheda, e quanti lavori in volo la usano.
    view: Option<Mem>,
    users: u32,
    /// Uno di questi lavori ci scrive.
    wrote: bool,
    /// La copia nella scheda, e l'ultimo lavoro che la usa.
    copy: Option<Mem>,
    last: Option<Point>,
}

struct Flight {
    signal: Point,
    /// I tratti che guarda in RAM.
    views: Vec<Tile>,
}

/// I tratti che le schede conoscono. Sempre la stessa scheda (o lo stesso gruppo) da un `forget`
/// all'altro.
#[derive(Default)]
pub struct Share {
    tiles: BTreeMap<Tile, State>,
    flights: Vec<Flight>,
    /// Byte di memoria della scheda che si possono usare, e usati.
    room: u64,
    held: u64,
    uses: usize,
    stats: Stats,
}

impl Share {
    /// Memoria della scheda da usare per le copie: zero se la scheda lavora in RAM.
    pub fn set_room(&mut self, bytes: u64) {
        self.room = bytes;
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    /// Byte di copie nella scheda.
    pub fn held(&self) -> u64 {
        self.held
    }
    pub fn idle(&self) -> bool {
        self.flights.is_empty()
    }

    /// Lascia andare ciò che i lavori finiti usavano.
    pub fn collect(&mut self, gpu: &mut dyn Gpu, pages: &mut dyn Pages, lines: &Lines) {
        let mut i = 0;
        while i < self.flights.len() {
            if lines.reached(self.flights[i].signal) {
                let f = self.flights.swap_remove(i);
                f.views.into_iter().for_each(|t| self.leave(gpu, pages, t));
            } else {
                i += 1;
            }
        }
    }

    /// Un lavoro in meno guarda `t` in RAM; con l'ultimo, le pagine tornano libere di andarsene.
    fn leave(&mut self, gpu: &mut dyn Gpu, pages: &mut dyn Pages, t: Tile) {
        let Some(s) = self.tiles.get_mut(&t) else { return };
        s.users -= 1;
        if s.users == 0 {
            s.wrote = false;
            if let Some(v) = s.view.take() {
                // Di una scheda ferma se ne accorge chi la aspetta.
                let _ = gpu.free(v);
                pages.unpin(t.at, t.pages, s.copy.is_some());
            }
        }
    }

    /// Butta le copie che toccano `t`. `Busy` se un lavoro le sta usando.
    fn drop_copies(&mut self, gpu: &mut dyn Gpu, lines: &Lines, t: Tile) -> Result<(), Error> {
        let hit = |(o, s): &(&Tile, &mut State)| s.copy.is_some() && o.overlaps(t);
        if self.tiles.iter_mut().filter(hit).any(|(_, s)| s.last.is_some_and(|p| !lines.reached(p))) {
            return Err(Error::Busy);
        }
        for (o, s) in self.tiles.iter_mut().filter(hit) {
            if let Some(m) = s.copy.take() {
                self.held -= o.bytes();
                gpu.free(m)?;
            }
        }
        Ok(())
    }

    /// La CPU ha scritto in queste pagine, o sta per farlo: le copie non valgono più. `Busy` se un lavoro
    /// le usa ancora.
    pub fn changed(&mut self, gpu: &mut dyn Gpu, pages: &mut dyn Pages, lines: &Lines, t: Tile) -> Result<(), Error> {
        self.collect(gpu, pages, lines);
        if self.tiles.iter().any(|(o, s)| s.users > 0 && o.overlaps(t)) {
            return Err(Error::Busy);
        }
        self.drop_copies(gpu, lines, t)?;
        self.tiles.iter_mut().filter(|(o, _)| o.overlaps(t)).for_each(|(_, s)| s.calm = CALM);
        Ok(())
    }

    /// Le pagine tornano al sistema: di questi tratti non resta niente. Come `changed`.
    pub fn release(&mut self, gpu: &mut dyn Gpu, pages: &mut dyn Pages, lines: &Lines, t: Tile) -> Result<(), Error> {
        self.changed(gpu, pages, lines, t)?;
        self.tiles.retain(|o, _| !o.overlaps(t));
        Ok(())
    }

    /// La scheda si è fermata, si spegne o cambia: via tutto. I lavori in volo sono persi, e nessuna
    /// scheda deve più toccare la RAM.
    pub fn forget(&mut self, gpu: &mut dyn Gpu, pages: &mut dyn Pages) {
        for f in core::mem::take(&mut self.flights) {
            f.views.into_iter().for_each(|t| self.leave(gpu, pages, t));
        }
        for s in self.tiles.values_mut() {
            if let Some(m) = s.copy.take() {
                let _ = gpu.free(m);
            }
        }
        self.held = 0;
    }

    /// Posto per una copia di `bytes` byte di un tratto caldo `heat`, togliendo solo chi è chiaramente
    /// più freddo e che nessuno sta usando.
    fn admit(&mut self, gpu: &mut dyn Gpu, lines: &Lines, bytes: u64, heat: u32, job: &[Tile]) -> bool {
        if bytes > self.room {
            return false;
        }
        let (mut out, mut free) = (Vec::new(), self.room - self.held);
        if free < bytes {
            let mut cold: Vec<(u32, Tile)> = self
                .tiles
                .iter()
                .filter(|(t, s)| s.copy.is_some() && !job.contains(t) && s.last.is_none_or(|p| lines.reached(p)) && heat > s.heat + s.heat / 4 + 2 * USE)
                .map(|(t, s)| (s.heat, *t))
                .collect();
            cold.sort_unstable();
            for (_, t) in cold {
                if free >= bytes {
                    break;
                }
                free += t.bytes();
                out.push(t);
            }
        }
        if free < bytes {
            return false;
        }
        for t in out {
            if let Some(m) = self.tiles.get_mut(&t).and_then(|s| s.copy.take()) {
                self.held -= t.bytes();
                self.stats.evicted += 1;
                let _ = gpu.free(m);
            }
        }
        true
    }

    /// Accoda un lancio. `Busy`: riprovare dopo `Gpu::poll`; ogni altro errore vuol dire che niente è
    /// partito. I lavori mandati qui partono in ordine: chi legge ciò che un altro ha scritto lo trova.
    pub fn run(&mut self, gpu: &mut dyn Gpu, pages: &mut dyn Pages, lines: &Lines, l: &Launch<'_>, signal: Point) -> Result<(), Error> {
        self.collect(gpu, pages, lines);
        let n = l.tiles.len();
        if !(l.prog.bufs..=BUFS).contains(&n) || l.tiles.iter().any(|t| t.pages == 0 || t.at.checked_add(t.pages).is_none()) {
            return Err(Error::Range);
        }
        let writes = |t: Tile| l.tiles.iter().enumerate().any(|(i, o)| *o == t && l.prog.writes >> i & 1 != 0);
        for (i, &t) in l.tiles.iter().enumerate() {
            // Lo stesso tratto due volte va bene; due tratti diversi che si toccano no, se uno scrive.
            if l.tiles[..i].iter().any(|&o| o != t && o.overlaps(t) && (writes(o) || writes(t))) {
                return Err(Error::Range);
            }
            // Come sopra, ma con un lavoro in volo: basta aspettarlo.
            if self.tiles.iter().any(|(&o, s)| s.users > 0 && o != t && o.overlaps(t) && (s.wrote || writes(t))) {
                return Err(Error::Busy);
            }
        }
        for &t in l.tiles.iter().filter(|t| writes(**t)) {
            self.drop_copies(gpu, lines, t)?;
        }
        let mut uniq: Vec<Tile> = l.tiles.to_vec();
        uniq.sort_unstable();
        uniq.dedup();
        for &t in &uniq {
            // Mai visto: tanto calore quanto ne avrebbe se andasse come le altre volte.
            let s = self.tiles.entry(t).or_insert_with(|| State { heat: pages.learned(t.at).map_or(0, |l| l as u32 * ROUNDS as u32 * USE / 64), ..State::default() });
            s.heat = s.heat.saturating_add(USE);
        }
        self.age(uniq.len());

        let bufs: Vec<Span>;
        let (mut views, mut fresh, mut mems, mut cmds) = (Vec::new(), Vec::new(), BTreeMap::new(), Vec::new());
        // Ciò che un lavoro prima ha scritto è pronto per questo.
        cmds.push(Cmd::Barrier { after: Work::ALL, before: Work::ALL });
        let made = uniq.iter().try_for_each(|&t| {
            let write = writes(t);
            let s = self.tiles.get(&t).ok_or(Error::Handle)?;
            let (heat, copy, old, calm) = (s.heat, s.copy, s.view, s.calm == 0);
            if let Some(m) = copy {
                mems.insert(t, m);
                return Ok(());
            }
            let view = match old {
                Some(v) => v,
                None => {
                    let part = Part { addr: pages.pin(t.at, t.pages)?, len: t.bytes() as usize };
                    // SAFETY: pagine ferme fino a `unpin`, che viene dopo `free`.
                    unsafe { gpu.import(&[part]) }.inspect_err(|_| pages.unpin(t.at, t.pages, false))?
                }
            };
            let s = self.tiles.get_mut(&t).ok_or(Error::Handle)?;
            (s.view, s.users) = (Some(view), s.users + 1);
            views.push(t);
            mems.insert(t, view);
            if !write && calm && self.admit(gpu, lines, t.bytes(), heat, &uniq) {
                // Senza posto davvero (memoria a pezzi, altri che la usano) si legge dalla RAM.
                if let Ok(m) = gpu.alloc(t.bytes(), Heap::Local) {
                    let whole = |mem| Span { mem, off: 0, len: t.bytes() };
                    cmds.push(Cmd::Copy { src: whole(view), dst: whole(m) });
                    self.tiles.get_mut(&t).ok_or(Error::Handle)?.copy = Some(m);
                    self.held += t.bytes();
                    fresh.push(t);
                    mems.insert(t, m);
                }
            }
            Ok(())
        });
        let sent = match made {
            Err(e) => Err(e),
            Ok(()) => {
                if !fresh.is_empty() {
                    cmds.push(Cmd::Barrier { after: Work::ALL, before: Work::ALL });
                }
                bufs = l.tiles.iter().filter_map(|t| Some(Span { mem: *mems.get(t)?, off: 0, len: t.bytes() })).collect();
                cmds.push(Cmd::Dispatch { pipe: l.prog.pipe, params: l.params, bufs: &bufs, first: l.first, threads: l.threads });
                gpu.submit(0, &cmds, &[], signal)
            }
        };
        if let Err(e) = sent {
            for t in fresh {
                if let Some(m) = self.tiles.get_mut(&t).and_then(|s| s.copy.take()) {
                    self.held -= t.bytes();
                    let _ = gpu.free(m);
                }
            }
            views.into_iter().for_each(|t| self.leave(gpu, pages, t));
            return Err(e);
        }
        self.stats.jobs += 1;
        self.stats.copies += fresh.len() as u64;
        for &t in &uniq {
            pages.used(t.at, t.pages);
            let Some(s) = self.tiles.get_mut(&t) else { continue };
            s.wrote |= writes(t);
            s.calm = if writes(t) { CALM } else { s.calm.saturating_sub(1) };
            if s.copy.is_some() {
                s.last = Some(signal);
            }
            *(if views.contains(&t) { &mut self.stats.ram } else { &mut self.stats.local }) += t.bytes();
        }
        self.flights.push(Flight { signal, views });
        Ok(())
    }

    /// Conta l'uso recente: ogni tanto il calore si dimezza, e chi è freddo del tutto si dimentica.
    fn age(&mut self, n: usize) {
        self.uses += n;
        if self.uses >= ROUNDS * self.tiles.len() {
            self.uses = 0;
            self.tiles.retain(|_, s| {
                s.heat /= 2;
                s.heat > 0 || s.view.is_some() || s.copy.is_some()
            });
        }
    }
}
