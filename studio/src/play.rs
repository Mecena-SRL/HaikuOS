//! Gioco in corso: movimento a celle animato, collisioni, porte, eventi, dialoghi, scelte,
//! menu (oggetti, equipaggiamento, stato, salvataggio), negozio, battaglie, fine partita.
//! Deterministico: un solo generatore xorshift32 nello stato, nessuna fonte di tempo.
//! L'host chiama `key` per ogni tasto (ripetendo le frecce tenute premute) e `tick` a 60 Hz.

use crate::battle::{apply_item, Battle, Outcome};
use crate::model::*;
use crate::script::Vm;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write;

/// Tick per un passo di una cella.
pub const STEP: u8 = 8;
/// Variazione di `fade` per tick (~20 tick da chiaro a nero).
pub const FADE_STEP: u8 = 13;
/// Voci del menu principale.
pub const MENU: [&str; 5] = ["Oggetti", "Equip", "Stato", "Salva", "Esci"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Cancel,
    Menu,
}

/// Generatore xorshift32.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rng(pub u32);

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng(if seed == 0 { 0x9E37_79B9 } else { seed })
    }
    pub fn roll(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Numero in `0..n` (0 se `n` è 0).
    pub fn below(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            self.roll() % n
        }
    }
}

// ---------------------------------------------------------------- borsa

pub fn count_item(bag: &[(String, u16)], id: &str) -> u16 {
    bag.iter().find(|(i, _)| i == id).map(|e| e.1).unwrap_or(0)
}

pub fn add_item(bag: &mut Vec<(String, u16)>, id: &str, n: u16) {
    match bag.iter_mut().find(|(i, _)| i == id) {
        Some(e) => e.1 = e.1.saturating_add(n),
        None if n > 0 => bag.push((id.into(), n)),
        None => {}
    }
}

/// Toglie `n` pezzi; `false` (e nessun cambiamento) se non bastano.
pub fn take_item(bag: &mut Vec<(String, u16)>, id: &str, n: u16) -> bool {
    let Some(p) = bag.iter().position(|(i, _)| i == id) else { return n == 0 };
    if bag[p].1 < n {
        return false;
    }
    bag[p].1 -= n;
    if bag[p].1 == 0 {
        bag.remove(p);
    }
    true
}

// ---------------------------------------------------------------- eroi

/// Membro del gruppo. `atk` e `def` comprendono arma e armatura.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Hero {
    pub id: String,
    pub name: String,
    pub look: String,
    pub class: String,
    pub lv: u8,
    pub xp: u32,
    pub hp: i32,
    pub mp: i32,
    pub max_hp: i32,
    pub max_mp: i32,
    pub atk: i32,
    pub def: i32,
    pub mag: i32,
    pub spd: i32,
    pub weapon: String,
    pub armor: String,
    pub skills: Vec<String>,
}

impl Hero {
    /// Eroe dall'attore `id`, al suo livello, con PV e PM pieni.
    pub fn new(proj: &Project, id: &str) -> Option<Hero> {
        let a = proj.actor(id)?;
        let mut h = Hero { id: a.id.clone(), name: a.name.clone(), look: a.look.clone(), class: a.class.clone(), lv: a.level.max(1), ..Default::default() };
        h.refresh(proj);
        h.hp = h.max_hp;
        h.mp = h.max_mp;
        Some(h)
    }

    /// Ricalcola le statistiche da classe, livello ed equipaggiamento (i PV crescono più in fretta).
    pub fn refresh(&mut self, proj: &Project) {
        let c = proj.class(&self.class).cloned().unwrap_or(Class { hp: 20, mp: 0, atk: 5, def: 3, mag: 2, spd: 3, ..Default::default() });
        let lv = self.lv as i32;
        let s = |v: i32| v * (lv + 9) / 10;
        let power = |id: &str| proj.item(id).map(|i| i.power).unwrap_or(0);
        self.max_hp = (c.hp * (lv + 4) / 5).max(1);
        self.max_mp = c.mp * (lv + 5) / 6;
        self.atk = s(c.atk) + power(&self.weapon);
        self.def = s(c.def) + power(&self.armor);
        self.mag = s(c.mag);
        self.spd = s(c.spd);
        self.skills = c.skills;
        self.hp = self.hp.min(self.max_hp);
        self.mp = self.mp.min(self.max_mp);
    }

    /// PE totali per il prossimo livello.
    pub fn next_xp(&self) -> u32 {
        10 * self.lv as u32 * self.lv as u32
    }

    /// Aggiunge PE; `true` se è salito di livello (PV e PM crescono quanto il massimo).
    pub fn gain(&mut self, proj: &Project, xp: u32) -> bool {
        self.xp = self.xp.saturating_add(xp);
        let mut up = false;
        while self.xp >= self.next_xp() && self.lv < 99 {
            let (h, m) = (self.max_hp, self.max_mp);
            self.lv += 1;
            self.refresh(proj);
            self.hp += self.max_hp - h;
            self.mp += self.max_mp - m;
            up = true;
        }
        up
    }
}

// ---------------------------------------------------------------- stato

/// Posizione viva di un oggetto di mappa (o del giocatore): cella logica, verso, animazione.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Ent {
    pub x: u16,
    pub y: u16,
    pub dir: Dir,
    /// Tick rimasti del passo in corso (0 = fermo); la cella logica è già quella d'arrivo.
    pub step: u8,
    /// Passi ancora da fare per un `move`.
    pub left: u16,
    /// 0 = secondo gli interruttori, 1 = nascosto (`hide`), 2 = mostrato (`show`).
    pub vis: u8,
    /// Forziere aperto.
    pub opened: bool,
}

impl Ent {
    /// Posizione in pixel con celle di lato `ts`, interpolata durante il passo.
    pub fn px(&self, ts: i32) -> (i32, i32) {
        let (dx, dy) = self.dir.delta();
        let back = self.step as i32 * ts / STEP as i32;
        (self.x as i32 * ts - dx * back, self.y as i32 * ts - dy * back)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Main,
    /// Elenco della borsa.
    Items,
    /// Su chi usare `Menu::item`.
    Target,
    /// `cur` 0 = arma, 1 = armatura; Sinistra/Destra cambiano eroe.
    Equip,
    Status,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Menu {
    pub page: Page,
    pub cur: usize,
    pub hero: usize,
    pub item: String,
    /// Avviso breve ("Partita salvata.").
    pub note: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Shop {
    pub items: Vec<String>,
    /// Scheda vendita (Sinistra/Destra cambiano scheda).
    pub sell: bool,
    pub cur: usize,
    pub note: String,
}

/// Riga del negozio: id, nome, prezzo, quanti se ne hanno.
pub type ShopRow = (String, String, u32, u16);

#[derive(Clone, Debug)]
pub enum Mode {
    Walk,
    Message {
        who: String,
        text: String,
    },
    Choice {
        q: String,
        opts: Vec<String>,
        sel: usize,
    },
    Menu(Menu),
    Shop(Shop),
    Battle(Box<Battle>),
    /// Scenario di strategia/città in corso (`sim ID`).
    Sim(Box<crate::sim::Sim>),
    /// Corsa di kart (`race.rs`).
    Race(Box<crate::race::Race>),
    /// Pausa di script: tick rimasti.
    Wait(u16),
    /// Dissolvenza in corso: `true` = verso il chiaro.
    Fade(bool),
    /// Preset `mostri`: battaglia, menu delle creature, deposito (vedi `monster.rs`).
    Mon(Box<crate::monster::Screen>),
    Won,
    Lost,
}

pub struct Play {
    /// Copia del progetto (non cambia: lo stato vivo è nei campi sotto).
    pub proj: Project,
    /// Mappa corrente (indice in `proj.maps`).
    pub map: usize,
    pub me: Ent,
    /// Stato vivo degli oggetti, `[mappa][oggetto]`.
    pub ents: Vec<Vec<Ent>>,
    pub party: Vec<Hero>,
    pub bag: Vec<(String, u16)>,
    pub gold: u32,
    /// Interruttori accesi.
    pub sw: Vec<String>,
    pub vars: Vec<(String, i32)>,
    pub mode: Mode,
    pub vm: Vm,
    /// Camera fissata su una cella da `cam` (None = segue il giocatore).
    pub cam: Option<(u16, u16)>,
    /// Vista imposta da `view` (None = quella della mappa).
    pub view_over: Option<View>,
    /// Tick di scossa rimasti.
    pub shake: u16,
    /// 0 = chiaro, 255 = nero.
    pub fade: u8,
    /// Incontri casuali attivi.
    pub encounters: bool,
    pub won: bool,
    pub lost: bool,
    /// Richiesta di uscita dal menu ("Esci").
    pub quit: bool,
    pub frame: u32,
    pub rng: Rng,
    /// Ultimo salvataggio fatto dal menu (l'host può scriverlo su disco).
    pub last_save: Option<String>,
    /// Musica che deve suonare ora (vuota = silenzio): il motore audio la segue.
    pub music: String,
    /// Effetti sonori da suonare, svuotati dal motore audio a ogni fotogramma.
    pub sfx: Vec<String>,
    /// Buffer dello stile retro (vedi `style.rs`), allocato al primo disegno e riusato.
    pub screen: core::cell::RefCell<crate::style::Screen>,
    /// Preset `mostri`: squadra, deposito, bestiario.
    pub mons: crate::monster::Owner,
}

fn back(d: Dir) -> Dir {
    match d {
        Dir::Up => Dir::Down,
        Dir::Down => Dir::Up,
        Dir::Left => Dir::Right,
        Dir::Right => Dir::Left,
    }
}

fn dir_name(d: Dir) -> &'static str {
    match d {
        Dir::Down => "giu",
        Dir::Up => "su",
        Dir::Left => "sinistra",
        Dir::Right => "destra",
    }
}

fn dir_parse(s: &str) -> Dir {
    match s {
        "su" => Dir::Up,
        "sinistra" => Dir::Left,
        "destra" => Dir::Right,
        _ => Dir::Down,
    }
}

impl Play {
    /// Stato iniziale senza eventi: mappa 0, gruppo e oro di partenza.
    fn base(proj: &Project) -> Play {
        let mut proj = proj.clone();
        if proj.maps.is_empty() {
            proj.maps.push(Map::new("vuota", 1, 1, b'.'));
        }
        let ents = proj.maps.iter().map(|m| m.things.iter().map(|t| Ent { x: t.x, y: t.y, ..Default::default() }).collect()).collect();
        let party = proj.game.party.iter().filter_map(|id| Hero::new(&proj, id)).take(4).collect();
        Play {
            gold: proj.game.gold,
            proj,
            map: 0,
            me: Ent::default(),
            ents,
            party,
            bag: Vec::new(),
            sw: Vec::new(),
            vars: Vec::new(),
            mode: Mode::Walk,
            vm: Vm::default(),
            cam: None,
            view_over: None,
            shake: 0,
            fade: 0,
            encounters: true,
            won: false,
            lost: false,
            quit: false,
            frame: 0,
            rng: Rng::new(0x2545_F491),
            last_save: None,
            music: String::new(),
            sfx: Vec::new(),
            screen: Default::default(),
            mons: Default::default(),
        }
    }

    /// Nuova partita: `game.start`, gruppo e oro iniziali, cutscene `game.intro`.
    pub fn new(proj: &Project) -> Play {
        let mut p = Play::base(proj);
        let start = p.proj.game.start.clone();
        p.warp(&start);
        if let Some(c) = p.proj.cutscene(&p.proj.game.intro) {
            let cmds = c.cmds.clone();
            p.call(cmds, None);
        }
        p.run();
        p
    }

    /// Partita da un punto qualsiasi, senza intro (F5 dell'editor: "gioca da qui").
    pub fn at(proj: &Project, loc: Loc) -> Play {
        let mut p = Play::base(proj);
        p.warp(&loc);
        p.run();
        p
    }

    pub fn cur_map(&self) -> &Map {
        &self.proj.maps[self.map]
    }

    /// Vista corrente: quella imposta da `view` o quella della mappa.
    pub fn view(&self) -> View {
        self.view_over.unwrap_or(self.cur_map().view)
    }

    pub fn player_px(&self, ts: i32) -> (i32, i32) {
        self.me.px(ts)
    }

    /// Posizione in pixel dell'oggetto `i` della mappa corrente.
    pub fn thing_px(&self, i: usize, ts: i32) -> (i32, i32) {
        self.ents[self.map][i].px(ts)
    }

    pub fn switch(&self, s: &str) -> bool {
        self.sw.iter().any(|x| x == s)
    }

    pub fn set_switch(&mut self, s: &str, on: bool) {
        self.sw.retain(|x| x != s);
        if on {
            self.sw.push(s.into());
        }
    }

    pub fn var(&self, v: &str) -> i32 {
        self.vars.iter().find(|(n, _)| n == v).map(|e| e.1).unwrap_or(0)
    }

    pub fn set_var(&mut self, v: &str, n: i32) {
        match self.vars.iter_mut().find(|(x, _)| x == v) {
            Some(e) => e.1 = n,
            None => self.vars.push((v.into(), n)),
        }
    }

    /// L'oggetto `t` della mappa `m` è visibile (`hide`/`show`, poi `if`/`unless`).
    pub fn visible(&self, m: usize, t: usize) -> bool {
        let (Some(e), Some(th)) = (self.ents.get(m).and_then(|v| v.get(t)), self.proj.maps.get(m).and_then(|x| x.things.get(t))) else {
            return false;
        };
        match e.vis {
            1 => false,
            2 => true,
            _ => (th.if_sw.is_empty() || self.switch(&th.if_sw)) && (th.unless_sw.is_empty() || !self.switch(&th.unless_sw)),
        }
    }

    pub fn opened(&self, m: usize, t: usize) -> bool {
        self.ents.get(m).and_then(|v| v.get(t)).map(|e| e.opened).unwrap_or(false)
    }

    /// Oggetto visibile nella cella (mappa corrente).
    pub fn thing_at(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.ents[self.map].len()).find(|&i| {
            let e = &self.ents[self.map][i];
            e.x as i32 == x && e.y as i32 == y && self.visible(self.map, i)
        })
    }

    /// Cella libera: dentro la mappa, non solida, senza personaggi, cartelli, forzieri o giocatore.
    pub fn free(&self, x: i32, y: i32) -> bool {
        let m = self.cur_map();
        match m.tile(x, y) {
            Some(ch) if !self.proj.solid(ch) => {}
            _ => return false,
        }
        if (self.me.x as i32, self.me.y as i32) == (x, y) {
            return false;
        }
        let blocks = |i: usize| matches!(m.things[i].kind, ThingKind::Npc { .. } | ThingKind::Sign { .. } | ThingKind::Chest { .. });
        (0..m.things.len()).all(|i| {
            let e = &self.ents[self.map][i];
            !(e.x as i32 == x && e.y as i32 == y && blocks(i) && self.visible(self.map, i))
        })
    }

    /// Qualcuno sta camminando (il giocatore o un oggetto della mappa corrente).
    pub fn moving(&self) -> bool {
        let busy = |e: &Ent| e.step > 0 || e.left > 0;
        busy(&self.me) || self.ents[self.map].iter().any(busy)
    }

    /// Porta il giocatore in `l`; l'evento d'ingresso della mappa parte dopo lo script in corso.
    pub fn warp(&mut self, l: &Loc) {
        let Some(m) = find(&self.proj.maps, &l.map) else { return };
        self.map = m;
        let map = &self.proj.maps[m];
        self.me.x = l.x.min(map.w.saturating_sub(1));
        self.me.y = l.y.min(map.h.saturating_sub(1));
        self.me.step = 0;
        self.me.left = 0;
        self.music = map.music.clone();
        if let Some(s) = self.proj.event(&map.on_enter) {
            let f = crate::script::Frame { cmds: s.cmds.clone(), pc: 0, who: None };
            self.vm.stack.insert(0, f);
        }
    }

    /// Avvia una battaglia contro `troop` (niente se il gruppo non esiste).
    pub fn start_battle(&mut self, troop: &str) {
        let seed = self.rng.roll();
        if let Some(b) = Battle::new(&self.proj, troop, self.party.clone(), self.bag.clone(), seed) {
            self.mode = Mode::Battle(Box::new(b));
            // Musica da battaglia, salvo che un evento ne abbia scelta un'altra (es. un boss).
            if self.music == self.cur_map().music {
                let m = &self.proj.game.battle_music;
                self.music = if m.is_empty() { crate::presets::BATTLE_MUSIC.into() } else { m.clone() };
            }
        }
    }

    /// Accoda un effetto per il motore audio (`synth::Audio`); ne tiene al massimo 8.
    pub fn beep(&mut self, id: &str) {
        if self.sfx.len() >= 8 {
            self.sfx.remove(0);
        }
        self.sfx.push(id.into());
    }

    /// Porta fuori gli effetti e la musica chiesti dalla battaglia.
    fn battle_audio(&mut self) {
        let Mode::Battle(b) = &mut self.mode else { return };
        let (fx, m) = (core::mem::take(&mut b.sfx), b.music.take());
        for f in fx {
            self.beep(f);
        }
        if let Some(m) = m {
            self.music = m.into();
        }
    }

    /// Avvia lo scenario `id` (niente se manca): lo script riprende quando finisce.
    pub fn start_sim(&mut self, id: &str) {
        if let Some(s) = crate::sim::Sim::new(&self.proj, id) {
            if !s.music.is_empty() {
                self.music = s.music.clone();
            }
            self.mode = Mode::Sim(Box::new(s));
        }
    }

    /// Fine dello scenario (dopo Ok sul riquadro finale): vittoria = lo script continua,
    /// sconfitta = game over come in battaglia. Imposta l'interruttore `sim_ID`.
    pub fn sim_over(&mut self) {
        let Mode::Sim(s) = &self.mode else { return };
        let (won, id) = (s.over == Some(true), s.id.clone());
        if won {
            self.set_switch(&format!("sim_{id}"), true);
            self.mode = Mode::Walk;
            self.music = self.cur_map().music.clone();
            self.run();
        } else {
            self.vm.stack.clear();
            self.lost = true;
            self.mode = Mode::Lost;
        }
    }

    /// Mouse in gioco (coordinate dello schermo `w`×`h`): lo usa la strategia.
    pub fn mouse(&mut self, x: i32, y: i32, w: i32, h: i32, down: bool, right: bool) {
        if let Mode::Sim(s) = &mut self.mode {
            if s.over.is_some() {
                if down {
                    self.sim_over();
                }
                return;
            }
            crate::simview::mouse(s, x, y, w, h, down, right);
        }
    }

    fn battle_over(&mut self) {
        self.battle_audio();
        let Mode::Battle(b) = &mut self.mode else { return };
        let Some(o) = b.over else { return };
        self.party = core::mem::take(&mut b.party);
        self.bag = core::mem::take(&mut b.bag);
        self.gold = self.gold.saturating_add(b.gold);
        if o == Outcome::Lost {
            self.vm.stack.clear();
            self.lost = true;
            self.mode = Mode::Lost;
            self.music.clear();
        } else {
            self.mode = Mode::Walk;
            self.music = self.cur_map().music.clone();
            self.run();
        }
    }

    // ------------------------------------------------------------ tempo

    pub fn tick(&mut self) {
        if self.ents.is_empty() || self.proj.maps.is_empty() {
            self.quit = true;
            return;
        }
        self.frame = self.frame.wrapping_add(1);
        self.shake = self.shake.saturating_sub(1);
        match &mut self.mode {
            Mode::Wait(n) => {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    self.mode = Mode::Walk;
                }
            }
            Mode::Fade(fade_in) => {
                self.fade = if *fade_in { self.fade.saturating_sub(FADE_STEP) } else { self.fade.saturating_add(FADE_STEP) };
                if self.fade == if *fade_in { 0 } else { 255 } {
                    self.mode = Mode::Walk;
                }
            }
            Mode::Battle(b) => {
                b.tick(&self.proj);
                self.battle_over();
            }
            Mode::Mon(_) => crate::monster::tick(self),
            Mode::Sim(s) => s.tick(),
            Mode::Race(_) => return self.race_tick(),
            _ => {}
        }
        self.advance();
        self.run();
    }

    /// Fa avanzare i passi in corso e quelli di `move`.
    fn advance(&mut self) {
        if self.me.step > 0 {
            self.me.step -= 1;
            if self.me.step == 0 && self.me.left == 0 && !self.vm.busy() {
                self.arrive();
            }
        }
        if self.me.step == 0 && self.me.left > 0 {
            self.me.left -= 1;
            let (dx, dy) = self.me.dir.delta();
            let (x, y) = (self.me.x as i32 + dx, self.me.y as i32 + dy);
            if self.free(x, y) {
                (self.me.x, self.me.y, self.me.step) = (x as u16, y as u16, STEP);
            } else {
                self.me.left = 0;
            }
        }
        for i in 0..self.ents[self.map].len() {
            let e = &mut self.ents[self.map][i];
            if e.step > 0 {
                e.step -= 1;
            }
            if e.step > 0 || e.left == 0 {
                continue;
            }
            e.left -= 1;
            let (dx, dy) = e.dir.delta();
            let (x, y) = (e.x as i32 + dx, e.y as i32 + dy);
            let ok = self.free(x, y);
            let e = &mut self.ents[self.map][i];
            if ok {
                (e.x, e.y, e.step) = (x as u16, y as u16, STEP);
            } else {
                e.left = 0;
            }
        }
    }

    /// Fine di un passo del giocatore: porte, zone, incontri casuali.
    fn arrive(&mut self) {
        if let Some(i) = self.thing_at(self.me.x as i32, self.me.y as i32) {
            match self.cur_map().things[i].kind.clone() {
                ThingKind::Door { to } => {
                    self.beep("porta");
                    self.call(alloc::vec![Cmd::Fade(false), Cmd::Warp(to), Cmd::Fade(true)], None);
                    return;
                }
                ThingKind::Trigger { event } => {
                    self.start_event(&event, Some(i));
                    return;
                }
                _ => {}
            }
        }
        if crate::monster::grass(self) {
            return;
        }
        let m = self.cur_map();
        if self.encounters && m.rate > 0 && !m.troop.is_empty() {
            let (rate, troop) = (m.rate as u32, m.troop.clone());
            if self.rng.below(256) < rate {
                self.start_battle(&troop);
            }
        }
    }

    // ------------------------------------------------------------ tasti

    pub fn key(&mut self, k: Key) {
        match &mut self.mode {
            Mode::Walk => self.walk_key(k),
            Mode::Message { .. } => {
                if matches!(k, Key::Ok | Key::Cancel) {
                    self.beep("ok");
                    self.mode = Mode::Walk;
                    self.run();
                }
            }
            Mode::Choice { opts, sel, .. } => {
                let n = opts.len().max(1);
                self.sfx.push(if k == Key::Ok { "ok" } else { "cursore" }.into());
                match k {
                    Key::Up | Key::Left => *sel = (*sel + n - 1) % n,
                    Key::Down | Key::Right => *sel = (*sel + 1) % n,
                    Key::Ok => {
                        self.vm.choice = *sel as u8;
                        self.mode = Mode::Walk;
                        self.run();
                    }
                    _ => {}
                }
            }
            Mode::Menu(_) => self.menu_key(k),
            Mode::Shop(_) => self.shop_key(k),
            Mode::Mon(_) => crate::monster::key(self, k),
            Mode::Battle(b) => {
                b.key(&self.proj, k);
                self.battle_over();
            }
            Mode::Sim(s) => {
                if s.over.is_some() && k == Key::Ok {
                    self.sim_over();
                } else {
                    s.key(k);
                }
            }
            Mode::Race(r) => r.press(k),
            Mode::Lost => {
                if k == Key::Ok {
                    self.restart();
                }
            }
            Mode::Wait(_) | Mode::Fade(_) | Mode::Won => {}
        }
    }

    /// Tasto rilasciato (serve alle corse; gli host che non lo sanno non lo chiamano).
    pub fn key_up(&mut self, k: Key) {
        if let Mode::Race(r) = &mut self.mode {
            r.release(k);
        }
    }

    fn walk_key(&mut self, k: Key) {
        if self.vm.busy() || self.me.step > 0 {
            return;
        }
        let d = match k {
            Key::Up => Dir::Up,
            Key::Down => Dir::Down,
            Key::Left => Dir::Left,
            Key::Right => Dir::Right,
            Key::Ok => return self.interact(),
            Key::Menu if crate::monster::on(self) => return crate::monster::open_menu(self),
            Key::Menu => {
                self.beep("ok");
                self.mode = Mode::Menu(Menu::default());
                return;
            }
            Key::Cancel => return,
        };
        self.me.dir = d;
        let (dx, dy) = d.delta();
        let (x, y) = (self.me.x as i32 + dx, self.me.y as i32 + dy);
        if self.free(x, y) {
            (self.me.x, self.me.y, self.me.step) = (x as u16, y as u16, STEP);
        }
    }

    /// Azione sulla cella davanti: personaggio, cartello, forziere.
    fn interact(&mut self) {
        let (dx, dy) = self.me.dir.delta();
        let Some(i) = self.thing_at(self.me.x as i32 + dx, self.me.y as i32 + dy) else { return };
        match self.cur_map().things[i].kind.clone() {
            ThingKind::Npc { event, .. } => {
                self.ents[self.map][i].dir = back(self.me.dir);
                self.start_event(&event, Some(i));
            }
            ThingKind::Sign { event } => self.start_event(&event, Some(i)),
            ThingKind::Chest { item, n } if !self.ents[self.map][i].opened => {
                self.ents[self.map][i].opened = true;
                self.beep("forziere");
                add_item(&mut self.bag, &item, n);
                let name = self.proj.item(&item).map(|it| it.name.clone()).unwrap_or(item);
                let text = if n > 1 { format!("Hai trovato {n} {name}!") } else { format!("Hai trovato {name}!") };
                self.mode = Mode::Message { who: String::new(), text };
            }
            _ => {}
        }
        self.run();
    }

    fn restart(&mut self) {
        let enc = self.encounters;
        let save = self.last_save.take();
        let mut n = save.as_deref().and_then(|s| Play::load(&self.proj, s)).unwrap_or_else(|| Play::new(&self.proj));
        n.encounters = enc;
        n.last_save = save;
        *self = n;
    }

    // ------------------------------------------------------------ menu

    /// Righe della pagina di menu aperta.
    pub fn menu_rows(&self) -> Vec<String> {
        let Mode::Menu(m) = &self.mode else { return Vec::new() };
        let name = |id: &str| self.proj.item(id).map(|i| i.name.clone()).unwrap_or_else(|| if id.is_empty() { "-".into() } else { id.into() });
        match m.page {
            Page::Main => MENU.iter().map(|s| s.to_string()).collect(),
            Page::Items => self.bag.iter().map(|(i, n)| format!("{} x{n}", name(i))).collect(),
            Page::Target => self.party.iter().map(|h| format!("{} PV {}/{} PM {}/{}", h.name, h.hp, h.max_hp, h.mp, h.max_mp)).collect(),
            Page::Equip => match self.party.get(m.hero) {
                Some(h) => alloc::vec![format!("Arma: {}", name(&h.weapon)), format!("Armatura: {}", name(&h.armor))],
                None => Vec::new(),
            },
            Page::Status => match self.party.get(m.hero) {
                Some(h) => alloc::vec![
                    format!("{} Lv {}", h.name, h.lv),
                    format!("PV {}/{}  PM {}/{}", h.hp, h.max_hp, h.mp, h.max_mp),
                    format!("Att {}  Dif {}  Mag {}  Vel {}", h.atk, h.def, h.mag, h.spd),
                    format!("PE {} (prossimo {})", h.xp, h.next_xp()),
                    format!("Arma: {}  Armatura: {}", name(&h.weapon), name(&h.armor)),
                ],
                None => Vec::new(),
            },
        }
    }

    fn menu_key(&mut self, k: Key) {
        let n = self.menu_rows().len();
        let heroes = self.party.len().max(1);
        let Mode::Menu(mut m) = core::mem::replace(&mut self.mode, Mode::Walk) else { return };
        self.beep(match k {
            Key::Ok => "ok",
            Key::Cancel | Key::Menu => "annulla",
            _ => "cursore",
        });
        let nav = |c: usize, n: usize, k: Key| match k {
            Key::Up | Key::Left if n > 0 => (c + n - 1) % n,
            Key::Down | Key::Right if n > 0 => (c + 1) % n,
            _ => c,
        };
        if k == Key::Menu {
            return;
        }
        m.note.clear();
        match (m.page, k) {
            (Page::Main, Key::Ok) => match m.cur {
                0 => (m.page, m.cur) = (Page::Items, 0),
                1 => (m.page, m.cur, m.hero) = (Page::Equip, 0, 0),
                2 => (m.page, m.hero) = (Page::Status, 0),
                3 => {
                    self.last_save = Some(self.save());
                    m.note = "Partita salvata.".into();
                }
                _ => {
                    self.quit = true;
                    return;
                }
            },
            (Page::Main, Key::Cancel) => return,
            (Page::Items, Key::Ok) => {
                let kind = self.bag.get(m.cur).and_then(|(i, _)| self.proj.item(i)).map(|it| it.kind);
                if matches!(kind, Some(ItemKind::Heal | ItemKind::Mana | ItemKind::Revive)) {
                    m.item = self.bag[m.cur].0.clone();
                    (m.page, m.hero) = (Page::Target, 0);
                } else if kind.is_some() {
                    m.note = "Non si può usare qui.".into();
                }
            }
            (Page::Items, Key::Cancel) => (m.page, m.cur) = (Page::Main, 0),
            (Page::Target, Key::Ok) => {
                if let (Some(it), Some(h)) = (self.proj.item(&m.item), self.party.get_mut(m.hero)) {
                    match apply_item(it, &mut h.hp, h.max_hp, &mut h.mp, h.max_mp) {
                        Some(v) => {
                            take_item(&mut self.bag, &m.item, 1);
                            m.note = format!("{} recupera {v}.", h.name);
                            if count_item(&self.bag, &m.item) == 0 {
                                m.page = Page::Items;
                                m.cur = m.cur.min(self.bag.len().saturating_sub(1));
                            }
                        }
                        None => m.note = "Non ha effetto.".into(),
                    }
                }
            }
            (Page::Target, Key::Cancel) => m.page = Page::Items,
            (Page::Target, _) => m.hero = nav(m.hero, heroes, k),
            (Page::Equip, Key::Ok) => self.equip(m.hero, m.cur),
            (Page::Equip, Key::Left | Key::Right) => m.hero = nav(m.hero, heroes, k),
            (Page::Equip, Key::Cancel) => (m.page, m.cur) = (Page::Main, 1),
            (Page::Status, Key::Ok | Key::Cancel) => (m.page, m.cur) = (Page::Main, 2),
            (Page::Status, _) => m.hero = nav(m.hero, heroes, k),
            (_, _) => m.cur = nav(m.cur, n, k),
        }
        self.mode = Mode::Menu(m);
    }

    /// Equipaggia il primo oggetto adatto della borsa (arma se `slot` è 0, armatura se 1);
    /// quello tolto torna nella borsa, così premendo ancora si passa al successivo.
    pub fn equip(&mut self, hero: usize, slot: usize) {
        let kind = if slot == 0 { ItemKind::Weapon } else { ItemKind::Armor };
        let Some(id) = self.bag.iter().map(|(i, _)| i).find(|i| self.proj.item(i).map(|it| it.kind) == Some(kind)).cloned() else {
            return;
        };
        let Some(h) = self.party.get_mut(hero) else { return };
        take_item(&mut self.bag, &id, 1);
        let old = core::mem::replace(if slot == 0 { &mut h.weapon } else { &mut h.armor }, id);
        h.refresh(&self.proj);
        if !old.is_empty() {
            add_item(&mut self.bag, &old, 1);
        }
    }

    // ------------------------------------------------------------ negozio

    fn rows_of(&self, s: &Shop) -> Vec<ShopRow> {
        let row = |it: &Item, price: u32| (it.id.clone(), it.name.clone(), price, count_item(&self.bag, &it.id));
        if s.sell {
            self.bag.iter().filter_map(|(i, _)| self.proj.item(i)).filter(|it| it.kind != ItemKind::Key).map(|it| row(it, it.price / 2)).collect()
        } else {
            s.items.iter().filter_map(|i| self.proj.item(i)).map(|it| row(it, it.price)).collect()
        }
    }

    /// Righe della scheda aperta del negozio.
    pub fn shop_rows(&self) -> Vec<ShopRow> {
        match &self.mode {
            Mode::Shop(s) => self.rows_of(s),
            _ => Vec::new(),
        }
    }

    fn shop_key(&mut self, k: Key) {
        let Mode::Shop(mut s) = core::mem::replace(&mut self.mode, Mode::Walk) else { return };
        self.beep(match k {
            Key::Ok => "ok",
            Key::Cancel | Key::Menu => "annulla",
            _ => "cursore",
        });
        let rows = self.rows_of(&s);
        let n = rows.len().max(1);
        match k {
            Key::Cancel | Key::Menu => {
                self.run();
                return;
            }
            Key::Left | Key::Right => (s.sell, s.cur) = (!s.sell, 0),
            Key::Up => s.cur = (s.cur + n - 1) % n,
            Key::Down => s.cur = (s.cur + 1) % n,
            Key::Ok => {
                if let Some((id, name, price, _)) = rows.get(s.cur) {
                    if s.sell {
                        take_item(&mut self.bag, id, 1);
                        self.gold = self.gold.saturating_add(*price);
                        s.note = format!("Venduto: {name}.");
                        s.cur = s.cur.min(self.rows_of(&s).len().saturating_sub(1));
                    } else if self.gold >= *price {
                        self.gold -= price;
                        add_item(&mut self.bag, id, 1);
                        s.note = format!("Comprato: {name}.");
                    } else {
                        s.note = "Oro insufficiente.".into();
                    }
                }
            }
        }
        self.mode = Mode::Shop(s);
    }

    // ------------------------------------------------------------ salvataggio

    /// Salvataggio in testo compatto (una voce per riga).
    pub fn save(&self) -> String {
        let mut o = String::from("hsave 1\n");
        let m = self.cur_map();
        let _ = writeln!(o, "pos {} {} {} {}", m.id, self.me.x, self.me.y, dir_name(self.me.dir));
        let _ = writeln!(o, "gold {}\nrng {}\nframe {}", self.gold, self.rng.0, self.frame);
        if !self.sw.is_empty() {
            let _ = writeln!(o, "sw {}", self.sw.join(" "));
        }
        for (v, n) in &self.vars {
            let _ = writeln!(o, "var {v} {n}");
        }
        for (i, n) in &self.bag {
            let _ = writeln!(o, "bag {i} {n}");
        }
        let dash = |s: &str| if s.is_empty() { "-".to_string() } else { s.to_string() };
        for h in &self.party {
            let _ = writeln!(o, "hero {} {} {} {} {} {} {}", h.id, h.lv, h.xp, h.hp, h.mp, dash(&h.weapon), dash(&h.armor));
        }
        for (mi, map) in self.proj.maps.iter().enumerate() {
            for (ti, t) in map.things.iter().enumerate() {
                let e = &self.ents[mi][ti];
                if (e.x, e.y) != (t.x, t.y) || e.vis != 0 || e.opened {
                    let _ = writeln!(o, "ent {} {ti} {} {} {} {} {}", map.id, e.x, e.y, dir_name(e.dir), e.vis, e.opened as u8);
                }
            }
        }
        crate::monster::save(self, &mut o);
        o
    }

    /// Riprende una partita salvata con `save` (None se il testo non è valido).
    pub fn load(proj: &Project, s: &str) -> Option<Play> {
        let mut lines = s.lines();
        if lines.next()?.trim() != "hsave 1" {
            return None;
        }
        let mut p = Play::base(proj);
        p.party.clear();
        for l in lines {
            let w: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| -> Option<i64> { w.get(i)?.parse().ok() };
            let opt = |s: &str| if s == "-" { String::new() } else { s.into() };
            match *w.first()? {
                "pos" => {
                    p.map = find(&p.proj.maps, w.get(1)?)?;
                    (p.me.x, p.me.y, p.me.dir) = (n(2)? as u16, n(3)? as u16, dir_parse(w.get(4)?));
                }
                "gold" => p.gold = n(1)? as u32,
                "rng" => p.rng = Rng::new(n(1)? as u32),
                "frame" => p.frame = n(1)? as u32,
                "sw" => p.sw = w[1..].iter().map(|s| String::from(*s)).collect(),
                "var" => p.vars.push((w.get(1)?.to_string(), n(2)? as i32)),
                "bag" => p.bag.push((w.get(1)?.to_string(), n(2)? as u16)),
                "hero" => {
                    let mut h = Hero::new(proj, w.get(1)?)?;
                    h.lv = n(2)?.clamp(1, 99) as u8;
                    h.xp = n(3)? as u32;
                    h.weapon = opt(w.get(6)?);
                    h.armor = opt(w.get(7)?);
                    h.refresh(proj);
                    h.hp = (n(4)? as i32).clamp(0, h.max_hp);
                    h.mp = (n(5)? as i32).clamp(0, h.max_mp);
                    p.party.push(h);
                }
                "ent" => {
                    let m = find(&p.proj.maps, w.get(1)?)?;
                    let e = p.ents.get_mut(m)?.get_mut(n(2)? as usize)?;
                    (e.x, e.y, e.dir, e.vis, e.opened) = (n(3)? as u16, n(4)? as u16, dir_parse(w.get(5)?), n(6)? as u8, n(7)? != 0);
                }
                _ if crate::monster::load_line(&mut p, &w) => {}
                _ => return None,
            }
        }
        Some(p)
    }

    // ------------------------------------------------------------ descrizione

    /// Stato leggibile da persone e IA (lo strumento MCP `playtest` lo restituisce).
    pub fn describe(&self) -> String {
        let mut o = String::new();
        let item = |id: &str| self.proj.item(id).map(|i| i.name.clone()).unwrap_or_else(|| id.into());
        let mode = match &self.mode {
            Mode::Walk if self.vm.busy() => "cammino (evento in corso)",
            Mode::Walk => "cammino",
            Mode::Message { .. } => "dialogo",
            Mode::Choice { .. } => "scelta",
            Mode::Menu(_) => "menu",
            Mode::Shop(_) => "negozio",
            Mode::Battle(_) => "battaglia",
            Mode::Sim(_) => "strategia",
            Mode::Race(_) => "corsa",
            Mode::Wait(_) => "attesa",
            Mode::Fade(_) => "dissolvenza",
            Mode::Mon(s) => crate::monster::mode_name(s),
            Mode::Won => "vittoria",
            Mode::Lost => "game over",
        };
        let m = self.cur_map();
        let _ = writeln!(o, "modo: {mode}");
        let _ = writeln!(o, "mappa: {} \"{}\" {}x{} pos {},{} verso {}", m.id, m.name, m.w, m.h, self.me.x, self.me.y, dir_name(self.me.dir));
        let list = |v: &[String], sel: usize| v.iter().enumerate().map(|(i, s)| if i == sel { format!("> {s}") } else { s.clone() }).collect::<Vec<_>>().join(" | ");
        match &self.mode {
            Mode::Message { who, text } if who.is_empty() => {
                let _ = writeln!(o, "dialogo: {text}");
            }
            Mode::Message { who, text } => {
                let _ = writeln!(o, "dialogo: {who}: {text}");
            }
            Mode::Choice { q, opts, sel } => {
                let _ = writeln!(o, "scelta: {q} [{}]", list(opts, *sel));
            }
            Mode::Menu(mm) => {
                let page = match mm.page {
                    Page::Main => "principale",
                    Page::Items => "oggetti",
                    Page::Target => "su chi",
                    Page::Equip => "equip",
                    Page::Status => "stato",
                };
                let rows = self.menu_rows();
                let sel = if matches!(mm.page, Page::Target) { mm.hero } else { mm.cur };
                let _ = writeln!(o, "menu {page}: [{}]", list(&rows, sel));
                if !mm.note.is_empty() {
                    let _ = writeln!(o, "avviso: {}", mm.note);
                }
            }
            Mode::Shop(s) => {
                let rows: Vec<String> = self.rows_of(s).iter().map(|(_, n, p, h)| format!("{n} {p} oro (hai {h})")).collect();
                let _ = writeln!(o, "negozio ({}): [{}]", if s.sell { "vendi" } else { "compra" }, list(&rows, s.cur));
                if !s.note.is_empty() {
                    let _ = writeln!(o, "avviso: {}", s.note);
                }
            }
            Mode::Battle(b) => {
                let _ = writeln!(o, "battaglia ({}) contro {}, round {}", if b.kind == BattleKind::Atb { "atb" } else { "turni" }, b.troop, b.round);
                for (i, u) in b.units.iter().enumerate() {
                    let state = if !u.alive() {
                        " (a terra)"
                    } else if b.chooser() == Some(i) {
                        " (sceglie)"
                    } else {
                        ""
                    };
                    let _ = writeln!(o, "  {} {} PV {}/{} PM {}/{}{state}", if u.foe { "nemico" } else { "eroe" }, u.name, u.hp, u.max_hp, u.mp, u.max_mp);
                }
                let opts = b.options(&self.proj);
                if !opts.is_empty() {
                    let _ = writeln!(o, "  comandi: [{}]", list(&opts, b.cursor(&self.proj)));
                }
                for l in &b.log {
                    let _ = writeln!(o, "  > {l}");
                }
            }
            Mode::Sim(s) => o.push_str(&s.describe()),
            Mode::Race(r) => o.push_str(&r.describe(&self.proj)),
            _ => {}
        }
        for h in &self.party {
            let _ = writeln!(
                o,
                "eroe: {} Lv{} PV {}/{} PM {}/{} PE {}/{} arma={} armatura={}",
                h.name,
                h.lv,
                h.hp,
                h.max_hp,
                h.mp,
                h.max_mp,
                h.xp,
                h.next_xp(),
                if h.weapon.is_empty() { "-".into() } else { item(&h.weapon) },
                if h.armor.is_empty() { "-".into() } else { item(&h.armor) }
            );
        }
        crate::monster::describe(self, &mut o);
        let _ = writeln!(o, "oro: {}", self.gold);
        let bag: Vec<String> = self.bag.iter().map(|(i, n)| format!("{} x{n}", item(i))).collect();
        let _ = writeln!(o, "borsa: {}", if bag.is_empty() { "-".into() } else { bag.join(", ") });
        let _ = writeln!(o, "interruttori: {}", if self.sw.is_empty() { "-".into() } else { self.sw.join(", ") });
        let vars: Vec<String> = self.vars.iter().map(|(v, n)| format!("{v}={n}")).collect();
        let _ = writeln!(o, "variabili: {}", if vars.is_empty() { "-".into() } else { vars.join(", ") });
        let _ = writeln!(
            o,
            "esito: {}",
            if self.won {
                "vinto"
            } else if self.lost {
                "perso"
            } else {
                "in gioco"
            }
        );
        o
    }
}

/// Strumenti per i test: progetto d'esempio e pressione di tasti fino alla quiete.
#[cfg(test)]
pub(crate) mod testkit {
    use super::*;

    /// Due mappe unite da una porta, NPC con scelta, forziere, cartello, zona, negozio, capo, finale.
    pub const GAME: &str = r#"
game "Prova" start=prato:2,2 battle=turni gold=100 party=lia intro=intro
actor lia "Lia" class=guerriero look=eroina lv=5
end
actor bo "Bo" class=mago look=mago lv=3
end
map prato "Prato" enter=benvenuto
  |##########
  |#........#
  |#........#
  |#........#
  |#........#
  |#........#
  |####+#####
  sign 1 1 event=cartello
  npc 4 1 look=vecchio name="Anziano" event=anziano id=vec
  chest 8 1 item=pozione n=2
  npc 8 4 look=mercante name="Mercante" event=negozio
  trigger 2 4 event=trappola unless=trappola_fatta
  door 4 6 -> grotta:2,1
end
map grotta "Grotta" kind=dungeon enter=entra_grotta
  |##+#####
  |#......#
  |#......#
  |#......#
  |########
  door 2 0 -> prato:4,5
  npc 5 2 look=goblin name="Capo" event=boss id=capo
end
event benvenuto
  var visite += 1
end
event cartello
  say "" "Prato fiorito."
end
event anziano
  if sw chiave_data
    say Anziano "Buona fortuna."
  else
    ask "Vuoi la chiave?" "Sì" "No"
    if choice 0
      give chiave
      set chiave_data on
      say Anziano "Tienila."
    else
      say Anziano "Peccato."
    end
  end
end
event trappola
  say "" "Una trappola!"
  set trappola_fatta on
end
event negozio
  shop pozione spada
end
event entra_grotta
  say "" "Fa freddo."
end
event boss
  say Capo "Combatti!"
  battle slimes
  hide
  join bo
  if item chiave
    take chiave
    gold 50
  end
  play finale
end
cutscene intro
  fade out
  say "" "C'era una volta..."
  fade in
  move vec down 1
  say Anziano "Benvenuta!"
end
cutscene finale
  shake 10
  cam 3 3
  view mode7
  wait 10
  say "" "La grotta è libera."
  set libera on
  heal
  win
end
"#;

    /// Progetto di prova: database preset + `GAME` + `extra`.
    pub fn project(extra: &str) -> Project {
        let mut s = String::from(crate::presets::DATABASE);
        s.push_str(GAME);
        s.push_str(extra);
        crate::format::parse(&s).unwrap()
    }

    /// Preme un tasto e fa scorrere il tempo finché il gioco non aspetta il giocatore.
    pub fn go(p: &mut Play, k: Key) {
        p.key(k);
        settle(p);
    }

    pub fn settle(p: &mut Play) {
        for _ in 0..2000 {
            let busy = match p.mode {
                Mode::Walk => p.moving() || p.vm.busy(),
                Mode::Wait(_) | Mode::Fade(_) => true,
                _ => false,
            };
            if !busy {
                return;
            }
            p.tick();
        }
        panic!("il gioco non si ferma:\n{}", p.describe());
    }

    pub fn keys(p: &mut Play, ks: &[Key]) {
        for &k in ks {
            go(p, k);
        }
    }

    /// Combatte premendo solo Azione finché la battaglia non finisce.
    pub fn mash(p: &mut Play) {
        for _ in 0..500 {
            if !matches!(p.mode, Mode::Battle(_)) {
                return;
            }
            p.key(Key::Ok);
            for _ in 0..40 {
                p.tick();
            }
        }
        panic!("battaglia infinita:\n{}", p.describe());
    }

    pub fn text(p: &Play) -> &str {
        match &p.mode {
            Mode::Message { text, .. } => text,
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;
    use Key::*;

    #[test]
    fn full_playthrough() {
        let proj = project("");
        let mut p = Play::new(&proj);
        // Intro: dissolvenza, testo, l'anziano scende di una cella.
        assert!(matches!(p.mode, Mode::Fade(false)));
        settle(&mut p);
        assert_eq!(text(&p), "C'era una volta...");
        assert_eq!(p.fade, 255);
        go(&mut p, Ok);
        assert_eq!(text(&p), "Benvenuta!");
        assert_eq!((p.fade, p.ents[0][1].x, p.ents[0][1].y), (0, 4, 2));
        go(&mut p, Ok);
        // Poi l'evento d'ingresso della mappa.
        assert!(matches!(p.mode, Mode::Walk) && !p.vm.busy());
        assert_eq!(p.var("visite"), 1);

        // Il passo è animato: a metà strada la posizione è interpolata.
        p.key(Up);
        assert_eq!((p.me.x, p.me.y, p.me.step), (2, 1, STEP));
        for _ in 0..4 {
            p.tick();
        }
        assert_eq!(p.player_px(16), (32, 24));
        settle(&mut p);
        assert_eq!(p.player_px(16), (32, 16));

        // Cartello: bloccato, ci si gira e basta.
        go(&mut p, Left);
        assert_eq!((p.me.x, p.me.dir), (2, Dir::Left));
        go(&mut p, Ok);
        assert_eq!(text(&p), "Prato fiorito.");
        go(&mut p, Ok);

        // Anziano: prima "No", poi "Sì", poi il ramo dell'interruttore.
        keys(&mut p, &[Down, Right, Right]);
        assert_eq!((p.me.x, p.me.y), (3, 2));
        go(&mut p, Ok);
        assert_eq!(p.ents[0][1].dir, Dir::Left, "l'anziano si gira verso il giocatore");
        assert!(matches!(&p.mode, Mode::Choice { q, .. } if q == "Vuoi la chiave?"));
        keys(&mut p, &[Down, Ok]);
        assert_eq!(text(&p), "Peccato.");
        keys(&mut p, &[Ok, Ok, Ok]);
        assert_eq!(text(&p), "Tienila.");
        go(&mut p, Ok);
        assert_eq!(count_item(&p.bag, "chiave"), 1);
        go(&mut p, Ok);
        assert_eq!(text(&p), "Buona fortuna.");
        go(&mut p, Ok);

        // Forziere: si apre una volta sola.
        keys(&mut p, &[Up, Right, Right, Right, Right]);
        assert_eq!((p.me.x, p.me.y), (7, 1));
        go(&mut p, Ok);
        assert_eq!(text(&p), "Hai trovato 2 Pozione!");
        go(&mut p, Ok);
        go(&mut p, Ok);
        assert!(matches!(p.mode, Mode::Walk));
        assert!(p.opened(0, 2));
        assert_eq!(count_item(&p.bag, "pozione"), 2);

        // Negozio: compra la spada, vende una pozione a metà prezzo.
        keys(&mut p, &[Down, Down, Down, Right]);
        assert_eq!((p.me.x, p.me.y), (7, 4));
        go(&mut p, Ok);
        assert!(matches!(p.mode, Mode::Shop(_)));
        assert_eq!(p.shop_rows()[1].1, "Spada di ferro");
        keys(&mut p, &[Down, Ok]);
        assert_eq!((p.gold, count_item(&p.bag, "spada")), (40, 1));
        keys(&mut p, &[Ok]);
        assert!(p.describe().contains("avviso: Oro insufficiente."));
        go(&mut p, Right);
        assert!(p.shop_rows().iter().all(|r| r.0 != "chiave"), "gli oggetti chiave non si vendono");
        go(&mut p, Ok);
        assert_eq!((p.gold, count_item(&p.bag, "pozione")), (46, 1));
        go(&mut p, Cancel);
        assert!(matches!(p.mode, Mode::Walk));

        // Menu: equipaggia la spada.
        let atk = p.party[0].atk;
        keys(&mut p, &[Menu, Down, Ok, Ok]);
        assert_eq!(p.party[0].weapon, "spada");
        assert_eq!(p.party[0].atk, atk + 5);
        assert_eq!(count_item(&p.bag, "spada"), 0);
        keys(&mut p, &[Cancel, Cancel]);
        assert!(matches!(p.mode, Mode::Walk));

        // Zona: scatta una volta, poi l'interruttore `unless` la spegne.
        keys(&mut p, &[Left, Left, Left, Left]);
        assert!(matches!(p.mode, Mode::Walk));
        go(&mut p, Left);
        assert_eq!(text(&p), "Una trappola!");
        go(&mut p, Ok);
        keys(&mut p, &[Up, Down]);
        assert!(matches!(p.mode, Mode::Walk) && p.switch("trappola_fatta"));

        // Porta: dissolvenza, cambio mappa, poi l'evento d'ingresso.
        keys(&mut p, &[Right, Right, Down]);
        assert_eq!((p.me.x, p.me.y), (4, 5));
        go(&mut p, Down);
        assert_eq!(p.cur_map().id, "grotta");
        assert_eq!((p.me.x, p.me.y, p.fade), (2, 1, 0));
        assert_eq!(text(&p), "Fa freddo.");
        go(&mut p, Ok);

        // Capo: battaglia di script vinta premendo Azione, poi hide, join e la cutscene finale.
        keys(&mut p, &[Down, Right, Right, Right]);
        assert_eq!((p.me.x, p.me.y), (4, 2));
        go(&mut p, Ok);
        assert_eq!(text(&p), "Combatti!");
        go(&mut p, Ok);
        assert!(matches!(p.mode, Mode::Battle(_)));
        assert!(p.describe().contains("battaglia (turni) contro slimes"));
        mash(&mut p);
        settle(&mut p);
        assert!(!p.visible(1, 1), "il capo sparisce");
        assert_eq!(p.party.len(), 2);
        assert_eq!(p.cam, Some((3, 3)));
        assert_eq!(p.view(), View::Mode7);
        assert_eq!(text(&p), "La grotta è libera.");
        go(&mut p, Ok);
        assert!(p.won && matches!(p.mode, Mode::Won));
        assert_eq!(count_item(&p.bag, "chiave"), 0);
        assert_eq!(p.gold, 46 + 50 + 6);
        assert!(p.switch("libera"));
        assert!(p.party.iter().all(|h| h.hp == h.max_hp));
        assert!(p.party[0].xp >= 8);
        let d = p.describe();
        assert!(d.contains("modo: vittoria") && d.contains("esito: vinto"), "{d}");
    }

    #[test]
    fn random_encounters() {
        let proj = project("map erba \"Erba\" troop=slimes rate=255\n  |.....\nend\n");
        let mut p = Play::at(&proj, Loc { map: "erba".into(), x: 0, y: 0 });
        p.encounters = false;
        go(&mut p, Right);
        assert!(matches!(p.mode, Mode::Walk));
        p.encounters = true;
        go(&mut p, Right);
        assert!(matches!(p.mode, Mode::Battle(_)));
        mash(&mut p);
        assert!(matches!(p.mode, Mode::Walk) && p.gold == 106);
    }

    #[test]
    fn save_load_roundtrip() {
        let proj = project("");
        let mut p = Play::at(&proj, Loc { map: "prato".into(), x: 7, y: 1 });
        go(&mut p, Right);
        keys(&mut p, &[Ok, Ok]);
        p.set_var("x", -3);
        p.ents[0][1].vis = 1;
        keys(&mut p, &[Menu, Down, Down, Down, Ok]);
        assert!(p.describe().contains("Partita salvata."));
        go(&mut p, Menu);
        let s = p.last_save.clone().unwrap();
        let q = Play::load(&proj, &s).unwrap();
        assert_eq!(q.save(), s);
        assert_eq!(q.describe(), p.describe());
        assert!(q.opened(0, 2) && !q.visible(0, 1));
        assert!(Play::load(&proj, "boh").is_none());
    }

    #[test]
    fn menu_items_and_status() {
        let proj = project("");
        let mut p = Play::at(&proj, Loc { map: "prato".into(), x: 2, y: 2 });
        add_item(&mut p.bag, "pozione", 1);
        add_item(&mut p.bag, "chiave", 1);
        p.party[0].hp = 10;
        keys(&mut p, &[Menu, Ok, Down, Ok]);
        assert!(p.describe().contains("Non si può usare qui."));
        keys(&mut p, &[Up, Ok, Ok]);
        assert_eq!(p.party[0].hp, 40);
        assert_eq!(count_item(&p.bag, "pozione"), 0);
        keys(&mut p, &[Cancel, Down, Down, Ok]);
        assert!(p.menu_rows()[0].starts_with("Lia Lv 5"));
        keys(&mut p, &[Cancel, Menu]);
        assert!(matches!(p.mode, Mode::Walk));
    }

    #[test]
    fn game_over_restarts_from_save() {
        let extra = "actor fragile \"Fragile\" class=mago\nend\nevent drago\n  battle drago\n  say \"\" \"mai\"\nend\nmap tana \"Tana\"\n  |....\n  npc 3 0 event=drago\nend\n";
        let mut proj = project(extra);
        proj.game.party = alloc::vec!["fragile".into()];
        let mut p = Play::at(&proj, Loc { map: "tana".into(), x: 0, y: 0 });
        p.gold = 77;
        keys(&mut p, &[Menu, Down, Down, Down, Ok, Menu]);
        keys(&mut p, &[Right, Right, Ok]);
        assert!(matches!(p.mode, Mode::Battle(_)));
        mash(&mut p);
        assert!(p.lost && matches!(p.mode, Mode::Lost));
        assert!(p.describe().contains("esito: perso"));
        go(&mut p, Ok);
        assert!(!p.lost && matches!(p.mode, Mode::Walk));
        assert_eq!((p.cur_map().id.as_str(), p.me.x, p.gold), ("tana", 0, 77));
        assert_eq!(p.party[0].hp, p.party[0].max_hp);
        // Senza salvataggio si ricomincia da capo (con l'intro).
        p.last_save = None;
        keys(&mut p, &[Right, Right, Ok]);
        mash(&mut p);
        go(&mut p, Ok);
        assert_eq!(p.cur_map().id, "prato");
        assert_eq!(text(&p), "C'era una volta...");
    }

    #[test]
    fn level_up() {
        let proj = project("");
        let mut h = Hero::new(&proj, "bo").unwrap();
        assert_eq!((h.lv, h.next_xp()), (3, 90));
        let (hp, mag) = (h.max_hp, h.mag);
        assert!(h.gain(&proj, 90));
        assert_eq!(h.lv, 4);
        assert!(h.max_hp > hp && h.mag >= mag && h.hp == h.max_hp);
        assert!(!h.gain(&proj, 1));
    }
}
