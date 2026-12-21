#!/usr/bin/env python3
"""Catalogo delle schede di rete e dei modem dai sorgenti di Linux (docs/rete-driver-linux.md).

Legge le tabelle degli ID (PCI, USB, classi USB) dei driver in drivers/net, drivers/bus/mhi e dei
driver dei modem USB, con licenza SPDX e firmware richiesto. Prende solo fatti (ID, nomi dei
file, licenze), nessun codice. Scrive:
  - nicdrv/src/catalog_gen.rs  (tabelle per il kernel)
  - docs/rete-driver-linux.tsv (inventario completo, una riga per famiglia)

Uso: python3 tools/linux-net-catalog.py <albero-linux> <repo-haikuos>
L'albero basta parziale: drivers/net, drivers/bus/mhi, drivers/usb/{class,serial},
include/linux/pci_ids.h, include/linux/usb, include/uapi/linux/usb."""
import os, re, sys, json, collections

root, repo = sys.argv[1], sys.argv[2]
def num(v):
    try:
        return int(v, 0)
    except ValueError:
        return int(v, 8) if v.isdigit() else None

def group(path, root):
    p = os.path.relpath(path, root).split(os.sep)
    if p[1] == "bus":
        return "wwan/mhi-pci"
    if p[1] in ("usb", "tty"):
        return "modem/" + os.path.splitext(p[-1])[0]
    if p[2] in ("ethernet", "wireless"):
        if len(p) >= 6:
            return "/".join(p[2:5])
        if len(p) == 5:
            stem = os.path.splitext(p[4])[0].split("_")[0].split("-")[0]
            return "/".join(p[2:4]) + "/" + stem
        return p[2] + "/" + os.path.splitext(p[3])[0]
    if len(p) == 4:
        return p[2] + "/" + os.path.splitext(p[3])[0]
    if len(p) == 3:
        return "core/" + os.path.splitext(p[2])[0]
    return "/".join(p[2:4])

DEF = re.compile(r"^\s*#\s*define\s+([A-Za-z_][A-Za-z0-9_]*)\s+\(?\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)?\s*(?:/[*/].*)?$", re.M)
glob = {}
for line in open(os.path.join(root, "include/linux/pci_ids.h"), errors="replace"):
    m = DEF.match(line)
    if m:
        glob[m.group(1)] = num(m.group(2))
for sub in ("include/linux/usb", "include/uapi/linux/usb"):
    for dp, _, fn in os.walk(os.path.join(root, sub)):
        for f in fn:
            for m in DEF.finditer(open(os.path.join(dp, f), errors="replace").read()):
                glob.setdefault(m.group(1), num(m.group(2)))

files = collections.defaultdict(list)
for base in ("drivers/net", "drivers/bus/mhi"):
    for dp, _, fn in os.walk(os.path.join(root, base)):
        for f in fn:
            if f.endswith((".c", ".h")):
                files[group(os.path.join(dp, f), root)].append(os.path.join(dp, f))
for f in ("drivers/usb/class/cdc-acm.c", "drivers/usb/serial/option.c", "drivers/usb/serial/qcserial.c", "drivers/usb/serial/sierra.c"):
    files[group(os.path.join(root, f), root)].append(os.path.join(root, f))

WRAP = re.compile(r"#\s*define\s+([A-Z][A-Z0-9_]*)\s*\(\s*(\w+)\s*\)\s*\{?\s*(PCI|USB)_DEVICE\s*\(\s*(\w+)\s*,\s*([^)]*?)\s*\)")
SPDX = re.compile(r"SPDX-License-Identifier:\s*(.+?)\s*$", re.M)
FW = re.compile(r"\b(?:MODULE_FIRMWARE|request_firmware(?:_nowait|_direct)?|firmware_request_nowarn)\s*\(")
ARGS = r"\(([^()]*(?:\([^()]*\)[^()]*)*)\)"
PCI = re.compile(r"\b(PCI_DEVICE|PCI_DEVICE_SUB|PCI_VDEVICE|PCI_DEVICE_DATA|PCI_VDEVICE_SUB|IWL_PCI_DEVICE|IL_PCI_DEVICE|RTL_PCI_DEVICE)\s*" + ARGS)
USB = re.compile(r"\b(BRCMF_USB_DEVICE|RTL_USB_DEVICE|USB_DEVICE_DATA|USB_DEVICE_INTERFACE_PROTOCOL|USB_DEVICE|USB_DEVICE_AND_INTERFACE_INFO|USB_DEVICE_INTERFACE_NUMBER|USB_DEVICE_INTERFACE_CLASS|USB_DEVICE_VER|USB_DEVICE_INFO|USB_VENDOR_AND_INTERFACE_INFO|USB_INTERFACE_INFO)\s*" + ARGS)
RAW = re.compile(r"\{\s*(0x[0-9a-fA-F]{4})\s*,\s*(0x[0-9a-fA-F]{4})\s*,\s*(?:PCI_ANY_ID|0x[0-9a-fA-F]+|\w+)\s*,\s*(?:PCI_ANY_ID|0x[0-9a-fA-F]+|\w+)")

def val(tok, loc):
    tok = tok.strip().strip("()").strip()
    tok = re.sub(r"\s+", "", tok)
    if re.fullmatch(r"0[xX][0-9a-fA-F]+|\d+", tok):
        return num(tok)
    for _ in range(4):
        if tok in loc:
            v = loc[tok]
            if isinstance(v, int):
                return v
            tok = v
        elif tok in glob:
            return glob[tok]
        else:
            return None
    return None

res = {}
for g, fs in files.items():
    loc = {}
    texts = []
    for p in fs:
        t = open(p, errors="replace").read()
        texts.append((p, t))
        for m in re.finditer(r"^\s*#\s*define\s+([A-Za-z_]\w*)\s+\(?\s*([A-Za-z_]\w*|0[xX][0-9a-fA-F]+|\d+)\s*\)?\s*(?:/[*/].*)?$", t, re.M):
            v = m.group(2)
            loc[m.group(1)] = num(v) if re.fullmatch(r"0[xX][0-9a-fA-F]+|\d+", v) else v
        for m in re.finditer(r"\b([A-Z_][A-Z0-9_]*)\s*=\s*(0x[0-9a-fA-F]+|\d+)\s*,", t):
            loc.setdefault(m.group(1), num(m.group(2)))
    pci, usb, ucls = set(), set(), set()
    # Macro del driver che avvolgono PCI_DEVICE/USB_DEVICE con il produttore fisso, es.
    # INTEL_E1000_ETHERNET_DEVICE(id) -> PCI_DEVICE(PCI_VENDOR_ID_INTEL, id).
    wrap = {}
    for p, t in texts:
        for m in WRAP.finditer(t.replace("\\\n", " ")):
            name, arg, kind_, vend, use = m.groups()
            if use.strip().strip("()") == arg and name not in ("PCI_DEVICE", "USB_DEVICE"):
                wrap[name] = (kind_, vend)
    for p, t in texts:
        for name, (kind_, vend) in wrap.items():
            for m in re.finditer(r"\b" + name + r"\s*\(\s*([^(),]+)\s*\)", t):
                v, d = val(vend, loc), val(m.group(1), loc)
                if v is not None and d is not None and v < 0x10000 and d < 0x10000:
                    (pci if kind_ == "PCI" else usb).add((v, d))
    for p, t in texts:
        if not p.endswith(".c"):
            continue
        for m in PCI.finditer(t):
            a = [x for x in m.group(2).split(",")]
            if len(a) < 2:
                continue
            if m.group(1) in ("IWL_PCI_DEVICE", "IL_PCI_DEVICE"):
                a = ["0x8086"] + a
            if m.group(1).startswith("PCI_VDEVICE"):
                v = glob.get("PCI_VENDOR_ID_" + a[0].strip())
            else:
                v = val(a[0], loc)
            d = val(a[1], loc)
            if v is not None and d is not None and d != 0xFFFFFFFF and v < 0x10000 and d < 0x10000:
                pci.add((v, d))
        if "pci_device_id" in t:
            for m in RAW.finditer(t):
                pci.add((int(m.group(1), 16), int(m.group(2), 16)))
        for m in USB.finditer(t):
            a = m.group(2).split(",")
            k = m.group(1)
            if k == "USB_INTERFACE_INFO":
                c = [val(x, loc) for x in a[:3]]
                if None not in c:
                    ucls.add(tuple(c))
                continue
            if k == "BRCMF_USB_DEVICE":
                a = ["0x0a5c"] + a
            if k == "USB_DEVICE_INFO":
                continue
            v, d = val(a[0], loc), (val(a[1], loc) if len(a) > 1 else None)
            if k == "USB_VENDOR_AND_INTERFACE_INFO":
                continue
            if v is not None and d is not None and v < 0x10000 and d < 0x10000:
                usb.add((v, d))
    lic = collections.Counter()
    fw = lines = 0
    for p, t in texts:
        n = t.count("\n")
        lines += n
        m = SPDX.search(t[:800])
        if m:
            lic[m.group(1).strip().rstrip("*/").strip()] += n
        elif re.search(r"Permission to use, copy, modify|Redistribution and use in source and binary", t[:4000]):
            lic["BSD/ISC (testo nel file)"] += n
        else:
            # Senza SPDX vale la licenza del kernel (COPYING): GPL-2.0.
            lic["GPL-2.0 (predefinita del kernel)"] += n
        if p.endswith(".c"):
            fw += len(FW.findall(t))
    if pci or usb or ucls:
        res[g] = {"pci": sorted(pci), "usb": sorted(usb), "usbclass": sorted(ucls), "lines": lines,
                  "license": lic.most_common(1)[0][0] if lic else "?", "fw": fw}


# --- Classificazione -------------------------------------------------------------------------
KEEP = ("ethernet/", "wireless/", "usb/", "wwan/", "modem/", "core/virtio_net", "vmxnet3/")
# Driver USB che sono modem cellulari (dati su QMI/MBIM/NCM) e non adattatori Ethernet.
WWAN_USB = {"usb/qmi_wwan", "usb/cdc_mbim", "usb/hso", "usb/sierra_net", "usb/huawei_cdc_ncm",
            "usb/kalmia", "usb/lg-vl600", "usb/cdc-phonet"}
# Firmware aperto (sorgente pubblico): open-ath9k-htc-firmware, carl9170fw.
OPEN_FW = {"wireless/ath/ath9k", "wireless/ath/carl9170"}
# Famiglie con un driver di HaikuOS (anche solo per parte degli ID: il driver ha la sua lista).
OURS = {
    "core/virtio_net": "virtio-net",
    "ethernet/intel/e1000": "e1000",
    "ethernet/intel/e1000e": "e1000",
    "ethernet/realtek/8139too": "rtl8139",
    "ethernet/realtek/8139cp": "rtl8139",
    "ethernet/amd/pcnet32": "pcnet",
    "ethernet/intel/igb": "igb",
    "usb/cdc_ether": "usb-net",
    "wireless/ath/ath9k": "ar9271",
}

def kind(g):
    if g.startswith("wireless/"):
        return "Wifi"
    if g.startswith("wwan/") or g in WWAN_USB:
        return "Wwan"
    if g.startswith("modem/"):
        return "Modem"
    if g.startswith("usb/"):
        return "UsbEthernet"
    return "Ethernet"

def lic(s):
    u = s.upper()
    if any(k in u for k in ("ISC", "BSD", "MIT", "LINUX-OPENIB")):
        return "Permissive"
    if "GPL" in u:
        return "Gpl"
    return "Unknown"

def fw(g, r):
    if g in OPEN_FW:
        return "Open"
    return "Closed" if r["fw"] else "None"

# virtio-net si lega per ID virtio, non per tabella PCI: ID PCI della specifica virtio 1.x.
res.setdefault("core/virtio_net", {"usb": [], "usbclass": [], "lines": 0, "license": "GPL-2.0", "fw": 0})["pci"] = [(0x1AF4, 0x1000), (0x1AF4, 0x1041)]
fams = sorted(g for g in res if g.startswith(KEEP))
# I driver di classe (CDC) elencano anche ID da lasciare al driver del produttore: se un ID è
# anche di un driver specifico, vince quello.
CLASS = {"usb/cdc_ether", "usb/cdc_ncm", "usb/cdc_subset", "usb/rndis_host", "usb/cdc_eem"}
for key in ("pci", "usb"):
    owners = collections.defaultdict(set)
    for g in fams:
        for x in res[g][key]:
            owners[tuple(x)].add(g)
    for g in fams:
        if g in CLASS:
            res[g][key] = [x for x in res[g][key] if owners[tuple(x)] <= CLASS]
idx = {g: i for i, g in enumerate(fams)}
pci = sorted({(v, d, idx[g]) for g in fams for v, d in res[g]["pci"]})
usb = sorted({(v, d, idx[g]) for g in fams for v, d in res[g]["usb"]})
# Classe dichiarata da più driver: vince il driver di classe generico (cdc_ncm per NCM).
ucls = {}
for g in fams:
    for c, s_, p in res[g]["usbclass"]:
        if max(c, s_, p) < 256 and ((c, s_, p) not in ucls or g in CLASS):
            ucls[(c, s_, p)] = idx[g]
ucls = sorted((c, s_, p, i) for (c, s_, p), i in ucls.items())

o = ["// Generato da tools/linux-net-catalog.py dai sorgenti di Linux " + os.environ.get("LINUX_TAG", "") + ": non modificare a mano.",
     "// Solo fatti: ID dei dispositivi, nome della cartella del driver, licenza SPDX, firmware richiesto.",
     "use crate::catalog::{Family, Fw, Kind, Lic};", "",
     "pub static FAMILIES: [Family; %d] = [" % len(fams)]
for g in fams:
    r = res[g]
    ours = '"%s"' % OURS[g] if g in OURS else ""
    o.append('    Family { linux: "%s", kind: Kind::%s, lic: Lic::%s, fw: Fw::%s, ours: %s },' % (
        g, kind(g), lic(r["license"]), fw(g, r), "Some(%s)" % ours if ours else "None"))
o.append("];")
def table(name, rows, ty):
    o.append("")
    o.append("pub static %s: [%s; %d] = [" % (name, ty, len(rows)))
    line = "   "
    for row in rows:
        item = " (" + ", ".join(("0x%04X" % x if i < len(row) - 1 else str(x)) for i, x in enumerate(row)) + "),"
        if len(line) + len(item) > 100:
            o.append(line)
            line = "   "
        line += item
    if line.strip():
        o.append(line)
    o.append("];")
table("PCI", pci, "(u16, u16, u16)")
table("USB", usb, "(u16, u16, u16)")
table("USB_CLASS", ucls, "(u8, u8, u8, u16)")
open(os.path.join(repo, "nicdrv/src/catalog_gen.rs"), "w").write("\n".join(o) + "\n")

t = ["famiglia\ttipo\tlicenza\tfirmware\tid_pci\tid_usb\tclassi_usb\trighe\thaikuos"]
for g in fams:
    r = res[g]
    t.append("\t".join([g, kind(g), r["license"], fw(g, r), str(len(r["pci"])), str(len(r["usb"])),
                        str(len(r["usbclass"])), str(r["lines"]), OURS.get(g, "")]))
open(os.path.join(repo, "docs/rete-driver-linux.tsv"), "w").write("\n".join(t) + "\n")
print(len(fams), "famiglie,", len(pci), "ID PCI,", len(usb), "ID USB,", len(ucls), "classi USB")
