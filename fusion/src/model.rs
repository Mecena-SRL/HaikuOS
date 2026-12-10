//! Modello dei dispositivi e pianificazione. Solo interi.
//!
//! Unità di misura:
//! - tempo: nanosecondi (ns); costo per unità di lavoro: picosecondi (ps), per non perdere
//!   precisione senza virgola mobile;
//! - banda: MB/s (10^6 byte al secondo);
//! - potenza: milliwatt (mW); energia: microjoule (µJ).
//!
//! Un **lavoro** è fatto di `units` unità indipendenti (un tile, un blocco di dati, un gruppo di
//! fotogrammi offline). Ogni dispositivo esegue un intervallo contiguo di unità con il proprio
//! linguaggio di comandi: il modello non entra dentro la GPU e non indirizza i suoi core.

/// Dispositivi massimi in una fusione.
pub const MAX_DEV: usize = 8;
/// Costo sulla CPU del coordinatore per inviare un messaggio a un dispositivo (ns). Gli invii
/// sono in serie: il dispositivo di rango `r` parte `r × DISPATCH_NS` più tardi. **Da verificare.**
pub const DISPATCH_NS: u64 = 2_000;
/// Si divide solo se il tempo stimato scende almeno di questa percentuale rispetto al miglior
/// dispositivo da solo. Sotto, la divisione non vale il rischio (stime, PCIe, guasti).
pub const SPLIT_MARGIN_PCT: u64 = 10;
/// Livello prestazioni: al più `P_RATIO` volte più lento del dispositivo più veloce per quel lavoro.
pub const P_RATIO: u64 = 2;
/// Costo di raccolta per ogni dispositivo oltre il primo (ns): attesa della sua fence, copia dei
/// risultati dove servono, unione. Lo paga anche il coordinatore a fine lavoro. **Da verificare.**
pub const SYNC_NS: u64 = 20_000;

/// Indice del dispositivo: coincide con la posizione del suo microkernel nell'elenco dei backend.
pub type DevId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevClass {
    Cpu,
    /// GPU nello stesso chip della CPU: memoria condivisa, niente copia sul PCIe.
    Integrated,
    /// GPU su PCIe con VRAM propria.
    Discrete,
}

/// Ciò che il microkernel di risorsa **dichiara** (spazio PCI, firmware). Non è una misura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceSpec {
    pub name: &'static str,
    pub class: DevClass,
    /// Unità di calcolo dichiarate (SM, CU, EU, core). Solo informative: il sistema operativo
    /// non le indirizza una per una, le gestisce il firmware e lo scheduler della GPU.
    pub compute_units: u16,
    /// VRAM in MiB; 0 = usa la RAM di sistema.
    pub vram_mb: u32,
    /// Motore di copia (DMA) che lavora in parallelo al calcolo.
    pub copy_engine: bool,
}

/// Ciò che si **misura** con la sonda e si corregge durante l'uso.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    /// Calcolo di un'unità del lavoro di riferimento, in picosecondi.
    pub ps_per_unit: u64,
    /// Ritardo tra invio e inizio del lavoro (comando, campanello, avvio), in ns.
    pub launch_ns: u64,
    /// Banda verso la RAM di sistema in MB/s. 0 = memoria condivisa, niente copia.
    pub link_mb_s: u32,
    /// Banda della memoria locale (VRAM o RAM) in GB/s. Informativa: entra già in `ps_per_unit`.
    pub local_gb_s: u32,
    /// Potenza a pieno carico in mW.
    pub power_mw: u32,
}

impl Measure {
    /// Tempo di trasferimento di `bytes` sul collegamento, in ps.
    pub fn xfer_ps(&self, bytes: u64) -> u64 {
        if self.link_mb_s == 0 {
            0
        } else {
            bytes.saturating_mul(1_000_000) / self.link_mb_s as u64
        }
    }

    /// Costo di un'unità con `bytes_per_unit` da portare avanti e indietro, in ps.
    /// Con motore di copia, calcolo e copia si sovrappongono: conta il più lento.
    pub fn unit_ps(&self, bytes_per_unit: u32, copy_engine: bool) -> u64 {
        let c = self.ps_per_unit;
        let x = self.xfer_ps(bytes_per_unit as u64);
        if copy_engine { c.max(x) } else { c.saturating_add(x) }
    }
}

/// Tempo di `units` unità a `unit_ps` ciascuna, in ns.
pub fn run_ns(units: u64, unit_ps: u64) -> u64 {
    let t = units as u128 * unit_ps as u128 / 1000;
    if t > u64::MAX as u128 { u64::MAX } else { t as u64 }
}

/// Energia di un dispositivo occupato per `busy_ns` a `power_mw`, in µJ (mW × ns = 10⁻⁶ µJ).
pub fn energy_uj(power_mw: u32, busy_ns: u64) -> u64 {
    (power_mw as u128 * busy_ns as u128 / 1_000_000).min(u64::MAX as u128) as u64
}

/// Intento del lavoro (come le classi QoS di Apple, docs/machine-profile.md §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Finire prima possibile: tutti i livelli, entro il budget di potenza.
    Fast,
    /// Solo livelli prestazioni ed efficienza: il supporto (lento e poco efficiente) resta libero.
    Balanced,
    /// Un solo dispositivo, quello che consuma meno energia per questo lavoro.
    Saver,
}

/// Un lavoro divisibile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Job {
    pub units: u64,
    /// Byte da portare al dispositivo e indietro per ogni unità (dati in RAM di sistema).
    pub bytes_per_unit: u32,
    /// Parte minima che ha senso dare a un dispositivo (es. un tile intero, un GOP video).
    pub min_part: u64,
    /// Seme del lavoro di prova (`msg::unit_value`).
    pub seed: u64,
    pub intent: Intent,
    /// Energia massima per questo lavoro in µJ; 0 = nessun limite.
    pub energy_cap_uj: u64,
}

impl Job {
    pub const fn new(units: u64, bytes_per_unit: u32) -> Job {
        Job { units, bytes_per_unit, min_part: 1, seed: 0, intent: Intent::Fast, energy_cap_uj: 0 }
    }
}

/// Livello nella gerarchia, ricavato dalle misure per **quel** lavoro (come core P ed E di Apple,
/// ma calcolato: un lavoro pieno di trasferimenti può rendere la GPU integrata la più veloce).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Al più `P_RATIO` volte più lento del più veloce.
    Performance,
    /// Più lento, ma consuma meno energia per unità del miglior dispositivo prestazioni.
    Efficiency,
    /// Né veloce né efficiente: usato solo con intento `Fast` o come ripiego dopo un guasto.
    Support,
}

/// Dispositivo candidato per un lavoro: già filtrato da stato e permessi, costo già corretto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cand {
    pub id: DevId,
    pub unit_ps: u64,
    pub launch_ns: u64,
    pub power_mw: u32,
}

impl Cand {
    /// Energia per unità (ps × mW): più bassa è meglio.
    fn energy_per_unit(&self) -> u128 {
        self.unit_ps as u128 * self.power_mw as u128
    }

    fn time(&self, units: u64) -> u64 {
        self.launch_ns.saturating_add(run_ns(units, self.unit_ps))
    }
}

/// Livello di ogni candidato, nella stessa posizione di `c`.
pub fn levels(c: &[Cand]) -> [Level; MAX_DEV] {
    let mut out = [Level::Support; MAX_DEV];
    let Some(fastest) = c.iter().map(|d| d.unit_ps).min() else { return out };
    let mut best_p = u128::MAX;
    for (i, d) in c.iter().enumerate().take(MAX_DEV) {
        if d.unit_ps <= fastest.saturating_mul(P_RATIO) {
            out[i] = Level::Performance;
            best_p = best_p.min(d.energy_per_unit());
        }
    }
    for (i, d) in c.iter().enumerate().take(MAX_DEV) {
        if out[i] != Level::Performance && d.energy_per_unit() < best_p {
            out[i] = Level::Efficiency;
        }
    }
    out
}

/// Strategia di divisione. È la manopola del `Tuner` (variante 0 = base sicura).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// Un solo dispositivo.
    Single = 0,
    /// Divisione tra i livelli prestazioni ed efficienza.
    Levels = 1,
    /// Divisione tra tutti i dispositivi permessi.
    All = 2,
}

impl Strategy {
    pub fn from_u8(v: u8) -> Strategy {
        match v {
            1 => Strategy::Levels,
            2 => Strategy::All,
            _ => Strategy::Single,
        }
    }
}

/// Piano: quante unità per dispositivo e stime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Strategia effettiva (può essere `Single` anche se si è chiesta una divisione).
    pub strategy: Strategy,
    /// Unità per dispositivo, indicizzate per `DevId`.
    pub share: [u64; MAX_DEV],
    /// Ordine di invio (più veloce prima): `order[..devices]`.
    pub order: [DevId; MAX_DEV],
    pub devices: usize,
    pub est_ns: u64,
    pub est_uj: u64,
    /// Stima del miglior dispositivo da solo, per confronto.
    pub single_ns: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// Lavoro vuoto.
    Empty,
    /// Nessun dispositivo pronto e permesso.
    NoDevice,
    /// Nessun dispositivo entra nel budget di potenza.
    PowerBudget,
    /// Nemmeno il dispositivo più parsimonioso entra nel budget di energia.
    EnergyBudget,
}

fn single(c: &Cand, job: &Job, strategy: Strategy) -> Plan {
    let mut share = [0; MAX_DEV];
    share[c.id] = job.units;
    let mut order = [0; MAX_DEV];
    order[0] = c.id;
    let est = c.time(job.units);
    Plan {
        strategy,
        share,
        order,
        devices: 1,
        est_ns: est,
        est_uj: energy_uj(c.power_mw, run_ns(job.units, c.unit_ps)),
        single_ns: est,
    }
}

/// Divisione proporzionale: cerca il tempo `T` più piccolo in cui la somma di ciò che ogni
/// dispositivo riesce a fare entro `T` copre il lavoro. Così tutti finiscono insieme e nessuno
/// aspetta il più lento: il più lento riceve solo ciò che finisce entro `T` (anche zero).
fn split(set: &[Cand], job: &Job) -> Plan {
    let n = set.len().min(MAX_DEV);
    let mut idx = [0usize; MAX_DEV];
    for (i, x) in idx.iter_mut().enumerate().take(n) {
        *x = i;
    }
    // Ordine per costo crescente (inserzione: al più 8 elementi).
    for i in 1..n {
        let mut j = i;
        while j > 0 && set[idx[j]].unit_ps < set[idx[j - 1]].unit_ps {
            idx.swap(j, j - 1);
            j -= 1;
        }
    }
    // Si prova con i k più veloci, per ogni k: ogni dispositivo in più costa `SYNC_NS`.
    // Vince la stima più bassa; a parità, meno dispositivi.
    let mut best = split_k(set, &idx, 1, job);
    for k in 2..=n {
        let p = split_k(set, &idx, k, job);
        if p.est_ns < best.est_ns {
            best = p;
        }
    }
    best
}

/// Divisione tra i primi `k` dispositivi di `idx` (già ordinati per costo).
fn split_k(set: &[Cand], idx: &[usize; MAX_DEV], k: usize, job: &Job) -> Plan {
    let min_part = job.min_part.max(1).min(job.units);
    let launch = |r: usize| set[idx[r]].launch_ns + r as u64 * DISPATCH_NS;
    let cap = |r: usize, t: u64| -> u64 {
        let l = launch(r);
        if t <= l {
            return 0;
        }
        let u = set[idx[r]].unit_ps.max(1);
        let c = ((t - l) as u128 * 1000 / u as u128).min(job.units as u128) as u64;
        if c < min_part { 0 } else { c }
    };
    let covers = |t: u64| (0..k).map(|r| cap(r, t)).fold(0u64, |a, b| a.saturating_add(b)) >= job.units;
    let fastest = &set[idx[0]];
    let mut hi = fastest.time(job.units).saturating_add(2);
    let mut lo = 0u64;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if covers(mid) { hi = mid } else { lo = mid + 1 }
    }
    let t = lo;
    let mut part = [0u64; MAX_DEV];
    for (r, p) in part.iter_mut().enumerate().take(k) {
        *p = cap(r, t);
    }
    // Togli l'eccesso partendo dal più lento; un resto sotto la parte minima va al più veloce.
    let mut excess = part.iter().take(k).sum::<u64>().saturating_sub(job.units);
    for r in (0..k).rev() {
        let take = excess.min(part[r]);
        part[r] -= take;
        excess -= take;
        if r > 0 && part[r] > 0 && part[r] < min_part {
            part[0] += part[r];
            part[r] = 0;
        }
    }
    let mut p = Plan {
        strategy: Strategy::All,
        share: [0; MAX_DEV],
        order: [0; MAX_DEV],
        devices: 0,
        est_ns: 0,
        est_uj: 0,
        single_ns: fastest.time(job.units),
    };
    for r in 0..k {
        if part[r] == 0 {
            continue;
        }
        let d = &set[idx[r]];
        p.share[d.id] = part[r];
        p.order[p.devices] = d.id;
        p.devices += 1;
        p.est_ns = p.est_ns.max(launch(r).saturating_add(run_ns(part[r], d.unit_ps)));
        p.est_uj = p.est_uj.saturating_add(energy_uj(d.power_mw, run_ns(part[r], d.unit_ps)));
    }
    p.est_ns = p.est_ns.saturating_add(sync_ns(p.devices));
    p
}

/// Costo di raccolta: attesa delle fence e copia dei risultati da ogni dispositivo in più.
pub fn sync_ns(devices: usize) -> u64 {
    devices.saturating_sub(1) as u64 * SYNC_NS
}

/// Piano per `job` sui candidati `c` con la strategia chiesta, entro il budget di potenza.
///
/// 1. Intento: `Saver` forza un dispositivo solo (il più parsimonioso); `Balanced` esclude il
///    livello supporto.
/// 2. Budget di potenza: si tolgono i dispositivi meno efficienti finché la somma entra.
/// 3. Si divide solo se si guadagna almeno `SPLIT_MARGIN_PCT` sul miglior dispositivo da solo.
/// 4. Budget di energia: se il piano lo supera, si ripiega sul dispositivo più parsimonioso.
pub fn plan(c: &[Cand], job: &Job, strategy: Strategy, power_cap_mw: u32) -> Result<Plan, PlanError> {
    if job.units == 0 {
        return Err(PlanError::Empty);
    }
    if c.is_empty() {
        return Err(PlanError::NoDevice);
    }
    let mut fit = [c[0]; MAX_DEV];
    let mut nf = 0;
    for d in c.iter().take(MAX_DEV) {
        if d.power_mw <= power_cap_mw {
            fit[nf] = *d;
            nf += 1;
        }
    }
    if nf == 0 {
        return Err(PlanError::PowerBudget);
    }
    let fit = &fit[..nf];
    let fast = fit.iter().min_by_key(|d| (d.time(job.units), d.id)).copied().unwrap_or(fit[0]);
    let eco = fit.iter().min_by_key(|d| (d.energy_per_unit(), d.id)).copied().unwrap_or(fit[0]);
    let strategy = match job.intent {
        Intent::Saver => Strategy::Single,
        Intent::Balanced if strategy == Strategy::All => Strategy::Levels,
        _ => strategy,
    };
    let base = if job.intent == Intent::Saver { eco } else { fast };
    let mut chosen = single(&base, job, Strategy::Single);
    chosen.single_ns = fast.time(job.units);
    if strategy != Strategy::Single {
        let lv = levels(fit);
        let mut set = [fit[0]; MAX_DEV];
        let mut ns = 0;
        for (i, d) in fit.iter().enumerate() {
            if strategy == Strategy::All || lv[i] != Level::Support {
                set[ns] = *d;
                ns += 1;
            }
        }
        // Budget di potenza: via il meno efficiente finché la somma entra.
        while ns > 1 && set[..ns].iter().map(|d| d.power_mw as u64).sum::<u64>() > power_cap_mw as u64 {
            let worst = (0..ns).max_by_key(|&i| (set[i].energy_per_unit(), set[i].id)).unwrap_or(0);
            set.copy_within(worst + 1..ns, worst);
            ns -= 1;
        }
        let mut s = split(&set[..ns], job);
        if s.devices > 1 && (s.est_ns as u128) * 100 < (chosen.est_ns as u128) * (100 - SPLIT_MARGIN_PCT) as u128 {
            s.strategy = strategy;
            s.single_ns = chosen.single_ns;
            chosen = s;
        }
    }
    if job.energy_cap_uj > 0 && chosen.est_uj > job.energy_cap_uj {
        let mut e = single(&eco, job, Strategy::Single);
        e.single_ns = chosen.single_ns;
        if e.est_uj > job.energy_cap_uj {
            return Err(PlanError::EnergyBudget);
        }
        chosen = e;
    }
    Ok(chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Valori del simulatore (simdev), lavoro di calcolo con 64 byte per unità.
    fn cands() -> [Cand; 4] {
        [
            Cand { id: 0, unit_ps: 20_000, launch_ns: 10_000, power_mw: 350_000 },
            Cand { id: 1, unit_ps: 40_000, launch_ns: 12_000, power_mw: 200_000 },
            Cand { id: 2, unit_ps: 130_000, launch_ns: 8_000, power_mw: 30_000 },
            Cand { id: 3, unit_ps: 400_000, launch_ns: 2_000, power_mw: 120_000 },
        ]
    }

    #[test]
    fn costo_per_unita_con_e_senza_copia_parallela() {
        let m = Measure { ps_per_unit: 20_000, launch_ns: 0, link_mb_s: 25_000, local_gb_s: 0, power_mw: 0 };
        assert_eq!(m.xfer_ps(4096), 163_840);
        assert_eq!(m.unit_ps(4096, true), 163_840);
        assert_eq!(m.unit_ps(4096, false), 183_840);
        assert_eq!(m.unit_ps(64, true), 20_000);
        let shared = Measure { link_mb_s: 0, ..m };
        assert_eq!(shared.unit_ps(4096, false), 20_000);
        assert_eq!(energy_uj(350_000, 1_000_000), 350_000); // 350 W per 1 ms = 350 mJ
        assert_eq!(energy_uj(u32::MAX, u64::MAX), u64::MAX);
    }

    #[test]
    fn gerarchia_dalle_misure() {
        let l = levels(&cands());
        assert_eq!(&l[..4], &[Level::Performance, Level::Performance, Level::Efficiency, Level::Support]);
    }

    #[test]
    fn la_gerarchia_cambia_con_il_lavoro() {
        // 4 KiB per unità: le GPU discrete aspettano il PCIe, la integrata non copia.
        let c = [
            Cand { id: 0, unit_ps: 163_840, launch_ns: 10_000, power_mw: 350_000 },
            Cand { id: 1, unit_ps: 341_333, launch_ns: 12_000, power_mw: 200_000 },
            Cand { id: 2, unit_ps: 130_000, launch_ns: 8_000, power_mw: 30_000 },
            Cand { id: 3, unit_ps: 400_000, launch_ns: 2_000, power_mw: 120_000 },
        ];
        let l = levels(&c);
        assert_eq!(&l[..4], &[Level::Performance, Level::Support, Level::Performance, Level::Support]);
    }

    #[test]
    fn grande_si_divide_in_proporzione() {
        let job = Job::new(1_000_000, 64);
        let p = plan(&cands(), &job, Strategy::All, u32::MAX).unwrap();
        assert_eq!(p.devices, 4);
        assert_eq!(p.share.iter().sum::<u64>(), job.units);
        // Proporzioni circa inverse al costo: 0 fa il doppio di 1.
        let r = p.share[0] * 100 / p.share[1];
        assert!((190..=210).contains(&r), "rapporto {r}");
        assert!(p.est_ns * 100 < p.single_ns * 62, "{} contro {}", p.est_ns, p.single_ns);
        assert_eq!(&p.order[..4], &[0, 1, 2, 3]);
    }

    #[test]
    fn piccolo_resta_su_uno() {
        // Lavori minuscoli: conta l'avvio, vince la CPU (2 µs contro 10 µs della discreta).
        // Poco più grandi: vince la discreta veloce, ma da sola.
        for (units, who) in [(1, 3), (10, 3), (100, 0), (256, 0), (400, 0)] {
            let p = plan(&cands(), &Job::new(units, 64), Strategy::All, u32::MAX).unwrap();
            assert_eq!((p.devices, p.strategy), (1, Strategy::Single), "{units} unità");
            assert_eq!(p.share[who], units, "{units} unità");
        }
    }

    #[test]
    fn parte_minima_rispettata() {
        let mut job = Job::new(100_000, 64);
        job.min_part = 20_000;
        let p = plan(&cands(), &job, Strategy::All, u32::MAX).unwrap();
        assert!(p.share.iter().all(|&s| s == 0 || s >= 20_000), "{:?}", p.share);
        assert_eq!(p.share.iter().sum::<u64>(), job.units);
    }

    #[test]
    fn budget_di_potenza_toglie_i_meno_efficienti() {
        let p = plan(&cands(), &Job::new(1_000_000, 64), Strategy::All, 400_000).unwrap();
        // CPU (la meno efficiente) e poi la discreta media escono: restano 350 + 30 W.
        assert_eq!((p.share[1], p.share[3]), (0, 0));
        assert!(p.share[0] > 0 && p.share[2] > 0);
        assert_eq!(plan(&cands(), &Job::new(10, 64), Strategy::All, 1_000), Err(PlanError::PowerBudget));
    }

    #[test]
    fn intenti() {
        let mut job = Job::new(1_000_000, 64);
        job.intent = Intent::Balanced;
        let p = plan(&cands(), &job, Strategy::All, u32::MAX).unwrap();
        assert_eq!((p.devices, p.share[3]), (3, 0)); // la CPU (supporto) resta libera
        job.intent = Intent::Saver;
        let p = plan(&cands(), &job, Strategy::All, u32::MAX).unwrap();
        assert_eq!((p.devices, p.share[2]), (1, job.units)); // la integrata consuma meno
    }

    #[test]
    fn budget_di_energia() {
        let mut job = Job::new(1_000_000, 64);
        let all = plan(&cands(), &job, Strategy::All, u32::MAX).unwrap();
        job.energy_cap_uj = all.est_uj - 1;
        let p = plan(&cands(), &job, Strategy::All, u32::MAX).unwrap();
        assert_eq!((p.devices, p.share[2]), (1, job.units));
        job.energy_cap_uj = 1;
        assert_eq!(plan(&cands(), &job, Strategy::All, u32::MAX), Err(PlanError::EnergyBudget));
    }

    #[test]
    fn casi_limite() {
        assert_eq!(plan(&cands(), &Job::new(0, 64), Strategy::All, u32::MAX), Err(PlanError::Empty));
        assert_eq!(plan(&[], &Job::new(5, 64), Strategy::All, u32::MAX), Err(PlanError::NoDevice));
        let p = plan(&cands()[3..], &Job::new(u64::MAX / 2, 0), Strategy::All, u32::MAX).unwrap();
        assert_eq!(p.devices, 1);
    }
}
