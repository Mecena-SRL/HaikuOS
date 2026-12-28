//! Un programma che si ferma: i punti di sosta, un passo alla volta, le variabili come albero, espressioni provate lì.
//! L'interprete non si sospende: ogni volta il programma riparte dall'inizio, con lo stesso orologio e gli stessi numeri
//! a caso, e si ferma un po' più in là. Così non serve tenere vivo niente, e provare un'espressione non cambia nulla.
use super::*;

/// Giri di ciclo e chiamate (una riga ne vale dieci): oltre, il programma non finisce mai.
const PASSI: u64 = 30_000_000;
/// Quanto si scende nei valori, quante cose se ne mostrano per ognuno e in tutto.
const FONDO: u8 = 4;
const PER_UNO: usize = 40;
const IN_TUTTO: usize = 600;
/// Righe della console che si tengono: le ultime.
const RIGHE: usize = 500;

/// Fin dove si va.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Passo {
    /// Al prossimo punto di sosta.
    #[default]
    Via,
    /// Dov'era: per provare un'espressione.
    Qui,
    /// Alla prossima riga di questa funzione, o di chi l'ha chiamata.
    Avanti,
    /// Alla prossima riga, anche dentro la funzione che si sta per chiamare.
    Dentro,
    /// Fuori da questa funzione.
    Fuori,
}

/// Dove si è fermi: la riga (da 1), quante istruzioni prima, quante funzioni una dentro l'altra.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Punto {
    pub riga: u32,
    n: u64,
    fondo: u32,
}

/// Una riga dell'albero dei valori.
#[derive(Clone, PartialEq, Debug)]
pub struct Voce {
    pub liv: u8,
    pub nome: String,
    pub valore: String,
    pub figli: bool,
    /// Del programma intero, non della funzione dove si è.
    pub globale: bool,
}

#[derive(Default)]
pub struct Corsa<'a> {
    /// Le righe dei punti di sosta, da 1.
    pub punti: &'a [u32],
    pub da: Option<Punto>,
    pub passo: Passo,
    /// Espressioni da provare dove ci si ferma, o alla fine.
    pub prove: &'a [String],
    pub ora: f64,
}

#[derive(Default, Debug)]
pub struct Esito {
    pub log: Vec<String>,
    pub fermo: Option<Punto>,
    pub errore: Option<(u32, String)>,
    pub voci: Vec<Voce>,
    pub prove: Vec<Result<String, String>>,
}

pub(super) struct Sosta {
    punti: Vec<u32>,
    da: Option<Punto>,
    passo: Passo,
    prove: Vec<String>,
    /// Quante proprietà aveva l'oggetto globale prima del programma.
    base: usize,
    n: u64,
    riga: u32,
    esito: Option<Esito>,
}

/// Dove si è: gli ambiti, dal più interno, e l'ambiente di quello.
type Qui<'a> = Option<(&'a Site, Option<O>)>;

/// Le righe dove ci si può fermare.
fn ferme(c: &Code, out: &mut Vec<u32>) {
    out.extend(c.evals.iter().map(|e| e.line).filter(|l| *l > 0));
    c.fns.iter().filter_map(|f| f.code.get()).for_each(|f| ferme(f, out));
}

pub fn corri(src: &str, c: &Corsa) -> Esito {
    let mut it = Interp::new();
    it.max_steps = PASSI;
    it.set_clock(c.ora);
    let code = match it.compile(Interp::source(src, ""), Goal::Steps, None) {
        Ok(c) => c.0,
        Err(e) => {
            let e = it.describe(&e);
            let (m, r) = e.rsplit_once(" (line ").unwrap_or((&e, "1"));
            return Esito { errore: Some((r.trim_end_matches(')').parse().unwrap_or(1), m.into())), ..Default::default() };
        }
    };
    // Su una riga vuota, o in mezzo a un'istruzione, ci si ferma alla prossima che comincia.
    let mut righe = Vec::new();
    ferme(&code, &mut righe);
    let punti = c.punti.iter().filter_map(|&p| righe.iter().copied().filter(|&r| r >= p).min()).collect();
    let base = it.heap[it.global].props.v.len();
    it.sosta = Some(Box::new(Sosta { punti, da: c.da, passo: c.passo, prove: c.prove.into(), base, n: 0, riga: 0, esito: None }));
    let mut e = it.exec(code, it.global.into(), None).err().map(|e| it.describe(&e));
    it.run_jobs();
    let limite = it.vclock + 10_000.0;
    for _ in 0..10_000 {
        let n = it.log.len();
        if e.is_some() || it.halt.is_some() || !it.fire(limite, true) {
            break;
        }
        it.run_jobs();
        // Un errore in un timer ferma il programma, come negli altri posti.
        if let Some(i) = (n..it.log.len()).find(|&i| it.log[i].starts_with("Uncaught ")) {
            e = Some(it.log.remove(i)[9..].into());
        }
    }
    let Some(s) = it.sosta.take() else { return Esito::default() };
    if let Some(e) = s.esito {
        return e;
    }
    let errore = e.or_else(|| it.halt.map(String::from)).map(|e| (s.riga, e));
    // Anche finito si guardano i valori e si prova.
    it.fermati(None, errore, None, base, &s.prove)
}

impl Interp {
    /// Si sta per eseguire la riga di `a`: ci si ferma?
    #[inline(never)]
    pub(super) fn riga(&mut self, a: &Site, env: Option<O>) -> Result<(), Value> {
        self.host.doc.toil(10);
        let fondo = self.frames.len() as u32;
        let Some(s) = self.sosta.as_deref_mut() else { return Ok(()) };
        (s.n, s.riga) = (s.n + 1, a.line);
        let q = s.da.map_or(0, |d| d.n);
        let giu = s.da.map_or(0, |d| d.fondo);
        let si = match s.passo {
            Passo::Qui => s.n == q,
            _ if s.n <= q => false,
            Passo::Dentro => true,
            Passo::Avanti if fondo <= giu => true,
            Passo::Fuori if fondo < giu => true,
            // Anche a passi, un punto di sosta ferma.
            _ => s.punti.contains(&a.line),
        };
        if !si {
            return Ok(());
        }
        let Some(mut s) = self.sosta.take() else { return Ok(()) };
        s.esito = Some(self.fermati(Some(Punto { riga: a.line, n: s.n, fondo }), None, Some((a, env)), s.base, &s.prove));
        self.sosta = Some(s);
        // Da qui ogni istruzione è un errore: si esce da tutto, anche dai `try`.
        self.stop("fermo")
    }

    fn fermati(&mut self, fermo: Option<Punto>, errore: Option<(u32, String)>, qui: Qui, base: usize, prove: &[String]) -> Esito {
        let voci = self.voci(qui, base);
        let via = self.log.len().saturating_sub(RIGHE);
        let log = self.log.split_off(via);
        let mut fatte = Vec::new();
        for p in prove {
            (self.steps, self.halt) = (0, None);
            fatte.push(match self.prova(p, qui) {
                Ok(v) => Ok(self.inspect(&v, 1)),
                Err(e) => Err(self.describe(&e)),
            });
        }
        Esito { log, fermo, errore, voci, prove: fatte }
    }

    /// Un'espressione, come un `eval` scritto lì.
    fn prova(&mut self, p: &str, qui: Qui) -> Res {
        let Some((a, env)) = qui else { return self.indirect_eval(&p.into()) };
        let src = Source { eval: true, value: true, ..Self::source(p, "") };
        let (c, _) = self.compile(src, Goal::Eval(parse::eval_cx(a.fl), a.fl & STRICT != 0), Some(a.scope.clone()))?;
        let this = self.frames.last().map_or(Value::Undef, |f| f.this.clone());
        self.exec(c, this, env)
    }

    /// Quel che si vede da qui: prima la funzione (da fuori a dentro), poi il programma. Le funzioni no, e nemmeno
    /// quel che non è ancora nato.
    fn voci(&mut self, qui: Qui, base: usize) -> Vec<Voce> {
        let mut ambienti = Vec::new();
        if let Some((a, mut env)) = qui {
            for s in a.scope.outward() {
                let Some(e) = env.filter(|_| s.env()) else { continue };
                ambienti.push(s.names().map(|(n, i)| (n.clone(), self.heap[e].elems.get(i as usize).cloned().unwrap_or(Value::Hole))).collect::<Vec<_>>());
                env = self.heap[e].proto;
            }
        }
        // Un nome di dentro copre quello di fuori.
        let mut visti: Vec<Str> = Vec::new();
        for v in &mut ambienti {
            v.retain(|(n, _)| !visti.contains(n));
            visti.extend(v.iter().map(|x| x.0.clone()));
        }
        let globali = self.heap[self.global].props.v.iter().skip(base).chain(&self.lex.v);
        let globali = globali.filter_map(|p| Some((p.k.clone()?, p.v.clone()))).filter(|(n, _)| !visti.contains(n)).collect();
        let mut o = Vec::new();
        for (globale, v) in ambienti.into_iter().rev().map(|v| (false, v)).chain([(true, globali)]) {
            for (n, v) in v {
                if !matches!(v, Value::Hole | Value::Acc(..)) && !n.as_str().starts_with('%') && !matches!(n.as_str(), "this" | "arguments") && !self.is_callable(&v) {
                    self.apri(&mut o, 0, n.as_str(), &v, globale);
                }
            }
        }
        o
    }

    fn apri(&mut self, o: &mut Vec<Voce>, liv: u8, nome: &str, v: &Value, globale: bool) {
        let (valore, dentro) = self.breve(v);
        o.push(Voce { liv, nome: nome.into(), valore, figli: !dentro.is_empty() && liv < FONDO, globale });
        if liv < FONDO {
            let n = dentro.len();
            for (k, v) in dentro.into_iter().take(PER_UNO) {
                if o.len() < IN_TUTTO {
                    self.apri(o, liv + 1, &k, &v, globale);
                }
            }
            if n > PER_UNO {
                o.push(Voce { liv: liv + 1, nome: "…".into(), valore: format!("+{}", n - PER_UNO), figli: false, globale });
            }
        }
    }

    /// Un valore in poche lettere, e quel che ha dentro. Nessun codice del programma parte per mostrarlo.
    fn breve(&mut self, v: &Value) -> (String, Vec<(String, Value)>) {
        let x = match v {
            Value::Str(s) => {
                let t: String = s.as_str().chars().take(80).collect();
                return (format!("\"{}{}\"", t.replace('\n', "⏎"), if t.len() < s.as_str().len() { "…" } else { "" }), Vec::new());
            }
            Value::Obj(x) => *x,
            _ => return (self.inspect(v, 1), Vec::new()),
        };
        let nome = self.class_name(x);
        let o = &self.heap[x];
        let mut dentro: Vec<(String, Value)> = match &o.kind {
            _ if self.is_callable(v) => return ("function".into(), Vec::new()),
            Kind::Error | Kind::Date(_) | Kind::Regex(_) | Kind::Prim(_) | Kind::Proxy(_) | Kind::View(_) => return (self.inspect(v, 1), Vec::new()),
            Kind::Map(c) => c.pairs().map(|(k, v)| (chiave(k), v.clone())).collect(),
            Kind::Set(c) => c.pairs().enumerate().map(|(i, x)| (format!("[{i}]"), x.0.clone())).collect(),
            k => {
                let serie = matches!(k, Kind::Array(_));
                let e = o.elems.iter().enumerate().map(|(i, v)| (if serie { format!("[{i}]") } else { i.to_string() }, v.clone()));
                e.filter(|x| !matches!(x.1, Value::Hole)).collect()
            }
        };
        // I campi privati (`#x`) si vedono, i simboli no.
        let suoi = o.props.iter().filter(|(k, p)| (k.is(PRIV) || !k.is(SYM)) && !matches!(p.v, Value::Acc(..)) && !self.is_callable(&p.v) && !(matches!(o.kind, Kind::Array(_)) && k.as_str() == "length"));
        dentro.extend(suoi.map(|(k, p)| (k.as_str().to_string(), p.v.clone())));
        (format!("{nome}, {}", dentro.len()), dentro)
    }
}

fn chiave(k: &Value) -> String {
    match k {
        Value::Str(s) => s.as_str().chars().take(40).collect(),
        Value::Obj(_) => "{…}".into(),
        k => k.as_num().map_or("…".into(), num_str),
    }
}
