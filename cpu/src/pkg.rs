//! Microkernel CPU di un pacchetto (socket). Ne gira uno per pacchetto: tiene i suoi core (classe,
//! capacità, carico, core parcheggiati, livello di clock) e decide su quale core va un lavoro che il
//! monolite gli affida. Parla col monolite solo dal canale `mk` (`haiku_mk::chan::Device`): così
//! un guasto o un pacchetto spento non toccano gli altri, come per la rete e i dischi.
//!
//! Idee prese dallo studio (nessun codice copiato): core_ctl di OpenHarmony (parcheggiare i core
//! inutili), QoS SMT di openEuler (un lavoro pesante non divide il core con un altro se c'è un core
//! intero libero), cluster preferito di XNU (lavori dello stesso gruppo vicini, nella stessa cache).
//!
//! Protocollo (codici del canale, buffer di `MSG` byte):
//! - `HELLO` → `Hello` (chi sono, quanti core, capacità, impronta delle istruzioni).
//! - `PLACE` (buffer = `Task`) → core logico scelto (u16) o `FULL`.
//! - `END` (arg = id del lavoro) → 0 o `NO_TASK`.
//! - `LOAD` → `Load` (capacità, usato, libero, lavori, core parcheggiati).
//! - `IMPROVE` → [id (u32), CPU (u16)] di un lavoro pesante spostato su un core migliore dello stesso
//!   pacchetto (un core intero invece di un fratello SMT, un core grande invece di uno piccolo), o niente.
//! - `TICK` (arg = microsecondi) → parcheggi e livelli di clock aggiornati.
//! - `OFFLINE` / `ONLINE` (arg = CPU logica): un core si spegne o torna; i lavori che non trovano
//!   posto nel pacchetto escono come eventi `EVICT` (letti con `poll`).
//! - `SLEEP` / `WAKE`: tutto il pacchetto a riposo profondo (nessun lavoro) o di nuovo pronto.
//!
//! Errori: `FULL`, `NO_TASK`, `BAD`, `DEAD` (pacchetto guasto o spento).

use crate::ident::Class;
use crate::topo::{Cpu, Topology};

pub const HELLO: u8 = 1;
pub const PLACE: u8 = 2;
pub const END: u8 = 3;
pub const LOAD: u8 = 4;
pub const IMPROVE: u8 = 5;
pub const TICK: u8 = 6;
pub const OFFLINE: u8 = 7;
pub const ONLINE: u8 = 8;
pub const SLEEP: u8 = 9;
pub const WAKE: u8 = 10;

pub const FULL: u32 = 1;
pub const NO_TASK: u32 = 2;
pub const BAD: u32 = 3;
pub const DEAD: u32 = 9;

/// Byte del buffer del canale che servono al protocollo.
pub const MSG: usize = 32;
pub const MAX_CORES: usize = 64;
pub const MAX_TASKS: usize = 64;
/// Occupazione massima di un core (per mille): oltre, il core non riceve altro (margine del 10%).
pub const CEIL: u32 = 900;
/// Evento spontaneo: un lavoro senza posto dopo `OFFLINE`.
pub const EVICT: u8 = 0xE1;

/// Tipo di lavoro, come lo dichiara il monolite (dalle classi di `sched::governor` e dalle QoS di XNU).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Shell, scrivania, servizi: core di efficienza se ci sono.
    System = 0,
    /// Interfaccia in primo piano: core veloci, latenza bassa.
    Interactive = 1,
    /// Giochi, video, calcolo: core veloci e interi (niente fratello SMT occupato).
    Heavy = 2,
    /// In sottofondo: core di efficienza, clock basso.
    Background = 3,
    /// Come `Heavy`, ma il thread non lascia mai il core da sé (thread di app in ring 3 / EL0): vuole
    /// una CPU logica senza altri lavori pesanti sopra.
    Whole = 4,
}

impl Work {
    fn of(b: u8) -> Option<Work> {
        Some(match b {
            0 => Work::System,
            1 => Work::Interactive,
            2 => Work::Heavy,
            3 => Work::Background,
            4 => Work::Whole,
            _ => return None,
        })
    }

    pub fn is_heavy(self) -> bool {
        matches!(self, Work::Heavy | Work::Whole)
    }
}

/// Un lavoro (thread o gruppo di thread) da mettere su un core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: u32,
    pub work: Work,
    /// Gruppo (app, o thread che si parlano): si tengono nello stesso pacchetto e cluster. 0 = nessuno.
    pub group: u16,
    /// Carico atteso in millesimi di un core di capacità 1024 (1000 = un core pieno).
    pub load: u16,
    /// Impronta delle istruzioni richieste (`feat::fingerprint`); 0 = solo la base comune.
    pub need: u32,
    /// Nodo NUMA della sua memoria (0xFF = nessuna preferenza).
    pub node: u8,
}

pub const ANY_NODE: u8 = 0xFF;

impl Task {
    pub const BYTES: usize = 14;

    pub fn encode(&self, b: &mut [u8]) -> usize {
        b[0..4].copy_from_slice(&self.id.to_le_bytes());
        b[4] = self.work as u8;
        b[5] = self.node;
        b[6..8].copy_from_slice(&self.group.to_le_bytes());
        b[8..10].copy_from_slice(&self.load.to_le_bytes());
        b[10..14].copy_from_slice(&self.need.to_le_bytes());
        Self::BYTES
    }

    pub fn decode(b: &[u8]) -> Option<Task> {
        if b.len() < Self::BYTES {
            return None;
        }
        let u16at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let load = u16at(8);
        if load == 0 || load > 1000 {
            return None;
        }
        Some(Task { id: u32::from_le_bytes([b[0], b[1], b[2], b[3]]), work: Work::of(b[4])?, node: b[5], group: u16at(6), load, need: u32::from_le_bytes([b[10], b[11], b[12], b[13]]) })
    }
}

/// Risposta a `HELLO`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Hello {
    pub package: u8,
    pub node: u8,
    /// CPU logiche, core fisici, core veloci, core di efficienza.
    pub logical: u8,
    pub physical: u8,
    pub perf: u8,
    pub eff: u8,
    /// Somma delle capacità delle CPU logiche accese (1024 per core veloce).
    pub capacity: u32,
    /// Impronta delle istruzioni comuni a tutti i core del pacchetto.
    pub isa_fp: u32,
}

impl Hello {
    pub const BYTES: usize = 14;

    pub fn encode(&self, b: &mut [u8]) -> usize {
        b[..6].copy_from_slice(&[self.package, self.node, self.logical, self.physical, self.perf, self.eff]);
        b[6..10].copy_from_slice(&self.capacity.to_le_bytes());
        b[10..14].copy_from_slice(&self.isa_fp.to_le_bytes());
        Self::BYTES
    }

    pub fn decode(b: &[u8]) -> Option<Hello> {
        (b.len() >= Self::BYTES).then(|| Hello {
            package: b[0],
            node: b[1],
            logical: b[2],
            physical: b[3],
            perf: b[4],
            eff: b[5],
            capacity: u32::from_le_bytes(b[6..10].try_into().unwrap()),
            isa_fp: u32::from_le_bytes(b[10..14].try_into().unwrap()),
        })
    }
}

/// Risposta a `LOAD`. Unità: millesimi di un core da 1024 (1000 = un core veloce pieno).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Load {
    pub capacity: u32,
    pub used: u32,
    /// Spazio ancora libero sotto il tetto `CEIL` di ogni core acceso o parcheggiato.
    pub free: u32,
    pub tasks: u8,
    pub parked: u8,
    pub asleep: bool,
}

impl Load {
    pub const BYTES: usize = 15;

    pub fn encode(&self, b: &mut [u8]) -> usize {
        b[0..4].copy_from_slice(&self.capacity.to_le_bytes());
        b[4..8].copy_from_slice(&self.used.to_le_bytes());
        b[8..12].copy_from_slice(&self.free.to_le_bytes());
        b[12..15].copy_from_slice(&[self.tasks, self.parked, self.asleep as u8]);
        Self::BYTES
    }

    pub fn decode(b: &[u8]) -> Option<Load> {
        let u = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        (b.len() >= Self::BYTES).then(|| Load { capacity: u(0), used: u(4), free: u(8), tasks: b[12], parked: b[13], asleep: b[14] != 0 })
    }

    /// Occupazione in percento della capacità.
    pub fn pct(&self) -> u32 {
        (self.used * 100).checked_div(self.capacity).unwrap_or(100)
    }
}

#[derive(Clone, Copy, Debug)]
struct Core {
    cpu: u16,
    phys: u16,
    cluster: u16,
    class: Class,
    capacity: u16,
    online: bool,
    parked: bool,
    /// Somma dei carichi dei lavori, in millesimi di un core da 1024.
    load: u32,
    tasks: u8,
    /// Livello di clock (0 = minimo, 3 = massimo), come `sched::governor::LEVELS_MHZ`.
    level: u8,
}

pub struct CpuMk {
    pub package: u8,
    pub node: u8,
    isa_fp: u32,
    cores: [Option<Core>; MAX_CORES],
    n: usize,
    tasks: [Option<(Task, u8)>; MAX_TASKS],
    evicted: [Option<Task>; 8],
    asleep: bool,
    dead: bool,
    /// Lavori spostati dentro il pacchetto dopo un `OFFLINE`, per il registro.
    pub moved: u32,
}

impl CpuMk {
    /// Microkernel per il pacchetto `package` con le sue CPU dalla topologia.
    pub fn new(t: &Topology, package: u16) -> CpuMk {
        let mut m = CpuMk { package: package as u8, node: t.node_of(package), isa_fp: 0, cores: [None; MAX_CORES], n: 0, tasks: [None; MAX_TASKS], evicted: [None; 8], asleep: false, dead: false, moved: 0 };
        let mut first = true;
        for c in t.iter().filter(|c| c.loc.package == package) {
            m.add(c);
            // Impronta comune: se i core differiscono (ibridi con ISA diverse) vale 0 = solo la base.
            if first {
                m.isa_fp = c.isa_fp;
                first = false;
            } else if m.isa_fp != c.isa_fp {
                m.isa_fp = 0;
            }
        }
        m
    }

    fn add(&mut self, c: &Cpu) {
        if self.n < MAX_CORES {
            self.cores[self.n] = Some(Core { cpu: c.id, phys: c.loc.core, cluster: c.loc.cluster, class: c.class, capacity: c.capacity.max(1), online: true, parked: false, load: 0, tasks: 0, level: 0 });
            self.n += 1;
        }
    }

    fn cores(&self) -> impl Iterator<Item = &Core> {
        self.cores[..self.n].iter().flatten()
    }

    fn core_mut(&mut self, i: usize) -> &mut Core {
        self.cores[i].as_mut().unwrap()
    }

    /// Simula un guasto del pacchetto (o lo spegnimento): ogni chiamata risponde `DEAD`.
    pub fn fail(&mut self) {
        self.dead = true;
    }

    /// Riparte dopo un guasto: nessun lavoro (li ha già presi la federazione), i core spenti restano spenti.
    pub fn restart(&mut self) {
        self.dead = false;
        self.asleep = false;
        self.tasks = [None; MAX_TASKS];
        self.evicted = [None; 8];
        for c in self.cores.iter_mut().flatten() {
            (c.load, c.tasks, c.level, c.parked) = (0, 0, 0, false);
        }
    }

    pub fn hello(&self) -> Hello {
        let mut seen = [0u16; MAX_CORES];
        let mut phys = 0;
        let (mut perf, mut eff, mut cap, mut logical) = (0u8, 0u8, 0u32, 0u8);
        for c in self.cores().filter(|c| c.online) {
            logical += 1;
            cap += c.capacity as u32;
            if !seen[..phys].contains(&c.phys) {
                seen[phys] = c.phys;
                phys += 1;
                match c.class {
                    Class::Efficiency => eff += 1,
                    _ => perf += 1,
                }
            }
        }
        Hello { package: self.package, node: self.node, logical, physical: phys as u8, perf, eff, capacity: cap, isa_fp: self.isa_fp }
    }

    /// Spazio libero di un core per un carico `load` (millesimi di un core da 1024): carico del
    /// core dopo l'aggiunta, in millesimi della *sua* capacità.
    fn util_after(c: &Core, load: u32) -> u32 {
        (c.load + load) * 1024 / c.capacity as u32
    }

    fn has_eff(&self) -> bool {
        self.cores().any(|c| c.online && c.class == Class::Efficiency)
    }

    /// Costo di `t` sul core `i` (più basso = meglio), `None` se non ci può stare.
    fn cost(&self, t: &Task, i: usize) -> Option<u32> {
        let c = self.cores[i].as_ref().filter(|c| c.online)?;
        let u = Self::util_after(c, t.load as u32);
        if u > CEIL {
            return None;
        }
        // Un thread che non lascia mai il core non lo divide con un altro lavoro pesante.
        let heavy = |f: &dyn Fn(&Task) -> bool| self.tasks.iter().flatten().any(|(o, k)| *k as usize == i && f(o));
        if (t.work == Work::Whole && heavy(&|o| o.work.is_heavy())) || (t.work == Work::Heavy && heavy(&|o| o.work == Work::Whole)) {
            return None;
        }
        let mut cost = u;
        // Classe: i lavori veloci sui core veloci, quelli di sistema e di sottofondo sui piccoli.
        match (t.work, c.class) {
            (Work::Heavy | Work::Whole | Work::Interactive, Class::Efficiency) => cost += 400,
            (Work::System | Work::Background, Class::Performance) if self.has_eff() => cost += 150,
            _ => {}
        }
        // SMT: un lavoro pesante evita il core fisico già usato da un altro thread.
        if self.cores().any(|o| o.cpu != c.cpu && o.phys == c.phys && o.tasks > 0) {
            cost += if t.work.is_heavy() { 300 } else { 60 };
        }
        // Gruppo: vicino ai suoi (stesso cluster = stessa cache).
        if t.group != 0 && self.tasks.iter().flatten().any(|(o, k)| o.group == t.group && self.cores[*k as usize].is_some_and(|k| k.cluster == c.cluster)) {
            cost = cost.saturating_sub(120);
        }
        // Un core parcheggiato si sveglia solo se serve davvero (costa energia e latenza): per un
        // lavoro che lo riempie da solo la spesa conta poco.
        if c.parked {
            cost += if t.work == Work::Whole { 20 } else { 250 };
        }
        Some(cost)
    }

    /// Sceglie il core per `t`. Costo più basso vince; a parità, l'indice più basso.
    fn choose(&self, t: &Task, skip: Option<u16>) -> Option<usize> {
        (0..self.n).filter(|&i| self.cores[i].is_some_and(|c| Some(c.cpu) != skip)).filter_map(|i| self.cost(t, i).map(|c| (c, i))).min().map(|(_, i)| i)
    }

    /// Sposta un lavoro `Whole` su un core del pacchetto nettamente migliore, se si è liberato: uno per
    /// chiamata. Il guadagno minimo (`GAIN`) è più della vicinanza al gruppo: niente avanti e indietro.
    pub fn improve(&mut self) -> Option<(u32, u16)> {
        const GAIN: u32 = 150;
        for s in 0..MAX_TASKS {
            let Some((t, i)) = self.tasks[s] else { continue };
            if t.work != Work::Whole {
                continue;
            }
            self.take(s);
            let old = self.cost(&t, i as usize);
            let to = self.choose(&t, None).filter(|&j| old.is_none_or(|o| self.cost(&t, j).is_some_and(|c| c + GAIN <= o)));
            // `put` riusa il posto appena liberato: non può fallire.
            let cpu = self.put(t, to.unwrap_or(i as usize)).ok()?;
            if to.is_some() {
                self.moved += 1;
                return Some((t.id, cpu));
            }
        }
        None
    }

    fn put(&mut self, t: Task, i: usize) -> Result<u16, u32> {
        let slot = self.tasks.iter().position(|s| s.is_none()).ok_or(FULL)?;
        let c = self.core_mut(i);
        c.load += t.load as u32;
        c.tasks += 1;
        c.parked = false;
        let cpu = c.cpu;
        self.tasks[slot] = Some((t, i as u8));
        self.asleep = false;
        Ok(cpu)
    }

    pub fn place(&mut self, t: Task) -> Result<u16, u32> {
        if self.dead {
            return Err(DEAD);
        }
        if t.need != 0 && t.need != self.isa_fp {
            return Err(FULL);
        }
        if self.tasks.iter().flatten().any(|(o, _)| o.id == t.id) {
            return Err(BAD);
        }
        let i = self.choose(&t, None).ok_or(FULL)?;
        self.put(t, i)
    }

    fn take(&mut self, slot: usize) -> Task {
        let (t, i) = self.tasks[slot].take().unwrap();
        let c = self.core_mut(i as usize);
        c.load -= t.load as u32;
        c.tasks -= 1;
        t
    }

    pub fn end(&mut self, id: u32) -> Result<(), u32> {
        let s = self.tasks.iter().position(|s| s.is_some_and(|(t, _)| t.id == id)).ok_or(NO_TASK)?;
        self.take(s);
        Ok(())
    }

    pub fn load(&self) -> Load {
        let mut l = Load { asleep: self.asleep, ..Load::default() };
        for c in self.cores().filter(|c| c.online) {
            l.capacity += c.capacity as u32 * 1000 / 1024;
            l.used += c.load;
            l.free += (CEIL * c.capacity as u32 / 1024).saturating_sub(c.load);
            l.parked += c.parked as u8;
        }
        l.tasks = self.tasks.iter().flatten().count() as u8;
        l
    }

    /// Un passo del governatore: clock per core dall'occupazione, parcheggio dei core vuoti quando il
    /// pacchetto è scarico (ne resta sempre uno acceso, salvo `SLEEP`), risveglio quando sale.
    pub fn tick(&mut self) -> (u8, u8) {
        let l = self.load();
        let pct = l.pct();
        let mut changed = 0u8;
        for i in 0..self.n {
            let Some(c) = self.cores[i] else { continue };
            let u = if c.online { c.load * 1024 / c.capacity as u32 } else { 0 };
            let lvl = match u {
                0..=299 => 0,
                300..=599 => 1,
                600..=849 => 2,
                _ => 3,
            };
            if lvl != c.level {
                self.core_mut(i).level = lvl;
                changed += 1;
            }
        }
        let awake = self.cores().filter(|c| c.online && !c.parked).count();
        if pct < 25 && awake > 1 {
            // Il core vuoto più lento (o l'ultimo) si parcheggia.
            if let Some(i) = (0..self.n).rev().filter(|&i| self.cores[i].is_some_and(|c| c.online && !c.parked && c.tasks == 0)).min_by_key(|&i| self.cores[i].unwrap().capacity) {
                self.core_mut(i).parked = true;
                changed += 1;
            }
        } else if pct > 70 {
            if let Some(i) = (0..self.n).find(|&i| self.cores[i].is_some_and(|c| c.online && c.parked)) {
                self.core_mut(i).parked = false;
                changed += 1;
            }
        }
        (self.load().parked, changed)
    }

    /// Spegne la CPU logica: i suoi lavori vanno su altri core del pacchetto, o escono come `EVICT`.
    pub fn offline(&mut self, cpu: u16) -> Result<u8, u32> {
        let i = (0..self.n).find(|&i| self.cores[i].is_some_and(|c| c.cpu == cpu)).ok_or(BAD)?;
        let mut out = 0;
        for s in 0..MAX_TASKS {
            if self.tasks[s].is_some_and(|(_, k)| k as usize == i) {
                let t = self.take(s);
                match self.choose(&t, Some(cpu)) {
                    Some(j) if self.put(t, j).is_ok() => self.moved += 1,
                    _ => {
                        if let Some(e) = self.evicted.iter_mut().find(|e| e.is_none()) {
                            *e = Some(t);
                        }
                        out += 1;
                    }
                }
            }
        }
        self.core_mut(i).online = false;
        Ok(out)
    }

    pub fn online(&mut self, cpu: u16) -> Result<(), u32> {
        let i = (0..self.n).find(|&i| self.cores[i].is_some_and(|c| c.cpu == cpu)).ok_or(BAD)?;
        let c = self.core_mut(i);
        c.online = true;
        c.parked = false;
        Ok(())
    }

    /// Riposo profondo del pacchetto: solo se non ha lavori. Tutti i core parcheggiati.
    pub fn sleep(&mut self) -> Result<(), u32> {
        if self.tasks.iter().any(|t| t.is_some()) {
            return Err(FULL);
        }
        for i in 0..self.n {
            if self.cores[i].is_some_and(|c| c.online) {
                self.core_mut(i).parked = true;
            }
        }
        self.asleep = true;
        Ok(())
    }

    pub fn wake(&mut self) {
        self.asleep = false;
        if let Some(i) = (0..self.n).find(|&i| self.cores[i].is_some_and(|c| c.online)) {
            self.core_mut(i).parked = false;
        }
    }

    /// CPU logica su cui gira il lavoro.
    pub fn cpu_of(&self, id: u32) -> Option<u16> {
        self.tasks.iter().flatten().find(|(t, _)| t.id == id).map(|(_, i)| self.cores[*i as usize].unwrap().cpu)
    }

    /// Livello di clock e parcheggio di una CPU logica, per il kernel che li applica (P-state, `hlt`).
    pub fn core_state(&self, cpu: u16) -> Option<(u8, bool)> {
        self.cores().find(|c| c.cpu == cpu).map(|c| (c.level, c.parked || !c.online))
    }
}

impl haiku_mk::chan::Device for CpuMk {
    fn call(&mut self, code: u8, arg: u64, buf: &mut [u8], len: usize) -> Result<usize, u32> {
        if self.dead {
            return Err(DEAD);
        }
        if buf.len() < MSG {
            return Err(BAD);
        }
        match code {
            HELLO => Ok(self.hello().encode(buf)),
            PLACE => {
                let t = Task::decode(&buf[..len]).ok_or(BAD)?;
                let cpu = self.place(t)?;
                buf[..2].copy_from_slice(&cpu.to_le_bytes());
                Ok(2)
            }
            END => self.end(arg as u32).map(|_| 0),
            LOAD => Ok(self.load().encode(buf)),
            IMPROVE => Ok(self.improve().map_or(0, |(id, cpu)| {
                buf[..4].copy_from_slice(&id.to_le_bytes());
                buf[4..6].copy_from_slice(&cpu.to_le_bytes());
                6
            })),
            TICK => {
                let (p, c) = self.tick();
                buf[..2].copy_from_slice(&[p, c]);
                Ok(2)
            }
            OFFLINE => self.offline(arg as u16).map(|n| {
                buf[0] = n;
                1
            }),
            ONLINE => self.online(arg as u16).map(|_| 0),
            SLEEP => self.sleep().map(|_| 0),
            WAKE => {
                self.wake();
                Ok(0)
            }
            _ => Err(BAD),
        }
    }

    /// Eventi spontanei: lavori rimasti senza core dopo un `OFFLINE` ([`EVICT`, lavoro]).
    fn poll(&mut self, buf: &mut [u8]) -> Option<usize> {
        if self.dead || buf.len() < 1 + Task::BYTES {
            return None;
        }
        let t = self.evicted.iter_mut().find(|e| e.is_some())?.take()?;
        buf[0] = EVICT;
        Some(1 + t.encode(&mut buf[1..]))
    }
}
