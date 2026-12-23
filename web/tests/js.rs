use web::js::{Interp, Value};

fn run(src: &str) -> String {
    let mut it = Interp::new();
    match it.eval_source(src) {
        Ok(v) => it.to_str(&v).map_or(String::new(), |s| s.as_str().into()),
        Err(e) => alloc_err(e),
    }
}
fn alloc_err(e: String) -> String {
    format!("ERR {e}")
}
fn log(src: &str) -> Vec<String> {
    let mut it = Interp::new();
    it.eval_source(src).unwrap_or_else(|e| panic!("{e}"));
    it.run_timers(100);
    it.log
}

#[test]
fn aritmetica_e_stringhe() {
    assert_eq!(run("1 + 2 * 3 - 4 / 2"), "5");
    assert_eq!(run("2 ** 3 ** 2"), "512");
    assert_eq!(run("'a' + 1 + 2"), "a12");
    assert_eq!(run("1 + 2 + 'a'"), "3a");
    assert_eq!(run("10 % 4 + (7 >> 1) + (5 & 3)"), "6");
    assert_eq!(run("`x${1 + 1}y${'z'}`"), "x2yz");
    assert_eq!(run("typeof 1 + typeof 'a' + typeof undefined + typeof null + typeof (() => 1)"), "numberstringundefinedobjectfunction");
    assert_eq!(run("0.1 + 0.2"), "0.30000000000000004");
    assert_eq!(run("1/0"), "Infinity");
}

#[test]
fn funzioni_chiusure_ricorsione() {
    assert_eq!(run("function fib(n){ return n < 2 ? n : fib(n-1) + fib(n-2) } fib(15)"), "610");
    assert_eq!(run("const mk = () => { let c = 0; return () => ++c }; const f = mk(); f(); f(); f()"), "3");
    assert_eq!(run("const fs = []; for (let i = 0; i < 3; i++) fs.push(() => i); fs.map(f => f()).join()"), "0,1,2");
    assert_eq!(run("function f(a, b = 10, ...r) { return a + b + r.length } f(1) + f(1, 2, 3, 4)"), "16");
    assert_eq!(run("var f = function g(n){ return n ? n * g(n-1) : 1 }; f(5)"), "120");
    assert_eq!(run("(function(){ return arguments.length })(1,2,3)"), "3");
}

#[test]
fn oggetti_prototipi_this() {
    assert_eq!(run("const o = {a: 1, b: {c: 2}, ['d' + 1]: 3}; o.a + o.b.c + o.d1"), "6");
    assert_eq!(run("function P(n){ this.n = n } P.prototype.get = function(){ return this.n }; new P(7).get()"), "7");
    assert_eq!(run("const o = { n: 5, f() { return this.n } }; o.f()"), "5");
    assert_eq!(run("function A(){}; const a = new A(); a instanceof A && !(a instanceof Array)"), "true");
    assert_eq!(run("const {a, b: {c}, ...r} = {a: 1, b: {c: 2}, x: 3, y: 4}; a + c + Object.keys(r).join('')"), "3xy");
    assert_eq!(run("const [x, , y = 9, ...z] = [1, 2, undefined, 4, 5]; x + y + z.length"), "12");
    assert_eq!(run("({...{a: 1}, b: 2}).a"), "1");
    assert_eq!(run("const o = {a: 1}; o?.b?.c"), "undefined");
    assert_eq!(run("null ?? 'd'"), "d");
    assert_eq!(run("function f(){ return this } f.call(5, 1) === undefined"), "false");
    assert_eq!(run("Math.max.apply(null, [1, 5, 3])"), "5");
    assert_eq!(run("const g = function(a,b){ return this.k + a + b }.bind({k: 1}, 2); g(3)"), "6");
}

#[test]
fn controllo_di_flusso() {
    assert_eq!(run("let s = 0; for (let i = 0; i < 10; i++) { if (i % 2) continue; if (i > 6) break; s += i } s"), "12");
    assert_eq!(run("let i = 0, s = 0; while (true) { if (++i > 4) break; s += i } s"), "10");
    assert_eq!(run("let i = 0; do { i++ } while (i < 5); i"), "5");
    assert_eq!(run("let s = ''; for (const k in {a: 1, b: 2}) s += k; for (const v of [1, 2]) s += v; s"), "ab12");
    assert_eq!(run("function f(x){ switch (x) { case 1: return 'a'; case 2: case 3: return 'b'; default: return 'c' } } f(1) + f(3) + f(9)"), "abc");
    assert_eq!(run("try { null.x } catch (e) { e instanceof TypeError }"), "true");
    assert_eq!(run("let r = ''; try { throw new Error('boom') } catch (e) { r = e.message } finally { r += '!' } r"), "boom!");
    assert_eq!(run("function f(){ try { return 1 } finally { log = 2 } } var log; f()"), "1");
    assert_eq!(run("x = 5; x"), "5");
    assert!(run("y.z").contains("ReferenceError"));
    assert!(run("const c = 1; c = 2").contains("constant"));
}

#[test]
fn array_e_stringhe_native() {
    assert_eq!(run("[3, 1, 2].sort().join('')"), "123");
    assert_eq!(run("[10, 9, 1].sort().join()"), "1,10,9");
    assert_eq!(run("[10, 9, 1].sort((a, b) => a - b).join()"), "1,9,10");
    assert_eq!(run("[1, 2, 3, 4].filter(x => x % 2).map(x => x * x).reduce((a, b) => a + b, 0)"), "10");
    assert_eq!(run("const a = [1, 2, 3, 4, 5]; a.splice(1, 2, 'x'); a.join()"), "1,x,4,5");
    assert_eq!(run("[1, 2, 3].slice(-2).concat([9]).indexOf(9)"), "2");
    assert_eq!(run("[1, [2, 3]].flat().length + Array.from('abc').length + Array(3).length"), "9");
    assert_eq!(run("const a = []; a[3] = 1; a.length"), "4");
    assert_eq!(run("'Hello, World'.split(', ').map(s => s.toUpperCase()).join('-')"), "HELLO-WORLD");
    assert_eq!(run("'abcdef'.slice(1, -1) + 'abc'.substring(2, 0) + ' x '.trim() + 'ab'.repeat(2) + '5'.padStart(3, '0')"), "bcdeabx" .to_string() + "abab005");
    assert_eq!(run("'a-b-c'.replaceAll('-', '+') + 'aaa'.replace('a', 'b')"), "a+b+cbaa");
    assert_eq!(run("'héllo'.length + 'abc'.indexOf('c') + 'abc'.charCodeAt(1)"), "105");
    assert_eq!(run("(255).toString(16) + (3.14159).toFixed(2) + parseInt('42px') + parseFloat('3.5e1x')"), "ff3.144235");
    assert_eq!(run("Math.floor(-1.5) + Math.ceil(1.2) + Math.round(2.5) + Math.abs(-3) + Math.sqrt(16) + Math.pow(2, 10)"), "1034");
}

#[test]
fn json_e_console() {
    assert_eq!(run("JSON.stringify({a: [1, 'x', null], b: {c: true}, u: undefined})"), r#"{"a":[1,"x",null],"b":{"c":true}}"#);
    assert_eq!(run("JSON.stringify([1, {a: 2}], null, 2)"), "[\n  1,\n  {\n    \"a\": 2\n  }\n]");
    assert_eq!(run(r#"const o = JSON.parse('{"a": [1, 2, {"b": "x\\ny"}], "c": -1.5e1}'); o.a[2].b.length + o.c"#), "-12");
    assert!(run("JSON.parse('{bad')").contains("SyntaxError"));
    assert_eq!(log("console.log('a', 1, [1, 'b'], {x: 2}); console.log(null, undefined)"), ["a 1 [ 1, 'b' ] { x: 2 }", "null undefined"]);
}

#[test]
fn timer_in_ordine_di_ritardo() {
    assert_eq!(log("setTimeout(() => console.log('b'), 20); setTimeout((x) => console.log('a' + x), 5, 1); console.log('s')"), ["s", "a1", "b"]);
}

#[test]
fn limiti_di_sicurezza() {
    assert!(run("while (true) {}").contains("tempo di esecuzione esaurito"));
    assert!(run("function f(){ return f() } f()").contains("Maximum call stack"));
    assert!(run("'x'.repeat(1e9)").contains("RangeError"));
    let mut it = Interp::new();
    assert!(matches!(it.eval_source("1"), Ok(Value::Int(1))));
}

#[test]
fn classi_ereditarieta_accessori() {
    assert_eq!(run("class A { constructor(n){ this.n = n } get dbl(){ return this.n * 2 } set dbl(v){ this.n = v / 2 } inc(){ this.n++; return this } static make(n){ return new A(n) } } const a = A.make(4); a.inc().dbl"), "10");
    assert_eq!(run("class A { constructor(n){ this.n = n } hi(){ return 'A' + this.n } } class B extends A { constructor(n){ super(n + 1); this.k = 1 } hi(){ return 'B' + super.hi() } } const b = new B(1); b.hi() + b.k + (b instanceof A) + (b instanceof B)"), "BA21truetrue");
    assert_eq!(run("class P { x = 5; #s = 7; y = this.x + 1; get s(){ return this.#s } static c = 3 } const p = new P(); p.x + p.y + p.s + P.c + Object.keys(p).join('')"), "21xy".replace("21", "21"));
    assert_eq!(run("class E extends Error { constructor(m){ super(m); this.name = 'E' } } try { throw new E('boom') } catch (e) { e.name + ':' + e.message + (e instanceof Error) }"), "E:boomtrue");
    assert_eq!(run("class D extends Object {} typeof D + typeof class {}"), "functionfunction");
    assert_eq!(run("const o = { _v: 1, get v(){ return this._v + 1 }, set v(x){ this._v = x } }; o.v = 10; o.v"), "11");
    assert_eq!(run("const o = {}; Object.defineProperty(o, 'z', { get(){ return 42 } }); o.z"), "42");
    assert_eq!(run("var f = function(){ return 1 }; var g = function f2(){ return typeof f2 }; g() + typeof f2"), "functionundefined");
}

#[test]
fn promise_async_await() {
    assert_eq!(
        log("const out = []; Promise.resolve(1).then(v => { out.push('a' + v); return v + 1 }).then(v => out.push('b' + v)); out.push('sync'); setTimeout(() => console.log(out.join()), 0)"),
        ["sync,a1,b2"]
    );
    assert_eq!(log("new Promise((res, rej) => rej(new Error('no'))).catch(e => console.log('c:' + e.message)).finally(() => console.log('f'))"), ["c:no", "f"]);
    assert_eq!(log("Promise.all([1, Promise.resolve(2), new Promise(r => setTimeout(() => r(3), 5))]).then(v => console.log(v.join('+')))"), ["1+2+3"]);
    assert_eq!(log("Promise.race([new Promise(r => setTimeout(() => r('lento'), 50)), new Promise(r => setTimeout(() => r('veloce'), 5))]).then(console.log)"), ["veloce"]);
    assert_eq!(log("Promise.allSettled([Promise.resolve(1), Promise.reject(2)]).then(r => console.log(r.map(x => x.status).join()))"), ["fulfilled,rejected"]);
    assert_eq!(
        log("const sleep = (ms, v) => new Promise(r => setTimeout(() => r(v), ms)); async function f(n) { const a = await sleep(10, n); const b = await sleep(5, a * 2); return a + b } f(3).then(v => console.log('f=' + v)); (async () => { try { await Promise.reject(new Error('x')) } catch (e) { console.log('catch ' + e.message) } })()"),
        ["catch x", "f=9"]
    );
    assert_eq!(log("class A { async m(){ return 7 } } new A().m().then(console.log); const o = { async k(){ return await 8 } }; o.k().then(console.log)"), ["7", "8"]);
    assert_eq!(run("typeof Promise + typeof (async () => 1)()"), "functionobject");
    assert!(log("async function f(){ await new Promise(() => {}) } f().catch(e => console.log('mai'))").is_empty());
}

#[test]
fn espressioni_regolari() {
    assert_eq!(run("/a(b+)c/.exec('xabbbcx')[1] + /^\\d{3}-\\d{2}$/.test('123-45') + /colou?r/i.test('COLOR')"), "bbbtruetrue");
    assert_eq!(run("'2024-12-20'.match(/(\\d+)-(\\d+)-(\\d+)/).slice(1).join('/')"), "2024/12/20");
    assert_eq!(run("'a1b22c333'.match(/\\d+/g).join()"), "1,22,333");
    assert_eq!(run("'hello world'.replace(/o/g, '0') + 'x'.replace(/x/, '[$&$&]') + 'John Smith'.replace(/(\\w+)\\s(\\w+)/, '$2, $1')"), "hell0 w0rld[xx]Smith, John");
    assert_eq!(run("'a-b_c d'.split(/[-_ ]/).join('|') + 'abc'.split(/(b)/).join('|')"), "a|b|c|da|b|c");
    assert_eq!(run("'abc'.replace(/b/, m => m.toUpperCase()) + 'aXbX'.replaceAll(/x/gi, '.')"), "aBca.b.");
    assert_eq!(run("const m = /(?<y>\\d{4})-(?<m>\\d\\d)/.exec('on 2024-12'); m.groups.y + m.groups.m + m.index"), "2024123");
    // Un'espressione che esplode si ferma, invece di bloccare tutto.
    assert!(run("/^(a+)+$/.test('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab')").contains("troppo lenta"));
    assert_eq!(run("/(\\w)\\1/.test('hello') + '' + /\\bfoo\\b/.test('a foo b') + /a(?=b)/.test('ab') + /a(?!b)/.test('ab')"), "truetruetruefalse");
    assert_eq!(run("let r = /a/g, s = 'aaa', n = 0; while (r.exec(s)) n++; n + '' + 'x'.search(/y/) + [...'a,b'.matchAll(/\\w/g)].length"), "3-12");
    assert_eq!(run("const a = 4, b = 2; a / b / 1"), "2");
    assert!(run("new RegExp('(')").contains("SyntaxError"));
}

#[test]
fn map_set_date() {
    assert_eq!(run("const m = new Map([['a', 1]]); m.set('b', 2).set('a', 3); m.size + m.get('a') + [...m.keys()].join() + m.has('z')"), "5a,bfalse");
    assert_eq!(run("const s = new Set([1, 2, 2, NaN, NaN]); s.add(3); s.size + [...s].join()"), "41,2,NaN,3");
    assert_eq!(run("const m = new Map(); const k = {}; m.set(k, 'v'); let r = ''; m.forEach((v, kk) => r += v + (kk === k)); for (const [a, b] of m) r += b; r"), "vtruev");
    assert_eq!(run("new Date(Date.UTC ? 0 : 0).toISOString()"), "1970-01-01T00:00:00.000Z");
    assert_eq!(run("const d = new Date('2024-12-20T10:30:15.250Z'); [d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds(), d.getDay()].join() + d.toISOString()"), "2024,11,20,10,30,15,52024-12-20T10:30:15.250Z");
    assert_eq!(run("new Date(2020, 1, 29, 12).toISOString()"), "2020-02-29T12:00:00.000Z");
}

#[test]
fn generatori_e_simboli() {
    assert_eq!(run("function* g(n) { for (let i = 0; i < n; i++) yield i * 2 } [...g(4)].join(',')"), "0,2,4,6");
    assert_eq!(run("const it = (function*(){ yield 1; yield* [2, 3] })(); const a = it.next().value; const b = it.next().value; a + b + it.next().value"), "6");
    assert_eq!(run("let s = 0; for (const x of (function*(){ yield 5; yield 6 })()) s += x; s"), "11");
    // Infinito: si ferma al tetto e si usa la parte raccolta.
    assert_eq!(run("function* nat(){ let i = 0; while (true) yield i++ } const it = nat(); it.next(); it.next().value"), "1");
    assert_eq!(run("const o = { [Symbol.iterator]() { let i = 0; return { next: () => ({ value: i, done: i++ >= 3 }) } } }; [...o].length"), "3");
    assert_eq!(run("Symbol('a') === Symbol('a')"), "false");
}

#[test]
fn freeze_di_un_oggetto_che_contiene_se_stesso() {
    // google.com: prima andava in panico (RefCell già preso in scrittura).
    assert_eq!(run("var o = {}; o.self = o; Object.freeze(o); Object.isFrozen(o)"), "true");
}

#[test]
fn funzioni_preparate_alla_prima_chiamata() {
    // Una funzione non chiamata subito si compila quando serve: deve vedere gli stessi nomi.
    assert_eq!(run("let a = 1; function f(x) { let b = 2; return function g(y) { return () => a + b + x + y } } a = 10; f(3)(4)()"), "19");
    assert_eq!(run("function f(undefined) { return () => typeof undefined } f(1)()"), "number");
    assert_eq!(run("function f() { const g = () => t; try { g() } catch (e) { return e.name } let t } f()"), "ReferenceError");
    assert_eq!(run("function f(a) { var b = 2; return function () { return eval('a + b') } } f(1)()"), "3");
    assert_eq!(run("class A { constructor() { this.n = 1 } m() { return 5 } }
        class B extends A { constructor() { const s = () => super(); s() } m() { return (() => super.m() + this.n)() } } new B().m()"), "6");
    assert_eq!(run("class P { #n = 3; a(o) { return (() => o.#n)() } b() { return eval('this.#n') } } const p = new P; p.a(p) + p.b()"), "6");
    assert_eq!(run("function f ( a ) { /* qui */ return a } String(f)"), "function f ( a ) { /* qui */ return a }");
    // Gli errori di scrittura si vedono subito, anche se nessuno la chiama.
    for s in ["function mai() { let a; let a }", "class P { m() { return this.#no } }", "class P { m() { return eval('this.#no') } } new P().m()"] {
        assert!(run(s).contains("SyntaxError"), "{s}: {}", run(s));
    }
}
