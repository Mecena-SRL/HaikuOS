//! Wi-Fi per Impostazioni › Rete e per il Terminale. La radio è nel kernel e lavora in secondo piano: qui le
//! si chiede un lavoro (`cerca`, `collega`, `scollega`), si ha un numero e l'esito si guarda con `esito`,
//! senza fermare la scrivania. Collegati, la password va in Password e il nome della rete nel file `Wifi`
//! della casa dell'utente: al prossimo accesso ci si ricollega da soli.
use alloc::{collections::VecDeque, format, string::String, vec::Vec};
#[cfg(not(test))]
use core::ptr::addr_of_mut;

/// Una rete vista dalla scansione.
#[derive(Clone)]
pub struct Rete {
    pub nome: String,
    pub canale: u8,
    /// Segnale in dBm.
    pub segnale: i8,
    /// Serve una password (WPA2/WPA3); false = aperta.
    pub protetta: bool,
    /// Il sistema sa collegarsi (aperta, WPA2, WPA3).
    pub ok: bool,
}

pub enum Lavoro {
    Cerca,
    Collega { nome: String, password: String },
    Scollega,
}

/// Le reti trovate (vuoto per gli altri lavori), o perché non è andata.
pub type Esito = Result<Vec<Rete>, &'static str>;

/// La rete scelta.
#[derive(PartialEq)]
pub struct Stato {
    pub rete: String,
    pub collegata: bool,
    /// La password non va più: non ci si riprova.
    pub smesso: bool,
}

impl Stato {
    pub fn testo(&self) -> &'static str {
        match (self.collegata, self.smesso) {
            (true, _) => "Collegata",
            (_, true) => "La password non va più: scegli di nuovo la rete",
            _ => "Non la trovo, continuo a cercarla",
        }
    }
}

/// La radio del kernel.
pub struct Radio {
    /// Mette in fila un lavoro e ne dà il numero, mai 0.
    pub chiedi: fn(Lavoro) -> u32,
    /// L'esito, una volta sola; `None` se non è finito.
    pub esito: fn(u32) -> Option<Esito>,
    /// La rete dell'ultima volta e la password: ci si collega appena si può.
    pub ricorda: fn(&str, &str),
    pub stato: fn() -> Option<Stato>,
}

/// Rete a cui ci si sta collegando: se va, si ricorda.
struct Voluta {
    nome: String,
    protetta: bool,
    password: String,
    now_ms: u64,
}

struct Store {
    radio: Option<&'static Radio>,
    attesi: Vec<(u32, Option<Voluta>)>,
    /// Finiti e non ancora chiesti: chi li voleva può aver chiuso la finestra.
    esiti: VecDeque<(u32, Esito)>,
    /// Rete da ritrovare al prossimo accesso, e se vuole una password.
    scelta: Option<(String, bool)>,
    dirty: bool,
}

impl Store {
    const fn new() -> Store {
        Store { radio: None, attesi: Vec::new(), esiti: VecDeque::new(), scelta: None, dirty: false }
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

/// Collega la radio del kernel.
pub fn set(r: &'static Radio) {
    store().radio = Some(r);
}

pub fn c_e() -> bool {
    store().radio.is_some()
}

fn chiedi(l: Lavoro, v: Option<Voluta>) -> u32 {
    let s = store();
    let id = s.radio.map_or(0, |r| (r.chiedi)(l));
    if id != 0 {
        s.attesi.push((id, v));
    }
    id
}

/// Cerca le reti vicine (un paio di secondi).
pub fn cerca() -> u32 {
    chiedi(Lavoro::Cerca, None)
}

/// Si collega a `r`: senza password scritta usa quella salvata.
pub fn collega(r: &Rete, scritta: &str, now_ms: u64) -> Result<u32, &'static str> {
    let password = match (r.protetta, scritta.is_empty()) {
        (false, _) => String::new(),
        (true, false) => scritta.into(),
        (true, true) => crate::password_dati::wifi_password(&r.nome).ok_or("serve la password")?,
    };
    let l = Lavoro::Collega { nome: r.nome.clone(), password: password.clone() };
    Ok(chiedi(l, Some(Voluta { nome: r.nome.clone(), protetta: r.protetta, password, now_ms })))
}

/// Lascia la rete: non ci si torna da soli finché non la si sceglie di nuovo.
pub fn scollega() -> u32 {
    let s = store();
    s.dirty |= s.scelta.take().is_some();
    chiedi(Lavoro::Scollega, None)
}

pub fn stato() -> Option<Stato> {
    store().radio.and_then(|r| (r.stato)())
}

/// Dal ciclo della scrivania: i lavori finiti si registrano anche se nessuno li guarda.
pub fn tick() {
    let s = store();
    let Some(r) = s.radio else { return };
    let mut k = 0;
    while k < s.attesi.len() {
        let Some(e) = (r.esito)(s.attesi[k].0) else {
            k += 1;
            continue;
        };
        let (id, v) = s.attesi.remove(k);
        if let (Ok(_), Some(v)) = (&e, v) {
            if v.protetta {
                crate::password_dati::wifi_save(&v.nome, &v.password, v.now_ms);
            }
            let scelta = Some((v.nome, v.protetta));
            s.dirty |= s.scelta != scelta;
            s.scelta = scelta;
        }
        if s.esiti.len() == 8 {
            s.esiti.pop_front();
        }
        s.esiti.push_back((id, e));
    }
}

/// L'esito del lavoro `id`, una volta sola; `None` se non è finito.
pub fn esito(id: u32) -> Option<Esito> {
    tick();
    let s = store();
    if s.attesi.iter().any(|a| a.0 == id) {
        return None;
    }
    let k = s.esiti.iter().position(|e| e.0 == id);
    Some(k.and_then(|k| s.esiti.remove(k)).map_or(Err("serve una chiavetta Wi-Fi"), |e| e.1))
}

pub fn scelta() -> Option<&'static str> {
    store().scelta.as_ref().map(|s| s.0.as_str())
}

/// Il file salvato (`haikuwifi1<TAB>protetta<TAB>nome`, vuoto = nessuna): la radio cerca quella rete. Se la
/// password non è più in Password, si aspetta che la persona la scriva.
pub fn load(file: &str) {
    let s = store();
    s.dirty = false;
    s.scelta = file.strip_prefix("haikuwifi1\t").and_then(|f| f.split_once('\t')).filter(|f| !f.1.is_empty()).map(|(p, n)| (n.into(), p == "1"));
    let (Some((nome, protetta)), Some(r)) = (&s.scelta, s.radio) else { return };
    let pw = if *protetta { crate::password_dati::wifi_password(nome) } else { Some(String::new()) };
    if let Some(p) = pw.filter(|p| p.is_empty() != *protetta) {
        (r.ricorda)(nome, &p);
    }
}

/// Da salvare, se è cambiata dall'ultima chiamata; vuoto = il file si toglie.
pub fn take_change() -> Option<String> {
    core::mem::take(&mut store().dirty).then(file)
}

/// Il file da salvare, com'è adesso.
pub fn file() -> String {
    store().scelta.as_ref().map_or(String::new(), |(n, p)| format!("haikuwifi1\t{}\t{n}", *p as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    std::thread_local!(static FATTI: RefCell<(u32, bool, Vec<String>)> = const { RefCell::new((0, false, Vec::new())) });

    fn finta() -> &'static Radio {
        &Radio {
            chiedi: |l| {
                FATTI.with_borrow_mut(|f| {
                    f.0 += 1;
                    f.2.push(match l {
                        Lavoro::Cerca => "cerca".into(),
                        Lavoro::Collega { nome, password } => format!("collega {nome} {password}"),
                        Lavoro::Scollega => "scollega".into(),
                    });
                    f.0
                })
            },
            esito: |id| FATTI.with_borrow(|f| f.1.then(|| if f.2[id as usize - 1].ends_with("boh") { Err("password sbagliata") } else { Ok(Vec::new()) })),
            ricorda: |n, p| FATTI.with_borrow_mut(|f| f.2.push(format!("ricorda {n} {p}"))),
            stato: || None,
        }
    }

    #[test]
    fn rete_ricordata_solo_se_va() {
        assert!(!c_e() && cerca() == 0 && esito(0).unwrap().is_err());
        set(finta());
        let pronta = |v: bool| FATTI.with_borrow_mut(|f| f.1 = v);
        let ultimo = || FATTI.with_borrow(|f| f.2.last().unwrap().clone());
        let r = |nome: &str, protetta| Rete { nome: nome.into(), canale: 1, segnale: -40, protetta, ok: true };
        assert_eq!(collega(&r("Zia", true), "", 0), Err("serve la password"));
        // Sbagliata: non si ricorda.
        let id = collega(&r("Zia", true), "boh", 0).unwrap();
        assert!(esito(id).is_none());
        pronta(true);
        assert!(esito(id).unwrap().is_err() && take_change().is_none());
        // Giusta: si ricorda anche se nessuno guarda l'esito.
        collega(&r("Zia Ada\tcasa", false), "ignorata", 0).unwrap();
        assert_eq!(ultimo(), "collega Zia Ada\tcasa ");
        tick();
        let f = take_change().unwrap();
        assert!(take_change().is_none() && scelta() == Some("Zia Ada\tcasa"));
        // Un numero già letto, o mai dato, non resta in attesa per sempre.
        assert!(esito(99).unwrap().is_err());
        scollega();
        assert_eq!((ultimo().as_str(), take_change().as_deref(), scelta()), ("scollega", Some(""), None));
        load(&f);
        assert_eq!((ultimo().as_str(), take_change()), ("ricorda Zia Ada\tcasa ", None));
        // Protetta e senza password salvata: non si prova da aperta.
        load("haikuwifi1\t1\tSconosciuta");
        assert_eq!((ultimo().as_str(), scelta()), ("ricorda Zia Ada\tcasa ", Some("Sconosciuta")));
        for x in ["", "boh", "haikuwifi1\t1\t"] {
            load(x);
            assert!(scelta().is_none());
        }
    }
}
