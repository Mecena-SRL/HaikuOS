//! Scacchi di HaikuOS, binario host. Uso:
//!   chess                          partita da terminale contro il motore (mosse in SAN o UCI)
//!   chess perft FEN DEPTH          conta le foglie (con "divide" per ogni mossa)
//!   chess search FEN [MS] [DEPTH]  ricerca: mossa, punteggio, PV, nodi/s
//!   chess bench                    ricerca fissa su posizioni note (nodi e tempo)
//!   chess selfplay L1 L2 [N]       N partite fra due livelli, risultato in PGN
//!   chess shot OUT.ppm W H SCENA   screenshot dell'interfaccia (vedi `shots`)

use chess::game::Game;
use chess::pgn::{self, Tags};
use chess::search::{self, Limits, TimeSource, TtEntry};
use chess::{perft, Move, Position, WHITE};
use std::io::{self, BufRead, Write};
use std::time::Instant;

mod shots;

pub struct HostClock(pub Instant);
impl TimeSource for HostClock {
    fn now_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
}

fn tt() -> Vec<TtEntry> {
    vec![TtEntry::default(); 1 << 20]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("perft") => cmd_perft(&args[2], args[3].parse().expect("profondità")),
        Some("search") => cmd_search(&args[2], args.get(3).map_or(2000, |s| s.parse().unwrap()), args.get(4).map_or(64, |s| s.parse().unwrap())),
        Some("bench") => cmd_bench(),
        Some("selfplay") => cmd_selfplay(args[2].parse().unwrap(), args[3].parse().unwrap(), args.get(4).map_or(1, |s| s.parse().unwrap())),
        Some("shot") => shots::cmd_shot(&args[2..]),
        _ => play_terminal(),
    }
}

fn cmd_perft(fen: &str, depth: u32) {
    let mut p = Position::from_fen(fen).expect("FEN non valida");
    let t = Instant::now();
    let mut total = 0;
    for m in p.legal_moves().iter() {
        let u = p.make(m);
        let n = if depth > 1 { perft(&mut p, depth - 1) } else { 1 };
        p.unmake(m, &u);
        println!("{} {n}", m.uci());
        total += n;
    }
    let s = t.elapsed().as_secs_f64();
    println!("\ntotale {total} in {s:.2} s ({:.1} Mnodi/s)", total as f64 / s / 1e6);
}

fn pv_string(p: &Position, r: &search::SearchResult) -> String {
    let mut g = Game::from_position(p.clone());
    let mut out = Vec::new();
    for &m in &r.pv[..r.pv_len] {
        if !g.play(m) {
            break;
        }
        out.push(g.san(g.ply() - 1).to_string());
    }
    out.join(" ")
}

fn cmd_search(fen: &str, ms: u64, depth: u8) {
    let p = Position::from_fen(fen).expect("FEN non valida");
    let mut tt = tt();
    let clock = HostClock(Instant::now());
    let mut s = search::Search::new(&p, &[p.hash], &mut tt, &clock, Limits { time_ms: ms, depth, ..Limits::default() });
    while s.step() {
        let r = s.result();
        let t = clock.now_ms().max(1);
        let score = match r.mate_in() {
            Some(m) => format!("matto {m}"),
            None => format!("{:+.2}", r.score as f64 / 100.0),
        };
        println!("prof {:2}  {score:>9}  {:>9} nodi  {:>5} ms  {:>6} knps  {}", r.depth, r.nodes, t, r.nodes / t, pv_string(&p, &r));
    }
    println!("mossa: {}", s.result().best.uci());
}

const BENCH: [&str; 6] = [
    chess::START_FEN,
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "2rr3k/pp3pp1/1nnqbN1p/3pN3/2pP4/2P3Q1/PPB4P/R4RK1 w - - 0 1",
    "6k1/5p2/6p1/8/7p/8/6PP/6K1 b - - 0 1",
];

fn cmd_bench() {
    let clock = HostClock(Instant::now());
    let mut nodes = 0;
    for f in BENCH {
        let p = Position::from_fen(f).unwrap();
        let mut tt = tt();
        let r = search::best_move(&p, &[p.hash], &mut tt, &clock, Limits { depth: 9, ..Limits::default() });
        println!("{:<6} {:>+6} {:>9} nodi  {f}", r.best.uci().as_str(), r.score, r.nodes);
        nodes += r.nodes;
    }
    let ms = clock.now_ms().max(1);
    println!("totale {nodes} nodi in {ms} ms ({} knps)", nodes / ms);
}

fn cmd_selfplay(l1: u8, l2: u8, n: u32) {
    let clock = HostClock(Instant::now());
    let mut tt = tt();
    let mut score = [0.0f64; 2];
    for i in 0..n {
        let mut g = Game::new();
        // Partite alternate: il livello l1 ha il bianco nelle partite pari.
        let levels = if i % 2 == 0 { [l1, l2] } else { [l2, l1] };
        let seed = 0x9E37_79B9 ^ i as u64;
        while g.outcome().is_none() {
            let lv = levels[g.pos.side as usize];
            let r = search::best_move(&g.pos, g.history(), &mut tt, &clock, search::level_limits(lv, seed));
            assert!(g.play(r.best), "mossa illegale dal motore: {}", r.best.uci());
        }
        let o = g.outcome().unwrap();
        let (w, b) = match o.winner {
            Some(WHITE) => (1.0, 0.0),
            Some(_) => (0.0, 1.0),
            None => (0.5, 0.5),
        };
        let (a, bb) = if i % 2 == 0 { (w, b) } else { (b, w) };
        score[0] += a;
        score[1] += bb;
        let mut s = String::new();
        let white = format!("Livello {}", levels[0]);
        let black = format!("Livello {}", levels[1]);
        pgn::write_pgn(&g, &Tags { white: &white, black: &black, round: &format!("{}", i + 1), ..Tags::default() }, &mut s).unwrap();
        println!("{s}\n{{{:?}}}\n", o.reason);
    }
    println!("livello {l1}: {}  livello {l2}: {}", score[0], score[1]);
}

/// Partita da terminale: il giocatore ha il bianco, il motore risponde al livello 5.
fn play_terminal() {
    let clock = HostClock(Instant::now());
    let mut tt = tt();
    let mut g = Game::new();
    println!("Scacchi HaikuOS. Mosse in SAN (Nf3) o UCI (g1f3); 'annulla', 'pgn', 'fen', 'salva FILE', 'carica FILE', 'esci'.");
    print_board(&g.pos);
    let stdin = io::stdin();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let l = line.trim();
        match l {
            "esci" | "quit" => break,
            "annulla" | "undo" => {
                g.undo();
                g.undo();
                print_board(&g.pos);
                continue;
            }
            "fen" => {
                println!("{}", g.pos.fen());
                continue;
            }
            _ if l.starts_with("salva ") => {
                let mut s = String::new();
                pgn::write_pgn(&g, &Tags::default(), &mut s).unwrap();
                match std::fs::write(&l[6..], s) {
                    Ok(()) => println!("salvato in {}", &l[6..]),
                    Err(e) => println!("errore: {e}"),
                }
                continue;
            }
            _ if l.starts_with("carica ") => {
                match std::fs::read_to_string(&l[7..]) {
                    Ok(t) => match pgn::parse_pgn(&t).map(|(g, _)| g).ok().or_else(|| Game::from_fen(t.trim()).ok()) {
                        Some(ng) => {
                            g = ng;
                            print_board(&g.pos);
                        }
                        None => println!("né PGN né FEN valido"),
                    },
                    Err(e) => println!("errore: {e}"),
                }
                continue;
            }
            "pgn" => {
                let mut s = String::new();
                pgn::write_pgn(&g, &Tags::default(), &mut s).unwrap();
                println!("{s}");
                continue;
            }
            _ => {}
        }
        let m: Option<Move> = chess::san::parse_san(&g.pos, l).or_else(|| g.pos.parse_uci(l));
        if !m.is_some_and(|m| g.play(m)) {
            println!("mossa non valida");
            continue;
        }
        if g.outcome().is_none() {
            let r = search::best_move(&g.pos, g.history(), &mut tt, &clock, search::level_limits(5, 1));
            g.play(r.best);
            println!("motore: {}", g.san(g.ply() - 1));
        }
        print_board(&g.pos);
        if let Some(o) = g.outcome() {
            println!("fine: {} ({:?})", o.pgn(), o.reason);
            break;
        }
        let _ = io::stdout().flush();
    }
}

fn print_board(p: &Position) {
    for r in (0..8).rev() {
        let row: String = (0..8)
            .map(|f| {
                let pc = p.board[r * 8 + f];
                if pc == chess::NONE { ". ".to_string() } else { format!("{} ", chess::piece_char(pc) as char) }
            })
            .collect();
        println!("{} {row}", r + 1);
    }
    println!("  a b c d e f g h");
}
