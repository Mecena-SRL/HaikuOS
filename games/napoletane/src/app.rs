//! Applicazione: menu principale, partita, riepiloghi, regole e punteggi. Stato e input puri
//! (no_std): il disegno è in `view`, la geometria in `layout`. Il tempo arriva da fuori (`now`, ms).

use crate::ai::Level;
use crate::card::{Card, CardSet};
use crate::game::{Config, GameKind, KINDS};
use crate::layout::{place, Layout, Place};
use crate::rules::{Event, Move, MoveList, Rules, MAX_PLAYERS};
use crate::session::{Need, Seat, Session};

/// Tasti logici (mappati da tastiera, pad del GBA o tocco).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    /// Torna al menu (pausa).
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Menu,
    Rules,
    Scores,
    Play,
    /// Riepilogo di fine mano.
    Summary,
    /// Fine partita.
    Final,
}

/// Durate delle animazioni (ms).
pub const PLACE_MS: u32 = 280;
pub const CAPTURE_MS: u32 = 720;
/// Parte di `CAPTURE_MS` in cui la carta vola sul tavolo; nel resto le prese vanno al mucchio.
pub const CAPTURE_FLY_MS: u32 = 300;
pub const TRICK_MS: u32 = 950;
pub const TRICK_HOLD_MS: u32 = 550;
pub const DEAL_STEP_MS: u32 = 70;
pub const DEAL_FLY_MS: u32 = 260;
/// Pausa prima della mossa dell'IA.
pub const AI_DELAY_MS: u32 = 420;
/// Durata dei messaggi ("Scopa!").
pub const BANNER_MS: u32 = 1400;

/// Animazione della mossa appena fatta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anim {
    pub ev: Event,
    pub start: u32,
    /// Posto relativo di chi ha giocato e (Briscola) di chi ha preso.
    pub from: u8,
    pub to: u8,
    /// Indice della carta nella mano prima della giocata e quante carte c'erano.
    pub hand_i: u8,
    pub hand_k: u8,
}

impl Anim {
    pub fn duration(&self) -> u32 {
        match self.ev {
            Event::Placed { .. } | Event::TrickCard { .. } => PLACE_MS,
            Event::Captured { .. } => CAPTURE_MS,
            Event::TrickWon { .. } => TRICK_MS,
        }
    }
    pub fn done(&self, now: u32) -> bool {
        now >= self.start + self.duration()
    }
}

/// Voci del menu principale.
pub const MENU_ITEMS: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Resume,
    New,
    Kind,
    Players,
    Humans,
    Level,
    Rules,
    Scores,
}

/// Punteggi tenuti in memoria per ciascun gioco.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Records {
    pub played: [u16; 4],
    /// Partite vinte dalla squadra del giocatore 0 (l'umano principale).
    pub won: [u16; 4],
    pub hands: [u16; 4],
    /// Miglior mano del giocatore 0 (punti), per i giochi di presa.
    pub best: [u16; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Banner {
    Scopa(u8),
    AssoPigliaTutto(u8),
    Trick(u8, u8),
    Rejected,
}

pub struct App {
    pub screen: Screen,
    pub kind: GameKind,
    pub players: u8,
    pub humans: u8,
    pub level: Level,
    pub sel: usize,
    pub rules_page: usize,
    pub session: Option<Session>,
    pub records: Records,
    /// Carta selezionata nella mano (indice nell'ordine della mano).
    pub hand_sel: usize,
    /// Prese possibili per la carta scelta, quando sono più d'una.
    pub options: MoveList,
    pub choosing: bool,
    pub opt_sel: usize,
    pub anim: Option<Anim>,
    /// Inizio della distribuzione in corso e contatore visto.
    pub deal_start: u32,
    pub deal_from: u8,
    seen_deals: u8,
    seen_hand: u16,
    pub last_move: u32,
    pub banner: Option<(Banner, u32)>,
    /// Carte della presa in corso (Briscola) per posto assoluto.
    pub trick: [Option<Card>; MAX_PLAYERS],
    pub now: u32,
    pub seed: u32,
}

impl Default for App {
    fn default() -> Self {
        Self::new(1)
    }
}

impl App {
    pub fn new(seed: u32) -> App {
        App {
            screen: Screen::Menu,
            kind: GameKind::Scopa,
            players: 2,
            humans: 1,
            level: Level::Medio,
            sel: 0,
            rules_page: 0,
            session: None,
            records: Records::default(),
            hand_sel: 0,
            options: MoveList::new(),
            choosing: false,
            opt_sel: 0,
            anim: None,
            deal_start: 0,
            deal_from: 0,
            seen_deals: 0,
            seen_hand: 0,
            last_move: 0,
            banner: None,
            trick: [None; MAX_PLAYERS],
            now: 0,
            seed,
        }
    }

    /// Voci del menu nell'ordine mostrato.
    pub fn items(&self) -> ([Item; 8], usize) {
        let mut v = [Item::New; 8];
        let mut k = 0;
        if self.session.as_ref().is_some_and(|s| s.need() != Need::Finished) {
            v[k] = Item::Resume;
            k += 1;
        }
        for it in [Item::New, Item::Kind, Item::Players, Item::Humans, Item::Level, Item::Rules, Item::Scores] {
            v[k] = it;
            k += 1;
        }
        (v, k)
    }

    pub fn item(&self) -> Item {
        let (v, k) = self.items();
        v[self.sel.min(k - 1)]
    }

    fn fix_players(&mut self) {
        self.players = self.kind.fit_players(self.players as usize) as u8;
        self.humans = self.humans.clamp(1, self.players);
    }

    /// Avvia una nuova partita con le impostazioni del menu.
    pub fn new_match(&mut self) {
        self.fix_players();
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let cfg = Config::new(self.kind, self.players as usize, self.seed);
        let mut seats = [Seat::Ai(self.level); MAX_PLAYERS];
        // Umani: posto 0 e, per il gioco a turni, i successivi; a coppie il compagno (posto 2) prima.
        let order: [usize; 4] = if self.players == 4 { [0, 2, 1, 3] } else { [0, 1, 2, 3] };
        for &p in order.iter().take(self.humans as usize) {
            seats[p] = Seat::Human;
        }
        self.session = Some(Session::new(cfg, seats));
        self.screen = Screen::Play;
        self.reset_hand_view();
    }

    fn reset_hand_view(&mut self) {
        self.anim = None;
        self.trick = [None; MAX_PLAYERS];
        self.choosing = false;
        self.hand_sel = 0;
        self.deal_start = self.now;
        self.deal_from = 0;
        self.seen_deals = self.session.as_ref().map_or(0, |s| s.m.game.deals());
        self.seen_hand = self.session.as_ref().map_or(0, |s| s.m.hand_no);
        self.last_move = self.now;
    }

    /// Posto (assoluto) che si vede in basso: chi guarda, altrimenti il prossimo umano, altrimenti 0.
    pub fn bottom(&self) -> usize {
        let Some(s) = &self.session else { return 0 };
        if let Some(v) = s.viewer {
            return v as usize;
        }
        if let Need::Cover(p) = s.need() {
            return p as usize;
        }
        s.seats[..s.players()].iter().position(|x| *x == Seat::Human).unwrap_or(0)
    }

    /// Posto relativo (0 = in basso) del giocatore assoluto `p`.
    pub fn rel(&self, p: usize) -> usize {
        let n = self.session.as_ref().map_or(2, |s| s.players());
        (p + n - self.bottom()) % n
    }

    pub fn place_of(&self, p: usize) -> Place {
        let n = self.session.as_ref().map_or(2, |s| s.players());
        place(n, self.rel(p))
    }

    pub fn animating(&self) -> bool {
        self.anim.is_some_and(|a| !a.done(self.now)) || self.dealing()
    }

    /// Distribuzione in corso (le carte volano dal mazzo).
    pub fn dealing(&self) -> bool {
        let Some(s) = &self.session else { return false };
        let cards: u32 = (0..s.players()).map(|p| s.m.game.hand(p).len()).sum();
        self.now < self.deal_start + DEAL_STEP_MS * cards + DEAL_FLY_MS
    }

    /// Mossa dell'umano: prese possibili con la carta selezionata.
    fn human_options(&mut self) {
        let Some(s) = &self.session else { return };
        let p = s.m.game.current();
        let Some(c) = s.m.game.hand(p).nth(self.hand_sel) else { return };
        let mut all = MoveList::new();
        s.m.game.legal(&mut all);
        self.options.clear();
        for m in all.with_card(c) {
            self.options.push(*m);
        }
    }

    fn record_move(&mut self, before_hand: CardSet, ev: Event) {
        let s = self.session.as_ref().unwrap();
        let p = ev.player() as usize;
        let hand_i = before_hand.index_of(ev.card()).unwrap_or(0) as u8;
        let to = match ev {
            Event::TrickWon { winner, .. } => self.rel(winner as usize) as u8,
            _ => self.rel(p) as u8,
        };
        match ev {
            Event::TrickCard { player, card } => self.trick[player as usize] = Some(card),
            Event::TrickWon { player, card, .. } => self.trick[player as usize] = Some(card),
            Event::Captured { player, scopa: true, .. } => self.banner = Some((Banner::Scopa(player), self.now)),
            Event::Captured { player, all: true, .. } => self.banner = Some((Banner::AssoPigliaTutto(player), self.now)),
            _ => {}
        }
        if let Event::TrickWon { winner, points, .. } = ev {
            self.banner = Some((Banner::Trick(winner, points), self.now));
        }
        self.anim = Some(Anim { ev, start: self.now, from: self.rel(p) as u8, to, hand_i, hand_k: before_hand.len() as u8 });
        self.last_move = self.now;
        // Nuova distribuzione: le carte partono dopo l'animazione della mossa.
        let d = s.m.game.deals();
        if d != self.seen_deals && s.m.hand_no == self.seen_hand {
            self.seen_deals = d;
            self.deal_start = self.now + self.anim.unwrap().duration();
            self.deal_from = 0;
        }
        if s.m.game.over() {
            self.screen = Screen::Summary;
        }
        let k = s.m.game.hand(s.m.game.current()).len() as usize;
        self.hand_sel = self.hand_sel.min(k.saturating_sub(1));
    }

    fn play_human(&mut self, m: Move) {
        let Some(s) = self.session.as_mut() else { return };
        let p = s.m.game.current();
        let before = s.m.game.hand(p);
        match s.play_human(m) {
            Ok(ev) => {
                self.choosing = false;
                self.record_move(before, ev);
            }
            Err(_) => self.banner = Some((Banner::Rejected, self.now)),
        }
    }

    /// Avanza il tempo: fa giocare l'IA quando le animazioni sono finite.
    pub fn tick(&mut self, now: u32) {
        self.now = now;
        if let Some((_, t)) = self.banner {
            if now >= t + BANNER_MS {
                self.banner = None;
            }
        }
        if let Some(a) = self.anim {
            if a.done(now) {
                if matches!(a.ev, Event::TrickWon { .. }) {
                    self.trick = [None; MAX_PLAYERS];
                }
                self.anim = None;
            }
        }
        if self.screen != Screen::Play || self.animating() || now < self.last_move + AI_DELAY_MS {
            return;
        }
        let Some(s) = self.session.as_mut() else { return };
        if let Need::Ai(p) = s.need() {
            let before = s.m.game.hand(p as usize);
            if let Some((_, ev)) = s.step_ai() {
                self.record_move(before, ev);
            }
        }
    }

    pub fn key(&mut self, k: Key) {
        match self.screen {
            Screen::Menu => self.menu_key(k),
            Screen::Rules => match k {
                Key::Left | Key::Up => self.rules_page = (self.rules_page + KINDS.len() - 1) % KINDS.len(),
                Key::Right | Key::Down => self.rules_page = (self.rules_page + 1) % KINDS.len(),
                _ => self.screen = Screen::Menu,
            },
            Screen::Scores => self.screen = Screen::Menu,
            Screen::Play => self.play_key(k),
            Screen::Summary => {
                if matches!(k, Key::Ok) && !self.animating() {
                    self.next_hand();
                } else if k == Key::Menu {
                    self.screen = Screen::Menu;
                }
            }
            Screen::Final => {
                if matches!(k, Key::Ok | Key::Back | Key::Menu) {
                    self.screen = Screen::Menu;
                    self.sel = 0;
                }
            }
        }
    }

    fn next_hand(&mut self) {
        let Some(s) = self.session.as_mut() else { return };
        let kind = s.m.cfg.kind as usize;
        let human_side = crate::rules::side_of(s.players(), 0);
        // Statistiche della mano appena chiusa.
        let (pts, _) = s.m.game.hand_points();
        self.records.hands[kind] += 1;
        self.records.best[kind] = self.records.best[kind].max(pts[human_side]);
        if s.need() == Need::Finished {
            self.records.played[kind] += 1;
            if s.m.winner() == Some(human_side) {
                self.records.won[kind] += 1;
            }
            self.screen = Screen::Final;
        } else {
            s.confirm();
            self.screen = Screen::Play;
            self.reset_hand_view();
        }
    }

    fn menu_key(&mut self, k: Key) {
        let (_, n) = self.items();
        match k {
            Key::Up => self.sel = (self.sel + n - 1) % n,
            Key::Down => self.sel = (self.sel + 1) % n,
            Key::Left | Key::Right => {
                let d: i32 = if k == Key::Left { -1 } else { 1 };
                match self.item() {
                    Item::Kind => {
                        self.kind = KINDS[(self.kind as i32 + d).rem_euclid(KINDS.len() as i32) as usize];
                        self.fix_players();
                    }
                    Item::Players => {
                        let mut p = self.players as i32;
                        loop {
                            p = (p - 2 + d).rem_euclid(3) + 2;
                            if self.kind.players_ok(p as usize) {
                                break;
                            }
                        }
                        self.players = p as u8;
                        self.fix_players();
                    }
                    Item::Humans => self.humans = ((self.humans as i32 - 1 + d).rem_euclid(self.players as i32) + 1) as u8,
                    Item::Level => self.level = Level::from_index((self.level as i32 + d).rem_euclid(3) as u8),
                    _ => {}
                }
            }
            Key::Ok => match self.item() {
                Item::Resume => {
                    self.screen = if self.session.as_ref().is_some_and(|s| s.m.game.over()) { Screen::Summary } else { Screen::Play };
                }
                Item::New => self.new_match(),
                Item::Rules => {
                    self.rules_page = self.kind as usize;
                    self.screen = Screen::Rules;
                }
                Item::Scores => self.screen = Screen::Scores,
                _ => self.menu_key(Key::Right),
            },
            Key::Back | Key::Menu => {
                if self.session.as_ref().is_some_and(|s| s.need() != Need::Finished) {
                    self.menu_key_resume();
                }
            }
        }
    }

    fn menu_key_resume(&mut self) {
        self.screen = if self.session.as_ref().is_some_and(|s| s.m.game.over()) { Screen::Summary } else { Screen::Play };
    }

    fn play_key(&mut self, k: Key) {
        if k == Key::Menu {
            self.screen = Screen::Menu;
            self.sel = 0;
            return;
        }
        let busy = self.animating();
        let Some(s) = self.session.as_mut() else { return };
        match s.need() {
            Need::Cover(_) => {
                if k == Key::Ok {
                    s.confirm();
                    self.hand_sel = 0;
                }
            }
            Need::Human(p) => {
                if busy {
                    return;
                }
                let n = s.m.game.hand(p as usize).len() as usize;
                if self.choosing {
                    let m = self.options.len();
                    match k {
                        Key::Left | Key::Up => self.opt_sel = (self.opt_sel + m - 1) % m,
                        Key::Right | Key::Down => self.opt_sel = (self.opt_sel + 1) % m,
                        Key::Ok => {
                            let mv = self.options.as_slice()[self.opt_sel];
                            self.play_human(mv);
                        }
                        Key::Back => self.choosing = false,
                        Key::Menu => {}
                    }
                    return;
                }
                match k {
                    Key::Left => self.hand_sel = (self.hand_sel + n - 1) % n.max(1),
                    Key::Right => self.hand_sel = (self.hand_sel + 1) % n.max(1),
                    Key::Ok => self.choose_card(),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Conferma la carta selezionata: gioca subito o apre la scelta della presa.
    fn choose_card(&mut self) {
        self.human_options();
        match self.options.len() {
            0 => {}
            1 => {
                let mv = self.options.as_slice()[0];
                self.play_human(mv);
            }
            _ => {
                self.choosing = true;
                self.opt_sel = 0;
            }
        }
    }

    /// Tocco o clic in pixel su uno schermo `w`×`h`.
    pub fn click(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let l = Layout::new(w, h);
        match self.screen {
            Screen::Play => {
                let Some(s) = &self.session else { return };
                match s.need() {
                    Need::Cover(_) => self.key(Key::Ok),
                    Need::Human(p) => {
                        if self.choosing {
                            // Clic su una carta del tavolo: la prima presa che la contiene.
                            let table = s.m.game.table();
                            let k = table.len() as usize;
                            for (i, c) in table.iter().enumerate() {
                                if l.table_card(i, k).contains(x, y) {
                                    if let Some(j) = self.options.as_slice().iter().position(|m| m.take.contains(c)) {
                                        self.opt_sel = j;
                                        self.key(Key::Ok);
                                    }
                                    return;
                                }
                            }
                            self.choosing = false;
                            return;
                        }
                        let k = s.m.game.hand(p as usize).len() as usize;
                        // Dall'ultima: le carte di destra stanno sopra.
                        for i in (0..k).rev() {
                            if l.hand_card(Place::Bottom, i, k).contains(x, y) {
                                if self.hand_sel == i {
                                    self.key(Key::Ok);
                                } else {
                                    self.hand_sel = i;
                                }
                                return;
                            }
                        }
                    }
                    _ => {}
                }
            }
            Screen::Menu => {
                let p = l.panel();
                let row = menu_row_h(&l);
                let (_, n) = self.items();
                let top = p.y + row * 2;
                if x >= p.x && x < p.x + p.w && y >= top {
                    let i = ((y - top) / row) as usize;
                    if i < n {
                        if self.sel == i {
                            self.key(Key::Ok);
                        } else {
                            self.sel = i;
                        }
                    }
                }
            }
            _ => self.key(Key::Ok),
        }
    }
}

/// Altezza di una riga del menu.
pub fn menu_row_h(l: &Layout) -> i32 {
    l.panel().h / 11
}

/// Testo delle regole per gioco (righe brevi; `docs/napoletane.md` ha la versione completa).
pub fn rules_text(k: GameKind) -> &'static [&'static str] {
    match k {
        GameKind::Scopa => &[
            "2, 3 o 4 giocatori (in 4: coppie). 3 carte a testa, 4 in tavola.",
            "Si cala una carta: prende la carta dello stesso valore, se c'è;",
            "altrimenti una combinazione che somma al suo valore. Prendere è obbligatorio.",
            "Fante 8, Cavallo 9, Re 10. Svuotare il tavolo è scopa: un punto.",
            "L'ultima presa non vale scopa; il tavolo rimasto va a chi ha preso per ultimo.",
            "Punti: carte (più di 20), denari, settebello, primiera, scope.",
            "Primiera: miglior carta per seme, 7=21 6=18 A=16 5=15 4=14 3=13 2=12 figure=10.",
            "Con tre re in tavola all'inizio si rimescola. Si vince a 11.",
        ],
        GameKind::Scopone => &[
            "Scopone scientifico: 4 giocatori, coppie di fronte.",
            "10 carte a testa, nessuna in tavola. Le prese sono quelle della Scopa.",
            "Punti: carte, denari, settebello, primiera, scope e napola.",
            "Napola: asso, due e tre di denari valgono 3 punti,",
            "più uno per ogni denaro consecutivo (4, 5, ...).",
            "Si vince a 21.",
        ],
        GameKind::Briscola => &[
            "2 giocatori, o 4 in coppie. Tre carte a testa.",
            "La carta scoperta sotto il mazzo è la briscola: il suo seme vince sugli altri.",
            "Non c'è obbligo di rispondere al seme.",
            "Prende la briscola più alta, altrimenti la più alta del seme di uscita.",
            "Ordine: Asso, Tre, Re, Cavallo, Fante, 7, 6, 5, 4, 2.",
            "Punti: Asso 11, Tre 10, Re 4, Cavallo 3, Fante 2. Totale 120.",
            "Chi prende pesca per primo ed esce. Vince la mano chi supera 60.",
            "La partita è al meglio delle mani: vince chi ne vince 2.",
        ],
        GameKind::AssoPigliaTutto => &[
            "Si gioca come la Scopa, da 2 a 4 giocatori.",
            "L'asso calato prende tutte le carte del tavolo, ma non vale scopa.",
            "Su tavolo vuoto l'asso resta giù: lo prende solo un altro asso.",
            "Gli assi in tavola non entrano nelle somme.",
            "Un asso nella tavola iniziale fa rimescolare.",
            "Punti come la Scopa. Si vince a 11.",
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_until_human(a: &mut App, t: &mut u32) {
        for _ in 0..2000 {
            *t += 50;
            a.tick(*t);
            let s = a.session.as_ref().unwrap();
            if matches!(s.need(), Need::Human(_)) && !a.animating() || a.screen != Screen::Play {
                return;
            }
        }
        panic!("l'IA non lascia il turno");
    }

    #[test]
    fn menu_changes_settings() {
        let mut a = App::new(3);
        assert_eq!(a.item(), Item::New);
        a.key(Key::Down);
        assert_eq!(a.item(), Item::Kind);
        a.key(Key::Right);
        assert_eq!(a.kind, GameKind::Scopone);
        assert_eq!(a.players, 4);
        a.key(Key::Right);
        assert_eq!(a.kind, GameKind::Briscola);
        a.key(Key::Down);
        a.key(Key::Right);
        assert_eq!(a.players, 2, "la Briscola salta i 3 giocatori");
        a.key(Key::Down);
        a.key(Key::Down);
        a.key(Key::Left);
        assert_eq!(a.level, Level::Facile);
        a.key(Key::Down);
        a.key(Key::Ok);
        assert_eq!(a.screen, Screen::Rules);
        assert_eq!(a.rules_page, GameKind::Briscola as usize);
        a.key(Key::Back);
        a.key(Key::Down);
        a.key(Key::Ok);
        assert_eq!(a.screen, Screen::Scores);
    }

    #[test]
    fn play_a_whole_match_with_keys() {
        for kind in KINDS {
            let mut a = App::new(kind as u32 + 10);
            a.kind = kind;
            a.players = kind.fit_players(2) as u8;
            a.new_match();
            let mut t = 0;
            let mut guard = 0;
            while a.screen != Screen::Final {
                guard += 1;
                assert!(guard < 5000, "{} {:?} {:?} choosing={} anim={:?} t={}", kind.name(), a.screen, a.session.as_ref().unwrap().need(), a.choosing, a.anim, t);
                match a.screen {
                    Screen::Play => {
                        run_until_human(&mut a, &mut t);
                        if a.screen == Screen::Play {
                            a.key(Key::Right);
                            a.key(Key::Ok);
                            if a.choosing {
                                a.key(Key::Right);
                                a.key(Key::Ok);
                            }
                            assert!(!a.choosing);
                        }
                    }
                    Screen::Summary => {
                        t += 2000;
                        a.tick(t);
                        a.key(Key::Ok);
                    }
                    s => panic!("schermata inattesa {s:?}"),
                }
            }
            assert_eq!(a.records.played[kind as usize], 1);
            a.key(Key::Ok);
            assert_eq!(a.screen, Screen::Menu);
            assert_eq!(a.item(), Item::New, "nessuna partita da riprendere");
        }
    }

    #[test]
    fn hotseat_cover_through_app() {
        let mut a = App::new(5);
        a.kind = GameKind::Scopa;
        a.players = 2;
        a.humans = 2;
        a.new_match();
        let s = a.session.as_ref().unwrap();
        assert!(matches!(s.need(), Need::Cover(0)));
        a.key(Key::Right); // ignorato finché coperto
        a.key(Key::Ok);
        assert!(matches!(a.session.as_ref().unwrap().need(), Need::Human(0)));
        assert_eq!(a.bottom(), 0);
        a.tick(5000);
        a.key(Key::Ok);
        if a.choosing {
            a.key(Key::Ok);
        }
        assert!(matches!(a.session.as_ref().unwrap().need(), Need::Cover(1)));
        assert_eq!(a.bottom(), 1, "il tavolo ruota verso il prossimo giocatore");
    }

    #[test]
    fn click_selects_then_plays() {
        let mut a = App::new(9);
        a.new_match();
        let mut t = 0;
        run_until_human(&mut a, &mut t);
        let l = Layout::new(1280, 720);
        let s = a.session.as_ref().unwrap();
        let p = s.m.game.current();
        let k = s.m.game.hand(p).len() as usize;
        let r = l.hand_card(Place::Bottom, k - 1, k);
        let (cx, cy) = r.center();
        a.click(cx, cy, 1280, 720);
        assert_eq!(a.hand_sel, k - 1);
        a.click(cx, cy, 1280, 720);
        let played = a.choosing || a.session.as_ref().unwrap().m.game.hand(p).len() as usize == k - 1;
        assert!(played);
    }
}
