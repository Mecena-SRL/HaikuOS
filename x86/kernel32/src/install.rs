//! «Installa HaikuOS» sul PC a 32 bit: la stessa procedura guidata (`haiku_disks::wizard`) e la stessa
//! installazione del 64 bit, sui dischi IDE. Si apre all'avvio dalla chiavetta live; Esc prova senza installare.
use crate::{disco, idt, outb, serial, Fb};
use alloc::collections::BTreeSet;
use alloc::vec;
use core::arch::asm;
use haiku_desk::input::{Event, Key, Ps2};
use haiku_disks::app::{Bus, Disk, DiskInfo};
use haiku_disks::layout::Screen;
use haiku_disks::wizard::{self, Act, Cmd, Step, Wizard};
use haiku_gui::engine_canvas::EngineCanvas;

/// Ciò che il loader ha lasciato in memoria per l'installer.
pub struct Live {
    tar: &'static [u8],
    pak: &'static [u8],
    fw: Option<&'static [u8]>,
    uc: Option<&'static [u8]>,
}

impl Live {
    /// `None` se non si è partiti dalla chiavetta live.
    ///
    /// # Safety
    /// Prima del paging: legge la pagina 0 (info del loader) e prende le zone che indica.
    pub unsafe fn read() -> Option<Live> {
        let rd = |a: usize| core::ptr::read_volatile(a as *const u32) as usize;
        let zone = |at: usize, len: usize| core::slice::from_raw_parts(at as *const u8, len);
        let module = |info: usize, magic: &[u8; 4]| (rd(info) == u32::from_le_bytes(*magic) as usize && rd(info + 8) > 0).then(|| zone(rd(info + 4), rd(info + 8)));
        Some(Live {
            tar: module(0x680, b"INST")?,
            // Pacco, lunghezza, 'PAKT': come stava in coda a kernel.bin.
            pak: if rd(0x6C4) == 0 { &[] } else { zone(rd(0x6C0), rd(0x6C4) + 8) },
            fw: module(0x630, b"NVFW"),
            uc: module(0x6A0, b"UCOD"),
        })
    }
}

fn disks() -> alloc::vec::Vec<Disk> {
    disco::disks()
        .into_iter()
        .map(|(name, dev)| Disk::new(DiskInfo { bus: if name.starts_with("sata") { Bus::Sata } else { Bus::Ide }, model: name }, dev, BTreeSet::new()))
        .collect()
}

pub fn run(fb: &Fb, dec: &mut Ps2, live: &Live) {
    // La procedura si disegna in piccolo e si ingrandisce di un numero intero.
    let s = (fb.w / 640).max(1);
    let screen = Screen { w: (fb.w / s) as i32, h: (fb.h / s) as i32 };
    let mut px = vec![0u32; screen.w as usize * screen.h as usize];
    let mut w = Wizard::new(disks());
    let (mut mx, mut my, mut left, mut dirty) = (screen.w / 2, screen.h / 2, false, true);
    serial("[ok] installazione: pronta\r\n");
    loop {
        let mut cmd = None;
        crate::desk::ps2(dec, |e| {
            let act = match e {
                Event::Key(k, _) => match (k, &w.step) {
                    (Key::Enter, _) => Some(Act::Next),
                    (Key::Esc, _) => Some(Act::Back),
                    (Key::Tab, _) => Some(Act::Tab),
                    (Key::Backspace, _) => Some(Act::Erase),
                    (Key::Char(c), Step::User) => Some(Act::Char(c)),
                    (Key::Up | Key::Down, Step::Disk) => {
                        // Prossimo disco utilizzabile, in giro.
                        let (n, up) = (w.disks.len(), k == Key::Up);
                        let start = w.sel.unwrap_or(if up { 0 } else { n.wrapping_sub(1) });
                        (1..=n).map(|i| if up { (start + n - i) % n } else { (start + i) % n }).find(|&i| wizard::refuse(&w.disks[i]).is_none()).map(Act::Pick)
                    }
                    (Key::Up | Key::Down, Step::Layout) => {
                        let n = wizard::MODES.len();
                        Some(Act::Layout((w.lay.unwrap_or(0) + if k == Key::Up { n - 1 } else { 1 }) % n))
                    }
                    (Key::Left | Key::Right, Step::Confirm) => Some(Act::Take(if k == Key::Left { -1 } else { 1 })),
                    _ => None,
                },
                Event::Motion(dx, dy) => {
                    mx = (mx + dx).clamp(0, screen.w - 1);
                    my = (my + dy).clamp(0, screen.h - 1);
                    None
                }
                Event::Button { left: now, .. } => {
                    let click = now && !core::mem::replace(&mut left, now);
                    left = now;
                    if click { wizard::hit(&w, screen, mx, my) } else { None }
                }
                _ => None,
            };
            cmd = act.and_then(|a| w.handle(a)).or(cmd.take());
            dirty = true;
        });
        match cmd {
            Some(Cmd::Quit) => return,
            // Riavvio dal controllore della tastiera.
            Some(Cmd::Reboot) => outb(0x64, 0xFE),
            Some(Cmd::Install(i, mode, user, take)) => {
                paint(fb, s, &mut px, screen, &w, mx, my);
                let tar = web::inflate::gzip_decompress(live.tar, 96 << 20).unwrap_or_default();
                let dev = w.disks[i].dev.clone();
                let (y, mo, d, h, mi, sec) = crate::rtc::datetime();
                let mut seed = [y as u8, mo as u8, d as u8, h as u8, mi as u8, sec as u8, 0, 0, 0, 0, 0, 0, 0, 0];
                // SAFETY: il contatore dei cicli c'è su ogni CPU con SSE2.
                seed[6..].copy_from_slice(&unsafe { core::arch::x86::_rdtsc() }.to_le_bytes());
                let mut step = |k: u8| {
                    w.step = Step::Work(k);
                    paint(fb, s, &mut px, screen, &w, mx, my);
                };
                let r = haiku_disks::install::install_live(&dev, &tar, live.pak, live.fw, live.uc, &seed, mode, &user, take, &mut step);
                serial(match &r {
                    Ok(()) => "[ok] installazione: fatto\r\n",
                    Err(e) => {
                        serial("[errore] installazione: ");
                        serial(e);
                        "\r\n"
                    }
                });
                w.step = r.map_or_else(Step::Failed, |_| Step::Done);
                dirty = true;
            }
            None => {}
        }
        if core::mem::take(&mut dirty) {
            paint(fb, s, &mut px, screen, &w, mx, my);
        }
        let t = idt::ticks();
        while idt::ticks() == t {
            unsafe { asm!("hlt") };
        }
    }
}

fn paint(fb: &Fb, s: usize, px: &mut [u32], screen: Screen, w: &Wizard, mx: i32, my: i32) {
    let (lw, lh) = (screen.w as usize, screen.h as usize);
    let mut c = EngineCanvas { frame: haiku_engine::Frame { w: lw, h: lh, px } };
    wizard::draw(&mut c, w, screen);
    haiku_gui::render::pointer(&mut c, mx, my);
    for y in 0..lh * s {
        for x in 0..lw * s {
            // SAFETY: dentro lo schermo (lw·s ≤ w, lh·s ≤ h).
            unsafe { fb.base.add(y * fb.pitch + x).write_volatile(c.frame.px[y / s * lw + x / s]) };
        }
    }
}
