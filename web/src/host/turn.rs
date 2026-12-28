//! Il giro della pagina: il lavoro pronto, i timer scaduti, poi il fotogramma. Chi la ospita porta le risposte della
//! rete (`next_fetch`, `arrived`) e chiama `turn` a ogni giro del sistema.
use super::*;
use event::BUBBLES;
use net::Answer;

/// Tempo di calcolo di un giro, in millisecondi: quello che resta aspetta il prossimo.
pub const BUDGET: f64 = 12.0;
/// Quanto può durare l'addio di una pagina che sta ancora scrivendo nel suo archivio.
const LAST: f64 = 50.0;
/// Una pagina che in un giro spende così tanti passi in stili e impaginazione (più di un decimo di secondo) si rifà più di
/// rado: intanto il resto del sistema va avanti. Il riposo è tre volte il tempo speso.
const DEAR: i64 = 1 << 22;
const REST: f64 = 8192.0;

impl Interp {
    /// Un giro all'ora `now` (millisecondi). Vero = c'è qualcosa di nuovo da disegnare.
    pub fn turn(&mut self, now: f64) -> bool {
        let dt = (now - self.real).max(0.0);
        let base = self.temps.len();
        self.set_clock(now);
        let end = self.clock() + BUDGET;
        self.host.show.still = self.real < self.calm;
        self.motions();
        while self.halt.is_none_or(|h| h == LATE) && self.clock() < end {
            if self.load_step(false) {
                continue;
            }
            self.fresh();
            if !self.fire(self.vclock, false) && !self.load_step(true) {
                break;
            }
        }
        // quello che è servito agli script non toglie niente al fotogramma
        let used = core::mem::take(&mut self.host.show.spent);
        // il primo fotogramma aspetta i fogli di stile, ma non per sempre
        let bare = self.host.show.drawn.is_none() && self.host.styling() && self.now_ms < self.origin + 3000.0;
        let new = !bare && self.paint(dt as u32);
        let used = used + core::mem::take(&mut self.host.show.spent);
        if used > DEAR {
            self.calm = self.real + used as f64 / REST;
        }
        self.host.moves.launch();
        if core::mem::take(&mut self.host.moves.ask) {
            self.said(window::JS_DOM, "launched", &[]);
            self.rest();
        }
        self.temps.truncate(base);
        new
    }

    /// Il fotogramma: avvisi di misura e di scorrimento, filmati, impaginazione, osservatori, e quello che manca.
    fn paint(&mut self, dt: u32) -> bool {
        self.fresh();
        let h = &mut self.host;
        let (size, eyes) = (h.viewport, h.loaded & 1 << window::JS_WINDOW != 0);
        if core::mem::replace(&mut h.show.size, size) != size {
            h.touch();
            if h.show.drawn.is_some() {
                self.tell_window("UIEvent", "resize", &[]);
                self.said(window::JS_WINDOW, "resized", &[]);
            }
        }
        let moved = core::mem::take(&mut self.host.moved);
        for n in &moved {
            for ty in ["scroll", "scrollend"] {
                self.tell(*n, ty, if *n == Document::ROOT { BUBBLES } else { 0 });
            }
        }
        let gifs = !self.host.hidden && self.host.show.images.advance(dt);
        let drew = core::mem::take(&mut self.host.easel.drew);
        let film = self.run_media(dt) || gifs || drew;
        self.host.layout();
        // chi si muove senza rifare la pagina si guarda ogni tanto
        let lit = core::mem::take(&mut self.host.show.lit);
        let slow = lit && (self.now_ms / 16.0) as u64 % 8 == 0;
        let new = !moved.is_empty() || slow;
        if new || self.host.show.stale() {
            // la pagina si è mossa sotto il puntatore
            self.begin_focus();
            if self.host.hand.at.is_some() {
                self.go(self.host.hand.at, true);
            }
            self.host.layout();
        }
        let look = core::mem::take(&mut self.host.awake) || new || self.host.show.stale();
        for _ in 0..4 {
            if !look || !eyes || !self.said(window::JS_WINDOW, "observe", &[]) || !self.host.layout() {
                break;
            }
        }
        let fresh = self.host.show.stale() || !moved.is_empty();
        self.host.show.shown();
        if fresh {
            self.need();
        } else if drew {
            // un testo può aver chiesto un carattere
            self.need_fonts();
        }
        // il cursore di scrittura: mezzo secondo si vede, mezzo no
        let h = &mut self.host;
        let off = h.show.page.caret && ((self.now_ms - h.hand.since) / 530.0) as u32 % 2 == 1;
        let new = core::mem::replace(&mut h.show.off, off) != off || fresh || lit;
        h.show.films = film && !new;
        new || film
    }
    /// Chiama un aiuto di un pezzo in JavaScript, se la pagina lo usa; vero se ha avuto qualcosa da dire.
    pub(crate) fn said(&mut self, i: usize, name: &str, args: &[Value]) -> bool {
        if self.host.loaded >> i & 1 == 0 {
            return false;
        }
        let r = self.js(i, name, &Value::Undef, args);
        if let Err(e) = &r {
            self.report(e);
        }
        self.checkpoint();
        r.is_ok_and(|v| truthy(&v))
    }

    // ── Quello che chiede chi la ospita ───────────────────────────────────────────────────

    /// Un lavoro chiesto da fuori: gli oggetti che crea per strada poi non servono più.
    fn outside<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let base = self.temps.len();
        self.fresh();
        let r = f(self);
        self.rest();
        self.temps.truncate(base);
        r
    }
    /// La scheda è andata dietro (o è tornata davanti).
    pub fn set_hidden(&mut self, on: bool) {
        if core::mem::replace(&mut self.host.hidden, on) != on {
            if on { self.rest_media(false) } else { self.wake_media() }
            self.outside(|it| it.tell(Document::ROOT, "visibilitychange", BUBBLES));
        }
    }
    pub fn set_online(&mut self, on: bool) {
        if core::mem::replace(&mut self.host.online, on) != on {
            self.outside(|it| it.tell_window("Event", if on { "online" } else { "offline" }, &[]));
        }
    }
    /// La pagina esce di scena (e intanto può salvare), o ci torna com'era. Falso = non può tornare: teneva qualcosa che
    /// serve alle altre schede del sito, o mentre dormiva è successo qualcosa che doveva sapere.
    pub fn pass(&mut self, back: bool) -> bool {
        if back && self.host.seat.as_ref().is_some_and(|s| !s.sleep(false)) {
            return false;
        }
        self.outside(|it| {
            if back {
                it.wake_media();
            } else {
                it.leaving();
                it.tell_page("PageTransitionEvent", "pagehide", 0);
                it.rest_media(true);
            }
            it.host.hidden = !back;
            it.tell(Document::ROOT, "visibilitychange", BUBBLES);
            if back {
                let doc = it.wrap(Document::ROOT);
                let e = it.new_event("PageTransitionEvent", "pageshow", 0, &[("persisted", true.into())]);
                it.dispatch_as(e, it.global, doc);
                return;
            }
            // le transazioni cominciate finiscono, se fanno in fretta
            let end = it.clock() + LAST;
            while it.halt.is_none() && it.host.seat.as_ref().is_some_and(|s| s.busy()) && it.clock() < end {
                it.fresh();
                if !it.fire(it.vclock, false) {
                    break;
                }
            }
        });
        back || self.host.seat.as_ref().is_none_or(|s| s.sleep(true))
    }
    /// Un altro punto della stessa pagina.
    pub fn go_to(&mut self, url: &str) {
        self.outside(|it| drop(it.navigate(url, false)));
    }
    /// I file che chi guarda ha scelto per un campo: nome, tipo e byte.
    pub fn take_files(&mut self, n: NodeId, v: Vec<(String, String, Vec<u8>)>) {
        self.outside(|it| {
            it.set_files(n, v);
            it.tell(n, "input", BUBBLES);
            it.tell(n, "change", BUBBLES);
        });
    }
    /// Una lettera di un service worker, col suo numero.
    pub fn letter(&mut self, id: u32, b: Vec<u8>) {
        self.outside(|it| {
            let b = it.new_view(typed::U8, b);
            it.hold(&b);
            it.said(window::JS_STORAGE, "mail", &[Value::Int(id as i32), b])
        });
    }

    // ── Dentro un worker ──────────────────────────────────────────────────────────────────

    /// Fa girare lo script di un worker. Falso = non va, o manca uno script importato (`missing`): si ricomincia quando c'è. Un
    /// modulo aspetta i suoi pezzi: quando ha finito lo dice `ended`, col numero 0.
    pub fn start_worker(&mut self, script: &str, module: bool) -> bool {
        let url = self.host.url.clone();
        let r = if module {
            let p = self.module_run(&url, Some(script));
            self.until(0, p);
            Ok(())
        } else {
            self.run_source(script, &url, false).map(|_| ())
        };
        if let Err(e) = r.as_ref().map_err(Clone::clone) {
            if self.host.missing.is_empty() {
                self.report(&e);
            }
        }
        self.rest();
        r.is_ok()
    }
    /// Manda un evento al worker: quando chi ascolta ha finito lo dice `ended`, con lo stesso numero.
    pub fn worker_event(&mut self, n: u32, name: &str, args: &[Value]) {
        args.iter().for_each(|v| self.hold(v));
        let p = self.js(window::JS_WORKER, name, &Value::Undef, args).ok().and_then(|p| p.obj()).unwrap_or_else(|| {
            let p = self.new_promise();
            self.settle(p, false, Value::Undef);
            p
        });
        self.until(n, p);
        self.rest();
    }
    fn until(&mut self, n: u32, p: O) {
        // com'è andata lo guarda `ended`
        self.promise_state(p);
        self.host.events_on.push((n, p));
    }
    /// Un evento finito: il suo numero, e quello che ha risposto (`None` = è andato male).
    pub fn ended(&mut self) -> Option<(u32, Option<Value>)> {
        for i in 0..self.host.events_on.len() {
            let (n, p) = self.host.events_on[i];
            if let Some(r) = self.promise_state(p) {
                self.host.events_on.remove(i);
                return Some((n, r.map_err(|e| self.report(&e)).ok()));
            }
        }
        None
    }
    /// Gli argomenti di `swFetch`: la richiesta di una pagina.
    pub fn worker_request(&mut self, page: u32, f: &net::Fetch) -> Vec<Value> {
        use crate::adblock::Kind as Sort;
        let h = f.headers.iter().flat_map(|h| [Value::from(&*h.0), Value::from(&*h.1)]).collect();
        let h = self.new_array(h);
        self.hold(&h);
        let b = if matches!(f.method.as_str(), "GET" | "HEAD") { Value::Null } else { self.new_view(typed::U8, f.body.clone()) };
        let (mode, dest) = match f.sort {
            Sort::Document => ("navigate", "document"),
            Sort::Xhr => (if f.cors { "cors" } else { "no-cors" }, ""),
            s => (if f.cors { "cors" } else { "no-cors" }, match s {
                Sort::Script => "script",
                Sort::Stylesheet => "style",
                Sort::Image => "image",
                Sort::Font => "font",
                Sort::Media => "video",
                _ => "",
            }),
        };
        alloc::vec![Value::Int(page as i32), f.method.as_str().into(), f.url.as_str().into(), h, b, mode.into(), dest.into(), if f.creds { "include" } else { "same-origin" }.into()]
    }
    /// La risposta di `swFetch`: codice, motivo, indirizzo, intestazioni a coppie, byte, rimandi, tipo.
    pub fn worker_answer(&mut self, v: &Value) -> Option<Answer> {
        v.obj()?;
        let v = self.list(v).ok()?;
        let [status, reason, url, h, body, moved, kind] = &v[..] else { return None };
        let text = |v: &Value| v.str().map_or(String::new(), |s| s.as_str().into());
        let h: Vec<String> = self.list(h).ok()?.iter().map(text).collect();
        Some(Answer { status: status.as_num()? as u16, reason: text(reason), url: text(url), headers: h.chunks_exact(2).map(|p| (p[0].clone(), p[1].clone())).collect(), body: self.bytes_of(body).map_or(Vec::new(), |b| b.to_vec()), moved: crate::js::truthy(moved), kind: text(kind) })
    }
}
