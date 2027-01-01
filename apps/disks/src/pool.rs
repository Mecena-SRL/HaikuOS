//! Pool su più dischi: protezione per volume (nessuna, copie, parità), capacità utile,
//! guasti sopportabili e salute. Puro: i numeri servono alla vista prima di toccare i dischi.
//! Kintsugi sceglie la ridondanza per volume (`Props { copies, parity }`): un disco rotto
//! non perde nulla se il volume ha abbastanza protezione.
use crate::prelude::*;
use crate::gpt::Guid;

/// Protezione di un volume, dalla più leggera alla più forte.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Protection {
    /// Una sola copia: se il disco si rompe, il volume è perso. Per cache e file temporanei.
    #[default]
    None,
    /// Due copie su dischi diversi (specchio).
    Copies2,
    /// Tre copie.
    Copies3,
    /// Parità 1 (come RAID5), 2 (RAID6) o 3: sopravvive a 1, 2 o 3 dischi rotti.
    Parity(u8),
}

/// Come verrà messa davvero la protezione su `n` dischi.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    Ok,
    /// Troppo pochi dischi per la parità: Kintsugi usa le copie, con la stessa tolleranza.
    Mirror,
    /// Impossibile: servono più dischi.
    Impossible,
}

impl Protection {
    pub const ALL: [Protection; 6] = [Protection::None, Protection::Copies2, Protection::Copies3, Protection::Parity(1), Protection::Parity(2), Protection::Parity(3)];

    pub fn name(self) -> String {
        match self {
            Protection::None => "Nessuna".into(),
            Protection::Copies2 => "Copia doppia".into(),
            Protection::Copies3 => "Copia tripla".into(),
            Protection::Parity(k) => format!("Parità {k}"),
        }
    }

    /// Quanti dischi si possono rompere senza perdere dati.
    pub fn tolerates(self) -> usize {
        match self {
            Protection::None => 0,
            Protection::Copies2 => 1,
            Protection::Copies3 => 2,
            Protection::Parity(k) => k.min(3) as usize,
        }
    }

    /// Dischi minimi per avere la tolleranza.
    pub fn min_disks(self) -> usize {
        match self {
            Protection::Parity(k) => k.min(3) as usize + 2,
            _ => self.tolerates() + 1,
        }
    }

    pub fn fit(self, disks: usize) -> Fit {
        if disks == 0 {
            return Fit::Impossible;
        }
        match self {
            Protection::Parity(k) if disks < k as usize + 2 => {
                if disks > k as usize { Fit::Mirror } else { Fit::Impossible }
            }
            _ if disks >= self.min_disks() => Fit::Ok,
            _ => Fit::Impossible,
        }
    }

    /// Capacità utile sui dischi sani, anche di misure diverse (`sizes` in byte).
    pub fn usable(self, sizes: &[u64]) -> u64 {
        if self.fit(sizes.len()) == Fit::Impossible {
            return 0;
        }
        let mut v = sizes.to_vec();
        v.sort_unstable();
        if let Protection::Parity(k) = self {
            // A strati, dal disco più piccolo: ogni strato è una stripe larga quanto i dischi che ci
            // arrivano, a specchio se ne restano solo k + 1; il resto non si può proteggere.
            let (k, mut low, mut tot) = (k.min(3) as u64, 0, 0);
            for (i, &s) in v.iter().enumerate() {
                let n = (v.len() - i) as u64;
                if n > k {
                    tot += (s - low) * (n - k);
                }
                low = s;
            }
            return tot;
        }
        // Copie: un disco più grande della sua parte contiene al massimo una copia di tutto.
        let (mut c, mut sum) = (self.tolerates() as u64 + 1, v.iter().sum::<u64>());
        while c > 1 {
            match v.pop() {
                Some(m) if m > sum / c => {
                    sum -= m;
                    c -= 1;
                }
                _ => break,
            }
        }
        sum / c
    }

    /// Valori per Kintsugi: (`copies`, `parity`).
    pub fn props(self) -> (u8, u8) {
        match self {
            Protection::None => (1, 0),
            Protection::Copies2 => (2, 0),
            Protection::Copies3 => (3, 0),
            Protection::Parity(k) => (k.min(3) + 1, k.min(3)),
        }
    }

    /// Frase per chi non è tecnico.
    pub fn explain(self, disks: usize) -> String {
        match self.fit(disks) {
            Fit::Impossible => format!("{}: servono almeno {} dischi", self.name(), self.min_disks()),
            Fit::Mirror => format!("{}: con {} dischi uso le copie, stessa sicurezza e meno spazio", self.name(), disks),
            Fit::Ok => match self.tolerates() {
                0 => "Nessuna protezione: un disco rotto fa perdere il volume".into(),
                1 => "Regge 1 disco rotto".into(),
                n => format!("Regge {n} dischi rotti insieme"),
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Health {
    /// Tutti i dischi a posto.
    Online,
    /// Dischi rotti ma ogni volume protetto regge: sostituire presto.
    Degraded,
    /// Almeno un volume ha perso più dischi di quanti ne sopportasse.
    Faulted,
}

/// Salute del pool: `failed` dischi rotti, protezione di ciascun volume.
pub fn health(volumes: &[Protection], failed: usize) -> Health {
    if failed == 0 {
        Health::Online
    } else if volumes.iter().any(|v| v.tolerates() < failed) {
        Health::Faulted
    } else {
        Health::Degraded
    }
}

/// Volumi che non reggerebbero un disco rotto (per l'avviso "proteggi questi volumi").
pub fn at_risk(volumes: &[(String, Protection)]) -> Vec<&str> {
    volumes.iter().filter(|(_, p)| p.tolerates() == 0).map(|(n, _)| n.as_str()).collect()
}

/// A che cosa serve un disco che entra nel pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Space,
    /// Di scorta.
    Spare,
    /// Memoria veloce dei dischi rotanti.
    Fast,
}

/// Un disco del pool.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolDev {
    pub name: String,
    pub bytes: u64,
    pub failed: bool,
    /// Di scorta: vuoto, entra da solo al posto di un disco rotto.
    pub spare: bool,
    /// Memoria veloce (anche `spare`: niente di ciò che ha conta): un SSD con una copia di ciò che si legge spesso.
    pub fast: bool,
    /// Disco rotante: con uno così serve la memoria veloce.
    pub slow: bool,
    /// Appena entrato (o tornato): i suoi blocchi si stanno ricostruendo.
    pub rebuilding: bool,
    /// Sta uscendo dal pool: i suoi dati passano sugli altri.
    pub leaving: bool,
}

/// Lavoro sul pool in corso in sottofondo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub kind: WorkKind,
    pub percent: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkKind {
    /// Verifica.
    Check,
    /// Ricostruzione di un disco.
    Rebuild,
    /// Un disco sta uscendo dal pool.
    Leave,
    /// Un volume cambia protezione (`PoolVol::to`).
    Protect,
}

/// Un volume del pool con la sua protezione.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolVol {
    pub name: String,
    pub protection: Protection,
    /// Byte usati, se noti (copie, parità e snapshot esclusi).
    pub used: Option<u64>,
    /// Volume cifrato la cui chiave non è caricata: si apre con la passphrase.
    pub locked: bool,
    /// Protezione d'arrivo, se sta cambiando in sottofondo.
    pub to: Option<Protection>,
    /// Byte oltre i quali il volume non cresce, e byte che nessun altro volume può prendere. 0: nessuno.
    pub quota: u64,
    pub reserve: u64,
    /// I nomi dei file non distinguono maiuscole e minuscole.
    pub nocase: bool,
    pub seal: Seal,
    pub copies: Copies,
}

/// Copie automatiche (snapshot) di un volume.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copies {
    pub every: Every,
    /// Giorni in cui ogni copia nuova non si può cancellare.
    pub hold: u16,
    /// Quante ce ne sono adesso, e quando è nata l'ultima (secondi dal 1970).
    pub count: usize,
    pub last: i64,
}

/// Ogni quanto si fa una copia. Le vecchie si diradano da sole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Every {
    #[default]
    Never,
    Hour,
    Day,
}

impl Every {
    pub const ALL: [Every; 3] = [Every::Never, Every::Hour, Every::Day];
    /// Giorni di blocco che si possono scegliere.
    pub const HOLDS: [u16; 5] = [0, 1, 7, 14, 30];
    pub fn name(self) -> &'static str {
        match self {
            Every::Never => "Spente",
            Every::Hour => "Ogni ora",
            Every::Day => "Ogni giorno",
        }
    }
    /// Quali copie restano.
    pub fn explain(self) -> &'static str {
        match self {
            Every::Never => "Nessuna copia nuova. Quelle già fatte restano.",
            Every::Hour => "Restano una all'ora per un giorno, una al giorno per una settimana, una a settimana per un mese.",
            Every::Day => "Restano una al giorno per una settimana, una a settimana per un mese, una al mese per tre mesi.",
        }
    }
    pub fn plan(self, hold: u16) -> Option<kintsugi::plan::Plan> {
        let p = kintsugi::plan::Plan { weekly: 4, daily: 7, hold_days: hold, ..Default::default() };
        match self {
            Every::Never => None,
            Every::Hour => Some(kintsugi::plan::Plan { hourly: 24, ..p }),
            Every::Day => Some(kintsugi::plan::Plan { monthly: 3, ..p }),
        }
    }
    pub fn of(p: Option<kintsugi::plan::Plan>) -> Every {
        match p {
            None => Every::Never,
            Some(p) if p.hourly > 0 => Every::Hour,
            Some(_) => Every::Day,
        }
    }
}

impl Copies {
    /// Le copie automatiche del volume `ds`.
    pub fn of(p: &kintsugi::Pool, ds: kintsugi::DsId) -> Copies {
        let Ok(i) = p.info(ds) else { return Copies::default() };
        let all = p.datasets();
        let autos = || all.iter().filter(|s| s.kind == kintsugi::DsKind::Snapshot && s.origin == ds && s.name.contains("@auto-"));
        Copies { every: Every::of(i.plan), hold: i.plan.map_or(0, |p| p.hold_days), count: autos().count(), last: autos().map(|s| s.made).max().unwrap_or(0) }
    }
}

/// Volume sigillato: si legge soltanto, e solo se la firma è buona.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seal {
    #[default]
    No,
    /// Firma e contenuto a posto; numero di build firmato.
    Good(u32),
    /// Firma non valida o contenuto diverso: resta chiuso.
    Bad,
}

impl Seal {
    pub fn text(self) -> Option<String> {
        match self {
            Seal::No => None,
            Seal::Good(b) => Some(format!("Sigillato: build {b}, firma valida. Si legge soltanto")),
            Seal::Bad => Some("Il sigillo non torna: il volume resta chiuso".into()),
        }
    }
}

/// Nome mostrato del volume di sistema: non ha un limite, perché senza spazio il sistema non lavora.
pub const SYSTEM: &str = "Sistema";

/// Richiesta dell'app al sistema (il pool vero lo tocca chi ospita l'app).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PoolReq {
    NewVolume { name: String, protection: Protection, passphrase: Option<String> },
    Unlock { name: String, passphrase: String },
    /// Aggiunge al pool, a caldo, la partizione vuota `guid` del disco `disk` (indice nella lista dei
    /// dischi dell'app, la stessa di chi la ospita). Il tipo GPT è già Kintsugi.
    AddDisk { disk: usize, guid: Guid },
    /// Come `AddDisk`, ma di scorta: non dà spazio, sostituisce da solo un disco rotto.
    AddSpare { disk: usize, guid: Guid },
    /// Come `AddDisk`, ma è un SSD che fa da memoria veloce: non dà spazio, e se si perde non si perde niente.
    AddFast { disk: usize, guid: Guid },
    /// Mette la partizione vuota `guid` del disco `disk` al posto del disco `n` del pool, che manca.
    ReplaceDisk { n: usize, disk: usize, guid: Guid },
    /// Cambia la protezione di un volume esistente, dati già scritti compresi, in sottofondo.
    Protect { name: String, protection: Protection },
    /// Limite e spazio garantito di un volume, in byte (0: nessuno).
    Limits { name: String, quota: u64, reserve: u64 },
    /// Il volume non distingue più le maiuscole nei nomi dei file, o torna a distinguerle.
    Names { name: String, nocase: bool },
    /// Copie automatiche del volume: ogni quanto, e per quanti giorni non si cancellano.
    Copies { name: String, every: Every, hold: u16 },
    /// Toglie il disco `n` del pool: i suoi blocchi passano prima sugli altri, in sottofondo.
    RemoveDisk(usize),
    /// Ripensamento: il disco che sta uscendo resta nel pool.
    KeepDisk,
    /// Verifica (scrub) e TRIM del pool. Va avanti in sottofondo (`PoolInfo::work`).
    Check,
    /// La cifratura di tutto il pool: `now` è la password di adesso (vuota se non c'è), `new` la nuova.
    Cover { act: Cover, now: String, new: String },
}

/// Cosa si fa alla cifratura di tutto il pool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cover {
    Encrypt,
    Password,
    /// Una chiave di recupero nuova: quella di prima non apre più.
    Recovery,
    Decrypt,
}

impl Cover {
    pub fn name(self) -> &'static str {
        match self {
            Cover::Encrypt => "Cifra tutto",
            Cover::Password => "Cambia la password",
            Cover::Recovery => "Nuova chiave di recupero",
            Cover::Decrypt => "Togli la cifratura",
        }
    }
    /// Serve una password nuova.
    pub fn renews(self) -> bool {
        matches!(self, Cover::Encrypt | Cover::Password)
    }
}

/// A che punto è la cifratura di tutto il pool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Covered {
    /// Cifrato, o lo sta diventando; falso mentre si toglie.
    pub on: bool,
    /// 100: finito.
    pub percent: u8,
}

/// Il pool come lo vede la schermata: dischi e volumi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PoolInfo {
    pub devs: Vec<PoolDev>,
    pub vols: Vec<PoolVol>,
    pub work: Option<Work>,
    /// `None`: in chiaro.
    pub cover: Option<Covered>,
}

impl PoolInfo {
    /// Quel che si può fare adesso alla cifratura.
    pub fn covers(&self) -> &'static [Cover] {
        match self.cover {
            Some(Covered { on: true, .. }) => &[Cover::Password, Cover::Recovery, Cover::Decrypt],
            _ => &[Cover::Encrypt],
        }
    }
    /// Dischi con dati: le scorte non contano finché non entrano.
    pub fn members(&self) -> impl Iterator<Item = &PoolDev> {
        self.devs.iter().filter(|d| !d.spare)
    }
    pub fn working(&self) -> usize {
        self.members().filter(|d| !d.failed).count()
    }
    pub fn failed(&self) -> usize {
        self.members().filter(|d| d.failed).count()
    }
    /// Un disco non ha ancora tutti i suoi blocchi: la protezione non è piena.
    pub fn rebuilding(&self) -> bool {
        self.members().any(|d| d.rebuilding)
    }
    /// Scorte pronte.
    pub fn spares(&self) -> usize {
        self.devs.iter().filter(|d| d.spare && !d.fast && !d.failed).count()
    }
    /// A che cosa può servire un disco nuovo.
    pub fn uses(&self) -> &'static [Use] {
        if self.members().any(|d| d.slow) && !self.devs.iter().any(|d| d.fast) { &[Use::Space, Use::Spare, Use::Fast] } else { &[Use::Space, Use::Spare] }
    }
    /// Un disco sta uscendo dal pool.
    pub fn leaving(&self) -> bool {
        self.members().any(|d| d.leaving)
    }
    /// Spazio grezzo dei dischi sani, senza quello che sta uscendo.
    pub fn raw(&self) -> u64 {
        self.members().filter(|d| !d.failed && !d.leaving).map(|d| d.bytes).sum()
    }
    pub fn health(&self) -> Health {
        let p: Vec<Protection> = self.vols.iter().map(|v| v.protection).collect();
        health(&p, self.failed())
    }
    /// Spazio utile approssimato per un volume con la protezione `p` sui dischi sani.
    pub fn usable(&self, p: Protection) -> u64 {
        let v: Vec<u64> = self.members().filter(|d| !d.failed && !d.leaving).map(|d| d.bytes).collect();
        p.usable(&v)
    }
    /// Taglie da proporre per limite e spazio garantito di un volume con la protezione `p`: nessuna, poi
    /// 1, 2, 5, 10… da un millesimo dello spazio utile in su.
    pub fn sizes(&self, p: Protection) -> Vec<u64> {
        let max = self.usable(p);
        let steps = (20..60).step_by(10).flat_map(|k| [1, 2, 5, 10, 20, 50, 100, 200, 500].map(|n: u64| n << k));
        core::iter::once(0).chain(steps.filter(|s| *s >= max / 1000 && *s <= max)).collect()
    }
    /// Un volume sigillato non conta: se si perde, il sistema lo rifà.
    pub fn at_risk(&self) -> Vec<&str> {
        self.vols.iter().filter(|v| v.protection.tolerates() == 0 && v.seal == Seal::No).map(|v| v.name.as_str()).collect()
    }
    /// Controlla un nuovo volume: `Err` col motivo in italiano.
    pub fn check_new(&self, name: &str, p: Protection) -> Result<(), String> {
        let n = name.trim();
        if n.is_empty() {
            return Err("Dai un nome al volume".into());
        }
        if self.vols.iter().any(|v| v.name.eq_ignore_ascii_case(n)) {
            return Err("Esiste già un volume con questo nome".into());
        }
        if p.fit(self.working()) == Fit::Impossible {
            return Err(p.explain(self.working()));
        }
        Ok(())
    }
}

/// Giorni tra due verifiche complete del pool di sistema.
pub const SCRUB_DAYS: u32 = 7;

/// Giorni dal 1970-01-01 (calendario gregoriano), dalla data dell'orologio.
pub fn days(y: u32, m: u32, d: u32) -> u32 {
    let (y, m) = if m <= 2 { (y as i64 - 1, m as i64 + 9) } else { (y as i64, m as i64 - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468).max(0) as u32
}

/// La verifica programmata è dovuta: mai fatta, fatta da `SCRUB_DAYS` giorni o più, oppure
/// l'orologio è tornato indietro (meglio una verifica in più che una in meno).
pub fn scrub_due(last: Option<u32>, today: u32) -> bool {
    match last {
        None => true,
        Some(l) => today < l || today - l >= SCRUB_DAYS,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn giorni_e_verifica_programmata() {
        use super::{days, scrub_due};
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2000, 3, 1), 11_017);
        assert_eq!(days(2026, 12, 21) - days(2026, 12, 14), 7);
        assert_eq!(days(2025, 1, 1) - days(2024, 12, 31), 1);
        assert_eq!(days(2024, 3, 1) - days(2024, 2, 28), 2, "anno bisestile");
        let t = days(2026, 12, 21);
        assert!(scrub_due(None, t));
        assert!(!scrub_due(Some(t - 6), t));
        assert!(scrub_due(Some(t - 7), t));
        assert!(scrub_due(Some(t + 3), t), "orologio indietro");
    }

    use super::*;
    const TB: u64 = 1_000_000_000_000;

    #[test]
    fn capacita_utile() {
        assert_eq!(Protection::None.usable(&[TB; 4]), 4 * TB);
        assert_eq!(Protection::Copies2.usable(&[TB; 4]), 2 * TB);
        assert_eq!(Protection::Parity(1).usable(&[TB; 4]), 3 * TB);
        assert_eq!(Protection::Parity(2).usable(&[TB; 4]), 2 * TB);
        assert_eq!(Protection::Parity(2).usable(&[TB; 6]), 4 * TB);
    }

    #[test]
    fn pochi_dischi() {
        // Parità 2 su 3 dischi: ripiega sulle copie (3 copie = regge 2).
        assert_eq!(Protection::Parity(2).fit(3), Fit::Mirror);
        assert_eq!(Protection::Parity(2).usable(&[TB; 3]), TB);
        // Su 2 dischi la parità 2 non regge nemmeno così.
        assert_eq!(Protection::Parity(2).fit(2), Fit::Impossible);
        assert_eq!(Protection::Copies2.fit(1), Fit::Impossible);
        assert_eq!(Protection::None.fit(1), Fit::Ok);
        assert_eq!(Protection::Copies3.usable(&[TB / 2; 2]), 0);
        // Misure diverse: lo spazio in più di un disco solo non si può proteggere.
        assert_eq!(Protection::Copies2.usable(&[9 * TB, 6 * TB]), 6 * TB);
        assert_eq!(Protection::Copies2.usable(&[2 * TB, 3 * TB, 4 * TB]), 9 * TB / 2);
        assert_eq!(Protection::Copies3.usable(&[TB, 2 * TB, 9 * TB]), TB);
        assert_eq!(Protection::None.usable(&[TB, 2 * TB]), 3 * TB);
        assert_eq!(Protection::Parity(1).usable(&[2 * TB, 4 * TB, 4 * TB]), 6 * TB);
        assert_eq!(Protection::Parity(2).usable(&[TB, 2 * TB, 2 * TB, 9 * TB]), 3 * TB);
        assert_eq!(Protection::None.fit(0), Fit::Impossible);
    }

    #[test]
    fn salute_del_pool() {
        let v = [Protection::Copies2, Protection::Parity(2)];
        assert_eq!(health(&v, 0), Health::Online);
        assert_eq!(health(&v, 1), Health::Degraded);
        assert_eq!(health(&v, 2), Health::Faulted, "la copia doppia non regge due dischi");
        assert_eq!(health(&[Protection::None], 1), Health::Faulted);
    }

    #[test]
    fn valori_per_kintsugi_e_avvisi() {
        for p in Protection::ALL {
            let (c, k) = p.props();
            assert!(c >= 1 && c <= 4 && k <= 3);
            assert!(k == 0 || c > k, "parità: copie > parità (vincolo del puntatore)");
        }
        let v = [("cache".to_string(), Protection::None), ("foto".to_string(), Protection::Parity(2))];
        assert_eq!(at_risk(&v), ["cache"]);
        assert!(Protection::Parity(2).explain(2).contains("almeno 4"));
        assert!(Protection::Parity(1).explain(4).contains("1 disco"));
    }

    #[test]
    fn pool_info_e_nuovo_volume() {
        let dev = |n: &str, failed| PoolDev { name: n.into(), bytes: 2 * TB, failed, ..Default::default() };
        let mut p = PoolInfo { devs: vec![dev("a", false), dev("b", false), dev("c", false), dev("d", true)], vols: vec![PoolVol { name: "Foto".into(), protection: Protection::Parity(1), used: Some(TB / 2), locked: false, to: None, ..Default::default() }], work: None, cover: None };
        assert_eq!((p.working(), p.failed(), p.raw()), (3, 1, 6 * TB));
        assert_eq!(p.health(), Health::Degraded);
        assert_eq!(p.usable(Protection::Parity(1)), 4 * TB);
        let s = p.sizes(Protection::Parity(1));
        assert!(s[0] == 0 && s.len() > 8 && s.len() < 14 && s.windows(2).all(|w| w[0] < w[1]) && *s.last().unwrap() <= 4 * TB, "{s:?}");
        assert!(p.check_new("foto", Protection::None).is_err(), "nome duplicato senza badare alle maiuscole");
        assert!(p.check_new("  ", Protection::None).is_err());
        assert!(p.check_new("Film", Protection::Parity(2)).is_ok(), "su 3 dischi ripiega sulle copie");
        assert!(p.check_new("Film", Protection::Parity(3)).is_err());
        p.vols.push(PoolVol { name: "cache".into(), protection: Protection::None, used: None, locked: false, to: None, ..Default::default() });
        assert_eq!(p.health(), Health::Faulted);
        assert_eq!(p.at_risk(), ["cache"]);
    }
}
