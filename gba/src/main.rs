//! HaikuOS su GBA: avvio, stato del sistema, misure, spazio di lavoro.
//! Nessun bootloader separato: questa ROM è il primo stadio.
#![no_std]
#![no_main]

mod font8;
#[allow(dead_code)]
#[path = "../../office/src/text.rs"]
mod office_text;
mod alloc;
mod apps;
mod ascon;
mod calc;
mod calc_ui;
mod compositor;
mod desktop;
mod gui;
mod terminal;
mod reminders;
mod font;
mod fs;
mod chess;
mod editor;
#[allow(dead_code)]
mod media_ui;
mod glyph;
mod fontmgr;
mod monolith;
mod persist;
mod surfaces;
mod space;
mod sram;
mod workspace;

use core::arch::global_asm;
use core::cell::RefCell;
use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use fs::FILES;
use monolith::{Monolith, AGENT_BYTES, MAX_PROGRAMS, MONOLITH_BYTES, RAM_BYTES, SLOT_BYTES};
use workspace::{child_name, Action, Workspace};

/// Tag letto da mGBA e dalle flashcart: indica una SRAM da 32 KB. Allineato a 4: molti lo cercano solo lì.
#[repr(C, align(4))]
struct Tag([u8; 12]);
#[used]
static SAVE_TAG: Tag = Tag(*b"SRAM_V113\0\0\0");

// Header ROM (0x00-0xBF) e avvio in ARM. Il BIOS della console vera controlla logo e complemento:
// senza, la cartuccia non parte (gli emulatori non lo controllano).
global_asm!(
    ".section .text.start,\"ax\",%progbits",
    ".code 32",
    ".global _start",
    "_start:",
    "    b 2f",
    "    .byte 0x24,0xFF,0xAE,0x51,0x69,0x9A,0xA2,0x21,0x3D,0x84,0x82,0x0A,0x84,0xE4,0x09,0xAD,0x11,0x24,0x8B,0x98,0xC0,0x81,0x7F,0x21,0xA3,0x52",
    "    .byte 0xBE,0x19,0x93,0x09,0xCE,0x20,0x10,0x46,0x4A,0x4A,0xF8,0x27,0x31,0xEC,0x58,0xC7,0xE8,0x33,0x82,0xE3,0xCE,0xBF,0x85,0xF4,0xDF,0x94",
    "    .byte 0xCE,0x4B,0x09,0xC1,0x94,0x56,0x8A,0xC0,0x13,0x72,0xA7,0xFC,0x9F,0x84,0x4D,0x73,0xA3,0xCA,0x9A,0x61,0x58,0x97,0xA3,0x27,0xFC,0x03",
    "    .byte 0x98,0x76,0x23,0x1D,0xC7,0x61,0x03,0x04,0xAE,0x56,0xBF,0x38,0x84,0x00,0x40,0xA7,0x0E,0xFD,0xFF,0x52,0xFE,0x03,0x6F,0x95,0x30,0xF1",
    "    .byte 0x97,0xFB,0xC0,0x85,0x60,0xD6,0x80,0x25,0xA9,0x63,0xBE,0x03,0x01,0x4E,0x38,0xE2,0xF9,0xA2,0x34,0xFF,0xBB,0x3E,0x03,0x44,0x78,0x00",
    "    .byte 0x90,0xCB,0x88,0x11,0x3A,0x94,0x65,0xC0,0x7C,0x63,0x87,0xF0,0x3C,0xAF,0xD6,0x25,0xE4,0x8B,0x38,0x0A,0xAC,0x72,0x21,0xD4,0xF8,0x07",
    "    .ascii \"HAIKUOS\"",
    "    .space 12 - 7, 0",
    "    .ascii \"HKOS\"",
    "    .ascii \"00\"",
    "    .byte 0x96, 0",
    "    .space 9, 0",
    // 0xBD: -(somma dei byte 0xA0..0xBC) - 0x19. Da rifare se cambiano titolo o codici.
    "    .byte 0xA8",
    "    .space 2, 0",
    "2:",
    // Stack in cima alla EWRAM: il frame di `rust_main` (~36 KB) non entra nei 32 KB di IWRAM.
    "    ldr sp, =0x02040000",
    "    ldr r0, =__sidata",
    "    ldr r1, =__sdata",
    "    ldr r2, =__edata",
    "3:  cmp r1, r2",
    "    ldrlo r3, [r0], #4",
    "    strlo r3, [r1], #4",
    "    blo 3b",
    "    ldr r1, =__sbss",
    "    ldr r2, =__ebss",
    "    mov r3, #0",
    "4:  cmp r1, r2",
    "    strlo r3, [r1], #4",
    "    blo 4b",
    "    ldr r0, =rust_main",
    "    orr r0, r0, #1",
    "    bx r0",
);

const VRAM: usize = 0x0600_0000;
const DISPCNT: *mut u16 = 0x0400_0000 as *mut u16;
const KEYINPUT: *const u16 = 0x0400_0130 as *const u16;
const TM0: usize = 0x0400_0100;
const TM1: usize = 0x0400_0104;
const W: usize = 240;

const fn rgb(r: u16, g: u16, b: u16) -> u16 {
    r | (g << 5) | (b << 10)
}
const BLACK: u16 = rgb(0, 0, 0);
const GREEN: u16 = rgb(4, 24, 6);
const BLUE: u16 = rgb(6, 14, 28);
const ORANGE: u16 = rgb(30, 16, 2);
const GREY: u16 = rgb(10, 10, 10);
const DARK: u16 = rgb(3, 3, 4);
const WHITE: u16 = rgb(31, 31, 31);
const RED: u16 = rgb(31, 0, 0);


fn fill(x: usize, y: usize, w: usize, h: usize, c: u16) {
    for yy in y..y + h {
        for xx in x..x + w {
            // Mode 3: framebuffer 240x160 a 16 bit.
            unsafe { write_volatile((VRAM as *mut u16).add(yy * W + xx), c) };
        }
    }
}

/// Barra della memoria: lunghezze proporzionali al pool totale (216 px).
fn draw_memory(granted: &[usize; MAX_PROGRAMS]) {
    const BAR_W: usize = 216;
    let px = |bytes: usize| bytes * BAR_W / RAM_BYTES;
    let mut x = 12;
    for (bytes, c) in [(MONOLITH_BYTES, GREEN), (AGENT_BYTES, BLUE)] {
        let w = px(bytes);
        fill(x, 30, w, 24, c);
        x += w;
    }
    for &b in granted.iter().filter(|&&b| b != 0) {
        let w = px(b);
        fill(x, 30, w, 24, ORANGE);
        x += w;
    }
    fill(x, 30, 12 + BAR_W - x, 24, DARK);
}

/// Quattro slot: arancio se assegnato, grigio se libero.
fn draw_slots(granted: &[usize; MAX_PROGRAMS]) {
    for (i, &b) in granted.iter().enumerate() {
        let c = if b != 0 { ORANGE } else { GREY };
        fill(12 + i * 56, 80, 40, 40, c);
    }
}

/// Un valore a 32 bit come riga di 32 quadretti (1 = colorato). Bit alto a sinistra.
fn draw_bits(y: usize, v: u32, c: u16) {
    for i in 0..32 {
        if v & (1 << (31 - i)) != 0 {
            fill(4 + i * 7, y, 6, 8, c);
        }
    }
}

/// Cicli (prescaler 1) impiegati da `f`, con TM0+TM1 in cascata (32 bit).
fn cycles<F: FnOnce()>(f: F) -> u32 {
    unsafe {
        write_volatile(TM0 as *mut u16, 0);
        write_volatile((TM0 + 2) as *mut u16, 0);
        write_volatile(TM1 as *mut u16, 0);
        write_volatile((TM1 + 2) as *mut u16, 0);
        write_volatile((TM0 + 2) as *mut u16, 0x0080);
        write_volatile((TM1 + 2) as *mut u16, 0x0084);
    }
    f();
    let t = now();
    unsafe {
        write_volatile((TM0 + 2) as *mut u16, 0);
        write_volatile((TM1 + 2) as *mut u16, 0);
    }
    t
}

fn now() -> u32 {
    loop {
        let hi1 = unsafe { read_volatile(TM1 as *const u16) };
        let lo = unsafe { read_volatile(TM0 as *const u16) };
        let hi2 = unsafe { read_volatile(TM1 as *const u16) };
        if hi1 == hi2 {
            return ((hi1 as u32) << 16) | lo as u32;
        }
    }
}

/// Tasti premuti (1 = premuto). Il registro è attivo basso.
fn keys() -> u16 {
    !unsafe { read_volatile(KEYINPUT) } & 0x03FF
}

/// Campione di entropia per il seme del vault: timer, riga di scansione e tasti premuti.
/// Il GBA non ha un generatore hardware: l'entropia è limitata (vedi docs/apps-system.md).
fn entropia(tasti: u16) -> u64 {
    const TM0: *const u16 = 0x0400_0100 as *const u16;
    const TM1: *const u16 = 0x0400_0104 as *const u16;
    const VCOUNT: *const u16 = 0x0400_0006 as *const u16;
    unsafe {
        (read_volatile(TM0) as u64) << 32 ^ (read_volatile(TM1) as u64) << 16 ^ read_volatile(VCOUNT) as u64 ^ (tasti as u64) << 48
    }
}

/// Scrive il file cifrato della cassaforte nello spazio utente, se è cambiato.
fn salva_cassa(c: &mut apps::vault::Cassa, p: &mut persist::Persist<space::Window<'_, sram::Sram>>) {
    if !c.da_salvare {
        return;
    }
    if p.fs().find_name(apps::vault::NOME).is_none() && p.create(apps::vault::NOME, 0).is_err() {
        c.esito = b"ERRORE SALVATAGGIO";
        c.da_salvare = false;
        return;
    }
    let ok = p.write(apps::vault::NOME, 0, apps::vault::CAP, &c.blob[..c.blob_len]).is_ok() && p.sync().is_ok();
    c.da_salvare = false;
    if !ok {
        c.esito = b"ERRORE SALVATAGGIO";
    }
}

fn draw_workspace(ws: &Workspace, p: &persist::Persist<space::Window<'_, sram::Sram>>) {
    // Solo le 4 tinte della bibbia: T0 sfondo, T3 barra, T1 selezione, T2 file, T3 cartelle.
    use desktop::{T0, T1, T2, T3};
    fill(0, 0, W, 160, T0);
    // Barra della directory corrente: lunghezza = percorso.
    let bar = (ws.cwd().len() * 8 + 8).min(232);
    fill(4, 4, bar, 8, T3);
    let mut ids = [0usize; FILES];
    let n = p.fs().list(ws.cwd(), &mut ids);
    for i in 0..n {
        let x = 8 + (i % 7) * 30;
        let y = 24 + (i / 7) * 30;
        if i == ws.sel() {
            fill(x - 2, y - 2, 26, 26, T1);
        }
        let c = if p.fs().is_dir(ids[i]) { T3 } else { T2 };
        fill(x, y, 22, 22, c);
    }
    // File aperto: una barra verde proporzionale alla lunghezza.
    if let Some(id) = ws.open_id() {
        let len = p.fs().len_of(id).unwrap_or(0);
        fill(4, 140, (len * 2).min(232), 8, T2);
    }
    // Conferma formattazione: fascia rossa, A = formatta (verde), B = annulla (grigio).
    if ws.confirming() {
        fill(0, 100, W, 40, T2);
        fill(20, 110, 60, 20, T3);
        fill(W - 80, 110, 60, 20, T1);
    }
}

/// Ridisegna il visualizzatore: testo verde, carattere in attesa arancio, riga di stato blu,
/// poi compone in VRAM. `status`: messaggio dopo un salvataggio.
fn draw_editor(surf: &mut surfaces::Surfaces, ed: &editor::Editor, status: Option<&[u8]>) {
    if let Some(px) = surf.pixels_mut(0) {
        px.fill(BLACK);
        glyph::draw_wrapped(px, surfaces::SW, surfaces::SH, ed.text(), ed.pos(), ed.pending(), GREEN, ORANGE);
        if let Some(msg) = status {
            glyph::draw_text(px, surfaces::SW, surfaces::SH, 2, 40, msg, BLUE);
        }
    }
    let fb = unsafe { core::slice::from_raw_parts_mut(VRAM as *mut u16, W * 160) };
    surf.compose_into(fb);
}

/// Editor a schermo intero della superficie 0 (il programma del visualizzatore).
/// Su/Giù/A/B modificano la riga; Select chiama `save`; Start esce e chiude la superficie.
fn run_editor(surf: &mut surfaces::Surfaces, m: &mut Monolith, text: &[u8], save: &mut dyn FnMut(&[u8]) -> bool) {
    let _ = surf.open(m, 0, 10, 20);
    let mut ed = editor::Editor::new();
    // Formato .txt: CRLF e CR diventano LF. Se non entra nel buffer, si carica il testo grezzo.
    let mut norm: office_text::Text<{ editor::MAX }> = office_text::Text::new();
    ed.load(if norm.load(text).is_ok() { norm.bytes() } else { text });
    draw_editor(surf, &ed, None);
    let mut prev = keys();
    loop {
        sram::vblank();
        let pressed = keys() & !prev;
        prev = keys();
        if pressed & workspace::KEY_START != 0 {
            break;
        }
        if pressed & workspace::KEY_SELECT != 0 {
            let msg: &[u8] = if save(ed.text()) { b"SALVATO" } else { b"ERRORE" };
            draw_editor(surf, &ed, Some(msg));
            continue;
        }
        let changed = if pressed & workspace::KEY_UP != 0 {
            ed.up();
            true
        } else if pressed & workspace::KEY_DOWN != 0 {
            ed.down();
            true
        } else if pressed & workspace::KEY_A != 0 {
            ed.commit()
        } else if pressed & workspace::KEY_B != 0 {
            ed.backspace()
        } else if pressed & KEY_L != 0 {
            ed.left()
        } else if pressed & KEY_R != 0 {
            ed.right()
        } else {
            false
        };
        if changed {
            draw_editor(surf, &ed, None);
        }
    }
    let _ = surf.close(m, 0);
}

/// File delle note: una per nota, `docs/nota0`..`docs/nota7`.
const NOTE_FILES: [&[u8]; apps::notes::N] = [
    b"docs/nota0", b"docs/nota1", b"docs/nota2", b"docs/nota3",
    b"docs/nota4", b"docs/nota5", b"docs/nota6", b"docs/nota7",
];

fn digit(n: usize) -> u8 {
    b'0' + (n % 10) as u8
}

/// Disegna le note: testo dell'editor sulla superficie, elenco "NOTA n DI m" in alto.
fn draw_notes(surf: &mut surfaces::Surfaces, ns: &apps::notes::Notes, status: Option<&[u8]>) {
    if let Some(px) = surf.pixels_mut(0) {
        px.fill(BLACK);
        glyph::draw_wrapped(px, surfaces::SW, surfaces::SH, ns.testo(), ns.pos(), ns.pending(), GREEN, ORANGE);
        if let Some(msg) = status {
            glyph::draw_text(px, surfaces::SW, surfaces::SH, 2, 40, msg, BLUE);
        }
    }
    let fb = unsafe { core::slice::from_raw_parts_mut(VRAM as *mut u16, W * 160) };
    surf.compose_into(fb);
    if ns.count() > 0 {
        let head = [b'N', b'O', b'T', b'A', b' ', digit(ns.selected() + 1), b' ', b'D', b'I', b' ', digit(ns.count())];
        glyph::draw_text(fb, W, 160, 10, 4, &head, GREEN);
    } else {
        glyph::draw_text(fb, W, 160, 10, 4, b"NESSUNA NOTA", GREEN);
    }
}

/// Note: l'editor a schermo intero, con l'elenco in alto.
/// Select+L/R cambia nota, Select+A ne crea una. Select, rilasciato da solo, salva tutte le note.
fn run_notes(surf: &mut surfaces::Surfaces, m: &mut Monolith, ns: &mut apps::notes::Notes, save: &mut dyn FnMut(usize, &[u8]) -> bool) {
    let _ = surf.open(m, 0, 10, 20);
    draw_notes(surf, ns, None);
    let mut prev = keys();
    let mut combo = false;
    loop {
        sram::vblank();
        let k = keys();
        let pressed = k & !prev;
        let released = prev & !k;
        prev = k;
        if pressed & workspace::KEY_START != 0 {
            break;
        }
        if pressed & workspace::KEY_SELECT != 0 {
            combo = false;
        }
        let sel = k & workspace::KEY_SELECT != 0;
        let mut changed = false;
        let mut status: Option<&[u8]> = None;
        if sel && pressed & !workspace::KEY_SELECT != 0 {
            combo = true;
            if pressed & KEY_L != 0 {
                changed = ns.scorri(-1);
            }
            if pressed & KEY_R != 0 {
                changed = ns.scorri(1) || changed;
            }
            if pressed & workspace::KEY_A != 0 {
                changed = ns.nuova();
            }
        } else if pressed & workspace::KEY_UP != 0 {
            ns.up();
            changed = true;
        } else if pressed & workspace::KEY_DOWN != 0 {
            ns.down();
            changed = true;
        } else if pressed & workspace::KEY_A != 0 {
            changed = ns.commit();
        } else if pressed & workspace::KEY_B != 0 {
            changed = ns.backspace();
        } else if pressed & KEY_L != 0 {
            changed = ns.left();
        } else if pressed & KEY_R != 0 {
            changed = ns.right();
        }
        if released & workspace::KEY_SELECT != 0 && !combo {
            let mut ok = true;
            for i in 0..ns.count() {
                ok &= save(i, ns.testo_di(i));
            }
            ns.mark_saved();
            status = Some(if ok { b"SALVATO" } else { b"ERRORE" });
            changed = true;
        }
        if changed {
            draw_notes(surf, ns, status);
        }
    }
    let _ = surf.close(m, 0);
}

/// Tasti L e R (dorsali): spostano il cursore nell'editor.
const KEY_R: u16 = 1 << 8;
const KEY_L: u16 = 1 << 9;

static mut SURFACES: surfaces::Surfaces = surfaces::Surfaces::new();
/// Superficie propria della calcolatrice (in EWRAM, non nello stack).
static mut MEDIA_SURF: [u16; media_ui::W * media_ui::H] = [0; media_ui::W * media_ui::H];
static mut CALC_SURF: [u16; calc_ui::SW * calc_ui::SH] = [0; calc_ui::SW * calc_ui::SH];

impl surfaces::Quota for Monolith {
    fn take(&mut self, p: usize, bytes: usize) -> Option<usize> {
        self.alloc(p, bytes).ok()
    }
    fn give(&mut self, p: usize, off: usize, bytes: usize) -> bool {
        self.free(p, off, bytes)
    }
}

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    // WAITCNT: ROM 3/1 con prefetch, SRAM 8 (valori dei giochi commerciali). Di base 4/2 senza prefetch.
    unsafe { core::ptr::write_volatile(0x0400_0204 as *mut u16, 0x4317) };
    // Stato iniziale: monolite attivo, agente pronto.
    let mut m = Monolith::new();
    for p in 0..MAX_PROGRAMS {
        m.register(p);
    }
    // Sequenza di boot: 3 concessi, il quarto negato dallo slot riservato, poi revoca e riassegna.
    let _ = m.request(0, SLOT_BYTES);
    let _ = m.request(1, SLOT_BYTES);
    let _ = m.request(2, SLOT_BYTES);
    let _ = m.request(3, SLOT_BYTES);
    m.revoke(1);
    let _ = m.request(3, SLOT_BYTES);
    let alloc_ok = match m.alloc(0, 4096) {
        Ok(off) => m.free(0, off, 4096),
        Err(_) => false,
    };
    let granted = [m.grant_of(0), m.grant_of(1), m.grant_of(2), m.grant_of(3)];

    unsafe { write_volatile(DISPCNT, 0x0403) }; // mode 3, BG2 attivo
    fill(0, 0, W, 160, BLACK);
    fill(12, 12, 216, 12, GREEN); // titolo: monolite attivo
    draw_memory(&granted);
    draw_slots(&granted);
    fill(12, 130, 16, 16, GREEN); // monolite: vivo
    fill(36, 130, 16, 16, BLUE); // agente: pronto

    // Due spazi nella SRAM: sistema (contatore di avvii) e utente (file e directory).
    let dev = RefCell::new(sram::Sram);
    let mut sp = space::Spaces::open(&dev, sram::SIZE / 2, sram::SIZE / 2);
    let mut b = [0u8; 1];
    let found = sp.sys.read(b"boots", space::SYS_CAP, &mut b) == Ok(1);
    if !found {
        let _ = sp.sys.create(b"boots", space::SYS_CAP);
    }
    let boots = if found { b[0].wrapping_add(1) } else { 1 };
    let ok = sp.sys.write(b"boots", space::SYS_CAP, 1, &[boots]).is_ok() && sp.sys.sync().is_ok();
    let _ = sp.usr.mkdir(b"docs", 0);
    // Il file di esempio si crea solo al primo avvio: non sovrascrive il testo salvato.
    if sp.usr.read(b"docs/hello", 0, &mut [0u8; 1]).is_err() {
        let _ = sp.usr.create(b"docs/hello", 0);
        let _ = sp.usr.write(b"docs/hello", 0, 64, b"hello haikuos");
    }
    fill(60, 130, 16, 16, if ok { GREEN } else { ORANGE }); // persistenza: ok
    fill(84, 130, 16, 16, if alloc_ok { GREEN } else { ORANGE }); // allocatore: ok
    for i in 0..(boots as usize).min(8) {
        fill(12 + i * 20, 146, 12, 10, BLUE); // avvii salvati
    }
    for _ in 0..180 {
        sram::vblank();
    }

    // Misure (cicli di timer, emulatore mGBA): media di alloc+free e di sync con 100 byte.
    let _ = sp.usr.create(b"bench", 0);
    let mut sum_alloc = 0u32;
    for _ in 0..100 {
        sum_alloc = sum_alloc.wrapping_add(cycles(|| {
            if let Ok(off) = m.alloc(0, 4096) {
                m.free(0, off, 4096);
            }
        }));
    }
    let data = [0xA5u8; 100];
    let mut sum_sync = 0u32;
    for _ in 0..10 {
        let _ = sp.usr.write(b"bench", 0, 128, &data);
        sum_sync = sum_sync.wrapping_add(cycles(|| {
            let _ = sp.usr.sync();
        }));
    }
    // Ascon per blocchi da 64 byte: media per blocco (128 blocchi = 8 KB), e controllo di apertura.
    let key = [0x42u8; 16];
    let pt = [0x5Au8; 64];
    let mut ct = [0u8; 80];
    let mut plain = [0u8; 64];
    let mut sum_seal = 0u32;
    for b in 0..128u32 {
        sum_seal = sum_seal.wrapping_add(cycles(|| ascon::seal_block(&key, 1, 1, b, &pt, &mut ct)));
    }
    let mut sum_open = 0u32;
    let mut bad = 0u32;
    for b in 0..128u32 {
        ascon::seal_block(&key, 1, 1, b, &pt, &mut ct);
        let mut r = false;
        sum_open = sum_open.wrapping_add(cycles(|| r = ascon::open_block(&key, 1, 1, b, &ct, &mut plain)));
        if !r { bad += 1; }
    }
    let ok = bad == 0 && plain == pt;
    fill(200, 140, 20, 10, if ok { GREEN } else { BLUE }); // verde = aperture e testo corretti
    fill(0, 0, W, 160, BLACK);
    draw_bits(40, sum_alloc / 100, ORANGE); // alloc+free, cicli
    draw_bits(70, sum_sync / 10, GREEN); // sync 100 byte, cicli
    draw_bits(100, sum_seal / 128, ORANGE); // Ascon seal, per blocco da 64 byte
    draw_bits(120, sum_open / 128, if ok { GREEN } else { BLUE }); // Ascon open, per blocco
    // Gestore dei font: installa il font di ROM (3×5), lo imposta di sistema e ne mostra l'anteprima.
    let mut fm = fontmgr::FontMgr::new();
    let _ = fm.install(b"Sistema 3x5");
    let _ = fm.set_system(0);
    let vram = unsafe { core::slice::from_raw_parts_mut(VRAM as *mut u16, W * 160) };
    fm.preview(vram, W, 160, 12, 136, b"FONT OK", WHITE);
    // Schermata delle misure: resta finché non si preme A.
    while keys() & workspace::KEY_A == 0 {
        sram::vblank();
    }
    while keys() & workspace::KEY_A != 0 {
        sram::vblank();
    }

    // Demo: superfici dei programmi 0, 2 e 3 (quota dal monolite), composte in VRAM.
    let surf = unsafe { &mut *core::ptr::addr_of_mut!(SURFACES) };
    fill(0, 0, W, 160, BLACK);
    let _ = surf.open(&mut m, 0, 10, 20);
    let _ = surf.open(&mut m, 2, 50, 50);
    let _ = surf.open(&mut m, 3, 100, 70);
    if let Some(px) = surf.pixels_mut(2) {
        px.fill(BLUE);
    }
    if let Some(px) = surf.pixels_mut(3) {
        px.fill(ORANGE);
    }
    // Primo programma grafico: visualizzatore di testo. Legge docs/hello dal file system.
    let mut t = [0u8; editor::MAX];
    let n = sp.usr.read(b"docs/hello", 0, &mut t).unwrap_or(0);
    run_editor(surf, &mut m, &t[..n], &mut |txt| {
        sp.usr.write(b"docs/hello", 0, editor::MAX, txt).is_ok() && sp.usr.sync().is_ok()
    });
    // Chiusura: ogni programma riottiene la sua quota.
    for p in [2, 3] {
        let _ = surf.close(&mut m, p);
    }

    // Desktop del concept: croce per scegliere un'icona, A apre, B chiude la finestra.
    // Il lanciatore avvia a schermo intero FILES (spazio di lavoro) e NOTES (editor). Start = FILES.
    let mut dk = desktop::Desktop::new();
    dk.demo_reminders();
    let fb = unsafe { core::slice::from_raw_parts_mut(VRAM as *mut u16, W * 160) };
    let surf = unsafe { &mut *core::ptr::addr_of_mut!(CALC_SURF) };
    let media = unsafe { &mut *core::ptr::addr_of_mut!(MEDIA_SURF) };
    loop {
    dk.draw_calc(surf);
    dk.draw_media(media);
    desktop::paint(fb, &dk, surf, media, sp.usr.fs());
    // START ancora premuto da chi ha chiuso l'editor: non deve aprire subito FILES.
    while keys() & workspace::KEY_START != 0 {
        sram::vblank();
    }
    while keys() & workspace::KEY_START == 0 && !dk.run_requested() {
        sram::vblank();
        let ticked = dk.tick();
        dk.apps.cassa.seme = apps::vault::mescola(dk.apps.cassa.seme, entropia(keys()));
        let cambio = dk.step(keys(), sp.usr.fs()) | ticked;
        salva_cassa(&mut dk.apps.cassa, &mut sp.usr);
        if cambio {
            dk.draw_calc(surf);
            dk.draw_media(media);
    desktop::paint(fb, &dk, surf, media, sp.usr.fs());
        }
    }
    while keys() & workspace::KEY_START != 0 {
        sram::vblank();
    }
    let app = dk.take_run().unwrap_or(desktop::App::Files);
    if app == desktop::App::Notes {
        // Carica le note fino all'ultima non vuota, in ordine. Senza note, migra docs/hello.
        let mut ns = apps::notes::Notes::new();
        let mut t = [0u8; editor::MAX];
        let last = (0..apps::notes::N).rev().find(|&i| sp.usr.read(NOTE_FILES[i], 0, &mut [0u8; 1]).unwrap_or(0) > 0);
        match last {
            Some(last) => {
                for i in 0..=last {
                    let n = sp.usr.read(NOTE_FILES[i], 0, &mut t).unwrap_or(0);
                    ns.nuova();
                    ns.carica(i, &t[..n]);
                }
            }
            None => {
                let n = sp.usr.read(b"docs/hello", 0, &mut t).unwrap_or(0);
                if n > 0 {
                    ns.nuova();
                    ns.carica(0, &t[..n]);
                }
            }
        }
        ns.seleziona(0);
        ns.mark_saved();
        fill(0, 0, W, 160, BLACK);
        let surf = unsafe { &mut *core::ptr::addr_of_mut!(SURFACES) };
        run_notes(surf, &mut m, &mut ns, &mut |i, txt| {
            sp.usr.write(NOTE_FILES[i], 0, editor::MAX, txt).is_ok() && sp.usr.sync().is_ok()
        });
        continue;
    }
    // Spazio di lavoro sullo spazio utente: tasti per navigare, Start crea un file, L torna al desktop.
    // Stessa cartella del terminale: il file manager non ha stato proprio all'avvio.
    let mut ws = Workspace::new_at(sp.usr.fs(), dk.term.cwd());
    loop {
        if keys() & workspace::KEY_L != 0 {
            while keys() & workspace::KEY_L != 0 {
                sram::vblank();
            }
            dk.term.set_cwd(ws.cwd());
            break;
        }
        sram::vblank();
        let _ = sp.sys.frame();
        let _ = sp.usr.frame();
        match ws.step(sp.usr.fs(), keys()) {
            Action::Create => {
                let mut ids = [0usize; FILES];
                let n = sp.usr.fs().list(ws.cwd(), &mut ids) as u8;
                let (nm, nl) = child_name(ws.cwd(), n);
                if nl > 0 && sp.usr.create(&nm[..nl], 0).is_ok() {
                    let _ = sp.usr.write(&nm[..nl], 0, 64, &[n; 8]);
                }
                ws.dirty = true;
            }
            Action::Back => {
                // B nella radice: torna al desktop; il terminale riprende la cartella mostrata.
                dk.term.set_cwd(ws.cwd());
                break;
            }
            Action::FormatSys => {
                // Il workspace agisce con la capacità di sistema: formatta solo lo spazio di sistema.
                let _ = sp.format_system(space::SYS_CAP);
                ws.dirty = true;
            }
            Action::FormatAsk => {}
            Action::File => {
                // A su un file: lo apre nel visualizzatore. Start torna allo spazio di lavoro.
                if let Some(id) = ws.open_id() {
                    let mut name = [0u8; 24];
                    let nl = sp.usr.fs().info(id).map(|(nm, _)| nm.len().min(name.len())).unwrap_or(0);
                    if let Some((nm, _)) = sp.usr.fs().info(id) {
                        name[..nl].copy_from_slice(&nm[..nl]);
                    }
                    let mut buf = [0u8; editor::MAX];
                    let n = sp.usr.read(&name[..nl], 0, &mut buf).unwrap_or(0);
                    fill(0, 0, W, 160, BLACK);
                    let surf = unsafe { &mut *core::ptr::addr_of_mut!(SURFACES) };
                    run_editor(surf, &mut m, &buf[..n], &mut |txt| {
                        sp.usr.write(&name[..nl], 0, editor::MAX, txt).is_ok() && sp.usr.sync().is_ok()
                    });
                }
                ws.dirty = true;
            }
            _ => {}
        }
        if ws.dirty {
            draw_workspace(&ws, &sp.usr);
            ws.dirty = false;
        }
    }
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    // Schermo bianco (forced blank): un panic non sembra un blocco.
    unsafe { DISPCNT.write_volatile(0x80) };
    loop {}
}
