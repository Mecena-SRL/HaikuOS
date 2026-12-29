// Moviola gira qui dentro: il programma (moviola.wasm) disegna sulla tela, legge i file a pezzi e dà il suono.
// La pagina (index.html) manda mano, tasti e file; qui si tengono anche il film e i filmati, nel deposito del browser.
// Lo stesso file, in un secondo lavoratore, fa uscire una consegna mentre nel primo si continua a montare.
'use strict';
const CURSORI = ['default', 'grabbing', 'ew-resize', 'ns-resize', 'crosshair', 'text'];
const PROVA = [['onde', 'Onde'], ['spiaggia', 'Spiaggia 9'], ['tramonto', 'Tramonto sul mare'], ['dune', 'Dune 3'], ['aurora', 'Aurora boreale'],
  ['citta', 'Città che dorme'], ['sereno', 'Sereno'], ['gabbiani', 'Gabbiani'], ['vento', 'Vento']];
const lettore = new FileReaderSync(), scrittore = new TextEncoder(), decodifica = new TextDecoder(), ora = () => performance.now();
let w, modulo, tela, penna, mac = 0, misura = [1410, 870, 256], cursore = 0, grido = '', cadute = [];
let file = [], eventi = [], atteso = false, cambia = null, arrivi = [], preso = false, nascosta = false;

const mem = (p, n, T = Uint8Array) => new T(w.memory.buffer, p, n);
const metti = b => { mem(w.appoggio(b.length), b.length).set(b); return b.length; };
const testo = (p, n) => decodifica.decode(mem(p, n));
const metti_testo = s => metti(scrittore.encode(s)), dice = s => w?.dice(metti_testo(s));
/// Com'è il banco: il nome del film e, dopo un a capo, il resto.
const banco = () => { const n = w.vista(); return testo(w.appoggio(0), n); };

// ---- il deposito: di ogni film il diario in due copie, un pezzo per gesto, e com'era il banco; i filmati sono di tutti
const deposito = {
  /// `io`: la riga del film aperto. `uid` è lo stesso su ogni computer; `lungo` sono i byte del diario, e `finto` quelli che aveva appena nato.
  db: null, io: null, elenco: [], posti: [0, 0], visto: '', fra: 0, tenuti: 0, fila: [], scrive: null,
  /// Il film numero `n`, o l'ultimo aperto: le due copie del suo diario.
  async apri(n) {
    await this.scrive;
    this.io = null;
    try {
      this.db ??= await new Promise((si, no) => {
        const q = indexedDB.open('moviola', 1);
        q.onupgradeneeded = () => ['film', 'carte', 'file'].forEach(s => q.result.createObjectStore(s));
        q.onsuccess = () => si(q.result); q.onerror = () => no(q.error); q.onblocked = no;
      });
      this.elenco = (await this.chiedi('film', s => {
        const q = s.getAll();
        q.onsuccess = () => q.result.forEach(f => { if (!f.uid) { f.uid = crypto.randomUUID(); s.put(f, f.id); } });
        return q;
      }, 'readwrite')).sort((a, b) => b.quando - a.quando);
      this.io = this.elenco.find(f => f.id === n) ?? (n ? null : this.elenco[0]);
      const v = await Promise.all([0, 1].map(c => this.leggi(this.io?.id ?? n ?? 1, c)));
      this.posti = v.map(x => x.n);
      return v.map(x => x.b);
    } catch (e) { console.warn('deposito', e); return [new Uint8Array(), new Uint8Array()]; }
    finally { if (!this.io) this.elenco.push(this.io = { id: n ?? 1, uid: crypto.randomUUID(), quando: Date.now() }); }
  },
  /// Una copia del diario del film `id`: i suoi byte, e il posto del prossimo pezzo. Se i pezzi sono tanti, ne fa uno.
  async leggi(id, c) {
    let k;
    const v = await this.chiedi('carte', s => { k = s.getAllKeys(pezzi(id, c)); return s.getAll(pezzi(id, c)); });
    const b = new Uint8Array(await new Blob(v).arrayBuffer()), n = (k.result.at(-1)?.[2] ?? -1) + 1;
    if (v.length > 300) await this.chiedi('carte', s => { s.delete(pezzi(id, c, n)); s.put(b, [id, c, n - 1]); }, 'readwrite');
    return { b, n };
  },
  /// In fondo al diario del film `id`, se il posto del prossimo pezzo è ancora `n`: se no intanto ci ha scritto qualcuno.
  segue(id, n, b) {
    return this.chiedi('carte', s => [0, 1].forEach(c => {
      s.openKeyCursor(pezzi(id, c), 'prev').onsuccess = e => { const k = e.target.result.key[2] + 1; if (c || k === n) s.add(b, [id, c, k]); else s.transaction.abort(); };
    }), 'readwrite');
  },
  /// Il film aperto ha dei pezzi scritti da un'altra finestra, che qui non si sono ancora letti?
  altri(id) { return id === this.io?.id && this.chiedi('carte', s => s.count(IDBKeyRange.bound([id, 0, this.posti[0]], [id, 0, Infinity]))); },
  /// Cambia `x` nella riga del film `id`; il resto può averlo cambiato un'altra finestra, e resta.
  segna(id, x) {
    const io = Object.assign(this.elenco.find(f => f.id === id), x);
    return this.chiedi('film', s => { const q = s.get(id); q.onsuccess = () => s.put({ ...io, ...q.result, ...x }, id); }, 'readwrite');
  },
  /// Come si chiama il film, com'è il banco e quanto è lungo il diario, se è cambiato.
  ricorda() {
    if (!this.db || !w || vecchio) return;
    const s = banco(), [nome, vista] = s.split('\n'), lungo = w.diario();
    if (s !== this.visto || lungo !== this.io.lungo) this.segna(this.io.id, { nome, vista, lungo, quando: Date.now() }).catch(e => console.warn('film', e));
    this.visto = s;
  },
  chiedi(dove, f, come = 'readonly') {
    return new Promise((si, no) => {
      const t = this.db.transaction(dove, come), q = f(t.objectStore(dove));
      t.oncomplete = () => si(q && q.result); t.onabort = () => no(t.error ?? new Error('interrotto'));
    });
  },
  scrivi(f) {
    if (!this.db) return this.guasto();
    if (vecchio > 1) return;
    this.fila.push(f);
    this.scrive ??= this.svuota(this.io.id);
  },
  /// Una scrittura dopo l'altra, e insieme quelle dello stesso gesto. Se un posto è già preso, lo stesso film è aperto anche in
  /// un'altra finestra: vale ciò che c'è scritto, e quelle in fila cadono.
  async svuota(id) {
    await null;
    while (this.fila.length) {
      const v = this.fila.splice(0);
      try { await this.chiedi('carte', s => v.forEach(f => f(s)), 'readwrite'); } catch (e) {
        this.fila = [];
        if (e.name === 'ConstraintError') cambiato(id, 2); else { console.warn('carte', e); this.guasto(); }
      }
    }
    this.scrive = null;
    altrove?.postMessage(id); nube.presto();
  },
  guasto() { setTimeout(() => { dice('Qui non riesco a salvare: tieni una copia del film col menu Moviola'); sveglia(); }); },
  aggiungi(c, b) {
    const { id } = this.io, n = this.posti[c]++;
    this.scrivi(s => s.add(b, [id, c, n]));
  },
  riscrivi(c, b) {
    const { id } = this.io, n = this.posti[c] = Math.max(1, ...this.posti);
    this.scrivi(s => { s.delete(pezzi(id, c)); s.put(b, [id, c, n - 1]); });
  },
  /// Una copia dei filmati, finché sono pochi: il girato di un film vero resta dov'è, e riaprendo si trascina di nuovo.
  async tieni(f) {
    if (!this.db || this.tenuti + f.size > 4 * 2 ** 30) return;
    this.tenuti += f.size;
    const { quota = 0, usage = 0 } = await navigator.storage?.estimate?.() ?? {};
    if (quota - usage > f.size * 1.5) await this.chiedi('file', s => { s.put({ nome: f.name, b: f }, [f.name, f.size]); }, 'readwrite').catch(e => console.warn('file', e));
  },
};

const pezzi = (id, c, fino = Infinity) => IDBKeyRange.bound([id, c, 0], [id, c, fino]);
/// Un film a cui non si è ancora fatto niente.
const intonso = f => f.lungo <= f.finto;
/// Il film aperto è andato avanti altrove (2: e qui si è perso un gesto). Si riapre appena questa finestra si vede e non è in mano a nessuno.
let vecchio = 0;
const cambiato = (id, quanto = 1) => { if (id === deposito.io?.id) { vecchio = Math.max(vecchio, quanto); sveglia(); } };
let altrove = null;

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
    if (t.width !== w || t.height !== h) { t.width = w; t.height = h; s.penna.imageSmoothingQuality = mia ? 'high' : 'medium'; }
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

// ---- il browser che comprime in H.264, con la scheda video se c'è. Se sbaglia o si ferma lo dice, e comprimiamo noi
let torchio = null;
const stampa = {
  stampa_apri(w, h, n, d, kbps) {
    const q = Math.ceil(w / 16) * Math.ceil(h / 16), fps = n / d;
    // Il livello più basso che basta, per quadretti in un fotogramma e al secondo.
    const l = [['28', 8192, 245760], ['2a', 8704, 522240], ['33', 36864, 983040], ['34', 36864, 2073600]].find(l => q <= l[1] && q * fps <= l[2]);
    if (!self.VideoEncoder || !l) return 0;
    const s = torchio = { w, h, ogni: 1e6 * d / n, pronti: [], dati: null, rotto: false, dentro: 0, atteso: 0, visto: 0 };
    s.rompi = e => { console.warn('stampa', e); s.rotto = true; sveglia(); };
    s.enc = new VideoEncoder({
      error: s.rompi,
      output(c, m) {
        const b = new Uint8Array(c.byteLength), q = m?.decoderConfig?.description;
        c.copyTo(b);
        if (q) s.dati ??= new Uint8Array(q.buffer ?? q, q.byteOffset ?? 0, q.byteLength).slice();
        s.pronti.push({ b, n: 2 * Math.round(c.timestamp / s.ogni) + (c.type === 'key') });
        s.dentro--; s.atteso = 0;
        sveglia();
      },
    });
    try {
      s.enc.configure({ codec: 'avc1.6400' + l[0], width: w, height: h, framerate: fps, bitrate: kbps * 1000, bitrateMode: 'variable', latencyMode: 'quality', avc: { format: 'avc' } });
    } catch (e) { s.rompi(e); }
    return 1;
  },
  stampa_posto: () => +(torchio.enc.encodeQueueSize < 4),
  stampa_dai(n, chiave, y, u, v) {
    const s = torchio, q = s.w * s.h, b = new Uint8Array(q * 1.5);
    b.set(mem(y, q)); b.set(mem(u, q / 4), q); b.set(mem(v, q / 4), q * 1.25);
    try {
      const f = new VideoFrame(b, { format: 'I420', codedWidth: s.w, codedHeight: s.h, timestamp: Math.round(n * s.ogni), duration: Math.round(s.ogni),
        colorSpace: { primaries: 'bt709', transfer: 'bt709', matrix: 'bt709', fullRange: false } });
      s.enc.encode(f, { keyFrame: !!chiave }); s.dentro++;
      f.close();
    } catch (e) { s.rompi(e); }
  },
  stampa_fine() { const s = torchio; s.enc.flush().then(() => s.dentro ? s.rompi('fotogrammi persi') : sveglia(), s.rompi); },
  /// Quanti byte ha il prossimo. -1: non c'è ancora. -2: non ce la fa, o non dà niente da dieci secondi (il computer che dorme non conta).
  stampa_pronto() {
    const s = torchio, t = ora();
    s.atteso += s.dentro ? Math.min(100, t - s.visto) : 0; s.visto = t;
    return s.rotto || s.atteso > 1e4 || s.pronti[0] && !s.dati ? -2 : s.pronti[0]?.b.length ?? -1;
  },
  stampa_prendi(p) { const { b, n } = torchio.pronti.shift(); mem(p, b.length).set(b); return n; },
  stampa_dati(p, posto) { const b = torchio.dati?.subarray(0, posto) ?? []; mem(p, b.length).set(b); return b.length; },
};

// ---- salvare: ciò che il browser non lascia scrivere va in uno zip
const PERMESSI = /\.(mp4|webm|png|jpe?g|txt|json|csv|pdf|zip)$/i;
/// Uno zip che non comprime, perché i filmati lo sono già. Oltre i 4 GB le misure vanno nei campi lunghi.
function zip(v) {
  const d = new Date(), quando = ((d.getFullYear() - 1980) << 25 | d.getMonth() + 1 << 21 | d.getDate() << 16 | d.getHours() << 11 | d.getMinutes() << 5 | d.getSeconds() >> 1) >>> 0;
  const grande = v.reduce((n, f) => n + f.lungo + 999, 0) > 0xffffffff, corto = x => grande ? 0xffffffff : x, parti = [], indice = [];
  // Numeri di fila, ognuno coi suoi byte.
  const dati = (...c) => {
    const b = new DataView(new ArrayBuffer(c.reduce((n, [q]) => n + q, 0)));
    c.reduce((p, [q, x]) => (q === 8 ? b.setBigUint64(p, BigInt(x), true) : q === 4 ? b.setUint32(p, x, true) : b.setUint16(p, x, true), p + q), 0);
    return b;
  };
  let da = 0;
  for (const f of v) {
    const n = scrittore.encode(f.nome), lungo = [8, f.lungo];
    const suoi = [[2, grande ? 45 : 20], [2, 0x800], [2, 0], [4, quando], [4, f.crc], [4, corto(f.lungo)], [4, corto(f.lungo)], [2, n.length]];
    const testa = [dati([4, 0x04034b50], ...suoi, [2, grande ? 20 : 0]), n, ...grande ? [dati([2, 1], [2, 16], lungo, lungo)] : []];
    indice.push(dati([4, 0x02014b50], [2, 45], ...suoi, [2, grande ? 28 : 0], [2, 0], [2, 0], [2, 0], [4, 0], [4, corto(da)]), n, ...grande ? [dati([2, 1], [2, 24], lungo, lungo, [8, da])] : []);
    parti.push(...testa, ...f.parti);
    da += new Blob(testa).size + f.lungo;
  }
  const q = new Blob(indice).size, n = v.length;
  if (grande) indice.push(dati([4, 0x06064b50], [8, 44], [2, 45], [2, 45], [4, 0], [4, 0], [8, n], [8, n], [8, q], [8, da], [4, 0x07064b50], [4, 0], [8, da + q], [4, 1]));
  return new Blob([...parti, ...indice, dati([4, 0x06054b50], [2, 0], [2, 0], [2, n], [2, n], [4, corto(q)], [4, corto(da)], [2, 0])]);
}
/// Come si salvano dei file che insieme si chiamano `nome`: com'è, se è uno e si può.
const pacco = (nome, v) => v.length === 1 && PERMESSI.test(v[0].nome) ? { salva: v[0].nome, b: new Blob(v[0].parti) } : { salva: nome + '.zip', b: zip(v) };

// ---- le consegne: ne esce una per volta, coi file del suo film anche se intanto se ne apre un altro
const consegne = [], sessione = Math.random().toString(36).slice(2, 8);
let quante = 0, avviso = 0, mia = null;
function consegna() {
  const c = consegne.find(c => !c.b);
  if (!c || c.va) return;
  const serve = {};
  for (const [, k] of c.esporta.matchAll(/^@\d+ (\d+)$/gm)) serve[k] = c.file[k];
  c.va = new Worker('lavora.js');
  c.va.onmessage = ({ data: d }) => {
    if (!c.va) return;
    if (d.fatto !== undefined) { postMessage({ bollo: Math.floor(d.fatto * 100) + '%' }); return poi('esportando', [c.n, d.fatto]); }
    c.va.terminate(); c.va = null; postMessage({ bollo: '' });
    if (d.b) { c.salva = d.salva; c.b = d.b; poi('esportata', [c.n, 2]); guscio.prendi(c.n); } else { togli(c); poi('esportata', [c.n, d.come]); }
    consegna();
  };
  c.va.onerror = e => { console.error('consegna', e.message); c.va?.onmessage({ data: { come: 0 } }); };
  c.va.postMessage({ esporta: c.esporta, nome: c.nome, segno: c.segno, file: serve, modulo });
}
/// Quella consegna non serve più, e fra `ms` nemmeno i suoi file.
function togli(c, ms = 2000) {
  if (c.va) { c.va.terminate(); c.va = null; postMessage({ bollo: '' }); }
  consegne.splice(consegne.indexOf(c), 1);
  setTimeout(() => pulisci(nome => !nome.startsWith(c.segno)), ms);
}
const uscite = async () => (await navigator.storage.getDirectory()).getDirectoryHandle('uscite', { create: true });
async function pulisci(serve) {
  try {
    const d = await uscite();
    for await (const [nome, f] of d.entries()) if (!await serve(nome, f)) await d.removeEntry(nome).catch(() => {});
  } catch (e) { console.warn('pulisci', e); }
}
/// Nel secondo lavoratore: esce il film com'era quando lo si è chiesto.
async function nasce(d) {
  file = d.file; mia = { nome: d.nome, posti: [], fogli: [], visto: 0 };
  try {
    // Ogni file va subito nel deposito del browser: un film lungo in memoria non ci starebbe. Se il deposito non c'è, resta lì.
    const dir = await uscite();
    for (const i of d.esporta.match(/^=/gm).keys()) { const f = await dir.getFileHandle(d.segno + i, { create: true }); mia.posti.push([f, await f.createSyncAccessHandle()]); }
  } catch (e) { console.warn('uscite', e); }
  w = (await WebAssembly.instantiate(d.modulo, { guscio })).exports;
  w.consegna(metti_testo(d.esporta));
  await avanti();
}
async function avanti() {
  const r = w.avanti(60);
  if (r === 3) throw new Error('un file non si legge più');
  if (r) {
    if (ora() - mia.visto > 250) { mia.visto = ora(); postMessage({ fatto: w.fatto() }); }
    return sveglia(r === 2 ? 40 : 0);
  }
  for (const f of mia.fogli) {
    if (f.h) { f.h.flush(); f.h.close(); f.parti = [await f.f.getFile()]; }
    f.parti.unshift(f.testa); f.lungo += f.testa.length;
  }
  postMessage(pacco(mia.nome, mia.fogli));
}
const rotta = e => { console.error(grido || e); postMessage({ come: +(e.name === 'QuotaExceededError') }); };

const guscio = {
  ...video, ...stampa,
  lungo: id => file[id]?.size ?? -1,
  leggi(id, da, p, n) {
    try { const b = new Uint8Array(lettore.readAsArrayBuffer(file[id].slice(da, da + n))); mem(p, b.length).set(b); return b.length; } catch (e) { console.warn('leggi', e); return 0; }
  },
  ora,
  scegli: () => postMessage({ scegli: 1 }),
  salva(p, n, q, m, crc) { const nome = testo(p, n); postMessage(pacco(nome, [{ nome, parti: [mem(q, m).slice()], lungo: m, crc: crc >>> 0 }])); },
  zitto: () => suono.zitto(),
  aggiungi: (c, p, n) => deposito.aggiungi(c, mem(p, n).slice()),
  riscrivi: (c, p, n) => deposito.riscrivi(c, mem(p, n).slice()),
  grida(p, n) { grido = testo(p, n); console.error(grido); },
  film: n => { cambia = n; },
  app: () => postMessage({ installa: 1 }),
  esporta(n, p, q, r, m) { const id = ++quante; consegne.push({ n, id, nome: testo(p, q), esporta: testo(r, m), file, segno: `${sessione}-${id}-` }); consegna(); },
  basta(n) { const c = consegne.find(c => c.n === n); if (c) togli(c); consegna(); },
  prendi(n) { const c = consegne.find(c => c.n === n); if (c?.b) postMessage({ salva: c.salva, b: c.b, id: c.id }); },
  /// 0 comincia un file, 1 un suo pezzo, 2 ciò che gli va in cima, 3 ricomincia.
  esce(che, p, n, crc) {
    const v = mia.fogli, b = mem(p, n);
    if (!che) { const [f, h] = mia.posti[v.length] ?? []; v.push({ nome: testo(p, n), f, h, parti: [], testa: new Uint8Array(), lungo: 0, crc: 0 }); return; }
    const f = v.at(-1);
    f.crc = crc >>> 0;
    if (che === 2) f.testa = b.slice();
    else if (che === 3) { f.h?.truncate(0); f.parti = []; f.lungo = 0; }
    else {
      if (!f.h) f.parti.push(b.slice());
      else if (f.h.write(b, { at: f.lungo }) < n) throw new DOMException('pieno', 'QuotaExceededError');
      f.lungo += n;
    }
  },
};

function arriva(f, ritrova = 0) {
  file.push(f);
  return w.arriva(file.length - 1, f.size, metti_testo(f.name), ritrova);
}
const e_progetto = f => w.progetto(metti_testo(f.name));
const fa = {
  misura(m) { misura = m; tela.width = m[0]; tela.height = m[1]; w.misura(...m); w.ridisegna(); },
  mosso: m => w.mosso(...m), fuori: () => w.fuori(), giu(m) { preso = true; w.giu(...m); }, su() { preso = false; w.su(); }, rotella: m => w.rotella(...m),
  // [nome del tasto, ciò che scrive, è tenuto giù]
  tasto([nome, s, ancora]) {
    if ((!ancora || /[←→↑↓,.⌫]|Canc/.test(nome)) && w.tasto(metti_testo(nome))) return;
    if (s) w.scrive(metti_testo(s));
  },
  scrive: s => w.scrive(metti_testo(s)),
  // [i file, e dove sono stati lasciati cadere]
  file([v, dove]) {
    // Prima i progetti: così i filmati che arrivano insieme trovano chi li aspetta.
    const p = f => !e_progetto(f);
    if (v.length) arrivi.push({ v: v.sort((a, b) => p(a) - p(b)), dove, i: 0, mie: [], no: 0 });
  },
  comando: ([c, n]) => w.comando(metti_testo(c), n),
  dice,
  // La finestra si nasconde o perde la mano: ciò che c'è va online subito. Torna: se il film è cambiato altrove, si riapre.
  lascia(via) { nascosta = !!via; deposito.ricorda(); if (nube.fra) nube.giro(); },
  torna() { nascosta = false; },
  suono([p, r]) { if (p) suono.attacca(p); suono.ritardo = r; },
  esportando: x => w.esportando(...x),
  esportata(x) { w.esportata(...x); clearTimeout(avviso); avviso = setTimeout(() => poi('basta_avviso'), 6000); },
  basta_avviso: () => w.basta_avviso(),
  // [quale, se l'ha presa]: se no resta in coda, pronta
  salvata([id, bene]) { const c = consegne.find(c => c.id === id); if (c && bene) { togli(c, 6e5); fa.esportata([c.n, 3]); } },
};
const poi = (c, x) => { eventi.push([c, x]); if (w) sveglia(); };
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
  const m = w, v = await deposito.chiedi('file', s => s.getAll());
  deposito.tenuti = v.reduce((n, x) => n + x.b.size, 0);
  for (const x of v) if (w === m && w.mancano()) arriva(x.b.name ? x.b : new File([x.b], x.nome), 1);
  // Quelle del film di prova stanno nella pagina.
  for (const x of PROVA) if (w === m && w.aspetta_file(metti_testo(x[1] + '.mp4'))) {
    const f = await scarica(x).catch(() => null);
    if (f && w === m) { arriva(f, 1); deposito.tieni(f); }
  }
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
  if (!w) return;
  if (mia) return avanti().catch(rotta);
  try {
    if (vecchio && !nascosta && !preso && !arrivi.length && !w.in_moto()) {
      return riapre(vecchio > 1 && 'Il film era cambiato in un’altra finestra: rifai l’ultimo gesto', banco().split('\n')[1]);
    }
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
    if (inapp && n) appigli();
    const c = w.puntatore();
    if (c !== cursore) postMessage({ cursore: CURSORI[cursore = c] });
    if (cambia !== null) return altro(cambia);
    clearTimeout(deposito.fra);
    if (ancora || arrivi.length) sveglia(ora() - t < quanto ? 6 : 0); else deposito.fra = setTimeout(() => { deposito.ricorda(); if (inapp) menu(); }, 700);
  } catch (e) { caduta(e); }
}
onmessage = ({ data }) => {
  if (data.tela) return nasci(data);
  if (data.modulo) return nasce(data).catch(rotta);
  if (data.nube) return nube.torna(data.nube);
  if ('film' in data) return nube.arriva(data.film);
  for (const c in data) eventi.push([c, data[c]]);
  if (w) sveglia();
};

// ---- nascere, e rinascere: ogni gesto è già salvato, quindi se il programma cade si riapre da dov'era
async function nasci(d) {
  importScripts('nube.js');
  ({ tela, mac, misura } = d);
  penna = tela.getContext('2d', { alpha: false });
  const m = WebAssembly.compileStreaming(fetch('moviola.wasm')).catch(async () => WebAssembly.compile(await (await fetch('moviola.wasm')).arrayBuffer()));
  modulo = await m;
  try { altrove = new BroadcastChannel('moviola'); altrove.onmessage = ({ data: id }) => { if (id === deposito.io?.id) { clearTimeout(altrove.fra); altrove.fra = setTimeout(async () => { if (await deposito.altri(id)) cambiato(id); }, 300); } }; } catch {}
  await accendi();
  // Le uscite di ieri, rimaste a metà o già salvate.
  pulisci(async (_, f) => (await f.getFile()).lastModified > Date.now() - 864e5);
}
/// Apre il film `n`, o l'ultimo, col banco com'era o com'è in `vista`. Uno per volta.
const accendi = (n, vista) => apertura = apertura.then(() => accende(n, vista)).catch(caduta);
let apertura = Promise.resolve(), ritrovo = null;
/// Riapre il film da ciò che c'è scritto, e poi dice perché.
const riapre = (perche, vista) => accendi(deposito.io?.id, vista).then(() => ritrovo).then(() => { if (perche) { dice(perche); sveglia(); } });
async function accende(n, vista) {
  deposito.ricorda(); suono.zitto();
  const prima = w ? banco() : '';
  w = null; vecchio = 0; deposito.visto = '';
  const carte = await deposito.apri(n), { io } = deposito, nuovo = !carte[0].length;
  cambia = null; file = [];
  schede.forEach((s, i) => s && video.scheda_chiudi(i)); schede.length = 0;
  w = (await WebAssembly.instantiate(modulo, { guscio })).exports;
  metti(new Uint8Array(await new Blob(carte).arrayBuffer()));
  w.apri(carte[0].length, carte[1].length, Date.now() / 1000, mac);
  if (nuovo) io.finto = io.lungo = w.diario();
  consegne.forEach(c => w.eredita(c.n, metti_testo(c.nome), +!!c.b));
  righe.forEach((s, q) => w.riga(q, metti_testo(s)));
  w.pallini(pallini);
  fa.misura(misura);
  // Un film a cui non si è ancora fatto niente comincia nella modalità in cui si era.
  if (vista ?? (!intonso(io) || io.prova)) w.riprendi(metti_testo(vista ?? io.vista ?? ''));
  else if (prima) w.tasto(metti_testo('Ctrl+Alt+' + (+prima.split('\n')[1].split(' ')[1] + 1)));
  nomina();
  passo();
  ritrovo = nuovo && deposito.elenco.length === 1 ? primo() : arrivi.length ? null : ritrova();
  nube.presto(500);
  sveglia();
}
/// Gli altri film: quelli di questo computer, e quelli che stanno solo online.
const altri = () => [...deposito.elenco.filter(f => f !== deposito.io && (!intonso(f) || f.prova)), ...(nube.film ?? []).filter(f => !deposito.elenco.some(x => x.uid === f.uid))].sort((a, b) => b.quando - a.quando);
let nominati = [];
/// Li dice al programma: chi si chiama come un altro si riconosce dal giorno.
function nomina() {
  if (!w) return;
  nominati = altri();
  const nomi = [banco().split('\n')[0], ...nominati.map(f => f.nome)], quando = t => new Date(t).toLocaleString('it', { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' }).replace(' alle ore', ',');
  w.altri(metti_testo(nominati.map(f => nomi.filter(x => x === f.nome).length > 1 ? `${f.nome}, ${quando(f.quando)}` : f.nome).join('\n')));
}
const libero = () => Math.max(0, ...deposito.elenco.map(f => f.id)) + 1;
/// Chiude questo film e apre l'`n`-esimo degli altri, o uno nuovo.
function altro(n) {
  cambia = null;
  const f = n ? nominati[n - 1] : deposito.elenco.find(f => intonso(f) && !f.prova);
  if (f && !f.id) prende(f); else accendi(f?.id ?? libero());
}
/// Un film che sta solo online: se ne fa una copia qui, e si apre.
async function prende(f) {
  dice(`Prendo «${f.nome}»…`); sveglia();
  try {
    const b = await nube.intero(f), { uid, nome, vista, quando, lungo } = f, id = libero();
    await deposito.chiedi('carte', s => [0, 1].forEach(c => s.add(b, [id, c, 0])), 'readwrite');
    deposito.elenco.push({ id, uid, nome, vista, quando, lungo });
    await deposito.segna(id, {});
    accendi(id);
    return true;
  } catch (e) { console.warn('prende', e); dice(`«${f.nome}» sta online, e adesso non ci arrivo`); sveglia(); }
}
const scarica = async ([f, nome]) => {
  const r = await fetch(f + '.mp4');
  if (!r.ok) throw new Error(f + ' ' + r.status);
  return new File([await r.blob()], nome + '.mp4');
};
/// La prima volta su questo computer: l'ultimo film che c'è online o, se non ce n'è, quello di prova.
async function primo() {
  const m = w, v = Promise.all(PROVA.map(scarica));
  v.catch(() => {});
  dice('Preparo il film…'); sveglia();
  await Promise.race([nube.sa, new Promise(si => setTimeout(si, 4000))]);
  if (w !== m || nominati.length && await prende(nominati[0])) return;
  try {
    const film = await v;
    if (w !== m) return;
    for (const f of film) { arriva(f); deposito.tieni(f); }
    w.prova(); dice('');
    const lungo = w.diario();
    deposito.segna(deposito.io.id, { finto: lungo, lungo, prova: 1 }).catch(() => {});
  } catch (e) { console.warn('prova', e); dice(''); }
  sveglia();
}

// ---- Moviola come app del computer: icona, menu e titolo li mette la pagina, qui si dice come sono. Le righe sono del menu Moviola
const righe = ['', ''];
let inapp = false, pallini = 0, barra = '', titolo = '';
function riga([q, s]) { righe[q] = s; w?.riga(q, metti_testo(s)); }
fa.riga = riga;
fa.pallini = n => w.pallini(pallini = n);
fa.app = async () => {
  inapp = true; menu();
  // La tessera ha già il suo margine: così è grande come le altre nel Dock.
  const c = new OffscreenCanvas(512, 512), l = 488;
  c.getContext('2d').putImageData(new ImageData(mem(w.icona(l), l * l * 4, Uint8ClampedArray), l, l), 12, 12);
  postMessage({ icona: await c.convertToBlob() });
};
function menu() {
  if (!w) return;
  const n = w.barra(), s = testo(w.appoggio(0), n);
  if (s !== barra) postMessage({ barra: barra = s });
}
/// Il titolo e ciò che dentro si tocca: altrove si sposta la finestra.
function appigli() {
  const n = w.appigli(), v = [...mem(w.dove(), n * 4, Int32Array)], s = v.join();
  if (s !== titolo) { titolo = s; postMessage({ titolo: v }); }
}
function caduta(e) {
  console.error(e);
  w = null; eventi = [];
  cadute = cadute.filter(t => ora() - t < 20000).concat(ora());
  const che = grido || String(e);
  grido = '';
  if (cadute.length > 3) return postMessage({ caduta: che });
  riapre('Moviola si era fermata: ho riaperto il film da dov’era');
}
