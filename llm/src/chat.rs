//! Come si parla a ogni modello. Il file porta un programmino (Jinja) che mette in fila il discorso: non lo
//! eseguiamo, riconosciamo dai segni che usa quale dei modi più diffusi è.

use alloc::vec::Vec;

use crate::gguf::File;
use crate::tok::Tok;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// Le istruzioni all'inizio.
    System,
    User,
    Model,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// `<|im_start|>user`: Qwen, SmolLM.
    ChatMl,
    /// `<|start_header_id|>user<|end_header_id|>`: Llama 3.
    Llama3,
    /// `[INST]`: Llama 2, Mistral.
    Inst,
    /// Il modello non sa conversare: continua il testo.
    Plain,
}

impl Way {
    pub fn of(f: &File, t: &Tok) -> Way {
        let has = |w| t.special(w).is_some();
        match f.str("tokenizer.chat_template") {
            Some(s) if s.contains("<|im_start|>") && has("<|im_start|>") && has("<|im_end|>") => Way::ChatMl,
            Some(s) if s.contains("<|start_header_id|>") && has("<|start_header_id|>") && has("<|eot_id|>") => Way::Llama3,
            Some(s) if s.contains("[INST]") => Way::Inst,
            _ => Way::Plain,
        }
    }

    /// Una battuta intera. `first`: è la prima del discorso.
    pub fn say(self, t: &Tok, who: Who, text: &str, first: bool, out: &mut Vec<u32>) {
        if first {
            out.extend(t.bos);
        }
        let mark = |w: &str, out: &mut Vec<u32>| out.extend(t.special(w));
        let name = match who {
            Who::System => "system",
            Who::User => "user",
            Who::Model => "assistant",
        };
        match self {
            Way::ChatMl => {
                mark("<|im_start|>", out);
                t.encode(name, false, out);
                t.encode("\n", false, out);
                t.encode(text, false, out);
                mark("<|im_end|>", out);
                t.encode("\n", false, out);
            }
            Way::Llama3 => {
                self.head(t, name, out);
                t.encode(text.trim(), false, out);
                mark("<|eot_id|>", out);
            }
            Way::Inst => match who {
                // Le istruzioni e le domande hanno lo stesso segno.
                Who::System | Who::User => t.encode(&alloc::format!("[INST] {} [/INST]", text.trim()), true, out),
                Who::Model => {
                    t.encode(text.trim(), true, out);
                    out.extend(t.special("</s>"));
                    out.extend(t.bos);
                }
            },
            Way::Plain => t.encode(text, first, out),
        }
    }

    fn head(self, t: &Tok, name: &str, out: &mut Vec<u32>) {
        out.extend(t.special("<|start_header_id|>"));
        t.encode(name, false, out);
        out.extend(t.special("<|end_header_id|>"));
        t.encode("\n\n", false, out);
    }

    /// Ora tocca al modello.
    pub fn reply(self, t: &Tok, out: &mut Vec<u32>) {
        match self {
            Way::ChatMl => {
                out.extend(t.special("<|im_start|>"));
                t.encode("assistant\n", false, out);
                // Qwen 3 pensa ad alta voce prima di rispondere, a meno di trovare il pensiero già finito.
                if let (Some(a), Some(b)) = (t.special("<think>"), t.special("</think>")) {
                    out.push(a);
                    t.encode("\n\n", false, out);
                    out.push(b);
                    t.encode("\n\n", false, out);
                }
            }
            Way::Llama3 => self.head(t, "assistant", out),
            Way::Inst | Way::Plain => {}
        }
    }

    /// Ciò che va dopo una risposta finita con un token di chiusura, prima della battuta dopo.
    pub fn after(self, t: &Tok, out: &mut Vec<u32>) {
        match self {
            Way::ChatMl => t.encode("\n", false, out),
            Way::Inst => out.extend(t.bos),
            Way::Llama3 | Way::Plain => {}
        }
    }
}
