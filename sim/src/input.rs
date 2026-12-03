//! Microkernel input nel simulatore: coda fissa di eventi, senza allocazione dopo `new`.
//! Un evento in più sulla coda piena viene scartato e contato. Nessun hardware reale.
//!
//! Stato dei tasti: il microkernel sa quali pulsanti sono premuti (verità dell'hardware,
//! aggiornata anche se l'evento si scarta per coda piena). Così:
//! - una seconda pressione senza rilascio (rimbalzo) e un rilascio senza pressione si filtrano;
//! - dopo uno scarto, chi legge può risincronizzarsi con `held()` invece di restare con un
//!   tasto "incollato".
//! Regole: docs/resource-microkernels.md.

use crate::resource::{Arch, Error, Kind, Manifest, Microkernel, Queue, Stats, Status};

/// Manifest generico: pulsanti e polling, su tutte le architetture.
pub const INPUT_MANIFEST: Manifest = Manifest {
    name: "input-generic",
    kind: Kind::Input,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: true,
    bytes: 1024,
    queue_depth: 16,
    deps: &[],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    A,
    B,
    Select,
    Start,
    Right,
    Left,
    Up,
    Down,
    R,
    L,
}

impl Button {
    fn bit(self) -> u16 {
        1 << self as u16
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Press(Button),
    Release(Button),
}

/// Evento con l'istante di arrivo (unità scelta dal chiamante, es. ms di sistema).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamped {
    pub at: u64,
    pub ev: Event,
}

pub struct Input {
    queue: Queue<Stamped>,
    dropped: u32,
    /// Eventi incoerenti filtrati (doppia pressione, rilascio senza pressione).
    filtered: u32,
    /// Pulsanti premuti, un bit per `Button`.
    held: u16,
    running: bool,
    stats: Stats,
}

impl Input {
    pub fn new(depth: usize) -> Self {
        Self { queue: Queue::new(depth), dropped: 0, filtered: 0, held: 0, running: true, stats: Stats::default() }
    }

    /// Ferma il microkernel: gli eventi nuovi si rifiutano, quelli in coda restano leggibili.
    pub fn halt(&mut self) {
        self.running = false;
    }

    pub fn is_pressed(&self, b: Button) -> bool {
        self.held & b.bit() != 0
    }

    /// Bitmask dei pulsanti premuti (bit = posizione in `Button`).
    pub fn held(&self) -> u16 {
        self.held
    }

    pub fn filtered(&self) -> u32 {
        self.filtered
    }

    /// Errore `Full` se la coda è piena: l'evento si scarta e si conta. Istante 0.
    pub fn push(&mut self, e: Event) -> Result<(), Error> {
        self.push_at(0, e)
    }

    /// Come `push`, con l'istante di arrivo.
    /// Un evento incoerente con lo stato si scarta in silenzio (`Ok`), e si conta in `filtered`.
    pub fn push_at(&mut self, at: u64, e: Event) -> Result<(), Error> {
        if !self.running {
            self.stats.rejected += 1;
            return Err(Error::Stopped);
        }
        let (bit, press) = match e {
            Event::Press(b) => (b.bit(), true),
            Event::Release(b) => (b.bit(), false),
        };
        if (self.held & bit != 0) == press {
            self.filtered += 1;
            return Ok(());
        }
        // Lo stato segue l'hardware anche se la coda è piena.
        self.held ^= bit;
        let r = self.queue.push(Stamped { at, ev: e });
        match r {
            Ok(()) => self.stats.accepted += 1,
            Err(_) => {
                self.dropped += 1;
                self.stats.rejected += 1;
            }
        }
        r
    }

    pub fn poll(&mut self) -> Option<Event> {
        self.poll_stamped().map(|s| s.ev)
    }

    /// Come `poll`, ma con l'istante di arrivo.
    pub fn poll_stamped(&mut self) -> Option<Stamped> {
        let s = self.queue.pop();
        if s.is_some() {
            self.stats.completed += 1;
        }
        s
    }

    pub fn dropped(&self) -> u32 {
        self.dropped
    }
}

impl Microkernel for Input {
    fn manifest(&self) -> Manifest {
        INPUT_MANIFEST
    }
    fn status(&self) -> Status {
        if self.running { Status::Ready } else { Status::Stopped }
    }
    fn stats(&self) -> Stats {
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn istanti_in_ordine_fifo() {
        let mut i = Input::new(4);
        i.push_at(10, Event::Press(Button::A)).unwrap();
        i.push_at(25, Event::Release(Button::A)).unwrap();
        let a = i.poll_stamped().unwrap();
        assert_eq!((a.at, a.ev), (10, Event::Press(Button::A)));
        assert_eq!(i.poll(), Some(Event::Release(Button::A)));
        assert_eq!(i.poll_stamped(), None);
    }

    #[test]
    fn rimbalzo_e_rilascio_spurio_filtrati() {
        let mut i = Input::new(8);
        i.push(Event::Release(Button::A)).unwrap(); // mai premuto
        i.push(Event::Press(Button::A)).unwrap();
        i.push(Event::Press(Button::A)).unwrap(); // rimbalzo
        assert!(i.is_pressed(Button::A));
        i.push(Event::Release(Button::A)).unwrap();
        assert_eq!(i.filtered(), 2);
        assert_eq!(i.poll(), Some(Event::Press(Button::A)));
        assert_eq!(i.poll(), Some(Event::Release(Button::A)));
        assert_eq!(i.poll(), None);
    }

    #[test]
    fn stato_resta_vero_anche_con_coda_piena() {
        let mut i = Input::new(1);
        i.push(Event::Press(Button::Start)).unwrap();
        assert_eq!(i.push(Event::Press(Button::L)), Err(Error::Full));
        assert!(i.is_pressed(Button::L)); // l'hardware lo tiene premuto
        assert_eq!(i.held(), Button::Start.bit() | Button::L.bit());
        // il rilascio arriva quando c'è posto e non è filtrato come spurio
        i.poll();
        i.push(Event::Release(Button::L)).unwrap();
        assert_eq!(i.poll(), Some(Event::Release(Button::L)));
    }

    #[test]
    fn fermo_rifiuta_ma_si_svuota() {
        let mut i = Input::new(2);
        i.push(Event::Press(Button::B)).unwrap();
        i.halt();
        assert_eq!(i.push(Event::Press(Button::A)), Err(Error::Stopped));
        assert_eq!(i.status(), Status::Stopped);
        assert_eq!(i.poll(), Some(Event::Press(Button::B)));
    }

    #[test]
    fn push_senza_istante_vale_zero() {
        let mut i = Input::new(2);
        i.push(Event::Press(Button::B)).unwrap();
        assert_eq!(i.poll_stamped().unwrap().at, 0);
    }
}
