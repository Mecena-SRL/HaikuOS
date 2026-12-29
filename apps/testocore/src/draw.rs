//! Disegno a comandi e dichiarazione, nel formato di `desk/src/apps/iso.rs` (`paint_cmds`,
//! `decl`): l'app dice cosa, la scrivania disegna con i suoi caratteri e colori.
use super::*;
use crate::col::vcol;
use crate::syntax::FUNZIONE;

/// Colori del tema (`paint_cmds`).
pub const WINDOW: u8 = 0;
pub const TEXT: u8 = 1;
pub const TEXT2: u8 = 2;
pub const SEP: u8 = 3;
pub const ACCENT: u8 = 5;
pub const RED: u8 = 6;
pub const VERDE: u8 = 7;
pub const FIELD: u8 = 8;
pub const SOFT: u8 = 10;
pub const SIDEBAR: u8 = 11;
pub const TEXT3: u8 = 12;
/// Evidenziatore delle occorrenze e selezione del testo.
pub const MARK: u8 = 13;
pub const PICK: u8 = 14;
/// La riga dove il programma ha sbagliato.
pub const ERRATA: u8 = 21;
/// Scritto sulla luce.
pub const SU_LUCE: u8 = 34;
/// Il velo su tutto il foglio mentre c'è una domanda.
pub const VELO: u8 = 36;
/// L'occorrenza dove sei (`avviso` pieno), con l'inchiostro sopra.
pub const QUI: u8 = 35;
pub const INCHIOSTRO: u8 = 15;
/// Al più quanti punti trovati nella barra laterale: oltre, si cerca meglio.
const TROVATI: usize = 100;
/// Spazio dei comandi di disegno (`haiku_mk::userland`): oltre, il resto non si disegna.
pub const MAX_PAINT: usize = 16384;

pub fn nums(o: &mut Vec<u8>, v: &[i32]) {
    for &x in v {
        o.extend_from_slice(&(x.clamp(0, 0xFFFF) as u16).to_le_bytes());
    }
}

pub fn rect(o: &mut Vec<u8>, r: [i32; 4], rad: u8, c: u8) {
    if r[2] > 0 && r[3] > 0 && o.len() + 11 <= MAX_PAINT {
        o.push(1);
        nums(o, &r);
        o.extend_from_slice(&[rad, c]);
    }
}

/// Parola dell'interfaccia: `st` bit 0 grassetto, bit 1 allineata a destra in `w`, bit 2 non
/// tradotta, bit 3 tagliata a `w` coi puntini.
pub fn label(o: &mut Vec<u8>, x: i32, y: i32, w: i32, fs: u8, c: u8, st: u8, s: &str) {
    if o.len() + 11 + s.len() <= MAX_PAINT {
        o.push(2);
        nums(o, &[x, y, w]);
        o.extend_from_slice(&[fs, c, st, s.len() as u8]);
        o.extend_from_slice(s.as_bytes());
    }
}

pub fn button(o: &mut Vec<u8>, r: [i32; 4], main: bool, s: &str) {
    tasto(o, r, main as u8, s);
}

/// Pulsanti col loro peso (`ui::Peso`): 0 normale, 1 principale, poi questi.
pub const GRAVE: u8 = 2;
pub const CIFRA: u8 = 5;
pub const INCAVATO: u8 = 6;
pub fn tasto(o: &mut Vec<u8>, r: [i32; 4], peso: u8, s: &str) {
    if o.len() + 11 + s.len() <= MAX_PAINT {
        o.push(3);
        nums(o, &r);
        o.extend_from_slice(&[peso, s.len() as u8]);
        o.extend_from_slice(s.as_bytes());
    }
}

/// Riga di testo dell'utente: `st` bit 0 spaziatura fissa, bit 1 grassetto battuto due volte,
/// bit 2 grassetto, bit 3 corsivo, bit 4 sottolineato, bit 5 con le grazie; cursore dopo
/// `caret` caratteri (`u16::MAX` nessuno).
pub fn line(o: &mut Vec<u8>, x: i32, y: i32, fs: u8, c: u8, st: u8, caret: u16, s: &str) {
    if o.len() + 12 + s.len() <= MAX_PAINT {
        o.push(6);
        nums(o, &[x, y]);
        o.extend_from_slice(&[fs, c, st]);
        o.extend_from_slice(&caret.to_le_bytes());
        o.extend_from_slice(&(s.len() as u16).to_le_bytes());
        o.extend_from_slice(s.as_bytes());
    }
}

/// Un colore qualunque (`0xRRGGBB`, comando 24): da qui in poi `TINTA` è quello. Di sera il sistema lo schiarisce
/// quanto basta per leggerlo.
pub fn tinta(o: &mut Vec<u8>, c: u32) {
    if o.len() + 4 <= MAX_PAINT {
        o.push(24);
        o.extend_from_slice(&c.to_be_bytes()[1..]);
    }
}
pub const TINTA: u8 = 38;
/// Il fondo delle parole commentate.
pub const EVIDENZA: u8 = 39;

/// Una parte del codice (comando 25): `r` è il margine della sua prima riga, dove il segno per piegarla compare al
/// passaggio. Piegata il segno resta, e una capsula dice quante righe (`n`) nasconde. Con `MARGINE` è il margine
/// intero: lì non si scrive.
pub const MARGINE: usize = 0xFFFF;
pub fn parte(o: &mut Vec<u8>, r: [i32; 4], capsula: Option<[i32; 4]>, n: usize) {
    if o.len() + 19 <= MAX_PAINT {
        o.push(25);
        nums(o, &r);
        nums(o, &capsula.unwrap_or([0; 4]));
        nums(o, &[n as i32]);
    }
}

/// Un segno del sistema (`iso::SEGNI`), lato `s`.
pub fn segno(o: &mut Vec<u8>, x: i32, y: i32, s: i32, k: u8, c: u8) {
    if o.len() + 8 <= MAX_PAINT {
        o.push(7);
        nums(o, &[x, y]);
        o.extend_from_slice(&[s.clamp(1, 255) as u8, k, c]);
    }
}

/// Niente da mostrare, come `ui::vuoto` della scrivania: segno nel tondo, che cosa manca, una frase e, se
/// `azione` non è vuota, un pulsante. Torna dov'è il pulsante.
pub fn vuoto(o: &mut Vec<u8>, m: &Metrics, r: [i32; 4], k: u8, titolo: &str, frase: &str, azione: &str) -> [i32; 4] {
    let (fs, lunga) = (m.fs, |t: &str| t.chars().count() as i32);
    let (mut z, mut b) = (r, [0; 4]);
    if !azione.is_empty() {
        // Le lettere le misura il sistema: qui le righe si stimano, il pulsante sta sotto di loro.
        let righe = if frase.is_empty() { 0 } else { lunga(frase) * fs / 2 / (r[2] - 32).clamp(fs, fs * 22) + 1 };
        let (bw, bh) = ((lunga(azione) * fs * 6 / 10 + 36).min(r[2]), fs * 32 / 13);
        let testo = fs * 3 / 2 + righe * fs * 4 / 3 + 12 + bh;
        let alto = testo + if r[3] >= testo + 90 { fs * 4 + 10 } else { 0 };
        b = [r[0] + (r[2] - bw) / 2, r[1] + ((r[3] + alto) / 2).min(r[3]) - bh, bw, bh];
        z[3] = b[1] - 12 - r[1];
    }
    if o.len() + 13 + titolo.len() + frase.len() + 40 <= MAX_PAINT {
        o.push(16);
        nums(o, &z);
        o.extend_from_slice(&[k, !azione.is_empty() as u8, titolo.len() as u8, frase.len() as u8]);
        o.extend_from_slice(titolo.as_bytes());
        o.extend_from_slice(frase.as_bytes());
        if !azione.is_empty() {
            tasto(o, b, 1, azione);
        }
    }
    b
}

/// Campo di testo del sistema: `scelto` = tutto scelto, il primo tasto lo sostituisce; vuoto dice `cosa`.
pub fn campo(o: &mut Vec<u8>, r: [i32; 4], fuoco: bool, scelto: bool, s: &str, cosa: &str) {
    campo_con(o, r, fuoco as u8 | (scelto as u8) << 1, s, cosa);
}

/// Nel campo ci sono persone (`persone`): quelle già messe si vedono come gettoni.
pub const T_PERSONE: u8 = 8;

/// Il campo col suo stato: bit 0 col fuoco, bit 1 tutto scelto, bit 2 lettere a passo fisso (password), `T_PERSONE`.
pub fn campo_con(o: &mut Vec<u8>, r: [i32; 4], st: u8, s: &str, cosa: &str) {
    if o.len() + 12 + s.len() + cosa.len() <= MAX_PAINT {
        o.push(12);
        nums(o, &r);
        o.push(st);
        put_str(o, s);
        put_str(o, cosa);
    }
}

/// Un testo a più righe (comando 17): lo tiene il sistema, il cuore passa i tasti a `scrivi`. Falso se
/// non ci sta nel disegno: allora lo mostra il cuore.
pub fn riquadro(o: &mut Vec<u8>, r: [i32; 4], fuoco: bool, s: &str, cosa: &str) -> bool {
    riquadro_con(o, r, fuoco as u8, s, cosa)
}

/// `riquadro` senza il suo filo, dentro un fondo dell'app (`T_NUDO`): margini `NUDO`, righe alte una volta e
/// mezza il corpo. Con `T_MANDA` Invio è dell'app e va a capo Maiusc+Invio.
pub const T_NUDO: u8 = 8;
pub const T_MANDA: u8 = 16;
pub const NUDO: [i32; 2] = [8, 4];
pub fn riquadro_con(o: &mut Vec<u8>, r: [i32; 4], st: u8, s: &str, cosa: &str) -> bool {
    let ci_sta = s.len() < 15_000 && o.len() + 13 + s.len() + cosa.len() <= MAX_PAINT;
    if ci_sta {
        o.push(17);
        nums(o, &r);
        o.push(st);
        o.extend_from_slice(&(s.len() as u16).to_le_bytes());
        o.extend_from_slice(s.as_bytes());
        put_str(o, cosa);
    }
    ci_sta
}

/// Segni della barra laterale (`SEGNI` in `iso.rs`).
pub const S_CARTELLA: u8 = 33;
pub const S_ETICHETTA: u8 = 34;
pub const S_VASSOIO: u8 = 35;
pub const S_INVIA: u8 = 36;
pub const S_MATITA: u8 = 37;
pub const S_GLOBO: u8 = 38;
pub const S_CHIAVE: u8 = 39;
pub const S_WIFI: u8 = 40;
pub const S_TESTO: u8 = 41;
pub const S_TABELLA: u8 = 42;
pub const S_LEGAMI: u8 = 43;
pub const S_FINESTRA: u8 = 44;
pub const S_COMANDI: u8 = 45;
pub const S_TESSERA: u8 = 46;
pub const S_TUTTO: u8 = 47;
pub const S_RISPONDI: u8 = 48;
pub const S_ARCHIVIO: u8 = 49;
pub const S_ALLEGA: u8 = 50;
pub const S_CASUALE: u8 = 51;
pub const S_MICRO: u8 = 54;
pub const S_CRUSCOTTO: u8 = 55;
pub const S_STRATI: u8 = 56;
pub const S_PROCESSORE: u8 = 57;
pub const S_MEMORIA: u8 = 58;
pub const S_SCHEDA: u8 = 59;
pub const S_INGRANAGGIO: u8 = 60;
pub const S_CHIAMA: u8 = 0;
pub const S_SCUDO: u8 = 4;
pub const S_BLOCCA: u8 = 8;
pub const S_FUMETTO: u8 = 9;
pub const S_CAMPANA: u8 = 14;
pub const S_PERSONA: u8 = 15;
pub const S_STELLA: u8 = 16;
pub const S_VIA: u8 = 26;
pub const S_CERCA: u8 = 17;
pub const S_OROLOGIO: u8 = 20;
pub const S_PIU: u8 = 21;
pub const S_SPUNTA: u8 = 22;
pub const S_ELENCO: u8 = 27;
pub const S_CESTINO: u8 = 28;
pub const S_POSTA: u8 = 29;
/// Casella vuota (`+ 1` piena), pallino, nessun segno.
pub const S_CASELLA: u8 = 252;
pub const S_PUNTO: u8 = 254;
pub const S_NIENTE: u8 = 255;

/// Barra laterale del sistema (comando 14): isola, occhielli e righe li disegna la scrivania
/// (`desk/src/lato.rs`), uguali in tutte le app; qui solo dove cadono. La apre `Posti::barra` e la
/// chiude `Posti::fine`: se è più lunga dell'isola scorre.
pub struct Lato {
    /// L'isola dentro la colonna.
    pub r: [i32; 4],
    /// La prossima riga e il suo rientro.
    pub y: i32,
    pub dx: i32,
    alta: i32,
    nota: i32,
    /// Quanto è scorsa.
    pub(crate) giu: i32,
    /// Le sezioni messe finora; le disegna `Posti::fine`, che sa quante righe hanno.
    pub(crate) teste: Vec<Sezione>,
    chiuse: [u32; super::posti::SEZIONI],
}

/// Titolo di una sezione: dove, nome, quante righe, se è piegata, se ha il «+».
pub(crate) struct Sezione {
    pub y: i32,
    nome: String,
    pub sigla: u32,
    n: u32,
    pub piegata: bool,
    pub piu: bool,
}

impl Lato {
    /// Colonna in un'area larga `w`.
    pub fn largo(w: i32) -> i32 {
        (w * 22 / 100).clamp(180, 220)
    }

    /// L'isola in `col`; le righe cominciano `testa` punti sotto (le pagine del lato, che non scorrono).
    pub(crate) fn new(o: &mut Vec<u8>, col: [i32; 4], m: &super::Metrics, giu: i32, testa: i32, chiuse: [u32; super::posti::SEZIONI]) -> Lato {
        let r = isola(o, col);
        let r = [r[0], r[1] + testa, r[2], r[3] - testa];
        scorre(o, [r[0], r[1] + 2, r[2], r[3] - 4], giu);
        let alta = m.riga();
        Lato { r, y: r[1] + 6, dx: 0, alta, nota: if m.dito { alta } else { m.fs * 85 / 100 * 2 }, giu, teste: Vec::new(), chiuse }
    }

    /// Una riga alta `h` che comincia a `y` si vede almeno in parte.
    fn vede(&self, y: i32, h: i32) -> bool {
        y + h > self.r[1] + self.giu && y < self.r[1] + self.r[3] + self.giu
    }

    /// Titolo di una sezione: le righe che seguono sono sue. Se le sezioni sono più d'una si piegano
    /// premendo il titolo, e lo fa il sistema: le righe di una piegata non si vedono e non si toccano.
    pub fn occhiello(&mut self, t: &str) {
        self.sezione(t, false);
    }

    /// Lo stesso, col «+» in fondo per aggiungerne: torna dove si preme.
    pub fn occhiello_piu(&mut self, t: &str) -> [i32; 4] {
        self.sezione(t, true);
        let [x, y, w, h] = self.testa(self.teste.last().map_or(0, |t| t.y));
        [x + w - PIU, y, PIU, h]
    }

    fn sezione(&mut self, nome: &str, piu: bool) {
        self.y += if self.y > self.r[1] + 6 { 6 } else { 0 };
        let sigla = nome.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193)) | 1;
        self.teste.push(Sezione { y: self.y, nome: nome.into(), sigla, n: 0, piegata: self.chiuse.contains(&sigla), piu });
        self.y += self.nota + 4;
    }

    pub(crate) fn testa(&self, y: i32) -> [i32; 4] {
        [self.r[0] + 6, y, self.r[2] - 12, self.nota]
    }

    /// Disegna i titoli delle sezioni. Vero se si piegano.
    pub(crate) fn titoli(&self, o: &mut Vec<u8>) -> bool {
        let piega = self.teste.len() > 1 || self.teste.iter().any(|t| t.piegata);
        for t in self.teste.iter().filter(|t| self.vede(t.y, self.nota)) {
            pezzo(o, 1, self.testa(t.y), [S_NIENTE, 0, t.piegata as u8 | (piega as u8) << 3 | (t.piu as u8) << 4], &t.nome, &format!("{}", t.n));
        }
        piega
    }

    /// Un filo chiude la sezione: quel che segue non si piega con lei.
    pub fn filo(&mut self, o: &mut Vec<u8>) {
        rect(o, [self.r[0] + 14, self.y + 3, self.r[2] - 28, 1], 0, SEP);
        self.y += 8;
    }

    /// Una riga: segno (`S_…`) e suo colore (per pallino e casella), nome, coda (quanti, o il tasto),
    /// stato (bit 0 scelta, 1 nome dell'utente, 2 coda d'allarme). Torna dove si clicca.
    pub fn voce(&mut self, o: &mut Vec<u8>, segno: (u8, u8), t: &str, coda: &str, st: u8) -> [i32; 4] {
        if let Some(s) = self.teste.last_mut() {
            s.n += 1;
            if s.piegata {
                return [0; 4];
            }
        }
        let r = [self.r[0] + 6 + self.dx, self.y, self.r[2] - 12 - self.dx, self.alta];
        if self.vede(self.y, self.alta) {
            pezzo(o, 2, r, [segno.0, segno.1, st], t, coda);
        }
        self.y += self.alta + 2;
        r
    }
}

/// Larghezza del «+» in fondo al titolo di una sezione.
pub(crate) const PIU: i32 = 28;

/// Fondo di una riga del contenuto (persone, messaggi, note): scelta o no, il sistema mette anche il
/// passaggio del puntatore. Sopra l'app scrive coi colori di sempre.
pub fn scelta(o: &mut Vec<u8>, r: [i32; 4], on: bool) {
    pezzo(o, 3, r, [S_NIENTE, 0, on as u8], "", "");
}

/// Una riga con anteprima (comando 18): chi, quando, che cosa (può mancare), un assaggio. La disegna il
/// sistema (`desk/src/anteprima.rs`), alta `Metrics::anteprima`.
pub struct Anteprima<'a> {
    pub chi: &'a str,
    pub quando: &'a str,
    pub oggetto: &'a str,
    pub assaggio: &'a str,
    /// Gli `R_…` insieme.
    pub st: u8,
    /// Quante cose nuove, col numero (0 = nessuno).
    pub conto: usize,
    /// Segni (`S_…`): al posto delle iniziali, e davanti all'assaggio.
    pub volto: u8,
    pub segno: u8,
}

impl Default for Anteprima<'_> {
    fn default() -> Self {
        Anteprima { chi: "", quando: "", oggetto: "", assaggio: "", st: 0, conto: 0, volto: S_NIENTE, segno: S_NIENTE }
    }
}

pub const R_SCELTA: u8 = 1;
/// Da leggere: il punto e il grassetto.
pub const R_NUOVA: u8 = 2;
pub const R_STELLA: u8 = 4;
/// Col dito scorre di lato (`azioni`): arriva come clic con `K_ALT`, verso sinistra anche `K_CTRL`.
pub const R_LATO: u8 = 8;
/// Il ritratto è anche la casella della scelta multipla; `R_PRESA` è dentro la scelta.
pub const R_RITRATTO: u8 = 16;
pub const R_PRESA: u8 = 32;
/// Chi e segno nel colore dell'allarme (una chiamata persa).
pub const R_ALLARME: u8 = 64;

pub fn anteprima(o: &mut Vec<u8>, r: [i32; 4], a: &Anteprima) {
    // Un assaggio lungo non serve: si vede una riga.
    let t = [a.chi, a.quando, a.oggetto, a.assaggio].map(|s| cut(s, 120));
    if o.len() + 17 + t.iter().map(|s| s.len()).sum::<usize>() <= MAX_PAINT {
        o.push(18);
        nums(o, &r);
        o.extend([a.st, a.conto.min(255) as u8, a.volto, a.segno]);
        t.iter().for_each(|s| put_str(o, s));
    }
}

/// Che cosa fanno le righe tirate di lato (comando 19): verso destra riordina, verso sinistra toglie.
/// Prima delle righe; una parola vuota: da quella parte niente.
pub fn azioni(o: &mut Vec<u8>, destra: (u8, &str), sinistra: (u8, &str)) {
    o.extend([19, destra.0, sinistra.0]);
    put_str(o, destra.1);
    put_str(o, sinistra.1);
}

/// Il ritratto di una persona (comando 20) nel tondo di diametro `d`: le iniziali, o il segno `volto`.
pub fn ritratto(o: &mut Vec<u8>, x: i32, y: i32, d: i32, nome: &str, volto: u8) {
    if o.len() + 8 + nome.len() <= MAX_PAINT {
        o.push(20);
        nums(o, &[x, y]);
        o.extend([d.clamp(8, 255) as u8, volto]);
        put_str(o, nome);
    }
}

/// Un comando tondo a solo segno (comando 22) in `[x, y, d]`; `nome` va nel cartellino. Torna dove si preme.
pub const TONDO_NUDO: u8 = 0;
pub const TONDO_ACCESO: u8 = 1;
pub const TONDO_PIENO: u8 = 2;
pub const TONDO_SPENTO: u8 = 3;
pub const TONDO: u8 = 4;
pub fn tondo(o: &mut Vec<u8>, [x, y, d]: [i32; 3], segno: u8, st: u8, nome: &str) -> [i32; 4] {
    if o.len() + 10 + nome.len() <= MAX_PAINT {
        o.push(22);
        nums(o, &[x, y, d]);
        o.extend([segno, st]);
        put_str(o, nome);
    }
    [x, y, d, d]
}

/// Dove stanno le parti della testata di una persona o di una cosa: ritratto, nome, nota, tondi dei comandi (con
/// la parola sotto), e quanto è alta. In un foglio basso (`bassa`) va tutto su una riga;
/// se è anche stretto, i comandi vanno sotto, così il nome e le parole si leggono.
pub struct Posa {
    pub volto: [i32; 4],
    pub nome: [i32; 4],
    pub nota: [i32; 4],
    pub comandi: Vec<[i32; 4]>,
    pub alta: i32,
}

/// Le misure della testata in `(x, y)` larga `w`: `d` il ritratto, `n` i comandi.
pub fn posa(fs: i32, dito: bool, bassa: bool, [x, y, w]: [i32; 3], d: i32, nota: bool, n: usize) -> Posa {
    let (n, grande, sotto) = (n as i32, fs * 3 / 2, fs * 85 / 100 * 5 / 4);
    let (passo, tondo) = if bassa { (54, 28) } else if dito { (72, 44) } else { (64, 32) };
    let passo = passo.min(if bassa { w / 2 } else { w } / n.max(1));
    let alto = tondo + 3 + sotto;
    let fila = |passo: i32, x: i32, y: i32| (0..n).map(|i| [x + i * passo, y, passo, alto]).collect::<Vec<_>>();
    if bassa {
        let d = d.min(44);
        let stretto = n > 2 && w - d - 16 - n * 54 < fs * 8;
        let passo = if stretto { 54.min(w / n) } else { passo };
        let riga = if stretto { d } else { d.max(alto) };
        let (tx, tw) = (x + d + 12, (w - d - 16 - if stretto { 0 } else { n * passo }).max(1));
        let ty = y + (riga - fs * 5 / 4 - if nota { sotto + 2 } else { 0 }) / 2;
        let comandi = if stretto { fila(passo, x + (w - n * passo) / 2, y + d + 6) } else { fila(passo, x + w - n * passo, y) };
        return Posa { volto: [x, y, d, d], nome: [tx, ty, tw, fs * 5 / 4], nota: [tx, ty + fs * 5 / 4 + 2, tw, sotto], comandi, alta: if stretto { d + 6 + alto } else { riga } };
    }
    let ny = y + d + 8;
    let sy = ny + grande * 5 / 4 + 2;
    let cy = sy + if nota { sotto + 10 } else { 8 };
    Posa { volto: [x + (w - d) / 2, y, d, d], nome: [x, ny, w, grande * 5 / 4], nota: [x, sy, w, sotto], comandi: fila(passo, x + (w - n * passo) / 2, cy), alta: cy - y + if n > 0 { alto } else { -8 } }
}

/// Testata di una persona o di una cosa (comando 21): il ritratto, il nome, una riga sola e i comandi più usati,
/// al più cinque (segno, parola, acceso). Torna quanto è alta e dove si preme ogni comando.
pub fn testata(o: &mut Vec<u8>, m: &super::Metrics, z: [i32; 3], volto: u8, nome: &str, nota: &str, comandi: &[(u8, &str, bool)]) -> (i32, Vec<[i32; 4]>) {
    let bassa = m.h < 320;
    let p = posa(m.fs, m.dito, bassa, z, 64, !nota.is_empty(), comandi.len());
    let (nome, nota) = (cut(nome, 200), cut(nota, 200));
    if o.len() + 14 + nome.len() + nota.len() + comandi.iter().map(|c| c.1.len() + 3).sum::<usize>() <= MAX_PAINT {
        o.push(21);
        nums(o, &z);
        o.extend([bassa as u8, volto]);
        put_str(o, nome);
        put_str(o, nota);
        o.push(comandi.len() as u8);
        for c in comandi {
            o.extend([c.0, c.2 as u8]);
            put_str(o, c.1);
        }
    }
    (p.alta, p.comandi)
}

/// L'andamento di un numero nel tempo (comando 27, `ui::andamento`): i valori da 0 a 254, da sinistra a destra;
/// `IGNOTO` = lì non si sa. Con `griglia` un filo a ogni quarto.
pub const IGNOTO: u8 = 255;
pub fn andamento(o: &mut Vec<u8>, r: [i32; 4], griglia: bool, c: u8, v: &[u8]) {
    let v = &v[v.len().saturating_sub(255)..];
    if o.len() + 12 + v.len() <= MAX_PAINT {
        o.push(27);
        nums(o, &r);
        o.extend([griglia as u8, c, v.len() as u8]);
        o.extend_from_slice(v);
    }
}

/// Fermandosi su `r` il sistema dice `s` nel cartellino (comando 28).
pub fn cartellino(o: &mut Vec<u8>, r: [i32; 4], s: &str) {
    if o.len() + 10 + s.len().min(255) <= MAX_PAINT {
        o.push(28);
        nums(o, &r);
        put_str(o, s);
    }
}

/// Un testo che va a capo da solo dentro `r` (comando 5): di una persona o un nome, non si traduce.
pub fn paragrafo(o: &mut Vec<u8>, r: [i32; 4], fs: u8, c: u8, s: &str) {
    if o.len() + 13 + s.len() <= MAX_PAINT {
        o.push(5);
        nums(o, &r);
        o.extend([fs, c]);
        o.extend_from_slice(&(s.len() as u16).to_le_bytes());
        o.extend_from_slice(s.as_bytes());
    }
}

/// Lo stesso con una frase dell'interfaccia: il sistema la traduce.
pub fn frase(o: &mut Vec<u8>, r: [i32; 4], fs: u8, c: u8, s: &str) {
    paragrafo(o, r, fs, c | 128, s);
}

/// Primi `n` byte di `s` senza spezzare una lettera.
pub fn cut(s: &str, n: usize) -> &str {
    let mut n = n.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

/// Titolo di un gruppo, anche dentro il contenuto: maiuscolo e del colore della luce.
pub fn occhiello(o: &mut Vec<u8>, r: [i32; 4], t: &str) {
    pezzo(o, 1, r, [S_NIENTE, 0, 0], t, "");
}

/// L'isola sola (per chi dentro ha un elenco suo): torna il suo rettangolo.
pub fn isola(o: &mut Vec<u8>, col: [i32; 4]) -> [i32; 4] {
    pezzo(o, 0, col, [S_NIENTE, 0, 0], "", "");
    [col[0] + 6, col[1] + 6, col[2] - 12, col[3] - 12]
}

/// L'isola dell'ispettore, con la × (la usa `Posti`): torna dove va il contenuto.
pub fn aspetto(o: &mut Vec<u8>, col: [i32; 4]) -> [i32; 4] {
    pezzo(o, 4, col, [S_NIENTE, 0, 0], "", "");
    [col[0] + 22, col[1] + 22, col[2] - 44, col[3] - 44]
}

/// Il bordo del posto `k` (0 barra laterale, 1 ispettore) nella colonna `col`: il sistema lo fa trascinare.
pub(crate) fn bordo(o: &mut Vec<u8>, k: u8, col: [i32; 4]) {
    pezzo(o, 5, col, [k, 0, 0], "", "");
}

/// Il foglietto di una domanda, col velo su tutto il resto: largo `cw`, alto `ch`, un po' sopra la metà.
pub fn domanda(o: &mut Vec<u8>, m: &super::Metrics, cw: i32, ch: i32) -> [i32; 4] {
    rect(o, [0, 0, m.w, m.h], 0, VELO);
    let r = [(m.w - cw) / 2, ((m.h - ch) * 2 / 5).max(8), cw, ch];
    rect(o, [r[0] - 1, r[1] - 1, cw + 2, ch + 2], 15, SEP);
    rect(o, r, 14, WINDOW);
    r
}

/// Apre la zona `r` che scorre di `giu` (comando 15); con `r` vuoto la chiude, e `giu` è quanto è alta intera.
pub fn scorre(o: &mut Vec<u8>, r: [i32; 4], giu: i32) {
    o.push(15);
    nums(o, &[r[0], r[1], r[2], r[3], giu]);
}

/// Chiude la zona `r` aperta con `scorre`: intera è alta `alta`, e le zone di clic messe lì dentro
/// prendono il loro posto sul foglio.
pub fn scorsa<H>(o: &mut Vec<u8>, r: [i32; 4], giu: i32, alta: i32, hits: &mut [([i32; 4], H)]) {
    scorre(o, [0; 4], alta);
    for (h, _) in hits {
        let (a, b) = ((h[1] - giu).max(r[1]), (h[1] + h[3] - giu).min(r[1] + r[3]));
        (h[1], h[3]) = (a, (b - a).max(0));
    }
}

/// Una pagina sopra l'elenco, sul foglio stretto: ‹ Indietro nel titolo (voce `id`) e il nome della
/// pagina (record 8, vuoto = lo dice già il contenuto).
pub fn pagina(o: &mut Vec<u8>, id: u16, nome: &str) {
    verb(o, id, 0, 4, "Esc", "Indietro");
    o.push(8);
    put_str(o, nome);
}

fn pezzo(o: &mut Vec<u8>, tipo: u8, r: [i32; 4], b: [u8; 3], t: &str, coda: &str) {
    if o.len() + 15 + t.len().min(255) + coda.len() <= MAX_PAINT {
        o.extend([14, tipo]);
        nums(o, &r);
        o.extend(b);
        put_str(o, t);
        put_str(o, coda);
    }
}

/// Selettore a parole del sistema (le viste di un'app): `sel` è la scelta. Torna le zone, parti uguali.
pub fn segmenti(o: &mut Vec<u8>, r: [i32; 4], sel: usize, parole: &[&str]) -> Vec<[i32; 4]> {
    let n = parole.len() as i32;
    if o.len() + 11 + parole.iter().map(|p| p.len() + 1).sum::<usize>() <= MAX_PAINT {
        o.push(13);
        nums(o, &r);
        o.extend_from_slice(&[sel as u8, n as u8]);
        parole.iter().for_each(|p| put_str(o, p));
    }
    (0..n).map(|i| [r[0] + r[2] * i / n, r[1], r[2] * (i + 1) / n - r[2] * i / n, r[3]]).collect()
}

/// Lo stesso coi soli segni (`S_…`): il nome lo dice il cartellino. Le pagine del lato (`Posti::con`).
pub fn segmenti_segni(o: &mut Vec<u8>, r: [i32; 4], sel: usize, voci: &[(u8, &str)]) {
    let v: Vec<String> = voci.iter().map(|v| format!("\u{1}{}{}", v.0 as char, v.1)).collect();
    segmenti(o, r, sel, &v.iter().map(|s| s.as_str()).collect::<Vec<_>>());
}

/// Pezzo di riga fra due caratteri con la sua tinta; le tabulazioni come spazi.
/// Scrive i caratteri da `c0` a `c1` di `l`; `x` dice dove cade ognuno.
fn run(o: &mut Vec<u8>, l: &str, (c0, c1): (usize, usize), x: impl Fn(usize) -> i32, y: i32, fs: u8, t: Tint) {
    let (c, bold) = t.style();
    crate::col::pezzi(l, c0, c1, |da, s| {
        if !s.trim().is_empty() {
            line(o, x(da), y, fs, c, 1 | (bold as u8) << 1, u16::MAX, s);
        }
    });
}

/// Record della dichiarazione: n u8 e testo (al più 255 byte, senza spezzare una lettera).
pub fn put_str(o: &mut Vec<u8>, s: &str) {
    let s = cut(s, 255);
    o.push(s.len() as u8);
    o.extend_from_slice(s.as_bytes());
}

/// Record 22: quello che «Copia» prende adesso (al più 255 byte). Chi lo dichiara riceve anche «Incolla».
pub fn appunti(o: &mut Vec<u8>, s: &str) {
    o.push(22);
    put_str(o, s);
}

pub fn item(o: &mut Vec<u8>, id: u16, st: u8, key: &str, l: &str) {
    o.push(2);
    o.extend_from_slice(&id.to_le_bytes());
    o.push(st);
    put_str(o, key);
    put_str(o, l);
}

pub fn menu(o: &mut Vec<u8>, t: &str) {
    o.push(1);
    put_str(o, t);
}

/// Verbo della zona libera: id, stato (bit 0 spento), segno (0 annulla, 1 ripeti, 2 cerca, 3 più,
/// 4 indietro, 5 cestino, 6 stella, 7 avanti, 8 foglio).
pub fn verb(o: &mut Vec<u8>, id: u16, st: u8, sym: u8, key: &str, l: &str) {
    o.push(5);
    o.extend_from_slice(&id.to_le_bytes());
    o.extend_from_slice(&[st, sym]);
    put_str(o, key);
    put_str(o, l);
}

/// Il rettangolo che tiene `a` e `b`: il testo scelto su più righe.
pub fn unisci(a: Option<[i32; 4]>, b: [i32; 4]) -> [i32; 4] {
    let Some(a) = a else { return b };
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

/// Più cose scelte (record 15): quante, la voce che lascia la scelta e la zona dove il sistema mette la capsula
/// coi comandi; quelli seguono con `della_scelta`.
pub fn scelti(o: &mut Vec<u8>, n: usize, lascia: u16, r: [i32; 4]) {
    o.push(15);
    nums(o, &[n as i32, lascia as i32, r[0], r[1], r[2], r[3]]);
}

/// Un comando per tutte le cose scelte (record 16), come `verb`.
pub fn della_scelta(o: &mut Vec<u8>, id: u16, sym: u8, key: &str, l: &str) {
    let n = o.len();
    verb(o, id, 0, sym, key, l);
    o[n] = 16;
}

/// Una cosa appena fatta che si può annullare (record 17): per 8 secondi il sistema la dice in un biglietto
/// con «Annulla» (la voce `id`). `n` cambia a ogni cosa fatta, anche se la frase è la stessa.
pub fn fatto(o: &mut Vec<u8>, id: u16, n: u8, frase: &str) {
    o.push(17);
    nums(o, &[id as i32]);
    o.push(n);
    put_str(o, frase);
}

/// La voce del primo suggerimento: il `k` è `SUGG + k`.
pub const SUGG: u16 = 900;
/// La voce «Correggi» (Alt+Invio): anche il tasto accanto a uno sbaglio la dà.
pub const CORREGGI: u16 = 899;
/// Appunti per chiunque dichiari il record 22 (`appunti`): le voci «Copia» e «Incolla» le fa il
/// sistema, che all'app non dà mai gli appunti se non quando la persona incolla.
pub const COPIA: u16 = 898;
pub const INCOLLA: u16 = 897;
/// Il testo incollato arriva come tasti `K_INCOLLA | carattere`, chiuso da `K_INCOLLA` solo.
pub const K_INCOLLA: u32 = super::K_CTRL | super::K_ALT;

/// Uno sbaglio (comando 23): un'onda di corallo lunga `w` col centro a `y`.
pub fn onda(o: &mut Vec<u8>, x: i32, y: i32, w: i32) {
    if w > 0 && o.len() + 7 <= MAX_PAINT {
        o.push(23);
        nums(o, &[x, y, w]);
    }
}

/// Lo sbaglio sotto il cursore (record 20): dove, che cos'è, come si scrive (vuoto = si toglie; `None` = nessun
/// rimedio). Lo dice il sistema lì accanto, col rimedio da premere (`CORREGGI`).
pub fn sbaglio(o: &mut Vec<u8>, r: [i32; 4], n: &super::rivedi::Nota) {
    o.push(20);
    nums(o, &r);
    o.push(n.giusto.is_some() as u8);
    put_str(o, n.frase);
    put_str(o, n.giusto.as_deref().unwrap_or(""));
}

/// Prima di un suggerimento: niente, il ritratto di chi si chiama così, delle lettere; se no un segno `S_…`.
pub const P_NIENTE: u8 = 255;
pub const P_VOLTO: u8 = 254;
pub const P_LETTERE: u8 = 253;

/// Si può finire quel che si scrive in `r` (record 18): seguono i `suggerito`. `primo`: il primo è già scelto, solo
/// se l'elenco è stato chiesto. Lo mostra il sistema, che prende frecce e Invio e torna `K_MENU | SUGG + k`.
pub fn suggeriti(o: &mut Vec<u8>, r: [i32; 4], primo: bool) {
    o.push(18);
    nums(o, &[SUGG as i32, r[0], r[1], r[2], r[3]]);
    o.push(primo as u8);
}

/// Un suggerimento (record 19): che cosa ha davanti (con le sue lettere, se `P_LETTERE`), il testo, la coda.
pub fn suggerito(o: &mut Vec<u8>, prima: u8, lettere: &str, testo: &str, coda: &str) {
    o.extend([19, prima]);
    [lettere, testo, coda].iter().for_each(|s| put_str(o, s));
}

/// La voce che fa partire il programma.
pub const ESEGUI: u16 = 40;

/// Un programma che il sistema può eseguire (record 21): quante volte la persona lo ha fatto partire e le righe (da 0)
/// dove si ferma. L'app salva prima di contarne una in più; il sistema risponde con `FERMO` ed `ERRORE`.
pub fn programma(o: &mut Vec<u8>, volte: u8, soste: &[usize]) {
    let n = soste.len().min(255);
    o.extend([21, volte, n as u8]);
    soste[..n].iter().for_each(|&r| o.extend((r.min(0xFFFE) as u16 + 1).to_le_bytes()));
}

/// Cerca del titolo (record 10): se la casella ha i tasti, la parola e quanti ne trova, al
/// `i`-esimo («2 di 7»; `i` = 0 senza posizione: «7 trovati»). La disegna il sistema (`SYS_CERCA`).
pub fn cerca(o: &mut Vec<u8>, fuoco: bool, q: &str, i: usize, n: usize) {
    let s = match (i, n) {
        _ if q.is_empty() => String::new(),
        (_, 0) => "Nessun risultato".into(),
        (0, 1) => "1 trovato".into(),
        (0, n) => format!("{n} trovati"),
        _ => format!("{i} di {n}"),
    };
    o.extend([10, fuoco as u8]);
    put_str(o, q);
    put_str(o, &s);
}

/// Un filtro che la ricerca sa usare (record 11): `parola` («non:letti», vedi `filtri`), quante cose
/// lascia e il segno. Il sistema li propone sotto la casella.
pub fn filtro(o: &mut Vec<u8>, segno: u8, n: usize, parola: &str) {
    o.extend([11, segno]);
    o.extend((n.min(65535) as u16).to_le_bytes());
    put_str(o, &parola.replace(' ', "\u{a0}"));
}

/// Riga degli strumenti in cima all'area (barra unica): le voci in `x, y, w, h` (larga `w` con tutte
/// le voci), la riga alta `rh` col filo. Se ci sta intera, la scrivania la porta nell'intestazione.
pub fn riga(o: &mut Vec<u8>, x: i32, y: i32, w: i32, h: i32, rh: i32) {
    o.push(9);
    for v in [x, w] {
        o.extend_from_slice(&(v.clamp(0, 0xFFFF) as u16).to_le_bytes());
    }
    o.extend_from_slice(&[y.clamp(0, 255) as u8, h.clamp(0, 255) as u8, rh.clamp(0, 255) as u8]);
}

impl<S: Side> Testo<S> {
    /// Comandi di disegno dell'area (senza la lunghezza in testa): numeri di riga, riga del
    /// cursore, occorrenze, selezione, testo colorato, cursore e barra in fondo.
    pub fn paint(&mut self, o: &mut Vec<u8>) {
        o.clear();
        self.clamp_top();
        let m = self.m;
        let (adv, lh, fs) = (m.adv64, m.lh, m.fs as u8);
        let (g, x0, h, su, sx) = (self.gutter(), self.x0(), m.h - self.bar_h(), self.riga_h(), self.sx());
        let ty = (lh - m.fs * 5 / 4) / 2;
        rect(o, [sx, su, g, h - su], 0, SIDEBAR);
        if g > 0 {
            parte(o, [sx, su, g, h - su], None, MARGINE);
        }
        let sel = self.sel();
        let k = chars(&self.fields[0]);
        let find = self.finding() && k > 0;
        // L'occorrenza dove sei: ambra piena al posto della selezione.
        let qui = if find && self.on_hit() { sel.map(|s| s.0) } else { None };
        let cv = (self.cur.row, self.vpos(self.cur).0);
        let coppia = if self.focus.is_none() && sel.is_none() { self.coppia() } else { None };
        let (mut v, mut tints) = (Some(self.top), (usize::MAX, Vec::new()));
        self.sbaglio = None;
        self.capsule.clear();
        for i in 0..self.rows() as i32 {
            let Some((r, s)) = v else { break };
            v = self.next_v((r, s));
            let (y, (a, e), len) = (su + 4 + i * lh, self.piece((r, s)), self.len(r));
            if tints.0 != r {
                let mut a = self.aperto(r);
                tints = (r, spans(self.lang, &self.lines[r], &mut a));
            }
            let sbagli = self.sbagli(r);
            let l = &self.lines[r];
            let inizio = if self.wrap { vcol(l, a) } else { self.left };
            // L'a capo scelto, oltre la fine della riga, vale una cella.
            let cx = |c: usize| x0 + (((vcol(l, c) + c.saturating_sub(len)) as i32 - inizio as i32) * adv + 32) / 64;
            let band = |o: &mut Vec<u8>, c0: usize, c1: usize, col: u8| {
                if c0 < c1 {
                    rect(o, [cx(c0), y, cx(c1) - cx(c0), lh], 0, col);
                }
            };
            let fermo = self.fermo.filter(|f| f.0 == r).map(|f| if f.1 { ERRATA } else { MARK });
            if r == self.cur.row || fermo.is_some() {
                rect(o, [sx + g, y, m.w - sx - g, lh], 0, fermo.unwrap_or(SIDEBAR));
            }
            if s == 0 && g > 0 {
                let (w, sosta) = (g - (1 + self.ha_parti() as i32) * adv / 64, self.soste.contains(&r));
                if sosta {
                    rect(o, [sx + 3, y + 1, w - 1, lh - 2], lh as u8 / 2 - 1, ACCENT);
                }
                let c = if sosta { SU_LUCE } else if r == self.cur.row { TEXT2 } else { TEXT3 };
                label(o, sx, y + ty, w, fs, c, 6, &format!("{}", r + 1));
            }
            if find {
                for c in self.hits(r) {
                    band(o, c.max(a), (c + k).min(e), if qui == Some(at(r, c)) { QUI } else { MARK });
                }
            }
            for p in coppia.iter().flatten().filter(|p| p.row == r && (a..e).contains(&p.col)) {
                band(o, p.col, p.col + 1, PICK);
            }
            if let Some((sa, sb)) = sel.filter(|(sa, sb)| qui.is_none() && sa.row <= r && r <= sb.row) {
                // Una cella in più per l'a capo scelto, alla fine della riga.
                let c0 = if r == sa.row { sa.col } else { 0 };
                let c1 = if r == sb.row { sb.col } else { len + 1 };
                band(o, c0.max(a), c1.min(if e == len { e + 1 } else { e }), PICK);
            }
            let l = &self.lines[r];
            let mut c = a;
            for &(s0, s1, t) in &tints.1 {
                let (s0, s1) = (s0.max(a), s1.min(e));
                if s0 < s1 {
                    run(o, l, (c, s0), cx, y + ty, fs, Tint::Plain);
                    run(o, l, (s0, s1), cx, y + ty, fs, t);
                    c = s1;
                }
            }
            run(o, l, (c, e.max(c)), cx, y + ty, fs, Tint::Plain);
            for n in sbagli {
                let (c0, c1) = (n.da.max(a), n.a.min(e));
                if c0 < c1 {
                    onda(o, cx(c0), y + lh - 2, cx(c1) - cx(c0));
                    if self.tocca(r, &n) {
                        self.sbaglio = Some(([cx(c0), y, cx(c1) - cx(c0), lh], n));
                    }
                }
            }
            let fine = (e == len).then(|| cx(e));
            self.paint_margine(o, r, y, s == 0, fine);
            let l = &self.lines[r];
            let cx = |c: usize| x0 + (((vcol(l, c) + c.saturating_sub(len)) as i32 - inizio as i32) * adv + 32) / 64;
            let band = |o: &mut Vec<u8>, c0: usize, c1: usize, col: u8| {
                if c0 < c1 {
                    rect(o, [cx(c0), y, cx(c1) - cx(c0), lh], 0, col);
                }
            };
            if let Some(q) = qui.filter(|q| q.row == r) {
                let (c0, c1) = (q.col.max(a), (q.col + k).min(e));
                if c0 < c1 {
                    band(o, c0, c1, QUI);
                    run(o, l, (c0, c1), cx, y + ty, fs, Tint::Qui);
                }
            }
            if self.focus.is_none() && !self.dorme && (r, s) == cv {
                let x = cx(self.cur.col).max(x0);
                self.punto = [x, y];
                if m.cells {
                    // Nel terminale il cursore è una cella, con la lettera al rovescio.
                    rect(o, [x, y, adv / 64, lh], 0, ACCENT);
                    let c = self.cur.col;
                    run(o, l, (c, (c + 1).min(len)), |_| x, y + ty, fs, Tint::Back);
                } else {
                    rect(o, [x - 1, y + 1, 2, lh - 2], 0, ACCENT);
                }
            }
        }
        if let Some((y, alto)) = self.scorri(h - su) {
            rect(o, [m.w - 7, su + y + 2, 5, alto - 4], 2, SEP);
        }
        self.paint_bar(o, 0);
        self.paint_lato(o, [0, su, sx, h - su]);
    }

    /// La barra laterale di chi scrive, nella colonna `col` o sopra il foglio: l'indice (i titoli rientrati, o le
    /// funzioni e i tipi del codice) e i punti trovati. Il clic porta lì (`voce_premi`).
    pub fn paint_lato(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let m = self.m;
        let Some(mut l) = self.apri_lato(o, col) else { return };
        let mut hits = Vec::new();
        if self.posti.pagina == 0 {
            let v = self.indice();
            let qui = (0..v.len()).filter(|&i| v[i].0 <= self.cur.row).max_by_key(|&i| v[i].0);
            for (i, (r, g, t)) in v.iter().enumerate() {
                if *g >= FUNZIONE && (i == 0 || v[i - 1].1 != *g) {
                    l.occhiello(if *g == FUNZIONE { "Funzioni" } else { "Tipi" });
                }
                l.dx = if *g < FUNZIONE { (*g as i32 - 1).min(5) * 14 } else { 0 };
                hits.push((l.voce(o, (S_NIENTE, 0), cut(t, 80), "", 2 | (Some(i) == qui) as u8), (at(*r, 0), 0)));
            }
            if v.is_empty() {
                vuoto(o, &m, l.r, S_ELENCO, "Nessun titolo", if self.lang.code() { "Qui compaiono le funzioni e i tipi." } else { "Qui compaiono i titoli del testo." }, "");
            }
        } else {
            let k = chars(&self.fields[0]);
            let qui = self.on_hit().then(|| self.sel().unwrap().0);
            let trovati = (0..if k > 0 { self.lines.len() } else { 0 }).flat_map(|r| self.hits(r).into_iter().map(move |c| at(r, c)));
            for p in trovati.take(TROVATI) {
                // Qualche parola prima, così la si riconosce.
                let t = &self.lines[p.row];
                let t = &t[byte(t, p.col.saturating_sub(12))..];
                hits.push((l.voce(o, (S_NIENTE, 0), cut(t.trim_start(), 80), &format!("{}", p.row + 1), 2 | (Some(p) == qui) as u8), (p, k)));
            }
            if hits.is_empty() {
                let (t, f) = if k > 0 { ("Nessun risultato", "Prova con un'altra parola.") } else { ("Niente da cercare", "Quel che cerchi compare qui, un punto per riga.") };
                vuoto(o, &m, l.r, S_CERCA, t, f, "");
            }
        }
        self.chiudi_lato(o, l, hits);
    }

    /// La barra laterale in `col`, o sopra il foglio, se è aperta: ci si mettono le righe, poi `chiudi_lato`.
    pub fn apri_lato(&mut self, o: &mut Vec<u8>, col: [i32; 4]) -> Option<Lato> {
        self.voci.clear();
        let m = self.m;
        let col = match self.posti.sopra(&m) {
            Some((_, c)) => {
                self.posti.velo(o, &m);
                c
            }
            None if col[2] > 0 => col,
            None => return None,
        };
        Some(self.posti.barra(o, col, &m))
    }

    /// Le righe messe: dove si preme, dove va il cursore e quante lettere sceglie.
    pub fn chiudi_lato(&mut self, o: &mut Vec<u8>, l: Lato, mut hits: Vec<([i32; 4], (Pos, usize))>) {
        self.posti.fine(o, l, &mut hits);
        self.voci = hits;
    }

    /// Cerca (↑ ↓ Aa ×), sostituisci con (Sostituisci, Tutti ×), vai alla riga (Vai ×): in fondo come in
    /// Kate, o, con la casella nel titolo, una riga sola dal punto `top`. Ricorda dove sono campi e
    /// pulsanti per i clic.
    pub fn paint_bar(&mut self, o: &mut Vec<u8>, top: i32) {
        self.btns.clear();
        let (m, su) = (self.m, self.riga_h());
        let (y0, bh) = if su > 0 { (top, su) } else { (m.h - self.bar_h(), self.bar_h()) };
        self.barra = (y0, y0 + bh);
        if bh == 0 {
            return;
        }
        let (row, fs) = (if su > 0 { su } else { m.lh + 12 }, m.fs);
        rect(o, [0, y0, m.w, bh], 0, SIDEBAR);
        rect(o, [0, if su > 0 { y0 + bh - 1 } else { y0 }, m.w, 1], 0, SEP);
        let b = m.lh + if m.cells { 4 } else { 8 };
        let (mx, gap, sq) = if m.cells { (8, 4, b + 6) } else { (12, 8, b + 4) };
        // «Sostituisci» e «Tutti» quanto le parole; ↑ ↓ Aa e × quadrati.
        let (ws, wt) = (fs * 29 / 4, fs * 9 / 2);
        let destra = |f: usize| match f { 0 => 3 * (sq + gap), 1 => ws + wt + 2 * gap, _ => 0 } + sq;
        let lw = match self.bar == Bar::Find {
            c if m.cells => (if c { 7 } else { 17 }) * m.adv64 / 64,
            c => fs * if c { 4 } else { 8 },
        };
        let rows: &[(&str, usize)] = match self.bar {
            Bar::Line => &[("Vai alla riga", 2)],
            Bar::Find => &[("Cerca", 0)],
            _ if self.cerca => &[("Sostituisci con", 1)],
            _ => &[("Cerca", 0), ("Sostituisci con", 1)],
        };
        for (i, &(name, f)) in rows.iter().enumerate() {
            let y = y0 + (row - b) / 2 + i as i32 * row;
            // Sul telefono la parola va dentro il campo.
            let stretta = su > 0 && m.w - lw - gap - destra(f) - 2 * mx < fs * 9;
            if !stretta {
                label(o, mx, y + (b - fs * 5 / 4) / 2, 0, fs as u8, TEXT2, 0, name);
            }
            let fx = mx + if stretta { 0 } else { lw };
            let w = if f == 2 { fs * 8 } else { m.w - fx - gap - destra(f) - mx }.max(sq);
            self.field(o, f, [fx, y, w, b], name);
            let mut x = fx + w + gap;
            let mut add = |o: &mut Vec<u8>, w: i32, main: bool, s: &str, a: u8| {
                button(o, [x, y, w, b], main, s);
                self.btns.push(([x, y, w, b], a));
                x += w + gap;
            };
            match f {
                0 => {
                    add(o, sq, false, "↑", 1);
                    add(o, sq, false, "↓", 2);
                    add(o, sq, self.case, "Aa", 3);
                }
                1 => {
                    add(o, ws, false, "Sostituisci", 5);
                    add(o, wt, false, "Tutti", 6);
                }
                _ => add(o, fs * 5, true, "Vai", 7),
            }
            if i == 0 {
                let x = m.w - mx - sq;
                button(o, [x, y, sq, b], false, "×");
                self.btns.push(([x, y, sq, b], 4));
            }
        }
    }

    /// Campo `k` della barra: il testo che entra (la coda, se è lungo); in quello di ricerca
    /// anche «n/tot», rosso se non c'è niente.
    fn field(&mut self, o: &mut Vec<u8>, k: usize, r: [i32; 4], name: &str) {
        let (on, fs, cells) = (self.focus == Some(k), self.m.fs, self.m.cells);
        if self.cerca && !cells {
            campo(o, r, on, on && self.pick, &self.fields[k], name);
            return self.btns.push((r, 8 + k as u8));
        }
        if on && !cells {
            rect(o, [r[0] - 2, r[1] - 2, r[2] + 4, r[3] + 4], 6, ACCENT);
        }
        rect(o, r, 4, FIELD);
        let ty = r[1] + (r[3] - fs * 5 / 4) / 2;
        let mut fit = ((r[2] - 12) * 64 / self.m.adv64.max(1)).max(1) as usize;
        if k == 0 && !self.fields[0].is_empty() {
            let (i, n) = self.count();
            label(o, r[0], ty, r[2] - 8, fs as u8, if n == 0 { RED } else { TEXT3 }, 6, &format!("{i}/{n}"));
            fit = fit.saturating_sub(6).max(1);
        }
        let s = &self.fields[k];
        let s = &s[byte(s, chars(s).saturating_sub(fit))..];
        if on && self.pick {
            rect(o, [r[0] + 6, ty, chars(s) as i32 * self.m.adv64 / 64, fs * 5 / 4], 2, PICK);
        }
        line(o, r[0] + 6, ty, fs as u8, TEXT, 1, if on && !cells { chars(s) as u16 } else { u16::MAX }, s);
        if on && cells {
            let a = self.m.adv64 / 64;
            rect(o, [r[0] + 6 + chars(s) as i32 * a, r[1], a, r[3]], 0, ACCENT);
        }
        self.btns.push((r, 8 + k as u8));
    }

    /// Dichiarazione: chiede le misure (record 6), il ☰ (Modifica, Cerca, Visualizza,
    /// Strumenti), i verbi della zona libera (Annulla, Ripeti, Cerca) e la riga in fondo.
    pub fn declare(&mut self, o: &mut Vec<u8>) {
        o.clear();
        o.push(6);
        // Record 23: la parola scelta, per «Cerca nel Dizionario» del tasto destro.
        if let Some((a, b)) = self.sel().filter(|(a, b)| a.row == b.row && b.col - a.col <= 40) {
            o.push(23);
            put_str(o, &self.get(a, b));
        }
        let (sel, undo, redo) = (self.sel().is_none() as u8, self.undo.is_empty() as u8, self.redo.is_empty() as u8);
        menu(o, "Modifica");
        item(o, 1, undo, "Ctrl Z", "Annulla");
        item(o, 2, redo, "Ctrl Maiusc Z", "Ripeti");
        if self.numbers {
            item(o, 7, self.cambio_qui().is_none() as u8, "", "Riporta com'era");
        }
        o.push(3);
        item(o, 3, sel, "Ctrl X", "Taglia");
        item(o, 4, sel, "Ctrl C", "Copia");
        item(o, 5, (self.clip.is_empty() && !self.appunti_fuori) as u8, "Ctrl V", "Incolla");
        item(o, 6, 0, "Ctrl A", "Seleziona tutto");
        menu(o, "Righe");
        item(o, 37, 0, "Ctrl Maiusc ↑", "Sposta in su");
        item(o, 38, 0, "Ctrl Maiusc ↓", "Sposta in giù");
        item(o, 35, 0, "Ctrl Maiusc D", "Duplica");
        item(o, 36, 0, "Ctrl Maiusc K", "Elimina");
        item(o, 39, 0, "Ctrl J", "Unisci");
        item(o, 45, sel, "", "Ordina");
        o.push(3);
        item(o, 43, 0, "Ctrl U", "Maiuscolo");
        item(o, 44, 0, "Ctrl Maiusc U", "Minuscolo");
        menu(o, "Cerca");
        item(o, 10, 0, "Ctrl F", "Cerca…");
        item(o, 11, 0, "Ctrl R", "Sostituisci…");
        item(o, 12, 0, "F3", "Trova successivo");
        item(o, 13, 0, "Maiusc F3", "Trova precedente");
        item(o, 15, (self.case as u8) << 1, "", "Distingui maiuscole");
        item(o, 16, (self.intere as u8) << 1, "", "Solo parole intere");
        o.push(3);
        item(o, 14, 0, "Ctrl G", "Vai alla riga…");
        menu(o, "Visualizza");
        item(o, 20, (self.numbers as u8) << 1, "F11", "Numeri di riga");
        item(o, 21, (self.wrap as u8) << 1, "", "A capo automatico");
        o.push(3);
        item(o, 24, 0, "Ctrl +", "Ingrandisci");
        item(o, 25, 0, "Ctrl -", "Riduci");
        item(o, 26, 0, "Ctrl 0", "Misura normale");
        if self.ha_parti() {
            let (qui, tutto) = (self.parte_qui(), self.pieghe.is_empty());
            item(o, 22, qui.is_none() as u8, "Ctrl Maiusc P", if self.pieghe.iter().any(|p| Some(p.0) == qui) { "Riapri questa parte" } else { "Piega questa parte" });
            item(o, 23, 0, "", if tutto { "Piega tutto" } else { "Riapri tutto" });
        }
        o.push(3);
        self.posti.declare(o, &self.m);
        menu(o, "Strumenti");
        item(o, 30, self.lang.comment().is_none() as u8, "Ctrl D", "Commenta");
        o.push(3);
        item(o, CORREGGI, !self.rivede as u8, "Alt Invio", "Correggi");
        item(o, 32, (self.rivede as u8) << 1, "", "Segna gli sbagli");
        item(o, 31, (self.suggerisce as u8) << 1, "", "Suggerisci le parole");
        o.push(3);
        item(o, 33, (self.forma.crlf as u8) << 1, "", "Fine riga di Windows");
        item(o, 34, (self.forma.cod == crate::forma::Codifica::Utf8) as u8, "", "Salva in UTF-8");
        if self.js {
            menu(o, "Programma");
            item(o, ESEGUI, 0, "F5", "Esegui");
            o.push(3);
            item(o, 41, (self.soste.contains(&self.cur.row) as u8) << 1, "Ctrl B", "Punto di sosta");
            item(o, 42, self.soste.is_empty() as u8, "", "Togli i punti di sosta");
            programma(o, self.esegui, &self.soste);
            verb(o, ESEGUI, 0, 12 + S_VIA, "F5", "Esegui");
        }
        verb(o, 1, undo, 0, "Ctrl Z", "Annulla");
        verb(o, 2, redo, 1, "Ctrl Maiusc Z", "Ripeti");
        if !self.cerca {
            verb(o, 10, 0, 2, "Ctrl F", "Cerca");
        }
        self.declare_cerca(o);
        o.push(4);
        put_str(o, &self.status());
        if !self.sugg.is_empty() {
            let w = self.parola_a_meta().map_or(0, |p| chars(p) as i32 * self.m.adv64 / 64);
            suggeriti(o, [self.punto[0] - w, self.punto[1], w, self.m.lh], false);
            self.sugg.iter().for_each(|s| suggerito(o, P_NIENTE, "", s, ""));
        } else if let Some((r, n)) = &self.sbaglio {
            sbaglio(o, *r, n);
        }
    }

    /// Casella di Cerca del titolo (record 10): se ha i tasti, il testo che si cerca mentre si cerca
    /// e «2 di 7». Il sistema la disegna e lo dice col primo `SYS_CERCA`: da lì la barra in fondo
    /// tiene solo «Sostituisci con», sotto il titolo.
    pub fn declare_cerca(&self, o: &mut Vec<u8>) {
        let ((i, n), da) = (self.count(), o.len());
        cerca(o, self.focus == Some(0), if self.finding() { &self.fields[0] } else { "" }, i, n);
        // Finché si sostituisce la casella resta aperta, anche coi tasti all'altro campo.
        o[da + 1] |= ((self.bar == Bar::Replace) as u8) << 1;
    }
}
