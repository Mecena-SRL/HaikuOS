//! Un PC col DOS (docs/compat-layer.md §0.5): il processore è `x86cpu`, il resto è qui e gira fuori dal kernel.
//! Chi lo usa gli dà i file (`add`), lancia un programma (`start`), lo fa andare a fette (`run`), gli porta tasti e
//! mouse e legge l'immagine (`frame`). Il tempo è contato in istruzioni, quindi le prove si ripetono uguali.
//! BIOS e DOS sono nostri: la tabella dei vettori punta a tappi (`HLT; IRET`) in F000, e lì risponde Rust.
//! Non ci sono ancora: XMS/EMS, DPMI, EXEC.
#![no_std]
extern crate alloc;

pub mod disco;
mod bios;
mod dos;
mod dpmi;
mod sound;
mod vga;
mod win16;
pub use win16::Shortcut;

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use x86cpu::*;
pub use sound::RATE;

/// Un file della macchina: percorso senza `C:\`, maiuscolo.
pub struct File {
    pub name: String,
    pub data: Vec<u8>,
    /// Il programma l'ha scritto: va salvato.
    pub dirty: bool,
    /// Non ancora in memoria: dove sta sul disco di chi ospita.
    pub far: Option<disco::Far>,
}

/// Quello che sta sul bus: memoria, scheda video, porte.
pub struct Hw {
    pub ram: Vec<u8>,
    pub vga: vga::Vga,
    /// Microsecondi passati dall'accensione.
    pub time: u64,
    /// Interruzioni delle schede in attesa e in servizio (un bit per linea).
    irr: u8,
    isr: u8,
    imr: u8,
    /// Canale 0 del temporizzatore: divisore e quando scatta di nuovo (in 1/1193182 di secondo).
    pit_div: u32,
    pit_next: u64,
    /// Modo 0 (un colpo solo): 1 armato, 2 scattato; 0 periodico.
    pit_once: u8,
    /// Il controllore delle interruzioni risponde con quelle in servizio (OCW3 = 0Bh) invece di quelle in attesa.
    pic_isr: bool,
    pit_half: Option<u8>,
    pit_latch: Option<u16>,
    pit_read_high: bool,
    /// Codici in arrivo dalla tastiera: scansione e carattere.
    scans: VecDeque<(u8, u8)>,
    port61: u8,
    /// L'ultimo codice della tastiera, sulla porta 60h.
    port60: u8,
    /// Il carattere del codice sulla porta 60h: lo usa il BIOS.
    ascii: u8,
    sound: sound::Sound,
}

impl Hw {
    fn ticks(&self) -> u64 { self.time * 1_193_182 / 1_000_000 }
    /// Quanto resta al contatore 0: in modo 0 dopo lo scatto continua a scendere da FFFF.
    fn counter(&self) -> u16 {
        let left = self.pit_next.wrapping_sub(self.ticks());
        // Periodico: tra lo scatto e il giro dopo riparte dal divisore.
        (if self.pit_once == 0 && left > self.pit_div as u64 { left.wrapping_add(self.pit_div as u64) } else { left }) as u16
    }
    /// Scrive una parola di `size` byte come farebbe il programma.
    fn ram_put(&mut self, a: u32, size: u32, v: u32) {
        for i in 0..size { Bus::write(self, a + i, (v >> (8 * i)) as u8); }
    }
}

impl Bus for Hw {
    fn read(&mut self, a: u32) -> u8 {
        if a >= vga::LFB { return self.vga.svga.mem.get((a - vga::LFB) as usize).copied().unwrap_or(0xff); }
        let a = a as usize;
        if (0xa0000..0xb0000).contains(&a) { self.vga.read(a - 0xa0000) } else { self.ram.get(a).copied().unwrap_or(0xff) }
    }
    fn write(&mut self, a: u32, v: u8) {
        if a >= vga::LFB {
            if let Some(x) = self.vga.svga.mem.get_mut((a - vga::LFB) as usize) { *x = v }
            return;
        }
        let a = a as usize;
        // Da F0000 al megabyte è ROM.
        if (0xa0000..0xb0000).contains(&a) { self.vga.write(a - 0xa0000, v) } else if !(0xf0000..0x10_0000).contains(&a) {
            if let Some(x) = self.ram.get_mut(a) { *x = v }
        }
    }
    // La memoria semplice si prende a parole intere: fuori dalla finestra della scheda video e dalla ROM.
    #[inline]
    fn load(&mut self, a: u32, size: u32) -> u32 {
        let at = a as usize;
        if a < 0x9_fffc || a >= 0x10_0000 {
            if let Some(&[x, y, z, w]) = self.ram.get(at..at.wrapping_add(4)) {
                let v = u32::from_le_bytes([x, y, z, w]);
                return match size { 1 => x as u32, 2 => v & 0xffff, _ => v };
            }
        }
        (0..size).fold(0, |v, i| v | (self.read(a.wrapping_add(i)) as u32) << (8 * i))
    }
    #[inline]
    fn store(&mut self, a: u32, size: u32, v: u32) {
        let at = a as usize;
        if a < 0x9_fffc || a >= 0x10_0000 {
            if let Some(x) = self.ram.get_mut(at..at.wrapping_add(size as usize)) {
                match size { 1 => x[0] = v as u8, 2 => x.copy_from_slice(&(v as u16).to_le_bytes()), _ => x.copy_from_slice(&v.to_le_bytes()) }
                return;
            }
        }
        for i in 0..size { self.write(a.wrapping_add(i), (v >> (8 * i)) as u8); }
    }
    fn input(&mut self, port: u16, size: u32) -> u32 {
        if size > 1 { return self.input(port, 1) | self.input(port + 1, 1) << 8; }
        (match port {
            0x20 => if self.pic_isr { self.isr } else { self.irr },
            0x21 => self.imr,
            0x40 => {
                let v = self.pit_latch.unwrap_or_else(|| self.counter());
                self.pit_read_high = !self.pit_read_high;
                if !self.pit_read_high { self.pit_latch = None; }
                if self.pit_read_high { v as u8 } else { (v >> 8) as u8 }
            }
            0x60 => self.port60,
            0x61 => { self.port61 ^= 0x10; self.port61 }
            0x3c0..=0x3df => self.vga.input(port, self.time),
            0x02 | 0x03 | 0x22a..=0x22e | 0x228 | 0x388 => self.sound.input(port, self.time),
            _ => 0xff,
        }) as u32
    }
    fn output(&mut self, port: u16, size: u32, v: u32) {
        if size > 1 {
            self.output(port, 1, v & 0xff);
            return self.output(port + 1, 1, v >> 8 & 0xff);
        }
        let v = v as u8;
        match port {
            // Fine interruzione: si chiude quella più urgente.
            0x20 if v & 0x20 != 0 => self.isr &= self.isr.wrapping_sub(1),
            0x20 if v & 0x1a == 0x0a => self.pic_isr = v & 1 != 0,
            0x21 => self.imr = v,
            0x43 if v >> 6 == 0 => {
                if v & 0x30 == 0 {
                    self.pit_latch = Some(self.counter());
                } else {
                    self.pit_once = (v & 0x0e == 0) as u8;
                }
                self.pit_half = None;
                self.pit_read_high = false;
            }
            0x40 => match self.pit_half.take() {
                None => self.pit_half = Some(v),
                Some(low) => {
                    let d = low as u32 | (v as u32) << 8;
                    self.pit_div = if d == 0 { 0x10000 } else { d };
                    self.pit_next = self.ticks() + self.pit_div as u64;
                    self.pit_once = self.pit_once.min(1);
                }
            },
            0x43 if v >> 6 == 2 => {}
            0x61 => self.port61 = v,
            0x02 | 0x03 | 0x0a..=0x0c | 0x42 | 0x83 | 0x226 | 0x228 | 0x229 | 0x22c | 0x388 | 0x389 => self.sound.output(port, v, self.time),
            0x3c0..=0x3df => self.vga.output(port, v),
            _ => {}
        }
    }
}

/// Perché `run` si è fermato.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// Il tempo chiesto è passato.
    Running,
    /// Il programma è finito, con questo codice.
    Exited(u8),
    /// Ha chiesto qualcosa che il processore non ha.
    Crashed { cs: u16, ip: u16, fault: u8 },
}

pub struct Pc {
    pub cpu: Cpu,
    pub hw: Hw,
    pub files: Vec<File>,
    /// Un programma a 16 bit ha chiesto di far partire un programma a 32 bit (Win32), che qui non gira: percorso,
    /// parametri e cartella di lavoro. La macchina si ferma con i file com'erano.
    pub launched: Option<(String, String, String)>,
    /// Le icone che un installatore ha chiesto al Program Manager.
    pub shortcuts: Vec<win16::Shortcut>,
    /// Il programma ha scritto, creato o tolto un file da quando chi ospita l'ha rimesso a falso.
    pub changed: bool,
    /// Istruzioni per microsecondo: quanto va veloce la macchina.
    pub speed: u32,
    pub state: State,
    dos: dos::Dos,
    dpmi: dpmi::Dpmi,
    win: win16::Win,
    mouse: bios::Mouse,
    lettore: disco::Lettore,
    /// C'è un CD nel lettore `D:`.
    cd: bool,
    /// Sequenza ANSI a metà e colore con cui scrive la console.
    esc: Vec<u8>,
    pen: u8,
}

/// Segmento dei tappi di BIOS e DOS.
const ROM: u16 = 0xf000;

impl Default for Pc {
    fn default() -> Self { Pc::new() }
}

impl Pc {
    pub fn new() -> Pc {
        let mut hw = Hw {
            ram: alloc::vec![0; 0x11_0000], vga: vga::Vga::new(), time: 0, irr: 0, isr: 0, imr: 0,
            pit_div: 0x10000, pit_next: 0x10000, pit_once: 0, pic_isr: false, pit_half: None, pit_latch: None, pit_read_high: false,
            scans: VecDeque::new(), port61: 0, port60: 0, ascii: 0, sound: sound::Sound::new(),
        };
        // Ogni vettore ha il suo tappo di 8 byte: HLT, IRET. Quello dell'orologio chiama anche INT 1Ch.
        for n in 0..256usize {
            hw.ram[n * 4..n * 4 + 4].copy_from_slice(&[(n * 8) as u8, (n * 8 >> 8) as u8, 0, (ROM >> 8) as u8]);
            let at = 0xf0000 + n * 8;
            let stub: &[u8] = if n == 8 { &[0xf4, 0xcd, 0x1c, 0xcf] } else { &[0xf4, 0xcf] };
            hw.ram[at..at + stub.len()].copy_from_slice(stub);
        }
        // Ritorno in modo protetto, ingresso DPMI, XMS (HLT, RETF) e un RETF per chi salva lo stato.
        for (at, stub) in [(dpmi::BACK, &[0xf4][..]), (dpmi::ENTER, &[0xf4]), (dpmi::XMS, &[0xf4, 0xcb]), (0x930, &[0xcb]), (dpmi::CALLED, &[0xf4])] {
            let at = 0xf0000 + at as usize;
            hw.ram[at..at + stub.len()].copy_from_slice(stub);
        }
        // La tastiera (INT 9) come il BIOS di un AT: legge il codice, lo offre a INT 15h (AH=4Fh, chi vuole lo prende
        // o lo cambia), poi lo mette nel buffer e chiude l'interruzione.
        let nine = [0x50, 0xe4, 0x60, 0xb4, 0x4f, 0xf9, 0xcd, 0x15, 0x73, 0x01, 0xf4, 0xb0, 0x20, 0xe6, 0x20, 0x58, 0xcf];
        hw.ram[0xf0800..0xf0800 + nine.len()].copy_from_slice(&nine);
        hw.ram[9 * 4..9 * 4 + 2].copy_from_slice(&[0, 8]);
        hw.ram[0xffffe] = 0xfc; // un AT
        // Area dati del BIOS: porte, memoria, colonne, righe.
        for (a, v) in [(0x400, 0x3f8), (0x410, 0x23), (0x413, 640), (0x44a, 80), (0x463, 0x3d4)] {
            hw.ram[a..a + 2].copy_from_slice(&u16::to_le_bytes(v));
        }
        for a in [0x41a, 0x41c, 0x480] { hw.ram[a] = 0x1e; }
        hw.ram[0x482] = 0x3e;
        hw.ram[0x484] = 24;
        hw.ram[0x485] = 16;
        let mut pc = Pc {
            cpu: Cpu::default(), hw, files: Vec::new(), changed: false, launched: None, shortcuts: Vec::new(), speed: 8, state: State::Exited(0),
            dos: dos::Dos::new(), dpmi: Default::default(), win: Default::default(), mouse: Default::default(), esc: Vec::new(), pen: 7, lettore: Default::default(), cd: false,
        };
        pc.set_mode(3);
        pc
    }

    /// Mette un file sul disco (`C:`), sostituendo quello con lo stesso nome.
    pub fn add(&mut self, name: &str, data: Vec<u8>) {
        let name = name.to_ascii_uppercase().replace('/', "\\");
        match self.files.iter_mut().find(|f| f.name == name) {
            Some(f) => (f.data, f.far) = (data, None),
            None => self.files.push(File { name, data, dirty: false, far: None }),
        }
    }

    /// I file scritti dal programma, da conservare: per ognuno lunghezza del nome, nome, lunghezza, byte.
    pub fn saved(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for f in self.files.iter().filter(|f| f.dirty && !f.name.is_empty() && !f.name.starts_with("D:") && f.name.len() < 256) {
            out.push(f.name.len() as u8);
            out.extend_from_slice(f.name.as_bytes());
            out.extend_from_slice(&(f.data.len() as u32).to_le_bytes());
            out.extend_from_slice(&f.data);
        }
        out
    }

    /// Rimette sul disco quello che `saved` aveva dato, sopra i file di partenza.
    pub fn restore(&mut self, mut b: &[u8]) {
        let mut pezzo = |n: usize| {
            let (a, resto) = b.split_at_checked(n)?;
            b = resto;
            Some(a)
        };
        while let Some(n) = pezzo(1) {
            let Some(name) = pezzo(n[0] as usize).and_then(|s| core::str::from_utf8(s).ok()) else { break };
            let Some(data) = pezzo(4).and_then(|l| pezzo(u32::from_le_bytes(l.try_into().ok()?) as usize)) else { break };
            self.add(name, data.to_vec());
            if let Some(f) = self.files.iter_mut().find(|f| f.name.eq_ignore_ascii_case(name)) { f.dirty = true; }
        }
    }

    /// La memoria oltre il megabyte (XMS e DPMI): quanti byte. Si chiama prima di `start`.
    pub fn extended(&mut self, bytes: usize) {
        self.hw.ram.resize(0x12_0000 + bytes, 0);
    }

    /// Un tasto premuto o lasciato: codice di scansione (tastiera americana XT) e carattere (0 se non ne ha).
    pub fn key(&mut self, scan: u8, ascii: u8, down: bool) {
        self.hw.scans.push_back(if down { (scan, ascii) } else { (scan | 0x80, 0) });
        self.hw.irr |= 2;
    }

    /// Il mouse: spostamento in punti dello schermo e tasti (bit 0 sinistro, 1 destro).
    pub fn mouse(&mut self, dx: i32, dy: i32, buttons: u8) {
        self.mouse.moved(dx, dy, buttons);
    }

    /// Il puntatore in punti dello schermo di Windows (640×480) e se il tasto sinistro è giù.
    pub fn pointer(&mut self, x: i32, y: i32, down: bool) {
        if self.windows() { self.win_pointer(x, y, down); } else { self.dos_pointer(x, y, down); }
    }

    /// Sta girando un programma di Windows.
    pub fn windows(&self) -> bool { self.state == State::Running && !self.win.path_empty() }

    /// I campioni di suono (mono, `RATE` al secondo) fatti dall'ultima volta.
    pub fn audio(&mut self) -> Vec<i16> {
        core::mem::take(&mut self.hw.sound.out)
    }

    /// L'immagine com'è adesso: larghezza, altezza e punti `0x00RRGGBB`.
    pub fn frame(&self) -> (usize, usize, Vec<u32>) {
        self.hw.vga.frame(&self.hw.ram, self.hw.time)
    }

    /// Le righe dello schermo in modo testo (per le prove).
    pub fn text(&self) -> String {
        let mut s = String::new();
        for row in self.hw.ram[0xb8000..0xb8000 + 4000].chunks(160) {
            s.extend(row.chunks(2).map(|c| if c[0] < 32 { ' ' } else { c[0] as char }));
            s.truncate(s.trim_end().len());
            s.push('\n');
        }
        s
    }

    /// Fa andare la macchina per `us` microsecondi.
    pub fn run(&mut self, us: u64) -> State {
        let end = self.hw.time + us;
        while self.state == State::Running && self.hw.time < end {
            self.interrupts();
            for _ in 0..self.speed * 20 {
                match self.cpu.step(&mut self.hw) {
                    Ok(()) => {
                        if self.hw.irr != 0 && self.cpu.flags & IF != 0 { self.interrupts(); }
                    }
                    Err(Stop::Int(n)) => {
                        if self.cpu.protected { self.interrupt_protected(n, true) } else { self.cpu.interrupt(&mut self.hw, n) }
                        if self.state != State::Running { return self.state; }
                    }
                    // Un HLT in F000 è un tappo: risponde chi sta qui. Altrove si aspetta un'interruzione.
                    Err(Stop::Halt) if self.cpu.seg[CS].base == (ROM as u32) << 4 => {
                        match self.cpu.ip.wrapping_sub(1) as u16 {
                            dpmi::BACK => self.back_protected(),
                            dpmi::ENTER => self.enter_protected(),
                            dpmi::XMS => self.xms(),
                            dpmi::CALLED => self.mouse_return(),
                            at if at >= win16::API => {
                                if !self.win16(at) {
                                    self.cpu.ip -= 1;
                                    self.cpu.flags |= IF;
                                    break;
                                }
                            }
                            at if self.cpu.protected && at < 0x800 => self.default_vector((at / 8) as u8),
                            at => {
                                let n = if at >= 0x800 { 9 } else { (at / 8) as u8 };
                                if !self.service(n) {
                                    // Non è ancora ora: si resta sul tappo, con le interruzioni aperte.
                                    self.cpu.ip -= 1;
                                    self.cpu.flags |= IF;
                                    break;
                                }
                            }
                        }
                        if self.state != State::Running { return self.state; }
                    }
                    Err(Stop::Halt) => break,
                    Err(Stop::Fault(0)) => self.cpu.interrupt(&mut self.hw, 0),
                    Err(Stop::Fault(fault)) => {
                        self.state = State::Crashed { cs: self.cpu.seg[CS].sel, ip: self.cpu.ip as u16, fault };
                        return self.state;
                    }
                }
            }
            self.hw.time += 20;
            let now = self.hw.ticks();
            if now >= self.hw.pit_next && self.hw.pit_once < 2 {
                self.hw.irr |= 1;
                match self.hw.pit_once {
                    0 => self.hw.pit_next = (self.hw.pit_next + self.hw.pit_div as u64).max(now),
                    _ => self.hw.pit_once = 2,
                }
            }
            if !self.hw.scans.is_empty() { self.hw.irr |= 2; }
            while self.hw.sound.done < self.hw.time * RATE as u64 / 1_000_000 {
                if self.hw.sound.tick(&self.hw.ram, self.hw.port61) { self.hw.irr |= 0x80; }
            }
        }
        if self.win.dirty { self.compose(); }
        self.state
    }

    /// Porta al processore l'interruzione più urgente, se le ascolta.
    fn interrupts(&mut self) {
        self.mouse_call();
        let ready = self.hw.irr & !self.hw.imr;
        if ready == 0 || self.cpu.flags & IF == 0 { return; }
        let line = ready.trailing_zeros() as u8;
        // Una linea aspetta che finiscano lei e quelle più urgenti.
        if self.hw.isr & (2u16.pow(line as u32 + 1) - 1) as u8 != 0 { return; }
        self.hw.irr &= !(1 << line);
        self.hw.isr |= 1 << line;
        if line == 1 { (self.hw.port60, self.hw.ascii) = self.hw.scans.pop_front().unwrap_or((0, 0)); }
        if self.cpu.protected { self.interrupt_protected(8 + line, false) } else { self.cpu.interrupt(&mut self.hw, 8 + line) }
    }
}
