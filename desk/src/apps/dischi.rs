//! Dischi, come GNOME Dischi e KDE Partition Manager: i dispositivi a sinistra, del disco scelto
//! la mappa delle partizioni, l'elenco, i dettagli e la coda delle operazioni, che partono solo con
//! «Applica». Il modello (tabelle GPT, operazioni validate prima di toccare il disco, primo soccorso,
//! pool Kintsugi) sta nel crate `haiku-disks`; qui solo la vista. I dischi veri li dà il kernel con
//! `set_host`: senza, la finestra lo dice.
//!
//! Larga (da 560 punti): l'isola dei dispositivi e la pagina. Stretta (PSP, telefono): l'elenco dei
//! dispositivi, poi la pagina con «Indietro». Tastiera: su e giù scelgono la partizione, Tab il
//! disco, Ctrl+N nuova, Canc elimina, Ctrl+Z annulla l'ultima, Ctrl+Invio applica.
use super::mini::Hits;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::gruppo::{self, Fine, Riga};
use crate::elenco::Colonne;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lato::{El, Lato, Segno, Voce};
use crate::lang::say;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use haiku_disks::smart::{verdict, Level, Smart};
use haiku_disks::app::{Action, App as Model, Dialog, Disk, Field, Mode, Row, Tool, FORMATS};
use haiku_disks::gpt::Kind;
use haiku_disks::ops::{self, human, View};
use haiku_disks::pool::{Cover, Covered, Every, Health, PoolInfo, PoolReq, Protection, Seal, Use, WorkKind};
use haiku_disks::probe::Fs as Kfs;
use haiku_disks::sector::SECTOR;

fn every_text(e: Every) -> &'static str {
    match e {
        Every::Never => say("Spente", "Off"),
        Every::Hour => say("Ogni ora", "Every hour"),
        Every::Day => say("Ogni giorno", "Every day"),
    }
}
fn days(n: u16) -> String {
    if n == 1 { say("1 giorno", "1 day").into() } else { format!("{n} {}", say("giorni", "days")) }
}
/// Riga delle copie automatiche; `None` se non ce ne sono e sono spente.
fn copies_text(c: &haiku_disks::pool::Copies) -> Option<String> {
    if c.every == Every::Never && c.count == 0 {
        return None;
    }
    let mut t = format!("{}: {} · {} {}", say("Copie automatiche", "Automatic copies"), every_text(c.every).to_lowercase(), c.count, if c.count == 1 { say("copia", "copy") } else { say("copie", "copies") });
    if c.hold > 0 {
        t.push_str(&format!(" · {} {}", say("bloccate per", "locked for"), days(c.hold)));
    }
    Some(t)
}

/// Cosa dà il sistema a Dischi: i dischi veri, il pool e come si crea o si sblocca un volume.
#[derive(Clone, Copy)]
pub struct Host {
    pub disks: fn() -> Vec<Disk>,
    pub pool: fn() -> PoolInfo,
    /// Nome, copie, parità, passphrase.
    pub new_volume: fn(&str, u8, u8, Option<&str>) -> bool,
    pub unlock: fn(&str, &str) -> bool,
    /// Aggiunge al pool la partizione (disco, GUID) a caldo.
    pub add_disk: fn(usize, haiku_disks::gpt::Guid) -> Result<(), String>,
    /// Come `add_disk`, ma di scorta.
    pub add_spare: fn(usize, haiku_disks::gpt::Guid) -> Result<(), String>,
    /// Come `add_disk`, ma fa da memoria veloce.
    pub add_fast: fn(usize, haiku_disks::gpt::Guid) -> Result<(), String>,
    /// Mette la partizione (disco, GUID) al posto del disco `n` che manca; i dati si ricostruiscono dopo.
    pub replace_disk: fn(usize, usize, haiku_disks::gpt::Guid) -> Result<String, String>,
    /// Cambia la protezione di un volume: nome, copie, parità.
    pub protect: fn(&str, u8, u8) -> Result<(), String>,
    /// Limite e spazio garantito di un volume, in byte: nome, limite, garantito.
    pub limits: fn(&str, u64, u64) -> Result<(), String>,
    /// Copie automatiche: ogni quanto, e per quanti giorni non si cancellano.
    pub copies: fn(&str, haiku_disks::pool::Every, u16) -> Result<(), String>,
    /// Il volume ignora (vero) o distingue le maiuscole nei nomi dei file.
    pub names: fn(&str, bool) -> Result<(), String>,
    /// Toglie dal pool il disco `n` (i dati passano sugli altri, in sottofondo).
    pub remove_disk: fn(usize) -> Result<(), String>,
    /// Il disco che sta uscendo resta nel pool.
    pub keep_disk: fn() -> Result<(), String>,
    /// Comincia la verifica del pool, che va avanti in sottofondo.
    pub check: fn() -> Result<String, String>,
    /// La cifratura di tutto il pool: cosa, password di adesso, password nuova. Rende la chiave di recupero nuova.
    pub cover: fn(Cover, &str, &str) -> Result<Option<String>, String>,
}

/// Aumenta quando un disco si collega o si stacca a macchina accesa (lo fa il kernel).
pub static CAMBI: AtomicU32 = AtomicU32::new(0);

static HOST: AtomicPtr<Host> = AtomicPtr::new(core::ptr::null_mut());

/// Lo chiama il kernel una volta, all'avvio della scrivania (resta per sempre: la scatola non si libera).
pub fn set_host(h: Host) {
    HOST.store(alloc::boxed::Box::leak(alloc::boxed::Box::new(h)), Ordering::Release);
}

fn host() -> Option<Host> {
    // SAFETY: il puntatore, se c'è, viene da `Box::leak` e non si libera mai.
    unsafe { HOST.load(Ordering::Acquire).as_ref().copied() }
}

/// Il sistema toglie la barra laterale sotto questa larghezza.
const WIDE: i32 = crate::stile::LATO_MIN;
/// Aree (per i clic e le prove): i dischi, il pool, «Indietro», le righe e i segmenti della mappa, gli
/// strumenti (come `Tool::ALL`), i volumi.
pub const DISK: u16 = 100; // 100..=163
pub const POOL: u16 = 170;
pub const BACK: u16 = 171;
pub const ROW: u16 = 200; // 200..=455
pub const TOOL: u16 = 500; // 500..=508
pub const VOLR: u16 = 600; // 600..=663
/// Dischi del pool (vista Pool) e «Aggiungi un disco».
pub const DEVR: u16 = 680; // 680..=743
pub const ADDD: u16 = 172;
/// Cambia la protezione del volume scelto.
pub const PROT: u16 = 173;
/// Limite e spazio garantito del volume scelto.
pub const LIMS: u16 = 174;
/// Ignora o distingue le maiuscole nel volume scelto.
pub const NAMES: u16 = 175;
/// Copie automatiche del volume scelto.
pub const COPIES: u16 = 176;
/// La cifratura di tutto il pool.
pub const CIFRA: u16 = 177;
/// Finestre di dialogo.
pub const D_OK: u16 = 800;
pub const D_NO: u16 = 801;
pub const D_KIND: u16 = 802;
pub const D_FMT: u16 = 803;
pub const D_PROT: u16 = 804;
pub const D_NAME: u16 = 805;
pub const D_PASS: u16 = 806;
const D_SIZE: u16 = 807;
pub const D_AGAIN: u16 = 808;
/// Voci di menu: fuori da 1-52 e 900-999, che sono del sistema.
const M_TOOL: u16 = 1700; // 1700..=1708, come `Tool::ALL`
/// La barra laterale (F9): la voce del ☰ e il tasto che il sistema mette nell'intestazione.
const M_SIDE: u16 = 1709;
/// La × della fascia.
const TOGLI: u16 = 1710;

const SAID: u32 = 4000;

fn dot(p: &mut Painter, x: i32, y: i32, c: Color) {
    p.circle(x, y, 3, c);
}

/// I nomi che il crate dei dischi dà in italiano (tipi, file system, bus, formati): qui si traducono.
fn nm(s: &str) -> String {
    match s.strip_prefix("Parità ") {
        Some(k) => format!("{} {k}", say("Parità", "Parity")),
        None => crate::lang::tr(s).to_string(),
    }
}

/// Testo scritto dall'utente o dal disco (nomi, modelli): non si traduce.
fn raw(p: &mut Painter, x: i32, y: i32, size: i32, s: &str, c: Color, w: i32, wt: Weight) {
    p.fit_raw(x, y, size, s, c, w, Face::Ui, wt);
}

/// Altezza della riga di testo `fs` e dove metterla per centrarla in `r`.
fn ty(r: Rect, fs: i32) -> i32 {
    r.y + (r.h - fs * 5 / 4) / 2
}

/// Il colore di un file system nella mappa e nell'elenco (come GParted).
fn fs_rgb(f: &Kfs) -> u32 {
    match f {
        Kfs::Kintsugi => 0xD4A72C,
        Kfs::Fat32 | Kfs::Fat => 0x5E9B62,
        Kfs::ExFat => 0x30B0C7,
        Kfs::Ntfs => 0x3F5FA8,
        Kfs::Ext => 0x8A6BB8,
        Kfs::Apfs | Kfs::HfsPlus => 0x7A7F8C,
        Kfs::Swap => 0xD9813B,
        _ => 0xA3A8B3,
    }
}

/// Una riga dell'elenco o un segmento della mappa: partizione o spazio libero.
struct Info {
    name: String,
    fs: Option<Kfs>,
    bytes: u64,
    used: Option<u64>,
    kind: String,
}

fn info(v: &View, r: &Row) -> Info {
    match r {
        Row::Free(a, b) => Info { name: say("Spazio libero", "Free space").into(), fs: None, bytes: (b + 1 - a) * SECTOR, used: None, kind: String::new() },
        Row::Part(g) => {
            let p = v.part(*g).unwrap();
            let vol = v.vols.get(g);
            let name = if !p.name.is_empty() { p.name.clone() } else if let Some(x) = vol.filter(|x| !x.label.is_empty()) { x.label.clone() } else { say("Senza nome", "Unnamed").into() };
            Info { name, fs: Some(vol.map(|x| x.fs.clone()).unwrap_or(Kfs::Unknown)), bytes: p.bytes(), used: vol.and_then(|x| x.used), kind: nm(p.kind.name()) }
        }
    }
}

fn span(v: &View, r: &Row) -> u64 {
    match r {
        Row::Part(g) => v.part(*g).map(|p| p.sectors()).unwrap_or(0),
        Row::Free(a, b) => b + 1 - a,
    }
}

/// Posizione e larghezza dei segmenti della mappa: in proporzione, con un minimo leggibile (le
/// piccole come EFI restano cliccabili) che in tutto non supera il 60% della mappa.
fn segments(v: &View, rows: &[Row], w: i32) -> Vec<(i32, i32)> {
    let total: u64 = rows.iter().map(|r| span(v, r)).sum::<u64>().max(1);
    let n = rows.len().max(1) as i32;
    let part_min = (w / 10).min(w * 6 / 10 / n).max(6);
    let free_min = (w / 40).max(6);
    let mins: Vec<i32> = rows.iter().map(|r| if matches!(r, Row::Part(_)) { part_min } else { free_min }).collect();
    let avail = (w - mins.iter().sum::<i32>()).max(0);
    let mut x = 0;
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let mut sw = mins[i] + (avail as u64 * span(v, r) / total) as i32;
        if i == rows.len() - 1 {
            sw = w - x;
        }
        out.push((x, sw.max(1)));
        x += sw;
    }
    out
}

fn pool_state(p: &PoolInfo) -> (&'static str, &'static str) {
    match p.health() {
        Health::Online if p.rebuilding() => ("Si ricostruisce", "Rebuilding"),
        Health::Online => ("In linea", "Online"),
        Health::Degraded => ("Degradato: sostituisci il disco rotto", "Degraded: replace the failed disk"),
        Health::Faulted => ("Dati a rischio", "Data at risk"),
    }
}

/// L'area di una riga della finestra di dialogo che può avere il fuoco (taglia, scelta, campo).
fn ids(l: &Ln) -> Option<u16> {
    match l {
        Ln::Size(..) => Some(D_SIZE),
        Ln::Pick(_, _, id) | Ln::Field(_, _, _, id) => Some(*id),
        _ => None,
    }
}

/// Una riga della finestra di dialogo.
enum Ln {
    Note(String, bool),
    List(Vec<String>),
    Size(u64, u64, u64),
    Pick(&'static str, String, u16),
    Field(&'static str, String, bool, u16),
    /// Una chiave da ricopiare a mano: grande, a passo fisso.
    Key(String),
}

pub struct Dischi {
    /// Il modello: si apre al primo disegno, se il sistema ha dato i dischi.
    pub m: Option<Model>,
    /// Finestra stretta: si vede l'elenco dei dispositivi invece di una pagina.
    list: bool,
    wide: bool,
    /// Finestra larga: la barra laterale dei dispositivi si vede (F9 la toglie).
    lato: bool,
    scroll: i32,
    total: i32,
    view: Rect,
    hits: Hits,
    barra: Lato,
    /// Dove sta il cursore della taglia nella finestra aperta (clic e trascinamento).
    slider: Option<Rect>,
    sliding: bool,
    /// Quando è comparso l'ultimo messaggio di riuscita (gli errori restano).
    said: Option<u32>,
    /// Ultimo `CAMBI` visto.
    cambi: u32,
    fascia: Option<Fascia>,
    /// Le colonne delle partizioni.
    colonne: Colonne,
    /// L'area da tenere in vista dopo una scelta con le frecce.
    reveal: Option<u16>,
    /// Nella finestra di dialogo: quale riga (taglia, scelta o campo) ha il fuoco, tra quelle che ne hanno.
    dfocus: usize,
    /// Ultimo confronto col pool vero (ms).
    seen: u32,
}

impl Default for Dischi {
    fn default() -> Self {
        Self::new()
    }
}

impl Dischi {
    pub fn new() -> Dischi {
        Dischi { m: None, list: true, wide: true, lato: true, scroll: 0, total: 0, view: Rect::new(0, 0, 0, 0), hits: Hits::default(), barra: Lato::default(), slider: None, sliding: false, said: None, cambi: CAMBI.load(Ordering::Relaxed), fascia: None, colonne: Colonne::new(&[320, 150, 140, 140, 250]), reveal: None, dfocus: 0, seen: 0 }
    }

    /// Finestra stretta: si vede l'elenco dei dispositivi, non la pagina di uno.
    pub fn listing(&self) -> bool {
        !self.wide && self.list
    }

    /// Dov'è, nell'ultimo disegno, l'area `id` (per le prove).
    pub fn hit(&self, id: u16) -> Option<Rect> {
        self.hits.0.iter().rev().find(|h| h.1 == id).map(|h| h.0).or(self.barra.dove(id))
    }

    /// Il modello si apre al primo disegno, con il sale fresco del kernel per i GUID e le chiavi.
    fn model(&mut self, salt: &[u8; 16]) -> Option<&mut Model> {
        if self.m.is_none() {
            let h = host()?;
            let mut m = Model::new((h.disks)(), salt);
            m.pool = (h.pool)();
            self.m = Some(m);
        }
        self.m.as_mut()
    }

    /// Un disco è arrivato o andato via: elenco nuovo, dialogo e modifiche in coda decadono. La loro
    /// conferma varrebbe per il disco ora in quella posizione. Vero se è successo.
    fn cambiati(&mut self) -> bool {
        let ora = CAMBI.load(Ordering::Relaxed);
        if ora == self.cambi {
            return false;
        }
        self.cambi = ora;
        let (Some(m), Some(h)) = (self.m.as_mut(), host()) else { return false };
        let coda = m.disks.iter().any(|d| !d.ops.is_empty());
        m.dialog = Dialog::None;
        m.reload((h.disks)(), (h.pool)());
        m.status = Some((if coda { "I dischi collegati sono cambiati: le modifiche in coda sono state tolte".into() } else { "I dischi collegati sono cambiati".into() }, coda));
        self.said = None;
        true
    }

    /// Un'azione del modello, poi le richieste per il pool vero.
    fn send(&mut self, a: Action) {
        if self.cambiati() {
            return; // l'azione era per l'elenco di prima
        }
        let (Some(m), Some(h)) = (self.m.as_mut(), host()) else { return };
        let before = core::mem::discriminant(&m.dialog);
        // Un avviso già mostrato non torna con l'azione dopo (spostava i pulsanti sotto il puntatore).
        let (shown, old) = (self.said.is_some(), m.status.clone());
        m.handle(a);
        if before != core::mem::discriminant(&m.dialog) {
            // Altra finestra: il fuoco va al primo campo di testo (o alla prima riga).
            self.dfocus = Self::lines(m).1.iter().filter(|l| ids(l).is_some()).position(|l| matches!(l, Ln::Field(..))).unwrap_or(0);
        }
        for r in core::mem::take(&mut m.pool_reqs) {
            match r {
                PoolReq::NewVolume { name, protection, passphrase } => {
                    let (copies, parity) = protection.props();
                    if !(h.new_volume)(&name, copies, parity, passphrase.as_deref()) {
                        m.pool.vols.retain(|v| v.name != name);
                        m.status = Some((format!("Non riesco a creare il volume «{name}»"), true));
                    }
                }
                PoolReq::Unlock { name, passphrase } => {
                    if !(h.unlock)(&name, &passphrase) {
                        if let Some(v) = m.pool.vols.iter_mut().find(|v| v.name == name) {
                            v.locked = true;
                        }
                        m.status = Some(("Passphrase errata: il volume resta bloccato".into(), true));
                    }
                }
                PoolReq::AddDisk { disk, guid } => {
                    let r = (h.add_disk)(disk, guid);
                    m.reload((h.disks)(), (h.pool)());
                    m.status = Some(match r {
                        Ok(()) => (format!("{} {} {}", say("Disco aggiunto al pool: ora", "Disk added to the pool: now"), m.pool.working(), say("dischi", "disks")), false),
                        Err(e) => (format!("{}: {e}", say("Non aggiunto al pool", "Not added to the pool")), true),
                    });
                }
                PoolReq::AddSpare { disk, guid } => {
                    let r = (h.add_spare)(disk, guid);
                    m.reload((h.disks)(), (h.pool)());
                    m.status = Some(match r {
                        Ok(()) => (say("Disco di scorta pronto: entra da solo se un altro si rompe", "Spare disk ready: it steps in by itself if another one fails").into(), false),
                        Err(e) => (format!("{}: {e}", say("Non aggiunto al pool", "Not added to the pool")), true),
                    });
                }
                PoolReq::AddFast { disk, guid } => {
                    let r = (h.add_fast)(disk, guid);
                    m.reload((h.disks)(), (h.pool)());
                    m.status = Some(match r {
                        Ok(()) => (say("Memoria veloce pronta: ci finisce da solo ciò che leggi spesso", "Fast cache ready: what you read often goes there by itself").into(), false),
                        Err(e) => (format!("{}: {e}", say("Non aggiunto al pool", "Not added to the pool")), true),
                    });
                }
                PoolReq::ReplaceDisk { n, disk, guid } => {
                    let r = (h.replace_disk)(n, disk, guid);
                    m.reload((h.disks)(), (h.pool)());
                    m.status = Some(match r {
                        Ok(r) => (format!("{}: {r}", say("Disco sostituito", "Disk replaced")), false),
                        Err(e) => (format!("{}: {e}", say("Disco non sostituito", "Disk not replaced")), true),
                    });
                }
                PoolReq::Protect { name, protection } => {
                    let (copies, parity) = protection.props();
                    let r = (h.protect)(&name, copies, parity);
                    m.reload((h.disks)(), (h.pool)());
                    m.status = Some(match r {
                        Ok(()) => (format!("«{name}» {} {}", say("cambia in sottofondo e puoi continuare a lavorare:", "is changing in the background, you can keep working:"), nm(&protection.name())), false),
                        Err(e) => (format!("{}: {e}", say("Protezione non cambiata", "Protection not changed")), true),
                    });
                }
                PoolReq::Limits { name, quota, reserve } => {
                    let r = (h.limits)(&name, quota, reserve);
                    m.pool = (h.pool)();
                    m.status = Some(match r {
                        Ok(()) => (format!("«{name}»: {}", say("spazio cambiato", "space changed")), false),
                        Err(e) => (format!("{}: {e}", say("Spazio non cambiato", "Space not changed")), true),
                    });
                }
                PoolReq::Names { name, nocase } => {
                    let r = (h.names)(&name, nocase);
                    m.pool = (h.pool)();
                    m.status = Some(match r {
                        Ok(()) if nocase => (format!("«{name}» {}", say("ora ignora le maiuscole nei nomi", "now ignores case in names")), false),
                        Ok(()) => (format!("«{name}» {}", say("ora distingue le maiuscole nei nomi", "now tells case apart in names")), false),
                        Err(e) => (format!("{}: {e}", say("Nomi non cambiati", "Names not changed")), true),
                    });
                }
                PoolReq::Copies { name, every, hold } => {
                    let r = (h.copies)(&name, every, hold);
                    m.pool = (h.pool)();
                    m.status = Some(match r {
                        Ok(()) => (format!("{} «{name}»: {}", say("Copie automatiche di", "Automatic copies of"), every_text(every).to_lowercase()), false),
                        Err(e) => (format!("{}: {e}", say("Copie non cambiate", "Copies not changed")), true),
                    });
                }
                PoolReq::KeepDisk => {
                    let r = (h.keep_disk)();
                    m.pool = (h.pool)();
                    m.status = Some(match r {
                        Ok(()) => (say("Il disco resta nel pool", "The disk stays in the pool").into(), false),
                        Err(e) => (e, true),
                    });
                }
                PoolReq::RemoveDisk(n) => {
                    let r = (h.remove_disk)(n);
                    m.reload((h.disks)(), (h.pool)());
                    m.status = Some(match r {
                        Ok(()) if m.pool.leaving() => (say("Il disco sta uscendo dal pool, puoi continuare a lavorare", "The disk is leaving the pool, you can keep working").into(), false),
                        Ok(()) => (format!("{} {} {}", say("Disco tolto dal pool: ora", "Disk removed from the pool: now"), m.pool.working(), if m.pool.working() == 1 { say("disco", "disk") } else { say("dischi", "disks") }), false),
                        Err(e) => (format!("{}: {e}", say("Non tolto dal pool", "Not removed from the pool")), true),
                    });
                }
                PoolReq::Cover { act, now, new } => {
                    let r = (h.cover)(act, &now, &new);
                    m.pool = (h.pool)();
                    m.status = Some(match &r {
                        Ok(_) => (match act {
                            Cover::Encrypt => say("I dischi si cifrano in sottofondo, puoi continuare a lavorare", "The disks are being encrypted in the background, you can keep working"),
                            Cover::Password => say("Password dei dischi cambiata", "Disk password changed"),
                            Cover::Recovery => say("La chiave di recupero di prima non apre più", "The old recovery key no longer works"),
                            Cover::Decrypt => say("La cifratura si toglie in sottofondo, puoi continuare a lavorare", "Encryption is being removed in the background, you can keep working"),
                        }.into(), false),
                        Err(e) => (format!("{}: {e}", nm(act.name())), true),
                    });
                    if let Ok(Some(k)) = r {
                        m.dialog = Dialog::Secret(k);
                    }
                }
                PoolReq::Check => {
                    let r = (h.check)();
                    m.pool = (h.pool)();
                    m.status = Some(match r {
                        Ok(r) => (format!("{}: {r}", say("Pool Kintsugi", "Kintsugi pool")), false),
                        Err(e) => (format!("{}: {e}", say("Verifica non cominciata", "Check not started")), true),
                    });
                }
            }
        }
        if shown && m.status == old && old.as_ref().is_some_and(|s| !s.1) {
            m.status = None;
        }
        self.said = None;
    }

    /// L'elenco dei dispositivi (finestra stretta) o la pagina del disco o del pool, da `scroll` in giù.
    fn page(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, m: &Model) -> i32 {
        let top = area.y - self.scroll;
        if !self.wide && self.list {
            self.draw_list(cx, p, area, top, m)
        } else if m.mode == Mode::Pool {
            self.page_pool(cx, p, area, top, m)
        } else {
            self.page_disk(cx, p, area, top, m)
        }
    }

    /// Sceglie con la tastiera la riga (o il volume del pool) `i` e la tiene in vista.
    fn step(&mut self, pool: bool, i: usize) {
        if pool {
            self.send(Action::SelectVol(i));
            self.reveal = Some(VOLR + i as u16);
        } else {
            self.send(Action::SelectRow(i));
            self.reveal = Some(ROW + i as u16);
        }
    }

    /// F9: larga, toglie o rimette la barra laterale; stretta, passa dall'elenco dei dispositivi alla pagina.
    fn toggle_side(&mut self) {
        if self.wide {
            self.lato = !self.lato;
        } else {
            self.list = !self.list;
        }
    }

    /// Si passa alla vista dei dischi (se era il pool) e si sceglie il disco `i`.
    fn pick_disk(&mut self, i: usize) {
        if self.m.as_ref().is_some_and(|m| m.mode == Mode::Pool) {
            self.send(Action::Tool(Tool::Pool));
        }
        self.send(Action::SelectDisk(i));
        self.list = false;
        self.scroll = 0;
    }

    fn pick_pool(&mut self) {
        if self.m.as_ref().is_some_and(|m| m.mode == Mode::Disks) {
            self.send(Action::Tool(Tool::Pool));
        }
        self.list = false;
        self.scroll = 0;
    }

    fn act(&mut self, id: u16) {
        match id {
            DISK..=163 => self.pick_disk((id - DISK) as usize),
            POOL => self.pick_pool(),
            BACK => self.list = true,
            ROW..=455 => self.send(Action::SelectRow((id - ROW) as usize)),
            TOOL..=508 => self.send(Action::Tool(Tool::ALL[(id - TOOL) as usize])),
            VOLR..=663 => self.send(Action::SelectVol((id - VOLR) as usize)),
            DEVR..=743 => self.send(Action::SelectDev((id - DEVR) as usize)),
            ADDD => self.send(Action::AddDisk),
            PROT => self.send(Action::Protect),
            LIMS => self.send(Action::Limits),
            NAMES => self.send(Action::Names),
            COPIES => self.send(Action::Copies),
            CIFRA => self.send(Action::Cover),
            D_OK => self.send(Action::Ok),
            D_NO => self.send(Action::Cancel),
            D_KIND => self.send(Action::NextKind),
            D_FMT => self.send(Action::NextFormat),
            D_PROT => self.send(Action::NextProtection),
            D_NAME => self.send(Action::Focus(Field::Name)),
            D_PASS => self.send(Action::Focus(Field::Pass)),
            D_AGAIN => self.send(Action::Focus(Field::Again)),
            _ => {}
        }
    }

    // --------------------------------------------------------------------- dispositivi

    /// Le righe dei dispositivi: titolo, sottotitolo, colore e segno della tessera, se serve attenzione.
    fn devices(m: &Model) -> Vec<(String, String, u32, Sym, bool)> {
        let mut v: Vec<(String, String, u32, Sym, bool)> = m
            .disks
            .iter()
            .map(|d| {
                let tile = if d.info.bus.external() { 0xD9813B } else if d.rotational() { 0x7A7F8C } else if d.info.bus == haiku_disks::app::Bus::Virtual { 0x8A6BB8 } else { 0x3F5FA8 };
                let q = if d.boot { format!(" · {}", say("avvio, sola lettura", "boot, read-only")) } else if d.ops.is_empty() { String::new() } else { format!(" · {} {}", d.ops.len(), say("in coda", "queued")) };
                (d.info.model.clone(), if d.dead { format!("{} · {}", say("Non risponde", "Not responding"), human(d.bytes())) } else { format!("{} · {}{}", human(d.bytes()), nm(d.info.bus.name()), q) }, tile, Sym::Disk, d.dead || d.health.is_some_and(|h| !h.ok()) || d.smart.is_some_and(|s| verdict(&s).0 == Level::Bad))
            })
            .collect();
        let p = &m.pool;
        let sub = if p.devs.is_empty() { say("Nessun pool", "No pool").to_string() } else { format!("{} {} · {}", p.members().count(), if p.members().count() == 1 { say("disco", "disk") } else { say("dischi", "disks") }, say(pool_state(p).0, pool_state(p).1)) };
        v.push((say("Pool Kintsugi", "Kintsugi pool").into(), sub, 0xD4A72C, Sym::Shield, p.health() != Health::Online && !p.devs.is_empty()));
        v
    }

    /// Una riga di dispositivo; `pill`: la scelta è una pillola d'accento (isola) e non un velo.
    /// Barra laterale (isola): i dischi e il pool.
    fn side(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, m: &Model) {
        let th = *cx.th;
        let l = self.barra.isola(p, r, &th);
        let rows = Self::devices(m);
        let last = rows.len() - 1;
        let mut els = alloc::vec![El::Occhiello(say("Dispositivi", "Devices").into())];
        for (i, row) in rows.iter().enumerate() {
            if i == last {
                els.push(El::Filo);
            }
            let on = if i == last { m.mode == Mode::Pool } else { m.mode == Mode::Disks && m.disk == i };
            let id = if i == last { POOL } else { DISK + i as u16 };
            els.push(El::Voce(Voce::new(id, Segno::Tessera(row.3, rgb(row.2)), &row.0, on).sotto(row.1.clone(), row.4)));
        }
        self.barra.righe(cx, p, l.y + 12, &els);
    }

    /// Finestra stretta: l'elenco dei dispositivi.
    fn draw_list(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32, m: &Model) -> i32 {
        let th = *cx.th;
        let rows = Self::devices(m);
        let last = rows.len() - 1;
        let v: Vec<Riga> = rows.iter().map(|r| Riga::new(&r.0, &r.1).vera().segno(Segno::Tessera(r.3, rgb(r.2))).punto(r.4.then_some(th.red)).fine(Fine::Freccia).scelta(false)).collect();
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (i, z) in zone.iter().enumerate() {
            self.hits.area(z.0, if i == last { POOL } else { DISK + i as u16 });
        }
        y = sotto - 6;
        if m.disks.is_empty() {
            let msg = say("Nessun disco: collega un disco o una chiavetta e compare qui.", "No disk: plug in a disk or a USB stick and it shows up here.");
            for l in ui::a_capo(p, th.fs_small, msg, area.w) {
                p.text(area.x, y, th.fs_small, &l, th.text3);
                y += th.fs_small * 3 / 2;
            }
        }
        y
    }

    // --------------------------------------------------------------------------- pagine

    /// Pulsante di una riga di comandi: `on` falso lo spegne (nessun clic). Ritorna dove finisce.
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, p: &mut Painter, th: &Theme, x: i32, y: i32, label: &str, on: bool, red: bool, id: u16) -> Rect {
        let r = Rect::new(x, y, p.text_w(th.fs, label) + 28, th.row_h);
        ui::tasto(p, r, label, if !on { ui::Peso::Spento } else if red { ui::Peso::Grave } else { ui::Peso::Normale }, false, th);
        if on {
            self.hits.area(r, id);
        }
        r
    }

    /// Righe di pulsanti che vanno a capo quando non ci stanno: ritorna la y sotto l'ultima.
    fn buttons(&mut self, p: &mut Painter, th: &Theme, area: Rect, mut y: i32, items: &[(&str, bool, bool, u16)]) -> i32 {
        let mut x = area.x;
        for &(label, on, red, id) in items {
            let w = p.text_w(th.fs, label) + 28;
            if x > area.x && x + w > area.r() {
                x = area.x;
                y += th.row_h + 8;
            }
            let r = self.button(p, th, x, y, label, on, red, id);
            x = r.r() + 6;
        }
        y + th.row_h + 12
    }

    fn page_disk(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32, m: &Model) -> i32 {
        let th = *cx.th;
        if !self.wide {
            let b = Rect::new(area.x - 4, y, 120, th.row_h);
            draw_sym(p, cx.icons, Sym::Back, Rect::new(b.x, b.y + (b.h - 16) / 2, 16, 16), th.accent);
            p.text(b.x + 22, ty(b, th.fs), th.fs, say("Dischi", "Disks"), th.accent);
            self.hits.area(b, BACK);
            y += th.row_h + 8;
        }
        let Some(d) = m.cur() else {
            ui::vuoto(p, cx.icons, Rect::new(area.x, y, area.w, 200), Sym::Disk, "Nessun disco", "Collega un disco o una chiavetta e compare qui.", None, &th);
            return y + 200;
        };
        let pv = d.preview();
        // Intestazione.
        raw(p, area.x, y, th.fs_title * 115 / 100, &d.info.model, th.text, area.w, Weight::Bold);
        y += th.fs_title * 115 / 100 * 3 / 2;
        let table = match (&d.view.table, d.health) {
            (_, _) if d.dead => say("non risponde più: collegalo di nuovo o sostituiscilo", "not responding: reconnect or replace it"),
            (_, _) if d.boot => say("disco di avvio del sistema: in sola lettura", "system boot disk: read-only"),
            (None, _) if d.view.busy => say("in uso per intero dal pool di sistema", "used whole by the system pool"),
            (None, _) => say("nessuna tabella delle partizioni", "no partition table"),
            (Some(_), Some(h)) if h.ok() => say("GPT integra", "GPT intact"),
            (Some(_), _) => say("GPT danneggiata: usa Primo soccorso", "GPT damaged: use First aid"),
        };
        let kind = if d.info.bus.external() { say("esterno", "external") } else if d.rotational() { say("disco rotante (HDD)", "spinning disk (HDD)") } else { "SSD" };
        let bad = d.dead || d.health.map(|h| !h.ok()).unwrap_or(d.view.table.is_none() && !d.view.busy);
        let line = format!("{} · {} · {} · {}", human(d.bytes()), nm(d.info.bus.name()), kind, table);
        raw(p, area.x, y, th.fs, &line, if bad { th.red } else { th.text2 }, area.w, Weight::Regular);
        y += th.fs * 2 + 8;
        // Comandi.
        let rows = haiku_disks::app::rows(&pv);
        let sel = m.selected();
        let part = match sel {
            Some(Row::Part(g)) => Some(g),
            _ => None,
        };
        let loose = !d.boot && part.is_some_and(|g| !pv.is_protected(g));
        let t = |t: Tool| TOOL + Tool::ALL.iter().position(|&x| x == t).unwrap() as u16;
        y = self.buttons(
            p,
            &th,
            area,
            y,
            &[
                (say("Nuova partizione", "New partition"), !d.boot && pv.table.is_some(), false, t(Tool::New)),
                (say("Elimina", "Delete"), loose, true, t(Tool::Delete)),
                (say("Ridimensiona", "Resize"), loose, false, t(Tool::Resize)),
                (say("Formatta", "Format"), loose, false, t(Tool::Format)),
                (say("Primo soccorso", "First aid"), !d.dead && (d.boot || !d.view.busy), false, t(Tool::FirstAid)),
                (say("Inizializza", "Initialize"), !d.view.busy, true, t(Tool::Init)),
            ],
        );
        // Mappa.
        let mh = th.fs * 4 + 8;
        let map = Rect::new(area.x, y, area.w, mh);
        p.rrect(map, 8, th.sidebar | 0xFF00_0000);
        if rows.is_empty() {
            let t = if d.dead { say("Non risponde più", "Not responding") } else if d.boot { say("Disco di avvio di HaikuOS", "HaikuOS boot disk") } else if pv.busy { say("Pool di sistema Kintsugi (disco intero)", "Kintsugi system pool (whole disk)") } else if pv.table.is_none() { say("Disco non inizializzato", "Disk not initialized") } else { say("Vuoto", "Empty") };
            if pv.busy && !d.dead {
                p.rrect(map.inset(2), 7, rgb(0xD4A72C));
            }
            p.text_center(map, th.fs, t, if d.dead { th.red } else if pv.busy { rgb(0x1D2733) } else { th.text2 }, Weight::Regular);
        }
        for (i, (r, (sx, sw))) in rows.iter().zip(segments(&pv, &rows, map.w - 4)).enumerate() {
            let inf = info(&pv, r);
            let seg = Rect::new(map.x + 2 + sx, map.y + 2, (sw - 2).max(1), map.h - 4);
            let c = rgb(inf.fs.as_ref().map(fs_rgb).unwrap_or(0xE4E1D8));
            let free = inf.fs.is_none();
            p.rrect(seg, 6, if free { fade(th.text3, 40) } else { c });
            let ink = if free { th.text2 } else { th.on(c) };
            if let Some(u) = inf.used.filter(|u| *u > 0) {
                let w = (seg.w as u64 * u.min(inf.bytes) / inf.bytes.max(1)) as i32;
                p.rrect(Rect::new(seg.x + 3, seg.b() - 8, (w - 6).max(2), 4), 2, fade(ink, 150));
            }
            if i == m.row {
                p.stroke(seg.inset(-1), 7, 2, th.accent);
            }
            if seg.w > th.fs * 4 {
                raw(p, seg.x + 8, seg.y + 6, th.fs_small, &inf.name, ink, seg.w - 14, Weight::Regular);
                raw(p, seg.x + 8, seg.y + 8 + th.fs_small * 5 / 4, th.fs_small, &human(inf.bytes), ink, seg.w - 14, Weight::Regular);
            }
            self.hits.area(seg, ROW + i as u16);
        }
        y += mh + 14;
        // Elenco (senza partizioni la mappa dice già tutto).
        if !rows.is_empty() {
            let narrow = area.w < 520;
            let changed = |r: &Row| match r {
                Row::Part(g) => d.view.part(*g) != pv.part(*g) || d.view.vols.get(g) != pv.vols.get(g),
                Row::Free(..) => false,
            };
            let colore = |f: &Info| rgb(f.fs.as_ref().map(fs_rgb).unwrap_or(0xC9CCD3));
            let testi = |f: &Info| (f.fs.as_ref().map(|f| nm(f.name())).unwrap_or_else(|| "—".into()), f.used.map(human).unwrap_or_else(|| "—".into()));
            if narrow {
                let v: Vec<Riga> = rows.iter().enumerate().map(|(i, r)| {
                    let inf = info(&pv, r);
                    let (fsn, used) = testi(&inf);
                    let nota = if inf.fs.is_some() { format!("{fsn} · {} · {used}", human(inf.bytes)) } else { human(inf.bytes) };
                    Riga::new(inf.name.clone(), nota).vera().segno(Segno::Punto(colore(&inf))).punto(changed(r).then_some(th.accent)).scelta(i == m.row)
                }).collect();
                let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
                for (i, z) in zone.iter().enumerate() {
                    self.hits.area(z.0, ROW + i as u16);
                }
                y = sotto - 4;
            } else {
                let rh = th.row_h + 10;
                let g = Rect::new(area.x, y, area.w, rh * rows.len() as i32 + th.fs_small * 2 + 8);
                ui::group(p, g, &th);
                let testa = Rect::new(g.x + 4, g.y + 2, g.w - 8, th.fs_small * 2);
                let celle = self.colonne.testa(p, cx.icons, testa, &[("Nome", false), ("File system", false), ("Dimensione", true), ("Occupato", true), ("Tipo", false)], None, &th);
                let mut ry = g.y + 4 + th.fs_small * 2;
                for (i, r) in rows.iter().enumerate() {
                    let rr = Rect::new(g.x + 4, ry, g.w - 8, rh);
                    let caldo = p.tocco(rr) > 0;
                    ui::scelta(p, rr, &th, i == m.row, !p.dietro, caldo);
                    let inf = info(&pv, r);
                    let sw = (rr.h / 3).max(8);
                    p.rrect(Rect::new(rr.x + 10, rr.cy() - sw / 2, sw, sw), 3, colore(&inf));
                    let x = rr.x + 10 + sw + 10;
                    let (fsn, used) = testi(&inf);
                    let fine = celle[0].r();
                    raw(p, x, ty(rr, th.fs), th.fs, &inf.name, th.text, fine - x - 20, Weight::Regular);
                    if changed(r) {
                        let w = p.text_w(th.fs, &inf.name).min(fine - x - 20);
                        dot(p, x + w + 10, rr.cy(), th.accent);
                    }
                    for (c, (t, destra)) in celle[1..].iter().zip([(fsn, false), (human(inf.bytes), true), (used, true), (inf.kind.clone(), false)]) {
                        Colonne::dato(p, Rect { y: rr.y, h: rr.h, ..*c }, th.fs, &t, th.text2, destra);
                    }
                    self.hits.area(rr, ROW + i as u16);
                    ry += rh;
                }
                y = g.b() + 14;
            }
        }
        // Dettagli della scelta.
        if let Some(r) = sel {
            y = self.details(p, &th, area, y, &pv, &r);
        }
        if let Some(s) = &d.smart {
            y = self.health(p, &th, area, y, s);
        }
        // Coda.
        y = self.queue(p, &th, area, y, d);
        y
    }

    /// Salute del disco: prima il giudizio, poi i numeri che il disco dà davvero.
    fn health(&mut self, p: &mut Painter, th: &Theme, area: Rect, y: i32, s: &Smart) -> i32 {
        let (lv, it, en) = verdict(s);
        let c = match lv {
            Level::Good => th.green,
            Level::Watch => th.yellow,
            Level::Bad => th.red,
        };
        let mut v: Vec<(&str, String)> = Vec::new();
        if let Some(t) = s.temperature_c {
            v.push((say("Temperatura", "Temperature"), format!("{t} °C")));
        }
        if let Some(u) = s.percent_used {
            v.push((say("Vita usata", "Life used"), format!("{u}%")));
        }
        if let Some(h) = s.power_on_hours {
            v.push((say("Acceso per", "Powered on for"), if h < 48 { format!("{h} h") } else { format!("{} {}", h / 24, say("giorni", "days")) }));
        }
        if let Some(e) = s.media_errors {
            v.push((say("Errori del supporto", "Media errors"), format!("{e}")));
        }
        let msg = ui::a_capo(p, th.fs, say(it, en), area.w - 44);
        let cols = if area.w >= 520 { 4 } else { 2 };
        let rows = (v.len() as i32 + cols - 1) / cols;
        let (lh, rh) = (th.fs * 3 / 2, th.fs_small + th.fs + 16);
        let g = Rect::new(area.x, y, area.w, th.fs * 2 + 14 + msg.len() as i32 * lh + rows * rh + 6);
        ui::group(p, g, th);
        p.text_b(g.x + 14, g.y + 10, th.fs, say("Salute del disco", "Disk health"), th.text);
        let mut ly = g.y + th.fs * 2 + 8;
        dot(p, g.x + 18, ly + th.fs / 2 + 2, c);
        for l in &msg {
            p.text(g.x + 30, ly, th.fs, l, if lv == Level::Bad { th.red } else { th.text });
            ly += lh;
        }
        let cw = (g.w - 28) / cols;
        for (i, (k, val)) in v.iter().enumerate() {
            let (x, yy) = (g.x + 14 + i as i32 % cols * cw, ly + 6 + i as i32 / cols * rh);
            p.text_fit(x, yy, th.fs_small, k, th.text3, cw - 8, Weight::Regular);
            raw(p, x, yy + th.fs_small + 4, th.fs, val, th.text, cw - 8, Weight::Regular);
        }
        g.b() + 14
    }

    /// Di ciò che è scelto: occupato, settori, GUID, protezione, pool.
    fn details(&mut self, p: &mut Painter, th: &Theme, area: Rect, y: i32, pv: &View, r: &Row) -> i32 {
        let inf = info(pv, r);
        let mut lines: Vec<(String, String)> = Vec::new();
        if let Row::Part(g) = r {
            let part = pv.part(*g).unwrap();
            lines.push((say("Tipo", "Type").into(), inf.kind.clone()));
            lines.push((say("Settori", "Sectors").into(), format!("{} – {}", part.first, part.last)));
            lines.push(("GUID".into(), part.guid.text()));
            if pv.protected.contains(g) {
                lines.push((say("Protezione", "Protection").into(), say("Partizione di sistema: protetta", "System partition: protected").into()));
            }
            if let Some(pool) = pv.vols.get(g).and_then(|v| v.pool.clone()) {
                let s = format!("{} dataset ({}), {} {}, {} {}", pool.datasets.len(), pool.datasets.join(", "), pool.encrypted, say("cifrati", "encrypted"), pool.devices, if pool.devices == 1 { say("disco", "disk") } else { say("dischi", "disks") });
                lines.push(("Pool Kintsugi".into(), format!("{s}, {}", if pool.healthy { say("integro", "healthy") } else { say("da verificare", "to check") })));
            }
        }
        let head = match &inf.fs {
            Some(f) => format!("{} · {}", nm(f.name()), human(inf.bytes)),
            None => format!("{} · {}", say("Spazio non allocato", "Unallocated space"), human(inf.bytes)),
        };
        let h0 = th.fs * 2 + 18 + if inf.used.is_some() { th.fs_small * 2 + 6 } else { 0 };
        let wide = area.w >= 520;
        let colw = if wide { (area.w - 36) / 2 } else { area.w - 28 };
        let per = if wide { lines.len().div_ceil(2) } else { lines.len() } as i32;
        let h = h0 + per * (th.fs_small + th.fs + 16) + 8;
        let g = Rect::new(area.x, y, area.w, h);
        ui::group(p, g, th);
        raw(p, g.x + 14, g.y + 10, th.fs, &inf.name, th.text, g.w - 28, Weight::Bold);
        raw(p, g.x + 14, g.y + 12 + th.fs * 5 / 4, th.fs_small, &head, th.text2, g.w - 28, Weight::Regular);
        let mut cy = g.y + th.fs * 2 + 18;
        if let Some(u) = inf.used {
            let bar = Rect::new(g.x + 14, cy, g.w - 28, 6);
            ui::avanza(p, bar, (u.min(inf.bytes) as u128 * 1000 / inf.bytes.max(1) as u128) as i32, rgb(inf.fs.as_ref().map(fs_rgb).unwrap_or(0x7A7F8C)), th);
            let t = format!("{} {} {} {} ({}%)", say("Occupato", "Used"), human(u), say("su", "of"), human(inf.bytes), u * 100 / inf.bytes.max(1));
            p.text(g.x + 14, cy + 10, th.fs_small, &t, th.text2);
            cy += th.fs_small * 2 + 6;
        }
        let y0 = cy;
        for (i, (k, v)) in lines.iter().enumerate() {
            let (col, row) = if wide { (i as i32 / per.max(1), i as i32 % per.max(1)) } else { (0, i as i32) };
            let x = g.x + 14 + col * (colw + 8);
            let yy = y0 + row * (th.fs_small + th.fs + 16);
            p.text_fit(x, yy, th.fs_small, k, th.text3, colw, Weight::Regular);
            raw(p, x, yy + th.fs_small + 4, th.fs, v, th.text, colw, Weight::Regular);
        }
        g.b() + 14
    }

    /// Le operazioni in coda, con «Annulla l'ultima» e «Applica».
    fn queue(&mut self, p: &mut Painter, th: &Theme, area: Rect, y: i32, d: &Disk) -> i32 {
        let n = d.ops.len();
        let lh = th.fs * 3 / 2 + 2;
        let hint = if n == 0 { ui::a_capo(p, th.fs_small, say("Nessuna. Le modifiche si vedono in anteprima e partono con Applica.", "None. Changes show as a preview and start with Apply."), area.w - 28) } else { Vec::new() };
        let body = if n == 0 { hint.len() as i32 * th.fs_small * 3 / 2 + 4 } else { n as i32 * lh + th.row_h + 18 };
        let g = Rect::new(area.x, y, area.w, th.fs * 2 + 14 + body);
        ui::group(p, g, th);
        let t = format!("{} ({n})", say("Operazioni in coda", "Queued operations"));
        p.text_b(g.x + 14, g.y + 10, th.fs, &t, th.text);
        let mut ly = g.y + th.fs * 2 + 8;
        if n == 0 {
            for l in hint {
                p.text(g.x + 14, ly, th.fs_small, &l, th.text3);
                ly += th.fs_small * 3 / 2;
            }
            return g.b() + 14;
        }
        let mut v = d.view.clone();
        for (i, op) in d.ops.iter().enumerate() {
            raw(p, g.x + 14, ly, th.fs, &format!("{}. {}", i + 1, op.describe(&v)), th.text, g.w - 28, Weight::Regular);
            v = ops::step(&v, op).unwrap_or(v);
            ly += lh;
        }
        let by = g.b() - th.row_h - 10;
        let u = say("Annulla l'ultima", "Undo the last");
        let uw = p.text_w(th.fs, u) + 28;
        let ur = Rect::new(g.x + 14, by, uw, th.row_h);
        ui::button(p, ur, u, false, th);
        self.hits.area(ur, TOOL + 7);
        let a = format!("{} ({n})", say("Applica", "Apply"));
        let aw = p.text_w(th.fs, &a) + 28;
        let ar = Rect::new(g.r() - 14 - aw, by, aw, th.row_h);
        ui::button(p, ar, &a, true, th);
        self.hits.area(ar, TOOL + 8);
        g.b() + 14
    }

    fn page_pool(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32, m: &Model) -> i32 {
        let th = *cx.th;
        if !self.wide {
            let b = Rect::new(area.x - 4, y, 120, th.row_h);
            draw_sym(p, cx.icons, Sym::Back, Rect::new(b.x, b.y + (b.h - 16) / 2, 16, 16), th.accent);
            p.text(b.x + 22, ty(b, th.fs), th.fs, say("Dischi", "Disks"), th.accent);
            self.hits.area(b, BACK);
            y += th.row_h + 8;
        }
        let pl = &m.pool;
        let mut tw = area.w;
        if !pl.devs.is_empty() {
            // La cifratura vale per tutto il pool: sta col suo nome, non fra i comandi sui dischi.
            let t = if pl.covers()[0] == Cover::Encrypt { say("Cifra i dischi", "Encrypt the disks") } else { say("Cifratura", "Encryption") };
            let bw = p.text_w(th.fs, t) + 28;
            let b = Rect::new(area.r() - bw, y + (th.fs_title * 23 / 20 * 5 / 4 - th.row_h) / 2, bw, th.row_h);
            ui::button(p, b, t, false, &th);
            self.hits.area(b, CIFRA);
            tw -= bw + 10;
        }
        p.title_fit(area.x, y, th.fs_title * 115 / 100, say("Pool Kintsugi", "Kintsugi pool"), th.text, tw);
        y += th.fs_title * 115 / 100 * 3 / 2;
        if pl.devs.is_empty() {
            ui::vuoto(p, cx.icons, Rect::new(area.x, y, area.w, 200), Sym::Disk, "Nessun pool Kintsugi", "Un pool unisce più dischi e rimette a posto da solo i dati rovinati.", None, &th);
            return y + 200;
        }
        let hl = pl.health();
        let hc = match hl {
            Health::Online if pl.rebuilding() => th.yellow,
            Health::Online => th.green,
            Health::Degraded => th.yellow,
            Health::Faulted => th.red,
        };
        dot(p, area.x + 4, y + th.fs / 2 + 2, hc);
        let s = pool_state(pl);
        let cnt = if pl.members().count() == 1 { format!("1 {}", say("disco", "disk")) } else { format!("{} {} {}", pl.working(), if pl.working() == 1 { say("disco su", "disk of") } else { say("dischi su", "disks of") }, pl.members().count()) };
        let line = format!("{} · {} · {} {}", say(s.0, s.1), cnt, human(pl.raw()), say("grezzi", "raw"));
        p.text_fit(area.x + 14, y, th.fs, &line, th.text2, area.w - 14, Weight::Regular);
        y += th.fs * 2 + 8;
        if let Some(w) = pl.work {
            // Lavoro in sottofondo: cosa fa e a che punto è.
            let l = match w.kind {
                WorkKind::Leave => say("Un disco sta uscendo, puoi continuare a lavorare", "A disk is leaving, you can keep working").to_string(),
                WorkKind::Rebuild => say("Un disco si ricostruisce, puoi continuare a lavorare", "A disk is being rebuilt, you can keep working").to_string(),
                WorkKind::Check => say("Verifica in corso", "Check in progress").to_string(),
                WorkKind::Protect => match pl.vols.iter().find_map(|v| v.to.map(|t| (v, t))) {
                    Some((v, t)) => format!("«{}»: {} → {}", nm(&v.name), nm(&v.protection.name()), nm(&t.name())),
                    None => say("La protezione di un volume sta cambiando", "A volume's protection is changing").to_string(),
                },
            };
            let l = format!("{l} · {}%", w.percent);
            p.text_fit(area.x, y, th.fs, &l, th.text, area.w, Weight::Regular);
            y += th.fs * 3 / 2 + 4;
            ui::avanza(p, Rect::new(area.x, y, area.w, 6), w.percent as i32 * 10, th.accent, &th);
            y += 20;
        }
        if let Some(c) = pl.cover {
            let l = match c {
                Covered { on: true, percent: 100 } => say("Cifrato: senza password nessuno legge i dischi", "Encrypted: nobody can read the disks without the password").to_string(),
                Covered { on: true, percent } => format!("{} · {percent}%", say("I dischi si cifrano, puoi continuare a lavorare e anche spegnere", "The disks are being encrypted, you can keep working or shut down")),
                Covered { percent, .. } => format!("{} · {percent}%", say("La cifratura si toglie, puoi continuare a lavorare e anche spegnere", "Encryption is being removed, you can keep working or shut down")),
            };
            draw_sym(p, cx.icons, Sym::Lock, Rect::new(area.x - 1, y, th.fs + 3, th.fs + 3), th.text2);
            p.text_fit(area.x + th.fs + 8, y, th.fs, &l, th.text, area.w - th.fs - 8, Weight::Regular);
            y += th.fs * 3 / 2 + 4;
            if c.percent < 100 {
                ui::avanza(p, Rect::new(area.x, y, area.w, 6), c.percent as i32 * 10, th.accent, &th);
                y += 16;
            }
            y += 4;
        }
        let stays = pl.devs.get(m.dev).is_some_and(|d| d.leaving);
        let two = pl.devs.get(m.dev).is_some_and(|d| d.spare || d.failed || pl.working() >= 2);
        y = self.buttons(
            p,
            &th,
            area,
            y,
            &[
                (say("Nuovo volume", "New volume"), true, false, TOOL + 1),
                (if m.replacing().is_some() { say("Sostituisci il disco", "Replace the disk") } else { say("Aggiungi un disco", "Add a disk") }, !m.pool_candidates().is_empty(), false, ADDD),
                if stays { (say("Tieni nel pool", "Keep in pool"), true, false, TOOL + 2) } else { (say("Togli dal pool", "Remove from pool"), two && !pl.leaving(), true, TOOL + 2) },
                (say("Protezione", "Protection"), pl.failed() == 0 && pl.vols.get(m.vol).is_some(), false, PROT),
                (say("Verifica", "Check"), pl.work.is_none(), false, TOOL + 5),
            ],
        );
        // Dischi del pool: si sceglie quello da togliere.
        y = gruppo::titolo(p, area.x, y, area.w, say("Dischi del pool", "Pool disks"), &th);
        let v: Vec<Riga> = pl.devs.iter().enumerate().map(|(i, d)| {
            let st = format!("{} · {}", human(d.bytes), match d {
                _ if d.leaving => say("sta uscendo", "leaving"),
                _ if d.failed => say("manca", "missing"),
                _ if d.fast => say("memoria veloce", "fast cache"),
                _ if d.spare => say("di scorta", "spare"),
                _ if d.rebuilding => say("si ricostruisce", "rebuilding"),
                _ => say("sano", "healthy"),
            });
            Riga::dato(&d.name, st).vera().segno(Segno::Tessera(Sym::Disk, rgb(if d.failed { 0xC03A20 } else { 0x7A7F8C }))).tinta(d.failed.then_some(th.red)).scelta(i == m.dev && pl.devs.len() > 1)
        }).collect();
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (i, z) in zone.iter().enumerate() {
            self.hits.area(z.0, DEVR + i as u16);
        }
        // Volumi.
        y = gruppo::titolo(p, area.x, sotto, area.w, say("Volumi", "Volumes"), &th);
        if pl.vols.is_empty() {
            p.text(area.x + 4, y, th.fs, say("Nessun volume: creane uno con «Nuovo volume».", "No volume: create one with “New volume”."), th.text3);
            return y + th.fs * 2;
        }
        let v: Vec<Riga> = pl.vols.iter().enumerate().map(|(i, v)| {
            let used = if v.locked { say("Bloccato", "Locked").to_string() } else { v.used.map(human).unwrap_or_else(|| "—".into()) };
            let used = if v.quota > 0 && !v.locked { format!("{used} {} {}", say("di", "of"), human(v.quota)) } else { used };
            let nota = format!("{} · {}", nm(&v.protection.name()), human(pl.usable(v.protection)));
            Riga::new(&v.name, nota).vera().punto((v.protection.tolerates() == 0).then_some(th.red)).fine(Fine::Dato(used.into())).scelta(i == m.vol)
        }).collect();
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (i, z) in zone.iter().enumerate() {
            self.hits.area(z.0, VOLR + i as u16);
        }
        y = sotto - 4;
        if let Some(v) = pl.vols.get(m.vol) {
            let usado = v.used.map(human).unwrap_or_else(|| say("non noto", "unknown").to_string());
            let l1 = v.protection.explain(pl.working());
            let l2 = format!("{} {} · {} {}", say("Spazio utile circa", "Usable space about"), human(pl.usable(v.protection)), say("usato", "used"), usado);
            let l3 = match (v.quota, v.reserve) {
                (0, 0) => String::new(),
                (q, 0) => format!("{} {}", say("Limite", "Limit"), human(q)),
                (0, r) => format!("{} {}", say("Spazio garantito", "Guaranteed space"), human(r)),
                (q, r) => format!("{} {} · {} {}", say("Limite", "Limit"), human(q), say("spazio garantito", "guaranteed space"), human(r)),
            };
            let mut ls = ui::a_capo(p, th.fs, &l1, area.w - 28);
            ls.extend(ui::a_capo(p, th.fs, &l2, area.w - 28));
            if !l3.is_empty() {
                ls.extend(ui::a_capo(p, th.fs, &l3, area.w - 28));
            }
            if let Some(t) = match v.seal {
                Seal::Good(b) if crate::lang::get() == crate::lang::Lang::En => Some(format!("Sealed: build {b}, valid signature. Read only")),
                Seal::Bad => Some(say("Il sigillo non torna: il volume resta chiuso", "The seal does not match: the volume stays closed").into()),
                s => s.text(),
            } {
                ls.extend(ui::a_capo(p, th.fs, &t, area.w - 28));
            }
            if v.nocase {
                ls.extend(ui::a_capo(p, th.fs, say("I nomi dei file non distinguono le maiuscole", "File names ignore case"), area.w - 28));
            }
            if let Some(t) = copies_text(&v.copies) {
                ls.extend(ui::a_capo(p, th.fs, &t, area.w - 28));
            }
            let h = ls.len() as i32 * th.fs * 3 / 2 + th.fs * 2 + 14;
            let g = Rect::new(area.x, y, area.w, h);
            ui::group(p, g, &th);
            raw(p, g.x + 14, g.y + 10, th.fs, &v.name, th.text, g.w - 28, Weight::Bold);
            let mut ly = g.y + th.fs * 2 + 8;
            for l in &ls {
                raw(p, g.x + 14, ly, th.fs, l, th.text2, g.w - 28, Weight::Regular);
                ly += th.fs * 3 / 2;
            }
            y = self.buttons(p, &th, area, g.b() + 10, &[(say("Limite e spazio garantito", "Limit and guaranteed space"), !v.locked, false, LIMS), (if v.nocase { say("Distingui le maiuscole", "Tell case apart") } else { say("Ignora le maiuscole", "Ignore case") }, !v.locked && v.seal == Seal::No, false, NAMES), (say("Copie automatiche", "Automatic copies"), !v.locked && v.seal == Seal::No, false, COPIES)]);
        }
        let risk = pl.at_risk();
        if !risk.is_empty() {
            let l = format!("{}: {}. {}", say("Senza protezione", "Unprotected"), risk.join(", "), say("Un disco rotto li fa perdere.", "A failed disk loses them."));
            for t in ui::a_capo(p, th.fs, &l, area.w) {
                p.text(area.x, y, th.fs, &t, th.red);
                y += th.fs * 3 / 2;
            }
        }
        y
    }

    // --------------------------------------------------------------------- dialoghi

    /// Le righe, il titolo e il testo del pulsante di conferma della finestra aperta.
    fn lines(m: &Model) -> (String, Vec<Ln>, &'static str) {
        match &m.dialog {
            Dialog::New { sectors, max, kind, fmt, name, pass, .. } => {
                let mut v = alloc::vec![Ln::Size(*sectors, ops::MIN_SECTORS, *max), Ln::Pick("Tipo", nm(Kind::CHOICES[*kind].name()), D_KIND), Ln::Pick("Formato", nm(FORMATS[*fmt]), D_FMT), Ln::Field("Nome", name.clone(), false, D_NAME)];
                if *fmt == 1 {
                    v.push(Ln::Field("Passphrase", pass.clone(), true, D_PASS));
                }
                ("Nuova partizione".into(), v, "Crea")
            }
            Dialog::Resize { guid, sectors, min, max } => {
                let name = m.cur().and_then(|d| d.preview().part(*guid).map(|x| x.name.clone())).unwrap_or_default();
                (format!("{} «{}»", say("Ridimensiona", "Resize"), name), alloc::vec![Ln::Size(*sectors, *min, *max)], "Ridimensiona")
            }
            Dialog::Format { fmt, name, pass, .. } => {
                let mut v = alloc::vec![Ln::Note(say("Il contenuto della partizione sarà cancellato.", "The contents of the partition will be erased.").into(), true), Ln::Pick("Formato", nm(FORMATS[*fmt]), D_FMT), Ln::Field("Nome", name.clone(), false, D_NAME)];
                if *fmt == 1 {
                    v.push(Ln::Field("Passphrase", pass.clone(), true, D_PASS));
                }
                ("Formatta".into(), v, "Formatta")
            }
            Dialog::Vol { name, prot, pass, .. } => {
                let pr = Protection::ALL[*prot];
                (
                    "Nuovo volume".into(),
                    alloc::vec![Ln::Field("Nome", name.clone(), false, D_NAME), Ln::Pick("Protezione", nm(&pr.name()), D_PROT), Ln::Note(pr.explain(m.pool.working()), false), Ln::Field("Passphrase (facoltativa)", pass.clone(), true, D_PASS)],
                    "Crea",
                )
            }
            Dialog::Unlock { name, pass } => (format!("{} «{}»", say("Sblocca", "Unlock"), name), alloc::vec![Ln::Field("Passphrase", pass.clone(), true, D_PASS)], "Sblocca"),
            Dialog::ConfirmApply => {
                let mut l = Vec::new();
                if let Some(d) = m.cur() {
                    let mut v = d.view.clone();
                    for (i, op) in d.ops.iter().enumerate() {
                        l.push(format!("{}. {}", i + 1, op.describe(&v)));
                        v = ops::step(&v, op).unwrap_or(v);
                    }
                }
                ("Applicare le modifiche?".into(), alloc::vec![Ln::List(l), Ln::Note(say("Dopo non si torna indietro.", "There is no going back.").into(), true)], "Applica")
            }
            Dialog::ConfirmInit => ("Inizializzare il disco?".into(), alloc::vec![Ln::Note(say("Crea una tabella GPT vuota: le partizioni di adesso spariscono dal disco.", "Creates an empty GPT table: the current partitions disappear from the disk.").into(), true)], "Inizializza"),
            Dialog::Protect { name, prot } => (
                format!("{} «{name}»", say("Protezione di", "Protection of")),
                alloc::vec![
                    Ln::Pick("Protezione", nm(&Protection::ALL[*prot].name()), D_PROT),
                    Ln::Note(Protection::ALL[*prot].explain(m.pool.working()), Protection::ALL[*prot].tolerates() == 0),
                    Ln::Note(say("Vale per tutto il volume, file già scritti compresi. Va avanti in sottofondo.", "It covers the whole volume, existing files included. It runs in the background.").into(), false),
                ],
                "Cambia",
            ),
            Dialog::Limits { name, quota, reserve } => {
                let v = |b: u64| if b == 0 { say("Nessuno", "None").to_string() } else { human(b) };
                let used = m.pool.vols.iter().find(|v| v.name == *name).and_then(|v| v.used).unwrap_or(0);
                let mut l = alloc::vec![Ln::Pick("Spazio garantito", v(*reserve), D_PROT)];
                if name == haiku_disks::pool::SYSTEM {
                    l.push(Ln::Note(say("Gli altri volumi non possono prenderlo: il sistema lo trova sempre.", "Other volumes cannot take it: the system will always find it.").into(), false));
                } else {
                    l.insert(0, Ln::Pick("Limite", v(*quota), D_FMT));
                    l.push(if *quota > 0 && *quota < used {
                        Ln::Note(say("Il volume ha già di più: potrai solo cancellare finché non rientra. Non si perde niente.", "The volume already holds more: you can only delete until it fits. Nothing is lost.").into(), true)
                    } else {
                        Ln::Note(say("Oltre il limite il volume non cresce. Lo spazio garantito non lo prende nessun altro volume. Copie, parità e snapshot non contano.", "The volume does not grow past the limit. No other volume can take the guaranteed space. Copies, parity and snapshots do not count.").into(), false)
                    });
                }
                (format!("{} «{name}»", say("Spazio di", "Space of")), l, "Cambia")
            }
            Dialog::Copies { name, every, hold } => {
                let mut l = alloc::vec![Ln::Pick("Copie", every_text(*every).into(), D_PROT)];
                if *every != Every::Never {
                    l.push(Ln::Pick("Bloccate per", if *hold == 0 { say("Nessun blocco", "No lock").into() } else { days(*hold) }, D_FMT));
                }
                l.push(Ln::Note(match every {
                    Every::Never => say("Nessuna copia nuova. Quelle già fatte restano.", "No new copies. Existing ones stay."),
                    Every::Hour => say("Restano una all'ora per un giorno, una al giorno per una settimana, una a settimana per un mese.", "Keeps one per hour for a day, one per day for a week, one per week for a month."),
                    Every::Day => say("Restano una al giorno per una settimana, una a settimana per un mese, una al mese per tre mesi.", "Keeps one per day for a week, one per week for a month, one per month for three months."),
                }.into(), false));
                l.push(if *every != Every::Never && *hold > 0 {
                    Ln::Note(say("Finché sono bloccate nessuno può cancellarle, nemmeno tu: un virus che cifra i file non le tocca. Lo spazio torna libero solo dopo.", "While locked nobody can delete them, not even you: ransomware cannot touch them. Their space is freed only afterwards.").into(), true)
                } else {
                    Ln::Note(say("Occupano solo ciò che cambia. Non sostituiscono un backup su un altro disco.", "They only take the space of what changes. They do not replace a backup on another disk.").into(), false)
                });
                (format!("{} «{name}»", say("Copie di", "Copies of")), l, "Cambia")
            }
            Dialog::Cover { act, now, new, again, .. } => {
                let mut l = Vec::new();
                if m.pool.covers().len() > 1 {
                    l.push(Ln::Pick("Cosa", nm(act.name()), D_PROT));
                }
                if *act != Cover::Encrypt {
                    l.push(Ln::Field("Password di adesso", now.clone(), true, D_NAME));
                }
                if act.renews() {
                    l.push(Ln::Field("Password nuova", new.clone(), true, D_PASS));
                    l.push(Ln::Field("Ripeti la password", again.clone(), true, D_AGAIN));
                }
                l.push(Ln::Note(match act {
                    Cover::Encrypt => say("Il computer la chiede a ogni accensione. Va avanti in sottofondo, e i file già scritti sono compresi.", "The computer asks for it every time it starts. It runs in the background and covers existing files."),
                    Cover::Password => say("Quella di prima non apre più. La chiave di recupero resta la stessa.", "The old one stops working. The recovery key stays the same."),
                    Cover::Recovery => say("Quella di prima non apre più.", "The old one stops working."),
                    Cover::Decrypt => say("Chi prende i dischi potrà leggerli. Va avanti in sottofondo.", "Anyone who takes the disks will be able to read them. It runs in the background."),
                }.into(), *act == Cover::Decrypt));
                if *act == Cover::Encrypt {
                    l.push(Ln::Note(say("Dopo ti do una chiave di recupero. Se perdi anche quella, i dati non si recuperano.", "You will then get a recovery key. If you lose that too, the data cannot be recovered.").into(), true));
                }
                (say("Cifratura dei dischi", "Disk encryption").into(), l, match act {
                    Cover::Encrypt => "Cifra",
                    Cover::Password | Cover::Recovery => "Cambia",
                    Cover::Decrypt => "Togli",
                })
            }
            Dialog::Secret(k) => (
                say("Chiave di recupero dei dischi", "Disk recovery key").into(),
                alloc::vec![Ln::Key(k.clone()), Ln::Note(say("Scrivila su carta: apre i dischi se dimentichi la password. Non la rivedrai.", "Write it on paper: it opens the disks if you forget the password. You will not see it again.").into(), true)],
                "",
            ),
            Dialog::Names { name, on } => {
                let mut l = alloc::vec![
                    Ln::Note(if *on { say("«Foto» e «foto» diventano lo stesso nome, come su Windows e Mac.", "“Photo” and “photo” become the same name, as on Windows and Mac.") } else { say("«Foto» e «foto» tornano a essere due nomi diversi.", "“Photo” and “photo” go back to being two different names.") }.into(), false),
                    Ln::Note(say("Vale anche per i file già scritti. I nomi restano scritti come sono.", "It covers existing files too. Names stay written as they are.").into(), false),
                ];
                if *on {
                    l.push(Ln::Note(say("Alcuni programmi Linux usano due nomi che cambiano solo per le maiuscole: qui non potranno.", "Some Linux programs use two names that differ only in case: they will not be able to here.").into(), false));
                }
                (format!("{} «{name}»", say("Nomi di", "Names of")), l, if *on { "Ignora" } else { "Distingui" })
            }
            Dialog::AddDisk { choices, pick, replace: Some(n), .. } => (
                format!("{} «{}»", say("Sostituisci", "Replace"), m.pool.devs.get(*n).map(|d| d.name.as_str()).unwrap_or("")),
                alloc::vec![
                    Ln::Pick("Partizione", choices.get(*pick).map(|c| c.2.clone()).unwrap_or_default(), D_FMT),
                    Ln::Note(say("I dati protetti si ricostruiscono dagli altri dischi. Ciò che stava solo sul disco mancante è perso: se puoi, prima ricollega quello.", "Protected data is rebuilt from the other disks. Whatever was only on the missing disk is lost: if you can, reconnect that one first.").into(), true),
                ],
                "Sostituisci",
            ),
            Dialog::AddDisk { choices, pick, to, .. } => (
                say("Aggiungi un disco al pool", "Add a disk to the pool").into(),
                alloc::vec![
                    Ln::Pick("Partizione", choices.get(*pick).map(|c| c.2.clone()).unwrap_or_default(), D_FMT),
                    Ln::Pick("Uso", match to {
                        Use::Space => say("Più spazio", "More space"),
                        Use::Spare => say("Di scorta", "Spare"),
                        Use::Fast => say("Memoria veloce", "Fast cache"),
                    }.into(), D_PROT),
                    match to {
                        Use::Spare => Ln::Note(say("Resta vuoto. Se un disco si rompe prende il suo posto da solo e i dati si ricostruiscono. Deve essere grande almeno quanto gli altri.", "It stays empty. If a disk fails it takes its place by itself and the data is rebuilt. It must be at least as large as the others.").into(), false),
                        Use::Fast => Ln::Note(say("Un SSD che tiene una copia di ciò che leggi spesso dai dischi rotanti, per averlo subito. Non dà spazio. Se si rompe o lo togli non perdi niente.", "An SSD that keeps a copy of what you often read from the spinning disks, to have it at once. It adds no space. If it fails or you remove it, nothing is lost.").into(), false),
                        Use::Space => Ln::Note(say("Entra nel pool a caldo: lo spazio cresce subito. Diventa di tipo Kintsugi e resta protetta finché è nel pool.", "It joins the pool live: space grows at once. It becomes a Kintsugi partition, protected while in the pool.").into(), false),
                    },
                ],
                "Aggiungi",
            ),
            Dialog::RemoveDev(n) => (
                format!("{} «{}»", say("Togli dal pool", "Remove from pool"), m.pool.devs.get(*n).map(|d| d.name.as_str()).unwrap_or("")),
                alloc::vec![Ln::Note(match m.pool.devs.get(*n) {
                    Some(d) if d.fast => say("Ha solo copie di ciò che sta sugli altri dischi. La partizione torna libera.", "It only holds copies of what is on the other disks. The partition is free again."),
                    Some(d) if d.spare => say("È una scorta: non ha dati. La partizione torna libera.", "It is a spare: it holds no data. The partition is free again."),
                    Some(d) if d.failed => say("I dati che aveva si ricostruiscono sui dischi rimasti, poi il pool va avanti senza. Se puoi, è meglio sostituirlo.", "The data it held is rebuilt on the remaining disks, then the pool goes on without it. Replacing it is better, if you can."),
                    _ => say("I suoi dati passano prima sugli altri dischi del pool; poi la partizione torna libera.", "Its data moves to the other pool disks first; then the partition is free again."),
                }.into(), false)],
                "Togli",
            ),
            Dialog::Report(l) => ("Primo soccorso".into(), alloc::vec![Ln::List(l.clone())], ""),
            Dialog::Repair(l, _) => ("Primo soccorso".into(), alloc::vec![Ln::List(l.clone())], "Ripara"),
            Dialog::None => (String::new(), Vec::new(), ""),
        }
    }

    /// La finestra di dialogo al centro, sopra un velo; ogni cosa fuori dalla finestra non si tocca.
    /// Su uno schermo basso (PSP) i pulsanti salgono in cima, come nei fogli dei telefoni.
    fn sheet(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, m: &Model) {
        let th = *cx.th;
        p.fill(r, ui::velo(&th));
        self.hits.clear();
        self.slider = None;
        let top = r.h < 340;
        let w = (r.w - 24).min(440);
        let (title, lines, ok) = Self::lines(m);
        let inner = w - 36;
        let (rh, gap) = (th.row_h + if top { 2 } else { 6 }, if top { 4 } else { 6 });
        let (head, foot) = if top { (th.row_h + 16, 8) } else { (th.fs * 2 + 22, th.row_h + 22) };
        let lh = th.fs_small * 3 / 2;
        let size_h = th.fs * 2 + if top { 10 } else { 34 };
        let sopra = if top { 0 } else { lh + 2 };
        let height = |l: &Ln, n: usize| match l {
            Ln::Note(..) | Ln::List(_) => n as i32 * lh + 10,
            Ln::Size(..) => size_h,
            Ln::Key(_) => rh + 12,
            // La parola sopra la sua riga; sugli schermi bassi accanto.
            _ => rh + gap + sopra,
        };
        let mut body: Vec<(Ln, Vec<String>)> = lines
            .into_iter()
            .map(|l| {
                let wrapped = match &l {
                    Ln::Note(s, _) => ui::a_capo(p, th.fs_small, s, inner),
                    Ln::List(v) => v.iter().flat_map(|s| ui::a_capo(p, th.fs_small, s, inner)).collect(),
                    _ => Vec::new(),
                };
                (l, wrapped)
            })
            .collect();
        // Le liste lunghe si accorciano con «… +k» invece di uscire dalla finestra.
        let fixed: i32 = body.iter().map(|(l, wr)| height(l, if matches!(l, Ln::List(_)) { 0 } else { wr.len() })).sum();
        let cap = ((r.h - 16 - head - foot - fixed) / lh).max(2) as usize;
        for (l, wr) in body.iter_mut() {
            if matches!(l, Ln::List(_)) && wr.len() > cap {
                let extra = wr.len() - (cap - 1);
                wr.truncate(cap - 1);
                wr.push(format!("… +{extra}"));
            }
        }
        let h = (head + foot + body.iter().map(|(l, wr)| height(l, wr.len())).sum::<i32>()).min(r.h - 8);
        let sr = Rect::new(r.cx() - w / 2, r.cy() - h / 2, w, h);
        ui::foglietto(p, sr, 14, &th);
        // Pulsanti: in fondo a destra, o in cima con il titolo in mezzo.
        let by = if top { sr.y + 8 } else { sr.b() - th.row_h - 16 };
        let mut left = sr.x + 18;
        let mut right = sr.r() - 18;
        if ok.is_empty() {
            let b = Rect::new(right - 110, by, 110, th.row_h);
            ui::button(p, b, say("Chiudi", "Close"), true, &th);
            self.hits.area(b, D_OK);
            right = b.x - 8;
        } else {
            let ow = (p.text_w(th.fs, ok) + 36).max(110);
            let b = Rect::new(right - ow, by, ow, th.row_h);
            ui::button(p, b, ok, true, &th);
            self.hits.area(b, D_OK);
            let n = if top { Rect::new(left - 6, by, 100, th.row_h) } else { Rect::new(b.x - 8 - 100, by, 100, th.row_h) };
            ui::button(p, n, say("Annulla", "Cancel"), false, &th);
            self.hits.area(n, D_NO);
            if top {
                left = n.r() + 8;
                right = b.x - 8;
            }
        }
        if top {
            let band = Rect::new(left, by, (right - left).max(0), th.row_h);
            if band.w > 80 {
                p.text_center(band, th.fs, &title, th.text, Weight::Bold);
            }
        } else {
            p.title_fit(sr.x + 18, sr.y + 16, th.fs_title, &title, th.text, inner);
        }
        let mut y = sr.y + head;
        let focused = self.dfocus.min(body.iter().filter(|(l, _)| ids(l).is_some()).count().saturating_sub(1));
        let mut k = 0usize;
        for (l, wrapped) in &body {
            let f = ids(l).is_some() && {
                k += 1;
                k - 1 == focused
            };
            match l {
                Ln::Note(_, warn) => {
                    for t in wrapped {
                        p.text(sr.x + 18, y, th.fs_small, t, if *warn { th.red } else { th.text2 });
                        y += lh;
                    }
                    y += 10;
                }
                Ln::List(_) => {
                    for t in wrapped {
                        raw(p, sr.x + 18, y, th.fs_small, t, th.text, inner, Weight::Regular);
                        y += lh;
                    }
                    y += 10;
                }
                Ln::Key(k) => {
                    // Su una riga sola anche nella finestra più stretta.
                    let mut fs = th.fs * 5 / 4;
                    while fs > 8 && p.width_raw(fs, k, Face::Mono, Weight::Bold) > inner {
                        fs -= 1;
                    }
                    let kw = p.width_raw(fs, k, Face::Mono, Weight::Bold);
                    p.text_raw(sr.cx() - kw / 2, y + (rh - fs * 5 / 4) / 2, fs, k, th.accent, Face::Mono, Weight::Bold);
                    y += rh + 12;
                }
                Ln::Size(cur, min, max) => {
                    p.text(sr.x + 18, y, th.fs, say("Dimensione", "Size"), th.text);
                    let v = human(cur * SECTOR);
                    let vw = p.text_w(th.fs, &v);
                    p.text(sr.r() - 18 - vw, y, th.fs, &v, th.text);
                    let s = Rect::new(sr.x + 18, y + th.fs * 3 / 2, inner, 20);
                    ui::slider(p, s, (cur * 1000 / (*max).max(1)) as i32, &th);
                    if f {
                        p.stroke(s.inset_xy(-6, -3), 10, 2, th.accent);
                    }
                    if !top {
                        let lim = format!("{} – {}", human(min * SECTOR), human(max * SECTOR));
                        p.text(sr.x + 18, s.b() + 2, th.fs_small, &lim, th.text3);
                    }
                    self.slider = Some(s.inset_xy(-8, -6));
                    self.hits.area(s.inset_xy(-8, -6), D_SIZE);
                    y += size_h;
                }
                Ln::Pick(label, _, id) | Ln::Field(label, _, _, id) => {
                    let b = if top {
                        p.text_fit(sr.x + 18, ty(Rect::new(0, y, 0, rh), th.fs), th.fs, label, th.text2, inner / 3, Weight::Regular);
                        Rect::new(sr.x + 18 + inner / 3, y, inner * 2 / 3, rh)
                    } else {
                        p.text_fit(sr.x + 18, y, th.fs_small, label, th.text2, inner, Weight::Regular);
                        Rect::new(sr.x + 18, y + sopra, inner, rh)
                    };
                    match l {
                        Ln::Field(_, v, segreto, _) => ui::TextField::new(v).campo(p, b, "", *segreto, f, &th),
                        Ln::Pick(_, v, _) => ui::tendina(p, cx.icons, b, v, f, &th),
                        _ => {}
                    }
                    self.hits.area(b, *id);
                    y += rh + gap + sopra;
                }
            }
        }
    }
}

impl App for Dischi {
    fn kind(&self) -> AppKind {
        AppKind::Disks
    }
    fn fascia(&self, _fs: &Fs) -> Option<Fascia> {
        self.fascia.clone()
    }
    fn title(&self, _fs: &Fs) -> String {
        crate::lang::tr("Dischi").into()
    }
    fn size(&self) -> (i32, i32) {
        (860, 580)
    }
    fn min_size(&self) -> (i32, i32) {
        (300, 240)
    }
    fn typing(&self) -> bool {
        self.m.as_ref().is_some_and(|m| matches!(m.dialog, Dialog::New { .. } | Dialog::Format { .. } | Dialog::Vol { .. } | Dialog::Unlock { .. } | Dialog::Cover { .. }))
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        k == Key::F(9) || (m.ctrl && !m.alt && !m.sup && matches!(k, Key::Char('n') | Key::Char('z') | Key::Enter))
    }
    /// La barra laterale dei dispositivi è una parte di sistema: il suo tasto sta accanto ai cerchi.
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [self.m.as_ref().map(|_| (M_SIDE, if self.wide { self.lato } else { self.list })), None, None]
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        self.barra.togli();
        self.colonne.via();
        self.slider = None;
        self.wide = r.w >= WIDE;
        self.view = r;
        if self.model(&cx.salt).is_none() {
            _ = ui::vuoto(p, cx.icons, r, Sym::Disk, "Nessun disco da gestire", "Questa macchina non ha dischi su cui Dischi possa lavorare.", None, &th);
            return;
        }
        let m = self.m.take().unwrap();
        let sb = ui::larghi(p, r.w, [self.wide && self.lato, false])[0];
        if sb > 0 {
            self.side(cx, p, Rect { w: sb, ..r }, &m);
        }
        let area0 = Rect::new(r.x + sb, r.y, r.w - sb, r.h);
        let area = area0.inset_xy(if self.wide { 20 } else { 12 }, 12);
        let old = p.clip_to(area0);
        let mut end = self.page(cx, p, area, &m);
        // Con le frecce la riga scelta resta in vista: si scorre e si ridisegna la pagina.
        if let Some(h) = self.reveal.take().and_then(|id| self.hit(id)) {
            let d = if h.y < area0.y + 4 { h.y - area0.y - 4 } else if h.b() > area0.b() - 4 { h.b() - area0.b() + 4 } else { 0 };
            if d != 0 {
                self.scroll = (self.scroll + d).clamp(0, (self.total - area0.h).max(0));
                self.hits.clear();
                p.fill(area0, th.window);
                end = self.page(cx, p, area, &m);
            }
        }
        self.total = end + self.scroll - area0.y + 12;
        self.scroll = self.scroll.clamp(0, (self.total - area0.h).max(0));
        ui::scrollbar(p, area0, self.total, area0.h, self.scroll, &th);
        p.restore(old);
        if m.dialog != Dialog::None {
            self.sheet(cx, p, r, &m);
        }
        self.m = Some(m);
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let nuovi = self.cambiati();
        // Il messaggio di riuscita sparisce da solo, un errore resta finché non lo si toglie.
        let st = self.m.as_ref().and_then(|m| m.status.clone());
        let via = st.is_some() && cx.now_ms.wrapping_sub(*self.said.get_or_insert(cx.now_ms)) > SAID;
        self.fascia = st.filter(|s| s.1 || !via).map(|(testo, avviso)| Fascia { sym: if avviso { Sym::Info } else { Sym::Check }, testo, avviso, verbo: None, chiudi: Some(TOGLI) });
        // Un disco può rompersi o tornare mentre la finestra è aperta: ogni tanto si guarda il pool
        // vero (nessun accesso ai dischi). Mai sotto un dialogo o con operazioni in coda.
        if cx.now_ms.wrapping_sub(self.seen) >= 2000 {
            self.seen = cx.now_ms;
            if let (Some(m), Some(h)) = (self.m.as_mut(), host()) {
                if matches!(m.dialog, Dialog::None) && m.disks.iter().all(|d| d.ops.is_empty()) {
                    let now = (h.pool)();
                    if now.work != m.pool.work && now.devs == m.pool.devs {
                        // Solo l'avanzamento: i dischi non si rileggono.
                        m.pool = now;
                        return true;
                    }
                    if now != m.pool {
                        m.reload((h.disks)(), now);
                        if let Some(i) = m.pool.devs.iter().position(|d| d.failed && !d.spare) {
                            m.dev = i;
                        }
                        return true;
                    }
                }
            }
        }
        nuovi
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.barra.wheel(x, y, d) {
            return;
        }
        self.scroll = (self.scroll - d * 24).clamp(0, (self.total - self.view.h).max(0));
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, c: u8, _m: Mods) {
        if let (Some(s), Some(&(_, D_SIZE))) = (self.slider, self.hits.0.iter().rev().find(|(r, _)| r.contains(x, y))) {
            self.sliding = true;
            self.send(Action::SizeAt(ui::slider_value(s.inset_xy(8, 6), x) as u32));
            return;
        }
        if let Some(id) = self.hits.at(x, y).or(self.barra.hit(x, y)) {
            self.act(id);
        } else if self.m.as_ref().is_some_and(|m| m.dialog == Dialog::None) {
            self.colonne.premi(x, y, c);
        }
    }
    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if self.colonne.sul_bordo(x, y) { Cursor::ResizeH } else { Cursor::Arrow }
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, _y: i32) {
        self.colonne.tira(x);
        if let (true, Some(s)) = (self.sliding, self.slider) {
            self.send(Action::SizeAt(ui::slider_value(s.inset_xy(8, 6), x) as u32));
        }
    }
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.sliding = false;
        self.colonne.lascia();
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, mods: Mods) -> bool {
        let Some(m) = self.m.as_ref() else { return false };
        if m.dialog != Dialog::None {
            if mods.ctrl || mods.alt || mods.sup {
                return false;
            }
            // Frecce ovunque: su e giù (o Tab) passano di riga in riga; sinistra e destra cambiano la
            // taglia o la scelta; le lettere vanno nel campo che ha il fuoco; Invio conferma, Esc annulla.
            let ids: Vec<u16> = Self::lines(m).1.iter().filter_map(ids).collect();
            let at = self.dfocus.min(ids.len().saturating_sub(1));
            let cur = ids.get(at).copied();
            let to = |s: &mut Self, i: usize| {
                s.dfocus = i;
                match ids[i] {
                    D_NAME => s.send(Action::Focus(Field::Name)),
                    D_PASS => s.send(Action::Focus(Field::Pass)),
                    D_AGAIN => s.send(Action::Focus(Field::Again)),
                    _ => {}
                }
            };
            match k {
                Key::Esc => self.send(Action::Cancel),
                Key::Enter => self.send(Action::Ok),
                Key::Up if at > 0 => to(self, at - 1),
                Key::Down if at + 1 < ids.len() => to(self, at + 1),
                Key::Tab if !ids.is_empty() => to(self, (at + 1) % ids.len()),
                Key::Left | Key::Right if cur == Some(D_SIZE) => self.send(Action::Size(if k == Key::Left { -1 } else { 1 })),
                Key::Home | Key::End if cur == Some(D_SIZE) => self.send(Action::Size(if k == Key::Home { -64 } else { 64 })),
                Key::Left | Key::Right | Key::Char(' ') if matches!(cur, Some(D_KIND | D_FMT | D_PROT)) => self.act(cur.unwrap_or(0)),
                Key::Backspace if matches!(cur, Some(D_NAME | D_PASS | D_AGAIN)) => self.send(Action::Backspace),
                Key::Char(c) if matches!(cur, Some(D_NAME | D_PASS | D_AGAIN)) => self.send(Action::Key(c)),
                _ => {}
            }
            return true;
        }
        let pool = m.mode == Mode::Pool;
        let (disk, row, vol, nd) = (m.disk, m.row, m.vol, m.disks.len());
        if mods.ctrl && !mods.alt && !mods.sup {
            match k {
                Key::Char('n') => self.send(Action::Tool(Tool::New)),
                Key::Char('z') if !pool => self.send(Action::Tool(Tool::Undo)),
                Key::Enter if !pool => self.send(Action::Tool(Tool::Apply)),
                _ => return false,
            }
            return true;
        }
        if mods.ctrl || mods.alt || mods.sup {
            return false;
        }
        let max = (self.total - self.view.h).max(0);
        let page = (self.view.h - 40).max(40);
        match k {
            Key::F(9) => self.toggle_side(),
            Key::Esc if !self.wide && !self.list => self.list = true,
            Key::Up => self.step(pool, if pool { vol } else { row }.saturating_sub(1)),
            Key::Down => self.step(pool, if pool { vol } else { row } + 1),
            Key::Tab if !pool && nd > 0 => self.pick_disk(if mods.shift { (disk + nd - 1) % nd } else { (disk + 1) % nd }),
            Key::Delete if !pool => self.send(Action::Tool(Tool::Delete)),
            Key::PgUp => self.scroll = (self.scroll - page).max(0),
            Key::PgDn => self.scroll = (self.scroll + page).min(max),
            Key::Home => self.scroll = 0,
            Key::End => self.scroll = max,
            _ => return false,
        }
        true
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let pool = self.m.as_ref().is_some_and(|m| m.mode == Mode::Pool);
        let it = |t: Tool, label: &str, key: &'static str, s: Sym| MenuItem::new(label, key, M_TOOL + Tool::ALL.iter().position(|&x| x == t).unwrap() as u16).sym(s).enabled(!pool || matches!(t, Tool::New | Tool::Pool | Tool::Delete | Tool::FirstAid));
        let v = alloc::vec![
            it(Tool::New, say("Nuova partizione…", "New partition…"), "Ctrl N", Sym::Plus),
            it(Tool::Delete, say("Elimina", "Delete"), "Canc", Sym::Trash),
            it(Tool::Resize, say("Ridimensiona…", "Resize…"), "", Sym::Sliders),
            it(Tool::Format, say("Formatta…", "Format…"), "", Sym::Brush),
            MenuItem::sep(),
            it(Tool::FirstAid, say("Primo soccorso", "First aid"), "", Sym::Shield),
            it(Tool::Init, say("Inizializza il disco…", "Initialize the disk…"), "", Sym::Rotate),
            MenuItem::sep(),
            it(Tool::Undo, say("Annulla l'ultima", "Undo the last"), "Ctrl Z", Sym::Undo),
            it(Tool::Apply, say("Applica le modifiche", "Apply the changes"), "Ctrl Invio", Sym::Check),
            MenuItem::sep(),
            MenuItem::new(say("Pool Kintsugi", "Kintsugi pool"), "", M_TOOL).on(pool),
            MenuItem::new(say("Barra laterale", "Sidebar"), "F9", M_SIDE).on(if self.wide { self.lato } else { self.list }),
        ];
        alloc::vec![("Dischi", v)]
    }
    fn head(&self) -> Vec<MenuItem> {
        match self.m.as_ref().map(|m| m.pending()).filter(|&n| n > 0) {
            Some(n) => alloc::vec![MenuItem::new(&format!("{} ({n})", say("Applica", "Apply")), "Ctrl Invio", M_TOOL + 8).sym(Sym::Check)],
            None => Vec::new(),
        }
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        if id == TOGLI {
            return self.m.iter_mut().for_each(|m| m.status = None);
        }
        if id == M_SIDE {
            return self.toggle_side();
        }
        if let Some(t) = id.checked_sub(M_TOOL).and_then(|i| Tool::ALL.get(i as usize)) {
            if *t == Tool::Pool {
                if self.m.as_ref().is_some_and(|m| m.mode == Mode::Disks) {
                    self.pick_pool();
                } else {
                    self.pick_disk(self.m.as_ref().map_or(0, |m| m.disk));
                }
            } else {
                self.send(Action::Tool(*t));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La mappa riempie la larghezza senza buchi né sbordi, a ogni larghezza e con ogni disco.
    #[test]
    fn la_mappa_riempie_la_larghezza() {
        for d in haiku_disks::demo::disks() {
            let v = d.preview();
            let rows = haiku_disks::app::rows(&v);
            for w in [120, 276, 600, 1000] {
                let seg = segments(&v, &rows, w);
                assert_eq!(seg.len(), rows.len());
                let mut x = 0;
                for &(sx, sw) in &seg {
                    assert!(sx == x && sw >= 1, "{w}: {seg:?}");
                    x += sw;
                }
                assert!(rows.is_empty() || x == w, "{w}: {seg:?}");
            }
        }
    }
}
