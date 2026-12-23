mod comune;

fn page(html: &str) -> (String, Vec<String>) {
    let mut it = comune::open(html, "https://example.com/", 50, &mut |u| u.ends_with("/ext.js").then(|| "document.getElementById('a').textContent = 'esterno'".into()));
    (comune::source(&mut it), it.log)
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
    assert!(s.contains("style=\"background-color: red; display: none;\""), "{s}");
    assert!(s.contains("<p id=\"a\">esterno</p>"), "{s}");
}

#[test]
fn eventi_con_bolla_e_prevent_default() {
    let mut it = comune::open("<div id=o><button id=b>ok</button></div><script>\
        var out = [];\
        document.getElementById('o').addEventListener('click', function(e){ out.push('o:' + e.target.id + ':' + e.currentTarget.id) });\
        document.getElementById('b').onclick = function(e){ out.push('b'); e.preventDefault() };\
        window.addEventListener('click', function(){ out.push('w') });\
        </script>", "https://example.com/", 0, &mut |_| None);
    assert_eq!(comune::eval(&mut it, "document.getElementById('b').dispatchEvent(new Event('click', { bubbles: true, cancelable: true }))"), "false", "preventDefault deve dare false");
    assert_eq!(comune::eval(&mut it, "out.join()"), "b,o:b:o,w");
}

#[test]
fn errori_negli_script_non_fermano_la_pagina() {
    let (s, log) = page("<p id=a>x</p><script>nonEsiste()</script><script>document.getElementById('a').textContent = 'ok'</script><script>setTimeout(function(){ document.getElementById('a').textContent += '!' }, 10)</script>");
    assert!(s.contains("<p id=\"a\">ok!</p>"), "{s}");
    assert!(log[0].contains("ReferenceError"), "{log:?}");
}
