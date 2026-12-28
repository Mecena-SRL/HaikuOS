//! Il brano finito esce (docs/diapason.md §12). «Condividi il brano»: la copertina, un ascolto, e quattro cose da
//! salvare. I file si scrivono un pezzetto per passo, nella Musica di chi li fa, mentre si continua a lavorare.
use super::{mixer, Diapason, Zona};
use crate::app::{AppKind, Ctx, Req};
use crate::art;
use crate::banco::Banco;
use crate::fs::{Fs, Id, Kind};
use crate::geom::{fade, mix, rgba, Rect};
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::text::{Face, Weight};
use crate::ui::TextField;
use alloc::{boxed::Box, collections::{BTreeMap, VecDeque}, format, string::String, vec, vec::Vec};
use core::{ptr::null_mut, sync::atomic::{AtomicPtr, Ordering}};
use suite::diapason::consegna::{Come, Etichetta, Mix, Uscita};
use suite::diapason::Song;

pub const CONDIVIDI: u16 = 4853;

/// La Musica di chi usa il computer, sul disco: i nomi possono avere una cartella davanti.
pub struct Casa {
    pub c_e: fn(&str) -> bool,
    /// Scrive da `at`; vero alla fine: da adesso è al sicuro anche se manca la corrente.
    pub scrivi: fn(&str, u64, &[u8], bool) -> bool,
    /// Il numero con cui la scrivania lo rilegge (`Fs::add_casa`).
    pub numero: fn(&str) -> u64,
    /// Butta un file lasciato a metà.
    pub via: fn(&str),
}

static CASA: AtomicPtr<Casa> = AtomicPtr::new(null_mut());

pub fn set_casa(c: &'static Casa) {
    CASA.store(c as *const Casa as *mut Casa, Ordering::Release);
}
fn casa() -> Option<&'static Casa> {
    // SAFETY: ci scrive solo `set_casa`, un riferimento statico.
    unsafe { CASA.load(Ordering::Acquire).as_ref() }
}

/// Quanti fotogrammi per passo, al minimo e al massimo: quanti ne regge la macchina senza che la finestra rallenti.
const PASSO: [usize; 2] = [1024, 16384];
/// Quanto inizio del file serve per farlo vedere.
const TESTA: usize = 192 << 10;
/// Senza un disco una canzone leggera resta in memoria, se è più corta di così.
const IN_MEMORIA: u64 = 24 << 20;
/// La copertina dentro il file.
const LATO: i32 = 600;

/// Un file da fare: il suo nome dentro la Musica, che cosa si sente, che parte del brano (in tick).
#[derive(Clone, PartialEq, Debug)]
pub struct Lavoro {
    pub nome: String,
    pub mix: Mix,
    pub parte: (u32, u32),
    pub come: Come,
}

impl Lavoro {
    /// Quanto peserà; le note non pesano.
    pub(super) fn byte(&self, s: &Song) -> u64 {
        if self.mix == Mix::Note { 0 } else { self.come.byte(s, self.parte) }
    }
}

pub(super) struct Aperto {
    pub l: Lavoro,
    pub u: Uscita,
    at: u64,
    testa: Vec<u8>,
    disco: bool,
}

/// Lasciato a metà, non resta sul disco.
impl Drop for Aperto {
    fn drop(&mut self) {
        if let Some(c) = casa().filter(|_| self.disco && self.at > 0) {
            (c.via)(&self.l.nome);
        }
    }
}

/// I file che si stanno facendo, dal brano com'era quando li si è chiesti.
pub(super) struct Fila {
    song: Box<Song>,
    e: Etichetta,
    pub resta: VecDeque<Lavoro>,
    pub ora: Option<Aperto>,
    quanti: usize,
    passo: usize,
    /// Quando si è cominciato.
    da: u32,
    pub fatti: Vec<Id>,
}

impl Fila {
    /// Quanto è fatto di tutto, da 0 a 1.
    fn fatto(&self) -> f32 {
        let ora = self.ora.as_ref().map_or(0.0, |o| o.u.fatto());
        ((self.quanti - self.resta.len() - self.ora.is_some() as usize) as f32 + ora) / self.quanti.max(1) as f32
    }
    /// Quanto manca, a parole; niente finché non si può dire.
    pub fn manca(&self, ora: u32) -> Option<String> {
        let f = self.fatto();
        let s = (ora.wrapping_sub(self.da) as f32 * (1.0 - f) / f.max(0.01) / 1000.0) as u32 + 1;
        (f > 0.03).then(|| if s < 90 { format!("{s} {}", crate::lang::tr("secondi")) } else { format!("{} {}", (s + 30) / 60, crate::lang::tr("minuti")) })
    }
}

#[derive(Default)]
pub struct Consegna {
    /// Il foglio «Condividi il brano» è aperto; quale delle quattro cose, e se si stanno guardando le copertine.
    pub foglio: bool,
    scelta: u8,
    scaffale: bool,
    /// Il titolo (falso) o l'autore (vero), mentre lo si scrive.
    pub scrive: Option<(bool, TextField)>,
    /// La copertina pronta, e di che cosa è.
    copertina: Option<((String, String), Bitmap)>,
    pub(super) fila: Option<Fila>,
    pub(super) dopo: VecDeque<Fila>,
    /// Com'è andata l'ultima volta: i file, o perché no.
    pub(super) esito: Option<Result<Vec<Id>, &'static str>>,
    /// Mixando: 0 il mixer, 1 il brano finito, 2 la consegna; e come si scrivono i file della tavola.
    pub vista: u8,
    pub(super) come: Come,
    pub(super) leggero: bool,
    /// Nel brano finito: il punto del tono scelto, se si sente com'era, se a volume pari.
    pub(super) punto: u8,
    pub(super) era: bool,
    pub(super) pari: bool,
}

impl Consegna {
    /// Un file si sta scrivendo.
    pub fn lavora(&self) -> bool {
        self.fila.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cosa {
    /// Il foglio (non passa niente a ciò che sta sotto), e fuori dal foglio.
    Foglio,
    Fuori,
    Cambia,
    Copertina(u8),
    Scrivi(bool),
    Era(bool),
    Scelta(u8),
    Salva,
    Basta,
    Ascolta,
    /// Le tre viste di Mixa; nella tavola un punto (colonna e riga), una parte da ascoltare, un menu, la copia
    /// leggera, consegnare.
    Vista(u8),
    Punto(u8, u8),
    Parte(u8),
    Menu(u8),
    Leggero,
    Consegna,
}

const SCELTE: [(Sym, &str, &str); 4] = [
    (Sym::Music, "La canzone", "Leggera, si apre ovunque"),
    (Sym::Disk, "Alla massima qualità", "Per lo stereo e per i negozi di musica"),
    (Sym::MicOff, "La base", "Senza voce, per cantarci sopra"),
    (Sym::Coro, "Le tracce", "Con le note, per chi la mixa o la continua altrove"),
];

/// Un nome che può stare in una cartella.
fn pulito(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() || "/\\:|".contains(c) { '-' } else { c }).take(80).collect();
    let s = s.trim().trim_start_matches('.');
    if s.is_empty() { "Brano".into() } else { s.into() }
}

/// «Un file», «8 file».
pub(super) fn quanti(n: usize) -> String {
    if n == 1 { crate::lang::tr("un file").into() } else { format!("{n} {}", crate::lang::tr("file")) }
}
/// Una grandezza scritta corta.
pub(super) fn grande(n: u64) -> String {
    crate::fs::human_size(n)
}

pub fn minuti(ms: u64) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

impl Diapason {
    pub(super) fn come_si_chiama(&self) -> &str {
        if self.song.titolo.is_empty() { &self.nome } else { &self.song.titolo }
    }
    fn autore<'a>(&'a self, cx: &'a Ctx) -> &'a str {
        if self.song.autore.is_empty() { cx.user.0 } else { &self.song.autore }
    }

    /// Un file del brano: come si chiama e che cosa ci si sente. `parte` è il nome di una sezione, vuoto se è tutto.
    pub(super) fn lavoro(&self, mix: Mix, come: Come, parte: &str, tick: (u32, u32)) -> Lavoro {
        let t = pulito(self.come_si_chiama());
        let dice = crate::lang::tr;
        let mut nome = match mix {
            Mix::Intero => t,
            Mix::SenzaVoce => format!("{t}, {}", dice("senza voce")),
            Mix::SoloVoce => format!("{t}, {}", dice("solo voce")),
            // Il numero è quello che la traccia ha in tutto il brano: chi le mette in fila le ritrova uguali.
            Mix::Traccia(i) => {
                let n = (0..=i).filter(|&i| self.song.ha(Mix::Traccia(i), (0, u32::MAX))).count();
                format!("{t}, {}/{n:02} {}", dice("tracce"), pulito(&self.song.tracks[i].name))
            }
            Mix::Note => format!("{t}, {}/{}", dice("tracce"), dice("Note")),
            Mix::Film(g) => format!("{t}, {}/{}", dice("film"), dice(["Ritmo", "Gli altri strumenti", "Voci"][g as usize % 3])),
        };
        if !parte.is_empty() {
            nome += &format!(", {}", pulito(parte));
        }
        Lavoro { nome: nome + if mix == Mix::Note { ".mid" } else if come.mp3 { ".mp3" } else { ".wav" }, mix, parte: tick, come }
    }
    /// Uno per traccia, e le note di tutte.
    pub(super) fn separate(&self) -> Vec<Mix> {
        (0..self.song.tracks.len()).map(Mix::Traccia).chain([Mix::Note]).collect()
    }
    /// I file di una delle quattro scelte.
    fn lavori(&self, k: u8) -> Vec<Lavoro> {
        let parte = (0, self.song.end());
        let (mix, come) = match k {
            0 => (vec![Mix::Intero], Come::LEGGERA),
            1 => (vec![Mix::Intero], Come::PIENA),
            2 if !self.song.ha(Mix::SoloVoce, parte) => return Vec::new(),
            2 => (vec![Mix::SenzaVoce], Come::LEGGERA),
            _ => (self.separate(), Come::PIENA),
        };
        mix.into_iter().filter(|&m| self.song.ha(m, parte)).map(|m| self.lavoro(m, come, "", parte)).collect()
    }

    /// Mette in fila `v`. Un file che c'è già non si tocca: il nuovo, o la sua cartella, prende un numero.
    pub(super) fn consegna(&mut self, cx: &mut Ctx, mut v: Vec<Lavoro>) {
        if v.is_empty() {
            return;
        }
        let primo = |n: &str| n.split('/').next().map(String::from).unwrap_or_default();
        let mut nomi: BTreeMap<String, String> = BTreeMap::new();
        for l in &mut v {
            let base = primo(&l.nome);
            let nuovo = nomi.entry(base.clone()).or_insert_with(|| {
                let (a, b) = if l.nome.contains('/') { (&*base, "") } else { base.rfind('.').map_or((&*base, ""), |i| base.split_at(i)) };
                let preso = |n: &String| {
                    let fila = self.con.fila.iter().chain(&self.con.dopo).flat_map(|f| f.resta.iter().chain(f.ora.iter().map(|o| &o.l)));
                    casa().is_some_and(|c| (c.c_e)(n)) || cx.fs.resolve(cx.fs.music, n).is_some() || { fila }.any(|l| primo(&l.nome) == *n)
                };
                (1..).map(|k| if k == 1 { base.clone() } else { format!("{a} {k}{b}") }).find(|n| !preso(n)).unwrap_or_default()
            });
            l.nome = format!("{nuovo}{}", &l.nome[base.len()..]);
        }
        let copertina = if v.iter().any(|l| l.come.mp3) { self.jpeg() } else { Vec::new() };
        let e = Etichetta { titolo: self.come_si_chiama().into(), autore: self.autore(cx).into(), copertina };
        self.con.esito = None;
        let f = Fila { song: Box::new(self.song.clone()), e, quanti: v.len(), passo: PASSO[0], resta: v.into(), ora: None, da: cx.now_ms, fatti: Vec::new() };
        if self.con.fila.is_none() { self.con.fila = Some(f) } else { self.con.dopo.push_back(f) }
    }

    /// Un pezzetto dei file da fare, `dt` millisecondi dopo quello di prima; vero se c'è da ridisegnare.
    pub(super) fn passo_consegna(&mut self, cx: &mut Ctx, dt: u32) -> bool {
        let suona = self.motore.suona();
        let Some(f) = &mut self.con.fila else { return false };
        f.passo = if suona || dt > 32 { f.passo / 2 } else if dt < 20 { f.passo + 256 } else { f.passo }.clamp(PASSO[0], PASSO[1]);
        let era = (f.fatto() * 200.0) as u32;
        let Some(mut o) = f.ora.take() else {
            let Some(l) = f.resta.pop_front() else {
                let f = core::mem::replace(&mut self.con.fila, self.con.dopo.pop_front()).map_or(Vec::new(), |f| f.fatti);
                if let Some(f) = &mut self.con.fila {
                    f.da = cx.now_ms;
                }
                let n = f.len();
                if !self.con.foglio && !self.in_consegna() {
                    let nome = f.first().map_or(String::new(), |&f| cx.fs.node(f).name.clone());
                    let body = if n == 1 { format!("{nome}: {}", crate::lang::tr("è in Musica.")) } else { format!("{n} {}", crate::lang::tr("file sono in Musica.")) };
                    cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Diapason".into(), body });
                }
                self.con.esito = Some(Ok(f));
                return true;
            };
            let Ok(u) = Uscita::new(&f.song, l.mix, l.parte, l.come, &f.e, &mut self.motore.bank) else { return self.male("Il file non si può fare.") };
            f.ora = Some(Aperto { l, u, at: 0, testa: Vec::new(), disco: casa().is_some() });
            return true;
        };
        let mut b = Vec::new();
        let ancora = o.u.passo(f.passo, &mut b);
        if o.disco && !casa().is_some_and(|c| (c.scrivi)(&o.l.nome, o.at, &b, !ancora)) {
            // Nessun disco: una canzone leggera sta anche in memoria.
            if o.at > 0 {
                drop(o);
                return self.male("Il disco non risponde, o è pieno.");
            }
            o.disco = false;
        }
        if !o.disco && (!o.l.come.mp3 || o.u.lungo() > IN_MEMORIA) {
            return self.male("Per un file così grande serve un disco.");
        }
        o.at += b.len() as u64;
        let serve = if o.disco { TESTA.saturating_sub(o.testa.len()).min(b.len()) } else { b.len() };
        o.testa.extend_from_slice(&b[..serve]);
        if ancora {
            f.ora = Some(o);
            return (f.fatto() * 200.0) as u32 != era;
        }
        // Finito: da qui è un file come gli altri.
        let (disco, testa, lungo) = (core::mem::take(&mut o.disco), core::mem::take(&mut o.testa), o.at);
        let (cartella, nome) = o.l.nome.rsplit_once('/').unwrap_or(("", &o.l.nome));
        let dir = cx.fs.mkdirs(cx.fs.music, cartella, cx.now_min);
        f.fatti.push(match casa().filter(|_| disco) {
            Some(c) => cx.fs.add_casa(dir, nome, testa, (c.numero)(&o.l.nome), lungo, cx.now_min),
            None => cx.fs.add(dir, nome, Kind::Office(testa), lungo, cx.now_min),
        });
        true
    }
    fn male(&mut self, dice: &'static str) -> bool {
        self.con.fila = None;
        self.con.dopo.clear();
        self.con.esito = Some(Err(dice));
        self.con.foglio |= !self.in_consegna();
        true
    }

    // ------------------------------------------------------------ la copertina

    /// Le copertine fra cui scegliere: i paesaggi, le astratte, le ultime immagini di chi usa il computer.
    fn copertine(&self, fs: &Fs) -> Vec<String> {
        let mut v: Vec<String> = (0..11).map(|k| format!("{k}")).collect();
        let mut mie: Vec<Id> = fs.children(fs.pictures).into_iter().filter(|&f| matches!(fs.node(f).kind, Kind::Image { cap, .. } if cap > 0)).collect();
        mie.sort_by_key(|&f| core::cmp::Reverse(fs.node(f).mtime));
        v.extend(mie.into_iter().take(5).map(|f| fs.path(f)));
        v
    }
    /// Quella del brano; di partenza ne ha una secondo il titolo.
    fn copertina(&self) -> String {
        if !self.song.copertina.is_empty() {
            return self.song.copertina.clone();
        }
        format!("{}", (self.come_si_chiama().bytes().fold(3u32, |h, c| h.wrapping_mul(31) ^ c as u32) >> 3) % 8)
    }
    fn figura(cx: &mut Ctx, c: &str, n: i32) -> Bitmap {
        match c.parse::<usize>() {
            // Quella grande si dipinge doppia e si riduce: i bordi non hanno scalini.
            Ok(k) if k < 8 && n == LATO => art::photo(art::SCENES[k], 3, 2 * n, 2 * n, 0).downscale(n, n),
            Ok(k) if k < 8 => art::photo(art::SCENES[k], 3, n, n, 0),
            Ok(k) => art::cover(k as u32, n, n),
            Err(_) => match cx.fs.resolve(crate::fs::ROOT, c) {
                Some(f) => {
                    // Un'immagine larga si taglia ai lati, una alta sopra e sotto.
                    let (w, h) = crate::app::aspect(cx.fs, f);
                    let (w, h) = if w > h { (n * w / h.max(1), n) } else { (n, n * h / w.max(1)) };
                    let b = cx.thumbs.get(cx.fs, f, w, h);
                    let (x, y) = ((b.w - n).max(0) / 2, (b.h - n).max(0) / 2);
                    let mut o = Bitmap::new(n, n, 0);
                    let px = &mut o.px[..];
                    for r in 0..n.min(b.h) {
                        let (da, m) = (((y + r) * b.w + x) as usize, n.min(b.w) as usize);
                        px[(r * n) as usize..][..m].copy_from_slice(&b.px[da..da + m]);
                    }
                    o
                }
                None => art::cover(0, n, n),
            },
        }
    }
    /// La copertina col titolo sopra, rifatta solo se è cambiata.
    fn dipingi(&mut self, cx: &mut Ctx, p: &mut Painter) {
        let di = (self.copertina(), String::from(self.come_si_chiama()));
        if self.con.copertina.as_ref().is_some_and(|c| c.0 == di) {
            return;
        }
        let mut b = Self::figura(cx, &di.0, LATO);
        // Il titolo è chiaro sullo scuro e scuro sul chiaro.
        let luce: u32 = b.px[(LATO * 40) as usize..(LATO * 130) as usize].iter().step_by(7).map(|c| (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)).sum::<u32>() / (LATO as u32 * 90 / 7 * 10);
        let mut q = Painter::new(&mut b.px[..], LATO, LATO, LATO as usize, 256, p.fonts.as_deref_mut());
        let (mut fs, largo) = (64, LATO - 96);
        while fs > 26 && q.width_raw(fs, &di.1, Face::Ui, Weight::Bold) > largo {
            fs -= 2;
        }
        q.fit_raw(48, 48, fs, &di.1, if luce > 150 { rgba(0x14202C, 235) } else { rgba(0xFFF8EC, 245) }, largo, Face::Ui, Weight::Bold);
        drop(q);
        self.con.copertina = Some((di, b));
    }
    fn jpeg(&self) -> Vec<u8> {
        let Some((_, b)) = &self.con.copertina else { return Vec::new() };
        prisma::image::jpeg::encode(&prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.to_vec() }, 88).unwrap_or_default()
    }

    // ------------------------------------------------------------ il foglio

    pub(super) fn condividi(&mut self) {
        self.chiudi();
        if self.momento != 1 {
            self.va_a(1);
        }
        self.con.foglio = true;
        if self.con.fila.is_none() {
            self.con.esito = None;
        }
    }
    pub(super) fn chiudi_foglio(&mut self) {
        self.firma();
        (self.con.foglio, self.con.scaffale) = (false, false);
    }
    /// Tiene il titolo o l'autore scritto fin qui.
    pub(super) fn firma(&mut self) {
        let Some((autore, f)) = self.con.scrive.take() else { return };
        let t = String::from(f.text.trim());
        let era = if autore { &self.song.autore } else { &self.song.titolo };
        if *era != t && !(era.is_empty() && !autore && t == self.nome) {
            self.etichetta(|s| *(if autore { &mut s.autore } else { &mut s.titolo }) = t);
        }
    }
    /// Una cosa dell'etichetta non cambia il suono: quello che si sa del volume resta buono.
    pub(super) fn etichetta(&mut self, f: impl FnOnce(&mut Song)) {
        let buono = self.mx.volume.di == self.versione;
        self.cambia(f);
        self.con.esito = None;
        if buono {
            self.mx.volume.di = self.versione;
        }
    }
    pub(super) fn tasto_foglio(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if !self.con.foglio {
            return false;
        }
        if let Some((_, f)) = &mut self.con.scrive {
            match k {
                Key::Esc => self.con.scrive = None,
                Key::Enter | Key::Tab => self.firma(),
                _ => _ = f.key(k, m),
            }
            return true;
        }
        match k {
            Key::Esc if self.con.scaffale => self.con.scaffale = false,
            Key::Esc => self.chiudi_foglio(),
            Key::Up | Key::Down => {
                let n = if k == Key::Up { self.con.scelta + 3 } else { self.con.scelta + 1 } % 4;
                self.giu_consegna(cx, Cosa::Scelta(n), Rect::default());
            }
            Key::Enter => self.giu_consegna(cx, Cosa::Salva, Rect::default()),
            // Si ascolta e si annulla come sempre; il resto non tocca ciò che sta sotto.
            Key::Char(' ') => return false,
            Key::Char(c) if m.cmd() && matches!(c.to_ascii_lowercase(), 'z' | 'y') => return false,
            _ => {}
        }
        true
    }

    pub(super) fn giu_consegna(&mut self, cx: &mut Ctx, c: Cosa, r: Rect) {
        if !matches!(c, Cosa::Scrivi(_)) {
            self.firma();
        }
        match c {
            Cosa::Foglio => self.con.scaffale = false,
            Cosa::Fuori => self.chiudi_foglio(),
            Cosa::Cambia => self.con.scaffale ^= true,
            Cosa::Copertina(k) => {
                self.con.scaffale = false;
                if let Some(c) = self.copertine(cx.fs).get(k as usize).cloned() {
                    self.etichetta(|s| s.copertina = c);
                }
            }
            Cosa::Scrivi(autore) => {
                self.firma();
                let t: String = if autore { self.autore(cx).into() } else { self.come_si_chiama().into() };
                self.con.scrive = Some((autore, TextField::new(&t)));
            }
            Cosa::Era(si) => {
                self.fac.era = if si { self.song.senza_carattere() } else { None };
                self.motore.vecchio = true;
            }
            Cosa::Scelta(k) if self.con.fila.is_none() && !self.lavori(k).is_empty() => (self.con.scelta, self.con.esito) = (k, None),
            Cosa::Salva if self.con.fila.is_none() => self.consegna(cx, self.lavori(self.con.scelta)),
            Cosa::Basta => self.con.fila = self.con.dopo.pop_front(),
            Cosa::Ascolta => {
                if let Some(Ok(v)) = &self.con.esito {
                    if let Some(&f) = v.first().filter(|&&f| cx.fs.exists(f)) {
                        self.motore.ferma();
                        cx.reqs.push(Req::Open(f));
                    }
                }
            }
            _ => self.giu_tavola(cx, c, r),
        }
    }

    /// Che cosa dice il bottone che apre il foglio: mentre i file nascono, a che punto sono.
    pub(super) fn bottone_condividi(&mut self, p: &mut Painter, b: &Banco, q: Rect) {
        match &self.con.fila {
            Some(f) => {
                p.rrect(q, 8, b.incavo);
                let pieno = Rect::new(q.x, q.y, ((q.w as f32 * f.fatto()) as i32).max(16), q.h);
                p.rrect(pieno, 8, fade(b.accento, 90));
                p.stroke(q, 8, 1, b.linea);
                p.center_ex(q, b.t[2], "Salvo il brano…", b.ink, Face::Ui, Weight::Regular);
            }
            None => b.bottone(p, q, "Condividi il brano", true),
        }
        self.zone.push((q, Zona::Voce(CONDIVIDI)));
    }

    pub(super) fn foglio(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, area: Rect) {
        if !self.con.foglio {
            return;
        }
        self.dipingi(cx, p);
        // Con poco posto restano le scelte; con pochissima altezza se ne va anche l'onda.
        let largo = area.w >= 800;
        let alto = area.h >= 540;
        let (w, h) = (if largo { 976 } else { 600 }.min(area.w - 24), if alto { 520 } else { 400 }.min(area.h - 12));
        let q = Rect::new(area.cx() - w / 2, area.cy() - h / 2, w, h);
        let mut z = vec![(area, Zona::Dai(Cosa::Fuori)), (q, Zona::Dai(Cosa::Foglio))];
        p.fill(area, rgba(0, if b.notte { 90 } else { 40 }));
        p.shadow(q, 12, 32, 12, rgba(0, 120));
        p.rrect(q, 12, b.carta);
        p.stroke(q, 12, 1, b.forte);
        b.testo(p, Rect::new(q.x + 24, q.y + 8, w - 80, 44), 2, "Condividi il brano", b.ink, true);
        let chiudi = Rect::new(q.r() - 42, q.y + 20, 20, 20);
        let sopra = p.tocco(chiudi) > 0;
        crate::desk::cerchio_chiudi(p, chiudi.cx(), chiudi.cy(), sopra);
        p.nome(chiudi, "Chiudi · Esc");
        z.push((chiudi, Zona::Dai(Cosa::Fuori)));
        let mut r = Rect::new(q.x + 24, q.y + 60, w - 48, q.b() - 24 - q.y - 60);
        if largo {
            let c = Rect::new(r.x, r.y, 320, 320);
            self.a_sinistra(cx, p, b, c, &mut z);
            r = Rect::new(c.r() + 32, r.y, r.r() - c.r() - 32, r.h);
        }
        let mut y = r.y;
        if alto {
            // Si ascolta, com'era e com'è.
            let k = Rect::new(r.x, y, 34, 30);
            p.rrect(k, 8, b.accento);
            draw_sym(p, cx.icons, if self.motore.suona() { Sym::Pause } else { Sym::Play }, k.centered(14, 14), b.su_accento);
            p.nome(k, "Ascolta");
            z.push((k, Zona::Voce(super::SUONA)));
            if self.song.senza_carattere().is_some() {
                let g = Rect::new(k.r() + 12, y, 150, 30);
                let su = self.fac.era.is_none() as usize;
                for (r, si) in b.gruppo(p, cx.icons, g, &[(None, crate::lang::tr("Com'era")), (None, crate::lang::tr("Adesso"))], su).into_iter().zip([true, false]) {
                    z.push((r, Zona::Dai(Cosa::Era(si))));
                }
            }
            let (dice, col) = self.dice_volume(b);
            b.destra(p, Rect::new(k.r() + 170, y, r.r() - k.r() - 170, 30), 1, dice, col);
            let o = Rect::new(r.x, y + 42, r.w, 88);
            self.onda_brano(p, b, o);
            z.push((o, Zona::Volume(o, self.song.end())));
            y = o.b() + 14;
        }
        for (k, (segno, nome, dice)) in SCELTE.into_iter().enumerate() {
            let v = self.lavori(k as u8);
            let (q, su) = (Rect::new(r.x - 12, y, r.w + 24, 52), self.con.scelta == k as u8 && !v.is_empty());
            if su || !v.is_empty() && p.tocco(q) > 0 {
                p.rrect(q, 8, if su { fade(b.accento, 40) } else { b.riga });
            }
            let [c, c2] = if v.is_empty() { [b.ink3; 2] } else { [b.ink, b.ink2] };
            draw_sym(p, cx.icons, segno, Rect::new(r.x, y + 17, 18, 18), c2);
            b.testo(p, Rect::new(r.x + 38, y + 7, r.w - 60, 20), 2, nome, c, su);
            let dice = if v.is_empty() && k == 2 { "Qui non canta nessuno" } else { dice };
            b.testo(p, Rect::new(r.x + 38, y + 27, r.w - 60, 18), 1, dice, c2, false);
            if su {
                draw_sym(p, cx.icons, Sym::Check, Rect::new(r.r() - 16, y + 18, 16, 16), b.ink);
            }
            if !v.is_empty() {
                let peso = grande(v.iter().map(|l| l.byte(&self.song)).sum());
                let peso = if v.len() > 1 { format!("{}, {peso}", quanti(v.len())) } else { peso };
                let pw = p.width_raw(b.t[1], &peso, Face::Ui, Weight::Regular);
                b.vero(p, Rect::new(r.r() - 30 - pw, y, pw + 2, 52), 1, &peso, b.ink3, false);
                z.push((q, Zona::Dai(Cosa::Scelta(k as u8))));
            }
            y += 54;
        }
        // In fondo: si salva, si vede a che punto è, si ascolta.
        let f = Rect::new(r.x, q.b() - 24 - 36, r.w, 36);
        let meta = Rect::new(f.cx() + 6, f.y, f.w / 2 - 6, 36);
        let parole = Rect::new(f.x, f.y, f.w / 2 - 12, 36);
        match (&self.con.fila, &self.con.esito) {
            (Some(l), _) => {
                let fatto = l.fatto();
                p.rrect(Rect::new(parole.x, parole.b() - 9, parole.w, 4), 2, b.linea);
                p.rrect(Rect::new(parole.x, parole.b() - 9, ((parole.w as f32 * fatto) as i32).max(4), 4), 2, b.accento);
                let nome = l.ora.as_ref().map_or("", |o| o.l.nome.rsplit('/').next().unwrap_or_default());
                b.vero(p, Rect::new(parole.x, parole.y, parole.w - 96, 24), 1, nome, b.ink2, false);
                if let Some(s) = l.manca(cx.now_ms) {
                    let sw = p.width_raw(b.t[1], &s, Face::Ui, Weight::Regular);
                    b.vero(p, Rect::new(parole.r() - sw, parole.y, sw + 2, 24), 1, &s, b.ink3, false);
                }
                b.bottone(p, meta, "Lascia stare", false);
                z.push((meta, Zona::Dai(Cosa::Basta)));
            }
            (None, Some(Ok(v))) => {
                draw_sym(p, cx.icons, Sym::Check, Rect::new(parole.x, parole.y + 10, 16, 16), b.accento);
                let nome = match v[..] {
                    [f] if cx.fs.exists(f) => cx.fs.node(f).name.clone(),
                    _ => quanti(v.len()),
                };
                let dice = format!("{nome}: {}", crate::lang::tr("in Musica"));
                b.vero(p, Rect::new(parole.x + 24, parole.y, parole.w - 24, 36), 1, &dice, b.ink2, false);
                b.bottone(p, meta, "Ascolta", true);
                z.push((meta, Zona::Dai(Cosa::Ascolta)));
            }
            (None, e) => {
                if let Some(Err(dice)) = e {
                    b.testo(p, parole, 1, dice, b.ambra, false);
                }
                b.bottone(p, meta, "Salva in Musica", true);
                z.push((meta, Zona::Dai(Cosa::Salva)));
            }
        }
        self.zone.extend(z);
    }

    /// La copertina, il titolo e di chi è; o lo scaffale da cui sceglierne un'altra.
    fn a_sinistra(&mut self, cx: &mut Ctx, p: &mut Painter, b: &Banco, c: Rect, z: &mut Vec<(Rect, Zona)>) {
        if self.con.scaffale {
            for (k, s) in self.copertine(cx.fs).into_iter().enumerate() {
                let q = Rect::new(c.x + 81 * (k as i32 % 4), c.y + 81 * (k as i32 / 4), 77, 77);
                let f = Self::figura(cx, &s, 154);
                p.image(&f, q, 6);
                if s == self.copertina() {
                    p.stroke(q, 6, 2, b.accento);
                }
                z.push((q, Zona::Dai(Cosa::Copertina(k as u8))));
            }
        } else if let Some((_, f)) = &self.con.copertina {
            p.image(f, c, 10);
            z.push((c, Zona::Dai(Cosa::Cambia)));
        }
        let righe = [Rect::new(c.x, c.b() + 14, c.w - 74, 24), Rect::new(c.x, c.b() + 38, c.w, 22)];
        let ms = self.song.ms(self.song.end());
        for (k, r) in righe.into_iter().enumerate() {
            if let Some((_, f)) = self.con.scrive.as_ref().filter(|s| s.0 == (k == 1)) {
                f.draw(p, Rect::new(r.x - 8, r.y - 2, c.w + 8, 28), true, cx.th);
                continue;
            }
            if k == 0 {
                b.vero(p, r, 2, self.come_si_chiama(), b.ink, true);
            } else {
                b.vero(p, r, 1, &format!("{}, {}", self.autore(cx), minuti(ms)), b.ink2, false);
            }
            p.nome(r, ["Cambia il titolo", "Cambia l'autore"][k]);
            z.push((r, Zona::Dai(Cosa::Scrivi(k == 1))));
        }
        if self.con.scrive.as_ref().is_none_or(|s| s.0) {
            let q = Rect::new(c.r() - 70, c.b() + 14, 70, 24);
            let c = if p.tocco(q) > 0 { b.ink } else { b.ink2 };
            b.destra(p, q, 1, if self.con.scaffale { "Lascia" } else { "Cambia" }, c);
            z.push((q, Zona::Dai(Cosa::Cambia)));
        }
    }

    /// Tutto il brano in un'onda: la punta chiara, la forza piena, d'accento fin dove è arrivato l'ascolto.
    pub(super) fn onda_brano(&self, p: &mut Painter, b: &Banco, q: Rect) {
        let (v, fine) = (&self.mx.volume.onda, self.song.end().max(1));
        let n = (self.song.ms(fine) / mixer::ONDA).max(1) as usize;
        let fatto = q.x + (self.testina as i64 * q.w as i64 / fine as i64) as i32;
        // Alto quanto le punte che tornano spesso: un colpo solo non schiaccia tutto il resto.
        let mut punte: Vec<f32> = v.iter().map(|x| x[0]).collect();
        punte.sort_by(f32::total_cmp);
        let max = punte.get(punte.len() * 98 / 100).map_or(1.0, |p| p.max(0.05));
        let y = |a: f32| ((a / max).min(1.0) * q.h as f32 / 2.0) as i32;
        for x in 0..q.w {
            let (da, a) = ((x as usize * n / q.w as usize), ((x as usize + 1) * n).div_ceil(q.w as usize));
            let Some(s) = v.get(da..a.min(v.len())).filter(|s| !s.is_empty()) else { break };
            let punta = y(s.iter().fold(0.0f32, |m, x| m.max(x[0])));
            let forza = y(s.iter().map(|x| x[1]).sum::<f32>() / s.len() as f32);
            let c = if q.x + x <= fatto && self.testina > 0 { b.accento } else { b.ink3 };
            p.fill(Rect::new(q.x + x, q.cy() - punta, 1, 2 * punta + 1), mix(b.carta, c, 110));
            p.fill(Rect::new(q.x + x, q.cy() - forza, 1, 2 * forza + 1), c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use std::{collections::BTreeMap, sync::Mutex};

    static DISCO: Mutex<BTreeMap<String, Vec<u8>>> = Mutex::new(BTreeMap::new());
    static FINTA: Casa = Casa {
        c_e: |n| DISCO.lock().unwrap().contains_key(n),
        scrivi: |n, at, b, _| {
            let mut d = DISCO.lock().unwrap();
            let (f, at) = (d.entry(n.into()).or_default(), at as usize);
            f.resize(f.len().max(at + b.len()), 0);
            f[at..at + b.len()].copy_from_slice(b);
            true
        },
        numero: |n| DISCO.lock().unwrap().keys().position(|k| k == n).unwrap() as u64,
        via: |n| drop(DISCO.lock().unwrap().remove(n)),
    };

    /// Si scrive il titolo, si cambia la copertina, si salva: la canzone è in Musica col suo nome e la sua durata, sul
    /// disco c'è tutta; una seconda volta non prende il posto della prima; una lasciata a metà non resta.
    #[test]
    fn il_brano_esce() {
        set_casa(&FINTA);
        let mut d = crate::Desk::new(1680, 1050, 256);
        d.cfg.dia_facile = true;
        let id = d.open(AppKind::Diapason, None);
        d.app_of(id).unwrap().modello(1, 0);
        d.settle();
        fn io(d: &mut crate::Desk, id: u32) -> &mut Diapason {
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Diapason) }
        }
        fn premi(d: &mut crate::Desk, id: u32, c: Cosa) {
            let z = io(d, id).zone.iter().rev().find(|q| q.1 == Zona::Dai(c)).unwrap_or_else(|| panic!("{c:?} si vede")).0;
            d.click(z.x + 5, z.cy());
        }
        // Quattro battute bastano.
        let s = io(&mut d, id);
        let corto = 4 * s.song.bar();
        s.song.tracks.iter_mut().for_each(|t| t.regions.retain(|r| r.at < corto));
        s.song.tracks.iter_mut().flat_map(|t| &mut t.regions).for_each(|r| r.len = r.len.min(corto - r.at));
        let ms = s.song.ms(s.song.end());
        d.menu_action(CONDIVIDI);
        assert!(io(&mut d, id).lavori(2).is_empty(), "non canta nessuno");
        premi(&mut d, id, Cosa::Scrivi(false));
        d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
        "Sale".chars().for_each(|c| d.key(Key::Char(c), Mods::NONE));
        d.key(Key::Enter, Mods::NONE);
        assert_eq!(io(&mut d, id).song.titolo, "Sale");
        premi(&mut d, id, Cosa::Cambia);
        premi(&mut d, id, Cosa::Copertina(3));
        let s = io(&mut d, id);
        assert_eq!((&*s.song.copertina, s.fatte.len()), ("3", 2));
        let salva = |d: &mut crate::Desk| {
            premi(d, id, Cosa::Salva);
            for _ in 0..20_000 {
                let t = d.now + 16;
                d.tick(t);
                if !unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn App as *const Diapason) }.con.lavora() {
                    break;
                }
            }
            let Some(Ok(v)) = io(d, id).con.esito.clone() else { panic!("{:?}", io(d, id).con.esito) };
            v.into_iter().map(|f| (f, d.fs.path(f).split_once("Mus").unwrap().1.split_once('/').unwrap().1.into())).collect::<Vec<(Id, String)>>()
        };
        let v = salva(&mut d);
        assert_eq!((v.len(), &*v[0].1), (1, "Sale.mp3"));
        let Kind::Audio { title, secs, dati, .. } = &d.fs.node(v[0].0).kind else { panic!("è un brano") };
        assert_eq!((&**title, *secs), ("Sale", (ms + 3000).div_ceil(1000) as u32));
        let c = crate::suono::copertina(dati, 60, 60).expect("la copertina");
        assert_eq!(c.w, 60);
        assert_eq!(DISCO.lock().unwrap()["Sale.mp3"].len() as u64, d.fs.node(v[0].0).size);
        premi(&mut d, id, Cosa::Scelta(0));
        assert_eq!(salva(&mut d)[0].1, "Sale 2.mp3");
        // Le tracce, una per una, nella loro cartella: lunghe uguali.
        premi(&mut d, id, Cosa::Scelta(3));
        let v = salva(&mut d);
        assert_eq!((v.len(), &*v[0].1, &*v[2].1), (3, "Sale, tracce/01 Chitarra.wav", "Sale, tracce/Note.mid"));
        assert_eq!(d.fs.node(v[1].0).size, d.fs.node(v[0].0).size);
        // Le note sono un brano anche per chi le riceve: Musica le suona, Diapason le apre con i suoi strumenti.
        let n = d.fs.node(v[2].0);
        assert!(crate::app::apps_for_file(&n.kind, &n.name).starts_with(&[AppKind::Music, AppKind::Diapason]));
        let a = Diapason::new(&d.fs, Some(v[2].0));
        assert_eq!((a.song.tracks.len(), &*a.song.tracks[0].name, &*a.nome, a.file), (2, "Chitarra", "Note", None));
        let quanti = DISCO.lock().unwrap().len();
        // Lasciata a metà.
        premi(&mut d, id, Cosa::Scelta(1));
        premi(&mut d, id, Cosa::Salva);
        for _ in 0..20 {
            let t = d.now + 16;
            d.tick(t);
        }
        assert!(DISCO.lock().unwrap().contains_key("Sale.wav"));
        premi(&mut d, id, Cosa::Basta);
        assert_eq!(DISCO.lock().unwrap().len(), quanti);
        d.key(Key::Esc, Mods::NONE);
        assert!(!io(&mut d, id).con.foglio);
        // La tavola: tutto il brano con le tracce separate, poi una parte e la sua copia leggera; due consegne in fila.
        d.cfg.dia_facile = false;
        io(&mut d, id).momento = 1;
        premi(&mut d, id, Cosa::Vista(2));
        let s = io(&mut d, id);
        assert_eq!((s.song.tavola.clone(), s.song.markers.is_empty()), (vec![(0, String::new())], false));
        premi(&mut d, id, Cosa::Punto(3, 0));
        premi(&mut d, id, Cosa::Consegna);
        for c in [Cosa::Punto(3, 0), Cosa::Punto(0, 0), Cosa::Punto(0, 1), Cosa::Leggero, Cosa::Consegna] {
            premi(&mut d, id, c);
        }
        let s = io(&mut d, id);
        let parte = s.song.markers[0].name.clone();
        assert_eq!(Song::from_text(&s.song.to_text()).unwrap().tavola, s.song.tavola);
        assert_eq!((s.con.dopo.len(), s.fatte.len()), (1, 6));
        for _ in 0..40_000 {
            let t = d.now + 16;
            d.tick(t);
            if !unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn App as *const Diapason) }.con.lavora() {
                break;
            }
        }
        let disco = DISCO.lock().unwrap();
        for n in ["Sale.wav", "Sale, tracce 2/01 Chitarra.wav", "Sale, tracce 2/02", &format!("Sale, {parte}.wav"), &format!("Sale, {parte}.mp3")] {
            assert!(disco.keys().any(|k| k.starts_with(n)), "{n} {:?}", disco.keys());
        }
    }
}
