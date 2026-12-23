//! Transizioni, fotogrammi chiave e movimenti chiesti dagli script: valori, eventi e disegno mentre il tempo passa.
//! Gli attesi vengono da Chromium.

mod comune;

use comune::{eval, open, pass};
use web::js::Interp;
use web::layout::{Item, LayerSpec};

const LOG: &str = "<script>const r = [], $ = (s) => document.querySelector(s), cs = (k, s = '#a') => getComputedStyle($(s))[k];\
    for (const t of ['transitionrun', 'transitionstart', 'transitionend', 'transitioncancel', 'animationstart', 'animationiteration', 'animationend', 'animationcancel'])\
    addEventListener(t, (e) => r.push(`${e.type} ${e.propertyName ?? e.animationName} ${e.elapsedTime}${e.pseudoElement}`));</script>";

fn page(html: &str) -> Interp {
    open(&format!("<body style='margin:0'>{html}{LOG}"), "https://example.com/", 0, &mut |_| None)
}
/// L'ultimo gruppo da disegnare a parte.
fn layer(it: &Interp) -> Option<&LayerSpec> {
    it.host.show.page.items.iter().rev().find_map(|i| match i { Item::Layer { spec: Some(l) } => Some(&**l), _ => None })
}

#[test]
fn transitions_run_and_tell_the_page() {
    let mut it = page("<style>#a { height: 10px; opacity: 1; transition: opacity 100ms linear, width 40ms linear 20ms }</style><div id=a style='width: 10px'></div>");
    eval(&mut it, "cs('width'); $('#a').style.cssText = 'width: 50px; opacity: 0'");
    assert_eq!(eval(&mut it, "[cs('width'), cs('opacity'), $('#a').getAnimations().length].join()"), "10px,1,2");
    // un fotogramma per partire, poi l'orologio va
    pass(&mut it, 5);
    pass(&mut it, 40);
    assert_eq!(eval(&mut it, "[cs('width'), cs('opacity')].join()"), "30px,0.6");
    pass(&mut it, 100);
    assert_eq!(eval(&mut it, "[cs('width'), cs('opacity'), $('#a').getAnimations().length].join()"), "50px,0,0");
    assert_eq!(eval(&mut it, "r.join()"), "transitionrun opacity 0,transitionstart opacity 0,transitionrun width 0,transitionstart width 0,transitionend width 0.04,transitionend opacity 0.1");
}

#[test]
fn a_transition_turned_back_takes_the_time_it_ran() {
    let mut it = page("<style>#a { opacity: 1; transition: opacity 100ms linear }</style><div id=a>x</div>");
    eval(&mut it, "cs('opacity'); $('#a').style.opacity = 0; cs('opacity')");
    pass(&mut it, 5);
    pass(&mut it, 30);
    eval(&mut it, "$('#a').style.opacity = 1; cs('opacity')");
    assert_eq!(eval(&mut it, "[cs('opacity'), Math.round($('#a').getAnimations()[0].effect.getTiming().duration)].join()"), "0.7,30");
    pass(&mut it, 60);
    assert_eq!(eval(&mut it, "r.at(-1)"), "transitionend opacity 0.03");
}

#[test]
fn only_the_layer_moves() {
    let mut it = page(
        "<style>@keyframes su { from { opacity: 0; transform: translateY(20px) } } #a { height: 10px; background: red; opacity: .8; animation: su 100ms linear 2 alternate }</style><div id=a></div>",
    );
    pass(&mut it, 5);
    let rev = it.host.rev;
    pass(&mut it, 45);
    let l = layer(&it).unwrap();
    // chi non dice dove arriva va al valore dell'elemento
    assert_eq!((l.opacity, l.shift), (0.4, (0.0, 10.0)));
    // nessuno ha rifatto l'impaginazione
    assert_eq!(it.host.rev, rev);
    pass(&mut it, 200);
    assert!(layer(&it).is_none());
    assert_eq!(eval(&mut it, "r.join()"), "animationstart su 0,animationiteration su 0.1,animationend su 0.2");
}

#[test]
fn keyframes_fill_before_and_after() {
    let mut it = page("<style>@keyframes w { from { width: 10px } 50% { width: 20px } } #a { width: 100px; animation: w 100ms linear 50ms both } #b { width: 100px; animation: w 100ms steps(2) forwards reverse }</style><div id=a></div><div id=b></div>");
    let both = |it: &mut Interp| eval(it, "cs('width') + ' ' + cs('width', '#b')");
    assert_eq!(both(&mut it), "10px 100px");
    pass(&mut it, 75);
    // la curva vale da un fotogramma all'altro, all'indietro si legge al contrario
    assert_eq!(both(&mut it), "15px 15px");
    pass(&mut it, 200);
    assert_eq!(both(&mut it), "100px 10px");
}

#[test]
fn scripts_move_things_too() {
    let mut it = page("<div id=a style='width: 100px'></div>");
    let run = "const a = $('#a').animate({ width: ['0px', '50px'] }, { duration: 100, fill: 'forwards' }); a.onfinish = (e) => r.push('fine ' + e.currentTime); a.finished.then(() => r.push('finita')); [a.playState, a.pending, cs('width')].join()";
    assert_eq!(eval(&mut it, run), "running,true,0px");
    pass(&mut it, 5);
    pass(&mut it, 50);
    assert_eq!(eval(&mut it, "a.currentTime + cs('width')"), "5025px");
    pass(&mut it, 100);
    assert_eq!(eval(&mut it, "a.playState + cs('width') + r.join()"), "finished50pxfinita,fine 100");
    assert_eq!(eval(&mut it, "a.cancel(); a.playState + cs('width')"), "idle100px");
}
