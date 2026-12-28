//! Parte comune delle app isolate 160x240: chiamata al monolite, rettangoli, cifre 3x5.
//! Si include con `#[path = "../../kit.rs"] mod kit;`.
#![allow(dead_code)]
use core::arch::asm;

pub const W: usize = 160;
pub const H: usize = 240;
pub const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
pub const IDLE: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const DRAW: [u8; 12] = [4, 0, 0, 0, 0, W as u8, 0, H as u8, 0, 0, 0, 0];
pub const INPUT: [u8; 12] = [8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const TIME: [u8; 12] = [9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Clic nella finestra: `CLICK | x << 12 | y` (come `haiku_mk::sandbox::KEY_CLICK`).
pub const CLICK: u32 = 0x2000_0000;
/// Su un clic: il puntatore si sposta tenuto premuto (o c'è Maiusc).
#[allow(dead_code)]
pub const K_SHIFT: u32 = 1 << 26;
/// Colori della scrivania: 0 sfondo, 1 testo, 2 tasto, 3 accento.
pub const BG: u8 = 0;
pub const FG: u8 = 1;
pub const KEY: u8 = 2;
pub const ACC: u8 = 3;

pub type Px = [u8; W * H];

pub fn call(msg: &[u8; 12], reply: &mut [u8; 16]) {
    let (m, r) = (msg.as_ptr(), reply.as_mut_ptr());
    // SAFETY: unica porta verso il monolite; il kernel controlla i puntatori.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inlateout("rax") 0u64 => _, in("rdi") m, in("rsi") r, options(nostack))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0", inlateout("x0") m => _, in("x1") r, in("x8") 0u64, options(nostack))
    };
}

/// u32 little-endian a partire dal byte `i` della risposta.
pub fn u32_at(r: &[u8; 16], i: usize) -> u32 {
    u32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]])
}

pub fn rect(px: &mut Px, x: usize, y: usize, w: usize, h: usize, c: u8) {
    for row in px[y * W..(y + h) * W].chunks_mut(W) {
        row[x..x + w].fill(c);
    }
}

/// Font 3x5: 15 bit per carattere, riga per riga dall'alto, bit più alto = in alto a sinistra.
const GLYPHS: &[u8; 20] = b"0123456789.+-*/=CE:,";
const FONT: [u16; 20] = [
    0x7B6F, 0x2C97, 0x73E7, 0x73CF, 0x5BC9, 0x79CF, 0x79EF, 0x7292, 0x7BEF, 0x7BCF,
    0x0002, 0x05D0, 0x01C0, 0x0AA8, 0x12A4, 0x0E38, 0x7927, 0x79E7, 0x0410, 0x0014,
];

/// Carattere `ch` a grandezza `k` (3k x 5k) con l'angolo in (x, y).
pub fn glyph(px: &mut Px, ch: u8, x: usize, y: usize, k: usize, c: u8) {
    let Some(i) = GLYPHS.iter().position(|&g| g == ch) else { return };
    for b in 0..15 {
        if FONT[i] >> (14 - b) & 1 != 0 {
            rect(px, x + b % 3 * k, y + b / 3 * k, k, k, c);
        }
    }
}

/// Testo centrato in orizzontale (passo 4k per carattere).
pub fn text_center(px: &mut Px, s: &[u8], y: usize, k: usize, c: u8) {
    let w = s.len() * 4 * k - k;
    for (i, &ch) in s.iter().enumerate() {
        glyph(px, ch, (W - w) / 2 + i * 4 * k, y, k, c);
    }
}

/// Colori del tema per i comandi di disegno (`docs/app-sandbox.md`).
pub const T_WINDOW: u8 = 0;
pub const T_TEXT: u8 = 1;
pub const T_TEXT2: u8 = 2;
pub const T_SEP: u8 = 3;
pub const T_CONTROL: u8 = 4;
pub const T_ACCENT: u8 = 5;
pub const T_RED: u8 = 6;
pub const T_FIELD: u8 = 8;
pub const T_WHITE: u8 = 9;
pub const T_SEL: u8 = 10;
pub const T_SIDEBAR: u8 = 11;
pub const T_TEXT3: u8 = 12;
/// Tasti speciali (`haiku_mk::sandbox::KEY_*`).
pub const K_UP: u32 = 0x11_0000;
pub const K_DOWN: u32 = K_UP + 1;
pub const K_LEFT: u32 = K_UP + 2;
pub const K_RIGHT: u32 = K_UP + 3;
pub const K_PGUP: u32 = K_UP + 4;
pub const K_PGDN: u32 = K_UP + 5;
/// Voce del ☰ scelta (`| id`) e modificatori sui tasti, come `haiku_mk::sandbox`.
pub const K_MENU: u32 = 0x4000_0000;
pub const K_CTRL: u32 = 1 << 24;
/// Risposta di un file pronta: `K_FILE | n`, `0xFFFF` errore.
pub const K_FILE: u32 = 0x1000_0000;
/// L'utente ha dato un file all'app (Apri con): `K_OPEN | h`.
pub const K_OPEN: u32 = 0x0800_0000;
pub const K_HOME: u32 = K_UP + 6;
pub const K_END: u32 = K_UP + 7;
pub const K_DEL: u32 = K_UP + 8;

/// Un suono dell'app (`haiku_mk::sandbox::Sound`), chiuso quando cade. I campioni passano dall'inizio della pagina dati.
pub struct Suono {
    h: u8,
    /// Byte che il sistema tiene pronti.
    pub cap: u32,
}

/// Da che parte va: alle casse, dal microfono (permesso `MIC`), dalle tastiere MIDI (16 byte a messaggio: ora in µs u64,
/// scheda, presa, lunghezza, tre byte).
pub const CASSE: u8 = 0;
pub const MICROFONO: u8 = 1;
pub const TASTIERE: u8 = 2;
/// Formati (`haudio::Fmt::ALL`): 16 bit, 32 bit, 32 bit in virgola mobile.
pub const S16: u8 = 2;
pub const S32: u8 = 5;
pub const F32: u8 = 6;

impl Suono {
    /// Apre un suono che tiene pronti almeno `ms` millisecondi: pochi (da 5 a 20) per rispondere subito, da 100 in su per
    /// un brano. `None` senza permesso, senza scheda o oltre la quota (4 suoni, 1 MB).
    pub fn apri(dove: u8, hz: u32, canali: u8, fmt: u8, ms: u16) -> Option<Suono> {
        let (m, z) = (ms.to_le_bytes(), hz.to_le_bytes());
        let r = Self::chiedi(&[17, 1, dove, canali, fmt, 0, m[0], m[1], z[0], z[1], z[2], z[3]])?;
        Some(Suono { h: r[1], cap: u32_at(&r, 4) })
    }
    fn chiedi(m: &[u8; 12]) -> Option<[u8; 16]> {
        let mut r = [0; 16];
        call(m, &mut r);
        (r[0] == 0x87 || r[0] == 0x83).then_some(r)
    }
    /// Dà (o prende, dal microfono e dalle tastiere) fino a `n` byte all'inizio della pagina dati: quanti ne passano, quanti
    /// restano nel tubo, e fra quanti µs si sente l'ultimo uscito. `None`: suono chiuso dal sistema. Quando ne passano zero
    /// si manda `IDLE`: la scheda sveglia l'app a tubo mezzo vuoto, o quando c'è qualcosa da prendere.
    pub fn dati(&self, n: usize) -> Option<(usize, u32, u32)> {
        let n = (n.min(16384) as u16).to_le_bytes();
        let r = Self::chiedi(&[17, 2, self.h, 0, 0, 0, n[0], n[1], 0, 0, 0, 0])?;
        Some((u16::from_le_bytes([r[2], r[3]]) as usize, u32_at(&r, 4), u32_at(&r, 8)))
    }
    /// Lo ferma dov'è, o lo fa ripartire.
    pub fn ferma(&self, si: bool) {
        Self::chiedi(&[17, 3, self.h, 0, 0, 0, si as u8, 0, 0, 0, 0, 0]);
    }
}

impl Drop for Suono {
    fn drop(&mut self) {
        Self::chiedi(&[17, 4, self.h, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
}

/// Comandi di disegno scritti all'inizio della pagina dati, poi mandati con `Paint`.
pub struct Cmds<'a> {
    pub b: &'a mut [u8],
    pub n: usize,
}

impl Cmds<'_> {
    fn put(&mut self, v: &[u8]) {
        if self.n + v.len() <= self.b.len() {
            self.b[self.n..self.n + v.len()].copy_from_slice(v);
            self.n += v.len();
        }
    }
    fn xy(&mut self, op: u8, x: u16, y: u16, w: u16) {
        let (x, y, w) = (x.to_le_bytes(), y.to_le_bytes(), w.to_le_bytes());
        self.put(&[op, x[0], x[1], y[0], y[1], w[0], w[1]]);
    }
    pub fn rect(&mut self, x: u16, y: u16, w: u16, h: u16, rad: u8, c: u8) {
        self.xy(1, x, y, w);
        let h = h.to_le_bytes();
        self.put(&[h[0], h[1], rad, c]);
    }
    /// Testo: `w` > 0 lo centra in `w`; `size` 0 normale, 1 titolo, altrimenti punti.
    pub fn text(&mut self, x: u16, y: u16, w: u16, size: u8, c: u8, bold: bool, s: &[u8]) {
        self.text_st(x, y, w, size, c, bold as u8, s);
    }
    /// Come `text` con lo stile intero: bit 0 grassetto, bit 1 allineato a destra in `w`, bit 2
    /// non tradurre (contenuto dell'utente).
    pub fn text_st(&mut self, x: u16, y: u16, w: u16, size: u8, c: u8, st: u8, s: &[u8]) {
        if self.n + 11 + s.len() <= self.b.len() {
            self.xy(2, x, y, w);
            self.put(&[size, c, st, s.len() as u8]);
            self.put(s);
        }
    }
    /// Pulsante della scrivania alto 32 con l'etichetta al centro.
    pub fn button(&mut self, x: u16, y: u16, w: u16, label: &[u8], main: bool) {
        self.button_h(x, y, w, 32, label, main);
    }
    pub fn button_h(&mut self, x: u16, y: u16, w: u16, h: u16, label: &[u8], main: bool) {
        if self.n + 11 + label.len() <= self.b.len() {
            self.xy(3, x, y, w);
            let h = h.to_le_bytes();
            self.put(&[h[0], h[1], main as u8, label.len() as u8]);
            self.put(label);
        }
    }
    /// Testo lungo a capo per parole in `w`x`h` (lo va a capo la scrivania, coi suoi font);
    /// `size` 0 normale. Non tradotto: è contenuto dell'utente.
    /// Selettore a parole del sistema (comando 13): parti uguali, `sel` è la scelta.
    #[allow(dead_code)]
    pub fn segments(&mut self, x: u16, y: u16, w: u16, h: u16, sel: usize, words: &[&[u8]]) {
        let [x, y, w, h] = [x, y, w, h].map(u16::to_le_bytes);
        self.put(&[13, x[0], x[1], y[0], y[1], w[0], w[1], h[0], h[1], sel as u8, words.len() as u8]);
        for t in words {
            self.put(&[t.len() as u8]);
            self.put(t);
        }
    }
    /// Un pezzo del sistema (comando 14) senza parole: 3 fondo di una riga del contenuto (`st` 1 scelta),
    /// 4 isola dell'ispettore con la ×, 6 cursore (`v` 0-1000, `st` 1 col fuoco), 7 anello attorno a ciò
    /// che è scelto (`v` il raggio dell'oggetto).
    #[allow(dead_code)]
    pub fn pezzo(&mut self, k: u8, r: [u16; 4], v: u16, st: u8) {
        self.put(&[14, k]);
        for v in [r[0], r[1], r[2], r[3], v] {
            self.put(&v.to_le_bytes());
        }
        self.put(&[st, 0, 0]);
    }
    /// Ritaglio (comando 15) per ciò che segue; con larghezza 0 lo chiude (e `h` è l'altezza intera).
    #[allow(dead_code)]
    pub fn zona(&mut self, r: [u16; 4]) {
        self.put(&[15]);
        for v in [r[0], r[1], r[2], r[3], 0] {
            self.put(&v.to_le_bytes());
        }
    }
    /// Campo di testo del sistema (comando 12), col fuoco; `hint` a campo vuoto.
    #[allow(dead_code)]
    /// Testata di una cosa (comando 21): la figura la disegna l'app (120 in mezzo, o 44 a sinistra se `bassa`), qui
    /// nome, nota e i tondi (segno, parola); le misure sono di `haiku_testo::draw::posa`.
    #[allow(dead_code)]
    pub fn testata(&mut self, x: u16, y: u16, w: u16, bassa: bool, nome: &[u8], nota: &[u8], comandi: &[(u8, &[u8])]) {
        self.xy(21, x, y, w);
        self.put(&[2 | bassa as u8, 255, nome.len() as u8]);
        self.put(nome);
        self.put(&[nota.len() as u8]);
        self.put(nota);
        self.put(&[comandi.len() as u8]);
        for (s, t) in comandi {
            self.put(&[*s, 0, t.len() as u8]);
            self.put(t);
        }
    }
    pub fn field(&mut self, x: u16, y: u16, w: u16, h: u16, s: &[u8], hint: &[u8]) {
        let [x, y, w, h] = [x, y, w, h].map(u16::to_le_bytes);
        self.put(&[12, x[0], x[1], y[0], y[1], w[0], w[1], h[0], h[1], 1, s.len() as u8]);
        self.put(s);
        self.put(&[hint.len() as u8]);
        self.put(hint);
    }
    pub fn para(&mut self, x: u16, y: u16, w: u16, h: u16, size: u8, c: u8, s: &[u8]) {
        if self.n + 13 + s.len() <= self.b.len() {
            self.xy(5, x, y, w);
            let (h, n) = (h.to_le_bytes(), (s.len() as u16).to_le_bytes());
            self.put(&[h[0], h[1], size, c, n[0], n[1]]);
            self.put(s);
        }
    }
    /// Immagine del file `file` (handle avuto dal sistema) in `w`x`h`: la disegna il sistema;
    /// `fit` = intera dentro, altrimenti riempie e taglia.
    pub fn image(&mut self, x: u16, y: u16, w: u16, h: u16, file: u16, rad: u8, fit: bool) {
        self.xy(9, x, y, w);
        let (h, f) = (h.to_le_bytes(), file.to_le_bytes());
        self.put(&[h[0], h[1], f[0], f[1], rad, fit as u8]);
    }
    /// Come `image` coi ritocchi di Foto fatti dal sistema: `ed` = quarti di giro, esposizione,
    /// contrasto, saturazione, calore (-500..=500), filtro (0-3).
    #[allow(clippy::too_many_arguments)]
    pub fn image_ed(&mut self, x: u16, y: u16, w: u16, h: u16, file: u16, rad: u8, fit: bool, ed: [i16; 6]) {
        self.xy(10, x, y, w);
        let (h, f) = (h.to_le_bytes(), file.to_le_bytes());
        self.put(&[h[0], h[1], f[0], f[1], rad, fit as u8, ed[0] as u8, ed[5] as u8]);
        for v in &ed[1..5] {
            self.put(&v.to_le_bytes());
        }
    }
    /// Fotogramma del video `file` al tempo `ms` (lo disegna il sistema, come `image`).
    pub fn frame(&mut self, x: u16, y: u16, w: u16, h: u16, file: u16, rad: u8, ms: u32) {
        self.xy(11, x, y, w);
        let (h, f, t) = (h.to_le_bytes(), file.to_le_bytes(), ((ms >> 4).min(65535) as u16).to_le_bytes());
        self.put(&[h[0], h[1], f[0], f[1], rad, 1, t[0], t[1]]);
    }
    /// Segno del sistema `seg` (tabella `iso::SEGNI`: 16 stella, 26 avvia, 28 cestino…) di lato `size`.
    pub fn sym(&mut self, x: u16, y: u16, size: u8, seg: u8, c: u8) {
        let (x, y) = (x.to_le_bytes(), y.to_le_bytes());
        self.put(&[7, x[0], x[1], y[0], y[1], size, seg, c]);
    }
    /// Riga di un elenco (comando 14, pezzo 2, lo stesso `lato::Voce` di File): segno, nome (dell'utente),
    /// coda a destra; `scelta` accesa.
    #[allow(dead_code)]
    pub fn riga(&mut self, r: [u16; 4], seg: u8, nome: &[u8], coda: &[u8], scelta: bool) {
        let n = nome.len().min(200);
        if self.n + 15 + n + coda.len() <= self.b.len() {
            self.put(&[14, 2]);
            for v in r {
                self.put(&v.to_le_bytes());
            }
            self.put(&[seg, 0, 2 | scelta as u8, n as u8]);
            self.put(&nome[..n]);
            self.put(&[coda.len() as u8]);
            self.put(coda);
        }
    }
    /// Niente da mostrare (record 16, `ui::vuoto`): segno, che cosa manca, una frase; in mezzo alla zona.
    #[allow(dead_code)]
    pub fn vuoto(&mut self, r: [u16; 4], seg: u8, titolo: &str, frase: &str) {
        self.put(&[16]);
        for v in r {
            self.put(&v.to_le_bytes());
        }
        self.put(&[seg, 0, titolo.len() as u8, frase.len() as u8]);
        self.put(titolo.as_bytes());
        self.put(frase.as_bytes());
    }
    pub fn circle(&mut self, x: u16, y: u16, r: u8, c: u8) {
        let (x, y) = (x.to_le_bytes(), y.to_le_bytes());
        self.put(&[4, x[0], x[1], y[0], y[1], r, c]);
    }
    /// Manda i comandi scritti: la scrivania li disegna al prossimo fotogramma.
    pub fn send(&mut self, reply: &mut [u8; 16]) {
        self.flush(10, reply);
    }
    fn flush(&mut self, op: u8, reply: &mut [u8; 16]) {
        let n = (self.n as u16).to_le_bytes();
        call(&[op, n[0], n[1], 0, 0, 0, 0, 0, 0, 0, 0, 0], reply);
        self.n = 0;
    }
    /// Dichiarazione (`Declare`): menu del ☰, voci, separatori e stato della riga in fondo.
    /// Il sistema li disegna; la voce scelta torna come tasto `K_MENU | id`.
    pub fn menu(&mut self, title: &[u8]) {
        self.put(&[1, title.len() as u8]);
        self.put(title);
    }
    /// Voce: `st` bit 0 spenta, bit 1 spuntata; `key` è la scorciatoia mostrata (es. "Ctrl+T").
    pub fn item(&mut self, id: u16, st: u8, key: &[u8], label: &[u8]) {
        let i = id.to_le_bytes();
        self.put(&[2, i[0], i[1], st, key.len() as u8]);
        self.put(key);
        self.put(&[label.len() as u8]);
        self.put(label);
    }
    /// Chiede le misure dell'area (tasti `K_SYS | w << 12 | h` a ogni cambio).
    pub fn sys(&mut self) {
        self.put(&[6]);
    }
    /// L'app suona (record 12): il player in fondo lo disegna il sistema.
    #[allow(dead_code)]
    pub fn player(&mut self) {
        self.put(&[12]);
    }
    /// Si guarda il video che suona (record 13): lo mostra il sistema, al buio; l'app non disegna.
    #[allow(dead_code)]
    pub fn watch(&mut self) {
        self.put(&[13]);
    }
    /// Verbo o vista nel titolo (record 5): `st` come `item`, `seg` il segno (12 + k = segno k di `SEGNI`).
    #[allow(dead_code)]
    pub fn verb(&mut self, id: u16, st: u8, seg: u8, key: &[u8], label: &[u8]) {
        let i = id.to_le_bytes();
        self.put(&[5, i[0], i[1], st, seg, key.len() as u8]);
        self.put(key);
        self.put(&[label.len() as u8]);
        self.put(label);
    }
    /// Più cose scelte (record 15): quante, la voce che le lascia e la zona dove il sistema mette la capsula coi
    /// comandi, che seguono con `della_scelta` (record 16, come `verb`).
    #[allow(dead_code)]
    pub fn scelti(&mut self, n: usize, lascia: u16, r: [u16; 4]) {
        self.put(&[15]);
        for v in [n as u16, lascia, r[0], r[1], r[2], r[3]] {
            self.put(&v.to_le_bytes());
        }
    }
    #[allow(dead_code)]
    pub fn della_scelta(&mut self, id: u16, seg: u8, key: &[u8], label: &[u8]) {
        let da = self.n;
        self.verb(id, 0, seg, key, label);
        self.b[da] = 16;
    }
    /// Cerca del titolo (record 10): se ha i tasti, la parola e quante ne trova; la disegna il sistema.
    #[allow(dead_code)]
    pub fn cerca(&mut self, fuoco: bool, q: &[u8], stato: &[u8]) {
        self.put(&[10, fuoco as u8, q.len() as u8]);
        self.put(q);
        self.put(&[stato.len() as u8]);
        self.put(stato);
    }
    /// Un filtro della ricerca (record 11): segno di `SEGNI`, quante cose lascia, parola («tipo:video»).
    #[allow(dead_code)]
    pub fn filtro(&mut self, seg: u8, n: usize, parola: &[u8]) {
        let k = (n as u16).to_le_bytes();
        self.put(&[11, seg, k[0], k[1], parola.len() as u8]);
        self.put(parola);
    }
    /// Una cosa appena fatta (record 17): il sistema la dice con «Annulla», che manda la voce `id`.
    #[allow(dead_code)]
    pub fn fatto(&mut self, id: u16, n: u8, frase: &[u8]) {
        let k = id.to_le_bytes();
        self.put(&[17, k[0], k[1], n, frase.len() as u8]);
        self.put(frase);
    }
    pub fn sep(&mut self) {
        self.put(&[3]);
    }
    /// Titolo della finestra (record 8): per Anteprima il nome del file in vista.
    pub fn page(&mut self, s: &[u8]) {
        self.put(&[8, s.len() as u8]);
        self.put(s);
    }
    pub fn status(&mut self, s: &[u8]) {
        self.put(&[4, s.len() as u8]);
        self.put(s);
    }
    pub fn declare(&mut self, reply: &mut [u8; 16]) {
        self.flush(11, reply);
    }
    /// File `name` nella cartella dell'app: `write` scrive `data` da `off` (0 = da capo),
    /// altrimenti legge da `off`. La risposta arriva come tasto `K_FILE`.
    pub fn file(&mut self, write: bool, name: &[u8], off: u32, data: &[u8], reply: &mut [u8; 16]) {
        self.req(1 + write as u8, 0, name, off, data, reply);
    }
    /// Richiesta `File` qualunque: `op` 1 leggi, 2 scrivi, 3 nome, 5 crea in Documenti; `h` 0 =
    /// cartella dell'app, altrimenti un file dato dall'utente (`K_OPEN | h`).
    pub fn req(&mut self, op: u8, h: u8, name: &[u8], off: u32, data: &[u8], reply: &mut [u8; 16]) {
        self.req16(op, h as u16, name, off, data, reply);
    }
    /// Come `req` coi file delle raccolte (`h` fino a 65535).
    pub fn req16(&mut self, op: u8, h: u16, name: &[u8], off: u32, data: &[u8], reply: &mut [u8; 16]) {
        self.n = 0;
        self.put(&[name.len() as u8]);
        self.put(name);
        self.put(data);
        let (o, n) = (off.to_le_bytes(), (self.n as u16).to_le_bytes());
        let h = h.to_le_bytes();
        call(&[12, op, h[0], o[0], o[1], o[2], o[3], n[0], n[1], h[1], 0, 0], reply);
        self.n = 0;
    }
    /// Riga col cursore dopo `caret` caratteri (`u16::MAX` = nessuno); `mono` spaziatura fissa.
    pub fn caret_line(&mut self, x: u16, y: u16, c: u8, mono: bool, caret: u16, s: &[u8]) {
        if self.n + 12 + s.len() <= self.b.len() {
            let (x, y, k, n) = (x.to_le_bytes(), y.to_le_bytes(), caret.to_le_bytes(), (s.len() as u16).to_le_bytes());
            self.put(&[6, x[0], x[1], y[0], y[1], 0, c, mono as u8, k[0], k[1], n[0], n[1]]);
            self.put(s);
        }
    }
    /// Aspetta la risposta del file: byte letti all'inizio di `b`, `None` se il file non c'è o
    /// il disco non risponde. I tasti arrivati nel frattempo li restituisce poi `next_key`.
    pub fn file_wait(&mut self, reply: &mut [u8; 16]) -> Option<usize> {
        loop {
            call(&INPUT, reply);
            let k = u32_at(reply, 1);
            if reply[0] != 0x85 {
                call(&IDLE, reply);
            } else if k & 0xF000_0000 != K_FILE {
                // SAFETY: un solo thread per app.
                let (q, n) = unsafe { &mut *core::ptr::addr_of_mut!(HELD) };
                if (*n as usize) < q.len() {
                    q[*n as usize] = k;
                    *n += 1;
                }
            } else {
                if k & 0xFFFF == 0xFFFF {
                    return None;
                }
                call(&[12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], reply);
                return Some(u16::from_le_bytes([reply[1], reply[2]]) as usize);
            }
        }
    }
}

/// Tasti arrivati durante `file_wait`, in ordine.
static mut HELD: ([u32; 32], u8) = ([0; 32], 0);

/// Prossimo tasto (prima quelli tenuti da `file_wait`), `None` se non ce ne sono.
pub fn next_key(reply: &mut [u8; 16]) -> Option<u32> {
    // SAFETY: un solo thread per app.
    let (q, n) = unsafe { &mut *core::ptr::addr_of_mut!(HELD) };
    if *n > 0 {
        let k = q[0];
        q.copy_within(1.., 0);
        *n -= 1;
        return Some(k);
    }
    call(&INPUT, reply);
    (reply[0] == 0x85).then(|| u32_at(reply, 1))
}

/// `n` in decimale con almeno `d` cifre, scritto in `b` da `i`; restituisce la fine.
pub fn num(b: &mut [u8], mut i: usize, n: u32, d: u32) -> usize {
    let mut p = 1;
    while p * 10 <= n || p < 10u32.pow(d - 1) {
        p *= 10;
    }
    while p > 0 {
        b[i] = b'0' + (n / p % 10) as u8;
        (i, p) = (i + 1, p / 10);
    }
    i
}
