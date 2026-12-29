#!/usr/bin/env python3
"""Scrive src/vk.rs dal registro pubblico di Vulkan: solo i tipi, le costanti e le firme che i sorgenti qui accanto nominano, la tabella
delle funzioni `vk...` che definiscono, e come sono fatti i formati.

  vk.py [vk.xml]     (nel pacchetto libvulkan-dev, dalla versione 1.4.363; Khronos Group, Apache-2.0 OR MIT)"""
import os, re, sys
import xml.etree.ElementTree as ET
QUI = os.path.dirname(os.path.abspath(__file__))
R = ET.parse(sys.argv[1] if len(sys.argv) > 1 else '/usr/share/vulkan/registry/vk.xml').getroot()
nostra = lambda e: 'vulkan' in e.get('api', 'vulkan').split(',')
C = {'void': 'c_void', 'char': 'c_char', 'float': 'f32', 'double': 'f64', 'int8_t': 'i8', 'uint8_t': 'u8', 'int16_t': 'i16', 'uint16_t': 'u16', 'int32_t': 'i32', 'uint32_t': 'u32', 'int64_t': 'i64',
     'uint64_t': 'u64', 'size_t': 'usize', 'int': 'i32', 'xcb_window_t': 'u32', 'xcb_visualid_t': 'u32', 'Window': 'c_ulong', 'VisualID': 'c_ulong', 'DWORD': 'u32'}
OPACHI = {'Display', 'wl_display', 'wl_surface', 'xcb_connection_t', 'SECURITY_ATTRIBUTES'}
tipi, costanti, comandi = {}, {}, {}

for t in R.findall('types/type'):
    nome = t.get('name') or t.findtext('name') or t.findtext('proto/name')
    if nome and nostra(t) and nome not in tipi: tipi[nome] = t
def numero(v):
    v = v.strip('()'); inv = v.startswith('~'); v = v.lstrip('~')
    if 'F' in v and not v.startswith('0x') and '.' in v: return 'f32', v.rstrip('Ff')
    tipo = 'u64' if 'LL' in v else 'u32'; v = v.rstrip('UL')
    return tipo, ('!' if inv else '') + v
for e in R.findall("enums[@name='API Constants']/enum"):
    if e.get('value'): costanti[e.get('name')] = numero(e.get('value'))
def valore(e, tipo, numero_estensione=0):
    if e.get('alias'): return ('=', e.get('alias'))
    if e.get('bitpos'): return (tipo, f"1 << {e.get('bitpos')}")
    if e.get('value') and '"' in e.get('value'): return ('&str', e.get('value'))
    if e.get('value'): return (tipo, e.get('value').rstrip('UL'))
    if e.get('offset'):
        v = 1000000000 + (int(e.get('extnumber', numero_estensione)) - 1) * 1000 + int(e.get('offset'))
        return (tipo, ('-' if e.get('dir') else '') + str(v))
for g in R.findall('enums'):
    if g.get('type') in ('enum', 'bitmask'):
        for e in g.findall('enum'):
            if nostra(e): costanti[e.get('name')] = valore(e, g.get('name'))
for x in R.findall('feature') + R.findall('extensions/extension'):
    if not nostra(x) or x.get('supported') == 'disabled': continue
    for e in x.findall('require/enum'):
        if nostra(e) and e.get('extends') and e.get('name') not in costanti: costanti[e.get('name')] = valore(e, e.get('extends'), int(x.get('number', '0') if x.tag == 'extension' else 0))
        elif nostra(e) and (e.get('name', '').endswith('_EXTENSION_NAME') or e.get('name', '').endswith('_SPEC_VERSION')): costanti[e.get('name')] = valore(e, 'u32')
for c in R.findall('commands/command'):
    if not nostra(c): continue
    if c.get('alias'): comandi[c.get('name')] = c.get('alias')
    else: comandi[c.find('proto').findtext('name')] = c

usati, fatti, scritti, coda = {}, [], set(), []
def vuole(n):
    if n in tipi and n not in scritti and n not in C and n not in OPACHI: scritti.add(n); coda.append(n)
def tipo_c(e):
    """Il tipo di un membro o di un parametro, in Rust."""
    base = e.findtext('type'); testo = ''.join((e.text or '', *(x.tail or '' for x in e if x.tag != 'comment')))
    prima = (e.text or '') + (e.find('type').tail or ''); stelle = prima.count('*')
    r = C.get(base, 'c_void' if base in OPACHI else base); vuole(base)
    costi = ('const' in (e.text or ''), 'const' in (e.find('type').tail or ''))
    for k in range(stelle): r = f"*{'const' if (costi[0] if k == 0 else costi[1]) else 'mut'} {r}"
    dopo = (e.find('name').tail or '') + ''.join(f"[{x.text}]" if x.tag == 'enum' else '' for x in e)
    nomi = re.findall(r'\[(\w+)\]', dopo) if '[' in dopo else []
    for n in reversed(nomi):
        if not n.isdigit(): usati[n] = 1; n += ' as usize'
        r = f'[{r}; {n}]'
    return r, bool(nomi), ':' in dopo
RIS = {'type': 'type_', 'ref': 'ref_', 'in': 'in_', 'mut': 'mut_'}
def scrivi(n):
    t = tipi[n]; cat = t.get('category')
    if t.get('alias'): vuole(t.get('alias')); return f"pub type {n} = {t.get('alias')};"
    if cat == 'handle': return f"pub type {n} = " + ('*mut c_void;' if t.findtext('type') == 'VK_DEFINE_HANDLE' else 'u64;')
    if cat == 'enum': return f"pub type {n} = {'u64' if n.endswith('FlagBits2') or n.endswith('FlagBits2KHR') else 'u32' if 'FlagBits' in n else 'i32'};"
    if cat == 'bitmask' or cat == 'basetype': b = t.findtext('type'); vuole(b); return f"pub type {n} = {C.get(b, b)};"
    if cat == 'funcpointer': return f"pub type {n} = Option<unsafe extern \"system\" fn()>;"
    if cat in ('struct', 'union'):
        m = []
        for e in t.findall('member'):
            if not nostra(e): continue
            r, _, bit = tipo_c(e)
            if bit: raise SystemExit(f'{n}: campi di bit')
            nome = e.findtext('name'); m.append(f"pub {RIS.get(nome, nome)}: {r}")
        return f"#[repr(C)]\n#[derive(Clone, Copy)]\npub {cat} {n} {{ {', '.join(m)} }}"
    raise SystemExit(f'{n}: {cat}?')

sorgenti = {f[:-3]: open(f'{QUI}/src/{f}').read() for f in sorted(os.listdir(QUI + '/src')) if f.endswith('.rs') and f != 'vk.rs'}
testo = ''.join(sorgenti.values())
nostre = sorted((n, 'crate::' + (f + '::' if f != 'lib' else '') + n) for f, t in sorgenti.items() for n in re.findall(r'\bfn (vk[A-Z]\w+)\(', t))
nomi = set(re.findall(r'\b(?:PFN_)?[vV][kK]_?\w+', testo))
firme = []
for n in sorted(nomi):
    if n.startswith('PFN_vk') and n[4:] in comandi or n in comandi:
        n = n.removeprefix('PFN_'); c = comandi[n]
        while isinstance(c, str): c = comandi[c]
        if n in scritti: continue
        scritti.add(n); p = [f"{e.findtext('name')}: {'*const ' + tipo_c(e)[0] if tipo_c(e)[1] else tipo_c(e)[0]}" for e in c.findall('param') if nostra(e)]
        r = c.find('proto').findtext('type'); vuole(r)
        firme.append(f"pub type PFN_{n} = unsafe extern \"system\" fn({', '.join(re.sub('^type:', 'type_:', q) for q in p)}){'' if r == 'void' else ' -> ' + C.get(r, r)};")
    elif n in tipi: vuole(n)
    elif n in costanti: usati[n] = 1
righe = []
while coda: righe.append(scrivi(coda.pop()))
valori = []
visti = set()
def costante(n):
    if n in visti or n not in costanti: return
    visti.add(n); v = costanti[n]
    if v is None: raise SystemExit(f'{n}: che valore ha?')
    if v[0] == '=':
        costante(v[1]); valori.append(f"pub const {n}: {tipo_di(v[1])} = {v[1]};"); return
    valori.append(f"pub const {n}: {tipo_di(n)} = {v[1]};")
def tipo_di(n):
    v = costanti[n]
    while v[0] == '=': v = costanti[v[1]]
    t = v[0]
    if t in ('u32', 'u64', 'f32', '&str'): return t
    return 'u64' if t.endswith('FlagBits2') else 'u32' if 'FlagBits' in t else 'i32'
for n in sorted(usati): costante(n)
testa = """//! Generato da `vk.py` dal registro pubblico di Vulkan (vk.xml, Khronos Group, Apache-2.0 OR MIT): solo ciò che questi sorgenti usano.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_imports)]
use std::ffi::{c_char, c_ulong, c_void};

"""
def formato(f):
    """Numero, byte, da che bit comincia ogni canale e quanti ne ha, che numeri sono. Solo quelli coi pixel sciolti e un tipo solo."""
    n = f.get('name'); pezzi = [(c.get('name'), c.get('bits'), 'SRGB' if '_SRGB' in n else c.get('numericFormat')) for c in f.findall('component')]
    if f.get('compressed') or f.get('chroma') or re.search('X[246]|FPENCODING', n) or len({p[2] for p in pezzi}) != 1 or {p[0] for p in pezzi} - set('RGBAD') or len(pezzi) > 4: return
    da, posti = 0, {}
    # Quelli impacchettati si scrivono dal bit più alto, gli altri dal primo byte.
    for nome, bit, _ in reversed(pezzi) if f.get('packed') else pezzi: posti['R' if nome == 'D' else nome] = (da, int(bit)); da += int(bit)
    numeri = 'EFLOAT' if n.startswith('VK_FORMAT_E5') else pezzi[0][2]
    if numeri not in ('SFIXED5', 'BOOL') and da <= 128: return n, f"    ({valori_f[n]}, {f.get('blockSize')}, [{', '.join(str(posti.get(c, (0, 0))) for c in 'RGBA')}], \"{numeri}\"),\n"
valori_f = {n: v[1] for n, v in costanti.items() if v and v[0] == 'VkFormat'}
formati = 'pub static FORMATI: &[(VkFormat, u8, [(u8, u8); 4], &str)] = &[\n' + ''.join(r[1] for r in map(formato, R.findall('formats/format')) if r and r[0] in valori_f) + '];\n'
tabella = 'pub type Funzione = unsafe extern "system" fn();\n/// Le nostre funzioni, in ordine di nome.\npub static COMANDI: &[(&str, Funzione)] = &[\n' + ''.join(
    f'    ("{n}", unsafe {{ std::mem::transmute::<PFN_{n}, Funzione>({dove}) }}),\n' for n, dove in nostre) + '];\n'
open(QUI + '/src/vk.rs', 'w').write(testa + '\n'.join(sorted(valori) + sorted(r for r in righe if r.startswith('pub type')) + sorted(r for r in righe if not r.startswith('pub type')) + firme) + '\n' + tabella + formati)
estensioni = {x.get('name') for x in R.findall('extensions/extension')}
manca = [n for n in nomi if n not in tipi and n not in costanti and n not in comandi and n not in estensioni and re.match(r'(vk[A-Z]|Vk[A-Z]|VK_[A-Z])', n) and n != 'vkGetPhysicalDevice']
print(len(valori), 'costanti,', len(righe), 'tipi,', len(firme), 'firme' + (f"; sconosciuti: {' '.join(sorted(manca))}" if manca else ''))
