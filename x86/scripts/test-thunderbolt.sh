#!/usr/bin/env bash
# Thunderbolt sui PC (docs/thunderbolt-usb4.md §5): il driver vero nel kernel vero, con un controller finto.
# QEMU non ne ha uno: i suoi registri sono memoria condivisa (`ivshmem`), e il firmware è lo script qui sotto,
# che legge gli anelli dalla RAM della macchina. L'SSD si inserisce davvero, ma solo dopo il permesso:
#  a) con l'IOMMU: avviso, permesso, SSD in Dischi, poi staccato; sospensione S3, e tutto di nuovo;
#  b) senza IOMMU: il permesso non parte e il firmware non riceve niente.
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
mkdir -p build
KERNEL_FEATURES="iommu tbolt-test" bash scripts/build.sh >build/tbolt-build.log 2>&1 || { tail -30 build/tbolt-build.log; exit 1; }
[ -s build/tbolt.img ] || truncate -s 16M build/tbolt.img
run() { # $1 = nome, il resto = opzioni di QEMU
  local n=$1 B=build/tbolt-$1; shift
  rm -f $B.log $B.sock $B.fw $B.ram
  python3 -c 'import sys,struct; b=bytearray(1<<20); struct.pack_into("<I",b,0x39944,0x80000001); struct.pack_into("<I",b,0x3990C,3<<8); open(sys.argv[1],"wb").write(b)' $B.regs
  timeout 150 qemu-system-x86_64 -machine q35,memory-backend=ram -smp 2 -m 512M -snapshot "$@" \
    -object memory-backend-file,id=ram,size=512M,mem-path=$B.ram,share=on \
    -object memory-backend-file,id=tb,size=1M,mem-path=$B.regs,share=on -device ivshmem-plain,memdev=tb \
    -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off -device pcie-root-port,id=rp1,chassis=1,slot=1 \
    -drive file=build/haikuos.img,format=raw,if=none,id=d0 -device ide-hd,drive=d0,bus=ide.0 \
    -blockdev driver=file,node-name=nf,filename=build/tbolt.img,read-only=on -blockdev driver=raw,node-name=nv,file=nf,read-only=on \
    -vga none -device VGA,vgamem_mb=64 -display none -no-reboot -serial file:$B.log -qmp unix:$B.sock,server=on,wait=off >/dev/null 2>$B.err &
  local q=$!
  python3 - $B $n <<'PY'
import json, mmap, socket, struct, sys, time
B, name = sys.argv[1:]
for _ in range(100):
    try: s = socket.socket(socket.AF_UNIX); s.connect(B + ".sock"); break
    except OSError: time.sleep(0.1)
f = s.makefile("rw"); f.readline()
def qmp(c, **a):
    f.write(json.dumps({"execute": c, "arguments": a}) + "\n"); f.flush()
    while True:
        r = json.loads(f.readline())
        if "event" in r: continue
        if "error" in r: print("QMP", c, r["error"]["desc"])
        return r.get("return")
qmp("qmp_capabilities")
fw = open(B + ".fw", "w")
rf, mf = open(B + ".regs", "r+b"), open(B + ".ram", "r+b")
R, M = mmap.mmap(rf.fileno(), 1 << 20), mmap.mmap(mf.fileno(), 512 << 20)
r = lambda a: struct.unpack_from("<I", R, a)[0]
q = lambda a: struct.unpack_from("<Q", R, a)[0]
tab = []
for i in range(256):
    for _ in range(8): i = i >> 1 ^ (0x82F63B78 if i & 1 else 0)
    tab.append(i)
def crc(b):
    c = 0xFFFFFFFF
    for x in b: c = tab[(c ^ x) & 255] ^ c >> 8
    return c ^ 0xFFFFFFFF
tx = rx = 0
def say(kind, words):
    global rx
    d = q(0x8000) + 16 * rx
    m = b"".join(struct.pack(">I", w) for w in words); m += struct.pack(">I", crc(m))
    at = struct.unpack_from("<Q", M, d)[0]
    M[at:at + len(m)] = m
    struct.pack_into("<I", M, d + 8, len(m) | kind << 12 | 2 << 20)
    rx = (rx + 1) % 8
def hear():
    global tx, rx
    if not r(0x19800) >> 31: tx = rx = 0 # anelli spenti: alla riaccensione si riparte dal primo posto
    if tx == r(8) >> 16 or not r(0x19800) >> 31: return None
    d = q(0) + 16 * tx
    at, info = struct.unpack_from("<QI", M, d)
    m = M[at:at + (info & 0xFFF)]
    assert crc(m[:-4]) == struct.unpack(">I", m[-4:])[0] and info >> 12 & 15 == 11
    tx = (tx + 1) % 8
    return list(struct.unpack(f">{len(m) // 4 - 1}I", m[:-4]))
def log(): return open(B + ".log", errors="replace").read()
UUID = [0x11, 0x22, 0x33, 0x44]
names = b"\x07\x01Acme\0\x0a\x02SSD X5\0" + bytes(7)
names = list(struct.unpack(f"<{len(names) // 4}I", names[:len(names) // 4 * 4]))
end, giro, plugged, slept = time.time() + 120, 1, False, 0
while time.time() < end:
    w = hear()
    if w:
        print("firmware riceve", w, file=fw, flush=True)
        if w[0] == 3:
            say(12, [3 | 1 << 24, 1 << 16, 0, 0])
            say(10, [3 | 1 << 11] + UUID + [0, 1, 7] + names)
        elif w[0] == 4 and w[1:] == UUID + [0, 1, 7]:
            say(12, w)
            qmp("device_add", driver="nvme", id="ext0", serial="esterno", drive="nv", bus="rp1")
            plugged = True
    t = log()
    if "[PANIC]" in t or name == "senza" and "consenti Err" in t: time.sleep(1); break
    if plugged and t.count("[ok] disco esterno") == giro and t.count("Aperto") == giro:
        qmp("device_del", id="ext0"); plugged = False; giro += 1
        while open(B + ".log", errors="replace").read().count("slot vuoto") < giro - 1 and time.time() < end: time.sleep(0.05)
        say(10, [4, 0, 1])
    if giro == 2 and not slept and qmp("query-status")["status"] == "suspended":
        time.sleep(1); qmp("system_wakeup"); slept = 1
    if giro == 3 and t.count("elenco Ok([])") == 2: break
    time.sleep(0.002)
w = hear()
if w: print("firmware riceve", w, file=fw)
fw.close(); qmp("quit")
PY
  kill $q 2>/dev/null; wait $q
  rm -f $B.ram
  echo "--- $n ---"; grep -aE "Thunderbolt|tbolt-test|IOMMU:|esterno|slot vuoto|PANIC" $B.log; cat $B.fw
}
fail=0
check() { if grep -qaF -- "$2" "$1"; then echo "OK    $2"; else echo "FALLITO $2"; fail=1; fi; }
never() { if grep -qaE -- "$2" "$1"; then echo "FALLITO c'è: $2"; fail=1; else echo "OK    manca $2"; fi; }
run con -device intel-iommu &
run senza &
wait
L=build/tbolt-con
check $L.log "Thunderbolt: firmware pronto, livello Ask"
check $L.log "avviso Acme SSD X5: se ti fidi"
check $L.log "consenti Ok(())"
check $L.fw "firmware riceve [4, 17, 34, 51, 68, 0, 1, 7]"
check $L.log '("Acme SSD X5", Aperto)'
check $L.log "[ok] disco esterno"
check $L.log "slot vuoto"
check $L.log "[tbolt-test] risveglio"
check $L.log "finestra ECAM riaccesa dopo S3"
sed '1,/tbolt-test\] risveglio/d' $L.log >$L-dopo.log
check $L-dopo.log "consenti Ok(())"
check $L-dopo.log '("Acme SSD X5", Aperto)'
check $L-dopo.log "[ok] disco esterno"
check $L.log "elenco Ok([])"
never $L.log "PANIC|ECCEZIONE\]|ancora in uso"
L=build/tbolt-senza
check $L.log "avviso Acme SSD X5: se ti fidi"
check $L.log 'consenti Err("serve la protezione DMA'
never $L.fw "riceve \[4"
never $L.log "PANIC|ECCEZIONE\]|disco esterno"
exit $fail
