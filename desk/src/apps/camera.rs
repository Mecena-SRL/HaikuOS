//! Fotocamera (docs/fotocamera.md): lo stesso cuore delle altre forme (`haiku_fotocamera`,
//! `apps/fotocameracore`), disegnato a comandi (`iso::paint_cmds`). Qui il sensore è finto: le foto
//! e i video vanno in Immagini › Fotocamera come file della scrivania, e Foto li trova subito.
//! Le capacità sono quelle di un telefono moderno finché un driver non dice le sue: con una
//! webcam (`set_sorgente`, il kernel col driver UVC) il mirino è vivo, i fotogrammi sono i suoi e i video hanno il
//! suono del microfono scelto in Impostazioni.
use super::iso;
use crate::app::*;
use crate::art::Scene;
use crate::fs::{Fs, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::suono::{Cosa, Voce};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use alloc::format;
use haiku_fotocamera::avi::Avi;
use haiku_fotocamera::formati::{Capacita, Contenitore, Impostazioni, Video, RISOLUZIONI};
use haiku_fotocamera::{immagine, wav, Evento, Fotocamera, K_CLICK, K_MENU, K_SYS};
use prisma::image::jpeg::{self, Exif};

/// Un fotogramma della webcam: pixel e, se la camera lo manda già così, il JPEG originale.
pub struct Fotogramma {
    pub w: u16,
    pub h: u16,
    pub px: Vec<u32>,
    pub jpeg: Vec<u8>,
}

/// Una camera vera dal kernel: accende il flusso a una misura (0 = spegne), l'ultimo fotogramma,
/// i fotogrammi massimi a una misura, le regole del sensore e dove salvare i file.
#[derive(Clone, Copy)]
pub struct Sorgente {
    pub modo: fn(u16, u16, u32) -> bool,
    pub frame: fn() -> Option<Fotogramma>,
    pub fps: fn(u16, u16) -> u32,
    /// Regole del sensore (`Fotocamera::sensore`): tempo, ISO, bianco, fuoco automatico.
    pub regola: fn([i32; 4]),
    /// Salva un file in Immagini sul disco (casa della persona). Falso se non si può.
    pub archivio: fn(&str, &[u8]) -> bool,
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

/// Un video si ferma da solo a questa misura (resta in memoria fino alla fine).
const VIDEO_MAX: usize = 192 << 20;

/// Webcam accesa: ultimo fotogramma vero, immagine da mostrare (con gli strumenti), misura chiesta.
struct Vivo {
    s: Sorgente,
    ultimo: Option<Fotogramma>,
    vista: Bitmap,
    modo: (u16, u16, u16),
    video: Option<Ripresa>,
}

/// Un video che si sta girando: i fotogrammi, e ciò che entra dal microfono scelto in Impostazioni.
struct Ripresa {
    avi: Avi,
    da: u32,
    /// Quanto è durata finora.
    ms: u32,
    /// Campioni al secondo, canali e bit scelti quando è cominciata.
    hz: u32,
    canali: u8,
    bit: u8,
    mic: Option<Box<dyn Voce>>,
    /// Il suono è cominciato: prima, il microfono si stava accendendo.
    sente: bool,
    /// La copia WAV accanto al video, se in Impostazioni c'è.
    wav: Option<Vec<u8>>,
}

impl Ripresa {
    fn nuova(w: u16, h: u16, i: &Impostazioni, ora: u32) -> Ripresa {
        let mic = crate::suono::apri(Cosa::Ascolta(i.hz));
        let audio = mic.is_some().then_some((i.hz, i.canali as u16, i.bit_audio as u16));
        let wav = (i.wav_a_parte && mic.is_some()).then(Vec::new);
        Ripresa { avi: Avi::new(w, h, i.fps, audio), da: ora, ms: 0, hz: i.hz, canali: i.canali, bit: i.bit_audio, mic, sente: false, wav }
    }

    fn piena(&self) -> bool {
        self.avi.len() >= VIDEO_MAX
    }

    /// Ciò che è entrato dal microfono dall'ultima volta. Il primo pezzo ha davanti il silenzio che manca dall'inizio.
    fn ascolta(&mut self, ora: u32) {
        self.ms = ora.wrapping_sub(self.da);
        let mut q31 = Vec::new();
        let Some((n, us)) = self.mic.as_mut().and_then(|m| m.raccogli(&mut q31)).filter(|x| x.0 > 0) else { return };
        let mut pcm = Vec::new();
        if !core::mem::replace(&mut self.sente, true) {
            let hz = self.hz as u64;
            let manca = (self.ms as u64 * hz / 1000).saturating_sub(n + us as u64 * hz / 1_000_000).min(hz);
            pcm.resize(manca as usize * self.canali as usize * self.bit as usize / 8, 0);
        }
        for f in q31.chunks_exact(2) {
            let mono = [f[0] / 2 + f[1] / 2];
            for v in if self.canali == 1 { &mono[..] } else { f } {
                pcm.extend_from_slice(&v.to_le_bytes()[4 - self.bit as usize / 8..]);
            }
        }
        self.avi.suono(&pcm);
        if let Some(w) = self.wav.as_mut() {
            w.append(&mut pcm);
        }
    }
}

pub struct Camera {
    pub c: Fotocamera,
    vivo: Option<Vivo>,
    /// Ultime regole mandate alla webcam.
    regole: [i32; 4],
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
}

/// JPEG del fotogramma: quello della camera se c'è, se no codificato qui.
fn jpeg_di(f: &Fotogramma, q: u8) -> Vec<u8> {
    if !f.jpeg.is_empty() {
        return f.jpeg.clone();
    }
    let img = prisma::Image { w: f.w as u32, h: f.h as u32, px: f.px.clone() };
    prisma::image::jpeg::encode(&img, q).unwrap_or_default()
}

impl Camera {
    pub fn new() -> Camera {
        let mut c = Fotocamera::new(Capacita::TELEFONO);
        let vivo = sorgente().filter(|s| (s.modo)(640, 480, 30)).map(|s| {
            // Capacità della webcam: le sue misure e i suoi fotogrammi; video in AVI MJPEG, scritto qui.
            let mut cap = Capacita::PROGRAMMA;
            for (f, &(w, h)) in cap.fps_max.iter_mut().zip(RISOLUZIONI.iter()) {
                *f = (s.fps)(w, h).min(240) as u16;
            }
            (cap.video, cap.contenitori) = (1 << Video::Mjpeg as u8, 1 << Contenitore::Avi as u8);
            c = Fotocamera::new(cap);
            c.vivo = true;
            ACCESA.store(true, Ordering::Relaxed);
            Vivo { s, ultimo: None, vista: Bitmap::default(), modo: (640, 480, 30), video: None }
        });
        Camera { c, vivo, regole: [-1; 4], at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default() }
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

    /// La webcam: misura, regole, fotogramma nuovo con gli strumenti, video che si allunga.
    fn webcam(&mut self, ora: u32) -> bool {
        let Some(v) = self.vivo.as_mut() else { return false };
        // Il mirino gira alla misura del MENU (Ripresa), se la webcam ce l'ha.
        let (w, h) = self.c.imp.ris;
        let want = (w, h, self.c.imp.ripresa.max(self.c.imp.fps));
        if want != v.modo && v.video.is_none() && (v.s.fps)(w, h) > 0 {
            v.modo = want;
            if !(v.s.modo)(w, h, want.2 as u32) {
                (v.s.modo)(640, 480, 30);
            }
        }
        let r = self.c.sensore();
        if r != self.regole {
            self.regole = r;
            (v.s.regola)(r);
        }
        if let Some(r) = v.video.as_mut().filter(|r| !r.piena()) {
            r.ascolta(ora);
        }
        let Some(f) = (v.s.frame)() else { return false };
        if let Some(r) = v.video.as_mut() {
            if !r.piena() {
                r.avi.frame(&jpeg_di(&f, 80));
            } else {
                r.mic = None;
                self.c.nota = "Video al limite della memoria: premi per fermare".into();
            }
        }
        let mut px = f.px.clone();
        self.c.istogramma = immagine::elabora(&mut px, f.w as usize, f.h as usize, self.c.strumenti());
        v.vista = Bitmap { w: f.w as i32, h: f.h as i32, px: px.into() };
        v.ultimo = Some(f);
        true
    }

    /// Scatti e registrazioni diventano file in Immagini › Fotocamera (e sul disco, con la webcam).
    fn salva(&mut self, cx: &mut Ctx) {
        let pics = cx.fs.pictures;
        let dir = match cx.fs.lookup(pics, "Fotocamera") {
            Some(d) => d,
            None => cx.fs.mkdir(pics, "Fotocamera", cx.now_min),
        };
        for e in core::mem::take(&mut self.c.eventi) {
            let vero = self.vivo.as_ref().and_then(|v| v.ultimo.as_ref().map(|f| (v.s, f)));
            let (nome, kind, peso) = match e {
                // Con la webcam la foto è il fotogramma vero: JPEG con l'EXIF, su disco e in Foto.
                Evento::Foto(n) if vero.is_some() => {
                    let (s, f) = vero.unwrap();
                    let (d, mo, y, h, mi) = crate::fs::date_of(cx.now_min);
                    let [tempo, iso, _, _] = self.c.sensore();
                    let e = Exif {
                        make: "HaikuOS".into(),
                        model: "Webcam USB".into(),
                        date: format!("{y:04}:{:02}:{d:02} {h:02}:{mi:02}:00", mo + 1),
                        orientation: 1,
                        exposure: (tempo > 0).then_some((tempo as u32, 10_000)),
                        iso: (iso > 0).then_some(iso as u32),
                        ..Exif::default()
                    };
                    let j = jpeg::with_exif(&jpeg_di(f, 92), &e);
                    let n = cx.fs.free_name(dir, &n);
                    (s.archivio)(&n, &j);
                    let _ = crate::importa::import_photo(cx.fs, dir, &n, &j, cx.now_min);
                    continue;
                }
                Evento::Foto(n) => {
                    let (w, h) = if self.c.imp.ris.0 >= 3840 { (4032, 3024) } else { (2016, 1512) };
                    (n, Kind::Image { scene: Scene::Beach, seed: self.c.n, w, h, cap: 0 }, w as u64 * h as u64 / 4)
                }
                Evento::Inizio(_) => {
                    if let Some(v) = self.vivo.as_mut() {
                        // La misura che la webcam manda davvero: può non essere quella chiesta.
                        let (w, h) = v.ultimo.as_ref().map_or((v.modo.0, v.modo.1), |f| (f.w, f.h));
                        v.video = Some(Ripresa::nuova(w, h, &self.c.imp, cx.now_ms));
                    }
                    continue;
                }
                Evento::Fine(n, ms) => {
                    let secs = (ms / 1000).max(1);
                    match self.vivo.as_mut().and_then(|v| v.video.take().map(|a| (v, a))) {
                        // Il file vero: i fotogrammi arrivati, al ritmo misurato.
                        Some((v, mut r)) => {
                            if !r.piena() {
                                r.ascolta(cx.now_ms);
                            }
                            r.avi.durata(r.ms);
                            let (secs, file) = ((r.ms / 1000).max(1), r.avi.fine());
                            let n = cx.fs.free_name(dir, &n);
                            (v.s.archivio)(&n, &file);
                            if let Some(pcm) = r.wav.filter(|w| !w.is_empty()) {
                                let mut dati = wav::intestazione(r.hz, r.bit, r.canali, pcm.len() as u32).to_vec();
                                dati.extend(pcm);
                                let n = cx.fs.free_name(dir, &format!("{}.wav", n.trim_end_matches(".avi")));
                                (v.s.archivio)(&n, &dati);
                                let peso = dati.len() as u64;
                                cx.fs.add(dir, &n, Kind::Audio { title: n.clone(), artist: String::new(), album: String::new(), secs, seed: 0, dati: dati.into() }, peso, cx.now_min);
                            }
                            cx.fs.captures.push(v.vista.clone());
                            let cap = cx.fs.captures.len() as u32;
                            (n, Kind::Video { scene: Scene::Beach, seed: 0, secs, cap, frames: 1 }, file.len() as u64)
                        }
                        None => (n, Kind::Video { scene: Scene::Beach, seed: self.c.n, secs, cap: 0, frames: 0 }, self.c.imp.bitrate() / 8 * secs as u64),
                    }
                }
            };
            let nome = cx.fs.free_name(dir, &nome);
            cx.fs.add(dir, &nome, kind, peso, cx.now_min);
        }
    }
}

impl Drop for Camera {
    /// Finestra chiusa: il flusso si ferma e con lui la luce della webcam.
    fn drop(&mut self) {
        if let Some(v) = &self.vivo {
            (v.s.modo)(0, 0, 0);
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
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        // Sotto l'immagine viva lo sfondo, sopra gli strumenti e i comandi (`Fotocamera::taglio`).
        let k = if self.vivo.is_some() { self.c.taglio.min(self.buf.len()) } else { self.buf.len() };
        iso::paint_cmds(p, &th, r, &self.buf[..k]);
        if let Some(b) = self.vivo.as_ref().map(|v| &v.vista).filter(|b| b.w > 0) {
            // L'immagine riempie la vista tenendo le proporzioni (ritaglio al centro).
            let [x, y, w, h] = self.c.vista;
            let v = Rect::new(r.x + x, r.y + y, w, h);
            let s = (w * 1024 / b.w).max(h * 1024 / b.h);
            let (iw, ih) = (b.w * s / 1024, b.h * s / 1024);
            let old = p.clip_to(v);
            p.image(b, Rect::new(v.x + (w - iw) / 2, v.y + (h - ih) / 2, iw, ih), 0);
            p.restore(old);
        }
        iso::paint_cmds(p, &th, r, &self.buf[k..]);
        self.sync();
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let mut changed = self.c.set_now(cx.now_ms);
        changed |= self.webcam(cx.now_ms);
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
