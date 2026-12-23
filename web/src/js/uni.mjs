// Fa `web/src/js/uni.bin` con i dati Unicode di Node (ICU): `node web/src/js/uni.mjs CARTELLA_TEST262 USCITA`.
// I nomi delle proprietà vengono dalla suite test262, gli insiemi e le scomposizioni da ICU.
import fs from 'node:fs';
const [dir, out] = process.argv.slice(2);
const gen = `${dir}/test/built-ins/RegExp/property-escapes/generated`;

const varint = (o, n) => { while (n > 127) { o.push(n & 127 | 128); n = Math.floor(n / 128); } o.push(n); };
const text = (o, s) => { const b = Buffer.from(s); varint(o, b.length); o.push(...b); };
const all = [];
for (let c = 0; c < 0x110000; c++) all.push(String.fromCodePoint(c));
const ranges = (name) => {
  const re = new RegExp(`^\\p{${name}}$`, 'u'), r = [];
  for (let c = 0; c < 0x110000; c++) {
    if (!re.test(all[c])) continue;
    const l = r[r.length - 1];
    if (l && l[1] === c - 1) l[1] = c; else r.push([c, c]);
  }
  return r;
};

// proprietà: tipo, nomi, insiemi da cui parte, differenze (basi e differenze si sommano senza riporto)
const props = [];
for (const f of fs.readdirSync(gen).filter((f) => f.endsWith('.js'))) {
  const names = [...fs.readFileSync(`${gen}/${f}`, 'utf8').matchAll(/\/\^\\p\{([^}]+)\}\+\$\/u/g)].map((m) => m[1]);
  const kind = f.startsWith('General_') ? 'g' : f.startsWith('Script_Ext') ? 'x' : f.startsWith('Script_') ? 's' : 'b';
  const short = [...new Set(names.map((n) => n.split('=').pop()))].sort((a, b) => a.length - b.length);
  props.push({ kind, short, r: ranges(names[0]) });
}
const edges = (r) => r.flatMap(([a, b]) => [a, b + 1]);
const xor = (a, b) => {
  const o = [];
  for (let i = 0, j = 0; i < a.length || j < b.length;) {
    if (j >= b.length || a[i] < b[j]) o.push(a[i++]); else if (i >= a.length || b[j] < a[i]) o.push(b[j++]); else { i++; j++; }
  }
  return o;
};
const pack = (e) => { const o = []; let at = 0; for (const x of e) { varint(o, x - at); at = x; } return o; };
const size = (e) => { let n = 0, at = 0; for (const x of e) { const d = x - at; n += d < 128 ? 1 : d < 16384 ? 2 : 3; at = x; } return n; };
const leaf = /^(L[ultmo]|M[nce]|N[dlo]|P[cdseifo]|S[mcko]|Z[slp]|C[cfosn])$/;
const rank = (p) => p.kind === 'g' ? (leaf.test(p.short[0]) ? 0 : 1) : p.kind === 'b' ? 2 : p.kind === 's' ? 3 : 4;
props.sort((a, b) => rank(a) - rank(b) || b.r.length - a.r.length || (a.short[0] < b.short[0] ? -1 : 1));
const P = [], done = [];
for (const p of props) {
  let e = edges(p.r), from = [], cost = size(e);
  const own = p.kind === 'x' ? done.filter((q) => q.kind === 's' && q.short[0] === p.short[0]) : p.kind === 's' ? done.filter((q) => rank(q) === 0) : done;
  for (;;) {
    let best = null;
    for (const q of own) {
      if (from.includes(q)) continue;
      const x = xor(e, q.e), n = size(x) + q.short[0].length + 1;
      if (n < cost && (!best || n < best.n)) best = { q, x, n };
    }
    if (!best) break;
    from.push(best.q);
    [e, cost] = [best.x, best.n];
  }
  done.push({ ...p, e: edges(p.r) });
  // le estensioni di una scrittura uguali alla scrittura non si scrivono
  if (p.kind === 'x' && !e.length) continue;
  P.push(p.kind.charCodeAt(0));
  text(P, p.short.join(','));
  text(P, from.map((q) => q.short[0]).join(','));
  const d = pack(e);
  varint(P, d.length);
  for (const x of d) P.push(x);
}

// classi di combinazione: si ricavano dall'ordine che ICU dà a due segni
const known = [[1, 0x334], [7, 0x93c], [8, 0x3099], [9, 0x94d], [10, 0x5b0], [11, 0x5b1], [12, 0x5b2], [13, 0x5b3], [14, 0x5b4], [15, 0x5b5], [16, 0x5b6], [17, 0x5b7], [18, 0x5b8], [19, 0x5b9], [20, 0x5bb], [21, 0x5bc], [22, 0x5bd],
  [23, 0x5bf], [24, 0x5c1], [25, 0x5c2], [26, 0xfb1e], [27, 0x64b], [28, 0x64c], [29, 0x64d], [30, 0x618], [31, 0x619], [32, 0x61a], [33, 0x651], [34, 0x652], [35, 0x670], [36, 0x711], [84, 0xc55], [91, 0xc56],
  [103, 0xe38], [107, 0xe48], [118, 0xeb8], [122, 0xec8], [129, 0xf71], [130, 0xf72], [132, 0xf74], [202, 0x321], [214, 0x1dce], [216, 0x31b], [218, 0x302a], [220, 0x316], [222, 0x59a], [224, 0x302e],
  [226, 0x1d16d], [228, 0x5ae], [230, 0x300], [232, 0x315], [233, 0x35c], [234, 0x35d], [240, 0x345]];
const swaps = (a, b) => (all[a] + all[b]).normalize('NFD') !== all[a].normalize('NFD') + all[b].normalize('NFD');
const C = [];
let run = null, at = 0;
const mark = /\p{M}/u;
const flush = () => { if (run) { varint(C, run[0] - at); varint(C, run[1] - run[0]); C.push(run[2]); at = run[1] + 1; run = null; } };
for (let c = 0x300; c < 0x110000; c++) {
  let k = 0;
  if (mark.test(all[c]) && all[c].normalize('NFD') === all[c]) {
    // si scambia con una classe più alta messa prima, o con una più bassa messa dopo
    const lo = known.filter(([, m]) => swaps(c, m)).map((x) => x[0]), hi = known.filter(([, m]) => swaps(m, c)).map((x) => x[0]);
    if (lo.length || hi.length) {
      const mid = known.map((x) => x[0]).filter((x) => !lo.includes(x) && !hi.includes(x));
      // una classe senza segno di riferimento sta appena sotto quella dopo
      k = mid.length ? mid[0] : Math.min(...hi) - 1;
    }
  }
  if (run && (run[2] !== k || run[1] !== c - 1)) flush();
  if (k) { if (run) run[1] = c; else run = [c, c, k]; }
}
flush();

// scomposizioni complete (0 canonica, 1 di compatibilità) e coppie da ricomporre
const D = [], K = [], pairs = [];
const step = 32;
const table = (items, write) => {
  // ogni `step` voci un punto d'accesso: chiave (3 byte) e posto nei dati (3 byte)
  const idx = [], data = [];
  let last = 0;
  items.forEach((x, i) => {
    varint(data, x[0] - last);
    last = x[0];
    if (i % step === 0) { const n = data.length; idx.push(last & 255, last >> 8 & 255, last >> 16, n & 255, n >> 8 & 255, n >> 16); }
    write(data, x);
  });
  const o = [];
  varint(o, idx.length / 6);
  return o.concat(idx, data);
};
const can = [], kom = [];
for (let c = 0x80; c < 0x110000; c++) {
  if ((c >= 0xac00 && c < 0xd7a4) || (c >= 0xd800 && c < 0xe000)) continue;
  const s = all[c], d = s.normalize('NFD'), k = s.normalize('NFKD');
  if (d !== s) can.push([c, d]);
  if (k !== d) kom.push([c, k]);
  if (d !== s && s.normalize('NFC') === s) {
    const v = [...d], b = v.pop(), a = v.join('').normalize('NFC');
    if ([...a].length !== 1) throw new Error(`coppia ${c.toString(16)}`);
    pairs.push([a.codePointAt(0), b.codePointAt(0), c]);
  }
}
pairs.sort((x, y) => x[0] - y[0] || x[1] - y[1]);
const T1 = table(can, (o, x) => text(o, x[1])), T2 = table(kom, (o, x) => text(o, x[1])), T3 = table(pairs, (o, x) => { varint(o, x[1]); varint(o, x[2]); });

// sequenze di emoji (`\p{RGI_Emoji}`…): alfabeto delle code, poi per ogni proprietà intervalli di primi caratteri con una coda
const TONES = [0x1f3fb, 0x1f3fc, 0x1f3fd, 0x1f3fe, 0x1f3ff], tone = (c) => TONES.includes(c);
const seqs = ['Basic_Emoji', 'Emoji_Keycap_Sequence', 'RGI_Emoji_Modifier_Sequence', 'RGI_Emoji_Flag_Sequence', 'RGI_Emoji_Tag_Sequence', 'RGI_Emoji_ZWJ_Sequence'].map((name) => {
  const src = fs.readFileSync(`${gen}/strings/${name}.js`, 'utf8').split('matchStrings: [')[1].split(']')[0];
  const all = [...src.matchAll(/"([^"]+)"/g)].map((m) => [...JSON.parse(`"${m[1].replace(/\\u\{([^}]+)\}|\\x(..)/g, (_, u, x) => String.fromCodePoint(parseInt(u || x, 16)))}"`)].map((c) => c.codePointAt(0)));
  // i toni di pelle: 0 = uno qualsiasi, 1 = uno diverso da quelli già messi
  const by = new Map();
  for (const v of all) {
    const k = v.map((c, i) => i && tone(c) ? 't' : c).join();
    by.set(k, [...by.get(k) || [], v]);
  }
  const out = [];
  for (const v of by.values()) {
    const at = v[0].flatMap((c, i) => i && tone(c) ? [i] : []), same = v.some((s) => at.length > 1 && s[at[0]] === s[at[1]]);
    if (at.length && v.length === (at.length === 1 ? 5 : same ? 25 : 20)) out.push(v[0].map((c, i) => i === at[0] ? 0 : i === at[1] ? +!same : c)); else out.push(...v);
  }
  out.sort((a, b) => a.slice(1).join() < b.slice(1).join() ? -1 : a.slice(1).join() > b.slice(1).join() ? 1 : a[0] - b[0]);
  return { name, out };
});
const abc = [...new Set([0, 1, ...seqs.flatMap((s) => s.out.flatMap((v) => v.slice(1)))])].sort((a, b) => a - b);
const E = [];
varint(E, abc.length);
abc.forEach((c, i) => varint(E, c - (abc[i - 1] || 0)));
for (const { name, out } of seqs) {
  const d = [];
  let i = 0, last = '';
  while (i < out.length) {
    const tail = out[i].slice(1), k = tail.join();
    let n = 1;
    while (i + n < out.length && out[i + n].slice(1).join() === k && out[i + n][0] === out[i][0] + n) n++;
    // stessa coda della voce prima: si scrive solo la distanza
    const more = i > 0 && last === k;
    varint(d, more ? 0 : tail.length + 1);
    if (!more) tail.forEach((c) => d.push(abc.indexOf(c)));
    varint(d, out[i][0] - (more ? out[i - 1][0] + 1 : 0));
    varint(d, n - 1);
    last = k;
    i += n;
  }
  text(E, name);
  varint(E, d.length);
  for (const x of d) E.push(x);
}
if (abc.length > 127) throw new Error('alfabeto troppo lungo');

const file = [];
for (const s of [P, C, T1, T2, T3, E]) file.push(s.length & 255, s.length >> 8 & 255, s.length >> 16);
fs.writeFileSync(out, Buffer.concat([file, P, C, T1, T2, T3, E].map((x) => Buffer.from(x))));
console.log({ props: P.length, classi: C.length, canoniche: [can.length, T1.length], compat: [kom.length, T2.length], coppie: [pairs.length, T3.length], emoji: [abc.length, seqs.map((s) => s.out.length).join(), E.length], n: props.length });
