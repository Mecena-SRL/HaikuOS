//! Quello che si è corretto guardando i siti veri accanto a Chromium: ogni riga dice che cosa, la pagina, che cosa si
//! chiede, e la risposta di Chromium.

mod comune;

#[test]
fn le_stesse_risposte_di_chromium() {
    for (what, html, ask, want) in [
        (
            "pagina senza doctype: margini di serie, altezza delle celle, misure e colori senza unità",
            "<body><p id=p style='height:10px'>x</p><table cellpadding=0 cellspacing=0><tr><td id=t style='height:30px;border:5px solid'><p style='height:10px'>y</table><div id=w style='width:100;height:5;color:ff0000'></div>",
            "[p.offsetTop, t.offsetHeight, w.offsetWidth, w.offsetHeight, getComputedStyle(w).color]",
            "8,30,100,5,rgb(255, 0, 0)",
        ),
        (
            "la stessa coi modi di oggi",
            "<!doctype html><body><p id=p style='height:10px'>x</p><table cellpadding=0 cellspacing=0><tr><td id=t style='height:30px;border:5px solid'><p style='height:10px'>y</table><div id=w style='width:100;height:5;color:ff0000'></div>",
            "[p.offsetTop, t.offsetHeight, w.offsetHeight, getComputedStyle(w).color]",
            "16,52,0,rgb(0, 0, 0)",
        ),
        (
            "un blocco dentro un collegamento: il riquadro lo comprende, i margini si uniscono a quelli intorno",
            "<!doctype html><style>div{height:20px;margin:10px 0}</style><body style='margin:0'><section id=s><a id=a><div id=d></div></a><span><div id=e style='margin:30px 0'></div></span></section><div id=f></div>",
            "[s, a, d, e, f].map(x => { const r = x.getBoundingClientRect(); return r.top + '+' + r.height }).join(' ')",
            "10+70 10+20 10+20 60+20 110+20",
        ),
        (
            "immagini che mancano: senza testo resta la misura, col testo vale il testo",
            "<!doctype html><style>img{font:20px/30px serif}</style><p><img id=a width=50 height=40><img id=b><img id=c alt=''  width=50 height=40><img id=d width=300 height=200 alt=ab><img id=e style='display:block;width:60px;height:20px' alt='testo lungo che non ci sta'>",
            "[a.offsetWidth, a.offsetHeight, b.offsetWidth, b.offsetHeight, c.offsetWidth, d.offsetWidth > 16 && d.offsetWidth < 100, d.offsetHeight, e.offsetWidth, e.offsetHeight, d.childNodes.length, getComputedStyle(d).display, d.complete, d.naturalWidth]",
            "50,40,0,0,50,true,30,60,20,0,inline,true,0",
        ),
        (
            "prima lettera: ha uno spazio suo, e il testo della pagina non cambia",
            "<!doctype html><style>p{line-height:20px;overflow:hidden}p::first-letter{float:left;line-height:50px;padding:0 3px 7px}</style><p id=p><b id=b>«Lettera»</b> grande",
            "[p.offsetHeight, p.textContent.trim(), b.firstChild.data, p.childNodes.length]",
            "57,«Lettera» grande,«Lettera»,2",
        ),
        (
            "nascosto finché non si cerca",
            "<!doctype html><style>p{height:30px;margin:0}</style><div id=a hidden=until-found><p>x</p></div><div id=b hidden><p>x</p></div><ul id=c style='content-visibility:hidden'><li>x</ul>",
            "[a.offsetHeight, a.hidden, getComputedStyle(a).display, b.hidden, c.offsetHeight, (b.hidden = 'until-found', b.outerHTML.slice(0, 32)), (a.hidden = false, a.offsetHeight)]",
            "0,until-found,block,true,0,<div id=\"b\" hidden=\"until-found\",30",
        ),
        (
            "document.all c'è, ma non si vede",
            "<!doctype html><p id=p>x",
            "[typeof document.all, document.all == null, !!document.all, document.all.length, document.all.p === p, document.all('p') === p, document.all[0].tagName]",
            "undefined,true,false,4,true,true,HTML",
        ),
    ] {
        let mut it = comune::open(html, "https://example.com/", 50, &mut |_| None);
        assert_eq!(comune::eval(&mut it, &format!("String({ask})")), want, "{what}");
    }
}
