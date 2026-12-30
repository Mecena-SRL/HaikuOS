//! Cifratura di tutto il pool (`velo`): accenderla, spegnerla, cambiare password, a sistema in uso.
use crate::argon2::Params;
use crate::dev::BlockDevice;
use crate::fs::Pool;
use crate::io::DevSlot;
use crate::velo::{Mantle, SlotKind, Veil, STEP_MAX};
use crate::{crypto, Error};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// A che punto è la cifratura del pool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cover {
    /// Si cifra (o è cifrato); falso mentre si toglie.
    pub on: bool,
    /// Blocchi già a posto e in tutto, sommati sui dischi. Uguali: finito.
    pub done: u64,
    pub total: u64,
}

fn veil(s: &mut DevSlot) -> Option<&mut Veil> {
    s.dev.as_mut()?.velo()
}

impl Pool {
    /// Dopo il montaggio: i dischi rimasti fuori mentre la cifratura cambiava si mettono in pari con gli altri.
    pub(crate) fn dress(&mut self, mantles: Vec<Mantle>) {
        let mine = |m: &Mantle| self.io.devs.iter_mut().filter_map(veil).any(|v| m.on(v));
        self.mantle = mantles.into_iter().find(mine);
        // Un disco che non prende l'intestazione non scrive: `cover_all` lo ha già messo fuori.
        let _ = self.cover_all();
    }

    fn cover_all(&mut self) -> Result<(), Error> {
        let Some(m) = &self.mantle else { return Ok(()) };
        for d in 0..self.io.devs.len() {
            if !self.io.devs[d].alive() {
                continue;
            }
            let ok = veil(&mut self.io.devs[d]).is_some_and(|v| m.cover(v, &mut self.rng, false).is_ok());
            if !ok && !self.io.fail(d) {
                return Err(Error::Io);
            }
        }
        Ok(())
    }

    /// Un disco che entra nel pool: prende la sua cifratura, o perde quella che aveva.
    pub(crate) fn don(&mut self, dev: Box<dyn BlockDevice>) -> Result<Box<dyn BlockDevice>, Error> {
        let mut dev = Veil::wrap(dev);
        let v = dev.velo().ok_or(Error::Invalid)?;
        match &self.mantle {
            Some(m) if m.head.on => m.cover(v, &mut self.rng, true),
            _ => v.clear(),
        }
        .map_err(|_| Error::Io)?;
        Ok(dev)
    }

    /// Crea un pool nuovo già tutto cifrato, senza niente da convertire. Come [`Pool::format`] e [`Pool::encrypt`].
    pub fn format_covered(devs: Vec<Box<dyn BlockDevice>>, secrets: &[(SlotKind, &[u8])], par: Params, seed: &[u8], hint: &[u8]) -> Result<Pool, Error> {
        let mut rng = crypto::Rng::new(seed);
        let mut m = Mantle::new(&mut rng);
        m.wear(&mut rng, secrets, par, hint)?;
        // Il seme del pool è un altro: la chiave non si ricava da ciò che il pool genera.
        Pool::format_with(devs, &rng.bytes::<32>(), Some(m))
    }

    /// Cifra tutto il pool, o cambia le password se lo è già. Ogni password prende il posto di quella dello stesso
    /// tipo. I dati si coprono con [`Pool::cover_step`]; dopo un riavvio si riprende da dov'era. `entropy`: byte
    /// casuali veri, da cui nasce la chiave. `hint`: byte in chiaro per chi chiede la password all'avvio.
    pub fn encrypt(&mut self, secrets: &[(SlotKind, &[u8])], par: Params, entropy: &[u8], hint: &[u8]) -> Result<(), Error> {
        let mut seed = Vec::from(entropy);
        seed.extend_from_slice(&self.rng.bytes::<32>());
        let mut rng = crypto::Rng::new(&seed);
        let mut m = self.mantle.clone().unwrap_or_else(|| Mantle::new(&mut rng));
        m.wear(&mut rng, secrets, par, hint)?;
        self.mantle = Some(m);
        self.cover_all()
    }

    /// Toglie la cifratura, un po' per volta con [`Pool::cover_step`].
    pub fn decrypt(&mut self) -> Result<(), Error> {
        let m = self.mantle.as_mut().ok_or(Error::Invalid)?;
        if m.head.on {
            m.aim(false);
        }
        self.cover_all()
    }

    /// La password (o la chiave di recupero) apre questo pool.
    pub fn cover_opens(&self, secret: &[u8]) -> bool {
        self.mantle.as_ref().is_some_and(|m| m.opens(secret))
    }

    /// Lo stato della cifratura; `None` se il pool è in chiaro.
    pub fn cover(&mut self) -> Option<Cover> {
        let on = self.mantle.as_ref()?.head.on;
        let (done, total) = self.io.devs.iter_mut().filter(|s| s.alive()).filter_map(veil).map(|v| v.progress()).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        Some(Cover { on, done, total })
    }

    /// Converte il prossimo tratto, al massimo `n` blocchi. `None`: non c'è (più) niente da fare. `Busy`: un disco si
    /// sta ancora ricostruendo; `NoSpace`: non c'è un blocco libero dove appoggiarsi.
    pub fn cover_step(&mut self, n: u64) -> Result<Option<Cover>, Error> {
        if self.mantle.is_none() {
            return Ok(None);
        }
        for d in 0..self.io.devs.len() {
            let s = &mut self.io.devs[d];
            if !s.alive() {
                continue;
            }
            let Some((at, mut n)) = veil(s).and_then(|v| v.next(n.clamp(1, STEP_MAX))) else { continue };
            let known = !s.mapping && !s.partial;
            let mut spare = None;
            if !known || s.taken(at, n) > 0 {
                if !known {
                    return Err(Error::Busy);
                }
                spare = loop {
                    match s.gap(n) {
                        Some(a) => break Some(a),
                        None if n > 1 => n /= 2,
                        None => return Err(Error::NoSpace),
                    }
                };
            }
            // Il tratto si accorcia dalla parte lontana dal taglio.
            let v = veil(s).ok_or(Error::Invalid)?;
            let (at, n) = v.next(n).unwrap_or((at, n));
            if v.step((at, n), spare).is_err() && !self.io.fail(d) {
                return Err(Error::Io);
            }
            return Ok(self.cover());
        }
        if self.mantle.as_ref().is_some_and(|m| !m.head.on) {
            self.mantle = None;
        }
        Ok(None)
    }

    /// Come [`Pool::cover_step`], fino in fondo.
    pub fn cover_finish(&mut self) -> Result<(), Error> {
        while self.cover_step(256)?.is_some() {}
        Ok(())
    }
}
