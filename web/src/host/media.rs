//! `<video>` e `<audio>`: il lettore di ogni elemento, e quello che gli script vedono e comandano.
use super::*;
use crate::mem::Free;
use crate::video::{Player, MOST};

pub struct Media {
    /// La sorgente scelta (la chiave del fotogramma fra le immagini), e il suo posto fra quelle dell'elemento.
    url: String,
    at: usize,
    pub player: Option<Player>,
    /// Gli script possono leggere i suoi fotogrammi.
    clean: bool,
    /// Si è chiesto alla rete.
    asked: bool,
    /// Deve andare: parte appena c'è.
    going: bool,
    /// L'attributo `autoplay`, finché nessuno lo fa partire o lo ferma.
    auto: bool,
    /// La pagina sa già che è pronto.
    ready: bool,
    /// Il codice di `MediaError`; 0 = nessun errore.
    error: u8,
    /// `None` = come dice l'attributo.
    muted: Option<bool>,
    volume: f64,
    rate: f64,
    /// Millisecondo dell'ultimo `timeupdate`.
    told: u32,
    /// Le promesse di `play()`.
    waits: Vec<O>,
    /// Da dove partire, senza un lettore: la pagina non si vedeva e lo si è chiuso, o `currentTime` è arrivato prima.
    left: Option<u32>,
}
impl Default for Media {
    fn default() -> Media {
        Media { url: String::new(), at: 0, player: None, clean: false, asked: false, going: false, auto: false, ready: false, error: 0, muted: None, volume: 1.0, rate: 1.0, told: 0, waits: Vec::new(), left: None }
    }
}
impl Media {
    pub fn mark(&self, st: &mut Marks) {
        st.extend(&self.waits);
    }
    /// Sta suonando, o suonerà: la pulizia lo tiene anche fuori dal documento.
    pub fn busy(&self) -> bool {
        (self.going || self.auto) && self.error == 0
    }
    /// La chiave del fotogramma che si vede, e se gli script lo possono leggere.
    pub fn shown(&self) -> Option<(String, bool)> {
        self.player.as_ref().map(|p| (p.src.clone(), self.clean))
    }
    fn at_end(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.pos as u64 >= p.ms())
    }
}

/// Un tipo come `video/mp4; codecs="avc1.42E01E"` si può aprire? No (""), forse, probabilmente.
pub fn can_play(t: &str) -> &'static str {
    if t.len() > 4096 {
        return "";
    }
    let t = t.to_ascii_lowercase();
    let (kind, rest) = t.split_once(';').unwrap_or((&t, ""));
    const KINDS: &str = " video/mp4 video/webm video/x-m4v video/quicktime video/x-matroska audio/mpeg audio/mp3 audio/mp4 audio/m4a audio/x-m4a audio/aac audio/ogg audio/opus audio/webm audio/wav audio/x-wav audio/wave audio/flac audio/x-flac ";
    if kind.trim().is_empty() || !KINDS.contains(&alloc::format!(" {} ", kind.trim())) {
        return "";
    }
    const CODECS: &[&str] = &["avc1", "avc3", "hvc1", "hev1", "vp8", "vp08", "vp9", "vp09", "av01", "mp4a.40", "mp4a.67", "mp4a.69", "mp4a.6b", "ac-3", "ec-3", "mp3", "opus", "vorbis", "flac", "1"];
    match rest.split_once("codecs") {
        None => "maybe",
        Some((_, c)) if c.trim_matches([' ', '=', '"', '\'']).split(',').all(|c| CODECS.iter().any(|k| c.trim().starts_with(k))) => "probably",
        _ => "",
    }
}
/// Le sorgenti di un filmato, in ordine: il suo indirizzo, o quelle dei `<source>` che si possono aprire.
pub fn sources(doc: &Document, n: NodeId) -> Vec<&str> {
    let src = |n: NodeId| doc.element(n).and_then(|e| e.attr("src")).map(|s| s.trim()).filter(|s| !s.is_empty());
    match src(n) {
        Some(s) => alloc::vec![s],
        None => doc.find_all_in(n, "source").into_iter().filter(|k| doc.element(*k).and_then(|e| e.attr("type")).is_none_or(|t| !can_play(t).is_empty())).filter_map(src).collect(),
    }
}
/// Filmati che si scaricano senza che nessuno li abbia fatti partire.
const EAGER: usize = 4;

impl Interp {
    fn media(&mut self, n: NodeId) -> &mut Media {
        self.host.media.entry(n).or_default()
    }
    fn muted(&mut self, n: NodeId) -> bool {
        let quiet = self.host.attr(n, "muted").is_some();
        self.media(n).muted.unwrap_or(quiet)
    }
    /// Può partire: un filmato che non si sente sempre, il resto solo dopo che chi guarda ha toccato la pagina.
    fn allowed(&mut self, n: NodeId) -> bool {
        self.host.acted || self.host.doc.element(n).is_some_and(|e| e.name == "video") && self.muted(n) || self.media(n).player.as_ref().is_some_and(|p| p.audio.is_none())
    }
    /// L'elemento ha la sua sorgente, o ne ha una nuova (`again` = si riparte comunque).
    pub fn start_media(&mut self, n: NodeId, again: bool) {
        self.pick(n, 0, again);
    }
    fn pick(&mut self, n: NodeId, at: usize, again: bool) {
        let h = &self.host;
        let url = sources(&h.doc, n).get(at).and_then(|s| h.resolve(s)).map_or(String::new(), |u| u.as_string());
        let (auto, wait) = (h.attr(n, "autoplay").is_some(), h.attr(n, "preload") == Some("none") || h.attr(n, "poster").is_some());
        let few = h.media.values().filter(|m| m.asked).count() < EAGER;
        let m = self.media(n);
        if m.url == url && !again && at == 0 {
            return;
        }
        let old = core::mem::take(m);
        *m = Media { url, at, auto, going: at > 0 && old.going, muted: old.muted, volume: old.volume, rate: old.rate, left: old.left.filter(|_| old.url.is_empty()), ..Media::default() };
        if at > 0 {
            m.waits = old.waits;
        } else {
            let o = self.wrap(n);
            let rate = self.slot(o, "rate").map_or(Ok(1.0), |v| self.to_num(&v)).unwrap_or(1.0);
            self.media(n).rate = rate;
            self.answer(old.waits, Some(("AbortError", "The play() request was interrupted by a new load request.")));
            let was = !old.url.is_empty();
            for (ty, tell) in [("abort", was && old.error == 0), ("emptied", was), ("timeupdate", old.player.is_some_and(|p| p.pos > 0)), ("ratechange", rate != old.rate)] {
                if tell {
                    self.later(n, ty);
                }
            }
        }
        if self.media(n).busy() || few && !wait {
            self.ask_media(n);
        }
    }
    /// Senza memoria per un altro filmato resta la locandina: meglio che fermare il sistema.
    fn ask_media(&mut self, n: NodeId) {
        let room = crate::video::roomy(Free(self.free));
        let m = self.media(n);
        if !m.asked && !m.url.is_empty() && room {
            m.asked = true;
            let (url, new) = (m.url.clone(), !m.ready);
            if new {
                self.later(n, "loadstart");
            }
            self.host.ask_media(n, &url);
        }
    }
    /// La pagina non si vede più: i decoder si spengono, e se la si è lasciata (`gone`) o la memoria è poca si chiudono
    /// anche i file.
    pub fn rest_media(&mut self, gone: bool) {
        let free = Free(self.free);
        for m in self.host.media.values_mut() {
            let Some(p) = &mut m.player else { continue };
            p.rest();
            if gone || crate::video::crowded(free) {
                (m.left, m.asked, m.player) = (Some(p.pos), false, None);
            }
        }
    }
    /// La pagina è tornata davanti: si riapre quello che si era chiuso, al punto in cui era.
    pub fn wake_media(&mut self) {
        let all: Vec<NodeId> = self.host.media.iter().filter(|m| m.1.left.is_some()).map(|m| *m.0).collect();
        all.into_iter().for_each(|n| self.ask_media(n));
    }
    /// Risponde a chi aspetta `play()`.
    fn answer(&mut self, waits: Vec<O>, why: Option<(&str, &str)>) {
        waits.iter().for_each(|p| self.hold(&(*p).into()));
        for p in waits {
            match why {
                None => self.settle(p, true, Value::Undef),
                Some((name, msg)) => {
                    let e: Result<(), Value> = self.dom_error(name, msg);
                    self.settle(p, false, e.err().unwrap_or_default());
                }
            }
        }
    }
    /// È arrivato il file, o non arriva.
    pub fn media_in(&mut self, n: NodeId, url: &str, body: Option<Vec<u8>>, clean: bool) {
        if self.host.media.get(&n).is_none_or(|m| m.url != url) {
            return;
        }
        let (player, used) = timed(self.time, || body.and_then(|b| Player::open(url.into(), &b, Free(self.free))));
        self.tired(used);
        let (more, poster) = (sources(&self.host.doc, n).len(), self.host.attr(n, "poster").is_some());
        let m = self.media(n);
        if player.is_none() {
            if m.at + 1 < more {
                return self.pick(n, self.host.media[&n].at + 1, true);
            }
            (m.error, m.going) = (4, false);
            let waits = core::mem::take(&mut m.waits);
            self.answer(waits, Some(("NotSupportedError", "Failed to load because no supported source was found.")));
            return self.later(n, "error");
        }
        (m.player, m.clean) = (player, clean);
        if let Some((at, p)) = m.left.take().zip(m.player.as_mut()) {
            p.seek(at);
        }
        if !core::mem::replace(&mut m.ready, true) {
            // con una locandina il primo fotogramma si vede solo quando parte
            if !poster {
                self.film(n);
            }
            for ty in ["durationchange", "loadedmetadata", "loadeddata", "canplay", "canplaythrough"] {
                self.later(n, ty);
            }
        }
        if self.media(n).auto && self.allowed(n) {
            self.media(n).going = true;
            self.later(n, "play");
        }
        if self.media(n).going {
            self.roll(n);
        }
    }
    /// Mette fra le immagini il fotogramma di adesso.
    fn film(&mut self, n: NodeId) {
        let Host { media, show, .. } = &mut self.host;
        let Some(p) = media.get(&n).and_then(|m| m.player.as_ref()) else { return };
        if let Some(s) = p.movie.as_ref().and_then(|m| m.shot.clone()) {
            let new = show.images.find(&p.src).is_none();
            show.images.replace(&p.src, s);
            if new {
                self.host.touch();
            }
        }
    }
    /// Parte, se può.
    fn roll(&mut self, n: NodeId) {
        let ok = self.allowed(n);
        let m = self.media(n);
        let Some(p) = &mut m.player else { return };
        m.auto = false;
        if !ok {
            m.going = false;
            let waits = core::mem::take(&mut m.waits);
            return self.answer(waits, Some(NOT_ALLOWED));
        }
        p.playing = true;
        let ty = if p.seeking() { "waiting" } else { "playing" };
        self.sound(n);
        self.film(n);
        self.later(n, ty);
    }
    /// La pagina sa che va: chi aspettava `play()` prosegue.
    pub fn rolling(&mut self, n: NodeId) {
        let waits = self.host.media.get_mut(&n).map(|m| core::mem::take(&mut m.waits));
        self.answer(waits.unwrap_or_default(), None);
    }
    /// Il suono si sente solo a velocità normale.
    fn sound(&mut self, n: NodeId) {
        let quiet = self.muted(n);
        let m = self.media(n);
        let on = !quiet && m.volume > 0.0 && m.rate == 1.0;
        if let Some(p) = &mut m.player {
            p.sound = on;
        }
    }
    fn changed_media(&mut self, n: NodeId, ty: &str, new: bool) {
        if new {
            self.sound(n);
            self.later(n, ty);
        }
    }
    fn play_media(&mut self, n: NodeId) -> O {
        let p = self.new_promise();
        self.hold(&p.into());
        if !self.allowed(n) {
            self.answer(alloc::vec![p], Some(NOT_ALLOWED));
            return p;
        }
        let m = self.media(n);
        let was = core::mem::replace(&mut m.going, true);
        m.auto = false;
        m.waits.push(p);
        if m.at_end() {
            self.seek(n, 0.0);
        }
        if !was {
            self.later(n, "play");
        }
        let m = self.media(n);
        match (&m.player, m.error != 0 || m.url.is_empty()) {
            (Some(p), _) if p.playing && !p.seeking() => self.rolling(n),
            (Some(_), _) => self.roll(n),
            (None, true) => {
                m.going = false;
                let waits = core::mem::take(&mut m.waits);
                self.answer(waits, Some(("NotSupportedError", "The element has no supported sources.")));
            }
            (None, false) => self.ask_media(n),
        }
        p
    }
    pub fn pause_media(&mut self, n: NodeId) {
        let Some(m) = self.host.media.get_mut(&n) else { return };
        m.auto = false;
        if !core::mem::take(&mut m.going) {
            return;
        }
        if let Some(p) = &mut m.player {
            p.playing = false;
        }
        let waits = core::mem::take(&mut m.waits);
        self.answer(waits, Some(("AbortError", "The play() request was interrupted by a call to pause().")));
        self.later(n, "timeupdate");
        self.later(n, "pause");
    }
    /// Chi guarda ha cliccato un filmato coi comandi: parte o si ferma.
    pub fn toggle_media(&mut self, n: NodeId) {
        if self.media(n).going {
            self.pause_media(n);
        } else {
            self.play_media(n);
        }
    }
    fn seek(&mut self, n: NodeId, secs: f64) {
        let m = self.media(n);
        let ms = (secs * 1000.0).max(0.0) as u32;
        let Some(p) = &mut m.player else {
            m.left = Some(ms);
            return;
        };
        p.seek(ms.min(p.ms() as u32));
        // il punto si trova nei prossimi giri: `seeked` lo dice `run_media`
        let going = p.playing;
        self.later(n, "seeking");
        if going {
            self.later(n, "waiting");
        }
    }
    /// I filmati hanno tenuto fermo il sistema `used` millisecondi: se sono tanti, poi riposano altrettanto.
    fn tired(&mut self, used: f64) {
        if used > HEAVY {
            self.host.lull.0 = self.clock() + used;
        }
    }
    /// Passano `dt` millisecondi; vero se c'è un fotogramma nuovo.
    pub fn run_media(&mut self, dt: u32) -> bool {
        let dt = self.host.lull.1.saturating_add(dt);
        let rest = self.clock() < self.host.lull.0;
        self.host.lull.1 = if rest { dt } else { 0 };
        if rest {
            return false;
        }
        let busy = |p: &Player| p.playing || p.seeking();
        // se uno che deve andare aspetta la memoria, la cedono quelli in pausa
        let (all, shown) = (&mut self.host.media, !self.host.hidden);
        if shown && all.values().filter_map(|m| m.player.as_ref()).any(|p| busy(p) && p.resting()) {
            all.values_mut().filter_map(|m| m.player.as_mut()).filter(|p| !busy(p)).for_each(Player::rest);
        }
        let on: Vec<NodeId> = all.iter().filter(|m| m.1.player.as_ref().map_or(m.1.going && !m.1.asked, busy)).map(|m| *m.0).collect();
        let (mut new, mut all, now) = (false, 0.0, self.time);
        for n in on {
            let looped = self.host.attr(n, "loop").is_some();
            let m = self.media(n);
            let Some(p) = &mut m.player else {
                self.ask_media(n);
                continue;
            };
            p.looped = looped;
            let (was, seek, from) = (p.playing, p.seeking(), p.pos);
            let (shot, used) = timed(now, || p.advance((dt as f64 * m.rate) as u32, shown));
            p.most = if used > HEAVY { 1 } else { (p.most * 2).min(MOST) };
            all += used;
            let (pos, over, again) = (p.pos, was && !p.playing, looped && p.pos < from);
            let found = again || seek && !p.seeking();
            let tell = over || found || pos.abs_diff(m.told) >= 250;
            if tell {
                m.told = pos;
            }
            m.going &= !over;
            if shot {
                self.film(n);
                new = true;
            }
            let go = found && was;
            for (ty, _) in [("seeking", again), ("waiting", again), ("timeupdate", tell), ("seeked", found), ("canplay", found), ("playing", go), ("canplaythrough", found), ("pause", over), ("ended", over)].iter().filter(|x| x.1) {
                self.tell(n, ty, 0);
            }
            if go {
                self.rolling(n);
                self.checkpoint();
            }
        }
        self.tired(all);
        new
    }
    /// Un numero vero, o `TypeError`.
    fn finite(&mut self, v: &Value, what: &str) -> Result<f64, Value> {
        match self.to_num(v)? {
            x if x.is_finite() => Ok(x),
            _ => self.fail("TypeError", &brief!("Failed to set the '{what}' property on 'HTMLMediaElement': The provided double value is non-finite.")),
        }
    }
    fn ranges(&mut self, n: NodeId) -> Res {
        let end = self.media(n).player.as_ref().map(|p| Value::num(p.ms() as f64 / 1000.0));
        self.js(window::JS_WINDOW, "ranges", &Value::Undef, &end.map_or(Vec::new(), |e| alloc::vec![Value::Int(0), e]))
    }
    fn film_size(&mut self, n: NodeId) -> (u32, u32) {
        self.media(n).player.as_ref().and_then(|p| p.movie.as_ref()).map_or((0, 0), |m| (m.w, m.h))
    }
}

/// Millisecondi di un passo dei filmati oltre i quali la scrivania è ferma davvero (un processore lento, con un film a
/// 1080 righe, ne prende 225).
const HEAVY: f64 = 250.0;

/// Fa un lavoro e dice quanti millisecondi ha preso (zero se manca l'orologio).
fn timed<T>(now: Option<fn() -> f64>, f: impl FnOnce() -> T) -> (T, f64) {
    let now = || now.map_or(0.0, |n| n());
    let (t, r) = (now(), f());
    (r, now() - t)
}

const NOT_ALLOWED: (&str, &str) = ("NotAllowedError", "play() failed because the user didn't interact with the document first.");
const SEEK: Def = def!(set el "currentTime" |it, n, v| { let s = it.finite(v, "currentTime")?; it.seek(n, s) });
pub static MEDIA: &[Def] = &[
    def!(fun el "play" 0 |it, n, _a| it.play_media(n)),
    def!(fun el "pause" 0 |it, n, _a| it.pause_media(n)),
    def!(fun el "load" 0 |it, n, _a| it.start_media(n, true)),
    def!(fun el "canPlayType" 1 |it, _n, a| can_play(it.arg_str(a, 0)?.as_str())),
    def!(fun el "fastSeek" 1 |it, n, a| { let s = it.finite(arg(a, 0), "currentTime")?; it.seek(n, s) }),
    def!(fun el "addTextTrack" 1 |it, _n, _a| it.new_obj()),
    def!(get el "currentTime" |it, n| { let m = it.media(n); Value::num(m.player.as_ref().map_or(m.left.unwrap_or(0), |p| p.pos) as f64 / 1000.0) }),
    SEEK,
    def!(get el "duration" |it, n| Value::num(it.media(n).player.as_ref().map_or(f64::NAN, |p| p.ms() as f64 / 1000.0))),
    def!(get el "paused" |it, n| !it.media(n).going),
    def!(get el "ended" |it, n| it.host.attr(n, "loop").is_none() && it.media(n).at_end()),
    def!(get el "seeking" |it, n| it.media(n).player.as_ref().is_some_and(Player::seeking)),
    def!(get el "volume" |it, n| Value::num(it.media(n).volume)),
    def!(set el "volume" |it, n, v| {
        let x = it.finite(v, "volume")?;
        if !(0.0..=1.0).contains(&x) {
            return it.dom_error("IndexSizeError", &brief!("Failed to set the 'volume' property on 'HTMLMediaElement': The volume provided ({}) is outside the range [0, 1].", num_str(x)));
        }
        let was = core::mem::replace(&mut it.media(n).volume, x);
        it.changed_media(n, "volumechange", was != x)
    }),
    def!(get el "muted" |it, n| it.muted(n)),
    def!(set el "muted" |it, n, v| { let was = it.muted(n); it.media(n).muted = Some(truthy(v)); it.changed_media(n, "volumechange", was != truthy(v)) }),
    def!(get el "playbackRate" |it, n| Value::num(it.media(n).rate)),
    def!(set el "playbackRate" |it, n, v| {
        let x = it.finite(v, "playbackRate")?.clamp(0.0, 16.0);
        let was = core::mem::replace(&mut it.media(n).rate, x);
        it.changed_media(n, "ratechange", was != x)
    }),
    def!(get el "defaultPlaybackRate" |it, n| { let o = it.wrap(n); it.slot(o, "rate").unwrap_or(Value::Int(1)) }),
    def!(set el "defaultPlaybackRate" |it, n, v| { let x = it.finite(v, "defaultPlaybackRate")?; let o = it.wrap(n); it.set_slot(o, "rate", Value::num(x)) }),
    def!(get el "readyState" |it, n| it.media(n).player.as_ref().map_or(0, |p| if p.seeking() { 1 } else { 4 })),
    def!(get el "networkState" |it, n| { let m = it.media(n); if m.error != 0 { 3 } else if m.url.is_empty() { 0 } else if m.asked && m.player.is_none() { 2 } else { 1 } }),
    def!(get el "error" |it, n| {
        let code = it.media(n).error as i32;
        if code == 0 {
            return Ok(Value::Null);
        }
        let o = it.new_obj();
        it.set_raw(o, "code", Value::Int(code), WEC);
        it.set_raw(o, "message", "MEDIA_ELEMENT_ERROR: Format error".into(), WEC);
        o
    }),
    def!(get el "buffered" |it, n| it.ranges(n)?),
    def!(get el "seekable" |it, n| it.ranges(n)?),
    def!(get el "played" |it, n| it.ranges(n)?),
    def!(get el "currentSrc" |it, n| it.media(n).url.clone()),
    def!(get el "textTracks" |it, n| { let o = it.wrap(n); let v = it.js(window::JS_WINDOW, "tracks", &Value::Undef, &[])?; it.once(o, "tracks", |_| v) }),
    def!(get el "srcObject" |it, n| { let o = it.wrap(n); it.slot(o, "source").unwrap_or(Value::Null) }),
    def!(set el "srcObject" |it, n, v| { let o = it.wrap(n); it.set_slot(o, "source", v.clone()) }),
    def!(get el "preservesPitch" |_it, _n| true),
    def!(get el "videoWidth" |it, n| it.film_size(n).0),
    def!(get el "videoHeight" |it, n| it.film_size(n).1),
];
