//! La rubrica di sistema, una per persona: un testo vCard (`Contacts.vcf` in `Library`, nella casa
//! cifrata se c'è un utente). La scrive Contatti, le altre app la leggono col permesso
//! (docs/contatti.md). Il kernel la carica e la salva quando cambia, come la rete Wi-Fi.
use crate::paint::Bitmap;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;

/// Oltre, non è più una rubrica: quanto una di 2000 persone piene, senza foto.
const MAX: usize = 2 << 20;

#[derive(Default)]
struct Store {
    text: String,
    /// Scrittura a pezzi in corso.
    new: Vec<u8>,
    dirty: bool,
    /// Foto per nome, quadrate di `LATO`: il sistema le mette nei ritratti di ogni app.
    foto: Vec<(String, Bitmap)>,
    foto_dirty: bool,
}

const LATO: i32 = 96;
const MAX_FOTO: usize = 500;

#[cfg(not(test))]
fn store() -> &'static mut Store {
    static mut STORE: Store = Store { text: String::new(), new: Vec::new(), dirty: false, foto: Vec::new(), foto_dirty: false };
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Le prove girano su più thread: a ognuna la sua.
#[cfg(test)]
fn store() -> &'static mut Store {
    std::thread_local!(static S: *mut Store = Box::into_raw(Box::default()));
    // SAFETY: il puntatore è di questo thread e non si libera mai.
    unsafe { &mut *S.with(|s| *s) }
}

/// Dal disco (o vuota, al cambio di persona).
pub fn load(text: &str) {
    let s = store();
    (s.text, s.new, s.dirty) = (text.into(), Vec::new(), false);
}

pub fn file() -> String {
    store().text.clone()
}

pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.text.clone())
}

/// Tutta la rubrica nuova in una volta.
pub fn put(text: String) {
    let s = store();
    if s.text != text {
        (s.text, s.dirty) = (text, true);
    }
}

/// Fino a `n` byte da `off`.
pub fn read(off: usize, n: usize) -> Vec<u8> {
    let t = store().text.as_bytes();
    let off = off.min(t.len());
    t[off..t.len().min(off + n)].to_vec()
}

/// Un pezzo che comincia a `off`; vuoto = finito, la rubrica nuova vale da qui.
pub fn write(off: usize, piece: &[u8]) -> bool {
    let s = store();
    if off > s.new.len() || off + piece.len() > MAX {
        return false;
    }
    if piece.is_empty() {
        s.new.truncate(off);
        let Ok(t) = String::from_utf8(core::mem::take(&mut s.new)) else { return false };
        put(t);
    } else {
        s.new.truncate(off);
        s.new.extend_from_slice(piece);
    }
    true
}

pub fn foto(nome: &str) -> Option<&'static Bitmap> {
    store().foto.iter().find(|f| f.0 == nome).map(|f| &f.1)
}

/// La foto di `nome` da un file immagine (tagliata al centro); byte vuoti = via.
pub fn metti_foto(nome: &str, data: &[u8]) -> bool {
    let s = store();
    let quadro = if data.is_empty() {
        None
    } else {
        let Ok((b, _)) = crate::importa::apri(data) else { return false };
        let l = b.w.min(b.h);
        let (x, y) = ((b.w - l) / 2, (b.h - l) / 2);
        let px: Vec<u32> = (y..y + l).flat_map(|r| b.px[(r * b.w + x) as usize..(r * b.w + x + l) as usize].iter().copied()).collect();
        Some(Bitmap { w: l, h: l, px: px.into() }.downscale(LATO, LATO))
    };
    s.foto.retain(|f| f.0 != nome);
    if let Some(q) = quadro.filter(|_| s.foto.len() < MAX_FOTO && !nome.contains(['\t', '\n'])) {
        s.foto.push((nome.into(), q));
    }
    s.foto_dirty = true;
    true
}

/// La persona ha cambiato nome: la foto la segue.
pub fn rinomina_foto(da: &str, a: &str) {
    let s = store();
    if let Some(f) = s.foto.iter_mut().find(|f| f.0 == da) {
        (f.0, s.foto_dirty) = (a.into(), true);
    }
}

/// Su disco (`Contacts.photos`): una riga «nome<TAB>pixel in base64» per persona.
pub fn foto_file() -> String {
    store().foto.iter().map(|(n, b)| {
        let mut z = Vec::new();
        crate::rcache::encode(&b.px, b.w as usize, &mut z);
        alloc::format!("{n}\t{}\n", haiku_posta::mime::b64(&z))
    }).collect()
}

pub fn foto_load(t: &str) {
    let s = store();
    s.foto_dirty = false;
    s.foto = t.lines().filter_map(|l| {
        let (n, d) = l.split_once('\t')?;
        let (px, _) = crate::rcache::decode(&haiku_posta::mime::unb64(d.as_bytes()), LATO as usize, LATO as usize)?;
        Some((n.into(), Bitmap { w: LATO, h: LATO, px: px.into() }))
    }).collect();
}

pub fn foto_change() -> Option<String> {
    core::mem::take(&mut store().foto_dirty).then(foto_file)
}

#[cfg(test)]
mod test {
    #[test]
    fn a_pezzi() {
        super::load("vecchia");
        assert!(super::write(0, b"nuo") && super::write(3, b"va"));
        assert_eq!(super::file(), "vecchia"); // finché non si chiude, vale quella di prima
        assert!(super::write(5, b""));
        assert_eq!((super::take_change().as_deref(), super::read(2, 4096)), (Some("nuova"), b"ova".to_vec()));
        assert!(!super::write(9, b"x"));
    }

    #[test]
    fn foto_tagliata_salvata_e_ripresa() {
        let px: alloc::vec::Vec<u32> = (0..200 * 100).map(|i| 0xFF00_0000 | (i % 251) as u32).collect();
        let jpeg = prisma::image::encode(&prisma::Image { w: 200, h: 100, px }, prisma::image::Format::Jpeg, 90).unwrap();
        assert!(super::metti_foto("Ada", &jpeg) && !super::metti_foto("Bo", b"non un'immagine"));
        let t = super::foto_change().unwrap();
        super::foto_load(&t);
        let f = super::foto("Ada").unwrap();
        assert_eq!((f.w, f.h), (96, 96));
        super::rinomina_foto("Ada", "Ada Due");
        assert!(super::foto("Ada Due").is_some() && super::metti_foto("Ada Due", b"") && super::foto("Ada Due").is_none());
    }
}
