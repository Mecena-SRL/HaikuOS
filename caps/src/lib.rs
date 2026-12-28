//! Promesse per processo, stile pledge (kernel-study riga 15). Un insieme di permessi a bit,
//! fissato all'avvio dal manifest. Può solo restringersi, mai allargarsi. Puro, senza I/O.
#![cfg_attr(not(test), no_std)]

/// Il permesso non è nell'insieme (stesso esito della quota negata).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Denied;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps(u32);

impl Caps {
    pub const DISPLAY: Caps = Caps(1 << 0);
    pub const INPUT: Caps = Caps(1 << 1);
    pub const AUDIO: Caps = Caps(1 << 2);
    pub const FS_READ: Caps = Caps(1 << 3);
    pub const FS_WRITE: Caps = Caps(1 << 4);
    pub const NET: Caps = Caps(1 << 5);
    pub const SPAWN: Caps = Caps(1 << 6);
    /// Girare senza finestra in primo piano (scelta di Ivan, 10/12/2026: solo con permesso).
    pub const BACKGROUND: Caps = Caps(1 << 7);
    /// Fotocamera (docs/fotocamera.md §4): chiesta all'apertura, con l'indicatore del sistema.
    pub const CAMERA: Caps = Caps(1 << 8);
    /// Raccolte dell'utente (scelta di Ivan, 21/12/2026): Immagini e Musica, una domanda
    /// ciascuna, revocabile. L'app vede l'elenco dei file, i pixel e i suoni li dà il sistema.
    pub const PICTURES: Caps = Caps(1 << 9);
    pub const MUSIC: Caps = Caps(1 << 10);
    /// Microfono: a parte da `AUDIO`, che è solo suonare.
    pub const MIC: Caps = Caps(1 << 11);
    /// Leggere la rubrica di sistema (scriverla è solo di Contatti).
    pub const CONTACTS: Caps = Caps(1 << 12);

    /// Liberi: ogni app con una finestra li ha. Gli altri li concede l'utente.
    pub const FREE: Caps = Caps(Self::DISPLAY.0 | Self::INPUT.0);

    /// Dai bit di un manifest (nota ELF): i bit sconosciuti si scartano.
    pub const fn from_bits(b: u32) -> Caps {
        Caps(b & Self::all().0)
    }

    pub const fn none() -> Caps {
        Caps(0)
    }

    /// Tutti i permessi: solo per il monolite.
    pub const fn all() -> Caps {
        Caps(0x1fff)
    }

    pub const fn union(self, other: Caps) -> Caps {
        Caps(self.0 | other.0)
    }

    /// Vero se tutti i bit di `c` sono presenti.
    pub const fn has(self, c: Caps) -> bool {
        self.0 & c.0 == c.0
    }

    /// Restringe: il risultato contiene solo i permessi presenti in entrambi.
    /// Un figlio usa `parent.restrict(manifest)`: non può ottenere più del padre.
    pub const fn restrict(self, keep: Caps) -> Caps {
        Caps(self.0 & keep.0)
    }

    /// Toglie i permessi di `c`. Come `restrict`, non può allargare.
    pub const fn without(self, c: Caps) -> Caps {
        Caps(self.0 & !c.0)
    }

    pub fn require(self, c: Caps) -> Result<(), Denied> {
        if self.has(c) { Ok(()) } else { Err(Denied) }
    }

    pub const fn bits(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restringe_e_non_allarga() {
        let padre = Caps::DISPLAY.union(Caps::INPUT);
        let figlio = padre.restrict(Caps::INPUT.union(Caps::NET));
        assert!(figlio.has(Caps::INPUT));
        assert!(!figlio.has(Caps::NET));
        assert!(!figlio.has(Caps::DISPLAY));
        // Anche chiedendo tutto, il figlio non supera il padre.
        assert_eq!(figlio.restrict(Caps::all()), figlio);
    }

    #[test]
    fn without_toglie_solo_quel_permesso() {
        let c = Caps::DISPLAY.union(Caps::NET).without(Caps::DISPLAY);
        assert_eq!(c, Caps::NET);
        assert_eq!(Caps::none().without(Caps::NET), Caps::none());
    }

    #[test]
    fn negato_senza_permesso() {
        let c = Caps::FS_READ;
        assert_eq!(c.require(Caps::FS_READ), Ok(()));
        assert_eq!(c.require(Caps::FS_WRITE), Err(Denied));
        assert_eq!(Caps::none().require(Caps::SPAWN), Err(Denied));
    }

    #[test]
    fn all_copre_ogni_bit_noto() {
        for c in [Caps::DISPLAY, Caps::INPUT, Caps::AUDIO, Caps::FS_READ, Caps::FS_WRITE, Caps::NET, Caps::SPAWN, Caps::BACKGROUND, Caps::CAMERA] {
            assert!(Caps::all().has(c));
        }
    }
}

/// `i` se è minore di `n`, altrimenti 0, senza salti: vale anche per ciò che la CPU esegue in anticipo, quando
/// il controllo dei limiti non è ancora arrivato (Spectre v1). Si usa **dopo** il controllo vero, sugli indici
/// scelti da un'app.
#[inline(always)]
pub fn nospec(i: usize, n: usize) -> usize {
    // `black_box`: il compilatore sa già che `i < n` e toglierebbe la maschera.
    let (i, n) = (core::hint::black_box(i), core::hint::black_box(n));
    // Bit alto acceso se `i` o `n - 1 - i` sono negativi, cioè fuori limite (`n` fino a metà dello spazio).
    let out = (i | n.wrapping_sub(1).wrapping_sub(i)) as isize >> (usize::BITS - 1);
    i & !(out as usize)
}

#[cfg(test)]
mod nospec_tests {
    use super::nospec;

    #[test]
    fn maschera_solo_fuori_limite() {
        for (i, n, r) in [(0, 1, 0), (3, 4, 3), (4, 4, 0), (5, 4, 0), (0, 0, 0), (7, 0, 0), (usize::MAX, 4, 0), (1 << 40, 1 << 39, 0), (9, 1 << 40, 9)] {
            assert_eq!(nospec(i, n), r, "{i} < {n}");
        }
    }
}
