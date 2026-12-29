//! Proiettore isolato (ring 3): apre un filmato dato dalla persona, lo decodifica qui dentro coi codec di sistema (`prisma`) e
//! consegna i fotogrammi come pixel. I byte sono di altri: un file fatto male ferma al più quest'app. Il file si legge a pezzi
//! (`File` op 22), quindi un film può essere lungo quanto si vuole.
//!
//! La finestra, i tasti sul video, il volume e lo schermo intero sono del sistema (record 13, `player::Visione`): di qui
//! passano i comandi (`K_MENU | 0xFD00 | n`), il punto scelto (`SYS_VAI`) e, al contrario, a che punto si è (op 14).
#![no_std]
#![no_main]

extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
#[allow(dead_code)]
mod kit;
#[path = "../../thread.rs"]
mod thread;

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;
use kit::*;
use prisma::film::{Film, Step};
use prisma::video::Shot;

const KEY_SYS: u32 = 0x8000_0000;
const SYS_PTR: u32 = 1 << 27;
const SYS_AREA: u32 = 1 << 28;
const SYS_VAI: u32 = 1 << 29;
const SYS_TEMA: u32 = 1 << 30;
const PIXELS: [u8; 12] = [18, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const EXIT: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// Parole al massimo di una consegna. La scrivania riceve il fotogramma com'esce dal decoder, e pensa lei a misura e colori: ce ne
/// stanno di 2560×2160. Chi è più grande, o è già a pixel, si dipinge qui a 1920×1088 al massimo.
const PIXEL: usize = 1920 * 1088;
/// Lato al massimo di una consegna.
const LATO: usize = 4096;
/// Pila propria (quella utente è una pagina).
const PILA: usize = 1 << 20;
/// Il file si legge a blocchi, e gli ultimi restano: immagini e suono li cercano in punti vicini.
const BLOCCO: usize = 512 << 10;
const BLOCCHI: usize = 8;
/// Fotogrammi pronti prima del loro momento.
const PRONTI: usize = 4;
/// Suono pronto nel tubo, in millisecondi.
const TUBO: u16 = 800;
/// Oltre questo ritardo delle immagini il suono le aspetta.
const RITARDO: i64 = 700;
/// Ogni quanto si dice alla scrivania a che punto si è.
const DIRE: u32 = 1000;

#[repr(C)]
struct Mail {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
/// Manifest: schermo, tasti e casse. Nota ELF `Haiku`.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03 | 1 << 2];
/// Primo e unico in `.bss.app`: è la pagina che il kernel legge.
#[link_section = ".bss.app"]
static mut MAIL: Mail = Mail { cmds: [0; 16384], reply: [0; 16] };
static mut SURF: [[u32; PIXEL]; 2] = [[0; PIXEL]; 2];
#[allow(dead_code)]
#[repr(align(16))]
struct Pila([u8; PILA]);
static mut P: Pila = Pila([0; PILA]);

/// La pagina dei messaggi: ogni messaggio la prende e la lascia subito.
fn posta() -> &'static mut Mail {
    // SAFETY: i messaggi partono tutti dal primo thread, e nessuno tiene il riferimento oltre il suo.
    unsafe { &mut *addr_of_mut!(MAIL) }
}

fn ms() -> u32 {
    let mut r = [0u8; 16];
    call(&TIME, &mut r);
    u32_at(&r, 1)
}

/// I processori dell'app per i codec.
struct Fili;
impl hvideo::Team for Fili {
    fn cores(&self) -> usize {
        thread::AIUTI + 1
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        thread::insieme(n, f);
    }
}
static FILI: &dyn hvideo::Team = &Fili;

/// Quel che si vede e si sente adesso: va avanti anche mentre si aspetta il disco.
struct Scena {
    coda: VecDeque<(u64, Shot)>,
    suona: bool,
    /// Il punto del film, in millisecondi, e quando lo si è calcolato.
    qui: i64,
    ora: u32,
    casse: Option<Suono>,
    canali: usize,
    hz: u64,
    /// Il primo campione dato alle casse dopo un salto (ms), e quanti ne sono usciti da allora (per canale).
    da: i64,
    dati: u64,
    /// Campioni decodificati che aspettano posto nel tubo.
    pcm: VecDeque<i32>,
    /// Il suono non ha altro.
    muto: bool,
    /// Quando si vede l'ultimo fotogramma dipinto.
    visto: i64,
    area: (i32, i32),
    faccia: usize,
    /// L'ultimo, per ridipingerlo se la finestra cambia misura.
    ultimo: Option<Shot>,
    ridipingi: bool,
    /// Il fotogramma consegnato è com'esce dal decoder.
    intero: bool,
}

impl Scena {
    fn nuova() -> Scena {
        Scena { coda: VecDeque::new(), suona: false, qui: 0, ora: ms(), casse: None, canali: 2, hz: 48000, da: 0, dati: 0, pcm: VecDeque::new(), muto: true, visto: -1, area: (0, 0), faccia: 0, ultimo: None, ridipingi: false, intero: false }
    }

    /// Un altro film, o un altro punto: di prima non resta niente, tranne l'ultimo fotogramma finché non arriva il nuovo.
    fn salta(&mut self, a: u64) {
        self.coda.clear();
        self.pcm.clear();
        self.casse = None;
        (self.qui, self.da, self.dati, self.visto) = (a as i64, a as i64, 0, -1);
    }

    /// Le casse si aprono quando c'è da suonare: chi non le ha (o non ha il permesso) vede il film muto.
    fn apri(&mut self) {
        if self.casse.is_none() && !self.muto && self.suona {
            self.casse = Suono::apri(CASSE, self.hz as u32, self.canali as u8, S32, TUBO);
            if self.casse.is_none() {
                self.muto = true;
                self.pcm.clear();
            }
            // Il prossimo campione è quello dopo gli ultimi dati.
            (self.da, self.dati) = (self.da + (self.dati * 1000 / self.hz) as i64, 0);
        }
    }

    /// Manda alle casse quel che ci sta e aggiorna il punto del film: lo dà il suono, se no l'orologio.
    fn tempo(&mut self) {
        let t = ms();
        let dt = t.wrapping_sub(core::mem::replace(&mut self.ora, t)).min(500) as i64;
        if !self.suona {
            return;
        }
        self.apri();
        let indietro = self.coda.front().is_some_and(|f| self.qui - f.0 as i64 > RITARDO);
        let fr = 4 * self.canali;
        let mut stato = None;
        if let Some(c) = &self.casse {
            while !indietro && !self.pcm.is_empty() {
                let n = self.pcm.len().min(16384 / fr * self.canali);
                let m = posta();
                for (d, s) in m.cmds.chunks_exact_mut(4).zip(self.pcm.iter().take(n)) {
                    d.copy_from_slice(&s.to_le_bytes());
                }
                stato = c.dati(n * 4);
                let Some((presi, ..)) = stato else { break };
                self.pcm.drain(..presi / 4);
                self.dati += (presi / fr) as u64;
                if presi < n * 4 {
                    break;
                }
            }
            stato = c.dati(0).or(stato);
            if stato.is_none() {
                // Il sistema l'ha chiuso (scheda staccata): si riapre da qui.
                self.casse = None;
            }
        }
        match stato {
            Some((_, nel_tubo, us)) if !(self.muto && nel_tubo == 0) => {
                let usciti = self.dati.saturating_sub(nel_tubo as u64 / fr as u64);
                let p = self.da + (usciti * 1000 / self.hz) as i64 - us as i64 / 1000;
                // Mai indietro: la scheda risponde a scatti.
                self.qui = self.qui.max(p.min(self.qui + dt + 40));
            }
            _ => self.qui += dt,
        }
    }

    /// Mostra il fotogramma di adesso; quelli già passati si saltano.
    fn mostra(&mut self) {
        let mut nuovo = None;
        while self.coda.front().is_some_and(|f| f.0 as i64 <= self.qui + 4) {
            nuovo = self.coda.pop_front();
        }
        // Dopo un salto il primo si vede subito, anche in pausa.
        if nuovo.is_none() && self.visto < 0 {
            nuovo = self.coda.pop_front();
        }
        if let Some((t, s)) = nuovo {
            (self.visto, self.ultimo, self.ridipingi) = (t as i64, Some(s), true);
        }
        if self.area.0 < 1 || !core::mem::take(&mut self.ridipingi) {
            return;
        }
        let Some(s) = &self.ultimo else { return };
        // SAFETY: solo il primo thread, e la scrivania legge l'altra faccia.
        let buf = unsafe { &mut (*addr_of_mut!(SURF))[self.faccia] };
        if let Some(y) = s.yuv() {
            let passo = y.w.next_multiple_of(8);
            // SAFETY: le stesse parole, a byte.
            let byte = unsafe { core::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), 4 * PIXEL) };
            if y.w <= LATO && y.h <= LATO && y.compatta(passo, byte) {
                // Un filmato, BT.709, livelli pieni.
                let tipo = 1 | (y.bt709 as u32) << 1 | (y.full as u32) << 2;
                self.faccia ^= 1;
                self.intero = true;
                return consegna(buf, passo as u32, (y.w, y.h), tipo);
            }
        }
        self.intero = false;
        let (sw, sh) = s.size();
        // Le proporzioni del video dentro l'area, mai più grande di quello che è.
        let (aw, ah) = (self.area.0 as u64, self.area.1 as u64);
        let (sw, sh) = (sw.max(1) as u64, sh.max(1) as u64);
        let (mut w, mut h) = if aw * sh <= ah * sw { (aw, aw * sh / sw) } else { (ah * sw / sh, ah) };
        if w > sw || h > sh {
            (w, h) = (sw, sh);
        }
        while (w * h) as usize > PIXEL {
            (w, h) = (w * 15 / 16, h * 15 / 16);
        }
        let (w, h) = (w.max(1), h.max(1));
        s.paint(w as u32, h as u32, &mut buf[..(w * h) as usize]);
        self.faccia ^= 1;
        consegna(buf, w as u32, (w as usize, h as usize), 0);
    }
}

/// `buf` è finito: lo mostra la scrivania.
fn consegna(buf: &[u32], riga: u32, (w, h): (usize, usize), tipo: u32) {
    let m = posta();
    m.cmds[..8].copy_from_slice(&(buf.as_ptr() as u64).to_le_bytes());
    m.cmds[8..12].copy_from_slice(&riga.to_le_bytes());
    m.cmds[12..14].copy_from_slice(&(w as u16).to_le_bytes());
    m.cmds[14..16].copy_from_slice(&(h as u16).to_le_bytes());
    m.cmds[16..20].copy_from_slice(&tipo.to_le_bytes());
    call(&PIXELS, &mut m.reply);
}

/// Una richiesta alla scrivania: `None` se dice di no. Aspettando, il film va avanti.
fn chiedi(sc: &mut Scena, op: u8, h: u16, off: u32, dati: &[u8]) -> Option<Vec<u8>> {
    let m = posta();
    Cmds { b: &mut m.cmds, n: 0 }.req16(op, h, b"", off, dati, &mut m.reply);
    loop {
        let m = posta();
        call(&INPUT, &mut m.reply);
        let k = u32_at(&m.reply, 1);
        if m.reply[0] != 0x85 {
            sc.tempo();
            sc.mostra();
            call(&IDLE, &mut posta().reply);
        } else if k & 0xF000_0000 != K_FILE {
            attesa().push_back(k);
        } else {
            if k & 0xFFFF == 0xFFFF {
                return None;
            }
            call(&[12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &mut m.reply);
            let n = u16::from_le_bytes([m.reply[1], m.reply[2]]) as usize;
            return Some(m.cmds[..n.min(16384)].to_vec());
        }
    }
}

/// I tasti arrivati mentre si aspettava una risposta.
fn attesa() -> &'static mut VecDeque<u32> {
    static mut TASTI: VecDeque<u32> = VecDeque::new();
    // SAFETY: solo il primo thread, e nessuno tiene il riferimento.
    unsafe { &mut *addr_of_mut!(TASTI) }
}

fn tasto() -> Option<u32> {
    if let Some(k) = attesa().pop_front() {
        return Some(k);
    }
    let m = posta();
    call(&INPUT, &mut m.reply);
    (m.reply[0] == 0x85).then(|| u32_at(&m.reply, 1))
}

/// Il file `h`, a blocchi.
struct Disco {
    h: u16,
    lungo: u64,
    blocchi: Vec<(u64, Vec<u8>)>,
}

impl Disco {
    fn apri(sc: &mut Scena, h: u16) -> Option<Disco> {
        let r = chiedi(sc, 22, h, 0, &[0; 20])?;
        let lungo = u64::from_le_bytes(r.get(..8)?.try_into().ok()?);
        Some(Disco { h, lungo, blocchi: Vec::new() })
    }

    fn prendi(&self, sc: &mut Scena, at: u64, o: &mut [u8]) -> bool {
        let mut p = [0; 20];
        p[..8].copy_from_slice(&(o.as_mut_ptr() as u64).to_le_bytes());
        p[8..12].copy_from_slice(&(o.len() as u32).to_le_bytes());
        p[12..].copy_from_slice(&at.to_le_bytes());
        chiedi(sc, 22, self.h, 0, &p).is_some_and(|r| r == (o.len() as u32).to_le_bytes())
    }

    /// Riempie `o` dal byte `at` (meno, alla fine del file): quanti byte ci ha messo.
    fn leggi(&mut self, sc: &mut Scena, mut at: u64, o: &mut [u8]) -> usize {
        let mut fatti = 0;
        while fatti < o.len() && at < self.lungo {
            let inizio = at - at % BLOCCO as u64;
            // Il blocco usato va in fondo: se ne va quello che non serve da più tempo.
            let b = match self.blocchi.iter().position(|b| b.0 == inizio) {
                Some(k) => self.blocchi.remove(k),
                None => {
                    let mut b = if self.blocchi.len() == BLOCCHI { self.blocchi.remove(0).1 } else { Vec::new() };
                    b.resize((self.lungo - inizio).min(BLOCCO as u64) as usize, 0);
                    if !self.prendi(sc, inizio, &mut b) {
                        return fatti;
                    }
                    (inizio, b)
                }
            };
            let da = &b.1[(at - inizio) as usize..];
            let n = da.len().min(o.len() - fatti);
            o[fatti..fatti + n].copy_from_slice(&da[..n]);
            (fatti, at) = (fatti + n, at + n as u64);
            self.blocchi.push(b);
        }
        fatti
    }
}

struct App {
    sc: Scena,
    /// I filmati dati, e quello aperto.
    file: Vec<u16>,
    qui: usize,
    film: Option<(Disco, Box<Film>)>,
    /// Le immagini non hanno altro.
    finite: bool,
    errore: bool,
    /// In pausa si è andati avanti di qualche fotogramma: il suono non lo sa.
    passo: bool,
    detto: (Option<usize>, bool),
    quando: u32,
}

impl App {
    fn apri(&mut self, i: usize) {
        let h = self.file[i];
        self.qui = i;
        self.film = None;
        self.sc = Scena { area: self.sc.area, faccia: self.sc.faccia, ..Scena::nuova() };
        let film = Disco::apri(&mut self.sc, h).and_then(|mut d| {
            let sc = &mut self.sc;
            let f = Film::open(d.lungo, &mut |at, o| d.leggi(sc, at, o)).ok()?;
            Some((d, Box::new(f)))
        });
        self.errore = film.is_none();
        self.film = film;
        if let Some((_, f)) = &self.film {
            self.finite = f.pictures.is_none();
            self.sc.muto = f.sound.is_none();
            if let Some(s) = &f.sound {
                (self.sc.hz, self.sc.canali) = (s.rate().max(1) as u64, s.channels().max(1) as usize);
            }
            self.sc.suona = true;
        }
        self.dichiara();
        self.di();
    }

    /// Il sistema mostra il video coi suoi tasti; senza un film (o se non si legge) lo dice lui.
    fn dichiara(&mut self) {
        let m = posta();
        let mut d = Cmds { b: &mut m.cmds, n: 0 };
        d.sys();
        if self.film.is_some() {
            d.watch();
        } else if self.errore {
            d.status("Questo filmato non si legge".as_bytes());
        }
        d.declare(&mut m.reply);
    }

    fn dura(&self) -> u64 {
        self.film.as_ref().map_or(0, |f| f.1.ms)
    }

    /// Dice alla scrivania cosa si guarda, a che punto e quanto dura (op 14).
    fn di(&mut self) {
        self.detto = (self.film.as_ref().map(|_| self.qui), self.sc.suona);
        let h = if self.film.is_some() { self.file[self.qui] } else { 0 };
        let mut p = [self.sc.suona as u8, 0, 0, 0, 0];
        p[1..].copy_from_slice(&(self.dura().min(u32::MAX as u64) as u32).to_le_bytes());
        let qui = self.sc.qui.max(0) as u32;
        chiedi(&mut self.sc, 14, h, qui, &p);
        self.quando = ms();
    }

    fn vai(&mut self, a: u64) {
        let a = a.min(self.dura());
        let Some((d, f)) = &mut self.film else { return };
        self.sc.salta(a);
        let sc = &mut self.sc;
        if let Some(p) = &mut f.pictures {
            p.seek(a, &mut |at, o| d.leggi(sc, at, o));
        }
        if let Some(s) = &mut f.sound {
            s.seek(a, &mut |at, o| d.leggi(sc, at, o));
            // Se le casse c'erano si riprovano.
            sc.muto = false;
        }
        (self.finite, self.passo) = (f.pictures.is_none(), false);
    }

    /// È arrivato in fondo?
    fn finito(&self) -> bool {
        self.finite && self.sc.coda.is_empty() && self.sc.muto && self.sc.pcm.is_empty() && self.sc.qui >= self.dura().min(i64::MAX as u64) as i64
    }

    fn comando(&mut self, c: u32) {
        if self.film.is_none() {
            return;
        }
        match c {
            1 => {
                self.sc.suona ^= true;
                if self.sc.suona && self.finito() {
                    self.vai(0);
                } else if self.passo {
                    self.vai(self.sc.qui as u64);
                }
                if let Some(s) = &self.sc.casse {
                    s.ferma(!self.sc.suona);
                }
                self.sc.ora = ms();
            }
            2 if self.qui + 1 < self.file.len() => self.apri(self.qui + 1),
            3 if self.sc.qui < 3000 && self.qui > 0 => self.apri(self.qui - 1),
            3 => self.vai(0),
            _ => {}
        }
    }

    /// Un pezzetto di lavoro per i prossimi istanti; falso se è tutto pronto.
    fn decodifica(&mut self) -> bool {
        let Some((d, f)) = &mut self.film else { return false };
        let sc = &mut self.sc;
        // Il suono per primo: costa poco, e se manca si sente.
        if let Some(s) = f.sound.as_mut().filter(|_| !sc.muto && sc.pcm.len() < sc.hz as usize * sc.canali / 4) {
            let mut v = Vec::new();
            if s.next(&mut |at, o| d.leggi(sc, at, o), &mut v) {
                sc.pcm.extend(v);
            } else {
                sc.muto = true;
            }
            return true;
        }
        if self.finite || sc.coda.len() >= PRONTI {
            return false;
        }
        match f.pictures.as_mut().map(|p| p.step(&mut |at, o| d.leggi(sc, at, o))) {
            Some(Step::Shot(t, s)) => sc.coda.push_back((t, s)),
            Some(Step::More) => {}
            _ => self.finite = true,
        }
        true
    }

    /// Dopo un salto si riparte quando c'è il primo fotogramma, non prima.
    fn pronto(&self) -> bool {
        self.finite || self.sc.visto >= 0 || !self.sc.coda.is_empty()
    }

    fn giro(&mut self) {
        let (mut punto, mut dato) = (None, None);
        while let Some(k) = tasto() {
            if k & KEY_SYS != 0 {
                if k & SYS_PTR != 0 {
                    if k & SYS_AREA != 0 && k & SYS_TEMA == 0 {
                        self.sc.area = ((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
                        // Un filmato intero la scrivania lo allarga da sé.
                        self.sc.ridipingi |= !self.sc.intero;
                    }
                } else if k & SYS_VAI != 0 {
                    // Trascinando il cursore ne arrivano molti: vale l'ultimo.
                    punto = Some((k & 0xFF_FFFF) as u64 * 10);
                }
            } else if k & 0xFFFF_FF00 == K_MENU | 0xFD00 {
                self.comando(k & 0xFF);
            } else if k & 0xF800_0000 == K_OPEN {
                let h = k as u16;
                let i = self.file.iter().position(|&x| x == h).unwrap_or(self.file.len());
                if i == self.file.len() {
                    self.file.push(h);
                }
                dato = dato.or(Some(i));
            } else if k == '.' as u32 && !self.sc.suona {
                // In pausa, un fotogramma avanti.
                if let Some(f) = self.sc.coda.front() {
                    (self.sc.qui, self.passo) = (f.0 as i64, true);
                }
            }
        }
        if let Some(i) = dato {
            self.apri(i);
        } else if let Some(p) = punto {
            self.vai(p);
            self.di();
        }
        let lavora = self.decodifica();
        if self.pronto() {
            self.sc.tempo();
            self.sc.mostra();
        } else {
            self.sc.ora = ms();
        }
        if self.sc.suona && self.finito() {
            self.sc.suona = false;
            self.sc.qui = self.dura() as i64;
        }
        if self.film.is_some() && (self.detto != (Some(self.qui), self.sc.suona) || self.sc.suona && ms().wrapping_sub(self.quando) >= DIRE) {
            self.di();
        }
        if !lavora {
            call(&IDLE, &mut posta().reply);
        }
    }
}

extern "C" fn vai() -> ! {
    hvideo::set_team(&FILI);
    prisma::mem::set_free(heap::liberi());
    call(&WANT, &mut posta().reply);
    let mut a = App { sc: Scena::nuova(), file: Vec::new(), qui: 0, film: None, finite: true, errore: false, passo: false, detto: (None, false), quando: 0 };
    a.dichiara();
    loop {
        a.giro();
    }
}

#[no_mangle]
#[link_section = ".text._start"]
unsafe extern "C" fn _start() -> ! {
    core::arch::asm!("lea rsp, [rip + {p} + {n}]", "xor ebp, ebp", "call {vai}", "ud2", p = sym P, n = const PILA, vai = sym vai, options(noreturn));
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    let mut r = [0u8; 16];
    call(&EXIT, &mut r);
    loop {}
}
