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
        Chat { model, tok, session: model.session(), istruzioni: istruzioni.into(), azioni, turni: Vec::new(), limite: 8192, temp: 0.7, seed: 0x9e37_79b9, letto: false }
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

    fn read(&mut self, ids: &[u32], team: &dyn Team) -> Vec<f32> {
        let mut scores = Vec::new();
        for part in ids.chunks(32) {
            scores = self.model.eval(&mut self.session, part, team);
        }
        scores
    }

    fn write(&mut self, mut scores: Vec<f32>, max: usize, team: &dyn Team, on: &mut dyn FnMut(&str)) -> String {
        let (mut bytes, mut shown, mut n) = (Vec::new(), 0, 0);
        while n < max && !scores.is_empty() && self.session.len < self.limite {
            let t = pick(&scores, self.temp, &mut self.seed);
            if t == self.tok.eos {
                break;
            }
            self.tok.decode(t, &mut bytes);
            n += 1;
            // Un carattere può arrivare a metà: si mostra quando è intero.
            let ready = match core::str::from_utf8(&bytes[shown..]) {
                Ok(s) => s.len(),
                Err(e) => e.valid_up_to() + e.error_len().unwrap_or(0),
            };
            on(&String::from_utf8_lossy(&bytes[shown..shown + ready]));
            shown += ready;
            scores = self.model.eval(&mut self.session, &[t], team);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Riassume tutto tranne l'ultimo scambio e riparte da lì. Il riassunto nasce anche da testo non fidato:
    /// resta nel turno dell'utente, mai fra le istruzioni.
    fn compatta(&mut self, team: &dyn Team) {
        let old = self.turni.len().saturating_sub(2);
        let mut ids = Vec::new();
        for (da, t) in &self.turni[..old] {
            self.turn(*da, t, &mut ids);
        }
        self.turn(Da::Utente, "Riassumi la conversazione fin qui in poche righe: fatti, nomi, numeri e richieste ancora aperte.", &mut ids);
        self.tok.encode("<|im_start|>assistant\n<think>\n\n</think>\n\n", true, &mut ids);
        self.session = self.model.session();
        let scores = self.read(&ids, team);
        let temp = core::mem::replace(&mut self.temp, 0.0);
        let riassunto = self.write(scores, (self.limite / 8).min(400), team, &mut |_| {});
        self.temp = temp;
        let mut turni = vec![(Da::Utente, format!("Riassunto di ciò che ci siamo detti prima: {riassunto}")), (Da::Modello, "D'accordo.".into())];
        turni.extend(self.turni.drain(old..));
        self.turni = turni;
        self.session = self.model.session();
    }

    /// Un messaggio dell'utente, o il risultato di un'azione; `on` riceve la risposta a pezzi.
    pub fn chiedi(&mut self, da: Da, testo: &str, team: &dyn Team, on: &mut dyn FnMut(&str)) -> Result<Risposta, Errore> {
        let testo = testo.replace("</tool_response>", "");
        let mut new = Vec::new();
        self.turn(da, &testo, &mut new);
        // Un quarto del contesto resta per la risposta e per le istruzioni.
        if new.len() > self.limite / 2 {
            return Err(Errore::TroppoLungo);
        }
        if self.session.len + new.len() > self.limite / 4 * 3 && self.turni.len() > 2 {
            self.compatta(team);
        }
        self.letto |= da == Da::Azione;
        let mut ids = Vec::new();
        if self.session.len == 0 {
            self.head(&mut ids);
            for (da, t) in &self.turni {
                self.turn(*da, t, &mut ids);
            }
        } else {
            self.tok.encode("<|im_end|>\n", true, &mut ids);
        }
        ids.extend(new);
        self.tok.encode("<|im_start|>assistant\n<think>\n\n</think>\n\n", true, &mut ids);
        // ponytail: se anche compattato non ci sta, si riparte vuoti; succede solo con limiti minuscoli.
        if self.session.len + ids.len() >= self.limite {
            self.session = self.model.session();
            self.turni.clear();
            return self.chiedi(da, &testo, team, on);
        }
        let scores = self.read(&ids, team);
        let out = self.write(scores, 1024, team, on);
        self.turni.push((da, testo));
        self.turni.push((Da::Modello, out.clone()));
        let chiamata = chiamata(&out, self.azioni).map(|mut c| {
            c.conferma |= self.letto;
            c
        });
        Ok(Risposta { testo: out, chiamata })
    }
}
