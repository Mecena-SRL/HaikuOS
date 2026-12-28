//! Quello che `init` prepara per i programmi di Android. Per ora le proprietà di sistema.

use alloc::vec::Vec;

/// Il file `/dev/__properties__` che `bionic` legge, dai `build.prop` dell'immagine (vale la prima volta di ogni nome).
/// Un'area sola: testata di 128 byte, poi un albero a pezzi fra un punto e l'altro, coi fratelli in ordine di lunghezza.
pub fn properties(files: &[&str]) -> Vec<u8> {
    const HEAD: usize = 128;
    // La radice: un nodo senza nome.
    let mut a = alloc::vec![0u8; HEAD + 24];
    let get = |a: &[u8], o: usize| u32::from_le_bytes([a[o], a[o + 1], a[o + 2], a[o + 3]]) as usize;
    let put = |a: &mut Vec<u8>, o: usize, v: usize| a[o..o + 4].copy_from_slice(&(v as u32).to_le_bytes());
    for (name, value) in files.iter().flat_map(|f| f.lines()).filter_map(|l| l.split_once('=')) {
        let (name, value) = (name.trim(), value.trim());
        // Un valore oltre 91 byte vuole un'altra forma: si salta.
        if name.is_empty() || name.starts_with('#') || value.len() > 91 {
            continue;
        }
        // Un nodo: lunghezza del nome, proprietà, sinistra, destra, figli, nome.
        let mut node = HEAD;
        for part in name.as_bytes().split(|&c| c == b'.') {
            let mut link = node + 16;
            node = loop {
                if get(&a, link) == 0 {
                    let new = a.len();
                    put(&mut a, link, new - HEAD);
                    a.resize(new + (20 + part.len() + 1).next_multiple_of(4), 0);
                    put(&mut a, new, part.len());
                    a[new + 20..new + 20 + part.len()].copy_from_slice(part);
                    break new;
                }
                let at = HEAD + get(&a, link);
                let other = &a[at + 20..at + 20 + get(&a, at)];
                link = match (part.len(), part).cmp(&(other.len(), other)) {
                    core::cmp::Ordering::Less => at + 8,
                    core::cmp::Ordering::Greater => at + 12,
                    core::cmp::Ordering::Equal => break at,
                };
            };
        }
        if get(&a, node + 4) != 0 {
            continue;
        }
        // Una proprietà: seriale (con la lunghezza in alto), 92 byte di valore, nome intero.
        let new = a.len();
        put(&mut a, node + 4, new - HEAD);
        a.resize(new + (96 + name.len() + 1).next_multiple_of(4), 0);
        put(&mut a, new, value.len() << 24);
        a[new + 4..new + 4 + value.len()].copy_from_slice(value.as_bytes());
        a[new + 96..new + 96 + name.len()].copy_from_slice(name.as_bytes());
    }
    let used = a.len() - HEAD;
    put(&mut a, 0, used);
    put(&mut a, 8, 0x504F_5250);
    put(&mut a, 12, 0xFC6E_D0AB);
    a.resize(a.len().next_multiple_of(4096).max(128 * 1024), 0);
    a
}
