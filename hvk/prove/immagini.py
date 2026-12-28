#!/usr/bin/env python3
"""Immagini a caso sul Vulkan di Mesa e sul nostro: caricate, copiate, pulite, ingrandite, lette e scritte dai programmi.

  immagini.py SEME QUANTE [genere]     genere: legge, copia, scrive, memoria, unisce

Prima `vkapi.sh`, che compila la libreria. Vuole glslang-tools, libvulkan-dev, mesa-vulkan-drivers, numpy."""
import random, sys, numpy as np, vulkan as vk
from functools import lru_cache
U = lambda *a: sum(getattr(vk, 'VK_IMAGE_USAGE_' + n + '_BIT') for n in a)
MEM = vk.VK_BUFFER_USAGE_TRANSFER_SRC_BIT | vk.VK_BUFFER_USAGE_TRANSFER_DST_BIT | vk.VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | vk.VK_BUFFER_USAGE_UNIFORM_TEXEL_BUFFER_BIT | vk.VK_BUFFER_USAGE_STORAGE_TEXEL_BUFFER_BIT
GENERALE = vk.VK_IMAGE_LAYOUT_GENERAL

# ---- I formati, rifatti qui.

COLORI = [f for f, (n, c) in vk.FORMATI.items() if n in (1, 2, 4, 8, 16) and 'BLOCK' not in f and 'PLANE' not in f and all(k in 'RGBA' and b < 64 for k, b, _ in c) and not c[0][2].endswith('SCALED')
          and all(x not in f for x in ('X6', 'X4', '420', '422', 'BOOL'))]
FONDI = ['VK_FORMAT_D16_UNORM', 'VK_FORMAT_X8_D24_UNORM_PACK32', 'VK_FORMAT_D32_SFLOAT', 'VK_FORMAT_S8_UINT', 'VK_FORMAT_D24_UNORM_S8_UINT', 'VK_FORMAT_D32_SFLOAT_S8_UINT', 'VK_FORMAT_D16_UNORM_S8_UINT']
def aspetti(f): return [a for a, s in ((1, 'RGBA'), (2, 'D'), (4, 'S')) if any(c[0] in s for c in vk.FORMATI[f][1])]
@lru_cache(None)
def pezzo(f, a):
    """Byte di un pixel, e i suoi campi: nome, primo bit, quanti, che numeri."""
    v, k = [], 0
    for c, b, n in vk.FORMATI[f][1]:
        if a == 1 or (c == 'D') == (a == 2): v.append((c, k, b, 'EFLOAT' if n == 'UFLOAT' and b == 9 else n)); k += b
    return (vk.FORMATI[f][0] if a == 1 else {24: 4}.get(k, k // 8)), v
def genere(f, a=1): n = pezzo(f, a)[1][0][3]; return {'UINT': 'u', 'SINT': 'i'}.get(n, '')
def bit(v, da, n):
    v = v.reshape(len(v), -1)
    if n == 32: return v[:, da // 8:da // 8 + 4].copy().view('<u4')[:, 0]
    w = np.zeros((len(v), 8), np.uint8); k = v[:, da // 8:da // 8 + 5]; w[:, :k.shape[1]] = k
    return (w.view('<u8')[:, 0] >> np.uint64(da % 8) & np.uint64((1 << n) - 1)).astype(np.uint32)
def numeri(f, a, v):
    """I valori di tanti pixel, un float o un intero per campo, nell'ordine rosso verde blu alfa."""
    byte, campi = pezzo(f, a); v = np.asarray(v, np.uint8).reshape(-1, byte); r = np.zeros((len(v), 4)); r[:, 3] = 1
    for c, da, n, che in campi:
        w = bit(v, da, n); q = 'RGBA'.find(c) if a == 1 else 0; m = (1 << n) - 1
        if che in ('UNORM', 'SRGB'): x = w / m
        elif che in ('SINT', 'SNORM'): x = w.astype(np.int64); x = np.where(x > m // 2, x - m - 1, x); x = x if che == 'SINT' else np.maximum(x / (m // 2), -1)
        elif che == 'EFLOAT': x = w * 2.0 ** (bit(v, 27, 5).astype(int) - 24)
        elif che in ('SFLOAT', 'UFLOAT'): x = w.view('<f4') if n == 32 else (w << (0 if n == 16 else 15 - n)).astype('<u2').view('<f2'); x = x.astype(float)
        else: x = w
        if che == 'SRGB' and c != 'A': x = np.where(x <= 0.04045, x / 12.92, ((x + 0.055) / 1.055) ** 2.4)
        r[:, q] = x
    return r
def casuali(r, f, a, n):
    """Pixel a caso, senza numeri enormi, infiniti o che non sono numeri."""
    byte, campi = pezzo(f, a); g = np.random.default_rng(r.getrandbits(32)); v = g.integers(0, 256, (n, byte), np.uint8)
    if campi[0][3] == 'SFLOAT': v = g.uniform(0 if a == 2 else -4, 1 if a == 2 else 4, (n, len(campi))).astype({16: '<f2', 32: '<f4'}[campi[0][2]]).view(np.uint8).reshape(n, byte)
    elif campi[0][3] in ('UFLOAT', 'EFLOAT'):
        w = np.zeros(n, np.uint32)
        for c, da, b, che in campi: w |= g.integers(0, (1 << b) if che == 'EFLOAT' else 17 << (b - 5), n, np.uint32) << np.uint32(da)
        if campi[0][3] == 'EFLOAT': w = w & 0x7ffffff | g.integers(5, 18, n, np.uint32) << np.uint32(27)
        v = w.view(np.uint8).reshape(n, 4)
    return v
def circa(f, a):
    """Mesa la curva di sRGB la fa a spanne, e i colori da pochi bit li allunga prima a 8."""
    return 'SRGB' in f or min(c[2] for c in pezzo(f, a)[1]) < 8
def finezza(f, a=1):
    """Quanto può sbagliare un pixel riscritto: mezzo passo in più, per chi arrotonda in un altro modo."""
    _, campi = pezzo(f, a); n, che = min(c[2] for c in campi), campi[0][3]
    return 0 if che in ('UINT', 'SINT') else {16: 2 ** -8.5, 32: 1e-5, 11: 2 ** -3.5, 10: 2 ** -3.5}[n] if 'FLOAT' in che and che != 'EFLOAT' else 2 ** -5.5 if che == 'EFLOAT' else (2.4 if che == 'SRGB' else 1.01) / ((1 << (n - (che == 'SNORM'))) - 1)

# ---- Immagini su una scheda.

TIPI = {'1D': (0, 0), '2D': (1, 1), '3D': (2, 2), 'Cube': (1, 3), '1DArray': (0, 4), '2DArray': (1, 5), 'CubeArray': (1, 6)}
class Figura:
    def __init__(s, r, d, f, tipo, uso, livelli=None, lato=None, righe=False, lati=None):
        s.d, s.f, s.tipo = d, f, tipo; n = lato or r.choice([4, 9, 17, 40])
        x, y, z = lati or [r.randint(1, n) for _ in range(3)]; s.strati = 1
        if tipo[:2] == '1D': y = 1
        if tipo[:2] != '3D': z = 1
        else: z = min(z, 7)
        if tipo[:4] == 'Cube': y = x; s.strati = 6
        if 'Array' in tipo: s.strati *= r.randint(1, 4)
        s.lati = (x, y, z); s.livelli = r.randint(1, max(x, y, z).bit_length()) if livelli is None else livelli
        s.m = d.immagine(flags=vk.VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT if tipo[:4] == 'Cube' else 0, imageType=TIPI[tipo][0], format=getattr(vk, f), extent=s.lati, mipLevels=s.livelli, arrayLayers=s.strati, usage=uso, tiling=int(righe))
        d.esegui(lambda c: vk.vkCmdPipelineBarrier(c, 1, 0x10000, 0, 0, None, 0, None, 1, vk.VkImageMemoryBarrier(dstAccessMask=0x1ffff, newLayout=GENERALE, image=s.m, subresourceRange=s.tutta())))
    def tutta(s): return (sum(aspetti(s.f)), 0, s.livelli, 0, s.strati)
    def misura(s, l): return tuple(max(1, v >> l) for v in s.lati)
    def carica(s, r, a, dati=None):
        """Riempie tutti i livelli, con le righe a volte più lunghe dell'immagine."""
        byte, s.dati = pezzo(s.f, a)[0], {}
        for l in range(s.livelli):
            x, y, z = s.misura(l); z *= s.strati; riga, alta = r.choice([(0, 0), (x + r.randint(0, 9), y + r.randint(0, 3))]); p, q = riga or x, alta or y
            v = s.dati[l] = casuali(r, s.f, a, p * q * z).reshape(z, q, p, byte)
            b, _ = s.d.buffer(v, MEM); k = vk.VkBufferImageCopy(bufferRowLength=riga, bufferImageHeight=alta, imageSubresource=(a, l, 0, s.strati), imageExtent=s.misura(l))
            s.d.esegui(lambda c: vk.vkCmdCopyBufferToImage(c, b, s.m, GENERALE, 1, k)); s.dati[l] = v[:, :y, :x]
    def rendi(s, a):
        """Tutti i pixel, livello per livello."""
        byte, fuori = pezzo(s.f, a)[0], []
        for l in range(s.livelli):
            x, y, z = s.misura(l); b, v = s.d.buffer(x * y * z * s.strati * byte, MEM)
            s.d.esegui(lambda c: vk.vkCmdCopyImageToBuffer(c, s.m, GENERALE, b, 1, vk.VkBufferImageCopy(imageSubresource=(a, l, 0, s.strati), imageExtent=s.misura(l))))
            fuori.append(numeri(s.f, a, v[:x * y * z * s.strati * byte]))
        return np.concatenate(fuori)

def corri(r, d, testo, legami, fili, spinte=b'\0' * 16):
    """Un programma di calcolo: `legami` sono (tipo, elenco di cose, lettori fermi)."""
    tipi = [vk.VkDescriptorSetLayoutBinding(binding=k, descriptorType=t, descriptorCount=len(v), stageFlags=vk.VK_SHADER_STAGE_COMPUTE_BIT, **({'pImmutableSamplers': f} if f else {})) for k, (t, v, f) in enumerate(legami)]
    s = d.nato('DescriptorSetLayout', vk.VkDescriptorSetLayoutCreateInfo(pBindings=tipi))
    p = d.nato('PipelineLayout', vk.VkPipelineLayoutCreateInfo(pSetLayouts=[s], pPushConstantRanges=[(vk.VK_SHADER_STAGE_COMPUTE_BIT, 0, 16)]))
    i = vk.VkComputePipelineCreateInfo(stage=vk.VkPipelineShaderStageCreateInfo(stage=vk.VK_SHADER_STAGE_COMPUTE_BIT, module=d.programma(testo), pName=b'main'), layout=p)
    q = vk.vkCreateComputePipelines(d.d, 0, 1, i); d.nati.append((vk.vkDestroyPipeline, q))
    g = vk.vkAllocateDescriptorSets(d.d, vk.VkDescriptorSetAllocateInfo(descriptorPool=d.gruppi, pSetLayouts=[s]))
    for k, (t, v, _) in enumerate(legami):
        campo = {4: 'pTexelBufferView', 5: 'pTexelBufferView', 6: 'pBufferInfo', 7: 'pBufferInfo'}.get(t, 'pImageInfo')
        vk.vkUpdateDescriptorSets(d.d, 1, vk.VkWriteDescriptorSet(dstSet=g, dstBinding=k, descriptorCount=len(v), descriptorType=t, **{campo: v}), 0, None)
    def registra(c):
        vk.vkCmdBindPipeline(c, 1, q); vk.vkCmdBindDescriptorSets(c, 1, p, 0, 1, [g], 0, None); vk.vkCmdPushConstants(c, p, vk.VK_SHADER_STAGE_COMPUTE_BIT, 0, 16, vk._vesti(vk.C.c_void_p, vk.C.create_string_buffer(spinte, 16))); vk.vkCmdDispatch(c, fili, 1, 1)
    d.esegui(registra)
class Liscia(Figura):
    """Un'immagine con quattro campioni per pixel, ognuno come se fosse uno strato: la riempie un disegno, la legge un calcolo."""
    def __init__(s, d, f, lati, strati, uso):
        s.d, s.f, s.tipo, s.lati, s.livelli, s.veri, s.strati = d, f, '2D', (*lati, 1), 1, strati, 4 * strati
        s.m = d.immagine(imageType=1, format=getattr(vk, f), extent=s.lati, arrayLayers=strati, samples=4, usage=uso | U('SAMPLED', 'TRANSFER_DST'))
        d.esegui(lambda c: vk.vkCmdPipelineBarrier(c, 1, 0x10000, 0, 0, None, 0, None, 1, vk.VkImageMemoryBarrier(dstAccessMask=0x1ffff, newLayout=GENERALE, image=s.m, subresourceRange=s.tutta())))
    def tutta(s): return (sum(aspetti(s.f)), 0, 1, 0, s.veri)
    def vista(s, a, strato=0, fila=False): return s.d.nato('ImageView', vk.VkImageViewCreateInfo(image=s.m, viewType=5 if fila else 1, format=getattr(vk, s.f), subresourceRange=(a, 0, 1, strato, s.veri if fila else 1)))
    def carica(s, r, a):
        """Ogni campione prende i suoi numeri da una memoria."""
        (x, y, _), d, q = s.lati, s.d, genere(s.f); passata = d.nato('RenderPass', vk.VkRenderPassCreateInfo(pAttachments=[vk.VkAttachmentDescription(format=getattr(vk, s.f), samples=4, loadOp=2, storeOp=0, initialLayout=GENERALE, finalLayout=GENERALE)], pSubpasses=[vk.VkSubpassDescription(pColorAttachments=[(0, GENERALE)])]))
        v = numeri(s.f, a, casuali(r, s.f, a, x * y * s.strati)); b = d.buffer(v.astype({'': '<f4', 'u': '<u4', 'i': '<i4'}[q]), MEM)[0]; P = vk.VK_SHADER_STAGE_FRAGMENT_BIT
        g = d.nato('DescriptorSetLayout', vk.VkDescriptorSetLayoutCreateInfo(pBindings=[vk.VkDescriptorSetLayoutBinding(binding=0, descriptorType=7, descriptorCount=1, stageFlags=P)])); p = d.nato('PipelineLayout', vk.VkPipelineLayoutCreateInfo(pSetLayouts=[g], pPushConstantRanges=[(P, 0, 16)]))
        gruppo = vk.vkAllocateDescriptorSets(d.d, vk.VkDescriptorSetAllocateInfo(descriptorPool=d.gruppi, pSetLayouts=[g])); vk.vkUpdateDescriptorSets(d.d, 1, vk.VkWriteDescriptorSet(dstSet=gruppo, dstBinding=0, descriptorCount=1, descriptorType=7, pBufferInfo=INTERO(b)), 0, None)
        vert = '#version 450\nvoid main() { gl_Position = vec4(gl_VertexIndex == 1 ? 3 : -1, gl_VertexIndex == 2 ? 3 : -1, 0, 1); }'
        frag = f'#version 450\nlayout(set = 0, binding = 0) readonly buffer E {{ {q}vec4 v[]; }} e; layout(push_constant) uniform P {{ int strato; }} p; layout(location = 0) out {q}vec4 c;\nvoid main() {{ c = e.v[((p.strato * 4 + gl_SampleID) * {y} + int(gl_FragCoord.y)) * {x} + int(gl_FragCoord.x)]; }}'
        pipe = vk.vkCreateGraphicsPipelines(d.d, 0, 1, vk.VkGraphicsPipelineCreateInfo(pStages=[vk.VkPipelineShaderStageCreateInfo(stage=t, module=d.programma(che, n), pName=b'main') for t, che, n in ((1, vert, 'vert'), (P, frag, 'frag'))], layout=p, renderPass=passata, pVertexInputState=vk.VkPipelineVertexInputStateCreateInfo(),
            pInputAssemblyState=vk.VkPipelineInputAssemblyStateCreateInfo(topology=3), pViewportState=vk.VkPipelineViewportStateCreateInfo(pViewports=[(0, 0, x, y, 0, 1)], pScissors=[((0, 0), (x, y))]), pRasterizationState=vk.VkPipelineRasterizationStateCreateInfo(lineWidth=1.0),
            pMultisampleState=vk.VkPipelineMultisampleStateCreateInfo(rasterizationSamples=4), pColorBlendState=vk.VkPipelineColorBlendStateCreateInfo(pAttachments=[vk.VkPipelineColorBlendAttachmentState(colorWriteMask=15)]))); d.nati.append((vk.vkDestroyPipeline, pipe))
        for k in range(s.veri):
            quadro = d.nato('Framebuffer', vk.VkFramebufferCreateInfo(renderPass=passata, pAttachments=[s.vista(a, k)], width=x, height=y, layers=1))
            def registra(c):
                vk.vkCmdBeginRenderPass(c, vk.VkRenderPassBeginInfo(renderPass=passata, framebuffer=quadro, renderArea=((0, 0), (x, y))), 0); vk.vkCmdBindPipeline(c, 0, pipe); vk.vkCmdBindDescriptorSets(c, 0, p, 0, 1, [gruppo], 0, None)
                vk.vkCmdPushConstants(c, p, P, 0, 16, vk._vesti(vk.C.c_void_p, vk.C.create_string_buffer(k.to_bytes(4, 'little'), 16))); vk.vkCmdDraw(c, 3, 1, 0, 0); vk.vkCmdEndRenderPass(c); d.tutto(c)
            d.esegui(registra)
    def rendi(s, a):
        q, (x, y, _) = genere(s.f, a), s.lati; b, v = s.d.buffer(x * y * s.strati * 16, MEM); lettore = s.d.nato('Sampler', vk.VkSamplerCreateInfo())
        corri(None, s.d, f'''#version 450
layout(local_size_x = 64) in;
layout(set = 0, binding = 0) uniform {q}sampler2DMSArray m;
layout(set = 0, binding = 1) buffer R {{ {q}vec4 v[]; }} esce;
void main() {{ int k = int(gl_GlobalInvocationID.x), f = k / {x * y}; if (f < {s.strati}) esce.v[k] = texelFetch(m, ivec3(k % {x}, k / {x} % {y}, f / textureSamples(m)), f % 4); }}
''', [(1, [dict(sampler=lettore, imageView=s.vista(a, fila=True), imageLayout=GENERALE)], None), (7, INTERO(b), None)], (x * y * s.strati + 63) // 64)
        v = v.view({'': '<f4', 'u': '<u4', 'i': '<i4'}[q]).reshape(-1, 4).astype(float).copy()
        if a != 1: v[:, 1:] = 0, 0, 1
        return v
INTERO = lambda b: [dict(buffer=b, range=vk.VK_WHOLE_SIZE)]
TESTA = '''#version 450
layout(local_size_x = 1) in;
layout(set = 0, binding = 0) readonly buffer E { vec4 v[][4]; } e;
layout(set = 0, binding = 1) buffer R { uvec4 v[]; } esce;
layout(push_constant) uniform P { int quale; } spinta;
'''

# ---- Leggere.

def cade_bene(u, lati, quanto):
    """Il punto non cade a metà fra due pixel (0) o fra quattro (0.5), dove basta un soffio per cambiare scelta."""
    x = u * lati + quanto; return np.abs(x - np.round(x)) > 0.03
def legge(r, d, i):
    ombra = r.random() < 0.2; tipo = r.choice(['1D', '2D', 'Cube', '1DArray', '2DArray', 'CubeArray'] if ombra else list(TIPI))
    f = r.choice(FONDI[:3] if ombra else i.leggibili); a = aspetti(f)[0]; q = genere(f, a)
    m = Figura(r, d, f, tipo, U('SAMPLED', 'TRANSFER_DST')); m.carica(r, a)
    # La vista: alcuni livelli, alcuni strati, i colori girati.
    n = {'1D': 1, '2D': 2, '3D': 3, 'Cu': 3}[tipo[:2]]; cubo, fila = tipo[:4] == 'Cube', 'Array' in tipo
    primo = r.randrange(m.livelli); livelli = r.randint(1, m.livelli - primo); sei = 6 if cubo else 1
    da = r.randrange(m.strati // sei); strati = r.randint(1, m.strati // sei - da) if fila else 1
    gira = [r.randrange(7) for _ in range(4)] if r.random() < 0.5 and not ombra else [0] * 4  # girare un confronto non vuol dire niente
    v = d.nato('ImageView', vk.VkImageViewCreateInfo(image=m.m, viewType=TIPI[tipo][1], format=getattr(vk, f), components=gira, subresourceRange=(a, primo, r.choice([livelli, vk.VK_REMAINING_MIP_LEVELS]) if livelli + primo == m.livelli else livelli, da * sei, strati * sei)))
    # Il lettore.
    che = r.choice(['Lod'] * 3 + ['Grad'] + (['Fetch', 'Size'] if not ombra else []) + (['Fetch'] if not cubo and not ombra else []) + (['Gather'] * 2 if tipo[:2] in ('2D', 'Cu') else []) + (['ProjLod', 'ProjGrad'] if not cubo and not fila else []))
    if che == 'Fetch' and cubo: che = 'Lod'
    if ombra and che == 'Lod' and tipo not in ('1D', '2D', '1DArray'): che = 'Zero'
    if ombra and tipo == 'CubeArray' and che == 'Grad': che = 'Zero'
    # Un cubo di un pixel per faccia ha solo angoli.
    piccolo = cubo and m.misura(primo + livelli - 1)[0] == 1
    if piccolo and che == 'Gather': che = 'Zero' if ombra and tipo == 'CubeArray' else 'Grad'
    liscio = f in i.lisci and not piccolo; ing, rimp, tra = [r.randrange(2) if liscio else 0 for _ in range(3)]
    # Da un livello che non è il primo, coi punti in pixel, Mesa rende sempre uno.
    pixel = tipo == '2D' and livelli == 1 and che == 'Lod' and not ombra and r.random() < 0.3 and not primo
    if pixel: rimp, tra = ing, 0
    bordi = [r.choice([2, 3] if pixel else range(5)) for _ in range(3)]; colore = r.choice([0, 2, 4]) + (1 if q else 0)
    piu, minimo = r.choice([(0.0, 0.0), (r.uniform(-1, 1), r.uniform(0, 2))]); massimo = r.choice([1000.0, minimo + r.uniform(0, 3)])
    if pixel or che == 'Zero': piu = minimo = 0.0; massimo = 0.0 if pixel else massimo
    s = d.nato('Sampler', vk.VkSamplerCreateInfo(magFilter=ing, minFilter=rimp, mipmapMode=tra, addressModeU=bordi[0], addressModeV=bordi[1], addressModeW=bordi[2], mipLodBias=piu, minLod=minimo, maxLod=massimo, borderColor=colore,
                                                 compareEnable=int(ombra), compareOp=r.randrange(8), unnormalizedCoordinates=int(pixel)))
    # I punti: 256, lontani da dove due schede possono scegliere pixel diversi.
    N, g = 256, np.random.default_rng(r.getrandbits(32)); lati = [m.misura(primo + l)[:n] for l in range(livelli)]
    P, Q = np.zeros((N, 4), 'f4'), np.zeros((N, 4), 'f4'); buoni = np.zeros(N, bool)
    raccoglie = che == 'Gather'
    def livello(lod): return np.clip(np.clip(lod + piu, minimo, massimo), 0, livelli - 1)
    lod = g.uniform(-1, livelli + 0.5, N)
    while True:
        k = ~(np.abs(lod + piu) > 0.02) | ~(np.abs((lod + piu) % 1 - 0.5) > 0.02) | ~(np.abs((lod + piu) % 1) > 0.02)
        if not k.any() or pixel: break
        lod[k] = g.uniform(-1, livelli + 0.5, k.sum())
    if pixel or che in ('Zero', 'Size'): lod[:] = 0
    while not buoni.all():
        k = ~buoni; c = k.sum()
        if cubo:
            x = g.normal(size=(c, 3)); x /= np.abs(x).max(1, keepdims=True); o = np.sort(np.abs(x), 1); bene = o[:, 1] < 0.98
            lato = lati[0][0]
            st = np.stack([np.delete(x[j], np.abs(x[j]).argmax()) for j in range(c)]) * 0.5 + 0.5
            for l in lati:
                bene &= cade_bene(st, l[0], 0).all(1) & cade_bene(st, l[0], 0.5).all(1)
                # Negli angoli di un cubo il quarto pixel non c'è: ognuno se lo inventa.
                if ing or rimp or raccoglie: bene &= ~((np.abs(st - 0.5) > 0.5 - 0.51 / l[0]).all(1))
            P[k, :3] = x * g.uniform(0.5, 2, (c, 1))
        else:
            x = g.uniform(-0.3, 1.3, (c, n)) * np.array(lati[0]) if pixel else g.uniform(-1.6, 2.6, (c, n)); bene = np.ones(c, bool)
            for l in lati: bene &= (cade_bene(x, 1 if pixel else np.array(l), 0) & cade_bene(x, 1 if pixel else np.array(l), 0.5)).all(1)
            P[k, :n] = x
        buoni[k] = bene
    strato = g.integers(-1, strati + 1, N) + g.uniform(-0.4, 0.4, N)
    if fila: P[:, n] = strato
    Q[:, 0] = lod; Q[:, 1] = g.uniform(0, 1, N); Q[:, 2] = g.uniform(0.5, 2, N)
    if che.startswith('Proj'): P[:, :n] *= Q[:, 2:3]
    # Quanto cambia il punto: un asse solo per volta, così la distanza è una sola.
    X, Y = np.zeros((N, 4), 'f4'), np.zeros((N, 4), 'f4'); base = np.array(lati[0], float)
    if cubo:
        asse = np.abs(P[:, :3]).argmax(1); lungo = np.abs(P[:, :3]).max(1)
        for j in range(N): X[j, (asse[j] + 1) % 3] = 2 ** lod[j] / base[0] * 2 * lungo[j]; Y[j, (asse[j] + 2) % 3] = 2 ** (lod[j] - 1) / base[0] * 2 * lungo[j]
    else:
        u, w = g.integers(0, n, N), g.integers(0, n, N); X[np.arange(N), u] = 2 ** lod / base[u] * g.choice([-1, 1], N); Y[np.arange(N), w] = 2 ** (lod - 1) / base[w]
    c = n + fila; T = ['float', 'vec2', 'vec3', 'vec4']; coordinate = 'p.' + 'xyzw'[:c]
    sp = r.choice([(0, 0, 0), (3, -2, 1), (-8, 7, -5)]) if not cubo else (0, 0, 0); o = 'int(%d)' % sp[0] if n == 1 else 'ivec%d(%s)' % (n, ','.join(map(str, sp[:n])))
    offset = any(sp) and che not in ('Size', 'Zero') and not pixel; se = 'Offset' if offset else ''; dopo = ', ' + o if offset else ''
    if ombra and che in ('Lod', 'Grad') and tipo[:4] == 'Cube': se = dopo = ''
    tex, separati = f'{q}{"texture" if False else "sampler"}{tipo}{"Shadow" if ombra else ""}', r.random() < 0.4
    con = lambda: ('vec4(p.xyz, q.y)' if tipo in ('Cube', '2DArray') else 'vec3(p.x, 0, q.y)' if tipo == '1D' else 'vec3(p.xy, q.y)')
    if separati: dichiara = f'layout(set = 0, binding = 2) uniform {q}texture{tipo} S[3];\nlayout(set = 0, binding = 3) uniform sampler{"Shadow" if ombra else ""} L[2];\n'; S = lambda k: f'{tex}(S[{k}], L[{r.randrange(2)}])'
    else: dichiara = f'layout(set = 0, binding = 2) uniform {tex} S[3];\n'; S = lambda k: f'S[{k}]'
    S = S(r.choice(['1', 'spinta.quale'])); dx, dy = 'x.' + 'xyz'[:n], 'y.' + 'xyz'[:n]; Z = '1, 0, 1'
    if che == 'Size': e = f'{q}vec4(' + (f'textureSize({S}, max(0, int(q.x))), ' if True else '') + f'textureQueryLevels({S})' + ', 0' * (3 - (2 if cubo else n) - fila) + ')'
    elif che == 'Fetch':
        for j in range(N):
            l = int(g.integers(0, livelli)); Q[j, 0] = l
            for t in range(n): P[j, t] = g.integers(0, lati[l][t]) - (sp[t] if offset else 0)
        P[:, n] = g.integers(0, strati, N) if fila else P[:, n]
        e = f'texelFetch{se}({S}, {"int" if c == 1 else "ivec%d" % c}({coordinate}), int(q.x){dopo})'
    elif raccoglie: e = f'textureGather{se}({S}, {coordinate}, {"q.y" if ombra else ""}{dopo if ombra else ""}{"" if ombra else dopo[2:] + ("," if dopo else "")}{"" if ombra else r.randrange(4)})'
    elif ombra:
        if che == 'Zero': e = f'texture({S}, p, q.y)' if tipo == 'CubeArray' else f'texture({S}, {con()})'
        elif che == 'Lod': e = f'textureLod{se}({S}, {con()}, q.x{dopo})'
        elif che == 'Grad': e = f'textureGrad{se}({S}, {con()}, {dx}, {dy}{dopo})'
        else: w = f'vec4(p.x, {"p.y" if n > 1 else "0"}, q.y * q.z, q.z)'; e = f'textureProjLod{se}({S}, {w}, q.x{dopo})' if che == 'ProjLod' else f'textureProjGrad{se}({S}, {w}, {dx}, {dy}{dopo})'
        e = f'vec4({e}, {Z})'
    else:
        w = coordinate if 'Proj' not in che else {1: 'vec2(p.x, q.z)', 2: r.choice(['vec3(p.xy, q.z)', 'vec4(p.xy, 9, q.z)']), 3: 'vec4(p.xyz, q.z)'}[n]
        e = f'texture{che}{se}({S}, {w}, ' + ('q.x' if 'Lod' in che else f'{dx}, {dy}') + dopo + ')'
    testo = TESTA + dichiara + f'void main() {{ vec4 p = e.v[gl_GlobalInvocationID.x][0], q = e.v[gl_GlobalInvocationID.x][1], x = e.v[gl_GlobalInvocationID.x][2], y = e.v[gl_GlobalInvocationID.x][3];\n\tesce.v[gl_GlobalInvocationID.x] = {"floatBitsToUint" if not q else "uvec4"}({e}); }}\n'
    entra, _ = d.buffer(np.stack([P, Q, X, Y], 1).astype('<f4'), MEM); esce, R = d.buffer(N * 16, MEM)
    fermi = r.random() < 0.3; vista = dict(imageView=v, imageLayout=GENERALE, sampler=0 if fermi or separati else s)
    legami = [(7, INTERO(entra), None), (7, INTERO(esce), None), (2 if separati else 1, [vista] * 3, [s] * 3 if fermi and not separati else None)]
    if separati: legami.append((0, [dict(sampler=s)] * 2, [s] * 2 if fermi else None))
    corri(r, d, testo, legami, N, (1).to_bytes(16, 'little'))
    fuori = R[:N * 16].view('<u4' if q == 'u' else '<i4' if q == 'i' else '<f4').reshape(N, 4).astype(float)
    esatto = q or che in ('Fetch', 'Size', 'Gather') or not (ing or rimp or tra)
    # Mesa sfuma i formati a 8 bit con numeri a 8 bit.
    largo = 1 if pezzo(f, a)[1][0][3] in ('UNORM', 'SNORM', 'SRGB') else 4
    return [(f'{che}{se} {tipo} {f[10:]} {m.lati} strati {m.strati} livelli {m.livelli} vista {primo}+{livelli} {da}+{strati} gira {gira} filtri {ing, rimp, tra} bordi {bordi} colore {colore} lod {piu:.2f} {minimo:.2f} {massimo:.2f} pixel {int(pixel)} ombra {int(ombra)} separati {int(separati)}',
             fuori, 0 if q else (3e-3 if circa(f, a) else 1e-4 * largo) if esatto else 0.02 * largo, lambda j: f'p {P[j]} q {Q[j]} x {X[j]} y {Y[j]}\n{testo}')]

# ---- Copiare, pulire, ingrandire.

def tratto(r, n): a = r.randrange(n); return a, r.randint(1, n - a)
def copia(r, d, i):
    tipo = r.choice(['1D', '2D', '3D', '2DArray', 'CubeArray', '1DArray']); f = r.choice(i.copiabili); a = r.choice(aspetti(f)); byte = pezzo(f, a)[0]; fuori = []
    A = Figura(r, d, f, tipo, U('TRANSFER_SRC', 'TRANSFER_DST'))
    for q in aspetti(f): A.carica(r, q)
    uguali = [g for g in i.copiabili if a == 1 and aspetti(g) == [1] and pezzo(g, 1)[0] == byte] or [f]
    def altra(g, uso=('TRANSFER_SRC', 'TRANSFER_DST'), righe=False):
        t = r.choice(['1D', '2D', '3D', '2DArray'] if tipo != '1D' else ['1D', '1DArray']) if not righe else '2D'
        B = Figura(r, d, g, t, U(*uso), righe=righe, livelli=1 if righe else None)
        for q in aspetti(g): B.carica(r, q)
        return B
    for _ in range(3):
        che = r.choice(['buffer', 'immagine', 'pulisci', 'stira', 'righe'])
        l = r.randrange(A.livelli); (x, w), (y, h), (z, p) = [tratto(r, v) for v in A.misura(l)]; s, k = tratto(r, A.strati)
        if che == 'buffer':
            riga, alta = r.choice([(0, 0), (w + r.randint(0, 5), h + r.randint(0, 3))]); n = (riga or w) * (alta or h) * p * k; da = r.randrange(4) * (byte if a == 1 else 4)
            if a != 1: da = da // 4 * 4
            v = vk.VkBufferImageCopy(bufferOffset=da, bufferRowLength=riga, bufferImageHeight=alta, imageSubresource=(a, l, s, k), imageOffset=(x, y, z), imageExtent=(w, h, p)); dati = casuali(r, f, a, n)
            b, _ = d.buffer(np.concatenate([np.zeros(da, np.uint8), dati.reshape(-1)]), MEM); giu, V = d.buffer(da + n * byte + 8, MEM); V[:] = 0xAB if pezzo(f, a)[1][0][3] in ('UINT', 'SINT', 'UNORM', 'SNORM') else 0
            d.esegui(lambda c: (vk.vkCmdCopyBufferToImage(c, b, A.m, GENERALE, 1, v), d.tutto(c), vk.vkCmdCopyImageToBuffer(c, A.m, GENERALE, giu, 1, v)))
            fuori.append((f'giù {f[10:]} da {da}', numeri(f, a, V[da:da + n * byte]), finezza(f, a), None))
        elif che in ('immagine', 'righe'):
            B = altra(r.choice(uguali) if che == 'immagine' else f, righe=che == 'righe') if che == 'immagine' or a == 1 and f in i.a_righe else None
            if B is None: continue
            m = r.randrange(B.livelli); w, h, p = [min(u, v) for u, v in zip(A.misura(l), B.misura(m))]; T = B.strati
            # Gli strati di una fila stanno al posto delle fette di una solida.
            if tipo == '3D' and B.tipo != '3D': p, k, kb = min(A.misura(l)[2], T), 1, 0
            elif tipo != '3D' and B.tipo == '3D': p, k, kb = min(A.strati, B.misura(m)[2]), 0, 1
            else: k = kb = min(A.strati, T) if tipo != '3D' else 1
            k, kb = k or p, kb or p
            if r.random() < 0.5 and che != 'righe': w, h = r.randint(1, w), r.randint(1, h)
            (x, y), (X, Y) = [[r.randint(0, u - v) for u, v in zip(M.misura(q)[:2], (w, h))] for M, q in ((A, l), (B, m))]
            q = vk.VkImageCopy(srcSubresource=(a, l, 0, k), srcOffset=(x, y, 0), dstSubresource=(a, m, 0, kb), dstOffset=(X, Y, 0), extent=(w, h, p))
            d.esegui(lambda c: vk.vkCmdCopyImage(c, A.m, GENERALE, B.m, GENERALE, 1, q)); fuori.append((f'fra immagini {f[10:]} {tipo} {A.lati} → {B.f[10:]} {B.tipo} {B.lati} {(w, h, p)}', B.rendi(a), finezza(f, a), None)) if B.f == f or genere(B.f) else None
            if che == 'righe': d.esegui(lambda c: vk.vkCmdCopyImage(c, B.m, GENERALE, A.m, GENERALE, 1, vk.VkImageCopy(srcSubresource=(a, 0, 0, 1), dstSubresource=(a, l, 0, 1), extent=(w, h, 1))))
        elif che == 'pulisci':
            q = r.randint(1, A.livelli - l); t = [(sum(aspetti(f)), l, r.choice([q, vk.VK_REMAINING_MIP_LEVELS]) if l + q == A.livelli else q, s, k)]
            if a == 1:
                v = [r.randrange(1 << 32) for _ in range(4)] if genere(f) else [r.uniform(-0.3, 1.3) for _ in range(4)]
                if 'SFLOAT' in f: v = [round(x * 32) / 32 for x in v]  # i mezzi numeri Mesa li tronca
                if genere(f) and not all(b == 32 for _, b, _ in vk.FORMATI[f][1]): v = [v & 0x3 for v in v]
                C = vk.VkClearColorValue(**({'uint32': v} if genere(f) else {'float32': v})); d.esegui(lambda c: vk.vkCmdClearColorImage(c, A.m, GENERALE, C, 1, t))
            else: C = vk.VkClearDepthStencilValue(depth=r.random(), stencil=r.randrange(256)); d.esegui(lambda c: vk.vkCmdClearDepthStencilImage(c, A.m, GENERALE, C, 1, t))
            fuori.append((f'pulita {f[10:]}', A.rendi(a), finezza(f, a), None))
        elif che == 'stira' and f in i.stirabili:
            B = altra(r.choice([g for g in i.stirabili if (g == f if a != 1 else aspetti(g) == [1] and genere(g) == genere(f))]))
            m = r.randrange(B.livelli); solide = '3D' in (tipo, B.tipo); k = 1 if solide else min(A.strati, B.strati)
            sa, sb = (0, 0) if solide else (r.randint(0, A.strati - k), r.randint(0, B.strati - k))
            def angoli(M, l):
                v = [tratto(r, v) for v in M.misura(l)]; v = [(a, a + n) for a, n in v]; return [v[k][::-1] if r.random() < 0.3 and v[k] != (0, 1) else v[k] for k in range(3)]
            da, su = angoli(A, l), angoli(B, m)
            if tipo != '3D': da[2] = (0, 1)
            if tipo != '3D': su[2] = (0, 1)  # da un'immagine piana Mesa riempie una fetta sola
            if B.tipo != '3D': su[2] = (0, 1)
            if tipo[:2] == '1D': da[1] = (0, 1)
            if B.tipo[:2] == '1D': su[1] = (0, 1)
            sfuma = int(a == 1 and f in i.lisci and r.random() < 0.6)
            if not sfuma and any(abs(((j + 0.5) * (q - p) / (v - u)) % 1) < 0.02 or abs(((j + 0.5) * (q - p) / (v - u)) % 1) > 0.98 for (p, q), (u, v) in zip(da, su) for j in range(abs(v - u))): continue
            q = vk.VkImageBlit(srcSubresource=(a, l, sa, k), srcOffsets=[tuple(v[j] for v in da) for j in (0, 1)], dstSubresource=(a, m, sb, k), dstOffsets=[tuple(v[j] for v in su) for j in (0, 1)])
            d.esegui(lambda c: vk.vkCmdBlitImage(c, A.m, GENERALE, B.m, GENERALE, 1, q, sfuma)); largo = 1 if pezzo(f, a)[1][0][3] in ('UNORM', 'SNORM', 'SRGB') else 4
            fuori.append((f'stirata {f[10:]} {tipo} {A.lati} livello {l} {da} → {B.f[10:]} {B.tipo} {B.lati} livello {m} {su} strati {sa}→{sb} {k} sfuma {sfuma}', B.rendi(a), finezza(B.f, a) + (0.02 * largo if sfuma else 3e-3 if circa(f, a) else 1e-4 if not genere(f, a) else 0), None))
    fuori.append((f'alla fine {f[10:]} {tipo} {A.lati} strati {A.strati} livelli {A.livelli}', A.rendi(a), finezza(f, a), None))
    return fuori

# ---- Scrivere.

QUALI = {'R32G32B32A32_SFLOAT': 'rgba32f', 'R16G16B16A16_SFLOAT': 'rgba16f', 'R32_SFLOAT': 'r32f', 'R8G8B8A8_UNORM': 'rgba8', 'R8G8B8A8_SNORM': 'rgba8_snorm', 'R32G32_SFLOAT': 'rg32f', 'R16G16_SFLOAT': 'rg16f', 'B10G11R11_UFLOAT_PACK32': 'r11f_g11f_b10f', 'R16_SFLOAT': 'r16f',
         'R16G16B16A16_UNORM': 'rgba16', 'A2B10G10R10_UNORM_PACK32': 'rgb10_a2', 'R16G16_UNORM': 'rg16', 'R8G8_UNORM': 'rg8', 'R16_UNORM': 'r16', 'R8_UNORM': 'r8', 'R16G16B16A16_SNORM': 'rgba16_snorm', 'R8G8_SNORM': 'rg8_snorm', 'R16_SNORM': 'r16_snorm', 'R8_SNORM': 'r8_snorm',
         'R32G32B32A32_SINT': 'rgba32i', 'R16G16B16A16_SINT': 'rgba16i', 'R8G8B8A8_SINT': 'rgba8i', 'R32_SINT': 'r32i', 'R32G32_SINT': 'rg32i', 'R16G16_SINT': 'rg16i', 'R8G8_SINT': 'rg8i', 'R16_SINT': 'r16i', 'R8_SINT': 'r8i',
         'R32G32B32A32_UINT': 'rgba32ui', 'R16G16B16A16_UINT': 'rgba16ui', 'R8G8B8A8_UINT': 'rgba8ui', 'R32_UINT': 'r32ui', 'A2B10G10R10_UINT_PACK32': 'rgb10_a2ui', 'R32G32_UINT': 'rg32ui', 'R16G16_UINT': 'rg16ui', 'R8G8_UINT': 'rg8ui', 'R16_UINT': 'r16ui', 'R8_UINT': 'r8ui'}
def scrive(r, d, i, memoria=False):
    f = r.choice(i.memorie if memoria else i.scrivibili); q = genere(f); uno = f in ('VK_FORMAT_R32_UINT', 'VK_FORMAT_R32_SINT')
    detto = QUALI.get(f[10:]) if r.random() < 0.6 or uno else None; che = r.choice(['load', 'store'] + ['atomica'] * 3 * uno + ['size'])
    if che == 'atomica' and not detto: che = 'store'
    if memoria:
        n, byte = r.randint(1, 300), pezzo(f, 1)[0]; dati = casuali(r, f, 1, n + 32); b, V = d.buffer(dati, MEM); da = 16 * r.randrange(3); lati, strati, tipo, c = (n,), 1, 'Buffer', 1; giu = lambda: numeri(f, 1, V[:len(V) // byte * byte])
        legge = f in i.solo_leggibili and che == 'load' and r.random() < 0.6; v = d.nato('BufferView', vk.VkBufferViewCreateInfo(buffer=b, format=getattr(vk, f), offset=da, range=n * byte)); sorta = 4 if legge else 5
    else:
        tipo = r.choice(list(TIPI)); m = Figura(r, d, f, tipo, U('STORAGE', 'TRANSFER_DST', 'TRANSFER_SRC'), lato=17); m.carica(r, 1); l = r.randrange(m.livelli); lati, strati, legge = m.misura(l), m.strati, False; sorta = 3
        v = d.nato('ImageView', vk.VkImageViewCreateInfo(image=m.m, viewType=TIPI[tipo][1], format=getattr(vk, f), subresourceRange=(1, l, 1, 0, m.strati))); giu = lambda: m.rendi(1); c = {'1D': 1, '2D': 2, '3D': 3, 'Cu': 3}[tipo[:2]] + (tipo in ('1DArray', '2DArray'))
    # Ogni pixel una volta, mescolati.
    x, y, z = (*lati, 1, 1)[:3]; assi = {'1DArray': (x, strati), '2DArray': (x, y, strati), 'Cube': (x, y, strati), 'CubeArray': (x, y, strati)}.get(tipo, (x, y, z)[:c]); N = min(512, int(np.prod(assi)))
    g = np.random.default_rng(r.getrandbits(32)); P, Q = np.zeros((N, 4), 'f4'), np.zeros((N, 4), 'f4'); P[:, :c] = np.stack(np.unravel_index(g.permutation(int(np.prod(assi)))[:N], assi), 1)
    Q[:] = casuali(r, 'VK_FORMAT_R32G32B32A32_SFLOAT', 1, N).view('<f4') * (0.4 if not q else 1)
    pos = ('int' if c == 1 else f'ivec{c}') + '(p.' + 'xyz'[:c] + ')'; V4 = f'{q}vec4'; colore = {'': 'q', 'u': 'floatBitsToUint(q) & 3u', 'i': '(floatBitsToInt(q) & 3) - 2'}[q]
    testo = TESTA + (f'layout(set = 0, binding = 2) uniform {q}textureBuffer I[2];\n' if legge else f'layout(set = 0, binding = 2{", " + detto if detto else ""}) uniform {"" if detto else "readonly" if che in ("load", "size") else "writeonly"} {q}image{tipo} I[2];\n')
    if not detto and not legge: testo = testo.replace('#version 450', '#version 450\n#extension GL_EXT_shader_image_load_formatted : enable')
    S = 'I[' + r.choice(['1', 'spinta.quale']) + ']'; T = {'u': 'uint', 'i': 'int', '': 'float'}[q]; op = r.choice(['Add', 'Min', 'Max', 'And', 'Or', 'Xor', 'Exchange', 'CompSwap'])
    if che == 'load': corpo = f'esce.v[k] = {"floatBitsToUint" if not q else "uvec4"}({"texelFetch" if legge else "imageLoad"}({S}, {pos}));'
    elif che == 'store': corpo = f'imageStore({S}, {pos}, {V4}({colore}));'
    elif che == 'size': corpo = f'esce.v[k] = uvec4({"textureSize" if legge else "imageSize"}({S})' + ', 0' * (4 - (2 if tipo == 'Cube' else c)) + ');'
    else: corpo = f'esce.v[k] = uvec4(imageAtomic{op}({S}, {pos}, {"int(1), " if op == "CompSwap" and q == "i" else "1u, " if op == "CompSwap" else ""}{T}(floatBitsToInt(q.x))));'
    testo += f'void main() {{ uint k = gl_GlobalInvocationID.x; vec4 p = e.v[k][0], q = e.v[k][1];\n\t{corpo} }}\n'
    entra, _ = d.buffer(np.stack([P, Q, P, P], 1).astype('<f4'), MEM); esce, R = d.buffer(N * 16, MEM)
    corri(r, d, testo, [(7, INTERO(entra), None), (7, INTERO(esce), None), (sorta, [v] * 2 if memoria else [dict(imageView=v, imageLayout=GENERALE)] * 2, None)], N, (1).to_bytes(16, 'little'))
    dove = f'{che} {op if che == "atomica" else ""} {f[10:]} {tipo} {lati} strati {strati} come {detto}'; letti = R.view('<u4' if q or che == 'size' else '<f4').reshape(N, 4).astype(float)
    return [(dove + ' letti', letti, 1e-4 if not q else 0, lambda j: f'p {P[j]} q {Q[j]}\n{testo}'), (dove + ' in memoria', giu(), finezza(f), lambda j: testo)]
def memoria(r, d, i): return scrive(r, d, i, True)

# ---- Quattro campioni in uno, e copie di chi ne ha quattro.

def unisce(r, d, i):
    f = r.choice(i.tanti); x, y = r.choice([(1, 1), (7, 5), (30, 17), (64, 24)]); m = Liscia(d, f, (x, y), r.choice([1, 1, 3]), U('COLOR_ATTACHMENT', 'TRANSFER_SRC')); m.carica(r, 1)
    copia = r.random() < 0.3; da, strati = tratto(r, m.veri); larga, alta = r.choice([(x, y), (r.randint(1, x), r.randint(1, y))]); ox, oy = r.randint(0, x - larga), r.randint(0, y - alta)
    if copia: a = Liscia(d, f, (x + r.randrange(3), y + r.randrange(3)), strati + r.randrange(2), U('COLOR_ATTACHMENT')); a.carica(r, 1); l = 0
    else: a = Figura.__new__(Figura); a.d, a.f, a.tipo, a.strati, a.livelli = d, f, '2D', strati + r.randrange(2), r.choice([1, 2]); l = r.randrange(a.livelli); a.lati = ((x + r.randrange(3)) << l, (y + r.randrange(3)) << l, 1)
    if not copia:
        a.m = d.immagine(imageType=1, format=getattr(vk, f), extent=a.lati, mipLevels=a.livelli, arrayLayers=a.strati, usage=U('TRANSFER_SRC', 'TRANSFER_DST'))
        d.esegui(lambda c: vk.vkCmdPipelineBarrier(c, 1, 0x10000, 0, 0, None, 0, None, 1, vk.VkImageMemoryBarrier(dstAccessMask=0x1ffff, newLayout=GENERALE, image=a.m, subresourceRange=a.tutta()))); a.carica(r, 1)
    X, Y, _ = a.misura(l); veri = a.veri if copia else a.strati; dove = r.randint(0, veri - strati); px, py = r.randint(0, X - larga), r.randint(0, Y - alta)
    pezzi = dict(srcSubresource=(1, 0, da, strati), srcOffset=(ox, oy, 0), dstSubresource=(1, l, dove, strati), dstOffset=(px, py, 0), extent=(larga, alta, 1))
    d.esegui(lambda c: vk.vkCmdCopyImage(c, m.m, GENERALE, a.m, GENERALE, 1, vk.VkImageCopy(**pezzi)) if copia else vk.vkCmdResolveImage(c, m.m, GENERALE, a.m, GENERALE, 1, vk.VkImageResolve(**pezzi)))
    v = a.rendi(1); return [(f'{"copia" if copia else "unisce"} {f[10:]} {x, y} x{m.veri} in {a.lati} livello {l}: {pezzi}', v, finezza(f) + np.abs(v) * 1e-6, lambda j: '')]

def campioni(d, f): return vk.vkGetPhysicalDeviceImageFormatProperties(d.fisica, getattr(vk, f), 1, 0, U('SAMPLED', 'COLOR_ATTACHMENT' if f in COLORI else 'DEPTH_STENCIL_ATTACHMENT'), 0).sampleCounts
class Insieme:
    """I formati che tutte e due le schede sanno usare."""
    def __init__(s, schede):
        p = {f: [vk.vkGetPhysicalDeviceFormatProperties(d.fisica, getattr(vk, f)) for d in schede] for f in COLORI + FONDI}; b = lambda n: getattr(vk, f'VK_FORMAT_FEATURE_{n}_BIT')
        tutti = lambda *n, campo='optimalTilingFeatures': [f for f, v in p.items() if all(getattr(v, campo) & b(k) for v in v for k in n)]
        s.leggibili, s.lisci, s.scrivibili, s.stirabili, s.copiabili = tutti('SAMPLED_IMAGE'), tutti('SAMPLED_IMAGE_FILTER_LINEAR'), tutti('STORAGE_IMAGE'), tutti('BLIT_SRC', 'BLIT_DST'), tutti('TRANSFER_SRC', 'TRANSFER_DST')
        s.memorie, s.solo_leggibili, s.a_righe = tutti('STORAGE_TEXEL_BUFFER', campo='bufferFeatures'), tutti('UNIFORM_TEXEL_BUFFER', campo='bufferFeatures'), tutti('TRANSFER_SRC', 'TRANSFER_DST', campo='linearTilingFeatures')
        s.leggibili = [f for f in s.leggibili if f not in FONDI[4:]]; s.tanti = [f for f in tutti('COLOR_ATTACHMENT', 'SAMPLED_IMAGE') if all(campioni(d, f) & 4 for d in schede)]

if __name__ == '__main__':
    seme, quante = int(sys.argv[1]), int(sys.argv[2]); solo = sys.argv[3:]
    vuole = ['robustBufferAccess', 'imageCubeArray', 'shaderImageGatherExtended', 'shaderStorageImageReadWithoutFormat', 'shaderStorageImageWriteWithoutFormat', 'shaderStorageImageExtendedFormats', 'shaderSampledImageArrayDynamicIndexing', 'shaderStorageImageArrayDynamicIndexing', 'sampleRateShading']
    schede = vk.schede(vuole, ['VK_KHR_sampler_mirror_clamp_to_edge']); insieme = Insieme(schede); male, conti = [], {}
    if solo == ['formati']: print({k: len(v) for k, v in vars(insieme).items()}, *insieme.leggibili); sys.exit()
    for k in range(seme, seme + quante):
        che = random.Random(k).choice(solo or ['legge'] * 3 + ['copia'] * 2 + ['scrive', 'memoria', 'unisce']); esiti = []
        for d in schede: esiti.append(globals()[che](random.Random(k), d, insieme)); d.pulisci()
        for (dove, a, piu, dire), (_, b, _, _) in zip(*esiti):
            conti[che] = conti.get(che, 0) + len(a)
            j = np.nonzero((~(np.abs(a - b) <= piu + np.abs(a) * 1e-5)).any(1))[0]
            if len(j):
                male.append(k); print(f'{k} {che}: {dove}\n    {len(j)} di {len(a)}, il {j[0]}: Mesa {a[j[0]]} noi {b[j[0]]}')
                if quante == 1 and dire: print(dire(j[0]))
                break
    print(f'{quante} prove, {conti}, diverse: {len(male)}'); sys.exit(bool(male))
