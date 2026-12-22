//! Commenti a margine: la parola commentata resta solo evidenziata; toccandola una linea la sottolinea e arriva alla
//! nota accanto, un altro tocco e spariscono. A chi appartiene una lettera lo dice il suo segno (`RUN_N`): così
//! annulla, taglia e incolla portano i commenti con sé.
use super::*;
use haiku_testo::draw::*;

/// Una frase del commento: di chi, quando (minuti, come l'orologio della scrivania), che cosa.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Voce {
    pub chi: String,
    pub quando: u32,
    pub testo: String,
}

/// Il commento che si vede.
#[derive(Default)]
pub(crate) struct Aperta {
    /// Quale, da 1; 0 = si sta scrivendo il primo su `a..b`.
    n: usize,
    a: Pos,
    b: Pos,
    /// Quel che si scrive, e dove (`scrivi`).
    scrive: Option<(String, usize)>,
    /// Da 0 a 100: quanto è uscita la linea; `via`: sta rientrando.
    uscita: i32,
    via: bool,
    /// Dove cade la nota, e la linea sotto le parole (una per riga a video) coi suoi capi.
    foglio: [i32; 4],
    tratti: Vec<[i32; 3]>,
}

pub const COMMENTA: u16 = 56;
/// Rispondi, o Invia mentre si scrive.
const DICI: u16 = 57;
/// Risolvi, o Annulla mentre si scrive.
const TOGLI: u16 = 58;
/// Il fondo della nota: un tocco lì non è del documento.
const FOGLIO: u16 = 59;
/// Quanto è larga la nota, in corpi.
const LARGA: i32 = 15;
/// La pagina del lato.
pub(crate) const PAGINA: usize = 2;
pub(crate) const PAGINE_CARTA: &[(u8, &str)] = &[haiku_testo::PAGINE[0], haiku_testo::PAGINE[1], (S_FUMETTO, "Commenti")];

impl Carta {
    /// Il commento di una lettera (0: nessuno).
    fn nota_a(&self, p: Pos) -> usize {
        self.t.side.runs.get(p.row).and_then(|r| r.get(p.col)).map_or(0, |&k| nota(k))
    }

    /// I commenti nell'ordine del testo: quale e dove comincia.
    pub fn commenti(&self) -> Vec<(usize, Pos)> {
        let mut v: Vec<(usize, Pos)> = Vec::new();
        for (r, l) in self.t.side.runs.iter().enumerate() {
            for (c, k) in l.iter().enumerate().filter(|(_, &k)| k & RUN_N != 0) {
                if !v.iter().any(|x| x.0 == nota(*k)) {
                    v.push((nota(*k), at(r, c)));
                }
            }
        }
        v
    }

    /// Dalla prima all'ultima lettera del commento `n`.
    pub(crate) fn dove(&self, n: usize) -> Option<(Pos, Pos)> {
        let sua = |l: &Vec<Segno>, ultima: bool| if ultima { l.iter().rposition(|&k| nota(k) == n) } else { l.iter().position(|&k| nota(k) == n) };
        let r = &self.t.side.runs;
        let a = r.iter().enumerate().find_map(|(i, l)| Some(at(i, sua(l, false)?)))?;
        let b = r.iter().enumerate().rev().find_map(|(i, l)| Some(at(i, sua(l, true)? + 1)))?;
        Some((a, b))
    }

    fn apri_nota(&mut self, n: usize) {
        if self.dove(n).is_some() && !self.t.m.cells {
            self.lascia_nota();
            self.aperta = Some(Aperta { n, ..Default::default() });
        }
    }

    /// Commenta la scelta, la parola o la riga; se un commento c'è già lo apre per rispondere.
    pub(crate) fn commenta(&mut self) {
        let r = self.t.cur.row;
        let (a, b) = self.t.sel().or_else(|| self.word()).unwrap_or((at(r, 0), at(r, chars(&self.t.lines[r]))));
        if self.t.m.cells || self.t.get(a, b).trim().is_empty() {
            return;
        }
        self.lascia_nota();
        let gia = self.commenti().into_iter().map(|c| c.0).find(|&n| self.dove(n).is_some_and(|(c, d)| c < b && a < d));
        self.t.go(b, false);
        self.t.focus = None;
        self.aperta = Some(Aperta { n: gia.unwrap_or(0), a, b, scrive: Some((String::new(), 0)), ..Default::default() });
    }

    /// Quel che si è scritto diventa una frase del commento.
    fn manda_nota(&mut self) {
        let Some(q) = self.aperta.as_mut() else { return };
        let testo = q.scrive.take().map_or(String::new(), |s| String::from(s.0.trim()));
        if testo.is_empty() {
            q.via |= q.n == 0;
            return;
        }
        let v = Voce { chi: self.chi.clone(), quando: self.ora, testo };
        if q.n > 0 {
            self.t.side.note[q.n - 1].push(v);
            self.t.ver += 1;
            return;
        }
        let (a, b) = (q.a, q.b);
        let Some(n) = self.t.side.nuova_nota(v) else { return self.aperta = None };
        q.n = n;
        self.segna(a, b, |k| if k & RUN_N == 0 { k | (n as Segno) << 8 } else { k });
    }

    fn segna(&mut self, a: Pos, b: Pos, f: impl Fn(Segno) -> Segno) {
        let s = self.t.get(a, b);
        self.t.restyle(a, b, |p| p.runs.iter_mut().zip(s.chars()).filter(|(_, c)| *c != '\n').for_each(|(k, _)| *k = f(*k)));
    }

    /// Chiude la nota; quel che si stava scrivendo non si perde.
    pub(crate) fn lascia_nota(&mut self) {
        self.manda_nota();
        if let Some(q) = self.aperta.as_mut() {
            q.via = true;
        }
    }

    /// Un comando della nota; falso se non è suo.
    pub(crate) fn act_nota(&mut self, id: u16) -> bool {
        let Some(q) = self.aperta.as_mut() else { return false };
        match (id, q.scrive.is_some()) {
            (DICI, true) => self.manda_nota(),
            (DICI, false) => q.scrive = Some((String::new(), 0)),
            (TOGLI, true) => {
                q.scrive = None;
                q.via = q.n == 0;
            }
            // Risolto: le parole tornano come le altre, e Annulla lo rimette.
            (TOGLI, false) => {
                let n = q.n;
                q.via = true;
                if let Some((a, b)) = self.dove(n) {
                    self.segna(a, b, |k| if nota(k) == n { k & !RUN_N } else { k });
                }
            }
            (FOGLIO, _) => {}
            _ => return false,
        }
        true
    }

    /// Si sta scrivendo nella nota: i tasti sono suoi.
    pub(crate) fn scrive_nota(&self) -> bool {
        self.aperta.as_ref().is_some_and(|q| q.scrive.is_some() && !q.via)
    }

    /// Un tasto alla nota: vero se l'ha usato.
    pub(crate) fn tasto_nota(&mut self, k: u32) -> bool {
        let Some(q) = self.aperta.as_mut().filter(|q| !q.via) else { return false };
        let Some((s, p)) = q.scrive.as_mut() else {
            return k == 27 && {
                q.via = true;
                true
            };
        };
        match k {
            27 => return self.act_nota(TOGLI),
            13 => self.manda_nota(),
            _ if k & (K_CTRL | K_ALT) != 0 && k & K_SYS == 0 && k != K_PAROLA && k != K_TUTTO => return false,
            _ => _ = scrivi(s, p, if k == 13 | K_SHIFT { 13 } else { k }),
        }
        true
    }

    /// Un tocco sul testo in `p`: apre il commento che c'è lì, o chiude quello aperto. Sotto la riga non è più lei.
    pub(crate) fn tocca_nota(&mut self, x: i32, y: i32) {
        let p = self.hit(x, y);
        // `hit` torna la fessura più vicina: la lettera toccata può essere quella prima.
        let vi = self.lay[self.vis_of(p)];
        let c = if p.col > vi.a && self.text_x() + self.x_in(&vi, p.col) > x { p.col - 1 } else { p.col };
        let sulla = (0..vi.h).contains(&(y - self.view()[1] - vi.y + self.scroll)) && x < self.text_x() + self.x_in(&vi, vi.b);
        let n = if sulla { self.nota_a(at(p.row, c)) } else { 0 };
        match self.aperta.as_ref().filter(|q| !q.via).map(|q| q.n) {
            Some(q) if q == n || n == 0 => self.lascia_nota(),
            _ if n > 0 => self.apri_nota(n),
            _ => {}
        }
    }

    /// Avanza la linea di `ms` (tutta in `durata`, 0 = subito); vero se c'è da ridisegnare.
    pub fn anima(&mut self, ms: u32, durata: u32) -> bool {
        let Some(q) = self.aperta.as_mut() else { return false };
        let d = if durata == 0 { 100 } else { (ms * 100 / durata).clamp(1, 100) as i32 };
        let prima = q.uscita;
        q.uscita = (q.uscita + if q.via { -d } else { d }).clamp(0, 100);
        let dopo = q.uscita;
        if q.via && dopo == 0 {
            self.aperta = None;
            return true;
        }
        dopo != prima
    }

    /// Quanto la pagina si sposta a sinistra per la nota: `lato` è il vuoto che ha accanto.
    pub(crate) fn fa_posto(&self, lato: i32) -> i32 {
        let serve = (self.t.m.fs * LARGA + 22 - lato).clamp(0, (lato - 8).max(0));
        self.aperta.as_ref().filter(|_| self.paged()).map_or(0, |q| serve * q.uscita / 100)
    }

    /// La nota sta sotto il punto (x, y): lì il puntatore è la freccia.
    pub fn sulla_nota(&self, x: i32, y: i32) -> bool {
        self.aperta.as_ref().is_some_and(|q| q.uscita == 100 && (0..q.foglio[2]).contains(&(x - q.foglio[0])) && (0..q.foglio[3]).contains(&(y - q.foglio[1])))
    }

    /// Le parole commentate di una riga a video, sotto le lettere; di quella aperta ricorda dove passa la linea.
    pub(crate) fn evidenzia(&mut self, o: &mut Vec<u8>, vi: &Vis, tx: i32, y: i32) {
        let (th, runs) = (vi.size * 5 / 4, &self.t.side.runs[vi.row]);
        let nuova = |c: usize| self.aperta.as_ref().is_some_and(|q| q.n == 0 && (q.a..q.b).contains(&at(vi.row, c)));
        let di = |c: usize| if nuova(c) { usize::MAX } else { runs.get(c).map_or(0, |&k| nota(k)) };
        let (mut c, mut tratti) = (vi.a, Vec::new());
        while c < vi.b {
            let (da, n) = (c, di(c));
            while c < vi.b && di(c) == n {
                c += 1;
            }
            if n > 0 {
                let (x0, x1) = (tx + self.x_in(vi, da), tx + self.x_in(vi, c));
                let r = [x0, y + (vi.h - th) / 2 - 1, x1 - x0, th + 2];
                rect(o, r, 3, EVIDENZA);
                if n == usize::MAX || self.aperta.as_ref().is_some_and(|q| q.n == n) {
                    tratti.push([x0, x1, r[1] + r[3]]);
                }
            }
        }
        if let Some(q) = self.aperta.as_mut() {
            q.tratti.extend(tratti);
        }
    }

    pub(crate) fn prima_delle_note(&mut self) {
        if let Some(q) = self.aperta.as_mut() {
            q.tratti.clear();
            q.foglio = [0; 4];
        }
        // Annullato il commento, o cancellate le sue parole.
        if self.aperta.as_ref().is_some_and(|q| q.n > 0 && !q.via && self.dove(q.n).is_none()) {
            self.aperta = None;
        }
    }

    /// La linea e la nota: accanto alla pagina, o sotto la parola se accanto non c'è posto.
    pub(crate) fn paint_nota(&mut self, o: &mut Vec<u8>, v: [i32; 4]) {
        let (m, pw) = (self.t.m, self.page().0);
        let Some(q) = self.aperta.as_ref() else { return };
        let Some(&[x0, x1, ly]) = q.tratti.first() else { return };
        let (fs, sm) = (m.fs, m.fs * 11 / 13);
        let (riga, d, pad) = (fs * 18 / 13, fs * 24 / 13, 12);
        let w = (fs * LARGA).min(v[2] - 16);
        let dentro = w - 2 * pad;
        // Accanto alla pagina se ci sta, se no in fondo al foglio finché non copre la parola.
        let bordo = self.page_x() + pw + 14;
        let x = if self.paged() { bordo } else { i32::MAX / 2 }.min(v[0] + v[2] - w - 8);
        let fianco = x > q.tratti.iter().map(|t| t[1]).max().unwrap_or(x1) + 8;
        let x = if fianco { x } else { x0.min(v[0] + v[2] - w - 8).max(v[0] + 8) };
        // Le frasi e quel che si scrive, a righe.
        let voci: &[Voce] = q.n.checked_sub(1).and_then(|i| self.t.side.note.get(i)).map_or(&[], |n| n);
        let righe: Vec<Vec<&str>> = voci.iter().map(|v| m.a_capo(&v.testo, dentro, fs)).collect();
        let campo = q.scrive.as_ref().map(|s| (m.a_capo(&s.0, dentro - 2 * NUDO[0] - 2, fs).len() as i32).clamp(1, 6) * (fs * 3 / 2) + 2 * NUDO[1]);
        // In un foglio basso restano le ultime frasi.
        let piede = fs * 2;
        let sotto = campo.map_or(0, |c| c + if q.n == 0 { d + 6 } else { 0 }) + piede + 4;
        let alta = |da: usize| pad + sotto + righe[da..].iter().map(|r| d + 6 + r.len() as i32 * riga + 10).sum::<i32>();
        let da = (0..voci.len()).find(|&i| alta(i) <= v[3] - 16).unwrap_or(voci.len().saturating_sub(1));
        let h = alta(da);
        let y = if fianco { ly - pad - d / 2 } else { ly + 8 }.min(v[1] + v[3] - h - 8).max(v[1] + 8);
        // La linea: sotto le parole, e dalla prima riga fino alla nota.
        for (i, t) in q.tratti.iter().enumerate() {
            let fine = if fianco && i == 0 { x } else { t[1] };
            rect(o, [t[0], t[2], (fine - t[0]) * q.uscita / 100, 2], 0, QUI);
        }
        if q.uscita < 100 {
            return;
        }
        let scrive = q.scrive.clone();
        let nuova = q.n == 0;
        rect(o, [x - 1, y - 1, w + 2, h + 2], 13, SEP);
        rect(o, [x, y, w, h], 12, WINDOW);
        let mut btns = alloc::vec![([x, y, w, h], FOGLIO)];
        let testa = |o: &mut Vec<u8>, y: i32, chi: &str, quando: &str| {
            ritratto(o, x + pad, y, d, chi, S_NIENTE);
            let l = m.largo(quando, sm) + 4;
            label(o, x + pad + d + 8, y + (d - fs * 5 / 4) / 2, dentro - d - 8 - l, fs as u8, TEXT, 1 | 4 | 8, chi);
            label(o, x + pad, y + (d - sm * 5 / 4) / 2, dentro, sm as u8, TEXT3, 2 | 4, quando);
        };
        let mut yy = y + pad;
        for (v, righe) in voci.iter().zip(&righe).skip(da) {
            testa(o, yy, &v.chi, &(self.quando)(v.quando, self.ora));
            yy += d + 6;
            for r in righe {
                label(o, x + pad, yy, 0, fs as u8, TEXT, 4, cut(r, 240));
                yy += riga;
            }
            yy += 10;
        }
        if let (Some(c), Some((s, _))) = (campo, &scrive) {
            if nuova {
                testa(o, yy, &self.chi, "");
                yy += d + 6;
            }
            let r = [x + pad, yy, dentro, c];
            rect(o, r, 8, 37);
            riquadro_con(o, r, 1 | T_NUDO | T_MANDA, s, if nuova { "Scrivi un commento" } else { "Rispondi" });
            yy += c;
        }
        let (uno, due) = if scrive.is_some() { ("Invia", "Annulla") } else { ("Rispondi", "Risolvi") };
        let spento = scrive.as_ref().is_some_and(|s| s.0.trim().is_empty());
        let mut bx = x + pad;
        for (id, s, c) in [(DICI, uno, if spento { TEXT3 } else { ACCENT }), (TOGLI, due, if scrive.is_some() { TEXT2 } else { ACCENT })] {
            let l = m.largo(s, sm + 1) + 4;
            label(o, bx, yy + (piede - sm * 5 / 4) / 2 + 2, 0, sm as u8 + 1, c, 0, s);
            if !(id == DICI && spento) {
                btns.push(([bx - 6, yy, l + 12, piede + 4], id));
            }
            bx += l + 14;
        }
        self.btns.append(&mut btns);
        if let Some(q) = self.aperta.as_mut() {
            q.foglio = [x, y, w, h];
        }
    }

    /// La pagina dei commenti nella barra laterale.
    pub(crate) fn paint_commenti(&mut self, o: &mut Vec<u8>, col: [i32; 4]) {
        let Some(mut l) = self.t.apri_lato(o, col) else { return };
        let (m, mut hits) = (self.t.m, Vec::new());
        for (n, p) in self.commenti() {
            let v = &self.t.side.note[n - 1];
            let (Some(a), h) = (v.first(), m.anteprima(true)) else { continue };
            let r = [l.r[0] + 6, l.y, l.r[2] - 12, h];
            let parole = self.dove(n).map_or(String::new(), |(a, b)| self.t.get(a, b).replace('\n', " "));
            let qui = self.aperta.as_ref().is_some_and(|q| q.n == n && !q.via);
            anteprima(o, r, &Anteprima { chi: &a.chi, quando: &(self.quando)(a.quando, self.ora), oggetto: &parole, assaggio: &a.testo, st: qui as u8 | R_RITRATTO, ..Default::default() });
            hits.push((r, (p, 0)));
            l.y += h + 2;
        }
        if hits.is_empty() {
            vuoto(o, &m, l.r, S_FUMETTO, "Nessun commento", "Scegli una parola e premi Ctrl Alt M.", "");
        }
        self.t.chiudi_lato(o, l, hits);
    }

    /// Dopo un tocco nella barra laterale: se è la pagina dei commenti, apre quello dove si è andati.
    pub(crate) fn dal_lato(&mut self) {
        if self.t.posti.pagina == PAGINA {
            self.apri_nota(self.nota_a(self.t.cur));
        }
    }
}
