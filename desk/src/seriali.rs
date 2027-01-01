//! Porte seriali USB per il comando `seriale` del Terminale. Il cavo è del kernel, che raccoglie quello che
//! arriva da quando la porta è aperta; qui si chiede e si guarda.
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Porta {
    /// "usb1", "usb2"…: vale finché il cavo è attaccato.
    pub nome: String,
    /// Come si chiama il dispositivo.
    pub cosa: String,
    /// Aperta, e a quale velocità.
    pub aperta: Option<u32>,
}

#[derive(Clone, Copy)]
pub struct Ganci {
    pub elenco: fn() -> Vec<Porta>,
    pub apri: fn(&str, u32) -> Result<(), &'static str>,
    /// Tutto quello che è arrivato dall'ultima volta.
    pub leggi: fn(&str) -> Result<Vec<u8>, &'static str>,
    pub scrivi: fn(&str, &[u8]) -> Result<(), &'static str>,
    pub chiudi: fn(&str),
}

static mut GANCI: Option<Ganci> = None;

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_ganci(g: Ganci) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { GANCI = Some(g) };
}

pub fn ganci() -> Option<Ganci> {
    // SAFETY: vedi `set_ganci`.
    unsafe { *core::ptr::addr_of!(GANCI) }
}

/// `seriale [apri PORTA [velocità] | leggi PORTA | scrivi PORTA testo... | chiudi PORTA]`. Rende cosa
/// mostrare; con `None` gli argomenti non vanno.
pub fn comando(a: &[&str]) -> Option<Result<Vec<u8>, String>> {
    let Some(g) = ganci() else { return Some(Err("nessuna porta seriale USB".into())) };
    let fatto = |r: Result<(), &'static str>| Some(r.map(|()| Vec::new()).map_err(String::from));
    match a {
        [] => {
            let v = (g.elenco)();
            if v.is_empty() {
                return Some(Err("nessuna porta seriale USB".into()));
            }
            let mut s = String::new();
            for p in v {
                s += &match p.aperta {
                    Some(b) => alloc::format!("{}  {}  ({b})\n", p.nome, p.cosa),
                    None => alloc::format!("{}  {}\n", p.nome, p.cosa),
                };
            }
            Some(Ok(s.into_bytes()))
        }
        ["apri", p] => fatto((g.apri)(p, 115_200)),
        ["apri", p, v] => match v.parse() {
            Ok(v) => fatto((g.apri)(p, v)),
            Err(_) => Some(Err(alloc::format!("{v}: non è una velocità"))),
        },
        ["leggi", p] => Some((g.leggi)(p).map_err(String::from)),
        // Come un terminale: la riga finisce con CR LF.
        ["scrivi", p, t @ ..] if !t.is_empty() => fatto((g.scrivi)(p, alloc::format!("{}\r\n", t.join(" ")).as_bytes())),
        ["chiudi", p] => {
            (g.chiudi)(p);
            fatto(Ok(()))
        }
        _ => None,
    }
}
