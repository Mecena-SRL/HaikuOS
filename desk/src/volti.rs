//! Le persone di Foto, tutto sul dispositivo (docs/foto.md §7): spento finché la persona non lo accende. Una foto per
//! giro: i volti si trovano con `prisma::face`, l'impronta la fa `haiku_ia::volti` col modello letto dal disco.
use crate::fs::{Fs, Id, Kind};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use haiku_ia::volti::{Volti, LUNGA, STESSA};

/// Impronta a 8 bit: basta al confronto e sta in 128 byte.
type Impronta = [i8; LUNGA];
/// Persone che Foto distingue: le più presenti, con almeno due foto (un bit ciascuna).
const PERSONE: usize = 16;

#[derive(Default)]
pub struct Persone {
    pub acceso: bool,
    /// Acceso o spento dall'ultima volta che il kernel l'ha salvato.
    pub cambiato: bool,
    /// Legge il file del modello (lo dà il kernel).
    pub modello: Option<fn() -> Option<Vec<u8>>>,
    motore: Option<Volti>,
    /// Foto ancora da guardare.
    pub da_fare: Vec<Id>,
    impronte: BTreeMap<Id, Vec<Impronta>>,
    /// Le persone di ogni foto, da rifare quando arrivano impronte nuove.
    maschere: BTreeMap<Id, u16>,
    vecchie: bool,
}

/// Accende (vero) o spegne. Spegnendo, impronte e persone si cancellano. Falso se il modello non c'è.
pub fn accendi(fs: &mut Fs, si: bool) -> bool {
    let p = &mut fs.persone;
    if si && p.motore.is_none() {
        p.motore = p.modello.and_then(|f| f()).and_then(|b| Volti::new(&b));
        if p.motore.is_none() {
            return false;
        }
    }
    (p.acceso, p.cambiato) = (si, true);
    p.impronte.clear();
    p.maschere.clear();
    p.da_fare.clear();
    if si {
        let foto = fs.all_of(fs.pictures, |k| matches!(k, Kind::Image { cap: 1.., .. }));
        fs.persone.da_fare = foto;
    }
    true
}

/// Le impronte di una foto salvate l'altra volta (poi `gia_viste`).
pub fn salvate(fs: &mut Fs, id: Id, dati: &[u8]) {
    let v = dati.chunks_exact(LUNGA).map(|c| core::array::from_fn(|i| c[i] as i8)).collect();
    fs.persone.impronte.insert(id, v);
    fs.persone.vecchie = true;
}

/// Toglie dalla coda le foto che hanno già le impronte.
pub fn gia_viste(fs: &mut Fs) {
    let p = &mut fs.persone;
    p.da_fare.retain(|id| !p.impronte.contains_key(id));
}

/// Guarda una foto: torna la foto e le sue impronte da salvare (anche nessuna, per non riguardarla).
pub fn passo(fs: &mut Fs) -> Option<(Id, Vec<u8>)> {
    let id = fs.persone.da_fare.pop()?;
    let Kind::Image { cap, .. } = fs.get(id)?.kind else { return None };
    let b = crate::importa::entro(crate::foto_casa::pixel(fs, id, cap, 1280)?.into_owned(), 640);
    let img = prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.into_vec() };
    let volti = prisma::face::detect(&img, 3);
    let motore = fs.persone.motore.as_ref()?;
    let v: Vec<Impronta> = volti.iter().filter_map(|f| motore.impronta(&img.px, img.w as usize, f.x, f.y, f.size)).map(|e| e.map(|x| (x * 127.0) as i8)).collect();
    let mille = |v: u32| (v as u64 * 1000 / img.w as u64) as u16;
    if let Some(m) = fs.meta.get_mut(&id) {
        m.faces = Some(volti.iter().map(|f| (mille(f.x), mille(f.y), mille(f.size))).collect());
    }
    let dati = v.iter().flatten().map(|&x| x as u8).collect();
    fs.persone.impronte.insert(id, v);
    fs.persone.vecchie = true;
    Some((id, dati))
}

/// I bit delle persone in ogni foto. Ogni volto va col gruppo che gli somiglia di più, se abbastanza, o ne apre uno.
fn raggruppa(impronte: &BTreeMap<Id, Vec<Impronta>>) -> BTreeMap<Id, u16> {
    let mut gruppi: Vec<([f32; LUNGA], BTreeSet<Id>)> = Vec::new();
    for (&id, v) in impronte {
        for e in v {
            let e: [f32; LUNGA] = e.map(|x| x as f32 / 127.0);
            // Il coseno col centro (la somma dei volti del gruppo, non di lunghezza 1).
            let simile = |c: &[f32; LUNGA]| {
                let (s, n) = c.iter().zip(&e).fold((0.0, 0.0), |(s, n), (a, b)| (s + a * b, n + a * a));
                s / libm::sqrtf(n)
            };
            let scelto = gruppi.iter().enumerate().map(|(k, g)| (k, simile(&g.0))).max_by(|a, b| a.1.total_cmp(&b.1)).filter(|g| g.1 >= STESSA);
            match scelto {
                Some((k, _)) => {
                    gruppi[k].0.iter_mut().zip(&e).for_each(|(c, x)| *c += x);
                    gruppi[k].1.insert(id);
                }
                None => gruppi.push((e, BTreeSet::from([id]))),
            }
        }
    }
    gruppi.retain(|g| g.1.len() >= 2);
    gruppi.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    let mut m = BTreeMap::new();
    for (k, g) in gruppi.iter().take(PERSONE).enumerate() {
        for &id in &g.1 {
            *m.entry(id).or_insert(0) |= 1 << k;
        }
    }
    m
}

/// Le persone nella foto `id` (bit k = persona k).
pub fn di(fs: &mut Fs, id: Id) -> u16 {
    let p = &mut fs.persone;
    if core::mem::take(&mut p.vecchie) {
        p.maschere = raggruppa(&p.impronte);
    }
    p.maschere.get(&id).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stesse_facce_stessa_persona() {
        let uno = |k: usize| -> Impronta { core::array::from_fn(|i| if i == k { 127 } else { 0 }) };
        let m = raggruppa(&BTreeMap::from([(1, alloc::vec![uno(0)]), (2, alloc::vec![uno(0), uno(1)]), (3, alloc::vec![uno(1)]), (4, alloc::vec![uno(1)]), (5, alloc::vec![uno(2)])]));
        // La persona presente in più foto è la prima; chi c'è in una sola non conta.
        assert_eq!(m, BTreeMap::from([(1, 2), (2, 3), (3, 1), (4, 1)]));
    }
}
