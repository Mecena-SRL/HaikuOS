#!/usr/bin/env python3
"""Programmi di geometria a caso, sul Vulkan di Mesa e sul nostro: figure d'ogni forma coi loro vicini, vertici creati a condizione e in
cicli, più strati e più riquadri, vertici salvati da più file, figure contate.

  geometria.py SEME QUANTE     con una sola che non torna fa vedere i programmi e i primi numeri diversi

Prima `vkapi.sh`, che compila la libreria. Vuole glslang-tools, libvulkan-dev, mesa-vulkan-drivers, numpy."""
import random, sys, numpy as np, vulkan as vk
from salvate import USI, GENERALE, V, P
G, LATO, FONDO, CHI = vk.VK_SHADER_STAGE_GEOMETRY_BIT, 40, vk.VK_FORMAT_D32_SFLOAT, vk.VK_FORMAT_R32_UINT
ENTRANO = dict(points=1, lines=2, lines_adjacency=4, triangles=3, triangles_adjacency=6)
FORME = 'points lines lines triangles triangles triangles lines_adjacency lines_adjacency triangles_adjacency triangles_adjacency'.split()
VERTICE = '''#version 450
layout(location = 0) in vec4 posto; layout(location = 1) in uvec4 altri; layout(location = 0) out uint suo; layout(location = 1) out uvec4 dato;
void main() { gl_Position = posto; gl_PointSize = 1.0 + float(altri.x & 3u); suo = uint(gl_VertexIndex) * 16u + uint(gl_InstanceIndex); dato = altri; }
'''
COMUNI = '''uint dati = 0u, messi = 0u; int vista;
uint trita(uint k) { dati = (dati ^ k) * 0x9E3779B1u + 0x7F4A7C15u; dati ^= dati >> 15; return dati >> 3; }
void apre() { vista = int(trita(5u) % VISTE); }  // Mesa vuole un riquadro solo per striscia, anche di punti
'''

class Geometria:
    """Un programma di geometria, e quello dei pixel che dice di che figura è ognuno."""
    def __init__(s, r, entra, strati, viste):
        s.r, s.n, s.strati, s.viste, s.esce = r, ENTRANO[entra], strati > 1 and r.random() < 0.8, viste, r.choice(['points', 'line_strip', 'triangle_strip', 'triangle_strip'])
        # Più file di vertici solo se sono punti. Ognuna ha i suoi numeri, e una memoria è di una sola.
        s.file = r.choice([1, 1, 2, 4]) if s.esce == 'points' else 1; s.numeri, s.passi, s.taglia = [[] for _ in range(s.file)], [0] * 4, r.choice([0, 0, 0, 2])
        salva, libere, dice, posto = r.random() < 0.7, r.sample(range(4), 4), [], 1
        for f in range(s.file):
            mie = {libere.pop(): 0 for _ in range(r.randint(1, len(libere) - s.file + f + 1))} if salva and (f == 0 or r.random() < 0.8) else {}
            def prendi(n, b=None):
                if not mie or not n or r.random() < 0.2: return None
                b = r.choice(list(mie)) if b is None else b; da = mie[b] + 4 * r.choice([0, 0, 1]); mie[b] = da + 4 * n; return b, da
            for k in range(r.randint(1, 3)):
                n = r.choice([1, 2, 4]); tipo = {1: 'uint', 2: 'uvec2', 4: 'uvec4'}[n]; dove = prendi(n); nome = f'n{f}{k}'; s.numeri[f].append((nome, tipo, n))
                dice.append(f'layout(stream = {f}, location = {posto}{", xfb_buffer = %d, xfb_offset = %d" % dove if dove else ""}) flat out {tipo} {nome};'); posto += 1
            if f == 0:
                primo = next(iter(mie), None); posti = [prendi(n, primo) for n in (4, 1, s.taglia)] if mie else [None] * 3; q = [f'layout(xfb_offset = {p[1]}) ' if p else '' for p in posti]
                dice.append(f'{f"layout(xfb_buffer = {primo}) " if mie else ""}out gl_PerVertex {{ {q[0]}vec4 gl_Position; {q[1]}float gl_PointSize;{f" {q[2]}float gl_ClipDistance[{s.taglia}];" if s.taglia else ""} }};')
            for b, n in mie.items(): s.passi[b] = n + 4 * r.choice([0, 0, 1, 3]) if n else 0
        # Mesa tiene il posto per le strisce contando le figure che ci stanno: con troppe strisce corte scrive fuori.
        corpo, danno, strisce = s.blocco(0, False); s.quanti = max(min(48, danno + r.choice([-3, 0, 0, 7])), strisce + dict(points=1, line_strip=2, triangle_strip=3)[s.esce])
        if not danno: corpo.append('if (gl_PrimitiveIDIn < 0) E0(0u, 0u, vec4(0));')  # Mesa cade se nessuno crea niente
        s.testo = '\n'.join(['#version 450', f'#define QUANTI {s.quanti}', f'#define STRATI {strati}', f'#define VISTE {viste}',
            f'layout({entra}, invocations = {r.choice([1, 1, 1, 2, 5])}) in; layout({s.esce}, max_vertices = QUANTI) out;',
            'layout(location = 0) in uint suo[]; layout(location = 1) in uvec4 dato[]; layout(set = 0, binding = 0) buffer Conta { uint conta[]; };', 'in gl_PerVertex { vec4 gl_Position; float gl_PointSize; } gl_in[];',
            *(f'layout(xfb_buffer = {b}, xfb_stride = {p}) out;' for b, p in enumerate(s.passi) if p), *dice, COMUNI, *map(s.manda, range(s.file)),
            'void main() {', '\tdati = suo[0] * 77u + uint(gl_PrimitiveIDIn) * 5u + uint(gl_InvocationID); apre(); atomicAdd(conta[gl_PrimitiveIDIn & 31], dati);', *('\t' + l for l in corpo), '}', ''])
        nome, tipo, n = s.numeri[0][0]
        s.pixel = f'#version 450\nlayout(location = 1) flat in {tipo} n; layout(location = 0) out uint c;\nvoid main() {{ c = {"n" if n == 1 else "n.x"} * 1024u + uint(gl_PrimitiveID) * 256u{" + uint(gl_Layer) * 32u" if s.strati else ""}{" + uint(gl_ViewportIndex)" if viste > 1 else ""} + 1u; }}\n'
    def manda(s, f):
        """La funzione che dà un vertice alla fila `f`: tutti i suoi numeri, e in quella che si disegna anche dove sta."""
        r = s.r; righe = [f'{nome} = {tipo}({", ".join(r.choice([f"trita({r.randrange(99)}u)", f"dato[j].{r.choice("xyzw")}", "suo[j]"]) for _ in range(n))});' for nome, tipo, n in s.numeri[f]]
        if f == 0:
            # A ogni vertice una profondità a caso: due figure sullo stesso piano si contenderebbero i pixel per un arrotondamento.
            righe += ['gl_Position = gl_in[j].gl_Position + d;', 'gl_Position.z = float(trita(6u) & 0xFFFFu) / 65536.0 * gl_Position.w;', 'gl_PointSize = gl_in[j].gl_PointSize + float(k & 1u);', 'gl_PrimitiveID = int(suo[j] + k * 3u);']
            # Al primo disegno di un dispositivo, e con più riquadri, Mesa butta i punti col centro fuori e accorcia le linee: qui stanno dentro.
            righe += ['gl_Position.xy = clamp(gl_Position.xy, -0.9 * gl_Position.w, 0.9 * gl_Position.w);'] * (s.esce != 'triangle_strip')
            righe += [f'precise float t{k} = gl_Position.x * {r.uniform(-0.5, 0.5):.3f} + gl_Position.w; gl_ClipDistance[{k}] = t{k};' for k in range(s.taglia)]
            righe += ['gl_Layer = int(trita(7u) % STRATI);'] * s.strati + ['gl_ViewportIndex = vista;'] * (s.viste > 1)
        # Dare più vertici di quanti si è detto non ha un significato.
        return f'void E{f}(uint j, uint k, vec4 d) {{ if (messi >= QUANTI) return; messi++; {" ".join(righe)} {f"EmitStreamVertex({f})" if s.file > 1 else "EmitVertex()"}; }}'
    def condizione(s):
        r = s.r; return r.choice([f'(dati & {1 << r.randrange(5)}u) != 0u', f'gl_PrimitiveIDIn % {r.randint(2, 4)} != {r.randrange(2)}', f'gl_InvocationID < {r.randrange(3)}', f'gl_in[{r.randrange(s.n)}].gl_Position.x < {r.uniform(-0.5, 0.8):.2f}'])
    def blocco(s, fondo, ciclo):
        """Righe a caso, e quanti vertici danno al più, e quante volte una striscia finisce. In un ciclo il vertice da cui si parte può
        girare."""
        r, righe, quanti, strisce = s.r, [], 0, 0; dentro = lambda c: (lambda b: (['\t' + l for l in b[0]], *b[1:]))(s.blocco(fondo + 1, c))
        for _ in range(r.randint(1, 3 if fondo else 5)):
            che, f = r.random(), r.randrange(s.file)
            if che < 0.55 or fondo > 1:
                for _ in range(r.randint(1, 4)):
                    j = r.randrange(s.n); j = f'(i{fondo} + {j}u) % {s.n}u' if ciclo and r.random() < 0.5 else f'{j}u'; quanti += 1
                    righe.append(f'E{f}({j}, {r.randrange(9)}u, vec4({r.uniform(-0.7, 0.7):.3f}, {r.uniform(-0.7, 0.7):.3f}, 0, 0));')
            elif che < 0.7: righe.append((f'EndStreamPrimitive({f});' if s.file > 1 else 'EndPrimitive();') + ' apre();' * (f == 0)); strisce += 1
            elif che < 0.75: righe.append(f'if ({s.condizione()}) return;')
            elif che < 0.88:
                (a, n, t), (b, m, u) = dentro(False), dentro(False) if r.random() < 0.4 else ([], 0, 0); righe += [f'if ({s.condizione()}) {{', *a, *(['} else {', *b] if b else []), '}']; quanti += max(n, m); strisce += max(t, u)
            else:
                giri, i = r.randint(2, 4), f'i{fondo + 1}'; a, n, t = dentro(True); righe += [f'for (uint {i} = 0u, m{i} = {r.choice([f"{giri}u", f"trita(1u) % {giri + 1}u"])}; {i} < m{i}; {i}++) {{', *a, '}']; quanti += n * giri; strisce += t * giri
        return righe, quanti, strisce

def crea(r, d):
    g = np.random.default_rng(r.getrandbits(32)); forma = r.randrange(10); strati, sotto, viste, campioni = r.choice([1, 1, 2, 3, 6]), r.choice([0, 0, 1]), r.choice([1, 1, 2, 5, 16]), r.choice([1, 1, 4])
    prog = Geometria(r, FORME[forma], strati, viste)
    if prog.esce == 'line_strip': campioni = 1  # con più campioni Mesa perde la prima colonna delle linee, e ne sposta di mezzo pixel la profondità
    quanti = r.choice([6, 24, 90]); riparte = r.randint(3, 14) if forma in (2, 4, 5, 7, 9) and r.random() < 0.6 else 0; usate = [b for b in range(4) if prog.passi[b]]; ultimo = r.randrange(2)
    dati = np.zeros((quanti, 8), '<u4'); w = g.uniform(0.7, 1.5, quanti); dati[:, :4] = np.stack([g.uniform(-1, 1, quanti) * w, g.uniform(-1, 1, quanti) * w, g.uniform(0, 1, quanti) * w, w], 1).astype('<f4').view('<u4'); dati[:, 4:] = g.integers(0, 1 << 32, (quanti, 4), dtype=np.uint64); vertici = d.buffer(dati, USI)[0]
    memorie = {b: d.buffer(g.integers(0, 1 << 32, prog.passi[b] // 4 * r.choice([2000, 2000, 40, r.randint(1, 90)]) + r.randrange(4), np.uint32), USI) for b in usate}; conta, conti = d.buffer(128, USI), d.buffer(16, USI)
    # Le immagini: a più strati, con uno in più sotto e uno sopra che devono restare com'erano, e a volte coi bordi lisci.
    tutti = sotto + strati + 1; estese = (LATO, LATO, 1); immagine = lambda f, uso, n, q: d.immagine(imageType=1, format=f, extent=estese, arrayLayers=q, samples=n, usage=uso | vk.VK_IMAGE_USAGE_TRANSFER_DST_BIT | vk.VK_IMAGE_USAGE_TRANSFER_SRC_BIT)
    vista = lambda m, f, a: d.nato('ImageView', vk.VkImageViewCreateInfo(image=m, viewType=5, format=f, subresourceRange=(a, 0, 1, sotto, strati)))
    figura, fondo = immagine(CHI, 0x10, 1, tutti), immagine(FONDO, 0x20, campioni, tutti); liscia = immagine(CHI, 0x10, 4, tutti) if campioni > 1 else None; viste_ = [vista(liscia or figura, CHI, 1), vista(fondo, FONDO, 2)] + ([vista(figura, CHI, 1)] if liscia else [])
    attacca = lambda f, n: vk.VkAttachmentDescription(format=f, samples=n, loadOp=1, storeOp=0, stencilLoadOp=2, stencilStoreOp=1, initialLayout=GENERALE, finalLayout=GENERALE)
    passata = d.nato('RenderPass', vk.VkRenderPassCreateInfo(pAttachments=[attacca(CHI, campioni), attacca(FONDO, campioni)] + ([attacca(CHI, 1)] if liscia else []), pSubpasses=[vk.VkSubpassDescription(pColorAttachments=[(0, GENERALE)], pDepthStencilAttachment=[(1, GENERALE)], **(dict(pResolveAttachments=[(2, GENERALE)]) if liscia else {}))]))
    quadro = d.nato('Framebuffer', vk.VkFramebufferCreateInfo(renderPass=passata, pAttachments=viste_, width=LATO, height=LATO, layers=strati))
    strato = d.nato('DescriptorSetLayout', vk.VkDescriptorSetLayoutCreateInfo(pBindings=[vk.VkDescriptorSetLayoutBinding(binding=0, descriptorType=7, descriptorCount=1, stageFlags=G)])); disp = d.nato('PipelineLayout', vk.VkPipelineLayoutCreateInfo(pSetLayouts=[strato]))
    gruppo = vk.vkAllocateDescriptorSets(d.d, vk.VkDescriptorSetAllocateInfo(descriptorPool=d.gruppi, pSetLayouts=[strato])); vk.vkUpdateDescriptorSets(d.d, 1, vk.VkWriteDescriptorSet(dstSet=gruppo, dstBinding=0, descriptorCount=1, descriptorType=7, pBufferInfo=[dict(buffer=conta[0], range=vk.VK_WHOLE_SIZE)]), 0, None)
    def rettangolo(fuori=(0, 0, LATO, LATO)): x, y, w, h = fuori; a, b = r.randrange(w - 7), r.randrange(h - 7); return x + a, y + b, r.randint(8, w - a), r.randint(8, h - b)
    # Fuori dal riquadro i punti e le linee larghe di Mesa continuano, le nostre no, come quelle delle schede vere.
    tutta = (0, 0, LATO, LATO); riquadri = [rettangolo() if viste > 1 else tutta for _ in range(viste)]; intere = riquadri if prog.esce != 'triangle_strip' else [tutta] * viste; forbici = [rettangolo(f) if r.random() < 0.3 else f for f in intere]; gira = [r.random() < 0.3 for _ in riquadri]
    aree = [vk.VkViewport(x, y + h, w, -h, 0, 1) if g_ else vk.VkViewport(x, y, w, h, 0, 1) for (x, y, w, h), g_ in zip(riquadri, gira)]; tagli = [vk.VkRect2D((x, y), (w, h)) for x, y, w, h in forbici]; comandi = r.random() < 0.5
    stadio = lambda s, testo, nome: vk.VkPipelineShaderStageCreateInfo(stage=s, module=d.programma(testo, nome), pName=b'main')
    pipe = vk.vkCreateGraphicsPipelines(d.d, 0, 1, vk.VkGraphicsPipelineCreateInfo(pStages=[stadio(V, VERTICE, 'vert'), stadio(G, prog.testo, 'geom'), stadio(P, prog.pixel, 'frag')], layout=disp, renderPass=passata,
        pVertexInputState=vk.VkPipelineVertexInputStateCreateInfo(pVertexBindingDescriptions=[(0, 32, 0)], pVertexAttributeDescriptions=[(0, 0, vk.VK_FORMAT_R32G32B32A32_SFLOAT, 0), (1, 0, vk.VK_FORMAT_R32G32B32A32_UINT, 16)]),
        pInputAssemblyState=vk.VkPipelineInputAssemblyStateCreateInfo(topology=forma, primitiveRestartEnable=int(riparte > 0)), pViewportState=vk.VkPipelineViewportStateCreateInfo(viewportCount=viste, scissorCount=viste, **({} if comandi else dict(pViewports=aree, pScissors=tagli))),
        pRasterizationState=vk.VkPipelineRasterizationStateCreateInfo(lineWidth=1.0, pNext=vk.VkPipelineRasterizationProvokingVertexStateCreateInfoEXT(provokingVertexMode=ultimo)), pMultisampleState=vk.VkPipelineMultisampleStateCreateInfo(rasterizationSamples=campioni),
        pDepthStencilState=vk.VkPipelineDepthStencilStateCreateInfo(depthTestEnable=1, depthWriteEnable=1, depthCompareOp=1), pColorBlendState=vk.VkPipelineColorBlendStateCreateInfo(pAttachments=[vk.VkPipelineColorBlendAttachmentState(colorWriteMask=15)]),
        **(dict(pDynamicState=vk.VkPipelineDynamicStateCreateInfo(pDynamicStates=[0, 1])) if comandi else {}))); d.nati.append((vk.vkDestroyPipeline, pipe))
    ordini = []
    for _ in range(r.randint(1, 3)):
        ind = g.integers(0, quanti, 3 * quanti).astype('<u2'); primo = r.randrange(quanti // 2); indici = riparte > 0 or r.random() < 0.4
        if riparte: ind[g.random(len(ind)) < 1 / riparte] = 0xFFFF
        ordini.append((indici, r.randint(1, 2 * quanti if indici else quanti - primo), r.choice([1, 1, 3]), primo, r.randrange(3), d.buffer(ind, USI)[0]))
    # Un pezzo da pulire in mezzo ai disegni, e di ogni fila quante figure escono e quante se ne salvano.
    pulisce = (r.randrange(strati), rettangolo()) if r.random() < 0.3 else None; tipi = [vk.VK_QUERY_TYPE_TRANSFORM_FEEDBACK_STREAM_EXT] * bool(usate) + [vk.VK_QUERY_TYPE_PRIMITIVES_GENERATED_EXT]
    domande = [d.nato('QueryPool', vk.VkQueryPoolCreateInfo(queryType=t, queryCount=4)) for t in tipi]; risposte = [d.buffer(64, USI) for _ in tipi]; fuori = d.buffer(LATO * LATO * 4 * tutti, USI)
    def registra(c):
        for p in domande: vk.vkCmdResetQueryPool(c, p, 0, 4)
        for m, a in [(figura, 1), (fondo, 2)] + ([(liscia, 1)] if liscia else []): vk.vkCmdPipelineBarrier(c, 0x10000, 0x10000, 0, 0, None, 0, None, 1, vk.VkImageMemoryBarrier(srcAccessMask=0, dstAccessMask=0x1ffff, oldLayout=0, newLayout=GENERALE, image=m, subresourceRange=(a, 0, 1, 0, tutti)))
        vk.vkCmdClearColorImage(c, figura, GENERALE, vk.VkClearColorValue(uint32=[0x5A5A5A5A] * 4), 1, [vk.VkImageSubresourceRange(1, 0, 1, 0, tutti)]); d.tutto(c)
        vk.vkCmdBindPipeline(c, 0, pipe); vk.vkCmdBindDescriptorSets(c, 0, disp, 0, 1, [gruppo], 0, None); vk.vkCmdBindVertexBuffers(c, 0, 1, [vertici], [0])
        if comandi: vk.vkCmdSetViewport(c, 0, viste, aree); vk.vkCmdSetScissor(c, 0, viste, tagli)
        for b in usate: vk.vkCmdBindTransformFeedbackBuffersEXT(c, b, 1, [memorie[b][0]], [0], None)
        vk.vkCmdBeginRenderPass(c, vk.VkRenderPassBeginInfo(renderPass=passata, framebuffer=quadro, renderArea=((0, 0), (LATO, LATO)), pClearValues=[vk.VkClearValue(color=dict(uint32=[0] * 4)), vk.VkClearValue(depthStencil=(1.0, 0)), vk.VkClearValue()][:2 + bool(liscia)]), 0)
        if usate: vk.vkCmdBeginTransformFeedbackEXT(c, 0, 0, None, None)
        for f in range(prog.file): [vk.vkCmdBeginQueryIndexedEXT(c, p, f, 0, f) for p in domande]
        for k, (indici, n, ist, primo, prima, ib) in enumerate(ordini):
            vk.vkCmdBindIndexBuffer(c, ib, 0, 0); vk.vkCmdDrawIndexed(c, n, ist, 0, 0, prima) if indici else vk.vkCmdDraw(c, n, ist, primo, prima)
            if pulisce and k == 0: (quale, (x, y, w, h)) = pulisce; vk.vkCmdClearAttachments(c, 1, [vk.VkClearAttachment(1, 0, vk.VkClearValue(color=dict(uint32=[77] * 4)))], 1, [vk.VkClearRect(((x, y), (w, h)), quale, strati - quale)])
        for f in range(prog.file): [vk.vkCmdEndQueryIndexedEXT(c, p, f, f) for p in domande]
        if usate: vk.vkCmdEndTransformFeedbackEXT(c, 0, 4, [conti[0] * (b in usate) for b in range(4)], [4 * b for b in range(4)])
        vk.vkCmdEndRenderPass(c); d.tutto(c)
        for t, p, (b, _) in zip(tipi, domande, risposte): vk.vkCmdCopyQueryPoolResults(c, p, 0, prog.file, b, 0, 16, vk.VK_QUERY_RESULT_64_BIT)
        vk.vkCmdCopyImageToBuffer(c, figura, GENERALE, fuori[0], 1, [vk.VkBufferImageCopy(imageSubresource=(1, 0, 0, tutti), imageExtent=estese)])
    d.esegui(registra); parole = lambda v: v.view('<u4').copy()
    dove = f'forma {forma} strati {sotto}+{strati} viste {viste} campioni {campioni} ultimo {ultimo} riparte {riparte} passi {prog.passi} file {prog.file} disegni {[o[:5] for o in ordini]} pulisce {pulisce}'
    esiti = [(f'risposte {k} {dove}', parole(v), 0) for k, (_, v) in enumerate(risposte)] + [(f'conta {dove}', parole(conta[1]), 0), (f'conti {dove}', parole(conti[1]), 0)] + [(f'memoria {b} {dove}', parole(memorie[b][1][:len(memorie[b][1]) & ~3]), 0) for b in usate]
    # Due figure possono contendersi un pixel per un arrotondamento della profondità: qualcuno di diverso ci sta.
    return esiti + [(f'pixel {dove}', parole(fuori[1]), 25)], prog.testo + prog.pixel

if __name__ == '__main__':
    seme, quante = int(sys.argv[1]), int(sys.argv[2])
    due = vk.schede('geometryShader multiViewport shaderClipDistance largePoints shaderTessellationAndGeometryPointSize vertexPipelineStoresAndAtomics drawIndirectFirstInstance'.split(), ['VK_EXT_' + e for e in 'transform_feedback primitives_generated_query provoking_vertex'.split()],
        dict(TransformFeedbackFeaturesEXT='transformFeedback geometryStreams', PrimitivesGeneratedQueryFeaturesEXT='primitivesGeneratedQuery primitivesGeneratedQueryWithNonZeroStreams', ProvokingVertexFeaturesEXT='provokingVertexLast transformFeedbackPreservesProvokingVertex')); male, parole = [], 0
    for k in range(seme, seme + quante):
        due[0].rinasce()  # Mesa si ricorda dei riquadri della scena di prima
        (a, testo), (b, _) = [(crea(random.Random(k), d), d.pulisci())[0] for d in due]
        for (dove, x, piu), (_, y, _) in zip(a, b):
            j = np.nonzero(x != y)[0]; parole += len(x)
            if len(j) > piu:
                male.append(k); print(f'{k}: {dove}\n    {len(j)} di {len(x)}, il {j[0]}: Mesa {x[j[0]]:x} noi {y[j[0]]:x}')
                if quante == 1: print(testo, j[:20], x[j[:20]], y[j[:20]])
                break
    print(f'{quante} prove, {parole} parole; prove che non tornano: {len(male)} {male[:20]}'); sys.exit(bool(male))
