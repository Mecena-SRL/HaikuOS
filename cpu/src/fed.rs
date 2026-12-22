//! Federazione dei microkernel CPU, nel monolite. Con più processori (due socket, o più cluster
//! con ISA o NUMA diversi) ogni pacchetto ha il suo microkernel (`pkg::CpuMk`) dietro un canale
//! `mk`; la federazione li vede come una sola CPU con la somma delle risorse e decide:
//!
//! 1. **Dove va un lavoro** (`place`): solo sui pacchetti con le istruzioni che il lavoro usa; vicino
//!    alla sua memoria (distanza NUMA della SLIT); con gli altri lavori del suo gruppo (stessa cache);
//!    a carico leggero si **raccoglie** su un pacchetto e lascia l'altro a riposo profondo, a carico
//!    alto si **distribuisce** sul pacchetto più libero.
//! 2. **Bilanciamento** (`balance`): se un pacchetto supera l'altro di `GAP` punti per due giri di
//!    fila, sposta un lavoro (uno solo per giro, e solo se lo squilibrio cala: niente ping-pong). Prima
//!    i lavori "ospiti" (memoria sull'altro nodo), che così tornano a casa (come i bucket "foreign" di XNU).
//! 3. **Guasti** (`check`): un pacchetto che non risponde (canale fermo dal supervisore, `DEAD`) perde
//!    i suoi lavori, che ripartono sugli altri pacchetti. Anche i core spenti uno per uno (`EVICT`).
//!    Un pacchetto ripartito torna con `rejoin`, un core con `online`.
//!
//! Chi chiama questi passi mentre le app girano è `run::Organizer`.
//!
//! Il monolite resta l'unico che decide le quote (`ledger`): la federazione gli dà l'uso in thread
//! (`usage`) come per ogni altro microkernel.

#![allow(clippy::needless_range_loop)] // `links[i]` e `self.pkgs[i]` vanno di pari passo.

use crate::pkg::{self, Hello, Load, Task, Work, ANY_NODE};

/// Un canale verso un microkernel di pacchetto. Lo implementa `haiku_mk::chan::Chan`.
pub trait Link {
    fn call(&mut self, code: u8, arg: u64, input: &[u8], out: &mut [u8]) -> Result<usize, u32>;
    fn poll(&mut self, out: &mut [u8]) -> Option<usize>;
    fn stopped(&self) -> bool;
    /// Solo per le prove: il microkernel smette di rispondere (guasto simulato).
    fn kill(&mut self) {}
    /// Fa ripartire il microkernel da capo dopo un guasto. Falso se non si può.
    fn restart(&mut self) -> bool {
        false
    }
}

impl<const S: usize, const N: usize> Link for haiku_mk::chan::Chan<pkg::CpuMk, S, N> {
    fn call(&mut self, code: u8, arg: u64, input: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        haiku_mk::chan::Chan::call(self, code, arg, input, out)
    }
    fn poll(&mut self, out: &mut [u8]) -> Option<usize> {
        haiku_mk::chan::Chan::poll(self, out)
    }
    fn stopped(&self) -> bool {
        haiku_mk::chan::Chan::stopped(self)
    }
    fn kill(&mut self) {
        self.dev.fail();
    }
    fn restart(&mut self) -> bool {
        self.dev.restart();
        haiku_mk::chan::Chan::restart(self);
        true
    }
}

pub const MAX_PKG: usize = 8;
pub const MAX_TASKS: usize = 128;
/// Squilibrio (punti percentuali di occupazione) oltre il quale si sposta un lavoro.
pub const GAP: u32 = 25;
/// Sotto questa occupazione totale si raccoglie il lavoro su meno pacchetti.
pub const LIGHT: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FedError {
    /// Nessun pacchetto ha posto (il monolite mette il lavoro in coda).
    Busy,
    /// Nessun pacchetto ha le istruzioni richieste.
    NoIsa,
    NoTask,
    Dup,
}

#[derive(Clone, Copy, Debug, Default)]
struct Pkg {
    hello: Hello,
    load: Load,
    alive: bool,
}

/// Vista unica di tutti i pacchetti.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Summary {
    pub packages: u8,
    pub alive: u8,
    pub logical: u16,
    pub physical: u16,
    pub perf: u16,
    pub eff: u16,
    pub capacity: u32,
    pub used: u32,
    pub tasks: u16,
    pub asleep: u8,
    /// Impronta delle istruzioni comuni a tutti i pacchetti vivi (0 se differiscono).
    pub common_isa: u32,
}

pub struct Federation {
    pkgs: [Pkg; MAX_PKG],
    n: usize,
    tasks: [Option<(Task, u8, u16)>; MAX_TASKS],
    dist: [[u8; MAX_PKG]; MAX_PKG],
    streak: u8,
    /// Lavori rimasti senza posto (guasto o core spenti con la macchina piena): ripartono da `check`.
    pending: [Option<Task>; 16],
    pub migrations: u32,
    pub evacuated: u32,
}

impl Default for Federation {
    fn default() -> Self {
        Self::new()
    }
}

impl Federation {
    pub const fn new() -> Self {
        Federation { pkgs: [Pkg { hello: Hello { package: 0, node: 0, logical: 0, physical: 0, perf: 0, eff: 0, capacity: 0, isa_fp: 0 }, load: Load { capacity: 0, used: 0, free: 0, tasks: 0, parked: 0, asleep: false }, alive: false }; MAX_PKG], n: 0, tasks: [None; MAX_TASKS], dist: [[0; MAX_PKG]; MAX_PKG], streak: 0, pending: [None; 16], migrations: 0, evacuated: 0 }
    }

    /// Saluta ogni pacchetto (`HELLO`): quelli che rispondono entrano nella federazione.
    /// Restituisce quanti hanno risposto.
    pub fn join<L: Link>(&mut self, links: &mut [L]) -> usize {
        self.n = links.len().min(MAX_PKG);
        let mut ok = 0;
        for i in 0..self.n {
            let mut b = [0u8; pkg::MSG];
            let h = links[i].call(pkg::HELLO, 0, &[], &mut b).ok().and_then(|n| Hello::decode(&b[..n]));
            self.pkgs[i] = Pkg { hello: h.unwrap_or_default(), load: Load::default(), alive: h.is_some() };
            ok += h.is_some() as usize;
        }
        self.refresh(links);
        ok
    }

    /// Distanza NUMA tra i nodi di due pacchetti (10 = stesso nodo).
    pub fn set_distance(&mut self, node_a: u8, node_b: u8, d: u8) {
        self.dist[node_a as usize % MAX_PKG][node_b as usize % MAX_PKG] = d;
    }

    fn distance(&self, a: u8, b: u8) -> u32 {
        match self.dist[a as usize % MAX_PKG][b as usize % MAX_PKG] {
            0 if a == b => 10,
            0 => 20,
            d => d as u32,
        }
    }

    pub fn hello(&self, p: usize) -> Option<Hello> {
        (p < self.n && self.pkgs[p].alive).then(|| self.pkgs[p].hello)
    }

    pub fn alive(&self, p: usize) -> bool {
        p < self.n && self.pkgs[p].alive
    }

    fn refresh<L: Link>(&mut self, links: &mut [L]) {
        for i in 0..self.n {
            if !self.pkgs[i].alive {
                continue;
            }
            let mut b = [0u8; pkg::MSG];
            match links[i].call(pkg::LOAD, 0, &[], &mut b) {
                Ok(n) => {
                    if let Some(l) = Load::decode(&b[..n]) {
                        self.pkgs[i].load = l;
                    }
                }
                Err(_) => self.pkgs[i].alive = false,
            }
        }
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary { packages: self.n as u8, ..Summary::default() };
        let mut first = true;
        for p in self.pkgs[..self.n].iter().filter(|p| p.alive) {
            s.alive += 1;
            s.logical += p.hello.logical as u16;
            s.physical += p.hello.physical as u16;
            s.perf += p.hello.perf as u16;
            s.eff += p.hello.eff as u16;
            s.capacity += p.load.capacity;
            s.used += p.load.used;
            s.tasks += p.load.tasks as u16;
            s.asleep += p.load.asleep as u8;
            if first {
                s.common_isa = p.hello.isa_fp;
                first = false;
            } else if s.common_isa != p.hello.isa_fp {
                s.common_isa = 0;
            }
        }
        s
    }

    /// Thread hardware in uso, arrotondati per eccesso, per `proto::Msg::Usage` verso il registro.
    pub fn usage(&self) -> u16 {
        self.summary().used.div_ceil(1000) as u16
    }

    fn total_pct(&self) -> u32 {
        let s = self.summary();
        (s.used * 100).checked_div(s.capacity).unwrap_or(100)
    }

    fn group_on(&self, group: u16, p: usize) -> bool {
        group != 0 && self.tasks.iter().flatten().any(|(t, k, _)| t.group == group && *k as usize == p)
    }

    /// Pacchetti candidati per `t`, dal migliore. `skip` = pacchetto da escludere.
    fn rank(&self, t: &Task, skip: Option<usize>) -> ([u8; MAX_PKG], usize, bool) {
        let light = self.total_pct() < LIGHT;
        let mut c = [(u32::MAX, 0u8); MAX_PKG];
        let mut k = 0;
        let mut isa = false;
        for i in 0..self.n {
            let p = &self.pkgs[i];
            if !p.alive || Some(i) == skip {
                continue;
            }
            if t.need != 0 && t.need != p.hello.isa_fp {
                continue;
            }
            isa = true;
            if p.load.free < t.load as u32 && !p.load.asleep {
                continue;
            }
            let mut cost = 1000u32;
            if t.node != ANY_NODE {
                cost += (self.distance(t.node, p.hello.node) - 10) * 20;
            }
            let in_group = self.group_on(t.group, i);
            // Thread che riempiono un core: il gruppo conta solo a parità di carico, altrimenti il
            // bilanciamento li rispargerebbe subito dopo.
            let (near, far) = if t.work == Work::Whole { (40, 30) } else { (150, 100) };
            if in_group {
                cost -= near;
            } else if t.group != 0 && (0..self.n).any(|j| self.group_on(t.group, j)) {
                cost += far;
            }
            let after = ((p.load.used + t.load as u32) * 100).checked_div(p.load.capacity).unwrap_or(100);
            // Raccogli solo i lavori leggeri e finché il pacchetto resta sotto il 70%: un pacchetto vuoto
            // o a riposo si sveglia solo se serve. I lavori pesanti si distribuiscono sempre (core interi,
            // più cache e banda di memoria: due socket rendono il doppio).
            if light && !t.work.is_heavy() && after <= 70 {
                if p.load.tasks == 0 || p.load.asleep {
                    cost += 300;
                }
                cost += after;
            } else {
                cost += after * 5;
            }
            // Core fisici già tutti presi: qui un lavoro pesante finirebbe su un fratello SMT, meglio
            // un core intero su un altro processore.
            if t.work.is_heavy() && p.load.tasks >= p.hello.physical {
                cost += 300;
            }
            c[k] = (cost, i as u8);
            k += 1;
        }
        c[..k].sort_unstable();
        let mut out = [0u8; MAX_PKG];
        for (o, x) in out.iter_mut().zip(c[..k].iter()) {
            *o = x.1;
        }
        (out, k, isa)
    }

    fn try_place<L: Link>(&mut self, links: &mut [L], t: &Task, skip: Option<usize>) -> Result<(u8, u16), FedError> {
        let (order, k, isa) = self.rank(t, skip);
        if !isa {
            return Err(FedError::NoIsa);
        }
        let mut b = [0u8; pkg::MSG];
        let n = t.encode(&mut b);
        for &p in &order[..k] {
            let p = p as usize;
            if self.pkgs[p].load.asleep {
                let _ = links[p].call(pkg::WAKE, 0, &[], &mut []);
            }
            let mut out = [0u8; pkg::MSG];
            match links[p].call(pkg::PLACE, 0, &b[..n], &mut out) {
                Ok(2) => {
                    let cpu = u16::from_le_bytes([out[0], out[1]]);
                    self.refresh_one(links, p);
                    return Ok((p as u8, cpu));
                }
                Err(pkg::FULL) | Ok(_) | Err(pkg::BAD) => continue,
                Err(_) => self.pkgs[p].alive = false,
            }
        }
        Err(FedError::Busy)
    }

    fn refresh_one<L: Link>(&mut self, links: &mut [L], p: usize) {
        let mut b = [0u8; pkg::MSG];
        match links[p].call(pkg::LOAD, 0, &[], &mut b) {
            Ok(n) => {
                if let Some(l) = Load::decode(&b[..n]) {
                    self.pkgs[p].load = l;
                }
            }
            Err(_) => self.pkgs[p].alive = false,
        }
    }

    /// Mette `t` sul pacchetto e sul core migliori. Restituisce (pacchetto, CPU logica).
    pub fn place<L: Link>(&mut self, links: &mut [L], t: Task) -> Result<(u8, u16), FedError> {
        if self.tasks.iter().flatten().any(|(o, _, _)| o.id == t.id) || self.pending.iter().flatten().any(|o| o.id == t.id) {
            return Err(FedError::Dup);
        }
        let slot = self.tasks.iter().position(|s| s.is_none()).ok_or(FedError::Busy)?;
        self.refresh(links);
        let (p, cpu) = self.try_place(links, &t, None)?;
        self.tasks[slot] = Some((t, p, cpu));
        Ok((p, cpu))
    }

    /// Il lavoro è finito (o non serve più), anche se stava aspettando un core.
    pub fn end<L: Link>(&mut self, links: &mut [L], id: u32) -> Result<(), FedError> {
        if let Some(w) = self.pending.iter_mut().find(|w| w.is_some_and(|t| t.id == id)) {
            *w = None;
            return Ok(());
        }
        let s = self.tasks.iter().position(|x| x.is_some_and(|(t, _, _)| t.id == id)).ok_or(FedError::NoTask)?;
        let (_, p, _) = self.tasks[s].take().unwrap();
        if self.pkgs[p as usize].alive {
            let _ = links[p as usize].call(pkg::END, id as u64, &[], &mut []);
            self.refresh_one(links, p as usize);
        }
        Ok(())
    }

    /// Dove gira il lavoro: (pacchetto, CPU logica).
    pub fn where_is(&self, id: u32) -> Option<(u8, u16)> {
        self.tasks.iter().flatten().find(|(t, _, _)| t.id == id).map(|(_, p, c)| (*p, *c))
    }

    /// Occupazione del pacchetto in percento.
    pub fn pct(&self, p: usize) -> u32 {
        self.pkgs[p].load.pct()
    }

    /// Pacchetti (più carico, meno carico) tra cui conviene spostare un lavoro.
    fn uneven(&self) -> Option<(usize, usize)> {
        // Un pacchetto con tutti i core spenti o riservati non c'entra.
        let on = |i: &usize| self.pkgs[*i].alive && self.pkgs[*i].load.capacity > 0;
        let pct = |i: usize| self.pkgs[i].load.pct();
        let hi = (0..self.n).filter(on).max_by_key(|&i| (pct(i), core::cmp::Reverse(i)))?;
        // Un pacchetto a riposo si sveglia solo se l'altro è davvero stretto: quasi pieno, o con più
        // lavori che core fisici.
        let p = &self.pkgs[hi];
        let tight = p.load.pct() > 70 || p.load.tasks > p.hello.physical;
        let lo = (0..self.n).filter(on).filter(|&i| tight || !self.pkgs[i].load.asleep).min_by_key(|&i| (pct(i), i))?;
        (hi != lo && pct(hi) >= pct(lo) + GAP).then_some((hi, lo))
    }

    /// Niente da spostare tra i pacchetti. Pochi thread su processori grandi restano insieme, dove
    /// condividono cache e memoria.
    pub fn even<L: Link>(&mut self, links: &mut [L]) -> bool {
        self.refresh(links);
        self.uneven().is_none()
    }

    /// Un giro di bilanciamento. Vero se ha spostato un lavoro.
    pub fn balance<L: Link>(&mut self, links: &mut [L]) -> bool {
        self.refresh(links);
        let Some((hi, lo)) = self.uneven() else {
            self.streak = 0;
            return false;
        };
        // Quale lavoro: non di sistema, con le istruzioni del pacchetto di arrivo, e solo se là lo
        // squilibrio non si ripresenta rovesciato. Prima gli ospiti, poi il più piccolo.
        let (from, to) = (&self.pkgs[hi], &self.pkgs[lo]);
        let gains = |t: &Task| (to.load.used + t.load as u32) * 100 / to.load.capacity < from.load.pct();
        let guest = |t: &Task| t.node != ANY_NODE && t.node != from.hello.node;
        let Some(s) = (0..MAX_TASKS)
            .filter_map(|s| self.tasks[s].filter(|(_, p, _)| *p as usize == hi).map(|(t, _, _)| (s, t)))
            .filter(|(_, t)| t.work != Work::System && (t.need == 0 || t.need == to.hello.isa_fp) && gains(t))
            .min_by_key(|(_, t)| (!guest(t), t.load))
            .map(|(s, _)| s)
        else {
            self.streak = 0;
            return false;
        };
        self.streak += 1;
        if self.streak < 2 {
            return false;
        }
        self.streak = 0;
        // Prima il posto nuovo, poi si lascia il vecchio: il lavoro non resta mai senza.
        let Some((t, _, _)) = self.tasks[s] else { return false };
        if self.pkgs[lo].load.asleep {
            let _ = links[lo].call(pkg::WAKE, 0, &[], &mut []);
        }
        let (mut b, mut out) = ([0u8; pkg::MSG], [0u8; pkg::MSG]);
        let n = t.encode(&mut b);
        if links[lo].call(pkg::PLACE, 0, &b[..n], &mut out) != Ok(2) {
            return false;
        }
        let _ = links[hi].call(pkg::END, t.id as u64, &[], &mut []);
        self.tasks[s] = Some((t, lo as u8, u16::from_le_bytes([out[0], out[1]])));
        self.refresh(links);
        self.migrations += 1;
        true
    }

    /// Guasti: pacchetti fermi o che rispondono `DEAD` perdono i lavori, che ripartono altrove;
    /// i lavori espulsi da un core spento (`EVICT`) trovano un altro pacchetto. Restituisce quanti
    /// lavori sono stati spostati.
    pub fn check<L: Link>(&mut self, links: &mut [L]) -> u32 {
        let mut moved = 0;
        for i in 0..self.n {
            if self.pkgs[i].alive && links[i].stopped() {
                self.pkgs[i].alive = false;
            }
        }
        self.refresh(links);
        for s in 0..MAX_TASKS {
            let Some((t, p, _)) = self.tasks[s] else { continue };
            if self.pkgs[p as usize].alive {
                continue;
            }
            self.tasks[s] = None;
            if let Ok((np, cpu)) = self.try_place(links, &t, Some(p as usize)) {
                self.tasks[s] = Some((t, np, cpu));
                moved += 1;
            } else {
                self.wait(t);
            }
        }
        for i in 0..self.n {
            if !self.pkgs[i].alive {
                continue;
            }
            let mut b = [0u8; pkg::MSG];
            while let Some(n) = links[i].poll(&mut b) {
                if n < 1 + Task::BYTES || b[0] != pkg::EVICT {
                    break;
                }
                let Some(t) = Task::decode(&b[1..n]) else { break };
                let s = self.tasks.iter().position(|x| x.is_some_and(|(o, _, _)| o.id == t.id));
                if let Ok((np, cpu)) = self.try_place(links, &t, Some(i)) {
                    if let Some(s) = s {
                        self.tasks[s] = Some((t, np, cpu));
                    }
                    moved += 1;
                } else {
                    if let Some(s) = s {
                        self.tasks[s] = None;
                    }
                    self.wait(t);
                }
            }
        }
        // Chi aspettava riprova (si è liberato posto, o è tornato un core).
        for k in 0..self.pending.len() {
            let Some(t) = self.pending[k] else { continue };
            let Some(s) = self.tasks.iter().position(|x| x.is_none()) else { break };
            if let Ok((np, cpu)) = self.try_place(links, &t, None) {
                self.pending[k] = None;
                self.tasks[s] = Some((t, np, cpu));
                moved += 1;
            }
        }
        self.evacuated += moved;
        moved
    }

    fn wait(&mut self, t: Task) {
        if let Some(p) = self.pending.iter_mut().find(|p| p.is_none()) {
            *p = Some(t);
        }
    }

    /// Lavori in attesa di un core.
    pub fn waiting(&self) -> usize {
        self.pending.iter().flatten().count()
    }

    /// Spegne una CPU logica del pacchetto `p` (calore, errore, risparmio): i suoi lavori restano nel
    /// pacchetto se c'è posto, altrimenti vanno su un altro pacchetto.
    pub fn offline<L: Link>(&mut self, links: &mut [L], p: usize, cpu: u16) -> u32 {
        if links[p].call(pkg::OFFLINE, cpu as u64, &[], &mut [0u8; pkg::MSG]).is_err() {
            return 0;
        }
        self.check(links)
    }

    /// Spegne la CPU logica `cpu`, qualunque sia il suo pacchetto (chi non la possiede risponde `BAD`).
    pub fn core_off<L: Link>(&mut self, links: &mut [L], cpu: u16) {
        for p in 0..self.n {
            self.offline(links, p, cpu);
        }
    }

    /// La CPU logica `cpu` torna disponibile.
    pub fn core_on<L: Link>(&mut self, links: &mut [L], cpu: u16) {
        for l in links[..self.n].iter_mut() {
            let _ = l.call(pkg::ONLINE, cpu as u64, &[], &mut []);
        }
        self.refresh(links);
    }

    /// Il microkernel del pacchetto `p` è ripartito: si ripresenta (`HELLO`) e torna a ricevere lavori.
    /// Prima `check` deve aver dato i suoi lavori agli altri.
    pub fn rejoin<L: Link>(&mut self, links: &mut [L], p: usize) -> bool {
        if p >= self.n || self.pkgs[p].alive {
            return false;
        }
        let mut b = [0u8; pkg::MSG];
        let Some(h) = links[p].call(pkg::HELLO, 0, &[], &mut b).ok().and_then(|n| Hello::decode(&b[..n])) else { return false };
        self.pkgs[p] = Pkg { hello: h, load: Load::default(), alive: true };
        self.refresh_one(links, p);
        self.pkgs[p].alive
    }

    pub fn packages(&self) -> usize {
        self.n
    }

    /// Dentro ogni pacchetto, un lavoro su un core intero che si è liberato (`IMPROVE`). Vero se
    /// qualcosa si è spostato.
    pub fn improve<L: Link>(&mut self, links: &mut [L]) -> bool {
        let mut any = false;
        for i in 0..self.n {
            let mut b = [0u8; pkg::MSG];
            if !self.pkgs[i].alive || links[i].call(pkg::IMPROVE, 0, &[], &mut b) != Ok(6) {
                continue;
            }
            let (id, cpu) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u16::from_le_bytes([b[4], b[5]]));
            if let Some(x) = self.tasks.iter_mut().flatten().find(|(t, _, _)| t.id == id) {
                x.2 = cpu;
                any = true;
            }
        }
        any
    }

    /// Giro del governatore su ogni pacchetto, poi riposo profondo dei pacchetti vuoti quando il
    /// carico totale è leggero (ne resta sempre almeno uno sveglio). Restituisce i pacchetti a riposo.
    pub fn tick<L: Link>(&mut self, links: &mut [L]) -> u8 {
        for i in 0..self.n {
            if self.pkgs[i].alive {
                let _ = links[i].call(pkg::TICK, 0, &[], &mut [0u8; pkg::MSG]);
            }
        }
        self.refresh(links);
        if self.total_pct() < LIGHT {
            let awake = (0..self.n).filter(|&i| self.pkgs[i].alive && !self.pkgs[i].load.asleep).count();
            let mut left = awake;
            for i in (0..self.n).rev() {
                let p = self.pkgs[i];
                if left > 1 && p.alive && !p.load.asleep && p.load.tasks == 0 && links[i].call(pkg::SLEEP, 0, &[], &mut []).is_ok() {
                    left -= 1;
                }
            }
        }
        self.refresh(links);
        self.summary().asleep
    }
}
