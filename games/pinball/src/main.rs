//! Host: senza argomenti misura 600000 frame (bot); con `N` ne misura N; con `--play` gioca a terminale
//! (menu, gioco, pausa, fine, classifica); con `--shot-title|--shot-play|--shot-pause|--shot-over|--shot-scores
//! <file.ppm> [W H]` scrive un fotogramma vettoriale (default 1920×1080).
//! La classifica sta in `PINBALL_SCORES` (default `pinball_scores.txt`), i cinque punteggi più alti.
//! Il rendering sta in `screen.rs` (std); il core `pinball` è `no_std`.

extern crate alloc;
mod screen;

use pinball::{Input, Pinball, State, BUMPERS, FP, TABLE_H, TABLE_W};
use screen::{menu_text, on_menu_key, render, Next, Screen, Ui};
use std::io::{self, BufRead};
use std::path::PathBuf;
use std::time::Instant;

const COLS: usize = 40;
const ROWS: usize = 30;

fn bot(g: &Pinball, charge: &mut u32, frame: u32) -> Input {
    if g.state == State::Ready {
        let mut i = Input::default();
        if *charge < 30 {
            *charge += 1;
            i.plunger = true;
        } else {
            *charge = 0;
        }
        return i;
    }
    let flutter = (frame / 6) % 2 == 0;
    let (mut l, mut r) = (false, false);
    for b in g.balls.iter().filter(|b| b.live && b.pos.1 > 170 * FP) {
        if b.pos.0 < 80 * FP {
            l = true
        } else {
            r = true
        }
    }
    Input { left: l && flutter, right: r && flutter, plunger: false }
}

/// Un frame con il bot. `true` se la partita finisce (lo stato resta `Over`).
fn step(g: &mut Pinball, charge: &mut u32, frame: u32) -> bool {
    g.tick(bot(g, charge, frame));
    g.state == State::Over
}

fn put(grid: &mut [[u8; COLS]; ROWS], x: i64, y: i64, ch: u8) {
    let c = (x / FP * COLS as i64 / TABLE_W).clamp(0, COLS as i64 - 1) as usize;
    let r = (y / FP * ROWS as i64 / TABLE_H).clamp(0, ROWS as i64 - 1) as usize;
    grid[r][c] = ch;
}

fn ascii(g: &Pinball) -> String {
    let mut grid = [[b'.'; COLS]; ROWS];
    for c in BUMPERS {
        put(&mut grid, c.0 * FP, c.1 * FP, b'O');
    }
    for f in &g.flips {
        let t = f.tip();
        for k in 0..=8 {
            put(&mut grid, f.pivot.0 + (t.0 - f.pivot.0) * k / 8, f.pivot.1 + (t.1 - f.pivot.1) * k / 8, b'=');
        }
    }
    for b in g.balls.iter().filter(|b| b.live) {
        put(&mut grid, b.pos.0, b.pos.1, b'o');
    }
    grid.iter().map(|row| std::str::from_utf8(row).unwrap_or("")).collect::<Vec<_>>().join("\n")
}

fn score_path() -> PathBuf {
    std::env::var("PINBALL_SCORES").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("pinball_scores.txt"))
}

/// Cinque punteggi più alti, dal più alto. File mancante = classifica vuota.
fn load_top() -> [u32; 5] {
    let mut v: Vec<u32> = std::fs::read_to_string(score_path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    let mut top = [0u32; 5];
    for (slot, sc) in top.iter_mut().zip(v) {
        *slot = sc;
    }
    top
}

/// Registra un punteggio in classifica e lo salva. Ritorna la classifica aggiornata.
fn save_score(score: u32) -> [u32; 5] {
    let mut top = load_top();
    if score == 0 {
        return top;
    }
    let mut v: Vec<u32> = top.iter().copied().filter(|&s| s > 0).collect();
    v.push(score);
    v.sort_unstable_by(|a, b| b.cmp(a));
    v.truncate(5);
    let text: String = v.iter().map(|s| format!("{s}\n")).collect();
    if let Err(e) = std::fs::write(score_path(), text) {
        eprintln!("classifica non salvata: {e}");
    }
    top = [0; 5];
    for (slot, sc) in top.iter_mut().zip(v) {
        *slot = sc;
    }
    top
}

/// Fine partita: salva il punteggio e mostra la schermata di fine.
fn end_game(g: &Pinball, ui: &mut Ui) {
    ui.top = save_score(g.score);
    ui.screen = Screen::Over;
}

/// Gioco a terminale. Menu: `w`/`s` scelgono, invio conferma. In gioco: `z` sinistra, `m` destra,
/// invio tira la leva, `p` pausa; altri tasti avanzano di un secondo col bot. `q` esce.
fn interactive() {
    let mut g = Pinball::new();
    let mut ui = Ui::new(Screen::Title);
    ui.top = load_top();
    let (mut charge, mut f) = (0u32, 0u32);
    menu_text(&ui, &g);
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let key = line.trim();
        match ui.screen {
            Screen::Title => match key {
                "w" => ui.sel = ui.sel.saturating_sub(1),
                "s" => ui.sel = (ui.sel + 1).min(2),
                "" => match ui.sel {
                    0 => {
                        g.reset();
                        ui.screen = Screen::Play;
                    }
                    1 => ui.screen = Screen::Scores,
                    _ => break,
                },
                "q" => break,
                _ => {}
            },
            Screen::Scores => ui.screen = Screen::Title,
            Screen::Pause => match on_menu_key(Screen::Pause, key) {
                Next::Go(s) => ui.screen = s,
                Next::Quit => break,
                Next::Stay => {}
            },
            Screen::Over => match key {
                "" | "r" => {
                    g.reset();
                    ui.screen = Screen::Play;
                }
                "m" => ui.screen = Screen::Title,
                "q" => break,
                _ => {}
            },
            Screen::Play => match key {
                "p" => ui.screen = Screen::Pause,
                "q" => break,
                "z" | "m" | "" => {
                    // comandi umani: z sinistra, m destra, invio leva (tenuta, poi rilascio)
                    let inp = match key {
                        "z" => Input { left: true, ..Input::default() },
                        "m" => Input { right: true, ..Input::default() },
                        _ => Input { plunger: true, ..Input::default() },
                    };
                    for _ in 0..60 {
                        g.tick(inp);
                        if g.state == State::Over {
                            end_game(&g, &mut ui);
                            break;
                        }
                    }
                    if key.is_empty() && ui.screen == Screen::Play {
                        g.tick(Input::default());
                    }
                }
                _ => {
                    for _ in 0..60 {
                        if step(&mut g, &mut charge, f) {
                            end_game(&g, &mut ui);
                            break;
                        }
                        f = f.wrapping_add(1);
                    }
                }
            },
        }
        if ui.screen == Screen::Play {
            println!("{}\npunti {}  vite {}  record {}", ascii(&g), g.score, g.lives, g.high);
        } else {
            menu_text(&ui, &g);
        }
    }
}

fn shot(path: &str, screen: Screen, size: (usize, usize)) {
    let mut g = Pinball::new();
    let mut charge = 0u32;
    // il titolo e la classifica si mostrano senza partita avviata
    let warm = if matches!(screen, Screen::Title | Screen::Scores) { 0 } else { 600 };
    for f in 0..warm {
        if step(&mut g, &mut charge, f) {
            break;
        }
    }
    let ui = Ui { screen, sel: 0, top: load_top() };
    let im = render(&g, &ui, size.0, size.1);
    let mut out = std::fs::File::create(path).expect("impossibile creare il file");
    im.write_ppm(&mut out).expect("scrittura fallita");
    println!("fotogramma {}x{} scritto in {path}", im.w, im.h);
}

fn bench(frames: u32) {
    let mut g = Pinball::new();
    let (mut charge, mut games) = (0u32, 0u32);
    let start = Instant::now();
    for f in 0..frames {
        if step(&mut g, &mut charge, f) {
            games += 1;
            g.reset();
        }
    }
    let ns = start.elapsed().as_nanos() / frames.max(1) as u128;
    println!("{frames} frame, {games} partite finite, record {}", g.high);
    println!("costo: {ns} ns/frame = {:.4}% del budget 60 Hz", ns as f64 / 166_666.0 * 100.0);
    println!("{}", ascii(&g));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.as_slice() {
        [_] => bench(600_000),
        [_, flag] if flag == "--play" => interactive(),
        [_, flag, path, rest @ ..] if flag.starts_with("--shot-") => {
            let size = match rest {
                [w, h] => (w.parse().expect("larghezza"), h.parse().expect("altezza")),
                _ => (1920, 1080),
            };
            match flag.as_str() {
                "--shot-title" => shot(path, Screen::Title, size),
                "--shot-play" => shot(path, Screen::Play, size),
                "--shot-pause" => shot(path, Screen::Pause, size),
                "--shot-over" => shot(path, Screen::Over, size),
                "--shot-scores" => shot(path, Screen::Scores, size),
                _ => eprintln!("uso: pinball [N] | --play | --shot-*<file.ppm> [W H]"),
            }
        }
        [_, n] => bench(n.parse().unwrap_or(600_000)),
        _ => eprintln!("uso: pinball [N] | --play | --shot-*<file.ppm> [W H]"),
    }
}
