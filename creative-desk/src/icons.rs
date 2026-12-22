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
    /// Diapason: diapason e croma su arancio.
    Diapason,
    /// Moviola: ciak con stella su indaco.
    Moviola,
    /// Biblioteca: libro aperto con segnalibro su verde acqua.
    Biblioteca,
    /// Lumen: obiettivo col diaframma aperto sulla luce, su grafite.
    Lumen,
    /// Proiettore: lente col segno di riproduzione, su azzurro.
    Proiettore,
    // Tipi di file
    Folder,
    FolderSys,
    Doc,
    Image,
    Audio,
    Movie,
    Text,
    Code,
    Archive,
    Disk,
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
    Bookmark,
    // Kairos
    Memories,
    People,
    Pin,
    Import,
    EyeSlash,
    Albums,
    Gear,
    Cloud,
    Wand,
    Filters,
    Camera,
    Paw,
    Caption,
    Map,
    // Lumen
    Dropper,
    Undo,
    Redo,
    RotateCw,
    FlipH,
    FlipV,
    Stack,
    Swatch,
    Compare,
    // Diapason (studio musicale)
    Sidebar,
    Record,
    Metronome,
    Headphones,
    Knob,
    Piano,
    Drum,
    Guitar,
    Mic,
    Wave,
    Loop,
    Scissors,
    Mixer,
    Amp,
    Strings,
    Synth,
    // Moviola
    /// Tachimetro (velocità).
    Gauge,
    /// Tre cerchi sovrapposti (filtri).
    Circles,
    /// «T» dei titoli.
    TextT,
    /// Farfallino delle transizioni.
    Bowtie,
    /// Mano ferma (stabilizzazione).
    Steady,
    /// Ciak (progetti).
    Clapper,
    /// Biblioteca: libro aperto, pila di libri, finito, da leggere, evidenziatore, nota,
    /// segnalibro pieno.
    Book,
    Books,
    Done,
    Glasses,
    Pen,
    Note,
    BookmarkFull,
    // Musica
    Album,
    Playlist,
    RepeatOne,
    Lyrics,
    Queue,
    Eq,
    Speed,
    Captions,
    MiniPlayer,
    Back10,
    Fwd10,
    More,
    Convert,
    Genres,
    Score,
    /// Biblioteca: fumetti (nuvoletta), riviste, lettura ad alta voce.
    Comic,
    Magazine,
    Speak,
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
pub fn draw_sym(p: &mut Painter, icons: &mut Icons, s: Sym, r: Rect, c: Color) {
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
                        let c = if i == 3 { rgb(0xFF9F0A) } else { rgb(0x8E8E93) };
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
            AppIcon::Contacts => {
                let r = plate(&mut p, n, 0xB59CFF, 0x7A4BDB);
                circ(&mut p, r, 50, 38, 14, white);
                rr(&mut p, r, 26, 58, 48, 28, 14, white);
            }
            AppIcon::Diapason => {
                let r = plate(&mut p, n, 0xFFB85C, 0xE8590C);
                // Diapason: rebbi a U e gambo, onde a sinistra; a destra una croma.
                let u = [Seg::M(30.0, 16.0), Seg::L(37.0, 16.0), Seg::L(37.0, 50.0), Seg::Q(37.0, 55.0, 42.0, 55.0), Seg::Q(47.0, 55.0, 47.0, 50.0), Seg::L(47.0, 16.0), Seg::L(54.0, 16.0), Seg::L(54.0, 50.0), Seg::Q(54.0, 62.0, 42.0, 62.0), Seg::Q(30.0, 62.0, 30.0, 50.0), Seg::Z];
                shape(&mut p, r, &u, white);
                rr(&mut p, r, 39, 60, 6, 26, 3, white);
                ln(&mut p, r, 22, 20, 22, 34, 3, rgba(0xFFFFFF, 170));
                ln(&mut p, r, 16, 23, 16, 31, 3, rgba(0xFFFFFF, 110));
                circ(&mut p, r, 68, 70, 8, white);
                rr(&mut p, r, 71, 30, 5, 41, 2, white);
                shape(&mut p, r, &[Seg::M(76.0, 30.0), Seg::Q(78.0, 40.0, 87.0, 44.0), Seg::L(85.0, 50.0), Seg::Q(80.0, 45.0, 76.0, 42.0), Seg::Z], white);
            }
            AppIcon::Lumen => {
                let r = plate(&mut p, n, 0x3A3F4B, 0x101218);
                // Obiettivo visto di fronte: ghiera, sei lamelle del diaframma e la luce al centro.
                let pt = |rad: i32, a: i32| ((50 + cos1024(a) * rad / 1024) as f32, (50 + sin1024(a) * rad / 1024) as f32);
                circ(&mut p, r, 50, 50, 33, rgb(0xC9CED6));
                circ(&mut p, r, 50, 50, 28, rgb(0x15171C));
                for i in 0..6 {
                    let (a0, a1) = (i * 1024 / 6, (i + 1) * 1024 / 6);
                    let ([v0, v1], [o1, o0]) = ([pt(11, a0), pt(11, a1)], [pt(27, a1 + 60), pt(27, a0 + 60)]);
                    let c = if i % 2 == 0 { 0x4A505C } else { 0x3A3F4A };
                    shape(&mut p, r, &[Seg::M(v0.0, v0.1), Seg::L(v1.0, v1.1), Seg::L(o1.0, o1.1), Seg::L(o0.0, o0.1), Seg::Z], rgb(c));
                }
                let mut hex = [Seg::Z; 7];
                for (i, sg) in hex.iter_mut().take(6).enumerate() {
                    let (x, y) = pt(11, i as i32 * 1024 / 6);
                    *sg = if i == 0 { Seg::M(x, y) } else { Seg::L(x, y) };
                }
                shape(&mut p, r, &hex, rgb(0xFFD36B));
                circ(&mut p, r, 50, 50, 6, rgb(0xFFF6D8));
                circ(&mut p, r, 82, 18, 3, white);
                ln(&mut p, r, 82, 11, 82, 25, 1, white);
                ln(&mut p, r, 75, 18, 89, 18, 1, white);
            }
            AppIcon::Proiettore => {
                let r = plate(&mut p, n, 0x54C8FF, 0x1456C8);
                // Lente: anello bianco, vetro scuro e il segno di riproduzione; un riflesso in alto a destra.
                circ(&mut p, r, 50, 50, 36, white);
                circ(&mut p, r, 50, 50, 30, rgb(0x0B2A66));
                shape(&mut p, r, &[Seg::M(40.0, 33.0), Seg::L(70.0, 50.0), Seg::L(40.0, 67.0), Seg::Z], white);
                circ(&mut p, r, 70, 28, 4, rgba(0xFFFFFF, 190));
            }
            AppIcon::Moviola => {
                let r = plate(&mut p, n, 0x7D7AFF, 0x2E1F8F);
                // Ciak: asta a strisce inclinata, tavoletta e stella.
                shape(&mut p, r, &[Seg::M(18.0, 34.0), Seg::L(78.0, 20.0), Seg::L(80.0, 30.0), Seg::L(20.0, 44.0), Seg::Z], rgb(0x1C1C24));
                for i in 0..4 {
                    let x = 26 + i * 14;
                    ln(&mut p, r, x, 40 - i * 3, x + 8, 29 - i * 3, 4, white);
                }
                rr(&mut p, r, 18, 44, 64, 38, 5, white);
                rr(&mut p, r, 18, 44, 64, 8, 2, rgb(0x1C1C24));
                let mut star = [Seg::Z; 11];
                for (i, sg) in star.iter_mut().take(10).enumerate() {
                    let a = i as i32 * 1024 / 10 - 256;
                    let rad = if i % 2 == 0 { 13 } else { 5 };
                    let (x, y) = ((50 + cos1024(a) * rad / 1024) as f32, (67 + sin1024(a) * rad / 1024) as f32);
                    *sg = if i == 0 { Seg::M(x, y) } else { Seg::L(x, y) };
                }
                shape(&mut p, r, &star, rgb(0xFFC83D));
            }
            AppIcon::Biblioteca => {
                let r = plate(&mut p, n, 0x4FD8B8, 0x0E7C6B);
                // Libro aperto: due pagine con righe di testo e un nastro rosso.
                shape(&mut p, r, &[Seg::M(14.0, 30.0), Seg::L(48.0, 36.0), Seg::L(48.0, 80.0), Seg::L(14.0, 74.0), Seg::Z], white);
                shape(&mut p, r, &[Seg::M(52.0, 36.0), Seg::L(86.0, 30.0), Seg::L(86.0, 74.0), Seg::L(52.0, 80.0), Seg::Z], rgb(0xF2F4F5));
                for i in 0..4 {
                    ln(&mut p, r, 20, 42 + i * 8, 42, 46 + i * 8, 2, rgba(0x9AA3AB, 220));
                    ln(&mut p, r, 58, 46 + i * 8, 74, 43 + i * 8, 2, rgba(0x9AA3AB, 220));
                }
                shape(&mut p, r, &[Seg::M(70.0, 32.0), Seg::L(79.0, 30.5), Seg::L(79.0, 60.0), Seg::L(74.5, 55.0), Seg::L(70.0, 60.0), Seg::Z], rgb(0xE5383B));
            }
            AppIcon::Editor => {
                let r = plate(&mut p, n, 0xFFFFFF, 0xE4E4E9);
                for i in 0..5 {
                    rr(&mut p, r, 22, 26 + i * 10, if i == 4 { 30 } else { 50 }, 4, 2, rgb(0xB0B0B8));
                }
                ln(&mut p, r, 60, 74, 82, 30, 8, rgb(0xFFB020));
                ln(&mut p, r, 58, 78, 61, 72, 6, rgb(0x3B3F46));
            }
            AppIcon::Launchpad => {
                let r = plate(&mut p, n, 0x56606E, 0x22262E);
                let cols = [0xFF5F57, 0xFEBC2E, 0x28C840, 0x0A84FF, 0xBF5AF2, 0xFF9F0A, 0x64D2FF, 0xFF375F, 0x30D158];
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
                let r = plate(&mut p, n, 0x5AC8FA, 0x0A64D8);
                circ(&mut p, r, 50, 50, 30, white);
                circ(&mut p, r, 50, 50, 26, rgb(0xE8F4FF));
                shape(&mut p, r, &[Seg::M(50.0, 50.0), Seg::L(66.0, 32.0), Seg::L(56.0, 56.0), Seg::Z], rgb(0xFF3B30));
                shape(&mut p, r, &[Seg::M(50.0, 50.0), Seg::L(34.0, 68.0), Seg::L(44.0, 44.0), Seg::Z], rgb(0x8E8E93));
            }
            AppIcon::Clock => {
                let r = plate(&mut p, n, 0x2C2C2E, 0x0F0F10);
                circ(&mut p, r, 50, 50, 32, white);
                for i in 0..12 {
                    let a = i * 1024 / 12;
                    let k = |v: i32| v * r.w / 100;
                    let (cx, cy) = (r.x + k(50), r.y + k(50));
                    let (x0, y0) = (cx + cos1024(a) * k(26) / 1024, cy + sin1024(a) * k(26) / 1024);
                    let (x1, y1) = (cx + cos1024(a) * k(29) / 1024, cy + sin1024(a) * k(29) / 1024);
                    p.line_dev(x0 as f32, y0 as f32, x1 as f32, y1 as f32, k(2).max(1) as f32, rgb(0x1C1C1E));
                }
                ln(&mut p, r, 50, 50, 50, 30, 4, rgb(0x1C1C1E));
                ln(&mut p, r, 50, 50, 64, 58, 4, rgb(0x1C1C1E));
                ln(&mut p, r, 50, 54, 50, 24, 1, rgb(0xFF9F0A));
                circ(&mut p, r, 50, 50, 3, rgb(0xFF9F0A));
            }
            AppIcon::Studio => {
                let r = plate(&mut p, n, 0x3E7BFA, 0x1E3F9A);
                // Controller: corpo, croce direzionale e due pulsanti.
                rr(&mut p, r, 14, 34, 72, 36, 18, white);
                rr(&mut p, r, 24, 48, 20, 8, 2, rgb(0x2A2F3A));
                rr(&mut p, r, 30, 42, 8, 20, 2, rgb(0x2A2F3A));
                circ(&mut p, r, 64, 46, 6, rgb(0xFF5F57));
                circ(&mut p, r, 74, 56, 6, rgb(0x28C840));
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
            AppIcon::Folder | AppIcon::FolderSys => {
                let m = n * 6 / 100;
                let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                let (back, front) = if ic == AppIcon::FolderSys { (0x8EA0B8, 0xA9B9CF) } else { (0x4BA3F0, 0x75BEFA) };
                rr(&mut p, r, 6, 16, 36, 14, 4, rgb(back));
                rr(&mut p, r, 6, 22, 88, 64, 6, rgb(back));
                p.rrect_grad(Rect::new(r.x + r.w * 6 / 100, r.y + r.w * 30 / 100, r.w * 88 / 100, r.w * 56 / 100), r.w * 6 / 100, rgb(front), rgb(back));
                if ic == AppIcon::FolderSys {
                    circ(&mut p, r, 50, 58, 10, rgba(0x55657A, 200));
                }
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
                        circ(&mut p, r, 40, 70, 7, rgb(0xFF375F));
                        rr(&mut p, r, 44, 40, 4, 31, 2, rgb(0xFF375F));
                        ln(&mut p, r, 46, 41, 60, 48, 4, rgb(0xFF375F));
                    }
                    AppIcon::Movie => {
                        rr(&mut p, r, 24, 42, 52, 34, 4, rgb(0x3A3A3C));
                        shape(&mut p, r, &[Seg::M(44.0, 50.0), Seg::L(58.0, 59.0), Seg::L(44.0, 68.0), Seg::Z], white);
                    }
                    AppIcon::Code => {
                        ln(&mut p, r, 36, 50, 28, 60, 3, rgb(0x5E5CE6));
                        ln(&mut p, r, 28, 60, 36, 70, 3, rgb(0x5E5CE6));
                        ln(&mut p, r, 64, 50, 72, 60, 3, rgb(0x5E5CE6));
                        ln(&mut p, r, 72, 60, 64, 70, 3, rgb(0x5E5CE6));
                        ln(&mut p, r, 54, 46, 46, 74, 3, rgb(0x8E8E93));
                    }
                    AppIcon::Archive => {
                        for i in 0..6 {
                            rr(&mut p, r, 46 + (i % 2) * 4, 30 + i * 8, 6, 6, 1, rgb(0x8E8E93));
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
                circ(&mut p, r, 80, 52, 3, rgb(0x32D74B));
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
                // due archi aperti con le frecce in alto a destra e in basso a sinistra
                l(&mut p, 16, 58, 16, 42);
                l(&mut p, 16, 42, 30, 28);
                l(&mut p, 30, 28, 74, 28);
                l(&mut p, 84, 42, 84, 58);
                l(&mut p, 84, 58, 70, 72);
                l(&mut p, 70, 72, 26, 72);
                shape(&mut p, r, &[Seg::M(72.0, 14.0), Seg::L(90.0, 28.0), Seg::L(72.0, 42.0), Seg::Z], c);
                shape(&mut p, r, &[Seg::M(28.0, 58.0), Seg::L(10.0, 72.0), Seg::L(28.0, 86.0), Seg::Z], c);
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
            Sym::Dropper => {
                circ(&mut p, r, 76, 24, 15, c);
                l(&mut p, 52, 34, 66, 48);
                l(&mut p, 58, 42, 24, 76);
                l(&mut p, 24, 76, 14, 86);
            }
            Sym::Undo | Sym::Redo => {
                let mut pts = [(34, 36), (62, 36), (74, 40), (82, 50), (82, 62), (74, 72), (62, 76), (30, 76)];
                let mut head = [(34, 36, 48, 22), (34, 36, 48, 50)];
                if s == Sym::Redo {
                    pts.iter_mut().for_each(|q| q.0 = 100 - q.0);
                    head.iter_mut().for_each(|h| (h.0, h.2) = (100 - h.0, 100 - h.2));
                }
                pts.windows(2).for_each(|w| l(&mut p, w[0].0, w[0].1, w[1].0, w[1].1));
                head.iter().for_each(|h| l(&mut p, h.0, h.1, h.2, h.3));
            }
            Sym::RotateCw => {
                let k = |v: i32| v * n / 100;
                let old = p.clip_to(Rect::new(0, k(30), n, n));
                ring(&mut p, 50, 54, 32);
                p.restore(old);
                shape(&mut p, r, &[Seg::M(94.0, 40.0), Seg::L(64.0, 40.0), Seg::L(80.0, 62.0), Seg::Z], c);
            }
            Sym::FlipH | Sym::FlipV => {
                // pieno a sinistra, contorno a destra (FlipV: trasposto)
                let t = |x: i32, y: i32| if s == Sym::FlipH { (x, y) } else { (y, x) };
                let f = |q: (i32, i32)| (q.0 as f32, q.1 as f32);
                let (a, b, c2) = (f(t(40, 20)), f(t(40, 80)), f(t(6, 80)));
                shape(&mut p, r, &[Seg::M(a.0, a.1), Seg::L(b.0, b.1), Seg::L(c2.0, c2.1), Seg::Z], c);
                let tri = [t(60, 24), t(60, 80), t(92, 80), t(60, 24)];
                tri.windows(2).for_each(|w| l(&mut p, w[0].0, w[0].1, w[1].0, w[1].1));
            }
            Sym::Stack => {
                rbox(&mut p, 10, 34, 62, 56, 8);
                l(&mut p, 26, 20, 84, 20);
                l(&mut p, 84, 20, 84, 74);
            }
            Sym::Swatch => {
                ring(&mut p, 36, 38, 24);
                ring(&mut p, 64, 38, 24);
                ring(&mut p, 50, 64, 24);
            }
            Sym::Compare => {
                rbox(&mut p, 8, 16, 84, 68, 8);
                shape(&mut p, r, &[Seg::M(12.0, 20.0), Seg::L(50.0, 20.0), Seg::L(50.0, 80.0), Seg::L(12.0, 80.0), Seg::Z], c);
                l(&mut p, 50, 8, 50, 92);
            }
            Sym::Bookmark => {
                l(&mut p, 26, 10, 74, 10);
                l(&mut p, 26, 10, 26, 90);
                l(&mut p, 74, 10, 74, 90);
                l(&mut p, 26, 90, 50, 68);
                l(&mut p, 74, 90, 50, 68);
            }
            Sym::Memories => {
                ring(&mut p, 50, 50, 40);
                shape(&mut p, r, &[Seg::M(40.0, 32.0), Seg::L(68.0, 50.0), Seg::L(40.0, 68.0), Seg::Z], c);
            }
            Sym::People => {
                circ(&mut p, r, 68, 30, 13, c);
                shape(&mut p, r, &[Seg::M(52.0, 58.0), Seg::C(60.0, 46.0, 96.0, 46.0, 96.0, 78.0), Seg::L(66.0, 78.0), Seg::Z], c);
                circ(&mut p, r, 36, 36, 16, c);
                shape(&mut p, r, &[Seg::M(4.0, 90.0), Seg::C(4.0, 56.0, 68.0, 56.0, 68.0, 90.0), Seg::Z], c);
            }
            Sym::Pin => {
                ring(&mut p, 50, 36, 26);
                circ(&mut p, r, 50, 36, 9, c);
                l(&mut p, 32, 56, 50, 92);
                l(&mut p, 68, 56, 50, 92);
            }
            Sym::Import => {
                l(&mut p, 50, 8, 50, 62);
                l(&mut p, 30, 42, 50, 62);
                l(&mut p, 70, 42, 50, 62);
                l(&mut p, 12, 56, 12, 88);
                l(&mut p, 12, 88, 88, 88);
                l(&mut p, 88, 88, 88, 56);
            }
            Sym::EyeSlash => {
                rbox(&mut p, 6, 28, 88, 44, 22);
                circ(&mut p, r, 50, 50, 11, c);
                l(&mut p, 16, 86, 84, 14);
            }
            Sym::Albums => {
                rbox(&mut p, 8, 32, 84, 58, 10);
                l(&mut p, 18, 20, 82, 20);
                l(&mut p, 28, 9, 72, 9);
            }
            Sym::Gear => {
                ring(&mut p, 50, 50, 27);
                ring(&mut p, 50, 50, 9);
                for i in 0..8 {
                    let (cs, sn) = (cos1024(i * 128), sin1024(i * 128));
                    let at = |k: i32| (50 + cs * k / 1024, 50 + sn * k / 1024);
                    let ((x0, y0), (x1, y1)) = (at(30), at(42));
                    ln(&mut p, r, x0, y0, x1, y1, 13, c);
                }
            }
            Sym::Cloud => {
                circ(&mut p, r, 34, 58, 18, c);
                circ(&mut p, r, 56, 44, 24, c);
                circ(&mut p, r, 74, 60, 16, c);
                rr(&mut p, r, 16, 56, 74, 20, 10, c);
            }
            Sym::Wand => {
                ln(&mut p, r, 12, 88, 60, 40, 12, c);
                l(&mut p, 72, 8, 72, 36);
                l(&mut p, 58, 22, 86, 22);
                l(&mut p, 88, 46, 88, 62);
                l(&mut p, 80, 54, 96, 54);
                circ(&mut p, r, 40, 14, 5, c);
            }
            Sym::Filters => {
                ring(&mut p, 36, 38, 24);
                ring(&mut p, 64, 38, 24);
                ring(&mut p, 50, 62, 24);
            }
            Sym::Camera => {
                rbox(&mut p, 6, 28, 88, 60, 12);
                ring(&mut p, 50, 58, 17);
                rr(&mut p, r, 32, 16, 36, 14, 5, c);
            }
            Sym::Paw => {
                shape(&mut p, r, &[Seg::M(50.0, 50.0), Seg::C(68.0, 50.0, 82.0, 76.0, 74.0, 86.0), Seg::C(66.0, 94.0, 58.0, 86.0, 50.0, 86.0), Seg::C(42.0, 86.0, 34.0, 94.0, 26.0, 86.0), Seg::C(18.0, 76.0, 32.0, 50.0, 50.0, 50.0), Seg::Z], c);
                for (x, y) in [(18, 44), (36, 24), (64, 24), (82, 44)] {
                    circ(&mut p, r, x, y, 10, c);
                }
            }
            Sym::Caption => {
                rbox(&mut p, 8, 12, 84, 60, 14);
                l(&mut p, 30, 72, 22, 90);
                l(&mut p, 22, 90, 46, 72);
                l(&mut p, 26, 34, 74, 34);
                l(&mut p, 26, 50, 58, 50);
            }
            Sym::Map => {
                for (a, b, c2, d) in [(8, 22, 36, 10), (36, 10, 64, 22), (64, 22, 92, 10), (92, 10, 92, 78), (92, 78, 64, 90), (64, 90, 36, 78), (36, 78, 8, 90), (8, 90, 8, 22), (36, 10, 36, 78), (64, 22, 64, 90)] {
                    l(&mut p, a, b, c2, d);
                }
            }
            Sym::Sidebar => {
                rbox(&mut p, 8, 16, 84, 68, 10);
                l(&mut p, 38, 16, 38, 84);
                l(&mut p, 18, 32, 28, 32);
                l(&mut p, 18, 46, 28, 46);
            }
            Sym::Record => circ(&mut p, r, 50, 50, 34, c),
            Sym::Metronome => {
                shape(&mut p, r, &[Seg::M(38.0, 10.0), Seg::L(62.0, 10.0), Seg::L(84.0, 90.0), Seg::L(16.0, 90.0), Seg::Z], c);
                let mut m = Bitmap::new(n, n, 0);
                {
                    let mut q = Painter::new(&mut m.px, n, n, n as usize, 256, None);
                    q.alpha_dst = true;
                    shape(&mut q, r, &[Seg::M(42.0, 22.0), Seg::L(58.0, 22.0), Seg::L(72.0, 78.0), Seg::L(28.0, 78.0), Seg::Z], c);
                }
                for (d, s) in b_px_mut(&mut p).iter_mut().zip(m.px.iter()) {
                    let a = (*d >> 24).saturating_sub(*s >> 24);
                    *d = (a << 24) | (*d & 0xFF_FFFF);
                }
                l(&mut p, 50, 70, 74, 24);
            }
            Sym::Headphones => {
                let k = |v: i32| v * n / 100;
                let old = p.clip_to(Rect::new(0, 0, n, k(58)));
                ring(&mut p, 50, 56, 36);
                p.restore(old);
                rr(&mut p, r, 10, 54, 22, 34, 8, c);
                rr(&mut p, r, 68, 54, 22, 34, 8, c);
            }
            Sym::Knob => {
                ring(&mut p, 50, 50, 38);
                l(&mut p, 50, 50, 30, 28);
            }
            Sym::Piano => {
                rbox(&mut p, 8, 14, 84, 72, 8);
                for x in [29, 50, 71] {
                    l(&mut p, x, 52, x, 86);
                }
                for x in [22, 40, 62, 80] {
                    rr(&mut p, r, x - 5, 14, 10, 38, 2, c);
                }
            }
            Sym::Drum => {
                rbox(&mut p, 12, 34, 76, 46, 12);
                l(&mut p, 12, 46, 88, 46);
                l(&mut p, 30, 30, 10, 8);
                l(&mut p, 70, 30, 90, 8);
            }
            Sym::Guitar => {
                circ(&mut p, r, 36, 66, 22, c);
                circ(&mut p, r, 52, 50, 15, c);
                l(&mut p, 50, 52, 84, 18);
                rr(&mut p, r, 78, 8, 14, 16, 3, c);
            }
            Sym::Mic => {
                rr(&mut p, r, 36, 8, 28, 50, 14, c);
                let k = |v: i32| v * n / 100;
                let old = p.clip_to(Rect::new(0, k(44), n, n));
                ring(&mut p, 50, 44, 26);
                p.restore(old);
                l(&mut p, 50, 70, 50, 88);
                l(&mut p, 34, 90, 66, 90);
            }
            Sym::Wave => {
                for (i, hgt) in [14, 30, 52, 76, 44, 64, 28, 16].iter().enumerate() {
                    let x = 12 + i as i32 * 11;
                    l(&mut p, x, 50 - hgt / 2, x, 50 + hgt / 2);
                }
            }
            Sym::Loop => {
                ring(&mut p, 32, 50, 22);
                ring(&mut p, 68, 50, 22);
            }
            Sym::Scissors => {
                ring(&mut p, 26, 72, 14);
                ring(&mut p, 74, 72, 14);
                l(&mut p, 34, 60, 70, 10);
                l(&mut p, 66, 60, 30, 10);
            }
            Sym::Mixer => {
                for (x, y) in [(22, 62), (50, 34), (78, 54)] {
                    l(&mut p, x, 10, x, 90);
                    rr(&mut p, r, x - 11, y - 7, 22, 14, 4, c);
                }
            }
            Sym::Amp => {
                rbox(&mut p, 8, 18, 84, 66, 8);
                l(&mut p, 8, 38, 92, 38);
                for x in [24, 40, 56] {
                    circ(&mut p, r, x, 28, 5, c);
                }
                ring(&mut p, 50, 62, 14);
            }
            Sym::Strings => {
                shape(&mut p, r, &[Seg::M(50.0, 8.0), Seg::C(30.0, 30.0, 34.0, 44.0, 40.0, 54.0), Seg::C(22.0, 66.0, 30.0, 92.0, 50.0, 92.0), Seg::C(70.0, 92.0, 78.0, 66.0, 60.0, 54.0), Seg::C(66.0, 44.0, 70.0, 30.0, 50.0, 8.0), Seg::Z], c);
            }
            Sym::Synth => {
                l(&mut p, 8, 50, 20, 22);
                l(&mut p, 20, 22, 34, 50);
                l(&mut p, 34, 50, 48, 78);
                l(&mut p, 48, 78, 62, 50);
                l(&mut p, 62, 50, 62, 24);
                l(&mut p, 62, 24, 92, 24);
            }
            Sym::Gauge => {
                let k = |v: i32| v * n / 100;
                let old = p.clip_to(Rect::new(0, 0, n, k(66)));
                ring(&mut p, 50, 60, 40);
                p.restore(old);
                l(&mut p, 10, 66, 22, 66);
                l(&mut p, 78, 66, 90, 66);
                l(&mut p, 50, 60, 70, 34);
                circ(&mut p, r, 50, 60, 7, c);
            }
            Sym::Circles => {
                ring(&mut p, 50, 34, 22);
                ring(&mut p, 34, 62, 22);
                ring(&mut p, 66, 62, 22);
            }
            Sym::TextT => {
                l(&mut p, 18, 18, 82, 18);
                l(&mut p, 50, 18, 50, 84);
                l(&mut p, 38, 84, 62, 84);
                l(&mut p, 18, 18, 18, 28);
                l(&mut p, 82, 18, 82, 28);
            }
            Sym::Bowtie => {
                shape(
                    &mut p,
                    r,
                    &[
                        Seg::M(10.0, 22.0),
                        Seg::L(50.0, 50.0),
                        Seg::L(10.0, 78.0),
                        Seg::Z,
                    ],
                    c,
                );
                l(&mut p, 90, 22, 50, 50);
                l(&mut p, 50, 50, 90, 78);
                l(&mut p, 90, 22, 90, 78);
            }
            Sym::Steady => {
                rbox(&mut p, 22, 22, 56, 56, 10);
                l(&mut p, 8, 36, 8, 64);
                l(&mut p, 92, 36, 92, 64);
                l(&mut p, 36, 8, 64, 8);
                l(&mut p, 36, 92, 64, 92);
                circ(&mut p, r, 50, 50, 8, c);
            }
            Sym::Clapper => {
                rbox(&mut p, 10, 40, 80, 48, 8);
                shape(
                    &mut p,
                    r,
                    &[
                        Seg::M(8.0, 30.0),
                        Seg::L(86.0, 12.0),
                        Seg::L(89.0, 24.0),
                        Seg::L(11.0, 42.0),
                        Seg::Z,
                    ],
                    c,
                );
                l(&mut p, 10, 40, 90, 40);
            }
            Sym::Book => {
                for k in [-1, 1] {
                    let x = |v: i32| 50 + k * v;
                    l(&mut p, x(0), 26, x(20), 18);
                    l(&mut p, x(20), 18, x(42), 20);
                    l(&mut p, x(42), 20, x(42), 80);
                    l(&mut p, x(42), 80, x(20), 78);
                    l(&mut p, x(20), 78, x(0), 86);
                }
                l(&mut p, 50, 26, 50, 86);
            }
            Sym::Books => {
                rbox(&mut p, 10, 20, 18, 66, 4);
                rbox(&mut p, 34, 12, 18, 74, 4);
                l(&mut p, 58, 26, 74, 22);
                l(&mut p, 74, 22, 90, 82);
                l(&mut p, 90, 82, 74, 86);
                l(&mut p, 74, 86, 58, 26);
            }
            Sym::Done => {
                ring(&mut p, 50, 50, 40);
                l(&mut p, 32, 52, 45, 65);
                l(&mut p, 45, 65, 68, 38);
            }
            Sym::Glasses => {
                ring(&mut p, 28, 58, 18);
                ring(&mut p, 72, 58, 18);
                l(&mut p, 44, 54, 56, 54);
                l(&mut p, 11, 52, 18, 30);
                l(&mut p, 89, 52, 82, 30);
            }
            Sym::Pen => {
                l(&mut p, 60, 14, 86, 40);
                l(&mut p, 86, 40, 46, 80);
                l(&mut p, 46, 80, 20, 54);
                l(&mut p, 20, 54, 60, 14);
                shape(&mut p, r, &[Seg::M(22.0, 60.0), Seg::L(40.0, 78.0), Seg::L(26.0, 88.0), Seg::L(12.0, 74.0), Seg::Z], c);
                l(&mut p, 8, 92, 30, 92);
            }
            Sym::Note => {
                rbox(&mut p, 14, 12, 72, 76, 10);
                l(&mut p, 30, 34, 70, 34);
                l(&mut p, 30, 50, 70, 50);
                l(&mut p, 30, 66, 54, 66);
            }
            Sym::BookmarkFull => shape(&mut p, r, &[Seg::M(24.0, 8.0), Seg::L(76.0, 8.0), Seg::L(76.0, 92.0), Seg::L(50.0, 70.0), Seg::L(24.0, 92.0), Seg::Z], c),
            // Musica
            Sym::Album => {
                rbox(&mut p, 10, 10, 80, 80, 12);
                ring(&mut p, 50, 50, 20);
                circ(&mut p, r, 50, 50, 5, c);
            }
            Sym::Playlist => {
                for (y, x1) in [(18, 70), (40, 70), (62, 44)] {
                    l(&mut p, 10, y, x1, y);
                }
                l(&mut p, 80, 26, 80, 76);
                l(&mut p, 80, 26, 92, 32);
                circ(&mut p, r, 70, 78, 11, c);
            }
            Sym::RepeatOne => {
                l(&mut p, 16, 58, 16, 42);
                l(&mut p, 16, 42, 30, 28);
                l(&mut p, 30, 28, 74, 28);
                l(&mut p, 84, 42, 84, 58);
                l(&mut p, 84, 58, 70, 72);
                l(&mut p, 70, 72, 26, 72);
                shape(&mut p, r, &[Seg::M(72.0, 14.0), Seg::L(90.0, 28.0), Seg::L(72.0, 42.0), Seg::Z], c);
                shape(&mut p, r, &[Seg::M(28.0, 58.0), Seg::L(10.0, 72.0), Seg::L(28.0, 86.0), Seg::Z], c);
                l(&mut p, 46, 44, 52, 40);
                l(&mut p, 52, 40, 52, 60);
            }
            Sym::Lyrics => {
                shape(&mut p, r, &[Seg::M(18.0, 12.0), Seg::L(82.0, 12.0), Seg::C(88.0, 12.0, 92.0, 16.0, 92.0, 22.0), Seg::L(92.0, 62.0), Seg::C(92.0, 68.0, 88.0, 72.0, 82.0, 72.0), Seg::L(40.0, 72.0), Seg::L(20.0, 90.0), Seg::L(22.0, 72.0), Seg::L(18.0, 72.0), Seg::C(12.0, 72.0, 8.0, 68.0, 8.0, 62.0), Seg::L(8.0, 22.0), Seg::C(8.0, 16.0, 12.0, 12.0, 18.0, 12.0), Seg::Z], c);
            }
            Sym::Queue => {
                shape(&mut p, r, &[Seg::M(8.0, 14.0), Seg::L(32.0, 28.0), Seg::L(8.0, 42.0), Seg::Z], c);
                l(&mut p, 44, 28, 92, 28);
                l(&mut p, 10, 56, 92, 56);
                l(&mut p, 10, 80, 92, 80);
            }
            Sym::Eq => {
                for (x, y) in [(20, 64), (40, 30), (60, 56), (80, 40)] {
                    l(&mut p, x, 10, x, 90);
                    rr(&mut p, r, x - 10, y - 6, 20, 12, 4, c);
                }
            }
            Sym::Speed => {
                let k = |v: i32| v * n / 100;
                let old = p.clip_to(Rect::new(0, 0, n, k(70)));
                ring(&mut p, 50, 62, 40);
                p.restore(old);
                l(&mut p, 50, 62, 72, 34);
                circ(&mut p, r, 50, 62, 8, c);
            }
            Sym::Captions => {
                rbox(&mut p, 6, 18, 88, 64, 12);
                for x in [24, 56] {
                    l(&mut p, x + 16, 38, x + 4, 38);
                    l(&mut p, x + 4, 38, x + 4, 62);
                    l(&mut p, x + 4, 62, x + 16, 62);
                }
            }
            Sym::MiniPlayer => {
                rbox(&mut p, 6, 14, 88, 72, 10);
                rr(&mut p, r, 46, 46, 38, 30, 5, c);
            }
            Sym::Back10 | Sym::Fwd10 => {
                // cerchio aperto in alto, con la freccia nel varco; dentro «10»
                let k = |v: i32| v * n / 100;
                let ww = (n * w / 100).max(1);
                let (g0, g1) = if s == Sym::Back10 { (k(30), k(50)) } else { (k(50), k(70)) };
                for cl in [Rect::new(0, k(30), n, n), Rect::new(0, 0, g0, k(30)), Rect::new(g1, 0, n - g1, k(30))] {
                    let old = p.clip_to(cl);
                    p.stroke(Rect::new(k(12), k(14), k(76), k(76)), k(38), ww, c);
                    p.restore(old);
                }
                let (a, b) = if s == Sym::Back10 { (50.0, 32.0) } else { (50.0, 68.0) };
                shape(&mut p, r, &[Seg::M(a, 4.0), Seg::L(b, 14.0), Seg::L(a, 24.0), Seg::Z], c);
                l(&mut p, 34, 44, 40, 40);
                l(&mut p, 40, 40, 40, 66);
                rbox(&mut p, 50, 40, 16, 26, 8);
            }
            Sym::More => {
                for x in [20, 50, 80] {
                    circ(&mut p, r, x, 50, 8, c);
                }
            }
            Sym::Convert => {
                l(&mut p, 14, 34, 82, 34);
                l(&mut p, 66, 18, 82, 34);
                l(&mut p, 86, 66, 18, 66);
                l(&mut p, 34, 82, 18, 66);
            }
            Sym::Genres => {
                rbox(&mut p, 26, 8, 66, 66, 10);
                l(&mut p, 10, 26, 10, 84);
                l(&mut p, 10, 92, 74, 92);
                shape(&mut p, r, &[Seg::M(50.0, 24.0), Seg::L(72.0, 40.0), Seg::L(50.0, 56.0), Seg::Z], c);
            }
            Sym::Score => {
                for y in [22, 40, 58, 76] {
                    l(&mut p, 6, y, 94, y);
                }
                circ(&mut p, r, 40, 64, 11, c);
                l(&mut p, 49, 64, 49, 14);
                circ(&mut p, r, 70, 46, 11, c);
                l(&mut p, 79, 46, 79, 8);
            }
            Sym::Comic => {
                // nuvoletta con la coda e tre puntini
                ring(&mut p, 50, 44, 38);
                shape(&mut p, r, &[Seg::M(24.0, 70.0), Seg::L(16.0, 94.0), Seg::L(42.0, 78.0), Seg::Z], c);
                for x in [32, 50, 68] {
                    circ(&mut p, r, x, 44, 6, c);
                }
            }
            Sym::Magazine => {
                rbox(&mut p, 16, 8, 68, 84, 6);
                rr(&mut p, r, 26, 18, 48, 22, 3, c);
                for y in [52, 64, 76] {
                    l(&mut p, 28, y, 72, y);
                }
            }
            Sym::Speak => {
                shape(&mut p, r, &[Seg::M(10.0, 38.0), Seg::L(28.0, 38.0), Seg::L(50.0, 18.0), Seg::L(50.0, 82.0), Seg::L(28.0, 62.0), Seg::L(10.0, 62.0), Seg::Z], c);
                l(&mut p, 62, 36, 70, 50);
                l(&mut p, 70, 50, 62, 64);
                l(&mut p, 76, 24, 90, 50);
                l(&mut p, 90, 50, 76, 76);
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

    #[test]
    fn dump_icone_temp() {
        let mut icons = Icons::new();
        let mut out = alloc::string::String::from("P6\n384 128\n255\n");
        let mut rows = [[0u8; 3]; 384 * 128];
        for (k, ic) in [AppIcon::Phone, AppIcon::Messages, AppIcon::Contacts].iter().enumerate() {
            let b = icons.app(*ic, 128);
            for y in 0..128usize {
                for x in 0..128usize {
                    let p = b.px[y * 128 + x];
                    let a = (p >> 24) as u32;
                    let c = [(p >> 16) as u32 & 255, (p >> 8) as u32 & 255, p as u32 & 255];
                    let bg = 0x1b1f2au32;
                    let bgc = [(bg >> 16) & 255, (bg >> 8) & 255, bg & 255];
                    let px = [0, 1, 2].map(|i| ((c[i] * a + bgc[i] * (255 - a)) / 255) as u8);
                    rows[y * 384 + k * 128 + x] = px;
                }
            }
        }
        let mut bytes = out.into_bytes();
        for r in rows.iter() { bytes.extend_from_slice(r); }
        std::fs::write("/tmp/claude/icone.ppm", bytes).unwrap();
    }
}
