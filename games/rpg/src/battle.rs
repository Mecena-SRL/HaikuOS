//! Creature, tipi, mosse e battaglia a turni. `no_std`, nessuna allocazione.

use crate::Rng;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Normal,
    Fire,
    Water,
    Grass,
}

pub struct Species {
    pub name: &'static str,
    pub kind: Kind,
    pub hp: i32,
    pub atk: i32,
    pub def: i32,
    pub spd: i32,
    /// Indici in `MOVES`.
    pub moves: [usize; 2],
    /// Valore di cattura: più alto, più facile catturare.
    pub catch: i32,
}

pub struct Move {
    pub name: &'static str,
    pub kind: Kind,
    pub power: i32,
    /// Precisione in percento.
    pub acc: i32,
}

pub static SPECIES: [Species; 4] = [
    Species { name: "FLAMEL", kind: Kind::Fire, hp: 22, atk: 9, def: 6, spd: 8, moves: [0, 6], catch: 60 },
    Species { name: "AQUO", kind: Kind::Water, hp: 20, atk: 6, def: 7, spd: 6, moves: [1, 4], catch: 120 },
    Species { name: "LEAFO", kind: Kind::Grass, hp: 23, atk: 8, def: 7, spd: 7, moves: [2, 5], catch: 90 },
    Species { name: "RATTO", kind: Kind::Normal, hp: 14, atk: 6, def: 4, spd: 9, moves: [3, 7], catch: 180 },
];

pub static MOVES: [Move; 8] = [
    Move { name: "EMBER", kind: Kind::Fire, power: 10, acc: 95 },
    Move { name: "BOLLA", kind: Kind::Water, power: 10, acc: 95 },
    Move { name: "FRUSTA", kind: Kind::Grass, power: 10, acc: 95 },
    Move { name: "PLACCA", kind: Kind::Normal, power: 8, acc: 100 },
    Move { name: "GETTO", kind: Kind::Water, power: 12, acc: 75 },
    Move { name: "SPORA", kind: Kind::Grass, power: 12, acc: 75 },
    Move { name: "FIAMMATA", kind: Kind::Fire, power: 14, acc: 75 },
    Move { name: "MORSO", kind: Kind::Normal, power: 12, acc: 80 },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Creature {
    pub sp: usize,
    pub lv: u8,
    /// Esperienza totale: il livello L richiede L^3.
    pub xp: u16,
    pub hp: i32,
}

/// Statistica intera al livello `lv`: `base * (lv + 9) / 10`.
pub fn stat(base: i32, lv: u8) -> i32 {
    base * (lv as i32 + 9) / 10
}

impl Creature {
    /// Creatura al livello `lv`, con PS al massimo.
    pub fn at(sp: usize, lv: u8) -> Self {
        let mut c = Self { sp, lv, xp: 0, hp: 0 };
        c.hp = c.max_hp();
        c
    }
    /// Creatura di livello 5 (livello iniziale).
    pub fn new(sp: usize) -> Self {
        Self::at(sp, 5)
    }
    pub fn s(&self) -> &'static Species {
        &SPECIES[self.sp]
    }
    pub fn max_hp(&self) -> i32 {
        stat(self.s().hp, self.lv)
    }
    pub fn atk(&self) -> i32 {
        stat(self.s().atk, self.lv)
    }
    pub fn def(&self) -> i32 {
        stat(self.s().def, self.lv)
    }
    pub fn spd(&self) -> i32 {
        stat(self.s().spd, self.lv)
    }
}

/// Testo a lunghezza fissa per messaggi di battaglia (niente `String`).
#[derive(Clone, Copy)]
pub struct Msg {
    buf: [u8; 128],
    len: usize,
    /// Vero se qualche byte è stato scartato perché il buffer era pieno.
    pub overflow: bool,
}

impl Default for Msg {
    fn default() -> Self {
        Self::new()
    }
}

impl Msg {
    pub fn new() -> Self {
        Self { buf: [0; 128], len: 0, overflow: false }
    }
    pub fn clear(&mut self) {
        self.len = 0;
    }
    fn byte(&mut self, b: u8) {
        if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
        } else {
            self.overflow = true;
        }
    }
    pub fn push(&mut self, s: &str) {
        s.bytes().for_each(|b| self.byte(b));
    }
    pub fn num(&mut self, n: i32) {
        let mut d = [0u8; 10];
        let (mut i, mut v) = (0, n.max(0) as u32);
        loop {
            d[i] = b'0' + (v % 10) as u8;
            v /= 10;
            i += 1;
            if v == 0 {
                break;
            }
        }
        while i > 0 {
            i -= 1;
            self.byte(d[i]);
        }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Menu,
    Moves,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Win,
    Caught,
    Ran,
    Lose,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    /// Indice della mossa (0 o 1) della creatura attiva.
    Move(usize),
    Catch,
    Run,
}

#[derive(Clone, Copy)]
pub struct Battle {
    pub foe: Creature,
    pub trainer: bool,
    pub phase: Phase,
    pub cursor: usize,
    pub msg: Msg,
    pub outcome: Option<Outcome>,
}

fn eff(m: Kind, d: Kind) -> i32 {
    use Kind::*;
    match (m, d) {
        (Fire, Grass) | (Water, Fire) | (Grass, Water) => 200,
        (Fire, Water) | (Water, Grass) | (Grass, Fire) => 50,
        _ => 100,
    }
}

pub fn damage(a: &Creature, mv: usize, d: &Creature) -> i32 {
    let m = &MOVES[mv];
    let base = a.atk() * m.power / (d.def() + 4);
    (base * eff(m.kind, d.s().kind) / 100).max(1)
}

impl Battle {
    pub fn new(foe: Creature, trainer: bool) -> Self {
        let mut msg = Msg::new();
        msg.push(if trainer { "IL ALLENATORE MANDA " } else { "UN SELVATICO " });
        msg.push(foe.s().name);
        msg.push("!");
        Self { foe, trainer, phase: Phase::Menu, cursor: 0, msg, outcome: None }
    }

    pub fn say(&mut self, s: &str) {
        self.msg.clear();
        self.msg.push(s);
    }

    fn finish(&mut self, o: Outcome, text: &str) {
        self.outcome = Some(o);
        self.phase = Phase::Done;
        self.msg.push(text);
    }

    /// Un turno: l'azione del giocatore (su `me`) e la risposta del nemico.
    pub fn turn(&mut self, me: &mut Creature, a: Act, rng: &mut Rng) {
        self.msg.clear();
        match a {
            Act::Run if self.trainer => return self.say("NON PUOI FUGGIRE\nDA UN ALLENATORE!"),
            Act::Run => return self.finish(Outcome::Ran, "SEI FUGGITO!"),
            Act::Catch if self.trainer => return self.say("NON PUOI RUBARE\nLE CREATURE ALTRUI!"),
            Act::Catch => {
                let max = self.foe.max_hp();
                let rate = 30 + (max - self.foe.hp) * 60 / max;
                if rng.below(100) < rate as u32 {
                    return self.finish(Outcome::Caught, "CATTURATO!");
                }
                self.msg.push("CATTURA NON RIUSCITA!\n");
            }
            Act::Move(_) => {}
        }
        let mine = match a {
            Act::Move(i) => Some(me.s().moves[i]),
            _ => None,
        };
        self.exchange(me, mine, rng);
    }

    fn exchange(&mut self, me: &mut Creature, mine: Option<usize>, rng: &mut Rng) {
        let foe_move = self.foe.s().moves[rng.below(2) as usize];
        let (mut p, mut f) = (*me, self.foe);
        let p_first = p.spd() >= f.spd();
        for step in 0..2 {
            let by_me = (step == 0) == p_first;
            let Some(mv) = (if by_me { mine } else { Some(foe_move) }) else { continue };
            let (att, def) = if by_me { (&p, &mut f) } else { (&f, &mut p) };
            if att.hp <= 0 || def.hp <= 0 {
                continue;
            }
            self.msg.push(att.s().name);
            self.msg.push(" USA ");
            self.msg.push(MOVES[mv].name);
            self.msg.push("!\n");
            if rng.below(10) == 0 {
                self.msg.push("MA SBAGLIA!\n");
                continue;
            }
            let dmg = damage(att, mv, def);
            def.hp -= dmg;
            self.msg.push(def.s().name);
            self.msg.push(" -");
            self.msg.num(dmg);
            self.msg.push(" PS\n");
            if def.hp <= 0 {
                self.msg.push(def.s().name);
                self.msg.push(" KO!\n");
            }
        }
        *me = p;
        self.foe = f;
        if self.foe.hp <= 0 {
            self.finish(Outcome::Win, "VITTORIA!");
        } else {
            self.phase = Phase::Menu;
            self.cursor = 0;
        }
    }
}
