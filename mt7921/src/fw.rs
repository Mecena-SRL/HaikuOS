//! I due file del firmware: la correzione della memoria fissa (numeri con la testa in fondo) e il
//! programma, che ha in coda l'elenco dei pezzi. Qui si leggono e basta: la scheda li verifica e li
//! decifra da sola.

/// Un pezzo da caricare: dove va, come (bit per la scheda) e cosa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part<'a> {
    pub addr: u32,
    pub mode: u32,
    pub data: &'a [u8],
}

/// Vuole una risposta; cifrato; contatore da capo; come è cifrato.
const REPLY: u32 = 1 << 31;
const SEALED: u32 = 1;
const RESTART: u32 = 1 << 3;
const SCRAMBLED: u32 = 1 << 6;

fn le32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

const PATCH_HEAD: usize = 96;
const PATCH_PART: usize = 64;

/// Il pezzo `i` della correzione. `None`: finiti, o file rovinato (vedi `patch_ok`).
pub fn patch(f: &[u8], i: usize) -> Option<Part<'_>> {
    if i >= be32(f, 44)? as usize {
        return None;
    }
    let s = f.get(PATCH_HEAD + i * PATCH_PART..)?.get(..PATCH_PART)?;
    let (at, len) = (be32(s, 4)? as usize, be32(s, 16)? as usize);
    let info = be32(s, 20)?;
    let mode = match info >> 24 {
        _ if info == u32::MAX => 0,
        0 => 0,
        1 => SEALED | RESTART | (info & 3) << 1,
        2 => SEALED | RESTART | SCRAMBLED,
        _ => return None,
    };
    (be32(s, 0)? & 0xffff == 2).then_some(())?;
    Some(Part { addr: be32(s, 12)?, mode: REPLY | mode, data: f.get(at..at.checked_add(len)?)? })
}

pub fn patch_ok(f: &[u8]) -> bool {
    be32(f, 44).is_some_and(|n| (1..=16).contains(&n) && (0..n as usize).all(|i| patch(f, i).is_some()))
}

const TAIL: usize = 36;
const REGION: usize = 40;

/// Il programma. I pezzi stanno in fila dall'inizio del file.
#[derive(Clone, Copy)]
pub struct Image<'a> {
    f: &'a [u8],
    regions: usize,
}

impl<'a> Image<'a> {
    pub fn parse(f: &'a [u8]) -> Option<Self> {
        let tail = f.get(f.len().checked_sub(TAIL)?..)?;
        let i = Image { f, regions: tail[2] as usize };
        (1..=16).contains(&i.regions).then_some(())?;
        i.table()?;
        (0..i.regions).all(|k| i.region(k).is_some()).then_some(i)
    }
    /// Versione dichiarata, per i registri di avvio.
    pub fn version(&self) -> &'a [u8] {
        &self.f[self.f.len() - TAIL + 17..][..15]
    }
    fn table(&self) -> Option<&'a [u8]> {
        self.f.get(self.f.len().checked_sub(TAIL + REGION * self.regions)?..self.f.len() - TAIL)
    }
    /// Il pezzo `k`: indirizzo, dati, bit, tipo.
    fn region(&self, k: usize) -> Option<(u32, &'a [u8], u8, u8)> {
        let t = self.table()?;
        let mut at = 0usize;
        for i in 0..k {
            at = at.checked_add(le32(t, i * REGION + 20)? as usize)?;
        }
        let r = t.get(k * REGION..(k + 1) * REGION)?;
        let end = at.checked_add(le32(r, 20)? as usize)?;
        (end <= self.f.len() - TAIL - t.len()).then_some(())?;
        Some((le32(r, 16)?, &self.f[at..end], r[24], r[25]))
    }
    /// I pezzi da caricare.
    pub fn parts(&self) -> impl Iterator<Item = Part<'a>> + '_ {
        (0..self.regions).filter_map(|k| self.region(k)).filter(|r| r.2 & 0x40 == 0).map(|(addr, data, bits, _)| {
            let sealed = if bits & 1 != 0 { SEALED | RESTART } else { 0 } | if bits & 0x10 != 0 { SCRAMBLED } else { 0 };
            Part { addr, mode: REPLY | sealed | (bits & 6) as u32, data }
        })
    }
    /// Da dove parte il programma, se non dal posto solito.
    pub fn entry(&self) -> Option<u32> {
        (0..self.regions).filter_map(|k| self.region(k)).filter(|r| r.2 & 0x60 == 0x20).last().map(|r| r.0)
    }

    /// Le tabelle coi limiti di potenza.
    fn rules(&self) -> Option<&'a [u8]> {
        (0..self.regions).filter_map(|k| self.region(k)).find(|r| r.2 & 0x40 != 0 && r.3 == 2).map(|r| r.1)
    }

    /// Lo stesso di `limits` nel file dell'MT7925: `each(tabella, versione, tipo, dati)`.
    pub fn limits3(&self, country: [u8; 2], variant: u8, mut each: impl FnMut(u8, u8, [u8; 2], &[u8])) {
        let Some(mut t) = self.rules() else { return };
        let mut seen = 0u8;
        while let Some(len) = le32(t, 0).map(|n| n as usize).filter(|n| (16..=t.len()).contains(n)) {
            let (table, rest) = t.split_at(len);
            t = rest;
            let idx = table[4];
            // Le tabelle dopo la seconda sono di 802.11be e l'elenco dei paesi, che qui non servono.
            if idx > 1 || seen >> idx & 1 != 0 || table[7] & 3 != variant {
                continue;
            }
            seen |= 1 << idx;
            // Prima dove sta ogni pezzo, poi chi lo usa, poi i pezzi.
            let (d, places) = (&table[16..], table[8] as usize * 16);
            let Some(end) = le32(d, 4).map(|n| n as usize) else { continue };
            for r in d.get(places..end).unwrap_or(&[]).chunks_exact(8).filter(|r| r[..2] == country) {
                let Some(p) = (r[4] as usize).checked_sub(1).filter(|k| k * 16 < places).map(|k| k * 16) else { continue };
                let (Some(at), Some(n)) = (le32(d, p + 4), le32(d, p + 8)) else { continue };
                if let Some(v) = (at as usize).checked_add(n as usize).and_then(|e| d.get(at as usize..e)) {
                    each(idx, table[5], [r[2], r[3]], v);
                }
            }
        }
    }

    /// Limiti di potenza di MediaTek per il paese `country`, da passare al firmware così come sono:
    /// `each(tabella, tipo, dati)`. `variant`: montaggio della scheda, dalla memoria di fabbrica.
    pub fn limits(&self, country: [u8; 2], variant: u8, mut each: impl FnMut(u8, [u8; 2], &[u8])) {
        let Some(mut t) = self.rules() else { return };
        let mut seen = 0u8;
        while let Some(len) = le32(t, 0).map(|n| n as usize).filter(|n| (16..=t.len()).contains(n)) {
            let (table, rest) = t.split_at(len);
            t = rest;
            let idx = table[4];
            // Della tabella 0 ce n'è una per montaggio; la 3 è l'elenco dei paesi, che qui non serve.
            if idx > 2 || seen >> idx & 1 != 0 || idx == 0 && table[7] & 1 != variant {
                continue;
            }
            seen |= 1 << idx;
            let mut r = &table[16..];
            while r.len() > 16 {
                let n = 6 + u16::from_le_bytes([r[4], r[5]]) as usize;
                let Some(rule) = r.get(..n) else { break };
                if rule[..2] == country {
                    each(idx, [rule[2], rule[3]], &rule[6..]);
                }
                r = &r[n..];
            }
        }
    }
}
