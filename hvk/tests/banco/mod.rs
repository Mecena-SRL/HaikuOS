//! Fa girare un programma di calcolo SPIR-V con tre memorie: 0 dove scrive, 1 da dove legge, 2 un blocco di 256 byte. Le costanti sono i
//! primi 64 byte di ciò che legge, il blocco i primi 256.
#![allow(dead_code)]
#[path = "../../../hgpu/tests/exec/mod.rs"]
mod exec;

use haiku_gpu::{cpu, typed::Shader};
use hvk::calcolo::{calcolo, Legami, Note, COSTANTI, DESCRITTORE, GRUPPI, MOBILI, TAVOLA};
use hvk::modulo::{Errore, Modulo};
use hvk::programma::Programma;

pub fn parole(byte: &[u8]) -> Vec<u32> {
    byte.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}

/// Ciò che i programmi di prova leggono: gli stessi numeri di `prove/gara.py`.
pub fn entrata() -> Vec<u32> {
    let mut v = 1u32;
    (0..1024)
        .map(|_| {
            v = v.wrapping_mul(1664525).wrapping_add(1013904223);
            v ^ v >> 15
        })
        .collect()
}

pub fn traduci(spv: &[u32], costanti: &[(u32, u32)]) -> Result<Shader, Errore> {
    let m = Modulo::leggi(spv.to_vec())?;
    let ingresso = m.ingressi.iter().find(|i| i.modello == 5).ok_or(Errore::Rotto("niente calcolo"))?;
    let p = Programma::nuovo(&m, ingresso, costanti)?;
    let legami = Legami { posti: (0..3).map(|k| ((0, k), (k * DESCRITTORE, None))).collect(), robusta: true };
    calcolo(&p, &legami, &Note::default())
}

/// Ciò che il programma scrive, con l'interprete o col compilatore.
pub fn esegui(s: &Shader, entra: &[u32], esce: usize, gruppi: [u32; 3], compila: bool) -> Vec<u32> {
    let c = s.code().expect("programma rifiutato");
    // La tavola, il gruppo di descrittori, ciò che si legge, dove si scrive.
    let (gruppo, dentro) = (TAVOLA as usize, (TAVOLA + 3 * DESCRITTORE) as usize);
    let fuori = dentro + entra.len();
    let mut mem = vec![0u32; fuori + esce];
    mem[0] = gruppo as u32;
    let costanti = (GRUPPI + MOBILI) as usize;
    let n = entra.len().min(COSTANTI as usize / 16);
    mem[costanti..costanti + n].copy_from_slice(&entra[..n]);
    for (k, (da, n)) in [(fuori, esce), (dentro, entra.len()), (dentro, 64)].into_iter().enumerate() {
        mem[gruppo + k * DESCRITTORE as usize..][..2].copy_from_slice(&[da as u32 * 4, n as u32 * 4]);
    }
    mem[dentro..fuori].copy_from_slice(entra);
    let [x, y, z] = gruppi;
    let params = [0, x, y, z, 0, 0, 0];
    let fili = x * y * z * c.block();
    let atomi = cpu::atoms(&mut mem);
    let bufs = [atomi, atomi];
    if compila {
        exec::Exec::new(c, exec::levels().last().unwrap()).range(&params, &bufs, 0, fili).expect("errore del compilato");
    } else {
        cpu::range(c, &params, &bufs, 0, fili).expect("errore dell'interprete");
    }
    mem.split_off(fuori)
}
