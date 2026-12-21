# CPU: sorgenti studiati (Linux, fork, XNU, distribuzioni)

> Legato a [cpu-microkernel.md](cpu-microkernel.md) e a [linux-sources.md](linux-sources.md).

Il catalogo delle CPU (`cpu/src/catalog_gen.rs`) e le tabelle `docs/cpu-linux.tsv`, `docs/cpu-driver-linux.tsv`, `docs/cpu-distro-config.tsv` sono **generati** da `tools/linux-cpu-catalog.py`. **Nessun file dei sorgenti è nel repo**: si scaricano di nuovo e si rigenera.

```
LINUX_TAG=v7.4 FORKS="openEuler OLK-6.6=<dir>,OpenHarmony 5.10=<dir>,Android android17-6.18=<dir>,Valve 7.3=<dir>,Asahi=<dir>" \
  python3 tools/linux-cpu-catalog.py <linux> <xnu> <cartella-distro> .
```

## Regola delle licenze

Linux e i suoi fork sono GPL-2.0, XNU è APSL 2.0: **non si copia codice**. Si prendono solo fatti, che sono l'interfaccia dell'hardware o del firmware: numeri di produttore e di modello, nomi, posizioni dei bit CPUID e dei campi dei registri ID, dipendenze tra funzioni, formati delle intestazioni dei microcode, nomi delle proprietà del device tree. Il codice di HaikuOS è scritto da zero in Rust; ogni riga del catalogo dice da quale file viene. I driver chiusi e i microcode (firmware dei produttori) sono stati letti solo per le intestazioni (firma, data, revisione): nessun binario è nel repo.

## Sorgenti (21/12/2026)

| Sorgente | Dove | Versione | Licenza |
|---|---|---|---|
| Linux | github.com/torvalds/linux | tag `v7.4` (87b69755cfd3) | GPL-2.0 |
| Valve (Steam Deck) | github.com/evlaV/linux-integration | `7.3/integration`, 7.3.9-valve2 (e9757ae6f5c4) | GPL-2.0 |
| Android (GKI) | github.com/aosp-mirror/kernel_common | `android17-6.18` (1afe39edbe66) | GPL-2.0 |
| Huawei / openEuler | github.com/openeuler-mirror/kernel | `OLK-6.6` (a9cf5b58ae54) | GPL-2.0 |
| Huawei / OpenHarmony | github.com/openharmony/kernel_linux_5.10 | `master` (2d4c72dffe4a) | GPL-2.0 |
| Apple Silicon (Asahi) | github.com/AsahiLinux/linux | asahi-7.3.9-1 (8488d50bbc52) | GPL-2.0 |
| Apple XNU | github.com/apple-oss-distributions/xnu | f6217f891ac0 | APSL 2.0 |
| Ubuntu 26.10 | archive/ports.ubuntu.com | `linux-modules-7.3.0-15-generic` amd64, arm64, armhf (config dei kernel); `intel-microcode 3.20260227.1ubuntu1`, `amd64-microcode 3.20251202.1ubuntu2` | GPL-2.0 / firmware chiuso |
| Alpine edge | github.com/alpinelinux/aports | `main/linux-lts` 7.3.10 (1144212c8623): x86, x86_64, armv7, aarch64, ppc64le, loongarch64, riscv64, s390x | GPL-2.0 |
| Asahi Linux | github.com/AsahiLinux/PKGBUILDs | `linux-asahi` 7.3.9 (941a4daa72d0) | GPL-2.0 |

SHA-256 dei pacchetti Ubuntu: `linux-modules` amd64 `b92425ea…08cd`, arm64 `6ef41685…3fc63`, armhf `b7637a2f…345f`; `intel-microcode` `7e9cc1e2…2b11`; `amd64-microcode` `1880a63d…716b`. Le immagini ISO intere non sono state scaricate: per le CPU contano kernel, config e microcode, che sono gli stessi pacchetti dell'ISO. I server di Debian, Fedora e Arch ARM non sono raggiungibili dall'ambiente di lavoro; Alpine e Asahi coprono le stesse architetture da GitHub.

## File letti di Linux v7.4

- x86: `arch/x86/include/asm/cpufeatures.h` (parole e bit), `cpufeature.h` (`enum cpuid_leafs`), `kernel/cpu/scattered.c` (funzioni sparse), `kernel/cpu/cpuid-deps.c` (dipendenze), `intel-family.h` (`IFM`), `kernel/cpu/amd.c`, `hygon.c`, `zhaoxin.c`, `centaur.c` (Zen e produttori), `kernel/cpu/topology*.c` (foglie 0x1F/0xB), `kernel/cpu/microcode/` (formati Intel e AMD).
- ARM: `arch/arm64/include/asm/cputype.h`, `arch/arm/include/asm/cputype.h`, `arch/arm64/tools/sysreg`, `arch/arm64/kernel/cpufeature.c` (`HWCAP_CAP`), `drivers/base/arch_topology.c` (`capacity-dmips-mhz`).
- Altri: `arch/powerpc/kernel/cpu_specs*.h`, `arch/loongarch/include/asm/cpu.h`, `arch/mips/include/asm/cpu.h`, `arch/riscv/include/asm/vendorid_list.h` e `kernel/cpufeature.c`.
- Driver: `drivers/cpufreq/`, `drivers/cpuidle/`, `drivers/idle/intel_idle.c` (compatible del device tree e ID ACPI, in `docs/cpu-driver-linux.tsv`).

## Cosa si è preso dai fork (idee, non codice)

- **Valve 7.3**: sched_ext acceso, modifiche al boost di `amd-pstate`; erratum Hygon 1386 (XSAVES) legato alla revisione del microcode → in HaikuOS la firma del microcode è nel catalogo per questi controlli.
- **Android 6.18**: 77 punti di aggancio dello scheduler per i produttori (`include/trace/hooks/sched.h`), tempi per frequenza (`cpufreq_times`), regolazioni di PELT. In HaikuOS il governatore è nel microkernel del pacchetto e l'aggancio è il canale.
- **openEuler OLK-6.6 (Huawei)**: architettura `sw_64` (Sunway), `soft_domain` (domini di cache per gruppi di lavori), `prefer_numa`, `smt_qos`/`vip_smt` (fratelli SMT liberi per i lavori importanti), MPAM, microcode Zhaoxin, parti HiSilicon (TSV110) e Phytium. Ripresi: gruppi nello stesso cluster, penalità del fratello SMT occupato.
- **OpenHarmony 5.10**: WALT, gruppi legati ai fotogrammi (RTG), `core_ctl` (parcheggio dei core) → `CpuMk::tick` parcheggia sotto il 25% e risveglia sopra il 70%.
- **XNU**: scheduler Clutch/Edge: cluster preferito, lavori "ospiti" (foreign) che tornano a casa per primi, carico cumulativo per cluster → `Federation::balance`. `CPUFAMILY_*` e `CPU_PART_*` di Apple con la classe P/E.
- **Asahi**: kernel con pagine da 16 KB su Apple Silicon (in `docs/cpu-distro-config.tsv`).

## Config delle distribuzioni (`docs/cpu-distro-config.tsv`)

Una riga per kernel, una colonna per opzione: CPU massime, SMT, MC, CLUSTER, NUMA, sched_ext, HZ, produttori x86 abilitati (Intel, AMD, Hygon, Centaur, Zhaoxin), driver di frequenza (intel_pstate, amd-pstate, SCMI, Apple, Qualcomm, MediaTek), piattaforme ARM (Apple, Qualcomm, MediaTek, HiSilicon, Phytium, Rockchip, Allwinner, Broadcom), dimensione delle pagine ARM64, errata ARM attivi. Ubuntu 26.10 amd64 arriva a 8192 CPU, arm64 a 512 con 35 errata; Asahi a 64 CPU con pagine da 16 KB. Le config di Alpine sono a pezzi (comune + architettura): un `-` lì vuol dire "non nel pezzo letto", non "spento".
