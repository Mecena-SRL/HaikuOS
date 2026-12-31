//! Il compositore: dai descrittori a un piano di atomi, interfaccia per interfaccia.
//! Per ogni funzione prova le combinazioni in ordine di preferenza (come le varianti del profilo
//! macchina) e tiene la prima che (1) usa solo atomi che la piattaforma sa eseguire e (2) è
//! completa: ogni capacità richiesta è fornita da un atomo precedente. Altrimenti la funzione
//! resta spenta, con il motivo (fail closed). Nessun I/O.

use crate::atom::{self, AtomId, Cap};
use crate::desc::{Config, Device, Endpoint, Interface, Transfer};

pub const MAX_STEPS: usize = 12;
pub const MAX_UNITS: usize = 8;

/// Un passo del piano: un atomo, legato a un endpoint se è un trasporto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub atom: AtomId,
    pub ep: Option<Endpoint>,
}

/// Cosa fa la funzione, per il log e il registro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    Keyboard,
    Mouse,
    Hid,
    MassStorage,
    Serial,
    Hub,
    Audio,
    Video,
    Printer,
    Images,
    Adb,
    Vendor,
    /// Classe standard senza atomo proprio: si espone grezza.
    Other(u8),
}

impl Function {
    pub fn name(&self) -> &'static str {
        match self {
            Function::Keyboard => "tastiera",
            Function::Mouse => "mouse",
            Function::Hid => "HID",
            Function::MassStorage => "mass storage",
            Function::Serial => "seriale",
            Function::Hub => "hub",
            Function::Audio => "audio",
            Function::Video => "video",
            Function::Printer => "stampante",
            Function::Images => "immagini",
            Function::Adb => "ADB",
            Function::Vendor => "vendor",
            Function::Other(c) => class_name(*c),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Piano completo: si può attivare.
    Ready,
    /// Riconosciuto e descritto, non attivato.
    RecognizedOnly,
    /// Manca una capacità richiesta (descrittore incompleto o endpoint assente).
    Missing(Cap),
    /// Serve un atomo che la piattaforma non sa eseguire.
    NotAvailable(AtomId),
    /// Variante della classe senza atomo (es. mass storage UAS).
    Unsupported(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Prima interfaccia e quante ne usa la funzione (es. CDC: controllo + dati).
    pub iface: u8,
    pub count: u8,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub function: Function,
    pub steps: [Step; MAX_STEPS],
    pub n: u8,
    pub status: Status,
}

impl Unit {
    pub fn steps(&self) -> &[Step] {
        &self.steps[..self.n as usize]
    }
    /// Endpoint legato al primo trasporto di quel tipo.
    pub fn ep(&self, a: AtomId) -> Option<Endpoint> {
        self.steps().iter().find(|s| s.atom == a).and_then(|s| s.ep)
    }
    pub fn has(&self, a: AtomId) -> bool {
        self.steps().iter().any(|s| s.atom == a)
    }
    /// Atomo di classe (l'ultimo che non è un trasporto né un descrittore).
    pub fn class_atom(&self) -> Option<AtomId> {
        self.steps().iter().rev().map(|s| s.atom).find(|&a| matches!(atom::get(a).layer, atom::Layer::Class | atom::Layer::Raw))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub units: [Option<Unit>; MAX_UNITS],
    pub n: u8,
    /// Interfacce oltre lo spazio del piano (non pianificate).
    pub skipped: u8,
}

impl Plan {
    pub fn units(&self) -> impl Iterator<Item = &Unit> {
        self.units[..self.n as usize].iter().flatten()
    }
    pub fn ready(&self) -> impl Iterator<Item = &Unit> {
        self.units().filter(|u| u.status == Status::Ready)
    }
}

/// Verifica: ogni atomo trova le sue richieste fornite da un passo precedente.
/// `Err` con la prima capacità mancante.
pub fn verify(steps: &[Step]) -> Result<(), Cap> {
    for (i, s) in steps.iter().enumerate() {
        for r in atom::get(s.atom).requires {
            if !steps[..i].iter().any(|p| atom::get(p.atom).provides.contains(r)) {
                return Err(*r);
            }
        }
    }
    Ok(())
}

struct Cand {
    steps: [Step; MAX_STEPS],
    n: usize,
    overflow: bool,
}

impl Cand {
    fn new() -> Cand {
        let mut c = Cand { steps: [Step { atom: AtomId::Control, ep: None }; MAX_STEPS], n: 0, overflow: false };
        c.push(AtomId::Control, None);
        c
    }
    fn push(&mut self, atom: AtomId, ep: Option<Endpoint>) {
        if self.n == MAX_STEPS {
            self.overflow = true;
            return;
        }
        self.steps[self.n] = Step { atom, ep };
        self.n += 1;
    }
    fn ep(&mut self, e: Option<Endpoint>) {
        if let Some(e) = e {
            self.push(atom::transport(&e), Some(e));
        }
    }
    fn eps(&mut self, eps: &[Endpoint]) {
        for e in eps {
            if !self.steps[..self.n].iter().any(|s| s.ep.is_some_and(|x| x.addr == e.addr)) {
                self.ep(Some(*e));
            }
        }
    }
    /// Esito della candidata con gli atomi disponibili.
    fn check(&self, available: &[AtomId]) -> Status {
        if self.overflow {
            return Status::Unsupported("troppi endpoint per il piano");
        }
        let steps = &self.steps[..self.n];
        // Solo riconosciuto: non si attiva nulla, quindi conta che sia completo, non che la
        // piattaforma sappia eseguirne i trasporti.
        let recognize = steps.iter().any(|s| atom::get(s.atom).recognize_only);
        if !recognize {
            if let Some(s) = steps.iter().find(|s| !available.contains(&s.atom)) {
                return Status::NotAvailable(s.atom);
            }
        }
        match verify(steps) {
            Err(c) => Status::Missing(c),
            Ok(()) if recognize => Status::RecognizedOnly,
            Ok(()) => Status::Ready,
        }
    }
}

fn hid_cands(i: &Interface) -> [(Option<AtomId>, Function); 2] {
    match (i.sub, i.proto) {
        (1, 1) => [(Some(AtomId::HidBootKeyboard), Function::Keyboard), (Some(AtomId::HidReport), Function::Hid)],
        (1, 2) => [(Some(AtomId::HidBootMouse), Function::Mouse), (Some(AtomId::HidReport), Function::Hid)],
        _ => [(Some(AtomId::HidReport), Function::Hid), (None, Function::Hid)],
    }
}

/// Atomo per le classi che usano solo endpoint bulk, dalla terna classe/sottoclasse/protocollo.
fn bulk_class(i: &Interface) -> Option<(AtomId, Function)> {
    match (i.class, i.sub, i.proto) {
        (0x07, 0x01, 0x04) => Some((AtomId::IppUsb, Function::Printer)),
        (0x07, 0x01, 0x01..=0x02) => Some((AtomId::Printer, Function::Printer)),
        (0x06, 0x01, 0x01) => Some((AtomId::Ptp, Function::Images)),
        (0xFF, 0x42, 0x01) => Some((AtomId::Adb, Function::Adb)),
        _ => None,
    }
}

/// Nome della classe USB (per il log; non decide nulla).
pub fn class_name(c: u8) -> &'static str {
    match c {
        0x01 => "audio",
        0x02 => "CDC",
        0x03 => "HID",
        0x05 => "fisica",
        0x06 => "immagini",
        0x07 => "stampante",
        0x08 => "mass storage",
        0x09 => "hub",
        0x0A => "dati CDC",
        0x0B => "smart card",
        0x0D => "sicurezza contenuti",
        0x0E => "video",
        0x0F => "salute",
        0x10 => "audio/video",
        0x11 => "billboard",
        0x12 => "USB-C bridge",
        0xDC => "diagnostica",
        0xE0 => "wireless",
        0xEF => "varie",
        0xFE => "applicazione",
        0xFF => "vendor",
        _ => "sconosciuta",
    }
}

/// Interfacce della stessa funzione per audio e video: l'IAD che contiene `n`, o in mancanza
/// le interfacce contigue della stessa classe.
fn group(cfg: &Config, first: &Interface) -> (u8, u8) {
    if let Some(a) = cfg.assocs().iter().find(|a| first.number >= a.first && first.number < a.first.saturating_add(a.count)) {
        return (a.first, a.count);
    }
    let mut count = 1u8;
    while cfg.get(first.number.saturating_add(count), 0).is_some_and(|i| i.class == first.class) {
        count += 1;
    }
    (first.number, count)
}

/// Endpoint di tutte le impostazioni alternative delle interfacce `first..first+count`.
fn all_alt_eps(c: &mut Cand, cfg: &Config, first: u8, count: u8) {
    for i in cfg.all().iter().filter(|i| i.number >= first && i.number < first.saturating_add(count)) {
        c.eps(i.endpoints());
    }
}

/// Il piano del dispositivo. `available` = atomi che la piattaforma sa eseguire.
pub fn compose(_dev: &Device, cfg: &Config, available: &[AtomId]) -> Plan {
    let mut plan = Plan { units: [None; MAX_UNITS], n: 0, skipped: 0 };
    let mut used = [false; 256];
    for i in cfg.primary() {
        if used[i.number as usize] {
            continue;
        }
        let mut count = 1u8;
        let mut tries: [Option<(Cand, Function)>; 2] = [None, None];
        match i.class {
            0x03 => {
                for (k, (a, f)) in hid_cands(i).into_iter().enumerate() {
                    let Some(a) = a else { continue };
                    let mut c = Cand::new();
                    c.ep(i.find(Transfer::Interrupt, true));
                    if i.hid_report_len.is_some() {
                        c.push(AtomId::HidDesc, None);
                    }
                    if i.sub == 1 {
                        c.push(AtomId::BootSubclass, None);
                    }
                    c.push(a, None);
                    tries[k] = Some((c, f));
                }
            }
            0x08 => {
                let mut c = Cand::new();
                // UAS, se c'è in una delle impostazioni, poi Bulk-Only.
                if let Some(t) = crate::uas::Tubes::find(cfg, i.number) {
                    let mut c = Cand::new();
                    c.eps(&[t.cmd, t.status, t.data_in, t.data_out]);
                    c.push(AtomId::Uas, None);
                    c.push(AtomId::Scsi, None);
                    tries[0] = Some((c, Function::MassStorage));
                }
                if i.sub == 0x06 && i.proto == 0x50 {
                    c.ep(i.find(Transfer::Bulk, true));
                    c.ep(i.find(Transfer::Bulk, false));
                    c.push(AtomId::MscBot, None);
                    c.push(AtomId::Scsi, None);
                    tries[1] = Some((c, Function::MassStorage));
                } else if tries[0].is_none() {
                    let why = match i.proto {
                        0x62 => "mass storage UAS: tubi mancanti",
                        0x00 | 0x01 => "mass storage CBI: atomo assente",
                        _ => "mass storage: solo SCSI su Bulk-Only",
                    };
                    push(&mut plan, unit(i, 1, Function::MassStorage, &c, Status::Unsupported(why)));
                    continue;
                }
            }
            0x02 if i.sub == 0x02 && i.proto != 0xFF => {
                let mut c = Cand::new();
                c.ep(i.find(Transfer::Interrupt, true));
                let data = match i.cdc_union {
                    Some((ctl, d)) if ctl == i.number => {
                        c.push(AtomId::CdcUnionDesc, None);
                        cfg.get(d, 0)
                    }
                    _ => cfg.get(i.number.saturating_add(1), 0).filter(|d| d.class == 0x0A),
                };
                if let Some(d) = data {
                    c.ep(d.find(Transfer::Bulk, true));
                    c.ep(d.find(Transfer::Bulk, false));
                    used[d.number as usize] = true;
                    count = if d.number == i.number.saturating_add(1) { 2 } else { 1 };
                }
                c.push(AtomId::CdcAcm, None);
                tries[0] = Some((c, Function::Serial));
            }
            0x02 => {
                // Altre sottoclassi CDC (rete ECM/NCM...) e ACM con protocollo vendor (RNDIS):
                // niente atomo qui.
                if let Some((_, d)) = i.cdc_union {
                    used[d as usize] = true;
                }
                push(&mut plan, unit(i, 1, Function::Other(0x02), &Cand::new(), Status::Unsupported("CDC: sottoclasse senza atomo")));
                continue;
            }
            0x09 => {
                let mut c = Cand::new();
                c.ep(i.find(Transfer::Interrupt, true));
                c.push(AtomId::Hub, None);
                tries[0] = Some((c, Function::Hub));
            }
            0x01 | 0x0E => {
                let (first, n) = group(cfg, i);
                let mut c = Cand::new();
                all_alt_eps(&mut c, cfg, first, n);
                let (a, f) = if i.class == 0x01 { (AtomId::Audio, Function::Audio) } else { (AtomId::Video, Function::Video) };
                c.push(a, None);
                for k in first..first.saturating_add(n) {
                    used[k as usize] = true;
                }
                count = n;
                tries[0] = Some((c, f));
            }
            _ => {
                // Vendor o classe senza atomo: solo endpoint e descrittori, senza inventare significati.
                // Se la terna è nota si prova prima l'atomo della famiglia; il grezzo è il ripiego
                // quando la piattaforma non sa eseguirlo o manca un endpoint.
                if let Some((a, f)) = bulk_class(i) {
                    let mut c = Cand::new();
                    c.eps(i.endpoints());
                    c.push(a, None);
                    tries[0] = Some((c, f));
                }
                let mut c = Cand::new();
                c.eps(i.endpoints());
                c.push(AtomId::Raw, None);
                let f = if i.class == 0xFF { Function::Vendor } else { Function::Other(i.class) };
                tries[1] = Some((c, f));
            }
        }
        used[i.number as usize] = true;
        // Prima candidata che va; se nessuna, il motivo della preferita.
        let mut chosen: Option<Unit> = None;
        for (c, f) in tries.iter().flatten() {
            let st = c.check(available);
            let u = unit(i, count, *f, c, st);
            if matches!(st, Status::Ready | Status::RecognizedOnly) {
                chosen = Some(u);
                break;
            }
            chosen.get_or_insert(u);
        }
        if let Some(u) = chosen {
            push(&mut plan, u);
        }
    }
    plan
}

fn unit(i: &Interface, count: u8, function: Function, c: &Cand, status: Status) -> Unit {
    Unit { iface: i.number, count, class: i.class, sub: i.sub, proto: i.proto, function, steps: c.steps, n: c.n as u8, status }
}

fn push(p: &mut Plan, u: Unit) {
    if (p.n as usize) < MAX_UNITS {
        p.units[p.n as usize] = Some(u);
        p.n += 1;
    } else {
        p.skipped = p.skipped.saturating_add(1);
    }
}
