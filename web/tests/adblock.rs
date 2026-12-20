use web::adblock::{Blocker, Kind, Verdict};
use web::url::Url;

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}
fn blocked(b: &mut Blocker, url: &str, page: &str, k: Kind) -> bool {
    matches!(b.check(&u(url), page, k), Verdict::Block(_))
}

#[test]
fn host_anchor_e_terza_parte() {
    let mut b = Blocker::new();
    b.extend("||ads.example.com^$third-party\n");
    assert!(blocked(&mut b, "https://ads.example.com/x.js", "news.org", Kind::Script));
    assert!(blocked(&mut b, "https://sub.ads.example.com/x.js", "news.org", Kind::Script));
    // stessa casa: non è terza parte
    assert!(!blocked(&mut b, "https://ads.example.com/x.js", "example.com", Kind::Script));
    assert!(!blocked(&mut b, "https://notads.example.com/x.js", "news.org", Kind::Script));
    assert_eq!(b.blocked, 2);
}

#[test]
fn jolly_separatore_e_tipo() {
    let mut b = Blocker::new();
    b.extend("/banner/*/img^\n||cdn.x.net/track.js$script\n");
    assert!(blocked(&mut b, "https://a.org/banner/300/img?x=1", "a.org", Kind::Image));
    assert!(!blocked(&mut b, "https://a.org/banner/300/imgs", "a.org", Kind::Image));
    assert!(blocked(&mut b, "https://cdn.x.net/track.js", "a.org", Kind::Script));
    assert!(!blocked(&mut b, "https://cdn.x.net/track.js", "a.org", Kind::Image));
}

#[test]
fn eccezioni_e_domini() {
    let mut b = Blocker::new();
    b.extend("||t.com^\n@@||t.com/ok.js\n||only.com^$domain=a.org\n");
    assert!(blocked(&mut b, "https://t.com/bad.js", "z.org", Kind::Script));
    assert!(!blocked(&mut b, "https://t.com/ok.js", "z.org", Kind::Script));
    assert!(blocked(&mut b, "https://only.com/a", "a.org", Kind::Image));
    assert!(!blocked(&mut b, "https://only.com/a", "b.org", Kind::Image));
}

#[test]
fn estetici_e_predefinite() {
    let mut b = Blocker::new();
    b.extend("##.ad\nsite.org##.promo\nsite.org#@#.ad\n");
    let c = b.cosmetic_css("other.org");
    assert!(c.contains(".ad{display:none!important}") && !c.contains(".promo"));
    let c = b.cosmetic_css("site.org");
    assert!(c.contains(".promo") && !c.contains(".ad{"));
    let mut d = Blocker::with_defaults();
    assert!(d.len() > 10);
    assert!(blocked(&mut d, "https://securepubads.g.doubleclick.net/x", "a.org", Kind::Script));
    assert!(!blocked(&mut d, "https://a.org/index.html", "a.org", Kind::Document));
}
