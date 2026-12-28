//! Una conversazione: domande dentro, testo fuori un pezzo alla volta. Quando il modello ha la memoria
//! piena si dimenticano le battute più vecchie.

use alloc::{boxed::Box, string::String, vec::Vec};

use crate::chat::{Way, Who};
use crate::gguf::File;
use crate::model::Model;
use crate::sample::Sample;
use crate::tok::Tok;
use crate::{Error, Host};

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Sta leggendo o pensando: niente di nuovo da mostrare.
    Busy,
    Text(String),
    /// Risposta finita.
    End,
}

pub struct Talk {
    tok: Tok,
    way: Way,
    model: Box<Model>,
    pub sample: Sample,
    /// Tutto ciò che si è detto, in token; `turns`: dove comincia ogni domanda.
    log: Vec<u32>,
    turns: Vec<usize>,
    /// Token di `log` già dati al modello.
    fed: usize,
    on: bool,
    /// Lettere a metà: un token può finire nel mezzo di una «è».
    part: Vec<u8>,
    /// La risposta precedente si è chiusa da sola: manca ciò che ci va dopo.
    closed: bool,
    /// Parole scritte in questa risposta.
    said: usize,
}

impl Talk {
    pub fn new(file: &File, tok: Tok, model: Box<Model>, seed: u64) -> Talk {
        Talk { way: Way::of(file, &tok), tok, model, sample: Sample::new(seed), log: Vec::new(), turns: Vec::new(), fed: 0, on: false, part: Vec::new(), closed: false, said: 0 }
    }

    pub fn way(&self) -> Way {
        self.way
    }
    pub fn model(&self) -> &Model {
        &self.model
    }
    pub fn model_mut(&mut self) -> &mut Model {
        &mut self.model
    }
    pub fn close(self, host: &mut dyn Host) {
        self.model.close(host);
    }
    /// Sta rispondendo.
    pub fn busy(&self) -> bool {
        self.on
    }
    /// Parole scritte nell'ultima risposta; parole della domanda ancora da leggere.
    pub fn counts(&self) -> (usize, usize) {
        (self.said, self.model.pos().1)
    }

    /// Ricomincia da capo, con queste istruzioni.
    pub fn reset(&mut self, intro: &str) {
        self.model.rewind(0);
        (self.log, self.turns, self.fed, self.on, self.closed) = (Vec::new(), Vec::new(), 0, false, false);
        self.part.clear();
        if !intro.is_empty() && matches!(self.way, Way::ChatMl | Way::Llama3) {
            self.way.say(&self.tok, Who::System, intro, true, &mut self.log);
        }
    }

    pub fn ask(&mut self, text: &str) -> Result<(), Error> {
        self.stop();
        let from = self.log.len();
        self.way.say(&self.tok, Who::User, text, from == 0, &mut self.log);
        self.way.reply(&self.tok, &mut self.log);
        // Serve posto per la domanda e per un po' di risposta.
        let intro = self.turns.first().copied().unwrap_or(0);
        if intro + self.log.len() - from + self.model.ctx / 4 > self.model.ctx {
            self.log.truncate(from);
            return Err(Error::Full);
        }
        self.turns.push(from);
        (self.on, self.said, self.closed) = (true, 0, false);
        self.part.clear();
        self.make_room();
        Ok(())
    }

    /// Basta così: la risposta resta com'è.
    pub fn stop(&mut self) {
        if core::mem::take(&mut self.on) {
            let end = match self.way {
                Way::ChatMl => "<|im_end|>",
                Way::Llama3 => "<|eot_id|>",
                Way::Inst => "</s>",
                Way::Plain => return,
            };
            self.log.extend(self.tok.special(end));
            self.closed = true;
        }
        if core::mem::take(&mut self.closed) {
            self.way.after(&self.tok, &mut self.log);
        }
    }

    /// Toglie le domande più vecchie (le istruzioni restano) finché c'è posto per rispondere.
    fn make_room(&mut self) {
        let ctx = self.model.ctx;
        if self.log.len() + ctx / 4 <= ctx {
            return;
        }
        let first = self.turns[0];
        let keep = self.turns.iter().copied().find(|t| first + self.log.len() - t <= ctx / 2).unwrap_or(self.turns[self.turns.len() - 1]);
        if keep > first {
            self.log.drain(first..keep);
            self.turns.retain(|t| *t >= keep);
            self.turns.iter_mut().for_each(|t| *t -= keep - first);
            // Il modello ricorda ancora le istruzioni: da lì rilegge il resto.
            self.model.rewind(first);
            self.fed = self.model.pos().0;
        }
    }

    /// Un passo del modello.
    pub fn step(&mut self, host: &mut dyn Host) -> Event {
        if !self.on {
            return Event::End;
        }
        if self.fed < self.log.len() {
            if self.log.len() > self.model.ctx {
                self.make_room();
            }
            if self.model.feed(&self.log[self.fed..]).is_err() {
                // La risposta ha riempito tutta la memoria.
                self.log.truncate(self.fed.max(1));
                self.stop();
                return self.last();
            }
            self.fed = self.log.len();
        }
        let Some(votes) = self.model.step(host) else { return Event::Busy };
        let t = self.sample.pick(&votes);
        self.log.push(t);
        if self.tok.stop.contains(&t) {
            (self.on, self.closed) = (false, true);
            return self.last();
        }
        self.said += 1;
        self.tok.decode(t, &mut self.part);
        match take_text(&mut self.part) {
            s if s.is_empty() => Event::Busy,
            s => Event::Text(s),
        }
    }

    fn last(&mut self) -> Event {
        self.part.clear();
        Event::End
    }
}

/// Le lettere intere all'inizio di `b`; quelle a metà aspettano i byte che mancano.
fn take_text(b: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match core::str::from_utf8(b) {
            Ok(s) => {
                out.push_str(s);
                b.clear();
                return out;
            }
            Err(e) => {
                let good = e.valid_up_to();
                out.push_str(core::str::from_utf8(&b[..good]).unwrap_or(""));
                match e.error_len() {
                    None => {
                        b.drain(..good);
                        return out;
                    }
                    Some(n) => {
                        out.push('\u{FFFD}');
                        b.drain(..good + n);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lettere_a_meta() {
        let mut b = Vec::from("perch".as_bytes());
        b.push(0xC3);
        assert_eq!(take_text(&mut b), "perch");
        b.push(0xA9);
        assert_eq!(take_text(&mut b), "é");
        b.extend([0xFF, b'a']);
        assert_eq!(take_text(&mut b), "\u{FFFD}a");
        assert!(b.is_empty());
    }
}
