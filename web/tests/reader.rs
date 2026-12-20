use web::reader::reader_html;

#[test]
fn estrae_l_articolo_e_scarta_il_contorno() {
    let long = "Questo è un paragrafo abbastanza lungo, con virgole, per essere considerato testo vero dell'articolo. ".repeat(3);
    let html = format!(
        "<title>Titolo</title><body><nav><a href=/a>Home</a><a href=/b>Altro</a></nav><div class=sidebar><p>{long}</p></div>\
         <div id=c><p>{long}</p><p>{long}</p><img src=/f.png alt=foto><script>evil()</script><p>Fine <a href=/x>link</a> <b>b</b></p></div>\
         <div class=comments><p>{long}</p></div><footer>© tutti</footer>"
    );
    let r = reader_html(&web::html::parse(&html)).unwrap();
    assert!(r.starts_with("<title>Titolo</title><body><h1>Titolo</h1>"), "{r}");
    assert!(r.contains("<img src=\"/f.png\" alt=\"foto\">") && r.contains("<a href=\"/x\">link</a>") && r.contains("<b>b</b>"), "{r}");
    assert!(!r.contains("evil") && !r.contains("Home") && !r.contains("©"), "{r}");
    assert_eq!(r.matches("<p>").count(), 3, "{r}");
}

#[test]
fn pagina_senza_testo_non_ha_lettura() {
    assert!(reader_html(&web::html::parse("<body><div><a href=/a>uno</a> <a href=/b>due</a></div>")).is_none());
}

#[test]
fn colore_del_sito() {
    let d = web::html::parse(r##"<head><meta name="Theme-Color" content="#102139"></head>"##);
    assert_eq!(d.theme_color(), Some(0xFF10_2139));
    assert_eq!(web::html::parse(r##"<meta name="theme-color" content="#f80">"##).theme_color(), Some(0xFFFF_8800));
    assert_eq!(web::html::parse("<meta name=description content=x>").theme_color(), None);
}
