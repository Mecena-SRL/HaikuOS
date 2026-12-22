//! Comandi nella casella di Cerca del titolo (bibbia §7, Ivan 22/12/2026): si scrive che cosa si vuole
//! fare, sotto la casella compaiono i comandi dell'app col loro tasto e Invio li esegue. Le voci sono
//! quelle di `App::menus`: l'app non fa nulla.
use super::*;

/// Al più tante voci per gruppo: è un suggerimento, non il menu.
const VOCI: usize = 4;
/// Ricerche salvate per app, al più.
const SALVATE: usize = 8;

/// Una voce del foglietto. `testo`: sceglierla riscrive la ricerca (un filtro, una ricerca salvata); senza,
/// è un comando dell'app, o «Salva questa ricerca» (`SALVA`).
#[derive(Clone)]
struct Voce {
    gruppo: &'static str,
    it: MenuItem,
    coda: String,
    testo: Option<String>,
}

const SALVA: u16 = u16::MAX;

#[derive(Default)]
pub(super) struct Comandi {
    /// Le parole per cui la persona ha scelto, e che cosa: una voce, `None` la casella, oltre l'ultima
    /// il foglietto è chiuso. Cambiate le parole si ricomincia.
    scelta: (String, Option<usize>),
    /// Com'è stato disegnato (vuoto: non c'è).
    r: Rect,
    righe: Vec<(Rect, Voce)>,
}

/// Quanto una voce risponde alle parole `q`: comincia così, una sua parola comincia così, un sinonimo.
fn grado(nome: &str, altri: &str, q: &str) -> Option<u8> {
    let l = crate::fs::lower(nome);
    if l.starts_with(q) {
        Some(0)
    } else if l.split_inclusive(' ').scan(0, |a, w| { *a += w.len(); Some(*a) }).any(|a| l[a..].starts_with(q)) {
        Some(1)
    } else {
        altri.split(' ').any(|w| w.starts_with(q)).then_some(2)
    }
}

/// I primi per grado, nell'ordine in cui sono arrivati.
fn primi(mut v: Vec<(u8, Voce)>, n: usize) -> impl Iterator<Item = Voce> {
    v.sort_by_key(|e| e.0);
    v.into_iter().take(n).map(|e| e.1)
}

impl Desk {
    /// Il foglio con la casella accesa, le voci per le sue parole e quella scelta. Se l'app non ha
    /// trovato niente la prima è già scelta; se no Invio resta suo, e alle voci si scende con ↓.
    fn comandi_ora(&self) -> Option<(usize, String, Vec<Voce>, Option<usize>)> {
        let i = self.top_index().filter(|&i| self.wins[i].cerca && self.overlay == Overlay::None)?;
        let (campo, stato) = self.wins[i].app.cerca()?;
        let (gia, parole) = if campo.filtri { haiku_testo::filtri(&campo.text) } else { (Vec::new(), &*campo.text) };
        let testa = &campo.text[..campo.text.len() - parole.len()];
        let q = crate::fs::lower(parole.trim());
        let kind = self.wins[i].app.kind();
        let mut c: Vec<(u8, Voce)> = Vec::new();
        if q.chars().count() >= 3 {
            for it in self.wins[i].app.menus(&self.fs).into_iter().flat_map(|m| m.1).chain(self.del_foglio(i)).filter(|it| it.enabled && it.id != 0 && !it.is_sep()) {
                let Some(g) = grado(&it.label, it.also(), &q) else { continue };
                if !c.iter().any(|o| o.1.it.id == it.id || o.1.it.label == it.label) {
                    c.push((g, Voce { gruppo: "Comandi", coda: crate::lang::tr(it.key).into(), it, testo: None }));
                }
            }
        }
        let comandi: Vec<Voce> = primi(c, VOCI).collect();
        let mut v: Vec<Voce> = Vec::new();
        if campo.filtri {
            let salvate = || self.ricerche.iter().filter(|s| s.0 == kind);
            if campo.text.is_empty() {
                v.extend(salvate().map(|(_, s)| {
                    let (f, resto) = haiku_testo::filtri(s);
                    let nome = f.iter().map(|w| Filtro::nome(w)).chain((!resto.trim().is_empty()).then(|| resto.trim().into())).collect::<Vec<_>>().join(", ");
                    Voce { gruppo: "Ricerche salvate", it: MenuItem { label: nome, ..MenuItem::new("", "", 0).sym(Sym::Star) }, coda: String::new(), testo: Some(s.clone()) }
                }));
            }
            // L'ultima parola scritta sceglie il filtro e ne prende il posto; senza parole si propongono tutti.
            // Più parole che sono già un comando («nuova ca») non cercano filtri.
            let ultima = q.rsplit(' ').next().unwrap_or("");
            if q.is_empty() || ultima.chars().count() >= 2 && (ultima == q || comandi.is_empty()) {
                let resto = &parole[..parole.trim_end().rfind(' ').map_or(0, |b| b + 1)];
                let f = self.wins[i].app.filtri(&self.fs).into_iter().filter(|f| f.conto > 0 && !gia.contains(&&*f.parola)).filter_map(|f| {
                    let nome = Filtro::nome(&f.parola);
                    let g = if q.is_empty() { 0 } else { grado(&nome, "", ultima)? };
                    let it = MenuItem { label: nome, sym: f.sym, ..MenuItem::new("", "", 0) };
                    Some((g, Voce { gruppo: "Filtri", it, coda: format!("{}", f.conto), testo: Some(format!("{testa}{} {resto}", f.parola)) }))
                });
                v.extend(primi(f.collect(), if q.is_empty() { 6 } else { VOCI }));
            }
            if !gia.is_empty() && !salvate().any(|s| s.1.trim() == campo.text.trim()) {
                v.push(Voce { gruppo: "Filtri", it: MenuItem::new("Salva questa ricerca", "", SALVA).sym(Sym::Star), coda: String::new(), testo: None });
            }
        }
        v.extend(comandi);
        let q = crate::fs::lower(&campo.text);
        let s = match &self.comandi.scelta {
            (t, s) if *t == q => *s,
            _ if stato == crate::lang::say("Nessun risultato", "No results") => v.iter().position(|v| v.it.id != SALVA),
            _ => None,
        };
        (!v.is_empty() && s.is_none_or(|s| s < v.len())).then_some((i, q, v, s))
    }

    /// Frecce e Invio nella casella, se c'è una voce da scegliere: vero se il tasto è suo.
    pub(super) fn comandi_key(&mut self, k: Key, m: Mods) -> bool {
        if m != Mods::NONE || !matches!(k, Key::Up | Key::Down | Key::Enter) {
            self.comandi.scelta = Default::default();
            return false;
        }
        let Some((i, q, mut v, s)) = self.comandi_ora() else { return false };
        let s = match (k, s) {
            (Key::Enter, Some(s)) => {
                self.comando_fai(i, v.swap_remove(s));
                return true;
            }
            (Key::Down, s) => Some(s.map_or(0, |s| s + 1)),
            (Key::Up, Some(s)) => s.checked_sub(1),
            _ => return false,
        };
        self.comandi.scelta = (q, s);
        // Oltre l'ultima il foglietto si chiude e la freccia va all'app.
        s.is_none_or(|s| s < v.len())
    }

    /// Un filtro riscrive la ricerca e si continua a scrivere; per un comando la casella si chiude come con
    /// Esc, poi il comando parte.
    fn comando_fai(&mut self, i: usize, v: Voce) {
        self.comandi.scelta = Default::default();
        if let Some(t) = v.testo {
            return self.campo_scrivi(i, &t);
        }
        if v.it.id == SALVA {
            let (kind, t) = (self.wins[i].app.kind(), self.wins[i].app.cerca().map_or(String::new(), |c| c.0.text));
            self.ricerche.insert(0, (kind, t));
            let mut n = 0;
            self.ricerche.retain(|r| { n += (r.0 == kind) as usize; r.0 != kind || n <= SALVATE });
            return;
        }
        let id = self.wins[i].id;
        let mut cx = ctx!(self);
        self.wins[i].app.cerca_key(&mut cx, Key::Esc, Mods::NONE);
        self.cerca_su(i, false);
        self.process_reqs();
        self.menu_owner = Some(id);
        self.run(v.it);
    }

    /// Il puntatore è sul foglietto: la voce sotto si sceglie da sola.
    pub(super) fn comandi_passa(&mut self, x: i32, y: i32) {
        if let Some(k) = self.comandi.righe.iter().position(|r| r.0.contains(x, y)) {
            if let Some((_, q, ..)) = self.comandi_ora() {
                self.comandi.scelta = (q, Some(k));
            }
        }
    }

    pub(super) fn comandi_in(&self, x: i32, y: i32) -> bool {
        self.comandi.r.contains(x, y)
    }

    /// Clic: vero se era sul foglietto. Sulla × di una ricerca salvata la dimentica.
    pub(super) fn comandi_premi(&mut self, x: i32, y: i32) -> bool {
        if self.overlay != Overlay::None || !self.comandi_in(x, y) {
            return false;
        }
        let v = self.comandi.righe.iter().find(|r| r.0.contains(x, y)).cloned();
        if let (Some((r, v)), Some(i)) = (v, self.top_index()) {
            if v.it.sym == Some(Sym::Star) && v.testo.is_some() && x >= r.r() - r.h {
                let kind = self.wins[i].app.kind();
                self.ricerche.retain(|s| s.0 != kind || Some(&s.1) != v.testo.as_ref());
            } else {
                self.comando_fai(i, v);
            }
        }
        true
    }

    /// La voce scelta detta dal lettore di schermo: gruppo, nome e tasto.
    pub(super) fn comando_detto(&self) -> Option<String> {
        let (.., v, s) = self.comandi_ora()?;
        let v = &v[s?];
        Some(format!("{}: {}, {}", crate::lang::tr(v.gruppo), v.it.label, v.coda))
    }

    /// Le voci proposte e quella scelta, per le prove: nome e dove sono.
    pub fn comandi_view(&self) -> Vec<(Rect, String, bool)> {
        let s = self.comandi_ora().and_then(|c| c.3);
        self.comandi.righe.iter().enumerate().map(|(k, (r, v))| (*r, v.it.label.clone(), s == Some(k))).collect()
    }

    pub(super) fn paint_comandi(&mut self, p: &mut Painter) {
        (self.comandi.r, self.comandi.righe) = Default::default();
        let Some((i, q, v, s)) = self.comandi_ora() else { return };
        let Some(c) = self.head_rect(i, |h| matches!(h, fogli::Head::Cerca(false))) else { return };
        let q = q.trim_end().rsplit(' ').next().unwrap_or("");
        let (th, (riga, _)) = (self.th, self.menu_passo());
        let w = c.w.max(th.fs * 24).min(self.w - 16);
        let testa = th.fs_small * 5 / 4 + 10;
        // Il posto del segno c'è solo se qualcuno lo ha.
        let n = if v.iter().any(|v| v.it.sym.is_some() || v.it.checked) { th.fs + 3 } else { 0 };
        let nuovo = |k: usize| k == 0 || v[k].gruppo != v[k - 1].gruppo;
        let gruppi = (0..v.len()).filter(|&k| nuovo(k)).count() as i32;
        let r = Rect::new(c.x.min(self.w - 8 - w).max(8), c.b() + 6, w, gruppi * testa + v.len() as i32 * riga + 6);
        self.paper(p, r, th.radius);
        let mut ry = r.y;
        for (k, v1) in v.iter().enumerate() {
            if nuovo(k) {
                p.text_ex(r.x + 16, ry + 7, th.fs_small, crate::lang::tr(v1.gruppo), th.text3, crate::text::Face::Ui, Weight::Bold);
                ry += testa;
            }
            let rr = Rect::new(r.x + 6, ry, w - 12, riga);
            ry += riga;
            let su = s == Some(k);
            if su {
                p.rrect(rr, rr.h / 2, th.accent);
            }
            let (fg, fk) = if su { (rgb(0xFFFFFF), rgb(0xFFFFFF)) } else { (th.text, th.text3) };
            let y = rr.y + (rr.h - th.fs * 5 / 4) / 2;
            if let Some(sym) = v1.it.sym.or(v1.it.checked.then_some(Sym::Check)) {
                draw_sym(p, &mut self.icons, sym, Rect::new(rr.x + 10, rr.cy() - n / 2, n, n), fg);
            }
            let coda = if v1.gruppo == "Comandi" && self.pollice() { "" } else { &v1.coda };
            let salvata = v1.gruppo == "Ricerche salvate";
            let kw = if salvata { rr.h } else if coda.is_empty() { 0 } else { p.text_w(th.fs, coda) + 12 };
            let x = rr.x + 10 + if n > 0 { n + 10 } else { 0 };
            ui::trovato(p, x, y, th.fs, &v1.it.label, q, fg, rr.r() - 12 - kw - x);
            if salvata {
                draw_sym(p, &mut self.icons, Sym::Close, Rect::new(rr.r() - rr.h / 2 - 5, rr.cy() - 5, 10, 10), fk);
            } else {
                p.text(rr.r() - kw, y, th.fs, coda, fk);
            }
            self.comandi.righe.push((rr, v1.clone()));
        }
        self.comandi.r = r;
    }
}
