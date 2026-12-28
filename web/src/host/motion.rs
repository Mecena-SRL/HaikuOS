//! I movimenti dal lato degli script: gli avvisi di chi comincia, ricomincia e finisce diventano eventi, e le classi di
//! `dom.js` leggono e cambiano da qui i tempi di ogni movimento. Chi si muove, e fra che valori, lo sa `css::play`.
use super::*;
use crate::css::motion::{Ease, Timing};
use crate::css::play::{Key as Frame, Kind as Sort, Motion};
use crate::css::props::{self, compile, DIRECTIONS, FILLS};
use crate::css::syntax::parse_values;
use crate::css::values::{single, text};
use event::BUBBLES;

impl Interp {
    /// Un fotogramma nuovo: chi si muove va avanti, e la pagina ne sente gli avvisi.
    pub fn motions(&mut self) {
        let now = self.clock() - self.origin;
        match self.host.moves.step(now) {
            0 => {}
            1 if self.host.glide() => {}
            _ => self.host.touch(),
        }
        if self.host.moves.notes.is_empty() {
            return;
        }
        self.fresh();
        // se sono troppe, le altre al giro dopo
        let all = &mut self.host.moves.notes;
        let notes: Vec<_> = all.drain(..all.len().min(1000)).collect();
        // chi può sparire mentre la pagina ascolta resta qui
        for n in &notes {
            self.wrap(n.who.0);
        }
        for n in notes.iter().filter(|n| n.ty == "finish") {
            self.said(window::JS_DOM, "motion", &[Value::num(n.id as f64), "".into()]);
        }
        self.rest();
        for n in notes {
            if n.ty.len() > 6 {
                let (class, name) = if n.ty.starts_with('t') { ("TransitionEvent", "propertyName") } else { ("AnimationEvent", "animationName") };
                let part = ["", "::before", "::after"].get(n.who.1 as usize).copied().unwrap_or("");
                self.send(n.who.0, class, n.ty, BUBBLES | event::CANCEL, &[(name, n.name.as_str().into()), ("elapsedTime", Value::num(n.secs)), ("pseudoElement", part.into())]);
            } else {
                self.said(window::JS_DOM, "motion", &[Value::num(n.id as f64), n.ty.into()]);
            }
        }
    }
}

fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Null, Value::num)
}
fn want(it: &mut Interp, v: &Value) -> Result<Option<f64>, Value> {
    if v.is_nil() { Ok(None) } else { it.to_num(v).map(Some) }
}
fn curve(s: &str) -> Option<Ease> {
    // una curva a punti sta in pochi KB
    Ease::parse(single(&parse_values(s.get(..1 << 16).map_or(s, |_| "")))?)
}
fn word(v: &[Value], i: usize) -> &str {
    v.get(i).and_then(|v| v.str()).map_or("", |s| s.as_str())
}

/// Attesa, attesa in fondo, durata, ripetizioni, da dove comincia, verso, riempimento, curva.
fn timing(it: &mut Interp, v: &Value) -> Result<Timing, Value> {
    let v = it.list(v)?;
    let mut n = [0.0; 5];
    for (n, v) in n.iter_mut().zip(&v) {
        *n = it.to_num(v)?;
    }
    let [delay, end_delay, dur, iter, iter_start] = n;
    let at = |i: usize, all: &[&str]| all.iter().position(|w| *w == word(&v, i)).unwrap_or(0) as u8;
    Ok(Timing { delay, end_delay, dur, iter, iter_start, dir: at(5, &DIRECTIONS), fill: at(6, &FILLS), ease: curve(word(&v, 7)).unwrap_or(Ease::Linear) })
}
/// Ogni fotogramma: dove sta, la curva, e nomi e valori in fila.
fn frames(it: &mut Interp, v: &Value) -> Result<Vec<Frame>, Value> {
    let mut out = Vec::new();
    for f in it.list(v)? {
        let f = it.list(&f)?;
        let all = f.get(2..).unwrap_or(&[]).chunks_exact(2).filter_map(|p| style::one(&mut it.host, word(p, 0), word(p, 1))).collect();
        out.push(Frame { at: it.to_num(arg(&f, 0))?, ease: curve(word(&f, 1)), decls: Rc::new(compile(all, false)) });
    }
    Ok(out)
}
/// Si vede, o si vedrà.
fn relevant(m: &Motion, now: f64) -> bool {
    let p = m.point(now);
    p.phase < 2 || p.at.is_some()
}

pub static TOOLS: &[Def] = &[
    Def("mNow", 0, |it, _, _| Ok(Value::num(it.host.moves.now))),
    // una curva com'è scritta negli altri browser; niente = non è una curva
    Def("mCurve", 1, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(curve(s.as_str()).map_or(Value::Undef, |c| c.text().into())) }),
    // un movimento nuovo: di chi, di che sua parte, fotogrammi, tempi; torna il suo numero
    Def("mNew", 4, |it, _, a| {
        let n = it.node_of(arg(a, 0)).unwrap_or(Document::ROOT);
        let (part, keys, time) = (it.to_num(arg(a, 1))? as u8, frames(it, arg(a, 2))?, timing(it, arg(a, 3))?);
        it.host.touch();
        Ok(Value::num(it.host.moves.animate((n, part), keys, time) as f64))
    }),
    Def("mWait", 0, |it, _, _| { it.host.moves.ask = true; Ok(Value::Undef) }),
    // partenza, tempo fermo, velocità, se aspetta il fotogramma, avanzamento, ripetizione
    Def("mGet", 1, |it, _, a| {
        let (id, now) = (it.to_num(arg(a, 0))? as u32, it.host.moves.now);
        // non c'è più: vero se l'hanno fermato gli stili, e la pagina non lo sa ancora
        let Some(m) = it.host.moves.find(id) else { return Ok(it.host.moves.notes.iter().any(|n| n.id == id && n.ty == "cancel").into()) };
        let p = m.point(now);
        let v = alloc::vec![opt(m.start), opt(m.hold), Value::num(m.rate), m.wait.into(), opt(p.at), opt(p.at.map(|_| p.turn))];
        Ok(it.new_array(v))
    }),
    Def("mSet", 5, |it, _, a| {
        let (id, start, hold, rate) = (it.to_num(arg(a, 0))? as u32, want(it, arg(a, 1))?, want(it, arg(a, 2))?, it.to_num(arg(a, 3))?);
        let now = it.host.moves.now;
        if let Some(m) = it.host.moves.find(id) {
            m.set(now, start, hold, rate, truthy(arg(a, 4)));
        }
        it.host.touch();
        Ok(Value::Undef)
    }),
    Def("mKeys", 2, |it, _, a| {
        let (id, keys) = (it.to_num(arg(a, 0))? as u32, frames(it, arg(a, 1))?);
        if let Some(m) = it.host.moves.find(id) {
            m.set_keys(Rc::new(keys));
        }
        it.host.touch();
        Ok(Value::Undef)
    }),
    Def("mTime", 2, |it, _, a| {
        let (id, time) = (it.to_num(arg(a, 0))? as u32, timing(it, arg(a, 1))?);
        if let Some(m) = it.host.moves.find(id) {
            m.time = time;
        }
        it.host.touch();
        Ok(Value::Undef)
    }),
    Def("mStop", 1, |it, _, a| {
        let id = it.to_num(arg(a, 0))? as u32;
        it.host.moves.cancel_id(id);
        it.host.touch();
        Ok(Value::Undef)
    }),
    // un movimento dei fogli di stile com'è fatto: i suoi tempi e i suoi fotogrammi
    Def("mRead", 1, |it, _, a| {
        let id = it.to_num(arg(a, 0))? as u32;
        let Some((who, m)) = it.host.moves.all.iter().find_map(|(w, own)| Some((*w, own.iter().find(|m| m.id == id)?))) else { return Ok(Value::Null) };
        let (t, keys, base) = (&m.time, m.keys.clone(), m.ease.clone());
        let time: Vec<Value> = [t.delay, t.end_delay, t.dur, t.iter, t.iter_start].map(Value::num).into_iter().chain([DIRECTIONS[t.dir as usize], FILLS[t.fill as usize]].map(Value::from)).chain([t.ease.text().into()]).collect();
        let mut rows: Vec<Vec<Value>> = match &m.kind {
            Sort::Change { p, name, from, to, .. } => [(0.0, from), (1.0, to)].into_iter().map(|(at, s)| {
                let (k, v) = if *p == props::P::Custom { (name.as_str(), s.custom.get(name.as_str()).map_or(String::new(), |v| text(v, name))) } else { (p.name(), it.host.long(who.0, s, *p)) };
                alloc::vec![Value::num(at), "linear".into(), k.into(), v.into()]
            }).collect(),
            _ => Vec::new(),
        };
        if rows.is_empty() {
            for k in keys.iter() {
                it.more(&rows)?;
                let mut r = alloc::vec![Value::num(k.at), k.ease.as_ref().unwrap_or(&base).text().into()];
                for d in k.decls.iter().filter(|d| d.id != props::P::AnimationTiming) {
                    // un valore solo può servire a mille fotogrammi
                    let v = text(&d.value, &d.name);
                    it.host.doc.toil(v.len() / 8);
                    it.more(&r)?;
                    r.extend([if d.name.is_empty() { d.id.name() } else { &d.name }.into(), v.into()]);
                }
                rows.push(r);
            }
        }
        let mut out = alloc::vec![it.new_array(time)];
        for r in rows {
            it.more(&out)?;
            out.push(it.new_array(r));
        }
        Ok(it.new_array(out))
    }),
    // quelli di un elemento, o di tutto quello che contiene: numero, sorte (0 transizione, 1 `@keyframes`, 2 di uno
    // script), nome, elemento, sua parte
    Def("mList", 2, |it, _, a| {
        let (n, deep) = (it.arg_node(a, 0)?, truthy(arg(a, 1)));
        it.host.layout();
        let h = &it.host;
        let mine = |w: NodeId, part: u8| if n == Document::ROOT { h.live(w) } else if deep { h.contains(n, w) } else { w == n && part == 0 };
        let all: Vec<(u32, i32, String, (NodeId, u8))> = h.moves.all.iter().filter(|(w, _)| mine(w.0, w.1)).flat_map(|(w, own)| own.iter().filter(|m| relevant(m, h.moves.now)).map(|m| (m.id, match &m.kind { Sort::Change { .. } => 0, Sort::Named(_) => 1, Sort::Script => 2 }, m.name(), *w))).collect();
        let mut out = Vec::new();
        for (id, sort, name, w) in all {
            it.more(&out)?;
            out.extend([Value::num(id as f64), Value::Int(sort), name.into(), it.wrap(w.0).into(), Value::Int(w.1 as i32)]);
        }
        Ok(it.new_array(out))
    }),
];
