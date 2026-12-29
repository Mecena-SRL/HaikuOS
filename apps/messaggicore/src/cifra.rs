//! Cassaforte di Trama dentro Messaggi: identità, sessioni cifrate con ogni persona, messaggi che
//! viaggiano come testo esadecimale (`out` e `receive_wire`). Le chiavi vere stanno nel processo
//! isolato (docs/messaggi-sicuri.md §4); qui c'è la logica, con il seme dato da chi ospita il cuore.
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_trama::tunnel::{Out, Tunnel};
use haiku_trama::pq::seal_pq;
use haiku_trama::{accept, seal_for, safety_number, start, Bundle, Identity, Public, Session};

struct Peer {
    addr: String,
    id: Public,
    s: Session,
    /// Prima chiave effimera: si ripete su ogni messaggio finché l'altro non risponde.
    hello: Option<[u8; 32]>,
    /// Segreto dell'incontro: da qui la chiave dedicata del tunnel diretto.
    sk: [u8; 32],
    tun: Option<Tunnel>,
    /// Chiave ML-KEM della persona (se l'ha mandata) e se ha già risposto con una busta ibrida
    /// (allora ha la mia e non serve più mandargliela).
    pq: Option<Vec<u8>>,
    pq_seen: bool,
}

pub struct Cassaforte {
    me: Identity,
    spk: [u8; 32],
    seed: [u8; 32],
    n: u64,
    peers: Vec<Peer>,
    bundles: Vec<(String, Bundle)>,
    /// Sessioni già sostituite (persona, segreto): un'apertura vecchia ripetuta non le riporta.
    old: Vec<(String, [u8; 32])>,
}

pub fn hex(b: &[u8]) -> String {
    b.iter().flat_map(|x| [char::from(b"0123456789abcdef"[(x >> 4) as usize]), char::from(b"0123456789abcdef"[(x & 15) as usize])]).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let d = |c: u8| (c as char).to_digit(16).map(|v| v as u8);
    (s.len() % 2 == 0).then(|| s.as_bytes().chunks(2).map(|p| Some(d(p[0])? << 4 | d(p[1])?)).collect::<Option<Vec<u8>>>())?
}

fn key(b: &[u8], at: usize) -> Option<[u8; 32]> {
    b.get(at..at + 32)?.try_into().ok()
}

impl Cassaforte {
    /// `seed`: 32 byte casuali del kernel, da tenere (cifrati) con le sessioni.
    pub fn new(seed: [u8; 32]) -> Cassaforte {
        let mut c = Cassaforte { me: Identity::new(seed), spk: [0; 32], seed, n: 0, peers: Vec::new(), bundles: Vec::new(), old: Vec::new() };
        c.spk = c.fresh();
        c
    }

    /// Segreto nuovo a ogni chiamata (derivato dal seme e da un contatore).
    fn fresh(&mut self) -> [u8; 32] {
        self.n += 1;
        let mut s = self.seed;
        s.iter_mut().zip(self.n.to_le_bytes()).for_each(|(a, b)| *a ^= b);
        // Il segreto è la pubblica di un'identità derivata: non si risale al seme.
        let p = Identity::new(s).public();
        let mut o = [0u8; 32];
        o.iter_mut().zip(p.agree.iter().zip(p.sign)).for_each(|(o, (a, b))| *o = a ^ b.rotate_left(3));
        o
    }

    /// Indirizzo della mia cassetta sul relay (32 byte).
    pub fn mailbox(&self) -> [u8; 32] {
        self.me.public().address()
    }
    pub fn public(&self) -> Public {
        self.me.public()
    }
    /// Richiesta firmata di ritiro dal relay (vale cinque minuti).
    pub fn get_request(&self, now_min: u32) -> Vec<u8> {
        self.me.get_request(now_min)
    }
    /// Il mio indirizzo (64 lettere esadecimali): è questo che si dà agli altri, non un numero.
    pub fn address(&self) -> String {
        hex(&self.me.public().address())
    }
    /// La mia prechiave firmata, da lasciare a chi vuole scrivermi.
    pub fn bundle(&self) -> Bundle {
        Bundle::new(&self.me, &self.spk)
    }
    /// Invito da dare a chi vuole scrivermi (per SMS, mail, QR, di persona): le mie chiavi.
    pub fn invite(&self) -> String {
        let b = self.bundle();
        alloc::format!("trama:{}", hex(&[b.id.sign.as_slice(), &b.id.agree, &b.spk, &b.sig].concat()))
    }

    /// Il codice dell'invito, letto: la prechiave dentro (senza ricordarla).
    pub fn parse_invite(code: &str) -> Option<Bundle> {
        let b = unhex(code.trim().strip_prefix("trama:")?)?;
        Some(Bundle { id: Public { sign: key(&b, 0)?, agree: key(&b, 32)? }, spk: key(&b, 64)?, sig: b.get(96..160)?.try_into().ok()? })
    }

    /// Certificato di dispositivo: io (la persona) dichiaro mio il dispositivo con quella prechiave.
    /// 64 byte di chi sono + 160 di prechiave del dispositivo + 64 di firma.
    pub fn device_cert(&self, dev: &Bundle) -> Vec<u8> {
        let mut c = [self.me.public().sign.as_slice(), &self.me.public().agree].concat();
        c.extend([dev.id.sign.as_slice(), &dev.id.agree, &dev.spk, &dev.sig].concat());
        let sig = self.me.sign_msg(&[b"trama-device".as_slice(), &c].concat());
        c.extend(sig);
        c
    }

    /// Legge un certificato: (indirizzo della persona, prechiave del dispositivo), se la firma è giusta.
    pub fn read_cert(cert: &[u8]) -> Option<(String, Bundle)> {
        let root = Public { sign: key(cert, 0)?, agree: key(cert, 32)? };
        let dev = Bundle { id: Public { sign: key(cert, 64)?, agree: key(cert, 96)? }, spk: key(cert, 128)?, sig: cert.get(160..224)?.try_into().ok()? };
        let sig: [u8; 64] = cert.get(224..288)?.try_into().ok()?;
        haiku_trama::verify_sig(&root.sign, &[b"trama-device".as_slice(), &cert[..224]].concat(), &sig).then_some(())?;
        dev.verify().ok()?;
        Some((hex(&root.address()), dev))
    }

    /// L'invito di una persona di cui si conosce la prechiave (per passarlo a un mio dispositivo).
    pub fn invite_of(&self, addr: &str) -> Option<String> {
        let b = self.bundles.iter().find(|b| b.0 == addr)?.1;
        Some(alloc::format!("trama:{}", hex(&[b.id.sign.as_slice(), &b.id.agree, &b.spk, &b.sig].concat())))
    }

    /// Legge un invito (`trama:…`): dà l'indirizzo della persona, e da qui posso scriverle.
    pub fn accept_invite(&mut self, code: &str) -> Option<String> {
        let b = unhex(code.trim().strip_prefix("trama:")?)?;
        self.know(Bundle { id: Public { sign: key(&b, 0)?, agree: key(&b, 32)? }, spk: key(&b, 64)?, sig: b.get(96..160)?.try_into().ok()? })
    }

    fn tunnel(&mut self, i: usize) -> &mut Tunnel {
        let idx = self.fresh()[0] as u32 | (self.n as u32) << 8;
        let p = &mut self.peers[i];
        p.tun.get_or_insert_with(|| Tunnel::new(&self.me, &p.id, p.sk, idx))
    }

    /// Apre il tunnel diretto con `addr` (dentro una finestra): il primo datagramma da mandare.
    pub fn link_hello(&mut self, addr: &str, unix_s: u64) -> Option<Vec<u8>> {
        let i = self.at(addr)?;
        let r = self.fresh();
        self.tunnel(i).hello(r, unix_s)
    }

    /// Una busta (già sigillata, `seal`) da mandare per il tunnel diretto: datagrammi pronti, se il
    /// tunnel c'è; altrimenti resta in coda finché non si apre.
    pub fn link_send(&mut self, addr: &str, now_ms: u64, sealed_hex: &str) -> Option<Vec<Vec<u8>>> {
        let i = self.at(addr)?;
        let blob = unhex(sealed_hex)?;
        let out = self.tunnel(i).send(now_ms, &blob)?;
        Some(out.into_iter().filter_map(|o| if let Out::Send(d) = o { Some(d) } else { None }).collect())
    }

    /// Un datagramma arrivato dal tunnel con `addr`: (datagrammi da rimandare, buste arrivate in esadecimale).
    pub fn link_in(&mut self, addr: &str, now_ms: u64, dg: &[u8]) -> Option<(Vec<Vec<u8>>, Vec<String>)> {
        let i = self.at(addr)?;
        let r = self.fresh();
        let (mut sends, mut blobs) = (Vec::new(), Vec::new());
        for o in self.tunnel(i).on_datagram(r, now_ms, dg) {
            match o {
                Out::Send(d) => sends.push(d),
                Out::Deliver(b) => blobs.push(hex(&b)),
            }
        }
        Some((sends, blobs))
    }

    /// Come `link_in`, ma da un indirizzo che non si sa di chi sia: lo riconosce chi ha la chiave.
    pub fn link_in_any(&mut self, now_ms: u64, dg: &[u8]) -> Option<(String, Vec<Vec<u8>>, Vec<String>)> {
        for k in 0..self.peers.len() {
            let addr = self.peers[k].addr.clone();
            if let Some((s, b)) = self.link_in(&addr, now_ms, dg) {
                if !s.is_empty() || !b.is_empty() {
                    return Some((addr, s, b));
                }
            }
        }
        None
    }

    /// Incarta `dg` (datagramma per `relay`) per tre dei nodi Fantasma, scelti a caso e diversi:
    /// torna dove mandare la cella e la cella. Con meno di tre nodi non si può.
    pub fn ghost(&mut self, nodes: &[([u8; 32], ([u8; 4], u16))], relay: ([u8; 4], u16), dg: &[u8]) -> Option<(([u8; 4], u16), Vec<u8>)> {
        use haiku_trama::fantasma::{wrap, Hop};
        if nodes.len() < 3 {
            return None;
        }
        let r = self.fresh();
        let mut pick = [0usize; 3];
        let mut left: Vec<usize> = (0..nodes.len()).collect();
        for (k, p) in pick.iter_mut().enumerate() {
            *p = left.remove(r[k] as usize % left.len());
        }
        let h = |i: usize| Hop { agree: nodes[pick[i]].0, next: nodes[pick[(i + 1) % 3]].1 };
        let seeds = [self.fresh(), self.fresh(), self.fresh()];
        let rnd = self.fresh();
        let payload = [&relay.0[..], &relay.1.to_le_bytes(), dg].concat();
        let cell = wrap(&[h(0), h(1), h(2)], &seeds, &rnd, &payload).ok()?;
        Some((nodes[pick[0]].1, cell))
    }

    /// La mia identità (per firmare nei gruppi).
    pub fn identity(&self) -> &Identity {
        &self.me
    }

    /// Un segreto nuovo di 32 byte (per un gruppo o una catena).
    pub fn fresh_key(&mut self) -> [u8; 32] {
        self.fresh()
    }

    /// La chiave di firma di una persona di cui ho una sessione o una prechiave.
    pub fn sign_of(&self, addr: &str) -> Option<[u8; 32]> {
        self.at(addr).map(|i| self.peers[i].id.sign).or_else(|| self.bundles.iter().find(|b| b.0 == addr).map(|b| b.1.id.sign))
    }

    /// Un numero casuale breve (16 lettere) per dare un nome a un gruppo.
    pub fn random_id(&mut self) -> String {
        hex(&self.fresh()[..8])
    }

    /// Segreto delle finestre con questa persona (uguale sui due telefoni).
    pub fn window_key(&self, addr: &str) -> Option<[u8; 32]> {
        Some(self.peers[self.at(addr)?].sk)
    }

    /// Dimentica una persona (richiesta rifiutata).
    pub fn forget(&mut self, addr: &str) {
        self.peers.retain(|p| p.addr != addr);
        self.bundles.retain(|b| b.0 != addr);
    }

    /// La prechiave di una persona (da un invito o da un codice): serve per scriverle per prima.
    pub fn know(&mut self, b: Bundle) -> Option<String> {
        b.verify().ok()?;
        let a = hex(&b.id.address());
        self.bundles.retain(|x| x.0 != a);
        self.bundles.push((a.clone(), b));
        Some(a)
    }

    /// Testo da salvare (seme, contatore, prechiavi conosciute, sessioni): contiene segreti.
    pub fn save(&self) -> String {
        let mut o = format!("V {} {}\n", hex(&self.seed), self.n);
        for (_, b) in &self.bundles {
            o += &format!("B {}\n", hex(&[b.id.sign.as_slice(), &b.id.agree, &b.spk, &b.sig].concat()));
        }
        for p in &self.peers {
            o += &format!("P {} {} {} {} {} {} {}\n", hex(&[p.id.sign, p.id.agree].concat()), p.hello.map_or(String::from("-"), |h| hex(&h)), hex(&p.s.to_bytes()), p.addr, hex(&p.sk), p.pq.as_ref().map_or(String::from("-"), |k| hex(k)), p.pq_seen as u8);
        }
        for (a, sk) in &self.old {
            o += &format!("O {a} {}\n", hex(sk));
        }
        o
    }

    /// La cassaforte da mettere in una copia di sicurezza: chi sono e le prechiavi degli altri,
    /// **senza sessioni**: rimettere in uso un Double Ratchet vecchio ripeterebbe le chiavi.
    pub fn copy(&self) -> String {
        self.save().lines().filter(|l| l.starts_with("V ") || l.starts_with("B ")).map(|l| format!("{l}\n")).collect()
    }

    /// Dopo un ripristino il contatore salta avanti: i segreti «nuovi» non ripetono quelli di prima.
    pub fn skip(&mut self, now_s: u64) {
        self.n += (1 << 32) + (now_s << 20);
    }

    pub fn load(text: &str) -> Option<Cassaforte> {
        let mut c: Option<Cassaforte> = None;
        for l in text.lines() {
            let f: Vec<&str> = l.split(' ').collect();
            match (f.as_slice(), c.as_mut()) {
                (["V", seed, n], None) => {
                    let mut v = Cassaforte::new(unhex(seed)?.try_into().ok()?);
                    v.n = n.parse().ok()?;
                    c = Some(v);
                }
                (["B", b], Some(c)) => {
                    let b = unhex(b)?;
                    c.know(Bundle { id: Public { sign: key(&b, 0)?, agree: key(&b, 32)? }, spk: key(&b, 64)?, sig: b.get(96..160)?.try_into().ok()? });
                }
                (["P", id, hello, s, addr, sk, pq, seen], Some(c)) => {
                    let id = unhex(id)?;
                    let id = Public { sign: key(&id, 0)?, agree: key(&id, 32)? };
                    let hello = if *hello == "-" { None } else { Some(key(&unhex(hello)?, 0)?) };
                    c.peers.push(Peer { addr: (*addr).into(), id, s: Session::from_bytes(&unhex(s)?)?, hello, sk: key(&unhex(sk)?, 0)?, tun: None, pq: if *pq == "-" { None } else { Some(unhex(pq)?) }, pq_seen: *seen == "1" });
                }
                (["O", a, sk], Some(c)) => c.old.push(((*a).into(), key(&unhex(sk)?, 0)?)),
                _ => {}
            }
        }
        c
    }

    fn ad(&self, p: &Public) -> Vec<u8> {
        // Stesso ordine su entrambi i telefoni.
        let (a, b) = (self.me.public().address(), p.address());
        if a < b { [a, b].concat() } else { [b, a].concat() }
    }

    fn at(&self, addr: &str) -> Option<usize> {
        self.peers.iter().position(|p| p.addr == addr)
    }

    /// Numero di sicurezza con una persona: «12345 …» (le cifre; i quattro segni li disegna l'app).
    pub fn safety(&self, addr: &str) -> Option<String> {
        let p = &self.peers[self.at(addr)?];
        let (n, _) = safety_number(&self.me.public(), &p.id);
        Some(n.iter().map(|g| alloc::format!("{g:05}")).collect::<Vec<_>>().join(" "))
    }

    /// Cifra `text` per `addr`; il primo messaggio porta anche l'apertura della conversazione.
    pub fn seal(&mut self, addr: &str, text: &str) -> Option<String> {
        if self.at(addr).is_none() {
            let b = self.bundles.iter().find(|b| b.0 == addr)?.1;
            let (eph, fresh) = (self.fresh(), self.fresh());
            let (sk, eph_pub) = start(&self.me, &eph, &b).ok()?;
            let s = Session::alice(sk, b.spk, fresh).ok()?;
            self.peers.push(Peer { addr: addr.into(), id: b.id, s, hello: Some(eph_pub), sk, tun: None, pq: None, pq_seen: false });
        }
        let i = self.at(addr)?;
        let ad = self.ad(&self.peers[i].id);
        // Dentro: «1» + la mia chiave ML-KEM finché l'altro non risponde con una busta ibrida.
        let mut pt = Vec::new();
        if self.peers[i].pq_seen {
            pt.push(0);
        } else {
            pt.push(1);
            pt.extend(self.me.pq_public());
        }
        pt.extend(text.as_bytes());
        let msg = self.peers[i].s.encrypt(&ad, &pt).ok()?;
        let mut w = Vec::new();
        match self.peers[i].hello {
            Some(e) => {
                w.push(1);
                w.extend(self.me.public().sign);
                w.extend(self.me.public().agree);
                w.extend(e);
            }
            None => w.push(2),
        }
        w.extend(msg);
        // Busta sigillata per chi riceve: il relay non vede né testo né mittente. Ibrida
        // (anche post-quantum) quando si ha la chiave ML-KEM dell'altro.
        let to = self.peers[i].id.agree;
        let eph = self.fresh();
        let blob = match self.peers[i].pq.clone() {
            Some(ek) => {
                let m = self.fresh();
                seal_pq(&to, &ek, &eph, &m, &w).ok()?
            }
            None => seal_for(&to, &eph, &w).ok()?,
        };
        Some(hex(&blob))
    }

    /// Toglie l'involucro del testo: la chiave ML-KEM dell'altro (se c'è) si ricorda.
    fn inner(&mut self, i: usize, t: Vec<u8>, hybrid: bool) -> Option<(String, String)> {
        let ek = haiku_trama::pq::EK_LEN;
        let text = match *t.first()? {
            1 if t.len() > 1 + ek => {
                self.peers[i].pq = Some(t[1..1 + ek].to_vec());
                &t[1 + ek..]
            }
            0 => &t[1..],
            _ => return None,
        };
        self.peers[i].pq_seen |= hybrid;
        Some((self.peers[i].addr.clone(), String::from_utf8(text.to_vec()).ok()?))
    }

    /// Apre un messaggio arrivato: (indirizzo di chi scrive, testo). `None` se non è valido.
    pub fn open(&mut self, wire: &str) -> Option<(String, String)> {
        let raw = unhex(wire)?;
        let w = self.me.open_sealed(&raw).ok()?;
        let hybrid = raw[0] == 2;
        let (from, body) = match *w.first()? {
            1 => (Some(Public { sign: key(&w, 1)?, agree: key(&w, 33)? }), (key(&w, 65)?, w.get(97..)?)),
            2 => (None, ([0; 32], w.get(1..)?)),
            _ => return None,
        };
        let fresh = self.fresh();
        if let Some(id) = from {
            let addr = hex(&id.address());
            if self.at(&addr).is_none() {
                let sk = accept(&self.me, &self.spk, &id, &body.0).ok()?;
                self.peers.push(Peer { addr, id, s: Session::bob(sk, self.spk), hello: None, sk, tun: None, pq: None, pq_seen: false });
            }
            let i = self.at(&hex(&id.address()))?;
            let ad = self.ad(&id);
            if let Ok(t) = self.peers[i].s.decrypt(fresh, &ad, body.1) {
                self.peers[i].hello = None;
                return self.inner(i, t, hybrid);
            }
            let sk = accept(&self.me, &self.spk, &id, &body.0).ok()?;
            let mut s = Session::bob(sk, self.spk);
            let t = s.decrypt(fresh, &ad, body.1).ok()?;
            // Ci siamo scritti per primi tutti e due: vale l'apertura di chi ha l'indirizzo minore
            // (l'altra si legge lo stesso). Se invece eravamo già d'accordo, l'altro è ripartito
            // (copia ripristinata): vale la sua, solo se è nuova.
            if self.peers[i].hello.is_none() {
                let addr = &self.peers[i].addr;
                if sk == self.peers[i].sk || self.old.iter().any(|o| o.0 == *addr && o.1 == sk) {
                    return None;
                }
                self.old.push((addr.clone(), self.peers[i].sk));
                (self.peers[i].s, self.peers[i].sk, self.peers[i].tun, self.peers[i].pq_seen) = (s, sk, None, false);
            } else if self.peers[i].addr < self.address() {
                (self.peers[i].s, self.peers[i].sk, self.peers[i].hello, self.peers[i].tun) = (s, sk, None, None);
            }
            return self.inner(i, t, hybrid);
        }
        // Senza intestazione: prova con ogni persona conosciuta (lo stato non cambia se fallisce).
        for i in 0..self.peers.len() {
            let ad = self.ad(&self.peers[i].id);
            if let Ok(t) = self.peers[i].s.decrypt(fresh, &ad, body.1) {
                self.peers[i].hello = None;
                return self.inner(i, t, hybrid);
            }
        }
        None
    }
}
