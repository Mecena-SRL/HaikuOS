//! Registro di trasparenza: albero di Merkle (come RFC 6962, con BLAKE2s). Chi tiene un elenco di
//! chiavi (indirizzo → prechiave) lo pubblica come registro che si può solo allungare: ogni
//! cambio di chiave lascia una foglia, e chiunque può provare che una foglia c'è (prova di
//! inclusione) o che la radice vecchia è un prefisso della nuova (`root_at`).
use alloc::vec::Vec;
use blake2::{Blake2s256, Digest};

pub type Hash = [u8; 32];

fn h(prefix: u8, a: &[u8], b: &[u8]) -> Hash {
    let mut d = Blake2s256::new();
    d.update([prefix]);
    d.update(a);
    d.update(b);
    d.finalize().into()
}

pub fn leaf(data: &[u8]) -> Hash {
    h(0, data, &[])
}

/// Metà più grande, potenza di due, strettamente minore di `n` (n ≥ 2).
fn split(n: usize) -> usize {
    1 << (usize::BITS - 1 - (n - 1).leading_zeros())
}

/// Radice delle foglie (già «leaf»); vuoto = hash di niente.
pub fn root(l: &[Hash]) -> Hash {
    match l.len() {
        0 => h(2, &[], &[]),
        1 => l[0],
        n => {
            let k = split(n);
            h(1, &root(&l[..k]), &root(&l[k..]))
        }
    }
}

/// Prova di inclusione della foglia `i`: gli hash fratelli, dal basso verso l'alto.
pub fn proof(l: &[Hash], i: usize) -> Vec<Hash> {
    if l.len() <= 1 {
        return Vec::new();
    }
    let k = split(l.len());
    let mut p;
    if i < k {
        p = proof(&l[..k], i);
        p.push(root(&l[k..]));
    } else {
        p = proof(&l[k..], i - k);
        p.push(root(&l[..k]));
    }
    p
}

/// Controlla che `leaf` sia la foglia `i` di un albero da `n` foglie con radice `root`.
pub fn verify(leaf: &Hash, i: usize, n: usize, proof: &[Hash], want: &Hash) -> bool {
    fn go(leaf: &Hash, i: usize, n: usize, p: &[Hash]) -> Option<Hash> {
        if n == 1 {
            return p.is_empty().then_some(*leaf);
        }
        let (last, rest) = p.split_last()?;
        let k = split(n);
        if i < k {
            Some(h(1, &go(leaf, i, k, rest)?, last))
        } else {
            Some(h(1, last, &go(leaf, i - k, n - k, rest)?))
        }
    }
    i < n && go(leaf, i, n, proof).is_some_and(|r| r == *want)
}

/// Il registro: foglie in ordine di arrivo.
#[derive(Default)]
pub struct Log {
    leaves: Vec<Hash>,
}

impl Log {
    pub fn append(&mut self, data: &[u8]) -> usize {
        self.leaves.push(leaf(data));
        self.leaves.len() - 1
    }
    pub fn len(&self) -> usize {
        self.leaves.len()
    }
    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }
    pub fn root(&self) -> Hash {
        root(&self.leaves)
    }
    /// Radice com'era quando c'erano `n` foglie: chi ricorda una radice vecchia controlla che il
    /// registro non abbia riscritto il passato.
    pub fn root_at(&self, n: usize) -> Option<Hash> {
        (n <= self.leaves.len()).then(|| root(&self.leaves[..n]))
    }
    pub fn proof(&self, i: usize) -> Option<Vec<Hash>> {
        (i < self.leaves.len()).then(|| proof(&self.leaves, i))
    }
}
