//! Interfaccia tra la scrivania e le app: contesto condiviso, richieste, menu, cache miniature.
use crate::art;
use crate::config::Config;
use crate::fs::{Fs, Id, Kind};
use crate::geom::{Color, Rect};
use crate::icons::{AppIcon, Icons, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::theme::Theme;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum AppKind {
    Files,
    Music,
    Preview,
    Terminal,
    Settings,
    Editor,
    Calculator,
    Dictionary,
    /// Haiku Studio: editor di giochi a schermo intero, gestito dal kernel (vedi `Desk::take_external`).
    Studio,
    About,
    /// Dischi: partizioni e volumi a schermo intero, gestito dal kernel come lo studio.
    /// In fondo all'elenco: i numeri delle app salvati nella configurazione non cambiano.
    Disks,
    /// Caratteri: gestore dei font. Fuori da `ALL_APPS` finché non entra nel lanciatore.
    Fonts,
    /// Browser (motore `web`). In fondo: i numeri salvati non cambiano.
    Browser,
    Calendar,
    Clock,
    Contacts,
    Mail,
    /// Posizione, radio e bussola: stessa logica del telefono (`haiku-strumenti`).
    Tools,
    Phone,
    /// Documenti: editor di testo ricco (titoli, allineamento, stili). In fondo: i numeri salvati non cambiano.
    Documents,
    /// Server: servizi, utenti e gruppi. In fondo: i numeri salvati non cambiano.
    Server,
    /// Suite creativa (logica in `suite`). In fondo: i numeri salvati non cambiano.
    Diapason,
    Moviola,
    Biblioteca,
    /// Lumen: sviluppo fotografico professionale. In fondo: i numeri salvati non cambiano.
    Lumen,
    /// Proiettore: lettore e registratore di filmati (come QuickTime). In fondo: i numeri salvati non cambiano.
    Proiettore,
}

pub const ALL_APPS: [AppKind; 24] = [
    AppKind::Browser,
    AppKind::Mail,
    AppKind::Calendar,
    AppKind::Contacts,
    AppKind::Clock,
    AppKind::Files,
    AppKind::Music,
    AppKind::Preview,
    AppKind::Terminal,
    AppKind::Settings,
    AppKind::Editor,
    AppKind::Documents,
    AppKind::Calculator,
    AppKind::Dictionary,
    AppKind::Studio,
    AppKind::Disks,
    AppKind::Tools,
    AppKind::Phone,
    AppKind::Server,
    AppKind::Diapason,
    AppKind::Moviola,
    AppKind::Biblioteca,
    AppKind::Lumen,
    AppKind::Proiettore,
];

impl AppKind {
    pub fn name(self) -> &'static str {
        match self {
            AppKind::Files => "File",
            AppKind::Music => "Musica",
            AppKind::Preview => "Anteprima",
            AppKind::Terminal => "Terminale",
            AppKind::Settings => "Impostazioni",
            AppKind::Editor => "Testo",
            AppKind::Calculator => "Calcolatrice",
            AppKind::Dictionary => "Dizionario",
            AppKind::Studio => "Haiku Studio",
            AppKind::About => "Informazioni",
            AppKind::Disks => "Dischi",
            AppKind::Fonts => "Caratteri",
            AppKind::Browser => "Browser",
            AppKind::Calendar => "Calendario",
            AppKind::Clock => "Orologio",
            AppKind::Contacts => "Contatti",
            AppKind::Mail => "Posta",
            AppKind::Tools => "Strumenti",
            AppKind::Phone => "Telefono",
            AppKind::Documents => "Documenti",
            AppKind::Server => "Server",
            AppKind::Diapason => "Diapason",
            AppKind::Moviola => "Moviola",
            AppKind::Biblioteca => "Biblioteca",
            AppKind::Lumen => "Lumen",
            AppKind::Proiettore => "Proiettore",
        }
    }
    pub fn icon(self) -> AppIcon {
        match self {
            AppKind::Files => AppIcon::Files,
            AppKind::Music => AppIcon::Music,
            AppKind::Preview => AppIcon::Preview,
            AppKind::Terminal => AppIcon::Terminal,
            AppKind::Settings => AppIcon::Settings,
            AppKind::Editor => AppIcon::Editor,
            AppKind::Calculator => AppIcon::Calculator,
            AppKind::Dictionary => AppIcon::Editor,
            AppKind::Studio => AppIcon::Studio,
            AppKind::About => AppIcon::Logo,
            AppKind::Disks => AppIcon::Disk,
            AppKind::Fonts => AppIcon::Editor,
            AppKind::Browser => AppIcon::Browser,
            AppKind::Calendar => AppIcon::Clock,
            AppKind::Clock => AppIcon::Clock,
            AppKind::Contacts => AppIcon::Contacts,
            AppKind::Mail => AppIcon::Messages,
            AppKind::Tools => AppIcon::Settings,
            AppKind::Phone => AppIcon::Phone,
            AppKind::Documents => AppIcon::Editor,
            AppKind::Server => AppIcon::Disk,
            AppKind::Diapason => AppIcon::Diapason,
            AppKind::Moviola => AppIcon::Moviola,
            AppKind::Biblioteca => AppIcon::Biblioteca,
            AppKind::Lumen => AppIcon::Lumen,
            AppKind::Proiettore => AppIcon::Proiettore,
        }
    }
    pub fn from_index(i: u8) -> AppKind {
        ALL_APPS[(i as usize).min(ALL_APPS.len() - 1)]
    }
    /// Parole chiave per la ricerca.
    pub fn keywords(self) -> &'static str {
        match self {
            AppKind::Files => "file finder cartelle archivio dolphin",
            AppKind::Dictionary => "dizionario parole traduzione inglese italiano",
            AppKind::Music => "musica audio video lettore player brani",
            AppKind::Preview => "anteprima visualizzatore immagini",
            AppKind::Terminal => "terminale shell console comandi",
            AppKind::Settings => "impostazioni preferenze sistema aspetto dock",
            AppKind::Editor => "testo editor note scrivere",
            AppKind::Calculator => "calcolatrice conti numeri",
            AppKind::Studio => "studio giochi editor videogiochi mappe kart creature strategia",
            AppKind::About => "informazioni haikuos versione",
            AppKind::Fonts => "caratteri font gestore tipi carattere",
            AppKind::Calendar => "calendario agenda promemoria eventi date mese",
            AppKind::Clock => "orologio ora cronometro timer sveglia",
            AppKind::Contacts => "contatti rubrica numeri telefono persone",
            AppKind::Phone => "telefono chiamate sms messaggi tastierino numeri",
            AppKind::Documents => "documenti word pages docs testo titoli office",
            AppKind::Server => "server nas rete servizi utenti gruppi condivisione cartelle vpn backup cloud synology",
            AppKind::Tools => "strumenti posizione gps mappa radio fm bussola sensori",
            AppKind::Mail => "posta email mail messaggi lettere",
            AppKind::Browser => "browser web internet siti pagine safari firefox chrome navigare",
            AppKind::Disks => "dischi partizioni formatta volumi ssd hdd nvme sata usb raid kintsugi gparted utility disco",
            AppKind::Diapason => "diapason musica comporre brani tracce strumenti chitarra pianoforte tastiera registrare mixer",
            AppKind::Moviola => "moviola video montaggio filmati clip film effetti transizioni",
            AppKind::Biblioteca => "biblioteca libri lettura ebook epub pdf markdown documenti segnalibri manuali",
            AppKind::Proiettore => "proiettore lettore video filmati film quicktime vlc riproduci registra schermo schermata taglia ruota sottotitoli mp4 mkv webm avi mov",
            AppKind::Lumen => "lumen foto sviluppo modifica fotoritocco ritocco raw esposizione colore regolazioni aperture lightroom",
        }
    }
}

/// App che apre un file per tipo (e, per i file veri, per estensione).
pub fn app_for(k: &Kind, name: &str) -> AppKind {
    use crate::fs::{genre, Genre};
    match k {
        Kind::Blob(_) => match genre(name) {
            Genre::Image => AppKind::Lumen,
            Genre::Audio => AppKind::Music,
            Genre::Video => AppKind::Proiettore,
            Genre::Song => AppKind::Diapason,
            Genre::Movie => AppKind::Moviola,
            Genre::Book => AppKind::Biblioteca,
            Genre::Other => AppKind::Preview,
        },
        Kind::Doc if genre(name) == Genre::Book => AppKind::Biblioteca,
        Kind::Folder => AppKind::Files,
        Kind::Image { .. } => AppKind::Preview,
        Kind::Audio { .. } | Kind::Video { .. } => AppKind::Music,
        Kind::Text(_) | Kind::Code(_) => AppKind::Editor,
        Kind::Rich(_) | Kind::Office(_) => AppKind::Documents,
        Kind::App(i) => AppKind::from_index(*i),
        Kind::Doc | Kind::Archive => AppKind::Preview,
    }
}

pub fn file_icon(k: &Kind, name: &str) -> AppIcon {
    match k {
        Kind::Folder => AppIcon::Folder,
        Kind::Image { .. } => AppIcon::Image,
        Kind::Audio { .. } => AppIcon::Audio,
        Kind::Video { .. } => AppIcon::Movie,
        Kind::Text(_) => AppIcon::Text,
        Kind::Code(_) => AppIcon::Code,
        Kind::Rich(_) | Kind::Office(_) => AppIcon::Doc,
        Kind::Archive => {
            if name.ends_with(".bin") || name.ends_with(".iso") {
                AppIcon::Disk
            } else {
                AppIcon::Archive
            }
        }
        Kind::Doc => AppIcon::Doc,
        Kind::App(i) => AppKind::from_index(*i).icon(),
        Kind::Blob(_) => match crate::fs::genre(name) {
            crate::fs::Genre::Image => AppIcon::Image,
            crate::fs::Genre::Audio => AppIcon::Audio,
            crate::fs::Genre::Video => AppIcon::Movie,
            crate::fs::Genre::Song => AppIcon::Diapason,
            crate::fs::Genre::Movie => AppIcon::Moviola,
            crate::fs::Genre::Book => AppIcon::Biblioteca,
            crate::fs::Genre::Other => AppIcon::Doc,
        },
    }
}

/// Richieste delle app alla scrivania.
#[derive(Clone, Debug)]
pub enum Req {
    Open(Id),
    OpenWith(AppKind, Id),
    Launch(AppKind),
    QuickLook(Id),
    Notify { app: AppKind, title: String, body: String },
    CloseMe,
    /// La configurazione è cambiata: ricalcolare tema e sfondo.
    Restyle,
    /// Riproduzione iniziata o fermata (per Centro di controllo).
    NowPlaying,
    /// Nuova password della schermata di blocco (`None` = toglierla).
    SetPassword(Option<String>),
    /// Avvia la registrazione dello schermo intero (come Cmd Maiusc 5).
    ScreenRecord,
}

/// Filmato vero in riproduzione: file, decodifica in avanti, ultima richiesta (w, h, t)
/// e il suo fotogramma (fuori dalla cache).
type Playing = (Id, Option<prisma::video::Movie>, (i32, i32, i32), Bitmap);

/// Cache delle miniature (foto, fotogrammi video, copertine) per (file, larghezza, altezza).
#[derive(Default)]
pub struct Thumbs {
    map: BTreeMap<(Id, i32, i32, i32), Bitmap>,
    movie: Option<Playing>,
    /// Miniature generate (non lette dalla cache): serve a sapere quando salvare la cache.
    pub made: u32,
}

/// Impronta dei parametri che generano la miniatura di `id` (foto, video, copertina generati);
/// `None` per le istantanee e gli altri file (non vanno nella cache su disco).
fn gen_tag(fs: &Fs, id: Id) -> Option<u32> {
    let (k, scene, seed) = match fs.get(id).map(|n| &n.kind)? {
        Kind::Image { scene, seed, cap: 0, .. } => (1u32, *scene as u32, *seed),
        Kind::Video { scene, seed, cap: 0, .. } => (2, *scene as u32, *seed),
        Kind::Audio { seed, .. } => (3, 0, *seed),
        // File vero: impronta di tutto il contenuto, a parole di 8 byte (una modifica in
        // mezzo al file deve cambiare la miniatura). Serve solo a salvare/rileggere la cache.
        Kind::Blob(b) => {
            let w = b.chunks(8).fold(b.len() as u64, |h, c| (h ^ c.iter().fold(0u64, |a, &x| a << 8 | x as u64)).wrapping_mul(0x0000_0100_0000_01B3).rotate_left(23));
            (4, 0, (w ^ w >> 32) as u32)
        }
        _ => return None,
    };
    Some(k | scene << 4 | seed.wrapping_mul(0x9E37_79B1) << 12)
}

impl Thumbs {
    pub fn get(&mut self, fs: &Fs, id: Id, w: i32, h: i32) -> &Bitmap {
        self.frame(fs, id, w, h, 0)
    }

    /// Fotogramma `t` (video; per i filmati veri in passi di 40 ms) o immagine fissa.
    pub fn frame(&mut self, fs: &Fs, id: Id, w: i32, h: i32, t: i32) -> &Bitmap {
        // più delle celle visibili nella griglia più fitta (~570 a 1920×1080)
        if self.map.len() > 1200 {
            self.map.clear();
        }
        let (w, h) = (w.clamp(1, 2400), h.clamp(1, 1600));
        // filmato vero: i fotogrammi grandi (riproduzione) fuori dalla cache, i piccoli
        // (pellicola di Moviola) dentro
        if let Some(Kind::Blob(b)) = fs.get(id).map(|n| &n.kind).filter(|k| k.is_real_video() && t > 0) {
            if w * h > 240 * 135 {
                return self.playing(b, id, w, h, t);
            }
            if !self.map.contains_key(&(id, w, h, t)) {
                let f = self.playing(b, id, w, h, t).clone();
                self.map.insert((id, w, h, t), f);
            }
            return &self.map[&(id, w, h, t)];
        }
        if !self.map.contains_key(&(id, w, h, t)) {
            self.made = self.made.wrapping_add(1);
        }
        self.map.entry((id, w, h, t)).or_insert_with(|| match fs.get(id).map(|n| &n.kind) {
            Some(Kind::Image { cap, .. }) if *cap > 0 => fs.captures.get(*cap as usize - 1).map(|b| b.downscale(w, h)).unwrap_or_default(),
            Some(Kind::Video { cap, frames, .. }) if *cap > 0 => {
                let k = (*cap as usize - 1) + (t / 16).max(0) as usize % (*frames).max(1) as usize;
                fs.captures.get(k).map(|b| b.downscale(w, h)).unwrap_or_default()
            }
            Some(Kind::Image { scene, seed, .. }) => art::photo(*scene, *seed, w, h, 0),
            Some(Kind::Video { scene, seed, .. }) => art::photo(*scene, *seed + 100, w, h, t),
            Some(Kind::Audio { seed, .. }) => art::cover(*seed, w, h),
            Some(Kind::Blob(b)) => {
                let film = || Some(bitmap(prisma::video::Movie::open(b).ok()?.sized(0, w as u32, h as u32)?));
                prisma::image::decode(b).ok().map(|m| bitmap(m).downscale(w, h)).or_else(film).unwrap_or_else(|| Bitmap::new(w, h, 0xFF808080))
            }
            _ => Bitmap::new(w, h, 0xFF808080),
        })
    }

    /// Fotogramma di un filmato vero che sta suonando: uno solo alla volta, decodificato
    /// in avanti dal `Movie` aperto (le miniature, `t` = 0, restano nella cache).
    fn playing(&mut self, b: &[u8], id: Id, w: i32, h: i32, t: i32) -> &Bitmap {
        if self.movie.as_ref().is_none_or(|m| m.0 != id) {
            self.movie = Some((id, prisma::video::Movie::open(b).ok(), (0, 0, -1), Bitmap::new(w, h, 0xFF000000)));
        }
        let m = self.movie.as_mut().unwrap();
        if m.2 != (w, h, t) {
            m.2 = (w, h, t);
            if let Some(i) = m.1.as_mut().and_then(|v| v.sized(t as u64 * 40, w as u32, h as u32)) {
                m.3 = bitmap(i);
            }
        }
        &m.3
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Miniature generate da salvare nella cache su disco: (chiave, immagine).
    pub fn export(&self, fs: &Fs) -> Vec<([u32; 6], &Bitmap)> {
        self.map
            .iter()
            .filter_map(|(&(id, w, h, t), b)| Some(([1, id as u32, w as u32, h as u32, t as u32, gen_tag(fs, id)?], b)))
            .collect()
    }

    /// Rimette una miniatura letta dalla cache, se il file `id` la genera ancora allo stesso modo.
    pub fn import(&mut self, fs: &Fs, key: &[u32; 6], b: Bitmap) -> bool {
        let id = key[1] as Id;
        let ok = key[0] == 1 && gen_tag(fs, id) == Some(key[5]) && b.w == key[2] as i32 && b.h == key[3] as i32;
        if ok && self.map.len() < 260 {
            self.map.insert((id, key[2] as i32, key[3] as i32, key[4] as i32), b);
        }
        ok
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

fn bitmap(i: prisma::Image) -> Bitmap {
    Bitmap { w: i.w as i32, h: i.h as i32, px: i.px }
}

/// Proporzioni (larghezza, altezza) di un file immagine o video.
pub fn aspect(fs: &Fs, id: Id) -> (i32, i32) {
    match fs.get(id).map(|n| &n.kind) {
        Some(Kind::Image { w, h, .. }) => (*w as i32, *h as i32),
        Some(Kind::Video { cap, .. }) if *cap > 0 => fs.captures.get(*cap as usize - 1).map_or((16, 9), |b| (b.w, b.h)),
        Some(Kind::Video { .. }) => (16, 9),
        Some(Kind::Blob(b)) => prisma::probe::probe(b).filter(|i| i.w > 0 && i.h > 0).map_or((1, 1), |i| (i.w as i32, i.h as i32)),
        _ => (1, 1),
    }
}

/// Stato della riproduzione condiviso tra Musica, Centro di controllo e notifiche.
#[derive(Clone, Debug, Default)]
pub struct Media {
    pub track: Option<Id>,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Posizione e durata in ms.
    pub pos: u32,
    pub dur: u32,
    /// Volume 0..=1000.
    pub volume: i32,
    /// Comando dal Centro di controllo: 1 = play/pausa, 2 = successivo, 3 = precedente.
    pub cmd: u8,
    /// Uscita audio comune (Musica, Diapason).
    pub out: crate::audio::Out,
}

pub struct Ctx<'a> {
    pub fs: &'a mut Fs,
    pub media: &'a mut Media,
    pub th: &'a Theme,
    pub cfg: &'a mut Config,
    pub icons: &'a mut Icons,
    pub thumbs: &'a mut Thumbs,
    pub reqs: &'a mut Vec<Req>,
    pub now_ms: u32,
    /// Minuti dal 1/1/2026 (data dei file).
    pub now_min: u32,
    /// Dimensione logica dello schermo.
    pub screen: (i32, i32),
    /// C'è una password per la schermata di blocco.
    pub has_password: bool,
    /// Data e ora locali.
    pub time: crate::desk::Time,
}

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub key: &'static str,
    pub id: u16,
    pub enabled: bool,
    pub checked: bool,
    pub sym: Option<Sym>,
}

impl MenuItem {
    pub fn new(label: &str, key: &'static str, id: u16) -> MenuItem {
        MenuItem { label: label.into(), key, id, enabled: true, checked: false, sym: None }
    }
    pub fn sep() -> MenuItem {
        MenuItem { label: String::new(), key: "", id: 0, enabled: false, checked: false, sym: None }
    }
    pub fn sym(mut self, s: Sym) -> MenuItem {
        self.sym = Some(s);
        self
    }
    pub fn on(mut self, c: bool) -> MenuItem {
        self.checked = c;
        self
    }
    pub fn enabled(mut self, e: bool) -> MenuItem {
        self.enabled = e;
        self
    }
    pub fn is_sep(&self) -> bool {
        self.label.is_empty()
    }
}

pub type Menu = (&'static str, Vec<MenuItem>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cursor {
    Arrow,
    Text,
    Hand,
    ResizeH,
    ResizeV,
    ResizeD1,
    ResizeD2,
}

pub trait App {
    fn kind(&self) -> AppKind;
    fn title(&self, fs: &Fs) -> String;
    /// Dimensione iniziale preferita e minima (q018: ricavata dal contenuto).
    fn size(&self) -> (i32, i32);
    fn min_size(&self) -> (i32, i32) {
        (320, 220)
    }
    /// Larghezza della barra laterale a tutta altezza (0 = nessuna).
    fn sidebar(&self) -> i32 {
        0
    }
    /// L'app disegna la propria barra degli strumenti nella barra del titolo.
    fn has_toolbar(&self) -> bool {
        false
    }
    /// Il contenuto riempie tutta la finestra (come il lettore di QuickTime): la barra del
    /// titolo non occupa spazio, compare sopra l'immagine solo quando `chrome_visible`.
    fn immersive(&self) -> bool {
        false
    }
    /// Solo con `immersive`: la barra del titolo e i semafori sono visibili adesso.
    fn chrome_visible(&self) -> bool {
        true
    }
    /// Colore della barra del titolo, se l'app la vuole diversa dalla finestra
    /// (presentazione nera, In riproduzione tinta).
    fn bar(&self) -> Option<Color> {
        None
    }
    /// Un foglio modale è aperto: la scrivania scurisce anche la barra del titolo.
    fn modal(&self) -> bool {
        false
    }
    /// Disegna la barra degli strumenti fusa nella barra del titolo (q001).
    fn toolbar(&mut self, _cx: &mut Ctx, _p: &mut Painter, _r: Rect) {}
    /// Clic nella barra degli strumenti: true se consumato (altrimenti trascina la finestra).
    fn toolbar_down(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) -> bool {
        false
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool);
    fn down(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, _clicks: u8, _m: Mods) {}
    fn drag(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {}
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {}
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Arrow
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, _d: i32) {}
    fn key(&mut self, _cx: &mut Ctx, _k: Key, _m: Mods) -> bool {
        false
    }
    /// Avanza le animazioni. True se serve ridisegnare.
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        false
    }
    /// Menu dell'app nella barra (dopo il menu con il nome dell'app).
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        Vec::new()
    }
    fn menu(&mut self, _cx: &mut Ctx, _id: u16) {}
    /// Menu contestuale al clic destro in (x, y).
    fn context(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) -> Option<Vec<MenuItem>> {
        None
    }
    /// Porta l'app a una sezione (es. pannello delle Impostazioni).
    fn goto(&mut self, _what: &str) {}
    /// File selezionato (per l'anteprima rapida con Spazio).
    fn selected(&self) -> Option<Id> {
        None
    }
    /// Il fuoco è in un campo di testo (i tasti non vanno alle scorciatoie a lettera singola).
    fn typing(&self) -> bool {
        false
    }
}
