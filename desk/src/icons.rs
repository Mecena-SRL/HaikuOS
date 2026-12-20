//! Icone: app a colori (quadrato arrotondato con gradiente) e simboli lineari a tratto sottile
//! (q085). Disegnate a vettori una volta per dimensione e tenute in cache.
use crate::geom::*;
use crate::paint::{Bitmap, Painter};
use crate::raster::{Mask, Seg};
use alloc::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum AppIcon {
    Files,
    Photos,
    Music,
    Terminal,
    Settings,
    Calculator,
    Editor,
    Launchpad,
    Trash,
    TrashFull,
    Preview,
    Browser,
    Clock,
    Chess,
    /// Haiku Studio: croce direzionale e pulsanti su carta.
    Studio,
    Logo,
    Video,
    /// Telefono (cornetta su verde).
    Phone,
    /// Messaggi (bolla su blu).
    Messages,
    /// Rubrica (persona su viola).
    Contacts,
    /// Password (chiave su ambra).
    Key,
    // Tipi di file
    Folder,
    Doc,
    Image,
    Audio,
    Movie,
    Text,
    Code,
    Archive,
    Disk,
    Sheet,
    Slides,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Sym {
    Back,
    Forward,
    Up,
    Down,
    Grid,
    List,
    Columns,
    Gallery,
    Search,
    Plus,
    Minus,
    Close,
    Play,
    Pause,
    Next,
    Prev,
    Shuffle,
    Repeat,
    Volume,
    Wifi,
    Bluetooth,
    Battery,
    Moon,
    Sun,
    Control,
    Heart,
    HeartFull,
    Info,
    Rotate,
    Trash,
    Home,
    Desktop,
    Doc,
    Download,
    Photo,
    Music,
    Film,
    Clock,
    Disk,
    Tag,
    Folder,
    Share,
    Split,
    Tabs,
    Check,
    Chevron,
    ChevronDown,
    Bell,
    Airplane,
    Display,
    Keyboard,
    User,
    Brush,
    Dock,
    Window,
    Spaces,
    Lock,
    Power,
    Star,
    Slideshow,
    Crop,
    Sliders,
    Fullscreen,
    Eye,
    Cut,
    Copy,
    Paste,
    Rename,
    Undo,
    Redo,
    // Telefono (docs/telefono.md §7): cornetta, riaggancia, microfono spento, tastierino, scudo,
    // registra, segreteria, cancella (⌫), vieta, fumetto, chiamata ricevuta e fatta.
    Call,
    Hangup,
    MicOff,
    Dialpad,
    Shield,
    Rec,
    Voicemail,
    Erase,
    Block,
    Bubble,
    CallIn,
    CallOut,
    Mail,
}

pub struct Icons {
    apps: BTreeMap<(AppIcon, i32), Bitmap>,
    syms: BTreeMap<(Sym, i32), Mask>,
}

impl Default for Icons {
    fn default() -> Self {
        Self::new()
    }
}

impl Icons {
    pub fn new() -> Icons {
        Icons { apps: BTreeMap::new(), syms: BTreeMap::new() }
    }

    pub fn app(&mut self, ic: AppIcon, px: i32) -> &Bitmap {
        let px = px.clamp(8, 1024);
        self.apps.entry((ic, px)).or_insert_with(|| render_app(ic, px))
    }

    pub fn sym(&mut self, s: Sym, px: i32) -> &Mask {
        let px = px.clamp(6, 256);
        self.syms.entry((s, px)).or_insert_with(|| render_sym(s, px))
    }

    pub fn trim(&mut self) {
        if self.apps.len() > 400 {
            self.apps.clear();
        }
        if self.syms.len() > 800 {
            self.syms.clear();
        }
    }
}

/// Disegna un'icona di app nel riquadro `r` del pittore (via cache).
pub fn draw_app(p: &mut Painter, icons: &mut Icons, ic: AppIcon, r: Rect) {
    let d = p.dev(r);
    let bmp = icons.app(ic, d.w.max(d.h));
    p.image(bmp, r, 0);
}

/// Disegna un simbolo nel riquadro `r` con il colore `c`.
/// I segni nel terminale, nell'ordine di `Sym`: lettere che hanno i caratteri a spaziatura fissa
/// più comuni (JetBrains Mono, DejaVu Sans Mono).
const GLIFI: &str = "←→↑↓⊞≡◫◩/+−×▶‖»«↔↩◂≋β▌●○⊟◇◆i↪⊠⌂▫¶⇓◪♯▷◶◉#▪↗◧⊓✓›▾!⇑□⌨@~▁⊡⋯*⍉⍟▹┌┆↕◎✕⊏⊐⌶↩↪☎⊗ø⠿◈●∞⌫⊘▭↙↗";

pub fn draw_sym(p: &mut Painter, icons: &mut Icons, s: Sym, r: Rect, c: Color) {
    if p.cell(r, GLIFI.chars().nth(s as usize).unwrap_or('·'), c) {
        return;
    }
    let d = p.dev(r);
    let px = d.w.min(d.h);
    let m = icons.sym(s, px);
    let x = d.x + (d.w - px) / 2;
    let y = d.y + (d.h - px) / 2;
    p.mask_dev(m, x, y, c);
}

/// Quadrato arrotondato di base con gradiente e lieve bordo luminoso.
fn plate(p: &mut Painter, n: i32, c0: u32, c1: u32) -> Rect {
    let m = n * 8 / 100;
    let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
    p.shadow(r, r.w * 23 / 100, (n / 24).max(1), n / 48, rgba(0, 70));
    p.rrect_grad(r, r.w * 23 / 100, rgb(c0), rgb(c1));
    p.stroke(r, r.w * 23 / 100, 1, rgba(0xFFFFFF, 50));
    r
}

/// Tracciato in coordinate 0..100 dentro `r`.
fn shape(p: &mut Painter, r: Rect, segs: &[Seg], c: Color) {
    p.path(r, 100.0, segs, c);
}

fn rr(p: &mut Painter, r: Rect, x: i32, y: i32, w: i32, h: i32, rad: i32, c: Color) {
    let k = |v: i32| v * r.w / 100;
    p.rrect(Rect::new(r.x + k(x), r.y + k(y), k(w).max(1), k(h).max(1)), k(rad), c);
}

fn circ(p: &mut Painter, r: Rect, cx: i32, cy: i32, rad: i32, c: Color) {
    let k = |v: i32| v * r.w / 100;
    p.circle(r.x + k(cx), r.y + k(cy), k(rad).max(1), c);
}

fn ln(p: &mut Painter, r: Rect, x0: i32, y0: i32, x1: i32, y1: i32, w: i32, c: Color) {
    let k = |v: i32| v as f32 * r.w as f32 / 100.0;
    p.line_dev(r.x as f32 + k(x0), r.y as f32 + k(y0), r.x as f32 + k(x1), r.y as f32 + k(y1), k(w).max(1.0), c);
}

/// Logo di HaikuOS: tre righe 5-7-5 allineate a sinistra come i versi di un haiku e un sigillo
/// rosso (il sole, il timbro dell'autore). Colori della palette storica del progetto.
pub fn draw_logo(p: &mut Painter, r: Rect, with_plate: bool) {
    if with_plate {
        p.rrect_grad(r, r.w * 23 / 100, rgb(0x1B2A4A), rgb(0x34507F));
        p.stroke(r, r.w * 23 / 100, 1, rgba(0xFFFFFF, 40));
    }
    let k = |v: i32| v * r.w / 100;
    let h = k(9).max(2);
    let cream = rgb(0xF4EFE6);
    let x0 = r.x + k(22);
    p.rrect(Rect::new(x0, r.y + k(34), k(5 * 6), h), h / 2, cream);
    p.rrect(Rect::new(x0, r.y + k(50), k(7 * 6 + 4), h), h / 2, cream);
    p.rrect(Rect::new(x0, r.y + k(66), k(5 * 6), h), h / 2, rgba(0xF2CC8F, 255));
    p.circle(r.x + k(70), r.y + k(36), k(10).max(2), rgb(0xE07A5F));
}

fn render_app(ic: AppIcon, n: i32) -> Bitmap {
    let mut b = Bitmap::new(n, n, 0);
    {
        let mut p = Painter::new(&mut b.px, n, n, n as usize, 256, None);
        p.alpha_dst = true;
        let white = rgb(0xFFFFFF);
        match ic {
            AppIcon::Logo => {
                let m = n * 8 / 100;
                let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                p.shadow(r, r.w * 23 / 100, (n / 24).max(1), n / 48, rgba(0, 70));
                draw_logo(&mut p, r, true);
            }
            AppIcon::Files => {
                let r = plate(&mut p, n, 0x6CC4FF, 0x1F6FE5);
                rr(&mut p, r, 18, 26, 30, 14, 4, rgba(0xD8EEFF, 255));
                rr(&mut p, r, 18, 32, 64, 44, 6, rgb(0xEAF6FF));
                rr(&mut p, r, 18, 40, 64, 36, 6, white);
                ln(&mut p, r, 30, 58, 70, 58, 4, rgba(0x1F6FE5, 120));
            }
            AppIcon::Photos => {
                let r = plate(&mut p, n, 0xFFB25B, 0xF0457A);
                rr(&mut p, r, 20, 24, 60, 52, 6, white);
                rr(&mut p, r, 25, 29, 50, 36, 3, rgb(0x7CC6F2));
                shape(&mut p, r, &[Seg::M(25.0, 65.0), Seg::L(42.0, 42.0), Seg::L(52.0, 54.0), Seg::L(60.0, 46.0), Seg::L(75.0, 65.0), Seg::Z], rgb(0x2F8F5B));
                circ(&mut p, r, 64, 37, 5, rgb(0xFFD23F));
            }
            AppIcon::Music => {
                let r = plate(&mut p, n, 0xFF6482, 0xD9234F);
                circ(&mut p, r, 36, 68, 9, white);
                circ(&mut p, r, 64, 62, 9, white);
                rr(&mut p, r, 41, 26, 5, 43, 2, white);
                rr(&mut p, r, 69, 20, 5, 43, 2, white);
                shape(&mut p, r, &[Seg::M(41.0, 26.0), Seg::L(74.0, 20.0), Seg::L(74.0, 30.0), Seg::L(41.0, 36.0), Seg::Z], white);
            }
            AppIcon::Video => {
                let r = plate(&mut p, n, 0x6B6BFF, 0x3A2BCF);
                rr(&mut p, r, 18, 30, 46, 40, 7, white);
                shape(&mut p, r, &[Seg::M(66.0, 44.0), Seg::L(82.0, 33.0), Seg::L(82.0, 67.0), Seg::L(66.0, 56.0), Seg::Z], white);
            }
            AppIcon::Terminal => {
                let r = plate(&mut p, n, 0x3B3F46, 0x16181C);
                ln(&mut p, r, 26, 36, 42, 50, 6, rgb(0x5BF29B));
                ln(&mut p, r, 42, 50, 26, 64, 6, rgb(0x5BF29B));
                rr(&mut p, r, 48, 62, 26, 6, 3, rgb(0xE6E6E6));
            }
            AppIcon::Settings => {
                let r = plate(&mut p, n, 0xB7BCC6, 0x6D737F);
                let k = |v: i32| v * r.w / 100;
                let (cx, cy) = (r.x + k(50), r.y + k(50));
                for i in 0..8 {
                    let a = i * 128;
                    let (s, c) = (sin1024(a), cos1024(a));
                    let (x0, y0) = (cx + c * k(20) / 1024, cy + s * k(20) / 1024);
                    let (x1, y1) = (cx + c * k(33) / 1024, cy + s * k(33) / 1024);
                    p.line_dev(x0 as f32, y0 as f32, x1 as f32, y1 as f32, k(12) as f32, rgb(0x3B3F46));
                }
                p.circle(cx, cy, k(26), rgb(0x3B3F46));
                p.circle(cx, cy, k(12), rgb(0xD5D9E0));
            }
            AppIcon::Calculator => {
                let r = plate(&mut p, n, 0x4A4A4F, 0x1F1F22);
                rr(&mut p, r, 20, 18, 60, 16, 4, rgb(0x9FD3A8));
                for j in 0..3 {
                    for i in 0..4 {
                        let c = if i == 3 { rgb(0xD9813B) } else { rgb(0x7A7F8C) };
                        circ(&mut p, r, 26 + i * 16, 48 + j * 15, 6, c);
                    }
                }
            }
            AppIcon::Phone => {
                let r = plate(&mut p, n, 0x5BE38A, 0x1F9D55);
                shape(&mut p, r, &[Seg::M(28.0, 20.0), Seg::L(40.0, 20.0), Seg::L(46.0, 36.0), Seg::L(38.0, 42.0), Seg::L(44.0, 56.0), Seg::L(58.0, 70.0), Seg::L(64.0, 62.0), Seg::L(80.0, 70.0), Seg::L(80.0, 82.0), Seg::L(70.0, 88.0), Seg::L(48.0, 84.0), Seg::L(26.0, 62.0), Seg::L(20.0, 38.0), Seg::Z], white);
            }
            AppIcon::Messages => {
                let r = plate(&mut p, n, 0x5AA9FF, 0x1F6FE5);
                rr(&mut p, r, 18, 24, 64, 46, 14, white);
                shape(&mut p, r, &[Seg::M(30.0, 66.0), Seg::L(30.0, 82.0), Seg::L(48.0, 66.0), Seg::Z], white);
                circ(&mut p, r, 34, 47, 5, rgb(0x1F6FE5));
                circ(&mut p, r, 50, 47, 5, rgb(0x1F6FE5));
                circ(&mut p, r, 66, 47, 5, rgb(0x1F6FE5));
            }
            AppIcon::Key => {
                let r = plate(&mut p, n, 0xF5B83D, 0xC97C14);
                circ(&mut p, r, 36, 40, 17, white);
                circ(&mut p, r, 36, 40, 7, rgb(0xC97C14));
                ln(&mut p, r, 48, 52, 76, 80, 9, white);
                ln(&mut p, r, 64, 68, 72, 60, 7, white);
                ln(&mut p, r, 71, 75, 78, 68, 7, white);
            }
            AppIcon::Contacts => {
                let r = plate(&mut p, n, 0xB59CFF, 0x7A4BDB);
                circ(&mut p, r, 50, 38, 14, white);
                rr(&mut p, r, 26, 58, 48, 28, 14, white);
            }
            AppIcon::Editor => {
                let r = plate(&mut p, n, 0xFFFFFF, 0xE4E4E9);
                for i in 0..5 {
                    rr(&mut p, r, 22, 26 + i * 10, if i == 4 { 30 } else { 50 }, 4, 2, rgb(0xB0B0B8));
                }
                ln(&mut p, r, 60, 74, 82, 30, 8, rgb(0xFFB020));
                ln(&mut p, r, 58, 78, 61, 72, 6, rgb(0x3B3F46));
            }
            AppIcon::Sheet => {
                let r = plate(&mut p, n, 0x54B88F, 0x176C53);
                rr(&mut p, r, 19, 23, 62, 54, 6, white);
                rr(&mut p, r, 24, 28, 52, 10, 2, rgb(0xB7E5D4));
                for y in [45, 59, 72] { ln(&mut p, r, 24, y, 76, y, 2, rgb(0x357E65)); }
                for x in [41, 58] { ln(&mut p, r, x, 30, x, 72, 2, rgb(0x357E65)); }
            }
            AppIcon::Slides => {
                let r = plate(&mut p, n, 0x68A5FC, 0x2454BA);
                rr(&mut p, r, 17, 25, 66, 45, 5, white);
                rr(&mut p, r, 23, 31, 54, 31, 2, rgb(0xD6E8FF));
                shape(&mut p, r, &[Seg::M(45.0, 38.0), Seg::L(57.0, 46.0), Seg::L(45.0, 54.0), Seg::Z], rgb(0x2454BA));
                ln(&mut p, r, 50, 70, 50, 80, 4, white);
                ln(&mut p, r, 37, 80, 63, 80, 4, white);
            }
            AppIcon::Launchpad => {
                let r = plate(&mut p, n, 0x56606E, 0x22262E);
                let cols = [0xC8553D, 0xD9A441, 0x5E9B62, 0x3F5FA8, 0x8A6BB8, 0xD9813B, 0x4F9DB0, 0xC25A7C, 0x5E9B62];
                for (i, c) in cols.iter().enumerate() {
                    let (x, y) = ((i % 3) as i32, (i / 3) as i32);
                    rr(&mut p, r, 22 + x * 20, 22 + y * 20, 15, 15, 4, rgb(*c));
                }
            }
            AppIcon::Trash | AppIcon::TrashFull => {
                let m = n * 10 / 100;
                let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                rr(&mut p, r, 18, 16, 64, 8, 3, rgba(0xE9EBEF, 240));
                p.path(r, 100.0, &[Seg::M(22.0, 26.0), Seg::L(78.0, 26.0), Seg::L(72.0, 92.0), Seg::L(28.0, 92.0), Seg::Z], rgba(0xDDE1E7, 230));
                for i in 0..4 {
                    ln(&mut p, r, 34 + i * 10, 34, 35 + i * 9, 84, 2, rgba(0x8B9099, 200));
                }
                if ic == AppIcon::TrashFull {
                    circ(&mut p, r, 40, 24, 9, rgb(0xF4F4F4));
                    circ(&mut p, r, 56, 20, 10, rgb(0xFFFFFF));
                    circ(&mut p, r, 66, 25, 7, rgb(0xEDEDED));
                }
            }
            AppIcon::Preview => {
                let r = plate(&mut p, n, 0xE9F2FF, 0xBCD3F2);
                rr(&mut p, r, 30, 20, 50, 40, 4, rgb(0x7DA7D9));
                rr(&mut p, r, 20, 36, 54, 44, 4, white);
                rr(&mut p, r, 24, 40, 46, 30, 2, rgb(0x8ED0F5));
                shape(&mut p, r, &[Seg::M(24.0, 70.0), Seg::L(38.0, 50.0), Seg::L(48.0, 62.0), Seg::L(56.0, 54.0), Seg::L(70.0, 70.0), Seg::Z], rgb(0x3E9E5B));
            }
            AppIcon::Browser => {
                let r = plate(&mut p, n, 0x4F9DB0, 0x0A64D8);
                circ(&mut p, r, 50, 50, 30, white);
                circ(&mut p, r, 50, 50, 26, rgb(0xE8F4FF));
                shape(&mut p, r, &[Seg::M(50.0, 50.0), Seg::L(66.0, 32.0), Seg::L(56.0, 56.0), Seg::Z], rgb(0xC8553D));
                shape(&mut p, r, &[Seg::M(50.0, 50.0), Seg::L(34.0, 68.0), Seg::L(44.0, 44.0), Seg::Z], rgb(0x7A7F8C));
            }
            AppIcon::Clock => {
                let r = plate(&mut p, n, 0x22355A, 0x0F0F10);
                circ(&mut p, r, 50, 50, 32, white);
                for i in 0..12 {
                    let a = i * 1024 / 12;
                    let k = |v: i32| v * r.w / 100;
                    let (cx, cy) = (r.x + k(50), r.y + k(50));
                    let (x0, y0) = (cx + cos1024(a) * k(26) / 1024, cy + sin1024(a) * k(26) / 1024);
                    let (x1, y1) = (cx + cos1024(a) * k(29) / 1024, cy + sin1024(a) * k(29) / 1024);
                    p.line_dev(x0 as f32, y0 as f32, x1 as f32, y1 as f32, k(2).max(1) as f32, rgb(0x1A2D4F));
                }
                ln(&mut p, r, 50, 50, 50, 30, 4, rgb(0x1A2D4F));
                ln(&mut p, r, 50, 50, 64, 58, 4, rgb(0x1A2D4F));
                ln(&mut p, r, 50, 54, 50, 24, 1, rgb(0xD9813B));
                circ(&mut p, r, 50, 50, 3, rgb(0xD9813B));
            }
            AppIcon::Studio => {
                let r = plate(&mut p, n, 0x3E7BFA, 0x1E3F9A);
                // Controller: corpo, croce direzionale e due pulsanti.
                rr(&mut p, r, 14, 34, 72, 36, 18, white);
                rr(&mut p, r, 24, 48, 20, 8, 2, rgb(0x2A2F3A));
                rr(&mut p, r, 30, 42, 8, 20, 2, rgb(0x2A2F3A));
                circ(&mut p, r, 64, 46, 6, rgb(0xC8553D));
                circ(&mut p, r, 74, 56, 6, rgb(0x5E9B62));
            }
            AppIcon::Chess => {
                let r = plate(&mut p, n, 0xD9B38C, 0x9A6A3F);
                for j in 0..4 {
                    for i in 0..4 {
                        if (i + j) % 2 == 0 {
                            rr(&mut p, r, 18 + i * 16, 18 + j * 16, 16, 16, 0, rgba(0x5B3A1E, 120));
                        }
                    }
                }
                circ(&mut p, r, 50, 36, 9, white);
                shape(&mut p, r, &[Seg::M(40.0, 72.0), Seg::L(44.0, 46.0), Seg::L(56.0, 46.0), Seg::L(60.0, 72.0), Seg::Z], white);
                rr(&mut p, r, 34, 72, 32, 8, 3, white);
            }
            AppIcon::Folder => {
                let m = n * 6 / 100;
                let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                let (back, front) = (0xD9B26F, 0xEFCE8C); // cartellina di carta (sabbia, Carta e luce)
                rr(&mut p, r, 6, 16, 36, 14, 4, rgb(back));
                rr(&mut p, r, 6, 22, 88, 64, 6, rgb(back));
                p.rrect_grad(Rect::new(r.x + r.w * 6 / 100, r.y + r.w * 30 / 100, r.w * 88 / 100, r.w * 56 / 100), r.w * 6 / 100, rgb(front), rgb(back));
            }
            AppIcon::Doc | AppIcon::Text | AppIcon::Code | AppIcon::Image | AppIcon::Audio | AppIcon::Movie | AppIcon::Archive => {
                let m = n * 6 / 100;
                let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                p.shadow(Rect::new(r.x + r.w * 16 / 100, r.y + r.w * 6 / 100, r.w * 68 / 100, r.w * 88 / 100), 2, (n / 30).max(1), 1, rgba(0, 60));
                shape(&mut p, r, &[Seg::M(16.0, 6.0), Seg::L(64.0, 6.0), Seg::L(84.0, 26.0), Seg::L(84.0, 94.0), Seg::L(16.0, 94.0), Seg::Z], rgb(0xFBFBFD));
                shape(&mut p, r, &[Seg::M(64.0, 6.0), Seg::L(84.0, 26.0), Seg::L(64.0, 26.0), Seg::Z], rgb(0xD9DCE2));
                match ic {
                    AppIcon::Image => {
                        rr(&mut p, r, 24, 40, 52, 36, 3, rgb(0x8ED0F5));
                        shape(&mut p, r, &[Seg::M(24.0, 76.0), Seg::L(40.0, 54.0), Seg::L(52.0, 66.0), Seg::L(60.0, 58.0), Seg::L(76.0, 76.0), Seg::Z], rgb(0x3E9E5B));
                    }
                    AppIcon::Audio => {
                        circ(&mut p, r, 40, 70, 7, rgb(0xC25A7C));
                        rr(&mut p, r, 44, 40, 4, 31, 2, rgb(0xC25A7C));
                        ln(&mut p, r, 46, 41, 60, 48, 4, rgb(0xC25A7C));
                    }
                    AppIcon::Movie => {
                        rr(&mut p, r, 24, 42, 52, 34, 4, rgb(0x2B3E62));
                        shape(&mut p, r, &[Seg::M(44.0, 50.0), Seg::L(58.0, 59.0), Seg::L(44.0, 68.0), Seg::Z], white);
                    }
                    AppIcon::Code => {
                        ln(&mut p, r, 36, 50, 28, 60, 3, rgb(0x4B4E9A));
                        ln(&mut p, r, 28, 60, 36, 70, 3, rgb(0x4B4E9A));
                        ln(&mut p, r, 64, 50, 72, 60, 3, rgb(0x4B4E9A));
                        ln(&mut p, r, 72, 60, 64, 70, 3, rgb(0x4B4E9A));
                        ln(&mut p, r, 54, 46, 46, 74, 3, rgb(0x7A7F8C));
                    }
                    AppIcon::Archive => {
                        for i in 0..6 {
                            rr(&mut p, r, 46 + (i % 2) * 4, 30 + i * 8, 6, 6, 1, rgb(0x7A7F8C));
                        }
                    }
                    _ => {
                        for i in 0..6 {
                            rr(&mut p, r, 26, 38 + i * 8, if i == 5 { 28 } else { 48 }, 3, 1, rgb(0xB8BCC6));
                        }
                    }
                }
            }
            AppIcon::Disk => {
                let m = n * 10 / 100;
                let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                p.rrect_grad(Rect::new(r.x, r.y + r.w * 30 / 100, r.w, r.w * 44 / 100), r.w * 8 / 100, rgb(0xE5E7EB), rgb(0xA9AEB8));
                rr(&mut p, r, 8, 62, 84, 4, 1, rgba(0x000000, 40));
                circ(&mut p, r, 80, 52, 3, rgb(0x5E9B62));
            }
        }
    }
    b
}

fn render_sym(s: Sym, n: i32) -> Mask {
    let mut b = Bitmap::new(n, n, 0);
    {
        let mut p = Painter::new(&mut b.px, n, n, n as usize, 256, None);
        p.alpha_dst = true;
        let c = rgb(0xFFFFFF);
        let r = Rect::new(0, 0, n, n);
        let w = 8; // tratto in 1/100 del simbolo
        let l = |p: &mut Painter, x0: i32, y0: i32, x1: i32, y1: i32| ln(p, r, x0, y0, x1, y1, w, c);
        let ring = |p: &mut Painter, cx: i32, cy: i32, rad: i32| {
            let k = |v: i32| v * n / 100;
            p.stroke(Rect::new(k(cx - rad), k(cy - rad), k(rad * 2), k(rad * 2)), k(rad), (n * w / 100).max(1), c);
        };
        let rbox = |p: &mut Painter, x: i32, y: i32, ww: i32, hh: i32, rad: i32| {
            let k = |v: i32| v * n / 100;
            p.stroke(Rect::new(k(x), k(y), k(ww), k(hh)), k(rad), (n * w / 100).max(1), c);
        };
        match s {
            Sym::Back => {
                l(&mut p, 62, 18, 32, 50);
                l(&mut p, 32, 50, 62, 82);
            }
            Sym::Forward | Sym::Chevron => {
                l(&mut p, 38, 18, 68, 50);
                l(&mut p, 68, 50, 38, 82);
            }
            Sym::Up => {
                l(&mut p, 18, 62, 50, 32);
                l(&mut p, 50, 32, 82, 62);
            }
            Sym::Down | Sym::ChevronDown => {
                l(&mut p, 18, 38, 50, 68);
                l(&mut p, 50, 68, 82, 38);
            }
            Sym::Grid => {
                for (x, y) in [(14, 14), (56, 14), (14, 56), (56, 56)] {
                    rbox(&mut p, x, y, 30, 30, 6);
                }
            }
            Sym::List => {
                for y in [22, 50, 78] {
                    circ(&mut p, r, 16, y, 6, c);
                    l(&mut p, 32, y, 88, y);
                }
            }
            Sym::Columns => {
                rbox(&mut p, 10, 16, 80, 68, 8);
                l(&mut p, 37, 16, 37, 84);
                l(&mut p, 63, 16, 63, 84);
            }
            Sym::Gallery => {
                rbox(&mut p, 10, 12, 80, 52, 8);
                for x in [10, 38, 66] {
                    rr(&mut p, r, x, 74, 24, 14, 4, c);
                }
            }
            Sym::Search => {
                ring(&mut p, 42, 42, 26);
                l(&mut p, 62, 62, 86, 86);
            }
            Sym::Plus => {
                l(&mut p, 50, 16, 50, 84);
                l(&mut p, 16, 50, 84, 50);
            }
            Sym::Minus => l(&mut p, 16, 50, 84, 50),
            Sym::Close => {
                l(&mut p, 22, 22, 78, 78);
                l(&mut p, 78, 22, 22, 78);
            }
            Sym::Play => shape(&mut p, r, &[Seg::M(26.0, 14.0), Seg::L(86.0, 50.0), Seg::L(26.0, 86.0), Seg::Z], c),
            Sym::Pause => {
                rr(&mut p, r, 22, 14, 20, 72, 5, c);
                rr(&mut p, r, 58, 14, 20, 72, 5, c);
            }
            Sym::Next => {
                shape(&mut p, r, &[Seg::M(10.0, 22.0), Seg::L(48.0, 50.0), Seg::L(10.0, 78.0), Seg::Z], c);
                shape(&mut p, r, &[Seg::M(48.0, 22.0), Seg::L(86.0, 50.0), Seg::L(48.0, 78.0), Seg::Z], c);
            }
            Sym::Prev => {
                shape(&mut p, r, &[Seg::M(90.0, 22.0), Seg::L(52.0, 50.0), Seg::L(90.0, 78.0), Seg::Z], c);
                shape(&mut p, r, &[Seg::M(52.0, 22.0), Seg::L(14.0, 50.0), Seg::L(52.0, 78.0), Seg::Z], c);
            }
            Sym::Shuffle => {
                l(&mut p, 12, 28, 34, 28);
                l(&mut p, 34, 28, 66, 72);
                l(&mut p, 66, 72, 86, 72);
                l(&mut p, 12, 72, 34, 72);
                l(&mut p, 34, 72, 66, 28);
                l(&mut p, 66, 28, 86, 28);
                l(&mut p, 76, 18, 86, 28);
                l(&mut p, 76, 82, 86, 72);
            }
            Sym::Repeat => {
                rbox(&mut p, 12, 26, 76, 48, 20);
                shape(&mut p, r, &[Seg::M(56.0, 14.0), Seg::L(72.0, 26.0), Seg::L(56.0, 38.0), Seg::Z], c);
            }
            Sym::Volume => {
                shape(&mut p, r, &[Seg::M(10.0, 38.0), Seg::L(28.0, 38.0), Seg::L(50.0, 18.0), Seg::L(50.0, 82.0), Seg::L(28.0, 62.0), Seg::L(10.0, 62.0), Seg::Z], c);
                l(&mut p, 64, 36, 68, 50);
                l(&mut p, 68, 50, 64, 64);
                l(&mut p, 76, 24, 84, 50);
                l(&mut p, 84, 50, 76, 76);
            }
            Sym::Wifi => {
                circ(&mut p, r, 50, 78, 8, c);
                for (rad, y) in [(22, 76), (38, 78), (54, 80)] {
                    let k = |v: i32| v * n / 100;
                    let ww = (n * w / 100).max(1);
                    let old = p.clip_to(Rect::new(0, 0, n, k(y - 14)));
                    p.stroke(Rect::new(k(50 - rad), k(y - rad), k(rad * 2), k(rad * 2)), k(rad), ww, c);
                    p.restore(old);
                }
            }
            Sym::Bluetooth => {
                l(&mut p, 46, 10, 46, 90);
                l(&mut p, 46, 10, 72, 32);
                l(&mut p, 72, 32, 26, 70);
                l(&mut p, 46, 90, 72, 68);
                l(&mut p, 72, 68, 26, 30);
            }
            Sym::Battery => {
                rbox(&mut p, 6, 28, 78, 44, 10);
                rr(&mut p, r, 86, 42, 8, 16, 3, c);
                rr(&mut p, r, 14, 36, 50, 28, 4, c);
            }
            Sym::Moon => {
                shape(&mut p, r, &[Seg::M(58.0, 10.0), Seg::C(30.0, 18.0, 22.0, 62.0, 46.0, 80.0), Seg::C(62.0, 92.0, 82.0, 86.0, 90.0, 70.0), Seg::C(60.0, 74.0, 40.0, 40.0, 58.0, 10.0), Seg::Z], c);
            }
            Sym::Sun => {
                circ(&mut p, r, 50, 50, 18, c);
                for i in 0..8 {
                    let a = i * 128;
                    let (x0, y0) = (50 + cos1024(a) * 30 / 1024, 50 + sin1024(a) * 30 / 1024);
                    let (x1, y1) = (50 + cos1024(a) * 42 / 1024, 50 + sin1024(a) * 42 / 1024);
                    l(&mut p, x0, y0, x1, y1);
                }
            }
            Sym::Control => {
                rbox(&mut p, 10, 18, 80, 26, 13);
                circ(&mut p, r, 33, 31, 8, c);
                rbox(&mut p, 10, 56, 80, 26, 13);
                circ(&mut p, r, 67, 69, 8, c);
            }
            Sym::Heart | Sym::HeartFull => {
                let segs = [Seg::M(50.0, 86.0), Seg::C(8.0, 56.0, 8.0, 18.0, 32.0, 16.0), Seg::C(42.0, 15.0, 48.0, 22.0, 50.0, 28.0), Seg::C(52.0, 22.0, 58.0, 15.0, 68.0, 16.0), Seg::C(92.0, 18.0, 92.0, 56.0, 50.0, 86.0), Seg::Z];
                shape(&mut p, r, &segs, c);
                if s == Sym::Heart {
                    let inner = [Seg::M(50.0, 76.0), Seg::C(18.0, 54.0, 18.0, 26.0, 33.0, 25.0), Seg::C(42.0, 24.0, 48.0, 32.0, 50.0, 40.0), Seg::C(52.0, 32.0, 58.0, 24.0, 67.0, 25.0), Seg::C(82.0, 26.0, 82.0, 54.0, 50.0, 76.0), Seg::Z];
                    let mut m = Bitmap::new(n, n, 0);
                    {
                        let mut q = Painter::new(&mut m.px, n, n, n as usize, 256, None);
                        q.alpha_dst = true;
                        shape(&mut q, r, &inner, c);
                    }
                    for (d, s) in b_px_mut(&mut p).iter_mut().zip(m.px.iter()) {
                        let a = (*d >> 24).saturating_sub(*s >> 24);
                        *d = (a << 24) | (*d & 0xFF_FFFF);
                    }
                }
            }
            Sym::Info => {
                ring(&mut p, 50, 50, 40);
                circ(&mut p, r, 50, 30, 6, c);
                l(&mut p, 50, 44, 50, 74);
            }
            Sym::Rotate => {
                let k = |v: i32| v * n / 100;
                let old = p.clip_to(Rect::new(0, k(30), n, n));
                ring(&mut p, 50, 54, 32);
                p.restore(old);
                shape(&mut p, r, &[Seg::M(6.0, 40.0), Seg::L(36.0, 40.0), Seg::L(20.0, 62.0), Seg::Z], c);
            }
            Sym::Trash => {
                l(&mut p, 14, 24, 86, 24);
                l(&mut p, 38, 14, 62, 14);
                rbox(&mut p, 22, 24, 56, 64, 8);
                l(&mut p, 40, 40, 40, 72);
                l(&mut p, 60, 40, 60, 72);
            }
            Sym::Home => {
                l(&mut p, 10, 50, 50, 14);
                l(&mut p, 50, 14, 90, 50);
                rbox(&mut p, 22, 44, 56, 44, 6);
            }
            Sym::Desktop | Sym::Display => {
                rbox(&mut p, 8, 14, 84, 56, 8);
                l(&mut p, 50, 70, 50, 84);
                l(&mut p, 30, 86, 70, 86);
            }
            Sym::Doc => {
                rbox(&mut p, 20, 8, 60, 84, 8);
                l(&mut p, 34, 34, 66, 34);
                l(&mut p, 34, 52, 66, 52);
                l(&mut p, 34, 70, 54, 70);
            }
            Sym::Download => {
                ring(&mut p, 50, 50, 40);
                l(&mut p, 50, 26, 50, 70);
                l(&mut p, 32, 54, 50, 72);
                l(&mut p, 50, 72, 68, 54);
            }
            Sym::Photo => {
                rbox(&mut p, 8, 16, 84, 68, 10);
                shape(&mut p, r, &[Seg::M(16.0, 76.0), Seg::L(38.0, 46.0), Seg::L(54.0, 64.0), Seg::L(64.0, 54.0), Seg::L(84.0, 76.0), Seg::Z], c);
                circ(&mut p, r, 66, 36, 8, c);
            }
            Sym::Music => {
                circ(&mut p, r, 28, 74, 12, c);
                circ(&mut p, r, 74, 64, 12, c);
                l(&mut p, 38, 74, 38, 20);
                l(&mut p, 84, 64, 84, 12);
                l(&mut p, 38, 20, 84, 12);
            }
            Sym::Film => {
                rbox(&mut p, 10, 16, 80, 68, 8);
                l(&mut p, 30, 16, 30, 84);
                l(&mut p, 70, 16, 70, 84);
                l(&mut p, 10, 50, 90, 50);
            }
            Sym::Clock => {
                ring(&mut p, 50, 50, 40);
                l(&mut p, 50, 26, 50, 52);
                l(&mut p, 50, 52, 68, 62);
            }
            Sym::Disk => {
                rbox(&mut p, 8, 28, 84, 44, 10);
                circ(&mut p, r, 74, 50, 6, c);
            }
            Sym::Tag => {
                shape(&mut p, r, &[Seg::M(12.0, 12.0), Seg::L(52.0, 12.0), Seg::L(90.0, 50.0), Seg::L(50.0, 90.0), Seg::L(12.0, 52.0), Seg::Z], c);
            }
            Sym::Folder => {
                rbox(&mut p, 8, 24, 84, 60, 10);
                l(&mut p, 8, 36, 92, 36);
                l(&mut p, 14, 22, 40, 22);
            }
            Sym::Share => {
                rbox(&mut p, 18, 38, 64, 52, 8);
                l(&mut p, 50, 10, 50, 62);
                l(&mut p, 34, 26, 50, 10);
                l(&mut p, 50, 10, 66, 26);
            }
            Sym::Split => {
                rbox(&mut p, 8, 16, 84, 68, 8);
                l(&mut p, 50, 16, 50, 84);
            }
            Sym::Tabs => {
                rbox(&mut p, 8, 30, 84, 54, 8);
                rr(&mut p, r, 8, 16, 38, 22, 6, c);
            }
            Sym::Check => {
                l(&mut p, 16, 52, 40, 76);
                l(&mut p, 40, 76, 86, 24);
            }
            Sym::Bell => {
                shape(&mut p, r, &[Seg::M(50.0, 10.0), Seg::C(24.0, 12.0, 24.0, 40.0, 22.0, 62.0), Seg::L(12.0, 74.0), Seg::L(88.0, 74.0), Seg::L(78.0, 62.0), Seg::C(76.0, 40.0, 76.0, 12.0, 50.0, 10.0), Seg::Z], c);
                circ(&mut p, r, 50, 84, 8, c);
            }
            Sym::Airplane => {
                shape(&mut p, r, &[Seg::M(46.0, 8.0), Seg::L(54.0, 8.0), Seg::L(56.0, 40.0), Seg::L(92.0, 58.0), Seg::L(92.0, 66.0), Seg::L(56.0, 56.0), Seg::L(56.0, 78.0), Seg::L(66.0, 88.0), Seg::L(34.0, 88.0), Seg::L(44.0, 78.0), Seg::L(44.0, 56.0), Seg::L(8.0, 66.0), Seg::L(8.0, 58.0), Seg::L(44.0, 40.0), Seg::Z], c);
            }
            Sym::Keyboard => {
                rbox(&mut p, 6, 24, 88, 52, 8);
                for i in 0..4 {
                    rr(&mut p, r, 18 + i * 18, 38, 8, 8, 2, c);
                }
                l(&mut p, 30, 62, 70, 62);
            }
            Sym::User => {
                circ(&mut p, r, 50, 32, 18, c);
                shape(&mut p, r, &[Seg::M(14.0, 90.0), Seg::C(14.0, 58.0, 86.0, 58.0, 86.0, 90.0), Seg::Z], c);
            }
            Sym::Brush => {
                l(&mut p, 82, 12, 44, 60);
                shape(&mut p, r, &[Seg::M(42.0, 56.0), Seg::C(30.0, 54.0, 20.0, 66.0, 20.0, 86.0), Seg::C(40.0, 86.0, 52.0, 76.0, 48.0, 62.0), Seg::Z], c);
            }
            Sym::Dock => {
                rbox(&mut p, 8, 14, 84, 72, 8);
                rr(&mut p, r, 22, 66, 56, 10, 4, c);
            }
            Sym::Window => {
                rbox(&mut p, 8, 14, 84, 72, 8);
                l(&mut p, 8, 32, 92, 32);
                circ(&mut p, r, 20, 23, 4, c);
                circ(&mut p, r, 32, 23, 4, c);
            }
            Sym::Spaces => {
                rbox(&mut p, 4, 28, 40, 44, 6);
                rbox(&mut p, 56, 28, 40, 44, 6);
                l(&mut p, 46, 50, 54, 50);
            }
            Sym::Lock => {
                rr(&mut p, r, 18, 44, 64, 46, 8, c);
                let k = |v: i32| v * n / 100;
                let old = p.clip_to(Rect::new(0, 0, n, k(48)));
                ring(&mut p, 50, 40, 22);
                p.restore(old);
            }
            Sym::Power => {
                let k = |v: i32| v * n / 100;
                ring(&mut p, 50, 54, 34);
                p.alpha_dst = true;
                let _ = k;
                l(&mut p, 50, 8, 50, 50);
            }
            Sym::Star => {
                let mut segs = [Seg::Z; 11];
                for i in 0..10 {
                    let a = i * 1024 / 10 - 256;
                    let rad = if i % 2 == 0 { 44 } else { 18 };
                    let x = 50.0 + (cos1024(a) * rad) as f32 / 1024.0;
                    let y = 52.0 + (sin1024(a) * rad) as f32 / 1024.0;
                    segs[i as usize] = if i == 0 { Seg::M(x, y) } else { Seg::L(x, y) };
                }
                shape(&mut p, r, &segs, c);
            }
            Sym::Slideshow => {
                rbox(&mut p, 8, 16, 84, 60, 8);
                shape(&mut p, r, &[Seg::M(40.0, 32.0), Seg::L(62.0, 46.0), Seg::L(40.0, 60.0), Seg::Z], c);
                l(&mut p, 50, 76, 50, 90);
            }
            Sym::Crop => {
                l(&mut p, 26, 8, 26, 74);
                l(&mut p, 26, 74, 92, 74);
                l(&mut p, 8, 26, 74, 26);
                l(&mut p, 74, 26, 74, 92);
            }
            Sym::Sliders => {
                for (y, x) in [(24, 30), (50, 66), (76, 42)] {
                    l(&mut p, 10, y, 90, y);
                    circ(&mut p, r, x, y, 10, c);
                }
            }
            Sym::Fullscreen => {
                l(&mut p, 12, 12, 40, 12);
                l(&mut p, 12, 12, 12, 40);
                l(&mut p, 88, 88, 60, 88);
                l(&mut p, 88, 88, 88, 60);
                l(&mut p, 12, 12, 40, 40);
                l(&mut p, 88, 88, 60, 60);
            }
            Sym::Eye => {
                shape(&mut p, r, &[Seg::M(6.0, 50.0), Seg::C(30.0, 14.0, 70.0, 14.0, 94.0, 50.0), Seg::C(70.0, 86.0, 30.0, 86.0, 6.0, 50.0), Seg::Z], c);
            }
            // Fila dei verbi comuni nel menu di un oggetto: forbici, due fogli, appunti, campo col cursore.
            Sym::Cut => {
                ring(&mut p, 28, 74, 13);
                ring(&mut p, 72, 74, 13);
                l(&mut p, 36, 63, 72, 10);
                l(&mut p, 64, 63, 28, 10);
            }
            Sym::Copy => {
                rbox(&mut p, 34, 30, 54, 62, 8);
                l(&mut p, 14, 76, 14, 12);
                l(&mut p, 14, 12, 66, 12);
            }
            Sym::Paste => {
                rbox(&mut p, 16, 16, 68, 76, 8);
                rr(&mut p, r, 34, 6, 32, 18, 5, c);
            }
            Sym::Rename => {
                rbox(&mut p, 6, 32, 88, 36, 6);
                l(&mut p, 66, 14, 66, 86);
                l(&mut p, 56, 14, 76, 14);
                l(&mut p, 56, 86, 76, 86);
            }
            // Annulla e ripeti: freccia che torna indietro (o va avanti) su un mezzo giro.
            Sym::Undo | Sym::Redo => {
                let k = |v: i32| v * n / 100;
                let (f, x) = if s == Sym::Undo { (1, 0) } else { (-1, 100) };
                let old = p.clip_to(if f > 0 { Rect::new(k(58), 0, n, n) } else { Rect::new(0, 0, k(42), n) });
                ring(&mut p, x + f * 58, 56, 26);
                p.restore(old);
                l(&mut p, x + f * 30, 30, x + f * 58, 30);
                l(&mut p, x + f * 30, 82, x + f * 58, 82);
                let t = |v: i32| (x + f * v) as f32;
                shape(&mut p, r, &[Seg::M(t(8), 30.0), Seg::L(t(34), 12.0), Seg::L(t(34), 48.0), Seg::Z], c);
            }
            // Cornetta piena (la `CORNETTA` del manuale, da 16 a 100); riaggancia = girata di 135°.
            Sym::Call | Sym::Hangup => {
                let turn = s == Sym::Hangup;
                let t = |x: f32, y: f32| if turn { (50.0 - (x - 50.0) * 0.7071 - (y - 50.0) * 0.7071, 50.0 + (x - 50.0) * 0.7071 - (y - 50.0) * 0.7071) } else { (x, y) };
                let m = |x, y| { let (a, b) = t(x, y); Seg::M(a, b) };
                let ln_ = |x, y| { let (a, b) = t(x, y); Seg::L(a, b) };
                let q = |a, b, x, y| { let ((a, b), (x, y)) = (t(a, b), t(x, y)); Seg::Q(a, b, x, y) };
                let (c1, c2, e) = (t(42.5, 83.4), t(16.1, 57.5), t(11.9, 24.4));
                let segs = [m(28.75, 15.6), ln_(41.25, 35.0), ln_(33.75, 43.1), q(40.3, 59.7, 56.9, 66.25), ln_(65.0, 58.75), ln_(84.4, 71.25), ln_(84.4, 79.4), q(84.4, 87.5, 75.6, 87.5), Seg::C(c1.0, c1.1, c2.0, c2.1, e.0, e.1), q(11.9, 15.6, 20.0, 15.6), Seg::Z];
                shape(&mut p, r, &segs, c);
            }
            Sym::MicOff => {
                rbox(&mut p, 36, 8, 28, 50, 14);
                l(&mut p, 20, 44, 26, 62);
                l(&mut p, 26, 62, 50, 74);
                l(&mut p, 50, 74, 74, 62);
                l(&mut p, 74, 62, 80, 44);
                l(&mut p, 50, 74, 50, 92);
                l(&mut p, 14, 14, 86, 86);
            }
            Sym::Dialpad => {
                for i in 0..10 {
                    let (x, y) = if i < 9 { (26 + i % 3 * 24, 14 + i / 3 * 22) } else { (50, 80) };
                    circ(&mut p, r, x, y, 8, c);
                }
            }
            Sym::Shield => shape(&mut p, r, &[Seg::M(50.0, 8.0), Seg::L(86.0, 22.0), Seg::L(86.0, 46.0), Seg::C(86.0, 68.0, 70.0, 84.0, 50.0, 93.0), Seg::C(30.0, 84.0, 14.0, 68.0, 14.0, 46.0), Seg::L(14.0, 22.0), Seg::Z], c),
            Sym::Rec => circ(&mut p, r, 50, 50, 30, c),
            Sym::Voicemail => {
                ring(&mut p, 28, 52, 16);
                ring(&mut p, 72, 52, 16);
                l(&mut p, 28, 68, 72, 68);
            }
            Sym::Erase => {
                l(&mut p, 34, 20, 88, 20);
                l(&mut p, 88, 20, 88, 80);
                l(&mut p, 88, 80, 34, 80);
                l(&mut p, 34, 80, 8, 50);
                l(&mut p, 8, 50, 34, 20);
                l(&mut p, 46, 36, 74, 64);
                l(&mut p, 74, 36, 46, 64);
            }
            Sym::Block => {
                ring(&mut p, 50, 50, 36);
                l(&mut p, 25, 75, 75, 25);
            }
            Sym::Mail => {
                rbox(&mut p, 10, 22, 80, 56, 10);
                l(&mut p, 16, 30, 50, 56);
                l(&mut p, 84, 30, 50, 56);
            }
            Sym::Bubble => {
                rbox(&mut p, 10, 14, 80, 56, 12);
                shape(&mut p, r, &[Seg::M(24.0, 66.0), Seg::L(44.0, 66.0), Seg::L(24.0, 88.0), Seg::Z], c);
            }
            Sym::CallIn | Sym::CallOut => {
                let (a, b) = if s == Sym::CallIn { (78, 22) } else { (22, 78) };
                l(&mut p, a, b, 100 - a, 100 - b);
                l(&mut p, 100 - a, 100 - b, 100 - a, 50);
                l(&mut p, 100 - a, 100 - b, 50, 100 - b);
            }
        }
    }
    // Alfa → maschera.
    Mask { ox: 0, oy: 0, w: n, h: n, a: b.px.iter().map(|p| (p >> 24) as u8).collect() }
}

fn b_px_mut<'a, 'b>(p: &'a mut Painter<'b>) -> &'a mut [u32] {
    &mut *p.buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icone_telefono_messaggi_rubrica_disegnate() {
        let mut icons = Icons::new();
        for ic in [AppIcon::Phone, AppIcon::Messages, AppIcon::Contacts] {
            let b = icons.app(ic, 128);
            assert!(b.px.iter().any(|&p| p >> 24 != 0), "{ic:?} vuota");
        }
    }
}
