//! Stato dell'editor di Haiku Studio: schede, selezioni, strumenti della mappa, moduli, testo,
//! annulla/ripeti. Qui non si disegna (vedi `ui.rs`): l'host traduce tastiera e mouse in
//! `key`, `mouse`, `wheel` e gestisce le `Request` (gioca, salva, esci).
//!
//! I moduli sono guidati da tabelle (`Fd`): ogni campo è una chiave della riga `.hgame` della
//! voce. Leggere = `format::entry` + estrarre la chiave; scrivere = cambiare la chiave e rifare
//! `format::merge` su una copia: il formato resta l'unica fonte di verità e ogni modifica è validata.

use crate::format;
use crate::model::*;
use crate::presets;
use crate::ui::{self, Hit, Layout};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

// ------------------------------------------------------------------ ingresso e uscita

/// Tasto già tradotto dall'host.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EdKey {
    Char(char),
    Up,
    Down,
    Left,
    Right,
    Enter,
    Backspace,
    Delete,
    Tab,
    BackTab,
    Esc,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
    Ctrl(char),
}

/// Richiesta all'host.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Request {
    /// Gioca dal cursore sulla mappa corrente (F5).
    Play(Loc),
    /// Gioca dall'inizio del gioco (F9).
    PlayStart,
    /// Salva il progetto (Ctrl+S): l'host scrive `format::write(&ed.proj)` e mette `dirty = false`.
    Save,
    Quit,
}

// ------------------------------------------------------------------ tabelle

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Mondo,
    Mappa,
    Database,
    Bibbia,
    Storia,
    Eventi,
    Preset,
    Gioca,
}

pub const TABS: [(Tab, &str); 8] = [
    (Tab::Mondo, "Mondo"),
    (Tab::Mappa, "Mappa"),
    (Tab::Database, "Database"),
    (Tab::Bibbia, "Bibbia"),
    (Tab::Storia, "Storia"),
    (Tab::Eventi, "Eventi"),
    (Tab::Preset, "Preset"),
    (Tab::Gioca, "Gioca"),
];

/// Pannello con il fuoco della tastiera.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Area {
    Side,
    Main,
    Insp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Matita,
    Rettangolo,
    Secchiello,
    Contagocce,
    Oggetti,
    /// Posa blocchi (`layers.rs`).
    Blocco,
}

/// Strumenti: nome e tasto rapido.
pub const TOOLS: [(Tool, &str, char); 6] = [
    (Tool::Matita, "Matita", 'm'),
    (Tool::Rettangolo, "Rettangolo", 'r'),
    (Tool::Secchiello, "Secchiello", 's'),
    (Tool::Contagocce, "Contagocce", 'c'),
    (Tool::Oggetti, "Oggetti", 'o'),
    (Tool::Blocco, "Blocchi", 'b'),
];

/// Oggetti da posare: nome e riga `.hgame` ({x} {y} {map} {item}). Partenza = `game.start`.
pub const OBJS: [(&str, &str); 6] = [
    ("Personaggio", "npc {x} {y} look=vecchio name=Abitante"),
    ("Porta", "door {x} {y} to={map}:1,1"),
    ("Forziere", "chest {x} {y} item={item}"),
    ("Cartello", "sign {x} {y} event=\"\""),
    ("Trigger", "trigger {x} {y} event=\"\""),
    ("Partenza", ""),
];

/// Sezioni del database: nome e tipo di voce.
/// Le prime 8 sono storiche (gli indici restano); l'ordine sullo schermo e quali mostrare
/// li decide `dbx`.
pub const SECTIONS: [(&str, &str); 17] = [
    ("Classi", "class"),
    ("Personaggi", "actor"),
    ("Oggetti", "item"),
    ("Abilità", "skill"),
    ("Nemici", "enemy"),
    ("Gruppi", "troop"),
    ("Aspetti", "look"),
    ("Gioco", "game"),
    ("Creature", "creature"),
    ("Allenatori", "trainer"),
    ("Elementi", "element"),
    ("Kart", "kart"),
    ("Piste", "track"),
    ("Coppe", "cup"),
    ("Edifici", "building"),
    ("Unità", "unit"),
    ("Scenari", "sim"),
];

/// Tipi di documento della scheda Storia.
pub const DOC_KINDS: [(&str, &str); 5] = [("lore", "Lore"), ("storia", "Storia"), ("design", "Design"), ("interfaccia", "Interfaccia"), ("note", "Note")];

/// Schede predefinite della bibbia dei personaggi.
pub const NOTE_KEYS: [&str; 9] = ["bio", "ruolo", "età", "carattere", "obiettivo", "voce", "aspetto", "segreto", "relazioni"];

/// Comandi degli eventi: parola, modello inserito, aiuto.
pub const COMMANDS: [(&str, &str, &str); 34] = [
    ("say", "say Nome \"Testo\"", "Una battuta di dialogo"),
    ("ask", "ask \"Domanda?\" \"Sì\" \"No\"", "Scelta tra risposte"),
    ("if", "if sw interruttore", "Se: sw, var, item, choice, gold, party"),
    ("else", "else", "Altrimenti"),
    ("end", "end", "Chiude un if"),
    ("set", "set interruttore on", "Accende o spegne un interruttore"),
    ("var", "var nome += 1", "Cambia una variabile (= += -=)"),
    ("give", "give pozione 1", "Dà un oggetto"),
    ("take", "take pozione 1", "Toglie un oggetto"),
    ("gold", "gold 10", "Dà (o toglie, negativo) oro"),
    ("join", "join eroe", "Un personaggio entra nel gruppo"),
    ("leave", "leave eroe", "Un personaggio lascia il gruppo"),
    ("battle", "battle slimes", "Battaglia contro un gruppo"),
    ("warp", "warp villaggio 1 1", "Porta il gruppo su una mappa"),
    ("heal", "heal", "Cura tutto il gruppo"),
    ("shop", "shop pozione etere", "Apre un negozio"),
    ("wait", "wait 30", "Aspetta (fotogrammi)"),
    ("fade", "fade out", "Dissolvenza: in o out"),
    ("shake", "shake 20", "Fa tremare lo schermo"),
    ("cam", "cam 5 5", "Sposta la camera"),
    ("view", "view mode7", "Vista: flat, mode7 o iso"),
    ("sim", "sim scenario", "Avvia uno scenario di strategia o città"),
    ("move", "move id down 2", "Muove un personaggio"),
    ("hide", "hide", "Nasconde un oggetto"),
    ("show", "show", "Mostra un oggetto"),
    ("play", "play intro", "Avvia una cutscene"),
    ("win", "win", "Vittoria: fine del gioco"),
    ("lose", "lose", "Sconfitta"),
    ("music", "music tema", "Cambia la musica (stop la ferma)"),
    ("sound", "sound ok", "Suona un effetto"),
    ("trainer", "trainer tito", "Sfida di un allenatore"),
    ("givemon", "givemon scintillo 5", "Dà una creatura (e il livello)"),
    ("box", "box", "Apre il deposito delle creature"),
    ("race", "race girasole", "Avvia una coppa di kart"),
];

/// Modelli per le voci nuove ({id}, {kind}).
const NEW: [(&str, &str, &str); 10] = [
    ("class", "classe", "class {id} \"Nuova classe\" hp=24 mp=8 atk=5 def=4 mag=3 spd=4"),
    ("actor", "pg", "actor {id} \"Nuovo personaggio\" class=guerriero look=eroe\n  bio \"\"\nend"),
    ("item", "oggetto", "item {id} \"Nuovo oggetto\" kind=heal power=20 price=10"),
    ("skill", "abilita", "skill {id} \"Nuova abilità\" kind=magic mp=4 power=12"),
    ("enemy", "nemico", "enemy {id} \"Nuovo nemico\" hp=20 atk=6 def=2 spd=3 xp=5 gold=4 look=slime"),
    ("troop", "gruppo", "troop {id} slime"),
    ("look", "aspetto", "look {id} base=eroe"),
    ("doc", "doc", "doc {id} \"Nuovo documento\" kind={kind}\nend"),
    ("event", "evento", "event {id}\n  say \"\" \"...\"\nend"),
    ("cutscene", "scena", "cutscene {id}\n  fade in\nend"),
];

/// Azione di un pulsante (mouse) o di un tasto.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    New,
    NewCut,
    Dup,
    Del,
    /// Apre la mappa scelta nella scheda Mappa.
    Open,
    /// Mappa modello (indice in `presets::MAPS`, 255 = vuota) dentro la mappa scelta.
    Tpl(u8),
    /// Voce preset della sezione del database.
    Pre(u8),
    /// Voce della scheda Preset.
    Preset(u8),
    MakeEvent,
    PickDoor,
    DelThing,
    Note(u8),
    Cmd(u8),
    Apply,
    PlayStart,
    PlayHere,
    Save,
    Grid,
    ZoomIn,
    ZoomOut,
    Tool(u8),
    Obj(u8),
    Sec(u8),
    /// Livello del pennello (0 terreno, 1 sopra) e "crea blocco dalla selezione" (`layers.rs`).
    Layer(u8),
    Grab,
    /// Apre il pannello Crea (procedure guidate e frasi in italiano).
    Crea,
    /// Apre o chiude il pannello Suoni.
    Suoni,
    /// Mostra o nasconde le sezioni del database che il gioco non usa.
    AllSec,
}

/// Riferimento a un'altra voce del progetto (per i campi a scelta).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rk {
    Map,
    Troop,
    Event,
    Cut,
    Item,
    Class,
    Look,
    /// Solo gli aspetti preset.
    Base,
    Element,
    Creature,
}

/// Tipo di campo di un modulo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K {
    Text,
    Num(i32, i32),
    /// Valori nel file e nomi mostrati.
    Enum(&'static [(&'static str, &'static str)]),
    /// Riferimento; `true` = obbligatorio (niente "nessuno").
    Ref(Rk, bool),
    Btn(Op),
    Info,
    Head,
}

/// Definizione di un campo: etichetta, chiave nella riga, tipo, valore predefinito.
/// Chiavi: `nome` (chiave=valore), `@N` (parola N), `@N*` (parole da N), `k.map|x|y` (posizione),
/// `k.N` (elemento N di una lista a virgole), `#w`/`#h` (dimensioni della mappa).
pub struct Fd {
    pub l: &'static str,
    pub k: &'static str,
    pub t: K,
    pub d: &'static str,
}

const fn f(l: &'static str, k: &'static str, t: K, d: &'static str) -> Fd {
    Fd { l, k, t, d }
}

const TX: K = K::Text;
const fn n(a: i32, b: i32) -> K {
    K::Num(a, b)
}
const NAME: Fd = f("Nome", "@2", TX, "");
const ITEM_KINDS: &[(&str, &str)] = &[("heal", "Cura PV"), ("mana", "Ricarica PM"), ("revive", "Rianima"), ("weapon", "Arma"), ("armor", "Armatura"), ("key", "Oggetto chiave")];
const SKILL_KINDS: &[(&str, &str)] = &[("physical", "Fisica"), ("magic", "Magia"), ("heal", "Cura")];
const MAP_KINDS: &[(&str, &str)] = &[("mondo", "Mondo"), ("regione", "Regione"), ("citta", "Città"), ("dungeon", "Dungeon"), ("edificio", "Edificio"), ("stanza", "Stanza")];
const VIEWS: &[(&str, &str)] = &[("flat", "Dall'alto"), ("mode7", "Mode 7 (3D)"), ("iso", "Isometrica")];
const BATTLES: &[(&str, &str)] = &[("turni", "A turni"), ("atb", "Tempo attivo")];

const CLASS_F: &[Fd] = &[
    NAME,
    f("PV", "hp", n(1, 9999), "20"),
    f("PM", "mp", n(0, 999), "0"),
    f("Attacco", "atk", n(0, 999), "5"),
    f("Difesa", "def", n(0, 999), "3"),
    f("Magia", "mag", n(0, 999), "2"),
    f("Velocità", "spd", n(0, 999), "3"),
    f("Abilità", "skills", TX, ""),
];
const ACTOR_F: &[Fd] = &[NAME, f("Classe", "class", K::Ref(Rk::Class, false), ""), f("Aspetto", "look", K::Ref(Rk::Look, false), ""), f("Livello", "lv", n(1, 99), "1")];
const ITEM_F: &[Fd] = &[
    NAME,
    f("Tipo", "kind", K::Enum(ITEM_KINDS), "heal"),
    f("Potenza", "power", n(0, 9999), "0"),
    f("Prezzo", "price", n(0, 99999), "0"),
    f("Descrizione", "desc", TX, ""),
];
const SKILL_F: &[Fd] = &[
    NAME,
    f("Tipo", "kind", K::Enum(SKILL_KINDS), "physical"),
    f("Costo PM", "mp", n(0, 999), "0"),
    f("Potenza", "power", n(0, 9999), "0"),
    f("Bersaglio", "target", K::Enum(&[("", "Uno"), ("all", "Tutti")]), ""),
];
const ENEMY_F: &[Fd] = &[
    NAME,
    f("PV", "hp", n(1, 99999), "20"),
    f("Attacco", "atk", n(0, 999), "5"),
    f("Difesa", "def", n(0, 999), "3"),
    f("Magia", "mag", n(0, 999), "2"),
    f("Velocità", "spd", n(0, 999), "3"),
    f("Esperienza", "xp", n(0, 99999), "0"),
    f("Oro", "gold", n(0, 99999), "0"),
    f("Aspetto", "look", K::Ref(Rk::Look, false), ""),
    f("Lascia", "drop", K::Ref(Rk::Item, false), ""),
    f("Abilità", "skills", TX, ""),
];
const TROOP_F: &[Fd] = &[f("Nemici", "@2*", TX, ""), f("Si può fuggire", "flee", K::Enum(&[("", "Sì"), ("no", "No")]), "")];
const LOOK_F: &[Fd] = &[f("Base", "base", K::Ref(Rk::Base, true), "eroe"), f("Colore abito", "color.0", TX, ""), f("Colore capelli", "color.1", TX, ""), f("Colore pelle", "color.2", TX, "")];
const GAME_F: &[Fd] = &[
    f("Titolo", "@1", TX, ""),
    f("Mappa iniziale", "start.map", K::Ref(Rk::Map, true), ""),
    f("Inizio X", "start.x", n(0, 1023), "0"),
    f("Inizio Y", "start.y", n(0, 1023), "0"),
    f("Battaglia", "battle", K::Enum(BATTLES), "turni"),
    f("Stile grafico", "style", K::Enum(crate::style::NAMES), "vettoriale"),
    f("Oro iniziale", "gold", n(0, 999999), "0"),
    f("Gruppo", "party", TX, ""),
    f("Cutscene iniziale", "intro", K::Ref(Rk::Cut, false), ""),
];
const MAP_F: &[Fd] = &[
    NAME,
    f("Tipo", "kind", K::Enum(MAP_KINDS), "citta"),
    f("Dentro a", "parent", K::Ref(Rk::Map, false), ""),
    f("Vista", "view", K::Enum(VIEWS), "flat"),
    f("Larghezza", "#w", n(1, 1024), ""),
    f("Altezza", "#h", n(1, 1024), ""),
    f("Incontri", "troop", K::Ref(Rk::Troop, false), ""),
    f("Frequenza", "rate", n(0, 255), "0"),
    f("All'ingresso", "enter", K::Ref(Rk::Event, false), ""),
];
const DOC_F: &[Fd] = &[f("Titolo", "@2", TX, ""), f("Tipo", "kind", K::Enum(&DOC_KINDS), "note")];
const NPC_F: &[Fd] = &[
    f("Nome", "name", TX, ""),
    f("Aspetto", "look", K::Ref(Rk::Look, false), ""),
    f("Evento", "event", K::Ref(Rk::Event, false), ""),
    f("Id", "id", TX, ""),
    f("Se interruttore", "if", TX, ""),
    f("Tranne se", "unless", TX, ""),
];
const DOOR_F: &[Fd] = &[f("Verso", "to.map", K::Ref(Rk::Map, true), ""), f("Arrivo X", "to.x", n(0, 1023), "0"), f("Arrivo Y", "to.y", n(0, 1023), "0")];
const CHEST_F: &[Fd] = &[f("Oggetto", "item", K::Ref(Rk::Item, true), ""), f("Quantità", "n", n(1, 999), "1")];
const EV_F: &[Fd] = &[f("Evento", "event", K::Ref(Rk::Event, true), ""), f("Id", "id", TX, "")];
const XY_F: &[Fd] = &[f("X", "@1", n(0, 1023), "0"), f("Y", "@2", n(0, 1023), "0")];

fn spec(kind: &str) -> &'static [Fd] {
    match kind {
        "class" => CLASS_F,
        "actor" => ACTOR_F,
        "item" => ITEM_F,
        "skill" => SKILL_F,
        "enemy" => ENEMY_F,
        "troop" => TROOP_F,
        "look" => LOOK_F,
        "game" => GAME_F,
        "map" => MAP_F,
        k => crate::dbx::spec(k).unwrap_or(DOC_F),
    }
}

/// Tabella e nome di un oggetto posato.
fn thing_spec(k: &ThingKind) -> (&'static [Fd], &'static str) {
    match k {
        ThingKind::Npc { .. } => (NPC_F, "Personaggio"),
        ThingKind::Door { .. } => (DOOR_F, "Porta"),
        ThingKind::Chest { .. } => (CHEST_F, "Forziere"),
        ThingKind::Sign { .. } => (EV_F, "Cartello"),
        ThingKind::Trigger { .. } => (EV_F, "Trigger"),
    }
}

/// Un campo pronto da mostrare: valore attuale e indirizzo (riga della voce, chiave).
#[derive(Clone, PartialEq, Debug)]
pub struct Field {
    pub label: String,
    pub t: K,
    pub v: String,
    pub line: usize,
    pub key: &'static str,
}

impl Field {
    fn new(label: &str, t: K, v: &str) -> Field {
        Field { label: label.into(), t, v: v.into(), line: 0, key: "" }
    }
    /// Si può scegliere con la tastiera.
    pub fn active(&self) -> bool {
        !matches!(self.t, K::Info | K::Head)
    }
}

/// Riga della barra laterale: `val` = valore di selezione (None = intestazione).
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub label: String,
    pub note: String,
    pub depth: u8,
    pub val: Option<usize>,
    /// Simbolo di tile da mostrare come campione (0 = nessuno).
    pub swatch: u8,
}

fn row(label: &str, note: &str, depth: u8, val: Option<usize>) -> Row {
    Row { label: label.into(), note: note.into(), depth, val, swatch: 0 }
}

/// Voci della scheda Preset: nome e descrizione (le mappe stanno in mezzo).
pub fn preset_names() -> Vec<(String, String)> {
    let mut v = vec![("Database completo".to_string(), "Classi, abilità, oggetti, nemici e gruppi pronti. Le voci con lo stesso id vengono sostituite.".to_string())];
    for (n, _) in presets::MAPS {
        v.push((format!("Mappa: {}", cap(n)), format!("Aggiunge la mappa modello «{n}» come nuova mappa.")));
    }
    v.push(("Nuovo gioco".into(), "Sostituisce il progetto con un gioco minimo: villaggio, casa, un eroe. Si può annullare.".into()));
    v.push(("Strategia e città".into(), "Edifici e unità pronti per gli scenari (comando sim): municipio, case, campi, caserma, torri, zone, strade.".into()));
    v
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

// ------------------------------------------------------------------ testo

/// Editor di testo (più righe o una sola): cursore in caratteri, scorrimento per righe.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct TextEd {
    pub lines: Vec<String>,
    pub row: usize,
    pub col: usize,
    /// Prima riga visibile.
    pub top: usize,
    pub changed: bool,
    pub multi: bool,
    /// Codice degli eventi: rientro automatico dopo `if`/`else`, nessun a capo automatico.
    pub code: bool,
}

/// Esito di un tasto nell'editor di testo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Te {
    Done,
    /// Invio in una riga singola: conferma.
    Enter,
    /// Tasto non gestito.
    No,
}

fn byte_at(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map(|(i, _)| i).unwrap_or(s.len())
}

impl TextEd {
    pub fn new(text: &str, multi: bool, code: bool) -> TextEd {
        let lines: Vec<String> = if multi { text.split('\n').map(String::from).collect() } else { vec![text.replace('\n', " ")] };
        let col = if multi { 0 } else { lines[0].chars().count() };
        TextEd { lines, row: 0, col, top: 0, changed: false, multi, code }
    }
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
    pub fn len(&self, r: usize) -> usize {
        self.lines.get(r).map(|l| l.chars().count()).unwrap_or(0)
    }
    fn insert(&mut self, s: &str) {
        let b = byte_at(&self.lines[self.row], self.col);
        self.lines[self.row].insert_str(b, s);
        self.col += s.chars().count();
        self.changed = true;
    }
    /// Inserisce una riga dopo quella del cursore, con il suo rientro.
    pub fn insert_line(&mut self, s: &str) {
        let cur = self.lines.get(self.row).map(|l| l.as_str()).unwrap_or("");
        let ind = indent(cur, self.code);
        let line = format!("{}{s}", " ".repeat(ind));
        let at = if self.lines.len() == 1 && self.lines[0].trim().is_empty() { 0 } else { self.row + 1 };
        if at == 0 {
            self.lines[0] = line;
        } else {
            self.lines.insert(at, line);
        }
        self.row = at;
        self.col = self.len(at);
        self.changed = true;
    }
    pub fn click(&mut self, row: usize, col: usize) {
        self.row = row.min(self.lines.len() - 1);
        self.col = col.min(self.len(self.row));
    }
    /// Applica un tasto; `page` = righe per PagSu/PagGiù.
    pub fn key(&mut self, k: EdKey, page: usize) -> Te {
        let n = self.len(self.row);
        self.col = self.col.min(n);
        let last = self.lines.len() - 1;
        match k {
            EdKey::Char(c) if !c.is_control() => {
                let mut b = [0u8; 4];
                self.insert(c.encode_utf8(&mut b));
            }
            EdKey::Tab if self.multi => self.insert("  "),
            EdKey::Enter if self.multi => {
                let b = byte_at(&self.lines[self.row], self.col);
                let rest = self.lines[self.row].split_off(b);
                let ind = indent(&self.lines[self.row], self.code);
                self.lines.insert(self.row + 1, format!("{}{}", " ".repeat(ind), rest.trim_start()));
                self.row += 1;
                self.col = ind;
                self.changed = true;
            }
            EdKey::Enter => return Te::Enter,
            EdKey::Backspace if self.col > 0 => {
                let b = byte_at(&self.lines[self.row], self.col - 1);
                self.lines[self.row].remove(b);
                self.col -= 1;
                self.changed = true;
            }
            EdKey::Backspace if self.row > 0 => {
                let l = self.lines.remove(self.row);
                self.row -= 1;
                self.col = self.len(self.row);
                self.lines[self.row].push_str(&l);
                self.changed = true;
            }
            EdKey::Delete if self.col < n => {
                let b = byte_at(&self.lines[self.row], self.col);
                self.lines[self.row].remove(b);
                self.changed = true;
            }
            EdKey::Delete if self.row < last => {
                let l = self.lines.remove(self.row + 1);
                self.lines[self.row].push_str(&l);
                self.changed = true;
            }
            EdKey::Backspace | EdKey::Delete => {}
            EdKey::Left if self.col > 0 => self.col -= 1,
            EdKey::Left if self.row > 0 => {
                self.row -= 1;
                self.col = self.len(self.row);
            }
            EdKey::Right if self.col < n => self.col += 1,
            EdKey::Right if self.row < last => {
                self.row += 1;
                self.col = 0;
            }
            EdKey::Left | EdKey::Right => {}
            EdKey::Up if self.multi => self.row = self.row.saturating_sub(1),
            EdKey::Down if self.multi => self.row = (self.row + 1).min(last),
            EdKey::PageUp if self.multi => self.row = self.row.saturating_sub(page.max(1)),
            EdKey::PageDown if self.multi => self.row = (self.row + page.max(1)).min(last),
            EdKey::Home => self.col = 0,
            EdKey::End => self.col = n,
            _ => return Te::No,
        }
        self.col = self.col.min(self.len(self.row));
        Te::Done
    }
}

/// Rientro della riga seguente: lo stesso, +2 dopo `if`/`else` nel codice.
fn indent(line: &str, code: bool) -> usize {
    let ind = line.chars().take_while(|c| *c == ' ').count();
    let t = line.trim();
    ind + if code && (t.starts_with("if ") || t == "else") { 2 } else { 0 }
}

// ------------------------------------------------------------------ righe .hgame

/// Parole di una riga come in `format` (virgolette, `\"`, `#` commento).
fn words(line: &str) -> Vec<String> {
    let (mut out, mut cur) = (Vec::new(), String::new());
    let (mut quoted, mut any, mut esc) = (false, false, false);
    for c in line.chars() {
        if quoted {
            if esc {
                cur.push(if c == 'n' { '\n' } else { c });
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                quoted = false;
            } else {
                cur.push(c);
            }
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                any = true;
            }
            '#' if !any => break,
            c if c.is_whitespace() => {
                if any {
                    out.push(core::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// Una riga `.hgame` scomposta: rientro, parole posizionali, coppie chiave=valore.
struct Toks {
    ind: String,
    pos: Vec<String>,
    kv: Vec<(String, String)>,
}

impl Toks {
    fn parse(line: &str) -> Toks {
        let ind: String = line.chars().take_while(|c| c.is_whitespace()).collect();
        let (mut pos, mut kv) = (Vec::new(), Vec::new());
        for s in words(line) {
            match s.find('=') {
                Some(i) if i > 0 && s[..i].chars().all(|c| c.is_alphanumeric() || c == '_') => kv.push((s[..i].to_string(), s[i + 1..].to_string())),
                _ => pos.push(s),
            }
        }
        // `door x y -> mappa:x,y` diventa `door x y to=mappa:x,y`.
        if pos.len() >= 5 && pos[3] == "->" {
            let to = pos.remove(4);
            pos.remove(3);
            kv.push(("to".into(), to));
        }
        Toks { ind, pos, kv }
    }
    fn kv(&self, k: &str) -> Option<&str> {
        self.kv.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    fn set_kv(&mut self, k: &str, v: String) {
        match self.kv.iter().position(|(a, _)| a == k) {
            Some(i) if v.is_empty() => {
                self.kv.remove(i);
            }
            Some(i) => self.kv[i].1 = v,
            None if v.is_empty() => {}
            None => self.kv.push((k.into(), v)),
        }
    }
    fn get(&self, key: &str, d: &str) -> String {
        if let Some(n) = key.strip_prefix('@') {
            if let Some(n) = n.strip_suffix('*') {
                let i: usize = n.parse().unwrap_or(0);
                return self.pos.get(i..).map(|s| s.join(" ")).unwrap_or_default();
            }
            return self.pos.get(n.parse::<usize>().unwrap_or(0)).cloned().unwrap_or_else(|| d.into());
        }
        if let Some((k, sub)) = key.split_once('.') {
            let v = self.kv(k).unwrap_or("");
            return match sub {
                "map" | "x" | "y" => loc_part(v, sub).into(),
                i => {
                    let c = v.split(',').nth(i.parse().unwrap_or(0)).unwrap_or("");
                    if c.trim_start_matches('#').trim_start_matches('0').is_empty() { String::new() } else { c.into() }
                }
            };
        }
        self.kv(key).map(String::from).unwrap_or_else(|| d.into())
    }
    fn set(&mut self, key: &str, v: &str) {
        if let Some(n) = key.strip_prefix('@') {
            let star = n.ends_with('*');
            let i: usize = n.trim_end_matches('*').parse().unwrap_or(0);
            while self.pos.len() < i + 1 {
                self.pos.push(String::new());
            }
            if star {
                self.pos.truncate(i);
                self.pos.extend(v.split([' ', ',']).filter(|s| !s.is_empty()).map(String::from));
            } else {
                self.pos[i] = v.into();
            }
        } else if let Some((k, sub)) = key.split_once('.') {
            let old = self.kv(k).unwrap_or("").to_string();
            let nv = match sub {
                "map" | "x" | "y" => {
                    let mut p = ["map", "x", "y"].map(|s| String::from(loc_part(&old, s)));
                    p[["map", "x", "y"].iter().position(|s| *s == sub).unwrap_or(0)] = v.into();
                    for z in &mut p[1..] {
                        if z.is_empty() {
                            *z = "0".into();
                        }
                    }
                    format!("{}:{},{}", p[0], p[1], p[2])
                }
                i => {
                    let i: usize = i.parse().unwrap_or(0);
                    let mut c: Vec<String> = old.split(',').filter(|s| !s.is_empty()).map(String::from).collect();
                    while c.len() <= i {
                        c.push("0".into());
                    }
                    c[i] = if v.is_empty() { "0".into() } else { v.into() };
                    while c.last().map(|s| s == "0") == Some(true) {
                        c.pop();
                    }
                    c.join(",")
                }
            };
            self.set_kv(k, nv);
        } else {
            self.set_kv(key, v.into());
        }
    }
    fn line(&self) -> String {
        let mut o = self.ind.clone();
        for (i, p) in self.pos.iter().enumerate() {
            if i > 0 {
                o.push(' ');
            }
            o.push_str(&word(p));
        }
        for (k, v) in &self.kv {
            o.push(' ');
            o.push_str(k);
            o.push('=');
            o.push_str(&word(v));
        }
        o
    }
}

/// Parte di una posizione `mappa:x,y`.
fn loc_part<'a>(v: &'a str, part: &str) -> &'a str {
    let (m, xy) = v.split_once(':').unwrap_or((v, ""));
    let (x, y) = xy.split_once(',').unwrap_or((xy, ""));
    match part {
        "map" => m,
        "x" => x,
        _ => y,
    }
}

/// Parola semplice o tra virgolette.
fn word(s: &str) -> String {
    if !s.is_empty() && !s.starts_with('#') && s.chars().all(|c| c.is_alphanumeric() || "_-.:,#+".contains(c)) {
        s.into()
    } else {
        format::q(s)
    }
}

/// Testo della voce con la chiave `key` della riga `line` cambiata.
fn set_line(text: &str, line: usize, key: &str, v: &str) -> String {
    let mut o = String::with_capacity(text.len() + v.len());
    for (i, l) in text.lines().enumerate() {
        if i == line {
            let mut t = Toks::parse(l);
            t.set(key, v);
            o.push_str(&t.line());
        } else {
            o.push_str(l);
        }
        o.push('\n');
    }
    o
}

/// Identificatori e nomi delle voci di un tipo.
pub fn ids(p: &Project, kind: &str) -> Vec<(String, String)> {
    macro_rules! ls {
        ($v:expr, $b:ident) => {
            $v.iter().map(|e| (e.id.clone(), e.$b.clone())).collect()
        };
    }
    match kind {
        "class" => ls!(p.classes, name),
        "actor" => ls!(p.actors, name),
        "item" => ls!(p.items, name),
        "skill" => ls!(p.skills, name),
        "enemy" => ls!(p.enemies, name),
        "troop" => p.troops.iter().map(|t| (t.id.clone(), t.enemies.join(", "))).collect(),
        "look" => ls!(p.looks, base),
        "doc" => ls!(p.docs, title),
        "map" => ls!(p.maps, name),
        "event" => ls!(p.events, id),
        "cutscene" => ls!(p.cutscenes, id),
        "game" => vec![(String::new(), p.game.title.clone())],
        k => crate::dbx::ids(p, k),
    }
}

/// Valori possibili di un campo a riferimento.
pub fn ref_opts(p: &Project, r: Rk) -> Vec<String> {
    let k = match r {
        Rk::Map => "map",
        Rk::Troop => "troop",
        Rk::Event => "event",
        Rk::Cut => "cutscene",
        Rk::Item => "item",
        Rk::Class => "class",
        Rk::Look | Rk::Base => "look",
        Rk::Element => "element",
        Rk::Creature => "creature",
    };
    let mut v: Vec<String> = Vec::new();
    if matches!(r, Rk::Look | Rk::Base) {
        v.extend(presets::LOOKS.iter().map(|l| l.id.to_string()));
    }
    if r != Rk::Base {
        v.extend(ids(p, k).into_iter().map(|(i, _)| i));
    }
    v
}

/// Identificatore libero: `base`, `base2`, `base3`...
fn fresh(p: &Project, kind: &str, base: &str) -> String {
    let have = ids(p, kind);
    let free = |s: &str| !have.iter().any(|(i, _)| i == s);
    let mut base: String = base.chars().filter(|c| c.is_alphanumeric() || *c == '_').flat_map(|c| c.to_lowercase()).collect();
    if base.is_empty() {
        base = "voce".into();
    }
    if free(&base) {
        return base;
    }
    (2..).map(|i| format!("{base}{i}")).find(|s| free(s)).unwrap_or(base)
}

/// Il livello sotto `k` nella gerarchia del mondo.
fn child_kind(k: MapKind) -> &'static str {
    match k {
        MapKind::Mondo => "regione",
        MapKind::Regione => "citta",
        MapKind::Citta | MapKind::Dungeon => "edificio",
        _ => "stanza",
    }
}

/// Riempimento a secchiello (4 vicini). Ritorna `false` se non cambia nulla.
pub fn flood(m: &mut Map, x: i32, y: i32, ch: u8) -> bool {
    let Some(from) = m.tile(x, y) else { return false };
    if from == ch {
        return false;
    }
    let mut st = vec![(x, y)];
    while let Some((x, y)) = st.pop() {
        if m.tile(x, y) == Some(from) {
            m.set(x, y, ch);
            st.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
    }
    true
}

// ------------------------------------------------------------------ editor

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Drag {
    None,
    /// Pennellata (true = già salvata per l'annulla).
    Paint(bool),
    Rect,
    /// Sposta l'oggetto (indice, già salvato).
    Move(usize, bool),
    Pan,
}

/// Lo stato completo dell'editor.
pub struct Editor {
    pub proj: Project,
    /// Buffer dell'anteprima dello stile grafico (scheda Database, voce Gioco).
    pub style_shot: core::cell::RefCell<crate::style::Screen>,
    pub dirty: bool,
    /// Passi di annulla tenuti (ognuno è una copia del progetto): 32 sull'host, meno nel kernel.
    pub undo_max: usize,
    pub tab: Tab,
    pub area: Area,
    pub w: i32,
    pub h: i32,
    /// Mappa corrente (indice in `proj.maps`).
    pub map: usize,
    /// Sezione del database e voce scelta per sezione.
    pub sec: usize,
    pub dbsel: [usize; 17],
    /// Mostra anche le sezioni del database che il gioco non usa.
    pub all_sec: bool,
    pub actor: usize,
    pub doc: usize,
    /// Evento scelto: prima gli eventi, poi le cutscene.
    pub ev: usize,
    /// Elemento scelto tra modelli, preset o pulsanti dell'area centrale.
    pub chip: usize,
    pub side_top: usize,
    /// Campo del modulo con il fuoco, prima riga visibile, campo in modifica.
    pub field: usize,
    pub form_top: usize,
    pub edit: Option<TextEd>,
    pub tool: Tool,
    pub brush: u8,
    /// Livello del pennello e blocco scelto.
    pub tiles: crate::layers::Brush,
    pub obj: u8,
    /// Cursore sulla mappa (celle) e camera (in 1/16 di cella), zoom in quarti.
    pub cur: (i32, i32),
    pub cam: (i32, i32),
    pub zoom: i32,
    pub grid: bool,
    /// Anteprima isometrica della tela (tasto I).
    pub iso: bool,
    pub thing: Option<usize>,
    /// Scelta dell'arrivo di una porta: oggetto, cursore e camera da ripristinare.
    pub pick: Option<(usize, (i32, i32), (i32, i32))>,
    pub anchor: Option<(i32, i32)>,
    /// Testo di Storia/Eventi e voce a cui appartiene (`doc`, `event`, `cutscene`).
    pub text: TextEd,
    pub text_of: (&'static str, String),
    /// Errore dell'ultimo "applica": riga del testo e messaggio.
    pub err: Option<(usize, String)>,
    pub status: String,
    pub status_err: bool,
    /// Problemi trovati dal controllo del gioco (li riempie l'host).
    pub issues: Vec<String>,
    /// Ultima posizione del mouse.
    pub mx: i32,
    pub my: i32,
    undo: Vec<Project>,
    redo: Vec<Project>,
    drag: Drag,
    down: bool,
    /// Pannello Crea (vedi `assist.rs`).
    pub assist: crate::assist::Assist,
    /// Database preset e mappe modello già letti.
    pub db: Project,
    pub tpl: Vec<Map>,
    /// Pannello Suoni aperto (F10 / Ctrl+U), vedi `sounds.rs`.
    pub snd: Option<crate::sounds::Panel>,
    /// Richiesta d'ascolto per l'host (`synth::Audio::listen`), da prendere con `take`.
    pub listen: Option<crate::synth::Listen>,
}

impl Editor {
    pub fn new(proj: Project) -> Editor {
        let mut db = format::parse(presets::DATABASE).unwrap_or_default();
        let _ = format::merge(&mut db, &crate::dbx::presets_src());
        let tpl = presets::MAPS
            .iter()
            .filter_map(|(n, _)| format::parse(&presets::map_template(n, n)?).ok()?.maps.pop())
            .collect();
        let mut e = Editor {
            proj,
            style_shot: Default::default(),
            dirty: false,
            tab: Tab::Mappa,
            area: Area::Main,
            w: 1280,
            h: 800,
            map: 0,
            sec: 0,
            dbsel: [0; 17],
            all_sec: false,
            actor: 0,
            doc: 0,
            ev: 0,
            chip: 0,
            side_top: 0,
            field: 0,
            form_top: 0,
            edit: None,
            tool: Tool::Matita,
            brush: b'.',
            tiles: Default::default(),
            obj: 0,
            cur: (0, 0),
            cam: (0, 0),
            zoom: 4,
            grid: true,
            iso: false,
            thing: None,
            pick: None,
            anchor: None,
            text: TextEd::new("", true, false),
            text_of: ("", String::new()),
            err: None,
            status: String::new(),
            status_err: false,
            issues: Vec::new(),
            mx: -1,
            my: -1,
            undo: Vec::new(),
            undo_max: 32,
            redo: Vec::new(),
            drag: Drag::None,
            down: false,
            assist: Default::default(),
            db,
            tpl,
            snd: None,
            listen: None,
        };
        let start = find(&e.proj.maps, &e.proj.game.start.map).unwrap_or(0);
        e.open_map(start);
        e.sec = crate::dbx::visible(&e)[0];
        e
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        let old = (self.w, self.h);
        self.w = w.max(320);
        self.h = h.max(200);
        if old != (self.w, self.h) {
            self.fit();
        }
        self.follow_side();
    }

    pub fn layout(&self) -> Layout {
        ui::layout(self.w, self.h, self.area)
    }

    fn say(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.status_err = false;
    }
    fn fail(&mut self, s: impl Into<String>) {
        self.status = s.into();
        self.status_err = true;
    }

    // -------------------------------------------------------------- annulla

    /// Salva lo stato prima di una modifica.
    pub(crate) fn snap(&mut self) {
        self.undo.push(self.proj.clone());
        if self.undo.len() > self.undo_max.max(1) {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    pub fn undo(&mut self) {
        self.commit();
        if let Some(p) = self.undo.pop() {
            self.redo.push(core::mem::replace(&mut self.proj, p));
            self.after_history("Annullato");
        }
    }

    pub fn redo(&mut self) {
        self.commit();
        if let Some(p) = self.redo.pop() {
            self.undo.push(core::mem::replace(&mut self.proj, p));
            self.after_history("Ripristinato");
        }
    }

    /// Sostituisce il progetto (pannello Crea): annullabile con Ctrl+Z.
    pub fn replace_proj(&mut self, p: Project, msg: &str) {
        self.commit();
        self.snap();
        self.proj = p;
        self.after_history(msg);
    }

    fn after_history(&mut self, msg: &str) {
        self.dirty = true;
        self.edit = None;
        self.err = None;
        self.map = self.map.min(self.proj.maps.len().saturating_sub(1));
        self.thing = self.thing.filter(|&t| t < self.cur_map().map(|m| m.things.len()).unwrap_or(0));
        self.text_of = ("", String::new());
        self.load_text();
        self.say(msg);
    }

    /// Applica `src` (testo `.hgame`) a una copia del progetto; `fix` ritocca la copia.
    /// Errore = progetto invariato e messaggio in rosso.
    fn merge_with(&mut self, src: &str, fix: impl FnOnce(&mut Project)) -> bool {
        let mut p = self.proj.clone();
        match format::merge(&mut p, src) {
            Ok(()) => {
                fix(&mut p);
                self.snap();
                self.proj = p;
                true
            }
            Err(e) => {
                self.fail(format!("Riga {}: {}", e.line, e.msg));
                false
            }
        }
    }

    fn merge(&mut self, src: &str) -> bool {
        self.merge_with(src, |_| {})
    }

    // -------------------------------------------------------------- mappa

    pub fn cur_map(&self) -> Option<&Map> {
        self.proj.maps.get(self.map)
    }

    /// Mappa mostrata sulla tela: quella corrente o l'arrivo della porta che si sta scegliendo.
    pub fn shown_map(&self) -> usize {
        if let Some((t, _, _)) = self.pick {
            if let Some(ThingKind::Door { to }) = self.cur_map().and_then(|m| m.things.get(t)).map(|t| &t.kind) {
                if let Some(i) = find(&self.proj.maps, &to.map) {
                    return i;
                }
            }
        }
        self.map
    }

    /// Lato di una cella in pixel.
    pub fn cell(&self, l: &Layout) -> i32 {
        (l.u * 2 * self.zoom / 4).max(4)
    }

    /// Origine della mappa sullo schermo e lato della cella (uguale per disegno e mouse).
    pub fn origin(&self, l: &Layout) -> (i32, i32, i32) {
        let cs = self.cell(l);
        (l.main.x - (self.cam.0 * cs).div_euclid(16), l.main.y - (self.cam.1 * cs).div_euclid(16), cs)
    }

    pub fn cell_at(&self, x: i32, y: i32) -> (i32, i32) {
        let (ox, oy, cs) = self.origin(&self.layout());
        ((x - ox).div_euclid(cs), (y - oy).div_euclid(cs))
    }

    /// Apre la mappa `i` con il cursore sulla partenza (se è lì) o al centro.
    pub fn open_map(&mut self, i: usize) {
        self.map = i.min(self.proj.maps.len().saturating_sub(1));
        self.thing = None;
        self.pick = None;
        self.anchor = None;
        if let Some(m) = self.cur_map() {
            let s = &self.proj.game.start;
            self.cur = if s.map == m.id { (s.x as i32, s.y as i32) } else { (m.w as i32 / 2, m.h as i32 / 2) };
        }
        self.fit();
    }

    /// Zoom che fa stare la mappa nella tela (dal 100% al 300%), poi centra.
    pub fn fit(&mut self) {
        let l = self.layout();
        if let Some(m) = self.proj.maps.get(self.shown_map()) {
            let c = (l.main.w * 9 / 10 / m.w.max(1) as i32).min(l.main.h * 9 / 10 / m.h.max(1) as i32);
            self.zoom = (c * 2 / l.u.max(1)).clamp(4, 12);
        }
        self.center();
    }

    /// Centra la camera sulla mappa mostrata.
    pub fn center(&mut self) {
        let l = self.layout();
        let cs = self.cell(&l);
        if let Some(m) = self.proj.maps.get(self.shown_map()) {
            self.cam = (m.w as i32 * 8 - l.main.w * 8 / cs, m.h as i32 * 8 - l.main.h * 8 / cs);
        }
    }

    /// Sposta la camera perché il cursore resti visibile.
    fn follow_cur(&mut self) {
        let l = self.layout();
        let cs = self.cell(&l);
        let (vw, vh) = (l.main.w * 16 / cs, l.main.h * 16 / cs);
        let (cx, cy) = (self.cur.0 * 16, self.cur.1 * 16);
        let m = 16;
        if cx < self.cam.0 + m {
            self.cam.0 = cx - m;
        } else if cx + 16 > self.cam.0 + vw - m {
            self.cam.0 = cx + 16 - vw + m;
        }
        if cy < self.cam.1 + m {
            self.cam.1 = cy - m;
        } else if cy + 16 > self.cam.1 + vh - m {
            self.cam.1 = cy + 16 - vh + m;
        }
    }

    fn set_zoom(&mut self, z: i32) {
        let l = self.layout();
        let (cs0, z) = (self.cell(&l), z.clamp(2, 16));
        // Tiene fermo il centro della tela.
        let (mx, my) = (self.cam.0 + l.main.w * 8 / cs0, self.cam.1 + l.main.h * 8 / cs0);
        self.zoom = z;
        let cs = self.cell(&l);
        self.cam = (mx - l.main.w * 8 / cs, my - l.main.h * 8 / cs);
    }

    /// Tavolozza: tile preset, poi quelle del progetto.
    pub fn palette(&self) -> Vec<u8> {
        let mut v: Vec<u8> = presets::TILES.iter().map(|t| t.ch).collect();
        if self.tiles.layer == crate::layers::Layer::Sopra {
            v.insert(0, b' ');
        }
        v.extend(self.proj.tiles.iter().map(|t| t.ch).filter(|c| !presets::TILES.iter().any(|t| t.ch == *c)));
        v
    }

    /// Nome di una tile (del progetto o preset).
    pub fn tile_name(&self, ch: u8) -> String {
        let (art, _, _) = self.proj.tile_def(ch);
        presets::tile_art(art).map(|t| t.name.to_string()).unwrap_or_else(|| cap(art))
    }

    /// Usa lo strumento sulla cella; `first` = inizio di una pennellata.
    fn apply_tool(&mut self, x: i32, y: i32, first: bool) {
        let i = self.map;
        let l = self.tiles.layer;
        let Some(cur) = self.proj.maps.get(i).and_then(|m| crate::layers::get(m, l, x, y)) else { return };
        match self.tool {
            Tool::Matita => {
                if cur != self.brush {
                    if let Drag::Paint(false) = self.drag {
                        self.snap();
                        self.drag = Drag::Paint(true);
                    } else if first {
                        self.snap();
                    }
                    crate::layers::set(&mut self.proj.maps[i], l, x, y, self.brush);
                    self.dirty = true;
                }
            }
            Tool::Secchiello => {
                if cur != self.brush {
                    self.snap();
                    crate::layers::flood(&mut self.proj.maps[i], l, x, y, self.brush);
                }
            }
            Tool::Contagocce => {
                self.brush = cur;
                self.tool = Tool::Matita;
                let n = self.tile_name(cur);
                self.say(format!("Pennello: {n}"));
            }
            Tool::Rettangolo => match self.anchor.take() {
                None => self.anchor = Some((x, y)),
                Some(a) => self.fill_rect(a, (x, y)),
            },
            Tool::Oggetti => self.obj_at(x, y),
            Tool::Blocco if self.tiles.grab => match self.anchor.take() {
                None => self.anchor = Some((x, y)),
                Some(a) => self.fill_rect(a, (x, y)),
            },
            Tool::Blocco => crate::layers::stamp(self, x, y),
        }
    }

    fn fill_rect(&mut self, a: (i32, i32), b: (i32, i32)) {
        if self.tool == Tool::Blocco {
            return crate::layers::grab(self, a, b);
        }
        self.snap();
        let (m, l) = (&mut self.proj.maps[self.map], self.tiles.layer);
        for y in a.1.min(b.1)..=a.1.max(b.1) {
            for x in a.0.min(b.0)..=a.0.max(b.0) {
                crate::layers::set(m, l, x, y, self.brush);
            }
        }
    }

    /// Strumento Oggetti: sceglie l'arrivo di una porta, seleziona un oggetto o ne posa uno nuovo.
    fn obj_at(&mut self, x: i32, y: i32) {
        if let Some((t, c, cam)) = self.pick {
            if self.proj.maps.get(self.shown_map()).and_then(|m| m.tile(x, y)).is_none() {
                return;
            }
            self.snap();
            if let Some(ThingKind::Door { to }) = self.proj.maps[self.map].things.get_mut(t).map(|t| &mut t.kind) {
                to.x = x as u16;
                to.y = y as u16;
            }
            self.pick = None;
            self.cur = c;
            self.cam = cam;
            self.say("Arrivo della porta impostato");
            return;
        }
        let Some(m) = self.cur_map() else { return };
        if let Some(t) = m.thing_at(x as u16, y as u16) {
            self.thing = Some(t);
            self.field = 0;
            return;
        }
        self.place(x, y);
    }

    /// Posa un oggetto del tipo scelto (`self.obj`).
    fn place(&mut self, x: i32, y: i32) {
        let Some(m) = self.cur_map() else { return };
        let mid = m.id.clone();
        let (_, tpl) = OBJS[self.obj as usize % OBJS.len()];
        if tpl.is_empty() {
            self.snap();
            self.proj.game.start = Loc { map: mid, x: x as u16, y: y as u16 };
            self.say("Punto di partenza impostato");
            return;
        }
        let other = self.proj.maps.iter().find(|o| o.id != mid).map(|o| o.id.clone()).unwrap_or_else(|| mid.clone());
        let item = self.proj.items.first().map(|i| i.id.clone()).unwrap_or_else(|| "pozione".into());
        let line = tpl.replace("{x}", &x.to_string()).replace("{y}", &y.to_string()).replace("{map}", &other).replace("{item}", &item);
        let Some(text) = format::entry(&self.proj, "map", &mid) else { return };
        let src = format!("{}  {line}\nend\n", text.trim_end().strip_suffix("end").unwrap_or(&text));
        if self.merge(&src) {
            self.thing = self.cur_map().map(|m| m.things.len() - 1);
            self.field = 0;
            self.area = Area::Main;
            self.say(format!("{} posato: modificalo a destra", OBJS[self.obj as usize].0));
        }
    }

    fn del_thing(&mut self) {
        let Some(t) = self.thing.or_else(|| self.cur_map()?.thing_at(self.cur.0 as u16, self.cur.1 as u16)) else { return };
        if t < self.cur_map().map(|m| m.things.len()).unwrap_or(0) {
            self.snap();
            self.proj.maps[self.map].things.remove(t);
            self.thing = None;
            self.say("Oggetto eliminato");
        }
    }

    /// Luogo da cui giocare (F5): cursore sulla mappa corrente.
    pub fn here(&self) -> Loc {
        match self.cur_map() {
            Some(m) => Loc { map: m.id.clone(), x: self.cur.0.clamp(0, m.w as i32 - 1) as u16, y: self.cur.1.clamp(0, m.h as i32 - 1) as u16 },
            None => self.proj.game.start.clone(),
        }
    }

    // -------------------------------------------------------------- barra laterale

    /// Righe della barra laterale della scheda corrente.
    pub fn side_rows(&self) -> Vec<Row> {
        let p = &self.proj;
        match self.tab {
            Tab::Mondo => {
                let mut v = Vec::new();
                let mut seen = vec![false; p.maps.len()];
                // Visita in profondità a partire dalle radici; i cicli si fermano su `seen`.
                let mut st: Vec<(usize, u8)> = (0..p.maps.len()).rev().filter(|&i| p.map(&p.maps[i].parent).is_none()).map(|i| (i, 0)).collect();
                loop {
                    while let Some((i, d)) = st.pop() {
                        if core::mem::replace(&mut seen[i], true) {
                            continue;
                        }
                        let m = &p.maps[i];
                        v.push(row(&m.name, MAP_KINDS[m.kind as usize].1, d, Some(i)));
                        st.extend((0..p.maps.len()).rev().filter(|&j| j != i && p.maps[j].parent == m.id).map(|j| (j, d.saturating_add(1).min(8))));
                    }
                    match seen.iter().position(|s| !s) {
                        Some(i) => st.push((i, 0)),
                        None => break,
                    }
                }
                v
            }
            Tab::Mappa if self.tool == Tool::Blocco => crate::layers::rows(self),
            Tab::Mappa => self
                .palette()
                .iter()
                .enumerate()
                .map(|(i, &ch)| Row { swatch: ch, ..row(&self.tile_name(ch), core::str::from_utf8(&[ch]).unwrap_or(""), 0, Some(i)) })
                .collect(),
            Tab::Database => ids(p, SECTIONS[self.sec].1)
                .iter()
                .enumerate()
                .map(|(i, (id, nm))| {
                    let same = nm.is_empty() || nm.to_lowercase().replace(' ', "_") == *id;
                    row(if nm.is_empty() { id } else { nm }, if same { "" } else { id }, 0, Some(i))
                })
                .collect(),
            Tab::Bibbia => p.actors.iter().enumerate().map(|(i, a)| row(&a.name, p.class(&a.class).map(|c| c.name.as_str()).unwrap_or(""), 0, Some(i))).collect(),
            Tab::Storia => {
                let mut v = Vec::new();
                for (k, label) in DOC_KINDS {
                    v.push(row(label, "", 0, None));
                    let other = k == "note";
                    for (i, d) in p.docs.iter().enumerate() {
                        if d.kind == k || (other && !DOC_KINDS.iter().any(|(x, _)| *x == d.kind)) {
                            v.push(row(&d.title, "", 1, Some(i)));
                        }
                    }
                }
                v
            }
            Tab::Eventi => {
                let mut v = vec![row("Eventi", "", 0, None)];
                v.extend(p.events.iter().enumerate().map(|(i, s)| row(&s.id, &format!("{}", s.cmds.len()), 1, Some(i))));
                v.push(row("Cutscene", "", 0, None));
                let n = p.events.len();
                v.extend(p.cutscenes.iter().enumerate().map(|(i, s)| row(&s.id, &format!("{}", s.cmds.len()), 1, Some(n + i))));
                v
            }
            Tab::Preset => preset_names().iter().enumerate().map(|(i, (n, _))| row(n, "", 0, Some(i))).collect(),
            Tab::Gioca => {
                // Solo ciò che il gioco ha: un gioco di corse non mostra "Nemici 0".
                let all = [
                    ("Mappe", p.maps.len()),
                    ("Personaggi", p.actors.len()),
                    ("Oggetti", p.items.len()),
                    ("Nemici", p.enemies.len()),
                    ("Creature", p.creatures.len()),
                    ("Allenatori", p.trainers.len()),
                    ("Kart", p.race.karts.len()),
                    ("Piste", p.race.tracks.len()),
                    ("Coppe", p.race.cups.len()),
                    ("Edifici", p.simdb.buildings.len()),
                    ("Unità", p.simdb.units.len()),
                    ("Scenari", p.simdb.sims.len()),
                    ("Eventi", p.events.len()),
                    ("Cutscene", p.cutscenes.len()),
                    ("Documenti", p.docs.len()),
                    ("Suoni", p.sounds.len() + p.songs.len()),
                ];
                all.iter().filter(|(_, n)| *n > 0).map(|(l, n)| row(l, &n.to_string(), 0, None)).collect()
            }
        }
    }

    /// Valore scelto nella barra laterale.
    pub fn side_val(&self) -> usize {
        match self.tab {
            Tab::Mondo => self.map,
            Tab::Mappa if self.tool == Tool::Blocco => self.tiles.piece,
            Tab::Mappa => self.palette().iter().position(|&c| c == self.brush).unwrap_or(0),
            Tab::Database => self.dbsel[self.sec],
            Tab::Bibbia => self.actor,
            Tab::Storia => self.doc,
            Tab::Eventi => self.ev,
            Tab::Preset => self.chip,
            Tab::Gioca => 0,
        }
    }

    /// Sceglie una riga della barra laterale.
    pub fn set_side(&mut self, v: usize) {
        if v == self.side_val() {
            return;
        }
        if matches!(self.tab, Tab::Storia | Tab::Eventi) && !self.commit() {
            return;
        }
        self.edit = None;
        self.field = 0;
        self.form_top = 0;
        match self.tab {
            Tab::Mondo => self.open_map(v),
            Tab::Mappa if self.tool == Tool::Blocco => self.tiles.piece = v,
            Tab::Mappa => self.brush = self.palette().get(v).copied().unwrap_or(b'.'),
            Tab::Database => self.dbsel[self.sec] = v,
            Tab::Bibbia => self.actor = v,
            Tab::Storia => self.doc = v,
            Tab::Eventi => self.ev = v,
            Tab::Preset => self.chip = v,
            Tab::Gioca => {}
        }
        self.load_text();
        self.follow_side();
    }

    /// Scorre la barra laterale per mostrare la riga scelta.
    fn follow_side(&mut self) {
        let l = self.layout();
        let cap = (ui::panes(self, &l).list.h / l.rh).max(1) as usize;
        let sel = self.side_val();
        if let Some(i) = self.side_rows().iter().position(|r| r.val == Some(sel)) {
            if i < self.side_top {
                self.side_top = i.saturating_sub(1);
            } else if i >= self.side_top + cap {
                self.side_top = i + 1 - cap;
            }
        }
    }

    fn side_step(&mut self, d: i32) {
        let rows = self.side_rows();
        let vals: Vec<usize> = rows.iter().filter_map(|r| r.val).collect();
        if vals.is_empty() {
            return;
        }
        let cur = vals.iter().position(|&v| v == self.side_val()).unwrap_or(0) as i32;
        let i = (cur + d).clamp(0, vals.len() as i32 - 1) as usize;
        self.set_side(vals[i]);
    }

    /// Pulsanti in fondo alla barra laterale.
    pub fn side_ops(&self) -> &'static [(&'static str, Op)] {
        match self.tab {
            Tab::Mondo | Tab::Database | Tab::Bibbia => &[("Nuovo", Op::New), ("Duplica", Op::Dup), ("Elimina", Op::Del)],
            Tab::Storia => &[("Nuovo", Op::New), ("Duplica", Op::Dup), ("Elimina", Op::Del)],
            Tab::Eventi => &[("Evento", Op::New), ("Cutscene", Op::NewCut), ("Elimina", Op::Del)],
            _ => &[],
        }
    }

    /// Tipo e id della voce scelta nella barra laterale (per nuovo, duplica, elimina).
    fn side_entry(&self) -> Option<(&'static str, String)> {
        let p = &self.proj;
        match self.tab {
            Tab::Mondo => Some(("map", p.maps.get(self.map)?.id.clone())),
            Tab::Database => {
                let k = SECTIONS[self.sec].1;
                Some((k, ids(p, k).get(self.dbsel[self.sec])?.0.clone()))
            }
            Tab::Bibbia => Some(("actor", p.actors.get(self.actor)?.id.clone())),
            Tab::Storia => Some(("doc", p.docs.get(self.doc)?.id.clone())),
            Tab::Eventi => match p.events.get(self.ev) {
                Some(e) => Some(("event", e.id.clone())),
                None => Some(("cutscene", p.cutscenes.get(self.ev - p.events.len())?.id.clone())),
            },
            Tab::Mappa if self.thing.is_some() => Some(("thing", String::new())),
            _ => None,
        }
    }

    /// Seleziona la voce `id` di tipo `kind` nella sua scheda.
    fn select(&mut self, kind: &str, id: &str) {
        let pos = ids(&self.proj, kind).iter().position(|(i, _)| i == id).unwrap_or(0);
        match kind {
            "map" => self.open_map(pos),
            "actor" if self.tab == Tab::Bibbia => self.actor = pos,
            "doc" => self.doc = pos,
            "event" => self.ev = pos,
            "cutscene" => self.ev = self.proj.events.len() + pos,
            _ => {
                if let Some(s) = SECTIONS.iter().position(|(_, k)| *k == kind) {
                    self.dbsel[s] = pos;
                }
            }
        }
        self.load_text();
        self.follow_side();
    }

    // -------------------------------------------------------------- moduli

    /// Voce mostrata nel modulo: tipo, id, riga e tabella dei campi.
    fn ctx(&self) -> Option<(&'static str, String, usize, &'static [Fd])> {
        let p = &self.proj;
        match self.tab {
            Tab::Mondo => Some(("map", p.maps.get(self.map)?.id.clone(), 0, MAP_F)),
            Tab::Mappa => {
                let m = p.maps.get(self.map)?;
                let t = m.things.get(self.thing?)?;
                Some(("map", m.id.clone(), 1 + m.h as usize + self.thing?, thing_spec(&t.kind).0))
            }
            Tab::Database => {
                let k = SECTIONS[self.sec].1;
                Some((k, ids(p, k).get(self.dbsel[self.sec])?.0.clone(), 0, spec(k)))
            }
            Tab::Bibbia => Some(("actor", p.actors.get(self.actor)?.id.clone(), 0, ACTOR_F)),
            Tab::Storia => Some(("doc", p.docs.get(self.doc)?.id.clone(), 0, DOC_F)),
            _ => None,
        }
    }

    /// Campi del modulo (pannello di destra) della scheda corrente.
    pub fn form(&self) -> Vec<Field> {
        let mut v = Vec::new();
        let p = &self.proj;
        if let Some((kind, id, line, fds)) = self.ctx() {
            let text = format::entry(p, kind, &id).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            let toks = Toks::parse(lines.get(line).copied().unwrap_or(""));
            if self.tab == Tab::Mappa {
                let t = &self.cur_map().unwrap().things[self.thing.unwrap_or(0)];
                v.push(Field::new(thing_spec(&t.kind).1, K::Head, ""));
            }
            let xy: &[Fd] = if self.tab == Tab::Mappa { XY_F } else { &[] };
            for fd in fds.iter().chain(xy) {
                let val = match (fd.k, self.cur_map()) {
                    ("#w", Some(m)) => m.w.to_string(),
                    ("#h", Some(m)) => m.h.to_string(),
                    _ => toks.get(fd.k, fd.d),
                };
                if crate::dbx::skip(p, fd, &val) {
                    continue;
                }
                v.push(Field { label: fd.l.into(), t: fd.t, v: val, line, key: fd.k });
            }
            if self.tab == Tab::Bibbia {
                for (j, l) in lines.iter().enumerate().skip(1).take(lines.len().saturating_sub(2)) {
                    let t = Toks::parse(l);
                    v.push(Field { label: cap(&t.get("@0", "")), t: K::Text, v: t.get("@1", ""), line: j, key: "@1" });
                }
            }
        }
        let btn = |l: &str, op: Op| Field::new(l, K::Btn(op), "");
        match self.tab {
            Tab::Mondo if !p.maps.is_empty() => v.push(btn("Apri nell'editor mappa", Op::Open)),
            Tab::Mappa if self.tool == Tool::Oggetti => match self.thing.and_then(|t| self.cur_map()?.things.get(t)) {
                Some(t) => {
                    match &t.kind {
                        ThingKind::Door { .. } => v.push(btn("Scegli l'arrivo sulla mappa", Op::PickDoor)),
                        ThingKind::Npc { event, .. } | ThingKind::Sign { event } | ThingKind::Trigger { event } => {
                            v.push(btn(if p.event(event).is_some() { "Apri l'evento" } else { "Crea l'evento" }, Op::MakeEvent))
                        }
                        ThingKind::Chest { .. } => {}
                    }
                    v.push(btn("Elimina oggetto", Op::DelThing));
                }
                None => {
                    v.push(Field::new("Da posare", K::Info, OBJS[self.obj as usize].0));
                    v.push(Field::new("", K::Info, "Clic sulla mappa per posarlo; clic su un oggetto per sceglierlo o spostarlo."));
                }
            },
            Tab::Mappa => {
                crate::layers::form(self, &mut v);
                let (art, solid, _) = p.tile_def(self.brush);
                v.push(Field::new("Pennello", K::Head, ""));
                v.push(Field::new("Tile", K::Info, &self.tile_name(self.brush)));
                v.push(Field::new("Disegno", K::Info, art));
                v.push(Field::new("Passabile", K::Info, if solid { "No" } else { "Sì" }));
                if let Some(m) = self.cur_map() {
                    v.push(Field::new("Mappa", K::Head, ""));
                    v.push(Field::new("Nome", K::Info, &m.name));
                    v.push(Field::new("Dimensioni", K::Info, &format!("{} × {}", m.w, m.h)));
                    v.push(Field::new("Cursore", K::Info, &format!("{}, {}", self.cur.0, self.cur.1)));
                    v.push(Field::new("Oggetti", K::Info, &m.things.len().to_string()));
                }
                v.push(Field::new("Vista", K::Head, ""));
                v.push(btn(if self.grid { "Griglia: sì" } else { "Griglia: no" }, Op::Grid));
                v.push(btn("Zoom +", Op::ZoomIn));
                v.push(btn("Zoom −", Op::ZoomOut));
                v.push(btn("Gioca da qui", Op::PlayHere));
            }
            Tab::Bibbia if !p.actors.is_empty() => {
                v.push(Field::new("Aggiungi scheda", K::Head, ""));
                let have: Vec<String> = p.actors[self.actor.min(p.actors.len() - 1)].notes.iter().map(|(k, _)| k.clone()).collect();
                for (i, k) in NOTE_KEYS.iter().enumerate().filter(|(_, k)| !have.iter().any(|h| h == *k)) {
                    v.push(btn(&format!("+ {}", cap(k)), Op::Note(i as u8)));
                }
            }
            Tab::Storia if self.text_of.0 == "doc" => {
                let words: usize = self.text.lines.iter().map(|l| l.split_whitespace().count()).sum();
                v.push(Field::new("Righe", K::Info, &self.text.lines.len().to_string()));
                v.push(Field::new("Parole", K::Info, &words.to_string()));
            }
            Tab::Eventi => {
                for (i, (kw, _, help)) in COMMANDS.iter().enumerate().filter(|(_, c)| crate::dbx::cmd_used(p, c.0)) {
                    v.push(Field::new(kw, K::Btn(Op::Cmd(i as u8)), help));
                }
            }
            Tab::Preset => {
                let names = preset_names();
                if let Some((n, d)) = names.get(self.chip) {
                    v.push(Field::new(n, K::Head, ""));
                    v.push(btn("Inserisci", Op::Preset(self.chip as u8)));
                    v.push(Field::new("", K::Info, d));
                }
            }
            Tab::Gioca => {
                let g = &p.game;
                v.push(Field::new("Partenza", K::Info, &ui::place(p, &g.start)));
                if !p.enemies.is_empty() || !p.creatures.is_empty() {
                    v.push(Field::new("Battaglia", K::Info, if g.battle == BattleKind::Atb { "Tempo attivo" } else { "A turni" }));
                }
                let party: Vec<&str> = g.party.iter().map(|a| p.actor(a).map(|x| x.name.as_str()).unwrap_or(a)).collect();
                v.push(Field::new("Gruppo", K::Info, &party.join(", ")));
                v.push(Field::new("Stile", K::Info, crate::style::NAMES.get(g.style as usize).map_or("", |n| n.1)));
            }
            _ => {}
        }
        v
    }

    /// Scrive il valore `v` nel campo `i` (validato dal formato).
    pub fn set_field(&mut self, i: usize, v: &str) -> Option<Request> {
        let f = self.form().get(i)?.clone();
        let v = match f.t {
            K::Btn(op) => return self.run(op),
            K::Info | K::Head => return None,
            K::Num(a, b) => match v.trim().parse::<i64>() {
                Ok(n) => n.clamp(a as i64, b as i64).to_string(),
                Err(_) if v.trim().is_empty() => return None,
                Err(_) => {
                    self.fail(format!("{}: serve un numero", f.label));
                    return None;
                }
            },
            _ => v.trim().to_string(),
        };
        if v == f.v {
            return None;
        }
        let (kind, id, _, _) = self.ctx()?;
        if let ("#w" | "#h", Some(m)) = (f.key, self.cur_map()) {
            let n: u16 = v.parse().unwrap_or(1);
            let (w, h) = if f.key == "#w" { (n, m.h) } else { (m.w, n) };
            self.snap();
            self.proj.maps[self.map].resize(w, h, b'.');
            return None;
        }
        let text = format::entry(&self.proj, kind, &id)?;
        let src = set_line(&text, f.line, f.key, &v);
        let key = f.key;
        // `merge` non svuota gruppo e intro del gioco: lo si fa qui.
        let empty = v.is_empty() && kind == "game";
        self.merge_with(&src, |p| match key {
            "party" if empty => p.game.party.clear(),
            "intro" if empty => p.game.intro.clear(),
            _ => {}
        });
        None
    }

    /// +/- su un numero, o valore seguente/precedente di una scelta.
    pub fn step(&mut self, i: usize, d: i32) {
        let Some(f) = self.form().get(i).cloned() else { return };
        let v = match f.t {
            K::Num(..) => (f.v.parse::<i64>().unwrap_or(0) + d as i64).to_string(),
            K::Enum(o) => {
                let k = o.iter().position(|(a, _)| *a == f.v).unwrap_or(0) as i32;
                o[(k + d).rem_euclid(o.len() as i32) as usize].0.into()
            }
            K::Ref(r, req) => {
                let mut o = ref_opts(&self.proj, r);
                if !req {
                    o.insert(0, String::new());
                }
                if o.is_empty() {
                    return;
                }
                let k = o.iter().position(|a| *a == f.v).map(|k| k as i32).unwrap_or(-d.signum().min(0));
                o[(k + d).rem_euclid(o.len() as i32) as usize].clone()
            }
            _ => return,
        };
        self.set_field(i, &v);
    }

    /// Attiva il campo `i`: inizia la modifica, cambia la scelta o preme il pulsante.
    fn activate(&mut self, i: usize, typed: Option<char>) -> Option<Request> {
        let f = self.form().get(i)?.clone();
        self.field = i;
        match f.t {
            K::Text | K::Num(..) => {
                let start = if matches!(f.t, K::Num(..)) && typed.is_some() { String::new() } else { f.v };
                let mut e = TextEd::new(&start, false, false);
                if let Some(c) = typed {
                    e.key(EdKey::Char(c), 1);
                }
                self.edit = Some(e);
                None
            }
            K::Enum(_) | K::Ref(..) => {
                self.step(i, 1);
                None
            }
            K::Btn(op) => self.run(op),
            _ => None,
        }
    }

    /// Conferma il campo in modifica.
    fn commit_edit(&mut self) {
        if let Some(e) = self.edit.take() {
            self.set_field(self.field, &e.text());
        }
    }

    fn form_step(&mut self, d: i32) {
        let form = self.form();
        let mut i = self.field as i32;
        loop {
            i += d;
            if i < 0 || i >= form.len() as i32 {
                break;
            }
            if form[i as usize].active() {
                self.field = i as usize;
                break;
            }
        }
        self.follow_form();
    }

    fn follow_form(&mut self) {
        let l = self.layout();
        let cap = (ui::panes(self, &l).form.h / l.rh).max(1) as usize;
        if self.field < self.form_top {
            self.form_top = self.field.saturating_sub(1);
        } else if self.field >= self.form_top + cap {
            self.form_top = self.field + 1 - cap;
        }
    }

    /// Primo campo attivo del modulo.
    fn first_field(&mut self) {
        self.field = self.form().iter().position(|f| f.active()).unwrap_or(0);
        self.form_top = 0;
    }

    // -------------------------------------------------------------- testo (Storia, Eventi)

    /// Voce a cui appartiene il testo della scheda corrente.
    fn text_target(&self) -> (&'static str, String) {
        let p = &self.proj;
        match self.tab {
            Tab::Storia => p.docs.get(self.doc).map(|d| ("doc", d.id.clone())),
            Tab::Eventi => match p.events.get(self.ev) {
                Some(e) => Some(("event", e.id.clone())),
                None => p.cutscenes.get(self.ev.wrapping_sub(p.events.len())).map(|c| ("cutscene", c.id.clone())),
            },
            _ => None,
        }
        .unwrap_or(("", String::new()))
    }

    /// Carica nel testo la voce scelta (se è cambiata).
    fn load_text(&mut self) {
        let t = self.text_target();
        if t == self.text_of || t.0.is_empty() {
            return;
        }
        let p = &self.proj;
        self.text = match t.0 {
            "doc" => TextEd::new(&get(&p.docs, &t.1).map(|d| d.lines.join("\n")).unwrap_or_default(), true, false),
            _ => {
                let s = format::entry(p, t.0, &t.1).unwrap_or_default();
                let body: Vec<&str> = s.lines().collect();
                let inner: Vec<&str> = body.get(1..body.len().saturating_sub(1)).unwrap_or(&[]).iter().map(|l| l.strip_prefix("  ").unwrap_or(l)).collect();
                TextEd::new(&inner.join("\n"), true, true)
            }
        };
        self.err = None;
        self.text_of = t;
    }

    /// Conferma il campo in modifica e il testo. `false` se il testo di un evento ha errori.
    pub fn commit(&mut self) -> bool {
        self.commit_edit();
        if !self.text.changed {
            return true;
        }
        let (kind, id) = self.text_of.clone();
        match kind {
            "doc" => {
                if let Some(i) = find(&self.proj.docs, &id) {
                    self.snap();
                    self.proj.docs[i].lines = self.text.lines.iter().map(|l| l.trim_end().to_string()).collect();
                    while self.proj.docs[i].lines.last().map(|l| l.is_empty()) == Some(true) {
                        self.proj.docs[i].lines.pop();
                    }
                }
                self.text.changed = false;
                true
            }
            "event" | "cutscene" => {
                let mut src = format!("{kind} {id}\n");
                for l in &self.text.lines {
                    src.push_str("  ");
                    src.push_str(l);
                    src.push('\n');
                }
                src.push_str("end\n");
                let mut p = self.proj.clone();
                match format::merge(&mut p, &src) {
                    Ok(()) => {
                        self.snap();
                        self.proj = p;
                        self.text.changed = false;
                        self.err = None;
                        self.say(format!("{} «{id}» applicato", if kind == "event" { "Evento" } else { "Cutscene" }));
                        true
                    }
                    Err(e) => {
                        let row = e.line.saturating_sub(2).min(self.text.lines.len() - 1);
                        self.fail(format!("Riga {}: {}", row + 1, e.msg));
                        self.err = Some((row, e.msg));
                        false
                    }
                }
            }
            _ => true,
        }
    }

    /// Righe di testo visibili (per PagSu/PagGiù).
    fn text_page(&self) -> usize {
        let l = self.layout();
        (ui::panes(self, &l).text.h / ui::line_h(&l)).max(1) as usize
    }

    /// Scorre il testo per mostrare il cursore.
    fn follow_text(&mut self) {
        let l = self.layout();
        if self.text.row < self.text.top {
            self.text.top = self.text.row;
        }
        for _ in 0..self.text.lines.len() {
            let vis = ui::text_lines(self, &l);
            let (r, c) = (self.text.row, self.text.col);
            if vis.iter().any(|v| v.0 == r && c >= v.1 && c <= v.2) || self.text.top >= r {
                break;
            }
            self.text.top += 1;
        }
    }

    // -------------------------------------------------------------- azioni

    /// Passa alla scheda dopo (`d` = 1) o prima (`d` = -1), a giro: i tasti L e R delle console.
    pub fn step_tab(&mut self, d: i32) {
        self.set_tab(TABS[(self.tab as i32 + d).rem_euclid(TABS.len() as i32) as usize].0);
    }

    pub fn set_tab(&mut self, t: Tab) {
        self.commit();
        self.status.clear();
        self.tab = t;
        self.edit = None;
        self.anchor = None;
        self.chip = 0;
        self.side_top = 0;
        self.area = match t {
            Tab::Mappa => Area::Main,
            Tab::Gioca | Tab::Preset => Area::Main,
            _ => Area::Side,
        };
        if t == Tab::Mappa {
            self.pick = None;
        }
        self.load_text();
        self.first_field();
        self.follow_side();
    }

    /// Esegue un'azione (pulsante o tasto).
    pub fn run(&mut self, op: Op) -> Option<Request> {
        match op {
            Op::Crea => crate::assist::open(self, crate::assist::Mode::List),
            Op::Suoni => crate::sounds::toggle(self),
            Op::AllSec => crate::dbx::toggle_all(self),
            Op::Save => {
                self.commit();
                return Some(Request::Save);
            }
            Op::PlayStart => {
                self.commit();
                return Some(Request::PlayStart);
            }
            Op::PlayHere => {
                self.commit();
                return Some(Request::Play(self.here()));
            }
            Op::New | Op::NewCut => self.new_entry(op == Op::NewCut),
            Op::Dup => self.dup(),
            Op::Del => self.delete(),
            Op::Open => {
                let m = self.map;
                self.set_tab(Tab::Mappa);
                self.open_map(m);
            }
            Op::Tpl(i) => self.add_map(i, true),
            Op::Preset(i) => self.preset(i as usize),
            Op::Pre(i) => self.pre(i as usize),
            Op::MakeEvent => self.make_event(),
            Op::PickDoor => {
                if let Some(t) = self.thing {
                    let to = match self.cur_map().and_then(|m| m.things.get(t)).map(|t| &t.kind) {
                        Some(ThingKind::Door { to }) => to.clone(),
                        _ => return None,
                    };
                    self.pick = Some((t, self.cur, self.cam));
                    self.cur = (to.x as i32, to.y as i32);
                    self.area = Area::Main;
                    self.center();
                    self.say(format!("Clicca il punto di arrivo su «{}» (Esc annulla)", to.map));
                }
            }
            Op::DelThing => self.del_thing(),
            Op::Note(i) => {
                if let Some(a) = self.proj.actors.get(self.actor) {
                    let k = NOTE_KEYS[i as usize % NOTE_KEYS.len()];
                    if !a.notes.iter().any(|(n, _)| n == k) {
                        self.snap();
                        self.proj.actors[self.actor].notes.push((k.into(), String::new()));
                        let f = self.form().iter().position(|f| f.line == self.proj.actors[self.actor].notes.len() && f.key == "@1");
                        if let Some(f) = f {
                            self.area = Area::Insp;
                            self.activate(f, None);
                            self.follow_form();
                        }
                    }
                }
            }
            Op::Cmd(i) => {
                let (_, tpl, _) = COMMANDS[i as usize % COMMANDS.len()];
                self.text.insert_line(tpl);
                self.follow_text();
            }
            Op::Apply => {
                if self.commit() && self.text_of.0 != "" {
                    self.say("Applicato");
                }
            }
            Op::Grid => self.grid = !self.grid,
            Op::ZoomIn => self.set_zoom(self.zoom + 1),
            Op::ZoomOut => self.set_zoom(self.zoom - 1),
            Op::Tool(i) => {
                self.tool = TOOLS[i as usize % TOOLS.len()].0;
                self.anchor = None;
                self.tiles.grab = false;
                self.side_top = 0;
                if self.tool != Tool::Oggetti {
                    self.thing = None;
                }
                self.first_field();
            }
            Op::Obj(i) => {
                self.obj = i % OBJS.len() as u8;
                self.tool = Tool::Oggetti;
                self.thing = None;
            }
            Op::Layer(_) | Op::Grab => {
                crate::layers::run(self, op);
                self.follow_side();
            }
            Op::Sec(i) => {
                self.sec = i as usize % SECTIONS.len();
                self.side_top = 0;
                self.chip = 0;
                self.first_field();
                self.follow_side();
            }
        }
        None
    }

    /// Voce nuova nella scheda corrente.
    fn new_entry(&mut self, cut: bool) {
        let kind = match self.tab {
            Tab::Mondo => return self.add_map(255, true),
            Tab::Database => SECTIONS[self.sec].1,
            Tab::Bibbia => "actor",
            Tab::Storia => "doc",
            Tab::Eventi if cut => "cutscene",
            Tab::Eventi => "event",
            _ => return,
        };
        if kind == "game" || !self.commit() {
            return;
        }
        let (base, tpl) = match NEW.iter().find(|(k, _, _)| *k == kind) {
            Some((_, b, t)) => (*b, String::from(*t)),
            None => match crate::dbx::new_tpl(&self.proj, kind) {
                Some(x) => x,
                None => return,
            },
        };
        let id = fresh(&self.proj, kind, base);
        let dk = self.proj.docs.get(self.doc).map(|d| d.kind.clone()).unwrap_or_else(|| "note".into());
        if self.merge(&tpl.replace("{id}", &id).replace("{kind}", &dk)) {
            self.select(kind, &id);
            self.say(format!("Creato «{id}»"));
            if kind == "doc" || kind == "event" || kind == "cutscene" {
                self.area = Area::Main;
            }
        }
    }

    /// Mappa nuova dentro quella scelta: modello `i` di `presets::MAPS` o vuota (255).
    fn add_map(&mut self, i: u8, child: bool) {
        let parent = if child { self.cur_map().map(|m| (m.id.clone(), m.kind)) } else { None };
        let (base, src) = match presets::MAPS.get(i as usize) {
            Some((n, _)) => {
                let id = fresh(&self.proj, "map", n);
                (id.clone(), presets::map_template(n, &id).unwrap_or_default())
            }
            None => {
                let id = fresh(&self.proj, "map", "mappa");
                let kind = parent.as_ref().map(|p| child_kind(p.1)).unwrap_or("regione");
                let mut s = format!("map {id} \"Nuova mappa\" kind={kind}\n");
                for _ in 0..12 {
                    s.push_str("  |................\n");
                }
                s.push_str("end\n");
                (id, s)
            }
        };
        let src = match &parent {
            Some((pid, _)) => src.replacen('\n', &format!(" parent={pid}\n"), 1),
            None => src,
        };
        if self.merge(&src) {
            self.select("map", &base);
            self.say(format!("Mappa «{base}» aggiunta"));
        }
    }

    /// Scheda Preset: database, mappa modello, nuovo gioco.
    fn preset(&mut self, i: usize) {
        let nm = presets::MAPS.len();
        if i == 0 {
            if self.merge(presets::DATABASE) {
                self.say("Database preset inserito");
            }
        } else if i <= nm {
            self.add_map((i - 1) as u8, false);
        } else if i == nm + 2 {
            if self.merge(presets::SIM) {
                self.say("Edifici e unità di strategia inseriti");
            }
        } else if let Ok(p) = format::parse(&presets::starter(&self.proj.game.title)) {
            self.snap();
            self.proj = p;
            self.after_history("Nuovo gioco creato (Ctrl+Z per tornare indietro)");
            self.open_map(0);
        }
    }

    /// Preset della sezione del database.
    pub fn pre_list(&self) -> Vec<(String, String)> {
        match SECTIONS[self.sec].1 {
            "look" => presets::LOOKS.iter().map(|l| (l.id.to_string(), cap(l.id))).collect(),
            "actor" => presets::LOOKS.iter().filter(|l| l.shape == "umano" || l.shape == "mascotte").map(|l| (l.id.to_string(), cap(l.id))).collect(),
            "game" => Vec::new(),
            k => ids(&self.db, k),
        }
    }

    fn pre(&mut self, i: usize) {
        let kind = SECTIONS[self.sec].1;
        let Some((pid, name)) = self.pre_list().get(i).cloned() else { return };
        let (id, src) = match kind {
            "look" => {
                let id = fresh(&self.proj, kind, &format!("mio_{pid}"));
                (id.clone(), format!("look {id} base={pid}\n"))
            }
            // Mascotte: la voce della bibbia con le schede (se l'id è libero).
            "actor" if self.proj.actor(&pid).is_none() && crate::mascots::get(&pid).is_some() => {
                let m = format::parse(presets::MASCOTS).unwrap_or_default();
                (pid.clone(), format::entry(&m, kind, &pid).unwrap_or_default())
            }
            "actor" => {
                let id = fresh(&self.proj, kind, &pid);
                let class = self.proj.classes.first().map(|c| c.id.clone()).unwrap_or_default();
                (id.clone(), format!("actor {id} {} class={class} look={pid}\nend\n", format::q(&name)))
            }
            _ => (pid.clone(), format::entry(&self.db, kind, &pid).unwrap_or_default()),
        };
        if self.merge(&src) {
            self.select(kind, &id);
            self.say(format!("«{name}» aggiunto"));
        }
    }

    fn dup(&mut self) {
        let Some((kind, id)) = self.side_entry() else { return };
        if kind == "thing" || kind == "game" || !self.commit() {
            return;
        }
        let Some(text) = format::entry(&self.proj, kind, &id) else { return };
        let nid = fresh(&self.proj, kind, &id);
        let (head, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let mut t = Toks::parse(head);
        t.set("@1", &nid);
        if self.merge(&format!("{}\n{rest}", t.line())) {
            self.select(kind, &nid);
            self.say(format!("Duplicato in «{nid}»"));
        }
    }

    fn delete(&mut self) {
        let Some((kind, id)) = self.side_entry() else { return };
        match kind {
            "thing" => self.del_thing(),
            "game" => {}
            _ => {
                self.text.changed = false;
                self.err = None;
                let mut p = self.proj.clone();
                if format::remove(&mut p, kind, &id) {
                    self.snap();
                    self.proj = p;
                    self.map = self.map.min(self.proj.maps.len().saturating_sub(1));
                    if kind == "map" {
                        self.open_map(self.map);
                    }
                    let n = |v: usize| v.saturating_sub(1);
                    let s = self.side_val();
                    if self.tab != Tab::Mondo {
                        self.set_side_raw(n(s));
                    }
                    self.text_of = ("", String::new());
                    self.load_text();
                    self.say(format!("«{id}» eliminato"));
                }
            }
        }
    }

    fn set_side_raw(&mut self, v: usize) {
        match self.tab {
            Tab::Database => self.dbsel[self.sec] = v,
            Tab::Bibbia => self.actor = v,
            Tab::Storia => self.doc = v,
            Tab::Eventi => self.ev = v,
            _ => {}
        }
    }

    /// "Crea evento" su un personaggio, cartello o trigger: crea un evento vuoto e lo apre.
    fn make_event(&mut self) {
        let Some(t) = self.thing.and_then(|t| self.cur_map()?.things.get(t)).cloned() else { return };
        let (ev, base) = match &t.kind {
            ThingKind::Npc { event, name, .. } => (event.clone(), if name.is_empty() { "npc".into() } else { name.clone() }),
            ThingKind::Sign { event } => (event.clone(), "cartello".into()),
            ThingKind::Trigger { event } => (event.clone(), "trigger".into()),
            _ => return,
        };
        if self.proj.event(&ev).is_none() {
            let id = fresh(&self.proj, "event", &base);
            let who = if let ThingKind::Npc { name, .. } = &t.kind { name.clone() } else { String::new() };
            let (m, ti) = (self.map, self.thing.unwrap_or(0));
            let nid = id.clone();
            let src = format!("event {id}\n  say {} \"...\"\nend\n", format::q(&who));
            if !self.merge_with(&src, move |p| match &mut p.maps[m].things[ti].kind {
                ThingKind::Npc { event, .. } | ThingKind::Sign { event } | ThingKind::Trigger { event } => *event = nid,
                _ => {}
            }) {
                return;
            }
            self.say(format!("Evento «{id}» creato e collegato"));
            self.set_tab(Tab::Eventi);
            self.select("event", &id);
        } else {
            self.set_tab(Tab::Eventi);
            self.select("event", &ev);
        }
        self.area = Area::Main;
    }

    /// Elementi dell'area centrale (modelli, preset, pulsanti grandi).
    pub fn chips(&self) -> Vec<(String, Op)> {
        match self.tab {
            Tab::Mondo => {
                let mut v: Vec<(String, Op)> = self.tpl.iter().enumerate().map(|(i, m)| (m.name.clone(), Op::Tpl(i as u8))).collect();
                v.push(("Vuota".into(), Op::Tpl(255)));
                v
            }
            Tab::Database => self.pre_list().into_iter().enumerate().map(|(i, (_, n))| (n, Op::Pre(i as u8))).collect(),
            Tab::Preset => preset_names().into_iter().enumerate().map(|(i, (n, _))| (n, Op::Preset(i as u8))).collect(),
            Tab::Gioca => vec![("Gioca dall'inizio".into(), Op::PlayStart), ("Gioca da qui".into(), Op::PlayHere)],
            _ => Vec::new(),
        }
    }

    // -------------------------------------------------------------- tastiera

    pub fn key(&mut self, k: EdKey) -> Option<Request> {
        // Pannello Crea: Ctrl+G (Guida), Ctrl+Spazio, Ctrl+L (scrivi in italiano).
        if self.assist.open || matches!(k, EdKey::Ctrl('g' | 'G' | 'l' | 'L' | ' ') | EdKey::Char('\0')) {
            let k = match k {
                EdKey::Ctrl(c) => EdKey::Ctrl(c.to_ascii_lowercase()),
                k => k,
            };
            return crate::assist::key(self, k);
        }
        if let Some(r) = crate::sounds::key(self, k) {
            return r;
        }
        // Tasti globali.
        match k {
            EdKey::F(5) => return self.run(Op::PlayHere),
            EdKey::F(9) => return self.run(Op::PlayStart),
            EdKey::F(n @ 1..=8) => {
                self.set_tab(TABS[n as usize - 1].0);
                return None;
            }
            EdKey::Ctrl(c) => {
                match c.to_ascii_lowercase() {
                    's' => return self.run(Op::Save),
                    'q' => {
                        self.commit();
                        return Some(Request::Quit);
                    }
                    'z' => self.undo(),
                    'y' => self.redo(),
                    'n' => return self.run(Op::New),
                    'd' => return self.run(Op::Dup),
                    '\n' | '\r' | 'm' | 'e' => return self.run(Op::Apply),
                    '\t' => self.set_tab(TABS[(self.tab as usize + 1) % 8].0),
                    c @ '1'..='8' => self.set_tab(TABS[c as usize - '1' as usize].0),
                    _ => {}
                }
                return None;
            }
            _ => {}
        }
        // Campo in modifica (riga singola).
        if let Some(e) = &mut self.edit {
            match k {
                EdKey::Esc => self.edit = None,
                EdKey::Tab | EdKey::Down => {
                    self.commit_edit();
                    self.form_step(1);
                }
                EdKey::BackTab | EdKey::Up => {
                    self.commit_edit();
                    self.form_step(-1);
                }
                _ => {
                    if e.key(k, 1) != Te::Done {
                        self.commit_edit();
                    }
                }
            }
            return None;
        }
        let text = matches!(self.tab, Tab::Storia | Tab::Eventi) && self.area == Area::Main;
        match k {
            EdKey::Tab if !text => {
                self.cycle_area(1);
                return None;
            }
            EdKey::BackTab => {
                self.cycle_area(-1);
                return None;
            }
            _ => {}
        }
        match self.area {
            Area::Side => self.key_side(k),
            Area::Insp => self.key_form(k),
            Area::Main => self.key_main(k),
        }
    }

    fn cycle_area(&mut self, d: i32) {
        const A: [Area; 3] = [Area::Side, Area::Main, Area::Insp];
        let i = A.iter().position(|a| *a == self.area).unwrap_or(0) as i32;
        self.go_area(A[(i + d).rem_euclid(3) as usize]);
    }

    /// Porta il fuoco al pannello `a` (sugli schermi stretti è anche quello che si vede).
    fn go_area(&mut self, a: Area) {
        if self.area == Area::Main && a != Area::Main && matches!(self.tab, Tab::Storia | Tab::Eventi) && !self.commit() {
            return;
        }
        self.area = a;
        if self.area == Area::Insp && !self.form().get(self.field).map(|f| f.active()).unwrap_or(false) {
            self.first_field();
        }
    }

    fn key_side(&mut self, k: EdKey) -> Option<Request> {
        let page = {
            let l = self.layout();
            (ui::panes(self, &l).list.h / l.rh).max(1)
        };
        match k {
            EdKey::Up => self.side_step(-1),
            EdKey::Down => self.side_step(1),
            EdKey::PageUp => self.side_step(-page),
            EdKey::PageDown => self.side_step(page),
            EdKey::Home => self.side_step(-100_000),
            EdKey::End => self.side_step(100_000),
            EdKey::Left | EdKey::Right if self.tab == Tab::Database => {
                let d = if k == EdKey::Left { 7 } else { 1 };
                self.run(Op::Sec(crate::dbx::step(self, if d == 1 { 1 } else { -1 }) as u8));
            }
            EdKey::Enter => match self.tab {
                Tab::Mondo => return self.run(Op::Open),
                Tab::Preset => return self.run(Op::Preset(self.chip as u8)),
                Tab::Mappa => self.area = Area::Main,
                Tab::Storia | Tab::Eventi => self.area = Area::Main,
                _ => {
                    self.area = Area::Insp;
                    self.first_field();
                }
            },
            EdKey::Delete => return self.run(Op::Del),
            _ => {}
        }
        None
    }

    fn key_form(&mut self, k: EdKey) -> Option<Request> {
        let Some(f) = self.form().get(self.field).cloned() else {
            if k == EdKey::Esc {
                self.area = Area::Side;
            }
            return None;
        };
        let i = self.field;
        match k {
            EdKey::Up => self.form_step(-1),
            EdKey::Down => self.form_step(1),
            EdKey::Home => self.first_field(),
            EdKey::Left | EdKey::Char('-') => self.step(i, -1),
            EdKey::Right | EdKey::Char('+') => self.step(i, 1),
            EdKey::PageUp => self.step(i, -10),
            EdKey::PageDown => self.step(i, 10),
            EdKey::Enter | EdKey::Char(' ') if !matches!(f.t, K::Text) || k == EdKey::Enter => return self.activate(i, None),
            EdKey::Char(c) if matches!(f.t, K::Text | K::Num(..)) => return self.activate(i, Some(c)),
            EdKey::Delete if self.tab == Tab::Bibbia && f.line > 0 => {
                self.snap();
                self.proj.actors[self.actor].notes.remove(f.line - 1);
                self.say("Scheda tolta");
            }
            EdKey::Esc => self.area = if self.tab == Tab::Mappa { Area::Main } else { Area::Side },
            _ => {}
        }
        None
    }

    fn key_main(&mut self, k: EdKey) -> Option<Request> {
        match self.tab {
            Tab::Mappa => self.key_canvas(k),
            Tab::Storia | Tab::Eventi => {
                if self.text_of.0.is_empty() {
                    self.area = Area::Side;
                    return None;
                }
                if k == EdKey::Esc {
                    if self.commit() {
                        self.area = Area::Side;
                    }
                    return None;
                }
                let page = self.text_page();
                self.text.key(k, page);
                self.follow_text();
                None
            }
            Tab::Bibbia => {
                if matches!(k, EdKey::Enter | EdKey::Esc) {
                    self.area = if k == EdKey::Esc { Area::Side } else { Area::Insp };
                }
                None
            }
            _ => {
                let n = self.chips().len();
                if n == 0 {
                    return None;
                }
                match k {
                    EdKey::Left | EdKey::Up => self.chip = (self.chip + n - 1) % n,
                    EdKey::Right | EdKey::Down => self.chip = (self.chip + 1) % n,
                    EdKey::Enter | EdKey::Char(' ') => {
                        let op = self.chips().get(self.chip.min(n - 1))?.1;
                        return self.run(op);
                    }
                    EdKey::Esc => self.area = Area::Side,
                    _ => {}
                }
                None
            }
        }
    }

    fn key_canvas(&mut self, k: EdKey) -> Option<Request> {
        let mv = |d: (i32, i32), s: &mut Editor| {
            if let Some(m) = s.proj.maps.get(s.shown_map()) {
                s.cur = ((s.cur.0 + d.0).clamp(0, m.w as i32 - 1), (s.cur.1 + d.1).clamp(0, m.h as i32 - 1));
                s.follow_cur();
            }
        };
        match k {
            EdKey::Up => mv((0, -1), self),
            EdKey::Down => mv((0, 1), self),
            EdKey::Left => mv((-1, 0), self),
            EdKey::Right => mv((1, 0), self),
            EdKey::PageUp => mv((0, -8), self),
            EdKey::PageDown => mv((0, 8), self),
            EdKey::Home => mv((-1024, 0), self),
            EdKey::End => mv((1024, 0), self),
            EdKey::Enter | EdKey::Char(' ') => {
                let (x, y) = self.cur;
                self.drag = Drag::None;
                self.apply_tool(x, y, true);
            }
            EdKey::Delete | EdKey::Backspace => self.del_thing(),
            EdKey::Esc => {
                if let Some((_, c, cam)) = self.pick.take() {
                    self.cur = c;
                    self.cam = cam;
                    self.say("Scelta dell'arrivo annullata");
                } else if self.anchor.take().is_none() && self.thing.take().is_none() {
                    self.area = Area::Side;
                }
            }
            EdKey::Char(c) => match c.to_ascii_lowercase() {
                'g' => self.grid = !self.grid,
                'i' => self.iso = !self.iso,
                '+' | '=' => self.set_zoom(self.zoom + 1),
                '-' => self.set_zoom(self.zoom - 1),
                '0' => self.center(),
                '[' | ']' => {
                    let p = self.palette();
                    let i = p.iter().position(|&c| c == self.brush).unwrap_or(0) as i32 + if c == '[' { -1 } else { 1 };
                    self.brush = p[i.rem_euclid(p.len() as i32) as usize];
                }
                c => {
                    if crate::layers::key(self, c) {
                    } else if let Some(i) = TOOLS.iter().position(|t| t.2 == c) {
                        self.run(Op::Tool(i as u8));
                    } else if let Some(d) = c.to_digit(10).filter(|d| (1..=6).contains(d)) {
                        self.run(Op::Obj(d as u8 - 1));
                    }
                }
            },
            _ => {}
        }
        None
    }

    // -------------------------------------------------------------- mouse

    /// Tasto sinistro: premuto, trascinato o rilasciato (coordinate dello schermo).
    pub fn mouse(&mut self, x: i32, y: i32, down: bool) -> Option<Request> {
        self.mouse_btn(x, y, down, false)
    }

    /// Come `mouse`; `right` = tasto destro (trascina la tela della mappa).
    pub fn mouse_btn(&mut self, x: i32, y: i32, down: bool, right: bool) -> Option<Request> {
        let (px, py) = (self.mx, self.my);
        self.mx = x;
        self.my = y;
        let press = down && !self.down;
        let release = !down && self.down;
        self.down = down;
        if self.assist.open {
            return if press && !right { crate::assist::click(self, x, y) } else { None };
        }
        if press && self.snd.is_some() {
            if let Some(r) = crate::sounds::click(self, x, y) {
                return r;
            }

        }
        if press {
            let l = self.layout();
            let hit = ui::hit(self, &l, x, y);
            if right {
                if hit == Hit::Canvas {
                    self.drag = Drag::Pan;
                }
                return None;
            }
            return self.press(hit, x, y);
        }
        if down {
            let cell = self.cell_at(x, y);
            match self.drag {
                Drag::Paint(_) => {
                    if self.cur != cell {
                        self.cur = cell;
                        self.apply_tool(cell.0, cell.1, false);
                    }
                }
                Drag::Rect => self.cur = cell,
                Drag::Move(t, saved) => {
                    let ok = self.cur_map().map(|m| m.tile(cell.0, cell.1).is_some() && m.thing_at(cell.0 as u16, cell.1 as u16).is_none()).unwrap_or(false);
                    if ok {
                        if !saved {
                            self.snap();
                            self.drag = Drag::Move(t, true);
                        }
                        let th = &mut self.proj.maps[self.map].things[t];
                        th.x = cell.0 as u16;
                        th.y = cell.1 as u16;
                        self.cur = cell;
                    }
                }
                Drag::Pan => {
                    let cs = self.cell(&self.layout());
                    self.cam.0 -= (x - px) * 16 / cs;
                    self.cam.1 -= (y - py) * 16 / cs;
                }
                Drag::None => {}
            }
        } else if release {
            if self.drag == Drag::Rect {
                if let Some(a) = self.anchor.take() {
                    self.fill_rect(a, self.cur);
                }
            }
            self.drag = Drag::None;
        }
        None
    }

    fn press(&mut self, hit: Hit, x: i32, y: i32) -> Option<Request> {
        if self.edit.is_some() && hit != Hit::Field(self.field) {
            self.commit_edit();
        }
        match hit {
            Hit::Nop => {}
            Hit::Tab(i) => self.set_tab(TABS[i % 8].0),
            Hit::Pane(a) => self.go_area(a),
            Hit::Op(op) => {
                if let Op::Tpl(i) | Op::Pre(i) | Op::Preset(i) = op {
                    self.chip = if i == 255 { self.chips().len() - 1 } else { i as usize };
                }
                if matches!(op, Op::Sec(_) | Op::New | Op::NewCut | Op::Dup | Op::Del) {
                    self.area = Area::Side;
                }
                return self.run(op);
            }
            Hit::Row(v) => {
                self.area = Area::Side;
                self.set_side(v);
                // Schermo stretto: scelta la voce, si passa alla pagina (sulla mappa i tile restano lì).
                if self.layout().narrow && self.tab != Tab::Mappa {
                    self.area = Area::Main;
                }
            }
            Hit::Field(i) => {
                self.area = Area::Insp;
                if self.edit.is_some() {
                    return None;
                }
                return self.activate(i, None);
            }
            Hit::Step(i, d) => {
                self.area = Area::Insp;
                self.field = i;
                self.step(i, d);
            }
            Hit::Canvas => {
                self.area = Area::Main;
                let (cx, cy) = self.cell_at(x, y);
                self.cur = (cx, cy);
                match self.tool {
                    Tool::Matita => {
                        self.drag = Drag::Paint(false);
                        self.apply_tool(cx, cy, false);
                    }
                    Tool::Rettangolo => {
                        self.anchor = Some((cx, cy));
                        self.drag = Drag::Rect;
                    }
                    Tool::Blocco if self.tiles.grab => {
                        self.anchor = Some((cx, cy));
                        self.drag = Drag::Rect;
                    }
                    Tool::Oggetti if self.pick.is_none() => {
                        let at = self.cur_map().and_then(|m| m.thing_at(cx as u16, cy as u16));
                        match at {
                            Some(t) => {
                                self.thing = Some(t);
                                self.first_field();
                                self.drag = Drag::Move(t, false);
                            }
                            None => self.place(cx, cy),
                        }
                    }
                    _ => self.apply_tool(cx, cy, true),
                }
            }
            Hit::Text => {
                self.area = Area::Main;
                let l = self.layout();
                if let Some((r, c)) = ui::text_pos(self, &l, x, y) {
                    self.text.click(r, c);
                }
            }
        }
        None
    }

    /// Rotella: scorre ciò che sta sotto il mouse (dy > 0 = verso il basso).
    pub fn wheel(&mut self, dy: i32) {
        if self.assist.open {
            return crate::assist::wheel(self, dy);
        }
        let l = self.layout();
        let up = |v: usize, d: i32| (v as i32 + d).max(0) as usize;
        match ui::hit(self, &l, self.mx, self.my) {
            Hit::Canvas => self.cam.1 += dy * 32,
            Hit::Text => self.text.top = up(self.text.top, dy * 3).min(self.text.lines.len() - 1),
            Hit::Row(_) => self.side_top = up(self.side_top, dy * 3).min(self.side_rows().len().saturating_sub(1)),
            Hit::Field(_) | Hit::Step(..) => self.form_top = up(self.form_top, dy * 3).min(self.form().len().saturating_sub(1)),
            Hit::Op(Op::Preset(_)) => self.chip = up(self.chip, dy * 2).min(self.chips().len().saturating_sub(1)),
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ prove

#[cfg(test)]
mod tests {
    use super::*;

    fn ed() -> Editor {
        let mut p = format::parse(&presets::starter("Prova")).unwrap();
        format::merge(&mut p, "event anziano\n  say Anziano \"Ciao\"\nend\ndoc faro \"Il faro\" kind=lore\n  Costruito dai coloni.\nend\n").unwrap();
        let mut e = Editor::new(p);
        e.resize(1280, 800);
        e
    }

    #[test]
    fn paint_undo_redo() {
        let mut e = ed();
        assert_eq!(e.tab, Tab::Mappa);
        e.brush = b'~';
        e.cur = (2, 2);
        e.key(EdKey::Enter);
        assert_eq!(e.cur_map().unwrap().tile(2, 2), Some(b'~'));
        assert!(e.dirty);
        e.key(EdKey::Ctrl('z'));
        assert_ne!(e.cur_map().unwrap().tile(2, 2), Some(b'~'));
        e.key(EdKey::Ctrl('y'));
        assert_eq!(e.cur_map().unwrap().tile(2, 2), Some(b'~'));
    }

    #[test]
    fn stroke_is_one_undo() {
        let mut e = ed();
        e.brush = b'#';
        let l = e.layout();
        let (ox, oy, cs) = e.origin(&l);
        let px = |c: i32, o: i32| o + c * cs + cs / 2;
        e.mouse(px(1, ox), px(1, oy), true);
        e.mouse(px(2, ox), px(1, oy), true);
        e.mouse(px(3, ox), px(1, oy), true);
        e.mouse(px(3, ox), px(1, oy), false);
        let m = e.cur_map().unwrap();
        assert_eq!((m.tile(1, 1), m.tile(2, 1), m.tile(3, 1)), (Some(b'#'), Some(b'#'), Some(b'#')));
        e.undo();
        assert_ne!(e.cur_map().unwrap().tile(2, 1), Some(b'#'));
    }

    #[test]
    fn flood_fill_and_dropper() {
        let mut m = Map::new("t", 5, 5, b'.');
        m.set(2, 0, b'#');
        m.set(2, 1, b'#');
        m.set(2, 2, b'#');
        m.set(2, 3, b'#');
        m.set(2, 4, b'#');
        assert!(flood(&mut m, 0, 0, b'~'));
        assert_eq!(m.tile(1, 4), Some(b'~'));
        assert_eq!(m.tile(3, 0), Some(b'.'));
        assert!(!flood(&mut m, 0, 0, b'~'));
        let mut e = ed();
        e.run(Op::Tool(3));
        e.cur = (0, 0);
        e.key(EdKey::Enter);
        assert_eq!(e.brush, b'T');
        assert_eq!(e.tool, Tool::Matita);
    }

    #[test]
    fn place_door_and_pick_target() {
        let mut e = ed();
        e.run(Op::Obj(1));
        e.cur = (5, 5);
        e.key(EdKey::Enter);
        let t = e.thing.unwrap();
        assert!(matches!(e.cur_map().unwrap().things[t].kind, ThingKind::Door { .. }));
        // Arrivo scelto cliccando sulla mappa di destinazione.
        e.run(Op::PickDoor);
        assert_eq!(e.proj.maps[e.shown_map()].id, "casa");
        e.cur = (3, 4);
        e.key(EdKey::Enter);
        assert!(e.pick.is_none());
        match &e.cur_map().unwrap().things[t].kind {
            ThingKind::Door { to } => assert_eq!((to.map.as_str(), to.x, to.y), ("casa", 3, 4)),
            _ => panic!(),
        }
        // Il modulo cambia la mappa di destinazione.
        let f = e.form().iter().position(|f| f.key == "to.map").unwrap();
        e.step(f, 1);
        match &e.cur_map().unwrap().things[t].kind {
            ThingKind::Door { to } => assert_eq!((to.map.as_str(), to.x), ("villaggio", 3)),
            _ => panic!(),
        }
    }

    #[test]
    fn npc_creates_event() {
        let mut e = ed();
        e.run(Op::Obj(0));
        e.cur = (4, 4);
        e.key(EdKey::Enter);
        let name = e.form().iter().position(|f| f.key == "name").unwrap();
        e.set_field(name, "Marta");
        e.run(Op::MakeEvent);
        assert_eq!(e.tab, Tab::Eventi);
        assert!(e.proj.event("marta").is_some());
        assert_eq!(e.text_of, ("event", "marta".into()));
        match &e.proj.maps[e.map].things.last().unwrap().kind {
            ThingKind::Npc { event, name, .. } => assert_eq!((event.as_str(), name.as_str()), ("marta", "Marta")),
            _ => panic!(),
        }
    }

    #[test]
    fn form_edits_model() {
        let mut e = ed();
        e.set_tab(Tab::Database);
        e.run(Op::Sec(0));
        let id = e.proj.classes[0].id.clone();
        let hp = e.form().iter().position(|f| f.key == "hp").unwrap();
        let before = e.proj.classes[0].hp;
        e.area = Area::Insp;
        e.field = hp;
        e.key(EdKey::Right);
        assert_eq!(e.proj.classes[0].hp, before + 1);
        // Scrittura da tastiera.
        e.key(EdKey::Char('9'));
        e.key(EdKey::Char('9'));
        e.key(EdKey::Enter);
        assert_eq!(e.proj.class(&id).unwrap().hp, 99);
        // Nome con spazi e virgolette.
        e.set_field(0, "Il \"Forte\"");
        assert_eq!(e.proj.classes[0].name, "Il \"Forte\"");
        // Scelta: tipo di oggetto.
        e.run(Op::Sec(2));
        let k = e.form().iter().position(|f| f.key == "kind").unwrap();
        e.step(k, 1);
        assert_eq!(e.proj.items[0].kind, ItemKind::Mana);
        // Gioco: battaglia e partenza.
        e.run(Op::Sec(7));
        let b = e.form().iter().position(|f| f.key == "battle").unwrap();
        e.step(b, 1);
        assert_eq!(e.proj.game.battle, BattleKind::Atb);
        let x = e.form().iter().position(|f| f.key == "start.x").unwrap();
        e.set_field(x, "3");
        assert_eq!(e.proj.game.start.x, 3);
        // Valore non valido: progetto invariato.
        e.set_field(x, "abc");
        assert!(e.status_err);
        assert_eq!(e.proj.game.start.x, 3);
    }

    #[test]
    fn db_new_dup_delete_preset() {
        let mut e = ed();
        e.set_tab(Tab::Database);
        e.run(Op::Sec(4));
        let n = e.proj.enemies.len();
        e.key(EdKey::Ctrl('n'));
        assert_eq!(e.proj.enemies.len(), n + 1);
        e.key(EdKey::Ctrl('d'));
        assert_eq!(e.proj.enemies.len(), n + 2);
        e.area = Area::Side;
        e.key(EdKey::Delete);
        assert_eq!(e.proj.enemies.len(), n + 1);
        e.run(Op::Sec(6));
        e.run(Op::Pre(0));
        assert_eq!(e.proj.looks.len(), 1);
        let c = e.form().iter().position(|f| f.key == "color.0").unwrap();
        e.set_field(c, "#ff0000");
        assert_eq!(e.proj.looks[0].colors[0], 0xff0000);
    }

    #[test]
    fn event_text_applies_and_errors() {
        let mut e = ed();
        e.set_tab(Tab::Eventi);
        assert_eq!(e.text_of, ("event", "anziano".into()));
        e.area = Area::Main;
        e.key(EdKey::End);
        e.key(EdKey::Enter);
        for c in "give pozione 2".chars() {
            e.key(EdKey::Char(c));
        }
        e.key(EdKey::Ctrl('\n'));
        assert_eq!(e.proj.event("anziano").unwrap().cmds.len(), 2);
        assert!(e.err.is_none());
        e.key(EdKey::Enter);
        for c in "boh".chars() {
            e.key(EdKey::Char(c));
        }
        e.key(EdKey::Ctrl('\n'));
        let (row, _) = e.err.clone().unwrap();
        assert_eq!(row, 2);
        assert!(e.status_err);
        assert_eq!(e.proj.event("anziano").unwrap().cmds.len(), 2);
        // Palette: inserisce un modello e lo applica.
        e.key(EdKey::Backspace);
        e.key(EdKey::Backspace);
        e.key(EdKey::Backspace);
        e.run(Op::Cmd(14));
        e.run(Op::Apply);
        assert!(e.err.is_none(), "{:?}", e.err);
        assert_eq!(e.proj.event("anziano").unwrap().cmds.last(), Some(&Cmd::Heal));
        // Rientro automatico dopo `if`.
        e.text.insert_line("if sw x");
        e.key(EdKey::End);
        e.key(EdKey::Enter);
        assert_eq!(e.text.col, 2);
    }

    #[test]
    fn docs_and_bible() {
        let mut e = ed();
        e.set_tab(Tab::Storia);
        assert_eq!(e.text_of.0, "doc");
        e.area = Area::Main;
        e.key(EdKey::End);
        e.key(EdKey::Enter);
        for c in "Nuova riga".chars() {
            e.key(EdKey::Char(c));
        }
        e.key(EdKey::Esc);
        assert_eq!(e.proj.docs[0].lines, vec!["Costruito dai coloni.", "Nuova riga"]);
        e.key(EdKey::Ctrl('n'));
        assert_eq!(e.proj.docs.len(), 2);
        assert_eq!(e.proj.docs[1].kind, "lore");
        e.set_tab(Tab::Bibbia);
        e.run(Op::Note(1));
        assert!(e.edit.is_some());
        for c in "Protagonista".chars() {
            e.key(EdKey::Char(c));
        }
        e.key(EdKey::Enter);
        assert_eq!(e.proj.actors[0].notes[1], ("ruolo".into(), "Protagonista".into()));
    }

    #[test]
    fn world_tree_and_templates() {
        let mut e = ed();
        e.set_tab(Tab::Mondo);
        let n = e.proj.maps.len();
        e.run(Op::Tpl(2));
        assert_eq!(e.proj.maps.len(), n + 1);
        let m = e.cur_map().unwrap();
        assert_eq!((m.id.as_str(), m.parent.as_str()), ("foresta", "villaggio"));
        let rows = e.side_rows();
        let r = rows.iter().find(|r| r.label == "Foresta").unwrap();
        assert_eq!(r.depth, 1);
        e.run(Op::Del);
        assert_eq!(e.proj.maps.len(), n);
        e.set_tab(Tab::Preset);
        e.run(Op::Preset(1 + presets::MAPS.len() as u8 - 1));
        assert_eq!(e.proj.maps.len(), n + 1);
    }

    #[test]
    fn tabs_and_requests() {
        let mut e = ed();
        e.key(EdKey::F(3));
        assert_eq!(e.tab, Tab::Database);
        e.key(EdKey::Ctrl('5'));
        assert_eq!(e.tab, Tab::Storia);
        e.key(EdKey::Ctrl('\t'));
        assert_eq!(e.tab, Tab::Eventi);
        assert_eq!(e.key(EdKey::Ctrl('s')), Some(Request::Save));
        assert_eq!(e.key(EdKey::F(9)), Some(Request::PlayStart));
        e.key(EdKey::F(2));
        e.cur = (3, 4);
        assert_eq!(e.key(EdKey::F(5)), Some(Request::Play(Loc { map: "villaggio".into(), x: 3, y: 4 })));
    }

    #[test]
    fn mouse_hits_match_layout() {
        let mut e = ed();
        for (w, h) in [(800, 480), (1280, 800), (3840, 2160)] {
            e.resize(w, h);
            let l = e.layout();
            // Clic su ogni scheda.
            for i in 0..8 {
                let r = l.tabs[i];
                e.mouse(r.x + r.w / 2, r.y + r.h / 2, true);
                e.mouse(r.x + r.w / 2, r.y + r.h / 2, false);
                assert_eq!(e.tab as usize, i);
            }
            // Ogni widget colpisce sé stesso.
            for t in TABS {
                e.set_tab(t.0);
                let l = e.layout();
                for wd in ui::widgets(&e, &l) {
                    if wd.hit != Hit::Nop && wd.r.w > 2 && wd.r.h > 2 {
                        assert_eq!(ui::hit(&e, &l, wd.r.x + wd.r.w / 2, wd.r.y + wd.r.h / 2), wd.hit);
                    }
                }
            }
        }
        // Clic su una cella della tela.
        e.resize(1280, 800);
        e.set_tab(Tab::Mappa);
        let l = e.layout();
        let (ox, oy, cs) = e.origin(&l);
        assert_eq!(e.cell_at(ox + 3 * cs + 1, oy + 2 * cs + 1), (3, 2));
        // Clic sulla riga della sezione Nemici e su un campo.
        e.set_tab(Tab::Database);
        let ws = ui::widgets(&e, &l);
        let sec = ws.iter().find(|w| w.hit == Hit::Op(Op::Sec(4))).unwrap().r;
        e.mouse(sec.x + 2, sec.y + 2, true);
        e.mouse(sec.x + 2, sec.y + 2, false);
        assert_eq!(e.sec, 4);
        let ws = ui::widgets(&e, &l);
        let plus = ws.iter().find(|w| matches!(w.hit, Hit::Step(_, 1))).unwrap();
        let hp = e.proj.enemies[0].hp;
        e.mouse(plus.r.x + 2, plus.r.y + 2, true);
        e.mouse(plus.r.x + 2, plus.r.y + 2, false);
        assert_eq!(e.proj.enemies[0].hp, hp + 1);
    }

    #[test]
    fn line_tokens_roundtrip() {
        let mut t = Toks::parse("  door 3 4 -> casa:1,2");
        assert_eq!(t.get("to.map", ""), "casa");
        t.set("to.y", "7");
        assert_eq!(t.line(), "  door 3 4 to=casa:1,7");
        let mut t = Toks::parse("troop t slime lupo flee=no");
        assert_eq!(t.get("@2*", ""), "slime lupo");
        t.set("@2*", "drago, golem");
        t.set("flee", "");
        assert_eq!(t.line(), "troop t drago golem");
    }
}
