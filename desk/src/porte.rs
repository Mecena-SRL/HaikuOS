//! Da dove esce il suono del computer e da dove entra: Impostazioni › Suono. Le porte sono del motore (`haudio`, nel
//! kernel), che da solo usa la migliore fra quelle collegate; qui la persona ne può volere una, e la scelta resta anche
//! se quella va e viene. Il file `/Library/Sound` è del computer, come ciò che ci è attaccato.
use alloc::{format, string::String, vec::Vec};
#[cfg(not(test))]
use core::ptr::addr_of_mut;

use crate::icons::Sym;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cosa {
    Altoparlanti,
    Cuffie,
    Microfono,
    Linea,
    Usb,
    Bluetooth,
    Hdmi,
    Digitale,
    Altro,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Porta {
    pub scheda: String,
    pub numero: u8,
    pub cosa: Cosa,
    pub ingresso: bool,
    pub collegata: bool,
    /// È quella dove il suono va (o da dove viene) adesso.
    pub usata: bool,
}

impl Porta {
    /// Il nome da mostrare, e se è un nome proprio.
    pub fn nome(&self) -> (&str, bool) {
        match self.cosa {
            Cosa::Altoparlanti => ("Altoparlanti", false),
            Cosa::Cuffie => ("Cuffie", false),
            Cosa::Microfono => ("Microfono", false),
            Cosa::Linea => (if self.ingresso { "Ingresso di linea" } else { "Uscita di linea" }, false),
            Cosa::Hdmi => ("Schermo", false),
            Cosa::Digitale => ("Uscita digitale", false),
            Cosa::Usb | Cosa::Bluetooth | Cosa::Altro => (&self.scheda, true),
        }
    }

    pub fn nota(&self) -> &str {
        match self.cosa {
            Cosa::Usb => "USB",
            Cosa::Bluetooth if self.ingresso => "Bluetooth. Mentre ascolta, la musica in cuffia si sente come al telefono",
            Cosa::Bluetooth => "Bluetooth",
            Cosa::Altro => "",
            _ => &self.scheda,
        }
    }

    pub fn segno(&self) -> Sym {
        match self.cosa {
            Cosa::Bluetooth => Sym::Bluetooth,
            Cosa::Hdmi => Sym::Display,
            _ if self.ingresso => Sym::Voce,
            _ => Sym::Volume,
        }
    }

    fn chiave(&self) -> Scelta {
        (self.scheda.clone(), self.numero)
    }
}

const COSE: [Cosa; 9] = [
    Cosa::Altoparlanti,
    Cosa::Cuffie,
    Cosa::Microfono,
    Cosa::Linea,
    Cosa::Usb,
    Cosa::Bluetooth,
    Cosa::Hdmi,
    Cosa::Digitale,
    Cosa::Altro,
];

/// Le porte come testo, per passare dal kernel alla scrivania fuori (`da_testo` le rilegge).
pub fn in_testo(v: &[Porta]) -> String {
    let flag = |p: &Porta| p.ingresso as u8 | (p.collegata as u8) << 1 | (p.usata as u8) << 2;
    v.iter().map(|p| format!("{}\t{}\t{}\t{}\n", p.numero, p.cosa as u8, flag(p), p.scheda)).collect()
}

pub fn da_testo(t: &str) -> Vec<Porta> {
    let riga = |r: &str| {
        let mut c = r.splitn(4, '\t');
        let (numero, cosa, f): (u8, usize, u8) = (c.next()?.parse().ok()?, c.next()?.parse().ok()?, c.next()?.parse().ok()?);
        Some(Porta { scheda: c.next()?.into(), numero, cosa: *COSE.get(cosa)?, ingresso: f & 1 != 0, collegata: f & 2 != 0, usata: f & 4 != 0 })
    };
    t.lines().filter_map(riga).collect()
}

/// Una porta voluta: scheda e numero.
pub type Scelta = (String, u8);

/// Il motore del kernel.
pub struct Motore {
    pub porte: fn() -> Vec<Porta>,
    /// Per ciò che entra (vero) o esce; `None` lascia fare al motore.
    pub scegli: fn(bool, Option<&Scelta>),
}

struct Store {
    motore: Option<&'static Motore>,
    /// Uscita e ingresso.
    scelte: [Option<Scelta>; 2],
    dirty: bool,
}

impl Store {
    const fn new() -> Store {
        Store { motore: None, scelte: [None, None], dirty: false }
    }
}

#[cfg(not(test))]
fn store() -> &'static mut Store {
    static mut STORE: Store = Store::new();
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Le prove girano su più thread: a ognuna il suo.
#[cfg(test)]
fn store() -> &'static mut Store {
    std::thread_local!(static S: *mut Store = Box::into_raw(Box::new(Store::new())));
    // SAFETY: il puntatore è di questo thread e non si libera mai.
    unsafe { &mut *S.with(|s| *s) }
}

pub fn set(m: &'static Motore) {
    store().motore = Some(m);
}

/// Quelle da mostrare: collegate, o volute.
pub fn porte() -> Vec<Porta> {
    let mut v = store().motore.map(|m| (m.porte)()).unwrap_or_default();
    v.retain(|p| p.collegata || scelta(p));
    v
}

/// La persona vuole proprio questa.
pub fn scelta(p: &Porta) -> bool {
    voluta(p.ingresso).is_some_and(|(s, n)| *s == p.scheda && *n == p.numero)
}

pub fn voluta(ingresso: bool) -> Option<&'static Scelta> {
    store().scelte[ingresso as usize].as_ref()
}

/// `None`: torna a fare il motore.
pub fn scegli(ingresso: bool, p: Option<&Porta>) {
    let s = store();
    s.scelte[ingresso as usize] = p.map(Porta::chiave);
    s.dirty = true;
    ridici();
}

/// Il motore è nuovo, o la scelta: gliela si dice.
pub fn ridici() {
    let s = store();
    if let Some(m) = s.motore {
        [false, true].into_iter().for_each(|i| (m.scegli)(i, s.scelte[i as usize].as_ref()));
    }
}

/// Il file: `haikusuono1`, poi una riga per scelta: `0` uscita o `1` ingresso, numero della porta, scheda.
pub fn load(file: &str) {
    let mut righe = file.lines();
    if righe.next() != Some("haikusuono1") {
        return;
    }
    let s = store();
    (s.scelte, s.dirty) = ([None, None], false);
    for l in righe {
        let mut t = l.splitn(3, '\t');
        if let (Some(i @ ("0" | "1")), Some(Ok(n)), Some(nome)) = (t.next(), t.next().map(str::parse), t.next()) {
            s.scelte[(i == "1") as usize] = Some((nome.into(), n));
        }
    }
    ridici();
}

/// Da salvare, se è cambiato dall'ultima chiamata.
pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| {
        let righe = s.scelte.iter().enumerate().filter_map(|(i, p)| p.as_ref().map(|(nome, n)| format!("{i}\t{n}\t{}\n", nome.replace(['\n', '\r'], " "))));
        ["haikusuono1\n".into()].into_iter().chain(righe).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    std::thread_local!(static DETTE: RefCell<[Option<Scelta>; 2]> = const { RefCell::new([None, None]) });

    #[test]
    fn scelta_e_file() {
        static MOTORE: Motore = Motore {
            porte: || {
                let p = |scheda: &str, numero, cosa, ingresso, collegata| Porta { scheda: scheda.into(), numero, cosa, ingresso, collegata, usata: false };
                vec![p("HDA", 0, Cosa::Altoparlanti, false, true), p("HDA", 1, Cosa::Cuffie, false, false), p("Sony", 0, Cosa::Bluetooth, false, true), p("Sony", 1, Cosa::Bluetooth, true, true)]
            },
            scegli: |i, p| DETTE.with_borrow_mut(|d| d[i as usize] = p.cloned()),
        };
        let dette = || DETTE.with_borrow(|d| d.clone());
        assert!(porte().is_empty());
        set(&MOTORE);
        // Le cuffie col filo non sono attaccate: non si vedono.
        let v = porte();
        assert_eq!(v.iter().map(|p| p.nome().0).collect::<Vec<_>>(), ["Altoparlanti", "Sony", "Sony"]);
        scegli(true, Some(&v[2]));
        scegli(false, Some(&v[1]));
        assert_eq!(dette(), [Some(("Sony".into(), 0)), Some(("Sony".into(), 1))]);
        assert_eq!((scelta(&v[0]), scelta(&v[1])), (false, true));
        let f = take_change().unwrap();
        assert_eq!((f.as_str(), take_change()), ("haikusuono1\n0\t0\tSony\n1\t1\tSony\n", None));
        scegli(false, None);
        assert_eq!((dette()[0].clone(), take_change().unwrap().as_str()), (None, "haikusuono1\n1\t1\tSony\n"));
        // Voluta ma staccata: si vede lo stesso. Le righe rovinate si saltano.
        load("haikusuono1\n0\t1\tHDA\n1\tx\tboh\n7\t0\tboh\n");
        assert_eq!((dette(), porte().len(), take_change()), ([Some(("HDA".into(), 1)), None], 4, None));
        load("boh");
        assert!(voluta(false).is_some());
    }
}
