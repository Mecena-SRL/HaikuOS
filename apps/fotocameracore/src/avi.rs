//! AVI con MJPEG (e audio PCM, se c'è): il video che scriviamo da soli e che ogni lettore apre.
//! Ogni fotogramma è un JPEG intero (la webcam lo dà già così). I dati si accodano in memoria;
//! `fine` mette davanti le intestazioni e in fondo l'indice.
use alloc::vec::Vec;

pub struct Avi {
    w: u16,
    h: u16,
    /// Fotogrammi al secondo, come frazione.
    ritmo: (u32, u32),
    /// Audio: campioni al secondo, canali, bit.
    audio: Option<(u32, u16, u16)>,
    movi: Vec<u8>,
    idx: Vec<u8>,
    frames: u32,
    campioni: u32,
    max: u32,
}

fn put(o: &mut Vec<u8>, v: &[u32]) {
    v.iter().for_each(|x| o.extend_from_slice(&x.to_le_bytes()));
}

fn chunk(o: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    o.extend_from_slice(id);
    put(o, &[data.len() as u32]);
    o.extend_from_slice(data);
    if data.len() % 2 == 1 {
        o.push(0);
    }
}

fn list(o: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    o.extend_from_slice(b"LIST");
    put(o, &[body.len() as u32 + 4]);
    o.extend_from_slice(kind);
    o.extend_from_slice(body);
}

impl Avi {
    pub fn new(w: u16, h: u16, fps: u16, audio: Option<(u32, u16, u16)>) -> Avi {
        Avi { w, h, ritmo: (fps.max(1) as u32, 1), audio, movi: Vec::new(), idx: Vec::new(), frames: 0, campioni: 0, max: 0 }
    }

    /// Byte accodati finora (per fermarsi prima di riempire la memoria).
    pub fn len(&self) -> usize {
        self.movi.len()
    }
    pub fn is_empty(&self) -> bool {
        self.frames == 0
    }

    fn add(&mut self, id: &[u8; 4], d: &[u8], key: bool) {
        self.idx.extend_from_slice(id);
        put(&mut self.idx, &[if key { 0x10 } else { 0 }, self.movi.len() as u32 + 4, d.len() as u32]);
        chunk(&mut self.movi, id, d);
        self.max = self.max.max(d.len() as u32);
    }

    /// Un fotogramma JPEG.
    pub fn frame(&mut self, jpeg: &[u8]) {
        self.add(b"00dc", jpeg, true);
        self.frames += 1;
    }

    /// Campioni PCM intrecciati (little endian), se il file ha l'audio.
    pub fn suono(&mut self, pcm: &[u8]) {
        if let Some((_, ch, bit)) = self.audio {
            self.campioni += (pcm.len() / (ch * bit / 8).max(1) as usize) as u32;
            self.add(b"01wb", pcm, true);
        }
    }

    /// Quanto è durata la ripresa: i fotogrammi arrivati si spargono lì, esatti, così il suono resta a tempo.
    pub fn durata(&mut self, ms: u32) {
        self.ritmo = (self.frames.max(1).saturating_mul(1000), ms.max(1));
    }

    pub fn fine(self) -> Vec<u8> {
        let (w, h, (num, den)) = (self.w as u32, self.h as u32, self.ritmo);
        let us = (den as u64 * 1_000_000 / num as u64) as u32;
        let streams = 1 + self.audio.is_some() as u32;
        let mut hdrl = Vec::new();
        let mut avih = Vec::new();
        put(&mut avih, &[us, (self.max as u64 * num as u64 / den as u64) as u32, 0, 0x10, self.frames, 0, streams, self.max, w, h, 0, 0, 0, 0]);
        chunk(&mut hdrl, b"avih", &avih);
        // Video: strh + BITMAPINFOHEADER.
        let mut s = Vec::new();
        let mut strh = Vec::new();
        strh.extend_from_slice(b"vidsMJPG");
        put(&mut strh, &[0, 0, 0, den, num, 0, self.frames, self.max, u32::MAX, 0, 0, w | h << 16]);
        chunk(&mut s, b"strh", &strh);
        let mut bih = Vec::new();
        put(&mut bih, &[40, w, h, 24 << 16 | 1]);
        bih.extend_from_slice(b"MJPG");
        put(&mut bih, &[w * h * 3, 0, 0, 0, 0]);
        chunk(&mut s, b"strf", &bih);
        list(&mut hdrl, b"strl", &s);
        if let Some((hz, ch, bit)) = self.audio {
            let blocco = (ch * bit / 8) as u32;
            let mut s = Vec::new();
            let mut strh = Vec::new();
            strh.extend_from_slice(b"auds");
            put(&mut strh, &[0, 0, 0, 0, blocco, hz * blocco, 0, self.campioni, hz * blocco, u32::MAX, blocco, 0, 0]);
            chunk(&mut s, b"strh", &strh);
            let mut wf = Vec::new();
            let tag = if bit == 32 { 3u32 } else { 1 };
            put(&mut wf, &[tag | (ch as u32) << 16, hz, hz * blocco, blocco | (bit as u32) << 16]);
            wf.extend_from_slice(&[0, 0]);
            chunk(&mut s, b"strf", &wf);
            list(&mut hdrl, b"strl", &s);
        }
        let mut body = Vec::with_capacity(self.movi.len() + self.idx.len() + hdrl.len() + 64);
        body.extend_from_slice(b"AVI ");
        list(&mut body, b"hdrl", &hdrl);
        list(&mut body, b"movi", &self.movi);
        chunk(&mut body, b"idx1", &self.idx);
        let mut o = Vec::with_capacity(body.len() + 8);
        o.extend_from_slice(b"RIFF");
        put(&mut o, &[body.len() as u32]);
        o.extend_from_slice(&body);
        o
    }
}
