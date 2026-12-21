#!/usr/bin/env python3
"""Catalogo delle CPU dai sorgenti di Linux, di XNU, dei microcode e delle configurazioni delle
distribuzioni (docs/cpu-linux.md).

Prende solo fatti: ID di produttori e modelli, posizioni dei bit delle istruzioni (CPUID, registri
ID di ARM64), nomi, quale driver Linux di frequenza/riposo serve quale CPU e con quale licenza,
firme delle CPU che hanno un microcode. Nessun codice. Scrive:
  - cpu/src/catalog_gen.rs          (tabelle per il microkernel CPU)
  - docs/cpu-linux.tsv              (produttori e modelli, una riga per voce)
  - docs/cpu-driver-linux.tsv       (driver cpufreq e cpuidle, licenza, CPU servite)
  - docs/cpu-distro-config.tsv      (opzioni CPU dei kernel delle distribuzioni)

Uso: python3 tools/linux-cpu-catalog.py <albero-linux> <xnu> <cartella-distro> <repo-haikuos>
La cartella delle distribuzioni contiene i pacchetti estratti (Ubuntu: linux-modules con
boot/config-*, intel-microcode, amd64-microcode) e le config di Alpine e Asahi (vedi doc)."""
import os, re, sys, glob, struct, collections

linux, xnu, distro, repo = sys.argv[1:5]
TAG = os.environ.get("LINUX_TAG", "v7.4")
rd = lambda p: open(p, errors="replace").read()
L = lambda p: os.path.join(linux, p)

def num(v):
    v = v.strip().rstrip("uUlL")
    return int(v, 0)

def rs(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'

# ---------------------------------------------------------------- x86: funzioni (CPUID)
feat_h = rd(L("arch/x86/include/asm/cpufeatures.h"))
NCAP = int(re.search(r"#define NCAPINTS\s+(\d+)", feat_h).group(1))
features, bugs = [], []
for m in re.finditer(r"#define X86_FEATURE_([A-Z0-9_]+)\s+\(\s*(\d+)\*32\s*\+\s*(\d+)\)\s*(?:/\*\s*(\"([^\"]*)\")?\s*([^*]*?)\s*\*/)?", feat_h):
    name, word, bit, quoted, label, desc = m.group(1), int(m.group(2)), int(m.group(3)), m.group(4), m.group(5), (m.group(6) or "").strip()
    # Linux mostra in /proc/cpuinfo solo le voci con il nome tra virgolette; le altre restano interne.
    features.append((word, bit, label if quoted is not None else name.lower(), quoted is not None and label != "", desc))
for m in re.finditer(r"#define X86_BUG_([A-Z0-9_]+)\s+X86_BUG\(\s*(?:1\*32\s*\+\s*)?(\d+)\s*\)\s*(?:/\*\s*(?:\"([^\"]*)\")?\s*([^*]*?)\s*\*/)?", feat_h):
    off = 32 if "1*32" in m.group(0) else 0
    bugs.append((off + int(m.group(2)), (m.group(3) or m.group(1).lower()), (m.group(4) or "").strip()))

leafs = re.search(r"enum cpuid_leafs\s*\{(.*?)\};", rd(L("arch/x86/include/asm/cpufeature.h")), re.S).group(1)
words = []
REG = {"EAX": 0, "EBX": 1, "ECX": 2, "EDX": 3}
for i, m in enumerate(re.findall(r"^\s*(\w+)", leafs, re.M)):
    if m == "NR_CPUID_WORDS":
        break
    p = m.split("_")[1:]
    if p[0] == "LNX":
        continue
    # CPUID_8000_0001_EDX = foglia 0x80000001; CPUID_7_0_EBX = foglia 7, sotto-foglia 0.
    if p[0] in ("8000", "8086", "C000"):
        leaf, sub = int(p[0] + p[1], 16), 0
    else:
        leaf, sub = int(p[0], 16), (int(p[1], 16) if len(p) == 3 else 0)
    words.append((i, leaf, sub, REG[p[-1]]))
scattered = []
for f in ("scattered.c",):
    for m in re.finditer(r"\{\s*X86_FEATURE_([A-Z0-9_]+),\s*CPUID_(E[ABCD]X),\s*(\d+),\s*(0x[0-9a-fA-F]+),\s*(\d+)\s*\}", rd(L("arch/x86/kernel/cpu/" + f))):
        scattered.append((m.group(1), int(m.group(4), 16), int(m.group(5)), REG[m.group(2)], int(m.group(3))))
fmap = {}
for m in re.finditer(r"#define X86_FEATURE_([A-Z0-9_]+)\s+\(\s*(\d+)\*32\s*\+\s*(\d+)\)", feat_h):
    fmap[m.group(1)] = (int(m.group(2)), int(m.group(3)))
deps = []
for m in re.finditer(r"\{\s*X86_FEATURE_([A-Z0-9_]+),\s*X86_FEATURE_([A-Z0-9_]+)\s*,?\s*\}", rd(L("arch/x86/kernel/cpu/cpuid-deps.c"))):
    if m.group(1) in fmap and m.group(2) in fmap:
        deps.append((fmap[m.group(1)], fmap[m.group(2)]))

# ---------------------------------------------------------------- x86: produttori e modelli
vendors = []
for f in sorted(glob.glob(L("arch/x86/kernel/cpu/*.c"))):
    t = rd(f)
    vm = re.search(r"\.c_vendor\s*=\s*\"([^\"]+)\"", t)
    for m in re.finditer(r"\.c_ident\s*=\s*\{([^}]*)\}", t):
        for ident in re.findall(r"\"([^\"]*)\"", m.group(1)):
            vendors.append((ident, vm.group(1) if vm else os.path.basename(f)[:-2], os.path.basename(f)))
intel = []
for m in re.finditer(r"#define INTEL_([A-Z0-9_]+)\s+IFM\(\s*(\d+),\s*(0x[0-9A-Fa-f]+)\s*\)\s*(?:/\*\s*(.*?)\s*\*/)?", rd(L("arch/x86/include/asm/intel-family.h"))):
    if m.group(1).endswith(("_START", "_END")) or m.group(1) == "ANY":
        continue
    intel.append((int(m.group(2)), int(m.group(3), 16), m.group(1), (m.group(4) or "").strip()))
zen = []
amd = rd(L("arch/x86/kernel/cpu/amd.c"))
blk = re.search(r"Figure out Zen generations:(.*?)\n\tdefault:\n\t\tbreak;", amd, re.S).group(1)
for fam, body in re.findall(r"case (0x[0-9a-f]+):\n\t\tswitch \(c->x86_model\) \{(.*?)default:", blk, re.S):
    pend = []
    for line in body.splitlines():
        r = re.search(r"case (0x[0-9a-f]+) \.\.\. (0x[0-9a-f]+):", line)
        if r:
            pend.append((int(r.group(1), 16), int(r.group(2), 16)))
        g = re.search(r"X86_FEATURE_ZEN(\d)", line)
        if g:
            zen += [(int(fam, 16), lo, hi, int(g.group(1))) for lo, hi in pend]
            pend = []

# ---------------------------------------------------------------- ARM (32 e 64 bit)
IMP_NAME = {"ARM": "Arm", "APM": "Applied Micro", "CAVIUM": "Cavium/Marvell", "BRCM": "Broadcom", "QCOM": "Qualcomm", "NVIDIA": "NVIDIA", "FUJITSU": "Fujitsu", "HISI": "HiSilicon (Huawei)", "APPLE": "Apple", "AMPERE": "Ampere", "MICROSOFT": "Microsoft", "PHYTIUM": "Phytium", "INTEL": "Intel", "DEC": "DEC"}
HEX = r"(0[xX][0-9A-Fa-f]+)"
# Prefisso del nome della parte -> produttore (in cputype.h la parte porta il prefisso del produttore).
pref = {"ARM": "ARM", "APM": "APM", "CAVIUM": "CAVIUM", "BRCM": "BRCM", "QCOM": "QCOM", "NVIDIA": "NVIDIA", "FUJITSU": "FUJITSU", "HISI": "HISI", "APPLE": "APPLE", "AMPERE": "AMPERE", "MICROSOFT": "MICROSOFT", "PHYTIUM": "PHYTIUM"}
imps, parts, seen = {}, [], set()
def arm64_parts(text, src):
    for m in re.finditer(r"#define ARM_CPU_IMP_([A-Z0-9_]+)\s+" + HEX, text):
        imps.setdefault(m.group(1), int(m.group(2), 16))
    for m in re.finditer(r"#define ([A-Z]+)_CPU_PART_([A-Z0-9_]+)\s+" + HEX, text):
        p = pref.get(m.group(1))
        k = (imps.get(p), int(m.group(3), 16))
        if p in imps and k not in seen and m.group(2) != "MASK":
            seen.add(k)
            parts.append((k[0], k[1], m.group(2), src))
arm64_parts(rd(L("arch/arm64/include/asm/cputype.h")), "linux " + TAG)
# Su ARM 32 bit il valore include il produttore nei bit 31:24 (es. 0x4100c090 = Cortex-A9).
arm32 = rd(L("arch/arm/include/asm/cputype.h"))
for m in re.finditer(r"#define ARM_CPU_IMP_([A-Z0-9_]+)\s+" + HEX, arm32):
    imps.setdefault(m.group(1), int(m.group(2), 16))
for m in re.finditer(r"#define ARM_CPU_PART_([A-Z0-9_]+)\s+" + HEX, arm32):
    v = int(m.group(2), 16)
    k = (v >> 24, (v >> 4) & 0xFFF)
    if m.group(1) != "MASK" and k not in seen:
        seen.add(k)
        parts.append((k[0], k[1], m.group(1), "linux " + TAG + " (arm)"))
# Kernel derivati (FORKS="nome=albero,..."): parti che il kernel ufficiale non ha ancora.
FORKS = [f.split("=", 1) for f in os.environ.get("FORKS", "").split(",") if "=" in f]
for name, tree in FORKS:
    f = os.path.join(tree, "arch/arm64/include/asm/cputype.h")
    if os.path.exists(f):
        arm64_parts(rd(f), name)
parts.sort()

# Registri ID di ARM64 e bit delle hwcap (arm64_elf_hwcaps).
sysreg = rd(L("arch/arm64/tools/sysreg"))
regs = {}
for m in re.finditer(r"^Sysreg\t(\S+)\t(\d)\t(\d)\t(\d+)\t(\d+)\t(\d)\n(.*?)^EndSysreg", sysreg, re.S | re.M):
    fields = {}
    for f in re.finditer(r"^(Unsigned|Signed)Enum\t(\d+):(\d+)\t(\S+)\n(.*?)^EndEnum", m.group(7), re.S | re.M):
        vals = {n: int(v, 2) for v, n in re.findall(r"^\t0b([01]+)\t(\S+)", f.group(5), re.M)}
        fields[f.group(4)] = (int(f.group(3)), int(f.group(2)) - int(f.group(3)) + 1, f.group(1) == "Signed", vals)
    regs[m.group(1)] = (tuple(int(x) for x in m.group(2, 3, 4, 5, 6)), fields)
hw = []
cf = rd(L("arch/arm64/kernel/cpufeature.c"))
hw_tab = re.search(r"arm64_elf_hwcaps\[\] = \{(.*?)\n\};", cf, re.S).group(1)
for m in re.finditer(r"HWCAP_CAP(?:_MATCH_ID\(\w+,)?\(?\s*(ID_\w+|MVFR\d_EL1),\s*(\w+),\s*(\w+),\s*CAP_(COMPAT_)?HWCAP\d?,\s*(?:KERNEL|COMPAT)_HWCAP2?_(\w+)\)", hw_tab):
    reg, field, minv, compat, cap = m.groups()
    if reg not in regs or field not in regs[reg][1]:
        continue
    lsb, width, signed, vals = regs[reg][1][field]
    if minv not in vals:
        continue
    hw.append((reg, lsb, width, signed, vals[minv], cap.lower(), bool(compat)))
idregs = sorted({h[0] for h in hw}, key=lambda r: regs[r][0])

# ---------------------------------------------------------------- PowerPC, LoongArch, RISC-V, MIPS
ppc = []
for f in sorted(glob.glob(L("arch/powerpc/kernel/cpu_specs*.h"))):
    for m in re.finditer(r"\.pvr_mask\s*=\s*(0x[0-9a-fA-F]+),\s*\.pvr_value\s*=\s*(0x[0-9a-fA-F]+),\s*\.cpu_name\s*=\s*\"([^\"]+)\"", rd(f)):
        ppc.append((int(m.group(1), 16), int(m.group(2), 16), m.group(3), os.path.basename(f)))
loong = []
for m in re.finditer(r"#define PRID_(COMP|SERIES|IMP|PRODUCT)_([A-Z0-9_]+)\s+(0x[0-9a-fA-F]+)\s*(?:/\*\s*(.*?)\s*\*/)?", rd(L("arch/loongarch/include/asm/cpu.h"))):
    if m.group(2) != "MASK":
        loong.append((m.group(1), int(m.group(3), 16), m.group(2), (m.group(4) or "").strip()))
mips = []
for m in re.finditer(r"#define PRID_(COMP|IMP)_([A-Z0-9_]+)\s+(0x[0-9a-fA-F]+)", rd(L("arch/mips/include/asm/cpu.h"))):
    if m.group(2) != "MASK":
        mips.append((m.group(1), int(m.group(3), 16), m.group(2)))
rv_vend = [(int(m.group(2), 16), m.group(1)) for m in re.finditer(r"#define ([A-Z]+)_VENDOR_ID\s+(0x[0-9a-fA-F]+)", rd(L("arch/riscv/include/asm/vendorid_list.h")))]
rv_ext = []
for m in re.finditer(r"__RISCV_ISA_EXT_(?:DATA|SUPERSET|DATA_VALIDATE|SUPERSET_VALIDATE)\(\s*([a-z0-9_]+)\s*,\s*RISCV_ISA_EXT_(\w+)", rd(L("arch/riscv/kernel/cpufeature.c"))):
    if m.group(1) not in rv_ext:
        rv_ext.append(m.group(1))

# ---------------------------------------------------------------- XNU (Apple): famiglie e parti
apple_fam, apple_parts = [], []
mh = rd(os.path.join(xnu, "osfmk/mach/machine.h"))
for m in re.finditer(r"#define CPUFAMILY_(ARM|INTEL)_([A-Z0-9_]+)\s+(0x[0-9a-fA-F]+)", mh):
    apple_fam.append((m.group(1), int(m.group(3), 16), m.group(2)))
for f in glob.glob(os.path.join(xnu, "osfmk/arm/cpuid.h")):
    # In cpuid.h il commento con il nome del chip (H13P, M9...) sta sulla riga prima del #define.
    for m in re.finditer(r"(?:^/\*\s*([^*\n]*?)\s*\*/\n)?^#define CPU_PART_([A-Z0-9_]+)\s+(0x[0-9a-fA-F]+)", rd(f), re.M):
        if m.group(2)[0].isdigit() or m.group(2).startswith("CORTEX"):
            continue  # parti ARM elencate da Apple, già in cputype.h
        if int(m.group(3), 16) not in [a[0] for a in apple_parts]:
            apple_parts.append((int(m.group(3), 16), m.group(2), (m.group(1) or "").strip()))

# ---------------------------------------------------------------- driver cpufreq / cpuidle
drivers = []
for base in ("drivers/cpufreq", "drivers/cpuidle", "drivers/idle"):
    for f in sorted(glob.glob(L(base + "/*.c"))):
        t = rd(f)
        lic = re.search(r"SPDX-License-Identifier:\s*([^\n*]+)", t)
        compat = sorted(set(re.findall(r"\.compatible\s*=\s*\"([^\"]+)\"", t)))
        x86 = sorted(set(re.findall(r"X86_MATCH_(?:VFM|VENDOR_FAM|VENDOR_FEATURE|FEATURE|VFM_FEATURE)\(\s*([A-Z0-9_, ]+?)\s*[,)]", t)))
        acpi = sorted(set(re.findall(r"\{\s*\"([A-Z0-9]{4}[0-9A-F]{4})\"", t)))
        if not (compat or x86 or acpi):
            continue
        vend = set()
        for c in compat:
            vend.add(c.split(",")[0])
        for x in x86:
            vend.add(x.split("_")[0].lower().replace("x86", "").strip() or "x86")
        drivers.append((base.split("/")[1] + "/" + os.path.basename(f)[:-2], (lic.group(1).strip() if lic else "?"), compat, x86, acpi))

# ---------------------------------------------------------------- microcode (firmware chiuso, solo intestazioni)
ucode_intel, ucode_amd = [], []
for f in sorted(glob.glob(os.path.join(distro, "x/intel-microcode-*/usr/lib/firmware/intel-ucode/*"))):
    b = open(f, "rb").read()
    o = 0
    while o + 48 <= len(b):
        hv, rev, date, sig, _, ldr, pf, dsize, tsize = struct.unpack_from("<9I", b, o)
        if hv != 1:
            break
        tsize = tsize or 2048
        ucode_intel.append((sig, pf, rev, date))
        if tsize > (dsize or 2000) + 48:  # tabella di firme estese
            e = o + 48 + (dsize or 2000)
            cnt = struct.unpack_from("<I", b, e)[0]
            for k in range(cnt):
                s2, pf2, _ = struct.unpack_from("<3I", b, e + 20 + 12 * k)
                ucode_intel.append((s2, pf2, rev, date))
        o += tsize
for f in sorted(glob.glob(os.path.join(distro, "x/amd64-microcode-*/usr/lib/firmware/amd-ucode/*.bin"))):
    b = open(f, "rb").read()
    if b[:4] != b"DMA\0":
        continue
    typ, size = struct.unpack_from("<II", b, 4)
    equiv = {}
    for k in range(size // 16):
        cpu, _, _, eq, _ = struct.unpack_from("<IIIHH", b, 12 + 16 * k)
        if cpu:
            equiv[eq] = equiv.get(eq, []) + [cpu]
    o = 12 + size
    while o + 8 <= len(b):
        t, s = struct.unpack_from("<II", b, o)
        if t == 1 and s >= 32:
            date, pid = struct.unpack_from("<II", b, o + 8)
            eq = struct.unpack_from("<H", b, o + 8 + 24)[0]
            for cpu in equiv.get(eq, []):
                ucode_amd.append((cpu, pid, date))
        o += 8 + s
ucode_intel = sorted(set((s, r) for s, _, r, _ in ucode_intel))
ucode_amd = sorted(set((c, p) for c, p, _ in ucode_amd))

# ---------------------------------------------------------------- config delle distribuzioni
KEYS = ["CONFIG_NR_CPUS", "CONFIG_SMP", "CONFIG_NUMA", "CONFIG_SCHED_SMT", "CONFIG_SCHED_MC", "CONFIG_SCHED_CLUSTER", "CONFIG_SCHED_CLASS_EXT",
        "CONFIG_HZ", "CONFIG_PREEMPT_DYNAMIC", "CONFIG_X86_64_VERSION", "CONFIG_X86_PAE", "CONFIG_MATOM", "CONFIG_M686",
        "CONFIG_CPU_SUP_INTEL", "CONFIG_CPU_SUP_AMD", "CONFIG_CPU_SUP_HYGON", "CONFIG_CPU_SUP_CENTAUR", "CONFIG_CPU_SUP_ZHAOXIN",
        "CONFIG_X86_INTEL_PSTATE", "CONFIG_X86_AMD_PSTATE", "CONFIG_X86_ACPI_CPUFREQ", "CONFIG_INTEL_IDLE",
        "CONFIG_ARM64_4K_PAGES", "CONFIG_ARM64_16K_PAGES", "CONFIG_ARM64_64K_PAGES", "CONFIG_ARCH_APPLE", "CONFIG_ARCH_QCOM",
        "CONFIG_ARCH_MEDIATEK", "CONFIG_ARCH_HISI", "CONFIG_ARCH_PHYTIUM", "CONFIG_ARCH_ROCKCHIP", "CONFIG_ARCH_SUNXI", "CONFIG_ARCH_BCM2835",
        "CONFIG_ARM_PSCI_CPUIDLE", "CONFIG_ARM_SCMI_CPUFREQ", "CONFIG_ARM_APPLE_SOC_CPUFREQ", "CONFIG_ARM_QCOM_CPUFREQ_HW", "CONFIG_ARM_MEDIATEK_CPUFREQ_HW",
        "CONFIG_ARM_LPAE", "CONFIG_VFP", "CONFIG_NEON", "CONFIG_THUMB2_KERNEL"]
cfgs = []
for f in sorted(glob.glob(os.path.join(distro, "x/linux-modules-*/boot/config-*"))):
    arch = f.split("/x/")[1].split("/")[0].rsplit("-", 1)[1]
    cfgs.append(("Ubuntu 26.10 " + os.path.basename(f)[7:], arch, f))
for f in sorted(glob.glob(os.path.join(distro, "aports/main/linux-lts/lts.*.config"))):
    cfgs.append(("Alpine edge linux-lts", f.split("lts.")[1][:-7], f))
for f in glob.glob(os.path.join(distro, "asahi-pkgbuilds/linux-asahi/config")):
    cfgs.append(("Asahi Linux (Apple Silicon)", "arm64-apple", f))
cfgrows = []
for dname, arch, f in cfgs:
    t = rd(f)
    vals = []
    for k in KEYS:
        m = re.search(r"^" + k + r"=(.*)$", t, re.M)
        vals.append(m.group(1).strip('"') if m else "-")
    errata = len(re.findall(r"^CONFIG_(?:ARM64|ARM)_ERRATUM_\d+=y", t, re.M))
    cfgrows.append((dname, arch, vals, errata))

# ---------------------------------------------------------------- scrittura
out = []
w = out.append
w("// Generato da tools/linux-cpu-catalog.py dai sorgenti di Linux %s, XNU (apple-oss-distributions)," % TAG)
w("// microcode Intel e AMD di Ubuntu 26.10. Solo fatti (ID, nomi, posizioni dei bit), nessun codice.")
w("// Non modificare a mano. Licenze delle fonti in docs/cpu-linux.md.")
w("")
w("/// Parole a 32 bit delle funzioni x86 in Linux (NCAPINTS).")
w("pub const X86_NCAPINTS: usize = %d;" % NCAP)
w("/// Parole delle funzioni x86 di Linux lette direttamente da CPUID: (parola, foglia, sotto-foglia, registro 0=eax..3=edx).")
w("pub const X86_WORDS: &[(u8, u32, u8, u8)] = &[")
for i, leaf, sub, reg in words:
    w("    (%d, 0x%08x, %d, %d)," % (i, leaf, sub, reg))
w("];")
w("/// Funzioni x86: (parola, bit, nome, visibile in /proc/cpuinfo). Le parole senza foglia sono di Linux (sintetiche).")
w("pub const X86_FEATURES: &[(u8, u8, &str, bool)] = &[")
for word, bit, name, vis, _ in features:
    w("    (%d, %d, %s, %s)," % (word, bit, rs(name), "true" if vis else "false"))
w("];")
w("/// Bit sparsi in altre foglie: (foglia, sotto-foglia, registro, bit, parola e bit di Linux).")
w("pub const X86_SCATTERED: &[(u32, u8, u8, u8, u8, u8)] = &[")
for name, leaf, sub, reg, bit in scattered:
    if name in fmap:
        w("    (0x%08x, %d, %d, %d, %d, %d)," % (leaf, sub, reg, bit, fmap[name][0], fmap[name][1]))
w("];")
w("/// Dipendenze: la prima funzione richiede la seconda ((parola, bit), (parola, bit)).")
w("pub const X86_DEPS: &[((u8, u8), (u8, u8))] = &[")
for (a, b) in deps:
    w("    ((%d, %d), (%d, %d))," % (a[0], a[1], b[0], b[1]))
w("];")
w("/// Difetti noti delle CPU x86 che Linux tratta (nome, descrizione).")
w("pub const X86_BUGS: &[(&str, &str)] = &[")
for _, name, desc in sorted(bugs):
    w("    (%s, %s)," % (rs(name), rs(desc)))
w("];")
w("/// Produttori x86: (stringa CPUID foglia 0, nome).")
w("pub const X86_VENDORS: &[(&str, &str)] = &[")
for ident, name, _ in vendors:
    w("    (%s, %s)," % (rs(ident), rs(name)))
w("];")
w("/// Modelli Intel: (famiglia, modello, nome Linux, nomi dei core o piattaforme).")
w("pub const INTEL_MODELS: &[(u8, u8, &str, &str)] = &[")
for fam, mod, name, desc in intel:
    w("    (%d, 0x%02x, %s, %s)," % (fam, mod, rs(name), rs(desc)))
w("];")
w("/// Generazioni Zen di AMD (e Hygon Dhyana, famiglia 0x18 = Zen 1): (famiglia, modello da, a, Zen n).")
w("pub const AMD_ZEN: &[(u8, u8, u8, u8)] = &[")
for z in zen:
    w("    (0x%02x, 0x%02x, 0x%02x, %d)," % z)
w("];")
w("/// Produttori ARM (MIDR bit 31:24).")
w("pub const ARM_IMPLEMENTERS: &[(u8, &str)] = &[")
for k, v in sorted(imps.items(), key=lambda x: x[1]):
    w("    (0x%02x, %s)," % (v, rs(IMP_NAME.get(k, k.title()))))
w("];")
w("/// Core ARM: (produttore, parte MIDR bit 15:4, nome).")
w("pub const ARM_PARTS: &[(u8, u16, &str)] = &[")
for imp, part, name, _ in parts:
    w("    (0x%02x, 0x%03x, %s)," % (imp, part, rs(name.replace("_", "-"))))
w("];")
w("/// Registri ID di ARM64 usati dalle hwcap, con la codifica (op0, op1, CRn, CRm, op2).")
w("pub const ARM64_IDREGS: &[(&str, [u8; 5])] = &[")
for r in idregs:
    w("    (%s, [%s])," % (rs(r), ", ".join(str(x) for x in regs[r][0])))
w("];")
w("/// Hwcap di ARM64: (indice in ARM64_IDREGS, bit basso, larghezza, con segno, valore minimo, nome, solo AArch32).")
w("pub const ARM64_HWCAPS: &[(u8, u8, u8, bool, u8, &str, bool)] = &[")
for reg, lsb, width, signed, minv, cap, compat in hw:
    w("    (%d, %d, %d, %s, %d, %s, %s)," % (idregs.index(reg), lsb, width, "true" if signed else "false", minv, rs(cap), "true" if compat else "false"))
w("];")
w("/// PowerPC: (maschera PVR, valore PVR, nome).")
w("pub const PPC_PVR: &[(u32, u32, &str)] = &[")
for mask, val, name, _ in ppc:
    w("    (0x%08x, 0x%08x, %s)," % (mask, val, rs(name)))
w("];")
w("/// LoongArch: (campo PRID, valore, nome, nota).")
w("pub const LOONGARCH_PRID: &[(&str, u32, &str, &str)] = &[")
for kind, val, name, note in loong:
    w("    (%s, 0x%06x, %s, %s)," % (rs(kind), val, rs(name), rs(note)))
w("];")
w("/// MIPS (Loongson e altri): (campo PRID, valore, nome).")
w("pub const MIPS_PRID: &[(&str, u32, &str)] = &[")
for kind, val, name in mips:
    w("    (%s, 0x%06x, %s)," % (rs(kind), val, rs(name)))
w("];")
w("/// RISC-V: produttori (mvendorid) ed estensioni ISA note a Linux.")
w("pub const RISCV_VENDORS: &[(u32, &str)] = &[")
for v, n in rv_vend:
    w("    (0x%03x, %s)," % (v, rs(n)))
w("];")
w("pub const RISCV_EXTENSIONS: &[&str] = &[" + ", ".join(rs(e) for e in rv_ext) + "];")
w("/// Apple (XNU): famiglie CPUFAMILY_* (valore di hw.cpufamily).")
w("pub const APPLE_FAMILIES: &[(u32, &str)] = &[")
for kind, v, n in apple_fam:
    w("    (0x%08x, %s)," % (v, rs(kind + " " + n.replace("_", "/"))))
w("];")
w("/// Apple (XNU): parti MIDR dei core Apple (produttore 0x61): (parte, nome, chip, classe P/E o ?).")
w("pub const APPLE_PARTS: &[(u16, &str, &str, char)] = &[")
for v, n, c in apple_parts:
    k = "E" if "e-Core" in c else "P" if "p-Core" in c else "?"
    w("    (0x%03x, %s, %s, '%s')," % (v, rs(n), rs(c.replace(" e-Core", "").replace(" p-Core", "")), k))
w("];")
w("/// Driver di frequenza e riposo di Linux per i SoC con device tree: (compatible, driver).")
w("pub const DT_CPU_DRIVERS: &[(&str, &str)] = &[")
for name, lic, compat, _, _ in drivers:
    for c in compat:
        w("    (%s, %s)," % (rs(c), rs(name)))
w("];")
w("/// Firme CPUID (foglia 1, eax) con un microcode Intel in Ubuntu 26.10, e revisione.")
w("pub const INTEL_UCODE: &[(u32, u32)] = &[")
for s, r in ucode_intel:
    w("    (0x%05x, 0x%x)," % (s, r))
w("];")
w("/// Firme CPUID con un microcode AMD (anche Hygon non è incluso: AMD solo), e patch.")
w("pub const AMD_UCODE: &[(u32, u32)] = &[")
for c, p in ucode_amd:
    w("    (0x%06x, 0x%08x)," % (c, p))
w("];")
os.makedirs(os.path.join(repo, "cpu/src"), exist_ok=True)
open(os.path.join(repo, "cpu/src/catalog_gen.rs"), "w").write("\n".join(out) + "\n")

with open(os.path.join(repo, "docs/cpu-linux.tsv"), "w") as t:
    t.write("arch\tproduttore\tid\tnome\tnote\tfonte\n")
    for ident, name, f in vendors:
        t.write("x86\t%s\t%s\t%s\t\tarch/x86/kernel/cpu/%s\n" % (name, ident, name, f))
    for fam, mod, name, desc in intel:
        t.write("x86\tIntel\tfam %d mod 0x%02x\t%s\t%s\tintel-family.h\n" % (fam, mod, name, desc))
    for fam, lo, hi, g in zen:
        t.write("x86\tAMD\tfam 0x%02x mod 0x%02x-0x%02x\tZen %d\t\tamd.c\n" % (fam, lo, hi, g))
    inv = {v: k for k, v in imps.items()}
    for imp, part, name, src in parts:
        t.write("arm\t%s\t0x%02x:0x%03x\t%s\t\t%s cputype.h\n" % (IMP_NAME.get(inv.get(imp, ""), hex(imp)), imp, part, name, src))
    for v, n, c in apple_parts:
        t.write("arm64\tApple\t0x61:0x%03x\t%s\t%s\txnu osfmk/arm/cpuid.h\n" % (v, n, c))
    for kind, v, n in apple_fam:
        t.write("%s\tApple\tCPUFAMILY 0x%08x\t%s\t\txnu osfmk/mach/machine.h\n" % (kind.lower(), v, n))
    for mask, val, name, f in ppc:
        t.write("powerpc\t\tPVR 0x%08x/0x%08x\t%s\t\t%s\n" % (val, mask, name, f))
    for kind, val, name, note in loong:
        t.write("loongarch\tLoongson\t%s 0x%06x\t%s\t%s\tloongarch cpu.h\n" % (kind, val, name, note))
    for kind, val, name in mips:
        t.write("mips\t\t%s 0x%06x\t%s\t\tmips cpu.h\n" % (kind, val, name))
    for v, n in rv_vend:
        t.write("riscv\t%s\tmvendorid 0x%03x\t%s\t\tvendorid_list.h\n" % (n.title(), v, n))
with open(os.path.join(repo, "docs/cpu-driver-linux.tsv"), "w") as t:
    t.write("driver\tlicenza\tcompatible (device tree)\tCPU x86\tACPI\n")
    for name, lic, compat, x86, acpi in drivers:
        t.write("%s\t%s\t%s\t%s\t%s\n" % (name, lic, " ".join(compat), " ".join(x86), " ".join(acpi)))
with open(os.path.join(repo, "docs/cpu-distro-config.tsv"), "w") as t:
    t.write("distribuzione\tarch\t" + "\t".join(k[7:] for k in KEYS) + "\terrata ARM attivi\n")
    for dname, arch, vals, errata in cfgrows:
        t.write("%s\t%s\t%s\t%d\n" % (dname, arch, "\t".join(vals), errata))

print("x86: %d funzioni (%d parole CPUID, %d sparse), %d difetti, %d produttori, %d modelli Intel, %d intervalli Zen" % (len(features), len(words), len(scattered), len(bugs), len(vendors), len(intel), len(zen)))
print("ARM: %d produttori, %d core, %d hwcap su %d registri ID" % (len(imps), len(parts), len(hw), len(idregs)))
print("PowerPC %d, LoongArch %d, MIPS %d, RISC-V %d produttori e %d estensioni" % (len(ppc), len(loong), len(mips), len(rv_vend), len(rv_ext)))
print("Apple (XNU): %d famiglie, %d parti" % (len(apple_fam), len(apple_parts)))
print("driver: %d (cpufreq/cpuidle); microcode: %d firme Intel, %d AMD; config: %d kernel" % (len(drivers), len(ucode_intel), len(ucode_amd), len(cfgrows)))
