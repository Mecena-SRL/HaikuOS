//! Layer di sandbox delle app (livello 4 in docs/app-sandbox.md). `no_std`, senza heap.
//!
//! Due metà, per fiducia:
//! - `Sandboxes` sta nel monolite: tiene permessi, tetto e quota di ogni app. Unico punto che
//!   decide. Le quote vere le concede `Quota` (il registro del monolite, `ledger`), che tiene
//!   sempre libera la riserva per il sistema.
//! - `AppLayer` sta nell'app: vede solo una "macchina" (la sua quota) e manda messaggi fissi.
//!   Non è fidato: ogni controllo si ripete nel monolite.
//!
//! I messaggi sono byte little-endian, senza puntatori: il contratto è lo stesso su GBA,
//! ARM64 e x86-64. Un eseguibile nativo deve comunque corrispondere alla sua ISA.

use crate::bus::{Bus, BusError, MSG_BYTES};
use crate::ledger::{Quota, QuotaError, Res};
use haiku_caps::Caps;

/// Endpoint del monolite sul bus.
pub const MONO: u8 = 0;
/// Byte di un messaggio del layer di app (op + `Res`).
pub const CALL_BYTES: usize = 12;
const _: () = assert!(CALL_BYTES <= MSG_BYTES);

/// Dichiarazione dell'app: cosa può fare e quanto può chiedere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppManifest {
    pub name: &'static str,
    pub caps: Caps,
    /// Quota minima per avviarsi.
    pub min: Res,
    /// Tetto: l'app non riceve mai di più, anche se c'è spazio.
    pub max: Res,
}

/// Quello che l'app vede: una macchina "sua". È la quota concessa, non l'hardware vero.
pub type Machine = Res;

/// Chiamate app → monolite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// Quota totale desiderata (non un incremento). Può anche restringere.
    Want(Res),
    /// L'app è in attesa: il monolite può riprendersi la parte non fissa.
    Idle,
    /// L'app termina: tutto torna al sistema.
    Exit,
    /// Disegna un rettangolo sullo schermo. Richiede `DISPLAY`.
    Draw { x: u16, y: u16, w: u16, h: u16 },
    /// Legge `len` byte dal file `file`. Richiede `FS_READ`.
    Read { file: u32, len: u16 },
    /// Invia `len` byte di rete. Richiede `NET`. Il contenuto passa dal buffer del canale (da fare).
    Send { len: u16 },
    /// Il suono dell'app: aprire, dare o prendere campioni, fermare, chiudere.
    Sound(Sound),
    /// Prossimo tasto per l'app (solo se la sua finestra ha il fuoco). Richiede `INPUT`.
    Input,
    /// Ora: millisecondi dall'avvio e secondi del giorno (ora locale). Nessun permesso.
    Time,
    /// Comandi di disegno (`len` byte dall'inizio della pagina dati): la scrivania li disegna
    /// col suo tema e i suoi font. Richiede `DISPLAY`. Formato in `docs/app-sandbox.md`.
    Paint { len: u16 },
    /// Dichiarazione dell'app (voci del ☰, stato per la riga in fondo), `len` byte dall'inizio
    /// della pagina dati: solo dati, li disegna il sistema. Richiede `DISPLAY`.
    Declare { len: u16 },
    /// Bitmap finita dell'app (per chi disegna a pixel, come Studio): `len` byte dall'inizio della pagina
    /// dati, il record `ptr u64` (indirizzo nell'app), `stride u32` (pixel per riga), `sw u16`, `sh u16`,
    /// pixel `0x00RRGGBB`. L'app ne tiene due e dice quale è finita: la scrivania la legge sul posto, il
    /// kernel non copia. Richiede `DISPLAY`. Formato in `docs/app-sandbox.md`.
    Pixels { len: u16 },
    /// File dell'app. `op` 0: prende la risposta (copiata all'inizio della pagina dati,
    /// `Reply::Data`); 1 legge da `off` (al massimo `MAX_FILE` byte); 2 scrive da `off` (0 = da capo) i byte dopo il
    /// nome; 3 nome del file `h`; 5 crea in Documenti il file col nome dato (risposta: il suo `h`). Il
    /// nome (n u8, poi UTF-8) è all'inizio della pagina dati. `h` 0: cartella dell'app; gli altri
    /// sono file dati dall'utente (Apri con, tasto `KEY_OPEN | h`), serviti dalla scrivania. Nessun permesso: il kernel esegue e risponde col
    /// tasto `KEY_FILE | n` (`0xFFFF` = errore).
    File { op: u8, h: u16, off: u32, len: u16 },
}

/// Da che parte va un suono dell'app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Alle casse o alle cuffie. Richiede `AUDIO`.
    Out,
    /// Dal microfono. Richiede `MIC`, e il sistema lo mostra finché è aperto.
    In,
    /// Dalle tastiere MIDI (`haudio::midi::Heard`). Richiede `AUDIO`.
    Keys,
}

/// Chiamate del suono. I campioni stanno all'inizio della pagina dati, a fotogrammi interi: il kernel li copia nel tubo
/// del motore, che è suo. Così l'interrupt della scheda non tocca mai la memoria dell'app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// `fmt`: posto in `haudio::Fmt::ALL`. Il tubo tiene almeno `ms` millisecondi: pochi per chi suona dal vivo, da 100 in su
    /// per un brano. Risposta: il numero del suono, e in `left` i byte che il tubo tiene.
    Open { way: Way, ch: u8, fmt: u8, ms: u16, rate: u32 },
    /// Dà (o, da un ingresso, prende) fino a `len` byte. Con 0 dice solo a che punto è.
    Data { h: u8, len: u16 },
    /// Ferma il suono dov'è, o lo fa ripartire.
    Hold { h: u8, on: bool },
    Close { h: u8 },
}

/// Quanto suono può avere un'app: i tubi stanno nella memoria del sistema e ogni suono costa al giro della scheda, quindi
/// lo decide il monolite.
pub const SOUNDS: usize = 4;
pub const SOUND_BYTES: usize = 1 << 20;
pub const MAX_SOUND: u16 = 16384;

/// Tasti speciali in `Reply::Key`, oltre Unicode: su, giù, sinistra, destra.
pub const KEY_UP: u32 = 0x11_0000;
pub const KEY_DOWN: u32 = KEY_UP + 1;
pub const KEY_LEFT: u32 = KEY_UP + 2;
pub const KEY_RIGHT: u32 = KEY_UP + 3;
pub const KEY_PGUP: u32 = KEY_UP + 4;
pub const KEY_PGDN: u32 = KEY_UP + 5;
/// Clic nella finestra dell'app: `KEY_CLICK | x << 12 | y` (pixel della finestra).
pub const KEY_CLICK: u32 = 0x2000_0000;
/// Voce `id` del ☰ scelta dall'utente: `KEY_MENU | id`.
pub const KEY_MENU: u32 = 0x4000_0000;
/// Risposta di `File` pronta: `KEY_FILE | n` byte, `| 0xFFFF` errore.
pub const KEY_FILE: u32 = 0x1000_0000;
/// L'utente ha dato all'app il file `h` (Apri con): `KEY_OPEN | h`.
pub const KEY_OPEN: u32 = 0x0800_0000;
/// Modificatori sommati al tasto: Ctrl, Alt.
pub const KEY_CTRL: u32 = 1 << 24;
pub const KEY_ALT: u32 = 1 << 25;
/// Maiusc, solo per le app che lo chiedono (record 6 di `Declare`); con `KEY_CLICK` = trascinamento.
pub const KEY_SHIFT: u32 = 1 << 26;
/// Messaggio della scrivania (misure dell'area e del carattere, rotella): formato in `desk/src/apps/iso.rs`.
pub const KEY_SYS: u32 = 1 << 31;
/// Tasti funzione: `KEY_F1 + n - 1`.
pub const KEY_F1: u32 = KEY_UP + 16;

/// Limiti fissi delle chiamate di contenuto. Il monolite li ricontrolla sempre.
pub const MAX_READ: u16 = 4096;
pub const MAX_SEND: u16 = 1500;
pub const MAX_DRAW: u16 = 4096;
pub const MAX_PAINT: u16 = 16384;
pub const MAX_DECL: u16 = 4096;
pub const MAX_FILE: u16 = 4096;
/// Record di `Pixels`: da `PIXELS_REC` (16) a `MAX_PIXELS` byte; lato al massimo `MAX_SURF`, 4 Mpixel.
pub const PIXELS_REC: u16 = 16;
pub const MAX_PIXELS: u16 = 64;
pub const MAX_SURF: u32 = 4096;

/// Risposte monolite → app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Quota ora in vigore (può essere minore di quanto chiesto).
    Granted(Res),
    /// Chiamata di contenuto accettata, senza dati.
    Ok,
    /// Lettura riuscita: `n` byte copiati nella pagina dati dell'app, dall'inizio.
    Data(u16),
    /// Tasto per l'app (codice Unicode o tasto speciale). Nessun tasto: `Ok`.
    Key(u32),
    /// Risposta a `Time`: millisecondi dall'avvio, secondi del giorno, data (anno dal 2000, mese, giorno).
    Time { ms: u32, day_s: u32, date: [u8; 3] },
    /// Risposta a `Sound`: il numero del suono, i byte passati adesso, quelli che restano nel tubo, e fra quanti
    /// milionesimi di secondo si sente l'ultimo uscito.
    Sound { h: u8, n: u16, left: u32, delay_us: u32 },
    Denied(Deny),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deny {
    /// Mittente non registrato o già uscito.
    UnknownApp,
    /// Messaggio non valido.
    BadCall,
    /// Il registro ha rifiutato (es. nemmeno il minimo è disponibile).
    Quota,
    /// L'app non ha il permesso richiesto (es. `DISPLAY` per disegnare).
    NoPerm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxError {
    /// Id fuori tabella, `MONO`, o già in uso.
    BadId,
    /// `min` supera `max`, o chiede GPU/VRAM senza `DISPLAY`.
    BadManifest,
    Quota(QuotaError),
    Bus(BusError),
}

/// Una risorsa richiede un permesso: senza `DISPLAY` niente GPU né VRAM.
pub fn allowed(caps: Caps, r: Res) -> Res {
    if caps.has(Caps::DISPLAY) { r } else { Res { gpu_pct: 0, vram_kb: 0, ..r } }
}

/// Minimo campo per campo.
pub fn cap(r: Res, max: Res) -> Res {
    Res {
        cpu_threads: r.cpu_threads.min(max.cpu_threads),
        gpu_pct: r.gpu_pct.min(max.gpu_pct),
        ram_kb: r.ram_kb.min(max.ram_kb),
        vram_kb: r.vram_kb.min(max.vram_kb),
    }
}

fn put_res(b: &mut [u8; CALL_BYTES], r: Res) {
    b[1..3].copy_from_slice(&r.cpu_threads.to_le_bytes());
    b[3] = r.gpu_pct;
    b[4..8].copy_from_slice(&r.ram_kb.to_le_bytes());
    b[8..12].copy_from_slice(&r.vram_kb.to_le_bytes());
}

fn get_res(b: &[u8]) -> Res {
    Res {
        cpu_threads: u16::from_le_bytes([b[1], b[2]]),
        gpu_pct: b[3],
        ram_kb: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        vram_kb: u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
    }
}

impl Call {
    pub fn encode(self) -> [u8; CALL_BYTES] {
        let mut b = [0u8; CALL_BYTES];
        match self {
            Call::Want(r) => {
                b[0] = 1;
                put_res(&mut b, r);
            }
            Call::Idle => b[0] = 2,
            Call::Exit => b[0] = 3,
            Call::Draw { x, y, w, h } => {
                b[0] = 4;
                b[1..3].copy_from_slice(&x.to_le_bytes());
                b[3..5].copy_from_slice(&y.to_le_bytes());
                b[5..7].copy_from_slice(&w.to_le_bytes());
                b[7..9].copy_from_slice(&h.to_le_bytes());
            }
            Call::Read { file, len } => {
                b[0] = 5;
                b[1..5].copy_from_slice(&file.to_le_bytes());
                b[5..7].copy_from_slice(&len.to_le_bytes());
            }
            Call::Send { len } => {
                b[0] = 6;
                b[1..3].copy_from_slice(&len.to_le_bytes());
            }
            Call::Sound(s) => {
                b[0] = 17;
                let (op, x, n) = match s {
                    Sound::Open { way, ch, fmt, ms, rate } => {
                        (b[3], b[4]) = (ch, fmt);
                        b[8..12].copy_from_slice(&rate.to_le_bytes());
                        (1, way as u8, ms)
                    }
                    Sound::Data { h, len } => (2, h, len),
                    Sound::Hold { h, on } => (3, h, on as u16),
                    Sound::Close { h } => (4, h, 0),
                };
                (b[1], b[2]) = (op, x);
                b[6..8].copy_from_slice(&n.to_le_bytes());
            }
            Call::Input => b[0] = 8,
            Call::Time => b[0] = 9,
            Call::Paint { len } => {
                b[0] = 10;
                b[1..3].copy_from_slice(&len.to_le_bytes());
            }
            Call::Declare { len } => {
                b[0] = 11;
                b[1..3].copy_from_slice(&len.to_le_bytes());
            }
            Call::Pixels { len } => {
                b[0] = 18;
                b[1..3].copy_from_slice(&len.to_le_bytes());
            }
            Call::File { op, h, off, len } => {
                b[..3].copy_from_slice(&[12, op, h as u8]);
                b[9] = (h >> 8) as u8;
                b[3..7].copy_from_slice(&off.to_le_bytes());
                b[7..9].copy_from_slice(&len.to_le_bytes());
            }
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Call> {
        match (b.len(), b.first()?) {
            (CALL_BYTES, 1) => Some(Call::Want(get_res(b))),
            (CALL_BYTES, 2) => Some(Call::Idle),
            (CALL_BYTES, 3) => Some(Call::Exit),
            (CALL_BYTES, 4) => Some(Call::Draw {
                x: u16::from_le_bytes([b[1], b[2]]),
                y: u16::from_le_bytes([b[3], b[4]]),
                w: u16::from_le_bytes([b[5], b[6]]),
                h: u16::from_le_bytes([b[7], b[8]]),
            }),
            (CALL_BYTES, 5) => Some(Call::Read {
                file: u32::from_le_bytes([b[1], b[2], b[3], b[4]]),
                len: u16::from_le_bytes([b[5], b[6]]),
            }),
            (CALL_BYTES, 6) => Some(Call::Send { len: u16::from_le_bytes([b[1], b[2]]) }),
            (CALL_BYTES, 17) => {
                let (h, n) = (b[2], u16::from_le_bytes([b[6], b[7]]));
                Some(Call::Sound(match b[1] {
                    1 => Sound::Open { way: *[Way::Out, Way::In, Way::Keys].get(h as usize)?, ch: b[3], fmt: b[4], ms: n, rate: u32::from_le_bytes([b[8], b[9], b[10], b[11]]) },
                    2 => Sound::Data { h, len: n },
                    3 => Sound::Hold { h, on: n != 0 },
                    4 => Sound::Close { h },
                    _ => return None,
                }))
            }
            (CALL_BYTES, 8) => Some(Call::Input),
            (CALL_BYTES, 9) => Some(Call::Time),
            (CALL_BYTES, 10) => Some(Call::Paint { len: u16::from_le_bytes([b[1], b[2]]) }),
            (CALL_BYTES, 11) => Some(Call::Declare { len: u16::from_le_bytes([b[1], b[2]]) }),
            (CALL_BYTES, 18) => Some(Call::Pixels { len: u16::from_le_bytes([b[1], b[2]]) }),
            (CALL_BYTES, 12) => Some(Call::File { op: b[1], h: u16::from_le_bytes([b[2], b[9]]), off: u32::from_le_bytes([b[3], b[4], b[5], b[6]]), len: u16::from_le_bytes([b[7], b[8]]) }),
            _ => None,
        }
    }
}

impl Reply {
    pub fn encode(self) -> [u8; CALL_BYTES] {
        let mut b = [0u8; CALL_BYTES];
        match self {
            Reply::Granted(r) => {
                b[0] = 0x81;
                put_res(&mut b, r);
            }
            Reply::Ok => b[0] = 0x83,
            Reply::Data(n) => {
                b[0] = 0x84;
                b[1..3].copy_from_slice(&n.to_le_bytes());
            }
            Reply::Key(k) => {
                b[0] = 0x85;
                b[1..5].copy_from_slice(&k.to_le_bytes());
            }
            Reply::Time { ms, day_s, date } => {
                b[0] = 0x86;
                b[1..5].copy_from_slice(&ms.to_le_bytes());
                b[5..9].copy_from_slice(&day_s.to_le_bytes());
                b[9..12].copy_from_slice(&date);
            }
            Reply::Sound { h, n, left, delay_us } => {
                (b[0], b[1]) = (0x87, h);
                b[2..4].copy_from_slice(&n.to_le_bytes());
                b[4..8].copy_from_slice(&left.to_le_bytes());
                b[8..12].copy_from_slice(&delay_us.to_le_bytes());
            }
            Reply::Denied(d) => {
                b[0] = 0x82;
                b[1] = d as u8;
            }
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Reply> {
        if b.len() != CALL_BYTES {
            return None;
        }
        match (b[0], b[1]) {
            (0x81, _) => Some(Reply::Granted(get_res(b))),
            (0x82, 0) => Some(Reply::Denied(Deny::UnknownApp)),
            (0x82, 1) => Some(Reply::Denied(Deny::BadCall)),
            (0x82, 2) => Some(Reply::Denied(Deny::Quota)),
            (0x82, 3) => Some(Reply::Denied(Deny::NoPerm)),
            (0x83, _) => Some(Reply::Ok),
            (0x84, _) => Some(Reply::Data(u16::from_le_bytes([b[1], b[2]]))),
            (0x85, _) => Some(Reply::Key(u32::from_le_bytes([b[1], b[2], b[3], b[4]]))),
            (0x86, _) => Some(Reply::Time { ms: u32::from_le_bytes([b[1], b[2], b[3], b[4]]), day_s: u32::from_le_bytes([b[5], b[6], b[7], b[8]]), date: [b[9], b[10], b[11]] }),
            (0x87, h) => Some(Reply::Sound { h, n: u16::from_le_bytes([b[2], b[3]]), left: u32::from_le_bytes([b[4], b[5], b[6], b[7]]), delay_us: u32::from_le_bytes([b[8], b[9], b[10], b[11]]) }),
            _ => None,
        }
    }
}

/// Dimensione della pagina dati dell'app: qui il monolite copia ciò che la lettura restituisce.
pub const DATA_BYTES: usize = 4096;

/// Fonte dei dati nel monolite (file, rete). Scrive solo nella pagina dell'app passata.
pub trait Source {
    /// Copia il file `file` in `out` e ritorna quanti byte ha scritto, o `None` se non esiste.
    fn read(&mut self, app: u8, file: u32, out: &mut [u8]) -> Option<usize>;
}

/// Chiamate di contenuto con i dati: la lettura copia nella pagina dell'app, le altre danno solo `Ok`.
/// `page` è la pagina dati di `app`, sempre di `DATA_BYTES`.
pub fn content_with_data<S: Source, const N: usize>(
    sb: &Sandboxes<N>,
    src: &mut S,
    app: u8,
    call: Call,
    page: &mut [u8],
) -> Reply {
    let Some(Some(s)) = sb.slots.get(app as usize) else {
        return Reply::Denied(Deny::UnknownApp);
    };
    match content(s.caps, call) {
        Reply::Ok => match call {
            Call::Read { file, len } => {
                let Some(out) = page.get_mut(..len as usize) else {
                    return Reply::Denied(Deny::BadCall);
                };
                match src.read(app, file, out) {
                    Some(n) if n <= len as usize => Reply::Data(n as u16),
                    _ => Reply::Denied(Deny::BadCall),
                }
            }
            _ => Reply::Ok,
        },
        other => other,
    }
}

/// Finestra delle app nel compositore: riceve i pixel di `Draw`.
pub trait Screen {
    /// Copia `px` (`w*h` byte, un indice di colore per pixel, riga dopo riga) in (x, y) della
    /// finestra di `app`. Falso se esce dalla finestra.
    fn draw(&mut self, app: u8, x: u16, y: u16, w: u16, h: u16, px: &[u8]) -> bool;
    /// Sostituisce i comandi di disegno di `app`. Falso se non entrano.
    fn paint(&mut self, app: u8, cmds: &[u8]) -> bool;
    /// Sostituisce la dichiarazione di `app` (voci del ☰, stato). Falso se non entra.
    fn declare(&mut self, app: u8, d: &[u8]) -> bool;
}

/// `Draw` coi pixel: dopo permesso e limiti, i pixel sono all'inizio della pagina dati dell'app.
pub fn draw_with_data<D: Screen, const N: usize>(sb: &Sandboxes<N>, scr: &mut D, app: u8, call: Call, page: &[u8]) -> Reply {
    let Some(Some(s)) = sb.slots.get(app as usize) else {
        return Reply::Denied(Deny::UnknownApp);
    };
    match (content(s.caps, call), call) {
        (Reply::Ok, Call::Draw { x, y, w, h }) => match first(page, w as usize * h as usize) {
            Some(px) if scr.draw(app, x, y, w, h, px) => Reply::Ok,
            _ => Reply::Denied(Deny::BadCall),
        },
        (Reply::Ok, Call::Paint { len }) => match first(page, len as usize) {
            Some(c) if scr.paint(app, c) => Reply::Ok,
            _ => Reply::Denied(Deny::BadCall),
        },
        (Reply::Ok, Call::Declare { len }) => match first(page, len as usize) {
            Some(d) if scr.declare(app, d) => Reply::Ok,
            _ => Reply::Denied(Deny::BadCall),
        },
        (r, _) => r,
    }
}

/// I primi `n` byte (quanti ne dice l'app), o niente: limite valido anche per l'esecuzione anticipata.
pub(crate) fn first(page: &[u8], n: usize) -> Option<&[u8]> {
    if n > page.len() {
        return None;
    }
    page.get(..haiku_caps::nospec(n, page.len() + 1))
}

/// Coda dei tasti nel monolite: il compositore ci mette i tasti della finestra col fuoco.
pub trait Keys {
    fn next(&mut self, app: u8) -> Option<u32>;
}

/// `Input`: dopo il permesso, il prossimo tasto dell'app o `Ok` se non ce ne sono.
pub fn input_with<K: Keys, const N: usize>(sb: &Sandboxes<N>, keys: &mut K, app: u8) -> Reply {
    let Some(Some(s)) = sb.slots.get(app as usize) else {
        return Reply::Denied(Deny::UnknownApp);
    };
    match content(s.caps, Call::Input) {
        Reply::Ok => keys.next(app).map_or(Reply::Ok, Reply::Key),
        r => r,
    }
}

/// Chiamate di contenuto: prima il permesso, poi i limiti fissi. Non tocca il registro.
pub(crate) fn content(caps: Caps, c: Call) -> Reply {
    let (need, ok) = match c {
        Call::Draw { w, h, .. } => (Caps::DISPLAY, (1..=MAX_DRAW).contains(&w) && (1..=MAX_DRAW).contains(&h)),
        Call::Read { len, .. } => (Caps::FS_READ, (1..=MAX_READ).contains(&len)),
        Call::Send { len } => (Caps::NET, (1..=MAX_SEND).contains(&len)),
        Call::Sound(Sound::Open { way, ch, fmt, ms, rate }) => {
            (if way == Way::In { Caps::MIC } else { Caps::AUDIO }, (1..=32).contains(&ch) && fmt < 8 && (1..=2000).contains(&ms) && (4_000..=768_000).contains(&rate))
        }
        // Il permesso l'ha dato `Open`; chi lo perde si ritrova il suono chiuso.
        Call::Sound(Sound::Data { h, len }) => (Caps::none(), (h as usize) < SOUNDS && len <= MAX_SOUND),
        Call::Sound(Sound::Hold { h, .. } | Sound::Close { h }) => (Caps::none(), (h as usize) < SOUNDS),
        Call::Input => (Caps::INPUT, true),
        Call::Paint { len } => (Caps::DISPLAY, (1..=MAX_PAINT).contains(&len)),
        Call::Declare { len } => (Caps::DISPLAY, (1..=MAX_DECL).contains(&len)),
        Call::Pixels { len } => (Caps::DISPLAY, (PIXELS_REC..=MAX_PIXELS).contains(&len)),
        _ => return Reply::Denied(Deny::BadCall),
    };
    if !caps.has(need) {
        Reply::Denied(Deny::NoPerm)
    } else if !ok {
        Reply::Denied(Deny::BadCall)
    } else {
        Reply::Ok
    }
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    caps: Caps,
    min: Res,
    max: Res,
    grant: Res,
    /// In background: quota ferma al minimo finché non torna in primo piano.
    bg: bool,
}

/// Tabella delle app nel monolite. L'indice è l'endpoint dell'app sul bus (`1..N`).
pub struct Sandboxes<const N: usize> {
    slots: [Option<Slot>; N],
}

impl<const N: usize> Default for Sandboxes<N> {
    fn default() -> Self {
        Self { slots: [None; N] }
    }
}

impl<const N: usize> Sandboxes<N> {
    /// Avvia l'app con il solo minimo e apre il canale app ↔ monolite (nessun'altra regola).
    pub fn launch<Q: Quota, const E: usize, const D: usize>(
        &mut self,
        q: &mut Q,
        bus: &mut Bus<E, D>,
        app: u8,
        m: &AppManifest,
    ) -> Result<Machine, SandboxError> {
        let i = app as usize;
        if app == MONO || i >= N || self.slots[i].is_some() {
            return Err(SandboxError::BadId);
        }
        if cap(m.min, m.max) != m.min || allowed(m.caps, m.min) != m.min {
            return Err(SandboxError::BadManifest);
        }
        bus.allow(app, MONO).map_err(SandboxError::Bus)?;
        bus.allow(MONO, app).map_err(SandboxError::Bus)?;
        let grant = q.admit(app, m.min).map_err(SandboxError::Quota)?;
        self.slots[i] = Some(Slot { caps: m.caps, min: m.min, max: allowed(m.caps, m.max), grant, bg: false });
        Ok(grant)
    }

    /// Quota attuale dell'app, se esiste.
    pub fn grant(&self, app: u8) -> Option<Res> {
        self.slots.get(app as usize)?.map(|s| s.grant)
    }

    pub fn caps(&self, app: u8) -> Option<Caps> {
        self.slots.get(app as usize)?.map(|s| s.caps)
    }

    /// Tetto dell'app, dal suo manifest.
    pub fn max(&self, app: u8) -> Option<Res> {
        self.slots.get(app as usize)?.map(|s| s.max)
    }

    /// Esegue una chiamata. Ogni richiesta è tagliata a permessi e tetto prima del registro.
    pub fn handle<Q: Quota>(&mut self, q: &mut Q, app: u8, call: Call) -> Reply {
        let Some(Some(s)) = self.slots.get_mut(app as usize) else {
            return Reply::Denied(Deny::UnknownApp);
        };
        let r = match call {
            Call::Want(w) => q.request(app, if s.bg { s.min } else { cap(allowed(s.caps, w), s.max) }),
            Call::Idle => Ok(q.idle(app)),
            Call::Exit => {
                q.release(app);
                self.slots[app as usize] = None;
                return Reply::Granted(Res::default());
            }
            Call::Draw { .. } | Call::Read { .. } | Call::Send { .. } | Call::Sound(_) | Call::Input | Call::Time | Call::Paint { .. } | Call::Declare { .. } | Call::Pixels { .. } | Call::File { .. } => {
                return content(s.caps, call);
            }
        };
        match r {
            Ok(g) => {
                s.grant = g;
                Reply::Granted(g)
            }
            Err(_) => Reply::Denied(Deny::Quota),
        }
    }

    /// L'app va in background (`true`) o torna in primo piano. In background la quota scende al
    /// minimo e ci resta. Esito: l'app può continuare a girare? Senza `BACKGROUND` no: il kernel
    /// la tiene ferma finché non torna in primo piano. `None` se l'app non esiste.
    pub fn set_background<Q: Quota>(&mut self, q: &mut Q, app: u8, bg: bool) -> Option<bool> {
        let s = self.slots.get_mut(app as usize)?.as_mut()?;
        s.bg = bg;
        if bg {
            s.grant = q.idle(app);
        }
        Some(self.may_run(app))
    }

    /// Falso se l'app è in background senza permesso (anche dopo una revoca di `BACKGROUND`).
    pub fn may_run(&self, app: u8) -> bool {
        self.slots.get(app as usize).copied().flatten().is_some_and(|s| !s.bg || s.caps.has(Caps::BACKGROUND))
    }

    /// Toglie permessi (mai aggiunge). Le risorse legate al permesso tornano al sistema.
    /// Se il permesso serve al minimo dell'app, l'app non può più girare: viene chiusa (`None`).
    pub fn revoke<Q: Quota>(&mut self, q: &mut Q, app: u8, drop: Caps) -> Option<Res> {
        let i = app as usize;
        let s = self.slots.get_mut(i)?.as_mut()?;
        s.caps = s.caps.without(drop);
        s.max = allowed(s.caps, s.max);
        if allowed(s.caps, s.min) != s.min {
            q.release(app);
            self.slots[i] = None;
            return None;
        }
        let want = allowed(s.caps, s.grant);
        if want != s.grant {
            s.grant = q.request(app, want).ok()?;
        }
        Some(s.grant)
    }

    /// Serve tutti i messaggi in attesa per il monolite. Restituisce quanti ne ha serviti.
    pub fn serve<Q: Quota, const E: usize, const D: usize>(&mut self, q: &mut Q, bus: &mut Bus<E, D>) -> usize {
        let mut n = 0;
        while let Some(m) = bus.recv(MONO) {
            let reply = match Call::decode(m.payload()) {
                Some(c) => self.handle(q, m.from, c),
                None => Reply::Denied(Deny::BadCall),
            };
            // Coda dell'app piena o app ferma: la risposta si perde, l'app richiede.
            let _ = bus.send(MONO, m.from, &reply.encode());
            n += 1;
        }
        n
    }
}

/// Metà dell'app: conosce solo il proprio endpoint e la macchina che vede.
#[derive(Clone, Copy, Debug)]
pub struct AppLayer {
    pub ep: u8,
    pub machine: Machine,
}

impl AppLayer {
    pub fn new(ep: u8, machine: Machine) -> Self {
        Self { ep, machine }
    }

    pub fn call<const E: usize, const D: usize>(&self, bus: &mut Bus<E, D>, c: Call) -> Result<(), BusError> {
        bus.send(self.ep, MONO, &c.encode())
    }

    /// Legge la risposta e aggiorna la macchina vista. `None` se non c'è ancora risposta.
    pub fn poll<const E: usize, const D: usize>(&mut self, bus: &mut Bus<E, D>) -> Option<Reply> {
        let r = Reply::decode(bus.recv(self.ep)?.payload())?;
        if let Reply::Granted(g) = r {
            self.machine = g;
        }
        Some(r)
    }
}

/// Prova all'avvio, uguale su x86-64 e ARM64: un'app parte col minimo, cresce, resta sotto la
/// riserva, va in attesa, perde un permesso ed esce. Nessun hardware coinvolto.
pub fn selftest() -> bool {
    use crate::ledger::Ledger;
    let r = |c, g, ram, v| Res { cpu_threads: c, gpu_pct: g, ram_kb: ram, vram_kb: v };
    let mut q = Ledger::<4>::new(r(8, 100, 1 << 20, 1 << 19), 10, Res::default());
    let mut bus = Bus::<4, 4>::new(4);
    let mut sb = Sandboxes::<4>::default();
    let m = AppManifest {
        name: "prova",
        caps: Caps::DISPLAY.union(Caps::INPUT),
        min: r(1, 0, 4096, 0),
        max: r(8, 100, 1 << 20, 1 << 19),
    };
    let Ok(g) = sb.launch(&mut q, &mut bus, 1, &m) else { return false };
    let mut app = AppLayer::new(1, g);
    let mut ask = |sb: &mut Sandboxes<4>, q: &mut Ledger<4>, bus: &mut Bus<4, 4>, c| {
        app.call(bus, c).ok()?;
        sb.serve(q, bus);
        app.poll(bus).map(|_| app.machine)
    };
    let started = g == m.min;
    let grown = ask(&mut sb, &mut q, &mut bus, Call::Want(r(4, 40, 1 << 16, 1 << 16))) == Some(r(4, 40, 1 << 16, 1 << 16));
    let capped = ask(&mut sb, &mut q, &mut bus, Call::Want(m.max)).is_some_and(|x| x.cpu_threads == 7 && x.gpu_pct == 90);
    let idle = ask(&mut sb, &mut q, &mut bus, Call::Idle) == Some(m.min);
    let revoked = sb.revoke(&mut q, 1, Caps::DISPLAY) == Some(m.min) && !sb.caps(1).is_some_and(|c| c.has(Caps::DISPLAY));
    let gone = ask(&mut sb, &mut q, &mut bus, Call::Exit) == Some(Res::default()) && q.granted() == Res::default();
    started && grown && capped && idle && revoked && gone
}
