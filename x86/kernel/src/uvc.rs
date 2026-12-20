//! Webcam USB (classe video, `uvc/`) sui controller di `usbhid.rs`: negoziazione Probe/Commit,
//! impostazione alternativa e flusso isocrono (o bulk) su un anello di `xhci.rs`. Il flusso gira
//! solo con la Fotocamera aperta: chiuderla ferma il flusso e la luce della webcam. MJPEG e YUY2
//! diventano pixel qui (`prisma`), la scrivania li disegna nel mirino. Da provare su una webcam
//! vera: QEMU non ne emula.
use alloc::collections::VecDeque;
use alloc::vec::Vec;

use haiku_uvc::{Accordo, Codifica, Flusso, PROBE_LEN};

use crate::blkdev::Dma;
use crate::xhci::{Dev, Event, Hc, Ring, EP_RING, IOC, ISP, SIA, TRB_ISOCH, TRB_NORMAL};

/// Trasferimenti in volo: 240 micro-frame ≈ 30 ms di margine tra due letture.
const TD: usize = 240;

pub struct Cam {
    pub d: Dev,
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
pub fn attach(hc: &mut Hc, mut d: Dev, c: &[u8]) -> Result<Cam, Dev> {
    let Some(info) = haiku_uvc::camera(c) else { return Err(d) };
    if info.modi.is_empty() || !hc.configure(&mut d, c[5], &[]) {
        return Err(d);
    }
    Ok(Cam { d, info, on: None, last: None, modo: (Codifica::Mjpeg, 0, 0) })
}

fn req(hc: &mut Hc, d: &mut Dev, r: haiku_uvc::Richiesta) -> Option<usize> {
    hc.control(d, r.0, r.1, r.2, r.3, r.4)
}

/// Probe con il modo, lettura di ciò che la camera accetta, Commit. UVC 1.0 vuole 26 byte.
fn negozia(hc: &mut Hc, d: &mut Dev, vs: u8, p: &[u8; PROBE_LEN]) -> Option<Accordo> {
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
    /// Accende il flusso a 640×480 (o la misura più vicina) e 30 fotogrammi: basta per il mirino.
    pub fn start(&mut self, hc: &mut Hc) -> bool {
        if self.on.is_some() {
            return true;
        }
        let Some(m) = self.info.scegli(640, 480, 30).cloned() else { return false };
        let Some(a) = negozia(hc, &mut self.d, self.info.vs, &haiku_uvc::proposta(&m, m.intervallo(30))) else { return false };
        let Some(alt) = self.info.alt_per(a.max_payload) else { return false };
        let Some(bufs) = Dma::new(8) else { return false };
        let ring = Ring::new(self.d.at(EP_RING[0]));
        let hs = unsafe { core::ptr::read_volatile(self.d.at(0) as *const u32) } >> 20 & 0xF >= 3;
        let (kind, int) = if alt.iso { (5, crate::xhci::interval(hs, alt.intervallo)) } else { (6, 0) };
        let ep = (alt.ep, kind, alt.mps as u32, int, ring.base() as u64);
        if !hc.endpoints(&mut self.d, &[ep], &[]) || req(hc, &mut self.d, haiku_uvc::set_interfaccia(self.info.vs, alt.alt)).is_none() {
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
            let _ = req(hc, &mut self.d, haiku_uvc::set_interfaccia(self.info.vs, 0));
            hc.endpoints(&mut self.d, &[], &[on.alt.ep]);
        }
        self.last = None;
    }

    /// Un evento di trasferimento di questa camera: i pacchetti finiti vanno al flusso e i loro
    /// buffer tornano in coda. Quelli saltati (micro-frame persi) tornano in coda vuoti.
    pub fn event(&mut self, hc: &mut Hc, e: &Event) {
        let Some(on) = self.on.as_mut().filter(|o| o.dci == e.ep()) else { return };
        while let Some((trb, b)) = on.q.pop_front() {
            if trb == e.param {
                if matches!(e.code(), 1 | 13) {
                    let got = on.len.saturating_sub(e.status & 0xFF_FFFF) as usize;
                    let at = on.bufs.phys as usize + b as usize * 4096;
                    // SAFETY: buffer DMA della camera, il controller ha finito di scriverlo.
                    let p = unsafe { core::slice::from_raw_parts(at as *const u8, got) };
                    if let Some(f) = on.flusso.pacchetto(p) {
                        self.last = Some(f);
                    }
                }
                on.push(b);
                break;
            }
            on.push(b);
        }
        hc.ring_db(self.d.slot, on.dci);
    }

    /// Ultimo fotogramma in pixel, se ne è arrivato uno nuovo.
    pub fn frame(&mut self) -> Option<(u16, u16, Vec<u32>)> {
        let f = self.last.take()?;
        let (k, w, h) = self.modo;
        match k {
            Codifica::Mjpeg => {
                let img = prisma::image::jpeg::decode(&f).ok()?;
                Some((img.w as u16, img.h as u16, img.px))
            }
            Codifica::Yuy2 => {
                let mut px = alloc::vec![0u32; w as usize * h as usize];
                haiku_uvc::yuy2_rgb(&f, &mut px);
                Some((w, h, px))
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
