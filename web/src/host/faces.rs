//! Le interfacce degli elementi: chi eredita da chi, quali elementi le usano, gli attributi che si leggono come
//! proprietà e le funzioni proprie. Gli attributi sono scritti in un testo solo: `nome`, `nome=attributo`, e davanti
//! `?` = c'è o non c'è, `#` = numero intero (`:` e il valore se manca), `%` = numero, `@` = indirizzo, `!` = uno di un
//! elenco (il primo se manca o è sbagliato), `~` = testo o `null` (`aria-…`), `&` = elenco di parole, `=` = costante.
use super::*;
use crate::dom::{Element, Namespace};

/// Costruttore, da chi eredita, elementi, attributi, funzioni.
pub struct Face(pub Def, pub &'static str, pub &'static str, pub &'static str, pub &'static [Def]);

pub fn illegal(it: &mut Interp, _: &Value, _: &[Value]) -> Res {
    let name = it.called();
    it.fail("TypeError", &brief!("Failed to construct '{name}': Illegal constructor"))
}
/// Un'interfaccia che la pagina non può costruire.
const fn f(name: &'static str, up: &'static str, tags: &'static str, attrs: &'static str) -> Face {
    Face(Def(name, 0, illegal), up, tags, attrs, &[])
}
const fn g(name: &'static str, up: &'static str, tags: &'static str, attrs: &'static str, t: &'static [Def]) -> Face {
    Face(Def(name, 0, illegal), up, tags, attrs, t)
}
/// Un elemento: lo costruiscono solo le classi della pagina.
const fn h(name: &'static str, tags: &'static str, attrs: &'static str) -> Face {
    Face(Def(name, 0, node::html_ctor), "HTMLElement", tags, attrs, &[])
}
const fn e(name: &'static str, tags: &'static str, attrs: &'static str, t: &'static [Def]) -> Face {
    Face(Def(name, 0, node::html_ctor), "HTMLElement", tags, attrs, t)
}
const fn s(name: &'static str, up: &'static str, tags: &'static str) -> Face {
    Face(Def(name, 0, illegal), up, tags, "", &[])
}

pub static FACES: &[Face] = &[
    Face(Def("EventTarget", 0, event::target), "", "", "", event::TARGET),
    g("Node", "EventTarget", "", "=ELEMENT_NODE:1 =ATTRIBUTE_NODE:2 =TEXT_NODE:3 =CDATA_SECTION_NODE:4 =PROCESSING_INSTRUCTION_NODE:7 =COMMENT_NODE:8 =DOCUMENT_NODE:9 =DOCUMENT_TYPE_NODE:10 =DOCUMENT_FRAGMENT_NODE:11 \
        =DOCUMENT_POSITION_DISCONNECTED:1 =DOCUMENT_POSITION_PRECEDING:2 =DOCUMENT_POSITION_FOLLOWING:4 =DOCUMENT_POSITION_CONTAINS:8 =DOCUMENT_POSITION_CONTAINED_BY:16 =DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC:32", node::NODE),
    g("CharacterData", "Node", "", "", node::CHARS),
    Face(Def("Text", 0, node::text_ctor), "CharacterData", "", "", node::TEXT),
    Face(Def("Comment", 0, node::comment_ctor), "CharacterData", "", "", &[]),
    f("CDATASection", "Text", "", ""),
    f("ProcessingInstruction", "CharacterData", "", ""),
    g("DocumentType", "Node", "", "", node::DOCTYPE),
    Face(Def("DocumentFragment", 0, node::fragment_ctor), "Node", "", "", node::PARENT),
    f("ShadowRoot", "DocumentFragment", "", ""),
    g("Attr", "Node", "", "", lists::ATTR),
    Face(Def("Document", 0, node::document_ctor), "Node", "", "", node::DOCUMENT),
    f("HTMLDocument", "Document", "", ""),
    f("XMLDocument", "Document", "", ""),
    g("Element", "Node", "", "~role ~ariaAtomic ~ariaAutoComplete ~ariaBusy ~ariaChecked ~ariaColCount ~ariaColIndex ~ariaColSpan ~ariaCurrent ~ariaDescription ~ariaDisabled ~ariaExpanded ~ariaHasPopup ~ariaHidden ~ariaInvalid \
        ~ariaKeyShortcuts ~ariaLabel ~ariaLevel ~ariaLive ~ariaModal ~ariaMultiLine ~ariaMultiSelectable ~ariaOrientation ~ariaPlaceholder ~ariaPosInSet ~ariaPressed ~ariaReadOnly ~ariaRequired ~ariaRoleDescription ~ariaRowCount \
        ~ariaRowIndex ~ariaRowSpan ~ariaSelected ~ariaSetSize ~ariaSort ~ariaValueMax ~ariaValueMin ~ariaValueNow ~ariaValueText id className=class slot &classList=class &part", node::ELEMENT),
    Face(Def("HTMLElement", 0, node::html_ctor), "Element", "article section nav aside header footer main address figure figcaption b i u s em strong small sub sup code kbd samp var mark abbr cite dfn bdi bdo ruby rt rp rb rtc wbr noscript noembed noframes acronym basefont big center dd dt nobr plaintext \
        strike tt hgroup search summary", "title lang !dir:,ltr,rtl,auto ?inert ?autofocus accessKey nonce !inputMode:,none,text,tel,url,email,numeric,decimal,search !enterKeyHint:,enter,done,go,next,previous,search,send autocapitalize", node::HTML),
    e("HTMLAnchorElement", "a", "target download ping rel &relList=rel hreflang type referrerPolicy coords charset name rev shape", url::LINK),
    e("HTMLAreaElement", "area", "alt coords shape target download ping rel &relList=rel referrerPolicy ?noHref", url::LINK),
    e("HTMLMediaElement", "", "@src ~crossOrigin=crossorigin !preload:auto,none,metadata ?autoplay ?loop ?controls ?defaultMuted=muted =HAVE_NOTHING:0 =HAVE_METADATA:1 =HAVE_CURRENT_DATA:2 =HAVE_FUTURE_DATA:3 =HAVE_ENOUGH_DATA:4 =NETWORK_EMPTY:0 \
        =NETWORK_IDLE:1 =NETWORK_LOADING:2 =NETWORK_NO_SOURCE:3", media::MEDIA),
    f("HTMLAudioElement", "HTMLMediaElement", "audio", ""),
    f("HTMLVideoElement", "HTMLMediaElement", "video", "#width #height @poster ?playsInline"),
    h("HTMLBaseElement", "base", "@href target"),
    h("HTMLBodyElement", "body", "text link vLink aLink bgColor background"),
    h("HTMLBRElement", "br", "clear"),
    e("HTMLButtonElement", "button", "?disabled @formAction !formEnctype:,application/x-www-form-urlencoded,multipart/form-data,text/plain !formMethod:,get,post,dialog ?formNoValidate formTarget name !type:submit,reset,button value \
        !popoverTargetAction:toggle,show,hide", form::BUTTON),
    e("HTMLCanvasElement", "canvas", "", canvas::ELEMENT),
    g("CanvasRenderingContext2D", "", "", "", canvas::CONTEXT),
    g("CanvasGradient", "", "", "", canvas::GRADIENT),
    g("CanvasPattern", "", "", "", canvas::PATTERN),
    g("TextMetrics", "", "", "", canvas::METRICS),
    Face(Def("Path2D", 0, canvas::path_ctor), "", "", "", canvas::PATH2D),
    h("HTMLDataElement", "data", "value"),
    e("HTMLDataListElement", "datalist", "", form::DATALIST),
    h("HTMLDetailsElement", "details", "?open name"),
    e("HTMLDialogElement", "dialog", "?open", form::DIALOG),
    h("HTMLDirectoryElement", "dir", "?compact"),
    h("HTMLDivElement", "div", "align"),
    h("HTMLDListElement", "dl", "?compact"),
    h("HTMLEmbedElement", "embed", "@src type width height align name"),
    e("HTMLFieldSetElement", "fieldset", "?disabled name", form::FIELDSET),
    h("HTMLFontElement", "font", "color face size"),
    e("HTMLFormElement", "form", "acceptCharset=accept-charset !autocomplete:on,off !enctype:application/x-www-form-urlencoded,multipart/form-data,text/plain !encoding=enctype:application/x-www-form-urlencoded,multipart/form-data,text/plain \
        !method:get,post,dialog name ?noValidate target rel &relList=rel", form::FORM),
    h("HTMLFrameElement", "frame", "name scrolling @src frameBorder longDesc ?noResize"),
    h("HTMLFrameSetElement", "frameset", "cols rows"),
    h("HTMLHeadElement", "head", ""),
    h("HTMLHeadingElement", "h1 h2 h3 h4 h5 h6", "align"),
    h("HTMLHRElement", "hr", "align color ?noShade size width"),
    h("HTMLHtmlElement", "html", "version"),
    e("HTMLIFrameElement", "iframe", "@src srcdoc name &sandbox allow ?allowFullscreen width height referrerPolicy !loading:eager,lazy align scrolling frameBorder marginHeight marginWidth", form::FRAME),
    e("HTMLImageElement", "img", "alt @src srcset sizes ~crossOrigin=crossorigin useMap ?isMap referrerPolicy !decoding:auto,sync,async !loading:eager,lazy !fetchPriority:auto,high,low name align border #hspace #vspace @longDesc @lowsrc", form::IMAGE),
    e("HTMLInputElement", "input", "accept alt autocomplete ?defaultChecked=checked dirName ?disabled @formAction !formEnctype:,application/x-www-form-urlencoded,multipart/form-data,text/plain !formMethod:,get,post,dialog ?formNoValidate \
        formTarget #height max #maxLength:-1 min #minLength:-1 ?multiple name pattern placeholder ?readOnly ?required #size:20 @src step \
        !type:text,hidden,search,tel,url,email,password,date,month,week,time,datetime-local,number,range,color,checkbox,radio,file,submit,image,reset,button defaultValue=value #width align useMap", form::INPUT),
    e("HTMLLabelElement", "label", "htmlFor=for", form::LABEL),
    e("HTMLLegendElement", "legend", "align", form::OWNED),
    h("HTMLLIElement", "li", "#value type"),
    e("HTMLLinkElement", "link", "@href ~crossOrigin=crossorigin rel &relList=rel as media integrity hreflang type &sizes imageSrcset imageSizes referrerPolicy ?disabled !fetchPriority:auto,high,low charset rev target", style::SHEET),
    h("HTMLMapElement", "map", "name"),
    h("HTMLMarqueeElement", "marquee", "behavior bgColor direction height width"),
    h("HTMLMenuElement", "menu", "?compact"),
    h("HTMLMetaElement", "meta", "name httpEquiv=http-equiv content media scheme"),
    e("HTMLMeterElement", "meter", "", form::METER),
    h("HTMLModElement", "ins del", "@cite dateTime"),
    e("HTMLObjectElement", "object", "@data type name useMap width height align code codeBase", form::OWNED),
    h("HTMLOListElement", "ol", "?reversed #start:1 type ?compact"),
    h("HTMLOptGroupElement", "optgroup", "?disabled label"),
    e("HTMLOptionElement", "option", "?disabled ?defaultSelected=selected", form::OPTION),
    e("HTMLOutputElement", "output", "&htmlFor=for name", form::OUTPUT),
    h("HTMLParagraphElement", "p", "align"),
    h("HTMLParamElement", "param", "name value type valueType"),
    h("HTMLPictureElement", "picture", ""),
    h("HTMLPreElement", "pre listing xmp", "#width"),
    e("HTMLProgressElement", "progress", "%max:1", form::PROGRESS),
    h("HTMLQuoteElement", "blockquote q", "@cite"),
    e("HTMLScriptElement", "script", "@src type ?noModule ?defer ~crossOrigin=crossorigin integrity referrerPolicy charset event htmlFor=for !fetchPriority:auto,high,low", node::SCRIPT),
    e("HTMLSelectElement", "select", "autocomplete ?disabled ?multiple name ?required #size", form::SELECT),
    e("HTMLSlotElement", "slot", "name", node::SLOT),
    h("HTMLSourceElement", "source", "@src type srcset sizes media #width #height"),
    h("HTMLSpanElement", "span", ""),
    e("HTMLStyleElement", "style", "media type", style::SHEET),
    e("HTMLTableElement", "table", "align bgColor border cellPadding cellSpacing frame rules summary width", form::TABLE),
    h("HTMLTableCaptionElement", "caption", "align"),
    e("HTMLTableCellElement", "td th", "#colSpan:1 #rowSpan:1 headers abbr scope align axis bgColor height width vAlign ?noWrap", form::CELL),
    h("HTMLTableColElement", "col colgroup", "#span:1 align width vAlign"),
    e("HTMLTableRowElement", "tr", "align bgColor vAlign", form::ROW),
    e("HTMLTableSectionElement", "thead tbody tfoot", "align vAlign", form::SECTION),
    e("HTMLTemplateElement", "template", "shadowRootMode", node::TEMPLATE),
    e("HTMLTextAreaElement", "textarea", "autocomplete #cols:20 dirName ?disabled #maxLength:-1 #minLength:-1 name placeholder ?readOnly ?required #rows:2 wrap", form::TEXTAREA),
    h("HTMLTimeElement", "time", "dateTime"),
    e("HTMLTitleElement", "title", "", node::TITLE),
    h("HTMLTrackElement", "track", "?default !kind:subtitles,captions,descriptions,chapters,metadata label @src srclang"),
    h("HTMLUListElement", "ul", "?compact type"),
    f("HTMLUnknownElement", "HTMLElement", "", ""),
    g("SVGElement", "Element", "", "nonce ?autofocus", node::SVG),
    s("SVGGraphicsElement", "SVGElement", ""),
    s("SVGGeometryElement", "SVGGraphicsElement", ""),
    g("SVGSVGElement", "SVGGraphicsElement", "svg", "", node::SVG_ROOT),
    s("SVGGElement", "SVGGraphicsElement", "g"),
    s("SVGDefsElement", "SVGGraphicsElement", "defs"),
    s("SVGSymbolElement", "SVGGraphicsElement", "symbol"),
    s("SVGUseElement", "SVGGraphicsElement", "use"),
    s("SVGImageElement", "SVGGraphicsElement", "image"),
    s("SVGForeignObjectElement", "SVGGraphicsElement", "foreignObject"),
    s("SVGAElement", "SVGGraphicsElement", "a"),
    s("SVGSwitchElement", "SVGGraphicsElement", "switch"),
    s("SVGPathElement", "SVGGeometryElement", "path"),
    s("SVGRectElement", "SVGGeometryElement", "rect"),
    s("SVGCircleElement", "SVGGeometryElement", "circle"),
    s("SVGEllipseElement", "SVGGeometryElement", "ellipse"),
    s("SVGLineElement", "SVGGeometryElement", "line"),
    s("SVGPolylineElement", "SVGGeometryElement", "polyline"),
    s("SVGPolygonElement", "SVGGeometryElement", "polygon"),
    s("SVGTextContentElement", "SVGGraphicsElement", ""),
    s("SVGTextElement", "SVGTextContentElement", "text"),
    s("SVGTSpanElement", "SVGTextContentElement", "tspan"),
    s("SVGTextPathElement", "SVGTextContentElement", "textPath"),
    s("SVGGradientElement", "SVGElement", ""),
    s("SVGLinearGradientElement", "SVGGradientElement", "linearGradient"),
    s("SVGRadialGradientElement", "SVGGradientElement", "radialGradient"),
    s("SVGStopElement", "SVGElement", "stop"),
    s("SVGPatternElement", "SVGElement", "pattern"),
    s("SVGMaskElement", "SVGElement", "mask"),
    s("SVGClipPathElement", "SVGElement", "clipPath"),
    s("SVGMarkerElement", "SVGElement", "marker"),
    s("SVGFilterElement", "SVGElement", "filter"),
    s("SVGStyleElement", "SVGElement", "style"),
    s("SVGScriptElement", "SVGElement", "script"),
    s("SVGTitleElement", "SVGElement", "title"),
    s("SVGDescElement", "SVGElement", "desc"),
    s("SVGAnimationElement", "SVGElement", ""),
    s("SVGAnimateElement", "SVGAnimationElement", "animate"),
    s("SVGAnimateTransformElement", "SVGAnimationElement", "animateTransform"),
    g("MathMLElement", "Element", "math mi mn mo mrow mfrac msup msub msubsup msqrt mroot mtext munder mover munderover mtable mtr mtd mspace mstyle", "", node::HTML),
    g("NodeList", "", "", "", lists::NODES),
    g("HTMLCollection", "", "", "", lists::ELEMENTS),
    g("HTMLAllCollection", "", "", "", lists::ALL_NODES),
    g("HTMLOptionsCollection", "HTMLCollection", "", "", form::OPTIONS),
    g("HTMLFormControlsCollection", "HTMLCollection", "", "", &[]),
    g("RadioNodeList", "NodeList", "", "", form::RADIOS),
    g("DOMTokenList", "", "", "", lists::TOKENS),
    g("DOMStringMap", "", "", "", &[]),
    g("NamedNodeMap", "", "", "", lists::ATTRS),
    g("CSSStyleDeclaration", "", "", "", style::STYLE),
    g("Storage", "", "", "", storage::STORE),
    Face(Def("URL", 1, url::ctor), "", "", "", url::URL),
    g("Location", "", "", "", url::LOCATION),
    Face(Def("MutationObserver", 1, node::watcher), "", "", "", node::WATCHER),
    g("MutationRecord", "", "", "", &[]),
    g("Window", "EventTarget", "", "", &[]),
];

/// L'interfaccia di un elemento.
pub fn of(e: &Element) -> &'static str {
    let up = match e.ns {
        Namespace::Html => "HTML",
        Namespace::Svg => "SVG",
        Namespace::MathMl => "Math",
    };
    let known = FACES.iter().find(|f| f.0 .0.starts_with(up) && f.2.split_ascii_whitespace().any(|t| t == e.name)).map(|f| f.0 .0);
    known.unwrap_or(match e.ns {
        Namespace::Html if e.name.contains('-') => "HTMLElement",
        Namespace::Html => "HTMLUnknownElement",
        Namespace::Svg => "SVGElement",
        Namespace::MathMl => "MathMLElement",
    })
}

// ── Attributi come proprietà ──────────────────────────────────────────────────────────────────

/// Mette su un prototipo le proprietà descritte dal testo `t`.
pub fn reflect(it: &mut Interp, p: O, c: O, t: &'static str) {
    for w in t.split_ascii_whitespace() {
        let kind = w.as_bytes()[0];
        let w = if kind.is_ascii_alphabetic() { w } else { &w[1..] };
        let (w, more) = w.split_once(':').unwrap_or((w, ""));
        if kind == b'=' {
            let n = Value::Int(more.parse().unwrap_or(0));
            it.set_raw(p, w, n.clone(), E);
            it.set_raw(c, w, n, E);
            continue;
        }
        let (name, attr) = w.split_once('=').map_or_else(|| (w, if let Some(a) = w.strip_prefix("aria") { alloc::format!("aria-{}", a.to_ascii_lowercase()) } else { w.to_ascii_lowercase() }), |(n, a)| (n, a.to_string()));
        let more = match kind {
            b'#' | b'%' => Value::num(more.parse().unwrap_or(0.0)),
            _ => more.into(),
        };
        let v = alloc::vec![Value::Int(kind as i32), attr.as_str().into(), more];
        let read = it.new_clos(&alloc::format!("get {name}"), 0, read, v.clone());
        let write = it.new_clos(&alloc::format!("set {name}"), 1, write, v);
        it.set_raw(p, name, Value::Acc(Some(read), Some(write)), E | C);
    }
}
/// Il valore di un elenco chiuso: quello scritto, se c'è nell'elenco, altrimenti il primo.
pub fn one_of<'a>(v: Option<&str>, all: &'a str) -> &'a str {
    let mut it = all.split(',');
    let first = it.next().unwrap_or("");
    v.and_then(|v| all.split(',').find(|x| x.eq_ignore_ascii_case(v.trim()))).unwrap_or(first)
}
/// Le regole dei numeri interi negli attributi: spazi, segno, cifre, il resto non conta.
pub fn int(v: &str) -> Option<i32> {
    let v = v.trim_start();
    let n = v.strip_prefix(['-', '+']).unwrap_or(v);
    let end = n.find(|c: char| !c.is_ascii_digit()).unwrap_or(n.len());
    let x: i32 = n[..end].parse().ok()?;
    Some(if v.starts_with('-') { -x } else { x })
}
fn read(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let n = it.el(t)?;
    let (kind, name, more) = (it.bound(0), it.bound(1), it.bound(2));
    let (Value::Int(kind), Value::Str(name)) = (kind, name) else { return Ok(Value::Undef) };
    if kind as u8 == b'&' {
        let Some(key) = lists::LISTS.iter().find(|k| **k == name.as_str()) else { return Ok(Value::Null) };
        let o = it.wrap(n);
        return Ok(it.once(o, key, |it| it.new_ex("DOMTokenList", Ex::Tokens(n, key)).into()));
    }
    let v = it.host.doc.element(n).and_then(|e| e.attr(name.as_str()));
    Ok(match kind as u8 {
        b'?' => v.is_some().into(),
        b'#' => v.and_then(int).map_or(more, Value::Int),
        b'%' => v.map(str_num).filter(|n| n.is_finite()).map_or(more, Value::num),
        b'@' => match v.map(|v| v.trim().to_string()) {
            Some(v) => it.host.resolve(&v).map_or(v, |u| u.as_string()).into(),
            None => "".into(),
        },
        b'!' => one_of(v, more.str().map_or("", |m| m.as_str())).into(),
        b'~' => v.map_or(Value::Null, Value::from),
        _ => v.unwrap_or("").into(),
    })
}
fn write(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let n = it.el(t)?;
    let (Value::Int(kind), Value::Str(name)) = (it.bound(0), it.bound(1)) else { return Ok(Value::Undef) };
    let v = match kind as u8 {
        b'?' => truthy(arg(a, 0)).then(|| "".into()),
        b'~' if arg(a, 0).is_nil() => None,
        b'#' => Some(num_str(to_i32(it.to_num(arg(a, 0))?) as f64).as_str().into()),
        b'%' => Some(num_str(it.to_num(arg(a, 0))?).as_str().into()),
        _ => Some(it.arg_str(a, 0)?),
    };
    it.set_attr(n, name.as_str(), v.as_ref().map(|v| v.as_str()));
    it.react()?;
    Ok(Value::Undef)
}
