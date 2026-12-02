//! Alimentazione del telefono nel simulatore: schermo spento dopo inattività, sospensione,
//! sveglia per chiamata. Un blocco (wake lock) tiene il telefono sveglio durante la chiamata.
//! Tempi **da verificare** sul telefono reale. Nessun hardware. Regole: docs/phone.md.

/// Inattività prima dello spegnimento dello schermo (millisecondi).
pub const SCREEN_OFF_MS: u64 = 30_000;
/// Attività totale (schermo spento compreso) prima della sospensione: `SCREEN_OFF_MS` più questo.
pub const SUSPEND_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerState {
    Awake,
    ScreenOff,
    Suspended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    Touch,
    IncomingCall,
    Button,
}

pub struct PhonePower {
    state: PowerState,
    last_activity: u64,
    screen_off_ms: u64,
    suspend_ms: u64,
    /// Blocchi attivi: finché ce n'è uno il telefono non si spegne (es. chiamata in corso).
    locks: u8,
}

impl PhonePower {
    pub fn new(now: u64) -> Self {
        Self::with_timeouts(now, SCREEN_OFF_MS, SUSPEND_MS)
    }

    /// Tempi propri del dispositivo (es. tablet). Stessa logica, altri valori.
    pub fn with_timeouts(now: u64, screen_off_ms: u64, suspend_ms: u64) -> Self {
        PhonePower { state: PowerState::Awake, last_activity: now, screen_off_ms, suspend_ms, locks: 0 }
    }

    pub fn state(&self) -> PowerState {
        self.state
    }

    pub fn locks(&self) -> u8 {
        self.locks
    }

    pub fn take_lock(&mut self) {
        self.locks = self.locks.saturating_add(1);
    }

    pub fn release_lock(&mut self) {
        self.locks = self.locks.saturating_sub(1);
    }

    /// Un evento dell'utente o della rete sveglia il telefono e riparte il conto.
    pub fn wake(&mut self, now: u64, why: Wake) {
        let _ = why;
        self.state = PowerState::Awake;
        self.last_activity = now;
    }

    /// Da chiamare periodicamente. Ritorna il nuovo stato.
    pub fn tick(&mut self, now: u64) -> PowerState {
        let idle = now.saturating_sub(self.last_activity);
        if self.locks > 0 {
            if self.state == PowerState::Suspended {
                self.state = PowerState::ScreenOff;
            }
            return self.state;
        }
        // Lo stato dipende solo dall'inattività: anche dopo un blocco lungo si passa direttamente.
        self.state = if idle >= self.screen_off_ms + self.suspend_ms {
            PowerState::Suspended
        } else if idle >= self.screen_off_ms {
            PowerState::ScreenOff
        } else {
            PowerState::Awake
        };
        self.state
    }
}

/// Tablet (**da verificare**): più tempo prima di spegnere lo schermo, tipico di chi legge.
pub const TABLET_SCREEN_OFF_MS: u64 = 120_000;
pub const TABLET_SUSPEND_MS: u64 = 300_000;
