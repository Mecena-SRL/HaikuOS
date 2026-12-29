//! Stato della rete per le Impostazioni (Carta e luce, fase 4): il kernel dà l'elenco delle schede
//! con un indirizzo, come `apps::web::set_net` dà le connessioni. Senza kernel l'elenco è vuoto.
use alloc::{string::String, vec::Vec};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Una scheda di rete con l'indirizzo ottenuto (DHCP).
pub struct Scheda {
    pub nome: String,
    pub ip: [u8; 4],
    pub router: Option<[u8; 4]>,
    pub dns: Option<[u8; 4]>,
    /// Si può scrivere l'indirizzo a mano (non è il tunnel di una VPN).
    pub mano: bool,
}

/// Indirizzo scritto a mano per una scheda: vince sul DHCP.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mano {
    pub ip: [u8; 4],
    pub prefix: u8,
    pub router: Option<[u8; 4]>,
    pub dns: Option<[u8; 4]>,
}

impl Mano {
    /// «192.168.1.50/24 192.168.1.1 9.9.9.9»: indirizzo (senza barra vale /24), router e DNS se ci sono.
    pub fn leggi(t: &str) -> Option<Mano> {
        let quad = |t: &str| -> Option<[u8; 4]> {
            let mut p = t.split('.').map(|n| n.parse().ok());
            let a = [p.next()??, p.next()??, p.next()??, p.next()??];
            p.next().is_none().then_some(a)
        };
        let mut w = t.split_whitespace();
        let primo = w.next()?;
        let (a, p) = primo.split_once('/').unwrap_or((primo, "24"));
        let prefix = p.parse().ok().filter(|p| (1..=32).contains(p))?;
        let ip = quad(a).filter(|a| *a != [0; 4])?;
        let router = match w.next() { Some(r) => Some(quad(r)?), None => None };
        let dns = match w.next() { Some(r) => Some(quad(r)?), None => None };
        w.next().is_none().then_some(Mano { ip, prefix, router, dns })
    }
    pub fn riga(&self) -> String {
        let mut t = alloc::format!("{}/{}", ip(self.ip), self.prefix);
        for a in [self.router, self.dns].into_iter().flatten() {
            t = alloc::format!("{t} {}", ip(a));
        }
        t
    }
}

struct Store {
    schede: Vec<(String, Mano)>,
    dirty: bool,
    giro: u32,
}

#[cfg(not(test))]
fn store() -> &'static mut Store {
    static mut STORE: Store = Store { schede: Vec::new(), dirty: false, giro: 0 };
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *core::ptr::addr_of_mut!(STORE) }
}

/// Le prove girano su più thread: a ognuna il suo.
#[cfg(test)]
fn store() -> &'static mut Store {
    std::thread_local!(static S: *mut Store = Box::into_raw(Box::new(Store { schede: Vec::new(), dirty: false, giro: 0 })));
    // SAFETY: il puntatore è di questo thread e non si libera mai.
    unsafe { &mut *S.with(|s| *s) }
}

/// L'indirizzo a mano della scheda, o `None` se lo chiede lei (DHCP).
pub fn manuale(nome: &str) -> Option<Mano> {
    store().schede.iter().find(|s| s.0 == nome).map(|s| s.1)
}

pub fn set_manuale(nome: &str, m: Option<Mano>) {
    let s = store();
    s.schede.retain(|x| x.0 != nome);
    s.schede.extend(m.map(|m| (nome.into(), m)));
    (s.dirty, s.giro) = (true, s.giro.wrapping_add(1));
}

/// Cambia a ogni scelta nuova: il kernel la mette sulle schede.
pub fn giro() -> u32 {
    store().giro
}

/// Testo di `/Library/NetworkAddresses` (nome, tab, riga); le righe rovinate si saltano.
pub fn load(text: &str) {
    let s = store();
    s.schede = text.lines().filter_map(|l| l.split_once('\t').and_then(|(n, r)| Some((n.into(), Mano::leggi(r)?)))).collect();
    (s.dirty, s.giro) = (false, s.giro.wrapping_add(1));
}

/// Testo da salvare, se qualcosa è cambiato dall'ultima chiamata.
pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.schede.iter().map(|(n, m)| alloc::format!("{n}\t{}\n", m.riga())).collect())
}

pub type StatoFn = fn() -> Vec<Scheda>;

static STATO: AtomicPtr<()> = AtomicPtr::new(null_mut());

/// Collega l'elenco delle schede del kernel.
pub fn set_stato(f: StatoFn) {
    STATO.store(f as *mut (), Ordering::Relaxed);
}

/// Schede con un indirizzo, o nessuna se il kernel non le dà.
pub fn schede() -> Vec<Scheda> {
    let p = STATO.load(Ordering::Relaxed);
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: `p` arriva solo da `set_stato`, che vi scrive uno `StatoFn`.
    let f: StatoFn = unsafe { core::mem::transmute::<*mut (), StatoFn>(p) };
    f()
}

/// Una scheda vista dalla rete unica (fusione nel kernel, docs/rete-fusione.md).
pub struct Via {
    pub nome: String,
    /// «cavo», «Wi-Fi», «USB», «cellulare», «tunnel».
    pub tipo: &'static str,
    /// Riceve connessioni nuove (indirizzo e gateway che risponde).
    pub sana: bool,
    /// Ritardo verso il gateway (ms), 0 = non ancora misurato.
    pub ritardo_ms: u32,
    /// Byte/s ora e capacità stimata.
    pub velocita: u64,
    pub capacita: u64,
    /// Connessioni aperte su questa scheda.
    pub flussi: u32,
}

pub type FusioneFn = fn() -> Vec<Via>;
pub type SenzaDriverFn = fn() -> Vec<String>;

static FUSIONE: AtomicPtr<()> = AtomicPtr::new(null_mut());
static SENZA: AtomicPtr<()> = AtomicPtr::new(null_mut());

/// Collega lo stato della rete unica e l'elenco delle schede senza driver del kernel.
pub fn set_fusione(f: FusioneFn, senza: SenzaDriverFn) {
    FUSIONE.store(f as *mut (), Ordering::Relaxed);
    SENZA.store(senza as *mut (), Ordering::Relaxed);
}

/// Schede della rete unica (vuoto senza kernel).
pub fn fusione() -> Vec<Via> {
    let p = FUSIONE.load(Ordering::Relaxed);
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: `p` arriva solo da `set_fusione`, che vi scrive un `FusioneFn`.
    let f: FusioneFn = unsafe { core::mem::transmute::<*mut (), FusioneFn>(p) };
    f()
}

/// Schede di rete trovate senza driver, con la famiglia e cosa manca.
pub fn senza_driver() -> Vec<String> {
    let p = SENZA.load(Ordering::Relaxed);
    if p.is_null() {
        return Vec::new();
    }
    // SAFETY: `p` arriva solo da `set_fusione`, che vi scrive un `SenzaDriverFn`.
    let f: SenzaDriverFn = unsafe { core::mem::transmute::<*mut (), SenzaDriverFn>(p) };
    f()
}

/// I tipi di `Via`, nell'ordine in cui passano per indice nel testo qui sotto.
const TIPI: [&str; 5] = ["cavo", "Wi-Fi", "USB", "cellulare", "tunnel"];

/// Stato di rete e VPN come testo, dal kernel alla scrivania fuori (`da_testo` lo rilegge).
pub fn in_testo(schede: &[Scheda], vie: &[Via], senza: &[String], vpn: crate::vpn::Stato) -> String {
    use crate::vpn::Stato as V;
    let hex = |a: Option<[u8; 4]>| a.map_or_else(|| String::from("-"), |a| alloc::format!("{:x}", u32::from_be_bytes(a)));
    let (v, rx, tx) = match vpn {
        V::Manca => (0, 0, 0),
        V::Spenta => (1, 0, 0),
        V::SenzaRete => (2, 0, 0),
        V::SenzaServer => (3, 0, 0),
        V::Collego => (4, 0, 0),
        V::Attiva(rx, tx) => (5, rx, tx),
    };
    let mut t = alloc::format!("P\t{v}\t{rx}\t{tx}\n");
    for s in schede {
        t += &alloc::format!("S\t{}\t{}\t{}\t{}\t{}\n", s.nome, hex(Some(s.ip)), hex(s.router), hex(s.dns), s.mano as u8);
    }
    for f in vie {
        let tipo = TIPI.iter().position(|&x| x == f.tipo).unwrap_or(0);
        t += &alloc::format!("V\t{}\t{tipo}\t{}\t{}\t{}\t{}\t{}\n", f.nome, f.sana as u8, f.ritardo_ms, f.velocita, f.capacita, f.flussi);
    }
    for d in senza {
        t += &alloc::format!("D\t{d}\n");
    }
    t
}

/// (schede, rete unica, senza driver, VPN); le righe rovinate si saltano.
pub fn da_testo(t: &str) -> (Vec<Scheda>, Vec<Via>, Vec<String>, crate::vpn::Stato) {
    use crate::vpn::Stato as V;
    let (mut schede, mut vie, mut senza, mut vpn) = (Vec::new(), Vec::new(), Vec::new(), V::Manca);
    let ip = |x: &str| u32::from_str_radix(x, 16).ok().map(u32::to_be_bytes);
    for r in t.lines() {
        let c: Vec<&str> = r.split('\t').collect();
        let n = |i: usize| c.get(i).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0);
        match c[..] {
            ["P", v, ..] => vpn = [V::Manca, V::Spenta, V::SenzaRete, V::SenzaServer, V::Collego].get(v.parse().unwrap_or(0)).copied().unwrap_or(V::Attiva(n(2), n(3))),
            ["S", nome, a, router, dns, _] => schede.push(Scheda { nome: nome.into(), ip: ip(a).unwrap_or_default(), router: ip(router), dns: ip(dns), mano: n(5) != 0 }),
            ["V", nome, ..] => vie.push(Via { nome: nome.into(), tipo: TIPI.get(n(2) as usize).copied().unwrap_or("cavo"), sana: n(3) != 0, ritardo_ms: n(4) as u32, velocita: n(5), capacita: n(6), flussi: n(7) as u32 }),
            ["D", d] => senza.push(d.into()),
            _ => {}
        }
    }
    (schede, vie, senza, vpn)
}

/// Velocità leggibile da byte/s: «12,5 Mbit/s» sotto i 100, poi intera.
pub fn mbit(bps: u64) -> String {
    let k = bps * 8 / 100_000;
    if k >= 1000 {
        alloc::format!("{} Mbit/s", k / 10)
    } else {
        alloc::format!("{},{} Mbit/s", k / 10, k % 10)
    }
}

/// Riepilogo della rete unica: «3 schede · 200,0 Mbit/s stimati», `None` se meno di due sane.
pub fn riepilogo(vie: &[Via]) -> Option<String> {
    let sane: Vec<&Via> = vie.iter().filter(|v| v.sana).collect();
    if sane.len() < 2 {
        return None;
    }
    let cap: u64 = sane.iter().map(|v| v.capacita).sum();
    let flussi: u32 = vie.iter().map(|v| v.flussi).sum();
    Some(alloc::format!("{} schede insieme · {} · {} connessioni", sane.len(), mbit(cap), flussi))
}

/// Riga di una scheda: «igb · cavo · 3 ms · 1,2 di 100 Mbit/s · 2 conn.» (o «ferma»).
pub fn descrivi(v: &Via) -> String {
    if !v.sana {
        return alloc::format!("{} · {} · ferma", v.nome, v.tipo);
    }
    let rit = if v.ritardo_ms > 0 { alloc::format!(" · {} ms", v.ritardo_ms) } else { String::new() };
    let cap = mbit(v.capacita);
    let ora = mbit(v.velocita);
    let ora = ora.trim_end_matches(" Mbit/s");
    alloc::format!("{} · {}{} · {} di {} · {} conn.", v.nome, v.tipo, rit, ora, cap, v.flussi)
}

/// «a.b.c.d».
pub fn ip(a: [u8; 4]) -> String {
    alloc::format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}

/// HaikuNet (Server › Accesso remoto): abbinamento e NAS fidati, dal kernel (`x86/kernel/src/hnet.rs`).
pub struct Hnet {
    /// Il NAS che aspetta di essere abbinato: nome dichiarato e codice a 6 cifre.
    pub pending: fn() -> Option<(String, u32)>,
    /// Il codice coincide sui due schermi: abbina.
    pub approve: fn(u32) -> bool,
    /// Lascia perdere l'abbinamento in attesa.
    pub reject: fn(),
    /// I NAS abbinati.
    pub peers: fn() -> Vec<String>,
    /// Toglie un NAS abbinato.
    pub remove: fn(&str) -> bool,
}

static HNET: AtomicPtr<Hnet> = AtomicPtr::new(null_mut());

pub fn set_hnet(h: &'static Hnet) {
    HNET.store(h as *const Hnet as *mut Hnet, Ordering::Relaxed);
}

pub fn hnet() -> Option<&'static Hnet> {
    // SAFETY: il puntatore arriva solo da `set_hnet`, che vi mette un riferimento `'static`.
    unsafe { HNET.load(Ordering::Relaxed).as_ref() }
}
