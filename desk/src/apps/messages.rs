//! Messaggi: il cuore `haiku_messaggi` (`apps/messaggicore`: elenco unico SMS + Trama, cartelle,
//! bolle regolabili, messaggi che spariscono) disegnato a comandi (`iso::paint_cmds`) con ☰, verbi
//! e riga in fondo da `iso::decl`. Gli SMS passano dal telefono (`haiku-phonecore`, modem finto
//! finché il kernel non collega il vero); i messaggi Trama aspettano il collegamento a `trama/`.
use super::iso;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::suono::{Cosa, Nastro, Stato, Voce};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_messaggi::{Chan, Messaggi, K_CLICK, K_MENU, K_SYS, SYS_CERCA};
use haiku_phonecore::phone::Phone;
use haiku_phonecore::telephony::SimModem;
use prisma::audio::Stream;

const DAL_2000_AL_2026_MIN: u32 = 9497 * 1440;

pub struct Messages {
    pub phone: Phone<SimModem>,
    pub c: Messaggi,
    /// SMS del telefono già passati al cuore.
    seen: usize,
    /// Dati cambiati dall'ultimo salvataggio.
    changed: bool,
    /// Buste Trama per persone con indirizzo noto, in attesa della finestra: (persona, busta, secondo).
    pending: Vec<(String, String, u64)>,
    relay: haiku_messaggi::relayc::Client,
    /// Segnaposto delle richieste uscite dai nodi Fantasma: la risposta torna con lo stesso.
    tokens: Vec<[u8; 8]>,
    /// Ultima finestra in cui si è aperto il tunnel con ogni persona.
    opened: Vec<(String, u64)>,
    now_s: u64,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    pronto: bool,
    /// Miniature degli allegati (chiave di `haiku_messaggi::att_key`, immagine ridotta).
    thumbs: Vec<(u32, crate::paint::Bitmap)>,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Il microfono mentre si registra un vocale, e ciò che è entrato (stereo).
    book: (usize, usize),
    mic: Option<(Box<dyn Voce>, Vec<i32>)>,
    /// Il vocale che si sta ascoltando: chiave, file, nastro e millisecondo.
    ascolto: Option<(u32, Stream<Vec<u8>>, Nastro, u32)>,
}

impl Default for Messages {
    fn default() -> Self {
        Self::new()
    }
}

impl Messages {
    /// Una richiesta al relay: con Fantasma attivo parte da tre nodi a caso (con ritardi) e la
    /// risposta torna per la stessa strada; altrimenti va dritta.
    fn to_relay(&mut self, relay: ([u8; 4], u16), d: Vec<u8>) {
        let ghosted = if self.c.ghost { self.c.vault.as_mut().and_then(|v| v.ghost(crate::messaggi_dati::nodes(), relay, &d).map(|g| (g, v.fresh_key()))) } else { None };
        match ghosted {
            Some((((nip, nport), cell), k)) => {
                let t: [u8; 8] = k[..8].try_into().unwrap();
                self.tokens.push(t);
                if self.tokens.len() > 64 {
                    self.tokens.remove(0);
                }
                crate::messaggi_dati::net_send(nip, nport, haiku_messaggi::trama::fantasma::with_token(&cell, t));
            }
            None => crate::messaggi_dati::net_send(relay.0, relay.1, d),
        }
    }

    pub fn new() -> Messages {
        let mut m = Messages { phone: Phone::new(SimModem::new()), c: Messaggi::new(), seen: 0, changed: false, pending: Vec::new(), relay: Default::default(), tokens: Vec::new(), opened: Vec::new(), now_s: 0, at: (0, 0), sent: Default::default(), pronto: false, thumbs: Vec::new(), buf: Vec::new(), d: iso::Decl::default(), mic: None, book: (0, 0), ascolto: None };
        // Chiavi e conversazioni salvate; senza, un seme nuovo del kernel (se c'è) accende Trama.
        if !crate::messaggi_dati::text().is_empty() {
            m.c.load(crate::messaggi_dati::text());
            m.load_thumbs(crate::messaggi_dati::text());
        } else if let Some(r) = crate::messaggi_dati::random() {
            m.c.vault = Some(haiku_messaggi::cifra::Cassaforte::new(r));
            m.changed = true;
        }
        m.sync();
        m
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    pub fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    pub fn send(&mut self, k: u32) -> bool {
        let used = self.c.key(k).is_some();
        if used {
            self.changed = true;
            self.pump();
            self.sync();
        }
        used
    }

    /// Tiene una miniatura dell'allegato (se è un'immagine) per disegnarla nella bolla.
    pub fn thumb(&mut self, name: &str, data: &[u8]) {
        let Ok(img) = prisma::image::decode(data) else { return };
        let mut b = crate::paint::Bitmap { w: img.w as i32, h: img.h as i32, px: img.px.into() };
        let k = 340 * 1000 / b.w.max(b.h).max(1);
        if k < 1000 {
            b = b.downscale((b.w * k / 1000).max(1), (b.h * k / 1000).max(1));
        }
        // Ritaglio centrale 4:3, come lo spazio nella bolla.
        let (cw, ch) = if b.w * 3 > b.h * 4 { (b.h * 4 / 3, b.h) } else { (b.w, b.w * 3 / 4) };
        let (ox, oy) = ((b.w - cw) / 2, (b.h - ch) / 2);
        let mut px = Vec::with_capacity((cw * ch) as usize);
        for y in 0..ch {
            let row = ((oy + y) * b.w + ox) as usize;
            px.extend_from_slice(&b.px[row..row + cw as usize]);
        }
        b = crate::paint::Bitmap { w: cw, h: ch, px: px.into() };
        let key = haiku_messaggi::att_key(name, data.len());
        self.thumbs.retain(|t| t.0 != key);
        if self.thumbs.len() >= 24 {
            self.thumbs.remove(0);
        }
        self.thumbs.push((key, b));
        self.c.have = self.thumbs.iter().map(|t| t.0).collect();
    }

    /// Le miniature più recenti, piccole, in righe `T\tchiave\tJPEG in esadecimale` dopo il resto.
    pub fn save_thumbs(&self) -> String {
        let mut o = String::new();
        for (k, b) in self.thumbs.iter().rev().take(12) {
            let (w, h) = (170.min(b.w), 170.min(b.w) * b.h / b.w.max(1));
            let b = b.downscale(w.max(1), h.max(1));
            let img = prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.into_vec() };
            if let Ok(j) = prisma::image::jpeg::encode(&img, 70) {
                o += &alloc::format!("T\t{k}\t{}\n", haiku_messaggi::cifra::hex(&j));
            }
        }
        o
    }

    pub fn load_thumbs(&mut self, text: &str) {
        for l in text.lines().filter(|l| l.starts_with("T\t")) {
            let mut f = l.split('\t').skip(1);
            let (Some(k), Some(h)) = (f.next().and_then(|k| k.parse::<u32>().ok()), f.next()) else { continue };
            let Some(j) = haiku_messaggi::cifra::unhex(h) else { continue };
            if let Ok(img) = prisma::image::decode(&j) {
                self.thumbs.insert(0, (k, crate::paint::Bitmap { w: img.w as i32, h: img.h as i32, px: img.px.into() }));
            }
        }
        self.c.have = self.thumbs.iter().map(|t| t.0).collect();
    }

    /// Dal cuore al telefono: gli SMS da spedire (i Trama aspettano il collegamento).
    fn pump(&mut self) {
        for (chan, to, text) in core::mem::take(&mut self.c.out) {
            match chan {
                Chan::Sms => _ = self.phone.send_sms(&to, &text),
                Chan::Trama => match (crate::messaggi_dati::mailbox_of(&to), haiku_messaggi::cifra::unhex(&text)) {
                    (Some(mb), Some(blob)) => {
                        let direct = self.c.chats.iter().any(|c| c.peer == to && !c.endpoint.is_empty());
                        if direct {
                            // Indirizzo noto: aspetta la finestra e va dal tunnel diretto.
                            self.pending.push((to.clone(), text.clone(), self.now_s));
                        } else {
                            crate::messaggi_dati::send(mb, blob);
                        }
                    }
                    _ => {}
                },
            }
        }
    }
}

impl Messages {
    /// Il ponte col Telefono (`voce_dati`): ordini del cuore e sue risposte.
    fn calls(&mut self, cx: &mut Ctx, now_s: u64) -> bool {
        use crate::voce_dati::{self as tel, Stato};
        use haiku_messaggi::chiamata::Voce;
        if self.c.call.is_some() {
            match tel::stato() {
                Stato::Pronto(ip, port) => self.c.call_ready((ip, port), now_s),
                Stato::Chiusa => self.c.call_closed(),
                Stato::Niente => {}
            }
        }
        self.c.call_tick(now_s);
        let orders = core::mem::take(&mut self.c.voce);
        let changed = !orders.is_empty();
        for o in orders {
            match o {
                Voce::Prepara(n) => tel::prepara(&n),
                Voce::Squilla(n) => tel::squilla(&n),
                Voce::Avvia(k, r) => {
                    tel::avvia(k, r);
                    continue;
                }
                Voce::Chiudi => {
                    tel::chiudi();
                    continue;
                }
            }
            cx.reqs.push(Req::Launch(AppKind::Phone));
        }
        // Invito e risposta vanno subito al relay: aspettare la finestra vorrebbe dire perdere la chiamata.
        for (to, hex) in core::mem::take(&mut self.c.ring) {
            if let (Some(mb), Some(blob)) = (crate::messaggi_dati::mailbox_of(&to), haiku_messaggi::cifra::unhex(&hex)) {
                crate::messaggi_dati::send(mb, blob);
            }
        }
        changed
    }

    /// La copia di sicurezza in Documenti: `HMC1` | sale 16 | XChaCha20-Poly1305, chiave da
    /// Argon2id sulla frase (le stesse funzioni di accessi e Password).
    pub fn backup(&mut self, fs: &mut Fs, store: Option<crate::app::OfficeStore>, restore: bool, pass: &str, now_s: u64) -> Result<&'static str, &'static str> {
        use haiku_setup::password::{Hash, COST};
        let key = |salt: &[u8; 16]| Hash::new(pass.as_bytes(), salt, COST).digest;
        if restore {
            let file = fs.lookup(fs.docs, COPY_FILE).and_then(|id| match &fs.node(id).kind {
                crate::fs::Kind::Office(b) => Some(b.clone()),
                _ => None,
            });
            let file = file.ok_or("In Documenti non c'è Messaggi.copia")?;
            let (salt, sealed) = file.strip_prefix(COPY_MAGIC).and_then(|f| f.split_first_chunk::<16>()).ok_or("Non è una copia di Messaggi")?;
            let text = haiku_password::vault::open_bytes(&key(salt), COPY_MAGIC, sealed).map_err(|_| "Frase sbagliata o copia rovinata")?;
            self.c.restore(core::str::from_utf8(&text).map_err(|_| "Copia rovinata")?, now_s);
            self.load_thumbs(&self.c.save());
            return Ok("Copia rimessa");
        }
        let text = self.c.copy_text();
        let v = self.c.vault.as_mut().ok_or("Trama non è accesa")?;
        let salt: [u8; 16] = v.fresh_key()[..16].try_into().unwrap_or_default();
        let mut random = |out: &mut [u8]| out.chunks_mut(32).for_each(|c| c.copy_from_slice(&v.fresh_key()[..c.len()]));
        let mut file = [COPY_MAGIC.as_slice(), &salt].concat();
        file.extend(haiku_password::vault::seal_bytes(&key(&salt), COPY_MAGIC, text.as_bytes(), &mut random));
        let kept = store.is_some_and(|s| s(COPY_FILE, &file, true));
        fs.documento(COPY_FILE.into(), file);
        Ok(if kept { "Copia in Documenti: Messaggi.copia. Senza la frase non si apre" } else { "Copia fatta, ma resta solo fino al riavvio" })
    }

    /// Tunnel diretti: alla finestra comune si apre il tunnel e partono le buste in attesa; i
    /// datagrammi arrivati si aprono. Se la finestra non viene, le buste vanno al relay.
    /// Buste in attesa della finestra (per le prove).
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    pub fn net(&mut self, now_s: u64) {
        self.now_s = now_s;
        let now_ms = now_s * 1000;
        let relay = crate::messaggi_dati::relay();
        if let Some((rip, rport)) = relay {
            for (mb, blob) in crate::messaggi_dati::take_outbox() {
                for d in self.relay.put(mb, &blob) {
                    self.to_relay((rip, rport), d);
                }
            }
            if let Some(g) = self.c.vault.as_ref().and_then(|v| self.relay.poll(v, now_s, if self.c.call.is_some() { 3 } else { 10 })) {
                self.to_relay((rip, rport), g);
            }
            // Gruppi grandi: una busta per la cassetta di gruppo, e si leggono tutte (senza svuotarle).
            for (mb, blob) in core::mem::take(&mut self.c.gout) {
                for d in self.relay.put_group(mb, &blob) {
                    self.to_relay((rip, rport), d);
                }
            }
            let boxes = self.c.group_boxes();
            for q in self.relay.poll_groups(&boxes, now_s, 30) {
                self.to_relay((rip, rport), q);
            }
        }
        for (ip, port, dg) in crate::messaggi_dati::take_net_in() {
            // Risposta del relay tornata dai nodi Fantasma: 'r' + segnaposto + datagramma del relay.
            let dg = match haiku_messaggi::trama::fantasma::parse_reply(&dg) {
                Some((t, inner)) if self.tokens.contains(&t) => inner.to_vec(),
                _ => dg,
            };
            if relay == Some((ip, port)) || (relay.is_some() && dg.first().is_some_and(|b| b"BEbe".contains(b)) && crate::messaggi_dati::nodes().iter().any(|n| n.1 == (ip, port))) {
                if let Some(b) = self.relay.recv(&dg) {
                    crate::messaggi_dati::push_inbox(b);
                }
                match self.relay.recv_group(&dg) {
                    Some(haiku_messaggi::relayc::GroupEvent::Blob(b)) => crate::messaggi_dati::push_inbox(b),
                    Some(haiku_messaggi::relayc::GroupEvent::End(mb, next)) => self.c.group_read_to(&mb, next),
                    None => {}
                }
                continue;
            }
            if let Some((peer, sends)) = self.c.link_in_from(now_ms, &dg) {
                self.c.seen_at(&peer, &crate::messaggi_dati::endpoint_text(ip, port), 0);
                self.changed = true;
                for s in sends {
                    crate::messaggi_dati::net_send(ip, port, s);
                }
            }
        }
        let peers: Vec<(String, ([u8; 4], u16), u32)> = self.c.chats.iter().filter(|c| c.chan == Chan::Trama).filter_map(|c| Some((c.peer.clone(), crate::messaggi_dati::parse_endpoint(&c.endpoint)?, self.c.window_of(c)))).collect();
        for (peer, (ip, port), min) in peers {
            let Some(w) = self.c.next_window(&peer, now_s) else { continue };
            if w <= now_s {
                if self.opened.iter().find(|o| o.0 == peer).is_none_or(|o| o.1 != w) {
                    self.opened.retain(|o| o.0 != peer);
                    self.opened.push((peer.clone(), w));
                    if let Some(h) = self.c.link_hello(&peer, now_s) {
                        crate::messaggi_dati::net_send(ip, port, h);
                    }
                }
                for (_, hex, _) in self.pending.iter().filter(|p| p.0 == peer) {
                    for d in self.c.link_send(&peer, now_ms, hex) {
                        crate::messaggi_dati::net_send(ip, port, d);
                    }
                }
                self.pending.retain(|p| p.0 != peer);
            } else {
                // La finestra non è arrivata in tempo: meglio il relay che aspettare per sempre.
                let late = u64::from(min) * 120 + 60;
                let Some(mb) = crate::messaggi_dati::mailbox_of(&peer) else { continue };
                for (_, hex, _) in self.pending.iter().filter(|p| p.0 == peer && now_s.saturating_sub(p.2) > late) {
                    if let Some(blob) = haiku_messaggi::cifra::unhex(hex) {
                        crate::messaggi_dati::send(mb, blob);
                    }
                }
                self.pending.retain(|p| p.0 != peer || now_s.saturating_sub(p.2) <= late);
            }
        }
    }
}

impl Messages {
    fn to_clip(&mut self, cx: &mut Ctx) {
        if let Some(t) = self.c.copy.take() {
            *cx.clip = t;
        }
    }
}

impl App for Messages {
    fn go(&mut self, to: &str) {
        self.c.go(to);
        self.sync();
    }
    fn kind(&self) -> AppKind {
        AppKind::Messages
    }
    fn title(&self, _fs: &Fs) -> String {
        "Messaggi".into()
    }
    fn size(&self) -> (i32, i32) {
        (900, 580)
    }
    fn typing(&self) -> bool {
        self.c.sel.is_some() || self.c.finding
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        for (k, [x, y, w, h]) in &self.c.slots {
            if let Some((_, b)) = self.thumbs.iter().find(|t| t.0 == *k) {
                p.image(b, Rect::new(r.x + x, r.y + y, *w, *h), 6);
            }
        }
        self.sync();
    }
    /// Orologio e SMS arrivati dal modem.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if !self.pronto {
            (self.pronto, self.c.m.w) = (true, if cx.forma == crate::config::Forma::Tastierino { 240 } else { cx.screen.0.min(1040) });
            self.sent.1 = 0; // Se si è già disegnata, la misura vera torna al prossimo disegno.
        }
        // `cx.now_min` conta dal 2026 ed è l'ora di casa; il cuore conta dal 2000, la rete in UTC.
        let now = cx.now_min + DAL_2000_AL_2026_MIN;
        let now_s = match crate::messaggi_dati::now() {
            0 => now as u64 * 60 + cx.time.sec as u64,
            utc => utc,
        };
        let mut changed = self.c.tick(now);
        self.c.now_s = now_s;
        changed |= self.calls(cx, now_s);
        if let Some((restore, pass)) = self.c.backup.take() {
            self.c.note = match self.backup(cx.fs, cx.office_store, restore, &pass, now_s) {
                Ok(n) => n,
                Err(e) => e,
            }
            .into();
            changed = true;
        }
        // «admin» è il nome di fabbrica, non dice chi sono.
        if self.c.account.is_empty() && cx.user.0 != "admin" {
            self.c.account = cx.user.0.into();
        }
        // I nomi della rubrica di sistema, quando cambia (o arrivano conversazioni nuove).
        let seen = (crate::rubrica_dati::file().len(), self.c.chats.len());
        if seen != self.book {
            self.book = seen;
            let mut book = haiku_phonecore::contacts::Book::new();
            book.read_vcard(&crate::rubrica_dati::file());
            let digits = |s: &str| {
                let d: alloc::string::String = s.chars().filter(char::is_ascii_digit).collect();
                d[d.len().saturating_sub(9)..].into()
            };
            changed |= self.c.from_book(|n| {
                let want: alloc::string::String = digits(n);
                book.all().iter().find(|c| !want.is_empty() && c.phones.iter().any(|p| digits(p) == want)).map(|c| c.name.clone())
            });
        }
        crate::messaggi_dati::publish_sync(self.c.sync_min);
        if crate::messaggi_dati::take_ghost_req() {
            self.c.ghost = !self.c.ghost;
            changed = true;
        }
        crate::messaggi_dati::publish_state(self.c.ghost, 1 + self.c.alts.len() as u32);
        // Password: un dispositivo appena collegato le riceve tutte, poi ogni cambio; quelle arrivate si fondono.
        if core::mem::take(&mut self.c.vault_want) {
            crate::password_dati::want_sync();
        }
        if let Some(mut b) = crate::password_dati::take_sync() {
            changed |= self.c.sync_vault(&b);
            b.fill(0);
            core::hint::black_box(&b);
        }
        for b in core::mem::take(&mut self.c.vault_in) {
            crate::password_dati::merge_in(&b);
        }
        // Cassetti condivisi di Password: la voce scelta entra nel cassetto della conversazione Trama aperta;
        // dopo ogni salvataggio i cassetti ripartono verso i membri; quelli arrivati si fondono.
        if let Some(id) = crate::password_dati::take_group_req() {
            match self.c.sel.and_then(|id| self.c.chats.iter().find(|c| c.id == id)).filter(|c| c.chan == Chan::Trama) {
                Some(c) => {
                    let with = if c.members.is_empty() { alloc::vec![c.peer.clone()] } else { c.members.clone() };
                    let name = c.name.clone();
                    crate::password_dati::share_with(id, &with, &name, super::passwords::unix(cx.time) * 1000);
                    self.c.note = alloc::format!("Password condivisa con {name}: resta aggiornata per tutti");
                    changed = true;
                }
                None => {
                    crate::password_dati::want_group(id);
                    let ask = "Scegli la conversazione Trama con cui condividere la password";
                    changed |= self.c.note != ask;
                    self.c.note = ask.into();
                }
            }
        }
        let me = self.c.vault.as_ref().map(|v| v.address()).unwrap_or_default();
        if !me.is_empty() {
            for (to, b) in crate::password_dati::take_shared(&me) {
                self.c.send_shared(&to, &b);
            }
        }
        for (from, b) in core::mem::take(&mut self.c.shared_in) {
            if crate::password_dati::merge_shared(&from, &me, &b) {
                self.c.note = "Un cassetto condiviso di Password è stato aggiornato".into();
                changed = true;
            }
        }
        if let Some(m) = crate::messaggi_dati::take_sync_req() {
            self.c.sync_min = haiku_messaggi::finestre_clamp(m);
            crate::messaggi_dati::publish_sync(self.c.sync_min);
            changed = true;
        }
        self.net(now_s);
        if let Some(v) = &self.c.vault {
            crate::messaggi_dati::set_mailbox(v.mailbox());
        }
        for blob in crate::messaggi_dati::take_inbox() {
            changed |= self.c.receive_wire(&haiku_messaggi::cifra::hex(&blob));
        }
        // Allegati arrivati interi: le foto vanno in Immagini (e quindi in Foto, con l'EXIF), il resto in Documenti.
        for (name, data) in core::mem::take(&mut self.c.inbox) {
            if haiku_messaggi::is_voice(&name) {
                save_voice(cx.fs, cx.office_store, &name, data);
                changed = true;
                continue;
            }
            // Una voce di Password mandata da un contatto: entra come voce nuova (mai sopra le mie).
            if name.ends_with(".hpw") {
                let n = crate::password_dati::receive_shared(&data);
                self.c.note = if n > 0 { "Ti hanno mandato una password: è in Password".into() } else { "Password ricevuta che non so aprire".into() };
                changed = true;
                continue;
            }
            changed = true;
            self.thumb(&name, &data);
            let dir = cx.fs.pictures;
            if crate::importa::import_photo(cx.fs, dir, &name, &data, cx.now_min).is_ok() {
                continue;
            }
            self.c.note = save_file(cx.fs, cx.office_store, &name, data);
        }
        // «Manda a…» da un'altra app: parte nella conversazione aperta (se non c'è, aspetta che l'utente la apra).
        if crate::messaggi_dati::has_share() {
            if let Some(id) = crate::messaggi_dati::take_share_to().filter(|&id| self.c.chats.iter().any(|c| c.id == id)) {
                (self.c.sel, self.c.page) = (Some(id), true);
                changed = true;
            }
            let trama = self.c.sel.and_then(|id| self.c.chats.iter().find(|c| c.id == id)).is_some_and(|c| c.chan == Chan::Trama);
            if !trama {
                self.c.note = "Scegli la conversazione Trama a cui mandarla: l'allegato parte lì".into();
                changed = true;
            } else if let Some((name, data)) = crate::messaggi_dati::take_share() {
                if self.c.attach(&name, &data) {
                    self.thumb(&name, &data);
                }
                changed = true;
            }
        }
        changed |= self.voice(cx);
        self.play(cx.fs);
        self.phone.poll();
        let news: Vec<_> = self.phone.sms.iter().skip(self.seen).filter(|s| s.incoming).map(|s| (s.peer.clone(), s.text.clone())).collect();
        self.seen = self.phone.sms.len();
        changed |= !news.is_empty();
        self.changed |= changed;
        for (peer, text) in news {
            self.c.receive(Chan::Sms, &peer, &peer, &text);
        }
        for (title, body) in core::mem::take(&mut self.c.news) {
            cx.reqs.push(Req::Notify { app: AppKind::Messages, title, body });
        }
        self.pump();
        if self.changed && self.c.compose.is_empty() {
            self.changed = false;
            let t = self.c.save() + &self.save_thumbs();
            crate::messaggi_dati::put(t);
        }
        if changed {
            self.sync();
        }
        changed
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn pagina(&self) -> Option<String> {
        self.d.pagina.clone()
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | x << 12 | y);
        if core::mem::take(&mut self.c.foto) {
            cx.reqs.push(Req::Launch(AppKind::Photos));
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    /// Ctrl+lettera (Ctrl+N nuovo, Ctrl+F cerca, Ctrl+D preferito, Ctrl+Z) prima del sistema;
    /// Ctrl+W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // Incolla: il testo entra dove si sta scrivendo (messaggio o Cerca).
        if m.ctrl && k == Key::Char('v') {
            let text = cx.clip.clone();
            for c in text.chars().take(1000) {
                // Un a capo incollato non deve far partire il messaggio.
                self.send(if c.is_control() { ' ' } else { c } as u32);
            }
            return true;
        }
        let f = self.d.fuoco();
        let r = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        self.d.segui(f, cx.reqs);
        self.to_clip(cx);
        r
    }
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.sent.3.casella(&self.d)
    }
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        self.sent.3.titolo(&self.d)
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        self.key(cx, k, m);
    }
    fn cerca_su(&mut self, su: bool) {
        self.send(K_SYS | SYS_CERCA | su as u32);
    }
    fn scelti(&self) -> Option<Scelti> {
        self.d.scelti(self.at)
    }
    fn fatto(&self) -> Option<Fatto> {
        self.d.fatto.clone()
    }
    fn righe(&mut self) -> Option<&mut crate::anteprima::Righe> {
        Some(&mut self.sent.3.righe)
    }
    fn di_lato(&mut self, _cx: &mut Ctx, x: i32, y: i32, destra: bool) {
        self.send(iso::di_lato((x - self.at.0, y - self.at.1), destra));
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            let f = self.d.fuoco();
            self.send(K_MENU | id as u32);
            self.d.segui(f, cx.reqs);
            self.to_clip(cx);
        }
    }
}

impl Messages {
    /// Registra il vocale in corso e, quando si invia, lo spedisce. Vero se c'è da ridisegnare.
    fn voice(&mut self, cx: &mut Ctx) -> bool {
        let Some(shown) = self.c.voice else { return self.mic.take().is_some() };
        if self.mic.is_none() {
            let Some(mic) = crate::suono::apri(Cosa::Ascolta(VOICE_HZ)) else {
                (self.c.voice, self.c.note) = (None, "Nessun microfono".into());
                return true;
            };
            self.mic = Some((mic, Vec::new()));
        }
        let Some((mic, heard)) = &mut self.mic else { return false };
        mic.raccogli(heard);
        let secs = (heard.len() as u32 / 2 / VOICE_HZ).min(VOICE_MAX);
        if !self.c.voice_done && secs < VOICE_MAX {
            self.c.voice = Some(secs);
            return secs != shown;
        }
        let wav = voice_wav(heard);
        (self.mic, self.c.voice, self.c.voice_done) = (None, None, false);
        // Meno di mezzo secondo è un tocco per sbaglio.
        let name = alloc::format!("Vocale-{}-{}.wav", cx.now_min, cx.time.sec);
        if wav.len() > 44 + VOICE_HZ as usize / 2 && self.c.attach(&name, &wav) {
            save_voice(cx.fs, cx.office_store, &name, wav);
        }
        true
    }

    /// Fa sentire il vocale toccato; toccarlo di nuovo lo ferma.
    fn play(&mut self, fs: &Fs) {
        if let Some(k) = self.c.play.take() {
            let same = self.ascolto.take().is_some_and(|a| a.0 == k);
            let file = find_voice(fs, k).and_then(|b| Stream::open(b).ok());
            match file {
                _ if same => {}
                Some(s) => self.ascolto = Some((k, s, Nastro::default(), 0)),
                None => self.c.note = "Il vocale non c'è più".into(),
            }
        }
        let Some((_, file, tape, at)) = &mut self.ascolto else { return };
        tape.a(*at);
        match tape.passo(Some(file), *at, true, 0, |s| s.and_then(crate::suono::voce_di)) {
            Stato::Qui(ms) => *at = ms,
            end => {
                if end == Stato::Muto {
                    self.c.note = "Nessuna uscita audio".into();
                }
                self.ascolto = None;
            }
        }
    }
}

const COPY_FILE: &str = "Messaggi.copia";
const COPY_MAGIC: &[u8; 4] = b"HMC1";
const VOICE_HZ: u32 = 8000;
/// Un minuto sta nei 512 KB di un allegato.
const VOICE_MAX: u32 = 60;
const VOICE_DIR: &str = "Vocali";

/// Ciò che è entrato (stereo, Q31) come WAV mono μ-law a 8 kHz.
pub fn voice_wav(stereo: &[i32]) -> Vec<u8> {
    let n = (stereo.len() / 2).min((VOICE_HZ * VOICE_MAX) as usize);
    let mut w = Vec::with_capacity(44 + n);
    let fmt: [u16; 8] = [7, 1, VOICE_HZ as u16, 0, VOICE_HZ as u16, 0, 1, 8];
    w.extend_from_slice(b"RIFF");
    w.extend((36 + n as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt \x10\0\0\0");
    w.extend(fmt.iter().flat_map(|x| x.to_le_bytes()));
    w.extend_from_slice(b"data");
    w.extend((n as u32).to_le_bytes());
    w.extend(stereo.chunks_exact(2).take(n).map(|p| {
        let s = ((p[0] >> 1) + (p[1] >> 1)) >> 16;
        let (sign, m) = (if s < 0 { 0x80 } else { 0 }, s.unsigned_abs().min(32635) + 132);
        let e = 24 - m.leading_zeros();
        !(sign | (e << 4) | ((m >> (e + 3)) & 15)) as u8
    }));
    w
}

/// I byte del vocale con quella chiave.
pub fn find_voice(fs: &Fs, k: u32) -> Option<Vec<u8>> {
    let dir = fs.lookup(fs.docs, VOICE_DIR)?;
    fs.children(dir).into_iter().find_map(|id| match &fs.node(id).kind {
        // Il file system riconosce un WAV come brano.
        crate::fs::Kind::Audio { dati, .. } if haiku_messaggi::att_key(&fs.node(id).name, dati.len()) == k => Some(dati.to_vec()),
        _ => None,
    })
}

/// Un vocale mio o ricevuto sta in Documenti/Vocali.
pub fn save_voice(fs: &mut Fs, store: Option<OfficeStore>, name: &str, data: Vec<u8>) {
    let path = alloc::format!("{VOICE_DIR}/{name}");
    if let Some(save) = store {
        save(&path, &data, false);
    }
    fs.documento(path, data);
}

/// Un file ricevuto che non è una foto va in Documenti e sul disco. Il nome viene da fuori: solo l'ultimo pezzo, mai
/// nascosto. Torna la nota per chi l'ha ricevuto.
pub fn save_file(fs: &mut Fs, store: Option<OfficeStore>, name: &str, data: Vec<u8>) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("").trim_start_matches('.');
    let n = fs.free_name(fs.docs, if base.is_empty() { "allegato" } else { base });
    let note = if store.is_some_and(|save| !save(&n, &data, false)) {
        alloc::format!("«{n}» non salvato sul disco: è in Documenti solo fino al riavvio")
    } else {
        alloc::format!("«{n}» è in Documenti")
    };
    fs.documento(n, data);
    note
}
