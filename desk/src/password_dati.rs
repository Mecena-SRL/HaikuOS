//! Cassaforte di Password (`/Library/Passwords`, formato `HPW1` di `haiku_password::vault`). Il
//! kernel dà la chiave (`set_key`, nata a caso al primo avvio e tenuta in `/Library/PasswordsKey`),
//! un seme (`set_random`) e il file (`load`); scrive quando cambia (`take_change`). Finché la
//! cassaforte non è un processo isolato con la chiave nella casa cifrata dell'utente, la protezione
//! vera è quella del disco (docs/password.md §7).
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::addr_of_mut;
use haiku_password::vault::{self, Field, Item, Kind};

struct Store {
    file: Vec<u8>,
    key: Option<[u8; 32]>,
    random: [u8; 32],
    dirty: bool,
    /// Sale a ogni salvataggio: chi tiene una copia delle voci (l'app aperta) sa che deve fondere.
    gen: u32,
    /// Da mandare ai miei altri dispositivi (Messaggi, su Trama).
    sync: bool,
    /// Casa aperta: il kernel dà chiave e file della cassaforte dell'utente (nella sua casa cifrata).
    home: Option<HomeFn>,
    user: String,
    migrated: bool,
    /// Cassetti condivisi: da rimandare ai membri dopo un salvataggio; voce da condividere (scelta in Password).
    shared: bool,
    group_req: Option<[u8; 16]>,
    /// Seme già usato: ogni `random()` ne dà uno nuovo.
    n: u64,
}

/// (chiave, file) della cassaforte nella casa di un utente; `None` se non si apre.
pub type HomeFn = fn(&str) -> Option<([u8; 32], Vec<u8>)>;

static mut STORE: Store = Store { file: Vec::new(), key: None, random: [0; 32], dirty: false, gen: 0, sync: false, home: None, user: String::new(), migrated: false, shared: false, group_req: None, n: 0 };

fn store() -> &'static mut Store {
    // SAFETY: la scrivania gira su un solo thread.
    unsafe { &mut *addr_of_mut!(STORE) }
}

pub fn load(file: &[u8]) {
    store().file = file.into();
}

pub fn set_key(k: [u8; 32]) {
    store().key = Some(k);
}

pub fn set_random(seed: [u8; 32]) {
    store().random = seed;
}

/// Un seme nuovo a ogni chiamata: lo stesso seme darebbe le stesse password generate, gli stessi id
/// e gli stessi nonce.
pub fn random() -> [u8; 32] {
    let s = store();
    s.n += 1;
    let mut d = haiku_password::Drbg::new(&s.random);
    d.mix(&s.n.to_le_bytes());
    let mut out = [0; 32];
    d.fill(&mut out);
    out
}

/// Senza chiave (anteprime, prove) le voci vivono solo con la finestra.
pub fn set_home(f: HomeFn) {
    store().home = Some(f);
}

/// L'utente è entrato e la sua casa è aperta: da qui la cassaforte è la sua. Al primo accesso dopo
/// l'avvio le voci della cassaforte del sistema (di prima degli utenti) passano nella sua.
pub fn open_home(user: &str) {
    let s = store();
    let Some((k, file)) = s.home.and_then(|f| f(user)) else { return };
    let old = if s.user.is_empty() { items().filter(|v| !v.is_empty()) } else { None };
    (s.key, s.file, s.user, s.gen) = (Some(k), file, user.into(), s.gen + 1);
    if let Some(o) = old {
        let mut v = items().unwrap_or_default();
        vault::merge(&mut v, o);
        save(&v, &mut rng());
        s.migrated = true;
    }
}

/// Di chi è la cassaforte aperta (vuoto = quella del sistema, senza utenti con password).
pub fn user() -> &'static str {
    &store().user
}

pub fn take_migrated() -> bool {
    core::mem::take(&mut store().migrated)
}

pub fn saved() -> bool {
    store().key.is_some()
}

/// Le voci salvate; `None` se il file non si apre con questa chiave.
pub fn items() -> Option<Vec<Item>> {
    let s = store();
    match (&s.key, s.file.is_empty()) {
        (_, true) | (None, _) => Some(Vec::new()),
        (Some(k), false) => vault::open(k, &s.file).ok(),
    }
}

/// Le voci cambiate: si sigillano e il kernel le scrive.
pub fn save(items: &[Item], rng: &mut dyn FnMut(&mut [u8])) {
    let s = store();
    // Un file che non si apre con questa chiave non si sovrascrive: sono le voci di qualcuno.
    if let Some(k) = s.key.filter(|k| s.file.is_empty() || vault::open(k, &s.file).is_ok()) {
        s.file = vault::seal(&k, items, rng);
        s.dirty = true;
        s.gen += 1;
        s.sync = true;
        s.shared = true;
    }
}

pub fn generation() -> u32 {
    store().gen
}

fn rng() -> impl FnMut(&mut [u8]) {
    let mut d = haiku_password::Drbg::new(&random());
    move |b| d.fill(b)
}

/// Password salvata di una rete Wi-Fi (le Impostazioni la usano senza chiederla di nuovo).
pub fn wifi_password(ssid: &str) -> Option<String> {
    items()?
        .into_iter()
        .find(|i| i.kind == Kind::Wifi && i.get(Field::Title) == Some(ssid.as_bytes()))
        .and_then(|i| i.get(Field::Secret).map(|v| String::from_utf8_lossy(v).into_owned()))
}

/// Collegata a una rete con questa password: la voce Wi-Fi nasce o si aggiorna in Password.
pub fn wifi_save(ssid: &str, pw: &str, now_ms: u64) {
    let Some(mut v) = items() else { return };
    if !saved() || ssid.is_empty() {
        return;
    }
    let mut r = rng();
    match v.iter_mut().find(|i| i.kind == Kind::Wifi && i.get(Field::Title) == Some(ssid.as_bytes())) {
        Some(i) if i.get(Field::Secret) == Some(pw.as_bytes()) => return,
        Some(i) => i.set(Field::Secret, pw.as_bytes(), now_ms),
        None => {
            let mut id = [0u8; 16];
            r(&mut id);
            v.push(Item { kind: Kind::Wifi, id, when: now_ms, fields: alloc::vec![(Field::Title, ssid.into()), (Field::Secret, pw.into())] });
        }
    }
    save(&v, &mut r);
}

/// Note con cui un account di posta (e poi calendario e contatti) sta nella cassaforte: voce «Accesso»
/// normale (si vede e si cambia in Password), i server nelle note.
const CONTO: &str = "account di rete";
/// La linea telefonica (SIP) sta a parte, così Posta non la scambia per una casella; ce n'è una sola.
pub const LINEA: &str = "linea telefonica";

/// Salva un account: `indirizzo\x1dpassword\x1dimap\x1dsmtp` (`haiku_account::Conto::salva`).
pub fn conto_save(dati: &str, now_ms: u64, tel: bool) -> bool {
    let f: Vec<&str> = dati.split('\x1d').collect();
    let (Some(mut v), [a, pw, imap, smtp]) = (items(), &f[..]) else { return false };
    if !a.contains('@') {
        return false;
    }
    let mut r = rng();
    let marca = if tel { LINEA } else { CONTO };
    if tel {
        v.retain(|i| !i.get(Field::Notes).is_some_and(|n| n.starts_with(LINEA.as_bytes())));
    }
    let note = alloc::format!("{marca}\n{imap}\n{smtp}");
    let campi = [(Field::Title, *a), (Field::User, *a), (Field::Secret, *pw), (Field::Notes, note.as_str())];
    match v.iter_mut().find(|i| i.kind == Kind::Login && i.get(Field::Title) == Some(a.as_bytes()) && i.get(Field::Notes).is_some_and(|n| n.starts_with(marca.as_bytes()))) {
        Some(i) => campi.iter().for_each(|&(k, x)| i.set(k, x.as_bytes(), now_ms)),
        None => {
            let mut id = [0u8; 16];
            r(&mut id);
            v.push(Item { kind: Kind::Login, id, when: now_ms, fields: campi.iter().map(|&(k, x)| (k, x.into())).collect() });
        }
    }
    save(&v, &mut r);
    true
}

/// Tutti gli account, nella forma di `conto_save`, separati da `\x1e`.
pub fn conti(tel: bool) -> String {
    let t = |i: &Item, f| i.get(f).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let v: Vec<String> = items()
        .unwrap_or_default()
        .iter()
        .filter(|i| i.kind == Kind::Login)
        .filter_map(|i| {
            let note = t(i, Field::Notes);
            let mut n = note.strip_prefix(if tel { LINEA } else { CONTO })?.lines().skip(1);
            Some(alloc::format!("{}\x1d{}\x1d{}\x1d{}", t(i, Field::User), t(i, Field::Secret), n.next()?, n.next()?))
        })
        .collect();
    v.join("\x1e")
}

/// Cosa offre il Browser su una pagina: le credenziali del sito, o l'avviso che il sito somiglia a
/// uno salvato senza esserlo (allora niente da copiare).
#[derive(Debug, PartialEq)]
pub enum Hint {
    Login { site: String, user: String, secret: String, totp: Option<String> },
    Fake { saved: String },
}

pub fn for_page(host: &str) -> Option<Hint> {
    use haiku_password::check::{lookalike, same_site};
    let v = items()?;
    let t = |i: &Item, f| i.get(f).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let site = |i: &Item| t(i, Field::Site);
    let logins = || v.iter().filter(|i| i.kind == Kind::Login && !site(i).is_empty());
    if let Some(i) = logins().find(|i| same_site(&site(i), host)) {
        let code = t(i, Field::Totp);
        return Some(Hint::Login { site: site(i), user: t(i, Field::User), secret: t(i, Field::Secret), totp: (!code.is_empty()).then_some(code) });
    }
    logins().find(|i| lookalike(&site(i), host)).map(|i| Hint::Fake { saved: site(i) })
}

/// Sincronizzazione (docs/password.md §7): le voci in chiaro per Messaggi, che le chiude in una busta
/// Trama solo per i miei dispositivi collegati; dall'altra parte `merge_in` le fonde (vince la più
/// recente, le lapidi tolgono). Un'eco al massimo: se la fusione non cambia nulla non si salva.
pub fn want_sync() {
    store().sync = true;
}

pub fn take_sync() -> Option<Vec<u8>> {
    let s = store();
    if !core::mem::take(&mut s.sync) || s.key.is_none() {
        return None;
    }
    items().map(|v| vault::encode(&v))
}

pub fn merge_in(b: &[u8]) -> bool {
    let (Some(mut v), Ok(t)) = (items(), vault::decode(b)) else { return false };
    let before = v.clone();
    vault::merge(&mut v, t);
    if v == before {
        return false;
    }
    let mut r = rng();
    save(&v, &mut r);
    true
}

/// Voci mandate da un contatto (Messaggi, allegato `.hpw`): entrano con un id nuovo, così non possono
/// mai sostituire una voce mia; senza cronologia né gruppo. Quante ne sono entrate.
pub fn receive_shared(b: &[u8]) -> usize {
    let (Some(mut v), Ok(t)) = (items(), vault::decode(b)) else { return 0 };
    let mut r = rng();
    let mut n = 0;
    for mut it in t.into_iter().filter(|i| i.kind != Kind::Gone) {
        r(&mut it.id);
        it.fields.retain(|f| !matches!(f.0, Field::Old | Field::Group));
        v.push(it);
        n += 1;
    }
    if n > 0 {
        save(&v, &mut r);
    }
    n
}

// Cassetti condivisi (docs/password.md §7): una voce `Kind::Group` per cassetto (nome, membri Trama
// senza di me); le voci del cassetto portano `Field::Group`. Dopo ogni salvataggio il cassetto
// riparte verso i membri (Messaggi, servizio `G`); chi riceve fonde come per i miei dispositivi.

pub fn want_group(id: [u8; 16]) {
    store().group_req = Some(id);
}

pub fn take_group_req() -> Option<[u8; 16]> {
    store().group_req.take()
}

fn members(g: &Item) -> Vec<String> {
    let t = g.get(Field::Notes).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    t.lines().filter(|l| !l.is_empty()).map(String::from).collect()
}

/// Mette la voce `id` nel cassetto con queste persone (lo crea, col nome della conversazione, se manca).
pub fn share_with(id: [u8; 16], with: &[String], name: &str, now: u64) -> bool {
    let Some(mut v) = items() else { return false };
    let mut want: Vec<String> = with.to_vec();
    want.sort();
    let mut r = rng();
    let gid = match v.iter().find(|g| g.kind == Kind::Group && members(g) == want) {
        Some(g) => g.id,
        None => {
            let mut gid = [0u8; 16];
            r(&mut gid);
            v.push(Item { kind: Kind::Group, id: gid, when: now, fields: alloc::vec![(Field::Title, name.into()), (Field::Notes, want.join("\n").into_bytes())] });
            gid
        }
    };
    let Some(it) = v.iter_mut().find(|i| i.id == id && i.kind != Kind::Gone) else { return false };
    it.fields.retain(|f| f.0 != Field::Group);
    it.fields.push((Field::Group, gid.to_vec()));
    it.when = now;
    save(&v, &mut r);
    true
}

/// Dopo un salvataggio: per ogni membro dei cassetti, il cassetto (io compreso tra i membri) e le sue voci.
pub fn take_shared(me: &str) -> Vec<(String, Vec<u8>)> {
    let s = store();
    if !core::mem::take(&mut s.shared) {
        return Vec::new();
    }
    let v = items().unwrap_or_default();
    let mut out = Vec::new();
    for g in v.iter().filter(|g| g.kind == Kind::Group) {
        let mut all = members(g);
        let mut head = g.clone();
        all.push(me.into());
        all.sort();
        head.fields.retain(|f| f.0 != Field::Notes);
        head.fields.push((Field::Notes, all.join("\n").into_bytes()));
        let mut pack = alloc::vec![head];
        pack.extend(v.iter().filter(|i| i.get(Field::Group) == Some(&g.id[..])).cloned());
        let b = vault::encode(&pack);
        out.extend(members(g).into_iter().map(|m| (m, b.clone())));
    }
    out
}

/// Un cassetto arrivato da `from`. Entra solo se `from` ne è membro (anche nella mia copia, se c'è già);
/// una voce del cassetto sostituisce solo una voce dello stesso cassetto, mai una mia privata.
pub fn merge_shared(from: &str, me: &str, b: &[u8]) -> bool {
    let (Some(mut v), Ok(t)) = (items(), vault::decode(b)) else { return false };
    let Some(mut g) = t.iter().find(|g| g.kind == Kind::Group).cloned() else { return false };
    let mut m = members(&g);
    if !m.iter().any(|x| x == from) || v.iter().any(|i| i.id == g.id && (i.kind != Kind::Group || !members(i).iter().any(|x| x == from))) {
        return false;
    }
    m.retain(|x| x != me);
    g.fields.retain(|f| f.0 != Field::Notes);
    g.fields.push((Field::Notes, m.join("\n").into_bytes()));
    let before = v.clone();
    let mut take = alloc::vec![g.clone()];
    for i in t.into_iter().filter(|i| i.kind != Kind::Group && i.get(Field::Group) == Some(&g.id[..])) {
        match v.iter().find(|x| x.id == i.id) {
            Some(x) if x.get(Field::Group) != Some(&g.id[..]) => {}
            _ => take.push(i),
        }
    }
    vault::merge(&mut v, take);
    if v == before {
        return false;
    }
    save(&v, &mut rng());
    true
}

/// Passkey per il Browser (`navigator.credentials`): accesso con la passkey del sito, creazione di una
/// nuova salvata qui. A casa aperta lo fa da solo, come il riempimento (decisione di Ivan, §6).
pub fn webauthn(a: &web::host::webauthn::Ask) -> Option<web::host::webauthn::Cred> {
    use haiku_password::passkey;
    let cd = passkey::client_data(a.create, a.challenge, a.origin);
    if a.create {
        let mut v = items()?;
        let mut r = rng();
        let it = passkey::create(a.rp_id, a.user, a.handle, 0, &mut r);
        let att = passkey::register(&it)?;
        let id = it.get(Field::CredId)?.to_vec();
        v.push(it);
        save(&v, &mut r);
        return Some(web::host::webauthn::Cred { id, client_data: cd, auth: att, sig: Vec::new(), handle: Vec::new() });
    }
    let v = items()?;
    let it = v.iter().filter(|i| i.kind == Kind::Passkey).find(|i| i.get(Field::Site) == Some(a.rp_id.as_bytes()))?;
    let s = passkey::sign(it, cd.as_bytes())?;
    Some(web::host::webauthn::Cred { id: s.cred, client_data: cd, auth: s.auth, sig: s.sig, handle: s.handle })
}

pub fn take_change() -> Option<Vec<u8>> {
    let s = store();
    core::mem::take(&mut s.dirty).then(|| s.file.clone())
}

#[cfg(test)]
mod tests {
    #[test]
    fn wifi_salvata_e_ritrovata() {
        super::set_key([9; 32]);
        super::set_random([1; 32]);
        assert_eq!(super::wifi_password("Casa"), None);
        let g = super::generation();
        super::wifi_save("Casa", "segreta-1", 5);
        super::wifi_save("Casa", "segreta-1", 6);
        assert_eq!(super::generation(), g + 1);
        super::wifi_save("Casa", "segreta-2", 7);
        assert_eq!(super::wifi_password("Casa").as_deref(), Some("segreta-2"));
        assert!(super::take_change().is_some_and(|f| f.starts_with(b"HPW1")));
        assert_eq!(super::items().unwrap()[0].get(haiku_password::vault::Field::Old), Some(&b"segreta-1"[..]));
        // Stessa cassaforte (è una sola): il Browser riconosce il sito vero e quello finto.
        use super::*;
        let it = Item { kind: Kind::Login, id: [1; 16], when: 1, fields: alloc::vec![(Field::Site, "poste.it".into()), (Field::User, "ivan".into()), (Field::Secret, "s3gr3t0".into())] };
        save(&[it], &mut |b: &mut [u8]| b.fill(3));
        assert!(matches!(for_page("accesso.poste.it"), Some(Hint::Login { ref user, .. }) if user == "ivan"));
        assert_eq!(for_page("p0ste.it"), Some(Hint::Fake { saved: "poste.it".into() }));
        assert_eq!(for_page("wikipedia.org"), None);
        // Sincronizzazione: le voci di un altro dispositivo si fondono una volta sola.
        let mine = take_sync().unwrap();
        let other = Item { kind: Kind::Wifi, id: [2; 16], when: 9, fields: alloc::vec![(Field::Title, "Ufficio".into()), (Field::Secret, "pw".into())] };
        assert!(merge_in(&vault::encode(&[other])));
        assert!(!merge_in(&mine), "le mie voci non cambiano nulla");
        assert_eq!(wifi_password("Ufficio").as_deref(), Some("pw"));
        // Una voce mandata da un contatto con un mio id non sostituisce la mia: ne nasce un'altra.
        let fake = Item { kind: Kind::Wifi, id: [2; 16], when: 99, fields: alloc::vec![(Field::Title, "Ufficio".into()), (Field::Secret, "trappola".into())] };
        assert_eq!(receive_shared(&vault::encode(&[fake])), 1);
        let v = items().unwrap();
        assert!(v.iter().any(|i| i.id == [2; 16] && i.get(Field::Secret) == Some(&b"pw"[..])) && v.len() == 3);
        // Accesso: la cassaforte diventa quella della casa (altra chiave) e prende le voci di prima.
        fn casa(u: &str) -> Option<([u8; 32], Vec<u8>)> {
            (u == "ivan").then(|| ([4; 32], Vec::new()))
        }
        set_home(casa);
        open_home("ospite");
        assert_eq!(user(), "");
        open_home("ivan");
        assert_eq!((user(), items().unwrap().len(), take_migrated()), ("ivan", 3, true));
        assert!(vault::open(&[4; 32], &take_change().unwrap()).is_ok(), "sigillata con la chiave della casa");
        // Cassetto condiviso: la voce poste.it va a «bob»; bob la cambia e torna; un estraneo no.
        take_shared("io");
        assert!(share_with([1; 16], &["bob".into()], "Famiglia", 50));
        let out = take_shared("io");
        assert_eq!((out.len(), out[0].0.as_str()), (1, "bob"));
        let mut pack = vault::decode(&out[0].1).unwrap();
        assert_eq!(members(&pack[0]), ["bob", "io"]);
        pack[1].set(Field::Secret, b"nuova", 60);
        let back = vault::encode(&pack);
        assert!(!merge_shared("eva", "io", &back), "eva non è nel cassetto");
        assert!(merge_shared("bob", "io", &back));
        let v = items().unwrap();
        assert_eq!(v.iter().find(|i| i.id == [1; 16]).unwrap().get(Field::Secret), Some(&b"nuova"[..]));
        // Una voce mia privata non si tocca anche se bob ne manda una con lo stesso id nel cassetto.
        pack[1].id = [2; 16];
        pack[1].when = 99;
        merge_shared("bob", "io", &vault::encode(&pack));
        assert_eq!(wifi_password("Ufficio").as_deref(), Some("pw"));
        // Passkey dal Browser: si crea per il sito, poi l'accesso firma con quella.
        use web::host::webauthn::Ask;
        let ask = |create| Ask { create, rp_id: "github.com", origin: "https://github.com", challenge: b"sfida", user: "ivan", handle: b"u1" };
        let c = webauthn(&ask(true)).unwrap();
        assert!(c.auth.starts_with(b"\xa3\x63fmt"));
        let g = webauthn(&ask(false)).unwrap();
        assert_eq!((g.id, g.handle, g.auth.len()), (c.id, b"u1".to_vec(), 37));
        assert!(g.client_data.contains("webauthn.get"));
    }
}
