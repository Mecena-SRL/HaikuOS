//! Velo: tutto il disco cifrato, sotto le impronte del file system (`docs/kintsugi.md`, §10).
//!
//! Ogni blocco da 4 KiB passa da AES-256-XTS (IEEE 1619), con una chiave diversa per disco ricavata da
//! quella del pool. Kintsugi non se ne accorge: snapshot, mappe, registro e superblocchi sono coperti
//! senza riscriverne nemmeno uno, e l'albero di Merkle, che sta sopra, continua a dire se un blocco è stato
//! alterato.
//!
//! Un disco in uso si copre (o si scopre) sul posto, un tratto alla volta: sotto `cut` è cifrato, da lì in su
//! è in chiaro. Ogni tratto passa prima da una copia già convertita in un posto libero, quindi si può perdere
//! la corrente in qualunque momento. Lo spazio libero si sovrascrive: ci restano i file cancellati.
//!
//! L'intestazione (non cifrata, firmata con la chiave del pool) sta in quattro blocchi dell'etichetta che i
//! superblocchi non usano, due in testa e due in coda, e si riscrive una coppia per volta.

use crate::argon2::Params;
use crate::dev::{BlockDevice, DevError, BS};
use crate::enc::{R, W};
use crate::{blake3, crypto, Error};
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes256;
use alloc::boxed::Box;
use alloc::vec::Vec;

const MAGIC: &[u8; 8] = b"KVELO\x001\n";
/// Password e chiavi di recupero al massimo.
pub const SLOTS: usize = 8;
/// Byte in chiaro per chi avvia il sistema (lingua e tastiera della richiesta della password).
pub const HINT: usize = 64;
/// Il taglio di un disco tutto cifrato: anche i blocchi che avrà quando cresce.
const FULL: u64 = u64::MAX;
/// Tratto che passa in una volta, in blocchi.
pub const STEP_MAX: u64 = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotKind {
    Password = 1,
    Recovery = 2,
}

/// La chiave del pool, avvolta con una password.
#[derive(Clone, PartialEq)]
struct Slot {
    kind: u8,
    salt: [u8; 16],
    par: Params,
    wrapped: [u8; 32],
    tag: [u8; 32],
}

#[derive(Clone)]
pub(crate) struct Head {
    /// Quale cifratura: i dischi dello stesso pool hanno lo stesso.
    set: [u8; 16],
    /// Cresce a ogni accensione o spegnimento, `rev` a ogni cambio di password, `seq` a ogni scrittura.
    epoch: u64,
    rev: u64,
    seq: u64,
    /// Dove si va: tutto cifrato, o tutto in chiaro.
    pub on: bool,
    /// Sotto, i blocchi sono cifrati.
    cut: u64,
    /// Copia già convertita del tratto accanto al taglio: dove, e quanti blocchi (0: nessuna).
    copy: (u64, u64),
    salt: [u8; 16],
    hint: [u8; HINT],
    slots: Vec<Slot>,
}

impl Head {
    fn encode(&self, master: &[u8; 32]) -> Vec<u8> {
        let mut w = W::new();
        w.bytes(MAGIC).bytes(&self.set).u64(self.epoch).u64(self.rev).u64(self.seq).u8(self.on as u8).u64(self.cut).u64(self.copy.0).u64(self.copy.1);
        w.bytes(&self.salt).bytes(&self.hint).u8(self.slots.len() as u8);
        for s in &self.slots {
            w.u8(s.kind).bytes(&s.salt).u32(s.par.t).u32(s.par.m).u32(s.par.p).bytes(&s.wrapped).bytes(&s.tag);
        }
        w.0.resize(BS - 64, 0);
        let mac = mac(master, &w.0);
        w.bytes(&mac);
        let h = blake3::hash(&w.0);
        w.bytes(&h);
        w.0
    }

    fn decode(b: &[u8]) -> Option<Head> {
        if b.len() != BS || &b[..8] != MAGIC || blake3::hash(&b[..BS - 32]) != b[BS - 32..] {
            return None;
        }
        let mut r = R::new(&b[8..]);
        let mut h = Head {
            set: r.arr().ok()?,
            epoch: r.u64().ok()?,
            rev: r.u64().ok()?,
            seq: r.u64().ok()?,
            on: r.u8().ok()? != 0,
            cut: r.u64().ok()?,
            copy: (r.u64().ok()?, r.u64().ok()?),
            salt: r.arr().ok()?,
            hint: r.arr().ok()?,
            slots: Vec::new(),
        };
        for _ in 0..(r.u8().ok()? as usize).min(SLOTS) {
            h.slots.push(Slot { kind: r.u8().ok()?, salt: r.arr().ok()?, par: Params { t: r.u32().ok()?, m: r.u32().ok()?, p: r.u32().ok()? }, wrapped: r.arr().ok()?, tag: r.arr().ok()? });
        }
        Some(h)
    }

    /// Niente di cifrato, e non si sta cifrando.
    fn off(&self) -> bool {
        !self.on && self.cut == 0
    }

    fn open(&self, secret: &[u8]) -> Result<[u8; 32], Error> {
        for s in &self.slots {
            let wk = crypto::passphrase_key(secret, &s.salt, s.par.check()?);
            if let Ok(m) = crypto::unwrap(&wk, &s.wrapped, &s.tag) {
                return Ok(m);
            }
        }
        Err(Error::BadKey)
    }
}

fn mac(master: &[u8; 32], b: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new_keyed(&blake3::derive_key("kintsugi 2026 disk header", master));
    h.update(b);
    h.finalize()
}

/// Le due chiavi di XTS.
struct Xts(Aes256, Aes256);

impl Xts {
    fn new(master: &[u8; 32], salt: &[u8; 16]) -> Xts {
        let mut m = Vec::from(&master[..]);
        m.extend_from_slice(salt);
        let k = |ctx: &str| Aes256::new(&blake3::derive_key(ctx, &m).into());
        Xts(k("kintsugi 2026 disk xts data"), k("kintsugi 2026 disk xts tweak"))
    }

    /// Un blocco del disco per volta, col suo numero.
    fn run(&self, lba: u64, buf: &mut [u8], seal: bool) {
        for (i, b) in buf.chunks_exact_mut(BS).enumerate() {
            self.unit((lba + i as u64) as u128, b, seal);
        }
    }

    fn unit(&self, n: u128, b: &mut [u8], seal: bool) {
        let mut t = aes::Block::from(n.to_le_bytes());
        self.1.encrypt_block(&mut t);
        let mut t = u128::from_le_bytes(t.into());
        let mut tw = [0u128; BS / 16];
        for x in tw.iter_mut() {
            *x = t;
            t = (t << 1) ^ ((t >> 127) * 0x87);
        }
        let mix = |b: &mut [u8]| {
            for (c, x) in b.chunks_exact_mut(16).zip(&tw) {
                let v = u128::from_le_bytes((&*c).try_into().unwrap()) ^ x;
                c.copy_from_slice(&v.to_le_bytes());
            }
        };
        mix(b);
        // SAFETY: `aes::Block` sono 16 byte senza allineamento, come il tratto da cui vengono.
        let blocks = unsafe { core::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut aes::Block, b.len() / 16) };
        if seal {
            self.0.encrypt_blocks(blocks);
        } else {
            self.0.decrypt_blocks(blocks);
        }
        mix(b);
    }
}

/// Un disco del pool, coperto o no. Senza intestazione passa tutto com'è.
pub struct Veil {
    dev: Box<dyn BlockDevice>,
    pub(crate) head: Option<Head>,
    keys: Option<([u8; 32], Xts)>,
    /// Rimasto a metà di un tratto: da qui al prossimo montaggio non si usa.
    stuck: bool,
}

impl Veil {
    /// Avvolge un disco (una volta sola) e legge l'intestazione, se c'è.
    pub fn wrap(mut dev: Box<dyn BlockDevice>) -> Box<dyn BlockDevice> {
        if dev.velo().is_some() {
            return dev;
        }
        Box::new(Veil::new(dev))
    }

    pub fn new(mut dev: Box<dyn BlockDevice>) -> Veil {
        let head = scan(dev.as_mut());
        Veil { dev, head, keys: None, stuck: false }
    }

    /// Ci sono blocchi cifrati e manca la chiave.
    pub fn locked(&self) -> bool {
        self.keys.is_none() && self.head.as_ref().is_some_and(|h| h.cut > 0 || h.on)
    }

    /// I byte in chiaro lasciati per la richiesta della password, se il disco è cifrato.
    pub fn hint(&self) -> Option<[u8; HINT]> {
        self.head.as_ref().filter(|h| !h.off()).map(|h| h.hint)
    }

    fn places(&self) -> [u64; 4] {
        places(self.dev.blocks())
    }

    /// Scrive l'intestazione. Mentre un tratto passa se ne scrive una coppia: l'altra resta com'era. Quando
    /// cambia una password si scrivono tutte e due, così la vecchia non apre più niente.
    fn put(&mut self, all: bool) -> Result<(), DevError> {
        let (Some(h), Some((m, _))) = (self.head.as_mut(), self.keys.as_ref()) else { return Err(DevError) };
        for _ in 0..1 + all as u8 {
            h.seq += 1;
            let b = h.encode(m);
            let p = places(self.dev.blocks());
            let i = (h.seq % 2) as usize;
            let ok = [p[i], p[i + 2]].map(|a| self.dev.write(a, &b).is_ok());
            if ok == [false, false] {
                return Err(DevError);
            }
            self.dev.flush()?;
        }
        Ok(())
    }

    /// Apre un disco coperto e, se la corrente è mancata a metà di un tratto, lo finisce.
    fn unlock(&mut self, master: &[u8; 32]) -> Result<(), Error> {
        let Some(h) = &self.head else { return Err(Error::Invalid) };
        let mine = places(self.dev.blocks()).into_iter().any(|a| {
            let mut b = alloc::vec![0; BS];
            self.dev.read(a, &mut b).is_ok() && Head::decode(&b).is_some_and(|x| x.seq == h.seq) && mac(master, &b[..BS - 64]) == b[BS - 64..BS - 32]
        });
        if !mine {
            return Err(Error::BadKey);
        }
        self.keys = Some((*master, Xts::new(master, &h.salt)));
        self.finish().map_err(|_| Error::Io)
    }

    fn finish(&mut self) -> Result<(), DevError> {
        let Some((from, n)) = self.head.as_ref().map(|h| h.copy).filter(|c| c.1 > 0) else { return Ok(()) };
        if n > STEP_MAX || from.checked_add(n).is_none_or(|e| e > self.dev.blocks()) {
            return Err(DevError);
        }
        let mut b = alloc::vec![0; n as usize * BS];
        self.dev.read(from, &mut b)?;
        self.land(&b)
    }

    /// Mette al suo posto il tratto già convertito e sposta il taglio.
    fn land(&mut self, b: &[u8]) -> Result<(), DevError> {
        let h = self.head.as_ref().ok_or(DevError)?;
        let (from, n) = h.copy;
        let at = if h.on { h.cut } else { h.cut_in(self.dev.blocks()).checked_sub(n).ok_or(DevError)? };
        let own = self.places();
        // Non si scrive sulla copia: se è dentro il tratto, lì non c'era niente e ora c'è già roba convertita.
        let skip = |a: u64| own.contains(&a) || (from..from + n).contains(&a);
        self.lay(at, b, &skip)?;
        self.dev.flush()?;
        self.shift(at, n)
    }

    /// Scrive un tratto saltando qualche blocco.
    fn lay(&mut self, at: u64, b: &[u8], skip: &dyn Fn(u64) -> bool) -> Result<(), DevError> {
        let n = (b.len() / BS) as u64;
        let mut i = 0;
        while i < n {
            if skip(at + i) {
                i += 1;
                continue;
            }
            let s = i;
            while i < n && !skip(at + i) {
                i += 1;
            }
            self.dev.write(at + s, &b[s as usize * BS..i as usize * BS])?;
        }
        Ok(())
    }

    fn shift(&mut self, at: u64, n: u64) -> Result<(), DevError> {
        let size = self.dev.blocks();
        let h = self.head.as_mut().ok_or(DevError)?;
        h.copy = (0, 0);
        h.cut = if !h.on { at } else if at + n >= size { FULL } else { at + n };
        if h.off() {
            h.slots.clear();
        }
        let end = h.done();
        self.put(end)
    }

    /// Il prossimo tratto da convertire: inizio e lunghezza, al massimo `n` blocchi.
    pub(crate) fn next(&self, n: u64) -> Option<(u64, u64)> {
        let h = self.head.as_ref().filter(|h| !h.done())?;
        let size = self.dev.blocks();
        let cut = h.cut_in(size);
        Some(if h.on { (cut, n.min(size - cut)) } else { (cut - n.min(cut), n.min(cut)) })
    }

    /// Converte il tratto dato da [`Veil::next`]. `spare`: un posto libero grande uguale, o `None` se nel tratto
    /// non c'è niente che serva.
    pub(crate) fn step(&mut self, (at, n): (u64, u64), spare: Option<u64>) -> Result<(), DevError> {
        if self.stuck {
            return Err(DevError);
        }
        let r = self.advance(at, n, spare);
        self.stuck |= r.is_err();
        r
    }

    fn advance(&mut self, at: u64, n: u64, spare: Option<u64>) -> Result<(), DevError> {
        let on = self.head.as_ref().ok_or(DevError)?.on;
        let Some(to) = spare else {
            if on {
                let mut b = alloc::vec![0; n as usize * BS];
                self.keys.as_ref().ok_or(DevError)?.1.run(at, &mut b, true);
                let own = self.places();
                self.lay(at, &b, &|a| own.contains(&a))?;
                self.dev.flush()?;
            }
            return self.shift(at, n);
        };
        let mut b = alloc::vec![0; n as usize * BS];
        if self.dev.read(at, &mut b).is_err() {
            // Un settore rovinato era già perso: gli altri no, e quello lo ripara la prossima verifica.
            for (i, c) in b.chunks_exact_mut(BS).enumerate() {
                if self.dev.read(at + i as u64, c).is_err() {
                    c.fill(0);
                }
            }
        }
        self.keys.as_ref().ok_or(DevError)?.1.run(at, &mut b, on);
        self.dev.write(to, &b)?;
        self.dev.flush()?;
        self.head.as_mut().ok_or(DevError)?.copy = (to, n);
        self.put(false)?;
        self.land(&b)
    }

    /// Blocchi già a posto e blocchi in tutto.
    pub(crate) fn progress(&self) -> (u64, u64) {
        let size = self.dev.blocks();
        match &self.head {
            None => (size, size),
            Some(h) if h.on => (h.cut_in(size), size),
            Some(h) => (size - h.cut_in(size), size),
        }
    }

    /// Quanti blocchi di `lba..lba + n` sono cifrati (sempre i primi).
    fn split(&self, lba: u64, n: u64) -> u64 {
        self.head.as_ref().map_or(0, |h| h.cut.saturating_sub(lba).min(n))
    }

    fn decrypt(&self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        let k = self.split(lba, (buf.len() / BS) as u64) as usize;
        if k > 0 {
            self.keys.as_ref().ok_or(DevError)?.1.run(lba, &mut buf[..k * BS], false);
        }
        Ok(())
    }

    /// Il tratto come va sul disco, se è diverso.
    fn encrypt(&self, lba: u64, buf: &[u8]) -> Result<Option<Vec<u8>>, DevError> {
        let k = self.split(lba, (buf.len() / BS) as u64) as usize;
        if k == 0 {
            return Ok(None);
        }
        let mut b = Vec::from(buf);
        self.keys.as_ref().ok_or(DevError)?.1.run(lba, &mut b[..k * BS], true);
        Ok(Some(b))
    }

    /// L'intestazione se ne va: il disco entra in un pool in chiaro, o in un altro.
    pub(crate) fn clear(&mut self) -> Result<(), DevError> {
        if self.head.take().is_some() {
            for a in self.places() {
                self.dev.write(a, &[0; BS])?;
            }
            self.dev.flush()?;
        }
        (self.keys, self.stuck) = (None, false);
        Ok(())
    }
}

impl Head {
    fn cut_in(&self, size: u64) -> u64 {
        self.cut.min(size)
    }
    fn done(&self) -> bool {
        self.cut == if self.on { FULL } else { 0 }
    }
}

/// Il disco è cifrato (tutto o in parte), o lo sta diventando.
pub fn veiled(d: &mut dyn BlockDevice) -> bool {
    scan(d).is_some_and(|h| !h.off())
}

/// I byte in chiaro lasciati per la richiesta della password, da un disco cifrato.
pub fn hint(d: &mut dyn BlockDevice) -> Option<[u8; HINT]> {
    scan(d).filter(|h| !h.off()).map(|h| h.hint)
}

fn places(size: u64) -> [u64; 4] {
    [10, 11, size.saturating_sub(12), size.saturating_sub(11)]
}

fn scan(d: &mut dyn BlockDevice) -> Option<Head> {
    if d.blocks() < 2 * crate::io::LABEL + 8 {
        return None;
    }
    let mut b = alloc::vec![0; BS];
    places(d.blocks()).into_iter().filter_map(|a| d.read(a, &mut b).ok().and_then(|_| Head::decode(&b))).max_by_key(|h| h.seq)
}

impl BlockDevice for Veil {
    fn blocks(&self) -> u64 {
        self.dev.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        if self.stuck {
            return Err(DevError);
        }
        self.dev.read(lba, buf)?;
        self.decrypt(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        if self.stuck {
            return Err(DevError);
        }
        match self.encrypt(lba, buf)? {
            Some(b) => self.dev.write(lba, &b),
            None => self.dev.write(lba, buf),
        }
    }
    fn read_many(&mut self, r: &mut [(u64, Vec<u8>)]) -> Vec<bool> {
        if self.stuck {
            return alloc::vec![false; r.len()];
        }
        let mut ok = self.dev.read_many(r);
        for ((lba, b), ok) in r.iter_mut().zip(ok.iter_mut()) {
            *ok = *ok && self.decrypt(*lba, b).is_ok();
        }
        ok
    }
    fn write_many(&mut self, w: &[(u64, &[u8])]) -> Vec<bool> {
        if self.stuck {
            return alloc::vec![false; w.len()];
        }
        if self.head.as_ref().is_none_or(|h| h.cut == 0) {
            return self.dev.write_many(w);
        }
        let Ok(b) = w.iter().map(|&(lba, b)| self.encrypt(lba, b)).collect::<Result<Vec<_>, _>>() else { return alloc::vec![false; w.len()] };
        let v: Vec<(u64, &[u8])> = w.iter().zip(&b).map(|(&(lba, p), b)| (lba, b.as_deref().unwrap_or(p))).collect();
        self.dev.write_many(&v)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        if self.stuck {
            return Err(DevError);
        }
        self.dev.flush()
    }
    fn discard(&mut self, lba: u64, n: u64) -> Result<(), DevError> {
        self.dev.discard(lba, n)
    }
    fn rotational(&self) -> bool {
        self.dev.rotational()
    }
    fn velo(&mut self) -> Option<&mut Veil> {
        Some(self)
    }
}

/// La cifratura di un pool: chiave e intestazione da dare ai suoi dischi.
#[derive(Clone)]
pub(crate) struct Mantle {
    master: [u8; 32],
    pub head: Head,
}

impl Mantle {
    pub fn new(rng: &mut crypto::Rng) -> Mantle {
        let head = Head { set: rng.bytes(), epoch: 0, rev: 0, seq: 0, on: false, cut: 0, copy: (0, 0), salt: [0; 16], hint: [0; HINT], slots: Vec::new() };
        Mantle { master: rng.bytes(), head }
    }

    /// Il disco porta questa cifratura.
    pub fn on(&self, v: &Veil) -> bool {
        v.head.as_ref().is_some_and(|h| h.set == self.head.set)
    }

    /// Accende o spegne: chi era a metà torna indietro da dov'era.
    pub fn aim(&mut self, on: bool) {
        self.head.on = on;
        self.head.epoch += 1;
    }

    /// Una password sola e una chiave di recupero sola: la nuova prende il posto della vecchia.
    pub fn set(&mut self, rng: &mut crypto::Rng, kind: SlotKind, secret: &[u8], par: Params) -> Result<(), Error> {
        let (salt, par) = (rng.bytes(), par.check()?);
        let (wrapped, tag) = crypto::wrap(&crypto::passphrase_key(secret, &salt, par), &self.master);
        self.head.slots.retain(|s| s.kind != kind as u8);
        self.head.slots.push(Slot { kind: kind as u8, salt, par, wrapped, tag });
        self.head.rev += 1;
        Ok(())
    }

    /// Password, indizio e accensione, tutto insieme.
    pub fn wear(&mut self, rng: &mut crypto::Rng, secrets: &[(SlotKind, &[u8])], par: Params, hint: &[u8]) -> Result<(), Error> {
        if secrets.is_empty() || secrets.iter().any(|s| s.1.is_empty()) {
            return Err(Error::Invalid);
        }
        for (kind, s) in secrets {
            self.set(rng, *kind, s, par)?;
        }
        self.hint(hint);
        if !self.head.on {
            self.aim(true);
        }
        Ok(())
    }

    pub fn hint(&mut self, hint: &[u8]) {
        self.head.hint = [0; HINT];
        let n = hint.len().min(HINT);
        self.head.hint[..n].copy_from_slice(&hint[..n]);
        self.head.rev += 1;
    }

    pub fn opens(&self, secret: &[u8]) -> bool {
        self.head.open(secret).is_ok()
    }

    /// Dà al disco la cifratura del pool. `new`: quello che c'è sopra non serve, quindi nasce già tutto coperto.
    pub fn cover(&self, v: &mut Veil, rng: &mut crypto::Rng, new: bool) -> Result<(), DevError> {
        if new {
            v.clear()?;
        }
        if v.locked() {
            return Err(DevError);
        }
        let was = v.head.as_ref().filter(|h| h.set == self.head.set);
        if was.is_some_and(|h| (h.epoch, h.rev, h.on) == (self.head.epoch, self.head.rev, self.head.on)) || (was.is_none() && !self.head.on) {
            return Ok(());
        }
        let old = was.map(|h| (h.cut, h.salt, h.seq));
        let (cut, salt, seq) = old.unwrap_or((0, rng.bytes(), 0));
        let cut = if new && self.head.on { FULL } else { cut };
        v.keys = Some((self.master, Xts::new(&self.master, &salt)));
        v.head = Some(Head { cut, salt, seq, copy: (0, 0), ..self.head.clone() });
        if v.head.as_ref().is_some_and(|h| h.off()) {
            v.head.as_mut().unwrap().slots.clear();
        }
        v.put(true)
    }
}

/// Apre insieme i dischi di un pool. Fa fede chi ha l'accensione, e poi la password, più recente: un disco
/// rimasto fuori mentre cambiavano non si apre con quella vecchia. Possono essercene anche di altri pool, con
/// un'altra password. I dischi che restano chiusi spariscono dalla lista: valgono come mancanti.
pub(crate) fn open(devs: &mut [Option<Box<dyn BlockDevice>>], secret: Option<&[u8]>) -> Result<Vec<Mantle>, Error> {
    let mut sets: Vec<(Head, Option<[u8; 32]>)> = Vec::new();
    for v in devs.iter_mut().flatten().filter_map(|d| d.velo()) {
        let Some(h) = &v.head else { continue };
        let key = v.keys.as_ref().map(|k| k.0);
        match sets.iter_mut().find(|s| s.0.set == h.set) {
            Some(s) => {
                s.1 = s.1.or(key);
                // A parità, chi è ancora cifrato: gli altri possono aver già finito di scoprirsi.
                if (h.epoch, h.rev, !h.off()) > (s.0.epoch, s.0.rev, !s.0.off()) {
                    s.0 = h.clone();
                }
            }
            None => sets.push((h.clone(), key)),
        }
    }
    let mut out = Vec::new();
    // Il pool è tornato in chiaro mentre un disco mancava: con la password di allora torna anche lui.
    for (head, _) in sets.iter().filter(|s| s.0.off()) {
        for v in devs.iter_mut().flatten().filter_map(|d| d.velo()) {
            let Some(h) = v.head.clone().filter(|h| v.locked() && h.set == head.set) else { continue };
            if let Some(master) = secret.and_then(|s| h.open(s).ok()) {
                v.stuck = v.unlock(&master).is_err();
                out.push(Mantle { master, head: head.clone() });
            }
        }
    }
    sets.retain(|s| !s.0.off());
    let mut err = Error::Locked;
    for (head, master) in &sets {
        let master = match (master, secret) {
            (Some(m), _) => *m,
            (None, None) => continue,
            (None, Some(s)) => match head.open(s) {
                Ok(m) => m,
                Err(e) => {
                    err = e;
                    continue;
                }
            },
        };
        for v in devs.iter_mut().flatten().filter_map(|d| d.velo()) {
            if v.keys.is_none() && v.locked() && v.head.as_ref().is_some_and(|h| h.set == head.set) {
                match v.unlock(&master) {
                    Ok(()) | Err(Error::BadKey) => {}
                    // Il tratto a metà non si finisce: è il disco che non va, gli altri ci sono.
                    Err(_) => v.stuck = true,
                }
            }
        }
        out.push(Mantle { master, head: head.clone() });
    }
    if out.iter().all(|m| m.head.off()) && !sets.is_empty() {
        return Err(err);
    }
    for d in devs.iter_mut() {
        if d.as_mut().is_some_and(|d| d.velo().is_some_and(|v| v.locked() || v.stuck)) {
            *d = None;
        }
    }
    Ok(out)
}

/// Apre i dischi cifrati di un pool prima di montarlo: poi si leggono come gli altri e `Pool::mount` li prende così.
/// I dischi vanno già avvolti ([`Veil::wrap`]). `Locked` se serve una password, `BadKey` se non è quella: in quei casi
/// si può riprovare. Chi resta chiuso (un disco di un altro pool) diventa `None`.
pub fn unlock(devs: &mut [Option<Box<dyn BlockDevice>>], secret: Option<&[u8]>) -> Result<(), Error> {
    open(devs, secret).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IEEE 1619-2007, vettore 10 (AES-256, unità 0xff): i primi 32 byte del testo cifrato.
    #[test]
    fn xts_ieee_1619() {
        let hex = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect() };
        let k = |s: &str| Aes256::new_from_slice(&hex(s)).unwrap();
        let x = Xts(k("2718281828459045235360287471352662497757247093699959574966967627"), k("3141592653589793238462643383279502884197169399375105820974944592"));
        let mut b: Vec<u8> = (0..512).map(|i| i as u8).collect();
        x.unit(0xff, &mut b, true);
        assert_eq!(b[..32], hex("1c3b3a102f770386e4836c99e370cf9bea00803f5e482357a4ae12d414a3e63b"));
        x.unit(0xff, &mut b, false);
        assert!(b.iter().enumerate().all(|(i, &v)| v == i as u8));
    }
}
