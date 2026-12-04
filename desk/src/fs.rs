//! File system della scrivania (in memoria): cartelle, tipi di file con metadati, etichette
//! colorate, cestino con ripristino, ricerca. Le app leggono da qui; il disco reale si monta
//! sotto `/Volumi` quando il kernel lo fornisce.
use crate::art::Scene;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub type Id = usize;
pub const ROOT: Id = 0;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Folder,
    /// `cap` > 0: istantanea dello schermo (`Fs::captures[cap - 1]`), altrimenti foto generata.
    Image { scene: Scene, seed: u32, w: u32, h: u32, cap: u32 },
    Audio { title: String, artist: String, album: String, secs: u32, seed: u32 },
    /// `cap` > 0: registrazione dello schermo, `frames` fotogrammi da `Fs::captures[cap - 1]`.
    Video { scene: Scene, seed: u32, secs: u32, cap: u32, frames: u32 },
    Text(String),
    Code(String),
    /// Documento di Documenti (formato nativo, vedi `apps::documents`).
    Rich(String),
    /// Pacchetto Office (docx o odt) esportato da Documenti.
    Office(Vec<u8>),
    Doc,
    Archive,
    App(u8),
    /// File vero: i suoi byte. Il genere si ricava dall'estensione (`genre`), il formato
    /// dal contenuto (`prisma::probe`).
    Blob(Vec<u8>),
}

impl Kind {
    /// File vero che contiene un'immagine decodificabile.
    pub fn is_real_image(&self) -> bool {
        matches!(self, Kind::Blob(b) if prisma::image::sniff(b).is_some())
    }
    /// File vero in un contenitore video (MP4, MKV/WebM, AVI, IVF, Y4M...), non solo audio.
    pub fn is_real_video(&self) -> bool {
        matches!(self, Kind::Blob(b) if prisma::container::sniff(b).is_some() && prisma::audio::sniff(b).is_none())
    }
}

/// Genere di un file vero, dall'estensione.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Genre {
    Image,
    Audio,
    Video,
    /// Brano di Diapason.
    Song,
    /// Progetto di Moviola.
    Movie,
    /// Libro o documento da leggere in Biblioteca.
    Book,
    Other,
}

pub fn genre(name: &str) -> Genre {
    // si chiama a ogni fotogramma per ogni file in elenco: niente allocazioni
    let ext = name.rsplit_once('.').map_or("", |e| e.1);
    let is = |l: &[&str]| l.iter().any(|x| x.eq_ignore_ascii_case(ext));
    if is(&["png", "jpg", "jpeg", "gif", "bmp", "qoi", "tga", "ppm", "pgm", "pam", "webp", "ico"]) {
        Genre::Image
    } else if is(&["wav", "flac", "aif", "aiff", "mp3", "ogg", "opus", "m4a"]) {
        Genre::Audio
    } else if is(&["mp4", "m4v", "mkv", "webm", "avi", "mov", "ogv"]) {
        Genre::Video
    } else if is(&["diapason"]) {
        Genre::Song
    } else if is(&["moviola"]) {
        Genre::Movie
    } else if is(&["pdf", "epub", "md", "cbz", "cbr", "cb7"]) {
        Genre::Book
    } else {
        Genre::Other
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub kind: Kind,
    pub parent: Id,
    pub size: u64,
    /// Minuti dal 1/1/2026.
    pub mtime: u32,
    /// Etichette colorate (bit 0..7: rosso, arancio, giallo, verde, blu, viola, grigio).
    pub tags: u8,
    pub fav: bool,
    /// Cartella d'origine se nel cestino.
    pub from: Option<Id>,
}

impl Node {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Folder
    }
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Folder => "Cartella",
            Kind::Image { .. } => "Immagine",
            Kind::Audio { .. } => "Audio",
            Kind::Video { .. } => "Filmato",
            Kind::Text(_) => "Testo",
            Kind::Code(_) => "Codice sorgente",
            Kind::Rich(_) => "Documento",
            Kind::Office(_) => "Documento Office",
            Kind::Doc => "Documento",
            Kind::Archive => "Archivio",
            Kind::App(_) => "Applicazione",
            Kind::Blob(_) => match genre(&self.name) {
                Genre::Image => "Immagine",
                Genre::Audio => "Audio",
                Genre::Video => "Filmato",
                Genre::Song => "Brano di Diapason",
                Genre::Movie => "Progetto di Moviola",
                Genre::Book => "Libro",
                Genre::Other => "Documento",
            },
        }
    }
}

pub const TAGS: [(u32, &str); 7] = [
    (0xFF453A, "Rosso"),
    (0xFF9F0A, "Arancio"),
    (0xFFD60A, "Giallo"),
    (0x32D74B, "Verde"),
    (0x0A84FF, "Blu"),
    (0xBF5AF2, "Viola"),
    (0x8E8E93, "Grigio"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Name,
    Date,
    Size,
    Kind,
}

pub struct Fs {
    nodes: Vec<Option<Node>>,
    pub home: Id,
    pub desktop: Id,
    pub docs: Id,
    pub downloads: Id,
    pub pictures: Id,
    pub music: Id,
    pub movies: Id,
    pub apps: Id,
    pub trash: Id,
    /// Istantanee e fotogrammi delle registrazioni dello schermo.
    pub captures: Vec<crate::paint::Bitmap>,
    /// Ultimi file aperti (più recenti in fondo).
    pub recents: Vec<Id>,
    /// Contatore di modifiche: le viste lo confrontano per aggiornarsi.
    pub gen: u32,
}

/// Formatta una dimensione in byte ("1,2 MB").
pub fn human_size(n: u64) -> String {
    let units = ["byte", "KB", "MB", "GB"];
    let mut v = n * 10;
    let mut u = 0;
    while v >= 10_000 && u < 3 {
        v /= 1000;
        u += 1;
    }
    if u == 0 {
        return alloc::format!("{} byte", n);
    }
    if v >= 1000 {
        alloc::format!("{} {}", v / 10, units[u])
    } else {
        alloc::format!("{},{} {}", v / 10, v % 10, units[u])
    }
}

pub const MONTHS: [&str; 12] = ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];
pub const MONTHS_LONG: [&str; 12] = ["Gennaio", "Febbraio", "Marzo", "Aprile", "Maggio", "Giugno", "Luglio", "Agosto", "Settembre", "Ottobre", "Novembre", "Dicembre"];
const DAYS_IN: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// (giorno, mese 0..11, anno, ora, minuto) da minuti dal 1/1/2026.
pub fn date_of(mins: u32) -> (u32, u32, u32, u32, u32) {
    let mut days = mins / 1440;
    let rem = mins % 1440;
    let mut y = 2026;
    loop {
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let n = if leap { 366 } else { 365 };
        if days < n {
            break;
        }
        days -= n;
        y += 1;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let mut m = 0;
    loop {
        let n = DAYS_IN[m as usize] + if m == 1 && leap { 1 } else { 0 };
        if days < n {
            break;
        }
        days -= n;
        m += 1;
    }
    (days + 1, m, y, rem / 60, rem % 60)
}

/// Minuti dal 1/1/2026 per una data.
pub fn mins_of(day: u32, month0: u32, year: u32, h: u32, m: u32) -> u32 {
    let mut days = 0;
    for y in 2026..year {
        days += if y % 4 == 0 { 366 } else { 365 };
    }
    let leap = year % 4 == 0;
    for k in 0..month0.min(11) {
        days += DAYS_IN[k as usize] + if k == 1 && leap { 1 } else { 0 };
    }
    days += day.max(1) - 1;
    days * 1440 + h * 60 + m
}

pub fn date_str(mins: u32, now: u32) -> String {
    let (d, m, y, h, mi) = date_of(mins);
    let (nd, nm, ny, _, _) = date_of(now);
    if (d, m, y) == (nd, nm, ny) {
        alloc::format!("Oggi, {:02}:{:02}", h, mi)
    } else if now >= 1440 && date_of(now - 1440).0 == d && date_of(now - 1440).1 == m {
        alloc::format!("Ieri, {:02}:{:02}", h, mi)
    } else {
        alloc::format!("{} {} {}, {:02}:{:02}", d, MONTHS[m as usize], y, h, mi)
    }
}

/// PNG 320×200: sfumatura diagonale dal blu del logo al rosa del tramonto.
fn demo_png() -> Vec<u8> {
    let mut img = prisma::Image::new(320, 200);
    for (i, p) in img.px.iter_mut().enumerate() {
        let (x, y) = ((i % 320) as u32, (i / 320) as u32);
        let t = (x * 2 + y * 3) * 255 / (319 * 2 + 199 * 3);
        *p = 0xFF00_0000 | (0x1B + (0xE0 - 0x1B) * t / 255) << 16 | (0x2A + (0x7A - 0x2A) * t / 255) << 8 | (0x4A + (0x5F - 0x4A) * t / 255);
    }
    prisma::image::encode(&img, prisma::image::Format::Png, 10).unwrap_or_default()
}

/// Brano d'esempio per Diapason: arpeggio di Do, Fa e Sol, poi la melodia.
const PRIMA: &str = "bpm 108\n0 2 60 96\n2 2 64 80\n4 2 67 80\n6 2 72 90\n8 2 65 96\n10 2 69 80\n12 2 72 80\n14 2 77 90\n16 2 67 96\n18 2 71 80\n20 2 74 80\n22 2 79 90\n24 8 72 110\n24 8 64 70\n";
/// Sequenza d'esempio per Moviola (filmati della cartella Filmati).
const VACANZE: &str = "Onde.mp4\t2000\t14000\nTramonto sul mare.mp4\t0\t9000\nAurora boreale.mp4\t5000\t20000\n";
/// Libro d'esempio per Biblioteca.
const QUADERNO: &str = "# Il quaderno\n\n## I. Il treno delle sei\n\nIl quaderno era rimasto sul sedile di fronte, con la copertina blu un po' consumata agli angoli e un elastico che non teneva più niente. Marta lo notò soltanto a Bologna, quando il vagone si svuotò di colpo e restò lei sola, con il rumore regolare delle rotaie e la luce bassa di novembre che entrava di traverso dai finestrini.\n\nNon c'era un nome sulla prima pagina. C'era invece una data, scritta con cura, e sotto una riga sola: \"Tre cose belle al giorno, anche piccole, anche storte.\"\n\n## II. Le cose piccole\n\nLe pagine seguivano tutte lo stesso schema. Tre righe, a volte quattro, mai di più. Il caffè bevuto in piedi al bancone, caldo al punto giusto. Un bambino che salutava il treno dal passaggio a livello. La neve vista dall'alto, sulle cime, mentre in pianura pioveva.\n\nMarta lesse piano, come si legge una lettera che non è indirizzata a noi. Alcune righe erano allegre, altre stanche, qualcuna cancellata e riscritta. In una pagina di febbraio c'era scritto soltanto: \"Oggi niente. Domani di più.\" E il giorno dopo, infatti, le righe erano cinque.\n\n## III. La fermata\n\nA Firenze il treno rallentò e Marta chiuse il quaderno. Pensò di lasciarlo al capotreno, poi di portarlo all'ufficio oggetti smarriti, poi di non fare niente. Alla fine lo tenne sulle ginocchia fino all'ultima stazione, senza aprirlo più.\n\nScendendo, lo consegnò allo sportello. L'impiegato le chiese se sapeva di chi fosse. Lei disse di no, e mentre lo diceva si accorse che non era del tutto vero: sapeva come quella persona guardava le cose, e forse era abbastanza.\n\n## IV. Tre righe\n\nQuella sera, a casa, Marta prese un quaderno qualsiasi dal cassetto della scrivania. Scrisse la data in alto, con cura, e poi si fermò a lungo con la penna sospesa.\n\nLa prima riga fu facile: il treno, la luce di traverso. La seconda le costò un po' di più. La terza la scrisse il mattino dopo, al bancone, con il caffè caldo al punto giusto.\n";

/// FLAC stereo di 2 s: La a 440 Hz che sfuma (seno per ricorrenza, niente libm).
fn demo_flac() -> Vec<u8> {
    let (rate, n) = (44100u32, 88200usize);
    let w = 2.0 * core::f32::consts::PI * 440.0 / rate as f32;
    let k = 2.0 * (1.0 - w * w / 2.0 + w * w * w * w / 24.0);
    let (mut a, mut b) = (0f32, -w);
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let s = (a * 12000.0 * (n - i) as f32 / n as f32) as i16;
        data.extend_from_slice(&[s, s / 2]);
        (a, b) = (k * a - b, a);
    }
    prisma::audio::encode(&prisma::Pcm { rate, channels: 2, data }, prisma::audio::Format::Flac).unwrap_or_default()
}

impl Default for Fs {
    fn default() -> Self {
        Self::new()
    }
}

impl Fs {
    pub fn empty() -> Fs {
        let root = Node { name: "HaikuOS".into(), kind: Kind::Folder, parent: ROOT, size: 0, mtime: 0, tags: 0, fav: false, from: None };
        Fs { nodes: alloc::vec![Some(root)], home: 0, desktop: 0, docs: 0, downloads: 0, pictures: 0, music: 0, movies: 0, apps: 0, trash: 0, recents: Vec::new(), captures: Vec::new(), gen: 0 }
    }

    /// File system di esempio: cartelle dell'utente con foto, musica, filmati e documenti.
    pub fn new() -> Fs {
        let mut fs = Fs::empty();
        let now = mins_of(1, 11, 2026, 10, 0);
        let utenti = fs.mk(ROOT, "Utenti", now - 90 * 1440);
        fs.apps = fs.mk(ROOT, "Applicazioni", now - 30 * 1440);
        let sys = fs.mk(ROOT, "Sistema", now - 60 * 1440);
        fs.mk(ROOT, "Volumi", now - 60 * 1440);
        fs.home = fs.mk(utenti, "utente", now - 90 * 1440);
        let h = fs.home;
        fs.desktop = fs.mk(h, "Scrivania", now - 60);
        fs.docs = fs.mk(h, "Documenti", now - 3 * 60);
        fs.downloads = fs.mk(h, "Download", now - 26 * 60);
        fs.pictures = fs.mk(h, "Immagini", now - 2 * 1440);
        fs.music = fs.mk(h, "Musica", now - 5 * 1440);
        fs.movies = fs.mk(h, "Filmati", now - 9 * 1440);
        fs.trash = fs.mk(h, ".Cestino", now - 1440);
        for (i, n) in ["File", "Foto", "Musica", "Anteprima", "Terminale", "Impostazioni", "Testo", "Calcolatrice"].iter().enumerate() {
            fs.add(fs.apps, n, Kind::App(i as u8), 2_400_000 + i as u64 * 310_000, now - 30 * 1440);
        }
        fs.add(sys, "kernel.bin", Kind::Archive, 1_079_264, now - 2 * 1440);
        fs.add(sys, "haiku.conf", Kind::Text("tema = automatico\naccento = blu\ndock = fluttuante\nspazi = 3\n".into()), 64, now - 2 * 1440);

        // Foto: una cartella per album e file sciolti, date sparse negli ultimi mesi.
        let names = [
            ("Dolomiti", Scene::Mountains),
            ("Spiaggia", Scene::Beach),
            ("Bosco", Scene::Forest),
            ("Milano di notte", Scene::City),
            ("Prato fiorito", Scene::Flowers),
            ("Aurora", Scene::Aurora),
            ("Dune", Scene::Dunes),
            ("Tramonto", Scene::Sunset),
        ];
        let viaggi = fs.mk(fs.pictures, "Viaggi", now - 20 * 1440);
        for i in 0..24u32 {
            let (n, sc) = names[(i as usize * 3 + i as usize / 8) % names.len()];
            let parent = if i % 3 == 0 { viaggi } else { fs.pictures };
            let name = alloc::format!("{} {}.jpg", n, i + 1);
            let t = now - (i * 4 + (i % 5) * 13) * 1440 - i * 77;
            let id = fs.add(parent, &name, Kind::Image { scene: sc, seed: i, w: 4032, h: 3024, cap: 0 }, 2_100_000 + (i as u64 * 173_311) % 2_400_000, t);
            if i % 7 == 2 {
                fs.node_mut(id).fav = true;
            }
            if i % 9 == 4 {
                fs.node_mut(id).tags = 1 << 4;
            }
        }
        // Musica.
        let tracks = [
            ("Haiku d'inverno", "Trio Aurora", "Stagioni"),
            ("Neve sul lago", "Trio Aurora", "Stagioni"),
            ("Ciliegi", "Mare Calmo", "Primavera"),
            ("Vento di marzo", "Mare Calmo", "Primavera"),
            ("Luce lenta", "Orsa Minore", "Notturni"),
            ("Faro", "Orsa Minore", "Notturni"),
            ("Treno delle sei", "Città Aperta", "Pendolari"),
            ("Pioggia sui tetti", "Città Aperta", "Pendolari"),
            ("Cinque sette cinque", "Trio Aurora", "Stagioni"),
            ("Ultima corsa", "Città Aperta", "Pendolari"),
        ];
        for (i, (t, a, al)) in tracks.iter().enumerate() {
            let album = match fs.lookup(fs.music, al) {
                Some(x) => x,
                None => fs.mk(fs.music, al, now - 40 * 1440),
            };
            let secs = 150 + (i as u32 * 37) % 140;
            fs.add(
                album,
                &alloc::format!("{:02} {}.flac", i % 4 + 1, t),
                Kind::Audio { title: t.to_string(), artist: a.to_string(), album: al.to_string(), secs, seed: (i % 7) as u32 },
                secs as u64 * 110_000,
                now - (40 + i as u32) * 1440,
            );
        }
        // Filmati.
        for (i, (n, sc)) in [("Onde", Scene::Beach), ("Aurora boreale", Scene::Aurora), ("Tramonto sul mare", Scene::Sunset), ("Città che dorme", Scene::City)].iter().enumerate() {
            fs.add(fs.movies, &alloc::format!("{}.mp4", n), Kind::Video { scene: *sc, seed: i as u32, secs: 45 + i as u32 * 30, cap: 0, frames: 0 }, 24_000_000 + i as u64 * 9_000_000, now - (9 + i as u32 * 6) * 1440);
        }
        // Documenti.
        let progetti = fs.mk(fs.docs, "Progetti", now - 8 * 1440);
        fs.add(fs.docs, "Leggimi.txt", Kind::Text(LEGGIMI.into()), LEGGIMI.len() as u64, now - 3 * 60);
        fs.add(fs.docs, "Lista della spesa.txt", Kind::Text("- pane\n- latte\n- arance\n- caffè\n".into()), 38, now - 2 * 1440);
        fs.add(fs.docs, "Bilancio 2026.ods", Kind::Doc, 48_210, now - 6 * 1440);
        fs.add(fs.docs, "Presentazione.odp", Kind::Doc, 1_820_000, now - 12 * 1440);
        fs.add(progetti, "main.rs", Kind::Code(MAIN_RS.into()), MAIN_RS.len() as u64, now - 8 * 1440);
        fs.add(progetti, "note.md", Kind::Text("# Note\n\nIl monolite fa solo quattro cose:\nconta, verifica, smista, concede.\n".into()), 92, now - 9 * 1440);
        fs.add(fs.downloads, "haiku-0.4.iso", Kind::Archive, 21_400_000, now - 26 * 60);
        fs.add(fs.downloads, "manuale.pdf", Kind::Doc, 3_400_000, now - 4 * 1440);
        fs.add(fs.downloads, "foto-gruppo.jpg", Kind::Image { scene: Scene::Flowers, seed: 41, w: 3000, h: 2000, cap: 0 }, 1_900_000, now - 26 * 60);
        // Scrivania.
        fs.add(fs.desktop, "Benvenuto.txt", Kind::Text(BENVENUTO.into()), BENVENUTO.len() as u64, now - 60);
        fs.add(fs.desktop, "Cartolina.jpg", Kind::Image { scene: Scene::Sunset, seed: 3, w: 2400, h: 1600, cap: 0 }, 1_200_000, now - 2 * 60);
        // File veri, fatti dai codificatori di prisma: le app li decodificano davvero.
        let png = demo_png();
        fs.add(fs.pictures, "Sfumatura.png", Kind::Blob(png.clone()), png.len() as u64, now - 30);
        let flac = demo_flac();
        fs.add(fs.music, "La 440.flac", Kind::Blob(flac.clone()), flac.len() as u64, now - 30);
        // Documenti delle app della suite (stessi formati del server MCP).
        for (dir, name, t) in [(fs.music, "Prima.diapason", PRIMA), (fs.movies, "Vacanze.moviola", VACANZE), (fs.docs, "Il quaderno.md", QUADERNO)] {
            fs.add(dir, name, Kind::Blob(t.as_bytes().to_vec()), t.len() as u64, now - 20);
        }
        // Fumetti e una rivista d'esempio per Biblioteca: archivi CBZ veri, una cartella di
        // immagini (webtoon), un PDF di pagine. Le date fanno le «Novità».
        for (k, (p, b)) in suite::biblioteca::comics::DEMO.iter().enumerate() {
            let (mut dir, mut parts) = (fs.docs, p.trim_end_matches('/').split('/').peekable());
            let when = now - [9, 2, 20, 5, 1][k % 5] * 1440;
            while let Some(name) = parts.next() {
                if parts.peek().is_none() && !p.ends_with('/') {
                    fs.add(dir, name, Kind::Blob(b.to_vec()), b.len() as u64, when);
                    break;
                }
                dir = fs.lookup(dir, name).unwrap_or_else(|| fs.mk(dir, name, when));
            }
            if p.ends_with('/') {
                for (name, img) in suite::biblioteca::comics::unpack(b) {
                    let n = img.len() as u64;
                    fs.add(dir, &name, Kind::Blob(img), n, when);
                }
            }
        }
        let t = fs.lookup(fs.docs, "Leggimi.txt").unwrap();
        fs.node_mut(t).tags = 1;
        fs.gen = 0;
        fs
    }

    fn mk(&mut self, parent: Id, name: &str, t: u32) -> Id {
        self.add(parent, name, Kind::Folder, 0, t)
    }

    pub fn add(&mut self, parent: Id, name: &str, kind: Kind, size: u64, mtime: u32) -> Id {
        self.nodes.push(Some(Node { name: name.into(), kind, parent, size, mtime, tags: 0, fav: false, from: None }));
        self.gen += 1;
        self.nodes.len() - 1
    }

    pub fn get(&self, id: Id) -> Option<&Node> {
        self.nodes.get(id).and_then(|n| n.as_ref())
    }
    pub fn node(&self, id: Id) -> &Node {
        self.get(id).expect("nodo")
    }
    pub fn node_mut(&mut self, id: Id) -> &mut Node {
        self.gen += 1;
        self.nodes[id].as_mut().expect("nodo")
    }
    pub fn exists(&self, id: Id) -> bool {
        self.get(id).is_some()
    }

    /// Byte di un file vero (`Kind::Blob`).
    pub fn bytes(&self, id: Id) -> Option<&[u8]> {
        match &self.get(id)?.kind {
            Kind::Blob(b) => Some(b),
            _ => None,
        }
    }

    /// Testo di un file: testi, codice o file veri in UTF-8.
    pub fn text(&self, id: Id) -> Option<&str> {
        match &self.get(id)?.kind {
            Kind::Text(t) | Kind::Code(t) => Some(t),
            Kind::Blob(b) => core::str::from_utf8(b).ok(),
            _ => None,
        }
    }

    /// Riscrive un file vero (i documenti delle app si salvano così).
    pub fn write(&mut self, id: Id, b: Vec<u8>) {
        let n = self.node_mut(id);
        n.size = b.len() as u64;
        n.kind = Kind::Blob(b);
    }

    pub fn children(&self, dir: Id) -> Vec<Id> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| *i != ROOT && n.as_ref().map_or(false, |n| n.parent == dir && !n.name.starts_with('.')))
            .map(|(i, _)| i)
            .collect()
    }

    /// Figli ordinati: cartelle prima (per nome) poi il criterio scelto.
    pub fn sorted(&self, dir: Id, by: Sort, desc: bool) -> Vec<Id> {
        let mut v = if dir == self.trash { self.trash_items() } else { self.children(dir) };
        v.sort_by(|&a, &b| {
            let (na, nb) = (self.node(a), self.node(b));
            let fa = !na.is_dir();
            let fb = !nb.is_dir();
            let ord = match by {
                Sort::Name => cmp_name(&na.name, &nb.name),
                Sort::Date => na.mtime.cmp(&nb.mtime),
                Sort::Size => self.size(a).cmp(&self.size(b)),
                Sort::Kind => na.type_name().cmp(nb.type_name()).then(cmp_name(&na.name, &nb.name)),
            };
            let ord = if desc { ord.reverse() } else { ord };
            if by == Sort::Name { fa.cmp(&fb).then(ord) } else { ord }
        });
        v
    }

    pub fn trash_items(&self) -> Vec<Id> {
        self.nodes.iter().enumerate().filter(|(_, n)| n.as_ref().map_or(false, |n| n.parent == self.trash && self.trash != 0)).map(|(i, _)| i).collect()
    }

    /// Dimensione (somma per le cartelle).
    pub fn size(&self, id: Id) -> u64 {
        let n = self.node(id);
        if n.is_dir() {
            self.children(id).iter().map(|&c| self.size(c)).sum()
        } else {
            n.size
        }
    }

    pub fn count(&self, dir: Id) -> usize {
        self.children(dir).len()
    }

    pub fn lookup(&self, dir: Id, name: &str) -> Option<Id> {
        self.nodes.iter().enumerate().find(|(i, n)| *i != ROOT && n.as_ref().map_or(false, |n| n.parent == dir && n.name == name)).map(|(i, _)| i)
    }

    /// Percorso a partire da una cartella, risolve `..` e `~`.
    pub fn resolve(&self, cwd: Id, path: &str) -> Option<Id> {
        let mut cur = if path.starts_with('/') { ROOT } else { cwd };
        for part in path.split('/') {
            match part {
                "" | "." => {}
                "~" => cur = self.home,
                ".." => cur = self.node(cur).parent,
                p => cur = self.lookup(cur, p)?,
            }
        }
        Some(cur)
    }

    /// Catena dalla radice a `id` (inclusi).
    pub fn chain(&self, id: Id) -> Vec<Id> {
        let mut v = Vec::new();
        let mut c = id;
        while self.exists(c) {
            v.push(c);
            if c == ROOT {
                break;
            }
            c = self.node(c).parent;
        }
        v.reverse();
        v
    }

    pub fn path(&self, id: Id) -> String {
        if id == ROOT {
            return "/".into();
        }
        let mut s = String::new();
        for c in self.chain(id).iter().skip(1) {
            s.push('/');
            s.push_str(&self.node(*c).name);
        }
        s
    }

    /// Nome visibile per le cartelle speciali.
    pub fn display_name(&self, id: Id) -> String {
        if id == self.trash {
            return "Cestino".into();
        }
        self.node(id).name.clone()
    }

    pub fn is_within(&self, id: Id, anc: Id) -> bool {
        let mut c = id;
        loop {
            if c == anc {
                return true;
            }
            if c == ROOT || !self.exists(c) {
                return false;
            }
            c = self.node(c).parent;
        }
    }

    /// Nome libero nella cartella: "nome", "nome 2", "nome 3", …
    pub fn free_name(&self, dir: Id, base: &str) -> String {
        if self.lookup(dir, base).is_none() {
            return base.into();
        }
        let (stem, ext) = match base.rfind('.') {
            Some(i) if i > 0 => (&base[..i], &base[i..]),
            _ => (base, ""),
        };
        for k in 2.. {
            let n = alloc::format!("{} {}{}", stem, k, ext);
            if self.lookup(dir, &n).is_none() {
                return n;
            }
        }
        unreachable!()
    }

    pub fn mkdir(&mut self, dir: Id, base: &str, now: u32) -> Id {
        let n = self.free_name(dir, base);
        self.add(dir, &n, Kind::Folder, 0, now)
    }

    pub fn rename(&mut self, id: Id, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if name.is_empty() || name.contains('/') {
            return Err("Nome non valido");
        }
        let p = self.node(id).parent;
        if let Some(o) = self.lookup(p, name) {
            if o != id {
                return Err("Esiste già un elemento con questo nome");
            }
        }
        self.node_mut(id).name = name.into();
        Ok(())
    }

    /// Sposta nel cestino ricordando l'origine.
    pub fn trash_it(&mut self, id: Id) {
        if id == ROOT || id == self.trash || self.node(id).parent == self.trash {
            return;
        }
        let from = self.node(id).parent;
        let n = self.free_name(self.trash, &self.node(id).name.clone());
        let t = self.trash;
        let node = self.node_mut(id);
        node.from = Some(from);
        node.parent = t;
        node.name = n;
    }

    pub fn restore(&mut self, id: Id) {
        if let Some(from) = self.node(id).from {
            let dir = if self.exists(from) { from } else { self.home };
            let n = self.free_name(dir, &self.node(id).name.clone());
            let node = self.node_mut(id);
            node.parent = dir;
            node.from = None;
            node.name = n;
        }
    }

    pub fn empty_trash(&mut self) -> usize {
        let items = self.trash_items();
        let k = items.len();
        for id in items {
            self.remove(id);
        }
        k
    }

    fn remove(&mut self, id: Id) {
        for c in self.all_children(id) {
            self.remove(c);
        }
        self.nodes[id] = None;
        self.recents.retain(|&r| r != id);
        self.gen += 1;
    }

    fn all_children(&self, id: Id) -> Vec<Id> {
        self.nodes.iter().enumerate().filter(|(i, n)| *i != ROOT && n.as_ref().map_or(false, |n| n.parent == id)).map(|(i, _)| i).collect()
    }

    pub fn move_to(&mut self, id: Id, dir: Id) -> Result<(), &'static str> {
        if id == ROOT || self.is_within(dir, id) {
            return Err("Una cartella non può finire dentro se stessa");
        }
        if !self.node(dir).is_dir() {
            return Err("La destinazione non è una cartella");
        }
        let n = self.free_name(dir, &self.node(id).name.clone());
        let node = self.node_mut(id);
        node.parent = dir;
        node.name = n;
        Ok(())
    }

    pub fn copy_to(&mut self, id: Id, dir: Id, now: u32) -> Result<Id, &'static str> {
        if self.is_within(dir, id) {
            return Err("Una cartella non può finire dentro se stessa");
        }
        let src = self.node(id).clone();
        let n = self.free_name(dir, &src.name);
        let new = self.add(dir, &n, src.kind.clone(), src.size, now);
        self.node_mut(new).tags = src.tags;
        for c in self.all_children(id) {
            self.copy_to(c, new, now)?;
        }
        Ok(new)
    }

    pub fn touch_recent(&mut self, id: Id) {
        self.recents.retain(|&r| r != id);
        self.recents.push(id);
        if self.recents.len() > 20 {
            self.recents.remove(0);
        }
    }

    /// Ricerca per nome (senza maiuscole) sotto `dir`, escluso il cestino.
    pub fn search(&self, dir: Id, q: &str, max: usize) -> Vec<Id> {
        let q = lower(q);
        if q.is_empty() {
            return Vec::new();
        }
        let mut v = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let Some(n) = n else { continue };
            if i == ROOT || n.name.starts_with('.') || self.is_within(i, self.trash) || !self.is_within(i, dir) {
                continue;
            }
            if lower(&n.name).contains(&q) {
                v.push(i);
                if v.len() >= max {
                    break;
                }
            }
        }
        v
    }

    /// Ricerca nei contenuti (testi, codice) e nei metadati (artista, album): (file, estratto).
    pub fn search_content(&self, q: &str, max: usize) -> Vec<(Id, String)> {
        let q = lower(q.trim());
        if q.len() < 2 {
            return Vec::new();
        }
        let mut v = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let Some(n) = n else { continue };
            if self.is_within(i, self.trash) || lower(&n.name).contains(&q) {
                continue;
            }
            let hit = match &n.kind {
                Kind::Text(t) | Kind::Code(t) => t.lines().find(|l| lower(l).contains(&q)).map(|l| String::from(l.trim())),
                Kind::Audio { artist, album, title, .. } => [artist, album, title].iter().find(|x| lower(x).contains(&q)).map(|x| alloc::format!("Audio: {}", x)),
                _ => None,
            };
            if let Some(h) = hit {
                v.push((i, h));
                if v.len() >= max {
                    break;
                }
            }
        }
        v
    }

    /// Tutti i file di un tipo sotto `dir` (per Foto e Musica).
    pub fn all_of(&self, dir: Id, f: impl Fn(&Kind) -> bool) -> Vec<Id> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| n.as_ref().map_or(false, |n| f(&n.kind)) && self.is_within(*i, dir) && !self.is_within(*i, self.trash))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn tagged(&self, tag: usize) -> Vec<Id> {
        self.nodes.iter().enumerate().filter(|(i, n)| n.as_ref().map_or(false, |n| n.tags & (1 << tag) != 0) && !self.is_within(*i, self.trash)).map(|(i, _)| i).collect()
    }
}

pub fn lower(s: &str) -> String {
    s.chars().flat_map(|c| c.to_lowercase()).collect()
}

/// Confronto naturale: "Foto 2" prima di "Foto 10".
pub fn cmp_name(a: &str, b: &str) -> core::cmp::Ordering {
    let (la, lb) = (lower(a), lower(b));
    let (mut ia, mut ib) = (la.chars().peekable(), lb.chars().peekable());
    loop {
        match (ia.peek().copied(), ib.peek().copied()) {
            (None, None) => return core::cmp::Ordering::Equal,
            (None, _) => return core::cmp::Ordering::Less,
            (_, None) => return core::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = 0u64;
                while let Some(c) = ia.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na = na * 10 + c as u64 - '0' as u64;
                    ia.next();
                }
                let mut nb = 0u64;
                while let Some(c) = ib.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb = nb * 10 + c as u64 - '0' as u64;
                    ib.next();
                }
                if na != nb {
                    return na.cmp(&nb);
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ia.next();
                ib.next();
            }
        }
    }
}

const LEGGIMI: &str = "HaikuOS\n\nUn sistema piccolo, con confini chiari.\n\nScorciatoie:\n  Cmd+Spazio   ricerca\n  Cmd+Tab      cambia app\n  F3           Mission Control\n  Ctrl+frecce  scrivanie virtuali\n  F4           Applicazioni\n  Spazio       anteprima nel Finder\n\nCmd è il tasto Windows (o Ctrl).\n";
const BENVENUTO: &str = "Benvenuto in HaikuOS.\n\nTre righe, cinque-sette-cinque:\nil sistema fa poco,\nma lo fa bene, sempre.\n";
const MAIN_RS: &str = "fn main() {\n    let verso = [5, 7, 5];\n    for (i, n) in verso.iter().enumerate() {\n        println!(\"riga {}: {} sillabe\", i + 1, n);\n    }\n}\n";
