// Suona ciò che arriva dal lavoratore, di fila, e gli dice quanti campioni ha già suonato.
registerProcessor('moviola', class extends AudioWorkletProcessor {
  constructor() {
    super();
    this.pezzi = []; this.i = this.suonati = this.volta = this.giri = 0;
    this.port.onmessage = ({ data }) => {
      this.porta = data;
      // Un numero = si butta tutto e comincia un'altra volta.
      data.onmessage = e => typeof e.data === 'number' ? (this.pezzi = [], this.i = this.suonati = this.giri = 0, this.volta = e.data) : this.pezzi.push(e.data);
    };
  }
  process(_, [[s, d = s]]) {
    let j = 0;
    while (j < s.length && this.pezzi.length) {
      const b = this.pezzi[0], n = Math.min(s.length - j, b.length / 2 - this.i);
      for (let k = 0; k < n; k++) { s[j + k] = b[2 * (this.i + k)]; d[j + k] = b[2 * (this.i + k) + 1]; }
      j += n; this.i += n; this.suonati += n;
      if (2 * this.i === b.length) { this.pezzi.shift(); this.i = 0; }
    }
    if (j && this.giri++ % 4 === 0) this.porta.postMessage([this.volta, this.suonati]);
    return true;
  }
});
