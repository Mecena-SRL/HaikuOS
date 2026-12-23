#!/usr/bin/env python3
"""Catalogo delle GPU dai sorgenti di Linux, dei kernel derivati e di Mesa (docs/gpu-famiglie.md).

Prende solo fatti: ID PCI, nomi dei chip, stringhe del device tree, licenze, righe. Nessun codice. Scrive:
  - gpudrv/src/catalog_gen.rs   chip, ID PCI, chip NVIDIA (PMC_BOOT_0), stringhe del device tree
  - docs/gpu-famiglie.tsv       una riga per famiglia: fonti, licenza, righe, firmware, ID

Uso: python3 -I tools/gpu-catalog.py <repo> linux=<albero> mesa=<albero> [altro=<albero> ...] [pciids=<pci.ids>]
Il primo albero è il riferimento; gli altri kernel aggiungono i chip che lui non ha. Bastano alberi
parziali: drivers/gpu, drivers/video/fbdev, include/drm, include/linux/pci_ids.h; di Mesa src/panfrost/model."""
import collections, os, re, sys

# Famiglie: chiave -> (marca, nome, anni, driver, firmware, traguardo).
# Firmware: no | aperto (c'è una versione libera) | chiuso | firmato (la scheda controlla la firma) |
#           interno (già nella macchina). Traguardo: tutto | schermo | nome.
D = "drivers/gpu/drm/"
B = "drivers/video/fbdev/"
M = "src/"  # Mesa: compilatori e registri, quasi tutto MIT
FAMS = collections.OrderedDict((k, v) for k, *v in [
    ("Virtio", "QEMU", "virtio-gpu", "2015-", [D + "virtio", M + "gallium/drivers/virgl"], "no", "tutto"),
    ("Vmware", "VMware", "SVGA II e 3", "1999-", [D + "vmwgfx", M + "gallium/drivers/svga"], "no", "tutto"),
    ("Qxl", "Red Hat", "QXL", "2009-", [D + "qxl"], "no", "schermo"),
    ("Vbox", "Oracle", "VirtualBox VBoxVGA", "2007-", [D + "vboxvideo"], "no", "schermo"),
    ("Bochs", "QEMU", "Bochs e VGA standard", "2002-", [D + "tiny/bochs.c"], "no", "schermo"),
    ("Hyperv", "Microsoft", "Hyper-V", "2008-", [D + "hyperv"], "no", "schermo"),
    ("I810", "Intel", "i740, i810 e i815", "1998-2001", [B + "i810", B + "i740fb.c"], "no", "schermo"),
    ("IntelGen2", "Intel", "Gen2, i830-i865", "2002-2004", [D + "i915"], "no", "schermo"),
    ("IntelGen3", "Intel", "Gen3, GMA 900-3150", "2004-2010", [D + "i915", M + "gallium/drivers/i915"], "no", "schermo"),
    ("IntelGen4", "Intel", "Gen4, GMA X3000-X4500", "2006-2009", [D + "i915", M + "gallium/drivers/crocus", M + "intel"], "no", "tutto"),
    ("IntelGen5", "Intel", "Gen5, Ironlake", "2010", [D + "i915", M + "gallium/drivers/crocus", M + "intel"], "no", "tutto"),
    ("IntelGen6", "Intel", "Gen6, HD 2000/3000", "2011", [D + "i915", M + "gallium/drivers/crocus", M + "intel"], "no", "tutto"),
    ("IntelGen7", "Intel", "Gen7, HD 2500-5200", "2012-2014", [D + "i915", M + "gallium/drivers/crocus", M + "intel"], "no", "tutto"),
    ("IntelGen8", "Intel", "Gen8, HD 5300-6200", "2014-2016", [D + "i915", M + "gallium/drivers/iris", M + "intel"], "no", "tutto"),
    ("IntelGen9", "Intel", "Gen9, HD 500-UHD 630", "2015-2021", [D + "i915", M + "gallium/drivers/iris", M + "intel"], "no", "tutto"),
    ("IntelGen11", "Intel", "Gen11, Iris Plus", "2019-2021", [D + "i915", M + "gallium/drivers/iris", M + "intel"], "no", "tutto"),
    ("IntelXe", "Intel", "Xe LP, Iris Xe", "2020-2024", [D + "i915", D + "xe", M + "gallium/drivers/iris", M + "intel"], "no", "tutto"),
    ("IntelXeHpg", "Intel", "Xe HPG e LPG, Arc A e Core Ultra 1", "2022-2025", [D + "i915", D + "xe", M + "gallium/drivers/iris", M + "intel"], "chiuso", "tutto"),
    ("IntelXe2", "Intel", "Xe2 e Xe3, Arc B e Core Ultra 2-3", "2024-", [D + "xe", M + "gallium/drivers/iris", M + "intel"], "chiuso", "tutto"),
    ("IntelSgx", "Intel", "Atom con PowerVR SGX", "2008-2012", [D + "gma500"], "no", "schermo"),
    ("Mach64", "ATI", "Mach64 e 3D Rage", "1994-2000", [B + "aty/atyfb_base.c", B + "aty/mach64_accel.c"], "no", "schermo"),
    ("Rage128", "ATI", "Rage 128", "1998-2001", [B + "aty/aty128fb.c"], "no", "schermo"),
    ("R100", "ATI", "R100 e R200, Radeon 7000-9250", "2000-2004", [D + "radeon"], "no", "schermo"),
    ("R300", "ATI", "R300-R500, Radeon 9500-X1950", "2002-2007", [D + "radeon", M + "gallium/drivers/r300"], "no", "schermo"),
    ("R600", "AMD", "TeraScale, HD 2000-4000", "2007-2009", [D + "radeon", M + "gallium/drivers/r600"], "chiuso", "tutto"),
    ("Evergreen", "AMD", "TeraScale 2 e 3, HD 5000-6000", "2009-2012", [D + "radeon", M + "gallium/drivers/r600"], "chiuso", "tutto"),
    ("Gfx6", "AMD", "GCN 1, HD 7000", "2012-2013", [D + "amd", D + "radeon", M + "gallium/drivers/radeonsi", M + "amd"], "chiuso", "tutto"),
    ("Gfx7", "AMD", "GCN 2, R9 290", "2013-2015", [D + "amd", D + "radeon", M + "gallium/drivers/radeonsi", M + "amd"], "chiuso", "tutto"),
    ("Gfx8", "AMD", "GCN 3 e 4, RX 400-500", "2014-2018", [D + "amd", M + "gallium/drivers/radeonsi", M + "amd"], "chiuso", "tutto"),
    ("Gfx9", "AMD", "Vega e Ryzen", "2017-2021", [D + "amd", M + "gallium/drivers/radeonsi", M + "amd"], "firmato", "tutto"),
    ("Cdna", "AMD", "CDNA, Instinct MI", "2020-", [D + "amd", M + "gallium/drivers/radeonsi", M + "amd"], "firmato", "tutto"),
    ("Gfx10", "AMD", "RDNA 1, RX 5000", "2019-2020", [D + "amd", M + "gallium/drivers/radeonsi", M + "amd"], "firmato", "tutto"),
    ("Gfx103", "AMD", "RDNA 2, RX 6000 e Steam Deck", "2020-2023", [D + "amd", M + "gallium/drivers/radeonsi", M + "amd"], "firmato", "tutto"),
    ("Gfx11", "AMD", "RDNA 3, RX 7000", "2022-", [D + "amd", M + "gallium/drivers/radeonsi", M + "amd"], "firmato", "tutto"),
    ("Gfx12", "AMD", "RDNA 4, RX 9000", "2025-", [D + "amd", M + "gallium/drivers/radeonsi", M + "amd"], "firmato", "tutto"),
    ("Riva", "NVIDIA", "Riva 128 e TNT", "1997-1999", [B + "riva"], "no", "schermo"),
    ("Celsius", "NVIDIA", "GeForce 256-4", "1999-2003", [D + "nouveau"], "no", "schermo"),
    ("Rankine", "NVIDIA", "GeForce FX", "2003-2004", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "no", "schermo"),
    ("Curie", "NVIDIA", "GeForce 6 e 7", "2004-2006", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "no", "schermo"),
    ("Tesla", "NVIDIA", "Tesla, GeForce 8-300", "2006-2010", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "no", "tutto"),
    ("Fermi", "NVIDIA", "Fermi, GeForce 400-500", "2010-2012", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "aperto", "tutto"),
    ("Kepler", "NVIDIA", "Kepler, GeForce 600-700", "2012-2014", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "aperto", "tutto"),
    ("Maxwell1", "NVIDIA", "Maxwell 1, GTX 750", "2014", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "aperto", "tutto"),
    ("Maxwell", "NVIDIA", "Maxwell 2, GTX 900 e Tegra X1", "2014-2016", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "firmato", "tutto"),
    ("Pascal", "NVIDIA", "Pascal, GTX 1000", "2016-2018", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "firmato", "tutto"),
    ("Volta", "NVIDIA", "Volta", "2017", [D + "nouveau", M + "gallium/drivers/nouveau", M + "nouveau"], "firmato", "tutto"),
    ("Turing", "NVIDIA", "Turing, GTX 1600 e RTX 2000", "2018-2020", [D + "nouveau", "drivers/gpu/nova-core", M + "gallium/drivers/nouveau", M + "nouveau"], "firmato", "tutto"),
    ("Ampere", "NVIDIA", "Ampere e Ada, RTX 3000-4000", "2020-2024", [D + "nouveau", "drivers/gpu/nova-core", M + "gallium/drivers/nouveau", M + "nouveau"], "firmato", "tutto"),
    ("Blackwell", "NVIDIA", "Hopper e Blackwell, RTX 5000", "2022-", [D + "nouveau", "drivers/gpu/nova-core", M + "gallium/drivers/nouveau", M + "nouveau"], "firmato", "tutto"),
    ("TegraUlp", "NVIDIA", "GeForce ULP, Tegra 2-4", "2010-2013", [D + "tegra"], "no", "schermo"),
    ("Adreno2", "Qualcomm", "Adreno 200-225", "2008-2012", [D + "msm/adreno", M + "gallium/drivers/freedreno", M + "freedreno"], "chiuso", "tutto"),
    ("Adreno3", "Qualcomm", "Adreno 305-330", "2012-2014", [D + "msm/adreno", M + "gallium/drivers/freedreno", M + "freedreno"], "chiuso", "tutto"),
    ("Adreno4", "Qualcomm", "Adreno 405-430", "2014-2015", [D + "msm/adreno", M + "gallium/drivers/freedreno", M + "freedreno"], "chiuso", "tutto"),
    ("Adreno5", "Qualcomm", "Adreno 505-540", "2016-2018", [D + "msm/adreno", M + "gallium/drivers/freedreno", M + "freedreno"], "firmato", "tutto"),
    ("Adreno6", "Qualcomm", "Adreno 605-690", "2018-2023", [D + "msm/adreno", M + "gallium/drivers/freedreno", M + "freedreno"], "firmato", "tutto"),
    ("Adreno7", "Qualcomm", "Adreno 702-750 e X1", "2022-", [D + "msm/adreno", M + "gallium/drivers/freedreno", M + "freedreno"], "firmato", "tutto"),
    ("Adreno8", "Qualcomm", "Adreno 810-840 e X2", "2024-", [D + "msm/adreno", M + "gallium/drivers/freedreno", M + "freedreno"], "firmato", "tutto"),
    ("Utgard", "ARM", "Mali 300-470", "2008-2016", [D + "lima", M + "gallium/drivers/lima"], "no", "schermo"),
    ("Midgard", "ARM", "Mali T600-T880", "2012-2017", [D + "panfrost", M + "gallium/drivers/panfrost", M + "panfrost"], "no", "tutto"),
    ("Bifrost", "ARM", "Mali G31-G76", "2016-2020", [D + "panfrost", M + "gallium/drivers/panfrost", M + "panfrost"], "no", "tutto"),
    ("Valhall", "ARM", "Mali G57-G78", "2019-2022", [D + "panfrost", M + "gallium/drivers/panfrost", M + "panfrost"], "no", "tutto"),
    ("ValhallCsf", "ARM", "Mali G310-G925 e G1", "2021-", [D + "panthor", D + "tyr", M + "gallium/drivers/panfrost", M + "panfrost"], "chiuso", "tutto"),
    ("Rogue", "Imagination", "PowerVR Rogue, A e B", "2014-", [D + "imagination", M + "imagination"], "chiuso", "tutto"),
    ("Agx", "Apple", "AGX, M1 e M2", "2020-2023", [D + "asahi", M + "gallium/drivers/asahi", M + "asahi"], "interno", "tutto"),
    ("Agx3", "Apple", "AGX, M3 e dopo", "2023-", [], "interno", "nome"),
    ("Vc4", "Broadcom", "VideoCore IV, Raspberry Pi 0-3", "2012-2018", [D + "vc4", M + "gallium/drivers/vc4"], "no", "tutto"),
    ("V3d", "Broadcom", "VideoCore VI e VII, Raspberry Pi 4-5", "2019-", [D + "v3d", M + "gallium/drivers/v3d", M + "broadcom"], "no", "tutto"),
    ("Vivante", "VeriSilicon", "Vivante GC", "2008-", [D + "etnaviv", M + "gallium/drivers/etnaviv", M + "etnaviv"], "no", "tutto"),
    ("Arise", "Glenfly", "Arise e Zhaoxin", "2021-", [D + "arise"], "no", "schermo"),
    ("Jingjia", "Jingjia Micro", "JM7200 e JM9", "2018-", [D + "mwv207"], "chiuso", "schermo"),
    ("Loongson", "Loongson", "7A1000 e 7A2000", "2017-", [D + "loongson"], "no", "schermo"),
    ("Phytium", "Phytium", "X100 e E2000", "2020-", [D + "phytium"], "no", "schermo"),
    ("Moore", "Moore Threads", "MTT S", "2022-", [], "chiuso", "nome"),
    ("Cinesi", "Lisuan, Sietium, Innosilicon", "7G100, GenBu, Fantasy", "2021-", [], "chiuso", "nome"),
    ("Maleoon", "Huawei", "Maleoon", "2023-", [], "chiuso", "nome"),
    ("Xclipse", "Samsung", "Xclipse (RDNA)", "2022-", [], "firmato", "nome"),
    ("Sm750", "Silicon Motion", "SM750-SM770", "2011-", [D + "smidrm"], "no", "schermo"),
    ("Bmc", "ASPEED e altri", "schede dei server (BMC)", "2002-", [D + "ast", D + "mgag200", D + "hisilicon/hibmc", D + "inspur"], "no", "schermo"),
    ("Matrox", "Matrox", "Millennium-G550", "1995-2001", [B + "matrox"], "no", "schermo"),
    ("Voodoo", "3dfx", "Voodoo", "1996-2000", [B + "tdfxfb.c", B + "sstfb.c"], "no", "schermo"),
    ("S3", "S3", "Trio, ViRGE e Savage", "1994-2003", [B + "s3fb.c", B + "savage"], "no", "schermo"),
    ("Sis", "SiS", "SiS 300-660 e XGI", "1999-2005", [B + "sis"], "no", "schermo"),
    ("Via", "VIA", "UniChrome e Chrome9", "2002-2011", [B + "via", B + "vt8623fb.c"], "no", "schermo"),
    ("Trident", "Trident", "Blade e CyberBlade", "1995-2002", [B + "tridentfb.c"], "no", "schermo"),
    ("Vecchie", "varie", "altre schede PCI degli anni 90", "1992-2003",
     [B + x for x in ("cirrusfb.c", "neofb.c", "pm2fb.c", "pm3fb.c", "kyro", "cyber2000fb.c", "arkfb.c", "chipsfb.c", "asiliantfb.c", "imsttfb.c",
                      "sm712fb.c", "gxt4500.c", "geode")], "no", "schermo"),
])

# Piattaforme Intel (macro di include/drm/intel/pciids.h) -> famiglia e nome.
INTEL = [(re.compile(r), f, n) for r, f, n in [
    (r"I81[05]$", "I810", "i810"), (r"I830$|I8[46]5G$|I85X$", "IntelGen2", "i830-i865"),
    (r"I9[14]5GM?$|G33$", "IntelGen3", "i915-G33"), (r"PNV|PINEVIEW", "IntelGen3", "Pineview"), (r"I965GM?$|G45$|GM45$", "IntelGen4", "i965-GM45"),
    (r"ILK|IRONLAKE", "IntelGen5", "Ironlake"), (r"SNB", "IntelGen6", "Sandy Bridge"), (r"IVB", "IntelGen7", "Ivy Bridge"), (r"VLV", "IntelGen7", "Bay Trail"),
    (r"HSW", "IntelGen7", "Haswell"), (r"BDW", "IntelGen8", "Broadwell"), (r"CHV", "IntelGen8", "Cherry Trail"),
    (r"SKL", "IntelGen9", "Skylake"), (r"BXT", "IntelGen9", "Apollo Lake"), (r"GLK", "IntelGen9", "Gemini Lake"), (r"KBL|AML_KBL", "IntelGen9", "Kaby Lake"),
    (r"CFL|WHL|AML_CFL", "IntelGen9", "Coffee Lake"), (r"CML", "IntelGen9", "Comet Lake"), (r"CNL", "IntelGen11", "Cannon Lake"),
    (r"ICL", "IntelGen11", "Ice Lake"), (r"EHL|JSL", "IntelGen11", "Elkhart Lake"), (r"TGL", "IntelXe", "Tiger Lake"), (r"RKL", "IntelXe", "Rocket Lake"),
    (r"DG1", "IntelXe", "Iris Xe MAX"), (r"ADL", "IntelXe", "Alder Lake"), (r"RPL", "IntelXe", "Raptor Lake"), (r"DG2|ATS", "IntelXeHpg", "Arc A"),
    (r"MTL", "IntelXeHpg", "Meteor Lake"), (r"ARL", "IntelXeHpg", "Arrow Lake"), (r"PVC", "IntelXeHpg", "Ponte Vecchio"), (r"LNL", "IntelXe2", "Lunar Lake"),
    (r"BMG", "IntelXe2", "Arc B"), (r"PTL|WCL", "IntelXe2", "Panther Lake"), (r"NVL", "IntelXe2", "Nova Lake"), (r"CRI", "IntelXe2", "Crescent Island")]]

# Chip AMD -> famiglia. I nomi in codice della RDNA 2 diventano Navi 21-24.
AMD = {}
for fam, names in {
    "R100": "R100 RV100 RS100 RV200 RS200 R200 RV250 RS300 RV280",
    "R300": "R300 R350 RV350 RV380 R420 R423 RV410 RS400 RS480 RS600 RS690 RS740 RV515 R520 RV530 RV560 RV570 R580",
    "R600": "R600 RV610 RV630 RV670 RV620 RV635 RS780 RS880 RV770 RV730 RV710 RV740",
    "Evergreen": "CEDAR REDWOOD JUNIPER CYPRESS HEMLOCK PALM SUMO SUMO2 BARTS TURKS CAICOS CAYMAN ARUBA",
    "Gfx6": "TAHITI PITCAIRN VERDE OLAND HAINAN", "Gfx7": "BONAIRE KAVERI KABINI HAWAII MULLINS",
    "Gfx8": "TOPAZ TONGA FIJI CARRIZO STONEY POLARIS10 POLARIS11 POLARIS12 VEGAM", "Gfx9": "VEGA10 VEGA12 VEGA20 RAVEN RENOIR",
    "Cdna": "ARCTURUS ALDEBARAN", "Gfx10": "NAVI10 NAVI12 NAVI14 CYAN_SKILLFISH",
    "Gfx103": "SIENNA_CICHLID NAVY_FLOUNDER DIMGREY_CAVEFISH BEIGE_GOBY YELLOW_CARP"}.items():
    for x in names.split():
        AMD["CHIP_" + x] = fam
NAMES = {"SIENNA_CICHLID": "Navi 21", "NAVY_FLOUNDER": "Navi 22", "DIMGREY_CAVEFISH": "Navi 23", "BEIGE_GOBY": "Navi 24", "YELLOW_CARP": "Rembrandt",
         "CYAN_SKILLFISH": "Cyan Skillfish"}

# Generazione NVIDIA dal numero del chip (PMC_BOOT_0).
NV = [(0x04, "Riva"), (0x10, "Celsius"), (0x30, "Rankine"), (0x40, "Curie"), (0x50, "Tesla"), (0x60, "Curie"), (0x80, "Tesla"), (0xc0, "Fermi"), (0xe0, "Kepler"),
      (0x110, "Maxwell1"), (0x120, "Maxwell"), (0x130, "Pascal"), (0x140, "Volta"), (0x160, "Turing"), (0x170, "Ampere"), (0x180, "Blackwell"),
      (0x190, "Ampere"), (0x1a0, "Blackwell")]

# Driver con una tabella PCI semplice: percorso -> (famiglia, nome del chip o None = nome della famiglia).
SMALL = {f: k for k, (_, _, _, dirs, _, _) in FAMS.items() for f in dirs if not re.search(r"i915|/xe$|radeon|/amd$|nouveau|nova|adreno|riva", f)}
EXTRA = [("Riva", "Riva 128", 0x12d2, 0x0018), ("Riva", "Riva 128", 0x12d2, 0x0019), ("Virtio", "virtio-gpu", 0x1af4, 0x1050),
         ("Bochs", None, 0x1234, 0x1111), ("Jingjia", "JM7200", 0x0731, 0x7200), ("Vecchie", "Cirrus GD5446", 0x1013, 0x00b8),
         ("Hyperv", "Hyper-V", 0x1414, 0x5353)]
# Schede AMD che Linux riconosce solo leggendo la scheda: nome in codice dall'elenco pubblico pci.ids (BSD).
AMDNEW = [(re.compile(r), f) for r, f in [
    (r"Krackan|Strix|Phoenix|HawkPoint|Medusa|Navi 3", "Gfx11"), (r"Navi 4", "Gfx12"), (r"Aqua Vanjaram|Aldebaran|Arcturus", "Cdna"),
    (r"Granite Ridge|Raphael|Mendocino|VanGogh|Sephiroth|Navi 2", "Gfx103"), (r"Liverpool|Gladius", "Gfx7")]]
# Marche riconosciute dalla sola classe PCI, quando il modello non è in tabella.
VENDORS = [(0x1002, "Gfx12"), (0x10de, "Blackwell"), (0x8086, "IntelXe2"), (0x1ed5, "Moore"), (0x0731, "Jingjia"), (0x6766, "Arise"), (0x1d17, "Arise"), (0x1a03, "Bmc"),
           (0x4c54, "Cinesi"), (0x8510, "Cinesi"), (0x1ec8, "Cinesi")]

DEF = re.compile(r"^\s*#\s*define\s+(\w+)\s+\(?\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)?", re.M)
SPDX = re.compile(r"SPDX-License-Identifier:\s*\(?\s*([^*\n]+?)\s*\)?\s*(?:\*/)?\s*$", re.M)


def num(s):
    return int(s, 16) if s[:2] in ("0x", "0X") else int(s)


def read(p):
    return open(p, errors="replace").read()


def files(root, path):
    p = os.path.join(root, path)
    if os.path.isfile(p):
        return [p]
    return sorted(os.path.join(d, f) for d, _, fs in os.walk(p) for f in fs if f.endswith((".c", ".h", ".rs", ".cpp", ".py", ".xml")) and "asic_reg" not in d)


def licence(t, default):
    """MIT se il testo dà quei permessi, altrimenti l'etichetta SPDX; senza niente vale quella dell'albero."""
    m = SPDX.search(t[:1500])
    s = m.group(1).strip() if m else ("MIT" if "Permission is hereby granted, free of charge" in t[:4000] else default)
    free = re.search(r"MIT|BSD|X11|Apache|ISC", s)
    return ("GPL o " if "GPL" in s else "") + "MIT" if free else "GPL"


def small(root, path, glob):
    """(produttore, modello) dalle tabelle PCI semplici di un driver."""
    out = []
    for p in files(root, path):
        t = read(p)
        if "pci_device_id" not in t:
            continue
        near = [f for f in files(root, os.path.dirname(os.path.relpath(p, root))) if f.endswith(".h")]
        near += [f for h in re.findall(r"#include <(video/\w+\.h)>", t) for f in files(root, "include/" + h)]
        loc = {m.group(1): num(m.group(2)) for f in near + [p] for m in DEF.finditer(read(f))}
        val = lambda s: num(s) if re.match(r"0x|\d", s) else loc.get(s, glob.get(s))
        for tab in re.findall(r"pci_device_id\s+\w+\[\]\s*=\s*\{(.*?)^\};", t, re.S | re.M):
            for m in re.finditer(r"PCI_VDEVICE\(\s*(\w+)\s*,\s*(\w+)\s*\)|PCI_DEVICE(?:_SUB)?\(\s*(\w+)\s*,\s*(\w+)|\{\s*(\w+)\s*,\s*(\w+)\s*,\s*PCI_ANY|\bCHIP\((\w+),|AST_VGA_DEVICE\((\w+),|_DATA\((\w+), (\w+),", tab):
                g = m.groups()
                v = glob.get("PCI_VENDOR_ID_" + g[0]) if g[0] else 0x1013 if g[6] else 0x1a03 if g[7] else val(g[2] or g[4] or g[8])
                d = val(g[1] or g[3] or g[5] or g[6] or g[7] or g[9])
                if v and d is not None and d < 0x10000:
                    out.append((v, d))
    return out


def scan(root, mesa):
    ids, nv, of = collections.OrderedDict(), collections.OrderedDict(), collections.OrderedDict()
    glob = {m.group(1): num(m.group(2)) for m in DEF.finditer(read(os.path.join(root, "include/linux/pci_ids.h")))} if os.path.exists(os.path.join(root, "include/linux/pci_ids.h")) else {}
    add = lambda v, d, f, n: ids.setdefault((v, d), (f, n))
    # Intel: le macro che contengono direttamente gli ID.
    p = next((x for x in ("include/drm/intel/pciids.h", "include/drm/intel/i915_pciids.h", "include/drm/i915_pciids.h") if os.path.exists(os.path.join(root, x))), None)
    if p:
        for m in re.finditer(r"#define INTEL_(\w+?)_IDS\([^)]*\)((?:.*\\\n)*.*)", read(os.path.join(root, p))):
            hit = next(((f, n) for r, f, n in INTEL if r.match(m.group(1))), None)
            gt = re.search(r"GT(\d)", m.group(1))
            for i in re.findall(r"(?:MACRO__|INTEL_VGA_DEVICE)\((0x[0-9A-Fa-f]{4})", m.group(2)):
                if not hit:
                    sys.exit(f"piattaforma Intel sconosciuta: {m.group(1)}")
                add(0x8086, int(i, 16), hit[0], hit[1] + (f" GT{gt.group(1)}" if gt else ""))
    # AMD: prima amdgpu, poi radeon.
    for f in (D + "amd/amdgpu/amdgpu_drv.c", "include/drm/drm_pciids.h"):
        if os.path.exists(os.path.join(root, f)):
            for i, c in re.findall(r"0x1002,\s*(0x[0-9A-Fa-f]{4})\W.*?(CHIP_\w+)", read(os.path.join(root, f))):
                if c in AMD:
                    n = c[5:]
                    n = NAMES.get(n) or (n if re.match(r"R[VS]?\d", n) else re.sub(r"(?<=[a-z])(?=\d)", " ", n.capitalize()))
                    add(0x1002, int(i, 16), AMD[c], n)
    # NVIDIA: numero del chip -> nome.
    p = os.path.join(root, D + "nouveau/nvkm/engine/device/base.c")
    if os.path.exists(p):
        for c, n in re.findall(r"^nv([0-9a-f]+)_chipset.*?\.name = \"([^\"]+)\"", read(p), re.S | re.M):
            c = int(c, 16)
            nv[c] = (max((x for x in NV if x[0] <= c), key=lambda x: x[0])[1], n)
    for path, fam in SMALL.items():
        for v, d in small(root, path, glob):
            if v != 0x10de:
                add(v, d, fam, None)
    for f, n, v, d in EXTRA:
        add(v, d, f, n)
    # Device tree: solo i nomi generali, quelli di una scheda precisa hanno sempre accanto il generale.
    for path, fam in SMALL.items():
        for f in files(root, path):
            for s in re.findall(r'compatible = "([^"]+)"|DeviceId::new\(c"([^"]+)"', read(f)):
                s = s[0] or s[1]
                if re.match(r"arm,mali-|img,img-|apple,agx-|vivante,gc|brcm,\S*v3d$|nvidia,tegra\d+-gr3d", s):
                    k = "Midgard" if re.search(r"mali-t\d", s) else "Bifrost" if "bifrost" in s else "Valhall" if "valhall-jm" in s else fam
                    of.setdefault(s, k)
    if mesa:
        for major, minor, pr, n in re.findall(r"PAN_PROD_ID\((\d+), (\d+), (\d+)\),\s*(?:\d+, )?\"([^\"]+)\"", read(os.path.join(mesa, "src/panfrost/model/pan_model.c"))):
            MALI.setdefault(int(major) << 12 | int(minor) << 8 | int(pr), re.sub(r"v\d$|-Immortalis$", "", n))
        for i, n in re.findall(r"MIDGARD_MODEL\(0x([0-9a-f]+),\s*\"(\w+)\"", read(os.path.join(mesa, "src/panfrost/model/pan_model.c"))):
            MALI.setdefault(int(i, 16), n)
    return ids, nv, of


def public(path):
    """Schede AMD nuove dall'elenco pubblico dei nomi PCI."""
    ids = collections.OrderedDict()
    amd = re.search(r"^1002  .*?(?=^[0-9a-f]{4}  )", read(path), re.S | re.M).group(0)
    for d, n in re.findall(r"^\t([0-9a-f]{4})  (.+)", amd, re.M):
        fam = next((f for r, f in AMDNEW if r.match(n)), None)
        if fam and not re.search(r"Audio|USB|Controller|Processor|Bridge", n):
            ids[(0x1002, int(d, 16))] = (fam, re.sub(r"(?<=\D)\+?\d$", "", re.split(r" \[| GL|/", n)[0]) if "Navi" not in n else n[:7])
    return ids


MALI = collections.OrderedDict()
repo = sys.argv[1]
trees = [a.split("=", 1) for a in sys.argv[2:]]
mesa = dict(trees).get("mesa")
ids, nv, of, origin = collections.OrderedDict(), collections.OrderedDict(), collections.OrderedDict(), {}
for name, root in trees:
    if name == "mesa":
        continue
    a, b, c = (public(root), {}, {}) if name == "pciids" else scan(root, mesa)
    for new, tot in ((a, ids), (b, nv), (c, of)):
        fresh = [k for k in new if k not in tot]
        for k in fresh:
            tot[k] = new[k]
        origin.setdefault(name, []).append(len(fresh))
print("nuovi per albero (ID PCI, chip NVIDIA, device tree):", origin)

fams = list(FAMS)
chips = collections.OrderedDict()
chip = lambda f, n: chips.setdefault((f, n or FAMS[f][1]), len(chips))
pci = collections.OrderedDict()
for (v, d), (f, n) in sorted(ids.items()):
    pci.setdefault(v, []).append((d, chip(f, n)))
nvt = [(c, chip(f, n)) for c, (f, n) in sorted(nv.items())]
mali = [(i, chip("Midgard" if i >= 0x600 and i < 0x1000 else "Bifrost" if i >> 12 < 9 else "Valhall" if i >> 12 == 9 else "ValhallCsf", "Mali " + n)) for i, n in sorted(MALI.items())]
R = ["//! Generato da tools/gpu-catalog.py: solo fatti (ID, nomi, licenze). Non modificare a mano.", "use super::catalog::{Chip, Family, Firmware as W, Goal as G, Reuse as U};", ""]
rows = []
base = trees[0][1]
for k, (maker, name, years, dirs, fw, goal) in FAMS.items():
    lic, lines, seen = collections.Counter(), 0, []
    for d in dirs:
        for tn, root in trees:
            fs = files(root, d)
            if fs:
                for f in fs:
                    t = read(f)
                    lic[licence(t, "MIT" if tn == "mesa" else "GPL-2.0")] += t.count("\n")
                seen.append((tn, d))
                break
    lines = sum(lic.values())
    free = sum(n for l, n in lic.items() if "MIT" in l)
    use = "Nothing" if not lines else "Free" if free > 0.9 * lines else "Facts" if free < 0.1 * lines else "PerFile"
    n = sum(1 for f, _ in ids.values() if f == k) + sum(1 for f, _ in nv.values() if f == k)
    rows.append([k, maker, name, years, ", ".join(f"{t}:{d}" for t, d in seen), str(lines), ", ".join(f"{l} {c * 100 // max(lines, 1)}%" for l, c in lic.most_common(3)), fw, goal, str(n)])
    R.append(f"// {k}: {rows[-1][4] or 'nessun driver aperto'}")
    FAMS[k].append(use)
R += ["", "#[rustfmt::skip]", "#[derive(Clone, Copy, PartialEq, Eq, Debug)]", "pub enum Fam {"]
for i in range(0, len(fams), 10):
    R.append("    " + ", ".join(fams[i:i + 10]) + ",")
R += ["}", "", "/// Nell'ordine di `Fam`.", "#[rustfmt::skip]", f"pub static FAMILIES: [Family; {len(fams)}] = ["]
FW = {"no": "None", "aperto": "Open", "chiuso": "Closed", "firmato": "Signed", "interno": "BuiltIn"}
for k in fams:
    maker, name, years, _, fw, goal, use = FAMS[k]
    R.append(f'    Family {{ fam: Fam::{k}, maker: "{maker}", name: "{name}", years: "{years}", fw: W::{FW[fw]}, reuse: U::{use}, goal: G::{ {"tutto": "Full", "schermo": "Display", "nome": "Name"}[goal] } }},')
R += ["];", "", "#[rustfmt::skip]", f"pub static CHIPS: [Chip; {len(chips)}] = ["]
R += [f'    Chip {{ name: "{n}", fam: Fam::{f} }},' for f, n in chips]
R.append("];")


def table(name, items, ty, fmt):
    R.extend(["", "#[rustfmt::skip]", f"pub static {name}: [{ty}; {len(items)}] = ["])
    line = "   "
    for it in items:
        s = " " + fmt(it) + ","
        if len(line) + len(s) > 150:
            R.append(line)
            line = "   "
        line += s
    R.extend([line, "];"])


for v, t in pci.items():
    table(f"PCI_{v:04X}", t, "(u16, u16)", lambda x: f"(0x{x[0]:04x}, {x[1]})")
R += ["", "/// (produttore, modelli in ordine: modello e indice in `CHIPS`)", f"pub static PCI: [(u16, &[(u16, u16)]); {len(pci)}] = ["]
R += [f"    (0x{v:04x}, &PCI_{v:04X})," for v in pci] + ["];", "", "/// Marche note anche senza il modello: la famiglia è la più recente."]
table("VENDORS", VENDORS, "(u16, Fam)", lambda x: f"(0x{x[0]:04x}, Fam::{x[1]})")
table("NVIDIA", nvt, "(u16, u16)", lambda x: f"(0x{x[0]:03x}, {x[1]})")
table("MALI", mali, "(u32, u16)", lambda x: f"(0x{x[0]:x}, {x[1]})")
table("OF", sorted(of.items()), "(&str, Fam)", lambda x: f'("{x[0]}", Fam::{x[1]})')
open(os.path.join(repo, "gpudrv/src/catalog_gen.rs"), "w").write("\n".join(R) + "\n")
with open(os.path.join(repo, "docs/gpu-famiglie.tsv"), "w") as o:
    o.write("\t".join(["famiglia", "marca", "nome", "anni", "driver aperto (albero:percorso)", "righe", "licenza", "firmware", "traguardo", "chip o ID"]) + "\n")
    o.writelines("\t".join(r) + "\n" for r in rows)
print(f"{len(fams)} famiglie, {len(chips)} chip, {sum(map(len, pci.values()))} ID PCI, {len(nvt)} chip NVIDIA, {len(mali)} Mali, {len(of)} device tree")
