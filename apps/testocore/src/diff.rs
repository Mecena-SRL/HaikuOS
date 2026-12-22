//! Che cosa cambia fra due elenchi (righe, parole): Myers in spazio lineare. Un algoritmo solo per il
//! Confronto (`desk/src/apps/confronto.rs`), per `diff` del Terminale e per la barra del codice (`codice.rs`).
use alloc::{vec, vec::Vec};

/// Un pezzo diverso: `[da, a, da, a]`, nel primo elenco e nel secondo.
pub type Pezzo = [usize; 4];

/// Oltre tante differenze non si cerca il meglio: il pezzo vale come cambiato tutto.
const LIMITE: isize = 4000;

/// I pezzi diversi, in ordine; due pezzi vicini hanno sempre qualcosa di uguale in mezzo.
pub fn diff<T: PartialEq>(a: &[T], b: &[T]) -> Vec<Pezzo> {
    let mut v = Vec::new();
    let (mut avanti, mut indietro) = (Vec::new(), Vec::new());
    dividi(a, b, [0, 0], &mut avanti, &mut indietro, &mut v);
    v
}

fn dividi<T: PartialEq>(a: &[T], b: &[T], da: [usize; 2], va: &mut Vec<isize>, vb: &mut Vec<isize>, v: &mut Vec<Pezzo>) {
    let pre = a.iter().zip(b).take_while(|p| p.0 == p.1).count();
    let (a, b, [i, j]) = (&a[pre..], &b[pre..], [da[0] + pre, da[1] + pre]);
    let post = a.iter().rev().zip(b.iter().rev()).take_while(|p| p.0 == p.1).count();
    let (a, b) = (&a[..a.len() - post], &b[..b.len() - post]);
    if a.is_empty() && b.is_empty() {
        return;
    }
    if let Some((x, y)) = if a.is_empty() || b.is_empty() { None } else { mezzo(a, b, va, vb) } {
        dividi(&a[..x], &b[..y], [i, j], va, vb, v);
        return dividi(&a[x..], &b[y..], [i + x, j + y], va, vb, v);
    }
    match v.last_mut() {
        // Attaccato a quello di prima: è lo stesso pezzo.
        Some(p) if p[1] == i && p[3] == j => (p[1], p[3]) = (i + a.len(), j + b.len()),
        _ => v.push([i, i + a.len(), j, j + b.len()]),
    }
}

/// Dove si incontrano il cammino più corto dall'inizio e quello dalla fine.
fn mezzo<T: PartialEq>(a: &[T], b: &[T], va: &mut Vec<isize>, vb: &mut Vec<isize>) -> Option<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let (delta, max) = (n - m, ((n + m + 1) / 2).min(LIMITE));
    let o = max + 1;
    for v in [&mut *va, &mut *vb] {
        v.clear();
        v.resize(2 * o as usize + 1, 0);
    }
    let passo = |v: &[isize], d: isize, k: isize| {
        let (giu, su) = (v[(o + k + 1).min(2 * o) as usize], v[(o + k - 1).max(0) as usize]);
        if k == -d || (k != d && su < giu) { giu } else { su + 1 }
    };
    for d in 0..=max {
        for k in (-d..=d).step_by(2) {
            let mut x = passo(va, d, k);
            let da = (x, x - k);
            while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                x += 1;
            }
            va[(o + k) as usize] = x;
            let q = delta - k;
            if delta & 1 != 0 && q.abs() < d && x + vb[(o + q) as usize] >= n && da.0 <= n && da.1 <= m {
                return Some((da.0 as usize, da.1 as usize)).filter(|&p| p != (0, 0) && p != (a.len(), b.len()));
            }
        }
        for k in (-d..=d).step_by(2) {
            let mut x = passo(vb, d, k);
            while x < n && x - k < m && a[(n - 1 - x) as usize] == b[(m - 1 - x + k) as usize] {
                x += 1;
            }
            vb[(o + k) as usize] = x;
            let q = delta - k;
            if delta & 1 == 0 && q.abs() <= d && x + va[(o + q) as usize] >= n && x <= n && x - k <= m {
                return Some(((n - x) as usize, (m - x + k) as usize)).filter(|&p| p != (0, 0) && p != (a.len(), b.len()));
            }
        }
    }
    None
}

/// Le parole di una riga, coi segni e gli spazi ognuno per sé: dove comincia e finisce ognuna, in lettere.
pub fn parole(s: &str) -> Vec<(&str, usize, usize)> {
    let mut v: Vec<(&str, usize, usize)> = vec![];
    let mut parola = false;
    for (k, (i, c)) in s.char_indices().enumerate() {
        let (sua, fine) = (c.is_alphanumeric(), i + c.len_utf8());
        match v.last_mut() {
            Some(u) if sua && parola => *u = (&s[i - u.0.len()..fine], u.1, k + 1),
            _ => v.push((&s[i..fine], k, k + 1)),
        }
        parola = sua;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(a: &str, b: &str) -> Vec<Pezzo> {
        diff(a.as_bytes(), b.as_bytes())
    }

    /// Rifà il secondo elenco dal primo coi pezzi, e conta quante cose restano uguali.
    fn prova(a: &[u8], b: &[u8]) -> usize {
        let (v, mut o, mut i) = (diff(a, b), Vec::new(), 0);
        let mut uguali = 0;
        for (k, p) in v.iter().enumerate() {
            assert!(p[0] >= i && (k == 0 || p[0] > i), "pezzi staccati e in ordine: {v:?}");
            uguali += p[0] - i;
            o.extend_from_slice(&a[i..p[0]]);
            assert_eq!(o.len(), p[2]);
            o.extend_from_slice(&b[p[2]..p[3]]);
            i = p[1];
        }
        uguali += a.len() - i;
        o.extend_from_slice(&a[i..]);
        assert_eq!(o, b);
        uguali
    }

    #[test]
    fn i_pezzi_diversi() {
        assert_eq!(d("abc", "abc"), Vec::<Pezzo>::new());
        assert_eq!(d("abc", "aBcd"), [[1, 2, 1, 2], [3, 3, 3, 4]]);
        assert_eq!(d("", "ab"), [[0, 0, 0, 2]]);
        assert_eq!(d("ab", ""), [[0, 2, 0, 0]]);
        assert_eq!(d("xaby", "xby"), [[1, 2, 1, 1]]);
        assert_eq!(parole("la città, 12"), [("la", 0, 2), (" ", 2, 3), ("città", 3, 8), (",", 8, 9), (" ", 9, 10), ("12", 10, 12)]);
    }

    #[test]
    fn sempre_il_piu_corto() {
        // Contro la tabella classica, su parole a caso di quattro lettere.
        let mut s = 7u32;
        for _ in 0..3000 {
            let mut r = |n: u32| {
                s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (s >> 16) % n
            };
            let (n, m) = (r(14), r(14));
            let a: Vec<u8> = (0..n).map(|_| r(4) as u8).collect();
            let b: Vec<u8> = (0..m).map(|_| r(4) as u8).collect();
            let mut t = [[0usize; 15]; 15];
            for i in 1..=a.len() {
                for j in 1..=b.len() {
                    t[i][j] = if a[i - 1] == b[j - 1] { t[i - 1][j - 1] + 1 } else { t[i - 1][j].max(t[i][j - 1]) };
                }
            }
            assert_eq!(prova(&a, &b), t[a.len()][b.len()], "{a:?} {b:?}");
        }
    }

    #[test]
    fn due_elenchi_lunghi_e_tutti_diversi_non_fermano() {
        let a: Vec<u32> = (0..60_000).collect();
        let b: Vec<u32> = (100_000..160_000).collect();
        assert_eq!(diff(&a, &b), [[0, 60_000, 0, 60_000]]);
    }
}
