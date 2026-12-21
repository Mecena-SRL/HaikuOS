//! Stato dell'app e azioni dell'utente. Nessun disegno qui: `layout` traduce clic e tasti in
//! [`Action`], `draw` disegna lo stato. Tutto è testabile senza schermo.
use crate::prelude::*;

use crate::gpt::{Guid, Health, Kind, Table, ALIGN};
use crate::ops::{self, Format, Op, View};
use crate::pool::{PoolHost, PoolStatus};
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
    /// Disco di avvio del sistema: si vede ma non si tocca.
    pub boot: bool,
}

pub struct Disk {
    pub info: DiskInfo,
    pub dev: Dev,
    pub view: View,
    pub health: Option<Health>,
    pub ops: Vec<Op>,
}

impl Disk {
    pub fn new(info: DiskInfo, dev: Dev, protected: BTreeSet<Guid>) -> Disk {
        let (view, health) = View::load(&dev, protected);
        Disk { info, dev, view, health, ops: Vec::new() }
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
pub const FORMATS: [&str; 4] = ["Kintsugi", "Kintsugi cifrato", "FAT32 (compatibile)", "Nessuno"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Pass,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    None,
    New { first: u64, max: u64, sectors: u64, kind: usize, fmt: usize, name: String, pass: String, focus: Field },
    Resize { guid: Guid, sectors: u64, min: u64, max: u64 },
    Format { guid: Guid, fmt: usize, name: String, pass: String, focus: Field },
    ConfirmApply,
    ConfirmInit,
    /// Aggiungere al pool di sistema la partizione (disco, GUID).
    ConfirmAdd(usize, Guid),
    /// Togliere dal pool di sistema il disco di indice dato.
    ConfirmRemove(usize),
    /// Rapporto (primo soccorso, errori): righe di testo.
    Report(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    New,
    Delete,
    Resize,
    Format,
    AddPool,
    FirstAid,
    Init,
    Undo,
    Apply,
}

impl Tool {
    pub const ALL: [Tool; 9] = [Tool::New, Tool::Delete, Tool::Resize, Tool::Format, Tool::AddPool, Tool::FirstAid, Tool::Init, Tool::Undo, Tool::Apply];
    pub fn label(&self, compact: bool) -> &'static str {
        match (self, compact) {
            (Tool::New, false) => "+ Partizione",
            (Tool::New, true) => "+",
            (Tool::Delete, false) => "- Elimina",
            (Tool::Delete, true) => "-",
            (Tool::Resize, false) => "Ridimensiona",
            (Tool::Resize, true) => "Dim.",
            (Tool::Format, false) => "Formatta",
            (Tool::Format, true) => "Form.",
            (Tool::AddPool, false) => "Aggiungi al pool",
            (Tool::AddPool, true) => "+Pool",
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
    pub disks: Vec<Disk>,
    pub disk: usize,
    /// Pool di sistema, se il sistema ne ha montato uno.
    pub host: Option<Box<dyn PoolHost>>,
    /// Ultimo stato letto del pool.
    pub pool: Option<PoolStatus>,
    /// Si sta guardando il pool di sistema invece di un disco.
    pub pool_view: bool,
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
        _ => Format::Wipe,
    }
}

impl App {
    pub fn new(disks: Vec<Disk>, seed: &[u8]) -> App {
        App { disks, disk: 0, host: None, pool: None, pool_view: false, row: 0, dialog: Dialog::None, status: None, rng: Rng::new(seed), seed: seed.to_vec() }
    }

    /// Collega il pool di sistema montato (gestito da chi lo ha montato).
    pub fn with_pool(mut self, mut host: Box<dyn PoolHost>) -> App {
        self.pool = host.status();
        self.host = Some(host);
        self
    }

    fn refresh_pool(&mut self) {
        if let Some(h) = self.host.as_mut() {
            self.pool = h.status();
            let members = h.members();
            for d in self.disks.iter_mut() {
                if let Some(t) = &d.view.table {
                    for p in &t.parts {
                        if members.contains(&p.guid) {
                            d.view.protected.insert(p.guid);
                        }
                    }
                }
            }
        }
    }

    /// Voci della barra dei dispositivi: i dischi, più il pool di sistema se c'è.
    pub fn views(&self) -> usize {
        self.disks.len() + self.host.is_some() as usize
    }

    /// Voce selezionata nella barra dei dispositivi.
    pub fn view_index(&self) -> usize {
        if self.pool_view { self.disks.len() } else { self.disk }
    }

    /// Righe della lista nella vista attuale (partizioni o dischi del pool).
    pub fn row_count(&self) -> usize {
        if self.pool_view {
            self.pool.as_ref().map(|p| p.devices.len()).unwrap_or(0)
        } else {
            self.rows().len()
        }
    }

    pub fn cur(&self) -> Option<&Disk> {
        if self.pool_view {
            return None;
        }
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
                self.pool_view = false;
                self.row = 0;
                self.dialog = Dialog::None;
            }
            Action::SelectDisk(i) if i == self.disks.len() && self.host.is_some() => {
                self.pool_view = true;
                self.row = 0;
                self.dialog = Dialog::None;
                self.refresh_pool();
            }
            Action::SelectRow(i) if i < self.row_count() => {
                self.row = i;
                self.dialog = Dialog::None;
            }
            Action::Tool(t) => self.tool(t),
            _ => {}
        }
    }

    fn tool(&mut self, t: Tool) {
        self.dialog = Dialog::None;
        if self.pool_view {
            return self.pool_tool(t);
        }
        if t == Tool::AddPool {
            return self.add_pool_tool();
        }
        let Some(d) = self.cur() else { return };
        if d.info.boot && t != Tool::FirstAid {
            self.err("È il disco di avvio del sistema: in sola lettura");
            return;
        }
        let pv = d.preview();
        let sel = self.selected();
        if let (Tool::Delete | Tool::Resize | Tool::Format, Some(Row::Part(g))) = (t, sel) {
            if pv.protected.contains(&g) {
                self.err("Questa partizione è in uso dal sistema: non si può modificare");
                return;
            }
        }
        match t {
            Tool::AddPool => {}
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

    /// Strumenti nella vista del pool: togli disco, verifica (scrub e TRIM).
    fn pool_tool(&mut self, t: Tool) {
        let Some(p) = self.pool.clone() else {
            self.err("Nessun pool di sistema montato");
            return;
        };
        match t {
            Tool::Delete => match p.devices.get(self.row) {
                Some(d) if d.removed => self.err("Questo disco è già fuori dal pool"),
                Some(_) if p.active() < 2 => self.err("È l'unico disco del pool: non si può togliere"),
                Some(_) => self.dialog = Dialog::ConfirmRemove(self.row),
                None => self.err("Seleziona un disco del pool"),
            },
            Tool::FirstAid => {
                let h = self.host.as_mut().unwrap();
                let mut out = vec![String::from("Pool di sistema")];
                match h.scrub() {
                    Ok(r) => out.push(r),
                    Err(e) => out.push(format!("Verifica non riuscita: {e}")),
                }
                match h.trim() {
                    Ok(b) => out.push(format!("TRIM: {} di spazio libero segnalati ai dischi", ops::human(b))),
                    Err(e) => out.push(format!("TRIM non riuscito: {e}")),
                }
                self.refresh_pool();
                self.dialog = Dialog::Report(out);
            }
            Tool::AddPool | Tool::New => self.info("Per aggiungere spazio: scegli un disco, seleziona una partizione vuota e usa «Aggiungi al pool»"),
            _ => self.info("Nel pool: «Elimina» toglie un disco, «Primo soccorso» verifica e fa il TRIM"),
        }
    }

    /// «Aggiungi al pool» su una partizione vuota del disco selezionato.
    fn add_pool_tool(&mut self) {
        if self.host.is_none() {
            self.err("Nessun pool di sistema montato");
            return;
        }
        let Some(d) = self.cur() else { return };
        if d.info.boot {
            self.err("È il disco di avvio: non si usa per il pool");
            return;
        }
        if !d.ops.is_empty() {
            self.err("Prima applica o annulla le operazioni in coda di questo disco");
            return;
        }
        match self.selected() {
            Some(Row::Part(g)) => {
                let v = &d.view;
                if v.is_protected(g) {
                    self.err("Questa partizione è già in uso dal sistema");
                } else if v.vols.get(&g).map(|x| x.fs != Fs::Empty).unwrap_or(true) {
                    self.err("La partizione non è vuota: formattala come «Nessuno» prima (i dati andrebbero persi)");
                } else {
                    self.dialog = Dialog::ConfirmAdd(self.disk, g);
                }
            }
            Some(Row::Free(..)) => self.err("Crea prima una partizione nello spazio libero (formato «Nessuno»), poi aggiungila"),
            None => self.err("Seleziona una partizione vuota"),
        }
    }

    fn add_to_pool(&mut self, di: usize, g: Guid) {
        let d = &mut self.disks[di];
        let Some(p) = d.view.part(g).cloned() else { return };
        // Il tipo GPT diventa Kintsugi (così il sistema la ritrova all'avvio).
        if p.kind != Kind::Kintsugi {
            if let Err((_, e)) = ops::apply(&d.dev, &d.view, &[Op::SetKind { guid: g, kind: Kind::Kintsugi }], &self.seed) {
                self.err(format!("Tipo della partizione non cambiato: {}", e.text()));
                return;
            }
        }
        let name = format!("{} · {}", d.info.model, if p.name.is_empty() { "partizione".to_string() } else { p.name.clone() });
        let res = self.host.as_mut().unwrap().add(d.dev.clone(), &p, name);
        let d = &mut self.disks[di];
        let busy = d.view.busy;
        let (view, health) = View::load(&d.dev, d.view.protected.clone());
        d.view = View { busy, ..view };
        d.health = health;
        match res {
            Ok(()) => {
                self.refresh_pool();
                let n = self.pool.as_ref().map(|p| p.active()).unwrap_or(0);
                self.info(format!("Partizione aggiunta al pool di sistema: ora {n} dischi"));
            }
            Err(e) => self.err(format!("Non aggiunta al pool: {e}")),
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
            (Dialog::New { focus, .. } | Dialog::Format { focus, .. }, Action::Focus(f)) => *focus = f,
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
                    } else if matches!(f, Format::Fat32 { .. }) && k == Kind::Kintsugi {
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
            (Dialog::Report(_), Action::Ok) => keep = false,
            (Dialog::ConfirmAdd(di, g), Action::Ok) => {
                let (di, g) = (*di, *g);
                self.add_to_pool(di, g);
                return;
            }
            (Dialog::ConfirmRemove(i), Action::Ok) => {
                let i = *i;
                let r = self.host.as_mut().unwrap().remove(i);
                self.refresh_pool();
                match r {
                    Ok(()) => self.info("Disco tolto dal pool: i suoi dati sono stati spostati sugli altri"),
                    Err(e) => self.err(format!("Non tolto: {e}")),
                }
                return;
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
        if d.info.boot {
            // Il disco di avvio non si scrive: solo un controllo in lettura della tabella.
            out.push(match Table::read(&d.dev) {
                Ok((_, h)) if h.ok() => "Disco di avvio: tabella GPT integra (solo lettura)".into(),
                Ok(_) => "Disco di avvio: tabella GPT da riparare (non toccata: è il disco di avvio)".into(),
                Err(_) => "Disco di avvio: nessuna tabella GPT (avvio da MBR); non toccato".into(),
            });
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
                    ref f => out.push(format!("{label}: {} (verifica non disponibile qui)", f.name())),
                }
            }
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
