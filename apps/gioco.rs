//! Parte comune dei giochi in finestra (app isolate a pixel, `Prog::pix` della scrivania): due bitmap, i tasti,
//! il puntatore e il giro. Ogni gioco dà solo il suo `Gioco`. Si include con `#[path = "../../gioco.rs"] mod gioco;`.
#[path = "kit.rs"]
pub mod kit;

use core::ptr::addr_of_mut;
use kit::*;

/// Pixel al massimo di una bitmap: una finestra più grande si disegna più piccola e la scrivania la ingrandisce.
/// Chi ha poco spazio (`punti-vga`, il DOS) tiene bitmap da 640×480.
#[allow(unexpected_cfgs)]
const BUDGET: usize = if cfg!(feature = "punti-vga") { 640 * 480 } else { 1_100_000 };
/// Pila propria (quella utente è una pagina).
const STACK: usize = 512 * 1024;
const KEY_SYS: u32 = 0x8000_0000;
const SYS_PTR: u32 = 1 << 27;
const SYS_AREA: u32 = 1 << 28;
const PTR_LEFT: u32 = 1 << 29;
const SYS_TEMA: u32 = 1 << 30;
const PIXELS: [u8; 12] = [18, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const EXIT: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

pub trait Gioco {
    /// Nuova misura del disegno, in pixel.
    fn misura(&mut self, _w: i32, _h: i32) {}
    /// L'utente ha dato il file `h` (Apri con): si legge con le richieste `File`.
    fn apri(&mut self, _h: u8, _cmds: &mut [u8], _reply: &mut [u8; 16]) {}
    /// Suono a pezzi (16 bit mono a 22050 Hz): scrive in `b` e dice quanti byte; `presi` dice quanti sono partiti.
    fn campioni(&mut self, _b: &mut [u8]) -> usize {
        0
    }
    fn presi(&mut self, _byte: usize) {}
    /// Un giro qualunque, con la porta dei file a disposizione: per chi salva più di quanto sta in `salva`.
    fn giro(&mut self, _ms: u32, _cmds: &mut [u8], _reply: &mut [u8; 16]) {}
    /// Un tasto (`kit::K_*` o un carattere).
    fn tasto(&mut self, k: u32);
    /// Un tasto tornato su, per chi vuole sapere cosa è tenuto.
    fn su(&mut self, _k: u32) {}
    /// Pixel al massimo del disegno: chi è pesante ne chiede meno e la scrivania ingrandisce.
    fn punti(&self) -> usize {
        BUDGET
    }
    /// Tema del sistema (`scuro`, colore d'accento).
    fn tema(&mut self, _scuro: bool, _accento: u32) {}
    /// Verbi e menu della finestra: li disegna il sistema, la scelta torna a `voce`.
    fn barra(&self, _d: &mut Cmds) {}
    fn voce(&mut self, _id: u16) {}
    /// Cambia quando `barra` va ridetta.
    fn stato(&self) -> u32 {
        0
    }
    /// Quel che si ritrova alla riapertura: scritto in `b`, quanti byte (0 = niente).
    fn salva(&self, _b: &mut [u8]) -> usize {
        0
    }
    fn carica(&mut self, _b: &[u8]) {}
    /// Un suono da fare adesso: (Hz, millisecondi).
    fn suono(&mut self) -> Option<(u32, u32)> {
        None
    }
    /// Il tasto sinistro premuto in (x, y) del disegno.
    fn clic(&mut self, x: i32, y: i32, w: i32, h: i32);
    /// Il puntatore nel disegno, a ogni movimento, e se il tasto sinistro è giù.
    fn punta(&mut self, _x: i32, _y: i32, _w: i32, _h: i32, _giu: bool) {}
    /// Un giro: ridisegna `px` se qualcosa è cambiato (`nuovo`: la bitmap va rifatta comunque).
    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool;
}

#[repr(C)]
struct Mail {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x07];
/// Primo e unico in `.bss.app`: è la pagina che il kernel legge.
#[link_section = ".bss.app"]
static mut MAIL: Mail = Mail { cmds: [0; 16384], reply: [0; 16] };
static mut SURF: [[u32; BUDGET]; 2] = [[0; BUDGET]; 2];
#[repr(align(16))]
pub struct Pila([u8; STACK]);
pub static mut PILA: Pila = Pila([0; STACK]);
pub const PILA_LEN: usize = STACK;

/// Salvataggio, nella cartella dell'app: quello di adesso e l'ultimo scritto.
const NOME: &[u8] = b"salvataggio";
const HZ: u32 = 22_050;
static mut SALVATI: [[u8; 4000]; 2] = [[0; 4000]; 2];

/// Un'onda quadra che si spegne.
fn suona(s: &Suono, cmds: &mut [u8], hz: u32, ms: u32) {
    let n = (HZ * ms / 1000).min(cmds.len() as u32 / 2);
    for i in 0..n {
        let v = 5000 * (n - i) as i32 / n as i32;
        let v = if i * hz * 2 / HZ % 2 == 0 { v } else { -v } as i16;
        cmds[2 * i as usize..][..2].copy_from_slice(&v.to_le_bytes());
    }
    s.dati(2 * n as usize);
}

/// Il velo della pausa: tutto più scuro e due sbarre chiare in mezzo.
#[allow(dead_code)]
pub fn velo(px: &mut [u32], w: i32, h: i32) {
    px.iter_mut().for_each(|p| *p = *p >> 1 & 0x7F_7F7F | 0xFF00_0000);
    let (bw, bh) = (w / 24, h / 5);
    for x0 in [w / 2 - 2 * bw, w / 2 + bw] {
        for y in (h - bh) / 2..(h + bh) / 2 {
            px[(y * w + x0) as usize..][..bw as usize].fill(0xFFFF_FCF7);
        }
    }
}

/// Millisecondi dal sistema.
pub fn ms() -> u32 {
    let mut r = [0u8; 16];
    call(&TIME, &mut r);
    u32_at(&r, 1)
}

/// I byte `[at, at + cap)` del file `h` dritti in `va` (op 22 di Archivi); con `cap` 0 risponde la misura. Torna i primi
/// otto byte della risposta. Si chiama quando la pagina dei comandi è libera.
#[allow(dead_code)]
pub fn intervallo(h: u8, va: u64, cap: u32, at: u64) -> Option<[u8; 8]> {
    let mut p = [0; 20];
    p[..8].copy_from_slice(&va.to_le_bytes());
    p[8..12].copy_from_slice(&cap.to_le_bytes());
    p[12..].copy_from_slice(&at.to_le_bytes());
    // SAFETY: un solo thread; le richieste partono dall'inizio della pagina dati, che qui nessuno sta usando.
    let m = unsafe { &mut *core::ptr::addr_of_mut!(MAIL) };
    let mut d = Cmds { b: &mut m.cmds, n: 0 };
    d.req(22, h, b"", 0, &p, &mut m.reply);
    d.file_wait(&mut m.reply)?;
    m.cmds[..8].try_into().ok()
}

pub fn gira(g: &mut dyn Gioco) -> ! {
    // SAFETY: un solo thread; `MAIL` e `SURF` li usa solo questo giro.
    let m = unsafe { &mut *addr_of_mut!(MAIL) };
    let surf = unsafe { &mut *addr_of_mut!(SURF) };
    call(&WANT, &mut m.reply);
    // SAFETY: li usa solo questo giro.
    let [ora, scritto] = unsafe { &mut *addr_of_mut!(SALVATI) };
    let mut lungo = 0;
    let mut d = Cmds { b: &mut m.cmds, n: 0 };
    d.req(1, 0, NOME, 0, &[], &mut m.reply);
    if let Some(n) = d.file_wait(&mut m.reply) {
        lungo = n.min(scritto.len());
        scritto[..lungo].copy_from_slice(&m.cmds[..lungo]);
        g.carica(&scritto[..lungo]);
    }
    let (mut visto, mut casse) = (0u32, None);
    let mut detto = None;
    let (mut area, mut size, mut back, mut premuto, mut nuovo) = ((0, 0), (0, 0), 0, false, true);
    loop {
        while let Some(k) = next_key(&mut m.reply) {
            if k & KEY_SYS == 0 {
                if k & 0xFF00_0000 == K_MENU {
                    g.voce(k as u16);
                } else if k & 0xFF00_0000 == K_OPEN {
                    g.apri(k as u8, &mut m.cmds, &mut m.reply);
                } else if k & 0xF800_0000 == 0 {
                    g.tasto(k);
                }
                continue;
            }
            if k & SYS_PTR == 0 {
                g.su(k & !KEY_SYS);
                continue;
            }
            if k & SYS_TEMA != 0 {
                g.tema(k & 1 << 24 != 0, k & 0xFF_FFFF);
                nuovo = true;
                continue;
            }
            let (x, y) = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
            if k & SYS_AREA != 0 {
                if (x, y) != area && x > 0 && y > 0 {
                    area = (x, y);
                    let mut q = 4;
                    while ((x * 4 / q) * (y * 4 / q)) as usize > g.punti().min(BUDGET) {
                        q += 1;
                    }
                    size = ((x * 4 / q).max(1), (y * 4 / q).max(1));
                    g.misura(size.0, size.1);
                    nuovo = true;
                }
            } else {
                let giu = k & PTR_LEFT != 0;
                if giu && !premuto && area.0 > 0 {
                    g.clic(x * size.0 / area.0, y * size.1 / area.1, size.0, size.1);
                }
                premuto = giu;
                if area.0 > 0 {
                    g.punta(x * size.0 / area.0, y * size.1 / area.1, size.0, size.1, giu);
                }
            }
        }
        if detto != Some(g.stato()) {
            detto = Some(g.stato());
            let mut d = Cmds { b: &mut m.cmds, n: 0 };
            d.sys();
            g.barra(&mut d);
            d.declare(&mut m.reply);
        }
        if let Some((hz, t)) = g.suono() {
            if let Some(s) = casse.get_or_insert_with(|| Suono::apri(CASSE, HZ, 1, S16, 100)) {
                suona(s, &mut m.cmds, hz, t);
            }
        }
        let n = g.campioni(&mut m.cmds);
        if n > 0 {
            if let Some(s) = casse.get_or_insert_with(|| Suono::apri(CASSE, HZ, 1, S16, 100)) {
                if let Some((presi, ..)) = s.dati(n) {
                    g.presi(presi);
                }
            }
        }
        // Si salva da sé, al più due volte al secondo e solo se è cambiato qualcosa.
        if ms().wrapping_sub(visto) >= 500 {
            visto = ms();
            let n = g.salva(&mut ora[..]);
            if n > 0 && ora[..n] != scritto[..lungo] {
                let mut d = Cmds { b: &mut m.cmds, n: 0 };
                d.req(2, 0, NOME, 0, &ora[..n], &mut m.reply);
                if d.file_wait(&mut m.reply).is_some() {
                    scritto[..n].copy_from_slice(&ora[..n]);
                    lungo = n;
                }
            }
        }
        g.giro(ms(), &mut m.cmds, &mut m.reply);
        let (w, h) = size;
        if w > 0 {
            let buf = &mut surf[back];
            // Le due bitmap non hanno lo stesso contenuto: chi disegna, disegna tutto.
            if g.disegna(ms(), &mut buf[..(w * h) as usize], w, h, nuovo) {
                nuovo = false;
                m.cmds[..8].copy_from_slice(&(buf.as_ptr() as u64).to_le_bytes());
                m.cmds[8..12].copy_from_slice(&(w as u32).to_le_bytes());
                m.cmds[12..14].copy_from_slice(&(w as u16).to_le_bytes());
                m.cmds[14..16].copy_from_slice(&(h as u16).to_le_bytes());
                call(&PIXELS, &mut m.reply);
                back ^= 1;
            }
        }
        call(&IDLE, &mut m.reply);
    }
}

/// Il punto d'ingresso: pila propria, poi `$run` (che chiama `gira` e non ritorna).
macro_rules! avvio {
    ($run:ident) => {
        #[no_mangle]
        #[link_section = ".text._start"]
        unsafe extern "C" fn _start() -> ! {
            core::arch::asm!(
                "lea rsp, [rip + {pila} + {n}]",
                "xor ebp, ebp",
                "call {run}",
                "ud2",
                pila = sym gioco::PILA,
                n = const gioco::PILA_LEN,
                run = sym $run,
                options(noreturn)
            );
        }
    };
}
pub(crate) use avvio;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    let mut r = [0u8; 16];
    call(&EXIT, &mut r);
    loop {}
}
