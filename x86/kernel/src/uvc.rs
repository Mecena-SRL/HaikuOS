//! Webcam USB (classe video, `uvc/`) sui controller di `usbhid.rs`: negoziazione Probe/Commit,
//! impostazione alternativa e flusso isocrono (o bulk) su un anello di `xhci.rs`. Il flusso gira
//! solo con la Fotocamera aperta: chiuderla ferma il flusso e la luce della webcam. MJPEG e YUY2
//! diventano pixel qui (`prisma`), la scrivania li disegna nel mirino. Il microfono, se c'è, è una scheda
//! audio come le altre (`usbsnd.rs`) sullo stesso dispositivo. Mai provato su una webcam vera: in QEMU ce n'è
//! una finta (`scripts/usb-webcam-finta.py`).
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

use haiku_desk::apps::camera::Fotogramma;
use haiku_uvc::{Accordo, Codifica, Flusso, PROBE_LEN};

use crate::blkdev::Dma;
use crate::xhci::{Dev, Event, Hc, Ring, EP_RING, IOC, ISP, SIA, TRB_ISOCH, TRB_NORMAL};

/// Trasferimenti in volo: 240 micro-frame ≈ 30 ms di margine tra due letture.
const TD: usize = 240;

pub struct Cam {
    pub d: Arc<Dev>,
    pub info: haiku_uvc::Camera,
    on: Option<On>,
    /// Ultimo fotogramma intero, da decodificare quando la scrivania lo chiede.
    last: Option<Vec<u8>>,
    modo: (Codifica, u16, u16),
}

struct On {
    alt: haiku_uvc::Alt,
    dci: u32,
    ring: Ring,
    bufs: Dma,
    q: VecDeque<(u64, u16)>,
    len: u32,
    flusso: Flusso,
}

/// Camera trovata nella configurazione `c` del dispositivo già con indirizzo.
pub fn attach(hc: &mut Hc, d: Dev, c: &[u8]) -> Result<Cam, Dev> {
    let Some(info) = haiku_uvc::camera(c) else { return Err(d) };
    if info.modi.is_empty() || !hc.configure(&d, c[5], &[]) {
        return Err(d);
    }
    Ok(Cam { d: Arc::new(d), info, on: None, last: None, modo: (Codifica::Mjpeg, 0, 0) })
}

fn req(hc: &mut Hc, d: &Dev, r: haiku_uvc::Richiesta) -> Option<usize> {
    hc.control(d, r.0, r.1, r.2, r.3, r.4)
}

/// Probe con il modo, lettura di ciò che la camera accetta, Commit. UVC 1.0 vuole 26 byte.
fn negozia(hc: &mut Hc, d: &Dev, vs: u8, p: &[u8; PROBE_LEN]) -> Option<Accordo> {
    for n in [PROBE_LEN, 26] {
        let mut r = haiku_uvc::probe(vs, false, false);
        r.4 = n as u16;
        hc.ctrl_buf_mut(n).copy_from_slice(&p[..n]);
        if req(hc, d, r).is_none() {
            continue;
        }
        let mut g = haiku_uvc::probe(vs, false, true);
        g.4 = n as u16;
        let got = req(hc, d, g)?;
        let mut a = [0u8; PROBE_LEN];
        a[..got.min(n)].copy_from_slice(&hc.ctrl_buf(got.min(n))[..]);
        let mut c = haiku_uvc::probe(vs, true, false);
        c.4 = n as u16;
        hc.ctrl_buf_mut(n).copy_from_slice(&a[..n]);
        req(hc, d, c)?;
        return haiku_uvc::accordo(&a[..n]);
    }
    None
}

impl Cam {
    /// Accende il flusso alla misura e ai fotogrammi chiesti (o i più vicini che la camera ha).
    pub fn start(&mut self, hc: &mut Hc, w: u16, h: u16, fps: u32) -> bool {
        let Some(m) = self.info.scegli(w, h, fps).cloned() else { return false };
        if self.on.is_some() {
            if (m.codifica, m.w, m.h) == self.modo {
                return true;
            }
            self.stop(hc);
        }
        let Some(a) = negozia(hc, &self.d, self.info.vs, &haiku_uvc::proposta(&m, m.intervallo(fps))) else { return false };
        let Some(alt) = self.info.alt_per(a.max_payload) else { return false };
        let Some(bufs) = hc.pool.alloc(8) else { return false };
        let ring = Ring::new(self.d.at(EP_RING[0]));
        let hs = self.d.high();
        let (kind, int) = if alt.iso { (5, crate::xhci::interval(hs, alt.intervallo)) } else { (6, 0) };
        let ep = (alt.ep, kind, alt.mps as u32, int, ring.base() as u64);
        if !hc.endpoints(&self.d, &[ep], &[]) || req(hc, &self.d, haiku_uvc::set_interfaccia(self.info.vs, alt.alt)).is_none() {
            return false;
        }
        let len = if alt.iso { alt.banda } else { a.max_payload.clamp(512, 4096) };
        let max = (m.max_frame.max(a.max_frame) as usize).clamp(64 << 10, 8 << 20);
        let mut on = On { alt, dci: 2 * (alt.ep & 0xF) as u32 + 1, ring, bufs, q: VecDeque::with_capacity(TD), len, flusso: Flusso::new(max) };
        for b in 0..TD as u16 {
            on.push(b);
        }
        hc.ring_db(self.d.slot, on.dci);
        self.modo = (m.codifica, m.w, m.h);
        self.on = Some(on);
        true
    }

    /// Ferma il flusso: impostazione 0 (niente banda, luce spenta) e endpoint tolto.
    pub fn stop(&mut self, hc: &mut Hc) {
        if let Some(on) = self.on.take() {
            // Prima l'endpoint: dopo, la webcam non risponde più.
            hc.endpoints(&self.d, &[], &[on.alt.ep]);
            let _ = req(hc, &self.d, haiku_uvc::set_interfaccia(self.info.vs, 0));
        }
        self.last = None;
    }

    /// È stata staccata.
    pub fn end(self, hc: &mut Hc) {
        let ep = self.on.as_ref().map(|on| on.alt.ep);
        hc.leave(&self.d, ep.as_slice());
    }

    /// Un evento di trasferimento di questa camera: i pacchetti finiti vanno al flusso e i loro
    /// buffer tornano in coda. Quelli saltati (micro-frame persi) tornano in coda vuoti.
    pub fn event(&mut self, hc: &mut Hc, e: &Event) {
        let Some(on) = self.on.as_mut().filter(|o| o.dci == e.ep()) else { return };
        // Coda svuotata (15) o endpoint fermato (26-28): di nessun pacchetto.
        let Some(k) = on.q.iter().position(|x| x.0 == e.param).filter(|_| !matches!(e.code(), 15 | 26..=28)) else { return };
        for i in 0..=k {
            let Some((_, b)) = on.q.pop_front() else { break };
            if i == k && matches!(e.code(), 1 | 13) {
                let got = on.len.saturating_sub(e.status & 0xFF_FFFF) as usize;
                let at = on.bufs.phys as usize + b as usize * 4096;
                // SAFETY: buffer DMA della camera, il controller ha finito di scriverlo.
                let p = unsafe { core::slice::from_raw_parts(at as *const u8, got) };
                if let Some(f) = on.flusso.pacchetto(p) {
                    self.last = Some(f);
                }
            }
            on.push(b);
        }
        hc.ring_db(self.d.slot, on.dci);
    }

    /// Regole della Fotocamera Pro (`Fotocamera::sensore`): tempo in 100 µs, ISO, kelvin (0 =
    /// automatico), fuoco automatico. L'ISO diventa guadagno nella scala della camera (100 = minimo,
    /// ogni raddoppio un settimo della scala). Quello che la camera non ha si salta.
    pub fn regola(&mut self, hc: &mut Hc, [tempo, iso, kelvin, af]: [i32; 4]) {
        use haiku_uvc::Controllo::*;
        let manuale = tempo > 0 || iso > 0;
        self.set(hc, EsposizioneAuto, if manuale { 1 } else { 8 });
        if tempo > 0 {
            self.set(hc, Tempo, tempo);
        }
        if iso > 0 {
            let (lo, hi) = (self.get(hc, Guadagno, haiku_uvc::GET_MIN), self.get(hc, Guadagno, haiku_uvc::GET_MAX));
            let passi = (31 - (iso.max(100) as u32 / 100).leading_zeros()).min(7) as i32;
            self.set(hc, Guadagno, lo + (hi - lo) * passi / 7);
        }
        self.set(hc, BiancoAuto, (kelvin == 0) as i32);
        if kelvin > 0 {
            self.set(hc, Bianco, kelvin);
        }
        self.set(hc, FuocoAuto, af);
    }

    fn set(&mut self, hc: &mut Hc, k: haiku_uvc::Controllo, v: i32) {
        if let Some(r) = self.info.controllo(k, haiku_uvc::SET_CUR) {
            hc.ctrl_buf_mut(4).copy_from_slice(&v.to_le_bytes());
            let _ = req(hc, &self.d, r);
        }
    }

    fn get(&mut self, hc: &mut Hc, k: haiku_uvc::Controllo, q: u8) -> i32 {
        let Some(r) = self.info.controllo(k, q) else { return 0 };
        let n = req(hc, &self.d, r).unwrap_or(0).min(4);
        let mut b = [0u8; 4];
        b[..n].copy_from_slice(hc.ctrl_buf(n));
        // Guadagno: 2 byte con segno.
        if n == 2 { i16::from_le_bytes([b[0], b[1]]) as i32 } else { i32::from_le_bytes(b) }
    }

    /// Ultimo fotogramma in pixel, se ne è arrivato uno nuovo.
    pub fn frame(&mut self) -> Option<Fotogramma> {
        let f = self.last.take()?;
        let (k, w, h) = self.modo;
        match k {
            Codifica::Mjpeg => {
                let img = prisma::video::mjpeg(&f).ok()?;
                Some(Fotogramma { w: img.w as u16, h: img.h as u16, px: img.px, jpeg: f })
            }
            Codifica::Yuy2 => {
                let mut px = alloc::vec![0u32; w as usize * h as usize];
                haiku_uvc::yuy2_rgb(&f, &mut px);
                Some(Fotogramma { w, h, px, jpeg: Vec::new() })
            }
        }
    }
}

impl On {
    fn push(&mut self, b: u16) {
        let buf = self.bufs.phys + b as u64 * 4096;
        let ctl = if self.alt.iso {
            // Un micro-frame intero: tutti i pacchetti in un solo gruppo (TBC 0, TLBPC = pacchetti - 1).
            let burst = (self.alt.mps as u32 >> 11) & 3;
            TRB_ISOCH << 10 | SIA | burst << 16 | ISP | IOC
        } else {
            TRB_NORMAL << 10 | ISP | IOC
        };
        let trb = self.ring.push(buf, self.len, ctl);
        self.q.push_back((trb, b));
    }
}

/// Prova in QEMU (`audio-test`, `scripts/test-audio.sh`) con la webcam finta, a scrivania aperta: immagine sola, col
/// microfono, microfono solo, di nuovo insieme finché la si stacca. Si ripete ogni volta che la si riattacca.
#[cfg(feature = "audio-test")]
pub fn test() {
    use crate::{snd, timer::now_us, usbhid};
    use alloc::format;
    use haudio::{engine::{Engine, Source, To}, fmt::Fmt, hal::Config, pipe::Pipe};
    #[derive(Default)]
    struct Prova {
        /// Volte che è stata staccata.
        giro: usize,
        passo: usize,
        da: u64,
        /// Immagini arrivate, a pezzi, e l'ultimo grigio.
        viste: [usize; 2],
        grigio: u32,
        mic: Option<(u32, Arc<Pipe>)>,
    }
    static mut P: Option<Prova> = None;
    // SAFETY: solo dal ciclo della scrivania.
    let p = unsafe { &mut *core::ptr::addr_of_mut!(P) }.get_or_insert_default();
    let now = now_us();
    let mic = |p: &mut Prova| {
        let tube = Pipe::new(1 << 19);
        let c = Config::new(snd::RATE, 1, Fmt::S16);
        p.mic = snd::with(|e| e.attach(snd::SYSTEM, To::In, c, Source::Pipe(tube.clone())).ok()).flatten().map(|id| (id, tube));
    };
    // Quanti campioni e quanti storti: dieci giri a 1 kHz, ognuno somiglia a quello di allora.
    let ear = |p: &mut Prova| {
        let Some((id, tube)) = p.mic.take() else { return (0, 0, 0) };
        snd::with(|e| e.detach(id));
        let mut b = alloc::vec![0; tube.len()];
        tube.read(&mut b);
        let x: Vec<i32> = b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as i32).collect();
        let from = x.iter().position(|v| v.abs() > 3000).unwrap_or(x.len());
        (x.len() - from, x.iter().max().copied().unwrap_or(0), (from + 960..x.len()).filter(|&i| (x[i] - x[i - 480]).abs() > 600).count())
    };
    if usbhid::cam_fps(160, 120) == 0 {
        if p.passo > 0 {
            kprintln!(&format!("[ok] webcam {}: staccata al passo {} col microfono aperto: {}", p.giro + 1, p.passo, p.mic.is_some()));
            p.mic.take().map(|(id, _)| snd::with(|e| e.detach(id)));
            *p = Prova { giro: p.giro + 1, ..Prova::default() };
        }
        return;
    }
    if let Some(f) = usbhid::cam_frame() {
        p.viste[0] += 1;
        p.viste[1] += (f.px.len() != 160 * 120 || f.px.iter().any(|x| *x != f.px[0]) || f.px[0] == p.grigio) as usize;
        p.grigio = f.px[0];
    }
    let (passed, rest) = (now - p.da, Engine::REST_US + 500_000);
    let say = |p: &mut Prova, what: &str, cam: bool, min: usize| {
        let ([n, bad], (len, top, odd)) = (core::mem::take(&mut p.viste), ear(p));
        let ok = if cam { n >= passed as usize * 12 / 1_000_000 && bad == 0 } else { n <= 1 } && len >= min && odd * 100 <= len;
        let tag = if ok { "[ok]" } else { "[ERRORE]" };
        kprintln!(&format!("{tag} webcam {}, {what}: {n} immagini, {bad} a pezzi; microfono {len} campioni, il più forte {top}, {odd} storti", p.giro + 1));
    };
    match p.passo {
        // La porta della prova dei driver si richiude da sola: la frequenza la si chiede di nuovo, e la rifiuta.
        0 if p.da == 0 => {}
        0 if passed < rest => return,
        0 => _ = usbhid::cam_modo(160, 120, 15),
        1 if passed < 2_000_000 => return,
        1 => {
            say(p, "immagine sola", true, 0);
            mic(p);
        }
        2 if passed < 4_000_000 => return,
        2 => say(p, "immagine e microfono", true, 150_000),
        3 if passed < rest => return,
        // La porta è chiusa e l'immagine continua. Poi tutti e due insieme, rifiuti compresi.
        3 => {
            say(p, "microfono chiuso", true, 0);
            usbhid::cam_modo(0, 0, 0);
            mic(p);
            usbhid::cam_modo(160, 120, 15);
        }
        4 if passed < 3_000_000 => return,
        4 => {
            say(p, "accesi nello stesso momento", true, 100_000);
            mic(p);
            usbhid::cam_modo(0, 0, 0);
        }
        5 if passed < 3_000_000 => return,
        5 => {
            say(p, "microfono solo", false, 100_000);
            mic(p);
            usbhid::cam_modo(160, 120, 15);
        }
        _ => return,
    }
    // Il primo giro segna solo l'ora.
    p.passo += (p.da > 0) as usize;
    p.da = now;
}
