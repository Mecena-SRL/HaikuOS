//! Applicazione: stato dell'interfaccia sopra `Game` (selezione, promozione, animazioni, orologio,
//! giocatori umani o motore, suggerimento) e layout condiviso fra disegno e input.
//! Nessun I/O: salvataggio e caricamento tornano al chiamante come `Action`.

use crate::clock::{Clock, TIME_CONTROLS};
use crate::game::{Game, Outcome, Reason};
use crate::pgn::{self, Tags};
use crate::position::Position;
use crate::search::{self, Limits, SearchResult, TimeSource, TtEntry};
use crate::text::Text;
use crate::theme::Tinte;
use crate::types::*;
use core::fmt::Write;

/// Durata dell'animazione di una mossa.
pub const ANIM_MS: u64 = 260;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Player {
    Human,
    Engine,
}

/// Modalità: chi gioca col bianco e chi col nero.
pub const MODES: [([Player; 2], &str); 4] = [
    ([Player::Human, Player::Engine], "Tu col bianco contro HaikuOS"),
    ([Player::Engine, Player::Human], "Tu col nero contro HaikuOS"),
    ([Player::Human, Player::Human], "Due giocatori"),
    ([Player::Engine, Player::Engine], "HaikuOS contro HaikuOS"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    New,
    Undo,
    Redo,
    Flip,
    Hint,
    Resign,
    Mode,
    LevelDown,
    LevelUp,
    Clock,
    Save,
    Load,
}

pub const BUTTONS: [(Button, &str); 12] = [
    (Button::New, "Nuova"),
    (Button::Undo, "Annulla"),
    (Button::Redo, "Ripeti"),
    (Button::Flip, "Gira"),
    (Button::Hint, "Consiglio"),
    (Button::Resign, "Abbandona"),
    (Button::Mode, "Modo"),
    (Button::LevelDown, "Livello −"),
    (Button::LevelUp, "Livello +"),
    (Button::Clock, "Orologio"),
    (Button::Save, "Salva"),
    (Button::Load, "Carica"),
];

/// Tasti che l'applicazione capisce (la piattaforma traduce i propri codici).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Char(u8),
}

/// Richieste per la piattaforma: il gioco non fa I/O.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    None,
    /// Salvare: chiamare `write_pgn` (e/o `fen`) e scrivere su file.
    Save,
    /// Caricare: leggere un file e chiamare `load` col testo (PGN o FEN).
    Load,
    /// Serve il motore per un suggerimento: chiamare `hint`.
    Hint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anim {
    pub mv: Move,
    pub piece: Piece,
    pub captured: Piece,
    pub start: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

/// Geometria dello schermo: tutto in pixel, ricalcolata da larghezza e altezza.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub board: Rect,
    pub sq: i32,
    /// Cornice attorno alla scacchiera.
    pub frame: Rect,
    pub panel: Rect,
    /// Dimensione del testo di base (px per em).
    pub font: i32,
    pub title: Rect,
    /// Schede giocatore: in alto (avversario visivo) e in basso.
    pub card_top: Rect,
    pub card_bottom: Rect,
    pub moves: Rect,
    pub status: Rect,
    pub buttons: [Rect; 12],
}

impl Layout {
    pub fn new(w: i32, h: i32) -> Layout {
        Layout::con(w, h, true)
    }

    /// `pulsanti` falso: in finestra li tiene il sistema (titolo e menu).
    pub fn con(w: i32, h: i32, pulsanti: bool) -> Layout {
        let landscape = w * 10 >= h * 13;
        let m = (w.min(h) / 32).max(4);
        let (board_px, bx, by, panel);
        if landscape {
            let avail = (h - 2 * m).min(w * 62 / 100);
            board_px = avail / 8 * 8;
            bx = m * 3 / 2;
            by = (h - board_px) / 2;
            let px = bx + board_px + m * 2;
            panel = Rect::new(px, m, w - px - m, h - 2 * m);
        } else {
            let avail = (w - 2 * m).min(h * 58 / 100);
            board_px = avail / 8 * 8;
            bx = (w - board_px) / 2;
            by = m * 3 / 2;
            let py = by + board_px + m * 2;
            panel = Rect::new(m, py, w - 2 * m, h - py - m);
        }
        let sq = board_px / 8;
        let board = Rect::new(bx, by, sq * 8, sq * 8);
        let fw = (sq / 9).max(2);
        let frame = Rect::new(bx - fw, by - fw, sq * 8 + 2 * fw, sq * 8 + 2 * fw);
        let font = (panel.h / if landscape { 34 } else { 24 }).clamp(10, 40).min((panel.w / 18).max(10));
        let pad = font * 3 / 4;
        let inner = Rect::new(panel.x + pad, panel.y + pad, panel.w - 2 * pad, panel.h - 2 * pad);
        // Compatto (schermi piccoli, minimo 480×272): titolo su una riga, schede e pulsanti più bassi.
        let compact = inner.h < font * 30;
        let title = Rect::new(inner.x, inner.y, inner.w, if compact { font * 8 / 5 } else { font * 3 });
        let card_h = if compact { font * 5 / 2 } else { font * 3 };
        let btn_h = if compact { font * 8 / 5 } else { font * 2 };
        let gap = font / 2;
        let cols = if inner.w >= font * 30 { 6 } else if inner.w >= font * 18 { 4 } else { 3 };
        let rows = if pulsanti { 12 / cols } else { 0 };
        let buttons_top = inner.y + inner.h - rows * btn_h - (rows - 1) * gap;
        let status_h = if compact { font * 8 / 5 } else { font * 2 };
        let status = Rect::new(inner.x, buttons_top - gap - status_h, inner.w, status_h);
        let card_bottom = Rect::new(inner.x, status.y - gap - card_h, inner.w, card_h);
        let card_top = Rect::new(inner.x, title.y + title.h + gap, inner.w, card_h);
        let moves = Rect::new(inner.x, card_top.y + card_h + gap, inner.w, card_bottom.y - gap - (card_top.y + card_h + gap));
        let mut buttons = [Rect::new(0, 0, 0, 0); 12];
        let bw = (inner.w - (cols - 1) * gap) / cols;
        for (i, b) in buttons.iter_mut().enumerate().filter(|_| pulsanti) {
            let (c, r) = (i as i32 % cols, i as i32 / cols);
            *b = Rect::new(inner.x + c * (bw + gap), buttons_top + r * (btn_h + gap), bw, btn_h);
        }
        Layout { board, sq, frame, panel, font, title, card_top, card_bottom, moves, status, buttons }
    }
}

pub struct App {
    pub game: Game,
    pub players: [Player; 2],
    pub mode: usize,
    pub level: u8,
    pub flipped: bool,
    pub tc: usize,
    pub clock: Clock,
    pub sel: Option<Square>,
    /// Promozione in attesa di scelta: (da, a).
    pub promo: Option<(Square, Square)>,
    pub anim: Option<Anim>,
    /// Animazione della torre durante l'arrocco.
    pub anim_rook: Option<(Square, Square)>,
    pub hint: Option<SearchResult>,
    pub cursor: Square,
    /// L'ultimo input è stato da tastiera: mostra il cursore.
    pub keyboard: bool,
    pub now: u64,
    pub message: Text<96>,
    pub seed: u64,
    pub w: i32,
    pub h: i32,
    pub layout: Layout,
    pub tinte: Tinte,
    /// In finestra di sistema: niente titolo né pulsanti dentro.
    pub ospite: bool,
}

impl App {
    pub fn new(w: i32, h: i32) -> App {
        let mut a = App {
            game: Game::new(),
            players: MODES[0].0,
            mode: 0,
            level: 4,
            flipped: false,
            tc: 0,
            clock: Clock::new(0),
            sel: None,
            promo: None,
            anim: None,
            anim_rook: None,
            hint: None,
            cursor: sq(4, 1),
            keyboard: false,
            now: 0,
            message: Text::new(),
            seed: 0x5EED,
            w,
            h,
            layout: Layout::new(w, h),
            tinte: Tinte::default(),
            ospite: false,
        };
        a.set_message("Nuova partita. Muove il bianco.");
        a
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        self.w = w;
        self.h = h;
        self.layout = Layout::con(w, h, !self.ospite);
    }

    pub fn set_message(&mut self, s: &str) {
        self.message.clear();
        self.message.push_str(s);
    }

    // ---------- geometria della scacchiera ----------

    /// Angolo in alto a sinistra della casa `s` sullo schermo.
    pub fn square_xy(&self, s: Square) -> (i32, i32) {
        let l = &self.layout;
        let (f, r) = (file_of(s) as i32, rank_of(s) as i32);
        let (col, row) = if self.flipped { (7 - f, r) } else { (f, 7 - r) };
        (l.board.x + col * l.sq, l.board.y + row * l.sq)
    }

    pub fn square_at(&self, x: i32, y: i32) -> Option<Square> {
        let l = &self.layout;
        if !l.board.contains(x, y) {
            return None;
        }
        let (col, row) = ((x - l.board.x) / l.sq, (y - l.board.y) / l.sq);
        let (f, r) = if self.flipped { (7 - col, row) } else { (col, 7 - row) };
        Some(sq(f as u8, r as u8))
    }

    /// Case della scelta di promozione (donna, torre, alfiere, cavallo) verso il centro.
    pub fn promo_squares(&self) -> Option<[(Square, Kind); 4]> {
        let (_, to) = self.promo?;
        let down: i8 = if rank_of(to) == 7 { -8 } else { 8 };
        let mut out = [(0, QUEEN); 4];
        for (i, k) in [QUEEN, ROOK, BISHOP, KNIGHT].into_iter().enumerate() {
            out[i] = ((to as i8 + down * i as i8) as u8, k);
        }
        Some(out)
    }

    // ---------- stato ----------

    pub fn side(&self) -> Color {
        self.game.pos.side
    }

    pub fn busy(&self) -> bool {
        self.anim.is_some() || self.promo.is_some()
    }

    /// Tocca al motore muovere (e l'interfaccia è libera)?
    pub fn engine_to_move(&self) -> bool {
        self.game.outcome().is_none() && self.players[self.side() as usize] == Player::Engine && !self.busy()
    }

    pub fn engine_limits(&self) -> Limits {
        let mut l = search::level_limits(self.level, self.seed ^ self.game.ply() as u64);
        if self.clock.enabled() {
            // Con l'orologio: al più 1/30 del tempo rimasto più l'incremento.
            let left = self.clock.left[self.side() as usize].max(0) as u64;
            l.time_ms = l.time_ms.min(left / 30 + self.clock.inc / 2).max(50);
        }
        l
    }

    /// Esegue la ricerca del motore e gioca la mossa (chiamata sincrona, entro il limite di tempo).
    pub fn think<T: TimeSource>(&mut self, tt: &mut [TtEntry], clock: &T) -> Option<SearchResult> {
        if !self.engine_to_move() {
            return None;
        }
        let r = search::best_move(&self.game.pos, self.game.history(), tt, clock, self.engine_limits());
        if r.best.is_null() {
            return None;
        }
        self.play(r.best);
        Some(r)
    }

    /// Suggerimento per chi deve muovere: motore forte, un secondo al massimo.
    pub fn hint<T: TimeSource>(&mut self, tt: &mut [TtEntry], clock: &T) {
        if self.game.outcome().is_some() {
            return;
        }
        let lim = Limits { depth: 64, time_ms: 1_000, nodes: 2_000_000, ..Limits::default() };
        let r = search::best_move(&self.game.pos, self.game.history(), tt, clock, lim);
        if r.best.is_null() {
            return;
        }
        let san = crate::san::to_san(&self.game.pos, r.best);
        let mut t: Text<96> = Text::new();
        let _ = write!(t, "Consiglio: {san}");
        match r.mate_in() {
            Some(m) if m > 0 => {
                let _ = write!(t, " (matto in {m})");
            }
            Some(_) => {}
            None => {
                let sc = r.score;
                let _ = write!(t, " ({}{}.{:02})", if sc < 0 { "−" } else { "+" }, sc.abs() / 100, sc.abs() % 100);
            }
        }
        self.message = t;
        self.hint = Some(r);
    }

    /// Gioca una mossa legale e avvia animazione e orologio.
    pub fn play(&mut self, m: Move) -> bool {
        let pos = &self.game.pos;
        let piece = pos.board[m.from() as usize];
        let captured = if m.flags() == EN_PASSANT {
            piece_of(pos.side ^ 1, PAWN)
        } else {
            pos.board[m.to() as usize]
        };
        let mover = pos.side;
        if !self.game.play(m) {
            return false;
        }
        self.anim = Some(Anim { mv: m, piece, captured, start: self.now });
        self.anim_rook = if m.is_castle() {
            let base = if mover == WHITE { 0 } else { 56 };
            Some(if m.flags() == CASTLE_K { (base + 7, base + 5) } else { (base, base + 3) })
        } else {
            None
        };
        self.sel = None;
        self.hint = None;
        self.clock.press(self.now, mover);
        self.update_message();
        true
    }

    pub fn update_message(&mut self) {
        let mut t: Text<96> = Text::new();
        let name = |c: Color| if c == WHITE { "il bianco" } else { "il nero" };
        let cap = |c: Color| if c == WHITE { "Il bianco" } else { "Il nero" };
        match self.game.outcome() {
            Some(Outcome { winner, reason }) => {
                let _ = match (reason, winner) {
                    (Reason::Checkmate, Some(w)) => write!(t, "Scacco matto: vince {}.", name(w)),
                    (Reason::Stalemate, _) => write!(t, "Stallo: patta."),
                    (Reason::Repetition, _) => write!(t, "Patta per triplice ripetizione."),
                    (Reason::FiftyMoves, _) => write!(t, "Patta: regola delle 50 mosse."),
                    (Reason::Insufficient, _) => write!(t, "Patta: materiale insufficiente."),
                    (Reason::Resignation, Some(w)) => write!(t, "{} abbandona: vince {}.", cap(w ^ 1), name(w)),
                    (Reason::Timeout, Some(w)) => write!(t, "Tempo scaduto: vince {}.", name(w)),
                    (Reason::TimeoutInsufficient, _) => write!(t, "Tempo scaduto, ma senza materiale per vincere: patta."),
                    (Reason::Agreement, _) => write!(t, "Patta d'accordo."),
                    (_, Some(w)) => write!(t, "Partita finita: vince {}.", name(w)),
                    (_, None) => write!(t, "Partita finita: patta."),
                };
            }
            None => {
                let s = self.side();
                let _ = if self.game.pos.in_check() {
                    write!(t, "Scacco! Muove {}.", name(s))
                } else if self.players[s as usize] == Player::Engine {
                    write!(t, "HaikuOS pensa…")
                } else {
                    write!(t, "Muove {}.", name(s))
                };
            }
        }
        self.message = t;
    }

    /// Avanza il tempo: animazioni e orologio.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        if let Some(a) = self.anim {
            if now.saturating_sub(a.start) >= ANIM_MS {
                self.anim = None;
                self.anim_rook = None;
            }
        }
        if self.game.outcome().is_none() {
            if let Some(loser) = self.clock.tick(now) {
                self.game.timeout(loser);
                self.clock.stop(now);
                self.update_message();
            }
        } else if self.clock.running.is_some() {
            self.clock.stop(now);
        }
    }

    /// Avanzamento dell'animazione 0..=1000 (‰), con rallentamento finale.
    pub fn anim_progress(&self) -> Option<(Anim, u32)> {
        let a = self.anim?;
        let t = (self.now.saturating_sub(a.start) * 1000 / ANIM_MS).min(1000) as u32;
        // Uscita cubica: 1 - (1-t)^3.
        let u = 1000 - t;
        Some((a, 1000 - u * u / 1000 * u / 1000))
    }

    // ---------- comandi ----------

    pub fn new_game(&mut self) {
        self.game = Game::new();
        self.reset_ui();
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.set_message("Nuova partita. Muove il bianco.");
        if self.players[0] == Player::Engine {
            self.update_message();
        }
    }

    fn reset_ui(&mut self) {
        self.sel = None;
        self.promo = None;
        self.anim = None;
        self.anim_rook = None;
        self.hint = None;
        self.clock = Clock::new(self.tc);
    }

    /// Annulla: contro il motore torna all'ultima mossa del giocatore umano.
    pub fn undo(&mut self) {
        self.anim = None;
        self.promo = None;
        self.sel = None;
        self.hint = None;
        if !self.game.undo() {
            return;
        }
        let humans = self.players.iter().filter(|&&p| p == Player::Human).count();
        if humans == 1 && self.players[self.side() as usize] == Player::Engine {
            self.game.undo();
        }
        if self.clock.running.is_some() {
            self.clock.resume(self.now, self.side());
        }
        self.update_message();
    }

    pub fn redo(&mut self) {
        self.anim = None;
        if !self.game.redo() {
            return;
        }
        let humans = self.players.iter().filter(|&&p| p == Player::Human).count();
        if humans == 1 && self.players[self.side() as usize] == Player::Engine {
            self.game.redo();
        }
        self.update_message();
    }

    pub fn resign(&mut self) {
        if self.game.outcome().is_some() {
            return;
        }
        // Contro il motore abbandona l'umano; fra due giocatori, chi ha il tratto.
        let loser = match self.players {
            [Player::Human, Player::Engine] => WHITE,
            [Player::Engine, Player::Human] => BLACK,
            _ => self.side(),
        };
        self.game.resign(loser);
        self.clock.stop(self.now);
        self.update_message();
    }

    pub fn cycle_mode(&mut self) {
        self.mode = (self.mode + 1) % MODES.len();
        self.players = MODES[self.mode].0;
        self.flipped = self.players == [Player::Engine, Player::Human];
        self.sel = None;
        let mut t: Text<96> = Text::new();
        let _ = write!(t, "Modo: {}.", MODES[self.mode].1);
        self.message = t;
    }

    pub fn set_level(&mut self, l: u8) {
        self.level = l.clamp(1, search::LEVELS);
        let mut t: Text<96> = Text::new();
        let _ = write!(t, "Livello {}: {}.", self.level, search::level_name(self.level));
        self.message = t;
    }

    pub fn cycle_clock(&mut self) {
        self.tc = (self.tc + 1) % TIME_CONTROLS.len();
        self.clock = Clock::new(self.tc);
        let mut t: Text<96> = Text::new();
        let _ = write!(t, "Orologio: {} (dalla prossima mossa del bianco).", TIME_CONTROLS[self.tc].2);
        self.message = t;
        if self.game.ply() > 0 && self.game.outcome().is_none() {
            self.clock.resume(self.now, self.side());
        }
    }

    /// Carica PGN o FEN. In caso di errore la partita resta com'era.
    pub fn load(&mut self, text: &str) -> bool {
        let t = text.trim();
        let looks_fen = t.split('/').count() == 8 && !t.contains('[') && !t.contains('.');
        let game = if looks_fen {
            Game::from_fen(t).ok()
        } else {
            pgn::parse_pgn(t).ok().map(|(g, _)| g)
        };
        match game {
            Some(g) => {
                self.game = g;
                self.reset_ui();
                self.update_message();
                let mut m: Text<96> = Text::new();
                let _ = write!(m, "Partita caricata ({} semimosse). {}", self.game.ply(), self.message.as_str());
                self.message = m;
                true
            }
            None => {
                self.set_message("Impossibile leggere il file: né PGN né FEN valido.");
                false
            }
        }
    }

    /// Scrive la partita in PGN con i nomi dei giocatori.
    pub fn write_pgn<W: Write>(&self, w: &mut W, date: &str) -> core::fmt::Result {
        let mut white: Text<48> = Text::new();
        let mut black: Text<48> = Text::new();
        self.player_name(WHITE, &mut white);
        self.player_name(BLACK, &mut black);
        let tags = Tags { event: "Partita a scacchi", site: "HaikuOS", date, white: white.as_str(), black: black.as_str(), ..Tags::default() };
        pgn::write_pgn(&self.game, &tags, w)
    }

    pub fn player_name<const N: usize>(&self, c: Color, out: &mut Text<N>) {
        let _ = match self.players[c as usize] {
            Player::Engine => write!(out, "HaikuOS · {}", search::level_name(self.level)),
            Player::Human if self.players[(c ^ 1) as usize] == Player::Human => {
                write!(out, "{}", if c == WHITE { "Bianco" } else { "Nero" })
            }
            Player::Human => write!(out, "Tu"),
        };
    }

    /// Pezzi catturati da `c` (tipo → quanti), calcolati rispetto al corredo iniziale.
    pub fn captured_by(&self, c: Color) -> [u8; 5] {
        const FULL: [i32; 5] = [8, 2, 2, 2, 1];
        let p: &Position = &self.game.pos;
        let them = c ^ 1;
        let mut out = [0u8; 5];
        let mut promoted = 0;
        for k in KNIGHT..=QUEEN {
            let n = p.bb(them, k).count_ones() as i32;
            promoted += (n - FULL[k as usize]).max(0);
        }
        let pawns = p.bb(them, PAWN).count_ones() as i32;
        out[0] = (FULL[0] - pawns - promoted).max(0) as u8;
        for k in KNIGHT..=QUEEN {
            out[k as usize] = (FULL[k as usize] - p.bb(them, k).count_ones() as i32).max(0) as u8;
        }
        out
    }

    /// Vantaggio di materiale del bianco, in pedoni (1, 3, 3, 5, 9).
    pub fn material_balance(&self) -> i32 {
        const V: [i32; 5] = [1, 3, 3, 5, 9];
        let p = &self.game.pos;
        (0..5).map(|k| V[k] * (p.bb(WHITE, k as u8).count_ones() as i32 - p.bb(BLACK, k as u8).count_ones() as i32)).sum()
    }

    // ---------- input ----------

    pub fn button_enabled(&self, b: Button) -> bool {
        match b {
            Button::Undo => self.game.can_undo(),
            Button::Redo => self.game.can_redo(),
            Button::Hint | Button::Resign => self.game.outcome().is_none(),
            Button::LevelDown => self.level > 1,
            Button::LevelUp => self.level < search::LEVELS,
            _ => true,
        }
    }

    pub fn press(&mut self, b: Button) -> Action {
        if !self.button_enabled(b) {
            return Action::None;
        }
        match b {
            Button::New => self.new_game(),
            Button::Undo => self.undo(),
            Button::Redo => self.redo(),
            Button::Flip => self.flipped = !self.flipped,
            Button::Hint => return Action::Hint,
            Button::Resign => self.resign(),
            Button::Mode => self.cycle_mode(),
            Button::LevelDown => self.set_level(self.level - 1),
            Button::LevelUp => self.set_level(self.level + 1),
            Button::Clock => self.cycle_clock(),
            Button::Save => return Action::Save,
            Button::Load => return Action::Load,
        }
        Action::None
    }

    pub fn click(&mut self, x: i32, y: i32) -> Action {
        self.keyboard = false;
        for (i, r) in self.layout.buttons.iter().enumerate() {
            if r.contains(x, y) {
                return self.press(BUTTONS[i].0);
            }
        }
        if let Some(s) = self.square_at(x, y) {
            self.cursor = s;
            self.select(s);
        } else if self.promo.is_some() {
            self.promo = None;
        } else {
            self.sel = None;
        }
        Action::None
    }

    /// Selezione o mossa sulla casa `s` (clic o Invio).
    pub fn select(&mut self, s: Square) {
        if let Some(choices) = self.promo_squares() {
            let (from, to) = self.promo.unwrap();
            self.promo = None;
            if let Some(&(_, k)) = choices.iter().find(|c| c.0 == s) {
                if let Some(m) = self.game.pos.find_move(from, to, Some(k)) {
                    self.play(m);
                }
            }
            return;
        }
        if self.game.outcome().is_some() || self.players[self.side() as usize] != Player::Human {
            return;
        }
        let pc = self.game.pos.board[s as usize];
        let own = pc != NONE && color_of(pc) == self.side();
        if let Some(from) = self.sel {
            if from == s {
                self.sel = None;
                return;
            }
            let legal = self.game.legal_moves();
            let promos = legal.iter().any(|m| m.from() == from && m.to() == s && m.is_promo());
            if promos {
                self.promo = Some((from, s));
                self.sel = None;
                return;
            }
            let found = legal.iter().find(|m| m.from() == from && m.to() == s);
            if let Some(m) = found {
                self.play(m);
                return;
            }
        }
        self.sel = if own { Some(s) } else { None };
    }

    pub fn key(&mut self, k: Key) -> Action {
        let (f, r) = (file_of(self.cursor) as i32, rank_of(self.cursor) as i32);
        let flip = if self.flipped { -1 } else { 1 };
        let mv = |df: i32, dr: i32| -> Square { sq((f + df * flip).clamp(0, 7) as u8, (r + dr * flip).clamp(0, 7) as u8) };
        match k {
            Key::Up => self.cursor = mv(0, 1),
            Key::Down => self.cursor = mv(0, -1),
            Key::Left => self.cursor = mv(-1, 0),
            Key::Right => self.cursor = mv(1, 0),
            Key::Enter | Key::Char(b' ') => self.select(self.cursor),
            Key::Esc => {
                self.sel = None;
                self.promo = None;
            }
            Key::Char(c) => {
                let b = match c.to_ascii_lowercase() {
                    b'n' => Button::New,
                    b'u' | b'z' => Button::Undo,
                    b'r' | b'y' => Button::Redo,
                    b'f' => Button::Flip,
                    b'h' | b'?' => Button::Hint,
                    b'm' => Button::Mode,
                    b'-' => Button::LevelDown,
                    b'+' | b'=' => Button::LevelUp,
                    b'c' => Button::Clock,
                    b's' => Button::Save,
                    b'l' | b'o' => Button::Load,
                    _ => return Action::None,
                };
                return self.press(b);
            }
        }
        self.keyboard = true;
        Action::None
    }
}

fn piece_of(c: Color, k: Kind) -> Piece {
    piece(c, k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::NoClock;

    fn click_sq(a: &mut App, name: &str) {
        let s = parse_square(name.as_bytes()).unwrap();
        let (x, y) = a.square_xy(s);
        a.click(x + a.layout.sq / 2, y + a.layout.sq / 2);
    }

    fn two_players() -> App {
        let mut a = App::new(1280, 800);
        a.mode = 2;
        a.players = MODES[2].0;
        a
    }

    #[test]
    fn layout_fits() {
        for (w, h) in [(1920, 1080), (1280, 800), (800, 600), (800, 1280), (640, 480), (480, 272), (1024, 768), (3840, 2160)] {
            let l = Layout::new(w, h);
            assert!(l.sq >= 8, "{w}x{h}");
            assert!(l.board.x >= 0 && l.board.y >= 0 && l.board.x + l.board.w <= w && l.board.y + l.board.h <= h, "{w}x{h}");
            for b in l.buttons {
                assert!(b.x >= l.panel.x && b.x + b.w <= l.panel.x + l.panel.w + 1, "{w}x{h} {b:?}");
                assert!(b.y + b.h <= h, "{w}x{h}");
            }
            assert!(l.moves.h > 0, "{w}x{h}");
        }
    }

    #[test]
    fn square_mapping_both_orientations() {
        let mut a = App::new(1280, 800);
        for flip in [false, true] {
            a.flipped = flip;
            for s in 0..64 {
                let (x, y) = a.square_xy(s);
                assert_eq!(a.square_at(x + 1, y + 1), Some(s));
            }
        }
        a.flipped = false;
        let (_, y1) = a.square_xy(sq(0, 0));
        let (_, y8) = a.square_xy(sq(0, 7));
        assert!(y1 > y8);
    }

    #[test]
    fn click_to_move() {
        let mut a = two_players();
        click_sq(&mut a, "e2");
        assert_eq!(a.sel, parse_square(b"e2"));
        click_sq(&mut a, "e4");
        assert_eq!(a.game.ply(), 1);
        assert!(a.anim.is_some());
        // Il nero non può muovere un pezzo bianco.
        click_sq(&mut a, "d2");
        assert_eq!(a.sel, None);
        // Cambiare selezione cliccando un altro pezzo proprio.
        click_sq(&mut a, "e7");
        click_sq(&mut a, "d7");
        assert_eq!(a.sel, parse_square(b"d7"));
        click_sq(&mut a, "d5");
        assert_eq!(a.game.san(1), "d5");
    }

    #[test]
    fn promotion_choice() {
        let mut a = two_players();
        a.load("4k3/1P6/8/8/8/8/8/4K3 w - - 0 1");
        click_sq(&mut a, "b7");
        click_sq(&mut a, "b8");
        assert_eq!(a.promo, Some((sq(1, 6), sq(1, 7))));
        assert_eq!(a.game.ply(), 0);
        // Seconda casa della scelta: torre.
        let choices = a.promo_squares().unwrap();
        assert_eq!(choices[1], (sq(1, 6), ROOK));
        click_sq(&mut a, "b7");
        assert_eq!(a.game.san(0), "b8=R+");
    }

    #[test]
    fn engine_reply_and_undo() {
        let mut a = App::new(1280, 800);
        a.set_level(2);
        let mut tt = vec![TtEntry::default(); 1 << 12];
        click_sq(&mut a, "e2");
        click_sq(&mut a, "e4");
        assert!(!a.engine_to_move(), "aspetta la fine dell'animazione");
        a.tick(ANIM_MS + 1);
        assert!(a.engine_to_move());
        assert!(a.think(&mut tt, &NoClock).is_some());
        assert_eq!(a.game.ply(), 2);
        // Annulla torna alla mossa dell'umano.
        a.undo();
        assert_eq!(a.game.ply(), 0);
        a.redo();
        assert_eq!(a.game.ply(), 2);
    }

    #[test]
    fn clock_flag_ends_game() {
        let mut a = two_players();
        a.cycle_clock(); // 1+1
        click_sq(&mut a, "e2");
        click_sq(&mut a, "e4");
        a.tick(30_000);
        assert!(a.game.outcome().is_none());
        a.tick(61_000);
        assert_eq!(a.game.outcome().unwrap().reason, Reason::Timeout);
        assert!(a.message.as_str().contains("vince il bianco"));
    }

    #[test]
    fn save_and_load_roundtrip() {
        let mut a = two_players();
        for m in ["e2e4", "e7e5", "g1f3"] {
            let mv = a.game.pos.parse_uci(m).unwrap();
            a.play(mv);
        }
        let mut s = String::new();
        a.write_pgn(&mut s, "2026.11.30").unwrap();
        assert!(s.contains("1. e4 e5 2. Nf3 *"));
        let mut b = App::new(800, 600);
        assert!(b.load(&s));
        assert_eq!(b.game.pos, a.game.pos);
        assert!(b.load(a.game.pos.fen().as_str()));
        assert_eq!(b.game.pos.fen().as_str(), a.game.pos.fen().as_str());
        assert!(!b.load("non è una partita"));
    }

    #[test]
    fn captured_and_material() {
        let mut a = two_players();
        a.load("4k3/8/8/8/8/8/8/R3K3 w - - 0 1");
        assert_eq!(a.material_balance(), 5);
        assert_eq!(a.captured_by(WHITE), [8, 2, 2, 2, 1]);
        assert_eq!(a.captured_by(BLACK), [8, 2, 2, 1, 1]);
    }

    #[test]
    fn keyboard_moves() {
        let mut a = two_players();
        a.cursor = sq(4, 1);
        a.key(Key::Enter);
        a.key(Key::Up);
        a.key(Key::Up);
        a.key(Key::Enter);
        assert_eq!(a.game.san(0), "e4");
        assert_eq!(a.key(Key::Char(b's')), Action::Save);
        a.key(Key::Char(b'f'));
        assert!(a.flipped);
    }

    #[test]
    fn resign_vs_engine() {
        let mut a = App::new(1280, 800);
        a.resign();
        assert_eq!(a.game.outcome().unwrap().winner, Some(BLACK));
        a.undo();
        assert!(a.game.outcome().is_none());
    }
}
