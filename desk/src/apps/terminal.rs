//! Terminale come Konsole (KDE): i comandi stanno in `sh.rs`; qui cronologia con le frecce e
//! completamento con Tab. Un programma Linux in corso (`Sh::wait`) disegna nella vista al posto del prompt e
//! riceve i tasti; un'app Linux installata è una finestra di queste, col suo programma dentro. Come Konsole: schede (Ctrl+Maiusc+T, fogli del fascicolo, Ctrl+PagSu
//! e PagGiù), vista divisa (Ctrl+( e Ctrl+)), scelta col mouse e appunti del sistema (Ctrl+Maiusc+C
//! e V), Cerca (Ctrl+Maiusc+F, F3), testo più grande (Ctrl + e −), Maiusc+PagSu e PagGiù per
//! scorrere, rotella (con Ctrl ingrandisce; nei programmi a schermo intero scorre loro), mouse ai
//! programmi che lo chiedono (Maiusc per scegliere comunque), Ctrl+clic apre indirizzi e file, un file
//! trascinato scrive il suo nome, Ctrl+R cerca fra i comandi dati. Colori del tema: carta di giorno, inchiostro di notte.
use crate::app::*;
use super::sh::{Sh, Shown};
use crate::officina::{Officina, Stato};
use crate::fs::{Fs, Id};
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui::TextField;
use crate::vt::{self, Run as Tratto};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

/// Colori delle righe, presi dal tema.
const TEXT: u8 = 0;
const DIR: u8 = 1;
const OK: u8 = 2;
const ERR: u8 = 3;
const DIM: u8 = 4;

fn tint(th: &Theme, t: u8) -> Color {
    match t {
        DIR if th.dark => rgb(0x6CB6FF),
        DIR => rgb(0x2B5FB0),
        OK => th.green,
        ERR => th.red,
        DIM => th.text3,
        _ => th.text,
    }
}

/// Testo sulla griglia da (x, y), celle larghe `cw`/64: il grassetto e i segni non ASCII hanno un altro
/// passo, quindi vanno una cella alla volta, se no le colonne scivolano.
#[allow(clippy::too_many_arguments)]
fn griglia(p: &mut Painter, x: i32, y: i32, size: i32, cw: i32, s: &str, c: Color, w: Weight) {
    if w == Weight::Regular && s.is_ascii() {
        p.text_ex(x, y, size, s, c, Face::Mono, w);
        return;
    }
    for (i, ch) in s.chars().enumerate().filter(|c| c.1 != ' ' && c.1 != vt::SEGUE) {
        p.text_ex(x + i as i32 * cw / 64, y, size, ch.encode_utf8(&mut [0; 4]), c, Face::Mono, w);
    }
}

/// Aggiunge ai promemoria una riga `testa`, tenendo le ultime `max` con quella testa.
fn ricorda(memo: &mut String, testa: &str, s: &str, max: usize) {
    let troppe = (memo.lines().filter(|l| l.starts_with(testa)).count() + 1).saturating_sub(max);
    let mut tolte = 0;
    let resto: String = memo
        .lines()
        .filter(|l| !(l.starts_with(testa) && tolte < troppe && { tolte += 1; true }))
        .flat_map(|l| [l, "\n"])
        .collect();
    *memo = resto + testa + s + "\n";
}

/// `t` contiene `n` (minuscolo), senza badare alle maiuscole.
fn has(t: &str, n: &str) -> bool {
    !n.is_empty() && testo(t).to_ascii_lowercase().contains(n)
}

/// La riga senza le seconde celle dei caratteri larghi: per copiare, salvare e cercare.
fn testo(t: &str) -> String {
    t.replace(vt::SEGUE, "")
}

fn wrapped(r: &[Tratto]) -> bool {
    r.last().is_some_and(|r| r.1.how & vt::WRAP != 0)
}

/// Riga e colonna in caratteri; la riga `lines.len()` è quella del prompt.
type Pos = (usize, usize);

/// Una sessione della shell, una per vista: cartella, righe, riga in scrittura, cronologia.
pub struct Shell {
    pub sh: Sh,
    /// Testo, tinta e, se l'ha scritta un programma Linux coi suoi colori, i tratti.
    pub lines: Vec<(String, u8, Vec<Tratto>)>,
    pub input: TextField,
    hpos: usize,
    /// La parola di Ctrl+R.
    seek: String,
    /// Righe scorse all'indietro dal fondo.
    scroll: i32,
    /// Dall'ultimo disegno: riquadro del testo, righe a schermo (riga, prima colonna; le lunghe
    /// vanno a capo), righe e colonne che ci stanno.
    pub area: Rect,
    pub vis: Vec<(usize, usize)>,
    rows: usize,
    cols: usize,
    /// Righe a schermo di tutta la storia, dall'ultimo disegno.
    total: usize,
}

pub struct Terminal {
    pub views: Vec<Shell>,
    /// Vista col fuoco; divisa a sinistra e destra (vero) o in alto e in basso.
    pub at: usize,
    side: bool,
    /// Punti in più o in meno del testo (Ctrl + e Ctrl −).
    pub zoom: i32,
    /// Larghezza di 64 caratteri (un carattere in 64esimi di punto) e altezza di riga.
    pub cell: (i32, i32),
    /// Scelta col mouse: vista, inizio, fine.
    sel: Option<(usize, Pos, Pos)>,
    dragging: bool,
    /// Si trascina la barra di scorrimento.
    bar: bool,
    /// Il tasto è giù in un programma che vuole il mouse.
    held: bool,
    /// Cronologia e testo grande sono già stati ripresi.
    recalled: bool,
    /// File lasciati sulla finestra.
    given: Vec<Id>,
    /// Appunti di più righe già segnalati: incollarli di nuovo li esegue.
    warned: String,
    /// Barra di Cerca: parola e riga trovata.
    pub find: Option<(TextField, Option<usize>)>,
    /// Pannello di File (F4): niente schede né finestre nuove.
    panel: bool,
    /// Finestra di un'app Linux installata: numero, file da aprire, e se è già partita.
    app: Option<(u8, Vec<Id>, bool)>,
}

impl Shell {
    fn new(cwd: Id) -> Shell {
        Shell { sh: Sh::new(cwd), lines: Vec::new(), input: TextField::default(), hpos: 0, seek: String::new(), scroll: 0, area: Rect::default(), vis: Vec::new(), rows: 1, cols: 80, total: 0 }
    }

    fn out(&mut self, s: &str, c: u8) {
        for l in s.split('\n') {
            // Anche qui i caratteri larghi prendono due celle.
            let l = l.chars().flat_map(|c| [Some(c), vt::largo(c).then_some(vt::SEGUE)]).flatten().collect();
            self.push((l, c, Vec::new()));
        }
        self.scroll = 0;
    }

    fn push(&mut self, l: (String, u8, Vec<Tratto>)) {
        // Chi sta leggendo indietro resta dov'è.
        if self.scroll > 0 {
            self.scroll += l.0.chars().count().max(1).div_ceil(self.cols) as i32;
        }
        // Una riga che il programma ha mandato a capo da solo resta una: si copia intera e si rimpagina.
        match self.lines.last_mut().filter(|p| wrapped(&p.2) && p.0.len() < 8000) {
            Some(p) => {
                let n = p.0.chars().count();
                p.2.iter_mut().for_each(|r| r.1.how &= !vt::WRAP);
                p.0.push_str(&l.0);
                match l.2.is_empty() {
                    true => p.2.push((p.0.chars().count(), Default::default())),
                    false => p.2.extend(l.2.into_iter().map(|r| (r.0 + n, r.1))),
                }
            }
            None => self.lines.push(l),
        }
        if self.lines.len() > 2000 {
            self.lines.drain(..500);
        }
    }

    /// Lo schermo del programma Linux in corso.
    fn vt(&self) -> Option<&vt::Vt> {
        self.sh.wait.as_ref()?.run.vt.as_ref()
    }

    /// Righe dopo `lines`: quelle del programma in corso, o il prompt.
    fn tail(&self) -> usize {
        match (self.vt(), &self.sh.wait) {
            _ if self.sh.officina.is_some() || self.sh.radio.is_some() || self.sh.ia.is_some() => 1,
            (Some(v), _) => if v.alone() { v.rows } else { v.used },
            // Scrive in un file: la vista aspetta e basta.
            (None, Some(_)) => 0,
            _ => 1,
        }
    }

    /// Quello che un comando ha scritto.
    fn show(&mut self, v: Shown, ls: bool) {
        for (s, err) in v {
            for l in s.trim_end_matches('\n').split('\n') {
                // Le cartelle di `ls` finiscono con la barra.
                self.out(&l.replace('\t', "    "), if err { ERR } else if ls && l.ends_with('/') { DIR } else { TEXT });
            }
        }
        if core::mem::take(&mut self.sh.wipe) {
            self.lines.clear();
        }
    }

    /// Un turno all'officina che prepara un'app. Vero se è cambiato qualcosa.
    fn prepara(&mut self, cx: &mut Ctx) -> bool {
        let Some(o) = &mut self.sh.officina else { return false };
        let chiedeva = o.stato == Stato::Chiede;
        let new = o.step(cx.fs, 10_000_000, cx.now_min);
        let tr = crate::lang::tr;
        match o.stato.clone() {
            Stato::Chiede if !chiedeva => {
                let Some(s) = o.b.scheda.clone() else { return new };
                self.out(&s.to_string(), OK);
                self.out(&s.cosa, DIM);
                if !s.fare.is_empty() {
                    self.out(&format!("{}. {}", s.fare(), tr(crate::officina::ATTREZZI)), DIM);
                }
                if !s.da.is_empty() {
                    self.out(&format!("{}: {}", s.da, tr("Installalo solo se conosci chi lo scrive")), ERR);
                }
            }
            Stato::Fatta(n) => {
                let a = crate::pacchetti::app(n);
                let cmd: Vec<String> = a.iter().flat_map(|a| a.commands.iter().take(4).map(|c| crate::pacchetti::nome_comando(c).into())).collect();
                self.out(&format!("{} {}. {} {}", crate::pacchetti::nome(n), tr("è in Applicazioni"), tr("Qui si avvia con:"), cmd.join(", ")), OK);
                if let Err(e) = self.sh.prossima(cx) {
                    self.out(&e, ERR);
                }
            }
            Stato::Errore(e) => {
                let righe = core::mem::take(&mut o.b.registro);
                righe.iter().skip(righe.len().saturating_sub(12)).for_each(|r| self.out(r, DIM));
                self.out(tr(&e), ERR);
                self.smetti();
            }
            _ => {}
        }
        new
    }

    /// Lascia perdere l'installazione in corso e quelle in fila.
    fn smetti(&mut self) {
        (self.sh.officina, self.sh.in_fila) = (None, Vec::new());
    }

    /// Un turno al programma in corso. Vero se è cambiato qualcosa.
    fn step(&mut self, cx: &mut Ctx) -> bool {
        if self.sh.officina.is_some() {
            return self.prepara(cx);
        }
        if self.sh.ia.is_some() {
            return self.rispondi();
        }
        if self.sh.radio.is_some() {
            // Anche il numero da scrivere per abbinare una tastiera è una novità.
            let testo = |s: &Sh| s.radio.as_ref().map(|r| r.testo.clone());
            let prima = testo(&self.sh);
            let v = self.sh.radio_tick(cx);
            let new = v.is_some() || testo(&self.sh) != prima;
            self.show(v.unwrap_or_default(), false);
            return new;
        }
        let Some(w) = &mut self.sh.wait else { return false };
        // Più di mezzo fotogramma: compilare va svelto e la scrivania risponde ancora.
        let new = w.run.step(cx.fs, 10_000_000);
        w.pieno |= w.run.vt.as_ref().is_some_and(|v| v.alone());
        let mut v = w.run.vt.as_mut().map(|v| core::mem::take(&mut v.gone)).unwrap_or_default();
        let done = w.run.code().is_some();
        if done {
            v.extend(w.run.vt.take().map(vt::Vt::end).unwrap_or_default());
        }
        let ask = (w.run.asks_net() && !core::mem::replace(&mut w.told, true)).then(|| w.run.domanda());
        v.into_iter().for_each(|(t, r)| self.push((t, TEXT, r)));
        if let Some(d) = ask {
            self.out(&d, OK);
            self.out(crate::lang::tr("Si cambia quando vuoi in Impostazioni, Permessi."), DIM);
        }
        if done {
            let v = self.sh.resume(cx);
            self.show(v, false);
        }
        new
    }

    /// Un passo della risposta dell'IA, che si allunga riga per riga.
    fn rispondi(&mut self) -> bool {
        use crate::ia::Passo;
        if let (Some(d), Some((stato, _))) = (&mut self.sh.detta, &mut self.sh.ia) {
            let esito = d.passo().and_then(|fine| {
                if !fine {
                    return Ok(false);
                }
                if !d.sentito() {
                    return Err("Non ho sentito niente");
                }
                crate::ia::ascolta(&d.suono, crate::ia::HZ as u32).map(|()| true)
            });
            *stato = crate::lang::tr("Ti ascolto… finisco quando fai una pausa").into();
            match esito {
                Ok(false) => {}
                Ok(true) => {
                    self.sh.detta = None;
                    *stato = "…".into();
                }
                Err(e) => {
                    (self.sh.detta, self.sh.ia) = (None, None);
                    self.out(crate::lang::tr(e), ERR);
                }
            }
            return true;
        }
        let mut s = String::new();
        let esito = crate::ia::passo(&mut s);
        let Some((stato, iniziata)) = &mut self.sh.ia else { return false };
        if !s.is_empty() {
            let mut nuova = !core::mem::replace(iniziata, true);
            for pezzo in s.split('\n') {
                if core::mem::replace(&mut nuova, true) {
                    self.lines.push((String::new(), TEXT, Vec::new()));
                }
                if let Some(l) = self.lines.last_mut() {
                    l.0.extend(pezzo.chars().flat_map(|c| [Some(c), vt::largo(c).then_some(vt::SEGUE)]).flatten());
                }
            }
        }
        match esito {
            Passo::Carica(p) => *stato = format!("Apro il modello… {p}%"),
            Passo::Scrive => *stato = "…".into(),
            Passo::Finito => self.sh.ia = None,
            Passo::Errore(e) => {
                self.sh.ia = None;
                self.out(crate::lang::tr(e), ERR);
            }
        }
        true
    }

    fn prompt(&self, fs: &Fs) -> String {
        let p = fs.path(self.sh.cwd);
        let home = fs.path(fs.home);
        let p = if p.starts_with(&home) { format!("~{}", &p[home.len()..]) } else { p };
        format!("{}@haiku {} %", fs.node(fs.home).name, p)
    }

    /// La riga `i` come si vede, prompt compreso.
    fn line(&self, fs: &Fs, i: usize) -> String {
        match self.lines.get(i) {
            Some(l) => l.0.clone(),
            None if self.sh.officina.is_some() => self.sh.officina.as_ref().map_or(String::new(), |o| match o.stato {
                Stato::Chiede => crate::lang::tr("La installo? s = sì, n = no").into(),
                _ => format!("{} · {}%", o.b.testo, o.b.percento),
            }),
            None if self.sh.ia.is_some() => self.sh.ia.as_ref().map_or(String::new(), |i| i.0.clone()),
            None if self.sh.radio.is_some() => self.sh.radio.as_ref().map_or(String::new(), |r| r.testo.clone()),
            None if self.sh.wait.is_some() => self.vt().map_or(String::new(), |v| v.row(i - self.lines.len()).0),
            None => format!("{} {}", self.prompt(fs), self.input.text),
        }
    }

    /// Porta la riga `i` a metà della vista.
    fn reveal(&mut self, i: usize) {
        let below: usize = self.lines[i..].iter().map(|l| l.0.chars().count().max(1).div_ceil(self.cols)).sum();
        self.scroll = (below as i32 + 1 - self.rows as i32 / 2).max(0);
    }

    fn run(&mut self, cx: &mut Ctx, line: &str) {
        let pr = self.prompt(cx.fs);
        self.out(&format!("{} {}", pr, line), TEXT);
        if line.trim().is_empty() {
            return;
        }
        self.sh.hist.push(line.trim().to_string());
        self.hpos = self.sh.hist.len();
        // Come in bash, una riga che comincia con uno spazio non si ricorda.
        if !line.starts_with(' ') {
            ricorda(cx.memo, "term h ", line.trim(), 200);
        }
        let ls = line.trim_start().starts_with('l');
        let v = self.sh.line(cx, line);
        self.show(v, ls);
        self.step(cx);
    }

    fn complete(&mut self, fs: &Fs) {
        match self.sh.complete(fs, &self.input.text) {
            Ok(s) => self.input.set(&s),
            Err(m) => self.out(&m.join("   "), DIM),
        }
    }
}

impl Terminal {
    pub fn new(fs: &Fs) -> Terminal {
        let mut s = Shell::new(fs.home);
        s.out("HaikuOS — terminale. Scrivi 'help' per i comandi.", DIM);
        Terminal { views: vec![s], at: 0, side: true, zoom: 0, cell: (512, 16), sel: None, dragging: false, find: None, bar: false, held: false, warned: String::new(), recalled: false, given: Vec::new(), panel: false, app: None }
    }

    /// La finestra dell'app Linux installata `n`, coi file `dati`.
    pub fn app(fs: &Fs, n: u8, dati: Vec<Id>) -> Terminal {
        let mut t = Terminal::new(fs);
        t.views[0].lines.clear();
        t.views[0].sh.size = (0, 0);
        t.app = Some((n, dati, false));
        t
    }

    /// Il pannello di File (F4), come quello di Dolphin, aperto nella cartella `dir`.
    pub fn panel(fs: &Fs, dir: Id) -> Terminal {
        let mut t = Terminal::new(fs);
        (t.views[0].sh.cwd, t.panel) = (dir, true);
        t
    }

    /// Riprende dai promemoria della persona (righe `term`) i comandi dati e la grandezza del testo.
    fn recall(&mut self, cx: &Ctx) {
        if core::mem::replace(&mut self.recalled, true) {
            return;
        }
        for l in cx.memo.lines() {
            if let Some(c) = l.strip_prefix("term h ") {
                self.views.iter_mut().for_each(|v| v.sh.hist.push(c.into()));
            } else if let Some(z) = l.strip_prefix("term z ") {
                self.zoom = z.parse().unwrap_or(0).clamp(-6, 16);
            }
        }
        self.views.iter_mut().for_each(|v| v.hpos = v.sh.hist.len());
    }

    /// La vista col fuoco va nella cartella `d` (il pannello segue File).
    pub fn cd(&mut self, d: Id) {
        self.views[self.at].sh.cwd = d;
    }

    /// Scrive ed esegue una riga nella vista col fuoco (anche per i test).
    pub fn run(&mut self, cx: &mut Ctx, line: &str) {
        self.recall(cx);
        self.views[self.at].run(cx, line);
    }

    /// Vista divisa come Konsole: una seconda sessione nella stessa cartella (al massimo due).
    fn split(&mut self, side: bool) {
        if self.views.len() == 1 {
            let mut s = Shell::new(self.views[0].sh.cwd);
            s.sh.hist.clone_from(&self.views[0].sh.hist);
            s.hpos = s.sh.hist.len();
            self.views.push(s);
        }
        (self.side, self.at) = (side, self.views.len() - 1);
    }

    /// Testo scelto: righe intere in mezzo, colonne alle estremità; se no quel che è scelto nella riga che si scrive.
    fn chosen(&self, fs: &Fs) -> Option<String> {
        let Some((k, a, b)) = self.sel else { return self.views[self.at].input.scelto() };
        let (a, b) = (a.min(b), a.max(b));
        let mut out = String::new();
        for i in a.0..=b.0 {
            let l = self.views[k].line(fs, i);
            let x0 = if i == a.0 { a.1 } else { 0 };
            let x1 = if i == b.0 { b.1 } else { usize::MAX };
            out.extend(l.chars().skip(x0).take(x1.saturating_sub(x0)));
            let v = &self.views[k];
            let unita = i >= v.lines.len() && v.vt().is_some_and(|t| wrapped(&t.row(i - v.lines.len()).1));
            if i < b.0 && !unita {
                out.push('\n');
            }
        }
        Some(testo(&out))
    }

    fn pos(&self, k: usize, x: i32, y: i32) -> Pos {
        let (v, (cw, lh)) = (&self.views[k], self.cell);
        let row = ((y - v.area.y).max(0) / lh.max(1)) as usize;
        let (i, c0) = v.vis.get(row).or(v.vis.last()).copied().unwrap_or_default();
        (i, c0 + (((x - v.area.x) * 64 + cw / 2).max(0) / cw.max(1)) as usize)
    }

    /// La barra di scorrimento portata all'altezza `y`.
    fn slide(&mut self, y: i32) {
        let v = &mut self.views[self.at];
        let su = v.total.saturating_sub(v.rows) as i32;
        v.scroll = su - (su * (y - v.area.y).clamp(0, v.area.h) + v.area.h / 2) / v.area.h.max(1);
    }

    /// Il mouse al programma in corso, se lo vuole: falso se resta al Terminale.
    fn mouse(&mut self, b: u8, x: i32, y: i32, press: bool) -> bool {
        let k = self.at;
        let (l, _) = self.pos(k, x, y);
        let (cw, lh) = self.cell;
        let v = &mut self.views[k];
        let (old, a) = (v.lines.len(), v.area);
        let Some(w) = &mut v.sh.wait else { return false };
        let Some(t) = &w.run.vt else { return false };
        let col = ((x - a.x).max(0) * 64 / cw.max(1)) as usize;
        let row = if t.alone() { ((y - a.y).max(0) / lh.max(1)) as usize } else { l.saturating_sub(old) };
        let bytes = match t.click(b, col, row, press) {
            Some(s) => s,
            // Schermo intero senza mouse (`less`, `man`): la rotella vale come le frecce.
            None if t.alone() && b >= 64 => {
                let k = if b == 64 { Key::Up } else { Key::Down };
                t.key(k, Mods::NONE).unwrap_or_default().repeat(3)
            }
            None => return false,
        };
        w.run.type_in(&bytes);
        true
    }

    /// Ctrl+clic: l'indirizzo va al Browser, un file o una cartella si aprono.
    fn follow(&self, cx: &mut Ctx, x: i32, y: i32) {
        let v = &self.views[self.at];
        let (l, c) = self.pos(self.at, x, y);
        let t: Vec<char> = v.line(cx.fs, l).chars().collect();
        let stop = |c: &char| c.is_whitespace() || "\"'<>()[]{}|".contains(*c);
        if t.get(c).is_none_or(stop) {
            return;
        }
        let a = t[..c].iter().rposition(stop).map_or(0, |i| i + 1);
        let w: String = t[a..].iter().take_while(|c| !stop(c)).collect();
        let w = w.trim_end_matches(['.', ',', ':', ';']);
        if w.starts_with("http://") || w.starts_with("https://") {
            cx.reqs.push(Req::To(AppKind::Browser, w.into()));
        } else if let Some(f) = v.sh.file_at(cx.fs, w) {
            cx.reqs.push(Req::Open(f));
        }
    }

    /// Quello che c'è nella vista, in un file di testo fra i Documenti (Ctrl+Maiusc+S come Konsole).
    fn save(&mut self, cx: &mut Ctx) {
        let v = &mut self.views[self.at];
        let mut s: String = v.lines.iter().flat_map(|l| [l.0.as_str(), "\n"]).collect();
        if let Some(t) = v.vt() {
            (0..t.used).for_each(|y| s += &(t.row(y).0 + "\n"));
        }
        s = testo(&s);
        let name = cx.fs.free_name(cx.fs.docs, "Terminale.txt");
        let n = s.len() as u64;
        cx.fs.add(cx.fs.docs, &name, crate::fs::Kind::Text(s), n, cx.now_min);
        v.out(&format!("{} {name}", crate::lang::say("Salvato nei Documenti:", "Saved in Documents:")), DIM);
    }

    /// Cerca verso le righe vecchie (`back`) o verso le nuove, a partire da quella trovata.
    fn find_step(&mut self, back: bool) {
        let Some((f, hit)) = &mut self.find else { return };
        let (n, v) = (f.text.to_ascii_lowercase(), &mut self.views[self.at]);
        let from = hit.unwrap_or(v.lines.len());
        let i = if back { (0..from).rev().find(|&i| has(&v.lines[i].0, &n)) } else { (from + 1..v.lines.len()).find(|&i| has(&v.lines[i].0, &n)) };
        if let Some(i) = i {
            *hit = Some(i);
            v.reveal(i);
        }
    }

    fn view_rect(&self, body: Rect, k: usize) -> Rect {
        let (n, i) = (self.views.len() as i32, k as i32);
        if self.side {
            Rect::new(body.x + body.w * i / n, body.y, body.w / n, body.h)
        } else {
            Rect::new(body.x, body.y + body.h * i / n, body.w, body.h / n)
        }
    }

    /// Una vista: righe (le lunghe vanno a capo), prompt col cursore, scelta e parole trovate.
    fn draw_view(&mut self, cx: &mut Ctx, p: &mut Painter, k: usize, r: Rect, live: bool) {
        let th = *cx.th;
        let ((cw, lh), size) = (self.cell, (th.fs + self.zoom).max(8));
        let area = r.inset_xy(12, 8);
        let (rows, cols) = ((area.h / lh).max(1) as usize, (area.w * 64 / cw).max(8) as usize);
        let needle = self.find.as_ref().map(|f| f.0.text.to_ascii_lowercase()).unwrap_or_default();
        let hit = self.find.as_ref().and_then(|f| f.1).filter(|_| k == self.at);
        let sel = self.sel.filter(|s| s.0 == k).map(|(_, a, b)| (a.min(b), a.max(b)));
        let v = &mut self.views[k];
        // Mentre la finestra si apre o si riduce è disegnata in piccolo: quella misura non conta.
        if p.s >= 200 {
            v.sh.size = (cols as u16, rows as u16);
            if let Some(w) = &mut v.sh.wait {
                w.run.resize(cols, rows);
            }
        }
        let (pl, old, busy) = (v.prompt(cx.fs).chars().count() + 1, v.lines.len(), v.sh.wait.is_some() || v.sh.officina.is_some() || v.sh.radio.is_some() || v.sh.ia.is_some());
        let mut vr = Vec::new();
        for i in if v.vt().is_some_and(|v| v.alone()) { old } else { 0 }..old + v.tail() {
            let n = v.lines.get(i).map_or(if busy { 1 } else { pl + v.input.text.chars().count() + 1 }, |l| l.0.chars().count());
            vr.extend((0..n.max(1)).step_by(cols).map(|c| (i, c)));
        }
        v.scroll = v.scroll.min(vr.len().saturating_sub(rows) as i32);
        let start = vr.len().saturating_sub(rows + v.scroll as usize);
        (v.area, v.rows, v.cols, v.vis, v.total) = (area, rows, cols, vr[start..vr.len().min(start + rows)].to_vec(), vr.len());
        // Barra sottile quando c'è storia sopra: dice dove si è, e si trascina.
        if vr.len() > rows {
            let h = (area.h as usize * rows / vr.len()).max(24) as i32;
            let y = area.y + ((area.h - h) as usize * start / (vr.len() - rows)) as i32;
            p.fill(Rect::new(r.x + r.w - 6, y, 3, h), fade(th.text3, if v.scroll > 0 { 200 } else { 90 }));
        }
        for (n, &(i, c0)) in v.vis.iter().enumerate() {
            let (y, t) = (area.y + n as i32 * lh, v.line(cx.fs, i));
            let col = |c: usize| area.x + (c.clamp(c0, c0 + cols) - c0) as i32 * cw / 64;
            let seg = |a: usize, b: usize| -> String { t.chars().skip(a.max(c0)).take(b.min(c0 + cols).saturating_sub(a.max(c0))).collect() };
            let mut band = |a: usize, b: usize, c: Color| {
                if b > a.max(c0) && a < c0 + cols {
                    p.fill(Rect::new(col(a), y, col(b) - col(a), lh), c);
                }
            };
            if let Some((a, b)) = sel.filter(|(a, b)| (a.0..=b.0).contains(&i)) {
                band(if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { usize::MAX }, fade(th.accent, 70));
            }
            if let Some((a, b)) = v.input.scelta().filter(|_| i == old && !busy) {
                band(pl + a, pl + b, fade(th.accent, 70));
            }
            let low = t.to_ascii_lowercase();
            for (b, _) in low.match_indices(&needle).filter(|_| !needle.is_empty()) {
                let c = low[..b].chars().count();
                band(c, c + needle.chars().count(), fade(th.yellow, if hit == Some(i) { 200 } else { 90 }));
            }
            let runs = if i < old { v.lines[i].2.clone() } else { v.vt().map_or(Vec::new(), |v| v.row(i - old).1) };
            let mut a = 0;
            for &(b, pen) in &runs {
                let (fg, bg) = vt::colors(pen, &th);
                if let Some(bg) = bg {
                    p.fill(Rect::new(col(a), y, col(b) - col(a), lh), bg);
                }
                if pen.how & vt::UNDER != 0 {
                    p.fill(Rect::new(col(a), y + lh - 2, col(b) - col(a), 1), fg);
                }
                griglia(p, col(a), y, size, cw, &seg(a, b), fg, if pen.how & vt::BOLD != 0 { Weight::Bold } else { Weight::Regular });
                a = b;
            }
            if i < old || busy {
                if runs.is_empty() {
                    griglia(p, area.x, y, size, cw, &seg(0, usize::MAX), v.lines.get(i).map_or(th.text, |l| tint(&th, l.1)), Weight::Regular);
                }
            } else {
                p.text_ex(area.x, y, size, &seg(0, pl), th.green, Face::Mono, Weight::Regular);
                p.text_ex(col(pl), y, size, &seg(pl, usize::MAX), th.text, Face::Mono, Weight::Regular);
            }
            let shape = v.vt().map_or(0, |t| t.shape);
            let cur = match v.vt() {
                Some(t) if i == old + t.y && t.cursor => t.x,
                None if i == old && !busy => pl + v.input.cur,
                _ => continue,
            };
            // Blocco fermo (niente lampeggio): di luce col fuoco, senza solo il contorno (bibbia §7).
            if (c0..c0 + cols).contains(&cur) {
                let mut blk = Rect::new(col(cur), y + 1, (cw / 64).max(4), lh - 2);
                match shape {
                    3 | 4 => (blk.y, blk.h) = (y + lh - 3, 2),
                    5 | 6 => blk.w = 2,
                    _ => {}
                }
                if live {
                    p.fill(blk, fade(th.accent, 150));
                } else {
                    p.stroke(blk, 1, 1, th.text3);
                }
            }
        }
    }
}

impl App for Terminal {
    fn kind(&self) -> AppKind {
        self.app.as_ref().map_or(AppKind::Terminal, |a| AppKind::Pkg(a.0))
    }
    /// Password giusta: l'app si installa.
    fn go(&mut self, to: &str) {
        if let Some(o) = self.views[self.at].sh.officina.as_mut().filter(|_| to == "sblocca") {
            o.vai();
        }
    }
    fn title(&self, fs: &Fs) -> String {
        if self.app.is_some() {
            return self.kind().name().into();
        }
        if let Some(t) = self.views[self.at].vt().map(|v| &v.title).filter(|t| !t.is_empty()) {
            return t.clone();
        }
        // La cartella: «· Terminale» lo aggiunge il sistema accanto (prima si ripeteva).
        fs.display_name(self.views[self.at].sh.cwd)
    }
    fn size(&self) -> (i32, i32) {
        (720, 440)
    }
    fn typing(&self) -> bool {
        true
    }
    fn head(&self) -> Vec<MenuItem> {
        vec![
            MenuItem::new("Nuova scheda", "Ctrl Maiusc T", 702).sym(Sym::Plus),
            MenuItem::new("Dividi", "Ctrl (", 704).sym(Sym::Split).on(self.views.len() > 1),
        ]
    }
    /// Cerca nella casella del titolo (Ctrl+Maiusc+F come Konsole): mentre scrivi trova la riga più
    /// recente, Invio va più su, Maiusc+Invio più giù.
    fn cerca(&self) -> Option<(TextField, String)> {
        let (f, hit) = self.find.clone().unwrap_or_default();
        let stato = match hit {
            Some(i) => format!("{} {}", crate::lang::say("riga", "line"), i + 1),
            None if f.text.is_empty() => String::new(),
            None => crate::lang::say("Nessun risultato", "No results").into(),
        };
        Some((f, stato))
    }
    fn cerca_mut(&mut self) -> Option<&mut TextField> {
        self.find.as_mut().map(|f| &mut f.0)
    }
    fn cerca_key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) {
        let f = self.find.get_or_insert_with(Default::default);
        match k {
            Key::Esc => self.find = None,
            Key::Enter => self.find_step(!m.shift),
            _ if f.0.key(k, m) => {
                f.1 = None;
                self.find_step(true);
            }
            _ => {}
        }
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = *cx.th;
        self.recall(cx);
        if !self.panel {
            p.fill(r, th.window); // Nel posto sotto la carta è quella dell'isola.
        }
        let size = (th.fs + self.zoom).max(8);
        self.cell = (p.text_w_ex(size, &"M".repeat(64), Face::Mono, Weight::Regular).max(64), size + 5);
        let body = if self.panel { r.inset_xy(2, 0) } else { r }; // In fila col nome del posto.
        for k in 0..self.views.len() {
            let vr = self.view_rect(body, k);
            if k > 0 {
                p.fill(if self.side { Rect::new(vr.x, vr.y, 1, vr.h) } else { Rect::new(vr.x, vr.y, vr.w, 1) }, th.sep);
            }
            let live = focus && k == self.at;
            self.draw_view(cx, p, k, vr, live);
        }
    }
    fn hover(&mut self, _x: i32, _y: i32) -> Cursor {
        Cursor::Text
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        let Some(k) = (0..self.views.len()).find(|&k| self.views[k].area.inset(-8).contains(x, y)) else { return };
        self.at = k;
        let v = &self.views[k];
        if v.total > v.rows && x >= v.area.x + v.area.w {
            self.bar = true;
            return self.slide(y);
        }
        if m.ctrl {
            return self.follow(cx, x, y);
        }
        if !m.shift && self.mouse(0, x, y, true) {
            (self.sel, self.held) = (None, true);
            return;
        }
        let (l, c) = self.pos(k, x, y);
        // Due clic: la parola; tre: la riga.
        let t: Vec<char> = self.views[k].line(cx.fs, l).chars().collect();
        let w = |c: char| c.is_alphanumeric() || "-_./~".contains(c);
        let (a, b) = match clicks {
            2 => {
                let (mut a, mut b) = (c.min(t.len()), c.min(t.len()));
                while a > 0 && w(t[a - 1]) {
                    a -= 1;
                }
                while b < t.len() && w(t[b]) {
                    b += 1;
                }
                (a, b)
            }
            3 => (0, t.len()),
            _ => (c, c),
        };
        (self.sel, self.dragging) = (Some((k, (l, a), (l, b))), clicks < 2);
    }
    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if self.bar {
            return self.slide(y);
        }
        if self.held {
            self.mouse(32, x, y, true);
            return;
        }
        // Trascinando oltre il bordo la vista scorre e la scelta si allunga.
        if let Some((k, ..)) = self.sel.filter(|_| self.dragging) {
            let v = &mut self.views[k];
            v.scroll = (v.scroll + (y < v.area.y) as i32 - (y >= v.area.b()) as i32).max(0);
        }
        if let Some((k, a, _)) = self.sel.filter(|_| self.dragging) {
            self.sel = Some((k, a, self.pos(k, x, y)));
        }
    }
    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if core::mem::take(&mut self.held) {
            self.mouse(0, x, y, false);
        }
        (self.dragging, self.bar) = (false, false);
        // Nella riga che si scrive è la scelta (o il cursore) del campo: le lettere vanno lì.
        if let Some((k, a, b)) = self.sel {
            let v = &mut self.views[k];
            let (n, pl) = (v.lines.len(), v.prompt(cx.fs).chars().count() + 1);
            let libera = v.sh.wait.is_none() && v.sh.officina.is_none() && v.sh.radio.is_none() && v.sh.ia.is_none();
            if libera && a.0 == n && b.0 == n && a.1.max(b.1) >= pl && y < v.area.y + v.vis.len() as i32 * self.cell.1 {
                let di = |c: usize| c.saturating_sub(pl).min(v.input.text.chars().count());
                (v.input.anc, v.input.cur) = (Some(di(a.1)), di(b.1));
                self.sel = None;
            }
        }
        if self.sel.is_some_and(|(_, a, b)| a == b) {
            self.sel = None;
        }
    }
    fn wheel(&mut self, cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if cx.ctrl {
            return self.menu(cx, if d > 0 { 714 } else { 715 });
        }
        if self.mouse(if d > 0 { 64 } else { 65 }, x, y, true) {
            return;
        }
        let v = &mut self.views[self.at];
        v.scroll = (v.scroll + d).max(0);
    }
    fn lavori(&self) -> Vec<Lavoro> {
        let o = self.views.iter().filter_map(|v| v.sh.officina.as_ref()).filter(|o| o.stato == Stato::Lavora);
        o.map(|o| Lavoro { nome: format!("{} {}", crate::lang::tr("Installa"), o.b.scheda.as_ref().map_or("", |s| &s.nome)).trim_end().into(), testo: String::new(), percento: o.b.percento }).collect()
    }
    fn ferma(&mut self, n: usize) {
        if let Some(v) = self.views.iter_mut().filter(|v| v.sh.officina.as_ref().is_some_and(|o| o.stato == Stato::Lavora)).nth(n) {
            v.out(crate::lang::tr("Fermata: non è cambiato niente."), ERR);
            v.smetti();
        }
    }
    fn avanza(&mut self, fs: &mut Fs, ns: u64) -> bool {
        self.views.iter_mut().any(|v| match &mut v.sh.officina {
            Some(o) => o.avanza(fs, ns),
            None => v.sh.wait.as_mut().is_some_and(|w| w.run.avanza(fs, ns)),
        })
    }
    /// Un file trascinato qui: il suo nome finisce nella riga (al prossimo giro, che ha i file).
    fn give(&mut self, f: Id) -> bool {
        // La finestra di un'app Linux no: il file ne apre un'altra.
        let mio = f != 0 && self.app.is_none();
        self.given.extend(mio.then_some(f));
        mio
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        // L'app parte quando si sa quanto è grande la finestra, e la chiude quando finisce se era tutta sua.
        if let Some((n, dati, false)) = self.app.clone().filter(|_| self.views[0].sh.size.0 > 0) {
            self.app = Some((n, Vec::new(), true));
            if let Err(e) = self.views[0].sh.app(cx, n, &dati) {
                self.views[0].out(&e, ERR);
            }
        }
        if self.app.is_some() && self.views.len() == 1 && self.views[0].sh.wait.as_ref().is_some_and(|w| w.pieno && w.run.code() == Some(0)) {
            cx.reqs.push(Req::CloseMe);
        }
        let dati = core::mem::take(&mut self.given);
        for &f in dati.iter().filter(|&&f| cx.fs.exists(f)) {
            let v = &mut self.views[self.at];
            let nome = v.sh.name_for(cx.fs, f);
            match &mut v.sh.wait {
                Some(w) => w.run.type_in(nome.as_bytes()),
                None => v.input.incolla(&nome),
            }
        }
        self.views.iter_mut().fold(!dati.is_empty(), |new, v| v.step(cx) | new)
    }
    /// Ctrl e una lettera sono della shell e dei suoi programmi, come in ogni terminale (Ctrl+W in nano cerca).
    fn claims(&self, k: Key, m: Mods) -> bool {
        m == Mods { ctrl: true, ..Mods::NONE } && matches!(k, Key::Char(c) if c.is_ascii_alphabetic())
    }
    /// Tasti di Konsole: con Ctrl+Maiusc i comandi del terminale (Ctrl da solo resta alla shell).
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let lower = match k {
            Key::Char(c) => Key::Char(c.to_ascii_lowercase()),
            k => k,
        };
        let id = match lower {
            Key::Char('t') if m.ctrl && m.shift => 702,
            Key::Char('w') if m.ctrl && m.shift => 703,
            Key::Char('(') if m.ctrl => 704,
            Key::Char(')') if m.ctrl => 705,
            Key::Char('x') if m.ctrl && m.shift => 706,
            Key::Char('c') if m.ctrl && m.shift => 710,
            Key::Char('v') if m.ctrl && m.shift => 711,
            Key::Char('a') if m.ctrl && m.shift => 712,
            Key::Char('s') if m.ctrl && m.shift => 717,
            Key::Char('f') if m.ctrl && m.shift => 708,
            Key::Char('k') if m.ctrl && m.shift => 701,
            Key::Char('n') if m.ctrl && m.shift => 700,
            Key::Char('+' | '=') if m.ctrl => 714,
            Key::Char('-') if m.ctrl => 715,
            Key::Char('0') if m.ctrl => 716,
            Key::Tab if m.ctrl => 707,
            Key::F(3) if self.views[self.at].sh.wait.is_none() => 709 + m.shift as u16 * 10,
            _ => return self.type_key(cx, k, m),
        };
        self.menu(cx, id);
        true
    }
    /// Clic destro come in Konsole: Copia e Incolla (nella fila di segni), poi cartella, Cerca e vista.
    fn context(&mut self, cx: &mut Ctx, _x: i32, _y: i32) -> Option<Vec<MenuItem>> {
        let all: Vec<MenuItem> = self.menus(cx.fs).into_iter().flat_map(|m| m.1).collect();
        let mut v: Vec<MenuItem> = [710, 711, 713, 708, 704, 701].iter().filter_map(|&id| all.iter().find(|i| i.id == id).cloned()).collect();
        v.insert(2, MenuItem::sep());
        Some(v)
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let two = self.views.len() > 1;
        vec![
            (
                "Archivio",
                vec![
                    MenuItem::new("Nuova scheda", "Ctrl Maiusc T", 702).sym(Sym::Plus),
                    MenuItem::new("Nuova finestra", "Ctrl Maiusc N", 700),
                    MenuItem::new("Apri la cartella", "", 713).sym(Sym::Folder),
                    MenuItem::new("Salva il testo", "Ctrl Maiusc S", 717),
                    MenuItem::sep(),
                    MenuItem::new("Chiudi la scheda", "Ctrl Maiusc W", 703),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new("Copia", "Ctrl Maiusc C", 710).sym(Sym::Copy).enabled(self.sel.is_some() || self.views[self.at].input.scelta().is_some()),
                    MenuItem::new("Incolla", "Ctrl Maiusc V", 711).sym(Sym::Paste),
                    MenuItem::new("Seleziona tutto", "Ctrl Maiusc A", 712),
                    MenuItem::sep(),
                    MenuItem::new("Cerca", "Ctrl Maiusc F", 708).sym(Sym::Search),
                ],
            ),
            (
                "Vista",
                vec![
                    MenuItem::new("Dividi a sinistra e destra", "Ctrl (", 704).sym(Sym::Split),
                    MenuItem::new("Dividi in alto e in basso", "Ctrl )", 705),
                    MenuItem::new("Vista successiva", "Ctrl Tab", 707).enabled(two),
                    MenuItem::new("Chiudi la vista", "Ctrl Maiusc X", 706).enabled(two),
                    MenuItem::sep(),
                    MenuItem::new("Testo più grande", "Ctrl +", 714),
                    MenuItem::new("Testo più piccolo", "Ctrl -", 715),
                    MenuItem::new("Testo normale", "Ctrl 0", 716),
                    MenuItem::new("Pulisci", "Ctrl Maiusc K", 701),
                ],
            ),
        ]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        let fs = &*cx.fs;
        match id {
            700 | 702 | 703 if self.panel => {}
            700 => cx.reqs.push(Req::Launch(AppKind::Terminal)),
            701 => self.views[self.at].lines.clear(),
            702 => cx.reqs.push(Req::Tab(AppKind::Terminal, String::new())),
            703 => cx.reqs.push(Req::CloseMe),
            704 | 705 => self.split(id == 704),
            706 if self.views.len() > 1 => {
                self.views.remove(self.at);
                (self.at, self.sel) = (0, None);
            }
            707 => self.at = (self.at + 1) % self.views.len(),
            708 => cx.reqs.push(Req::Cerca(true)),
            709 | 719 => self.find_step(id == 709),
            710 => {
                if let Some(t) = self.chosen(fs) {
                    *cx.clip = t;
                }
            }
            711 => {
                let clip = cx.clip.clone();
                let v = &mut self.views[self.at];
                if v.sh.wait.is_none() && clip.trim_end_matches('\n').contains('\n') {
                    // Più righe sono più comandi: si dice, e si eseguono solo incollando di nuovo.
                    if self.warned != clip {
                        let n = clip.trim_end_matches('\n').split('\n').count();
                        v.out(&format!("{n} {}", crate::lang::say("righe negli appunti: incolla di nuovo per eseguirle", "lines in the clipboard: paste again to run them")), DIM);
                        self.warned = clip;
                        return;
                    }
                    self.warned.clear();
                    for l in clip.trim_end_matches('\n').split('\n') {
                        let v = &mut self.views[self.at];
                        if v.sh.wait.is_some() || v.sh.officina.is_some() {
                            break;
                        }
                        v.input.incolla(l.trim_end_matches('\r'));
                        let l = core::mem::take(&mut v.input.text);
                        v.input.set("");
                        v.run(cx, &l);
                    }
                    return;
                }
                if let Some(w) = &mut v.sh.wait {
                    let b = w.run.vt.as_ref().map_or(Vec::new(), |t| t.pasted(&clip));
                    return w.run.type_in(&b);
                }
                v.input.incolla(clip.lines().next().unwrap_or(""));
            }
            712 => {
                let v = &self.views[self.at];
                self.sel = Some((self.at, (0, 0), (v.lines.len(), usize::MAX / 2)));
            }
            713 => cx.reqs.push(Req::Open(self.views[self.at].sh.cwd)),
            714..=716 => {
                self.zoom = if id == 716 { 0 } else { (self.zoom + if id == 714 { 2 } else { -2 }).clamp(-6, 16) };
                ricorda(cx.memo, "term z ", &format!("{}", self.zoom), 1);
            }
            717 => self.save(cx),
            _ => {}
        }
    }
}

impl Terminal {
    /// Tasti mentre l'officina lavora: sì, no, lascia perdere. Installare vuole la password di un
    /// amministratore, come nella finestra Installa.
    fn risposta(v: &mut Shell, cx: &mut Ctx, panel: bool, k: Key, m: Mods) -> bool {
        let chiede = v.sh.officina.as_ref().is_some_and(|o| o.stato == Stato::Chiede);
        match k {
            Key::Char('s' | 'y') if chiede && !m.ctrl => {
                if !cx.has_password && cx.user.1 {
                    v.sh.officina.iter_mut().for_each(Officina::vai);
                } else if panel {
                    v.out(crate::lang::tr("Da qui non si può: apri il Terminale."), ERR);
                } else {
                    cx.reqs.push(Req::Unlock(AppKind::Terminal));
                }
            }
            Key::Char('n') if chiede && !m.ctrl => {
                v.smetti();
                v.out(crate::lang::tr("Non è cambiato niente."), DIM);
            }
            Key::Char('c') if m.ctrl => {
                v.smetti();
                v.out("^C", TEXT);
            }
            _ => return !m.cmd(),
        }
        true
    }

    /// Tasti della shell.
    fn type_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let v = &mut self.views[self.at];
        if v.sh.officina.is_some() && !m.shift {
            return Self::risposta(v, cx, self.panel, k, m);
        }
        if v.sh.ia.is_some() && k == Key::Char('c') && m.ctrl && !m.shift {
            crate::ia::ferma();
            (v.sh.ia, v.sh.detta) = (None, None);
            v.out("^C", DIM);
            return true;
        }
        // La radio lavora: Ctrl+C lascia perdere la riga (un collegamento già chiesto va avanti).
        if v.sh.radio.is_some() && !m.shift {
            if k == Key::Char('c') && m.ctrl {
                v.sh.radio = None;
                v.out("^C", TEXT);
            }
            return !m.sup;
        }
        if let Some(w) = v.sh.wait.as_mut().filter(|_| !(m.shift && matches!(k, Key::PgUp | Key::PgDn))) {
            if let (true, Key::Char(c @ ('s' | 'y' | 'n')), false) = (w.run.asks_net(), k, m.ctrl) {
                w.run.allow_net(c != 'n');
                return true;
            }
            // Senza schermo (scrive in un file) serve solo Ctrl+C.
            let b = match &w.run.vt {
                Some(t) => t.key(k, m),
                None => (k == Key::Char('c') && m.ctrl).then(|| vec![3]),
            };
            let Some(b) = b else { return !m.sup };
            w.run.type_in(&b);
            (v.scroll, self.sel) = (0, None);
            return true;
        }
        match k {
            Key::Enter => {
                let l = core::mem::take(&mut v.input.text);
                v.input.set("");
                v.run(cx, &l);
            }
            Key::PgUp | Key::PgDn | Key::Up | Key::Down if m.shift => {
                let d = if matches!(k, Key::PgUp | Key::PgDn) { v.rows as i32 - 1 } else { 1 };
                v.scroll = (v.scroll + if matches!(k, Key::PgUp | Key::Up) { d } else { -d }).max(0);
            }
            Key::Up if v.hpos > 0 => {
                v.hpos -= 1;
                let h = v.sh.hist[v.hpos].clone();
                v.input.set(&h);
            }
            Key::Down if v.hpos + 1 < v.sh.hist.len() => {
                v.hpos += 1;
                let h = v.sh.hist[v.hpos].clone();
                v.input.set(&h);
            }
            Key::Down => {
                v.hpos = v.sh.hist.len();
                v.input.set("");
            }
            Key::Tab => v.complete(cx.fs),
            // Come in bash: il comando più recente che contiene quel che è scritto; di nuovo, il precedente.
            Key::Char('r') if m.ctrl => {
                let h = &v.sh.hist;
                let again = h.get(v.hpos).is_some_and(|c| *c == v.input.text);
                if !again {
                    v.seek = v.input.text.clone();
                }
                if let Some(i) = h[..if again { v.hpos } else { h.len() }].iter().rposition(|c| c.contains(&v.seek)) {
                    v.hpos = i;
                    let c = h[i].clone();
                    v.input.set(&c);
                }
            }
            Key::Char('l') if m.ctrl => v.lines.clear(),
            Key::Char('c') if m.ctrl => {
                let pr = v.prompt(cx.fs);
                v.out(&format!("{} {}^C", pr, v.input.text), TEXT);
                v.input.set("");
            }
            // I tasti di riga di ogni shell: inizio, fine, via la parola, via fino all'inizio o alla fine, annulla.
            Key::Char(c @ ('a' | 'e' | 'w' | 'u' | 'k' | 'z')) if m.ctrl => {
                match c {
                    'a' => v.input.key(Key::Home, Mods::NONE),
                    'e' => v.input.key(Key::End, Mods::NONE),
                    'w' => v.input.key(Key::Backspace, m),
                    'u' => v.input.key(Key::Backspace, Mods::CMD),
                    'z' => v.input.key(k, m),
                    _ => {
                        v.input.anc = Some(v.input.text.chars().count());
                        v.input.key(Key::Delete, Mods::NONE)
                    }
                };
            }
            _ if m.cmd() && matches!(k, Key::Char(_)) => return false,
            _ => {
                v.input.key(k, m);
                v.scroll = 0;
                self.sel = None;
            }
        }
        true
    }
}
