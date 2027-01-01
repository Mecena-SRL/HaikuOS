//! Stato dell'app e azioni dell'utente. Nessun disegno qui: `layout` traduce clic e tasti in
//! [`Action`], `draw` disegna lo stato. Tutto è testabile senza schermo.
use crate::prelude::*;

use crate::gpt::{Guid, Health, Kind, Table, ALIGN};
use crate::pool::{Cover, Every, Fit, PoolInfo, PoolReq, PoolVol, Protection, Use};
use crate::ops::{self, human, Format, Op, View};
use crate::probe::Fs;
use crate::sector::{Dev, SECTOR};
use kintsugi::crypto::Rng;
use kintsugi::{BlockDevice, Pool};
use alloc::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Nvme,
    Sata,
    Ide,
    Usb,
    Sd,
    Emmc,
    Virtual,
}

impl Bus {
    pub fn name(&self) -> &'static str {
        match self {
            Bus::Nvme => "NVMe",
            Bus::Sata => "SATA (AHCI)",
            Bus::Ide => "IDE",
            Bus::Usb => "USB",
            Bus::Sd => "Scheda SD",
            Bus::Emmc => "eMMC",
            Bus::Virtual => "Virtuale",
        }
    }
    pub fn external(&self) -> bool {
        matches!(self, Bus::Usb | Bus::Sd)
    }
}

#[derive(Clone, Debug)]
pub struct DiskInfo {
    pub model: String,
    pub bus: Bus,
}

pub struct Disk {
    pub info: DiskInfo,
    /// Disco di avvio del sistema: si guarda, non si scrive.
    pub boot: bool,
    /// Non risponde più: si guarda soltanto, senza interrogarlo.
    pub dead: bool,
    /// Salute SMART, se il disco la dà.
    pub smart: Option<crate::smart::Smart>,
    pub dev: Dev,
    pub view: View,
    pub health: Option<Health>,
    pub ops: Vec<Op>,
}

/// Al posto di un disco rotto: ha la sua taglia e rifiuta tutto.
struct Mute(u64);

impl kintsugi::BlockDevice for Mute {
    fn blocks(&self) -> u64 {
        self.0
    }
    fn read(&mut self, _: u64, _: &mut [u8]) -> Result<(), kintsugi::dev::DevError> {
        Err(kintsugi::dev::DevError)
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), kintsugi::dev::DevError> {
        Err(kintsugi::dev::DevError)
    }
    fn flush(&mut self) -> Result<(), kintsugi::dev::DevError> {
        Err(kintsugi::dev::DevError)
    }
}

impl Disk {
    pub fn new(info: DiskInfo, dev: Dev, protected: BTreeSet<Guid>) -> Disk {
        let (view, health) = View::load(&dev, protected);
        Disk { info, boot: false, dead: false, smart: None, dev, view, health, ops: Vec::new() }
    }

    /// Un disco che non risponde più, di `blocks` blocchi da 4 KB: compare nell'elenco ma nessuno lo
    /// interroga (ogni tentativo può bloccare per secondi).
    pub fn dead(info: DiskInfo, blocks: u64) -> Disk {
        let mut d = Disk::new(info, crate::sector::share(Box::new(Mute(blocks))), BTreeSet::new());
        (d.dead, d.view.busy) = (true, true);
        d
    }

    /// Disco di avvio: in sola lettura in tutta l'app, mai nel pool.
    pub fn boot(mut self) -> Disk {
        self.boot = true;
        self.view.busy = true;
        self
    }

    /// Disco occupato per intero dal pool di sistema (senza tabella delle partizioni).
    pub fn busy(mut self) -> Disk {
        self.view.busy = true;
        self
    }
    pub fn bytes(&self) -> u64 {
        self.view.sectors * SECTOR
    }
    pub fn rotational(&self) -> bool {
        self.dev.borrow().rotational()
    }
    /// Il disco come sarà dopo le operazioni in coda.
    pub fn preview(&self) -> View {
        ops::simulate(&self.view, &self.ops).unwrap_or_else(|_| self.view.clone())
    }
}

/// Riga della lista: partizione o spazio libero (primo, ultimo settore).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Part(Guid),
    Free(u64, u64),
}

pub fn rows(v: &View) -> Vec<Row> {
    let Some(t) = &v.table else { return Vec::new() };
    let mut out: Vec<(u64, Row)> = t.parts.iter().map(|p| (p.first, Row::Part(p.guid))).collect();
    for (a, b) in t.free() {
        if b + 1 - a >= ALIGN {
            out.push((a, Row::Free(a, b)));
        }
    }
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

/// Formati proposti nelle finestre di dialogo.
pub const FORMATS: [&str; 13] = ["Kintsugi", "Kintsugi cifrato", "FAT32 (compatibile)", "exFAT (tutti)", "NTFS (Windows)", "ext4 (Linux)", "Btrfs (Linux)", "HFS+ (Mac)", "APFS (Mac)", "XFS (Linux)", "ext3 (Linux vecchio)", "ext2 (Linux vecchio)", "Nessuno"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Pass,
    /// La password ripetuta.
    Again,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    None,
    New { first: u64, max: u64, sectors: u64, kind: usize, fmt: usize, name: String, pass: String, focus: Field },
    Resize { guid: Guid, sectors: u64, min: u64, max: u64 },
    Format { guid: Guid, fmt: usize, name: String, pass: String, focus: Field },
    /// Nuovo volume del pool: nome e protezione (indice in `Protection::ALL`).
    /// Con una passphrase il volume è cifrato.
    Vol { name: String, prot: usize, pass: String, focus: Field },
    /// Sblocco di un volume cifrato.
    Unlock { name: String, pass: String },
    /// Aggiunta di un disco al pool: partizioni vuote candidate (disco, GUID, nome) e la scelta.
    /// `replace`: il disco mancante del pool di cui prende il posto.
    /// `to`: a che cosa servirà.
    AddDisk { choices: Vec<(usize, Guid, String)>, pick: usize, replace: Option<usize>, to: Use },
    /// Nuova protezione (indice in `Protection::ALL`) di un volume esistente.
    Protect { name: String, prot: usize },
    /// Limite e spazio garantito di un volume, in byte (0: nessuno).
    Limits { name: String, quota: u64, reserve: u64 },
    /// Il volume smette (`on`) o ricomincia di distinguere le maiuscole nei nomi dei file.
    Names { name: String, on: bool },
    /// Copie automatiche di un volume.
    Copies { name: String, every: Every, hold: u16 },
    /// La cifratura di tutto il pool: password di adesso (se è già cifrato), nuova, ripetuta.
    Cover { act: Cover, now: String, new: String, again: String, focus: Field },
    /// La chiave di recupero appena nata: si vede una volta sola.
    Secret(String),
    /// Conferma della rimozione del disco `n` dal pool.
    RemoveDev(usize),
    ConfirmApply,
    ConfirmInit,
    /// Rapporto (primo soccorso, errori): righe di testo.
    Report(Vec<String>),
    /// Rapporto con guasti riparabili: si ripara solo dopo conferma.
    Repair(Vec<String>, Vec<Guid>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Disks,
    Pool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Passa tra la vista dei dischi e quella del pool.
    Pool,
    New,
    Delete,
    Resize,
    Format,
    FirstAid,
    Init,
    Undo,
    Apply,
}

impl Tool {
    pub const ALL: [Tool; 9] = [Tool::Pool, Tool::New, Tool::Delete, Tool::Resize, Tool::Format, Tool::FirstAid, Tool::Init, Tool::Undo, Tool::Apply];
    pub fn label(&self, compact: bool) -> &'static str {
        match (self, compact) {
            (Tool::Pool, false) => "Pool",
            (Tool::Pool, true) => "Pool",
            (Tool::New, false) => "+ Partizione",
            (Tool::New, true) => "+",
            (Tool::Delete, false) => "- Elimina",
            (Tool::Delete, true) => "-",
            (Tool::Resize, false) => "Ridimensiona",
            (Tool::Resize, true) => "Dim.",
            (Tool::Format, false) => "Formatta",
            (Tool::Format, true) => "Form.",
            (Tool::FirstAid, false) => "Primo soccorso",
            (Tool::FirstAid, true) => "S.O.S.",
            (Tool::Init, false) => "Inizializza",
            (Tool::Init, true) => "Iniz.",
            (Tool::Undo, false) => "Annulla",
            (Tool::Undo, true) => "Ann.",
            (Tool::Apply, false) => "Applica",
            (Tool::Apply, true) => "OK",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    SelectDisk(usize),
    SelectRow(usize),
    /// Volume del pool.
    SelectVol(usize),
    /// Disco del pool (vista Pool).
    SelectDev(usize),
    /// Apre la finestra per aggiungere un disco al pool, o per sostituire quello scelto se manca.
    AddDisk,
    /// Apre la finestra per cambiare la protezione del volume scelto.
    Protect,
    /// Apre la finestra del limite e dello spazio garantito del volume scelto.
    Limits,
    /// Apre la finestra per ignorare o distinguere le maiuscole nel volume scelto.
    Names,
    /// Apre la finestra delle copie automatiche del volume scelto.
    Copies,
    /// Apre la finestra della cifratura di tutto il pool.
    Cover,
    /// Cambia la protezione nella finestra del nuovo volume.
    NextProtection,
    Tool(Tool),
    /// Cambia la taglia nella finestra di dialogo di `n` passi (1 passo = 1/64 dello spazio).
    Size(i32),
    /// Taglia in frazione (0..=1000) dello spazio disponibile (clic sul cursore).
    SizeAt(u32),
    NextKind,
    NextFormat,
    Focus(Field),
    Key(char),
    Backspace,
    Ok,
    Cancel,
}

pub struct App {
    pub mode: Mode,
    /// Pool Kintsugi mostrato nella vista Pool (lo riempie chi ospita l'app).
    pub pool: PoolInfo,
    pub vol: usize,
    /// Disco del pool scelto nella vista Pool.
    pub dev: usize,
    /// Richieste per il pool vero, da applicare da chi ospita l'app.
    pub pool_reqs: Vec<PoolReq>,
    pub disks: Vec<Disk>,
    pub disk: usize,
    pub row: usize,
    pub dialog: Dialog,
    /// Messaggio nella barra di stato (testo, è un errore).
    pub status: Option<(String, bool)>,
    rng: Rng,
    seed: Vec<u8>,
}

fn fmt_of(i: usize, name: &str, pass: &str) -> Format {
    match i {
        0 => Format::Kintsugi { compress: true, passphrase: None },
        1 => Format::Kintsugi { compress: true, passphrase: Some(pass.to_string()) },
        2 => Format::Fat32 { label: name.chars().take(11).collect() },
        3 => Format::ExFat { label: name.chars().take(11).collect() },
        4 => Format::Ntfs { label: name.chars().take(32).collect() },
        5 => Format::Ext4 { label: name.chars().take(16).collect() },
        6 => Format::Btrfs { label: name.chars().filter(|&c| c != '/').collect() },
        7 => Format::HfsPlus { label: name.chars().collect() },
        8 => Format::Apfs { label: name.chars().collect() },
        9 => Format::Xfs { label: name.chars().take(12).collect() },
        10 => Format::Ext3 { label: name.chars().take(16).collect() },
        11 => Format::Ext2 { label: name.chars().take(16).collect() },
        _ => Format::Wipe,
    }
}

impl App {
    pub fn new(disks: Vec<Disk>, seed: &[u8]) -> App {
        App { mode: Mode::Disks, pool: PoolInfo::default(), vol: 0, dev: 0, pool_reqs: Vec::new(), disks, disk: 0, row: 0, dialog: Dialog::None, status: None, rng: Rng::new(seed), seed: seed.to_vec() }
    }

    pub fn cur(&self) -> Option<&Disk> {
        self.disks.get(self.disk)
    }

    pub fn rows(&self) -> Vec<Row> {
        self.cur().map(|d| rows(&d.preview())).unwrap_or_default()
    }

    pub fn selected(&self) -> Option<Row> {
        self.rows().get(self.row).copied()
    }

    pub fn pending(&self) -> usize {
        self.disks.iter().map(|d| d.ops.len()).sum()
    }

    fn info(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), false));
    }
    fn err(&mut self, s: impl Into<String>) {
        self.status = Some((s.into(), true));
    }

    /// Mette in coda un'operazione se l'anteprima la accetta.
    fn queue(&mut self, op: Op) -> bool {
        let Some(d) = self.disks.get_mut(self.disk) else { return false };
        let mut all = d.ops.clone();
        all.push(op.clone());
        match ops::simulate(&d.view, &all) {
            Ok(_) => {
                let desc = op.describe(&d.preview());
                d.ops.push(op);
                self.status = Some((format!("In coda: {desc}"), false));
                true
            }
            Err((_, e)) => {
                self.err(format!("Impossibile: {}", e.text()));
                false
            }
        }
    }

    pub fn handle(&mut self, a: Action) {
        if self.dialog != Dialog::None && !matches!(a, Action::SelectDisk(_) | Action::SelectRow(_) | Action::Tool(_)) {
            self.dialog_action(a);
            return;
        }
        match a {
            Action::SelectDisk(i) if i < self.disks.len() => {
                self.disk = i;
                self.row = 0;
                self.dialog = Dialog::None;
            }
            Action::SelectRow(i) if i < self.rows().len() => {
                self.row = i;
                self.dialog = Dialog::None;
            }
            Action::SelectVol(i) if i < self.pool.vols.len() => {
                self.vol = i;
                self.dialog = if self.pool.vols[i].locked { Dialog::Unlock { name: self.pool.vols[i].name.clone(), pass: String::new() } } else { Dialog::None };
            }
            Action::SelectDev(i) if i < self.pool.devs.len() => {
                self.dev = i;
                self.dialog = Dialog::None;
            }
            Action::AddDisk => self.add_disk(),
            Action::Protect => self.protect(),
            Action::Limits => match self.pool.vols.get(self.vol) {
                Some(v) => self.dialog = Dialog::Limits { name: v.name.clone(), quota: v.quota, reserve: v.reserve },
                None => self.err("Scegli un volume del pool"),
            },
            Action::Names => match self.pool.vols.get(self.vol) {
                Some(v) if v.seal != crate::pool::Seal::No => self.err("Un volume sigillato non si cambia"),
                Some(v) => self.dialog = Dialog::Names { name: v.name.clone(), on: !v.nocase },
                None => self.err("Scegli un volume del pool"),
            },
            Action::Copies => match self.pool.vols.get(self.vol) {
                Some(v) if v.seal != crate::pool::Seal::No => self.err("Un volume sigillato non si cambia"),
                Some(v) => self.dialog = Dialog::Copies { name: v.name.clone(), every: v.copies.every, hold: v.copies.hold },
                None => self.err("Scegli un volume del pool"),
            },
            Action::Cover if self.pool.devs.is_empty() => self.err("Non c'è un pool di sistema"),
            Action::Cover => {
                let act = self.pool.covers()[0];
                self.dialog = Dialog::Cover { act, now: String::new(), new: String::new(), again: String::new(), focus: if act == Cover::Encrypt { Field::Pass } else { Field::Name } };
            }
            Action::Tool(t) => self.tool(t),
            _ => {}
        }
    }

    /// Partizioni che possono entrare nel pool: vuote, non protette, su dischi senza operazioni in coda.
    pub fn pool_candidates(&self) -> Vec<(usize, Guid, String)> {
        let mut out = Vec::new();
        for (i, d) in self.disks.iter().enumerate() {
            if d.boot || d.view.busy || !d.ops.is_empty() {
                continue;
            }
            let Some(t) = &d.view.table else { continue };
            for p in &t.parts {
                let empty = d.view.vols.get(&p.guid).is_some_and(|v| v.fs == Fs::Empty);
                if empty && !d.view.is_protected(p.guid) && p.first % 8 == 0 && p.sectors() >= ops::MIN_SECTORS {
                    let name = if p.name.is_empty() { "partizione".to_string() } else { p.name.clone() };
                    out.push((i, p.guid, format!("{} · {} · {}", d.info.model, name, human(p.sectors() * SECTOR))));
                }
            }
        }
        out
    }

    fn add_disk(&mut self) {
        if self.pool.devs.is_empty() {
            return self.err("Non c'è un pool di sistema");
        }
        let mut choices = self.pool_candidates();
        let replace = self.replacing();
        if let Some(n) = replace {
            let need = self.pool.devs[n].bytes;
            let any = !choices.is_empty();
            choices.retain(|(d, g, _)| self.disks[*d].view.part(*g).is_some_and(|p| p.bytes() / 4096 * 4096 >= need));
            if any && choices.is_empty() {
                return self.err(format!("Per sostituire questo disco serve una partizione vuota di almeno {}", human(need)));
            }
        }
        if choices.is_empty() {
            return self.err("Nessuna partizione vuota: in un disco crea una partizione con formato «Nessuno», poi torna qui");
        }
        self.dialog = Dialog::AddDisk { choices, pick: 0, replace, to: Use::Space };
    }

    /// Il disco del pool scelto, se manca: «Aggiungi» diventa «Sostituisci».
    pub fn replacing(&self) -> Option<usize> {
        self.pool.devs.get(self.dev).is_some_and(|d| d.failed && !d.spare).then_some(self.dev)
    }

    fn protect(&mut self) {
        let Some(v) = self.pool.vols.get(self.vol) else { return self.err("Scegli un volume del pool") };
        if self.pool.failed() > 0 {
            return self.err("Manca un disco: sostituiscilo prima di cambiare protezione");
        }
        let prot = Protection::ALL.iter().position(|p| *p == v.to.unwrap_or(v.protection)).unwrap_or(0);
        self.dialog = Dialog::Protect { name: v.name.clone(), prot };
    }

    /// Dopo un cambio del pool, chi ospita l'app ridà dischi e pool: si tiene la scelta.
    pub fn reload(&mut self, disks: Vec<Disk>, pool: PoolInfo) {
        self.disks = disks;
        self.pool = pool;
        self.disk = self.disk.min(self.disks.len().saturating_sub(1));
        self.dev = self.dev.min(self.pool.devs.len().saturating_sub(1));
        self.row = self.row.min(self.rows().len().saturating_sub(1));
    }

    fn tool(&mut self, t: Tool) {
        self.dialog = Dialog::None;
        match (t, self.mode) {
            (Tool::Pool, Mode::Disks) => {
                self.mode = Mode::Pool;
                self.status = None;
                // Se manca un disco si parte da quello: è la cosa da sistemare.
                if let Some(i) = self.pool.devs.iter().position(|d| d.failed && !d.spare) {
                    self.dev = i;
                }
                return;
            }
            (Tool::Pool, Mode::Pool) => {
                self.mode = Mode::Disks;
                self.status = None;
                return;
            }
            (Tool::New, Mode::Pool) => {
                self.dialog = Dialog::Vol { name: String::new(), prot: 1, pass: String::new(), focus: Field::Name };
                return;
            }
            (Tool::Delete, Mode::Pool) => {
                match self.pool.devs.get(self.dev) {
                    None => self.err("Scegli un disco del pool"),
                    Some(d) if d.leaving => self.pool_reqs.push(PoolReq::KeepDisk),
                    Some(_) if self.pool.leaving() => self.err("Un altro disco sta uscendo dal pool: aspetta che finisca"),
                    Some(d) if d.spare => self.dialog = Dialog::RemoveDev(self.dev),
                    Some(d) if !d.failed && self.pool.working() < 2 => self.err("È l'unico disco del pool: aggiungine un altro prima di toglierlo"),
                    Some(_) => self.dialog = Dialog::RemoveDev(self.dev),
                }
                return;
            }
            (Tool::FirstAid, Mode::Pool) => {
                if self.pool.devs.is_empty() {
                    self.err("Non c'è un pool di sistema");
                } else {
                    self.pool_reqs.push(PoolReq::Check);
                }
                return;
            }
            (_, Mode::Pool) => return,
            _ => {}
        }
        let Some(d) = self.cur() else { return };
        if d.dead && t != Tool::Pool {
            return self.err("Questo disco non risponde più");
        }
        if d.boot && !matches!(t, Tool::FirstAid | Tool::Pool) {
            return self.err("È il disco di avvio del sistema: in sola lettura");
        }
        let pv = d.preview();
        let sel = self.selected();
        if let (Tool::Delete | Tool::Resize | Tool::Format, Some(Row::Part(g))) = (t, sel) {
            if pv.is_protected(g) {
                return self.err("Questa partizione è in uso dal sistema: non si può modificare");
            }
        }
        match t {
            Tool::Pool => {}
            Tool::New => {
                let free = match sel {
                    Some(Row::Free(a, b)) => Some((a, b)),
                    _ => pv.table.as_ref().and_then(|t| t.free().into_iter().max_by_key(|(a, b)| b - a)),
                };
                match (pv.table.is_some(), free) {
                    (false, _) => self.err("Il disco non ha una tabella delle partizioni: usa Inizializza"),
                    (true, Some((a, b))) if (b + 1 - a) / ALIGN * ALIGN >= ops::MIN_SECTORS => {
                        let max = (b + 1 - a) / ALIGN * ALIGN;
                        self.dialog = Dialog::New { first: a, max, sectors: max, kind: 0, fmt: 0, name: "Dati".into(), pass: String::new(), focus: Field::Name };
                    }
                    _ => self.err("Non c'è spazio libero sufficiente"),
                }
            }
            Tool::Delete => match sel {
                Some(Row::Part(g)) => {
                    self.queue(Op::Delete { guid: g });
                }
                _ => self.err("Seleziona una partizione"),
            },
            Tool::Resize => match sel {
                Some(Row::Part(g)) => {
                    let cur = pv.part(g).map(|p| p.sectors()).unwrap_or(0);
                    let max = pv.max_sectors(g).unwrap_or(cur);
                    match pv.min_sectors(g) {
                        Ok(min) => self.dialog = Dialog::Resize { guid: g, sectors: cur, min: min.min(cur), max },
                        Err(e) if pv.vols.get(&g).map(|v| v.fs == Fs::Unknown).unwrap_or(false) => {
                            // Contenuto sconosciuto: solo ingrandire.
                            let _ = e;
                            self.dialog = Dialog::Resize { guid: g, sectors: cur, min: cur, max };
                        }
                        Err(e) => self.err(format!("Non ridimensionabile: {}", e.text())),
                    }
                }
                _ => self.err("Seleziona una partizione"),
            },
            Tool::Format => match sel {
                Some(Row::Part(g)) => {
                    let name = pv.part(g).map(|p| p.name.clone()).unwrap_or_default();
                    self.dialog = Dialog::Format { guid: g, fmt: 0, name, pass: String::new(), focus: Field::Name };
                }
                _ => self.err("Seleziona una partizione"),
            },
            Tool::FirstAid => self.first_aid(),
            Tool::Init => self.dialog = Dialog::ConfirmInit,
            Tool::Undo => {
                if let Some(d) = self.disks.get_mut(self.disk) {
                    if d.ops.pop().is_some() {
                        self.info("Ultima operazione tolta dalla coda");
                    }
                }
                self.row = self.row.min(self.rows().len().saturating_sub(1));
            }
            Tool::Apply => {
                if self.cur().map(|d| d.ops.is_empty()).unwrap_or(true) {
                    self.info("Nessuna operazione in coda");
                } else {
                    self.dialog = Dialog::ConfirmApply;
                }
            }
        }
    }

    fn dialog_action(&mut self, a: Action) {
        let mut dlg = core::mem::replace(&mut self.dialog, Dialog::None);
        let mut keep = true;
        match (&mut dlg, a) {
            (_, Action::Cancel) => keep = false,
            (Dialog::New { sectors, max, .. }, Action::Size(n)) => *sectors = step(*sectors, *max, n),
            (Dialog::New { sectors, max, .. }, Action::SizeAt(f)) => *sectors = at(*max, ops::MIN_SECTORS, *max, f),
            (Dialog::Resize { sectors, min, max, .. }, Action::Size(n)) => *sectors = step(*sectors, *max, n).clamp(*min, *max),
            (Dialog::Resize { sectors, min, max, .. }, Action::SizeAt(f)) => *sectors = at(*max, *min, *max, f),
            (Dialog::New { kind, .. }, Action::NextKind) => *kind = (*kind + 1) % Kind::CHOICES.len(),
            (Dialog::New { fmt, .. } | Dialog::Format { fmt, .. }, Action::NextFormat) => *fmt = (*fmt + 1) % FORMATS.len(),
            (Dialog::New { focus, .. } | Dialog::Format { focus, .. } | Dialog::Vol { focus, .. }, Action::Focus(f)) => *focus = f,
            (Dialog::New { name, pass, focus, .. } | Dialog::Format { name, pass, focus, .. }, Action::Key(c)) => {
                let t = if *focus == Field::Name { name } else { pass };
                if t.chars().count() < 36 && !c.is_control() {
                    t.push(c);
                }
            }
            (Dialog::New { name, pass, focus, .. } | Dialog::Format { name, pass, focus, .. }, Action::Backspace) => {
                if *focus == Field::Name { name } else { pass }.pop();
            }
            (Dialog::New { first, sectors, kind, fmt, name, pass, .. }, Action::Ok) => {
                if *fmt == 1 && pass.len() < 8 {
                    self.err("La passphrase deve avere almeno 8 caratteri");
                } else {
                    let mut k = Kind::CHOICES[*kind];
                    let f = fmt_of(*fmt, name, pass);
                    if matches!(f, Format::Kintsugi { .. }) {
                        k = Kind::Kintsugi;
                    } else if matches!(f, Format::Ext4 { .. } | Format::Ext3 { .. } | Format::Ext2 { .. } | Format::Btrfs { .. } | Format::Xfs { .. }) {
                        k = Kind::Linux;
                    } else if matches!(f, Format::Fat32 { .. } | Format::ExFat { .. } | Format::Ntfs { .. } | Format::HfsPlus { .. } | Format::Apfs { .. }) && k == Kind::Kintsugi {
                        k = Kind::BasicData;
                    }
                    let g = Guid::random(&mut self.rng);
                    keep = !self.queue(Op::Create { guid: g, first: *first, sectors: *sectors, kind: k, name: name.clone(), format: f });
                }
            }
            (Dialog::Resize { guid, sectors, .. }, Action::Ok) => {
                keep = !self.queue(Op::Resize { guid: *guid, sectors: *sectors });
            }
            (Dialog::Format { guid, fmt, name, pass, .. }, Action::Ok) => {
                if *fmt == 1 && pass.len() < 8 {
                    self.err("La passphrase deve avere almeno 8 caratteri");
                } else {
                    let cur_name = self.cur().and_then(|d| d.preview().part(*guid).map(|p| p.name.clone())).unwrap_or_default();
                    let (g, f, n) = (*guid, fmt_of(*fmt, name, pass), name.clone());
                    keep = !self.queue(Op::Format { guid: g, format: f });
                    if !keep && n != cur_name {
                        self.queue(Op::Rename { guid: g, name: n });
                    }
                }
            }
            (Dialog::Vol { prot, .. }, Action::NextProtection) => *prot = (*prot + 1) % Protection::ALL.len(),
            (Dialog::Vol { name, pass, focus, .. }, Action::Key(c)) => {
                let (t, name_field) = if *focus == Field::Name { (name, true) } else { (pass, false) };
                if t.chars().count() < 36 && !c.is_control() && !(name_field && "/:,|=".contains(c)) {
                    t.push(c);
                }
            }
            (Dialog::Unlock { pass, .. }, Action::Key(c)) => {
                if pass.chars().count() < 72 && !c.is_control() {
                    pass.push(c);
                }
            }
            (Dialog::Unlock { pass, .. }, Action::Backspace) => {
                pass.pop();
            }
            (Dialog::Unlock { name, pass }, Action::Ok) => {
                if let Some(v) = self.pool.vols.iter_mut().find(|v| v.name == *name) {
                    v.locked = false;
                }
                self.pool_reqs.push(PoolReq::Unlock { name: name.clone(), passphrase: core::mem::take(pass) });
                keep = false;
            }
            (Dialog::Vol { name, pass, focus, .. }, Action::Backspace) => {
                if *focus == Field::Name { name } else { pass }.pop();
            }
            (Dialog::Vol { name, prot, pass, .. }, Action::Ok) => {
                let (n, p) = (name.trim().to_string(), Protection::ALL[*prot]);
                let passphrase = (!pass.is_empty()).then(|| pass.clone());
                let short = passphrase.as_ref().is_some_and(|s| s.chars().count() < 8);
                match self.pool.check_new(&n, p) {
                    _ if short => self.err("La passphrase deve avere almeno 8 caratteri"),
                    Ok(()) => {
                        self.pool.vols.push(PoolVol { name: n.clone(), protection: p, used: Some(0), locked: false, to: None, ..Default::default() });
                        self.vol = self.pool.vols.len() - 1;
                        let locked = if passphrase.is_some() { ", cifrato" } else { "" };
                        self.pool_reqs.push(PoolReq::NewVolume { name: n.clone(), protection: p, passphrase });
                        self.info(format!("Volume «{n}» creato{locked}: {}", p.explain(self.pool.working())));
                        keep = false;
                    }
                    Err(e) => self.err(e),
                }
            }
            (Dialog::ConfirmInit, Action::Ok) => {
                let g = Guid::random(&mut self.rng);
                if let Some(d) = self.disks.get_mut(self.disk) {
                    d.ops.clear();
                }
                self.queue(Op::NewTable { disk_guid: g });
                keep = false;
            }
            (Dialog::ConfirmApply, Action::Ok) => {
                self.apply();
                return;
            }
            (Dialog::AddDisk { choices, pick, .. }, Action::NextFormat | Action::Size(1)) => *pick = (*pick + 1) % choices.len().max(1),
            (Dialog::AddDisk { choices, pick, .. }, Action::Size(_)) => *pick = (*pick + choices.len().max(1) - 1) % choices.len().max(1),
            (Dialog::AddDisk { replace: None, to, .. }, Action::NextProtection) => {
                let v = self.pool.uses();
                *to = v[(v.iter().position(|u| u == to).unwrap_or(0) + 1) % v.len()];
            }
            (Dialog::AddDisk { choices, pick, replace, to }, Action::Ok) => {
                if let Some(&(di, g, ref label)) = choices.get(*pick) {
                    let label = label.clone();
                    let d = &mut self.disks[di];
                    // Il tipo GPT diventa Kintsugi: all'avvio il sistema ritrova il pool intero.
                    let kind = d.view.part(g).map(|p| p.kind);
                    let res = if kind == Some(Kind::Kintsugi) { Ok(()) } else { ops::apply(&d.dev, &d.view, &[Op::SetKind { guid: g, kind: Kind::Kintsugi }], &self.seed).map(|_| ()) };
                    match res {
                        Ok(()) => {
                            self.pool_reqs.push(match *replace {
                                Some(n) => PoolReq::ReplaceDisk { n, disk: di, guid: g },
                                None => match to {
                                    Use::Space => PoolReq::AddDisk { disk: di, guid: g },
                                    Use::Spare => PoolReq::AddSpare { disk: di, guid: g },
                                    Use::Fast => PoolReq::AddFast { disk: di, guid: g },
                                },
                            });
                            self.info(format!("Aggiungo al pool: {label}"));
                        }
                        Err((_, e)) => self.err(format!("Tipo della partizione non cambiato: {}", e.text())),
                    }
                }
                keep = false;
            }
            (Dialog::Protect { prot, .. }, Action::NextProtection | Action::Size(1)) => *prot = (*prot + 1) % Protection::ALL.len(),
            (Dialog::Protect { name, prot }, Action::Ok) => {
                let (p, disks) = (Protection::ALL[*prot], self.pool.working());
                if p.fit(disks) == Fit::Impossible {
                    self.err(p.explain(disks));
                } else {
                    if self.pool.vols.iter().any(|v| v.name == *name && v.to.unwrap_or(v.protection) != p) {
                        self.pool_reqs.push(PoolReq::Protect { name: name.clone(), protection: p });
                    }
                    keep = false;
                }
            }
            (Dialog::Limits { name, quota, reserve }, which @ (Action::NextFormat | Action::NextProtection)) => {
                let prot = self.pool.vols.iter().find(|v| v.name == *name).map_or(Protection::None, |v| v.to.unwrap_or(v.protection));
                let v = if which == Action::NextFormat { quota } else { reserve };
                // La taglia dopo; dopo l'ultima si torna a «nessuno».
                *v = self.pool.sizes(prot).into_iter().find(|s| *s > *v).unwrap_or(0);
            }
            (Dialog::Limits { name, quota, reserve }, Action::Ok) => {
                if *quota > 0 && *reserve > *quota {
                    self.err("Lo spazio garantito supera il limite");
                } else {
                    if self.pool.vols.iter().any(|v| v.name == *name && (v.quota, v.reserve) != (*quota, *reserve)) {
                        self.pool_reqs.push(PoolReq::Limits { name: name.clone(), quota: *quota, reserve: *reserve });
                    }
                    keep = false;
                }
            }
            (Dialog::Names { name, on }, Action::Ok) => {
                self.pool_reqs.push(PoolReq::Names { name: name.clone(), nocase: *on });
                keep = false;
            }
            (Dialog::Copies { every, .. }, Action::NextProtection) => {
                let all = Every::ALL;
                *every = all[(all.iter().position(|e| e == every).unwrap_or(0) + 1) % all.len()];
            }
            // Dopo l'ultima scelta si torna a «nessun blocco».
            (Dialog::Copies { hold, .. }, Action::NextFormat) => *hold = Every::HOLDS.into_iter().find(|h| h > hold).unwrap_or(0),
            (Dialog::Copies { name, every, hold }, Action::Ok) => {
                if self.pool.vols.iter().any(|v| v.name == *name && (v.copies.every, v.copies.hold) != (*every, *hold)) {
                    self.pool_reqs.push(PoolReq::Copies { name: name.clone(), every: *every, hold: *hold });
                }
                keep = false;
            }
            (Dialog::Cover { act, .. }, Action::NextProtection) => {
                let all = self.pool.covers();
                *act = all[(all.iter().position(|a| a == act).unwrap_or(0) + 1) % all.len()];
            }
            (Dialog::Cover { focus, .. }, Action::Focus(f)) => *focus = f,
            (Dialog::Cover { now, new, again, focus, .. }, a @ (Action::Key(_) | Action::Backspace)) => {
                let t = match focus {
                    Field::Name => now,
                    Field::Pass => new,
                    Field::Again => again,
                };
                match a {
                    Action::Key(c) if t.chars().count() < 72 && !c.is_control() => t.push(c),
                    Action::Backspace => {
                        t.pop();
                    }
                    _ => {}
                }
            }
            (Dialog::Cover { act, now, new, again, .. }, Action::Ok) => {
                if *act != Cover::Encrypt && now.is_empty() {
                    self.err("Scrivi la password di adesso");
                } else if act.renews() && new.chars().count() < 8 {
                    self.err("La password deve avere almeno 8 caratteri");
                } else if act.renews() && new != again {
                    self.err("Le due password non sono uguali");
                } else {
                    self.pool_reqs.push(PoolReq::Cover { act: *act, now: core::mem::take(now), new: core::mem::take(new) });
                    keep = false;
                }
            }
            (Dialog::Secret(_), Action::Ok) => keep = false,
            (Dialog::RemoveDev(n), Action::Ok) => {
                self.pool_reqs.push(PoolReq::RemoveDisk(*n));
                keep = false;
            }
            (Dialog::Report(_), Action::Ok) => keep = false,
            (Dialog::Repair(_, parts), Action::Ok) => {
                let parts = parts.clone();
                self.repair(&parts);
            }
            _ => {}
        }
        if keep {
            self.dialog = dlg;
        }
    }

    /// Applica la coda del disco selezionato.
    pub fn apply(&mut self) {
        self.dialog = Dialog::None;
        let mut s = self.seed.clone();
        s.extend_from_slice(&self.rng.bytes::<16>());
        let Some(d) = self.disks.get_mut(self.disk) else { return };
        let ops = core::mem::take(&mut d.ops);
        let n = ops.len();
        let res = ops::apply(&d.dev, &d.view, &ops, &s);
        let busy = d.view.busy;
        let (view, health) = View::load(&d.dev, d.view.protected.clone());
        d.view = View { busy, ..view };
        d.health = health;
        match res {
            Ok(_) => self.info(if n == 1 { "1 operazione applicata".to_string() } else { format!("{n} operazioni applicate") }),
            Err((i, e)) => {
                let d = &mut self.disks[self.disk];
                d.ops = ops[i + 1..].to_vec();
                self.err(format!("Operazione {} di {} non riuscita: {}. Le precedenti sono applicate.", i + 1, n, e.text()));
            }
        }
        self.row = self.row.min(self.rows().len().saturating_sub(1));
    }

    /// Primo soccorso: ripara la tabella dalla copia valida e verifica i volumi Kintsugi
    /// (scrub con riparazione dalle copie). Non distruttivo.
    pub fn first_aid(&mut self) {
        let Some(d) = self.disks.get_mut(self.disk) else { return };
        let mut out = vec![format!("Primo soccorso su {}", d.info.model)];
        if d.boot {
            // Solo controllo: il disco di avvio non si scrive.
            match Table::read(&d.dev) {
                Ok((_, h)) if h.ok() => out.push("Tabella delle partizioni: integra".into()),
                Ok(_) => out.push("Tabella delle partizioni: una copia è danneggiata (disco di avvio: non riparo)".into()),
                Err(_) => out.push("Disco di avvio di HaikuOS: nessuna tabella GPT, lo gestisce il caricatore".into()),
            }
            out.push("Disco di avvio: in sola lettura, nessuna modifica".into());
            self.dialog = Dialog::Report(out);
            return;
        }
        match Table::repair(&d.dev) {
            Ok(h) if h.ok() => out.push("Tabella delle partizioni: integra (due copie e MBR protettiva)".into()),
            Ok(h) => out.push(format!(
                "Tabella riparata: {}{}{}",
                if h.primary { "" } else { "copia primaria ricostruita " },
                if h.backup { "" } else { "copia di riserva ricostruita " },
                if h.protective_mbr { "" } else { "MBR protettiva riscritta" }
            )),
            Err(_) => out.push("Nessuna tabella delle partizioni leggibile".into()),
        }
        let busy = d.view.busy;
        let (view, health) = View::load(&d.dev, d.view.protected.clone());
        d.view = View { busy, ..view };
        d.health = health;
        if busy {
            out.push("Disco in uso per intero dal pool di sistema: verificato all'avvio".into());
        }
        let mut fixable = Vec::new();
        if let Some(t) = d.view.table.clone() {
            for p in &t.parts {
                let v = &d.view.vols[&p.guid];
                let label = if p.name.is_empty() { v.fs.name().to_string() } else { p.name.clone() };
                if d.view.is_protected(p.guid) {
                    out.push(format!("{label}: in uso dal sistema, verificato all'avvio"));
                    continue;
                }
                match v.fs {
                    Fs::Kintsugi => {
                        let Some(pd) = crate::probe::part_dev(&d.dev, p) else {
                            out.push(format!("{label}: partizione non allineata a 4 KiB"));
                            continue;
                        };
                        match Pool::mount(vec![Some(Box::new(pd) as Box<dyn BlockDevice>)], b"dischi") {
                            Ok(mut pool) => {
                                let s = pool.scrub();
                                let r = pool.verify();
                                match (s, r) {
                                    (Ok(s), Ok(r)) => out.push(format!(
                                        "{label}: {} blocchi verificati, {} riparati, {} persi; struttura {}",
                                        s.blocks,
                                        s.repaired,
                                        s.lost,
                                        if r.errors.is_empty() && r.free_but_used == 0 { "integra" } else { "con errori" }
                                    )),
                                    _ => out.push(format!("{label}: verifica non riuscita")),
                                }
                            }
                            Err(e) => out.push(format!("{label}: pool non montabile ({e:?})")),
                        }
                    }
                    Fs::Empty => {}
                    ref f => match crate::vols::check(&d.dev, p, f, false) {
                        Some(Ok(r)) if r.ok() => out.push(format!("{label}: {} integro", f.name())),
                        Some(Ok(r)) => {
                            out.extend(r.problems.iter().map(|x| format!("{label}: {}", x.what)));
                            if r.problems.iter().all(|x| x.fixable) {
                                fixable.push(p.guid);
                            }
                        }
                        Some(Err(e)) => out.push(format!("{label}: {} non controllabile ({e:?})", f.name())),
                        None => out.push(format!("{label}: {} (verifica non disponibile qui)", f.name())),
                    },
                }
            }
        }
        self.dialog = if fixable.is_empty() { Dialog::Report(out) } else { Dialog::Repair(out, fixable) };
    }

    fn repair(&mut self, parts: &[Guid]) {
        let Some(d) = self.disks.get_mut(self.disk) else { return };
        let mut out = vec![format!("Riparazione su {}", d.info.model)];
        for p in d.view.table.iter().flat_map(|t| &t.parts).filter(|p| parts.contains(&p.guid)) {
            let v = &d.view.vols[&p.guid];
            let label = if p.name.is_empty() { v.fs.name() } else { &p.name };
            out.push(match crate::vols::check(&d.dev, p, &v.fs, true) {
                Some(Ok(_)) => format!("{label}: riparato"),
                _ => format!("{label}: riparazione non riuscita"),
            });
        }
        self.dialog = Dialog::Report(out);
    }
}

fn step(cur: u64, max: u64, n: i32) -> u64 {
    let unit = (max / 64 / ALIGN).max(1) * ALIGN;
    let v = cur as i64 + n as i64 * unit as i64;
    (v.max(ops::MIN_SECTORS as i64) as u64).min(max) / ALIGN * ALIGN
}

fn at(span: u64, min: u64, max: u64, f: u32) -> u64 {
    let v = span as u128 * f.min(1000) as u128 / 1000;
    ((v as u64) / ALIGN * ALIGN).clamp(min, max)
}
