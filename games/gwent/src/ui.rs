//! La partita in corso (run, IA, messaggi), comune al programma del PC e all'app in finestra. Chi la
//! include dà `mazzo_giocatore` e `salva`.
use super::{mazzo_giocatore, salva};
use alloc::format;
use alloc::string::{String, ToString};
use gwent::cards::DECK_B;
use gwent::run::{Run, Stato};
use gwent::{ai, Act, Event, Game, Round};

/// Stato di gioco più selezione, riga di stato, seme e conferma del passaggio.
pub struct Ui {
    pub g: Game,
    pub cur: usize,
    pub msg: String,
    seed: u32,
    confirm: bool,
    /// Run in corso: sfide, denaro e jolly.
    pub run: Run,
    /// Livello IA: 0 facile, 1 normale, 2 difficile.
    pub livello: u8,
}

fn round_text(r: Round) -> String {
    let who = if r.winner == 0 { "Hai vinto il round." } else { "Vince l'avversario." };
    format!("Round: tu {} - avv {}. {}", r.pts[0], r.pts[1], who)
}

/// Testo per un evento; vuoto se non c'è nulla da dire.
pub fn note(ev: Event) -> String {
    match ev {
        Event::Continue => String::new(),
        Event::Round(r) => round_text(r),
        Event::MatchWon(0) => "Hai vinto la partita!".to_string(),
        Event::MatchWon(_) => "Ha vinto l'avversario.".to_string(),
    }
}

pub const HELP: &str = "REGOLE
- Ogni turno giochi una carta o passi. Il round finisce quando passano entrambi.
- Vince il round chi ha piu potenza sul tabellone. Pareggio: vince chi non apre.
- Primo a 2 round vince la partita. Chi perde un round apre il successivo.
- Spia: va nella fila avversaria, pesca 2, i suoi punti vanno all'avversario.
- Guaritore: riporta in mano l'unita piu forte del cimitero.
- Stendardo e Trombettiere: +1 alle unita della loro fila.
- Corno: raddoppia le unita della sua fila.
- Scorch: distrugge l'unita piu forte del tabellone.
- Gelo e Nebbia: la fila colpita scende a potenza 1. Sereno toglie il meteo.
- Schieramento: giocando una carta del gruppo pesca dal mazzo gli altri.
RUN: vinci le sfide (4 in tutto) e compra jolly nel negozio a fine partita (c 0 / c 1, 2 denari).
Sprone: +1 moltiplicatore alla fila con 3 carte. Scudo di brina: il gelo non colpisce la tua fila.";

impl Ui {
    pub fn new(seed: u32) -> Self {
        let run = Run::new(seed);
        let mut g = Game::with_decks(seed, &mazzo_giocatore(), &DECK_B);
        run.applica(&mut g);
        let mut ui = Ui { g, cur: 0, msg: String::new(), seed, confirm: false, run, livello: 1 };
        ui.ai_turns();
        ui
    }

    /// Compra il jolly in vendita in posizione `slot` (solo a partita finita).
    pub fn compra(&mut self, slot: usize) {
        if self.g.over.is_none() {
            self.msg = "Il negozio si apre a fine partita.".to_string();
        } else if self.run.compra(slot) {
            salva(&self.run);
            self.msg = "Jolly acquistato.".to_string();
        } else {
            self.msg = "Non puoi comprare: denaro insufficiente, slot pieni o vuoto.".to_string();
        }
    }

    /// Nuova partita: se hai vinto la sfida avanzi nella run, se hai perso la run ricomincia.
    pub fn restart(&mut self) {
        let s = self.seed.wrapping_mul(1103515245).wrapping_add(12345) | 1;
        let mut run = self.run;
        let mut msg = String::new();
        match self.g.over {
            Some(0) => match run.vinci_sfida() {
                Stato::Completata => {
                    msg = "Run completata! Nuova run.".to_string();
                    run = Run::new(s);
                }
                Stato::Prossima => msg = format!("Sfida {} di 4 vinta. Denaro: {}.", run.stage, run.money),
            },
            Some(_) => {
                msg = "Run persa. Nuova run.".to_string();
                run = Run::new(s);
            }
            None => {}
        }
        let livello = self.livello;
        *self = Ui::new(s);
        self.run = run;
        self.livello = livello;
        self.msg = msg;
        self.run.applica(&mut self.g);
        salva(&self.run);
    }

    /// Fa giocare l'avversario finché non tocca a te o la partita finisce.
    pub fn ai_turns(&mut self) {
        while self.g.over.is_none() && self.g.turn == 1 {
            let a = ai::choose_at(&self.g, 1, self.livello);
            if a == Act::Pass {
                self.msg = "L'avversario passa.".to_string();
            }
            if let Some(ev) = self.g.act(1, a) {
                let m = note(ev);
                if !m.is_empty() {
                    self.msg = m;
                }
            }
        }
        let n = self.g.side[0].hand.n as usize;
        self.cur = self.cur.min(n.saturating_sub(1));
    }

    /// Gioca la carta selezionata, o passa se la mano è vuota.
    pub fn play_cur(&mut self) -> bool {
        let n = self.g.side[0].hand.n as usize;
        if n == 0 { self.human(Act::Pass) } else { self.human(Act::Play(self.cur)) }
    }

    /// Mossa tua. Passare in svantaggio richiede una seconda conferma.
    pub fn human(&mut self, a: Act) -> bool {
        if self.g.turn != 0 || self.g.over.is_some() {
            return false;
        }
        if a == Act::Pass && self.g.score(0) < self.g.score(1) && !self.confirm {
            self.confirm = true;
            self.msg = "Passando perdi il round. Premi di nuovo P per confermare.".to_string();
            return true;
        }
        self.confirm = false;
        let Some(ev) = self.g.act(0, a) else { return false };
        self.msg = if a == Act::Pass { "Hai passato.".to_string() } else { String::new() };
        let m = note(ev);
        if !m.is_empty() {
            self.msg = m;
        }
        self.ai_turns();
        true
    }
}
