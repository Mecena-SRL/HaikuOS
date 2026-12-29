//! Le console d'epoca in una finestra: la macchina di `apps/retro` chiusa nella sandbox. Vede solo il file che
//! le si dà; il salvataggio della cartuccia resta nella cartella dell'app.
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
use alloc::vec::Vec;
use gioco::kit::*;

/// Tasti della tastiera e della console. Un controller dà frecce, Invio (A), Spazio (B) ed Esc (Start).
fn tasto(k: u32) -> u16 {
    let c = k & 0x00FF_FFFF;
    match c {
        K_UP => retro::UP,
        K_DOWN => retro::DOWN,
        K_LEFT => retro::LEFT,
        K_RIGHT => retro::RIGHT,
        13 => retro::A,
        32 => retro::B,
        27 => retro::START,
        8 | 9 => retro::SELECT,
        _ => match char::from_u32(c).map(|c| c.to_ascii_lowercase()) {
            Some('x') => retro::A,
            Some('z') => retro::B,
            Some('v') => retro::START,
            Some('c') => retro::SELECT,
            Some('a') => retro::L,
            Some('s') => retro::R,
            Some('d') => retro::Y,
            Some('f') => retro::X,
            _ => 0,
        },
    }
}

#[derive(Default)]
struct Finestra {
    macchina: Option<Box<dyn retro::Console>>,
    giu: u16,
    /// Toccato e già lasciato prima del prossimo fotogramma: vale lo stesso per un fotogramma.
    toccato: u16,
    pausa: bool,
    /// Ora dell'ultimo giro e microsecondi di gioco ancora da fare.
    ms: u32,
    resto: u32,
    salvati: String,
    scritto: u32,
    avviso: &'static str,
    nuovo: bool,
    file: u8,
    riapri: u8,
}

impl Finestra {
    fn salva_file(&mut self, cmds: &mut [u8], reply: &mut [u8; 16]) {
        let Some(dati) = self.macchina.as_mut().and_then(|m| m.save()) else { return };
        for (i, pezzo) in dati.chunks(3072).enumerate() {
            let mut d = Cmds { b: &mut cmds[..], n: 0 };
            d.req(2, 0, self.salvati.as_bytes(), (i * 3072) as u32, pezzo, reply);
            if d.file_wait(reply).is_none() { return; }
        }
    }
}

/// Una richiesta sul file `h` senza passare dalla posta: la scrivania scrive direttamente in `dove`
/// (op 22: `[va][quanti][da dove]`), o ne dice la misura se `dove` è vuoto.
fn pezzo(h: u8, at: u64, dove: &mut [u8], cmds: &mut [u8], reply: &mut [u8; 16]) -> Option<usize> {
    let mut p = [0; 20];
    p[..8].copy_from_slice(&(dove.as_mut_ptr() as u64).to_le_bytes());
    p[8..12].copy_from_slice(&(dove.len() as u32).to_le_bytes());
    p[12..].copy_from_slice(&at.to_le_bytes());
    let mut d = Cmds { b: cmds, n: 0 };
    d.req(22, h, b"", 0, &p, reply);
    d.file_wait(reply)
}

impl gioco::Gioco for Finestra {
    fn apri(&mut self, h: u8, cmds: &mut [u8], reply: &mut [u8; 16]) {
        self.salva_file(cmds, reply);
        self.macchina = None;
        self.file = h;
        self.nuovo = true;
        self.pausa = false;
        let mut d = Cmds { b: &mut cmds[..], n: 0 };
        d.req(3, h, b"", 0, &[], reply);
        let n = d.file_wait(reply).unwrap_or(0);
        let nome = String::from_utf8_lossy(&cmds[..n]).into_owned();
        // La misura, poi tutto il file.
        let lungo = match pezzo(h, 0, &mut [], cmds, reply) {
            Some(n) if n >= 8 => u64::from_le_bytes(cmds[..8].try_into().unwrap_or_default()),
            _ => 0,
        };
        if lungo == 0 || lungo > 32 << 20 {
            return self.avviso = "Il file non si legge.";
        }
        let mut rom = alloc::vec![0u8; lungo as usize];
        for (i, parte) in rom.chunks_mut(1 << 20).enumerate() {
            if pezzo(h, (i as u64) << 20, parte, cmds, reply).is_none() {
                return self.avviso = "Il file non si legge.";
            }
        }
        match retro::open(&nome, rom) {
            Ok(mut m) => {
                self.salvati = nome.chars().filter(|c| *c != '/').take(40).collect::<String>().trim_start_matches('.').into();
                self.salvati.push_str(".salvati");
                let mut salvati = Vec::new();
                loop {
                    let mut d = Cmds { b: &mut cmds[..], n: 0 };
                    d.req(1, 0, self.salvati.as_bytes(), salvati.len() as u32, &[], reply);
                    let Some(n) = d.file_wait(reply) else { break };
                    salvati.extend_from_slice(&cmds[..n]);
                    if n == 0 || salvati.len() >= 128 << 10 { break; }
                }
                m.restore(&salvati);
                self.macchina = Some(m);
                self.avviso = "";
            }
            Err(e) => self.avviso = e,
        }
    }

    fn giro(&mut self, ms: u32, cmds: &mut [u8], reply: &mut [u8; 16]) {
        if let h @ 1.. = core::mem::take(&mut self.riapri) {
            return self.apri(h, cmds, reply);
        }
        // Al più una volta ogni due secondi, e solo se il gioco ha salvato.
        if ms.wrapping_sub(self.scritto) >= 2000 {
            self.scritto = ms;
            self.salva_file(cmds, reply);
        }
    }

    fn tasto(&mut self, k: u32) {
        let t = tasto(k);
        self.giu |= t;
        self.toccato |= t;
    }
    fn su(&mut self, k: u32) {
        self.giu &= !tasto(k);
    }
    fn clic(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) {}

    fn campioni(&mut self, b: &mut [u8]) -> usize {
        let Some(m) = &mut self.macchina else { return 0 };
        let a = m.audio();
        // Mai più di un ottavo di secondo di ritardo.
        let troppo = a.len().saturating_sub(retro::HZ as usize / 8);
        a.drain(..troppo);
        let n = a.len().min(b.len() / 2);
        for (d, s) in b.chunks_exact_mut(2).zip(&a[..n]) { d.copy_from_slice(&s.to_le_bytes()); }
        2 * n
    }
    fn presi(&mut self, byte: usize) {
        if let Some(m) = &mut self.macchina {
            let a = m.audio();
            a.drain(..(byte / 2).min(a.len()));
        }
    }

    fn disegna(&mut self, ms: u32, px: &mut [u32], w: i32, h: i32, nuovo: bool) -> bool {
        let passati = ms.wrapping_sub(core::mem::replace(&mut self.ms, ms));
        let nuovo = nuovo | core::mem::take(&mut self.nuovo);
        let Some(m) = &mut self.macchina else {
            if nuovo { px.fill(0xFF00_0000); }
            return nuovo;
        };
        let durata = m.frame_us();
        // Se si resta indietro non si rincorre oltre quattro fotogrammi.
        self.resto = (self.resto + passati.min(100) * 1000).min(4 * durata);
        let mut fatto = false;
        while !self.pausa && self.resto >= durata {
            self.resto -= durata;
            m.frame(self.giu | core::mem::take(&mut self.toccato));
            fatto = true;
        }
        if !fatto && !nuovo { return false; }
        let (gw, gh, img) = m.video();
        let (gw, gh) = (gw as i32, gh as i32);
        // Ingrandito di un numero intero di volte, al centro; se la finestra è più piccola, stretto.
        let k = (w / gw).min(h / gh);
        let (vw, vh) = if k > 0 { (gw * k, gh * k) } else if w * gh > h * gw { (gw * h / gh, h) } else { (w, gh * w / gw) };
        let (x0, y0) = ((w - vw) / 2, (h - vh) / 2);
        px.fill(0xFF00_0000);
        for y in 0..vh {
            let riga = &img[(y * gh / vh * gw) as usize..][..gw as usize];
            let dove = &mut px[((y + y0) * w + x0) as usize..][..vw as usize];
            for (x, p) in dove.iter_mut().enumerate() { *p = riga[x * gw as usize / vw as usize]; }
        }
        true
    }

    fn barra(&self, d: &mut Cmds) {
        d.menu(b"Gioco");
        if !self.avviso.is_empty() {
            d.item(3, 0, b"", self.avviso.as_bytes());
        } else {
            d.item(1, 0, b"", if self.pausa { b"Riprendi" } else { b"Pausa" });
            d.item(2, 0, b"", b"Ricomincia");
        }
        d.menu(b"Tasti");
        for riga in [&b"Croce: frecce"[..], b"A: X  -  B: Z", b"Start: V  -  Select: C", b"L: A  -  R: S", b"SNES X: F  -  Y: D"] {
            d.item(3, 0, b"", riga);
        }
    }
    fn voce(&mut self, id: u16) {
        match id {
            1 => self.pausa = !self.pausa,
            // Ricominciare è come spegnere e riaccendere: si rilegge tutto, dopo aver salvato.
            2 => self.riapri = self.file,
            _ => {}
        }
    }
    fn stato(&self) -> u32 {
        self.avviso.len() as u32 * 2 + self.pausa as u32
    }
}

fn run() -> ! {
    let mut f = Finestra { avviso: "Apri il file di un gioco.", nuovo: true, ..Default::default() };
    gioco::gira(&mut f)
}

avvio!(run);
