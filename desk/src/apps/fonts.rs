//! Gestore dei font: modello puro (famiglie, stili, attivi, dimensioni). Nessuna allocazione nascosta
//! sul percorso di disegno: la vista lavora su indici. Per ora non lo usa nessuna vista: Caratteri
//! (`fonts_view`) mostra i caratteri incorporati, che non si installano né si attivano. Resta il
//! modello per quando si potranno aggiungere caratteri dai file.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Dimensioni di anteprima in punti, dalla più piccola alla più grande.
pub const SIZES: [u16; 6] = [10, 12, 14, 18, 24, 36];

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Face {
    pub family: String,
    pub style: String,
    pub vector: bool,
    pub active: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LibError {
    Duplicate,
    Full,
    Missing,
    SystemFont,
    InUse,
    NotActive,
}

pub struct Library {
    faces: Vec<Face>,
    system: Option<usize>,
    max_installed: usize,
    max_active: usize,
    size: usize,
}

impl Library {
    pub fn new(max_installed: usize, max_active: usize) -> Library {
        Library { faces: Vec::new(), system: None, max_installed, max_active, size: 2 }
    }

    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    pub fn system(&self) -> Option<usize> {
        self.system
    }

    pub fn active_count(&self) -> usize {
        self.faces.iter().filter(|f| f.active).count()
    }

    /// Installa un font: non attivo. Rifiuta un duplicato (famiglia + stile) o il registro pieno.
    pub fn install(&mut self, family: &str, style: &str, vector: bool) -> Result<usize, LibError> {
        if self.faces.iter().any(|f| f.family == family && f.style == style) {
            return Err(LibError::Duplicate);
        }
        if self.faces.len() >= self.max_installed {
            return Err(LibError::Full);
        }
        self.faces.push(Face { family: family.to_string(), style: style.to_string(), vector, active: false });
        Ok(self.faces.len() - 1)
    }

    /// Rimuove un font installato. Non si rimuove il font di sistema né un font attivo.
    pub fn remove(&mut self, i: usize) -> Result<(), LibError> {
        let f = self.faces.get(i).ok_or(LibError::Missing)?;
        if self.system == Some(i) {
            return Err(LibError::SystemFont);
        }
        if f.active {
            return Err(LibError::InUse);
        }
        self.faces.remove(i);
        self.system = match self.system {
            Some(s) if s > i => Some(s - 1),
            other => other,
        };
        Ok(())
    }

    pub fn activate(&mut self, i: usize) -> Result<(), LibError> {
        if self.active_count() >= self.max_active && !self.faces.get(i).ok_or(LibError::Missing)?.active {
            return Err(LibError::Full);
        }
        self.faces.get_mut(i).ok_or(LibError::Missing)?.active = true;
        Ok(())
    }

    /// Disattiva. Il font di sistema resta sempre attivo.
    pub fn deactivate(&mut self, i: usize) -> Result<(), LibError> {
        let f = self.faces.get(i).ok_or(LibError::Missing)?;
        if self.system == Some(i) {
            return Err(LibError::SystemFont);
        }
        if !f.active {
            return Err(LibError::NotActive);
        }
        self.faces[i].active = false;
        Ok(())
    }

    /// Imposta il font di sistema: deve essere installato, lo attiva.
    pub fn set_system(&mut self, i: usize) -> Result<(), LibError> {
        self.activate(i)?;
        self.system = Some(i);
        Ok(())
    }

    /// Gruppi per famiglia: nome e indici degli stili, nell'ordine di installazione.
    pub fn families(&self) -> Vec<(&str, Vec<usize>)> {
        let mut out: Vec<(&str, Vec<usize>)> = Vec::new();
        for (i, f) in self.faces.iter().enumerate() {
            match out.iter_mut().find(|(n, _)| *n == f.family.as_str()) {
                Some((_, v)) => v.push(i),
                None => out.push((f.family.as_str(), alloc::vec![i])),
            }
        }
        out
    }

    pub fn size(&self) -> u16 {
        SIZES[self.size]
    }

    /// Passa alla dimensione successiva (up) o precedente, fermandosi ai limiti.
    pub fn step_size(&mut self, up: bool) -> u16 {
        if up && self.size + 1 < SIZES.len() {
            self.size += 1;
        } else if !up && self.size > 0 {
            self.size -= 1;
        }
        self.size()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn installa_duplicato_e_pieno() {
        let mut l = Library::new(2, 2);
        assert_eq!(l.install("Inter", "Regular", true), Ok(0));
        assert_eq!(l.install("Inter", "Regular", true), Err(LibError::Duplicate));
        assert_eq!(l.install("Inter", "Bold", true), Ok(1));
        assert_eq!(l.install("Mono", "Regular", true), Err(LibError::Full));
    }

    #[test]
    fn attiva_limite_e_sistema_non_disattivabile() {
        let mut l = Library::new(3, 1);
        l.install("A", "Regular", true).unwrap();
        l.install("B", "Regular", false).unwrap();
        l.set_system(0).unwrap();
        assert_eq!(l.activate(1), Err(LibError::Full));
        assert_eq!(l.deactivate(0), Err(LibError::SystemFont));
        assert_eq!(l.deactivate(1), Err(LibError::NotActive));
    }

    #[test]
    fn rimuovi_rifiuta_sistema_e_attivo() {
        let mut l = Library::new(3, 3);
        l.install("A", "Regular", true).unwrap();
        l.install("B", "Regular", true).unwrap();
        l.install("C", "Regular", true).unwrap();
        l.set_system(0).unwrap();
        l.activate(1).unwrap();
        assert_eq!(l.remove(0), Err(LibError::SystemFont));
        assert_eq!(l.remove(1), Err(LibError::InUse));
        l.deactivate(1).unwrap();
        l.remove(1).unwrap();
        assert_eq!(l.faces().len(), 2);
        assert_eq!(l.system(), Some(0));
        assert_eq!(l.remove(9), Err(LibError::Missing));
    }

    #[test]
    fn raggruppa_stili_per_famiglia() {
        let mut l = Library::new(4, 4);
        l.install("Inter", "Regular", true).unwrap();
        l.install("Mono", "Regular", true).unwrap();
        l.install("Inter", "Bold", true).unwrap();
        let g = l.families();
        assert_eq!(g, alloc::vec![("Inter", alloc::vec![0, 2]), ("Mono", alloc::vec![1])]);
    }

    #[test]
    fn dimensioni_ai_limiti() {
        let mut l = Library::new(1, 1);
        assert_eq!(l.size(), 14);
        for _ in 0..10 { l.step_size(true); }
        assert_eq!(l.size(), 36);
        for _ in 0..10 { l.step_size(false); }
        assert_eq!(l.size(), 10);
    }
}
