//! Scrivere sulle chiavette (docs/servizio-file.md): ciò che File fa su un volume scrivibile.
//! Le altre app continuano a vederlo in sola lettura (`Fs::read_only`). Ogni operazione va prima sul
//! volume e solo se riesce cambia l'albero; sulla chiavetta non c'è Cestino né «Annulla».

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_cushion::files::Given;

use crate::fs::{Fs, Id, Kind, READ_ONLY};
use crate::servizio::{Modo, Servizio};

/// Quanto si scrive in un giro.
const PEZZO: usize = 1 << 18;

enum Da {
    Byte(Vec<u8>),
    /// Un file di un'altra chiavetta (o della stessa), letto a pezzi.
    Volume(u64),
    /// Un file grande che un programma ha finito di scaricare fra i suoi.
    Suo(Given),
}

/// Un file in viaggio verso una chiavetta, o verso la casa: ha già il suo nodo, in coda con gli altri `Arrivi`.
pub struct Uscita {
    da: Da,
    via: String,
    h: Option<u64>,
    off: u64,
    size: u64,
}

fn unisci(dir: &str, nome: &str) -> String {
    format!("{dir}{}{nome}", if dir.ends_with('/') { "" } else { "/" })
}

impl Fs {
    fn srv(&self) -> Result<Servizio, &'static str> {
        self.servizio.ok_or(READ_ONLY)
    }

    fn volume_di(&self, id: Id) -> Option<Id> {
        self.mounted().iter().copied().find(|&v| self.is_within(id, v))
    }

    /// Il volume montato `v` si può scrivere, o perché no.
    pub fn montato(&mut self, v: Id, sola_lettura: Option<&'static str>) {
        match sola_lettura {
            None => self.scrivibili.push(v),
            Some(why) => _ = self.motivi.insert(v, why),
        }
    }

    /// `id` è (dentro) una chiavetta scrivibile.
    pub fn si_scrive(&self, id: Id) -> bool {
        self.volume_di(id).is_some_and(|v| self.scrivibili.contains(&v))
    }

    /// Tra `id` e `dir` c'è di mezzo una chiavetta: spostare diventa copiare.
    pub fn altro_disco(&self, id: Id, dir: Id) -> bool {
        self.exists(id) && self.volume_di(id) != self.volume_di(dir)
    }

    /// Perché in `id` non si scrive.
    pub fn perche(&self, id: Id) -> &'static str {
        self.volume_di(id).and_then(|v| self.motivi.get(&v).copied()).unwrap_or(READ_ONLY)
    }

    /// `volume:/percorso` di un nodo di una chiavetta.
    fn via(&self, id: Id) -> Option<String> {
        let v = self.volume_di(id)?;
        let mut parti = Vec::new();
        let mut c = id;
        while c != v {
            parti.push(self.node(c).name.as_str());
            c = self.node(c).parent;
        }
        parti.reverse();
        Some(format!("{}:/{}", self.node(v).name, parti.join("/")))
    }

    /// (liberi, totali) della chiavetta dove sta `id`.
    pub fn spazio_di(&self, id: Id) -> Option<(u64, u64)> {
        let v = self.volume_di(id)?;
        (self.servizio?.spazio)(&format!("{}:", self.node(v).name))
    }

    pub fn nuova_cartella(&mut self, dir: Id, base: &str, now: u32) -> Result<Id, &'static str> {
        let n = self.free_name(dir, base);
        let via = unisci(&self.via(dir).ok_or(READ_ONLY)?, &n);
        (self.srv()?.cartella)(&via)?;
        Ok(self.add_remote(dir, &n, None, 0, now))
    }

    pub fn nuovo_file(&mut self, dir: Id, base: &str, now: u32) -> Result<Id, &'static str> {
        let n = self.free_name(dir, base);
        let via = unisci(&self.via(dir).ok_or(READ_ONLY)?, &n);
        let s = self.srv()?;
        let h = (s.apri)(&via, Modo::Nuovo).ok_or_else(s.errore)?;
        if !(s.chiudi)(h, true) {
            return Err((s.errore)());
        }
        Ok(self.add_remote(dir, &n, Some((s.voce)(&via).unwrap_or(u64::MAX)), 0, now))
    }

    /// Nuovo nome o nuova cartella, dentro la stessa chiavetta.
    pub(crate) fn sposta_chiavetta(&mut self, id: Id, dir: Id, nome: &str) -> Result<(), &'static str> {
        if self.volume_di(id) != self.volume_di(dir) || self.mounted().contains(&id) {
            return Err("Tra computer e chiavetta si copia, non si sposta");
        }
        if self.in_viaggio(id) {
            return Err("Copia in corso: aspetta che finisca");
        }
        let da = self.via(id).ok_or(READ_ONLY)?;
        let a = unisci(&self.via(dir).ok_or(READ_ONLY)?, nome);
        (self.srv()?.rinomina)(&da, &a)?;
        let n = self.node_mut(id);
        (n.parent, n.name) = (dir, nome.into());
        Ok(())
    }

    /// Elimina per sempre da una chiavetta, cartelle piene comprese.
    pub fn togli(&mut self, id: Id) -> Result<(), &'static str> {
        if !self.si_scrive(id) || self.mounted().contains(&id) {
            return Err(self.perche(id));
        }
        if self.in_viaggio(id) {
            return Err("Copia in corso: aspetta che finisca");
        }
        let via = self.via(id).ok_or(READ_ONLY)?;
        (self.srv()?.togli)(&via)?;
        self.remove(id);
        Ok(())
    }

    fn in_viaggio(&self, id: Id) -> bool {
        self.arrivi.fila.iter().any(|&a| self.exists(a) && self.is_within(a, id))
    }

    /// Stacca senza pericolo il disco del volume `v`.
    pub fn espelli(&mut self, v: Id) -> Result<(), &'static str> {
        if !self.arrivi.fila.is_empty() {
            return Err("Copia in corso: aspetta che finisca o fermala");
        }
        let name = format!("{}:", self.node(v).name);
        if (self.srv()?.espelli)(&name) { Ok(()) } else { Err("La chiavetta non si espelle") }
    }

    /// Copia `id` sulla chiavetta: le cartelle subito, i file in coda un pezzo per giro.
    pub(crate) fn esporta(&mut self, id: Id, dir: Id, now: u32) -> Result<Id, &'static str> {
        if self.sigillata(id) {
            return Err("I file di sistema non si copiano");
        }
        let n = self.node(id).clone();
        if n.is_dir() {
            let new = self.nuova_cartella(dir, &n.name, now)?;
            for c in self.sorted(id, crate::fs::Sort::Name, false) {
                self.esporta(c, new, now)?;
            }
            return Ok(new);
        }
        let (da, size) = match self.numero(id).filter(|_| self.read_only(id)) {
            Some(h) => (Da::Volume(h), n.size),
            None => {
                let b = match crate::pacchetti::byte(self, id) {
                    Some(b) => b.into_owned(),
                    None => match &n.kind {
                        Kind::Text(_) | Kind::Code(_) | Kind::Rich(_) | Kind::Office(_) => self.testo(id).to_vec(),
                        // Gli esempi si disegnano; di una foto importata qui c'è solo una riduzione.
                        Kind::Image { cap: 0, .. } => crate::importa::file_of(self, id, prisma::image::Format::Jpeg).ok_or("Questa foto non si copia")?,
                        _ => return Err("Di questo file qui non c'è il contenuto intero: non si copia"),
                    },
                };
                let len = b.len() as u64;
                (Da::Byte(b), len)
            }
        };
        let in_coda: u64 = self.arrivi.fuori.values().map(|u| u.size - u.off).sum();
        if self.spazio_di(dir).is_some_and(|(liberi, _)| size.saturating_add(in_coda) > liberi) {
            return Err("Sulla chiavetta non c'è abbastanza spazio");
        }
        let name = self.free_name(dir, &n.name);
        let via = unisci(&self.via(dir).ok_or(READ_ONLY)?, &name);
        let new = self.add_remote(dir, &name, Some(u64::MAX), size, n.mtime);
        self.parte(new, Uscita { da, via, h: None, off: 0, size });
        Ok(new)
    }

    /// Un file grande di un programma va nella cartella di casa `dir`, un pezzo per giro, anche se il programma intanto si chiude.
    /// `None`: la casa non sta su un disco, e il file resta dov'è.
    pub(crate) fn consegna(&mut self, dir: Id, name: &str, size: u64, mtime: u32, da: impl FnOnce() -> Option<Given>) -> Option<Result<Id, &'static str>> {
        let s = self.servizio.filter(|_| self.disco.is_some())?;
        let via = format!("casa:/{}/{name}", self.rel(self.home, dir)?);
        if (s.spazio)("casa:")?.0 < size {
            return Some(Err("Sul disco non c'è abbastanza spazio"));
        }
        let h = (s.apri)(&via, Modo::Nuovo)?;
        let Some(da) = da() else {
            (s.chiudi)(h, false);
            return None;
        };
        let new = self.add_remote(dir, name, Some(u64::MAX), size, mtime);
        self.parte(new, Uscita { da: Da::Suo(da), via, h: Some(h), off: 0, size });
        Some(Ok(new))
    }

    fn parte(&mut self, id: Id, u: Uscita) {
        (self.arrivi.quanti, self.arrivi.byte) = (self.arrivi.quanti + 1, self.arrivi.byte + u.size);
        self.arrivi.fuori.insert(id, u);
        self.arrivi.fila.push_back(id);
    }

    /// Un pezzo del file `id`. `Ok(true)`: finito. Se fallisce non resta niente.
    pub(crate) fn manda(&mut self, id: Id) -> Result<bool, &'static str> {
        let Some(mut u) = self.arrivi.fuori.remove(&id) else { return Ok(true) };
        let r = self.pezzo_fuori(&mut u);
        match r {
            Ok(false) => _ = self.arrivi.fuori.insert(id, u),
            Ok(true) if u.via.starts_with("casa:/") => crate::custodia::arrivato(self, id, &u.via[6..]),
            Ok(true) => {
                let h = self.servizio.and_then(|s| (s.voce)(&u.via)).unwrap_or(u64::MAX);
                self.casa(id, h);
            }
            Err(_) => {
                if let (Some(s), Some(h)) = (self.servizio, u.h) {
                    (s.chiudi)(h, false);
                }
                self.arrivi.fila.retain(|&a| a != id);
                self.remove(id);
            }
        }
        r
    }

    fn pezzo_fuori(&mut self, u: &mut Uscita) -> Result<bool, &'static str> {
        let s = self.srv()?;
        let h = match u.h {
            Some(h) => h,
            None => *u.h.insert((s.apri)(&u.via, Modo::Nuovo).ok_or_else(s.errore)?),
        };
        // Il disco del computer va più svelto di una chiavetta.
        let pezzo = if matches!(u.da, Da::Suo(_)) { 4 * PEZZO } else { PEZZO };
        let n = (u.size - u.off).min(pezzo as u64) as usize;
        let ok = match &u.da {
            _ if n == 0 => true,
            Da::Byte(b) => (s.scrivi)(h, u.off, &b[u.off as usize..][..n]),
            Da::Suo(g) => {
                let b = g.read(u.off, n);
                b.len() == n && (s.scrivi)(h, u.off, &b)
            }
            Da::Volume(src) => {
                let mut buf = alloc::vec![0u8; n];
                self.fetch_at.ok_or("Il disco non risponde")?(*src, u.off, &mut buf)?;
                (s.scrivi)(h, u.off, &buf)
            }
        };
        let errore = || if matches!(u.da, Da::Suo(_)) { "Il disco non risponde" } else { (s.errore)() };
        if !ok {
            return Err(errore());
        }
        u.off += n as u64;
        self.arrivi.fatti += n as u64;
        if u.off < u.size {
            return Ok(false);
        }
        u.h = None;
        if (s.chiudi)(h, true) { Ok(true) } else { Err(errore()) }
    }

    /// Il file in viaggio `id` non serve più: ciò che era scritto a metà si butta.
    pub(crate) fn annulla_uscita(&mut self, id: Id) {
        if let (Some(Uscita { h: Some(h), .. }), Some(s)) = (self.arrivi.fuori.remove(&id), self.servizio) {
            (s.chiudi)(h, false);
        }
    }
}
