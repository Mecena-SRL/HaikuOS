// La copia dei film nello spazio privato di chi li monta. Di ognuno: una riga, che dice come si chiama e fin dove arriva, e il suo
// diario intero, a pezzi compressi. I filmati no, sono grandi: si ridanno con la loro cartella. Lo spazio lo apre la pagina
// (index.html); qui si decide chi ha ragione. Un diario cresce soltanto: se uno dei due comincia con l'altro, vale il più lungo;
// se no il film è cambiato in due posti, e restano tutti e due.
'use strict';
const PEZZO = 180000; // compresso male, e scritto in base64, sta ancora in un documento
const passa = (b, T) => new Response(new Blob([b]).stream().pipeThrough(new T('deflate-raw')));
const chiudi = async b => lettore.readAsDataURL(await passa(b, CompressionStream).blob()).split(',')[1];
const riapri = async s => new Uint8Array(await passa(Uint8Array.from(atob(s), c => c.charCodeAt(0)), DecompressionStream).arrayBuffer());
const firma = async b => [...new Uint8Array(await crypto.subtle.digest('SHA-256', b))].slice(0, 12).map(x => x.toString(16).padStart(2, '0')).join('');

const nube = {
  /// Le righe dei film che stanno là; niente finché non si sa.
  film: null, spenta: false, piena: false, corre: false, fra: 0, n: 0, attese: new Map(),
  /// Alla pagina: `leggi` o `scrivi` ciò che sta in `dove`.
  chiama(che, dove, x) {
    return new Promise((si, no) => {
      const n = ++this.n, t = setTimeout(() => this.torna([n, null, 'unavailable']), 20000);
      this.attese.set(n, (r, e) => { clearTimeout(t); if (e) no(Object.assign(new Error('nube: ' + e), { code: e })); else si(r); });
      postMessage({ nube: [n, che, dove, x] });
    });
  },
  torna([n, r, e]) { this.attese.get(n)?.(r, e); this.attese.delete(n); },
  /// Com'è adesso lo spazio, ogni volta che cambia. Niente, se qui non c'è.
  arriva(v) {
    if (v) this.film = v; else this.spenta = true;
    this.sente();
    nomina();
    this.giro();
  },
  /// Fra `ms`, un giro.
  presto(ms = 10000) { this.fra ||= setTimeout(() => this.giro(), ms); this.detto(); },
  /// Pareggia i film, cominciando da quello aperto.
  async giro() {
    clearTimeout(this.fra); this.fra = 0;
    if (this.spenta || !this.film || !w) return;
    if (this.corre) return this.presto(1000);
    this.corre = true;
    try {
      deposito.ricorda();
      // Una finestra per volta, se ce n'è più d'una.
      await navigator.locks.request('nube', async () => {
        for (const io of [deposito.io, ...altri()]) if (io.id && !intonso(io) && this.trova(io.uid)?.lungo !== io.lungo) await this.pari(io.id);
      });
    } catch (e) {
      console.warn(e);
      if (!e.code || /unavailable|exhausted/.test(e.code)) this.presto(60000); else { this.spenta = true; this.piena = e.code === 'quota_exceeded'; }
    }
    this.corre = false;
    this.detto();
  },
  trova(uid) { return this.film?.find(f => f.uid === uid); },
  async pari(id) {
    const io = await deposito.chiedi('film', s => s.get(id)), { b, n } = await deposito.leggi(id, 0);
    if (!io) return;
    let la = await this.chiama('leggi', io.uid), da = la?.lungo ?? 0;
    if (la && !(da <= b.length && await firma(b.subarray(0, da)) === la.firma)) {
      const suo = da > b.length && await this.intero({ ...la, uid: io.uid });
      if (suo && await firma(suo.subarray(0, b.length)) === await firma(b)) {
        // Là è andato avanti: si prende il seguito.
        await deposito.segue(id, n, suo.subarray(b.length));
        const { nome, vista, quando } = la;
        await deposito.segna(id, { nome, vista, quando, lungo: da });
        altrove?.postMessage(id);
        return cambiato(id);
      }
      io.uid = crypto.randomUUID(); da = 0; la = null;
      await deposito.segna(id, { uid: io.uid });
      if (id === deposito.io.id) { dice('Questo film è cambiato anche altrove: li tengo tutti e due, l’altro è nel menu Moviola'); sveglia(); }
    }
    if (b.length > da) {
      const { uid, nome, vista, quando } = io;
      for (let k = Math.floor(da / PEZZO); k * PEZZO < b.length; k++) await this.chiama('scrivi', `${uid}/pezzi/${k}`, { b: await chiudi(b.subarray(k * PEZZO, (k + 1) * PEZZO)) });
      la = { nome, vista, quando, lungo: b.length, firma: await firma(b) };
      await this.chiama('scrivi', uid, la);
      this.film = [...this.film.filter(f => f.uid !== uid), { uid, ...la }];
    }
    if (io.lungo !== b.length) await deposito.segna(id, { lungo: b.length });
    nomina();
  },
  /// Il diario intero di un film che sta là, dalla sua riga.
  async intero(la) {
    const v = [];
    for (let k = 0; k * PEZZO < la.lungo; k++) v.push(await riapri((await this.chiama('leggi', `${la.uid}/pezzi/${k}`)).b));
    const b = new Uint8Array(await new Blob(v).arrayBuffer()).subarray(0, la.lungo);
    if (await firma(b) !== la.firma) throw new Error('nube: a metà');
    return b;
  },
  /// Nel menu si legge dov'è salvato il film.
  detto() {
    const io = deposito.io, dove = this.spenta || !this.film || !io || intonso(io) ? '' : this.trova(io.uid)?.lungo === w?.diario() ? ', e online' : ', e fra poco online';
    riga([1, 'Salvato qui' + (this.piena ? ': online non c’è più posto' : dove)]);
  },
};
nube.sa = new Promise(si => { nube.sente = si; });
