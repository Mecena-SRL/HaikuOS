//! I telefoni Android col «Debug USB» acceso, per il comando `adb` del Terminale. Il cavo, il protocollo e
//! la chiave sono del kernel: qui si dà un lavoro e si guarda a che punto è.
use alloc::string::String;
use alloc::vec::Vec;
pub use haiku_adb::client::Job;

#[derive(Clone, Debug)]
pub struct Telefono {
    pub id: u32,
    pub nome: String,
    pub collegato: bool,
    /// Ha chiesto alla persona se si fida, e aspetta la risposta.
    pub da_autorizzare: bool,
}

/// Quello che ha detto un comando, o un file preso.
#[derive(Clone, Debug, Default)]
pub struct Esito {
    pub uscita: Vec<u8>,
    pub errori: Vec<u8>,
    pub codice: u8,
}

pub enum Passo {
    /// Si prepara la chiave del computer, una volta sola.
    Chiave,
    /// La persona deve toccare «Consenti» sul telefono.
    Consenso,
    /// Al lavoro: quanti byte sono passati.
    Fa(usize),
    /// Finito, o perché no.
    Fatto(Result<Esito, String>),
}

#[derive(Clone, Copy)]
pub struct Ganci {
    pub elenco: fn() -> Vec<Telefono>,
    /// Comincia un lavoro. Falso se il telefono non c'è o è occupato.
    pub avvia: fn(u32, Job) -> bool,
    pub passo: fn(u32) -> Passo,
    pub ferma: fn(u32),
}

static mut GANCI: Option<Ganci> = None;

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_ganci(g: Ganci) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { GANCI = Some(g) };
}

fn ganci() -> Option<Ganci> {
    // SAFETY: vedi `set_ganci`.
    unsafe { *core::ptr::addr_of!(GANCI) }
}

pub fn telefoni() -> Vec<Telefono> {
    ganci().map_or(Vec::new(), |g| (g.elenco)())
}

/// Un lavoro in corso: lasciarlo cadere lo ferma.
pub struct Lavoro(u32);

impl Lavoro {
    pub fn nuovo(id: u32, j: Job) -> Option<Lavoro> {
        // Prima il «sì» del telefono: un lavoro rifiutato non deve fermare quello di un altro.
        (ganci()?.avvia)(id, j).then_some(Lavoro(id))
    }

    pub fn id(&self) -> u32 {
        self.0
    }

    pub fn passo(&self) -> Passo {
        ganci().map_or(Passo::Fatto(Err(String::new())), |g| (g.passo)(self.0))
    }
}

impl Drop for Lavoro {
    fn drop(&mut self) {
        if let Some(g) = ganci() {
            (g.ferma)(self.0);
        }
    }
}
