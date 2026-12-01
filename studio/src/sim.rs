//! Strategia in tempo reale e gestionale di città su griglia (vista isometrica).
//! Risorse (cibo, legno, pietra, oro), edifici con costo, dimensione, produzione, posti e tempo
//! di costruzione; lavoratori che raccolgono e costruiscono, soldati, torri; percorsi in ampiezza
//! a 8 direzioni; ondate di nemici; zone (abitazioni, botteghe, campi) collegate da strade al
//! municipio; felicità e tasse; obiettivi di vittoria e sconfitta.
//! Lo avvia il comando di evento `sim ID`; `Play` lo tiene in `Mode::Sim` fino alla fine.
//! Deterministico: niente tempo reale, un solo generatore xorshift.
//! Interfaccia e disegno: `simview.rs`.

use crate::model::*;
use crate::play::{Key, Rng};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Tick di gioco al secondo.
pub const TPS: u32 = 60;
/// Unità per cella delle posizioni delle unità.
pub const FX: i32 = 256;
/// Quanto porta un lavoratore per viaggio.
pub const CARRY: u16 = 10;
/// Tick per raccogliere un'unità di risorsa.
const GATHER: u16 = 45;
/// Secondi di un "mese": consumo di cibo, tasse, crescita.
pub const MONTH: u32 = 10;
/// Quantità di risorsa in una cella raccoglibile.
const AMOUNT: [(u8, u8, u16); 5] = [(b'T', 1, 80), (b'^', 2, 200), (b'*', 3, 150), (b'f', 0, 60), (b'~', 0, u16::MAX)];

/// Risorsa raccoglibile nella tile `ch` (indice in `RES`).
pub fn res_of(ch: u8) -> Option<u8> {
    AMOUNT.iter().find(|a| a.0 == ch).map(|a| a.1)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Task {
    Idle,
    Move(u16, u16),
    /// Raccoglie dalla cella.
    Gather(u16, u16),
    /// Porta il carico al deposito più vicino.
    Return,
    /// Costruisce l'edificio (id).
    Build(u32),
    /// Attacca un'unità (`false`) o un edificio (`true`) per id.
    Attack(u32, bool),
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub id: u32,
    pub def: usize,
    /// Posizione del centro in 1/256 di cella.
    pub x: i32,
    pub y: i32,
    pub hp: i32,
    pub foe: bool,
    pub task: Task,
    /// Celle da attraversare, l'ultima per prima.
    pub path: Vec<(u16, u16)>,
    pub carry: (u8, u16),
    pub cool: u16,
    pub work: u16,
    pub dir: Dir,
    pub walking: bool,
    /// Ultima cella di raccolta (per tornarci).
    pub spot: Option<(u16, u16)>,
    pub repath: u16,
}

impl Unit {
    pub fn cell(&self) -> (i32, i32) {
        (self.x.div_euclid(FX), self.y.div_euclid(FX))
    }
}

#[derive(Clone, Debug)]
pub struct Bld {
    pub id: u32,
    pub def: usize,
    pub x: u16,
    pub y: u16,
    pub hp: i32,
    /// Tick di lavoro fatti (finito a `build * TPS`).
    pub prog: u32,
    pub done: bool,
    /// Unità in addestramento (indici in `udefs`) e tick del primo.
    pub queue: Vec<usize>,
    pub qt: u32,
    /// Tick dall'ultima produzione, uno per voce di `produce`.
    pub timers: Vec<u32>,
    /// Collegato al municipio da una strada (o vicino a esso).
    pub linked: bool,
    pub cool: u16,
}

/// Dove va l'input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Map,
    Panel,
    /// Piazzamento dell'edificio (indice in `bdefs`).
    Place(usize),
}

/// Azione di un pulsante del pannello comandi.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Build(usize),
    Train(u32, usize),
    Speed,
    TaxUp,
    TaxDown,
    Idle,
    Army,
    Back,
}

#[derive(Clone, Debug)]
pub struct Btn {
    pub label: String,
    pub cost: [u32; 4],
    pub act: Act,
    /// Si può usare ora (risorse, posti).
    pub on: bool,
}

#[derive(Clone)]
pub struct Sim {
    pub id: String,
    pub name: String,
    pub map: Map,
    pub bdefs: Vec<BuildingDef>,
    pub udefs: Vec<UnitDef>,
    pub goals: Vec<Goal>,
    pub limit: u32,
    pub allow: Vec<usize>,
    pub waves: Vec<(u32, usize, u16)>,
    pub spawns: Vec<(u16, u16)>,
    pub music: String,
    /// Celle bloccate dal terreno.
    solid: Vec<bool>,
    /// Edificio che occupa la cella (id, 0 = nessuno).
    pub occ: Vec<u32>,
    /// Quantità rimasta nelle celle raccoglibili.
    amt: Vec<u16>,
    /// Strade collegate al municipio.
    pub road_ok: Vec<bool>,
    pub res: [u32; 4],
    pub citizens: u32,
    pub happy: i32,
    pub tax: u8,
    pub hungry: bool,
    pub blds: Vec<Bld>,
    pub units: Vec<Unit>,
    next_id: u32,
    /// Tick di gioco trascorsi.
    pub t: u32,
    /// 0 = pausa, 1, 2, 4.
    pub speed: u8,
    pub wave_i: usize,
    pub had_hall: bool,
    pub rng: Rng,
    /// Fine: `Some(true)` vinto, `Some(false)` perso.
    pub over: Option<bool>,
    // Interfaccia.
    pub focus: Focus,
    pub cur: (i32, i32),
    /// Centro della camera in 1/256 di cella.
    pub cam: (i32, i32),
    pub sel: Vec<u32>,
    pub sel_b: Option<u32>,
    pub btn: usize,
    pub msg: String,
    pub msg_t: u32,
    /// Mouse: posizione, inizio del trascinamento, bordo per lo scorrimento.
    pub mouse: (i32, i32),
    pub drag: Option<(i32, i32)>,
    pub edge: (i32, i32),
    /// Dimensioni dello schermo dell'ultimo disegno (per il mouse).
    pub screen: (i32, i32),
    /// Giocatore automatico (test, MCP, dimostrazione).
    pub bot: bool,
    // Ricerca dei percorsi: buffer riusati.
    mark: Vec<u32>,
    from: Vec<u32>,
    gen: u32,
}

impl core::fmt::Debug for Sim {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "Sim({})", self.id)
    }
}

/// Distanza di Chebyshev da (x, y) al rettangolo [x0, x0+w) × [y0, y0+h).
fn rdist(x: i32, y: i32, x0: i32, y0: i32, w: i32, h: i32) -> i32 {
    let dx = if x < x0 { x0 - x } else if x >= x0 + w { x - (x0 + w - 1) } else { 0 };
    let dy = if y < y0 { y0 - y } else if y >= y0 + h { y - (y0 + h - 1) } else { 0 };
    dx.max(dy)
}

fn afford(res: &[u32; 4], cost: &[u32; 4]) -> bool {
    (0..4).all(|i| res[i] >= cost[i])
}

/// Costo in testo breve: "legno 30, pietra 10".
pub fn cost_text(c: &[u32; 4]) -> String {
    let v: Vec<String> = (0..4).filter(|&i| c[i] > 0).map(|i| format!("{} {}", RES[i], c[i])).collect();
    if v.is_empty() {
        "gratis".into()
    } else {
        v.join(", ")
    }
}

impl Sim {
    /// Scenario `id` del progetto (None se manca lo scenario o la sua mappa).
    pub fn new(p: &Project, id: &str) -> Option<Sim> {
        let d = p.simdb.sim(id)?;
        let map = p.map(&d.map)?.clone();
        let n = map.w as usize * map.h as usize;
        let bdefs = p.simdb.buildings.clone();
        let udefs = p.simdb.units.clone();
        let bi = |b: &str| p.simdb.buildings.iter().position(|x| x.id == b);
        let ui = |u: &str| p.simdb.units.iter().position(|x| x.id == u);
        let solid = map.tiles.iter().map(|&c| p.solid(c)).collect();
        let amt = map.tiles.iter().map(|&c| AMOUNT.iter().find(|a| a.0 == c).map(|a| a.2).unwrap_or(0)).collect();
        let allow = if d.allow.is_empty() { (0..bdefs.len()).collect() } else { d.allow.iter().filter_map(|b| bi(b)).collect() };
        let mut s = Sim {
            id: d.id.clone(),
            name: d.name.clone(),
            goals: d.goals.clone(),
            limit: d.time,
            allow,
            waves: d.waves.iter().filter_map(|(t, u, k)| Some((*t, ui(u)?, *k))).collect(),
            spawns: d.spawns.clone(),
            music: d.music.clone(),
            solid,
            occ: vec![0; n],
            amt,
            road_ok: vec![false; n],
            res: d.res,
            citizens: 0,
            happy: 60,
            tax: d.tax,
            hungry: false,
            blds: Vec::new(),
            units: Vec::new(),
            next_id: 1,
            t: 0,
            speed: 1,
            wave_i: 0,
            had_hall: false,
            rng: Rng::new(0x51A7_0001),
            over: None,
            focus: Focus::Map,
            cur: (0, 0),
            cam: (0, 0),
            sel: Vec::new(),
            sel_b: None,
            btn: 0,
            msg: String::new(),
            msg_t: 0,
            mouse: (0, 0),
            drag: None,
            edge: (0, 0),
            screen: (0, 0),
            bot: false,
            mark: vec![0; n],
            from: vec![0; n],
            gen: 0,
            map,
            bdefs,
            udefs,
        };
        s.waves.sort_by_key(|w| w.0);
        for (b, x, y) in &d.places {
            if let Some(i) = bi(b) {
                if let Some(id) = s.put(i, *x as i32, *y as i32) {
                    let k = s.bi(id).unwrap();
                    s.finish(k);
                }
            }
        }
        for (u, x, y, foe) in &d.units {
            if let Some(i) = ui(u) {
                s.spawn(i, *x as i32, *y as i32, *foe);
            }
        }
        s.had_hall = s.blds.iter().any(|b| s.bdefs[b.def].hall);
        // Abitanti iniziali: metà dei posti.
        s.citizens = (s.cap().saturating_sub(s.own_units() as u32)) / 2;
        // Cursore davanti al municipio (non sopra: Invio lo selezionerebbe), camera sul municipio.
        let hall = s.blds.iter().find(|b| s.bdefs[b.def].hall).map(|b| (b.x as i32 + s.bdefs[b.def].w as i32 / 2, b.y as i32 + s.bdefs[b.def].h as i32 / 2, s.bdefs[b.def].h as i32));
        let c = hall.map(|(x, y, _)| (x, y)).or(s.units.iter().find(|u| !u.foe).map(|u| u.cell())).unwrap_or((0, 0));
        s.cur = hall.map(|(x, y, h)| (x, (y + h / 2 + 1).min(s.h() - 1))).unwrap_or(c);
        s.cam = (c.0 * FX + FX / 2, c.1 * FX + FX / 2);
        s.link();
        s.say(&format!("{}: {}", s.name, s.goals_text()));
        Some(s)
    }

    pub fn w(&self) -> i32 {
        self.map.w as i32
    }
    pub fn h(&self) -> i32 {
        self.map.h as i32
    }
    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.w() && y < self.h()).then(|| (y * self.w() + x) as usize)
    }
    /// Cella attraversabile: terreno libero e nessun edificio.
    pub fn passable(&self, x: i32, y: i32) -> bool {
        self.idx(x, y).is_some_and(|i| !self.solid[i] && self.occ[i] == 0)
    }
    /// Risorsa raccoglibile nella cella.
    pub fn resource(&self, x: i32, y: i32) -> Option<u8> {
        let i = self.idx(x, y)?;
        if self.amt[i] == 0 {
            return None;
        }
        res_of(self.map.tiles[i])
    }

    pub fn say(&mut self, m: &str) {
        self.msg = m.into();
        self.msg_t = 6 * 60;
    }

    pub fn secs(&self) -> u32 {
        self.t / TPS
    }

    pub fn bi(&self, id: u32) -> Option<usize> {
        self.blds.iter().position(|b| b.id == id)
    }
    pub fn ui(&self, id: u32) -> Option<usize> {
        self.units.iter().position(|u| u.id == id)
    }

    pub fn own_units(&self) -> usize {
        self.units.iter().filter(|u| !u.foe).count()
    }
    /// Popolazione: abitanti più unità proprie.
    pub fn pop(&self) -> u32 {
        self.citizens + self.own_units() as u32
    }
    /// Posti per la popolazione.
    pub fn cap(&self) -> u32 {
        let c: i32 = self.blds.iter().filter(|b| b.done && (self.bdefs[b.def].zone == Zone::No || b.linked)).map(|b| self.bdefs[b.def].pop as i32).sum();
        c.max(0) as u32
    }

    // ------------------------------------------------------------ oggetti

    /// Il rettangolo è libero per l'edificio `d`.
    pub fn can_place(&self, d: usize, x: i32, y: i32) -> bool {
        let b = &self.bdefs[d];
        if b.road {
            return self.passable(x, y) && self.map.tile(x, y) != Some(b',');
        }
        for j in 0..b.h as i32 {
            for i in 0..b.w as i32 {
                if !self.passable(x + i, y + j) || self.units.iter().any(|u| u.foe && u.cell() == (x + i, y + j)) {
                    return false;
                }
            }
        }
        true
    }

    /// Posa le fondamenta (o la strada). Ritorna l'id dell'edificio.
    fn put(&mut self, d: usize, x: i32, y: i32) -> Option<u32> {
        if !self.can_place(d, x, y) {
            return None;
        }
        let b = &self.bdefs[d];
        if b.road {
            self.map.set(x, y, b',');
            self.link();
            return Some(0);
        }
        let id = self.next_id;
        self.next_id += 1;
        for j in 0..b.h as i32 {
            for i in 0..b.w as i32 {
                let k = self.idx(x + i, y + j).unwrap();
                self.occ[k] = id;
            }
        }
        let timers = vec![0; b.produce.len()];
        self.blds.push(Bld { id, def: d, x: x as u16, y: y as u16, hp: (b.hp as i32 / 10).max(1), prog: 0, done: false, queue: Vec::new(), qt: 0, timers, linked: false, cool: 0 });
        if b.build == 0 {
            let k = self.blds.len() - 1;
            self.finish(k);
        }
        Some(id)
    }

    fn finish(&mut self, k: usize) {
        let b = &mut self.blds[k];
        let d = &self.bdefs[b.def];
        b.done = true;
        b.hp = d.hp as i32;
        b.prog = d.build as u32 * TPS;
        self.link();
    }

    /// Nuova unità nella cella libera più vicina a (x, y).
    pub fn spawn(&mut self, d: usize, x: i32, y: i32, foe: bool) -> Option<u32> {
        let (x, y) = self.near_free(x, y)?;
        let id = self.next_id;
        self.next_id += 1;
        let hp = self.udefs[d].hp as i32;
        self.units.push(Unit { id, def: d, x: x * FX + FX / 2, y: y * FX + FX / 2, hp, foe, task: Task::Idle, path: Vec::new(), carry: (0, 0), cool: 0, work: 0, dir: Dir::Down, walking: false, spot: None, repath: 0 });
        Some(id)
    }

    /// Cella attraversabile più vicina (a spirale).
    fn near_free(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        for r in 0i32..16 {
            for j in -r..=r {
                for i in -r..=r {
                    if (i.abs() == r || j.abs() == r) && self.passable(x + i, y + j) {
                        return Some((x + i, y + j));
                    }
                }
            }
        }
        None
    }

    /// Strade collegate al municipio e edifici collegati (in ampiezza sulle strade).
    fn link(&mut self) {
        let (w, h) = (self.w(), self.h());
        self.road_ok.iter_mut().for_each(|r| *r = false);
        let road = |s: &Sim, x: i32, y: i32| s.map.tile(x, y).is_some_and(|c| c == b',' || c == b'b');
        let mut q = VecDeque::new();
        for b in self.blds.iter().filter(|b| b.done && self.bdefs[b.def].hall) {
            let d = &self.bdefs[b.def];
            for y in b.y as i32 - 1..=b.y as i32 + d.h as i32 {
                for x in b.x as i32 - 1..=b.x as i32 + d.w as i32 {
                    if road(self, x, y) {
                        q.push_back((x, y));
                    }
                }
            }
        }
        while let Some((x, y)) = q.pop_front() {
            let Some(i) = self.idx(x, y) else { continue };
            if self.road_ok[i] {
                continue;
            }
            self.road_ok[i] = true;
            for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w && ny < h && road(self, nx, ny) {
                    q.push_back((nx, ny));
                }
            }
        }
        let halls: Vec<(i32, i32, i32, i32)> = self.blds.iter().filter(|b| self.bdefs[b.def].hall).map(|b| (b.x as i32, b.y as i32, self.bdefs[b.def].w as i32, self.bdefs[b.def].h as i32)).collect();
        for k in 0..self.blds.len() {
            let b = &self.blds[k];
            let d = &self.bdefs[b.def];
            let (x0, y0, bw, bh) = (b.x as i32, b.y as i32, d.w as i32, d.h as i32);
            let mut ok = d.hall || halls.iter().any(|&(hx, hy, hw, hh)| rdist(hx, hy, x0, y0, bw, bh) <= 1 || rdist(x0, y0, hx, hy, hw, hh) <= 1);
            if !ok {
                'a: for y in y0 - 1..=y0 + bh {
                    for x in x0 - 1..=x0 + bw {
                        let side = (x == x0 - 1 || x == x0 + bw) != (y == y0 - 1 || y == y0 + bh);
                        if side && self.idx(x, y).is_some_and(|i| self.road_ok[i]) {
                            ok = true;
                            break 'a;
                        }
                    }
                }
            }
            self.blds[k].linked = ok;
        }
    }

    // ------------------------------------------------------------ percorsi

    /// Percorso in ampiezza (8 direzioni, niente tagli d'angolo) dalla cella dell'unità fino a una
    /// cella entro `r` dal rettangolo; vuoto se ci si è già. `None` se irraggiungibile.
    fn find(&mut self, from: (i32, i32), x0: i32, y0: i32, w: i32, h: i32, r: i32) -> Option<Vec<(u16, u16)>> {
        if rdist(from.0, from.1, x0, y0, w, h) <= r {
            return Some(Vec::new());
        }
        let (mw, mh) = (self.w(), self.h());
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 {
            self.mark.iter_mut().for_each(|m| *m = 0);
            self.gen = 1;
        }
        let g = self.gen;
        let start = self.idx(from.0, from.1)?;
        let mut q = VecDeque::with_capacity(256);
        self.mark[start] = g;
        q.push_back((from.0, from.1));
        const D: [(i32, i32); 8] = [(0, 1), (1, 0), (0, -1), (-1, 0), (1, 1), (1, -1), (-1, 1), (-1, -1)];
        let mut steps = 0;
        while let Some((x, y)) = q.pop_front() {
            steps += 1;
            if steps > 20_000 {
                break;
            }
            for (dx, dy) in D {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= mw || ny >= mh {
                    continue;
                }
                let ni = (ny * mw + nx) as usize;
                if self.mark[ni] == g || !self.passable(nx, ny) {
                    continue;
                }
                if dx != 0 && dy != 0 && (!self.passable(x + dx, y) || !self.passable(x, y + dy)) {
                    continue;
                }
                self.mark[ni] = g;
                self.from[ni] = (y * mw + x) as u32;
                if rdist(nx, ny, x0, y0, w, h) <= r {
                    let mut path = Vec::new();
                    let mut c = ni;
                    while c != start {
                        path.push(((c as i32 % mw) as u16, (c as i32 / mw) as u16));
                        c = self.from[c] as usize;
                    }
                    return Some(path);
                }
                q.push_back((nx, ny));
            }
        }
        None
    }

    /// Manda l'unità `k` verso il rettangolo (entro `r`). `false` se non si arriva.
    fn route(&mut self, k: usize, x0: i32, y0: i32, w: i32, h: i32, r: i32) -> bool {
        let from = self.units[k].cell();
        match self.find(from, x0, y0, w, h, r) {
            Some(p) => {
                self.units[k].path = p;
                true
            }
            None => {
                self.units[k].path.clear();
                false
            }
        }
    }

    // ------------------------------------------------------------ ordini

    /// Ordine all'unità `k` sulla cella (x, y): attacca, raccoglie, costruisce o va.
    pub fn order(&mut self, k: usize, x: i32, y: i32) {
        let u = &self.units[k];
        let worker = self.udefs[u.def].worker;
        let foe_here = self.units.iter().find(|f| f.foe != u.foe && f.cell() == (x, y)).map(|f| f.id);
        let bld = self.idx(x, y).map(|i| self.occ[i]).filter(|&b| b != 0);
        let task = if let Some(f) = foe_here {
            Task::Attack(f, false)
        } else if let (true, Some(b)) = (worker, bld) {
            match self.bi(b) {
                Some(bk) if !self.blds[bk].done => Task::Build(b),
                _ if self.units[k].carry.1 > 0 => Task::Return,
                _ => Task::Move(x as u16, y as u16),
            }
        } else if worker && self.resource(x, y).is_some() {
            Task::Gather(x as u16, y as u16)
        } else {
            Task::Move(x as u16, y as u16)
        };
        self.set_task(k, task);
    }

    fn set_task(&mut self, k: usize, t: Task) {
        let u = &mut self.units[k];
        u.task = t;
        u.path.clear();
        u.repath = 0;
        u.work = 0;
        if let Task::Gather(x, y) = t {
            u.spot = Some((x, y));
        }
    }

    /// Ordina a tutte le unità selezionate.
    pub fn order_sel(&mut self, x: i32, y: i32) {
        let ids = self.sel.clone();
        let mut n = 0;
        for id in ids {
            if let Some(k) = self.ui(id) {
                // Le unità si spargono un poco intorno al punto scelto.
                let (ox, oy) = if matches!(self.units[k].task, Task::Idle | Task::Move(..)) && n > 0 { ((n % 3) - 1, (n / 3 % 3) - 1) } else { (0, 0) };
                self.order(k, x, y);
                if let Task::Move(..) = self.units[k].task {
                    if self.passable(x + ox, y + oy) {
                        self.units[k].task = Task::Move((x + ox) as u16, (y + oy) as u16);
                    }
                }
                n += 1;
            }
        }
    }

    /// Piazza l'edificio `d` in (x, y) pagando il costo; i lavoratori selezionati (o il più vicino
    /// libero) vanno a costruirlo.
    pub fn place(&mut self, d: usize, x: i32, y: i32) -> bool {
        let cost = self.bdefs[d].cost;
        if !afford(&self.res, &cost) {
            self.say("Risorse insufficienti.");
            return false;
        }
        let Some(id) = self.put(d, x, y) else {
            self.say("Qui non si può costruire.");
            return false;
        };
        for i in 0..4 {
            self.res[i] -= cost[i];
        }
        if id == 0 {
            return true;
        }
        let k = self.bi(id).unwrap();
        if self.blds[k].done {
            return true;
        }
        let mut ws: Vec<usize> = self.sel.iter().filter_map(|&s| self.ui(s)).filter(|&u| self.udefs[self.units[u].def].worker).collect();
        if ws.is_empty() {
            let (cx, cy) = (x * FX, y * FX);
            let near = (0..self.units.len())
                .filter(|&u| !self.units[u].foe && self.udefs[self.units[u].def].worker)
                .min_by_key(|&u| (!matches!(self.units[u].task, Task::Idle) as i32, (self.units[u].x - cx).abs() + (self.units[u].y - cy).abs()));
            ws.extend(near);
        }
        for u in ws {
            self.set_task(u, Task::Build(id));
        }
        true
    }

    /// Mette in coda l'unità `u` nell'edificio `b` pagando il costo.
    pub fn train(&mut self, b: u32, u: usize) -> bool {
        let Some(k) = self.bi(b) else { return false };
        let cost = self.udefs[u].cost;
        if !self.blds[k].done {
            return false;
        }
        if !afford(&self.res, &cost) {
            self.say("Risorse insufficienti.");
            return false;
        }
        let queued: usize = self.blds.iter().map(|b| b.queue.len()).sum();
        if self.pop() + queued as u32 >= self.cap().max(1) && self.citizens == 0 {
            self.say("Servono case: popolazione al massimo.");
            return false;
        }
        for i in 0..4 {
            self.res[i] -= cost[i];
        }
        self.blds[k].queue.push(u);
        true
    }

    // ------------------------------------------------------------ tempo

    /// Un tick dello schermo: la simulazione avanza `speed` passi.
    pub fn tick(&mut self) {
        self.msg_t = self.msg_t.saturating_sub(1);
        // Scorrimento della camera ai bordi (mouse).
        if self.edge != (0, 0) {
            let (mw, mh) = (self.w() * FX, self.h() * FX);
            self.cam.0 = (self.cam.0 + (self.edge.0 + self.edge.1) * FX / 12).clamp(0, mw);
            self.cam.1 = (self.cam.1 + (self.edge.1 - self.edge.0) * FX / 12).clamp(0, mh);
        }
        if self.over.is_some() {
            return;
        }
        for _ in 0..self.speed {
            self.step();
            if self.over.is_some() {
                break;
            }
        }
    }

    fn step(&mut self) {
        self.t += 1;
        if self.bot && self.t % 30 == 0 {
            self.auto();
        }
        for k in 0..self.units.len() {
            self.unit_step(k);
        }
        self.units.retain(|u| u.hp > 0);
        let units = &self.units;
        self.sel.retain(|&id| units.iter().any(|u| u.id == id));
        self.bld_step();
        if self.t % TPS == 0 {
            self.second();
        }
    }

    fn bld_step(&mut self) {
        let mut spawn: Vec<(usize, i32, i32)> = Vec::new();
        let mut gain = [0u32; 4];
        let happy = self.happy;
        for b in &mut self.blds {
            if !b.done {
                continue;
            }
            let d = &self.bdefs[b.def];
            if d.zone == Zone::No || b.linked {
                for (i, &(r, n, every)) in d.produce.iter().enumerate() {
                    b.timers[i] += 1;
                    // Città scontenta: si lavora a metà.
                    let every = every as u32 * TPS * if happy < 30 { 2 } else { 1 };
                    if b.timers[i] >= every {
                        b.timers[i] = 0;
                        gain[r as usize] += n as u32;
                    }
                }
            }
            if let Some(&u) = b.queue.first() {
                b.qt += 1;
                if b.qt >= self.udefs[u].time as u32 * TPS {
                    b.qt = 0;
                    b.queue.remove(0);
                    spawn.push((u, b.x as i32 + d.w as i32 / 2, b.y as i32 + d.h as i32));
                }
            }
        }
        for i in 0..4 {
            self.res[i] = self.res[i].saturating_add(gain[i]);
        }
        for (u, x, y) in spawn {
            if self.citizens > 0 {
                self.citizens -= 1; // un abitante diventa lavoratore o soldato
            }
            if let Some(id) = self.spawn(u, x, y, false) {
                let name = self.udefs[u].name.clone();
                self.say(&format!("Pronto: {name}."));
                let k = self.ui(id).unwrap();
                if self.udefs[u].worker && !self.bot {
                    self.auto_gather(k);
                }
            }
        }
    }

    /// Ogni secondo: torri, nemici, ondate, mese, obiettivi.
    fn second(&mut self) {
        let sec = self.secs();
        // Torri.
        for k in 0..self.blds.len() {
            let b = &self.blds[k];
            let d = &self.bdefs[b.def];
            if !b.done || d.atk == 0 {
                continue;
            }
            let (x0, y0, w, h) = (b.x as i32, b.y as i32, d.w as i32, d.h as i32);
            let (atk, r) = (d.atk as i32, d.range as i32);
            if let Some(f) = self.units.iter_mut().filter(|u| u.foe).find(|u| {
                let (x, y) = u.cell();
                rdist(x, y, x0, y0, w, h) <= r
            }) {
                f.hp -= atk;
            }
        }
        // Ondate.
        while self.wave_i < self.waves.len() && self.waves[self.wave_i].0 <= sec {
            let (_, u, n) = self.waves[self.wave_i];
            let sp = if self.spawns.is_empty() { (self.w() as u16 - 2, 1) } else { self.spawns[self.wave_i % self.spawns.len()] };
            for _ in 0..n {
                self.spawn(u, sp.0 as i32, sp.1 as i32, true);
            }
            self.wave_i += 1;
            let name = self.udefs[u].name.clone();
            self.say(&format!("Attacco! {name} x{n} in arrivo."));
        }
        if sec % 2 == 0 {
            self.link();
        }
        if sec > 0 && sec % MONTH == 0 {
            self.month();
        }
        self.judge();
    }

    /// Consumo di cibo, tasse, felicità, crescita della popolazione.
    fn month(&mut self) {
        let pop = self.pop();
        let eat = (pop + 4) / 5;
        self.hungry = self.res[0] < eat;
        self.res[0] = self.res[0].saturating_sub(eat);
        self.res[3] += self.citizens * self.tax as u32 / 8;
        let services: i32 = self.blds.iter().filter(|b| b.done).map(|b| self.bdefs[b.def].happy as i32).sum::<i32>().clamp(-30, 30);
        self.happy = (55 + services - self.tax as i32 * 6 + if self.tax == 0 { 5 } else { 0 } - if self.hungry { 30 } else { 0 }).clamp(0, 100);
        let cap = self.cap();
        if !self.hungry && self.happy >= 40 && pop < cap {
            self.citizens += ((cap - pop) / 3).max(1);
        } else if self.hungry || self.happy < 20 {
            self.citizens -= (self.citizens / 8).max(1).min(self.citizens);
            self.say("La gente se ne va: serve cibo o meno tasse.");
        }
        let units = self.own_units() as u32;
        if self.citizens + units > cap {
            self.citizens = cap.saturating_sub(units);
        }
    }

    pub fn goal_met(&self, g: &Goal) -> bool {
        match g {
            Goal::Pop(n) => self.pop() >= *n,
            Goal::Res(r, n) => self.res[*r as usize] >= *n,
            Goal::Build(b) => self.blds.iter().any(|x| x.done && self.bdefs[x.def].id == *b),
            Goal::Waves => self.wave_i >= self.waves.len() && !self.units.iter().any(|u| u.foe),
        }
    }

    pub fn goal_text(&self, g: &Goal) -> String {
        match g {
            Goal::Pop(n) => format!("Popolazione {}/{n}", self.pop().min(*n)),
            Goal::Res(r, n) => format!("{} {}/{n}", ["Cibo", "Legno", "Pietra", "Oro"][*r as usize], self.res[*r as usize].min(*n)),
            Goal::Build(b) => {
                let name = self.bdefs.iter().find(|d| d.id == *b).map(|d| d.name.as_str()).unwrap_or(b);
                format!("Costruisci: {name}")
            }
            Goal::Waves => format!("Resisti alle ondate {}/{}", self.wave_i, self.waves.len()),
        }
    }

    pub fn goals_text(&self) -> String {
        let v: Vec<String> = self.goals.iter().map(|g| self.goal_text(g)).collect();
        v.join(", ")
    }

    fn judge(&mut self) {
        let hall = self.blds.iter().any(|b| self.bdefs[b.def].hall);
        let mine = self.own_units() > 0 || !self.blds.is_empty();
        if (self.had_hall && !hall) || !mine {
            self.over = Some(false);
            self.say("Il villaggio è caduto.");
        } else if self.limit > 0 && self.secs() >= self.limit && !self.goals.iter().all(|g| self.goal_met(g)) {
            self.over = Some(false);
            self.say("Tempo scaduto.");
        } else if !self.goals.is_empty() && self.goals.iter().all(|g| self.goal_met(g)) {
            self.over = Some(true);
            self.say("Obiettivi raggiunti!");
        }
    }

    // ------------------------------------------------------------ unità

    /// Muove l'unità lungo il percorso; `true` se è ferma (arrivata o senza strada).
    fn walk(&mut self, k: usize) -> bool {
        let sp = self.udefs[self.units[k].def].speed as i32 * FX / 600;
        let u = &mut self.units[k];
        let Some(&(nx, ny)) = u.path.last() else {
            u.walking = false;
            return true;
        };
        let (tx, ty) = (nx as i32 * FX + FX / 2, ny as i32 * FX + FX / 2);
        let (dx, dy) = (tx - u.x, ty - u.y);
        let d = dx.abs().max(dy.abs());
        u.walking = true;
        u.dir = if dx.abs() > dy.abs() {
            if dx > 0 {
                Dir::Right
            } else {
                Dir::Left
            }
        } else if dy > 0 {
            Dir::Down
        } else {
            Dir::Up
        };
        if d <= sp.max(1) {
            u.x = tx;
            u.y = ty;
            u.path.pop();
        } else {
            u.x += dx * sp.max(1) / d;
            u.y += dy * sp.max(1) / d;
        }
        false
    }

    fn unit_step(&mut self, k: usize) {
        if self.units[k].hp <= 0 {
            return;
        }
        self.units[k].cool = self.units[k].cool.saturating_sub(1);
        let task = self.units[k].task;
        match task {
            Task::Idle => {
                self.units[k].walking = false;
                if self.t % 20 == k as u32 % 20 {
                    self.look_for_fight(k);
                }
            }
            Task::Move(x, y) => {
                if self.units[k].path.is_empty() {
                    if self.units[k].cell() == (x as i32, y as i32) || !self.route(k, x as i32, y as i32, 1, 1, 0) {
                        self.units[k].task = Task::Idle;
                        return;
                    }
                }
                if self.walk(k) {
                    self.units[k].task = Task::Idle;
                }
            }
            Task::Gather(x, y) => self.gather_step(k, x as i32, y as i32),
            Task::Return => self.return_step(k),
            Task::Build(b) => {
                let Some(bk) = self.bi(b) else {
                    self.units[k].task = Task::Idle;
                    return;
                };
                if self.blds[bk].done {
                    self.units[k].task = Task::Idle;
                    self.after_build(k);
                    return;
                }
                let (bx, by, d) = (self.blds[bk].x as i32, self.blds[bk].y as i32, self.blds[bk].def);
                let (w, h) = (self.bdefs[d].w as i32, self.bdefs[d].h as i32);
                let (cx, cy) = self.units[k].cell();
                if rdist(cx, cy, bx, by, w, h) <= 1 {
                    self.units[k].walking = false;
                    self.units[k].path.clear();
                    let b = &mut self.blds[bk];
                    b.prog += 1;
                    let total = self.bdefs[d].build as u32 * TPS;
                    b.hp = (self.bdefs[d].hp as u32 * b.prog / total.max(1)).max(1) as i32;
                    if b.prog >= total {
                        self.finish(bk);
                        let name = self.bdefs[d].name.clone();
                        self.say(&format!("Finito: {name}."));
                    }
                } else if self.units[k].path.is_empty() {
                    if !self.route(k, bx, by, w, h, 1) {
                        self.units[k].task = Task::Idle;
                    }
                } else {
                    self.walk(k);
                }
            }
            Task::Attack(id, bld) => self.attack_step(k, id, bld),
        }
    }

    /// Dopo una costruzione il lavoratore torna a raccogliere (se lo faceva).
    fn after_build(&mut self, k: usize) {
        if let Some((x, y)) = self.units[k].spot {
            if self.resource(x as i32, y as i32).is_some() {
                self.set_task(k, Task::Gather(x, y));
                return;
            }
        }
        if !self.bot {
            self.auto_gather(k);
        }
    }

    /// Raccoglie la risorsa più vicina, preferendo il legno.
    fn auto_gather(&mut self, k: usize) {
        for r in [1u8, 0, 2, 3] {
            if let Some((x, y)) = self.nearest_res(self.units[k].cell(), r, 12) {
                self.set_task(k, Task::Gather(x as u16, y as u16));
                return;
            }
        }
    }

    /// Cella con la risorsa `r` più vicina (entro `max` celle).
    pub fn nearest_res(&self, from: (i32, i32), r: u8, max: i32) -> Option<(i32, i32)> {
        let mut best: Option<(i32, (i32, i32))> = None;
        for y in (from.1 - max).max(0)..(from.1 + max + 1).min(self.h()) {
            for x in (from.0 - max).max(0)..(from.0 + max + 1).min(self.w()) {
                if self.resource(x, y) == Some(r) {
                    // Deve avere un vicino attraversabile.
                    let open = (-1..=1).any(|j| (-1..=1).any(|i| self.passable(x + i, y + j)));
                    let d = (x - from.0).abs().max((y - from.1).abs());
                    if open && best.is_none_or(|b| d < b.0) {
                        best = Some((d, (x, y)));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    fn gather_step(&mut self, k: usize, x: i32, y: i32) {
        let Some(r) = self.resource(x, y) else {
            // Esaurita: la cella più vicina dello stesso tipo, altrimenti a casa.
            let kind = self.units[k].carry.0;
            let res = res_of(self.map.tile(x, y).unwrap_or(b'.')).unwrap_or(kind);
            match self.nearest_res((x, y), res, 10) {
                Some((nx, ny)) => self.set_task(k, Task::Gather(nx as u16, ny as u16)),
                None => self.units[k].task = if self.units[k].carry.1 > 0 { Task::Return } else { Task::Idle },
            }
            return;
        };
        let u = &self.units[k];
        if u.carry.1 > 0 && u.carry.0 != r {
            self.units[k].carry = (r, 0);
        }
        if self.units[k].carry.1 >= CARRY {
            self.units[k].task = Task::Return;
            self.units[k].path.clear();
            return;
        }
        let (cx, cy) = self.units[k].cell();
        if rdist(cx, cy, x, y, 1, 1) <= 1 {
            let u = &mut self.units[k];
            u.walking = false;
            u.path.clear();
            u.work += 1;
            if u.work >= GATHER {
                u.work = 0;
                u.carry = (r, u.carry.1 + 1);
                let i = (y * self.map.w as i32 + x) as usize;
                if self.amt[i] != u16::MAX {
                    self.amt[i] -= 1;
                    if self.amt[i] == 0 {
                        let left = match self.map.tiles[i] {
                            b'^' | b'*' => b'g',
                            _ => b'.',
                        };
                        self.map.tiles[i] = left;
                        self.solid[i] = false;
                    }
                }
            }
        } else if self.units[k].path.is_empty() {
            if !self.route(k, x, y, 1, 1, 1) {
                // Irraggiungibile: un'altra cella.
                self.amt_skip(k, x, y, r);
            }
        } else {
            self.walk(k);
        }
    }

    fn amt_skip(&mut self, k: usize, x: i32, y: i32, r: u8) {
        let from = self.units[k].cell();
        let alt = self.nearest_res(from, r, 10).filter(|&c| c != (x, y));
        match alt {
            Some((nx, ny)) if self.units[k].repath < 3 => {
                self.units[k].repath += 1;
                self.units[k].task = Task::Gather(nx as u16, ny as u16);
                self.units[k].spot = Some((nx as u16, ny as u16));
            }
            _ => self.units[k].task = Task::Idle,
        }
    }

    /// Deposito finito più vicino: (x, y, w, h).
    fn store_near(&self, from: (i32, i32)) -> Option<(i32, i32, i32, i32)> {
        self.blds
            .iter()
            .filter(|b| b.done && (self.bdefs[b.def].store || self.bdefs[b.def].hall))
            .map(|b| (b.x as i32, b.y as i32, self.bdefs[b.def].w as i32, self.bdefs[b.def].h as i32))
            .min_by_key(|&(x, y, w, h)| rdist(from.0, from.1, x, y, w, h))
    }

    fn return_step(&mut self, k: usize) {
        let from = self.units[k].cell();
        let Some((x, y, w, h)) = self.store_near(from) else {
            self.units[k].task = Task::Idle;
            return;
        };
        if rdist(from.0, from.1, x, y, w, h) <= 1 {
            let (r, n) = self.units[k].carry;
            self.res[r as usize] += n as u32;
            self.units[k].carry = (r, 0);
            self.units[k].path.clear();
            match self.units[k].spot {
                Some((sx, sy)) => self.units[k].task = Task::Gather(sx, sy),
                None => self.units[k].task = Task::Idle,
            }
        } else if self.units[k].path.is_empty() {
            if !self.route(k, x, y, w, h, 1) {
                self.units[k].task = Task::Idle;
            }
        } else {
            self.walk(k);
        }
    }

    /// Unità in attesa: soldati e nemici cercano un bersaglio vicino.
    fn look_for_fight(&mut self, k: usize) {
        let u = &self.units[k];
        let d = &self.udefs[u.def];
        if d.worker && !u.foe {
            return;
        }
        let (cx, cy) = u.cell();
        let reach = if u.foe { 6 } else { 6 };
        let near = self
            .units
            .iter()
            .filter(|o| o.foe != u.foe && o.hp > 0)
            .map(|o| {
                let (x, y) = o.cell();
                ((x - cx).abs().max((y - cy).abs()), o.id)
            })
            .min();
        if let Some((dist, id)) = near {
            if dist <= reach {
                self.set_task(k, Task::Attack(id, false));
                return;
            }
        }
        if u.foe {
            // I nemici puntano all'edificio più vicino.
            if let Some(b) = self.blds.iter().min_by_key(|b| rdist(cx, cy, b.x as i32, b.y as i32, self.bdefs[b.def].w as i32, self.bdefs[b.def].h as i32)) {
                let id = b.id;
                self.set_task(k, Task::Attack(id, true));
            } else if let Some((_, id)) = near {
                self.set_task(k, Task::Attack(id, false));
            }
        }
    }

    fn attack_step(&mut self, k: usize, id: u32, bld: bool) {
        let (cx, cy) = self.units[k].cell();
        let range = self.udefs[self.units[k].def].range as i32;
        let target = if bld {
            self.bi(id).map(|b| {
                let d = &self.bdefs[self.blds[b].def];
                (self.blds[b].x as i32, self.blds[b].y as i32, d.w as i32, d.h as i32)
            })
        } else {
            self.ui(id).map(|t| {
                let (x, y) = self.units[t].cell();
                (x, y, 1, 1)
            })
        };
        let Some((x, y, w, h)) = target else {
            self.units[k].task = Task::Idle;
            self.units[k].path.clear();
            self.look_for_fight(k);
            return;
        };
        if rdist(cx, cy, x, y, w, h) <= range {
            self.units[k].walking = false;
            self.units[k].path.clear();
            if self.units[k].cool == 0 {
                self.units[k].cool = TPS as u16;
                let atk = self.udefs[self.units[k].def].atk as i32;
                if bld {
                    let b = self.bi(id).unwrap();
                    self.blds[b].hp -= atk;
                    if self.blds[b].hp <= 0 {
                        self.raze(b);
                    }
                } else {
                    let t = self.ui(id).unwrap();
                    self.units[t].hp -= atk;
                    // Chi è colpito risponde.
                    if matches!(self.units[t].task, Task::Idle | Task::Gather(..) | Task::Return | Task::Build(..)) && !(self.udefs[self.units[t].def].worker && !self.units[t].foe) {
                        let me = self.units[k].id;
                        self.set_task(t, Task::Attack(me, false));
                    }
                }
            }
            return;
        }
        // Un nemico che passa vicino a un difensore si gira a combattere.
        if self.units[k].foe && bld && self.t % 30 == 0 {
            let near = self.units.iter().any(|o| !o.foe && !self.udefs[o.def].worker && {
                let (x, y) = o.cell();
                (x - cx).abs().max((y - cy).abs()) <= 3
            });
            if near {
                self.units[k].task = Task::Idle;
                self.look_for_fight(k);
                return;
            }
        }
        self.units[k].repath = self.units[k].repath.saturating_sub(1);
        if self.units[k].path.is_empty() || (!bld && self.units[k].repath == 0) {
            self.units[k].repath = 30;
            if !self.route(k, x, y, w, h, range) {
                self.units[k].task = Task::Idle;
                return;
            }
        }
        self.walk(k);
    }

    /// Edificio distrutto.
    fn raze(&mut self, b: usize) {
        let id = self.blds[b].id;
        for o in self.occ.iter_mut() {
            if *o == id {
                *o = 0;
            }
        }
        let name = self.bdefs[self.blds[b].def].name.clone();
        self.blds.remove(b);
        if self.sel_b == Some(id) {
            self.sel_b = None;
        }
        self.say(&format!("Distrutto: {name}!"));
        self.link();
    }

    // ------------------------------------------------------------ interfaccia

    /// Pulsanti del pannello comandi per la selezione corrente.
    pub fn buttons(&self) -> Vec<Btn> {
        let mut v = Vec::new();
        let room = self.pop() < self.cap() || self.citizens > 0;
        if let Some(b) = self.sel_b.and_then(|id| self.bi(id)) {
            let bl = &self.blds[b];
            for t in &self.bdefs[bl.def].train {
                if let Some(u) = self.udefs.iter().position(|d| d.id == *t) {
                    let d = &self.udefs[u];
                    v.push(Btn { label: format!("Addestra {}", d.name), cost: d.cost, act: Act::Train(bl.id, u), on: bl.done && room && afford(&self.res, &d.cost) });
                }
            }
            v.push(Btn { label: "Indietro".into(), cost: [0; 4], act: Act::Back, on: true });
            return v;
        }
        for &d in &self.allow {
            let b = &self.bdefs[d];
            v.push(Btn { label: b.name.clone(), cost: b.cost, act: Act::Build(d), on: afford(&self.res, &b.cost) });
        }
        let sp = match self.speed {
            0 => "Pausa",
            1 => "Velocità x1",
            2 => "Velocità x2",
            _ => "Velocità x4",
        };
        v.push(Btn { label: sp.into(), cost: [0; 4], act: Act::Speed, on: true });
        v.push(Btn { label: format!("Tasse + ({})", self.tax), cost: [0; 4], act: Act::TaxUp, on: self.tax < 5 });
        v.push(Btn { label: "Tasse -".into(), cost: [0; 4], act: Act::TaxDown, on: self.tax > 0 });
        v.push(Btn { label: "Lavoratori liberi".into(), cost: [0; 4], act: Act::Idle, on: true });
        v.push(Btn { label: "Tutti i soldati".into(), cost: [0; 4], act: Act::Army, on: true });
        v
    }

    pub fn press(&mut self, a: Act) {
        match a {
            Act::Build(d) => {
                if afford(&self.res, &self.bdefs[d].cost) {
                    self.focus = Focus::Place(d);
                    self.say("Scegli dove costruire: frecce e Invio (Esc annulla).");
                } else {
                    self.say("Risorse insufficienti.");
                }
            }
            Act::Train(b, u) => {
                if self.train(b, u) {
                    let n = self.udefs[u].name.clone();
                    self.say(&format!("In addestramento: {n}."));
                }
            }
            Act::Speed => self.speed = [1, 2, 4, 0][[0u8, 1, 2, 4].iter().position(|&s| s == self.speed).unwrap_or(1)],
            Act::TaxUp => self.tax = (self.tax + 1).min(5),
            Act::TaxDown => self.tax = self.tax.saturating_sub(1),
            Act::Idle => {
                self.sel = self.units.iter().filter(|u| !u.foe && self.udefs[u.def].worker && u.task == Task::Idle).map(|u| u.id).collect();
                self.sel_b = None;
                self.focus_sel();
            }
            Act::Army => {
                self.sel = self.units.iter().filter(|u| !u.foe && !self.udefs[u.def].worker).map(|u| u.id).collect();
                self.sel_b = None;
                self.focus_sel();
            }
            Act::Back => {
                self.sel_b = None;
                self.focus = Focus::Map;
            }
        }
        if matches!(a, Act::Idle | Act::Army) {
            let n = self.sel.len();
            self.say(&if n == 0 { "Nessuno." .into() } else { format!("Selezionati: {n}. Muovi il cursore e premi Invio per dare l'ordine.") });
        }
        self.btn = self.btn.min(self.buttons().len().saturating_sub(1));
    }

    /// Porta cursore e camera sulla selezione e torna alla mappa.
    fn focus_sel(&mut self) {
        if let Some(u) = self.sel.first().and_then(|&id| self.ui(id)) {
            self.cur = self.units[u].cell();
            self.cam = (self.units[u].x, self.units[u].y);
        }
        self.focus = Focus::Map;
    }

    /// Clic (o Ok) sulla cella: seleziona o ordina.
    pub fn click(&mut self, x: i32, y: i32) {
        if let Focus::Place(d) = self.focus {
            if self.place(d, x, y) {
                self.focus = Focus::Map;
                let n = self.bdefs[d].name.clone();
                self.say(&format!("Cantiere: {n}."));
            }
            return;
        }
        let mine: Vec<u32> = self.units.iter().filter(|u| !u.foe && u.cell() == (x, y)).map(|u| u.id).collect();
        if !mine.is_empty() {
            if mine.iter().all(|id| self.sel.contains(id)) {
                // Secondo clic: tutte le unità dello stesso tipo lì intorno.
                let def = self.ui(mine[0]).map(|k| self.units[k].def);
                self.sel = self.units.iter().filter(|u| !u.foe && Some(u.def) == def && (u.cell().0 - x).abs().max((u.cell().1 - y).abs()) <= 8).map(|u| u.id).collect();
            } else {
                self.sel = mine;
            }
            self.sel_b = None;
            let n = self.sel.len();
            self.say(&format!("Selezionati: {n}."));
            return;
        }
        let bld = self.idx(x, y).map(|i| self.occ[i]).filter(|&b| b != 0);
        if let Some(b) = bld {
            let unfinished = self.bi(b).is_some_and(|k| !self.blds[k].done);
            if !self.sel.is_empty() && unfinished {
                self.order_sel(x, y);
                return;
            }
            if self.sel.is_empty() || !unfinished {
                self.sel.clear();
                self.sel_b = Some(b);
                self.btn = 0;
                if self.buttons().len() > 1 {
                    self.focus = Focus::Panel;
                }
                return;
            }
        }
        if !self.sel.is_empty() {
            self.order_sel(x, y);
            let what = if self.units.iter().any(|f| f.foe && f.cell() == (x, y)) {
                "All'attacco!"
            } else if self.resource(x, y).is_some() {
                "Al lavoro."
            } else {
                "In marcia."
            };
            self.say(what);
        } else {
            self.sel_b = None;
        }
    }

    /// Selezione a riquadro (celle).
    pub fn select_box(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let (ax, bx, ay, by) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
        self.sel = self.units.iter().filter(|u| !u.foe && (ax..=bx).contains(&u.cell().0) && (ay..=by).contains(&u.cell().1)).map(|u| u.id).collect();
        self.sel_b = None;
    }

    /// Sposta il cursore e tiene la camera vicina.
    pub fn move_cur(&mut self, dx: i32, dy: i32) {
        self.cur = ((self.cur.0 + dx).clamp(0, self.w() - 1), (self.cur.1 + dy).clamp(0, self.h() - 1));
        let (tx, ty) = (self.cur.0 * FX + FX / 2, self.cur.1 * FX + FX / 2);
        // La camera segue a distanza: la differenza in vista iso.
        let (sx, sy) = ((tx - ty) - (self.cam.0 - self.cam.1), (tx + ty) - (self.cam.0 + self.cam.1));
        if sx.abs() > 6 * FX || sy.abs() > 6 * FX {
            self.cam.0 += (tx - self.cam.0) / 3;
            self.cam.1 += (ty - self.cam.1) / 3;
        }
    }

    /// Tasti: in mappa le frecce muovono il cursore (in vista iso: su = in alto sullo schermo),
    /// Ok seleziona/ordina/piazza, Annulla toglie la selezione, Menu passa al pannello comandi.
    pub fn key(&mut self, k: Key) {
        if self.over.is_some() {
            return;
        }
        match self.focus {
            Focus::Panel => {
                let n = self.buttons().len().max(1);
                match k {
                    Key::Up | Key::Left => self.btn = (self.btn + n - 1) % n,
                    Key::Down | Key::Right => self.btn = (self.btn + 1) % n,
                    Key::Ok => {
                        if let Some(b) = self.buttons().get(self.btn) {
                            let a = b.act;
                            self.press(a);
                        }
                    }
                    Key::Cancel | Key::Menu => {
                        self.focus = Focus::Map;
                        self.sel_b = None;
                    }
                }
            }
            Focus::Map | Focus::Place(_) => match k {
                // In vista iso le frecce seguono lo schermo: su = nord-ovest + nord-est.
                Key::Up => self.move_cur(-1, -1),
                Key::Down => self.move_cur(1, 1),
                Key::Left => self.move_cur(-1, 1),
                Key::Right => self.move_cur(1, -1),
                Key::Ok => {
                    let (x, y) = self.cur;
                    self.click(x, y);
                }
                Key::Cancel => {
                    if matches!(self.focus, Focus::Place(_)) {
                        self.focus = Focus::Map;
                    } else {
                        self.sel.clear();
                        self.sel_b = None;
                    }
                }
                Key::Menu => {
                    self.focus = Focus::Panel;
                    self.btn = self.btn.min(self.buttons().len().saturating_sub(1));
                }
            },
        }
    }

    // ------------------------------------------------------------ giocatore automatico

    /// Edifici di un tipo (finiti o no).
    fn count_b(&self, pred: impl Fn(&BuildingDef) -> bool) -> usize {
        self.blds.iter().filter(|b| pred(&self.bdefs[b.def])).count()
    }

    /// Posto libero per l'edificio `d` vicino al municipio (con un giro di spazio intorno;
    /// le zone vicino a una strada collegata).
    pub fn find_spot(&self, d: usize) -> Option<(i32, i32)> {
        let b = &self.bdefs[d];
        let (w, h) = (b.w as i32, b.h as i32);
        let c = self.blds.iter().find(|b| self.bdefs[b.def].hall).map(|b| (b.x as i32 + 1, b.y as i32 + 1)).or_else(|| self.units.iter().find(|u| !u.foe).map(|u| u.cell()))?;
        for r in 1..self.w().max(self.h()) {
            for j in -r..=r {
                for i in -r..=r {
                    if i.abs() != r && j.abs() != r {
                        continue;
                    }
                    let (x, y) = (c.0 + i, c.1 + j);
                    if !self.can_place(d, x, y) {
                        continue;
                    }
                    if b.zone != Zone::No {
                        let near_road = (x - 1..=x + w).any(|xx| (y - 1..=y + h).any(|yy| self.idx(xx, yy).is_some_and(|k| self.road_ok[k])));
                        if !near_road {
                            continue;
                        }
                        if (0..h).all(|jj| (0..w).all(|ii| self.passable(x + ii, y + jj))) {
                            return Some((x, y));
                        }
                        continue;
                    }
                    // Margine libero (niente strade occupate, niente risorse chiuse).
                    let ok = (y - 1..=y + h).all(|yy| (x - 1..=x + w).all(|xx| self.passable(xx, yy) && self.map.tile(xx, yy) != Some(b',')));
                    if ok {
                        return Some((x, y));
                    }
                }
            }
        }
        None
    }

    fn bot_build(&mut self, pred: impl Fn(&BuildingDef) -> bool) -> bool {
        let Some(d) = self.allow.iter().copied().find(|&d| pred(&self.bdefs[d])) else { return false };
        if !afford(&self.res, &self.bdefs[d].cost) {
            return false;
        }
        match self.find_spot(d) {
            Some((x, y)) => self.place(d, x, y),
            None => false,
        }
    }

    /// Una decisione del giocatore automatico: case, cibo, obiettivi, difesa, lavoratori.
    pub fn auto(&mut self) {
        self.sel.clear();
        let building = self.blds.iter().any(|b| !b.done);
        let workers: Vec<usize> = (0..self.units.len()).filter(|&k| !self.units[k].foe && self.udefs[self.units[k].def].worker).collect();
        let soldiers = self.units.iter().filter(|u| !u.foe && !self.udefs[u.def].worker).count();
        let waves_left = self.waves.len() - self.wave_i;
        let threat = waves_left > 0 || self.units.iter().any(|u| u.foe) || self.goals.contains(&Goal::Waves);
        // Obiettivi: meraviglie e edifici richiesti.
        let wanted: Vec<String> = self.goals.iter().filter_map(|g| if let Goal::Build(b) = g { Some(b.clone()) } else { None }).collect();
        if !building {
            // Case solo fino all'obiettivo di popolazione (o a 30 se non c'è).
            let target = self.goals.iter().filter_map(|g| if let Goal::Pop(n) = g { Some(*n) } else { None }).max().unwrap_or(30) as i32 + 4;
            let houses_room = if (self.cap() as i32) >= target { 99 } else { self.cap() as i32 - self.pop() as i32 };
            let food_low = self.res[0] < 40 && self.count_b(|d| d.produce.iter().any(|p| p.0 == 0)) < 2 + self.pop() as usize / 15;
            let mut done = false;
            for b in &wanted {
                if !self.blds.iter().any(|x| self.bdefs[x.def].id == *b) {
                    done = self.bot_build(|d| d.id == *b);
                    if !done {
                        break;
                    }
                }
            }
            if !done && threat && soldiers < 3 && self.count_b(|d| !d.train.is_empty() && !d.hall) == 0 {
                let army: Vec<String> = self.udefs.iter().filter(|u| !u.worker).map(|u| u.id.clone()).collect();
                done = self.bot_build(|d| !d.hall && d.train.iter().any(|t| army.contains(t)));
            }
            if !done && threat && self.count_b(|d| d.atk > 0) < 2 {
                done = self.bot_build(|d| d.atk > 0);
            }
            if !done && food_low {
                done = self.bot_build(|d| d.produce.iter().any(|p| p.0 == 0) && d.zone == Zone::No) || self.bot_build(|d| d.zone == Zone::Campo);
            }
            if !done && houses_room < 4 {
                done = self.bot_build(|d| d.pop > 0 && d.zone == Zone::No && !d.hall) || self.bot_build(|d| d.zone == Zone::Casa);
            }
            if !done && self.goals.iter().any(|g| matches!(g, Goal::Res(3, _))) {
                done = self.bot_build(|d| d.zone == Zone::Bottega) || self.bot_build(|d| d.produce.iter().any(|p| p.0 == 3) && !d.wonder);
            }
            if !done && self.goals.iter().any(|g| matches!(g, Goal::Pop(_))) && houses_room < 8 {
                let _ = self.bot_build(|d| d.zone == Zone::Casa) || self.bot_build(|d| d.pop > 0 && !d.hall);
            }
            if self.happy < 45 && self.tax > 0 {
                self.tax -= 1;
            }
        }
        // Addestramento: lavoratori fino a 8, soldati se c'è minaccia.
        let queued = |s: &Sim, worker: bool| s.blds.iter().flat_map(|b| b.queue.iter()).filter(|&&u| s.udefs[u].worker == worker).count();
        if workers.len() + queued(self, true) < 8 {
            if let Some((b, u)) = self.trainer(true) {
                self.train(b, u);
            }
        }
        if threat && soldiers + queued(self, false) < 4 + self.wave_i * 2 {
            if let Some((b, u)) = self.trainer(false) {
                self.train(b, u);
            }
        }
        // Lavoratori: due sui cantieri, gli altri raccolgono quello che manca di più.
        let site = self.blds.iter().find(|b| !b.done).map(|b| b.id);
        if let Some(site) = site {
            let on = workers.iter().filter(|&&k| self.units[k].task == Task::Build(site)).count();
            let free: Vec<usize> = workers.iter().copied().filter(|&k| !matches!(self.units[k].task, Task::Build(_))).take(2usize.saturating_sub(on)).collect();
            for k in free {
                self.set_task(k, Task::Build(site));
            }
        }
        let need = self.need();
        // Ogni tanto chi raccoglie la risorsa più abbondante passa a quella che manca.
        if self.t % (TPS * 8) < 30 {
            let rich = *need.last().unwrap();
            if let Some(&k) = workers.iter().find(|&&k| matches!(self.units[k].task, Task::Gather(x, y) if self.resource(x as i32, y as i32) == Some(rich))) {
                if self.units[k].carry.1 == 0 {
                    self.units[k].task = Task::Idle;
                }
            }
        }
        for (n, &k) in workers.iter().enumerate() {
            if self.units[k].task != Task::Idle {
                continue;
            }
            let order = [need[n % 2], need[0], 1, 0, 2, 3];
            for r in order {
                if let Some((x, y)) = self.nearest_res(self.units[k].cell(), r, 14) {
                    self.set_task(k, Task::Gather(x as u16, y as u16));
                    break;
                }
            }
        }
        // Soldati liberi: difendono il municipio.
        if let Some(f) = self.units.iter().find(|u| u.foe).map(|u| u.cell()) {
            for k in 0..self.units.len() {
                let u = &self.units[k];
                if !u.foe && !self.udefs[u.def].worker && u.task == Task::Idle {
                    self.set_task(k, Task::Move(f.0 as u16, f.1 as u16));
                }
            }
        }
    }

    /// Risorse in ordine di bisogno per il giocatore automatico.
    fn need(&self) -> Vec<u8> {
        let mut want = [120i64, 200, 80, 40];
        for g in &self.goals {
            match g {
                Goal::Res(r, n) => want[*r as usize] = want[*r as usize].max(*n as i64 + 20),
                Goal::Build(b) => {
                    if let Some(d) = self.bdefs.iter().find(|d| d.id == *b) {
                        for i in 0..4 {
                            want[i] = want[i].max(d.cost[i] as i64 + 20);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut v: Vec<(i64, u8)> = (0..4).map(|i| (self.res[i] as i64 * 100 / want[i].max(1), i as u8)).collect();
        v.sort();
        v.into_iter().map(|x| x.1).collect()
    }

    /// Edificio finito con la coda vuota che addestra lavoratori (o soldati).
    fn trainer(&self, worker: bool) -> Option<(u32, usize)> {
        for b in self.blds.iter().filter(|b| b.done && b.queue.is_empty()) {
            for t in &self.bdefs[b.def].train {
                if let Some(u) = self.udefs.iter().position(|d| d.id == *t && d.worker == worker) {
                    if afford(&self.res, &self.udefs[u].cost) {
                        return Some((b.id, u));
                    }
                }
            }
        }
        None
    }

    /// Stato leggibile (per `describe` e MCP).
    pub fn describe(&self) -> String {
        let mut o = format!(
            "scenario {} \"{}\" tempo {}s velocità {}\nrisorse: cibo {} legno {} pietra {} oro {}\npopolazione {}/{} (abitanti {}, unità {}) felicità {} tasse {}\n",
            self.id,
            self.name,
            self.secs(),
            self.speed,
            self.res[0],
            self.res[1],
            self.res[2],
            self.res[3],
            self.pop(),
            self.cap(),
            self.citizens,
            self.own_units(),
            self.happy,
            self.tax
        );
        for g in &self.goals {
            o.push_str(&format!("obiettivo: {} {}\n", self.goal_text(g), if self.goal_met(g) { "(fatto)" } else { "" }));
        }
        let built: Vec<String> = self.blds.iter().map(|b| format!("{}@{},{}{}", self.bdefs[b.def].id, b.x, b.y, if b.done { "" } else { "(cantiere)" })).collect();
        o.push_str(&format!("edifici: {}\n", built.join(" ")));
        let foes = self.units.iter().filter(|u| u.foe).count();
        o.push_str(&format!("unità: {} proprie, {} nemiche; ondate {}/{}\n", self.own_units(), foes, self.wave_i, self.waves.len()));
        if let Some(w) = self.over {
            o.push_str(if w { "esito: vittoria\n" } else { "esito: sconfitta\n" });
        }
        o
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::format::parse;

    /// Scenario minimo: un municipio, due contadini, legno e cibo vicini.
    pub const MINI: &str = r#"game "S" start=v:1,1
building municipio "Municipio" hall store w=2 h=2 build=0 pop=6 hp=500 train=contadino,milite look=municipio
building casa "Casa" w=1 h=1 cost=legno:20 build=6 pop=5 look=casa
building fattoria "Fattoria" w=2 h=2 cost=legno:30 build=8 produce=cibo:3/5s look=campo
building torre "Torre" w=1 h=1 cost=legno:40 build=8 atk=6 range=4 look=torre
unit contadino "Contadino" worker hp=20 atk=1 speed=20 cost=cibo:20 time=4 look=contadino
unit milite "Milite" hp=40 atk=6 speed=18 cost=cibo:30 time=5 look=guardia
unit predone "Predone" hp=20 atk=3 speed=14 look=goblin
map v "Valle" view=iso
  |TTTT................
  |TTTT................
  |TT..................
  |....................
  |...........,,,,.....
  |....................
  |...ff...............
  |...ff..........^^^..
  |...............^^^..
  |....................
end
sim s "Prova" map=v goal=pop:20,waves
  res cibo 100
  res legno 60
  place municipio 8 3
  unit contadino 7 6
  unit contadino 8 6
  spawn 19 9
  wave 90 predone 2
end
"#;

    #[test]
    fn path_and_gather() {
        let p = parse(MINI).unwrap();
        let mut s = Sim::new(&p, "s").unwrap();
        assert_eq!(s.blds.len(), 1);
        assert!(s.blds[0].done);
        assert_eq!(s.res_of_cell(0, 0), Some(1));
        assert!(s.find((7, 6), 0, 0, 1, 1, 1).is_none(), "chiuso dagli alberi");
        let path = s.find((7, 6), 3, 1, 1, 1, 1).unwrap();
        assert!(!path.is_empty() && path.len() < 12);
        s.order(0, 3, 1);
        assert_eq!(s.units[0].task, Task::Gather(3, 1));
        let wood = s.res[1];
        for _ in 0..60 * 40 {
            s.step();
        }
        assert!(s.res[1] > wood, "il legno arriva al deposito: {}", s.describe());
    }

    #[test]
    fn place_build_and_train() {
        let p = parse(MINI).unwrap();
        let mut s = Sim::new(&p, "s").unwrap();
        let casa = s.bdefs.iter().position(|d| d.id == "casa").unwrap();
        assert!(!s.place(casa, 8, 3), "occupato dal municipio");
        assert!(s.place(casa, 12, 7));
        assert_eq!(s.res[1], 40);
        for _ in 0..60 * 20 {
            s.step();
        }
        assert!(s.blds[1].done, "{}", s.describe());
        let hall = s.blds[0].id;
        assert!(s.train(hall, 0));
        for _ in 0..60 * 6 {
            s.step();
        }
        assert_eq!(s.own_units(), 3);
    }

    #[test]
    fn keyboard_place() {
        let p = parse(MINI).unwrap();
        let mut s = Sim::new(&p, "s").unwrap();
        s.key(Key::Menu);
        assert_eq!(s.focus, Focus::Panel);
        s.key(Key::Ok); // primo pulsante: municipio (costo zero)
        s.key(Key::Cancel);
        s.focus = Focus::Panel;
        s.btn = 1; // casa
        s.key(Key::Ok);
        assert_eq!(s.focus, Focus::Place(1));
        s.cur = (14, 1);
        s.key(Key::Ok);
        assert_eq!(s.focus, Focus::Map);
        assert!(s.blds.iter().any(|b| b.x == 14 && b.y == 1));
    }

    #[test]
    fn bot_wins_short_game() {
        let p = parse(MINI).unwrap();
        let mut s = Sim::new(&p, "s").unwrap();
        s.bot = true;
        for _ in 0..60 * 60 * 8 {
            s.step();
            if s.over.is_some() {
                break;
            }
        }
        assert_eq!(s.over, Some(true), "{}", s.describe());
    }

    #[test]
    fn presets_parse() {
        let p = parse(crate::presets::SIM).unwrap();
        assert!(p.simdb.buildings.len() >= 15 && p.simdb.units.len() >= 5);
        assert!(p.simdb.buildings.iter().all(|b| b.train.iter().all(|t| p.simdb.unit(t).is_some())));
        let m = crate::presets::map_template("pianura", "p").unwrap();
        assert_eq!(parse(&m).unwrap().maps[0].view, View::Iso);
    }

    #[test]
    fn hall_lost_is_defeat() {
        let p = parse(MINI).unwrap();
        let mut s = Sim::new(&p, "s").unwrap();
        s.raze(0);
        s.second();
        assert_eq!(s.over, Some(false));
    }

    impl Sim {
        fn res_of_cell(&self, x: i32, y: i32) -> Option<u8> {
            self.resource(x, y)
        }
    }
}
