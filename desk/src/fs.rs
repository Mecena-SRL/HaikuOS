//! File system della scrivania (in memoria): cartelle, tipi di file con metadati, etichette
//! colorate, cestino con ripristino, ricerca. Le app leggono da qui; il disco reale si monta
//! sotto `/Volumes` quando il kernel lo fornisce. Albero e nomi: `docs/system-tree.md`.
use crate::art::Scene;
use crate::icons::Sym;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

pub type Id = usize;
pub const ROOT: Id = 0;

/// Cartelle di sistema, come su macOS: nome tecnico (inglese, stabile per programmi e script),
/// nome visibile tradotto e simbolo inciso sulla cartella. Valgono in radice, in `/Users` e
/// nelle case degli utenti.
pub const KNOWN: [(&str, &str, Sym); 13] = [
    ("Applications", "Applicazioni", Sym::Grid),
    ("Library", "Libreria", Sym::Columns),
    ("System", "Sistema", Sym::Sliders),
    ("Users", "Utenti", Sym::User),
    ("Volumes", "Volumi", Sym::Disk),
    ("Shared", "Condivisa", Sym::Share),
    ("Desktop", "Scrivania", Sym::Desktop),
    ("Documents", "Documenti", Sym::Doc),
    ("Downloads", "Download", Sym::Download),
    ("Pictures", "Immagini", Sym::Photo),
    ("Music", "Musica", Sym::Music),
    ("Movies", "Filmati", Sym::Film),
    (".Trash", "Cestino", Sym::Trash),
];

/// Perché in `/System` non si scrive.
pub const SIGILLATA: &str = "Il sistema è firmato: si legge soltanto";

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Folder,
    /// `cap` > 0: istantanea dello schermo (`Fs::captures[cap - 1]`), altrimenti foto generata.
    Image { scene: Scene, seed: u32, w: u32, h: u32, cap: u32 },
    /// `dati`: i byte del file. Vuoto: un brano d'esempio, che il sistema compone da sé (`brani`).
    Audio { title: String, artist: String, album: String, secs: u32, seed: u32, dati: Arc<[u8]> },
    /// `cap` > 0: registrazione dello schermo, `frames` fotogrammi da `Fs::captures[cap - 1]`.
    Video { scene: Scene, seed: u32, secs: u32, cap: u32, frames: u32 },
    Text(String),
    Code(String),
    /// Documento di Documenti (formato nativo, vedi `apps::documents`).
    Rich(String),
    /// File Office a byte: DOCX, ODT, XLSX, CSV o PPTX.
    Office(Vec<u8>),
    Doc,
    Archive,
    App(u8),
}

/// Quanto si legge da un volume senza far aspettare (un giro).
pub(crate) const SUBITO: u64 = 1 << 20;

/// La coda delle copie da un volume, e i conti per dire a che punto è.
#[derive(Default)]
pub struct Arrivi {
    pub fila: alloc::collections::VecDeque<Id>,
    pub quanti: usize,
    pub byte: u64,
    pub fatti: u64,
    spesi: u64,
    /// Quelli che escono da un archivio: il pezzo e la sua ricetta.
    pub zip: BTreeMap<Id, (crate::archivi::Pezzo, Option<String>)>,
    /// Quelli che vanno su una chiavetta (`chiavette`).
    pub(crate) fuori: BTreeMap<Id, crate::chiavette::Uscita>,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub kind: Kind,
    pub parent: Id,
    pub size: u64,
    /// Minuti dal 1/1/2026.
    pub mtime: u32,
    /// Etichette colorate (bit 0..6: rosso, arancio, giallo, verde, blu, viola, grigio).
    pub tags: u8,
    /// Valutazione 0..=5 stelle e commento (Dolphin, pannello Informazioni).
    pub rating: u8,
    pub note: String,
    pub fav: bool,
    /// Cartella d'origine se nel cestino.
    pub from: Option<Id>,
}

impl Kind {
    /// Il contenuto di un documento letto dal disco. Un testo che non è UTF-8 resta a byte.
    pub fn dal_disco(name: &str, data: Vec<u8>) -> Kind {
        if ![".hdoc", ".txt", ".md", ".canvas", ".hbase", ".diapason"].iter().any(|e| name.ends_with(e)) {
            return Kind::Office(data);
        }
        match String::from_utf8(data) {
            Ok(text) if name.ends_with(".hdoc") => Kind::Rich(text),
            Ok(text) => Kind::Text(text),
            Err(e) => Kind::Office(e.into_bytes()),
        }
    }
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
            Kind::Text(_) if self.name.ends_with(".ics") => "Calendario iCalendar",
            Kind::Text(_) if self.name.ends_with(".vcf") => "Contatti vCard",
            Kind::Text(_) if self.name.ends_with(".diapason") => "Brano di Diapason",
            Kind::Text(_) => "Testo",
            Kind::Code(_) => "Codice sorgente",
            Kind::Rich(_) => "Documento",
            _ if crate::app::filmato(&self.kind, &self.name) => "Filmato",
            Kind::Office(_) if self.name.ends_with(".pdf") => "Documento PDF",
            Kind::Office(_) if crate::riserva::e_carattere(&self.name) => "Carattere",
            Kind::Office(_) if crate::pacchetti::est(&self.name).is_some() => "Applicazione",
            Kind::Office(_) if self.name.rsplit_once('.').is_some_and(|x| x.1.eq_ignore_ascii_case("zip")) => "Archivio ZIP",
            Kind::Office(_) => "Documento Office",
            Kind::Doc => "Documento",
            Kind::Archive => "Archivio",
            Kind::App(_) => "Applicazione",
        }
    }
}

pub const TAGS: [(u32, &str); 7] = [
    (0xC8553D, "Rosso"),
    (0xD9813B, "Arancio"),
    (0xD9A441, "Giallo"),
    (0x5E9B62, "Verde"),
    (0x3F5FA8, "Blu"),
    (0x8A6BB8, "Viola"),
    (0x7A7F8C, "Grigio"),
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
    /// Dati dello scatto delle foto vere importate (`importa::import_photo`): una foto con `cap` > 0 che sta qui
    /// non è una schermata.
    pub meta: BTreeMap<Id, crate::importa::PhotoMeta>,
    /// Miniature (JPEG) delle foto rimaste sul disco, e quelle ancora da fare (`foto_casa`).
    pub mini: BTreeMap<Id, crate::foto_casa::Mini>,
    pub mini_leggi: Option<fn(u64, u32) -> Option<Vec<u8>>>,
    pub da_ridurre: Vec<Id>,
    pub persone: crate::volti::Persone,
    /// Ultimi file aperti (più recenti in fondo).
    pub recents: Vec<Id>,
    /// Quando si è aperto un file (minuti dal 1/1/2026).
    visti: BTreeMap<Id, u32>,
    /// Contatore di modifiche: le viste lo confrontano per aggiornarsi.
    pub gen: u32,
    /// Sigilli: versioni fissate dei documenti (Ctrl+S, chiusura), al massimo 16 per file; come restano dopo lo
    /// spegnimento lo sa `sigilli.rs`.
    pub seals: Vec<(Id, u32, Kind)>,
    /// L'impronta dei sigilli com'erano quando si sono scritti sul disco.
    pub(crate) seals_scritti: u64,
    /// App installate, aperte senza installarle, e pacchetti in Applicazioni che la verifica ha
    /// rifiutato (`pacchetti`).
    pub installate: Vec<crate::pacchetti::Installata>,
    /// App appena messe da `pacchetti::metti`, da dire alla scrivania.
    pub messe: Vec<u8>,
    pub prove: Vec<(u8, Id)>,
    pub rifiutate: Vec<(Id, u32)>,
    /// Chi usa il computer non è un amministratore: Applicazioni si guarda e basta.
    pub sola_lettura: bool,
    /// Messa dall'installer (`pacchetti::installa`), che ha già chiesto a un amministratore.
    pub approvata: Option<Id>,
    /// Volumi rimovibili montati in sola lettura (`mount`): cartelle sotto `/Volumes`.
    volumes: Vec<Id>,
    /// File il cui contenuto è ancora sul volume, con il numero da dare a `fetch`.
    remote: BTreeMap<Id, u64>,
    /// Volumi su cui File scrive, e perché sugli altri no.
    pub(crate) scrivibili: Vec<Id>,
    pub(crate) motivi: BTreeMap<Id, &'static str>,
    /// Legge dal volume il contenuto di un file (lo mette il kernel).
    pub fetch: Option<fn(u64) -> Result<Vec<u8>, &'static str>>,
    /// Come `fetch`, solo i byte da un punto in poi: per gli archivi sul volume, grandi quanto si vuole.
    pub fetch_at: Option<fn(u64, u64, &mut [u8]) -> Result<(), &'static str>>,
    /// Lettura e scrittura a pezzi sul disco (lo mette il kernel).
    pub servizio: Option<crate::servizio::Servizio>,
    /// Le copie che stanno ancora arrivando dal volume: il file c'è già, il contenuto un pezzo per giro.
    pub arrivi: Arrivi,
    /// La casa su disco (`custodia`), e i byte delle immagini arrivate che aspettano di essere scritte.
    pub(crate) disco: Option<crate::custodia::Custodia>,
    pub(crate) originali: BTreeMap<Id, Vec<u8>>,
    /// Copie già fatte in Download dei file del volume: (file, copia).
    copies: BTreeMap<Id, Id>,
}

/// Errore di chi prova a scrivere su un volume rimovibile.
pub const READ_ONLY: &str = "Il volume è in sola lettura";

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

impl Default for Fs {
    fn default() -> Self {
        Self::new()
    }
}

impl Fs {
    pub fn empty() -> Fs {
        let root = Node { name: "HaikuOS".into(), kind: Kind::Folder, parent: ROOT, size: 0, mtime: 0, tags: 0, rating: 0, note: String::new(), fav: false, from: None };
        Fs { nodes: alloc::vec![Some(root)], home: 0, desktop: 0, docs: 0, downloads: 0, pictures: 0, music: 0, movies: 0, apps: 0, trash: 0, recents: Vec::new(), visti: BTreeMap::new(), captures: Vec::new(), meta: BTreeMap::new(), mini: BTreeMap::new(), mini_leggi: None, da_ridurre: Vec::new(), persone: Default::default(), gen: 0, seals: Vec::new(), seals_scritti: 0, installate: Vec::new(), messe: Vec::new(), prove: Vec::new(), rifiutate: Vec::new(), volumes: Vec::new(), scrivibili: Vec::new(), motivi: BTreeMap::new(), remote: BTreeMap::new(), fetch: None, fetch_at: None, servizio: None, arrivi: Arrivi::default(), copies: BTreeMap::new(), disco: None, originali: BTreeMap::new(), sola_lettura: false, approvata: None }
    }

    /// File system di esempio: cartelle dell'utente con foto, musica, filmati e documenti.
    pub fn new() -> Fs {
        let mut fs = Fs::empty();
        let now = mins_of(1, 11, 2026, 10, 0);
        let users = fs.mk(ROOT, "Users", now - 90 * 1440);
        fs.apps = fs.mk(ROOT, "Applications", now - 30 * 1440);
        let lib = fs.mk(ROOT, "Library", now - 60 * 1440);
        let sys = fs.mk(ROOT, "System", now - 60 * 1440);
        fs.mk(ROOT, "Volumes", now - 60 * 1440);
        fs.mk(users, "Shared", now - 90 * 1440);
        fs.home = fs.mk(users, "utente", now - 90 * 1440);
        let h = fs.home;
        fs.desktop = fs.mk(h, "Desktop", now - 60);
        fs.docs = fs.mk(h, "Documents", now - 3 * 60);
        fs.downloads = fs.mk(h, "Downloads", now - 26 * 60);
        fs.pictures = fs.mk(h, "Pictures", now - 2 * 1440);
        fs.music = fs.mk(h, "Music", now - 5 * 1440);
        fs.movies = fs.mk(h, "Movies", now - 9 * 1440);
        fs.trash = fs.mk(h, ".Trash", now - 1440);
        // Il posto unico delle app: quelle del sistema qui, quelle installate accanto (`pacchetti`).
        for (i, a) in crate::app::ALL_APPS.iter().enumerate() {
            fs.add(fs.apps, a.name(), Kind::App(i as u8), 0, now - 30 * 1440);
        }
        fs.add(sys, "kernel.bin", Kind::Archive, 1_079_264, now - 2 * 1440);
        let prefs = fs.mk(lib, "Preferences", now - 60 * 1440);
        fs.add(prefs, "haiku.conf", Kind::Text("tema = automatico\naccento = blu\ndock = fluttuante\nspazi = 3\n".into()), 64, now - 2 * 1440);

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
        // Formati diversi, perché le Raccolte automatiche di Foto abbiano qualcosa da raccogliere.
        for (n, sc, w, h, sz, ago) in [("Panorama Alpi.jpg", Scene::Mountains, 8000, 2400, 6_800_000u64, 3), ("Ritratto.jpg", Scene::Flowers, 3024, 4032, 2_900_000, 5), ("Quadrata.jpg", Scene::Beach, 3024, 3024, 2_400_000, 8), ("Schermata 2026-12-18.png", Scene::City, 2560, 1600, 780_000, 2), ("Schermata 2026-12-19.png", Scene::Aurora, 1920, 1080, 410_000, 1)] {
            fs.add(fs.pictures, n, Kind::Image { scene: sc, seed: ago, w, h, cap: 0 }, sz, now - ago as u32 * 1440 - 95);
        }
        // Musica.
        let tracks = [
            ("Haiku d'inverno", "Lumen Trio", "Stagioni"),
            ("Neve sul lago", "Lumen Trio", "Stagioni"),
            ("Ciliegi", "Mare Calmo", "Primavera"),
            ("Vento di marzo", "Mare Calmo", "Primavera"),
            ("Luce lenta", "Orsa Minore", "Notturni"),
            ("Faro", "Orsa Minore", "Notturni"),
            ("Treno delle sei", "Città Aperta", "Pendolari"),
            ("Pioggia sui tetti", "Città Aperta", "Pendolari"),
            ("Cinque sette cinque", "Lumen Trio", "Stagioni"),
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
                &alloc::format!("{:02} {}.mid", i % 4 + 1, t),
                Kind::Audio { title: t.to_string(), artist: a.to_string(), album: al.to_string(), secs, seed: (i % 7) as u32, dati: Arc::default() },
                secs as u64 * 110,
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
        fs.add(progetti, "haiku.js", Kind::Code(HAIKU_JS.into()), HAIKU_JS.len() as u64, now - 8 * 1440);
        fs.add(progetti, "note.md", Kind::Text("# Note\n\nIl monolite fa solo quattro cose:\nconta, verifica, smista, concede.\n".into()), 92, now - 9 * 1440);
        // Appunti (docs/appunti.md): note Markdown d'esempio.
        for (dir, n, t) in [(fs.docs, "Benvenuto in Appunti.md", APPUNTI_BENVENUTO), (progetti, "Progetto Alba.md", APPUNTI_ALBA), (progetti, "Sito nuovo.md", APPUNTI_SITO), (progetti, "Mostra di primavera.md", APPUNTI_MOSTRA), (fs.docs, "Lavagna dei progetti.md", APPUNTI_BACHECA), (fs.docs, "Idee per Alba.canvas", APPUNTI_IDEE), (fs.docs, "Negozio.hbase", NEGOZIO)] {
            fs.add(dir, n, Kind::Text(t.into()), t.len() as u64, now - 2 * 60);
        }
        fs.add(fs.downloads, "haiku-0.4.iso", Kind::Archive, 21_400_000, now - 26 * 60);
        // Manuale vero in PDF (`haiku_office::pdf`), pagine divise da «---».
        let pages: Vec<&str> = include_str!("manuale.txt").split("\n---\n").collect();
        let mut pdf = alloc::vec![0u8; 32 * 1024];
        let n = haiku_office::pdf::write_text(&pages, &mut pdf).unwrap_or(0);
        pdf.truncate(n);
        fs.add(fs.downloads, "manuale.pdf", Kind::Office(pdf), n as u64, now - 4 * 1440);
        fs.add(fs.downloads, "Concerti di Natale.ics", Kind::Text(CONCERTI.into()), CONCERTI.len() as u64, now - 3 * 1440);
        // Biglietti da visita da aprire con Contatti.
        let amici = include_str!("amici.vcf");
        fs.add(fs.downloads, "Amici.vcf", Kind::Text(amici.into()), amici.len() as u64, now - 2 * 1440);
        fs.add(fs.downloads, "foto-gruppo.jpg", Kind::Image { scene: Scene::Flowers, seed: 41, w: 3000, h: 2000, cap: 0 }, 1_900_000, now - 26 * 60);
        // Scrivania.
        fs.add(fs.desktop, "Benvenuto.txt", Kind::Text(BENVENUTO.into()), BENVENUTO.len() as u64, now - 60);
        fs.add(fs.desktop, "Cartolina.jpg", Kind::Image { scene: Scene::Sunset, seed: 3, w: 2400, h: 1600, cap: 0 }, 1_200_000, now - 2 * 60);
        let t = fs.lookup(fs.docs, "Leggimi.txt").unwrap();
        fs.node_mut(t).tags = 1;
        fs.gen = 0;
        fs
    }

    fn mk(&mut self, parent: Id, name: &str, t: u32) -> Id {
        self.add(parent, name, Kind::Folder, 0, t)
    }

    pub fn add(&mut self, parent: Id, name: &str, kind: Kind, size: u64, mtime: u32) -> Id {
        // Un brano che arriva a byte (scaricato, estratto da un archivio) è subito un brano.
        let kind = if let Kind::Office(b) = kind { crate::suono::riconosci(name, b) } else { kind };
        let parent = self.writable(parent);
        self.add_raw(parent, name, kind, size, mtime)
    }

    /// Dove finisce ciò che si crea in `dir`: su un volume in sola lettura niente può nascere,
    /// quindi va sulla scrivania.
    fn writable(&self, dir: Id) -> Id {
        if self.read_only(dir) { self.desktop } else { dir }
    }

    /// Monta un volume rimovibile: una cartella sotto `/Volumes`, da riempire con `add_remote`.
    /// L'etichetta viene dal supporto e si ripulisce; se il nome è preso, ne ha uno libero.
    pub fn mount(&mut self, label: &str, now: u32) -> Id {
        let dir = self.lookup(ROOT, "Volumes").unwrap_or_else(|| self.add_raw(ROOT, "Volumes", Kind::Folder, 0, now));
        let name = self.free_name(dir, &clean_name(label));
        let v = self.add_raw(dir, &name, Kind::Folder, 0, now);
        self.volumes.push(v);
        v
    }

    /// Volumi rimovibili montati.
    pub fn mounted(&self) -> &[Id] {
        &self.volumes
    }

    /// `id` sta su un volume in sola lettura (o è il volume).
    pub fn read_only(&self, id: Id) -> bool {
        self.volumes.iter().any(|&v| self.is_within(id, v))
    }

    /// Voce di un volume: cartella, o file (`handle`) che si legge solo quando serve. Il nome viene
    /// dal supporto: niente barre, caratteri di controllo o nomi come "..".
    pub fn add_remote(&mut self, parent: Id, name: &str, handle: Option<u64>, size: u64, mtime: u32) -> Id {
        let id = self.add_raw(parent, &clean_name(name), if handle.is_some() { Kind::Doc } else { Kind::Folder }, size, mtime);
        if let Some(h) = handle {
            self.remote.insert(id, h);
        }
        id
    }

    /// Il contenuto di `id` è ancora sul volume.
    pub fn is_remote(&self, id: Id) -> bool {
        self.remote.contains_key(&id)
    }

    /// Un brano che resta sul disco di casa: qui solo il suo inizio (`testa`: etichetta e copertina), che basta a
    /// vederlo. Il resto si legge quando lo si ascolta o lo si copia (`dal_disco`).
    pub fn add_casa(&mut self, parent: Id, name: &str, testa: Vec<u8>, handle: u64, size: u64, mtime: u32) -> Id {
        let ms = prisma::audio::meta_testa(&testa, size).map_or(0, |m| m.ms());
        let mut kind = match crate::suono::riconosci(name, testa) {
            Kind::Office(_) => Kind::Doc,
            k => k,
        };
        if let Kind::Audio { secs, .. } = &mut kind {
            *secs = ms.div_ceil(1000) as u32;
        }
        let id = self.add_raw(parent, name, kind, size, mtime);
        self.remote.insert(id, handle);
        id
    }

    /// Il contenuto di `id` è il file di casa numero `h`.
    pub(crate) fn casa(&mut self, id: Id, h: u64) {
        self.remote.insert(id, h);
    }

    /// Il contenuto di `id` ora è quello in memoria, non più quello sul disco.
    pub(crate) fn suo(&mut self, id: Id) {
        self.remote.remove(&id);
        self.originali.remove(&id);
        self.mini.remove(&id);
    }

    /// `id` sta ancora arrivando.
    pub(crate) fn in_arrivo(&self, id: Id) -> bool {
        self.arrivi.fila.contains(&id)
    }

    /// Dà a `id` il contenuto del nodo `tmp`, appena nato, che se ne va.
    pub(crate) fn prendi(&mut self, id: Id, tmp: Id) {
        let size = self.node(tmp).size;
        let kind = core::mem::replace(&mut self.node_mut(tmp).kind, Kind::Doc);
        let n = self.node_mut(id);
        (n.kind, n.size) = (kind, size);
        let h = self.remote.get(&tmp).copied();
        match h {
            Some(h) => self.remote.insert(id, h),
            None => self.remote.remove(&id),
        };
        if let Some(m) = self.meta.remove(&tmp) {
            self.meta.insert(id, m);
        }
        if let Some(o) = self.originali.remove(&tmp) {
            self.originali.insert(id, o);
        }
        self.remove(tmp);
    }

    /// Rimette un nodo com'era (gli esempi, per chi entra dopo).
    pub fn rimetti(&mut self, id: Id, n: Node) {
        self.gen += 1;
        self.nodes[id] = Some(n);
    }

    /// Chiude la casa su disco: ciò che si toglie da qui in poi resta sul disco.
    pub fn lascia_disco(&mut self) {
        (self.disco, self.originali) = (None, BTreeMap::new());
    }

    /// Il numero del file di `id`.
    pub fn numero(&self, id: Id) -> Option<u64> {
        self.remote.get(&id).copied()
    }

    /// Chi è adesso il file di casa numero `h`, se c'è ancora.
    pub fn di_casa(&self, h: u64) -> Option<Id> {
        self.remote.iter().find(|r| *r.1 == h).map(|r| *r.0)
    }

    /// Sul volume in sola lettura: si legge a pezzi con `pezzo`.
    pub fn a_pezzi(&self, id: Id) -> bool {
        self.fetch_at.is_some() && self.is_remote(id) && self.read_only(id)
    }

    /// Il contenuto non è in memoria (volume, o disco di casa) ma se ne legge un tratto con `pezzo`.
    pub fn a_tratti(&self, id: Id) -> bool {
        self.fetch_at.is_some() && self.is_remote(id)
    }

    /// Il numero di un file `a_tratti` e la funzione che lo legge, per chi lo legge fuori da qui.
    pub fn tratti(&self, id: Id) -> Option<(u64, fn(u64, u64, &mut [u8]) -> Result<(), &'static str>)> {
        self.remote.get(&id).copied().zip(self.fetch_at)
    }

    /// Riempie `out` dal byte `at` di un file `a_tratti`.
    pub fn pezzo(&self, id: Id, at: u64, out: &mut [u8]) -> Result<(), &'static str> {
        let &h = self.remote.get(&id).ok_or("Il file non c'è più")?;
        self.fetch_at.ok_or("Il disco non risponde")?(h, at, out)
    }

    /// Tutto un file di `add_casa`; `None` se `id` non lo è.
    pub fn dal_disco(&self, id: Id) -> Option<Result<Vec<u8>, &'static str>> {
        let &h = self.remote.get(&id).filter(|_| !self.read_only(id))?;
        Some(self.fetch.ok_or("Il disco non risponde").and_then(|f| f(h)))
    }

    /// Copia di un file del volume su cui le app possono lavorare: in Download, una per file.
    pub fn local(&mut self, id: Id, now: u32) -> Result<Id, &'static str> {
        if !self.is_remote(id) {
            return Ok(id);
        }
        if let Some(&c) = self.copies.get(&id).filter(|&&c| self.exists(c) && self.node(c).parent != self.trash) {
            return Ok(c);
        }
        let c = self.copy_to(id, self.downloads, now)?;
        self.copies.insert(id, c);
        Ok(c)
    }

    /// Un file che uscirà da un archivio: c'è già, vuoto.
    pub(crate) fn in_coda(&mut self, dir: Id, name: &str, p: crate::archivi::Pezzo, ricetta: Option<String>, mtime: u32) {
        let size = p.size as u64;
        let id = self.add(dir, name, Kind::Doc, size, mtime);
        self.arrivi.zip.insert(id, (p, ricetta));
        self.arrivi.fila.push_back(id);
        (self.arrivi.quanti, self.arrivi.byte) = (self.arrivi.quanti + 1, self.arrivi.byte + size);
    }

    /// Porta il contenuto di un file ancora in viaggio. Se non si legge, il file a metà sparisce.
    pub fn arriva(&mut self, id: Id) -> Result<(), &'static str> {
        if self.arrivi.fuori.contains_key(&id) {
            while !self.manda(id)? {}
            self.arrivi.fila.retain(|&a| a != id);
            return Ok(());
        }
        let Some(k) = self.arrivi.fila.iter().position(|&a| a == id) else { return Ok(()) };
        self.arrivi.fila.remove(k);
        let zip = self.arrivi.zip.remove(&id);
        let Some(n) = self.get(id) else { return Ok(()) };
        let (dir, name, size, mtime) = (n.parent, n.name.clone(), n.size, n.mtime);
        self.arrivi.fatti += size;
        // Annullata: è nel Cestino.
        if self.is_within(id, self.trash) {
            self.remove(id);
            return Ok(());
        }
        let tmp = match zip {
            Some((p, r)) => crate::archivi::scrivi(self, dir, &name, &p, r.as_deref(), mtime).ok_or("Una voce dell'archivio è rovinata"),
            None => {
                let h = self.remote.get(&id).copied();
                let dati = self.fetch.zip(h).ok_or("Il volume non si legge").and_then(|(f, h)| f(h));
                dati.map(|d| crate::importa::add_file(self, dir, &name, d, mtime))
            }
        };
        let tmp = tmp.inspect_err(|_| self.remove(id))?;
        self.prendi(id, tmp);
        Ok(())
    }

    /// Un giro di copie: almeno un file, poi fino a `SUBITO` byte. Torna l'ultimo errore.
    pub fn arrivi_passo(&mut self) -> Option<&'static str> {
        let (mut preso, mut errore) = (0, None);
        while let Some(&id) = self.arrivi.fila.front().filter(|_| preso < SUBITO) {
            if self.arrivi.fuori.contains_key(&id) {
                // Uno che va sulla chiavetta: un pezzo per giro.
                match self.manda(id) {
                    Ok(true) => self.arrivi.fila.retain(|&a| a != id),
                    Ok(false) => {}
                    Err(e) => errore = Some(e),
                }
                break;
            }
            preso += self.get(id).map_or(0, |n| n.size) + 1;
            errore = self.arriva(id).err().or(errore);
        }
        self.arrivi.spesi = 0;
        if self.arrivi.fila.is_empty() {
            self.arrivi = Arrivi::default();
        }
        errore
    }

    /// Ferma le copie: ciò che non è arrivato sparisce, il resto rimane.
    pub fn arrivi_ferma(&mut self) {
        for id in self.arrivi.fila.clone() {
            if self.arrivi.fuori.contains_key(&id) {
                self.remove(id);
            }
        }
        for id in core::mem::take(&mut self.arrivi).fila {
            if self.exists(id) {
                self.remove(id);
            }
        }
    }

    fn add_raw(&mut self, parent: Id, name: &str, kind: Kind, size: u64, mtime: u32) -> Id {
        self.nodes.push(Some(Node { name: name.into(), kind, parent, size, mtime, tags: 0, rating: 0, note: String::new(), fav: false, from: None }));
        self.gen += 1;
        self.nodes.len() - 1
    }

    pub fn get(&self, id: Id) -> Option<&Node> {
        self.nodes.get(id).and_then(|n| n.as_ref())
    }
    /// I byte di un documento; niente per le altre cose.
    pub fn testo(&self, id: Id) -> &[u8] {
        match self.get(id).map(|n| &n.kind) {
            Some(Kind::Text(t) | Kind::Code(t) | Kind::Rich(t)) => t.as_bytes(),
            Some(Kind::Office(b)) => b,
            _ => &[],
        }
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
    /// Posti usati (gli id non si riusano): ciò che nasce dopo ha un id più alto.
    pub fn len(&self) -> usize {
        self.nodes.len()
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
        self.sorted_ex(dir, by, desc, false)
    }

    /// Come `sorted`; `dots` tiene anche i nomi col punto (File, «Mostra i file nascosti»).
    pub fn sorted_ex(&self, dir: Id, by: Sort, desc: bool, dots: bool) -> Vec<Id> {
        let mut v = if dir == self.trash { self.trash_items() } else if dots { self.all_children(dir) } else { self.children(dir) };
        v.sort_by(|&a, &b| {
            let (na, nb) = (self.node(a), self.node(b));
            let fa = !na.is_dir();
            let fb = !nb.is_dir();
            let ord = match by {
                Sort::Name => cmp_name(self.label(a), self.label(b)),
                Sort::Date => na.mtime.cmp(&nb.mtime),
                Sort::Size => self.size(a).cmp(&self.size(b)),
                Sort::Kind => na.type_name().cmp(nb.type_name()).then(cmp_name(self.label(a), self.label(b))),
            };
            let ord = if desc { ord.reverse() } else { ord };
            if by == Sort::Name { fa.cmp(&fb).then(ord) } else { ord }
        });
        v
    }

    pub fn trash_items(&self) -> Vec<Id> {
        self.nodes.iter().enumerate().filter(|(_, n)| n.as_ref().map_or(false, |n| n.parent == self.trash && self.trash != 0)).map(|(i, _)| i).collect()
    }

    /// Buttato: si può rimettere dov'era.
    pub fn nel_cestino(&self, id: Id) -> bool {
        self.trash != 0 && self.node(id).parent == self.trash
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
                // Anche col nome visibile: `/Utenti/utente/Documenti` = `/Users/utente/Documents`.
                p => cur = self.lookup(cur, p).or_else(|| self.all_children(cur).into_iter().find(|&c| self.known(c).map_or(false, |k| k.1 == p)))?,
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

    /// Percorso di `id` sotto `base` (`Lavoro/Nota.md`), se ci sta dentro.
    pub fn rel(&self, base: Id, id: Id) -> Option<String> {
        let c = self.chain(id);
        let k = c.iter().position(|&x| x == base)?;
        (k + 1 < c.len()).then(|| c[k + 1..].iter().map(|&x| self.node(x).name.as_str()).collect::<Vec<_>>().join("/"))
    }

    /// Un documento salvato sul disco (`Lavoro/Nota.md`, sotto Documenti): le cartelle si rifanno e
    /// un documento di esempio con lo stesso nome lascia il posto.
    pub fn documento(&mut self, name: String, data: Vec<u8>) {
        let size = data.len() as u64;
        // Un testo che non è UTF-8 (un'altra codifica) resta a byte: non sparisce.
        let kind = Kind::dal_disco(&name, data);
        let (folders, name) = name.rsplit_once('/').map_or((String::new(), name.clone()), |(a, b)| (a.into(), b.into()));
        let docs = self.mkdirs(self.docs, &folders, 0);
        match self.lookup(docs, &name) {
            Some(id) => {
                let n = self.node_mut(id);
                (n.kind, n.size) = (kind, size);
            }
            None => {
                self.add(docs, &name, kind, size, 0);
            }
        }
    }

    /// Al cambio di persona si toglie ciò che è nato dopo l'avvio (id da `base` in su, tranne `di_tutti`) e
    /// i documenti di esempio (`samples`) tornano com'erano: niente passa da una casa all'altra.
    pub fn cambia_persona(&mut self, base: Id, samples: &[(Id, Node)], di_tutti: impl Fn(&Fs, Id) -> bool) {
        self.lascia_disco();
        for id in (base..self.len()).rev() {
            if self.exists(id) && !di_tutti(self, id) {
                self.remove(id);
            }
        }
        for (id, n) in samples {
            self.rimetti(*id, n.clone());
        }
        self.seals.clear();
    }

    /// Cartella `a/b` sotto `base`, creata dove manca.
    pub fn mkdirs(&mut self, base: Id, path: &str, now: u32) -> Id {
        let mut dir = base;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            dir = match self.lookup(dir, part) {
                Some(d) if self.node(d).is_dir() => d,
                _ => self.mkdir(dir, part, now),
            };
        }
        dir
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

    /// Voce di `KNOWN` se `id` è una cartella di sistema: in radice, in `/Users` o in una casa.
    pub fn known(&self, id: Id) -> Option<&'static (&'static str, &'static str, Sym)> {
        let n = self.get(id)?;
        let users = self.node(self.home).parent;
        let p = n.parent;
        if id == ROOT || !n.is_dir() || !(p == ROOT || p == users || self.node(p).parent == users) {
            return None;
        }
        KNOWN.iter().find(|k| k.0 == n.name)
    }

    /// Simbolo sulla cartella: casa per la cartella dell'utente, poi le cartelle di sistema.
    /// Queste non si rinominano, non si spostano e non vanno nel cestino.
    pub fn glyph(&self, id: Id) -> Option<Sym> {
        if id == self.home && id != ROOT {
            return Some(Sym::Home);
        }
        self.known(id).map(|k| k.2)
    }

    /// Nome visibile: tradotto per le cartelle di sistema, senza estensione per le app installate.
    pub fn label(&self, id: Id) -> &str {
        let n = &self.node(id).name;
        match self.node(id).kind {
            Kind::App(i) => crate::app::AppKind::from_index(i).name(),
            Kind::Office(_) if crate::pacchetti::di(self, id).is_some() => n.rsplit_once('.').map_or(n, |x| x.0),
            _ => self.known(id).map_or(n, |k| k.1),
        }
    }

    /// Perché `id` non si può togliere, spostare o rinominare, se non si può: le cartelle di
    /// sistema, le app del sistema e, per chi non è amministratore, quelle installate.
    pub fn bloccato(&self, id: Id) -> Option<&'static str> {
        let n = self.get(id)?;
        if n.parent != ROOT && self.sigillata(id) {
            Some(SIGILLATA)
        } else if id == ROOT || self.glyph(id).is_some() {
            Some("Cartella di sistema")
        } else if self.read_only(id) {
            Some(READ_ONLY)
        } else if n.parent == self.apps && matches!(n.kind, Kind::App(_)) {
            Some("Fa parte di HaikuOS: non si toglie")
        } else if self.sola_lettura && (n.parent == self.apps || crate::pacchetti::di(self, id).is_some()) {
            Some("Serve un amministratore")
        } else {
            None
        }
    }

    /// `id` è `/System` o ci sta dentro: si legge soltanto, per chiunque.
    pub fn sigillata(&self, id: Id) -> bool {
        let mut c = id;
        while c != ROOT {
            let Some(n) = self.get(c) else { return false };
            if n.parent == ROOT {
                return n.name == "System";
            }
            c = n.parent;
        }
        false
    }

    /// `/System` del computer vero: i file del volume firmato (percorso, byte, minuti dal 1/1/2026), o niente.
    pub fn sistema(&mut self, files: &[(String, u64, u32)]) {
        let Some(sys) = self.lookup(ROOT, "System") else { return };
        // Ciò che c'era già resta lo stesso nodo: un aggiornamento non chiude la cartella che si sta guardando.
        let mut keep = alloc::vec![sys];
        for (path, size, t) in files {
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
            let dir = self.mkdirs(sys, dir, *t);
            let f = match self.lookup(dir, name) {
                Some(f) => {
                    let n = self.node_mut(f);
                    (n.size, n.mtime) = (*size, *t);
                    f
                }
                None => self.add(dir, name, Kind::Archive, *size, *t),
            };
            keep.extend(self.chain(f));
        }
        let old: Vec<Id> = (0..self.nodes.len()).filter(|&i| self.sigillata(i) && !keep.contains(&i)).collect();
        for i in old {
            if self.exists(i) {
                self.remove(i);
            }
        }
    }

    pub fn display_name(&self, id: Id) -> String {
        self.label(id).into()
    }

    /// Nascosta in File, come su macOS (resta raggiungibile dal percorso e dal terminale).
    /// Nascosti (Ctrl+H li mostra): `Volumes` e i nomi che iniziano col punto (Unix).
    pub fn hidden(&self, id: Id) -> bool {
        self.known(id).map_or(false, |k| k.0 == "Volumes") || self.node(id).name.starts_with('.')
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
        let dir = self.writable(dir);
        let n = self.free_name(dir, base);
        self.add(dir, &n, Kind::Folder, 0, now)
    }

    pub fn rename(&mut self, id: Id, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if name.is_empty() || name.contains('/') {
            return Err("Nome non valido");
        }
        if self.si_scrive(id) && !self.mounted().contains(&id) {
            let p = self.node(id).parent;
            if self.lookup(p, name).is_some_and(|o| o != id) {
                return Err("Esiste già un elemento con questo nome");
            }
            return if self.node(id).name == name { Ok(()) } else { self.sposta_chiavetta(id, p, name) };
        }
        if let Some(e) = self.bloccato(id) {
            return Err(e);
        }
        if crate::pacchetti::di(self, id).is_some() {
            return Err("Il nome lo dà l'app");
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

    /// Sposta nel cestino ricordando l'origine; un'app così si disinstalla.
    pub fn trash_it(&mut self, id: Id) -> Result<(), &'static str> {
        if self.si_scrive(id) && !self.mounted().contains(&id) {
            return Err("Sulla chiavetta non c'è il Cestino: Maiusc+Canc elimina per sempre");
        }
        if let Some(e) = self.bloccato(id) {
            return Err(e);
        }
        if self.node(id).parent == self.trash {
            return Err("È già nel Cestino");
        }
        let from = self.node(id).parent;
        let n = self.free_name(self.trash, &self.node(id).name.clone());
        let t = self.trash;
        let node = self.node_mut(id);
        node.from = Some(from);
        node.parent = t;
        node.name = n;
        Ok(())
    }

    pub fn restore(&mut self, id: Id) {
        if self.bloccato(id).is_some() {
            return;
        }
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
        let items: Vec<Id> = self.trash_items().into_iter().filter(|&i| self.bloccato(i).is_none()).collect();
        let k = items.len();
        for id in items {
            self.remove(id);
        }
        k
    }

    /// Toglie il nodo e quello che contiene.
    pub fn remove(&mut self, id: Id) {
        for c in self.all_children(id) {
            self.remove(c);
        }
        self.nodes[id] = None;
        self.recents.retain(|&r| r != id);
        self.visti.remove(&id);
        self.seals.retain(|s| s.0 != id);
        self.volumes.retain(|&v| v != id);
        self.scrivibili.retain(|&v| v != id);
        self.motivi.remove(&id);
        self.annulla_uscita(id);
        self.remote.remove(&id);
        self.originali.remove(&id);
        self.mini.remove(&id);
        self.persone.da_fare.retain(|&a| a != id);
        self.da_ridurre.retain(|&a| a != id);
        self.arrivi.fila.retain(|&a| a != id);
        self.arrivi.zip.remove(&id);
        self.copies.retain(|&a, &mut b| a != id && b != id);
        self.gen += 1;
    }

    fn all_children(&self, id: Id) -> Vec<Id> {
        self.nodes.iter().enumerate().filter(|(i, n)| *i != ROOT && n.as_ref().map_or(false, |n| n.parent == id)).map(|(i, _)| i).collect()
    }

    pub fn move_to(&mut self, id: Id, dir: Id) -> Result<(), &'static str> {
        if id == ROOT || self.is_within(dir, id) {
            return Err("Una cartella non può finire dentro se stessa");
        }
        if self.read_only(dir) {
            if !self.si_scrive(dir) {
                return Err(self.perche(dir));
            }
            let n = self.free_name(dir, &self.node(id).name.clone());
            return self.sposta_chiavetta(id, dir, &n);
        }
        if let Some(e) = self.bloccato(id) {
            return Err(e);
        }
        if !self.node(dir).is_dir() {
            return Err("La destinazione non è una cartella");
        }
        if self.sigillata(dir) {
            return Err(SIGILLATA);
        }
        if dir != self.trash && crate::pacchetti::di(self, id).is_some() {
            return Err("Le app stanno in Applicazioni: per toglierla portala nel Cestino");
        }
        if dir == self.apps && self.sola_lettura {
            return Err("Serve un amministratore");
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
        if self.read_only(dir) {
            return if self.si_scrive(dir) { self.esporta(id, dir, now) } else { Err(self.perche(dir)) };
        }
        if dir == self.apps && self.sola_lettura {
            return Err("Serve un amministratore");
        }
        if self.sigillata(dir) {
            return Err(SIGILLATA);
        }
        if self.sigillata(id) {
            return Err("I file di sistema non si copiano"); // qui c'è solo l'elenco, non i byte
        }
        if self.arrivi.zip.contains_key(&id) || self.arrivi.fuori.contains_key(&id) {
            self.arriva(id)?; // copiato mentre esce dall'archivio o va sulla chiavetta: prima finisce
        }
        let mut src = self.node(id).clone();
        match crate::pacchetti::byte(self, id) {
            Some(b) if !matches!(src.kind, Kind::Audio { .. }) => src.kind = Kind::Office(b.into_owned()), // un'app installata sta solo su disco
            None if crate::pacchetti::di(self, id).is_some() => return Err("Quest'app è fatta per questo computer: su un altro si installa da lì"),
            _ => {}
        }
        let n = self.free_name(dir, &src.name);
        if let Some(&h) = self.remote.get(&id) {
            // Il poco arriva subito; il resto dopo, così la scrivania non si ferma e si vede a che punto è.
            if !self.arrivi.fila.is_empty() || self.arrivi.spesi + src.size > SUBITO {
                let new = self.add_remote(dir, &n, Some(h), src.size, src.mtime);
                self.arrivi.fila.push_back(new);
                (self.arrivi.quanti, self.arrivi.byte) = (self.arrivi.quanti + 1, self.arrivi.byte + src.size);
                return Ok(new);
            }
            self.arrivi.spesi += src.size;
            let data = self.fetch.ok_or("Il volume non si legge")?(h)?;
            return Ok(crate::importa::add_file(self, dir, &n, data, src.mtime));
        }
        let new = self.add(dir, &n, src.kind, src.size, now);
        let n = self.node_mut(new);
        (n.tags, n.rating, n.note) = (src.tags, src.rating, src.note);
        for c in self.all_children(id) {
            self.copy_to(c, new, now)?;
        }
        Ok(new)
    }

    /// Aggiunge al filo di `f` le versioni ritrovate altrove (minuti, contenuto), quelle che mancano e finché ce n'è
    /// posto. Ritorna quelle messe: finito di guardare si tolgono con [`Fs::togli_sigilli`].
    pub fn presta_sigilli(&mut self, f: Id, v: Vec<(u32, Kind)>) -> Vec<(Id, u32, Kind)> {
        let mut messe = Vec::new();
        for (at, k) in v {
            let suoi = self.seals.iter().filter(|s| s.0 == f);
            if suoi.clone().count() >= 15 {
                break; // al sedicesimo `seal` ne butterebbe via una vera
            }
            if self.node(f).kind == k || suoi.clone().any(|s| s.2 == k) {
                continue;
            }
            let i = self.seals.iter().position(|s| s.0 == f && s.1 > at).unwrap_or(self.seals.len());
            self.seals.insert(i, (f, at, k.clone()));
            messe.push((f, at, k));
        }
        messe
    }

    pub fn togli_sigilli(&mut self, v: &[(Id, u32, Kind)]) {
        self.seals.retain(|s| !v.contains(s));
    }

    /// Sigilla il contenuto di `f`: false se è uguale all'ultimo sigillo o se `f` è una cartella.
    pub fn seal(&mut self, f: Id, now: u32) -> bool {
        let Some(n) = self.get(f).filter(|n| !n.is_dir()) else { return false };
        if self.seals.iter().rev().find(|s| s.0 == f).is_some_and(|s| s.2 == n.kind) {
            return false;
        }
        let k = n.kind.clone();
        self.seals.push((f, now, k));
        let suoi: Vec<usize> = (0..self.seals.len()).filter(|&i| self.seals[i].0 == f).collect();
        if suoi.len() > 16 {
            // Ne va via una di mezzo, la più vicina nel tempo a quella dopo: restano la prima e le ultime quattro.
            let i = (1..suoi.len() - 4).min_by_key(|&i| self.seals[suoi[i + 1]].1.saturating_sub(self.seals[suoi[i - 1]].1)).unwrap_or(0);
            self.seals.remove(suoi[i]);
        }
        true
    }

    /// Sigilli più vecchi dell'ultimo di ogni foglio: quelli che «Togli le versioni vecchie» elimina.
    pub fn prunable(&self) -> usize {
        (0..self.seals.len()).filter(|&i| self.seals[i + 1..].iter().any(|t| t.0 == self.seals[i].0)).count()
    }

    /// Toglie i sigilli più vecchi dell'ultimo di ogni foglio; ritorna quanti.
    pub fn prune_seals(&mut self) -> usize {
        let n = self.seals.len();
        let keep: Vec<bool> = (0..n).map(|i| !self.seals[i + 1..].iter().any(|t| t.0 == self.seals[i].0)).collect();
        let mut i = 0;
        self.seals.retain(|_| {
            i += 1;
            keep[i - 1]
        });
        n - self.seals.len()
    }

    /// Sigilli di `f` dal più recente: (posto in `seals`, minuti).
    pub fn seals_of(&self, f: Id) -> Vec<(usize, u32)> {
        self.seals.iter().enumerate().rev().filter(|(_, s)| s.0 == f).map(|(i, s)| (i, s.1)).collect()
    }

    /// Guarda `f` com'era al sigillo `i`: per il tempo di `g` il contenuto è quello.
    pub fn com_era<R>(&mut self, i: usize, g: impl FnOnce(&Fs) -> R) -> Option<R> {
        let f = self.seals.get(i)?.0;
        let scambia = |s: &mut Fs| s.nodes.get_mut(f).and_then(|n| n.as_mut()).map(|n| core::mem::swap(&mut n.kind, &mut s.seals[i].2));
        scambia(self)?;
        let r = g(self);
        scambia(self);
        Some(r)
    }

    /// Mette in `f` un altro contenuto.
    pub fn metti(&mut self, f: Id, k: Kind, now: u32) {
        let n = self.node_mut(f);
        n.size = match &k {
            Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => t.len() as u64,
            Kind::Office(b) => b.len() as u64,
            _ => n.size,
        };
        (n.kind, n.mtime) = (k, now);
    }

    /// Riporta il file al sigillo `i`, dopo aver sigillato com'era: si può tornare indietro.
    pub fn unseal(&mut self, i: usize, now: u32) -> Option<Id> {
        let (f, _, k) = self.seals.get(i)?.clone();
        self.seal(f, now);
        self.metti(f, k, now);
        Some(f)
    }

    /// Quando si è aperto `id`, o se non si sa quando è cambiato.
    pub fn visto(&self, id: Id) -> u32 {
        self.visti.get(&id).copied().unwrap_or_else(|| self.get(id).map_or(0, |n| n.mtime))
    }

    pub fn touch_recent(&mut self, id: Id, ora: u32) {
        self.visti.insert(id, ora);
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
            if lower(self.label(i)).contains(&q) {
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

    /// Etichette usate da almeno un file (bit per etichetta).
    pub fn used_tags(&self) -> u8 {
        self.nodes.iter().flatten().fold(0, |a, n| a | n.tags)
    }

    pub fn tagged(&self, tag: usize) -> Vec<Id> {
        self.nodes.iter().enumerate().filter(|(i, n)| n.as_ref().map_or(false, |n| n.tags & (1 << tag) != 0) && !self.is_within(*i, self.trash)).map(|(i, _)| i).collect()
    }
}

/// Nome che viene da un supporto: niente barre, caratteri di controllo o nomi fatti di punti.
fn clean_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if c == '/' || c.is_control() { '_' } else { c }).collect();
    if n.trim_matches(|c: char| c == '.' || c.is_whitespace()).is_empty() { "_".into() } else { n }
}

pub fn lower(s: &str) -> String {
    // Quasi sempre basta: chi cerca passa di qui per ogni nome a ogni lettera.
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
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

const LEGGIMI: &str = "HaikuOS\n\nUn sistema piccolo, con confini chiari.\n\nScorciatoie:\n  Super          Indice: app e comandi\n  Super+Spazio   Cerca app, file e comandi\n  Super+Tab      Tavoli\n  Alt+Tab        cambia finestra\n  Stamp          Cattura\n  Spazio         anteprima in File\n\nSuper (il tasto Windows) è del sistema; Ctrl e i tasti F sono delle app.\n";
/// Calendario d'esempio da importare (Apri con › Calendario).
const CONCERTI: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Comune//Concerti//IT\r\n\
BEGIN:VEVENT\r\nUID:concerto-1@comune\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:20261219T210000\r\nDTEND:20261219T230000\r\nSUMMARY:Concerto di Natale\r\nLOCATION:Duomo\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:concerto-2@comune\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:20261223T180000\r\nDTEND:20261223T193000\r\nSUMMARY:Coro dei bambini\r\nLOCATION:Teatro Comunale\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// Un programma da eseguire in Testo (`desk/prova.rs`).
const HAIKU_JS: &str = "// Conta le sillabe di un haiku, un gruppo di vocali alla volta.
const versi = [
    \"L'antico stagno\",
    \"una rana si tuffa\",
    \"rumore d'acqua\",
];

function nuclei(parola) {
    const gruppi = parola.match(/[aeiou]+/gi) || [];
    return gruppi.length;
}

function sillabe(verso) {
    let conta = 0;
    for (const parola of verso.split(\" \")) {
        const n = nuclei(parola);
        conta += n;
    }
    return conta;
}

const metro = versi.map(sillabe);
console.log(\"Sillabe:\", metro);
console.log(metro.join(\"-\") === \"5-7-5\" ? \"È un haiku\" : \"Non torna\");
";

const BENVENUTO: &str = "Benvenuto in HaikuOS.\n\nTre righe, cinque-sette-cinque:\nil sistema fa poco,\nma lo fa bene, sempre.\n";
const MAIN_RS: &str = "fn main() {\n    let verso = [5, 7, 5];\n    for (i, n) in verso.iter().enumerate() {\n        println!(\"riga {}: {} sillabe\", i + 1, n);\n    }\n}\n";

#[cfg(test)]
mod prune_tests {
    use super::*;

    #[test]
    fn sottocartelle_di_documenti() {
        let mut fs = Fs::new();
        let d = fs.mkdirs(fs.docs, "Lavoro/Clienti", 0);
        assert_eq!(fs.mkdirs(fs.docs, "Lavoro/Clienti", 0), d);
        let f = fs.add(d, "Rossi.md", Kind::Text(String::new()), 0, 0);
        assert_eq!(fs.rel(fs.docs, f).as_deref(), Some("Lavoro/Clienti/Rossi.md"));
        assert_eq!(fs.rel(fs.pictures, f), None);
    }

    #[test]
    fn toglie_le_versioni_vecchie_e_tiene_l_ultima() {
        let mut fs = Fs::new();
        let f = fs.lookup(fs.docs, "Leggimi.txt").unwrap();
        let k = fs.node(f).kind.clone();
        for m in 1..=3 {
            fs.seals.push((f, m, k.clone()));
        }
        assert_eq!(fs.prunable(), 2);
        assert_eq!(fs.prune_seals(), 2);
        assert_eq!(fs.seals_of(f).len(), 1);
        assert_eq!(fs.seals_of(f)[0].1, 3);
        assert_eq!(fs.prune_seals(), 0);
    }
}

const APPUNTI_BENVENUTO: &str = "# Benvenuto in Appunti\n\nOgni nota è un file **.md** tuo, in Documenti. Scrivi in Markdown e la pagina si forma mentre scrivi: solo la riga dove sei mostra i suoi *segni*.\n\nCollega le idee con due parentesi quadre: [[Progetto Alba]]. Se la nota non c'è, un clic la crea. Le #idee diventano etichette.\n\n## Da provare\n\n- [x] Aprire Appunti\n- [ ] Scrivere il Diario di oggi (Ctrl+D)\n- [ ] Cercare tra le note (Ctrl+K)\n\n> [!tip] Consiglio\n> Ctrl+Invio spunta il task della riga; Ctrl+/ mostra tutti i segni.\n\n| Tasto | Cosa fa |\n|---|---|\n| Ctrl N | Nuova nota |\n| Ctrl D | Diario di oggi |\n";
const APPUNTI_SITO: &str = "---\nstato: fatto\nscadenza: 2026-12-10\nbudget: 3500\nspeso: 3500\ntags: [lavoro]\n---\n# Sito nuovo\n\nPagine pronte, manca solo la foto della squadra. Stessi colori di [[Progetto Alba]].\n\n- [x] Testi\n- [x] Colori\n";
const APPUNTI_MOSTRA: &str = "---\nstato: da fare\nscadenza: 2027-03-21\nbudget: 8200\nspeso: 1200\ntags: [arte]\n---\n# Mostra di primavera\n\nTrenta stampe, la sala è quella grande. Dopo il [[Sito nuovo]].\n\n- [ ] Scegliere le foto\n- [ ] Cornici\n- [ ] Inviti\n";
const APPUNTI_BACHECA: &str = "# Lavagna dei progetti\n\nLe viste leggono i campi in cima alle note: cambi lo stato di una nota e la carta si sposta da sola. Scrivi / per aggiungerne una. Si comincia da [[Benvenuto in Appunti]].\n\n```view\nfrom: Progetti/\ngroup: stato: da fare, in corso, fatto\nshow: scadenza\nas: board\n```\n\n## Conti, in ordine di scadenza\n\n```view\nfrom: Progetti/\nwhere: budget > 0\nsort: scadenza\nformula: resta = budget - speso\nshow: scadenza, budget, speso, resta\ncalc: sum(budget), sum(speso), sum(resta), count\nas: table\n```\n";
const APPUNTI_IDEE: &str = r###"{"nodes":[
{"id":"g1","type":"group","label":"Rilascio di gennaio","x":-40,"y":-60,"width":980,"height":470},
{"id":"t1","type":"text","text":"## Perché\nUn sistema che sta anche sul **telefono vecchio**.","x":0,"y":-10,"width":260,"height":170,"color":"5"},
{"id":"f1","type":"file","file":"Progetti/Progetto Alba.md","x":340,"y":0,"width":280,"height":150},
{"id":"t2","type":"text","text":"## Da chiedere\n- [ ] immagini a Marta\n- [x] prezzi","x":700,"y":-10,"width":220,"height":170,"color":"3"},
{"id":"f2","type":"file","file":"Progetti/Mostra di primavera.md","x":340,"y":200,"width":280,"height":140},
{"id":"t3","type":"text","text":"Il ==prezzo== decide tutto.","x":0,"y":200,"width":260,"height":80,"color":"1"}
],"edges":[
{"id":"e1","fromNode":"t1","toNode":"f1"},
{"id":"e2","fromNode":"f1","toNode":"t2","label":"serve"},
{"id":"e3","fromNode":"t3","toNode":"f1"},
{"id":"e4","fromNode":"f1","toNode":"f2","label":"poi"}
]}"###;
const APPUNTI_ALBA: &str = "---\nstato: in corso\nscadenza: 2027-01-15\nbudget: 12000\nspeso: 7450.50\ntags: [lavoro, haiku]\n---\n# Progetto Alba\n\nIl rilascio di gennaio dipende da tre cose. La prima è il ==prezzo==, la seconda è la prova sul telefono vecchio.\n\n- [x] Prezzi dei concorrenti\n- [ ] Prova sul telefono vecchio\n- [ ] Chiedere a Marta le immagini\n\n```rust\nfn prezzo(costo: u32) -> u32 { costo * 3 / 2 }\n```\n\nLa foto del gruppo, per la copertina:\n\n![[foto-gruppo.jpg]]\n\n![[manuale.pdf]]\n";

/// Archivio d'esempio del Gestionale (docs/gestionale.md): ordini, clienti, prodotti.
pub(crate) const NEGOZIO: &str = "# haiku-base 1\ntable Ordini\nfield Nome\ttext\nfield Cliente\tlink Clienti\nfield Prodotto\tlink Prodotti\nfield Pezzi\tnum\nfield Prezzo\tnum\nfield Totale\tformula Pezzi * Prezzo\nfield Stato\tchoice Da preparare|In viaggio|Consegnato\nfield Consegna\tdate\nfield Pagato\tbool\nview Da pagare\twhere: Pagato = false\\nsort: Consegna\nview Per stato\tgroup: Stato: Da preparare, In viaggio, Consegnato\\nshow: Nome, Cliente, Totale, Consegna\\nas: board\nview Incassi per cliente\tgroup: Cliente\\ncalc: sum(Totale)\\nas: chart\nrow 1\tOrdine 101\t1\t1\t2\t480\t\tConsegnato\t2026-12-02\t1\nrow 2\tOrdine 102\t2\t2\t6\t95\t\tIn viaggio\t2026-12-18\t\nrow 3\tOrdine 103\t3\t3\t1\t1250\t\tDa preparare\t2026-12-23\t\nrow 4\tOrdine 104\t1\t2\t4\t95\t\tDa preparare\t2027-01-08\t1\nrow 5\tOrdine 105\t2\t1\t1\t480\t\tIn viaggio\t2026-12-21\t\ntable Clienti\nfield Nome\ttext\nfield Città\tchoice Roma|Milano|Napoli\nfield Telefono\ttext\nrow 1\tRossi Srl\tRoma\t06 1234 5678\nrow 2\tBottega Bianchi\tMilano\t02 8765 4321\nrow 3\tStudio Esposito\tNapoli\t081 555 0101\ntable Prodotti\nfield Nome\ttext\nfield Prezzo\tnum\nfield Scorta\tnum\nrow 1\tTavolo in rovere\t480\t7\nrow 2\tSedia impagliata\t95\t40\nrow 3\tLibreria a muro\t1250\t2\n";
