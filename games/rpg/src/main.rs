//! Versione host. Uso:
//!   rpg                          gioco da terminale: una riga di tasti per volta
//!                                (w/a/s/d muovi, z = A, x = B, q esci)
//!   rpg shot FILE.ppm W H KEYS   screenshot dopo aver premuto KEYS (es. "zz")

use haiku_editor::gui::Canvas;
use rpg::battle::{Phase, MOVES};
use rpg::roster::SPECIES;
use rpg::{draw, world, Button, Game, Mode};
use std::{env, fs, io::{self, BufRead, Write}};

const SEED: u32 = 0x2545_F491;

fn key(c: char) -> Option<Button> {
    Some(match c {
        'w' => Button::Up,
        's' => Button::Down,
        'a' => Button::Left,
        'd' => Button::Right,
        'z' => Button::A,
        'x' => Button::B,
        _ => return None,
    })
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut g = Game::new(SEED);
    if args.get(1).map(String::as_str) == Some("atlas") || args.get(1).map(String::as_str) == Some("squadra") {
        let (w, h): (usize, usize) = (args[3].parse().expect("W"), args[4].parse().expect("H"));
        let mut px = vec![0u32; w * h];
        if args[1] == "atlas" {
            draw::atlas(&mut Canvas { px: &mut px, w, h });
        } else {
            draw::squad(&mut Canvas { px: &mut px, w, h }, &g);
        }
        write_ppm(&args[2], w, h, &px);
        return;
    }
    if args.get(1).map(String::as_str) == Some("sheet") {
        let (w, h): (usize, usize) = (args[3].parse().expect("W"), args[4].parse().expect("H"));
        let mut px = vec![0u32; w * h];
        if args.get(5).map(String::as_str) == Some("intero") {
            draw::fullbody(&mut Canvas { px: &mut px, w, h });
        } else if args.get(5).map(String::as_str) == Some("ritratti") {
            draw::portraits(&mut Canvas { px: &mut px, w, h });
        } else if args.get(5).map(String::as_str) == Some("cast") {
            draw::cast(&mut Canvas { px: &mut px, w, h });
        } else {
            draw::sheet(&mut Canvas { px: &mut px, w, h });
        }
        write_ppm(&args[2], w, h, &px);
        return;
    }
    if args.get(1).map(String::as_str) == Some("shot") {
        let out = &args[2];
        let (w, h): (usize, usize) = (args[3].parse().expect("W"), args[4].parse().expect("H"));
        for c in args.get(5).map_or("", String::as_str).chars() {
            if let Some(b) = key(c) {
                g.press(b);
            }
        }
        for _ in 0..16 {
            g.tick();
        }
        let mut px = vec![0u32; w * h];
        draw::draw(&mut Canvas { px: &mut px, w, h }, &g);
        write_ppm(out, w, h, &px);
        println!("screenshot {out}");
        return;
    }
    show(&g);
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        for c in line.trim().chars() {
            if c == 'q' {
                return;
            }
            if let Some(b) = key(c) {
                g.press(b);
                g.tick();
                show(&g);
            }
        }
    }
}

fn write_ppm(out: &str, w: usize, h: usize, px: &[u32]) {
    let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
    for &p in px {
        data.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
    }
    fs::write(out, data).expect("scrittura ppm");
}

fn show(g: &Game) {
    let mut out = io::stdout().lock();
    if g.mode == Mode::Fight {
        let b = &g.battle;
        let me = g.party[g.active];
        let _ = writeln!(out, "\n{}  PS {}/{}", b.foe.s().name, b.foe.hp, b.foe.max_hp());
        let _ = writeln!(out, "{}  PS {}/{}", me.s().name, me.hp, me.max_hp());
        let _ = writeln!(out, "{}", b.msg.as_str());
        let items: Vec<&str> = match b.phase {
            Phase::Menu => vec!["LOTTA", "CATTURA", "FUGGI"],
            Phase::Moves => SPECIES[me.sp].moves().iter().map(|&m| MOVES[m].name).collect(),
            Phase::Done => vec![],
        };
        for (i, it) in items.iter().enumerate() {
            let mark = if i == b.cursor { ">" } else { " " };
            let _ = writeln!(out, "{mark} {it}");
        }
        let hint = match b.phase {
            Phase::Menu => "w/s scegli, z conferma",
            Phase::Moves => "w/s scegli, z usa, x indietro",
            Phase::Done => "z continua",
        };
        let _ = writeln!(out, "[{hint}]");
        return;
    }
    for y in 0..world::H {
        let row: String = (0..world::W)
            .map(|x| {
                if (x, y) == (g.x, g.y) {
                    '@'
                } else if world::npc_at(g.map, x, y).is_some() {
                    'N'
                } else {
                    world::tile(g.map, x, y)
                }
            })
            .collect();
        let _ = writeln!(out, "{row}");
    }
    match g.mode {
        Mode::Talk => {
            let _ = writeln!(out, "{}", g.text.split('|').nth(g.page).unwrap_or(""));
            let _ = writeln!(out, "[z per continuare]");
        }
        _ => {
            let _ = writeln!(out, "[wasd muovi, z parla]");
        }
    }
}
