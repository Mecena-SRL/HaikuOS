//! I core delle app: quanti thread può usare un'app lo decide il monolite (`ledger`), **quali core**
//! lo decide la federazione. Ogni thread ha un posto fisso (il suo indice): se la quota si
//! restringe escono gli ultimi thread, gli altri restano dove sono e quando torna a salire quelli
//! fermati riprendono con lo stesso indice, anche su core diversi.
use crate::fed::{Federation, Link};
use crate::pkg::{Task, Work, ANY_NODE};

pub const APPS: usize = 16;
pub const THREADS: usize = 8;

/// Un thread che gira senza sosta vuole un core intero (`Work::Whole`: mai due sullo stesso). Se i core grandi sono finiti si provano i piccoli, che per lo stesso tempo di CPU
/// fanno meno lavoro: 400 e 200 riempiono un core da 512 e uno da 256.
const LOADS: [u16; 3] = [800, 400, 200];

/// Core di un'app: `cpu[t]` = CPU logica del thread `t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cores {
    pub cpu: [Option<u16>; THREADS],
}

impl Cores {
    /// Dai core di una maschera, in ordine (senza federazione).
    pub fn from_mask(mask: u32) -> Cores {
        let mut c = Cores::default();
        for (s, b) in c.cpu.iter_mut().zip((0..32).filter(|b| mask & (1 << b) != 0)) {
            *s = Some(b);
        }
        c
    }

    pub fn mask(&self) -> u32 {
        self.cpu.iter().flatten().filter(|c| **c < 32).fold(0, |m, c| m | 1 << c)
    }

    pub fn len(&self) -> usize {
        self.cpu.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// (thread, CPU) dei thread che hanno un core.
    pub fn iter(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.cpu.iter().enumerate().filter_map(|(t, c)| c.map(|c| (t, c as usize)))
    }
}

pub struct AppCores {
    apps: [Cores; APPS],
}

impl Default for AppCores {
    fn default() -> Self {
        Self::new()
    }
}

impl AppCores {
    pub const fn new() -> AppCores {
        AppCores { apps: [Cores { cpu: [None; THREADS] }; APPS] }
    }

    fn id(app: u8, t: usize) -> u32 {
        (app as u32) << 8 | t as u32
    }

    fn free<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], app: u8, t: usize) {
        if self.apps[app as usize].cpu[t].take().is_some() {
            let _ = fed.end(links, Self::id(app, t));
        }
    }

    /// Porta l'app a `n` thread. Possono essere meno se i core liberi non bastano; `None` se `app`
    /// è fuori tabella.
    pub fn resize<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], app: u8, n: usize) -> Option<Cores> {
        let n = n.min(THREADS);
        let mut have = self.apps.get(app as usize)?.len();
        for t in (0..THREADS).rev() {
            if have > n && self.apps[app as usize].cpu[t].is_some() {
                self.free(fed, links, app, t);
                have -= 1;
            }
        }
        for t in 0..THREADS {
            if have >= n {
                break;
            }
            if self.apps[app as usize].cpu[t].is_some() {
                continue;
            }
            if self.place(fed, links, app, t).is_none() {
                break;
            }
            have += 1;
        }
        Some(self.apps[app as usize])
    }

    /// Un core per il thread `t` dell'app (quello che ha già, se ce l'ha). `None`: nessuno libero.
    pub fn place<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], app: u8, t: usize) -> Option<u16> {
        let have = *self.apps.get(app as usize)?.cpu.get(t)?;
        if have.is_none() {
            self.apps[app as usize].cpu[t] = self.one(fed, links, app, t);
        }
        self.apps[app as usize].cpu[t]
    }

    /// Il thread `t` lascia il suo core.
    pub fn leave<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], app: u8, t: usize) {
        if (app as usize) < APPS && t < THREADS {
            self.free(fed, links, app, t);
        }
    }

    /// Core del thread `t` secondo la federazione, all'ultimo `sync`.
    pub fn core_of(&self, app: u8, t: usize) -> Option<u16> {
        *self.apps.get(app as usize)?.cpu.get(t)?
    }

    /// Pacchetto del thread `t` secondo la federazione.
    pub fn package_of(&self, fed: &Federation, app: u8, t: usize) -> Option<u8> {
        self.core_of(app, t).and_then(|_| fed.where_is(Self::id(app, t))).map(|(p, _)| p)
    }

    /// Rilegge dalla federazione dove stanno i thread, dopo bilanciamenti e guasti. Chi è rimasto
    /// senza core smette di aspettare là: lo ricolloca chi chiama, con `place`, anche su un core piccolo.
    pub fn sync<L: Link>(&mut self, fed: &mut Federation, links: &mut [L]) {
        for app in 0..APPS {
            for t in 0..THREADS {
                if self.apps[app].cpu[t].is_some() {
                    let id = Self::id(app as u8, t);
                    self.apps[app].cpu[t] = fed.where_is(id).map(|(_, c)| c);
                    if self.apps[app].cpu[t].is_none() {
                        let _ = fed.end(links, id);
                    }
                }
            }
        }
    }

    /// Un core che nessun'altra app sta usando per il thread `t`.
    fn one<L: Link>(&self, fed: &mut Federation, links: &mut [L], app: u8, t: usize) -> Option<u16> {
        let id = Self::id(app, t);
        for load in LOADS {
            let task = Task { id, work: Work::Whole, group: app as u16 + 1, load, need: 0, node: ANY_NODE };
            if let Ok((_, cpu)) = fed.place(links, task) {
                if !self.apps.iter().any(|a| a.cpu.contains(&Some(cpu))) {
                    return Some(cpu);
                }
                let _ = fed.end(links, id);
            }
        }
        None
    }

    /// Riga `[cpu]` coi core dati all'app e su quanti processori stanno.
    pub fn report(&self, fed: &Federation, app: u8, out: &mut dyn FnMut(&str)) {
        let Some(a) = self.apps.get(app as usize) else { return };
        out("[cpu] app ");
        crate::boot::dec(app as u32, out);
        out(": core");
        let mut pkgs = 0u32;
        for (t, c) in a.iter() {
            out(" ");
            crate::boot::dec(c as u32, out);
            if let Some((p, _)) = fed.where_is(Self::id(app, t)) {
                pkgs |= 1 << p;
            }
        }
        out(", processori ");
        crate::boot::dec(pkgs.count_ones(), out);
        out("\n");
    }

    /// Il thread dell'app sul core `cpu` è finito: il core torna libero, gli altri thread restano.
    pub fn finished<L: Link>(&mut self, fed: &mut Federation, links: &mut [L], app: u8, cpu: u16) {
        if let Some(t) = self.apps.get(app as usize).and_then(|a| a.cpu.iter().position(|c| *c == Some(cpu))) {
            self.free(fed, links, app, t);
        }
    }
}
