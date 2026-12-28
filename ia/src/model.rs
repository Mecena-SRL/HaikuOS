//! Qwen3.5: un quarto degli strati ha l'attenzione piena (cresce con la conversazione), gli altri una «gated
//! delta net» con uno stato di misura fissa. Riferimento: llama.cpp `qwen35.cpp` e Transformers.
use crate::{
    gguf::{Gguf, Tensor},
    quant::{self, Q8},
    Team,
};
use alloc::{format, vec, vec::Vec};
use libm::{cosf, expf, powf, sinf, sqrtf};

/// Puntatore condiviso fra i processori: ognuno scrive una zona sua.
struct Out<T>(*mut T);
// SAFETY: le zone scritte non si sovrappongono.
unsafe impl<T> Sync for Out<T> {}
impl<T> Out<T> {
    /// # Safety
    /// La zona è dentro il blocco e la tocca un solo lavoro.
    #[allow(clippy::mut_from_ref)]
    unsafe fn slice(&self, at: usize, len: usize) -> &mut [T] {
        unsafe { core::slice::from_raw_parts_mut(self.0.add(at), len) }
    }
}

struct Matrix<'a>(&'a Tensor<'a>);
impl Matrix<'_> {
    fn row_len(&self) -> usize {
        self.0.data.len() / self.0.rows
    }
    /// Una riga di uscita per ogni riga di `x` (lunga `cols`).
    fn mul(&self, x: &[f32], team: &dyn Team) -> Vec<f32> {
        let (rows, cols, len) = (self.0.rows, self.0.cols, self.row_len());
        let q: Vec<Q8> = x.chunks(cols).map(Q8::new).collect();
        let mut y = vec![0.0; q.len() * rows];
        let out = Out(y.as_mut_ptr());
        let jobs = (team.cores() * 4).min(rows);
        team.each(jobs, &|j| {
            for r in rows * j / jobs..rows * (j + 1) / jobs {
                let w = &self.0.data[r * len..(r + 1) * len];
                for (t, x) in q.iter().enumerate() {
                    // SAFETY: la riga `r` è di questo solo lavoro.
                    unsafe { out.slice(t * rows + r, 1)[0] = quant::dot(self.0.kind, w, x) };
                }
            }
        });
        y
    }
}

fn floats(t: &Tensor) -> Vec<f32> {
    let mut v = vec![0.0; t.cols * t.rows];
    quant::expand(t.kind, t.data, &mut v);
    v
}
/// RMSNorm con pesi: su pezzi lunghi `w.len()`.
fn norm(x: &mut [f32], w: &[f32], eps: f32) {
    for c in x.chunks_mut(w.len()) {
        let k = 1.0 / sqrtf(c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32 + eps);
        c.iter_mut().zip(w).for_each(|(v, w)| *v *= k * w);
    }
}
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + expf(-x))
}
fn silu(x: f32) -> f32 {
    x * sigmoid(x)
}
pub(crate) fn scalar(a: &[f32], b: &[f32]) -> f32 {
    // Otto somme separate: il compilatore ne fa un vettore.
    let mut s = [0.0f32; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = ca.remainder().iter().zip(cb.remainder()).map(|(a, b)| a * b).sum();
    for (a, b) in ca.zip(cb) {
        for i in 0..8 {
            s[i] += a[i] * b[i];
        }
    }
    s.iter().sum::<f32>() + tail
}

enum Mix<'a> {
    Attention { q: Matrix<'a>, k: Matrix<'a>, v: Matrix<'a>, o: Matrix<'a>, qn: Vec<f32>, kn: Vec<f32> },
    Delta { qkv: Matrix<'a>, z: Matrix<'a>, conv: Vec<f32>, dt: Vec<f32>, a: Vec<f32>, beta: Matrix<'a>, alpha: Matrix<'a>, norm: Vec<f32>, out: Matrix<'a> },
}
struct Layer<'a> {
    n1: Vec<f32>,
    mix: Mix<'a>,
    n2: Vec<f32>,
    gate: Matrix<'a>,
    up: Matrix<'a>,
    down: Matrix<'a>,
}

pub struct Model<'a> {
    pub embd: usize,
    heads: usize,
    kv_heads: usize,
    head: usize,
    rope: Vec<f32>,
    eps: f32,
    state: usize,
    groups: usize,
    ranks: usize,
    tokens: &'a Tensor<'a>,
    norm: Vec<f32>,
    output: &'a Tensor<'a>,
    layers: Vec<Layer<'a>>,
}

enum Memory {
    Attention { k: Vec<f32>, v: Vec<f32> },
    Delta { conv: Vec<f32>, state: Vec<f32> },
}
/// Lo stato di una conversazione. Si può copiare per ripartire da un punto.
pub struct Session {
    pub len: usize,
    layers: Vec<Memory>,
}

impl<'a> Model<'a> {
    pub fn new(g: &'a Gguf<'a>) -> Option<Self> {
        if g.str("general.architecture")? != "qwen35" {
            return None;
        }
        let int = |k: &str| g.int(&format!("qwen35.{k}")).map(|v| v as usize);
        let t = |n: &str| g.tensors.get(n);
        let (embd, head) = (int("embedding_length")?, int("attention.key_length")?);
        let dims = int("rope.dimension_count")?;
        let base = g.float("qwen35.rope.freq_base")?;
        let mut layers = Vec::new();
        for i in 0..int("block_count")? {
            let of = |n: &str| g.tensors.get(format!("blk.{i}.{n}").as_str());
            let m = |n: &str| of(n).map(Matrix);
            let f = |n: &str| of(n).map(floats);
            let mix = if of("attn_q.weight").is_some() {
                Mix::Attention { q: m("attn_q.weight")?, k: m("attn_k.weight")?, v: m("attn_v.weight")?, o: m("attn_output.weight")?, qn: f("attn_q_norm.weight")?, kn: f("attn_k_norm.weight")? }
            } else {
                Mix::Delta {
                    qkv: m("attn_qkv.weight")?,
                    z: m("attn_gate.weight")?,
                    conv: f("ssm_conv1d.weight")?,
                    dt: f("ssm_dt.bias")?,
                    a: f("ssm_a")?,
                    beta: m("ssm_beta.weight")?,
                    alpha: m("ssm_alpha.weight")?,
                    norm: f("ssm_norm.weight")?,
                    out: m("ssm_out.weight")?,
                }
            };
            layers.push(Layer { n1: f("attn_norm.weight")?, mix, n2: f("post_attention_norm.weight")?, gate: m("ffn_gate.weight")?, up: m("ffn_up.weight")?, down: m("ffn_down.weight")? });
        }
        Some(Model {
            embd,
            heads: int("attention.head_count")?,
            kv_heads: int("attention.head_count_kv")?,
            head,
            rope: (0..dims / 2).map(|i| powf(base, -2.0 * i as f32 / dims as f32)).collect(),
            eps: g.float("qwen35.attention.layer_norm_rms_epsilon")?,
            state: int("ssm.state_size")?,
            groups: int("ssm.group_count")?,
            ranks: int("ssm.time_step_rank")?,
            tokens: t("token_embd.weight")?,
            norm: floats(t("output_norm.weight")?),
            output: t("output.weight").or_else(|| t("token_embd.weight"))?,
            layers,
        })
    }

    pub fn session(&self) -> Session {
        let qkv = self.state * (2 * self.groups + self.ranks);
        let layers = self.layers.iter().map(|l| match l.mix {
            Mix::Attention { .. } => Memory::Attention { k: Vec::new(), v: Vec::new() },
            Mix::Delta { .. } => Memory::Delta { conv: vec![0.0; 3 * qkv], state: vec![0.0; self.ranks * self.state * self.state] },
        });
        Session { len: 0, layers: layers.collect() }
    }

    /// Legge i `tokens` in coda alla conversazione e torna i punteggi del token che segue l'ultimo.
    /// Vuoto se non c'è niente da leggere o un numero è fuori dal vocabolario.
    pub fn eval(&self, s: &mut Session, tokens: &[u32], team: &dyn Team) -> Vec<f32> {
        if tokens.is_empty() || tokens.iter().any(|&t| t as usize >= self.tokens.rows) {
            return Vec::new();
        }
        let n = self.embd;
        let len = self.tokens.data.len() / self.tokens.rows;
        let mut x = vec![0.0; tokens.len() * n];
        for (row, &t) in x.chunks_mut(n).zip(tokens) {
            quant::expand(self.tokens.kind, &self.tokens.data[t as usize * len..][..len], row);
        }
        for (l, m) in self.layers.iter().zip(&mut s.layers) {
            let mut h = x.clone();
            norm(&mut h, &l.n1, self.eps);
            let h = match (&l.mix, m) {
                (Mix::Attention { q, k, v, o, qn, kn }, Memory::Attention { k: ks, v: vs }) => {
                    o.mul(&self.attention(s.len, (q.mul(&h, team), k.mul(&h, team), v.mul(&h, team)), (qn, kn), ks, vs, team), team)
                }
                (Mix::Delta { qkv, z, conv, dt, a, beta, alpha, norm: w, out }, Memory::Delta { conv: past, state }) => {
                    let (mixed, z) = (qkv.mul(&h, team), z.mul(&h, team));
                    let (beta, alpha) = (beta.mul(&h, team), alpha.mul(&h, team));
                    let mut y = self.delta(&mixed, conv, past, state, (&beta, &alpha), (dt, a), team);
                    norm(&mut y, w, self.eps);
                    y.iter_mut().zip(&z).for_each(|(y, z)| *y *= silu(*z));
                    out.mul(&y, team)
                }
                _ => return Vec::new(),
            };
            x.iter_mut().zip(&h).for_each(|(x, h)| *x += h);
            let mut h = x.clone();
            norm(&mut h, &l.n2, self.eps);
            let (mut up, gate) = (l.up.mul(&h, team), l.gate.mul(&h, team));
            up.iter_mut().zip(&gate).for_each(|(u, g)| *u *= silu(*g));
            x.iter_mut().zip(l.down.mul(&up, team)).for_each(|(x, h)| *x += h);
        }
        s.len += tokens.len();
        let mut last = x.split_off((tokens.len() - 1) * n);
        norm(&mut last, &self.norm, self.eps);
        Matrix(self.output).mul(&last, team)
    }

    fn rotate(&self, v: &mut [f32], pos: usize) {
        let half = self.rope.len();
        for i in 0..half {
            let a = pos as f32 * self.rope[i];
            let (c, s, x, y) = (cosf(a), sinf(a), v[i], v[i + half]);
            v[i] = x * c - y * s;
            v[i + half] = x * s + y * c;
        }
    }

    /// `q` porta per ogni testa la domanda e il suo cancello.
    #[allow(clippy::too_many_arguments)]
    fn attention(&self, past: usize, (mut q, mut k, v): (Vec<f32>, Vec<f32>, Vec<f32>), (qn, kn): (&[f32], &[f32]), ks: &mut Vec<f32>, vs: &mut Vec<f32>, team: &dyn Team) -> Vec<f32> {
        let (d, heads, kv) = (self.head, self.heads, self.kv_heads);
        let count = q.len() / (heads * 2 * d);
        for (t, q) in q.chunks_mut(heads * 2 * d).enumerate() {
            for h in q.chunks_mut(2 * d) {
                norm(&mut h[..d], qn, self.eps);
                self.rotate(&mut h[..d], past + t);
            }
        }
        for (t, k) in k.chunks_mut(kv * d).enumerate() {
            for h in k.chunks_mut(d) {
                norm(h, kn, self.eps);
                self.rotate(h, past + t);
            }
        }
        ks.extend_from_slice(&k);
        vs.extend_from_slice(&v);
        let mut y = vec![0.0; count * heads * d];
        let out = Out(y.as_mut_ptr());
        let scale = 1.0 / sqrtf(d as f32);
        team.each(count * heads, &|j| {
            let (t, h) = (j / heads, j % heads);
            let (q, gate) = q[(t * heads + h) * 2 * d..][..2 * d].split_at(d);
            let g = h / (heads / kv);
            let mut score: Vec<f32> = (0..=past + t).map(|p| scalar(q, &ks[(p * kv + g) * d..][..d]) * scale).collect();
            let top = score.iter().fold(f32::MIN, |m, &v| m.max(v));
            score.iter_mut().for_each(|s| *s = expf(*s - top));
            let sum: f32 = score.iter().sum();
            // SAFETY: ogni lavoro ha la sua testa del suo token.
            let y = unsafe { out.slice(j * d, d) };
            for (p, s) in score.iter().enumerate() {
                y.iter_mut().zip(&vs[(p * kv + g) * d..][..d]).for_each(|(y, v)| *y += s * v);
            }
            y.iter_mut().zip(gate).for_each(|(y, g)| *y *= sigmoid(*g) / sum);
        });
        y
    }

    #[allow(clippy::too_many_arguments)]
    fn delta(&self, mixed: &[f32], conv: &[f32], past: &mut [f32], state: &mut [f32], (beta, alpha): (&[f32], &[f32]), (dt, a): (&[f32], &[f32]), team: &dyn Team) -> Vec<f32> {
        let (d, groups, ranks) = (self.state, self.groups, self.ranks);
        let width = d * (2 * groups + ranks);
        let count = mixed.len() / width;
        // Convoluzione di 4 passi, canale per canale.
        let mut all = past.to_vec();
        all.extend_from_slice(mixed);
        let mut c = vec![0.0; count * width];
        for t in 0..count {
            for ch in 0..width {
                c[t * width + ch] = silu((0..4).map(|i| all[(t + i) * width + ch] * conv[ch * 4 + i]).sum());
            }
        }
        past.copy_from_slice(&all[count * width..]);
        for (i, h) in c.chunks_mut(d).enumerate() {
            if i % (2 * groups + ranks) < 2 * groups {
                let k = 1.0 / sqrtf(h.iter().map(|v| v * v).sum::<f32>() + d as f32 * self.eps);
                h.iter_mut().for_each(|v| *v *= k);
            }
        }
        let mut y = vec![0.0; count * ranks * d];
        let (out, states) = (Out(y.as_mut_ptr()), Out(state.as_mut_ptr()));
        team.each(ranks, &|r| {
            // SAFETY: lo stato e le uscite della testa `r` sono solo di questo lavoro.
            let m = unsafe { states.slice(r * d * d, d * d) };
            let group = r / (ranks / groups);
            for t in 0..count {
                let row = &c[t * width..][..width];
                let (q, k) = (&row[group * d..][..d], &row[(groups + group) * d..][..d]);
                let v = &row[2 * groups * d + r * d..][..d];
                let i = t * ranks + r;
                let keep = expf(libm::log1pf(expf(alpha[i] + dt[r])) * a[r]);
                let b = sigmoid(beta[i]);
                let y = unsafe { out.slice(i * d, d) };
                for (j, col) in m.chunks_mut(d).enumerate() {
                    col.iter_mut().for_each(|s| *s *= keep);
                    let delta = (v[j] - scalar(col, k)) * b;
                    col.iter_mut().zip(k).for_each(|(s, k)| *s += k * delta);
                    y[j] = scalar(col, q) / sqrtf(d as f32);
                }
            }
        });
        y
    }
}
