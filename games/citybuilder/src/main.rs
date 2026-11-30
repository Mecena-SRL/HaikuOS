//! Città-impero da terminale. Comandi: `t` fine turno, `b <edificio> <x> <y>`,
//! `r` ricerca irrigazione, `q` esci. Edifici: casa, fattoria, legno, cava, mercato, biblioteca.

use citybuilder::menu::{on_menu_key, Next, Screen};
use citybuilder::{Building, Difficulty, Game, Status, Terrain};
use std::io::{self, BufRead};

const HELP: &str = "comandi: w a s d cursore | b <casa|fattoria|legno|cava|mercato|biblioteca> cantiere sul cursore | x demolisci | m scambia 5 oro in 6 cibo | t fine turno | r ricerca | p pausa | q esci | ? aiuto";

fn main() {
    // `--difficolta facile|normale|difficile`: soglia di vittoria per entrambi.
    let diff = std::env::args()
        .position(|a| a == "--difficolta")
        .and_then(|p| std::env::args().nth(p + 1))
        .and_then(|n| Difficulty::from_name(&n))
        .unwrap_or(Difficulty::Normale);
    let mut g = Game::with_difficulty(24, 12, 0x4841494B55, diff);
    // `--shot <file.ppm>` (partita), `--shot-title` e `--shot-pause`: fotogrammi grafici, senza terminale.
    let args: Vec<String> = std::env::args().collect();
    // `--shot-zoom <file> <livello 1-4> <x> <y> [W H]`: zoom gerarchico, ogni livello divide in 2x2.
    if let [_, flag, path, zoom, x, y, rest @ ..] = args.as_slice() {
        if flag == "--shot-zoom" {
            let (w, h) = match rest {
                [w, h] => (w.parse().expect("larghezza"), h.parse().expect("altezza")),
                _ => (1920, 1080),
            };
            let level: u8 = zoom.parse().expect("livello 1-4");
            let (tx, ty): (usize, usize) = (x.parse().expect("x"), y.parse().expect("y"));
            let region = citybuilder::view::level_region(g.map.w, g.map.h, level, tx, ty);
            shot_avanzata(&mut g, path, w, h, Some((region, true, level)));
            return;
        }
    }
    if let [_, flag, path, rest @ ..] = args.as_slice() {
        let screen = match flag.as_str() {
            "--shot" => Some(Screen::Play),
            "--shot-title" => Some(Screen::Title),
            "--shot-pause" => Some(Screen::Pause),
            "--shot-avanzato" => Some(Screen::Play),
            _ => None,
        };
        if let Some(screen) = screen {
            // Facoltativo `W H`: risoluzione della scena vettoriale (default 1920x1080).
            let (w, h) = match rest {
                [w, h] => (w.parse().expect("larghezza"), h.parse().expect("altezza")),
                _ => (1920, 1080),
            };
            if flag == "--shot-avanzato" {
                shot_avanzata(&mut g, path, w, h, None);
            } else {
                shot(&mut g, path, screen, w, h);
            }
            return;
        }
    }
    let mut screen = Screen::Title;
    menu_text(screen);
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let key = line.trim();
        if screen != Screen::Play {
            match on_menu_key(screen, key) {
                Next::Go(s) => screen = s,
                Next::Quit => break,
                Next::Stay => {}
            }
            if screen == Screen::Play {
                draw(&g);
            } else {
                menu_text(screen);
            }
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["p"] => {
                screen = Screen::Pause;
                draw(&g);
                menu_text(screen);
                continue;
            }
            ["t"] => {
                let before = (g.player.citizens, g.player.stock.food, g.player.stock.wood);
                g.end_turn();
                if let Some(ev) = g.event {
                    println!("evento: {}", ev.name());
                }
                println!(
                    "Turno {}: cittadini {} -> {}, cibo {} -> {}, legno {} -> {}",
                    g.turns,
                    before.0,
                    g.player.citizens,
                    before.1,
                    g.player.stock.food,
                    before.2,
                    g.player.stock.wood
                );
            }
            ["?"] => println!("{HELP}"),
            ["r"] => {
                if g.player.irrigation {
                    println!("irrigazione già ricercata");
                } else if !g.player.research_irrigation() {
                    println!(
                        "ricerca non disponibile: servono {} conoscenza, ne hai {}",
                        citybuilder::IRRIGATION_COST,
                        g.player.knowledge
                    );
                }
            }
            ["b", name, x, y] => {
                match (parse_building(name), x.parse::<usize>(), y.parse::<usize>()) {
                    (Some(b), Ok(x), Ok(y)) if x < g.map.w && y < g.map.h => {
                        let i = g.map.idx(x, y);
                        if let Err(e) = g.player.build(&g.map, i, b) {
                            println!("impossibile: {}", errore_costruzione(&g.player, b, e));
                        }
                    }
                    _ => println!("coordinate o edificio non validi"),
                }
            }
            ["m"] => {
                if let Err(e) = g.player.trade_gold() {
                    println!("impossibile: {e}");
                }
            }
            ["x"] => {
                if let Err(e) = g.demolish_cursor() {
                    println!("impossibile: {e}");
                }
            }
            ["w"] => g.move_cursor(0, -1),
            ["s"] => g.move_cursor(0, 1),
            ["a"] => g.move_cursor(-1, 0),
            ["d"] => g.move_cursor(1, 0),
            ["b", name] => match parse_building(name) {
                Some(b) => {
                    let (x, y) = g.cursor;
                    let i = g.map.idx(x, y);
                    if let Err(e) = g.player.build(&g.map, i, b) {
                        println!("impossibile: {}", errore_costruzione(&g.player, b, e));
                    }
                }
                None => println!("edificio sconosciuto"),
            },
            ["q"] => break,
            _ => println!("comando non valido. Scrivi ? per l'aiuto."),
        }
        draw(&g);
        match g.status() {
            Status::Won => {
                println!("Vittoria: {} cittadini!", g.win_pop);
                break;
            }
            Status::Draw => {
                println!("Pareggio: entrambi a {} cittadini.", g.win_pop);
                break;
            }
            Status::Lost => {
                println!("Sconfitta.");
                break;
            }
            Status::Playing => {}
        }
    }
}

fn parse_building(s: &str) -> Option<Building> {
    Some(match s {
        "casa" => Building::House,
        "fattoria" => Building::Farm,
        "legno" => Building::Lumber,
        "cava" => Building::Quarry,
        "mercato" => Building::Market,
        "biblioteca" => Building::Library,
        _ => return None,
    })
}

/// Solo rendering: legge lo stato, non lo modifica.
fn glyph(g: &Game, i: usize) -> char {
    if let Some(b) = g.player.building_at(i) {
        return match b {
            Building::House => 'H',
            Building::Farm => 'F',
            Building::Lumber => 'L',
            Building::Quarry => 'Q',
            Building::Market => 'M',
            Building::Library => 'B',
        };
    }
    if g.player.site_at(i).is_some() || g.rival.site_at(i).is_some() {
        return '_';
    }
    if g.rival.building_at(i).is_some() {
        return 'x';
    }
    match g.map.terrain(i) {
        Some(Terrain::Grass) => '.',
        Some(Terrain::Forest) => 'T',
        Some(Terrain::Mountain) => '^',
        Some(Terrain::Water) => '~',
        None => '?',
    }
}

/// Testo dei menu di avvio e pausa (il terminale non ha grafica).
fn menu_text(s: Screen) {
    match s {
        Screen::Title => println!("CITTÀ-IMPERO\nINVIO per iniziare, q per uscire"),
        Screen::Pause => println!("PAUSA: r riprendi, q esci"),
        Screen::Play => {}
    }
}

fn terrain_name(t: Option<Terrain>) -> &'static str {
    match t {
        Some(Terrain::Grass) => "erba",
        Some(Terrain::Forest) => "foresta",
        Some(Terrain::Mountain) => "montagna",
        Some(Terrain::Water) => "acqua",
        None => "sconosciuto",
    }
}

fn draw(g: &Game) {
    for y in 0..g.map.h {
        let row: String = (0..g.map.w)
            .map(|x| {
                let c = glyph(g, g.map.idx(x, y));
                if g.cursor == (x, y) {
                    format!("[{c}]")
                } else {
                    format!(" {c} ")
                }
            })
            .collect();
        println!("{row}");
    }
    let (cx, cy) = g.cursor;
    let i = g.map.idx(cx, cy);
    let occupato = g.player.building_at(i).is_some() || g.rival.building_at(i).is_some();
    println!(
        "cursore ({cx},{cy}): {}, {}",
        terrain_name(g.map.terrain(i)),
        if occupato { "occupato" } else { "libero" }
    );
    // Motivo del blocco: azione del turno o crescita, per il giocatore.
    if g.player.action_used() {
        println!("azione: già usata questo turno, passa il turno con t");
    } else {
        println!("azione: disponibile");
    }
    println!("legenda: H casa F fattoria L legnaia Q cava M mercato B biblioteca _ cantiere x IA . erba T foresta ^ montagna ~ acqua");
    let s = g.player.stock;
    println!(
        "pop {}/{}  cibo {}  legno {}  pietra {}  oro {}  conoscenza {}  turno {}/{}",
        g.player.citizens,
        g.win_pop,
        s.food,
        s.wood,
        s.stone,
        s.gold,
        g.player.knowledge,
        g.turns,
        citybuilder::MAX_TURNS
    );
    if let Some(motivo) = g.player.growth_block() {
        println!("crescita ferma: {motivo}");
    }
    // Conto alla rovescia: sempre visibile; il tipo di evento si rivela a 3 turni.
    if let Some((n, ev)) = g.next_event() {
        let quando = if n == 1 { "turno" } else { "turni" };
        if n <= 3 {
            println!("preavviso: tra {n} {quando} {}", ev.name());
        } else {
            println!("prossimo evento tra {n} turni (si rivela a 3)");
        }
    }
    // Corsa: cittadini di entrambi sulla soglia di vittoria.
    println!(
        "corsa: tu {}/{} | IA {}/{} | turni {}/{}",
        g.player.citizens,
        g.win_pop,
        g.rival.citizens,
        g.win_pop,
        g.turns,
        citybuilder::MAX_TURNS
    );
    if g.endgame() {
        println!(
            "ultimi turni: {} al tetto",
            citybuilder::MAX_TURNS - g.turns
        );
    }
    let bilancio = g.player.food_balance();
    if bilancio >= 0 {
        println!("cibo: {:+} a turno (scorte {})", bilancio, g.player.stock.food);
    } else {
        let giorni = g.player.stock.food / (-bilancio);
        println!("cibo: {} a turno, scorte per {} turni", bilancio, giorni);
    }
    if g.player.stock.food < 2 {
        println!("attenzione: cibo basso, con zero cibo perdi un cittadino");
    }
    println!(
        "IA (x): pop {}, stile {} | profilo {}, difficoltà {}",
        g.rival.citizens,
        g.rival_style.name(),
        g.profile,
        match g.win_pop {
            40 => "facile",
            60 => "difficile",
            _ => "normale",
        }
    );
}

/// Gioca alcuni turni con poche costruzioni valide e scrive un PPM.
/// Partita avanzata (45 turni, molte costruzioni), per gli screenshot di gioco maturo.
fn shot_avanzata(g: &mut Game, path: &str, w: usize, h: usize, zoom: Option<((f32, f32, f32, f32), bool, u8)>) {
    let ciclo = [
        Building::House,
        Building::Farm,
        Building::Lumber,
        Building::Quarry,
        Building::Market,
        Building::Library,
        Building::Farm,
        Building::House,
    ];
    for t in 0..45 {
        let b = ciclo[t % ciclo.len()];
        let spot = (0..g.map.w * g.map.h).find(|&i| {
            g.player.building_at(i).is_none()
                && g.player.site_at(i).is_none()
                && g.map.terrain(i).is_some_and(|tr| tr != Terrain::Water)
                && b.terrain()
                    .is_none_or(|need| g.map.terrain(i) == Some(need))
        });
        if let Some(i) = spot {
            let _ = g.player.build(&g.map, i, b);
        }
        if t % 5 == 4 {
            g.player.knowledge += 10;
            g.player.research_irrigation();
        }
        g.end_turn();
    }
    let frame = match zoom {
        Some((region, split, livello)) => citybuilder::view::render_region(g, w, h, region, split, livello),
        None => citybuilder::view::render(g, w, h),
    };
    let out = std::fs::File::create(path).expect("impossibile creare il file");
    let mut out = std::io::BufWriter::new(out);
    frame.write_ppm(&mut out).expect("scrittura fallita");
    println!(
        "fotogramma avanzato {}x{} scritto in {path} (turno {})",
        frame.w, frame.h, g.turns
    );
}

fn shot(g: &mut Game, path: &str, screen: Screen, w: usize, h: usize) {
    for _ in 0..6 {
        g.end_turn();
    }
    let plan = [
        Building::Farm,
        Building::House,
        Building::Lumber,
        Building::Quarry,
        Building::Farm,
    ];
    for b in plan {
        let spot = (0..g.map.w * g.map.h).find(|&i| {
            g.player.building_at(i).is_none()
                && g.map.terrain(i).is_some_and(|t| t != Terrain::Water)
                && b.terrain()
                    .is_none_or(|need| g.map.terrain(i) == Some(need))
        });
        if let Some(i) = spot {
            let _ = g.player.build(&g.map, i, b);
        }
        g.end_turn();
    }
    let mut frame = citybuilder::view::render(g, w, h);
    citybuilder::view::overlay(&mut frame, screen);
    let out = std::fs::File::create(path).expect("impossibile creare il file");
    let mut out = std::io::BufWriter::new(out);
    frame.write_ppm(&mut out).expect("scrittura fallita");
    println!("fotogramma {}x{} scritto in {path}", frame.w, frame.h);
}

/// Messaggio di errore con il dettaglio utile: cosa manca, o quale terreno serve.
fn errore_costruzione(e_: &citybuilder::Empire, b: Building, e: citybuilder::BuildError) -> String {
    use citybuilder::BuildError;
    match e {
        BuildError::NoResources => e_.missing(b).as_str().to_string(),
        BuildError::WrongTerrain => {
            let nome = match b.terrain() {
                Some(Terrain::Grass) => "erba",
                Some(Terrain::Forest) => "foresta",
                Some(Terrain::Mountain) => "montagna",
                _ => "terreno libero",
            };
            format!("va costruito su {nome}")
        }
        _ => e.to_string(),
    }
}
