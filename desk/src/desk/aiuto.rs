//! Aiuto e riga in fondo (Carta e luce, fase 5, docs/carta-e-luce.md §4): la riga in fondo al foglio
//! (tasti, eco, stato), i frequenti del ☰ e «Che cos'è?». Tutto viene dai menu delle app e
//! dall'elenco dei verbi: il sistema disegna, nessun codice dell'app gira qui.
use super::*;
use crate::text::Face;

/// Un verbo usato da un menu o da Cerca: volte in tutto e all'accesso (i frequenti restano fermi per
/// la sessione). L'elenco va dal meno al più recente.
struct Used {
    app: AppKind,
    label: String,
    key: String,
    n: u16,
    n0: u16,
}

#[derive(Default)]
pub(super) struct Aiuto {
    /// Eco del verbo appena usato: foglio, «Nome · Tasto», istante.
    pub(super) echo: Option<(u32, String, u32)>,
    used: Vec<Used>,
    /// «Che cos'è?» acceso: il prossimo clic spiega invece di agire.
    pub(super) asking: bool,
    /// Spiegazione aperta: titolo, tasto, righe e punto del clic.
    pub(super) card: Option<(String, String, Vec<String>, i32, i32)>,
}

/// Parti fisse del sistema, per «Che cos'è?»: nome, tasto, cosa fa.
const PARTS: [(&str, &str, &str); 10] = [
    ("Barra del sistema", "", "L'ora, lo stato e le impostazioni rapide. Le app non ci disegnano."),
    ("Sigillo", "Ctrl W", "Chiude il foglio e ne sigilla una versione: «Annulla» lo riapre com'era per 8 secondi. Tenuto premuto apre il menu del foglio."),
    ("Angolo piegato", "", "Posa il foglio sull'Orizzonte: la sua linguetta lo riporta davanti."),
    ("Comandi", "", "Tutti i comandi del foglio: in cima i frequenti, fermi per tutta la sessione, poi «Cerca un comando»."),
    ("Intestazione", "Alt Spazio", "Trascina per spostare il foglio, doppio clic per ingrandirlo. Il tasto destro apre il menu del foglio."),
    ("Barra dei comandi", "", "I comandi dell'app, con icona e parola."),
    ("Riga in fondo", "", "Lo stato del foglio a destra e, per tre secondi, il tasto dell'ultimo comando. I tasti si imparano dal ☰."),
    ("Indice", "Super", "App, fogli recenti e comandi, con la ricerca."),
    ("Glifo", "", "Il documento del foglio: nome, posto e sigilli. Da qui si torna a una versione di prima."),
    ("Fascicolo", "", "Fogli uniti in una cornice, una linguetta ciascuno: un clic porta davanti quel foglio. Trascina un foglio sull'intestazione di un altro per unirli; «Separa dal fascicolo», nel menu del foglio, lo stacca."),
];

impl Desk {
    /// Altezza di quel che sta in fondo al foglio `i`: la riga dello stato.
    pub(super) fn foot_h(&self, i: usize) -> i32 {
        if self.bare(i) {
            return 0;
        }
        self.status_h(i)
    }

    /// Riga in fondo: c'è se l'app ha uno stato; non sul telefono a tocco, dove in fondo c'è solo la
    /// lineetta (o l'Orizzonte riacceso).
    fn status_h(&self, i: usize) -> i32 {
        if self.pollice() {
            return 0;
        }
        // Telefono a tasti: la riga è sempre quella dei due tasti funzione.
        if self.forma == Forma::Tastierino {
            return self.th.row_h;
        }
        let riga = self.th.row_h.min(self.th.fs * 2 + 4);
        match self.sotto_di(self.wins[i].app.kind()) {
            0 => 0,
            1 if self.wins[i].app.status().is_none() => 0,
            1 => riga,
            _ => riga * 2,
        }
    }

    /// Telefono a tocco: al posto dell'intestazione la riga del titolo coi verbi dell'app
    /// (`paint_riga`), nessuna riga in fondo.
    pub(super) fn pollice(&self) -> bool {
        self.forma == Forma::Telefono && self.ingressi.tocco
    }

    /// Esegue una voce di menu o di Cerca: prima l'eco del suo tasto (3 s) e il conto per i frequenti
    /// e la riga in fondo.
    pub(super) fn run(&mut self, it: MenuItem) {
        if let Some(i) = self.menu_owner.or(self.top_index().map(|i| self.wins[i].id)).and_then(|w| self.index(w)) {
            let (app, key, label) = (self.wins[i].app.kind(), crate::lang::tr(it.key), it.label.trim_end_matches('…'));
            if !key.is_empty() && !self.pollice() {
                self.aiuto.echo = Some((self.wins[i].id, format!("{} · {}", label, key), self.now));
            }
            let used = &mut self.aiuto.used;
            let mut u = match used.iter().position(|u| u.app == app && u.label == label) {
                Some(k) => used.remove(k),
                None => Used { app, label: label.into(), key: String::new(), n: 0, n0: 0 },
            };
            u.n = u.n.saturating_add(1);
            if !key.is_empty() {
                u.key = key.into();
            }
            if used.len() >= 200 {
                used.remove(0);
            }
            used.push(u);
        }
        self.menu_action(it.id);
    }

    /// Frequenti del ☰ (al massimo 4): le voci di `all` più usate fino all'accesso.
    pub(super) fn frequent(&self, app: AppKind, all: &[MenuItem]) -> Vec<MenuItem> {
        let mut u: Vec<&Used> = self.aiuto.used.iter().filter(|u| u.app == app && u.n0 >= 2).collect();
        u.sort_by_key(|u| core::cmp::Reverse(u.n0));
        u.iter().filter_map(|u| all.iter().find(|it| it.id != 0 && it.label.trim_end_matches('…') == u.label).cloned()).take(4).collect()
    }

    /// Righe `usato` dei tavoli (`~/Library/Tables`): app, volte, voce e tasto.
    pub(super) fn used_text(&self) -> String {
        let k = |a: AppKind| ALL_APPS.iter().position(|&x| x == a);
        self.aiuto.used.iter().filter_map(|u| Some(format!("usato {} {} {}\t{}\n", k(u.app)?, u.n, u.label, u.key))).collect()
    }

    /// Legge una riga `usato` (senza il prefisso); `None` toglie tutto (accesso di un'altra persona).
    pub(super) fn load_used(&mut self, l: Option<&str>) {
        let Some(l) = l else { return self.aiuto.used.clear() };
        let mut it = l.splitn(3, ' ');
        let (Some(&app), Some(n), Some((label, key))) = (it.next().and_then(|k| ALL_APPS.get(k.parse::<usize>().ok()?)), it.next().and_then(|n| n.parse::<u16>().ok()), it.next().and_then(|r| r.split_once('\t'))) else { return };
        self.aiuto.used.push(Used { app, label: label.into(), key: key.into(), n, n0: n });
    }

    /// Tasti della riga in fondo, solo quelli del momento: «Che cos'è?», menu aperto; col pad e nel terminale
    /// i loro. Sulla scrivania e col tocco nessuno (Ivan 20/12: la riga fissa dei tasti non piace).
    fn legend(&self, i: usize) -> Vec<(&str, &str)> {
        if self.aiuto.asking {
            return vec![("Clic", "Spiega"), ("Esc", "Annulla")];
        }
        if matches!(self.overlay, Overlay::Menu(_) | Overlay::Context) && self.menu_owner == Some(self.wins[i].id) {
            return vec![("↑ ↓", "Scorri"), ("Invio", "Scegli"), ("Esc", "Chiudi")];
        }
        // Col tocco niente tasti da ricordare: restano eco e stato. Col pad e nel terminale, i loro.
        if self.ingressi.celle {
            return vec![("F10", "Menu"), ("Ctrl+Spazio", "Indice"), ("Esc", "Indietro")];
        }
        if self.ingressi.tocco {
            return Vec::new();
        }
        if self.ingressi.pad {
            return vec![("A", "Scegli"), ("B", "Indietro"), ("Start", "Menu")];
        }
        // Sulla scrivania i tasti non stanno più in fondo: si imparano dal ☰, da «Che cos'è?» o dal menu.
        Vec::new()
    }

    /// Riga in fondo al foglio `i`: i tasti a sinistra, l'eco al centro, lo stato a destra. Senza
    /// riga l'eco è un cartellino d'inchiostro in fondo al foglio.
    pub(super) fn paint_foot(&self, p: &mut Painter, i: usize) {
        let th = self.th;
        let (f, h, fs) = (self.wins[i].frame, self.status_h(i), th.fs_small);
        let echo = self.aiuto.echo.as_ref().filter(|e| e.0 == self.wins[i].id).map(|e| e.1.as_str());
        let pill = |p: &mut Painter, cx: i32, cy: i32, t: &str| {
            let w = p.text_w_ex(fs, t, Face::Ui, Weight::Regular) + 20;
            let r = Rect::new(cx - w / 2, cy - (fs + 8) / 2, w, fs + 8);
            p.rrect(r, r.h / 2, th.text);
            p.text_center(r, fs, t, th.window, Weight::Regular);
            r.x
        };
        if h == 0 {
            if let Some(e) = echo {
                pill(p, f.cx(), f.b() - fs - 10, e);
            }
            return;
        }
        let mut r = Rect::new(f.x, f.b() - h, f.w, h);
        p.fill(r, th.toolbar);
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        // Due righe (Finder): sopra le informazioni (il percorso, o il nome dell'app), sotto lo stato.
        if h > th.row_h.min(th.fs * 2 + 4) {
            let up = Rect::new(r.x, r.y, r.w, h / 2);
            let info = match self.wins[i].file.filter(|&f| self.fs.exists(f)) {
                Some(f) => self.fs.path(f),
                None => self.wins[i].app.kind().name().into(),
            };
            let ml = if !self.wins[i].full && self.seal() { self.win_rad().max(10) } else { 10 };
            p.text_fit(r.x + ml, up.y + (up.h - fs * 5 / 4) / 2, fs, &info, th.text3, r.w - ml - 10, Weight::Regular);
            r = Rect::new(r.x, r.y + h / 2, r.w, h - h / 2);
            p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        }
        let ty = r.y + (r.h - fs * 5 / 4) / 2;
        if self.forma == Forma::Tastierino {
            // Come sul Nokia: tasto funzione sinistro, OK al centro, tasto funzione destro.
            let (l, c, d) = if self.overlay != Overlay::None { ("", "Scegli", "Chiudi") } else { ("Menu", "OK", "Indietro") };
            let fw = Weight::Regular;
            p.text(r.x + 6, ty, fs + 1, crate::lang::tr(l), th.text);
            let c = self.wins[i].app.status().unwrap_or(crate::lang::tr(c));
            let cw = p.text_w_ex(fs, c, crate::text::Face::Ui, fw).min(r.w / 3);
            p.text_fit(r.cx() - cw / 2, ty, fs, c, th.text2, cw, fw);
            let dt = crate::lang::tr(d);
            let dw = p.text_w(fs + 1, dt);
            p.text(r.r() - 6 - dw, ty, fs + 1, dt, th.text);
            return;
        }
        // Agli angoli tondi: a sinistra dove finisce la curva, a destra dopo i puntini della presa.
        let tondo = !self.wins[i].full && self.seal();
        let (ml, mr) = if tondo { (self.win_rad().max(10), self.presa_o() + 16) } else { (10, 10) };
        let st = self.wins[i].app.status().unwrap_or("");
        let sw = p.text_w(fs, st).min(r.w / 2 - mr);
        p.text_fit(r.r() - sw - mr, ty, fs, st, th.text2, sw, Weight::Regular);
        let mut stop = r.r() - sw - mr - 14;
        if let Some(e) = echo {
            stop = stop.min(pill(p, r.cx(), r.cy(), e) - 12);
        }
        let mut x = r.x + ml;
        for (k, l) in self.legend(i) {
            let (kw, lw) = (p.text_w(fs, k) + 10, p.text_w(fs, l));
            if x + kw + 6 + lw > stop {
                break;
            }
            let kr = Rect::new(x, r.y + 5, kw, r.h - 10);
            p.rrect(kr, 4, mix(th.toolbar, th.text, 24));
            p.text_center(kr, fs, k, th.text2, Weight::Regular);
            p.text(kr.r() + 6, ty, fs, l, th.text3);
            x += kw + 6 + lw + 14;
        }
    }

    /// Maiusc+F1 o la voce «Che cos'è?»: il prossimo clic spiega invece di agire.
    pub(super) fn ask(&mut self) {
        self.aiuto.card = None;
        self.aiuto.asking = !self.aiuto.asking && matches!(self.overlay, Overlay::None | Overlay::Menu(_) | Overlay::Context);
        self.scene_ok = false;
    }

    /// Clic con «Che cos'è?»: chiude la spiegazione aperta, oppure spiega ciò che sta sotto.
    pub(super) fn ask_press(&mut self, x: i32, y: i32) {
        if self.aiuto.card.take().is_none() {
            self.aiuto.asking = false;
            let (t, k, v) = self.explain(x, y);
            self.aiuto.card = Some((t, k, v, x, y));
        }
        self.scene_ok = false;
    }

    /// Parte fissa del sistema in (x, y), indice in `PARTS`.
    fn part_at(&self, x: i32, y: i32) -> Option<usize> {
        if y < self.th.bar_h {
            return Some(0);
        }
        if let Some(i) = self.win_at(x, y) {
            let (f, seal) = (self.wins[i].frame, self.seal());
            let l = self.lights(&f);
            return if y < f.y + self.head_h() {
                Some(if seal && l[0].inset(-2).contains(x, y) {
                    1
                } else if seal && l[1].inset(-2).contains(x, y) {
                    2
                } else if self.menu_button(&f).is_some_and(|m| m.inset(-2).contains(x, y)) {
                    3
                } else if let Some(h) = self.head_at(i, x, y).filter(|_| seal) {
                    match h {
                        fogli::Head::Glyph => 8,
                        fogli::Head::Verb(_) => 5,
                        _ => 9,
                    }
                } else {
                    4
                })
            } else if y < f.y + self.top_h(i) {
                Some(5)
            } else {
                (y >= f.b() - self.foot_h(i)).then_some(6)
            };
        }
        matches!(self.dock_item_at(x, y), Some(DockItem::Launchpad)).then_some(7)
    }

    fn dock_item_at(&self, x: i32, y: i32) -> Option<DockItem> {
        let (items, dock) = self.dock_layout();
        if !self.dock_visible() || !dock.contains(x, y) {
            return None;
        }
        items.iter().find(|(_, r)| r.contains(x, y)).map(|(d, _)| *d)
    }

    /// «Che cos'è?»: titolo, tasto e righe per ciò che sta in (x, y). Una voce di menu si spiega con
    /// l'elenco dei verbi, le parti del sistema con `PARTS`, un oggetto con il suo nome e i suoi
    /// verbi principali (prima quelli del sistema, al loro posto fisso), ciascuno con il tasto.
    fn explain(&mut self, x: i32, y: i32) -> (String, String, Vec<String>) {
        let tr = |s: &str| String::from(crate::lang::tr(s));
        let row = if matches!(self.overlay, Overlay::Menu(_) | Overlay::Context) {
            self.menu_rows().into_iter().find(|(r, _)| r.contains(x, y)).map(|(_, i)| self.menu_items[i].clone())
        } else {
            // Un verbo della zona libera si spiega come la stessa voce del menu.
            self.win_at(x, y).and_then(|i| match self.head_at(i, x, y) {
                Some(fogli::Head::Verb(it)) => Some(it),
                _ => None,
            })
        };
        if let Some(it) = row.filter(|it| it.id != 0) {
            let mut v = vec![tr(if it.hint().is_empty() { "Una voce del menu." } else { it.hint() })];
            if !it.enabled {
                v.push(tr("Ora non si può usare."));
            }
            return (it.label.clone(), tr(it.key), v);
        }
        self.overlay = Overlay::None;
        if let Some(k) = self.part_at(x, y) {
            let (t, key, s) = PARTS[k];
            return (tr(t), tr(key), vec![tr(s)]);
        }
        let dock = self.dock_item_at(x, y);
        let items = self.context_at(x, y).map(|c| c.0).unwrap_or_default();
        let (name, what) = match dock {
            Some(DockItem::App(k)) => (k.name().into(), tr(app_desc(k))),
            Some(DockItem::Sheet(id)) => (self.index(id).map(|i| self.wins[i].app.title(&self.fs)).unwrap_or_default(), tr("Linguetta del foglio: un clic lo porta davanti o lo posa.")),
            Some(DockItem::Trash) => (tr("Cestino"), tr("Ciò che hai tolto: si ripristina finché non lo svuoti.")),
            Some(_) => (tr("Orizzonte"), tr("I fogli aperti del tavolo, uno per linguetta.")),
            None => match self.win_at(x, y) {
                Some(i) => match self.wins[i].app.selected().filter(|&f| self.fs.exists(f)) {
                    Some(f) => (self.fs.display_name(f), tr(self.fs.node(f).type_name())),
                    None => (self.wins[i].app.kind().name().into(), tr(app_desc(self.wins[i].app.kind()))),
                },
                None => (self.space_name(self.space), tr("Il tavolo dei lavori in corso: i suoi fogli restano dopo lo spegnimento.")),
            },
        };
        let mut verbs: Vec<&MenuItem> = items.iter().filter(|it| it.enabled && !it.is_sep()).collect();
        verbs.sort_by_key(|it| it.dir == crate::verbs::NONE);
        let mut v = vec![what];
        v.extend(verbs.into_iter().take(4).map(|it| if it.key.is_empty() { it.label.clone() } else { format!("{} · {}", it.label, crate::lang::tr(it.key)) }));
        (name, String::new(), v)
    }

    /// «Che cos'è?»: il cartellino d'inchiostro mentre aspetta il clic, poi il biglietto.
    pub(super) fn paint_help(&self, p: &mut Painter) {
        let th = self.th;
        if self.aiuto.asking {
            let t = "Che cos'è? Fai clic su un elemento";
            let w = p.text_w_ex(th.fs, t, Face::Ui, Weight::Regular) + 28;
            let r = Rect::new((self.w - w) / 2, th.bar_h + 6, w, th.fs + 14);
            p.rrect(r, r.h / 2, th.text);
            p.text_center(r, th.fs, t, th.window, Weight::Regular);
        }
        let Some((title, key, paras, x, y)) = &self.aiuto.card else { return };
        let (w, fs, lh) = ((self.w - 16).min(340), th.fs_small, th.fs_small + 6);
        let mut lines = Vec::new();
        for (k, s) in paras.iter().enumerate() {
            lines.extend(wrap(p, s, fs, w - 28).into_iter().map(|l| (k, l)));
        }
        let h = 20 + th.fs * 5 / 4 + lines.len() as i32 * lh + 8;
        let ry = if y + 14 + h <= self.h - 8 { y + 14 } else { (y - h - 8).max(th.bar_h + 4) };
        let r = Rect::new((x + 14).min(self.w - w - 8).max(8), ry, w, h);
        self.paper(p, r, 8);
        let kw = if key.is_empty() { 0 } else { p.text_w(fs, key) + 12 };
        p.text_fit(r.x + 14, r.y + 12, th.fs, title, th.text, r.w - 32 - kw, Weight::Bold);
        if kw > 0 {
            let kr = Rect::new(r.r() - 14 - kw, r.y + 10, kw, fs + 8);
            p.rrect(kr, 4, mix(th.window, th.text, 24));
            p.text_center(kr, fs, key, th.text2, Weight::Regular);
        }
        let mut ly = r.y + 18 + th.fs * 5 / 4;
        for (k, l) in lines {
            p.text(r.x + 14, ly, fs, l, if k == 0 { th.text2 } else { th.text });
            ly += lh;
        }
    }
}

/// Righe che entrano in `maxw`, spezzate agli spazi (una parola troppo lunga resta intera).
fn wrap<'a>(p: &mut Painter, s: &'a str, size: i32, maxw: i32) -> Vec<&'a str> {
    let (mut v, mut rest) = (Vec::new(), s.trim());
    while !rest.is_empty() {
        let mut cut = rest.len();
        if p.text_w(size, rest) > maxw {
            let mut last = None;
            for (i, _) in rest.match_indices(' ') {
                if p.text_w(size, &rest[..i]) > maxw {
                    break;
                }
                last = Some(i);
            }
            cut = last.unwrap_or(cut);
        }
        v.push(&rest[..cut]);
        rest = rest[cut..].trim_start();
    }
    v
}
