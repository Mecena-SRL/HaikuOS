//! Foto che restano sul disco di casa (docs/foto.md §7): in memoria solo la miniatura in JPEG, i pixel veri si
//! leggono quando servono grandi. Il file delle miniature (nella casa cifrata) fa riaprire senza rileggere le foto.
use crate::fs::{Fs, Id, Kind};
use crate::importa::{self, PhotoMeta};
use crate::paint::Bitmap;
use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::vec::Vec;
use prisma::image::{self, jpeg};

/// `cap` di una foto rimasta sul disco.
pub const IN_CASA: u32 = u32::MAX;
/// Lato lungo della miniatura; fino a `SOGLIA` si disegna quella, oltre si legge la foto.
const MINI: i32 = 320;
const SOGLIA: i32 = 400;

/// I pixel della foto `id` (con quel `cap`) per un disegno di lato lungo `lato`.
pub fn pixel(fs: &Fs, id: Id, cap: u32, lato: i32) -> Option<Cow<'_, Bitmap>> {
    if cap != IN_CASA {
        return fs.captures.get((cap as usize).wrapping_sub(1)).map(Cow::Borrowed);
    }
    let grande = (lato > SOGLIA).then(|| fs.dal_disco(id)?.ok()).flatten().and_then(|d| importa::apri(&d).ok());
    let b = match grande {
        Some((b, _)) => importa::entro(b, importa::MAX_SIDE),
        None => importa::bitmap(image::decode(fs.mini.get(&id)?).ok()?),
    };
    Some(Cow::Owned(b))
}

/// Aggiunge in `dir` una foto di casa vista per la prima volta, dall'inizio del file (`testa`: grandezza ed EXIF).
/// La miniatura si fa dopo, una per volta (`miniatura`).
pub fn nuova(fs: &mut Fs, dir: Id, name: &str, testa: &[u8], handle: u64, size: u64) -> bool {
    let Some(i) = prisma::probe::probe(testa).filter(|i| i.kind == prisma::probe::Kind::Image) else { return false };
    if i.w.saturating_mul(i.h) > importa::MAX_PIXELS {
        return false;
    }
    let ex = jpeg::exif(testa);
    let (w, h) = if ex.as_ref().is_some_and(|e| matches!(e.orientation, 6 | 8)) { (i.h, i.w) } else { (i.w, i.h) };
    let id = metti(fs, dir, name, (w, h), ex.map(importa::meta_di).unwrap_or_default(), handle, size);
    fs.da_ridurre.push(id);
    true
}

/// Come `nuova`, da quanto salvato l'altra volta: non si legge la foto.
pub fn salvata(fs: &mut Fs, dir: Id, name: &str, voce: &[u8], handle: u64, size: u64) -> bool {
    let Some((wh, m, mini)) = leggi(voce) else { return false };
    let id = metti(fs, dir, name, wh, m, handle, size);
    fs.mini.insert(id, mini.into());
    true
}

fn metti(fs: &mut Fs, dir: Id, name: &str, (w, h): (u32, u32), m: PhotoMeta, handle: u64, size: u64) -> Id {
    let kind = Kind::Image { scene: crate::art::Scene::Mountains, seed: 0, w, h, cap: IN_CASA };
    let id = fs.add(dir, name, kind, size, 0);
    fs.casa(id, handle);
    fs.meta.insert(id, m);
    id
}

/// La miniatura di una foto nuova: il suo numero sul disco e la voce da salvare.
pub fn miniatura(fs: &mut Fs) -> Option<(u64, Vec<u8>)> {
    let id = fs.da_ridurre.pop()?;
    let Kind::Image { w, h, .. } = fs.get(id)?.kind else { return None };
    let (b, _) = importa::apri(&fs.dal_disco(id)?.ok()?).ok()?;
    let b = importa::entro(b, MINI);
    let mini = image::encode(&prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.into_vec() }, image::Format::Jpeg, 75).ok()?;
    let voce = scrivi((w, h), fs.meta.get(&id)?, &mini);
    fs.mini.insert(id, mini);
    Some((fs.numero(id)?, voce))
}

/// Una riga di testo coi dati dello scatto (campi separati da tabulazioni, vuoti se mancano) e poi il JPEG.
fn scrivi((w, h): (u32, u32), m: &PhotoMeta, mini: &[u8]) -> Vec<u8> {
    let due = |v: Option<(u32, u32)>| v.map(|(a, b)| format!("{a} {b}")).unwrap_or_default();
    let pulito = |s: &str| s.replace(['\t', '\n'], " ");
    let shot = m.shot.map(|(y, mo, d, h, mi)| format!("{y} {mo} {d} {h} {mi}")).unwrap_or_default();
    let mut out = format!(
        "{w} {h}\t{}\t{}\t{shot}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        pulito(&m.make),
        pulito(&m.model),
        due(m.exposure),
        due(m.fnumber),
        due(m.focal),
        m.iso.map(|v| format!("{v}")).unwrap_or_default(),
        m.gps.map(|(a, b)| format!("{a} {b}")).unwrap_or_default(),
        m.alt.map(|v| format!("{v}")).unwrap_or_default(),
    )
    .into_bytes();
    out.extend_from_slice(mini);
    out
}

fn numeri<T: core::str::FromStr + Copy + Default, const N: usize>(s: &str) -> Option<[T; N]> {
    let mut v = [T::default(); N];
    let mut it = s.split(' ');
    for x in &mut v {
        *x = it.next()?.parse().ok()?;
    }
    Some(v)
}

fn leggi(voce: &[u8]) -> Option<((u32, u32), PhotoMeta, &[u8])> {
    let n = voce.iter().position(|&c| c == b'\n')?;
    let f: Vec<&str> = core::str::from_utf8(&voce[..n]).ok()?.split('\t').collect();
    let [wh, make, model, shot, exp, fnum, focal, iso, gps, alt] = f[..] else { return None };
    let [w, h] = numeri::<u32, 2>(wh)?;
    let due = |s| numeri::<u32, 2>(s).map(|[a, b]| (a, b));
    let m = PhotoMeta {
        make: make.into(),
        model: model.into(),
        shot: numeri::<u32, 5>(shot).map(|[y, mo, d, h, mi]| (y, mo, d, h, mi)),
        exposure: due(exp),
        fnumber: due(fnum),
        focal: due(focal),
        iso: iso.parse().ok(),
        gps: numeri::<i32, 2>(gps).map(|[a, b]| (a, b)),
        alt: alt.parse().ok(),
        faces: None,
    };
    Some(((w, h), m, &voce[n + 1..]))
}

/// Il file delle miniature è una fila di voci aggiunte in fondo: [u32 lunghezza nome][nome][u32 lunghezza][voce].
pub fn accoda(out: &mut Vec<u8>, nome: &str, voce: &[u8]) {
    for p in [nome.as_bytes(), voce] {
        out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        out.extend_from_slice(p);
    }
}

/// Le voci per nome (l'ultima vince); una coda scritta a metà si ignora.
pub fn indice(mut d: &[u8]) -> BTreeMap<&[u8], &[u8]> {
    fn pezzo<'a>(d: &mut &'a [u8]) -> Option<&'a [u8]> {
        let n = u32::from_le_bytes(d.get(..4)?.try_into().ok()?) as usize;
        let p = d.get(4..4usize.checked_add(n)?)?;
        *d = &d[4 + n..];
        Some(p)
    }
    let mut m = BTreeMap::new();
    while let (Some(k), Some(v)) = (pezzo(&mut d), pezzo(&mut d)) {
        m.insert(k, v);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riapre_senza_rileggere() {
        let mut fs = Fs::new();
        fs.fetch = Some(|_| {
            let px = alloc::vec![0xFF33_6699u32; 1200 * 800];
            image::encode(&prisma::Image { w: 1200, h: 800, px }, image::Format::Jpeg, 80).map_err(|_| "no")
        });
        let testa = fs.fetch.unwrap()(0).unwrap();
        let dir = fs.pictures;
        assert!(nuova(&mut fs, dir, "a.jpg", &testa, 1, 9));
        let (h, voce) = miniatura(&mut fs).unwrap();
        assert!(h == 1 && voce.len() < 20_000);
        let mut file = Vec::new();
        accoda(&mut file, "9 a.jpg", &voce);
        file.extend_from_slice(&[5, 0, 0, 0, 1]);
        let mut fs2 = Fs::new();
        let dir = fs2.pictures;
        assert!(salvata(&mut fs2, dir, "a.jpg", indice(&file)[&b"9 a.jpg"[..]], 2, 9));
        let id = fs2.lookup(dir, "a.jpg").unwrap();
        assert_eq!(pixel(&fs2, id, IN_CASA, 200).unwrap().w, 320);
        // Grande e senza disco: resta la miniatura.
        assert_eq!(pixel(&fs2, id, IN_CASA, 900).unwrap().w, 320);
        fs2.fetch = fs.fetch;
        assert_eq!(pixel(&fs2, id, IN_CASA, 900).unwrap().w, 1200);
    }
}
