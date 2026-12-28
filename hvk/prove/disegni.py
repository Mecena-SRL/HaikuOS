#!/usr/bin/env python3
"""Disegni a caso sul Vulkan di Mesa e sul nostro: formati, vertici, numeri che passano ai pixel, profondità, mescolanze, comandi.

  disegni.py SEME QUANTI     con uno solo che non torna fa vedere i programmi e i primi pixel diversi

Prima `vkapi.sh`, che compila la libreria. Vuole glslang-tools, libvulkan-dev, mesa-vulkan-drivers, numpy."""
import itertools, os, random, sys, numpy as np, vulkan as vk
from immagini import COLORI, FONDI, Figura, GENERALE, Liscia, MEM, U, aspetti, campioni, casuali, finezza, genere, numeri, pezzo, tratto
V, P = vk.VK_SHADER_STAGE_VERTEX_BIT, vk.VK_SHADER_STAGE_FRAGMENT_BIT
DATI = MEM | vk.VK_BUFFER_USAGE_VERTEX_BUFFER_BIT | vk.VK_BUFFER_USAGE_INDEX_BUFFER_BIT | vk.VK_BUFFER_USAGE_INDIRECT_BUFFER_BIT | vk.VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT
VERTICI = [f for f, (n, c) in vk.FORMATI.items() if 'BLOCK' not in f and 'PLANE' not in f and all(k in 'RGBA' and b < 64 for k, b, _ in c) and all(x not in f for x in ('X6', 'X4', '420', '422', 'SRGB', 'E5B9', 'BOOL', 'B4G4R4A4', 'R5G5B5A1', 'B5G5R5A1', 'A1B5G5R5'))]  # gli ultimi quattro Mesa li legge male, noi secondo la regola

class Insieme:
    def __init__(s, schede):
        p = {f: [vk.vkGetPhysicalDeviceFormatProperties(d.fisica, getattr(vk, f)) for d in schede] for f in dict.fromkeys(COLORI + FONDI + VERTICI)}; b = lambda n: getattr(vk, f'VK_FORMAT_FEATURE_{n}_BIT')
        tutti = lambda n, campo='optimalTilingFeatures': [f for f, v in p.items() if all(getattr(v, campo) & b(n) for v in v)]
        s.colori, s.miscele, s.fondi, s.vertici = tutti('COLOR_ATTACHMENT'), tutti('COLOR_ATTACHMENT_BLEND'), tutti('DEPTH_STENCIL_ATTACHMENT'), [f for f in tutti('VERTEX_BUFFER', 'bufferFeatures') if f in VERTICI]
        s.tanti = {f for f in s.colori + s.fondi if all(campioni(d, f) & 4 for d in schede)}

XYZW = 'xyzw'
def tipo(q, n): return f'{q}vec{n}' if n > 1 else {'': 'float', 'u': 'uint', 'i': 'int'}[q]
def pezzi(nome, n): return [f'{nome}.{XYZW[k]}' for k in range(n)] if n > 1 else [nome]

class Programmi:
    """I due programmi di un disegno: che cosa entra, che cosa passa, che cosa esce."""
    def __init__(s, r, i, uscite, fondo, taglia, miscela, prova, forma, poligono, lisci):
        s.taglia = r.randrange(3) if r.random() < 0.15 and not poligono else 0; s.attributi = []; s.sciolti = []; v, p = [], []
        # I dati dei vertici: la posizione, e altri a caso.
        reali, interi = [], ['uint(gl_VertexIndex)', 'uint(gl_InstanceIndex)', 'uint(gl_BaseVertexARB)', 'uint(gl_BaseInstanceARB)', 'uint(gl_DrawIDARB)', 'spinta.n.x', 'ferme.n[gl_VertexIndex & 3].y', 'memoria.n[gl_VertexIndex & 15]']
        reali += ['spinta.v.x', 'spinta.v.w', 'ferme.v[gl_VertexIndex & 3].z', 'uintBitsToFloat(memoria.n[16 + (gl_InstanceIndex & 15)])']
        v.append('layout(location = 0) in vec4 posto;')
        for k in range(1, r.randint(1, 6)):
            f = r.choice(i.vertici); q = genere(f); n = r.randint(1, 4); s.attributi.append((k, f)); v.append(f'layout(location = {k}) in {tipo(q, n)} a{k};')
            campi = {'RGBA'.find(c): (b, che) for c, _, b, che in pezzo(f, 1)[1]}
            for c, t in enumerate(pezzi(f'a{k}', n)):
                b, che = campi.get(c, (1, ''))
                if q: interi.append(f'uint({t})')
                else: reali.append(f'({t} * {2.0 ** -b if che.endswith("SCALED") else 1.0})')
        # Ciò che passa. In linea retta solo se tutto sta nella vista: a chi si taglia Mesa dà numeri che non sono numeri.
        # Con la profondità niente che dipenda dall'ordine dei vertici: lo stesso triangolo fatto due volte in ordini diversi è un pareggio.
        s.dritto = not taglia and not s.taglia and r.random() < (0.6 if lisci else 0.3)
        s.passa, corpo, posto = [], [], 0; fr, fi, altrove = [], [], []
        # Coi campioni. Il programma gira una volta per ognuno, perché lo dice la linea di lavoro (`forza`) o perché lo chiede lui: allora i numeri si leggono tutti nel campione, come `gl_FragCoord`; Mesa, se non glielo si dice, li lascia nel centro.
        s.ogni = lisci and r.random() < 0.3; s.forza = s.ogni and r.random() < 0.5
        # Una linea e un punto sono due triangoli, e così ciò che Mesa taglia al bordo della vista: del pixel che attraversano ognuno copre solo i campioni suoi. E lungo una linea Mesa dà i numeri di mezzo pixel più in là.
        s.pieno = lisci and forma > 2 and not poligono and s.dritto; linee = s.linee = lisci and (forma in (1, 2) or poligono == 1)
        for k in range(r.randint(0, 5)):
            come = 'flat ' if linee else r.choice(['', ''] + ['flat '] * (not prova) + ['noperspective '] * 2 * s.dritto); q = r.choice(['', 'u', 'i']) if come == 'flat ' else ''; n = r.randint(1, 4); da = r.randint(0, 4 - n)
            quanti = r.choice([0, 0, 0, 2]); riga = f'layout(location = {posto}{f", component = {da}" if da else ""}) {come}%s {tipo(q, n)} v{k}{f"[{quanti}]" if quanti else ""};'; posto += quanti or 1
            v.append(riga % 'out'); p.append(riga % (('' if come == 'flat ' else 'sample ' if s.ogni else r.choice(['', '', '', '', 'centroid ', 'centroid '][:4 + 2 * s.pieno])) + 'in'))
            for e in range(quanti or 1):
                nome = f'v{k}[{e}]' if quanti else f'v{k}'
                val = ', '.join(f'{tipo(q, 1)}({r.choice(interi)} + {r.randrange(9)}u)' if q else f'{r.choice(reali)} * {r.uniform(-1, 1):.3f} + {r.uniform(0, 1):.3f}' for _ in range(n)); corpo.append(f'{nome} = {tipo(q, n)}({val});')
                for t in pezzi(nome, n): (fi if q else fr).append(f'uint({t})' if q else t)
                if come != 'flat ': altrove.append((nome, r.choice(pezzi('', n))))
        if s.taglia: v.append(f'out float gl_ClipDistance[{s.taglia}];'); corpo += [f'gl_ClipDistance[{k}] = posto.{r.choice("xy")} * {r.uniform(-1, 1):.3f} + {r.uniform(0, 1):.3f} * posto.w;' for k in range(s.taglia)]
        if forma == 0 or poligono == 2: corpo.append(f'gl_PointSize = min(1.0 + float(gl_VertexIndex % {r.randint(1, 7)}) * {r.uniform(0.2, 3):.3f}, 5.0);')
        # Anche i vertici possono scrivere in memoria: qui un segno, che resta uguale quante volte il programma giri.
        s.segna = r.random() < 0.1
        if s.segna: v.append(CONTA); corpo.append('atomicOr(conta.n[64 + (gl_VertexIndex & 63)], 1u << (gl_InstanceIndex & 31));')
        s.vertice = '#version 450\n#extension GL_ARB_shader_draw_parameters : enable\n' + DARE + '\n'.join(v) + '\nvoid main() {\n\tgl_Position = posto;\n\t' + '\n\t'.join(corpo) + '\n}\n'
        # I pixel.
        fr += ['gl_FragCoord.x * 0.011', 'gl_FragCoord.y * 0.013', 'spinta.v.y' if linee else 'gl_FragCoord.z', 'spinta.v.y'] + ['(gl_FrontFacing ? 0.75 : 0.25)', 'ferme.v[gl_PrimitiveID & 3].x'] * (not prova); fi += ['uint(gl_FragCoord.x)', 'uint(gl_FragCoord.y) * 3u'] + ['uint(gl_PrimitiveID)', 'memoria.n[gl_PrimitiveID & 15]'] * (not prova)
        if forma == 0 and not s.ogni: fr += ['gl_PointCoord.x', 'gl_PointCoord.y'] * 2
        if s.pieno or s.forza: fi += ['uint(gl_SampleMaskIn[0])'] * r.randrange(2)
        if s.ogni and r.random() < 0.6: fr += ['gl_SamplePosition.x', 'gl_SamplePosition.y']; fi.append('uint(gl_SampleID) * 5u')
        for nome, t in altrove if lisci and r.random() < 0.3 else []:
            fr.append(r.choice([f'interpolateAtSample({nome}, {r.choice([0, 1, 2, 3, "int(ferme.n[1].x & 3u)", "int(gl_FragCoord.x) & 3"])})', f'interpolateAtOffset({nome}, vec2({r.uniform(-0.5, 0.4375):.3f}, {r.choice(["spinta.v.y - 0.5", "0.25", "-0.5"])}))'] + [f'interpolateAtCentroid({nome})'] * (s.pieno and not s.ogni)) + t)
        s.w = r.random() < 0.2 and not s.ogni and not linee
        if s.w: fr.append('gl_FragCoord.w * 0.3')
        dolci = [t for t in fr if t[0] == 'v']
        if dolci and r.random() < 0.3: s.deriva = True; fr += [f'{r.choice(["dFdx", "dFdy", "fwidth"])}({r.choice(dolci)})' for _ in range(2)]
        else: s.deriva = False
        R = lambda fr=fr: f'{r.choice(fr)} * {r.uniform(-0.6, 1.2):.3f} + {r.choice(fr)} * {r.uniform(-0.3, 0.8):.3f}'; I = lambda: f'({r.choice(fi)} ^ {r.randrange(64)}u) + {r.choice(fi)}'
        corpo = []; s.scritti = []; s.alfa = s.maschera = False; s.butta = r.random() < 0.2; s.profondo = bool(fondo) and r.random() < 0.15; s.presto = r.random() < 0.15; s.conta = r.random() < 0.15 and not (prova and s.presto)
        if s.presto: p.append('layout(early_fragment_tests) in;')
        if s.conta: p.append(CONTA); corpo.append('atomicAdd(conta.n[gl_PrimitiveID & 63], 1u);')
        # Con la x: su un piano quasi fermo il confine sarebbe largo molti pixel, e lo decide l'ultimo bit.
        if s.butta: corpo.append(f'if ({R()} + gl_FragCoord.x * 0.0171 < {r.uniform(0, 0.6):.3f}) discard;' if r.random() < 0.5 else f'if ((({I()}) & 3u) == 0u) discard;')
        for k, f in enumerate(uscite):
            q = genere(f); n = r.choice([4, 4, 4, 4, 4 if miscela else max(3, len(pezzo(f, 1)[1]))])
            if r.random() < 0.08: continue
            s.scritti.append(k); s.alfa |= k == 0 and n == 4 and not q
            p.append(f'layout(location = {k}) out {tipo(q, n)} c{k};'); corpo.append(f'c{k} = {tipo(q, n)}(' + ', '.join(f'{tipo(q, 1)}({I()})' if q else R() for _ in range(n)) + ');')
        # Con la z, e niente di ciò che è uguale in tutto il triangolo: due triangoli pari li deciderebbe l'ultimo bit.
        if s.profondo: corpo.append(f'gl_FragDepth = clamp(gl_FragCoord.z * {r.uniform(0.4, 0.9):.3f} + {R(["gl_FragCoord.x * 0.011", "gl_FragCoord.y * 0.013", "gl_FragCoord.z"])}, 0.0, 1.0);')
        if r.random() < 0.1: s.maschera = True; corpo.append(f'gl_SampleMask[0] = int({I()});')
        s.pixel = '#version 450\n' + DARE + '\n'.join(p) + '\nvoid main() {\n\t' + '\n\t'.join(corpo) + '\n}\n'
        s.senza = not any(c.startswith('c') for c in corpo) and not s.butta and not s.profondo and not s.conta and not s.maschera and r.random() < 0.7
DARE = '''layout(set = 0, binding = 0) uniform Ferme { vec4 v[4]; uvec4 n[4]; } ferme;
layout(set = 0, binding = 1) readonly buffer Memoria { uint n[]; } memoria;
layout(push_constant) uniform Spinta { vec4 v; uvec4 n; } spinta;
'''
CONTA = 'layout(set = 0, binding = 2) buffer Conta { uint n[]; } conta;'

class Quadro:
    """Le immagini su cui si disegna, e la passata."""
    def __init__(s, r, d, i, miscela, lisci):
        s.d, s.lati = d, (r.choice([7, 30, 64, 90]), r.choice([5, 24, 64, 77])); va = lambda v: [f for f in v if not lisci or f in i.tanti]
        s.formati = [r.choice(va(i.miscele if miscela else i.colori)) for _ in range(r.choice([1, 1, 1, 2, 3, 4]))]; s.fondo = r.choice(va(i.fondi)) if r.random() < 0.8 else None
        s.figure, viste, allegati = [], [], []; s.pulisce = r.random() < 0.6
        def altro(f, lisci, prima, tanti=lisci):
            uso = U('TRANSFER_SRC', 'TRANSFER_DST', 'COLOR_ATTACHMENT' if f != s.fondo else 'DEPTH_STENCIL_ATTACHMENT')
            if lisci:
                m = Liscia(d, f, s.lati, r.choice([1, 1, 3]), uso); l = 0; k = r.randrange(m.veri); tinta = [r.randrange(8) for _ in range(4)] if genere(f) else [r.random() for _ in range(4)]
                if f == s.fondo: d.esegui(lambda c: vk.vkCmdClearDepthStencilImage(c, m.m, GENERALE, vk.VkClearDepthStencilValue(tinta[0] if 2 in aspetti(f) else 0.0, r.randrange(4)), 1, [m.tutta()]))
                else: d.esegui(lambda c: vk.vkCmdClearColorImage(c, m.m, GENERALE, vk.VkClearColorValue(**{'uint32' if genere(f) else 'float32': tinta}), 1, [m.tutta()]))
            else:
                m = Figura.__new__(Figura); m.d, m.f, m.tipo, m.strati, m.livelli = d, f, '2D', r.choice([1, 1, 3]), r.choice([1, 1, 2]) if not tanti else 1; l = r.randrange(m.livelli); k = r.randrange(m.strati); m.lati = (s.lati[0] << l, s.lati[1] << l, 1)
                m.m = d.immagine(imageType=1, format=getattr(vk, f), extent=m.lati, mipLevels=m.livelli, arrayLayers=m.strati, usage=uso)
                d.esegui(lambda c: vk.vkCmdPipelineBarrier(c, 1, 0x10000, 0, 0, None, 0, None, 1, vk.VkImageMemoryBarrier(dstAccessMask=0x1ffff, newLayout=GENERALE, image=m.m, subresourceRange=m.tutta())))
                for a in aspetti(f): m.carica(r, a)
            s.figure.append(m); viste.append(d.nato('ImageView', vk.VkImageViewCreateInfo(image=m.m, viewType=1, format=getattr(vk, f), subresourceRange=(sum(aspetti(f)), l, 1, k, 1))))
            allegati.append(vk.VkAttachmentDescription(format=getattr(vk, f), samples=4 if lisci else 1, loadOp=prima[0], storeOp=0, stencilLoadOp=prima[1], stencilStoreOp=0, initialLayout=GENERALE, finalLayout=GENERALE))
        for f in s.formati + [s.fondo] * (s.fondo is not None): altro(f, lisci, [r.choice([0, 1]) for _ in range(2)])
        n = len(s.formati); medie = []
        # Di alcune la media dei campioni finisce in un'altra.
        for f in s.formati if lisci and r.random() < 0.6 else []:
            if r.random() < 0.2: medie.append((vk.VK_ATTACHMENT_UNUSED, 0))
            else: medie.append((len(allegati), GENERALE)); altro(f, False, [0, 0])
        (x, w), (y, h) = [(0, v) if r.random() < 0.8 else tratto(r, v) for v in s.lati]; s.area = ((x, y), (w, h))
        fondo = {'pDepthStencilAttachment': vk.VkAttachmentReference(n, GENERALE)} if s.fondo else {}
        s.passata = d.nato('RenderPass', vk.VkRenderPassCreateInfo(pAttachments=allegati, pSubpasses=[vk.VkSubpassDescription(pColorAttachments=[(k, GENERALE) for k in range(n)], **fondo, **({'pResolveAttachments': medie} if medie else {}))]))
        s.quadro = d.nato('Framebuffer', vk.VkFramebufferCreateInfo(renderPass=s.passata, pAttachments=viste, width=s.lati[0], height=s.lati[1], layers=1))
        s.colori = [vk.VkClearValue(color=vk.VkClearColorValue(**({'uint32': [r.randrange(8) for _ in range(4)]} if genere(f) else {'float32': [r.random() for _ in range(4)]}))) for f in s.formati]
        s.colori.append(vk.VkClearValue(depthStencil=(r.choice([0.0, 0.5, 1.0]), r.randrange(4))))

def ripido(m, v):
    """Quanto cambia un'immagine da un pixel a quelli accanto."""
    da, fuori = 0, []
    for l in range(m.livelli):
        x, y, _ = m.misura(l); n = x * y * m.strati; p = np.nan_to_num(v[da:da + n].reshape(m.strati, y, x, 4)); da += n; r = np.zeros_like(p)
        for asse in (1, 2):
            q = np.abs(np.diff(p, axis=asse)); a, b = [(0, 1), (1, 0)]; largo = [(0, 0)] * 4
            for lati in (a, b): largo[asse] = lati; r = np.maximum(r, np.pad(q, largo))
        fuori.append(r.reshape(-1, 4))
    return np.concatenate(fuori)
def punti(r, quanti, taglia, dritto):
    """Vertici: pochi triangoli grandi, o tanti piccoli; davanti, e a volte anche dietro."""
    g = np.random.default_rng(r.getrandbits(32)); largo = r.choice([0.2, 0.7, 1.1]); c = g.uniform(-0.8, 0.8, (quanti // 3 + 1, 1, 2)); xy = (c + g.uniform(-largo, largo, (quanti // 3 + 1, 3, 2))).reshape(-1, 2)[:quanti]
    if dritto: xy *= 0.99 / (0.8 + largo)
    w = g.uniform(0.5, 3, quanti) if r.random() < 0.7 else np.ones(quanti); z = g.uniform(0.05, 0.95, quanti)
    if taglia: w = np.where(g.random(quanti) < 0.2, -w * 0.5, w); z = g.uniform(-0.3, 1.3, quanti)
    return np.stack([xy[:, 0] * w, xy[:, 1] * w, z * w, w], 1).astype('<f4')

LISCI = float(os.environ.get('LISCI', 0.4))  # quante prove hanno quattro campioni per pixel
SCOSSA = [0.0, 0.0]  # di quanto si sposta la vista: chi cambia per così poco stava in bilico su un bordo

def disegna(r, d, i):
    miscela, taglia, lisci = r.random() < 0.5, r.random() < 0.25, r.random() < LISCI; Q = Quadro(r, d, i, miscela, lisci); X, Y = Q.lati; n = len(Q.formati); (ax, ay), (aw, ah) = Q.area
    ha = aspetti(Q.fondo) if Q.fondo else []; prova, scrive, confronto = int(2 in ha and r.random() < 0.85), int(r.random() < 0.8), r.choice([1, 3, 4, 6, 7, 5, 0, 2] if r.random() < 0.15 else [1, 3, 4, 6, 7]); stampa = int(4 in ha and r.random() < 0.8)
    if r.random() < 0.25: prova = stampa = 0
    # Punti, linee, triangoli: pieni, solo coi lati, solo cogli angoli. Larghi non più della vista più piccola: di chi sta fuori Mesa guarda solo quanto è lontano. Con la profondità e lo stampo, sciolti e coi vertici in ordine: la stessa figura fatta due volte in ordini diversi è un pareggio.
    sciolti = prova or stampa; forma = r.choice([3, 3, 3, 1, 0]) if sciolti else r.choice([3, 3, 4, 5, 3, 3, 4, 5, 0, 1, 2]); poligono = r.choice([0, 0, 0, 0, 1, 2]) if forma > 2 else 0; larga = r.choice([1.0, r.uniform(1, 5)]); lati = [1, 2, 2, 3, 3, 3][forma]
    # Coi campioni Mesa dà a una linea la profondità di mezzo pixel più in là.
    if lisci and (forma in (1, 2) or poligono == 1): prova = 0
    # Una striscia riparte da capo dopo un indice con tutti i bit accesi.
    riparte = r.randint(2, 12) if forma in (2, 4, 5) and r.random() < 0.7 else 0
    # Di un triangolo tagliato Mesa disegna anche i lati nuovi, e la regola non dice se si deve.
    taglia = taglia and not poligono
    prog = Programmi(r, i, Q.formati, 2 in ha, taglia, miscela, prova or stampa, forma, poligono, lisci)
    # Lo stampo delle due facce, e quanto si sposta la profondità.
    def stampo(): return vk.VkStencilOpState(*[r.choice([0, 0, r.randrange(8)]) for _ in range(3)], r.choice([7, r.randrange(8)]), r.choice([255, 3, 3, 1]), r.choice([255, 255, 15, 0]), r.randrange(4))
    # Di un triangolo tagliato Mesa sposta ogni pezzo a passi suoi.
    def spingi(): return r.choice([r.uniform(-64, 64), r.uniform(-4e4, 4e4)]) * (not taglia or 'D16' in str(Q.fondo)), r.choice([0.0, 0.0, 0.01, -0.01]), r.choice([0.0, r.uniform(-2, 2)])
    stampi, spinge, sposta, ferma = [stampo(), stampo()], int(r.random() < 0.3), spingi(), int(r.random() < 0.25)
    # Mesa disegna dalla parte sbagliata una linea che si ferma ai limiti e arriva alle spalle di chi guarda, e non sa spingere il contorno di un triangolo senza area.
    ferma, spinge = int(ferma and not (taglia and forma in (1, 2))), int(spinge and not poligono)
    if poligono: stampi[1] = stampi[0]  # di un contorno guarda sempre lo stampo della faccia davanti
    # Sotto tanti vetri gli arrotondamenti si sommano.
    quanti = r.choice([3, 3, 9] + [60, 300] * (not miscela)) if not prova else r.choice([9, 12, 60]); g = np.random.default_rng(r.getrandbits(32))
    # I vertici, in una o due file, uno per vertice o per istanza.
    # Una linea da tagliare, e tutta fuori dalla vista di lato, Mesa la butta anche se è così larga da arrivarci.
    pos = punti(r, quanti, taglia, prog.dritto or taglia and forma in (1, 2)); passo = r.choice([16, 20, 32]); file = [(passo, 0, pos, 16)]; attributi = [vk.VkVertexInputAttributeDescription(0, 0, vk.VK_FORMAT_R32G32B32A32_SFLOAT, 0)]
    dati = np.zeros((quanti, passo), np.uint8); dati[:, :16] = pos.view(np.uint8).reshape(quanti, 16); file = [(0, dati)]
    if prog.attributi:
        parti = [(k, f, pezzo(f, 1)[0]) for k, f in prog.attributi]; istanza = r.random() < 0.3; da = 0; dove = []
        for k, f, b in parti: pari = 4; da = (da + pari - 1) // pari * pari; dove.append(da); da += b
        passo = da + 3 & ~3; passo += r.choice([0, 0, 4, 12]); altri = np.zeros((quanti + 8, passo), np.uint8)
        for (k, f, b), a in zip(parti, dove): altri[:, a:a + b] = casuali(r, f, 1, quanti + 8); attributi.append(vk.VkVertexInputAttributeDescription(k, 1, getattr(vk, f), a))
        file.append((int(istanza), altri))
    fila = r.randrange(3); legati = [d.buffer(np.concatenate([np.zeros(16 * k, np.uint8), v.reshape(-1)]), DATI)[0] for k, (_, v) in enumerate(file)]
    # Le costanti.
    ferme = np.zeros(32, '<u4'); ferme[:16] = g.uniform(0, 1, 16).astype('<f4').view('<u4'); ferme[16:] = g.integers(0, 1000, 16); mem = np.zeros(64, '<u4'); mem[:16] = g.integers(0, 255, 16); mem[16:] = g.uniform(0, 1, 48).astype('<f4').view('<u4')
    spinta = np.zeros(8, '<u4'); spinta[:4] = g.uniform(0, 1, 4).astype('<f4').view('<u4'); spinta[4:] = g.integers(0, 99, 4)
    b = [d.buffer(v, DATI) for v in (ferme, mem)] + [d.buffer(512, DATI)]
    tipi = [vk.VkDescriptorSetLayoutBinding(binding=k, descriptorType=t, descriptorCount=1, stageFlags=V | P) for k, t in enumerate((6, 7, 7))]
    s = d.nato('DescriptorSetLayout', vk.VkDescriptorSetLayoutCreateInfo(pBindings=tipi)); disp = d.nato('PipelineLayout', vk.VkPipelineLayoutCreateInfo(pSetLayouts=[s], pPushConstantRanges=[(V | P, 0, 32)]))
    gruppo = vk.vkAllocateDescriptorSets(d.d, vk.VkDescriptorSetAllocateInfo(descriptorPool=d.gruppi, pSetLayouts=[s]))
    for k, t in enumerate((6, 7, 7)): vk.vkUpdateDescriptorSets(d.d, 1, vk.VkWriteDescriptorSet(dstSet=gruppo, dstBinding=k, descriptorCount=1, descriptorType=t, pBufferInfo=[dict(buffer=b[k][0], range=vk.VK_WHOLE_SIZE)]), 0, None)
    # Lo stato fisso.
    def vista():
        x, y, w, h = r.choice([(0, 0, X, Y), (0, Y, X, -Y), (r.uniform(-9, min(9, X - 2)), r.uniform(-9, min(9, Y - 2)), r.uniform(11, 2 * X + 11), r.uniform(11, 2 * Y + 11))])  # mai tutta fuori dall'immagine: Mesa ci colora un pixel
        if lisci: x, y, w, h = map(round, (x, y, w, h))  # di un pixel attraversato dal bordo della vista Mesa disegna solo i campioni che stanno dentro; noi, come le schede, o tutto o niente
        return vk.VkViewport(x + SCOSSA[0], y + SCOSSA[1], w, h, *r.choice([(0, 1), (1, 0), (0.2, 0.7)]))
    def forbici(): x, y = r.randrange(aw), r.randrange(ah); return r.choice([vk.VkRect2D((ax, ay), (aw, ah)), vk.VkRect2D((ax + x, ay + y), (r.randint(0, aw - x), r.randint(0, ah - y)))])
    v, f, fisso = vista(), forbici(), [r.random() for _ in range(4)]; mobili = [m for m in range(9) if r.random() < 0.3]
    pesi = list(range(15)); mescola = [vk.VkPipelineColorBlendAttachmentState(int(miscela and r.random() < 0.8), r.choice(pesi), r.choice(pesi[:14]), r.randrange(5), r.choice(pesi), r.choice(pesi[:14]), r.randrange(5), r.choice([15, 15, 15, r.randrange(16)]) if k in prog.scritti and not prog.senza else 0) for k in range(n)]
    for q, m in zip(Q.formati, mescola):  # un'immagine con la sola alfa Mesa la mescola come se fosse un colore
        if q == 'VK_FORMAT_A8_UNORM_KHR': m.srcColorBlendFactor, m.dstColorBlendFactor, m.colorBlendOp = m.srcAlphaBlendFactor, m.dstAlphaBlendFactor, m.alphaBlendOp
    giro, davanti = r.choice([0, 0, 1, 2]), r.randrange(2)
    # Quali campioni si disegnano, se quanti lo dice l'alfa, e se il programma gira per ognuno.
    # Se il programma gira per ognuno, Mesa tiene un campione solo se l'alfa di tutti gli altri lo vuole.
    alfa = int(prog.alfa and not prog.senza and not prog.ogni and r.random() < 0.2); campi = dict(rasterizationSamples=4 if lisci else 1, alphaToCoverageEnable=alfa)
    # Con un campione escluso Mesa non crede mai di coprire tutto il pixel, e non legge più nel centro.
    if lisci and 'entroid' not in prog.pixel and r.random() < 0.2: campi['pSampleMask'] = [r.randrange(16)]
    if prog.forza or lisci and r.random() < 0.2: campi.update(sampleShadingEnable=1, minSampleShading=r.choice([0.5, 1.0] if prog.forza else [0.0, 0.25]))
    # A volte si vogliono solo i vertici: allora lo stato dei pixel non si guarda, e può mancare.
    soli = int(r.random() < (0.5 if prog.segna else 0.02)); manca = lambda s: None if soli and r.random() < 0.5 else s
    stadi = [vk.VkPipelineShaderStageCreateInfo(stage=V, module=d.programma(prog.vertice, 'vert'), pName=b'main')] + ([] if prog.senza else [vk.VkPipelineShaderStageCreateInfo(stage=P, module=d.programma(prog.pixel, 'frag'), pName=b'main')])
    pipe = vk.vkCreateGraphicsPipelines(d.d, 0, 1, vk.VkGraphicsPipelineCreateInfo(pStages=stadi, layout=disp, renderPass=Q.passata,
        pVertexInputState=vk.VkPipelineVertexInputStateCreateInfo(pVertexBindingDescriptions=[(k, x.shape[1], q) for k, (q, x) in enumerate(file)], pVertexAttributeDescriptions=attributi),
        pInputAssemblyState=vk.VkPipelineInputAssemblyStateCreateInfo(topology=forma, primitiveRestartEnable=int(riparte > 0)), pViewportState=manca(vk.VkPipelineViewportStateCreateInfo(viewportCount=1, scissorCount=1, pViewports=[v], pScissors=[f])),
        pRasterizationState=vk.VkPipelineRasterizationStateCreateInfo(rasterizerDiscardEnable=soli, polygonMode=poligono, cullMode=giro, frontFace=davanti, lineWidth=larga, depthClampEnable=ferma, depthBiasEnable=spinge, depthBiasConstantFactor=sposta[0], depthBiasClamp=sposta[1], depthBiasSlopeFactor=sposta[2]), pMultisampleState=manca(vk.VkPipelineMultisampleStateCreateInfo(**campi)),
        pDepthStencilState=vk.VkPipelineDepthStencilStateCreateInfo(depthTestEnable=prova, depthWriteEnable=scrive, depthCompareOp=confronto, stencilTestEnable=stampa, front=stampi[0], back=stampi[1]), pColorBlendState=vk.VkPipelineColorBlendStateCreateInfo(pAttachments=mescola, blendConstants=fisso),
        **({'pDynamicState': vk.VkPipelineDynamicStateCreateInfo(pDynamicStates=mobili)} if mobili else {}))); d.nati.append((vk.vkDestroyPipeline, pipe))
    # Righe e colonne che non si guardano: Mesa disegna anche i campioni del mezzo pixel a sinistra delle forbici, o della vista, e di quello sopra, e perde le linee che stanno tutte nell'ultima riga o colonna, o in quella dei suoi quadri da 64.
    def orlo(v, f):
        lati = [(f.offset.x, f.offset.y, f.extent.width, f.extent.height), (round(v.x), round(v.y + min(v.height, 0)), round(v.width), round(abs(v.height)))]
        return ([(x, y) for x, y, _, _ in lati] + [(x + w, y + h) for x, y, w, h in lati + [(0, 0, 64, 64)] if prog.linee]) * lisci
    orli = orlo(v, f)
    # I comandi.
    ordini, detto = [], []
    for _ in range(r.choice([1, 1, 2, 4])):
        che = r.choice(['draw', 'draw', 'indici', 'indici', 'lontano', 'lontani']); larghi = r.choice([2, 4]); primo = r.randrange(max(1, quanti // 2)); q = r.randint(3, max(3, quanti - primo)); q = min(q, quanti - primo); ist, prima = r.choice([(1, 0), (1, 3), (3, 0), (4, 2)])
        cambi = [vista() if r.random() < 0.5 else v, forbici() if r.random() < 0.5 else f, [r.random() for _ in range(4)]]; orli += orlo(*cambi[:2]); pulisci = r.random() < 0.1; spinta2 = spinta.copy(); spinta2[0] = np.float32(r.random()).view('<u4')
        nd = r.randint(1, 3); piu = r.randrange(0, 3); ind = np.concatenate([g.permutation(max(1, quanti - piu)) for _ in range(5 * quanti)])[:3 * quanti + 9].astype('<u2' if larghi == 2 else '<u4'); ind = np.sort(ind.reshape(-1, 3)[:, :lati], 1).reshape(-1) if sciolti else ind
        if riparte: ind[g.random(len(ind)) < 1 / riparte] = np.iinfo(ind.dtype).max
        ib = d.buffer(np.concatenate([np.zeros(4 if larghi == 4 else 2, np.uint8), ind.view(np.uint8)]), DATI)[0]
        if che in ('indici', 'lontani'): q = r.randint(3, lati * quanti); primo = r.randrange(3) * lati if sciolti else r.randrange(8)
        if prog.segna and forma in (1, 3): q -= q % lati; nd = nd if forma == 3 else 1  # di una figura a metà ognuno fa girare i vertici che vuole
        testa = np.zeros(4 + 6 * nd, '<u4')
        for k in range(nd): testa[4 + 6 * k:][:5] = [q, ist, primo, piu, prima] if che == 'lontani' else [max(0, q - 3 * k), ist, primo, prima, 0]
        tb = d.buffer(testa, DATI)[0]; ordini.append((che, larghi, primo, q, ist, prima, cambi, pulisci, spinta2, nd, piu, ib, tb, r.random() < 0.5)); detto.append((che, primo, q, ist, prima, nd))
    # Per ogni comando: in che domanda si contano i pixel, e lo stampo e la spinta di chi li cambia. Due comandi di fila possono stare nella stessa.
    altri = [(r.randrange(3), spingi(), [(r.choice([1, 2, 3]) if not poligono else 3, stampo()) for _ in range(3)]) for _ in ordini]; chiede = []
    for k, _, _ in altri: chiede.append(k if k < 2 and (k not in chiede or chiede[-1] == k) else None)
    domande = d.nato('QueryPool', vk.VkQueryPoolCreateInfo(queryType=vk.VK_QUERY_TYPE_OCCLUSION, queryCount=2)); risposte = d.buffer(32, MEM)
    def registra(c):
        vk.vkCmdResetQueryPool(c, domande, 0, 2)
        vk.vkCmdBeginRenderPass(c, vk.VkRenderPassBeginInfo(renderPass=Q.passata, framebuffer=Q.quadro, renderArea=Q.area, pClearValues=Q.colori[:n] + Q.colori[-1:]), 0)
        vk.vkCmdBindPipeline(c, 0, pipe); vk.vkCmdBindDescriptorSets(c, 0, disp, 0, 1, [gruppo], 0, None); vk.vkCmdBindVertexBuffers(c, 0, len(legati), legati, [16 * k for k in range(len(legati))])
        for j, (che, larghi, primo, q, ist, prima, cambi, pulisci, spinta2, nd, piu, ib, tb, attende) in enumerate(ordini):
            vk.vkCmdPushConstants(c, disp, V | P, 0, 32, vk._vesti(vk.C.c_void_p, vk.C.create_string_buffer(spinta2.tobytes(), 32)))
            if vk.VK_DYNAMIC_STATE_VIEWPORT in mobili: vk.vkCmdSetViewport(c, 0, 1, cambi[0])
            if vk.VK_DYNAMIC_STATE_SCISSOR in mobili: vk.vkCmdSetScissor(c, 0, 1, cambi[1])
            if vk.VK_DYNAMIC_STATE_BLEND_CONSTANTS in mobili: vk.vkCmdSetBlendConstants(c, cambi[2])
            _, sposta2, facce = altri[j]; mobile = lambda nome: getattr(vk, f'VK_DYNAMIC_STATE_{nome}') in mobili
            if mobile('LINE_WIDTH'): vk.vkCmdSetLineWidth(c, 1.0)
            if mobile('DEPTH_BOUNDS'): vk.vkCmdSetDepthBounds(c, 0.0, 1.0)
            if mobile('DEPTH_BIAS'): vk.vkCmdSetDepthBias(c, *sposta2)
            for k, (nome, comando, campo) in enumerate([('COMPARE_MASK', vk.vkCmdSetStencilCompareMask, 'compareMask'), ('WRITE_MASK', vk.vkCmdSetStencilWriteMask, 'writeMask'), ('REFERENCE', vk.vkCmdSetStencilReference, 'reference')]):
                # La prima volta tutte e due le facce: prima non hanno nessun valore.
                if mobile('STENCIL_' + nome): comando(c, 3 if j == 0 else facce[k][0], getattr(facce[k][1], campo))
            if pulisci: vk.vkCmdClearAttachments(c, 1, vk.VkClearAttachment(1, 0, Q.colori[0]), 1, vk.VkClearRect(((ax + aw // 3, ay), (aw - aw // 3, ah // 2 + 1)), 0, 1))
            if che in ('indici', 'lontani'): vk.vkCmdBindIndexBuffer(c, ib, 4 if larghi == 4 else 2, int(larghi == 4))
            if chiede[j] is not None and (j == 0 or chiede[j - 1] != chiede[j]): vk.vkCmdBeginQuery(c, domande, chiede[j], vk.VK_QUERY_CONTROL_PRECISE_BIT)
            if che == 'draw': vk.vkCmdDraw(c, q, ist, primo, prima)
            elif che == 'indici': vk.vkCmdDrawIndexed(c, q, ist, primo, piu, prima)
            elif che == 'lontano': vk.vkCmdDrawIndirect(c, tb, 16, nd, 24)
            else: vk.vkCmdDrawIndexedIndirect(c, tb, 16, nd, 24)
            if chiede[j] is not None and (j + 1 == len(chiede) or chiede[j + 1] != chiede[j]): vk.vkCmdEndQuery(c, domande, chiede[j])
        vk.vkCmdEndRenderPass(c); d.tutto(c); vk.vkCmdCopyQueryPoolResults(c, domande, 0, 2, risposte[0], 0, 16, vk.VK_QUERY_RESULT_64_BIT | vk.VK_QUERY_RESULT_WITH_AVAILABILITY_BIT)
    d.esegui(registra)
    dove = f'{Q.lati} {campi} area {Q.area} {[f[10:] for f in Q.formati]} fondo {Q.fondo} forma {forma} riparte {riparte} poligono {poligono} larga {larga:.2f} quanti {quanti} taglia {int(taglia)} clip {prog.taglia} prova {prova, scrive, confronto} stampa {stampa} {[(s.failOp, s.passOp, s.depthFailOp, s.compareOp, s.compareMask, s.writeMask, s.reference) for s in stampi]} spinge {spinge} {sposta} ferma {ferma} mobili {mobili} giro {giro, davanti} vista {v.x:.1f},{v.y:.1f},{v.width:.1f},{v.height:.1f} butta {int(prog.butta)} maschera {int(prog.maschera)} profondo {int(prog.profondo)} presto {int(prog.presto)} conta {int(prog.conta)} miscela {[(m.blendEnable, m.srcColorBlendFactor, m.dstColorBlendFactor, m.colorBlendOp, m.srcAlphaBlendFactor, m.dstAlphaBlendFactor, m.alphaBlendOp, m.colorWriteMask) for m in mescola]} ordini {detto}'
    esiti = []
    for m in Q.figure:
        for a in aspetti(m.f):
            fine = finezza(m.f, a); strati = sum(o[4] * o[9] for o in ordini)
            piu = fine * (4 + strati * (fine > 0.02) if miscela else 1) + (0 if genere(m.f, a) or a != 1 else 0.03 if miscela else 4e-3) + (1e-4 if a == 2 else 0); v = m.rendi(a)
            # I vertici si arrotondano a un 256° di pixel: dove un'immagine cambia in fretta si vede. E un float da 16 bit pieno può valere infinito o il numero più grande: chi ci si mescola sopra non si guarda.
            pieno = 1e9 * (np.abs(v).max(1, keepdims=True) > 6e4) * ('R16' in m.f and 'SFLOAT' in m.f)
            if lisci and not isinstance(m, Liscia): piu = piu * 2  # una media: sbagliano i campioni, e poi si arrotonda ancora
            for x, y in orli: j = np.arange(len(v)); pieno = pieno + 1e9 * ((j % X == x - 1) | (j // X % Y == y - 1))[:, None]
            esiti.append((f'{m.f[10:]} aspetto {a}: {dove}', v, piu + (0 if genere(m.f, a) else 0.05 * ripido(m, v)) + np.abs(v) * 1e-3 + pieno, lambda j, m=m: f'pixel {j % m.lati[0], j // m.lati[0]} di {m.lati}\n{prog.vertice}{prog.pixel}'))
    # Chi prova la profondità prima di colorare conta anche i pixel che poi si buttano: Mesa no.
    passati = risposte[1].view('<u8').reshape(2, 2).astype(float).copy(); passati[:, 0] *= passati[:, 1]; esiti.append((f'pixel passati {chiede}: {dove}', np.repeat(passati, 4, 0), np.repeat(np.stack([8 + passati[:, 0] * 0.02, passati[:, 1] * 0], 1), 4, 0) + (1e9 if prog.presto and (prog.butta or prog.maschera or alfa) or np.any(orli) else 0), lambda j: prog.vertice + prog.pixel))
    if prog.conta and (prog.pieno or not lisci): esiti.append((f'conta: {dove}', quante := b[2][1].view('<u4')[:64, None].astype(float).copy(), 2 + quante * 0.03 + 1e9 * bool(np.any(orli)), lambda j: prog.vertice + prog.pixel))
    if prog.segna and not riparte: segni = b[2][1].view('<u4')[64:128, None].copy().astype(float); esiti.append((f'segni: soli {soli} {dove}', segni, segni * 0, lambda j: prog.vertice))
    return esiti

if __name__ == '__main__':
    seme, quante = int(sys.argv[1]), int(sys.argv[2])
    vuole = ['independentBlend', 'multiDrawIndirect', 'drawIndirectFirstInstance', 'fullDrawIndexUint32', 'vertexPipelineStoresAndAtomics', 'fragmentStoresAndAtomics', 'shaderClipDistance', 'depthClamp', 'depthBiasClamp', 'occlusionQueryPrecise', 'fillModeNonSolid', 'wideLines', 'largePoints', 'sampleRateShading']
    schede = vk.schede(vuole, ['VK_KHR_shader_draw_parameters']); insieme = Insieme(schede); male = []; pixel = rotti = 0
    def fai(k, d): e = disegna(random.Random(k), d, insieme); d.pulisci(); return e
    # Un numero troppo grande per un float da 16 bit diventa infinito o il più grande che c'è: si può fare in tutti e due i modi.
    tieni = lambda v: np.nan_to_num(v, nan=np.nan).clip(-6e4, 6e4); diversi = lambda a, b, piu: ~((np.abs(tieni(a) - tieni(b)) <= piu) | (np.isnan(a) & np.isnan(b))).all(1)
    for k in range(seme, seme + quante):
        esiti = [fai(k, d) for d in schede]; ancora = None
        for n, ((dove, a, piu, dire), (_, b, suo, _)) in enumerate(zip(*esiti)):
            piu = np.nan_to_num(np.maximum(piu, suo)); pixel += len(a); m = diversi(a, b, piu)
            # Qualche pixel di Mesa cambia da una volta all'altra: quelli non contano. I nostri non devono.
            if m.any():
                ancora = ancora or [[fai(k, d)[n:] for _ in range(3)] for d in schede]
                m &= ~np.any([diversi(a, e[n - len(esiti[0])][1], piu * 0) for e in ancora[0]], 0); m |= np.any([diversi(b, e[n - len(esiti[0])][1], piu * 0) for e in ancora[1]], 0)
            # Gli angoli di linee e punti larghi ognuno li calcola a modo suo, e in un triangolo sottile i numeri dipendono da come si arrotondano i vertici: vale quanto cambia l'immagine spostando tutto di un 170° di pixel.
            if m.sum() > (6 if len(a) > 8 else 0):
                for SCOSSA[:] in itertools.product((-0.006, 0.006), repeat=2): piu = piu + sum(np.nan_to_num(np.abs(tieni(v) - tieni(fai(k, d)[n][1]))) for d, v in zip(schede, (a, b)))
                SCOSSA[:] = 0, 0; m &= diversi(a, b, piu)
            j = np.nonzero(m)[0]; rotti += len(j)
            # Il triangolo di Mesa sbaglia ogni tanto un pixel sul bordo; il nostro è provato coi conti esatti in h3d.
            if len(j) > (6 if len(a) > 8 else 0):
                male.append(k); print(f'{k}: {dove}\n    {len(j)} di {len(a)}, il {j[0]}: Mesa {a[j[0]]} noi {b[j[0]]}')
                if quante == 1: print(dire(j[0]))
                break
    print(f'{quante} prove, {pixel} pixel, {rotti} diversi; prove che non tornano: {len(male)} {male[:20]}'); sys.exit(bool(male))
