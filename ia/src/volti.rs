//! Impronta di un volto: SFace (MobileFaceNet, Apache 2.0, opencv_zoo), dal file ONNX a 8 bit. I pesi si aprono in
//! virgola mobile e la rete, che è una fila di strati, gira in ordine. Due impronte si confrontano col prodotto
//! scalare (sono lunghe 1): stessa persona sopra [`STESSA`]. Il file è il nostro, preso e controllato da `scarica.sh`.
use alloc::{collections::BTreeMap, vec, vec::Vec};

/// Soglia consigliata da opencv_zoo per il coseno.
pub const STESSA: f32 = 0.363;
pub const LUNGA: usize = 128;
const SIDE: usize = 112;

/// Campi di un messaggio protobuf: (numero, intero) o (numero, byte).
fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut v = 0;
    for i in 0..10 {
        let (&c, rest) = b.split_first()?;
        *b = rest;
        v |= (c as u64 & 127) << (7 * i);
        if c < 128 {
            return Some(v);
        }
    }
    None
}
fn fields(mut b: &[u8]) -> impl Iterator<Item = (u64, u64, &[u8])> {
    core::iter::from_fn(move || {
        let key = varint(&mut b)?;
        let (mut int, mut len) = (0, 0);
        match key & 7 {
            0 => int = varint(&mut b)?,
            1 => len = 8,
            2 => len = varint(&mut b)? as usize,
            5 => len = 4,
            _ => return None,
        }
        let data = b.get(..len)?;
        b = &b[len..];
        Some((key >> 3, int, data))
    })
}
fn text(b: &[u8]) -> &str {
    core::str::from_utf8(b).unwrap_or("")
}

#[derive(Default)]
struct Raw<'a> {
    dims: Vec<usize>,
    kind: u64,
    bytes: &'a [u8],
    /// I numeri sono in `int32_data` (interi a lunghezza varia) e non in byte grezzi.
    varints: bool,
}
impl Raw<'_> {
    fn values(&self) -> Vec<f32> {
        let four = |c: &[u8]| [c[0], c[1], c[2], c[3]];
        if self.varints {
            let mut b = self.bytes;
            return core::iter::from_fn(|| varint(&mut b)).map(|v| v as i32 as f32).collect();
        }
        match self.kind {
            1 => self.bytes.chunks_exact(4).map(|c| f32::from_le_bytes(four(c))).collect(),
            2 => self.bytes.iter().map(|&v| v as f32).collect(),
            3 => self.bytes.iter().map(|&v| v as i8 as f32).collect(),
            6 => self.bytes.chunks_exact(4).map(|c| i32::from_le_bytes(four(c)) as f32).collect(),
            _ => Vec::new(),
        }
    }
}

enum Step {
    Shift(f32),
    Scale(f32),
    /// Pesi `[uscite][lato][lato][ingressi per gruppo]`.
    Conv { w: Vec<f32>, out: usize, k: usize, stride: usize, pad: usize, depth: bool },
    Norm { mul: Vec<f32>, add: Vec<f32> },
    Prelu(Vec<f32>),
    Flatten,
    /// `[uscite][ingressi]`.
    Dense { w: Vec<f32>, out: usize },
    Bias(Vec<f32>),
}

/// Un'immagine di lavoro, coi canali vicini (NHWC).
struct Map {
    side: usize,
    ch: usize,
    v: Vec<f32>,
}

pub struct Volti(Vec<Step>);

impl Volti {
    /// `None` se il file non è quello atteso.
    pub fn new(onnx: &[u8]) -> Option<Volti> {
        let graph = fields(onnx).find(|f| f.0 == 7)?.2;
        let mut tensors = BTreeMap::new();
        for (_, _, t) in fields(graph).filter(|f| f.0 == 5) {
            let (mut raw, mut name) = (Raw::default(), "");
            for (n, int, data) in fields(t) {
                match n {
                    1 if data.is_empty() => raw.dims.push(int as usize),
                    1 => {
                        let mut b = data;
                        raw.dims.extend(core::iter::from_fn(|| varint(&mut b)).map(|v| v as usize));
                    }
                    2 => raw.kind = int,
                    4 | 9 => raw.bytes = data,
                    5 => (raw.bytes, raw.varints) = (data, true),
                    8 => name = text(data),
                    _ => {}
                }
            }
            tensors.insert(name, raw);
        }
        let mut steps = Vec::new();
        for (_, _, node) in fields(graph).filter(|f| f.0 == 1) {
            let inputs: Vec<&str> = fields(node).filter(|f| f.0 == 1).map(|f| text(f.2)).collect();
            let op = text(fields(node).find(|f| f.0 == 4)?.2);
            let attr = |name: &str| -> Option<usize> {
                let a = fields(node).filter(|f| f.0 == 5).find(|a| fields(a.2).any(|f| f.0 == 1 && f.2 == name.as_bytes()))?.2;
                // Intero singolo (3) o primo di una lista (8).
                fields(a).find(|f| f.0 == 3 || f.0 == 8).map(|f| if f.2.is_empty() { f.1 as usize } else { f.2[0] as usize })
            };
            let get = |i: usize| tensors.get(inputs.get(i)?);
            let values = |i: usize| get(i).map(Raw::values);
            // Peso a 8 bit: (q - zero) · scala, con una scala per tutti o una per uscita (lungo `axis`).
            let open = |at: usize, per: &dyn Fn(usize) -> usize| -> Option<Vec<f32>> {
                let (q, s, z) = (values(at)?, values(at + 1)?, values(at + 2)?);
                if s.is_empty() || z.is_empty() {
                    return None;
                }
                Some(q.iter().enumerate().map(|(i, q)| {
                    let c = if s.len() > 1 { per(i) } else { 0 };
                    (q - z[c.min(z.len() - 1)]) * s[c.min(s.len() - 1)]
                }).collect())
            };
            let step = match op {
                "Sub" => Step::Shift(-*values(1)?.first()?),
                "Mul" => Step::Scale(*values(1)?.first()?),
                "QLinearMul" => Step::Scale(*open(3, &|_| 0)?.first()?),
                "QuantizeLinear" | "DequantizeLinear" => continue,
                "Conv" | "QLinearConv" => {
                    let at = if op == "Conv" { 1 } else { 3 };
                    let dims = &get(at)?.dims;
                    let (out, per_group, k) = (*dims.first()?, *dims.get(1)?, *dims.get(2)?);
                    let n = per_group * k * k;
                    if n == 0 {
                        return None;
                    }
                    let chw = if op == "Conv" { values(at)? } else { open(at, &|i| i / n)? };
                    let mut w = vec![0.0; chw.len()];
                    for (i, v) in chw.iter().enumerate() {
                        let (o, c, p) = (i / n, i % n / (k * k), i % (k * k));
                        w[(o * k * k + p) * per_group + c] = *v;
                    }
                    let group = attr("group").unwrap_or(1);
                    if group != 1 && (per_group != 1 || group != out) {
                        return None;
                    }
                    Step::Conv { w, out, k, stride: attr("strides").unwrap_or(1), pad: attr("pads").unwrap_or(0), depth: group != 1 }
                }
                "BatchNormalization" => {
                    let (gamma, beta, mean, var) = (values(1)?, values(2)?, values(3)?, values(4)?);
                    // Il file scrive l'epsilon come float: basta quello dei suoi due casi.
                    let eps = fields(node).filter(|f| f.0 == 5).find(|a| fields(a.2).any(|f| f.2 == b"epsilon"))?.2;
                    let eps = f32::from_le_bytes(fields(eps).find(|f| f.0 == 2)?.2.try_into().ok()?);
                    let mul: Vec<f32> = gamma.iter().zip(&var).map(|(g, v)| g / libm::sqrtf(v + eps)).collect();
                    let add = beta.iter().zip(&mean).zip(&mul).map(|((b, m), k)| b - m * k).collect();
                    Step::Norm { mul, add }
                }
                "PRelu" => Step::Prelu(values(1)?),
                "Flatten" => Step::Flatten,
                "Dropout" => continue,
                "Gemm" => {
                    let out = *get(1)?.dims.first()?;
                    steps.push(Step::Dense { w: values(1)?, out });
                    Step::Bias(values(2)?)
                }
                "QLinearMatMul" => {
                    let dims = &get(3)?.dims;
                    let (inp, out) = (*dims.first()?, *dims.get(1)?);
                    let q = open(3, &|i| i % out)?;
                    let mut w = vec![0.0; q.len()];
                    q.iter().enumerate().for_each(|(i, v)| w[(i % out) * inp + i / out] = *v);
                    Step::Dense { w, out }
                }
                "QLinearAdd" => Step::Bias(open(3, &|i| i)?),
                _ => return None,
            };
            steps.push(step);
        }
        (!steps.is_empty()).then_some(Volti(steps))
    }

    /// `px`: l'immagine intera (0xAARRGGBB, righe di `larga` punti). `(x, y, lato)`: il quadrato del volto dato dal
    /// rilevatore di Prisma; l'inquadratura che la rete si aspetta (15% più larga, un filo più in alto) si fa qui.
    /// `None` se le misure non tornano.
    pub fn impronta(&self, px: &[u32], larga: usize, x: u32, y: u32, lato: u32) -> Option<[f32; LUNGA]> {
        if lato == 0 || larga == 0 || px.is_empty() || px.len() % larga != 0 {
            return None;
        }
        let alta = px.len() / larga;
        let (lato, passo) = (lato as f32, lato as f32 * 1.15 / SIDE as f32);
        let (sx, sy) = (x as f32 - 0.075 * lato, y as f32 - 0.125 * lato);
        // Porta a 112×112 (bilineare; fuori dall'immagine vale il bordo).
        let mut v = vec![0.0; SIDE * SIDE * 3];
        for j in 0..SIDE {
            for i in 0..SIDE {
                let fx = (sx + (i as f32 + 0.5) * passo - 0.5).clamp(0.0, (larga - 1) as f32);
                let fy = (sy + (j as f32 + 0.5) * passo - 0.5).clamp(0.0, (alta - 1) as f32);
                let (x0, y0) = (fx as usize, fy as usize);
                let (x1, y1, dx, dy) = ((x0 + 1).min(larga - 1), (y0 + 1).min(alta - 1), fx - x0 as f32, fy - y0 as f32);
                for c in 0..3 {
                    let p = |x: usize, y: usize| (px[y * larga + x] >> (16 - 8 * c) & 255) as f32;
                    let (top, low) = (p(x0, y0) * (1.0 - dx) + p(x1, y0) * dx, p(x0, y1) * (1.0 - dx) + p(x1, y1) * dx);
                    v[(j * SIDE + i) * 3 + c] = top * (1.0 - dy) + low * dy;
                }
            }
        }
        let mut m = Map { side: SIDE, ch: 3, v };
        for s in &self.0 {
            match s {
                Step::Shift(a) => m.v.iter_mut().for_each(|v| *v += a),
                Step::Scale(a) => m.v.iter_mut().for_each(|v| *v *= a),
                Step::Conv { w, out, k, stride, pad, depth } => m = conv(&m, w, *out, *k, *stride, *pad, *depth),
                Step::Norm { mul, add } => {
                    for c in m.v.chunks_mut(mul.len()) {
                        c.iter_mut().zip(mul.iter().zip(add)).for_each(|(v, (k, a))| *v = *v * k + a);
                    }
                }
                Step::Prelu(slope) => {
                    for c in m.v.chunks_mut(slope.len()) {
                        c.iter_mut().zip(slope).for_each(|(v, s)| *v = if *v < 0.0 { *v * s } else { *v });
                    }
                }
                Step::Flatten => {
                    // La rete conta i canali per primi.
                    let n = m.side * m.side;
                    let mut v = vec![0.0; m.v.len()];
                    m.v.iter().enumerate().for_each(|(i, x)| v[(i % m.ch) * n + i / m.ch] = *x);
                    m = Map { side: 1, ch: v.len(), v };
                }
                Step::Dense { w, out } => {
                    if w.len() != m.v.len() * out {
                        return None;
                    }
                    let v = w.chunks(m.v.len()).map(|w| crate::model::scalar(w, &m.v)).collect();
                    m = Map { side: 1, ch: *out, v };
                }
                Step::Bias(b) => m.v.iter_mut().zip(b).for_each(|(v, b)| *v += b),
            }
        }
        let mut e: [f32; LUNGA] = m.v.as_slice().try_into().ok()?;
        let n = libm::sqrtf(e.iter().map(|v| v * v).sum::<f32>()).max(1e-9);
        e.iter_mut().for_each(|v| *v /= n);
        Some(e)
    }
}

fn conv(m: &Map, w: &[f32], out: usize, k: usize, stride: usize, pad: usize, depth: bool) -> Map {
    let side = (m.side + 2 * pad - k) / stride + 1;
    let mut v = vec![0.0; side * side * out];
    let per = if depth { 1 } else { m.ch };
    for y in 0..side {
        for x in 0..side {
            let dst = &mut v[(y * side + x) * out..][..out];
            for i in 0..k {
                let Some(sy) = (y * stride + i).checked_sub(pad).filter(|&s| s < m.side) else { continue };
                for j in 0..k {
                    let Some(sx) = (x * stride + j).checked_sub(pad).filter(|&s| s < m.side) else { continue };
                    let src = &m.v[(sy * m.side + sx) * m.ch..][..m.ch];
                    let p = i * k + j;
                    if depth {
                        for (c, d) in dst.iter_mut().enumerate() {
                            *d += src[c] * w[c * k * k + p];
                        }
                    } else {
                        for (o, d) in dst.iter_mut().enumerate() {
                            *d += crate::model::scalar(src, &w[(o * k * k + p) * per..][..per]);
                        }
                    }
                }
            }
        }
    }
    Map { side, ch: out, v }
}
