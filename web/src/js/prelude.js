(function(){
function d(o,m){for(var k in m)Object.defineProperty(o,k,{value:m[k],writable:true,configurable:true})}
function len(o){var n=Number(o.length);return n>0?Math.min(Math.floor(n),9007199254740991):0}
function fn(f){if(typeof f!=="function")throw new TypeError(f+" is not a function");return f}
function rel(v,l,def){v=v===undefined?def:Number(v);if(v!==v)v=0;v=v<0?Math.max(l+Math.trunc(v),0):Math.min(Math.trunc(v),l);return v}
function iter(next){var it={next:next};it[Symbol.iterator]=function(){return this};return it}
function aiter(o,kind){var i=0;return iter(function(){var l=len(o);if(i>=l){i=Infinity;return{value:undefined,done:true}}var j=i++;return{value:kind==0?j:kind==1?o[j]:[j,o[j]],done:false}})}
var AP=Array.prototype;
d(AP,{
findLast:function findLast(f,t){var o=Object(this),i=len(o);fn(f);while(i--)if(f.call(t,o[i],i,o))return o[i]},
findLastIndex:function findLastIndex(f,t){var o=Object(this),i=len(o);fn(f);while(i--)if(f.call(t,o[i],i,o))return i;return -1},
flatMap:function flatMap(f,t){fn(f);var o=Object(this),r=[],l=len(o);for(var i=0;i<l;i++){var v=f.call(t,o[i],i,o);if(Array.isArray(v))for(var j=0;j<v.length;j++)r.push(v[j]);else r.push(v)}return r},
copyWithin:function copyWithin(tg,s,e){var o=Object(this),l=len(o);tg=rel(tg,l,0);s=rel(s,l,0);e=rel(e,l,l);var c=Math.min(e-s,l-tg),b=[];for(var i=0;i<c;i++)b.push(o[s+i]);for(i=0;i<c;i++)o[tg+i]=b[i];return o},
toReversed:function toReversed(){var o=Object(this),l=len(o),r=[];for(var i=l-1;i>=0;i--)r.push(o[i]);return r},
toSorted:function toSorted(c){if(c!==undefined)fn(c);var o=Object(this),l=len(o),r=[];for(var i=0;i<l;i++)r.push(o[i]);return r.sort(c)},
toSpliced:function toSpliced(s,dc){var o=Object(this),l=len(o),r=[];for(var i=0;i<l;i++)r.push(o[i]);var a=[].slice.call(arguments,2);if(arguments.length==0)return r;if(arguments.length==1)dc=l-rel(s,l,0);r.splice.apply(r,[s,dc].concat(a));return r},
with:function(i,v){var o=Object(this),l=len(o);i=Math.trunc(Number(i))||0;if(i<0)i+=l;if(i<0||i>=l)throw new RangeError("Invalid index");var r=[];for(var j=0;j<l;j++)r.push(j==i?v:o[j]);return r},
keys:function keys(){return aiter(Object(this),0)},
values:function values(){return aiter(Object(this),1)},
entries:function entries(){return aiter(Object(this),2)},
toLocaleString:function toLocaleString(){var o=Object(this),l=len(o),r=[];for(var i=0;i<l;i++)r.push(o[i]==null?"":o[i].toLocaleString());return r.join(",")}
});
AP.toString=function toString(){return this.join()};Object.defineProperty(AP,'toString',{enumerable:false});AP[Symbol.iterator]=AP.values;Object.defineProperty(AP,Symbol.iterator,{enumerable:false});
var SP=String.prototype;
d(String,{fromCodePoint:function fromCodePoint(){var s="";for(var i=0;i<arguments.length;i++){var c=Number(arguments[i]);if(c!==Math.trunc(c)||c<0||c>1114111)throw new RangeError("Invalid code point "+c);s+=String.fromCharCode(c)}return s},
raw:function raw(t){var r=t.raw,l=len(r),s="";for(var i=0;i<l;i++){s+=r[i];if(i+1<l&&i+1<arguments.length)s+=arguments[i+1]}return s}});
d(SP,{normalize:function normalize(){return String(this)},isWellFormed:function isWellFormed(){return true},toWellFormed:function toWellFormed(){return String(this)},
toLocaleLowerCase:function toLocaleLowerCase(){return String(this).toLowerCase()},toLocaleUpperCase:function toLocaleUpperCase(){return String(this).toUpperCase()}});
d(Object,{groupBy:function groupBy(it,f){var r=Object.create(null),i=0;for(var v of it){var k=String(f(v,i++));(r[k]||(r[k]=[])).push(v)}return r}});
d(Object.prototype,{toLocaleString:function toLocaleString(){return this.toString()}});
d(Promise,{withResolvers:function withResolvers(){var o={};o.promise=new Promise(function(a,b){o.resolve=a;o.reject=b});return o},
any:function any(it){var errs=[],n=0,ok,ko;var p=new Promise(function(a,b){ok=a;ko=b});var l=0;for(var x of it){(function(i,x){l++;Promise.resolve(x).then(ok,function(e){errs[i]=e;if(++n==l){var er=new Error("All promises were rejected");er.name="AggregateError";er.errors=errs;ko(er)}})})(l,x)}if(l==0){var er=new Error("All promises were rejected");er.errors=[];ko(er)}return p}});
if(!Symbol.prototype){Symbol.prototype={constructor:Symbol};Object.defineProperty(Symbol.prototype,'description',{get:function(){return undefined},configurable:true})}
var reg={};d(Symbol,{for:function(k){k=String(k);return reg[k]||(reg[k]=Symbol(k))},keyFor:function keyFor(s){for(var k in reg)if(reg[k]===s)return k},toPrimitive:"@@toPrimitive",toStringTag:"@@toStringTag",hasInstance:"@@hasInstance",species:"@@species"});
var iv={},ivn=0;
globalThis.setInterval=setInterval=function setInterval(f,ms){var a=[].slice.call(arguments,2),id=1e9+(++ivn);iv[id]=1;if(typeof f!=="function"){var c=String(f);f=function(){(0,eval)(c)}}(function t(){setTimeout(function(){if(!iv[id])return;t();f.apply(undefined,a)},ms)})();return id};
globalThis.clearInterval=clearInterval=function clearInterval(id){delete iv[id];clearTimeout(id)};
globalThis.requestAnimationFrame=requestAnimationFrame=function requestAnimationFrame(f){return setTimeout(function(){f(Date.now())},16)};
globalThis.cancelAnimationFrame=cancelAnimationFrame=function cancelAnimationFrame(i){clearTimeout(i)};
globalThis.escape=escape=function escape(s){s=String(s);var o="",k="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789@*_+-./";for(var i=0;i<s.length;i++){var c=s.charCodeAt(i);o+=k.indexOf(s[i])>=0?s[i]:c<256?"%"+(c<16?"0":"")+c.toString(16).toUpperCase():"%u"+("000"+c.toString(16).toUpperCase()).slice(-4)}return o};
globalThis.unescape=unescape=function unescape(s){s=String(s);return s.replace(/%u([0-9a-fA-F]{4})|%([0-9a-fA-F]{2})/g,function(m,a,b){return String.fromCharCode(parseInt(a||b,16))})};
var t0=Date.now();
globalThis.performance=performance={now:function now(){return Date.now()-t0},timeOrigin:t0,mark:function(){},measure:function(){}};
var B64="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
globalThis.btoa=btoa=function btoa(s){s=String(s);var o="";for(var i=0;i<s.length;i+=3){var a=s.charCodeAt(i),b=s.charCodeAt(i+1),c=s.charCodeAt(i+2);if(a>255||b>255||c>255)throw new Error("InvalidCharacterError");var n=(a<<16)|((b||0)<<8)|(c||0);o+=B64[n>>18&63]+B64[n>>12&63]+(i+1<s.length?B64[n>>6&63]:"=")+(i+2<s.length?B64[n&63]:"=")}return o};
globalThis.atob=atob=function atob(s){s=String(s).replace(/[\t\n\f\r ]/g,"").replace(/={1,2}$/,"");var o="",b=0,n=0;for(var i=0;i<s.length;i++){var v=B64.indexOf(s[i]);if(v<0)throw new Error("InvalidCharacterError");b=(b<<6)|v;n+=6;if(n>=8){n-=8;o+=String.fromCharCode((b>>n)&255)}}return o};
globalThis.structuredClone=structuredClone=function structuredClone(v,m){m=m||new Map();if(typeof v==="function")throw new Error("DataCloneError");if(v===null||typeof v!=="object")return v;if(m.has(v))return m.get(v);var r;if(Array.isArray(v)){r=[];m.set(v,r);for(var i=0;i<v.length;i++)r[i]=structuredClone(v[i],m)}else if(v instanceof Date)r=new Date(v.getTime());else if(v instanceof Map){r=new Map();m.set(v,r);v.forEach(function(x,k){r.set(structuredClone(k,m),structuredClone(x,m))})}else if(v instanceof Set){r=new Set();m.set(v,r);v.forEach(function(x){r.add(structuredClone(x,m))})}else{r={};m.set(v,r);for(var k in v)r[k]=structuredClone(v[k],m)}return r};
function nfmt(n,o){o=o||{};if(n!==n)return"NaN";if(!isFinite(n))return n<0?"-∞":"∞";var mn=o.minimumFractionDigits,mx=o.maximumFractionDigits;if(mn===undefined)mn=0;if(mx===undefined)mx=Math.max(mn,o.style==="currency"?2:o.style==="percent"?0:3);if(o.style==="percent")n*=100;var s=Math.abs(n).toFixed(mx);if(s.indexOf(".")>=0){var p=s.split("."),f=p[1];while(f.length>mn&&f.charAt(f.length-1)==="0")f=f.slice(0,-1);s=p[0]+(f?"."+f:"")}var ip=s.split("."),i=ip[0],g="";if(o.useGrouping!==false)for(var k=i.length;k>0;k-=3)g=(k-3>0?",":"")+i.slice(Math.max(k-3,0),k)+g;else g=i;s=g+(ip[1]?"."+ip[1]:"");if(o.style==="currency")s=({USD:"$",EUR:"€",GBP:"£",JPY:"¥"}[o.currency]||o.currency+" ")+s;if(o.style==="percent")s+="%";return(n<0&&Number(Math.abs(n).toFixed(mx))!==0?"-":"")+s}
d(Number.prototype,{toLocaleString:function toLocaleString(l,o){return nfmt(Number(this),o)}});
var I={};
I.NumberFormat=function NumberFormat(l,o){if(!(this instanceof NumberFormat))return new NumberFormat(l,o);this.o=o||{}};
d(I.NumberFormat.prototype,{format:function format(n){return nfmt(Number(n),this.o)},resolvedOptions:function(){return{locale:"en-US"}}});
I.DateTimeFormat=function DateTimeFormat(l,o){if(!(this instanceof DateTimeFormat))return new DateTimeFormat(l,o);this.o=o||{}};
d(I.DateTimeFormat.prototype,{format:function format(x){return(x===undefined?new Date():new Date(x)).toLocaleDateString()},resolvedOptions:function(){return{locale:"en-US",timeZone:"UTC",calendar:"gregory"}}});
I.Collator=function Collator(){if(!(this instanceof Collator))return new Collator()};
d(I.Collator.prototype,{compare:function(a,b){return String(a).localeCompare(String(b))}});
I.PluralRules=function PluralRules(){if(!(this instanceof PluralRules))return new PluralRules()};
d(I.PluralRules.prototype,{select:function(n){return n===1?"one":"other"}});
globalThis.Intl=Intl=I;
var R={};
d(R,{apply:function apply(f,t,a){return Function.prototype.apply.call(f,t,a)},
construct:function construct(F,a){return new F(...a)},
defineProperty:function defineProperty(o,k,a){try{Object.defineProperty(o,k,a);return true}catch(e){return false}},
deleteProperty:function deleteProperty(o,k){return delete o[k]},
get:function get(o,k){return o[k]},
set:function set(o,k,v){o[k]=v;return true},
has:function has(o,k){return k in o},
getPrototypeOf:function getPrototypeOf(o){return Object.getPrototypeOf(o)},
setPrototypeOf:function setPrototypeOf(o,p){try{Object.setPrototypeOf(o,p);return true}catch(e){return false}},
getOwnPropertyDescriptor:function getOwnPropertyDescriptor(o,k){return Object.getOwnPropertyDescriptor(o,k)},
ownKeys:function ownKeys(o){return Object.getOwnPropertyNames(o)},
isExtensible:function isExtensible(o){return Object.isExtensible(o)},
preventExtensions:function preventExtensions(o){Object.preventExtensions(o);return true}});
globalThis.Reflect=Reflect=R;
})();
