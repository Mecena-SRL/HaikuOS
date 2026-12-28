//! BLAKE3 (specifica ufficiale; portabile, con vie veloci SSE2 e AVX2): hash, hash con
//! chiave (MAC) e derivazione di chiavi. Output fino a 64 byte.

const OUT_LEN: usize = 32;
const BLOCK_LEN: usize = 64;
const CHUNK_LEN: usize = 1024;

const CHUNK_START: u32 = 1;
const CHUNK_END: u32 = 2;
const PARENT: u32 = 4;
const ROOT: u32 = 8;
const KEYED_HASH: u32 = 16;
const DERIVE_KEY_CONTEXT: u32 = 32;
const DERIVE_KEY_MATERIAL: u32 = 64;

const IV: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
const PERM: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

#[inline(always)]
fn g(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, x: u32, y: u32) {
    s[a] = s[a].wrapping_add(s[b]).wrapping_add(x);
    s[d] = (s[d] ^ s[a]).rotate_right(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_right(12);
    s[a] = s[a].wrapping_add(s[b]).wrapping_add(y);
    s[d] = (s[d] ^ s[a]).rotate_right(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_right(7);
}

fn round(s: &mut [u32; 16], m: &[u32; 16]) {
    g(s, 0, 4, 8, 12, m[0], m[1]);
    g(s, 1, 5, 9, 13, m[2], m[3]);
    g(s, 2, 6, 10, 14, m[4], m[5]);
    g(s, 3, 7, 11, 15, m[6], m[7]);
    g(s, 0, 5, 10, 15, m[8], m[9]);
    g(s, 1, 6, 11, 12, m[10], m[11]);
    g(s, 2, 7, 8, 13, m[12], m[13]);
    g(s, 3, 4, 9, 14, m[14], m[15]);
}

fn compress(cv: &[u32; 8], block: &[u32; 16], counter: u64, len: u32, flags: u32) -> [u32; 16] {
    let mut s = [
        cv[0], cv[1], cv[2], cv[3], cv[4], cv[5], cv[6], cv[7], IV[0], IV[1], IV[2], IV[3],
        counter as u32, (counter >> 32) as u32, len, flags,
    ];
    let mut m = *block;
    for r in 0..7 {
        round(&mut s, &m);
        if r < 6 {
            let mut p = [0u32; 16];
            for i in 0..16 {
                p[i] = m[PERM[i]];
            }
            m = p;
        }
    }
    for i in 0..8 {
        s[i] ^= s[i + 8];
        s[i + 8] ^= cv[i];
    }
    s
}

fn words(b: &[u8; 64]) -> [u32; 16] {
    let mut w = [0u32; 16];
    for i in 0..16 {
        w[i] = u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
    }
    w
}

fn first8(w: &[u32; 16]) -> [u32; 8] {
    [w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]
}

#[derive(Clone, Copy)]
struct Output {
    cv: [u32; 8],
    block: [u32; 16],
    counter: u64,
    len: u32,
    flags: u32,
}

impl Output {
    fn chaining(&self) -> [u32; 8] {
        first8(&compress(&self.cv, &self.block, self.counter, self.len, self.flags))
    }
    fn root(&self, out: &mut [u8]) {
        for (i, chunk) in out.chunks_mut(64).enumerate() {
            let w = compress(&self.cv, &self.block, i as u64, self.len, self.flags | ROOT);
            for (j, b) in chunk.iter_mut().enumerate() {
                *b = (w[j / 4] >> (8 * (j % 4))) as u8;
            }
        }
    }
}

#[derive(Clone)]
struct Chunk {
    cv: [u32; 8],
    counter: u64,
    buf: [u8; 64],
    buf_len: usize,
    blocks: usize,
    flags: u32,
}

impl Chunk {
    fn new(key: [u32; 8], counter: u64, flags: u32) -> Self {
        Chunk { cv: key, counter, buf: [0; 64], buf_len: 0, blocks: 0, flags }
    }
    fn len(&self) -> usize {
        BLOCK_LEN * self.blocks + self.buf_len
    }
    fn start(&self) -> u32 {
        if self.blocks == 0 { CHUNK_START } else { 0 }
    }
    fn update(&mut self, mut input: &[u8]) {
        while !input.is_empty() {
            if self.buf_len == BLOCK_LEN {
                let w = words(&self.buf);
                self.cv = first8(&compress(&self.cv, &w, self.counter, BLOCK_LEN as u32, self.flags | self.start()));
                self.blocks += 1;
                self.buf = [0; 64];
                self.buf_len = 0;
            }
            let take = core::cmp::min(BLOCK_LEN - self.buf_len, input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
        }
    }
    fn output(&self) -> Output {
        Output {
            cv: self.cv,
            block: words(&self.buf),
            counter: self.counter,
            len: self.buf_len as u32,
            flags: self.flags | self.start() | CHUNK_END,
        }
    }
}

fn parent(l: [u32; 8], r: [u32; 8], key: [u32; 8], flags: u32) -> Output {
    let mut block = [0u32; 16];
    block[..8].copy_from_slice(&l);
    block[8..].copy_from_slice(&r);
    Output { cv: key, block, counter: 0, len: BLOCK_LEN as u32, flags: PARENT | flags }
}


/// Quattro chunk interi in parallelo con SSE2 (sempre presente su x86-64): ogni registro tiene
/// la stessa parola di stato dei quattro chunk.
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
fn hash4(chunks: [&[u8]; 4], key: &[u32; 8], counter: u64, flags: u32) -> [[u32; 8]; 4] {
    use core::arch::x86_64::*;
    // SAFETY: SSE2 fa parte dell'architettura x86-64 di base; nessun accesso fuori dai limiti
    // (ogni chunk è lungo esattamente CHUNK_LEN, verificato dal chiamante).
    unsafe {
        #[inline(always)]
        unsafe fn rot(x: __m128i, n: i32) -> __m128i {
            match n {
                16 => _mm_or_si128(_mm_srli_epi32(x, 16), _mm_slli_epi32(x, 16)),
                12 => _mm_or_si128(_mm_srli_epi32(x, 12), _mm_slli_epi32(x, 20)),
                8 => _mm_or_si128(_mm_srli_epi32(x, 8), _mm_slli_epi32(x, 24)),
                _ => _mm_or_si128(_mm_srli_epi32(x, 7), _mm_slli_epi32(x, 25)),
            }
        }
        #[inline(always)]
        unsafe fn g(s: &mut [__m128i; 16], a: usize, b: usize, c: usize, d: usize, x: __m128i, y: __m128i) {
            s[a] = _mm_add_epi32(_mm_add_epi32(s[a], s[b]), x);
            s[d] = rot(_mm_xor_si128(s[d], s[a]), 16);
            s[c] = _mm_add_epi32(s[c], s[d]);
            s[b] = rot(_mm_xor_si128(s[b], s[c]), 12);
            s[a] = _mm_add_epi32(_mm_add_epi32(s[a], s[b]), y);
            s[d] = rot(_mm_xor_si128(s[d], s[a]), 8);
            s[c] = _mm_add_epi32(s[c], s[d]);
            s[b] = rot(_mm_xor_si128(s[b], s[c]), 7);
        }
        let w = |c: &[u8], o: usize| i32::from_le_bytes([c[o], c[o + 1], c[o + 2], c[o + 3]]);
        let mut cv: [__m128i; 8] = core::array::from_fn(|i| _mm_set1_epi32(key[i] as i32));
        let ctr = |k: u64| counter + k;
        let lo = _mm_set_epi32(ctr(3) as u32 as i32, ctr(2) as u32 as i32, ctr(1) as u32 as i32, ctr(0) as u32 as i32);
        let hi = _mm_set_epi32((ctr(3) >> 32) as i32, (ctr(2) >> 32) as i32, (ctr(1) >> 32) as i32, (ctr(0) >> 32) as i32);
        for b in 0..16 {
            let f = flags | if b == 0 { CHUNK_START } else { 0 } | if b == 15 { CHUNK_END } else { 0 };
            let o = b * BLOCK_LEN;
            let mut m: [__m128i; 16] = core::array::from_fn(|i| {
                _mm_set_epi32(w(chunks[3], o + 4 * i), w(chunks[2], o + 4 * i), w(chunks[1], o + 4 * i), w(chunks[0], o + 4 * i))
            });
            let mut st = [
                cv[0], cv[1], cv[2], cv[3], cv[4], cv[5], cv[6], cv[7],
                _mm_set1_epi32(IV[0] as i32), _mm_set1_epi32(IV[1] as i32), _mm_set1_epi32(IV[2] as i32), _mm_set1_epi32(IV[3] as i32),
                lo, hi, _mm_set1_epi32(BLOCK_LEN as i32), _mm_set1_epi32(f as i32),
            ];
            for r in 0..7 {
                g(&mut st, 0, 4, 8, 12, m[0], m[1]);
                g(&mut st, 1, 5, 9, 13, m[2], m[3]);
                g(&mut st, 2, 6, 10, 14, m[4], m[5]);
                g(&mut st, 3, 7, 11, 15, m[6], m[7]);
                g(&mut st, 0, 5, 10, 15, m[8], m[9]);
                g(&mut st, 1, 6, 11, 12, m[10], m[11]);
                g(&mut st, 2, 7, 8, 13, m[12], m[13]);
                g(&mut st, 3, 4, 9, 14, m[14], m[15]);
                if r < 6 {
                    m = core::array::from_fn(|i| m[PERM[i]]);
                }
            }
            for i in 0..8 {
                cv[i] = _mm_xor_si128(st[i], st[i + 8]);
            }
        }
        let mut out = [[0u32; 8]; 4];
        for i in 0..8 {
            let lanes: [u32; 4] = core::mem::transmute(cv[i]);
            for l in 0..4 {
                out[l][i] = lanes[l];
            }
        }
        out
    }
}

/// Otto compressioni in parallelo con AVX2: ogni registro tiene la stessa parola di otto stati.
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
pub(crate) mod avx2 {
    use super::*;
    use core::arch::x86_64::*;

    #[inline]
    #[target_feature(enable = "avx2")]
    fn g(s: &mut [__m256i; 16], a: usize, b: usize, c: usize, d: usize, x: __m256i, y: __m256i) {
        let r16 = _mm256_setr_epi8(2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13, 2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13);
        let r8 = _mm256_setr_epi8(1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8, 13, 14, 15, 12, 1, 2, 3, 0, 5, 6, 7, 4, 9, 10, 11, 8, 13, 14, 15, 12);
        s[a] = _mm256_add_epi32(_mm256_add_epi32(s[a], s[b]), x);
        s[d] = _mm256_shuffle_epi8(_mm256_xor_si256(s[d], s[a]), r16);
        s[c] = _mm256_add_epi32(s[c], s[d]);
        let t = _mm256_xor_si256(s[b], s[c]);
        s[b] = _mm256_or_si256(_mm256_srli_epi32(t, 12), _mm256_slli_epi32(t, 20));
        s[a] = _mm256_add_epi32(_mm256_add_epi32(s[a], s[b]), y);
        s[d] = _mm256_shuffle_epi8(_mm256_xor_si256(s[d], s[a]), r8);
        s[c] = _mm256_add_epi32(s[c], s[d]);
        let t = _mm256_xor_si256(s[b], s[c]);
        s[b] = _mm256_or_si256(_mm256_srli_epi32(t, 7), _mm256_slli_epi32(t, 25));
    }

    /// Traspone otto righe di otto parole.
    #[inline]
    #[target_feature(enable = "avx2")]
    pub fn transpose(r: [__m256i; 8]) -> [__m256i; 8] {
        let a: [__m256i; 8] = [
            _mm256_unpacklo_epi32(r[0], r[1]), _mm256_unpackhi_epi32(r[0], r[1]),
            _mm256_unpacklo_epi32(r[2], r[3]), _mm256_unpackhi_epi32(r[2], r[3]),
            _mm256_unpacklo_epi32(r[4], r[5]), _mm256_unpackhi_epi32(r[4], r[5]),
            _mm256_unpacklo_epi32(r[6], r[7]), _mm256_unpackhi_epi32(r[6], r[7]),
        ];
        let b = [
            _mm256_unpacklo_epi64(a[0], a[2]), _mm256_unpackhi_epi64(a[0], a[2]),
            _mm256_unpacklo_epi64(a[1], a[3]), _mm256_unpackhi_epi64(a[1], a[3]),
            _mm256_unpacklo_epi64(a[4], a[6]), _mm256_unpackhi_epi64(a[4], a[6]),
            _mm256_unpacklo_epi64(a[5], a[7]), _mm256_unpackhi_epi64(a[5], a[7]),
        ];
        [
            _mm256_permute2x128_si256(b[0], b[4], 0x20), _mm256_permute2x128_si256(b[1], b[5], 0x20),
            _mm256_permute2x128_si256(b[2], b[6], 0x20), _mm256_permute2x128_si256(b[3], b[7], 0x20),
            _mm256_permute2x128_si256(b[0], b[4], 0x31), _mm256_permute2x128_si256(b[1], b[5], 0x31),
            _mm256_permute2x128_si256(b[2], b[6], 0x31), _mm256_permute2x128_si256(b[3], b[7], 0x31),
        ]
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn compress8(cv: &mut [__m256i; 8], m: &[__m256i; 16], lo: __m256i, hi: __m256i, flags: u32) {
        let k = |x: u32| _mm256_set1_epi32(x as i32);
        let mut s = [
            cv[0], cv[1], cv[2], cv[3], cv[4], cv[5], cv[6], cv[7],
            k(IV[0]), k(IV[1]), k(IV[2]), k(IV[3]), lo, hi, k(BLOCK_LEN as u32), k(flags),
        ];
        for p in &SCHEDULE {
            g(&mut s, 0, 4, 8, 12, m[p[0]], m[p[1]]);
            g(&mut s, 1, 5, 9, 13, m[p[2]], m[p[3]]);
            g(&mut s, 2, 6, 10, 14, m[p[4]], m[p[5]]);
            g(&mut s, 3, 7, 11, 15, m[p[6]], m[p[7]]);
            g(&mut s, 0, 5, 10, 15, m[p[8]], m[p[9]]);
            g(&mut s, 1, 6, 11, 12, m[p[10]], m[p[11]]);
            g(&mut s, 2, 7, 8, 13, m[p[12]], m[p[13]]);
            g(&mut s, 3, 4, 9, 14, m[p[14]], m[p[15]]);
        }
        for i in 0..8 {
            cv[i] = _mm256_xor_si256(s[i], s[i + 8]);
        }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn load(b: &[u8; 32]) -> __m256i {
        // SAFETY: 32 byte leggibili, lettura non allineata.
        unsafe { _mm256_loadu_si256(b.as_ptr().cast()) }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn store(cv: [__m256i; 8]) -> [[u32; 8]; 8] {
        // SAFETY: stessa taglia, ogni valore di bit è valido.
        unsafe { core::mem::transmute(transpose(cv)) }
    }

    /// Chunk interi di fila, al massimo otto: le corsie in più ripetono l'ultimo.
    #[target_feature(enable = "avx2")]
    pub fn chunks(data: &[u8], key: &[u32; 8], counter: u64, flags: u32) -> [[u32; 8]; 8] {
        let (halves, _) = data.as_chunks::<32>();
        let last = data.len() / CHUNK_LEN - 1;
        let mut cv: [__m256i; 8] = [_mm256_setzero_si256(); 8];
        for i in 0..8 {
            cv[i] = _mm256_set1_epi32(key[i] as i32);
        }
        let mut n = [[0u32; 8]; 2];
        for i in 0..8 {
            let c = counter + i as u64;
            (n[0][i], n[1][i]) = (c as u32, (c >> 32) as u32);
        }
        // SAFETY: stessa taglia, ogni valore di bit è valido.
        let [lo, hi]: [__m256i; 2] = unsafe { core::mem::transmute(n) };
        for b in 0..16 {
            let mut m = [_mm256_setzero_si256(); 16];
            for half in 0..2 {
                let mut r = [_mm256_setzero_si256(); 8];
                for (l, x) in r.iter_mut().enumerate() {
                    *x = load(&halves[l.min(last) * CHUNK_LEN / 32 + 2 * b + half]);
                }
                m[8 * half..8 * half + 8].copy_from_slice(&transpose(r));
            }
            let f = flags | if b == 0 { CHUNK_START } else { 0 } | if b == 15 { CHUNK_END } else { 0 };
            compress8(&mut cv, &m, lo, hi, f);
        }
        store(cv)
    }

    /// I padri di `cvs` presi a coppie (al massimo otto coppie), scritti all'inizio di `cvs`.
    #[target_feature(enable = "avx2")]
    pub fn parents(cvs: &mut [[u32; 8]], key: &[u32; 8], flags: u32) {
        let n = cvs.len() / 2;
        let mut rows = [[[0u32; 8]; 8]; 2];
        for i in 0..n {
            (rows[0][i], rows[1][i]) = (cvs[2 * i], cvs[2 * i + 1]);
        }
        // SAFETY: stessa taglia, ogni valore di bit è valido.
        let [l, r]: [[__m256i; 8]; 2] = unsafe { core::mem::transmute(rows) };
        let mut m = [_mm256_setzero_si256(); 16];
        m[..8].copy_from_slice(&transpose(l));
        m[8..].copy_from_slice(&transpose(r));
        let mut cv = [_mm256_setzero_si256(); 8];
        for i in 0..8 {
            cv[i] = _mm256_set1_epi32(key[i] as i32);
        }
        let zero = _mm256_setzero_si256();
        compress8(&mut cv, &m, zero, zero, flags | PARENT);
        cvs[..n].copy_from_slice(&store(cv)[..n]);
    }

    /// Sottoalbero di `N` chunk interi (8 o 16): la sua cima.
    #[target_feature(enable = "avx2")]
    pub fn subtree<const N: usize>(data: &[u8], key: &[u32; 8], counter: u64, flags: u32) -> [u32; 8] {
        let mut v = [[0u32; 8]; N];
        for (i, c) in v.chunks_exact_mut(8).enumerate() {
            c.copy_from_slice(&chunks(&data[i * 8 * CHUNK_LEN..(i + 1) * 8 * CHUNK_LEN], key, counter + 8 * i as u64, flags));
        }
        let mut n = N;
        while n > 1 {
            n = level(&mut v[..n], key, flags);
        }
        v[0]
    }

    /// Sale di un livello: le coppie diventano padri, l'eventuale nodo spaiato sale com'è. Dà quanti ne restano.
    #[target_feature(enable = "avx2")]
    fn level(v: &mut [[u32; 8]], key: &[u32; 8], flags: u32) -> usize {
        let n = v.len();
        // Con una o due coppie otto corsie sono sprecate.
        if n < 6 {
            for i in 0..n / 2 {
                v[i] = parent(v[2 * i], v[2 * i + 1], *key, flags).chaining();
            }
        } else {
            for at in (0..n / 2).step_by(8) {
                // I padri si scrivono sempre prima dei figli ancora da leggere.
                let k = (n / 2 - at).min(8);
                parents(&mut v[2 * at..2 * (at + k)], key, flags);
                v.copy_within(2 * at..2 * at + k, at);
            }
        }
        if n % 2 == 1 {
            v[n / 2] = v[n - 1];
        }
        n.div_ceil(2)
    }

    /// Tutto l'input in una volta (da 2 a `ONE_SHOT` chunk, l'ultimo anche parziale). Poca pila: i core
    /// secondari del kernel ne hanno 16 KB.
    #[target_feature(enable = "avx2")]
    pub(super) fn whole(data: &[u8], key: &[u32; 8], flags: u32) -> Output {
        const GROUP: usize = 16 * CHUNK_LEN;
        // Le cime dei gruppi di 16 chunk che ne hanno altri dopo, poi l'ultimo gruppo.
        let mut tops = [[0u32; 8]; ONE_SHOT / 16];
        let mut n = 0;
        let groups = (data.len() - 1) / GROUP;
        while n < groups {
            tops[n] = subtree::<16>(&data[n * GROUP..(n + 1) * GROUP], key, 16 * n as u64, flags);
            n += 1;
        }
        let (tail, first) = (&data[groups * GROUP..], 16 * groups as u64);
        let mut v = [[0u32; 8]; 16];
        let full = tail.len() / CHUNK_LEN;
        for at in (0..full).step_by(8) {
            let k = (full - at).min(8);
            v[at..at + k].copy_from_slice(&chunks(&tail[at * CHUNK_LEN..(at + k) * CHUNK_LEN], key, first + at as u64, flags)[..k]);
        }
        let mut left = full;
        if tail.len() % CHUNK_LEN != 0 {
            let mut c = Chunk::new(*key, first + full as u64, flags);
            c.update(&tail[full * CHUNK_LEN..]);
            v[left] = c.output().chaining();
            left += 1;
        }
        while left > 2 {
            left = level(&mut v[..left], key, flags);
        }
        if groups > 0 {
            tops[n] = if left == 2 { parent(v[0], v[1], *key, flags).chaining() } else { v[0] };
            n += 1;
            while n > 2 {
                n = level(&mut tops[..n], key, flags);
            }
            v[..2].copy_from_slice(&tops[..2]);
        }
        parent(v[0], v[1], *key, flags)
    }
}

/// Fino a quanti chunk si fa l'impronta in un colpo solo: 128 KB, il record più comune.
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
const ONE_SHOT: usize = 128;

/// L'ordine delle parole del messaggio in ogni giro (`PERM` ripetuta).
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
const SCHEDULE: [[usize; 16]; 7] = {
    let mut s = [[0; 16]; 7];
    let mut r = 0;
    while r < 7 {
        let mut i = 0;
        while i < 16 {
            s[r][i] = if r == 0 { i } else { s[r - 1][PERM[i]] };
            i += 1;
        }
        r += 1;
    }
    s
};

/// Stato incrementale di BLAKE3.
#[derive(Clone)]
pub struct Hasher {
    chunk: Chunk,
    key: [u32; 8],
    stack: [[u32; 8]; 54],
    stack_len: usize,
    flags: u32,
}

fn key_words(k: &[u8; 32]) -> [u32; 8] {
    let mut w = [0u32; 8];
    for i in 0..8 {
        w[i] = u32::from_le_bytes([k[4 * i], k[4 * i + 1], k[4 * i + 2], k[4 * i + 3]]);
    }
    w
}

impl Hasher {
    fn with(key: [u32; 8], flags: u32) -> Self {
        Hasher { chunk: Chunk::new(key, 0, flags), key, stack: [[0; 8]; 54], stack_len: 0, flags }
    }
    pub fn new() -> Self {
        Self::with(IV, 0)
    }
    pub fn new_keyed(key: &[u8; 32]) -> Self {
        Self::with(key_words(key), KEYED_HASH)
    }
    pub fn new_derive_key(context: &str) -> Self {
        let mut h = Self::with(IV, DERIVE_KEY_CONTEXT);
        h.update(context.as_bytes());
        let mut ck = [0u8; 32];
        h.finalize_into(&mut ck);
        Self::with(key_words(&ck), DERIVE_KEY_MATERIAL)
    }
    fn push(&mut self, mut cv: [u32; 8], mut total: u64) {
        while total & 1 == 0 {
            self.stack_len -= 1;
            cv = parent(self.stack[self.stack_len], cv, self.key, self.flags).chaining();
            total >>= 1;
        }
        self.stack[self.stack_len] = cv;
        self.stack_len += 1;
    }
    pub fn update(&mut self, mut input: &[u8]) -> &mut Self {
        while !input.is_empty() {
            // Via veloce con AVX2, mai con l'ultimo chunk dell'input: sottoalberi interi di 16 o 8 chunk, o
            // qualche chunk di fila fino al prossimo multiplo di otto.
            #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
            if self.chunk.len() == 0 && input.len() > 2 * CHUNK_LEN && crate::simd::avx2() {
                let c = self.chunk.counter;
                let whole = (input.len() - 1) / CHUNK_LEN;
                let n = match (c % 16, whole) {
                    (0, 16..) => 16,
                    (0 | 8, 8..) => 8,
                    _ => whole.min(8 - (c % 8) as usize),
                };
                let (a, rest) = input.split_at(n * CHUNK_LEN);
                // SAFETY: `simd::avx2` ha controllato la CPU e il sistema.
                unsafe {
                    // Il sottoalbero conta come una foglia sola di un albero più alto.
                    match n {
                        16 => self.push(avx2::subtree::<16>(a, &self.key, c, self.flags), c / 16 + 1),
                        8 => self.push(avx2::subtree::<8>(a, &self.key, c, self.flags), c / 8 + 1),
                        _ => {
                            for (k, cv) in avx2::chunks(a, &self.key, c, self.flags)[..n].iter().enumerate() {
                                self.push(*cv, c + k as u64 + 1);
                            }
                        }
                    }
                }
                self.chunk = Chunk::new(self.key, c + n as u64, self.flags);
                input = rest;
                continue;
            }
            // Via veloce: quattro chunk interi (non gli ultimi dell'input) in parallelo con SIMD.
            #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
            if self.chunk.len() == 0 && input.len() > 4 * CHUNK_LEN {
                let c = self.chunk.counter;
                let cvs = hash4(
                    [&input[..CHUNK_LEN], &input[CHUNK_LEN..2 * CHUNK_LEN], &input[2 * CHUNK_LEN..3 * CHUNK_LEN], &input[3 * CHUNK_LEN..4 * CHUNK_LEN]],
                    &self.key,
                    c,
                    self.flags,
                );
                for (k, cv) in cvs.iter().enumerate() {
                    self.push(*cv, c + k as u64 + 1);
                }
                self.chunk = Chunk::new(self.key, c + 4, self.flags);
                input = &input[4 * CHUNK_LEN..];
                continue;
            }
            if self.chunk.len() == CHUNK_LEN {
                let cv = self.chunk.output().chaining();
                let total = self.chunk.counter + 1;
                self.push(cv, total);
                self.chunk = Chunk::new(self.key, total, self.flags);
                // Finito il chunk cominciato prima, il resto può prendere le vie veloci.
                continue;
            }
            let take = core::cmp::min(CHUNK_LEN - self.chunk.len(), input.len());
            self.chunk.update(&input[..take]);
            input = &input[take..];
        }
        self
    }
    pub fn finalize_into(&self, out: &mut [u8]) {
        let mut o = self.chunk.output();
        let mut n = self.stack_len;
        while n > 0 {
            n -= 1;
            o = parent(self.stack[n], o.chaining(), self.key, self.flags);
        }
        o.root(out);
    }
    pub fn finalize(&self) -> [u8; OUT_LEN] {
        let mut o = [0u8; OUT_LEN];
        self.finalize_into(&mut o);
        o
    }
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

pub fn hash(data: &[u8]) -> [u8; 32] {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    if data.len() > CHUNK_LEN && data.len() <= ONE_SHOT * CHUNK_LEN && crate::simd::avx2() {
        let mut out = [0u8; 32];
        // SAFETY: `simd::avx2` ha controllato la CPU e il sistema.
        unsafe { avx2::whole(data, &IV, 0) }.root(&mut out);
        return out;
    }
    Hasher::new().update(data).finalize()
}

pub fn keyed(key: &[u8; 32], data: &[u8]) -> [u8; 32] {
    Hasher::new_keyed(key).update(data).finalize()
}

pub fn derive_key(context: &str, material: &[u8]) -> [u8; 32] {
    Hasher::new_derive_key(context).update(material).finalize()
}
