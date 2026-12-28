//! I comandi di un effetto visti da fuori: prima quelli della cornice, poi i suoi. Un comando si riconosce dal
//! nome, non dal posto: aggiungerne uno non rovina i progetti già salvati.
use prisma::audio::fx::{Info, Param};

/// Che cosa muove un comando.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Muove {
    Spento,
    Quanto,
    Esce,
    Sente,
    Pari,
    Ascolta,
    Valore(usize),
}

pub struct Comando {
    /// Come si chiama nei progetti salvati: `soglia`, `2.soglia`, `cornice.quanto`.
    pub chiave: String,
    pub id: u32,
    pub nome: String,
    /// Il gruppo: «Punto 3», «Banda 2».
    pub gruppo: String,
    pub p: Param,
    pub muove: Muove,
    /// Si gira a ottave: fuori va da 0 a 1.
    pub ottave: bool,
    pub pesa: bool,
}

const fn di(id: &'static str, name: &'static str, unit: &'static str, min: f32, max: f32, def: f32, pick: &'static [&'static str]) -> Param {
    Param { id, name, unit, min, max, def, pick, gear: false }
}

const SI: &[&str] = &["No", "Sì"];
static SPENTO: Param = di("cornice.spento", "Spento", "", 0.0, 1.0, 0.0, SI);
static QUANTO: Param = di("cornice.quanto", "Quanto effetto", "%", 0.0, 100.0, 100.0, &[]);
static ESCE: Param = di("cornice.esce", "Volume d'uscita", "dB", -24.0, 24.0, 0.0, &[]);
static SENTE: Param = di("cornice.sente", "Si sente", "", 0.0, 2.0, 0.0, &["Dopo", "Prima", "Solo la differenza"]);
static PARI: Param = di("cornice.pari", "Prima e dopo a volume pari", "", 0.0, 1.0, 1.0, SI);
static ASCOLTA: Param = di("cornice.ascolta", "Ascolta", "", 0.0, 1.0, 0.0, &["Questa traccia", "L'altra traccia"]);

/// Gli effetti che possono lavorare ascoltando un'altra traccia.
pub fn con_orecchio(info: &Info) -> bool {
    matches!(info.id, "equalizzatore" | "compressore" | "transitori" | "porta" | "riverbero" | "eco")
}

/// Allunga il giro del suono o chiede memoria: non lo gira chi suona.
fn pesa(info: &Info, p: &Param) -> bool {
    p.gear
        || match info.id {
            // Il primo punto che cerca i fischi si porta dietro lo spettro.
            "equalizzatore" => p.id == "acceso",
            "compressore" | "sibilanti" | "porta" => p.id == "prima",
            "saturazione" => matches!(p.id, "precisione" | "oscilla"),
            "limitatore" => matches!(p.id, "attacco" | "attacco_da" | "carattere"),
            "intonazione" => p.id == "voce",
            "pulizia" => p.id == "colpetti",
            "eco" => matches!(p.id, "a_tempo" | "ogni" | "ms"),
            _ => false,
        }
}

/// Un numero che resta quello per sempre (FNV-1a), positivo come lo vuole VST3.
fn numero(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193)) & 0x7fff_ffff
}

pub fn comandi(info: &'static Info) -> Vec<Comando> {
    let fai = |chiave: String, nome: String, gruppo: String, p: Param, muove, pesa| Comando { id: numero(&chiave), chiave, nome, gruppo, ottave: p.pick.is_empty() && p.min > 0.0 && p.max / p.min >= 10.0, p, muove, pesa };
    let mut v = Vec::with_capacity(info.len() + 6);
    for (p, m) in [(SPENTO, Muove::Spento), (QUANTO, Muove::Quanto), (ESCE, Muove::Esce), (SENTE, Muove::Sente), (PARI, Muove::Pari), (ASCOLTA, Muove::Ascolta)] {
        if m != Muove::Ascolta || con_orecchio(info) {
            let def = if m == Muove::Quanto { info.mix * 100.0 } else { p.def };
            v.push(fai(p.id.into(), p.name.into(), String::new(), Param { def, ..p }, m, false));
        }
    }
    for i in 0..info.len() {
        let p = *info.param(i);
        let (chiave, nome, gruppo) = match i.checked_sub(info.params.len()) {
            None => {
                // Due modi di dire la stessa cosa («Ogni», a tempo o in ms): fuori non si vedono uno per volta.
                let doppio = info.params.iter().filter(|q| q.name == p.name).count() > 1;
                (p.id.into(), if doppio && !p.unit.is_empty() { format!("{} ({})", p.name, p.unit) } else { p.name.into() }, String::new())
            }
            Some(k) => {
                let k = k / info.each.len();
                let g = format!("{} {}", if info.id == "equalizzatore" { "Punto" } else { "Banda" }, k + 1);
                (format!("{k}.{}", p.id), format!("{g}: {}", if p.id == "acceso" { "acceso" } else { p.name }), g)
            }
        };
        v.push(fai(chiave, nome, gruppo, p, Muove::Valore(i), pesa(info, &p)));
    }
    v
}

impl Comando {
    pub fn limiti(&self) -> (f64, f64) {
        if self.ottave { (0.0, 1.0) } else { (self.p.min as f64, self.p.max as f64) }
    }

    /// Dal valore vero a quello che vede il programma.
    pub fn fuori(&self, v: f32) -> f64 {
        if self.ottave { ((v / self.p.min) as f64).ln() / ((self.p.max / self.p.min) as f64).ln() } else { v as f64 }
    }

    pub fn dentro(&self, x: f64) -> f32 {
        let x = if x.is_finite() { x } else { self.fuori(self.p.def) };
        let v = if self.ottave { self.p.min * ((self.p.max / self.p.min) as f64).powf(x) as f32 } else { x as f32 };
        (if self.p.pick.is_empty() { v } else { v.round() }).clamp(self.p.min, self.p.max)
    }

    pub fn scritto(&self, v: f32) -> String {
        if !self.p.pick.is_empty() {
            return self.p.pick[(v as usize).min(self.p.pick.len() - 1)].into();
        }
        let (v, unit) = if self.p.unit == "Hz" && v >= 1000.0 { (v / 1000.0, "kHz") } else { (v, self.p.unit) };
        let n = format!("{:.*}", if v.abs() < 10.0 { 2 } else { 1 }, v);
        let n = n.trim_end_matches('0').trim_end_matches('.').replace('.', ",");
        let n = if n == "-0" { "0" } else { &n };
        if unit.is_empty() { n.into() } else { format!("{n} {unit}") }
    }

    pub fn letto(&self, s: &str) -> Option<f32> {
        let s = s.trim();
        if let Some(i) = self.p.pick.iter().position(|w| w.eq_ignore_ascii_case(s)) {
            return Some(i as f32);
        }
        let s = s.replace(',', ".").replace('−', "-");
        let fine = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(s.len());
        let v: f32 = s[..fine].parse().ok()?;
        let mille = self.p.unit == "Hz" && s[fine..].trim_start().starts_with(['k', 'K']);
        Some((if mille { v * 1000.0 } else { v }).clamp(self.p.min, self.p.max))
    }
}
