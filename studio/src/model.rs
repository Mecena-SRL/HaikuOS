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
    /// Creature da catturare e allenare: 1 contro 1, squadra di 6, elementi (vedi `monster.rs`).
    Mostri,
}

/// Vista di una mappa: dall'alto o finto 3D (Mode 7).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum View {
    #[default]
    Flat,
    Mode7,
    /// Isometrico (stile CRPG e strategia anni '90): rombi e oggetti in rilievo.
    Iso,
}

/// Stile grafico di tutto il gioco: il disegno resta vettoriale, lo stile decide risoluzione
/// interna, palette, retinatura e forme (vedi `style.rs`). Ispirato alle epoche, non a giochi precisi.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Style {
    /// Vettoriale liscio a piena risoluzione (predefinito).
    #[default]
    Vettoriale,
    /// 8 bit da salotto: 256×240, 4 colori per oggetto, palette piatta.
    Bit8,
    /// Portatile monocromo: 160×144, 4 verdi.
    Gb,
    /// Portatile a colori: 160×144, palette pastello.
    Gbc,
    /// 16 bit da salotto: 256×224, palette ricca, sfumature a bande.
    Bit16,
    /// Portatile 32 bit: 240×160, colori vivi.
    Gba,
    /// 32 bit con poligoni: 320×240, retinatura, vertici che tremano.
    Bit32,
    /// CRPG/strategia PC anni '90: 640×480, toni terrosi, ombre forti.
    Crpg,
}

/// Forma d'onda del sintetizzatore.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Wave {
    #[default]
    Square,
    /// Quadra stretta (12,5%).
    Pulse,
    Triangle,
    Saw,
    Sine,
    Noise,
}

/// Effetto sonoro sintetizzato: frequenza che scivola da `freq` a `to` in `ms` millisecondi.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sound {
    pub id: String,
    pub wave: Wave,
    pub freq: u32,
    /// Frequenza finale (0 = uguale a `freq`).
    pub to: u32,
    pub ms: u32,
    /// Volume 0..=15.
    pub vol: u8,
}

/// Voce di una canzone: note in testo, una per passo (`C4 D#4 . -`: `.` pausa, `-` tiene).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Track {
    pub wave: Wave,
    pub vol: u8,
    pub notes: String,
}

/// Canzone a passi (tracker): `bpm` passi da un sedicesimo... vedi `synth.rs`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Song {
    pub id: String,
    pub name: String,
    pub bpm: u16,
    /// Riparte da capo alla fine.
    pub looped: bool,
    pub tracks: Vec<Track>,
}

/// Blocco: pezzo di mappa riutilizzabile (casa, albero grande, fontana...) da posare col pennello.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Piece {
    pub id: String,
    pub name: String,
    pub w: u16,
    pub h: u16,
    /// Livello terreno; `b' '` = lascia com'è.
    pub tiles: Vec<u8>,
    /// Livello sopra (tetti, chiome) o vuoto; `b' '` = niente.
    pub over: Vec<u8>,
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
    pub style: Style,
    /// Musica delle battaglie (vuota = quella del preset).
    pub battle_music: String,
}

/// Tile personalizzata o ridefinita: simbolo nella mappa, aspetto (preset), passabile o no.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tile {
    pub ch: u8,
    pub art: String,
    pub solid: bool,
    /// Colore principale 0xRRGGBB, 0 = quello del preset.
    pub color: u32,
    /// Autotile: i bordi si raccordano da soli con le celle uguali vicine.
    pub auto: bool,
    /// Animata (acqua, lava, fiori al vento).
    pub anim: bool,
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
    /// Sfera di cattura (mostri): `power` 10 = normale, 20 = doppia probabilità.
    Catch,
    /// Toglie veleno, sonno e bruciatura (mostri).
    Cure,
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
    /// Mostri: elemento della mossa (vuoto = neutro).
    pub element: String,
    /// Mostri: usi massimi (0 = 20).
    pub pp: u8,
    /// Mostri: stato inflitto e probabilità in % (per le mosse senza danno è la precisione).
    pub effect: Status,
    pub chance: u8,
}

/// Stato alterato di una creatura.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Status {
    #[default]
    None,
    /// Perde 1/8 dei PV a fine turno.
    Veleno,
    /// Salta da 1 a 3 turni.
    Sonno,
    /// Perde 1/16 dei PV a fine turno e attacca a metà.
    Brucia,
}

/// Elemento (mostri): contro chi è forte (danno x2) e contro chi è debole (danno x1/2).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Element {
    pub id: String,
    pub name: String,
    pub strong: Vec<String>,
    pub weak: Vec<String>,
    /// Colore dell'etichetta, 0 = grigio.
    pub color: u32,
}

/// Specie di creatura: statistiche base, evoluzione, mosse per livello e aspetto a parametri.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Creature {
    pub id: String,
    pub name: String,
    pub element: String,
    pub hp: i32,
    pub atk: i32,
    pub def: i32,
    pub spd: i32,
    /// Si evolve in `evolve` al livello `evolve_lv` (vuoto = mai).
    pub evolve: String,
    pub evolve_lv: u8,
    /// Mosse imparate: (abilità, livello).
    pub learn: Vec<(String, u8)>,
    /// Facilità di cattura 1..=255.
    pub catch: u8,
    /// PE base dati quando viene sconfitta.
    pub xp: u32,
    /// Forma base: blob, quad, bird, biped, serpe, bug, pesce, roccia.
    pub body: String,
    /// Colori: corpo, pancia/dettagli, occhi/accenti (0 = predefinito).
    pub colors: [u32; 3],
    /// Parti: corna, ali, coda, fiamma, foglia, pinne, orecchie, spine, antenne, cappello, cresta, guscio.
    pub parts: Vec<String>,
    pub desc: String,
}

/// Allenatore che sfida (mostri): squadra (creatura, livello) e premio in oro.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Trainer {
    pub id: String,
    pub name: String,
    pub team: Vec<(String, u8)>,
    pub reward: u32,
    pub look: String,
    /// Frase quando perde.
    pub lose: String,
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
    /// Livello sopra i personaggi (tetti, chiome, archi): vuoto o `w*h` byte, `b' '` = niente.
    pub over: Vec<u8>,
    /// Musica della mappa (vuota = silenzio).
    pub music: String,
    /// Mostri: creature selvatiche nell'erba alta (creatura, livello minimo, massimo); probabilità `rate`.
    pub wild: Vec<(String, u8, u8)>,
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
    /// Tile del livello sopra (`None` fuori mappa o cella vuota).
    pub fn over_at(&self, x: i32, y: i32) -> Option<u8> {
        self.tile(x, y)?;
        let c = *self.over.get(y as usize * self.w as usize + x as usize)?;
        (c != b' ').then_some(c)
    }
    pub fn set_over(&mut self, x: i32, y: i32, ch: u8) -> bool {
        if self.tile(x, y).is_none() {
            return false;
        }
        if self.over.len() != self.tiles.len() {
            self.over = alloc::vec![b' '; self.tiles.len()];
        }
        self.over[y as usize * self.w as usize + x as usize] = ch;
        true
    }
    /// Posa un blocco con l'angolo in alto a sinistra in (`x`, `y`); le celle `' '` restano.
    pub fn stamp(&mut self, p: &Piece, x: i32, y: i32) {
        for j in 0..p.h as i32 {
            for i in 0..p.w as i32 {
                let k = (j * p.w as i32 + i) as usize;
                match p.tiles.get(k) {
                    Some(&c) if c != b' ' => {
                        self.set(x + i, y + j, c);
                    }
                    _ => {}
                }
                match p.over.get(k) {
                    Some(&c) if c != b' ' => {
                        self.set_over(x + i, y + j, c);
                    }
                    _ => {}
                }
            }
        }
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
        if self.over.len() == self.tiles.len() {
            let mut o = alloc::vec![b' '; w as usize * h as usize];
            for y in 0..h.min(self.h) as usize {
                for x in 0..w.min(self.w) as usize {
                    o[y * w as usize + x] = self.over[y * self.w as usize + x];
                }
            }
            self.over = o;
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
    /// Mostri: la creatura è in squadra o nel deposito.
    Mon(String),
    /// Mostri: almeno N specie catturate.
    Caught(u16),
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
    /// Cambia musica (vuoto = silenzio).
    Music(String),
    /// Suona un effetto.
    Sound(String),
    /// Mostri: sfida dell'allenatore.
    Trainer(String),
    /// Mostri: dà una creatura al livello indicato.
    GiveMon(String, u8),
    /// Mostri: apre il deposito delle creature.
    Depot,
    /// Avvia lo scenario di strategia/città `ID` (vedi `sim.rs`); lo script riprende alla vittoria.
    Sim(String),
    /// Corsa di kart: pista o coppa (`race.rs`); alla fine imposta `posizione` e `punti`.
    Race(String),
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
    pub pieces: Vec<Piece>,
    pub sounds: Vec<Sound>,
    pub songs: Vec<Song>,
    pub elements: Vec<Element>,
    pub creatures: Vec<Creature>,
    pub trainers: Vec<Trainer>,
    /// Strategia e città: edifici, unità, scenari.
    pub simdb: SimDb,
    /// Kart, piste e coppe (`race.rs`).
    pub race: crate::race::RaceDb,
}

/// Qualunque voce con un identificatore.
pub trait Named {
    fn id(&self) -> &str;
}

macro_rules! named {
    ($($t:ty),*) => {$(impl Named for $t { fn id(&self) -> &str { &self.id } })*};
}
named!(Class, Actor, Item, Skill, Enemy, Troop, Doc, Map, Script, Look, Piece, Sound, Song, Element, Creature, Trainer, BuildingDef, UnitDef, SimDef);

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
    /// Autotile e animazione della tile `ch` (progetto, altrimenti preset).
    pub fn tile_flags(&self, ch: u8) -> (bool, bool) {
        if let Some(t) = self.tiles.iter().find(|t| t.ch == ch) {
            return (t.auto, t.anim);
        }
        let p = crate::presets::tile(ch);
        (p.auto, p.anim)
    }
    /// Blocco del progetto, altrimenti preset.
    pub fn piece(&self, id: &str) -> Option<Piece> {
        get(&self.pieces, id).cloned().or_else(|| crate::presets::piece(id))
    }
    /// Effetto del progetto, altrimenti preset (`presets::AUDIO`).
    pub fn sound(&self, id: &str) -> Option<Sound> {
        get(&self.sounds, id).cloned().or_else(|| crate::presets::sound(id))
    }
    /// Canzone del progetto, altrimenti preset (`presets::AUDIO`).
    pub fn song(&self, id: &str) -> Option<Song> {
        get(&self.songs, id).cloned().or_else(|| crate::presets::song(id))
    }
    pub fn element(&self, id: &str) -> Option<&Element> {
        get(&self.elements, id)
    }
    pub fn creature(&self, id: &str) -> Option<&Creature> {
        get(&self.creatures, id)
    }
    pub fn trainer(&self, id: &str) -> Option<&Trainer> {
        get(&self.trainers, id)
    }
    pub fn solid(&self, ch: u8) -> bool {
        self.tile_def(ch).1
    }
    /// Figli diretti della mappa `id` (vuoto = radici), per l'albero del mondo.
    pub fn children<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Map> + 'a {
        self.maps.iter().filter(move |m| m.parent == id || (id.is_empty() && self.map(&m.parent).is_none()))
    }
}

// ---------------------------------------------------------------- strategia e città

/// Risorse degli scenari, nell'ordine degli indici `[u32; 4]`.
pub const RES: [&str; 4] = ["cibo", "legno", "pietra", "oro"];

/// Zona di città: cresce solo se una strada la collega al municipio.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Zone {
    #[default]
    No,
    /// Abitazioni: danno popolazione.
    Casa,
    /// Botteghe: commercio (oro).
    Bottega,
    /// Campi: cibo.
    Campo,
}

/// Edificio di uno scenario.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct BuildingDef {
    pub id: String,
    pub name: String,
    pub w: u8,
    pub h: u8,
    pub cost: [u32; 4],
    /// Secondi di costruzione (0 = subito).
    pub build: u16,
    /// Produzione: risorsa, quantità, ogni quanti secondi.
    pub produce: Vec<(u8, u16, u16)>,
    /// Posti per abitanti (anche negativo).
    pub pop: i16,
    pub hp: u16,
    /// Aspetto: casa, municipio, campo, deposito, segheria, cava, mercato, tempio, torre,
    /// caserma, mura, bottega, meraviglia, pozzo.
    pub look: String,
    /// Colore principale 0xRRGGBB (0 = quello dell'aspetto).
    pub color: u32,
    pub zone: Zone,
    /// Unità che si addestrano qui.
    pub train: Vec<String>,
    /// Difesa: danno e gittata (torri).
    pub atk: u16,
    pub range: u8,
    /// Felicità data alla città quando è finito (templi, mercati).
    pub happy: i8,
    /// Municipio: centro della città e deposito; perderlo è la sconfitta.
    pub hall: bool,
    /// Deposito: qui i lavoratori portano le risorse.
    pub store: bool,
    /// Meraviglia.
    pub wonder: bool,
    /// Strada: piazzarla dipinge un sentiero, non è un edificio.
    pub road: bool,
}

/// Unità: lavoratore (raccoglie e costruisce) o soldato. Anche i nemici delle ondate.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct UnitDef {
    pub id: String,
    pub name: String,
    pub hp: u16,
    pub atk: u16,
    /// Velocità in decimi di cella al secondo (15 = 1,5 celle/s).
    pub speed: u16,
    /// Gittata in celle (1 = corpo a corpo).
    pub range: u8,
    pub cost: [u32; 4],
    /// Secondi di addestramento.
    pub time: u16,
    pub look: String,
    pub worker: bool,
}

/// Obiettivo di vittoria di uno scenario.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Goal {
    /// Popolazione (abitanti più unità) almeno N.
    Pop(u32),
    /// Scorta di una risorsa almeno N.
    Res(u8, u32),
    /// Edificio finito.
    Build(String),
    /// Sopravvivere a tutte le ondate e sconfiggere i nemici rimasti.
    Waves,
}

/// Scenario di strategia o città: mappa, risorse e oggetti iniziali, obiettivi, ondate.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SimDef {
    pub id: String,
    pub name: String,
    pub map: String,
    pub goals: Vec<Goal>,
    /// Limite di tempo in secondi (0 = nessuno): scaduto, è sconfitta.
    pub time: u32,
    pub music: String,
    /// Tasse iniziali 0..=5.
    pub tax: u8,
    /// Edifici costruibili (vuoto = tutti).
    pub allow: Vec<String>,
    pub res: [u32; 4],
    /// Edifici già finiti: id, x, y.
    pub places: Vec<(String, u16, u16)>,
    /// Unità iniziali: id, x, y, nemico.
    pub units: Vec<(String, u16, u16, bool)>,
    /// Punti d'arrivo delle ondate.
    pub spawns: Vec<(u16, u16)>,
    /// Ondate: secondo, unità, quante.
    pub waves: Vec<(u32, String, u16)>,
}

/// Database di strategia e città del progetto.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SimDb {
    pub buildings: Vec<BuildingDef>,
    pub units: Vec<UnitDef>,
    pub sims: Vec<SimDef>,
}

impl SimDb {
    pub fn building(&self, id: &str) -> Option<&BuildingDef> {
        get(&self.buildings, id)
    }
    pub fn unit(&self, id: &str) -> Option<&UnitDef> {
        get(&self.units, id)
    }
    pub fn sim(&self, id: &str) -> Option<&SimDef> {
        get(&self.sims, id)
    }
}
