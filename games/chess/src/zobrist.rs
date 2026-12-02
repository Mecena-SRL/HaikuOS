//! Chiavi di Zobrist, generate a tempo di compilazione con splitmix64 (seme fisso, quindi stabili).

const fn splitmix(state: u64) -> (u64, u64) {
    let s = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (s, z ^ (z >> 31))
}

pub struct Keys {
    pub piece: [[u64; 64]; 12],
    pub side: u64,
    pub castle: [u64; 16],
    pub ep: [u64; 8],
}

const fn keys() -> Keys {
    let mut k = Keys { piece: [[0; 64]; 12], side: 0, castle: [0; 16], ep: [0; 8] };
    let mut st = 0x4861_696B_754F_5321u64; // "HaikuOS!"
    let mut p = 0;
    while p < 12 {
        let mut s = 0;
        while s < 64 {
            let (n, v) = splitmix(st);
            st = n;
            k.piece[p][s] = v;
            s += 1;
        }
        p += 1;
    }
    let (n, v) = splitmix(st);
    st = n;
    k.side = v;
    // Arrocco: una chiave per diritto, le combinazioni sono XOR (così 0 = nessun diritto).
    let mut base = [0u64; 4];
    let mut i = 0;
    while i < 4 {
        let (n, v) = splitmix(st);
        st = n;
        base[i] = v;
        i += 1;
    }
    let mut c = 0;
    while c < 16 {
        let mut b = 0;
        while b < 4 {
            if c & (1 << b) != 0 {
                k.castle[c] ^= base[b];
            }
            b += 1;
        }
        c += 1;
    }
    let mut f = 0;
    while f < 8 {
        let (n, v) = splitmix(st);
        st = n;
        k.ep[f] = v;
        f += 1;
    }
    k
}

pub static KEYS: Keys = keys();
