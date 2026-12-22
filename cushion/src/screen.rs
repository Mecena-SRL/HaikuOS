//! Lo schermo dei programmi con le finestre. Il programma disegna nella sua memoria e ne mostra un pezzo: qui restano i
//! punti di ogni finestra, che la scrivania legge, e gli eventi di tastiera e mouse che il programma non ha ancora preso.
//! Non sa niente di Windows: le stesse finestre servono a ogni sistema.
use crate::*;
use core::mem::discriminant;

/// Punti in tutto per le finestre di una sessione: 4 byte l'uno, nella memoria del sistema.
const POINTS: usize = 12 << 20;
/// Finestre aperte insieme, ed eventi in attesa.
const WINDOWS: usize = 256;
const EVENTS: usize = 512;
const TITLE: usize = 256;

/// Un evento per una finestra. I punti sono suoi, da in alto a sinistra.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Move { x: i32, y: i32 },
    /// Tasto 0 sinistro, 1 destro, 2 in mezzo; `down`: giù o su.
    Button { x: i32, y: i32, which: u8, down: bool },
    /// Rotella: 120 è uno scatto, positivo in su (o a destra se `side`).
    Wheel { x: i32, y: i32, by: i32, side: bool },
    /// Codice del tasto come lo chiama Windows, carattere che scrive (0: nessuno), Maiusc 1, Ctrl 2, Alt 4.
    Key { code: u8, char: u32, down: bool, mods: u8 },
    Size { w: i32, h: i32 },
    /// Dove sta sullo schermo.
    Place { x: i32, y: i32 },
    Close,
    Focus(bool),
    Menu(u16),
}

impl Event {
    /// Come lo riceve il programma: che cos'è, la finestra, quattro numeri.
    fn pack(self, id: u32) -> [i32; 6] {
        let (k, v) = match self {
            Event::Move { x, y } => (1, [x, y, 0, 0]),
            Event::Button { x, y, which, down } => (2, [x, y, which as i32, down as i32]),
            Event::Wheel { x, y, by, side } => (3, [x, y, by, side as i32]),
            Event::Key { code, char, down, mods } => (4, [code as i32, char as i32, down as i32, mods as i32]),
            Event::Size { w, h } => (5, [w, h, 0, 0]),
            Event::Close => (6, [0; 4]),
            Event::Focus(on) => (7, [on as i32, 0, 0, 0]),
            Event::Menu(id) => (8, [id as i32, 0, 0, 0]),
            Event::Place { x, y } => (9, [x, y, 0, 0]),
        };
        [k, id as i32, v[0], v[1], v[2], v[3]]
    }
}

/// Una finestra principale, un menu o un avviso di un programma.
#[derive(Default)]
pub struct Window {
    pub id: u32,
    pub(crate) pid: i32,
    pub(crate) tid: i32,
    /// La finestra a cui appartiene (0: nessuna).
    pub owner: u32,
    /// Può cambiare misura.
    pub sizable: bool,
    /// Un menu o simile: senza titolo, sopra a chi la possiede.
    pub popup: bool,
    pub title: String,
    /// Posto che il programma pensa di avere sullo schermo: per i menu conta la differenza con `owner`.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// `w` per `h` colori 0xFFRRGGBB, dall'alto.
    pub px: Vec<u32>,
    /// Il puntatore che vuole, col numero di Windows (32512 freccia, 32513 testo, 32649 mano…).
    pub cursor: u16,
    /// Cambia ogni volta che mostra qualcosa.
    pub shown: u32,
    pub(crate) wake: Option<Rc<Cell<u64>>>,
}

impl Window {
    /// Alla misura nuova; falso se non c'è posto.
    pub(crate) fn resize(&mut self, w: i32, h: i32, room: usize) -> bool {
        let n = w.clamp(1, 1 << 14) as usize * h.clamp(1, 1 << 14) as usize;
        if n > room || n > self.px.len() && self.px.try_reserve_exact(n - self.px.len()).is_err() {
            return false;
        }
        self.px.clear();
        self.px.resize(n, 0xFFF3_F1EE);
        (self.w, self.h) = (w.clamp(1, 1 << 14), h.clamp(1, 1 << 14));
        true
    }
}

/// Le finestre di una sessione, dalla più vecchia.
#[derive(Default)]
pub struct Screen {
    pub windows: Vec<Window>,
    /// Misura dello schermo vero, che la scrivania dice.
    pub size: (u16, u16),
    /// Il testo negli appunti: quello che c'era per il programma, o quello che ha copiato lui (`copied`).
    pub clip: String,
    pub copied: bool,
    /// La finestra che vuole stare davanti (0: nessuna).
    pub front: u32,
    /// Eventi non ancora presi, con la finestra, nell'ordine in cui sono successi.
    events: VecDeque<(u32, Event)>,
}

impl Screen {
    pub fn get(&mut self, id: u32) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.id == id)
    }
    /// Punti che si possono ancora dare, oltre a quelli di `id`.
    pub(crate) fn room(&self, id: u32) -> usize {
        POINTS - self.windows.iter().filter(|w| w.id != id).map(|w| w.px.len()).sum::<usize>().min(POINTS)
    }
    pub(crate) fn full(&self) -> bool {
        self.windows.len() >= WINDOWS
    }
    /// Un evento per la finestra `id`: sveglia il suo programma. Se non li prende, i movimenti si perdono.
    pub fn send(&mut self, id: u32, e: Event) {
        let Some(wake) = self.get(id).map(|w| w.wake.clone()) else { return };
        // Di due movimenti di fila, o due misure, o due posti, conta l'ultimo.
        if matches!(e, Event::Move { .. } | Event::Size { .. } | Event::Place { .. }) && self.events.back().is_some_and(|b| b.0 == id && discriminant(&b.1) == discriminant(&e)) {
            self.events.pop_back();
        }
        let max = if matches!(e, Event::Move { .. } | Event::Wheel { .. }) { EVENTS } else { 2 * EVENTS };
        if self.events.len() < max {
            self.events.push_back((id, e));
        }
        if let Some(c) = wake {
            c.set(1);
        }
    }
    /// Un evento come `e` per `id` aspetta ancora che il programma lo prenda.
    pub fn waiting(&self, id: u32, e: Event) -> bool {
        self.events.iter().any(|x| x.0 == id && discriminant(&x.1) == discriminant(&e))
    }
    /// Il prossimo evento per il thread `tid`. Quelli di finestre che non ci sono più si buttano.
    pub(crate) fn take(&mut self, tid: i32) -> Option<[i32; 6]> {
        let v = &self.windows;
        self.events.retain(|e| v.iter().any(|w| w.id == e.0));
        let i = self.events.iter().position(|e| v.iter().any(|w| w.id == e.0 && w.tid == tid))?;
        self.events.remove(i).map(|(id, e)| e.pack(id))
    }
    /// Gli eventi delle finestre di `pid`, tolti dalla coda; restano le misure che `later` non può ancora dare.
    pub(crate) fn drain(&mut self, pid: i32, later: impl Fn(u32) -> bool) -> Vec<(u32, Event)> {
        let mut v = Vec::new();
        let w = &self.windows;
        self.events.retain(|e| {
            let mio = w.iter().any(|x| x.id == e.0 && x.pid == pid) && !(matches!(e.1, Event::Size { .. }) && later(e.0));
            if mio {
                v.push(*e);
            }
            !mio
        });
        v
    }
    pub(crate) fn title(s: &str) -> String {
        s.chars().filter(|c| !c.is_control()).take(TITLE).collect()
    }
}
