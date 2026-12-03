//! Microkernel alimentazione nel simulatore: macchina a stati con transizioni ammesse.
//! Il meccanismo è qui; la politica (quando dormire) resta al monolite. Nessun hardware reale.
//! Regole: docs/resource-microkernels.md.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Status};

/// Manifest generico: stati minimi, su tutte le architetture. Dettagli per macchina: da verificare.
pub const POWER_MANIFEST: Manifest = Manifest {
    name: "power-generic",
    kind: Kind::Power,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: false,
    bytes: 1024,
    queue_depth: 4,
    deps: &[],
};

/// Punti percentuali sopra la soglia critica per tornare ad Active (isteresi): evita di
/// oscillare tra Sleep e Active quando la batteria sta proprio sulla soglia.
pub const HYSTERESIS_PCT: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Active,
    Idle,
    Sleep,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerError {
    /// Transizione non ammessa dalla tabella.
    Illegal,
    /// Batteria sotto la soglia critica (più l'isteresi): non si va ad Active.
    LowBattery,
}

impl State {
    fn idx(self) -> usize {
        self as usize
    }
}

pub struct Power {
    state: State,
    battery_pct: u8,
    critical_pct: u8,
    /// Tempo passato in ogni stato (unità del chiamante, es. ms), indice = `State`.
    residency: [u64; 4],
    transitions: u32,
}

impl Power {
    pub fn new(battery_pct: u8, critical_pct: u8) -> Self {
        Self {
            state: State::Off,
            battery_pct: battery_pct.min(100),
            critical_pct: critical_pct.min(100),
            residency: [0; 4],
            transitions: 0,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn battery(&self) -> u8 {
        self.battery_pct
    }

    /// Valori oltre 100 si limitano a 100 (lettura del sensore non affidabile).
    pub fn set_battery(&mut self, pct: u8) {
        self.battery_pct = pct.min(100);
    }

    /// Avanza il tempo: lo accumula nello stato corrente.
    pub fn tick(&mut self, dt: u64) {
        let r = &mut self.residency[self.state.idx()];
        *r = r.saturating_add(dt);
    }

    /// Tempo totale passato in `s`.
    pub fn residency(&self, s: State) -> u64 {
        self.residency[s.idx()]
    }

    pub fn transitions(&self) -> u32 {
        self.transitions
    }

    /// Soglia per entrare in Active: dall'avvio basta la soglia critica; per tornarci dal
    /// riposo serve anche l'isteresi.
    fn active_threshold(&self) -> u8 {
        if self.state == State::Off {
            self.critical_pct
        } else {
            self.critical_pct.saturating_add(HYSTERESIS_PCT)
        }
    }

    /// Consiglio per il monolite (la politica resta sua): con batteria critica, riposare.
    pub fn advise(&self) -> Option<State> {
        if self.battery_pct >= self.critical_pct {
            return None;
        }
        match self.state {
            State::Active => Some(State::Idle),
            State::Idle => Some(State::Sleep),
            State::Sleep | State::Off => None,
        }
    }

    /// Transizioni: Off→Active (avvio); Active↔Idle; Idle→Sleep; Sleep→Active; qualsiasi→Off.
    pub fn request(&mut self, to: State) -> Result<(), PowerError> {
        use State::*;
        let ok = matches!(
            (self.state, to),
            (Off, Active)
                | (Active, Idle)
                | (Idle, Active)
                | (Idle, Sleep)
                | (Sleep, Active)
                | (Active, Off)
                | (Idle, Off)
                | (Sleep, Off)
        );
        if !ok {
            return Err(PowerError::Illegal);
        }
        if to == Active && self.battery_pct < self.active_threshold() {
            return Err(PowerError::LowBattery);
        }
        self.state = to;
        self.transitions += 1;
        Ok(())
    }
}

impl Microkernel for Power {
    fn manifest(&self) -> Manifest {
        POWER_MANIFEST
    }
    /// Spento = fermo; ogni altro stato è pronto a ricevere richieste.
    fn status(&self) -> Status {
        if self.state == State::Off { Status::Stopped } else { Status::Ready }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isteresi_evita_oscillazioni_sulla_soglia() {
        let mut p = Power::new(80, 10);
        p.request(State::Active).unwrap();
        p.request(State::Idle).unwrap();
        p.request(State::Sleep).unwrap();
        p.set_battery(12); // sopra la soglia, ma dentro l'isteresi
        assert_eq!(p.request(State::Active), Err(PowerError::LowBattery));
        p.set_battery(15);
        assert!(p.request(State::Active).is_ok());
    }

    #[test]
    fn non_si_avvia_sotto_la_soglia_critica() {
        let mut p = Power::new(3, 5);
        assert_eq!(p.request(State::Active), Err(PowerError::LowBattery));
        assert_eq!(p.status(), Status::Stopped);
    }

    #[test]
    fn tempo_per_stato_e_transizioni() {
        let mut p = Power::new(90, 5);
        p.tick(7); // spento
        p.request(State::Active).unwrap();
        p.tick(100);
        p.request(State::Idle).unwrap();
        p.tick(40);
        p.tick(u64::MAX); // nessun overflow
        assert_eq!(p.residency(State::Off), 7);
        assert_eq!(p.residency(State::Active), 100);
        assert_eq!(p.residency(State::Idle), u64::MAX);
        assert_eq!(p.transitions(), 2);
    }

    #[test]
    fn consiglio_con_batteria_critica() {
        let mut p = Power::new(90, 10);
        p.request(State::Active).unwrap();
        assert_eq!(p.advise(), None);
        p.set_battery(4);
        assert_eq!(p.advise(), Some(State::Idle));
        p.request(State::Idle).unwrap();
        assert_eq!(p.advise(), Some(State::Sleep));
        p.set_battery(250);
        assert_eq!(p.battery(), 100);
    }
}
