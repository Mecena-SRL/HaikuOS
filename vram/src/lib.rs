//! Gestore della memoria video: superfici (finestre, sfondo, buffer) in due livelli, VRAM e RAM,
//! come i livelli veloci della memoria unificata (`sim/src/fusion.rs`, docs/fusion-memory.md).
//!
//! Regole:
//! - Ogni superficie è contigua (righe consecutive): il compositore la legge con comandi `Copy`
//!   e `Blend` su memoria lineare. Inizio allineato a `ALIGN` byte.
//! - Si alloca prima in VRAM. Se lo spazio libero c'è ma è frammentato, si compatta: le superfici
//!   scorrono verso l'inizio e ogni spostamento diventa un `Move` (una copia per la GPU, da
//!   eseguire prima di leggere di nuovo le superfici).
//! - Se manca spazio, si sfrattano le superfici *rigenerabili* (contenuto ridisegnabile, es. una
//!   finestra ridotta a icona) meno usate di recente, mai quelle usate nel fotogramma in corso.
//!   Una superficie sfrattata sparisce: `get` dà `None` e il chiamante la ridisegna.
//! - In modo unificato, se la VRAM non basta, la superficie va in RAM (stesso spazio di indirizzi,
//!   la GPU la legge pagando il bus). `rebalance` la riporta in VRAM quando si libera posto.
//! - Nessuna allocazione dinamica: tabella di `N` superfici, liste di spostamenti a capacità fissa.
#![cfg_attr(not(test), no_std)]

/// Allineamento dell'inizio di ogni superficie (una riga di cache abbondante).
pub const ALIGN: usize = 256;
/// Spostamenti registrati in attesa di esecuzione.
pub const MOVES: usize = 64;
/// Proprietari (app) con un limite di VRAM: 0 = sistema. Il limite viene dal registro del monolite.
pub const OWNERS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Vram,
    Ram,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// La GPU legge solo la VRAM: se non basta, l'allocazione fallisce.
    Separate,
    /// La GPU legge anche la RAM (con costo): la RAM fa da riserva.
    Unified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nessuno spazio, nemmeno dopo compattazione e sfratti.
    NoSpace,
    /// Tabella delle superfici piena.
    Full,
    /// Misura nulla o troppo grande.
    BadSize,
    /// Handle scaduto (superficie liberata o sfrattata).
    BadHandle,
    /// Oltre il limite di VRAM del proprietario (modo separato) o proprietario fuori tabella.
    Quota,
    /// Troppi spostamenti in attesa: eseguire `take_moves` prima.
    MovesPending,
}

/// Handle opaco: indice e generazione. Dopo uno sfratto o un `free` l'handle vecchio non vale più.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(u32);

impl Handle {
    fn new(i: usize, gen: u16) -> Handle {
        Handle(i as u32 | (gen as u32) << 16)
    }
    fn index(self) -> usize {
        (self.0 & 0xFFFF) as usize
    }
    fn gen(self) -> u16 {
        (self.0 >> 16) as u16
    }
}

/// Superficie assegnata: indirizzo (nello spazio comune ai due livelli), misura in pixel e byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    pub tier: Tier,
    pub addr: usize,
    pub w: u32,
    pub h: u32,
    pub bpp: u32,
    pub bytes: usize,
    /// App proprietaria (0 = sistema).
    pub owner: u8,
    /// Contenuto ridisegnabile: può essere sfrattata.
    pub purgeable: bool,
    /// Ultimo fotogramma in cui è stata usata (`touch`).
    pub last_use: u32,
}

/// Spostamento da eseguire (copia di `len` byte da `src` a `dst`), in ordine.
/// Le zone possono sovrapporsi solo con `dst < src`: una copia in avanti (memmove) è corretta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub src: usize,
    pub dst: usize,
    pub len: usize,
}

/// Contatori per il pannello di sistema e per il modello di costo dello scarico GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Stats {
    pub allocs: u32,
    pub evictions: u32,
    pub compactions: u32,
    pub spills: u32,
    pub promotions: u32,
    pub moved_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pool {
    base: usize,
    size: usize,
}

#[derive(Clone, Copy)]
struct Slot {
    gen: u16,
    surf: Option<Surface>,
}

pub struct Vram<const N: usize> {
    pools: [Option<Pool>; 2],
    slots: [Slot; N],
    mode: Mode,
    frame: u32,
    moves: [Move; MOVES],
    nmoves: usize,
    limit: [usize; OWNERS],
    pub stats: Stats,
}

fn align_up(x: usize) -> usize {
    x.div_ceil(ALIGN) * ALIGN
}

fn tier_idx(t: Tier) -> usize {
    match t {
        Tier::Vram => 0,
        Tier::Ram => 1,
    }
}

impl<const N: usize> Default for Vram<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Vram<N> {
    pub const fn new() -> Self {
        Vram {
            pools: [None; 2],
            slots: [Slot { gen: 0, surf: None }; N],
            mode: Mode::Separate,
            frame: 0,
            moves: [Move { src: 0, dst: 0, len: 0 }; MOVES],
            nmoves: 0,
            limit: [usize::MAX; OWNERS],
            stats: Stats { allocs: 0, evictions: 0, compactions: 0, spills: 0, promotions: 0, moved_bytes: 0 },
        }
    }

    /// Assegna la memoria di un livello: `size` byte da `base` (allineata qui a `ALIGN`).
    /// Le superfici già nel livello restano (il livello va dato una volta, all'avvio).
    pub fn set_pool(&mut self, tier: Tier, base: usize, size: usize) {
        let b = align_up(base);
        let size = size.saturating_sub(b - base) / ALIGN * ALIGN;
        self.pools[tier_idx(tier)] = (size > 0).then_some(Pool { base: b, size });
    }

    pub fn set_mode(&mut self, m: Mode) {
        self.mode = m;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Fotogramma successivo: le superfici non toccate in questo diventano candidabili allo sfratto.
    pub fn next_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// Segna la superficie come usata in questo fotogramma.
    pub fn touch(&mut self, h: Handle) {
        let f = self.frame;
        if let Some(s) = self.get_mut(h) {
            s.last_use = f;
        }
    }

    pub fn get(&self, h: Handle) -> Option<Surface> {
        let s = self.slots.get(h.index())?;
        if s.gen == h.gen() { s.surf } else { None }
    }

    fn get_mut(&mut self, h: Handle) -> Option<&mut Surface> {
        let s = self.slots.get_mut(h.index())?;
        if s.gen == h.gen() { s.surf.as_mut() } else { None }
    }

    /// Byte occupati e liberi nel livello.
    pub fn used(&self, t: Tier) -> usize {
        self.slots.iter().filter_map(|s| s.surf).filter(|s| s.tier == t).map(|s| align_up(s.bytes)).sum()
    }

    pub fn capacity(&self, t: Tier) -> usize {
        self.pools[tier_idx(t)].map_or(0, |p| p.size)
    }

    pub fn free_bytes(&self, t: Tier) -> usize {
        self.capacity(t) - self.used(t)
    }

    /// Spazio libero contiguo più grande del livello.
    pub fn largest_free(&self, t: Tier) -> usize {
        let Some(p) = self.pools[tier_idx(t)] else { return 0 };
        let mut best = 0;
        self.gaps(t, p, |a, b| best = best.max(b - a));
        best
    }

    /// Superfici del livello ordinate per indirizzo (indici di slot), in `out`; ritorna quante.
    fn sorted(&self, t: Tier, out: &mut [usize; N]) -> usize {
        let mut n = 0;
        for (i, s) in self.slots.iter().enumerate() {
            if s.surf.is_some_and(|x| x.tier == t) {
                out[n] = i;
                n += 1;
            }
        }
        // Inserzione: N è piccolo (decine).
        for i in 1..n {
            let mut j = i;
            while j > 0 && self.addr(out[j]) < self.addr(out[j - 1]) {
                out.swap(j, j - 1);
                j -= 1;
            }
        }
        n
    }

    fn addr(&self, i: usize) -> usize {
        self.slots[i].surf.map_or(0, |s| s.addr)
    }

    /// Spazi liberi [a, b) del livello, in ordine.
    fn gaps(&self, t: Tier, p: Pool, mut each: impl FnMut(usize, usize)) {
        let mut idx = [0usize; N];
        let n = self.sorted(t, &mut idx);
        let mut at = p.base;
        for &i in &idx[..n] {
            let s = self.slots[i].surf.unwrap_or_else(|| unreachable!());
            if s.addr > at {
                each(at, s.addr);
            }
            at = s.addr + align_up(s.bytes);
        }
        if p.base + p.size > at {
            each(at, p.base + p.size);
        }
    }

    fn first_fit(&self, t: Tier, bytes: usize) -> Option<usize> {
        let p = self.pools[tier_idx(t)]?;
        let need = align_up(bytes);
        let mut found = None;
        self.gaps(t, p, |a, b| {
            if found.is_none() && b - a >= need {
                found = Some(a);
            }
        });
        found
    }

    /// Fa scorrere le superfici del livello verso l'inizio. Registra gli spostamenti.
    fn compact(&mut self, t: Tier) -> Result<(), Error> {
        let Some(p) = self.pools[tier_idx(t)] else { return Ok(()) };
        let mut idx = [0usize; N];
        let n = self.sorted(t, &mut idx);
        if self.nmoves + n > MOVES {
            return Err(Error::MovesPending);
        }
        let mut at = p.base;
        for &i in &idx[..n] {
            let Some(s) = self.slots[i].surf.as_mut() else { continue };
            if s.addr != at {
                // Verso indirizzi più bassi: la copia in avanti non rilegge byte già scritti.
                self.moves[self.nmoves] = Move { src: s.addr, dst: at, len: s.bytes };
                self.nmoves += 1;
                self.stats.moved_bytes += s.bytes;
                s.addr = at;
            }
            at += align_up(s.bytes);
        }
        self.stats.compactions += 1;
        Ok(())
    }

    /// Sfratta la superficie rigenerabile meno usata del livello (non toccata in questo fotogramma).
    fn evict_one(&mut self, t: Tier) -> bool {
        let f = self.frame;
        let victim = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.surf.map(|x| (i, x)))
            .filter(|(_, x)| x.tier == t && x.purgeable && x.last_use != f)
            .max_by_key(|(_, x)| f.wrapping_sub(x.last_use))
            .map(|(i, _)| i);
        match victim {
            Some(i) => {
                self.release(i);
                self.stats.evictions += 1;
                true
            }
            None => false,
        }
    }

    fn release(&mut self, i: usize) {
        self.slots[i].surf = None;
        self.slots[i].gen = self.slots[i].gen.wrapping_add(1);
    }

    /// Cerca posto nel livello: prima diretto, poi compattando, poi sfrattando.
    fn place(&mut self, t: Tier, bytes: usize) -> Result<Option<usize>, Error> {
        if self.pools[tier_idx(t)].is_none() {
            return Ok(None);
        }
        loop {
            if let Some(a) = self.first_fit(t, bytes) {
                return Ok(Some(a));
            }
            if self.free_bytes(t) >= align_up(bytes) {
                self.compact(t)?;
                continue;
            }
            if !self.evict_one(t) {
                return Ok(None);
            }
        }
    }

    /// Nuova superficie `w`×`h` da `bpp` byte per pixel. `purgeable`: contenuto ridisegnabile.
    pub fn alloc(&mut self, w: u32, h: u32, bpp: u32, purgeable: bool) -> Result<Handle, Error> {
        self.alloc_as(0, w, h, bpp, purgeable)
    }

    /// Come `alloc`, per l'app `owner`: in VRAM solo entro il suo limite (`set_limit`); oltre,
    /// in modo unificato va in RAM, in modo separato `Quota`.
    pub fn alloc_as(&mut self, owner: u8, w: u32, h: u32, bpp: u32, purgeable: bool) -> Result<Handle, Error> {
        let lim = *self.limit.get(owner as usize).ok_or(Error::Quota)?;
        let bytes = (w as usize).checked_mul(h as usize).and_then(|p| p.checked_mul(bpp as usize)).ok_or(Error::BadSize)?;
        if bytes == 0 {
            return Err(Error::BadSize);
        }
        if bytes > self.capacity(Tier::Vram).max(self.capacity(Tier::Ram)) {
            return Err(Error::BadSize);
        }
        let i = self.slots.iter().position(|s| s.surf.is_none()).ok_or(Error::Full)?;
        let fits = self.owned(owner, Tier::Vram) + align_up(bytes) <= lim;
        if !fits && self.mode == Mode::Separate {
            return Err(Error::Quota);
        }
        let (tier, addr) = match if fits { self.place(Tier::Vram, bytes)? } else { None } {
            Some(a) => (Tier::Vram, a),
            None if self.mode == Mode::Unified => match self.place(Tier::Ram, bytes)? {
                Some(a) => {
                    self.stats.spills += 1;
                    (Tier::Ram, a)
                }
                None => return Err(Error::NoSpace),
            },
            None => return Err(Error::NoSpace),
        };
        // Lo sfratto può aver liberato lo slot scelto o altri: lo slot `i` era già libero.
        self.slots[i].surf = Some(Surface { tier, addr, w, h, bpp, bytes, owner, purgeable, last_use: self.frame });
        self.stats.allocs += 1;
        Ok(Handle::new(i, self.slots[i].gen))
    }

    /// Byte del livello tenuti da `owner`.
    pub fn owned(&self, owner: u8, t: Tier) -> usize {
        self.slots.iter().filter_map(|s| s.surf).filter(|s| s.owner == owner && s.tier == t).map(|s| align_up(s.bytes)).sum()
    }

    /// Limite di VRAM di `owner` (Grant o Revoke del monolite). Se è sopra: sfratta le sue superfici
    /// rigenerabili meno usate, poi in modo unificato sposta le altre in RAM. Ritorna i byte ancora
    /// oltre il limite (0 = rispettato).
    pub fn set_limit(&mut self, owner: u8, bytes: usize) -> usize {
        let Some(l) = self.limit.get_mut(owner as usize) else { return 0 };
        *l = bytes;
        while self.owned(owner, Tier::Vram) > bytes {
            let f = self.frame;
            let mine = |purge: bool| {
                self.slots
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| s.surf.map(|x| (i, x)))
                    .filter(|(_, x)| x.owner == owner && x.tier == Tier::Vram && x.purgeable == purge)
                    .max_by_key(|(_, x)| f.wrapping_sub(x.last_use))
            };
            if let Some((i, _)) = mine(true) {
                self.release(i);
                self.stats.evictions += 1;
                continue;
            }
            let Some((i, x)) = mine(false) else { break };
            if self.mode != Mode::Unified || self.nmoves >= MOVES {
                break;
            }
            let Ok(Some(dst)) = self.place(Tier::Ram, x.bytes) else { break };
            self.moves[self.nmoves] = Move { src: x.addr, dst, len: x.bytes };
            self.nmoves += 1;
            self.stats.moved_bytes += x.bytes;
            self.slots[i].surf = Some(Surface { tier: Tier::Ram, addr: dst, ..x });
        }
        self.owned(owner, Tier::Vram).saturating_sub(bytes)
    }

    pub fn free(&mut self, h: Handle) -> Result<(), Error> {
        self.get(h).ok_or(Error::BadHandle)?;
        self.release(h.index());
        Ok(())
    }

    /// Cambia se la superficie è rigenerabile (es. finestra ridotta a icona: sì; visibile: no).
    pub fn set_purgeable(&mut self, h: Handle, p: bool) {
        if let Some(s) = self.get_mut(h) {
            s.purgeable = p;
        }
    }

    /// Riporta in VRAM, al massimo `budget` superfici in RAM, dalle più usate di recente.
    /// Registra gli spostamenti. Ritorna quante ne ha spostate.
    pub fn rebalance(&mut self, budget: usize) -> usize {
        let mut done = 0;
        while done < budget && self.nmoves < MOVES {
            let f = self.frame;
            let cand = self
                .slots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.surf.map(|x| (i, x)))
                .filter(|(_, x)| x.tier == Tier::Ram && self.owned(x.owner, Tier::Vram) + align_up(x.bytes) <= self.limit[x.owner as usize])
                .min_by_key(|(_, x)| f.wrapping_sub(x.last_use));
            let Some((i, s)) = cand else { break };
            // Solo spazio già libero: la promozione non sfratta e non compatta.
            let Some(dst) = self.first_fit(Tier::Vram, s.bytes) else { break };
            self.moves[self.nmoves] = Move { src: s.addr, dst, len: s.bytes };
            self.nmoves += 1;
            self.stats.moved_bytes += s.bytes;
            self.stats.promotions += 1;
            if let Some(x) = self.slots[i].surf.as_mut() {
                x.tier = Tier::Vram;
                x.addr = dst;
            }
            done += 1;
        }
        done
    }

    /// Spostamenti in attesa, in ordine di esecuzione. Vanno eseguiti tutti, nell'ordine, prima di
    /// leggere o scrivere qualsiasi superficie (una nuova può stare dove ne stava una spostata);
    /// poi `clear_moves`.
    pub fn moves(&self) -> &[Move] {
        &self.moves[..self.nmoves]
    }

    pub fn clear_moves(&mut self) {
        self.nmoves = 0;
    }

    /// Superfici vive.
    pub fn count(&self) -> usize {
        self.slots.iter().filter(|s| s.surf.is_some()).count()
    }
}

/// Esegue gli spostamenti su una memoria `mem` che parte dall'indirizzo `origin` (host e test;
/// il kernel copia direttamente in memoria fisica o li manda alla GPU come `Copy`).
pub fn apply(moves: &[Move], mem: &mut [u8], origin: usize) {
    for m in moves {
        let (s, d) = (m.src - origin, m.dst - origin);
        mem.copy_within(s..s + m.len, d);
    }
}
