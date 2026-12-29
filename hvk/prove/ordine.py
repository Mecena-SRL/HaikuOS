#!/usr/bin/env python3
"""Passate una dietro l'altra con copie, calcoli, attese e domande in mezzo, a caso, sul Vulkan di Mesa e sul nostro. Le nostre fanno
passare le copie davanti ai disegni quando si può: ogni disegno deve vedere la memoria com'era quando toccava a lui.

  ordine.py SEME QUANTE     con una sola che non torna toglie i passi che non servono e dice quelli che restano

Prima `vkapi.sh`, che compila la libreria. Vuole glslang-tools, libvulkan-dev, mesa-vulkan-drivers, numpy."""
import random, sys, numpy as np, vulkan as vk
from immagini import MEM
V, P, C = vk.VK_SHADER_STAGE_VERTEX_BIT, vk.VK_SHADER_STAGE_FRAGMENT_BIT, vk.VK_SHADER_STAGE_COMPUTE_BIT
USI = MEM | sum(getattr(vk, f'VK_BUFFER_USAGE_{n}') for n in ('VERTEX_BUFFER_BIT', 'INDEX_BUFFER_BIT', 'INDIRECT_BUFFER_BIT', 'UNIFORM_BUFFER_BIT', 'CONDITIONAL_RENDERING_BIT_EXT'))
LATO, GENERALE, TUTTI = 24, vk.VK_IMAGE_LAYOUT_GENERAL, 0x10000
# Le memorie, di 16 posti da 16 parole: tre di numeri a caso, poi indici, disegni detti dalla memoria e condizioni. Le copie vengono da una uguale che non cambia.
MEMORIE, POSTI, POSTO = 'nnnids', 16, 64
# Le tele: quelle di interi non mescolano, quella di numeri fra 0 e 1 somma, l'ultima è la profondità. La terza sta nella stessa memoria di un buffer.
TELE = ['VK_FORMAT_R32_UINT', 'VK_FORMAT_R8G8B8A8_UNORM', 'VK_FORMAT_R32_UINT', 'VK_FORMAT_D32_SFLOAT']
PRENDE = {'niente': ('', 'v'), 'vertici': ('', 'v'), 'ferma': ('layout(set = 0, binding = 0) uniform B { uvec4 n[4]; };', 'n[i >> 2][i & 3u]'), 'mobile': ('layout(set = 0, binding = 1) uniform B { uvec4 n[4]; };', 'n[i >> 2][i & 3u]'),
    'memoria': ('layout(set = 0, binding = 2) readonly buffer B { uint n[16]; };', 'n[i]'), 'memoria mobile': ('layout(set = 0, binding = 3) readonly buffer B { uint n[16]; };', 'n[i]'),
    'intera': ('layout(set = 0, binding = 2) readonly buffer B { uint n[256]; };', 'n[(colore & 15u) * 16u + i]'), 'fila': ('layout(set = 0, binding = 4) readonly buffer B { uint n[16]; } b[2];', '(q.y & 1) == 0 ? b[0].n[i] : b[1].n[i]'), 'pixel': ('layout(set = 0, binding = 5) uniform usamplerBuffer t;', 'texelFetch(t, int(i)).x'),
    'immagine': ('layout(set = 0, binding = 6) uniform usampler2D t;', 'texelFetch(t, q & 3, 0).x'), 'tela 1': ('layout(set = 0, binding = 6) uniform sampler2D t;', 'packUnorm4x8(texelFetch(t, q, 0))'),
    'fondo': ('layout(set = 0, binding = 6) uniform sampler2D t;', 'floatBitsToUint(texelFetch(t, q, 0).x)'), 'scrive': ('layout(set = 0, binding = 7) buffer W { uint w[16]; };', 'v'), 'scrive prima': ('layout(set = 0, binding = 7) buffer W { uint w[16]; };', 'v'), 'legge prima': ('layout(set = 0, binding = 2) readonly buffer B { uint n[16]; };', 'v')}
PRENDE['tela 0'] = PRENDE['tela 2'] = ('layout(set = 0, binding = 6) uniform usampler2D t;', 'texelFetch(t, q, 0).x')
SPINTA = 'layout(push_constant) uniform K { vec4 dove; float z; uint colore; };\n'
CALCOLO = f'#version 450\nlayout(local_size_x = 16) in; {SPINTA}layout(set = 0, binding = 2) readonly buffer A {{ uint a[]; }}; layout(set = 0, binding = 7) buffer B {{ uint b[]; }};\nvoid main() {{ uint i = gl_GlobalInvocationID.x; b[i] = a[i] * 3u + colore; }}\n'
def netto(x, y, w, h):
    """La diagonale non passa a meno di mezzo 256esimo dal centro di un pixel: così vicino Mesa arrotonda a modo suo."""
    i, j = np.meshgrid(*[np.arange(LATO) * 256 + 128 - v for v in (x * 256 + 33, y * 256 + 75)]); return min(abs(w * v - h * i).min() for v in (j, h * 256 - j)) > np.hypot(w, h) / 2
pezzo = lambda m, da, n: {(m, k) for k in range(da // POSTO, (da + n - 1) // POSTO + 1)}

# ---- Che cosa si fa: uguale per tutte le schede. Ogni passo dice anche che cosa legge e che cosa scrive.

def scena(r):
    domande = iter(range(16)); finite = []; recenti = []; insieme = r.choice([[()], [(0, 1), (2, 1)]])  # mai le due cose: dopo una linea senza colori Mesa mescola tutte le tele come la prima
    def posto(m=None):
        """Un posto fra le memorie di numeri: spesso uno toccato da poco."""
        suoi = [x for x in recenti[-16:] if x[0] < 3 and x[0] != m]; return r.choice(suoi) if suoi and r.random() < 0.5 else (r.choice([x for x in range(3) if x != m]), r.randrange(POSTI))
    def tratto(m, n=None):
        """Un pezzo di una memoria, spesso dove qualcuno è passato da poco: chi ha un senso (indici, disegni) si copia intero."""
        passo = {'n': r.choice([1, 4, 4, 4]), 'd': 16}.get(MEMORIE[m], 4); n = n or min(r.choice([1, 2, 4, 16, 40]) * passo, POSTI * POSTO // 2); suoi = [k for x, k in recenti[-30:] if x == m]
        da = r.choice(suoi) * POSTO + r.randrange(-n + 1, POSTO) if suoi and r.random() < 0.6 else r.randrange(POSTI * POSTO); return min(max(da, 0), POSTI * POSTO - n) // passo * passo, n
    che_ok = lambda d: d['che'] not in ('vertici', 'legge prima', 'scrive prima')
    def disegno(tele, fondo, sola):
        come, che = r.choice(['subito', 'subito', 'subito', 'indici', 'memoria']), r.choice(list(PRENDE) + ['intera'] * 3 + ['fondo'] * (fondo == 2) * 9); (m, k), (m1, k1), colore = posto(), posto(), r.getrandbits(32); legge, scrive = set(), set()
        if che.startswith('tela') and int(che[5:]) in tele or che == 'fondo' and fondo == 1 or che == 'scrive prima' and come != 'subito': return disegno(tele, fondo, sola)
        while not netto(*(lati := (r.randrange(LATO - 2), r.randrange(LATO - 2), r.randint(2, LATO), r.randint(2, LATO)))): pass
        x, y, w, h = lati; liv, strato = r.randrange(2), r.randrange(2); j = r.randrange(POSTI); se = (r.randrange(POSTI * 16), r.randrange(2)) if r.random() < 0.25 else None
        if che.startswith('scrive'): scrive = {(m, k)}
        elif che == 'immagine': legge = {('T', liv, strato)}
        elif che == 'intera': colore = colore & ~15 | k; legge = {(m, k)}
        elif che in ('tela 0', 'tela 1', 'tela 2', 'fondo'): legge = {('C', 3 if che == 'fondo' else int(che[5:]))}
        elif che != 'niente': legge = {(m, k)} | ({(m1, k1)} if che == 'fila' else set())
        legge |= {'subito': set(), 'indici': {(3, j)}, 'memoria': {(4, j)}}[come] | ({(5, se[0] // 16)} if se else set())
        k_ = next(domande, None) if not sola and r.random() < 0.15 else None
        return dict(come=come, che=che, m=m, k=k, m1=m1, k1=k1, liv=liv, strato=strato, j=j, se=se, legge=legge, scrive=scrive, domanda=k_, profondo=fondo == 1 and r.random() < 0.6, z=r.choice([0.25, 0.5, 0.75]), colore=colore,
            quante=r.randint(1, 2), dove=[(v + s) / LATO * 2 - 1 for v, s in ((x, 33 / 256), (y, 75 / 256), (x + w, 33 / 256), (y + h, 75 / 256))])
    passi, ultima = [], None
    for _ in range(r.randint(4, 22)):
        che = r.choice(['passata'] * 8 + ['copia'] * 5 + ['aggiorna', 'riempi', 'riempi', 'carica', 'calcola', 'dalla tela', 'sulla tela', 'stessa memoria', 'risposta']); m = r.choice([0, 0, 1, 1, 2, 2, 3, 4, 5] + [x for x, _ in recenti[-9:]]); p = dict(che=che, attesa=r.random() < 0.6, legge=set(), scrive=set())
        if che == 'passata':
            # Di solito si torna sulla tela di prima.
            tele, fondo = ultima if ultima and r.random() < 0.75 else (r.choice([(0,), (0,), (1,), (1,), (2,)] + insieme), r.choice([0, 1, 1]))
            ultima = tele, fondo; fondo = 2 if fondo and r.random() < 0.3 else fondo; sola = next(domande, None) if r.random() < 0.15 else None
            p.update(tele=tele, fondo=fondo, sola=sola, pulisce=[r.random() < 0.08 for _ in range(4)], via=r.choice(['oggetto', 'oggetto', 'dipende', 'comandi']), disegni=[], spazza=r.random() < 0.05)
            legge, scrive = set(), {('C', t) for t in tele} | ({('C', 3)} if fondo else set())
            for _ in range(r.randint(0 if r.random() < 0.1 else 1, 4)):
                d = disegno(tele, fondo, sola is not None); suoi = d['legge'] - ({('C', 3)} if fondo == 2 else set())
                # Chi scrive e chi legge la stessa cosa non stanno insieme, se in mezzo non si aspetta: può solo il programma dei pixel, e solo chi l'ha detto.
                cozza = lambda m: d['scrive'] & (legge | scrive) & m or suoi & scrive & m; mie = {(m, k) for m in range(3) for k in range(POSTI)}; d['aspetta'] = bool(cozza(mie)) or p['via'] == 'dipende' and r.random() < 0.2
                if not cozza({(m, k) for m in (3, 4, 5, 'C', 'T') for k in range(POSTI)}) and (not d['aspetta'] or p['via'] == 'dipende' and che_ok(d)): p['disegni'].append(d); legge |= suoi; scrive |= d['scrive']; recenti += sorted(x for x in suoi | d['scrive'] if x[0] in range(6))
            finite += [k for k in [sola] + [d['domanda'] for d in p['disegni']] if k is not None]
            p.update(legge=legge, scrive=scrive)
        elif che == 'copia':
            da, n = tratto(m); altra = r.choice([x for x in range(3) if x != m]) if MEMORIE[m] == 'n' and r.random() < 0.3 else None; a = tratto(m, n)[0]; p.update(m=m, altra=altra, da=da, a=a, n=n, legge=pezzo(altra, da, n) if altra is not None else set(), scrive=pezzo(m, a, n))
        elif che in ('aggiorna', 'riempi'):
            m = r.choice([0, 1, 2, 5]) if che == 'riempi' else m; da, n = tratto(m); da, n = da & ~3, n + 3 & ~3; a = tratto(m, n)[0] & ~(15 if MEMORIE[m] == 'd' else 3); p.update(m=m, da=da, a=a, n=n, v=r.getrandbits(32) if MEMORIE[m] == 'n' else r.randrange(2), scrive=pezzo(m, a, n))
        elif che == 'carica': liv, strato = r.randrange(2), r.randrange(2); p.update(liv=liv, strato=strato, da=r.randrange(64) * 4, scrive={('T', liv, strato)})
        elif che == 'calcola': m, k = posto(); a, j = posto(m); p.update(m=m, k=k, a=a, j=j, colore=r.getrandbits(8), legge={(m, k)}, scrive={(a, j)})
        elif che == 'dalla tela': t, m = r.randrange(4), r.randrange(3); a = tratto(m, 64)[0] & ~3; p.update(t=t, m=m, a=a, x=r.randrange(LATO - 4), y=r.randrange(LATO - 4), legge={('C', t)}, scrive=pezzo(m, a, 64))
        elif che == 'sulla tela': t = r.randrange(3); p.update(t=t, da=r.randrange(64) * 4, x=r.randrange(LATO - 4), y=r.randrange(LATO - 4), scrive={('C', t)})
        elif che == 'stessa memoria': m = r.randrange(3); a = tratto(m, 256)[0] & ~3; p.update(m=m, a=a, da=r.randrange(LATO * LATO - 64) * 4, scrive=pezzo(m, a, 256) | {('C', 2)})
        elif finite: m = r.randrange(3); a = tratto(m, 8)[0] & ~7; p.update(m=m, a=a, domanda=r.choice(finite), scrive=pezzo(m, a, 8))
        else: continue
        passi.append(p)
    return passi

# ---- Farlo su una scheda.

def fa(d, seme, passi):
    g = np.random.default_rng(seme); fatti = {}; vista_ = lambda m, f, a, l=0, s=0: d.nato('ImageView', vk.VkImageViewCreateInfo(image=m, viewType=1, format=getattr(vk, f), subresourceRange=(a, l, 1, s, 1)))
    def una(che, f):
        if che not in fatti: fatti[che] = f()
        return fatti[che]
    numeri = {'n': lambda: g.integers(0, 1 << 32, POSTI * 16, np.uint32), 'i': lambda: g.integers(0, 4, POSTI * 16, np.uint32), 's': lambda: g.integers(0, 2, POSTI * 16, np.uint32),
        'd': lambda: np.stack([g.integers(3, 5, POSTI * 4), g.integers(0, 3, POSTI * 4) > 0, 0 * g.integers(0, 1, POSTI * 4), g.integers(0, 4, POSTI * 4)], 1).astype(np.uint32)}
    mem = [d.buffer(numeri[t](), USI) for t in MEMORIE]; fonti = {t: d.buffer(numeri[t](), USI) for t in 'nids'}
    # Le tele, e l'immagine che si legge: due livelli, due strati.
    tele, viste, figure = [], [], []
    for f in TELE:
        z = 'D32' in f; m = d.nato('Image', vk.VkImageCreateInfo(imageType=1, format=getattr(vk, f), extent=(LATO, LATO, 1), mipLevels=1, arrayLayers=1, samples=1, usage=vk.VK_IMAGE_USAGE_TRANSFER_SRC_BIT | vk.VK_IMAGE_USAGE_TRANSFER_DST_BIT | vk.VK_IMAGE_USAGE_SAMPLED_BIT | (32 if z else 16)))
        s = d.memoria(vk.vkGetImageMemoryRequirements(d.d, m)); vk.vkBindImageMemory(d.d, m, s, 0); tele.append(m); viste.append(vista_(m, f, 2 if z else 1))
        if len(tele) == 3: stessa = d.nato('Buffer', vk.VkBufferCreateInfo(size=LATO * LATO * 4, usage=USI)); vk.vkBindBufferMemory(d.d, stessa, s, 0)
    foto = d.immagine(imageType=1, format=vk.VK_FORMAT_R32_UINT, extent=(8, 8, 1), mipLevels=2, arrayLayers=2, usage=vk.VK_IMAGE_USAGE_TRANSFER_SRC_BIT | vk.VK_IMAGE_USAGE_TRANSFER_DST_BIT | vk.VK_IMAGE_USAGE_SAMPLED_BIT); viste_foto = {(l, s): vista_(foto, 'VK_FORMAT_R32_UINT', 1, l, s) for l in range(2) for s in range(2)}
    tipi = [6, 8, 7, 9, 7, 4, 1, 7]; strato = d.nato('DescriptorSetLayout', vk.VkDescriptorSetLayoutCreateInfo(pBindings=[vk.VkDescriptorSetLayoutBinding(binding=k, descriptorType=t, descriptorCount=1 + (k == 4), stageFlags=V | P | C) for k, t in enumerate(tipi)]))
    disp = d.nato('PipelineLayout', vk.VkPipelineLayoutCreateInfo(pSetLayouts=[strato], pPushConstantRanges=[(V | P | C, 0, 24)])); pozza = d.nato('DescriptorPool', vk.VkDescriptorPoolCreateInfo(maxSets=128, pPoolSizes=[(t, 512) for t in range(11)])); lettore = d.nato('Sampler', vk.VkSamplerCreateInfo(maxLod=0.0))
    domande = d.nato('QueryPool', vk.VkQueryPoolCreateInfo(queryType=vk.VK_QUERY_TYPE_OCCLUSION, queryCount=16)); stadio = lambda s, testo, nome: vk.VkPipelineShaderStageCreateInfo(stage=s, module=d.programma(testo, nome), pName=b'main')
    def passata(t, z, pulisce=(0,) * 4, dipende=0):
        quali = [*t] + [3] * bool(z); a = [vk.VkAttachmentDescription(format=getattr(vk, TELE[k]), samples=1, loadOp=int(pulisce[k]), storeOp=0, stencilLoadOp=2, stencilStoreOp=1, initialLayout=GENERALE, finalLayout=GENERALE) for k in quali]; f = 0x8000
        lega = dict(pDependencies=[vk.VkSubpassDependency(0xffffffff, 0, TUTTI, f, 0x18000, 0x18000, 0), vk.VkSubpassDependency(0, 0xffffffff, f, TUTTI, 0x18000, 0x18000, 0), vk.VkSubpassDependency(0, 0, 0x88, 0x80, 0x40, 0x60, 1)]) if dipende else {}
        return d.nato('RenderPass', vk.VkRenderPassCreateInfo(pAttachments=a, pSubpasses=[vk.VkSubpassDescription(pColorAttachments=[(k, GENERALE) for k in range(len(t))], **({'pDepthStencilAttachment': vk.VkAttachmentReference(len(t), GENERALE)} if z else {}))], **lega))
    def linea(q, t, z, via):
        che, indici = q['che'], q['come'] == 'indici'; dice, prende = PRENDE[che]; nome = lambda k: ('vec4', f'vec4(c & 7u, c >> 3 & 7u, c >> 6 & 7u, c >> 9 & 7u) / 255.0') if k == 1 else ('uint', 'c'); prima = 'prima' in che
        vert = f'#version 450\n{SPINTA}{"layout(location = 0) in uint c; " * (che == "vertici")}layout(location = 0) flat out uint v; {dice * prima}\nvoid main() {{ vec2 p = vec2(gl_VertexIndex & 1, gl_VertexIndex >> 1 & 1); gl_Position = vec4(mix(dove.xy, dove.zw, p), z, 1.0); v = {dict(vertici="c").get(che, "n[gl_VertexIndex + 5]" if che == "legge prima" else "colore")}; {"w[gl_VertexIndex & 3] = colore + uint(gl_VertexIndex);" * (che == "scrive prima")} }}\n'
        frag = f'#version 450\n{SPINTA}layout(location = 0) flat in uint v; {" ".join(f"layout(location = {j}) out {nome(k)[0]} o{j};" for j, k in enumerate(t))} {dice * (not prima)}\nvoid main() {{ ivec2 q = ivec2(gl_FragCoord.xy); uint i = uint(q.x) & 15u; {"atomicAdd(w[i], v);" * (che == "scrive")} uint c = {prende}; {" ".join(f"o{j} = {nome(k)[1]};" for j, k in enumerate(t))} }}\n'
        nella = dict(pNext=vk.VkPipelineRenderingCreateInfoKHR(pColorAttachmentFormats=[getattr(vk, TELE[k]) for k in t], depthAttachmentFormat=getattr(vk, TELE[3]) if z else 0)) if via == 'comandi' else dict(renderPass=una(('base', t, bool(z)), lambda: passata(t, z)))
        p = vk.vkCreateGraphicsPipelines(d.d, 0, 1, vk.VkGraphicsPipelineCreateInfo(pStages=[stadio(V, vert, 'vert'), stadio(P, frag, 'frag')], layout=disp, **nella,
            pVertexInputState=vk.VkPipelineVertexInputStateCreateInfo(**(dict(pVertexBindingDescriptions=[(0, 4, 1)], pVertexAttributeDescriptions=[(0, 0, vk.VK_FORMAT_R32_UINT, 0)]) if che == 'vertici' else {})),
            pInputAssemblyState=vk.VkPipelineInputAssemblyStateCreateInfo(topology=3 if indici else 4), pViewportState=vk.VkPipelineViewportStateCreateInfo(pViewports=[vk.VkViewport(0, 0, LATO, LATO, 0, 1)], pScissors=[vk.VkRect2D((0, 0), (LATO, LATO))]),
            pRasterizationState=vk.VkPipelineRasterizationStateCreateInfo(lineWidth=1.0), pMultisampleState=vk.VkPipelineMultisampleStateCreateInfo(rasterizationSamples=1), pDepthStencilState=vk.VkPipelineDepthStencilStateCreateInfo(depthTestEnable=int(bool(z)), depthWriteEnable=int(q['profondo']), depthCompareOp=3),
            pColorBlendState=vk.VkPipelineColorBlendStateCreateInfo(pAttachments=[vk.VkPipelineColorBlendAttachmentState(blendEnable=int(k == 1), srcColorBlendFactor=1, dstColorBlendFactor=1, srcAlphaBlendFactor=1, dstAlphaBlendFactor=1, colorWriteMask=15) for k in t]))); d.nati.append((vk.vkDestroyPipeline, p)); return p
    def lega(c, punto, dove=(0, 0, 0, 0), z=0.0, colore=0, mobili=(0, 0), **quali):
        """Un gruppo nuovo, con solo ciò che serve."""
        s = vk.vkAllocateDescriptorSets(d.d, vk.VkDescriptorSetAllocateInfo(descriptorPool=pozza, pSetLayouts=[strato]))
        for k, v in quali.items(): k = int(k[1:]); vk.vkUpdateDescriptorSets(d.d, 1, vk.VkWriteDescriptorSet(dstSet=s, dstBinding=k, descriptorType=tipi[k], **v), 0, None)
        vk.vkCmdBindDescriptorSets(c, punto, disp, 0, 1, [s], 2, list(mobili)); b = np.array([*dove, z, 0], '<f4').view('<u4'); b[5] = colore; vk.vkCmdPushConstants(c, disp, V | P | C, 0, 24, np.ctypeslib.as_ctypes(b))
    posto = lambda m, k, n=1: dict(descriptorCount=1, pBufferInfo=[dict(buffer=mem[m][0], offset=k * POSTO, range=POSTO)]); figura = lambda v: dict(descriptorCount=1, pImageInfo=[dict(sampler=lettore, imageView=v, imageLayout=GENERALE)])
    chieste = set()
    def chiede(c, k, f):
        if k is not None: chieste.add(k); vk.vkCmdBeginQuery(c, domande, k, 1)
        f()
        if k is not None: vk.vkCmdEndQuery(c, domande, k)
    def disegna(c, q, t, z, via):
        che, m, k, j = q['che'], q['m'], q['k'], q['j']; vk.vkCmdBindPipeline(c, 0, una((che, q['come'] == 'indici', q['profondo'], t, bool(z), via == 'comandi'), lambda: linea(q, t, z, via))); quali = {}; mobili = [0, 0]
        if che == 'vertici': vk.vkCmdBindVertexBuffers(c, 0, 1, [mem[m][0]], [k * POSTO])
        elif che == 'intera': quali = {'b2': dict(descriptorCount=1, pBufferInfo=[dict(buffer=mem[m][0], range=vk.VK_WHOLE_SIZE)])}
        elif che in ('ferma', 'memoria', 'legge prima'): quali = {'b0' if che == 'ferma' else 'b2': posto(m, k)}
        elif 'mobile' in che: b = che != 'mobile'; quali = {'b3' if b else 'b1': posto(m, 0)}; mobili[b] = k * POSTO
        elif che == 'fila': quali = {'b4': dict(descriptorCount=2, pBufferInfo=[dict(buffer=mem[a][0], offset=b * POSTO, range=POSTO) for a, b in ((m, k), (q['m1'], q['k1']))])}
        elif che == 'pixel': quali = {'b5': dict(descriptorCount=1, pTexelBufferView=[d.nato('BufferView', vk.VkBufferViewCreateInfo(buffer=mem[m][0], format=vk.VK_FORMAT_R32_UINT, offset=k * POSTO, range=POSTO))])}
        elif che == 'immagine': quali = {'b6': figura(viste_foto[q['liv'], q['strato']])}
        elif che[:4] == 'tela' or che == 'fondo': quali = {'b6': figura(viste[3 if che == 'fondo' else int(che[5:])])}
        elif 'scrive' in che: quali = {'b7': posto(m, k)}
        lega(c, 0, q['dove'], q['z'], q['colore'], mobili, **quali)
        if q['se']: vk.vkCmdBeginConditionalRenderingEXT(c, vk.VkConditionalRenderingBeginInfoEXT(buffer=mem[5][0], offset=4 * q['se'][0], flags=q['se'][1]))
        vk.vkCmdBindIndexBuffer(c, mem[3][0], j * POSTO, 1)
        chiede(c, q['domanda'], {'indici': lambda: vk.vkCmdDrawIndexed(c, 3 * q['quante'], 1, j & 7, 0, j & 3), 'memoria': lambda: vk.vkCmdDrawIndirect(c, mem[4][0], j * POSTO + 16 * (j & 1), q['quante'], 16), 'subito': lambda: vk.vkCmdDraw(c, 4, 1, 0, j & 3)}[q['come']])
        if q['se']: vk.vkCmdEndConditionalRenderingEXT(c)
    def registra(c):
        letti, scritti = set(), set(); vk.vkCmdResetQueryPool(c, domande, 0, 16)
        def nuova(k, m):
            vk.vkCmdPipelineBarrier(c, TUTTI, TUTTI, 0, 0, None, 0, None, 1, vk.VkImageMemoryBarrier(srcAccessMask=0x1ffff, dstAccessMask=0x1ffff, oldLayout=0, newLayout=GENERALE, image=m, subresourceRange=(2 if k == 3 else 1, 0, 1 + (k == 4), 0, 1 + (k == 4))))
            if k == 3: vk.vkCmdClearDepthStencilImage(c, m, GENERALE, vk.VkClearDepthStencilValue(1.0, 0), 1, [vk.VkImageSubresourceRange(2, 0, 1, 0, 1)])
            elif k < 3: vk.vkCmdClearColorImage(c, m, GENERALE, vk.VkClearColorValue(uint32=[0] * 4), 1, [vk.VkImageSubresourceRange(1, 0, 1, 0, 1)])
        for k, m in enumerate(tele + [foto]): nuova(k, m)
        for l in range(2): vk.vkCmdCopyBufferToImage(c, fonti['n'][0], foto, GENERALE, 1, [vk.VkBufferImageCopy(imageSubresource=(1, l, 0, 2), imageExtent=(8 >> l, 8 >> l, 1))])
        d.tutto(c)
        for p in passi:
            che, dipende = p['che'], p.get('via') == 'dipende'; m, a = p.get('m'), p.get('a')
            if not dipende and (p['attesa'] or p['scrive'] & (letti | scritti) or p['legge'] & scritti): d.tutto(c); letti, scritti = set(), set()
            letti, scritti = (set(), set()) if dipende else (letti | p['legge'], scritti | p['scrive'])
            if che == 'passata':
                t, z, via = p['tele'], p['fondo'], p['via']; area = ((0, 0), (LATO, LATO)); tinte = [vk.VkClearValue(color=vk.VkClearColorValue(uint32=[0x01020304 * (k != 1)] * 4)) for k in t] + [vk.VkClearValue(depthStencil=(0.75, 0))] * bool(z)
                def tutta():
                    if via == 'comandi':
                        parte = lambda j, k: vk.VkRenderingAttachmentInfoKHR(imageView=viste[k], imageLayout=GENERALE, loadOp=int(p['pulisce'][k]), storeOp=0, clearValue=tinte[j]); vk.vkCmdBeginRenderingKHR(c, vk.VkRenderingInfoKHR(renderArea=area, layerCount=1, pColorAttachments=[parte(*x) for x in enumerate(t)], **({'pDepthAttachment': parte(len(t), 3)} if z else {})))
                    else:
                        q = una(('passata', t, bool(z), dipende, *p['pulisce']), lambda: passata(t, z, p['pulisce'], dipende)); f = una(('quadro', t, bool(z)), lambda: d.nato('Framebuffer', vk.VkFramebufferCreateInfo(renderPass=q, pAttachments=[viste[k] for k in t] + [viste[3]] * bool(z), width=LATO, height=LATO, layers=1)))
                        vk.vkCmdBeginRenderPass(c, vk.VkRenderPassBeginInfo(renderPass=q, framebuffer=f, renderArea=area, pClearValues=tinte or [vk.VkClearValue()]), 0)
                    for q in p['disegni']:
                        if q['aspetta']: vk.vkCmdPipelineBarrier(c, 0x88, 0x80, 1, 1, vk.VkMemoryBarrier(srcAccessMask=0x40, dstAccessMask=0x60), 0, None, 0, None)
                        disegna(c, q, t, z, via)
                    if p['spazza'] and t: vk.vkCmdClearAttachments(c, 1, vk.VkClearAttachment(1, 0, vk.VkClearValue(color=vk.VkClearColorValue(uint32=[0] * 4))), 1, vk.VkClearRect(((3, 4), (5, 6)), 0, 1))
                    vk.vkCmdEndRenderingKHR(c) if via == 'comandi' else vk.vkCmdEndRenderPass(c)
                chiede(c, p['sola'], tutta)
            elif che == 'copia': vk.vkCmdCopyBuffer(c, (mem[p['altra']] if p['altra'] is not None else fonti[MEMORIE[m]])[0], mem[m][0], 1, vk.VkBufferCopy(p['da'], a, p['n']))
            elif che == 'aggiorna': vk.vkCmdUpdateBuffer(c, mem[m][0], a, p['n'], np.ctypeslib.as_ctypes(fonti[MEMORIE[m]][1][p['da'] & ~15 if m == 4 else p['da']:][:p['n']].copy()))
            elif che == 'riempi': vk.vkCmdFillBuffer(c, mem[m][0], a, p['n'], p['v'])
            elif che == 'carica': vk.vkCmdCopyBufferToImage(c, fonti['n'][0], foto, GENERALE, 1, [vk.VkBufferImageCopy(bufferOffset=p['da'], imageSubresource=(1, p['liv'], p['strato'], 1), imageOffset=(1, 0, 0), imageExtent=(3, 4, 1))])
            elif che == 'calcola': vk.vkCmdBindPipeline(c, 1, una('calcola', calcolo)); lega(c, 1, colore=p['colore'], b2=posto(m, p['k']), b7=posto(a, p['j'])); vk.vkCmdDispatch(c, 1, 1, 1)
            elif che == 'dalla tela': vk.vkCmdCopyImageToBuffer(c, tele[p['t']], GENERALE, mem[m][0], 1, [vk.VkBufferImageCopy(bufferOffset=a, imageSubresource=(1 + (p['t'] == 3), 0, 0, 1), imageOffset=(p['x'], p['y'], 0), imageExtent=(4, 4, 1))])
            elif che == 'sulla tela': vk.vkCmdCopyBufferToImage(c, fonti['n'][0], tele[p['t']], GENERALE, 1, [vk.VkBufferImageCopy(bufferOffset=p['da'], imageSubresource=(1, 0, 0, 1), imageOffset=(p['x'], p['y'], 0), imageExtent=(4, 4, 1))])
            elif che == 'stessa memoria': vk.vkCmdCopyBuffer(c, fonti['n'][0], stessa, 1, vk.VkBufferCopy(0, p['da'], 256)); d.tutto(c); vk.vkCmdCopyBuffer(c, stessa, mem[m][0], 1, vk.VkBufferCopy(p['da'], a, 256)); nuova(2, tele[2]); d.tutto(c)
            elif p['domanda'] in chieste: vk.vkCmdCopyQueryPoolResults(c, domande, p['domanda'], 1, mem[m][0], a, 8, vk.VK_QUERY_RESULT_64_BIT | vk.VK_QUERY_RESULT_WAIT_BIT)
    def calcolo(): p = vk.vkCreateComputePipelines(d.d, 0, 1, vk.VkComputePipelineCreateInfo(stage=stadio(C, CALCOLO, 'comp'), layout=disp)); d.nati.append((vk.vkDestroyPipeline, p)); return p
    d.esegui(registra); fuori = d.buffer(5 * LATO * LATO * 4, USI)
    def legge(c):
        for k, m in enumerate(tele): vk.vkCmdCopyImageToBuffer(c, m, GENERALE, fuori[0], 1, [vk.VkBufferImageCopy(bufferOffset=k * LATO * LATO * 4, imageSubresource=(1 + (k == 3), 0, 0, 1), imageExtent=(LATO, LATO, 1))])
        for l in range(2): vk.vkCmdCopyImageToBuffer(c, foto, GENERALE, fuori[0], 1, [vk.VkBufferImageCopy(bufferOffset=4 * LATO * LATO * 4 + 512 * l, imageSubresource=(1, l, 0, 2), imageExtent=(8 >> l, 8 >> l, 1))])
    d.esegui(legge); parole = lambda v: v.view('<u4').copy(); v = parole(fuori[1]).reshape(5, -1)
    return [(f'memoria {k}', parole(b)) for k, (_, b) in enumerate(mem)] + [(n, v[k]) for k, n in enumerate(['tela 0', 'tela 1', 'tela 2', 'fondo', 'foto'])]

if __name__ == '__main__':
    seme, quante = int(sys.argv[1]), int(sys.argv[2]); due = vk.schede(['fragmentStoresAndAtomics', 'vertexPipelineStoresAndAtomics', 'drawIndirectFirstInstance', 'multiDrawIndirect', 'occlusionQueryPrecise'], ['VK_EXT_conditional_rendering', 'VK_KHR_dynamic_rendering', 'VK_KHR_depth_stencil_resolve', 'VK_KHR_create_renderpass2'],
        dict(ConditionalRenderingFeaturesEXT='conditionalRendering', DynamicRenderingFeaturesKHR='dynamicRendering')); male, tanti = [], 0
    def diversi(k, passi):
        a, b = [(fa(d, k, passi), d.pulisci())[0] for d in due]; return [(n, j[0], len(j), x[j[0]], y[j[0]]) for (n, x), (_, y) in zip(a, b) if len(j := np.nonzero(x != y)[0])]
    for k in range(seme, seme + quante):
        passi = scena(random.Random(k)); tanti += len(passi); no = diversi(k, passi)
        if not no: continue
        male.append(k); print(f'{k}: ' + '; '.join(f'{n}: {q} parole, la {j}: Mesa {x:x} noi {y:x}' for n, j, q, x, y in no))
        if quante > 1: continue
        j = 0
        while j < len(passi):
            if diversi(k, passi[:j] + passi[j + 1:]): passi.pop(j)
            else: j += 1
        print(diversi(k, passi), *passi, sep='\n  ')
    print(f'{quante} prove, {tanti} passi; prove che non tornano: {len(male)} {male[:20]}'); sys.exit(bool(male))
