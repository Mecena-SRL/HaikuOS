#!/usr/bin/env python3
"""Vertici salvati in memoria, figure contate e disegni a condizione, a caso, sul Vulkan di Mesa e sul nostro.

  salvate.py SEME QUANTE     con una sola che non torna fa vedere i programmi e i primi numeri diversi

Prima `vkapi.sh`, che compila la libreria. Vuole glslang-tools, libvulkan-dev, mesa-vulkan-drivers, numpy."""
import random, sys, numpy as np, vulkan as vk
from immagini import MEM
V, P, C = vk.VK_SHADER_STAGE_VERTEX_BIT, vk.VK_SHADER_STAGE_FRAGMENT_BIT, vk.VK_SHADER_STAGE_COMPUTE_BIT
USI = MEM | sum(getattr(vk, f'VK_BUFFER_USAGE_{n}') for n in ('VERTEX_BUFFER_BIT', 'INDEX_BUFFER_BIT', 'INDIRECT_BUFFER_BIT', 'CONDITIONAL_RENDERING_BIT_EXT', 'TRANSFORM_FEEDBACK_BUFFER_BIT_EXT', 'TRANSFORM_FEEDBACK_COUNTER_BUFFER_BIT_EXT'))
LATO, GENERALE = 32, vk.VK_IMAGE_LAYOUT_GENERAL
# Un tipo, di che cosa sono i suoi numeri, e quanti ne ha.
TIPI = [('float', 'F', 1), ('vec2', 'F', 2), ('vec3', 'F', 3), ('vec4', 'F', 4), ('uint', 'I', 1), ('uvec3', 'I', 3), ('uvec4', 'I', 4), ('ivec2', 'I', 2), ('mat2', 'F', 4), ('mat2x3', 'F', 6), ('mat3x2', 'F', 6)]
CONTI = '''float F(uint k) { return posto[k & 3u] * (1.0 + float(k)); }
uint I(uint k) { return altri[k & 3u] * (2u * k + 1u) + k; }
'''

class Programmi:
    """Un programma dei vertici che salva ciò che dà, in memorie diverse, e uno dei pixel che dice chi lo ha colorato."""
    def __init__(s, r, forma):
        s.pieni, s.passi, dice, corpo, conta, posto, uguali = [0] * 4, [0] * 4, [], [], iter(range(1000)), 0, (0, 1)
        def riempi(nome, tipo, q, n, fila): corpo.extend(f'{nome}{f"[{e}]" if fila else ""} = {tipo}({", ".join(f"{q}({next(conta)}u)" for _ in range(n))});' for e in range(fila or 1))
        def prendi(b, n, quante=1):
            """Un posto per `n` parole nella memoria `b`, e lo stesso in quelle dopo."""
            da = max(s.pieni[b:b + quante]) + r.choice([0, 0, 0, 1, 3]); s.pieni[b:b + quante] = [da + n] * quante; return da * 4
        memorie = r.choice([1, 1, 2, 3, 4])
        for k in range(r.randint(0 if memorie == 1 else memorie, 5)):
            tipo, q, n = r.choice(TIPI); fila = r.choice([0, 0, 0, 2, 3]); salva = r.random() < 0.85 or k < memorie; b = k % memorie if k < memorie else r.randrange(memorie); righe = {'mat2': 2, 'mat2x3': 2, 'mat3x2': 3}.get(tipo, 1) * (fila or 1)
            dice.append(f'layout(location = {posto}{f", xfb_buffer = {b}, xfb_offset = {prendi(b, n * (fila or 1))}" if salva else ""}) out {tipo} v{k}{f"[{fila}]" if fila else ""};'); posto += righe; riempi(f'v{k}', tipo, q, n, fila)
        if r.random() < 0.4:  # un blocco, o una fila di blocchi: ognuno va nella memoria dopo
            quanti = r.choice([0, 0, 2]); b = r.randrange(memorie); quanti = quanti if b + quanti <= 4 else 0; uguali = b, quanti or 1; m = []; quali = [(f'm{j}', *r.choice(TIPI[:8]), r.random() < 0.7) for j in range(r.randint(1, 4))]
            for nome, tipo, q, n, salva in quali: m.append(f'\t{f"layout(xfb_offset = {prendi(b, n, quanti or 1)}) " if salva else ""}{tipo} {nome};')
            dice.append(f'layout(location = {posto}, xfb_buffer = {b}) out Blocco {{\n' + '\n'.join(m) + f'\n}} blocco{f"[{quanti}]" if quanti else ""};'); posto += len(quali) * (quanti or 1)
            for e in range(quanti or 1): [riempi(f'blocco{f"[{e}]" if quanti else ""}.{nome}', tipo, q, n, 0) for nome, tipo, q, n, _ in quali]
        # Ciò che danno a chi disegna.
        b = r.randrange(memorie); salva = lambda n: f'layout(xfb_offset = {prendi(b, n)}) ' if r.random() < 0.5 or not any(s.pieni) else ''
        s.taglia = r.choice([0, 0, 0, 2]); dice.append(f'layout(xfb_buffer = {b}) out gl_PerVertex {{ {salva(4)}vec4 gl_Position; {salva(1)}float gl_PointSize;{f" {salva(s.taglia)}float gl_ClipDistance[{s.taglia}];" if s.taglia else ""} }};')
        corpo += ['gl_Position = posto;', f'gl_PointSize = {"1.0 + float(gl_VertexIndex & 3)" if forma == 0 else "1.0"};'] + [f'precise float t{k} = posto.x * {r.uniform(-0.5, 0.5):.3f} + posto.w; gl_ClipDistance[{k}] = t{k};' for k in range(s.taglia)]
        s.passi = [(n + r.choice([0, 0, 1, 5])) * 4 if n else 0 for n in s.pieni]
        b, n = uguali; s.passi[b:b + n] = [max(s.passi[b:b + n])] * n  # una fila di blocchi ha un passo solo
        if max(s.passi) > 256: return s.__init__(r, forma)  # glslang non ne vuole di più
        s.chi = posto; dice.append(f'layout(location = {posto}) flat out uint chi;'); corpo.append('chi = uint(gl_VertexIndex) * 64u + uint(gl_InstanceIndex);')
        s.vertice = '#version 450\nlayout(location = 0) in vec4 posto; layout(location = 1) in uvec4 altri;\n' + '\n'.join([f'layout(xfb_buffer = {b}, xfb_stride = {p}) out;' for b, p in enumerate(s.passi) if p] + dice) + '\n' + CONTI + 'void main() {\n\t' + '\n\t'.join(corpo) + '\n}\n'
        s.pixel = f'#version 450\nlayout(location = {posto}) flat in uint chi; layout(location = 0) out uint c;\nvoid main() {{ c = chi * 16u + uint(gl_PrimitiveID) + 1u; }}\n'
CALCOLO = '#version 450\nlayout(local_size_x = 4) in; layout(set = 0, binding = 0) buffer B { uint n[]; }; layout(push_constant) uniform K { uint quanto; };\nvoid main() { atomicAdd(n[gl_GlobalInvocationID.x & 15u], quanto); }\n'

def salva(r, d):
    g = np.random.default_rng(r.getrandbits(32)); forma = r.choice([0, 1, 2, 3, 3, 4, 4, 5]); prog = Programmi(r, forma); lati = [1, 2, 2, 3, 3, 3][forma]; quanti = r.choice([6, 24, 200])
    riparte = r.randint(2, 12) if forma in (2, 4, 5) and r.random() < 0.7 else 0; niente = r.random() < 0.6; esiti = []; usate = [b for b in range(4) if prog.passi[b]]
    dati = np.zeros((quanti, 8), '<u4'); w = g.uniform(0.5, 2, quanti); dati[:, :4] = np.stack([g.uniform(-1.1, 1.1, quanti) * w, g.uniform(-1.1, 1.1, quanti) * w, g.uniform(0, 1, quanti) * w, w], 1).astype('<f4').view('<u4'); dati[:, 4:] = g.integers(0, 1 << 32, (quanti, 4), dtype=np.uint64); vertici = d.buffer(dati, USI)[0]
    # Le memorie: di solito abbastanza grandi, a volte no. Il doppio: nella seconda metà ci si salva da capo.
    memorie = {}
    for b in usate:
        lunga = max(4, (prog.passi[b] * r.choice([quanti * 6, quanti * 6, quanti, r.randint(1, quanti)]) + r.choice([0, 0, 4, 12])) & ~3); da = r.randrange(8) * 4; tutto = r.random() < 0.3
        memorie[b] = [(d.buffer(g.integers(0, 1 << 32, (da + lunga) // 4 + (0 if tutto else r.randrange(4)), np.uint32), USI), da, None if tutto else lunga) for _ in range(2)]
    conti = d.buffer(g.integers(8, 40, 16, np.uint32) * 4, USI); se = d.buffer(np.array([0, 1, 0, 1 << 31, 7, 0, 0, 0], '<u4'), USI); somme = d.buffer(64, USI)
    figura = d.immagine(imageType=1, format=vk.VK_FORMAT_R32_UINT, extent=(LATO, LATO, 1), usage=vk.VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | vk.VK_IMAGE_USAGE_TRANSFER_SRC_BIT); vista = d.nato('ImageView', vk.VkImageViewCreateInfo(image=figura, viewType=1, format=vk.VK_FORMAT_R32_UINT, subresourceRange=(1, 0, 1, 0, 1)))
    passata = d.nato('RenderPass', vk.VkRenderPassCreateInfo(pAttachments=[vk.VkAttachmentDescription(format=vk.VK_FORMAT_R32_UINT, samples=1, loadOp=0, storeOp=0, initialLayout=GENERALE, finalLayout=GENERALE)], pSubpasses=[vk.VkSubpassDescription(pColorAttachments=[(0, GENERALE)])]))
    quadro = d.nato('Framebuffer', vk.VkFramebufferCreateInfo(renderPass=passata, pAttachments=[vista], width=LATO, height=LATO, layers=1))
    strato = d.nato('DescriptorSetLayout', vk.VkDescriptorSetLayoutCreateInfo(pBindings=[vk.VkDescriptorSetLayoutBinding(binding=0, descriptorType=7, descriptorCount=1, stageFlags=C)])); disp = d.nato('PipelineLayout', vk.VkPipelineLayoutCreateInfo(pSetLayouts=[strato], pPushConstantRanges=[(C, 0, 4)]))
    gruppo = vk.vkAllocateDescriptorSets(d.d, vk.VkDescriptorSetAllocateInfo(descriptorPool=d.gruppi, pSetLayouts=[strato])); vk.vkUpdateDescriptorSets(d.d, 1, vk.VkWriteDescriptorSet(dstSet=gruppo, dstBinding=0, descriptorCount=1, descriptorType=7, pBufferInfo=[dict(buffer=somme[0], range=vk.VK_WHOLE_SIZE)]), 0, None)
    stadio = lambda s, testo, nome: vk.VkPipelineShaderStageCreateInfo(stage=s, module=d.programma(testo, nome), pName=b'main')
    calcolo = vk.vkCreateComputePipelines(d.d, 0, 1, vk.VkComputePipelineCreateInfo(stage=stadio(C, CALCOLO, 'comp'), layout=disp)); d.nati.append((vk.vkDestroyPipeline, calcolo))
    ultimo = r.randrange(2)
    pipe = vk.vkCreateGraphicsPipelines(d.d, 0, 1, vk.VkGraphicsPipelineCreateInfo(pStages=[stadio(V, prog.vertice, 'vert'), stadio(P, prog.pixel, 'frag')], layout=disp, renderPass=passata,
        pVertexInputState=vk.VkPipelineVertexInputStateCreateInfo(pVertexBindingDescriptions=[(0, 32, 0)], pVertexAttributeDescriptions=[(0, 0, vk.VK_FORMAT_R32G32B32A32_SFLOAT, 0), (1, 0, vk.VK_FORMAT_R32G32B32A32_UINT, 16)]),
        pInputAssemblyState=vk.VkPipelineInputAssemblyStateCreateInfo(topology=forma, primitiveRestartEnable=int(riparte > 0)), pViewportState=vk.VkPipelineViewportStateCreateInfo(pViewports=[vk.VkViewport(0, 0, LATO, LATO, 0, 1)], pScissors=[vk.VkRect2D((0, 0), (LATO, LATO))]),
        pRasterizationState=vk.VkPipelineRasterizationStateCreateInfo(rasterizerDiscardEnable=int(niente), lineWidth=1.0, pNext=vk.VkPipelineRasterizationProvokingVertexStateCreateInfoEXT(provokingVertexMode=ultimo)),
        pMultisampleState=vk.VkPipelineMultisampleStateCreateInfo(rasterizationSamples=1), pColorBlendState=vk.VkPipelineColorBlendStateCreateInfo(pAttachments=[vk.VkPipelineColorBlendAttachmentState(colorWriteMask=15)]))); d.nati.append((vk.vkDestroyPipeline, pipe))
    # I comandi: disegni a gruppi; fra un gruppo e l'altro si smette di salvare, e poi si riprende da dove si era, da un conto detto dall'app, o da capo.
    condizione = lambda: r.choice([None, None, (r.randrange(8), r.randrange(2))]); passate = []; domande = [d.nato('QueryPool', vk.VkQueryPoolCreateInfo(queryType=t, queryCount=12)) for t in (vk.VK_QUERY_TYPE_TRANSFORM_FEEDBACK_STREAM_EXT, vk.VK_QUERY_TYPE_PRIMITIVES_GENERATED_EXT)]; chieste = [0, 0]
    for meta in range(r.choice([1, 1, 2])):
        gruppi = []
        for _ in range(r.randint(1, 3)):
            ordini = []
            for _ in range(r.randint(1, 3)):
                che = r.choice(['draw', 'indici', 'lontano', 'lontani'] + ['contati'] * 2 * meta); primo = r.randrange(max(1, quanti // 2)); q = min(r.randint(1, quanti), quanti - primo); ist, prima = r.choice([(1, 0), (1, 3), (3, 0), (2, 2), (0, 0)]); larghi = r.choice([2, 4, 1]); ind = g.integers(0, quanti, 3 * quanti + 9).astype(f'<u{larghi}')
                if riparte: ind[g.random(len(ind)) < 1 / riparte] = np.iinfo(ind.dtype).max
                if 'ind' in che or che == 'lontani': q = r.randint(1, 3 * quanti)
                chi = r.choice(usate); testa = np.array([max(1, prog.passi[chi]) * 0 + v for v in ([q, ist, primo, 0, prima] if che == 'lontani' else [q, ist, primo, prima, 0])] + [max(0, q - 3), ist, primo, *((0, prima) if che == 'lontani' else (prima, 0))], '<u4')
                ordini.append((che, primo, q, ist, prima, larghi, d.buffer(ind, USI)[0], d.buffer(testa, USI)[0], r.randint(1, 2), chi, r.randrange(3) * 4, condizione(), [r.random() < 0.5 for _ in domande]))
            gruppi.append((r.choice(['da capo', 'riprende', 'riprende']), r.random() < 0.9, ordini))
        passate.append((meta, gruppi, condizione(), r.randrange(1, 99)))
    risposte = [d.buffer(12 * 24, USI), d.buffer(12 * 16, USI)]
    def con(c, se_, f):
        if se_: vk.vkCmdBeginConditionalRenderingEXT(c, vk.VkConditionalRenderingBeginInfoEXT(buffer=se[0], offset=4 * se_[0], flags=se_[1]))
        f()
        if se_: vk.vkCmdEndConditionalRenderingEXT(c)
    def con_domande(c, quali, f):
        mie = []
        for t, vuole in enumerate(quali):
            if vuole and chieste[t] < 12: mie.append((t, chieste[t])); chieste[t] += 1; vk.vkCmdBeginQueryIndexedEXT(c, domande[t], mie[-1][1], 0, 0) if mie[-1][1] % 2 else vk.vkCmdBeginQuery(c, domande[t], mie[-1][1], 0)
        f()
        for t, k in reversed(mie): vk.vkCmdEndQueryIndexedEXT(c, domande[t], k, 0) if k % 2 else vk.vkCmdEndQuery(c, domande[t], k)
    def disegna(c, o):
        che, primo, q, ist, prima, larghi, ib, tb, n, chi, meno, se_, _ = o
        if che in ('indici', 'lontani'): vk.vkCmdBindIndexBuffer(c, ib, 0, {1: vk.VK_INDEX_TYPE_UINT8_EXT, 2: 0, 4: 1}[larghi])
        if che == 'draw': con(c, se_, lambda: vk.vkCmdDraw(c, q, ist, primo, prima))
        elif che == 'indici': con(c, se_, lambda: vk.vkCmdDrawIndexed(c, q, ist, primo, 0, prima))
        elif che == 'lontano': con(c, se_, lambda: vk.vkCmdDrawIndirect(c, tb, 0, n, 20))
        elif che == 'lontani': con(c, se_, lambda: vk.vkCmdDrawIndexedIndirect(c, tb, 0, n, 20))
        else: con(c, se_, lambda: vk.vkCmdDrawIndirectByteCountEXT(c, ist, prima, conti[0], 16 * (meno > 0) + 4 * chi, meno, 6 * prog.passi[chi]))
    def registra(c):
        vk.vkCmdBindPipeline(c, 1, calcolo); vk.vkCmdBindDescriptorSets(c, 1, disp, 0, 1, [gruppo], 0, None)
        for p in domande: vk.vkCmdResetQueryPool(c, p, 0, 12)
        vk.vkCmdPipelineBarrier(c, 0x10000, 0x10000, 0, 0, None, 0, None, 1, vk.VkImageMemoryBarrier(srcAccessMask=0, dstAccessMask=0x1ffff, oldLayout=0, newLayout=GENERALE, image=figura, subresourceRange=(1, 0, 1, 0, 1)))
        vk.vkCmdClearColorImage(c, figura, GENERALE, vk.VkClearColorValue(uint32=[0] * 4), 1, [vk.VkImageSubresourceRange(1, 0, 1, 0, 1)]); d.tutto(c)
        for meta, gruppi, se_, quanto in passate:
            vk.vkCmdPushConstants(c, disp, C, 0, 4, vk.C.cast(vk.C.pointer(vk.C.c_uint32(quanto)), vk.C.c_void_p)); con(c, se_, lambda: vk.vkCmdDispatch(c, 3, 1, 1)); d.tutto(c)
            vk.vkCmdBindPipeline(c, 0, pipe); vk.vkCmdBindVertexBuffers(c, 0, 1, [vertici], [0])
            for b in usate: (mem, _), da, lunga = memorie[b][meta]; vk.vkCmdBindTransformFeedbackBuffersEXT(c, b, 1, [mem], [da], [lunga] if lunga else None)
            for quale, (come, salva_, ordini) in enumerate(gruppi):
                vk.vkCmdBeginRenderPass(c, vk.VkRenderPassBeginInfo(renderPass=passata, framebuffer=quadro, renderArea=((0, 0), (LATO, LATO))), 0)
                dove = [conti[0] * (b in usate) for b in range(4)], [32 * meta + 4 * b for b in range(4)]; prende = come == 'riprende' and r_prende[meta][quale]
                def tutti():
                    if salva_: vk.vkCmdBeginTransformFeedbackEXT(c, 0, 4 if prende else 0, *(dove if prende else (None, None)))
                    for o in ordini: con_domande(c, [o[-1][0] and salva_, o[-1][1]], lambda: disegna(c, o))  # Mesa conta anche se non si sta salvando
                    if salva_: vk.vkCmdEndTransformFeedbackEXT(c, 0, 4, *dove)
                tutti(); vk.vkCmdEndRenderPass(c); d.tutto(c)
        for t, p in enumerate(domande): vk.vkCmdCopyQueryPoolResults(c, p, 0, chieste[t], risposte[t][0], 0, 24 - 8 * t, vk.VK_QUERY_RESULT_64_BIT | vk.VK_QUERY_RESULT_WITH_AVAILABILITY_BIT) if chieste[t] else None
    r_prende = [[r.random() < 0.8 for _ in range(3)] for _ in range(2)]; d.esegui(registra)
    fuori = d.buffer(LATO * LATO * 4, USI); d.esegui(lambda c: vk.vkCmdCopyImageToBuffer(c, figura, GENERALE, fuori[0], 1, [vk.VkBufferImageCopy(imageSubresource=(1, 0, 0, 1), imageExtent=(LATO, LATO, 1))]))
    dove = f'forma {forma} quanti {quanti} riparte {riparte} ultimo {ultimo} niente {int(niente)} passi {prog.passi} {[(m, [(c, s_, [o[:6] + o[8:] for o in q]) for c, s_, q in gr]) for m, gr, *_ in passate]}'
    parole = lambda v: v.view('<u4').copy()
    for b in usate: esiti += [(f'memoria {b}.{k} da {da // 4} lunga {lunga} {dove}', parole(v), 0) for k, ((_, v), da, lunga) in enumerate(memorie[b])]
    return esiti + [(f'conti {dove}', parole(conti[1]), 0), (f'somme {[p[2:4] for p in passate]}', parole(somme[1]), 0)] + [(f'risposte {t} {dove}', parole(v), 0) for t, (_, v) in enumerate(risposte)] + [(f'pixel {dove}', parole(fuori[1]), 10)], prog.vertice

if __name__ == '__main__':
    seme, quante = int(sys.argv[1]), int(sys.argv[2])
    due = vk.schede(['shaderClipDistance', 'largePoints', 'drawIndirectFirstInstance', 'multiDrawIndirect'], ['VK_EXT_' + e for e in 'transform_feedback primitives_generated_query conditional_rendering provoking_vertex index_type_uint8'.split()],
        dict(TransformFeedbackFeaturesEXT='transformFeedback', PrimitivesGeneratedQueryFeaturesEXT='primitivesGeneratedQuery primitivesGeneratedQueryWithRasterizerDiscard', ConditionalRenderingFeaturesEXT='conditionalRendering', ProvokingVertexFeaturesEXT='provokingVertexLast transformFeedbackPreservesProvokingVertex', IndexTypeUint8FeaturesEXT='indexTypeUint8')); male, parole = [], 0
    for k in range(seme, seme + quante):
        (a, testo), (b, _) = [(salva(random.Random(k), d), d.pulisci())[0] for d in due]
        for (dove, x, piu), (_, y, _) in zip(a, b):
            j = np.nonzero(x != y)[0]; parole += len(x)
            if len(j) > piu:
                male.append(k); print(f'{k}: {dove}\n    {len(j)} di {len(x)}, il {j[0]}: Mesa {x[j[0]]:x} noi {y[j[0]]:x}')
                if quante == 1: print(testo, j[:20], x[j[:20]], y[j[:20]])
                break
    print(f'{quante} prove, {parole} parole; prove che non tornano: {len(male)} {male[:20]}'); sys.exit(bool(male))
