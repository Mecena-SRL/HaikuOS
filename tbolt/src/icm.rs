//! Thunderbolt 3 e 4 sui PC Intel: i collegamenti li apre il firmware del controller. Dice che cosa
//! viene attaccato e chiede il permesso; il sistema risponde. Nulla qui aspetta: chi usa [`Icm`]
//! chiama `poll` a ogni giro. Formato studiato in Linux (`icm.c`, `tb_msgs.h`), codice nostro.
use crate::{Bus, Nhi, RX_OPTIONS, TX_OPTIONS};

/// Tipi di pacchetto fra sistema e firmware.
pub const EVENT: u8 = 10;
pub const COMMAND: u8 = 11;
pub const ANSWER: u8 = 12;

pub const DRIVER_READY: u8 = 3;
pub const APPROVE: u8 = 4;
pub const CONNECTED: u8 = 3;
pub const DISCONNECTED: u8 = 4;

pub const INMAIL_DATA: usize = 0x3_9900;
pub const INMAIL_CMD: usize = 0x3_9904;
pub const OUTMAIL_CMD: usize = 0x3_990C;
pub const FW_STS: usize = 0x3_9944;
/// Stato del firmware: acceso, e con la firma controllata.
pub const FW_ON: u32 = 1;
pub const FW_READY: u32 = 1 << 31;
const MAIL_GO: u32 = 1 << 31;
const MAIL_ERROR: u32 = 1 << 30;
const ALLOW_ALL: u32 = 0x23;
const UNLOAD: u32 = 0x07;
/// Modo del firmware in cui è lui ad aprire i collegamenti.
const MODE_CM: u32 = 3;

const FLAG_ERROR: u32 = 1 << 8;
const APPROVED: u16 = 1 << 8;
const REJECTED: u16 = 1 << 9;

const FW_US: u64 = 3_000_000;
const APPROVE_US: u64 = 10_000_000;
pub const MAX_DEVICES: usize = 12;

/// Famiglia del controller: cambiano i messaggi e l'accensione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Thunderbolt 3, 2015-2017: i dispositivi si chiamano per presa e posto nella catena.
    Alpine,
    /// Thunderbolt 3 e 4 su scheda separata: i dispositivi si chiamano per strada.
    Titan,
    /// Dentro il processore, dall'undicesima generazione (Ice Lake) in poi.
    Integrated,
}

/// Famiglia di un controller Intel, `None` se il firmware non fa da sé o non lo si conosce.
pub fn family(device: u16) -> Option<Family> {
    Some(match device {
        0x1575 | 0x1577 | 0x15BF | 0x15D2 | 0x15D9 => Family::Alpine,
        0x15E8 | 0x15EB | 0x1134 | 0x1137 => Family::Titan,
        0x8A0D | 0x8A17 | 0x9A1B | 0x9A1D | 0x9A1F | 0x9A21 | 0x463E | 0x466D | 0xA73E | 0xA76D | 0x7EB2 | 0x7EC2 | 0x7EC3 => Family::Integrated,
        _ => return None,
    })
}

/// Che cosa può fare un dispositivo appena attaccato, scelto nel BIOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Il firmware apre tutto da solo.
    Open,
    /// Serve il permesso.
    Ask,
    /// Solo schermi e USB: il PCIe non si apre.
    NoPcie,
}

impl Level {
    fn new(v: u16) -> Level {
        match v {
            0 => Level::Open,
            1 | 2 => Level::Ask,
            _ => Level::NoPcie,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tunnel {
    /// Aspetta il permesso della persona.
    Waiting,
    /// Permesso dato, il firmware sta aprendo.
    Opening,
    Open,
    /// Il firmware ha detto di no, o non ha risposto.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    /// Non cambia finché il dispositivo resta attaccato, e non torna a un altro.
    pub id: u32,
    pub uuid: [u32; 4],
    /// Strada (Titan) o presa e posto (Alpine): dice dove sta, non che cos'è.
    pub place: u64,
    pub tunnel: Tunnel,
    /// Marca e modello, come li dichiara lui: non sono una prova di chi è.
    name: [u8; 48],
    len: u8,
    conn: u32,
}

impl Device {
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len as usize]).unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Si aspetta che il firmware sia pronto, fino a.
    Firmware(u64),
    /// Mandato «ci sono»: tentativi rimasti, e quando rifarlo.
    Hello(u8, u64),
    On,
    Off,
}

pub struct Icm<B: Bus> {
    n: Nhi<B>,
    family: Family,
    state: State,
    pub level: Level,
    devices: [Option<Device>; MAX_DEVICES],
    /// Permesso in volo: a chi, e fino a quando.
    asking: Option<(u32, u64)>,
    next: u32,
}

impl<B: Bus> Icm<B> {
    pub fn new(bus: B, family: Family) -> Icm<B> {
        let mut n = Nhi::new(bus);
        let end = n.bus.now_us() + FW_US;
        Icm { n, family, state: State::Firmware(end), level: Level::NoPcie, devices: [None; MAX_DEVICES], asking: None, next: 1 }
    }

    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().flatten()
    }

    pub fn on(&self) -> bool {
        self.state == State::On
    }

    /// Il firmware non c'è o non risponde.
    pub fn off(&self) -> bool {
        self.state == State::Off
    }

    /// Un giro: vero se è cambiato qualcosa da mostrare.
    pub fn poll(&mut self) -> bool {
        let now = self.n.bus.now_us();
        let mut new = false;
        match self.state {
            State::Off => return false,
            State::Firmware(end) => {
                let st = self.n.bus.r32(FW_STS);
                // Le schede separate dicono anche «acceso»; spento vuol dire che comanda il sistema.
                let on = self.family == Family::Integrated || st & FW_ON != 0;
                if st != u32::MAX && st & FW_READY != 0 && on {
                    if self.family != Family::Integrated {
                        if self.n.bus.r32(OUTMAIL_CMD) >> 8 & 0xF != MODE_CM {
                            self.state = State::Off;
                            return true;
                        }
                        self.mail(ALLOW_ALL);
                    }
                    self.hello(3, now);
                } else if now > end || st == u32::MAX {
                    self.state = State::Off;
                    new = true;
                }
            }
            State::Hello(0, t) if now > t => {
                self.state = State::Off;
                new = true;
            }
            State::Hello(left, t) if now > t => self.hello(left, now),
            _ => {}
        }
        if let Some((id, _)) = self.asking.filter(|a| now > a.1) {
            self.asking = None;
            new |= self.set(id, Tunnel::Failed);
        }
        let mut m = [0; 64];
        // Al massimo un anello: un controller che non smette mai non ci tiene qui.
        for _ in 0..crate::SLOTS {
            let Some((kind, len)) = self.n.recv(&mut m) else { break };
            new |= match kind {
                EVENT => self.event(&m[..len]),
                ANSWER => self.answer(&m[..len]),
                _ => false,
            };
        }
        // Staccato mentre si apriva: il prossimo permesso non deve aspettare la scadenza.
        if self.asking.is_some_and(|(id, _)| self.devices().all(|d| d.id != id)) {
            self.asking = None;
        }
        new
    }

    fn hello(&mut self, left: u8, now: u64) {
        self.n.send(COMMAND, &[DRIVER_READY as u32]);
        self.state = State::Hello(left - 1, now + 5_000_000);
    }

    /// Comando al firmware per la cassetta dei registri. Risponde in microsecondi: attesa breve.
    fn mail(&mut self, cmd: u32) -> bool {
        self.n.bus.w32(INMAIL_DATA, 0);
        let v = self.n.bus.r32(INMAIL_CMD) & !(0xFF | MAIL_ERROR);
        self.n.bus.w32(INMAIL_CMD, v | MAIL_GO | cmd);
        let end = self.n.bus.now_us() + 5_000;
        while self.n.bus.now_us() < end {
            let v = self.n.bus.r32(INMAIL_CMD);
            if v & MAIL_GO == 0 {
                return v & MAIL_ERROR == 0;
            }
        }
        false
    }

    fn set(&mut self, id: u32, t: Tunnel) -> bool {
        match self.devices.iter_mut().flatten().find(|d| d.id == id) {
            Some(d) => {
                d.tunnel = t;
                true
            }
            None => false,
        }
    }

    fn answer(&mut self, m: &[u32]) -> bool {
        let bad = m[0] & FLAG_ERROR != 0;
        match m[0] as u8 {
            DRIVER_READY if matches!(self.state, State::Hello(..)) && m.len() >= 2 => {
                if bad {
                    self.state = State::Off;
                    return true;
                }
                self.level = Level::new(match self.family {
                    Family::Alpine => (m[1] >> 16) as u16 & 0xF,
                    Family::Titan => (m[1] >> 16) as u16 & 7,
                    // Non lo dice: vale il livello scritto in ogni avviso, e intanto si chiede.
                    Family::Integrated => 1,
                });
                self.state = State::On;
                true
            }
            APPROVE if m.len() >= 5 => {
                let Some((id, _)) = self.asking else { return false };
                // Solo la risposta per il dispositivo a cui si è detto sì.
                if self.devices().any(|d| d.id == id && d.uuid[..] == m[1..5]) {
                    self.asking = None;
                    return self.set(id, if bad { Tunnel::Failed } else { Tunnel::Open });
                }
                false
            }
            _ => false,
        }
    }

    fn event(&mut self, m: &[u32]) -> bool {
        let titan = self.family != Family::Alpine;
        match m[0] as u8 {
            CONNECTED => {
                // Un secondo pacchetto, coi soli dettagli del collegamento: non serve.
                if m[0] >> 16 & 0xFF != 0 || m.len() < if titan { 8 } else { 6 } {
                    return false;
                }
                let (place, info, conn, names) = if titan {
                    ((m[5] as u64) << 32 | m[6] as u64, (m[7] >> 16) as u16, m[7] & 0xFF, &m[8..])
                } else {
                    let i = (m[5] >> 16) as u16;
                    (i as u64 & 0xF7, i, m[5] & 0xFFFF, &m[6..])
                };
                let mut uuid = [0; 4];
                uuid.copy_from_slice(&m[1..5]);
                // Lo stesso posto o lo stesso dispositivo altrove: quello di prima non c'è più.
                let known = self.devices().find(|d| d.uuid == uuid && d.place == place).copied();
                self.drop_where(|d| d.uuid == uuid || d.place == place);
                if info & REJECTED != 0 {
                    return true;
                }
                let tunnel = match known {
                    _ if info & APPROVED != 0 => Tunnel::Open,
                    // Un avviso ripetuto non annulla il permesso appena dato.
                    Some(d) if d.tunnel == Tunnel::Opening => Tunnel::Opening,
                    _ => Tunnel::Waiting,
                };
                if self.family == Family::Integrated {
                    self.level = Level::new((m[0] >> 11) as u16 & 3);
                }
                let id = known.map_or(self.next, |d| d.id);
                if known.is_none() {
                    self.next = self.next.wrapping_add(1).max(1);
                }
                let mut d = Device { id, uuid, place, tunnel, name: [0; 48], len: 0, conn };
                name(names, &mut d);
                let Some(free) = self.devices.iter_mut().find(|d| d.is_none()) else { return false };
                *free = Some(d);
                true
            }
            DISCONNECTED if m.len() >= if titan { 3 } else { 2 } => {
                if titan {
                    let at = (m[1] as u64) << 32 | m[2] as u64;
                    // Chi stava in fondo alla catena se n'è andato con lui.
                    self.drop_where(|d| below(d.place, at))
                } else {
                    let at = (m[1] >> 16) as u64 & 0xF7;
                    self.drop_where(|d| d.place & 7 == at & 7 && d.place >> 4 >= at >> 4)
                }
            }
            _ => false,
        }
    }

    fn drop_where(&mut self, f: impl Fn(&Device) -> bool) -> bool {
        let mut any = false;
        for s in &mut self.devices {
            if s.as_ref().is_some_and(&f) {
                *s = None;
                any = true;
            }
        }
        any
    }

    /// La persona si fida del dispositivo `id`: il firmware apre il suo collegamento PCIe. L'esito
    /// arriva da `poll`. Falso se non c'è, non aspetta permessi o ce n'è già uno in corso.
    pub fn approve(&mut self, id: u32) -> bool {
        if self.state != State::On || self.level != Level::Ask || self.asking.is_some() {
            return false;
        }
        let Some(d) = self.devices().find(|d| d.id == id && matches!(d.tunnel, Tunnel::Waiting | Tunnel::Failed)).copied() else { return false };
        let u = d.uuid;
        if self.family == Family::Alpine {
            self.n.send(COMMAND, &[APPROVE as u32, u[0], u[1], u[2], u[3], d.conn]);
        } else {
            self.n.send(COMMAND, &[APPROVE as u32, u[0], u[1], u[2], u[3], (d.place >> 32) as u32, d.place as u32, d.conn]);
        }
        self.asking = Some((id, self.n.bus.now_us() + APPROVE_US));
        self.set(id, Tunnel::Opening)
    }

    /// Il sistema smette di ascoltare (sospensione): avvisa il firmware e spegne gli anelli.
    pub fn stop(mut self) -> B {
        if self.state != State::Off {
            self.mail(UNLOAD);
        }
        self.n.bus.w32(TX_OPTIONS, 0);
        self.n.bus.w32(RX_OPTIONS, 0);
        self.n.bus
    }
}

/// `place` è `at`, o ci si arriva passando da lì: 8 bit per livello, dal più vicino.
fn below(place: u64, at: u64) -> bool {
    let bits = (64 - at.leading_zeros()).div_ceil(8) * 8;
    at != 0 && (bits >= 64 || place & ((1 << bits) - 1) == at) && (bits < 64 || place == at)
}

/// Marca (voce 1) e modello (voce 2) dalle voci «lunghezza, tipo, dati». Solo caratteri stampabili.
/// **Da verificare**: i numeri delle voci vengono dalla memoria DROM dei dispositivi.
fn name(words: &[u32], d: &mut Device) {
    let at = |i: usize| words.get(i / 4).map(|w| w.to_le_bytes()[i % 4]);
    let mut put = |c: u8| {
        if (d.len as usize) < d.name.len() {
            d.name[d.len as usize] = c;
            d.len += 1;
        }
    };
    for want in [1, 2] {
        let mut i = 0;
        while let (Some(len), Some(kind)) = (at(i), at(i + 1)) {
            if len < 2 || i + len as usize > words.len() * 4 {
                break;
            }
            if kind == want {
                if want == 2 {
                    put(b' ');
                }
                (i + 2..i + len as usize).filter_map(at).take_while(|&c| c != 0).for_each(|c| put(if (0x20..0x7F).contains(&c) { c } else { b'?' }));
                break;
            }
            i += len as usize;
        }
    }
    if d.name[0] == b' ' {
        d.name.copy_within(1.., 0);
        d.len = d.len.saturating_sub(1);
    }
}
