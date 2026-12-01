//! Costruzione dell'albero HTML5: casi nel formato di html5lib-tests/tree-construction,
//! scritti a mano ispirandosi a tests1.dat, adoption01.dat, tables01.dat, tests_innerHTML,
//! svg.dat, math.dat, template.dat. L'atteso è l'albero che producono i browser.

use web::dom::QuirksMode;
use web::html::parse;

fn check(input: &str, want: &str) {
    let doc = parse(input);
    let got = doc.dump();
    let want: String = want.lines().map(|l| l.trim_start()).filter(|l| !l.is_empty()).map(|l| format!("{l}\n")).collect();
    assert_eq!(got, want, "\ninput: {input:?}\n--- ottenuto ---\n{got}--- atteso ---\n{want}");
}

#[test]
fn implied_html_head_body() {
    check("Test", r#"
        | <html>
        |   <head>
        |   <body>
        |     "Test"
    "#);
    check("<!DOCTYPE html><p>One<p>Two", r#"
        | <!DOCTYPE html>
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       "One"
        |     <p>
        |       "Two"
    "#);
    check("<title>T &amp; <b></title><p>x", r#"
        | <html>
        |   <head>
        |     <title>
        |       "T & <b>"
        |   <body>
        |     <p>
        |       "x"
    "#);
}

#[test]
fn comments_and_whitespace_placement() {
    check("<!--a--><html> <!--b--><head></head> <body>x</body></html><!--c-->", r#"
        | <!-- a -->
        | <html>
        |   <!-- b -->
        |   <head>
        |   " "
        |   <body>
        |     "x"
        | <!-- c -->
    "#);
}

#[test]
fn misnested_formatting_adoption_agency() {
    // adoption01.dat #1
    check("<a><p></a></p>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <a>
        |     <p>
        |       <a>
    "#);
    // tests1.dat: <b><i></b></i> si risolve senza spostamenti
    check("<b>1<p>2</b>3</p>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <b>
        |       "1"
        |     <p>
        |       <b>
        |         "2"
        |       "3"
    "#);
    check("<a>1<a>2", r#"
        | <html>
        |   <head>
        |   <body>
        |     <a>
        |       "1"
        |     <a>
        |       "2"
    "#);
    check("<b><i>a</b>b</i>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <b>
        |       <i>
        |         "a"
        |     <i>
        |       "b"
    "#);
    // Esempio della specifica, §13.2.10.1 "Misnested tags".
    check("<p>1<b>2<i>3</b>4</i>5</p>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       "1"
        |       <b>
        |         "2"
        |         <i>
        |           "3"
        |       <i>
        |         "4"
        |       "5"
    "#);
    check("<p><b><div>x</b>y</div>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       <b>
        |     <div>
        |       <b>
        |         "x"
        |       "y"
    "#);
}

#[test]
fn noahs_ark_limits_reconstruction() {
    check("<p><b><b><b><b>x</p>y", r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       <b>
        |         <b>
        |           <b>
        |             <b>
        |               "x"
        |     <b>
        |       <b>
        |         <b>
        |           "y"
    "#);
}

#[test]
fn implied_end_tags_lists_headings() {
    check("<ul><li>a<li>b</ul><dl><dt>t<dd>d</dl>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <ul>
        |       <li>
        |         "a"
        |       <li>
        |         "b"
        |     <dl>
        |       <dt>
        |         "t"
        |       <dd>
        |         "d"
    "#);
    check("<h1>a<h2>b</h1>c", r#"
        | <html>
        |   <head>
        |   <body>
        |     <h1>
        |       "a"
        |     <h2>
        |       "b"
        |     "c"
    "#);
    check("<body></p>x", r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |     "x"
    "#);
    check("<pre>\nx</pre><textarea>\n\ny</textarea>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <pre>
        |       "x"
        |     <textarea>
        |       "
        y"
    "#);
}

#[test]
fn tables_and_foster_parenting() {
    check("<table><tr><td>1</td></tr></table>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       <tbody>
        |         <tr>
        |           <td>
        |             "1"
    "#);
    // tables01.dat: testo e tag fuori posto finiscono prima della tabella
    check("<table>a<b>b</b><tr><td>c</table>", r#"
        | <html>
        |   <head>
        |   <body>
        |     "a"
        |     <b>
        |       "b"
        |     <table>
        |       <tbody>
        |         <tr>
        |           <td>
        |             "c"
    "#);
    check("<table><caption>x<td>y", r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       <caption>
        |         "x"
        |       <tbody>
        |         <tr>
        |           <td>
        |             "y"
    "#);
    check("<table><col><tr>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       <colgroup>
        |         <col>
        |       <tbody>
        |         <tr>
    "#);
    check("<table> <input type=hidden> </table>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       " "
        |       <input>
        |         type="hidden"
        |       " "
    "#);
    check("<!DOCTYPE html><p>a<table>b", r#"
        | <!DOCTYPE html>
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       "a"
        |     "b"
        |     <table>
    "#);
}

#[test]
fn select_and_options() {
    check("<select><option>a<option>b<optgroup><option>c</select>d", r#"
        | <html>
        |   <head>
        |   <body>
        |     <select>
        |       <option>
        |         "a"
        |       <option>
        |         "b"
        |       <optgroup>
        |         <option>
        |           "c"
        |     "d"
    "#);
    check("<table><tr><td><select><td>x", r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       <tbody>
        |         <tr>
        |           <td>
        |             <select>
        |           <td>
        |             "x"
    "#);
}

#[test]
fn head_elements_and_noscript() {
    check("<meta charset=utf-8><style>p{}</style><script>a<b</script><noscript><link></noscript>", r#"
        | <html>
        |   <head>
        |     <meta>
        |       charset="utf-8"
        |     <style>
        |       "p{}"
        |     <script>
        |       "a<b"
        |     <noscript>
        |       <link>
        |   <body>
    "#);
    check("<head></head><style>x</style>", r#"
        | <html>
        |   <head>
        |     <style>
        |       "x"
        |   <body>
    "#);
}

#[test]
fn foreign_content_svg_and_math() {
    check("<svg viewbox='0 0 1 1'><foreignobject><p>x</p></foreignobject><lineargradient/></svg>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <svg svg>
        |       viewBox="0 0 1 1"
        |       <svg foreignObject>
        |         <p>
        |           "x"
        |       <svg linearGradient>
    "#);
    check("<math><mi>x</mi><p>y", r#"
        | <html>
        |   <head>
        |   <body>
        |     <math math>
        |       <math mi>
        |         "x"
        |     <p>
        |       "y"
    "#);
    check("<svg><![CDATA[a<b]]></svg>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <svg svg>
        |       "a<b"
    "#);
    check("<svg><a xlink:href='#x'/></svg>", r##"
        | <html>
        |   <head>
        |   <body>
        |     <svg svg>
        |       <svg a>
        |         xlink href="#x"
    "##);
}

#[test]
fn template_contents() {
    check("<template><tr><td>x</td></tr></template>", r#"
        | <html>
        |   <head>
        |     <template>
        |       content
        |         <tr>
        |           <td>
        |             "x"
        |   <body>
    "#);
}

#[test]
fn frameset() {
    check("<frameset><frame></frameset>", r#"
        | <html>
        |   <head>
        |   <frameset>
        |     <frame>
    "#);
}

#[test]
fn quirks_mode_from_doctype() {
    assert_eq!(parse("<!DOCTYPE html>").quirks, QuirksMode::NoQuirks);
    assert_eq!(parse("<p>senza doctype").quirks, QuirksMode::Quirks);
    assert_eq!(parse("<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">").quirks, QuirksMode::Quirks);
    assert_eq!(
        parse("<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\" \"http://www.w3.org/TR/html4/loose.dtd\">").quirks,
        QuirksMode::LimitedQuirks
    );
    assert_eq!(parse("<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"x\">").quirks, QuirksMode::NoQuirks);
    // In quirks <table> non chiude <p> e il testo adottato si unisce a quello precedente.
    check("<p>a<table>b", r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       "ab"
        |       <table>
    "#);
    check("<p><table>", r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       <table>
    "#);
}

#[test]
fn body_attrs_merge_and_title() {
    let doc = parse("<body a=1><body a=2 b=3><title>  Ciao \n mondo </title>");
    let body = doc.find("body").unwrap();
    let e = doc.element(body).unwrap();
    assert_eq!(e.attr("a"), Some("1"));
    assert_eq!(e.attr("b"), Some("3"));
    assert_eq!(doc.title().as_deref(), Some("Ciao mondo"));
}

#[test]
fn garbage_never_panics() {
    let pieces = ["<", ">", "</", "<table>", "<td>", "<tr>", "<b>", "</b>", "<a>", "</a>", "<p>", "</p>", "<svg>",
        "<math>", "<select>", "<option>", "<template>", "</template>", "<frameset>", "x", "&amp", "<!--", "-->",
        "<![CDATA[", "<script>", "</script>", "<caption>", "<col>", "<html>", "<body>", "</body>", "<head>",
        "<foreignObject>", "<mi>", "<li>", "<h1>", "<nobr>", "<textarea>", "<plaintext>", "<form>", "</form>"];
    let mut seed: u32 = 12345;
    for _ in 0..400 {
        let mut s = String::new();
        for _ in 0..30 {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            s.push_str(pieces[(seed >> 16) as usize % pieces.len()]);
        }
        let doc = parse(&s);
        assert!(!doc.dump().is_empty() || s.is_empty());
    }
}
