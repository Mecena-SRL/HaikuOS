//! VPN client (Impostazioni › Rete › VPN, comando `vpn`): una configurazione WireGuard sola, dal file
//! `.conf` del servizio. Qui stanno il testo e le scelte; il tunnel lo fa il kernel (`x86/kernel/src/vpn.rs`),
//! che guarda `gen` e dà lo stato. Il file contiene la chiave privata: il kernel lo tiene nella casa cifrata
//! dell'utente (`/Users/<nome>/Library/Vpn`), o in `/Library/Vpn` se non ci sono utenti con password.
use alloc::{format, string::String};
#[cfg(not(test))]
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use haiku_wg::conf::{parse, Conf};

pub struct Vpn {
    /// Nome del file, senza `.conf`.
    pub nome: String,
    /// Il file com'è.
    testo: String,
    pub conf: Conf,
    pub accesa: bool,
    /// Anche per le app su «Tutte» (`crate::vie`).
    pub tutto: bool,
}

struct Store {
    vpn: Option<Vpn>,
    gen: u32,
    dirty: bool,
}

#[cfg(not(test))]
fn store() -> &'static mut Store {
    static mut STORE: Store = Store { vpn: None, gen: 0, dirty: false };
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Le prove girano su più thread: a ognuna il suo.
#[cfg(test)]
fn store() -> &'static mut Store {
    std::thread_local!(static S: *mut Store = Box::into_raw(Box::new(Store { vpn: None, gen: 0, dirty: false })));
    // SAFETY: il puntatore è di questo thread e non si libera mai.
    unsafe { &mut *S.with(|s| *s) }
}

pub fn get() -> Option<&'static Vpn> {
    store().vpn.as_ref()
}

/// Cambia quando il tunnel va rifatto, acceso o spento.
pub fn gen() -> u32 {
    store().gen
}

/// Le app su «Tutte» escono dalla VPN? Vale anche mentre si ricollega: niente uscite di nascosto.
pub fn tutto() -> bool {
    get().is_some_and(|v| v.accesa && v.tutto)
}

fn cambiata() {
    let s = store();
    s.gen += 1;
    s.dirty = true;
}

/// Mette la configurazione `testo` al posto di quella di prima e la accende.
pub fn importa(nome: &str, testo: &str) -> Result<(), &'static str> {
    let conf = parse(testo)?;
    let nome: String = nome.strip_suffix(".conf").unwrap_or(nome).chars().filter(|c| !c.is_control()).take(40).collect();
    store().vpn = Some(Vpn { nome, testo: testo.into(), conf, accesa: true, tutto: false });
    cambiata();
    Ok(())
}

pub fn togli() {
    if store().vpn.take().is_some() {
        cambiata();
    }
}

pub fn accendi(on: bool) {
    if let Some(v) = store().vpn.as_mut().filter(|v| v.accesa != on) {
        v.accesa = on;
        cambiata();
    }
}

/// Solo se la VPN porta a tutta internet: con una che porta solo a casa le app resterebbero senza rete.
pub fn set_tutto(on: bool) {
    if let Some(v) = store().vpn.as_mut().filter(|v| v.conf.intera() && v.tutto != on) {
        v.tutto = on;
        store().dirty = true;
    }
}

/// File salvato: `haikuvpn1<TAB>accesa<TAB>tutto<TAB>nome`, poi il `.conf`. Vuoto o rovinato: nessuna VPN.
pub fn load(file: &str) {
    let s = store();
    s.vpn = (|| {
        let (testa, testo) = file.split_once('\n')?;
        let mut f = testa.splitn(4, '\t');
        let ok = f.next()? == "haikuvpn1";
        let (accesa, tutto, nome) = (f.next()? == "1", f.next()? == "1", f.next()?);
        let conf = parse(testo).ok().filter(|_| ok)?;
        Some(Vpn { nome: nome.into(), testo: testo.into(), tutto: tutto && conf.intera(), conf, accesa })
    })();
    s.gen += 1;
    s.dirty = false;
}

/// Da salvare, se qualcosa è cambiato dall'ultima chiamata; vuoto = il file si toglie.
pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(file)
}

/// Il file da salvare, com'è adesso.
pub fn file() -> String {
    get().map_or(String::new(), |v| format!("haikuvpn1\t{}\t{}\t{}\n{}", v.accesa as u8, v.tutto as u8, v.nome, v.testo))
}

/// Il tunnel, detto dal kernel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stato {
    /// Il kernel non sa fare tunnel (anteprime, altri kernel).
    Manca,
    Spenta,
    /// Nessuna scheda ha rete.
    SenzaRete,
    /// Il nome del server non si trova.
    SenzaServer,
    Collego,
    /// Byte ricevuti e mandati.
    Attiva(u64, u64),
}

pub type StatoFn = fn() -> Stato;
static STATO: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

pub fn set_stato(f: StatoFn) {
    STATO.store(f as *mut (), Ordering::Relaxed);
}

pub fn stato() -> Stato {
    let p = STATO.load(Ordering::Relaxed);
    if p.is_null() {
        return Stato::Manca;
    }
    // SAFETY: `p` arriva solo da `set_stato`, che vi scrive uno `StatoFn`.
    let f: StatoFn = unsafe { core::mem::transmute::<*mut (), StatoFn>(p) };
    f()
}

/// Lo stato a parole.
pub fn descrivi() -> String {
    let tr = crate::lang::tr;
    match stato() {
        Stato::Manca => tr("Su questo computer non si può accendere").into(),
        Stato::Spenta => tr("Spenta").into(),
        Stato::SenzaRete => tr("In attesa di una rete").into(),
        Stato::SenzaServer => tr("Il nome del server non si trova: riprovo").into(),
        Stato::Collego => tr("Mi collego…").into(),
        Stato::Attiva(rx, tx) => format!("{} · ↓ {} ↑ {}", tr("Collegata"), crate::fs::human_size(rx), crate::fs::human_size(tx)),
    }
}

/// Dove porta: tutta internet, o le reti del file.
pub fn dove(c: &Conf) -> String {
    if c.intera() {
        return crate::lang::tr("Porta a tutta internet").into();
    }
    let v: alloc::vec::Vec<String> = c.allowed.iter().take(3).map(|r| format!("{}/{}", crate::net::ip(r.0), r.1)).collect();
    format!("{} {}{}", crate::lang::tr("Porta a"), v.join(", "), if c.allowed.len() > 3 { "…" } else { "" })
}

#[cfg(test)]
pub(crate) const PROVA: &str = "[Interface]\nPrivateKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=\nAddress = 10.9.0.2/24\n[Peer]\nPublicKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\nAllowedIPs = 10.9.0.0/24\nEndpoint = 10.0.2.2:51820\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn importa_salva_e_rilegge() {
        assert!(get().is_none() && take_change().is_none());
        assert_eq!(importa("x.conf", "ciao"), Err("non è una configurazione WireGuard"));
        assert!(get().is_none() && take_change().is_none());
        importa("casa.conf", PROVA).unwrap();
        let g = gen();
        assert_eq!((get().unwrap().nome.as_str(), get().unwrap().accesa, tutto()), ("casa", true, false));
        assert_eq!(dove(&get().unwrap().conf), "Porta a 10.9.0.0/24");
        // Porta solo a casa: «per tutte le app» non si può.
        set_tutto(true);
        assert!(!tutto());
        importa("via", &PROVA.replace("10.9.0.0/24", "0.0.0.0/0")).unwrap();
        set_tutto(true);
        assert!(tutto() && gen() > g);
        let f = take_change().unwrap();
        assert!(take_change().is_none());
        accendi(false);
        assert!(!tutto());
        load(&f);
        assert!(tutto() && get().unwrap().nome == "via" && take_change().is_none());
        togli();
        assert_eq!(take_change().as_deref(), Some(""));
        load(&f.replace("haikuvpn1", "boh"));
        assert!(get().is_none());
    }
}
