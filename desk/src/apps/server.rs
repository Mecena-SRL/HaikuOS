//! Server, come il Pannello di controllo di Synology e Cockpit con le Impostazioni di GNOME: i
//! servizi da accendere (SFTP e WebDAV con la porta), le condivisioni, gli utenti e che cosa c'è
//! di vero sulla macchina (indirizzi, memoria, da quanto è accesa). La logica sta nei crate
//! `haiku-server` e `haiku-accounts`; qui solo la vista. Gli utenti sono quelli del sistema: la
//! scrivania li passa con `restore` e li riprende da `Req::ServerSave`.
//!
//! Larga (da 520 punti): la barra dei pannelli a sinistra e la pagina. Stretta (PSP, telefono):
//! l'elenco dei pannelli, poi la pagina con «Indietro». Tutto si fa anche con la tastiera: frecce,
//! Invio, Esc, Tab sui campi.
use super::about::{mem, since};
use super::mini::Hits;
use crate::app::*;
use crate::fs::{date_str, human_size, Fs};
use crate::geom::*;
use crate::gruppo::{self, Fine, Riga};
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::lato::{El, Lato, Segno, Voce};
use crate::ui::{self, TextField};
use crate::{net, sysinfo};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};
use haiku_server::services::{self, Cat, SvcError, Who};
use haiku_server::shares::{Access, ShareError};
use haiku_server::users::Error;
use haiku_server::{Accounts, Registry, Shares, Uid};

/// Pannelli: 0 panoramica, 1 condivisioni, 2..=7 categorie di servizi, 8 utenti.
const PANES: usize = 9;
/// Aree: i pannelli, gli interruttori dei servizi, gli utenti, i pulsanti, i campi.
const PANE: u16 = 10; // 10..=18
const SVC: u16 = 100; // 100..=199
const USR: u16 = 200; // 200..=299
const ADD: u16 = 3;
const ADMIN: u16 = 4;
const OFF: u16 = 5;
const DEL: u16 = 6;
const NEWPW: u16 = 9;
const GUEST: u16 = 20;
const SH_DEL: u16 = 21;
const SH_ADD: u16 = 22;
const SH_DISK: u16 = 23;
const F_BASE: u16 = 30; // 30..=35: nome utente, password, nome condivisione, percorso, porta, file cancellato
const PORT_SET: u16 = 41;
const PORT_DEF: u16 = 42;
const WARN: u16 = 43;
const BACK: u16 = 44;
const HN_OK: u16 = 45;
const HN_NO: u16 = 46;
const ONLY: u16 = 1200; // 1200..=1299: utente da aggiungere o togliere da «chi può usare»
const HN_RM: u16 = 1100; // 1100..=1119: NAS abbinato da togliere
pub const DIR: u16 = 1300; // 1300..=1399: cartella della condivisione
pub const RIS: u16 = 1400;
/// Meno e più del limite di spazio: della cartella (1401, 1402) e dell'utente (1403, 1404).
pub const SPAZIO: u16 = 1401;
pub const SPAZIO_U: u16 = 1403;
pub const DACC: u16 = 1410; // 1410..=1599: utente * 3 + livello nella cartella
const ACC: u16 = 300; // 300..=599: utente * 3 + livello
const SHR: u16 = 600; // 600..=999
const PICK: u16 = 1000; // 1000..=1099: il servizio di cui si vede la scheda
/// Voci di menu e verbi: fuori da 1-52 e 900-999, che sono del sistema.
const M_GO: u16 = 1600; // 1600..=1608
const M_SIDE: u16 = 1609;
const M_NEWU: u16 = 1620;
const M_NEWS: u16 = 1621;
const M_ADDR: u16 = 1622;
/// Il sistema toglie la barra laterale sotto questa larghezza (`Desk::draw_window`).
const WIDE: i32 = crate::stile::LATO_MIN;
const SAID: u32 = 2200;
const COLORS: [u32; 6] = [0x3F5FA8, 0x30B0C7, 0xD9813B, 0x8A6BB8, 0x5E9B62, 0xC8553D];

const NAMES: [&str; PANES] = ["Panoramica", "Condivisioni", "Condivisione file", "Rete", "Backup e dischi", "Media center", "Cloud personale", "Accesso remoto", "Utenti e gruppi"];
const SYMS: [Sym; PANES] = [Sym::Home, Sym::Share, Sym::Folder, Sym::Wifi, Sym::Disk, Sym::Film, Sym::Share, Sym::Display, Sym::User];
const TILE: [u32; PANES] = [0x7A7F8C, 0x5E9B62, 0x3F5FA8, 0x30B0C7, 0xD9813B, 0xC8553D, 0x8A6BB8, 0x5E9B62, 0x4B4E9A];

/// Chi può usare una cartella riservata; `None` = chi può usare la condivisione.
pub type Riservata = Option<Vec<(Uid, Access)>>;

/// Le regole di accesso delle cartelle, che stanno nel file system.
pub struct Regole {
    /// Le cartelle dentro un percorso, con chi può usarle.
    pub cartelle: fn(&str) -> Vec<(String, Riservata)>,
    pub cambia: fn(&str, Riservata) -> bool,
    /// Byte occupati e limite (0: nessuno) di una cartella, o di un utente nel disco che la contiene.
    pub spazio: fn(&str, Option<Uid>) -> (u64, u64),
    pub limita: fn(&str, Option<Uid>, u64) -> bool,
    /// Comincia a cercare i file cancellati sotto un percorso che le copie automatiche hanno ancora, con quel testo
    /// nel nome. Dà il numero della ricerca.
    pub cerca: fn(&str, &str) -> Option<u64>,
    /// I prossimi trovati, una copia alla volta; `None` quando sono finiti o è partita un'altra ricerca.
    pub cancellati: fn(u64) -> Option<Vec<Cancellato>>,
    /// Rimette al suo posto quello con questo percorso, com'era in quella copia. Dà quanti file, o perché no.
    pub rimetti: fn(&str, u64) -> Result<u32, &'static str>,
}

/// Un file (o una cartella) cancellato, ritrovato in una copia automatica.
#[derive(Clone)]
pub struct Cancellato {
    /// Dentro la condivisione, senza `/` davanti.
    pub nome: String,
    pub cartella: bool,
    /// L'ultima modifica (minuti dal 1/1/2026) e i byte.
    pub quando: u32,
    pub byte: u64,
    pub copia: u64,
    /// Lo stesso file in due posti (spostato, poi cancellato) ha lo stesso numero.
    pub file: (u64, u64),
}

/// Quanti cancellati si mostrano: per gli altri si scrive più nome.
pub const MOSTRATI: usize = 20;
/// «Cerca» fra i cancellati, e «Rimetti» della prima riga.
pub const CERCA_C: u16 = 1700;
pub const RIMETTI: u16 = 1701; // 1701..=1720

/// I limiti da scegliere: nessuno, poi in GB.
const SPAZI: [u64; 12] = [0, 1, 5, 10, 25, 50, 100, 250, 500, 1000, 2000, 5000];
const GB: u64 = 1_000_000_000;

static REGOLE: AtomicPtr<Regole> = AtomicPtr::new(core::ptr::null_mut());

pub fn set_regole(r: &'static Regole) {
    REGOLE.store(r as *const Regole as *mut Regole, Ordering::Relaxed);
}

fn regole() -> Option<&'static Regole> {
    // SAFETY: il puntatore arriva solo da `set_regole`, che vi mette un riferimento `'static`.
    unsafe { REGOLE.load(Ordering::Relaxed).as_ref() }
}

pub struct Server {
    pub acc: Accounts,
    pub reg: Registry,
    /// Chi sta usando il pannello (amministratore).
    pub actor: Uid,
    pane: usize,
    /// Finestra stretta: si vede l'elenco dei pannelli invece di un pannello.
    list: bool,
    wide: bool,
    /// La barra laterale chiusa dal suo tasto (foglio largo).
    chiusa: bool,
    lato: Lato,
    sel: Option<Uid>,
    /// Il servizio di cui si vede la scheda (indice in `CATALOG`).
    svc: Option<usize>,
    /// Il campo in cui si scrive: 0 nome, 1 password, 2 nome condivisione, 3 percorso, 4 porta, 5 file cancellato.
    focus: Option<u8>,
    /// Il fuoco della tastiera tra gli elementi della pagina (frecce e Invio).
    kb: Option<usize>,
    /// Quanti elementi dell'ultimo disegno stanno nella barra laterale (non nella pagina).
    side: usize,
    pub fields: [TextField; 6],
    /// I cancellati trovati; `None` se non si è ancora cercato.
    trovati: Option<Vec<Cancellato>>,
    /// La ricerca in corso.
    ricerca: Option<u64>,
    pub shares: Shares,
    share_sel: Option<String>,
    /// Le cartelle della condivisione scelta e quella aperta.
    dirs: Vec<(String, Riservata)>,
    dir_sel: Option<usize>,
    new_disk: bool,
    /// Il pulsante che aspetta una seconda pressione (Elimina, Rimuovi condivisione).
    confirm: Option<u16>,
    pub note: String,
    said: Option<u32>,
    scroll: i32,
    total: i32,
    view: Rect,
    /// La memoria della macchina e gli indirizzi di rete (si rileggono ogni due secondi).
    ram: String,
    nets: Vec<(String, String)>,
    nets_t: u32,
    salts: u32,
    /// Sale casuale del kernel (aggiornato a ogni clic) e ultimo testo salvato.
    base_salt: [u8; 16],
    saved: String,
    touched: bool,
    hits: Hits,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Server {
        // Primo avvio: amministratore senza password, da proteggere subito dal pannello.
        let acc = Accounts::first_boot();
        let actor = acc.first_admin();
        Server {
            acc,
            reg: Registry::default(),
            actor,
            pane: 0,
            list: true,
            chiusa: false,
            wide: true,
            lato: Lato::default(),
            sel: Some(actor),
            svc: None,
            focus: None,
            kb: None,
            side: 0,
            fields: Default::default(),
            trovati: None,
            ricerca: None,
            shares: Shares::default(),
            share_sel: None,
            dirs: Vec::new(),
            dir_sel: None,
            new_disk: false,
            confirm: None,
            note: String::new(),
            said: None,
            scroll: 0,
            total: 0,
            view: Rect::new(0, 0, 0, 0),
            ram: sysinfo::get().map(|h| mem(h.ram_mb)).unwrap_or_default(),
            nets: Vec::new(),
            nets_t: 0,
            salts: 0,
            base_salt: [0; 16],
            saved: String::new(),
            touched: false,
            hits: Hits::default(),
        }
    }

    /// Mostra un pannello (per le anteprime): con `demo` aggiunge utenti di prova.
    pub fn show(&mut self, pane: usize, demo: bool) {
        self.go_pane(pane);
        if pane == 1 {
            let _ = self.acc.add_user_with("mamma", "x", &[1; 16], false, 1);
            let adm = self.actor;
            let _ = self.shares.add(&self.acc, adm, "Foto di famiglia", "/dischi/dati/foto", false);
            let _ = self.shares.add(&self.acc, adm, "Disco Film", "/dischi/media", true);
            let m = self.acc.by_name("mamma").map(|u| u.uid).unwrap_or(0);
            let _ = self.shares.set_access(&self.acc, adm, "Foto di famiglia", Who::User(m), Access::Read);
            self.pick_share(Some("Foto di famiglia".into()));
        } else if demo {
            let _ = self.acc.add_user_with("mamma", "x", &[1; 16], false, 1);
            let _ = self.acc.add_user_with("ospite", "x", &[2; 16], false, 1);
        } else {
            let adm = self.actor;
            for id in ["firewall", "vpn"] {
                let _ = self.reg.set_enabled(&self.acc, adm, id, true);
            }
        }
    }

    /// Il pannello aperto (0 panoramica … 8 utenti) e se si vede l'elenco dei pannelli (finestra stretta).
    pub fn pane(&self) -> usize {
        self.pane
    }
    pub fn listing(&self) -> bool {
        self.list
    }

    /// Apre la scheda di un servizio (anteprime e prove): il pannello della sua categoria.
    pub fn pick(&mut self, id: &str) {
        if let Some(i) = services::CATALOG.iter().position(|c| c.id == id) {
            let pane = 2 + Cat::ALL.iter().position(|c| *c == services::CATALOG[i].cat).unwrap_or(0);
            self.go_pane(pane);
            self.pick_service(i);
        }
    }

    /// Sale unico: i byte casuali del kernel più un contatore, così due utenti creati di fila
    /// non hanno mai lo stesso sale.
    fn salt(&mut self, now: u32) -> [u8; 16] {
        self.salts = self.salts.wrapping_add(1);
        let mut s = self.base_salt;
        for (i, b) in s.iter_mut().enumerate() {
            *b ^= (now.wrapping_mul(2654435761).rotate_left(i as u32 * 5) ^ self.salts.wrapping_mul(40503 + i as u32)) as u8;
        }
        s
    }

    /// Tutto lo stato da salvare: utenti, condivisioni, servizi (hash, mai password in chiaro).
    pub fn export(&self) -> String {
        format!("[utenti]\n{}[condivisioni]\n{}[servizi]\n{}", self.acc.encode(), self.shares.encode(), self.reg.encode())
    }

    /// Ricarica lo stato salvato. Se è illeggibile resta quello attuale.
    pub fn import(&mut self, text: &str) -> bool {
        let part = |name: &str| -> Option<&str> {
            let start = text.find(name)? + name.len();
            let rest = &text[start..];
            if rest.starts_with('[') {
                return Some("");
            }
            Some(rest.find("\n[").map_or(rest, |i| &rest[..i + 1]))
        };
        // Utenti obbligatori; condivisioni e servizi mancanti restano come sono.
        let Some(u) = part("[utenti]\n") else { return false };
        let s = part("[condivisioni]\n").map(Shares::decode).transpose();
        let v = part("[servizi]\n").map(Registry::decode).transpose();
        let (Ok(acc), Ok(shares), Ok(reg)) = (Accounts::decode(u), s, v) else { return false };
        let Some(admin) = acc.users().iter().find(|x| x.admin && !x.disabled).map(|x| x.uid) else { return false };
        self.acc = acc;
        if let Some(s) = shares {
            self.shares = s;
        }
        if let Some(r) = reg {
            self.reg = r;
        }
        self.actor = admin;
        self.sel = Some(admin);
        self.saved = String::from(text);
        true
    }

    fn done(&mut self, r: Result<(), Error>, ok: &str) {
        self.note = match r {
            Ok(()) => ok.into(),
            Err(Error::BadName) => "Nome non valido: solo lettere minuscole, cifre, - e _".into(),
            Err(Error::Exists) => "Esiste già".into(),
            Err(Error::LastAdmin) => "Deve restare almeno un amministratore attivo".into(),
            Err(_) => "Non riuscito".into(),
        };
    }

    pub fn add_user(&mut self, now: u32) {
        let salt = self.salt(now);
        let (n, pw) = (self.fields[0].text.clone(), self.fields[1].text.clone());
        let r = self.acc.add_user(&n, &pw, &salt, false).map(|u| self.sel = Some(u));
        if r.is_ok() {
            self.fields[0].set("");
            self.fields[1].set("");
        }
        self.done(r, "Utente creato");
    }

    pub fn add_share(&mut self) {
        let (n, p) = (self.fields[2].text.clone(), self.fields[3].text.clone());
        self.note = match self.shares.add(&self.acc, self.actor, &n, &p, self.new_disk) {
            Ok(()) => {
                self.pick_share(Some(n.trim().into()));
                self.fields[2].set("");
                self.fields[3].set("");
                "Condivisione creata (privata: aggiungi chi può usarla)".into()
            }
            Err(ShareError::BadName) => "Nome non valido: niente / : , | =".into(),
            Err(ShareError::BadPath) => "Percorso non valido: deve iniziare con /".into(),
            Err(ShareError::Exists) => "Esiste già una condivisione con questo nome".into(),
            Err(_) => "Non riuscito".into(),
        };
    }

    /// Dove sta un elemento nell'ultimo disegno, se si vede tutto (prove).
    pub fn hit(&self, id: u16) -> Option<Rect> {
        self.hits.0.iter().find(|(r, h)| *h == id && r.y >= self.view.y && r.b() <= self.view.b()).map(|x| x.0)
    }

    fn pick_share(&mut self, name: Option<String>) {
        self.share_sel = name;
        self.dir_sel = None;
        (self.trovati, self.ricerca) = (None, None);
        self.fields[5] = TextField::default();
        self.read_dirs();
    }

    fn cerca_cancellati(&mut self) {
        let sh = self.share_sel.as_ref().and_then(|n| self.shares.get(n));
        self.ricerca = sh.zip(regole()).and_then(|(s, r)| (r.cerca)(&s.path, self.fields[5].text.trim()));
        self.trovati = Some(Vec::new());
    }

    fn rimetti(&mut self, i: usize) {
        let sh = self.share_sel.as_ref().and_then(|n| self.shares.get(n));
        let (Some(r), Some(s), Some(c)) = (regole(), sh, self.trovati.as_ref().and_then(|v| v.get(i))) else { return };
        self.note = match (r.rimetti)(&format!("{}/{}", s.path.trim_end_matches('/'), c.nome), c.copia) {
            Ok(1) => "Rimesso al suo posto".into(),
            Ok(n) => format!("{} {n} {}", say("Rimessi", "Put back"), say("file", "files")),
            Err(e) => e.into(),
        };
        self.cerca_cancellati();
        self.read_dirs();
    }

    fn amministra(&self) -> bool {
        self.acc.user(self.actor).is_some_and(|u| u.admin && !u.disabled)
    }

    /// Apre una cartella della condivisione scelta (anteprime).
    pub fn apri_cartella(&mut self, i: usize) {
        self.dir_sel = Some(i);
    }

    /// Rilegge le cartelle della condivisione scelta.
    fn read_dirs(&mut self) {
        let sh = self.share_sel.as_ref().and_then(|n| self.shares.get(n));
        self.dirs = sh.zip(regole()).map_or(Vec::new(), |(s, r)| (r.cartelle)(&s.path));
        self.dirs.truncate(100);
    }

    fn set_dir(&mut self, who: Riservata) {
        let sh = self.share_sel.as_ref().and_then(|n| self.shares.get(n));
        let (Some(r), Some(s), Some(d)) = (regole(), sh, self.dir_sel.and_then(|i| self.dirs.get(i))) else { return };
        if !self.amministra() {
            self.note = "Serve un amministratore".into();
            return;
        }
        let ok = (r.cambia)(&format!("{}/{}", s.path.trim_end_matches('/'), d.0), who);
        self.note = if ok { "Accesso alla cartella cambiato" } else { "Non riuscito" }.into();
        let name = d.0.clone();
        self.read_dirs();
        self.dir_sel = self.dirs.iter().position(|d| d.0 == name);
    }

    /// Il percorso di cui si mostra il limite: la cartella scelta, o per un utente la prima condivisione di
    /// ogni volume.
    fn dove_spazio(&self, uid: Option<Uid>) -> Vec<String> {
        if uid.is_none() {
            let sh = self.share_sel.as_ref().and_then(|n| self.shares.get(n));
            return sh.zip(self.dir_sel.and_then(|i| self.dirs.get(i))).map(|(s, d)| format!("{}/{}", s.path.trim_end_matches('/'), d.0)).into_iter().collect();
        }
        let volume = |p: &str| p.strip_prefix("/volumi/").map_or(String::new(), |r| r.split('/').next().unwrap_or("").into());
        let mut v: Vec<(String, String)> = Vec::new();
        for s in self.shares.list() {
            if !v.iter().any(|x| x.0 == volume(&s.path)) {
                v.push((volume(&s.path), s.path.clone()));
            }
        }
        v.into_iter().map(|x| x.1).collect()
    }

    /// Occupati (il volume più pieno) e limite.
    fn spazio(&self, uid: Option<Uid>) -> (u64, u64) {
        let Some(r) = regole() else { return (0, 0) };
        self.dove_spazio(uid).iter().map(|p| (r.spazio)(p, uid)).fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)))
    }

    fn cambia_spazio(&mut self, uid: Option<Uid>, piu: bool) {
        let Some(r) = regole() else { return };
        if !self.amministra() {
            self.note = "Serve un amministratore".into();
            return;
        }
        let max = self.spazio(uid).1;
        // Da «nessuno» si sale al più piccolo; dal più piccolo si torna a «nessuno».
        let new = if piu { SPAZI.iter().find(|g| **g * GB > max).copied() } else { SPAZI.iter().rev().find(|g| **g * GB < max).copied() };
        let Some(new) = new.map(|g| g * GB) else { return };
        let ok = self.dove_spazio(uid).iter().fold(true, |ok, p| (r.limita)(p, uid, new) && ok);
        self.note = if ok { "Limite di spazio cambiato" } else { "Non riuscito" }.into();
    }

    /// La riga del limite di spazio, con meno e più. Dà il fondo.
    fn riga_spazio(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, y: i32, uid: Option<Uid>, base: u16) -> i32 {
        let th = *cx.th;
        let (usati, max) = self.spazio(uid);
        let testo = if max == 0 { String::from(tr("Nessun limite")) } else { format!("{} {} {}", human_size(usati), say("di", "of"), human_size(max)) };
        let v = [Riga::new("Spazio al massimo", testo).fine(Fine::Posto(64))];
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        let c = zone[0].1;
        for (k, segno) in ["−", "+"].iter().enumerate() {
            let b = Rect::new(c.r() - 64 + k as i32 * 34, c.cy() - 14, 30, 28);
            ui::tasto(p, b, segno, ui::Peso::Normale, false, &th);
            self.hits.area(b, base + k as u16);
        }
        sotto
    }

    fn set_dir_level(&mut self, idx: usize, level: usize) {
        let Some(uid) = self.acc.users().get(idx).map(|u| u.uid) else { return };
        let Some(mut v) = self.dir_sel.and_then(|i| self.dirs.get(i)).and_then(|d| d.1.clone()) else { return };
        v.retain(|x| x.0 != uid);
        v.push((uid, [Access::None, Access::Read, Access::ReadWrite][level]));
        self.set_dir(Some(v));
    }

    /// Cicla l'accesso di un utente sulla condivisione scelta: dato il livello cliccato.
    fn set_level(&mut self, idx: usize, level: usize) {
        let (Some(name), Some(uid)) = (self.share_sel.clone(), self.acc.users().get(idx).map(|u| u.uid)) else { return };
        let r = match level {
            0 => self.shares.set_access(&self.acc, self.actor, &name, Who::User(uid), Access::None),
            1 => self.shares.set_access(&self.acc, self.actor, &name, Who::User(uid), Access::Read),
            _ => self.shares.set_access(&self.acc, self.actor, &name, Who::User(uid), Access::ReadWrite),
        };
        if r.is_err() {
            self.note = "Non riuscito".into();
        }
    }

    pub fn toggle_service(&mut self, i: usize) {
        let Some(s) = services::CATALOG.get(i) else { return };
        let on = !self.reg.is_on(s.id);
        self.note = match self.reg.set_enabled(&self.acc, self.actor, s.id, on) {
            Ok(()) if on => format!("{} {}", s.name, say("acceso", "on")),
            Ok(()) => format!("{} {}", s.name, say("spento", "off")),
            Err(SvcError::NotReady) => format!("{}: {}", s.name, say("non ancora disponibile", "not available yet")),
            Err(SvcError::PortBusy) => "Porta già usata da un altro servizio".into(),
            Err(SvcError::Denied) => "Serve un amministratore".into(),
            Err(_) => "Non riuscito".into(),
        };
    }

    /// La scheda di un servizio: la porta che si cambia e chi lo può usare.
    fn pick_service(&mut self, i: usize) {
        self.svc = Some(i);
        let port = self.reg.port(services::CATALOG[i].id);
        self.fields[4].set(&port.to_string());
        self.focus = None;
    }

    /// Utenti, poi gruppi: chi si può scegliere in «chi può usare».
    fn who_list(&self) -> Vec<(String, Who)> {
        let u = self.acc.users().iter().map(|u| (u.name.clone(), Who::User(u.uid)));
        let g = self.acc.groups().iter().map(|g| (format!("{} ({})", g.name, tr("gruppo")), Who::Group(g.gid)));
        u.chain(g).collect()
    }

    /// Aggiunge o toglie un utente o gruppo da «chi può usare» il servizio della scheda (vuoto = tutti).
    fn toggle_only(&mut self, k: usize) {
        let Some(i) = self.svc else { return };
        let Some(w) = self.who_list().get(k).map(|x| x.1) else { return };
        let id = services::CATALOG[i].id;
        let mut only = self.reg.only(id).to_vec();
        match only.iter().position(|x| *x == w) {
            Some(j) => {
                only.remove(j);
            }
            None => only.push(w),
        }
        if self.reg.set_only(&self.acc, self.actor, id, only).is_err() {
            self.note = "Serve un amministratore".into();
        }
    }

    /// Cambia la porta del servizio di cui si vede la scheda.
    pub fn set_port(&mut self) {
        let Some(s) = self.svc.and_then(|i| services::CATALOG.get(i)) else { return };
        let Ok(port) = self.fields[4].text.trim().parse::<u16>() else {
            self.note = "Porta non valida: da 1 a 65535".into();
            return;
        };
        self.note = match self.reg.set_port(&self.acc, self.actor, s.id, port) {
            Ok(()) => "Porta cambiata".into(),
            Err(SvcError::BadPort) => "Porta non valida: da 1 a 65535".into(),
            Err(SvcError::PortBusy) => "Porta già usata da un altro servizio".into(),
            Err(SvcError::Denied) => "Serve un amministratore".into(),
            Err(_) => "Non riuscito".into(),
        };
        let now = self.reg.port(s.id);
        self.fields[4].set(&now.to_string());
    }

    /// La porta di partenza del servizio.
    fn default_port(&mut self) {
        if let Some(s) = self.svc.and_then(|i| services::CATALOG.get(i)) {
            self.fields[4].set(&s.port.to_string());
            self.set_port();
        }
    }

    fn user_action(&mut self, id: u16) {
        let Some(u) = self.sel.and_then(|u| self.acc.user(u)).map(|u| (u.uid, u.admin, u.disabled)) else { return };
        let r = match id {
            ADMIN => self.acc.set_admin(u.0, !u.1),
            NEWPW => {
                let salt = self.salt(self.salts.wrapping_mul(7919));
                let pw = self.fields[1].text.clone();
                let r = self.acc.set_password(u.0, &pw, &salt);
                self.fields[1].set("");
                r
            }
            OFF => self.acc.set_disabled(u.0, !u.2),
            _ => {
                let r = self.acc.remove_user(u.0);
                // Il suo limite se ne va con lui: il numero potrebbe toccare a un altro.
                if let (Ok(_), Some(g)) = (&r, regole()) {
                    self.sel = None;
                    for d in self.dove_spazio(Some(u.0)) {
                        if (g.spazio)(&d, Some(u.0)).1 > 0 {
                            (g.limita)(&d, Some(u.0), 0);
                        }
                    }
                }
                r.map(|_| self.sel = None)
            }
        };
        self.done(r, "Fatto");
    }

    // ------------------------------------------------------------------ navigazione

    fn go_pane(&mut self, i: usize) {
        self.pane = i.min(PANES - 1);
        self.list = false;
        self.scroll = 0;
        self.kb = None;
        self.focus = None;
        self.confirm = None;
        self.svc = None;
    }

    fn back(&mut self) {
        self.list = true;
        self.scroll = 0;
        // L'elenco riparte dal pannello da cui si torna.
        self.kb = Some(self.pane);
        self.focus = None;
        self.confirm = None;
    }

    /// Un clic o Invio su un elemento della pagina.
    fn act(&mut self, cx: &mut Ctx, id: u16) {
        if !matches!(id, DEL | SH_DEL) {
            self.confirm = None;
        }
        match id {
            c @ 10..=18 => self.go_pane((c - PANE) as usize),
            ADD => self.add_user(cx.now_ms),
            a @ (ADMIN | OFF | NEWPW) => self.user_action(a),
            DEL | SH_DEL if self.confirm != Some(id) => {
                self.confirm = Some(id);
                self.note = "Premi di nuovo per confermare: non si può disfare".into();
            }
            DEL => {
                self.confirm = None;
                self.user_action(DEL);
            }
            SH_DEL => {
                self.confirm = None;
                if let Some(n) = self.share_sel.take() {
                    let r = self.shares.remove(&self.acc, self.actor, &n);
                    self.note = if r.is_ok() { "Condivisione rimossa".into() } else { "Non riuscito".into() };
                }
            }
            f @ 30..=35 => self.focus = Some((f - F_BASE) as u8),
            SH_ADD => self.add_share(),
            SH_DISK => self.new_disk = !self.new_disk,
            GUEST => {
                if let Some(n) = self.share_sel.clone() {
                    let on = self.shares.get(&n).is_some_and(|s| s.guest);
                    let _ = self.shares.set_guest(&self.acc, self.actor, &n, !on);
                }
            }
            a @ 300..=599 => self.set_level(((a - ACC) / 3) as usize, ((a - ACC) % 3) as usize),
            h @ 600..=999 => self.pick_share(self.shares.list().get((h - SHR) as usize).map(|s| s.name.clone())),
            c @ 1300..=1399 => {
                let c = (c - DIR) as usize;
                self.dir_sel = (self.dir_sel != Some(c)).then_some(c);
            }
            RIS => {
                let was = self.dir_sel.and_then(|i| self.dirs.get(i)).is_some_and(|d| d.1.is_some());
                self.set_dir(if was { None } else { Some(vec![(self.actor, Access::ReadWrite)]) });
            }
            s @ 1401..=1402 => self.cambia_spazio(None, s == SPAZIO + 1),
            s @ 1403..=1404 if self.sel.is_some() => self.cambia_spazio(self.sel, s == SPAZIO_U + 1),
            a @ 1410..=1599 => self.set_dir_level(((a - DACC) / 3) as usize, ((a - DACC) % 3) as usize),
            s @ 100..=199 => self.toggle_service((s - SVC) as usize),
            u @ 200..=299 => self.sel = Some(1000 + (u - USR) as u32),
            s @ 1000..=1099 => self.pick_service((s - PICK) as usize),
            o @ 1200..=1299 => self.toggle_only((o - ONLY) as usize),
            CERCA_C => self.cerca_cancellati(),
            r @ 1701..=1720 => self.rimetti((r - RIMETTI) as usize),
            BACK => self.back(),
            HN_OK => {
                if let Some(n) = net::hnet() {
                    let ok = (n.pending)().is_some_and(|(_, c)| (n.approve)(c));
                    self.note = if ok { "NAS abbinato".into() } else { "Non riuscito".into() };
                }
            }
            HN_NO => {
                if let Some(n) = net::hnet() {
                    (n.reject)();
                }
            }
            r @ 1100..=1119 => {
                if let Some(n) = net::hnet() {
                    if let Some(name) = (n.peers)().get((r - HN_RM) as usize) {
                        self.note = if (n.remove)(name) { "NAS tolto dall'elenco".into() } else { "Non riuscito".into() };
                    }
                }
            }
            PORT_SET => self.set_port(),
            PORT_DEF => self.default_port(),
            WARN => {
                self.go_pane(8);
                self.focus = Some(1);
            }
            _ => {}
        }
    }

    /// Un tasto mentre si scrive in un campo.
    fn type_key(&mut self, cx: &mut Ctx, f: u8, k: Key, m: Mods) -> bool {
        let (lo, hi) = match self.pane {
            1 => (2, 4),
            8 => (0, 2),
            _ => (4, 5),
        };
        match k {
            Key::Enter if f == 5 => self.cerca_cancellati(),
            Key::Tab => self.focus = Some(if f + 1 >= hi { lo } else { f + 1 }),
            Key::Enter if self.pane == 1 => self.add_share(),
            Key::Enter if self.pane == 8 => self.add_user(cx.now_ms),
            Key::Enter => self.set_port(),
            Key::Esc | Key::Up | Key::Down => self.focus = None,
            // La porta: solo cifre, al più cinque.
            Key::Char(c) if f == 4 && (!c.is_ascii_digit() || self.fields[4].text.len() >= 5) => {}
            _ => return self.fields[f as usize].key(k, m),
        }
        true
    }
}

/// I servizi che il kernel segue davvero (`nasd`: accensione e porta; hotspot e DHCP solo accensione).
/// Tutti i «pronti» sono collegati.
fn live(id: &str) -> bool {
    matches!(id, "sftp" | "webdav" | "haikunet" | "hotspot" | "dhcp" | "firewall" | "vpn")
}

/// I servizi che dopo l'accesso controllano «chi può usare» (WebDAV e SFTP).
fn enforced(id: &str) -> bool {
    matches!(id, "sftp" | "webdav")
}

fn button(p: &mut Painter, th: &Theme, h: &mut Hits, r: Rect, label: &str, primary: bool, id: u16) {
    h.button(p, th, r, label, primary, id);
}

/// Campo di testo: il segnaposto, il cursore, i puntini per le password.
fn field(p: &mut Painter, th: &Theme, h: &mut Hits, r: Rect, f: &TextField, hint: &str, active: bool, mask: bool, id: u16) {
    f.campo(p, r, hint, mask, active, th);
    h.area(r, id);
}

/// Il testo a capo in `w` punti (già tradotto: si disegna con `text_raw`).
fn wrap(p: &mut Painter, w: i32, size: i32, s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let t = if line.is_empty() { String::from(word) } else { format!("{line} {word}") };
        if !line.is_empty() && p.width_raw(size, &t, Face::Ui, Weight::Regular) > w {
            out.push(core::mem::take(&mut line));
            line = String::from(word);
        } else {
            line = t;
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// Il testo al centro di un riquadro vuoto, a capo.
fn empty(p: &mut Painter, th: &Theme, g: Rect, msg: &str) {
    let lines = wrap(p, g.w - 28, th.fs, tr(msg));
    let lh = th.fs * 5 / 4;
    let top = g.cy() - lines.len() as i32 * lh / 2;
    for (k, l) in lines.iter().enumerate() {
        let w = p.width_raw(th.fs, l, Face::Ui, Weight::Regular);
        p.text_raw(g.cx() - w / 2, top + k as i32 * lh, th.fs, l, th.text2, Face::Ui, Weight::Regular);
    }
}

fn initial(s: &str) -> char {
    s.chars().next().map_or('?', |c| c.to_ascii_uppercase())
}

impl Server {
    /// La barra dei pannelli (finestra larga) o l'elenco dei pannelli (stretta).
    fn who_am_i(&self, cx: &mut Ctx, p: &mut Painter, x: i32, y: i32) {
        let th = *cx.th;
        let me = self.acc.user(self.actor).map(|u| u.name.clone()).unwrap_or_default();
        p.circle(x + 16, y + 18, 16, rgb(COLORS[0]));
        p.text_center(Rect::new(x, y + 2, 32, 32), th.fs, initial(&me).encode_utf8(&mut [0; 4]), rgb(0xFFFFFF), Weight::Bold);
        p.text(x + 40, y + 6, th.fs, &me, th.text);
        p.text(x + 40, y + 8 + th.fs, th.fs_small, "Amministratore", th.text2);
    }

    /// L'elenco dei pannelli si vede: a fianco, o da solo nel foglio stretto.
    fn barra_su(&self) -> bool {
        if self.wide { !self.chiusa } else { self.list }
    }

    /// Barra laterale di sistema (isola): chi sono, poi i pannelli con la tessera tonda, concentrica
    /// alla riga.
    fn draw_side(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let l = self.lato.isola(p, r, &th);
        let oc = p.clip_to(l);
        self.who_am_i(cx, p, l.x + 10, l.y + 8);
        p.restore(oc);
        let mut els = Vec::new();
        for i in 0..PANES {
            if i == 8 {
                els.push(El::Filo);
            }
            let v = Voce::new(PANE + i as u16, Segno::Tessera(SYMS[i], rgb(TILE[i])), NAMES[i], self.pane == i);
            els.push(El::Voce(v.punto(self.has_on(i).then_some(th.green))));
        }
        self.lato.righe(cx, p, l.y + 58, &els);
    }

    /// Nel pannello c'è un servizio acceso.
    fn has_on(&self, pane: usize) -> bool {
        (2..=7).contains(&pane) && services::CATALOG.iter().any(|s| s.cat == Cat::ALL[pane - 2] && self.reg.is_on(s.id))
    }

    /// Finestra stretta: l'elenco dei pannelli.
    fn draw_list(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        self.who_am_i(cx, p, area.x, y);
        y += 52;
        let v: Vec<Riga> = (0..PANES).map(|i| Riga::new(NAMES[i], "").segno(Segno::Tessera(SYMS[i], rgb(TILE[i]))).punto(self.has_on(i).then_some(th.green)).fine(Fine::Freccia).scelta(false)).collect();
        let (zone, y) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (i, z) in zone.iter().enumerate() {
            self.hits.area(z.0, PANE + i as u16);
        }
        y
    }

    fn draw_page(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        if !self.wide {
            // Finestra stretta: si torna all'elenco dei pannelli (Esc fa lo stesso).
            let b = Rect::new(area.x - 4, y - 6, 120.min(area.w), 30);
            draw_sym(p, cx.icons, Sym::Back, Rect::new(b.x, b.y + 5, 20, 20), th.accent);
            p.text_fit(b.x + 24, b.y + 7, th.fs, "Server", th.accent, b.w - 24, Weight::Regular);
            self.hits.area(b, BACK);
            y += 30;
        }
        p.title_fit(area.x + 2, y, th.fs_title * 115 / 100, NAMES[self.pane], th.text, area.w - 4);
        y += th.fs_title * 3 / 2 + 12;
        match self.pane {
            0 => self.page_overview(cx, p, area, y),
            1 => self.page_shares(cx, p, area, y),
            2..=7 => self.page_services(cx, p, area, y),
            _ => self.page_users(cx, p, area, y),
        }
    }

    fn page_overview(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let on = self.reg.count_on();
        let users = self.acc.users().len();
        let admins = self.acc.users().iter().filter(|u| u.admin).count();
        let stats = [(on, "Servizi accesi", th.green), (users, "Utenti", th.accent), (admins, "Amministratori", rgb(0xD9813B))];
        if area.w >= 360 {
            let cw = (area.w - 24) / 3;
            for (i, (n, l, col)) in stats.iter().enumerate() {
                let c = Rect::new(area.x + i as i32 * (cw + 12), y, cw, 84);
                ui::group(p, c, &th);
                p.rrect(Rect::new(c.x + 14, c.y + 14, 4, 24), 2, *col);
                p.text_ex(c.x + 26, c.y + 8, th.fs_title * 2, &n.to_string(), th.text, Face::Ui, Weight::Bold);
                p.text_fit(c.x + 14, c.b() - th.fs_small * 2 - 4, th.fs_small, l, th.text2, c.w - 20, Weight::Regular);
            }
            y += 84 + 18;
        } else {
            let v: Vec<Riga> = stats.iter().map(|(n, l, c)| Riga::dato(*l, n.to_string()).segno(Segno::Punto(*c))).collect();
            y = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th).1;
        }
        y = gruppo::titolo(p, area.x, y, area.w, "Attivi ora", &th);
        let active: Vec<usize> = (0..services::CATALOG.len()).filter(|&i| self.reg.is_on(services::CATALOG[i].id)).collect();
        if active.is_empty() {
            let g = gruppo::riquadro(p, area.x, y, area.w, 1, 2 * gruppo::alta(&th), &th);
            empty(p, &th, g, "Nessun servizio acceso. Accendili dai pannelli.");
            y += g.h + 18;
        } else {
            let porta = |i: usize| self.reg.port(services::CATALOG[i].id);
            let v: Vec<Riga> = active.iter().map(|&i| (&services::CATALOG[i], porta(i))).map(|(s, n)| {
                let fine = if n != 0 { Fine::Pillole(vec![(format!("{} {n}", say("porta", "port")).into(), th.text2)]) } else { Fine::No };
                Riga::new(s.name, s.about).segno(Segno::Punto(th.green)).fine(fine).scelta(false)
            }).collect();
            let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
            for (z, &i) in zone.iter().zip(&active) {
                self.hits.area(z.0, PANE + 2 + Cat::ALL.iter().position(|c| *c == services::CATALOG[i].cat).unwrap_or(0) as u16);
            }
            y = sotto;
        }
        // Che cosa c'è di vero sulla macchina.
        y = gruppo::titolo(p, area.x, y, area.w, "Questo server", &th);
        let mut rows: Vec<(String, String)> = Vec::new();
        if self.nets.is_empty() {
            rows.push((tr("Indirizzo").into(), tr("Nessuna rete").into()));
        }
        for (n, ip) in &self.nets {
            rows.push((format!("{} · {n}", tr("Indirizzo")), ip.clone()));
        }
        if !self.ram.is_empty() {
            rows.push((tr("Memoria").into(), self.ram.clone()));
        }
        rows.push((tr("In funzione da").into(), since(cx.now_ms)));
        let v: Vec<Riga> = rows.iter().map(|(l, v)| Riga::dato(l, v)).collect();
        y = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th).1;
        if self.acc.users().iter().any(|u| u.admin && !u.has_password()) {
            let v = [Riga::new("L'amministratore non ha password", "Impostala in Utenti e gruppi prima di accendere i servizi.").segno(Segno::Sigla('!', rgb(0xD9813B))).scelta(false)];
            let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
            self.hits.area(zone[0].0, WARN);
            y = sotto;
        }
        y
    }

    /// C'è posto per le pillole a destra delle righe.
    fn wide_enough(&self, area: Rect) -> bool {
        area.w >= 420
    }

    fn page_shares(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let two = !self.wide_enough(area);
        if self.shares.list().is_empty() {
            let g = gruppo::riquadro(p, area.x, y, area.w, 1, 2 * gruppo::alta(&th), &th);
            empty(p, &th, g, "Nessuna condivisione. Creane una qui sotto: un disco o una cartella.");
            y += g.h + 16;
        } else {
            let v: Vec<Riga> = self.shares.list().iter().map(|sh| {
                let people = sh.entries.iter().filter(|e| e.1 != Access::None).count();
                let (txt, col) = if sh.guest { (format!("{people} + {}", say("ospiti", "guests")), rgb(0xD9813B)) } else { (format!("{people} {}", say("con accesso", "with access")), th.text2) };
                let segno = if sh.disk { Segno::Tessera(Sym::Disk, rgb(0xD9813B)) } else { Segno::Tessera(Sym::Folder, rgb(0x3F5FA8)) };
                Riga::new(&sh.name, &sh.path).vera().segno(segno).fine(Fine::Pillole(vec![(txt.into(), col)])).scelta(self.share_sel.as_deref() == Some(sh.name.as_str()))
            }).collect();
            let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
            for (k, z) in zone.iter().enumerate() {
                self.hits.area(z.0, SHR + k as u16);
            }
            y = sotto;
        }
        // Chi può usare la condivisione scelta.
        if let Some(name) = self.share_sel.clone().filter(|n| self.shares.get(n).is_some()) {
            let users: Vec<(String, u32)> = self.acc.users().iter().map(|u| (u.name.clone(), u.uid)).collect();
            y = gruppo::titolo(p, area.x, y, area.w, &format!("{} «{name}»", tr("Chi può usare")), &th);
            let levels: Vec<Option<Access>> = users.iter().map(|u| self.shares.explicit(&name, u.1)).collect();
            y = self.levels(cx, p, area, y, &users, &levels, ACC) + 12;
            let v = [Riga::new("Ospiti senza password", "Sola lettura").fine(Fine::Posto(38))];
            let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
            ui::toggle(p, zone[0].1, self.shares.get(&name).is_some_and(|s| s.guest), &th);
            self.hits.area(zone[0].1, GUEST);
            y = sotto - 6;
            y = self.page_dirs(cx, p, area, y, &users);
            y = self.page_cancellati(cx, p, area, y);
            let label = if self.confirm == Some(SH_DEL) { "Premi di nuovo: rimuovi" } else { "Rimuovi condivisione" };
            let bw = if two { area.w } else { 190 };
            let b = Rect::new(area.r() - bw, y, bw, 28);
            ui::tasto(p, b, label, if self.confirm == Some(SH_DEL) { ui::Peso::Grave } else { ui::Peso::Normale }, false, &th);
            self.hits.area(b, SH_DEL);
            y += 40;
        }
        // Nuova condivisione.
        y = gruppo::titolo(p, area.x, y, area.w, "Nuova condivisione", &th);
        let g = Rect::new(area.x, y, area.w, if two { 130 } else { 96 });
        ui::group(p, g, &th);
        let fw = if two { g.w - 28 } else { (g.w - 28 - 12) / 2 };
        for (k, hint) in [(2u8, "Nome"), (3, "Percorso, es. /dischi/dati")] {
            let fr = if two { Rect::new(g.x + 14, g.y + 14 + (k as i32 - 2) * 36, fw, 30) } else { Rect::new(g.x + 14 + (k as i32 - 2) * (fw + 12), g.y + 14, fw, 30) };
            field(p, &th, &mut self.hits, fr, &self.fields[k as usize], tr(hint), self.focus == Some(k), false, F_BASE + k as u16);
        }
        let by = g.b() - 40;
        let bw = if two { (g.w - 28 - 8) / 2 } else { 150 };
        button(p, &th, &mut self.hits, Rect::new(g.x + 14, by, bw, 28), if self.new_disk { "Disco intero" } else { "Cartella" }, false, SH_DISK);
        button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - bw, by, bw, 28), "Condividi", true, SH_ADD);
        y + g.h + 14
    }

    /// Una riga per utente con Nessuno, Lettura, Scrittura; `base` è il primo tasto. Dà il fondo.
    fn levels(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, y: i32, users: &[(String, u32)], now: &[Option<Access>], base: u16) -> i32 {
        let th = *cx.th;
        let two = !self.wide_enough(area);
        // Dove non sta accanto al nome, la scelta va sotto.
        let h = gruppo::alta(&th);
        let hh = if two { h + 34 } else { h };
        let g = gruppo::riquadro(p, area.x, y, area.w, users.len() as i32, hh, &th);
        for (k, (un, uid)) in users.iter().enumerate() {
            let rr = Rect::new(g.x, g.y + k as i32 * hh, g.w, h);
            let v = Riga::new(un, "").vera().segno(Segno::Sigla(initial(un), rgb(COLORS[(*uid % 6) as usize]))).fine(if two { Fine::No } else { Fine::Posto(270) });
            let c = gruppo::riga(p, cx.icons, rr, &v, &th);
            let q = if two { Rect::new(g.x + gruppo::M, rr.b() - 4, g.w - 2 * gruppo::M, 28) } else { Rect::new(c.x, c.cy() - 14, c.w, 28) };
            let sel = [Access::None, Access::Read, Access::ReadWrite].iter().position(|a| now[k] == Some(*a)).unwrap_or(3);
            for (l, z) in ui::segmenti(p, q, &["Nessuno", "Lettura", "Scrittura"], sel, cx.mouse, &th).into_iter().enumerate() {
                self.hits.area(z, base + (k * 3 + l) as u16);
            }
        }
        g.b()
    }

    /// I file cancellati dalla condivisione che le copie automatiche hanno ancora. I nomi, anche delle cartelle
    /// riservate, li vede solo chi amministra.
    fn page_cancellati(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        if regole().is_none() || !self.amministra() {
            return y;
        }
        let th = *cx.th;
        y = gruppo::titolo(p, area.x, y + 6, area.w, "File cancellati", &th);
        let bw = if self.wide_enough(area) { 150 } else { 80 };
        field(p, &th, &mut self.hits, Rect::new(area.x, y, area.w - bw - 8, 30), &self.fields[5], tr("Nome, o niente per vederli tutti"), self.focus == Some(5), false, F_BASE + 5);
        button(p, &th, &mut self.hits, Rect::new(area.r() - bw, y + 1, bw, 28), "Cerca", true, CERCA_C);
        y += 42;
        let Some(trovati) = &self.trovati else { return y };
        if trovati.is_empty() {
            let cerca = self.ricerca.is_some();
            let g = gruppo::riquadro(p, area.x, y, area.w, 1, 2 * gruppo::alta(&th), &th);
            empty(p, &th, g, if cerca { "Cerco nelle copie automatiche…" } else { "Nelle copie automatiche non c'è." });
            return y + g.h + 16;
        }
        let tw = p.text_w_ex(th.fs, "Rimetti", Face::Ui, Weight::Bold) + 28;
        let v: Vec<Riga> = trovati.iter().take(MOSTRATI).map(|c| {
            let (dove, nome) = c.nome.rsplit_once('/').unwrap_or(("", &c.nome));
            let mut nota = date_str(c.quando, cx.now_min);
            if !c.cartella {
                nota = format!("{nota} · {}", human_size(c.byte));
            }
            if !dove.is_empty() {
                nota = format!("{nota} · {dove}");
            }
            let (s, t) = if c.cartella { (Sym::Folder, rgb(0x3F5FA8)) } else { (Sym::Clock, rgb(0x7A7F8C)) };
            Riga::new(nome, nota).vera().segno(Segno::Tessera(s, t)).fine(Fine::Posto(tw))
        }).collect();
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (k, z) in zone.iter().enumerate() {
            let b = Rect::new(z.1.r() - tw, z.1.cy() - 14, tw, 28);
            ui::tasto(p, b, "Rimetti", ui::Peso::Normale, false, &th);
            self.hits.area(b, RIMETTI + k as u16);
        }
        if trovati.len() > MOSTRATI {
            p.text_fit(area.x + 4, sotto - 8, th.fs - 2, tr("Ce ne sono altri: scrivi una parte del nome."), th.text2, area.w - 8, Weight::Regular);
            return sotto + 14;
        }
        sotto - 6
    }

    /// Le cartelle della condivisione: ognuna si può riservare ad alcuni.
    fn page_dirs(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32, users: &[(String, u32)]) -> i32 {
        if self.dirs.is_empty() {
            return y;
        }
        let th = *cx.th;
        y = gruppo::titolo(p, area.x, y + 6, area.w, "Cartelle", &th);
        let v: Vec<Riga> = self.dirs.iter().enumerate().map(|(i, (n, r))| {
            let (txt, col) = match r {
                Some(l) => (format!("{} {}", say("riservata a", "only for"), l.iter().filter(|x| x.1 != Access::None).count()), rgb(0xD9813B)),
                None => (say("come la condivisione", "like the share").into(), th.text2),
            };
            Riga::new(n, "").vera().segno(Segno::Tessera(Sym::Folder, rgb(0x3F5FA8))).fine(Fine::Pillole(vec![(txt.into(), col)])).scelta(self.dir_sel == Some(i))
        }).collect();
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (k, z) in zone.iter().enumerate() {
            self.hits.area(z.0, DIR + k as u16);
        }
        y = sotto;
        let Some((n, r)) = self.dir_sel.and_then(|i| self.dirs.get(i)).cloned() else { return y };
        y = gruppo::titolo(p, area.x, y, area.w, &format!("{} «{n}»", tr("Chi può usare")), &th);
        let v = [Riga::new("Solo per chi scelgo io", "Con tutto ciò che c'è dentro. Gli altri non la vedono.").fine(Fine::Posto(38))];
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        ui::toggle(p, zone[0].1, r.is_some(), &th);
        self.hits.area(zone[0].1, RIS);
        y = sotto - 6;
        if let Some(l) = r {
            let now: Vec<Option<Access>> = users.iter().map(|u| Some(l.iter().find(|x| x.0 == u.1).map_or(Access::None, |x| x.1))).collect();
            y = self.levels(cx, p, area, y, users, &now, DACC) + 12;
        }
        self.riga_spazio(cx, p, area, y, None, SPAZIO) - 6
    }

    fn page_services(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let cat = Cat::ALL[self.pane - 2];
        let list: Vec<usize> = (0..services::CATALOG.len()).filter(|&i| services::CATALOG[i].cat == cat).collect();
        let roomy = self.wide_enough(area);
        let v: Vec<Riga> = list.iter().map(|&i| {
            let s = &services::CATALOG[i];
            let (on, port) = (self.reg.is_on(s.id), self.reg.port(s.id));
            let (dot, label) = if !s.ready { (th.text3, "In arrivo") } else if on { (th.green, "Attivo") } else { (th.text3, "Non attivo") };
            let mut st = String::from(tr(label));
            if on && port != 0 {
                st = if roomy { format!("{st} · {} {port}", say("porta", "port")) } else { format!("{st} · {port}") };
            }
            if roomy {
                st = format!("{st} · {}", tr(s.about));
            }
            // «i» apre la scheda del servizio, l'interruttore lo accende.
            let fine = Fine::Posto(if s.ready { 38 } else { 0 } + if roomy { 28 } else { 0 });
            Riga::new(s.name, st).segno(Segno::Sigla(initial(s.name), rgb(if s.ready { TILE[self.pane] } else { 0xAEAEB2 }))).punto(Some(dot)).fine(fine).scelta(self.svc == Some(i))
        }).collect();
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (&(r, c), &i) in zone.iter().zip(&list) {
            let s = &services::CATALOG[i];
            self.hits.area(r, PICK + i as u16);
            if roomy {
                let ic = Rect::new(c.r() - 20, c.cy() - 10, 20, 20);
                p.ring(ic.cx(), ic.cy(), 9, 1, th.text3);
                p.text_center(ic, th.fs_small, "i", th.text3, Weight::Regular);
            }
            if s.ready {
                let tg = Rect::new(c.x, c.y, 38, c.h);
                ui::toggle(p, tg, self.reg.is_on(s.id), &th);
                self.hits.area(tg, SVC + i as u16);
            }
        }
        y = sotto - 4;
        match self.svc.filter(|&i| services::CATALOG[i].cat == cat) {
            Some(i) => self.service_card(cx, p, area, y, i),
            None => gruppo::nota(p, area.x, y, area.w, "Scegli un servizio per vedere i dettagli.", &th),
        }
    }

    /// La scheda del servizio: che cos'è, la porta, chi lo può usare.
    fn service_card(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, y: i32, i: usize) -> i32 {
        let th = *cx.th;
        let s = &services::CATALOG[i];
        let lh = th.fs_small * 5 / 4 + 2;
        let two = area.w < 420;
        let about = wrap(p, area.w - 28, th.fs_small, tr(s.about));
        let port = self.reg.port(s.id);
        let mut h = 14 + th.fs * 5 / 4 + 6 + lh * about.len() as i32 + 12;
        let hn = if s.id == "haikunet" { net::hnet() } else { None };
        let (pend, peers) = hn.map(|n| ((n.pending)(), (n.peers)())).unwrap_or((None, Vec::new()));
        if !s.ready || !live(s.id) {
            h += lh * 2 + 8;
        } else if s.port != 0 {
            h += th.fs_small + 8 + 34 + if two && port != s.port { 36 } else { 0 } + 8;
        }
        let vpn_msg = if s.id == "vpn" { wrap(p, area.w - 28, th.fs_small, tr("Entrano i dispositivi abbinati con il codice (NAS abbinati, nella scheda HaikuNet). Ognuno ha il suo indirizzo nel tunnel: 10.9.0.2, 10.9.0.3… nell'ordine dell'elenco. Il tunnel arriva solo ai servizi del NAS, non alla rete di casa.")) } else { Vec::new() };
        h += if vpn_msg.is_empty() { 0 } else { lh * vpn_msg.len() as i32 + 8 };
        let users = self.who_list();
        if enforced(s.id) {
            h += th.fs_small + 8 + lh + 6 + 30 * users.len() as i32 + 8;
        }
        if hn.is_some() && s.ready && live(s.id) {
            h += th.fs_small + 8 + if pend.is_some() { lh * 3 + 42 } else { lh * 2 + 8 } + peers.len().min(8) as i32 * 32 + 8;
        }
        let g = Rect::new(area.x, y, area.w, h);
        ui::group(p, g, &th);
        let mut yy = g.y + 14;
        p.text_fit(g.x + 14, yy, th.fs, s.name, th.text, g.w - 28, Weight::Bold);
        yy += th.fs * 5 / 4 + 6;
        for l in &about {
            p.text_raw(g.x + 14, yy, th.fs_small, l, th.text2, Face::Ui, Weight::Regular);
            yy += lh;
        }
        yy += 12;
        if !s.ready || !live(s.id) {
            let msg = if s.ready { "Non ancora collegato: questo interruttore non accende il servizio." } else { "Non ancora disponibile: il servizio è in lavorazione e non si può accendere." };
            let msg = wrap(p, g.w - 28, th.fs_small, tr(msg));
            for l in &msg {
                p.text_raw(g.x + 14, yy, th.fs_small, l, rgb(0xD9813B), Face::Ui, Weight::Regular);
                yy += lh;
            }
            return g.b() + 12;
        }
        if s.port != 0 {
            ui::occhiello(p, g.x + 14, yy, g.w - 28, "Porta", &th);
            yy += th.fs_small + 8;
            let fr = Rect::new(g.x + 14, yy, 90, 30);
            field(p, &th, &mut self.hits, fr, &self.fields[4], "Porta", self.focus == Some(4), false, F_BASE + 4);
            button(p, &th, &mut self.hits, Rect::new(fr.r() + 8, yy + 1, 96, 28), "Cambia", true, PORT_SET);
            if port != s.port {
                let lab = format!("{} ({})", tr("Predefinita"), s.port);
                let (bx, by) = if two { (g.x + 14, yy + 38) } else { (fr.r() + 8 + 96 + 8, yy + 1) };
                button(p, &th, &mut self.hits, Rect::new(bx, by, 140, 28), &lab, false, PORT_DEF);
            }
            yy += 42 + if two && port != s.port { 36 } else { 0 };
        }
        for l in &vpn_msg {
            p.text_raw(g.x + 14, yy, th.fs_small, l, th.text2, Face::Ui, Weight::Regular);
            yy += lh;
        }
        if !vpn_msg.is_empty() {
            yy += 8;
        }
        if enforced(s.id) {
            ui::occhiello(p, g.x + 14, yy, g.w - 28, "Chi può usarlo", &th);
            yy += th.fs_small + 8;
            p.text_fit(g.x + 14, yy, th.fs_small, tr("Nessuno scelto: lo possono usare tutti."), th.text2, g.w - 28, Weight::Regular);
            yy += lh + 6;
            let only = self.reg.only(s.id).to_vec();
            for (k, (un, w)) in users.iter().enumerate() {
                let rr = Rect::new(g.x, yy, g.w, 30);
                p.text_fit(rr.x + 14, rr.cy() - th.fs * 5 / 8, th.fs, un, th.text, rr.w - 80, Weight::Regular);
                let tg = Rect::new(rr.r() - 52, rr.y + 2, 38, 26);
                ui::toggle(p, tg, only.contains(w), &th);
                self.hits.area(tg, ONLY + k as u16);
                yy += 30;
            }
            yy += 8;
        }
        if hn.is_some() {
            ui::occhiello(p, g.x + 14, yy, g.w - 28, "Abbinamento", &th);
            yy += th.fs_small + 8;
            if let Some((name, code)) = pend {
                let msg = format!("«{}» {} {:06}. {}", name, tr("chiede di abbinarsi. Codice:"), code, tr("Se è lo stesso sullo schermo dell'altro NAS, abbina."));
                for l in wrap(p, g.w - 28, th.fs_small, &msg) {
                    p.text_raw(g.x + 14, yy, th.fs_small, &l, th.text, Face::Ui, Weight::Regular);
                    yy += lh;
                }
                yy += 6;
                button(p, &th, &mut self.hits, Rect::new(g.x + 14, yy, 110, 30), tr("Abbina"), true, HN_OK);
                button(p, &th, &mut self.hits, Rect::new(g.x + 14 + 118, yy, 110, 30), tr("Rifiuta"), false, HN_NO);
                yy += 36;
            } else {
                let msg = wrap(p, g.w - 28, th.fs_small, tr("Quando un altro NAS HaikuOS si collega qui, compare con un codice da confrontare."));
                for l in &msg {
                    p.text_raw(g.x + 14, yy, th.fs_small, l, th.text2, Face::Ui, Weight::Regular);
                    yy += lh;
                }
                yy += 8;
            }
            for (i, name) in peers.iter().take(8).enumerate() {
                p.text_fit(g.x + 14, yy + 6, th.fs, name, th.text, g.w - 28 - 110, Weight::Regular);
                button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - 100, yy, 100, 28), tr("Rimuovi"), false, HN_RM + i as u16);
                yy += 32;
            }
        }
        g.b() + 12
    }

    fn page_users(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect, mut y: i32) -> i32 {
        let th = *cx.th;
        let roomy = self.wide_enough(area);
        let v: Vec<Riga> = self.acc.users().iter().map(|u| {
            let pillole = [("Disattivato", th.red, u.disabled), ("Amministratore", th.accent, u.admin)].into_iter().filter(|q| q.2).map(|q| (q.0.into(), q.1)).collect();
            let c = if u.disabled { th.text3 } else { rgb(COLORS[(u.uid % 6) as usize]) };
            Riga::new(&u.name, if u.has_password() { "Password impostata" } else { "Senza password" }).vera().segno(Segno::Sigla(initial(&u.name), c)).fine(Fine::Pillole(pillole)).scelta(self.sel == Some(u.uid))
        }).collect();
        let (zone, sotto) = gruppo::righe(p, cx.icons, (area.x, y, area.w), &v, &th);
        for (z, u) in zone.iter().zip(self.acc.users()) {
            self.hits.area(z.0, USR + (u.uid - 1000).min(90) as u16);
        }
        // Utente ospite: accesso senza password (qui: sola lettura nelle condivisioni).
        let v = [Riga::new("Utente ospite", "Non può entrare nel sistema: vede solo le condivisioni aperte agli ospiti").segno(Segno::Tessera(Sym::User, th.text3))];
        y = gruppo::righe(p, cx.icons, (area.x, sotto - 6, area.w), &v, &th).1;
        // Azioni sull'utente scelto.
        if let Some((adm, off)) = self.sel.and_then(|u| self.acc.user(u)).map(|u| (u.admin, u.disabled)) {
            let acts = [(if adm { "Togli amministratore" } else { "Rendi amministratore" }, ADMIN), (if off { "Riattiva" } else { "Disattiva" }, OFF), ("Elimina", DEL)];
            let bw = (area.w - 24) / 3;
            for (k, (l, id)) in acts.iter().enumerate() {
                let b = if roomy { Rect::new(area.x + k as i32 * (bw + 12), y, bw, 30) } else { Rect::new(area.x, y + k as i32 * 38, area.w, 30) };
                let sicuro = *id == DEL && self.confirm == Some(DEL);
                ui::tasto(p, b, if sicuro { "Premi di nuovo: elimina" } else { l }, if sicuro { ui::Peso::Grave } else { ui::Peso::Normale }, false, &th);
                self.hits.area(b, *id);
            }
            y += if roomy { 46 } else { 38 * 3 + 8 };
            if regole().is_some() && !self.shares.list().is_empty() {
                // Contano i file che ha messo lui nelle condivisioni, in ogni disco per conto suo.
                y = self.riga_spazio(cx, p, area, y, self.sel, SPAZIO_U);
            }
        }
        // Nuovo utente / nuova password.
        y = gruppo::titolo(p, area.x, y, area.w, "Nuovo utente o nuova password", &th);
        let g = Rect::new(area.x, y, area.w, if roomy { 96 } else { 130 });
        ui::group(p, g, &th);
        let fw = if roomy { (g.w - 28 - 12) / 2 } else { g.w - 28 };
        for (k, hint) in [(0u8, "Nome"), (1, "Password")] {
            let fr = if roomy { Rect::new(g.x + 14 + k as i32 * (fw + 12), g.y + 14, fw, 30) } else { Rect::new(g.x + 14, g.y + 14 + k as i32 * 36, fw, 30) };
            field(p, &th, &mut self.hits, fr, &self.fields[k as usize], tr(hint), self.focus == Some(k), k == 1, F_BASE + k as u16);
        }
        if roomy {
            button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - 150, g.b() - 40, 150, 28), "Crea utente", true, ADD);
            button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - 150 - 160, g.b() - 40, 150, 28), "Cambia password", false, NEWPW);
        } else {
            let bw = (g.w - 28 - 8) / 2;
            button(p, &th, &mut self.hits, Rect::new(g.x + 14, g.b() - 40, bw, 28), "Cambia password", false, NEWPW);
            button(p, &th, &mut self.hits, Rect::new(g.r() - 14 - bw, g.b() - 40, bw, 28), "Crea utente", true, ADD);
        }
        y + g.h + 14
    }
}

impl App for Server {
    fn kind(&self) -> AppKind {
        AppKind::Server
    }
    fn title(&self, _fs: &Fs) -> String {
        "Server".into()
    }
    fn size(&self) -> (i32, i32) {
        (820, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (300, 240)
    }
    fn typing(&self) -> bool {
        self.focus.is_some()
    }
    fn campi(&mut self) -> Vec<&mut TextField> {
        self.fields.iter_mut().collect()
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && k == Key::Char('n')
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.lato.togli();
        self.hits.clear();
        self.wide = r.w >= WIDE;
        if self.nets_t == 0 || cx.now_ms.wrapping_sub(self.nets_t) > 2000 {
            self.nets = net::schede().iter().filter(|s| s.ip != [0; 4]).map(|s| (s.nome.clone(), net::ip(s.ip))).collect();
            self.nets_t = cx.now_ms.max(1);
        }
        let sb = ui::larghi(p, r.w, [self.wide && !self.chiusa, false])[0];
        let x0 = r.x + sb;
        let area0 = Rect::new(x0, r.y, r.r() - x0, r.h);
        if sb > 0 {
            self.draw_side(cx, p, Rect { w: sb, ..r });
        }
        self.side = self.hits.0.len();
        let area = area0.inset_xy(if self.wide { 20 } else { 12 }, 12);
        self.view = area0;
        let old = p.clip_to(area0);
        let top = area.y - self.scroll;
        let end = if !self.wide && self.list { self.draw_list(cx, p, area, top) } else { self.draw_page(cx, p, area, top) };
        self.total = end + self.scroll - area0.y + 12;
        self.scroll = self.scroll.clamp(0, (self.total - area0.h).max(0));
        ui::scrollbar(p, area0, self.total, area0.h, self.scroll, &th);
        if let Some(&(c, _)) = self.kb.and_then(|i| self.hits.0.get(self.side + i)) {
            p.stroke(c.inset(1), 6, 2, th.accent);
        }
        p.restore(old);
        if !self.note.is_empty() {
            let t = *self.said.get_or_insert(cx.now_ms);
            if cx.now_ms.wrapping_sub(t) < SAID {
                ui::biglietto(p, r, &self.note, false, &th);
            } else {
                self.note.clear();
                self.said = None;
            }
        }
    }
    fn restore(&mut self, saved: &str) {
        self.import(saved);
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if core::mem::take(&mut self.touched) {
            let now = self.export();
            if now != self.saved {
                self.saved = now.clone();
                cx.reqs.push(Req::ServerSave(now));
            }
        }
        let mut cerca = false;
        if let (Some(n), Some(r)) = (self.ricerca, regole()) {
            cerca = true;
            match (r.cancellati)(n) {
                Some(l) => self.trovati.get_or_insert_default().extend(l),
                None => self.ricerca = None,
            }
        }
        cerca || self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID + 100) || (self.pane == 0 && (self.wide || !self.list) && cx.now_ms % 60_000 < 40)
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.lato.wheel(x, y, d) {
            return;
        }
        self.scroll = (self.scroll - d * 24).clamp(0, (self.total - self.view.h).max(0));
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.touched = true;
        self.base_salt = cx.salt;
        self.note.clear();
        self.said = None;
        self.kb = None;
        let id = self.hits.at(x, y).or(self.lato.hit(x, y));
        if !matches!(id, Some(30..=35)) {
            self.focus = None;
        }
        match id {
            Some(id) => self.act(cx, id),
            None => self.confirm = None,
        }
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.touched = true;
        self.base_salt = cx.salt;
        if m.ctrl && k == Key::Char('n') {
            self.menu(cx, if self.pane == 1 { M_NEWS } else { M_NEWU });
            return true;
        }
        if m.ctrl || m.alt || m.sup {
            return false;
        }
        if let Some(f) = self.focus {
            return self.type_key(cx, f, k, m);
        }
        let max = (self.total - self.view.h).max(0);
        let page = (self.view.h - 40).max(40);
        match k {
            Key::Esc if !self.wide && !self.list => self.back(),
            Key::Esc if self.kb.is_some() => self.kb = None,
            Key::PgUp => self.scroll = (self.scroll - page).max(0),
            Key::PgDn => self.scroll = (self.scroll + page).min(max),
            Key::Home => self.scroll = 0,
            Key::End => self.scroll = max,
            // Larga e senza fuoco nella pagina: su e giù cambiano pannello.
            Key::Up | Key::Down if self.wide && self.kb.is_none() => {
                let to = if k == Key::Up { self.pane.saturating_sub(1) } else { (self.pane + 1).min(PANES - 1) };
                self.go_pane(to);
            }
            Key::Tab if self.kb.is_none() => self.kb = (self.hits.0.len() > self.side).then_some(0),
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Enter => {
                let cells: Vec<(u16, Rect)> = self.hits.0[self.side..].iter().map(|&(r, id)| (id, r)).collect();
                let (view, total) = (self.view, self.total);
                match ui::focus(&mut self.kb, &cells, k, &mut self.scroll, view, total) {
                    Some(Some(id)) => self.act(cx, id),
                    Some(None) => {}
                    None => return false,
                }
            }
            _ => return false,
        }
        true
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let mut v = alloc::vec![
            MenuItem::new("Nuovo utente…", "Ctrl N", M_NEWU).sym(Sym::Plus),
            MenuItem::new("Nuova condivisione…", "", M_NEWS).sym(Sym::Plus),
            MenuItem::new("Copia l'indirizzo", "", M_ADDR).sym(Sym::Copy).enabled(!self.nets.is_empty()),
            MenuItem::sep(),
        ];
        for (i, n) in NAMES.iter().enumerate() {
            v.push(MenuItem::new(n, "", M_GO + i as u16).on(self.pane == i && (self.wide || !self.list)));
        }
        v.extend([MenuItem::sep(), MenuItem::new("Barra laterale", "F9", M_SIDE).on(self.barra_su())]);
        alloc::vec![("Server", v)]
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [Some((M_SIDE, self.barra_su())), None, None]
    }
    fn head(&self) -> Vec<MenuItem> {
        // Non dipende dalla larghezza: l'intestazione si disegna prima della pagina.
        match self.pane {
            1 if !self.list => alloc::vec![MenuItem::new("Nuova condivisione", "", M_NEWS).sym(Sym::Plus)],
            8 if !self.list => alloc::vec![MenuItem::new("Nuovo utente", "Ctrl N", M_NEWU).sym(Sym::Plus)],
            _ => Vec::new(),
        }
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.touched = true;
        match id {
            M_SIDE if self.wide => self.chiusa = !self.chiusa,
            M_SIDE => self.list = !self.list,
            M_NEWU => {
                self.go_pane(8);
                self.focus = Some(0);
            }
            M_NEWS => {
                self.go_pane(1);
                self.focus = Some(2);
            }
            M_ADDR => {
                if let Some((_, ip)) = self.nets.first() {
                    *cx.clip = ip.clone();
                    self.note = "Indirizzo copiato".into();
                }
            }
            g @ M_GO..=1608 => self.go_pane((g - M_GO) as usize),
            _ => {}
        }
    }
}
