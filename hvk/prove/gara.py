#!/usr/bin/env python3
"""Gli stessi programmi di calcolo sul Vulkan di Mesa e sul nostro traduttore: devono dare le stesse parole.

  gara.py SEME QUANTI [opt]      programmi a caso di genera.py (opt: passati prima da `spirv-opt -O`)
  gara.py riduci FILE.comp [opt] toglie righe da un programma finché le due risposte restano diverse (ERR=testo: finché dà quell'errore)

Con ICD=manifesto.json i nostri passano dalla libreria Vulkan intera (`icd/`), non solo dal traduttore. Vuole glslang-tools, spirv-tools, libvulkan-dev, mesa-vulkan-drivers, numpy. I file vanno in /tmp/gara."""
import numpy as np, os, subprocess as sp, sys
from concurrent.futures import ThreadPoolExecutor
QUI = os.path.dirname(os.path.abspath(__file__)); D = '/tmp/gara'; GRUPPI = '3 2 1 16384'
MESA = dict(os.environ, VK_DRIVER_FILES='/usr/share/vulkan/icd.d/lvp_icd.json')
NOI = QUI + '/../target/release/examples/calcola'

def prepara():
    os.makedirs(D, exist_ok=True)
    sp.run(['cargo', 'build', '-q', '--release', '--example', 'calcola'], cwd=QUI + '/..', check=True)
    sp.run(['cc', '-O1', '-w', '-o', D + '/vkcalc', QUI + '/vkcalc.c', '-lvulkan'], check=True)
    v, x = 1, []
    for _ in range(1024): v = (v * 1664525 + 1013904223) & 0xffffffff; x.append(v ^ v >> 15)
    np.array(x, '<u4').tofile(D + '/entra')

def compila(comp, spv, opt):
    r = sp.run(['glslangValidator', '-V', '--target-env', 'vulkan1.1', '-o', spv, comp], capture_output=True)
    if r.returncode == 0 and opt: r = sp.run(['spirv-opt', '-O', spv, '-o', spv], capture_output=True)
    return r.returncode == 0

def corri(nomi):
    """Le due risposte di ogni programma (None se non c'è), e ciò che ha detto il nostro."""
    riga = lambda e: ''.join(f'{n}.spv {D}/entra {n}.{e} {GRUPPI}\n' for n in nomi)
    for n in nomi:
        for e in ('mesa', 'noi'):
            if os.path.exists(f'{n}.{e}'): os.remove(f'{n}.{e}')
    m = sp.Popen([D + '/vkcalc'], stdin=sp.PIPE, text=True, env=MESA); m.stdin.write(riga('mesa')); m.stdin.close()
    icd = os.environ.get('ICD')
    detto = sp.run([D + '/vkcalc' if icd else NOI], input=riga('noi'), text=True, capture_output=True, env=dict(os.environ, VK_DRIVER_FILES=icd or '')); m.wait()
    def leggi(f):
        if not os.path.exists(f): return None
        v = np.fromfile(f, '<u4'); v[128:][v[128:] == 0x80000000] = 0  # il segno dello zero non conta
        return v
    return [(leggi(n + '.mesa'), leggi(n + '.noi')) for n in nomi], detto.stdout + detto.stderr

def diverso(v): return v[0] is not None and v[1] is not None and (v[0] != v[1]).any()

def riduci(src, opt):
    err = os.environ.get('ERR')
    def prova(righe):
        open(D + '/r.comp', 'w').write('\n'.join(righe))
        if not compila(D + '/r.comp', D + '/r.spv', opt): return False
        v, detto = corri([D + '/r'])
        return err in detto if err else diverso(v[0])
    def chiude(i):
        k = 0
        for j in range(i, len(src)):
            k += src[j].count('{') - src[j].count('}')
            if k == 0 and j > i: return j
    assert prova(src), 'non si riproduce'
    cambia = True
    while cambia:
        cambia, n = False, max(1, len(src) // 4)
        while n:
            i = 0
            while i < len(src):
                if prova(t := src[:i] + src[i + n:]): src, cambia = t, True
                else: i += n
            n //= 2
        i = 0
        while i < len(src):
            if src[i].count('{') > src[i].count('}') and (j := chiude(i)):
                for t in (src[:i] + src[j + 1:], src[:i] + src[i + 1:j] + src[j + 1:]):
                    if prova(t): src, cambia = t, True; break
            i += 1
        for i in range(len(src)):  # al posto di ogni parentesi un numero
            k = 0
            while k < len(src[i]):
                s, q = src[i], 0
                if s[k] == '(':
                    for j in range(k, len(s)):
                        q += (s[j] == '(') - (s[j] == ')')
                        if q == 0: break
                    a = k
                    while a and (s[a - 1].isalnum() or s[a - 1] == '_'): a -= 1
                    for p in ('0', '1', '0.0', 'true', 'false'):
                        t = s[:a] + p + s[j + 1:]
                        if q == 0 and len(t) < len(s) and prova(src[:i] + [t] + src[i + 1:]): src[i], cambia, k = t, True, -1; break
                k += 1
    print('\n'.join(r for r in src if r.strip()))

opt = 'opt' in sys.argv; prepara()
if sys.argv[1] == 'riduci': riduci(open(sys.argv[2]).read().split('\n'), opt); sys.exit()
seme, quanti = int(sys.argv[1]), int(sys.argv[2])
sp.run([sys.executable, QUI + '/genera.py', str(seme), str(quanti), D], check=True)
nomi = [f'{D}/{k}' for k in range(seme, seme + quanti)]
with ThreadPoolExecutor(4) as p: validi = list(p.map(lambda n: compila(n + '.comp', n + '.spv', opt), nomi))
nomi = [n for n, v in zip(nomi, validi) if v]
v, detto = corri(nomi)
print(f'{len(nomi)} programmi: {sum(a is not None and b is not None and (a == b).all() for a, b in v)} uguali; diversi:', *[os.path.basename(n) for n, v in zip(nomi, v) if diverso(v)])
print('\n'.join(detto.split('\n')[:20]))
sys.exit(any(a is None or b is None or (a != b).any() for a, b in v))
