//! Gioco in rete senza server esterno: un dispositivo fa da host (ospita la partita), gli altri
//! sono client. Tutti tengono una copia completa della `Match` creata dallo stesso seme
//! ("stato condiviso"): l'host decide l'ordine delle mosse, le valida e le rimanda a tutti
//! numerate (`ply`) con l'impronta dello stato dopo la mossa, così ogni copia verifica di essere allineata.
//!
//! Messaggi a dimensione fissa (`MSG` byte), con CRC-16. Un client che perde un messaggio lo
//! richiede (`Resend`); i duplicati si scartano. Le IA girano sull'host.
//!
//! Limite noto: le copie contengono tutte le mani, quindi un client modificato potrebbe barare.
//! Va bene fra amici sulla stessa rete; per avversari non fidati servirebbe uno stato nascosto per client.

use crate::ai::{self, Level};
use crate::card::{Card, CardSet, Rng};
use crate::game::{Config, GameKind, Match};
use crate::rules::{Event, Move, PlayError, Rules, MAX_PLAYERS};
use crate::session::Seat;

/// Dimensione di ogni messaggio.
pub const MSG: usize = 20;
const MAGIC: u8 = 0xC4;
pub const VERSION: u8 = 1;
/// Mosse conservate dall'host per le richieste di reinvio.
pub const LOG: usize = 64;

pub type Frame = [u8; MSG];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    /// Client → host: chiede un posto.
    Hello { version: u8 },
    /// Host → client: posto assegnato e configurazione della partita (seme incluso).
    Welcome { seat: u8, cfg: Config, seats: [Seat; MAX_PLAYERS] },
    /// Client → host: propone la propria mossa.
    Propose { ply: u16, mv: Move },
    /// Host → tutti: mossa accettata numero `ply` (da 0), impronta dello stato dopo la mossa.
    Applied { ply: u16, player: u8, mv: Move, digest: u32 },
    /// Host → client: mossa rifiutata.
    Reject { ply: u16, reason: u8 },
    /// Client → host: reinvia le mosse da `ply` in poi.
    Resend { ply: u16 },
    /// Host → tutti: inizia la mano `hand_no` (dopo il riepilogo).
    NextHand { ply: u16, hand_no: u16 },
    /// Partita piena o versione diversa.
    Full,
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

fn put_mask(b: &mut [u8], s: CardSet) {
    b[..5].copy_from_slice(&s.0.to_le_bytes()[..5]);
}

fn get_mask(b: &[u8]) -> CardSet {
    let mut x = [0u8; 8];
    x[..5].copy_from_slice(&b[..5]);
    CardSet(u64::from_le_bytes(x))
}

fn seat_code(s: Seat) -> u8 {
    match s {
        Seat::Human => 0,
        Seat::Remote => 1,
        Seat::Ai(l) => 2 + l as u8,
    }
}

fn seat_from(c: u8) -> Option<Seat> {
    match c {
        0 => Some(Seat::Human),
        1 => Some(Seat::Remote),
        2..=4 => Some(Seat::Ai(Level::from_index(c - 2))),
        _ => None,
    }
}

impl Msg {
    /// Codifica: `[magic, tipo, carico (16 byte), crc16]`.
    pub fn encode(&self) -> Frame {
        let mut f = [0u8; MSG];
        f[0] = MAGIC;
        let p = &mut f[2..MSG - 2];
        f[1] = match *self {
            Msg::Hello { version } => {
                p[0] = version;
                1
            }
            Msg::Welcome { seat, cfg, seats } => {
                p[0] = seat;
                p[1] = cfg.kind as u8;
                p[2] = cfg.players;
                p[3..5].copy_from_slice(&cfg.target.to_le_bytes());
                p[5..9].copy_from_slice(&cfg.seed.to_le_bytes());
                for i in 0..MAX_PLAYERS {
                    p[9 + i] = seat_code(seats[i]);
                }
                2
            }
            Msg::Propose { ply, mv } => {
                p[0..2].copy_from_slice(&ply.to_le_bytes());
                p[2] = mv.card.0;
                put_mask(&mut p[3..8], mv.take);
                3
            }
            Msg::Applied { ply, player, mv, digest } => {
                p[0..2].copy_from_slice(&ply.to_le_bytes());
                p[2] = mv.card.0;
                put_mask(&mut p[3..8], mv.take);
                p[8] = player;
                p[9..13].copy_from_slice(&digest.to_le_bytes());
                4
            }
            Msg::Reject { ply, reason } => {
                p[0..2].copy_from_slice(&ply.to_le_bytes());
                p[2] = reason;
                5
            }
            Msg::Resend { ply } => {
                p[0..2].copy_from_slice(&ply.to_le_bytes());
                6
            }
            Msg::NextHand { ply, hand_no } => {
                p[0..2].copy_from_slice(&ply.to_le_bytes());
                p[2..4].copy_from_slice(&hand_no.to_le_bytes());
                7
            }
            Msg::Full => 8,
        };
        let c = crc16(&f[..MSG - 2]);
        f[MSG - 2..].copy_from_slice(&c.to_le_bytes());
        f
    }

    /// Decodifica; `None` se il messaggio è corrotto o sconosciuto.
    pub fn decode(f: &Frame) -> Option<Msg> {
        if f[0] != MAGIC || crc16(&f[..MSG - 2]).to_le_bytes() != f[MSG - 2..] {
            return None;
        }
        let p = &f[2..MSG - 2];
        let u16at = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]);
        let card = |i: usize| if p[i] < 40 { Some(Card(p[i])) } else { None };
        Some(match f[1] {
            1 => Msg::Hello { version: p[0] },
            2 => {
                let kind = GameKind::from_index(p[1])?;
                let players = p[2];
                if !kind.players_ok(players as usize) {
                    return None;
                }
                let mut seats = [Seat::Human; MAX_PLAYERS];
                for i in 0..MAX_PLAYERS {
                    seats[i] = seat_from(p[9 + i])?;
                }
                let cfg = Config { kind, players, target: u16at(3), seed: u32::from_le_bytes([p[5], p[6], p[7], p[8]]) };
                Msg::Welcome { seat: p[0], cfg, seats }
            }
            3 => Msg::Propose { ply: u16at(0), mv: Move { card: card(2)?, take: get_mask(&p[3..8]) } },
            4 => Msg::Applied {
                ply: u16at(0),
                mv: Move { card: card(2)?, take: get_mask(&p[3..8]) },
                player: p[8],
                digest: u32::from_le_bytes([p[9], p[10], p[11], p[12]]),
            },
            5 => Msg::Reject { ply: u16at(0), reason: p[2] },
            6 => Msg::Resend { ply: u16at(0) },
            7 => Msg::NextHand { ply: u16at(0), hand_no: u16at(2) },
            8 => Msg::Full,
            _ => return None,
        })
    }
}

/// Codice di rifiuto di una mossa.
pub const R_TURN: u8 = 1;
pub const R_ILLEGAL: u8 = 2;
pub const R_STALE: u8 = 3;

fn reason(e: PlayError) -> u8 {
    match e {
        PlayError::Over => R_STALE,
        _ => R_ILLEGAL,
    }
}

/// Destinatario di un messaggio dell'host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// Il client sul collegamento indicato.
    Link(u8),
    All,
}

/// Una voce del registro dell'host: messaggio numerato `ply`.
#[derive(Clone, Copy)]
struct Entry {
    ply: u16,
    msg: Msg,
}

/// Host: ospita la partita. I client sono collegamenti numerati 0..; il posto di ogni client è in `link_seat`.
pub struct Host {
    pub m: Match,
    /// Posti visti dall'host: `Human` = umano sull'host, `Remote` = client, `Ai` = IA sull'host.
    pub seats: [Seat; MAX_PLAYERS],
    pub link_seat: [Option<u8>; MAX_PLAYERS],
    /// Numero della prossima voce del registro.
    pub ply: u16,
    log: [Option<Entry>; LOG],
    rng: Rng,
}

impl Host {
    pub fn new(cfg: Config, seats: [Seat; MAX_PLAYERS]) -> Host {
        Host { m: Match::new(cfg), seats, link_seat: [None; MAX_PLAYERS], ply: 0, log: [None; LOG], rng: Rng::new(cfg.seed ^ 0xA11) }
    }

    fn record(&mut self, msg: Msg, out: &mut impl FnMut(To, Frame)) {
        self.log[self.ply as usize % LOG] = Some(Entry { ply: self.ply, msg });
        self.ply = self.ply.wrapping_add(1);
        out(To::All, msg.encode());
    }

    fn apply(&mut self, mv: Move, out: &mut impl FnMut(To, Frame)) -> Result<Event, PlayError> {
        let player = self.m.game.current() as u8;
        let ev = self.m.play(mv)?;
        let msg = Msg::Applied { ply: self.ply, player, mv, digest: self.m.digest() };
        self.record(msg, out);
        Ok(ev)
    }

    /// Mossa dell'umano seduto all'host.
    pub fn play_local(&mut self, mv: Move, out: &mut impl FnMut(To, Frame)) -> Result<Event, PlayError> {
        if self.m.game.over() || self.seats[self.m.game.current()] != Seat::Human {
            return Err(PlayError::NotInHand);
        }
        self.apply(mv, out)
    }

    /// Fa giocare le IA dell'host finché tocca a loro.
    pub fn run_ai(&mut self, out: &mut impl FnMut(To, Frame)) -> usize {
        let mut k = 0;
        while !self.m.game.over() {
            let Seat::Ai(l) = self.seats[self.m.game.current()] else { break };
            let mv = ai::choose(&self.m.game, l, &mut self.rng);
            self.apply(mv, out).expect("mossa IA legale");
            k += 1;
        }
        k
    }

    /// Mano finita: avvia la successiva e lo annuncia.
    pub fn next_hand(&mut self, out: &mut impl FnMut(To, Frame)) -> bool {
        if !self.m.game.over() || !self.m.next_hand() {
            return false;
        }
        let msg = Msg::NextHand { ply: self.ply, hand_no: self.m.hand_no };
        self.record(msg, out);
        true
    }

    /// Gestisce un messaggio arrivato dal collegamento `link`.
    pub fn handle(&mut self, link: u8, f: &Frame, out: &mut impl FnMut(To, Frame)) {
        let Some(msg) = Msg::decode(f) else { return };
        match msg {
            Msg::Hello { version } => {
                if let Some(seat) = self.link_seat[link as usize] {
                    // Hello ripetuto: rimanda lo stesso benvenuto.
                    out(To::Link(link), Msg::Welcome { seat, cfg: self.m.cfg, seats: self.seats }.encode());
                    return;
                }
                let n = self.m.cfg.players as usize;
                let taken = |s: usize| self.link_seat.iter().any(|x| *x == Some(s as u8));
                let free = (0..n).find(|&s| self.seats[s] == Seat::Remote && !taken(s));
                match free {
                    Some(s) if version == VERSION && self.ply == 0 => {
                        self.link_seat[link as usize] = Some(s as u8);
                        out(To::Link(link), Msg::Welcome { seat: s as u8, cfg: self.m.cfg, seats: self.seats }.encode());
                    }
                    _ => out(To::Link(link), Msg::Full.encode()),
                }
            }
            Msg::Propose { ply, mv } => {
                let Some(seat) = self.link_seat[link as usize] else { return };
                if ply != self.ply {
                    // Mossa vecchia (già applicata) o fuori sequenza.
                    out(To::Link(link), Msg::Reject { ply, reason: R_STALE }.encode());
                    return;
                }
                if self.m.game.over() || self.m.game.current() != seat as usize {
                    out(To::Link(link), Msg::Reject { ply, reason: R_TURN }.encode());
                    return;
                }
                if let Err(e) = self.apply(mv, out) {
                    out(To::Link(link), Msg::Reject { ply, reason: reason(e) }.encode());
                }
            }
            Msg::Resend { ply } => {
                let mut p = ply;
                while p != self.ply {
                    match self.log[p as usize % LOG] {
                        Some(e) if e.ply == p => out(To::Link(link), e.msg.encode()),
                        _ => break,
                    }
                    p = p.wrapping_add(1);
                }
            }
            _ => {}
        }
    }
}

/// Esito di un messaggio per il client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Got {
    Nothing,
    Joined(u8),
    Full,
    Applied(Event),
    NextHand(u16),
    Rejected(u8),
    /// L'impronta non coincide: la copia locale non è allineata (non deve succedere).
    Desync,
    /// Manca un messaggio: inviare questo (`Resend`).
    Missing(Frame),
}

/// Client: copia locale della partita, ricevuta dall'host.
pub struct Client {
    pub seat: Option<u8>,
    pub m: Option<Match>,
    pub seats: [Seat; MAX_PLAYERS],
    /// Prossima voce attesa dal registro dell'host.
    pub ply: u16,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub const fn new() -> Client {
        Client { seat: None, m: None, seats: [Seat::Remote; MAX_PLAYERS], ply: 0 }
    }

    pub fn hello(&self) -> Frame {
        Msg::Hello { version: VERSION }.encode()
    }

    /// Tocca a questo client?
    pub fn my_turn(&self) -> bool {
        match (&self.m, self.seat) {
            (Some(m), Some(s)) => !m.game.over() && m.game.current() == s as usize,
            _ => false,
        }
    }

    /// Messaggio per proporre la mossa (la copia locale cambia solo quando l'host la conferma).
    pub fn propose(&self, mv: Move) -> Option<Frame> {
        if !self.my_turn() {
            return None;
        }
        Some(Msg::Propose { ply: self.ply, mv }.encode())
    }

    pub fn handle(&mut self, f: &Frame) -> Got {
        let Some(msg) = Msg::decode(f) else { return Got::Nothing };
        match msg {
            Msg::Welcome { seat, cfg, seats } => {
                if self.m.is_none() {
                    self.seat = Some(seat);
                    self.m = Some(Match::new(cfg));
                    // Visto dal client: il proprio posto è umano, gli altri umani sono remoti.
                    for i in 0..MAX_PLAYERS {
                        self.seats[i] = match seats[i] {
                            _ if i == seat as usize => Seat::Human,
                            Seat::Ai(l) => Seat::Ai(l),
                            _ => Seat::Remote,
                        };
                    }
                    return Got::Joined(seat);
                }
                Got::Nothing
            }
            Msg::Full => Got::Full,
            Msg::Reject { reason, .. } => Got::Rejected(reason),
            Msg::Applied { ply, .. } | Msg::NextHand { ply, .. } => {
                let Some(m) = self.m.as_mut() else { return Got::Nothing };
                if ply < self.ply {
                    return Got::Nothing; // duplicato
                }
                if ply > self.ply {
                    return Got::Missing(Msg::Resend { ply: self.ply }.encode());
                }
                match msg {
                    Msg::Applied { player, mv, digest, .. } => {
                        if m.game.over() || m.game.current() != player as usize {
                            return Got::Desync;
                        }
                        let Ok(ev) = m.play(mv) else { return Got::Desync };
                        self.ply += 1;
                        if m.digest() != digest {
                            return Got::Desync;
                        }
                        Got::Applied(ev)
                    }
                    Msg::NextHand { hand_no, .. } => {
                        if !m.next_hand() || m.hand_no != hand_no {
                            return Got::Desync;
                        }
                        self.ply += 1;
                        Got::NextHand(hand_no)
                    }
                    _ => Got::Nothing,
                }
            }
            _ => Got::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn codec_roundtrip_and_corruption() {
        let cfg = Config::new(GameKind::Scopone, 4, 0xDEADBEEF);
        let seats = [Seat::Human, Seat::Remote, Seat::Ai(Level::Difficile), Seat::Remote];
        let mv = Move { card: Card(39), take: CardSet(0xFF_0000_0001) };
        let msgs = [
            Msg::Hello { version: 1 },
            Msg::Welcome { seat: 3, cfg, seats },
            Msg::Propose { ply: 513, mv },
            Msg::Applied { ply: 7, player: 2, mv, digest: 0x1234_5678 },
            Msg::Reject { ply: 9, reason: R_TURN },
            Msg::Resend { ply: 65535 },
            Msg::NextHand { ply: 3, hand_no: 4 },
            Msg::Full,
        ];
        for m in msgs {
            let f = m.encode();
            assert_eq!(f.len(), MSG);
            assert_eq!(Msg::decode(&f), Some(m));
            for i in 0..MSG {
                let mut g = f;
                g[i] ^= 0x10;
                assert_eq!(Msg::decode(&g), None, "byte {i} alterato");
            }
        }
    }

    /// Rete simulata: code per collegamento, con opzioni per duplicare e perdere messaggi.
    struct Net {
        to_host: VecDeque<(u8, Frame)>,
        to_client: [VecDeque<Frame>; 2],
        dup: bool,
        drop_every: usize,
        sent: usize,
    }

    impl Net {
        fn deliver(&mut self, to: To, f: Frame) {
            self.sent += 1;
            if self.drop_every > 0 && self.sent % self.drop_every == 0 {
                return;
            }
            let copies = if self.dup { 2 } else { 1 };
            for _ in 0..copies {
                match to {
                    To::Link(l) => self.to_client[l as usize].push_back(f),
                    To::All => {
                        for q in self.to_client.iter_mut() {
                            q.push_back(f);
                        }
                    }
                }
            }
        }
    }

    /// Partita completa: host (umano IA-simulato al posto 0) e due client (posti 1 e 2).
    fn play_match(kind: GameKind, n: usize, dup: bool, drop_every: usize) -> (Host, [Client; 2]) {
        let cfg = Config::new(kind, n, 77);
        let mut seats = [Seat::Remote; MAX_PLAYERS];
        seats[0] = Seat::Human;
        if n == 4 {
            seats[3] = Seat::Ai(Level::Medio);
        }
        let mut host = Host::new(cfg, seats);
        let mut clients = [Client::new(), Client::new()];
        let mut net = Net { to_host: VecDeque::new(), to_client: [VecDeque::new(), VecDeque::new()], dup, drop_every, sent: 0 };
        for (i, c) in clients.iter().enumerate() {
            net.to_host.push_back((i as u8, c.hello()));
        }
        let mut rng = Rng::new(5);
        let mut rounds = 0;
        loop {
            rounds += 1;
            assert!(rounds < 100_000, "la partita non termina");
            // L'host smaltisce la coda.
            while let Some((l, f)) = net.to_host.pop_front() {
                host.handle(l, &f, &mut |to, f| net.deliver(to, f));
            }
            host.run_ai(&mut |to, f| net.deliver(to, f));
            if host.m.game.over() {
                if host.m.finished() {
                    // Consegna finale senza perdite, poi verifica.
                    net.drop_every = 0;
                } else {
                    host.next_hand(&mut |to, f| net.deliver(to, f));
                }
            } else if host.seats[host.m.game.current()] == Seat::Human {
                let mv = ai::choose(&host.m.game, Level::Medio, &mut rng);
                host.play_local(mv, &mut |to, f| net.deliver(to, f)).unwrap();
            }
            // I client leggono, chiedono reinvii, giocano il loro turno.
            for (i, c) in clients.iter_mut().enumerate() {
                while let Some(f) = net.to_client[i].pop_front() {
                    match c.handle(&f) {
                        Got::Missing(r) => net.to_host.push_back((i as u8, r)),
                        Got::Desync => panic!("client {i} disallineato"),
                        _ => {}
                    }
                }
                if c.my_turn() {
                    let mv = ai::choose(&c.m.as_ref().unwrap().game, Level::Medio, &mut rng);
                    net.to_host.push_back((i as u8, c.propose(mv).unwrap()));
                } else if c.m.is_some() && c.ply < host.ply && net.to_client[i].is_empty() {
                    // Silenzio ma indietro: un messaggio è andato perso.
                    net.to_host.push_back((i as u8, Msg::Resend { ply: c.ply }.encode()));
                }
            }
            let synced = clients.iter().all(|c| c.ply == host.ply);
            if host.m.finished() && synced && net.to_host.is_empty() {
                break;
            }
        }
        (host, clients)
    }

    #[test]
    fn two_clients_follow_the_host() {
        for (kind, n) in [(GameKind::Scopa, 3), (GameKind::Briscola, 4), (GameKind::Scopone, 4)] {
            let (host, clients) = play_match(kind, n, false, 0);
            for c in &clients {
                let m = c.m.as_ref().unwrap();
                assert_eq!(m.digest(), host.m.digest());
                assert_eq!(m.scores, host.m.scores);
                assert!(m.finished());
            }
            assert_eq!(clients[0].seat, Some(1));
            assert_eq!(clients[1].seat, Some(2));
        }
    }

    #[test]
    fn duplicates_and_losses_are_recovered() {
        let (host, clients) = play_match(GameKind::Scopa, 3, true, 0);
        assert!(clients.iter().all(|c| c.m.as_ref().unwrap().digest() == host.m.digest()));
        let (host, clients) = play_match(GameKind::Briscola, 4, false, 7);
        assert!(clients.iter().all(|c| c.m.as_ref().unwrap().digest() == host.m.digest()));
    }

    #[test]
    fn host_rejects_bad_proposals() {
        let cfg = Config::new(GameKind::Scopa, 2, 9);
        let mut host = Host::new(cfg, [Seat::Human, Seat::Remote, Seat::Human, Seat::Human]);
        let mut c = Client::new();
        let mut out = Vec::new();
        host.handle(0, &c.hello(), &mut |to, f| out.push((to, f)));
        assert!(matches!(c.handle(&out[0].1), Got::Joined(1)));
        // Un secondo client non trova posto.
        out.clear();
        host.handle(1, &Client::new().hello(), &mut |to, f| out.push((to, f)));
        assert_eq!(Msg::decode(&out[0].1), Some(Msg::Full));
        // Non è il turno del client (il mazziere è 1: tocca allo 0, l'host).
        out.clear();
        let card = c.m.as_ref().unwrap().game.hand(1).first().unwrap();
        let f = Msg::Propose { ply: 0, mv: Move::place(card) }.encode();
        host.handle(0, &f, &mut |to, f| out.push((to, f)));
        assert_eq!(Msg::decode(&out[0].1), Some(Msg::Reject { ply: 0, reason: R_TURN }));
        // L'host gioca; poi il client propone una carta che non ha.
        let mut l = crate::rules::MoveList::new();
        host.m.game.legal(&mut l);
        out.clear();
        host.play_local(l.as_slice()[0], &mut |to, f| out.push((to, f))).unwrap();
        assert!(matches!(c.handle(&out[0].1), Got::Applied(_)));
        out.clear();
        let not_mine = (0..40).map(Card).find(|x| !c.m.as_ref().unwrap().game.hand(1).contains(*x)).unwrap();
        host.handle(0, &Msg::Propose { ply: 1, mv: Move::place(not_mine) }.encode(), &mut |to, f| out.push((to, f)));
        assert_eq!(Msg::decode(&out[0].1), Some(Msg::Reject { ply: 1, reason: R_ILLEGAL }));
        // Mossa con numero vecchio.
        out.clear();
        host.handle(0, &Msg::Propose { ply: 0, mv: Move::place(card) }.encode(), &mut |to, f| out.push((to, f)));
        assert_eq!(Msg::decode(&out[0].1), Some(Msg::Reject { ply: 0, reason: R_STALE }));
        assert_eq!(host.ply, 1);
    }
}
