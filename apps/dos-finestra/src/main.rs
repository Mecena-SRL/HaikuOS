//! Il DOS in una finestra: la macchina di `apps/dos` chiusa nella sandbox. Vede solo il file che le si dà.
//! Si apre un `.com`, un `.exe` del DOS, uno `.zip` o l'immagine di un CD (parte il programma col suo nome, o il primo).
//! Quello che il programma scrive resta nella cartella dell'app, un file per ogni programma aperto.
//! Il mouse (un tasto) c'è per Windows 3.1 e DOS. Non ancora: Maiusc/Ctrl/Alt da soli, tasto destro, joystick.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[macro_use]
#[path = "../../gioco.rs"]
mod gioco;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use gioco::kit::*;

/// La macchina: quanto è veloce (istruzioni per microsecondo). I programmi a 32 bit vanno quanto si può.
const SPEED: u32 = 8;
const SPEED_32: u32 = 40;
/// La memoria oltre il megabyte.
const EXT: usize = 32 << 20;
/// Un programma da solo si carica intero; uno zip o un CD si leggono dove stanno, grandi quanto si vuole.
const MAX_FILE: u64 = 16 << 20;
const K_ALT: u32 = 1 << 25;
const K_SHIFT: u32 = 1 << 26;

/// Il file aperto, letto a pezzi.
struct Lontano(u8);
impl dos::disco::Disco for Lontano {
    fn leggi(&mut self, mut at: u64, out: &mut [u8]) -> bool {
        out.chunks_mut(1 << 20).all(|p| {
            let letti = gioco::intervallo(self.0, p.as_mut_ptr() as u64, p.len() as u32, at);
            at += p.len() as u64;
            letti.is_some_and(|r| u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize == p.len())
        })
    }
    fn gonfia(&mut self, raw: &[u8], size: usize) -> Option<Vec<u8>> {
        web::inflate::inflate_raw(raw, size).ok().map(|r| r.0)
    }
}

#[derive(Default)]
struct Finestra {
    pc: Option<dos::Pc>,
    /// Ultima volta che la macchina è andata avanti.
    ms: u32,
    /// Suono fatto e non ancora preso dalle casse.
    audio: Vec<i16>,
    /// Il messaggio quando non c'è niente che giri.
    avviso: &'static str,
    nuovo: bool,
    /// Il file dei salvataggi del programma aperto, e quando si è scritto l'ultima volta.
    salvati: String,
    scritto: u32,
    /// Quanto aspettare prima di riscriverli: di più quanto più sono grandi.
    attesa: u32,
}

/// Il tasto della scrivania come lo manda una tastiera XT: scansione e carattere.
fn tasto_xt(k: u32) -> Option<(u8, u8)> {
    let c = k & 0x00FF_FFFF;
    let extra = |s| Some((s, 0));
    match c {
        13 => return Some((0x1c, 13)),
        27 => return Some((0x01, 27)),
        8 => return Some((0x0e, 8)),
        9 => return Some((0x0f, 9)),
        32 => return Some((0x39, 32)),
        _ => {}
    }
    if c >= K_UP {
        return match c {
            K_UP => extra(0x48),
            K_DOWN => extra(0x50),
            K_LEFT => extra(0x4b),
            K_RIGHT => extra(0x4d),
            K_PGUP => extra(0x49),
            K_PGDN => extra(0x51),
            K_HOME => extra(0x47),
            K_END => extra(0x4f),
            K_DEL => extra(0x53),
            f if (K_UP + 16..K_UP + 26).contains(&f) => extra(0x3b + (f - K_UP - 16) as u8),
            _ => None,
        };
    }
    let ch = u8::try_from(c).ok().filter(u8::is_ascii_graphic)?;
    // Tastiera americana: le file di tasti e la scansione della prima di ognuna.
    for (row, first) in [("1234567890-=", 2u8), ("qwertyuiop[]", 0x10), ("asdfghjkl;'`", 0x1e), ("\\zxcvbnm,./", 0x2b)] {
        if let Some(i) = row.bytes().position(|b| b == ch.to_ascii_lowercase()) {
            let ascii = if k & K_CTRL != 0 && ch.is_ascii_alphabetic() { ch & 31 } else if k & K_ALT != 0 { 0 } else { ch };
            return Some((first + i as u8, ascii));
        }
    }
    Some((0, ch))
}

impl Finestra {
    fn salva_file(&mut self, cmds: &mut [u8], reply: &mut [u8; 16]) {
        let Some(pc) = &mut self.pc else { return };
        if !core::mem::take(&mut pc.changed) { return; }
        let tutto = pc.saved();
        // Si riscrivono tutti: dopo un'installazione, farlo ogni secondo fermerebbe la macchina.
        self.attesa = 1000 + tutto.len() as u32 / 256;
        let mut da = 0;
        loop {
            let pezzo = &tutto[da..(da + 3072).min(tutto.len())];
            let mut d = Cmds { b: &mut cmds[..], n: 0 };
            d.req(2, 0, self.salvati.as_bytes(), da as u32, pezzo, reply);
            // Non scritto (disco pieno o assente): si riprova alla prossima scrittura.
            if d.file_wait(reply).is_none() { return; }
            da += pezzo.len();
            if da >= tutto.len() { return; }
        }
    }

    fn avvia(&mut self, h: u8, len: u64, nome: &str, salvati: &[u8]) -> Result<(), &'static str> {
        let mut pc = dos::Pc::new();
        pc.speed = SPEED;
        pc.extended(EXT);
        let basso = nome.to_ascii_lowercase();
        let programma = if basso.ends_with(".zip") || basso.ends_with(".iso") {
            pc.mount(Box::new(Lontano(h)), len, nome).ok_or("Qui dentro non c'è un programma del DOS.")?
        } else {
            if len > MAX_FILE { return Err("Il programma è troppo grande."); }
            let mut dati = vec![0; len as usize];
            if !dos::disco::Disco::leggi(&mut Lontano(h), 0, &mut dati) { return Err("Il file non si legge."); }
            // Il DOS vuole nomi 8+3.
            let (base, ext) = nome.rsplit_once('.').unwrap_or((nome, "com"));
            let base: String = base.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(8).collect();
            let breve = alloc::format!("{}.{ext}", if base.is_empty() { "PROG" } else { &base });
            pc.add(&breve, dati);
            breve
        };
        pc.restore(salvati);
        // Un gioco già installato su C: parte al posto dell'installatore del CD.
        let programma = pc.installed().filter(|_| basso.ends_with(".iso")).unwrap_or(programma);
        pc.start(&programma, "")?;
        self.pc = Some(pc);
        Ok(())
    }
}

/// Lo schermo è 4:3 qualunque sia il modo: dove sta nel disegno (x, y, larghezza, altezza).
fn dentro(w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (vw, vh) = if w * 3 > h * 4 { (h * 4 / 3, h) } else { (w, w * 3 / 4) };
    ((w - vw) / 2, (h - vh) / 2, vw, vh)
}

impl gioco::Gioco for Finestra {
    fn apri(&mut self, h: u8, cmds: &mut [u8], reply: &mut [u8; 16]) {
        let mut chiedi = |op: u8, off: u32| -> Option<Vec<u8>> {
            let mut d = Cmds { b: &mut cmds[..], n: 0 };
            d.req(op, h, b"", off, &[], reply);
            let n = d.file_wait(reply)?;
            Some(cmds[..n].to_vec())
        };
        let nome = chiedi(3, 0).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        // I salvataggi del programma di prima vanno scritti prima di cambiare.
        self.salva_file(cmds, reply);
        self.pc = None;
        self.salvati = nome.chars().filter(|c| *c != '/').take(40).collect::<String>().trim_start_matches('.').into();
        self.salvati.push_str(".salvati");
        let mut salvati = Vec::new();
        loop {
            let mut d = Cmds { b: &mut cmds[..], n: 0 };
            d.req(1, 0, self.salvati.as_bytes(), salvati.len() as u32, &[], reply);
            let Some(n) = d.file_wait(reply) else { break };
            salvati.extend_from_slice(&cmds[..n]);
            if n == 0 || salvati.len() > 4 << 20 { break; }
        }
        self.avviso = match gioco::intervallo(h, 0, 0, 0) {
            Some(len) => self.avvia(h, u64::from_le_bytes(len), &nome, &salvati).err().unwrap_or(""),
            None => "Il file non si legge.",
        };
        self.nuovo = true;
    }

    fn giro(&mut self, ms: u32, cmds: &mut [u8], reply: &mut [u8; 16]) {
        // Solo se il programma ha scritto; quando finisce, subito.
        let finito = self.pc.as_ref().is_some_and(|p| p.state != dos::State::Running);
        if finito || ms.wrapping_sub(self.scritto) >= self.attesa {
            self.scritto = ms;
            self.salva_file(cmds, reply);
        }
    }

    fn tasto(&mut self, k: u32) {
        if let (Some(pc), Some((scan, ascii))) = (&mut self.pc, tasto_xt(k)) {
            if k & K_SHIFT != 0 && k & 0x00FF_FFFF >= K_UP { pc.key(0x2a, 0, true); }
            pc.key(scan, ascii, true);
        }
    }
    fn su(&mut self, k: u32) {
        if let (Some(pc), Some((scan, _))) = (&mut self.pc, tasto_xt(k)) {
            pc.key(scan, 0, false);
            if k & 0x00FF_FFFF >= K_UP { pc.key(0x2a, 0, false); }
        }
    }
    fn clic(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) {}
    fn punta(&mut self, x: i32, y: i32, w: i32, h: i32, giu: bool) {
        let Some(pc) = &mut self.pc else { return };
        let (x0, y0, vw, vh) = dentro(w, h);
        pc.pointer((x - x0) * 640 / vw.max(1), (y - y0) * 480 / vh.max(1), giu);
    }
    fn campioni(&mut self, b: &mut [u8]) -> usize {
        let n = self.audio.len().min(b.len() / 2);
        for (d, s) in b.chunks_exact_mut(2).zip(&self.audio[..n]) { d.copy_from_slice(&s.to_le_bytes()); }
        2 * n
    }
    fn presi(&mut self, byte: usize) {
        self.audio.drain(..(byte / 2).min(self.audio.len()));
    }

    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        let passati = ms.wrapping_sub(self.ms);
        let Some(pc) = &mut self.pc else {
            self.ms = ms;
            // Senza programma: fondo nero (l'avviso è nel titolo del menu).
            let fai = nuovo || core::mem::take(&mut self.nuovo);
            if fai { px.fill(0xFF00_0000); }
            return fai;
        };
        // Al più 70 immagini al secondo; se si resta indietro non si rincorre.
        if passati < 14 && !nuovo { return false; }
        self.ms = ms;
        if pc.cpu.protected { pc.speed = SPEED_32; }
        pc.run(passati.min(50) as u64 * 1000);
        self.audio.extend(pc.audio());
        // Mai più di un quinto di secondo di ritardo.
        let troppo = self.audio.len().saturating_sub(dos::RATE as usize / 5);
        self.audio.drain(..troppo);
        if pc.state != dos::State::Running && self.avviso.is_empty() {
            self.avviso = if matches!(pc.state, dos::State::Exited(_)) { "Il programma è finito." } else { "Il programma si è fermato." };
        }
        let (dw, dh, img) = pc.frame();
        let (x0, y0, vw, vh) = dentro(w, h);
        px.fill(0xFF00_0000);
        // Rimpicciolendo si mescolano due punti per lato: saltandone, alle lettere mancherebbero dei tratti.
        let mezzo = |a: u32, b: u32| ((a & 0xfefefe) >> 1) + ((b & 0xfefefe) >> 1);
        let (mx, my) = if (vw as usize) < dw { (dw / 2, dh / 2) } else { (0, 0) };
        for y in 0..vh as usize {
            let riga = |m: usize| &img[(y * dh + m) / vh as usize * dw..][..dw];
            let (su, giu) = (riga(0), riga(my));
            let dove = &mut px[((y as i32 + y0) * w + x0) as usize..][..vw as usize];
            for (x, p) in dove.iter_mut().enumerate() {
                let (a, b) = (x * dw / vw as usize, (x * dw + mx) / vw as usize);
                *p = 0xFF00_0000 | if mx == 0 { su[a] } else { mezzo(mezzo(su[a], su[b]), mezzo(giu[a], giu[b])) };
            }
        }
        true
    }

    fn barra(&self, d: &mut Cmds) {
        d.menu(b"DOS");
        d.item(1, 0, b"", if self.avviso.is_empty() { b"Ferma il programma" } else { self.avviso.as_bytes() });
    }
    fn voce(&mut self, id: u16) {
        if id == 1 && self.avviso.is_empty() {
            self.pc = None;
            self.avviso = "Il programma è fermo.";
            self.nuovo = true;
        }
    }
    fn stato(&self) -> u32 {
        self.avviso.len() as u32
    }
}

fn run() -> ! {
    let mut f = Finestra { avviso: "Apri un programma del DOS.", nuovo: true, ..Default::default() };
    gioco::gira(&mut f)
}

avvio!(run);
