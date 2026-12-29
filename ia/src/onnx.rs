//! Lettore ed esecutore di reti ONNX in virgola mobile, solo le operazioni che usano i nostri modelli (OCR, ascolto).
//! I pesi a 8 bit (punto zero 0) si leggono come f32 e i prodotti si fanno in virgola mobile.
//! Tensori `[canali per primi]` in f32; anche le forme (interi piccoli) sono tensori. I lavori grossi
//! (convoluzioni e prodotti) si dividono fra i core di [`Team`].
use crate::Team;
use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};

pub(crate) fn varint(b: &mut &[u8]) -> Option<u64> {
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
/// Campi di un messaggio protobuf: (numero, intero) o (numero, byte).
pub(crate) fn fields(mut b: &[u8]) -> impl Iterator<Item = (u64, u64, &[u8])> {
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
/// Interi di un campo ripetuto, a uno a uno (`int`) o impacchettati (`data`).
fn ints(out: &mut Vec<i64>, int: u64, mut data: &[u8]) {
    if data.is_empty() {
        out.push(int as i64);
    } else {
        out.extend(core::iter::from_fn(|| varint(&mut data)).map(|v| v as i64));
    }
}
pub(crate) fn text(b: &[u8]) -> &str {
    core::str::from_utf8(b).unwrap_or("")
}

#[derive(Clone, Debug, Default)]
pub struct Tensor {
    pub dims: Vec<usize>,
    pub v: Vec<f32>,
}
impl Tensor {
    pub fn new(dims: &[usize], v: Vec<f32>) -> Tensor {
        Tensor { dims: dims.to_vec(), v }
    }
}

fn tensor(t: &[u8]) -> Option<(&str, Tensor)> {
    let (mut name, mut dims, mut kind, mut raw, mut wide) = ("", Vec::new(), 0, &[][..], Vec::new());
    let mut floats = &[][..];
    for (n, int, data) in fields(t) {
        match n {
            1 => ints(&mut dims, int, data),
            2 => kind = int,
            4 => floats = data,
            5 | 7 => ints(&mut wide, int, data),
            8 => name = text(data),
            9 => raw = data,
            _ => {}
        }
    }
    let raw = if raw.is_empty() { floats } else { raw };
    let v = if !wide.is_empty() {
        wide.iter().map(|&v| v as f32).collect()
    } else if kind == 7 {
        raw.chunks_exact(8).map(|c| i64::from_le_bytes(c.try_into().unwrap_or_default()) as f32).collect()
    } else if kind == 6 {
        raw.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32).collect()
    } else if kind == 1 {
        raw.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
    } else if kind == 2 || kind == 9 {
        raw.iter().map(|&b| b as f32).collect()
    } else if kind == 3 {
        raw.iter().map(|&b| b as i8 as f32).collect()
    } else {
        return None;
    };
    Some((name, Tensor { dims: dims.iter().map(|&d| d as usize).collect(), v }))
}

#[derive(Default)]
struct Attr {
    ints: Vec<i64>,
    float: f32,
    same: bool,
}

struct Node<'a> {
    op: &'a str,
    inputs: Vec<usize>,
    output: usize,
    attr: BTreeMap<&'a str, Attr>,
}
impl Node<'_> {
    fn ints(&self, k: &str) -> &[i64] {
        self.attr.get(k).map_or(&[], |a| &a.ints)
    }
    fn int(&self, k: &str, or: i64) -> i64 {
        self.ints(k).first().copied().unwrap_or(or)
    }
}

pub struct Net<'a> {
    nodes: Vec<Node<'a>>,
    /// Pesi e costanti, per numero di valore.
    fixed: Vec<Option<Box<Tensor>>>,
    /// Quanti nodi leggono ogni valore: all'ultimo si libera.
    uses: Vec<u32>,
    /// Gli ingressi veri (quelli dichiarati che non sono pesi), coi nomi.
    inputs: Vec<(&'a str, usize)>,
    output: usize,
}

impl<'a> Net<'a> {
    pub fn new(onnx: &'a [u8]) -> Option<Net<'a>> {
        let graph = fields(onnx).find(|f| f.0 == 7)?.2;
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();
        let mut fixed: Vec<Option<Box<Tensor>>> = Vec::new();
        fn id<'n>(names: &mut BTreeMap<&'n str, usize>, fixed: &mut Vec<Option<Box<Tensor>>>, n: &'n str) -> usize {
            *names.entry(n).or_insert_with(|| {
                fixed.push(None);
                fixed.len() - 1
            })
        }
        for (_, _, t) in fields(graph).filter(|f| f.0 == 5) {
            let (name, t) = tensor(t)?;
            let i = id(&mut names, &mut fixed, name);
            fixed[i] = Some(Box::new(t));
        }
        let mut nodes = Vec::new();
        for (_, _, n) in fields(graph).filter(|f| f.0 == 1) {
            let (mut op, mut inputs, mut output, mut attr) = ("", Vec::new(), None, BTreeMap::new());
            let mut extra = Vec::new();
            for (k, _, data) in fields(n) {
                match k {
                    1 => inputs.push(id(&mut names, &mut fixed, text(data))),
                    2 if output.is_none() => output = Some(id(&mut names, &mut fixed, text(data))),
                    // Di `DynamicQuantizeLinear` non si quantizza niente: scala 1 e zero 0.
                    2 => extra.push(id(&mut names, &mut fixed, text(data))),
                    4 => op = text(data),
                    5 => {
                        let (mut name, mut a, mut value) = ("", Attr::default(), None::<Tensor>);
                        for (k, int, data) in fields(data) {
                            match k {
                                1 => name = text(data),
                                2 => a.float = f32::from_le_bytes(data.try_into().ok()?),
                                3 | 8 => ints(&mut a.ints, int, data),
                                4 => a.same = data.starts_with(b"SAME"),
                                5 => value = Some(tensor(data)?.1),
                                _ => {}
                            }
                        }
                        // Una costante è un valore fisso, non un nodo; in `ConstantOfShape` è il riempimento.
                        match (value, output) {
                            (Some(v), Some(o)) if op == "Constant" => fixed[o] = Some(Box::new(v)),
                            (Some(v), _) => a.float = *v.v.first()?,
                            _ => {}
                        }
                        attr.insert(name, a);
                    }
                    _ => {}
                }
            }
            if op == "DynamicQuantizeLinear" {
                for (i, v) in extra.into_iter().zip([1.0, 0.0]) {
                    fixed[i] = Some(Box::new(Tensor::new(&[], vec![v])));
                }
            }
            if op != "Constant" {
                nodes.push(Node { op, inputs, output: output?, attr });
            }
        }
        let value = |k: u64| Some(text(fields(fields(graph).find(|f| f.0 == k)?.2).find(|f| f.0 == 1)?.2));
        let inputs: Vec<(&str, usize)> = fields(graph)
            .filter(|f| f.0 == 11)
            .filter_map(|v| {
                let name = text(fields(v.2).find(|f| f.0 == 1)?.2);
                Some((name, *names.get(name)?))
            })
            .filter(|&(_, i)| fixed[i].is_none())
            .collect();
        let output = *names.get(value(12)?)?;
        let mut uses = vec![0; fixed.len()];
        nodes.iter().for_each(|n| n.inputs.iter().for_each(|&i| uses[i] += 1));
        uses[output] += 1;
        Some(Net { nodes, fixed, uses, inputs, output })
    }

    /// `None` se un'operazione o una forma non tornano.
    pub fn run(&self, input: Tensor, team: &dyn Team) -> Option<Tensor> {
        let mut live: Vec<Option<Tensor>> = self.fixed.iter().map(|_| None).collect();
        let mut left = self.uses.clone();
        live[self.inputs.first()?.1] = Some(input);
        for n in &self.nodes {
            let out = {
                let arg = |i: usize| -> Option<&Tensor> {
                    let at = *n.inputs.get(i)?;
                    self.fixed[at].as_deref().or(live[at].as_ref())
                };
                step(n, &arg, team)?
            };
            live[n.output] = Some(out);
            for &i in &n.inputs {
                left[i] -= 1;
                if left[i] == 0 {
                    live[i] = None;
                }
            }
        }
        live[self.output].take()
    }

    /// Un passo di un decodificatore: `passo` cambia a ogni chiamata, `fermo` no. Ciò che dipende solo da `fermo` e
    /// dai pesi si calcola la prima volta e resta in `memo` (vuoto all'inizio). Se l'uscita è un `MatMul` si calcola
    /// solo l'ultima riga: basta il prossimo pezzo di parola.
    pub fn next(&self, passo: (&str, Tensor), fermo: (&str, &Tensor), memo: &mut Vec<Option<Tensor>>, team: &dyn Team) -> Option<Tensor> {
        let at = |name: &str| self.inputs.iter().find(|i| i.0 == name).map(|i| i.1);
        let mut moves = vec![false; self.fixed.len()];
        moves[at(passo.0)?] = true;
        for n in &self.nodes {
            moves[n.output] = n.inputs.iter().any(|&i| moves[i]);
        }
        if memo.is_empty() {
            memo.resize_with(self.fixed.len(), || None);
            memo[at(fermo.0)?] = Some(fermo.1.clone());
        }
        let mut live: Vec<Option<Tensor>> = self.fixed.iter().map(|_| None).collect();
        let mut left = self.uses.clone();
        live[at(passo.0)?] = Some(passo.1);
        for n in &self.nodes {
            if !moves[n.output] && memo[n.output].is_some() {
                continue;
            }
            let out = {
                let arg = |i: usize| -> Option<&Tensor> {
                    let at = *n.inputs.get(i)?;
                    self.fixed[at].as_deref().or(live[at].as_ref()).or(memo[at].as_ref())
                };
                if n.output == self.output && n.op == "MatMul" {
                    let x = arg(0)?;
                    let m = *x.dims.last()?;
                    matmul(&Tensor::new(&[1, m], x.v.get(x.v.len().checked_sub(m)?..)?.to_vec()), arg(1)?, team)?
                } else {
                    step(n, &arg, team)?
                }
            };
            if moves[n.output] {
                live[n.output] = Some(out);
                for &i in &n.inputs {
                    left[i] -= 1;
                    if left[i] == 0 {
                        live[i] = None;
                    }
                }
            } else {
                memo[n.output] = Some(out);
            }
        }
        live[self.output].take()
    }
}

/// Puntatore d'uscita diviso in pezzi disgiunti fra i core.
#[derive(Clone, Copy)]
struct Out(*mut f32);
// SAFETY: ogni lavoro scrive solo il suo pezzo.
unsafe impl Send for Out {}
unsafe impl Sync for Out {}
impl Out {
    /// # Safety
    /// `[at, at + n)` è di questo solo lavoro.
    unsafe fn slice<'a>(self, at: usize, n: usize) -> &'a mut [f32] {
        core::slice::from_raw_parts_mut(self.0.add(at), n)
    }
}
/// `out` diviso in `parts` pezzi di `len`, ognuno a un core.
fn split(team: &dyn Team, out: &mut [f32], len: usize, f: &(dyn Fn(usize, &mut [f32]) + Sync)) {
    let p = Out(out.as_mut_ptr());
    let parts = out.len().checked_div(len).unwrap_or(0);
    // SAFETY: i pezzi non si toccano.
    team.each(parts, &|i| f(i, unsafe { p.slice(i * len, len) }));
}

#[inline(always)]
fn axpy_any(y: &mut [f32], a: f32, x: &[f32]) {
    y.iter_mut().zip(x).for_each(|(y, x)| *y += a * x);
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn axpy_avx2(y: &mut [f32], a: f32, x: &[f32]) {
    axpy_any(y, a, x)
}
/// `y += a · x`.
fn axpy(y: &mut [f32], a: f32, x: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    if haiku_gpu::jit::Level::here() >= haiku_gpu::jit::Level::Avx2 {
        // SAFETY: il processore ha AVX2 e FMA.
        return unsafe { axpy_avx2(y, a, x) };
    }
    axpy_any(y, a, x)
}

/// `y += a[0]·x0 + … + a[3]·x3`, con `x` le quattro righe di seguito: un quarto delle riletture di `y`.
#[inline(always)]
fn axpy4_any(y: &mut [f32], a: [f32; 4], x: &[f32]) {
    let n = y.len();
    let (x0, x) = x.split_at(n);
    let (x1, x) = x.split_at(n);
    let (x2, x3) = x.split_at(n);
    for ((((y, x0), x1), x2), x3) in y.iter_mut().zip(x0).zip(x1).zip(x2).zip(&x3[..n]) {
        *y += a[0] * x0 + a[1] * x1 + a[2] * x2 + a[3] * x3;
    }
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn axpy4_avx2(y: &mut [f32], a: [f32; 4], x: &[f32]) {
    axpy4_any(y, a, x)
}
fn axpy4(y: &mut [f32], a: [f32; 4], x: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    if haiku_gpu::jit::Level::here() >= haiku_gpu::jit::Level::Avx2 {
        // SAFETY: il processore ha AVX2 e FMA.
        return unsafe { axpy4_avx2(y, a, x) };
    }
    axpy4_any(y, a, x)
}

/// `e^x` per `x ≤ 0` (errore relativo 1e-5), senza chiamate: il ciclo si vettorizza.
#[inline(always)]
fn exp(x: f32) -> f32 {
    let x = x.max(-87.0) * core::f32::consts::LOG2_E;
    // La parte intera (per difetto: `x` non è positivo) va nell'esponente.
    let i = x as i32 - 1;
    let f = x - i as f32;
    let p = 1.0 + f * (0.693_153 + f * (0.240_153_6 + f * (0.055_826_3 + f * (0.008_989_3 + f * 0.001_877_6))));
    p * f32::from_bits(((i + 127) as u32) << 23)
}
#[inline(always)]
fn softmax_any(v: &mut [f32]) {
    let top = v.iter().copied().fold(f32::MIN, f32::max);
    v.iter_mut().for_each(|v| *v = exp(*v - top));
    let k = 1.0 / v.iter().sum::<f32>();
    v.iter_mut().for_each(|v| *v *= k);
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn softmax_avx2(v: &mut [f32]) {
    softmax_any(v)
}
/// Softmax di una riga, sul posto.
fn softmax(v: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    if haiku_gpu::jit::Level::here() >= haiku_gpu::jit::Level::Avx2 {
        // SAFETY: il processore ha AVX2 e FMA.
        return unsafe { softmax_avx2(v) };
    }
    softmax_any(v)
}

struct Window {
    stride: [usize; 2],
    dil: [usize; 2],
    pad: [usize; 2],
    out: [usize; 2],
}
fn window(n: &Node, k: [usize; 2], size: [usize; 2]) -> Option<Window> {
    let two = |v: &[i64], or: i64| [*v.first().unwrap_or(&or) as usize, *v.get(1).unwrap_or(&or) as usize];
    let (stride, dil) = (two(n.ints("strides"), 1), two(n.ints("dilations"), 1));
    let mut pad = two(n.ints("pads"), 0);
    let mut out = [0; 2];
    for a in 0..2 {
        let span = dil[a] * (k[a] - 1) + 1;
        if n.attr.get("auto_pad").is_some_and(|a| a.same) {
            out[a] = size[a].div_ceil(stride[a]);
            pad[a] = ((out[a] - 1) * stride[a] + span).saturating_sub(size[a]) / 2;
        } else {
            out[a] = (size[a] + 2 * pad[a]).checked_sub(span)? / stride[a] + 1;
        }
    }
    Some(Window { stride, dil, pad, out })
}
/// Gli x d'uscita per cui l'ingresso `x·stride + off − pad` sta dentro `w`.
fn inside(w: usize, out: usize, stride: usize, off: usize, pad: usize) -> (usize, usize) {
    let lo = pad.saturating_sub(off).div_ceil(stride);
    let hi = (w + pad).saturating_sub(off).div_ceil(stride).min(out);
    (lo.min(hi), hi)
}

fn conv(n: &Node, x: &Tensor, w: &Tensor, bias: Option<&Tensor>, team: &dyn Team) -> Option<Tensor> {
    // A una dimensione (il suono) è come un'immagine alta una riga.
    let line = x.dims.len() == 3;
    let (b, c, h, wd) = match *x.dims.as_slice() {
        [b, c, w] => (b, c, 1, w),
        [b, c, h, w] => (b, c, h, w),
        _ => return None,
    };
    let (oc, per, kh, kw) = match *w.dims.as_slice() {
        [o, p, k] => (o, p, 1, k),
        [o, p, kh, kw] => (o, p, kh, kw),
        _ => return None,
    };
    let group = n.int("group", 1) as usize;
    if per * group != c || oc % group != 0 {
        return None;
    }
    let win = if line {
        let (s, d, p) = (n.int("strides", 1) as usize, n.int("dilations", 1) as usize, n.int("pads", 0) as usize);
        Window { stride: [1, s], dil: [1, d], pad: [0, p], out: [1, (wd + 2 * p).checked_sub(d * (kw - 1) + 1)? / s + 1] }
    } else {
        window(n, [kh, kw], [h, wd])?
    };
    let [oh, ow] = win.out;
    let mut y = vec![0.0; b * oc * oh * ow];
    split(team, &mut y, oh * ow, &|j, y| {
        let (bi, o) = (j / oc, j % oc);
        let first = (o / (oc / group)) * per;
        for ic in 0..per {
            let plane = &x.v[(bi * c + first + ic) * h * wd..][..h * wd];
            for i in 0..kh {
                for k in 0..kw {
                    let a = w.v[((o * per + ic) * kh + i) * kw + k];
                    let (x0, x1) = inside(wd, ow, win.stride[1], k * win.dil[1], win.pad[1]);
                    let (y0, y1) = inside(h, oh, win.stride[0], i * win.dil[0], win.pad[0]);
                    for oy in y0..y1 {
                        let row = &plane[(oy * win.stride[0] + i * win.dil[0] - win.pad[0]) * wd..][..wd];
                        let dst = &mut y[oy * ow + x0..oy * ow + x1];
                        if x1 > x0 {
                            let at = x0 * win.stride[1] + k * win.dil[1] - win.pad[1];
                            if win.stride[1] == 1 {
                                axpy(dst, a, &row[at..]);
                            } else {
                                dst.iter_mut().zip(row[at..].iter().step_by(win.stride[1])).for_each(|(d, v)| *d += a * v);
                            }
                        }
                    }
                }
            }
        }
        if let Some(bias) = bias {
            y.iter_mut().for_each(|v| *v += bias.v[o]);
        }
    });
    let dims: &[usize] = if line { &[b, oc, ow] } else { &[b, oc, oh, ow] };
    Some(Tensor::new(dims, y))
}

/// Convoluzione trasposta senza gruppi né margini (la testa del rilevatore).
fn conv_transpose(n: &Node, x: &Tensor, w: &Tensor, bias: Option<&Tensor>, team: &dyn Team) -> Option<Tensor> {
    let [b, c, h, wd] = *x.dims.as_slice() else { return None };
    let [ic, oc, kh, kw] = *w.dims.as_slice() else { return None };
    let s = [n.int("strides", 1) as usize, *n.ints("strides").get(1).unwrap_or(&1) as usize];
    if ic != c || n.int("group", 1) != 1 || n.ints("pads").iter().any(|&p| p != 0) {
        return None;
    }
    let (oh, ow) = ((h - 1) * s[0] + kh, (wd - 1) * s[1] + kw);
    let mut y = vec![0.0; b * oc * oh * ow];
    split(team, &mut y, oh * ow, &|j, y| {
        let (bi, o) = (j / oc, j % oc);
        for i in 0..ic {
            let plane = &x.v[(bi * c + i) * h * wd..][..h * wd];
            for p in 0..kh * kw {
                let a = w.v[(i * oc + o) * kh * kw + p];
                for r in 0..h {
                    let dst = &mut y[(r * s[0] + p / kw) * ow + p % kw..];
                    dst.iter_mut().step_by(s[1]).zip(&plane[r * wd..][..wd]).for_each(|(d, v)| *d += a * v);
                }
            }
        }
        if let Some(bias) = bias {
            y.iter_mut().for_each(|v| *v += bias.v[o]);
        }
    });
    Some(Tensor::new(&[b, oc, oh, ow], y))
}

fn pool(n: &Node, x: &Tensor, max: bool) -> Option<Tensor> {
    let [b, c, h, w] = *x.dims.as_slice() else { return None };
    let k = n.ints("kernel_shape");
    let k = [*k.first()? as usize, *k.get(1)? as usize];
    let win = window(n, k, [h, w])?;
    let [oh, ow] = win.out;
    let mut y = Vec::with_capacity(b * c * oh * ow);
    for plane in x.v.chunks(h * w) {
        for oy in 0..oh {
            for ox in 0..ow {
                let (mut best, mut sum, mut count) = (f32::MIN, 0.0, 0);
                for i in 0..k[0] {
                    let Some(r) = (oy * win.stride[0] + i).checked_sub(win.pad[0]).filter(|&r| r < h) else { continue };
                    for j in 0..k[1] {
                        let Some(q) = (ox * win.stride[1] + j).checked_sub(win.pad[1]).filter(|&q| q < w) else { continue };
                        let v = plane[r * w + q];
                        (best, sum, count) = (best.max(v), sum + v, count + 1);
                    }
                }
                y.push(if max { best } else { sum / count.max(1) as f32 });
            }
        }
    }
    Some(Tensor::new(&[b, c, oh, ow], y))
}

fn strides(dims: &[usize]) -> Vec<usize> {
    let mut s = vec![1; dims.len()];
    for i in (0..dims.len().saturating_sub(1)).rev() {
        s[i] = s[i + 1] * dims[i + 1];
    }
    s
}

/// Operazione fra due tensori con le forme allargate come in NumPy.
fn binary(a: &Tensor, b: &Tensor, f: impl Fn(f32, f32) -> f32) -> Option<Tensor> {
    if a.dims == b.dims {
        return Some(Tensor::new(&a.dims, a.v.iter().zip(&b.v).map(|(&a, &b)| f(a, b)).collect()));
    }
    if b.v.len() == 1 && b.dims.len() <= a.dims.len() {
        return Some(Tensor::new(&a.dims, a.v.iter().map(|&x| f(x, b.v[0])).collect()));
    }
    let rank = a.dims.len().max(b.dims.len());
    let full = |t: &Tensor| {
        let mut d = vec![1; rank - t.dims.len()];
        d.extend(&t.dims);
        d
    };
    let (da, db) = (full(a), full(b));
    let dims: Vec<usize> = da.iter().zip(&db).map(|(&x, &y)| if x == 1 { Some(y) } else { (y == 1 || x == y).then_some(x) }).collect::<Option<_>>()?;
    let (sa, sb) = (strides(&da), strides(&db));
    let step = |d: &[usize], s: &[usize]| d.iter().zip(s).map(|(&d, &s)| if d == 1 { 0 } else { s }).collect::<Vec<_>>();
    let (sa, sb) = (step(&da, &sa), step(&db, &sb));
    let total = dims.iter().product();
    let mut v = Vec::with_capacity(total);
    let mut at = vec![0; rank];
    let (mut i, mut j) = (0, 0);
    for _ in 0..total {
        v.push(f(a.v[i], b.v[j]));
        for d in (0..rank).rev() {
            at[d] += 1;
            i += sa[d];
            j += sb[d];
            if at[d] < dims[d] {
                break;
            }
            i -= sa[d] * dims[d];
            j -= sb[d] * dims[d];
            at[d] = 0;
        }
    }
    Some(Tensor::new(&dims, v))
}

fn matmul(a: &Tensor, b: &Tensor, team: &dyn Team) -> Option<Tensor> {
    let (ra, rb) = (a.dims.len(), b.dims.len());
    if ra < 2 || rb < 2 {
        return None;
    }
    let (n, m, m2, p) = (a.dims[ra - 2], a.dims[ra - 1], b.dims[rb - 2], b.dims[rb - 1]);
    // Le dimensioni davanti: uguali, o quelle di `b` assenti (un peso).
    let (lead_a, lead_b) = (&a.dims[..ra - 2], &b.dims[..rb - 2]);
    if m != m2 || !(lead_b.is_empty() || lead_a == lead_b) {
        return None;
    }
    let count: usize = lead_a.iter().product();
    let mut y = vec![0.0; count * n * p];
    split(team, &mut y, p, &|j, row| {
        let (g, r) = (j / n, j % n);
        let w = if lead_b.is_empty() { &b.v[..] } else { &b.v[g * m * p..][..m * p] };
        let x = &a.v[(g * n + r) * m..][..m];
        for (k, x) in x.chunks_exact(4).enumerate() {
            axpy4(row, [x[0], x[1], x[2], x[3]], &w[4 * k * p..][..4 * p]);
        }
        for k in m - m % 4..m {
            axpy(row, x[k], &w[k * p..][..p]);
        }
    });
    let mut dims = lead_a.to_vec();
    dims.extend([n, p]);
    Some(Tensor::new(&dims, y))
}

fn transpose(x: &Tensor, perm: &[usize]) -> Tensor {
    let dims: Vec<usize> = perm.iter().map(|&p| x.dims[p]).collect();
    let s = strides(&x.dims);
    let s: Vec<usize> = perm.iter().map(|&p| s[p]).collect();
    let mut v = Vec::with_capacity(x.v.len());
    let mut at = vec![0; dims.len()];
    let mut i = 0;
    for _ in 0..x.v.len() {
        v.push(x.v[i]);
        for d in (0..dims.len()).rev() {
            at[d] += 1;
            i += s[d];
            if at[d] < dims[d] {
                break;
            }
            i -= s[d] * dims[d];
            at[d] = 0;
        }
    }
    Tensor { dims, v }
}

/// Indice d'asse, anche contato dal fondo.
fn axis(a: f32, rank: usize) -> Option<usize> {
    let a = a as i64;
    let a = if a < 0 { a + rank as i64 } else { a };
    (0..rank as i64).contains(&a).then_some(a as usize)
}

fn step<'t>(n: &Node, arg: &dyn Fn(usize) -> Option<&'t Tensor>, team: &dyn Team) -> Option<Tensor> {
    let x = arg(0)?;
    let map = |f: &dyn Fn(f32) -> f32| Some(Tensor::new(&x.dims, x.v.iter().map(|&v| f(v)).collect()));
    match n.op {
        "Identity" | "DynamicQuantizeLinear" => Some(x.clone()),
        "MatMulInteger" | "ConvInteger" => {
            // Solo pesi e ingressi con punto zero 0.
            if (2..4).any(|i| arg(i).is_some_and(|z| z.v.iter().any(|&z| z != 0.0))) {
                return None;
            }
            if n.op == "MatMulInteger" {
                matmul(x, arg(1)?, team)
            } else {
                conv(n, x, arg(1)?, None, team)
            }
        }
        "DequantizeLinear" => {
            let (scale, zero) = (arg(1)?, arg(2));
            if scale.v.len() != 1 || zero.is_some_and(|z| z.v.len() != 1) {
                return None;
            }
            let (k, z) = (scale.v[0], zero.map_or(0.0, |z| z.v[0]));
            map(&|v| (v - z) * k)
        }
        "Cast" => match n.int("to", 1) {
            1 => Some(x.clone()),
            9 => map(&|v| (v != 0.0) as u8 as f32),
            _ => map(&libm::truncf),
        },
        "Equal" => binary(x, arg(1)?, |a, b| (a == b) as u8 as f32),
        "Less" => binary(x, arg(1)?, |a, b| (a < b) as u8 as f32),
        "Where" => {
            // NaN segna «prendi il secondo».
            let t = binary(x, arg(1)?, |c, a| if c != 0.0 { a } else { f32::NAN })?;
            binary(&t, arg(2)?, |t, b| if t.is_nan() { b } else { t })
        }
        "Range" => {
            let (end, delta) = (arg(1)?.v[0], arg(2)?.v[0]);
            let count = libm::ceilf((end - x.v[0]) / delta).max(0.0) as usize;
            Some(Tensor::new(&[count], (0..count).map(|i| x.v[0] + i as f32 * delta).collect()))
        }
        "ConstantOfShape" => {
            let dims: Vec<usize> = x.v.iter().map(|&d| d as usize).collect();
            let v = vec![n.attr.get("value").map_or(0.0, |a| a.float); dims.iter().product()];
            Some(Tensor { dims, v })
        }
        "Expand" => {
            let dims: Vec<usize> = arg(1)?.v.iter().map(|&d| d as usize).collect();
            let like = Tensor { v: vec![0.0; dims.iter().product()], dims };
            binary(x, &like, |a, _| a)
        }
        "Gather" => {
            let index = arg(1)?;
            let a = axis(n.int("axis", 0) as f32, x.dims.len())?;
            let (outer, len): (usize, usize) = (x.dims[..a].iter().product(), x.dims[a]);
            let inner: usize = x.dims[a + 1..].iter().product();
            let mut v = Vec::with_capacity(outer * index.v.len() * inner);
            for o in 0..outer {
                for &i in &index.v {
                    let i = if i < 0.0 { len.checked_sub(-i as usize)? } else { i as usize };
                    if i >= len {
                        return None;
                    }
                    v.extend_from_slice(&x.v[(o * len + i) * inner..][..inner]);
                }
            }
            let mut dims = x.dims[..a].to_vec();
            dims.extend(&index.dims);
            dims.extend(&x.dims[a + 1..]);
            Some(Tensor { dims, v })
        }
        "Relu" => map(&|v| v.max(0.0)),
        "Sigmoid" => map(&|v| 1.0 / (1.0 + libm::expf(-v))),
        "HardSigmoid" => {
            let (a, b) = (n.attr.get("alpha").map_or(0.2, |a| a.float), n.attr.get("beta").map_or(0.5, |a| a.float));
            map(&|v| (a * v + b).clamp(0.0, 1.0))
        }
        "Erf" => map(&|v| libm::erff(v)),
        "Sqrt" => map(&|v| libm::sqrtf(v)),
        "Add" => binary(x, arg(1)?, |a, b| a + b),
        "Sub" => binary(x, arg(1)?, |a, b| a - b),
        "Mul" => binary(x, arg(1)?, |a, b| a * b),
        "Div" => binary(x, arg(1)?, |a, b| a / b),
        "Pow" => binary(x, arg(1)?, libm::powf),
        "Conv" => conv(n, x, arg(1)?, arg(2), team),
        "ConvTranspose" => conv_transpose(n, x, arg(1)?, arg(2), team),
        "MaxPool" => pool(n, x, true),
        "AveragePool" => pool(n, x, false),
        "MatMul" => matmul(x, arg(1)?, team),
        "BatchNormalization" => {
            let (gamma, beta, mean, var) = (arg(1)?, arg(2)?, arg(3)?, arg(4)?);
            let eps = n.attr.get("epsilon").map_or(1e-5, |a| a.float);
            let c = *x.dims.get(1)?;
            let size = x.v.len() / x.dims[0] / c;
            let mut v = x.v.clone();
            for (i, plane) in v.chunks_mut(size).enumerate() {
                let i = i % c;
                let k = gamma.v[i] / libm::sqrtf(var.v[i] + eps);
                plane.iter_mut().for_each(|v| *v = (*v - mean.v[i]) * k + beta.v[i]);
            }
            Some(Tensor::new(&x.dims, v))
        }
        "GlobalAveragePool" | "ReduceMean" => {
            let rank = x.dims.len();
            let mut over = vec![false; rank];
            if n.op == "GlobalAveragePool" {
                over.iter_mut().skip(2).for_each(|o| *o = true);
            } else {
                for &a in n.ints("axes") {
                    over[axis(a as f32, rank)?] = true;
                }
            }
            let kept: Vec<usize> = x.dims.iter().zip(&over).map(|(&d, &o)| if o { 1 } else { d }).collect();
            let s: Vec<usize> = strides(&kept).iter().zip(&over).map(|(&s, &o)| if o { 0 } else { s }).collect();
            let mut v = vec![0.0; kept.iter().product()];
            let mut at = vec![0; rank];
            let mut i = 0;
            for &val in &x.v {
                v[i] += val;
                for d in (0..rank).rev() {
                    at[d] += 1;
                    i += s[d];
                    if at[d] < x.dims[d] {
                        break;
                    }
                    i -= s[d] * x.dims[d];
                    at[d] = 0;
                }
            }
            let k = v.len() as f32 / x.v.len() as f32;
            v.iter_mut().for_each(|v| *v *= k);
            let dims = if n.int("keepdims", 1) != 0 { kept } else { x.dims.iter().zip(&over).filter(|(_, &o)| !o).map(|(&d, _)| d).collect() };
            Some(Tensor::new(&dims, v))
        }
        "Resize" => {
            // Solo ingrandimento «al più vicino» con scale intere, come nel rilevatore.
            let [b, c, h, w] = *x.dims.as_slice() else { return None };
            let (scales, sizes) = (arg(2).filter(|t| t.v.len() == 4), arg(3).filter(|t| t.v.len() == 4));
            let (oh, ow) = match (scales, sizes) {
                (Some(s), _) => ((h as f32 * s.v[2]) as usize, (w as f32 * s.v[3]) as usize),
                (_, Some(s)) => (s.v[2] as usize, s.v[3] as usize),
                _ => return None,
            };
            let mut v = Vec::with_capacity(b * c * oh * ow);
            for plane in x.v.chunks(h * w) {
                for y in 0..oh {
                    let row = &plane[y * h / oh * w..][..w];
                    v.extend((0..ow).map(|x| row[x * w / ow]));
                }
            }
            Some(Tensor::new(&[b, c, oh, ow], v))
        }
        "Softmax" => {
            let a = axis(n.int("axis", -1) as f32, x.dims.len())?;
            let (len, inner) = (x.dims[a], strides(&x.dims)[a]);
            let mut v = x.v.clone();
            if inner == 1 {
                split(team, &mut v, len, &|_, row| softmax(row));
            } else {
                let mut row = vec![0.0; len];
                for block in v.chunks_mut(len * inner) {
                    for i in 0..inner {
                        row.iter_mut().enumerate().for_each(|(k, r)| *r = block[k * inner + i]);
                        softmax(&mut row);
                        row.iter().enumerate().for_each(|(k, &r)| block[k * inner + i] = r);
                    }
                }
            }
            Some(Tensor::new(&x.dims, v))
        }
        "Concat" => {
            let a = axis(n.int("axis", 0) as f32, x.dims.len())?;
            let parts: Vec<&Tensor> = (0..n.inputs.len()).map(arg).collect::<Option<_>>()?;
            let outer: usize = x.dims[..a].iter().product();
            let mut dims = x.dims.clone();
            dims[a] = parts.iter().map(|p| p.dims[a]).sum();
            let mut v = Vec::with_capacity(dims.iter().product());
            for i in 0..outer {
                for p in &parts {
                    let len = p.v.len() / outer;
                    v.extend_from_slice(&p.v[i * len..][..len]);
                }
            }
            Some(Tensor::new(&dims, v))
        }
        "Transpose" => {
            let mut perm: Vec<usize> = n.ints("perm").iter().map(|&p| p as usize).collect();
            if perm.is_empty() {
                perm = (0..x.dims.len()).rev().collect();
            }
            (perm.len() == x.dims.len()).then(|| transpose(x, &perm))
        }
        "Shape" => Some(Tensor::new(&[x.dims.len()], x.dims.iter().map(|&d| d as f32).collect())),
        "Reshape" => {
            let want = arg(1)?;
            let mut dims: Vec<usize> = want.v.iter().enumerate().map(|(i, &d)| if d == 0.0 { x.dims.get(i).copied().unwrap_or(0) } else if d < 0.0 { 1 } else { d as usize }).collect();
            if let Some(i) = want.v.iter().position(|&d| d < 0.0) {
                dims[i] = x.v.len() / dims.iter().product::<usize>().max(1);
            }
            (dims.iter().product::<usize>() == x.v.len()).then(|| Tensor::new(&dims, x.v.clone()))
        }
        "Squeeze" | "Unsqueeze" => {
            let axes: Vec<f32> = arg(1).map_or_else(|| n.ints("axes").iter().map(|&a| a as f32).collect(), |t| t.v.clone());
            let mut dims = x.dims.clone();
            if n.op == "Squeeze" {
                let drop: Vec<usize> = axes.iter().map(|&a| axis(a, x.dims.len())).collect::<Option<_>>()?;
                dims = x.dims.iter().enumerate().filter(|(i, &d)| if drop.is_empty() { d != 1 } else { !drop.contains(i) }).map(|(_, &d)| d).collect();
            } else {
                let rank = dims.len() + axes.len();
                let mut add: Vec<usize> = axes.iter().map(|&a| axis(a, rank)).collect::<Option<_>>()?;
                add.sort_unstable();
                add.into_iter().for_each(|i| dims.insert(i.min(dims.len()), 1));
            }
            Some(Tensor::new(&dims, x.v.clone()))
        }
        "Slice" => {
            let (starts, ends) = (arg(1)?, arg(2)?);
            let rank = x.dims.len();
            let axes: Vec<f32> = arg(3).map_or_else(|| (0..starts.v.len()).map(|i| i as f32).collect(), |t| t.v.clone());
            let (mut from, mut step, mut dims) = (vec![0i64; rank], vec![1i64; rank], x.dims.clone());
            for (i, &a) in axes.iter().enumerate() {
                let a = axis(a, rank)?;
                let len = x.dims[a] as i64;
                let k = arg(4).map_or(1, |t| t.v[i] as i64);
                let clip = |v: f32| {
                    let v = v as i64;
                    (if v < 0 { v.saturating_add(len) } else { v }).clamp(if k < 0 { -1 } else { 0 }, if k < 0 { len - 1 } else { len })
                };
                let (s, e) = (clip(starts.v[i]), clip(ends.v[i]));
                (from[a], step[a]) = (s, k);
                dims[a] = ((e - s + k - k.signum()) / k).max(0) as usize;
            }
            let s = strides(&x.dims);
            let total: usize = dims.iter().product();
            let mut v = Vec::with_capacity(total);
            let mut at = vec![0; rank];
            for _ in 0..total {
                v.push(x.v[(0..rank).map(|d| (from[d] + step[d] * at[d] as i64) as usize * s[d]).sum::<usize>()]);
                for d in (0..rank).rev() {
                    at[d] += 1;
                    if at[d] < dims[d] {
                        break;
                    }
                    at[d] = 0;
                }
            }
            Some(Tensor::new(&dims, v))
        }
        _ => None,
    }
}
