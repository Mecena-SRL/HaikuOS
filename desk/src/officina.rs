//! `apt install nome`, il link di un progetto GitHub, di un'app di Flathub o di un programma per Windows, i `.deb`, i `.rpm`, gli AppImage e gli installer `.sh`
//! diventano app: le prepara l'officina (`apps/officina`), un programma Linux
//! nostro che gira nel layer, isolato. Lei cerca, scarica, controlla e mette insieme; qui arrivano i pezzi,
//! che vanno sul disco man mano, e alla fine il sistema firma (`pacchetti::coda`) e mette in Applicazioni.
use crate::app::estensione;
use crate::fs::{Fs, Id, Kind};
use crate::linux::{hooks, Root, Run, CASA};
use crate::pacchetti::{self, Op};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_cushion::files::What;
use haiku_pkg::capo::{capo_len, Capo, START};
use haiku_pkg::Origin;

/// Cosa installerebbe.
#[derive(Clone, Debug, PartialEq)]
pub struct Scheda {
    pub nome: String,
    pub versione: String,
    /// Pacchetti, compreso lui, e byte da scaricare. Zero: è già tutto qui, e i byte sono quanto è grande.
    pub pezzi: u32,
    pub byte: u64,
    /// Il progetto, `github.com/chi/cosa`, o `flathub.org`; vuoto se viene da Ubuntu.
    pub da: String,
    /// Va compilata qui, ed è scritta in questa lingua; vuoto se è già pronta.
    pub fare: String,
    pub cosa: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stato {
    Lavora,
    /// Aspetta un sì (`rispondi`).
    Chiede,
    /// In Applicazioni, con questo numero.
    Fatta(u8),
    Errore(String),
}

/// Quello che l'officina dice e i pezzi dell'app che arrivano.
#[derive(Default)]
pub struct Banco {
    riga: Vec<u8>,
    pub percento: u8,
    pub testo: String,
    pub scheda: Option<Scheda>,
    motivo: Option<String>,
    /// Le ultime righe di chi compila.
    pub registro: Vec<String>,
    /// Il capo, finché non c'è tutto; poi solo lui. `id` vuoto: non ancora letto.
    capo: Vec<u8>,
    id: String,
    /// Byte arrivati e quanti devono essere.
    at: u64,
    fine: u64,
}

impl Banco {
    /// Righe dell'officina: come sono fatte lo dice `apps/officina/src/main.rs`.
    pub fn dice(&mut self, b: &[u8]) {
        self.riga.extend_from_slice(b);
        while let Some(k) = self.riga.iter().position(|&c| c == b'\n') {
            let l = String::from_utf8_lossy(&self.riga[..k]).into_owned();
            self.riga.drain(..=k);
            let mut c = l.chars();
            match (c.next(), c.as_str()) {
                (Some('@'), r) => {
                    let (n, t) = r.split_once(' ').unwrap_or((r, ""));
                    (self.percento, self.testo) = (n.parse().unwrap_or(0).min(100), t.into());
                }
                (Some('#'), r) => {
                    let v: Vec<&str> = r.splitn(7, '\t').collect();
                    if let [nome, versione, pezzi, byte, da, fare, cosa] = v[..] {
                        self.scheda = Some(Scheda { nome: nome.into(), versione: versione.into(), pezzi: pezzi.parse().unwrap_or(1), byte: byte.parse().unwrap_or(0), da: da.into(), fare: fare.into(), cosa: cosa.into() });
                    }
                }
                (Some('!'), r) => self.motivo = Some(r.into()),
                (Some('|'), r) => {
                    if self.registro.len() == 40 {
                        self.registro.remove(0);
                    }
                    self.registro.push(r.chars().take(300).collect());
                }
                // Un guasto suo, non un messaggio.
                _ if !l.is_empty() => _ = self.motivo.get_or_insert(l),
                _ => {}
            }
        }
    }

    /// Un pezzo dell'app: prima il capo, poi tutto va sul disco.
    pub fn riceve(&mut self, fs: &Fs, b: &[u8]) -> Result<(), String> {
        let rotta = || String::from("L'officina ha fatto un pacchetto sbagliato.");
        if self.id.is_empty() {
            self.capo.extend_from_slice(b);
            if self.capo.len() < START {
                return Ok(());
            }
            let n = capo_len(&self.capo).and_then(Result::ok).ok_or_else(rotta)?;
            if self.capo.len() < n {
                return Ok(());
            }
            let c = Capo::parse(&self.capo[..n], u64::MAX).map_err(|_| rotta())?;
            let a = pacchetti::app_del_capo(&c, |_, _| None).filter(|a| matches!((a.origin, a.id.split_once('.')), (Origin::Linux, Some(("linux", _))) | (Origin::Windows, Some(("windows", _))) | (Origin::Mac, Some(("mac", _))))).ok_or_else(rotta)?;
            pacchetti::puo_entrare(fs, &a)?;
            self.fine = c.files.iter().map(|f| f.at + f.size).max().unwrap_or(0).max(n as u64);
            self.id = a.id;
            let resto = self.capo.split_off(n);
            let capo = core::mem::take(&mut self.capo);
            self.scrivi(&capo)?;
            self.capo = capo;
            return self.scrivi(&resto);
        }
        self.scrivi(b)
    }

    fn scrivi(&mut self, b: &[u8]) -> Result<(), String> {
        if b.is_empty() {
            return Ok(());
        }
        if self.at + b.len() as u64 > self.fine || !pacchetti::disco(Op::Pezzo(&self.id, self.at, b)) {
            return Err("Il disco non l'ha salvata: forse non c'è più posto.".into());
        }
        self.at += b.len() as u64;
        Ok(())
    }

    /// Sono arrivati tutti: firma, e l'app entra in Applicazioni.
    pub fn finisce(&mut self, fs: &mut Fs, now: u32) -> Result<u8, String> {
        if self.id.is_empty() || self.at != self.fine {
            return Err("L'officina si è fermata prima della fine.".into());
        }
        let no = "Il disco non l'ha salvata: forse non c'è più posto.";
        let coda = pacchetti::coda(&self.capo).ok_or(no)?;
        self.fine += coda.len() as u64;
        self.scrivi(&coda)?;
        let id = core::mem::take(&mut self.id);
        if !pacchetti::disco(Op::Metti(&id)) {
            return Err(no.into());
        }
        let a = pacchetti::rileggi(&id, self.fine, false).ok_or(no)?;
        pacchetti::metti(fs, a, self.fine, now).ok_or_else(|| "Ci sono troppe app.".into())
    }
}

impl Drop for Banco {
    /// Lasciata a metà: sul disco non resta niente.
    fn drop(&mut self) {
        if !self.id.is_empty() {
            pacchetti::disco(Op::Lascia(&self.id));
        }
    }
}

/// L'id di un pacchetto Ubuntu, dopo `linux.`: come lo fa `apps/officina`. A 32 bit (`xfig:i386`) è lo stesso.
pub fn id(nome: &str) -> String {
    nome.trim_end_matches(":i386").chars().map(|c| match c { 'a'..='z' | '0'..='9' | '-' => c, '+' => 'p', _ => '-' }).collect()
}

/// Il link di un progetto GitHub, di un'app di Flathub (o il suo nome intero, `info.febvre.Komikku`), di WhatsApp, di un programma
/// per Windows o Mac? Il resto lo guarda l'officina.
pub fn link(t: &str) -> bool {
    if t.starts_with("https://") && windows(t) {
        return t.len() < 1000 && t.bytes().all(|c| c.is_ascii_graphic());
    }
    let t = t.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
    let intero = t.matches('.').count() > 1 && t.starts_with(|c: char| c.is_ascii_lowercase()) && !t.contains('/') && !pacchetto(t) && t.split('.').next().is_some_and(|p| p.bytes().all(|c| c.is_ascii_alphabetic()));
    let wa = matches!(t.split('/').next(), Some("whatsapp.com" | "web.whatsapp.com"));
    (intero || wa || t.starts_with("github.com/") || t.starts_with("flathub.org/")) && t.len() < 300 && t.bytes().all(|c| c.is_ascii_graphic())
}

/// Un programma per Windows o Mac, dal nome: qui lo prepara la scrivania, se basta la memoria (`exe`).
fn windows(nome: &str) -> bool {
    let e = estensione(nome.split(['?', '#']).next().unwrap_or(""));
    matches!(&*e, "exe" | "msi" | "zip" | "dmg" | "pkg" | "appinstaller") || haiku_scarta::MSIX.contains(&&*e)
}

/// Un file da cui l'officina sa fare un'app: un pacchetto Debian o Fedora, un installer, un AppImage, il rimando a Flathub o a un'app di Windows (`.appinstaller`), un programma
/// Java, uno script.
pub fn pacchetto(nome: &str) -> bool {
    matches!(estensione(nome).as_str(), "deb" | "rpm" | "run" | "jar" | "appimage" | "flatpakref" | "appinstaller" | "lua" | "php") || script(nome)
}

/// Un testo che è un programma: con un doppio clic parte, con «Apri con» si legge. Gli altri linguaggi (Lua, PHP) di solito sono pezzi
/// di qualcos'altro: lì vale il contrario.
pub fn script(nome: &str) -> bool {
    matches!(estensione(nome).as_str(), "sh" | "py" | "pyw" | "pl" | "rb" | "tcl")
}

/// Un programma Linux sciolto, dai byte: a 32 o 64 bit, da far partire (non una libreria, né un pezzo da unire).
pub fn elf(k: &Kind) -> bool {
    matches!(k, Kind::Office(b) if b.starts_with(b"\x7fELF") && b.len() > 64 && (b[16] == 2 || b[16] == 3 && b.windows(9).take(4096).any(|w| w == b"/ld-linux")) && matches!(b[18], 3 | 62))
}

/// Un archivio in cui può esserci un programma Linux, come si davano prima dei pacchetti.
pub fn archivio(nome: &str) -> bool {
    matches!(estensione(nome).as_str(), "tgz" | "txz" | "tar") || nome.to_ascii_lowercase().contains(".tar.")
}

/// L'officina c'è, e un disco per le app anche.
pub fn pronta() -> bool {
    hooks().is_some_and(|h| !h.officina.is_empty()) && pacchetti::coda(&[]).is_some()
}

/// Un'installazione in corso. Buttarla la ferma.
pub struct Officina {
    run: Run,
    pub b: Banco,
    pub stato: Stato,
    risposto: bool,
}

impl Officina {
    /// `cosa`: il nome di un programma di Ubuntu, o un link; o il nome di un file della persona, che è `file`.
    pub fn nuova(fs: &mut Fs, cosa: &str, file: Option<Id>) -> Result<Officina, String> {
        let h = hooks().filter(|h| !h.officina.is_empty()).ok_or("Questo computer non può installare programmi Linux.")?;
        if pacchetti::coda(&[]).is_none() {
            return Err("Prima installa HaikuOS su un disco: qui non c'è dove tenere le app.".into());
        }
        if file.is_none() && !link(cosa) && (cosa.is_empty() || !cosa.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"+-.".contains(&c)) || pacchetto(cosa)) {
            return Err(format!("«{cosa}» non è il nome di un programma, né il link di un progetto GitHub o di un'app di Flathub."));
        }
        let elf = web::inflate::gzip_decompress(h.officina, 8 << 20).map_err(|_| "L'officina è rovinata.")?;
        let mut root = Root::new("user", CASA);
        let put = |root: &mut Root, p: &str, b, x| root.tree.put(p, What::File, b, x).map(|_| ()).map_err(|_| String::from("memoria finita"));
        put(&mut root, "/usr/bin/officina", elf, true)?;
        let arg = match file {
            // È già in memoria: si legge da lì. Una copia di un file grande non ci starebbe.
            Some(f) if crate::linux::reale(fs, f) => {
                root.mostra(fs, f);
                fs.path(f)
            }
            Some(f) => {
                let p = format!("/tmp/{}", fs.node(f).name);
                put(&mut root, &p, pacchetti::byte(fs, f).ok_or("Il file non si legge.")?.into_owned(), false)?;
                p
            }
            None => cosa.into(),
        };
        let nomi = pacchetti::nomi_del_sistema().collect::<Vec<_>>().join(";");
        let mut env = Vec::from([("HAIKU_NOMI".into(), nomi)]);
        if !h.github.is_empty() {
            env.push(("HAIKU_GITHUB".into(), h.github.into()));
        }
        let args = ["officina", "--chiedi", &arg].map(String::from);
        let mut run = Run::start(fs, root, "officina", "/usr/bin/officina", &args, &env, "/", None, None)?;
        run.di_sistema = true;
        let mut b = Banco::default();
        b.testo = crate::lang::tr("Cerco").into();
        Ok(Officina { run, b, stato: Stato::Lavora, risposto: false })
    }

    /// La fa lavorare per `ns`. Vero se c'è qualcosa di nuovo da vedere.
    pub fn step(&mut self, fs: &mut Fs, ns: u64, now: u32) -> bool {
        if matches!(self.stato, Stato::Fatta(_) | Stato::Errore(_)) {
            return false;
        }
        let new = self.run.step(fs, ns);
        self.b.dice(&core::mem::take(&mut self.run.err));
        let out = core::mem::take(&mut self.run.out);
        if let Err(e) = self.b.riceve(fs, &out) {
            self.stato = Stato::Errore(e);
            return true;
        }
        if self.b.scheda.is_some() && !self.risposto {
            self.stato = Stato::Chiede;
        }
        if let Some(c) = self.run.code() {
            self.stato = match if c == 0 { self.b.finisce(fs, now) } else { Err(self.b.motivo.take().unwrap_or_else(|| format!("L'officina si è fermata (stato {c})."))) } {
                Ok(n) => Stato::Fatta(n),
                Err(e) => Stato::Errore(e),
            };
        }
        new
    }

    pub fn avanza(&mut self, fs: &mut Fs, ns: u64) -> bool {
        self.run.avanza(fs, ns)
    }

    /// Sì: scarica e installa.
    pub fn vai(&mut self) {
        if self.stato == Stato::Chiede {
            self.run.type_in(b"s\n");
            (self.risposto, self.stato) = (true, Stato::Lavora);
        }
    }
}

/// Gli attrezzi del cantiere non restano nel sistema né nell'app.
pub const ATTREZZI: &str = "Ci vuole qualche minuto, poi gli attrezzi spariscono";

impl Scheda {
    /// «Si compila qui, da codice in Rust».
    pub fn fare(&self) -> String {
        if self.fare == "sh" {
            return crate::lang::tr("Lo script gira qui, in un sistema vuoto").into();
        }
        format!("{} {}", crate::lang::tr("Si compila qui, da codice in"), self.fare)
    }

    /// «Versione 3.3.0 · 10 pezzi · 4,9 MB da scaricare».
    pub fn pesa(&self) -> String {
        let tr = crate::lang::tr;
        let v = if self.versione.is_empty() { String::new() } else { format!("{} {} · ", tr("Versione"), self.versione) };
        if self.pezzi == 0 {
            return format!("{v}{}", crate::fs::human_size(self.byte));
        }
        format!("{v}{} {} · {} {}", self.pezzi, tr(if self.pezzi == 1 { "pezzo" } else { "pezzi" }), crate::fs::human_size(self.byte), tr("da scaricare"))
    }
}

/// «htop · Versione 3.3.0 · 10 pezzi · 4,9 MB da scaricare».
impl core::fmt::Display for Scheda {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{} · {}", self.nome, self.pesa())
    }
}
