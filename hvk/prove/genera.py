#!/usr/bin/env python3
"""Programmi di calcolo GLSL a caso, dal risultato certo: genera.py SEME QUANTI CARTELLA (li fa correre gara.py).

I float si tengono piccoli e con pochi bit, o passano solo da conti esatti: due traduttori giusti danno le stesse parole. Memorie: 0 dove
si scrive, 1 da dove si legge, 2 un blocco di 256 byte, e 64 byte di costanti."""
import os
import random
import sys


class Gen:
    def __init__(s, seed):
        s.r = random.Random(seed); s.n = 0; s.out = []; s.ind = 1
        s.funs = []            # (nome, ritorno, [(qual, tipo)])
        s.structs = {}
    def new(s, p='x'):
        s.n += 1; return f"{p}{s.n}"
    SC = ['int', 'uint', 'float', 'bool']
    V = {'int': 'ivec', 'uint': 'uvec', 'float': 'vec', 'bool': 'bvec'}
    def base(s, t):
        for b, v in s.V.items():
            if t == b: return b, 1
            if t[:-1] == v: return b, int(t[-1])
        return None, 0
    def vec(s, b, n): return b if n == 1 else f"{s.V[b]}{n}"
    def rtype(s, boolean=True):
        b = s.r.choice(['int', 'int', 'uint', 'float', 'float'] + (['bool'] if boolean else []))
        return s.vec(b, s.r.choice([1, 1, 1, 2, 3, 4]))
    # ambiente: lista di (nome, tipo, scrivibile). tipo può essere ('arr', t, n) o ('st', nome)
    def leaves(s, env, t, write=False):
        """espressioni-luogo di tipo t"""
        L = []
        for (n, ty, w) in env:
            if write and not w: continue
            for (e, ety) in s.places(n, ty): 
                if ety == t: L.append(e)
                else:
                    b, k = s.base(ety); b2, k2 = s.base(t)
                    if b == b2 and k > 1 and k2 <= k:
                        if write:
                            sw = ''.join(s.r.sample('xyzw'[:k], k2))
                        else: sw = ''.join(s.r.choice('xyzw'[:k]) for _ in range(k2))
                        L.append(f"{e}.{sw}")
        return L
    def places(s, n, ty):
        if isinstance(ty, str): yield n, ty; return
        if ty[0] == 'arr':
            i = s.r.randrange(ty[2])
            idx = str(i) if s.r.random() < .4 or not s.idx else f"{s.r.choice(s.idx)}&{ty[2]-1}"
            yield from s.places(f"{n}[{idx}]", ty[1])
        elif ty[0] == 'st':
            for (m, t) in s.structs[ty[1]]: yield from s.places(f"{n}.{m}", t)
    def lit(s, b):
        r = s.r
        if b == 'int': return str(r.choice([0, 1, 2, 3, -1, 5, 7, r.randrange(-100, 100), r.randrange(-2**31+1, 2**31)]))
        if b == 'uint': return f"{r.choice([0, 1, 2, 3, 5, 31, r.randrange(200), r.randrange(2**32)])}u"
        if b == 'float': return r.choice(['0.0', '1.0', '0.5', '-2.0', '3.25', f"{r.randrange(-400,400)/8}"])
        return r.choice(['true', 'false'])
    def expr(s, t, env, d):
        r = s.r; b, k = s.base(t)
        if d <= 0 or r.random() < .12:
            L = s.leaves(env, t)
            if L and r.random() < .85: return r.choice(L)
            if k == 1: return s.lit(b)
            return f"{t}({', '.join(s.lit(b) for _ in range(k))})"
        E = lambda tt, dd=1: s.expr(tt, env, d - dd)
        fs = [f for f in s.funs if f[1] == t and all(q == 'in' for q, _ in f[2])]
        if fs and r.random() < .1:
            f = r.choice(fs); return f"{f[0]}({', '.join(E(p, 2) for _, p in f[2])})"
        x = r.random()
        if x < .08: 
            c = E('bool'); return f"({c} ? {E(t)} : {E(t)})"
        if x < .14 and k > 1:
            # costruttore da pezzi
            p, left = [], k
            while left: 
                m = r.randint(1, left); p.append(E(s.vec(b, m), 2)); left -= m
            return f"{t}({', '.join(p)})"
        if x < .2:
            # conversione
            b2 = r.choice(['int', 'uint', 'float', 'bool'])
            if b == 'float' and b2 in ('int', 'uint'): return f"{t}({E(s.vec(b2,k))} & {s.vec(b2,k)}(255{'u' if b2=='uint' else ''}))"
            if b in ('int', 'uint') and b2 == 'float': return f"{t}(clamp({E(s.vec(b2,k))}, {'-1000.0' if b=='int' else '0.0'}, 1000.0))"
            return f"{t}({E(s.vec(b2,k))})"
        if b in ('int', 'uint'):
            u = 'u' if b == 'uint' else ''
            o = r.randrange(16)
            if o < 5: return f"({E(t)} {r.choice(['+','-','*','&','|','^'])} {E(t)})"
            if o == 5: return f"({E(t)} / (({E(t)} & {t}(15{u})) + {t}(1{u})))"
            if o == 6: 
                if b=='int': return f"((({E(t)}) & {t}(0x7fffffff)) % (({E(t)} & {t}(15{u})) + {t}(1{u})))"
                return f"({E(t)} % (({E(t)} & {t}(15{u})) + {t}(1{u})))"
            if o == 7: return f"({E(t)} {r.choice(['<<','>>'])} ({E(t)} & {t}(31{u})))"
            if o == 8: return f"{r.choice(['min','max'])}({E(t)}, {E(t)})"
            if o == 9: return f"{'(- ' if r.random()<.5 else '(~'}{E(t)})"
            if o == 10: return f"bitfieldReverse({E(t)})"
            if o == 11: 
                a = r.randrange(32); n = r.randint(0, 32 - a); return f"bitfieldExtract({E(t)}, {a}, {n})"
            if o == 12:
                a = r.randrange(32); n = r.randint(0, 32 - a); return f"bitfieldInsert({E(t)}, {E(t)}, {a}, {n})"
            if o == 13 and (b != 'int' or k > 1 or r.random() < .5): return (f"abs({E(t)})" if b == 'int' else f"({E(t)} + {t}(1u))")
            if o == 13 and k == 1 and b == 'int' and r.random() < .5: return f"v[{E(t)}]"
            if o == 14 and b == 'int': return f"{r.choice(['findLSB','bitCount'])}({E(r.choice([t, s.vec('uint',k)]))})" if r.random() < .6 else f"findMSB({E(t)} ^ pc.a)"
            if o == 15 and k > 1: return f"({E(t)} * {E(b)})"
            return f"({E(t)} + {E(t)})"
        if b == 'float':
            o = r.randrange(14)
            c = lambda e: f"clamp({e}, -1000.0, 1000.0)"
            if o < 4: return f"({E(t)} {r.choice(['+','-'])} {E(t)})"
            if o < 7: return c(f"{E(t)} * {E(t)}")
            if o == 7: return f"{r.choice(['min','max'])}({E(t)}, {E(t)})"
            if o == 8: return f"{r.choice(['abs','floor','ceil','trunc','sign','roundEven'])}({E(t)})"
            if o == 9: return f"(- {E(t)})"
            if o == 10: return f"step({E(t)}, {E(t)})"
            if o == 11: return f"fract({E(t)})"
            if o == 12: return f"mix({E(t)}, {E(t)}, {s.vec('bool',k)}({E(s.vec('bool',k))}))"
            if k > 1: return c(f"{E(t)} * {E(b)}")
            return f"({E(t)} + {E(t)})"
        # bool
        o = r.randrange(8)
        if k == 1:
            if o < 4:
                b2 = r.choice(['int', 'uint', 'float']); return f"({E(b2)} {r.choice(['<','>','<=','>=','==','!='])} {E(b2)})"
            if o < 6: return f"({E('bool')} {r.choice(['&&','||','^^'])} {E('bool')})"
            if o == 6: return f"(!{E('bool')})"
            return f"{r.choice(['any','all'])}({E('bvec'+str(r.randint(2,4)))})"
        if o < 6:
            b2 = r.choice(['int', 'uint', 'float']); f = r.choice(['lessThan', 'lessThanEqual', 'greaterThan', 'greaterThanEqual', 'equal', 'notEqual'])
            return f"{f}({E(s.vec(b2,k))}, {E(s.vec(b2,k))})"
        return f"not({E(t)})"
    def p(s, x): s.out.append('  ' * s.ind + x)
    def decl(s, t, n, e): s.p(f"{'precise ' if s.base(t)[0]=='float' else ''}{t} {n} = {e};")
    def cond(s, env): return s.expr('bool', env, 2)
    def block(s, env, d, n, loop, ret):
        env = list(env); idx = list(s.idx)
        for _ in range(n): s.stmt(env, d, loop, ret)
        s.idx = idx
    def stmt(s, env, d, loop, ret):
        """loop: None | 'ciclo' | 'scelta'  (che cosa rompe break, e se c'è un ciclo per continue)"""
        r = s.r; x = r.random()
        if x < .18:
            t = s.rtype(); n = s.new(); s.decl(t, n, s.expr(t, env, 3)); env.append((n, t, True)); return
        if x < .22:
            t = s.rtype(False); k = r.choice([2, 4, 8]); n = s.new('a')
            s.p(f"{t} {n}[{k}] = {t}[{k}]({', '.join(s.expr(t, env, 1) for _ in range(k))});"); env.append((n, ('arr', t, k), True)); return
        if x < .25 and s.structs:
            st = r.choice(list(s.structs)); n = s.new('s')
            def ini(t):
                if isinstance(t, str): return s.expr(t, env, 1)
                if t[0] == 'arr': return f"{t[1]}[{t[2]}]({', '.join(ini(t[1]) for _ in range(t[2]))})"
                return f"{t[1]}({', '.join(ini(m) for _, m in s.structs[t[1]])})"
            s.p(f"{st} {n} = {ini(('st', st))};"); env.append((n, ('st', st), True)); return
        if x < .6 or d <= 0:
            for _ in range(8):
                t = s.rtype(); L = s.leaves(env, t, True)
                if L: 
                    l = r.choice(L); s.p(f"{l} = {s.expr(t, env, 3)};"); return
            return
        if x < .66 and any(q != 'in' for f in s.funs for q, _ in f[2]):
            f = r.choice([f for f in s.funs if any(q != 'in' for q, _ in f[2])]); a = []; usati = set()
            for q, t in f[2]:
                if q == 'in': a.append(s.expr(t, env, 1))
                else:
                    n = s.new(); s.decl(t, n, s.expr(t, env, 1)); env.append((n, t, True)); a.append(n)
            c = f"{f[0]}({', '.join(a)})"
            if f[1] != 'void':
                n = s.new(); s.decl(f[1], n, c); env.append((n, f[1], True))
            else: s.p(c + ';')
            return
        if x < .8:
            if r.random() < .03:
                # Tante condizioni una dentro l'altra: più di quante la nostra lingua ne apra.
                funs, s.funs = s.funs, []
                for k in range(r.randint(8, 22)):
                    s.p(f"{'} else ' if k else ''}if ({s.cond(env)}) {{"); s.ind += 1; s.block(env, 0, r.randint(1, 2), None, None); s.ind -= 1
                s.p("}"); s.funs = funs; return
            s.p(f"if ({s.cond(env)}) {{"); s.ind += 1; s.block(env, d-1, r.randint(1, 3), loop, ret); s.ind -= 1
            if r.random() < .5: s.p("} else {"); s.ind += 1; s.block(env, d-1, r.randint(1, 3), loop, ret); s.ind -= 1
            s.p("}"); return
        if x < .9:
            k = r.randint(1, 5); i = s.new('i'); f = r.random()
            if f < .6: s.p(f"for (int {i} = 0; {i} < {k}; {i}++) {{")
            elif f < .8: s.p(f"int {i} = 0; while ({i}++ < {k}{' && ' + s.cond(env) if r.random()<.5 else ''}) {{")
            else: s.p(f"int {i} = 0; do {{")
            env2 = env + [(i, 'int', False)]; old = list(s.idx); s.idx.append(i); s.ind += 1
            for _ in range(r.randint(1, 4)):
                s.stmt(env2, d-1, 'ciclo', ret)
            s.ind -= 1; s.idx = old
            s.p("}" if f < .8 else f"}} while (++{i} < {k}{' && ' + s.cond(env) if r.random()<.5 else ''});"); return
        if x < .95:
            s.p(f"switch ({s.expr('int', env, 2)} & {r.choice([1,3,7])}) {{"); s.ind += 1
            cs = r.sample(range(8), r.randint(1, 5)); 
            if r.random() < .7: cs.insert(r.randint(0, len(cs)), None)
            for q, c in enumerate(cs):
                s.p("default:" if c is None else f"case {c}:"); s.ind += 1
                s.p("{"); s.ind += 1; s.block(env, d-1, r.randint(1, 2), ('scelta', loop), ret); s.ind -= 1; s.p("}")
                if r.random() < .75 or q == len(cs)-1: s.p("break;")
                s.ind -= 1
            s.ind -= 1; s.p("}"); return
        # salti
        c = s.cond(env); inciclo = loop == 'ciclo' or (isinstance(loop, tuple) and 'ciclo' in str(loop))
        o = []
        if loop is not None: o.append('break;')
        if inciclo: o.append('continue;')
        if ret is not None: o += [ret(env)]
        if o: s.p(f"if ({c}) {{ {r.choice(o)} }}")
    def fun(s):
        r = s.r; n = s.new('f'); rt = r.choice(['void'] + [s.rtype() for _ in range(3)])
        ps = [(r.choice(['in', 'in', 'in', 'out', 'inout']), s.rtype()) for _ in range(r.randint(1, 3))]
        env = []; names = []
        for q, t in ps: x = s.new('p'); names.append(f"{q} {'precise ' if s.base(t)[0]=='float' else ''}{t} {x}"); env.append((x, t, True, q))
        s.ind = 0; s.p(f"{'precise ' if s.base(rt)[0]=='float' else ''}{rt} {n}({', '.join(names)}) {{"); s.ind = 1; s.idx = []
        for x, t, _, q in env:
            if q == 'out': s.p(f"{x} = {t}({s.lit(s.base(t)[0])});")
        env = [e[:3] for e in env] + s.glob
        ret = (lambda e: 'return;') if rt == 'void' else (lambda e: f"return {s.expr(rt, e, 2)};")
        s.block(env, 2, r.randint(2, 6), None, ret)
        def torna(d):
            """in fondo, o in tutte e due le strade di un ramo: allora in fondo non si arriva mai"""
            if d == 0 or r.random() < .7: return s.p(ret(env))
            for k, testa in enumerate([f"if ({s.cond(env)}) {{", "} else {"]):
                s.p(testa); s.ind += 1; s.block(env, 1, r.randint(0, 2), None, ret); torna(d - 1); s.ind -= 1
            s.p("}")
        torna(2)
        s.ind = 0; s.p("}"); s.funs.append((n, rt, ps))
    MAT = ['mat2', 'mat3', 'mat4', 'mat2x3', 'mat3x2', 'mat4x3', 'mat3x4', 'mat2x4', 'mat4x2']
    def dim(s, m): return (int(m[3]), int(m[5]) if len(m) > 4 else int(m[3]))
    def tondo(s, t, env): return f"floor(clamp({s.expr(t, env, 2)}, -60.0, 60.0))"
    def matrice(s, env):
        r = s.r; m = r.choice(s.MAT); c, k = s.dim(m); n = s.new('m')
        s.p(f"precise {m} {n} = {m}({', '.join(s.tondo(s.vec('float', k), env) for _ in range(c))});")
        for _ in range(r.randint(0, 2)):
            f = r.random(); i, j = r.randrange(c), r.randrange(k); d = r.choice([str(i), f"min(x0&3,{c-1})"])
            if f < .4: s.p(f"{n}[{d}][{j}] = {s.tondo('float', env)};")
            elif f < .7: s.p(f"{n}[{d}] = {s.tondo(s.vec('float', k), env)};")
            else: s.p(f"{n} = {n} {r.choice(['+', '-'])} {m}({s.lit('float')});")
        f = r.random(); v = s.new()
        nome = lambda c, k: f"mat{c}" if c == k else f"mat{c}x{k}"
        if f < .3: s.decl(s.vec('float', k), v, f"{n} * {s.tondo(s.vec('float', c), env)}"); env.append((v, s.vec('float', k), True))
        elif f < .6: s.decl(s.vec('float', c), v, f"{s.tondo(s.vec('float', k), env)} * {n}"); env.append((v, s.vec('float', c), True))
        elif f < .8:
            q = r.randint(2, 4); w = s.new('m')
            s.p(f"precise {nome(q, k)} {w} = {n} * {nome(q, c)}({', '.join(s.tondo(s.vec('float', c), env) for _ in range(q))});")
            s.decl(s.vec('float', k), v, f"{w}[{r.randrange(q)}]"); env.append((v, s.vec('float', k), True))
        else:
            s.decl(s.vec('float', c), v, f"transpose({n})[{r.randrange(k)}]"); env.append((v, s.vec('float', c), True))
        return n, m
    def memoria(s):
        r = s.r; mem = []
        for j in range(r.randint(1, 5)):
            f = r.random(); q = ''
            if f < .3: mem.append((f"e{j}", r.choice(s.MAT), q, 0))
            elif f < .5: mem.append((f"e{j}", r.choice(s.MAT), q, r.choice([2, 3])))
            elif f < .7: mem.append((f"e{j}", s.rtype(False), '', r.choice([2, 4])))
            else: mem.append((f"e{j}", s.rtype(False), '', 0))
        s.mem = mem
        return "struct Z { " + ' '.join(f"{q}{t} {n}{f'[{k}]' if k else ''};" for n, t, q, k in mem) + " };"
    def scrivi_memoria(s, env):
        r = s.r
        for n, t, q, k in s.mem:
            for i in ([None] if not k else r.sample(range(k), r.randint(1, k))):
                e = f"z[x0].{n}" + ('' if i is None else f"[{i if r.random() < .5 else f'(x0+{i})%{k}'}]")
                if t.startswith('mat'):
                    c, w = s.dim(t); f = r.random()
                    if f < .4: s.p(f"{e} = {t}({', '.join(s.tondo(s.vec('float', w), env) for _ in range(c))});")
                    elif f < .7: s.p(f"{e}[{r.choice([str(r.randrange(c)), f'min(x0&3,{c-1})'])}] = {s.tondo(s.vec('float', w), env)};")
                    else: s.p(f"{e}[{r.randrange(c)}][min(x0&3,{w-1})] = {s.tondo('float', env)};")
                    if r.random() < .5:
                        v = s.new(); s.decl(s.vec('float', w), v, f"{e}[{r.randrange(c)}]"); env.append((v, s.vec('float', w), True))
                else:
                    b, w = s.base(t); x = s.expr(t, env, 2)
                    if b == 'float': x = f"mix({x}, {t}(0.0), equal({x}, {t}(0.0)))" if w > 1 else f"(({x}) == 0.0 ? 0.0 : {x})"
                    if w > 1 and r.random() < .3 and b != 'float': s.p(f"{e}[min(x0&3,{w-1})] = {s.expr(b, env, 1)};")
                    else: s.p(f"{e} = {x};")
                    if r.random() < .5: v = s.new(); s.decl(t, v, e); env.append((v, t, True))
    def gruppo(s, env):
        """memoria del gruppo: ognuno scrive il suo posto, si aspetta, si legge quello di un altro; poi conti di tutti insieme"""
        r = s.r; t, a = s.shared[r.randrange(len(s.shared))]; b, k = s.base(t)
        s.p(f"{a}[gl_LocalInvocationIndex] = {s.expr(t, env, 2)};"); s.p("barrier();")
        n = s.new(); s.decl(t, n, f"{a}[(gl_LocalInvocationIndex + {r.randrange(1, 9)}u) % {s.fili}u]"); env.append((n, t, True)); s.p("barrier();")
        if r.random() < .6:
            f = r.choice(['Add', 'Min', 'Max', 'And', 'Or', 'Xor']); w = r.choice([1, 2, 4])
            s.p(f"tot[gl_LocalInvocationIndex & {w-1}u] = {s.lit('int')};"); s.p("barrier();")
            s.p(f"tot[gl_LocalInvocationIndex & {w-1}u] = 5;"); s.p("barrier();")
            s.p(f"atomic{f}(tot[{s.expr('uint', env, 1)} & {min(w, s.fili)-1 if min(w, s.fili) in (1,2,4) else 0}u], {s.expr('int', env, 2)});"); s.p("barrier();")
            n = s.new(); s.decl('int', n, f"tot[gl_LocalInvocationIndex & {min(w, s.fili)-1 if min(w, s.fili) in (1,2,4) else 0}u]"); env.append((n, 'int', True)); s.p("barrier();")
        if r.random() < .5: s.p(f"atomicAdd(o[{112 + r.randrange(4) * 4} + ({s.expr('int', env, 1)} & 3)], {s.expr('uint', env, 1)});")
    def programma(s):
        r = s.r; lx, ly = r.choice([(8, 1), (4, 2), (1, 1), (5, 3), (16, 1)]); s.fili = lx * ly
        s.p0 = [f"#version 450", f"layout(local_size_x={lx}, local_size_y={ly}) in;", s.memoria(), f"layout(std430,binding=0{r.choice(['', ', row_major'])}) buffer O {{ uint o[128]; Z z[]; }};", "layout(std430,binding=1) readonly buffer I { int v[]; };",
             "layout(std140,binding=2) uniform U { ivec4 k[4]; vec3 q; float w; } u;", "layout(push_constant) uniform P { int a; uint b; ivec2 c; } pc;"]
        for _ in range(r.randint(0, 2)):
            n = s.new('S'); ms = []
            for j in range(r.randint(1, 4)):
                t = s.rtype(False)
                if r.random() < .25: t = ('arr', t, r.choice([2, 4]))
                elif r.random() < .15 and s.structs: t = ('st', r.choice(list(s.structs)))
                ms.append((f"m{j}", t))
            s.structs[n] = ms
            f = lambda m, t: f"{t} {m};" if isinstance(t, str) else (f"{t[1]} {m}[{t[2]}];" if t[0] == 'arr' else f"{t[1]} {m};")
            s.p0.append(f"struct {n} {{ {' '.join(f(m, t) for m, t in ms)} }};")
        s.p0.append("uint bitsf(float x) { return x == 0.0 ? 0u : floatBitsToUint(x); }")
        s.glob = []
        for _ in range(r.randint(0, 3)):
            t = s.vec(r.choice(['int', 'uint']), r.choice([1, 1, 2, 3, 4])); n = s.new('g'); s.p0.append(f"{t} {n} = {t}({s.lit(s.base(t)[0])});"); s.glob.append((n, t, True))
        s.glob += [('pc.a', 'int', False), ('pc.b', 'uint', False), ('pc.c', 'ivec2', False), ('u.k', ('arr', 'ivec4', 4), False)]
        for _ in range(r.randint(0, 3)): s.fun()
        s.shared = [(s.rtype(False), s.new('w')) for _ in range(r.randint(1, 2))]
        if r.random() < .35: s.p0 += [f"shared {t} {n}[{s.fili}];" for t, n in s.shared] + ["shared int tot[4];"]
        else: s.shared = []
        s.ind = 0; s.p("void main() {"); s.ind = 1; s.idx = ['x0']
        s.p("int x0 = int(gl_GlobalInvocationID.x + gl_GlobalInvocationID.y * gl_NumWorkGroups.x * gl_WorkGroupSize.x);")
        env = [('x0', 'int', False), ('gl_LocalInvocationIndex', 'uint', False), ('gl_WorkGroupID', 'uvec3', False)] + list(s.glob)
        for j in range(4):
            t = s.vec(r.choice(['int', 'uint', 'float']), r.choice([1, 2, 4])); b, k = s.base(t); n = s.new()
            c = [f"v[(x0 * 7 + {r.randrange(200)}) & 255]" for _ in range(k)]
            if b == 'float': c = [f"float({x} & 1023) * 0.125 - 60.0" for x in c]
            s.decl(t, n, f"{t}({', '.join(c)})"); env.append((n, t, True))
        base = list(env)
        for _ in range(r.randint(4, 12)):
            f = r.random()
            if f < .1: s.matrice(env)
            elif f < .3 and s.shared: s.gruppo(env)
            else: s.stmt(env, 3, None, None)
        if r.random() < .6: s.scrivi_memoria(env)
        if r.random() < .2: s.p(f"z[({s.expr('int', env, 1)} & 0xffff) | 0x10000].{s.mem[0][0]}{'[0]' if s.mem[0][3] else ''} = {s.mem[0][1]}(1);")
        if r.random() < .2: s.p(f"o[({s.expr('int', env, 1)} & 0xffff) | 0x10000] = 7u; atomicAdd(o[(x0 & 0xffff) | 0x10000], 1u);")
        s.p("uint h = 0u;")
        def esce(e, t):
            if isinstance(t, str):
                b, k = s.base(t)
                for j in range(k):
                    x = e if k == 1 else f"{e}.{'xyzw'[j]}"
                    x = {'int': f"uint({x})", 'uint': x, 'bool': f"uint({x})", 'float': f"bitsf({x})"}[b]
                    s.p(f"h = h * 31u + {x};")
            elif t[0] == 'arr': [esce(f"{e}[{i}]", t[1]) for i in range(t[2])]
            else: [esce(f"{e}.{m}", mt) for m, mt in s.structs[t[1]]]
        for j, (n, t, w) in enumerate([e for e in env if e[2]]):
            esce(n, t)
        s.p("o[x0] = h;"); s.ind = 0; s.p("}")
        return '\n'.join(s.p0 + s.out) + '\n'
if __name__ == '__main__':
    seed, n, d = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
    os.makedirs(d, exist_ok=True)
    for k in range(seed, seed + n):
        open(f"{d}/{k}.comp", 'w').write(Gen(k).programma())
