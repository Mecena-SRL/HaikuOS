//! L'Indice aperto (docs/manuale-design.md, tavola S3 di `design/banco/indice-grande.html`): una pagina
//! a tutto schermo che nasce dalle isole in basso (`apertura.rs`). Cerca al centro, i Recenti a sinistra,
//! le app negli scaffali della persona, in più pagine se sono tante, Nuovo e Luoghi a destra. Le app si
//! prendono e si portano: tra due, in una cartella, sull'Orizzonte. Dove non ci sta (`indice_ci_sta`)
//! resta l'Indice piccolo.
use super::*;

/// Voci del menu della pagina (3000 e più: numeri del sistema).
const APRI: u16 = 3030;
const SPOSTA: u16 = 3031;
const FISSA_GIU: u16 = 3032;
const FUORI: u16 = 3033;
const RINOMINA: u16 = 3034;
const SCIOGLI: u16 = 3035;
const ORDINE: u16 = 3036;
const ANNULLA: u16 = 3037;
const CESTINO: u16 = 3038;

/// Cella di un'app: 96 per 92, con la tessera da 48.
const CELLA: (i32, i32) = (96, 92);

/// Voce di uno scaffale: un'app o una cartella di app.
#[derive(Clone, Debug, PartialEq)]
pub enum Voce {
    App(AppKind),
    Cartella(String, Vec<AppKind>),
}

/// Uno scaffale dell'Indice, nell'ordine della persona.
#[derive(Clone, Debug, PartialEq)]
pub struct Scaffale {
    pub nome: String,
    pub voci: Vec<Voce>,
}

/// Dove sta un'app o una cartella: scaffale, voce, posto dentro la cartella.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Posto(usize, usize, Option<usize>);

/// Quel che si trascina, o di cui è aperto il menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Preso {
    Voce(Posto),
    Scaffale(usize),
}

/// Dove cadrebbe.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dove {
    /// Nello scaffale, prima della voce.
    Tra(usize, usize),
    /// Sopra un'app o una cartella: si fa la cartella, o ci entra.
    Sopra(usize, usize),
    /// Nella cartella aperta, prima dell'app.
    Dentro(usize),
    /// Nello spazio vuoto in fondo: uno scaffale nuovo.
    Nuovo,
    /// Tra le app fisse dell'Orizzonte.
    Fissa(usize),
    /// Uno scaffale prima di un altro.
    Prima(usize),
    /// Un'app nel Cestino: si disinstalla.
    Cestino,
}

/// Un elemento della pagina.
#[derive(Clone)]
enum El {
    Titolo(&'static str),
    Gruppo(&'static str),
    /// Segno, parole, nota (sotto nei Recenti, in fondo nei risultati), cosa apre.
    Riga(AppIcon, String, String, SearchHit),
    Nome(usize),
    Cella(Posto),
}

#[derive(Default)]
pub(super) struct Aperto {
    /// Cartella aperta: scaffale e voce.
    cartella: Option<(usize, usize)>,
    /// Il nome che si riscrive: di uno scaffale, o della cartella aperta (`None`).
    pub(super) nome: Option<(Option<usize>, ui::TextField)>,
    /// Quanto è scorsa ogni colonna; quella delle app non scorre, volta pagina.
    scorre: [i32; 3],
    /// La pagina di app, e da dove si volta (in 1024esimi di pagina) e quando.
    pag: usize,
    volta: (i32, u32),
    /// A che punto la tiene il puntatore che la trascina.
    tira: Option<i32>,
    /// Un'app portata sul bordo: la pagina che si aprirà, e da quando aspetta.
    bordo: Option<(usize, u32)>,
    /// L'ultimo scatto della rotella: un gesto, una pagina.
    ruota: Option<u32>,
    /// Scelta con le frecce, tra le cose che si aprono.
    fuoco: Option<usize>,
    /// Voce sotto il puntatore, da quando, se il cartellino è già uscito.
    sosta: Option<(Posto, u32, bool)>,
    /// App che si muove con le frecce, e l'ordine di prima.
    sposta: Option<(Posto, Vec<Scaffale>)>,
    /// Per 8 s si può tornare all'ordine di prima: cosa è successo, quando, l'ordine.
    pub(super) prima: Option<(&'static str, u32, Vec<Scaffale>)>,
    /// È aperto un menu della pagina, su questo.
    pub(super) menu: bool,
    di: Option<Preso>,
}

/// Le famiglie: gli scaffali di partenza.
pub fn famiglie() -> Vec<Scaffale> {
    use AppKind::*;
    let s = |nome: &str, v: &[AppKind]| Scaffale { nome: nome.into(), voci: v.iter().map(|&a| Voce::App(a)).collect() };
    let mut v = vec![
        s("Scrivere e file", &[Files, Notes, Editor, Base, Dictionary, Fonts]),
        s("Parlare", &[Mail, Messages, Phone, Browser, Contacts]),
        s("Tempo e strumenti", &[Calendar, Clock, Tools, Passwords]),
        s("Guardare e giocare", &[Photos, Music, Camera, Preview, Studio, Isolata]),
        s("Sistema", &[Settings, About, Disks, Server, Terminal, Officina]),
    ];
    v[0].voci.insert(1, Voce::Cartella("Ufficio".into(), vec![Documents, Griglia, Scena, Calculator]));
    v
}

/// Lo scaffale dove arrivano le app installate, finché non le si sposta.
const INSTALLATE: &str = "Installate";

/// Prima di «Sistema»: si vede senza scorrere anche su uno schermo piccolo.
fn posto_installate(v: &[Scaffale]) -> usize {
    v.iter().position(|s| s.nome == "Sistema").unwrap_or(v.len())
}

/// Un'app nei tavoli salvati: quelle installate con «@» e il loro id, che il numero vale solo fino allo spegnimento.
pub(super) fn segno(a: AppKind) -> String {
    match a {
        AppKind::Pkg(n) => format!("@{}", crate::pacchetti::app(n).map_or(String::new(), |a| a.id)),
        _ => format!("{a:?}"),
    }
}

fn app_di(v: &[Scaffale]) -> Vec<AppKind> {
    v.iter().flat_map(|s| &s.voci).flat_map(|v| match v { Voce::App(a) => core::slice::from_ref(a), Voce::Cartella(_, w) => w }).copied().collect()
}

/// Via le cartelle vuote e gli scaffali vuoti; con un'app sola una cartella si scioglie.
fn pulisci(v: &mut Vec<Scaffale>) {
    for s in v.iter_mut() {
        s.voci.retain(|v| !matches!(v, Voce::Cartella(_, w) if w.is_empty()));
        for v in &mut s.voci {
            if let Voce::Cartella(_, w) = v {
                if let [a] = w[..] {
                    *v = Voce::App(a);
                }
            }
        }
    }
    v.retain(|s| !s.voci.is_empty());
}

/// «10 min fa», «alle 9:40», «ieri», «lunedì», «3 dicembre».
fn quando(t: u32, ora: u32) -> String {
    let tr = crate::lang::tr;
    let (g, og) = (t / 1440, ora / 1440);
    match ora.saturating_sub(t) {
        0 => tr("adesso").into(),
        n @ 1..=59 => format!("{n} {}", tr("min fa")),
        60..=119 => tr("un'ora fa").into(),
        _ if g >= og => format!("{} {}:{:02}", tr("alle"), t / 60 % 24, t % 60),
        _ if g + 1 == og => tr("ieri").into(),
        // Il primo gennaio 2026 (minuto 0) era giovedì.
        _ if g + 7 > og => crate::fs::lower(tr(WEEKDAYS_LONG[(g as usize + 4) % 7])),
        _ => {
            let (d, m, ..) = crate::fs::date_of(t);
            format!("{d} {}", crate::fs::lower(tr(MONTHS_LONG[m as usize % 12])))
        }
    }
}

impl Desk {
    /// Lo schermo regge la pagina? Se no resta l'Indice piccolo.
    pub(super) fn indice_ci_sta(&self) -> bool {
        self.menu_alto() && self.w >= 1000 && self.h >= 600
    }

    /// La pagina è aperta, anche con un suo menu sopra.
    pub(super) fn pagina(&self) -> bool {
        self.overlay == Overlay::Indice || self.ia.menu && self.overlay == Overlay::Context
    }

    /// È aperta tutta: sotto non si vede più niente, i fogli non si disegnano.
    pub(super) fn pagina_piena(&self) -> bool {
        self.pagina() && self.ia_ms() >= apertura::TUTTA
    }

    pub(super) fn ia_apri(&mut self) {
        self.ia = Aperto { prima: self.ia.prima.take(), ..Aperto::default() };
    }

    /// Chiude un menu: se era della pagina si torna lì.
    pub(super) fn chiudi_menu(&mut self) {
        self.overlay = if core::mem::take(&mut self.ia.menu) { Overlay::Indice } else { Overlay::None };
    }

    /// Avviato dalla chiavetta live: aggiunge «Installa HaikuOS» all'Indice.
    pub fn set_live(&mut self) {
        self.live = true;
        self.ia_completa();
    }

    /// Ogni app sta negli scaffali una volta sola: le nuove vanno in fondo a quello della loro famiglia
    /// (o all'ultimo, se la persona l'ha tolto). Quelle installate hanno il loro, e se ne vanno disinstallandole.
    pub(super) fn ia_completa(&mut self) {
        // Un posto tenuto da parte (cartella aperta, app che si muove) può non essere più quello.
        (self.ia.cartella, self.ia.sposta) = (None, None);
        let mie: Vec<AppKind> = self.installate().collect();
        // Le app disinstallate contano come già viste: il loro posto si toglie.
        let mut viste: Vec<AppKind> = app_di(&self.scaffali).into_iter().filter(|a| matches!(a, AppKind::Pkg(_)) && !mie.contains(a)).collect();
        for v in self.scaffali.iter_mut().flat_map(|s| &mut s.voci) {
            if let Voce::App(a) = *v {
                if viste.contains(&a) {
                    *v = Voce::Cartella(String::new(), Vec::new());
                } else {
                    viste.push(a);
                }
            } else if let Voce::Cartella(_, w) = v {
                w.retain(|a| !viste.contains(a) && { viste.push(*a); true });
            }
        }
        pulisci(&mut self.scaffali);
        if self.scaffali.is_empty() {
            self.scaffali = famiglie();
            viste = app_di(&self.scaffali);
        }
        let fam = famiglie();
        for a in app_di(&fam).into_iter().chain(self.live.then_some(AppKind::Setup)).filter(|a| !viste.contains(a)).collect::<Vec<_>>() {
            let casa = fam.iter().find(|s| app_di(core::slice::from_ref(s)).contains(&a)).map_or("Sistema", |s| &s.nome);
            let i = self.scaffali.iter().position(|s| s.nome == casa).unwrap_or(self.scaffali.len() - 1);
            self.scaffali[i].voci.push(Voce::App(a));
        }
        for a in mie.into_iter().filter(|a| !viste.contains(a)) {
            match self.scaffali.iter_mut().find(|s| s.nome == INSTALLATE) {
                Some(s) => s.voci.push(Voce::App(a)),
                None => {
                    let s = Scaffale { nome: INSTALLATE.into(), voci: vec![Voce::App(a)] };
                    self.scaffali.insert(posto_installate(&self.scaffali), s);
                }
            }
        }
    }

    /// L'ordine di partenza: le famiglie, con le app installate per nome.
    fn ia_partenza(&self) -> Vec<Scaffale> {
        let mut v = famiglie();
        v.insert(posto_installate(&v), Scaffale { nome: INSTALLATE.into(), voci: self.installate().map(Voce::App).collect() });
        pulisci(&mut v);
        v
    }

    /// Le righe `scaffale` dei tavoli, solo se l'ordine non è quello di partenza: il nome, poi le voci
    /// tra «|», una cartella come «Nome:App,App».
    pub(super) fn ia_testo(&self) -> String {
        let mut v = self.scaffali.clone();
        v.iter_mut().for_each(|s| s.voci.retain(|v| *v != Voce::App(AppKind::Setup)));
        if v == self.ia_partenza() {
            return String::new();
        }
        let voce = |v: &Voce| match v {
            &Voce::App(a) => format!("|{}", segno(a)),
            Voce::Cartella(n, w) => format!("|{n}:{}", w.iter().map(|&a| segno(a) + ",").collect::<String>()),
        };
        v.iter().map(|s| format!("scaffale {}{}\n", s.nome, s.voci.iter().map(voce).collect::<String>())).collect()
    }

    /// Legge le righe `scaffale` (nessuna = l'ordine di partenza).
    pub(super) fn ia_leggi(&mut self, testo: &str) {
        let tutte = app_di(&self.ia_partenza());
        let app = |s: &str| tutte.iter().copied().find(|&a| segno(a) == s);
        self.scaffali = testo.lines().filter_map(|l| l.strip_prefix("scaffale ")).map(|l| {
            let mut it = l.split('|');
            let nome = it.next().unwrap_or("").into();
            let voci = it.filter_map(|v| match v.split_once(':') {
                Some((n, w)) => Some(Voce::Cartella(n.into(), w.split(',').filter_map(app).collect())),
                None => app(v).map(Voce::App),
            });
            Scaffale { nome, voci: voci.collect() }
        }).collect();
        self.ia_completa();
    }

    /// Le app nell'ordine degli scaffali, per la categoria App dell'Indice piccolo.
    pub(super) fn ia_app(&self) -> Vec<AppKind> {
        app_di(&self.scaffali)
    }

    fn voce(&self, p: Posto) -> Option<Voce> {
        let v = self.scaffali.get(p.0)?.voci.get(p.1)?;
        match (v, p.2) {
            (Voce::Cartella(_, w), Some(d)) => w.get(d).map(|&a| Voce::App(a)),
            _ => Some(v.clone()),
        }
    }

    // ------------------------------------------------------------ geometria

    fn ia_cerca(&self) -> Rect {
        let wk = self.work();
        Rect::new(wk.cx() - 240, 44, 480, 32)
    }

    /// Il segno accanto a «Indice», in alto: torna all'Indice piccolo.
    fn ia_riduci(&self) -> Rect {
        Rect::new(self.nomi_indice + 22, 2, self.th.bar_h - 4, self.th.bar_h - 4)
    }

    /// Le colonne: 0 Recenti, 1 App, 2 Nuovo e Luoghi; 3 i risultati, mentre si scrive.
    pub(super) fn ia_col(&self, k: usize) -> Rect {
        let wk = self.work();
        let w = (((wk.w - 584) / CELLA.0).clamp(4, 7)) * CELLA.0;
        let (x, y, w) = [(wk.x + 36, 96, 248), (wk.cx() - w / 2, 96, w), (wk.r() - 236, 96, 200), (wk.cx() - 240, 88, 480)][k];
        Rect::new(x, y, w, wk.b() - y)
    }

    /// Le cose della pagina, colonna per colonna, con il loro posto (già scorso) e quanto è alta la colonna.
    /// Le app delle altre pagine stanno di lato, una colonna più in là per pagina.
    fn ia_el(&self) -> (Vec<(usize, Rect, El)>, [i32; 4]) {
        let mut v = Vec::new();
        let mut alta = [0; 4];
        let q = self.query.text.trim();
        let mut metti = |k: usize, col: Rect, y: &mut i32, h: i32, e: El| {
            v.push((k, Rect::new(col.x, *y, col.w, h), e));
            *y += h;
            alta[k] = alta[k].max(*y - col.y);
        };
        let riga = self.th.row_h.max(32);
        if !q.is_empty() {
            let (col, mut y, mut g) = (self.ia_col(3), self.ia_col(3).y, "");
            for (ic, t, nota, hit) in self.search_results() {
                if hit.gruppo() != g {
                    g = hit.gruppo();
                    metti(3, col, &mut y, 32, El::Gruppo(g));
                }
                metti(3, col, &mut y, riga, El::Riga(ic, t, nota, hit));
            }
            return (v, alta);
        }
        // Recenti: quando si sono aperti, giorno per giorno.
        let (fs, ora) = (&self.fs, self.now_min());
        let (col, mut g) = (self.ia_col(0), "");
        let mut y = col.y - self.ia.scorre[0];
        metti(0, col, &mut y, 36, El::Titolo("Recenti"));
        for &f in fs.recents.iter().rev() {
            let Some(n) = fs.get(f).filter(|n| !n.is_dir()) else { continue };
            let t = fs.visto(f);
            let gg = match (ora / 1440).saturating_sub(t / 1440) { 0 => "Oggi", 1 => "Ieri", 2..=6 => "Questa settimana", _ => "Prima" };
            if gg != g {
                g = gg;
                metti(0, col, &mut y, 24, El::Gruppo(g));
            }
            let nota = format!("{} · {}", app_predefinita(&n.kind, &n.name, &self.predefinite).name(), quando(t, ora));
            metti(0, col, &mut y, riga + 14, El::Riga(icona_di(fs, f), fs.display_name(f), nota, SearchHit::File(f)));
        }
        // Gli scaffali vanno interi: quello che non ci sta comincia la pagina dopo, uno più lungo di una
        // pagina continua nella dopo, col suo nome.
        let col = self.ia_col(1);
        let (mut y, alto, fondo) = (col.y, col.y + 36, col.b() - 14);
        metti(1, col, &mut y, 36, El::Titolo("App"));
        let n = (col.w / CELLA.0) as usize;
        let mut c = col.offset(-(self.ia.pag as i32) * col.w, 0);
        for (s, sc) in self.scaffali.iter().enumerate() {
            if y > alto && y + 24 + sc.voci.len().div_ceil(n) as i32 * CELLA.1 > fondo {
                (c.x, y) = (c.x + col.w, alto);
            }
            metti(1, c, &mut y, 24, El::Nome(s));
            for i in 0..sc.voci.len() {
                if i % n == 0 && i > 0 && y + CELLA.1 > fondo {
                    (c.x, y) = (c.x + col.w, alto);
                    metti(1, c, &mut y, 24, El::Nome(s));
                }
                let mut yy = y;
                metti(1, Rect::new(c.x + (i % n) as i32 * CELLA.0, col.y, CELLA.0, 0), &mut yy, CELLA.1, El::Cella(Posto(s, i, None)));
                if i % n == n - 1 || i + 1 == sc.voci.len() {
                    y = yy;
                }
            }
        }
        let col = self.ia_col(2);
        let mut y = col.y - self.ia.scorre[2];
        metti(2, col, &mut y, 36, El::Titolo("Nuovo"));
        for (a, t) in NEW_SHEETS.into_iter().chain([(AppKind::Calendar, "Evento"), (AppKind::Contacts, "Contatto")]) {
            metti(2, col, &mut y, riga, El::Riga(a.icon(), t.into(), String::new(), SearchHit::App(a)));
        }
        y += 14;
        metti(2, col, &mut y, 36, El::Titolo("Luoghi"));
        for d in [fs.home, fs.docs, fs.downloads, fs.pictures, fs.music, fs.movies] {
            metti(2, col, &mut y, riga, El::Riga(AppIcon::Folder, fs.display_name(d), String::new(), SearchHit::Place(d)));
        }
        for (k, a) in alta.iter_mut().enumerate().take(3) {
            *a += self.ia.scorre[k] + 8;
        }
        (v, alta)
    }

    /// Gli scaffali di ogni pagina di app.
    fn ia_pagine(&self) -> Vec<Vec<usize>> {
        let (c, mut v) = (self.ia_col(1), Vec::new());
        for (_, r, e) in self.ia_el().0 {
            if let El::Nome(s) = e {
                let k = self.ia_di(r.x, c);
                if v.len() <= k {
                    v.resize(k + 1, Vec::new());
                }
                v[k].push(s);
            }
        }
        v
    }

    /// La pagina di una cosa disegnata in `x`, con `c` la colonna delle app.
    fn ia_di(&self, x: i32, c: Rect) -> usize {
        (self.ia.pag as i32 + (x - c.x).div_euclid(c.w)).max(0) as usize
    }

    /// Le cose della colonna delle app che stanno nella pagina davanti.
    fn ia_qui(&self) -> Vec<(Rect, El)> {
        let c = self.ia_col(1);
        self.ia_el().0.into_iter().filter(|e| e.0 == 1 && e.1.x >= c.x && e.1.x < c.r()).map(|e| (e.1, e.2)).collect()
    }

    /// A che pagina è la colonna adesso, in 1024esimi: si volta in 240 ms.
    fn ia_pos(&self) -> i32 {
        let (da, t0) = self.ia.volta;
        let a = self.ia.pag as i32 * 1024;
        let e = if self.cfg.anim_ms == 0 { 1024 } else { apertura::curva(self.now.wrapping_sub(t0).min(240) as i32, 240) };
        self.ia.tira.unwrap_or(da + (a - da) * e / 1024)
    }

    /// Va alla pagina `n`.
    fn ia_volta(&mut self, n: i32) {
        let n = n.clamp(0, self.ia_pagine().len() as i32 - 1).max(0) as usize;
        let da = self.ia_pos();
        self.ia.tira = None;
        if n != self.ia.pag || da != n as i32 * 1024 {
            (self.ia.volta, self.ia.pag) = ((da, self.now), n);
            (self.ia.fuoco, self.ia.cartella, self.ia.sosta) = (None, None, None);
        }
    }

    /// I pallini delle pagine, al posto di quelli dei tavoli; con una pagina sola niente.
    pub(super) fn ia_pallini(&self) -> Vec<Rect> {
        let n = if self.query.text.trim().is_empty() { self.ia_pagine().len() } else { 0 };
        let (pos, mut x) = (self.ia_pos(), self.w / 2 - (n as i32 * 12 + 6) / 2);
        (0..if n > 1 { n } else { 0 })
            .map(|k| {
                let w = 6 + 12 * (1024 - (k as i32 * 1024 - pos).abs()).max(0) / 1024;
                x += w + 6;
                Rect::new(x - w - 6, self.h - 62, w, 6)
            })
            .collect()
    }

    /// Il pallino sotto il puntatore, che è più grande del segno.
    fn ia_pallino(&self, x: i32, y: i32) -> Option<usize> {
        self.ia_pallini().iter().position(|r| r.inset_xy(-3, -9).contains(x, y))
    }

    /// La cartella aperta, allargata sul posto: la prima app dove stava la cartella.
    fn ia_cartella(&self) -> Option<(Rect, Vec<(Rect, Posto)>)> {
        let (s, i) = self.ia.cartella?;
        let Voce::Cartella(_, w) = self.scaffali.get(s)?.voci.get(i)? else { return None };
        let r = self.ia_el().0.into_iter().find(|e| matches!(e.2, El::Cella(p) if p == Posto(s, i, None)))?.1;
        let n = (w.len() as i32).max(1);
        let cols = n.min(if n > 8 { 5 } else { 4 });
        let (c, h) = (self.ia_col(1), 38 + (n + cols - 1) / cols * CELLA.1 + 6);
        let b = Rect::new((r.x - 6).min(c.r() + 24 - cols * CELLA.0 - 12), (r.y - 38).min(c.b() - h).max(c.y - 8), cols * CELLA.0 + 12, h);
        let v = (0..n).map(|k| (Rect::new(b.x + 6 + k % cols * CELLA.0, b.y + 38 + k / cols * CELLA.1, CELLA.0, CELLA.1), Posto(s, i, Some(k as usize)))).collect();
        Some((b, v))
    }

    /// Dove sta la cella dell'app `a` (o della cartella chiusa che la contiene): per le prove e le anteprime.
    pub fn app_rect(&self, a: AppKind) -> Option<Rect> {
        let cella = |v: Vec<(Rect, Posto)>| {
            v.into_iter().find(|&(_, p)| match self.voce(p) { Some(Voce::App(b)) => a == b, Some(Voce::Cartella(_, w)) => w.contains(&a), None => false }).map(|e| e.0)
        };
        let pagina = self.ia_el().0.into_iter().filter_map(|(_, r, e)| match e { El::Cella(p) => Some((r, p)), _ => None }).collect();
        self.ia_cartella().and_then(|c| cella(c.1)).or_else(|| cella(pagina))
    }

    /// Le cose che si aprono, per il puntatore e per le frecce: della cartella aperta, o della pagina.
    fn ia_bersagli(&self) -> Vec<(usize, Rect, El)> {
        if let Some((_, v)) = self.ia_cartella() {
            return v.into_iter().map(|(r, p)| (1, r, El::Cella(p))).collect();
        }
        let c = self.ia_col(1);
        self.ia_el().0.into_iter().filter(|e| matches!(e.2, El::Riga(..) | El::Cella(_)) && (e.0 != 1 || e.1.x >= c.x && e.1.x < c.r())).collect()
    }

    fn ia_sotto(&self, x: i32, y: i32) -> Option<(usize, Rect, El)> {
        self.ia_bersagli().into_iter().find(|(k, r, _)| r.contains(x, y) && (self.ia.cartella.is_some() || self.ia_col(*k).contains(x, y)))
    }

    /// Dove cadrebbe `che` lasciato in (x, y).
    fn ia_dove(&self, che: Preso, x: i32, y: i32) -> Option<Dove> {
        let el = self.ia_qui();
        let nomi: Vec<(usize, Rect)> = el.iter().filter_map(|(r, e)| match e { El::Nome(s) => Some((*s, *r)), _ => None }).collect();
        let c = self.ia_col(1);
        let nella = x >= c.x - 24 && x < c.r() + 24 && y >= c.y && y < c.b();
        let p = match che {
            Preso::Scaffale(_) => return nella.then(|| Dove::Prima(nomi.iter().find(|n| n.1.y + 60 >= y).map_or(nomi.last().map_or(0, |n| n.0 + 1), |n| n.0))),
            Preso::Voce(p) => p,
        };
        let app = matches!(self.voce(p), Some(Voce::App(_)));
        if app && self.dock_layout().0.iter().any(|(d, r)| *d == DockItem::Trash && r.inset(-6).contains(x, y)) {
            return Some(Dove::Cestino);
        }
        if self.cfg.dock == DockPos::Horizon {
            let (items, isole) = self.horizon_isole();
            if isole[0].inset(-10).contains(x, y) {
                return app.then(|| Dove::Fissa(items.iter().filter(|(d, r)| matches!(d, DockItem::App(_)) && r.cx() < x).count()));
            }
        }
        if let Some((_, v)) = self.ia_cartella().filter(|(b, _)| app && b.contains(x, y)) {
            return Some(Dove::Dentro(v.iter().position(|(r, _)| y < r.b() && x < r.cx()).unwrap_or(v.len())));
        }
        if !nella {
            return None;
        }
        if let Some((r, q)) = el.iter().find_map(|(r, e)| match e { El::Cella(q) if r.contains(x, y) => Some((*r, *q)), _ => None }) {
            if (q.0, q.1) == (p.0, p.1) && p.2.is_none() {
                return None;
            }
            let centro = (x - r.cx()).abs() < 26 && y < r.y + 66;
            return Some(if app && centro { Dove::Sopra(q.0, q.1) } else { Dove::Tra(q.0, q.1 + (x > r.cx()) as usize) });
        }
        if y > el.iter().map(|e| e.0.b()).max().unwrap_or(0) {
            return Some(Dove::Nuovo);
        }
        let &(s, r) = nomi.iter().rev().find(|n| n.1.y <= y)?;
        Some(Dove::Tra(s, if y < r.b() { 0 } else { self.scaffali[s].voci.len() }))
    }

    // ------------------------------------------------------------ gesti

    /// Da ora per 8 s si può annullare.
    fn ia_fatto(&mut self, cosa: &'static str, prima: Vec<Scaffale>) {
        if prima != self.scaffali {
            self.ia.prima = Some((cosa, self.now, prima));
        }
    }

    pub(super) fn ia_annulla(&mut self) {
        if let Some((_, _, v)) = self.ia.prima.take() {
            (self.scaffali, self.ia.cartella, self.ia.nome) = (v, None, None);
            self.ia_completa();
        }
    }

    /// Lascia `che` in `d`. Al posto di prima resta un vuoto (una cartella senza app), che si toglie alla fine:
    /// così gli altri posti non cambiano numero.
    fn ia_posa(&mut self, che: Preso, d: Dove) {
        let prima = self.scaffali.clone();
        let p = match (che, d) {
            (Preso::Scaffale(s), Dove::Prima(t)) => {
                let x = self.scaffali.remove(s);
                self.scaffali.insert((t - (t > s) as usize).min(self.scaffali.len()), x);
                return self.ia_fatto("Scaffale spostato", prima);
            }
            (Preso::Voce(p), _) => p,
            _ => return,
        };
        let Some(voce) = self.voce(p) else { return };
        if let (Voce::App(a), Dove::Fissa(k)) = (&voce, d) {
            let k = k - self.pinned.iter().take(k).filter(|&b| b == a).count();
            self.pinned.retain(|b| b != a);
            self.pinned.insert(k.min(self.pinned.len()), *a);
            return;
        }
        if let (&Voce::App(a), Dove::Cestino) = (&voce, d) {
            return self.ia_butta(a);
        }
        // Il vuoto, poi la voce al posto nuovo.
        if let (Voce::Cartella(_, w), Some(i)) = (&mut self.scaffali[p.0].voci[p.1], p.2) {
            w.remove(i);
        } else {
            self.scaffali[p.0].voci[p.1] = Voce::Cartella(String::new(), Vec::new());
        }
        let mut cosa = "App spostata";
        let mut nuova = None;
        match (d, &voce) {
            (Dove::Tra(s, i), _) => self.scaffali[s].voci.insert(i, voce.clone()),
            (Dove::Nuovo, _) => {
                self.scaffali.push(Scaffale { nome: "Nuovo scaffale".into(), voci: vec![voce.clone()] });
                cosa = "Scaffale nuovo";
            }
            (Dove::Sopra(s, i), &Voce::App(a)) => match &mut self.scaffali[s].voci[i] {
                Voce::Cartella(_, w) => w.push(a),
                v => {
                    let Voce::App(b) = *v else { return };
                    *v = Voce::Cartella("Cartella".into(), vec![b, a]);
                    (cosa, nuova) = ("Cartella fatta", Some(a));
                }
            },
            (Dove::Dentro(i), &Voce::App(a)) => {
                if let Some(Voce::Cartella(_, w)) = self.ia.cartella.and_then(|(s, v)| self.scaffali[s].voci.get_mut(v)) {
                    let i = i - p.2.is_some_and(|k| k < i) as usize;
                    w.insert(i.min(w.len()), a);
                }
            }
            _ => {}
        }
        let dentro = matches!(d, Dove::Dentro(_));
        pulisci(&mut self.scaffali);
        if !dentro {
            self.ia.cartella = None;
        }
        // Il nome di quel che è nato si scrive subito.
        if cosa == "Scaffale nuovo" {
            self.ia_mostra_voce(Posto(self.scaffali.len() - 1, 0, None));
            self.ia_rinomina(Some(self.scaffali.len() - 1));
        } else if let Some(a) = nuova {
            let qui = self.scaffali.iter().enumerate().find_map(|(s, sc)| Some((s, sc.voci.iter().position(|v| matches!(v, Voce::Cartella(_, w) if w.contains(&a)))?)));
            self.ia.cartella = qui;
            self.ia_rinomina(None);
        }
        self.ia_fatto(cosa, prima);
    }

    /// Disinstalla: il suo file va nel Cestino. Quelle del sistema restano, e un avviso dice perché.
    fn ia_butta(&mut self, a: AppKind) {
        let f = match a {
            AppKind::Pkg(n) => crate::pacchetti::file_di(&self.fs, n),
            _ => self.fs.children(self.fs.apps).into_iter().find(|&f| matches!(self.fs.node(f).kind, Kind::App(i) if AppKind::from_index(i) == a)),
        };
        if let Some(f) = f {
            self.butta(f);
        }
    }

    fn ia_rinomina(&mut self, s: Option<usize>) {
        let nome = match (s, self.ia.cartella) {
            (Some(s), _) => self.scaffali[s].nome.clone(),
            (None, Some((s, v))) => match &self.scaffali[s].voci[v] { Voce::Cartella(n, _) => n.clone(), _ => return },
            _ => return,
        };
        let mut t = ui::TextField::new(crate::lang::tr(&nome));
        t.tutto();
        self.ia.nome = Some((s, t));
    }

    /// Prende il nome scritto; vuoto resta quello di prima. «|», «:» e «,» servono alle righe salvate.
    fn ia_nome(&mut self) {
        let Some((s, t)) = self.ia.nome.take() else { return };
        let t: String = t.text.trim().chars().map(|c| if "|:,\n".contains(c) { ' ' } else { c }).take(40).collect();
        let n = match (s, self.ia.cartella) {
            (Some(s), _) => self.scaffali.get_mut(s).map(|s| &mut s.nome),
            (None, Some((s, v))) => match self.scaffali.get_mut(s).and_then(|s| s.voci.get_mut(v)) { Some(Voce::Cartella(n, _)) => Some(n), _ => None },
            _ => None,
        };
        // Un nome di partenza non toccato resta com'era, così segue la lingua.
        if let Some(n) = n.filter(|n| !t.is_empty() && crate::lang::tr(n) != t) {
            *n = t;
        }
    }

    fn ia_vai(&mut self, e: &El) {
        match e {
            El::Riga(.., hit) => self.hit_open(*hit),
            &El::Cella(p) => match self.voce(p) {
                Some(Voce::App(a)) => self.hit_open(SearchHit::App(a)),
                Some(_) => (self.ia.cartella, self.ia.fuoco) = (Some((p.0, p.1)), None),
                None => {}
            },
            _ => {}
        }
    }

    pub(super) fn ia_press(&mut self, x: i32, y: i32) {
        self.ia.sosta = None;
        if self.ia.sposta.is_some() {
            return self.ia_ferma(true);
        }
        if self.ia.nome.is_some() {
            self.ia_nome();
        }
        if self.ia.prima.is_some() && self.annulla_rect().contains(x, y) {
            return self.ia_annulla();
        }
        // Le due barre sono della pagina: i loro segni fanno quel che fanno sempre.
        if y < self.th.bar_h {
            if self.ia_riduci().inset(-2).contains(x, y) {
                self.cfg.launcher_menu = true;
                return self.show_overlay(Overlay::Launcher);
            }
            if let Some(k) = self.bar_hit(x).filter(|&k| k >= 1000 && k != 1002) {
                self.overlay = Overlay::None;
                self.bar_click(k);
            }
            return;
        }
        if let Some(k) = self.ia_pallino(x, y) {
            return self.ia_volta(k as i32);
        }
        if let Some((it, _)) = self.dock_layout().0.into_iter().find(|(_, r)| r.contains(x, y)) {
            self.overlay = Overlay::None;
            if it != DockItem::Launchpad {
                self.dock_click(it);
            }
            return;
        }
        if let Some((k, r, e)) = self.ia_sotto(x, y) {
            match e {
                El::Cella(p) => self.drag = Drag::Indice { che: Preso::Voce(p), x, y, moving: false },
                _ => self.ia_vai(&e),
            }
            let _ = (k, r);
            return;
        }
        if let Some((b, _)) = self.ia_cartella() {
            if !b.contains(x, y) {
                self.ia.cartella = None;
            } else if y < b.y + 38 {
                self.ia_rinomina(None);
            }
            return;
        }
        if let Some(s) = self.ia_nome_sotto(x, y) {
            self.drag = Drag::Indice { che: Preso::Scaffale(s), x, y, moving: false };
        } else if self.ia_pallini().len() > 1 && !self.ia_cerca().contains(x, y) {
            self.drag = Drag::Pagina { x, da: self.ia_pos(), t0: self.now, moving: false };
        }
    }

    /// La pagina di app segue il puntatore che la trascina; oltre i capi fa resistenza.
    pub(super) fn ia_tira(&mut self, x0: i32, da: i32, x: i32) {
        let n = (self.ia_pagine().len() as i32 - 1) * 1024;
        let p = da + (x0 - x) * 1024 / self.ia_col(1).w;
        self.ia.tira = Some(if p < 0 { p / 4 } else if p > n { n + (p - n) / 4 } else { p });
        (self.scene_ok, self.ia.sosta) = (false, None);
    }

    /// Lasciata: con un gesto svelto volta, se no va alla più vicina.
    pub(super) fn ia_lascia(&mut self, da: i32, t0: u32) {
        let p = self.ia_pos();
        let svelto = (p - da).abs() * 1000 / 1024 > self.now.wrapping_sub(t0).min(5000) as i32 * 6 / 10;
        self.ia_volta(if svelto { (da + 512) / 1024 + (p - da).signum() } else { (p + 512).max(0) / 1024 });
    }

    fn ia_nome_sotto(&self, x: i32, y: i32) -> Option<usize> {
        self.ia_qui().into_iter().find_map(|(r, e)| match e { El::Nome(s) if r.contains(x, y) => Some(s), _ => None })
    }

    pub(super) fn ia_release(&mut self, che: Preso, moving: bool, x: i32, y: i32) {
        match che {
            _ if moving => {
                if let Some(d) = self.ia_dove(che, x, y) {
                    self.ia_posa(che, d);
                }
            }
            Preso::Voce(p) => self.ia_vai(&El::Cella(p)),
            Preso::Scaffale(s) => self.ia_rinomina(Some(s)),
        }
    }

    /// Il puntatore passa: ritorna vero se cambia la cosa sotto (e la pagina si ridisegna).
    pub(super) fn ia_passa(&mut self, prima: (i32, i32), x: i32, y: i32) -> bool {
        let (a, b) = (self.ia_sotto(prima.0, prima.1).map(|e| e.1), self.ia_sotto(x, y));
        let r = b.as_ref().map(|e| e.1);
        if a != r {
            self.ia.sosta = b.and_then(|e| match e.2 { El::Cella(p) => Some((p, self.now, false)), _ => None });
        }
        a != r || y < self.th.bar_h + 2 || prima.1 < self.th.bar_h + 2 || y > self.h - 72 || prima.1 > self.h - 72 || self.ia_cerca().inset(-4).contains(x, y) || self.ia_cartella().is_some()
    }

    /// La pagina si volta, il cartellino dell'app esce dopo 0,8 s di sosta, «Annulla» sta 8 s. Vero se si
    /// ridisegna.
    pub(super) fn ia_tick(&mut self) -> bool {
        let now = self.now;
        // Un'app ferma 0,8 s sul bordo della colonna, o su un pallino, volta pagina.
        let c = self.ia_col(1);
        let verso = match self.drag {
            Drag::Indice { moving: true, .. } if self.my >= c.y => self.ia_pallino(self.mx, self.my).or_else(|| {
                let v = if (c.x - 40..c.x + 12).contains(&self.mx) { -1 } else if (c.r() - 12..c.r() + 40).contains(&self.mx) { 1 } else { return None };
                usize::try_from(self.ia.pag as i32 + v).ok().filter(|&n| n < self.ia_pagine().len())
            }),
            _ => None,
        }.filter(|&n| n != self.ia.pag);
        match (verso, self.ia.bordo) {
            (Some(n), Some((m, t))) if n == m => {
                if now.wrapping_sub(t) >= 800 {
                    self.ia.bordo = None;
                    self.ia_volta(n as i32);
                }
            }
            _ => self.ia.bordo = verso.map(|n| (n, now)),
        }
        if self.ia.tira.is_none() && self.ia_pos() != self.ia.pag as i32 * 1024 {
            self.scene_ok = false;
            return true;
        } else if self.ia.tira.is_none() {
            self.ia.volta.0 = self.ia.pag as i32 * 1024;
        }
        let via = self.ia.prima.as_ref().is_some_and(|p| now.wrapping_sub(p.1) >= 8000);
        if via {
            self.ia.prima = None;
        }
        match &mut self.ia.sosta {
            Some((_, t, f @ false)) if now.wrapping_sub(*t) >= 800 => *f = true,
            _ => return via,
        }
        true
    }

    pub(super) fn ia_wheel(&mut self, d: i32) {
        if !self.query.text.is_empty() {
            let n = self.search_results().len() as i32;
            self.search_sel = (self.search_sel as i32 - d.signum()).clamp(0, (n - 1).max(0)) as usize;
            return;
        }
        // I Recenti e i Luoghi scorrono se sono più lunghi della colonna; dal resto si volta pagina.
        let alta = self.ia_el().1;
        if let Some(k) = [0, 2].into_iter().find(|&k| alta[k] > self.ia_col(k).h && self.ia_col(k).contains(self.mx, self.my)) {
            self.ia.scorre[k] = (self.ia.scorre[k] - d * 16).clamp(0, alta[k] - self.ia_col(k).h);
        } else if self.ia.ruota.replace(self.now).is_none_or(|t| self.now.wrapping_sub(t) > 160) {
            self.ia_volta(self.ia.pag as i32 - d.signum());
        }
    }

    /// Finisce lo spostamento con le frecce: lo tiene, o torna com'era.
    fn ia_ferma(&mut self, tieni: bool) {
        let Some((_, prima)) = self.ia.sposta.take() else { return };
        if tieni {
            pulisci(&mut self.scaffali);
            self.ia_fatto("App spostata", prima);
        } else {
            self.scaffali = prima;
        }
    }

    /// Una freccia muove la voce presa: di un posto, o nello scaffale sopra e sotto.
    fn ia_muovi(&mut self, k: Key) {
        let Some((p, _)) = &mut self.ia.sposta else { return };
        let (s, v) = (p.0, p.1);
        let n = self.scaffali.len();
        match k {
            Key::Left if v > 0 => (p.1 = v - 1, self.scaffali[s].voci.swap(v, v - 1)).0,
            Key::Right if v + 1 < self.scaffali[s].voci.len() => (p.1 = v + 1, self.scaffali[s].voci.swap(v, v + 1)).0,
            Key::Up | Key::Down if (k == Key::Up && s > 0) || (k == Key::Down && s + 1 < n) => {
                let t = if k == Key::Up { s - 1 } else { s + 1 };
                let x = self.scaffali[s].voci.remove(v);
                let i = v.min(self.scaffali[t].voci.len());
                self.scaffali[t].voci.insert(i, x);
                *p = Posto(t, i, None);
            }
            _ => {}
        }
        let p = *p;
        self.ia_mostra_voce(p);
    }

    /// Volta alla pagina dove sta la voce `p`.
    fn ia_mostra_voce(&mut self, p: Posto) {
        if let Some(r) = self.ia_el().0.into_iter().find_map(|e| matches!(e.2, El::Cella(q) if q == p).then_some(e.1)) {
            self.ia_volta(self.ia_di(r.x, self.ia_col(1)) as i32);
        }
    }

    /// Scorre la colonna `k` quanto basta a vedere `r`.
    fn ia_mostra(&mut self, k: usize, r: Rect) {
        let c = self.ia_col(k.min(2));
        if matches!(k, 0 | 2) {
            self.ia.scorre[k] = (self.ia.scorre[k] + (r.y - 60 - c.y).min(0) + (r.b() + 8 - c.b()).max(0)).max(0);
        }
    }

    pub(super) fn ia_key(&mut self, k: Key, m: Mods) {
        let freccia = matches!(k, Key::Left | Key::Right | Key::Up | Key::Down);
        self.ia.sosta = None;
        if self.ia.sposta.is_some() {
            match k {
                _ if freccia => self.ia_muovi(k),
                Key::Enter => self.ia_ferma(true),
                Key::Esc => self.ia_ferma(false),
                _ => {}
            }
            return;
        }
        if let Some((_, t)) = &mut self.ia.nome {
            match k {
                Key::Enter => self.ia_nome(),
                Key::Esc => self.ia.nome = None,
                _ => _ = t.key(k, m),
            }
            return;
        }
        let cerca = !self.query.text.is_empty();
        match k {
            Key::Esc if !matches!(self.drag, Drag::None) => {
                self.drag = Drag::None;
                self.ia_volta(self.ia.pag as i32);
            }
            Key::Esc if cerca => self.query.set(""),
            Key::Esc if self.ia.cartella.is_some() => (self.ia.cartella, self.ia.fuoco) = (None, None),
            Key::Esc => self.overlay = Overlay::None,
            Key::Char('z') if m.cmd() && !cerca => self.ia_annulla(),
            Key::Up | Key::Down if cerca => {
                let n = self.search_results().len();
                self.search_sel = if k == Key::Up { self.search_sel.saturating_sub(1) } else { (self.search_sel + 1).min(n.saturating_sub(1)) };
            }
            Key::Enter if cerca => {
                if let Some(&(.., hit)) = self.search_results().get(self.search_sel) {
                    self.hit_open(hit);
                }
            }
            Key::Enter => {
                if let Some((.., e)) = self.ia.fuoco.and_then(|i| self.ia_bersagli().into_iter().nth(i)) {
                    self.ia_vai(&e);
                }
            }
            Key::PgUp | Key::PgDn if !cerca => self.ia_volta(self.ia.pag as i32 + if k == Key::PgDn { 1 } else { -1 }),
            _ if freccia && !cerca => {
                // La prima freccia sceglie la prima app; le altre la cosa più vicina da quella parte.
                let v = self.ia_bersagli();
                let su_giu = matches!(k, Key::Up | Key::Down);
                // Oltre l'ultima riga di app (o la prima) c'è un'altra pagina.
                if let Some(&(1, c, _)) = self.ia.fuoco.and_then(|i| v.get(i)).filter(|_| su_giu && self.ia.cartella.is_none()) {
                    let giu = k == Key::Down;
                    if !v.iter().any(|e| e.0 == 1 && if giu { e.1.y > c.y } else { e.1.y < c.y }) {
                        let pag = self.ia.pag;
                        self.ia_volta(pag as i32 + if giu { 1 } else { -1 });
                        if self.ia.pag != pag {
                            let v = self.ia_bersagli();
                            self.ia.fuoco = if giu { v.iter().position(|e| e.0 == 1) } else { v.iter().rposition(|e| e.0 == 1) };
                        }
                        return;
                    }
                }
                let i = match self.ia.fuoco.and_then(|i| v.get(i)) {
                    None => v.iter().position(|e| e.0 == 1),
                    Some(&(q, c, _)) => v.iter().enumerate().filter(|e| !su_giu || e.1 .0 == q).filter_map(|(j, &(_, r, _))| {
                        let (avanti, lato) = match k {
                            Key::Left => (c.x - r.x, (r.cy() - c.cy()).abs()),
                            Key::Right => (r.x - c.x, (r.cy() - c.cy()).abs()),
                            Key::Up => (c.y - r.y, (r.cx() - c.cx()).abs()),
                            _ => (r.y - c.y, (r.cx() - c.cx()).abs()),
                        };
                        (avanti > 0).then_some((avanti + lato * 4, j))
                    }).min().map(|b| b.1).or(self.ia.fuoco),
                };
                self.ia.fuoco = i;
                if let Some((k, r)) = i.map(|i| (v[i].0, v[i].1)).filter(|_| self.ia.cartella.is_none()) {
                    self.ia_mostra(k, r);
                }
            }
            _ => {
                if self.query.key(k, m) {
                    (self.search_sel, self.ia.fuoco, self.ia.cartella) = (0, None, None);
                }
            }
        }
    }

    // ------------------------------------------------------------ menu

    /// Il punto da cui il tasto Menu apre la lista: la cosa scelta con le frecce, o il puntatore.
    pub(super) fn ia_ancora(&self) -> (i32, i32) {
        self.ia.fuoco.and_then(|i| self.ia_bersagli().into_iter().nth(i)).map_or((self.mx, self.my), |e| (e.1.cx(), e.1.cy()))
    }

    /// Tasto destro sulla pagina: le voci dell'app, della cartella, dello scaffale o della pagina.
    pub(super) fn ia_voci(&mut self, x: i32, y: i32) -> Vec<MenuItem> {
        let voce = |l: &str, k: &'static str, id: u16, s: Sym| MenuItem::new(l, k, id).sym(s);
        self.ia.di = None;
        let mut v = match self.ia_sotto(x, y) {
            Some((_, _, El::Cella(p))) => {
                self.ia.di = Some(Preso::Voce(p));
                match self.voce(p) {
                    Some(Voce::App(a)) => {
                        let giu = self.pinned.contains(&a);
                        let mut v = vec![voce("Apri", "Invio", APRI, Sym::OpenWith), MenuItem::sep()];
                        if p.2.is_some() {
                            v.push(voce("Togli dalla cartella", "", FUORI, Sym::Folder));
                        } else {
                            v.push(voce("Sposta", "", SPOSTA, Sym::Grid));
                        }
                        v.push(voce(if giu { "Togli dall'Orizzonte" } else { "Fissa sull'Orizzonte" }, "", FISSA_GIU, Sym::Dock));
                        if matches!(a, AppKind::Pkg(_)) {
                            v.push(MenuItem::sep());
                            v.push(voce("Sposta nel Cestino", "", CESTINO, Sym::Trash).enabled(!self.fs.sola_lettura));
                        }
                        v
                    }
                    _ => vec![voce("Apri", "Invio", APRI, Sym::Folder), MenuItem::sep(), voce("Rinomina", "", RINOMINA, Sym::Rename), voce("Sposta", "", SPOSTA, Sym::Grid), voce("Sciogli la cartella", "", SCIOGLI, Sym::Split)],
                }
            }
            Some(_) => return Vec::new(),
            None => match self.ia_nome_sotto(x, y) {
                Some(s) => {
                    self.ia.di = Some(Preso::Scaffale(s));
                    vec![voce("Rinomina", "", RINOMINA, Sym::Rename)]
                }
                None => vec![voce("Rimetti in ordine", "", ORDINE, Sym::Grid).enabled(!self.ia_testo().is_empty())],
            },
        };
        if self.ia.prima.is_some() {
            v.push(MenuItem::sep());
            v.push(voce("Annulla", "Ctrl Z", ANNULLA, Sym::Undo));
        }
        v
    }

    /// Una voce del menu della pagina. Falso se non è sua: allora la pagina si chiude.
    pub(super) fn ia_comando(&mut self, id: u16) -> bool {
        let p = match self.ia.di { Some(Preso::Voce(p)) => Some(p), _ => None };
        let prima = self.scaffali.clone();
        match (id, p) {
            (APRI, Some(p)) => self.ia_vai(&El::Cella(p)),
            (SPOSTA, Some(p)) => self.ia.sposta = Some((p, prima)),
            (FISSA_GIU, Some(p)) => {
                if let Some(Voce::App(a)) = self.voce(p) {
                    if self.pinned.contains(&a) { self.pinned.retain(|b| *b != a) } else { self.pinned.push(a) }
                }
            }
            (CESTINO, Some(p)) => {
                if let Some(Voce::App(a)) = self.voce(p) {
                    self.ia_butta(a);
                }
            }
            (FUORI, Some(p)) => self.ia_posa(Preso::Voce(p), Dove::Tra(p.0, p.1 + 1)),
            (RINOMINA, Some(p)) => {
                self.ia.cartella = Some((p.0, p.1));
                self.ia_rinomina(None);
            }
            (RINOMINA, None) => {
                if let Some(Preso::Scaffale(s)) = self.ia.di {
                    self.ia_rinomina(Some(s));
                }
            }
            (SCIOGLI, Some(p)) => {
                if let Some(Voce::Cartella(_, w)) = self.voce(p) {
                    self.scaffali[p.0].voci.splice(p.1..=p.1, w.into_iter().map(Voce::App));
                    self.ia_fatto("Cartella sciolta", prima);
                }
            }
            (ORDINE, _) => {
                self.scaffali = famiglie();
                self.ia_completa();
                self.ia_fatto("App rimesse in ordine", prima);
            }
            (ANNULLA, _) => self.ia_annulla(),
            _ => return false,
        }
        true
    }

    /// Cosa legge il lettore di schermo.
    pub(super) fn ia_parla(&self) -> String {
        let tr = crate::lang::tr;
        if !self.query.text.trim().is_empty() {
            return self.search_results().get(self.search_sel).map_or_else(|| tr("Nessun risultato").into(), |h| format!("{}. {}", tr(&h.1), tr(&h.2)));
        }
        let di = |p: Posto| match self.voce(p) {
            Some(Voce::App(a)) => format!("{}. {}", a.name(), tr(app_desc(a))),
            Some(Voce::Cartella(n, w)) => format!("{}, {}. {} {}", tr("Cartella"), tr(&n), w.len(), tr("app")),
            None => String::new(),
        };
        if let Some((p, _)) = &self.ia.sposta {
            return format!("{}. {}, {}", di(*p), tr(&self.scaffali[p.0].nome), p.1 + 1);
        }
        match self.ia.fuoco.and_then(|i| self.ia_bersagli().into_iter().nth(i)) {
            Some((_, _, El::Cella(p))) => di(p),
            Some((_, _, El::Riga(_, t, n, _))) => format!("{}. {}", tr(&t), n),
            _ => match self.ia_pagine() {
                v if v.len() > 1 => format!("{} {} {} {}. {}", tr("Pagina"), self.ia.pag + 1, tr("di"), v.len(), v[self.ia.pag].iter().map(|&s| tr(&self.scaffali[s].nome)).collect::<Vec<_>>().join(", ")),
                _ => tr("Indice").into(),
            },
        }
    }

    // ------------------------------------------------------------ disegno

    /// Il posto della barretta d'inchiostro «fatto · Annulla», in basso al centro.
    pub(super) fn annulla_rect(&self) -> Rect {
        let wk = self.work();
        let (w, h) = (self.th.fs * 20, self.th.row_h + 6);
        Rect::new(wk.x + (wk.w - w) / 2, wk.b() - h - 10, w, h)
    }

    pub(super) fn paint_annulla(&self, p: &mut Painter, r: Rect, cosa: &str) {
        // Etichetta d'inchiostro con le parole della carta: si legge su tutto, senza alone.
        let th = self.th;
        p.rrect(r, r.h / 2, th.text);
        let y = r.y + (r.h - th.fs * 5 / 4) / 2;
        p.text(r.x + r.h / 2, y, th.fs, cosa, fade(th.window, 200));
        let a = crate::lang::tr("Annulla");
        let aw = p.text_w_ex(th.fs, a, crate::text::Face::Ui, Weight::Bold);
        p.text_b(r.r() - r.h / 2 - aw, y, th.fs, a, th.window);
    }

    /// A sinistra nella barra in alto: «Indice» e il segno che torna al piccolo.
    pub(super) fn paint_testa_indice(&mut self, p: &mut Painter, si: i32) {
        p.opacity = si as u32;
        let (th, bh) = (self.th, self.th.bar_h);
        self.nomi_indice = p.text_b(16, (bh - th.fs * 5 / 4) / 2, th.fs, "Indice", th.text);
        let r = self.ia_riduci();
        let c = self.pillola(p, r, false, Tinta { fg: th.text2, ..Tinta::carta(&th) });
        draw_sym(p, &mut self.icons, Sym::ExitFull, r.centered(14, 14), c);
        p.opacity = 255;
        if r.contains(self.mx, self.my) && self.pagina_piena() {
            self.paint_tip(p, (r, crate::lang::tr("Indice piccolo").into()));
        }
    }

    /// I colori con cui si scrive sulla pagina: sul vetro solo inchiostro pieno, niente grigi né luce.
    fn ia_tema(&self) -> Theme {
        let mut th = self.th;
        if self.ia_vetro() {
            (th.text2, th.text3, th.accent) = (th.text, th.text, th.text);
        }
        th
    }

    /// La pagina all'istante in cui è: le carte, poi l'inchiostro dove sono già arrivate.
    pub(super) fn paint_indice(&mut self, p: &mut Painter) {
        let (th, tv, vetro, apre) = (self.th, self.ia_tema(), self.ia_vetro(), self.ia_apre());
        let ferma = apre.t >= apertura::TUTTA;
        self.paint_carte(p, &apre);
        let (cerca, si) = apre.cerca(self.ia_cerca());
        let mut canc = None;
        if si > 0 {
            p.opacity = si as u32;
            // La casella è di carta anche sul vetro.
            let mut tc = th;
            if vetro {
                (tc.toolbar, tc.text3) = (th.window, mix(th.window, th.text, 163));
            }
            if cerca.w < 80 {
                p.rrect(cerca, cerca.h / 2, ui::incavo(&tc));
                draw_sym(p, &mut self.icons, Sym::Search, cerca.centered(15, 15), th.text2);
            } else {
                canc = ui::search_field(p, &mut self.icons, cerca, &self.query, !self.query.text.is_empty() && ferma, "Cerca app, file e comandi", "", (self.mx, self.my), &tc);
            }
            p.opacity = 255;
        }
        let (el, alta) = self.ia_el();
        let (app, giro) = (self.ia_col(1), self.ia.pag as i32 * 1024 - self.ia_pos());
        let q = crate::fs::lower(self.query.text.trim());
        let fuoco = self.ia.fuoco.and_then(|i| self.ia_bersagli().get(i).map(|e| e.1));
        let sotto = if matches!(self.drag, Drag::Indice { moving: true, .. }) || self.ia.menu { None } else { self.ia_sotto(self.mx, self.my).map(|e| e.1) };
        let preso = match self.drag { Drag::Indice { che, moving: true, .. } => Some(che), _ => None };
        let dove = preso.and_then(|c| self.ia_dove(c, self.mx, self.my));
        let mut n = 0;
        for (k, r, e) in &el {
            let (mut r, col) = (*r, self.ia_col(*k));
            // Le app si spostano con la loro pagina e si spengono vicino al bordo della colonna.
            let mut si = 255;
            if *k == 1 && !matches!(e, El::Titolo(_)) {
                r.x += giro * app.w / 1024;
                si = 255 - (app.x - r.x).max(r.x + r.w.min(CELLA.0) - app.r()).max(0) * 4;
            }
            let (posato, giu) = apre.inchiostro(r, if matches!(e, El::Cella(_)) { 16 } else { 8 });
            si = si.max(0) * posato / 255;
            if r.b() <= col.y || r.y >= col.b() || si == 0 {
                n += matches!(e, El::Riga(..)) as usize;
                continue;
            }
            let oc = p.clip_to(Rect::new(0, col.y, self.w, col.h));
            let oy = p.oy;
            p.oy += p.d(giu);
            p.opacity = si as u32;
            // Titoli e nomi degli scaffali sul bordo della prima tessera.
            let pad = if *k == 1 { 24 } else { 12 };
            match e {
                El::Titolo(t) => _ = p.text_b(r.x + pad, r.y + 10, 15, t, th.text),
                El::Gruppo(t) => ui::occhiello(p, r.x + pad, r.b() - 16, r.w - pad, crate::lang::tr(t), &tv),
                El::Nome(s) => match &self.ia.nome {
                    Some((Some(i), t)) if i == s => t.campo(p, Rect::new(r.x + 12, r.y - 2, 240, 28), "", false, true, &th),
                    _ => {
                        let c = if preso == Some(Preso::Scaffale(*s)) { th.text3 } else { tv.accent };
                        p.text_fit(r.x + pad, r.b() - 16, th.fs_small, &crate::lang::tr(&self.scaffali[*s].nome).to_uppercase(), c, r.w - pad, Weight::Bold);
                    }
                },
                El::Riga(ic, t, nota, hit) => {
                    let scelta = *k == 3 && n == self.search_sel;
                    n += 1;
                    let c = ui::riga(p, r, scelta, sotto == Some(r), &th);
                    if fuoco == Some(r) {
                        p.stroke(r.inset(-1), 16, 2, th.accent);
                    }
                    let due = r.h > th.row_h.max(32);
                    let g = if due { 32 } else { 28 };
                    let ir = Rect::new(r.x + 8, r.y + (r.h - g) / 2, g, g);
                    draw_app(p, &mut self.icons, *ic, ir);
                    let x = ir.r() + 8;
                    if due {
                        p.text_fit(x, r.y + 7, th.fs, t, c, r.r() - x - 8, Weight::Regular);
                        p.text_fit(x, r.y + 9 + th.fs * 5 / 4, th.fs_small, nota, if scelta { c } else { tv.text2 }, r.r() - x - 8, Weight::Regular);
                    } else {
                        let nota = match hit { _ if scelta => "Invio", SearchHit::App(a) if *k == 3 => app_desc(*a), _ => nota };
                        let nw = p.text_w(th.fs_small, nota).min(r.w / 2);
                        p.text_fit(r.r() - 12 - nw, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, nota, if scelta { c } else { tv.text3 }, nw, Weight::Regular);
                        ui::trovato(p, x, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, t, &q, c, r.r() - 24 - nw - x);
                    }
                }
                El::Cella(q) => {
                    if preso == Some(Preso::Voce(*q)) {
                        p.opacity = 90;
                    }
                    let mossa = self.ia.sposta.as_ref().is_some_and(|s| s.0 == *q);
                    let anello = mossa || dove == Some(Dove::Sopra(q.0, q.1));
                    self.paint_cella(p, r, *q, sotto == Some(r), anello);
                    if fuoco == Some(r) && !mossa {
                        p.stroke(r.inset(2), 14, 2, th.accent);
                    }
                }
            }
            (p.opacity, p.oy) = (255, oy);
            p.restore(oc);
        }
        if !ferma && self.ia_cartella().is_none() {
            return;
        }
        if el.is_empty() {
            let r = self.ia_col(3);
            p.text_center(Rect::new(r.x, r.y + 24, r.w, 32), th.fs, "Nessun risultato", tv.text2, Weight::Regular);
        }
        for k in [0, 2] {
            if self.query.text.is_empty() && self.ia_col(k).inset_xy(-6, 0).contains(self.mx, self.my) {
                ui::scrollbar(p, self.ia_col(k).inset_xy(-8, 0), alta[k], self.ia_col(k).h, self.ia.scorre[k], &th);
            }
        }
        // La cartella aperta: carta con la curva 20 e il nome sopra; il resto non si muove.
        if let Some((b, v)) = self.ia_cartella() {
            let vista = ((apre.t - 300) * 255 / 120).clamp(0, 255) as u32;
            p.opacity = vista;
            self.paper(p, b, 20);
            let nome = match self.voce(Posto(v[0].1 .0, v[0].1 .1, None)) { Some(Voce::Cartella(n, _)) => n, _ => String::new() };
            match &self.ia.nome {
                Some((None, t)) => t.campo(p, Rect::new(b.x + 8, b.y + 6, b.w - 16, 28), "", false, true, &th),
                _ => _ = p.text_fit(b.x + 18, b.y + 11, th.fs, crate::lang::tr(&nome), th.text, b.w - 36, Weight::Bold),
            }
            for (r, q) in v {
                if preso == Some(Preso::Voce(q)) {
                    p.opacity = 90;
                }
                self.paint_cella(p, r, q, sotto == Some(r), false);
                if fuoco == Some(r) {
                    p.stroke(r.inset(2), 14, 2, th.accent);
                }
                p.opacity = vista;
            }
            p.opacity = 255;
        }
        if !ferma {
            return;
        }
        if let Some((r, t)) = canc.filter(|x| x.contains(self.mx, self.my)).map(|x| (x, fogli::cancella())) {
            self.paint_tip(p, (r, t));
        }
        if let Some((q, _, true)) = self.ia.sosta.filter(|_| preso.is_none() && !self.ia.menu) {
            if let (Some(Voce::App(a)), Some(r)) = (self.voce(q), sotto) {
                self.paint_tip(p, (Rect::new(r.x, r.y, r.w, r.h - 8), crate::lang::tr(app_desc(a)).into()));
            }
        }
        if let Some(r) = self.ia.sposta.as_ref().and_then(|(q, _)| el.iter().find(|e| matches!(e.2, El::Cella(p) if p == *q)).map(|e| e.1)) {
            self.paint_tip(p, (Rect::new(r.x, r.y, r.w, r.h - 8), crate::lang::tr("Frecce per spostare, Invio per lasciare").into()));
        }
        if let Some((cosa, ..)) = self.ia.prima {
            self.paint_annulla(p, self.annulla_rect(), cosa);
        }
        // Un pallino dice quali scaffali ci sono in quella pagina.
        if let Some(k) = self.ia_pallino(self.mx, self.my).filter(|_| preso.is_none() && !self.ia.menu) {
            let nomi: Vec<&str> = self.ia_pagine()[k].iter().map(|&s| crate::lang::tr(&self.scaffali[s].nome)).collect();
            // Sopra il pallino: sotto ci sono i nomi dei fogli.
            let r = self.ia_pallini()[k];
            self.paint_tip(p, (Rect::new(r.x, r.y, r.w, self.h - r.y), nomi.join(" · ")));
        }
    }

    /// Quel che si trascina, sopra tutto: la tessera (o il nome) sotto il puntatore, la riga di luce o
    /// l'etichetta di dove andrebbe.
    pub(super) fn paint_preso(&mut self, p: &mut Painter) {
        let Drag::Indice { che, moving: true, .. } = self.drag else { return };
        let (th, x, y) = (self.th, self.mx, self.my);
        let el = self.ia_qui();
        let dove = self.ia_dove(che, x, y);
        match che {
            // Sulle app fisse un gettone, altrove la cella alzata sulla carta.
            Preso::Voce(q) => {
                let app = match self.voce(q) { Some(Voce::App(a)) => Some(a), _ => None };
                if let Some(a) = app.filter(|_| matches!(dove, Some(Dove::Fissa(_) | Dove::Cestino))) {
                    let w = p.text_w(th.fs, a.name()) + 54;
                    let r = Rect::new((x - 18).min(self.w - w - 8), y - 44, w, 36);
                    self.paper(p, r, 18);
                    draw_tonda(p, &mut self.icons, a.icon(), Rect::new(r.x + 4, r.y + 4, 28, 28));
                    p.text(r.x + 40, r.y + (36 - th.fs * 5 / 4) / 2, th.fs, a.name(), th.text);
                } else {
                    let r = Rect::new(x - 34, y - 18, CELLA.0, CELLA.1);
                    self.paper(p, r, 14);
                    self.paint_cella(p, r, q, false, false);
                }
            }
            Preso::Scaffale(s) => {
                let nome = crate::lang::tr(&self.scaffali[s].nome).to_uppercase();
                let w = p.text_w_ex(th.fs_small, &nome, crate::text::Face::Ui, Weight::Bold) + 28;
                let r = Rect::new(x - 20, y - 16, w, 32);
                self.paper(p, r, 16);
                p.text_b(r.x + 14, r.y + (32 - th.fs_small * 5 / 4) / 2, th.fs_small, &nome, th.accent);
            }
        }
        let luce = |p: &mut Painter, r: Rect| {
            p.rrect(r, 1, th.accent);
            p.circle(r.x + 1, r.y, 4, th.accent);
        };
        let cella = |s: usize, v: usize| el.iter().find(|e| matches!(e.1, El::Cella(q) if q == Posto(s, v, None))).map(|e| e.0);
        let dice = match dove {
            Some(Dove::Tra(s, v)) => {
                // Dopo l'ultima si disegna alla sua destra: la riga nuova è ancora vuota.
                let r = cella(s, v).map(|r| Rect::new(r.x - 1, r.y + 8, 2, r.h - 24));
                if let Some(r) = r.or_else(|| cella(s, v.checked_sub(1)?).map(|r| Rect::new(r.r() - 1, r.y + 8, 2, r.h - 24))) {
                    luce(p, r);
                }
                "Sposta qui"
            }
            Some(Dove::Sopra(s, v)) => if matches!(self.scaffali[s].voci[v], Voce::Cartella(..)) { "Metti nella cartella" } else { "Fai una cartella" },
            Some(Dove::Dentro(i)) => {
                if let Some((_, v)) = self.ia_cartella() {
                    let (r, dopo) = v.get(i).map_or((v[v.len() - 1].0, true), |c| (c.0, false));
                    luce(p, Rect::new(if dopo { r.r() - 1 } else { r.x - 1 }, r.y + 8, 2, r.h - 24));
                }
                "Sposta qui"
            }
            Some(Dove::Nuovo) => "Nuovo scaffale",
            Some(Dove::Fissa(k)) => {
                let (items, isole) = self.horizon_isole();
                let x = items.iter().filter(|d| matches!(d.0, DockItem::App(_))).nth(k).map_or(isole[0].r() - 4, |d| d.1.x);
                luce(p, Rect::new(x - 1, isole[0].y + 4, 2, 36));
                "Fissa qui"
            }
            Some(Dove::Prima(t)) => {
                let c = self.ia_col(1);
                let nome = el.iter().find(|e| matches!(e.1, El::Nome(s) if s == t)).map(|e| e.0.y);
                let yy = nome.or(el.iter().map(|e| e.0.b()).max()).unwrap_or(c.y);
                p.rrect(Rect::new(c.x + 24, yy, c.w - 48, 2), 1, th.accent);
                p.circle(c.x + 24, yy + 1, 4, th.accent);
                "Sposta qui"
            }
            Some(Dove::Cestino) => match che { Preso::Voce(q) if matches!(self.voce(q), Some(Voce::App(AppKind::Pkg(_)))) => "Disinstalla", _ => "Fa parte di HaikuOS: non si toglie" },
            None => "",
        };
        if !dice.is_empty() {
            // Sotto la cella; il gettone per le app fisse lo vuole sopra, che sotto c'è l'Orizzonte.
            let r = if matches!(dove, Some(Dove::Fissa(_) | Dove::Cestino)) { Rect::new(x - 18, y - 44, 96, self.h - y + 44) } else { Rect::new(x - 34, y, CELLA.0, 74) };
            self.paint_tip(p, (r, crate::lang::tr(dice).into()));
        }
    }

    /// Una cella: la tessera da 48 (o l'incavo della cartella con le prime quattro app tonde) e il nome.
    fn paint_cella(&mut self, p: &mut Painter, r: Rect, q: Posto, sotto: bool, anello: bool) {
        let th = self.th;
        if sotto {
            p.rrect(r, 14, th.hover);
        }
        let t = Rect::new(r.x + 24, r.y + 8, 48, 48);
        if anello {
            p.stroke(t.inset(-4), 16, 2, th.accent);
        }
        let nome: String = match self.voce(q) {
            Some(Voce::App(a)) => {
                draw_app(p, &mut self.icons, a.icon(), Rect::new(t.x - 4, t.y - 4, 57, 57));
                a.name().into()
            }
            Some(Voce::Cartella(n, w)) => {
                if self.ia_vetro() {
                    p.rrect(t, 12, if th.dark { fade(th.text, 36) } else { fade(th.window, 140) });
                } else {
                    p.rrect(t, 12, ui::incavo(&th));
                    p.stroke(t, 12, 1, th.sep);
                }
                for (i, a) in w.iter().take(4).enumerate() {
                    let i = i as i32;
                    draw_tonda(p, &mut self.icons, a.icon(), Rect::new(t.x + 6 + i % 2 * 19, t.y + 6 + i / 2 * 19, 17, 17));
                }
                crate::lang::tr(&n).into()
            }
            None => return,
        };
        p.text_center(Rect::new(r.x + 2, t.b() + 5, r.w - 4, 18), th.fs, &nome, th.text, Weight::Regular);
    }
}
