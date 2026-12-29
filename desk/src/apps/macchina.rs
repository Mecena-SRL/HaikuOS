//! La finestra «Macchina virtuale» (docs/macchina-virtuale.md): mostra lo schermo di un altro sistema avviato
//! da un'immagine ISO e gli passa la tastiera. La macchina la fa girare il kernel (`x86/kernel/src/hv.rs`).
use alloc::{collections::VecDeque, string::String, vec::Vec};

use crate::app::{App, AppKind, Ctx};
use crate::fs::{Fs, Id, Kind};
use crate::geom::Rect;
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};

const W: usize = 1024;
const H: usize = 768;

pub struct Ganci {
    /// Accende una macchina che parte dall'immagine.
    pub apri: fn(&[u8]) -> Result<(), &'static str>,
    /// La fa girare un po', con un codice di tastiera da consegnare; falso se si è spenta.
    pub giro: fn(Option<u8>) -> bool,
    /// Copia il suo schermo; vero se è cambiato.
    pub schermo: fn(&mut [u32]) -> bool,
    pub chiudi: fn(),
}

static mut GANCI: Option<&Ganci> = None;

pub fn set_ganci(g: &'static Ganci) {
    // SAFETY: scritto una volta all'avvio, prima della scrivania.
    unsafe { *core::ptr::addr_of_mut!(GANCI) = Some(g) };
}

fn ganci() -> Option<&'static Ganci> {
    // SAFETY: come sopra.
    unsafe { *core::ptr::addr_of!(GANCI) }
}

/// Vero se il kernel sa fare macchine virtuali (sull'host no).
pub fn pronta() -> bool {
    ganci().is_some()
}

pub struct Macchina {
    file: Option<Id>,
    /// Lo schermo dell'ospite, da quando la macchina è accesa.
    foto: Option<Bitmap>,
    tasti: VecDeque<u8>,
    detto: &'static str,
}

impl Macchina {
    pub fn new(file: Option<Id>) -> Self {
        Self { file, foto: None, tasti: VecDeque::new(), detto: "Apri un'immagine ISO da File" }
    }

    fn accendi(&mut self, fs: &Fs) {
        let Some((g, f)) = ganci().zip(self.file.take()) else { return };
        let Some(Kind::Office(b)) = fs.get(f).map(|n| &n.kind) else { return };
        match (g.apri)(b) {
            Ok(()) => self.foto = Some(Bitmap::new(W as i32, H as i32, 0xFF00_0000)),
            Err(e) => self.detto = e,
        }
    }
}

impl Drop for Macchina {
    fn drop(&mut self) {
        if let Some(g) = ganci().filter(|_| self.foto.is_some()) {
            (g.chiudi)();
        }
    }
}

/// Codice di tastiera (insieme 1, disposizione americana: quella di un Linux appena avviato), e se vuole Maiusc.
pub fn codice(k: Key) -> Option<(u16, bool)> {
    const FILE: [(&str, &str, u16); 4] = [("1234567890-=", "!@#$%^&*()_+", 0x02), ("qwertyuiop[]", "QWERTYUIOP{}", 0x10), ("asdfghjkl;'`", "ASDFGHJKL:\"~", 0x1E), ("\\zxcvbnm,./", "|ZXCVBNM<>?", 0x2B)];
    let esteso = |c: u16| Some((0xE000 | c, false));
    let solo = |c: u16| Some((c, false));
    match k {
        Key::Char(' ') => solo(0x39),
        Key::Char(c) => FILE.iter().find_map(|&(giu, su, da)| giu.find(c).map(|i| (da + i as u16, false)).or_else(|| su.find(c).map(|i| (da + i as u16, true)))),
        Key::Enter => solo(0x1C),
        Key::Esc => solo(0x01),
        Key::Tab => solo(0x0F),
        Key::Backspace => solo(0x0E),
        Key::F(n @ 1..=10) => solo(0x3A + u16::from(n)),
        Key::Up => esteso(0x48),
        Key::Down => esteso(0x50),
        Key::Left => esteso(0x4B),
        Key::Right => esteso(0x4D),
        Key::Home => esteso(0x47),
        Key::End => esteso(0x4F),
        Key::PgUp => esteso(0x49),
        Key::PgDn => esteso(0x51),
        Key::Delete => esteso(0x53),
        _ => None,
    }
}

impl App for Macchina {
    fn kind(&self) -> AppKind {
        AppKind::Macchina
    }
    fn title(&self, _fs: &Fs) -> String {
        "Macchina virtuale".into()
    }
    fn size(&self) -> (i32, i32) {
        (W as i32 * 3 / 4, H as i32 * 3 / 4)
    }

    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let Some((c, su)) = codice(k).filter(|_| self.foto.is_some()) else { return false };
        // Giù e su di seguito, coi modificatori intorno.
        let mods: Vec<u8> = [(su || m.shift, 0x2A), (m.ctrl, 0x1D), (m.alt, 0x38)].iter().filter(|x| x.0).map(|x| x.1).collect();
        self.tasti.extend(&mods);
        for giu in [0, 0x80] {
            if c > 0xFF {
                self.tasti.push_back(0xE0);
            }
            self.tasti.push_back(c as u8 | giu);
        }
        self.tasti.extend(mods.iter().map(|b| b | 0x80));
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        self.accendi(cx.fs);
        let (Some(g), Some(foto)) = (ganci(), self.foto.as_mut()) else { return false };
        if !(g.giro)(self.tasti.pop_front()) {
            self.foto = None;
            self.detto = "La macchina si è spenta";
            return true;
        }
        (g.schermo)(&mut foto.px)
    }

    fn draw(&mut self, _cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        p.fill(r, 0xFF00_0000);
        match &self.foto {
            Some(f) => p.image(f, r, 0),
            None => _ = p.text(r.x + 16, r.y + 24, 14, self.detto, 0xFFFF_FFFF),
        }
    }
}
