//! Preset di battaglia `mostri`: creature da catturare e allenare, 1 contro 1 a turni.
//! Squadra fino a 6 (le altre nel deposito), 4 mosse con PP, elementi con tabella di efficacia,
//! livelli ed esperienza, evoluzione, mosse imparate per livello, stati (veleno, sonno, brucia),
//! cattura con le sfere, fuga, allenatori che sfidano, bestiario (visti e catturati).
//! Formule intere: PV = base*lv/25 + lv + 10, altre = base*lv/25 + 5;
//! danno = ((2*lv/5+2) * potere * atk/def)/50 + 2, x1,5 stesso elemento, x2 o x1/2 per l'efficacia,
//! variazione 85..100%. PE totali per il livello L: L³/2.
//! `Play` tiene lo stato in `mons` ([`Owner`]) e le schermate in `Mode::Mon` ([`Screen`]).

use crate::model::*;
use crate::play::{count_item, take_item, Key, Mode, Play, Rng};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write;

/// Creature in squadra al massimo.
pub const TEAM: usize = 6;
/// Menu di battaglia (griglia 2x2).
pub const MAIN: [&str; 4] = ["Lotta", "Squadra", "Borsa", "Fuga"];
/// Menu da fermi (Esc).
pub const FIELD: [&str; 5] = ["Squadra", "Bestiario", "Borsa", "Salva", "Esci"];
/// Probabilità d'incontro nell'erba alta se la mappa non ha `rate`.
pub const GRASS_RATE: u8 = 24;

/// Il gioco usa il preset `mostri`.
pub fn on(p: &Play) -> bool {
    p.proj.game.battle == BattleKind::Mostri
}

/// PE totali per essere al livello `lv`.
pub fn xp_for(lv: u8) -> u32 {
    let l = lv as u32;
    l * l * l / 2
}

/// PP massimi della mossa.
pub fn max_pp(p: &Project, id: &str) -> u8 {
    p.skill(id).map(|s| if s.pp == 0 { 20 } else { s.pp }).unwrap_or(20)
}

/// Efficacia in percentuale (50, 100, 200) dell'elemento `atk` contro `def`.
pub fn effect(p: &Project, atk: &str, def: &str) -> i32 {
    let Some(e) = p.element(atk) else { return 100 };
    if e.strong.iter().any(|x| x == def) {
        200
    } else if e.weak.iter().any(|x| x == def) {
        50
    } else {
        100
    }
}

/// Elemento della specie.
pub fn element_of<'a>(p: &'a Project, sp: &str) -> &'a str {
    p.creature(sp).map(|c| c.element.as_str()).unwrap_or("")
}

// ---------------------------------------------------------------- creature

/// Una creatura viva: specie, livello, PV, mosse con i PP rimasti, stato.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Mon {
    pub sp: String,
    pub lv: u8,
    pub xp: u32,
    pub hp: i32,
    pub max_hp: i32,
    pub atk: i32,
    pub def: i32,
    pub spd: i32,
    pub moves: Vec<(String, u8)>,
    pub st: Status,
    /// Turni di sonno rimasti.
    pub sleep: u8,
}

impl Mon {
    /// Creatura `sp` al livello `lv`, in forze, con le ultime 4 mosse imparate.
    pub fn new(p: &Project, sp: &str, lv: u8) -> Option<Mon> {
        let c = p.creature(sp)?;
        let lv = lv.clamp(1, 100);
        let mut m = Mon { sp: sp.into(), lv, xp: xp_for(lv), ..Default::default() };
        let mut learn: Vec<&(String, u8)> = c.learn.iter().filter(|(_, l)| *l <= lv).collect();
        learn.sort_by_key(|x| x.1);
        for (id, _) in learn {
            if !m.moves.iter().any(|x| x.0 == *id) {
                if m.moves.len() == 4 {
                    m.moves.remove(0);
                }
                m.moves.push((id.clone(), max_pp(p, id)));
            }
        }
        m.refresh(p);
        m.hp = m.max_hp;
        Some(m)
    }

    /// Ricalcola le statistiche dalla specie e dal livello.
    pub fn refresh(&mut self, p: &Project) {
        let Some(c) = p.creature(&self.sp) else { return };
        let lv = self.lv as i32;
        self.max_hp = c.hp * lv / 25 + lv + 10;
        self.atk = c.atk * lv / 25 + 5;
        self.def = c.def * lv / 25 + 5;
        self.spd = c.spd * lv / 25 + 5;
        self.hp = self.hp.min(self.max_hp);
    }

    pub fn name<'a>(&'a self, p: &'a Project) -> &'a str {
        p.creature(&self.sp).map(|c| c.name.as_str()).unwrap_or(&self.sp)
    }

    pub fn alive(&self) -> bool {
        self.hp > 0
    }

    /// PV, PP e stato al massimo.
    pub fn heal(&mut self, p: &Project) {
        self.hp = self.max_hp;
        self.st = Status::None;
        self.sleep = 0;
        for m in &mut self.moves {
            m.1 = max_pp(p, &m.0);
        }
    }

    /// Percentuale di PE verso il prossimo livello.
    pub fn xp_pct(&self) -> i32 {
        let (a, b) = (xp_for(self.lv), xp_for(self.lv.saturating_add(1)));
        if b <= a {
            return 0;
        }
        ((self.xp.saturating_sub(a)) * 100 / (b - a)).min(100) as i32
    }
}

/// Le creature del giocatore: squadra, deposito, bestiario, punto di ritorno dopo una sconfitta.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Owner {
    pub team: Vec<Mon>,
    pub depot: Vec<Mon>,
    pub seen: Vec<String>,
    pub caught: Vec<String>,
    /// Ultimo centro cura (`heal`).
    pub home: Option<Loc>,
}

impl Owner {
    /// Aggiunge una creatura: in squadra se c'è posto (`true`), altrimenti nel deposito.
    pub fn add(&mut self, m: Mon) -> bool {
        self.see(&m.sp);
        if !self.caught.contains(&m.sp) {
            self.caught.push(m.sp.clone());
        }
        if self.team.len() < TEAM {
            self.team.push(m);
            true
        } else {
            self.depot.push(m);
            false
        }
    }
    pub fn see(&mut self, sp: &str) {
        if !self.seen.iter().any(|s| s == sp) {
            self.seen.push(sp.into());
        }
    }
    /// La specie è in squadra o nel deposito.
    pub fn has(&self, sp: &str) -> bool {
        self.team.iter().chain(&self.depot).any(|m| m.sp == sp)
    }
}

// ---------------------------------------------------------------- schermate

#[derive(Clone, Debug)]
pub enum Screen {
    Duel(Duel),
    Field(Field),
    Depot(Depot),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FPage {
    #[default]
    Main,
    Team,
    /// Scheda della creatura `sel`.
    Card,
    Dex,
    Bag,
    /// Su quale creatura usare `item`.
    Target,
}

/// Menu da fermi: squadra, scheda, bestiario, borsa, salva.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Field {
    pub page: FPage,
    pub cur: usize,
    pub sel: usize,
    pub item: String,
    pub note: String,
}

/// Deposito: colonna squadra (sinistra) e colonna deposito (destra).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Depot {
    pub right: bool,
    pub cur: usize,
    pub note: String,
}

// ---------------------------------------------------------------- battaglia

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Won,
    Lost,
    Fled,
    Caught,
}

/// Menu aperto (quando non c'è testo da leggere).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DPhase {
    Main(usize),
    Moves(usize),
    /// `forced`: la creatura in campo è esausta, bisogna sceglierne un'altra.
    Team { cur: usize, forced: bool },
    Bag(usize),
    Target { item: String, cur: usize },
    End,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Act {
    Move(usize),
    Switch(usize),
    Item(String, usize),
    Catch(String),
    Run,
}

/// Come appare una creatura in un momento della battaglia.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Side {
    pub sp: String,
    pub name: String,
    pub lv: u8,
    pub hp: i32,
    pub max: i32,
    pub st: Status,
    pub xp: i32,
    /// Fuori campo (esausta o nella sfera).
    pub out: bool,
}

/// Fotografia della battaglia legata a ogni messaggio: le barre seguono il testo.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Snap {
    pub me: Side,
    pub foe: Side,
    /// Sfera a terra al posto dell'avversario.
    pub ball: bool,
}

#[derive(Clone, Debug)]
pub struct Duel {
    pub team: Vec<Mon>,
    pub bag: Vec<(String, u16)>,
    pub foes: Vec<Mon>,
    pub me: usize,
    pub foe: usize,
    /// Allenatore (vuoto = creatura selvatica) e suo nome.
    pub trainer: String,
    pub tname: String,
    pub tlook: String,
    pub phase: DPhase,
    /// Messaggi da leggere (Ok per andare avanti), ognuno con la sua fotografia.
    pub msgs: VecDeque<(String, Snap)>,
    /// Quello che si vede ora.
    pub cur: Snap,
    /// PV mostrati dalle barre (scorrono verso `cur`).
    pub shown: [i32; 2],
    pub gold: u32,
    pub seen: Vec<String>,
    pub caught: Option<Mon>,
    /// La specie avversaria non è ancora stata catturata (per il bot).
    pub new_species: bool,
    /// Esito deciso; `result` quando l'ultimo messaggio è stato letto.
    pub end: Option<Outcome>,
    pub result: Option<Outcome>,
    ball: bool,
    runs: u8,
    /// A terra già annunciato: mia, avversaria.
    down: [bool; 2],
    rng: Rng,
}

fn side(p: &Project, m: &Mon, out: bool) -> Side {
    Side { sp: m.sp.clone(), name: m.name(p).into(), lv: m.lv, hp: m.hp, max: m.max_hp, st: m.st, xp: m.xp_pct(), out: out || !m.alive() }
}

/// Oggetti usabili in battaglia.
fn usable(k: ItemKind) -> bool {
    matches!(k, ItemKind::Heal | ItemKind::Mana | ItemKind::Revive | ItemKind::Cure | ItemKind::Catch)
}

impl Duel {
    fn base(team: Vec<Mon>, bag: Vec<(String, u16)>, foes: Vec<Mon>, seed: u32) -> Option<Duel> {
        let me = team.iter().position(|m| m.alive())?;
        if foes.is_empty() {
            return None;
        }
        Some(Duel {
            team,
            bag,
            foes,
            me,
            foe: 0,
            trainer: String::new(),
            tname: String::new(),
            tlook: String::new(),
            phase: DPhase::Main(0),
            msgs: VecDeque::new(),
            cur: Snap::default(),
            shown: [0; 2],
            gold: 0,
            seen: Vec::new(),
            caught: None,
            new_species: false,
            end: None,
            result: None,
            ball: false,
            runs: 0,
            down: [false; 2],
            rng: Rng::new(seed),
        })
    }

    /// Creatura selvatica `sp` al livello `lv`.
    pub fn wild(p: &Project, team: Vec<Mon>, bag: Vec<(String, u16)>, sp: &str, lv: u8, seed: u32, caught: &[String]) -> Option<Duel> {
        let m = Mon::new(p, sp, lv)?;
        let mut d = Duel::base(team, bag, alloc::vec![m], seed)?;
        d.new_species = !caught.iter().any(|c| c == sp);
        d.seen.push(sp.into());
        let n = d.foes[0].name(p).to_string();
        d.say(p, format!("Appare {n} selvatico!"));
        d.go(p);
        Some(d)
    }

    /// Sfida dell'allenatore `id`.
    pub fn trainer(p: &Project, team: Vec<Mon>, bag: Vec<(String, u16)>, id: &str, seed: u32) -> Option<Duel> {
        let t = p.trainer(id)?;
        let foes: Vec<Mon> = t.team.iter().filter_map(|(c, l)| Mon::new(p, c, *l)).collect();
        let mut d = Duel::base(team, bag, foes, seed)?;
        d.trainer = id.into();
        d.tname = t.name.clone();
        d.tlook = t.look.clone();
        d.seen.push(d.foes[0].sp.clone());
        let line = format!("{} ti sfida!", t.name);
        d.say(p, line);
        let line = format!("{} manda in campo {}!", t.name, d.foes[0].name(p));
        d.say(p, line);
        d.go(p);
        Some(d)
    }

    fn go(&mut self, p: &Project) {
        let line = format!("Vai, {}!", self.team[self.me].name(p));
        self.say(p, line);
        self.sync();
        self.shown = [self.cur.me.hp, self.cur.foe.hp];
    }

    pub fn snap(&self, p: &Project) -> Snap {
        Snap { me: side(p, &self.team[self.me], false), foe: side(p, &self.foes[self.foe], self.ball), ball: self.ball }
    }

    fn say(&mut self, p: &Project, s: String) {
        let sn = self.snap(p);
        self.msgs.push_back((s, sn));
    }

    /// Aggiorna quello che si vede: il primo messaggio o lo stato vivo.
    fn sync_with(&mut self, p: &Project) {
        self.cur = match self.msgs.front() {
            Some((_, s)) => s.clone(),
            None => self.snap(p),
        };
    }

    fn sync(&mut self) {
        if let Some((_, s)) = self.msgs.front() {
            self.cur = s.clone();
        }
    }

    /// Testo da leggere ora.
    pub fn text(&self) -> Option<&str> {
        self.msgs.front().map(|m| m.0.as_str())
    }

    fn foe_name(&self, p: &Project) -> String {
        let n = self.foes[self.foe].name(p);
        if self.trainer.is_empty() {
            format!("{n} selvatico")
        } else {
            format!("{n} avversario")
        }
    }

    /// Oggetti usabili (indici nella borsa).
    pub fn items(&self, p: &Project) -> Vec<usize> {
        (0..self.bag.len()).filter(|&i| p.item(&self.bag[i].0).is_some_and(|it| usable(it.kind))).collect()
    }

    /// Voci del menu aperto (per la vista, MCP e il bot).
    pub fn options(&self, p: &Project) -> Vec<String> {
        match &self.phase {
            DPhase::Main(_) => MAIN.iter().map(|s| String::from(*s)).collect(),
            DPhase::Moves(_) => self.team[self.me]
                .moves
                .iter()
                .map(|(id, pp)| format!("{} {}/{}", p.skill(id).map(|s| s.name.as_str()).unwrap_or(id), pp, max_pp(p, id)))
                .collect(),
            DPhase::Team { .. } | DPhase::Target { .. } => self.team.iter().map(|m| format!("{} Lv{} PV {}/{}", m.name(p), m.lv, m.hp, m.max_hp)).collect(),
            DPhase::Bag(_) => self.items(p).iter().map(|&i| format!("{} x{}", p.item(&self.bag[i].0).map(|it| it.name.as_str()).unwrap_or(""), self.bag[i].1)).collect(),
            DPhase::End => Vec::new(),
        }
    }

    pub fn cursor(&self) -> usize {
        match &self.phase {
            DPhase::Main(c) | DPhase::Moves(c) | DPhase::Bag(c) => *c,
            DPhase::Team { cur, .. } | DPhase::Target { cur, .. } => *cur,
            DPhase::End => 0,
        }
    }

    pub fn key(&mut self, p: &Project, k: Key) {
        if !self.msgs.is_empty() {
            if matches!(k, Key::Ok | Key::Cancel) {
                self.msgs.pop_front();
                if self.msgs.is_empty() && self.end.is_some() {
                    self.result = self.end;
                }
            }
            self.sync_with(p);
            return;
        }
        // Griglia 2x2: Sinistra/Destra cambiano colonna, Su/Giù riga.
        let grid = |c: usize, n: usize| -> usize {
            let t = match k {
                Key::Left | Key::Right => c ^ 1,
                Key::Up | Key::Down => c ^ 2,
                _ => c,
            };
            if t < n {
                t
            } else {
                c
            }
        };
        let list = |c: usize, n: usize| -> usize {
            match k {
                Key::Up if n > 0 => (c + n - 1) % n,
                Key::Down if n > 0 => (c + 1) % n,
                _ => c,
            }
        };
        match self.phase.clone() {
            DPhase::End => {
                if self.end.is_some() {
                    self.result = self.end;
                }
            }
            DPhase::Main(c) => match k {
                Key::Ok => match c {
                    0 => self.phase = DPhase::Moves(0),
                    1 => self.phase = DPhase::Team { cur: self.me, forced: false },
                    2 if self.items(p).is_empty() => self.say(p, "La borsa è vuota.".into()),
                    2 => self.phase = DPhase::Bag(0),
                    _ => self.turn(p, Act::Run),
                },
                _ => self.phase = DPhase::Main(grid(c, 4)),
            },
            DPhase::Moves(c) => {
                let m = &self.team[self.me];
                let (n, empty, ok) = (m.moves.len(), m.moves.iter().all(|x| x.1 == 0), m.moves.get(c).is_some_and(|x| x.1 > 0));
                match k {
                    Key::Ok if empty => self.turn(p, Act::Move(usize::MAX)),
                    Key::Ok if ok => self.turn(p, Act::Move(c)),
                    Key::Ok => self.say(p, "Non ci sono più PP per questa mossa!".into()),
                    Key::Cancel => self.phase = DPhase::Main(0),
                    _ => self.phase = DPhase::Moves(grid(c, n)),
                }
            }
            DPhase::Team { cur, forced } => match k {
                Key::Ok => {
                    let m = &self.team[cur];
                    if !m.alive() {
                        let line = format!("{} è esausto!", m.name(p));
                        self.say(p, line);
                    } else if cur == self.me {
                        let line = format!("{} è già in campo!", m.name(p));
                        self.say(p, line);
                    } else if forced {
                        self.me = cur;
                        self.down[0] = false;
                        self.phase = DPhase::Main(0);
                        let line = format!("Vai, {}!", self.team[cur].name(p));
                        self.say(p, line);
                    } else {
                        self.turn(p, Act::Switch(cur));
                    }
                }
                Key::Cancel if !forced => self.phase = DPhase::Main(1),
                _ => self.phase = DPhase::Team { cur: list(cur, self.team.len()), forced },
            },
            DPhase::Bag(c) => {
                let l = self.items(p);
                match k {
                    Key::Ok => {
                        let Some(&i) = l.get(c) else { return };
                        let id = self.bag[i].0.clone();
                        match p.item(&id).map(|it| it.kind) {
                            Some(ItemKind::Catch) if !self.trainer.is_empty() => self.say(p, "Non si catturano le creature degli altri!".into()),
                            Some(ItemKind::Catch) => self.turn(p, Act::Catch(id)),
                            _ => self.phase = DPhase::Target { item: id, cur: self.me },
                        }
                    }
                    Key::Cancel => self.phase = DPhase::Main(2),
                    _ => self.phase = DPhase::Bag(list(c, l.len())),
                }
            }
            DPhase::Target { item, cur } => match k {
                Key::Ok => {
                    if self.useful(p, &item, cur) {
                        self.turn(p, Act::Item(item, cur));
                    } else {
                        self.say(p, "Non avrebbe effetto.".into());
                    }
                }
                Key::Cancel => self.phase = DPhase::Bag(0),
                _ => self.phase = DPhase::Target { item, cur: list(cur, self.team.len()) },
            },
        }
        self.sync_with(p);
    }

    /// Le barre scorrono verso i PV della fotografia corrente.
    pub fn tick(&mut self) {
        for (s, t) in self.shown.iter_mut().zip([&self.cur.me, &self.cur.foe]) {
            let step = (t.max / 40).max(1);
            if *s > t.max || *s < 0 {
                *s = t.hp;
            } else if *s > t.hp {
                *s = (*s - step).max(t.hp);
            } else if *s < t.hp {
                *s = (*s + step).min(t.hp);
            }
        }
    }

    /// L'oggetto `id` servirebbe sulla creatura `t`.
    fn useful(&self, p: &Project, id: &str, t: usize) -> bool {
        let (Some(it), Some(m)) = (p.item(id), self.team.get(t)) else { return false };
        match it.kind {
            ItemKind::Heal => m.alive() && m.hp < m.max_hp,
            ItemKind::Revive => !m.alive(),
            ItemKind::Cure => m.alive() && m.st != Status::None,
            ItemKind::Mana => m.alive() && m.moves.iter().any(|x| x.1 < max_pp(p, &x.0)),
            _ => false,
        }
    }

    /// Mossa dell'avversario: gli allenatori scelgono la più efficace, le selvatiche a caso.
    fn ai(&mut self, p: &Project) -> usize {
        let f = &self.foes[self.foe];
        let ok: Vec<usize> = (0..f.moves.len()).filter(|&i| f.moves[i].1 > 0).collect();
        if ok.is_empty() {
            return usize::MAX;
        }
        if self.trainer.is_empty() || self.rng.below(4) == 0 {
            return ok[self.rng.below(ok.len() as u32) as usize];
        }
        let t = &self.team[self.me];
        let fe = element_of(p, &f.sp);
        let te = element_of(p, &t.sp);
        let score = |i: usize| -> i32 {
            let Some(s) = p.skill(&f.moves[i].0) else { return 0 };
            if s.power == 0 {
                return if t.st == Status::None && s.effect != Status::None { 45 } else { 0 };
            }
            let stab = if !s.element.is_empty() && s.element == fe { 3 } else { 2 };
            s.power * effect(p, &s.element, te) * stab / 200
        };
        ok.iter().copied().max_by_key(|&i| score(i)).unwrap_or(ok[0])
    }

    fn turn(&mut self, p: &Project, act: Act) {
        self.phase = DPhase::Main(0);
        let fm = self.ai(p);
        let first = match act {
            Act::Move(_) => self.team[self.me].spd >= self.foes[self.foe].spd,
            _ => true,
        };
        if first {
            self.mine(p, act);
            if self.end.is_none() && self.team[self.me].alive() && self.foes[self.foe].alive() {
                self.strike(p, false, fm);
            }
        } else {
            self.strike(p, false, fm);
            if self.team[self.me].alive() && self.foes[self.foe].alive() {
                self.mine(p, act);
            }
        }
        if self.end.is_some() {
            return;
        }
        // Veleno e bruciature a fine turno.
        for mine in [true, false] {
            let m = if mine { &mut self.team[self.me] } else { &mut self.foes[self.foe] };
            if !m.alive() {
                continue;
            }
            let (n, what) = match m.st {
                Status::Veleno => (m.max_hp / 8, "soffre per il veleno"),
                Status::Brucia => (m.max_hp / 16, "soffre per la bruciatura"),
                _ => continue,
            };
            m.hp = (m.hp - n.max(1)).max(0);
            let who = if mine { self.team[self.me].name(p).to_string() } else { self.foe_name(p) };
            self.say(p, format!("{who} {what}!"));
            self.ko(p);
        }
        self.after(p);
    }

    fn mine(&mut self, p: &Project, act: Act) {
        match act {
            Act::Move(i) => self.strike(p, true, i),
            Act::Switch(i) => {
                let line = format!("Torna, {}!", self.team[self.me].name(p));
                self.say(p, line);
                self.me = i;
                self.down[0] = false;
                let line = format!("Vai, {}!", self.team[i].name(p));
                self.say(p, line);
            }
            Act::Item(id, t) => self.use_item(p, &id, t),
            Act::Catch(id) => self.catch(p, &id),
            Act::Run => self.run(p),
        }
    }

    fn use_item(&mut self, p: &Project, id: &str, t: usize) {
        let Some(it) = p.item(id) else { return };
        take_item(&mut self.bag, id, 1);
        let m = &mut self.team[t];
        let line = match it.kind {
            ItemKind::Heal => {
                let n = it.power.min(m.max_hp - m.hp);
                m.hp += n;
                format!("{} recupera {n} PV.", m.name(p))
            }
            ItemKind::Revive => {
                m.hp = (m.max_hp * it.power.max(1) / 100).clamp(1, m.max_hp);
                format!("{} torna in forze!", m.name(p))
            }
            ItemKind::Cure => {
                m.st = Status::None;
                m.sleep = 0;
                format!("{} sta di nuovo bene.", m.name(p))
            }
            _ => {
                for x in &mut m.moves {
                    x.1 = (x.1 as i32 + it.power.max(1)).min(max_pp(p, &x.0) as i32) as u8;
                }
                format!("{} recupera i PP.", m.name(p))
            }
        };
        self.say(p, format!("Usi {}.", it.name));
        self.say(p, line);
    }

    fn run(&mut self, p: &Project) {
        if !self.trainer.is_empty() {
            self.say(p, "Non si scappa da una sfida!".into());
            return;
        }
        self.runs = self.runs.saturating_add(1);
        let (a, b) = (self.team[self.me].spd, self.foes[self.foe].spd.max(1));
        let odds = (a * 128 / b + 30 * self.runs as i32) as u32;
        if odds > 255 || self.rng.below(256) < odds {
            self.say(p, "Fuga riuscita!".into());
            self.end = Some(Outcome::Fled);
            self.phase = DPhase::End;
        } else {
            self.say(p, "Non riesci a fuggire!".into());
        }
    }

    fn catch(&mut self, p: &Project, id: &str) {
        let Some(it) = p.item(id) else { return };
        take_item(&mut self.bag, id, 1);
        self.ball = true;
        self.say(p, format!("Lanci {}!", it.name));
        let f = &self.foes[self.foe];
        let rate = p.creature(&f.sp).map(|c| c.catch as i64).unwrap_or(100);
        let mut a = (3 * f.max_hp as i64 - 2 * f.hp as i64) * rate * it.power.max(1) as i64 / (3 * f.max_hp.max(1) as i64 * 10);
        a = match f.st {
            Status::None => a,
            Status::Sonno => a * 2,
            _ => a * 3 / 2,
        };
        let name = f.name(p).to_string();
        if a >= 255 || (self.rng.below(255) as i64) < a {
            for _ in 0..3 {
                self.say(p, "La sfera oscilla...".into());
            }
            self.say(p, format!("Preso! {name} è stato catturato!"));
            let mut m = self.foes[self.foe].clone();
            m.sleep = 0;
            let line = if self.team.len() < TEAM { format!("{name} si unisce alla squadra.") } else { format!("{name} va nel deposito.") };
            self.say(p, line);
            self.caught = Some(m);
            self.end = Some(Outcome::Caught);
            self.phase = DPhase::End;
        } else {
            for _ in 0..self.rng.below(3) {
                self.say(p, "La sfera oscilla...".into());
            }
            self.ball = false;
            self.say(p, format!("Oh no! {name} si è liberato!"));
        }
    }

    /// Una mossa della creatura in campo (`mine`) o dell'avversario; `usize::MAX` = senza PP.
    fn strike(&mut self, p: &Project, mine: bool, i: usize) {
        let (an, dn) = if mine { (self.team[self.me].name(p).to_string(), self.foe_name(p)) } else { (self.foe_name(p), self.team[self.me].name(p).to_string()) };
        let (mut a, mut d) = if mine {
            (core::mem::take(&mut self.team[self.me]), core::mem::take(&mut self.foes[self.foe]))
        } else {
            (core::mem::take(&mut self.foes[self.foe]), core::mem::take(&mut self.team[self.me]))
        };
        let mut out: Vec<String> = Vec::new();
        hit(p, &mut self.rng, &mut a, &mut d, i, &an, &dn, &mut out);
        if mine {
            (self.team[self.me], self.foes[self.foe]) = (a, d);
        } else {
            (self.foes[self.foe], self.team[self.me]) = (a, d);
        }
        for l in out {
            self.say(p, l);
        }
        self.ko(p);
    }

    /// Messaggi per chi è appena andato a terra (una volta sola); PE se è l'avversario.
    fn ko(&mut self, p: &Project) {
        if !self.foes[self.foe].alive() && !self.down[1] {
            self.down[1] = true;
            let line = format!("{} è esausto!", self.foe_name(p));
            self.say(p, line);
            self.gain(p);
        }
        if !self.team[self.me].alive() && !self.down[0] {
            self.down[0] = true;
            let line = format!("{} è esausto!", self.team[self.me].name(p));
            self.say(p, line);
        }
    }

    fn gain(&mut self, p: &Project) {
        let f = &self.foes[self.foe];
        let base = p.creature(&f.sp).map(|c| c.xp).unwrap_or(50);
        let mut n = base * f.lv as u32 / 5;
        if !self.trainer.is_empty() {
            n = n * 3 / 2;
        }
        let me = self.me;
        if !self.team[me].alive() {
            return;
        }
        let line = format!("{} guadagna {n} PE!", self.team[me].name(p));
        self.team[me].xp += n;
        self.say(p, line);
        while self.team[me].lv < 100 && self.team[me].xp >= xp_for(self.team[me].lv + 1) {
            let m = &mut self.team[me];
            m.lv += 1;
            let old = m.max_hp;
            m.refresh(p);
            m.hp += m.max_hp - old;
            let line = format!("{} sale al livello {}!", m.name(p), m.lv);
            self.say(p, line);
            self.learn(p, me);
            self.evolve(p, me);
        }
    }

    /// Mosse nuove del livello raggiunto; con 4 mosse dimentica la più debole.
    fn learn(&mut self, p: &Project, i: usize) {
        let m = &self.team[i];
        let Some(c) = p.creature(&m.sp) else { return };
        let new: Vec<String> = c.learn.iter().filter(|(id, l)| *l == m.lv && !m.moves.iter().any(|x| x.0 == *id)).map(|x| x.0.clone()).collect();
        for id in new {
            let sk = |x: &str| p.skill(x).map(|s| s.name.clone()).unwrap_or_else(|| x.into());
            let m = &mut self.team[i];
            let line = if m.moves.len() < 4 {
                m.moves.push((id.clone(), max_pp(p, &id)));
                format!("{} impara {}!", m.name(p), sk(&id))
            } else {
                let weak = (0..4).min_by_key(|&k| p.skill(&m.moves[k].0).map(|s| s.power).unwrap_or(0)).unwrap_or(0);
                let old = core::mem::replace(&mut m.moves[weak], (id.clone(), max_pp(p, &id)));
                format!("{} dimentica {} e impara {}!", m.name(p), sk(&old.0), sk(&id))
            };
            self.say(p, line);
        }
    }

    fn evolve(&mut self, p: &Project, i: usize) {
        let m = &self.team[i];
        let Some(c) = p.creature(&m.sp) else { return };
        if c.evolve.is_empty() || m.lv < c.evolve_lv || p.creature(&c.evolve).is_none() {
            return;
        }
        let (old, to) = (c.name.clone(), c.evolve.clone());
        self.say(p, format!("Cosa? {old} si sta evolvendo!"));
        let m = &mut self.team[i];
        let h = m.max_hp;
        m.sp = to.clone();
        m.refresh(p);
        m.hp += m.max_hp - h;
        let line = format!("{old} si è evoluto in {}!", m.name(p));
        self.seen.push(to);
        self.say(p, line);
        self.learn(p, i);
    }

    /// Fine turno: nuova creatura dell'allenatore, vittoria, sconfitta o cambio obbligato.
    fn after(&mut self, p: &Project) {
        if !self.foes[self.foe].alive() {
            match (self.foe + 1..self.foes.len()).find(|&k| self.foes[k].alive()) {
                Some(k) => {
                    self.foe = k;
                    self.down[1] = false;
                    self.seen.push(self.foes[k].sp.clone());
                    let line = format!("{} manda in campo {}!", self.tname, self.foes[k].name(p));
                    self.say(p, line);
                }
                None => {
                    if !self.trainer.is_empty() {
                        let t = p.trainer(&self.trainer);
                        self.say(p, format!("Hai sconfitto {}!", self.tname));
                        if let Some(l) = t.map(|t| t.lose.clone()).filter(|l| !l.is_empty()) {
                            let line = format!("{}: {l}", self.tname);
                            self.say(p, line);
                        }
                        self.gold = t.map(|t| t.reward).unwrap_or(0);
                        if self.gold > 0 {
                            let line = format!("Ricevi {} monete.", self.gold);
                            self.say(p, line);
                        }
                    }
                    self.end = Some(Outcome::Won);
                    self.phase = DPhase::End;
                    return;
                }
            }
        }
        if !self.team[self.me].alive() {
            match self.team.iter().position(|m| m.alive()) {
                Some(k) => {
                    self.phase = DPhase::Team { cur: k, forced: true };
                    self.say(p, "Scegli chi mandare in campo.".into());
                }
                None => {
                    self.say(p, "Non ti restano creature in forze...".into());
                    self.end = Some(Outcome::Lost);
                    self.phase = DPhase::End;
                }
            }
        }
    }
}

/// Esegue una mossa di `a` su `d` e scrive i messaggi in `out`.
#[allow(clippy::too_many_arguments)]
fn hit(p: &Project, rng: &mut Rng, a: &mut Mon, d: &mut Mon, i: usize, an: &str, dn: &str, out: &mut Vec<String>) {
    if a.st == Status::Sonno {
        if a.sleep > 1 {
            a.sleep -= 1;
            out.push(format!("{an} dorme profondamente."));
            return;
        }
        a.st = Status::None;
        a.sleep = 0;
        out.push(format!("{an} si sveglia!"));
    }
    let struggle = Skill { id: String::new(), name: "Ultime forze".into(), power: 30, ..Default::default() };
    let s = match a.moves.get_mut(i) {
        Some(m) if m.1 > 0 => {
            m.1 -= 1;
            p.skill(&m.0).unwrap_or(&struggle)
        }
        _ => &struggle,
    };
    out.push(format!("{an} usa {}!", s.name));
    if s.kind == SkillKind::Heal {
        let n = (a.max_hp * s.power.max(1) / 100).min(a.max_hp - a.hp);
        a.hp += n;
        out.push(if n > 0 { format!("{an} recupera {n} PV.") } else { "Ma non serve a niente.".into() });
        return;
    }
    if s.power > 0 {
        let lv = a.lv as i32;
        let atk = if a.st == Status::Brucia { a.atk / 2 } else { a.atk };
        let mut dmg = ((2 * lv / 5 + 2) * s.power * atk / d.def.max(1)) / 50 + 2;
        if !s.element.is_empty() && s.element == element_of(p, &a.sp) {
            dmg = dmg * 3 / 2;
        }
        let eff = effect(p, &s.element, element_of(p, &d.sp));
        dmg = (dmg * eff / 100 * (85 + rng.below(16) as i32) / 100).max(1);
        d.hp = (d.hp - dmg).max(0);
        if eff > 100 {
            out.push("È superefficace!".into());
        } else if eff < 100 {
            out.push("Non è molto efficace...".into());
        }
        if d.alive() && s.effect != Status::None && d.st == Status::None && rng.below(100) < s.chance as u32 {
            inflict(rng, d, s.effect, dn, out);
        }
    } else if s.effect != Status::None {
        if d.st != Status::None {
            out.push("Ma non ha effetto!".into());
        } else if rng.below(100) < s.chance as u32 {
            inflict(rng, d, s.effect, dn, out);
        } else {
            out.push("Ma fallisce!".into());
        }
    }
}

fn inflict(rng: &mut Rng, d: &mut Mon, st: Status, dn: &str, out: &mut Vec<String>) {
    d.st = st;
    out.push(match st {
        Status::Veleno => format!("{dn} è avvelenato!"),
        Status::Sonno => {
            d.sleep = 2 + rng.below(3) as u8;
            format!("{dn} si addormenta!")
        }
        _ => format!("{dn} è bruciato!"),
    });
}

// ---------------------------------------------------------------- agganci con Play

/// Comincia un incontro con una creatura selvatica (niente se la squadra è tutta a terra).
pub fn start_wild(p: &mut Play, sp: &str, lv: u8) {
    let seed = p.rng.roll();
    let team = core::mem::take(&mut p.mons.team);
    match Duel::wild(&p.proj, team.clone(), p.bag.clone(), sp, lv, seed, &p.mons.caught) {
        Some(d) => p.mode = Mode::Mon(Box::new(Screen::Duel(d))),
        None => p.mons.team = team,
    }
}

/// Sfida dell'allenatore `id` (comando `trainer`).
pub fn start_trainer(p: &mut Play, id: &str) {
    let seed = p.rng.roll();
    let team = core::mem::take(&mut p.mons.team);
    match Duel::trainer(&p.proj, team.clone(), p.bag.clone(), id, seed) {
        Some(d) => p.mode = Mode::Mon(Box::new(Screen::Duel(d))),
        None => {
            p.mons.team = team;
            if p.proj.trainer(id).is_some() {
                p.mode = Mode::Message { who: String::new(), text: "Non hai creature in forze per lottare.".into() };
            }
        }
    }
}

/// Fine di un passo: nell'erba alta può comparire una creatura selvatica. `true` se è iniziato un incontro.
pub fn grass(p: &mut Play) -> bool {
    if !on(p) || !p.encounters {
        return false;
    }
    let m = &p.proj.maps[p.map];
    if m.wild.is_empty() || p.mons.team.iter().all(|x| !x.alive()) {
        return false;
    }
    let ch = m.tile(p.me.x as i32, p.me.y as i32).unwrap_or(b'.');
    if p.proj.tile_def(ch).0 != "erba_alta" {
        return false;
    }
    let rate = if m.rate > 0 { m.rate } else { GRASS_RATE } as u32;
    if p.rng.below(256) >= rate {
        return false;
    }
    let k = p.rng.below(m.wild.len() as u32) as usize;
    let (sp, lo, hi) = m.wild[k].clone();
    let lv = lo + p.rng.below((hi - lo) as u32 + 1) as u8;
    start_wild(p, &sp, lv);
    matches!(p.mode, Mode::Mon(_))
}

/// Cura tutte le creature e ricorda il centro cura (comando `heal`).
pub fn heal_all(p: &mut Play) {
    let pr = &p.proj;
    for m in p.mons.team.iter_mut().chain(p.mons.depot.iter_mut()) {
        m.heal(pr);
    }
    if on(p) {
        p.mons.home = Some(Loc { map: p.cur_map().id.clone(), x: p.me.x, y: p.me.y });
    }
}

/// Comando `givemon`.
pub fn give(p: &mut Play, sp: &str, lv: u8) {
    if let Some(m) = Mon::new(&p.proj, sp, lv) {
        p.mons.add(m);
    }
}

/// Condizioni `if mon` e `if caught`.
pub fn test(p: &Play, c: &Cond) -> bool {
    match c {
        Cond::Mon(sp) => p.mons.has(sp),
        Cond::Caught(n) => p.mons.caught.len() >= *n as usize,
        _ => false,
    }
}

/// Esc da fermi: il menu delle creature.
pub fn open_menu(p: &mut Play) {
    p.mode = Mode::Mon(Box::new(Screen::Field(Field::default())));
}

/// Comando `box`.
pub fn open_depot(p: &mut Play) {
    p.mode = Mode::Mon(Box::new(Screen::Depot(Depot::default())));
}

pub fn tick(p: &mut Play) {
    if let Mode::Mon(s) = &mut p.mode {
        if let Screen::Duel(d) = &mut **s {
            d.tick();
        }
    }
}

pub fn key(p: &mut Play, k: Key) {
    let Mode::Mon(s) = &mut p.mode else { return };
    match &mut **s {
        Screen::Duel(d) => {
            d.key(&p.proj, k);
            if d.result.is_some() {
                finish(p);
            }
        }
        Screen::Field(_) => field_key(p, k),
        Screen::Depot(_) => depot_key(p, k),
    }
}

/// Chiude la battaglia: squadra, borsa, oro, bestiario; dopo una sconfitta si torna al centro cura.
fn finish(p: &mut Play) {
    let Mode::Mon(s) = core::mem::replace(&mut p.mode, Mode::Walk) else { return };
    let Screen::Duel(d) = *s else { return };
    p.mons.team = d.team;
    p.bag = d.bag;
    p.gold = p.gold.saturating_add(d.gold);
    for sp in &d.seen {
        p.mons.see(sp);
    }
    if let Some(m) = d.caught {
        p.mons.add(m);
    }
    if d.result == Some(Outcome::Lost) {
        p.vm.stack.clear();
        let home = p.mons.home.clone().unwrap_or_else(|| p.proj.game.start.clone());
        p.gold /= 2;
        p.warp(&home);
        let pr = &p.proj;
        for m in p.mons.team.iter_mut() {
            m.heal(pr);
        }
        p.mode = Mode::Message { who: String::new(), text: "Sei corso al centro cura: le tue creature sono di nuovo in forze.".into() };
    } else {
        p.run();
    }
}

/// Righe della pagina del menu da fermi.
pub fn field_rows(p: &Play, f: &Field) -> Vec<String> {
    let pr = &p.proj;
    let mon = |m: &Mon| format!("{} Lv{} PV {}/{}", m.name(pr), m.lv, m.hp, m.max_hp);
    match f.page {
        FPage::Main => FIELD.iter().map(|s| String::from(*s)).collect(),
        FPage::Team | FPage::Target => p.mons.team.iter().map(mon).collect(),
        FPage::Card => match p.mons.team.get(f.sel) {
            Some(m) => card(pr, m),
            None => Vec::new(),
        },
        FPage::Dex => pr
            .creatures
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let tag = if p.mons.caught.contains(&c.id) { "*" } else { " " };
                let name = if p.mons.seen.contains(&c.id) { c.name.as_str() } else { "???" };
                format!("{:02} {tag} {name}", i + 1)
            })
            .collect(),
        FPage::Bag => p.bag.iter().map(|(i, n)| format!("{} x{n}", pr.item(i).map(|it| it.name.as_str()).unwrap_or(i))).collect(),
    }
}

/// Scheda di una creatura in righe di testo.
pub fn card(p: &Project, m: &Mon) -> Vec<String> {
    let el = p.element(element_of(p, &m.sp)).map(|e| e.name.as_str()).unwrap_or("-");
    let mut v = alloc::vec![
        format!("{} Lv {}  ({el})", m.name(p), m.lv),
        format!("PV {}/{}  Att {}  Dif {}  Vel {}", m.hp, m.max_hp, m.atk, m.def, m.spd),
        format!("PE {} (prossimo {})", m.xp, xp_for(m.lv.saturating_add(1))),
    ];
    for (id, pp) in &m.moves {
        let s = p.skill(id);
        let e = s.and_then(|s| p.element(&s.element)).map(|e| e.name.as_str()).unwrap_or("Neutro");
        v.push(format!("{}  {e}  PP {pp}/{}", s.map(|s| s.name.as_str()).unwrap_or(id), max_pp(p, id)));
    }
    v
}

fn field_key(p: &mut Play, k: Key) {
    let n = {
        let Mode::Mon(s) = &p.mode else { return };
        let Screen::Field(f) = &**s else { return };
        field_rows(p, f).len()
    };
    let Mode::Mon(mut s) = core::mem::replace(&mut p.mode, Mode::Walk) else { return };
    let Screen::Field(f) = &mut *s else { return };
    let nav = |c: usize, n: usize| match k {
        Key::Up | Key::Left if n > 0 => (c + n - 1) % n,
        Key::Down | Key::Right if n > 0 => (c + 1) % n,
        _ => c,
    };
    if k == Key::Menu {
        return;
    }
    f.note.clear();
    match (f.page, k) {
        (FPage::Main, Key::Ok) => match f.cur {
            0 => (f.page, f.cur) = (FPage::Team, 0),
            1 => (f.page, f.cur) = (FPage::Dex, 0),
            2 => (f.page, f.cur) = (FPage::Bag, 0),
            3 => {
                p.last_save = Some(p.save());
                f.note = "Partita salvata.".into();
            }
            _ => {
                p.quit = true;
                return;
            }
        },
        (FPage::Main, Key::Cancel) => return,
        (FPage::Team, Key::Ok) if n > 0 => (f.page, f.sel) = (FPage::Card, f.cur),
        (FPage::Team, Key::Cancel) => (f.page, f.cur) = (FPage::Main, 0),
        (FPage::Card, Key::Ok) => {
            // In testa alla squadra.
            if f.sel > 0 && f.sel < p.mons.team.len() {
                let m = p.mons.team.remove(f.sel);
                f.note = format!("{} guida la squadra.", m.name(&p.proj));
                p.mons.team.insert(0, m);
                f.sel = 0;
            }
        }
        (FPage::Card, Key::Cancel) => (f.page, f.cur) = (FPage::Team, f.sel),
        (FPage::Card, Key::Left | Key::Right | Key::Up | Key::Down) => f.sel = nav(f.sel, p.mons.team.len()),
        (FPage::Dex, Key::Cancel | Key::Ok) => (f.page, f.cur) = (FPage::Main, 1),
        (FPage::Bag, Key::Ok) => {
            let kind = p.bag.get(f.cur).and_then(|(i, _)| p.proj.item(i)).map(|it| it.kind);
            if matches!(kind, Some(ItemKind::Heal | ItemKind::Mana | ItemKind::Revive | ItemKind::Cure)) {
                f.item = p.bag[f.cur].0.clone();
                (f.page, f.sel) = (FPage::Target, 0);
            } else if kind.is_some() {
                f.note = "Non si può usare qui.".into();
            }
        }
        (FPage::Bag, Key::Cancel) => (f.page, f.cur) = (FPage::Main, 2),
        (FPage::Target, Key::Ok) => {
            let it = p.proj.item(&f.item).cloned();
            if let (Some(it), Some(m)) = (it, p.mons.team.get_mut(f.sel)) {
                let ok = match it.kind {
                    ItemKind::Heal if m.alive() && m.hp < m.max_hp => {
                        m.hp = (m.hp + it.power).min(m.max_hp);
                        true
                    }
                    ItemKind::Revive if !m.alive() => {
                        m.hp = (m.max_hp * it.power.max(1) / 100).clamp(1, m.max_hp);
                        true
                    }
                    ItemKind::Cure if m.st != Status::None => {
                        m.st = Status::None;
                        true
                    }
                    ItemKind::Mana if m.alive() => {
                        for x in &mut m.moves {
                            x.1 = (x.1 as i32 + it.power.max(1)).min(max_pp(&p.proj, &x.0) as i32) as u8;
                        }
                        true
                    }
                    _ => false,
                };
                if ok {
                    take_item(&mut p.bag, &f.item, 1);
                    f.note = format!("{}: fatto.", m.name(&p.proj));
                    if count_item(&p.bag, &f.item) == 0 {
                        f.page = FPage::Bag;
                        f.cur = f.cur.min(p.bag.len().saturating_sub(1));
                    }
                } else {
                    f.note = "Non avrebbe effetto.".into();
                }
            }
        }
        (FPage::Target, Key::Cancel) => f.page = FPage::Bag,
        (FPage::Target, _) => f.sel = nav(f.sel, p.mons.team.len()),
        _ => f.cur = nav(f.cur, n),
    }
    p.mode = Mode::Mon(s);
}

fn depot_key(p: &mut Play, k: Key) {
    let Mode::Mon(mut s) = core::mem::replace(&mut p.mode, Mode::Walk) else { return };
    let Screen::Depot(d) = &mut *s else { return };
    let n = if d.right { p.mons.depot.len() } else { p.mons.team.len() };
    d.note.clear();
    match k {
        Key::Cancel | Key::Menu => {
            p.run();
            return;
        }
        Key::Left | Key::Right => (d.right, d.cur) = (!d.right, 0),
        Key::Up if n > 0 => d.cur = (d.cur + n - 1) % n,
        Key::Down if n > 0 => d.cur = (d.cur + 1) % n,
        Key::Ok if n > 0 => {
            if d.right {
                if p.mons.team.len() >= TEAM {
                    d.note = "La squadra è piena.".into();
                } else {
                    let m = p.mons.depot.remove(d.cur);
                    d.note = format!("{} entra in squadra.", m.name(&p.proj));
                    p.mons.team.push(m);
                }
            } else if p.mons.team.len() <= 1 {
                d.note = "Serve almeno una creatura in squadra.".into();
            } else {
                let m = p.mons.team.remove(d.cur);
                d.note = format!("{} va nel deposito.", m.name(&p.proj));
                p.mons.depot.push(m);
            }
            let n = if d.right { p.mons.depot.len() } else { p.mons.team.len() };
            d.cur = d.cur.min(n.saturating_sub(1));
        }
        _ => {}
    }
    p.mode = Mode::Mon(s);
}

// ---------------------------------------------------------------- salvataggio e descrizione

fn mon_line(o: &mut String, kw: &str, m: &Mon) {
    let mv: Vec<String> = m.moves.iter().map(|(i, n)| format!("{i}:{n}")).collect();
    let st = match crate::format::status_text(m.st) {
        "" => "-",
        s => s,
    };
    let _ = writeln!(o, "mon {kw} {} {} {} {} {st} {} {}", m.sp, m.lv, m.xp, m.hp, m.sleep.min(9), if mv.is_empty() { "-".into() } else { mv.join(",") });
}

/// Righe del salvataggio (dopo quelle di `Play::save`).
pub fn save(p: &Play, o: &mut String) {
    for m in &p.mons.team {
        mon_line(o, "team", m);
    }
    for m in &p.mons.depot {
        mon_line(o, "box", m);
    }
    if !p.mons.seen.is_empty() {
        let _ = writeln!(o, "seen {}", p.mons.seen.join(" "));
    }
    if !p.mons.caught.is_empty() {
        let _ = writeln!(o, "caught {}", p.mons.caught.join(" "));
    }
    if let Some(h) = &p.mons.home {
        let _ = writeln!(o, "home {} {} {}", h.map, h.x, h.y);
    }
}

/// Riga del salvataggio che riguarda le creature; `false` se non è sua o non è valida.
pub fn load_line(p: &mut Play, w: &[&str]) -> bool {
    let n = |i: usize| -> Option<i64> { w.get(i)?.parse().ok() };
    match w.first().copied() {
        Some("mon") => {
            let Some(mut m) = w.get(2).and_then(|sp| Mon::new(&p.proj, sp, n(3).unwrap_or(1).clamp(1, 100) as u8)) else { return false };
            m.xp = n(4).unwrap_or(0) as u32;
            m.hp = (n(5).unwrap_or(0) as i32).clamp(0, m.max_hp);
            m.st = crate::format::status(w.get(6).copied().filter(|s| *s != "-").unwrap_or("")).unwrap_or_default();
            m.sleep = n(7).unwrap_or(0) as u8;
            if let Some(mv) = w.get(8).filter(|s| **s != "-") {
                m.moves = mv.split(',').filter_map(|x| x.split_once(':')).map(|(a, b)| (a.to_string(), b.parse().unwrap_or(0))).collect();
            }
            if w.get(1) == Some(&"box") {
                p.mons.depot.push(m);
            } else {
                p.mons.team.push(m);
            }
            true
        }
        Some("seen") => {
            p.mons.seen = w[1..].iter().map(|s| s.to_string()).collect();
            true
        }
        Some("caught") => {
            p.mons.caught = w[1..].iter().map(|s| s.to_string()).collect();
            true
        }
        Some("home") => {
            let (Some(m), Some(x), Some(y)) = (w.get(1), n(2), n(3)) else { return false };
            p.mons.home = Some(Loc { map: m.to_string(), x: x as u16, y: y as u16 });
            true
        }
        _ => false,
    }
}

/// Stato leggibile (MCP `playtest`): battaglia, menu, squadra.
pub fn describe(p: &Play, o: &mut String) {
    let pr = &p.proj;
    let list = |v: &[String], sel: usize| v.iter().enumerate().map(|(i, s)| if i == sel { format!("> {s}") } else { s.clone() }).collect::<Vec<_>>().join(" | ");
    let st = |s: Status| match s {
        Status::None => "",
        Status::Veleno => " VEL",
        Status::Sonno => " SON",
        Status::Brucia => " BRU",
    };
    if let Mode::Mon(s) = &p.mode {
        match &**s {
            Screen::Duel(d) => {
                let who = if d.trainer.is_empty() { "creatura selvatica".to_string() } else { format!("allenatore {}", d.tname) };
                let _ = writeln!(o, "battaglia (mostri) contro {who}");
                let f = &d.foes[d.foe];
                let _ = writeln!(o, "  avversario {} Lv{} PV {}/{}{} ({} rimaste)", f.name(pr), f.lv, f.hp, f.max_hp, st(f.st), d.foes.iter().filter(|m| m.alive()).count());
                let m = &d.team[d.me];
                let _ = writeln!(o, "  in campo {} Lv{} PV {}/{}{}", m.name(pr), m.lv, m.hp, m.max_hp, st(m.st));
                match d.text() {
                    Some(t) => {
                        let _ = writeln!(o, "  testo: {t}");
                    }
                    None => {
                        let _ = writeln!(o, "  comandi: [{}]", list(&d.options(pr), d.cursor()));
                    }
                }
            }
            Screen::Field(f) => {
                let page = match f.page {
                    FPage::Main => "principale",
                    FPage::Team => "squadra",
                    FPage::Card => "scheda",
                    FPage::Dex => "bestiario",
                    FPage::Bag => "borsa",
                    FPage::Target => "su chi",
                };
                let sel = if matches!(f.page, FPage::Target | FPage::Card) { f.sel } else { f.cur };
                let _ = writeln!(o, "menu {page}: [{}]", list(&field_rows(p, f), sel));
                if !f.note.is_empty() {
                    let _ = writeln!(o, "avviso: {}", f.note);
                }
            }
            Screen::Depot(d) => {
                let rows: Vec<String> = if d.right { &p.mons.depot } else { &p.mons.team }.iter().map(|m| format!("{} Lv{}", m.name(pr), m.lv)).collect();
                let _ = writeln!(o, "deposito ({}): [{}]", if d.right { "deposito" } else { "squadra" }, list(&rows, d.cur));
                if !d.note.is_empty() {
                    let _ = writeln!(o, "avviso: {}", d.note);
                }
            }
        }
    }
    if !on(p) {
        return;
    }
    let team = match &p.mode {
        Mode::Mon(s) => match &**s {
            Screen::Duel(d) => &d.team,
            _ => &p.mons.team,
        },
        _ => &p.mons.team,
    };
    for m in team {
        let mv: Vec<&str> = m.moves.iter().map(|(i, _)| pr.skill(i).map(|s| s.name.as_str()).unwrap_or(i)).collect();
        let _ = writeln!(o, "creatura: {} Lv{} PV {}/{}{} PE {} mosse {}", m.name(pr), m.lv, m.hp, m.max_hp, st(m.st), m.xp, mv.join(", "));
    }
    let _ = writeln!(o, "deposito: {}  bestiario: {} visti, {} catturati", p.mons.depot.len(), p.mons.seen.len(), p.mons.caught.len());
}

/// Nome del modo per `describe`.
pub fn mode_name(s: &Screen) -> &'static str {
    match s {
        Screen::Duel(_) => "battaglia",
        Screen::Field(_) => "menu",
        Screen::Depot(_) => "deposito",
    }
}

// ---------------------------------------------------------------- giocatore automatico

/// Tasto che il bot preme ora (battaglie: mossa più efficace, cure, catture; menu: esce).
pub fn auto(p: &Play) -> Key {
    let Mode::Mon(s) = &p.mode else { return Key::Ok };
    let Screen::Duel(d) = &**s else { return Key::Cancel };
    if d.text().is_some() {
        return Key::Ok;
    }
    let pr = &p.proj;
    let m = &d.team[d.me];
    let f = &d.foes[d.foe];
    let items = d.items(pr);
    let find = |kind: ItemKind| items.iter().position(|&i| pr.item(&d.bag[i].0).is_some_and(|it| it.kind == kind));
    let catch = d.trainer.is_empty() && d.new_species && d.team.len() < TEAM && f.hp * 2 <= f.max_hp;
    let heal = m.hp * 3 < m.max_hp && f.hp * 4 > f.max_hp;
    let fe = element_of(pr, &f.sp);
    let me_el = element_of(pr, &m.sp);
    let best_move = || -> usize {
        (0..m.moves.len())
            .filter(|&i| m.moves[i].1 > 0)
            .max_by_key(|&i| {
                let s = pr.skill(&m.moves[i].0);
                let (pw, el) = s.map(|s| (s.power, s.element.as_str())).unwrap_or((0, ""));
                let stab = if !el.is_empty() && el == me_el { 3 } else { 2 };
                pw * effect(pr, el, fe) * stab
            })
            .unwrap_or(0)
    };
    let (want, grid) = match &d.phase {
        DPhase::Main(_) => {
            let t = if (catch && find(ItemKind::Catch).is_some()) || (heal && find(ItemKind::Heal).is_some()) { 2 } else { 0 };
            (t, true)
        }
        DPhase::Moves(_) => (best_move(), true),
        DPhase::Bag(_) => {
            let k = if catch { find(ItemKind::Catch) } else { find(ItemKind::Heal) };
            match k {
                Some(k) => (k, false),
                None => return Key::Cancel,
            }
        }
        DPhase::Target { .. } => (d.me, false),
        DPhase::Team { forced, .. } => {
            // La più in forze, meglio se forte contro l'avversario.
            let best = (0..d.team.len()).filter(|&i| d.team[i].alive() && i != d.me).max_by_key(|&i| d.team[i].hp * effect(pr, element_of(pr, &d.team[i].sp), fe));
            match best {
                Some(b) => (b, false),
                None if !forced => return Key::Cancel,
                None => return Key::Ok,
            }
        }
        DPhase::End => return Key::Ok,
    };
    let c = d.cursor();
    if c == want {
        Key::Ok
    } else if grid {
        if (c ^ want) & 1 != 0 {
            Key::Right
        } else {
            Key::Down
        }
    } else if c < want {
        Key::Down
    } else {
        Key::Up
    }
}

// ---------------------------------------------------------------- controllo

/// Problemi del database dei mostri: (errore?, dove, messaggio).
pub fn problems(p: &Project) -> Vec<(bool, String, String)> {
    let mut v = Vec::new();
    let mut need = |w: &str, what: &str, id: &str, ok: bool| {
        if !id.is_empty() && !ok {
            v.push((true, w.to_string(), format!("{what} '{id}' non esiste")));
        }
    };
    for e in &p.elements {
        let w = format!("element {}", e.id);
        for x in e.strong.iter().chain(&e.weak) {
            need(&w, "elemento", x, p.element(x).is_some());
        }
    }
    for s in &p.skills {
        need(&format!("skill {}", s.id), "elemento", &s.element, p.element(&s.element).is_some());
    }
    for c in &p.creatures {
        let w = format!("creature {}", c.id);
        need(&w, "elemento", &c.element, p.element(&c.element).is_some());
        need(&w, "evoluzione", &c.evolve, p.creature(&c.evolve).is_some());
        for (m, _) in &c.learn {
            need(&w, "mossa", m, p.skill(m).is_some());
        }
    }
    for t in &p.trainers {
        let w = format!("trainer {}", t.id);
        for (c, _) in &t.team {
            need(&w, "creatura", c, p.creature(c).is_some());
        }
    }
    for m in &p.maps {
        for (c, _, _) in &m.wild {
            need(&format!("map {}", m.id), "creatura", c, p.creature(c).is_some());
        }
    }
    for (kw, list) in [("event", &p.events), ("cutscene", &p.cutscenes)] {
        for s in list {
            let w = format!("{kw} {}", s.id);
            for c in &s.cmds {
                match c {
                    Cmd::Trainer(t) => need(&w, "allenatore", t, p.trainer(t).is_some()),
                    Cmd::GiveMon(m, _) | Cmd::If { cond: Cond::Mon(m), .. } => need(&w, "creatura", m, p.creature(m).is_some()),
                    _ => {}
                }
            }
        }
    }
    if p.game.battle != BattleKind::Mostri && (!p.creatures.is_empty() || !p.trainers.is_empty()) {
        v.push((false, "game".into(), "ci sono creature ma il gioco non usa battle=mostri".into()));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj() -> Project {
        let mut s = String::from(crate::presets::MOSTRI);
        s.push_str("game \"T\" start=m:0,0 battle=mostri party=io\nactor io \"Io\" class=allenatore look=eroe\nend\nmap m \"M\" wild=frullo:3\n  |\"\"\"\"\nend\n");
        crate::format::parse(&s).unwrap()
    }

    /// Solo Ok: Lotta, prima mossa, avanti col testo.
    fn run(d: &mut Duel, p: &Project) {
        for _ in 0..400 {
            if d.result.is_some() {
                return;
            }
            d.key(p, Key::Ok);
        }
    }

    #[test]
    fn stats_and_learn() {
        let p = proj();
        let m = Mon::new(&p, "scintillo", 5).unwrap();
        assert_eq!(m.lv, 5);
        assert!(m.max_hp > 15 && m.moves.len() >= 2, "{m:?}");
        assert_eq!(effect(&p, "brace", "linfa"), 200);
        assert_eq!(effect(&p, "brace", "marea"), 50);
        assert_eq!(effect(&p, "", "marea"), 100);
        assert!(xp_for(6) > xp_for(5));
        assert!(problems(&p).iter().all(|x| !x.0), "{:?}", problems(&p));
    }

    #[test]
    fn wild_duel_win_and_level() {
        let p = proj();
        let team = alloc::vec![Mon::new(&p, "scintillo", 9).unwrap()];
        let mut d = Duel::wild(&p, team, Vec::new(), "frullo", 2, 7, &[]).unwrap();
        assert_eq!(d.text(), Some("Appare Frullo selvatico!"));
        run(&mut d, &p);
        assert_eq!(d.result, Some(Outcome::Won));
        assert!(d.team[0].xp > xp_for(9));
    }

    #[test]
    fn catch_and_trainer() {
        let p = proj();
        let team = alloc::vec![Mon::new(&p, "scintillo", 30).unwrap()];
        let bag = alloc::vec![(String::from("sfera_oro"), 3)];
        let mut d = Duel::wild(&p, team.clone(), bag, "frullo", 2, 3, &[]).unwrap();
        while d.text().is_some() {
            d.key(&p, Key::Ok);
        }
        // Borsa > Sfera d'oro, con l'avversario quasi esausto: presa sicura.
        d.foes[0].hp = 1;
        d.key(&p, Key::Down);
        assert_eq!(d.phase, DPhase::Main(2));
        d.key(&p, Key::Ok);
        d.key(&p, Key::Ok);
        for _ in 0..20 {
            if d.result.is_some() {
                break;
            }
            d.key(&p, Key::Ok);
        }
        assert_eq!(d.result, Some(Outcome::Caught));
        assert_eq!(d.caught.as_ref().unwrap().sp, "frullo");
        // Allenatore: niente fuga, si vince e si guadagna il premio.
        let mut d = Duel::trainer(&p, team, Vec::new(), "tito", 5).unwrap();
        while d.text().is_some() {
            d.key(&p, Key::Ok);
        }
        d.key(&p, Key::Down);
        d.key(&p, Key::Right);
        d.key(&p, Key::Ok);
        assert_eq!(d.text(), Some("Non si scappa da una sfida!"));
        run(&mut d, &p);
        assert_eq!(d.result, Some(Outcome::Won));
        assert!(d.gold > 0);
    }

    #[test]
    fn grass_save_load_and_bot() {
        let p = proj();
        let mut g = Play::new(&p);
        give(&mut g, "scintillo", 8);
        assert!(test(&g, &Cond::Mon("scintillo".into())) && test(&g, &Cond::Caught(1)));
        g.proj.maps[0].rate = 255;
        crate::play::testkit::go(&mut g, Key::Right);
        assert!(matches!(g.mode, Mode::Mon(_)), "{}", g.describe());
        assert!(g.describe().contains("contro creatura selvatica"));
        for _ in 0..400 {
            if !matches!(g.mode, Mode::Mon(_)) {
                break;
            }
            let k = auto(&g);
            g.key(k);
            g.tick();
        }
        assert!(matches!(g.mode, Mode::Walk), "{}", g.describe());
        assert!(g.mons.seen.contains(&"frullo".to_string()));
        let s = g.save();
        let q = Play::load(&p, &s).unwrap();
        assert_eq!(q.mons, g.mons);
        assert_eq!(q.save(), s);
    }
}
