//! Impostazioni come le Impostazioni di sistema di KDE, con la grammatica di Carta e luce
//! (docs/impostazioni.md, docs/carta-e-luce.md §3 e fase 8). In apertura Cerca e le caselle delle
//! categorie; la prima, «Scelte rapide», tiene le circa 10 scelte che contano (Atmosfera, luce,
//! accento, sfondo, testo, movimento, mano, forma, lingua). Dentro una categoria l'elenco a
//! sinistra e le righe. Come KDE: Cerca porta alla voce, «Evidenzia le modifiche» segna le scelte
//! diverse dai predefiniti e «Predefiniti» le rimette. Frecce ovunque: ↑ ↓ tra le righe, ← →
//! cambiano il valore, Invio o Spazio, Esc torna alle categorie.
use crate::app::*;
use crate::desk::ease;
use crate::config::{Bar, ButtonStyle, Config, DockHide, DockPos, Forma, Mode, TitleAlign, Wallpaper, ACCENTS, MOUSE};
use crate::fs::Fs;
use crate::geom::*;
use crate::gruppo::{self, Fine, Riga};
use crate::icons::{draw_app, draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lang::tr;
use crate::paint::Painter;
use crate::text::Weight;
use crate::lato::{self, Lato, Segno};
use crate::ui;
use crate::updates::{self, Status, Updates};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Quick,
    Appearance,
    Spaces,
    Dock,
    Windows,
    Keys,
    Display,
    Sound,
    Alerts,
    Privacy,
    Security,
    Updates,
    Network,
    Bluetooth,
    Messages,
    Disks,
    Apps,
    /// In fondo: si vede solo se c'è l'hardware (`Settings::panes`).
    Trackpad,
}

/// Categorie: segno, nome e cosa c'è dentro (sotto il nome nelle caselle grandi).
const PANES: [(Pane, Sym, &str, &str); 18] = [
    (Pane::Quick, Sym::Star, "Scelte rapide", "Atmosfera, luce, testo, mano"),
    (Pane::Appearance, Sym::Brush, "Aspetto", "Luce, accento, angoli, sfondo"),
    (Pane::Spaces, Sym::Spaces, "Tavoli", "Quanti, dinamici, angolo attivo"),
    (Pane::Dock, Sym::Dock, "Orizzonte", "Barra, Indice, fogli aperti"),
    (Pane::Windows, Sym::Window, "Fogli", "Pulsanti, titolo, movimento"),
    (Pane::Keys, Sym::Keyboard, "Tasti", "Mouse e scorciatoie"),
    (Pane::Display, Sym::Display, "Schermo", "Forma e dimensione del testo"),
    (Pane::Sound, Sym::Volume, "Suono", "Volume, uscita e microfono"),
    (Pane::Alerts, Sym::Bell, "Avvisi", "Silenzio e avvisi trattenuti"),
    (Pane::Privacy, Sym::Control, "Permessi", "Cosa possono fare le app"),
    (Pane::Security, Sym::Lock, "Persone", "Password e accesso"),
    (Pane::Updates, Sym::Download, "Sistema", "Lingua, versione, aggiornamenti"),
    (Pane::Network, Sym::Wifi, "Rete", "Schede, indirizzo e router"),
    (Pane::Bluetooth, Sym::Bluetooth, "Bluetooth", "Tastiere, mouse, gamepad e cuffie senza filo"),
    (Pane::Messages, Sym::Mail, "Messaggi", "Finestre di incontro e relay"),
    (Pane::Disks, Sym::Disk, "Dischi e archivio", "Spazio e versioni sigillate"),
    (Pane::Apps, Sym::Grid, "App predefinite", "Quale app apre ogni tipo di file"),
    (Pane::Trackpad, Sym::Mouse, "Trackpad", "Clic, scorrimento e gesti"),
];

/// Parole che fanno trovare un pannello in Cerca, nell'ordine di `PANES` (sinonimi di carta).
pub const PANE_WORDS: [&str; 18] = [
    "rapide atmosfera atmosfere luce accento sfondo movimento mano forma lingua",
    "aspetto sfondo tema scuro colori luce accento angoli",
    "tavoli scrivanie spazi angolo",
    "orizzonte dock barra indice launchpad",
    "finestre fogli sigillo pulsanti titolo animazioni",
    "tastiera scorciatoie tasti mouse mano comandi puntatore velocità scorrimento naturale rotella ripetizione ripeti attesa",
    "schermo luminosità luminosita testo carattere dimensione forma telefono tablet console risoluzione",
    "suono audio volume uscita ingresso microfono cuffie casse altoparlanti scheda usb bluetooth hdmi",
    "avvisi notifiche silenzio non disturbare biglietti",
    "permessi privacy fotocamera microfono",
    "password persone utenti sicurezza blocco blocca schermo inattività",
    "aggiornamenti sistema versione lingua fuso orario data ora",
    "rete internet wifi wi-fi ethernet indirizzo ip router dns connessione preferenze app modem cavo vpn wireguard",
    "bluetooth tastiera mouse cuffie casse senza fili abbina dispositivi accoppia batteria",
    "messaggi trama finestre intervallo minuti relay tunnel cifrati chat",
    "dischi archivio spazio versioni kintsugi cifratura disco",
    "app predefinite apri con associazioni file tipo estensione programma",
    "trackpad touchpad dita gesti tocco clic destro scorrimento naturale inerzia zoom pizzico velocità",
];

/// Nomi dei pannelli, nell'ordine delle voci di menu 1000+ (Indice e Cerca).
pub fn pane_names() -> impl Iterator<Item = &'static str> {
    PANES.iter().map(|p| p.2)
}

/// Dopo quanto lo schermo si blocca da solo, in minuti.
/// «Modifica» dell'indirizzo di una scheda: `MANO` + riga.
const MANO: u16 = 650;
const BLOCCHI: [(&str, u32); 4] = [("5 min", 5), ("10 min", 10), ("30 min", 30), ("Mai", 0)];

/// La zona di una scelta con tante parole si allarga verso il nome, senza coprirlo.
fn allarga(c: Rect, area: Rect) -> Rect {
    let l = (c.x - area.x - 170).clamp(0, 200);
    Rect::new(c.x - l, c.y, c.w + l, c.h)
}

/// Atmosfere (docs/carta-e-luce.md §3): luce, accento e sfondo insieme.
const ATMOSFERE: [(&str, Mode, usize, Wallpaper); 4] = [
    ("Carta", Mode::Auto, 0, Wallpaper::Dynamic),
    ("Tramonto", Mode::Auto, 3, Wallpaper::Single),
    ("Mare", Mode::Light, 5, Wallpaper::Solid),
    ("Notte", Mode::Dark, 1, Wallpaper::Dynamic),
];

/// Primo avvio (fase 3, scelta 2a di Ivan): titolo e spiegazione (vuota se la dice già la riga);
/// sotto la scelta vera.
const WIZARD: [(&str, &str); 5] = [
    ("Lingua", "La lingua dei menu e dei nomi"),
    ("Luce", ""),
    ("Mano", ""),
    ("Atmosfera", "Carta, luce e accento insieme; si cambiano in Scelte rapide"),
    ("Password", "Password e chiave di recupero stanno in Persone"),
];

/// Le scelte della configurazione: pannello, campo, riga. Una sola tabella per «Evidenzia le
/// modifiche», «Predefiniti» e Cerca che porta alla voce.
macro_rules! voci {
    ($($p:ident $f:ident $l:literal;)*) => {
        const VOCI: &[(Pane, &str)] = &[$((Pane::$p, $l)),*];
        /// Le voci di `VOCI` diverse da `d`.
        fn diverse(c: &Config, d: &Config) -> Vec<usize> {
            let mut v = Vec::new();
            let mut i = 0;
            $(
                if c.$f != d.$f {
                    v.push(i);
                }
                i += 1;
            )*
            let _ = i;
            v
        }
        /// Rimette i valori di `d` nelle scelte del pannello.
        fn predefiniti(c: &mut Config, d: &Config, p: Pane) {
            $(
                if p == Pane::$p {
                    c.$f = d.$f;
                }
            )*
        }
    };
}

voci! {
    Quick mode "Luce"; Quick accent "Accento"; Quick wallpaper "Sfondo"; Quick text_pct "Testo";
    Quick anim_ms "Movimento"; Quick spring "Movimento"; Quick left_hand "Mano"; Quick forma "Forma";
    Appearance mode "Luce"; Appearance accent "Colore d'accento"; Appearance radius_u "Raggio degli angoli";
    Appearance blur "Materiale sfocato"; Appearance batt_pct "Percentuale della batteria"; Appearance isole "Barre e isole"; Appearance bar "Nascondi la barra"; Appearance barra_full "Barra a tutto schermo"; Appearance wallpaper "Sfondo"; Appearance desktop_icons "Icone sulla scrivania";
    Spaces spaces "Numero di tavoli"; Spaces dynamic_spaces "Tavoli dinamici";
    Spaces full_space "Schermo intero su un tavolo proprio"; Spaces hot_corner "Angolo attivo in alto a sinistra";
    Dock dock "Posizione"; Dock dock_start "Allinea all'inizio"; Dock dock_size "Dimensione"; Dock magnify "Ingrandimento";
    Dock dock_hide "Nascondi"; Dock task_line "Indicatore dei fogli aperti"; Dock launch "Rimbalzo all'avvio";
    Dock dock_minimized "Fogli ridotti nella barra"; Dock dock_trash "Cestino nella barra"; Dock nomi "Nomi dei fogli";
    Windows buttons_left "Pulsanti del foglio"; Windows buttons "Stile dei pulsanti"; Windows title "Titolo";
    Windows anim_ms "Movimento"; Windows spring "Movimento"; Windows tiling "Affianca trascinando ai bordi";
    Windows hover_symbols "Simboli sui pulsanti"; Windows icone_titolo "Icona dell'app";
    Keys left_hand "Mano"; Keys mouse_pct "Velocità del puntatore"; Keys naturale "Scorrimento naturale"; Keys tasto_ritardo "Attesa prima di ripetere"; Keys tasto_frequenza "Velocità di ripetizione"; Alerts muti "Biglietti per app"; Updates citta "Fuso orario";
    Security blocco "Blocca lo schermo dopo";
    Display forma "Forma"; Display text_pct "Dimensione del testo"; Display barra "Barra dei fogli sul telefono";
    Updates upd_auto "Aggiornamento automatico"; Updates upd_anteprima "Canale Anteprima";
    Trackpad tp_pct "Velocità del trackpad"; Trackpad tp_tocco "Tocca per cliccare"; Trackpad tp_destro "Clic destro con due dita";
    Trackpad tp_naturale "Scorrimento delle due dita"; Trackpad tp_inerzia "Scorrimento con inerzia"; Trackpad tp_zoom "Zoom con due dita"; Trackpad tp_tre "Tre dita";
}

/// Scorciatoie da tastiera: Super è del sistema, Ctrl e i tasti F sono dell'app (docs/carta-e-luce.md §4).
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("Sistema", "Super", "Indice: app, fogli recenti e comandi"),
    ("Sistema", "Super Spazio", "Cerca app, file e comandi"),
    ("Sistema", "Super Tab", "Tavoli"),
    ("Sistema", "Super Ctrl ← →", "Tavolo precedente o successivo"),
    ("Sistema", "Alt Tab", "Passa tra le finestre con miniature"),
    ("Sistema", "Super ò", "Passa tra le finestre dell'app"),
    ("Sistema", "Super D", "Mostra la scrivania"),
    ("Sistema", "Super I", "Impostazioni"),
    ("Sistema", "Super L", "Blocca lo schermo"),
    ("Sistema", "Ctrl Alt Esc", "Forza l'uscita dalle app"),
    ("Sistema", "Ctrl Maiusc Esc", "Monitor attività"),
    ("Cattura", "Stamp", "Schermo, finestra, zona o registrazione"),
    ("Cattura", "Maiusc Stamp", "Subito tutto lo schermo"),
    ("Finestre", "Super ← →", "Affianca a sinistra o a destra"),
    ("Finestre", "Super ↑", "Massimizza o ripristina"),
    ("Finestre", "Super ↓", "Riduci"),
    ("Finestre", "Super H", "Nascondi l'app"),
    ("Finestre", "F11", "Schermo intero"),
    ("Finestre", "Ctrl W", "Chiudi la finestra"),
    ("Finestre", "Ctrl Q", "Esci dall'app"),
    ("File", "Invio", "Apri"),
    ("File", "F2", "Rinomina"),
    ("File", "Spazio", "Anteprima rapida"),
    ("File", "Canc", "Sposta nel Cestino"),
    ("File", "Alt ← →", "Indietro e avanti"),
    ("File", "Alt ↑", "Cartella superiore"),
    ("File", "Ctrl Maiusc N", "Nuova cartella"),
    ("File", "Ctrl 1 2 3 4", "Icone, compatta, dettagli, colonne"),
    ("File", "Ctrl L", "Scrivi il percorso"),
    ("File", "Ctrl F", "Cerca"),
    ("File", "Ctrl H", "File nascosti"),
    ("File", "Ctrl T", "Nuova scheda"),
    ("File", "F3", "Dividi la vista"),
    ("File", "F4", "Terminale"),
];

/// Id dei comandi (☰, verbi, caselle, elenco a sinistra, risultati di Cerca).
const ALL: u16 = 1100;
const DEFAULTS: u16 = 1101;
const SEARCH: u16 = 1102;
const SIDE: u16 = 1104;
const MARK: u16 = 1103;
const FOUND: u16 = 4000;
/// Aspetto, «Un'altra app»; poi chiara, scura e × di ogni riga di `luci_righe`.
const LUCI: u16 = 2200;
/// Bluetooth: interruttore, cerca, sì, no; da 10 gli abbinati, da 40 i vicini, da 72 collega o scollega un abbinato.
const BT: u16 = 2100;
/// Suono: uscita automatica e poi le uscite, da 50 lo stesso per il microfono.
const SUONO: u16 = 1200;
const SUONO_IN: u16 = SUONO + 50;
/// Suono: i suoni della sveglia.
const SVEGLIA: u16 = 1300;

pub struct Settings {
    /// Ciò che si sta muovendo (id dell'interruttore, 0 = il pannello che entra) e da quando.
    moto: Option<(u16, u32)>,
    /// Il fuoco si è appena mosso: il disegno scorre per mostrarlo (se no la rotella resta libera).
    segui: bool,
    pub pane: Pane,
    /// C'è il trackpad (dall'ultimo disegno).
    tp: bool,
    /// Riga scelta nell'elenco del telefono a tasti.
    tsel: usize,
    /// Controlli dell'ultimo disegno: zona, id, scelto, riga.
    hits: Vec<(Rect, u16, bool, usize)>,
    /// Cursori: zona, id, valore (0..=1000), riga.
    sliders: Vec<(Rect, u16, i32, usize)>,
    /// Righe (o caselle, o risultati) dell'ultimo disegno: le frecce vanno da una all'altra.
    rows: Vec<Rect>,
    drag: Option<u16>,
    scroll: i32,
    view: Rect,
    content_h: i32,
    /// Isola della barra laterale e suo scorrimento (la rotella sopra l'isola).
    lato: Lato,
    pub updates: Updates,
    /// Nuova password (mostrata a pallini).
    pub pw: ui::TextField,
    /// La scheda di cui si scrive l'indirizzo (in `pw`), e se la riga non si capiva.
    mano: Option<(String, bool)>,
    /// Pagina d'apertura: le caselle, o i risultati di Cerca (Esc dal pannello la riapre).
    pub home: bool,
    /// La barra laterale chiusa dal suo tasto, e se il foglio è largo abbastanza per averla.
    chiusa: bool,
    larga: bool,
    /// Casella o risultato scelto nell'apertura; riga col fuoco nel pannello.
    sel: usize,
    focus: Option<usize>,
    /// Il fuoco si vede solo dopo le frecce (col puntatore no).
    kbd: bool,
    cols: usize,
    /// Cerca: testo e risultati (pannello, voce; voce vuota = il pannello).
    pub q: ui::TextField,
    found: Vec<(Pane, &'static str)>,
    /// Pannello da cui si è cominciato a cercare: Esc ci torna.
    da: Option<Pane>,
    /// Voce scelta in Cerca: la riga prende il fuoco al disegno.
    mark: &'static str,
    /// Evidenzia le modifiche (KDE): le righe diverse dai predefiniti hanno il segno del sigillo.
    pub hl: bool,
    /// Pannelli con scelte diverse dai predefiniti, voci cambiate del pannello, riga in fondo.
    busy: Vec<Pane>,
    changed: Vec<&'static str>,
    stat: String,
    /// Passo del primo avvio (0-4); 5 = fatto o saltato (`crate::setup`).
    pub wizard: usize,
    /// «Togli le versioni vecchie» aspetta la conferma (un secondo clic).
    prune: bool,
    /// VPN: «Togli» aspetta la conferma; perché l'ultimo file non andava bene.
    vpn_via: bool,
    vpn_err: &'static str,
    /// «Luce delle app» mostra tutte le app, per sceglierne un'altra.
    luci: bool,
    /// Reti Wi-Fi trovate, quella scelta e l'ultimo esito.
    reti: Vec<crate::wifi::Rete>,
    rete: Option<usize>,
    esito: String,
    /// Lavoro della radio in corso; se è un collegamento, se la rete ha una password.
    radio: Option<(u32, Option<bool>)>,
    /// La rete collegata com'è disegnata.
    wifi: (bool, Option<crate::wifi::Stato>),
    /// Il Bluetooth com'è disegnato, e l'abbinato di cui «Dimentica» aspetta la conferma.
    bt: (bool, Option<crate::bluetooth::Stato>),
    bt_via: Option<crate::bluetooth::Id>,
    /// Il volume e le porte del suono come sono disegnati.
    suono: (i32, Vec<crate::porte::Porta>),
}

/// Impostazioni di base del telefono a tasti (docs/tastierino.md): una riga per scelta, ◄ ► la cambiano.
const BASE: [&str; 5] = ["Menu", "Luce", "Sfondo", "Testo", "Lingua"];

/// Le scelte dello sfondo; «Immagine» c'è quando la persona ne ha scelta una («Imposta come sfondo» del
/// menu del file, come Windows), e si torna alle altre con un clic.
fn sfondi(cfg: &Config) -> Vec<(&'static str, u16, bool)> {
    let w = cfg.wallpaper;
    let mut v = alloc::vec![("Dinamico", 37, w == Wallpaper::Dynamic), ("Tramonto", 38, w == Wallpaper::Single), ("Tinta", 39, w == Wallpaper::Solid)];
    if w == Wallpaper::Photo {
        v.push(("Immagine", 35, true));
    }
    v
}

/// Prima scelta di «Rete per app»: un id per scelta e per riga, nell'ordine di `reti_app`.
const VIE: u16 = 2400;
const N_VIE: usize = crate::vie::SCELTE.len();
/// VPN: accesa, per tutte le app, togli, incolla; da `VPN_FILE` i file trovati.
const VPN: u16 = 630;
const VPN_FILE: u16 = 640;

/// I file `.conf` di WireGuard fra i documenti (non nel Cestino), al più sei.
fn vpn_file(fs: &crate::fs::Fs) -> Vec<crate::fs::Id> {
    use crate::fs::Kind;
    let testo = |id: crate::fs::Id| match &fs.node(id).kind {
        Kind::Text(t) | Kind::Code(t) => t.contains("PrivateKey"),
        _ => false,
    };
    let mut v = fs.all_of(fs.home, |k| matches!(k, Kind::Text(_) | Kind::Code(_)));
    v.retain(|&id| fs.node(id).name.ends_with(".conf") && testo(id) && !fs.nel_cestino(id));
    v.truncate(6);
    v
}

/// Chi esce in rete e si può legare a un tipo di scheda: nome, chiave di `crate::vie`, cosa fa.
/// Le app isolate di HaikuOS non ci sono: per ora non aprono connessioni.
fn reti_app(fs: &crate::fs::Fs, cfg: &Config) -> Vec<(&'static str, String, &'static str)> {
    use crate::{pacchetti, vie};
    let net = haiku_caps::Caps::NET.bits();
    let mut v = vec![(vie::BROWSER, vie::BROWSER.into(), "Pagine e file scaricati"), (vie::AGGIORNAMENTI, vie::AGGIORNAMENTI.into(), "Scarica le versioni nuove")];
    if cfg.pw_online {
        v.push((vie::PASSWORD, vie::PASSWORD.into(), "Controllo in rete"));
    }
    // I programmi Linux e Windows, da quando chiedono la rete.
    let chiede = |k: &str| crate::perms::get(k).0 & net != 0;
    v.extend(pacchetti::elenco(fs).into_iter().filter(|&n| pacchetti::origine(n) != haiku_pkg::Origin::Haiku).map(|n| (pacchetti::nome(n), pacchetti::chiave(n), "App installata")).filter(|a| chiede(&a.1)));
    if chiede(crate::linux::TERMINALE) {
        v.push(("Terminale", crate::linux::TERMINALE.into(), "Programmi Linux scritti a mano"));
    }
    v
}

/// Una riga per ogni permesso chiesto, app di sistema e poi installate: nome, chiave, bit.
fn permessi(fs: &crate::fs::Fs) -> Vec<(&'static str, String, u32)> {
    use crate::{apps::iso, pacchetti};
    let mie = iso::PROGS[..iso::TESTO_BIS as usize].iter().enumerate().map(|(i, p)| (p.title, p.title.into(), iso::wants(i as u8)));
    let altre = pacchetti::elenco(fs).into_iter().filter_map(|n| {
        // Un'app Linux non dichiara niente: c'è da quando ha chiesto qualcosa.
        let k = pacchetti::chiave(n);
        Some((pacchetti::nome(n), k.clone(), pacchetti::app(n)?.caps | crate::perms::get(&k).0))
    });
    // I programmi Linux del Terminale, da quando uno ha chiesto qualcosa.
    let t = crate::linux::TERMINALE;
    let linux = Some((t, t.into(), crate::perms::get(t).0)).filter(|x| x.2 != 0);
    mie.chain(altre).chain(linux)
        .flat_map(|(n, k, c): (_, String, u32)| (0..32).map(|b| 1u32 << b).filter(move |b| c & b & !haiku_caps::Caps::FREE.bits() != 0).map(move |b| (n, k.clone(), b)))
        .collect()
}

impl Settings {
    /// Le categorie che questo computer ha.
    fn panes(&self) -> &'static [(Pane, Sym, &'static str, &'static str)] {
        &PANES[..PANES.len() - !self.tp as usize]
    }

    /// Le app con una luce loro e, scegliendone un'altra, tutte.
    fn luci_righe(&self, luci: &[(AppKind, bool)]) -> Vec<(AppKind, Option<bool>)> {
        let altre = ALL_APPS.iter().filter(|&&a| self.luci && a != AppKind::Isolata && !luci.iter().any(|l| l.0 == a));
        luci.iter().map(|&(a, s)| (a, Some(s))).chain(altre.map(|&a| (a, None))).collect()
    }

    /// Le scelte dello sfondo nella zona `c`; con «Immagine» la zona si allarga verso l'etichetta.
    fn scelte_sfondo(&mut self, p: &mut Painter, cx: &mut Ctx, c: Rect, cfg: &Config) {
        let v = sfondi(cfg);
        let k = 80 * (v.len() as i32 - 3);
        self.choice(p, cx, Rect::new(c.x - k, c.y, c.w + k, c.h), &v);
    }

    /// Valore a parole e id della scelta dopo/prima di quella di adesso (`dir` ±1).
    fn base(cfg: &Config, riga: usize, dir: i32) -> (&'static str, u16) {
        let giro = |v: &[(&'static str, u16)], i: usize| v[(i as i32 + dir).rem_euclid(v.len() as i32) as usize];
        match riga {
            0 => giro(&[("Icone", 170), ("Elenco", 171)], !cfg.menu_icone as usize),
            1 => giro(&[("Segue l'ora", 3), ("Chiara", 1), ("Scura", 2)], match cfg.mode { Mode::Auto => 0, Mode::Light => 1, _ => 2 }),
            2 => {
                let v = sfondi(cfg);
                let i = v.iter().position(|c| c.2).unwrap_or(0);
                giro(&v.into_iter().map(|c| (c.0, c.1)).collect::<Vec<_>>(), i)
            }
            3 => {
                let t = if dir > 0 { (cfg.text_pct + 25).min(200) } else { (cfg.text_pct - 25).max(100) };
                (["100%", "125%", "150%", "175%", "200%"][((t - 100) / 25) as usize], 200 + t as u16)
            }
            _ => giro(&[("Italiano", 94), ("English", 95)], (crate::lang::get() == crate::lang::Lang::En) as usize),
        }
    }

    fn draw_tasti(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let cfg = *cx.cfg;
        for (i, nome) in BASE.iter().enumerate() {
            let rr = Rect::new(r.x + 4, r.y + 4 + i as i32 * (th.row_h + 2), r.w - 8, th.row_h);
            let on = i == self.tsel;
            p.rrect(rr, 3, if on { th.text } else { th.control });
            let ink = if on { th.window } else { th.text };
            p.text(rr.x + 6, rr.y + (rr.h - th.fs * 5 / 4) / 2, th.fs, tr(nome), ink);
            let v = Self::base(&cfg, i, 0).0;
            let v = if i == 3 { ["100%", "125%", "150%", "175%", "200%"][((cfg.text_pct - 100) / 25).clamp(0, 4) as usize] } else { tr(v) };
            let w = p.text_w(th.fs_small, v);
            p.text(rr.r() - w - 6, rr.y + (rr.h - th.fs_small * 5 / 4) / 2, th.fs_small, v, ink);
        }
    }

    fn keys_tasti(&mut self, cx: &mut Ctx, k: Key) -> bool {
        let n = BASE.len();
        match k {
            Key::Down => self.tsel = (self.tsel + 1) % n,
            Key::Up => self.tsel = (self.tsel + n - 1) % n,
            Key::Left | Key::Right | Key::Enter => {
                let (_, id) = Self::base(cx.cfg, self.tsel, if k == Key::Left { -1 } else { 1 });
                if id >= 200 {
                    cx.cfg.text_pct = id as i32 - 200;
                    cx.reqs.push(Req::Restyle);
                } else {
                    self.act(cx, id);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn new() -> Settings {
        let (pw, q) = (ui::TextField::default(), ui::TextField::default());
        let (hits, sliders, rows, found, busy, changed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        Settings { moto: None, segui: false, pane: Pane::Quick, tp: false, tsel: 0, hits, sliders, rows, drag: None, scroll: 0, view: Rect::default(), content_h: 0, lato: Lato::default(), updates: Updates::new(), pw, home: true, chiusa: false, larga: false, sel: 0, focus: None, kbd: false, cols: 1, q, found, da: None, mark: "", hl: false, busy, changed, stat: String::new(), wizard: if crate::setup::is_done() { 5 } else { 0 }, prune: false, vpn_via: false, vpn_err: "", luci: false, reti: Vec::new(), rete: None, esito: String::new(), radio: None, wifi: (true, None), bt: (true, None), bt_via: None, suono: (0, Vec::new()), mano: None }
    }

    /// Scelte diverse dai predefiniti (pannelli e voci del pannello) e riga in fondo: dopo ogni
    /// cambio, così verbi e ☰ sono già giusti prima del disegno.
    /// La radio ha finito, o la rete è cambiata da sola? Vero se c'è da ridisegnare.
    fn radio_tick(&mut self) -> bool {
        if !self.home && self.pane == Pane::Bluetooth && (crate::bluetooth::acceso(), crate::bluetooth::stato()) != self.bt {
            return true;
        }
        let Some((id, protetta)) = self.radio else { return !self.home && self.pane == Pane::Network && (crate::wifi::acceso(), crate::wifi::stato()) != self.wifi };
        let Some(r) = crate::wifi::esito(id) else { return false };
        self.radio = None;
        if r.is_ok() {
            self.rete = None;
        }
        self.esito = match (r, protetta) {
            (Err(e), None) => format!("Non cerco: {e}"),
            (Err(e), Some(_)) => format!("Non collegata: {e}"),
            (Ok(v), None) => {
                self.reti = v;
                if self.reti.is_empty() { "Nessuna rete trovata".into() } else { String::new() }
            }
            (Ok(_), Some(true)) => "Collegata · password in Password".into(),
            (Ok(_), Some(false)) => "Collegata".into(),
        };
        true
    }

    fn sync(&mut self, cfg: &Config, def: &Config) {
        let d = diverse(cfg, def);
        self.busy = d.iter().map(|&i| VOCI[i].0).collect();
        self.changed = d.iter().filter(|&&i| VOCI[i].0 == self.pane).map(|&i| VOCI[i].1).collect();
        self.changed.dedup();
        self.stat = if self.home && self.wizard < 5 {
            tr("Invio va avanti, Esc salta").into()
        } else if self.home {
            tr(if self.q.text.is_empty() { "Scrivi per cercare un'impostazione" } else { "Invio apre la voce" }).into()
        } else if self.changed.is_empty() {
            tr("Come i predefiniti").into()
        } else {
            format!("{}: {}", tr("Diverse dai predefiniti"), self.changed.len())
        };
    }

    /// Apre un pannello; con `mark` la riga cercata prende il fuoco.
    fn open(&mut self, pn: Pane, mark: &'static str) {
        (self.pane, self.home, self.scroll, self.focus, self.mark) = (pn, false, 0, None, mark);
        self.prune = false;
        (self.vpn_via, self.vpn_err) = (false, "");
        (self.rete, self.mano) = (None, None);
        self.kbd |= !mark.is_empty();
        self.da = None;
        self.q.set("");
        self.refind();
    }

    /// Risultati di Cerca: pannelli per nome o sinonimo, poi le voci per nome.
    fn refind(&mut self) {
        let q = crate::fs::lower(self.q.text.trim());
        self.found.clear();
        self.sel = 0;
        if q.is_empty() {
            return;
        }
        let has = |s: &str| crate::fs::lower(s).contains(&q) || crate::fs::lower(tr(s)).contains(&q);
        for (i, p) in self.panes().iter().enumerate() {
            if has(p.2) || PANE_WORDS[i].contains(q.as_str()) {
                self.found.push((p.0, ""));
            }
        }
        let visibile = self.panes().len();
        for &(p, l) in VOCI {
            if (p as usize) < visibile && has(l) && !self.found.contains(&(p, l)) {
                self.found.push((p, l));
            }
        }
        self.found.truncate(12);
    }

    /// Comandi di navigazione, poi le scelte.
    fn act(&mut self, cx: &mut Ctx, id: u16) {
        let naviga = matches!(id, ALL | FOUND..) || (1000..1000 + PANES.len() as u16).contains(&id);
        self.moto = Some((if naviga { 0 } else { id }, cx.now_ms));
        match id {
            n if (1000..1000 + PANES.len() as u16).contains(&n) => self.open(PANES[(n - 1000) as usize].0, ""),
            // Tornando all'apertura le frecce ripartono dalla categoria lasciata, come in KDE.
            ALL => (self.home, self.scroll, self.sel, self.segui) = (true, 0, self.pane as usize, true),
            SEARCH => cx.reqs.push(Req::Cerca(true)),
            DEFAULTS => {
                predefiniti(cx.cfg, cx.def, self.pane);
                cx.reqs.push(Req::Restyle);
            }
            MARK => self.hl = !self.hl,
            SIDE => self.chiusa = !self.chiusa,
            160 => {
                self.wizard += 1;
                if self.wizard == 5 {
                    crate::setup::finish();
                }
            }
            172 => cx.reqs.push(Req::Launch(AppKind::Disks)),
            180 => cx.reqs.push(Req::Silence(!cx.silence)),
            181 => {
                if self.prune {
                    let n = cx.fs.prune_seals();
                    cx.reqs.push(Req::Notify { app: AppKind::Settings, title: "Versioni vecchie tolte".into(), body: format!("{n} versioni") });
                }
                self.prune = !self.prune;
            }
            161 | 162 => {
                crate::setup::finish();
                self.wizard = 5;
                if id == 162 {
                    self.open(Pane::Security, "");
                }
            }
            FOUND.. => {
                if let Some(&(p, l)) = self.found.get((id - FOUND) as usize) {
                    self.open(p, l);
                    cx.reqs.push(Req::Cerca(false));
                }
            }
            LUCI => self.luci = !self.luci,
            LUCI..=2399 => {
                let k = (id - LUCI - 1) as usize;
                if let Some(&(a, _)) = self.luci_righe(cx.luci).get(k / 3) {
                    cx.reqs.push(Req::Luce(a, [Some(false), Some(true), None][k % 3]));
                    self.luci = false;
                }
            }
            700..=799 => {
                if let Some((e, _)) = cx.predefinite.get((id - 700) as usize) {
                    cx.reqs.push(Req::Predefinita(e.clone(), None));
                }
            }
            _ => self.apply(cx, id),
        }
        self.sync(cx.cfg, cx.def);
    }

    /// Applica un controllo (id) alla configurazione.
    fn apply(&mut self, cx: &mut Ctx, id: u16) {
        // Aggiornamenti (docs/aggiornamenti.md): il lavoro lo fa il kernel, qui solo lo stato.
        match id {
            110 => {
                self.updates.check(cx.cfg.upd_anteprima);
                return;
            }
            // Il lavoro parte in `tick`, dopo che «Scaricamento» è sullo schermo.
            111 => {
                if matches!(self.updates.status, Status::Available(_)) {
                    self.updates.status = Status::Working(false);
                }
                return;
            }
            113 => return self.updates.reboot(),
            114 => {
                self.updates.rollback();
                return;
            }
            // Permessi delle app: 3000 + riga di `permessi`.
            3000..=3999 => {
                if let Some((_, k, bit)) = permessi(cx.fs).get(id as usize - 3000) {
                    crate::perms::set(k, *bit, crate::perms::get(k).1 & bit == 0);
                }
                return;
            }
            // Rete per app: `VIE` + `N_VIE` per riga + scelta.
            VPN => return crate::vpn::accendi(crate::vpn::get().is_some_and(|v| !v.accesa)),
            631 => return crate::vpn::set_tutto(!crate::vpn::tutto()),
            // Togli: la prima volta chiede, la seconda toglie.
            632 => {
                if self.vpn_via {
                    crate::vpn::togli();
                }
                self.vpn_via = !self.vpn_via;
                return;
            }
            633 => {
                self.vpn_err = crate::vpn::importa("Incollata", cx.clip).err().unwrap_or("");
                return;
            }
            VPN_FILE..=645 => {
                if let Some(&f) = vpn_file(cx.fs).get((id - VPN_FILE) as usize) {
                    let n = cx.fs.node(f);
                    if let crate::fs::Kind::Text(t) | crate::fs::Kind::Code(t) = &n.kind {
                        self.vpn_err = crate::vpn::importa(&n.name, t).err().unwrap_or("");
                    }
                }
                return;
            }
            VIE..=2999 => {
                let k = (id - VIE) as usize;
                if let Some((_, chi, _)) = reti_app(cx.fs, cx.cfg).get(k / N_VIE) {
                    crate::vie::set(chi, crate::vie::SCELTE[k % N_VIE].0);
                }
                return;
            }
            120 if !self.pw.text.is_empty() => {
                cx.reqs.push(Req::SetPassword(Some(core::mem::take(&mut self.pw.text))));
                self.pw.set("");
                return;
            }
            94 | 95 => {
                crate::lang::set(if id == 95 { crate::lang::Lang::En } else { crate::lang::Lang::It });
                cx.reqs.push(Req::Restyle);
                return;
            }
            600 if self.radio.is_none() => {
                (self.rete, self.esito) = (None, "Cerco le reti vicine…".into());
                self.radio = Some((crate::wifi::cerca(), None));
                return;
            }
            601 if self.radio.is_none() => {
                if let Some(r) = self.rete.and_then(|k| self.reti.get(k)) {
                    match crate::wifi::collega(r, &self.pw.text, crate::apps::passwords::unix(cx.time) * 1000) {
                        Ok(id) => {
                            self.esito = format!("Mi collego a {}…", r.nome);
                            self.radio = Some((id, Some(r.protetta)));
                            self.pw.set("");
                        }
                        Err(e) => self.esito = format!("Non collegata: {e}"),
                    }
                }
                return;
            }
            BT..=2199 => {
                use crate::bluetooth as b;
                let s = b::stato().unwrap_or_default();
                let via = self.bt_via.take();
                match id - BT {
                    0 => b::accendi(!b::acceso()),
                    1 => b::cerca(),
                    n @ (2 | 3) => b::rispondi(n == 2),
                    n @ 10..=39 => {
                        if let Some(d) = s.abbinati.get(n as usize - 10) {
                            if via == Some(d.id) { b::dimentica(&d.id) } else { self.bt_via = Some(d.id) }
                        }
                    }
                    n @ 72.. => {
                        if let Some(d) = s.abbinati.get(n as usize - 72) {
                            b::collega(&d.id, !d.collegato);
                        }
                    }
                    n => {
                        if let Some(d) = s.vicini.get((n as usize).wrapping_sub(40)) {
                            b::abbina(&d.id);
                        }
                    }
                }
                return;
            }
            SVEGLIA..=1302 => {
                cx.cfg.sveglia_suono = (id - SVEGLIA) as u32;
                cx.reqs.push(Req::ProvaSveglia);
            }
            SUONO..=1299 => {
                use crate::porte as s;
                let (entra, k) = (id >= SUONO_IN, (id - SUONO) as usize % 50);
                return s::scegli(entra, self.suono.1.iter().filter(|q| q.ingresso == entra).nth(k.wrapping_sub(1)));
            }
            603 => {
                crate::wifi::accendi(!crate::wifi::acceso());
                (self.rete, self.esito) = (None, String::new());
                self.reti.clear();
                return;
            }
            602 => {
                crate::wifi::scollega();
                self.esito.clear();
                return;
            }
            600 | 601 => return,
            MANO..=659 => {
                if let Some(s) = crate::net::schede().get((id - MANO) as usize) {
                    self.pw.set(&crate::net::manuale(&s.nome).map_or(String::new(), |m| m.riga()));
                    (self.mano, self.rete) = (Some((s.nome.clone(), false)), None);
                    // Il fuoco va sul campo appena aperto, se no i tasti restano alla riga cliccata.
                    self.mark = "Indirizzo a mano";
                }
                return;
            }
            604 => {
                let Some((nome, _)) = self.mano.take() else { return };
                let m = crate::net::Mano::leggi(&self.pw.text);
                if m.is_none() && !self.pw.text.trim().is_empty() {
                    self.mano = Some((nome, true));
                } else {
                    crate::net::set_manuale(&nome, m);
                    self.pw.set("");
                }
                return;
            }
            n if (2000..2100).contains(&n) => {
                (self.rete, self.mano) = (Some((n - 2000) as usize), None);
                self.mark = "Password della rete";
                self.pw.set("");
                self.esito.clear();
                return;
            }
            121 => {
                cx.reqs.push(Req::SetPassword(None));
                self.pw.set("");
                return;
            }
            _ => {}
        }
        let c = &mut *cx.cfg;
        match id {
            170 => c.menu_icone = true,
            171 => c.menu_icone = false,
            1 => c.mode = Mode::Light,
            2 => c.mode = Mode::Dark,
            3 => c.mode = Mode::Auto,
            10..=17 => c.accent = (id - 10) as usize,
            20 => c.blur = !c.blur,
            30 => c.dock = if c.dock == DockPos::Bottom { DockPos::Bottom } else { DockPos::Floating },
            32 => c.dock = DockPos::Left,
            33 => c.dock = DockPos::Right,
            70 => c.dock = if c.dock == DockPos::Floating { DockPos::Bottom } else { DockPos::Floating },
            71 => c.dock_start = !c.dock_start,
            72 => c.dock_hide = DockHide::Never,
            73 => c.dock_hide = DockHide::Auto,
            74 => c.dock_hide = DockHide::Dodge,
            75 => c.dock_hide = DockHide::Fullscreen,
            76 => c.task_line = false,
            77 => c.task_line = true,
            78 => c.dock_trash = !c.dock_trash,
            79 => c.dock_minimized = !c.dock_minimized,
            80 => c.launch = if c.launch == crate::config::Launch::Bounce { crate::config::Launch::Progress } else { crate::config::Launch::Bounce },
            81 => c.dynamic_spaces = !c.dynamic_spaces,
            82 => c.hot_corner = !c.hot_corner,
            83 => c.full_space = !c.full_space,
            84 => c.barra = !c.barra,
            112 => c.upd_auto = !c.upd_auto,
            115 => c.upd_anteprima = !c.upd_anteprima,
            85 => c.batt_pct = !c.batt_pct,
            86..=88 => c.isole = (id - 86) as u32,
            89 => c.bar = if c.bar == Bar::TopAuto { Bar::TopFixed } else { Bar::TopAuto },
            90 => c.barra_full = !c.barra_full,
            91 => c.icone_titolo = !c.icone_titolo,
            92 => c.nomi = !c.nomi,
            34 => c.magnify = if c.magnify > 100 { 100 } else { 150 },
            36 => c.desktop_icons = !c.desktop_icons,
            37 => c.wallpaper = Wallpaper::Dynamic,
            38 => c.wallpaper = Wallpaper::Single,
            39 => c.wallpaper = Wallpaper::Solid,
            40 => c.buttons_left = true,
            41 => c.buttons_left = false,
            43 => c.buttons = ButtonStyle::Flat,
            44 => c.title = TitleAlign::Toolbar,
            45 => c.title = TitleAlign::Center,
            46 => c.title = TitleAlign::Left,
            49 => c.tiling = !c.tiling,
            50 => c.hover_symbols = !c.hover_symbols,
            51 => c.buttons = ButtonStyle::Boxed,
            52 => c.buttons = ButtonStyle::Seal,
            29 => c.dock = DockPos::Panel,
            28 => c.dock = DockPos::Horizon,
            130..=134 => c.forma = [Forma::Auto, Forma::Scrivania, Forma::Tablet, Forma::Telefono, Forma::Console][(id - 130) as usize],
            // Movimento: pieno (con la molla), calmo, fermo.
            140 => (c.anim_ms, c.spring) = (260, true),
            141 => (c.anim_ms, c.spring) = (180, false),
            142 => (c.anim_ms, c.spring) = (0, false),
            143 | 144 => c.left_hand = id == 144,
            621 => crate::messaggi_dati::request_ghost(),
            620 => c.pw_online = !c.pw_online,
            622 => c.volume_pari = !c.volume_pari,
            182 => c.naturale = !c.naturale,
            230 => c.tp_tocco = !c.tp_tocco,
            231 => c.tp_destro = !c.tp_destro,
            232 => c.tp_naturale = !c.tp_naturale,
            233 => c.tp_inerzia = !c.tp_inerzia,
            234 => c.tp_zoom = !c.tp_zoom,
            235 => c.tp_tre = !c.tp_tre,
            200..=207 => c.muti ^= 1 << (id - 200),
            210..=213 => c.tasto_ritardo = 250 * (id - 209) as u32,
            214..=216 => c.tasto_frequenza = 10 * (id - 213) as u32,
            220 | 221 => {
                let n = haiku_orologio::CITIES.len() as u32;
                c.citta = (c.citta + if id == 221 { 1 } else { n - 1 }) % n;
            }
            222..=227 => {
                const PASSI: [i32; 6] = [-86_400, 86_400, -3600, 3600, -60, 60];
                haiku_orologio::SHIFT.fetch_add(PASSI[(id - 222) as usize], core::sync::atomic::Ordering::Relaxed);
                return;
            }
            183..=186 => c.blocco = BLOCCHI[(id - 183) as usize].1,
            190..=193 => c.quiet = (id - 190) as u32,
            610..=615 => crate::messaggi_dati::request_sync(haiku_messaggi::finestre_intervalli()[(id - 610) as usize]),
            150..=153 => {
                let (_, m, a, w) = ATMOSFERE[(id - 150) as usize];
                (c.mode, c.accent, c.wallpaper) = (m, a, w);
            }
            60 => c.spaces = (c.spaces + 1).min(9),
            61 => c.spaces = c.spaces.saturating_sub(1).max(1),
            _ => return,
        }
        cx.reqs.push(Req::Restyle);
    }

    fn slider_set(&mut self, cx: &mut Ctx, id: u16, v: i32) {
        let c = &mut *cx.cfg;
        match id {
            100 => c.radius_u = 1 + v * 4 / 1000,
            103 => c.magnify = 100 + v * 100 / 1000,
            101 => c.dock_size = 32 + v * 48 / 1000,
            102 => c.text_pct = 100 + v * 100 / 1000,
            104 => return (cx.media.volume, cx.media.muto) = (v, 0),
            105 => return *cx.brightness = 150 + v * 850 / 1000,
            106 => c.mouse_pct = MOUSE.0 + v * (MOUSE.1 - MOUSE.0) / 1000,
            108 => c.tp_pct = MOUSE.0 + v * (MOUSE.1 - MOUSE.0) / 1000,
            107 => c.sveglia_vol = 10 + v * 90 / 1000,
            _ => return,
        }
        cx.reqs.push(Req::Restyle);
        self.sync(cx.cfg, cx.def);
    }

    /// Una riga: etichetta e sotto la spiegazione; a destra la zona del controllo. Ha il segno del
    /// sigillo se è diversa dai predefiniti e prende il fuoco se è la voce cercata.
    fn row(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, w: i32, label: &'static str, sub: &str) -> Rect {
        let th = cx.th;
        self.voce(r, label);
        if self.hl && self.changed.contains(&label) {
            p.rrect(Rect::new(r.x + 4, r.y + 8, 3, r.h - 16), 1, th.seal);
        }
        gruppo::riga(p, cx.icons, r, &Riga::new(label, sub).fine(if w == 0 { Fine::No } else { Fine::Posto(w) }), th)
    }

    /// Le frecce passano da qui; prende il fuoco se è la voce cercata.
    fn voce(&mut self, r: Rect, label: &str) {
        if self.mark == label {
            (self.focus, self.mark, self.segui) = (Some(self.rows.len()), "", true);
        }
        self.rows.push(r);
    }

    /// Riga col campo della password e il suo pulsante; dove è stretta il nome sta nel campo.
    #[allow(clippy::too_many_arguments)]
    fn segreto(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, label: &'static str, sub: &str, verbo: &str, id: u16) {
        let stretta = r.w < 480;
        let c = if stretta {
            self.voce(r, label);
            Rect::new(r.x + gruppo::M, r.y, r.w - 2 * gruppo::M, r.h)
        } else {
            self.row(p, cx, r, 286, label, sub)
        };
        let b = Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
        self.pw.campo(p, Rect::new(c.x, b.y, b.x - 8 - c.x, 26), if stretta { label } else { "" }, true, true, cx.th);
        ui::button(p, b, verbo, !self.pw.text.is_empty() || id != 120, cx.th);
        self.hit(b, id, false);
    }

    fn hit(&mut self, r: Rect, id: u16, on: bool) {
        self.hits.push((r, id, on, self.rows.len().saturating_sub(1)));
    }

    fn choice(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, opts: &[(&str, u16, bool)]) {
        let q = Rect::new(r.x, r.y + (r.h - 28) / 2, r.w, 28);
        let parole: Vec<&str> = opts.iter().map(|o| o.0).collect();
        let sel = opts.iter().position(|o| o.2).unwrap_or(opts.len());
        // Finestra stretta: un pulsante con la scelta di adesso, che passa alla successiva.
        if parole.len() > 1 && parole.iter().map(|t| p.text_w(cx.th.fs, t) + 12).sum::<i32>() > r.w {
            let b = Rect::new(r.r() - 120.min(r.w), q.y + 1, 120.min(r.w), 26);
            ui::button(p, b, parole[sel.min(parole.len() - 1)], false, cx.th);
            return self.hit(b, opts[(sel + 1) % opts.len()].1, false);
        }
        for (z, o) in ui::segmenti(p, q, &parole, sel, cx.mouse, cx.th).into_iter().zip(opts) {
            self.hit(z, o.1, o.2);
        }
    }

    fn toggle_at(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, on: bool, id: u16) {
        let tr = Rect::new(r.r() - 40, r.y, 40, r.h);
        let t = self.passo(cx, id);
        ui::toggle_moto(p, tr, on, t, cx.th);
        self.hit(tr, id, on);
    }

    /// A che punto è il movimento di `id` (0..=1024); con «Fermo» è subito arrivato.
    fn passo(&self, cx: &Ctx, id: u16) -> i32 {
        match self.moto {
            Some((m, t0)) if m == id && cx.cfg.anim_ms > 0 => ease((cx.now_ms.wrapping_sub(t0) * 1024 / cx.cfg.anim_ms).min(1024) as i32, false),
            _ => 1024,
        }
    }

    /// Cursore col valore in numeri a destra (bibbia, «Controlli»).
    fn slider(&mut self, p: &mut Painter, cx: &mut Ctx, c: Rect, v: i32, n: &str, id: u16) {
        let sr = ui::slider_num(p, cx.icons, c, v, None, n, false, cx.th);
        self.sliders.push((sr, id, v, self.rows.len().saturating_sub(1)));
    }

    /// Anteprima di una luce o di un'atmosfera: fondo, foglio con la barra dell'accento, nome sotto.
    #[allow(clippy::too_many_arguments)]
    fn card(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, (bg, sheet, acc): (u32, u32, u32), night: bool, on: bool, label: &str, id: u16) {
        let th = *cx.th;
        p.rrect(r, 8, rgb(bg));
        if night {
            let oc = p.clip_to(Rect::new(r.x + r.w / 2, r.y, r.w - r.w / 2, r.h));
            p.rrect(r, 8, rgb(0x0B1426));
            p.restore(oc);
        }
        let s = Rect::new(r.x + r.w / 6, r.y + r.h / 5, r.w * 2 / 3, r.h * 3 / 5);
        p.rrect(s, 4, rgb(sheet));
        p.rrect(Rect::new(s.x, s.y, s.w, (s.h / 6).max(4)), 3, rgb(acc));
        if on {
            p.stroke(r.inset(-3), 11, 2, th.accent);
        }
        p.text_center(Rect::new(r.x, r.b() + 4, r.w, th.fs + 8), th.fs_small, label, th.text, if on { Weight::Bold } else { Weight::Regular });
        self.hit(r, id, on);
    }

    /// Forma: tutte le scelte, o sullo stretto un pulsante che passa alla dopo.
    fn forma(&mut self, p: &mut Painter, cx: &mut Ctx, c: Rect, cfg: &Config) {
        let all = [Forma::Auto, Forma::Scrivania, Forma::Tablet, Forma::Telefono, Forma::Console];
        let k = all.iter().position(|&f| f == cfg.forma).unwrap_or(0);
        if self.view.w < 640 {
            self.choice(p, cx, c, &[(cfg.forma.nome(), 130 + (k as u16 + 1) % 5, true)]);
        } else {
            let opts: Vec<(&str, u16, bool)> = all.iter().enumerate().map(|(i, &f)| (f.nome(), 130 + i as u16, i == k)).collect();
            self.choice(p, cx, Rect::new(c.x - 200, c.y, c.w + 200, c.h), &opts);
        }
    }

    fn motion(&mut self, p: &mut Painter, cx: &mut Ctx, c: Rect, cfg: &Config) {
        let (on, calm) = (cfg.anim_ms > 0, !cfg.spring);
        self.choice(p, cx, c, &[("Pieno", 140, on && !calm), ("Calmo", 141, on && calm), ("Fermo", 142, !on)]);
    }

    fn accents(&mut self, p: &mut Painter, c: Rect, cfg: &Config) {
        let n = ACCENTS.len() as i32;
        for (i, (col, _)) in ACCENTS.iter().enumerate() {
            let cr = Rect::new(c.x + 6 + i as i32 * (c.w - 6) / n, c.cy() - 9, 18, 18);
            p.circle(cr.cx(), cr.cy(), 9, rgb(*col));
            if cfg.accent == i {
                p.circle(cr.cx(), cr.cy(), 3, rgb(0xFFFFFF));
            }
            self.hit(cr.inset(-2), 10 + i as u16, cfg.accent == i);
        }
    }

    fn lingua(&mut self, p: &mut Painter, cx: &mut Ctx, c: Rect) {
        let en = crate::lang::get() == crate::lang::Lang::En;
        self.choice(p, cx, c, &[("Italiano", 94, !en), ("English", 95, en)]);
    }

    /// Le quattro Atmosfere in fila (una riga sola per le frecce); restituisce l'altezza.
    fn atmosfere(&mut self, p: &mut Painter, cx: &mut Ctx, area: Rect, y: i32) -> i32 {
        let (fs, cfg) = (cx.th.fs, *cx.cfg);
        let w = ((area.w - 3 * 16) / 4).min(150);
        let h = w * 2 / 3;
        self.rows.push(Rect::new(area.x, y - 4, area.w, h + fs + 16));
        for (i, &(name, m, a, wp)) in ATMOSFERE.iter().enumerate() {
            let bg = match (m, wp) {
                (Mode::Dark, _) => 0x1B2A4A,
                (_, Wallpaper::Single) => 0xE9A46F,
                (_, Wallpaper::Solid) => 0xA9D3CF,
                _ => 0xBFD3E0,
            };
            let sheet = if m == Mode::Dark { 0x1A2D4F } else { 0xF7EFE7 };
            let on = cfg.mode == m && cfg.accent == a && cfg.wallpaper == wp;
            self.card(p, cx, Rect::new(area.x + i as i32 * (w + 16), y, w, h), (bg, sheet, ACCENTS[a].0), false, on, name, 150 + i as u16);
        }
        h + fs + 24
    }

    /// Riga `k` delle Scelte rapide (anche nel primo avvio).
    fn quick(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, k: usize) {
        let cfg = *cx.cfg;
        match k {
            0 => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Luce", "Segue l'ora, o sempre uguale");
                self.choice(p, cx, c, &[("Segue l'ora", 3, cfg.mode == Mode::Auto), ("Chiara", 1, cfg.mode == Mode::Light), ("Scura", 2, cfg.mode == Mode::Dark)]);
            }
            1 => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Accento", "");
                self.accents(p, c, &cfg);
            }
            2 => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Sfondo", "");
                self.scelte_sfondo(p, cx, c, &cfg);
            }
            3 => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Testo", "");
                self.slider(p, cx, c, (cfg.text_pct - 100) * 10, &format!("{}%", cfg.text_pct), 102);
            }
            4 => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Movimento", "Aperture, chiusure e tavoli");
                self.motion(p, cx, c, &cfg);
            }
            5 => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Mano", "Con la sinistra i tasti del mouse si scambiano");
                self.choice(p, cx, c, &[("Destra", 143, !cfg.left_hand), ("Sinistra", 144, cfg.left_hand)]);
            }
            6 => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Forma", cx.forma.nome());
                self.forma(p, cx, c, &cfg);
            }
            _ => {
                let c = self.row(p, cx, r, 206.min(r.w / 2), "Lingua", "");
                self.lingua(p, cx, c);
            }
        }
    }

    /// Primo avvio: un passo alla volta con la scelta vera; «Salta» e «Avanti» (o «Fatto») sono i verbi
    /// dell'intestazione, come nel primo avvio di GNOME.
    fn draw_wizard(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) {
        let th = *cx.th;
        let (title, sub) = WIZARD[self.wizard];
        p.text(a.x, a.y + 4, th.fs, &format!("{} · {}/5", tr("Primo avvio"), self.wizard + 1), th.text2);
        p.text_b(a.x, a.y + 12 + th.fs, th.fs * 3 / 2, title, th.text);
        p.text_fit(a.x, a.y + 18 + th.fs * 3, th.fs, sub, th.text2, a.w, Weight::Regular);
        let y = a.y + 30 + th.fs * 4;
        match self.wizard {
            3 => {
                self.atmosfere(p, cx, a, y);
            }
            4 => {
                let b = Rect::new(a.x, y, 200.min(a.w), th.row_h + 4);
                ui::button(p, b, "Persone", false, &th);
                self.rows.push(b);
                self.hit(b, 162, false);
            }
            k => {
                let r = gruppo::riquadro(p, a.x, y, a.w, 1, gruppo::alta(&th), &th);
                self.quick(p, cx, r, [7, 0, 5][k]);
            }
        }
        self.content_h = 0;
    }
}

impl Settings {
    /// Apertura: le caselle delle categorie (1a), o i risultati della Cerca nel titolo.
    fn draw_home(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect) {
        let th = *cx.th;
        let small = area.h < 400;
        let mut y = area.y + 6 - self.scroll;
        if !self.q.text.is_empty() {
            if self.found.is_empty() {
                p.text(area.x + 4, y, th.fs, "Nessuna impostazione trovata", th.text2);
            }
            let mut v = Vec::new();
            for i in 0..self.found.len() {
                let (pn, l) = self.found[i];
                let (_, s, name, _) = PANES[pn as usize];
                v.push(if l.is_empty() { Riga::new(name, "") } else { Riga::dato(l, name) }.segno(Segno::Sym(s)).scelta(i == self.sel));
            }
            let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
            for (i, z) in zone.iter().enumerate() {
                self.rows.push(z.0);
                self.hit(z.0, FOUND + i as u16, false);
            }
            y = sotto;
        } else {
            // Suggerimenti: solo quando qualcosa non va, con il bottone che porta alla cura.
            let mut sug: Vec<(&str, String, Pane)> = Vec::new();
            if matches!(self.updates.status, Status::Available(_) | Status::Ready(_)) {
                sug.push(("Aggiornamento pronto", updates::describe(&self.updates.status), Pane::Updates));
            }
            if crate::net::schede().iter().all(|s| s.ip == [0; 4]) {
                sug.push(("Nessuna rete", "Il sistema non ha un indirizzo".into(), Pane::Network));
            }
            let vecchie = cx.fs.prunable();
            if vecchie >= 50 {
                sug.push(("Versioni vecchie da togliere", format!("{vecchie} occupano spazio"), Pane::Disks));
            }
            if !sug.is_empty() {
                let rh = gruppo::alta(&th);
                let g = gruppo::riquadro(p, area.x, y, area.w, sug.len() as i32, rh, &th);
                for (k, (l, sub, pn)) in sug.iter().enumerate() {
                    let r = Rect::new(area.x, g.y + k as i32 * rh, area.w, rh);
                    let c = gruppo::riga(p, cx.icons, r, &Riga::new(*l, sub.as_str()).fine(Fine::Posto(96)), &th);
                    let b = Rect::new(c.r() - 96, c.y + (c.h - 26) / 2, 96, 26);
                    ui::button(p, b, "Risolvi", true, &th);
                    self.hit(b, 1000 + *pn as u16, false);
                }
                y = g.b() + 14;
            }
            let (tw_min, h) = if small { (180, th.row_h + 18) } else { (200, 40 + th.fs + th.fs_small + 28) };
            let cols = ((area.w + 14) / (tw_min + 14)).max(1);
            self.cols = cols as usize;
            let tw = (area.w - (cols - 1) * 14) / cols;
            for (i, &(pn, s, name, sub)) in self.panes().iter().enumerate() {
                let tr = Rect::new(area.x + (i as i32 % cols) * (tw + 14), y + (i as i32 / cols) * (h + 14), tw, h);
                self.rows.push(tr);
                let on = self.kbd && self.sel == i;
                let caldo = [0, 14, 28][p.tocco(tr) as usize];
                p.rrect(tr, 6, if on { th.accent } else { mix(th.sel_soft, th.text, caldo) });
                let (ink, ink2) = if on { (rgb(0xFFFFFF), rgb(0xFFFFFF)) } else { (th.text, th.text2) };
                // Tessera piena del pigmento della famiglia (manuale di design, 2ª ed.) col segno sopra.
                let pig = rgb(if th.dark { [0xF5B83D, 0x33C8F5, 0x3DDC97, 0xB68CFF, 0x93A0B2] } else { [0xC97C14, 0x2B6FD8, 0x208F5A, 0x7653D6, 0x5A6A80] }[i % 5]);
                let tile = |p: &mut Painter, cx: &mut Ctx, r: Rect| {
                    p.rrect(r, r.w * 26 / 100, pig);
                    draw_sym(p, cx.icons, s, r.inset(r.w / 5), th.on(pig));
                };
                if small {
                    let k = th.row_h - 6;
                    tile(p, cx, Rect::new(tr.x + 12, tr.y + (tr.h - k) / 2, k, k));
                    p.text_fit(tr.x + k + 22, tr.y + (tr.h - th.fs * 5 / 4) / 2, th.fs, name, ink, tr.w - k - 30, Weight::Regular);
                } else {
                    tile(p, cx, Rect::new(tr.x + 14, tr.y + 14, 32, 32));
                    p.text_fit(tr.x + 14, tr.y + 54, th.fs, name, ink, tr.w - 28, Weight::Regular);
                    p.text_fit(tr.x + 14, tr.y + 58 + th.fs, th.fs_small, sub, ink2, tr.w - 28, Weight::Regular);
                }
                if self.hl && self.busy.contains(&pn) {
                    p.circle(tr.r() - 12, tr.y + 12, 4, th.seal);
                }
                self.hit(tr, 1000 + i as u16, false);
            }
            y += ((self.panes().len() as i32 + cols - 1) / cols) * (h + 14);
        }
        self.content_h = y + self.scroll - area.y;
    }

    /// Un pannello: gruppi di righe come KDE e GNOME.
    fn draw_pane(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect) {
        let th = *cx.th;
        let mut y = area.y + 6 - self.scroll;
        let rh = gruppo::alta(&th);
        let cfg = *cx.cfg;
        macro_rules! group {
            ($n:expr) => {{
                let n: i32 = $n;
                let g = gruppo::riquadro(p, area.x, y, area.w, n, rh, &th);
                y = g.b() + 18;
                g.y
            }};
        }
        // Quanto posto vuole il controllo: 0 nessuno, 40 un interruttore; se non è detto, una scelta.
        macro_rules! line {
            ($g:expr, $k:expr, $l:expr, $s:expr) => { line!($g, $k, $l, $s, 206.min(area.w / 2)) };
            ($g:expr, $k:expr, $l:expr, $s:expr, $w:expr) => {
                self.row(p, cx, Rect::new(area.x, $g + $k * rh, area.w, rh), $w, $l, $s)
            };
        }
        // Anteprime in fila (atmosfere o luci): una riga sola per le frecce.
        let cards = |n: i32| {
            let w = ((area.w - (n - 1) * 16) / n).min(150);
            (w, w * 2 / 3)
        };
        match self.pane {
            Pane::Quick => {
                y += self.atmosfere(p, cx, area, y);
                let g = group!(8);
                for k in 0..8 {
                    self.quick(p, cx, Rect::new(area.x, g + k as i32 * rh, area.w, rh), k);
                }
            }
            Pane::Appearance => {
                let (w, h) = cards(3);
                self.rows.push(Rect::new(area.x, y - 4, area.w, h + th.fs + 16));
                let lights = [("Chiara", 1u16, Mode::Light, (0xDCE6EC, 0xF7EFE7)), ("Scura", 2, Mode::Dark, (0x0B1426, 0x1A2D4F)), ("Segue l'ora", 3, Mode::Auto, (0xDCE6EC, 0xF7EFE7))];
                for (i, &(label, id, m, (bg, sheet))) in lights.iter().enumerate() {
                    self.card(p, cx, Rect::new(area.x + i as i32 * (w + 16), y, w, h), (bg, sheet, cfg.accent_rgb()), i == 2, cfg.mode == m, label, id);
                }
                y += h + th.fs + 24;
                // Le app che non seguono la luce del sistema: chiara, scura, o × e tornano con le altre.
                // «Un'altra app» apre l'elenco di tutte.
                let v = self.luci_righe(cx.luci);
                let g = group!(v.len() as i32 + 1);
                for (k, &(a, luce)) in v.iter().enumerate() {
                    let r = Rect::new(area.x, g + k as i32 * rh, area.w, rh);
                    self.rows.push(r);
                    draw_app(p, cx.icons, a.icon(), Rect::new(r.x + 14, r.y + (rh - 24) / 2, 24, 24));
                    let cw = 150.min(r.w / 2);
                    p.text_fit(r.x + 48, r.y + (rh - th.fs * 5 / 4) / 2, th.fs, a.name(), th.text, r.w - cw - 100, Weight::Regular);
                    let id = LUCI + 1 + k as u16 * 3;
                    self.choice(p, cx, Rect::new(r.r() - cw - 44, r.y, cw, r.h), &[("Chiara", id, luce == Some(false)), ("Scura", id + 1, luce == Some(true))]);
                    if luce.is_some() {
                        let x = ui::chiudi(p, cx.icons, Rect::new(r.r() - 36, r.y + (rh - 22) / 2 - 10, 34, 40), &th);
                        self.hit(x, id + 2, false);
                    }
                }
                let c = line!(g, v.len() as i32, "Luce delle app", "Sempre chiara o sempre scura");
                self.choice(p, cx, Rect::new(c.r() - 120.min(c.w), c.y, 120.min(c.w), c.h), &[(if self.luci { "Meno" } else { "Un'altra app" }, LUCI, self.luci)]);
                let g = group!(4);
                let c = line!(g, 0, "Colore d'accento", "");
                self.accents(p, c, &cfg);
                let c = line!(g, 1, "Raggio degli angoli", "Fogli e pannelli");
                self.slider(p, cx, c, (cfg.radius_u - 1) * 1000 / 4, &format!("{}", cfg.radius_u), 100);
                let c = line!(g, 2, "Materiale sfocato", "Barra, menu e pannelli", 40);
                self.toggle_at(p, cx, c, cfg.blur, 20);
                let c = line!(g, 3, "Percentuale della batteria", "Nella barra in alto, accanto al segno", 40);
                self.toggle_at(p, cx, c, cfg.batt_pct, 85);
                let g = group!(3);
                let c = line!(g, 0, "Barre e isole", "In alto e in basso");
                self.choice(p, cx, allarga(c, area), &[("Isole", 86, cfg.isole == 0), ("Unica", 87, cfg.isole == 1), ("Trasparente", 88, cfg.isole == 2)]);
                let c = line!(g, 1, "Nascondi la barra", "Ricompare portando il puntatore in alto", 40);
                self.toggle_at(p, cx, c, cfg.bar == Bar::TopAuto, 89);
                let c = line!(g, 2, "Barra a tutto schermo", "Sempre visibile; spenta ricompare col puntatore in alto", 40);
                self.toggle_at(p, cx, c, cfg.barra_full, 90);
                let g = group!(2);
                let c = line!(g, 0, "Sfondo", "");
                self.scelte_sfondo(p, cx, c, &cfg);
                let c = line!(g, 1, "Icone sulla scrivania", "", 40);
                self.toggle_at(p, cx, c, cfg.desktop_icons, 36);
            }
            Pane::Dock => {
                // Come KDE: si vedono solo le voci che valgono per la posizione scelta.
                let oriz = cfg.dock == DockPos::Horizon;
                let bottom = matches!(cfg.dock, DockPos::Floating | DockPos::Bottom);
                let g = group!(1 + i32::from(bottom) + 2 * i32::from(!oriz));
                let mut k = 0;
                let c = line!(g, k, "Posizione", "");
                self.choice(p, cx, allarga(c, area), &[("Orizzonte", 28, oriz), ("Sinistra", 32, cfg.dock == DockPos::Left), ("In basso", 30, bottom), ("Destra", 33, cfg.dock == DockPos::Right), ("Pannello", 29, cfg.dock == DockPos::Panel)]);
                if bottom {
                    k += 1;
                    let c = line!(g, k, "Staccato dai bordi", "Barra fluttuante con margine", 40);
                    self.toggle_at(p, cx, c, cfg.dock == DockPos::Floating, 70);
                }
                if !oriz {
                    let c = line!(g, k + 1, "Allinea all'inizio", "Icone a sinistra (o in alto) invece che al centro", 40);
                    self.toggle_at(p, cx, c, cfg.dock_start, 71);
                    let c = line!(g, k + 2, "Dimensione", "");
                    self.slider(p, cx, c, (cfg.dock_size - 32) * 1000 / 48, &format!("{} pt", cfg.dock_size), 101);
                    let g = group!(2);
                    let c = line!(g, 0, "Ingrandimento", "Le icone crescono sotto il puntatore", 40);
                    self.toggle_at(p, cx, c, cfg.magnify > 100, 34);
                    let c = line!(g, 1, "Quanto ingrandire", "");
                    self.slider(p, cx, c, (cfg.magnify - 100).clamp(0, 100) * 10, &format!("{}%", cfg.magnify.max(100)), 103);
                }
                let g = group!(1);
                let c = line!(g, 0, "Nascondi", "");
                self.choice(p, cx, allarga(c, area), &[("Mai", 72, cfg.dock_hide == DockHide::Never), ("Sempre", 73, cfg.dock_hide == DockHide::Auto), ("Evita finestre", 74, cfg.dock_hide == DockHide::Dodge), ("Schermo intero", 75, cfg.dock_hide == DockHide::Fullscreen)]);
                let g = group!(if oriz { 2 } else { 4 });
                if oriz {
                    let c = line!(g, 0, "Nomi dei fogli", "Nell'isola al centro; spenti, una tessera per app", 40);
                    self.toggle_at(p, cx, c, cfg.nomi, 92);
                } else {
                    let c = line!(g, 0, "Indicatore dei fogli aperti", "");
                    self.choice(p, cx, c, &[("Punto", 76, !cfg.task_line), ("Linea", 77, cfg.task_line)]);
                    let c = line!(g, 2, "Rimbalzo all'avvio", "Altrimenti barra di avanzamento", 40);
                    self.toggle_at(p, cx, c, cfg.launch == crate::config::Launch::Bounce, 80);
                    let c = line!(g, 3, "Fogli ridotti nella barra", "Altrimenti nell'icona dell'app", 40);
                    self.toggle_at(p, cx, c, cfg.dock_minimized, 79);
                }
                let c = line!(g, 1, "Cestino nella barra", "", 40);
                self.toggle_at(p, cx, c, cfg.dock_trash, 78);
                p.text_fit(area.x + 4, y, th.fs_small, "Trascina un'icona della barra per riordinarla, fuori per toglierla", th.text2, area.w - 8, Weight::Regular);
                y += th.fs + 12;
            }
            Pane::Windows => {
                let g = group!(7);
                let c = line!(g, 0, "Pulsanti del foglio", "");
                self.choice(p, cx, c, &[("A sinistra", 40, cfg.buttons_left), ("A destra", 41, !cfg.buttons_left)]);
                let c = line!(g, 1, "Stile dei pulsanti", "");
                self.choice(p, cx, c, &[("Sigillo", 52, cfg.buttons == ButtonStyle::Seal), ("Simboli", 43, cfg.buttons == ButtonStyle::Flat), ("Riquadri", 51, cfg.buttons == ButtonStyle::Boxed)]);
                let c = line!(g, 2, "Titolo", "");
                self.choice(p, cx, c, &[("Nella barra", 44, cfg.title == TitleAlign::Toolbar), ("Centrato", 45, cfg.title == TitleAlign::Center), ("A sinistra", 46, cfg.title == TitleAlign::Left)]);
                let c = line!(g, 3, "Movimento", "Aperture, chiusure e tavoli");
                self.motion(p, cx, c, &cfg);
                let c = line!(g, 4, "Affianca trascinando ai bordi", "Metà sinistra, destra o tutto lo schermo", 40);
                self.toggle_at(p, cx, c, cfg.tiling, 49);
                let c = line!(g, 5, "Simboli sui pulsanti", "Al passaggio del puntatore", 40);
                self.toggle_at(p, cx, c, cfg.hover_symbols, 50);
                let c = line!(g, 6, "Icona dell'app", "Nell'isola in alto e nel titolo del foglio", 40);
                self.toggle_at(p, cx, c, cfg.icone_titolo, 91);
            }
            Pane::Spaces => {
                let g = group!(4);
                let c = line!(g, 0, "Numero di tavoli", &format!("{}", cfg.spaces));
                let b1 = Rect::new(c.r() - 70, c.cy() - 13, 32, 26);
                let b2 = Rect::new(c.r() - 32, c.cy() - 13, 32, 26);
                ui::button(p, b1, "−", false, &th);
                ui::button(p, b2, "+", false, &th);
                self.hit(b1, 61, false);
                self.hit(b2, 60, false);
                let c = line!(g, 1, "Tavoli dinamici", "Sempre uno vuoto in fondo; quelli vuoti si chiudono", 40);
                self.toggle_at(p, cx, c, cfg.dynamic_spaces, 81);
                let c = line!(g, 2, "Schermo intero su un tavolo proprio", "", 40);
                self.toggle_at(p, cx, c, cfg.full_space, 83);
                let c = line!(g, 3, "Angolo attivo in alto a sinistra", "Apre i Tavoli", 40);
                self.toggle_at(p, cx, c, cfg.hot_corner, 82);
                p.text_fit(area.x + 4, y, th.fs_small, "Super+Tab i Tavoli, Super+Ctrl+← → il tavolo vicino", th.text2, area.w - 8, Weight::Regular);
                y += th.fs + 12;
            }
            Pane::Trackpad => {
                y = gruppo::titolo(p, area.x, y, area.w, "Punta e clicca", &th);
                let g = group!(3);
                let c = line!(g, 0, "Velocità del trackpad", "");
                self.slider(p, cx, c, (cfg.tp_pct - MOUSE.0) * 1000 / (MOUSE.1 - MOUSE.0), &format!("{}%", cfg.tp_pct), 108);
                let c = line!(g, 1, "Tocca per cliccare", "Un tocco leggero vale un clic", 40);
                self.toggle_at(p, cx, c, cfg.tp_tocco, 230);
                let c = line!(g, 2, "Clic destro con due dita", "Premendo o toccando", 40);
                self.toggle_at(p, cx, c, cfg.tp_destro, 231);
                y = gruppo::titolo(p, area.x, y, area.w, "Scorrimento e zoom", &th);
                let g = group!(3);
                let c = line!(g, 0, "Scorrimento delle due dita", "Il contenuto segue le dita, come sul Mac", 40);
                self.toggle_at(p, cx, c, cfg.tp_naturale, 232);
                let c = line!(g, 1, "Scorrimento con inerzia", "Continua dopo aver alzato le dita", 40);
                self.toggle_at(p, cx, c, cfg.tp_inerzia, 233);
                let c = line!(g, 2, "Zoom con due dita", "Allargando o stringendo", 40);
                self.toggle_at(p, cx, c, cfg.tp_zoom, 234);
                y = gruppo::titolo(p, area.x, y, area.w, "Altri gesti", &th);
                let g = group!(1);
                let c = line!(g, 0, "Tre dita", "In su tutte le finestre, di lato cambia tavolo", 40);
                self.toggle_at(p, cx, c, cfg.tp_tre, 235);
            }
            Pane::Keys => {
                let g = group!(3);
                let c = line!(g, 0, "Mano", "Con la sinistra i tasti del mouse si scambiano");
                self.choice(p, cx, c, &[("Destra", 143, !cfg.left_hand), ("Sinistra", 144, cfg.left_hand)]);
                let c = line!(g, 1, "Velocità del puntatore", "");
                self.slider(p, cx, c, (cfg.mouse_pct - MOUSE.0) * 1000 / (MOUSE.1 - MOUSE.0), &format!("{}%", cfg.mouse_pct), 106);
                let c = line!(g, 2, "Scorrimento naturale", "La rotella muove il foglio come un dito", 40);
                self.toggle_at(p, cx, c, cfg.naturale, 182);
                let g = group!(2);
                let c = line!(g, 0, "Attesa prima di ripetere", "Tenendo giù un tasto");
                let r = cfg.tasto_ritardo;
                self.choice(p, cx, c, &[("Breve", 210, r <= 250), ("Media", 211, r == 500), ("Lunga", 212, r == 750), ("Molto lunga", 213, r >= 1000)]);
                let c = line!(g, 1, "Velocità di ripetizione", "");
                let f = cfg.tasto_frequenza;
                self.choice(p, cx, c, &[("Lenta", 214, f <= 10), ("Media", 215, f == 20), ("Veloce", 216, f >= 30)]);
                let mut cat = "";
                for (c2, k, d) in SHORTCUTS.iter() {
                    if *c2 != cat {
                        cat = c2;
                        y += 8;
                        y = gruppo::titolo(p, area.x, y, area.w, c2, &th);
                    }
                    if y > area.y - 30 && y < area.b() + 20 {
                        let kw = p.text_w(th.fs_small, k);
                        p.rrect(Rect::new(area.x + 6, y - 2, kw + 14, th.fs_small + 8), 5, th.sel_soft);
                        p.text(area.x + 13, y + 1, th.fs_small, k, th.text);
                        let kx = (area.w / 3).min(190);
                        p.text_fit(area.x + kx, y + 1, th.fs_small, d, th.text2, area.w - kx, Weight::Regular);
                    }
                    y += th.fs_small + 12;
                }
            }
            Pane::Display => {
                let g = group!(6);
                let c = line!(g, 0, "Risoluzione", "");
                let s = format!("{} × {} {}", cx.screen.0, cx.screen.1, tr("punti"));
                let sw = p.text_w(th.fs, &s);
                p.text(c.r() - sw, c.y + (c.h - th.fs * 5 / 4) / 2, th.fs, &s, th.text2);
                // Forma (docs/forme.md): sotto il nome quella in uso, a destra la scelta.
                let c = line!(g, 1, "Luminosità", "");
                self.slider(p, cx, c, (*cx.brightness - 150) * 1000 / 850, &format!("{}%", *cx.brightness / 10), 105);
                let c = line!(g, 2, "Forma", cx.forma.nome());
                self.forma(p, cx, c, &cfg);
                let c = line!(g, 3, "Dimensione del testo", "");
                self.slider(p, cx, c, (cfg.text_pct - 100) * 10, &format!("{}%", cfg.text_pct), 102);
                line!(g, 4, "Accelerazione grafica", "Compositore software con cache; GPU non ancora supportata", 0);
                let c = line!(g, 5, "Barra dei fogli sul telefono", "Spenta: in fondo resta la lineetta dei gesti", 40);
                self.toggle_at(p, cx, c, cfg.barra, 84);
            }
            Pane::Updates => {
                let g = group!(1);
                let c = line!(g, 0, "Lingua", "");
                self.lingua(p, cx, c);
                let g = group!(4);
                let c = line!(g, 0, "Fuso orario", haiku_orologio::qui().land);
                let w = c.w.min(200);
                let (meno, piu) = (Rect::new(c.r() - w, c.cy() - 13, 28, 26), Rect::new(c.r() - 28, c.cy() - 13, 28, 26));
                ui::button(p, meno, "<", false, &th);
                ui::button(p, piu, ">", false, &th);
                p.text_fit(meno.r() + 8, c.y + (c.h - th.fs * 5 / 4) / 2, th.fs, haiku_orologio::CITIES[cfg.citta as usize].name, th.text, w - 72, Weight::Regular);
                self.hit(meno, 220, false);
                self.hit(piu, 221, false);
                let t = cx.time;
                let ora = [("Giorno", format!("{}/{}/{}", t.day, t.month, t.year), 222), ("Ora", format!("{:02}", t.hour), 224), ("Minuti", format!("{:02}", t.min), 226)];
                for (i, (nome, v, id)) in ora.into_iter().enumerate() {
                    let c = line!(g, i as i32 + 1, nome, &v, 80);
                    for (k, segno) in ["−", "+"].iter().enumerate() {
                        let b = Rect::new(c.r() - 62 + 34 * k as i32, c.cy() - 13, 28, 26);
                        ui::button(p, b, segno, false, &th);
                        self.hit(b, id + k as u16, false);
                    }
                }
                // Isola degli aggiornamenti: versione, stato, un solo verbo per stato, ritorno indietro.
                let slots = self.updates.slots();
                let g = group!(4);
                let c = line!(g, 0, "Versione attuale", "");
                let copia = slots.map_or(String::new(), |(s, _)| format!(" · copia {}", (s as char).to_ascii_uppercase()));
                let s = format!("{} · build {}{copia}", updates::VERSION, updates::build());
                let sw = p.text_w(th.fs, &s);
                p.text(c.r() - sw, c.y + (c.h - th.fs * 5 / 4) / 2, th.fs, &s, th.text2);
                let st = updates::describe(&self.updates.status);
                line!(g, 1, "Stato", &st, 0);
                let c = line!(g, 2, "Cerca aggiornamenti", if cfg.upd_anteprima { "Canale Anteprima" } else { "Canale Stabile" });
                let ri = Rect::new(c.r() - 140, c.cy() - 13, 140, 26);
                let (verbo, id) = match self.updates.status {
                    Status::Available(_) => ("Scarica e prepara", 111),
                    Status::Ready(_) => ("Riavvia per applicare", 113),
                    _ => ("Cerca", 110),
                };
                ui::button(p, ri, verbo, id != 110, &th);
                self.hit(ri, id, false);
                let prima = slots.and_then(|s| s.1);
                let c = line!(g, 3, "Versione precedente", &prima.map_or(String::from("Nessuna nell'altra copia"), |b| format!("Build {b} nell'altra copia")));
                if prima.is_some() {
                    let rb = Rect::new(c.r() - 140, c.cy() - 13, 140, 26);
                    ui::button(p, rb, "Torna indietro", false, &th);
                    self.hit(rb, 114, false);
                }
                let g = group!(2);
                let c = line!(g, 0, "Aggiornamento automatico", "Controlla ogni giorno e avvisa; non riavvia mai da solo", 40);
                self.toggle_at(p, cx, c, cfg.upd_auto, 112);
                let c = line!(g, 1, "Canale Anteprima", "Versioni nuove prima, meno provate", 40);
                self.toggle_at(p, cx, c, cfg.upd_anteprima, 115);
            }
            Pane::Security => {
                let g = group!(1);
                let c = line!(g, 0, "Blocca lo schermo dopo", if cx.has_password { "Senza toccare niente" } else { "Vale quando c'è una password" });
                let v: Vec<(&str, u16, bool)> = BLOCCHI.iter().enumerate().map(|(i, b)| (b.0, 183 + i as u16, cfg.blocco == b.1)).collect();
                self.choice(p, cx, c, &v);
                let g = group!(2);
                let st = if cx.has_password { "Impostata: serve per sbloccare lo schermo" } else { "Nessuna: lo schermo si sblocca con Invio" };
                line!(g, 0, "Password di accesso", st, 0);
                self.segreto(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Nuova password", "Scrivi e premi Invio", "Imposta", 120);
                if cx.has_password {
                    let g = group!(1);
                    let c = line!(g, 0, "Togli la password", "Sconsigliato", 96);
                    let rr = Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
                    ui::button(p, rr, "Togli", false, &th);
                    self.hit(rr, 121, false);
                }
                y = gruppo::nota(p, area.x, y, area.w, "Solo l'hash Argon2id va su disco. Dopo 3 errori l'attesa raddoppia (fino a 5 minuti).", &th);
                let g = group!(1);
                let c = line!(g, 0, "Password trapelate: controlla anche in rete", "Spento: solo l'elenco sul dispositivo", 40);
                self.toggle_at(p, cx, c, cfg.pw_online, 620);
                y = gruppo::nota(p, area.x, y, area.w, "Acceso: escono solo i primi 5 caratteri dell'impronta di ogni password (mai la password) verso api.pwnedpasswords.com.", &th);
            }
            Pane::Sound => {
                use crate::porte as s;
                self.suono = (cx.media.volume, s::porte());
                let (volume, porte) = self.suono.clone();
                let g = group!(1);
                let c = line!(g, 0, "Volume", "");
                self.slider(p, cx, c, volume, &format!("{}%", volume.clamp(0, 1000) / 10), 104);
                for (entra, nome, id) in [(false, "Uscita", SUONO), (true, "Microfono", SUONO_IN)] {
                    let v: Vec<_> = porte.iter().filter(|q| q.ingresso == entra).take(48).collect();
                    y = gruppo::titolo(p, area.x, y, area.w, nome, &th);
                    if v.is_empty() {
                        let g = group!(1);
                        line!(g, 0, if entra { "Nessun microfono" } else { "Nessuna scheda audio" }, "Appena si collega, compare qui", 0);
                        continue;
                    }
                    let (auto, come) = if entra { ("Automatico", "Quello del computer o USB; quello delle cuffie Bluetooth se non ce n'è un altro") } else { ("Automatica", "Le cuffie appena ci sono, se no gli altoparlanti") };
                    let mut righe = vec![Riga::new(auto, come).segno(Segno::Sym(Sym::Sliders)).scelta(s::voluta(entra).is_none())];
                    righe.extend(v.iter().map(|q| {
                        let (nome, vera) = q.nome();
                        let r = Riga::new(nome, q.nota()).segno(Segno::Sym(q.segno())).scelta(s::scelta(q));
                        let r = if vera { r.vera() } else { r };
                        match (q.collegata, q.usata) {
                            (false, _) => r.fine(Fine::Pillole(vec![(tr("Non collegato").into(), th.text2)])),
                            (_, true) => r.fine(Fine::Pillole(vec![(tr("In uso").into(), th.accent)])),
                            _ => r,
                        }
                    }));
                    let (zone, giu) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &righe, &th);
                    y = giu;
                    for (k, (r, _)) in zone.into_iter().enumerate() {
                        self.rows.push(r);
                        self.hit(r, id + k as u16, righe[k].scelto());
                    }
                }
                y = gruppo::titolo(p, area.x, y, area.w, "Sveglie e timer", &th);
                let g = group!(2);
                let c = line!(g, 0, "Volume sveglia", "Si sente anche a computer muto");
                self.slider(p, cx, c, (cfg.sveglia_vol - 10) * 1000 / 90, &format!("{}%", cfg.sveglia_vol), 107);
                let c = line!(g, 1, "Suono sveglia", "");
                let s = cfg.sveglia_suono;
                let voci: [_; 3] = core::array::from_fn(|i| (crate::squillo::SUONI[i], SVEGLIA + i as u16, s == i as u32));
                self.choice(p, cx, c, &voci);
                y = gruppo::titolo(p, area.x, y, area.w, "Musica", &th);
                let g = group!(1);
                let c = line!(g, 0, "Volume pari", "Tutti i brani alla stessa forza; dentro un album restano le differenze", 40);
                self.toggle_at(p, cx, c, cfg.volume_pari, 622);
            }
            Pane::Alerts => {
                let g = group!(3);
                let c = line!(g, 0, "Silenzio", "Gli avvisi restano nell'elenco, senza biglietto", 40);
                self.toggle_at(p, cx, c, cx.silence, 180);
                let c = line!(g, 1, "Silenzio di notte", "Ogni giorno, in questa fascia");
                let q = cfg.quiet;
                self.choice(p, cx, c, &[("No", 190, q == 0), ("22-7", 191, q == 1), ("21-8", 192, q == 2), ("23-6", 193, q == 3)]);
                line!(g, 2, "Avvisi nell'elenco", &format!("{}", cx.notifs), 0);
                // Chi può mettere un biglietto sullo schermo; spente, restano nell'elenco.
                y = gruppo::titolo(p, area.x, y, area.w, "Biglietti per app", &th);
                let g = group!(crate::desk::SUBITO.len() as i32);
                for (i, a) in crate::desk::SUBITO.iter().enumerate() {
                    let c = line!(g, i as i32, a.name(), "", 40);
                    self.toggle_at(p, cx, c, cfg.muti & 1 << i == 0, 200 + i as u16);
                }
            }
            Pane::Network => {
                let schede = crate::net::schede();
                if schede.is_empty() {
                    let g = group!(1);
                    line!(g, 0, "Nessuna rete collegata", "Collega un cavo o scegli una rete Wi-Fi", 0);
                } else {
                    let g = group!(schede.len() as i32);
                    for (k, sc) in schede.iter().enumerate() {
                        let mut sub = format!("{}", crate::net::ip(sc.ip));
                        if let Some(r) = sc.router {
                            sub = format!("{sub} · router {}", crate::net::ip(r));
                        }
                        if let Some(d) = sc.dns {
                            sub = format!("{sub} · DNS {}", crate::net::ip(d));
                        }
                        if sc.ip == [0; 4] {
                            sub = String::from("nessun indirizzo");
                        }
                        let a_mano = crate::net::manuale(&sc.nome).is_some();
                        let testo = format!("{} · {sub}{}", sc.nome, if a_mano { " · a mano" } else { "" });
                        let c = self.row(p, cx, Rect::new(area.x, g + k as i32 * rh, area.w, rh), if sc.mano { 96 } else { 0 }, "Scheda", &testo);
                        if sc.mano {
                            let b = Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
                            ui::button(p, b, "Modifica", false, &th);
                            self.hit(b, MANO + k as u16, false);
                        }
                    }
                    if let Some((nome, errore)) = self.mano.clone() {
                        let g = group!(1);
                        let row = Rect::new(area.x, g, area.w, rh);
                        let nota = if errore { "non si capisce" } else { "vuoto = automatico" };
                        let c = self.row(p, cx, row, (area.w / 2).max(286), "Indirizzo a mano", &format!("{nome} · {}", crate::lang::tr(nota)));
                        let b = Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
                        self.pw.campo(p, Rect::new(c.x, b.y, b.x - 8 - c.x, 26), "IP/24 router DNS", false, true, cx.th);
                        ui::button(p, b, "Applica", true, &th);
                        self.hit(b, 604, false);
                    }
                }
                // Rete unica: le schede lavorano insieme, il traffico lo divide il kernel.
                let vie = crate::net::fusione();
                if !vie.is_empty() {
                    let g = group!(vie.len() as i32 + 1);
                    let rie = crate::net::riepilogo(&vie).unwrap_or_else(|| String::from("Una scheda attiva: le altre subentrano se cade"));
                    line!(g, 0, "Rete unica", &rie, 0);
                    for (k, v) in vie.iter().enumerate() {
                        self.row(p, cx, Rect::new(area.x, g + (k as i32 + 1) * rh, area.w, rh), 0, "Via", &crate::net::descrivi(v));
                    }
                }
                let bottone = |c: Rect| Rect::new(c.r() - 96, c.cy() - 13, 96, 26);
                if crate::wifi::c_e() {
                    y = gruppo::titolo(p, area.x, y, area.w, "Wi-Fi", &th);
                    self.wifi = (crate::wifi::acceso(), crate::wifi::stato());
                    let g = group!(1);
                    let c = line!(g, 0, "Wi-Fi", if self.wifi.0 { "Acceso" } else if crate::wifi::aereo() { "Spento: uso in aereo" } else { "Spento: la radio non trasmette" }, 40);
                    self.toggle_at(p, cx, c, self.wifi.0, 603);
                }
                if crate::wifi::c_e() && self.wifi.0 {
                    let reti = core::mem::take(&mut self.reti);
                    if let Some(s) = &self.wifi.1 {
                        let testo = format!("{} · {}", s.rete, crate::lang::tr(s.testo()));
                        let g = group!(1);
                        let c = line!(g, 0, "Rete scelta", &testo, 96);
                        let b = bottone(c);
                        ui::button(p, b, "Scollega", false, &th);
                        self.hit(b, 602, false);
                    }
                    let ora = self.wifi.1.as_ref().filter(|s| s.collegata).map(|s| s.rete.clone());
                    let esito = self.esito.clone();
                    let g = group!(1);
                    let c = line!(g, 0, "Reti Wi-Fi", if esito.is_empty() { "Cerca le reti vicine" } else { esito.as_str() }, 96);
                    if self.radio.is_none() {
                        let b = bottone(c);
                        ui::button(p, b, "Cerca", reti.is_empty(), &th);
                        self.hit(b, 600, false);
                    }
                    if !reti.is_empty() {
                        let n = reti.len().min(8) as i32;
                        let g = group!(n);
                        for k in 0..n as usize {
                            let r = &reti[k];
                            let sub = format!("{}canale {} · {} dBm{}{}", if ora.as_ref() == Some(&r.nome) { "collegata · " } else { "" }, r.canale, r.segnale, if r.protetta { " · con password" } else { "" }, if r.ok { "" } else { " · non supportata" });
                            let row = Rect::new(area.x, g + k as i32 * rh, area.w, rh);
                            self.rows.push(row);
                            let v = Riga::new(&r.nome, sub).vera().segno(Segno::Sym(Sym::Wifi));
                            gruppo::riga(p, cx.icons, row, &if r.ok { v.scelta(self.rete == Some(k)) } else { v }, &th);
                            if r.ok {
                                self.hit(row, 2000 + k as u16, self.rete == Some(k));
                            }
                        }
                        if let Some(r) = self.rete.filter(|_| self.radio.is_none()).and_then(|k| reti.get(k)) {
                            let g = group!(1);
                            let row = Rect::new(area.x, g, area.w, rh);
                            if r.protetta {
                                let nota = if crate::password_dati::wifi_password(&r.nome).is_some() { "Password salvata: premi Invio" } else { "Scrivi la password e premi Invio" };
                                self.segreto(p, cx, row, "Password della rete", nota, "Collega", 601);
                            } else {
                                let c = self.row(p, cx, row, 96, "Collegati a questa rete", "Rete aperta");
                                let b = bottone(c);
                                ui::button(p, b, "Collega", true, &th);
                                self.hit(b, 601, false);
                            }
                        }
                    }
                    self.reti = reti;
                }
                y = gruppo::titolo(p, area.x, y, area.w, "VPN", &th);
                if let Some(v) = crate::vpn::get() {
                    let g = group!(3);
                    let c = line!(g, 0, "VPN WireGuard", &format!("{} · {}", v.nome, crate::vpn::descrivi()), 40);
                    self.toggle_at(p, cx, c, v.accesa, VPN);
                    if v.conf.intera() {
                        let c = line!(g, 1, "Per tutte le app", "Anche quelle su «Tutte»; se cade, restano senza rete", 40);
                        self.toggle_at(p, cx, c, v.tutto, 631);
                    } else {
                        line!(g, 1, "Solo per queste reti", &crate::vpn::dove(&v.conf), 0);
                    }
                    let c = line!(g, 2, "Togli la VPN", if self.vpn_via { "Sicuro? La chiave si cancella" } else { "Per metterne un'altra" }, 96);
                    let b = bottone(c);
                    ui::button(p, b, if self.vpn_via { "Sì, togli" } else { "Togli" }, self.vpn_via, &th);
                    self.hit(b, 632, false);
                } else {
                    let file = vpn_file(cx.fs);
                    let g = group!(file.len() as i32 + 1);
                    let c = line!(g, 0, "Nessuna VPN", if self.vpn_err.is_empty() { "Il file .conf va nei Documenti, o incollato qui" } else { self.vpn_err }, 96);
                    let b = bottone(c);
                    ui::button(p, b, "Incolla", false, &th);
                    self.hit(b, 633, false);
                    for (k, &f) in file.iter().enumerate() {
                        let c = line!(g, k as i32 + 1, "File trovato", &cx.fs.node(f).name.clone(), 96);
                        let b = bottone(c);
                        ui::button(p, b, "Usa", true, &th);
                        self.hit(b, VPN_FILE + k as u16, false);
                    }
                }
                // Rete per app: su quali schede può uscire ognuna.
                let app = reti_app(cx.fs, &cfg);
                y = gruppo::titolo(p, area.x, y, area.w, "Rete per app", &th);
                let g = group!(app.len() as i32);
                for (k, (nome, chi, cosa)) in app.iter().enumerate() {
                    let c = line!(g, k as i32, nome, cosa);
                    let ora = crate::vie::get(chi);
                    let v: Vec<(&str, u16, bool)> = crate::vie::SCELTE.iter().enumerate().map(|(i, s)| (s.1, VIE + (k * N_VIE + i) as u16, s.0 == ora)).collect();
                    // Cinque scelte: la zona si allarga verso l'etichetta, se c'è posto.
                    let largo = (area.w - c.w - 200).clamp(0, 134);
                    self.choice(p, cx, Rect::new(c.x - largo, c.y, c.w + largo, c.h), &v);
                }
                y = gruppo::nota(p, area.x, y, area.w, "Vale per le connessioni nuove. Con Cavo, Wi-Fi e VPN l'app usa solo quella: se manca, resta senza rete.", &th);
                let senza = crate::net::senza_driver();
                if !senza.is_empty() {
                    let n = senza.len().min(6) as i32;
                    let g = group!(n);
                    for (k, t) in senza.iter().take(n as usize).enumerate() {
                        self.row(p, cx, Rect::new(area.x, g + k as i32 * rh, area.w, rh), 0, "Senza driver", t);
                    }
                }
            }
            Pane::Bluetooth => {
                use crate::bluetooth::{Cosa, Passo};
                let segno = |c: Cosa| Segno::Sym(match c {
                    Cosa::Tastiera => Sym::Keyboard,
                    Cosa::Mouse | Cosa::Ingresso => Sym::Mouse,
                    Cosa::Gamepad => Sym::Pad,
                    Cosa::Suono => Sym::Cuffie,
                    Cosa::Ignoto | Cosa::Altro => Sym::Bluetooth,
                });
                let bottone = |c: Rect, k: i32| Rect::new(c.r() - 96 - k * 104, c.cy() - 13, 96, 26);
                self.bt = (crate::bluetooth::acceso(), crate::bluetooth::stato());
                let (on, stato) = self.bt.clone();
                if let Some(s) = stato {
                    let g = group!(1);
                    let c = line!(g, 0, "Bluetooth", if on { "Acceso" } else if crate::wifi::aereo() { "Spento: uso in aereo" } else { "Spento: la radio non trasmette" }, 40);
                    self.toggle_at(p, cx, c, on, BT);
                    if let Some((nome, passo)) = s.abbina.as_ref().filter(|_| on) {
                        y = gruppo::titolo(p, area.x, y, area.w, if nome.is_empty() { "Abbinamento" } else { nome }, &th);
                        let g = group!(1);
                        let (si, no) = match passo {
                            Passo::Confronta(_) => (Some("Sì"), "No"),
                            x if x.finito() => (None, "Fine"),
                            _ => (None, "Annulla"),
                        };
                        let row = Rect::new(area.x, g, area.w, rh);
                        self.rows.push(row);
                        let n = passo.numero();
                        let v = match (&n, passo) {
                            (Some(n), _) => Riga::new(n.as_str(), passo.testo()).vera(),
                            (_, Passo::Fallito(e)) => Riga::new("Non abbinato", *e),
                            _ => Riga::new(passo.testo(), ""),
                        };
                        let c = gruppo::riga(p, cx.icons, row, &v.fine(Fine::Posto(if si.is_some() { 200 } else { 96 })), &th);
                        ui::button(p, bottone(c, 0), no, si.is_none() && passo.finito(), &th);
                        self.hit(bottone(c, 0), BT + 3, false);
                        if let Some(si) = si {
                            ui::button(p, bottone(c, 1), si, true, &th);
                            self.hit(bottone(c, 1), BT + 2, false);
                        }
                    }
                    if !s.abbinati.is_empty() {
                        y = gruppo::titolo(p, area.x, y, area.w, "I tuoi dispositivi", &th);
                        let n = s.abbinati.len().min(30);
                        let g = group!(n as i32);
                        for (k, d) in s.abbinati.iter().take(n).enumerate() {
                            let row = Rect::new(area.x, g + k as i32 * rh, area.w, rh);
                            self.rows.push(row);
                            let via = self.bt_via == Some(d.id);
                            let due = on && !via && !d.da_rifare;
                            let testo = if via { tr("Sicuro? Per usarlo andrà abbinato di nuovo").into() } else if on { d.testo() } else { String::new() };
                            let nome = if d.nome.is_empty() { tr(d.cosa.nome()) } else { &d.nome };
                            let c = gruppo::riga(p, cx.icons, row, &Riga::new(nome, testo).vera().segno(segno(d.cosa)).fine(Fine::Posto(if due { 200 } else { 96 })), &th);
                            ui::button(p, bottone(c, 0), if via { "Sì, togli" } else { "Dimentica" }, via, &th);
                            self.hit(bottone(c, 0), BT + 10 + k as u16, false);
                            if due {
                                ui::button(p, bottone(c, 1), if d.collegato { "Scollega" } else { "Collega" }, false, &th);
                                self.hit(bottone(c, 1), BT + 72 + k as u16, false);
                            }
                        }
                    }
                    if on {
                        y = gruppo::titolo(p, area.x, y, area.w, "Nelle vicinanze", &th);
                        let n = s.vicini.len().min(32);
                        let g = group!(n as i32 + 1);
                        let c = line!(g, 0, "Dispositivi nuovi", if s.cerca { "Cerco…" } else { "Mettilo in abbinamento, poi cercalo" }, 96);
                        let libera = s.abbina.as_ref().is_none_or(|a| a.1.finito());
                        if !s.cerca && libera {
                            ui::button(p, bottone(c, 0), "Cerca", s.vicini.is_empty(), &th);
                            self.hit(bottone(c, 0), BT + 1, false);
                        }
                        for (k, d) in s.vicini.iter().take(n).enumerate() {
                            let row = Rect::new(area.x, g + (k as i32 + 1) * rh, area.w, rh);
                            self.rows.push(row);
                            let nome = if d.nome.is_empty() { tr(d.cosa.nome()) } else { &d.nome };
                            let usabile = d.cosa != Cosa::Altro && libera;
                            let v = Riga::new(nome, tr(d.cosa.nome())).vera().segno(segno(d.cosa));
                            let c = gruppo::riga(p, cx.icons, row, &if usabile { v.fine(Fine::Posto(96)) } else { v }, &th);
                            if usabile {
                                ui::button(p, bottone(c, 0), "Abbina", true, &th);
                                self.hit(bottone(c, 0), BT + 40 + k as u16, false);
                            }
                        }
                        y = gruppo::nota(p, area.x, y, area.w, "Funzionano tastiere, mouse, gamepad, cuffie e casse. Il gamepad fa da tastiera: croce per muoverti, A conferma, B esce. Il microfono delle cuffie si usa quando il computer non ne ha un altro, o se lo scegli in Suono.", &th);
                    }
                } else {
                    let g = group!(1);
                    line!(g, 0, "Nessun controller Bluetooth", "Il computer non ce l'ha, o non lo sappiamo usare: prova un adattatore USB", 0);
                }
            }
            Pane::Messages => {
                let g = group!(2);
                let c = line!(g, 0, "Ogni quanti minuti incontrarsi", "Come i tuoi contatti vi trovate nella stessa finestra");
                let m = crate::messaggi_dati::sync();
                let v = haiku_messaggi::finestre_intervalli();
                let opts: Vec<(String, u16, bool)> = v.iter().enumerate().map(|(i, &n)| (format!("{n}"), 610 + i as u16, n == m)).collect();
                let o: Vec<(&str, u16, bool)> = opts.iter().map(|(a, b, c)| (a.as_str(), *b, *c)).collect();
                self.choice(p, cx, c, &o);
                line!(g, 1, "Più corto = più rapido, più lungo = meno rumore", "Tra intervalli diversi ci si incontra a quello più lungo", 0);
                let g = group!(4);
                let nodes = crate::messaggi_dati::nodes().len();
                let c = line!(g, 0, "Modo Fantasma", if nodes < 3 { "Servono almeno 3 nodi: nessuno è elencato" } else { "Le buste e i ritiri passano da 3 nodi, con ritardi" }, 40);
                self.toggle_at(p, cx, c, crate::messaggi_dati::ghost(), 621);
                let relay = crate::messaggi_dati::relay().map_or(String::from("nessuno"), |(i, port)| format!("{}.{}.{}.{}:{port}", i[0], i[1], i[2], i[3]));
                line!(g, 1, "Relay", &relay, 0);
                line!(g, 2, "Nodi Fantasma", &format!("{nodes} in /Library/MessagesNodes"), 0);
                line!(g, 3, "Dispositivi collegati", &format!("{} (si collegano da Messaggi con /collega)", crate::messaggi_dati::devices()), 0);
            }
            Pane::Disks => {
                let ids = cx.fs.all_of(cx.fs.home, |_| true);
                let files: Vec<_> = ids.iter().copied().filter(|&i| cx.fs.get(i).is_some_and(|n| !n.is_dir())).collect();
                let bytes: u64 = files.iter().map(|&i| cx.fs.size(i)).sum();
                let versioni: usize = files.iter().map(|&i| cx.fs.seals_of(i).len()).sum();
                let vecchie = cx.fs.prunable();
                let g = group!(4);
                line!(g, 0, "Casa di questo utente", &format!("{} file, {}", files.len(), crate::fs::human_size(bytes)), 0);
                line!(g, 1, "Versioni sigillate", &format!("{versioni}, con Ctrl+S sul foglio"), 0);
                line!(g, 2, "Dischi e partizioni", "Clic per aprire l'app Dischi", 0);
                self.hit(Rect::new(area.x, g + 2 * rh, area.w, rh), 172, false);
                let (l, sub) = if self.prune {
                    ("Premi ancora per togliere", format!("{vecchie} versioni: resta l'ultima di ogni foglio"))
                } else {
                    ("Togli le versioni vecchie", format!("{vecchie} da togliere: resta l'ultima di ogni foglio"))
                };
                line!(g, 3, l, &sub, 0);
                if vecchie > 0 || self.prune {
                    self.hit(Rect::new(area.x, g + 3 * rh, area.w, rh), 181, false);
                }
            }
            Pane::Privacy => {
                let rows = permessi(cx.fs);
                if rows.is_empty() {
                    let g = group!(1);
                    line!(g, 0, "Nessuna app ha chiesto permessi", "Schermo e tastiera sono liberi per ogni app", 0);
                } else {
                    let g = group!(rows.len() as i32);
                    for (k, (name, chiave, b)) in rows.iter().enumerate() {
                        let c = line!(g, k as i32, name, crate::perms::names(*b)[0], 40);
                        self.toggle_at(p, cx, c, crate::perms::get(chiave).1 & b != 0, 3000 + k as u16);
                    }
                }
                y = gruppo::nota(p, area.x, y, area.w, "Un permesso tolto vale subito; senza background l'app ridotta si ferma.", &th);
            }
            // Le scelte fatte con «Apri con ›» e «Usa sempre»: si vedono e si tolgono qui.
            Pane::Apps => {
                let v = cx.predefinite.to_vec();
                let g = group!(v.len().max(1) as i32);
                if v.is_empty() {
                    line!(g, 0, "Ogni file si apre con l'app del sistema", "Si cambia col tasto destro sul file: Apri con › Usa sempre", 0);
                }
                let say = crate::lang::say;
                for (k, (e, a)) in v.iter().enumerate() {
                    let r = Rect::new(area.x, g + k as i32 * rh, area.w, rh);
                    let (cw, t) = (206.min(r.w / 2), if e.is_empty() { say("File senza estensione", "Files without an extension").into() } else { say("File .%", ".% files").replace('%', e) });
                    self.rows.push(r);
                    let con = say("Si aprono con %", "Open with %").replace('%', crate::lang::tr(a.name()));
                    let c = gruppo::riga(p, cx.icons, r, &Riga::new(t, con).fine(Fine::Posto(cw)), &th);
                    self.choice(p, cx, c, &[("Usa quella del sistema", 700 + k as u16, false)]);
                }
            }
        }
        self.content_h = y + self.scroll - area.y + 20;
    }

    /// ← → sulla riga col fuoco: il cursore si sposta di un decimo, le scelte passano alla
    /// vicina (senza giro), l'interruttore si accende a destra e si spegne a sinistra.
    fn nudge(&mut self, cx: &mut Ctx, f: usize, d: i32) {
        if let Some(&(_, id, v, _)) = self.sliders.iter().find(|s| s.3 == f) {
            return self.slider_set(cx, id, (v + d * 100).clamp(0, 1000));
        }
        let h: Vec<(u16, bool)> = self.hits.iter().filter(|h| h.3 == f).map(|h| (h.1, h.2)).collect();
        let id = match (h.len(), h.iter().position(|h| h.1)) {
            (0, _) => return,
            (1, _) if (d > 0) == h[0].1 => return,
            (_, Some(i)) => h[(i as i32 + d).clamp(0, h.len() as i32 - 1) as usize].0,
            _ => h[if d < 0 { 0 } else { h.len() - 1 }].0,
        };
        self.act(cx, id);
    }

    /// Invio o Spazio sulla riga col fuoco: interruttore e pulsante, o la scelta dopo (col giro).
    fn press(&mut self, cx: &mut Ctx, f: usize) {
        let h: Vec<(u16, bool)> = self.hits.iter().filter(|h| h.3 == f).map(|h| (h.1, h.2)).collect();
        if let Some(i) = h.iter().position(|h| h.1).filter(|_| h.len() > 1) {
            self.act(cx, h[(i + 1) % h.len()].0);
        } else if let Some(&(id, _)) = h.last() {
            self.act(cx, id);
        }
    }
    /// Tasti: nell'apertura Cerca, frecce tra le caselle o i risultati, Invio apre; nel pannello
    /// frecce tra le righe (← → cambiano il valore), Invio o Spazio, Esc torna all'apertura.
    fn keys(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.ctrl && k == Key::Char('f') {
            self.act(cx, SEARCH);
            return true;
        }
        if self.home && self.wizard < 5 {
            match k {
                Key::Enter => self.act(cx, 160),
                Key::Esc => self.act(cx, 161),
                Key::Left | Key::Right if self.wizard < 4 => self.nudge(cx, 0, if k == Key::Right { 1 } else { -1 }),
                _ => return false,
            }
            return true;
        }
        if self.home {
            let typed = !self.q.text.is_empty();
            let (n, cols) = if typed { (self.found.len(), 1) } else { (self.panes().len(), self.cols.max(1)) };
            let first = !self.kbd && !typed;
            self.kbd |= matches!(k, Key::Up | Key::Down | Key::Left | Key::Right);
            self.segui = true;
            match k {
                _ if first && self.kbd => {}
                Key::Right if !typed => self.sel = (self.sel + 1) % n,
                Key::Left if !typed => self.sel = (self.sel + n - 1) % n,
                Key::Down if n > 0 => self.sel = (self.sel + cols).min(n - 1),
                Key::Up => self.sel = self.sel.saturating_sub(cols),
                Key::Enter if typed => self.act(cx, FOUND + self.sel as u16),
                Key::Enter => self.act(cx, 1000 + self.sel as u16),
                Key::Esc if typed => self.cerca_key(cx, k, m),
                // Scrivere accende la Cerca del titolo.
                Key::Char(c) if !m.cmd() && !m.alt && c != ' ' => {
                    cx.reqs.push(Req::Cerca(true));
                    self.cerca_key(cx, k, m);
                }
                _ => return false,
            }
            return true;
        }
        // In Persone si scrive la password, salvo col fuoco su un'altra riga (lì frecce e Invio la cambiano).
        let campo = |id| self.focus.is_none_or(|f| self.hits.iter().any(|h| h.3 == f && h.1 == id));
        let (rete, persone) = (campo(601), campo(120));
        if self.pane == Pane::Network && self.mano.is_some() && campo(604) && !matches!(k, Key::Up | Key::Down | Key::Esc) {
            if k == Key::Enter {
                self.apply(cx, 604);
                return true;
            }
            return self.pw.key(k, m);
        }
        if self.pane == Pane::Network && self.rete.is_some() && rete && !matches!(k, Key::Up | Key::Down | Key::Esc) {
            if k == Key::Enter {
                self.apply(cx, 601);
                return true;
            }
            return self.pw.key(k, m);
        }
        if self.pane == Pane::Security && persone && !matches!(k, Key::Up | Key::Down | Key::Esc) {
            if k == Key::Enter {
                self.apply(cx, 120);
                return true;
            }
            return self.pw.key(k, m);
        }
        // Righe con un controllo: le frecce saltano quelle solo da leggere.
        let ctl: Vec<usize> = (0..self.rows.len()).filter(|&f| self.hits.iter().any(|h| h.3 == f) || self.sliders.iter().any(|s| s.3 == f)).collect();
        let at = self.focus.and_then(|f| ctl.iter().position(|&c| c == f));
        let shown = self.kbd;
        self.kbd = true;
        match k {
            Key::Down | Key::Up if ctl.is_empty() => self.scroll = (self.scroll + if k == Key::Down { 48 } else { -48 }).clamp(0, (self.content_h - self.view.h).max(0)),
            // Oltre la prima e l'ultima riga comandabile le frecce scorrono il foglio (l'elenco dei tasti).
            Key::Down if shown && at == Some(ctl.len() - 1) => self.scroll = (self.scroll + 48).min((self.content_h - self.view.h).max(0)),
            Key::Up if shown && at == Some(0) => self.scroll = (self.scroll - 48).max(0),
            Key::Down | Key::Up => {
                let i = at.map_or(0, |i| match (shown, k) {
                    (false, _) => i,
                    (_, Key::Down) => (i + 1).min(ctl.len() - 1),
                    _ => i.saturating_sub(1),
                });
                (self.focus, self.segui) = (Some(ctl[i]), true);
            }
            Key::Left | Key::Right => {
                if let Some(f) = self.focus {
                    self.nudge(cx, f, if k == Key::Right { 1 } else { -1 });
                }
            }
            Key::Enter | Key::Char(' ') => {
                if let Some(f) = self.focus {
                    self.press(cx, f);
                }
            }
            Key::Esc | Key::Backspace => self.act(cx, ALL),
            _ => {
                self.kbd = shown;
                return false;
            }
        }
        true
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Settings {
    fn kind(&self) -> AppKind {
        AppKind::Settings
    }
    fn title(&self, _fs: &Fs) -> String {
        tr(if self.home { "Impostazioni" } else { PANES[self.pane as usize].2 }).into()
    }
    fn size(&self) -> (i32, i32) {
        (780, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (420, 320)
    }
    fn typing(&self) -> bool {
        self.home || self.pane == Pane::Security
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && k == Key::Char('f')
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.tp = cx.trackpad;
        self.sync(cx.cfg, cx.def);
        if cx.forma == Forma::Tastierino {
            return self.draw_tasti(cx, p, r);
        }
        self.larga = crate::stile::lato_a_fianco(r.w);
        let sb = ui::larghi(p, r.w, [!self.home && self.larga && !self.chiusa, false])[0];
        self.hits.clear();
        self.lato.togli();
        if sb > 0 {
            // Elenco a sinistra come KDE: in cima si torna a tutte le categorie. Lo disegna il sistema (`lato`).
            let l = self.lato.isola(p, Rect::new(r.x, r.y, sb, r.h), &th);
            let mut els = vec![lato::El::Voce(lato::Voce::new(ALL, lato::Segno::Sym(Sym::Back), crate::lang::tr("Tutte le impostazioni"), false)), lato::El::Aria(10)];
            for (k, pn) in self.panes().iter().enumerate() {
                let busy = self.hl && self.busy.contains(&pn.0);
                els.push(lato::El::Voce(lato::Voce::new(1000 + k as u16, lato::Segno::Sym(pn.1), crate::lang::tr(pn.2), self.pane == pn.0).punto(busy.then_some(th.seal))));
            }
            self.lato.righe(cx, p, l.y + 6, &els);
        }
        let side = self.hits.len();
        // Il pannello entra da destra, di poco.
        let entra = (1024 - self.passo(cx, 0)) * 24 / 1024;
        let area = Rect::new(r.x + sb + entra, r.y, r.w - sb, r.h).inset_xy(20, 8);
        self.view = area;
        let old = p.clip_to(Rect::new(area.x - 20, area.y - 8, area.w + 40, area.h + 16));
        // Il fuoco si fa vedere: se è fuori, si scorre e si ridisegna (una volta).
        for again in [false, true] {
            if again {
                p.fill(Rect::new(area.x - 20, area.y - 8, area.w + 40, area.h + 16), th.window);
            }
            self.hits.truncate(side);
            self.sliders.clear();
            self.rows.clear();
            if self.home && self.wizard < 5 {
                self.draw_wizard(cx, p, area);
            } else if self.home {
                self.draw_home(cx, p, area);
            } else {
                self.draw_pane(cx, p, area);
            }
            let want = if self.home { (self.kbd || !self.q.text.is_empty()).then_some(self.sel) } else { self.focus };
            let Some(f) = want.and_then(|f| self.rows.get(f).copied()) else { break };
            if self.kbd && !self.home {
                p.stroke(f.inset(1), 6, 2, th.accent);
            }
            let dy = if !self.segui {
                0
            } else if f.y < area.y { f.y - area.y - 6 } else if f.b() > area.b() { (f.b() - area.b() + 6).min(f.y - area.y) } else { 0 };
            if dy == 0 || again {
                break;
            }
            self.scroll = (self.scroll + dy).clamp(0, (self.content_h - area.h).max(0));
        }
        self.segui = false;
        ui::scrollbar(p, area.inset_xy(-14, 0), self.content_h, area.h, self.scroll, &th);
        p.restore(old);
    }
    fn status(&self) -> Option<&str> {
        Some(&self.stat)
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [(!self.home && self.larga).then_some((SIDE, !self.chiusa)), None, None]
    }
    fn head(&self) -> Vec<MenuItem> {
        if self.home {
            if self.wizard < 5 {
                let go = if self.wizard == 4 { MenuItem::new("Fatto", "Invio", 160).sym(Sym::Check) } else { MenuItem::new("Avanti", "Invio", 160).sym(Sym::Forward) };
                return vec![MenuItem::new("Salta", "Esc", 161).sym(Sym::Next), go];
            }
            return vec![MenuItem::new("Evidenzia le modifiche", "", MARK).sym(Sym::Eye).on(self.hl)];
        }
        vec![
            MenuItem::new("Indietro", "Esc", ALL).sym(Sym::Back),
            MenuItem::new("Predefiniti", "", DEFAULTS).sym(Sym::Undo).enabled(!self.changed.is_empty()),
        ]
    }
    fn campi(&mut self) -> Vec<&mut ui::TextField> {
        alloc::vec![&mut self.pw]
    }
    fn cerca(&self) -> Option<(ui::TextField, String)> {
        let stato = match self.found.len() {
            _ if self.q.text.is_empty() => String::new(),
            0 => crate::lang::say("Nessun risultato", "No results").into(),
            n => format!("{n} {}", crate::lang::say(if n == 1 { "trovata" } else { "trovate" }, "found")),
        };
        (!self.home || self.wizard == 5).then(|| (self.q.clone(), stato))
    }
    fn cerca_mut(&mut self) -> Option<&mut ui::TextField> {
        Some(&mut self.q)
    }
    /// I risultati prendono il posto del pannello; Esc rimette quello di prima.
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        match k {
            Key::Esc => {
                self.q.set("");
                self.refind();
                if let Some(pn) = self.da.take() {
                    self.open(pn, "");
                }
            }
            Key::Down | Key::Up | Key::Enter => {
                self.keys(cx, k, m);
            }
            _ if self.q.key(k, m) => {
                if !self.home {
                    (self.da, self.home) = (Some(self.pane), true);
                }
                self.scroll = 0;
                self.refind();
            }
            _ => {}
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.kbd = false;
        if let Some(&(r, id, _, f)) = self.sliders.iter().find(|s| s.0.inset(-4).contains(x, y)) {
            (self.drag, self.focus) = (Some(id), Some(f));
            return self.slider_set(cx, id, ui::slider_value(r, x));
        }
        if let Some(id) = self.lato.hit(x, y) {
            self.focus = None;
            return self.act(cx, id);
        }
        if let Some(&(_, id, _, f)) = self.hits.iter().find(|h| h.0.contains(x, y)) {
            self.focus = (f != usize::MAX).then_some(f);
            self.act(cx, id);
        }
    }
    fn drag(&mut self, cx: &mut Ctx, x: i32, _y: i32) {
        if let Some(id) = self.drag {
            if let Some(&(r, ..)) = self.sliders.iter().find(|s| s.1 == id) {
                self.slider_set(cx, id, ui::slider_value(r, x));
            }
        }
    }
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.drag = None;
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.lato.wheel(x, y, d) {
            return;
        }
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 16).clamp(0, max);
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // Il movimento in corso, con un ultimo disegno a movimento finito.
        let moto = self.moto.is_some();
        self.moto = self.moto.filter(|m| cx.now_ms.wrapping_sub(m.1) < cx.cfg.anim_ms);
        let radio = moto | self.radio_tick() || !self.home && self.pane == Pane::Sound && (cx.media.volume, crate::porte::porte()) != self.suono;
        match self.updates.status {
            Status::Working(false) => self.updates.status = Status::Working(true),
            Status::Working(true) => {
                self.updates.install(cx.cfg.upd_anteprima);
            }
            _ => return radio,
        }
        true
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if cx.forma == Forma::Tastierino {
            return self.keys_tasti(cx, k);
        }
        let used = self.keys(cx, k, m);
        self.sync(cx.cfg, cx.def);
        used
    }
    fn go(&mut self, to: &str) {
        self.goto(to);
    }
    fn goto(&mut self, what: &str) {
        let pn = match what {
            "rapide" => Pane::Quick,
            "dock" | "orizzonte" => Pane::Dock,
            "finestre" | "fogli" => Pane::Windows,
            "scrivanie" | "tavoli" => Pane::Spaces,
            "schermo" => Pane::Display,
            "tasti" => Pane::Keys,
            "trackpad" | "touchpad" => Pane::Trackpad,
            "bluetooth" => Pane::Bluetooth,
            "suono" => Pane::Sound,
            "sicurezza" | "password" => Pane::Security,
            "privacy" | "permessi" => Pane::Privacy,
            "sistema" | "aggiornamenti" => Pane::Updates,
            _ => Pane::Appearance,
        };
        self.open(pn, "");
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let panes = self.panes().iter().enumerate().map(|(i, p)| MenuItem::new(p.2, "", 1000 + i as u16).on(!self.home && p.0 == self.pane));
        let tail = [MenuItem::sep(), MenuItem::new("Barra laterale", "F9", SIDE).on(!self.chiusa).enabled(!self.home && self.larga), MenuItem::new("Evidenzia le modifiche", "", MARK).on(self.hl), MenuItem::new("Predefiniti", "", DEFAULTS).enabled(!self.home && !self.changed.is_empty())];
        let su = [MenuItem::new("Cerca", "Ctrl F", SEARCH), MenuItem::new("Tutte le impostazioni", "Esc", ALL)];
        vec![("Vista", su.into_iter().chain(panes).chain(tail).collect())]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.act(cx, id);
    }
}

/// Dove si preme il comando `id`, dopo un disegno (anteprime e prove).
pub fn dove(s: &Settings, id: u16) -> Option<(i32, i32)> {
    s.hits.iter().find(|h| h.1 == id).map(|h| (h.0.cx(), h.0.cy()))
}

/// Per i test: apre un pannello.
pub fn open_pane(s: &mut Settings, p: Pane) {
    s.open(p, "");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `title` e la ricerca indicizzano `PANES` con `Pane as usize`: l'ordine dell'elenco e dell'enum è lo stesso.
    #[test]
    fn pannelli_in_ordine() {
        for (i, p) in PANES.iter().enumerate() {
            assert_eq!(p.0 as usize, i, "{}", p.2);
        }
        assert_eq!(PANE_WORDS.len(), PANES.len());
    }
}
