//! Controllo di un progetto: riferimenti mancanti, posizioni fuori mappa, mappe irraggiungibili,
//! gioco senza finale. Lo usano l'editor, la CLI (`haiku-studio check`) e il server MCP.
//! Errore = il gioco non funziona; avviso = probabilmente non è quello che si voleva.

use crate::model::*;
use crate::presets;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Error,
    Warn,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Issue {
    pub level: Level,
    /// Dove: `game`, `actor lia`, `map villaggio 3,4`, `event anziano`...
    pub where_: String,
    pub msg: String,
}

impl Issue {
    pub fn is_error(&self) -> bool {
        self.level == Level::Error
    }
}

impl core::fmt::Display for Issue {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        let l = if self.is_error() { "errore" } else { "avviso" };
        write!(f, "[{l}] {}: {}", self.where_, self.msg)
    }
}

struct Ck<'a> {
    p: &'a Project,
    out: Vec<Issue>,
}

impl Ck<'_> {
    fn add(&mut self, level: Level, w: &str, msg: String) {
        self.out.push(Issue { level, where_: w.into(), msg });
    }
    fn err(&mut self, w: &str, msg: String) {
        self.add(Level::Error, w, msg);
    }
    fn warn(&mut self, w: &str, msg: String) {
        self.add(Level::Warn, w, msg);
    }
    /// Errore se `id` non è vuoto e `ok` è falso.
    fn need(&mut self, w: &str, what: &str, id: &str, ok: bool) {
        if !id.is_empty() && !ok {
            self.err(w, format!("{what} '{id}' non esiste"));
        }
    }
    fn look(&mut self, w: &str, id: &str) {
        let ok = get(&self.p.looks, id).is_some() || presets::look(id).is_some();
        self.need(w, "aspetto", id, ok);
    }
    /// Cella dentro la mappa e calpestabile; `what` descrive la destinazione.
    fn spot(&mut self, w: &str, what: &str, l: &Loc) {
        let Some(m) = self.p.map(&l.map) else {
            return self.err(w, format!("{what}: la mappa '{}' non esiste", l.map));
        };
        match m.tile(l.x as i32, l.y as i32) {
            None => self.err(w, format!("{what}: {},{} è fuori dalla mappa '{}' ({}x{})", l.x, l.y, l.map, m.w, m.h)),
            Some(c) if self.p.solid(c) => self.err(w, format!("{what}: {},{} in '{}' non è calpestabile", l.x, l.y, l.map)),
            _ => {}
        }
    }
}

/// Tutti i problemi del progetto, errori e avvisi.
pub fn check(p: &Project) -> Vec<Issue> {
    let mut c = Ck { p, out: Vec::new() };
    game(&mut c);
    database(&mut c);
    for m in &p.maps {
        map(&mut c, m);
    }
    for (kw, v) in [("event", &p.events), ("cutscene", &p.cutscenes)] {
        for s in v {
            script(&mut c, &format!("{kw} {}", s.id), s);
        }
    }
    sims(&mut c);
    for (e, w, m) in crate::race::check(p) {
        c.add(if e { Level::Error } else { Level::Warn }, &w, m);
    }
    reach(&mut c);
    for (err, w, msg) in crate::monster::problems(p) {
        c.add(if err { Level::Error } else { Level::Warn }, &w, msg);
    }
    audio(&mut c);
    c.out
}

/// Strategia e città: mappe, edifici e unità citati dagli scenari.
fn sims(c: &mut Ck) {
    let p = c.p;
    let d = &p.simdb;
    for b in &d.buildings {
        let w = format!("building {}", b.id);
        for t in &b.train {
            c.need(&w, "unità", t, d.unit(t).is_some());
        }
    }
    for s in &d.sims {
        let w = format!("sim {}", s.id);
        let Some(m) = p.map(&s.map) else {
            c.err(&w, format!("la mappa '{}' non esiste", s.map));
            continue;
        };
        for b in s.allow.iter().chain(s.places.iter().map(|x| &x.0)) {
            c.need(&w, "edificio", b, d.building(b).is_some());
        }
        for u in s.units.iter().map(|x| &x.0).chain(s.waves.iter().map(|x| &x.1)) {
            c.need(&w, "unità", u, d.unit(u).is_some());
        }
        for g in &s.goals {
            if let Goal::Build(b) = g {
                c.need(&w, "edificio", b, d.building(b).is_some());
            }
        }
        let out = s.places.iter().map(|x| (x.1, x.2)).chain(s.units.iter().map(|x| (x.1, x.2))).chain(s.spawns.iter().copied()).find(|&(x, y)| x >= m.w || y >= m.h);
        if let Some((x, y)) = out {
            c.err(&w, format!("{x},{y} è fuori dalla mappa '{}' ({}x{})", m.id, m.w, m.h));
        }
        if s.goals.is_empty() {
            c.warn(&w, "nessun obiettivo (goal=): lo scenario non finisce mai".into());
        }
    }
}

fn game(c: &mut Ck) {
    let p = c.p;
    if p.game.start.map.is_empty() {
        c.err("game", "manca la posizione iniziale (start=mappa:x,y)".into());
    } else {
        c.spot("game", "inizio", &p.game.start);
    }
    if p.game.party.is_empty() {
        c.warn("game", "il gruppo iniziale è vuoto (party=)".into());
    }
    for a in &p.game.party {
        match p.actor(a) {
            None => c.err("game", format!("party: il personaggio '{a}' non esiste")),
            Some(x) if x.class.is_empty() => c.err("game", format!("party: '{a}' non ha una classe")),
            _ => {}
        }
    }
    let intro = &p.game.intro;
    c.need("game", "intro: cutscene", intro, p.cutscene(intro).is_some());
}

fn database(c: &mut Ck) {
    let p = c.p;
    for t in &p.tiles {
        if presets::tile_art(&t.art).is_none() {
            c.warn(&format!("tile {}", t.ch as char), format!("disegno '{}' sconosciuto", t.art));
        }
    }
    for l in &p.looks {
        if presets::look(&l.base).is_none() {
            c.err(&format!("look {}", l.id), format!("base '{}' non è un aspetto preset", l.base));
        }
    }
    for k in &p.classes {
        let w = format!("class {}", k.id);
        for s in &k.skills {
            c.need(&w, "abilità", s, p.skill(s).is_some());
        }
    }
    for a in &p.actors {
        let w = format!("actor {}", a.id);
        c.need(&w, "classe", &a.class, p.class(&a.class).is_some());
        c.look(&w, &a.look);
    }
    for e in &p.enemies {
        let w = format!("enemy {}", e.id);
        c.look(&w, &e.look);
        c.need(&w, "oggetto", &e.drop, p.item(&e.drop).is_some());
        for s in &e.skills {
            c.need(&w, "abilità", s, p.skill(s).is_some());
        }
    }
    for t in &p.troops {
        let w = format!("troop {}", t.id);
        for e in &t.enemies {
            c.need(&w, "nemico", e, p.enemy(e).is_some());
        }
    }
}

fn map(c: &mut Ck, m: &Map) {
    let p = c.p;
    let w = format!("map {}", m.id);
    if m.parent == m.id {
        c.err(&w, "è genitore di se stessa".into());
    } else {
        c.need(&w, "mappa genitore", &m.parent, p.map(&m.parent).is_some());
    }
    c.need(&w, "gruppo", &m.troop, p.troop(&m.troop).is_some());
    c.need(&w, "evento d'ingresso", &m.on_enter, p.event(&m.on_enter).is_some());
    // Simboli sconosciuti, una volta sola per mappa.
    let mut unk: Vec<u8> = Vec::new();
    for &ch in &m.tiles {
        if !unk.contains(&ch) && !p.tiles.iter().any(|t| t.ch == ch) && !presets::TILES.iter().any(|t| t.ch == ch) {
            unk.push(ch);
        }
    }
    if !unk.is_empty() {
        let s: String = unk.iter().map(|&b| b as char).collect();
        c.warn(&w, format!("simboli di tile sconosciuti '{s}' (disegnati come vuoto)"));
    }
    for (i, t) in m.things.iter().enumerate() {
        let w = format!("map {} {},{}", m.id, t.x, t.y);
        if t.x >= m.w || t.y >= m.h {
            c.err(&w, format!("fuori dalla mappa ({}x{})", m.w, m.h));
        }
        if m.things[..i].iter().any(|o| o.x == t.x && o.y == t.y) {
            c.warn(&w, "due oggetti sulla stessa cella".into());
        }
        match &t.kind {
            ThingKind::Npc { look, event, .. } => {
                c.look(&w, look);
                c.need(&w, "evento", event, p.event(event).is_some());
            }
            ThingKind::Sign { event } | ThingKind::Trigger { event } => {
                c.need(&w, "evento", event, p.event(event).is_some());
                if event.is_empty() {
                    c.err(&w, "manca event=".into());
                }
            }
            ThingKind::Chest { item, .. } => c.need(&w, "oggetto", item, p.item(item).is_some()),
            ThingKind::Door { to } => c.spot(&w, "porta", to),
        }
    }
}

fn script(c: &mut Ck, w: &str, s: &Script) {
    let p = c.p;
    for cmd in &s.cmds {
        match cmd {
            Cmd::If { cond: Cond::Item(i, _), .. } | Cmd::Give { item: i, .. } | Cmd::Take { item: i, .. } => c.need(w, "oggetto", i, p.item(i).is_some()),
            Cmd::If { cond: Cond::Party(a), .. } | Cmd::Join(a) | Cmd::Leave(a) => c.need(w, "personaggio", a, p.actor(a).is_some()),
            Cmd::Battle(t) => c.need(w, "gruppo", t, p.troop(t).is_some()),
            Cmd::Warp(l) => c.spot(w, "warp", l),
            Cmd::Play(k) => c.need(w, "cutscene", k, p.cutscene(k).is_some()),
            Cmd::Sim(k) => c.need(w, "scenario", k, p.simdb.sim(k).is_some()),
            Cmd::Shop(v) => {
                if v.is_empty() {
                    c.warn(w, "shop senza oggetti".into());
                }
                for i in v {
                    c.need(w, "oggetto", i, p.item(i).is_some());
                }
            }
            _ => {}
        }
    }
}

/// Musica ed effetti: avvisi (il gioco funziona lo stesso, muto) per id sconosciuti.
fn audio(c: &mut Ck) {
    let p = c.p;
    let pre = crate::format::parse(crate::presets::AUDIO).unwrap_or_default();
    let song = |id: &str| id.is_empty() || get(&p.songs, id).is_some() || get(&pre.songs, id).is_some();
    let sound = |id: &str| get(&p.sounds, id).is_some() || get(&pre.sounds, id).is_some();
    if !song(&p.game.battle_music) {
        c.warn("game", format!("battlemusic: la canzone '{}' non esiste", p.game.battle_music));
    }
    for m in &p.maps {
        if !song(&m.music) {
            c.warn(&format!("map {}", m.id), format!("music: la canzone '{}' non esiste", m.music));
        }
    }
    for (kw, v) in [("event", &p.events), ("cutscene", &p.cutscenes)] {
        for sc in v {
            for cmd in &sc.cmds {
                match cmd {
                    Cmd::Music(m) if !song(m) => c.warn(&format!("{kw} {}", sc.id), format!("music: la canzone '{m}' non esiste")),
                    Cmd::Sound(m) if !sound(m) => c.warn(&format!("{kw} {}", sc.id), format!("sound: l'effetto '{m}' non esiste")),
                    _ => {}
                }
            }
        }
    }
    for s in &p.songs {
        for (i, t) in s.tracks.iter().enumerate() {
            if let Some(bad) = t.notes.split_whitespace().find(|w| crate::synth::step_code(w).is_none()) {
                c.warn(&format!("song {}", s.id), format!("traccia {}: '{bad}' non è una nota (C4, D#3, Bb2), '.' o '-'", i + 1));
            }
        }
        if s.tracks.len() > crate::synth::MUSIC_VOICES {
            c.warn(&format!("song {}", s.id), format!("{} tracce: suonano solo le prime {}", s.tracks.len(), crate::synth::MUSIC_VOICES));
        }
    }
}

/// Mappe raggiungibili dall'inizio (porte e warp degli eventi di ogni mappa) e finale.
fn reach(c: &mut Ck) {
    let p = c.p;
    let n = p.maps.len();
    let mut seen_map = alloc::vec![false; n];
    let mut seen_ev = alloc::vec![false; p.events.len()];
    let mut seen_cut = alloc::vec![false; p.cutscenes.len()];
    let mut maps: Vec<usize> = Vec::new();
    let mut scripts: Vec<(bool, usize)> = Vec::new();
    let mut win = false;
    if let Some(i) = find(&p.maps, &p.game.start.map) {
        seen_map[i] = true;
        maps.push(i);
    }
    let cut = |id: &str, seen: &mut Vec<bool>, q: &mut Vec<(bool, usize)>| {
        if let Some(i) = find(&p.cutscenes, id).filter(|&i| !seen[i]) {
            seen[i] = true;
            q.push((true, i));
        }
    };
    cut(&p.game.intro, &mut seen_cut, &mut scripts);
    // Visita in larghezza alternando mappe e script.
    while !maps.is_empty() || !scripts.is_empty() {
        let mut to: Vec<&str> = Vec::new();
        if let Some(mi) = maps.pop() {
            let m = &p.maps[mi];
            let mut ev = |id: &str| {
                if let Some(i) = find(&p.events, id).filter(|&i| !seen_ev[i]) {
                    seen_ev[i] = true;
                    scripts.push((false, i));
                }
            };
            ev(&m.on_enter);
            for t in &m.things {
                match &t.kind {
                    ThingKind::Door { to: l } => to.push(&l.map),
                    ThingKind::Npc { event, .. } | ThingKind::Sign { event } | ThingKind::Trigger { event } => ev(event),
                    ThingKind::Chest { .. } => {}
                }
            }
        } else if let Some((is_cut, si)) = scripts.pop() {
            let s = if is_cut { &p.cutscenes[si] } else { &p.events[si] };
            for cmd in &s.cmds {
                match cmd {
                    Cmd::Warp(l) => to.push(&l.map),
                    Cmd::Sim(k) => to.extend(p.simdb.sim(k).map(|s| s.map.as_str())),
                    Cmd::Race(r) => to.extend(crate::race::maps_of(p, r)),
                    Cmd::Play(k) => cut(k, &mut seen_cut, &mut scripts),
                    Cmd::Win => win = true,
                    _ => {}
                }
            }
        }
        for id in to {
            if let Some(i) = find(&p.maps, id).filter(|&i| !seen_map[i]) {
                seen_map[i] = true;
                maps.push(i);
            }
        }
    }
    if !p.game.start.map.is_empty() {
        for (m, _) in p.maps.iter().zip(&seen_map).filter(|(_, s)| !**s) {
            c.warn(&format!("map {}", m.id), "irraggiungibile dall'inizio (nessuna porta o warp ci porta)".into());
        }
    }
    if !win {
        let any = p.events.iter().chain(&p.cutscenes).any(|s| s.cmds.contains(&Cmd::Win));
        let msg = if any { "il gioco non ha un finale raggiungibile (win solo in eventi mai avviati)" } else { "il gioco non ha un finale (nessun comando win)" };
        c.warn("game", msg.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::parse;

    fn has(v: &[Issue], level: Level, w: &str, m: &str) -> bool {
        v.iter().any(|i| i.level == level && i.where_ == w && i.msg.contains(m))
    }

    #[test]
    fn starter_has_no_errors() {
        let p = parse(&presets::starter("Prova")).unwrap();
        let v = check(&p);
        assert!(v.iter().all(|i| !i.is_error()), "{v:?}");
        assert!(has(&v, Level::Warn, "map casa", "irraggiungibile"));
        assert!(has(&v, Level::Warn, "game", "non ha un finale"));
    }

    #[test]
    fn finds_problems() {
        let src = r#"
game "T" start=a:5,0 party=lia,bob intro=nope
actor lia "Lia" class=mago look=boh
end
actor bob "Bob"
end
enemy e "E" drop=nulla skills=zap
troop t e ghost
map a "A" troop=tt enter=ee parent=zz
  |..#.
  |.Q..
  npc 1 1 event=parla
  npc 1 1 look=eroe
  door 0 0 -> b:9,9
  door 3 0 -> b:0,0
  chest 7 7 item=oro
end
map b "B"
  |#.
end
map c "C"
  |..
end
event parla
  give spada
  if party carlo
    battle orda
  end
  warp a 2 0
  play fine
  shop
end
cutscene fine
  win
end
"#;
        let v = check(&parse(src).unwrap());
        let e = Level::Error;
        assert!(has(&v, e, "game", "inizio: 5,0 è fuori"));
        assert!(has(&v, e, "game", "'bob' non ha una classe"));
        assert!(has(&v, e, "game", "cutscene 'nope'"));
        assert!(has(&v, e, "actor lia", "classe 'mago'"));
        assert!(has(&v, e, "actor lia", "aspetto 'boh'"));
        assert!(has(&v, e, "enemy e", "oggetto 'nulla'"));
        assert!(has(&v, e, "enemy e", "abilità 'zap'"));
        assert!(has(&v, e, "troop t", "nemico 'ghost'"));
        assert!(has(&v, e, "map a", "genitore 'zz'"));
        assert!(has(&v, e, "map a", "gruppo 'tt'"));
        assert!(has(&v, e, "map a", "evento d'ingresso 'ee'"));
        assert!(has(&v, Level::Warn, "map a", "'Q'"));
        assert!(has(&v, Level::Warn, "map a 1,1", "stessa cella"));
        assert!(has(&v, e, "map a 0,0", "fuori dalla mappa 'b'"));
        assert!(has(&v, e, "map a 3,0", "non è calpestabile"));
        assert!(has(&v, e, "map a 7,7", "fuori dalla mappa (4x2)"));
        assert!(has(&v, e, "map a 7,7", "oggetto 'oro'"));
        assert!(has(&v, e, "event parla", "oggetto 'spada'"));
        assert!(has(&v, e, "event parla", "personaggio 'carlo'"));
        assert!(has(&v, e, "event parla", "gruppo 'orda'"));
        assert!(has(&v, e, "event parla", "warp: 2,0 in 'a' non è calpestabile"));
        assert!(has(&v, Level::Warn, "event parla", "shop senza"));
        // b raggiunta da porta, c no; win raggiunto via npc -> parla -> play fine.
        assert!(has(&v, Level::Warn, "map c", "irraggiungibile"));
        assert!(!v.iter().any(|i| i.where_ == "map b" || i.msg.contains("finale")));
    }

    #[test]
    fn audio_warnings() {
        let mut p = crate::format::parse(&crate::presets::starter("T")).unwrap();
        crate::format::merge(&mut p, "song s \"S\" bpm=100\n  track square vol=8 \"C4 H4 -\"\nend\nevent e\n  music nulla\n  sound boh\n  sound colpo\n  music battaglia\nend\n").unwrap();
        p.maps[0].music = "villaggio".into();
        let v = check(&p);
        assert!(has(&v, Level::Warn, "song s", "'H4'"));
        assert!(has(&v, Level::Warn, "event e", "'nulla'"));
        assert!(has(&v, Level::Warn, "event e", "'boh'"));
        assert!(!has(&v, Level::Warn, "event e", "'colpo'") && !has(&v, Level::Warn, "event e", "'battaglia'"));
        assert!(!v.iter().any(|i| i.to_string().contains("villaggio")));
    }

    #[test]
    fn unreachable_win() {
        let v = check(&parse("game \"T\" start=a:0,0 party=\nmap a\n  |.\nend\nevent x\n  win\nend\n").unwrap());
        assert!(has(&v, Level::Warn, "game", "win solo in eventi mai avviati"));
        assert!(has(&v, Level::Warn, "game", "gruppo iniziale è vuoto"));
    }
}
