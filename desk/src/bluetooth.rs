//! Bluetooth per Impostazioni › Bluetooth, le Regolazioni e il Terminale. La radio, i collegamenti e le chiavi
//! sono nel kernel e vanno avanti da soli: qui si chiede (`cerca`, `abbina`, `rispondi`, `dimentica`) e si
//! guarda `stato`. Il file `/Library/Bluetooth` ha l'interruttore e i dispositivi abbinati: è del computer e
//! non dell'utente, perché con la tastiera abbinata si scrive la password per entrare.
#[cfg(not(test))]
use crate::apps::web::Net;
#[cfg(test)]
use tests::Net;
use alloc::{format, string::String, vec::Vec};
#[cfg(not(test))]
use core::ptr::addr_of_mut;
use web::{http::{Client, Request}, url::Url};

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

/// Un file del produttore che il controller vuole a ogni accensione (dentro linux-firmware).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File {
    pub nome: &'static str,
    pub byte: usize,
}

/// Il programma del controller che non abbiamo ancora.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programma {
    /// Chi l'ha fatto.
    pub di: &'static str,
    pub manca: Vec<File>,
    /// Mentre si scarica: quanti millesimi ci sono.
    pub arriva: Option<i32>,
    pub guasto: bool,
}

impl Programma {
    /// Che cosa si dice alla persona; `avvio`: senza, il Bluetooth non parte.
    pub fn testo(&self, avvio: bool) -> String {
        let tr = crate::lang::tr;
        match self.arriva {
            Some(m) => format!("{} {}%", tr("In arrivo:"), m / 10),
            None if self.guasto => tr("Non è arrivato: guarda la rete e riprova").into(),
            None => {
                let kb = (self.manca.iter().map(|f| f.byte).sum::<usize>() / 1000).max(1);
                format!("{} {}, {kb} kB", tr(if avvio { "Per accenderlo serve quello di" } else { "Funziona, ma va meglio con quello di" }), self.di)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stato {
    /// Il controller si sta ancora accendendo, o aspetta il suo programma: il resto è vuoto.
    pub avvio: bool,
    pub programma: Option<Programma>,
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
    /// Un file che mancava, per nome: falso se non è quello giusto.
    pub carica: fn(&str, Vec<u8>) -> bool,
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
    /// La persona ha detto di scaricare il programma del controller: si va avanti finché manca qualcosa.
    voluto: bool,
    guasto: bool,
    scarica: Option<Scarica>,
    ora: u32,
}

impl Store {
    const fn new() -> Store {
        Store { radio: None, spento: false, detto: true, dirty: false, voluto: false, guasto: false, scarica: None, ora: 0 }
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

/// Dal ciclo della scrivania, `ora` in ms: porta avanti lo scaricamento.
pub fn passo(ora: u32) {
    tick();
    let s = store();
    let dt = ora.wrapping_sub(core::mem::replace(&mut s.ora, ora));
    if s.voluto && acceso() {
        programma(s, dt);
    }
}

/// Dice alla radio se è cambiato qualcosa (anche l'uso in aereo).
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
    let s = store();
    let mut x = s.radio.and_then(|r| (r.stato)())?;
    if let Some(p) = &mut x.programma {
        p.guasto = s.guasto;
        p.arriva = s.voluto.then(|| s.scarica.as_ref().map_or(0, |c| (c.dati.len() * 1000 / c.file.byte.max(1)) as i32));
    }
    Some(x)
}

/// Da dove vengono i file: linux-firmware, sempre la stessa versione (`firmware/bluetooth/SOURCE.md`).
/// `HAIKU_PROGRAMMI` a compilazione lo sposta su un server di prova (x86/scripts/test-usb-radio.sh).
const DOVE: &str = match option_env!("HAIKU_PROGRAMMI") {
    Some(u) => u,
    None => "https://gitlab.com/kernel-firmware/linux-firmware/-/raw/b50f6f2c307df1b7338fae0122ba8fc37df819e7/",
};
const TENTATIVI: u8 = 4;

/// Un file in arrivo, a tratti per non fermare la scrivania. L'impronta la guarda il kernel.
struct Scarica {
    file: File,
    rete: Client<Net>,
    dati: Vec<u8>,
    tratto: usize,
    andati_male: u8,
}

impl Scarica {
    fn new(file: File) -> Scarica {
        Scarica { file, rete: Client::new(Net("Bluetooth")), dati: Vec::new(), tratto: 1 << 16, andati_male: 0 }
    }

    /// Un tratto, lungo quanto basta perché la scrivania (`dt` ms dall'ultimo passo) resti sciolta. `Some`:
    /// arrivato, o niente da fare.
    fn passo(&mut self, dt: u32) -> Option<Option<Vec<u8>>> {
        self.tratto = (if dt > 160 { self.tratto / 2 } else if dt < 80 { self.tratto * 2 } else { self.tratto }).clamp(1 << 14, 1 << 18);
        let (da, a) = (self.dati.len(), (self.dati.len() + self.tratto).min(self.file.byte));
        let mut r = Request::get(Url::parse(&format!("{DOVE}{}", self.file.nome)).ok()?);
        r.headers.set("Range", &format!("bytes={da}-{}", a - 1));
        r.headers.set("Accept-Encoding", "identity");
        match self.rete.send(r) {
            Ok(r) if r.status == 206 && r.body.len() == a - da => {
                self.dati.extend(r.body);
                self.andati_male = 0;
                (a == self.file.byte).then(|| Some(core::mem::take(&mut self.dati)))
            }
            _ => {
                self.andati_male += 1;
                (self.andati_male == TENTATIVI).then_some(None)
            }
        }
    }
}

/// Sì, scarica il programma del controller.
pub fn scarica() {
    con(|_| (store().voluto, store().guasto) = (true, false));
}

fn programma(s: &mut Store, dt: u32) {
    let Some(r) = s.radio else { return };
    let x = (r.stato)();
    // Arrivato un file può volerne un altro: si smette quando è acceso, o se n'è andato.
    let Some(f) = x.as_ref().and_then(|x| x.programma.as_ref()).and_then(|p| p.manca.first()) else {
        s.scarica = None;
        s.voluto = x.is_some_and(|x| x.avvio);
        return;
    };
    let c = match &mut s.scarica {
        Some(c) if c.file == *f => c,
        c => c.insert(Scarica::new(*f)),
    };
    if let Some(b) = c.passo(dt) {
        s.scarica = None;
        if !b.is_some_and(|b| (r.carica)(f.nome, b)) {
            (s.voluto, s.guasto) = (false, true);
        }
    }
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
            carica: |_, _| true,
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

    use web::http::{Connector, HttpError, Stream};

    /// La rete di queste prove: il primo collegamento cade.
    pub struct Net(pub &'static str);
    impl Connector for Net {
        fn connect(&mut self, _: &str, _: u16, _: bool) -> Result<Box<dyn Stream>, HttpError> {
            if core::mem::take(&mut self.0).is_empty() { Ok(Box::new(Server(Vec::new(), 0))) } else { Err(HttpError::UnexpectedEof) }
        }
    }
    struct Server(Vec<u8>, usize);
    impl Stream for Server {
        fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
            let t = std::str::from_utf8(d).unwrap();
            assert!(t.contains("intel/ibt-19-0-4.sfi HTTP"), "{t}");
            let (a, b) = t.split_once("bytes=").unwrap().1.split_once("\r\n").unwrap().0.split_once('-').unwrap();
            let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
            (self.0, self.1) = (format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\r\n", b + 1 - a).into_bytes(), 0);
            self.0.extend((a..=b).map(|i| (i % 251) as u8));
            Ok(())
        }
        fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
            let n = b.len().min(self.0.len() - self.1);
            b[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }

    /// Il file che manca arriva a tratti, dopo un tratto perso; poi il controller parte. Uno sbagliato si dice.
    #[test]
    fn programma_dalla_rete() {
        const DATI: usize = 300_000;
        const F: File = File { nome: "intel/ibt-19-0-4.sfi", byte: DATI };
        std::thread_local!(static MANCA: RefCell<(bool, bool)> = const { RefCell::new((true, false)) });
        static RADIO: Radio = Radio {
            stato: || {
                let manca = MANCA.with_borrow(|m| m.0);
                Some(Stato { avvio: manca, programma: manca.then(|| Programma { di: "Intel", manca: vec![F], ..Programma::default() }), ..Stato::default() })
            },
            accendi: |_| {},
            cerca: || {},
            abbina: |_| {},
            rispondi: |_| {},
            collega: |_, _| {},
            dimentica: |_| {},
            carica: |n, b| MANCA.with_borrow_mut(|m| {
                let ok = m.1 && n == F.nome && b.len() == DATI && b.iter().enumerate().all(|(i, x)| *x == (i % 251) as u8);
                m.0 = !ok;
                ok
            }),
            chiavi: Vec::new,
            cambiate: || false,
            ricorda: |_| {},
        };
        set(&RADIO);
        let testo = || stato().unwrap().programma.map(|p| p.testo(true));
        passo(10);
        assert_eq!(testo().as_deref(), Some("Per accenderlo serve quello di Intel, 300 kB"));
        for buono in [false, true] {
            MANCA.with_borrow_mut(|m| m.1 = buono);
            scarica();
            assert_eq!(testo().as_deref(), Some("In arrivo: 0%"));
            let mut giri = 0;
            while store().voluto && giri < 40 {
                giri += 1;
                passo(10 + giri * 20);
            }
            assert!((3..40).contains(&giri), "{giri}");
            assert_eq!(testo().as_deref(), if buono { None } else { Some("Non è arrivato: guarda la rete e riprova") });
        }
    }
}
