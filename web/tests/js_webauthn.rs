use web::dom::Document;
use web::js::dom::{run_scripts_at, serialize};
use web::js::webauthn::{set_provider, unb64url, Ask, Cred};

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
    let doc = web::html::parse(&format!("<p id=o></p><script>{js}</script>"));
    let it = run_scripts_at(doc, origin, &mut |_| None);
    let mut s = String::new();
    serialize(&it.doc, Document::ROOT, &mut s);
    s
}

const JS: &str = "var o = document.getElementById('o');\
    navigator.credentials.get({publicKey: {challenge: 'AAECAw', rpId: 'esempio.it'}})\
      .then(c => { o.textContent = c.type + ' ' + c.id + ' ' + c.response.clientDataJSON + ' ' + c.response.authenticatorData })\
      .catch(e => { o.textContent = 'no ' + e.name });\
    navigator.credentials.create({publicKey: {challenge: [1,2], rp: {id: 'esempio.it'}, user: {id: 'AQI', name: 'ivan'}}})\
      .then(c => { o.setAttribute('data-c', c.response.attestationObject) });";

#[test]
fn passkey_dalla_pagina() {
    let s = page("https://accesso.esempio.it", JS);
    let cd = web::js::webauthn::b64url(b"get|https://accesso.esempio.it|4");
    assert!(s.contains(&format!("public-key BwcHBw {cd} AQID")), "{s}");
    assert!(s.contains("data-c=\"AQI\""), "{s}");
    assert_eq!(unb64url("AQID"), Some(vec![1, 2, 3]));
}

#[test]
fn passkey_rifiutata_fuori_posto() {
    assert!(page("http://esempio.it", JS).contains("no NotAllowedError"), "serve https");
    assert!(page("https://esempio.it.truffa.io", JS).contains("no NotAllowedError"), "sito non suo");
}
