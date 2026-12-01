//! Configuratore guidato: una procedura è un elenco di domande (testo, numero, scelta,
//! posizione, frasi in italiano) che alla fine produce testo `.hgame`. Tutto a tabelle:
//! aggiungere una procedura = una voce in `PROCS` e una funzione `build`.
//! Ogni domanda ha un valore predefinito sensato (Invio = va bene così).

use crate::format::{self, q};
use crate::model::*;
use crate::nl::{self, cap, fold, fresh, slug, spot, Ctx};
use crate::presets;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

// ------------------------------------------------------------------ domande

/// Da dove vengono le scelte.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    Fixed(&'static [(&'static str, &'static str)]),
    Looks,
    Maps,
    /// Mappe più «nessuna».
    MapsNone,
    Items,
    ItemsNone,
    Enemies,
    Classes,
    ClassesNone,
    Skills,
    Templates,
    Styles,
    Pieces,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Q {
    Text,
    Num(i32, i32),
    Choice(Src),
    /// Più scelte separate da virgole.
    List(Src),
    YesNo,
    /// Cella `x y` della mappa scelta alla domanda con questa chiave.
    Pos(&'static str),
    /// Comandi in italiano (vedi `nl.rs`).
    Phrases,
}

/// Valore predefinito: fisso o calcolato (dal progetto, dal cursore, dalle risposte prima).
#[derive(Clone, Copy)]
pub enum Def {
    S(&'static str),
    F(fn(&Project, &Ctx, &A) -> String),
}

#[derive(Clone, Copy)]
pub struct Ask {
    pub key: &'static str,
    pub label: &'static str,
    pub q: Q,
    pub def: Def,
}

const fn a(key: &'static str, label: &'static str, q: Q, def: &'static str) -> Ask {
    Ask { key, label, q, def: Def::S(def) }
}

const fn af(key: &'static str, label: &'static str, q: Q, f: fn(&Project, &Ctx, &A) -> String) -> Ask {
    Ask { key, label, q, def: Def::F(f) }
}

/// Risultato di una procedura.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub text: String,
    pub say: String,
    /// Il testo è un progetto intero che sostituisce quello aperto (nuovo gioco).
    pub replace: bool,
}

pub struct Proc {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub asks: &'static [Ask],
    pub build: fn(&Project, &Ctx, &A) -> Result<Built, String>,
}

/// Risposte date (le mancanti sono vuote).
pub struct A<'a> {
    pub asks: &'static [Ask],
    pub vals: &'a [String],
}

impl A<'_> {
    pub fn get(&self, k: &str) -> &str {
        self.asks.iter().position(|a| a.key == k).and_then(|i| self.vals.get(i)).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn num(&self, k: &str) -> i32 {
        self.get(k).trim().parse().unwrap_or(0)
    }
    pub fn yes(&self, k: &str) -> bool {
        matches!(fold(self.get(k).trim()).as_str(), "si" | "s" | "yes" | "1" | "vero" | "ok")
    }
    pub fn list(&self, k: &str) -> Vec<String> {
        self.get(k).split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
    }
    pub fn pos(&self, k: &str) -> (u16, u16) {
        let s = self.get(k).replace(',', " ");
        let mut it = s.split_whitespace().filter_map(|x| x.parse::<u16>().ok());
        (it.next().unwrap_or(0), it.next().unwrap_or(0))
    }
}

// ------------------------------------------------------------------ tabelle fisse

pub const GENRES: &[(&str, &str)] = &[
    ("classico", "Gioco di ruolo classico (a turni, villaggio e foresta)"),
    ("azione", "Gioco di ruolo veloce (tempo attivo)"),
    ("avventura", "Avventura tranquilla (senza incontri casuali)"),
    ("dungeon", "Esplorazione di sotterranei (villaggio e grotta)"),
];
const ITEM_KINDS: &[(&str, &str)] = &[("heal", "Cura PV"), ("mana", "Ricarica PM"), ("revive", "Rianima"), ("weapon", "Arma"), ("armor", "Armatura"), ("key", "Oggetto chiave")];
const SKILL_KINDS: &[(&str, &str)] = &[("physical", "Fisica"), ("magic", "Magia"), ("heal", "Cura")];
const TARGETS: &[(&str, &str)] = &[("uno", "Un bersaglio"), ("tutti", "Tutti")];
const MAP_KINDS: &[(&str, &str)] = &[("mondo", "Mondo"), ("regione", "Regione"), ("citta", "Città"), ("dungeon", "Dungeon"), ("edificio", "Edificio"), ("stanza", "Stanza")];
const STARTS: &[(&str, &str)] = &[("entra", "Entrando nella mappa"), ("passa", "Camminando su una cella"), ("cartello", "Esaminando un cartello"), ("nessuno", "Da nessuna parte (lo collego dopo)")];
const STYLE_NAMES: &[(&str, &str)] = &[
    ("vettoriale", "Vettoriale (moderno, liscio)"),
    ("8bit", "8 bit da salotto"),
    ("gb", "Portatile monocromo"),
    ("gbc", "Portatile a colori"),
    ("16bit", "16 bit da salotto"),
    ("gba", "Portatile 32 bit"),
    ("32bit", "32 bit con poligoni"),
    ("crpg", "CRPG da PC anni '90"),
];

/// Umori delle canzoni: id, nome, battiti, minore, melodia (gradi della scala; -1 pausa, -2 tiene).
pub const MOODS: &[(&str, &str, u16, bool, [i8; 16])] = &[
    ("allegra", "Allegra", 132, false, [0, 2, 4, 2, 5, 4, 2, -2, 3, 5, 4, 3, 2, 1, 0, -2]),
    ("tranquilla", "Tranquilla", 84, false, [0, -2, 2, -2, 4, -2, 2, -2, 3, -2, 1, -2, 0, -2, -1, -1]),
    ("epica", "Epica", 110, true, [0, -2, 4, -2, 5, 4, 3, 4, 0, -2, 6, 5, 4, -2, -1, -1]),
    ("triste", "Triste", 72, true, [4, -2, 3, 2, 1, -2, 0, -2, 2, 3, 4, -2, 1, -2, -1, -1]),
    ("misteriosa", "Misteriosa", 90, true, [0, -1, 2, -1, 1, -1, 4, -2, 3, -1, 1, -1, 0, -2, -1, -1]),
    ("battaglia", "Battaglia", 160, true, [0, 0, 4, 0, 5, 0, 4, 3, 0, 0, 6, 0, 5, 4, 3, 1]),
];

/// Effetti sonori pronti: id, nome, onda, frequenza, arrivo, durata.
pub const SOUNDS: &[(&str, &str, &str, u32, u32, u32)] = &[
    ("passo", "Passo", "noise", 200, 80, 40),
    ("colpo", "Colpo", "noise", 400, 60, 90),
    ("moneta", "Moneta", "square", 988, 1319, 120),
    ("salto", "Salto", "square", 300, 700, 150),
    ("magia", "Magia", "sine", 600, 1400, 300),
    ("cura", "Cura", "triangle", 400, 900, 250),
    ("esplosione", "Esplosione", "noise", 300, 40, 500),
    ("porta", "Porta", "saw", 120, 90, 200),
    ("fanfara", "Fanfara", "square", 523, 1046, 400),
    ("errore", "Errore", "pulse", 200, 150, 200),
];

const MOOD_CH: &[(&str, &str)] = &[("allegra", "Allegra"), ("tranquilla", "Tranquilla"), ("epica", "Epica"), ("triste", "Triste"), ("misteriosa", "Misteriosa"), ("battaglia", "Battaglia")];
const SOUND_CH: &[(&str, &str)] = &[
    ("passo", "Passo"),
    ("colpo", "Colpo"),
    ("moneta", "Moneta"),
    ("salto", "Salto"),
    ("magia", "Magia"),
    ("cura", "Cura"),
    ("esplosione", "Esplosione"),
    ("porta", "Porta"),
    ("fanfara", "Fanfara"),
    ("errore", "Errore"),
];

/// Testo di un effetto sonoro pronto.
pub fn sound_text(id: &str, kind: &str, vol: u8) -> String {
    let s = SOUNDS.iter().find(|s| s.0 == kind).unwrap_or(&SOUNDS[1]);
    format!("sound {id} wave={} freq={} to={} ms={} vol={}\n", s.2, s.3, s.4, s.5, vol.min(15))
}

fn note(midi: i32) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", N[midi.rem_euclid(12) as usize], midi / 12 - 1)
}

/// Canzone originale generata dall'umore: melodia, basso e (se vivace) percussioni.
pub fn song_text(id: &str, name: &str, mood: &str, bpm: i32) -> String {
    let m = MOODS.iter().find(|m| m.0 == mood).unwrap_or(&MOODS[0]);
    let scale: [i32; 7] = if m.3 { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    let root = if m.3 { 57 } else { 60 };
    let deg = |d: i32| root + 12 * d.div_euclid(7) + scale[d.rem_euclid(7) as usize];
    let mut mel = Vec::new();
    let mut bass = Vec::new();
    for bar in 0..2 {
        for (i, &d) in m.4.iter().enumerate() {
            // Seconda battuta: prima metà un grado più su.
            let d = d as i32 + if bar == 1 && i < 8 && d >= 0 { 1 } else { 0 };
            mel.push(match d {
                -1 => ".".into(),
                -2 => "-".into(),
                d => note(deg(d)),
            });
            let b = if i % 8 == 0 { Some(if (bar * 2 + i / 8) % 2 == 0 { 0 } else { 3 }) } else { None };
            bass.push(match b {
                Some(b) => note(deg(b) - 24),
                None if i % 4 == 0 => ".".into(),
                None => "-".into(),
            });
        }
    }
    let bpm = if bpm > 0 { bpm.clamp(40, 240) } else { m.2 as i32 };
    let mut s = format!("song {id} {} bpm={bpm}\n", q(name));
    s.push_str(&format!("  track square vol=9 {}\n", q(&mel.join(" "))));
    s.push_str(&format!("  track triangle vol=7 {}\n", q(&bass.join(" "))));
    if matches!(mood, "allegra" | "epica" | "battaglia") {
        let d: Vec<&str> = (0..32).map(|i| if i % 4 == 0 { "C2" } else if i % 4 == 2 && mood == "battaglia" { "C3" } else { "." }).collect();
        s.push_str(&format!("  track noise vol=4 {}\n", q(&d.join(" "))));
    }
    s.push_str("end\n");
    s
}

// ------------------------------------------------------------------ scelte

/// Scelte di una sorgente: (valore, etichetta).
pub fn options(p: &Project, s: Src) -> Vec<(String, String)> {
    fn v<T: Named>(x: &[T], name: impl Fn(&T) -> &str) -> Vec<(String, String)> {
        x.iter().map(|e| (e.id().to_string(), name(e).to_string())).collect()
    }
    let none = || ("".to_string(), "Nessuno".to_string());
    match s {
        Src::Fixed(f) => f.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        Src::Looks => {
            let mut o = v(&p.looks, |l| &l.id);
            o.extend(presets::LOOKS.iter().filter(|l| l.shape != "oggetto").map(|l| (l.id.to_string(), cap(&l.id.replace('_', " ")))));
            o
        }
        Src::Maps => v(&p.maps, |m| &m.name),
        Src::MapsNone => {
            let mut o = vec![("".to_string(), "Nessuna".to_string())];
            o.extend(v(&p.maps, |m| &m.name));
            o
        }
        Src::Items => v(&p.items, |i| &i.name),
        Src::ItemsNone => {
            let mut o = vec![none()];
            o.extend(v(&p.items, |i| &i.name));
            o
        }
        Src::Enemies => v(&p.enemies, |e| &e.name),
        Src::Classes => v(&p.classes, |c| &c.name),
        Src::ClassesNone => {
            let mut o = vec![("".to_string(), "Nessuna".to_string())];
            o.extend(v(&p.classes, |c| &c.name));
            o
        }
        Src::Skills => v(&p.skills, |s| &s.name),
        Src::Templates => {
            let mut o: Vec<(String, String)> = presets::MAPS.iter().map(|(n, _)| (n.to_string(), cap(n))).collect();
            o.push(("vuota".into(), "Vuota (solo erba)".into()));
            o
        }
        Src::Styles => STYLE_NAMES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
        Src::Pieces => {
            let mut o = v(&p.pieces, |x| &x.name);
            o.extend(presets::PIECES.iter().filter(|x| get(&p.pieces, x.0).is_none()).map(|x| (x.0.to_string(), x.1.to_string())));
            o
        }
    }
}

/// Valore della scelta scritta (id, nome o inizio del nome).
fn pick(opts: &[(String, String)], s: &str) -> Option<String> {
    let f = fold(s.trim());
    if f.is_empty() {
        return opts.iter().find(|o| o.0.is_empty()).map(|o| o.0.clone());
    }
    opts.iter()
        .find(|o| fold(&o.0) == f || fold(&o.1) == f)
        .or_else(|| opts.iter().find(|o| fold(&o.1).starts_with(&f) || fold(&o.0).starts_with(&f)))
        .or_else(|| opts.iter().find(|o| fold(&o.1).contains(&f)))
        .map(|o| o.0.clone())
}

// ------------------------------------------------------------------ valori calcolati

fn here_map(p: &Project, c: &Ctx, _: &A) -> String {
    if p.map(&c.map).is_some() {
        c.map.clone()
    } else {
        p.game.start.map.clone()
    }
}
fn other_map(p: &Project, c: &Ctx, a: &A) -> String {
    let from = a.get("map");
    let parent = p.map(from).map(|m| m.parent.as_str()).unwrap_or("");
    p.maps
        .iter()
        .find(|m| m.id != from && m.parent == from)
        .or_else(|| p.map(parent))
        .or_else(|| p.maps.iter().find(|m| m.id != from))
        .map(|m| m.id.clone())
        .unwrap_or_else(|| here_map(p, c, a))
}
fn first_class(p: &Project, _: &Ctx, _: &A) -> String {
    p.classes.first().map(|c| c.id.clone()).unwrap_or_default()
}
fn first_item(p: &Project, _: &Ctx, _: &A) -> String {
    p.items.iter().find(|i| i.kind == ItemKind::Heal).or(p.items.first()).map(|i| i.id.clone()).unwrap_or_default()
}
fn shop_items(p: &Project, _: &Ctx, _: &A) -> String {
    p.items.iter().filter(|i| i.kind != ItemKind::Key && i.price > 0).take(3).map(|i| i.id.as_str()).collect::<Vec<_>>().join(", ")
}
fn two_enemies(p: &Project, _: &Ctx, _: &A) -> String {
    p.enemies.first().map(|e| format!("{0}, {0}", e.id)).unwrap_or_default()
}
fn tpl_map(a: &A) -> Option<Map> {
    let t = a.get("tpl");
    presets::map_template(t, "x").and_then(|s| format::parse(&s).ok()).and_then(|mut p| p.maps.pop())
}
fn tpl_w(_: &Project, _: &Ctx, a: &A) -> String {
    tpl_map(a).map(|m| m.w).unwrap_or(20).to_string()
}
fn tpl_h(_: &Project, _: &Ctx, a: &A) -> String {
    tpl_map(a).map(|m| m.h).unwrap_or(15).to_string()
}
fn tpl_kind(_: &Project, _: &Ctx, a: &A) -> String {
    format::map_kind(tpl_map(a).map(|m| m.kind).unwrap_or(MapKind::Regione)).into()
}
fn parent_map(p: &Project, c: &Ctx, _: &A) -> String {
    p.map(&c.map).map(|m| m.id.clone()).unwrap_or_default()
}
fn mood_bpm(_: &Project, _: &Ctx, a: &A) -> String {
    MOODS.iter().find(|m| m.0 == a.get("mood")).map(|m| m.2).unwrap_or(120).to_string()
}
fn intro_yes(p: &Project, _: &Ctx, _: &A) -> String {
    if p.game.intro.is_empty() { "si" } else { "no" }.into()
}
fn cur_style(p: &Project, _: &Ctx, _: &A) -> String {
    format::style_text(p.game.style).into()
}

// ------------------------------------------------------------------ procedure

pub const PROCS: &[Proc] = &[
    Proc {
        id: "gioco",
        name: "Nuovo gioco",
        desc: "Un gioco completo da cui partire: genere, stile e nome",
        asks: &[
            a("title", "Come si chiama il gioco?", Q::Text, "Il mio gioco"),
            a("genre", "Che genere di gioco?", Q::Choice(Src::Fixed(GENRES)), "classico"),
            af("style", "Che stile grafico?", Q::Choice(Src::Styles), cur_style),
        ],
        build: b_game,
    },
    Proc {
        id: "personaggio",
        name: "Personaggio",
        desc: "Un eroe o un compagno di viaggio",
        asks: &[
            a("name", "Come si chiama?", Q::Text, "Marco"),
            af("class", "Che classe ha?", Q::Choice(Src::Classes), first_class),
            a("look", "Che aspetto ha?", Q::Choice(Src::Looks), "eroe"),
            a("party", "È nel gruppo fin dall'inizio?", Q::YesNo, "no"),
            a("bio", "Due parole su di lui o lei (facoltativo)", Q::Text, ""),
        ],
        build: b_actor,
    },
    Proc {
        id: "classe",
        name: "Classe",
        desc: "Un mestiere per i personaggi: statistiche e abilità",
        asks: &[
            a("name", "Come si chiama la classe?", Q::Text, "Cavaliere"),
            a("hp", "Punti vita (PV)", Q::Num(1, 999), "30"),
            a("mp", "Punti magia (PM)", Q::Num(0, 999), "8"),
            a("atk", "Attacco", Q::Num(0, 99), "6"),
            a("def", "Difesa", Q::Num(0, 99), "4"),
            a("mag", "Magia", Q::Num(0, 99), "3"),
            a("spd", "Velocità", Q::Num(0, 99), "4"),
            a("skills", "Abilità (separate da virgole, facoltativo)", Q::List(Src::Skills), ""),
        ],
        build: b_class,
    },
    Proc {
        id: "nemico",
        name: "Nemico",
        desc: "Un mostro da combattere",
        asks: &[
            a("name", "Come si chiama il nemico?", Q::Text, "Ratto gigante"),
            a("look", "Che aspetto ha?", Q::Choice(Src::Looks), "slime"),
            a("hp", "Punti vita (PV)", Q::Num(1, 9999), "20"),
            a("atk", "Attacco", Q::Num(0, 999), "6"),
            a("def", "Difesa", Q::Num(0, 999), "2"),
            a("spd", "Velocità", Q::Num(0, 99), "3"),
            a("xp", "Esperienza che dà", Q::Num(0, 9999), "5"),
            a("gold", "Monete che lascia", Q::Num(0, 9999), "4"),
            a("drop", "Oggetto che lascia (facoltativo)", Q::Choice(Src::ItemsNone), ""),
        ],
        build: b_enemy,
    },
    Proc {
        id: "gruppo",
        name: "Gruppo di nemici",
        desc: "Nemici che combattono insieme",
        asks: &[
            a("name", "Come si chiama il gruppo?", Q::Text, "Pattuglia"),
            af("enemies", "Quali nemici? (separati da virgole)", Q::List(Src::Enemies), two_enemies),
            a("flee", "Si può fuggire?", Q::YesNo, "si"),
        ],
        build: b_troop,
    },
    Proc {
        id: "oggetto",
        name: "Oggetto",
        desc: "Pozioni, armi, armature, chiavi",
        asks: &[
            a("name", "Come si chiama l'oggetto?", Q::Text, "Erba medica"),
            a("kind", "Che tipo di oggetto?", Q::Choice(Src::Fixed(ITEM_KINDS)), "heal"),
            a("power", "Quanto è forte? (PV curati, attacco in più...)", Q::Num(0, 999), "30"),
            a("price", "Quanto costa?", Q::Num(0, 99999), "20"),
            a("desc", "Descrizione (facoltativo)", Q::Text, ""),
        ],
        build: b_item,
    },
    Proc {
        id: "abilita",
        name: "Abilità",
        desc: "Un colpo speciale, una magia o una cura",
        asks: &[
            a("name", "Come si chiama l'abilità?", Q::Text, "Fulmine"),
            a("kind", "Che tipo?", Q::Choice(Src::Fixed(SKILL_KINDS)), "magic"),
            a("mp", "Quanti PM costa?", Q::Num(0, 99), "5"),
            a("power", "Potenza", Q::Num(0, 999), "18"),
            a("target", "Chi colpisce?", Q::Choice(Src::Fixed(TARGETS)), "uno"),
            a("class", "Quale classe la impara? (facoltativo)", Q::Choice(Src::ClassesNone), ""),
        ],
        build: b_skill,
    },
    Proc {
        id: "mappa",
        name: "Mappa",
        desc: "Un luogo nuovo da un modello pronto",
        asks: &[
            a("name", "Come si chiama il luogo?", Q::Text, "Bosco"),
            a("tpl", "Da quale modello parto?", Q::Choice(Src::Templates), "foresta"),
            af("w", "Larghezza (celle)", Q::Num(4, 256), tpl_w),
            af("h", "Altezza (celle)", Q::Num(4, 256), tpl_h),
            af("kind", "Che tipo di luogo è?", Q::Choice(Src::Fixed(MAP_KINDS)), tpl_kind),
            af("parent", "Dentro quale mappa sta?", Q::Choice(Src::MapsNone), parent_map),
        ],
        build: b_map,
    },
    Proc {
        id: "png",
        name: "Png che parla",
        desc: "Un abitante che dice qualcosa quando gli parli",
        asks: &[
            af("map", "In quale mappa?", Q::Choice(Src::Maps), here_map),
            a("at", "In quale cella? (x y)", Q::Pos("map"), ""),
            a("name", "Come si chiama?", Q::Text, "Anziano"),
            a("look", "Che aspetto ha?", Q::Choice(Src::Looks), "vecchio"),
            a("say", "Cosa dice?", Q::Text, "Benvenuto, viaggiatore!"),
            a("then", "E poi? (in italiano, facoltativo: es. dai una pozione)", Q::Phrases, ""),
        ],
        build: b_npc,
    },
    Proc {
        id: "negozio",
        name: "Negozio",
        desc: "Un mercante che vende oggetti",
        asks: &[
            af("map", "In quale mappa?", Q::Choice(Src::Maps), here_map),
            a("at", "In quale cella? (x y)", Q::Pos("map"), ""),
            a("name", "Come si chiama il mercante?", Q::Text, "Mercante"),
            a("look", "Che aspetto ha?", Q::Choice(Src::Looks), "mercante"),
            af("items", "Cosa vende? (separati da virgole)", Q::List(Src::Items), shop_items),
            a("say", "Cosa dice?", Q::Text, "Benvenuto nella mia bottega!"),
        ],
        build: b_shop,
    },
    Proc {
        id: "porta",
        name: "Porta tra mappe",
        desc: "Un passaggio da una mappa all'altra (anche al ritorno)",
        asks: &[
            af("map", "Da quale mappa?", Q::Choice(Src::Maps), here_map),
            a("at", "Dove sta la porta? (x y)", Q::Pos("map"), ""),
            af("to", "Verso quale mappa?", Q::Choice(Src::Maps), other_map),
            a("to_at", "Dove arrivi (o dove sta la porta del ritorno)? (x y)", Q::Pos("to"), ""),
            a("back", "Metto anche la porta per tornare?", Q::YesNo, "si"),
        ],
        build: b_door,
    },
    Proc {
        id: "forziere",
        name: "Forziere",
        desc: "Un forziere con un premio dentro",
        asks: &[
            af("map", "In quale mappa?", Q::Choice(Src::Maps), here_map),
            a("at", "In quale cella? (x y)", Q::Pos("map"), ""),
            af("item", "Cosa contiene?", Q::Choice(Src::Items), first_item),
            a("n", "Quanti?", Q::Num(1, 99), "1"),
        ],
        build: b_chest,
    },
    Proc {
        id: "cartello",
        name: "Cartello",
        desc: "Un cartello da leggere",
        asks: &[
            af("map", "In quale mappa?", Q::Choice(Src::Maps), here_map),
            a("at", "In quale cella? (x y)", Q::Pos("map"), ""),
            a("text", "Cosa c'è scritto?", Q::Text, "Benvenuti!"),
        ],
        build: b_sign,
    },
    Proc {
        id: "evento",
        name: "Evento in italiano",
        desc: "Cosa succede, scritto con frasi semplici",
        asks: &[
            a("name", "Come lo chiamo?", Q::Text, "evento"),
            a("start", "Quando parte?", Q::Choice(Src::Fixed(STARTS)), "passa"),
            af("map", "In quale mappa?", Q::Choice(Src::Maps), here_map),
            a("at", "In quale cella? (x y, se serve)", Q::Pos("map"), ""),
            a("cmds", "Cosa succede? (frasi in italiano)", Q::Phrases, "dice 'Attento!'. trema lo schermo"),
        ],
        build: b_event,
    },
    Proc {
        id: "cutscene",
        name: "Cutscene",
        desc: "Una scena da guardare: dialoghi, musica, effetti",
        asks: &[
            a("name", "Come la chiamo?", Q::Text, "intro"),
            a("cmds", "Cosa succede? (frasi in italiano)", Q::Phrases, "lo schermo diventa nero. dice 'Tanto tempo fa...'. torna la luce"),
            af("intro", "Parte all'inizio del gioco?", Q::YesNo, intro_yes),
        ],
        build: b_cut,
    },
    Proc {
        id: "blocco",
        name: "Blocco",
        desc: "Posa un pezzo pronto: casa, albero grande, laghetto...",
        asks: &[
            a("piece", "Quale blocco?", Q::Choice(Src::Pieces), "casetta"),
            af("map", "In quale mappa?", Q::Choice(Src::Maps), here_map),
            a("at", "Angolo in alto a sinistra (x y)", Q::Pos("map"), ""),
        ],
        build: b_piece,
    },
    Proc {
        id: "suono",
        name: "Suono",
        desc: "Un effetto sonoro sintetizzato",
        asks: &[
            a("kind", "Che suono?", Q::Choice(Src::Fixed(SOUND_CH)), "moneta"),
            a("name", "Come lo chiamo?", Q::Text, ""),
            a("vol", "Volume (0-15)", Q::Num(0, 15), "10"),
        ],
        build: b_sound,
    },
    Proc {
        id: "canzone",
        name: "Canzone",
        desc: "Una musica originale da un umore",
        asks: &[
            a("name", "Come si chiama?", Q::Text, "Tema"),
            a("mood", "Che umore ha?", Q::Choice(Src::Fixed(MOOD_CH)), "allegra"),
            af("bpm", "Velocità (battiti al minuto)", Q::Num(40, 240), mood_bpm),
            a("map", "Suona in una mappa? (facoltativo)", Q::Choice(Src::MapsNone), ""),
        ],
        build: b_song,
    },
];

/// Procedure che corrispondono a `q` (nome, id, descrizione), nell'ordine della tabella.
pub fn filter(qs: &str) -> Vec<usize> {
    let f = fold(qs.trim());
    PROCS.iter().enumerate().filter(|(_, p)| f.is_empty() || fold(p.name).contains(&f) || p.id.contains(&f) || fold(p.desc).contains(&f)).map(|(i, _)| i).collect()
}

pub fn find_proc(id: &str) -> Option<usize> {
    let f = fold(id);
    PROCS.iter().position(|p| p.id == f || fold(p.name) == f)
}

// ------------------------------------------------------------------ stato della procedura

/// Una procedura in corso: domanda corrente e risposte date.
#[derive(Clone, Debug)]
pub struct Wizard {
    pub proc: usize,
    pub step: usize,
    pub vals: Vec<String>,
}

impl Wizard {
    pub fn new(p: &Project, ctx: &Ctx, proc: usize) -> Wizard {
        let mut w = Wizard { proc, step: 0, vals: vec![String::new(); PROCS[proc].asks.len()] };
        w.fill(p, ctx);
        w
    }

    pub fn def(&self) -> &'static Proc {
        &PROCS[self.proc]
    }

    pub fn ask(&self) -> Option<&'static Ask> {
        self.def().asks.get(self.step)
    }

    pub fn done(&self) -> bool {
        self.step >= self.def().asks.len()
    }

    fn answers(&self) -> A<'_> {
        A { asks: self.def().asks, vals: &self.vals }
    }

    /// Valore predefinito della domanda `i` (dipende dalle risposte prima).
    pub fn default_of(&self, p: &Project, ctx: &Ctx, i: usize) -> String {
        let ask = &self.def().asks[i];
        let a = A { asks: self.def().asks, vals: &self.vals[..i] };
        let d = match ask.def {
            Def::S(s) => s.to_string(),
            Def::F(f) => f(p, ctx, &a),
        };
        match ask.q {
            Q::Pos(k) => {
                let mid = a.get(k);
                match p.map(mid) {
                    Some(m) if m.id == ctx.map && (ctx.x as i32) < m.w as i32 && (ctx.y as i32) < m.h as i32 => format!("{} {}", ctx.x, ctx.y),
                    Some(m) => {
                        let s = spot(p, m);
                        format!("{} {}", s.0, s.1)
                    }
                    None => "0 0".into(),
                }
            }
            Q::Choice(s) if d.is_empty() => options(p, s).first().map(|o| o.0.clone()).filter(|_| !matches!(s, Src::ItemsNone | Src::MapsNone | Src::ClassesNone)).unwrap_or_default(),
            _ => d,
        }
    }

    /// Mette il valore predefinito nella domanda corrente se è vuota.
    pub fn fill(&mut self, p: &Project, ctx: &Ctx) {
        if self.step < self.vals.len() && self.vals[self.step].is_empty() {
            self.vals[self.step] = self.default_of(p, ctx, self.step);
        }
    }

    /// Scelte della domanda corrente.
    pub fn options(&self, p: &Project) -> Vec<(String, String)> {
        match self.ask().map(|a| a.q) {
            Some(Q::Choice(s)) | Some(Q::List(s)) => options(p, s),
            Some(Q::YesNo) => vec![("si".into(), "Sì".into()), ("no".into(), "No".into())],
            _ => Vec::new(),
        }
    }

    /// Risponde alla domanda corrente (vuoto = valore predefinito) e passa alla seguente.
    pub fn answer(&mut self, p: &Project, ctx: &Ctx, s: &str) -> Result<(), String> {
        let Some(ask) = self.ask() else { return Ok(()) };
        let s = if s.trim().is_empty() { self.default_of(p, ctx, self.step) } else { s.trim().to_string() };
        let v = check_answer(p, ctx, ask, &s, &self.vals[..self.step], self.def().asks)?;
        self.vals[self.step] = v;
        self.step += 1;
        // Le risposte dopo questa ripartono dai loro valori predefiniti.
        for x in self.vals.iter_mut().skip(self.step) {
            x.clear();
        }
        self.fill(p, ctx);
        Ok(())
    }

    /// Torna alla domanda prima.
    pub fn back(&mut self) -> bool {
        if self.step == 0 {
            return false;
        }
        self.step -= 1;
        true
    }

    /// Risultato con le risposte date e i predefiniti per le altre (anteprima o fine).
    pub fn build(&self, p: &Project, ctx: &Ctx) -> Result<Built, String> {
        let mut w = self.clone();
        while w.step < w.vals.len() {
            w.fill(p, ctx);
            let v = w.vals[w.step].clone();
            w.vals[w.step] = check_answer(p, ctx, &w.def().asks[w.step], &v, &w.vals[..w.step], w.def().asks)?;
            w.step += 1;
        }
        (self.def().build)(p, ctx, &w.answers())
    }
}

/// Controlla e normalizza una risposta.
fn check_answer(p: &Project, ctx: &Ctx, ask: &Ask, s: &str, before: &[String], asks: &'static [Ask]) -> Result<String, String> {
    let a = A { asks, vals: before };
    match ask.q {
        Q::Text => Ok(s.into()),
        Q::Num(lo, hi) => {
            let n: i32 = s.trim().parse().map_err(|_| format!("serve un numero da {lo} a {hi}"))?;
            if n < lo || n > hi {
                return Err(format!("serve un numero da {lo} a {hi}"));
            }
            Ok(n.to_string())
        }
        Q::YesNo => match fold(s).as_str() {
            "si" | "s" | "yes" | "ok" | "1" => Ok("si".into()),
            "no" | "n" | "0" => Ok("no".into()),
            _ => Err("rispondi sì o no".into()),
        },
        Q::Choice(src) => {
            let o = options(p, src);
            pick(&o, s).ok_or_else(|| format!("non trovo «{s}»: scegli dalla lista"))
        }
        Q::List(src) => {
            let o = options(p, src);
            let mut out = Vec::new();
            for part in s.split([',', ';']).flat_map(|x| x.split(" e ")) {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                let (n, name) = match part.split_once(' ') {
                    Some((n, rest)) if n.parse::<u8>().is_ok() => (n.parse::<usize>().unwrap().clamp(1, 8), rest),
                    _ => (1, part),
                };
                let v = pick(&o, name).ok_or_else(|| format!("non trovo «{name}»"))?;
                for _ in 0..n {
                    out.push(v.clone());
                }
            }
            Ok(out.join(", "))
        }
        Q::Pos(k) => {
            let m = p.map(a.get(k)).ok_or("prima scegli la mappa")?;
            let t = s.replace(',', " ");
            let ns: Vec<i32> = t.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if ns.len() < 2 {
                return Err("scrivi due numeri: colonna e riga (es. 5 4)".into());
            }
            if ns[0] < 0 || ns[1] < 0 || ns[0] >= m.w as i32 || ns[1] >= m.h as i32 {
                return Err(format!("fuori dalla mappa ({}x{})", m.w, m.h));
            }
            Ok(format!("{} {}", ns[0], ns[1]))
        }
        Q::Phrases => {
            if s.trim().is_empty() {
                return Ok(String::new());
            }
            nl::commands(p, ctx, s)?;
            Ok(s.into())
        }
    }
}

// ------------------------------------------------------------------ costruzione

fn name_or(a: &A, k: &str, d: &str) -> String {
    let s = a.get(k).trim();
    if s.is_empty() {
        d.into()
    } else {
        s.into()
    }
}

fn the_map<'a>(p: &'a Project, a: &A, k: &str) -> Result<(usize, &'a Map), String> {
    let id = a.get(k);
    let i = find(&p.maps, id).ok_or_else(|| format!("la mappa «{id}» non esiste"))?;
    Ok((i, &p.maps[i]))
}

/// Mappa con un oggetto in più (sostituisce quello sulla stessa cella).
fn map_with(m: &Map, th: Thing) -> String {
    let mut m = m.clone();
    m.things.retain(|t| t.x != th.x || t.y != th.y);
    m.things.push(th);
    let mut o = String::new();
    format::write_map(&mut o, &m);
    o
}

/// Righe di comandi dalle frasi (chi parla = `who`).
fn phrases(p: &Project, ctx: &Ctx, s: &str, who: &str) -> Result<(Vec<String>, String), String> {
    if s.trim().is_empty() {
        return Ok((Vec::new(), String::new()));
    }
    let c = Ctx { who: who.into(), event: String::new(), ..ctx.clone() };
    let (l, e) = nl::commands(p, &c, s)?;
    Ok((l, e.concat()))
}

fn event_block(id: &str, kw: &str, lines: &[String]) -> String {
    let mut s = format!("{kw} {id}\n");
    for l in lines {
        s.push_str("  ");
        s.push_str(l);
        s.push('\n');
    }
    s.push_str("end\n");
    s
}

fn built(text: String, say: String) -> Result<Built, String> {
    Ok(Built { text, say, replace: false })
}

fn b_game(_: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let title = name_or(a, "title", "Il mio gioco");
    let genre = a.get("genre");
    let (second, battle) = match genre {
        "dungeon" => ("grotta", "turni"),
        "azione" => ("foresta", "atb"),
        _ => ("foresta", "turni"),
    };
    let mut s = presets::starter(&title).replacen("battle=turni", &format!("battle={battle}"), 1);
    let st = a.get("style");
    if !st.is_empty() && st != "vettoriale" {
        s = s.replacen(" gold=", &format!(" style={st} gold="), 1);
    }
    let mut tpl = presets::map_template(second, second).unwrap_or_default();
    if genre == "avventura" {
        tpl = tpl.replace(" rate=14", "").replace(" troop=slimes", "");
    }
    s.push_str(&tpl);
    s.push('\n');
    // Collegamenti: casa a sinistra, uscita in basso verso il secondo luogo.
    let (gate, back) = if second == "grotta" { ("10 9", "grotta:10,8") } else { ("9 9", "foresta:9,8") };
    let mut p = format::parse(&s).map_err(|e| e.msg)?;
    let doors = format!(
        "door villaggio 3 4 -> casa:4,5\ndoor villaggio 7 12 -> {back}\ndoor casa 4 6 -> villaggio:3,5\ndoor {second} {gate} -> villaggio:7,11\n",
    );
    for l in doors.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        let m = p.map_mut(w[1]).ok_or("modello mancante")?;
        let to = format::parse_loc(w[5])?;
        m.things.push(Thing::new(w[2].parse().unwrap_or(0), w[3].parse().unwrap_or(0), ThingKind::Door { to }));
    }
    // Una piccola missione: la gemma nel secondo luogo, l'anziano che la aspetta.
    let (cx, cy) = if second == "grotta" { (17, 6) } else { (17, 7) };
    let gem = "item gemma \"Gemma di luce\" kind=key desc=\"Brilla anche al buio.\"\n";
    let ev = "event anziano\n  if item gemma\n    say Anziano \"La gemma! Hai salvato il villaggio.\"\n    win\n  else\n    say Anziano \"Trova la gemma di luce, oltre il sentiero a sud.\"\n  end\nend\n";
    format::merge(&mut p, gem).map_err(|e| e.msg)?;
    format::merge(&mut p, ev).map_err(|e| e.msg)?;
    p.map_mut(second).unwrap().things.push(Thing::new(cx, cy, ThingKind::Chest { item: "gemma".into(), n: 1 }));
    p.map_mut("villaggio").unwrap().things.push(Thing::new(5, 8, ThingKind::Npc { look: "vecchio".into(), name: "Anziano".into(), event: "anziano".into() }));
    Ok(Built { text: format::write(&p), say: format!("Nuovo gioco «{title}» ({})", GENRES.iter().find(|g| g.0 == genre).map(|g| g.1).unwrap_or(genre)), replace: true })
}

fn b_actor(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Marco");
    let id = fresh(p, "actor", &name);
    let mut o = format!("actor {id} {}", q(&name));
    if !a.get("class").is_empty() {
        o.push_str(&format!(" class={}", a.get("class")));
    }
    o.push_str(&format!(" look={}\n", a.get("look")));
    if !a.get("bio").trim().is_empty() {
        o.push_str(&format!("  bio {}\n", q(a.get("bio").trim())));
    }
    o.push_str("end\n");
    if a.yes("party") {
        let mut party = p.game.party.clone();
        party.push(id.clone());
        o.push_str(&format!("game party={}\n", party.join(",")));
    }
    built(o, format!("Nuovo personaggio «{name}» ({id})"))
}

fn b_class(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Cavaliere");
    let id = fresh(p, "class", &name);
    let skills: Vec<String> = a.list("skills");
    let c = Class { id: id.clone(), name: name.clone(), hp: a.num("hp"), mp: a.num("mp"), atk: a.num("atk"), def: a.num("def"), mag: a.num("mag"), spd: a.num("spd"), skills };
    let mut o = String::new();
    format::write_class(&mut o, &c);
    built(o, format!("Nuova classe «{name}» ({id})"))
}

fn b_enemy(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Ratto gigante");
    let e = Enemy {
        id: fresh(p, "enemy", &name),
        name: name.clone(),
        hp: a.num("hp").max(1),
        atk: a.num("atk"),
        def: a.num("def"),
        mag: 0,
        spd: a.num("spd"),
        xp: a.num("xp") as u32,
        gold: a.num("gold") as u32,
        look: a.get("look").into(),
        drop: a.get("drop").into(),
        skills: Vec::new(),
    };
    let mut o = String::new();
    format::write_enemy(&mut o, &e);
    built(o, format!("Nuovo nemico «{name}» ({})", e.id))
}

fn b_troop(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Pattuglia");
    let id = fresh(p, "troop", &name);
    let mut list = a.list("enemies");
    list.truncate(8);
    if list.is_empty() {
        return Err("servono dei nemici".into());
    }
    let o = format!("troop {id} {}{}\n", list.join(" "), if a.yes("flee") { "" } else { " flee=no" });
    built(o, format!("Nuovo gruppo «{id}»: {}", list.join(", ")))
}

fn b_item(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Erba medica");
    let id = fresh(p, "item", &name);
    let kind = a.get("kind");
    let pw = a.num("power");
    let desc = match a.get("desc").trim() {
        "" => match kind {
            "heal" => format!("Cura {pw} PV."),
            "mana" => format!("Ridà {pw} PM."),
            "revive" => "Rialza un alleato a terra.".into(),
            "weapon" => format!("+{pw} attacco."),
            "armor" => format!("+{pw} difesa."),
            _ => "Un oggetto importante.".into(),
        },
        d => d.into(),
    };
    let o = format!("item {id} {} kind={kind} power={pw} price={} desc={}\n", q(&name), a.num("price"), q(&desc));
    built(o, format!("Nuovo oggetto «{name}» ({id}): {desc}"))
}

fn b_skill(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Fulmine");
    let id = fresh(p, "skill", &name);
    let mut o = format!("skill {id} {} kind={} mp={} power={}{}\n", q(&name), a.get("kind"), a.num("mp"), a.num("power"), if a.get("target") == "tutti" { " target=all" } else { "" });
    if let Some(c) = p.class(a.get("class")) {
        let mut c = c.clone();
        c.skills.push(id.clone());
        format::write_class(&mut o, &c);
    }
    built(o, format!("Nuova abilità «{name}» ({id})"))
}

fn b_map(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Bosco");
    let id = fresh(p, "map", &name);
    let mut m = presets::map_template(a.get("tpl"), &id).and_then(|s| format::parse(&s).ok()).and_then(|mut x| x.maps.pop()).unwrap_or_else(|| Map::new(&id, 20, 15, b'.'));
    m.name = name.clone();
    let (w, h) = (a.num("w").clamp(4, 256) as u16, a.num("h").clamp(4, 256) as u16);
    if (w, h) != (m.w, m.h) {
        let fill = match m.tile(1, 1) {
            Some(c @ (b'g' | b'=' | b'w')) => c,
            _ => b'.',
        };
        m.resize(w, h, fill);
    }
    let mut o = String::new();
    format::write_map(&mut o, &m);
    // Tipo e genitore: si riscrivono sulla riga della mappa.
    let head = o.lines().next().unwrap_or("").to_string();
    let mut nh = format!("map {id} {} kind={}", q(&name), a.get("kind"));
    if !a.get("parent").is_empty() {
        nh.push_str(&format!(" parent={}", a.get("parent")));
    }
    for kv in head.split_whitespace().filter(|w| w.starts_with("view=") || w.starts_with("troop=") || w.starts_with("rate=") || w.starts_with("music=")) {
        nh.push(' ');
        nh.push_str(kv);
    }
    let o = o.replacen(&head, &nh, 1);
    built(o, format!("Nuova mappa «{name}» ({id}) {w}x{h}: la trovi nel Mondo"))
}

fn npc_common(p: &Project, ctx: &Ctx, a: &A, extra_lines: Vec<String>, extra: String, what: &str) -> Result<Built, String> {
    let (_, m) = the_map(p, a, "map")?;
    let (x, y) = a.pos("at");
    let name = name_or(a, "name", "Anziano");
    let id = fresh(p, "event", &name);
    let mut lines = vec![format!("say {} {}", q(&name), q(a.get("say")))];
    lines.extend(extra_lines);
    let (more, more_extra) = phrases(p, ctx, a.get("then"), &name)?;
    lines.extend(more);
    let mut o = extra;
    o.push_str(&more_extra);
    o.push_str(&event_block(&id, "event", &lines));
    o.push_str(&map_with(m, Thing::new(x, y, ThingKind::Npc { look: a.get("look").into(), name: name.clone(), event: id.clone() })));
    built(o, format!("{what} «{name}» in «{}» {x},{y}", m.name))
}

fn b_npc(p: &Project, ctx: &Ctx, a: &A) -> Result<Built, String> {
    npc_common(p, ctx, a, Vec::new(), String::new(), "Png")
}

fn b_shop(p: &Project, ctx: &Ctx, a: &A) -> Result<Built, String> {
    let items = a.list("items");
    if items.is_empty() {
        return Err("cosa vende il mercante?".into());
    }
    npc_common(p, ctx, a, vec![format!("shop {}", items.join(" "))], String::new(), "Negozio di")
}

/// Cella calpestabile vicina a (x, y), per arrivare accanto a una porta e non sopra.
fn beside(p: &Project, m: &Map, x: u16, y: u16) -> (u16, u16) {
    for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
        if m.tile(nx, ny).map(|c| !p.solid(c)).unwrap_or(false) && m.thing_at(nx as u16, ny as u16).is_none() {
            return (nx as u16, ny as u16);
        }
    }
    (x, y)
}

fn b_door(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let (_, from) = the_map(p, a, "map")?;
    let (_, to) = the_map(p, a, "to")?;
    let (x, y) = a.pos("at");
    let (tx, ty) = a.pos("to_at");
    let back = a.yes("back") && from.id != to.id;
    let arrive = if back { beside(p, to, tx, ty) } else { (tx, ty) };
    let mut o = map_with(from, Thing::new(x, y, ThingKind::Door { to: Loc { map: to.id.clone(), x: arrive.0, y: arrive.1 } }));
    if back {
        let ret = beside(p, from, x, y);
        o.push_str(&map_with(to, Thing::new(tx, ty, ThingKind::Door { to: Loc { map: from.id.clone(), x: ret.0, y: ret.1 } })));
    }
    built(o, format!("Porta da «{}» {x},{y} a «{}»{}", from.name, to.name, if back { " e ritorno" } else { "" }))
}

fn b_chest(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let (_, m) = the_map(p, a, "map")?;
    let (x, y) = a.pos("at");
    let item = a.get("item");
    if p.item(item).is_none() {
        return Err("scegli un oggetto".into());
    }
    let n = a.num("n").clamp(1, 99) as u16;
    built(map_with(m, Thing::new(x, y, ThingKind::Chest { item: item.into(), n })), format!("Forziere in «{}» {x},{y}: {n} {item}", m.name))
}

fn b_sign(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let (_, m) = the_map(p, a, "map")?;
    let (x, y) = a.pos("at");
    let id = fresh(p, "event", &format!("cartello_{}", m.id));
    let mut o = event_block(&id, "event", &[format!("say \"\" {}", q(a.get("text")))]);
    o.push_str(&map_with(m, Thing::new(x, y, ThingKind::Sign { event: id.clone() })));
    built(o, format!("Cartello in «{}» {x},{y}", m.name))
}

fn b_event(p: &Project, ctx: &Ctx, a: &A) -> Result<Built, String> {
    let (_, m) = the_map(p, a, "map")?;
    let (x, y) = a.pos("at");
    let id = fresh(p, "event", &slug(&name_or(a, "name", "evento")));
    let (lines, extra) = phrases(p, ctx, a.get("cmds"), "")?;
    if lines.is_empty() {
        return Err("scrivi cosa succede, es.: dice 'Ciao'. dai una pozione".into());
    }
    let mut o = extra;
    o.push_str(&event_block(&id, "event", &lines));
    let say = match a.get("start") {
        "entra" if m.on_enter.is_empty() => {
            let mut mm = m.clone();
            mm.on_enter = id.clone();
            format::write_map(&mut o, &mm);
            format!("Evento «{id}»: parte entrando in «{}»", m.name)
        }
        "entra" => {
            // C'era già un evento d'entrata: i comandi nuovi si aggiungono a quello.
            o = String::new();
            let mut s = format::entry(p, "event", &m.on_enter).unwrap_or_default();
            s.truncate(s.len().saturating_sub(4));
            for l in &lines {
                s.push_str("  ");
                s.push_str(l);
                s.push('\n');
            }
            s.push_str("end\n");
            o.push_str(&s);
            format!("Aggiunto all'entrata di «{}» (evento «{}»)", m.name, m.on_enter)
        }
        "passa" => {
            o.push_str(&map_with(m, Thing::new(x, y, ThingKind::Trigger { event: id.clone() })));
            format!("Evento «{id}»: parte camminando su {x},{y} in «{}»", m.name)
        }
        "cartello" => {
            o.push_str(&map_with(m, Thing::new(x, y, ThingKind::Sign { event: id.clone() })));
            format!("Evento «{id}»: cartello in {x},{y} in «{}»", m.name)
        }
        _ => format!("Evento «{id}» (collegalo a un png, un cartello o una mappa)"),
    };
    built(o, say)
}

fn b_cut(p: &Project, ctx: &Ctx, a: &A) -> Result<Built, String> {
    let id = fresh(p, "cutscene", &slug(&name_or(a, "name", "scena")));
    let (lines, extra) = phrases(p, ctx, a.get("cmds"), "")?;
    let mut o = extra;
    o.push_str(&event_block(&id, "cutscene", &lines));
    if a.yes("intro") {
        o.push_str(&format!("game intro={id}\n"));
    }
    built(o, format!("Cutscene «{id}»{}", if a.yes("intro") { " all'inizio del gioco" } else { "" }))
}

fn b_piece(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let pc = p.piece(a.get("piece")).ok_or("scegli un blocco")?;
    let (_, m) = the_map(p, a, "map")?;
    let (x, y) = a.pos("at");
    let mut mm = m.clone();
    mm.stamp(&pc, x as i32, y as i32);
    let mut o = String::new();
    format::write_map(&mut o, &mm);
    built(o, format!("{} posato in «{}» {x},{y}", pc.name, m.name))
}

fn b_sound(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let kind = a.get("kind");
    let id = fresh(p, "sound", &name_or(a, "name", kind));
    built(sound_text(&id, kind, a.num("vol") as u8), format!("Nuovo suono «{id}»: in un evento scrivi «suona il suono {id}»"))
}

fn b_song(p: &Project, _: &Ctx, a: &A) -> Result<Built, String> {
    let name = name_or(a, "name", "Tema");
    let id = fresh(p, "song", &name);
    let mut o = song_text(&id, &name, a.get("mood"), a.num("bpm"));
    let mut say = format!("Nuova canzone «{name}» ({id})");
    if let Some(m) = p.map(a.get("map")) {
        let mut m = m.clone();
        m.music = id.clone();
        format::write_map(&mut o, &m);
        say.push_str(&format!(", suona in «{}»", m.name));
    }
    built(o, say)
}

/// Descrizione delle procedure per MCP: domande, tipi, scelte e predefiniti.
pub fn describe_all(p: &Project, ctx: &Ctx) -> String {
    let mut s = String::from("PROCEDURE GUIDATE / GUIDED WIZARDS\nCall `wizards` with id and answers {key: value} to build (and apply=true to save). Missing answers use the default.\n\n");
    for pr in PROCS {
        s.push_str(&format!("{} — {}: {}\n", pr.id, pr.name, pr.desc));
        let w = Wizard { proc: find_proc(pr.id).unwrap_or(0), step: 0, vals: vec![String::new(); pr.asks.len()] };
        let mut w2 = w.clone();
        for (i, ask) in pr.asks.iter().enumerate() {
            w2.step = i;
            w2.fill(p, ctx);
            let t = match ask.q {
                Q::Text => "testo".to_string(),
                Q::Num(a, b) => format!("numero {a}..{b}"),
                Q::Choice(_) => "scelta".into(),
                Q::List(_) => "lista separata da virgole".into(),
                Q::YesNo => "si/no".into(),
                Q::Pos(k) => format!("cella \"x y\" nella mappa '{k}'"),
                Q::Phrases => "frasi in italiano (vedi natural)".into(),
            };
            s.push_str(&format!("  {} ({t}): {} [predefinito: {}]", ask.key, ask.label, w2.vals[i]));
            if let Q::Choice(src) | Q::List(src) = ask.q {
                let o = options(p, src);
                let v: Vec<String> = o.iter().take(16).map(|(a, b)| if a.is_empty() { "\"\"".into() } else if fold(a) == fold(b) { a.clone() } else { format!("{a}={b}") }).collect();
                s.push_str(&format!(" scelte: {}{}", v.join(", "), if o.len() > 16 { ", …" } else { "" }));
            }
            s.push('\n');
            let v = w2.vals[i].clone();
            w2.vals[i] = check_answer(p, ctx, ask, &v, &w2.vals[..i], pr.asks).unwrap_or(v);
        }
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn faro() -> Project {
        format::parse(include_str!("../games/faro.hgame")).unwrap()
    }

    #[test]
    fn every_wizard_builds_with_defaults() {
        let p = faro();
        let ctx = Ctx { map: "villaggio".into(), x: 4, y: 4, ..Default::default() };
        for (i, pr) in PROCS.iter().enumerate() {
            let w = Wizard::new(&p, &ctx, i);
            let b = w.build(&p, &ctx).unwrap_or_else(|e| panic!("{}: {e}", pr.id));
            if b.replace {
                let np = format::parse(&b.text).unwrap();
                let errs: Vec<_> = crate::check::check(&np).into_iter().filter(|i| i.is_error() || i.msg.contains("finale")).collect();
                assert!(errs.is_empty(), "{}: {errs:?}", pr.id);
            } else {
                nl::apply(&p, &b.text).unwrap_or_else(|e| panic!("{}: {e}\n{}", pr.id, b.text));
            }
        }
    }

    #[test]
    fn new_games_are_winnable() {
        let ctx = Ctx::default();
        for g in GENRES {
            let mut w = Wizard::new(&Project::default(), &ctx, find_proc("gioco").unwrap());
            w.answer(&Project::default(), &ctx, "Prova").unwrap();
            w.answer(&Project::default(), &ctx, g.0).unwrap();
            let p = format::parse(&w.build(&Project::default(), &ctx).unwrap().text).unwrap();
            let mut play = crate::play::Play::new(&p);
            play.encounters = false;
            let (cx, cy, second) = if g.0 == "dungeon" { (17, 6, "grotta") } else { (17, 7, "foresta") };
            let _ = second;
            for st in ["goto 7 12".to_string(), format!("talk {cx} {cy}"), "settle".into(), format!("goto {} 9", if g.0 == "dungeon" { 10 } else { 9 }), "talk 5 8".into(), "settle".into()] {
                crate::bot::step(&mut play, &st).unwrap_or_else(|e| panic!("{}: {st}: {e}\n{}", g.0, play.describe()));
            }
            assert!(play.won, "{}: {}", g.0, play.describe());
        }
    }

    #[test]
    fn answering_step_by_step() {
        let p = faro();
        let ctx = Ctx { map: "villaggio".into(), x: 4, y: 4, ..Default::default() };
        let mut w = Wizard::new(&p, &ctx, find_proc("porta").unwrap());
        assert_eq!(w.vals[0], "villaggio");
        w.answer(&p, &ctx, "").unwrap();
        assert_eq!(w.vals[1], "4 4", "posizione = cursore");
        w.answer(&p, &ctx, "").unwrap();
        assert!(w.answer(&p, &ctx, "boh").is_err());
        w.answer(&p, &ctx, "Bottega").unwrap();
        assert_eq!(w.vals[2], "negozio");
        assert!(w.answer(&p, &ctx, "99 99").is_err());
        w.answer(&p, &ctx, "4 6").unwrap();
        w.answer(&p, &ctx, "sì").unwrap();
        assert!(w.done());
        let b = w.build(&p, &ctx).unwrap();
        let np = nl::apply(&p, &b.text).unwrap();
        let shop = np.map("negozio").unwrap();
        assert!(matches!(&shop.things[shop.thing_at(4, 6).unwrap()].kind, ThingKind::Door { to } if to.map == "villaggio"));
        assert!(w.back() && w.step == 4);
        // Liste e numeri.
        let mut w = Wizard::new(&p, &ctx, find_proc("gruppo").unwrap());
        w.answer(&p, &ctx, "Banda").unwrap();
        w.answer(&p, &ctx, "2 lupo, slime").unwrap();
        assert_eq!(w.vals[1], "lupo, lupo, slime");
        let mut w = Wizard::new(&p, &ctx, find_proc("nemico").unwrap());
        w.answer(&p, &ctx, "").unwrap();
        w.answer(&p, &ctx, "").unwrap();
        assert!(w.answer(&p, &ctx, "dieci").is_err() && w.answer(&p, &ctx, "0").is_err());
        // Frasi in italiano.
        let mut w = Wizard::new(&p, &ctx, find_proc("cutscene").unwrap());
        w.answer(&p, &ctx, "").unwrap();
        assert!(w.answer(&p, &ctx, "fai una capriola").is_err());
    }

    #[test]
    fn songs_and_filter() {
        for m in MOODS {
            let s = song_text("x", "X", m.0, 0);
            let p = format::parse(&s).unwrap();
            assert!(p.songs[0].tracks.len() >= 2 && p.songs[0].tracks[0].notes.split(' ').count() == 32, "{s}");
        }
        assert_eq!(filter("nem"), [find_proc("nemico").unwrap(), find_proc("gruppo").unwrap()]);
        assert_eq!(filter("").len(), PROCS.len());
        assert!(describe_all(&faro(), &Ctx::default()).contains("png — Png che parla"));
    }
}
