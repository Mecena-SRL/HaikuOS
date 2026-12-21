use web::dom::Document;
use web::js::dom::{dispatch, run_scripts, serialize};

fn page(html: &str) -> (String, Vec<String>) {
    let doc = web::html::parse(html);
    let mut it = run_scripts(doc, &mut |u| if u == "ext.js" { Some("document.getElementById('a').textContent = 'esterno'".into()) } else { None });
    let mut s = String::new();
    serialize(&it.doc, Document::ROOT, &mut s);
    let _ = &mut it;
    (s, it.log.clone())
}

#[test]
fn script_modifica_la_pagina() {
    let (s, log) = page("<p id=a>x</p><ul id=l></ul><script>\
        var l = document.getElementById('l');\
        for (let i = 0; i < 3; i++) { const li = document.createElement('li'); li.textContent = 'n' + i; li.className = 'it'; l.appendChild(li) }\
        document.getElementById('a').setAttribute('data-x', '1');\
        console.log(document.querySelectorAll('li.it').length, document.title);\
        </script>");
    assert!(s.contains("<ul id=\"l\"><li class=\"it\">n0</li><li class=\"it\">n1</li><li class=\"it\">n2</li></ul>"), "{s}");
    assert!(s.contains("data-x=\"1\""));
    assert_eq!(log, ["3 "]);
}

#[test]
fn inner_html_stile_classlist_e_script_esterno() {
    let (s, _) = page("<div id=d class='a b'></div><p id=a>x</p><script src=ext.js></script><script>\
        var d = document.getElementById('d');\
        d.innerHTML = '<b>ciao</b> &amp; <i>mondo</i>';\
        d.classList.add('c'); d.classList.remove('a'); d.classList.toggle('b');\
        d.style.backgroundColor = 'red'; d.style.display = 'none';\
        </script>");
    assert!(s.contains("<b>ciao</b> &amp; <i>mondo</i>"), "{s}");
    assert!(s.contains("class=\"c\""), "{s}");
    assert!(s.contains("style=\"background-color: red; display: none\""), "{s}");
    assert!(s.contains("<p id=\"a\">esterno</p>"), "{s}");
}

#[test]
fn eventi_con_bolla_e_prevent_default() {
    let doc = web::html::parse("<div id=o><button id=b>ok</button></div><script>\
        var out = [];\
        document.getElementById('o').addEventListener('click', function(e){ out.push('o:' + e.target.id + ':' + e.currentTarget.id) });\
        document.getElementById('b').onclick = function(e){ out.push('b'); e.preventDefault() };\
        window.addEventListener('click', function(){ out.push('w') });\
        </script>");
    let mut it = run_scripts(doc, &mut |_| None);
    let b = it.doc.get_element_by_id("b").unwrap();
    assert!(!dispatch(&mut it, b, "click", None), "preventDefault deve dare false");
    let r = it.eval_source("out.join()").unwrap();
    assert_eq!(it.show(&r), "b,o:b:o,w");
}

#[test]
fn errori_negli_script_non_fermano_la_pagina() {
    let (s, log) = page("<p id=a>x</p><script>nonEsiste()</script><script>document.getElementById('a').textContent = 'ok'</script><script>setTimeout(function(){ document.getElementById('a').textContent += '!' }, 10)</script>");
    assert!(s.contains("<p id=\"a\">ok!</p>"), "{s}");
    assert!(log[0].contains("ReferenceError"), "{log:?}");
}
