//! Il microfono delle cuffie (HFP 1.8): per loro il computer è un telefono, e la voce è una telefonata. Un canale
//! L2CAP porta RFCOMM (una porta seriale finta), e su quella ci si parla a comandi AT: chi siamo, quale codec, quanto
//! è carica la batteria. La voce viaggia a parte, su un collegamento sincrono (SCO) che il controller dà sulla sua
//! pipe: lo si apre quando qualcuno ascolta (`Phone::want`) e lo si chiude dopo, perché intanto la musica tace.
//!
//! A ciò che la cuffia chiede si risponde subito (`Shared::serial`); ciò che vogliamo noi è `Link::voice`.
//! Fuori: le cuffie senza musica (solo HFP o HSP), LC3, le telefonate vere.
use alloc::{format, vec, vec::Vec};
use core::convert::Infallible;

use crate::classic::{seq, u16be, POLITE_MS, SDP};
use crate::host::{Link, Shared, What, Why, LOST, REPLY_MS, SILENT};
use crate::op;

pub(crate) const RFCOMM: u16 = 3;
/// La nostra porta, scritta nel cartellino.
pub(crate) const PORT: u8 = 1;
/// Il pezzo più lungo che prendiamo: sta in un messaggio L2CAP. E quanti ne può mandare senza chiedere (al più 7).
const PIECE: usize = 512;
const CREDIT: u8 = 7;
/// Dopo un rifiuto, o se la cuffia ha chiuso lei (sta parlando al telefono), prima di riprovare.
const AGAIN_MS: u64 = 5_000;
/// Fra l'annuncio della telefonata e la voce.
const READY_MS: u64 = 50;
/// Una riga più lunga non è un comando.
const LINE: usize = 256;

const SABM: u8 = 0x2F;
const UA: u8 = 0x63;
const DM: u8 = 0x0F;
const DISC: u8 = 0x43;
const UIH: u8 = 0xEF;
/// Il bit che chiede risposta; coi crediti, su `UIH`, dice che ce ne sono.
const POLL: u8 = 0x10;

const PN: u8 = 0x20;
const MSC: u8 = 0x38;

/// Il collegamento della voce. `wide`: 16 kHz in mSBC, che fa il computer; se no campioni a 16 bit, 8 kHz, e il
/// codec (CVSD) lo fa il controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Voice {
    pub handle: u16,
    pub wide: bool,
}

#[derive(Default)]
pub(crate) struct Phone {
    /// La sessione RFCOMM: se l'abbiamo aperta noi, se c'è, se ha detto di no.
    first: bool,
    up: bool,
    no: bool,
    /// La porta: numero (0: nessuna), aperta, misure accordate. Coi crediti: quanti ne abbiamo e quanti ne ha.
    dlci: u8,
    open: bool,
    agreed: bool,
    size: usize,
    flow: bool,
    credit: u16,
    given: u8,
    /// Da mandare, e la riga che sta arrivando.
    text: Vec<u8>,
    line: Vec<u8>,
    /// Che cosa sa fare la cuffia, se conosce mSBC, il codec che ha accettato; i comandi d'inizio sono finiti.
    can: u32,
    wide: bool,
    codec: u8,
    pub ready: bool,
    /// Le si è detto che c'è una telefonata.
    call: bool,
    /// Risposta della cuffia sul suo cartellino.
    pub card: Option<Vec<u8>>,
    /// Qualcuno ascolta; prima di quest'ora non si insiste.
    pub want: bool,
    retry: u64,
    /// Il collegamento sincrono: chiesto e com'è andata, quello che c'è, e com'è fatto finché serve.
    pub asked: Option<Result<u16, u8>>,
    pub waits: bool,
    pub sco: Option<u16>,
    pub link: Option<Voice>,
}

impl Phone {
    /// La musica deve tacere.
    pub fn holds(&self, now: u64) -> bool {
        self.sco.is_some() || self.waits || self.talks(now)
    }
    fn talks(&self, now: u64) -> bool {
        self.ready && self.want && now >= self.retry
    }
    /// Il canale è chiuso: resta ciò che non ne dipende.
    pub fn reset(&mut self) {
        let old = core::mem::take(self);
        *self = Phone { want: old.want, retry: old.retry, asked: old.asked, waits: old.waits, sco: old.sco, ..Phone::default() };
    }
    /// Il collegamento della voce non c'è più.
    pub fn cut(&mut self, now: u64) {
        // L'ha chiuso lei: ha altro da fare.
        if self.link.take().is_some() {
            self.retry = now + AGAIN_MS;
        }
        self.sco = None;
    }

    fn frame(&self, dlci: u8, kind: u8, command: bool, credit: Option<u8>, data: &[u8]) -> Vec<u8> {
        let mut m = vec![dlci << 2 | ((command == self.first) as u8) << 1 | 1, kind | if credit.is_some() || kind != UIH { POLL } else { 0 }];
        let n = data.len();
        if n < 128 { m.push((n << 1) as u8 | 1) } else { m.extend_from_slice(&[(n << 1) as u8, (n >> 7) as u8]) }
        let sum = check(if kind == UIH { &m[..2] } else { &m });
        m.extend(credit);
        m.extend_from_slice(data);
        m.push(sum);
        m
    }

    /// Una riga per la cuffia.
    fn say(&mut self, s: &str) {
        self.text.extend(b"\r\n".iter().chain(s.as_bytes()).chain(b"\r\n"));
    }

    /// Un comando della cuffia. Vero se va bene. `loud` è il volume (0-127), `power` la batteria (%).
    fn obey(&mut self, line: &str, loud: &mut Option<u8>, power: &mut Option<u8>) -> bool {
        let (name, arg) = line.split_at(line.find(['=', '?']).unwrap_or(line.len()));
        let nums: Vec<u32> = arg.trim_start_matches('=').split(',').map(|x| x.trim().parse().unwrap_or(u32::MAX)).collect();
        let call = self.call as u8;
        match (name, arg) {
            // Che cosa sa fare lei, e noi: scegliere il codec e ascoltare la batteria, a chi li conosce.
            ("AT+BRSF", _) => {
                self.can = nums[0];
                self.say(&format!("+BRSF: {}", (self.can & 0x80) << 2 | (self.can & 0x100) << 2));
            }
            ("AT+BAC", _) => (self.wide, self.codec) = (nums.contains(&2), 0),
            ("AT+BCS", _) => self.codec = nums[0] as u8,
            // Le spie del telefono: rete, telefonata, chi chiama, chi aspetta, segnale, estero, batteria.
            ("AT+CIND", "=?") => self.say("+CIND: (\"service\",(0,1)),(\"call\",(0,1)),(\"callsetup\",(0-3)),(\"callheld\",(0-2)),(\"signal\",(0-5)),(\"roam\",(0,1)),(\"battchg\",(0-5))"),
            ("AT+CIND", _) => self.say(&format!("+CIND: 1,{call},0,0,5,0,5")),
            // L'ultimo dei comandi d'inizio.
            ("AT+CMER", _) => self.ready = true,
            ("AT+CHLD", "=?") => self.say("+CHLD: 0"),
            ("AT+CLCC", _) if self.call => self.say("+CLCC: 1,1,0,0,0"),
            ("AT+COPS", "?") => self.say("+COPS: 0"),
            // La batteria: come dice lo standard, e come la dicono quelle fatte per l'iPhone.
            ("AT+BIND", "=?") => self.say("+BIND: (1,2)"),
            ("AT+BIND", "?") => {
                self.say("+BIND: 1,1");
                self.say("+BIND: 2,1");
            }
            ("AT+BIEV", _) if nums.len() == 2 && nums[0] == 2 && nums[1] <= 100 => *power = Some(nums[1] as u8),
            ("AT+XAPL", _) => self.say("+XAPL=iPhone,2"),
            ("AT+IPHONEACCEV", _) => nums[1..].chunks_exact(2).filter(|p| p[0] == 1 && p[1] < 10).for_each(|p| *power = Some(p[1] as u8 * 10 + 10)),
            ("AT+VGS", _) if nums[0] < 16 => {
                // Vale durante la voce; prima lo dice come l'aveva l'ultima volta.
                if let Some(v) = loud.as_mut().filter(|v| self.link.is_some() && gain(**v) != nums[0] as u8) {
                    *v = (nums[0] * 127 / 15) as u8;
                }
            }
            ("AT" | "AT+BIND" | "AT+BIEV" | "AT+VGM" | "AT+NREC" | "AT+CMEE" | "AT+CLIP" | "AT+CCWA" | "AT+BIA" | "AT+COPS" | "AT+CLCC" | "AT+CNUM", _) => {}
            _ => return false,
        }
        true
    }

    /// Dice se c'è una telefonata: certe cuffie accendono il microfono solo allora.
    fn tell(&mut self, call: bool) {
        if core::mem::replace(&mut self.call, call) != call {
            self.say(if call { "+CIEV: 2,1" } else { "+CIEV: 2,0" });
        }
    }
}

/// Il volume (0-127) come lo dice HFP (0-15).
fn gain(v: u8) -> u8 {
    ((v as u32 * 15 + 63) / 127) as u8
}

/// Il controllo di RFCOMM: x⁸+x²+x+1, dal bit più basso, rovesciato.
fn check(b: &[u8]) -> u8 {
    !b.iter().fold(0xFF, |c, b| (0..8).fold(c ^ b, |c, _| c >> 1 ^ if c & 1 != 0 { 0xE0 } else { 0 }))
}

/// Il nostro cartellino: un telefono (HFP 1.8) che sa parlare a 16 kHz.
pub(crate) fn record(handle: u8) -> (Vec<u16>, Vec<(u16, Vec<u8>)>) {
    let uuid = |u: u16| [&[0x19][..], &u.to_be_bytes()].concat();
    let attrs = vec![
        (0, vec![0x0A, 0, 1, 0, handle]),
        (1, seq(&[uuid(0x111F), uuid(0x1203)].concat())),
        (4, seq(&[seq(&uuid(0x100)), seq(&[uuid(3), vec![8, PORT]].concat())].concat())),
        (5, seq(&uuid(0x1002))),
        (9, seq(&seq(&[uuid(0x111E), vec![9, 1, 8]].concat()))),
        // Le telefonate non si possono rifiutare; voce a 16 kHz.
        (0x301, vec![8, 0]),
        (0x311, vec![9, 0, 0x20]),
    ];
    (vec![0x111F, 0x1203, 0x100, 3, 0x111E, 0x1002], attrs)
}

impl Shared {
    fn phone(&mut self) -> &mut Phone {
        &mut self.classic.phone
    }

    fn put(&mut self, dlci: u8, kind: u8, command: bool, credit: Option<u8>, data: &[u8]) {
        let m = self.phone().frame(dlci, kind, command, credit, data);
        if let Some(his) = self.classic.open(RFCOMM, 0).map(|c| c.his) {
            self.out.push_back((his, m));
        }
    }

    /// Un comando della sessione (o la risposta).
    fn order(&mut self, kind: u8, command: bool, data: &[u8]) {
        let m = [&[kind << 2 | (command as u8) << 1 | 1, (data.len() as u8) << 1 | 1], data].concat();
        self.put(0, UIH, true, None, &m);
    }

    /// La porta è aperta: siamo pronti a ricevere.
    fn opened(&mut self) {
        let p = self.phone();
        p.open = true;
        let d = p.dlci;
        self.order(MSC, true, &[d << 2 | 3, 0x8D]);
    }

    /// Manda ciò che c'è da dire, finché ci sono crediti.
    pub(crate) fn speak(&mut self) {
        loop {
            let p = self.phone();
            if !p.open || p.text.is_empty() || p.flow && p.credit == 0 {
                return;
            }
            let n = p.text.len().min(p.size);
            let (x, d): (Vec<u8>, u8) = (p.text.drain(..n).collect(), p.dlci);
            p.credit = p.credit.saturating_sub(1);
            self.put(d, UIH, true, None, &x);
        }
    }

    /// Un messaggio RFCOMM (sul canale L2CAP `mine`).
    pub(crate) fn serial(&mut self, mine: u16, m: &[u8]) {
        let [a, kind, l, rest @ ..] = m else { return };
        let (n, head) = if l & 1 != 0 { (*l as usize >> 1, 3) } else { (*l as usize >> 1 | (rest.first().copied().unwrap_or(0) as usize) << 7, 4) };
        let (dlci, credit) = (a >> 2, (*kind == UIH | POLL && a >> 2 != 0) as usize);
        let kind = kind & !POLL;
        if m.len() != head + credit + n + 1 || check(if kind == UIH { &m[..2] } else { &m[..head] }) != m[m.len() - 1] {
            return;
        }
        let (credit, data) = m[head..m.len() - 1].split_at(credit);
        let p = self.phone();
        match kind {
            SABM if dlci == 0 => {
                (p.first, p.up) = (false, true);
                self.put(0, UA, false, None, &[]);
            }
            SABM if dlci >> 1 == PORT && !p.open && (p.dlci == 0 || p.dlci == dlci) => {
                if !p.agreed {
                    // Non ha parlato di misure: valgono quelle di sempre, senza crediti.
                    (p.size, p.flow) = (127, false);
                }
                p.dlci = dlci;
                self.put(dlci, UA, false, None, &[]);
                self.opened();
            }
            SABM => self.put(dlci, DM, false, None, &[]),
            UA if dlci == 0 => p.up = true,
            UA if dlci == p.dlci && !p.open => self.opened(),
            DM => p.no = true,
            DISC => {
                self.put(dlci, UA, false, None, &[]);
                if dlci == 0 || dlci == self.phone().dlci {
                    self.hang(mine);
                }
            }
            UIH if dlci == 0 => self.orders(data),
            UIH if p.open && dlci == p.dlci => {
                p.credit += credit.first().map_or(0, |c| *c as u16);
                if p.flow && !data.is_empty() {
                    p.given = p.given.saturating_sub(1);
                    if p.given < 3 {
                        let more = CREDIT - core::mem::replace(&mut p.given, CREDIT);
                        self.put(dlci, UIH, true, Some(more), &[]);
                    }
                }
                self.typed(data);
            }
            _ => {}
        }
        self.speak();
    }

    /// I comandi della sessione: uno o più.
    fn orders(&mut self, mut m: &[u8]) {
        while let [t, l, rest @ ..] = m {
            let Some(v) = rest.get(..*l as usize >> 1) else { return };
            m = &rest[v.len()..];
            let (kind, command) = (t >> 2, t & 2 != 0);
            match (kind, command) {
                // Le misure di una porta: pezzi, e crediti (0xF chiesti, 0xE accettati).
                (PN, _) if v.len() == 8 => {
                    let p = self.phone();
                    if command && (v[0] >> 1 != PORT || p.open) {
                        self.put(v[0], DM, false, None, &[]);
                        continue;
                    }
                    (p.flow, p.agreed) = (v[1] >> 4 == if command { 0xF } else { 0xE }, true);
                    (p.size, p.credit, p.given) = ((v[4] as usize | (v[5] as usize) << 8).clamp(23, PIECE), (v[7] & 7) as u16, CREDIT);
                    let (size, flow) = (p.size as u16, p.flow);
                    if command {
                        self.order(PN, false, &[v[0], if flow { 0xE0 } else { 0 }, v[2], 0, size as u8, (size >> 8) as u8, 0, if flow { CREDIT } else { 0 }]);
                    }
                }
                (_, false) => {}
                // Come va la linea: «che velocità?» (115200, 8 bit), e ciò che si ripete e basta.
                (0x24, _) if v.len() == 1 => self.order(kind, false, &[v[0], 7, 3, 0, 0x11, 0x13, 0, 0]),
                (MSC | 0x24 | 0x14 | 0x08 | 0x18 | 0x28, _) => self.order(kind, false, v),
                _ => self.order(4, false, &[*t]),
            }
        }
    }

    /// Ciò che la cuffia scrive: righe che finiscono con un a capo.
    fn typed(&mut self, data: &[u8]) {
        for &c in data {
            let (p, loud, power) = (&mut self.classic.phone, &mut self.classic.volume, &mut self.battery);
            if c != b'\r' {
                if p.line.len() < LINE {
                    p.line.push(c.to_ascii_uppercase());
                }
                continue;
            }
            let line = core::mem::take(&mut p.line);
            let Some(line) = core::str::from_utf8(&line).ok().map(str::trim).filter(|l| !l.is_empty()) else { continue };
            let ok = p.obey(line, loud, power);
            p.say(if ok { "OK" } else { "ERROR" });
        }
    }

    /// Il volume è cambiato mentre si parla.
    pub(crate) fn louder(&mut self) {
        let Some(v) = self.classic.volume.filter(|_| self.classic.phone.link.is_some()) else { return };
        self.phone().say(&format!("+VGS: {}", gain(v)));
        self.speak();
    }
}

/// Come chiedere il collegamento, dal meglio: ritardo al più (ms), ritrasmissioni, pacchetti (HFP 1.8, §5.7: T2 e T1
/// a 16 kHz; S4, S1 e D1 a 8). I bit alti dei pacchetti dicono quali *non* usare.
const WIDE: &[(u16, u8, u16)] = &[(13, 2, 0x380), (8, 2, 0x3C8)];
const NARROW: &[(u16, u8, u16)] = &[(12, 2, 0x380), (7, 1, 0x3C8), (0xFFFF, 0xFF, 0x3C4)];

impl Link {
    /// La voce, accanto alla musica, finché il collegamento c'è.
    pub(crate) async fn voice(&self, handle: u16) -> Infallible {
        let mut tried = false;
        loop {
            // Di solito chiama la cuffia. Se tace, dopo la musica la si cerca noi, una volta; poi quando serve.
            let mut since = None;
            let up = self
                .wait(u64::MAX / 2, |b| {
                    let now = b.now;
                    since = since.filter(|_| b.ready == Some(What::Sound)).or(b.ready.map(|_| now));
                    let quiet = !b.classic.has(RFCOMM);
                    let p = b.phone();
                    let alone = quiet && since.is_some_and(|t| now >= t + POLITE_MS) && (!tried || p.want && now >= p.retry);
                    if p.ready { Some(true) } else { alone.then_some(false) }
                })
                .await;
            if up == Some(false) {
                tried = true;
                if self.call().await.is_err() {
                    // Senza microfono, o occupata.
                    let b = &mut *self.b.borrow_mut();
                    b.classic.phone.retry = b.now + AGAIN_MS;
                }
                continue;
            }
            while self.wait(u64::MAX / 2, |b| { let (now, plays) = (b.now, b.classic.playing()); let p = b.phone(); (!p.ready || p.talks(now) && !plays).then_some(p.ready) }).await == Some(true) {
                self.talk(handle).await;
            }
        }
    }

    /// Una telefonata: dall'accordo sul codec a quando nessuno ascolta più, o la cuffia chiude.
    async fn talk(&self, handle: u16) {
        let up = self.join(handle).await.is_ok();
        if up {
            self.b.borrow_mut().louder();
            self.wait(u64::MAX / 2, |b| { let p = b.phone(); (!p.ready || !p.want || p.link.is_none()).then_some(()) }).await;
        }
        {
            let b = &mut *self.b.borrow_mut();
            let (now, volume) = (b.now, b.classic.volume);
            let p = &mut b.classic.phone;
            if !up {
                p.retry = now + AGAIN_MS;
            }
            p.link = None;
            p.tell(false);
            if let Some(h) = p.sco {
                b.classic.asks.push((op::DISCONNECT, vec![h as u8, (h >> 8) as u8, 0x13]));
            }
            b.speak();
            // La musica ha un volume suo: lo si riporta a quello che si sentiva parlando.
            volume.into_iter().for_each(|v| b.avrcp(0, 0x50, &[v]));
            // La musica può tornare.
            b.classic.retry = 0;
        }
        if self.wait(REPLY_MS, |b| b.phone().sco.is_none().then_some(())).await.is_none() {
            self.b.borrow_mut().phone().sco = None;
        }
    }

    /// Sceglie il codec e apre il collegamento della voce.
    async fn join(&self, handle: u16) -> Result<(), Why> {
        self.b.borrow_mut().phone().tell(true);
        for wide in [true, false] {
            let codec = 2 - !wide as u8;
            let choose = {
                let p = &mut *self.b.borrow_mut();
                let p = p.phone();
                if wide && !p.wide {
                    continue;
                }
                // Chi non sa scegliere ha solo CVSD.
                let ask = p.can & 0x80 != 0 && p.codec != codec;
                if ask {
                    p.codec = 0;
                    p.say(&format!("+BCS: {codec}"));
                }
                ask
            };
            self.b.borrow_mut().speak();
            if choose {
                let got = self.wait(REPLY_MS / 6, |b| { let p = b.phone(); (p.codec != 0 || !p.ready).then_some(p.codec) }).await;
                if got != Some(codec) {
                    continue;
                }
            }
            // Il tempo che la cuffia sappia della telefonata.
            self.wait(READY_MS, |b| (!b.phone().ready).then_some(())).await;
            let [h0, h1] = handle.to_le_bytes();
            for &(late, again, kinds) in if wide { WIDE } else { NARROW } {
                let mut v = vec![h0, h1, 0x40, 0x1F, 0, 0, 0x40, 0x1F, 0, 0];
                v.extend_from_slice(&late.to_le_bytes());
                // Dati come sono, o campioni a 16 bit che il controller mette in CVSD.
                v.extend_from_slice(if wide { &[3, 0] } else { &[0x60, 0] });
                v.push(again);
                v.extend_from_slice(&kinds.to_le_bytes());
                {
                    let b = &mut *self.b.borrow_mut();
                    (b.classic.phone.asked, b.classic.phone.waits) = (None, true);
                    b.classic.asks.push((op::SETUP_SYNC, v));
                }
                let r = self.wait(REPLY_MS, |b| b.phone().asked.take()).await;
                let b = &mut *self.b.borrow_mut();
                let p = b.phone();
                p.waits = false;
                match r {
                    Some(Ok(h)) => {
                        (p.sco, p.link) = (Some(h), Some(Voice { handle: h, wide }));
                        return Ok(());
                    }
                    Some(Err(_)) if p.ready => {}
                    Some(Err(_)) => return Err(LOST),
                    None => return Err(SILENT),
                }
            }
            // Il controller, o l'aria, a 16 kHz non ce la fa: d'ora in poi a 8.
            self.b.borrow_mut().phone().wide &= !wide;
        }
        Err("non dà la voce")
    }

    /// Chiama noi la cuffia: cerca la sua porta e la apre.
    async fn call(&self) -> Result<(), Why> {
        let port = self.look().await?;
        if self.b.borrow().classic.has(RFCOMM) {
            // Intanto ha chiamato lei.
            return Ok(());
        }
        let mine = self.channel(RFCOMM).await?;
        let r = self.dialled(port).await;
        if r.is_err() {
            self.b.borrow_mut().hang(mine);
        }
        r
    }

    async fn dialled(&self, port: u8) -> Result<(), Why> {
        let put = |f: &dyn Fn(&mut Shared)| f(&mut self.b.borrow_mut());
        let until = async |f: fn(&Phone) -> bool| match self.wait(REPLY_MS, |b| { let up = b.classic.has(RFCOMM); let p = b.phone(); (f(p) || p.no || !up).then_some(f(p)) }).await {
            Some(true) => Ok(()),
            _ => Err(LOST),
        };
        put(&|b| {
            b.phone().first = true;
            b.put(0, SABM, true, None, &[]);
        });
        until(|p| p.up).await?;
        // Le sue porte, per chi ha aperto la sessione, sono pari.
        let d = port << 1;
        put(&|b| {
            b.phone().dlci = d;
            b.order(PN, true, &[d, 0xF0, 7, 0, PIECE as u8, (PIECE >> 8) as u8, 0, CREDIT]);
        });
        until(|p| p.agreed).await?;
        put(&|b| b.put(d, SABM, true, None, &[]));
        until(|p| p.open).await?;
        until(|p| p.ready).await
    }

    /// La porta del microfono, dal cartellino della cuffia.
    async fn look(&self) -> Result<u8, Why> {
        let mine = self.channel(SDP).await?;
        let r = self.leaf(mine).await;
        self.b.borrow_mut().hang(mine);
        // Fra i protocolli del servizio: RFCOMM, e il numero.
        let port = r?.windows(5).find(|w| w[..4] == [0x19, 0, 3, 8]).map(|w| w[4]);
        port.filter(|p| (1..31).contains(p)).ok_or("non ha un microfono")
    }

    /// Il cartellino «mani libere», a pezzi.
    async fn leaf(&self, mine: u16) -> Result<Vec<u8>, Why> {
        let (mut all, mut more) = (Vec::new(), vec![0]);
        while all.len() < 4096 {
            {
                let b = &mut *self.b.borrow_mut();
                b.phone().card = None;
                let q = [&seq(&[0x19, 0x11, 0x1E])[..], &[2, 0], &seq(&[9, 0, 4]), &more].concat();
                let his = b.classic.chan(mine).ok_or(LOST)?.his;
                b.out.push_back((his, [&[6, 0, 1, 0, q.len() as u8][..], &q].concat()));
            }
            let m = self.wait(REPLY_MS, |b| if b.classic.chan(mine).is_none() { Some(Vec::new()) } else { b.phone().card.take() }).await.ok_or(SILENT)?;
            let p = m.get(5..).filter(|_| m[0] == 7).ok_or(LOST)?;
            let (part, next) = p.get(2..).and_then(|x| x.split_at_checked(u16be(p, 0) as usize)).ok_or(LOST)?;
            all.extend_from_slice(part);
            if next.len() < 2 {
                break;
            }
            more = next.to_vec();
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// I messaggi con cui comincia ogni sessione, come li scrive chiunque.
    #[test]
    fn controllo() {
        let mut p = Phone { first: true, ..Phone::default() };
        assert_eq!(p.frame(0, SABM, true, None, &[]), [0x03, 0x3F, 0x01, 0x1C]);
        p.first = false;
        assert_eq!(p.frame(0, UA, false, None, &[]), [0x03, 0x73, 0x01, 0xD7]);
    }
}
