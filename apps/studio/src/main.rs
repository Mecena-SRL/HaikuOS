//! Haiku Studio isolato (ring 3): l'editor di giochi (`studio/`) in una finestra della scrivania.
//! Disegna a pixel in due bitmap sue e dice con `Pixels` quale è finita: la scrivania la mostra sul
//! posto, senza copiarla. Il puntatore arriva come messaggio (`SYS_PTR`), i tasti come per le altre
//! app; i giochi `.hgame` sono file dati dall'utente (Apri con) o nuovi in Documenti, come per Testo.
//! Il gioco gira nella finestra; lo schermo intero è quello del sistema (F11, Esc per uscire).
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;

use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;
use haiku_studio::art::Px;
use haiku_studio::editor::EdKey;
use haiku_studio::model::Project;
use haiku_studio::shell::{Out, Shell};
use haiku_studio::{format as hg, presets};
use kit::*;

/// Giochi di esempio, con i loro titoli (Ctrl+O passa al seguente).
const DEMOS: [&str; 4] = [
    include_str!("../../../studio/games/faro.hgame"),
    include_str!("../../../studio/games/mostri.hgame"),
    include_str!("../../../studio/games/kart.hgame"),
    include_str!("../../../studio/games/citta.hgame"),
];
const TITLES: [&[u8]; 4] = [b"Il Faro di Sale", b"Cronache di Vallebruna", b"Turbo Valle", b"Terre del Fiume"];

/// Pixel al massimo di una bitmap: le due stanno nei dati dell'app (16 MB in tutto). Una finestra più
/// grande si disegna più piccola e la scrivania la ingrandisce.
const BUDGET: usize = 1_100_000;
/// Pila propria: lo stack utente è una pagina, il disegno di Studio ne vuole di più.
const STACK: usize = 512 * 1024;
/// Frequenza del sintetizzatore (il suono arriverà con l'audio PCM del sistema).
const RATE: u32 = 44_100;
/// Microsecondi di un tick del gioco (60 Hz).
const TICK_US: u64 = 16_667;
/// Messaggi e tasti come `haiku_mk::sandbox` e `iso.rs` (`KEY_SYS`, `SYS_PTR`, modificatori).
const KEY_SYS: u32 = 0x8000_0000;
const SYS_PTR: u32 = 1 << 27;
const PTR_LEFT: u32 = 1 << 29;
const SYS_AREA: u32 = 1 << 28;
const K_ALT: u32 = 1 << 25;
const K_SHIFT: u32 = 1 << 26;
const K_F1: u32 = K_UP + 16;
const PIXELS: [u8; 12] = [18, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const EXIT: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[repr(C)]
struct Mail {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut MAIL: Mail = Mail { cmds: [0; 16384], reply: [0; 16] };
/// Le due bitmap: si disegna in una e l'altra è quella finita.
static mut SURF: [[u32; BUDGET]; 2] = [[0; BUDGET]; 2];
#[repr(align(16))]
struct Stack([u8; STACK]);
static mut STACK_MEM: Stack = Stack([0; STACK]);

/// Richiesta `File` `op` sul file `h` (1 leggi da `off`, 3 nome): i byte della risposta.
fn ask(m: &mut Mail, op: u8, h: u8, off: u32) -> Option<&[u8]> {
    let mut d = Cmds { b: &mut m.cmds, n: 0 };
    d.req(op, h, b"", off, &[], &mut m.reply);
    let n = d.file_wait(&mut m.reply)?;
    Some(&m.cmds[..n])
}

/// Legge tutto il file `h` dato dall'utente.
fn load(m: &mut Mail, h: u8) -> Option<String> {
    let mut v = Vec::new();
    loop {
        let b = ask(m, 1, h, v.len() as u32)?;
        v.extend_from_slice(b);
        if b.len() < 4096 {
            return String::from_utf8(v).ok();
        }
    }
}

/// Nome del file di un gioco: il suo titolo, senza barre, che il sistema rende libero.
fn file_name(title: &str) -> String {
    let t: String = title.chars().map(|c| if c == '/' || c.is_control() { '-' } else { c }).take(80).collect();
    let t = t.trim().trim_start_matches('.');
    alloc::format!("{}.hgame", if t.is_empty() { "Nuovo gioco" } else { t })
}

/// Tasto della scrivania (`iso::code`) come tasto di Studio; `None` per quelli che non usa.
fn edkey(k: u32) -> Option<EdKey> {
    if k & K_ALT != 0 {
        return None;
    }
    let (ctrl, shift) = (k & K_CTRL != 0, k & K_SHIFT != 0);
    let c = k & 0x00FF_FFFF;
    Some(match c {
        13 => EdKey::Enter,
        8 => EdKey::Backspace,
        9 if shift => EdKey::BackTab,
        9 => EdKey::Tab,
        27 => EdKey::Esc,
        K_UP => EdKey::Up,
        K_DOWN => EdKey::Down,
        K_LEFT => EdKey::Left,
        K_RIGHT => EdKey::Right,
        K_PGUP => EdKey::PageUp,
        K_PGDN => EdKey::PageDown,
        K_HOME => EdKey::Home,
        K_END => EdKey::End,
        K_DEL => EdKey::Delete,
        c if (K_F1..K_F1 + 12).contains(&c) => EdKey::F((c - K_F1 + 1) as u8),
        c if ctrl => EdKey::Ctrl(char::from_u32(c)?.to_ascii_lowercase()),
        c => EdKey::Char(char::from_u32(c)?),
    })
}

/// Progetto dell'esempio `i`.
fn demo(i: usize) -> Project {
    hg::parse(DEMOS[i % DEMOS.len()]).ok().filter(|p| !p.maps.is_empty()).or_else(|| hg::parse(&presets::starter("Nuovo gioco")).ok()).unwrap_or_default()
}

/// Un file nuovo in Documenti (op 5): il suo numero.
fn create(m: &mut Mail, name: &str) -> Option<u8> {
    let mut d = Cmds { b: &mut m.cmds, n: 0 };
    d.req(5, 0, name.as_bytes(), 0, &[], &mut m.reply);
    matches!(d.file_wait(&mut m.reply), Some(1..)).then(|| m.cmds[0])
}

/// Riscrive il file `h` con `b`.
fn write(m: &mut Mail, h: u8, b: &[u8]) -> bool {
    let mut off = 0;
    for part in b.chunks(4000).chain(b.is_empty().then_some(&b[..0])) {
        let mut d = Cmds { b: &mut m.cmds, n: 0 };
        d.req(2, h, b"", off, part, &mut m.reply);
        if d.file_wait(&mut m.reply).is_none() {
            return false;
        }
        off += part.len() as u32;
    }
    true
}

struct Studio {
    sh: Shell,
    /// Area della finestra (pixel) e misura a cui si disegna (più piccola se l'area è grande).
    area: (i32, i32),
    size: (i32, i32),
    /// Bitmap su cui si disegna.
    back: usize,
    /// File del gioco dato dall'utente o creato in Documenti (0 = nessuno), esempio in vista.
    h: u8,
    demo: usize,
    /// Orologio: millisecondi dell'ultima lettura e microsecondi accumulati.
    ms: u32,
    us: u64,
    /// Prossimo fotogramma del gioco; da quando ci sono modifiche non salvate.
    next: u64,
    dirty_since: Option<u64>,
    /// In gioco ed esempio in vista l'ultima volta che si è dichiarato (voce spuntata).
    declared: (bool, usize),
    /// Scuro e accento del sistema (`SYS_TEMA`).
    tema: (bool, u32),
    /// Un gioco installato: si gioca e basta, senza editor.
    lettore: bool,
}

impl Studio {
    fn new(m: &mut Mail) -> Studio {
        call(&TIME, &mut m.reply);
        let ms = u32_at(&m.reply, 1);
        let mut sh = Shell::new(demo(0), 640, 400, RATE, 0);
        // Ogni passo di annulla è una copia del progetto: nel heap di 4 MB ne teniamo pochi.
        sh.set_undo(8);
        Studio { sh, area: (0, 0), size: (640, 400), back: 0, h: 0, demo: 0, ms, us: 0, next: 0, dirty_since: None, declared: (false, 0), tema: (false, 0x2B_59_E8), lettore: false }
    }

    fn now(&mut self, m: &mut Mail) -> u64 {
        call(&TIME, &mut m.reply);
        let ms = u32_at(&m.reply, 1);
        self.us += ms.wrapping_sub(self.ms) as u64 * 1000;
        self.ms = ms;
        self.us
    }

    /// Menu «Gioco» ed «Esempi».
    fn declare(&mut self, m: &mut Mail) {
        let mut d = Cmds { b: &mut m.cmds, n: 0 };
        d.sys();
        d.menu(b"Gioco");
        if self.lettore {
            d.item(3, 0, b"F9", b"Ricomincia");
            d.declare(&mut m.reply);
            self.declared = (self.sh.playing(), self.demo);
            return;
        }
        d.item(1, 0, b"Ctrl+S", b"Salva");
        d.sep();
        d.item(2, 0, b"F5", b"Gioca da qui");
        d.item(3, 0, b"F9", b"Gioca dall'inizio");
        d.sep();
        d.item(4, 0, b"Ctrl+E", b"Esporta come app");
        d.menu(b"Esempi");
        for (i, t) in TITLES.iter().enumerate() {
            d.item(10 + i as u16, if i == self.demo { 2 } else { 0 }, if i == 0 { &b"Ctrl+O"[..] } else { &b""[..] }, t);
        }
        d.declare(&mut m.reply);
        self.declared = (self.sh.playing(), self.demo);
    }

    /// Disegna alla misura giusta per l'area: quella dell'area, o più piccola se supera le bitmap.
    fn fit(&mut self) {
        let (w, h) = self.area;
        let mut q = 4;
        while ((w * 4 / q) * (h * 4 / q)) as usize > BUDGET {
            q += 1;
        }
        let size = ((w * 4 / q).max(1), (h * 4 / q).max(1));
        if size != self.size {
            self.size = size;
            self.sh.resize(size.0, size.1);
        }
    }

    /// Un fotogramma sulla bitmap di dietro; se ha disegnato la consegna alla scrivania.
    fn frame(&mut self, m: &mut Mail, now: u64) -> bool {
        let (w, h) = self.size;
        // SAFETY: un solo thread; la bitmap `back` non è quella consegnata.
        let buf = unsafe { &mut (*addr_of_mut!(SURF))[self.back] };
        let va = buf.as_ptr() as u64;
        // Il gioco ha i suoi colori: la tinta vale solo per l'editor.
        haiku_studio::theme::imposta((!self.sh.playing()).then_some(self.tema));
        let mut px = Px { px: &mut buf[..(w * h) as usize], w, h };
        if !self.sh.frame(now, &mut px) {
            return false;
        }
        m.cmds[..8].copy_from_slice(&va.to_le_bytes());
        m.cmds[8..12].copy_from_slice(&(w as u32).to_le_bytes());
        m.cmds[12..14].copy_from_slice(&(w as u16).to_le_bytes());
        m.cmds[14..16].copy_from_slice(&(h as u16).to_le_bytes());
        call(&PIXELS, &mut m.reply);
        self.back ^= 1;
        true
    }

    /// Cosa fare dopo un evento (salvare, chiudere).
    fn out(&mut self, m: &mut Mail, o: Out) {
        match o {
            Out::None => {}
            Out::Quit => {
                // La finestra si chiude (op 15 come Anteprima): poi l'app non serve più.
                let mut d = Cmds { b: &mut m.cmds, n: 0 };
                d.req(15, 0, b"", 0, &[], &mut m.reply);
                d.file_wait(&mut m.reply);
            }
            Out::Save(text) => {
                let st = if self.save(m, &text) {
                    let name = ask(m, 3, self.h, 0).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
                    alloc::format!("Salvato: {name}")
                } else {
                    "Non salvato: il disco non risponde.".into()
                };
                self.sh.saved(st);
                self.dirty_since = None;
            }
        }
    }

    /// Il gioco come app (`.hpk` di soli dati) in Documenti: doppio clic e si installa.
    fn export(&mut self, m: &mut Mail) {
        let p = &self.sh.ed.proj;
        let nome = file_name(&p.game.title);
        let nome = nome.trim_end_matches(".hgame");
        // L'id: le lettere del titolo che il formato accetta, e un numero che distingue il resto.
        let slug: String = nome.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        let n = nome.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
        let manifest = alloc::format!("id = \"gioco.{slug}-{n:08x}\"\nname = \"{}\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"gioco.hgame\"\n", nome.replace(['"', '\\', '#'], "'"));
        let testo = haiku_studio::format::write(p);
        // La coda firmata c'è per formato e non conta: un gioco di soli dati non ha autore da verificare
        // (il seme di soli zeri però non è una chiave).
        let esito = haiku_pkg::pack(&manifest, &[("gioco.hgame", testo.as_bytes(), 0)], &[1; 32], &[0; 64]).ok().and_then(|b| {
            let h = create(m, &alloc::format!("{nome}.hpk"))?;
            write(m, h, &b).then_some(())
        });
        self.sh.saved(match esito {
            Some(()) => alloc::format!("Esportato in Documenti: {nome}.hpk"),
            None => "Non esportato: il disco non risponde o il gioco è troppo grande.".into(),
        });
    }

    /// Il gioco di un'app installata, dalla sua cartella.
    fn installato(&mut self, m: &mut Mail) {
        let mut v = Vec::new();
        loop {
            let mut d = Cmds { b: &mut m.cmds, n: 0 };
            d.req(1, 0, b"gioco.hgame", v.len() as u32, &[], &mut m.reply);
            let Some(n) = d.file_wait(&mut m.reply) else { return };
            v.extend_from_slice(&m.cmds[..n]);
            if n < 4000 {
                break;
            }
        }
        let Some(p) = String::from_utf8(v).ok().and_then(|t| hg::parse(&t).ok()).filter(|p| !p.maps.is_empty()) else { return };
        self.sh.load(p);
        self.lettore = true;
        self.sh.key(EdKey::F(9));
    }

    /// Scrive il gioco: al primo salvataggio senza file ne crea uno nuovo in Documenti.
    fn save(&mut self, m: &mut Mail, text: &str) -> bool {
        if self.h == 0 {
            match create(m, &file_name(&self.sh.ed.proj.game.title)) {
                Some(h) => self.h = h,
                None => return false,
            }
        }
        write(m, self.h, text.as_bytes())
    }

    /// Un messaggio o un tasto dalla scrivania.
    fn key(&mut self, m: &mut Mail, k: u32) {
        if k & KEY_SYS != 0 {
            if k & SYS_PTR != 0 && k & SYS_AREA != 0 {
                // Area della finestra in pixel.
                let a = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
                if a != self.area && a.0 > 0 && a.1 > 0 {
                    self.area = a;
                    self.fit();
                }
            } else if k & SYS_PTR != 0 && k & 1 << 30 != 0 {
                self.tema = (k & 1 << 24 != 0, k & 0xFF_FFFF);
                self.sh.resize(self.size.0, self.size.1);
            } else if k & SYS_PTR != 0 {
                // Puntatore e tasto sinistro, in pixel dell'area: alla misura del disegno.
                let (x, y) = ((k >> 12 & 0xFFF) as i32 * self.size.0 / self.area.0.max(1), (k & 0xFFF) as i32 * self.size.1 / self.area.1.max(1));
                let o = self.sh.mouse(x, y, k & PTR_LEFT != 0);
                self.out(m, o);
            }
        } else if k & 0xFF00_0000 == K_OPEN {
            self.open(m, k as u8);
        } else if k & 0xFF00_0000 == K_MENU {
            let o = match k & 0xFFFF {
                1 => self.sh.key(EdKey::Ctrl('s')),
                2 => self.sh.key(EdKey::F(5)),
                3 => self.sh.key(EdKey::F(9)),
                4 => {
                    self.export(m);
                    Out::None
                }
                i @ 10..=13 => {
                    self.example(i as usize - 10);
                    Out::None
                }
                _ => Out::None,
            };
            self.out(m, o);
        } else if k & 0xF000_0000 != K_FILE {
            let Some(e) = edkey(k) else { return };
            if e == EdKey::Ctrl('e') && !self.sh.playing() {
                self.export(m);
                return;
            }
            if e == EdKey::Ctrl('o') && !self.sh.playing() {
                self.example((self.demo + 1) % DEMOS.len());
                return;
            }
            let o = self.sh.key(e);
            self.out(m, o);
        }
    }

    /// Un gioco di esempio al posto di quello in vista (senza file: il primo salvataggio ne crea uno).
    fn example(&mut self, i: usize) {
        self.demo = i;
        self.h = 0;
        self.sh.load(demo(i));
    }

    /// Il gioco che l'utente ha dato all'app (Apri con).
    fn open(&mut self, m: &mut Mail, h: u8) {
        let text = load(m, h).unwrap_or_default();
        let name = ask(m, 3, h, 0).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
        match hg::parse(&text) {
            Ok(p) if !p.maps.is_empty() => {
                self.h = h;
                self.sh.load(p);
                self.sh.saved(alloc::format!("Aperto: {name}"));
            }
            Ok(_) => self.fail(alloc::format!("{name}: nessuna mappa")),
            Err(e) => self.fail(alloc::format!("{name}: riga {}: {}", e.line, e.msg)),
        }
    }

    fn fail(&mut self, s: String) {
        self.sh.saved(s);
        self.sh.ed.status_err = true;
    }
}

extern "C" fn run() -> ! {
    // SAFETY: un solo thread; `MAIL` è all'inizio della pagina dati dell'app.
    let m = unsafe { &mut *addr_of_mut!(MAIL) };
    call(&WANT, &mut m.reply);
    let mut s = Studio::new(m);
    s.installato(m);
    s.declare(m);
    loop {
        while let Some(k) = next_key(&mut m.reply) {
            s.key(m, k);
        }
        let now = s.now(m);
        if s.lettore && !s.sh.playing() {
            s.sh.key(EdKey::F(9));
        }
        if s.declared != (s.sh.playing(), s.demo) {
            s.declare(m);
        }
        // In gioco 60 fotogrammi al secondo; nell'editor si disegna solo se qualcosa è cambiato.
        if s.area.0 > 0 && (!s.sh.playing() || now >= s.next) && s.frame(m, now) {
            s.next = now + TICK_US;
            continue;
        }
        // Salvataggio da solo: poco dopo l'ultima modifica, se il gioco ha già un file.
        if s.h != 0 && s.sh.ed.dirty && !s.sh.playing() {
            let since = *s.dirty_since.get_or_insert(now);
            if now.saturating_sub(since) > 2_000_000 {
                let text = hg::write(&s.sh.ed.proj);
                if s.save(m, &text) {
                    let st = s.sh.ed.status.clone();
                    s.sh.saved(st);
                }
                s.dirty_since = None;
            }
        } else {
            s.dirty_since = None;
        }
        call(&IDLE, &mut m.reply);
    }
}

#[no_mangle]
#[link_section = ".text._start"]
unsafe extern "C" fn _start() -> ! {
    // Pila propria in fondo ai dati, poi il programma: `run` non ritorna.
    core::arch::asm!(
        "lea rsp, [rip + {stack} + {size}]",
        "xor ebp, ebp",
        "call {main}",
        "ud2",
        stack = sym STACK_MEM,
        size = const STACK,
        main = sym run,
        options(noreturn)
    );
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // Fuori di scena: la finestra dice che l'app non c'è più, il sistema ne libera le risorse.
    let mut r = [0u8; 16];
    call(&EXIT, &mut r);
    loop {}
}
