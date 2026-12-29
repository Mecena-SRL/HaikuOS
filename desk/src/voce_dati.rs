//! Il passaggio delle chiamate cifrate fra Messaggi (che ha le chiavi di Trama e manda invito, accetto e chiudi) e
//! l'app Telefono isolata (che apre la porta, suona e porta la voce). Nessuna funzione aspetta: chi chiama chiede
//! (`prepara` o `squilla`) e legge `stato` a ogni giro. Il Telefono legge gli ordini con `File` op 63.
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use core::ptr::addr_of_mut;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stato {
    #[default]
    Niente,
    /// Porta aperta: da mettere nell'invito. Per chi riceve vuol dire «ha risposto».
    Pronto([u8; 4], u16),
    /// Rifiutata o riagganciata qui.
    Chiusa,
}

struct Voce {
    ordini: VecDeque<String>,
    stato: Stato,
}

static mut VOCE: Voce = Voce { ordini: VecDeque::new(), stato: Stato::Niente };

fn voce() -> &'static mut Voce {
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(VOCE) }
}

fn ordina(o: String) {
    let v = voce();
    if v.ordini.len() < 8 {
        v.ordini.push_back(o);
    }
}

fn nuova(tipo: char, nome: &str) {
    voce().stato = Stato::Niente;
    voce().ordini.clear();
    ordina(format!("{tipo}{}", nome.chars().filter(|c| !c.is_control()).take(40).collect::<String>()));
}

/// Chiamo `nome`: il Telefono apre la porta. Poi apri la sua finestra (`Req::Launch`).
pub fn prepara(nome: &str) {
    nuova('P', nome);
}

/// `nome` mi chiama: il Telefono mostra Rispondi e Rifiuta.
pub fn squilla(nome: &str) {
    nuova('S', nome);
}

/// Voce cifrata con `chiave` (nuova per ogni chiamata) verso l'altro.
pub fn avvia(chiave: [u8; 32], remoto: ([u8; 4], u16)) {
    let hex: String = chiave.iter().map(|b| format!("{b:02x}")).collect();
    let [a, b, c, d] = remoto.0;
    ordina(format!("A{hex} {a}.{b}.{c}.{d} {}", remoto.1));
}

/// L'altro ha chiuso o rifiutato.
pub fn chiudi() {
    ordina("C".into());
}

pub fn stato() -> Stato {
    voce().stato
}

/// Il Telefono prende il prossimo ordine (vuoto = nessuno).
pub(crate) fn prendi() -> String {
    voce().ordini.pop_front().unwrap_or_default()
}

/// Il Telefono dice come va: `P a.b.c.d porta` o `C`.
pub(crate) fn dice(s: &str) {
    let mut p = s.split([' ', '.']);
    voce().stato = match p.next() {
        Some("P") => {
            let n: alloc::vec::Vec<u16> = p.filter_map(|x| x.parse().ok()).collect();
            match n[..] {
                [a, b, c, d, porta] => Stato::Pronto([a as u8, b as u8, c as u8, d as u8], porta),
                _ => Stato::Chiusa,
            }
        }
        _ => Stato::Chiusa,
    };
}

/// La finestra del Telefono si chiude: la chiamata cade.
pub(crate) fn caduta() {
    let v = voce();
    if v.stato != Stato::Niente {
        v.stato = Stato::Chiusa;
    }
    v.ordini.clear();
}

#[cfg(test)]
mod tests {
    #[test]
    fn ordini_e_stato_passano() {
        use super::*;
        squilla("Anna\n");
        assert_eq!(prendi(), "SAnna");
        dice("P 10.0.0.2 4000");
        assert_eq!(stato(), Stato::Pronto([10, 0, 0, 2], 4000));
        avvia([1; 32], ([10, 0, 0, 3], 5));
        assert!(prendi().starts_with("A0101") && prendi().is_empty());
        caduta();
        assert_eq!(stato(), Stato::Chiusa);
    }
}
