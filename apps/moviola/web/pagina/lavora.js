// Moviola gira qui dentro: il programma (moviola.wasm) disegna sulla tela, legge i file a pezzi e dà il suono.
// La pagina (index.html) manda mano, tasti e file; qui si tengono anche il film e i filmati, nel deposito del browser.
'use strict';
const CURSORI = ['default', 'grabbing', 'ew-resize', 'ns-resize', 'crosshair', 'text'];
const PROVA = [['onde', 'Onde'], ['spiaggia', 'Spiaggia 9'], ['tramonto', 'Tramonto sul mare'], ['dune', 'Dune 3'], ['aurora', 'Aurora boreale'],
  ['citta', 'Città che dorme'], ['sereno', 'Sereno'], ['gabbiani', 'Gabbiani'], ['vento', 'Vento']];
const lettore = new FileReaderSync(), scrittore = new TextEncoder(), decodifica = new TextDecoder(), ora = () => performance.now();
let w, modulo, tela, penna, mac = 0, misura = [1410, 870, 256], cursore = 0, grido = '', cadute = [];
let file = [], eventi = [], atteso = false, cambia = null, arrivi = [];

const mem = (p, n, T = Uint8Array) => new T(w.memory.buffer, p, n);
const metti = b => { mem(w.appoggio(b.length), b.length).set(b); return b.length; };
const testo = (p, n) => decodifica.decode(mem(p, n));
const dice = s => w.dice(metti(scrittore.encode(s)));

// ---- il deposito: di ogni film il diario in due copie, un pezzo per gesto, e com'era il banco; i filmati sono di tutti
const deposito = {
  db: null, film: 1, elenco: [], quanti: [0, 0], visto: '', fra: 0, tenuti: 0,
  /// Il film numero `n`, o l'ultimo aperto: le due copie del suo diario.
  async apri(n) {
    try {
      this.db ??= await new Promise((si, no) => {
        const q = indexedDB.open('moviola', 1);
        q.onupgradeneeded = () => ['film', 'carte', 'file'].forEach(s => q.result.createObjectStore(s));
        q.onsuccess = () => si(q.result); q.onerror = () => no(q.error); q.onblocked = no;
      });
      this.elenco = (await this.chiedi('film', s => s.getAll())).sort((a, b) => b.quando - a.quando);
      this.film = n ?? this.elenco[0]?.id ?? 1;
      return await Promise.all([0, 1].map(async c => {
        const v = await this.chiedi('carte', s => s.getAll(this.tutto(c)));
        this.quanti[c] = v.length;
        return new Uint8Array(await new Blob(v).arrayBuffer());
      }));
    } catch (e) { console.warn('deposito', e); return [new Uint8Array(), new Uint8Array()]; }
  },
  tutto(c) { return IDBKeyRange.bound([this.film, c, 0], [this.film, c, Infinity]); },
  /// Come si chiama il film e com'è il banco, se è cambiato.
  ricorda() {
    if (!this.db || !w) return;
    const n = w.vista(), s = testo(w.appoggio(0), n), [nome, vista] = s.split('\n');
    if (s !== this.visto) this.chiedi('film', t => { t.put({ id: this.film, nome, vista, quando: Date.now() }, this.film); }, 'readwrite').catch(e => console.warn('film', e));
    this.visto = s;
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
  aggiungi(c, b) { this.scrivi(s => s.put(b, [this.film, c, this.quanti[c]++])); },
  riscrivi(c, b) { this.scrivi(s => { s.delete(this.tutto(c)); this.quanti[c] = 1; s.put(b, [this.film, c, 0]); }); },
  /// Una copia dei filmati, finché sono pochi: il girato di un film vero resta dov'è, e riaprendo si trascina di nuovo.
  async tieni(f) {
    if (!this.db || this.tenuti + f.size > 4 * 2 ** 30) return;
    this.tenuti += f.size;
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

// ---- la scheda video: decodifica al posto del programma, e i fotogrammi restano da lei finché non servono
const schede = [], lettura = new OffscreenCanvas(16, 16).getContext('2d', { alpha: false, willReadFrequently: false });
const video = {
  scheda_apri(p, n, q, m, w, h) {
    if (!self.VideoDecoder) return -1;
    const conf = { codec: testo(p, n), codedWidth: w, codedHeight: h, optimizeForLatency: true };
    if (m) conf.description = mem(q, m).slice();
    const penna = new OffscreenCanvas(16, 16).getContext('2d', { alpha: false, willReadFrequently: false });
    return schede.push({ conf, penna, foto: new Map(), usciti: [], guasti: 0, venuti: 0, chiave: true, quando: 0, dec: null }) - 1;
  },
  scheda_chiudi(i) {
    const s = schede[i];
    if (s.dec && s.dec.state !== 'closed') s.dec.close();
    s.foto.forEach(b => b.close());
    schede[i] = null;
  },
  scheda_riparti(i, w, h) {
    const s = schede[i], t = s.penna.canvas;
    if (t.width !== w || t.height !== h) { t.width = w; t.height = h; s.penna.imageSmoothingQuality = 'medium'; }
    s.usciti = []; s.chiave = true; s.venuti = 0; s.quando = ora();
    if (s.dec && s.dec.state !== 'closed') s.dec.reset();
    else s.dec = new VideoDecoder({ output: f => uscito(s, f), error: e => guasta(s, e) });
    try { s.dec.configure(s.conf); } catch (e) { guasta(s, e); }
  },
  scheda_posto: i => +(schede[i].dec.decodeQueueSize < 6),
  scheda_dai(i, n, serve, p, q) {
    const s = schede[i];
    s.quando = ora();
    // Il tempo di un pacchetto è il suo numero, e se se ne vuole l'immagine.
    try { s.dec.decode(new EncodedVideoChunk({ type: s.chiave ? 'key' : 'delta', timestamp: 2 * n + serve, data: mem(p, q) })); s.chiave = false; } catch (e) { guasta(s, e); }
  },
  scheda_svuota(i, subito) {
    const s = schede[i];
    if (!subito && (s.dec.decodeQueueSize || ora() - s.quando < 120)) return 0;
    if (s.dec.state === 'configured') s.dec.flush().then(() => { s.usciti.push(-4); sveglia(); }, () => {});
    return 1;
  },
  scheda_esce: i => schede[i].usciti.shift() ?? -1,
  scheda_immagine(i, n, w, h, p) {
    const c = lettura.canvas;
    if (c.width < w || c.height < h) { c.width = Math.max(c.width, w); c.height = Math.max(c.height, h); lettura.imageSmoothingQuality = 'medium'; }
    lettura.drawImage(schede[i].foto.get(n), 0, 0, w, h);
    mem(p, w * h * 4).set(lettura.getImageData(0, 0, w, h).data);
  },
  scheda_butta(i, n) { const f = schede[i].foto; f.get(n)?.close(); f.delete(n); },
};
/// Un fotogramma: se ne tiene una copia della misura che serve, e lui si restituisce subito, se no la scheda si ferma.
function uscito(s, f) {
  const n = Math.floor(f.timestamp / 2);
  s.quando = ora();
  if (f.timestamp % 2) {
    const t = s.penna.canvas;
    s.penna.drawImage(f, 0, 0, t.width, t.height);
    s.foto.get(n)?.close();
    s.foto.set(n, t.transferToImageBitmap());
    s.venuti++; s.usciti.push(n);
    sveglia();
  }
  f.close();
}
/// -2: ha perso tutto, si riparte (il browser spegne chi non lavora da un po'). -3: questo filmato non lo sa leggere.
function guasta(s, e) {
  const spenta = e.name === 'QuotaExceededError';
  if (!spenta) { console.warn('scheda', s.conf.codec, e); s.guasti++; }
  s.usciti.push(spenta || s.venuti && s.guasti < 3 ? -2 : -3);
  sveglia();
}

const guscio = {
  ...video,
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
  film: n => { cambia = n; },
};

function arriva(f, ritrova = 0) {
  file.push(f);
  return w.arriva(file.length - 1, f.size, metti(scrittore.encode(f.name)), ritrova);
}
const e_progetto = f => w.progetto(metti(scrittore.encode(f.name)));
const fa = {
  misura(m) { misura = m; tela.width = m[0]; tela.height = m[1]; w.misura(...m); w.ridisegna(); },
  mosso: m => w.mosso(...m), fuori: () => w.fuori(), giu: m => w.giu(...m), su: () => w.su(), rotella: m => w.rotella(...m),
  // [nome del tasto, ciò che scrive, è tenuto giù]
  tasto([nome, s, ancora]) {
    if ((!ancora || /[←→↑↓,.⌫]|Canc/.test(nome)) && w.tasto(metti(scrittore.encode(nome)))) return;
    if (s) w.scrive(metti(scrittore.encode(s)));
  },
  scrive: s => w.scrive(metti(scrittore.encode(s))),
  // [i file, e dove sono stati lasciati cadere]
  file([v, dove]) {
    // Prima i progetti: così i filmati che arrivano insieme trovano chi li aspetta.
    const p = f => !e_progetto(f);
    if (v.length) arrivi.push({ v: v.sort((a, b) => p(a) - p(b)), dove, i: 0, mie: [], no: 0 });
  },
  dice, lascia: () => deposito.ricorda(),
  suono([p, r]) { if (p) suono.attacca(p); suono.ritardo = r; },
};
/// Apre il prossimo dei file arrivati: uno per volta, perché una cartella può averne centinaia.
function apre() {
  const a = arrivi[0], f = a.v[a.i];
  // Un progetto si apre accanto al film che c'è, non al suo posto.
  if (e_progetto(f) === 2) { cambia = 0; return; }
  a.i++;
  const id = arriva(f);
  if (id > 0) a.mie.push(id);
  if (id > 0 || id < -1) deposito.tieni(f); else if (id) a.progetto = true; else a.no++;
  if (a.i < a.v.length) { if (a.v.length > 9) dice(`Apro ${a.i + 1} di ${a.v.length}…`); return; }
  arrivi.shift();
  if (a.v.length > 9) dice('');
  if (a.dove && a.mie.length) { metti(new Uint8Array(Uint32Array.from(a.mie).buffer)); w.cadono(a.mie.length, ...a.dove); }
  if (w.mancano() || !a.no && !a.progetto) w.chiede_i_file();
  else if (a.no && a.v.length > 1) dice(a.no === 1 ? 'Un file non è di quelli che so leggere: l’ho lasciato fuori' : a.no + ' file non sono di quelli che so leggere: li ho lasciati fuori');
  if (a.progetto && w.mancano()) ritrova();
}
/// I filmati tenuti da parte tornano alle riprese che li aspettano.
async function ritrova() {
  if (!deposito.db) return;
  const v = await deposito.chiedi('file', s => s.getAll()), m = w;
  deposito.tenuti = v.reduce((n, x) => n + x.b.size, 0);
  for (const x of v) if (w === m && w.mancano()) arriva(x.b.name ? x.b : new File([x.b], x.nome), 1);
  if (w === m) w.chiede_i_file();
  sveglia();
}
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
    while (arrivi.length && cambia === null && ora() - t < quanto) apre();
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
    if (cambia !== null) return altro(cambia);
    clearTimeout(deposito.fra);
    if (ancora || arrivi.length) sveglia(ora() - t < quanto ? 6 : 0); else deposito.fra = setTimeout(() => deposito.ricorda(), 700);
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
async function accendi(n) {
  const carte = await deposito.apri(n), io = deposito.elenco.find(f => f.id === deposito.film);
  cambia = null; file = [];
  schede.forEach((s, i) => s && video.scheda_chiudi(i)); schede.length = 0;
  w = (await WebAssembly.instantiate(modulo, { guscio })).exports;
  metti(new Uint8Array(await new Blob(carte).arrayBuffer()));
  w.apri(carte[0].length, carte[1].length, Date.now() / 1000, mac);
  fa.misura(misura);
  if (io) w.riprendi(metti(scrittore.encode(io.vista)));
  w.altri(metti(scrittore.encode(altri().map(f => f.nome).join('\n'))));
  passo();
  if (!deposito.elenco.length && !carte[0].length) await prova();
  else if (!arrivi.length) await ritrova();
  sveglia();
}
const altri = () => deposito.elenco.filter(f => f.id !== deposito.film);
/// Chiude questo film e apre l'`n`-esimo degli altri, o uno nuovo.
function altro(n) {
  deposito.ricorda(); suono.zitto();
  const id = n ? altri()[n - 1].id : Math.max(deposito.film, ...deposito.elenco.map(f => f.id)) + 1;
  w = null;
  accendi(id);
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
  suono.zitto();
  accendi(deposito.film).then(() => { dice('Moviola si era fermata: ho riaperto il film da dov’era'); sveglia(); });
}
