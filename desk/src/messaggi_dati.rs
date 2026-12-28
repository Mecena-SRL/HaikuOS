//! Dati di Messaggi (`/Library/Messages`): chiavi di Trama, sessioni, conversazioni. Il kernel li
//! legge all'avvio (`load`), dà un seme casuale se non c'è (`set_random`) e li scrive quando
//! cambiano (`take_change`), come impostazioni e permessi. Contengono segreti: finché la
//! cassaforte non è un processo isolato, la protezione è quella del disco dell'utente.
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;

struct Store {
    text: String,
    random: Option<[u8; 32]>,
    dirty: bool,
    /// Buste da portare al relay (cassetta di destinazione, busta) e buste ritirate da aprire.
    out: Vec<([u8; 32], Vec<u8>)>,
    inbox: Vec<Vec<u8>>,
    /// La mia cassetta, da ritirare dal relay.
    mailbox: Option<[u8; 32]>,
    /// Datagrammi UDP del tunnel diretto: da mandare e arrivati, con l'indirizzo dell'altro.
    net_out: Vec<Dgram>,
    net_in: Vec<Dgram>,
    /// File che un'altra app vuole mandare (nome, byte): Messaggi lo prende e lo spedisce nella chat aperta.
    share: Option<(String, Vec<u8>)>,
    share_to: Option<u32>,
    /// Indirizzo del relay (a.b.c.d:porta), se c'è.
    relay: Option<([u8; 4], u16)>,
    /// Intervallo delle finestre: quello in uso (Messaggi lo pubblica) e quello chiesto dalle Impostazioni.
    sync: u32,
    sync_req: Option<u32>,
    ghost: bool,
    ghost_req: bool,
    devices: u32,
    /// Nodi Fantasma: chiave di accordo e indirizzo.
    nodes: Vec<([u8; 32], ([u8; 4], u16))>,
    /// Ora UTC (secondi dal 1/1/2000), dall'orologio della macchina.
    now: u64,
}

/// (indirizzo IPv4, porta, dati)
pub type Dgram = ([u8; 4], u16, Vec<u8>);

static mut STORE: Store = Store { text: String::new(), random: None, dirty: false, out: Vec::new(), inbox: Vec::new(), mailbox: None, net_out: Vec::new(), net_in: Vec::new(), share: None, share_to: None, relay: None, sync: 0, sync_req: None, ghost: false, ghost_req: false, devices: 1, nodes: Vec::new(), now: 0 };

fn store() -> &'static mut Store {
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

/// Il kernel dice l'ora UTC: relay e finestre la vogliono uguale su tutti, qualunque sia il fuso.
pub fn set_now(s: u64) {
    store().now = s;
}

pub fn now() -> u64 {
    store().now
}

/// Testo di `/Library/Messages`.
pub fn load(text: &str) {
    store().text = text.into();
}

/// Seme casuale del kernel, usato solo se non ci sono ancora chiavi salvate.
pub fn set_random(seed: [u8; 32]) {
    store().random = Some(seed);
}

pub fn text() -> &'static str {
    &store().text
}

pub fn random() -> Option<[u8; 32]> {
    store().random
}

/// Un'app ha cambiato i dati: da salvare.
pub fn put(text: String) {
    let s = store();
    if s.text != text {
        s.text = text;
        s.dirty = true;
    }
}

pub fn take_change() -> Option<String> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.text.clone())
}

/// Messaggi mette una busta in uscita; la rete (kernel) la porta al relay con `take_outbox`.
pub fn send(to: [u8; 32], blob: Vec<u8>) {
    store().out.push((to, blob));
}

pub fn take_outbox() -> Vec<([u8; 32], Vec<u8>)> {
    core::mem::take(&mut store().out)
}

/// La rete dà le buste ritirate dalla mia cassetta.
pub fn push_inbox(blob: Vec<u8>) {
    store().inbox.push(blob);
}

pub fn take_inbox() -> Vec<Vec<u8>> {
    core::mem::take(&mut store().inbox)
}

/// Messaggi dichiara la cassetta da ritirare (cambia solo se cambia l'identità).
pub fn set_mailbox(m: [u8; 32]) {
    store().mailbox = Some(m);
}

pub fn mailbox() -> Option<[u8; 32]> {
    store().mailbox
}

/// Cassetta (32 byte) di un indirizzo scritto in esadecimale.
pub fn mailbox_of(addr: &str) -> Option<[u8; 32]> {
    haiku_messaggi::cifra::unhex(addr)?.try_into().ok()
}

/// Datagrammi del tunnel diretto: Messaggi li mette in uscita, il kernel li porta (UDP) e dà quelli arrivati.
pub fn net_send(ip: [u8; 4], port: u16, d: Vec<u8>) {
    store().net_out.push((ip, port, d));
}

pub fn take_net_out() -> Vec<Dgram> {
    core::mem::take(&mut store().net_out)
}

pub fn net_recv(ip: [u8; 4], port: u16, d: Vec<u8>) {
    let s = store();
    // Un ritiro sono fino a 8 buste di 9 pezzi: con 64 posti una foto non si ricomponeva mai.
    if s.net_in.len() < 512 {
        s.net_in.push((ip, port, d));
    }
}

pub fn take_net_in() -> Vec<Dgram> {
    core::mem::take(&mut store().net_in)
}

/// «a.b.c.d:porta» → indirizzo e porta.
pub fn parse_endpoint(s: &str) -> Option<([u8; 4], u16)> {
    let (ip, port) = s.rsplit_once(':')?;
    let mut o = [0u8; 4];
    let mut it = ip.split('.');
    for b in &mut o {
        *b = it.next()?.parse().ok()?;
    }
    it.next().is_none().then_some((o, port.parse().ok()?))
}

pub fn endpoint_text(ip: [u8; 4], port: u16) -> String {
    alloc::format!("{}.{}.{}.{}:{}", ip[0], ip[1], ip[2], ip[3], port)
}

/// Un'app chiede di mandare un file con Messaggi (ne tiene uno solo).
pub fn share(name: String, data: Vec<u8>) {
    store().share = Some((name, data));
}

pub fn take_share() -> Option<(String, Vec<u8>)> {
    store().share.take()
}

/// Le persone a cui si può mandare un file (conversazioni Trama): numero e nome, le prime `n`.
pub fn persone(n: usize) -> Vec<(u32, String)> {
    persone_di(&store().text).take(n).collect()
}

fn persone_di(testo: &str) -> impl Iterator<Item = (u32, String)> + '_ {
    // La riga di `messaggicore`: C, numero, canale (0 = Trama), appunta, cartella, timer, verificato, non letti, nome…
    testo.lines().filter_map(|l| {
        let mut f = l.split('\t');
        let (Some("C"), id, Some("0")) = (f.next(), f.next()?, f.next()) else { return None };
        Some((id.parse().ok()?, f.nth(5)?.into()))
    })
}

/// La conversazione scelta in «Manda a…», che Messaggi apre.
pub fn share_to(id: u32) {
    store().share_to = Some(id);
}

pub fn take_share_to() -> Option<u32> {
    store().share_to.take()
}

pub fn has_share() -> bool {
    store().share.is_some()
}

/// Relay da usare (il kernel lo legge dalla configurazione).
pub fn set_relay(ip: [u8; 4], port: u16) {
    store().relay = Some((ip, port));
}

pub fn relay() -> Option<([u8; 4], u16)> {
    store().relay
}

/// Intervallo delle finestre in uso (minuti; 0 se Messaggi non è ancora partito).
pub fn sync() -> u32 {
    store().sync
}

pub fn publish_sync(m: u32) {
    store().sync = m;
}

/// Le Impostazioni chiedono un altro intervallo; Messaggi lo prende al giro dopo.
pub fn request_sync(m: u32) {
    store().sync_req = Some(m);
}

pub fn take_sync_req() -> Option<u32> {
    store().sync_req.take()
}

/// Stato di Messaggi per le Impostazioni: Fantasma acceso e dispositivi collegati (questo compreso).
pub fn publish_state(ghost: bool, devices: u32) {
    let s = store();
    (s.ghost, s.devices) = (ghost, devices);
}

pub fn ghost() -> bool {
    store().ghost
}

pub fn devices() -> u32 {
    store().devices
}

/// Le Impostazioni chiedono di accendere o spegnere Fantasma.
pub fn request_ghost() {
    store().ghost_req = true;
}

pub fn take_ghost_req() -> bool {
    core::mem::take(&mut store().ghost_req)
}

/// Nodi Fantasma da un testo: righe «chiave-esadecimale a.b.c.d:porta».
pub fn load_nodes(text: &str) {
    let n = text
        .lines()
        .filter_map(|l| {
            let (k, e) = l.split_once(' ')?;
            Some((haiku_messaggi::cifra::unhex(k)?.try_into().ok()?, parse_endpoint(e.trim())?))
        })
        .collect();
    store().nodes = n;
}

pub fn nodes() -> &'static [([u8; 32], ([u8; 4], u16))] {
    &store().nodes
}

#[cfg(test)]
mod test_persone {
    #[test]
    fn solo_le_conversazioni_trama() {
        let t = "S\t0\nC\t3\t0\t0\t0\t0\t0\t0\tAnna\tabc\nM\t0\t1\t1\tciao\nC\t4\t1\t0\t0\t0\t0\t0\tSms\t+39\n";
        assert_eq!(super::persone_di(t).collect::<Vec<_>>(), [(3, "Anna".into())]);
    }
}
