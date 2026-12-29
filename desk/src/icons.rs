//! Icone: app a colori (quadrato arrotondato con gradiente) e simboli lineari a tratto sottile
//! (q085). Disegnate a vettori una volta per dimensione e tenute in cache.
use crate::geom::*;
use crate::paint::{Bitmap, Painter};
use crate::raster::{Mask, Seg};
use crate::text::Weight;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;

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
    Calendar,
    Mail,
    Book,
    Trash,
    TrashFull,
    Preview,
    Browser,
    Clock,
    Chess,
    /// Carte da gioco e, per Wilkanoid, il muro di mattoni.
    Cards,
    Bricks,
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
    /// Appunti (pagina con collegamento su salvia).
    Notes,
    /// Gestionale (tabella su glicine).
    Base,
    /// Officina (squadra e matita su ambra).
    Officina,
    /// Diapason (la forchetta che dà il La, su glicine).
    Diapason,
    /// Moviola (la pellicola tagliata con la testina, su glicine).
    Moviola,
    Archivi,
    /// Proiettore: lo schermo acceso col fascio di luce.
    Proiettore,
    /// Carta (pagina con l'angolo piegato su ambra).
    Documents,
    /// Caratteri (Aa su ambra).
    Fonts,
    /// Strumenti (bussola su salvia).
    Tools,
    /// Dischi (unità su ardesia); il disco come oggetto è `Disk`.
    Disks,
    /// Server (due unità impilate su ardesia).
    Server,
    /// Installa (pacchetto su ardesia).
    Package,
    /// Monitor attività (il battito su ardesia).
    Monitor,
    /// Punto, l'app isolata d'esempio (bersaglio su glicine).
    Punto,
    /// App installata (`pacchetti`): la sua icona, o la tessera con l'iniziale.
    Pkg(u8),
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
    WifiSpento,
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
    Edit,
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
    // Barra di sistema e Regolazioni (Ivan 21/12/2026).
    Camera,
    BellOff,
    Zoom,
    Mute,
    VolumeLow,
    Gear,
    Capture,
    Print,
    // Tasti di sistema dell'intestazione: barra laterale e ispettore (Ivan 21/12/2026).
    Lato,
    Ispettore,
    Sotto,
    /// Comprimi ed Estrai (menu del file).
    Archivio,
    /// Apri con: riquadro con la freccia che esce (anteprima rapida).
    OpenWith,
    /// Un fotogramma indietro e avanti (visore Pro): stanghetta piena e triangolino.
    StepBack,
    StepFwd,
    /// Entrata e Uscita del montaggio: parentesi forate.
    MarkIn,
    MarkOut,
    /// Esci da schermo intero: le quattro frecce verso il centro.
    ExitFull,
    Alarm,
    /// Barre laterali.
    Vassoio, Invia, Allega, Globo, Chiave, Testo, Tabella, Legami, Comandi, Rubrica, Rispondi,
    /// Attenzione: il triangolo col punto esclamativo.
    Avviso,
    Contagocce,
    /// La lettera col suo colore sotto.
    Tinta,
    /// Musica (Diapason): gli strumenti, i passi, il metronomo, la freccia per scegliere.
    Tamburo, Chitarra, Basso, Arco, Tasti, Fiato, Voce, Coro, Passi, Metronomo, Scegli, Registra,
    /// Un programma fermo: la prossima riga, dentro la funzione, fuori, basta.
    Scavalca, Entra, Esci, Ferma,
    Mouse, Pad, Cuffie,
    /// Il computer da dentro (Monitor attività): misure, strati, processore, memoria, scheda grafica.
    Cruscotto, Strati, Processore, Memoria, SchedaGrafica,
    /// Il passaggio fra due riprese (Moviola): due triangoli che si toccano.
    Passaggio,
    Telefono, Onda,
}

pub struct Icons {
    /// Di sera i pigmenti delle tessere sono quelli da notte.
    dark: bool,
    apps: BTreeMap<(AppIcon, i32), Bitmap>,
    syms: BTreeMap<(Sym, i32), Arc<Mask>>,
}

impl Default for Icons {
    fn default() -> Self {
        Self::new()
    }
}

impl Icons {
    pub fn new() -> Icons {
        Icons { dark: false, apps: BTreeMap::new(), syms: BTreeMap::new() }
    }

    pub fn app(&mut self, ic: AppIcon, px: i32) -> &Bitmap {
        let (px, dark) = (px.clamp(8, 1024), self.dark);
        self.apps.entry((ic, px)).or_insert_with(|| render_app(ic, px, dark))
    }

    /// Tessera tonda (isole in basso, Ivan 21/12/2026): il cerchio che sta dentro la tessera, senza
    /// angoli né ombra; `draw_tonda` la ritaglia a cerchio.
    pub fn tonda(&mut self, ic: AppIcon, px: i32) -> &Bitmap {
        let (px, dark) = (px.clamp(8, 1024), self.dark);
        self.apps.entry((ic, -px)).or_insert_with(|| {
            let mut n = px * 100 / 84;
            while n - 2 * (n * 8 / 100) < px {
                n += 1;
            }
            let (t, o) = (render_app(ic, n, dark), (n - px) / 2);
            let righe = (0..px).flat_map(|y| &t.px[((y + o) * n + o) as usize..][..px as usize]);
            Bitmap { w: px, h: px, px: righe.copied().collect::<alloc::vec::Vec<u32>>().into() }
        })
    }

    /// Cambia luce: le tessere si ridisegnano coi colori giusti.
    pub fn set_dark(&mut self, dark: bool) {
        if dark != self.dark {
            self.dark = dark;
            self.apps.clear();
        }
    }

    /// Un'app installata è cambiata: le sue tessere si rifanno.
    pub fn scorda(&mut self) {
        self.apps.retain(|k, _| !matches!(k.0, AppIcon::Pkg(_)));
    }

    pub fn sym(&mut self, s: Sym, px: i32) -> &Arc<Mask> {
        let px = px.clamp(6, 256);
        self.syms.entry((s, px)).or_insert_with(|| Arc::new(render_sym(s, px)))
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
    iniziale(p, ic, icons.dark, r);
}

/// Pigmento della tessera di un'app senza icona, sempre lo stesso per lo stesso nome.
fn pigmento(nome: &str, dark: bool) -> u32 {
    let h = nome.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    (if dark { [0xF5B83D, 0x33C8F5, 0x3DDC97, 0xB68CFF, 0xFF8A70] } else { [0xC97C14, 0x2B6FD8, 0x208F5A, 0x7653D6, 0xC8553D] })[(h % 5) as usize]
}

/// L'iniziale sulla tessera di un'app installata senza icona (le tessere si disegnano senza caratteri).
fn iniziale(p: &mut Painter, ic: AppIcon, dark: bool, r: Rect) {
    let AppIcon::Pkg(n) = ic else { return };
    if crate::pacchetti::icona_di(n).is_some() {
        return;
    }
    let t: String = crate::pacchetti::nome(n).chars().take(1).flat_map(char::to_uppercase).collect();
    p.text_center(Rect::new(r.x, r.y - r.h / 40, r.w, r.h), r.h * 48 / 100, &t, rgb(if dark { 0x0A0D12 } else { 0xFFFFFF }), Weight::Bold);
}

/// Segno del sistema d'origine, in basso a destra sulla tessera: un bollo di carta col simbolo.
/// Disegni nostri, non i marchi: pinguino, finestra, robot, tasto comando.
fn origine(p: &mut Painter, n: i32, o: haiku_pkg::Origin) {
    use haiku_pkg::Origin::*;
    if o == Haiku || n < 20 {
        return;
    }
    let k = (n * 44 / 100).max(12);
    let r = Rect::new(n - k, n - k, k, k);
    p.shadow(r.inset(k / 12), k / 2, (n / 40).max(1), n / 80, rgba(0, 70));
    circ(p, r, 50, 50, 48, rgb(0xFFFFFF));
    match o {
        Linux => {
            let nero = rgb(0x20242B);
            shape(p, r, &[Seg::M(50.0, 14.0), Seg::C(66.0, 14.0, 68.0, 28.0, 68.0, 40.0), Seg::C(70.0, 52.0, 78.0, 60.0, 74.0, 76.0), Seg::L(26.0, 76.0), Seg::C(22.0, 60.0, 30.0, 52.0, 32.0, 40.0), Seg::C(32.0, 28.0, 34.0, 14.0, 50.0, 14.0), Seg::Z], nero);
            shape(p, r, &[Seg::M(50.0, 42.0), Seg::C(62.0, 44.0, 66.0, 58.0, 62.0, 74.0), Seg::L(38.0, 74.0), Seg::C(34.0, 58.0, 38.0, 44.0, 50.0, 42.0), Seg::Z], rgb(0xFFFFFF));
            circ(p, r, 44, 29, 4, rgb(0xFFFFFF));
            circ(p, r, 56, 29, 4, rgb(0xFFFFFF));
            let giallo = rgb(0xF2A31B);
            shape(p, r, &[Seg::M(41.0, 36.0), Seg::L(59.0, 36.0), Seg::L(50.0, 45.0), Seg::Z], giallo);
            rr(p, r, 25, 72, 21, 10, 5, giallo);
            rr(p, r, 54, 72, 21, 10, 5, giallo);
        }
        Windows => {
            for (x, y) in [(25, 25), (52, 25), (25, 52), (52, 52)] {
                rr(p, r, x, y, 23, 23, 2, rgb(0x1F6FD0));
            }
        }
        Android => {
            let v = rgb(0x2E9E5B);
            shape(p, r, &[Seg::M(20.0, 66.0), Seg::C(20.0, 26.0, 80.0, 26.0, 80.0, 66.0), Seg::Z], v);
            ln(p, r, 32, 24, 39, 38, 5, v);
            ln(p, r, 68, 24, 61, 38, 5, v);
            circ(p, r, 38, 53, 4, rgb(0xFFFFFF));
            circ(p, r, 62, 53, 4, rgb(0xFFFFFF));
        }
        _ => {
            let c = rgb(0x4A5262);
            let q = |v: i32| v * r.w / 100;
            for (x, y) in [(33, 33), (67, 33), (33, 67), (67, 67)] {
                p.stroke(Rect::new(r.x + q(x - 10), r.y + q(y - 10), q(20), q(20)), q(10), q(7).max(1), c);
            }
            for (a, b, d, e) in [(43, 28, 43, 72), (57, 28, 57, 72), (28, 43, 72, 43), (28, 57, 72, 57)] {
                ln(p, r, a, b, d, e, 7, c);
            }
        }
    }
}

/// Tessera tonda nel riquadro quadrato `r`, pixel per pixel.
pub fn draw_tonda(p: &mut Painter, icons: &mut Icons, ic: AppIcon, r: Rect) {
    let d = p.dev(r);
    p.image(icons.tonda(ic, d.w), r, r.w / 2);
    iniziale(p, ic, icons.dark, r);
}

/// Disegna un simbolo nel riquadro `r` con il colore `c`.
/// I segni nel terminale, nell'ordine di `Sym`: lettere che hanno i caratteri a spaziatura fissa
/// più comuni (JetBrains Mono, DejaVu Sans Mono).
const GLIFI: &str = "←→↑↓⊞≡◫◩/+−×▶‖»«↔↩◂≋◌β▌●○⊟◇◆i↪⊠⌂▫¶⇓◪♯▷◶◉#▪↗◧⊓✓›▾!⇑□⌨@~▁⊡⋯*⍉⍟▹┌┆↕◎✕⊏⊐⌶✎↩↪☎⊗ø⠿◈●∞⌫⊘▭↙↗✉◙∅⊕◃◂*◘▤◧◨▫⊟↗◂▸⊏⊐⊡◷⇓▹&◉⊓≡⊞∞⌨●↩△∕A◍⌐╫∕▥⊲♀⚇▚△↖●↷↧↥■⍜⌗∩◔▤▣▥▦⋈▭≋";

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

/// Tessera (manuale di design, 2ª ed.): quadrato pieno del pigmento della famiglia, angoli 26%, nessun
/// gradiente né bordo; solo un'ombra morbida. Il segno sopra è bianco.
fn plate(p: &mut Painter, n: i32, pig: u32) -> Rect {
    let m = n * 8 / 100;
    let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
    p.shadow(r, r.w * 26 / 100, (n / 28).max(1), n / 56, rgba(0, 55));
    p.rrect(r, r.w * 26 / 100, rgb(pig));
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

#[allow(non_snake_case)]
fn render_app(ic: AppIcon, n: i32, dark: bool) -> Bitmap {
    let mut b = Bitmap::new(n, n, 0);
    {
        let mut p = Painter::con_alfa(&mut b.px, n, n);
        // Di giorno tessere piene nel pigmento col segno bianco; di sera i pigmenti da notte col segno scuro.
        let ink: u32 = if dark { 0x0A0D12 } else { 0xFFFFFF };
        let white = rgb(ink);
        let [SABBIA, LAGO, SALVIA, GLICINE, ARDESIA]: [u32; 5] = if dark { [0xF5B83D, 0x33C8F5, 0x3DDC97, 0xB68CFF, 0x93A0B2] } else { [0xC97C14, 0x2B6FD8, 0x208F5A, 0x7653D6, 0x5A6A80] };
        match ic {
            AppIcon::Logo => {
                let m = n * 8 / 100;
                let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                p.shadow(r, r.w * 23 / 100, (n / 24).max(1), n / 48, rgba(0, 70));
                draw_logo(&mut p, r, true);
            }
            AppIcon::Files => {
                let r = plate(&mut p, n, SABBIA);
                rr(&mut p, r, 18, 26, 30, 14, 4, rgba(ink, 200));
                rr(&mut p, r, 18, 32, 64, 44, 6, rgba(ink, 220));
                rr(&mut p, r, 18, 40, 64, 36, 6, white);
                ln(&mut p, r, 30, 58, 70, 58, 4, rgba(SABBIA, 150));
            }
            AppIcon::Photos => {
                let r = plate(&mut p, n, GLICINE);
                rr(&mut p, r, 20, 24, 60, 52, 6, white);
                rr(&mut p, r, 25, 29, 50, 36, 3, rgb(0xE6DEFA));
                shape(&mut p, r, &[Seg::M(25.0, 65.0), Seg::L(42.0, 42.0), Seg::L(52.0, 54.0), Seg::L(60.0, 46.0), Seg::L(75.0, 65.0), Seg::Z], rgb(GLICINE));
                circ(&mut p, r, 64, 37, 5, rgb(0xFFD23F));
            }
            AppIcon::Music => {
                let r = plate(&mut p, n, GLICINE);
                circ(&mut p, r, 36, 68, 9, white);
                circ(&mut p, r, 64, 62, 9, white);
                rr(&mut p, r, 41, 26, 5, 43, 2, white);
                rr(&mut p, r, 69, 20, 5, 43, 2, white);
                shape(&mut p, r, &[Seg::M(41.0, 26.0), Seg::L(74.0, 20.0), Seg::L(74.0, 30.0), Seg::L(41.0, 36.0), Seg::Z], white);
            }
            AppIcon::Video => {
                let r = plate(&mut p, n, GLICINE);
                rr(&mut p, r, 18, 30, 46, 40, 7, white);
                shape(&mut p, r, &[Seg::M(66.0, 44.0), Seg::L(82.0, 33.0), Seg::L(82.0, 67.0), Seg::L(66.0, 56.0), Seg::Z], white);
            }
            AppIcon::Terminal => {
                let r = plate(&mut p, n, ARDESIA);
                ln(&mut p, r, 26, 36, 42, 50, 6, white);
                ln(&mut p, r, 42, 50, 26, 64, 6, white);
                rr(&mut p, r, 48, 62, 26, 6, 3, rgba(ink, 190));
            }
            AppIcon::Settings => {
                let r = plate(&mut p, n, ARDESIA);
                let k = |v: i32| v * r.w / 100;
                let (cx, cy) = (r.x + k(50), r.y + k(50));
                for i in 0..8 {
                    let a = i * 128;
                    let (s, c) = (sin1024(a), cos1024(a));
                    let (x0, y0) = (cx + c * k(20) / 1024, cy + s * k(20) / 1024);
                    let (x1, y1) = (cx + c * k(33) / 1024, cy + s * k(33) / 1024);
                    p.line_dev(x0 as f32, y0 as f32, x1 as f32, y1 as f32, k(12) as f32, white);
                }
                p.circle(cx, cy, k(26), white);
                p.circle(cx, cy, k(12), rgb(ARDESIA));
            }
            AppIcon::Calculator => {
                let r = plate(&mut p, n, SALVIA);
                rr(&mut p, r, 20, 18, 60, 16, 4, white);
                for j in 0..3 {
                    for i in 0..4 {
                        let c = if i == 3 { white } else { rgba(ink, 150) };
                        circ(&mut p, r, 26 + i * 16, 48 + j * 15, 6, c);
                    }
                }
            }
            AppIcon::Phone => {
                let r = plate(&mut p, n, LAGO);
                shape(&mut p, r, &[Seg::M(28.0, 20.0), Seg::L(40.0, 20.0), Seg::L(46.0, 36.0), Seg::L(38.0, 42.0), Seg::L(44.0, 56.0), Seg::L(58.0, 70.0), Seg::L(64.0, 62.0), Seg::L(80.0, 70.0), Seg::L(80.0, 82.0), Seg::L(70.0, 88.0), Seg::L(48.0, 84.0), Seg::L(26.0, 62.0), Seg::L(20.0, 38.0), Seg::Z], white);
            }
            AppIcon::Messages => {
                let r = plate(&mut p, n, LAGO);
                rr(&mut p, r, 18, 24, 64, 46, 14, white);
                shape(&mut p, r, &[Seg::M(30.0, 66.0), Seg::L(30.0, 82.0), Seg::L(48.0, 66.0), Seg::Z], white);
                circ(&mut p, r, 34, 47, 5, rgb(LAGO));
                circ(&mut p, r, 50, 47, 5, rgb(LAGO));
                circ(&mut p, r, 66, 47, 5, rgb(LAGO));
            }
            AppIcon::Key => {
                let r = plate(&mut p, n, SABBIA);
                circ(&mut p, r, 36, 40, 17, white);
                circ(&mut p, r, 36, 40, 7, rgb(SABBIA));
                ln(&mut p, r, 48, 52, 76, 80, 9, white);
                ln(&mut p, r, 64, 68, 72, 60, 7, white);
                ln(&mut p, r, 71, 75, 78, 68, 7, white);
            }
            AppIcon::Notes => {
                let r = plate(&mut p, n, SALVIA);
                rr(&mut p, r, 22, 18, 56, 64, 8, white);
                rr(&mut p, r, 30, 30, 30, 5, 2, rgb(SALVIA));
                for (y, w) in [(44, 40), (54, 34), (64, 22)] { rr(&mut p, r, 30, y, w, 4, 2, rgba(SALVIA, 120)); }
                circ(&mut p, r, 66, 68, 8, rgb(SALVIA));
            }
            AppIcon::Base => {
                let r = plate(&mut p, n, GLICINE);
                rr(&mut p, r, 18, 24, 64, 52, 6, white);
                rr(&mut p, r, 18, 24, 64, 14, 6, rgba(GLICINE, 150));
                for y in [50, 63] { ln(&mut p, r, 22, y, 78, y, 2, rgba(GLICINE, 150)); }
                ln(&mut p, r, 42, 38, 42, 74, 2, rgba(GLICINE, 150));
            }
            AppIcon::Officina => {
                let r = plate(&mut p, n, SABBIA);
                rr(&mut p, r, 18, 22, 46, 46, 6, white);
                for y in [34, 46] { rr(&mut p, r, 24, y, 34, 4, 2, rgba(SABBIA, 150)); }
                ln(&mut p, r, 46, 80, 82, 44, 9, white);
                ln(&mut p, r, 44, 82, 47, 77, 6, rgba(ink, 170));
            }
            AppIcon::Proiettore => {
                // Lo schermo con «avvia», sul blu della sala.
                let r = plate(&mut p, n, LAGO);
                rr(&mut p, r, 16, 24, 68, 44, 6, white);
                shape(&mut p, r, &[Seg::M(43.0, 34.0), Seg::L(61.0, 46.0), Seg::L(43.0, 58.0), Seg::Z], rgb(LAGO));
                rr(&mut p, r, 34, 75, 32, 5, 2, rgba(ink, 150));
            }
            AppIcon::Archivi => {
                // La scatola col coperchio e la linguetta.
                let r = plate(&mut p, n, SABBIA);
                rr(&mut p, r, 20, 36, 60, 44, 5, white);
                rr(&mut p, r, 16, 22, 68, 18, 5, white);
                rr(&mut p, r, 40, 48, 20, 8, 4, rgba(SABBIA, 170));
            }
            AppIcon::Diapason => {
                let r = plate(&mut p, n, GLICINE);
                // Le onde attorno ai rebbi, poi la forchetta.
                for (x, w) in [(20, 70), (80, 70)] {
                    ln(&mut p, r, x, 30, x, 46, 5, rgba(ink, w));
                }
                for x in [36, 64] {
                    ln(&mut p, r, x, 20, x, 46, 9, white);
                }
                shape(&mut p, r, &[Seg::M(31.5, 44.0), Seg::C(31.5, 70.0, 68.5, 70.0, 68.5, 44.0), Seg::L(59.5, 44.0), Seg::C(59.5, 58.0, 40.5, 58.0, 40.5, 44.0), Seg::Z], white);
                ln(&mut p, r, 50, 62, 50, 82, 9, white);
            }
            AppIcon::Moviola => {
                let r = plate(&mut p, n, GLICINE);
                // Due pezzi di pellicola; il secondo si è appena staccato, e nel taglio sta la testina.
                for (x, y, c) in [(16, 27, white), (55, 33, rgba(ink, 150))] {
                    rr(&mut p, r, x, y, 29, 46, 5, c);
                    for i in 0..4 {
                        rr(&mut p, r, x + 6 + i % 2 * 11, y + 6 + i / 2 * 29, 6, 5, 2, rgb(GLICINE));
                    }
                }
                ln(&mut p, r, 50, 24, 50, 86, 5, white);
                circ(&mut p, r, 50, 20, 8, white);
            }
            AppIcon::Documents => {
                let r = plate(&mut p, n, SABBIA);
                shape(&mut p, r, &[Seg::M(31.0, 16.0), Seg::L(56.0, 16.0), Seg::L(75.0, 35.0), Seg::L(75.0, 79.0), Seg::L(70.0, 84.0), Seg::L(30.0, 84.0), Seg::L(25.0, 79.0), Seg::L(25.0, 22.0), Seg::Z], white);
                shape(&mut p, r, &[Seg::M(56.0, 16.0), Seg::L(56.0, 35.0), Seg::L(75.0, 35.0), Seg::Z], rgba(SABBIA, 130));
                for (y, w) in [(46, 32), (57, 32), (68, 20)] { rr(&mut p, r, 34, y, w, 5, 2, rgb(SABBIA)); }
            }
            AppIcon::Fonts => {
                let r = plate(&mut p, n, SABBIA);
                ln(&mut p, r, 18, 72, 33, 28, 8, white);
                ln(&mut p, r, 33, 28, 48, 72, 8, white);
                ln(&mut p, r, 23, 57, 43, 57, 7, white);
                circ(&mut p, r, 66, 60, 15, white);
                circ(&mut p, r, 66, 60, 7, rgb(SABBIA));
                ln(&mut p, r, 78, 48, 78, 72, 7, white);
            }
            AppIcon::Tools => {
                let r = plate(&mut p, n, SALVIA);
                circ(&mut p, r, 50, 50, 32, white);
                shape(&mut p, r, &[Seg::M(67.0, 33.0), Seg::L(57.0, 57.0), Seg::L(43.0, 43.0), Seg::Z], rgb(SALVIA));
                shape(&mut p, r, &[Seg::M(33.0, 67.0), Seg::L(57.0, 57.0), Seg::L(43.0, 43.0), Seg::Z], rgba(SALVIA, 130));
                circ(&mut p, r, 50, 50, 4, white);
            }
            AppIcon::Disks => {
                let r = plate(&mut p, n, ARDESIA);
                rr(&mut p, r, 16, 32, 68, 36, 9, white);
                ln(&mut p, r, 28, 50, 48, 50, 6, rgb(ARDESIA));
                circ(&mut p, r, 70, 50, 5, rgb(ARDESIA));
            }
            AppIcon::Server => {
                let r = plate(&mut p, n, ARDESIA);
                for y in [23, 53] {
                    rr(&mut p, r, 19, y, 62, 24, 7, white);
                    circ(&mut p, r, 32, y + 12, 5, rgb(ARDESIA));
                    ln(&mut p, r, 48, y + 12, 68, y + 12, 5, rgba(ARDESIA, 130));
                }
            }
            AppIcon::Package => {
                let r = plate(&mut p, n, ARDESIA);
                shape(&mut p, r, &[Seg::M(50.0, 16.0), Seg::L(80.0, 31.0), Seg::L(80.0, 69.0), Seg::L(50.0, 84.0), Seg::L(20.0, 69.0), Seg::L(20.0, 31.0), Seg::Z], white);
                for (x0, y0, x1, y1) in [(22, 33, 50, 47), (50, 47, 78, 33), (50, 47, 50, 81)] { ln(&mut p, r, x0, y0, x1, y1, 5, rgb(ARDESIA)); }
            }
            AppIcon::Monitor => {
                let r = plate(&mut p, n, ARDESIA);
                rr(&mut p, r, 15, 21, 70, 58, 9, white);
                for (x0, y0, x1, y1) in [(24, 53, 36, 53), (36, 53, 44, 34), (44, 34, 56, 67), (56, 67, 63, 48), (63, 48, 76, 48)] { ln(&mut p, r, x0, y0, x1, y1, 6, rgb(ARDESIA)); }
            }
            AppIcon::Punto => {
                let r = plate(&mut p, n, GLICINE);
                circ(&mut p, r, 50, 50, 31, white);
                circ(&mut p, r, 50, 50, 23, rgb(GLICINE));
                circ(&mut p, r, 50, 50, 11, white);
            }
            AppIcon::Pkg(k) => {
                match crate::pacchetti::icona_di(k) {
                    // L'icona del pacchetto prende la forma delle altre tessere.
                    Some(b) => {
                        let m = n * 8 / 100;
                        let r = Rect::new(m, m, n - 2 * m, n - 2 * m);
                        p.shadow(r, r.w * 26 / 100, (n / 28).max(1), n / 56, rgba(0, 55));
                        // Una sagoma, che non arriva vicino agli angoli, sta su una tessera di carta.
                        let c = |x: i32, y: i32| b.px[(b.h * y / 100 * b.w + b.w * x / 100) as usize] >> 24 > 200;
                        let sagoma = [(12, 12), (87, 12), (12, 87), (87, 87)].iter().any(|&(x, y)| !c(x, y));
                        if sagoma {
                            p.rrect(r, r.w * 26 / 100, rgb(0xFFFFFF));
                        }
                        p.image(&b, if sagoma { r.inset(r.w / 12) } else { r }, if sagoma { 0 } else { r.w * 26 / 100 });
                    }
                    None => {
                        plate(&mut p, n, pigmento(crate::pacchetti::nome(k), dark));
                    }
                }
                origine(&mut p, n, crate::pacchetti::origine(k));
            }
            AppIcon::Contacts => {
                let r = plate(&mut p, n, LAGO);
                circ(&mut p, r, 50, 38, 14, white);
                rr(&mut p, r, 26, 58, 48, 28, 14, white);
            }
            AppIcon::Editor => {
                let r = plate(&mut p, n, SABBIA);
                for i in 0..5 {
                    rr(&mut p, r, 22, 26 + i * 10, if i == 4 { 30 } else { 50 }, 4, 2, rgba(ink, 200));
                }
                ln(&mut p, r, 60, 74, 82, 30, 8, white);
                ln(&mut p, r, 58, 78, 61, 72, 6, rgba(ink, 170));
            }
            AppIcon::Sheet => {
                let r = plate(&mut p, n, SABBIA);
                rr(&mut p, r, 19, 23, 62, 54, 6, white);
                rr(&mut p, r, 24, 28, 52, 10, 2, rgba(SABBIA, 90));
                for y in [45, 59, 72] { ln(&mut p, r, 24, y, 76, y, 2, rgba(SABBIA, 150)); }
                for x in [41, 58] { ln(&mut p, r, x, 30, x, 72, 2, rgba(SABBIA, 150)); }
            }
            AppIcon::Slides => {
                let r = plate(&mut p, n, SABBIA);
                rr(&mut p, r, 17, 25, 66, 45, 5, white);
                rr(&mut p, r, 23, 31, 54, 31, 2, rgba(SABBIA, 70));
                shape(&mut p, r, &[Seg::M(45.0, 38.0), Seg::L(57.0, 46.0), Seg::L(45.0, 54.0), Seg::Z], rgb(SABBIA));
                ln(&mut p, r, 50, 70, 50, 80, 4, white);
                ln(&mut p, r, 37, 80, 63, 80, 4, white);
            }
            AppIcon::Calendar => {
                let r = plate(&mut p, n, SALVIA);
                rr(&mut p, r, 20, 24, 60, 54, 8, white);
                rr(&mut p, r, 20, 24, 60, 16, 8, rgba(ink, 150));
                rr(&mut p, r, 20, 32, 60, 8, 0, rgba(ink, 150));
                for (x, y) in [(32, 52), (50, 52), (68, 52), (32, 66), (50, 66)] {
                    circ(&mut p, r, x, y, 4, rgb(SALVIA));
                }
                ln(&mut p, r, 34, 18, 34, 30, 5, white);
                ln(&mut p, r, 66, 18, 66, 30, 5, white);
            }
            AppIcon::Mail => {
                let r = plate(&mut p, n, LAGO);
                rr(&mut p, r, 16, 26, 68, 48, 8, white);
                ln(&mut p, r, 22, 34, 50, 56, 5, rgb(LAGO));
                ln(&mut p, r, 78, 34, 50, 56, 5, rgb(LAGO));
            }
            AppIcon::Book => {
                let r = plate(&mut p, n, SABBIA);
                rr(&mut p, r, 24, 18, 52, 64, 6, white);
                rr(&mut p, r, 24, 18, 10, 64, 4, rgba(ink, 150));
                for y in [34, 46, 58] {
                    ln(&mut p, r, 44, y, 68, y, 4, rgb(SABBIA));
                }
            }
            AppIcon::Launchpad => {
                let r = plate(&mut p, n, ARDESIA);
                let cols = [0xC8553D, 0xD9A441, 0x5E9B62, 0x3F5FA8, 0x8A6BB8, 0xD9813B, 0x4F9DB0, 0xC25A7C, 0x5E9B62];
                for (i, c) in cols.iter().enumerate() {
                    let (x, y) = ((i % 3) as i32, (i / 3) as i32);
                    rr(&mut p, r, 22 + x * 20, 22 + y * 20, 15, 15, 4, rgb(*c));
                }
            }
            AppIcon::Trash | AppIcon::TrashFull => {
                // Tessera piena come le altre: il secchio bianco si vede anche sulla carta di giorno.
                let r = plate(&mut p, n, ARDESIA);
                rr(&mut p, r, 24, 22, 52, 8, 3, white);
                rr(&mut p, r, 42, 16, 16, 8, 3, white);
                shape(&mut p, r, &[Seg::M(29.0, 34.0), Seg::L(71.0, 34.0), Seg::L(67.0, 82.0), Seg::L(33.0, 82.0), Seg::Z], white);
                for x in [41, 50, 59] {
                    ln(&mut p, r, x, 42, x, 74, 4, rgb(ARDESIA));
                }
                if ic == AppIcon::TrashFull {
                    circ(&mut p, r, 74, 26, 9, rgb(0xFF6A4D));
                }
            }
            AppIcon::Preview => {
                let r = plate(&mut p, n, GLICINE);
                rr(&mut p, r, 30, 20, 50, 40, 4, rgba(ink, 150));
                rr(&mut p, r, 20, 36, 54, 44, 4, white);
                rr(&mut p, r, 24, 40, 46, 30, 2, rgb(0xE6DEFA));
                shape(&mut p, r, &[Seg::M(24.0, 70.0), Seg::L(38.0, 50.0), Seg::L(48.0, 62.0), Seg::L(56.0, 54.0), Seg::L(70.0, 70.0), Seg::Z], rgb(GLICINE));
            }
            AppIcon::Browser => {
                let r = plate(&mut p, n, LAGO);
                circ(&mut p, r, 50, 50, 30, white);
                circ(&mut p, r, 50, 50, 26, rgb(LAGO));
                shape(&mut p, r, &[Seg::M(50.0, 50.0), Seg::L(66.0, 32.0), Seg::L(56.0, 56.0), Seg::Z], white);
                shape(&mut p, r, &[Seg::M(50.0, 50.0), Seg::L(34.0, 68.0), Seg::L(44.0, 44.0), Seg::Z], rgba(ink, 150));
            }
            AppIcon::Clock => {
                let r = plate(&mut p, n, SALVIA);
                circ(&mut p, r, 50, 50, 32, white);
                for i in 0..12 {
                    let a = i * 1024 / 12;
                    let k = |v: i32| v * r.w / 100;
                    let (cx, cy) = (r.x + k(50), r.y + k(50));
                    let (x0, y0) = (cx + cos1024(a) * k(26) / 1024, cy + sin1024(a) * k(26) / 1024);
                    let (x1, y1) = (cx + cos1024(a) * k(29) / 1024, cy + sin1024(a) * k(29) / 1024);
                    p.line_dev(x0 as f32, y0 as f32, x1 as f32, y1 as f32, k(2).max(1) as f32, rgb(SALVIA));
                }
                ln(&mut p, r, 50, 50, 50, 30, 4, rgb(SALVIA));
                ln(&mut p, r, 50, 50, 64, 58, 4, rgb(SALVIA));
                ln(&mut p, r, 50, 54, 50, 24, 1, rgb(0xC03A20));
                circ(&mut p, r, 50, 50, 3, rgb(0xC03A20));
            }
            AppIcon::Studio => {
                let r = plate(&mut p, n, GLICINE);
                // Controller: corpo, croce direzionale e due pulsanti.
                rr(&mut p, r, 14, 34, 72, 36, 18, white);
                rr(&mut p, r, 24, 48, 20, 8, 2, rgb(GLICINE));
                rr(&mut p, r, 30, 42, 8, 20, 2, rgb(GLICINE));
                circ(&mut p, r, 64, 46, 6, rgb(0xFF6A4D));
                circ(&mut p, r, 74, 56, 6, rgb(0x33C8F5));
            }
            AppIcon::Cards => {
                let r = plate(&mut p, n, SABBIA);
                rr(&mut p, r, 22, 26, 36, 52, 6, rgb(0xF6EEDD));
                rr(&mut p, r, 42, 18, 36, 52, 6, white);
                circ(&mut p, r, 60, 44, 10, rgb(0xC8881F));
            }
            AppIcon::Bricks => {
                let r = plate(&mut p, n, GLICINE);
                for (j, i) in (0..3).flat_map(|j| (0..3).map(move |i| (j, i))) {
                    rr(&mut p, r, 18 + i * 21, 20 + j * 13, 18, 10, 2, white);
                }
                circ(&mut p, r, 52, 66, 6, rgb(0xFF6A4D));
                rr(&mut p, r, 30, 76, 36, 8, 4, white);
            }
            AppIcon::Chess => {
                let r = plate(&mut p, n, SABBIA);
                for j in 0..4 {
                    for i in 0..4 {
                        if (i + j) % 2 == 0 {
                            rr(&mut p, r, 18 + i * 16, 18 + j * 16, 16, 16, 0, rgba(0x7A4A00, 110));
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

/// Il segno del manuale (design/manuale/icone.js) di un simbolo, se c'è.
fn sym_id(s: Sym) -> Option<&'static str> {
    Some(match s {
        Sym::Back => "indietro",
        Sym::Forward => "avanti",
        Sym::Chevron => "avanti",
        Sym::Up => "su",
        Sym::Down => "giu",
        Sym::ChevronDown => "giu",
        Sym::Grid => "vista-griglia",
        Sym::List => "vista-elenco",
        Sym::Columns => "vista-colonne",
        Sym::Search => "cerca",
        Sym::Plus => "aggiungi",
        Sym::Minus => "togli",
        Sym::Close => "chiudi",
        Sym::Play => "riproduci",
        Sym::Pause => "pausa",
        Sym::Next => "successivo",
        Sym::Prev => "precedente",
        Sym::OpenWith => "apri-con",
        Sym::StepBack => "passo-indietro",
        Sym::StepFwd => "passo-avanti",
        Sym::MarkIn => "entrata",
        Sym::MarkOut => "uscita",
        Sym::Shuffle => "casuale",
        Sym::Repeat => "ripeti-brani",
        Sym::Volume => "volume",
        Sym::Wifi => "wifi",
        Sym::WifiSpento => "wifi-assente",
        Sym::Bluetooth => "bluetooth",
        Sym::Mouse => "mouse",
        Sym::Pad => "pad",
        Sym::Cuffie => "cuffie",
        Sym::Passaggio => "passaggio",
        Sym::Telefono => "telefono",
        Sym::Onda => "onda",
        Sym::Battery => "batteria",
        Sym::Moon => "luna",
        Sym::Sun => "sole",
        Sym::Control => "pannello-rapido",
        Sym::Info => "info",
        Sym::Rotate => "aggiorna",
        Sym::Trash => "cestino",
        Sym::Home => "casa",
        Sym::Desktop => "scrivania",
        Sym::Display => "schermo",
        Sym::Doc => "documenti",
        Sym::Download => "scarica",
        Sym::Photo => "immagini",
        Sym::Music => "musica",
        Sym::Film => "filmati",
        Sym::Clock => "orologio",
        Sym::Disk => "disco",
        Sym::Tag => "etichetta",
        Sym::Folder => "cartella",
        Sym::Share => "invia-a",
        Sym::Split => "dividi",
        Sym::Tabs => "schede",
        Sym::Check => "fatto",
        Sym::Alarm => "sveglia",
        Sym::Bell => "campana",
        Sym::Airplane => "aereo",
        Sym::Keyboard => "tastiera",
        Sym::User => "persona",
        Sym::Dock => "orizzonte",
        Sym::Window => "finestra",
        Sym::Spaces => "tavoli",
        Sym::Lock => "blocca",
        Sym::Power => "spegni",
        Sym::Star => "preferito",
        Sym::Slideshow => "presenta",
        Sym::Crop => "ritaglia",
        Sym::Sliders => "regola",
        Sym::Fullscreen => "schermo-intero",
        Sym::ExitFull => "esci-schermo-intero",
        Sym::Eye => "mostra",
        Sym::Cut => "taglia",
        Sym::Copy => "copia",
        Sym::Paste => "incolla",
        Sym::Rename => "rinomina",
        Sym::Edit => "modifica",
        Sym::Undo => "annulla",
        Sym::Redo => "ripeti",
        Sym::Call => "chiama",
        Sym::Hangup => "riaggancia",
        Sym::MicOff => "microfono-spento",
        Sym::Shield => "scudo",
        Sym::Rec => "registra",
        Sym::Mail => "posta",
        Sym::Camera => "fotocamera",
        Sym::BellOff => "silenzio",
        Sym::Zoom => "zoom-avanti",
        Sym::Mute => "muto",
        Sym::VolumeLow => "volume-basso",
        Sym::Gear => "impostazioni",
        Sym::Capture => "cattura",
        Sym::Print => "stampa",
        Sym::Bubble => "messaggio",
        Sym::Lato => "pannello",
        Sym::Ispettore => "ispettore",
        Sym::Sotto => "pannello-sotto",
        Sym::Archivio => "archivio",
        Sym::Tamburo => "tamburo",
        Sym::Chitarra => "chitarra",
        Sym::Basso => "basso",
        Sym::Arco => "arco",
        Sym::Tasti => "tasti",
        Sym::Fiato => "fiato",
        Sym::Voce => "microfono",
        Sym::Coro => "persone",
        Sym::Passi => "passi",
        Sym::Metronomo => "metronomo",
        Sym::Scegli => "scegli",
        Sym::Registra => "registra",
        Sym::Scavalca => "scavalca",
        Sym::Entra => "entra",
        Sym::Esci => "esci",
        Sym::Ferma => "ferma",
        Sym::Vassoio => "vassoio",
        Sym::Invia => "invia",
        Sym::Allega => "allega",
        Sym::Globo => "globo",
        Sym::Chiave => "chiave",
        Sym::Testo => "testo",
        Sym::Tabella => "griglia",
        Sym::Legami => "collegamento",
        Sym::Comandi => "comandi",
        Sym::Rubrica => "contatti",
        Sym::Cruscotto => "cruscotto",
        Sym::Strati => "strati",
        Sym::Processore => "processore",
        Sym::Memoria => "memoria",
        Sym::SchedaGrafica => "scheda-grafica",
        Sym::Avviso => "avviso",
        Sym::Contagocce => "contagocce",
        Sym::Tinta => "tinta",
        Sym::Rispondi => "rispondi",
        _ => return None,
    })
}

/// Disegna un segno (`segni.rs`: griglia 16 in 1/32) in bianco: tratti tondi e pieni.
fn segni(p: &mut Painter, n: i32, d: &[i16]) {
    let k = n as f32 / (16.0 * 32.0);
    let w = (n as f32 / 16.0 * 1.2).max(1.0);
    let c = rgb(0xFFFFFF);
    let mut i = 0;
    while i < d.len() {
        let (t, m) = (d[i], d[i + 1] as usize);
        let pt = |j: usize| (d[i + 2 + 2 * j] as f32, d[i + 3 + 2 * j] as f32);
        if t == 2 {
            let mut v = alloc::vec::Vec::with_capacity(m + 1);
            for j in 0..m {
                let (x, y) = pt(j);
                v.push(if j == 0 { Seg::M(x, y) } else { Seg::L(x, y) });
            }
            v.push(Seg::Z);
            p.path(Rect::new(0, 0, n, n), 512.0, &v, c);
        } else {
            for j in 0..m - 1 + t as usize {
                let ((x0, y0), (x1, y1)) = (pt(j), pt((j + 1) % m));
                p.line_dev(x0 * k, y0 * k, x1 * k, y1 * k, w, c);
            }
        }
        i += 2 + 2 * m;
    }
}

fn render_sym(s: Sym, n: i32) -> Mask {
    let (mut b, mut via) = (Bitmap::new(n, n, 0), Bitmap::default());
    {
        let mut p = Painter::con_alfa(&mut b.px, n, n);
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
        if let Some(d) = sym_id(s).and_then(crate::segni::cerca) {
            segni(&mut p, n, d);
        }
        match s {
            _ if sym_id(s).is_some() => {}
            Sym::Gallery => {
                rbox(&mut p, 10, 12, 80, 52, 8);
                for x in [10, 38, 66] {
                    rr(&mut p, r, x, 74, 24, 14, 4, c);
                }
            }
            Sym::Heart | Sym::HeartFull => {
                let segs = [Seg::M(50.0, 86.0), Seg::C(8.0, 56.0, 8.0, 18.0, 32.0, 16.0), Seg::C(42.0, 15.0, 48.0, 22.0, 50.0, 28.0), Seg::C(52.0, 22.0, 58.0, 15.0, 68.0, 16.0), Seg::C(92.0, 18.0, 92.0, 56.0, 50.0, 86.0), Seg::Z];
                shape(&mut p, r, &segs, c);
                if s == Sym::Heart {
                    let inner = [Seg::M(50.0, 76.0), Seg::C(18.0, 54.0, 18.0, 26.0, 33.0, 25.0), Seg::C(42.0, 24.0, 48.0, 32.0, 50.0, 40.0), Seg::C(52.0, 32.0, 58.0, 24.0, 67.0, 25.0), Seg::C(82.0, 26.0, 82.0, 54.0, 50.0, 76.0), Seg::Z];
                    via = Bitmap::new(n, n, 0);
                    shape(&mut Painter::con_alfa(&mut via.px, n, n), r, &inner, c);
                }
            }
            Sym::Brush => {
                l(&mut p, 82, 12, 44, 60);
                shape(&mut p, r, &[Seg::M(42.0, 56.0), Seg::C(30.0, 54.0, 20.0, 66.0, 20.0, 86.0), Seg::C(40.0, 86.0, 52.0, 76.0, 48.0, 62.0), Seg::Z], c);
            }
            Sym::Dialpad => {
                for i in 0..10 {
                    let (x, y) = if i < 9 { (26 + i % 3 * 24, 14 + i / 3 * 22) } else { (50, 80) };
                    circ(&mut p, r, x, y, 8, c);
                }
            }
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
            Sym::CallIn | Sym::CallOut => {
                let (a, b) = if s == Sym::CallIn { (78, 22) } else { (22, 78) };
                l(&mut p, a, b, 100 - a, 100 - b);
                l(&mut p, 100 - a, 100 - b, 100 - a, 50);
                l(&mut p, 100 - a, 100 - b, 50, 100 - b);
            }
            _ => {}
        }
    }
    // Alfa → maschera, senza la parte da togliere.
    let togli = via.px.iter().copied().chain(core::iter::repeat(0));
    Mask::new(0, 0, n, n, b.px.iter().zip(togli).map(|(p, t)| (p >> 24).saturating_sub(t >> 24) as u8).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_glifo_per_segno() {
        assert_eq!(GLIFI.chars().count(), Sym::Onda as usize + 1);
    }

    #[test]
    fn icone_telefono_messaggi_rubrica_disegnate() {
        let mut icons = Icons::new();
        for ic in [AppIcon::Phone, AppIcon::Messages, AppIcon::Contacts] {
            let b = icons.app(ic, 128);
            assert!(b.px.iter().any(|&p| p >> 24 != 0), "{ic:?} vuota");
        }
    }
}
