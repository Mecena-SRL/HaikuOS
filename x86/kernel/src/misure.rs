//! I conti del tempo, per il Monitor attività (docs/monitor.md). Ogni core ha sempre un conto aperto: *per chi* lavora
//! (il sistema, un'app isolata, una finestra) e *in che luogo* (l'app stessa, un servizio, il kernel, un microkernel).
//! Cambiare conto costa una lettura dell'orologio e due somme, anche da un interrupt; nessuno campiona, e la somma dei
//! conti è il tempo passato davvero.
use alloc::format;
use alloc::string::String;
use core::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering::Relaxed};

pub use haiku_desk::misure::luogo::*;
use haiku_desk::misure::{riga, Ganci, Isolata, Tipo, FINE, LUOGHI, LUOGO, MANCA, PRIMO, STESSO};
use haiku_mk::userland::MAX_APPS;

use crate::idt::{cpu, CPUS};
use crate::{cpumk, gpus, kfs, mac, mem, nic, profile, smp, snd, timer, unimem, user};

/// Il core dorme: nessun conto.
const FERMO: u16 = u16::MAX;
const CHI: usize = FINE as usize;
const _: () = assert!(MAX_APPS <= PRIMO as usize);

#[repr(align(64))]
struct Core {
    /// Cicli a cui si è aperto il conto (0 = core mai partito), e quale: `chi << 8 | luogo`.
    da: AtomicU64,
    conto: AtomicU16,
    /// Cicli non dormiti.
    lavoro: AtomicU64,
    /// Il conto di chi gli ha dato l'ultimo lavoro.
    presta: AtomicU16,
    /// Quante volte si è addormentato, e quindi svegliato: tutte, e dal sonno profondo.
    sonni: [AtomicU64; 2],
}

static CORI: [Core; CPUS] = [const { Core { da: AtomicU64::new(0), conto: AtomicU16::new(FERMO), lavoro: AtomicU64::new(0), presta: AtomicU16::new(KERNEL as u16), sonni: [const { AtomicU64::new(0) }; 2] } }; CPUS];
/// Cicli e volte, chi × luogo. `VIA`: di chi non c'è più, perché i totali non tornino indietro.
static TEMPO: [[AtomicU64; LUOGHI]; CHI] = [const { [const { AtomicU64::new(0) }; LUOGHI] }; CHI];
/// `TEMPO` all'ultima lettura: scrivere le righe dura, e intanto i conti corrono.
static LETTO: [[AtomicU64; LUOGHI]; CHI] = [const { [const { AtomicU64::new(0) }; LUOGHI] }; CHI];
static VOLTE: [[AtomicU32; LUOGHI]; CHI] = [const { [const { AtomicU32::new(0) }; LUOGHI] }; CHI];
static VIA: [[AtomicU64; 2]; LUOGHI] = [const { [const { AtomicU64::new(0) }; 2] }; LUOGHI];
/// µs di scheda grafica, per chi; e per scheda, coi lavori finiti.
static GRAFICHE: [AtomicU64; CHI] = [const { AtomicU64::new(0) }; CHI];
static SCHEDE: [[AtomicU64; 2]; 8] = [const { [const { AtomicU64::new(0) }; 2] }; 8];
/// Dischi: il nome (fino a 8 lettere), byte letti e scritti.
static DISCHI: [[AtomicU64; 3]; 16] = [const { [const { AtomicU64::new(0) }; 3] }; 16];

fn segna(k: &Core, conto: u16, cicli: u64) {
    if conto != FERMO {
        k.lavoro.fetch_add(cicli, Relaxed);
        TEMPO[(conto >> 8) as usize][(conto & 255) as usize].fetch_add(cicli, Relaxed);
    }
}

fn cambia(k: &Core, nuovo: u16) -> u16 {
    let ora = timer::cycles();
    let da = k.da.swap(ora, Relaxed);
    let prima = k.conto.swap(nuovo, Relaxed);
    if da != 0 {
        segna(k, prima, ora.saturating_sub(da));
    }
    prima
}

/// Finché vive il tempo di questo core va su un conto; poi torna a quello di prima.
#[must_use]
pub struct Conto(u16);

impl Drop for Conto {
    fn drop(&mut self) {
        cambia(&CORI[cpu()], self.0);
    }
}

fn apri(k: &Core, chi: usize, luogo: usize) -> Conto {
    let c = (chi << 8 | luogo) as u16;
    let prima = cambia(k, c);
    if prima != c {
        VOLTE[chi][luogo].fetch_add(1, Relaxed);
    }
    Conto(prima)
}

/// Da qui il lavoro è di `luogo`, per lo stesso chi.
pub fn qui(luogo: usize) -> Conto {
    let k = &CORI[cpu()];
    apri(k, di(k), luogo)
}

fn di(k: &Core) -> usize {
    match k.conto.load(Relaxed) {
        FERMO => 0,
        c => (c >> 8) as usize,
    }
}

/// Per chi lavora questo core.
pub fn chi() -> u8 {
    di(&CORI[cpu()]) as u8
}

/// Da qui il lavoro è per `chi`, in `luogo`.
pub fn per(chi: u8, luogo: usize) -> Conto {
    apri(&CORI[cpu()], (chi as usize).min(CHI - 1), luogo)
}

/// Il core dorme.
pub fn riposo(a_fondo: bool) -> Conto {
    let k = &CORI[cpu()];
    k.sonni[0].fetch_add(1, Relaxed);
    k.sonni[1].fetch_add(a_fondo as u64, Relaxed);
    Conto(cambia(k, FERMO))
}

/// Il core comincia a contare, dal lavoro del sistema.
pub fn parti() {
    cambia(&CORI[cpu()], KERNEL as u16);
}

/// Il lavoro che va sul core `c` resta sul conto di chi lo chiede; là si apre con `preso`.
pub fn presta(c: usize) {
    if let Some(k) = CORI.get(c) {
        k.presta.store(CORI[cpu()].conto.load(Relaxed), Relaxed);
    }
}

pub fn preso() -> Conto {
    let k = &CORI[cpu()];
    Conto(cambia(k, k.presta.load(Relaxed)))
}

/// La scheda grafica `k` ha lavorato `us` per `chi`.
pub fn grafica(k: usize, chi: u8, us: u64) {
    GRAFICHE[chi as usize % CHI].fetch_add(us, Relaxed);
    if let Some(s) = SCHEDE.get(k) {
        s[0].fetch_add(us, Relaxed);
        s[1].fetch_add(1, Relaxed);
    }
}

/// Il contatore del disco `nome` (letti, scritti): uno per nome, per sempre.
pub fn disco(nome: &str) -> &'static [AtomicU64; 3] {
    let mut b = [0; 8];
    b.iter_mut().zip(nome.bytes()).for_each(|(b, c)| *b = c);
    let n = u64::from_le_bytes(b);
    DISCHI.iter().find(|d| matches!(d[0].compare_exchange(0, n, Relaxed, Relaxed), Ok(_)) || d[0].load(Relaxed) == n).unwrap_or(&DISCHI[15])
}

fn us(cicli: u64) -> u64 {
    (cicli as u128 * 1_000_000 / timer::tsc().1 as u128) as u64
}

/// Porta nella tabella il tempo dei conti ancora aperti, di tutti i core, e la fotografa. Dà il lavoro dei core allora.
fn assesta() -> [u64; CPUS] {
    for k in &CORI {
        if k.da.load(Relaxed) != 0 {
            let conto = k.conto.load(Relaxed);
            let ora = timer::cycles();
            segna(k, conto, ora.saturating_sub(k.da.swap(ora, Relaxed)));
        }
    }
    TEMPO.iter().flatten().zip(LETTO.iter().flatten()).for_each(|(t, l)| l.store(t.load(Relaxed), Relaxed));
    core::array::from_fn(|c| CORI[c].lavoro.load(Relaxed))
}

/// Il conto di `chi` all'ultima lettura: µs di ogni luogo, poi le volte. Dà i µs di scheda grafica.
fn tempi(chi: u8, n: &mut [u64; 2 * LUOGHI]) -> u64 {
    let chi = chi as usize % CHI;
    for l in 0..LUOGHI {
        n[l] = us(LETTO[chi][l].load(Relaxed));
        n[LUOGHI + l] = VOLTE[chi][l].load(Relaxed) as u64;
    }
    GRAFICHE[chi].load(Relaxed)
}

/// `chi` è di qualcun altro da adesso: riparte da zero.
pub fn azzera(chi: u8) {
    let chi = chi as usize % CHI;
    for l in 0..LUOGHI {
        VIA[l][0].fetch_add(TEMPO[chi][l].swap(0, Relaxed), Relaxed);
        VIA[l][1].fetch_add(VOLTE[chi][l].swap(0, Relaxed) as u64, Relaxed);
    }
    GRAFICHE[chi].store(0, Relaxed);
}

/// Le righe del sistema (`haiku_monitor::foto`).
fn righe(o: &mut String) {
    macchina(o);
    memoria(o);
    gpus::conta(|k, i, viva, ops| {
        let [us, lavori] = SCHEDE.get(k).map_or([MANCA; 2], |s| [s[0].load(Relaxed), s[1].load(Relaxed)]);
        let kb = if i.local > 0 { i.local / 1024 } else { MANCA };
        riga(o, "gpu", &format!("{k}"), i.name, "", &[viva as u64, ops, us, lavori, kb, MANCA]);
    });
    let mut letti_scritti = 0;
    kfs::conta_dischi(|nome, modello, bus, liberi, tutti| {
        let d = disco(nome);
        let (l, s) = (d[1].load(Relaxed) / 1024, d[2].load(Relaxed) / 1024);
        letti_scritti += l + s;
        riga(o, "disco", nome, modello, bus, &[liberi.map_or(MANCA, |b| b / 1024), tutti / 1024, l, s]);
    });
    let (mut reti, mut passati) = (0, 0);
    nic::conta(|nome, tipo, su, da, a| {
        reti += 1;
        passati += (da + a) / 1024;
        riga(o, "rete", &format!("{reti}"), nome, tipo, &[su as u64, da / 1024, a / 1024]);
    });
    let suoni = snd::names();
    for (k, n) in suoni.iter().enumerate() {
        riga(o, "audio", &format!("{k}"), n, "", &[]);
    }
    let org = cpumk::conta();
    let m = unimem::stats();
    // Per ultimi e nello stesso momento l'ora, i core e i conti: così tornano.
    let lavoro = assesta();
    riga(o, "ora", "", "", "", &[timer::now_us()]);
    for (c, &l) in lavoro.iter().enumerate().take_while(|&(c, _)| c == 0 || smp::online(c)) {
        let ruolo = if c == 0 { 0 } else if nic::core() == Some(c) { 2 } else { 1 };
        let [sonni, fondi] = [0, 1].map(|i: usize| CORI[c].sonni[i].load(Relaxed));
        riga(o, "core", &format!("{c}"), "", "", &[us(l), ruolo, sonni, fondi]);
    }
    for (l, &(tipo, sigla)) in LUOGO.iter().enumerate() {
        let t = |i: usize| VIA[l][i].load(Relaxed);
        let cicli = LETTO.iter().fold(t(0), |s, c| s + c[l].load(Relaxed));
        let volte = VOLTE.iter().fold(t(1), |s, c| s + c[l].load(Relaxed) as u64);
        let (us, si) = (us(cicli), |v: bool| v as u64);
        match (tipo, l) {
            (Tipo::Kern, _) => riga(o, "kern", sigla, "", "", &[us, volte]),
            (Tipo::Mk, _) => {
                let (riavvii, stato, kb) = match l {
                    MK_CPU => (org.map_or(MANCA, |r| r as u64), si(cpumk::alive() > 0), MANCA),
                    MK_MEM => (MANCA, 1, m.map_or(MANCA, |m| (m.to_zram + m.from_zram + m.to_vram + m.from_vram + m.to_ssd + m.from_ssd) * 4)),
                    MK_GPU => (MANCA, si(gpus::alive()), MANCA),
                    MK_DISCO => (MANCA, si(!kfs::disks().is_empty()), letti_scritti),
                    MK_RETE => (MANCA, si(reti > 0), passati),
                    MK_AUDIO => (MANCA, si(!suoni.is_empty()), MANCA),
                    _ => (MANCA, si(crate::driver::acceso()), MANCA),
                };
                riga(o, "mk", sigla, "", "", &[us, volte, riavvii, stato, kb]);
            }
            (Tipo::Srv, _) => {
                let stato = match l {
                    IA => crate::ia::accesa(),
                    MESSAGGI => crate::trama_net::accesa(),
                    VPN => crate::vpn::accesa(),
                    NAS => crate::nasd::acceso(),
                    RETE => reti > 0,
                    SUONO => !suoni.is_empty(),
                    FILE => kfs::ready(),
                    _ => true,
                };
                riga(o, "srv", sigla, "", "", &[us, volte, si(stato)]);
            }
            _ => {}
        }
    }
}

/// Il processore. Nome e istruzioni non cambiano: si chiedono una volta.
fn macchina(o: &mut String) {
    static VENTOLA: AtomicU64 = AtomicU64::new(MANCA);
    static GIRO: AtomicU32 = AtomicU32::new(0);
    // SAFETY: solo dal ciclo della scrivania, sul core di avvio.
    let (cpu, note) = unsafe {
        static mut NOME: Option<(String, String)> = None;
        (*core::ptr::addr_of_mut!(NOME)).get_or_insert_with(|| {
            let hw = profile::sysinfo();
            // Gradi e giri cambiano: stanno nei numeri.
            let fisse = hw.cpu_detail.split(" · ").filter(|p| !p.ends_with("°C") && !p.ends_with("giri/min"));
            let note = fisse.fold(String::new(), |s, p| if s.is_empty() { p.into() } else { s + " · " + p });
            (hw.cpu, note)
        })
    };
    // Il chip della ventola è lento: basta ogni tanto.
    if GIRO.fetch_add(1, Relaxed) % 8 == 0 {
        VENTOLA.store(mac::fan().map_or(MANCA, |r| r as u64), Relaxed);
    }
    let gradi = profile::temperature().map_or(MANCA, |t| t as u64);
    riga(o, "cpu", "0", cpu, note, &[timer::tsc().1 / 1_000_000, gradi, VENTOLA.load(Relaxed)]);
}

fn memoria(o: &mut String) {
    let tutta = mem::usable() / 1024;
    let libera = (mem::heap_free() as u64 + mem::frames_free() as u64 * 4096) / 1024;
    let c = unimem::conti().unwrap_or_default();
    let m = unimem::stats().unwrap_or_default();
    let kb = |pagine: usize| pagine as u64 * 4;
    // Il sistema è tutto il resto: le parti insieme fanno sempre il totale.
    let altri = kb(c.prestate) + kb(c.app) + kb(c.strette);
    let richiami = m.from_zram + m.from_vram + m.from_ssd;
    let n = [tutta, libera, tutta.saturating_sub(libera + altri), kb(c.prestate), kb(c.app), m.zram_pages as u64 * 4, kb(c.strette), kb(c.scheda), kb(c.disco), richiami];
    riga(o, "ram", "", "", "", &n);
}

fn isolata(prog: u8) -> Option<Isolata> {
    let posto = user::iso_posto(prog)?;
    let (chiede, q) = user::iso_conta(posto);
    let quote = q.map_or([MANCA; 4], |q| [q.cpu_threads as u64, q.gpu_pct as u64, q.ram_kb as u64, q.vram_kb as u64]);
    Some(Isolata { posto, kb: unimem::usate(posto as usize) as u64 * 4, fili: cpumk::fili(posto) as u64, chiede: chiede.map(u64::from), quote })
}

pub static GANCI: Ganci = Ganci {
    righe,
    apri: |c, luogo| {
        let c = per(if c == STESSO { chi() } else { c }, luogo.min(LUOGHI - 1));
        let prima = c.0;
        core::mem::forget(c);
        prima
    },
    rendi: |prima| drop(Conto(prima)),
    chi,
    tempi,
    azzera,
    isolata,
    seriale: crate::console::puts,
};
