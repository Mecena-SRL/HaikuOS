//! Il modello: famiglia Llama (anche Mistral, SmolLM), Qwen 2 e Qwen 3. Si apre, si carica una fascia di
//! pesi alla volta, poi ogni passo fa i conti di un livello: chi chiama decide quanti farne prima di
//! tornare alla scrivania.

use alloc::{boxed::Box, format, vec, vec::Vec};
use core::ops::Range;

use crate::gguf::{File, Src, Tensor};
use crate::mat::{self, x_words, Form, Mat, B};
use crate::math::{axpy, dot, exp, softmax, sqrt, wide};
use crate::{gpu, Error, Host, Job, PAGE};

/// Parole lette insieme all'inizio di un discorso.
pub const BATCH: usize = 16;
/// Quanto può durare un passo, in µs, se si può scegliere: la scrivania aspetta.
const STEP_US: f32 = 24_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub layers: usize,
    /// Numeri che descrivono una parola.
    pub dim: usize,
    pub ff: usize,
    pub heads: usize,
    pub kv_heads: usize,
    pub head: usize,
    pub vocab: usize,
    /// Parole che il modello può ricordare.
    pub ctx: usize,
    eps: f32,
    rope: usize,
    base: f32,
    scale: f32,
    /// Coppie vicine (Llama) o a metà (Qwen) quando si segna la posizione.
    near: bool,
}

impl Shape {
    pub fn new(f: &File) -> Result<Shape, Error> {
        let arch = f.str("general.architecture").ok_or(Error::Broken)?;
        if !matches!(arch, "llama" | "qwen2" | "qwen3") {
            return Err(Error::Unsupported(format!("modello {arch}")));
        }
        let key = |k: &str| format!("{arch}.{k}");
        let opt = |k: &str| f.int(&key(k)).map(|v| if (1..=1 << 24).contains(&v) { Ok(v as usize) } else { Err(Error::Broken) }).transpose();
        let int = |k: &str| opt(k)?.ok_or(Error::Broken);
        let (dim, heads) = (int("embedding_length")?, int("attention.head_count")?);
        let kv_heads = opt("attention.head_count_kv")?.unwrap_or(heads);
        let head = match opt("attention.key_length")? {
            Some(h) => h,
            None if dim % heads == 0 => dim / heads,
            None => return Err(Error::Broken),
        };
        let rope = opt("rope.dimension_count")?.unwrap_or(head);
        if opt("expert_count")?.is_some() {
            return Err(Error::Unsupported("più esperti".into()));
        }
        let scale = match f.str(&key("rope.scaling.type")) {
            None | Some("none") => 1.0,
            Some("linear") => f.float(&key("rope.scaling.factor")).unwrap_or(1.0),
            Some(s) => return Err(Error::Unsupported(format!("posizioni {s}"))),
        };
        let vocab = f.tensors.get("token_embd.weight").ok_or(Error::Broken)?.rows;
        // Oltre la finestra un modello così dimentica l'inizio: noi ci fermiamo lì.
        let window = opt("attention.sliding_window")?.unwrap_or(usize::MAX);
        let s = Shape {
            layers: int("block_count")?,
            dim,
            ff: int("feed_forward_length")?,
            heads,
            kv_heads,
            head,
            vocab,
            ctx: int("context_length")?.min(window),
            eps: f.float(&key("attention.layer_norm_rms_epsilon")).unwrap_or(1e-5),
            rope,
            base: f.float(&key("rope.freq_base")).unwrap_or(10000.0),
            scale,
            near: arch == "llama",
        };
        let odd = s.layers > 512 || heads > 512 || heads % kv_heads != 0 || head > 1024 || rope > head || rope % 2 != 0;
        if odd || !(s.scale > 0.0 && s.base > 0.0 && s.eps >= 0.0) || dim > 1 << 16 || s.ff > 1 << 18 { Err(Error::Broken) } else { Ok(s) }
    }

    fn kv(&self) -> usize {
        self.kv_heads * self.head
    }
    /// Byte della memoria del discorso, per `ctx` parole.
    pub fn talk_bytes(&self, ctx: usize) -> usize {
        self.layers * ctx * 2 * self.kv() * 4
    }
}

/// Le matrici di un livello, nell'ordine in cui si usano.
const NAMES: [&str; 7] = ["attn_q", "attn_k", "attn_v", "attn_output", "ffn_gate", "ffn_up", "ffn_down"];
const OUT: usize = 7;

struct Layer {
    norm: Vec<f32>,
    ff_norm: Vec<f32>,
    mats: [Mat; 7],
    /// Aggiunte a domande, chiavi e valori (Qwen 2).
    bias: [Vec<f32>; 3],
    /// Norme di domande e chiavi (Qwen 3).
    qk: [Vec<f32>; 2],
}

/// Memoria di `Host`, rasa al suolo in parole. Di un solo proprietario: `Model` o `Load`.
struct Area {
    p: *mut u8,
    bytes: usize,
}

// SAFETY: memoria senza legami con un core; chi la divide tra core lo fa a pezzi separati.
unsafe impl Send for Area {}
unsafe impl Sync for Area {}

impl Area {
    fn new(host: &mut dyn Host, name: &str, bytes: usize) -> Result<Area, Error> {
        let bytes = bytes.next_multiple_of(PAGE);
        Ok(Area { p: host.alloc(name, bytes).ok_or(Error::NoSpace)?, bytes })
    }
    /// # Safety
    /// `T` è un numero di 32 bit; nessuno scrive il pezzo mentre lo si usa.
    unsafe fn get<T>(&self, at: usize, n: usize) -> &[T] {
        assert!(at % 4 == 0 && at + 4 * n <= self.bytes);
        core::slice::from_raw_parts(self.p.add(at).cast(), n)
    }
    /// # Safety
    /// Come `get`, e nessun altro usa il pezzo.
    #[allow(clippy::mut_from_ref)]
    unsafe fn get_mut<T>(&self, at: usize, n: usize) -> &mut [T] {
        assert!(at % 4 == 0 && at + 4 * n <= self.bytes);
        core::slice::from_raw_parts_mut(self.p.add(at).cast(), n)
    }
}

/// Una fila da riempire da più core, ognuno il suo pezzo.
struct Split<'a>(*mut f32, usize, core::marker::PhantomData<&'a mut [f32]>);
// SAFETY: i pezzi non si toccano, lo promette chi chiama `part`.
unsafe impl Sync for Split<'_> {}

impl<'a> Split<'a> {
    fn new(v: &'a mut [f32]) -> Self {
        Split(v.as_mut_ptr(), v.len(), core::marker::PhantomData)
    }
    /// # Safety
    /// Due core non chiedono mai pezzi che si toccano.
    #[allow(clippy::mut_from_ref)]
    unsafe fn part(&self, r: Range<usize>) -> &mut [f32] {
        assert!(r.start <= r.end && r.end <= self.1);
        core::slice::from_raw_parts_mut(self.0.add(r.start), r.end - r.start)
    }
}

/// Un modello che si sta caricando.
pub struct Load {
    model: Box<Model>,
    todo: Vec<(Tensor, Mat)>,
    at: usize,
    row: usize,
    done: u64,
    total: u64,
    buf: Vec<u8>,
}

/// Dopo `Load`, un modello pronto.
pub struct Model {
    pub shape: Shape,
    pub ctx: usize,
    embd: Mat,
    out: Mat,
    out_norm: Vec<f32>,
    layers: Vec<Layer>,
    freqs: Vec<f32>,
    weights: Area,
    talk: Area,
    work: Area,
    /// Dove, nella zona di lavoro, stanno risultati delle schede e conti dell'attenzione.
    work_out: usize,
    work_att: usize,
    pos: usize,
    queue: Vec<u32>,
    pass: Option<Pass>,
    pace: Pace,
    /// µs di un livello per una parola, misurati.
    layer_us: f32,
}

/// Le parole che stanno passando attraverso i livelli.
struct Pass {
    n: usize,
    layer: usize,
    h: Vec<f32>,
}

/// Chi va più veloce, matrice per matrice: tempo per vettore del processore e delle schede, in µs.
#[derive(Default)]
struct Pace {
    /// Passate dei livelli, e della matrice finale: quella si fa solo per l'ultima parola della domanda.
    passes: [u32; 2],
    no_gpu: bool,
    /// Sempre le schede: per le prove.
    all_gpu: bool,
    us: [[f32; 2]; 8],
}

impl Pace {
    /// Le prime due volte le schede (la prima copia i pesi, e non conta), la terza il processore. Poi il
    /// migliore.
    const LEARN: u32 = 3;
    fn gpu(&self, role: usize) -> bool {
        let n = self.passes[(role == OUT) as usize];
        !self.no_gpu && (self.all_gpu || n < 2 || n >= Self::LEARN && self.us[role][1] < self.us[role][0])
    }
    fn learned(&mut self, role: usize, gpu: bool, us: f32) {
        let n = &mut self.passes[(role == OUT) as usize];
        if *n == 1 && gpu || *n == 2 && !gpu {
            self.us[role][gpu as usize] += us;
        }
        if role == OUT {
            *n = n.saturating_add(1);
        }
    }
}

impl Load {
    /// Prepara un modello: `ctx` parole di memoria al massimo, meno se non ci stanno.
    pub fn new(file: &File, src: &mut dyn Src, host: &mut dyn Host, name: &str, ctx: usize) -> Result<Load, Error> {
        let s = Shape::new(file)?;
        let (mut todo, mut at) = (Vec::new(), 0);
        let mut used = 0;
        let mut mat = |name: &str, cols: usize, rows: usize| {
            let t = file.tensors.get(name).ok_or_else(|| Error::Unsupported(format!("senza {name}")))?;
            if (t.cols, t.rows) != (cols, rows) {
                return Err(Error::Broken);
            }
            let m = Mat::new(t, at);
            at += m.bytes();
            todo.push((t.clone(), m));
            used += 1;
            Ok(m)
        };
        let embd = mat("token_embd.weight", s.dim, s.vocab)?;
        let out = if file.tensors.contains_key("output.weight") { mat("output.weight", s.dim, s.vocab)? } else { embd };
        let (q, kv) = (s.heads * s.head, s.kv());
        let sizes = [(s.dim, q), (s.dim, kv), (s.dim, kv), (q, s.dim), (s.dim, s.ff), (s.dim, s.ff), (s.ff, s.dim)];
        let mut mats = Vec::new();
        for l in 0..s.layers {
            for (n, (c, r)) in NAMES.iter().zip(sizes) {
                mats.push(mat(&format!("blk.{l}.{n}.weight"), c, r)?);
            }
        }
        let bytes = at;
        let mut row = |name: &str, n: usize| -> Result<Vec<f32>, Error> {
            let t = file.tensors.get(name).ok_or_else(|| Error::Unsupported(format!("senza {name}")))?;
            if (t.cols, t.rows) != (n, 1) {
                return Err(Error::Broken);
            }
            used += 1;
            let (mut b, mut v) = (vec![0; t.row_bytes()], vec![0.0; n]);
            if !src.read(t.at, &mut b) {
                return Err(Error::Broken);
            }
            mat::floats(t.kind, &b, &mut v);
            Ok(v)
        };
        let has = |name: &str| file.tensors.contains_key(name);
        let out_norm = row("output_norm.weight", s.dim)?;
        let mut layers = Vec::new();
        for l in 0..s.layers {
            let mut opt = |name: &str, n: usize| {
                let name = format!("blk.{l}.{name}");
                if has(&name) { row(&name, n) } else { Ok(Vec::new()) }
            };
            layers.push(Layer {
                bias: [opt("attn_q.bias", q)?, opt("attn_k.bias", kv)?, opt("attn_v.bias", kv)?],
                qk: [opt("attn_q_norm.weight", s.head)?, opt("attn_k_norm.weight", s.head)?],
                norm: row(&format!("blk.{l}.attn_norm.weight"), s.dim)?,
                ff_norm: row(&format!("blk.{l}.ffn_norm.weight"), s.dim)?,
                mats: core::array::from_fn(|i| mats[l * 7 + i]),
            });
        }
        let half = s.rope / 2;
        let slow = if has("rope_freqs.weight") { row("rope_freqs.weight", half)? } else { vec![1.0; half] };
        // Un pezzo in più cambierebbe i conti: meglio dirlo che rispondere a caso.
        if used != file.tensors.len() {
            return Err(Error::Unsupported("pezzi che non conosciamo".into()));
        }
        let freqs = (0..half).map(|i| 1.0 / (libm::powf(s.base, 2.0 * i as f32 / s.rope as f32) * s.scale * slow[i])).collect();

        let weights = Area::new(host, &format!("{name}/pesi"), bytes)?;
        let mut ctx = ctx.min(s.ctx).max(1);
        let talk = loop {
            match Area::new(host, &format!("{name}/discorso"), s.talk_bytes(ctx)) {
                Ok(a) => break a,
                Err(_) if ctx > 256 => ctx /= 2,
                Err(e) => {
                    host.free(weights.p);
                    return Err(e);
                }
            }
        };
        // Zona di lavoro: vettori a otto bit, risultati delle schede (ogni fascia le sue pagine), attenzione.
        let all = layers.iter().flat_map(|l| l.mats).map(|m| (m, BATCH)).chain([(out, 1)]);
        let (mut xs, mut outs) = (0, 0);
        for (m, n) in all {
            xs = xs.max(n * x_words(m.blocks()) * 4);
            outs = outs.max(m.bands() * (m.band * n * 4).next_multiple_of(PAGE));
        }
        let work_out = xs.next_multiple_of(PAGE);
        let work_att = work_out + outs;
        let work = match Area::new(host, &format!("{name}/lavoro"), work_att + BATCH * s.heads * ctx * 4) {
            Ok(a) => a,
            Err(e) => {
                host.free(weights.p);
                host.free(talk.p);
                return Err(e);
            }
        };
        let total = todo.iter().map(|(t, _)| t.row_bytes() as u64 * t.rows as u64).sum();
        let model = Model { shape: s, ctx, embd, out, out_norm, layers, freqs, weights, talk, work, work_out, work_att, pos: 0, queue: Vec::new(), pass: None, pace: Pace::default(), layer_us: 0.0 };
        Ok(Load { model: Box::new(model), todo, at: 0, row: 0, done: 0, total, buf: Vec::new() })
    }

    /// Byte del file portati in memoria, su quanti.
    pub fn progress(&self) -> (u64, u64) {
        (self.done, self.total)
    }

    /// Una fascia di pesi, o meno. Vero quando è finito.
    pub fn step(&mut self, src: &mut dyn Src, host: &dyn Host) -> Result<bool, Error> {
        let Some((t, m)) = self.todo.get(self.at) else { return Ok(true) };
        let n = m.band.min(t.rows - self.row);
        let bytes = t.row_bytes();
        self.buf.resize(n * bytes, 0);
        if !src.read(t.at + (self.row * bytes) as u64, &mut self.buf) {
            return Err(Error::Broken);
        }
        let (buf, from, weights) = (&self.buf, self.row, &self.model.weights);
        const PART: usize = 16;
        host.each(n.div_ceil(PART), &|i| {
            let mut tmp = vec![0.0; m.blocks() * B];
            for r in i * PART..(i * PART + PART).min(n) {
                // SAFETY: ogni riga la scrive un solo core, e il modello non è ancora in uso.
                let out = unsafe { weights.get_mut(m.row(from + r), m.form.stride(m.blocks())) };
                mat::pack(t.kind, &buf[r * bytes..][..bytes], &mut tmp, out);
            }
        });
        self.done += (n * bytes) as u64;
        self.row += n;
        if self.row == t.rows {
            (self.at, self.row) = (self.at + 1, 0);
        }
        Ok(self.at == self.todo.len())
    }

    /// Il modello, dopo che `step` ha detto che è finito.
    pub fn finish(self) -> Result<Box<Model>, Error> {
        if self.at == self.todo.len() { Ok(self.model) } else { Err(Error::Broken) }
    }
    /// Lascia perdere.
    pub fn close(self, host: &mut dyn Host) {
        self.model.close(host);
    }
}

fn norm(x: &[f32], w: &[f32], eps: f32, out: &mut [f32]) {
    let k = 1.0 / sqrt(dot(x, x) / x.len() as f32 + eps);
    out.iter_mut().zip(x.iter().zip(w)).for_each(|(o, (x, w))| *o = x * k * w);
}

impl Model {
    pub fn close(self: Box<Self>, host: &mut dyn Host) {
        [self.weights.p, self.talk.p, self.work.p].into_iter().for_each(|p| host.free(p));
    }

    /// Parole già lette, e quante ne restano da leggere.
    pub fn pos(&self) -> (usize, usize) {
        (self.pos, self.queue.len() + self.pass.as_ref().map_or(0, |p| p.n))
    }

    /// Dimentica tutto dopo le prime `pos` parole.
    pub fn rewind(&mut self, pos: usize) {
        self.pass = None;
        self.queue.clear();
        self.pos = self.pos.min(pos);
    }

    /// Mette in fila altre parole.
    pub fn feed(&mut self, tokens: &[u32]) -> Result<(), Error> {
        let (pos, left) = self.pos();
        if pos + left + tokens.len() > self.ctx {
            return Err(Error::Full);
        }
        if tokens.iter().any(|&t| t as usize >= self.shape.vocab) {
            return Err(Error::Broken);
        }
        self.queue.extend_from_slice(tokens);
        Ok(())
    }

    /// Un passo: i conti di un livello. Quando la fila è finita dà i voti per la parola dopo.
    pub fn step(&mut self, host: &mut dyn Host) -> Option<Vec<f32>> {
        let mut p = match self.pass.take() {
            Some(p) => p,
            None if self.queue.is_empty() => return None,
            None => {
                // Finché si misura chi è più veloce, una parola alla volta.
                let n = self.queue.len().min(if self.pace.passes[0] < Pace::LEARN && !self.pace.no_gpu { 1 } else { ((STEP_US / self.layer_us.max(1.0)) as usize).clamp(1, BATCH) });
                let dim = self.shape.dim;
                let mut h = vec![0.0; n * dim];
                let mut row = vec![0.0; self.embd.blocks() * B];
                for (t, h) in self.queue.drain(..n).zip(h.chunks_exact_mut(dim)) {
                    // SAFETY: i pesi non cambiano più.
                    let src = unsafe { self.weights.get(self.embd.row(t as usize), self.embd.form.stride(self.embd.blocks())) };
                    mat::unpack(self.embd.form, src, &mut row);
                    h.copy_from_slice(&row[..dim]);
                }
                Pass { n, layer: 0, h }
            }
        };
        if p.layer < self.layers.len() {
            let t0 = host.now_us();
            self.attention(host, &mut p);
            self.think(host, &mut p);
            p.layer += 1;
            let us = (host.now_us() - t0) as f32 / p.n as f32;
            self.layer_us = if self.layer_us == 0.0 { us } else { self.layer_us * 0.9 + us * 0.1 };
            if p.layer < self.layers.len() || !self.queue.is_empty() {
                if p.layer == self.layers.len() {
                    self.end(&p);
                } else {
                    self.pass = Some(p);
                }
                return None;
            }
        }
        let dim = self.shape.dim;
        let mut x = vec![0.0; dim];
        norm(&p.h[(p.n - 1) * dim..], &self.out_norm, self.shape.eps, &mut x);
        let mut votes = vec![0.0; self.shape.vocab];
        let out = self.out;
        self.mul(host, OUT, &out, 1, &x, &mut votes);
        self.end(&p);
        Some(votes)
    }

    fn end(&mut self, p: &Pass) {
        self.pos += p.n;
        // Senza passi con una parola sola non si impara niente: quelli lunghi arrivano dopo.
        self.pace.passes[0] = self.pace.passes[0].saturating_add(1);
    }

    /// `out` = `m` × ognuno degli `n` vettori di `x`.
    fn mul(&mut self, host: &mut dyn Host, role: usize, m: &Mat, n: usize, x: &[f32], out: &mut [f32]) {
        let (avx2, blocks, t0) = (host.avx2(), m.blocks(), host.now_us());
        let xw = x_words(blocks);
        let work = &self.work;
        host.each(n, &|i| {
            // SAFETY: ogni vettore lo scrive un solo core.
            let to = unsafe { work.get_mut(i * xw * 4, xw) };
            wide(avx2, || mat::pack_x(&x[i * m.cols..][..m.cols], to));
        });
        let mut on_gpu = self.pace.gpu(role);
        if on_gpu {
            let pages = |b: usize| b.div_ceil(PAGE);
            let to = pages(m.band * n * 4);
            let jobs: Vec<Job> = (0..m.bands())
                .map(|b| {
                    let rows = m.band.min(m.rows - b * m.band);
                    Job {
                        form: m.form,
                        mat: (self.weights.p as usize + m.at + b * m.pages * PAGE, m.pages),
                        x: (self.work.p as usize, pages(n * xw * 4)),
                        out: (self.work.p as usize + self.work_out + b * to * PAGE, to),
                        params: gpu::params(m.form, rows, blocks, n),
                        threads: (rows * n) as u32,
                    }
                })
                .collect();
            on_gpu = host.gpu(&jobs);
            self.pace.no_gpu |= !on_gpu;
            for b in 0..if on_gpu { m.bands() } else { 0 } {
                let rows = m.band.min(m.rows - b * m.band);
                // SAFETY: le schede hanno finito.
                let got = unsafe { self.work.get::<f32>(self.work_out + b * to * PAGE, rows * n) };
                for (i, got) in got.chunks_exact(rows).enumerate() {
                    out[i * m.rows + b * m.band..][..rows].copy_from_slice(got);
                }
            }
        }
        if !on_gpu {
            let (weights, work, stride) = (&self.weights, &self.work, m.form.stride(blocks));
            // Circa 64 KB di pesi alla volta: stanno nella memoria del core mentre passano tutti i vettori.
            let part = (16384 / stride).max(1);
            let to = Split::new(out);
            host.each(m.rows.div_ceil(part), &|p| {
                // SAFETY: i pesi non cambiano; i vettori sono già scritti.
                let x = unsafe { work.get::<u32>(0, n * xw) };
                for r in p * part..(p * part + part).min(m.rows) {
                    let row = unsafe { weights.get(m.row(r), stride) };
                    for i in 0..n {
                        // SAFETY: la riga `r` è di questo core.
                        let to = unsafe { to.part(i * m.rows + r..i * m.rows + r + 1) };
                        to[0] = mat::dot_on(avx2, m.form, blocks, row, &x[i * xw..]);
                    }
                }
            });
        }
        self.pace.learned(role, on_gpu, (host.now_us() - t0) as f32 / n as f32);
    }

    /// Segna in `v` la posizione `pos`.
    fn turn(&self, v: &mut [f32], sc: &[(f32, f32)]) {
        let half = sc.len();
        for (i, &(sin, cos)) in sc.iter().enumerate() {
            let (a, b) = if self.shape.near { (2 * i, 2 * i + 1) } else { (i, i + half) };
            let (x, y) = (v[a], v[b]);
            (v[a], v[b]) = (x * cos - y * sin, x * sin + y * cos);
        }
    }

    /// Ogni parola guarda quelle prima, e prende da loro ciò che le serve.
    fn attention(&mut self, host: &mut dyn Host, p: &mut Pass) {
        let (s, n, pos, avx2) = (self.shape, p.n, self.pos, host.avx2());
        let (dim, hd, kv) = (s.dim, s.head, s.kv());
        let mut x = vec![0.0; n * dim];
        for (h, x) in p.h.chunks_exact(dim).zip(x.chunks_exact_mut(dim)) {
            norm(h, &self.layers[p.layer].norm, s.eps, x);
        }
        let mats = self.layers[p.layer].mats;
        let mut qkv = [vec![0.0; n * s.heads * hd], vec![0.0; n * kv], vec![0.0; n * kv]];
        for (i, v) in qkv.iter_mut().enumerate() {
            self.mul(host, i, &mats[i], n, &x, v);
            let b = &self.layers[p.layer].bias[i];
            if !b.is_empty() {
                v.chunks_exact_mut(b.len()).for_each(|v| axpy(v, 1.0, b));
            }
        }
        let [mut q, mut k, v] = qkv;
        for t in 0..n {
            let sc: Vec<(f32, f32)> = self.freqs.iter().map(|f| libm::sincosf((pos + t) as f32 * f)).collect();
            for (v, w, size) in [(&mut q, 0, s.heads * hd), (&mut k, 1, kv)] {
                let w = &self.layers[p.layer].qk[w];
                for v in v[t * size..][..size].chunks_exact_mut(hd) {
                    if !w.is_empty() {
                        let old = v.to_vec();
                        norm(&old, w, s.eps, v);
                    }
                    self.turn(v, &sc);
                }
            }
        }
        // Chiavi e valori restano per le parole dopo.
        let size = self.ctx * kv * 4;
        let (ks, vs) = (p.layer * 2 * size, (p.layer * 2 + 1) * size);
        // SAFETY: nessun altro core sta lavorando sul discorso.
        unsafe {
            self.talk.get_mut::<f32>(ks + pos * kv * 4, n * kv).copy_from_slice(&k);
            self.talk.get_mut::<f32>(vs + pos * kv * 4, n * kv).copy_from_slice(&v);
        }
        let mut got = vec![0.0; n * s.heads * hd];
        let to = Split::new(&mut got);
        let me = &*self;
        host.each(n * s.heads, &|j| {
            let (t, h) = (j / s.heads, j % s.heads);
            let seen = pos + t + 1;
            let part = h * s.kv_heads / s.heads * hd;
            // SAFETY: ognuno ha i suoi conti e il suo pezzo di risultato; chiavi e valori si leggono soltanto.
            let (w, out, ks, vs) = unsafe {
                (
                    me.work.get_mut::<f32>(me.work_att + j * me.ctx * 4, seen),
                    to.part(j * hd..j * hd + hd),
                    me.talk.get::<f32>(ks, seen * kv),
                    me.talk.get::<f32>(vs, seen * kv),
                )
            };
            let q = &q[j * hd..][..hd];
            let k = 1.0 / sqrt(hd as f32);
            wide(avx2, || {
                for (w, row) in w.iter_mut().zip(ks.chunks_exact(kv)) {
                    *w = dot(q, &row[part..part + hd]) * k;
                }
                softmax(w);
                for (&w, row) in w.iter().zip(vs.chunks_exact(kv)) {
                    axpy(out, w, &row[part..part + hd]);
                }
            });
        });
        self.mul(host, 3, &mats[3], n, &got, &mut x);
        axpy(&mut p.h, 1.0, &x);
    }

    /// Ogni parola per conto suo.
    fn think(&mut self, host: &mut dyn Host, p: &mut Pass) {
        let (s, n, avx2) = (self.shape, p.n, host.avx2());
        let mut x = vec![0.0; n * s.dim];
        for (h, x) in p.h.chunks_exact(s.dim).zip(x.chunks_exact_mut(s.dim)) {
            norm(h, &self.layers[p.layer].ff_norm, s.eps, x);
        }
        let mats = self.layers[p.layer].mats;
        let (mut gate, mut up) = (vec![0.0; n * s.ff], vec![0.0; n * s.ff]);
        self.mul(host, 4, &mats[4], n, &x, &mut gate);
        self.mul(host, 5, &mats[5], n, &x, &mut up);
        wide(avx2, || gate.iter_mut().zip(&up).for_each(|(g, u)| *g = *g / (1.0 + exp(-*g)) * u));
        self.mul(host, 6, &mats[6], n, &gate, &mut x);
        axpy(&mut p.h, 1.0, &x);
    }

    /// Tutto alle schede, anche se sono più lente: per le prove.
    pub fn all_gpu(&mut self) {
        self.pace.all_gpu = true;
    }

    /// Per ogni matrice: µs per parola di processore e schede, e chi la fa. Vuoto finché si misura.
    pub fn pace(&self) -> Vec<(&'static str, f32, f32, bool)> {
        if self.pace.passes[1] < Pace::LEARN || self.pace.no_gpu {
            return Vec::new();
        }
        NAMES.iter().copied().chain(["output"]).enumerate().map(|(i, n)| (n, self.pace.us[i][0], self.pace.us[i][1], self.pace.gpu(i))).collect()
    }
    /// Byte dei pesi in memoria.
    pub fn bytes(&self) -> usize {
        self.weights.bytes
    }
}

/// Le due forme di matrice, per chi prepara i programmi delle schede.
pub const FORMS: [Form; 2] = [Form::Q4, Form::Q8];
