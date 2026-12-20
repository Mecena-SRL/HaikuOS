//! Fotocamera (docs/fotocamera.md): lo stesso cuore delle altre forme (`haiku_fotocamera`,
//! `apps/fotocameracore`), disegnato a comandi (`iso::paint_cmds`). Qui il sensore è finto: le foto
//! e i video vanno in Immagini › Fotocamera come file della scrivania, e Foto li trova subito.
//! Le capacità sono quelle di un telefono moderno finché un driver non dice le sue: con una
//! webcam (`set_sorgente`, il kernel col driver UVC) il mirino è vivo e i fotogrammi sono i suoi.
use super::iso;
use crate::app::*;
use crate::art::Scene;
use crate::fs::{Fs, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use haiku_fotocamera::{formati::{Capacita, RISOLUZIONI}, Evento, Fotocamera, K_CLICK, K_MENU, K_SYS};

/// Una camera vera dal kernel: accende o spegne il flusso (vero se c'è), l'ultimo fotogramma
/// (larghezza, altezza, pixel) e i fotogrammi massimi a una misura.
#[derive(Clone, Copy)]
pub struct Sorgente {
    pub accendi: fn(bool) -> bool,
    pub frame: fn() -> Option<(u16, u16, Vec<u32>)>,
    pub fps: fn(u16, u16) -> u32,
    /// Regole del sensore (`Fotocamera::sensore`): tempo, ISO, bianco, fuoco automatico.
    pub regola: fn([i32; 4]),
}

static mut SORGENTE: Option<Sorgente> = None;
/// Flusso acceso: il sistema disegna «● Fotocamera accesa» sopra tutto (`Desk::paint`).
static ACCESA: AtomicBool = AtomicBool::new(false);

pub fn accesa() -> bool {
    ACCESA.load(Ordering::Relaxed)
}

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_sorgente(s: Sorgente) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { SORGENTE = Some(s) };
}
fn sorgente() -> Option<Sorgente> {
    // SAFETY: vedi `set_sorgente`.
    unsafe { *core::ptr::addr_of!(SORGENTE) }
}

pub struct Camera {
    pub c: Fotocamera,
    vivo: Option<Bitmap>,
    /// Ultime regole mandate alla webcam.
    regole: [i32; 4],
    at: (i32, i32),
    sent: (Rect, i32),
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Camera {
    pub fn new() -> Camera {
        let mut c = Fotocamera::new(Capacita::TELEFONO);
        let vivo = sorgente().filter(|s| (s.accendi)(true)).map(|s| {
            // Capacità della webcam: le sue misure e i suoi fotogrammi, codifica in software (HKV).
            let mut cap = Capacita::PROGRAMMA;
            for (f, &(w, h)) in cap.fps_max.iter_mut().zip(RISOLUZIONI.iter()) {
                *f = (s.fps)(w, h).min(240) as u16;
            }
            c = Fotocamera::new(cap);
            c.vivo = true;
            ACCESA.store(true, Ordering::Relaxed);
            Bitmap::new(0, 0, 0)
        });
        Camera { c, vivo, regole: [-1; 4], at: (0, 0), sent: (Rect::default(), 0), buf: Vec::new(), d: iso::Decl::default() }
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k).is_some();
        if r {
            self.sync();
        }
        r
    }

    /// Scatti e registrazioni diventano file in Immagini › Fotocamera.
    fn salva(&mut self, cx: &mut Ctx) {
        for e in core::mem::take(&mut self.c.eventi) {
            let (nome, kind, peso) = match e {
                // Con la webcam la foto è il fotogramma vero (in memoria, come le foto importate).
                Evento::Foto(n) if self.vivo.as_ref().is_some_and(|b| b.w > 0) => {
                    let b = self.vivo.clone().unwrap_or_default();
                    let (w, h) = (b.w as u32, b.h as u32);
                    cx.fs.captures.push(b);
                    (n, Kind::Image { scene: Scene::Beach, seed: 0, w, h, cap: cx.fs.captures.len() as u32 }, w as u64 * h as u64 / 8)
                }
                Evento::Foto(n) => {
                    let (w, h) = if self.c.imp.ris.0 >= 3840 { (4032, 3024) } else { (2016, 1512) };
                    (n, Kind::Image { scene: Scene::Beach, seed: self.c.n, w, h, cap: 0 }, w as u64 * h as u64 / 4)
                }
                Evento::Fine(n, ms) => {
                    let secs = (ms / 1000).max(1);
                    (n, Kind::Video { scene: Scene::Beach, seed: self.c.n, secs, cap: 0, frames: 0 }, self.c.imp.bitrate() / 8 * secs as u64)
                }
                Evento::Inizio(_) => continue,
            };
            let pics = cx.fs.pictures;
            let dir = match cx.fs.lookup(pics, "Fotocamera") {
                Some(d) => d,
                None => cx.fs.mkdir(pics, "Fotocamera", cx.now_min),
            };
            let nome = cx.fs.free_name(dir, &nome);
            cx.fs.add(dir, &nome, kind, peso, cx.now_min);
        }
    }
}

impl Drop for Camera {
    /// Finestra chiusa: il flusso si ferma e con lui la luce della webcam.
    fn drop(&mut self) {
        if let (Some(_), Some(s)) = (&self.vivo, sorgente()) {
            (s.accendi)(false);
            ACCESA.store(false, Ordering::Relaxed);
        }
    }
}

impl App for Camera {
    fn kind(&self) -> AppKind {
        AppKind::Camera
    }
    fn title(&self, _fs: &Fs) -> String {
        "Fotocamera".into()
    }
    fn size(&self) -> (i32, i32) {
        (760, 480)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if self.sent != (r, th.fs) {
            self.sent = (r, th.fs);
            iso::metrics(p, &th, r).into_iter().for_each(|k| _ = self.c.key(k));
        }
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        iso::paint_cmds(p, &th, r, &self.buf);
        if let Some(b) = self.vivo.as_ref().filter(|b| b.w > 0) {
            // L'immagine riempie la vista tenendo le proporzioni (ritaglio al centro).
            let [x, y, w, h] = self.c.vista;
            let v = Rect::new(r.x + x, r.y + y, w, h);
            let s = (w * 1024 / b.w).max(h * 1024 / b.h);
            let (iw, ih) = (b.w * s / 1024, b.h * s / 1024);
            let old = p.clip_to(v);
            p.image(b, Rect::new(v.x + (w - iw) / 2, v.y + (h - ih) / 2, iw, ih), 0);
            p.restore(old);
        }
        self.sync();
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let mut changed = self.c.set_now(cx.now_ms);
        if let (Some(b), Some(s)) = (self.vivo.as_mut(), sorgente()) {
            let r = self.c.sensore();
            if r != self.regole {
                self.regole = r;
                (s.regola)(r);
            }
            if let Some((w, h, px)) = (s.frame)() {
                *b = Bitmap { w: w as i32, h: h as i32, px };
                changed = true;
            }
        }
        if !self.c.eventi.is_empty() {
            self.salva(cx);
        }
        changed
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | x << 12 | y);
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        iso::code(k, m).is_some_and(|c| c & K_SYS == 0 && self.send(c))
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            self.send(K_MENU | id as u32);
        }
    }
}
