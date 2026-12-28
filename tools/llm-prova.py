#!/usr/bin/env python3
"""Fa il modellino di prova di `llm/`: impara a scrivere dai documenti di questo repository, in pochi minuti
sul processore. Così le prove hanno un modello vero, piccolo e nostro.

Serve: pip install jax optax "tokenizers<0.22" gguf numpy
Uso: python3 tools/llm-prova.py uscita.gguf [passi]
"""
import glob, sys, time
import gguf, jax, jax.numpy as jnp, numpy as np, optax
from tokenizers import Tokenizer, models, pre_tokenizers
from tokenizers.trainers import BpeTrainer

OUT, STEPS = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 1500
VOCAB, DIM, LAYERS, HEADS, KV, FF, CTX = 1024, 128, 4, 4, 2, 256, 256
HD = DIM // HEADS

text = "\n\n".join(open(f, encoding="utf-8").read() for f in sorted(glob.glob("docs/*.md")))
# Solo le frasi: niente tabelle, codice e titoli.
lines = [l.strip().lstrip("-*0123456789. ").replace("**", "").replace("`", "") for l in text.split("\n")]
text = "\n".join(l for l in lines if len(l) > 60 and not l.startswith(("|", "#", ">", "[")) and "http" not in l)

tok = Tokenizer(models.BPE())
tok.pre_tokenizer = pre_tokenizers.ByteLevel(add_prefix_space=False)
tok.train_from_iterator(text.split("\n"), BpeTrainer(vocab_size=VOCAB - 1, special_tokens=["<|endoftext|>"], initial_alphabet=pre_tokenizers.ByteLevel.alphabet()))
ids = np.array(tok.encode(text).ids, np.int32)
print(len(text), "caratteri,", len(ids), "token")


def init(key):
    ks = iter(jax.random.split(key, 99))
    m = lambda r, c, s=1.0: jax.random.normal(next(ks), (r, c)) * s / np.sqrt(c)
    layer = lambda: dict(q=m(DIM, DIM), k=m(KV * HD, DIM), v=m(KV * HD, DIM), o=m(DIM, DIM, 0.3), g=m(FF, DIM), u=m(FF, DIM), d=m(DIM, FF, 0.3), n1=jnp.ones(DIM), n2=jnp.ones(DIM))
    return dict(e=jax.random.normal(next(ks), (VOCAB, DIM)) * 0.05, n=jnp.ones(DIM), l=[layer() for _ in range(LAYERS)])


norm = lambda x, w: x * w / jnp.sqrt(jnp.mean(x * x, -1, keepdims=True) + 1e-5)


def rope(x):  # (B, T, H, HD), coppie vicine
    f = 10000.0 ** (-jnp.arange(0, HD, 2) / HD)
    a = jnp.arange(x.shape[1])[:, None] * f
    s, c = jnp.sin(a)[None, :, None], jnp.cos(a)[None, :, None]
    p, q = x[..., ::2], x[..., 1::2]
    return jnp.stack([p * c - q * s, p * s + q * c], -1).reshape(x.shape)


def forward(p, t):
    b, n = t.shape
    x, mask = p["e"][t], jnp.tril(jnp.ones((n, n), bool))
    for l in p["l"]:
        h = norm(x, l["n1"])
        q = rope((h @ l["q"].T).reshape(b, n, HEADS, HD))
        k = jnp.repeat(rope((h @ l["k"].T).reshape(b, n, KV, HD)), HEADS // KV, 2)
        v = jnp.repeat((h @ l["v"].T).reshape(b, n, KV, HD), HEADS // KV, 2)
        a = jnp.where(mask, jnp.einsum("bthd,bshd->bhts", q, k) / np.sqrt(HD), -1e9)
        x = x + jnp.einsum("bhts,bshd->bthd", jax.nn.softmax(a), v).reshape(b, n, DIM) @ l["o"].T
        h = norm(x, l["n2"])
        x = x + (jax.nn.silu(h @ l["g"].T) * (h @ l["u"].T)) @ l["d"].T
    return norm(x, p["n"]) @ p["e"].T


loss = lambda p, t: optax.softmax_cross_entropy_with_integer_labels(forward(p, t[:, :-1]), t[:, 1:]).mean()
opt = optax.chain(optax.clip_by_global_norm(1.0), optax.adamw(optax.warmup_cosine_decay_schedule(0, 4e-3, 100, STEPS, 1e-4), weight_decay=0.05))


@jax.jit
def step(p, o, t):
    l, g = jax.value_and_grad(loss)(p, t)
    u, o = opt.update(g, o, p)
    return optax.apply_updates(p, u), o, l


p = init(jax.random.PRNGKey(1))
o, rng, t0 = opt.init(p), np.random.default_rng(1), time.time()
for i in range(STEPS):
    at = rng.integers(0, len(ids) - 129, 24)
    p, o, l = step(p, o, jnp.asarray(np.stack([ids[a:a + 129] for a in at])))
    if i % 100 == 0 or i == STEPS - 1:
        print(i, float(l), f"{time.time() - t0:.0f}s", flush=True)

w = gguf.GGUFWriter(OUT, "llama")
w.add_name("prova"); w.add_context_length(CTX); w.add_embedding_length(DIM); w.add_block_count(LAYERS)
w.add_feed_forward_length(FF); w.add_head_count(HEADS); w.add_head_count_kv(KV); w.add_layer_norm_rms_eps(1e-5)
w.add_rope_dimension_count(HD); w.add_rope_freq_base(10000.0); w.add_vocab_size(VOCAB)
words = [""] * VOCAB
for s, i in tok.get_vocab().items():
    words[i] = s
words = [s or f"<vuoto{i}>" for i, s in enumerate(words)]
w.add_tokenizer_model("gpt2"); w.add_tokenizer_pre("gpt-2"); w.add_token_list(words)
w.add_token_types([3 if s.startswith("<") and len(s) > 4 else 1 for s in words])
import json
w.add_token_merges([" ".join(m) if isinstance(m, list) else m for m in json.loads(tok.to_str())["model"]["merges"]])
w.add_eos_token_id(0)
Q = gguf.GGMLQuantizationType


def put(name, a, q=Q.Q4_0):
    a = np.asarray(a, np.float32)
    if a.ndim == 1:
        w.add_tensor(name, a)
    else:
        w.add_tensor(name, gguf.quants.quantize(a, q), raw_dtype=q)


put("token_embd.weight", p["e"], Q.Q8_0); put("output_norm.weight", p["n"])
for i, l in enumerate(p["l"]):
    for n, k in dict(attn_q="q", attn_k="k", attn_v="v", attn_output="o", ffn_gate="g", ffn_up="u", ffn_down="d", attn_norm="n1", ffn_norm="n2").items():
        put(f"blk.{i}.{n}.weight", l[k])
w.write_header_to_file(); w.write_kv_data_to_file(); w.write_tensors_to_file(); w.close()
