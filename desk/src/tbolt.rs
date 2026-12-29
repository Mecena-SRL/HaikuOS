//! Dispositivi Thunderbolt e USB4 attaccati al computer, per il comando `thunderbolt` del Terminale. Il
//! collegamento lo apre il firmware del controller, e solo se la persona dà il permesso.
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stato {
    Aspetta,
    Apre,
    Aperto,
    Fallito,
    /// Il BIOS non lascia aprire il PCIe: solo schermi e USB.
    Vietato,
}

impl Stato {
    pub fn testo(self) -> &'static str {
        match self {
            Stato::Aspetta => "aspetta il tuo permesso",
            Stato::Apre => "si sta collegando",
            Stato::Aperto => "collegato",
            Stato::Fallito => "non si è collegato",
            Stato::Vietato => "solo schermi e USB: lo dice il BIOS",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Dispositivo {
    pub id: u32,
    /// Come si presenta lui: non prova chi è.
    pub nome: String,
    pub stato: Stato,
}

#[derive(Clone, Copy)]
pub struct Ganci {
    /// I dispositivi, o perché non si possono vedere.
    pub elenco: fn() -> Result<Vec<Dispositivo>, &'static str>,
    /// La persona si fida di `id`. L'esito arriva in `elenco`.
    pub consenti: fn(u32) -> Result<(), &'static str>,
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
