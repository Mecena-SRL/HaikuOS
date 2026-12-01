//! Combattimento a preset: `Turni` (tutti scelgono, poi si agisce per velocità) e `Atb`
//! (barre che si riempiono con la velocità; il tempo si ferma mentre un menu è aperto).
//! Gruppo e borsa sono copie: a fine battaglia `Play` le riprende (`party`, `bag`, `gold`).
//! Formule intere: fisico = atk*2 - def (+potere/2), magia = potere + mag*2 - def/2,
//! cura = potere + mag; variazione ±1/8; difendersi dimezza il danno.

use crate::model::*;
use crate::play::{add_item, count_item, take_item, Hero, Key, Rng};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Pausa in tick dopo ogni azione (per animazioni e lettura del registro).
pub const ACT_TICKS: u8 = 30;
/// Barra ATB piena.
pub const GAUGE: u16 = 400;
/// Durata dell'indicatore di colpo.
pub const HIT_TICKS: u8 = 24;
/// Righe tenute nel registro.
pub const LOG_LINES: usize = 6;
pub const COMMANDS: [&str; 5] = ["Attacca", "Abilità", "Oggetto", "Difendi", "Fuggi"];

/// Un combattente: eroe (i primi `heroes`) o nemico.
#[derive(Clone, Debug, Default)]
pub struct Unit {
    pub name: String,
    pub look: String,
    pub foe: bool,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub atk: i32,
    pub def: i32,
    pub mag: i32,
    pub spd: i32,
    pub skills: Vec<String>,
    /// Barra ATB (0..=GAUGE).
    pub gauge: u16,
    /// Si sta difendendo fino alla sua prossima azione.
    pub guard: bool,
    xp: u32,
    gold: u32,
    drop: String,
}

impl Unit {
    pub fn alive(&self) -> bool {
        self.hp > 0
    }
}

/// Azione scelta; l'indice è l'unità bersaglio (ignorato per i colpi a tutti).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Act {
    Attack(usize),
    Skill(String, usize),
    Item(String, usize),
    Defend,
    Flee,
}

impl Act {
    fn at(self, t: usize) -> Act {
        match self {
            Act::Attack(_) => Act::Attack(t),
            Act::Skill(s, _) => Act::Skill(s, t),
            Act::Item(i, _) => Act::Item(i, t),
            a => a,
        }
    }
}

/// Stato dei menu: chi sceglie, dove è il cursore.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Nessuna scelta: azioni in corso o barre che si riempiono.
    Wait,
    Cmd {
        hero: usize,
        cur: usize,
    },
    Skill {
        hero: usize,
        cur: usize,
    },
    Item {
        hero: usize,
        cur: usize,
    },
    /// `cur` è l'indice dell'unità bersaglio.
    Target {
        hero: usize,
        act: Act,
        cur: usize,
    },
    Won,
    Lost,
    Fled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Won,
    Lost,
    Fled,
}

/// Colpo da animare: unità, numero da mostrare, cura o danno, tick rimasti.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    pub unit: usize,
    pub amount: i32,
    pub heal: bool,
    pub ticks: u8,
}

#[derive(Clone, Debug)]
pub struct Battle {
    pub kind: BattleKind,
    pub troop: String,
    /// Eroi (stesso ordine di `party`) e poi nemici.
    pub units: Vec<Unit>,
    pub heroes: usize,
    pub party: Vec<Hero>,
    pub bag: Vec<(String, u16)>,
    /// Oro vinto.
    pub gold: u32,
    pub phase: Phase,
    pub log: Vec<String>,
    pub hits: Vec<Hit>,
    pub round: u32,
    /// Esito, dopo che il giocatore ha chiuso la schermata finale.
    pub over: Option<Outcome>,
    /// Effetti e musica chiesti (preset di `presets::AUDIO`): `Play` li porta fuori.
    pub sfx: Vec<&'static str>,
    pub music: Option<&'static str>,
    flee: bool,
    queue: Vec<(usize, Act)>,
    plans: Vec<(usize, Act)>,
    ready: Vec<usize>,
    timer: u8,
    rng: Rng,
}

/// Effetto di un oggetto su PV/PM; `None` se non serve. Rianimare: `power` = % dei PV massimi.
pub fn apply_item(it: &Item, hp: &mut i32, max_hp: i32, mp: &mut i32, max_mp: i32) -> Option<i32> {
    match it.kind {
        ItemKind::Heal if *hp > 0 && *hp < max_hp => {
            let n = it.power.min(max_hp - *hp);
            *hp += n;
            Some(n)
        }
        ItemKind::Mana if *hp > 0 && *mp < max_mp => {
            let n = it.power.min(max_mp - *mp);
            *mp += n;
            Some(n)
        }
        ItemKind::Revive if *hp <= 0 => {
            *hp = (max_hp * it.power / 100).clamp(1, max_hp.max(1));
            Some(*hp)
        }
        _ => None,
    }
}

fn usable(k: ItemKind) -> bool {
    matches!(k, ItemKind::Heal | ItemKind::Mana | ItemKind::Revive)
}

impl Battle {
    /// Nuova battaglia contro il gruppo `troop`; `None` se il gruppo non esiste o è vuoto.
    pub fn new(proj: &Project, troop: &str, party: Vec<Hero>, bag: Vec<(String, u16)>, seed: u32) -> Option<Battle> {
        let t = proj.troop(troop)?;
        let mut units: Vec<Unit> = party
            .iter()
            .map(|h| Unit {
                name: h.name.clone(),
                look: h.look.clone(),
                hp: h.hp,
                max_hp: h.max_hp,
                mp: h.mp,
                max_mp: h.max_mp,
                atk: h.atk,
                def: h.def,
                mag: h.mag,
                spd: h.spd,
                skills: h.skills.clone(),
                ..Default::default()
            })
            .collect();
        let heroes = units.len();
        for (i, id) in t.enemies.iter().enumerate() {
            let Some(e) = proj.enemy(id) else { continue };
            // Nemici uguali: "Slime A", "Slime B".
            let name = if t.enemies.iter().filter(|x| *x == id).count() > 1 {
                format!("{} {}", e.name, (b'A' + t.enemies[..i].iter().filter(|x| *x == id).count() as u8) as char)
            } else {
                e.name.clone()
            };
            let u = Unit {
                name,
                look: e.look.clone(),
                foe: true,
                hp: e.hp,
                max_hp: e.hp,
                atk: e.atk,
                def: e.def,
                mag: e.mag,
                spd: e.spd,
                skills: e.skills.clone(),
                xp: e.xp,
                gold: e.gold,
                drop: e.drop.clone(),
                ..Default::default()
            };
            units.push(u);
        }
        if units.len() == heroes || heroes == 0 {
            return None;
        }
        let mut b = Battle {
            kind: if proj.game.battle == BattleKind::Atb { BattleKind::Atb } else { BattleKind::Turni },
            troop: troop.into(),
            units,
            heroes,
            party,
            bag,
            gold: 0,
            phase: Phase::Wait,
            log: Vec::new(),
            hits: Vec::new(),
            round: 1,
            over: None,
            sfx: Vec::new(),
            music: None,
            flee: t.flee,
            queue: Vec::new(),
            plans: Vec::new(),
            ready: Vec::new(),
            timer: 0,
            rng: Rng::new(seed),
        };
        let names: Vec<&str> = b.units[heroes..].iter().map(|u| u.name.as_str()).collect();
        let line = format!("Appaiono: {}!", names.join(", "));
        b.say(line);
        for i in 0..b.units.len() {
            b.units[i].gauge = b.rng.below(GAUGE as u32 / 2) as u16;
        }
        if b.kind == BattleKind::Turni {
            b.phase = b.first_hero().map(|hero| Phase::Cmd { hero, cur: 0 }).unwrap_or(Phase::Wait);
        }
        Some(b)
    }

    fn say(&mut self, s: String) {
        if self.log.len() >= LOG_LINES {
            self.log.remove(0);
        }
        self.log.push(s);
    }

    fn first_hero(&self) -> Option<usize> {
        (0..self.heroes).find(|&i| self.units[i].alive())
    }

    fn side_alive(&self, foe: bool) -> bool {
        self.units.iter().any(|u| u.foe == foe && u.alive())
    }

    /// Oggetti usabili in battaglia (indice nella borsa).
    fn items(&self, proj: &Project) -> Vec<usize> {
        (0..self.bag.len()).filter(|&i| proj.item(&self.bag[i].0).map(|it| usable(it.kind)).unwrap_or(false)).collect()
    }

    /// Agisce sugli alleati (cure, oggetti) o sui nemici.
    fn ally_act(proj: &Project, act: &Act) -> bool {
        match act {
            Act::Skill(s, _) => proj.skill(s).map(|s| s.kind == SkillKind::Heal).unwrap_or(false),
            Act::Item(..) => true,
            _ => false,
        }
    }

    fn revive_act(proj: &Project, act: &Act) -> bool {
        matches!(act, Act::Item(i, _) if proj.item(i).map(|it| it.kind == ItemKind::Revive).unwrap_or(false))
    }

    /// Bersagli validi per `act` scelto da un eroe.
    fn targets(&self, proj: &Project, act: &Act) -> Vec<usize> {
        let ally = Self::ally_act(proj, act);
        let dead = Self::revive_act(proj, act);
        (0..self.units.len()).filter(|&i| self.units[i].foe != ally && self.units[i].alive() != dead).collect()
    }

    /// Voci del menu aperto (comandi, abilità con PM, oggetti, bersagli).
    pub fn options(&self, proj: &Project) -> Vec<String> {
        match &self.phase {
            Phase::Cmd { .. } => COMMANDS.iter().map(|s| String::from(*s)).collect(),
            Phase::Skill { hero, .. } => self.units[*hero].skills.iter().map(|s| proj.skill(s).map(|k| format!("{} ({} PM)", k.name, k.mp)).unwrap_or_else(|| s.clone())).collect(),
            Phase::Item { .. } => self.items(proj).iter().map(|&i| format!("{} x{}", proj.item(&self.bag[i].0).map(|it| it.name.as_str()).unwrap_or(""), self.bag[i].1)).collect(),
            Phase::Target { act, .. } => self.targets(proj, act).iter().map(|&i| self.units[i].name.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// Posizione del cursore nelle `options`.
    pub fn cursor(&self, proj: &Project) -> usize {
        match &self.phase {
            Phase::Cmd { cur, .. } | Phase::Skill { cur, .. } | Phase::Item { cur, .. } => *cur,
            Phase::Target { act, cur, .. } => self.targets(proj, act).iter().position(|t| t == cur).unwrap_or(0),
            _ => 0,
        }
    }

    /// Eroe che sta scegliendo.
    pub fn chooser(&self) -> Option<usize> {
        match &self.phase {
            Phase::Cmd { hero, .. } | Phase::Skill { hero, .. } | Phase::Item { hero, .. } | Phase::Target { hero, .. } => Some(*hero),
            _ => None,
        }
    }

    /// Unità puntata dal cursore dei bersagli (per evidenziarla).
    pub fn target_unit(&self) -> Option<usize> {
        match &self.phase {
            Phase::Target { cur, .. } => Some(*cur),
            _ => None,
        }
    }

    pub fn key(&mut self, proj: &Project, k: Key) {
        let step = match k {
            Key::Up | Key::Left => -1,
            Key::Down | Key::Right => 1,
            _ => 0,
        };
        let wrap = |cur: usize, n: usize| if n == 0 { 0 } else { (cur as i32 + step).rem_euclid(n as i32) as usize };
        if !matches!(self.phase, Phase::Wait | Phase::Won | Phase::Lost | Phase::Fled) {
            self.sfx.push(match k {
                Key::Ok => "ok",
                Key::Cancel => "annulla",
                _ => "cursore",
            });
        }
        match self.phase.clone() {
            Phase::Won | Phase::Lost | Phase::Fled => {
                if k == Key::Ok {
                    self.over = Some(match self.phase {
                        Phase::Won => Outcome::Won,
                        Phase::Lost => Outcome::Lost,
                        _ => Outcome::Fled,
                    });
                }
            }
            Phase::Wait => {}
            Phase::Cmd { hero, cur } => match k {
                Key::Ok => match cur {
                    0 => self.aim(proj, hero, Act::Attack(0)),
                    1 if !self.units[hero].skills.is_empty() => self.phase = Phase::Skill { hero, cur: 0 },
                    2 if !self.items(proj).is_empty() => self.phase = Phase::Item { hero, cur: 0 },
                    3 => self.commit(proj, hero, Act::Defend),
                    4 => self.commit(proj, hero, Act::Flee),
                    _ => {}
                },
                Key::Cancel if self.kind == BattleKind::Turni => {
                    if let Some((h, _)) = self.plans.pop() {
                        self.phase = Phase::Cmd { hero: h, cur: 0 };
                    }
                }
                _ => self.phase = Phase::Cmd { hero, cur: wrap(cur, COMMANDS.len()) },
            },
            Phase::Skill { hero, cur } => match k {
                Key::Ok => {
                    let Some(s) = self.units[hero].skills.get(cur).and_then(|s| proj.skill(s)) else { return };
                    if self.units[hero].mp < s.mp {
                        return;
                    }
                    let act = Act::Skill(s.id.clone(), hero);
                    if s.all {
                        self.commit(proj, hero, act);
                    } else {
                        self.aim(proj, hero, act);
                    }
                }
                Key::Cancel => self.phase = Phase::Cmd { hero, cur: 1 },
                _ => self.phase = Phase::Skill { hero, cur: wrap(cur, self.units[hero].skills.len()) },
            },
            Phase::Item { hero, cur } => {
                let list = self.items(proj);
                match k {
                    Key::Ok => {
                        if let Some(&i) = list.get(cur) {
                            let id = self.bag[i].0.clone();
                            self.aim(proj, hero, Act::Item(id, hero));
                        }
                    }
                    Key::Cancel => self.phase = Phase::Cmd { hero, cur: 2 },
                    _ => self.phase = Phase::Item { hero, cur: wrap(cur, list.len()) },
                }
            }
            Phase::Target { hero, act, cur } => {
                let list = self.targets(proj, &act);
                let back = match act {
                    Act::Skill(..) => Phase::Skill { hero, cur: 0 },
                    Act::Item(..) => Phase::Item { hero, cur: 0 },
                    _ => Phase::Cmd { hero, cur: 0 },
                };
                match k {
                    Key::Ok if list.contains(&cur) => self.commit(proj, hero, act.at(cur)),
                    Key::Cancel => self.phase = back,
                    Key::Menu | Key::Ok => {}
                    _ => {
                        let p = list.iter().position(|&t| t == cur).unwrap_or(0);
                        if let Some(&t) = list.get(wrap(p, list.len())) {
                            self.phase = Phase::Target { hero, act, cur: t };
                        }
                    }
                }
            }
        }
    }

    /// Apre la scelta del bersaglio (predefinito: l'eroe stesso per le cure, il primo nemico).
    fn aim(&mut self, proj: &Project, hero: usize, act: Act) {
        let list = self.targets(proj, &act);
        let Some(&first) = list.first() else { return };
        let cur = if list.contains(&hero) { hero } else { first };
        self.phase = Phase::Target { hero, act, cur };
    }

    fn commit(&mut self, proj: &Project, hero: usize, act: Act) {
        match self.kind {
            BattleKind::Turni | BattleKind::Mostri => {
                self.plans.push((hero, act));
                match (hero + 1..self.heroes).find(|&i| self.units[i].alive()) {
                    Some(h) => self.phase = Phase::Cmd { hero: h, cur: 0 },
                    None => {
                        for i in self.heroes..self.units.len() {
                            if self.units[i].alive() {
                                let a = self.ai(proj, i);
                                self.plans.push((i, a));
                            }
                        }
                        let mut p = core::mem::take(&mut self.plans);
                        let u = &self.units;
                        p.sort_by_key(|(i, _)| -u[*i].spd);
                        self.queue = p;
                        self.phase = Phase::Wait;
                    }
                }
            }
            BattleKind::Atb => {
                self.queue.push((hero, act));
                self.units[hero].gauge = 0;
                self.ready.retain(|&h| h != hero);
                self.phase = Phase::Wait;
            }
        }
    }

    /// Nemico: un eroe a caso; a volte una delle sue abilità (PM illimitati).
    fn ai(&mut self, proj: &Project, i: usize) -> Act {
        let alive: Vec<usize> = (0..self.heroes).filter(|&h| self.units[h].alive()).collect();
        let t = if alive.is_empty() { 0 } else { alive[self.rng.below(alive.len() as u32) as usize] };
        let n = self.units[i].skills.len();
        if n > 0 && self.rng.below(3) == 0 {
            let s = self.units[i].skills[self.rng.below(n as u32) as usize].clone();
            let heal = proj.skill(&s).map(|s| s.kind == SkillKind::Heal).unwrap_or(false);
            return Act::Skill(s, if heal { i } else { t });
        }
        Act::Attack(t)
    }

    pub fn tick(&mut self, proj: &Project) {
        for h in &mut self.hits {
            h.ticks -= 1;
        }
        self.hits.retain(|h| h.ticks > 0);
        if matches!(self.phase, Phase::Won | Phase::Lost | Phase::Fled) {
            return;
        }
        if self.timer > 0 {
            self.timer -= 1;
            return;
        }
        if !self.queue.is_empty() {
            let (a, act) = self.queue.remove(0);
            if self.perform(proj, a, act) {
                self.timer = ACT_TICKS;
            }
            self.check_end(proj);
            return;
        }
        if self.phase != Phase::Wait {
            return; // menu aperto: in ATB il tempo è fermo
        }
        match self.kind {
            BattleKind::Turni | BattleKind::Mostri => {
                self.round += 1;
                if let Some(hero) = self.first_hero() {
                    self.phase = Phase::Cmd { hero, cur: 0 };
                }
            }
            BattleKind::Atb => {
                let u = &self.units;
                self.ready.retain(|&h| u[h].alive());
                if let Some(&hero) = self.ready.first() {
                    self.phase = Phase::Cmd { hero, cur: 0 };
                    return;
                }
                for i in 0..self.units.len() {
                    let u = &mut self.units[i];
                    if !u.alive() || u.gauge >= GAUGE {
                        continue;
                    }
                    u.gauge = (u.gauge + (u.spd.max(0) as u16 + 4)).min(GAUGE);
                    if u.gauge == GAUGE {
                        if u.foe {
                            u.gauge = 0;
                            let a = self.ai(proj, i);
                            self.queue.push((i, a));
                        } else {
                            self.ready.push(i);
                        }
                    }
                }
            }
        }
    }

    /// Primo bersaglio valido del lato giusto se `t` non lo è più.
    fn fix(&self, t: usize, foe: bool, dead: bool) -> usize {
        let ok = |i: usize| self.units.get(i).map(|u| u.foe == foe && u.alive() != dead).unwrap_or(false);
        if ok(t) {
            t
        } else {
            (0..self.units.len()).find(|&i| ok(i)).unwrap_or(t)
        }
    }

    fn vary(&mut self, n: i32) -> i32 {
        let v = n / 8;
        if v > 0 {
            n + self.rng.below(2 * v as u32 + 1) as i32 - v
        } else {
            n
        }
    }

    fn damage(&mut self, t: usize, mut d: i32) {
        let u = &mut self.units[t];
        if u.guard {
            d /= 2;
        }
        let d = d.max(1);
        u.hp = (u.hp - d).max(0);
        self.sfx.push("colpo");
        let (name, dead, foe) = (u.name.clone(), u.hp == 0, u.foe);
        if dead {
            u.gauge = 0;
        }
        self.hits.push(Hit { unit: t, amount: d, heal: false, ticks: HIT_TICKS });
        self.say(format!("{name} subisce {d} danni."));
        if dead {
            self.say(format!("{name} {}", if foe { "è sconfitto!" } else { "è a terra!" }));
        }
    }

    fn heal(&mut self, t: usize, n: i32) {
        let u = &mut self.units[t];
        if !u.alive() {
            return;
        }
        let n = n.min(u.max_hp - u.hp).max(0);
        u.hp += n;
        self.sfx.push("cura");
        let name = u.name.clone();
        self.hits.push(Hit { unit: t, amount: n, heal: true, ticks: HIT_TICKS });
        self.say(format!("{name} recupera {n} PV."));
    }

    /// Esegue un'azione; `false` se l'attore non può agire (niente pausa).
    fn perform(&mut self, proj: &Project, a: usize, act: Act) -> bool {
        if !self.units[a].alive() {
            return false;
        }
        self.units[a].guard = false;
        let (name, foe) = (self.units[a].name.clone(), self.units[a].foe);
        match act {
            Act::Attack(t) => {
                let t = self.fix(t, !foe, false);
                let d = self.vary(self.units[a].atk * 2 - self.units[t].def);
                self.say(format!("{name} attacca!"));
                self.damage(t, d);
            }
            Act::Skill(id, t) => {
                let Some(s) = proj.skill(&id) else { return false };
                if !foe {
                    if self.units[a].mp < s.mp {
                        self.say(format!("{name}: PM insufficienti."));
                        return true;
                    }
                    self.units[a].mp -= s.mp;
                }
                self.say(format!("{name} usa {}!", s.name));
                if s.kind == SkillKind::Magic {
                    self.sfx.push("magia");
                }
                let side = if s.kind == SkillKind::Heal { foe } else { !foe };
                let list: Vec<usize> =
                    if s.all { (0..self.units.len()).filter(|&i| self.units[i].foe == side && self.units[i].alive()).collect() } else { alloc::vec![self.fix(t, side, false)] };
                let u = &self.units[a];
                let (atk, mag) = (u.atk, u.mag);
                for t in list {
                    let def = self.units[t].def;
                    match s.kind {
                        SkillKind::Physical => {
                            let d = self.vary(atk * 2 + s.power / 2 - def);
                            self.damage(t, d)
                        }
                        SkillKind::Magic => {
                            let d = self.vary(s.power + mag * 2 - def / 2);
                            self.damage(t, d)
                        }
                        SkillKind::Heal => {
                            let n = self.vary(s.power + mag);
                            self.heal(t, n)
                        }
                    }
                }
            }
            Act::Item(id, t) => {
                let Some(it) = proj.item(&id) else { return false };
                if count_item(&self.bag, &id) == 0 {
                    self.say(format!("Non ci sono più {}.", it.name));
                    return true;
                }
                let t = self.fix(t, foe, it.kind == ItemKind::Revive);
                let u = &mut self.units[t];
                let (max_hp, max_mp) = (u.max_hp, u.max_mp);
                let r = apply_item(it, &mut u.hp, max_hp, &mut u.mp, max_mp);
                let tn = u.name.clone();
                self.say(format!("{name} usa {}!", it.name));
                match r {
                    Some(n) => {
                        take_item(&mut self.bag, &id, 1);
                        self.hits.push(Hit { unit: t, amount: n, heal: true, ticks: HIT_TICKS });
                        self.sfx.push("cura");
                        let what = if it.kind == ItemKind::Mana { "PM" } else { "PV" };
                        self.say(format!("{tn} recupera {n} {what}."));
                    }
                    None => self.say(String::from("Non ha effetto.")),
                }
            }
            Act::Defend => {
                self.units[a].guard = true;
                self.say(format!("{name} si difende."));
            }
            Act::Flee => {
                let avg = |foe: bool| {
                    let v: Vec<i32> = self.units.iter().filter(|u| u.foe == foe && u.alive()).map(|u| u.spd).collect();
                    v.iter().sum::<i32>() / (v.len().max(1) as i32)
                };
                let chance = (50 + (avg(false) - avg(true)) * 5).clamp(10, 95) as u32;
                if !self.flee {
                    self.say(String::from("Impossibile fuggire!"));
                } else if self.rng.below(100) < chance {
                    self.say(String::from("Fuga riuscita!"));
                    self.sfx.push("scale");
                    self.phase = Phase::Fled;
                } else {
                    self.say(String::from("Fuga fallita!"));
                }
            }
        }
        true
    }

    /// Riporta PV e PM nel gruppo.
    fn sync(&mut self) {
        for (h, u) in self.party.iter_mut().zip(&self.units) {
            h.hp = u.hp;
            h.mp = u.mp;
        }
    }

    fn check_end(&mut self, proj: &Project) {
        if self.phase == Phase::Fled {
            self.sync();
        } else if !self.side_alive(false) {
            self.sync();
            self.queue.clear();
            self.phase = Phase::Lost;
            self.sfx.push("sconfitta");
            self.music = Some("");
            self.say(String::from("Il gruppo è stato sconfitto..."));
        } else if !self.side_alive(true) {
            self.win(proj);
        }
    }

    /// Vittoria: PE agli eroi in piedi, oro, oggetti lasciati (metà delle volte).
    fn win(&mut self, proj: &Project) {
        self.sync();
        self.queue.clear();
        self.phase = Phase::Won;
        self.music = Some("vittoria");
        let foes = &self.units[self.heroes..];
        let xp: u32 = foes.iter().map(|u| u.xp).sum();
        self.gold = foes.iter().map(|u| u.gold).sum();
        let drops: Vec<String> = foes.iter().map(|u| u.drop.clone()).filter(|d| !d.is_empty()).collect();
        self.say(format!("Vittoria! {xp} PE e {} oro.", self.gold));
        for i in 0..self.party.len() {
            if self.party[i].hp > 0 && self.party[i].gain(proj, xp) {
                let h = &self.party[i];
                let line = format!("{} sale al livello {}!", h.name, h.lv);
                self.say(line);
            }
        }
        for d in drops {
            if self.rng.below(2) == 0 {
                add_item(&mut self.bag, &d, 1);
                let name = proj.item(&d).map(|it| it.name.as_str()).unwrap_or(&d);
                self.say(format!("Trovato: {name}."));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::testkit::project;
    use Key::*;

    fn party(proj: &Project, ids: &[&str]) -> Vec<Hero> {
        ids.iter().map(|id| Hero::new(proj, id).unwrap()).collect()
    }

    /// Lascia scorrere il tempo finché qualcuno deve scegliere o la battaglia finisce.
    fn run(b: &mut Battle, proj: &Project) {
        for _ in 0..5000 {
            if b.phase != Phase::Wait {
                return;
            }
            b.tick(proj);
        }
        panic!("battaglia ferma: {:?}", b.log);
    }

    #[test]
    fn turni_commands_targets_and_order() {
        let mut proj = project("");
        proj.enemies.iter_mut().find(|e| e.id == "slime").unwrap().hp = 200;
        let bag = alloc::vec![(String::from("pozione"), 1)];
        let mut b = Battle::new(&proj, "slimes", party(&proj, &["lia", "bo"]), bag, 7).unwrap();
        assert_eq!(b.units[2].name, "Slime A");
        assert_eq!(b.units[3].name, "Slime B");
        assert_eq!(b.phase, Phase::Cmd { hero: 0, cur: 0 });
        assert_eq!(b.options(&proj)[1], "Abilità");
        // Lia: Attacca, il cursore passa al secondo slime.
        b.key(&proj, Ok);
        assert_eq!(b.phase, Phase::Target { hero: 0, act: Act::Attack(0), cur: 2 });
        b.key(&proj, Right);
        assert_eq!(b.target_unit(), Some(3));
        b.key(&proj, Ok);
        assert_eq!(b.chooser(), Some(1));
        // Bo torna indietro a Lia con Annulla, poi si rifà la scelta.
        b.key(&proj, Cancel);
        assert_eq!(b.phase, Phase::Cmd { hero: 0, cur: 0 });
        b.key(&proj, Ok);
        b.key(&proj, Ok);
        // Bo: Abilità > Fuoco sul primo slime.
        b.key(&proj, Down);
        b.key(&proj, Ok);
        assert_eq!(b.options(&proj)[0], "Fuoco (4 PM)");
        b.key(&proj, Ok);
        b.key(&proj, Ok);
        assert_eq!(b.phase, Phase::Wait);
        let mp = b.units[1].mp;
        run(&mut b, &proj);
        assert_eq!(b.units[1].mp, mp - 4);
        assert!(b.units[3].hp == 200 && b.units[2].hp < 160, "Lia e il Fuoco di Bo colpiscono lo Slime A");
        // Turno 2: Lia (più veloce degli slime) usa la pozione su Bo.
        assert_eq!(b.round, 2);
        b.units[1].hp = 5;
        b.key(&proj, Down);
        b.key(&proj, Down);
        b.key(&proj, Ok);
        assert_eq!(b.options(&proj), alloc::vec![String::from("Pozione x1")]);
        b.key(&proj, Ok);
        b.key(&proj, Down);
        assert_eq!(b.target_unit(), Some(1));
        b.key(&proj, Ok);
        b.key(&proj, Ok);
        b.key(&proj, Ok);
        run(&mut b, &proj);
        assert!(b.log.iter().any(|l| l == "Bo recupera 25 PV."), "{:?}", b.log);
        assert_eq!(count_item(&b.bag, "pozione"), 0);
    }

    #[test]
    fn turni_victory_gives_xp_and_level() {
        let proj = project("");
        let mut lia = Hero::new(&proj, "lia").unwrap();
        lia.xp = lia.next_xp() - 1;
        let mut b = Battle::new(&proj, "slimes", alloc::vec![lia], Vec::new(), 3).unwrap();
        for _ in 0..100 {
            if b.phase == Phase::Won {
                break;
            }
            b.key(&proj, Ok);
            b.key(&proj, Ok);
            run(&mut b, &proj);
        }
        assert_eq!(b.phase, Phase::Won);
        assert_eq!(b.gold, 6);
        assert_eq!(b.party[0].lv, 6);
        assert!(b.log.iter().any(|l| l == "Lia sale al livello 6!"), "{:?}", b.log);
        assert_eq!(b.over, None);
        b.key(&proj, Ok);
        assert_eq!(b.over, Some(Outcome::Won));
    }

    #[test]
    fn atb_waits_while_menu_open() {
        let mut proj = project("");
        proj.game.battle = BattleKind::Atb;
        let mut b = Battle::new(&proj, "slimes", party(&proj, &["lia", "bo"]), Vec::new(), 11).unwrap();
        assert_eq!(b.phase, Phase::Wait);
        run(&mut b, &proj);
        let hero = b.chooser().expect("un eroe con la barra piena sceglie");
        assert_eq!(b.units[hero].gauge, GAUGE);
        // Tempo fermo: le barre dei nemici non si muovono finché il menu è aperto.
        let g: Vec<u16> = b.units.iter().map(|u| u.gauge).collect();
        for _ in 0..200 {
            b.tick(&proj);
        }
        assert_eq!(g, b.units.iter().map(|u| u.gauge).collect::<Vec<_>>());
        // Difendi: la barra riparte da zero.
        for _ in 0..3 {
            b.key(&proj, Down);
        }
        b.key(&proj, Ok);
        assert_eq!((b.phase.clone(), b.units[hero].gauge), (Phase::Wait, 0));
        // Poi si combatte premendo Azione fino alla fine.
        for _ in 0..300 {
            if matches!(b.phase, Phase::Won | Phase::Lost) {
                break;
            }
            b.key(&proj, Ok);
            b.key(&proj, Ok);
            run(&mut b, &proj);
        }
        assert_eq!(b.phase, Phase::Won, "{:?}", b.log);
        assert!(b.party.iter().all(|h| h.xp == 8));
    }

    #[test]
    fn flee_and_no_flee() {
        let proj = project("");
        let mut b = Battle::new(&proj, "guardiano", party(&proj, &["lia"]), Vec::new(), 5).unwrap();
        b.key(&proj, Up);
        assert_eq!(b.options(&proj)[b.cursor(&proj)], "Fuggi");
        b.key(&proj, Ok);
        run(&mut b, &proj);
        assert!(b.log.iter().any(|l| l == "Impossibile fuggire!"));
        let mut b = Battle::new(&proj, "slimes", party(&proj, &["lia"]), Vec::new(), 5).unwrap();
        for _ in 0..50 {
            if b.phase == Phase::Fled {
                break;
            }
            b.key(&proj, Up);
            b.key(&proj, Ok);
            run(&mut b, &proj);
        }
        assert_eq!(b.phase, Phase::Fled);
        b.key(&proj, Ok);
        assert_eq!(b.over, Some(Outcome::Fled));
    }

    #[test]
    fn items_effects() {
        let proj = project("");
        let pozione = proj.item("pozione").unwrap();
        let piuma = proj.item("piuma").unwrap();
        let (mut hp, mut mp) = (0, 0);
        assert_eq!(apply_item(pozione, &mut hp, 50, &mut mp, 10), None, "la pozione non rialza");
        assert_eq!(apply_item(piuma, &mut hp, 50, &mut mp, 10), Some(25));
        assert_eq!(apply_item(pozione, &mut hp, 50, &mut mp, 10), Some(25));
        assert_eq!(hp, 50);
    }
}
