//! Wilkanoid: logica a punto fisso, `no_std`, senza allocazione.
//! Campo logico 240x135 px (16:9). 1 px = `SUB` subunità.
//! Collisioni palla-mattone con cerchio contro rettangolo (punto più vicino, senza sqrt).

#![cfg_attr(not(test), no_std)]

pub mod render;

pub const SUB: i32 = 16;
pub const PW: i32 = 240;
pub const PH: i32 = 135;
pub const COLS: usize = 9;
pub const ROWS: usize = 6;
pub const BW: i32 = 24;
pub const BH: i32 = 7;
pub const BGX: i32 = 2;
pub const BGY: i32 = 3;
pub const BX0: i32 = 4;
pub const BY0: i32 = 20;
pub const PAD_Y: i32 = 124;
pub const PAD_H: i32 = 3;
pub const PAD_W: i32 = 28;
pub const PAD_WIDE: i32 = 44;
/// Raggio della palla: 1.5 px.
pub const BALL_R: i32 = 24;
pub const LIVES: u8 = 3;
pub const MAX_BALLS: usize = 3;
pub const TRAIL: usize = 5;
pub const PARTS: usize = 32;
/// Velocità verticale base (subunità per tick); cresce di 1 per livello.
const VY: i32 = 20;
/// Componente orizzontale massima e minima dopo un colpo sulla racchetta.
const VX_MAX: i32 = 18;
const VX_MIN: i32 = 6;
const DROP_V: i32 = 8;
const WIDE_TICKS: u32 = 600;
const LOST_TICKS: u32 = 60;
const FLASH_TICKS: u8 = 6;
/// Durata del tutorial al primo livello: cinque suggerimenti di 120 tick.
pub const TUT_TICKS: u32 = 600;

pub const EMPTY: u8 = 0;
pub const NORMAL: u8 = 1;
pub const STEEL: u8 = 2;
pub const CRACKED: u8 = 3;
/// Mattone esplosivo: distrugge i vicini quando cade.
pub const BOMB: u8 = 4;
/// Celle da GUIDE_MIN in su sono percorsi (frecce), non mattoni.
pub const GUIDE_MIN: u8 = 5;
/// Tono delle particelle: indice riga per i mattoni normali, poi acciaio ed esplosivo.
pub const TONE_STEEL: u8 = 6;
pub const TONE_BOMB: u8 = 7;

/// Power-up che cadono.
pub const DROP_WIDE: u8 = 0;
pub const DROP_MULTI: u8 = 1;
/// Vita extra (massimo 5).
pub const DROP_LIFE: u8 = 2;
/// Scudo: una perdita di palla viene assorbita per `SHIELD_TICKS`.
pub const DROP_SHIELD: u8 = 3;
pub const SHIELD_TICKS: u32 = 600;

/// Livelli: '0' vuoto, '1' normale, '2' acciaio (due colpi), '4' esplosivo.
pub const LEVELS: [[&[u8; COLS]; ROWS]; 25] = [
    [b"200000002", b"110000011", b"111010111", b"111111111", b"111111111", b"000000000"],
    [b"000020000", b"000111000", b"001111100", b"011141110", b"111111111", b"101010101"],
    [b"222022022", b"111111111", b"202020202", b"111111111", b"222222222", b"010101010"],
    [b"000020000", b"000222000", b"002242200", b"022222220", b"222222222", b"022222220"],
    [b"111010111", b"011444110", b"110111011", b"111010111", b"011111110", b"111111111"],
    [b"222222222", b"212121212", b"202222202", b"141212141", b"222222222", b"010101010"],
    // Livello 7: percorsi. 5 destra, 6 sinistra, 7 su, 8 giù: la palla cambia direzione.
    [b"111111111", b"111111111", b"111111111", b"800000007", b"000000000", b"111111111"],
    // Livelli 8-25: generati con densità, acciaio ed esplosivi crescenti.
    [b"121121211", b"111111111", b"111111111", b"802111127", b"111121121", b"101001100"], // 8
    [b"121112111", b"111411111", b"111111121", b"810121117", b"121121111", b"101110011"], // 9
    [b"221111112", b"211411121", b"121111102", b"811121117", b"111121211", b"101001100"], // 10
    [b"121211111", b"112111122", b"111111112", b"811211117", b"122122111", b"101101011"], // 11
    [b"122211221", b"122111211", b"211211111", b"821121127", b"111112211", b"101011011"], // 12
    [b"121112111", b"111222212", b"112112122", b"811211227", b"112151112", b"121212212"], // 13
    [b"211111211", b"211121212", b"121221212", b"811221117", b"211151111", b"221111121"], // 14
    [b"122121111", b"212124112", b"121211211", b"811111427", b"111252121", b"222121112"], // 15
    [b"111211112", b"111112121", b"112212111", b"811221217", b"211151111", b"211112212"], // 16
    [b"211211112", b"422211211", b"112141221", b"812212117", b"121152112", b"112111121"], // 17
    [b"211121211", b"112222212", b"111211111", b"822111127", b"111152111", b"121112212"], // 18
    [b"112212211", b"112122212", b"222112212", b"811121217", b"212151121", b"111111222"], // 19
    [b"222122211", b"112221411", b"121221211", b"812122117", b"121152111", b"111111122"], // 20
    [b"121222211", b"221222411", b"222122212", b"811111117", b"111151221", b"122111122"], // 21
    [b"111112212", b"211211211", b"111212121", b"824111217", b"212152112", b"212212212"], // 22
    [b"112212222", b"111222221", b"221212222", b"811211127", b"122252222", b"211221211"], // 23
    [b"121222211", b"122121222", b"111211112", b"811121127", b"212252221", b"211222222"], // 24
    [b"221212211", b"112212121", b"212221112", b"811222117", b"222152122", b"111112112"], // 25

];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Title,
    Ready,
    Play,
    Lost,
    Won,
    Over,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Left,
    Right,
    Up,
    Down,
    Fire,
    /// Pausa on/off (in gioco).
    Pause,
    /// Esc: indietro nei menù, pausa in gioco.
    Esc,
    /// Clic o tocco su (x, y) in coordinate logiche (0..PW, 0..PH). Solo nei menù.
    Click(i32, i32),
}


/// Archiviazione: identica al trait `Storage` del kernel (x86/kernel/src/storage.rs).
/// Il kernel aggiunge intestazione e checksum; il gioco scrive solo il suo blob.
pub trait Storage {
    /// Legge l'ultimo salvataggio in `out`; restituisce i byte letti (0 = nessun salvataggio valido).
    fn load(&self, out: &mut [u8]) -> usize;
    /// Scrive il salvataggio; `false` se non riuscito.
    fn save(&mut self, data: &[u8]) -> bool;
}

/// Lunghezza del blob: magic (2), salvataggio (1 + 1 + 4 + 1 + 54), classifica (5 x 4).
pub const BLOB_LEN: usize = 2 + 61 + 20;
const BLOB_MAGIC: [u8; 2] = *b"WK";

/// Codifica salvataggio e classifica in un blob little-endian a lunghezza fissa.
pub fn encode(save: Option<Save>, best: &[u32; 5]) -> [u8; BLOB_LEN] {
    let mut b = [0u8; BLOB_LEN];
    b[..2].copy_from_slice(&BLOB_MAGIC);
    let mut i = 2;
    if let Some(sv) = save {
        b[i] = 1;
        b[i + 1] = sv.level;
        b[i + 2..i + 6].copy_from_slice(&sv.score.to_le_bytes());
        b[i + 6] = sv.lives;
        for r in 0..ROWS {
            for c in 0..COLS {
                b[i + 7 + r * COLS + c] = sv.cells[r][c];
            }
        }
    }
    i += 61;
    for (k, v) in best.iter().enumerate() {
        b[i + k * 4..i + k * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// Decodifica il blob; dati mancanti o corrotti danno nessun salvataggio e classifica vuota.
pub fn decode(data: &[u8]) -> (Option<Save>, [u32; 5]) {
    if data.len() < BLOB_LEN || data[..2] != BLOB_MAGIC {
        return (None, [0; 5]);
    }
    let mut i = 2;
    let mut save = None;
    if data[i] == 1 {
        let mut cells = [[0u8; COLS]; ROWS];
        for r in 0..ROWS {
            for c in 0..COLS {
                cells[r][c] = data[i + 7 + r * COLS + c];
            }
        }
        save = Some(Save {
            level: data[i + 1],
            score: u32::from_le_bytes([data[i + 2], data[i + 3], data[i + 4], data[i + 5]]),
            lives: data[i + 6],
            cells,
        });
    }
    i += 61;
    let mut best = [0u32; 5];
    for (k, v) in best.iter_mut().enumerate() {
        let o = i + k * 4;
        *v = u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
    }
    (save, best)
}

/// Evento grezzo del backend, nelle coordinate dello schermo fisico.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Click { x: i32, y: i32 },
    Esc,
}

/// Converte un evento del backend in `Cmd`, scalando il clic da schermo a coordinate logiche (PW x PH).
pub fn cmd_for(ev: Event, screen_w: i32, screen_h: i32) -> Cmd {
    match ev {
        Event::Esc => Cmd::Esc,
        Event::Click { x, y } => Cmd::Click(x * PW / screen_w.max(1), y * PH / screen_h.max(1)),
    }
}

/// Tasti logici di un frame. Ogni backend (GBA, framebuffer, simulatore) li mappa qui.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Input {
    pub left: bool,
    pub right: bool,
    pub fire: bool,
    pub pause: bool,
}

/// Palla, in subunità (posizione del centro, velocità per tick; y negativo = su).
#[derive(Clone, Copy, Default, Debug)]
pub struct Ball {
    pub x: i32,
    pub y: i32,
    pub vx: i32,
    pub vy: i32,
}

/// Particella di distruzione. `tone` = indice riga, `TONE_STEEL` o `TONE_BOMB`.
#[derive(Clone, Copy, Default)]
pub struct Part {
    pub x: i32,
    pub y: i32,
    pub vx: i32,
    pub vy: i32,
    pub life: u32,
    pub tone: u8,
}

/// Power-up in caduta.
#[derive(Clone, Copy)]
pub struct Drop {
    pub x: i32,
    pub y: i32,
    pub kind: u8,
}

/// Salvataggio di una partita in pausa: livello, punti, vite e mattoni rimasti.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Save {
    pub level: u8,
    pub score: u32,
    pub lives: u8,
    pub cells: [[u8; COLS]; ROWS],
}

#[derive(Clone, Copy)]
pub struct Game {
    pub phase: Phase,
    pub level: usize,
    pub score: u32,
    pub lives: u8,
    /// Tick residui dello scudo sotto la racchetta.
    pub shield: u32,
    /// Centro della racchetta, subunità.
    pub paddle: i32,
    /// Tick rimanenti della racchetta larga.
    pub wide: u32,
    pub balls: [Option<Ball>; MAX_BALLS],
    pub cells: [[u8; COLS]; ROWS],
    /// Tick di lampo residuo per ogni mattone colpito.
    pub flash: [[u8; COLS]; ROWS],
    pub drops: [Option<Drop>; 4],
    pub parts: [Part; PARTS],
    pub trail: [(i32, i32); TRAIL],
    /// Tick di scossa residua dello schermo.
    pub shake: u32,
    /// Fire premuto durante la perdita di vita: lancia alla fine della pausa.
    pub launch: bool,
    /// Pausa: il tempo è fermo, la scena resta visibile.
    pub paused: bool,
    /// Tick del tutorial al primo livello (si ferma a `TUT_TICKS`).
    pub tut: u32,
    timer: u32,
    /// Conferma di riavvio dalla pausa (tick rimanenti).
    pub restart_arm: u32,
    /// Contatore di animazione (ticks di gioco), per fusibili e lampeggi.
    pub anim: u32,
    /// Menù: voce selezionata (0 GIOCA, 1 LIVELLI, 2 CLASSIFICA, 3 SALVATAGGI).
    pub menu: u8,
    /// Sotto-schermata del menù: 0 nessuna, 1 livelli, 2 classifica, 3 salvataggi.
    pub sub: u8,
    /// Livelli sbloccati (1..=25).
    pub unlocked: u8,
    /// Cursore della selezione livello (indice da 0).
    pub sel: u8,
    /// Migliori cinque punteggi, in ordine decrescente.
    pub best: [u32; 5],
    /// Salvataggio: livello (da 0), punti, vite.
    pub save: Option<Save>,
    rng: u32,
}

impl Game {
    /// Nuova partita in fase `Title`, livello 1 caricato sullo sfondo.
    pub fn new(seed: u32) -> Self {
        let mut g = Game {
            phase: Phase::Title,
            level: 0,
            score: 0,
            lives: LIVES,
            shield: 0,
            paddle: PW * SUB / 2,
            wide: 0,
            balls: [None; MAX_BALLS],
            cells: [[EMPTY; COLS]; ROWS],
            flash: [[0; COLS]; ROWS],
            drops: [None; 4],
            parts: [Part::default(); PARTS],
            trail: [(0, 0); TRAIL],
            shake: 0,
            launch: false,
            paused: false,
            tut: 0,
            timer: 0,
            restart_arm: 0,
            anim: 0,
            menu: 0,
            sub: 0,
            unlocked: 1,
            sel: 0,
            best: [0; 5],
            save: None,
            rng: seed | 1,
        };
        g.load(0);
        g
    }

    /// Partita pronta (fase `Ready`) dal livello `l`.
    pub fn at_level(seed: u32, l: usize) -> Self {
        let mut g = Self::new(seed);
        g.start_at(l.min(LEVELS.len() - 1));
        g
    }

    /// Racchetta: metà larghezza in subunità.
    pub fn half(&self) -> i32 {
        (if self.wide > 0 { PAD_WIDE } else { PAD_W }) * SUB / 2
    }

    /// Palla di riferimento (la prima in gioco).
    pub fn lead(&self) -> Option<Ball> {
        self.balls.iter().flatten().next().copied()
    }

    /// Velocità verticale del livello corrente.
    /// Direzione della freccia sotto il punto (x, y) in subunità, se la cella è un percorso.
    fn guide_at(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        for r in 0..ROWS {
            for c in 0..COLS {
                let k = self.cells[r][c];
                if k < GUIDE_MIN {
                    continue;
                }
                let bx0 = (BX0 + c as i32 * (BW + BGX)) * SUB;
                let by0 = (BY0 + r as i32 * (BH + BGY)) * SUB;
                if x >= bx0 && x <= bx0 + BW * SUB && y >= by0 && y <= by0 + BH * SUB {
                    return Some(match k {
                        5 => (1, 0),
                        6 => (-1, 0),
                        7 => (0, -1),
                        _ => (0, 1),
                    });
                }
            }
        }
        None
    }

    pub fn speed(&self) -> i32 {
        VY + (self.level as i32).min(8)
    }

    pub fn bricks_left(&self) -> usize {
        self.cells.iter().flatten().filter(|&&c| c != EMPTY && c < GUIDE_MIN).count()
    }

    pub fn input(&mut self, c: Cmd) {
        let c = if c == Cmd::Esc { Cmd::Pause } else { c };
        if let Cmd::Click(x, y) = c {
            if !self.paused {
                self.click(x, y);
            }
            return;
        }
        if self.paused && c == Cmd::Left && self.phase == Phase::Play {
            // In pausa, A salva la partita ed esce al menù.
            self.save = Some(Save { level: self.level as u8, score: self.score, lives: self.lives, cells: self.cells });
            self.paused = false;
            self.restart_arm = 0;
            self.phase = Phase::Title;
            self.menu = 4;
            self.sub = 3;
            return;
        }
        if self.paused && c == Cmd::Fire {
            // In pausa, SPAZIO va premuto due volte entro 2 s per ricominciare.
            if self.restart_arm > 0 {
                self.paused = false;
                self.restart_arm = 0;
                self.start_at(0);
            } else {
                self.restart_arm = 120;
            }
            return;
        }
        if self.paused && c != Cmd::Pause {
            return;
        }
        match self.phase {
            Phase::Title => self.menu_input(c),
            Phase::Over | Phase::Won => {
                if c == Cmd::Fire {
                    self.phase = Phase::Title;
                    self.menu = 0;
                    self.sub = 0;
                }
            }
            Phase::Ready | Phase::Play => match c {
                Cmd::Pause | Cmd::Up | Cmd::Down | Cmd::Esc | Cmd::Click(..) => {}
                Cmd::Left => self.move_paddle(-3 * SUB),
                Cmd::Right => self.move_paddle(3 * SUB),
                Cmd::Fire => {
                    if self.phase == Phase::Ready {
                        self.launch_ball();
                    }
                }
            },
            Phase::Lost => {
                if c == Cmd::Fire {
                    self.launch = true;
                }
            }
        }
        if c == Cmd::Pause && self.phase == Phase::Play {
            self.paused = !self.paused;
            self.restart_arm = 0;
        }
    }

    pub fn tick(&mut self) {
        if self.paused {
            self.restart_arm = self.restart_arm.saturating_sub(1);
            return;
        }
        if self.level == 0 && self.tut < TUT_TICKS && matches!(self.phase, Phase::Ready | Phase::Play) {
            self.tut += 1;
        }
        match self.phase {
            Phase::Ready => {
                if let Some(b) = self.balls[0].as_mut() {
                    b.x = self.paddle;
                }
            }
            Phase::Lost => {
                self.timer = self.timer.saturating_sub(1);
                if self.timer == 0 {
                    self.phase = Phase::Ready;
                    if self.launch {
                        self.launch = false;
                        self.launch_ball();
                    }
                }
            }
            Phase::Play => self.play(),
            _ => {}
        }
    }

    fn launch_ball(&mut self) {
        let vy = -self.speed();
        let vx = if self.rand() % 2 == 0 { VX_MAX / 2 } else { -VX_MAX / 2 };
        if let Some(b) = self.balls[0].as_mut() {
            b.vx = vx;
            b.vy = vy;
        }
        self.phase = Phase::Play;
    }

    /// Voci del menù principale (id: 0 GIOCA, 1 LIVELLI, 2 CLASSIFICA, 3 SALVATAGGI, 4 CONTINUA) e numero.
    /// CONTINUA compare in cima solo se c'è un salvataggio.
    pub fn menu_list(&self) -> ([u8; 5], u8) {
        if self.save.is_some() {
            ([4, 0, 1, 2, 3], 5)
        } else {
            ([0, 1, 2, 3, 0], 4)
        }
    }

    /// Carica salvataggio e classifica dall'archivio dell'OS.
    pub fn load_from(&mut self, st: &dyn Storage) {
        let mut buf = [0u8; BLOB_LEN];
        let n = st.load(&mut buf);
        let (save, best) = if n == BLOB_LEN { decode(&buf) } else { (None, [0; 5]) };
        self.save = save;
        self.best = best;
    }

    /// Scrive salvataggio e classifica nell'archivio dell'OS.
    pub fn save_to(&self, st: &mut dyn Storage) -> bool {
        st.save(&encode(self.save, &self.best))
    }

    /// Clic nei menù: attiva la voce o la cella sotto il punto (coordinate logiche).
    fn click(&mut self, x: i32, y: i32) {
        match self.sub {
            0 => {
                let (_, n) = self.menu_list();
                for i in 0..n {
                    let iy = 50 + i as i32 * 11;
                    if (60..=180).contains(&x) && (iy - 1..=iy + 8).contains(&y) {
                        self.menu = i;
                        self.input(Cmd::Fire);
                        return;
                    }
                }
            }
            1 => {
                for l in 0..self.unlocked as usize {
                    let cx = 68 + (l % 5) as i32 * 24;
                    let cy = 56 + (l / 5) as i32 * 9;
                    if (cx - 3..=cx + 13).contains(&x) && (cy - 2..=cy + 7).contains(&y) {
                        self.sel = l as u8;
                        self.input(Cmd::Fire);
                        return;
                    }
                }
            }
            2 => self.sub = 0,
            _ => {}
        }
    }

    /// Riprende la partita salvata: livello, punti, vite e mattoni come al salvataggio.
    fn resume(&mut self, s: Save) {
        self.start_at(s.level as usize);
        self.score = s.score;
        self.lives = s.lives;
        self.cells = s.cells;
    }

    fn menu_input(&mut self, c: Cmd) {
        match self.sub {
            0 => {
                let (list, n) = self.menu_list();
                match c {
                    Cmd::Left | Cmd::Up => self.menu = (self.menu + n - 1) % n,
                    Cmd::Right | Cmd::Down => self.menu = (self.menu + 1) % n,
                    Cmd::Fire => match list[self.menu as usize] {
                        0 => self.start_at(0),
                        1 => {
                            self.sub = 1;
                            self.sel = self.unlocked - 1;
                        }
                        2 => self.sub = 2,
                        3 => self.sub = 3,
                        _ => {
                            if let Some(s) = self.save {
                                self.resume(s);
                            }
                        }
                    },
                    Cmd::Pause | Cmd::Esc | Cmd::Click(..) => {}
                }
            }
            1 => match c {
                Cmd::Left => self.sel = self.sel.saturating_sub(1),
                Cmd::Right => self.sel = (self.sel + 1).min(self.unlocked - 1),
                Cmd::Up => self.sel = self.sel.saturating_sub(5),
                Cmd::Down => {
                    let t = self.sel + 5;
                    if t < self.unlocked {
                        self.sel = t;
                    }
                }
                Cmd::Fire => {
                    self.sub = 0;
                    self.start_at(self.sel as usize);
                }
                Cmd::Pause | Cmd::Esc => self.sub = 0,
                Cmd::Click(..) => {}
            },
            3 if c == Cmd::Fire => {
                // Il salvataggio resta: si sovrascrive solo con il prossimo salvataggio in pausa.
                if let Some(s) = self.save {
                    self.resume(s);
                    self.sub = 0;
                }
            }
            _ => {
                if c == Cmd::Pause || c == Cmd::Fire {
                    self.sub = 0;
                }
            }
        }
    }

    /// Sblocca il livello successivo a quello appena vinto.
    fn unlock_next(&mut self) {
        let next = (self.level + 2).min(LEVELS.len()) as u8;
        self.unlocked = self.unlocked.max(next);
    }

    /// Inserisce il punteggio corrente nella classifica.
    fn record(&mut self) {
        let s = self.score;
        if let Some(i) = self.best.iter().position(|&b| s > b) {
            self.best[i..].rotate_right(1);
            self.best[i] = s;
        }
    }

    fn start_at(&mut self, l: usize) {
        self.score = 0;
        self.lives = LIVES;
        self.tut = 0;
        self.phase = Phase::Ready;
        self.load(l);
    }

    fn load(&mut self, l: usize) {
        self.level = l;
        for r in 0..ROWS {
            for c in 0..COLS {
                self.cells[r][c] = LEVELS[l][r][c] - b'0';
            }
        }
        self.flash = [[0; COLS]; ROWS];
        self.wide = 0;
        self.drops = [None; 4];
        self.parts = [Part::default(); PARTS];
        self.reset_ball();
    }

    fn reset_ball(&mut self) {
        let b = Ball { x: self.paddle, y: PAD_Y * SUB - BALL_R, vx: 0, vy: 0 };
        self.balls = [None; MAX_BALLS];
        self.balls[0] = Some(b);
        self.trail = [(b.x, b.y); TRAIL];
    }

    fn move_paddle(&mut self, d: i32) {
        let h = self.half();
        let p = self.paddle + d;
        self.paddle = if p < h {
            h
        } else if p > PW * SUB - h {
            PW * SUB - h
        } else {
            p
        };
    }

    fn rand(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn burst(&mut self, x: i32, y: i32, tone: u8) {
        for _ in 0..6 {
            let vx = (self.rand() % 41) as i32 - 20;
            let vy = -((self.rand() % 20) as i32) - 6;
            let life = 18 + self.rand() % 12;
            if let Some(p) = self.parts.iter_mut().find(|p| p.life == 0) {
                *p = Part { x, y, vx, vy, life, tone };
            }
        }
    }

    fn play(&mut self) {
        self.shield = self.shield.saturating_sub(1);
        self.anim = self.anim.wrapping_add(1);
        if self.wide > 0 {
            self.wide -= 1;
        }
        self.shake = self.shake.saturating_sub(1);
        for r in 0..ROWS {
            for c in 0..COLS {
                self.flash[r][c] = self.flash[r][c].saturating_sub(1);
            }
        }
        for p in self.parts.iter_mut().filter(|p| p.life > 0) {
            p.x += p.vx;
            p.y += p.vy;
            p.vy += 2;
            p.life -= 1;
        }
        if let Some(b) = self.lead() {
            self.trail.copy_within(0..TRAIL - 1, 1);
            self.trail[0] = (b.x, b.y);
        }

        for i in 0..MAX_BALLS {
            if let Some(b) = self.balls[i] {
                self.balls[i] = self.step_ball(b);
            }
        }

        if self.balls.iter().all(|b| b.is_none()) && self.shield > 0 {
            // Lo scudo assorbe la perdita: la palla riparte senza togliere una vita.
            self.shield = 0;
            self.reset_ball();
            return;
        }
        if self.balls.iter().all(|b| b.is_none()) {
            self.lives -= 1;
            self.wide = 0;
            self.drops = [None; 4];
            self.shake = 16;
            self.reset_ball();
            if self.lives == 0 {
                self.record();
                self.phase = Phase::Over;
            } else {
                self.phase = Phase::Lost;
                self.timer = LOST_TICKS;
            }
            return;
        }

        if self.bricks_left() == 0 {
            self.unlock_next();
            if self.level + 1 < LEVELS.len() {
                self.load(self.level + 1);
                self.phase = Phase::Ready;
            } else {
                self.score += self.lives as u32 * 500;
                self.record();
                self.phase = Phase::Won;
            }
            return;
        }

        self.update_drops();
    }

    /// Un passo di una palla: muri, racchetta, mattoni. `None` se è uscita dal campo.
    fn step_ball(&mut self, b: Ball) -> Option<Ball> {
        let (px, py) = (b.x, b.y);
        let (mut x, mut y, mut vx, mut vy) = (px + b.vx, py + b.vy, b.vx, b.vy);
        let vx_in = b.vx;
        let top = PAD_Y * SUB;

        if x < BALL_R {
            x = BALL_R;
            vx = vx.abs();
        }
        if x > PW * SUB - BALL_R {
            x = PW * SUB - BALL_R;
            vx = -vx.abs();
        }
        if y < BALL_R {
            y = BALL_R;
            vy = vy.abs();
        }

        // Racchetta: l'angolo dipende da dove tocca.
        let half = self.half();
        if vy > 0
            && y + BALL_R >= top
            && y - BALL_R <= top + PAD_H * SUB
            && x >= self.paddle - half
            && x <= self.paddle + half
        {
            y = top - BALL_R;
            vy = -self.speed();
            vx = ((x - self.paddle) * VX_MAX / half).clamp(-VX_MAX, VX_MAX);
            if vx.abs() < VX_MIN {
                // Colpo al centro: angolo casuale, così la palla non entra in un'orbita periodica.
                let side = if x == self.paddle { vx_in.signum() } else if x < self.paddle { -1 } else { 1 };
                let side = if side == 0 { 1 } else { side };
                vx = side * (VX_MIN + (self.rand() % 6) as i32);
            }
        }

        // Percorsi: una freccia imposta la direzione della palla, mantenendo la velocità.
        if let (Some((dx, dy)), None) = (self.guide_at(x, y), self.guide_at(px, py)) {
            let sp = self.speed();
            // Una freccia orizzontale fissa vx, una verticale fissa vy: l'altra componente resta.
            if dx != 0 {
                vx = dx * sp;
            } else {
                vy = dy * sp;
            }
        }

        // Mattoni: il primo colpo rimbalza; gli altri mattoni toccati nello stesso tick si rompono senza rimbalzo.
        let mut bounced = false;
        for r in 0..ROWS {
            for c in 0..COLS {
                if self.cells[r][c] == EMPTY || self.cells[r][c] >= GUIDE_MIN {
                    continue;
                }
                let bx0 = (BX0 + c as i32 * (BW + BGX)) * SUB;
                let by0 = (BY0 + r as i32 * (BH + BGY)) * SUB;
                let (bx1, by1) = (bx0 + BW * SUB, by0 + BH * SUB);
                // Punto del rettangolo più vicino al centro della palla.
                let (cx, cy) = (x.clamp(bx0, bx1), y.clamp(by0, by1));
                let (dx, dy) = (x - cx, y - cy);
                if dx * dx + dy * dy > BALL_R * BALL_R {
                    continue;
                }
                if !bounced {
                    // Dal sopra/sotto: rimbalzo verticale. Dal lato: orizzontale. Angolo: asse da cui arrivava la palla.
                    let from_above_below = !(py >= by0 && py <= by1);
                    let from_side = !(px >= bx0 && px <= bx1);
                    let vertical = from_above_below || !from_side;
                    let horizontal = from_side && !from_above_below;
                    if vertical {
                        let up = py < by0;
                        vy = if up { -vy.abs() } else { vy.abs() };
                        y = if up { by0 - BALL_R } else { by1 + BALL_R };
                    }
                    if horizontal {
                        let left = px < bx0;
                        vx = if left { -vx.abs() } else { vx.abs() };
                        x = if left { bx0 - BALL_R } else { bx1 + BALL_R };
                    }
                    bounced = true;
                }
                let cell = self.cells[r][c];
                let pts = (self.level as u32 + 1)
                    * match cell {
                        NORMAL => 10,
                        STEEL => 5,
                        BOMB => 15,
                        _ => 20,
                    };
                self.cells[r][c] = match cell {
                    STEEL => CRACKED,
                    _ => EMPTY,
                };
                self.score += pts;
                self.flash[r][c] = FLASH_TICKS;
                self.shake = self.shake.max(4);
                let tone = match cell {
                    NORMAL => r as u8,
                    BOMB => TONE_BOMB,
                    _ => TONE_STEEL,
                };
                let (mx, my) = (bx0 + BW / 2 * SUB, by0 + BH / 2 * SUB);
                self.burst(mx, my, tone);
                if cell == BOMB {
                    self.explode(r, c);
                }
                if self.cells[r][c] == EMPTY && self.rand() % 5 == 0 {
                    let kind = match self.rand() % 10 {
                        0..=3 => DROP_WIDE,
                        4..=6 => DROP_MULTI,
                        7..=8 => DROP_SHIELD,
                        _ => DROP_LIFE,
                    };
                    if let Some(slot) = self.drops.iter_mut().find(|d| d.is_none()) {
                        *slot = Some(Drop { x: mx, y: by0, kind });
                    }
                }
            }
        }

        // Palla persa: esce sotto il campo.
        if y - BALL_R > PH * SUB {
            return None;
        }
        Some(Ball { x, y, vx, vy })
    }

    /// Esplosione: rompe i mattoni vicini. Un esplosivo vicino esplode a sua volta.
    fn explode(&mut self, r: usize, c: usize) {
        self.cells[r][c] = EMPTY;
        for rr in r.saturating_sub(1)..=(r + 1).min(ROWS - 1) {
            for cc in c.saturating_sub(1)..=(c + 1).min(COLS - 1) {
                if (rr, cc) == (r, c) || self.cells[rr][cc] == EMPTY {
                    continue;
                }
                self.score += (self.level as u32 + 1) * 10;
                if self.cells[rr][cc] == BOMB {
                    self.cells[rr][cc] = EMPTY;
                    self.explode(rr, cc);
                    continue;
                }
                self.cells[rr][cc] = EMPTY;
                self.flash[rr][cc] = FLASH_TICKS;
                let (mx, my) = ((BX0 + cc as i32 * (BW + BGX)) * SUB + BW / 2 * SUB, (BY0 + rr as i32 * (BH + BGY)) * SUB + BH / 2 * SUB);
                self.burst(mx, my, TONE_BOMB);
            }
        }
        self.shake = self.shake.max(10);
    }

    /// Power-up: cadono e la racchetta li prende.
    fn update_drops(&mut self) {
        let top = PAD_Y * SUB;
        for i in 0..self.drops.len() {
            if let Some(d) = self.drops[i] {
                let ny = d.y + DROP_V;
                if ny >= top && ny <= top + (PAD_H + 2) * SUB && (d.x - self.paddle).abs() <= self.half() + 4 * SUB {
                    self.drops[i] = None;
                    if d.kind == DROP_MULTI {
                        self.spawn_extra_balls();
                    } else if d.kind == DROP_LIFE {
                        self.lives = (self.lives + 1).min(5);
                    } else if d.kind == DROP_SHIELD {
                        self.shield = SHIELD_TICKS;
                    } else {
                        self.wide = WIDE_TICKS;
                        self.move_paddle(0); // la racchetta larga non deve sporgere dal campo
                    }
                } else if ny > PH * SUB {
                    self.drops[i] = None;
                } else {
                    self.drops[i] = Some(Drop { y: ny, ..d });
                }
            }
        }
    }

    /// Multipalla: copia la palla di riferimento in due direzioni, fino a `MAX_BALLS`.
    fn spawn_extra_balls(&mut self) {
        let Some(b) = self.lead() else { return };
        for vx in [-VX_MAX / 2, VX_MAX / 2] {
            match self.balls.iter_mut().find(|s| s.is_none()) {
                Some(slot) => *slot = Some(Ball { vx, ..b }),
                None => self.score += (self.level as u32 + 1) * 50,
            }
        }
    }
}

/// Un frame: applica l'input (tasti tenuti per la racchetta, fronti per fuoco e pausa), avanza di un tick.
/// Il disegno è a carico del chiamante (`render::render`). Nessun backend è richiesto qui.
pub fn frame(g: &mut Game, now: Input, prev: Input) {
    if now.left {
        g.input(Cmd::Left);
    }
    if now.right {
        g.input(Cmd::Right);
    }
    if now.fire && !prev.fire {
        g.input(Cmd::Fire);
    }
    if now.pause && !prev.pause {
        g.input(Cmd::Pause);
    }
    g.tick();
}

/// Giocatore automatico: segue la palla di riferimento e lancia. Serve per i test e gli screenshot.
pub fn autoplay(g: &mut Game) {
    match g.phase {
        Phase::Title | Phase::Over | Phase::Won | Phase::Ready => g.input(Cmd::Fire),
        Phase::Play => {
            let target = g.lead().map_or(g.paddle, |b| b.x);
            let d = target - g.paddle;
            if d < -3 * SUB {
                g.input(Cmd::Left);
            } else if d > 3 * SUB {
                g.input(Cmd::Right);
            }
        }
        Phase::Lost => {}
    }
    g.tick();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_clears_all_levels() {
        let mut g = Game::new(7);
        g.input(Cmd::Fire);
        for _ in 0..900_000 {
            if matches!(g.phase, Phase::Won | Phase::Over) {
                break;
            }
            autoplay(&mut g);
        }
        assert_eq!(g.phase, Phase::Won);
        assert_eq!(g.level, LEVELS.len() - 1);
        assert!(g.score > 0);
    }

    #[test]
    fn without_paddle_all_lives_are_lost() {
        let mut g = Game::new(3);
        g.input(Cmd::Fire);
        for _ in 0..200_000 {
            if g.phase == Phase::Over {
                break;
            }
            if g.phase == Phase::Ready {
                g.input(Cmd::Fire);
            }
            g.tick();
        }
        assert_eq!(g.phase, Phase::Over);
        assert_eq!(g.lives, 0);
    }

    #[test]
    fn held_left_moves_paddle_and_pause_edge_works() {
        let mut g = Game::at_level(1, 0);
        let hold = Input { left: true, ..Input::default() };
        let start = g.paddle;
        frame(&mut g, hold, Input::default());
        assert!(g.paddle < start);
        g.input(Cmd::Fire); // Ready -> Play, la pausa vale solo in gioco
        let p = Input { pause: true, ..Input::default() };
        frame(&mut g, p, Input::default());
        assert!(g.paused);
        // Il tasto tenuto non ripete il fronte: resta in pausa.
        frame(&mut g, p, p);
        assert!(g.paused);
        frame(&mut g, Input::default(), p);
        frame(&mut g, p, Input::default());
        assert!(!g.paused);
    }

    #[test]
    fn pause_freezes_the_ball() {
        let mut g = Game::at_level(1, 0);
        g.input(Cmd::Fire);
        g.tick();
        g.input(Cmd::Pause);
        let before = g.lead();
        for _ in 0..30 {
            g.tick();
        }
        assert_eq!(g.lead().map(|b| (b.x, b.y)), before.map(|b| (b.x, b.y)));
        g.input(Cmd::Pause);
        g.tick();
        assert_ne!(g.lead().map(|b| (b.x, b.y)), before.map(|b| (b.x, b.y)));
    }

    #[test]
    fn ball_bounces_off_side_wall() {
        let mut g = Game::at_level(1, 0);
        g.phase = Phase::Play;
        g.balls = [None; MAX_BALLS];
        g.balls[0] = Some(Ball { x: BALL_R + 1, y: 100 * SUB, vx: -VY, vy: 0 });
        g.tick();
        assert!(g.lead().map_or(false, |b| b.vx > 0));
    }
}

#[cfg(test)]
mod seed_sweep {
    use super::*;

    #[test]
    fn bot_wins_many_seeds() {
        for seed in 1..=40u32 {
            let mut g = Game::new(seed);
            g.input(Cmd::Fire);
            for _ in 0..400_000 {
                if matches!(g.phase, Phase::Won | Phase::Over) {
                    break;
                }
                autoplay(&mut g);
            }
            assert_eq!(g.phase, Phase::Won, "seed {seed} bloccato al livello {}", g.level + 1);
        }
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    #[test]
    fn save_then_resume_keeps_level_and_score() {
        let mut g = Game::at_level(5, 2);
        g.input(Cmd::Fire);
        g.score = 300;
        g.input(Cmd::Pause);
        g.input(Cmd::Left);
        assert_eq!(g.phase, Phase::Title);
        let saved = g.save.unwrap();
        assert_eq!((saved.level, saved.score, saved.lives), (2, 300, LIVES));
        g.input(Cmd::Fire);
        assert_eq!((g.phase, g.level, g.score), (Phase::Ready, 2, 300));
        assert_eq!(g.cells, saved.cells);
        assert_eq!(g.menu_list().0[0], 4);
    }

    struct Mem(Option<[u8; BLOB_LEN]>);
    impl Storage for Mem {
        fn load(&self, out: &mut [u8]) -> usize {
            match self.0 {
                Some(b) => {
                    out[..BLOB_LEN].copy_from_slice(&b);
                    BLOB_LEN
                }
                None => 0,
            }
        }
        fn save(&mut self, data: &[u8]) -> bool {
            let mut b = [0u8; BLOB_LEN];
            b.copy_from_slice(&data[..BLOB_LEN]);
            self.0 = Some(b);
            true
        }
    }

    #[test]
    fn store_roundtrip_and_click_start() {
        let mut a = Game::new(1);
        a.best = [9, 8, 7, 6, 5];
        a.save = Some(Save { level: 1, score: 42, lives: 2, cells: a.cells });
        let mut m = Mem(None);
        assert!(a.save_to(&mut m));
        let mut b = Game::new(1);
        b.load_from(&m);
        assert_eq!(b.best, [9, 8, 7, 6, 5]);
        assert_eq!(b.save.unwrap().score, 42);
        // Con un salvataggio, CONTINUA è la prima voce: clic sulla riga 0 riprende.
        b.input(Cmd::Click(120, 50));
        assert_eq!((b.phase, b.level, b.score), (Phase::Ready, 1, 42));
    }

    #[test]
    fn click_is_scaled_to_logical_field() {
        assert_eq!(cmd_for(Event::Click { x: 400, y: 240 }, 800, 480), Cmd::Click(120, 67));
        assert_eq!(cmd_for(Event::Esc, 800, 480), Cmd::Esc);
    }

    #[test]
    fn esc_goes_back_from_scores() {
        let mut g = Game::new(1);
        g.input(Cmd::Right);
        g.input(Cmd::Right);
        g.input(Cmd::Fire);
        assert_eq!(g.sub, 2);
        g.input(Cmd::Esc);
        assert_eq!(g.sub, 0);
    }

    #[test]
    fn unlock_and_scoreboard_keep_order() {
        let mut g = Game::new(1);
        g.level = 0;
        g.unlock_next();
        assert_eq!(g.unlocked, 2);
        for s in [100, 500, 300, 50, 700, 20] {
            g.score = s;
            g.record();
        }
        assert_eq!(g.best, [700, 500, 300, 100, 50]);
    }
}
