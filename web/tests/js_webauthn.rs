mod comune;

use web::host::webauthn::{b64url, set_provider, unb64url, Ask, Cred};

fn finto(a: &Ask) -> Option<Cred> {
    (a.rp_id == "esempio.it").then(|| Cred {
        id: vec![7; 4],
        client_data: format!("{}|{}|{}", if a.create { "create" } else { "get" }, a.origin, a.challenge.len()),
        auth: if a.create { a.handle.to_vec() } else { vec![1, 2, 3] },
        sig: vec![9],
        handle: vec![],
    })
}

fn page(origin: &str, js: &str) -> String {
    set_provider(finto);
    comune::source(&mut comune::open(&format!("<p id=o></p><script>{js}</script>"), &format!("{origin}/"), 20, &mut |_| None))
}

const JS: &str = "var o = document.getElementById('o');\
    navigator.credentials.get({publicKey: {challenge: new Uint8Array(4), rpId: 'esempio.it'}})\
      .then(c => { o.textContent = c.type + ' ' + c.id + ' ' + new TextDecoder().decode(c.response.clientDataJSON) + ' ' + new Uint8Array(c.response.authenticatorData) })\
      .catch(e => { o.textContent = 'no ' + e.name });\
    navigator.credentials.create({publicKey: {challenge: new Uint8Array(2), rp: {id: 'esempio.it'}, user: {id: new Uint8Array([1, 2]), name: 'ivan'}}})\
      .then(c => { o.setAttribute('data-c', new Uint8Array(c.response.attestationObject)) });";

#[test]
fn passkey_dalla_pagina() {
    let s = page("https://accesso.esempio.it", JS);
    assert!(s.contains("public-key BwcHBw get|https://accesso.esempio.it|4 1,2,3"), "{s}");
    assert!(s.contains("data-c=\"1,2\""), "{s}");
    assert_eq!((b64url(&[1, 2, 3]).as_str(), unb64url("AQID")), ("AQID", Some(vec![1, 2, 3])));
}

#[test]
fn passkey_rifiutata_fuori_posto() {
    assert!(page("http://esempio.it", JS).contains("no NotAllowedError"), "serve https");
    assert!(page("https://esempio.it.truffa.io", JS).contains("no SecurityError"), "sito non suo");
}
