//! Database dei generi nuovi (creature, corse, strategia) nella scheda Database, e quali
//! sezioni mostrare: solo quelle che il gioco usa, più "Altre sezioni" per vederle tutte.
//! Le tabelle dei campi seguono lo schema di `editor.rs` (`Fd`): chiavi della riga `.hgame`.

use crate::editor::{Editor, Fd, Rk, K, SECTIONS};
use crate::model::*;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

const fn f(l: &'static str, k: &'static str, t: K, d: &'static str) -> Fd {
    Fd { l, k, t, d }
}
const TX: K = K::Text;
const fn n(a: i32, b: i32) -> K {
    K::Num(a, b)
}
const NAME: Fd = f("Nome", "@2", TX, "");

/// Forme delle creature: valore nel file e nome mostrato.
pub const BODIES: &[(&str, &str)] =
    &[("blob", "Gelatina"), ("quad", "Quadrupede"), ("bird", "Uccello"), ("biped", "Bipede"), ("serpe", "Serpente"), ("bug", "Insetto"), ("pesce", "Pesce"), ("roccia", "Roccia")];
const SKIES: &[(&str, &str)] = &[("", "Giorno"), ("tramonto", "Tramonto"), ("notte", "Notte")];
const BLOOKS: &[(&str, &str)] = &[
    ("casa", "Casa"),
    ("municipio", "Municipio"),
    ("campo", "Campo"),
    ("deposito", "Deposito"),
    ("segheria", "Segheria"),
    ("cava", "Cava"),
    ("mercato", "Mercato"),
    ("tempio", "Tempio"),
    ("torre", "Torre"),
    ("caserma", "Caserma"),
    ("mura", "Mura"),
    ("bottega", "Bottega"),
    ("meraviglia", "Meraviglia"),
    ("pozzo", "Pozzo"),
];
const ZONES: &[(&str, &str)] = &[("", "Nessuna"), ("casa", "Abitazioni"), ("bottega", "Botteghe"), ("campo", "Campi")];

const CREATURE_F: &[Fd] = &[
    NAME,
    f("Elemento", "element", K::Ref(Rk::Element, false), ""),
    f("PV", "hp", n(1, 255), "40"),
    f("Attacco", "atk", n(1, 255), "40"),
    f("Difesa", "def", n(1, 255), "40"),
    f("Velocità", "spd", n(1, 255), "40"),
    f("Evolve in", "evolve", TX, ""),
    f("Mosse", "learn", TX, ""),
    f("Cattura", "catch", n(1, 255), "120"),
    f("Esperienza", "xp", n(1, 9999), "60"),
    f("Forma", "body", K::Enum(BODIES), "blob"),
    f("Colore corpo", "color.0", TX, ""),
    f("Colore dettagli", "color.1", TX, ""),
    f("Parti", "parts", TX, ""),
    f("Descrizione", "desc", TX, ""),
];
const TRAINER_F: &[Fd] = &[
    NAME,
    f("Squadra", "team", TX, ""),
    f("Premio", "reward", n(0, 99999), "0"),
    f("Aspetto", "look", K::Ref(Rk::Look, false), ""),
    f("Frase se perde", "lose", TX, ""),
];
const ELEMENT_F: &[Fd] = &[NAME, f("Forte contro", "strong", TX, ""), f("Debole contro", "weak", TX, ""), f("Colore", "color", TX, "")];
const KART_F: &[Fd] = &[
    NAME,
    f("Velocità", "speed", n(1, 10), "5"),
    f("Accelerazione", "accel", n(1, 10), "5"),
    f("Aderenza", "grip", n(1, 10), "5"),
    f("Peso", "weight", n(1, 10), "5"),
    f("Pilota", "look", K::Ref(Rk::Look, false), ""),
    f("Colore", "color", TX, ""),
];
const TRACK_F: &[Fd] = &[NAME, f("Mappa", "map", K::Ref(Rk::Map, true), ""), f("Giri", "laps", n(1, 9), "3"), f("Musica", "music", TX, ""), f("Cielo", "sky", K::Enum(SKIES), "")];
const CUP_F: &[Fd] = &[NAME, f("Piste", "tracks", TX, "")];
const BUILDING_F: &[Fd] = &[
    NAME,
    f("Aspetto", "look", K::Enum(BLOOKS), "casa"),
    f("Larghezza", "w", n(1, 8), "1"),
    f("Altezza", "h", n(1, 8), "1"),
    f("Costo", "cost", TX, ""),
    f("Tempo (s)", "build", n(0, 999), "0"),
    f("Produce", "produce", TX, ""),
    f("Abitanti", "pop", n(-999, 999), "0"),
    f("Resistenza", "hp", n(1, 9999), "100"),
    f("Zona", "zone", K::Enum(ZONES), ""),
    f("Addestra", "train", TX, ""),
    f("Felicità", "happy", n(-99, 99), "0"),
];
const UNIT_F: &[Fd] = &[
    NAME,
    f("PV", "hp", n(1, 9999), "30"),
    f("Attacco", "atk", n(0, 999), "4"),
    f("Velocità", "speed", n(1, 99), "12"),
    f("Gittata", "range", n(1, 12), "1"),
    f("Costo", "cost", TX, ""),
    f("Tempo (s)", "time", n(0, 999), "10"),
    f("Aspetto", "look", K::Ref(Rk::Look, false), ""),
];
const SIM_F: &[Fd] = &[
    NAME,
    f("Mappa", "map", K::Ref(Rk::Map, true), ""),
    f("Obiettivo", "goal", TX, ""),
    f("Limite (s)", "time", n(0, 99999), "0"),
    f("Tasse iniziali", "tax", n(0, 5), "1"),
    f("Si costruisce", "allow", TX, ""),
    f("Musica", "music", TX, ""),
];

/// Tabella dei campi di un tipo di voce nuovo.
pub fn spec(kind: &str) -> Option<&'static [Fd]> {
    Some(match kind {
        "creature" => CREATURE_F,
        "trainer" => TRAINER_F,
        "element" => ELEMENT_F,
        "kart" => KART_F,
        "track" => TRACK_F,
        "cup" => CUP_F,
        "building" => BUILDING_F,
        "unit" => UNIT_F,
        "sim" => SIM_F,
        _ => return None,
    })
}

/// Identificatori e nomi delle voci dei tipi nuovi.
pub fn ids(p: &Project, kind: &str) -> Vec<(String, String)> {
    macro_rules! ls {
        ($v:expr) => {
            $v.iter().map(|e| (e.id.clone(), e.name.clone())).collect()
        };
    }
    match kind {
        "creature" => ls!(p.creatures),
        "trainer" => ls!(p.trainers),
        "element" => ls!(p.elements),
        "kart" => ls!(p.race.karts),
        "track" => ls!(p.race.tracks),
        "cup" => ls!(p.race.cups),
        "building" => ls!(p.simdb.buildings),
        "unit" => ls!(p.simdb.units),
        "sim" => ls!(p.simdb.sims),
        _ => Vec::new(),
    }
}

/// Modello di una voce nuova ({id}); i riferimenti puntano alla prima voce che esiste.
pub fn new_tpl(p: &Project, kind: &str) -> Option<(&'static str, String)> {
    let first = |v: Vec<(String, String)>, d: &str| v.into_iter().next().map(|x| x.0).unwrap_or_else(|| d.to_string());
    let map = || p.maps.first().map(|m| m.id.clone()).unwrap_or_default();
    Some(match kind {
        "creature" => ("creatura", "creature {id} \"Nuova creatura\" hp=40 atk=40 def=40 spd=40 catch=120 xp=60 body=blob".into()),
        "trainer" => ("allenatore", format!("trainer {{id}} \"Nuovo allenatore\" team={}:5 reward=50 look=eroe", first(ids(p, "creature"), "creatura"))),
        "element" => ("elemento", "element {id} \"Nuovo elemento\"".into()),
        "kart" => ("pilota", "kart {id} \"Nuovo pilota\" speed=5 accel=5 grip=5 weight=5 look=eroe".into()),
        "track" => ("pista", format!("track {{id}} \"Nuova pista\" map={} laps=3\n  start 1 1 dir=right\n  check 3 1\n  check 5 1\n  check 7 1\nend", map())),
        "cup" => ("coppa", format!("cup {{id}} \"Nuova coppa\" tracks={}", first(ids(p, "track"), "pista"))),
        "building" => ("edificio", "building {id} \"Nuovo edificio\" w=1 h=1 build=10 hp=150 look=casa".into()),
        "unit" => ("unita", "unit {id} \"Nuova unità\" hp=30 atk=4 speed=12 range=1 time=10 look=eroe".into()),
        "sim" => ("scenario", format!("sim {{id}} \"Nuovo scenario\" map={} goal=pop:20 tax=1\nend", map())),
        _ => return None,
    })
}

/// Voci preset dei generi nuovi (creature, elementi, allenatori, edifici, unità) per
/// "Aggiungi da preset": si aggiungono al database preset dell'editor.
pub fn presets_src() -> String {
    let mut s = String::from(crate::presets::SIM);
    for l in crate::presets::MOSTRI.lines() {
        if ["creature ", "element ", "trainer "].iter().any(|k| l.starts_with(k)) {
            s.push_str(l);
            s.push('\n');
        }
    }
    s
}

// ------------------------------------------------------------------ sezioni visibili

/// Famiglia di una sezione: 0 gioco di ruolo, 1 creature, 2 corse, 3 strategia, 4 gioco.
fn family(kind: &str) -> u8 {
    match kind {
        "creature" | "trainer" | "element" => 1,
        "kart" | "track" | "cup" => 2,
        "building" | "unit" | "sim" => 3,
        "game" => 4,
        _ => 0,
    }
}

/// Sezioni per famiglia (indici in `SECTIONS`): creature, corse, strategia, gioco di ruolo.
const FAMS: [&[usize]; 4] = [&[8, 9, 10], &[11, 12, 13], &[14, 15, 16], &[0, 1, 2, 3, 4, 5, 6]];

/// Il gioco usa la sezione: ha voci, o ne ha la sua famiglia (per il gioco di ruolo: nemici o gruppi).
pub fn used(p: &Project, sec: usize) -> bool {
    let k = SECTIONS[sec].1;
    match family(k) {
        4 => true,
        0 => count(p, k) > 0 || !p.enemies.is_empty() || !p.troops.is_empty(),
        f => SECTIONS.iter().any(|s| family(s.1) == f && count(p, s.1) > 0),
    }
}

/// Quante voci di un tipo (senza copiare i nomi: si chiama a ogni disegno).
pub fn count(p: &Project, kind: &str) -> usize {
    match kind {
        "class" => p.classes.len(),
        "actor" => p.actors.len(),
        "item" => p.items.len(),
        "skill" => p.skills.len(),
        "enemy" => p.enemies.len(),
        "troop" => p.troops.len(),
        "look" => p.looks.len(),
        "creature" => p.creatures.len(),
        "trainer" => p.trainers.len(),
        "element" => p.elements.len(),
        "kart" => p.race.karts.len(),
        "track" => p.race.tracks.len(),
        "cup" => p.race.cups.len(),
        "building" => p.simdb.buildings.len(),
        "unit" => p.simdb.units.len(),
        "sim" => p.simdb.sims.len(),
        _ => 1,
    }
}

/// Sezioni da mostrare, nell'ordine dello schermo.
/// Prima le famiglie dei generi che il gioco usa (il suo genere), poi il gioco di ruolo, Gioco in fondo.
pub fn visible(ed: &Editor) -> Vec<usize> {
    let p = &ed.proj;
    let show = |i: usize| ed.all_sec || i == ed.sec || used(p, i);
    let mut v: Vec<usize> = Vec::with_capacity(SECTIONS.len());
    for pass in 0..2 {
        for (k, fam) in FAMS.iter().enumerate() {
            // Primo giro: le famiglie dei generi nuovi in uso; secondo giro: le altre.
            let lead = k < 3 && used(p, fam[0]);
            if lead == (pass == 0) {
                v.extend(fam.iter().copied().filter(|&i| show(i)));
            }
        }
    }
    v.push(7);
    v
}

/// Ci sono sezioni nascoste (serve il pulsante "Altre sezioni").
pub fn hidden(ed: &Editor) -> bool {
    ed.all_sec || (0..SECTIONS.len()).any(|i| !used(&ed.proj, i))
}

/// Elementi della griglia delle sezioni: (nome, operazione, scelta).
pub fn chips(ed: &Editor) -> Vec<(&'static str, crate::editor::Op, bool)> {
    use crate::editor::Op;
    let mut v: Vec<_> = visible(ed).into_iter().map(|i| (SECTIONS[i].0, Op::Sec(i as u8), ed.sec == i)).collect();
    if hidden(ed) {
        v.push((if ed.all_sec { "Meno" } else { "Altre…" }, Op::AllSec, false));
    }
    v
}

/// Sezione seguente o precedente tra quelle visibili (tastiera).
pub fn step(ed: &Editor, d: i32) -> usize {
    let v = visible(ed);
    let i = v.iter().position(|&s| s == ed.sec).unwrap_or(0) as i32;
    v[(i + d).rem_euclid(v.len() as i32) as usize]
}

/// Mostra o nasconde le sezioni che il gioco non usa.
pub fn toggle_all(ed: &mut Editor) {
    ed.all_sec = !ed.all_sec;
    if !ed.all_sec && !used(&ed.proj, ed.sec) {
        ed.sec = 0;
    }
    ed.status = (if ed.all_sec { "Tutte le sezioni: creature, corse, strategia…" } else { "Solo le sezioni che il gioco usa" }).into();
    ed.status_err = false;
}

/// Campi da non mostrare perché il gioco non li usa (vuoti e senza voci a cui riferirsi).
pub fn skip(p: &Project, fd: &Fd, v: &str) -> bool {
    let none = v.is_empty() || v == "0";
    match fd.k {
        "troop" | "rate" => none && p.troops.is_empty(),
        "battle" => p.enemies.is_empty() && p.troops.is_empty() && p.creatures.is_empty(),
        _ => false,
    }
}

/// Comandi degli eventi da proporre: quelli dei generi che il gioco non usa si nascondono.
pub fn cmd_used(p: &Project, kw: &str) -> bool {
    match kw {
        "battle" => !p.troops.is_empty(),
        "trainer" | "givemon" | "box" => !p.creatures.is_empty(),
        "race" => !p.race.cups.is_empty() || !p.race.tracks.is_empty(),
        "sim" => !p.simdb.sims.is_empty(),
        "shop" => !p.items.is_empty(),
        _ => true,
    }
}

// ------------------------------------------------------------------ scheda

/// Immagine della scheda di una voce.
pub enum Pic {
    None,
    /// Figure (aspetti) affiancate.
    Looks(Vec<String>),
    /// Creatura (specie).
    Creature(String),
    /// Anteprima di una mappa.
    Map(String),
    /// Tessera di colore.
    Swatch(u32),
}

/// Contenuto della scheda di una voce dei tipi nuovi: titolo, sottotitolo, statistiche, immagine.
pub type Card = (String, String, Vec<(&'static str, i32, i32)>, Pic);

fn names(p: &Project, kind: &str, list: &[String]) -> String {
    let all = ids(p, kind);
    let v: Vec<String> = list.iter().map(|x| all.iter().find(|(i, _)| i == x).map(|(_, n)| n.clone()).unwrap_or_else(|| x.clone())).collect();
    v.join(", ")
}

fn res(v: &[u32; 4]) -> String {
    let p: Vec<String> = (0..4).filter(|&i| v[i] > 0).map(|i| format!("{} {}", v[i], RES[i])).collect();
    if p.is_empty() {
        "gratis".into()
    } else {
        p.join(", ")
    }
}

pub fn card(p: &Project, kind: &str, id: &str) -> Option<Card> {
    Some(match kind {
        "creature" => {
            let c = get(&p.creatures, id)?;
            let el = get(&p.elements, &c.element).map(|e| e.name.clone()).unwrap_or_else(|| "senza elemento".into());
            let ev = match get(&p.creatures, &c.evolve) {
                Some(e) => format!(" · diventa {} al livello {}", e.name, c.evolve_lv),
                None => String::new(),
            };
            (c.name.clone(), format!("{el}{ev}"), vec![("PV", c.hp, 120), ("Attacco", c.atk, 120), ("Difesa", c.def, 120), ("Velocità", c.spd, 120)], Pic::Creature(c.id.clone()))
        }
        "trainer" => {
            let t = get(&p.trainers, id)?;
            let team: Vec<String> = t.team.iter().map(|(c, l)| format!("{} liv. {l}", get(&p.creatures, c).map(|x| x.name.as_str()).unwrap_or(c))).collect();
            (t.name.clone(), format!("Squadra: {}", team.join(", ")), vec![("Premio", t.reward as i32, 200)], Pic::Looks(vec![t.look.clone()]))
        }
        "element" => {
            let e = get(&p.elements, id)?;
            let sub = format!("Forte contro: {}  ·  debole contro: {}", names(p, "element", &e.strong), names(p, "element", &e.weak));
            (e.name.clone(), sub, Vec::new(), Pic::Swatch(e.color))
        }
        "kart" => {
            let k = get(&p.race.karts, id)?;
            let st = vec![("Velocità", k.speed as i32, 10), ("Accelerazione", k.accel as i32, 10), ("Aderenza", k.grip as i32, 10), ("Peso", k.weight as i32, 10)];
            (k.name.clone(), "Pilota di kart".into(), st, Pic::Looks(vec![k.look.clone()]))
        }
        "track" => {
            let t = get(&p.race.tracks, id)?;
            let m = p.map(&t.map).map(|m| m.name.clone()).unwrap_or_else(|| t.map.clone());
            (t.name.clone(), format!("Sulla mappa «{m}» · {} giri · {} traguardi", t.laps, t.checks.len()), Vec::new(), Pic::Map(t.map.clone()))
        }
        "cup" => {
            let c = get(&p.race.cups, id)?;
            (c.name.clone(), format!("{} gare: {}", c.tracks.len(), names(p, "track", &c.tracks)), Vec::new(), Pic::None)
        }
        "building" => {
            let b = get(&p.simdb.buildings, id)?;
            let mut sub = format!("{}×{} · costa {}", b.w, b.h, res(&b.cost));
            for (r, q, t) in &b.produce {
                sub.push_str(&format!(" · produce {q} {} ogni {t} s", RES[*r as usize % 4]));
            }
            let st = vec![("Resistenza", b.hp as i32, 1000), ("Abitanti", b.pop as i32, 20), ("Costruzione", b.build as i32, 60), ("Felicità", b.happy as i32, 20)];
            (b.name.clone(), sub, st, Pic::None)
        }
        "unit" => {
            let u = get(&p.simdb.units, id)?;
            let st = vec![("PV", u.hp as i32, 100), ("Attacco", u.atk as i32, 12), ("Velocità", u.speed as i32, 20), ("Gittata", u.range as i32, 6)];
            (u.name.clone(), format!("{}costa {}", if u.worker { "Lavoratore · " } else { "" }, res(&u.cost)), st, Pic::Looks(vec![u.look.clone()]))
        }
        "sim" => {
            let s = get(&p.simdb.sims, id)?;
            let goals: Vec<String> = s
                .goals
                .iter()
                .map(|g| match g {
                    Goal::Pop(n) => format!("{n} abitanti"),
                    Goal::Res(r, n) => format!("{n} {}", RES[*r as usize % 4]),
                    Goal::Build(b) => format!("costruire {}", names(p, "building", core::slice::from_ref(b))),
                    Goal::Waves => "resistere alle ondate".into(),
                })
                .collect();
            (s.name.clone(), format!("Obiettivo: {}", goals.join(", ")), Vec::new(), Pic::Map(s.map.clone()))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Op;

    fn load(name: &str) -> Editor {
        let src = std::fs::read_to_string(format!("{}/games/{name}.hgame", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut e = Editor::new(crate::format::parse(&src).unwrap());
        e.resize(1280, 800);
        e
    }

    #[test]
    fn sections_follow_the_game() {
        let e = load("kart");
        let v: Vec<&str> = visible(&e).iter().map(|&i| SECTIONS[i].1).collect();
        assert!(v.contains(&"kart") && v.contains(&"track") && v.contains(&"cup"));
        assert!(!v.contains(&"creature") && !v.contains(&"enemy"));
        let e = load("faro");
        let v: Vec<&str> = visible(&e).iter().map(|&i| SECTIONS[i].1).collect();
        assert!(v.contains(&"enemy") && !v.contains(&"kart"));
        assert_eq!(*v.last().unwrap(), "game");
    }

    #[test]
    fn every_new_section_edits_and_creates() {
        for (g, kinds) in [("mostri", &["creature", "trainer", "element"][..]), ("kart", &["kart", "track", "cup"]), ("citta", &["building", "unit", "sim"])] {
            let mut e = load(g);
            e.set_tab(crate::editor::Tab::Database);
            e.run(Op::AllSec);
            for k in kinds {
                let sec = SECTIONS.iter().position(|s| s.1 == *k).unwrap();
                e.run(Op::Sec(sec as u8));
                let before = e.proj.clone();
                // Riscrivere il nome uguale non cambia nulla: la riga si rilegge identica.
                let name = e.form()[0].v.clone();
                e.set_field(0, &format!("{name}!"));
                assert_ne!(e.proj, before, "{k}: il nome non cambia");
                e.set_field(0, &name);
                assert_eq!(crate::format::write(&e.proj), crate::format::write(&before), "{k}: andata e ritorno");
                // Ogni campo si legge; i numeri si cambiano con +.
                for (i, fl) in e.form().iter().enumerate() {
                    if let K::Num(..) = fl.t {
                        e.step(i, 1);
                    }
                }
                assert!(crate::format::parse(&crate::format::write(&e.proj)).is_ok(), "{k}: il gioco resta valido");
                assert!(card(&e.proj, k, &ids(&e.proj, k)[0].0).is_some());
                let n = ids(&e.proj, k).len();
                e.run(Op::New);
                assert_eq!(ids(&e.proj, k).len(), n + 1, "{k}: Nuovo ({})", e.status);
            }
        }
    }

    #[test]
    fn unused_fields_are_hidden() {
        let mut e = load("kart");
        e.set_tab(crate::editor::Tab::Mondo);
        assert!(!e.form().iter().any(|f| f.key == "troop" || f.key == "rate"));
        let mut e2 = load("faro");
        e2.set_tab(crate::editor::Tab::Mondo);
        assert!(e2.form().iter().any(|f| f.key == "troop"));
        e.run(Op::AllSec);
        assert!(visible(&e).len() == SECTIONS.len());
    }
}
