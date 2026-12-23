//! Bluetooth classico: abbinamento (semplice, o col codice dei vecchi), canali L2CAP, tastiere, mouse e gamepad
//! (HID), cuffie e casse (A2DP, con SBC) e i loro tasti (AVRCP). Come nel modo LE, ogni collegamento ha una
//! procedura che si legge dall'alto in basso; ciò che chiede l'altro si risponde subito in `hear`.
use super::*;
use crate::sbc::Encoder;

/// Messaggio più lungo che accettiamo.
pub const MTU: u16 = 2048;
const SDP: u16 = 0x01;
const CONTROL: u16 = 0x11;
const INTERRUPT: u16 = 0x13;
const AVCTP: u16 = 0x17;
const AVDTP: u16 = 0x19;
/// Una chiave più corta si indovina.
const KEY: u8 = 7;
/// SBC come lo mandiamo: 44,1 kHz, stereo unito, 16 blocchi, 8 bande, a orecchio.
const SBC: [u8; 2] = [0x21, 0x15];
const BITPOOL: u8 = 53;
/// Pacchetti di suono in attesa, oltre i quali il collegamento non ce la fa e si salta.
const BACKLOG: usize = 24;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Chiesto da noi, o da loro prima che ci si fidi.
    Asked,
    Knocking(u8),
    /// Ci si mette d'accordo: detto il nostro, detto il loro.
    Setup(bool, bool),
}

const OPEN: Phase = Phase::Setup(true, true);

struct Chan {
    psm: u16,
    mine: u16,
    his: u16,
    mtu: usize,
    phase: Phase,
}

/// Il suono verso l'altro: la sua presa, quanto comprime, a che punto è.
#[derive(Default)]
struct Av {
    /// Scelta la presa e il modo.
    set: bool,
    open: bool,
    running: bool,
    bitpool: u8,
    seat: u8,
}

#[derive(Default)]
pub struct State {
    what: What,
    pub size: Option<u8>,
    auth: Option<u8>,
    /// Cosa sa fare l'altro: tasti e schermo, sicurezza chiesta.
    io: (u8, u8),
    key: Option<([u8; 16], u8)>,
    /// Il codice dei vecchi: quanti provati.
    pins: u8,
    /// Cifrato davvero: da qui ci si fida.
    trusted: bool,
    chans: Vec<Chan>,
    ids: u8,
    av: Av,
    play: bool,
    /// Chi vuole sapere se si suona (numero della domanda).
    watch: Option<u8>,
}

impl State {
    pub fn start(&mut self, what: What, play: bool) {
        (self.what, self.play) = (what, play);
    }

    fn open(&self, psm: u16) -> Option<&Chan> {
        self.chans.iter().find(|c| c.psm == psm && c.phase == OPEN)
    }

    /// Il canale del suono è il secondo dello stesso numero.
    fn media(&self) -> Option<&Chan> {
        self.chans.iter().filter(|c| c.psm == AVDTP).nth(1).filter(|c| c.phase == OPEN && self.av.open)
    }

    fn id(&mut self) -> u8 {
        self.ids = self.ids % 0xFE + 1;
        self.ids
    }
}

/// Il suono in partenza: campioni che non fanno ancora un pezzo, pezzi che non fanno ancora un pacchetto.
#[derive(Default)]
pub struct Sound {
    to: u16,
    enc: Option<Encoder>,
    pcm: Vec<i16>,
    pack: Vec<u8>,
    frames: u8,
    seq: u16,
    time: u32,
}

/// Cosa c'è da fare per un collegamento in uso.
enum Todo {
    Leds(u8),
    Run(bool),
    /// La presa del suono si è chiusa: si rifà.
    Again,
    Lost,
}

impl Host {
    /// Eventi che riguardano un classico.
    pub(super) fn classic(&mut self, e: Event) {
        let find = |a: &[u8; 6]| self.conns.iter().position(|c| c.link.kind == CLASSIC && c.link.addr == *a);
        match e {
            Event::Connected { status: 0, handle, addr } => self.linked(handle, CLASSIC, addr),
            Event::Connected { addr, .. } if self.air == Air::Connect(addr, false) => self.unreached(),
            Event::Knock(a) => {
                let ours = self.bonds.iter().any(|b| !b.le() && b.addr == a) && !self.busy_with(&a);
                let wanted = self.target.as_ref().is_some_and(|t| t.kind == CLASSIC && t.addr == a);
                if self.on && (ours || wanted) {
                    // Il ritmo lo diamo noi.
                    self.ask(op::ACCEPT, &[&a[..], &[0]].concat());
                } else {
                    self.ask(op::REJECT, &[&a[..], &[0x0F]].concat());
                }
            }
            Event::Authenticated { status, handle } => {
                if let Some(c) = self.conns.iter().find(|c| c.handle == handle) {
                    c.link.b.borrow_mut().classic.auth = Some(status);
                }
            }
            Event::WantKey(a) => {
                let known = find(&a).filter(|&k| !self.conns[k].pairing).and_then(|_| self.bonds.iter().find(|b| !b.le() && b.addr == a));
                match known.map(|b| [&a[..], &b.key[10..]].concat()) {
                    Some(v) => self.ask(op::LINK_KEY, &v),
                    None => self.ask(op::LINK_KEY_NO, &a),
                }
            }
            Event::NewKey { addr, key, kind } => {
                if let Some(k) = find(&addr) {
                    self.conns[k].link.b.borrow_mut().classic.key = Some((key, kind));
                }
            }
            Event::WantIo(a) => {
                let what = find(&a).filter(|&k| self.conns[k].pairing).map(|k| self.conns[k].link.b.borrow().classic.what);
                match what {
                    // Schermo e sì/no, niente fuori banda, ricordare; con una tastiera si pretende il numero.
                    Some(w) => self.ask(op::IO_CAPABILITY, &[&a[..], &[1, 0, if matches!(w, What::Keyboard | What::Input) { 5 } else { 4 }]].concat()),
                    None => self.ask(op::IO_CAPABILITY_NO, &[&a[..], &[0x18]].concat()),
                }
            }
            Event::Io { addr, io, auth } => {
                if let Some(k) = find(&addr) {
                    self.conns[k].link.b.borrow_mut().classic.io = (io, auth);
                }
            }
            Event::Confirm(a, n) => {
                let k = find(&a).filter(|&k| self.conns[k].pairing);
                let io = k.map(|k| self.conns[k].link.b.borrow().classic.io);
                match io {
                    // Un altro schermo: decide la persona. Chi non ne ha non può mostrare niente.
                    Some((1, _)) => self.step_of(&a, Step::Compare(n % 1_000_000)),
                    Some(_) => self.ask(op::CONFIRM, &a),
                    None => self.ask(op::CONFIRM_NO, &a),
                }
            }
            Event::Show(a, n) => self.step_of(&a, Step::Type(n % 1_000_000)),
            Event::WantPasskey(a) => self.ask(op::PASSKEY_NO, &a),
            Event::WantPin(a) => {
                let Some(k) = find(&a).filter(|&k| self.conns[k].pairing) else { return self.ask(op::PIN_NO, &a) };
                let (what, n) = {
                    let c = &mut self.conns[k].link.b.borrow_mut().classic;
                    c.pins += 1;
                    (c.what, c.pins)
                };
                let pin = if matches!(what, What::Keyboard | What::Input) {
                    let n = (u64::from_le_bytes(core::array::from_fn(|i| (self.rnd)()[i])) % 1_000_000) as u32;
                    self.step_of(&a, Step::Type(n));
                    format!("{n:06}")
                } else {
                    // Chi non ha tasti ne ha uno di fabbrica: quasi sempre questi.
                    (if n % 2 == 1 { "0000" } else { "1234" }).into()
                };
                let mut p = [0; 16];
                p[..pin.len()].copy_from_slice(pin.as_bytes());
                self.ask(op::PIN, &[&a[..], &[pin.len() as u8], &p].concat());
            }
            _ => {}
        }
    }

    fn step_of(&mut self, a: &[u8; 6], s: Step) {
        self.conns.iter().filter(|c| c.pairing && c.link.addr == *a).for_each(|c| c.link.step(s));
    }

    /// Le cuffie o casse pronte a suonare: chi sono.
    pub fn speaker(&self) -> Option<&Bond> {
        let c = self.conns.iter().find(|c| c.close.is_none() && !c.pairing && c.link.b.borrow().classic.media().is_some())?;
        self.bonds.iter().find(|b| b.addr == c.who)
    }

    /// Si vuole suonare, o basta.
    pub fn play(&mut self, on: bool) {
        if core::mem::replace(&mut self.play, on) != on {
            self.conns.iter().for_each(|c| c.link.playing(on));
            self.sound.to = 0;
        }
    }

    /// C'è posto per altro suono? Se no conviene tenerselo ancora: ciò che non ci sta si perde.
    pub fn roomy(&self) -> bool {
        self.conns.iter().find(|c| c.close.is_none() && c.link.b.borrow().classic.media().is_some()).is_none_or(|c| c.link.b.borrow().out.len() + c.out.len() < BACKLOG - 1)
    }

    /// Suono per `speaker`: 44,1 kHz, sinistra e destra. Se non è ancora pronto a riceverlo, si perde.
    pub fn sound(&mut self, pcm: &[i16]) {
        let s = &mut self.sound;
        let Some(c) = self.conns.iter_mut().find(|c| c.close.is_none() && c.link.b.borrow().classic.media().is_some()) else { return };
        let mut b = c.link.b.borrow_mut();
        let (his, mtu, bitpool) = match b.classic.media() {
            Some(m) if b.classic.av.running => (m.his, m.mtu, b.classic.av.bitpool),
            _ => return s.to = 0,
        };
        if s.to != c.handle {
            *s = Sound { to: c.handle, enc: Some(Encoder::new(bitpool)), seq: s.seq, time: s.time, ..Default::default() };
        }
        let Some(enc) = &mut s.enc else { return };
        s.pcm.extend_from_slice(pcm);
        let most = ((mtu.min(1000).saturating_sub(13)) / enc.size()).clamp(1, 15) as u8;
        let whole = s.pcm.len() / 256 * 256;
        for f in s.pcm[..whole].chunks_exact(256) {
            if s.pack.is_empty() {
                // Intestazione RTP: tipo 96, numero, ora, chi siamo; poi quanti pezzi.
                s.pack.extend_from_slice(&[0x80, 0x60]);
                s.pack.extend_from_slice(&s.seq.to_be_bytes());
                s.pack.extend_from_slice(&s.time.to_be_bytes());
                s.pack.extend_from_slice(&[0, 0, 0, 1, 0]);
            }
            enc.frame(f, &mut s.pack);
            s.frames += 1;
            s.time = s.time.wrapping_add(128);
            if s.frames == most {
                s.pack[12] = s.frames;
                (s.frames, s.seq) = (0, s.seq.wrapping_add(1));
                let p = core::mem::take(&mut s.pack);
                if b.out.len() + c.out.len() < BACKLOG {
                    b.out.push_back((his, p));
                }
            }
        }
        s.pcm.drain(..whole);
    }
}

impl Link {
    pub(super) fn confirm(&self, yes: bool) {
        let mut b = self.b.borrow_mut();
        if self.kind == CLASSIC {
            b.cmds.push((if yes { op::CONFIRM } else { op::CONFIRM_NO }, self.addr.to_vec()));
            b.step = Some(Step::Working);
        } else {
            b.answer = Some(yes);
        }
    }

    fn playing(&self, on: bool) {
        let mut b = self.b.borrow_mut();
        b.classic.play = on;
        if let (Some(t), Some(his)) = (b.classic.watch.take(), b.classic.open(AVCTP).map(|c| c.his)) {
            let m = avc(t, 0x0D, 0x31, &[1, on as u8 + (!on) as u8 * 2]);
            b.out.push_back((his, m));
        }
    }

    /// Un messaggio su un canale fisso (1) o aperto.
    pub(super) fn hear(&self, cid: u16, m: &[u8]) {
        let b = &mut *self.b.borrow_mut();
        if cid == 1 {
            let mut m = m;
            while let [op, id, l0, l1, rest @ ..] = m {
                let n = u16::from_le_bytes([*l0, *l1]) as usize;
                let Some(p) = rest.get(..n) else { break };
                signal(b, *op, *id, p);
                m = &rest[n..];
            }
            return;
        }
        let Some(k) = b.classic.chans.iter().position(|c| c.mine == cid && matches!(c.phase, Phase::Setup(..))) else { return };
        let (psm, his, mtu) = (b.classic.chans[k].psm, b.classic.chans[k].his, b.classic.chans[k].mtu);
        let ours = b.classic.chans[k].mine & 0x8000 != 0;
        match psm {
            // Il canale delle nostre domande, o quello delle loro.
            SDP if ours && b.inbox.len() < 16 => b.inbox.push_back((SDP, m.to_vec())),
            SDP if !ours => b.out.extend(sdp::answer(m, mtu).map(|r| (his, r))),
            INTERRUPT if b.classic.trusted && m[0] == 0xA1 && !b.inputs.maps.is_empty() => {
                let numbered = b.inputs.maps[0].numbered();
                let (id, r) = if numbered { (m.get(1).copied().unwrap_or(0), m.get(2..).unwrap_or(&[])) } else { (0, &m[1..]) };
                b.inputs.read(0, id, r, &mut b.input);
            }
            // Il primo canale audio porta i comandi; sul secondo parliamo solo noi.
            AVDTP if b.classic.chans.iter().position(|c| c.psm == AVDTP) == Some(k) && m.len() >= 2 => {
                if m[0] & 3 != 0 {
                    if b.inbox.len() < 16 {
                        b.inbox.push_back((AVDTP, m.to_vec()));
                    }
                } else if m[0] & 0xC == 0 {
                    let r = asked(&mut b.classic, m);
                    b.out.push_back((his, r));
                }
            }
            AVCTP if b.classic.trusted => {
                if let Some(r) = button(b, m) {
                    b.out.push_back((his, r));
                }
            }
            _ => {}
        }
    }

    /// Procedura di un classico, dal collegamento in poi. `ours`: l'abbiamo chiamato noi.
    pub(super) async fn classic(self: Rc<Self>, known: Option<Bond>, name: String, ours: bool) -> Result<Infallible, Why> {
        let new = known.is_none();
        if new {
            self.step(Step::Working);
        }
        self.trust(new).await?;
        let (desc, audio) = match &known {
            Some(b) => (b.map.clone(), b.what == What::Audio),
            None => {
                self.step(Step::Working);
                self.services().await?
            }
        };
        let map = Map::new(&desc);
        let what = if audio { What::Audio } else { kind_of(map.as_slice()).ok_or("non sappiamo ancora usarlo")? };
        if let Some(m) = map {
            self.b.borrow_mut().inputs.maps = vec![m];
            // Chi ha chiamato apre lui, di solito.
            for psm in [CONTROL, INTERRUPT] {
                self.channel(psm, if ours { 0 } else { 3_000 }).await?;
            }
        }
        if audio {
            self.audio(ours).await?;
        }
        {
            let mut b = self.b.borrow_mut();
            b.ready = Some(what);
            if new {
                let Some((k, _)) = b.classic.key else { return Err("non sa ricordare l'abbinamento") };
                let mut key = [0; 26];
                key[10..].copy_from_slice(&k);
                let map = if b.inputs.maps.is_empty() { Vec::new() } else { desc };
                (b.bond, b.step) = (Some(Bond { addr: self.addr, kind: CLASSIC, name, what, key, irk: None, map }), Some(Step::Done));
            }
        }
        let (mut lit, mut rest) = (0, 0);
        loop {
            let todo = self.wait(u64::MAX / 2, |b| {
                let c = &b.classic;
                let hid = !b.inputs.maps.is_empty();
                if hid && c.open(INTERRUPT).is_none() || audio && c.open(AVDTP).is_none() {
                    return Some(Todo::Lost);
                }
                if hid && b.leds != lit {
                    return Some(Todo::Leds(b.leds));
                }
                if !audio || b.now < rest {
                    return None;
                }
                if c.media().is_none() {
                    return Some(Todo::Again);
                }
                (c.play != c.av.running).then_some(Todo::Run(c.play))
            });
            match todo.await {
                Some(Todo::Leds(on)) => {
                    lit = on;
                    let mut b = self.b.borrow_mut();
                    let r = b.inputs.maps[0].leds(on);
                    if let (Some((id, r)), Some(his)) = (r, b.classic.open(INTERRUPT).map(|c| c.his)) {
                        let head = if id == 0 { &[0xA2][..] } else { &[0xA2, id] };
                        b.out.push_back((his, [head, &r].concat()));
                    }
                }
                Some(Todo::Run(on)) => {
                    let seat = self.b.borrow().classic.av.seat;
                    let ok = self.av(if on { 7 } else { 9 }, &[seat << 2]).await?.is_ok();
                    let mut b = self.b.borrow_mut();
                    if ok {
                        b.classic.av.running = on;
                    } else {
                        rest = b.now + 1_000;
                    }
                }
                Some(Todo::Again) => {
                    self.b.borrow_mut().classic.av = Av::default();
                    self.audio(false).await?;
                }
                Some(Todo::Lost) => return Err(LOST),
                None => {}
            }
        }
    }

    /// Chi è davvero, e da qui tutto cifrato.
    async fn trust(&self, new: bool) -> Result<(), Why> {
        let handle = self.handle.to_le_bytes();
        for _ in 0..3 {
            if self.b.borrow().crypt == Some(0) {
                break;
            }
            {
                let mut b = self.b.borrow_mut();
                b.classic.auth = None;
                b.cmds.push((op::AUTHENTICATE, handle.to_vec()));
            }
            // Intanto può cominciare lui: vale lo stesso.
            let got = self.wait(PERSON_MS, |b| b.classic.auth.or((b.crypt == Some(0)).then_some(0))).await.ok_or(SILENT)?;
            match got {
                0 => {}
                // Ci siamo chiamati insieme: si riprova fra un attimo.
                0x23 | 0x2A | 0x3A => {
                    self.wait(300, |_| None::<()>).await;
                    continue;
                }
                5 | 6 | 0x18 if !new => return Err(FORGOT),
                5 if self.b.borrow().classic.pins == 1 && !matches!(self.b.borrow().classic.what, What::Keyboard | What::Input) => continue,
                5 => return Err("il codice non è giusto"),
                8 | 0x10 | 0x22 => return Err(SILENT),
                _ => return Err("ha rifiutato l'abbinamento"),
            }
            {
                let mut b = self.b.borrow_mut();
                if b.crypt != Some(0) {
                    b.crypt = Some(WAIT);
                    b.cmds.push((op::ENCRYPT, [&handle[..], &[1]].concat()));
                }
            }
            if self.wait(REPLY_MS, |b| b.crypt.filter(|c| *c != WAIT)).await.ok_or(SILENT)? == 0 {
                break;
            }
        }
        if self.b.borrow().crypt != Some(0) {
            return Err("la cifratura non si accende");
        }
        self.b.borrow_mut().cmds.push((op::READ_KEY_SIZE, handle.to_vec()));
        if self.wait(REPLY_MS, |b| b.classic.size).await.ok_or(SILENT)? < KEY {
            return Err("non sa fare un abbinamento sicuro");
        }
        let b = &mut *self.b.borrow_mut();
        b.classic.trusted = true;
        // Chi aveva già bussato adesso entra.
        for k in 0..b.classic.chans.len() {
            if let Phase::Knocking(id) = b.classic.chans[k].phase {
                let (mine, his) = (b.classic.chans[k].mine, b.classic.chans[k].his);
                b.out.push_back((1, sig(3, id, &[mine, his, 0, 0])));
                setup(b, k);
            }
        }
        Ok(())
    }

    /// Un canale aperto: quello che apre l'altro entro `ms`, se no il nostro. Dà il numero dell'altro.
    async fn channel(&self, psm: u16, ms: u64) -> Result<(), Why> {
        if ms > 0 && self.wait(ms, |b| b.classic.open(psm).map(|_| ())).await.is_some() {
            return Ok(());
        }
        // A metà: si lascia finire.
        if ms == 0 || !self.b.borrow().classic.chans.iter().any(|c| c.psm == psm) {
            self.dial(psm).await?;
        } else {
            self.wait(REPLY_MS, |b| b.classic.open(psm).map(|_| ())).await.ok_or(SILENT)?;
        }
        Ok(())
    }

    async fn dial(&self, psm: u16) -> Result<u16, Why> {
        let mine = {
            let b = &mut *self.b.borrow_mut();
            let mine = free(&b.classic, 0x8000);
            let id = b.classic.id();
            b.classic.chans.push(Chan { psm, mine, his: 0, mtu: 672, phase: Phase::Asked });
            b.out.push_back((1, sig(2, id, &[psm, mine])));
            mine
        };
        let done = self
            .wait(REPLY_MS, |b| match b.classic.chans.iter().find(|c| c.mine == mine) {
                None => Some(false),
                Some(c) => (c.phase == OPEN).then_some(true),
            })
            .await;
        match done {
            Some(true) => Ok(mine),
            Some(false) => Err("non apre il canale"),
            None => Err(SILENT),
        }
    }

    /// Cosa offre: il descrittore HID (vuoto se non è un ingresso) e se suona.
    async fn services(&self) -> Result<(Vec<u8>, bool), Why> {
        let mine = self.dial(SDP).await?;
        let hid = self.query(1, mine, sdp::HID, &[sdp::DESCRIPTORS]).await?;
        let sink = self.query(100, mine, sdp::SINK, &[1]).await?;
        let mut b = self.b.borrow_mut();
        if let Some(k) = b.classic.chans.iter().position(|c| c.mine == mine) {
            let c = b.classic.chans.remove(k);
            let id = b.classic.id();
            b.out.push_back((1, sig(6, id, &[c.his, c.mine])));
        }
        Ok((sdp::descriptor(&hid).unwrap_or(&[]).to_vec(), sdp::attribute(&sink, 1).is_some()))
    }

    async fn query(&self, first: u16, mine: u16, uuid: u16, ids: &[u16]) -> Result<Vec<u8>, Why> {
        let (mut all, mut more) = (Vec::new(), Vec::new());
        for tid in first..first + 64 {
            let his = self.b.borrow().classic.chans.iter().find(|c| c.mine == mine).map(|c| c.his).ok_or(LOST)?;
            self.send(his, sdp::ask(tid, uuid, ids, &more));
            let m = self.reply(SDP, |_| true).await?;
            // Un errore vale come «non ce l'ho».
            let Some((p, c)) = sdp::part(tid, &m) else { return Ok(Vec::new()) };
            all.extend_from_slice(p);
            if c.is_empty() || all.len() > 16_384 {
                break;
            }
            more = c.to_vec();
        }
        Ok(all)
    }

    /// Prossimo messaggio in arrivo su `psm` che piace a `ok`; gli altri si buttano.
    async fn reply(&self, psm: u16, ok: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, Why> {
        self.wait(REPLY_MS, |b| {
            while let Some(k) = b.inbox.iter().position(|m| m.0 == psm) {
                if let Some((_, m)) = b.inbox.remove(k).filter(|m| ok(&m.1)) {
                    return Some(m);
                }
            }
            None
        })
        .await
        .ok_or(SILENT)
    }

    /// Un comando audio (AVDTP) e la risposta, o il motivo del rifiuto.
    async fn av(&self, op: u8, p: &[u8]) -> Result<Result<Vec<u8>, u8>, Why> {
        let head = {
            let b = &mut *self.b.borrow_mut();
            let his = b.classic.chans.iter().find(|c| c.psm == AVDTP).map(|c| c.his).ok_or(LOST)?;
            let t = b.classic.id() << 4;
            b.out.push_back((his, [&[t, op], p].concat()));
            t
        };
        let m = self.reply(AVDTP, |m| m[0] & 0xF0 == head && m[1] & 0x3F == op).await?;
        Ok(if m[0] & 3 == 2 { Ok(m[2..].to_vec()) } else { Err(m.last().copied().unwrap_or(0)) })
    }

    /// Prepara il suono: chi ha chiamato può volerlo fare lui.
    async fn audio(&self, ours: bool) -> Result<(), Why> {
        self.channel(AVDTP, if ours { 0 } else { 3_000 }).await?;
        let done = |b: &mut Shared| b.classic.media().map(|_| ());
        if !ours && self.wait(1_500, done).await.is_some() {
            return Ok(());
        }
        if !self.b.borrow().classic.av.set {
            const NO: Why = "non riceve il suono come sappiamo mandarlo";
            let all = self.av(1, &[]).await?.map_err(|_| NO)?;
            let mut chosen = None;
            // Prese libere che ricevono suono.
            for s in all.chunks_exact(2).filter(|s| s[0] & 2 == 0 && s[1] >> 3 == 1) {
                let caps = self.av(2, &[s[0] & 0xFC]).await?.unwrap_or_default();
                if let Some(c) = sbc_of(&caps).filter(|c| c[0] & SBC[0] == SBC[0] && c[1] & SBC[1] == SBC[1] && c[2] <= BITPOOL) {
                    chosen = Some((s[0] & 0xFC, c[2], c[3].min(BITPOOL)));
                    break;
                }
            }
            let (seat, min, max) = chosen.ok_or(NO)?;
            let max = max.max(min);
            self.av(3, &[seat, 4, 1, 0, 7, 6, 0, 0, SBC[0], SBC[1], min, max]).await?.map_err(|_| NO)?;
            {
                let av = &mut self.b.borrow_mut().classic.av;
                (av.set, av.seat, av.bitpool) = (true, seat >> 2, max);
            }
            self.av(6, &[seat]).await?.map_err(|_| NO)?;
            self.b.borrow_mut().classic.av.open = true;
            self.dial(AVDTP).await?;
        }
        self.wait(REPLY_MS, done).await.ok_or(SILENT)?;
        // I tasti delle cuffie: se non ci sono, pazienza.
        if self.b.borrow().classic.open(AVCTP).is_none() {
            _ = self.dial(AVCTP).await;
        }
        Ok(())
    }
}

/// Un numero libero per un nostro canale; `high` segna quelli aperti da noi.
fn free(s: &State, high: u16) -> u16 {
    (0x40 | high..).find(|n| !s.chans.iter().any(|c| c.mine == *n)).unwrap_or(high | 0x40)
}

fn sig(op: u8, id: u8, v: &[u16]) -> Vec<u8> {
    let mut m = vec![op, id, 2 * v.len() as u8, 0];
    v.iter().for_each(|x| m.extend_from_slice(&x.to_le_bytes()));
    m
}

/// Il canale `k` è accettato: si dice quanto lunghi possono essere i messaggi.
fn setup(b: &mut Shared, k: usize) {
    let id = b.classic.id();
    let c = &mut b.classic.chans[k];
    c.phase = Phase::Setup(false, false);
    b.out.push_back((1, sig(4, id, &[c.his, 0, 0x0201, MTU])));
}

/// Un comando sul canale dei canali.
fn signal(b: &mut Shared, op: u8, id: u8, p: &[u8]) {
    let v = |i: usize| p.get(2 * i..2 * i + 2).map_or(0, |x| u16::from_le_bytes([x[0], x[1]]));
    let find = |b: &Shared, mine: u16| b.classic.chans.iter().position(|c| c.mine == mine);
    match op {
        2 if p.len() >= 4 => {
            let (psm, his) = (v(0), v(1));
            let no = |r: u16| (1, sig(3, id, &[0, his, r, 0]));
            if !matches!(psm, SDP | CONTROL | INTERRUPT | AVCTP | AVDTP) {
                return b.out.push_back(no(2));
            }
            if his < 0x40 || b.classic.chans.len() >= 12 || b.classic.chans.iter().any(|c| c.his == his) {
                return b.out.push_back(no(4));
            }
            let mine = free(&b.classic, 0);
            let wait = psm != SDP && !b.classic.trusted;
            b.classic.chans.push(Chan { psm, mine, his, mtu: 672, phase: Phase::Knocking(id) });
            // 1, 1: aspetta, stiamo guardando chi sei.
            b.out.push_back((1, sig(3, id, &[mine, his, wait as u16, wait as u16])));
            if !wait {
                setup(b, b.classic.chans.len() - 1);
            }
        }
        3 if p.len() >= 8 => {
            let Some(k) = find(b, v(1)).filter(|&k| b.classic.chans[k].phase == Phase::Asked) else { return };
            match v(2) {
                0 if v(0) >= 0x40 => {
                    b.classic.chans[k].his = v(0);
                    setup(b, k);
                }
                1 => {}
                _ => _ = b.classic.chans.remove(k),
            }
        }
        4 if p.len() >= 4 => {
            let Some(k) = find(b, v(0)) else { return b.out.push_back((1, [&[1, id, 6, 0, 2, 0][..], &p[..2], &[0, 0]].concat())) };
            let c = &mut b.classic.chans[k];
            let Phase::Setup(mine, _) = c.phase else { return };
            let mut o = &p[4..];
            let mut bad = Vec::new();
            while let [t, n, rest @ ..] = o {
                let Some(x) = rest.get(..*n as usize) else { break };
                match (t & 0x7F, x) {
                    (1, [a, b]) => c.mtu = (u16::from_le_bytes([*a, *b]) as usize).max(48),
                    // Modo coi rinvii: noi no, il modo base basta.
                    (4, [m, ..]) if *m != 0 => bad = [&[4, 9][..], &[0; 9]].concat(),
                    _ => {}
                }
                o = &rest[x.len()..];
            }
            let more = v(1) & 1;
            let mut r = sig(5, id, &[c.his, more, !bad.is_empty() as u16]);
            r[2] += bad.len() as u8;
            r.extend_from_slice(&bad);
            if more == 0 && bad.is_empty() {
                c.phase = Phase::Setup(mine, true);
            }
            b.out.push_back((1, r));
        }
        5 if p.len() >= 6 => {
            let Some(k) = find(b, v(0)) else { return };
            match (b.classic.chans[k].phase, v(2)) {
                (Phase::Setup(_, his), 0) => b.classic.chans[k].phase = Phase::Setup(true, his),
                (_, 4) => {}
                _ => {
                    let c = b.classic.chans.remove(k);
                    let id = b.classic.id();
                    b.out.push_back((1, sig(6, id, &[c.his, c.mine])));
                }
            }
        }
        6 if p.len() >= 4 => {
            b.out.push_back((1, sig(7, id, &[v(0), v(1)])));
            if let Some(k) = find(b, v(0)).filter(|&k| b.classic.chans[k].his == v(1)) {
                let was = b.classic.media().map(|c| c.mine);
                let c = b.classic.chans.remove(k);
                if was == Some(c.mine) {
                    b.classic.av = Av::default();
                }
            }
        }
        8 => b.out.push_back((1, [&[9, id, p.len() as u8, (p.len() >> 8) as u8], p].concat())),
        // Cosa sappiamo oltre il minimo: niente; dei canali fissi, solo questo.
        10 if p.len() >= 2 => b.out.push_back((
            1,
            match v(0) {
                2 => sig(11, id, &[2, 0, 0, 0]),
                3 => sig(11, id, &[3, 0, 2, 0, 0, 0]),
                t => sig(11, id, &[t, 1]),
            },
        )),
        1 | 3 | 5 | 7 | 9 | 11 => {}
        _ => b.out.push_back((1, vec![1, id, 2, 0, 0, 0])),
    }
}

/// Le misure SBC fra i servizi di una presa.
fn sbc_of(mut p: &[u8]) -> Option<[u8; 4]> {
    while let [k, n, rest @ ..] = p {
        let x = rest.get(..*n as usize)?;
        if let (7, [0, 0, c @ ..]) = (k, x) {
            return c.try_into().ok();
        }
        p = &rest[x.len()..];
    }
    None
}

/// Un comando audio dell'altro: alcune casse e auto preparano loro il suono. La nostra presa è la 1.
fn asked(s: &mut State, m: &[u8]) -> Vec<u8> {
    let (t, op, p) = (m[0] & 0xF0, m[1] & 0x3F, &m[2..]);
    let yes = |v: &[u8]| [&[t | 2, op], v].concat();
    let no = |v: &[u8]| [&[t | 3, op], v].concat();
    let ours = p.first().is_some_and(|x| x >> 2 == 1);
    match op {
        1 => yes(&[4 | (s.av.set as u8) << 1, 0]),
        2 | 12 if ours => yes(&[1, 0, 7, 6, 0, 0, SBC[0], SBC[1], 2, BITPOOL]),
        3 if ours && p.len() > 2 && !s.av.set => match sbc_of(&p[2..]) {
            Some([a, b, _, max]) if [a, b] == SBC && (2..=BITPOOL).contains(&max) => {
                s.av = Av { set: true, seat: p[1] >> 2, bitpool: max, ..Default::default() };
                yes(&[])
            }
            _ => no(&[7, 0x29]),
        },
        3 => no(&[0, if ours { 0x13 } else { 0x12 }]),
        4 if ours && s.av.set => yes(&[1, 0, 7, 6, 0, 0, SBC[0], SBC[1], 2, s.av.bitpool]),
        6 if ours && s.av.set && !s.av.open => {
            s.av.open = true;
            yes(&[])
        }
        7 | 9 if ours && s.media().is_some() => {
            s.av.running = op == 7;
            yes(&[])
        }
        8 | 10 if ours => {
            s.av = Av::default();
            yes(&[])
        }
        // Il ritardo che dichiara: buono a sapersi.
        13 if ours => yes(&[]),
        2 | 12 | 6 | 8 | 4 => no(&[if ours { 0x31 } else { 0x12 }]),
        7 | 9 => no(&[p.first().copied().unwrap_or(0), 0x31]),
        10 => yes(&[]),
        // Non lo conosciamo.
        _ => vec![t | 1, op],
    }
}

/// Una risposta AVRCP di quelle di Bluetooth SIG.
fn avc(t: u8, kind: u8, pdu: u8, p: &[u8]) -> Vec<u8> {
    [&[t | 2, 0x11, 0x0E, kind, 0x48, 0, 0, 0x19, 0x58, pdu, 0, 0, p.len() as u8], p].concat()
}

/// Un comando dalle cuffie: i tasti, e le domande su cosa suona.
fn button(b: &mut Shared, m: &[u8]) -> Option<Vec<u8>> {
    if m.len() < 3 || m[0] & 0xE != 0 {
        return None;
    }
    let t = m[0] & 0xF0;
    if m[1..3] != [0x11, 0x0E] {
        return Some(vec![t | 3, m[1], m[2]]);
    }
    let playing = b.classic.play as u8 + (!b.classic.play) as u8 * 2;
    match *m.get(5)? {
        0x7C => {
            let k = *m.get(6)?;
            // Suona, ferma, pausa, avanti, indietro, volume su e giù, muto.
            const TO: [(u8, u16); 8] = [(0x44, 0xB0), (0x45, 0xB7), (0x46, 0xB1), (0x4B, 0xB5), (0x4C, 0xB6), (0x41, 0xE9), (0x42, 0xEA), (0x43, 0xE2)];
            let to = TO.iter().find(|x| x.0 == k & 0x7F);
            b.input.extend(to.map(|x| Input::Media(x.1, k & 0x80 == 0)));
            Some([&[t | 2, 0x11, 0x0E, if to.is_some() { 9 } else { 8 }], &m[4..]].concat())
        }
        0x30 => Some(vec![t | 2, 0x11, 0x0E, 0x0C, 0xFF, 0x30, 7, 0x48, 0, 0x19, 0x58]),
        0x31 => Some(vec![t | 2, 0x11, 0x0E, 0x0C, 0xFF, 0x31, 7, 0x48, 0xFF, 0xFF, 0xFF]),
        0 if m.get(6..9)? == [0, 0x19, 0x58] => Some(match (*m.get(9)?, m.get(13)) {
            (0x10, Some(2)) => avc(t, 0x0C, 0x10, &[2, 1, 0, 0x19, 0x58]),
            // L'unica cosa di cui avvisiamo: se si suona.
            (0x10, Some(3)) => avc(t, 0x0C, 0x10, &[3, 1, 1]),
            (0x31, Some(1)) => {
                b.classic.watch = Some(t);
                avc(t, 0x0F, 0x31, &[1, playing])
            }
            (0x20, _) => avc(t, 0x0C, 0x20, &[0]),
            (0x30, _) => avc(t, 0x0C, 0x30, &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, playing]),
            (p, _) => avc(t, 0x0A, p, &[0]),
        }),
        _ => Some([&[t | 2, 0x11, 0x0E, 8], &m[4..]].concat()),
    }
}
