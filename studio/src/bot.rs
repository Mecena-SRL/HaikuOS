//! Giocatore automatico: cammina con la ricerca in ampiezza, parla, apre, attraversa porte e
//! chiude dialoghi e battaglie premendo Ok. Serve ai test e al playtest MCP: un percorso è una
//! lista di passi testuali (`goto 3 4`, `talk 6 3`, `key ok`, `wait 60`, `menu`).

use crate::battle::Phase;
use crate::model::{Dir, ItemKind, SkillKind, ThingKind};
use crate::play::{Key, Mode, Play};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec;

/// Tick massimi per un singolo passo prima di arrendersi.
const LIMIT: u32 = 20_000;

/// Fermo e libero: si cammina, nessuno script, nessuna animazione.
pub fn idle(p: &Play) -> bool {
    matches!(p.mode, Mode::Walk) && !p.moving() && !p.vm.busy() && p.fade == 0
}

/// Avanza finché il gioco è fermo: Ok su dialoghi, scelte (prima opzione) e battaglie,
/// Annulla su menu e negozi; gli scenari di strategia li gioca `Sim::auto`. `false` se non si ferma entro il limite.
pub fn settle(p: &mut Play) -> bool {
    for _ in 0..LIMIT {
        if p.won || p.lost || idle(p) {
            return true;
        }
        match p.mode {
            Mode::Battle(_) => fight(p),
            Mode::Mon(_) => {
                let k = crate::monster::auto(p);
                p.key(k);
            }
            // Strategia: gioca il giocatore automatico a velocità 4, poi Ok sul riquadro finale.
            Mode::Sim(ref mut s) => {
                if s.over.is_some() {
                    p.key(Key::Ok);
                } else {
                    s.bot = true;
                    s.speed = 4;
                }
            }
            Mode::Race(_) => {
                if !crate::race::autodrive(p) {
                    return false;
                }
                continue;
            }
            Mode::Message { .. } | Mode::Choice { .. } => p.key(Key::Ok),
            Mode::Menu(_) | Mode::Shop(_) => p.key(Key::Cancel),
            _ => {}
        }
        p.tick();
    }
    false
}

/// Tattica semplice in battaglia: cura sotto un terzo dei PV, altrimenti l'abilità offensiva
/// più forte che si può pagare, altrimenti attacco. Bersaglio: quello proposto.
fn fight(p: &mut Play) {
    let Mode::Battle(b) = &p.mode else { return };
    let pr = &p.proj;
    let opts = b.options(pr);
    let best_skill = |h: usize| -> Option<usize> {
        let u = &b.units[h];
        let mut best: Option<(usize, i32)> = None;
        for (i, id) in u.skills.iter().enumerate() {
            if let Some(s) = pr.skill(id) {
                if s.kind != SkillKind::Heal && s.mp <= u.mp && best.is_none_or(|(_, pw)| s.power > pw) {
                    best = Some((i, s.power));
                }
            }
        }
        best.map(|b| b.0)
    };
    let heal_item = opts.iter().position(|o| pr.items.iter().any(|it| it.kind == ItemKind::Heal && o.starts_with(it.name.as_str())));
    let want = match &b.phase {
        Phase::Cmd { hero, .. } => {
            let u = &b.units[*hero];
            let hurt = u.hp * 3 < u.max_hp && b.bag.iter().any(|(id, n)| *n > 0 && pr.item(id).is_some_and(|it| it.kind == ItemKind::Heal));
            if hurt {
                2
            } else if best_skill(*hero).is_some() {
                1
            } else {
                0
            }
        }
        Phase::Skill { hero, .. } => best_skill(*hero).unwrap_or(0),
        Phase::Item { .. } => heal_item.unwrap_or(0),
        _ => b.cursor(pr),
    };
    let cur = b.cursor(pr);
    p.key(if cur < want { Key::Down } else if cur > want { Key::Up } else { Key::Ok });
}

fn key_of(d: Dir) -> Key {
    match d {
        Dir::Up => Key::Up,
        Dir::Down => Key::Down,
        Dir::Left => Key::Left,
        Dir::Right => Key::Right,
    }
}

/// Cella da evitare lungo il percorso: porte e trigger visibili (si entra solo se sono la meta).
fn trap(p: &Play, x: i32, y: i32) -> bool {
    let m = p.cur_map();
    m.things.iter().enumerate().any(|(i, t)| {
        t.x as i32 == x && t.y as i32 == y && matches!(t.kind, ThingKind::Door { .. } | ThingKind::Trigger { .. }) && p.visible(p.map, i)
    })
}

/// Prima direzione del percorso più breve fino a (tx, ty).
fn route(p: &Play, tx: i32, ty: i32) -> Option<Dir> {
    let m = p.cur_map();
    let (w, h) = (m.w as i32, m.h as i32);
    let start = (p.me.x as i32, p.me.y as i32);
    let mut from = vec![None::<Dir>; (w * h) as usize];
    let mut q = VecDeque::new();
    q.push_back(start);
    let dirs = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];
    while let Some((x, y)) = q.pop_front() {
        if (x, y) == (tx, ty) {
            // Risale fino alla cella accanto alla partenza.
            let (mut cx, mut cy) = (x, y);
            loop {
                let d = from[(cy * w + cx) as usize]?;
                let (dx, dy) = d.delta();
                if (cx - dx, cy - dy) == start {
                    return Some(d);
                }
                cx -= dx;
                cy -= dy;
            }
        }
        for d in dirs {
            let (dx, dy) = d.delta();
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h || (nx, ny) == start || from[(ny * w + nx) as usize].is_some() {
                continue;
            }
            let goal = (nx, ny) == (tx, ty);
            if goal || (p.free(nx, ny) && !trap(p, nx, ny)) {
                if goal && !p.free(nx, ny) {
                    continue;
                }
                from[(ny * w + nx) as usize] = Some(d);
                q.push_back((nx, ny));
            }
        }
    }
    None
}

/// Cammina fino a (x, y) sulla mappa corrente (se è una porta, la attraversa).
pub fn goto(p: &mut Play, x: i32, y: i32) -> Result<(), String> {
    let map = p.map;
    for _ in 0..512 {
        if !settle(p) {
            return Err("il gioco non si ferma".into());
        }
        if p.won || p.lost || p.map != map || (p.me.x as i32, p.me.y as i32) == (x, y) {
            return Ok(());
        }
        let d = route(p, x, y).ok_or_else(|| format!("nessun percorso verso {x},{y} da {},{}", p.me.x, p.me.y))?;
        p.key(key_of(d));
        p.tick();
    }
    Err(format!("troppi passi verso {x},{y}"))
}

/// Raggiunge una cella accanto a (x, y), si gira verso di essa e preme Ok.
pub fn talk(p: &mut Play, x: i32, y: i32) -> Result<(), String> {
    let mut best: Option<(Dir, i32, i32)> = None;
    for d in [Dir::Down, Dir::Up, Dir::Left, Dir::Right] {
        let (dx, dy) = d.delta();
        let (ax, ay) = (x - dx, y - dy);
        let here = (p.me.x as i32, p.me.y as i32) == (ax, ay);
        if here || (p.free(ax, ay) && !trap(p, ax, ay) && route(p, ax, ay).is_some()) {
            best = Some((d, ax, ay));
            if here {
                break;
            }
        }
    }
    let (d, ax, ay) = best.ok_or_else(|| format!("{x},{y} non si raggiunge"))?;
    goto(p, ax, ay)?;
    p.key(key_of(d));
    p.tick();
    settle(p);
    p.key(Key::Ok);
    p.tick();
    if settle(p) {
        Ok(())
    } else {
        Err("il gioco non si ferma".into())
    }
}

/// Esegue un passo testuale. Passi: `goto X Y`, `talk X Y`, `key up|down|left|right|ok|cancel|menu`,
/// `wait N` (tick), `settle`, `wild CREATURA LIVELLO` (incontro selvatico, preset mostri);
/// strategia: `startsim ID`, `sim SECONDI` (gioca il bot), `simcur X Y`.
/// corsa: `drive N` (il bot guida N tick) e `race` (guida fino in fondo).
pub fn step(p: &mut Play, line: &str) -> Result<(), String> {
    let w: alloc::vec::Vec<&str> = line.split_whitespace().collect();
    let n = |i: usize| -> Result<i32, String> { w.get(i).and_then(|s| s.parse().ok()).ok_or_else(|| format!("'{line}': numero mancante")) };
    match w.first().copied() {
        None => Ok(()),
        Some("goto") => goto(p, n(1)?, n(2)?),
        Some("talk") => talk(p, n(1)?, n(2)?),
        Some("wait") => {
            for _ in 0..n(1)? {
                p.tick();
            }
            Ok(())
        }
        Some("startsim") => {
            p.start_sim(w.get(1).copied().unwrap_or(""));
            matches!(p.mode, Mode::Sim(_)).then_some(()).ok_or_else(|| "scenario inesistente".into())
        }
        Some("sim") => {
            // Il giocatore automatico gioca N secondi dello scenario in corso.
            let Mode::Sim(s) = &mut p.mode else { return Err("nessuno scenario in corso".into()) };
            let end = s.t + n(1)? as u32 * crate::sim::TPS;
            s.bot = true;
            s.speed = 4;
            while s.t < end && s.over.is_none() {
                s.tick();
            }
            s.speed = 1;
            s.bot = false;
            Ok(())
        }
        Some("simcur") => {
            let Mode::Sim(s) = &mut p.mode else { return Err("nessuno scenario in corso".into()) };
            s.cur = (n(1)?, n(2)?);
            s.cam = (s.cur.0 * crate::sim::FX + 128, s.cur.1 * crate::sim::FX + 128);
            Ok(())
        }
        Some("drive") => {
            crate::race::drive(p, n(1)? as u32);
            Ok(())
        }
        Some("race") => crate::race::autodrive(p).then_some(()).ok_or_else(|| "la corsa non finisce".into()),
        Some("settle") => settle(p).then_some(()).ok_or_else(|| "il gioco non si ferma".into()),
        Some("wild") => {
            crate::monster::start_wild(p, w.get(1).copied().unwrap_or(""), n(2)? as u8);
            Ok(())
        }
        Some("key") => {
            let k = match w.get(1).copied() {
                Some("up") => Key::Up,
                Some("down") => Key::Down,
                Some("left") => Key::Left,
                Some("right") => Key::Right,
                Some("ok") => Key::Ok,
                Some("cancel") => Key::Cancel,
                Some("menu") => Key::Menu,
                o => return Err(format!("tasto sconosciuto {o:?}")),
            };
            p.key(k);
            p.tick();
            Ok(())
        }
        Some(o) => Err(format!("passo sconosciuto '{o}' (goto, talk, key, wait, settle, wild, startsim, sim, simcur, drive, race)")),
    }
}
