//! Il giro della pagina: il lavoro pronto, i timer scaduti, poi il fotogramma. Chi la ospita porta le risposte della
//! rete (`next_fetch`, `arrived`) e chiama `turn` a ogni giro del sistema.
use super::*;
use event::BUBBLES;

/// Tempo di calcolo di un giro, in millisecondi: quello che resta aspetta il prossimo.
const BUDGET: f64 = 12.0;

impl Interp {
    /// Un giro all'ora `now` (millisecondi). Vero = c'è qualcosa di nuovo da disegnare.
    pub fn turn(&mut self, now: f64) -> bool {
        let dt = (now - self.now_ms).max(0.0);
        let base = self.temps.len();
        self.set_clock(now);
        let end = now + BUDGET;
        while self.halt.is_none_or(|h| h == LATE) && self.clock() < end {
            if self.load_step(false) {
                continue;
            }
            self.fresh();
            if !self.fire(self.vclock, false) && !self.load_step(true) {
                break;
            }
        }
        let new = self.paint(dt as u32);
        self.temps.truncate(base);
        new
    }

    /// Il fotogramma: avvisi di misura e di scorrimento, filmati, impaginazione, osservatori, e quello che manca.
    fn paint(&mut self, dt: u32) -> bool {
        self.fresh();
        let h = &mut self.host;
        let (size, eyes) = (h.viewport, h.loaded & 1 << window::JS_WINDOW != 0);
        if core::mem::replace(&mut h.show.size, size) != size && h.show.drawn.is_some() {
            self.tell_window("UIEvent", "resize", &[]);
            if eyes {
                self.said("resized");
            }
        }
        let moved = core::mem::take(&mut self.host.moved);
        for n in &moved {
            for ty in ["scroll", "scrollend"] {
                self.tell(*n, ty, if *n == Document::ROOT { BUBBLES } else { 0 });
            }
        }
        let new = self.run_media(dt) | !moved.is_empty();
        self.host.layout();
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
            if !look || !eyes || !self.said("observe") || !self.host.layout() {
                break;
            }
        }
        let new = self.host.show.stale() || new;
        self.host.show.shown();
        if new {
            self.need();
        }
        // il cursore di scrittura: mezzo secondo si vede, mezzo no
        let h = &mut self.host;
        let off = h.show.page.caret && ((self.now_ms - h.hand.since) / 530.0) as u32 % 2 == 1;
        core::mem::replace(&mut h.show.off, off) != off || new
    }
    /// Chiama un aiuto di `window.js`; vero se ha avuto qualcosa da dire.
    fn said(&mut self, name: &str) -> bool {
        let r = self.js(window::JS_WINDOW, name, &Value::Undef, &[]);
        if let Err(e) = &r {
            self.report(e);
        }
        self.checkpoint();
        r.is_ok_and(|v| truthy(&v))
    }
}
