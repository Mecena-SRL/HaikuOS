(function(){
var W=globalThis,EP=Object.getPrototypeOf(document);
function d(o,m){for(var k in m)Object.defineProperty(o,k,{value:m[k],writable:true,configurable:true})}
function g(o,k,get,set){Object.defineProperty(o,k,{get:get,set:set,configurable:true})}
function nodes(a){var r=[];for(var i=0;i<a.length;i++){var x=a[i];r.push(x!==null&&typeof x==="object"?x:document.createTextNode(String(x)))}return r}
function frag(a){var f=document.createDocumentFragment(),n=nodes(a);for(var i=0;i<n.length;i++)f.appendChild(n[i]);return f}
// costruttori: tutti i nodi condividono un prototipo, quindi `instanceof` vale per ognuno
var names=["Node","Element","HTMLElement","SVGElement","Document","HTMLDocument","DocumentFragment","Text","Comment","CharacterData","ShadowRoot",
"HTMLDivElement","HTMLSpanElement","HTMLAnchorElement","HTMLButtonElement","HTMLInputElement","HTMLFormElement","HTMLImageElement","HTMLScriptElement",
"HTMLLinkElement","HTMLStyleElement","HTMLTemplateElement","HTMLSelectElement","HTMLOptionElement","HTMLTextAreaElement","HTMLLabelElement",
"HTMLIFrameElement","HTMLVideoElement","HTMLMediaElement","HTMLCanvasElement","HTMLBodyElement","HTMLHeadElement","HTMLHtmlElement","HTMLUListElement",
"HTMLLIElement","HTMLParagraphElement","HTMLHeadingElement","HTMLTableElement","HTMLDetailsElement","HTMLDialogElement","HTMLMetaElement","HTMLSlotElement"];
function Illegal(){throw new TypeError("Illegal constructor")}
for(var i=0;i<names.length;i++){var C=function(){throw new TypeError("Illegal constructor")};Object.defineProperty(C,"name",{value:names[i]});C.prototype=EP;W[names[i]]=C}
Node.ELEMENT_NODE=1;Node.TEXT_NODE=3;Node.COMMENT_NODE=8;Node.DOCUMENT_NODE=9;Node.DOCUMENT_FRAGMENT_NODE=11;
d(EP,{ELEMENT_NODE:1,TEXT_NODE:3,COMMENT_NODE:8,DOCUMENT_NODE:9,DOCUMENT_FRAGMENT_NODE:11,
append:function append(){var f=frag(arguments);this.appendChild(f)},
prepend:function prepend(){var f=frag(arguments);this.insertBefore(f,this.firstChild)},
before:function before(){var p=this.parentNode;if(p)p.insertBefore(frag(arguments),this)},
after:function after(){var p=this.parentNode;if(p)p.insertBefore(frag(arguments),this.nextSibling)},
replaceWith:function replaceWith(){var p=this.parentNode;if(!p)return;var f=frag(arguments);p.insertBefore(f,this);if(this.parentNode===p)p.removeChild(this)},
replaceChildren:function replaceChildren(){while(this.firstChild)this.removeChild(this.firstChild);this.appendChild(frag(arguments))},
replaceChild:function replaceChild(n,o){this.insertBefore(n,o);if(o.parentNode===this)this.removeChild(o);return o},
insertAdjacentElement:function insertAdjacentElement(w,el){w=String(w).toLowerCase();var p=this.parentNode;
if(w=="beforebegin"){if(!p)return null;p.insertBefore(el,this)}else if(w=="afterend"){if(!p)return null;p.insertBefore(el,this.nextSibling)}
else if(w=="afterbegin")this.insertBefore(el,this.firstChild);else this.appendChild(el);return el},
insertAdjacentText:function insertAdjacentText(w,t){this.insertAdjacentElement(w,document.createTextNode(t))},
toggleAttribute:function toggleAttribute(n,f){var h=this.hasAttribute(n);if(f===undefined)f=!h;if(f&&!h)this.setAttribute(n,"");else if(!f&&h)this.removeAttribute(n);return f},
hasAttributes:function hasAttributes(){return this.getAttributeNames().length>0},
hasChildNodes:function hasChildNodes(){return this.childNodes.length>0},
getAttributeNS:function getAttributeNS(ns,n){return this.getAttribute(n)},setAttributeNS:function setAttributeNS(ns,n,v){this.setAttribute(n,v)},
removeAttributeNS:function removeAttributeNS(ns,n){this.removeAttribute(n)},hasAttributeNS:function(ns,n){return this.hasAttribute(n)},
getBoundingClientRect:function getBoundingClientRect(){var w=this.isConnected?Math.min(innerWidth,800):0,h=this.isConnected?20:0;return{x:0,y:0,top:0,left:0,width:w,height:h,right:w,bottom:h,toJSON:function(){return this}}},
getClientRects:function getClientRects(){return this.isConnected?[this.getBoundingClientRect()]:[]},
scrollTo:function(){},scrollBy:function(){},scroll:function(){},setPointerCapture:function(){},releasePointerCapture:function(){},hasPointerCapture:function(){return false},
requestFullscreen:function(){return Promise.resolve()},showModal:function(){this.setAttribute("open","")},show:function(){this.setAttribute("open","")},close:function(){this.removeAttribute("open")},
select:function(){},setSelectionRange:function(){},checkValidity:function(){return true},reportValidity:function(){return true},setCustomValidity:function(){},
submit:function(){},reset:function(){},play:function(){return Promise.resolve()},pause:function(){},load:function(){},
animate:function animate(){var a={finished:Promise.resolve(),cancel:function(){},finish:function(){},play:function(){},pause:function(){},onfinish:null};setTimeout(function(){if(a.onfinish)a.onfinish()},0);return a},
getAnimations:function(){return[]},
attachShadow:function attachShadow(){var s=document.createElement("div");s.host=this;this.shadowRoot=s;this.appendChild(s);return s},
getRootNode:function getRootNode(){var n=this;while(n.parentNode)n=n.parentNode;return n},
isEqualNode:function(o){return o!=null&&this.outerHTML===o.outerHTML},isSameNode:function(o){return this===o},
compareDocumentPosition:function compareDocumentPosition(o){if(this===o)return 0;if(this.contains(o))return 20;if(o.contains(this))return 10;
var a=document.querySelectorAll("*"),i=a.indexOf(this),j=a.indexOf(o);return j>i?4:2},
normalize:function(){},
lookupNamespaceURI:function(){return null},
getElementsByName:function getElementsByName(n){return this.querySelectorAll('[name="'+n+'"]')},
createEvent:function createEvent(){var e=new Event("");e.initEvent=function(t,b,c){this.type=t;this.bubbles=!!b;this.cancelable=!!c};e.initCustomEvent=function(t,b,c,x){this.initEvent(t,b,c);this.detail=x};return e},
createRange:function createRange(){var r={setStart:function(){},setEnd:function(){},selectNode:function(){},selectNodeContents:function(){},collapse:function(){},
createContextualFragment:function(h){var t=document.createElement("template");t.innerHTML=h;var f=document.createDocumentFragment();while(t.firstChild)f.appendChild(t.firstChild);return f},
getBoundingClientRect:function(){return{x:0,y:0,top:0,left:0,width:0,height:0,right:0,bottom:0}},getClientRects:function(){return[]},cloneRange:function(){return r},detach:function(){}};return r},
createTreeWalker:function createTreeWalker(root,show){var l=[root].concat(root.querySelectorAll("*")),i=0;return{root:root,currentNode:root,nextNode:function(){i++;return this.currentNode=l[i]||null}}},
importNode:function importNode(n,deep){return n.cloneNode(deep)},adoptNode:function(n){return n},
hasFocus:function(){return true},execCommand:function(){return false},
getSelection:function(){return W.getSelection()},
elementFromPoint:function(){return null},elementsFromPoint:function(){return[]},
open:function(){return this},close:function(){},
write:function write(){var s="";for(var i=0;i<arguments.length;i++)s+=arguments[i];var sc=document.currentScript;if(sc&&sc.parentNode)sc.insertAdjacentHTML("afterend",s);else if(document.body)document.body.insertAdjacentHTML("beforeend",s)},
writeln:function writeln(s){this.write(s+"\n")}
});
var zero=function(){return 0};
var geo={offsetWidth:function(){return this.isConnected?Math.min(innerWidth,800):0},offsetHeight:function(){return this.isConnected?20:0},clientWidth:function(){return this.nodeType==9?innerWidth:this.isConnected?Math.min(innerWidth,800):0},
clientHeight:function(){return this.nodeType==9||this.localName=="html"?innerHeight:this.isConnected?20:0},scrollWidth:function(){return this.clientWidth},scrollHeight:function(){return this.clientHeight},
offsetTop:zero,offsetLeft:zero,clientTop:zero,clientLeft:zero,offsetParent:function(){return this.isConnected?document.body:null}};
for(var k in geo)g(EP,k,geo[k],function(){});
var st={};g(EP,"scrollTop",function(){return 0},function(){});g(EP,"scrollLeft",function(){return 0},function(){});
g(EP,"ownerDocument",function(){return this.nodeType==9?null:document});
g(EP,"namespaceURI",function(){return this.nodeType==1?(this.closest("svg")?"http://www.w3.org/2000/svg":"http://www.w3.org/1999/xhtml"):null});
g(EP,"nodeName",function(){var t=this.nodeType;return t==1?this.tagName:t==3?"#text":t==8?"#comment":t==9?"#document":"#document-fragment"});
g(EP,"tabIndex",function(){var v=this.getAttribute("tabindex");return v==null?(/^(A|BUTTON|INPUT|SELECT|TEXTAREA)$/.test(this.tagName)?0:-1):Number(v)},function(v){this.setAttribute("tabindex",v)});
g(EP,"draggable",function(){return this.getAttribute("draggable")=="true"},function(v){this.setAttribute("draggable",String(!!v))});
g(EP,"ariaHidden",function(){return this.getAttribute("aria-hidden")},function(v){this.setAttribute("aria-hidden",v)});
g(EP,"ariaExpanded",function(){return this.getAttribute("aria-expanded")},function(v){this.setAttribute("aria-expanded",v)});
g(EP,"role",function(){return this.getAttribute("role")},function(v){this.setAttribute("role",v)});
g(EP,"slot",function(){return this.getAttribute("slot")||""},function(v){this.setAttribute("slot",v)});
g(EP,"dir",function(){return this.getAttribute("dir")||""},function(v){this.setAttribute("dir",v)});
g(EP,"open",function(){return this.hasAttribute("open")},function(v){this.toggleAttribute("open",!!v)});
g(EP,"defaultView",function(){return this.nodeType==9?W:undefined});
g(EP,"textLength",function(){return String(this.value).length});
g(EP,"origin",function(){return this.nodeType==1?new URL(this.href||"",document.baseURI).origin:location.origin});
var urlp=["protocol","host","hostname","port","pathname","search","hash"];
urlp.forEach(function(k){g(EP,k,function(){if(this.nodeType!=1)return undefined;var h=this.getAttribute("href");if(h==null)return"";try{return new URL(h,document.baseURI)[k]}catch(e){return""}})});
var ce=null;g(EP,"currentScript",function(){return this.nodeType==9?W.__cs||null:undefined});
g(EP,"activeElement",function(){return this.nodeType==9?(W.__focus||this.body):undefined});
g(EP,"visibilityState",function(){return"visible"});g(EP,"hidden",function(){return this.nodeType==9?false:this.hasAttribute("hidden")},function(v){if(v)this.setAttribute("hidden","");else this.removeAttribute("hidden")});
g(EP,"characterSet",function(){return"UTF-8"});g(EP,"charset",function(){return"UTF-8"});g(EP,"compatMode",function(){return"CSS1Compat"});
g(EP,"contentType",function(){return"text/html"});
g(EP,"referrer",function(){return""});g(EP,"domain",function(){return location.hostname});g(EP,"URL",function(){return location.href});
g(EP,"documentURI",function(){return location.href});g(EP,"baseURI",function(){var b=document.querySelector("base[href]");return b?new URL(b.getAttribute("href"),location.href).href:location.href});
g(EP,"location",function(){return this.nodeType==9?location:undefined},function(v){if(this.nodeType==9)location.href=v});
g(EP,"scrollingElement",function(){return this.documentElement});
g(EP,"fonts",function(){return{ready:Promise.resolve(),add:function(){},check:function(){return true},load:function(){return Promise.resolve([])},forEach:function(){},addEventListener:function(){}}});
g(EP,"forms",function(){return this.querySelectorAll("form")});g(EP,"images",function(){return this.querySelectorAll("img")});
g(EP,"links",function(){return this.querySelectorAll("a[href]")});g(EP,"scripts",function(){return this.querySelectorAll("script")});
g(EP,"styleSheets",function(){return[]});g(EP,"adoptedStyleSheets",function(){return[]},function(){});
g(EP,"elements",function(){return this.querySelectorAll("input,select,textarea,button")});
g(EP,"labels",function(){return[]});g(EP,"validity",function(){return{valid:true}});
g(EP,"options",function(){return this.querySelectorAll("option")});
g(EP,"selectedIndex",function(){var o=this.querySelectorAll("option");for(var i=0;i<o.length;i++)if(o[i].selected)return i;return o.length?0:-1});
g(EP,"naturalWidth",function(){return Number(this.getAttribute("width"))||0});g(EP,"naturalHeight",function(){return Number(this.getAttribute("height"))||0});
g(EP,"complete",function(){return true});
g(EP,"width",function(){return Number(this.getAttribute("width"))||0},function(v){this.setAttribute("width",v)});
g(EP,"height",function(){return Number(this.getAttribute("height"))||0},function(v){this.setAttribute("height",v)});
var ck="";g(EP,"cookie",function(){return this.nodeType==9?ck:undefined},function(v){if(this.nodeType!=9)return;v=String(v).split(";")[0];var k=v.split("=")[0].trim(),a=ck?ck.split("; "):[];
a=a.filter(function(x){return x.split("=")[0]!==k});if(v.indexOf("=")>=0&&v.split("=")[1]!=="")a.push(v.trim());ck=a.join("; ")});
// eventi
function Event(t,o){if(!(this instanceof Event))throw new TypeError("Constructor Event requires 'new'");o=o||{};this.type=String(t);this.bubbles=!!o.bubbles;this.cancelable=!!o.cancelable;this.composed=!!o.composed;
this.defaultPrevented=false;this.timeStamp=performance.now();this.isTrusted=false;this.target=null;this.currentTarget=null;this.eventPhase=0}
d(Event.prototype,{preventDefault:function(){if(this.cancelable!==false)this.defaultPrevented=true},stopPropagation:function(){if(!this.__stop)this.__stop=true},stopImmediatePropagation:function(){this.__stop=1},composedPath:function(){var p=[],n=this.target;while(n){p.push(n);n=n.parentNode}p.push(W);return p}});
Event.NONE=0;Event.CAPTURING_PHASE=1;Event.AT_TARGET=2;Event.BUBBLING_PHASE=3;
W.Event=Event;
function sub(name,keys){var C=function(t,o){Event.call(this,t,o);o=o||{};for(var i=0;i<keys.length;i++)this[keys[i]]=o[keys[i]]!==undefined?o[keys[i]]:(keys[i]=="detail"||keys[i]=="relatedTarget"?null:keys[i]=="key"||keys[i]=="code"?"":0)};
Object.defineProperty(C,"name",{value:name});C.prototype=Object.create(Event.prototype);C.prototype.constructor=C;W[name]=C}
sub("CustomEvent",["detail"]);sub("UIEvent",["detail","view"]);sub("MouseEvent",["clientX","clientY","screenX","screenY","pageX","pageY","button","buttons","relatedTarget","ctrlKey","shiftKey","altKey","metaKey"]);
sub("PointerEvent",["clientX","clientY","pointerId","pointerType","button","buttons"]);sub("KeyboardEvent",["key","code","keyCode","ctrlKey","shiftKey","altKey","metaKey","repeat"]);
sub("FocusEvent",["relatedTarget"]);sub("InputEvent",["data","inputType"]);sub("WheelEvent",["deltaX","deltaY","deltaZ"]);sub("TouchEvent",["touches"]);
sub("ErrorEvent",["message","error","filename","lineno"]);sub("MessageEvent",["data","origin","source"]);sub("PopStateEvent",["state"]);sub("HashChangeEvent",["oldURL","newURL"]);
sub("ProgressEvent",["loaded","total"]);sub("AnimationEvent",["animationName"]);sub("TransitionEvent",["propertyName"]);sub("StorageEvent",["key","newValue","oldValue"]);
sub("SubmitEvent",["submitter"]);sub("PageTransitionEvent",["persisted"]);sub("ClipboardEvent",["clipboardData"]);
// evento fatto dal browser (clic, tasti, load): la classe giusta, `isTrusted`, risale e si può annullare
var evc={click:"MouseEvent",dblclick:"MouseEvent",mousedown:"MouseEvent",mouseup:"MouseEvent",mousemove:"MouseEvent",mouseover:"MouseEvent",mouseout:"MouseEvent",contextmenu:"MouseEvent",pointerdown:"PointerEvent",pointerup:"PointerEvent",pointermove:"PointerEvent",
keydown:"KeyboardEvent",keyup:"KeyboardEvent",keypress:"KeyboardEvent",input:"InputEvent",submit:"SubmitEvent",popstate:"PopStateEvent",hashchange:"HashChangeEvent",wheel:"WheelEvent",focusin:"FocusEvent",focusout:"FocusEvent",focus:"FocusEvent",blur:"FocusEvent"};
W.__mkev=function(t){var nb=/^(load|error|focus|blur|scroll|mouseenter|mouseleave)$/.test(t),e=new W[evc[t]||"Event"](t,{bubbles:!nb,cancelable:!nb&&t!="input"&&t!="change"});e.isTrusted=true;return e};
W.__offOnAbort=function(s,n,t,f,c){s.addEventListener("abort",function(){n.removeEventListener(t,f,c)})};
// EventTarget per oggetti JS (AbortSignal, MediaQueryList, classi che la estendono)
function EventTarget(){}
d(EventTarget.prototype,{addEventListener:function(t,f){if(!f)return;var m=this.__l||(Object.defineProperty(this,"__l",{value:{},writable:true}),this.__l);(m[t]||(m[t]=[])).push(f)},
removeEventListener:function(t,f){var m=this.__l;if(m&&m[t])m[t]=m[t].filter(function(x){return x!==f})},
dispatchEvent:function(e){var m=this.__l,l=m&&m[e.type]?m[e.type].slice():[];try{e.target=e.currentTarget=this}catch(x){}
var h=this["on"+e.type];if(typeof h=="function")l.unshift(h);for(var i=0;i<l.length;i++){try{typeof l[i]=="function"?l[i].call(this,e):l[i].handleEvent(e)}catch(x){console.error("Uncaught "+x)}}return!e.defaultPrevented}});
W.EventTarget=EventTarget;
// osservatori: non osservano niente, tranne IntersectionObserver che dice "visibile" (così il contenuto pigro compare)
function Obs(name,fire){var C=function(cb,o){if(typeof cb!="function")throw new TypeError("callback is not a function");this.cb=cb;this.l=[];this.root=o&&o.root||null;this.rootMargin=o&&o.rootMargin||"0px";this.thresholds=[0]};
Object.defineProperty(C,"name",{value:name});
d(C.prototype,{observe:function(el){this.l.push(el);if(fire){var self=this;setTimeout(function(){if(self.l.indexOf(el)<0)return;var r=el.getBoundingClientRect?el.getBoundingClientRect():{};
try{self.cb([{target:el,isIntersecting:true,intersectionRatio:1,boundingClientRect:r,intersectionRect:r,rootBounds:null,time:performance.now(),contentRect:r,borderBoxSize:[{inlineSize:r.width,blockSize:r.height}],contentBoxSize:[{inlineSize:r.width,blockSize:r.height}]}],self)}catch(e){console.error("Uncaught "+e)}},0)}},
unobserve:function(el){this.l=this.l.filter(function(x){return x!==el})},disconnect:function(){this.l=[]},takeRecords:function(){return[]}});W[name]=C}
Obs("MutationObserver",false);Obs("IntersectionObserver",true);Obs("ResizeObserver",true);Obs("PerformanceObserver",false);Obs("ReportingObserver",false);
PerformanceObserver.supportedEntryTypes=[];
// location e history
function U(h,b){if(h&&typeof h=="object"&&h.href)h=h.href;var p=__url(String(h),b===undefined?undefined:String(b&&b.href?b.href:b));if(!p)throw new TypeError("Failed to construct 'URL': Invalid URL");return p}
function enc(s){return encodeURIComponent(s).replace(/%20/g,"+").replace(/[!'()~]/g,function(c){return"%"+c.charCodeAt(0).toString(16).toUpperCase()})}
function dec(s){try{return decodeURIComponent(s.replace(/\+/g," "))}catch(e){return s}}
class URLSearchParams{constructor(i){this.__p=[];this.__u=null;if(i==null)return;if(typeof i=="object"){if(i instanceof URLSearchParams)this.__p=i.__p.map(function(x){return x.slice()});
else if(typeof i[Symbol.iterator]=="function"){for(var x of i)this.__p.push([String(x[0]),String(x[1])])}else for(var k of Object.keys(i))this.__p.push([k,String(i[k])])}else this.__parse(String(i))}
__parse(s){this.__p=[];if(s[0]=="?")s=s.slice(1);var a=s.split("&");for(var i=0;i<a.length;i++){if(!a[i])continue;var j=a[i].indexOf("=");this.__p.push(j<0?[dec(a[i]),""]:[dec(a[i].slice(0,j)),dec(a[i].slice(j+1))])}}
__up(){if(this.__u){var s=this.toString();this.__u.__set("search",s?"?"+s:"")}}
append(k,v){this.__p.push([String(k),String(v)]);this.__up()}
delete(k,v){k=String(k);this.__p=this.__p.filter(function(x){return!(x[0]===k&&(v===undefined||x[1]===String(v)))});this.__up()}
get(k){k=String(k);for(var x of this.__p)if(x[0]===k)return x[1];return null}
getAll(k){k=String(k);return this.__p.filter(function(x){return x[0]===k}).map(function(x){return x[1]})}
has(k,v){k=String(k);return this.__p.some(function(x){return x[0]===k&&(v===undefined||x[1]===String(v))})}
set(k,v){k=String(k);v=String(v);var i=this.__p.findIndex(function(x){return x[0]===k});if(i<0)this.__p.push([k,v]);else{this.__p[i][1]=v;this.__p=this.__p.filter(function(x,j){return j<=i||x[0]!==k})}this.__up()}
sort(){this.__p.sort(function(a,b){return a[0]<b[0]?-1:a[0]>b[0]?1:0});this.__up()}
forEach(f,t){for(var x of this.__p)f.call(t,x[1],x[0],this)}
keys(){return this.__p.map(function(x){return x[0]})[Symbol.iterator]()}
values(){return this.__p.map(function(x){return x[1]})[Symbol.iterator]()}
entries(){return this.__p.map(function(x){return x.slice()})[Symbol.iterator]()}
[Symbol.iterator](){return this.entries()}
get size(){return this.__p.length}
toString(){return this.__p.map(function(x){return enc(x[0])+"="+enc(x[1])}).join("&")}}
W.URLSearchParams=URLSearchParams;
var KS=["href","protocol","username","password","hostname","port","pathname","search","hash","origin"];
class URL{constructor(h,b){this.__set_all(U(h,b))}
__set_all(p){Object.defineProperty(this,"__v",{value:p,writable:true,configurable:true});if(this.__q)this.__q.__parse(p[7]);}
__set(k,v){var p=this.__v,o={};for(var i=0;i<KS.length;i++)o[KS[i]]=p[i];o[k]=v;
var auth=o.username?o.username+(o.password?":"+o.password:"")+"@":"";
var s=o.hash&&o.hash[0]!="#"?"#"+o.hash:o.hash,q=o.search&&o.search[0]!="?"?"?"+o.search:o.search,pr=o.protocol.replace(/:?$/,":");
var host=o.hostname+(o.port?":"+o.port:"");var path=o.pathname;if(host&&path&&path[0]!="/")path="/"+path;
var n=__url(pr+(host||pr=="file:"?"//":"")+auth+host+path+q+s);if(n)this.__set_all(n)}
get href(){return this.__v[0]}set href(v){this.__set_all(U(v))}
get protocol(){return this.__v[1]}set protocol(v){this.__set("protocol",String(v))}
get username(){return this.__v[2]}set username(v){this.__set("username",String(v))}
get password(){return this.__v[3]}set password(v){this.__set("password",String(v))}
get hostname(){return this.__v[4]}set hostname(v){this.__set("hostname",String(v))}
get port(){return this.__v[5]}set port(v){this.__set("port",String(v))}
get host(){return this.__v[4]+(this.__v[5]?":"+this.__v[5]:"")}set host(v){v=String(v).split(":");this.__set("hostname",v[0]);if(v[1])this.__set("port",v[1])}
get pathname(){return this.__v[6]}set pathname(v){this.__set("pathname",String(v))}
get search(){return this.__v[7]}set search(v){v=String(v);this.__set("search",v&&v[0]!="?"?"?"+v:v)}
get hash(){return this.__v[8]}set hash(v){v=String(v);this.__set("hash",v&&v[0]!="#"?"#"+v:v)}
get origin(){return this.__v[9]}
get searchParams(){if(!this.__q){var q=new URLSearchParams(this.__v[7]);q.__u=this;Object.defineProperty(this,"__q",{value:q})}return this.__q}
toString(){return this.__v[0]}toJSON(){return this.__v[0]}
static canParse(h,b){try{U(h,b);return true}catch(e){return false}}
static parse(h,b){try{return new URL(h,b)}catch(e){return null}}
static createObjectURL(){return"blob:"+location.origin+"/"+Math.random().toString(16).slice(2)}static revokeObjectURL(){}}
W.URL=W.webkitURL=URL;
var loc=Object.create(null),cur=null;
function hr(){return W.__url_override||__href()}
function lp(){var h=hr();if(!cur||cur.__h!==h){cur=new URL(h);cur.__h=h}return cur}
KS.concat(["host"]).forEach(function(k){g(loc,k,function(){return lp()[k]},function(v){if(k=="hash"){var u=new URL(lp().href);u.hash=v;W.__nav(u.href,true)}else if(k=="href")W.__nav(new URL(String(v),lp().href).href,false);else{var u=new URL(lp().href);u[k]=v;W.__nav(u.href,false)}})});
d(loc,{assign:function(u){W.__nav(new URL(String(u),lp().href).href,false)},replace:function(u){W.__nav(new URL(String(u),lp().href).href,false)},reload:function(){},toString:function(){return lp().href},
ancestorOrigins:[]});
W.__nav=function(h,same){W.__navto=h};
W.location=loc;
var hs=[{state:null,url:null}],hi=0;
function setu(u){if(u==null)return;var n=new URL(String(u),lp().href);if(n.origin!==lp().origin)throw new Error("SecurityError: cross-origin pushState");W.__seturl(n.href)}
W.history={get length(){return hs.length},get state(){return hs[hi].state},scrollRestoration:"auto",
pushState:function(s,t,u){setu(u);hs.length=hi+1;hs.push({state:s,url:u});hi++},replaceState:function(s,t,u){setu(u);hs[hi]={state:s,url:u}},
back:function(){},forward:function(){},go:function(){}};
// finestra
var vp=__vp();
d(W,{innerWidth:vp[0],innerHeight:vp[1],outerWidth:vp[0],outerHeight:vp[1],devicePixelRatio:1,scrollX:0,scrollY:0,pageXOffset:0,pageYOffset:0,screenX:0,screenY:0,screenLeft:0,screenTop:0,
name:"",closed:false,length:0,frames:W,parent:W,top:W,opener:null,frameElement:null,isSecureContext:location.protocol=="https:",origin:location.origin,crossOriginIsolated:false,
screen:{width:vp[0],height:vp[1],availWidth:vp[0],availHeight:vp[1],colorDepth:24,pixelDepth:24,orientation:{type:"landscape-primary",angle:0,addEventListener:function(){}}},
visualViewport:Object.assign(new EventTarget(),{width:vp[0],height:vp[1],scale:1,offsetLeft:0,offsetTop:0,pageLeft:0,pageTop:0}),
scrollTo:function(){},scroll:function(){},scrollBy:function(){},focus:function(){},blur:function(){},print:function(){},stop:function(){},
alert:function(){},confirm:function(){return false},prompt:function(){return null},open:function(){return null},close:function(){},
postMessage:function(m){var e=new MessageEvent("message",{data:m,origin:location.origin,source:W});setTimeout(function(){W.dispatchEvent(e)},0)},
getComputedStyle:function getComputedStyle(el){var s=el&&el.style;var o={getPropertyValue:function(k){return s?s.getPropertyValue(k):""}};
return new Proxy0(o,s)},
getSelection:function(){return{rangeCount:0,isCollapsed:true,toString:function(){return""},removeAllRanges:function(){},addRange:function(){},getRangeAt:function(){return document.createRange()},collapse:function(){},anchorNode:null,focusNode:null}},
matchMedia:function matchMedia(q){q=String(q);var m=Object.assign(new EventTarget(),{media:q,matches:__mq(q),onchange:null});m.addListener=function(f){};m.removeListener=function(f){};return m},
requestIdleCallback:function(f){return setTimeout(function(){f({didTimeout:false,timeRemaining:function(){return 50}})},1)},cancelIdleCallback:function(i){clearTimeout(i)},
reportError:function(e){console.error("Uncaught "+e)},
});
function Proxy0(o,s){o.display="";o.visibility="visible";o.opacity="1";o.position="static";o.transform="none";o.width="auto";o.height="auto";o.transitionDuration="0s";o.animationDuration="0s";
o.zIndex="auto";o.overflow="visible";o.marginTop=o.marginBottom=o.paddingTop=o.paddingBottom=o.paddingLeft=o.paddingRight=o.marginLeft=o.marginRight="0px";o.fontSize="16px";o.lineHeight="normal";o.color="rgb(0, 0, 0)";o.backgroundColor="rgba(0, 0, 0, 0)";o.direction="ltr";
if(s)for(var k of["display","visibility","opacity","position","transform","width","height","zIndex","overflow"]){var v=s[k];if(v)o[k]=v}return o}
W.__seturl=function(h){W.__url_override=h};
var nav=W.navigator||(W.navigator={});
var nk={userAgent:"Mozilla/5.0 (X11; HaikuOS) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36",appName:"Netscape",appVersion:"5.0",appCodeName:"Mozilla",product:"Gecko",vendor:"",
platform:"Linux x86_64",language:"en-US",languages:["en-US","en"],cookieEnabled:true,doNotTrack:"1",hardwareConcurrency:2,maxTouchPoints:0,deviceMemory:4,webdriver:false,pdfViewerEnabled:false,
javaEnabled:function(){return false},sendBeacon:function(){return true},vibrate:function(){return false},
clipboard:{writeText:function(){return Promise.resolve()},readText:function(){return Promise.resolve("")}},
permissions:{query:function(){return Promise.resolve({state:"prompt",addEventListener:function(){}})}},
mediaDevices:{enumerateDevices:function(){return Promise.resolve([])},addEventListener:function(){}},
userActivation:{isActive:false,hasBeenActive:false},connection:{effectiveType:"4g",saveData:false,addEventListener:function(){}},
userAgentData:{brands:[],mobile:false,platform:"Linux",getHighEntropyValues:function(){return Promise.resolve({})}}};
for(var k in nk)if(!(k in nav))nav[k]=nk[k];
// codifica del testo e dati binari
function Typed(name,bytes,lo,hi,fl){var C=function(a,o,l){if(!(this instanceof C))throw new TypeError("Constructor "+name+" requires 'new'");var r;
if(a==null)r=[];else if(typeof a=="number"){r=new Array(a>>>0);r.fill(0)}else if(a instanceof ArrayBuffer){var n=l===undefined?((a.byteLength-(o||0))/bytes)|0:l;r=a.__b?a.__b.slice(o||0,(o||0)+n):new Array(n).fill(0)}
else r=Array.from(a,function(x){return conv(x)});
Object.setPrototypeOf(r,C.prototype);Object.defineProperty(r,"__t",{value:name});return r};
function conv(x){x=Number(x);if(fl)return x;x=x!==x?0:Math.trunc(x);if(name=="Uint8ClampedArray")return x<0?0:x>255?255:x;var m=Math.pow(2,bytes*8);x=((x%m)+m)%m;return lo<0&&x>=m/2?x-m:x}
Object.defineProperty(C,"name",{value:name});C.BYTES_PER_ELEMENT=bytes;C.prototype=Object.create(Array.prototype);C.prototype.constructor=C;C.prototype.BYTES_PER_ELEMENT=bytes;
g(C.prototype,"buffer",function(){var b=new ArrayBuffer(this.length*bytes);b.__b=this;return b});g(C.prototype,"byteLength",function(){return this.length*bytes});g(C.prototype,"byteOffset",function(){return 0});
d(C.prototype,{set:function(a,o){o=o||0;for(var i=0;i<a.length;i++)this[o+i]=conv(a[i])},subarray:function(s,e){return C.from(Array.prototype.slice.call(this,s,e))},
slice:function(s,e){return C.from(Array.prototype.slice.call(this,s,e))},map:function(f,t){return C.from(Array.prototype.map.call(this,f,t))},filter:function(f,t){return C.from(Array.prototype.filter.call(this,f,t))},
toString:function(){return Array.prototype.join.call(this,",")}});
C.from=function(a,f,t){var r=new C(0),s=Array.from(a,f,t);for(var i=0;i<s.length;i++)r.push(conv(s[i]));return r};C.of=function(){return C.from(arguments)};W[name]=C}
function ArrayBuffer(n){if(!(this instanceof ArrayBuffer))throw new TypeError("Constructor ArrayBuffer requires 'new'");this.byteLength=n>>>0}
ArrayBuffer.isView=function(v){return v!=null&&v.__t!==undefined};ArrayBuffer.prototype.slice=function(s,e){var b=new ArrayBuffer(0);b.__b=this.__b?this.__b.slice(s,e):null;b.byteLength=b.__b?b.__b.length:0;return b};
W.ArrayBuffer=ArrayBuffer;
Typed("Int8Array",1,-1);Typed("Uint8Array",1,0);Typed("Uint8ClampedArray",1,0);Typed("Int16Array",2,-1);Typed("Uint16Array",2,0);Typed("Int32Array",4,-1);Typed("Uint32Array",4,0);
Typed("Float32Array",4,0,0,true);Typed("Float64Array",8,0,0,true);
W.DataView=function DataView(b){this.buffer=b;this.byteLength=b.byteLength;this.byteOffset=0};
class TextEncoder{get encoding(){return"utf-8"}encode(s){s=s===undefined?"":String(s);var u=unescape(encodeURIComponent(s.replace(/[\uD800-\uDFFF]/g,function(c,i,str){return"\uFFFD"}))),r=new Uint8Array(u.length);for(var i=0;i<u.length;i++)r[i]=u.charCodeAt(i);return r}
encodeInto(s,a){var b=this.encode(s),n=Math.min(b.length,a.length);for(var i=0;i<n;i++)a[i]=b[i];return{read:s.length,written:n}}}
class TextDecoder{constructor(l){this.encoding=(l||"utf-8").toLowerCase()}decode(a){if(a==null)return"";if(a instanceof ArrayBuffer)a=a.__b||[];var s="";for(var i=0;i<a.length;i++)s+=String.fromCharCode(a[i]&255);
if(this.encoding!="utf-8"&&this.encoding!="utf8")return s;try{return decodeURIComponent(escape(s))}catch(e){return s}}}
W.TextEncoder=TextEncoder;W.TextDecoder=TextDecoder;
W.crypto={getRandomValues:function(a){for(var i=0;i<a.length;i++)a[i]=Math.floor(Math.random()*Math.pow(2,8*(a.BYTES_PER_ELEMENT||1)));return a},
randomUUID:function(){var h="0123456789abcdef",s="";for(var i=0;i<36;i++)s+=i==8||i==13||i==18||i==23?"-":i==14?"4":i==19?h[8+Math.floor(Math.random()*4)]:h[Math.floor(Math.random()*16)];return s},
subtle:{digest:function(){return Promise.reject(new Error("NotSupportedError"))}}};
class Blob{constructor(p,o){this.__s=(p||[]).map(function(x){return typeof x=="string"?x:x&&x.__s!==undefined?x.__s:String(x)}).join("");this.type=o&&o.type||"";this.size=this.__s.length}
text(){return Promise.resolve(this.__s)}slice(a,b,t){return new Blob([this.__s.slice(a,b)],{type:t})}arrayBuffer(){return Promise.resolve(new TextEncoder().encode(this.__s).buffer)}}
W.Blob=Blob;W.File=class File extends Blob{constructor(p,n,o){super(p,o);this.name=n;this.lastModified=Date.now()}};
W.FileReader=class FileReader extends EventTarget{readAsText(b){var s=this;b.text().then(function(t){s.result=t;s.dispatchEvent(new Event("load"))})}readAsDataURL(b){var s=this;s.result="data:"+b.type+";base64,"+btoa(b.__s);setTimeout(function(){s.dispatchEvent(new Event("load"))},0)}};
class AbortSignal extends EventTarget{constructor(){super();this.aborted=false;this.reason=undefined;this.onabort=null}throwIfAborted(){if(this.aborted)throw this.reason}
static abort(r){var c=new AbortController();c.abort(r);return c.signal}static timeout(){return new AbortSignal()}static any(){return new AbortSignal()}}
class AbortController{constructor(){this.signal=new AbortSignal()}abort(r){if(this.signal.aborted)return;this.signal.aborted=true;this.signal.reason=r===undefined?new Error("AbortError"):r;this.signal.dispatchEvent(new Event("abort"))}}
W.AbortSignal=AbortSignal;W.AbortController=AbortController;
W.DOMException=class DOMException extends Error{constructor(m,n){super(m);this.name=n||"Error";this.code=0}};
W.FormData=class FormData{constructor(f){this.__p=[];if(f&&f.querySelectorAll)for(var e of f.querySelectorAll("input[name],select[name],textarea[name]")){if((e.type=="checkbox"||e.type=="radio")&&!e.checked)continue;this.__p.push([e.name,e.value])}}
append(k,v){this.__p.push([String(k),v])}get(k){var x=this.__p.find(function(x){return x[0]==k});return x?x[1]:null}getAll(k){return this.__p.filter(function(x){return x[0]==k}).map(function(x){return x[1]})}
has(k){return this.__p.some(function(x){return x[0]==k})}set(k,v){this.delete(k);this.append(k,v)}delete(k){this.__p=this.__p.filter(function(x){return x[0]!=k})}
entries(){return this.__p.slice()[Symbol.iterator]()}[Symbol.iterator](){return this.entries()}keys(){return this.__p.map(function(x){return x[0]})[Symbol.iterator]()}values(){return this.__p.map(function(x){return x[1]})[Symbol.iterator]()}forEach(f){this.__p.forEach(function(x){f(x[1],x[0])})}};
W.Image=function Image(w,h){var i=document.createElement("img");if(w)i.width=w;if(h)i.height=h;return i};
W.Option=function Option(t,v){var o=document.createElement("option");if(t)o.textContent=t;if(v!==undefined)o.value=v;return o};
W.Audio=function Audio(){return document.createElement("audio")};
var defs={};
W.customElements={define:function(n,c){defs[n]=c},get:function(n){return defs[n]},whenDefined:function(){return Promise.resolve()},upgrade:function(){}};
W.DOMParser=class DOMParser{parseFromString(s){return __newdoc(String(s))}};
var impl={createHTMLDocument:function(t){return __newdoc("<!doctype html><html><head><title>"+(t===undefined?"":t)+"</title></head><body></body></html>")},createDocument:function(){return __newdoc("")},createDocumentType:function(){return null},hasFeature:function(){return true}};
g(EP,"implementation",function(){return this.nodeType==9?impl:undefined});
g(EP,"createSVGRect",function(){return this.localName=="svg"?function(){return{x:0,y:0,width:0,height:0}}:undefined});
W.XMLSerializer=class XMLSerializer{serializeToString(n){return n.outerHTML||""}};
W.CSS={supports:function(){return false},escape:function(s){return String(s).replace(/([^\w-])/g,"\\$1")}};
W.CSSStyleSheet=class CSSStyleSheet{replaceSync(){}replace(){return Promise.resolve(this)}insertRule(){return 0}deleteRule(){}get cssRules(){return[]}};
W.Worker=function Worker(){this.postMessage=function(){};this.terminate=function(){};this.addEventListener=function(){}};
W.BroadcastChannel=class BroadcastChannel extends EventTarget{constructor(n){super();this.name=n}postMessage(){}close(){}};
W.MessageChannel=function MessageChannel(){var a=new EventTarget(),b=new EventTarget();a.postMessage=function(m){setTimeout(function(){var e=new MessageEvent("message",{data:m});if(b.onmessage)b.onmessage(e);b.dispatchEvent(e)},0)};
b.postMessage=function(m){setTimeout(function(){var e=new MessageEvent("message",{data:m});if(a.onmessage)a.onmessage(e);a.dispatchEvent(e)},0)};a.start=b.start=a.close=b.close=function(){};this.port1=a;this.port2=b};
W.WebSocket=function WebSocket(){var s=new EventTarget();s.readyState=3;s.send=s.close=function(){};setTimeout(function(){s.dispatchEvent(new Event("error"));s.dispatchEvent(new Event("close"))},0);return s};
W.EventSource=W.WebSocket;
W.trustedTypes={createPolicy:function(n,r){return{createHTML:r&&r.createHTML||function(s){return s},createScript:r&&r.createScript||function(s){return s},createScriptURL:r&&r.createScriptURL||function(s){return s}}}};
W.ontouchstart=undefined;
var clp={};d(clp,{forEach:function(f,t){for(var i=0;i<this.length;i++)f.call(t,this[i],i,this)},entries:function(){return Array.prototype.slice.call(this).entries()},values:function(){return Array.prototype.slice.call(this).values()},
keys:function(){return Array.prototype.slice.call(this).keys()},toString:function(){return this.value},supports:function(){return true}});clp[Symbol.iterator]=function(){return Array.prototype.slice.call(this).values()};
globalThis["%clproto"]=clp;
// script aggiunti dalla pagina: in linea subito, esterni con la rete del browser, poi `load`/`error`
W.__scriptAdded=function(el){if(el.hasAttribute("nomodule"))return;var t=(el.getAttribute("type")||"").trim().toLowerCase();
if(t&&t!="text/javascript"&&t!="application/javascript"&&t!="text/ecmascript"&&t!="module")return;
var src=el.getAttribute("src");if(t=="module"){if(W.__module)W.__module(el);return}
if(src==null){__exec(el.textContent,el);return}var u;try{u=new URL(src,document.baseURI).href}catch(e){return}
fetch(u).then(function(r){if(!r.ok)throw new Error(r.status);return r.text()}).then(function(c){__exec(c,el,u);el.dispatchEvent(new Event("load"))},function(){el.dispatchEvent(new Event("error"))})};
var nlp=Object.create(Array.prototype);d(nlp,{item:function item(i){return this[i]===undefined?null:this[i]}});globalThis["%nlproto"]=nlp;
W.NodeList=W.HTMLCollection=function NodeList(){throw new TypeError("Illegal constructor")};W.NodeList.prototype=nlp;
})();
