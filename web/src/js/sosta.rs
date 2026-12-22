//! Un programma che si ferma: i punti di sosta, un passo alla volta, le variabili come albero, espressioni provate lì.
//! L'interprete non si sospende: ogni volta il programma riparte dall'inizio, con lo stesso orologio e gli stessi numeri
//! a caso, e si ferma un po' più in là. Così non serve tenere vivo niente, e provare un'espressione non cambia nulla.
use super::*;

/// Un'istruzione vale un passo dell'interprete: oltre, il programma non finisce mai.
const PASSI: u64 = 3_000_000;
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
    /// Quante variabili globali c'erano prima del programma.
    base: usize,
    n: u64,
    riga: u32,
    esito: Option<Esito>,
}

pub fn corri(src: &str, c: &Corsa) -> Esito {
    let (prog, strict, ferme) = match parse::parse_righe(src) {
        Ok(p) => p,
        Err((r, e)) => return Esito { errore: Some((r, format!("SyntaxError: {e}"))), ..Default::default() },
    };
    // Su una riga vuota, o in mezzo a un'istruzione, ci si ferma alla prossima che comincia.
    let punti = c.punti.iter().filter_map(|&p| ferme.iter().copied().filter(|&r| r >= p).min()).collect();
    let mut it = Interp::new();
    (it.now_ms, it.max_steps, it.strict) = (c.ora, PASSI, strict);
    let g = it.global.clone();
    let base = g.vars.borrow().len();
    it.sosta = Some(Box::new(Sosta { punti, da: c.da, passo: c.passo, prove: c.prove.into(), base, n: 0, riga: 0, esito: None }));
    it.hoist_vars(&prog, &g);
    it.hoist(&prog, &g);
    let mut r = prog.iter().try_for_each(|s| it.exec(s, &g).map(|_| ()));
    if r.is_ok() {
        r = it.run_micro().and_then(|_| it.run_timers(10_000));
    }
    let Some(s) = it.sosta.take() else { return Esito::default() };
    if let Some(e) = s.esito {
        return e;
    }
    let errore = r.err().map(|e| (s.riga, it.to_str(&e).unwrap_or_else(|_| "errore".into())));
    // Anche finito si guardano i valori e si prova.
    it.max_steps = u64::MAX;
    it.fermati(None, errore, &g, base, &s.prove)
}

impl Interp {
    /// Si sta per eseguire la riga `r`: ci si ferma?
    pub(super) fn riga(&mut self, r: u32, env: &Rc<Env>) -> Result<(), Value> {
        let fondo = self.depth;
        let Some(s) = self.sosta.as_deref_mut() else { return Ok(()) };
        (s.n, s.riga) = (s.n + 1, r);
        let q = s.da.map_or(0, |d| d.n);
        let giu = s.da.map_or(0, |d| d.fondo);
        let si = match s.passo {
            Passo::Qui => s.n == q,
            _ if s.n <= q => false,
            Passo::Dentro => true,
            Passo::Avanti if fondo <= giu => true,
            Passo::Fuori if fondo < giu => true,
            // Anche a passi, un punto di sosta ferma.
            _ => s.punti.contains(&r),
        };
        if !si {
            return Ok(());
        }
        let Some(mut s) = self.sosta.take() else { return Ok(()) };
        s.esito = Some(self.fermati(Some(Punto { riga: r, n: s.n, fondo }), None, env, s.base, &s.prove));
        self.sosta = Some(s);
        // Da qui ogni istruzione è un errore: si esce da tutto, anche dai `try`.
        self.max_steps = 0;
        Err(Value::Undef)
    }

    fn fermati(&mut self, fermo: Option<Punto>, errore: Option<(u32, String)>, env: &Rc<Env>, base: usize, prove: &[String]) -> Esito {
        let voci = self.voci(env, base);
        let via = self.log.len().saturating_sub(RIGHE);
        let log = self.log.split_off(via);
        let prove = prove.iter().map(|p| {
            (self.steps, self.max_steps) = (0, PASSI);
            match self.eval_in(p, env) {
                Ok(v) => Ok(self.inspect(&v, 1)),
                Err(e) => Err(self.to_str(&e).unwrap_or_default()),
            }
        });
        let prove = prove.collect();
        Esito { log, fermo, errore, voci, prove }
    }

    /// Quel che si vede da `env`: prima la funzione (da fuori a dentro), poi il programma. Le funzioni no.
    fn voci(&mut self, env: &Rc<Env>, base: usize) -> Vec<Voce> {
        let (mut ambienti, mut e) = (Vec::new(), Some(env.clone()));
        let mut visti: Vec<Rc<str>> = Vec::new();
        while let Some(x) = e {
            let globale = Rc::ptr_eq(&x, &self.global);
            let v: Vec<(Rc<str>, Value)> = x.vars.borrow().iter().skip(if globale { base } else { 0 }).filter(|(n, v, _)| {
                let suo = !n.starts_with('%') && !matches!(&**n, "this" | "arguments") && !Interp::is_callable(v) && !visti.contains(n);
                if suo {
                    visti.push(n.clone());
                }
                suo
            }).map(|x| (x.0.clone(), x.1.clone())).collect();
            ambienti.push((globale, v));
            e = x.parent.clone();
        }
        // Il programma per ultimo.
        let programma = ambienti.pop();
        let mut o = Vec::new();
        for (globale, v) in ambienti.into_iter().rev().chain(programma) {
            for (n, v) in v {
                self.apri(&mut o, 0, &n, &v, globale);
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

    /// Il nome della classe di cui `proto` è il prototipo.
    fn classe(&mut self, proto: ObjRef) -> Option<String> {
        let c = proto.borrow().props.iter().find(|x| &*x.0 == "constructor")?.1.clone();
        match self.get(&c, "name") {
            // Le funzioni native si chiamano tutte così.
            Ok(Value::Str(s)) if !matches!(&*s, "" | "constructor") && Interp::is_callable(&c) => Some(s.to_string()),
            _ => None,
        }
    }

    /// Un valore in poche lettere, e quel che ha dentro. Nessun codice del programma parte per mostrarlo.
    fn breve(&mut self, v: &Value) -> (String, Vec<(String, Value)>) {
        let Value::Obj(o) = v else {
            let s = match v {
                Value::Str(s) => {
                    let t: String = s.chars().take(80).collect();
                    format!("\"{}{}\"", t.replace('\n', "⏎"), if t.len() < s.len() { "…" } else { "" })
                }
                _ => self.inspect(v, 1),
            };
            return (s, Vec::new());
        };
        if Interp::is_callable(v) {
            return ("function".into(), Vec::new());
        }
        let proto = o.borrow().proto.clone();
        let classe = proto.and_then(|p| self.classe(p));
        let o = o.borrow();
        let mut dentro: Vec<(String, Value)> = match &o.kind {
            Kind::Array(a) => a.iter().enumerate().map(|(i, x)| (format!("[{i}]"), x.clone())).collect(),
            Kind::Coll(c, true) => c.iter().enumerate().map(|(i, x)| (format!("[{i}]"), x.0.clone())).collect(),
            Kind::Coll(c, false) => c.iter().map(|(k, x)| (chiave(k), x.clone())).collect(),
            _ => Vec::new(),
        };
        let nome = match &o.kind {
            Kind::Array(_) => "Array".into(),
            Kind::Coll(_, set) => if *set { "Set" } else { "Map" }.into(),
            Kind::Promise(_) => return ("Promise".into(), dentro),
            Kind::Regex(_) => return ("RegExp".into(), dentro),
            _ => classe.clone().unwrap_or_else(|| "Object".into()),
        };
        dentro.extend(o.props.iter().filter(|(k, v)| !k.starts_with(['%', '@']) && !k.starts_with("__") && !Interp::is_callable(v) && !matches!(v, Value::Obj(x) if x.try_borrow().is_ok_and(|x| matches!(x.kind, Kind::Accessor(..))))).map(|(k, v)| (k.to_string(), v.clone())));
        // Un errore si legge dal suo messaggio.
        if let Some((_, Value::Str(m))) = dentro.iter().find(|p| p.0 == "message") {
            let suo = dentro.iter().find_map(|p| if let ("name", Value::Str(s)) = (&*p.0, &p.1) { Some(s.to_string()) } else { None });
            return (format!("{}: {m}", suo.or(classe).unwrap_or_else(|| "Error".into())), Vec::new());
        }
        (format!("{nome}, {}", dentro.len()), dentro)
    }
}

fn chiave(k: &Value) -> String {
    match k {
        Value::Str(s) => s.chars().take(40).collect(),
        Value::Num(n) => num_str(*n),
        Value::Bool(b) => b.to_string(),
        _ => "{…}".into(),
    }
}
