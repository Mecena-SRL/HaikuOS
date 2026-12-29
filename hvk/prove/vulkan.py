"""Vulkan da Python, dal registro pubblico (`vk.xml`, nel pacchetto libvulkan-dev): tipi, costanti e funzioni nascono quando qualcuno li
nomina. Serve alle prove che fanno fare le stesse cose al Vulkan di Mesa e al nostro.

  import vulkan as vk
  i = vk.VkBufferCreateInfo(size=64, usage=vk.VK_BUFFER_USAGE_TRANSFER_SRC_BIT)   `sType` e quanti sono gli elenchi si mettono da soli
  b = vk.vkCreateBuffer(d, i)                                                     l'ultimo argomento, se manca, è la risposta"""
import ctypes as C, hashlib, os, subprocess, xml.etree.ElementTree as ET
MESA, NOI = '/usr/share/vulkan/icd.d/lvp_icd.json', os.environ.get('ICD', '/tmp/vkapi/noi.json')
os.environ['VK_DRIVER_FILES'] = os.environ.get('SCHEDE', MESA + ':' + NOI)
R = ET.parse('/usr/share/vulkan/registry/vk.xml').getroot()
L = C.CDLL('libvulkan.so.1')
nostra = lambda e: 'vulkan' in e.get('api', 'vulkan').split(',')
BASE = {'void': None, 'char': C.c_char, 'float': C.c_float, 'double': C.c_double, 'int': C.c_int, 'size_t': C.c_size_t, 'int8_t': C.c_int8, 'uint8_t': C.c_uint8, 'int16_t': C.c_int16, 'uint16_t': C.c_uint16,
        'int32_t': C.c_int32, 'uint32_t': C.c_uint32, 'int64_t': C.c_int64, 'uint64_t': C.c_uint64}
_tipi, _costanti, _comandi, _fatti = {}, {}, {}, {}
for t in R.findall('types/type'):
    if nostra(t): _tipi.setdefault(t.get('name') or t.findtext('name'), t)
for c in R.findall('commands/command'):
    if nostra(c): _comandi[c.get('name') or c.find('proto').findtext('name')] = c
def _valore(e, numero):
    v = e.get('value')
    if e.get('alias'): return e.get('alias')
    if e.get('bitpos'): return 1 << int(e.get('bitpos'))
    if v is None: return (-1 if e.get('dir') else 1) * (1000000000 + (int(e.get('extnumber', numero)) - 1) * 1000 + int(e.get('offset')))
    if '"' in v: return v.strip('"').encode()
    return float(v.rstrip('Ff')) if '.' in v else (0xffffffff if 'ULL' not in v else (1 << 64) - 1) & ~int(v.strip('()~').rstrip('UL')) if '~' in v else int(v.rstrip('UL'), 0)
for g in R.findall('enums'):
    for e in g.findall('enum'):
        if nostra(e): _costanti[e.get('name')] = _valore(e, 0)
for x in R.findall('feature') + R.findall('extensions/extension'):
    if nostra(x) and x.get('supported') != 'disabled':
        for e in x.findall('require/enum'):
            if nostra(e) and (e.get('extends') or e.get('value')): _costanti.setdefault(e.get('name'), _valore(e, x.get('number', '0')))

def costante(n):
    v = _costanti[n]
    return costante(v) if isinstance(v, str) else v
def tipo(n):
    if n in BASE: return BASE[n]
    if n in _fatti: return _fatti[n]
    t = _tipi.get(n); che = t.get('category') if t is not None else None
    if che is None: r = C.c_void_p
    elif t.get('alias'): r = tipo(t.get('alias'))
    elif che in ('basetype', 'bitmask'): r = tipo(t.findtext('type'))
    elif che == 'handle': r = C.c_uint64 if 'NON_DISP' in t.findtext('type') else C.c_void_p
    elif che == 'enum': r = C.c_uint64 if any(g.get('name') == n and g.get('bitwidth') == '64' for g in R.findall('enums')) else C.c_int32
    elif che in ('struct', 'union'):
        r = type(n, (C.Structure if che == 'struct' else C.Union,), {'__init__': _riempi}); _fatti[n] = r
        m = [m for m in t.findall('member') if nostra(m)]
        r.lungo = {m.findtext('name'): m.get('len', '').split(',')[0] for m in m}
        r.mio = next((m.get('values') for m in m if m.findtext('name') == 'sType' and m.get('values')), None)
        r._fields_ = [(m.findtext('name'), _membro(m)) for m in m]
        r.campo = dict(r._fields_)
    else: r = C.c_void_p
    _fatti[n] = r
    return r
def _membro(m):
    base, t = m.findtext('type'), tipo(m.findtext('type'))
    dopo = ''.join((e.text or '' if e.tag == 'enum' else '') + (e.tail or '') for e in m if e.tag != 'type')
    for _ in range(((m.text or '') + (m.find('type').tail or '')).count('*')): t = C.c_void_p if t is None else C.c_char_p if t is C.c_char else C.POINTER(t)
    for n in reversed([p.split(']')[0] for p in dopo.split('[')[1:]]): t = t * (int(n) if n.isdigit() else costante(n))
    return t
def _vesti(t, v):
    """Un valore come lo vuole un campo: elenchi, dizionari e strutture diventano ciò che serve."""
    if isinstance(v, dict): return t(**v)
    if hasattr(t, 'campo') and isinstance(v, (tuple, list)): return t(*v)
    if t is C.c_void_p and isinstance(v, (C.Structure, C.Array)): return C.cast(C.pointer(v), C.c_void_p)
    if isinstance(v, (list, tuple)) and issubclass(t, C.Array): return t(*[_vesti(t._type_, x) for x in v])
    if hasattr(t, '_type_') and issubclass(t, C._Pointer):
        if isinstance(v, (list, tuple)): v = (t._type_ * max(1, len(v)))(*[_vesti(t._type_, x) for x in v])
        if isinstance(v, bytes): v = C.create_string_buffer(v, len(v))
        if isinstance(v, C.Array): return C.cast(v, t)
        if isinstance(v, C.Structure): return C.pointer(v)
    return v
def _riempi(s, *a, **k):
    k = s.tiene = {**{n: v for (n, _), v in zip(s._fields_, a)}, **k}
    if s.mio: s.sType = costante(s.mio)
    for n, v in k.items():
        w = _vesti(s.campo[n], v); s.tiene[n] = (v, w); setattr(s, n, w)
        conta = s.lungo.get(n)
        if conta in s.campo and conta not in k and hasattr(v, '__len__'): setattr(s, conta, len(v))
class Errore(Exception): pass
def funzione(n):
    c = _comandi[n]
    while c.get('alias'): c = _comandi[c.get('alias')]
    p = [p for p in c.findall('param') if nostra(p)]
    t = [_membro(q) for q in p]
    t = [C.POINTER(t._type_) if isinstance(t, type) and issubclass(t, C.Array) else t for t in t]
    da = tipo(c.find('proto').findtext('type'))
    f = getattr(L, n, None)
    ali = next((k for k, q in enumerate(p) if q.findtext('type') == 'VkAllocationCallbacks'), None)
    def chiama(*a, n_=None):
        nonlocal f
        if f is None: f = C.CFUNCTYPE(da, *t)(C.cast(__getattr__('vkGetInstanceProcAddr')(ISTANZA, n.encode()), C.c_void_p).value)  # va bene per tutte le schede
        f.argtypes, f.restype = t, da
        a, fuori = list(a), None
        if ali is not None and len(a) < len(t): a.insert(ali, None)
        if len(a) == len(t) - 1: fuori = (t[-1]._type_ * (n_ or 1))(); a.append(fuori)
        r = f(*[_vesti(t, a) for t, a in zip(t, a)])
        if c.find('proto').findtext('type') == 'VkResult' and r < 0: raise Errore(n, r)
        return r if fuori is None else list(fuori) if n_ else fuori[0]
    return chiama
def __getattr__(n):
    if n in _costanti: r = costante(n)
    elif n in _comandi: r = funzione(n)
    elif n in _tipi: r = tipo(n)
    else: raise AttributeError(n)
    globals()[n] = r
    return r

FORMATI = {}
for f in R.findall('formats/format'):
    v = [(c.get('name'), int(c.get('bits')), c.get('numericFormat')) for c in f.findall('component') if c.get('bits').isdigit()]
    FORMATI[f.get('name')] = (int(f.get('blockSize')), v[::-1] if f.get('packed') else v)

def compila(testo, passo='comp', d='/tmp/hvk-glsl'):
    """Un programma GLSL tradotto, ricordato dal suo testo."""
    os.makedirs(d, exist_ok=True); f = f'{d}/{hashlib.sha1((passo + testo).encode()).hexdigest()}'
    if not os.path.exists(f + '.spv'):
        open(f'{f}.{passo}', 'w').write(testo)
        r = subprocess.run(['glslangValidator', '-V', '--target-env', 'vulkan1.1', '-S', passo, '-o', f'{f}.{os.getpid()}', f'{f}.{passo}'], capture_output=True, text=True)
        if r.returncode: raise Errore(r.stdout + testo)
        os.rename(f'{f}.{os.getpid()}', f + '.spv')
    return open(f + '.spv', 'rb').read()

class Scheda:
    """Un dispositivo, e ciò che una prova ci fa sopra. `pulisci` butta tutto ciò che è nato dopo l'ultima volta."""
    def __init__(s, fisica, vuole=(), estensioni=(), altre={}):
        import sys; vk = s.vk = sys.modules[__name__]
        s.fisica, s.nati, s.robusta, s.chiesto = fisica, [], 'robustBufferAccess' in vuole, (fisica, vuole, estensioni, altre)
        s.nome = vk.vkGetPhysicalDeviceProperties(fisica).deviceName.decode()
        c = vk.VkPhysicalDeviceFeatures(**{v: 1 for v in vuole}); dopo = {}
        for t, campi in altre.items(): dopo = dict(pNext=getattr(vk, f'VkPhysicalDevice{t}')(**dopo, **{v: 1 for v in campi.split()}))
        s.d = vk.vkCreateDevice(fisica, vk.VkDeviceCreateInfo(pQueueCreateInfos=[vk.VkDeviceQueueCreateInfo(queueCount=1, pQueuePriorities=[1.0])], pEnabledFeatures=c, ppEnabledExtensionNames=[e.encode() for e in estensioni], **dopo))
        s.coda = vk.vkGetDeviceQueue(s.d, 0, 0)
        s.raccolta = vk.vkCreateCommandPool(s.d, vk.VkCommandPoolCreateInfo(flags=vk.VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT))
        s.c = vk.vkAllocateCommandBuffers(s.d, vk.VkCommandBufferAllocateInfo(commandPool=s.raccolta, commandBufferCount=1))
        s.gruppi = vk.vkCreateDescriptorPool(s.d, vk.VkDescriptorPoolCreateInfo(maxSets=16, pPoolSizes=[(t, 64) for t in range(11)]))
    def rinasce(s):
        """Un dispositivo nuovo al posto di questo, che non si ricorda di niente."""
        s.pulisci(); s.vk.vkDestroyDescriptorPool(s.d, s.gruppi, None); s.vk.vkDestroyCommandPool(s.d, s.raccolta, None); s.vk.vkDestroyDevice(s.d, None); s.__init__(*s.chiesto)
    def nato(s, che, *a):
        """Una cosa nuova: `vkCreate…` coi suoi argomenti."""
        h = getattr(s.vk, 'vkCreate' + che)(s.d, *a); s.nati.append((getattr(s.vk, 'vkDestroy' + che), h)); return h
    def pulisci(s):
        while s.nati: f, h = s.nati.pop(); f(s.d, h, None)
        s.vk.vkResetDescriptorPool(s.d, s.gruppi, 0)
    def memoria(s, r):
        m = s.vk.vkAllocateMemory(s.d, s.vk.VkMemoryAllocateInfo(allocationSize=r.size, memoryTypeIndex=0)); s.nati.append((s.vk.vkFreeMemory, m)); return m
    def buffer(s, dati, uso):
        """Un buffer con questi byte (o tanti, a zero), e i suoi byte come un numpy."""
        import numpy as np
        n = dati if isinstance(dati, int) else dati.nbytes
        b = s.nato('Buffer', s.vk.VkBufferCreateInfo(size=max(n, 4), usage=uso)); m = s.memoria(s.vk.vkGetBufferMemoryRequirements(s.d, b)); s.vk.vkBindBufferMemory(s.d, b, m, 0)
        v = np.ctypeslib.as_array(C.cast(s.vk.vkMapMemory(s.d, m, 0, max(n, 4), 0), C.POINTER(C.c_uint8)), (max(n, 4),))
        v[:] = 0
        if not isinstance(dati, int): v[:n] = np.ascontiguousarray(dati).view(np.uint8).reshape(-1)
        return b, v
    def immagine(s, **k):
        m = s.nato('Image', s.vk.VkImageCreateInfo(**{'mipLevels': 1, 'arrayLayers': 1, 'samples': 1, **k})); s.vk.vkBindImageMemory(s.d, m, s.memoria(s.vk.vkGetImageMemoryRequirements(s.d, m)), 0); return m
    def programma(s, testo, passo='comp'):
        b = compila(testo, passo); return s.nato('ShaderModule', s.vk.VkShaderModuleCreateInfo(codeSize=len(b), pCode=C.cast(C.create_string_buffer(b, len(b)), C.POINTER(C.c_uint32))))
    def esegui(s, registra):
        """Registra dei comandi, li manda e aspetta."""
        vk = s.vk; vk.vkBeginCommandBuffer(s.c, vk.VkCommandBufferBeginInfo()); registra(s.c); vk.vkEndCommandBuffer(s.c)
        vk.vkQueueSubmit(s.coda, 1, vk.VkSubmitInfo(pCommandBuffers=[s.c]), 0); vk.vkQueueWaitIdle(s.coda)
    def tutto(s, c):
        """Aspetta tutto ciò che c'è prima."""
        m = s.vk.VkMemoryBarrier(srcAccessMask=0x1ffff, dstAccessMask=0x1ffff); s.vk.vkCmdPipelineBarrier(c, 0x10000, 0x10000, 0, 1, m, 0, None, 0, None)

def schede(vuole=(), estensioni=(), altre={}):
    """Le due schede, quella di Mesa e la nostra, con queste capacità, estensioni, e capacità delle estensioni."""
    import sys; vk = sys.modules[__name__]
    global ISTANZA; i = ISTANZA = vk.vkCreateInstance(vk.VkInstanceCreateInfo(pApplicationInfo=vk.VkApplicationInfo(apiVersion=1 << 22 | 1 << 12)))
    n = C.c_uint32(8); f = (C.c_void_p * 8)(); vk.vkEnumeratePhysicalDevices(i, n, f)
    r = [Scheda(f[k], vuole, estensioni, altre) for k in range(n.value)]
    return sorted(r, key=lambda s: s.nome == 'Lanterna')
