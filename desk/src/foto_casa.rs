//! Foto che restano sul disco di casa (docs/foto.md §7): in memoria solo la miniatura in JPEG, i pixel veri si
//! leggono quando servono grandi. Il file delle miniature (nella casa cifrata) fa riaprire senza rileggere le foto:
//! di quelle salvate in memoria sta solo il posto, e il JPEG si legge quando la miniatura si disegna.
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

/// Dove sta la miniatura di una foto: appena fatta in memoria, poi nel file (posizione e lunghezza).
pub enum Mini {
    Qui(Vec<u8>),
    La(u64, u32),
}

fn jpeg_mini(fs: &Fs, id: Id) -> Option<Cow<'_, [u8]>> {
    match fs.mini.get(&id)? {
        Mini::Qui(v) => Some(Cow::Borrowed(v)),
        &Mini::La(at, n) => fs.mini_leggi?(at, n).map(Cow::Owned),
    }
}

/// I pixel della foto `id` (con quel `cap`) per un disegno di lato lungo `lato`.
pub fn pixel(fs: &Fs, id: Id, cap: u32, lato: i32) -> Option<Cow<'_, Bitmap>> {
    if cap != IN_CASA {
        return fs.captures.get((cap as usize).wrapping_sub(1)).map(Cow::Borrowed);
    }
    let grande = (lato > SOGLIA).then(|| fs.dal_disco(id)?.ok()).flatten().and_then(|d| importa::apri(&d).ok());
    let b = match grande {
        Some((b, _)) => importa::entro(b, importa::MAX_SIDE),
        None => importa::bitmap(image::decode(&jpeg_mini(fs, id)?).ok()?),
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

/// Come `nuova`, da quanto salvato l'altra volta (la `riga` dei dati e il posto del JPEG): non si legge la foto.
pub fn salvata(fs: &mut Fs, dir: Id, name: &str, riga: &[u8], (at, n): (u64, u32), handle: u64, size: u64) -> bool {
    let Some((wh, m)) = leggi(riga) else { return false };
    let id = metti(fs, dir, name, wh, m, handle, size);
    fs.mini.insert(id, Mini::La(at, n));
    true
}

fn metti(fs: &mut Fs, dir: Id, name: &str, (w, h): (u32, u32), m: PhotoMeta, handle: u64, size: u64) -> Id {
    let kind = Kind::Image { scene: crate::art::Scene::Mountains, seed: 0, w, h, cap: IN_CASA };
    let id = fs.add(dir, name, kind, size, 0);
    fs.casa(id, handle);
    fs.meta.insert(id, m);
    id
}

/// La miniatura di una foto nuova: la foto, il suo numero sul disco, la riga dei dati e il JPEG, da salvare.
pub fn miniatura(fs: &mut Fs) -> Option<(Id, u64, Vec<u8>, Vec<u8>)> {
    let id = fs.da_ridurre.pop()?;
    let Kind::Image { w, h, .. } = fs.get(id)?.kind else { return None };
    let (b, _) = importa::apri(&fs.dal_disco(id)?.ok()?).ok()?;
    let b = importa::entro(b, MINI);
    let mini = image::encode(&prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.into_vec() }, image::Format::Jpeg, 75).ok()?;
    let riga = scrivi((w, h), fs.meta.get(&id)?);
    fs.mini.insert(id, Mini::Qui(mini.clone()));
    Some((id, fs.numero(id)?, riga, mini))
}

/// La miniatura di `id` è nel file: la copia in memoria non serve più.
pub fn scritta(fs: &mut Fs, id: Id, at: u64, n: u32) {
    if let Some(m) = fs.mini.get_mut(&id).filter(|_| fs.mini_leggi.is_some()) {
        *m = Mini::La(at, n);
    }
}

/// Una riga di testo coi dati dello scatto, campi separati da tabulazioni, vuoti se mancano.
fn scrivi((w, h): (u32, u32), m: &PhotoMeta) -> Vec<u8> {
    let due = |v: Option<(u32, u32)>| v.map(|(a, b)| format!("{a} {b}")).unwrap_or_default();
    let pulito = |s: &str| s.replace(['\t', '\n'], " ");
    let shot = m.shot.map(|(y, mo, d, h, mi)| format!("{y} {mo} {d} {h} {mi}")).unwrap_or_default();
    format!(
        "{w} {h}\t{}\t{}\t{shot}\t{}\t{}\t{}\t{}\t{}\t{}",
        pulito(&m.make),
        pulito(&m.model),
        due(m.exposure),
        due(m.fnumber),
        due(m.focal),
        m.iso.map(|v| format!("{v}")).unwrap_or_default(),
        m.gps.map(|(a, b)| format!("{a} {b}")).unwrap_or_default(),
        m.alt.map(|v| format!("{v}")).unwrap_or_default(),
    )
    .into_bytes()
}

fn numeri<T: core::str::FromStr + Copy + Default, const N: usize>(s: &str) -> Option<[T; N]> {
    let mut v = [T::default(); N];
    let mut it = s.split(' ');
    for x in &mut v {
        *x = it.next()?.parse().ok()?;
    }
    Some(v)
}

fn leggi(riga: &[u8]) -> Option<((u32, u32), PhotoMeta)> {
    let f: Vec<&str> = core::str::from_utf8(riga).ok()?.split('\t').collect();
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
    Some(((w, h), m))
}

/// Le miniature stanno in due file: i JPEG in fila, e un indice piccolo che all'accesso si legge tutto. L'indice è una
/// fila di voci aggiunte in fondo: [u32 lunghezza nome][nome][u32 lunghezza][voce], con voce = riga, a capo, «posto lunghezza».
pub fn accoda(out: &mut Vec<u8>, nome: &str, riga: &[u8], (at, n): (u64, u32)) {
    let mut voce = riga.to_vec();
    voce.extend_from_slice(format!("\n{at} {n}").as_bytes());
    self::voce(out, nome, &voce);
}

/// In fondo a `out` una voce [u32 lunghezza nome][nome][u32 lunghezza][dati]: l'indice e le impronte dei volti.
pub fn voce(out: &mut Vec<u8>, nome: &str, dati: &[u8]) {
    for p in [nome.as_bytes(), dati] {
        out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        out.extend_from_slice(p);
    }
}

/// Le voci per nome (l'ultima vince). Una coda scritta a metà si ignora.
pub fn voci(mut d: &[u8]) -> BTreeMap<&[u8], &[u8]> {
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

/// Le voci dell'indice per nome (l'ultima vince): riga e posto del JPEG. Una coda scritta a metà si ignora.
pub fn indice(d: &[u8]) -> BTreeMap<&[u8], (&[u8], (u64, u32))> {
    let posto = |v: &'_ [u8]| -> Option<(u64, u32)> {
        let (at, n) = core::str::from_utf8(v).ok()?.split_once(' ')?;
        Some((at.parse().ok()?, n.parse().ok()?))
    };
    voci(d)
        .into_iter()
        .filter_map(|(k, v)| {
            let c = v.iter().position(|&c| c == b'\n')?;
            Some((k, (&v[..c], posto(&v[c + 1..])?)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riapre_senza_rileggere() {
        static FILE: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
        let mut fs = Fs::new();
        fs.fetch = Some(|_| {
            let px = alloc::vec![0xFF33_6699u32; 1200 * 800];
            image::encode(&prisma::Image { w: 1200, h: 800, px }, image::Format::Jpeg, 80).map_err(|_| "no")
        });
        let testa = fs.fetch.unwrap()(0).unwrap();
        let dir = fs.pictures;
        assert!(nuova(&mut fs, dir, "a.jpg", &testa, 1, 9));
        let (_, h, riga, mini) = miniatura(&mut fs).unwrap();
        assert!(h == 1 && mini.len() < 20_000);
        *FILE.lock().unwrap() = mini.clone();
        let mut ix = Vec::new();
        accoda(&mut ix, "9 a.jpg", &riga, (0, mini.len() as u32));
        ix.extend_from_slice(&[5, 0, 0, 0, 1]);
        let mut fs2 = Fs::new();
        fs2.mini_leggi = Some(|at, n| FILE.lock().unwrap().get(at as usize..at as usize + n as usize).map(Vec::from));
        let dir = fs2.pictures;
        let (riga, posto) = indice(&ix)[&b"9 a.jpg"[..]];
        assert!(salvata(&mut fs2, dir, "a.jpg", riga, posto, 2, 9));
        let id = fs2.lookup(dir, "a.jpg").unwrap();
        assert_eq!(pixel(&fs2, id, IN_CASA, 200).unwrap().w, 320);
        // Grande e senza disco: resta la miniatura.
        assert_eq!(pixel(&fs2, id, IN_CASA, 900).unwrap().w, 320);
        fs2.fetch = fs.fetch;
        assert_eq!(pixel(&fs2, id, IN_CASA, 900).unwrap().w, 1200);
    }
}
