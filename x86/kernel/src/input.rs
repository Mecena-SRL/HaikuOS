//! Tastiera e mouse PS/2 in polling (niente IRQ). La decodifica sta in `haiku-ps2` (testata sull'host).
//! Mappa tasti: frecce = croce, Alt+Tab = cambia finestra, F4 = chiudi, Win = menu, F3 = Wilkanoid, F5 = carte, F6 = Haiku Studio, F7 = Dischi.
//! Tab, Canc e Ctrl+lettera arrivano come caratteri (Tab: completamento; da solo cambia finestra se l'app non lo usa).
//! Lettere, cifre, spazio, Invio, Esc e Backspace arrivano come caratteri (ch).
//! Mouse: pacchetti di 3 byte; il tasto sinistro è il click e il trascinamento.
use crate::io::{inb, outb};
use alloc::collections::VecDeque;
use haiku_gui::Key;
use haiku_ps2::{Decoder, Ev, Nav};

const DATA: u16 = 0x60;
const STATUS: u16 = 0x64;

pub enum Input {
    /// `key` è il tasto della croce/A/B; `ch` il carattere (0 se nessuno).
    Key { key: Option<Key>, ch: u8 },
    /// Tasto Windows: apre o chiude il menu applicazioni.
    Super,
    /// F2: tema successivo.
    Theme,
    /// F3: apre o chiude Wilkanoid.
    Game,
    /// F5: apre o chiude le carte napoletane.
    Cards,
    /// F6: apre o chiude Haiku Studio.
    Studio,
    /// F7: apre o chiude Dischi.
    Disks,
    Mouse { dx: i32, dy: i32, left: bool },
}

pub struct Ps2 {
    dec: Decoder,
}

fn wait_write() {
    unsafe {
        for _ in 0..100_000 {
            if inb(STATUS) & 2 == 0 {
                return;
            }
        }
    }
}

impl Ps2 {
    pub fn init() -> Ps2 {
        unsafe {
            // Svuota il buffer, attiva il mouse ausiliario e il flusso dati.
            for _ in 0..16 {
                if inb(STATUS) & 1 == 0 {
                    break;
                }
                inb(DATA);
            }
            wait_write();
            outb(STATUS, 0xA8);
            wait_write();
            outb(STATUS, 0xD4);
            wait_write();
            outb(DATA, 0xF4);
        }
        Ps2 { dec: Decoder::new() }
    }

    /// Legge un byte se c'è; ritorna l'evento completo, se c'è.
    pub fn poll(&mut self) -> Option<Input> {
        let (b, mouse) = byte()?;
        let ev = if mouse { self.dec.mouse(b) } else { self.dec.key(b) }?;
        Some(match ev {
            Ev::Nav(Nav::F3) => Input::Game,
            Ev::Nav(Nav::F5) => Input::Cards,
            Ev::Nav(Nav::F6) => Input::Studio,
            Ev::Nav(Nav::F7) => Input::Disks,
            Ev::Nav(n) => Input::Key {
                key: Some(match n {
                    Nav::Up => Key::Up,
                    Nav::Down => Key::Down,
                    Nav::Left => Key::Left,
                    Nav::Right => Key::Right,
                    Nav::Tab => Key::Select,
                    Nav::F4 => Key::B,
                    Nav::Home => Key::Home,
                    Nav::End => Key::End,
                    Nav::PgUp => Key::PgUp,
                    Nav::PgDn => Key::PgDn,
                    Nav::F10 => Key::Menu,
                    Nav::F3 | Nav::F5 | Nav::F6 | Nav::F7 => unreachable!(),
                }),
                ch: 0,
            },
            Ev::Char(ch) => Input::Key { key: None, ch },
            Ev::Super => Input::Super,
            Ev::Theme => Input::Theme,
            Ev::Mouse { dx, dy, left } => Input::Mouse { dx, dy, left },
        })
    }
}

/// Configurazione del controller PS/2 (con la traduzione dei codici), da rimettere dopo il sonno.
/// `None` dove il controller non c'è (Mac).
pub fn sleep() -> Option<u8> {
    // SAFETY: porte dell'i8042; lo stato 0xFF dice che non c'è.
    unsafe {
        if inb(STATUS) == 0xFF {
            return None;
        }
        for _ in 0..16 {
            if inb(STATUS) & 1 == 0 {
                break;
            }
            inb(DATA);
        }
        wait_write();
        outb(STATUS, 0x20);
        (0..100_000).any(|_| inb(STATUS) & 1 != 0).then(|| inb(DATA))
    }
}

/// Al risveglio il controller riparte dai suoi valori: senza questo Invio e gli altri tasti cambiano.
pub fn wake(cfg: Option<u8>) {
    let Some(cfg) = cfg else { return };
    // SAFETY: come in `sleep`.
    unsafe {
        wait_write();
        outb(STATUS, 0x60);
        wait_write();
        outb(DATA, cfg);
        // Porta della tastiera aperta e tasti di nuovo inviati.
        wait_write();
        outb(STATUS, 0xAE);
        wait_write();
        outb(DATA, 0xF4);
    }
    Ps2::init();
}

/// Prossimo byte d'ingresso `(byte, mouse)`: porta PS/2, poi tastiere e mouse USB (`usbhid`).
/// Senza controller PS/2 (Mac, PC recenti) lo stato vale 0xFF: non è un byte.
///
/// I pacchetti del mouse escono interi: quelli di dispositivi diversi non si mescolano.
pub fn byte() -> Option<(u8, bool)> {
    // SAFETY: solo il core 0 legge l'ingresso, e la funzione non rientra.
    let p = unsafe { &mut *core::ptr::addr_of_mut!(PACKET) };
    let b = loop {
        if p.out > 0 {
            p.out -= 1;
            break Some((p.b[(p.need - 1 - p.out) as usize], true));
        }
        let st = unsafe { inb(STATUS) };
        if crate::usbhid::queued() || st == 0xFF || st & 1 == 0 {
            break crate::usbhid::byte();
        }
        let b = unsafe { inb(DATA) };
        let mouse = st & 0x20 != 0;
        if !mouse || p.need == 0 {
            break Some((b, mouse));
        }
        p.push(b);
    };
    if let Some((c, false)) = b {
        crate::i2chid::typing(c);
    }
    b
}

/// Pacchetto del mouse PS/2 in arrivo. Chi legge vuole sempre la rotella (4 byte): a un mouse, o a un
/// touchpad in modo mouse, che ne manda 3 si aggiunge lo zero.
struct Packet {
    b: [u8; 4],
    n: u8,
    /// Byte che manda il mouse; 0 = i byte passano come arrivano.
    len: u8,
    need: u8,
    /// Quanti byte di quello completo restano da dare.
    out: u8,
    /// Quando è arrivato l'ultimo: un pacchetto lasciato a metà si butta.
    at: u64,
}

static mut PACKET: Packet = Packet { b: [0; 4], n: 0, len: 0, need: 0, out: 0, at: 0 };

impl Packet {
    fn push(&mut self, b: u8) {
        let now = crate::timer::now_us();
        if now.saturating_sub(self.at) > 200_000 {
            self.n = 0;
        }
        self.at = now;
        // Il primo byte ha sempre il bit 3: così ci si riallinea.
        if self.n == 0 && b & 8 == 0 {
            return;
        }
        self.b[self.n as usize] = b;
        self.n += 1;
        if self.n == self.len {
            self.b[self.len as usize..].fill(0);
            (self.n, self.out) = (0, self.need);
        }
    }
}

/// Da adesso i pacchetti del mouse sono di 4 byte; `wheel`: il mouse PS/2 ne manda già 4.
pub fn packets(wheel: bool) {
    // SAFETY: come in `byte`.
    unsafe { PACKET = Packet { b: [0; 4], n: 0, len: if wheel { 4 } else { 3 }, need: 4, out: 0, at: 0 } };
    crate::usbhid::set_wheel(true);
}

/// Evento per i giochi: clic del mouse (coordinate logiche) ed Esc.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GameEvent {
    Click { x: i32, y: i32 },
    Esc,
}

/// Cursore assoluto e coda di eventi per i giochi. Stessa scala del desktop.
pub struct Pointer {
    pub x: i32,
    pub y: i32,
    w: i32,
    h: i32,
    acc: (i32, i32),
    left: bool,
    queue: VecDeque<GameEvent>,
}

impl Pointer {
    /// `w` e `h` sono le dimensioni logiche dello schermo.
    pub fn new(w: i32, h: i32) -> Pointer {
        Pointer { x: w / 2, y: h / 2, w, h, acc: (0, 0), left: false, queue: VecDeque::new() }
    }

    /// Aggiorna cursore e coda con un evento grezzo (chiamare per ogni `Input`).
    pub fn feed(&mut self, ev: &Input) {
        match *ev {
            Input::Mouse { dx, dy, left } => {
                self.acc.0 += dx;
                self.acc.1 -= dy;
                self.x = (self.x + self.acc.0 / 2).clamp(0, self.w - 1);
                self.y = (self.y + self.acc.1 / 2).clamp(0, self.h - 1);
                self.acc = (self.acc.0 % 2, self.acc.1 % 2);
                if left && !self.left {
                    self.queue.push_back(GameEvent::Click { x: self.x, y: self.y });
                }
                self.left = left;
            }
            Input::Key { ch: 0x1B, .. } => self.queue.push_back(GameEvent::Esc),
            _ => {}
        }
    }

    /// Prossimo evento per il gioco, se c'è.
    pub fn next(&mut self) -> Option<GameEvent> {
        self.queue.pop_front()
    }
}

/// Traduce un evento per i giochi nel comando di Wilkanoid, per uno schermo `w` x `h` logico.
/// Uso: `game.input(input::to_cmd(ev, w, h))`.
pub fn to_cmd(ev: GameEvent, w: i32, h: i32) -> wilkanoid::Cmd {
    let e = match ev {
        GameEvent::Click { x, y } => wilkanoid::Event::Click { x, y },
        GameEvent::Esc => wilkanoid::Event::Esc,
    };
    wilkanoid::cmd_for(e, w, h)
}

/// In gioco: instrada gli eventi a Wilkanoid (frecce, Spazio/Invio = fuoco, Esc, clic).
/// Restituisce `Some(Input::Game)` se F3 chiede di chiudere il gioco, altrimenti `None`.
pub fn route_game(g: &mut wilkanoid::Game, ptr: &mut Pointer, ev: Input, w: i32, h: i32) -> Option<Input> {
    use wilkanoid::Cmd;
    if let Input::Game = ev {
        return Some(ev);
    }
    let cmd = match ev {
        Input::Key { key: Some(Key::Up), .. } => Some(Cmd::Up),
        Input::Key { key: Some(Key::Down), .. } => Some(Cmd::Down),
        Input::Key { key: Some(Key::Left), .. } => Some(Cmd::Left),
        Input::Key { key: Some(Key::Right), .. } => Some(Cmd::Right),
        Input::Key { ch: 0x20 | 0x0D, .. } => Some(Cmd::Fire),
        _ => None,
    };
    if let Some(c) = cmd {
        g.input(c);
    }
    ptr.feed(&ev);
    while let Some(e) = ptr.next() {
        g.input(to_cmd(e, w, h));
    }
    None
}

/// Nelle carte napoletane: frecce, Invio/Spazio = OK, Backspace = indietro, Esc = menu del gioco, clic.
/// Restituisce `Some(Input::Cards)` se F5 chiede di chiudere, altrimenti `None`.
/// `w`, `h`: dimensioni fisiche dello schermo (il gioco disegna a pixel pieni).
pub fn route_cards(a: &mut napoletane::app::App, ptr: &mut Pointer, ev: Input, w: i32, h: i32) -> Option<Input> {
    use napoletane::app::Key as K;
    if let Input::Cards = ev {
        return Some(ev);
    }
    let k = match ev {
        Input::Key { key: Some(Key::Up), .. } => Some(K::Up),
        Input::Key { key: Some(Key::Down), .. } => Some(K::Down),
        Input::Key { key: Some(Key::Left), .. } => Some(K::Left),
        Input::Key { key: Some(Key::Right), .. } => Some(K::Right),
        Input::Key { ch: 0x20 | 0x0D, .. } => Some(K::Ok),
        Input::Key { ch: 0x08, .. } => Some(K::Back),
        _ => None,
    };
    if let Some(k) = k {
        a.key(k);
    }
    ptr.feed(&ev);
    while let Some(e) = ptr.next() {
        match e {
            GameEvent::Click { x, y } => a.click(x, y, w, h),
            GameEvent::Esc => a.key(K::Menu),
        }
    }
    None
}
