(function(){
var H=__hk,G=globalThis;
function pub(n,v){G[n]=v;if(typeof window!=="undefined")window[n]=v}
function mkh(o){var m={};if(o)for(var k in o)if(typeof o[k]!=="function")m[k.toLowerCase()]=String(o[k]);return{get:function(k){k=String(k).toLowerCase();return k in m?m[k]:null},has:function(k){return String(k).toLowerCase() in m}}}
function Response(b,i){i=i||{};var h={},ih=i.headers;if(ih)for(var k in ih)if(typeof ih[k]==="string")h[k]=ih[k];return H.resp(b==null?"":String(b),i.status===undefined?200:Number(i.status),h)}
Response.json=function(d,i){i=i||{};i.headers=i.headers||{};i.headers["content-type"]="application/json";return Response(JSON.stringify(d),i)};
function Request(u,i){i=i||{};if(typeof u==="object"&&u){i={method:i.method||u.method,headers:i.headers||u.headers,body:i.body};u=u.url}this.url=H.abs(u);this.method=String(i.method||"GET").toUpperCase();this.headers=mkh(i.headers);this.body=i.body}
function key(r){return H.abs(typeof r==="string"?r:r.url)}
function Cache(n){this.__n=n}
var CP=Cache.prototype;
CP.put=function(r,s){var n=this.__n;return new Promise(function(ok,ko){try{if(typeof r!=="string"&&r.method&&r.method!=="GET")throw new TypeError("solo GET");H.cput(n,key(r),s);ok()}catch(e){ko(e)}})};
CP.add=function(r){var c=this;return fetch(r).then(function(s){if(!s.ok)throw new TypeError("risposta "+s.status);return c.put(r,s)})};
CP.addAll=function(a){var c=this;return Promise.all(a.map(function(r){return c.add(r)})).then(function(){})};
CP.match=function(r){var n=this.__n;return new Promise(function(ok,ko){try{ok(H.cget(n,key(r)))}catch(e){ko(e)}})};
CP.matchAll=function(r){var n=this.__n;return new Promise(function(ok){var m=r===undefined?[]:[H.cget(n,key(r))].filter(function(x){return x});ok(m)})};
CP["delete"]=function(r){var n=this.__n;return new Promise(function(ok){ok(H.cdel(n,key(r)))})};
CP.keys=function(){var n=this.__n;return new Promise(function(ok){ok(H.ckeys(n).map(function(u){return new Request(u)}))})};
var CS={open:function(n){n=String(n);H.copen(n);return Promise.resolve(new Cache(n))},
match:function(r){return new Promise(function(ok,ko){try{ok(H.cget(undefined,key(r)))}catch(e){ko(e)}})},
has:function(n){return Promise.resolve(H.cnames().indexOf(String(n))>=0)},
keys:function(){return Promise.resolve(H.cnames())},
"delete":function(n){return Promise.resolve(H.cdrop(String(n)))}};
pub("Response",Response);pub("Request",Request);pub("caches",CS);
function reg(s){return{scope:s,installing:null,waiting:null,active:{state:"activated"},unregister:function(){return Promise.resolve(H.swunreg(s))},update:function(){return Promise.resolve()}}}
if(H.secure){navigator.serviceWorker={controller:null,
register:function(u,o){var sc=o&&o.scope;return fetch(u,{headers:{"x-hk-bypass":"1"}}).then(function(r){if(!r.ok)throw new TypeError("script non scaricato: "+r.status);return r.text().then(function(t){return reg(H.swreg(r.url,sc,t))})})},
getRegistration:function(){var s=H.swscope();return Promise.resolve(s===undefined?undefined:reg(s))}};
navigator.serviceWorker.ready=new Promise(function(ok){ok(reg(H.swscope()||"/"))})}
if(H.worker){
var L={};
pub("self",G);
pub("addEventListener",function(t,f){(L[t]=L[t]||[]).push(f)});
pub("removeEventListener",function(t,f){var a=L[t]||[],i=a.indexOf(f);if(i>=0)a.splice(i,1)});
pub("skipWaiting",function(){return Promise.resolve()});
pub("clients",{claim:function(){return Promise.resolve()},matchAll:function(){return Promise.resolve([])},get:function(){return Promise.resolve(undefined)}});
pub("importScripts",function(){throw new Error("importScripts non supportato")});
G.__done=0;G.__out=undefined;
G.__run=function(){var t=__et,w=[],rp,got=0,ev={type:t,waitUntil:function(p){w.push(p)}};
if(t==="fetch"){ev.request=new Request(__eu,{method:__em});ev.respondWith=function(p){if(!got){got=1;rp=p}}}
function end(r){G.__out=r;G.__done=1}function bad(){G.__out=undefined;G.__done=2}
try{var ls=(L[t]||[]).slice();if(typeof G["on"+t]==="function")ls.push(G["on"+t]);for(var i=0;i<ls.length;i++)ls[i].call(G,ev);
Promise.all(w).then(function(){return got?rp:undefined}).then(end,bad)}catch(e){G.__log=String(e);bad()}}}
})();
