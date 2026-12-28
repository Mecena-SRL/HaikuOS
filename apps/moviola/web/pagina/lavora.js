// Moviola gira qui dentro: il programma (moviola.wasm) disegna sulla tela, legge i file a pezzi e dà il suono.
// La pagina (index.html) manda mano, tasti e file; qui si tengono anche il film e i filmati, nel deposito del browser.
'use strict';
const CURSORI = ['default', 'grabbing', 'ew-resize', 'ns-resize', 'crosshair', 'text'];
const PROVA = [['onde', 'Onde'], ['spiaggia', 'Spiaggia 9'], ['tramonto', 'Tramonto sul mare'], ['dune', 'Dune 3'], ['aurora', 'Aurora boreale'],
  ['citta', 'Città che dorme'], ['sereno', 'Sereno'], ['gabbiani', 'Gabbiani'], ['vento', 'Vento']];
const lettore = new FileReaderSync(), scrittore = new TextEncoder(), decodifica = new TextDecoder(), ora = () => performance.now();
let w, modulo, tela, penna, mac = 0, misura = [1410, 870, 256], cursore = 0, grido = '', cadute = [];
let file = [], eventi = [], atteso = false;

const mem = (p, n, T = Uint8Array) => new T(w.memory.buffer, p, n);
const metti = b => { mem(w.appoggio(b.length), b.length).set(b); return b.length; };
const testo = (p, n) => decodifica.decode(mem(p, n));
const dice = s => w.dice(metti(scrittore.encode(s)));

// ---- il deposito: il diario in due copie, un pezzo per gesto, e i filmati
const deposito = {
  db: null, quanti: [0, 0],
  async apri() {
    try {
      this.db = await new Promise((si, no) => {
        const q = indexedDB.open('moviola', 1);
        q.onupgradeneeded = () => { q.result.createObjectStore('carte'); q.result.createObjectStore('file'); };
        q.onsuccess = () => si(q.result); q.onerror = () => no(q.error); q.onblocked = no;
      });
      return await Promise.all([0, 1].map(async c => {
        const v = await this.chiedi('carte', s => s.getAll(IDBKeyRange.bound([c, 0], [c, Infinity])));
        this.quanti[c] = v.length;
        return new Uint8Array(await new Blob(v).arrayBuffer());
      }));
    } catch (e) { console.warn('deposito', e); return [new Uint8Array(), new Uint8Array()]; }
  },
  chiedi(dove, f, come = 'readonly') {
    return new Promise((si, no) => {
      const t = this.db.transaction(dove, come), q = f(t.objectStore(dove));
      t.oncomplete = () => si(q && q.result); t.onerror = t.onabort = () => no(t.error);
    });
  },
  scrivi(f) {
    if (!this.db) return this.guasto();
    this.chiedi('carte', f, 'readwrite').catch(e => { console.warn(e); this.guasto(); });
  },
  guasto() { setTimeout(() => { dice('Qui non riesco a salvare: tieni una copia del film col menu Moviola'); sveglia(); }); },
  aggiungi(c, b) { this.scrivi(s => s.put(b, [c, this.quanti[c]++])); },
  riscrivi(c, b) { this.scrivi(s => { s.delete(IDBKeyRange.bound([c, 0], [c, Infinity])); this.quanti[c] = 1; s.put(b, [c, 0]); }); },
  async tieni(f) {
    if (!this.db || f.size > 2 ** 31) return;
    const { quota = 0, usage = 0 } = await navigator.storage?.estimate?.() ?? {};
    if (quota - usage > f.size * 1.5) await this.chiedi('file', s => { s.put({ nome: f.name, b: f }, [f.name, f.size]); }, 'readwrite').catch(e => console.warn('file', e));
  },
};

// ---- il suono: si tiene avanti di un quarto di secondo; quanto se n'è sentito lo dice chi suona, se c'è, o l'orologio
const suono = {
  porta: null, dati: 0, sentiti: 0, quando: 0, volta: 0, vista: 0, ritardo: 0,
  attacca(p) { this.porta = p; p.onmessage = ({ data: [v, n] }) => { if (v === this.volta) { this.vista = v; this.sentiti = n; this.quando = ora(); } }; p.postMessage(this.volta); },
  zitto() { this.volta++; this.dati = this.sentiti = 0; this.quando = ora(); this.porta?.postMessage(this.volta); },
  coda() {
    const d = ora() - this.quando, parte = this.porta && this.vista !== this.volta;
    return Math.max(0, this.dati - this.sentiti - (parte ? Math.max(0, d - 250) : d) * 48) + (this.porta ? this.ritardo * 48000 : 0);
  },
  dai() {
    while (this.coda() < 12000) {
      const p = w.suono(2400);
      if (!p) return;
      const b = mem(p, 4800, Float32Array).slice();
      this.dati += 2400;
      this.porta?.postMessage(b, [b.buffer]);
    }
  },
};

const guscio = {
  leggi(id, da, p, n) {
    try { const b = new Uint8Array(lettore.readAsArrayBuffer(file[id].slice(da, da + n))); mem(p, b.length).set(b); return b.length; } catch (e) { console.warn('leggi', e); return 0; }
  },
  ora,
  scegli: () => postMessage({ scegli: 1 }),
  salva(p, n, q, m) { const b = mem(q, m).slice(); postMessage({ salva: testo(p, n), b }, [b.buffer]); },
  zitto: () => suono.zitto(),
  aggiungi: (c, p, n) => deposito.aggiungi(c, mem(p, n).slice()),
  riscrivi: (c, p, n) => deposito.riscrivi(c, mem(p, n).slice()),
  grida(p, n) { grido = testo(p, n); console.error(grido); },
};

function arriva(f, ritrova = 0) {
  file.push(f);
  return w.arriva(file.length - 1, f.size, metti(scrittore.encode(f.name)), ritrova);
}
const fa = {
  misura(m) { misura = m; tela.width = m[0]; tela.height = m[1]; w.misura(...m); w.ridisegna(); },
  mosso: m => w.mosso(...m), fuori: () => w.fuori(), giu: m => w.giu(...m), su: () => w.su(), rotella: m => w.rotella(...m),
  // [nome del tasto, ciò che scrive, è tenuto giù]
  tasto([nome, s, ancora]) {
    if ((!ancora || /[←→↑↓,.⌫]|Canc/.test(nome)) && w.tasto(metti(scrittore.encode(nome)))) return;
    if (s) w.scrive(metti(scrittore.encode(s)));
  },
  scrive: s => w.scrive(metti(scrittore.encode(s))),
  file(v) { for (const f of v) if (arriva(f) === 1) deposito.tieni(f); },
  dice,
  suono([p, r]) { if (p) suono.attacca(p); suono.ritardo = r; },
};
const canale = new MessageChannel();
canale.port1.onmessage = passo;
/// Fra poco un giro: subito, se c'è da fare.
function sveglia(fra = 0) {
  if (atteso && !(fra === 0 && atteso !== true)) return;
  clearTimeout(atteso);
  if (fra) atteso = setTimeout(passo, fra); else { atteso = true; canale.port2.postMessage(0); }
}
function passo() {
  atteso = false;
  try {
    const v = eventi; eventi = [];
    v.forEach(([c, x], i) => { if (c !== 'mosso' || v[i + 1]?.[0] !== 'mosso') fa[c](x); });
    const t = ora(), moto = w.in_moto(), quanto = moto ? 24 : 12;
    w.data(Date.now() / 1000);
    const ancora = w.giro(suono.coda(), quanto);
    if (w.in_moto()) suono.dai();
    const n = w.disegna(), r = mem(w.dove(), n * 4, Int32Array);
    for (let i = 0, p = w.pixel(); i < n; i++) {
      const [x, y, l, h] = r.subarray(4 * i);
      penna.putImageData(new ImageData(mem(p, l * h * 4, Uint8ClampedArray), l, h), x, y);
      p += l * h * 4;
    }
    const c = w.puntatore();
    if (c !== cursore) postMessage({ cursore: CURSORI[cursore = c] });
    if (ancora) sveglia(ora() - t < quanto ? 6 : 0);
  } catch (e) { caduta(e); }
}
onmessage = ({ data }) => {
  if (data.tela) return nasci(data);
  for (const c in data) eventi.push([c, data[c]]);
  if (w) sveglia();
};

// ---- nascere, e rinascere: ogni gesto è già salvato, quindi se il programma cade si riapre da dov'era
async function nasci(d) {
  ({ tela, mac, misura } = d);
  penna = tela.getContext('2d', { alpha: false });
  const m = WebAssembly.compileStreaming(fetch('moviola.wasm')).catch(async () => WebAssembly.compile(await (await fetch('moviola.wasm')).arrayBuffer()));
  modulo = await m;
  await accendi();
}
async function accendi() {
  const carte = await deposito.apri(), nuovo = !carte[0].length && !carte[1].length;
  w = (await WebAssembly.instantiate(modulo, { guscio })).exports;
  metti(new Uint8Array(await new Blob(carte).arrayBuffer()));
  w.apri(carte[0].length, carte[1].length, Date.now() / 1000, mac);
  fa.misura(misura);
  passo();
  if (nuovo) await prova();
  else if (deposito.db) for (const x of await deposito.chiedi('file', s => s.getAll())) arriva(x.b.name ? x.b : new File([x.b], x.nome), 1);
  sveglia();
}
async function prova() {
  dice('Preparo il film di prova…'); sveglia();
  try {
    const v = await Promise.all(PROVA.map(async ([f, nome]) => {
      const r = await fetch(f + '.mp4');
      if (!r.ok) throw new Error(f + ' ' + r.status);
      return new File([await r.blob()], nome + '.mp4');
    }));
    for (const f of v) { arriva(f); deposito.tieni(f); }
    w.prova(); dice('');
  } catch (e) { console.warn('prova', e); dice(''); }
}
function caduta(e) {
  console.error(e);
  w = null; eventi = [];
  cadute = cadute.filter(t => ora() - t < 20000).concat(ora());
  const che = grido || String(e);
  grido = '';
  if (cadute.length > 3) return postMessage({ caduta: che });
  suono.zitto(); file = [];
  accendi().then(() => { dice('Moviola si era fermata: ho riaperto il film da dov’era'); sveglia(); });
}
