//! La finestra «Macchina virtuale» (docs/macchina-virtuale.md): mostra lo schermo di un altro sistema avviato
//! da un'immagine ISO e gli passa la tastiera. La macchina la fa girare il kernel (`x86/kernel/src/hv.rs`).
use alloc::{collections::VecDeque, string::String, vec::Vec};

use crate::app::{App, AppKind, Ctx, Cursor, MenuItem};
use crate::fs::{Fs, Id, Kind};
use crate::geom::Rect;
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};

/// `haiku_vm::abi::TOPO`.
const TOPO: u64 = 0x200;
/// L'immagine da avviare.
pub enum Immagine<'a> {
    /// Già in memoria: il kernel se la copia.
    Byte(&'a [u8]),
    Tratti(Tratti),
}

/// Un file che resta sul disco: si legge con `leggi(h, da, buffer)`.
pub struct Tratti {
    pub h: u64,
    pub len: u64,
    pub leggi: fn(u64, u64, &mut [u8]) -> Result<(), &'static str>,
}

const W: usize = 1024;
const H: usize = 768;

pub struct Ganci {
    /// Accende una macchina che parte dall'immagine.
    pub apri: fn(Immagine) -> Result<(), &'static str>,
    /// La fa girare un po', con un codice di tastiera da consegnare; falso se si è spenta.
    pub giro: fn(Option<u64>) -> bool,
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
    /// Tasti e passi del mouse da dare all'ospite, uno per giro (`Concessione::tasto`).
    tasti: VecDeque<u64>,
    /// Dove sta lo schermo dell'ospite, e il puntatore l'ultima volta (in pixel dell'ospite).
    area: Rect,
    punta: Option<(i32, i32)>,
    pulsanti: u8,
    detto: &'static str,
}

impl Macchina {
    pub fn new(file: Option<Id>) -> Self {
        Self { file, foto: None, tasti: VecDeque::new(), area: Rect::default(), punta: None, pulsanti: 0, detto: "Apri un'immagine ISO da File" }
    }

    fn accendi(&mut self, fs: &Fs) {
        let Some((g, f)) = ganci().zip(self.file.take()) else { return };
        let Some(n) = fs.get(f) else { return };
        let iso = match (fs.tratti(f), &n.kind) {
            (Some((h, leggi)), _) => Immagine::Tratti(Tratti { h, len: n.size, leggi }),
            (None, Kind::Office(b)) => Immagine::Byte(b),
            _ => return,
        };
        match (g.apri)(iso) {
            Ok(()) => self.foto = Some(Bitmap::new(W as i32, H as i32, 0xFF00_0000)),
            Err(e) => self.detto = e,
        }
    }
}

impl Macchina {
    /// Il mouse dell'ospite è relativo (PS/2): gli si manda di quanto si è mosso il puntatore sullo schermo.
    fn muovi(&mut self, x: i32, y: i32) {
        let r = self.area;
        if self.foto.is_none() || r.w < 1 || r.h < 1 {
            return;
        }
        let ora = ((x - r.x) * W as i32 / r.w, (y - r.y) * H as i32 / r.h);
        let (mut dx, mut dy) = self.punta.replace(ora).map_or((0, 0), |p| (ora.0 - p.0, ora.1 - p.1));
        while (dx, dy) != (0, 0) && self.tasti.len() < 32 {
            let passo = (dx.clamp(-127, 127), dy.clamp(-127, 127));
            self.manda(passo.0 as i8, passo.1 as i8);
            (dx, dy) = (dx - passo.0, dy - passo.1);
        }
    }

    fn manda(&mut self, dx: i8, dy: i8) {
        self.tasti.push_back(TOPO | u64::from(self.pulsanti) | u64::from(dx as u8) << 16 | u64::from(dy as u8) << 24);
    }

    /// Preme (`giu`) o lascia un pulsante.
    fn pulsante(&mut self, quale: u8, giu: bool) {
        self.pulsanti = self.pulsanti & !quale | if giu { quale } else { 0 };
        self.manda(0, 0);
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
        self.tasti.extend(mods.iter().map(|&b| u64::from(b)));
        for giu in [0, 0x80] {
            if c > 0xFF {
                self.tasti.push_back(0xE0);
            }
            self.tasti.push_back(u64::from(c as u8 | giu));
        }
        self.tasti.extend(mods.iter().map(|&b| u64::from(b | 0x80)));
        true
    }

    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        self.muovi(x, y);
        self.pulsante(1, true);
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.muovi(x, y);
    }

    fn up(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        self.muovi(x, y);
        self.pulsante(1, false);
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.muovi(x, y);
        Cursor::Arrow
    }

    /// Il tasto destro va all'ospite: nessun menu della scrivania.
    fn context(&mut self, _cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        self.foto.as_ref()?;
        self.muovi(x, y);
        self.pulsante(2, true);
        self.pulsante(2, false);
        Some(Vec::new())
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
        self.area = r;
        p.fill(r, 0xFF00_0000);
        match &self.foto {
            Some(f) => p.image(f, r, 0),
            None => _ = p.text(r.x + 16, r.y + 24, 14, self.detto, 0xFFFF_FFFF),
        }
    }
}
