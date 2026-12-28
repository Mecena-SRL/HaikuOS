//! X11, anche dentro XWayland: una finestra figlia, i pixel mandati a strisce.
use super::Tocco;
use clap_sys::{ext::gui::*, plugin::clap_plugin};
use core::ffi::CStr;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::{xproto::*, Event};
use x11rb::rust_connection::RustConnection;

pub const API: &CStr = CLAP_WINDOW_API_X11;
pub const PUNTI: bool = false;

pub struct Vetro {
    c: RustConnection,
    w: Window,
    gc: Gcontext,
    fondo: u8,
    misura: (i32, i32),
    scala: f64,
    scoperto: bool,
}

impl Vetro {
    pub unsafe fn nuovo(sotto: &clap_window_handle, _: *const clap_plugin, (w, h): (i32, i32), scala: f64) -> Option<Vetro> {
        let (c, n) = x11rb::connect(None).ok()?;
        let s = &c.setup().roots[n];
        let (id, gc, fondo) = (c.generate_id().ok()?, c.generate_id().ok()?, s.root_depth);
        let e = EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW;
        c.create_window(fondo, id, sotto.x11 as Window, 0, 0, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, s.root_visual, &CreateWindowAux::new().event_mask(e).border_pixel(0).colormap(s.default_colormap)).ok()?.check().ok()?;
        c.create_gc(gc, id, &CreateGCAux::new()).ok()?;
        c.map_window(id).ok()?;
        c.flush().ok()?;
        Some(Vetro { c, w: id, gc, fondo, misura: (w, h), scala, scoperto: true })
    }
    pub fn misura(&self) -> ((i32, i32), f64) {
        (self.misura, self.scala)
    }
    pub fn grande(&mut self, w: i32, h: i32) {
        self.misura = (w, h);
        _ = self.c.configure_window(self.w, &ConfigureWindowAux::new().width(w as u32).height(h as u32));
        _ = self.c.flush();
    }
    pub fn vedi(&self, si: bool) {
        _ = if si { self.c.map_window(self.w) } else { self.c.unmap_window(self.w) };
        _ = self.c.flush();
    }
    pub fn scoperto(&mut self) -> bool {
        core::mem::take(&mut self.scoperto)
    }
    pub fn mostra(&mut self, px: &[u32], (w, h): (i32, i32)) {
        let b = unsafe { core::slice::from_raw_parts(px.as_ptr() as *const u8, px.len() * 4) };
        let riga = w as usize * 4;
        let righe = ((self.c.maximum_request_bytes() - 64) / riga).clamp(1, h as usize);
        for (k, s) in b.chunks(righe * riga).enumerate() {
            _ = self.c.put_image(ImageFormat::Z_PIXMAP, self.w, self.gc, w as u16, (s.len() / riga) as u16, 0, (k * righe) as i16, 0, self.fondo, s);
        }
        _ = self.c.flush();
    }
    pub fn tocchi(&mut self) -> Vec<Tocco> {
        let mut v = Vec::new();
        while let Ok(Some(e)) = self.c.poll_for_event() {
            let at = |x: i16, y: i16| (x as i32, y as i32);
            match e {
                Event::MotionNotify(e) => {
                    let (x, y) = at(e.event_x, e.event_y);
                    v.push(Tocco::Passa(x, y));
                }
                Event::ButtonPress(e) => match e.detail {
                    1 => {
                        let (x, y) = at(e.event_x, e.event_y);
                        v.push(Tocco::Giu(x, y));
                    }
                    4 => v.push(Tocco::Rotella(-1)),
                    5 => v.push(Tocco::Rotella(1)),
                    _ => {}
                },
                Event::ButtonRelease(e) if e.detail == 1 => v.push(Tocco::Su),
                Event::LeaveNotify(_) => v.push(Tocco::Via),
                Event::Expose(_) => self.scoperto = true,
                _ => {}
            }
        }
        v
    }
}

impl Drop for Vetro {
    fn drop(&mut self) {
        _ = self.c.destroy_window(self.w);
        _ = self.c.flush();
    }
}
