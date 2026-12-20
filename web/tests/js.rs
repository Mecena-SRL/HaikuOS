use web::js::{Interp, Value};

fn run(src: &str) -> String {
    let mut it = Interp::new();
    match it.eval_source(src) {
        Ok(v) => it.show(&v),
        Err(e) => alloc_err(e),
    }
}
fn alloc_err(e: String) -> String {
    format!("ERR {e}")
}
fn log(src: &str) -> Vec<String> {
    let mut it = Interp::new();
    it.eval_source(src).unwrap_or_else(|e| panic!("{e}"));
    it.run_timers(100).ok();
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
    assert!(run("class A {}").contains("classi"));
    let mut it = Interp::new();
    assert!(matches!(it.eval_source("1"), Ok(Value::Num(_))));
}
