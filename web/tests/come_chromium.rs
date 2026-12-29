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
        (
            "canvas: forme, trasparenze, fogli azzerati",
            "<!doctype html><canvas id=c width=20 height=20></canvas>",
            "(() => { const x = c.getContext('2d'), p = (a, b) => x.getImageData(a, b, 1, 1).data.join('.'); x.fillStyle = 'red'; x.fillRect(2, 2, 10, 10); x.save(); x.globalAlpha = .2; x.fillStyle = 'blue'; x.translate(4, 4); x.fillRect(0, 0, 4, 4); x.restore(); x.clearRect(10, 2, 2, 2); x.globalCompositeOperation = 'destination-over'; x.fillStyle = '#0f06'; x.fillRect(0, 0, 18, 20); const all = [p(3, 3), p(5, 5), p(11, 3), p(0, 0), p(19, 0), p(-5, 50), x.fillStyle, x.globalAlpha]; c.width = 20; return [...all, p(3, 3), x.fillStyle, x.globalCompositeOperation] })()",
            "255.0.0.255,204.0.51.255,0.255.0.102,0.255.0.102,0.0.0.0,0.0.0.0,rgba(0, 255, 0, 0.4),1,0.0.0.0,#000000,source-over",
        ),
        (
            "canvas: dentro e fuori dai percorsi",
            "<!doctype html><canvas id=c width=100 height=100></canvas>",
            "(() => { const x = c.getContext('2d'), p = new Path2D('M10 10h40v40h-40zm10 10h20v20h-20z'), q = new Path2D; q.addPath(p, { a: 2, e: 5 }); x.setTransform(1, 0, 0, 2, 0, 0); x.roundRect(10, 10, 50, 30, [20, { x: 5, y: 9 }]); x.moveTo(80, 20); x.arc(80, 30, 10, -Math.PI / 2, 0); x.lineWidth = 6; const i = (...a) => +x.isPointInPath(...a), s = (...a) => +x.isPointInStroke(...a); const r = [i(11, 22), i(30, 22), i(12, 78), i(83, 50), i(89, 40), s(30, 25), s(30, 27), s(80, 34), s(90, 60), s(84, 58)]; x.resetTransform(); return [...r, i(p, 25, 25), i(p, 25, 25, 'evenodd'), i(q, 24, 11), i(q, 26, 11), i(q, 104, 49)].join('') })()",
            "010001011010011",
        ),
        (
            "canvas: che cosa si rilegge dallo stato",
            "<!doctype html><canvas id=c></canvas>",
            "(() => { const x = c.getContext('2d'); x.fillStyle = 'hsl(120 100% 25% / .5)'; x.fillStyle = 'boh'; x.strokeStyle = '#AbC'; x.lineWidth = 3; x.lineWidth = -1; x.lineCap = 'round'; x.lineCap = 'Butt'; x.setLineDash([1, 2, 3]); x.setLineDash([1, -2]); x.font = 'bold italic 12px/3 \"Times New Roman\", serif'; x.font = 'boh'; x.textAlign = 'center'; x.shadowColor = 'red'; x.shadowBlur = NaN; x.rotate(Math.PI / 2); x.translate(5, 0); x.save(); x.lineWidth = 9; x.save(); x.restore(); x.restore(); x.restore(); const m = x.getTransform(); return [x.fillStyle, x.strokeStyle, x.lineWidth, x.lineCap, x.getLineDash(), x.font, x.textAlign, x.shadowColor, x.shadowBlur, m.f, m.b, m.isIdentity, x.canvas === c, (x.reset(), x.font), x.lineWidth, x.getTransform().isIdentity, c.getContext('2d') === x] })()",
            "rgba(0, 128, 0, 0.5),#aabbcc,3,round,1,2,3,1,2,3,italic bold 12px \"Times New Roman\", serif,center,#ff0000,0,5,1,false,true,10px sans-serif,1,true,true",
        ),
        (
            "canvas: gli errori",
            "<!doctype html><canvas id=c width=9 height=9></canvas><canvas id=d></canvas><img id=g>",
            "(() => { const x = c.getContext('2d'), n = f => { try { return String(f()) } catch (e) { return e.name } }, b = new OffscreenCanvas(2, 2); b.getContext('2d'); const t = b.transferToImageBitmap(); t.close(); return [n(() => x.arc(0, 0, -1, 0, 1)), n(() => x.arcTo(0, 0, 1, 1, -1)), n(() => x.roundRect(0, 0, 1, 1, -1)), n(() => x.getImageData(0, 0, 0, 1)), n(() => x.createLinearGradient(0, 0, NaN, 1)), n(() => x.createLinearGradient(0, 0, 1, 1).addColorStop(2, 'red')), n(() => x.createLinearGradient(0, 0, 1, 1).addColorStop(0, 'boh')), n(() => x.createRadialGradient(0, 0, -1, 0, 0, 1)), n(() => x.createPattern(c, 'x')), n(() => x.createPattern(g, '')), n(() => x.drawImage({}, 0, 0)), n(() => x.drawImage(c, 0)), n(() => x.drawImage(g, 0, 0)), n(() => x.drawImage(t, 0, 0)), n(() => new ImageData(0, 1)), n(() => new ImageData(new Uint8ClampedArray(12), 2)), n(() => x.fillRect(NaN, 0, 1, 1)), n(() => x.putImageData({}, 0, 0)), n(() => c.getContext('boh')), n(() => c.transferControlToOffscreen()), n(() => (d.transferControlToOffscreen(), d.getContext('2d'))), n(() => d.width = 5)] })()",
            "IndexSizeError,IndexSizeError,RangeError,IndexSizeError,TypeError,IndexSizeError,SyntaxError,IndexSizeError,SyntaxError,null,TypeError,TypeError,undefined,InvalidStateError,IndexSizeError,IndexSizeError,undefined,TypeError,null,InvalidStateError,InvalidStateError,InvalidStateError",
        ),
        (
            "canvas: da un foglio all'altro",
            "<!doctype html><canvas id=c width=8 height=8></canvas>",
            "(() => { const o = new OffscreenCanvas(2, 1), y = o.getContext('2d'), x = c.getContext('2d'), p = (a, b) => x.getImageData(a, b, 1, 1).data.join('.'); y.fillStyle = '#ff0'; y.fillRect(0, 0, 1, 1); x.imageSmoothingEnabled = false; x.drawImage(o, 0, 0, 4, 2); const r = [p(1, 1), p(2, 1)]; x.fillStyle = x.createPattern(o, 'repeat'); x.fillRect(0, 4, 8, 4); r.push(p(6, 7), p(7, 7)); const d = new ImageData(new Uint8ClampedArray([1, 2, 3, 255, 4, 5, 6, 255]), 2); x.putImageData(d, 5, 0, 1, 0, 1, 1); r.push(p(5, 0), p(6, 0)); const b = o.transferToImageBitmap(); x.drawImage(b, 1, 0, 1, 1, 0, 0, 1, 1); x.drawImage(b, 7, 1); r.push(p(0, 0), p(7, 1), b.width, o.width, y.getImageData(0, 0, 1, 1).data.join('.'), d.data.length, d.width + 'x' + d.height, c.toDataURL().slice(0, 32)); return r })()",
            "255.255.0.255,0.0.0.0,255.255.0.255,0.0.0.0,0.0.0.0,4.5.6.255,255.255.0.255,255.255.0.255,2,2,0.0.0.0,8,2x1,data:image/png;base64,iVBORw0KGg",
        ),
        (
            "canvas: ombre, sfumature e ritagli",
            "<!doctype html><canvas id=c width=40 height=40></canvas>",
            "(() => { const x = c.getContext('2d'), p = (a, b) => x.getImageData(a, b, 1, 1).data.join('.'); x.shadowColor = '#00f'; x.shadowOffsetX = 20; x.scale(2, 2); x.fillStyle = 'red'; x.fillRect(0, 0, 5, 5); const r = [p(5, 5), p(15, 5), p(25, 5), p(35, 5)]; x.reset(); const g = x.createLinearGradient(0, 0, 0, 40); g.addColorStop(.5, 'lime'); g.addColorStop(.5, 'red'); x.fillStyle = g; x.beginPath(); x.rect(10, 0, 20, 40); x.save(); x.clip(); x.beginPath(); x.rect(0, 10, 40, 20); x.clip(); x.fillRect(0, 0, 40, 40); x.restore(); r.push(p(20, 5), p(20, 15), p(20, 25), p(5, 15)); x.fillStyle = x.createLinearGradient(3, 3, 3, 3); x.fillRect(0, 0, 40, 40); r.push(p(0, 0)); return r })()",
            "255.0.0.255,0.0.0.0,0.0.255.255,0.0.0.0,0.0.0.0,0.255.0.255,255.0.0.255,0.0.0.0,0.0.0.0",
        ),
    ] {
        let mut it = comune::open(html, "https://example.com/", 50, &mut |_| None);
        assert_eq!(comune::eval(&mut it, &format!("String({ask})")), want, "{what}");
    }
}

#[test]
fn le_immagini_di_altri_siti_si_vedono_ma_non_si_leggono() {
    const SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><rect width='4' height='4' fill='red'/></svg>";
    let mut it = comune::open(
        "<!doctype html><canvas id=c></canvas><img id=mia src=/a.svg><img id=sua src=https://altro.it/a.svg>",
        "https://example.com/",
        100,
        &mut |_| Some(SVG.into()),
    );
    let legge = "(() => { const x = c.getContext('2d'); let r = [sua.naturalWidth]; for (const i of [mia, sua]) { x.drawImage(i, 0, 0); try { r.push([...x.getImageData(1, 1, 1, 1).data].join('.')) } catch (e) { r.push(e.name) } } try { c.toDataURL() } catch (e) { r.push(e.name) } c.width = 5; return [...r, x.getImageData(1, 1, 1, 1).data.length].join() })()";
    assert_eq!(comune::eval(&mut it, legge), "4,255.0.0.255,SecurityError,SecurityError,4");
}
