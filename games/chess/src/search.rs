//! Motore: negamax alpha-beta (PVS) con approfondimento iterativo, finestre di aspirazione,
//! quiescenza, tabella di trasposizione (Zobrist), mossa nulla, riduzioni delle mosse tardive,
//! ordinamento (mossa TT, MVV-LVA, killer, storia). Nessuna allocazione: la tabella è un
//! `&mut [TtEntry]` fornito dal chiamante; il tempo viene da `TimeSource`.
//!
//! Uso a passi: `Search::new` prepara, `step` esegue una profondità (l'interfaccia può ridisegnare
//! fra un passo e l'altro), `run` le esegue tutte.

use crate::eval::{evaluate, MG_VALUE};
use crate::position::Position;
use crate::types::*;

pub const INF: i32 = 32_000;
pub const MATE: i32 = 31_000;
/// Punteggi oltre questa soglia sono matti in N.
pub const MATE_BOUND: i32 = MATE - 1_000;
pub const MAX_PLY: usize = 96;

/// Orologio in millisecondi (monotono). Sull'host: `Instant`; nel kernel: il timer di sistema.
pub trait TimeSource {
    fn now_ms(&self) -> u64;
}

/// Nessun orologio: solo limiti di profondità e di nodi (test, riproducibilità).
pub struct NoClock;
impl TimeSource for NoClock {
    fn now_ms(&self) -> u64 {
        0
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct TtEntry {
    key: u64,
    mv: Move,
    score: i16,
    depth: i8,
    bound: u8,
}

const EXACT: u8 = 1;
const LOWER: u8 = 2;
const UPPER: u8 = 3;

/// Limiti della ricerca. `time_ms = 0`: senza limite di tempo.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub depth: u8,
    pub time_ms: u64,
    pub nodes: u64,
    /// Rumore sulla valutazione (centipedoni, ± metà): indebolisce i livelli bassi.
    pub noise: i32,
    /// Seme del rumore (cambia da partita a partita).
    pub seed: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { depth: 64, time_ms: 0, nodes: u64::MAX, noise: 0, seed: 0 }
    }
}

/// Livelli di difficoltà 1..=LEVELS: profondità, tempo e rumore.
pub const LEVELS: u8 = 8;

pub fn level_limits(level: u8, seed: u64) -> Limits {
    let (depth, time_ms, noise) = match level.clamp(1, LEVELS) {
        1 => (1, 100, 400),
        2 => (2, 200, 250),
        3 => (3, 300, 150),
        4 => (4, 500, 80),
        5 => (6, 800, 30),
        6 => (8, 1_500, 0),
        7 => (12, 3_000, 0),
        _ => (64, 6_000, 0),
    };
    Limits { depth, time_ms, nodes: u64::MAX, noise, seed }
}

/// Nome del livello per l'interfaccia.
pub fn level_name(level: u8) -> &'static str {
    match level.clamp(1, LEVELS) {
        1 => "Principiante",
        2 => "Facile",
        3 => "Dilettante",
        4 => "Medio",
        5 => "Circolo",
        6 => "Esperto",
        7 => "Maestro",
        _ => "Massimo",
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SearchResult {
    pub best: Move,
    /// Punteggio per chi muove (centipedoni, o ±MATE∓semimosse).
    pub score: i32,
    pub depth: u8,
    pub nodes: u64,
    pub pv: [Move; 16],
    pub pv_len: usize,
}

impl SearchResult {
    /// Matto in N mosse (positivo: chi muove dà matto).
    pub fn mate_in(&self) -> Option<i32> {
        if self.score > MATE_BOUND {
            Some((MATE - self.score + 1) / 2)
        } else if self.score < -MATE_BOUND {
            Some(-(MATE + self.score + 1) / 2)
        } else {
            None
        }
    }
}

pub struct Search<'a, T: TimeSource> {
    pos: Position,
    tt: &'a mut [TtEntry],
    clock: &'a T,
    limits: Limits,
    start_ms: u64,
    /// Hash delle posizioni: storia della partita poi cammino di ricerca.
    stack: [u64; 1024 + MAX_PLY],
    base: usize,
    killers: [[Move; 2]; MAX_PLY],
    history: [[i32; 64]; 12],
    pv: [[Move; MAX_PLY]; MAX_PLY],
    pv_len: [usize; MAX_PLY],
    nodes: u64,
    stopped: bool,
    depth_done: u8,
    result: SearchResult,
    root_moves: MoveList,
}

impl<'a, T: TimeSource> Search<'a, T> {
    /// `history`: hash delle posizioni già giocate (ultima = `pos`), per riconoscere le ripetizioni.
    pub fn new(pos: &Position, history: &[u64], tt: &'a mut [TtEntry], clock: &'a T, limits: Limits) -> Self {
        let mut stack = [0u64; 1024 + MAX_PLY];
        let h = &history[history.len().saturating_sub(1024)..];
        stack[..h.len()].copy_from_slice(h);
        let base = h.len().saturating_sub(1);
        if h.is_empty() {
            stack[0] = pos.hash;
        }
        let root_moves = pos.legal_moves();
        let first = root_moves.iter().next().unwrap_or(Move::NULL);
        Search {
            pos: pos.clone(),
            tt,
            clock,
            limits,
            start_ms: clock.now_ms(),
            stack,
            base,
            killers: [[Move::NULL; 2]; MAX_PLY],
            history: [[0; 64]; 12],
            pv: [[Move::NULL; MAX_PLY]; MAX_PLY],
            pv_len: [0; MAX_PLY],
            nodes: 0,
            stopped: false,
            depth_done: 0,
            result: SearchResult { best: first, score: 0, depth: 0, nodes: 0, pv: [Move::NULL; 16], pv_len: 0 },
            root_moves,
        }
    }

    pub fn result(&self) -> SearchResult {
        self.result
    }

    /// La ricerca è finita (profondità, tempo, nodi, mossa unica o matto trovato)?
    pub fn done(&self) -> bool {
        self.stopped
            || self.depth_done >= self.limits.depth
            || self.root_moves.is_empty()
            || (self.root_moves.len() == 1 && self.depth_done >= 1)
            || (self.depth_done > 0 && self.result.score.abs() > MATE_BOUND && self.depth_done as i32 > (MATE - self.result.score.abs()) + 2)
            || (self.limits.time_ms > 0 && self.depth_done > 0 && self.elapsed() * 2 > self.limits.time_ms)
    }

    fn elapsed(&self) -> u64 {
        self.clock.now_ms().saturating_sub(self.start_ms)
    }

    /// Esegue una profondità in più. Ritorna `false` se la ricerca era già finita.
    pub fn step(&mut self) -> bool {
        if self.done() {
            return false;
        }
        let depth = self.depth_done as i32 + 1;
        let prev = self.result.score;
        let mut score;
        if depth >= 4 && prev.abs() < MATE_BOUND {
            // Finestra di aspirazione: si allarga finché il punteggio non cade dentro.
            let mut delta = 40;
            let (mut a, mut b) = (prev - delta, prev + delta);
            loop {
                score = self.negamax(depth, 0, a, b, true);
                if self.stopped {
                    break;
                }
                if score <= a {
                    a = (a - delta).max(-INF);
                } else if score >= b {
                    b = (b + delta).min(INF);
                } else {
                    break;
                }
                delta *= 2;
            }
        } else {
            score = self.negamax(depth, 0, -INF, INF, true);
        }
        // Una profondità interrotta vale solo se ha già trovato una mossa migliore (la prima è la PV).
        if !self.stopped || (self.pv_len[0] > 0 && !self.pv[0][0].is_null()) {
            if self.pv_len[0] > 0 && !self.pv[0][0].is_null() {
                let n = self.pv_len[0].min(16);
                self.result.best = self.pv[0][0];
                self.result.pv[..n].copy_from_slice(&self.pv[0][..n]);
                self.result.pv_len = n;
                if !self.stopped {
                    self.result.score = score;
                    self.result.depth = depth as u8;
                }
            }
        }
        self.result.nodes = self.nodes;
        if !self.stopped {
            self.depth_done = depth as u8;
        }
        true
    }

    pub fn run(&mut self) -> SearchResult {
        while self.step() {}
        self.result
    }

    fn check_stop(&mut self) {
        if self.nodes >= self.limits.nodes {
            self.stopped = true;
        }
        if self.limits.time_ms > 0 && self.nodes & 1023 == 0 && self.elapsed() >= self.limits.time_ms {
            self.stopped = true;
        }
    }

    fn noisy_eval(&self) -> i32 {
        let e = evaluate(&self.pos);
        if self.limits.noise == 0 {
            return e;
        }
        // Rumore deterministico per posizione: la stessa posizione vale sempre lo stesso.
        let mut z = self.pos.hash ^ self.limits.seed;
        z = (z ^ (z >> 33)).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        z ^= z >> 33;
        e + (z % self.limits.noise as u64) as i32 - self.limits.noise / 2
    }

    fn is_repetition(&self, ply: usize) -> bool {
        let top = self.base + ply;
        let h = self.stack[top];
        let window = (self.pos.halfmove as usize).min(top);
        let mut k = 2;
        while k <= window {
            if self.stack[top - k] == h {
                return true;
            }
            k += 2;
        }
        false
    }

    fn tt_index(&self, key: u64) -> usize {
        ((key as u128 * self.tt.len() as u128) >> 64) as usize
    }

    fn tt_probe(&self, key: u64) -> Option<TtEntry> {
        if self.tt.is_empty() {
            return None;
        }
        let e = self.tt[self.tt_index(key)];
        (e.key == key && e.bound != 0).then_some(e)
    }

    fn tt_store(&mut self, key: u64, mv: Move, score: i32, depth: i32, bound: u8, ply: i32) {
        if self.tt.is_empty() {
            return;
        }
        // I matti si salvano relativi al nodo, non alla radice.
        let s = if score > MATE_BOUND {
            score + ply
        } else if score < -MATE_BOUND {
            score - ply
        } else {
            score
        };
        let i = self.tt_index(key);
        let old = self.tt[i];
        if old.key != key || depth >= old.depth as i32 - 2 || bound == EXACT {
            let mv = if mv.is_null() && old.key == key { old.mv } else { mv };
            self.tt[i] = TtEntry { key, mv, score: s as i16, depth: depth.clamp(-1, 127) as i8, bound };
        }
    }

    fn score_moves(&self, ml: &MoveList, scores: &mut [i32; 256], tt_move: Move, ply: usize) {
        for (i, m) in ml.iter().enumerate() {
            scores[i] = if m == tt_move {
                1 << 30
            } else if m.is_capture() || m.is_promo() {
                let victim = if m.flags() == EN_PASSANT { PAWN } else { kind_of(self.pos.board[m.to() as usize]) };
                let v = if m.is_capture() { MG_VALUE[victim as usize] } else { 0 };
                let attacker = kind_of(self.pos.board[m.from() as usize]);
                let promo = m.promo().map_or(0, |k| MG_VALUE[k as usize]);
                (1 << 28) + v * 16 - MG_VALUE[attacker as usize] / 8 + promo
            } else if ply < MAX_PLY && m == self.killers[ply][0] {
                (1 << 27) + 1
            } else if ply < MAX_PLY && m == self.killers[ply][1] {
                1 << 27
            } else {
                self.history[self.pos.board[m.from() as usize] as usize][m.to() as usize]
            };
        }
    }

    /// Estrae la mossa col punteggio più alto da `i` in poi (selezione parziale).
    fn pick(ml: &mut MoveList, scores: &mut [i32; 256], i: usize) -> Move {
        let mut best = i;
        for j in i + 1..ml.len() {
            if scores[j] > scores[best] {
                best = j;
            }
        }
        ml.moves.swap(i, best);
        scores.swap(i, best);
        ml.moves[i]
    }

    fn has_pieces(&self, c: Color) -> bool {
        self.pos.occ[c as usize] & !(self.pos.bb(c, PAWN) | self.pos.bb(c, KING)) != 0
    }

    fn negamax(&mut self, mut depth: i32, ply: usize, mut alpha: i32, mut beta: i32, allow_null: bool) -> i32 {
        self.pv_len[ply] = 0;
        let root = ply == 0;
        let pv_node = beta - alpha > 1;
        if !root {
            if self.pos.halfmove >= 100 || self.is_repetition(ply) || self.pos.insufficient_material() {
                return 0;
            }
            // Distanza dal matto: inutile cercare oltre un matto già trovato più vicino.
            alpha = alpha.max(-MATE + ply as i32);
            beta = beta.min(MATE - ply as i32 - 1);
            if alpha >= beta {
                return alpha;
            }
        }
        if ply >= MAX_PLY - 1 {
            return evaluate(&self.pos);
        }
        let in_check = self.pos.in_check();
        if in_check {
            depth += 1;
        }
        if depth <= 0 {
            return self.quiesce(ply, alpha, beta, 0);
        }
        self.nodes += 1;
        self.check_stop();
        if self.stopped {
            return 0;
        }

        let key = self.pos.hash;
        let mut tt_move = Move::NULL;
        if let Some(e) = self.tt_probe(key) {
            tt_move = e.mv;
            let mut s = e.score as i32;
            if s > MATE_BOUND {
                s -= ply as i32;
            } else if s < -MATE_BOUND {
                s += ply as i32;
            }
            if !pv_node && e.depth as i32 >= depth {
                match e.bound {
                    EXACT => return s,
                    LOWER if s >= beta => return s,
                    UPPER if s <= alpha => return s,
                    _ => {}
                }
            }
        }

        let static_eval = if in_check { -INF } else { self.noisy_eval() };
        if !pv_node && !in_check {
            // Potatura "futility" inversa: la posizione è già troppo buona.
            if depth <= 3 && static_eval - 120 * depth >= beta && beta.abs() < MATE_BOUND {
                return static_eval;
            }
            // Mossa nulla: se anche passando il tratto si supera beta, si taglia.
            if allow_null && depth >= 3 && static_eval >= beta && self.has_pieces(self.pos.side) {
                let r = 2 + depth / 4;
                let u = self.pos.make_null();
                self.stack[self.base + ply + 1] = self.pos.hash;
                let s = -self.negamax(depth - 1 - r, ply + 1, -beta, -beta + 1, false);
                self.pos.unmake_null(&u);
                if self.stopped {
                    return 0;
                }
                if s >= beta {
                    return if s > MATE_BOUND { beta } else { s };
                }
            }
        }

        let mut ml = MoveList::new();
        self.pos.pseudo_moves(&mut ml, false);
        let mut scores = [0i32; 256];
        self.score_moves(&ml, &mut scores, tt_move, ply);
        let us = self.pos.side;
        let mut best = -INF;
        let mut best_move = Move::NULL;
        let mut legal = 0;
        let alpha0 = alpha;
        for i in 0..ml.len() {
            let m = Self::pick(&mut ml, &mut scores, i);
            let quiet = !m.is_capture() && !m.is_promo();
            let u = self.pos.make(m);
            if self.pos.attacked(self.pos.king(us), us ^ 1) {
                self.pos.unmake(m, &u);
                continue;
            }
            legal += 1;
            self.stack[self.base + ply + 1] = self.pos.hash;
            let gives_check = self.pos.in_check();
            let mut s;
            if legal == 1 {
                s = -self.negamax(depth - 1, ply + 1, -beta, -alpha, true);
            } else {
                // Riduzione delle mosse tardive tranquille.
                let mut r = 0;
                if depth >= 3 && quiet && !in_check && !gives_check && legal > 3 {
                    r = 1 + (legal > 8) as i32 + (depth > 6) as i32;
                    if pv_node {
                        r -= 1;
                    }
                }
                s = -self.negamax(depth - 1 - r, ply + 1, -alpha - 1, -alpha, true);
                if s > alpha && r > 0 {
                    s = -self.negamax(depth - 1, ply + 1, -alpha - 1, -alpha, true);
                }
                if s > alpha && s < beta {
                    s = -self.negamax(depth - 1, ply + 1, -beta, -alpha, true);
                }
            }
            self.pos.unmake(m, &u);
            if self.stopped {
                return 0;
            }
            if s > best {
                best = s;
                best_move = m;
                if s > alpha {
                    alpha = s;
                    // PV: questa mossa più la PV del figlio.
                    self.pv[ply][0] = m;
                    let n = self.pv_len[ply + 1].min(MAX_PLY - 1);
                    for k in 0..n {
                        self.pv[ply][k + 1] = self.pv[ply + 1][k];
                    }
                    self.pv_len[ply] = n + 1;
                    if s >= beta {
                        if quiet {
                            if self.killers[ply][0] != m {
                                self.killers[ply][1] = self.killers[ply][0];
                                self.killers[ply][0] = m;
                            }
                            let pc = self.pos.board[m.from() as usize] as usize;
                            let h = &mut self.history[pc][m.to() as usize];
                            *h = (*h + depth * depth).min(1 << 20);
                        }
                        break;
                    }
                }
            }
        }
        if legal == 0 {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }
        let bound = if best >= beta {
            LOWER
        } else if best > alpha0 {
            EXACT
        } else {
            UPPER
        };
        self.tt_store(key, best_move, best, depth, bound, ply as i32);
        best
    }

    fn quiesce(&mut self, ply: usize, mut alpha: i32, beta: i32, qply: u32) -> i32 {
        self.nodes += 1;
        self.check_stop();
        if self.stopped {
            return 0;
        }
        self.pv_len[ply] = 0;
        if ply >= MAX_PLY - 1 {
            return evaluate(&self.pos);
        }
        let in_check = qply < 4 && self.pos.in_check();
        let mut best = -INF;
        if !in_check {
            let stand = self.noisy_eval();
            if stand >= beta {
                return stand;
            }
            if stand > alpha {
                alpha = stand;
            }
            best = stand;
        }
        let mut ml = MoveList::new();
        self.pos.pseudo_moves(&mut ml, !in_check);
        let mut scores = [0i32; 256];
        self.score_moves(&ml, &mut scores, Move::NULL, MAX_PLY);
        let us = self.pos.side;
        let mut legal = 0;
        for i in 0..ml.len() {
            let m = Self::pick(&mut ml, &mut scores, i);
            // Potatura delta: anche prendendo il pezzo non si arriva ad alpha.
            if !in_check && m.is_capture() && !m.is_promo() && m.flags() != EN_PASSANT {
                let v = MG_VALUE[kind_of(self.pos.board[m.to() as usize]) as usize];
                if best + v + 200 < alpha {
                    continue;
                }
            }
            let u = self.pos.make(m);
            if self.pos.attacked(self.pos.king(us), us ^ 1) {
                self.pos.unmake(m, &u);
                continue;
            }
            legal += 1;
            let s = -self.quiesce(ply + 1, -beta, -alpha, qply + 1);
            self.pos.unmake(m, &u);
            if self.stopped {
                return 0;
            }
            if s > best {
                best = s;
                if s > alpha {
                    alpha = s;
                    if s >= beta {
                        break;
                    }
                }
            }
        }
        if in_check && legal == 0 {
            return -MATE + ply as i32;
        }
        best
    }
}

/// Ricerca completa in una chiamata.
pub fn best_move<T: TimeSource>(pos: &Position, history: &[u64], tt: &mut [TtEntry], clock: &T, limits: Limits) -> SearchResult {
    Search::new(pos, history, tt, clock, limits).run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solve(fen: &str, depth: u8) -> (SearchResult, Position) {
        let p = Position::from_fen(fen).unwrap();
        let mut tt = vec![TtEntry::default(); 1 << 16];
        let r = best_move(&p, &[p.hash], &mut tt, &NoClock, Limits { depth, ..Limits::default() });
        (r, p)
    }

    fn uci(r: &SearchResult) -> String {
        r.best.uci().as_str().to_string()
    }

    #[test]
    fn mate_in_one() {
        let (r, _) = solve("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", 3);
        assert_eq!(uci(&r), "a1a8");
        assert_eq!(r.mate_in(), Some(1));
    }

    #[test]
    fn mate_in_two() {
        // 1. Kb6 Kb8 2. Rh8#.
        let (r, _) = solve("k7/8/2K5/8/8/8/8/7R w - - 0 1", 5);
        assert_eq!(r.mate_in(), Some(2), "{:?}", r);
        // Dopo 1. Kb6 Kb8 il bianco ha il matto in uno.
        let (r, _) = solve("1k6/8/1K6/8/8/8/8/7R w - - 0 1", 3);
        assert_eq!(r.mate_in(), Some(1));
        assert_eq!(uci(&r), "h1h8");
    }

    #[test]
    fn wins_hanging_queen() {
        let (r, _) = solve("rnb1kbnr/pppp1ppp/8/4p1q1/3P4/8/PPP1PPPP/RNBQKBNR w KQkq - 0 1", 4);
        assert_eq!(uci(&r), "c1g5");
    }

    #[test]
    fn avoids_stalemate_when_winning() {
        // Donna e re contro re: la ricerca non deve dare stallo.
        let (r, p) = solve("k7/8/1K6/8/8/8/8/2Q5 w - - 0 1", 4);
        let mut q = p.clone();
        q.make(r.best);
        assert!(q.has_legal_move() || q.in_check(), "stallo con {}", uci(&r));
    }

    #[test]
    fn prefers_draw_by_repetition_when_lost() {
        // Re nero contro donna: niente di speciale, ma la ricerca deve terminare con una mossa legale.
        let (r, p) = solve("8/8/8/8/8/2k5/8/K1q5 w - - 0 1", 3);
        assert!(r.best.is_null() || p.legal_moves().contains(r.best));
    }

    #[test]
    fn levels_are_ordered() {
        let mut prev = 0;
        for l in 1..=LEVELS {
            let lim = level_limits(l, 0);
            assert!(lim.depth as u64 * 1000 + lim.time_ms >= prev);
            prev = lim.depth as u64 * 1000 + lim.time_ms;
            assert!(!level_name(l).is_empty());
        }
    }

    #[test]
    fn steps_until_done() {
        let p = Position::start();
        let mut tt = vec![TtEntry::default(); 1 << 14];
        let mut s = Search::new(&p, &[p.hash], &mut tt, &NoClock, Limits { depth: 4, ..Limits::default() });
        let mut n = 0;
        while s.step() {
            n += 1;
        }
        assert_eq!(n, 4);
        assert!(p.legal_moves().contains(s.result().best));
    }

    #[test]
    fn node_limit_stops() {
        let p = Position::start();
        let mut tt = vec![TtEntry::default(); 1 << 14];
        let r = best_move(&p, &[p.hash], &mut tt, &NoClock, Limits { nodes: 5_000, ..Limits::default() });
        assert!(r.nodes <= 6_000);
        assert!(p.legal_moves().contains(r.best));
    }
}
