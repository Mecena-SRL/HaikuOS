//! Modello dati di un gioco: mondo a mappe gerarchiche, database (classi, personaggi, oggetti,
//! abilità, nemici, gruppi), documenti (lore, storia, design), eventi e cutscene.
//! Gli identificatori sono stringhe brevi: il formato `.hgame` li scrive così come sono.

use alloc::string::String;
use alloc::vec::Vec;

/// Sistema di combattimento (preset).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BattleKind {
    /// A turni: tutti scelgono, poi agiscono in ordine di velocità.
    #[default]
    Turni,
    /// Tempo attivo: ognuno agisce quando la sua barra è piena.
    Atb,
}

/// Vista di una mappa: dall'alto o finto 3D (Mode 7).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum View {
    #[default]
    Flat,
    Mode7,
}

/// Livello della mappa nella gerarchia del mondo.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MapKind {
    Mondo,
    Regione,
    #[default]
    Citta,
    Dungeon,
    Edificio,
    Stanza,
}

/// Un punto del mondo: mappa e cella.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Loc {
    pub map: String,
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Dir {
    #[default]
    Down,
    Up,
    Left,
    Right,
}

impl Dir {
    pub fn delta(self) -> (i32, i32) {
        match self {
            Dir::Down => (0, 1),
            Dir::Up => (0, -1),
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
        }
    }
}

/// Testata del gioco.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Game {
    pub title: String,
    pub start: Loc,
    pub battle: BattleKind,
    pub gold: u32,
    /// Attori nel gruppo all'inizio.
    pub party: Vec<String>,
    /// Cutscene iniziale (vuota = nessuna).
    pub intro: String,
}

/// Tile personalizzata o ridefinita: simbolo nella mappa, aspetto (preset), passabile o no.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tile {
    pub ch: u8,
    pub art: String,
    pub solid: bool,
    /// Colore principale 0xRRGGBB, 0 = quello del preset.
    pub color: u32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Class {
    pub id: String,
    pub name: String,
    pub hp: i32,
    pub mp: i32,
    pub atk: i32,
    pub def: i32,
    pub mag: i32,
    pub spd: i32,
    pub skills: Vec<String>,
}

/// Personaggio: giocabile (con `class`) o solo nella bibbia. `notes` = schede libere (bio, ruolo...).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Actor {
    pub id: String,
    pub name: String,
    pub class: String,
    pub look: String,
    pub level: u8,
    pub notes: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ItemKind {
    /// Cura PV.
    #[default]
    Heal,
    /// Ricarica PM.
    Mana,
    /// Rianima un alleato a terra.
    Revive,
    /// Arma: +atk equipaggiata.
    Weapon,
    /// Armatura: +def equipaggiata.
    Armor,
    /// Oggetto chiave della trama: non si usa né si vende.
    Key,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub kind: ItemKind,
    pub power: i32,
    pub price: u32,
    pub desc: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SkillKind {
    #[default]
    Physical,
    Magic,
    Heal,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub kind: SkillKind,
    pub mp: i32,
    pub power: i32,
    /// Colpisce tutti i bersagli.
    pub all: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Enemy {
    pub id: String,
    pub name: String,
    pub hp: i32,
    pub atk: i32,
    pub def: i32,
    pub mag: i32,
    pub spd: i32,
    pub xp: u32,
    pub gold: u32,
    pub look: String,
    /// Oggetto lasciato alla sconfitta (vuoto = nessuno).
    pub drop: String,
    pub skills: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Troop {
    pub id: String,
    pub enemies: Vec<String>,
    /// Si può fuggire.
    pub flee: bool,
}

/// Documento libero: lore, storia, design, interfacce, note di scrittura.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Doc {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub lines: Vec<String>,
}

/// Aspetto personalizzato: un preset con colori propri (0 = colore del preset).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Look {
    pub id: String,
    pub base: String,
    pub colors: [u32; 3],
}

#[derive(Clone, PartialEq, Debug)]
pub enum ThingKind {
    /// Personaggio fermo: parla con `event` quando lo si guarda e si preme Azione.
    Npc { look: String, name: String, event: String },
    /// Porta o passaggio: porta a `to` quando ci si cammina sopra.
    Door { to: Loc },
    /// Forziere: dà `item` una sola volta.
    Chest { item: String, n: u16 },
    /// Cartello o oggetto da esaminare.
    Sign { event: String },
    /// Zona invisibile: `event` parte quando ci si cammina sopra.
    Trigger { event: String },
}

/// Oggetto posizionato su una mappa.
#[derive(Clone, PartialEq, Debug)]
pub struct Thing {
    /// Nome per i comandi `move`, `hide`, `show` (vuoto = anonimo).
    pub id: String,
    pub x: u16,
    pub y: u16,
    pub kind: ThingKind,
    /// Visibile solo se questo interruttore è acceso (vuoto = sempre).
    pub if_sw: String,
    /// Nascosto se questo interruttore è acceso (vuoto = mai).
    pub unless_sw: String,
}

impl Thing {
    pub fn new(x: u16, y: u16, kind: ThingKind) -> Thing {
        Thing { id: String::new(), x, y, kind, if_sw: String::new(), unless_sw: String::new() }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Map {
    pub id: String,
    pub name: String,
    pub kind: MapKind,
    /// Mappa che contiene questa (vuoto = radice del mondo).
    pub parent: String,
    pub view: View,
    pub w: u16,
    pub h: u16,
    /// Un byte per cella (`tiles[y * w + x]`): il simbolo della tile.
    pub tiles: Vec<u8>,
    pub things: Vec<Thing>,
    /// Incontri casuali: gruppo e probabilità per passo in 1/256 (0 = nessuno).
    pub troop: String,
    pub rate: u8,
    /// Evento che parte entrando nella mappa (vuoto = nessuno).
    pub on_enter: String,
}

impl Map {
    pub fn new(id: &str, w: u16, h: u16, fill: u8) -> Map {
        Map { id: id.into(), name: id.into(), w, h, tiles: alloc::vec![fill; w as usize * h as usize], ..Default::default() }
    }
    pub fn tile(&self, x: i32, y: i32) -> Option<u8> {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return None;
        }
        Some(self.tiles[y as usize * self.w as usize + x as usize])
    }
    pub fn set(&mut self, x: i32, y: i32, ch: u8) -> bool {
        if self.tile(x, y).is_none() {
            return false;
        }
        self.tiles[y as usize * self.w as usize + x as usize] = ch;
        true
    }
    /// Ridimensiona tenendo il contenuto in alto a sinistra; le celle nuove prendono `fill`.
    pub fn resize(&mut self, w: u16, h: u16, fill: u8) {
        let mut t = alloc::vec![fill; w as usize * h as usize];
        for y in 0..h.min(self.h) as usize {
            for x in 0..w.min(self.w) as usize {
                t[y * w as usize + x] = self.tiles[y * self.w as usize + x];
            }
        }
        self.tiles = t;
        self.w = w;
        self.h = h;
        self.things.retain(|t| t.x < w && t.y < h);
    }
    pub fn thing_at(&self, x: u16, y: u16) -> Option<usize> {
        self.things.iter().position(|t| t.x == x && t.y == y)
    }
}

/// Confronto nelle condizioni sulle variabili.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    pub fn test(self, a: i32, b: i32) -> bool {
        match self {
            Cmp::Eq => a == b,
            Cmp::Ne => a != b,
            Cmp::Lt => a < b,
            Cmp::Le => a <= b,
            Cmp::Gt => a > b,
            Cmp::Ge => a >= b,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Cond {
    /// Interruttore acceso (`not` = spento).
    Sw(String),
    Var(String, Cmp, i32),
    /// Almeno `n` pezzi dell'oggetto.
    Item(String, u16),
    /// Ultima risposta di `ask` (indice da 0).
    Choice(u8),
    Gold(u32),
    Party(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VarOp {
    Set,
    Add,
    Sub,
}

/// Un comando di evento o cutscene. I blocchi `if` sono piatti: `If`/`Else` saltano a indici.
#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    Say { who: String, text: String },
    Ask { q: String, opts: Vec<String> },
    /// Se la condizione (negata se `not`) è falsa salta a `jump` (dopo l'`Else` o all'`End`).
    If { cond: Cond, not: bool, jump: usize },
    /// Fine del ramo vero: salta a `jump` (l'`End`).
    Else { jump: usize },
    End,
    Set { sw: String, on: bool },
    Var { name: String, op: VarOp, n: i32 },
    Give { item: String, n: u16 },
    Take { item: String, n: u16 },
    Gold(i32),
    Join(String),
    Leave(String),
    Battle(String),
    Warp(Loc),
    Heal,
    Shop(Vec<String>),
    Wait(u16),
    Fade(bool),
    Shake(u16),
    Cam { x: u16, y: u16 },
    View(View),
    Move { who: String, dir: Dir, n: u16 },
    /// Nasconde o mostra l'oggetto `who` (vuoto = quello che ha avviato l'evento).
    Hide(String),
    Show(String),
    Play(String),
    Win,
    Lose,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Script {
    pub id: String,
    pub cmds: Vec<Cmd>,
}

/// Un gioco completo: ciò che sta in un file `.hgame`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Project {
    pub game: Game,
    pub tiles: Vec<Tile>,
    pub looks: Vec<Look>,
    pub classes: Vec<Class>,
    pub actors: Vec<Actor>,
    pub items: Vec<Item>,
    pub skills: Vec<Skill>,
    pub enemies: Vec<Enemy>,
    pub troops: Vec<Troop>,
    pub docs: Vec<Doc>,
    pub maps: Vec<Map>,
    pub events: Vec<Script>,
    pub cutscenes: Vec<Script>,
}

/// Qualunque voce con un identificatore.
pub trait Named {
    fn id(&self) -> &str;
}

macro_rules! named {
    ($($t:ty),*) => {$(impl Named for $t { fn id(&self) -> &str { &self.id } })*};
}
named!(Class, Actor, Item, Skill, Enemy, Troop, Doc, Map, Script, Look);

/// Indice della voce con id `id`.
pub fn find<T: Named>(v: &[T], id: &str) -> Option<usize> {
    v.iter().position(|e| e.id() == id)
}

/// Voce con id `id`.
pub fn get<'a, T: Named>(v: &'a [T], id: &str) -> Option<&'a T> {
    v.iter().find(|e| e.id() == id)
}

impl Project {
    pub fn map(&self, id: &str) -> Option<&Map> {
        get(&self.maps, id)
    }
    pub fn map_mut(&mut self, id: &str) -> Option<&mut Map> {
        self.maps.iter_mut().find(|m| m.id == id)
    }
    pub fn item(&self, id: &str) -> Option<&Item> {
        get(&self.items, id)
    }
    pub fn actor(&self, id: &str) -> Option<&Actor> {
        get(&self.actors, id)
    }
    pub fn class(&self, id: &str) -> Option<&Class> {
        get(&self.classes, id)
    }
    pub fn skill(&self, id: &str) -> Option<&Skill> {
        get(&self.skills, id)
    }
    pub fn enemy(&self, id: &str) -> Option<&Enemy> {
        get(&self.enemies, id)
    }
    pub fn troop(&self, id: &str) -> Option<&Troop> {
        get(&self.troops, id)
    }
    pub fn event(&self, id: &str) -> Option<&Script> {
        get(&self.events, id)
    }
    pub fn cutscene(&self, id: &str) -> Option<&Script> {
        get(&self.cutscenes, id)
    }
    /// Definizione della tile `ch`: quella del progetto, altrimenti il preset.
    pub fn tile_def(&self, ch: u8) -> (&str, bool, u32) {
        if let Some(t) = self.tiles.iter().find(|t| t.ch == ch) {
            return (&t.art, t.solid, t.color);
        }
        let p = crate::presets::tile(ch);
        (p.art, p.solid, 0)
    }
    pub fn solid(&self, ch: u8) -> bool {
        self.tile_def(ch).1
    }
    /// Figli diretti della mappa `id` (vuoto = radici), per l'albero del mondo.
    pub fn children<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Map> + 'a {
        self.maps.iter().filter(move |m| m.parent == id || (id.is_empty() && self.map(&m.parent).is_none()))
    }
}
