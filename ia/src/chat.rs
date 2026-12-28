//! La conversazione: turni, compattazione quando il contesto si riempie, azioni che il modello può chiedere.
//! Il testo di persone, file e risultati entra sempre come lettere: non può fingersi un comando del sistema.
use crate::{Model, Session, Team, Tokenizer};
use alloc::{format, string::String, vec, vec::Vec};

/// Che cosa fa un'azione: decide se serve il sì dell'utente.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Effetto {
    Legge,
    Modifica,
    Invia,
}

/// Ciò che un'app dichiara, una volta.
pub struct Azione<'a> {
    pub nome: &'a str,
    pub descrizione: &'a str,
    /// Nome e descrizione di ogni argomento (tutti testo).
    pub argomenti: &'a [(&'a str, &'a str)],
    pub effetto: Effetto,
}

/// Richiesta del modello: nome e argomenti sono fra quelli dichiarati.
#[derive(Debug, PartialEq)]
pub struct Chiamata {
    pub nome: String,
    pub argomenti: Vec<(String, String)>,
    /// Chiedere all'utente prima di eseguire: l'azione cambia o invia qualcosa, o in questa conversazione
    /// è entrato testo letto da fuori.
    pub conferma: bool,
}

pub struct Risposta {
    pub testo: String,
    pub chiamata: Option<Chiamata>,
}

#[derive(Debug, PartialEq)]
pub enum Errore {
    /// Il messaggio da solo non sta nel contesto: va diviso o cercato a pezzi.
    TroppoLungo,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Da {
    Utente,
    Modello,
    Azione,
}

pub struct Chat<'m, 'a> {
    pub model: &'m Model<'a>,
    pub tok: &'m Tokenizer<'a>,
    pub session: Session,
    istruzioni: String,
    azioni: &'m [Azione<'m>],
    turni: Vec<(Da, String)>,
    /// Token di contesto oltre i quali non si va.
    pub limite: usize,
    /// 0: sempre il più probabile.
    pub temp: f32,
    seed: u64,
    letto: bool,
    /// Token letti a ogni passo: pochi tengono corto il passo.
    pub blocco: usize,
    lavoro: Option<Lavoro>,
}

/// Una risposta (o un riassunto) in corso.
struct Lavoro {
    /// Il messaggio che l'ha chiesta.
    da: Da,
    testo: String,
    /// Sta riassumendo i turni prima di questo indice.
    riassume: Option<usize>,
    ids: Vec<u32>,
    at: usize,
    scores: Vec<f32>,
    bytes: Vec<u8>,
    shown: usize,
    n: usize,
}

/// Il più probabile, o uno a sorte fra i migliori 40.
fn pick(scores: &[f32], temp: f32, seed: &mut u64) -> u32 {
    let mut order: Vec<(u32, f32)> = scores.iter().enumerate().map(|(i, &s)| (i as u32, s)).collect();
    let best = |a: &(u32, f32), b: &(u32, f32)| b.1.total_cmp(&a.1);
    if order.len() > 40 {
        order.select_nth_unstable_by(39, best);
        order.truncate(40);
    }
    order.sort_unstable_by(best);
    if temp <= 0.0 {
        return order[0].0;
    }
    let top = order[0].1;
    order.iter_mut().for_each(|o| o.1 = libm::expf((o.1 - top) / temp));
    let sum: f32 = order.iter().map(|o| o.1).sum();
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    let mut at = (*seed >> 40) as f32 / (1u64 << 24) as f32 * sum;
    order.iter().find(|o| {
        at -= o.1;
        at <= 0.0
    }).unwrap_or(&order[0]).0
}

fn json(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            c if c < ' ' => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// Il blocco degli strumenti nella forma con cui Qwen è addestrato.
fn tools(azioni: &[Azione]) -> String {
    let mut s = String::from("# Tools\n\nYou have access to the following functions:\n\n<tools>");
    for a in azioni {
        let args: Vec<String> = a.argomenti.iter().map(|(n, d)| format!("{}: {{\"type\": \"string\", \"description\": {}}}", json(n), json(d))).collect();
        let required: Vec<String> = a.argomenti.iter().map(|(n, _)| json(n)).collect();
        s += &format!(
            "\n{{\"type\": \"function\", \"function\": {{\"name\": {}, \"description\": {}, \"parameters\": {{\"type\": \"object\", \"properties\": {{{}}}, \"required\": [{}]}}}}}}",
            json(a.nome),
            json(a.descrizione),
            args.join(", "),
            required.join(", ")
        );
    }
    s + "\n</tools>\n\nIf you choose to call a function ONLY reply in the following format with NO suffix:\n\n<tool_call>\n<function=example_function_name>\n<parameter=example_parameter_1>\nvalue_1\n</parameter>\n<parameter=example_parameter_2>\nThis is the value for the second parameter\nthat can span\nmultiple lines\n</parameter>\n</function>\n</tool_call>\n\n<IMPORTANT>\nReminder:\n- Function calls MUST follow the specified format: an inner <function=...></function> block must be nested within <tool_call></tool_call> XML tags\n- Required parameters MUST be specified\n- You may provide optional reasoning for your function call in natural language BEFORE the function call, but NOT after\n- If there is no function call available, answer the question like normal with your current knowledge and do not tell the user about function calls\n</IMPORTANT>"
}

/// La prima chiamata del testo, solo se è fra le azioni dichiarate e con argomenti dichiarati.
pub fn chiamata(testo: &str, azioni: &[Azione]) -> Option<Chiamata> {
    let body = testo.split_once("<tool_call>")?.1.split_once("</tool_call>")?.0;
    let (nome, mut rest) = body.split_once("<function=")?.1.split_once('>')?;
    let a = azioni.iter().find(|a| a.nome == nome)?;
    let mut argomenti = Vec::new();
    while let Some((_, after)) = rest.split_once("<parameter=") {
        let (k, after) = after.split_once('>')?;
        let (v, after) = after.split_once("</parameter>")?;
        a.argomenti.iter().find(|x| x.0 == k)?;
        let v = v.strip_prefix('\n').unwrap_or(v);
        argomenti.push((k.into(), v.strip_suffix('\n').unwrap_or(v).into()));
        rest = after;
    }
    (argomenti.len() == a.argomenti.len()).then(|| Chiamata { nome: nome.into(), argomenti, conferma: a.effetto != Effetto::Legge })
}

impl<'m, 'a> Chat<'m, 'a> {
    pub fn new(model: &'m Model<'a>, tok: &'m Tokenizer<'a>, istruzioni: &str, azioni: &'m [Azione<'m>]) -> Self {
        Chat { model, tok, session: model.session(), istruzioni: istruzioni.into(), azioni, turni: Vec::new(), limite: 8192, temp: 0.7, seed: 0x9e37_79b9, letto: false, blocco: 32, lavoro: None }
    }

    fn head(&self, out: &mut Vec<u32>) {
        if self.azioni.is_empty() && self.istruzioni.is_empty() {
            return;
        }
        self.tok.encode("<|im_start|>system\n", true, out);
        if !self.azioni.is_empty() {
            // Il blocco usa i segni veri (`<tool_call>`); le parole delle app non possono chiudere il turno.
            self.tok.encode(&tools(self.azioni).replace("<|", "< |"), true, out);
            if !self.istruzioni.is_empty() {
                self.tok.encode("\n\n", false, out);
            }
        }
        self.tok.encode(&self.istruzioni, false, out);
        self.tok.encode("<|im_end|>\n", true, out);
    }

    fn turn(&self, da: Da, testo: &str, out: &mut Vec<u32>) {
        let (open, close) = match da {
            Da::Utente => ("<|im_start|>user\n", "<|im_end|>\n"),
            Da::Modello => ("<|im_start|>assistant\n<think>\n\n</think>\n\n", "<|im_end|>\n"),
            Da::Azione => ("<|im_start|>user\n<tool_response>\n", "\n</tool_response><|im_end|>\n"),
        };
        self.tok.encode(open, true, out);
        // Le risposte del modello possono contenere una chiamata: i suoi segni tornano quelli di prima.
        self.tok.encode(testo, da == Da::Modello, out);
        self.tok.encode(close, true, out);
    }

    /// Il riassunto di tutto tranne l'ultimo scambio. Nasce anche da testo non fidato: resta nel turno
    /// dell'utente, mai fra le istruzioni.
    fn prepara_riassunto(&mut self, l: &mut Lavoro) {
        let old = self.turni.len().saturating_sub(2);
        for (da, t) in &self.turni[..old] {
            self.turn(*da, t, &mut l.ids);
        }
        self.turn(Da::Utente, "Riassumi la conversazione fin qui in poche righe: fatti, nomi, numeri e richieste ancora aperte.", &mut l.ids);
        self.tok.encode("<|im_start|>assistant\n<think>\n\n</think>\n\n", true, &mut l.ids);
        l.riassume = Some(old);
        self.session = self.model.session();
    }

    /// Ciò che la sessione deve leggere prima di rispondere a `l`.
    fn prepara_risposta(&mut self, l: &mut Lavoro) {
        let mut new = Vec::new();
        self.turn(l.da, &l.testo, &mut new);
        loop {
            let mut ids = Vec::new();
            if self.session.len == 0 {
                self.head(&mut ids);
                for (da, t) in &self.turni {
                    self.turn(*da, t, &mut ids);
                }
            } else {
                self.tok.encode("<|im_end|>\n", true, &mut ids);
            }
            ids.extend_from_slice(&new);
            self.tok.encode("<|im_start|>assistant\n<think>\n\n</think>\n\n", true, &mut ids);
            // ponytail: se anche compattato non ci sta, si riparte vuoti; succede solo con limiti minuscoli.
            if self.session.len + ids.len() >= self.limite && (self.session.len > 0 || !self.turni.is_empty()) {
                self.session = self.model.session();
                self.turni.clear();
                continue;
            }
            l.ids = ids;
            return;
        }
    }

    /// Mette in coda un messaggio dell'utente, o il risultato di un'azione; poi si chiama [`Chat::passo`].
    pub fn inizia(&mut self, da: Da, testo: &str) -> Result<(), Errore> {
        let testo = testo.replace("</tool_response>", "");
        let mut new = Vec::new();
        self.turn(da, &testo, &mut new);
        // Un quarto del contesto resta per la risposta e per le istruzioni.
        if new.len() > self.limite / 2 {
            return Err(Errore::TroppoLungo);
        }
        self.ferma();
        let mut l = Lavoro { da, testo, riassume: None, ids: Vec::new(), at: 0, scores: Vec::new(), bytes: Vec::new(), shown: 0, n: 0 };
        if self.session.len + new.len() > self.limite / 4 * 3 && self.turni.len() > 2 {
            self.prepara_riassunto(&mut l);
        } else {
            self.letto |= da == Da::Azione;
            self.prepara_risposta(&mut l);
        }
        self.lavoro = Some(l);
        Ok(())
    }

    /// Lascia perdere il lavoro in corso: la sessione a metà non vale più.
    pub fn ferma(&mut self) {
        if self.lavoro.take().is_some() {
            self.session = self.model.session();
        }
    }

    /// Un passo: legge al più `blocco` token, o ne scrive uno. `on` riceve la risposta a pezzi; `Some` è la fine.
    pub fn passo(&mut self, team: &dyn Team, on: &mut dyn FnMut(&str)) -> Option<Risposta> {
        let mut l = self.lavoro.take()?;
        if l.at < l.ids.len() {
            let end = (l.at + self.blocco.max(1)).min(l.ids.len());
            l.scores = self.model.eval(&mut self.session, &l.ids[l.at..end], team);
            l.at = end;
            self.lavoro = Some(l);
            return None;
        }
        let riassume = l.riassume.is_some();
        let max = if riassume { (self.limite / 8).min(400) } else { 1024 };
        if l.n < max && !l.scores.is_empty() && self.session.len < self.limite {
            let t = pick(&l.scores, if riassume { 0.0 } else { self.temp }, &mut self.seed);
            if t != self.tok.eos {
                self.tok.decode(t, &mut l.bytes);
                l.n += 1;
                // Un carattere può arrivare a metà: si mostra quando è intero.
                let ready = match core::str::from_utf8(&l.bytes[l.shown..]) {
                    Ok(s) => s.len(),
                    Err(e) => e.valid_up_to() + e.error_len().unwrap_or(0),
                };
                if !riassume {
                    on(&String::from_utf8_lossy(&l.bytes[l.shown..l.shown + ready]));
                }
                l.shown += ready;
                l.scores = self.model.eval(&mut self.session, &[t], team);
                self.lavoro = Some(l);
                return None;
            }
        }
        let out = String::from_utf8_lossy(&l.bytes).into_owned();
        if let Some(old) = l.riassume.take() {
            let mut turni = vec![(Da::Utente, format!("Riassunto di ciò che ci siamo detti prima: {out}")), (Da::Modello, "D'accordo.".into())];
            turni.extend(self.turni.drain(old..));
            self.turni = turni;
            self.session = self.model.session();
            self.letto |= l.da == Da::Azione;
            (l.at, l.n, l.shown) = (0, 0, 0);
            l.bytes.clear();
            self.prepara_risposta(&mut l);
            self.lavoro = Some(l);
            return None;
        }
        self.turni.push((l.da, l.testo));
        self.turni.push((Da::Modello, out.clone()));
        let chiamata = chiamata(&out, self.azioni).map(|mut c| {
            c.conferma |= self.letto;
            c
        });
        Some(Risposta { testo: out, chiamata })
    }

    /// Come [`Chat::inizia`] e [`Chat::passo`] fino in fondo.
    pub fn chiedi(&mut self, da: Da, testo: &str, team: &dyn Team, on: &mut dyn FnMut(&str)) -> Result<Risposta, Errore> {
        self.inizia(da, testo)?;
        loop {
            if let Some(r) = self.passo(team, on) {
                return Ok(r);
            }
        }
    }
}
