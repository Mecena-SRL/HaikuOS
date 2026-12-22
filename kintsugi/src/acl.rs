//! Regole di accesso (ACL) su file e cartelle: chi può fare cosa, oltre ai bit rwx.
//!
//! Una lista ordinata di regole «consenti» o «nega», con i diritti di NFSv4. Per ogni diritto vale la
//! prima regola che riguarda chi chiede; se nessuna ne parla decide chi chiama (bit rwx, condivisione).
//! Le regole proprie di un file vengono prima di quelle ereditate dalla cartella.
use crate::enc::{R, W};
use crate::Error;
use alloc::vec::Vec;

/// Leggere il file, elencare la cartella.
pub const READ: u32 = 0x1;
/// Cambiare il file, creare file nella cartella.
pub const WRITE: u32 = 0x2;
/// Aggiungere in coda, creare cartelle nella cartella.
pub const APPEND: u32 = 0x4;
/// Eseguire il file, passare per la cartella.
pub const EXECUTE: u32 = 0x20;
/// Togliere ciò che sta nella cartella.
pub const DELETE_CHILD: u32 = 0x40;
/// Togliere questo file o cartella.
pub const DELETE: u32 = 0x1_0000;
/// Cambiare le regole.
pub const WRITE_ACL: u32 = 0x4_0000;
pub const ALL_READ: u32 = READ | EXECUTE;
pub const ALL_WRITE: u32 = WRITE | APPEND | DELETE_CHILD | DELETE;
pub const ALL: u32 = ALL_READ | ALL_WRITE | WRITE_ACL;

/// Regole proprie al massimo per file; con quelle ereditate, [`TOTAL_MAX`].
pub const OWN_MAX: usize = 64;
pub const TOTAL_MAX: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Everyone,
    User(u32),
    Group(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ace {
    pub allow: bool,
    pub who: Who,
    pub mask: u32,
    /// Su una cartella: vale anche per tutto ciò che c'è dentro.
    pub inherit: bool,
    /// Viene dalla cartella: si rifà quando cambia quella, o quando il file cambia cartella.
    pub inherited: bool,
}

impl Ace {
    pub fn new(allow: bool, who: Who, mask: u32) -> Ace {
        Ace { allow, who, mask, inherit: true, inherited: false }
    }
}

/// Chi chiede: utente (`None` = ospite) e tutti i suoi gruppi.
#[derive(Clone, Copy, Debug)]
pub struct Subject<'a> {
    pub uid: Option<u32>,
    pub groups: &'a [u32],
}

/// Diritti decisi dalle regole; quelli che non stanno in nessuno dei due non sono decisi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    pub allow: u32,
    pub deny: u32,
}

pub fn rights(list: &[Ace], s: &Subject) -> Rights {
    let mut r = Rights::default();
    for a in list {
        let hit = match a.who {
            Who::Everyone => true,
            Who::User(u) => s.uid == Some(u),
            Who::Group(g) => s.groups.contains(&g),
        };
        if hit {
            let new = a.mask & !(r.allow | r.deny);
            if a.allow { r.allow |= new } else { r.deny |= new }
        }
    }
    r
}

/// Ciò che un figlio eredita da queste regole.
pub(crate) fn inherit(list: &[Ace]) -> Vec<Ace> {
    list.iter().filter(|a| a.inherit).map(|a| Ace { inherited: true, ..*a }).collect()
}

pub(crate) fn enc(list: &[Ace], w: &mut W) {
    for a in list {
        let (k, id) = match a.who {
            Who::Everyone => (0, 0),
            Who::User(u) => (1, u),
            Who::Group(g) => (2, g),
        };
        w.u8(a.allow as u8 | (a.inherit as u8) << 1 | (a.inherited as u8) << 2).u8(k).u32(id).u32(a.mask);
    }
}

pub(crate) fn dec(v: &[u8]) -> Result<Vec<Ace>, Error> {
    let mut r = R::new(v);
    let mut out = Vec::new();
    while r.left() > 0 {
        let (f, k, id, mask) = (r.u8()?, r.u8()?, r.u32()?, r.u32()?);
        let who = match k {
            0 => Who::Everyone,
            1 => Who::User(id),
            2 => Who::Group(id),
            _ => return Err(Error::Corrupt),
        };
        // Un segno che non si conosce potrebbe restringere: meglio non indovinare.
        if f > 7 {
            return Err(Error::Corrupt);
        }
        out.push(Ace { allow: f & 1 != 0, who, mask, inherit: f & 2 != 0, inherited: f & 4 != 0 });
    }
    Ok(out)
}
