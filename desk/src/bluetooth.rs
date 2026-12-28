//! Bluetooth per Impostazioni › Bluetooth, le Regolazioni e il Terminale. La radio, i collegamenti e le chiavi
//! sono nel kernel e vanno avanti da soli: qui si chiede (`cerca`, `abbina`, `rispondi`, `dimentica`) e si
//! guarda `stato`. Il file `/Library/Bluetooth` ha l'interruttore e i dispositivi abbinati: è del computer e
//! non dell'utente, perché con la tastiera abbinata si scrive la password per entrare.
use alloc::{format, string::String, vec::Vec};
#[cfg(not(test))]
use core::ptr::addr_of_mut;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cosa {
    Tastiera,
    Mouse,
    /// Tastiera, mouse o tutt'e due.
    Ingresso,
    /// Cuffie, casse, l'auto.
    Suono,
    Gamepad,
    /// Non dice che cos'è: si scopre abbinandolo.
    Ignoto,
    /// Non lo sappiamo ancora usare.
    Altro,
}

impl Cosa {
    pub fn nome(self) -> &'static str {
        match self {
            Cosa::Tastiera => "Tastiera",
            Cosa::Mouse => "Mouse",
            Cosa::Ingresso => "Tastiera o mouse",
            Cosa::Suono => "Cuffie o casse",
            Cosa::Gamepad => "Gamepad",
            Cosa::Ignoto => "Tipo da scoprire",
            Cosa::Altro => "Non ancora supportato",
        }
    }
}

pub type Id = [u8; 6];

/// Un dispositivo vicino o abbinato.
#[derive(Clone, Debug, PartialEq)]
pub struct Dispositivo {
    pub id: Id,
    pub nome: String,
    pub cosa: Cosa,
    pub collegato: bool,
    pub batteria: Option<u8>,
    /// Abbinato, ma ha perso la chiave: va abbinato di nuovo.
    pub da_rifare: bool,
}

impl Dispositivo {
    pub fn testo(&self) -> String {
        let tr = crate::lang::tr;
        match (self.collegato, self.da_rifare, self.batteria) {
            (true, _, Some(b)) => format!("{} · {} {b}%", tr("Collegato"), tr("batteria")),
            (true, ..) => tr("Collegato").into(),
            (_, true, _) => tr("Non ricorda più l'abbinamento: cercalo e abbinalo di nuovo").into(),
            _ => tr("Si collega da solo quando è acceso e vicino").into(),
        }
    }
}

/// Un tasto delle cuffie, o il loro volume (0-1000).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tasto {
    /// Suona o pausa.
    Suona,
    Ferma,
    Avanti,
    Indietro,
    Volume(i32),
    Muto,
}

/// A che punto è un abbinamento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passo {
    Mi,
    Lavoro,
    /// Il numero da scrivere sulla tastiera.
    Scrivi(u32),
    /// Il numero da confrontare con l'altro schermo.
    Confronta(u32),
    Fatto,
    Fallito(&'static str),
}

impl Passo {
    pub fn finito(self) -> bool {
        matches!(self, Passo::Fatto | Passo::Fallito(_))
    }

    /// Il numero in due gruppi, come si legge.
    pub fn numero(self) -> Option<String> {
        match self {
            Passo::Scrivi(n) | Passo::Confronta(n) => Some(format!("{:03} {:03}", n / 1000, n % 1000)),
            _ => None,
        }
    }

    pub fn testo(self) -> &'static str {
        match self {
            Passo::Mi => "Mi collego: tienilo acceso e vicino",
            Passo::Lavoro => "Abbinamento in corso…",
            Passo::Scrivi(_) => "Scrivi questo numero sulla tastiera nuova, poi Invio",
            Passo::Confronta(_) => "L'altro schermo mostra lo stesso numero?",
            Passo::Fatto => "Abbinato",
            Passo::Fallito(e) => e,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stato {
    pub cerca: bool,
    pub abbinati: Vec<Dispositivo>,
    /// Trovati dalla ricerca: prima quelli che sappiamo usare.
    pub vicini: Vec<Dispositivo>,
    pub abbina: Option<(String, Passo)>,
}

/// La radio del kernel.
pub struct Radio {
    /// `None` se non c'è un controller acceso.
    pub stato: fn() -> Option<Stato>,
    pub accendi: fn(bool),
    /// Comincia una ricerca (una decina di secondi).
    pub cerca: fn(),
    pub abbina: fn(&Id),
    /// Sì o no al numero; `false` negli altri momenti annulla, o toglie l'esito.
    pub rispondi: fn(bool),
    /// Collega adesso un abbinato, o lo scollega finché non lo si richiede.
    pub collega: fn(&Id, bool),
    pub dimentica: fn(&Id),
    /// I tasti premuti sulle cuffie, uno alla volta.
    pub tasto: fn() -> Option<Tasto>,
    /// Le chiavi degli abbinati, una riga l'uno, e se sono cambiate dall'ultima domanda.
    pub chiavi: fn() -> Vec<String>,
    pub cambiate: fn() -> bool,
    pub ricorda: fn(Vec<String>),
}

struct Store {
    radio: Option<&'static Radio>,
    spento: bool,
    /// Come sta la radio, per dirle solo i cambi.
    detto: bool,
    dirty: bool,
}

impl Store {
    const fn new() -> Store {
        Store { radio: None, spento: false, detto: true, dirty: false }
    }
}

#[cfg(not(test))]
fn store() -> &'static mut Store {
    static mut STORE: Store = Store::new();
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Le prove girano su più thread: a ognuna il suo.
#[cfg(test)]
fn store() -> &'static mut Store {
    std::thread_local!(static S: *mut Store = Box::into_raw(Box::new(Store::new())));
    // SAFETY: il puntatore è di questo thread e non si libera mai.
    unsafe { &mut *S.with(|s| *s) }
}

pub fn set(r: &'static Radio) {
    store().radio = Some(r);
}

pub fn acceso() -> bool {
    !store().spento && !crate::wifi::aereo()
}

/// L'interruttore. Accenderlo in aereo toglie l'uso in aereo, come per il Wi-Fi.
pub fn accendi(on: bool) {
    let s = store();
    s.dirty |= s.spento == on;
    s.spento = !on;
    if on && crate::wifi::aereo() {
        crate::wifi::in_aereo(false);
    }
    tick();
}

/// Dal ciclo della scrivania: dice alla radio se è cambiato qualcosa (anche l'uso in aereo).
pub fn tick() {
    let (s, on) = (store(), acceso());
    if s.detto != on {
        s.detto = on;
        if let Some(r) = s.radio {
            (r.accendi)(on);
        }
    }
}

pub fn stato() -> Option<Stato> {
    store().radio.and_then(|r| (r.stato)())
}

fn con(f: impl FnOnce(&'static Radio)) {
    if let Some(r) = store().radio.filter(|_| acceso()) {
        f(r);
    }
}

pub fn cerca() {
    con(|r| (r.cerca)());
}

pub fn abbina(id: &Id) {
    con(|r| (r.abbina)(id));
}

pub fn rispondi(si: bool) {
    con(|r| (r.rispondi)(si));
}

pub fn collega(id: &Id, si: bool) {
    con(|r| (r.collega)(id, si));
}

/// Anche da spento: la chiave si butta comunque.
pub fn dimentica(id: &Id) {
    if let Some(r) = store().radio {
        (r.dimentica)(id);
    }
}

pub fn tasto() -> Option<Tasto> {
    store().radio.and_then(|r| (r.tasto)())
}

/// Il file: `haikubt1<TAB>spento (0 o 1)`, poi una riga per abbinato.
pub fn load(file: &str) {
    let s = store();
    let mut righe = file.lines();
    let Some(segni) = righe.next().and_then(|l| l.strip_prefix("haikubt1\t")) else { return };
    (s.spento, s.dirty) = (segni == "1", false);
    if let Some(r) = s.radio {
        (r.ricorda)(righe.map(String::from).collect());
    }
    tick();
}

/// Da salvare, se è cambiato dall'ultima chiamata.
pub fn take_change() -> Option<String> {
    let s = store();
    let nuove = s.radio.is_some_and(|r| (r.cambiate)());
    (core::mem::take(&mut s.dirty) || nuove).then(|| {
        let mut t = format!("haikubt1\t{}\n", s.spento as u8);
        for l in s.radio.map(|r| (r.chiavi)()).unwrap_or_default() {
            t.push_str(&l);
            t.push('\n');
        }
        t
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    std::thread_local!(static FATTI: RefCell<(Vec<String>, Vec<String>)> = const { RefCell::new((Vec::new(), Vec::new())) });

    fn fatto(s: String) {
        FATTI.with_borrow_mut(|f| f.0.push(s));
    }

    #[test]
    fn interruttore_aereo_e_file() {
        static RADIO: Radio = Radio {
            stato: || Some(Stato::default()),
            accendi: |on| fatto(format!("accendi {on}")),
            cerca: || fatto("cerca".into()),
            abbina: |_| fatto("abbina".into()),
            rispondi: |s| fatto(format!("rispondi {s}")),
            collega: |_, si| fatto(format!("collega {si}")),
            dimentica: |_| fatto("dimentica".into()),
            tasto: || None,
            chiavi: || FATTI.with_borrow(|f| f.1.clone()),
            cambiate: || false,
            ricorda: |v| FATTI.with_borrow_mut(|f| f.1 = v),
        };
        let fatti = || FATTI.with_borrow_mut(|f| core::mem::take(&mut f.0).join(","));
        assert!(stato().is_none() && take_change().is_none());
        cerca();
        set(&RADIO);
        load("haikubt1\t0\nuna\ndue\tcon tab\n");
        assert_eq!((fatti().as_str(), take_change()), ("", None));
        collega(&[0; 6], false);
        accendi(false);
        accendi(false);
        cerca();
        dimentica(&[0; 6]);
        assert_eq!((fatti().as_str(), take_change().as_deref()), ("collega false,accendi false,dimentica", Some("haikubt1\t1\nuna\ndue\tcon tab\n")));
        // L'uso in aereo spegne senza cambiare la scelta; acceso a mano, finisce.
        accendi(true);
        crate::wifi::in_aereo(true);
        tick();
        assert!(!acceso());
        accendi(true);
        assert!(acceso() && !crate::wifi::aereo());
        assert_eq!(fatti(), "accendi true,accendi false,accendi true");
        load("boh");
        load("haikubt1\t1\n");
        assert!(!acceso() && FATTI.with_borrow(|f| f.1.is_empty()));
        assert_eq!(Passo::Scrivi(42).numero().as_deref(), Some("000 042"));
    }
}
