//! BLAKE3 portabile (specifica ufficiale, implementazione di riferimento): hash, hash con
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
            if self.chunk.len() == CHUNK_LEN {
                let cv = self.chunk.output().chaining();
                let total = self.chunk.counter + 1;
                self.push(cv, total);
                self.chunk = Chunk::new(self.key, total, self.flags);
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
    Hasher::new().update(data).finalize()
}

pub fn keyed(key: &[u8; 32], data: &[u8]) -> [u8; 32] {
    Hasher::new_keyed(key).update(data).finalize()
}

pub fn derive_key(context: &str, material: &[u8]) -> [u8; 32] {
    Hasher::new_derive_key(context).update(material).finalize()
}
