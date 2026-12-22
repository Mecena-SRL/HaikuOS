#!/usr/bin/env python3
"""Catalogo delle schede audio dai sorgenti di Linux, FreeBSD, OpenBSD e Haiku (docs/audio-famiglie.md).

Prende solo fatti: ID, nomi dei chip, licenze, righe. Nessun codice. Scrive:
  - haudio/src/catalog_gen.rs    nomi dei codec Intel HDA, schede PCI con la loro famiglia
  - docs/audio-famiglie.tsv      una riga per famiglia: fonti, righe, licenza, firmware, traguardo, modelli

Uso: python3 -I tools/audio-catalog.py <repo> linux=<albero> [freebsd=<albero>] [openbsd=<albero>] [haiku=<albero>]
Bastano alberi parziali: sound/, include/linux/pci_ids.h; sys/dev/sound; sys/dev, sys/arch/arm64/dev;
src/add-ons/kernel/drivers/audio."""
import collections, os, re, sys

P, S, U, W = "sound/pci/", "sound/soc/", "sound/usb/", "sound/firewire/"
F, O, OA, H = "freebsd:sys/dev/sound/", "openbsd:sys/dev/", "openbsd:sys/arch/arm64/dev/", "haiku:src/add-ons/kernel/drivers/audio/"
HC = "sound/hda/codecs/"
# Famiglia: tipo, nome, anni, fonti, firmware, traguardo, passo.
# Firmware: no | aperto | chiuso | firmato. Traguardo: pieno (uscite, ingressi, prese) | base (stereo, senza
# gli effetti della scheda) | nome (riconosciuta e basta). Passo: 0 fatto, 1 adesso (classi e macchine di
# Ivan), 2 PC comuni, 3 esterne e professionali, 4 storiche.
FAMS = collections.OrderedDict((k, v) for k, *v in [
    # Dentro il PC
    ("HdaPc", "PC", "Intel HDA, il controller", "2004-", ["sound/hda/controllers", "sound/hda/core", "sound/hda/common", F + "pci/hda", O + "pci/azalia.c", O + "pci/azalia.h", O + "pci/azalia_codec.c", H + "hda"], "no", "pieno", 0),
    ("HdaRealtek", "codec HDA", "Realtek ALC", "2004-", [HC + "realtek"], "no", "pieno", 0),
    ("HdaConexant", "codec HDA", "Conexant, Synaptics, Senary", "2005-", [HC + "conexant.c", HC + "senarytech.c"], "no", "pieno", 0),
    ("HdaCirrus", "codec HDA", "Cirrus Logic CS420x, CS421x, CS8409 (Mac fino al 2017)", "2009-", [HC + "cirrus"], "no", "pieno", 2),
    ("HdaAnalog", "codec HDA", "Analog Devices AD198x", "2005-2010", [HC + "analog.c"], "no", "pieno", 0),
    ("HdaIdt", "codec HDA", "SigmaTel e IDT", "2004-2014", [HC + "sigmatel.c"], "no", "pieno", 0),
    ("HdaVia", "codec HDA", "VIA VT17xx e VT2002", "2006-2014", [HC + "via.c"], "no", "pieno", 0),
    ("HdaCmedia", "codec HDA", "C-Media CM9825 e altri", "2005-", [HC + "cmedia.c", HC + "cm9825.c"], "no", "pieno", 0),
    ("HdaCreative", "codec HDA", "Creative Sound Core3D (CA0132), CA0110", "2009-", [HC + "ca0110.c", HC + "ca0132.c", HC + "ca0132_regs.h"], "chiuso", "base", 2),
    ("HdaHdmi", "codec HDA", "HDMI e DisplayPort: Intel, AMD, NVIDIA", "2008-", [HC + "hdmi"], "no", "pieno", 2),
    ("SmartAmp", "PC", "Amplificatori dei portatili: CS35L41/56, TAS2781, AW88399", "2021-", [HC + "side-codecs", F + "i2c/cs35l54.c"], "chiuso", "base", 2),
    ("IntelDsp", "PC", "DSP Intel (SOF, AVS) con SoundWire e I2S", "2013-", [S + "intel", S + "sof/intel", S + "sof/core.c"], "firmato", "base", 2),
    ("AmdAcp", "PC", "AMD ACP: microfoni dei portatili Ryzen, I2S, SoundWire", "2016-", [S + "amd", S + "sof/amd"], "firmato", "base", 2),
    ("Ac97Intel", "PC", "AC97 Intel ICH, SiS, NVIDIA nForce, AMD", "1999-2006", [P + "intel8x0.c", F + "pci/ich.c", O + "pci/auich.c", H + "ac97/auich"], "no", "pieno", 0),
    ("Ac97Altri", "PC", "AC97 VIA, ATI, ALi, SiS 7018, Geode", "1999-2007", [P + "via82xx.c", P + "atiixp.c", P + "ali5451", P + "sis7019.c", P + "trident", P + "cs5535audio", P + "cs5530.c", F + "pci/via8233.c", F + "pci/via82c686.c", F + "pci/atiixp.c", F + "pci/t4dwave.c", O + "pci/auvia.c", O + "pci/auixp.c", O + "pci/autri.c", O + "pci/auacer.c", O + "pci/auglx.c", H + "ac97/auvia", H + "ac97/sis7018", H + "ac97/geode"], "no", "pieno", 4),
    ("Modem", "PC", "Modem software sullo stesso bus", "1999-2008", [P + "intel8x0m.c", P + "via82xx_modem.c", P + "atiixp_modem.c", HC + "si3054.c"], "chiuso", "nome", 4),
    ("Speaker", "PC", "Altoparlantino interno", "1981-", ["sound/drivers/pcsp"], "no", "base", 4),
    # Schede PCI
    ("Es137x", "scheda PCI", "Ensoniq e Creative AudioPCI (ES1370, ES1371)", "1997-2002", [P + "ens1370.c", F + "pci/es137x.c", O + "pci/eap.c", H + "ac97/es1370"], "no", "pieno", 2),
    ("Emu10k", "scheda PCI", "Sound Blaster Live! e Audigy, E-MU", "1998-2010", [P + "emu10k1", F + "pci/emu10kx.c", F + "pci/emu10kx-pcm.c", F + "pci/emu10kx-midi.c", F + "pci/emu10kx.h", F + "pci/emuxkireg.h", O + "pci/emuxki.c", H + "emuxki"], "no", "pieno", 3),
    ("Xfi", "scheda PCI", "Sound Blaster X-Fi", "2005-2013", [P + "ctxfi"], "no", "base", 3),
    ("Ca0106", "scheda PCI", "Sound Blaster 24 bit, Audigy SE", "2004-2010", [P + "ca0106"], "no", "pieno", 3),
    ("Oxygen", "scheda PCI", "C-Media CMI8788: Asus Xonar, HT Omega, Auzentech", "2006-2018", [P + "oxygen"], "no", "pieno", 3),
    ("Cmi8738", "scheda PCI", "C-Media CMI8738", "1998-2015", [P + "cmipci.c", F + "pci/cmi.c", O + "pci/cmpci.c", H + "cmedia"], "no", "pieno", 3),
    ("Envy24", "scheda PCI", "ICE1712 e ICE1724 (M-Audio, Terratec, Onkyo, Juli@)", "1998-2012", [P + "ice1712", F + "pci/envy24.c", F + "pci/envy24ht.c", F + "pci/spicds.c", O + "pci/envy.c", H + "ice1712"], "no", "pieno", 3),
    ("Hdsp", "scheda PCI", "RME Digi96, Hammerfall, HDSP, HDSPe", "1998-", [P + "rme32.c", P + "rme96.c", P + "rme9652", F + "pci/hdsp.c", F + "pci/hdsp-pcm.c", F + "pci/hdspe.c", F + "pci/hdspe-pcm.c", F + "pci/hdspe.h"], "chiuso", "pieno", 3),
    # Il firmware di Echo si può distribuire solo dentro progetti GPL: si legge dal disco, non entra nel repo.
    ("Echo", "scheda PCI", "Echo Gina, Layla, Mia, Indigo, 3G", "1999-2010", [P + "echoaudio", H + "echo"], "chiuso", "pieno", 3),
    ("Studio", "scheda PCI", "Da studio: Digigram, Lynx, Korg 1212, AudioScience, Marian", "1998-", [P + "vx222", P + "pcxhr", P + "mixart", P + "lola", P + "lx6464es", P + "korg1212", P + "asihpi", P + "aw2", P + "riptide", "sound/drivers/vx"], "chiuso", "base", 3),
    ("Aureal", "scheda PCI", "Aureal Vortex 1 e 2", "1997-1999", [P + "au88x0"], "no", "base", 4),
    ("Vecchie", "scheda PCI", "Yamaha, ESS, Crystal, NeoMagic, S3, Avance, Aztech, Forte e altre", "1996-2004", [P + "ymfpci", P + "es1938.c", P + "es1968.c", P + "maestro3.c", P + "cs4281.c", P + "cs46xx", P + "nm256", P + "sonicvibes.c", P + "als300.c", P + "als4000.c", P + "azt3328.c", P + "fm801.c", P + "ad1889.c", P + "bt87x.c", F + "pci/als4000.c", F + "pci/cs4281.c", F + "pci/csa.c", F + "pci/csapcm.c", F + "pci/fm801.c", F + "pci/maestro3.c", F + "pci/neomagic.c", F + "pci/solo.c", F + "pci/vibes.c", O + "pci/yds.c", O + "pci/eso.c", O + "pci/esa.c", O + "pci/maestro.c", O + "pci/neo.c", O + "pci/sv.c"], "no", "base", 4),
    ("Isa", "scheda ISA", "Sound Blaster, Gravis UltraSound, AdLib, WSS e compatibili", "1987-1999", ["sound/isa", "sound/drivers/opl3", "sound/drivers/opl4", H + "sb16"], "no", "base", 4),
    # USB
    ("Uac", "USB", "USB Audio 1, 2 e 3: cuffie, DAC, microfoni, interfacce", "1998-", [U + x for x in "card.c clock.c endpoint.c format.c helper.c implicit.c pcm.c stream.c mixer.c quirks.c quirks-table.h validate.c".split()] + [F + "usb", O + "usb/uaudio.c", H + "usb"], "no", "pieno", 1),
    ("UsbMidi", "USB", "USB MIDI 1 e 2: tastiere, controller, sintetizzatori", "1999-", [U + "midi.c", U + "midi2.c", O + "usb/umidi.c", O + "usb/umidi_quirks.c", O + "usb/umidivar.h"], "no", "pieno", 1),
    ("UsbMixer", "USB", "Mixer interni di Focusrite Scarlett, RME, Audient, Tascam, PreSonus", "2011-", [U + "mixer_scarlett.c", U + "mixer_scarlett2.c", U + "fcp.c", U + "mixer_quirks.c", U + "mixer_us16x08.c", U + "mixer_s1810c.c", U + "mixer_evo.c"], "no", "base", 3),
    ("UsbPropri", "USB", "USB con linguaggio proprio: Native Instruments, Line 6, Tascam, Edirol, M2Tech, TerraTec, Behringer", "2001-", [U + "caiaq", U + "line6", U + "usx2y", U + "misc/ua101.c", U + "hiface", U + "6fire", U + "bcd2000"], "chiuso", "base", 3),
    ("Bluetooth", "senza fili", "Cuffie e casse Bluetooth: A2DP, HFP, LE Audio", "2003-", [], "no", "base", 2),
    # FireWire
    ("FireWire", "FireWire", "Interfacce IEC 61883: BridgeCo, DICE, Oxford, MOTU, RME Fireface, Tascam, Digidesign, Echo", "2000-2014", [W + x for x in "bebob dice digi00x fireface fireworks motu oxfw tascam amdtp-am824.c amdtp-stream.c cmp.c fcp.c iso-resources.c lib.c".split()], "chiuso", "pieno", 4),
    # MIDI
    ("Mpu401", "MIDI", "Porte MIDI MPU-401 e seriali", "1984-2008", ["sound/drivers/mpu401", "sound/drivers/serial-u16550.c", "sound/drivers/serial-generic.c", "sound/drivers/mtpav.c", "sound/drivers/mts64.c", "sound/drivers/portman2x4.c", F + "midi"], "no", "pieno", 4),
    # Apple
    ("AppleSoc", "Apple", "Mac M1, M2: MCA con codec Cirrus e amplificatori TI", "2020-2023", [S + "apple", OA + "aplmca.c", OA + "aplmca.h", OA + "aplaudio.c", S + "codecs/cs42l84.c", S + "codecs/tas2770.c", S + "codecs/tas2764.c"], "no", "base", 3),
    ("AppleT2", "Apple", "Mac Intel col T2: audio attraverso il chip T2", "2018-2020", [], "no", "pieno", 1),
    ("AppleNuovi", "Apple", "Mac da M3 in poi", "2023-", [], "no", "nome", 4),
    ("ApplePpc", "Apple", "Power Mac e PowerBook", "1994-2006", ["sound/aoa", "sound/ppc", F + "macio"], "no", "base", 4),
    # Telefoni e schede ARM
    ("Qcom", "telefoni e ARM", "Qualcomm da Snapdragon 410 in poi, codec WCD e WSA", "2015-", [S + "qcom", S + "codecs/wcd9335.c", S + "codecs/wcd934x.c", S + "codecs/wcd938x.c", S + "codecs/wcd939x.c", S + "codecs/wsa881x.c", S + "codecs/wsa883x.c", S + "codecs/lpass-rx-macro.c", S + "codecs/lpass-tx-macro.c", S + "codecs/lpass-wsa-macro.c", "drivers/slimbus", "drivers/soundwire/qcom.c"], "firmato", "base", 3),
    ("QcomVecchi", "telefoni e ARM", "Qualcomm fino al 2014 (Nexus 4, 5 e 7): Q6 e codec WCD93xx", "2010-2014", [], "firmato", "base", 1),
    ("Mediatek", "telefoni e ARM", "MediaTek AFE", "2014-", [S + "mediatek", S + "sof/mediatek"] + [S + f"codecs/mt63{x}.c" for x in (51, 57, 58, 59)], "chiuso", "base", 3),
    ("Samsung", "telefoni e ARM", "Samsung Exynos e S3C", "2008-", [S + "samsung"], "no", "base", 3),
    ("Rpi", "telefoni e ARM", "Raspberry Pi: I2S, PWM, HDMI", "2012-", [S + "bcm"], "no", "pieno", 3),
    ("Rockchip", "telefoni e ARM", "Rockchip I2S, SPDIF, PDM", "2013-", [S + "rockchip", O + "fdt/rkiis.c"], "no", "pieno", 3),
    ("Allwinner", "telefoni e ARM", "Allwinner", "2012-", [S + "sunxi"], "no", "pieno", 3),
    ("Tegra", "telefoni e ARM", "NVIDIA Tegra (Nexus 7 2012, Switch, Jetson)", "2010-", [S + "tegra"], "no", "base", 3),
    ("Nxp", "telefoni e ARM", "NXP i.MX: SAI, SSI, ESAI", "2008-", [S + "fsl", S + "mxs", S + "sof/imx", O + "fdt/imxsai.c"], "no", "base", 3),
    ("Ti", "telefoni e ARM", "TI OMAP, DaVinci, Sitara", "2006-", [S + "ti"], "no", "base", 3),
    ("Meson", "telefoni e ARM", "Amlogic Meson (TV box, Odroid)", "2016-", [S + "meson"], "no", "base", 3),
    ("AltriSoc", "telefoni e ARM", "STM, Renesas, Xilinx, Atmel, Loongson, StarFive, SpacemiT, HiSilicon e altri", "2005-", [S + x for x in "stm renesas xilinx atmel loongson starfive spacemit sophgo hisilicon kirkwood pxa au1x spear sti sprd uniphier ux500 jz4740 google img dwc adi cirrus xtensa".split()], "no", "nome", 4),
    ("CodecI2c", "telefoni e ARM", "Codec e amplificatori su I2C, SPI e SoundWire (Wolfson, Realtek, TI, Maxim, Nuvoton, Everest…)", "2004-", [S + "codecs"], "no", "base", 3),
    # Macchine virtuali e altro
    ("VirtioSnd", "macchina virtuale", "virtio-sound", "2020-", ["sound/virtio", H + "virtio"], "no", "pieno", 1),
    ("Xen", "macchina virtuale", "Xen", "2018-", ["sound/xen"], "no", "base", 4),
    ("Console", "altro", "Game Boy Advance, Nintendo 64, Dreamcast", "1996-2008", ["sound/mips/snd-n64.c", "sound/sh/aica.c"], "no", "base", 3),
    ("Stazioni", "altro", "Stazioni SGI, Sun, HP", "1990-2006", ["sound/mips", "sound/sparc", "sound/parisc"], "no", "nome", 4),
])
PCI_FAM = {p[len(P):]: k for k, v in FAMS.items() for p in v[3] if p.startswith(P)}
EXTRA = [(0x1af4, 0x1059, "VirtioSnd")]
SPDX = re.compile(r"SPDX-License-Identifier:\s*\(?\s*([^*\n]+?)\s*\)?\s*(?:\*/)?\s*$", re.M)
DEF = re.compile(r"^\s*#\s*define\s+(\w+)\s+\(?\s*(0[xX][0-9a-fA-F]+)\b", re.M)


def read(p):
    return open(p, errors="replace").read()


def files(root, path):
    p = os.path.join(root, path)
    if os.path.isfile(p):
        return [p]
    return sorted(os.path.join(d, f) for d, _, fs in os.walk(p) for f in fs if f.endswith((".c", ".h", ".cpp", ".m")))


def licence(t):
    """Etichetta SPDX o testo della licenza; chi non dice niente in Linux è GPL."""
    m = SPDX.search(t[:1500])
    s = m.group(1) if m else ""
    head = t[:4000]
    free = re.search(r"MIT|BSD|ISC", s) or re.search(r"Redistribution and use in source|Permission to use, copy, modify|Permission is hereby granted, free of charge", head, re.I)
    gpl = "GPL" in s or (not m and "General Public License" in head)
    return ("GPL o BSD/MIT" if gpl else "BSD/MIT") if free else "GPL"


trees = collections.OrderedDict(a.split("=", 1) for a in sys.argv[2:])
repo, linux = sys.argv[1], trees["linux"]
glob = {m.group(1): int(m.group(2), 16) for m in DEF.finditer(read(os.path.join(linux, "include/linux/pci_ids.h")))}

# Codec Intel HDA: numero e nome. Quelli Realtek dove il nome è il numero stesso li ricava il driver.
codecs = collections.OrderedDict()
for f in files(linux, HC[:-1]):
    for i, n in re.findall(r'HDA_CODEC_ID(?:_MODEL)?\((0x[0-9a-f]+),\s*"([^"]+)"', read(f)):
        codecs.setdefault(int(i, 16), (n, os.path.relpath(f, os.path.join(linux, HC))))

# Schede PCI: tabelle di ogni driver.
pci = collections.OrderedDict()
for path, fam in list(PCI_FAM.items()) + [("", "HdaPc")]:
    for f in files(linux, P + path if path else "sound/hda/controllers/intel.c"):
        t = read(f)
        near = [g for g in files(linux, os.path.dirname(os.path.relpath(f, linux))) if g.endswith(".h")] if path.count("/") or os.path.isdir(os.path.join(linux, P + path)) else []
        loc = {m.group(1): int(m.group(2), 16) for g in near + [f] for m in DEF.finditer(read(g))}
        val = lambda s: int(s, 16) if s.startswith("0x") else loc.get(s, glob.get(s))
        for tab in re.findall(r"pci_device_id\s+\w+\[\]\s*=\s*\{(.*?)^\};", t, re.S | re.M):
            for m in re.finditer(r"PCI_VDEVICE\(\s*(\w+)\s*,\s*(\w+)\s*\)|PCI_DEVICE\(\s*(\w+)\s*,\s*(\w+)|\{\s*(\w+)\s*,\s*(\w+)\s*,\s*PCI_ANY|_DATA\((\w+), (\w+),", tab):
                g = m.groups()
                v = glob.get("PCI_VENDOR_ID_" + (g[0] or g[6])) if g[0] or g[6] else val(g[2] or g[4])
                d = glob.get(f"PCI_DEVICE_ID_{g[6]}_{g[7]}") if g[6] else val(g[1] or g[3] or g[5])
                if v and d is not None and d < 0xFFFF:
                    pci.setdefault((v, d), fam)
for v, d, f in EXTRA:
    pci[(v, d)] = f

rows, lic_all = [], collections.Counter()
for k, (kind, name, years, src, fw, goal, step) in FAMS.items():
    lic, seen, text = collections.Counter(), [], ""
    for d in src:
        tn, p = d.split(":") if ":" in d else ("linux", d)
        for f in files(trees[tn], p) if tn in trees else []:
            t = read(f)
            n = t.count("\n")
            lic[(tn, licence(t))] += n
            if tn == "linux":
                text += t
        if tn in trees and files(trees[tn], p):
            seen.append(tn)
    free = sum(n for (t, l), n in lic.items() if "BSD" in l)
    models = sum(1 for f in pci.values() if f == k)
    if kind == "codec HDA":
        pre = [s[len(HC):] for s in src]
        models = sum(1 for _, f in codecs.values() if any(f == x or f.startswith(x + "/") for x in pre))
    elif kind in ("USB", "telefoni e ARM", "Apple", "FireWire") and k != "HdaPc":
        models = len(set(re.findall(r'compatible = "([^"]+)"', text))) or len(set(re.findall(r"(?:USB_DEVICE\w*|U\w*_DEVICE\w*)\(\s*(0x\w+,\s*0x\w+)", text))) or len(re.findall(r"\.vendor_id\s*=|SND_\w+_DEV_ENTRY\(|_DEV_ENTRY\(", text))
    best = "da copiare con la citazione" if free > 0.25 * max(sum(lic.values()), 1) else "in parte" if free else "solo i fatti" if lic else "niente"
    per = collections.OrderedDict()
    for (t, l), n in lic.items():
        per.setdefault(t, collections.Counter())[l] += n
    rows.append([k, kind, name, years, ", ".join(sorted(set(seen), key=list(trees).index)), str(sum(lic.values())), "; ".join(t + " " + "+".join(f"{l} {n}" for l, n in c.most_common()) for t, c in per.items()), best, fw, goal, str(step), str(models or "-")])

with open(os.path.join(repo, "docs/audio-famiglie.tsv"), "w") as o:
    o.write("\t".join(["famiglia", "tipo", "nome", "anni", "driver aperti", "righe", "licenza (righe)", "codice", "firmware", "traguardo", "passo", "modelli"]) + "\n")
    o.writelines("\t".join(r) + "\n" for r in rows)

own = [(i, n) for i, (n, _) in sorted(codecs.items()) if not (i >> 16 == 0x10EC and n.lower() == f"alc{i & 0xFFFF:x}".replace("alc0", "alc"))]
used = [k for k in FAMS if k in set(pci.values())]
R = ["//! Generato da tools/audio-catalog.py: solo fatti (ID e nomi). Non modificare a mano.", "",
     "/// Codec Intel HDA, in ordine. I Realtek che portano nel numero il loro nome non ci sono.", "#[rustfmt::skip]", f"pub static CODECS: [(u32, &str); {len(own)}] = ["]
line = "   "


def put(s):
    global line
    if len(line) + len(s) > 150:
        R.append(line)
        line = "   "
    line += s


for i, n in own:
    put(f' (0x{i:08x}, "{n}"),')
R += [line, "];", "", "/// Famiglie di schede PCI.", "#[rustfmt::skip]", f"pub static FAMILIES: [&str; {len(used)}] = ["]
R += [f'    "{FAMS[k][1]}",' for k in used] + ["];", "", "/// Schede PCI, in ordine: produttore, modello, indice in `FAMILIES`.", "#[rustfmt::skip]", f"pub static CARDS: [(u16, u16, u8); {len(pci)}] = ["]
line = "   "
for (v, d), k in sorted(pci.items()):
    put(f" (0x{v:04x}, 0x{d:04x}, {used.index(k)}),")
R += [line, "];"]
open(os.path.join(repo, "haudio/src/catalog_gen.rs"), "w").write("\n".join(R) + "\n")
print(f"{len(FAMS)} famiglie, {len(codecs)} codec HDA ({len(own)} in tabella), {len(pci)} schede PCI, {sum(int(r[5]) for r in rows)} righe lette")
