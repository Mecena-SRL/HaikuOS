//! Formato `.hgame`: testo, una voce per riga, blocchi chiusi da `end`.
//! `merge` aggiunge o sostituisce le voci (per id) in un progetto: serve per caricare un file,
//! per i preset e per i comandi MCP. `write` riscrive il progetto in forma canonica.
//! Specifica: docs/game-editor-architecture.md §3.

use crate::model::*;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Error {
    /// Riga (da 1) dove si è fermata la lettura.
    pub line: usize,
    pub msg: String,
}

/// Legge un progetto completo.
pub fn parse(src: &str) -> Result<Project, Error> {
    let mut p = Project::default();
    merge(&mut p, src)?;
    Ok(p)
}

// ---------------------------------------------------------------- lettura

/// Divide una riga in parole; le virgolette tengono insieme gli spazi (`\"`, `\\`, `\n`).
/// `#` all'inizio di una parola apre un commento.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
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

/// Parole di una riga: posizionali e `chiave=valore`.
pub(crate) struct Line {
    pub(crate) pos: Vec<String>,
    kv: Vec<(String, String)>,
}

impl Line {
    fn new(w: Vec<String>) -> Line {
        let (mut pos, mut kv) = (Vec::new(), Vec::new());
        for s in w {
            match s.find('=') {
                Some(i) if i > 0 && !s[..i].contains(['+', '-', '<', '>', '!']) && s[..i].chars().all(|c| c.is_alphanumeric() || c == '_') => {
                    kv.push((s[..i].into(), s[i + 1..].into()))
                }
                _ => pos.push(s),
            }
        }
        Line { pos, kv }
    }
    pub(crate) fn p(&self, i: usize) -> &str {
        self.pos.get(i).map(|s| s.as_str()).unwrap_or("")
    }
    pub(crate) fn get(&self, k: &str) -> Option<&str> {
        self.kv.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    pub(crate) fn s(&self, k: &str) -> String {
        self.get(k).unwrap_or("").into()
    }
    pub(crate) fn n(&self, k: &str, d: i32) -> Result<i32, String> {
        match self.get(k) {
            None => Ok(d),
            Some(v) => v.parse().map_err(|_| format!("{k}: numero non valido '{v}'")),
        }
    }
    pub(crate) fn list(&self, k: &str) -> Vec<String> {
        self.get(k).map(split_list).unwrap_or_default()
    }
}

fn split_list(v: &str) -> Vec<String> {
    v.split(',').filter(|s| !s.is_empty()).map(String::from).collect()
}

fn num<T: core::str::FromStr>(s: &str, what: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("{what}: numero non valido '{s}'"))
}

/// `mappa:x,y`
pub fn parse_loc(s: &str) -> Result<Loc, String> {
    let (m, xy) = s.split_once(':').ok_or_else(|| format!("posizione non valida '{s}' (serve mappa:x,y)"))?;
    let (x, y) = xy.split_once(',').ok_or_else(|| format!("posizione non valida '{s}'"))?;
    Ok(Loc { map: m.into(), x: num(x, "x")?, y: num(y, "y")? })
}

pub(crate) fn color(s: &str) -> Result<u32, String> {
    let h = s.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).map_err(|_| format!("colore non valido '{s}'"))?;
    Ok(if h.len() == 3 { ((v >> 8) & 15) * 0x110000 | ((v >> 4) & 15) * 0x1100 | (v & 15) * 0x11 } else { v })
}

fn upsert<T: Named>(v: &mut Vec<T>, e: T) -> usize {
    match find(v, e.id()) {
        Some(i) => {
            v[i] = e;
            i
        }
        None => {
            v.push(e);
            v.len() - 1
        }
    }
}

enum Block {
    None,
    Actor(usize),
    /// Mappa o blocco (`piece`): righe del terreno `|` e del livello sopra `:`.
    Map(bool, usize, Vec<Vec<u8>>, Vec<Vec<u8>>),
    Song(usize),
    Doc(usize),
    Script(bool, usize, Vec<usize>),
    /// Scenario di strategia/città (`sim`): righe res, place, unit, foe, spawn, wave.
    Sim(usize),
    /// Pista (`track`): righe `start` e `check`.
    Track(usize),
}

/// Aggiunge o sostituisce in `p` le voci di `src`. In caso di errore `p` resta modificato
/// fino alla riga sbagliata: chi vuole atomicità lavora su una copia.
pub fn merge(p: &mut Project, src: &str) -> Result<(), Error> {
    let mut b = Block::None;
    let mut n = 0;
    for (i, raw) in src.lines().enumerate() {
        n = i + 1;
        line(p, &mut b, raw).map_err(|msg| Error { line: n, msg })?;
    }
    match b {
        Block::None => Ok(()),
        _ => Err(Error { line: n, msg: "manca 'end'".into() }),
    }
}

fn line(p: &mut Project, b: &mut Block, raw: &str) -> Result<(), String> {
    let t = raw.trim();
    // Documento: testo libero fino a `end`.
    if let Block::Doc(i) = b {
        if t == "end" {
            *b = Block::None;
        } else {
            p.docs[*i].lines.push(unescape_doc(t));
        }
        return Ok(());
    }
    if let Block::Map(_, _, rows, over) = b {
        if let Some(r) = t.strip_prefix('|') {
            rows.push(r.strip_suffix('|').unwrap_or(r).bytes().collect());
            return Ok(());
        }
        if let Some(r) = t.strip_prefix(':') {
            over.push(r.strip_suffix('|').unwrap_or(r).bytes().collect());
            return Ok(());
        }
    }
    let w = words(t);
    if w.is_empty() {
        return Ok(());
    }
    if w[0] == "end" && w.len() == 1 && !matches!(b, Block::Script(_, _, st) if !st.is_empty()) {
        return end_block(p, b);
    }
    match b {
        Block::None => top(p, b, Line::new(w)),
        Block::Actor(i) => {
            let l = Line::new(w);
            let v = l.pos.get(1).cloned().unwrap_or_default();
            p.actors[*i].notes.push((l.p(0).into(), v));
            Ok(())
        }
        Block::Map(false, i, _, _) => {
            let th = thing(Line::new(w))?;
            p.maps[*i].things.push(th);
            Ok(())
        }
        Block::Map(true, ..) => Err("blocco: solo righe '|' e ':'".into()),
        Block::Song(i) => {
            let l = Line::new(w);
            if l.p(0) != "track" {
                return Err("song: servono righe 'track ONDA vol=N \"note\"'".into());
            }
            let t = Track { wave: wave(l.p(1))?, vol: l.n("vol", 8)?.clamp(0, 15) as u8, notes: l.pos.get(2).cloned().unwrap_or_default() };
            p.songs[*i].tracks.push(t);
            Ok(())
        }
        Block::Script(cut, i, stack) => {
            let v = if *cut { &mut p.cutscenes[*i].cmds } else { &mut p.events[*i].cmds };
            cmd(v, stack, &w)
        }
        Block::Sim(i) => sim_line(&mut p.simdb.sims[*i], &Line::new(w)),
        Block::Track(i) => crate::race::track_line(&mut p.race.tracks[*i], &Line::new(w)),
        Block::Doc(_) => unreachable!(),
    }
}

fn unescape_doc(t: &str) -> String {
    // Una riga che sarebbe `end` si scrive `\end`.
    t.strip_prefix('\\').unwrap_or(t).into()
}

fn end_block(p: &mut Project, b: &mut Block) -> Result<(), String> {
    match core::mem::replace(b, Block::None) {
        Block::None => Err("'end' senza blocco aperto".into()),
        Block::Map(piece, i, rows, over) => {
            let id = if piece { &p.pieces[i].id } else { &p.maps[i].id };
            let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            if w == 0 || rows.len() > 1024 || w > 1024 {
                return Err(format!("{id}: servono righe '|...' (massimo 1024x1024)"));
            }
            if over.len() > rows.len() {
                return Err(format!("{id}: più righe ':' che righe '|'"));
            }
            let fill = if piece { b' ' } else { b'.' };
            let mut tiles = Vec::with_capacity(w * rows.len());
            for r in &rows {
                tiles.extend_from_slice(r);
                tiles.extend(core::iter::repeat(fill).take(w - r.len()));
            }
            let mut up = Vec::new();
            if !over.is_empty() {
                up = alloc::vec![b' '; w * rows.len()];
                for (y, r) in over.iter().enumerate() {
                    for (x, &c) in r.iter().enumerate().take(w) {
                        up[y * w + x] = c;
                    }
                }
            }
            let (pw, ph) = (w as u16, rows.len() as u16);
            if piece {
                let m = &mut p.pieces[i];
                (m.w, m.h, m.tiles, m.over) = (pw, ph, tiles, up);
            } else {
                let m = &mut p.maps[i];
                (m.w, m.h, m.tiles, m.over) = (pw, ph, tiles, up);
            }
            Ok(())
        }
        Block::Script(_, _, stack) if !stack.is_empty() => Err("'if' senza 'end'".into()),
        Block::Track(i) => crate::race::track_end(&p.race.tracks[i]),
        _ => Ok(()),
    }
}

fn top(p: &mut Project, b: &mut Block, l: Line) -> Result<(), String> {
    let id = || -> Result<String, String> {
        match l.pos.get(1) {
            Some(s) if !s.is_empty() => Ok(s.clone()),
            _ => Err(format!("{}: manca l'identificatore", l.p(0))),
        }
    };
    let name = |d: &str| -> String { l.pos.get(2).cloned().unwrap_or_else(|| d.into()) };
    match l.p(0) {
        "game" => {
            let g = &mut p.game;
            if let Some(t) = l.pos.get(1) {
                g.title = t.clone();
            }
            if let Some(s) = l.get("start") {
                g.start = parse_loc(s)?;
            }
            if let Some(s) = l.get("battle") {
                g.battle = match s {
                    "turni" => BattleKind::Turni,
                    "atb" => BattleKind::Atb,
                    "mostri" => BattleKind::Mostri,
                    _ => return Err(format!("battle: '{s}' non è un preset (turni, atb, mostri)")),
                };
            }
            g.gold = l.n("gold", g.gold as i32)?.max(0) as u32;
            if l.get("party").is_some() {
                g.party = l.list("party");
            }
            if let Some(s) = l.get("intro") {
                g.intro = s.into();
            }
            if let Some(s) = l.get("style") {
                g.style = style(s)?;
            }
            if let Some(s) = l.get("battlemusic") {
                g.battle_music = s.into();
            }
        }
        "tile" => {
            let ch = l.p(1).bytes().next().filter(|_| l.p(1).len() == 1).ok_or("tile: serve un solo carattere")?;
            if ch == b'|' {
                return Err("tile: '|' è riservato".into());
            }
            let art = l.p(2).to_string();
            let pre = crate::presets::tile_art(&art);
            let (mut solid, mut auto, mut anim) = pre.map(|t| (t.solid, t.auto, t.anim)).unwrap_or_default();
            for f in l.pos.iter().skip(3) {
                match f.as_str() {
                    "solid" => solid = true,
                    "walk" => solid = false,
                    "auto" => auto = true,
                    "noauto" => auto = false,
                    "anim" => anim = true,
                    "noanim" => anim = false,
                    o => return Err(format!("tile: '{o}' (solid, walk, auto, noauto, anim, noanim)")),
                }
            }
            let c = match l.get("color") {
                Some(s) => color(s)?,
                None => 0,
            };
            let t = Tile { ch, art, solid, color: c, auto, anim };
            match p.tiles.iter().position(|x| x.ch == ch) {
                Some(i) => p.tiles[i] = t,
                None => p.tiles.push(t),
            }
        }
        "look" => {
            let mut colors = [0; 3];
            for (k, c) in l.list("color").iter().zip(colors.iter_mut()) {
                *c = color(k)?;
            }
            upsert(&mut p.looks, Look { id: id()?, base: l.s("base"), colors });
        }
        "class" => {
            let c = Class {
                id: id()?,
                name: name(l.p(1)),
                hp: l.n("hp", 20)?,
                mp: l.n("mp", 0)?,
                atk: l.n("atk", 5)?,
                def: l.n("def", 3)?,
                mag: l.n("mag", 2)?,
                spd: l.n("spd", 3)?,
                skills: l.list("skills"),
            };
            upsert(&mut p.classes, c);
        }
        "actor" => {
            let a = Actor { id: id()?, name: name(l.p(1)), class: l.s("class"), look: l.s("look"), level: l.n("lv", 1)?.clamp(1, 99) as u8, notes: Vec::new() };
            *b = Block::Actor(upsert(&mut p.actors, a));
        }
        "item" => {
            let kind = match l.get("kind").unwrap_or("heal") {
                "heal" => ItemKind::Heal,
                "mana" => ItemKind::Mana,
                "revive" => ItemKind::Revive,
                "weapon" => ItemKind::Weapon,
                "armor" => ItemKind::Armor,
                "key" => ItemKind::Key,
                "catch" => ItemKind::Catch,
                "cure" => ItemKind::Cure,
                o => return Err(format!("item kind: '{o}' (heal, mana, revive, weapon, armor, key, catch, cure)")),
            };
            let it = Item { id: id()?, name: name(l.p(1)), kind, power: l.n("power", 0)?, price: l.n("price", 0)?.max(0) as u32, desc: l.s("desc") };
            upsert(&mut p.items, it);
        }
        "skill" => {
            let kind = match l.get("kind").unwrap_or("physical") {
                "physical" => SkillKind::Physical,
                "magic" => SkillKind::Magic,
                "heal" => SkillKind::Heal,
                o => return Err(format!("skill kind: '{o}' (physical, magic, heal)")),
            };
            let all = l.pos.iter().skip(3).any(|s| s == "all") || l.get("target") == Some("all");
            let effect = status(l.get("effect").unwrap_or(""))?;
            let chance = l.n("chance", if effect == Status::None { 0 } else { 100 })?.clamp(0, 100) as u8;
            let sk = Skill { id: id()?, name: name(l.p(1)), kind, mp: l.n("mp", 0)?, power: l.n("power", 10)?, all, element: l.s("element"), pp: l.n("pp", 0)?.clamp(0, 99) as u8, effect, chance };
            upsert(&mut p.skills, sk);
        }
        "enemy" => {
            let e = Enemy {
                id: id()?,
                name: name(l.p(1)),
                hp: l.n("hp", 10)?.max(1),
                atk: l.n("atk", 4)?,
                def: l.n("def", 1)?,
                mag: l.n("mag", 0)?,
                spd: l.n("spd", 2)?,
                xp: l.n("xp", 1)?.max(0) as u32,
                gold: l.n("gold", 0)?.max(0) as u32,
                look: l.s("look"),
                drop: l.s("drop"),
                skills: l.list("skills"),
            };
            upsert(&mut p.enemies, e);
        }
        "troop" => {
            let t = Troop { id: id()?, enemies: l.pos[2..].to_vec(), flee: l.get("flee") != Some("no") };
            if t.enemies.is_empty() {
                return Err("troop: serve almeno un nemico".into());
            }
            upsert(&mut p.troops, t);
        }
        "element" => {
            let c = match l.get("color") {
                Some(s) => color(s)?,
                None => 0,
            };
            upsert(&mut p.elements, Element { id: id()?, name: name(l.p(1)), strong: l.list("strong"), weak: l.list("weak"), color: c });
        }
        "creature" => {
            let (evolve, evolve_lv) = match l.get("evolve") {
                Some(v) => at(v)?,
                None => (String::new(), 0),
            };
            let mut learn = Vec::new();
            for v in l.list("learn") {
                learn.push(at(&v)?);
            }
            let mut colors = [0; 3];
            for (k, c) in l.list("color").iter().zip(colors.iter_mut()) {
                *c = color(k)?;
            }
            let c = Creature {
                id: id()?,
                name: name(l.p(1)),
                element: l.s("element"),
                hp: l.n("hp", 40)?.clamp(1, 255),
                atk: l.n("atk", 40)?.clamp(1, 255),
                def: l.n("def", 40)?.clamp(1, 255),
                spd: l.n("spd", 40)?.clamp(1, 255),
                evolve,
                evolve_lv,
                learn,
                catch: l.n("catch", 120)?.clamp(1, 255) as u8,
                xp: l.n("xp", 60)?.max(1) as u32,
                body: l.get("body").unwrap_or("blob").into(),
                colors,
                parts: l.list("parts"),
                desc: l.s("desc"),
            };
            upsert(&mut p.creatures, c);
        }
        "trainer" => {
            let mut team = Vec::new();
            for v in l.list("team") {
                let (a, b) = v.split_once(':').ok_or_else(|| format!("team: '{v}' (serve creatura:livello)"))?;
                team.push((a.into(), num::<u8>(b, "livello")?.clamp(1, 100)));
            }
            let t = Trainer { id: id()?, name: name(l.p(1)), team, reward: l.n("reward", 0)?.max(0) as u32, look: l.s("look"), lose: l.s("lose") };
            upsert(&mut p.trainers, t);
        }
        "doc" | "lore" => {
            let kind = if l.p(0) == "lore" { "lore".into() } else { l.get("kind").unwrap_or("note").into() };
            let d = Doc { id: id()?, title: name(l.p(1)), kind, lines: Vec::new() };
            *b = Block::Doc(upsert(&mut p.docs, d));
        }
        "map" => {
            let kind = match l.get("kind").unwrap_or("citta") {
                "mondo" => MapKind::Mondo,
                "regione" => MapKind::Regione,
                "citta" => MapKind::Citta,
                "dungeon" => MapKind::Dungeon,
                "edificio" => MapKind::Edificio,
                "stanza" => MapKind::Stanza,
                o => return Err(format!("map kind: '{o}' (mondo, regione, citta, dungeon, edificio, stanza)")),
            };
            let view = view(l.get("view").unwrap_or("flat"))?;
            let m = Map {
                id: id()?,
                name: name(l.p(1)),
                kind,
                parent: l.s("parent"),
                view,
                troop: l.s("troop"),
                rate: l.n("rate", 0)?.clamp(0, 255) as u8,
                on_enter: l.s("enter"),
                music: l.s("music"),
                wild: wild(&l.list("wild"))?,
                ..Default::default()
            };
            *b = Block::Map(false, upsert(&mut p.maps, m), Vec::new(), Vec::new());
        }
        "block" => {
            let pc = Piece { id: id()?, name: name(l.p(1)), ..Default::default() };
            *b = Block::Map(true, upsert(&mut p.pieces, pc), Vec::new(), Vec::new());
        }
        "sound" => {
            let s = Sound {
                id: id()?,
                wave: wave(l.get("wave").unwrap_or("square"))?,
                freq: l.n("freq", 440)?.clamp(20, 20000) as u32,
                to: l.n("to", 0)?.clamp(0, 20000) as u32,
                ms: l.n("ms", 120)?.clamp(1, 10000) as u32,
                vol: l.n("vol", 10)?.clamp(0, 15) as u8,
            };
            upsert(&mut p.sounds, s);
        }
        "song" => {
            let s = Song { id: id()?, name: name(l.p(1)), bpm: l.n("bpm", 120)?.clamp(20, 400) as u16, looped: l.get("loop") != Some("no"), tracks: Vec::new() };
            *b = Block::Song(upsert(&mut p.songs, s));
        }
        "event" | "cutscene" => {
            let cut = l.p(0) == "cutscene";
            let s = Script { id: id()?, cmds: Vec::new() };
            let i = upsert(if cut { &mut p.cutscenes } else { &mut p.events }, s);
            *b = Block::Script(cut, i, Vec::new());
        }
        "building" | "unit" | "sim" => sim_top(p, b, &l)?,
        "kart" | "track" | "cup" => {
            if let Some(i) = crate::race::top(p, &l)? {
                *b = Block::Track(i);
            }
        }
        o => return Err(format!("voce sconosciuta '{o}'")),
    }
    Ok(())
}

fn thing(l: Line) -> Result<Thing, String> {
    let x: u16 = num(l.p(1), "x")?;
    let y: u16 = num(l.p(2), "y")?;
    let ev = || -> Result<String, String> { l.get("event").map(String::from).ok_or_else(|| format!("{}: manca event=", l.p(0))) };
    let kind = match l.p(0) {
        "npc" => ThingKind::Npc { look: l.s("look"), name: l.s("name"), event: l.s("event") },
        "door" => {
            let to = match l.get("to") {
                Some(s) => s,
                None if l.p(3) == "->" => l.p(4),
                None => return Err("door: serve '-> mappa:x,y'".into()),
            };
            ThingKind::Door { to: parse_loc(to)? }
        }
        "chest" => ThingKind::Chest { item: l.get("item").ok_or("chest: manca item=")?.into(), n: l.n("n", 1)?.clamp(1, 999) as u16 },
        "sign" => ThingKind::Sign { event: ev()? },
        "trigger" => ThingKind::Trigger { event: ev()? },
        o => return Err(format!("oggetto di mappa sconosciuto '{o}' (npc, door, chest, sign, trigger)")),
    };
    Ok(Thing { id: l.s("id"), x, y, kind, if_sw: l.s("if"), unless_sw: l.s("unless") })
}

/// `id@livello` (evoluzioni e mosse imparate).
fn at(v: &str) -> Result<(String, u8), String> {
    let (a, b) = v.split_once('@').ok_or_else(|| format!("'{v}': serve id@livello"))?;
    Ok((a.into(), num::<u8>(b, "livello")?.clamp(1, 100)))
}

/// `creatura:min-max` o `creatura:livello`.
fn wild(v: &[String]) -> Result<Vec<(String, u8, u8)>, String> {
    let mut out = Vec::new();
    for e in v {
        let (a, r) = e.split_once(':').ok_or_else(|| format!("wild: '{e}' (serve creatura:min-max)"))?;
        let (lo, hi) = r.split_once('-').unwrap_or((r, r));
        let lo = num::<u8>(lo, "livello")?.clamp(1, 100);
        let hi = num::<u8>(hi, "livello")?.clamp(lo, 100);
        out.push((a.into(), lo, hi));
    }
    Ok(out)
}

pub const STATUSES: [(&str, Status); 4] = [("", Status::None), ("veleno", Status::Veleno), ("sonno", Status::Sonno), ("brucia", Status::Brucia)];

pub fn status(s: &str) -> Result<Status, String> {
    STATUSES.iter().find(|x| x.0 == s).map(|x| x.1).ok_or_else(|| format!("effect: '{s}' (veleno, sonno, brucia)"))
}

pub fn status_text(st: Status) -> &'static str {
    STATUSES.iter().find(|x| x.1 == st).map(|x| x.0).unwrap_or("")
}

pub fn view(s: &str) -> Result<View, String> {
    Ok(match s {
        "flat" => View::Flat,
        "mode7" => View::Mode7,
        "iso" => View::Iso,
        o => return Err(format!("view: '{o}' (flat, mode7, iso)")),
    })
}

pub fn view_text(v: View) -> &'static str {
    match v {
        View::Flat => "flat",
        View::Mode7 => "mode7",
        View::Iso => "iso",
    }
}

/// Nomi degli stili grafici, nell'ordine di `Style`.
pub const STYLES: [(&str, Style); 8] = [
    ("vettoriale", Style::Vettoriale),
    ("8bit", Style::Bit8),
    ("gb", Style::Gb),
    ("gbc", Style::Gbc),
    ("16bit", Style::Bit16),
    ("gba", Style::Gba),
    ("32bit", Style::Bit32),
    ("crpg", Style::Crpg),
];

pub fn style(s: &str) -> Result<Style, String> {
    STYLES.iter().find(|x| x.0 == s).map(|x| x.1).ok_or_else(|| format!("style: '{s}' (vettoriale, 8bit, gb, gbc, 16bit, gba, 32bit, crpg)"))
}

pub fn style_text(st: Style) -> &'static str {
    STYLES.iter().find(|x| x.1 == st).map(|x| x.0).unwrap_or("vettoriale")
}

pub const WAVES: [(&str, Wave); 6] = [("square", Wave::Square), ("pulse", Wave::Pulse), ("triangle", Wave::Triangle), ("saw", Wave::Saw), ("sine", Wave::Sine), ("noise", Wave::Noise)];

pub fn wave(s: &str) -> Result<Wave, String> {
    WAVES.iter().find(|x| x.0 == s).map(|x| x.1).ok_or_else(|| format!("onda '{s}' (square, pulse, triangle, saw, sine, noise)"))
}

pub fn wave_text(w: Wave) -> &'static str {
    WAVES.iter().find(|x| x.1 == w).map(|x| x.0).unwrap_or("square")
}

fn dir(s: &str) -> Result<Dir, String> {
    Ok(match s {
        "down" | "giu" => Dir::Down,
        "up" | "su" => Dir::Up,
        "left" | "sinistra" => Dir::Left,
        "right" | "destra" => Dir::Right,
        o => return Err(format!("direzione '{o}' (up, down, left, right)")),
    })
}

fn cond(w: &[String]) -> Result<(Cond, bool), String> {
    let (not, w) = match w.first().map(|s| s.as_str()) {
        Some("not") => (true, &w[1..]),
        _ => (false, w),
    };
    let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
    let need = |i: usize| -> Result<String, String> {
        match w.get(i) {
            Some(s) => Ok(s.clone()),
            None => Err(format!("if {}: manca un argomento", a(0))),
        }
    };
    let c = match a(0) {
        "sw" => Cond::Sw(need(1)?),
        "var" => {
            let op = match a(2) {
                "==" | "=" => Cmp::Eq,
                "!=" => Cmp::Ne,
                "<" => Cmp::Lt,
                "<=" => Cmp::Le,
                ">" => Cmp::Gt,
                ">=" => Cmp::Ge,
                o => return Err(format!("if var: confronto '{o}' (== != < <= > >=)")),
            };
            Cond::Var(need(1)?, op, num(a(3), "valore")?)
        }
        "item" => Cond::Item(need(1)?, if a(2).is_empty() { 1 } else { num(a(2), "quantità")? }),
        "choice" => Cond::Choice(num(a(1), "scelta")?),
        "gold" => Cond::Gold(num(a(1), "oro")?),
        "party" => Cond::Party(need(1)?),
        "mon" => Cond::Mon(need(1)?),
        "caught" => Cond::Caught(num(a(1), "numero")?),
        o => return Err(format!("if: condizione '{o}' (sw, var, item, choice, gold, party, mon, caught)")),
    };
    Ok((c, not))
}

fn cmd(v: &mut Vec<Cmd>, stack: &mut Vec<usize>, w: &[String]) -> Result<(), String> {
    let a = |i: usize| w.get(i).map(|s| s.as_str()).unwrap_or("");
    let s = |i: usize| -> String { a(i).into() };
    let need = |i: usize| -> Result<String, String> {
        match w.get(i) {
            Some(x) if !x.is_empty() => Ok(x.clone()),
            _ => Err(format!("{}: manca un argomento", a(0))),
        }
    };
    let count = |i: usize| -> Result<u16, String> { if a(i).is_empty() { Ok(1) } else { num(a(i), "quantità") } };
    let c = match a(0) {
        "say" => match w.len() {
            2 => Cmd::Say { who: String::new(), text: s(1) },
            3 => Cmd::Say { who: s(1), text: s(2) },
            _ => return Err("say: serve 'say CHI \"testo\"'".into()),
        },
        "ask" => {
            if w.len() < 3 {
                return Err("ask: servono la domanda e almeno una risposta".into());
            }
            Cmd::Ask { q: s(1), opts: w[2..].to_vec() }
        }
        "if" => {
            let (cond, not) = cond(&w[1..])?;
            stack.push(v.len());
            Cmd::If { cond, not, jump: 0 }
        }
        "else" => {
            let top = stack.pop().ok_or("'else' senza 'if'")?;
            let here = v.len();
            match &mut v[top] {
                Cmd::If { jump, .. } => *jump = here + 1,
                _ => return Err("'else' doppio".into()),
            }
            stack.push(here);
            Cmd::Else { jump: 0 }
        }
        "end" => {
            let top = stack.pop().ok_or("'end' senza 'if'")?;
            let here = v.len();
            match &mut v[top] {
                Cmd::If { jump, .. } | Cmd::Else { jump } => *jump = here,
                _ => {}
            }
            Cmd::End
        }
        "set" => Cmd::Set {
            sw: need(1)?,
            on: match a(2) {
                "on" | "" => true,
                "off" => false,
                o => return Err(format!("set: '{o}' (on, off)")),
            },
        },
        "var" => {
            let op = match a(2) {
                "=" => VarOp::Set,
                "+=" => VarOp::Add,
                "-=" => VarOp::Sub,
                o => return Err(format!("var: operazione '{o}' (= += -=)")),
            };
            Cmd::Var { name: need(1)?, op, n: num(a(3), "valore")? }
        }
        "give" => Cmd::Give { item: need(1)?, n: count(2)? },
        "take" => Cmd::Take { item: need(1)?, n: count(2)? },
        "gold" => Cmd::Gold(num(a(1).trim_start_matches('+'), "oro")?),
        "join" => Cmd::Join(need(1)?),
        "leave" => Cmd::Leave(need(1)?),
        "battle" => Cmd::Battle(need(1)?),
        "warp" => Cmd::Warp(Loc { map: need(1)?, x: num(a(2), "x")?, y: num(a(3), "y")? }),
        "heal" => Cmd::Heal,
        "shop" => Cmd::Shop(w[1..].to_vec()),
        "wait" => Cmd::Wait(num(a(1), "attesa")?),
        "fade" => Cmd::Fade(match a(1) {
            "in" => true,
            "out" => false,
            o => return Err(format!("fade: '{o}' (in, out)")),
        }),
        "shake" => Cmd::Shake(if a(1).is_empty() { 20 } else { num(a(1), "durata")? }),
        "cam" => Cmd::Cam { x: num(a(1), "x")?, y: num(a(2), "y")? },
        "view" => Cmd::View(view(a(1))?),
        "music" => Cmd::Music(if a(1) == "stop" { String::new() } else { s(1) }),
        "sound" => Cmd::Sound(need(1)?),
        "sim" => Cmd::Sim(need(1)?),
        "move" => Cmd::Move { who: need(1)?, dir: dir(a(2))?, n: count(3)? },
        "hide" => Cmd::Hide(s(1)),
        "show" => Cmd::Show(s(1)),
        "play" => Cmd::Play(need(1)?),
        "win" => Cmd::Win,
        "lose" => Cmd::Lose,
        "trainer" => Cmd::Trainer(need(1)?),
        "givemon" => Cmd::GiveMon(need(1)?, if a(2).is_empty() { 5 } else { num::<u8>(a(2), "livello")?.clamp(1, 100) }),
        "box" => Cmd::Depot,
        "race" => Cmd::Race(need(1)?),
        o => return Err(format!("comando sconosciuto '{o}'")),
    };
    v.push(c);
    Ok(())
}

// ---------------------------------------------------------------- scrittura

/// Testo tra virgolette con `\"`, `\\`, `\n`.
pub fn q(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Parola semplice (identificatore) o tra virgolette se serve.
fn word(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.') {
        s.into()
    } else {
        q(s)
    }
}

pub fn loc(l: &Loc) -> String {
    format!("{}:{},{}", l.map, l.x, l.y)
}

fn hex(c: u32) -> String {
    format!("#{:06x}", c)
}

fn kv(o: &mut String, k: &str, v: &str) {
    if !v.is_empty() {
        let _ = write!(o, " {k}={}", word(v));
    }
}

fn list(v: &[String]) -> String {
    v.join(",")
}

pub fn write_game(o: &mut String, g: &Game) {
    let b = match g.battle {
        BattleKind::Turni => "turni",
        BattleKind::Atb => "atb",
        BattleKind::Mostri => "mostri",
    };
    let _ = write!(o, "game {} start={} battle={b} gold={}", q(&g.title), loc(&g.start), g.gold);
    kv(o, "party", &list(&g.party));
    kv(o, "intro", &g.intro);
    if g.style != Style::Vettoriale {
        let _ = write!(o, " style={}", style_text(g.style));
    }
    kv(o, "battlemusic", &g.battle_music);
    o.push('\n');
}

pub fn write_tile(o: &mut String, t: &Tile) {
    let _ = write!(o, "tile {} {} {}", t.ch as char, t.art, if t.solid { "solid" } else { "walk" });
    let pre = crate::presets::tile_art(&t.art).map(|p| (p.auto, p.anim)).unwrap_or_default();
    if t.auto != pre.0 {
        o.push_str(if t.auto { " auto" } else { " noauto" });
    }
    if t.anim != pre.1 {
        o.push_str(if t.anim { " anim" } else { " noanim" });
    }
    if t.color != 0 {
        let _ = write!(o, " color={}", hex(t.color));
    }
    o.push('\n');
}

pub fn write_look(o: &mut String, l: &Look) {
    let _ = write!(o, "look {} base={}", l.id, l.base);
    let n = l.colors.iter().rposition(|&c| c != 0).map(|i| i + 1).unwrap_or(0);
    if n > 0 {
        let cs: Vec<String> = l.colors[..n].iter().map(|&c| hex(c)).collect();
        let _ = write!(o, " color={}", cs.join(","));
    }
    o.push('\n');
}

pub fn write_class(o: &mut String, c: &Class) {
    let _ = write!(o, "class {} {} hp={} mp={} atk={} def={} mag={} spd={}", c.id, q(&c.name), c.hp, c.mp, c.atk, c.def, c.mag, c.spd);
    kv(o, "skills", &list(&c.skills));
    o.push('\n');
}

pub fn write_actor(o: &mut String, a: &Actor) {
    let _ = write!(o, "actor {} {}", a.id, q(&a.name));
    kv(o, "class", &a.class);
    kv(o, "look", &a.look);
    if a.level > 1 {
        let _ = write!(o, " lv={}", a.level);
    }
    o.push('\n');
    for (k, v) in &a.notes {
        let _ = writeln!(o, "  {} {}", word(k), q(v));
    }
    o.push_str("end\n");
}

pub fn item_kind(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Heal => "heal",
        ItemKind::Mana => "mana",
        ItemKind::Revive => "revive",
        ItemKind::Weapon => "weapon",
        ItemKind::Armor => "armor",
        ItemKind::Key => "key",
        ItemKind::Catch => "catch",
        ItemKind::Cure => "cure",
    }
}

pub fn write_item(o: &mut String, i: &Item) {
    let _ = write!(o, "item {} {} kind={} power={} price={}", i.id, q(&i.name), item_kind(i.kind), i.power, i.price);
    if !i.desc.is_empty() {
        let _ = write!(o, " desc={}", q(&i.desc));
    }
    o.push('\n');
}

pub fn write_skill(o: &mut String, s: &Skill) {
    let k = match s.kind {
        SkillKind::Physical => "physical",
        SkillKind::Magic => "magic",
        SkillKind::Heal => "heal",
    };
    let _ = write!(o, "skill {} {} kind={} mp={} power={}{}", s.id, q(&s.name), k, s.mp, s.power, if s.all { " target=all" } else { "" });
    kv(o, "element", &s.element);
    if s.pp > 0 {
        let _ = write!(o, " pp={}", s.pp);
    }
    if s.effect != Status::None {
        let _ = write!(o, " effect={} chance={}", status_text(s.effect), s.chance);
    }
    o.push('\n');
}

pub fn write_element(o: &mut String, e: &Element) {
    let _ = write!(o, "element {} {}", e.id, q(&e.name));
    kv(o, "strong", &list(&e.strong));
    kv(o, "weak", &list(&e.weak));
    if e.color != 0 {
        let _ = write!(o, " color={}", hex(e.color));
    }
    o.push('\n');
}

pub fn write_creature(o: &mut String, c: &Creature) {
    let _ = write!(o, "creature {} {}", c.id, q(&c.name));
    kv(o, "element", &c.element);
    let _ = write!(o, " hp={} atk={} def={} spd={}", c.hp, c.atk, c.def, c.spd);
    if !c.evolve.is_empty() {
        let _ = write!(o, " evolve={}@{}", c.evolve, c.evolve_lv);
    }
    let learn: Vec<String> = c.learn.iter().map(|(m, l)| format!("{m}@{l}")).collect();
    kv(o, "learn", &list(&learn));
    let _ = write!(o, " catch={} xp={} body={}", c.catch, c.xp, word(&c.body));
    let n = c.colors.iter().rposition(|&c| c != 0).map(|i| i + 1).unwrap_or(0);
    if n > 0 {
        let cs: Vec<String> = c.colors[..n].iter().map(|&c| hex(c)).collect();
        let _ = write!(o, " color={}", cs.join(","));
    }
    kv(o, "parts", &list(&c.parts));
    if !c.desc.is_empty() {
        let _ = write!(o, " desc={}", q(&c.desc));
    }
    o.push('\n');
}

pub fn write_trainer(o: &mut String, t: &Trainer) {
    let team: Vec<String> = t.team.iter().map(|(m, l)| format!("{m}:{l}")).collect();
    let _ = write!(o, "trainer {} {}", t.id, q(&t.name));
    kv(o, "team", &list(&team));
    if t.reward > 0 {
        let _ = write!(o, " reward={}", t.reward);
    }
    kv(o, "look", &t.look);
    if !t.lose.is_empty() {
        let _ = write!(o, " lose={}", q(&t.lose));
    }
    o.push('\n');
}

pub fn write_enemy(o: &mut String, e: &Enemy) {
    let _ = write!(o, "enemy {} {} hp={} atk={} def={} mag={} spd={} xp={} gold={}", e.id, q(&e.name), e.hp, e.atk, e.def, e.mag, e.spd, e.xp, e.gold);
    kv(o, "look", &e.look);
    kv(o, "drop", &e.drop);
    kv(o, "skills", &list(&e.skills));
    o.push('\n');
}

pub fn write_troop(o: &mut String, t: &Troop) {
    let _ = write!(o, "troop {} {}", t.id, t.enemies.join(" "));
    if !t.flee {
        o.push_str(" flee=no");
    }
    o.push('\n');
}

pub fn write_doc(o: &mut String, d: &Doc) {
    let _ = writeln!(o, "doc {} {} kind={}", d.id, q(&d.title), word(&d.kind));
    for l in &d.lines {
        let esc = if l.trim() == "end" || l.starts_with('\\') { "\\" } else { "" };
        let _ = writeln!(o, "  {esc}{l}");
    }
    o.push_str("end\n");
}

pub fn map_kind(k: MapKind) -> &'static str {
    match k {
        MapKind::Mondo => "mondo",
        MapKind::Regione => "regione",
        MapKind::Citta => "citta",
        MapKind::Dungeon => "dungeon",
        MapKind::Edificio => "edificio",
        MapKind::Stanza => "stanza",
    }
}

pub fn write_thing(o: &mut String, t: &Thing) {
    let _ = match &t.kind {
        ThingKind::Npc { look, name, event } => {
            let _ = write!(o, "  npc {} {}", t.x, t.y);
            kv(o, "look", look);
            kv(o, "name", name);
            kv(o, "event", event);
            Ok(())
        }
        ThingKind::Door { to } => write!(o, "  door {} {} -> {}", t.x, t.y, loc(to)),
        ThingKind::Chest { item, n } => {
            let _ = write!(o, "  chest {} {} item={}", t.x, t.y, item);
            if *n > 1 {
                let _ = write!(o, " n={n}");
            }
            Ok(())
        }
        ThingKind::Sign { event } => write!(o, "  sign {} {} event={}", t.x, t.y, event),
        ThingKind::Trigger { event } => write!(o, "  trigger {} {} event={}", t.x, t.y, event),
    };
    kv(o, "id", &t.id);
    kv(o, "if", &t.if_sw);
    kv(o, "unless", &t.unless_sw);
    o.push('\n');
}

pub fn write_map(o: &mut String, m: &Map) {
    let _ = write!(o, "map {} {} kind={}", m.id, q(&m.name), map_kind(m.kind));
    kv(o, "parent", &m.parent);
    if m.view != View::Flat {
        let _ = write!(o, " view={}", view_text(m.view));
    }
    kv(o, "music", &m.music);
    kv(o, "troop", &m.troop);
    if m.rate > 0 {
        let _ = write!(o, " rate={}", m.rate);
    }
    kv(o, "enter", &m.on_enter);
    let w: Vec<String> = m.wild.iter().map(|(c, a, b)| if a == b { format!("{c}:{a}") } else { format!("{c}:{a}-{b}") }).collect();
    kv(o, "wild", &list(&w));
    o.push('\n');
    write_rows(o, m.w, &m.tiles, &m.over);
    for t in &m.things {
        write_thing(o, t);
    }
    o.push_str("end\n");
}

fn write_rows(o: &mut String, w: u16, tiles: &[u8], over: &[u8]) {
    let w = w.max(1) as usize;
    for row in tiles.chunks(w) {
        o.push_str("  |");
        o.push_str(core::str::from_utf8(row).unwrap_or(""));
        if row.last() == Some(&b' ') {
            o.push('|');
        }
        o.push('\n');
    }
    if over.iter().any(|&c| c != b' ') {
        let n = over.chunks(w).rposition(|r| r.iter().any(|&c| c != b' ')).map(|i| i + 1).unwrap_or(0);
        for row in over.chunks(w).take(n) {
            o.push_str("  :");
            o.push_str(core::str::from_utf8(row).unwrap_or(""));
            o.push_str("|\n");
        }
    }
}

pub fn write_piece(o: &mut String, p: &Piece) {
    let _ = writeln!(o, "block {} {}", p.id, q(&p.name));
    write_rows(o, p.w, &p.tiles, &p.over);
    o.push_str("end\n");
}

pub fn write_sound(o: &mut String, s: &Sound) {
    let _ = write!(o, "sound {} wave={} freq={}", s.id, wave_text(s.wave), s.freq);
    if s.to != 0 {
        let _ = write!(o, " to={}", s.to);
    }
    let _ = writeln!(o, " ms={} vol={}", s.ms, s.vol);
}

pub fn write_song(o: &mut String, s: &Song) {
    let _ = writeln!(o, "song {} {} bpm={}{}", s.id, q(&s.name), s.bpm, if s.looped { "" } else { " loop=no" });
    for t in &s.tracks {
        let _ = writeln!(o, "  track {} vol={} {}", wave_text(t.wave), t.vol, q(&t.notes));
    }
    o.push_str("end\n");
}

fn cond_text(c: &Cond, not: bool) -> String {
    let n = if not { "not " } else { "" };
    match c {
        Cond::Sw(s) => format!("{n}sw {s}"),
        Cond::Var(v, op, x) => {
            let o = match op {
                Cmp::Eq => "==",
                Cmp::Ne => "!=",
                Cmp::Lt => "<",
                Cmp::Le => "<=",
                Cmp::Gt => ">",
                Cmp::Ge => ">=",
            };
            format!("{n}var {v} {o} {x}")
        }
        Cond::Item(i, k) if *k > 1 => format!("{n}item {i} {k}"),
        Cond::Item(i, _) => format!("{n}item {i}"),
        Cond::Choice(k) => format!("{n}choice {k}"),
        Cond::Gold(g) => format!("{n}gold {g}"),
        Cond::Party(a) => format!("{n}party {a}"),
        Cond::Mon(a) => format!("{n}mon {a}"),
        Cond::Caught(k) => format!("{n}caught {k}"),
    }
}

fn dir_text(d: Dir) -> &'static str {
    match d {
        Dir::Down => "down",
        Dir::Up => "up",
        Dir::Left => "left",
        Dir::Right => "right",
    }
}

/// Un comando come riga di testo (senza rientro).
pub fn cmd_text(c: &Cmd) -> String {
    let n = |x: u16| if x > 1 { format!(" {x}") } else { String::new() };
    match c {
        Cmd::Say { who, text } => format!("say {} {}", q(who), q(text)),
        Cmd::Ask { q: qq, opts } => {
            let mut s = format!("ask {}", q(qq));
            for o in opts {
                s.push(' ');
                s.push_str(&q(o));
            }
            s
        }
        Cmd::If { cond, not, .. } => format!("if {}", cond_text(cond, *not)),
        Cmd::Else { .. } => "else".into(),
        Cmd::End => "end".into(),
        Cmd::Set { sw, on } => format!("set {sw} {}", if *on { "on" } else { "off" }),
        Cmd::Var { name, op, n } => format!("var {name} {} {n}", match op {
            VarOp::Set => "=",
            VarOp::Add => "+=",
            VarOp::Sub => "-=",
        }),
        Cmd::Give { item, n: k } => format!("give {item}{}", n(*k)),
        Cmd::Take { item, n: k } => format!("take {item}{}", n(*k)),
        Cmd::Gold(g) => format!("gold {g}"),
        Cmd::Join(a) => format!("join {a}"),
        Cmd::Leave(a) => format!("leave {a}"),
        Cmd::Battle(t) => format!("battle {t}"),
        Cmd::Warp(l) => format!("warp {} {} {}", l.map, l.x, l.y),
        Cmd::Heal => "heal".into(),
        Cmd::Shop(v) => format!("shop {}", v.join(" ")),
        Cmd::Wait(t) => format!("wait {t}"),
        Cmd::Fade(i) => format!("fade {}", if *i { "in" } else { "out" }),
        Cmd::Shake(t) => format!("shake {t}"),
        Cmd::Cam { x, y } => format!("cam {x} {y}"),
        Cmd::View(v) => format!("view {}", view_text(*v)),
        Cmd::Music(m) if m.is_empty() => "music stop".into(),
        Cmd::Music(m) => format!("music {m}"),
        Cmd::Sound(m) => format!("sound {m}"),
        Cmd::Sim(m) => format!("sim {m}"),
        Cmd::Move { who, dir, n: k } => format!("move {who} {}{}", dir_text(*dir), n(*k)),
        Cmd::Hide(w) if w.is_empty() => "hide".into(),
        Cmd::Hide(w) => format!("hide {w}"),
        Cmd::Show(w) if w.is_empty() => "show".into(),
        Cmd::Show(w) => format!("show {w}"),
        Cmd::Play(c) => format!("play {c}"),
        Cmd::Win => "win".into(),
        Cmd::Lose => "lose".into(),
        Cmd::Trainer(t) => format!("trainer {t}"),
        Cmd::GiveMon(c, l) => format!("givemon {c} {l}"),
        Cmd::Depot => "box".into(),
        Cmd::Race(r) => format!("race {r}"),
    }
}

pub fn write_script(o: &mut String, kw: &str, s: &Script) {
    let _ = writeln!(o, "{kw} {}", s.id);
    let mut depth = 1usize;
    for c in &s.cmds {
        if matches!(c, Cmd::Else { .. } | Cmd::End) {
            depth = depth.saturating_sub(1).max(1);
        }
        for _ in 0..depth {
            o.push_str("  ");
        }
        o.push_str(&cmd_text(c));
        o.push('\n');
        if matches!(c, Cmd::If { .. } | Cmd::Else { .. }) {
            depth += 1;
        }
    }
    o.push_str("end\n");
}

/// Riscrive tutto il progetto in forma canonica.
pub fn write(p: &Project) -> String {
    let mut o = String::new();
    write_game(&mut o, &p.game);
    let sec = |o: &mut String, title: &str, empty: bool| {
        if !empty {
            let _ = write!(o, "\n# {title}\n");
        }
    };
    sec(&mut o, "Tile", p.tiles.is_empty());
    p.tiles.iter().for_each(|t| write_tile(&mut o, t));
    sec(&mut o, "Blocchi", p.pieces.is_empty());
    p.pieces.iter().for_each(|t| write_piece(&mut o, t));
    sec(&mut o, "Aspetti", p.looks.is_empty());
    p.looks.iter().for_each(|t| write_look(&mut o, t));
    sec(&mut o, "Database", p.classes.is_empty() && p.skills.is_empty() && p.items.is_empty() && p.enemies.is_empty() && p.troops.is_empty());
    p.classes.iter().for_each(|t| write_class(&mut o, t));
    p.skills.iter().for_each(|t| write_skill(&mut o, t));
    p.items.iter().for_each(|t| write_item(&mut o, t));
    p.enemies.iter().for_each(|t| write_enemy(&mut o, t));
    p.troops.iter().for_each(|t| write_troop(&mut o, t));
    sec(&mut o, "Mostri", p.elements.is_empty() && p.creatures.is_empty() && p.trainers.is_empty());
    p.elements.iter().for_each(|t| write_element(&mut o, t));
    p.creatures.iter().for_each(|t| write_creature(&mut o, t));
    p.trainers.iter().for_each(|t| write_trainer(&mut o, t));
    sec(&mut o, "Suoni e musica", p.sounds.is_empty() && p.songs.is_empty());
    p.sounds.iter().for_each(|t| write_sound(&mut o, t));
    p.songs.iter().for_each(|t| write_song(&mut o, t));
    let sd = &p.simdb;
    sec(&mut o, "Strategia e città", sd.buildings.is_empty() && sd.units.is_empty() && sd.sims.is_empty());
    sd.buildings.iter().for_each(|t| write_building(&mut o, t));
    sd.units.iter().for_each(|t| write_unit(&mut o, t));
    sd.sims.iter().for_each(|t| write_sim(&mut o, t));
    sec(&mut o, "Personaggi", p.actors.is_empty());
    p.actors.iter().for_each(|t| write_actor(&mut o, t));
    sec(&mut o, "Documenti", p.docs.is_empty());
    p.docs.iter().for_each(|t| write_doc(&mut o, t));
    crate::race::write_all(&mut o, &p.race);
    sec(&mut o, "Mappe", p.maps.is_empty());
    p.maps.iter().for_each(|t| write_map(&mut o, t));
    sec(&mut o, "Eventi", p.events.is_empty());
    p.events.iter().for_each(|t| write_script(&mut o, "event", t));
    sec(&mut o, "Cutscene", p.cutscenes.is_empty());
    p.cutscenes.iter().for_each(|t| write_script(&mut o, "cutscene", t));
    o
}

/// Tipi di voce per `entry` e `remove`.
pub const KINDS: [&str; 24] = [
    "tile", "look", "class", "actor", "item", "skill", "enemy", "troop", "doc", "map", "event", "cutscene", "block", "sound", "song", "element", "creature", "trainer", "building",
    "unit", "sim", "kart", "track", "cup",
];

/// Testo di una sola voce (per l'editor e per MCP).
pub fn entry(p: &Project, kind: &str, id: &str) -> Option<String> {
    let mut o = String::new();
    macro_rules! one {
        ($v:expr, $f:expr) => {{
            $f(&mut o, get(&$v, id)?);
        }};
    }
    match kind {
        "game" => write_game(&mut o, &p.game),
        "tile" => write_tile(&mut o, p.tiles.iter().find(|t| id.len() == 1 && t.ch == id.as_bytes()[0])?),
        "look" => one!(p.looks, write_look),
        "class" => one!(p.classes, write_class),
        "actor" => one!(p.actors, write_actor),
        "item" => one!(p.items, write_item),
        "skill" => one!(p.skills, write_skill),
        "enemy" => one!(p.enemies, write_enemy),
        "troop" => one!(p.troops, write_troop),
        "doc" => one!(p.docs, write_doc),
        "map" => one!(p.maps, write_map),
        "block" => one!(p.pieces, write_piece),
        "sound" => one!(p.sounds, write_sound),
        "song" => one!(p.songs, write_song),
        "element" => one!(p.elements, write_element),
        "creature" => one!(p.creatures, write_creature),
        "trainer" => one!(p.trainers, write_trainer),
        "building" => one!(p.simdb.buildings, write_building),
        "unit" => one!(p.simdb.units, write_unit),
        "sim" => one!(p.simdb.sims, write_sim),
        "kart" => one!(p.race.karts, crate::race::write_kart),
        "track" => one!(p.race.tracks, crate::race::write_track),
        "cup" => one!(p.race.cups, crate::race::write_cup),
        "event" => write_script(&mut o, "event", get(&p.events, id)?),
        "cutscene" => write_script(&mut o, "cutscene", get(&p.cutscenes, id)?),
        _ => return None,
    }
    Some(o)
}

/// Toglie una voce. Ritorna `false` se non c'era.
pub fn remove(p: &mut Project, kind: &str, id: &str) -> bool {
    fn rm<T: Named>(v: &mut Vec<T>, id: &str) -> bool {
        match find(v, id) {
            Some(i) => {
                v.remove(i);
                true
            }
            None => false,
        }
    }
    match kind {
        "tile" => {
            let n = p.tiles.len();
            p.tiles.retain(|t| !(id.len() == 1 && t.ch == id.as_bytes()[0]));
            n != p.tiles.len()
        }
        "look" => rm(&mut p.looks, id),
        "class" => rm(&mut p.classes, id),
        "actor" => rm(&mut p.actors, id),
        "item" => rm(&mut p.items, id),
        "skill" => rm(&mut p.skills, id),
        "enemy" => rm(&mut p.enemies, id),
        "troop" => rm(&mut p.troops, id),
        "doc" => rm(&mut p.docs, id),
        "map" => rm(&mut p.maps, id),
        "block" => rm(&mut p.pieces, id),
        "sound" => rm(&mut p.sounds, id),
        "song" => rm(&mut p.songs, id),
        "element" => rm(&mut p.elements, id),
        "creature" => rm(&mut p.creatures, id),
        "trainer" => rm(&mut p.trainers, id),
        "building" => rm(&mut p.simdb.buildings, id),
        "unit" => rm(&mut p.simdb.units, id),
        "sim" => rm(&mut p.simdb.sims, id),
        "kart" => rm(&mut p.race.karts, id),
        "track" => rm(&mut p.race.tracks, id),
        "cup" => rm(&mut p.race.cups, id),
        "event" => rm(&mut p.events, id),
        "cutscene" => rm(&mut p.cutscenes, id),
        _ => false,
    }
}

// ---------------------------------------------------------------- strategia e città

fn res_index(s: &str) -> Result<u8, String> {
    RES.iter().position(|r| *r == s).map(|i| i as u8).ok_or_else(|| format!("risorsa '{s}' (cibo, legno, pietra, oro)"))
}

/// `legno:30,pietra:10`
fn res_list(s: &str) -> Result<[u32; 4], String> {
    let mut v = [0; 4];
    for it in s.split(',').filter(|x| !x.is_empty()) {
        let (r, n) = it.split_once(':').ok_or_else(|| format!("costo '{it}' (serve risorsa:N)"))?;
        v[res_index(r)? as usize] = num(n, "quantità")?;
    }
    Ok(v)
}

fn res_text(v: &[u32; 4]) -> String {
    let p: Vec<String> = (0..4).filter(|&i| v[i] > 0).map(|i| format!("{}:{}", RES[i], v[i])).collect();
    p.join(",")
}

fn zone_text(z: Zone) -> &'static str {
    match z {
        Zone::No => "",
        Zone::Casa => "casa",
        Zone::Bottega => "bottega",
        Zone::Campo => "campo",
    }
}

fn goal(s: &str) -> Result<Goal, String> {
    let (k, v) = s.split_once(':').unwrap_or((s, ""));
    Ok(match k {
        "pop" => Goal::Pop(num(v, "popolazione")?),
        "build" if !v.is_empty() => Goal::Build(v.into()),
        "waves" => Goal::Waves,
        r => Goal::Res(res_index(r).map_err(|_| format!("obiettivo '{s}' (pop:N, RISORSA:N, build:EDIFICIO, waves)"))?, num(v, "quantità")?),
    })
}

fn goal_text(g: &Goal) -> String {
    match g {
        Goal::Pop(n) => format!("pop:{n}"),
        Goal::Res(r, n) => format!("{}:{n}", RES[*r as usize]),
        Goal::Build(b) => format!("build:{b}"),
        Goal::Waves => "waves".into(),
    }
}

fn sim_top(p: &mut Project, b: &mut Block, l: &Line) -> Result<(), String> {
    let id = match l.pos.get(1) {
        Some(s) if !s.is_empty() => s.clone(),
        _ => return Err(format!("{}: manca l'identificatore", l.p(0))),
    };
    let name = l.pos.get(2).cloned().unwrap_or_else(|| id.clone());
    let flag = |f: &str| l.pos.iter().skip(3).any(|s| s == f);
    let cost = res_list(l.get("cost").unwrap_or(""))?;
    let sd = &mut p.simdb;
    match l.p(0) {
        "building" => {
            let mut produce = Vec::new();
            for it in l.list("produce") {
                // cibo:2/5s = 2 di cibo ogni 5 secondi
                let (r, rest) = it.split_once(':').ok_or_else(|| format!("produce '{it}' (serve risorsa:N/Ts)"))?;
                let (n, t) = rest.split_once('/').unwrap_or((rest, "10"));
                produce.push((res_index(r)?, num::<u16>(n, "quantità")?, num::<u16>(t.trim_end_matches('s'), "secondi")?.max(1)));
            }
            let zone = match l.get("zone").unwrap_or("") {
                "" => Zone::No,
                "casa" => Zone::Casa,
                "bottega" => Zone::Bottega,
                "campo" => Zone::Campo,
                o => return Err(format!("zone: '{o}' (casa, bottega, campo)")),
            };
            for f in l.pos.iter().skip(3) {
                if !matches!(f.as_str(), "hall" | "store" | "wonder" | "road") {
                    return Err(format!("building: '{f}' (hall, store, wonder, road)"));
                }
            }
            let d = BuildingDef {
                name,
                w: l.n("w", 1)?.clamp(1, 8) as u8,
                h: l.n("h", 1)?.clamp(1, 8) as u8,
                cost,
                build: l.n("build", 10)?.clamp(0, 3600) as u16,
                produce,
                pop: l.n("pop", 0)?.clamp(-999, 999) as i16,
                hp: l.n("hp", 100)?.clamp(1, 60000) as u16,
                look: l.s("look"),
                color: match l.get("color") {
                    Some(c) => color(c)?,
                    None => 0,
                },
                zone,
                train: l.list("train"),
                atk: l.n("atk", 0)?.clamp(0, 9999) as u16,
                range: l.n("range", 0)?.clamp(0, 20) as u8,
                happy: l.n("happy", 0)?.clamp(-50, 50) as i8,
                hall: flag("hall"),
                store: flag("store"),
                wonder: flag("wonder"),
                road: flag("road"),
                id,
            };
            upsert(&mut sd.buildings, d);
        }
        "unit" => {
            for f in l.pos.iter().skip(3) {
                if f != "worker" {
                    return Err(format!("unit: '{f}' (worker)"));
                }
            }
            let u = UnitDef {
                name,
                hp: l.n("hp", 20)?.clamp(1, 60000) as u16,
                atk: l.n("atk", 2)?.clamp(0, 9999) as u16,
                speed: l.n("speed", 15)?.clamp(1, 100) as u16,
                range: l.n("range", 1)?.clamp(1, 20) as u8,
                cost,
                time: l.n("time", 10)?.clamp(0, 3600) as u16,
                look: l.s("look"),
                worker: flag("worker"),
                id,
            };
            upsert(&mut sd.units, u);
        }
        _ => {
            let goals = l.list("goal").iter().map(|g| goal(g)).collect::<Result<Vec<_>, _>>()?;
            let s = SimDef {
                name,
                map: l.get("map").ok_or("sim: manca map=")?.into(),
                goals,
                time: l.n("time", 0)?.max(0) as u32,
                music: l.s("music"),
                tax: l.n("tax", 2)?.clamp(0, 5) as u8,
                allow: l.list("allow"),
                id,
                ..Default::default()
            };
            *b = Block::Sim(upsert(&mut sd.sims, s));
        }
    }
    Ok(())
}

fn sim_line(s: &mut SimDef, l: &Line) -> Result<(), String> {
    let xy = |i: usize| -> Result<(u16, u16), String> { Ok((num(l.p(i), "x")?, num(l.p(i + 1), "y")?)) };
    match l.p(0) {
        "res" => s.res[res_index(l.p(1))? as usize] = num(l.p(2), "quantità")?,
        "place" => {
            let (x, y) = xy(2)?;
            s.places.push((l.p(1).into(), x, y));
        }
        "unit" | "foe" => {
            let (x, y) = xy(2)?;
            s.units.push((l.p(1).into(), x, y, l.p(0) == "foe"));
        }
        "spawn" => s.spawns.push(xy(1)?),
        "wave" => s.waves.push((num(l.p(1), "secondo")?, l.p(2).into(), if l.p(3).is_empty() { 1 } else { num(l.p(3), "quante")? })),
        o => return Err(format!("sim: riga '{o}' (res, place, unit, foe, spawn, wave)")),
    }
    Ok(())
}

pub fn write_building(o: &mut String, b: &BuildingDef) {
    let _ = write!(o, "building {} {}", b.id, q(&b.name));
    for (f, on) in [("hall", b.hall), ("store", b.store), ("wonder", b.wonder), ("road", b.road)] {
        if on {
            let _ = write!(o, " {f}");
        }
    }
    let _ = write!(o, " w={} h={}", b.w, b.h);
    kv(o, "cost", &res_text(&b.cost));
    let _ = write!(o, " build={}", b.build);
    if !b.produce.is_empty() {
        let v: Vec<String> = b.produce.iter().map(|(r, n, t)| format!("{}:{n}/{t}s", RES[*r as usize])).collect();
        let _ = write!(o, " produce={}", v.join(","));
    }
    if b.pop != 0 {
        let _ = write!(o, " pop={}", b.pop);
    }
    let _ = write!(o, " hp={}", b.hp);
    kv(o, "zone", zone_text(b.zone));
    kv(o, "train", &list(&b.train));
    if b.atk > 0 || b.range > 0 {
        let _ = write!(o, " atk={} range={}", b.atk, b.range);
    }
    if b.happy != 0 {
        let _ = write!(o, " happy={}", b.happy);
    }
    kv(o, "look", &b.look);
    if b.color != 0 {
        let _ = write!(o, " color={}", hex(b.color));
    }
    o.push('\n');
}

pub fn write_unit(o: &mut String, u: &UnitDef) {
    let _ = write!(o, "unit {} {}{} hp={} atk={} speed={} range={}", u.id, q(&u.name), if u.worker { " worker" } else { "" }, u.hp, u.atk, u.speed, u.range);
    kv(o, "cost", &res_text(&u.cost));
    let _ = write!(o, " time={}", u.time);
    kv(o, "look", &u.look);
    o.push('\n');
}

pub fn write_sim(o: &mut String, s: &SimDef) {
    let _ = write!(o, "sim {} {} map={}", s.id, q(&s.name), word(&s.map));
    let g: Vec<String> = s.goals.iter().map(goal_text).collect();
    kv(o, "goal", &g.join(","));
    if s.time > 0 {
        let _ = write!(o, " time={}", s.time);
    }
    let _ = write!(o, " tax={}", s.tax);
    kv(o, "allow", &list(&s.allow));
    kv(o, "music", &s.music);
    o.push('\n');
    for i in 0..4 {
        if s.res[i] > 0 {
            let _ = writeln!(o, "  res {} {}", RES[i], s.res[i]);
        }
    }
    for (b, x, y) in &s.places {
        let _ = writeln!(o, "  place {b} {x} {y}");
    }
    for (u, x, y, foe) in &s.units {
        let _ = writeln!(o, "  {} {u} {x} {y}", if *foe { "foe" } else { "unit" });
    }
    for (x, y) in &s.spawns {
        let _ = writeln!(o, "  spawn {x} {y}");
    }
    for (t, u, n) in &s.waves {
        let _ = writeln!(o, "  wave {t} {u} {n}");
    }
    o.push_str("end\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_roundtrip() {
        let src = r#"game "G" start=m:0,0 style=crpg
building municipio "Municipio" hall store w=3 h=2 cost=legno:200,pietra:50 build=0 pop=5 hp=800 train=contadino look=municipio
building fattoria "Fattoria" w=2 h=2 cost=legno:40 build=15 produce=cibo:2/5s,oro:1/20s look=campo
building quartiere "Abitazioni" w=1 h=1 cost=legno:10 build=5 pop=6 zone=casa happy=-1 color=#c08040
building torre "Torre" w=1 h=1 cost=pietra:60 atk=5 range=4 look=torre
building strada "Strada" road cost=pietra:1 build=0
unit contadino "Contadino" worker hp=25 atk=2 speed=14 cost=cibo:50 time=8 look=contadino
unit predone "Predone" hp=40 atk=6 speed=12 range=1 look=goblin
sim s1 "Fondazione" map=m goal=pop:30,legno:200,build:torre,waves time=900 tax=3 allow=fattoria,torre music=campi
  res cibo 100
  res legno 50
  place municipio 4 4
  unit contadino 8 6
  foe predone 1 1
  spawn 30 2
  wave 120 predone 3
end
event e
  sim s1
end
"#;
        let p = parse(src).unwrap_or_else(|e| panic!("{}: {}", e.line, e.msg));
        let sd = &p.simdb;
        assert_eq!(sd.buildings.len(), 5);
        assert!(sd.buildings[0].hall && sd.buildings[0].store);
        assert_eq!(sd.buildings[1].produce, alloc::vec![(0, 2, 5), (3, 1, 20)]);
        assert_eq!(sd.buildings[2].zone, Zone::Casa);
        assert!(sd.buildings[4].road);
        assert!(sd.units[0].worker && !sd.units[1].worker);
        let s = &sd.sims[0];
        assert_eq!(s.goals, alloc::vec![Goal::Pop(30), Goal::Res(1, 200), Goal::Build("torre".into()), Goal::Waves]);
        assert_eq!(s.res, [100, 50, 0, 0]);
        assert_eq!(s.units[1], ("predone".into(), 1, 1, true));
        assert_eq!(s.waves[0], (120, "predone".into(), 3));
        assert_eq!(p.events[0].cmds[0], Cmd::Sim("s1".into()));
        let w = write(&p);
        assert_eq!(parse(&w).unwrap(), p, "{w}");
        assert!(entry(&p, "sim", "s1").unwrap().contains("wave 120 predone 3"));
        assert!(parse("sim x \"X\"\nend").is_err(), "manca map=");
        assert!(parse("building b cost=ferro:3").is_err());
    }

    const SRC: &str = r#"
game "Il Faro" start=villaggio:2,1 battle=atb gold=20 party=lia intro=intro
tile ~ acqua solid
class guerriero "Guerriero" hp=30 mp=4 atk=7 def=5 mag=1 spd=4 skills=colpo
skill colpo "Colpo" kind=physical mp=0 power=12
item pozione "Pozione" kind=heal power=25 price=10 desc="Cura \"25\" PV"
enemy slime "Slime" hp=14 atk=5 def=1 spd=2 xp=4 gold=3 look=slime
troop slimes slime slime flee=no
actor lia "Lia" class=guerriero look=eroe
  bio "Figlia del guardiano."
end
doc faro "Il faro" kind=lore
  Costruito dai primi coloni.
  \end
end
map villaggio "Villaggio" kind=citta parent=isola troop=slimes rate=12
  |....##
  |..~~
  npc 1 1 look=vecchio name="Anziano" event=anziano id=vec
  door 5 0 -> casa:3,6
  chest 0 1 item=pozione n=2 unless=preso
end
event anziano
  say Anziano "Il faro si è spento."
  if sw luce
    say Anziano "Grazie!"
  else
    ask "Aiuterai?" "Sì" "No"
    if choice 0
      set luce on
      var aiuti += 1
    end
  end
  give pozione 2
end
cutscene intro
  view mode7
  say "Isola di Sale."
  move vec left 2
end
"#;

    #[test]
    fn parse_and_roundtrip() {
        let p = parse(SRC).unwrap();
        assert_eq!(p.game.start, Loc { map: "villaggio".into(), x: 2, y: 1 });
        assert_eq!(p.game.battle, BattleKind::Atb);
        let m = p.map("villaggio").unwrap();
        assert_eq!((m.w, m.h), (6, 2));
        assert_eq!(m.tile(4, 1), Some(b'.'));
        assert!(p.solid(b'~') && p.solid(b'#') && !p.solid(b'.'));
        assert_eq!(p.items[0].desc, "Cura \"25\" PV");
        assert_eq!(p.docs[0].lines[1], "end");
        let ev = &p.events[0].cmds;
        assert!(matches!(ev[1], Cmd::If { jump: 4, .. }));
        assert!(matches!(ev[3], Cmd::Else { jump: 9 }));
        assert!(matches!(ev[5], Cmd::If { jump: 8, .. }));
        let text = write(&p);
        let p2 = parse(&text).unwrap();
        assert_eq!(p, p2, "{text}");
        assert_eq!(write(&p2), text);
    }

    #[test]
    fn phase2_roundtrip() {
        let src = r#"game "G" start=m:0,0 style=16bit battlemusic=lotta
tile ~ acqua solid noanim
tile Q erba walk auto
block casa "Casa"
  |rr
  |h+
  :rr|
end
sound passo wave=noise freq=200 to=80 ms=40 vol=6
song lotta "Lotta" bpm=140 loop=no
  track square vol=9 "C4 E4 G4 -"
  track noise vol=4 "C2 . C2 ."
end
map m "M" view=iso music=lotta
  |....
  |....
  : TT |
end
event e
  music lotta
  sound passo
  music stop
  view iso
end
"#;
        let p = parse(src).unwrap();
        assert_eq!(p.game.style, Style::Bit16);
        assert!(!p.tiles[0].anim && p.tiles[0].solid && p.tiles[1].auto);
        assert_eq!(p.pieces[0].over, b"rr  ".to_vec());
        assert_eq!(p.maps[0].over_at(1, 0), Some(b'T'));
        assert_eq!(p.maps[0].view, View::Iso);
        assert_eq!(p.songs[0].tracks.len(), 2);
        assert_eq!(p.events[0].cmds[2], Cmd::Music(String::new()));
        let w = write(&p);
        assert_eq!(parse(&w).unwrap(), p, "{w}");
        let mut m = Map::new("x", 4, 4, b'.');
        m.stamp(&p.pieces[0], 1, 1);
        assert_eq!(m.tile(2, 2), Some(b'+'));
        assert_eq!(m.over_at(1, 1), Some(b'r'));
        assert!(crate::presets::PIECES.iter().all(|x| crate::presets::piece(x.0).is_some()));
    }

    #[test]
    fn mostri_roundtrip() {
        let src = r#"game "M" start=m:0,0 battle=mostri style=gba
element brace "Brace" strong=linfa,brina weak=marea color=#e8602c
element linfa "Linfa" strong=marea weak=brace
skill braci "Braci" kind=physical mp=0 power=40 element=brace pp=25 effect=brucia chance=10
skill polline "Polline" kind=physical mp=0 power=0 element=linfa pp=15 effect=sonno chance=75
item sfera "Sfera" kind=catch power=10 price=20
item erba "Erba amara" kind=cure power=0 price=10
creature fiammo "Fiammo" element=brace hp=45 atk=52 def=43 spd=60 evolve=fiammone@16 learn=braci@1,polline@7 catch=45 xp=62 body=quad color=#e8602c,#ffd23b parts=corna,coda desc="Coda accesa."
creature fiammone "Fiammone" element=brace hp=70 atk=80 def=60 spd=70
trainer zeno "Zeno" team=fiammo:5,fiammone:7 reward=120 look=eroe lose="Uffa!"
map m "M" wild=fiammo:2-4,fiammone:9
  |..""..
end
event e
  if mon fiammo
    givemon fiammone 9
  end
  if not caught 3
    trainer zeno
  end
  box
end
"#;
        let p = parse(src).unwrap();
        assert_eq!(p.game.battle, BattleKind::Mostri);
        let c = p.creature("fiammo").unwrap();
        assert_eq!((c.evolve.as_str(), c.evolve_lv, c.learn[1].1, c.colors[1]), ("fiammone", 16, 7, 0xffd23b));
        assert_eq!(p.creature("fiammone").unwrap().body, "blob");
        assert_eq!(p.trainer("zeno").unwrap().team[1], ("fiammone".into(), 7));
        assert_eq!(p.maps[0].wild, alloc::vec![("fiammo".into(), 2, 4), ("fiammone".into(), 9, 9)]);
        assert_eq!(p.maps[0].tile(2, 0), Some(b'"'));
        assert_eq!(p.skills[1].effect, Status::Sonno);
        assert_eq!(p.items[0].kind, ItemKind::Catch);
        assert_eq!(p.events[0].cmds[1], Cmd::GiveMon("fiammone".into(), 9));
        assert_eq!(p.events[0].cmds.last(), Some(&Cmd::Depot));
        let w = write(&p);
        assert_eq!(parse(&w).unwrap(), p, "{w}");
        assert_eq!(write(&parse(&w).unwrap()), w);
        assert!(entry(&p, "creature", "fiammo").unwrap().contains("evolve=fiammone@16"));
        assert!(parse("creature x \"X\" evolve=y").is_err());
    }

    #[test]
    fn merge_replaces_by_id() {
        let mut p = parse(SRC).unwrap();
        merge(&mut p, "item pozione \"Pozione+\" kind=heal power=50 price=20").unwrap();
        assert_eq!((p.items.len(), p.items[0].power), (1, 50));
        assert!(entry(&p, "map", "villaggio").unwrap().contains("|..~~."));
        assert!(remove(&mut p, "map", "villaggio") && p.maps.is_empty());
    }

    #[test]
    fn errors_have_lines() {
        let e = parse("game \"x\"\nmap a\n  |..\n").unwrap_err();
        assert_eq!(e.line, 3);
        let e = parse("event a\n  if sw x\n  else\n  else\nend").unwrap_err();
        assert_eq!(e.line, 4);
        assert_eq!(parse("boh").unwrap_err().msg, "voce sconosciuta 'boh'");
    }
}
