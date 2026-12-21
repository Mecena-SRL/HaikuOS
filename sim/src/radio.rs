//! Microkernel radio del telefono nel simulatore: macchina a stati di attach e registrazione.
//! Il modem è dietro il trait `Baseband` ed è una scatola nera: dal modem entrano solo eventi
//! tipizzati, non esistono comandi grezzi (AT) né firmware. Nessun hardware reale.
//! Regole: docs/telefono-radio-sim.md. Nessun heap.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Status};
use haiku_mk::Queue;

pub const RADIO_MANIFEST: Manifest = Manifest {
    name: "radio-baseband-filtrato",
    kind: Kind::Radio,
    archs: &[Arch::Arm64],
    required: false,
    bytes: 16 * 1024,
    queue_depth: 8,
    // Senza SIM non c'è attach (salvo chiamate di emergenza: da verificare).
    deps: &[Kind::Sim],
};

/// Eventi che il modem può riportare. Gli unici che entrano nel microkernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    PowerOn,
    PowerOff,
    SimReady,
    SimMissing,
    /// Rete trovata: inizia l'attach.
    Found,
    /// Attach riuscito, in rete di casa o in roaming.
    Attached(Reg),
    /// Rete rifiutata, con codice causa.
    Rejected(u8),
    /// Rete persa.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    Home,
    Roaming,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    /// Modem acceso ma senza SIM.
    NoSim,
    Searching,
    Attaching,
    Registered(Reg),
    /// Rete rifiutata, con causa. Esce solo con spegnimento.
    Denied(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioError {
    /// Evento non previsto nello stato attuale: stato invariato.
    Transition,
    Backend,
    Full,
    /// Microkernel fermato: accetta solo lo spegnimento.
    Stopped,
}

/// Il modem. Nessun metodo per inviare comandi grezzi: solo accensione e lettura di eventi.
pub trait Baseband {
    fn set_power(&mut self, on: bool) -> Result<(), RadioError>;
    fn poll(&mut self) -> Option<Event>;
}

pub struct Radio<B: Baseband> {
    backend: B,
    state: State,
    stopped: bool,
}

/// Limite di eventi letti per chiamata a `pump`: un modem che non smette non blocca il monolite.
const PUMP_MAX: usize = 64;

impl<B: Baseband> Radio<B> {
    pub fn new(backend: B) -> Self {
        Radio { backend, state: State::Off, stopped: false }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Transizione pura. Evento non previsto: errore e stato invariato.
    pub fn apply(&mut self, e: Event) -> Result<State, RadioError> {
        if self.stopped && e != Event::PowerOff {
            return Err(RadioError::Stopped);
        }
        let next = match (self.state, e) {
            (_, Event::PowerOff) => State::Off,
            (State::Off, Event::PowerOn) => State::Searching,
            (State::Off, _) => return Err(RadioError::Transition),
            (State::NoSim, Event::SimReady) => State::Searching,
            (_, Event::SimMissing) => State::NoSim,
            (State::Searching, Event::Found) => State::Attaching,
            (State::Attaching, Event::Attached(r)) => State::Registered(r),
            (State::Attaching, Event::Rejected(c)) => State::Denied(c),
            (State::Registered(_), Event::Lost) => State::Searching,
            _ => return Err(RadioError::Transition),
        };
        self.state = next;
        Ok(next)
    }

    /// Accende o spegne il modem. Lo stato cambia solo quando il modem riporta l'evento.
    pub fn power(&mut self, on: bool) -> Result<(), RadioError> {
        self.backend.set_power(on)
    }

    /// Legge gli eventi del modem e li applica. Ritorna (applicati, scartati).
    pub fn pump(&mut self) -> (usize, usize) {
        let (mut ok, mut bad) = (0, 0);
        for _ in 0..PUMP_MAX {
            let Some(e) = self.backend.poll() else { break };
            match self.apply(e) {
                Ok(_) => ok += 1,
                Err(_) => bad += 1,
            }
        }
        (ok, bad)
    }

    /// Ferma il microkernel: modem spento, nessun evento accettato finché non si riavvia.
    pub fn stop(&mut self) -> Result<(), RadioError> {
        self.backend.set_power(false)?;
        self.state = State::Off;
        self.stopped = true;
        Ok(())
    }
}

impl<B: Baseband> Microkernel for Radio<B> {
    fn manifest(&self) -> Manifest {
        RADIO_MANIFEST
    }
    fn status(&self) -> Status {
        if self.stopped {
            Status::Stopped
        } else {
            Status::Ready
        }
    }
}

/// Modem finto per test e simulatore: eventi in coda fissa, nessun firmware.
pub struct FakeBaseband {
    power: bool,
    events: Queue<Event, 8>,
}

impl FakeBaseband {
    pub fn new() -> Self {
        FakeBaseband { power: false, events: Queue::new(8) }
    }

    /// Simula un evento del modem.
    pub fn push(&mut self, e: Event) -> Result<(), RadioError> {
        self.events.push(e).map_err(|_| RadioError::Full)
    }

    pub fn powered(&self) -> bool {
        self.power
    }
}

impl Baseband for FakeBaseband {
    fn set_power(&mut self, on: bool) -> Result<(), RadioError> {
        self.power = on;
        Ok(())
    }
    fn poll(&mut self) -> Option<Event> {
        self.events.pop()
    }
}
