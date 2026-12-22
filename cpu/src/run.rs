//! L'organizzatore: tiene i thread delle app sul core giusto **mentre girano**. Vive nel monolite; il
//! kernel chiama `step` a ogni battito (circa 1 ms) e dà solo tre azioni sui core veri (`Hw`): fai
//! partire o riprendi un thread, chiedi il core indietro, è finito?
//!
//! A ogni passo confronta dove i thread **sono** con dove la federazione li **vuole**, e corregge un
//! passo alla volta (ferma → aspetta → riprendi altrove). Non ci sono ordini da eseguire in fila: se
//! qualcosa cambia a metà, il passo dopo riparte da com'è la macchina in quel momento. Regole:
//!
//! 1. **Guasti**: un pacchetto fermo perde i thread, che riprendono dal punto in cui erano sugli altri
//!    processori; il suo microkernel viene fatto ripartire (al massimo `RESTARTS` volte) e torna in gioco.
//! 2. **Quote**: quanti thread può usare un'app lo dice il monolite a ogni passo; se la quota cala si
//!    fermano gli ultimi, se sale ripartono.
//! 3. **Carichi**: un thread alla volta passa dal processore carico a quello scarico, e da un fratello
//!    SMT o da un core piccolo a un core intero che si è liberato.
//! 4. **Turni**: più thread che core → ogni `QUANTUM` ms chi aspetta da più tempo prende il posto di un
//!    thread dell'app che occupa più core.
//! 5. **Core che non risponde**: se un thread non lascia il core entro `LOST_MS`, quel core non riceve
//!    più lavori finché non si fa vivo.
//! 6. **Attese**: un thread che non ha nulla da fare (`End::Idle`) lascia il core agli altri e non fa turni
//!    finché chi gli dà lavoro non lo sveglia (`wake`).

use crate::apps::{AppCores, APPS, THREADS};
use crate::fed::{Federation, Link, MAX_PKG};

/// Turno minimo (ms) prima di cedere il core a chi aspetta.
pub const QUANTUM: u64 = 20;
/// Periodo del bilanciamento e del governatore (ms).
pub const BALANCE_MS: u64 = 10;
/// Attesa prima di far ripartire il microkernel di un pacchetto guasto (ms), e quante volte.
pub const RESTART_MS: u64 = 250;
pub const RESTARTS: u8 = 3;
/// Un core che non restituisce il thread entro questo tempo (ms) è fuori servizio.
pub const LOST_MS: u64 = 2000;

/// Come un thread ha lasciato il core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Fermato: riprende dal punto in cui era.
    Paused,
    /// Non ha nulla da fare: aspetta `Organizer::wake`.
    Idle,
    /// Finito, con il suo esito.
    Done(u64),
}

/// I core veri, dal kernel.
pub trait Hw {
    /// Fa partire (o riprende) il thread `t` di `app` sulla CPU `cpu`. Falso se il core è occupato.
    fn start(&mut self, app: u8, t: usize, cpu: usize) -> bool;
    /// Chiede indietro la CPU: il thread si ferma tra poco.
    fn stop(&mut self, cpu: usize);
    /// Il thread che stava su `cpu` ha lasciato il core?
    fn ended(&mut self, cpu: usize) -> Option<End>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Off,
    /// Pronto a partire o a riprendere.
    Ready,
    /// Senza nulla da fare, in attesa di `wake`.
    Wait,
    /// Su un core. `asked` = quando gli è stato chiesto il core indietro.
    On { cpu: u16, asked: Option<u64>, lost: bool },
    Done(u64),
}

#[derive(Clone, Copy)]
struct Th {
    st: St,
    /// Da quando ha il core (anche se nel frattempo si è fermato da sé e riprende lì, come i turni
    /// brevi del core 0), o da quando ne aspetta uno.
    since: u64,
    /// Ripreso l'ultima volta.
    began: u64,
    /// Fermo solo per un momento: il core è ancora suo.
    keep: bool,
    /// Ultimo core usato.
    last: Option<u16>,
    /// Tempo totale sui core (ms): a parità di attesa passa chi ne ha avuto meno.
    ran: u64,
}

const OFF: Th = Th { st: St::Off, since: 0, began: 0, keep: false, last: None, ran: 0 };

impl Th {
    fn live(&self) -> bool {
        matches!(self.st, St::Ready | St::Wait | St::On { .. })
    }
    /// Vivo e con qualcosa da fare.
    fn busy(&self) -> bool {
        matches!(self.st, St::Ready | St::On { .. })
    }
}

/// Cosa ha fatto finora.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Thread ripresi su un core diverso da quello di prima.
    pub moves: u32,
    /// Turni ceduti a chi aspettava.
    pub turns: u32,
    /// Microkernel di pacchetto fatti ripartire.
    pub restarts: u32,
    /// Core che non hanno restituito il thread in tempo.
    pub lost: u32,
}

pub struct Organizer {
    th: [[Th; THREADS]; APPS],
    balanced: u64,
    /// Da quando il pacchetto è guasto, e quante volte è ripartito.
    down: [(Option<u64>, u8); MAX_PKG],
    paused: bool,
    /// Sveglie arrivate mentre nessun thread dell'app aspettava: valgono per la prossima attesa.
    woken: [bool; APPS],
    pub stats: Stats,
}

impl Default for Organizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Organizer {
    pub const fn new() -> Organizer {
        Organizer { th: [[OFF; THREADS]; APPS], balanced: 0, down: [(None, 0); MAX_PKG], paused: false, woken: [false; APPS], stats: Stats { moves: 0, turns: 0, restarts: 0, lost: 0 } }
    }

    /// Prende in carico `n` thread di `app` (partono al prossimo passo). Falso se l'app ne ha già.
    pub fn launch(&mut self, app: u8, n: usize, now: u64) -> bool {
        let Some(a) = self.th.get_mut(app as usize) else { return false };
        if n == 0 || n > THREADS || a.iter().any(|t| t.st != St::Off) {
            return false;
        }
        a[..n].fill(Th { st: St::Ready, since: now, ..OFF });
        self.woken[app as usize] = false;
        true
    }

    /// Un thread in più per un'app già in carico (lo ha chiesto lei): parte come gli altri. Falso se il
    /// posto `t` ha ancora un thread che sta uscendo: si riprova. Vero anche se l'app non c'è più.
    pub fn add(&mut self, app: u8, t: usize, now: u64) -> bool {
        let Some(a) = self.th.get_mut(app as usize).filter(|a| t < THREADS && a[0].st != St::Off) else { return true };
        if a[t].live() {
            return false;
        }
        a[t] = Th { st: St::Ready, since: now, ..OFF };
        true
    }

    /// Esiti dei thread di `app`, se sono finiti tutti: poi l'app è dimenticata.
    pub fn collect(&mut self, app: u8) -> Option<[Option<u64>; THREADS]> {
        let a = self.th.get_mut(app as usize)?;
        if a.iter().any(Th::live) || a[0].st == St::Off {
            return None;
        }
        let r = a.map(|t| if let St::Done(v) = t.st { Some(v) } else { None });
        *a = [OFF; THREADS];
        Some(r)
    }

    /// L'app si chiude: i thread fermi non ripartono (esito `code`); quelli sui core li ferma chi chiama.
    pub fn cancel<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], apps: &mut AppCores, app: u8, code: u64) {
        for t in 0..THREADS {
            if self.th.get(app as usize).is_some_and(|a| matches!(a[t].st, St::Ready | St::Wait)) {
                self.th[app as usize][t].st = St::Done(code);
                apps.leave(fed, links, app, t);
            }
        }
    }

    /// C'è lavoro per l'app: i suoi thread in attesa tornano pronti. Se nessuno aspetta ancora, la sveglia
    /// resta per il primo che si ferma: un evento arrivato mentre si fermava non va perso.
    pub fn wake(&mut self, app: u8, now: u64) {
        let Some(a) = self.th.get_mut(app as usize) else { return };
        let mut any = false;
        for t in a.iter_mut().filter(|t| t.st == St::Wait) {
            (t.st, t.since, any) = (St::Ready, now, true);
        }
        self.woken[app as usize] = !any && a.iter().any(Th::live);
    }

    /// Dimentica guasti e conti (dopo le prove d'avvio): i tentativi di ripartenza tornano interi.
    pub fn fresh(&mut self) {
        self.down = [(None, 0); MAX_PKG];
        self.stats = Stats::default();
    }

    /// `true`: tutti i thread lasciano i core e restano fermi (sospensione del computer).
    pub fn pause(&mut self, on: bool) {
        self.paused = on;
    }

    fn all(&self) -> impl Iterator<Item = (u8, usize, &Th)> {
        self.th.iter().enumerate().flat_map(|(a, x)| x.iter().enumerate().map(move |(t, th)| (a as u8, t, th)))
    }

    /// Thread su un core adesso.
    pub fn running(&self) -> usize {
        self.all().filter(|(_, _, t)| matches!(t.st, St::On { .. })).count()
    }

    /// Thread non ancora finiti di `app`.
    pub fn live(&self, app: u8) -> usize {
        self.th.get(app as usize).map_or(0, |a| a.iter().filter(|t| t.live()).count())
    }

    /// CPU su cui gira davvero il thread.
    pub fn cpu(&self, app: u8, t: usize) -> Option<u16> {
        match self.th.get(app as usize)?.get(t)?.st {
            St::On { cpu, .. } => Some(cpu),
            _ => None,
        }
    }

    /// Un passo. `quota(app, vivi)` = thread che il monolite concede adesso all'app, che ne ha `vivi`
    /// non finiti. Falso se non c'è nulla da organizzare.
    pub fn step<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], apps: &mut AppCores, hw: &mut dyn Hw, now: u64, quota: &mut dyn FnMut(u8, usize) -> usize) -> bool {
        self.gather(fed, links, apps, hw, now);
        if !self.all().any(|(_, _, t)| t.busy()) {
            return false;
        }
        fed.check(links);
        self.revive(fed, links, now);
        if now.saturating_sub(self.balanced) >= BALANCE_MS {
            self.balanced = now;
            if !fed.balance(links) {
                fed.improve(links);
            }
            fed.tick(links);
        }
        apps.sync(fed, links);
        let mut room = [0usize; APPS];
        for app in 0..APPS as u8 {
            let live = self.live(app);
            if live > 0 {
                let n = if self.paused { 0 } else { quota(app, live).min(live) };
                room[app as usize] = self.fit(fed, links, apps, app, n);
            }
        }
        self.assign(fed, links, apps, &mut room, now);
        self.apply(fed, links, apps, hw, now);
        true
    }

    /// Thread che hanno lasciato il core.
    fn gather<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], apps: &mut AppCores, hw: &mut dyn Hw, now: u64) {
        for app in 0..APPS {
            for t in 0..THREADS {
                let St::On { cpu, asked, lost } = self.th[app][t].st else { continue };
                let Some(e) = hw.ended(cpu as usize) else { continue };
                if lost {
                    fed.core_on(links, cpu); // si è fatto vivo
                }
                let th = &mut self.th[app][t];
                th.ran += now.saturating_sub(th.began);
                th.keep = asked.is_none();
                if !th.keep {
                    th.since = now;
                }
                th.st = match e {
                    End::Paused => St::Ready,
                    End::Idle => {
                        apps.leave(fed, links, app as u8, t);
                        (th.since, th.keep) = (now, false);
                        if core::mem::take(&mut self.woken[app]) { St::Ready } else { St::Wait }
                    }
                    End::Done(v) => {
                        apps.leave(fed, links, app as u8, t);
                        St::Done(v)
                    }
                };
            }
        }
    }

    /// Microkernel di pacchetto guasti: ripartono dopo `RESTART_MS`, poi il bilanciamento li riempie.
    fn revive<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], now: u64) {
        for p in 0..fed.packages() {
            let (since, tries) = &mut self.down[p];
            if fed.alive(p) {
                *since = None;
            } else if now.saturating_sub(*since.get_or_insert(now)) >= RESTART_MS && *tries < RESTARTS {
                *since = Some(now);
                *tries += 1;
                if links[p].restart() && fed.rejoin(links, p) {
                    self.stats.restarts += 1;
                }
            }
        }
    }

    /// Porta l'app ad al massimo `n` core (escono gli ultimi thread). Restituisce quanti può
    /// prenderne ancora.
    fn fit<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], apps: &mut AppCores, app: u8, n: usize) -> usize {
        let mut have = (0..THREADS).filter(|&t| apps.core_of(app, t).is_some()).count();
        for t in (0..THREADS).rev() {
            if have > n && apps.core_of(app, t).is_some() {
                apps.leave(fed, links, app, t);
                have -= 1;
            }
        }
        n - have
    }

    /// Un core a chi non ce l'ha, dal thread che aspetta da più tempo; se non ce n'è, il turno di un altro.
    fn assign<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], apps: &mut AppCores, room: &mut [usize; APPS], now: u64) {
        let mut seen = [0u32; APPS];
        while let Some((app, t, since, ready)) = self
            .all()
            .filter(|&(a, t, th)| th.busy() && seen[a as usize] & 1 << t == 0 && apps.core_of(a, t).is_none())
            .min_by_key(|&(a, t, th)| (th.st != St::Ready, th.since, th.ran, t, a))
            .map(|(a, t, th)| (a, t, th.since, th.st == St::Ready))
        {
            let a = app as usize;
            seen[a] |= 1 << t;
            if room[a] > 0 && apps.place(fed, links, app, t).is_some() {
                room[a] -= 1;
                continue;
            }
            if self.paused || !ready || now.saturating_sub(since) < QUANTUM {
                continue;
            }
            // Cede il posto un thread che ha già fatto il suo turno: della stessa app se la quota è
            // piena, altrimenti dell'app che occupa più core.
            let held = |a: u8| (0..THREADS).filter(|&t| apps.core_of(a, t).is_some()).count();
            let same = room[a] == 0;
            let Some((va, vt)) = self
                .all()
                .filter(|&(v, x, th)| (!same || v == app) && (matches!(th.st, St::On { asked: None, .. }) || (th.st == St::Ready && th.keep)) && now.saturating_sub(th.since) >= QUANTUM && apps.core_of(v, x).is_some() && held(v) >= held(app))
                .max_by_key(|&(v, _, th)| (held(v), core::cmp::Reverse(th.since)))
                .map(|(v, x, _)| (v, x))
            else {
                continue;
            };
            seen[va as usize] |= 1 << vt; // in questo passo non riprende il posto che lascia
            apps.leave(fed, links, va, vt);
            let v = &mut self.th[va as usize][vt];
            if v.st == St::Ready {
                (v.since, v.keep) = (now, false);
            }
            room[va as usize] += 1;
            if apps.place(fed, links, app, t).is_some() {
                room[a] -= 1;
                self.stats.turns += 1;
            } else if apps.place(fed, links, va, vt).is_some() {
                room[va as usize] -= 1;
            }
        }
    }

    /// Porta i core veri verso le scelte fatte.
    fn apply<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], apps: &AppCores, hw: &mut dyn Hw, now: u64) {
        for app in 0..APPS {
            for t in 0..THREADS {
                let want = apps.core_of(app as u8, t);
                let th = &mut self.th[app][t];
                match &mut th.st {
                    St::On { cpu, asked: None, .. } if want == Some(*cpu) => {}
                    St::On { cpu, asked, .. } if asked.is_none() => {
                        hw.stop(*cpu as usize);
                        *asked = Some(now);
                    }
                    St::On { cpu, asked: Some(at), lost } if !*lost && now.saturating_sub(*at) >= LOST_MS => {
                        *lost = true;
                        self.stats.lost += 1;
                        fed.core_off(links, *cpu);
                    }
                    St::Ready => {
                        // Il core può essere ancora del thread che sta uscendo: si riprova al prossimo passo.
                        let Some(c) = want else { continue };
                        if hw.start(app as u8, t, c as usize) {
                            self.stats.moves += th.last.is_some_and(|l| l != c) as u32;
                            let since = if th.keep && th.last == want { th.since } else { now };
                            *th = Th { st: St::On { cpu: c, asked: None, lost: false }, since, began: now, keep: false, last: want, ran: th.ran };
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}
