//! Relay a cassette: tiene le buste sigillate finché il destinatario non le ritira. Non conosce
//! né il mittente né il testo; vede solo l'indirizzo della cassetta, la dimensione e l'ora.
//! Niente rete qui: chi ospita il relay passa byte, ora (minuti) e indirizzi.
use crate::frag::{split, Reasm};
use alloc::vec::Vec;

struct GBox {
    mb: [u8; 32],
    next: u32,
    items: Vec<(u32, u32, Vec<u8>)>,
}

pub struct Relay {
    /// Buste in arrivo a pezzi, per chi le manda (indirizzo e porta, chiave scelta da chi ospita).
    rx: Vec<(u64, Reasm)>,
    next_id: u16,
    boxes: Vec<([u8; 32], Vec<(u32, Vec<u8>)>)>,
    /// Cassette di gruppo: un registro che si legge senza svuotarlo (numero, minuto, busta).
    groups: Vec<GBox>,
    /// Limiti: buste per cassetta, byte per busta, cassette, vita di una busta in minuti.
    pub max_box: usize,
    pub max_msg: usize,
    pub max_boxes: usize,
    pub ttl: u32,
    /// Freno al traffico: al massimo `max_rate` datagrammi al minuto da ciascun mittente (e al massimo
    /// 256 mittenti tenuti d'occhio). Chi supera il limite non riceve risposta.
    pub max_rate: u16,
    rate: Vec<(u64, u32, u16)>,
    dirty: bool,
}

impl Default for Relay {
    fn default() -> Self {
        Relay { rx: Vec::new(), next_id: 0, boxes: Vec::new(), groups: Vec::new(), max_box: 256, max_msg: 16 * 1024, max_boxes: 4096, ttl: 14 * 1440, max_rate: 2400, rate: Vec::new(), dirty: false }
    }
}

impl Relay {
    /// Lascia una busta nella cassetta di `to`. Falso se supera i limiti (il mittente riprova).
    pub fn put(&mut self, to: [u8; 32], now: u32, blob: &[u8]) -> bool {
        if blob.len() > self.max_msg || blob.is_empty() {
            return false;
        }
        let i = match self.boxes.iter().position(|b| b.0 == to) {
            Some(i) => i,
            None if self.boxes.len() < self.max_boxes => {
                self.boxes.push((to, Vec::new()));
                self.boxes.len() - 1
            }
            None => return false,
        };
        let b = &mut self.boxes[i].1;
        b.retain(|m| now.saturating_sub(m.0) < self.ttl);
        if b.len() >= self.max_box {
            return false;
        }
        b.push((now, blob.to_vec()));
        self.dirty = true;
        true
    }

    /// Il destinatario ritira tutto quello che ha (le buste scadute non ci sono più).
    pub fn take(&mut self, who: &[u8; 32], now: u32) -> Vec<Vec<u8>> {
        let Some(i) = self.boxes.iter().position(|b| b.0 == *who) else { return Vec::new() };
        self.dirty = true;
        let (_, b) = self.boxes.swap_remove(i);
        b.into_iter().filter(|m| now.saturating_sub(m.0) < self.ttl).map(|m| m.1).collect()
    }

    /// Buste in attesa (per l'elenco del gestore).
    pub fn waiting(&self) -> usize {
        self.boxes.iter().map(|b| b.1.len()).sum()
    }

    /// Toglie le buste scadute e le cassette vuote.
    pub fn purge(&mut self, now: u32) {
        let ttl = self.ttl;
        self.boxes.iter_mut().for_each(|b| b.1.retain(|m| now.saturating_sub(m.0) < ttl));
        self.boxes.retain(|b| !b.1.is_empty());
    }
}

impl Relay {
    /// Aggiunge una busta al registro del gruppo `mb`.
    pub fn put_group(&mut self, mb: [u8; 32], now: u32, blob: &[u8]) -> bool {
        if blob.len() > self.max_msg || blob.is_empty() {
            return false;
        }
        let i = match self.groups.iter().position(|g| g.mb == mb) {
            Some(i) => i,
            None if self.groups.len() < self.max_boxes => {
                self.groups.push(GBox { mb, next: 0, items: Vec::new() });
                self.groups.len() - 1
            }
            None => return false,
        };
        let ttl = self.ttl;
        let g = &mut self.groups[i];
        g.items.retain(|m| now.saturating_sub(m.1) < ttl);
        if g.items.len() >= self.max_box * 2 {
            g.items.remove(0);
        }
        g.items.push((g.next, now, blob.to_vec()));
        g.next += 1;
        self.dirty = true;
        true
    }

    /// Le buste del gruppo dal numero `since` (al massimo 8) e da dove riprendere.
    pub fn read_group(&mut self, mb: &[u8; 32], since: u32, now: u32) -> (Vec<Vec<u8>>, u32) {
        let ttl = self.ttl;
        let Some(g) = self.groups.iter_mut().find(|g| g.mb == *mb) else { return (Vec::new(), since) };
        g.items.retain(|m| now.saturating_sub(m.1) < ttl);
        let got: Vec<&(u32, u32, Vec<u8>)> = g.items.iter().filter(|m| m.0 >= since).take(8).collect();
        let next = got.last().map_or(since.max(g.items.first().map_or(g.next, |m| m.0)), |m| m.0 + 1);
        (got.into_iter().map(|m| m.2.clone()).collect(), next)
    }

    /// Un datagramma arrivato da `src` (qualunque numero che distingua chi manda, per esempio
    /// l'indirizzo e la porta) all'ora `now_min`; torna i datagrammi di risposta.
    /// «P» + cassetta(32) + pezzo: lascia una busta. «G» + richiesta firmata: ritira (risposte
    /// «B» + pezzi per ogni busta, poi «E»). Fino a 8 buste per ritiro; il resto al prossimo.
    pub fn serve(&mut self, src: u64, now_min: u32, dg: &[u8]) -> Vec<Vec<u8>> {
        if !self.allow(src, now_min) {
            return Vec::new();
        }
        match dg.first() {
            Some(op @ (b'P' | b'Q')) if dg.len() > 37 => {
                let mb: [u8; 32] = dg[1..33].try_into().expect("32");
                let i = match self.rx.iter().position(|r| r.0 == src) {
                    Some(i) => i,
                    None => {
                        if self.rx.len() >= 64 {
                            self.rx.remove(0);
                        }
                        self.rx.push((src, Reasm::default()));
                        self.rx.len() - 1
                    }
                };
                if let Some(blob) = self.rx[i].1.push(&dg[33..]) {
                    if *op == b'Q' {
                        self.put_group(mb, now_min, &blob);
                    } else {
                        self.put(mb, now_min, &blob);
                    }
                }
                Vec::new()
            }
            Some(b'G') => {
                let Some((mb, t)) = crate::check_get(dg) else { return Vec::new() };
                if t.abs_diff(now_min) > 5 {
                    return Vec::new();
                }
                let mut out = Vec::new();
                let mut all = self.take(&mb, now_min);
                let rest = all.split_off(all.len().min(8));
                for b in rest {
                    self.put(mb, now_min, &b);
                }
                for b in all {
                    self.next_id = self.next_id.wrapping_add(1);
                    out.extend(split(self.next_id, &b).into_iter().map(|p| [&[b'B'][..], &p].concat()));
                }
                out.push(Vec::from(&b"E"[..]));
                out
            }
            Some(b'H') => {
                let Some((mb, t, since)) = crate::check_hget(dg) else { return Vec::new() };
                if t.abs_diff(now_min) > 5 {
                    return Vec::new();
                }
                let (blobs, next) = self.read_group(&mb, since, now_min);
                let mut out = Vec::new();
                for b in blobs {
                    self.next_id = self.next_id.wrapping_add(1);
                    out.extend(split(self.next_id, &b).into_iter().map(|p| [&[b'b'][..], &p].concat()));
                }
                out.push([&[b'e'][..], &mb, &next.to_le_bytes()].concat());
                out
            }
            _ => Vec::new(),
        }
    }
}

impl Relay {
    /// Conta un datagramma di `src` in questo minuto; falso se ne ha già mandati troppi.
    fn allow(&mut self, src: u64, now: u32) -> bool {
        match self.rate.iter().position(|r| r.0 == src) {
            Some(i) => {
                let r = &mut self.rate[i];
                if r.1 != now {
                    (r.1, r.2) = (now, 0);
                }
                r.2 = r.2.saturating_add(1);
                r.2 <= self.max_rate
            }
            None => {
                if self.rate.len() >= 256 {
                    self.rate.remove(0);
                }
                self.rate.push((src, now, 1));
                true
            }
        }
    }

    /// Qualcosa è cambiato dall'ultimo salvataggio.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Cassette e gruppi da salvare (sopravvivono a un riavvio). Torna `None` se supera `max` byte
    /// (meglio non salvare che riempire il disco). Dopo il salvataggio il segno «cambiato» si toglie.
    pub fn to_bytes(&mut self, max: usize) -> Option<Vec<u8>> {
        let mut o = Vec::from(&b"TRL1"[..]);
        o.extend((self.boxes.len() as u32).to_le_bytes());
        for (mb, items) in &self.boxes {
            o.extend(mb);
            o.extend((items.len() as u32).to_le_bytes());
            for (t, b) in items {
                o.extend(t.to_le_bytes());
                o.extend((b.len() as u32).to_le_bytes());
                o.extend(b);
            }
            if o.len() > max {
                return None;
            }
        }
        o.extend((self.groups.len() as u32).to_le_bytes());
        for g in &self.groups {
            o.extend(g.mb);
            o.extend(g.next.to_le_bytes());
            o.extend((g.items.len() as u32).to_le_bytes());
            for (n, t, b) in &g.items {
                o.extend(n.to_le_bytes());
                o.extend(t.to_le_bytes());
                o.extend((b.len() as u32).to_le_bytes());
                o.extend(b);
            }
            if o.len() > max {
                return None;
            }
        }
        self.dirty = false;
        Some(o)
    }

    /// Ricarica ciò che `to_bytes` ha salvato (rovina = si riparte vuoti).
    pub fn load(&mut self, b: &[u8]) -> bool {
        struct R<'a>(&'a [u8]);
        impl R<'_> {
            fn u32(&mut self) -> Option<u32> {
                let (h, t) = self.0.split_at_checked(4)?;
                self.0 = t;
                Some(u32::from_le_bytes(h.try_into().ok()?))
            }
            fn take(&mut self, n: usize) -> Option<&[u8]> {
                let (h, t) = self.0.split_at_checked(n)?;
                self.0 = t;
                Some(h)
            }
        }
        let go = || -> Option<(Vec<([u8; 32], Vec<(u32, Vec<u8>)>)>, Vec<GBox>)> {
            let mut r = R(b.strip_prefix(b"TRL1")?);
            let (mut boxes, mut groups) = (Vec::new(), Vec::new());
            for _ in 0..r.u32()? {
                let mb: [u8; 32] = r.take(32)?.try_into().ok()?;
                let mut items = Vec::new();
                for _ in 0..r.u32()? {
                    let t = r.u32()?;
                    let n = r.u32()? as usize;
                    items.push((t, r.take(n)?.to_vec()));
                }
                boxes.push((mb, items));
            }
            for _ in 0..r.u32()? {
                let mb: [u8; 32] = r.take(32)?.try_into().ok()?;
                let next = r.u32()?;
                let mut items = Vec::new();
                for _ in 0..r.u32()? {
                    let (n, t) = (r.u32()?, r.u32()?);
                    let l = r.u32()? as usize;
                    items.push((n, t, r.take(l)?.to_vec()));
                }
                groups.push(GBox { mb, next, items });
            }
            Some((boxes, groups))
        };
        match go() {
            Some((boxes, groups)) => {
                (self.boxes, self.groups) = (boxes, groups);
                true
            }
            None => false,
        }
    }
}
