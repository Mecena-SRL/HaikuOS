//! Uscita audio della scrivania: l'unica implementazione di `suite::audio::Sink`.
//! Musica e Diapason ci scrivono dai loro `tick`; il kernel la svuota verso la scheda con
//! `Desk::audio_fill`. Una sola app alla volta suona: chi parte per ultimo prende l'uscita.
use crate::app::AppKind;
use alloc::collections::VecDeque;
use suite::audio::Sink;

#[derive(Clone, Debug, Default)]
pub struct Out {
    rate: u32,
    buf: VecDeque<i16>,
    /// App che sta suonando.
    owner: Option<AppKind>,
}

impl Out {
    /// Collega una scheda a `rate` Hz; senza scheda (`Default`) l'uscita resta muta e le app
    /// avanzano solo con l'orologio.
    pub fn attach(&mut self, rate: u32) {
        self.rate = rate;
        self.buf.clear();
    }
    pub fn live(&self) -> bool {
        self.rate > 0
    }
    /// L'app comincia a suonare: svuota quel che restava dell'altra.
    pub fn claim(&mut self, who: AppKind) {
        self.owner = Some(who);
        self.buf.clear();
    }
    /// L'app smette (pausa): silenzio subito, senza aspettare il buffer.
    pub fn release(&mut self, who: AppKind) {
        if self.owner == Some(who) {
            self.owner = None;
            self.buf.clear();
        }
    }
    /// Il sink, se `who` è l'app che suona e c'è una scheda.
    pub fn sink(&mut self, who: AppKind) -> Option<&mut Out> {
        (self.live() && self.owner == Some(who)).then_some(self)
    }
    /// Coppie L,R per la scheda; silenzio dove mancano dati.
    pub fn fill(&mut self, lr: &mut [i16]) {
        let n = lr.len().min(self.buf.len());
        for (d, s) in lr.iter_mut().zip(self.buf.drain(..n)) {
            *d = s;
        }
        lr[n..].fill(0);
    }
}

impl Sink for Out {
    fn rate(&self) -> u32 {
        self.rate
    }
    /// Al massimo un secondo davanti alla scheda.
    fn room(&self) -> usize {
        (self.rate as usize).saturating_sub(self.buf.len() / 2)
    }
    fn write(&mut self, lr: &[i16]) -> usize {
        let n = (lr.len() / 2).min(self.room());
        self.buf.extend(&lr[..n * 2]);
        n
    }
}
