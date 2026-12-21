//! Gioco di prova "scambio di byte". Due console (o una console e il PC) si scambiano 8 byte
//! e un controllo. Il codice è lo stesso per master e slave, ed è il modello di ciò che farebbe
//! una ROM del Game Boy: prima di ogni trasferimento si carica il byte da mandare, dopo si legge
//! quello ricevuto.
//!
//! Fasi: SYNC (il master manda 0xA5, lo slave 0x5A), DATA (8 byte), CHECK (somma dei propri byte),
//! poi DONE. In ogni trasferimento i due byte viaggiano insieme, quindi i due lati entrano in DATA
//! nello stesso scambio. Senza partner il master legge 0xFF e resta in SYNC.

pub const SYNC_MASTER: u8 = 0xA5;
pub const SYNC_SLAVE: u8 = 0x5A;
pub const PAYLOAD: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Master,
    Slave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Sync,
    Data(usize),
    Check,
    Done(Outcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// La somma dichiarata dal partner coincide con quella dei byte ricevuti.
    Match,
    Mismatch,
}

#[derive(Clone, Copy, Debug)]
pub struct Game {
    role: Role,
    phase: Phase,
    mine: [u8; PAYLOAD],
    theirs: [u8; PAYLOAD],
    /// Scambi in SYNC senza risposta (per decidere di rinunciare).
    pub sync_tries: u32,
}

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |a, &x| a.wrapping_add(x))
}

impl Game {
    pub fn new(role: Role, mine: [u8; PAYLOAD]) -> Self {
        Game { role, phase: Phase::Sync, mine, theirs: [0; PAYLOAD], sync_tries: 0 }
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    /// I byte ricevuti dal partner (validi a gioco finito).
    pub fn received(&self) -> &[u8; PAYLOAD] {
        &self.theirs
    }

    /// Byte da caricare in SB prima dello scambio.
    pub fn next_out(&self) -> u8 {
        match self.phase {
            Phase::Sync => match self.role {
                Role::Master => SYNC_MASTER,
                Role::Slave => SYNC_SLAVE,
            },
            Phase::Data(i) => self.mine[i],
            Phase::Check => sum(&self.mine),
            Phase::Done(_) => 0xFF,
        }
    }

    /// Byte ricevuto nello scambio appena finito.
    pub fn on_in(&mut self, b: u8) {
        self.phase = match self.phase {
            Phase::Sync => {
                let want = if self.role == Role::Master { SYNC_SLAVE } else { SYNC_MASTER };
                if b == want {
                    Phase::Data(0)
                } else {
                    self.sync_tries += 1;
                    Phase::Sync
                }
            }
            Phase::Data(i) => {
                self.theirs[i] = b;
                if i + 1 == PAYLOAD { Phase::Check } else { Phase::Data(i + 1) }
            }
            Phase::Check => Phase::Done(if b == sum(&self.theirs) { Outcome::Match } else { Outcome::Mismatch }),
            p @ Phase::Done(_) => p,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serial::{run, Serial};

    /// Un giro completo sul modello dei registri: carica SB, avvia, aspetta, leggi SB.
    fn exchange(gm: &mut Game, gs: Option<&mut Game>, m: &mut Serial, s: &mut Serial) {
        m.write_sb(gm.next_out());
        if let Some(g) = gs.as_deref() {
            s.write_sb(g.next_out());
            s.write_sc(0x80);
        }
        m.write_sc(0x81);
        run(m, if gs.is_some() { Some(s) } else { None }, 4096);
        gm.on_in(m.read_sb());
        if let Some(g) = gs {
            g.on_in(s.read_sb());
        }
    }

    #[test]
    fn due_console_si_scambiano_otto_byte() {
        let mut gm = Game::new(Role::Master, [1, 2, 3, 4, 5, 6, 7, 8]);
        let mut gs = Game::new(Role::Slave, [10, 20, 30, 40, 50, 60, 70, 80]);
        let (mut m, mut s) = (Serial::new(), Serial::new());
        let mut steps = 0;
        while !matches!(gm.phase(), Phase::Done(_)) {
            exchange(&mut gm, Some(&mut gs), &mut m, &mut s);
            steps += 1;
            assert!(steps < 20);
        }
        assert_eq!(steps, 1 + PAYLOAD + 1);
        assert_eq!(gm.phase(), Phase::Done(Outcome::Match));
        assert_eq!(gs.phase(), Phase::Done(Outcome::Match));
        assert_eq!(gm.received(), &[10, 20, 30, 40, 50, 60, 70, 80]);
        assert_eq!(gs.received(), &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn senza_partner_resta_in_sync() {
        let mut gm = Game::new(Role::Master, [0; PAYLOAD]);
        let (mut m, mut s) = (Serial::new(), Serial::new());
        for _ in 0..5 {
            exchange(&mut gm, None, &mut m, &mut s);
        }
        assert_eq!((gm.phase(), gm.sync_tries), (Phase::Sync, 5));
    }

    #[test]
    fn byte_rovinato_si_vede_nel_controllo() {
        let mut gm = Game::new(Role::Master, [1; PAYLOAD]);
        let mut gs = Game::new(Role::Slave, [2; PAYLOAD]);
        // Sync a mano, poi un byte del master arriva rovinato allo slave.
        let (a, b) = (gm.next_out(), gs.next_out());
        gm.on_in(b);
        gs.on_in(a);
        for i in 0..PAYLOAD {
            let (a, b) = (gm.next_out(), gs.next_out());
            gm.on_in(b);
            gs.on_in(if i == 3 { a ^ 0x10 } else { a });
        }
        let (a, b) = (gm.next_out(), gs.next_out());
        gm.on_in(b);
        gs.on_in(a);
        assert_eq!(gm.phase(), Phase::Done(Outcome::Match));
        assert_eq!(gs.phase(), Phase::Done(Outcome::Mismatch));
    }
}
