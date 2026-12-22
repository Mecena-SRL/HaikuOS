//! Quello che serve agli script dei siti veri (ubuntu.com, nodejs.org, pypi.org, rubygems.org,
//! pub.dev): oggetto globale unico, `var` sollevati, API del DOM e della finestra, timer.
use web::dom::Document;
use web::js::dom::{live, run_in, serialize};
use web::js::Interp;

/// Pagina con i suoi script eseguiti come nel browser: sorgente finale e console.
fn page(html: &str) -> (String, Vec<String>) {
    let mut it = live(web::html::parse(html), "https://example.com");
    it.url = "https://example.com/a/b?x=1#h".into();
    run_in(&mut it, &mut |_| None);
    let mut s = String::new();
    serialize(&it.doc, Document::ROOT, &mut s);
    (s, it.log.clone())
}

/// Valore di un'espressione dopo gli script della pagina.
fn eval(html: &str, e: &str) -> String {
    let mut it = live(web::html::parse(html), "https://example.com");
    it.url = "https://example.com/a/b?x=1#h".into();
    run_in(&mut it, &mut |_| None);
    let r = it.eval_source(e).unwrap_or_else(|x| panic!("{x} — log {:?}", it.log));
    it.show(&r)
}

fn js(src: &str) -> String {
    let mut it = Interp::new();
    match it.eval_source(src) {
        Ok(v) => it.show(&v),
        Err(e) => format!("ERR {e}"),
    }
}

#[test]
fn window_e_oggetto_globale_sono_lo_stesso() {
    let h = "<script>var a = 1; function f(){ return 2 } window.b = 3; globalThis.c = 4; self.d = 5;</script>";
    assert_eq!(eval(h, "[window.a, window.f(), b, c, d, window === globalThis, self === window, this === window].join()"), "1,2,3,4,5,true,true,true");
    assert_eq!(eval(h, "a = 7; window.a"), "7");
    assert_eq!(eval(h, "window.a = 8; a"), "8");
    assert_eq!(eval(h, "['a' in window, 'zzz' in window, 'document' in window, typeof window.setTimeout].join()"), "true,false,true,function");
    // un valore messo su window prima di `var` non si perde
    assert_eq!(eval("<script>window.q = 9</script><script>var q; q</script>", "q"), "9");
}

#[test]
fn var_sollevati_prima_dell_uso() {
    assert_eq!(js("(function(){ var a = b || 1, b = 2; return a + ',' + b })()"), "1,2");
    assert_eq!(js("var x = y || 3, y; x"), "3");
    assert_eq!(js("(() => { var o = ((t = o || {})[t.R = 0] = 'R', t), t; return typeof o + o[0] })()"), "objectR");
    assert_eq!(js("(function(){ if (false) { var z = 1 } return typeof z })()"), "undefined");
    assert_eq!(js("function g(){ for (var i = 0; i < 3; i++); try { var k = i } catch (e) {} return k } g()"), "3");
}

#[test]
fn escape_tollerati_e_template_annidati() {
    assert_eq!(js("String.raw`\\xz`"), "\\xz");
    assert_eq!(js("`a${'}'}b${`x${1 + 1}`}`"), "a}bx2");
    assert_eq!(js("/\\x{/.test('x{')"), "true");
    assert_eq!(js("/[\\u]/.test('u')"), "true");
    assert_eq!(js("/a/v.flags"), "v");
}

#[test]
fn location_url_e_parametri() {
    let h = "<p></p>";
    assert_eq!(eval(h, "[location.href, location.pathname, location.search, location.hash, location.origin, document.URL].join(' ')"), "https://example.com/a/b?x=1#h /a/b ?x=1 #h https://example.com https://example.com/a/b?x=1#h");
    assert_eq!(eval(h, "var u = new URL('../c?y=2', location.href); u.searchParams.append('z', 'a b'); [u.href, u.host, u.searchParams.get('y')].join(' ')"), "https://example.com/c?y=2&z=a+b example.com 2");
    assert_eq!(eval(h, "var p = new URLSearchParams('?a=1&b=2&a=3'); p.delete('b'); [p.getAll('a').join('+'), p.toString(), p.has('b'), [...p].length].join(' ')"), "1+3 a=1&a=3 false 2");
    assert_eq!(eval(h, "try { new URL('nope') } catch (e) { e instanceof TypeError }"), "true");
    assert_eq!(eval(h, "history.pushState({}, '', '/nuovo?q'); location.pathname + location.search"), "/nuovo?q");
}

#[test]
fn finestra_media_query_e_navigator() {
    let h = "<p></p>";
    assert_eq!(eval(h, "[innerWidth, matchMedia('(min-width: 620px)').matches, matchMedia('(max-width: 500px)').matches, typeof matchMedia('x').addEventListener].join()"), "1280,true,false,function");
    assert_eq!(eval(h, "[typeof navigator.userAgent, navigator.language, typeof requestAnimationFrame, typeof getComputedStyle(document.body).display].join()"), "string,en-US,function,string");
    assert_eq!(eval(h, "var e = new CustomEvent('x', {detail: 5}); [e.type, e.detail, e instanceof Event].join()"), "x,5,true");
    assert_eq!(eval(h, "new TextDecoder().decode(new TextEncoder().encode('è€'))"), "è€");
    assert_eq!(eval(h, "var a = new Uint8Array(4); crypto.getRandomValues(a); [a.length, a.every(x => x >= 0 && x < 256), Uint8Array.from([257, -1]).join()].join()"), "4,true,1,255");
}

#[test]
fn osservatori_innocui() {
    let (s, log) = page("<div id=d></div><script>\
        new MutationObserver(function(){}).observe(document.body, {childList: true});\
        new ResizeObserver(function(){}).observe(document.body);\
        new IntersectionObserver(function(es){ es.forEach(function(e){ if (e.isIntersecting) e.target.textContent = 'visto' }) }).observe(document.getElementById('d'));\
        </script>");
    assert!(log.is_empty(), "{log:?}");
    assert!(s.contains("<div id=\"d\">visto</div>"), "{s}");
}

#[test]
fn dom_moderno() {
    let (s, log) = page("<ul id=l><li id=b>b</li></ul><div id=d data-user-id=7></div><template id=t><i>t</i></template><script>\
        var l = document.getElementById('l'), b = document.getElementById('b');\
        b.before('a'); b.after(document.createElement('hr')); l.prepend('0'); l.append('z', document.createElement('br'));\
        b.insertAdjacentHTML('afterbegin', '<em>x</em>');\
        var d = document.getElementById('d'); d.dataset.state = 'open'; d.textContent = d.dataset.userId + Object.keys(d.dataset).join('|');\
        d.classList.add('a', 'b'); d.classList.replace('a', 'c'); d.toggleAttribute('hidden');\
        var f = document.createDocumentFragment(); f.appendChild(document.createElement('p')); f.appendChild(document.createElement('p')); document.body.appendChild(f);\
        document.body.appendChild(document.getElementById('t').content.cloneNode(true));\
        var s = document.createElement('span'); document.body.append(s); s.replaceWith('fine');\
        d.style.setProperty('--x', '1'); d.style.setProperty('color', 'red');\
        console.log(d.classList.length, d.classList.value, d.style.getPropertyValue('color'), document.querySelectorAll('p').item(1) !== null, d.isConnected, s.isConnected);\
        </script>");
    assert!(s.contains("<ul id=\"l\">0a<li id=\"b\"><em>x</em>b</li><hr>z<br></ul>"), "{s}");
    assert!(s.contains("data-state=\"open\""), "{s}");
    assert!(s.contains(">7userId|state</div>"), "{s}");
    assert!(s.contains("class=\"c b\""), "{s}");
    assert!(s.contains("style=\"--x: 1; color: red\""), "{s}");
    assert!(s.contains("<p></p><p></p><i>t</i>fine"), "{s}");
    assert_eq!(log, ["2 c b red true true false"]);
}

#[test]
fn timer_con_id_veri_e_orologio_virtuale() {
    let (s, log) = page("<p id=a></p><script>\
        var p = document.getElementById('a'), out = [];\
        var t1 = setTimeout(function(){ out.push('uno') }, 30);\
        var t2 = setTimeout(function(){ out.push('due') }, 10);\
        clearTimeout(t1);\
        setTimeout(function(){ throw new Error('boom') }, 5);\
        var t0 = Date.now();\
        setTimeout(function(){ out.push('tre'); setTimeout(function(){ out.push('quattro:' + (Date.now() - t0)); p.textContent = out.join() }, 15) }, 20);\
        var n = 0, iv = setInterval(function(){ if (++n == 3) clearInterval(iv) }, 1);\
        </script>");
    assert!(s.contains("<p id=\"a\">due,tre,quattro:35</p>"), "{s}");
    assert!(log.iter().any(|l| l.contains("boom")), "{log:?}");
}

#[test]
fn scelta_casuale_di_ubuntu_mostra_l_eroe() {
    // ubuntu.com: il blocco «takeover» nasconde l'eroe finché uno script non lo sposta
    let (s, log) = page("<body><script>\
        const read = (n) => document.cookie.match(new RegExp('(^| )' + n + '=([^;]+)'))?.[2];\
        document.cookie = 'g=variant; path=/';\
        if (read('g') === 'variant') document.body.classList.add('is-takeover-pending');\
        window.placeTakeover = () => { const h = document.querySelector('.js-hero'), t = document.getElementById('takeover');\
          h.before(t); t.insertAdjacentHTML('afterend', '<hr class=\"p-rule\">'); document.body.classList.remove('is-takeover-pending') };\
        </script><section class=js-hero><h1>Enterprise resilience.</h1></section><div id=takeover>T</div><script>placeTakeover()</script></body>");
    assert!(log.is_empty(), "{log:?}");
    assert!(s.contains("<body class=\"\">"), "{s}");
    assert!(s.contains("<div id=\"takeover\">T</div><hr class=\"p-rule\"><section class=\"js-hero\">"), "{s}");
}

#[test]
fn nomodule_saltato_e_in_sugli_elementi() {
    let (_, log) = page("<script nomodule>console.log('vecchio')</script><script>console.log('onclick' in document.body, 'classList' in document.body, 'description' in Symbol.prototype)</script>");
    assert_eq!(log, ["true true true"]);
}

#[test]
fn script_aggiunti_dalla_pagina_e_xhr() {
    let mut it = live(web::html::parse("<p id=a></p><script>\
        var out = [];\
        var s = document.createElement('script'); s.textContent = 'out.push(\"in linea\")'; document.head.appendChild(s);\
        var e = document.createElement('script'); e.src = '/lib.js'; e.onload = function(){ out.push('caricato:' + lib()) }; document.body.appendChild(e);\
        var bad = document.createElement('script'); bad.src = '/manca.js'; bad.addEventListener('error', function(){ out.push('errore') }); document.body.appendChild(bad);\
        document.getElementById('a').innerHTML = '<script>out.push(\"mai\")<\\/script>';\
        var x = new XMLHttpRequest(); x.addEventListener('load', function(ev){ out.push('xhr:' + JSON.parse(ev.target.responseText).n) }); x.open('GET', '/dati.json'); x.send();\
        window.addEventListener('load', function(){ out.push('window load') });\
        </script>"), "https://example.com");
    run_in(&mut it, &mut |_| None);
    for _ in 0..3 {
        for f in core::mem::take(&mut it.requests) {
            let body = match f.url.as_str() {
                "https://example.com/lib.js" => Some("function lib(){ return 42 }"),
                "/dati.json" => Some("{\"n\": 7}"),
                _ => None,
            };
            let res = body.map(|b| (200, f.url.clone(), vec![], b.to_string())).or(Some((404, f.url.clone(), vec![], String::new())));
            web::js::fetch::respond(&mut it, &f, res);
        }
        let _ = it.run_micro();
    }
    let r = it.eval_source("out.join()").unwrap();
    assert_eq!(it.show(&r), "in linea,window load,errore,caricato:42,xhr:7", "{:?}", it.log);
}

// --- Quello che serve a Vue 3, jQuery, Leaflet (seconda batteria, 21/12/2026) ---

#[test]
fn proxy_e_reflect() {
    assert_eq!(js("var l=[];var p=new Proxy({a:1},{get:function(t,k,r){l.push('g'+String(k));return Reflect.get(t,k,r)},set:function(t,k,v){t[k]=v*2;return true},has:function(t,k){return k=='z'||k in t},deleteProperty:function(t,k){l.push('d'+k);return delete t[k]}});p.b=5;[p.a,p.b,'z' in p,'q' in p,Object.keys(p).join('-'),delete p.a,p.hasOwnProperty('b'),l.join('')].join()"),
        "1,10,true,false,a-b,true,true,gagbdaghasOwnProperty");
    assert_eq!(js("var a=new Proxy([1,2,3],{});[Array.isArray(a),a.length,a[1],Reflect.ownKeys({x:1,y:2}).join(''),Reflect.has({x:1},'x'),Reflect.apply(Math.max,null,[1,5,3])].join()"), "true,3,2,xy,true,5");
}

#[test]
fn with_e_ordine_delle_assegnazioni() {
    assert_eq!(js("var o={a:1,b:2};with(o){a=a+b;var f=function(){return a}};[o.a,f()].join()"), "3,3");
    assert_eq!(js("new Function('V','c','with(c){const {x:_x,y:_y}=V;return (_x(), _y)}')({x:function(){return 1},y:2},{})"), "2");
    // Il bersaglio si valuta una volta sola e prima del valore (jQuery: `(b=…).pseudos.nth=b.pseudos.eq`).
    assert_eq!(js("var b,n=0;(b={p:{eq:7}}).p.nth=b.p.eq;var o={v:1};function g(){n++;return o};g().v+=2;[b.p.nth,o.v,n].join()"), "7,3,1");
    assert_eq!(js("Array.from(new Set([1,2,2,3])).length + ':' + Array.from(new Map([[1,2]])).length"), "3:1");
}

#[test]
fn stringhe_modello_con_regex_dentro() {
    assert_eq!(js(r#"var e='a"b'; `x${e.replace(/"/g,"&quot;")}y` + `${/* } */ 1 + 2}` + `${[4].map(a=>a/2)}`"#), "xa&quot;by32");
}

#[test]
fn eventi_con_cattura_una_volta_e_gestori_in_linea() {
    let h = "<div id=d><p id=p onclick=\"l.push('attr'+this.id+event.type)\"><b id=b>x</b></p></div><script>\
        var l=[],$=function(i){return document.getElementById(i)};\
        $('d').addEventListener('click',function(e){l.push('cattura'+e.eventPhase)},true);\
        $('d').addEventListener('click',{handleEvent:function(e){l.push('oggetto'+(e.target===$('b')))}});\
        $('b').addEventListener('click',function(){l.push('una')},{once:true});\
        var c=new AbortController();$('b').addEventListener('click',function(){l.push('mai')},{signal:c.signal});c.abort();\
        $('b').click();$('b').click();</script>";
    assert_eq!(eval(h, "l.join()"), "cattura1,una,attrpclick,oggettotrue,cattura1,attrpclick,oggettotrue");
}

#[test]
fn documenti_staccati_e_frammenti() {
    assert_eq!(eval("<p id=a>x</p>", "var d=document.implementation.createHTMLDocument('t');d.body.innerHTML='<i id=a></i><form></form>';[d.body.childNodes.length,d.getElementById('a').tagName,document.getElementById('a').tagName].join()"), "2,I,P");
    assert_eq!(eval("<table id=t></table>", "var t=document.getElementById('t');t.innerHTML='<tbody><tr><td>1</td></tr></tbody>';var r=document.createElement('tr');r.innerHTML='<td>a</td><td>b</td>';[t.querySelectorAll('td').length,r.children.length].join()"), "1,2");
    assert_eq!(eval("", "var t=document.createElement('template');t.innerHTML='<li>1</li><li>2</li>';var c=t.content.cloneNode(true);var s=document.createElementNS('http://www.w3.org/2000/svg','linearGradient');[t.childNodes.length,c.childNodes.length,s.tagName].join()"), "0,2,linearGradient");
}
