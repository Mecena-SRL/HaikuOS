//! Microkernel coordinatore ("gpu-fusion") sul contratto `haiku-mk`.
//!
//! Ciclo di un lavoro:
//! 1. **Sonda** (`probe`): un `ToDevice::Probe` a ogni microkernel di risorsa; le risposte
//!    `Measured` danno costo per unità, avvio, banda e potenza. Da qui nascono i livelli.
//! 2. **Piano** (`model::plan`): parti proporzionali alla velocità misurata e al costo del PCIe,
//!    entro i permessi e il budget di potenza concessi dal monolite (`Grant`).
//! 3. **Invio**: ogni parte va in fette (`SLICES`), al più `DEPTH` in volo per dispositivo, ognuna
//!    con un numero di fence.
//! 4. **Raccolta**: un `Done` vale solo se la sua fence è in volo su un dispositivo sano. Le misure
//!    vere correggono il modello (media mobile).
//! 5. **Furto di lavoro**: chi finisce prima prende la coda delle fette non ancora inviate di chi
//!    è in ritardo, solo se così il lavoro finisce prima.
//! 6. **Guasto** (errore, sparizione, timeout): il dispositivo esce, le sue parti in volo e non
//!    inviate tornano in un elenco orfano e le prendono gli altri. Nessuna unità si perde e nessuna
//!    si conta due volte. Il `Tuner` scarta la strategia divisa: si torna a un solo dispositivo.
//!
//! Il monolite non decide niente di tutto questo: concede dispositivi, potenza e gettoni di
//! esplorazione (`set_grant`, `grant_tokens`) e può fermare il coordinatore (`stop`).

use haiku_mk::{Arch, Error as MkError, Kind, Manifest, Microkernel, Queue, Stats, Status};
use haiku_profile::tune::{KnobId, Tuner};

use crate::model::{
    energy_uj, plan, run_ns, Cand, DevId, DeviceSpec, Job, Level, Measure, Plan, PlanError, Strategy, MAX_DEV,
};
use crate::msg::{Backend, Fence, FromDevice, ToDevice};

/// Manifest del coordinatore: si attiva dopo almeno un microkernel GPU.
pub const FUSION: Manifest = Manifest {
    name: "gpu-fusion",
    kind: Kind::Gpu,
    archs: &[Arch::Arm64, Arch::X86_64],
    required: false,
    bytes: 16 * 1024,
    queue_depth: JOB_QUEUE,
    deps: &[Kind::Gpu],
};

/// Lavori in attesa nel coordinatore.
pub const JOB_QUEUE: usize = 8;
/// Parti in volo per dispositivo (doppio buffer: mentre una calcola, l'altra arriva).
pub const DEPTH: usize = 2;
/// Fette per parte: più fette = furto più fine, più messaggi.
pub const SLICES: u64 = 8;
/// Timeout di una fetta: `TIMEOUT_MULT` volte la stima più `TIMEOUT_SLACK_NS`.
pub const TIMEOUT_MULT: u64 = 4;
pub const TIMEOUT_SLACK_NS: u64 = 200_000;
/// Furti massimi per lavoro (evita rimbalzi dovuti agli arrotondamenti).
pub const MAX_STEALS: u32 = 256;
/// Classi di lavoro per il `Tuner`, dal tempo stimato del miglior dispositivo da solo.
pub const SMALL_NS: u64 = 1_000_000;
pub const MEDIUM_NS: u64 = 100_000_000;
const KNOBS: [&str; 3] = ["fusione-piccolo", "fusione-medio", "fusione-grande"];
/// Correzione del modello in 1/1024 (1024 = la misura vera coincide con la sonda).
const CORR_ONE: u64 = 1024;
const ORPHANS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevState {
    /// Registrato, in attesa della sonda.
    Probing,
    Ready,
    /// Escluso dopo un guasto. Torna solo con una nuova sonda (`probe`).
    Down,
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    spec: DeviceSpec,
    measure: Measure,
    state: DevState,
    fence: Fence,
    corr: u64,
}

/// Quote e permessi decisi dal monolite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Bit per `DevId` permesso.
    pub devices: u8,
    /// Potenza massima della fusione (somma dei dispositivi attivi), in mW.
    pub power_cap_mw: u32,
}

impl Grant {
    pub const NONE: Grant = Grant { devices: 0, power_cap_mw: 0 };
    pub const fn all(power_cap_mw: u32) -> Grant {
        Grant { devices: u8::MAX, power_cap_mw }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FusionError {
    Plan(PlanError),
    /// Tutti i dispositivi utilizzabili sono guasti: `done` unità completate e verificate.
    AllDown { done: u64 },
    /// Troppi intervalli orfani (non dovrebbe accadere: limite fisso).
    Overflow,
    /// Coordinatore fermato dal monolite.
    Stopped,
}

/// Esito di un lavoro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    /// Strategia scelta dal `Tuner` (il piano può averla ridotta).
    pub tuned: Strategy,
    pub plan: Plan,
    pub makespan_ns: u64,
    pub energy_uj: u64,
    /// Unità completate e accettate per dispositivo.
    pub units: [u64; MAX_DEV],
    pub steals: u32,
    pub faults: u32,
    pub messages: u32,
    /// Somma dei risultati (`msg::range_sum` su tutto il lavoro se tutto è andato bene).
    pub sum: u64,
}

impl Report {
    pub fn devices_used(&self) -> usize {
        self.units.iter().filter(|&&u| u > 0).count()
    }
}

/// Unità per fetta: una parte divisa in `SLICES`, ma ogni fetta dura almeno `2 × avvio`. Così,
/// con `DEPTH` fette in volo, l'avvio della prossima si nasconde dietro il calcolo della corrente.
fn slice_units(share: u64, job: &Job, unit_ps: u64, launch_ns: u64) -> u64 {
    let hide = (2 * launch_ns as u128 * 1000 / unit_ps.max(1) as u128).min(u64::MAX as u128) as u64;
    (share / SLICES).max(hide).max(job.min_part).max(1)
}

#[derive(Clone, Copy, Debug, Default)]
struct Flight {
    seq: u64,
    start: u64,
    end: u64,
    est_end: u64,
    deadline: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Lane {
    lo: u64,
    hi: u64,
    fl: [Option<Flight>; DEPTH],
    est_free: u64,
    unit_ps: u64,
    launch: u64,
    slice: u64,
    busy_ns: u64,
    done: u64,
    active: bool,
}

impl Lane {
    fn in_flight(&self) -> usize {
        self.fl.iter().filter(|f| f.is_some()).count()
    }
}

pub struct Coordinator {
    slots: [Option<Slot>; MAX_DEV],
    grant: Grant,
    tuner: Tuner,
    knobs: [KnobId; 3],
    jobs: Queue<Job, JOB_QUEUE>,
    stats: Stats,
    running: bool,
    /// Furto di lavoro attivo (spento solo per confronto nei test).
    pub steal: bool,
    clock_ns: u64,
}

impl Default for Coordinator {
    fn default() -> Self {
        Self::new()
    }
}

fn new_tuner() -> (Tuner, [KnobId; 3]) {
    let mut tuner = Tuner::new(16);
    let mut knobs = [KnobId(0); 3];
    for (k, name) in knobs.iter_mut().zip(KNOBS) {
        // Tre manopole nuove in un Tuner vuoto: non può fallire.
        *k = tuner.add(name, 3).unwrap_or(KnobId(0));
    }
    (tuner, knobs)
}

impl Coordinator {
    pub fn new() -> Coordinator {
        let (tuner, knobs) = new_tuner();
        Coordinator {
            slots: [None; MAX_DEV],
            grant: Grant::NONE,
            tuner,
            knobs,
            jobs: Queue::new(JOB_QUEUE),
            stats: Stats::default(),
            running: true,
            steal: true,
            clock_ns: 0,
        }
    }

    /// Registra il microkernel di risorsa `id` (la sua posizione nell'elenco dei backend).
    pub fn attach(&mut self, id: DevId, spec: DeviceSpec) -> Result<(), MkError> {
        let s = self.slots.get_mut(id).ok_or(MkError::Full)?;
        *s = Some(Slot { spec, measure: Measure::default(), state: DevState::Probing, fence: Fence::new(), corr: CORR_ONE });
        Ok(())
    }

    /// Solo il monolite: quali dispositivi e quanta potenza.
    pub fn set_grant(&mut self, g: Grant) {
        self.grant = g;
    }

    /// Solo il monolite: gettoni per provare strategie diverse (µs di lavoro).
    pub fn grant_tokens(&mut self, t: u64) {
        self.tuner.grant(t);
    }

    pub fn state(&self, id: DevId) -> Option<DevState> {
        self.slots.get(id).and_then(|s| s.map(|s| s.state))
    }

    pub fn measure(&self, id: DevId) -> Option<Measure> {
        self.slots.get(id).and_then(|s| s.map(|s| s.measure))
    }

    /// Correzione appresa del costo (1024 = la sonda era giusta).
    pub fn correction(&self, id: DevId) -> Option<u64> {
        self.slots.get(id).and_then(|s| s.map(|s| s.corr))
    }

    /// Strategia corrente della manopola di una classe (0 piccolo, 1 medio, 2 grande).
    pub fn tuned(&self, class: usize) -> Strategy {
        Strategy::from_u8(self.tuner.chosen(self.knobs[class]))
    }

    pub fn now_ns(&self) -> u64 {
        self.clock_ns
    }

    /// Sonda tutti i dispositivi registrati (anche quelli guasti: è il modo di riammetterli).
    /// Chi non risponde resta `Down`. Riporta le manopole del `Tuner` alla divisione piena: le
    /// misure dei lavori veri confermeranno o smentiranno. Ritorna i dispositivi pronti.
    pub fn probe(&mut self, backends: &mut [&mut dyn Backend]) -> usize {
        let mut now = self.clock_ns;
        for id in 0..MAX_DEV.min(backends.len()) {
            let Some(s) = self.slots[id].as_mut() else { continue };
            s.state = DevState::Probing;
            s.corr = CORR_ONE;
            if backends[id].send(now, ToDevice::Probe).is_err() {
                s.state = DevState::Down;
            }
        }
        loop {
            let waiting = |c: &Self, id: usize| matches!(c.slots[id], Some(s) if s.state == DevState::Probing);
            let next = (0..MAX_DEV.min(backends.len()))
                .filter(|&id| waiting(self, id))
                .filter_map(|id| backends[id].next_event())
                .min();
            let Some(t) = next else { break };
            now = now.max(t);
            for id in 0..MAX_DEV.min(backends.len()) {
                if !waiting(self, id) {
                    continue;
                }
                while let Some(ev) = backends[id].poll(now) {
                    if let (FromDevice::Measured(m), Some(s)) = (ev, self.slots[id].as_mut()) {
                        if m.ps_per_unit > 0 {
                            s.measure = m;
                            s.state = DevState::Ready;
                        }
                    }
                }
            }
        }
        for s in self.slots.iter_mut().flatten() {
            if s.state == DevState::Probing {
                s.state = DevState::Down;
            }
        }
        // restore() mantiene le varianti scartate. Dopo una nuova sonda quei
        // risultati descrivono l'insieme precedente di dispositivi e non sono
        // più validi. Conserva solo la quota di esplorazione già concessa.
        let (mut tuner, knobs) = new_tuner();
        tuner.grant(self.tuner.tokens());
        tuner.freeze(self.tuner.frozen());
        for &k in &knobs {
            tuner.restore(k, Strategy::All as u8, 0);
        }
        self.tuner = tuner;
        self.knobs = knobs;
        self.clock_ns = now;
        self.slots.iter().flatten().filter(|s| s.state == DevState::Ready).count()
    }

    /// Candidati per un lavoro: pronti, permessi, costo corretto dalle misure vere.
    fn cands(&self, job: &Job, out: &mut [Cand; MAX_DEV]) -> usize {
        let mut n = 0;
        for (id, s) in self.slots.iter().enumerate() {
            let Some(s) = s else { continue };
            if s.state != DevState::Ready || self.grant.devices & (1 << id) == 0 {
                continue;
            }
            let u = s.measure.unit_ps(job.bytes_per_unit, s.spec.copy_engine);
            let u = ((u as u128 * s.corr as u128 / CORR_ONE as u128) as u64).max(1);
            out[n] = Cand { id, unit_ps: u, launch_ns: s.measure.launch_ns, power_mw: s.measure.power_mw };
            n += 1;
        }
        n
    }

    /// Piano che il coordinatore farebbe ora con questa strategia.
    pub fn plan_for(&self, job: &Job, strategy: Strategy) -> Result<Plan, PlanError> {
        let mut c = [Cand { id: 0, unit_ps: 1, launch_ns: 0, power_mw: 0 }; MAX_DEV];
        let n = self.cands(job, &mut c);
        plan(&c[..n], job, strategy, self.grant.power_cap_mw)
    }

    /// Livelli dei dispositivi per questo lavoro, per `DevId` (`None` = non candidato).
    pub fn levels_for(&self, job: &Job) -> [Option<Level>; MAX_DEV] {
        let mut c = [Cand { id: 0, unit_ps: 1, launch_ns: 0, power_mw: 0 }; MAX_DEV];
        let n = self.cands(job, &mut c);
        let l = crate::model::levels(&c[..n]);
        let mut out = [None; MAX_DEV];
        for i in 0..n {
            out[c[i].id] = Some(l[i]);
        }
        out
    }

    /// Richiesta asincrona di un programma (passata dal monolite dopo il controllo delle quote).
    pub fn submit(&mut self, job: Job) -> Result<(), MkError> {
        let r = if self.running { self.jobs.push(job) } else { Err(MkError::Stopped) };
        match r {
            Ok(()) => self.stats.accepted += 1,
            Err(_) => self.stats.rejected += 1,
        }
        r
    }

    pub fn pending(&self) -> usize {
        self.jobs.len()
    }

    /// Ferma il coordinatore: i lavori in attesa non partono.
    pub fn stop(&mut self) {
        self.running = false;
        while self.jobs.pop().is_some() {
            self.stats.completed += 1;
        }
    }

    /// Esegue il prossimo lavoro in coda fino alla fine.
    pub fn run_next(&mut self, backends: &mut [&mut dyn Backend]) -> Option<Result<Report, FusionError>> {
        let job = self.jobs.pop()?;
        let r = self.execute(&job, backends);
        self.stats.completed += 1;
        Some(r)
    }

    fn execute(&mut self, job: &Job, backends: &mut [&mut dyn Backend]) -> Result<Report, FusionError> {
        if !self.running {
            return Err(FusionError::Stopped);
        }
        let single = self.plan_for(job, Strategy::Single).map_err(FusionError::Plan)?;
        let class = if single.est_ns < SMALL_NS {
            0
        } else if single.est_ns < MEDIUM_NS {
            1
        } else {
            2
        };
        let knob = self.knobs[class];
        let v = self.tuner.pick(knob);
        let tuned = Strategy::from_u8(v);
        let p = self.plan_for(job, tuned).map_err(FusionError::Plan)?;
        let r = self.dispatch(job, p, tuned, backends);
        match &r {
            Ok(rep) if rep.faults == 0 => {
                let us = (rep.makespan_ns / 1000).min(u32::MAX as u64) as u32;
                self.tuner.report(knob, v, Some(us));
            }
            // Un guasto: la strategia usata si scarta (la base, un solo dispositivo, mai).
            _ => self.tuner.report(knob, v, None),
        }
        r
    }

    fn fault(&mut self, d: DevId, lanes: &mut [Lane; MAX_DEV], orphans: &mut Queue<(u64, u64), ORPHANS>) -> Result<(), FusionError> {
        if let Some(s) = self.slots[d].as_mut() {
            s.state = DevState::Down;
        }
        let l = &mut lanes[d];
        for f in l.fl.iter_mut() {
            if let Some(f) = f.take() {
                orphans.push((f.start, f.end)).map_err(|_| FusionError::Overflow)?;
            }
        }
        if l.lo < l.hi {
            orphans.push((l.lo, l.hi)).map_err(|_| FusionError::Overflow)?;
        }
        l.lo = 0;
        l.hi = 0;
        l.active = false;
        Ok(())
    }

    /// Se nessun dispositivo del piano è vivo, si ripiega sul miglior dispositivo pronto.
    fn fallback(&self, job: &Job, lanes: &mut [Lane; MAX_DEV]) {
        let alive = (0..MAX_DEV).any(|d| lanes[d].active && matches!(self.slots[d], Some(s) if s.state == DevState::Ready));
        if alive {
            return;
        }
        let mut c = [Cand { id: 0, unit_ps: 1, launch_ns: 0, power_mw: 0 }; MAX_DEV];
        let n = self.cands(job, &mut c);
        if let Ok(p) = plan(&c[..n], job, Strategy::Single, self.grant.power_cap_mw) {
            let d = p.order[0];
            if let Some(cd) = c[..n].iter().find(|x| x.id == d) {
                let l = &mut lanes[d];
                l.active = true;
                l.unit_ps = cd.unit_ps;
                l.launch = cd.launch_ns;
                l.slice = slice_units(job.units, job, cd.unit_ps, cd.launch_ns);
            }
        }
    }

    /// Prende la prossima fetta per la corsia `d`: propria, orfana o rubata.
    fn take(&self, d: DevId, now: u64, job: &Job, lanes: &mut [Lane; MAX_DEV], orphans: &mut Queue<(u64, u64), ORPHANS>, steals: &mut u32) -> Option<(u64, u64)> {
        let l = &mut lanes[d];
        if l.lo < l.hi {
            let n = l.slice.min(l.hi - l.lo);
            let r = (l.lo, l.lo + n);
            l.lo += n;
            return Some(r);
        }
        if let Some((a, b)) = orphans.pop() {
            let n = l.slice.min(b - a);
            if a + n < b {
                // C'era appena un posto libero: il resto rientra sempre.
                let _ = orphans.push((a + n, b));
            }
            return Some((a, a + n));
        }
        if !self.steal || *steals >= MAX_STEALS {
            return None;
        }
        // Vittima: la corsia che finirebbe per ultima con ciò che non ha ancora inviato.
        let (ct, base) = (l.unit_ps, (now + l.launch).max(l.est_free));
        let mut best: Option<(DevId, u64)> = None;
        for (v, lv) in lanes.iter().enumerate() {
            if v == d || !lv.active || lv.lo >= lv.hi {
                continue;
            }
            let fv = lv.est_free.saturating_add(run_ns(lv.hi - lv.lo, lv.unit_ps));
            if best.is_none_or(|(_, f)| fv > f) {
                best = Some((v, fv));
            }
        }
        let (v, fv) = best?;
        // k unità tali che il ladro le finisce non dopo la vittima con il resto.
        let lv = &lanes[v];
        let r = lv.hi - lv.lo;
        let gap = fv.checked_sub(base)? as u128 * 1000;
        let k = (gap / (ct as u128 + lv.unit_ps as u128).max(1)).min(r as u128) as u64;
        if k == 0 || k < job.min_part.max(1).min(r) {
            return None;
        }
        *steals += 1;
        let hi = lanes[v].hi;
        lanes[v].hi = hi - k;
        let l = &mut lanes[d];
        l.lo = hi - k;
        l.hi = hi;
        let n = l.slice.min(k);
        l.lo += n;
        Some((hi - k, hi - k + n))
    }

    fn dispatch(&mut self, job: &Job, p: Plan, tuned: Strategy, backends: &mut [&mut dyn Backend]) -> Result<Report, FusionError> {
        let start = self.clock_ns;
        let mut now = start;
        let mut cpu_free = start;
        let mut lanes = [Lane::default(); MAX_DEV];
        let mut orphans: Queue<(u64, u64), ORPHANS> = Queue::new(ORPHANS);
        let mut c = [Cand { id: 0, unit_ps: 1, launch_ns: 0, power_mw: 0 }; MAX_DEV];
        let nc = self.cands(job, &mut c);
        let mut cursor = 0;
        for &d in &p.order[..p.devices] {
            let Some(cd) = c[..nc].iter().find(|x| x.id == d) else { continue };
            let l = &mut lanes[d];
            l.lo = cursor;
            l.hi = cursor + p.share[d];
            cursor = l.hi;
            l.unit_ps = cd.unit_ps;
            l.launch = cd.launch_ns;
            l.slice = slice_units(p.share[d], job, cd.unit_ps, cd.launch_ns);
            l.active = true;
            l.est_free = now;
        }
        let mut rep = Report {
            tuned,
            plan: p,
            makespan_ns: 0,
            energy_uj: 0,
            units: [0; MAX_DEV],
            steals: 0,
            faults: 0,
            messages: 0,
            sum: 0,
        };
        let mut done = 0u64;
        let order = {
            let mut o = [0usize; MAX_DEV];
            for (i, x) in o.iter_mut().enumerate() {
                *x = i;
            }
            o.sort_unstable_by_key(|&d| if lanes[d].active { lanes[d].unit_ps } else { u64::MAX });
            o
        };
        let nb = backends.len().min(MAX_DEV);
        while done < job.units {
            // 1. Invio: ogni corsia attiva riempie i suoi posti in volo.
            for &d in &order {
                if d >= nb {
                    continue;
                }
                while lanes[d].active && lanes[d].in_flight() < DEPTH {
                    let Some((a, b)) = self.take(d, now, job, &mut lanes, &mut orphans, &mut rep.steals) else { break };
                    let t = now.max(cpu_free);
                    cpu_free = t + crate::model::DISPATCH_NS;
                    let Some(slot) = self.slots[d].as_mut() else { break };
                    let seq = slot.fence.next_seq();
                    let msg = ToDevice::Run { seq, seed: job.seed, start: a, end: b, bytes_per_unit: job.bytes_per_unit };
                    match backends[d].send(t, msg) {
                        Ok(()) => {
                            rep.messages += 1;
                            let l = &mut lanes[d];
                            let est_end = (t + l.launch).max(l.est_free).saturating_add(run_ns(b - a, l.unit_ps));
                            l.est_free = est_end;
                            let deadline = t.saturating_add((est_end - t).saturating_mul(TIMEOUT_MULT)).saturating_add(TIMEOUT_SLACK_NS);
                            if let Some(f) = l.fl.iter_mut().find(|f| f.is_none()) {
                                *f = Some(Flight { seq, start: a, end: b, est_end, deadline });
                            }
                        }
                        Err(MkError::Full) => {
                            orphans.push((a, b)).map_err(|_| FusionError::Overflow)?;
                            break;
                        }
                        Err(MkError::Stopped) => {
                            orphans.push((a, b)).map_err(|_| FusionError::Overflow)?;
                            rep.faults += 1;
                            self.fault(d, &mut lanes, &mut orphans)?;
                            self.fallback(job, &mut lanes);
                        }
                    }
                }
            }
            // 2. Prossimo evento: un completamento o una scadenza.
            let mut next = u64::MAX;
            for d in 0..nb {
                if lanes[d].in_flight() == 0 {
                    continue;
                }
                if let Some(t) = backends[d].next_event() {
                    next = next.min(t);
                }
                for f in lanes[d].fl.iter().flatten() {
                    next = next.min(f.deadline);
                }
            }
            if next == u64::MAX {
                self.clock_ns = now;
                return Err(FusionError::AllDown { done });
            }
            now = now.max(next);
            // 3. Raccolta.
            for d in 0..nb {
                if lanes[d].in_flight() == 0 {
                    continue;
                }
                while let Some(ev) = backends[d].poll(now) {
                    match ev {
                        FromDevice::Done { seq, sum, start_ns, end_ns } => {
                            let l = &mut lanes[d];
                            let Some(i) = l.fl.iter().position(|f| matches!(f, Some(f) if f.seq == seq)) else { continue };
                            let Some(f) = l.fl[i].take() else { continue };
                            let n = f.end - f.start;
                            l.done += n;
                            let busy = end_ns.saturating_sub(start_ns);
                            l.busy_ns += busy;
                            done += n;
                            rep.sum = rep.sum.wrapping_add(sum);
                            rep.units[d] += n;
                            // Misura vera: corregge la corsia subito e il modello piano piano.
                            if n > 0 {
                                let obs = (busy as u128 * 1000 / n as u128) as u64;
                                if let Some(s) = self.slots[d].as_mut() {
                                    s.fence.signal(seq);
                                    let pred = s.measure.unit_ps(job.bytes_per_unit, s.spec.copy_engine).max(1);
                                    let c = (obs as u128 * CORR_ONE as u128 / pred as u128).min(64 * CORR_ONE as u128) as u64;
                                    s.corr = (s.corr - s.corr / 8 + c / 8).max(1);
                                }
                                l.unit_ps = ((l.unit_ps * 3 + obs) / 4).max(1);
                            }
                            // Le stime delle fette ancora in volo ripartono da adesso.
                            let mut est = now;
                            let mut rest = [None; DEPTH];
                            for (k, g) in l.fl.iter().flatten().enumerate() {
                                rest[k] = Some(*g);
                            }
                            rest.sort_unstable_by_key(|g| g.map_or(u64::MAX, |g| g.seq));
                            for g in rest.iter().flatten() {
                                est = est.saturating_add(run_ns(g.end - g.start, l.unit_ps));
                                if let Some(h) = l.fl.iter_mut().flatten().find(|h| h.seq == g.seq) {
                                    h.est_end = est;
                                }
                            }
                            l.est_free = est;
                        }
                        FromDevice::Failed { seq } => {
                            if lanes[d].fl.iter().flatten().any(|f| f.seq == seq) {
                                rep.faults += 1;
                                self.fault(d, &mut lanes, &mut orphans)?;
                                self.fallback(job, &mut lanes);
                                break;
                            }
                        }
                        FromDevice::Measured(_) => {}
                    }
                }
            }
            // 4. Scadenze: un dispositivo che non risponde è guasto.
            for d in 0..nb {
                if lanes[d].fl.iter().flatten().any(|f| now >= f.deadline) {
                    rep.faults += 1;
                    self.fault(d, &mut lanes, &mut orphans)?;
                    self.fallback(job, &mut lanes);
                }
            }
        }
        // Raccolta dei risultati da ogni dispositivo in più (stesso costo del modello).
        now = now.saturating_add(crate::model::sync_ns(rep.devices_used()));
        self.clock_ns = now;
        rep.makespan_ns = now - start;
        for (d, l) in lanes.iter().enumerate() {
            if let Some(s) = self.slots[d] {
                rep.energy_uj += energy_uj(s.measure.power_mw, l.busy_ns);
            }
        }
        Ok(rep)
    }
}

impl Microkernel for Coordinator {
    fn manifest(&self) -> Manifest {
        FUSION
    }
    fn status(&self) -> Status {
        if self.running { Status::Ready } else { Status::Stopped }
    }
    fn stats(&self) -> Stats {
        self.stats
    }
}
