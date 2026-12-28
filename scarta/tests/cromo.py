"""I programmi di installazione fatti come quelli di Chrome e di Edge, che chiude lo stesso archivio altre due volte: `python3 cromo.py`,
da questa cartella. Servono 7z, wixl e mingw."""
import io, lzma, os, struct, subprocess, tarfile, tempfile

D = tempfile.mkdtemp() + "/"
va = lambda *a: subprocess.run(a, check=True, cwd=D, stdout=subprocess.DEVNULL)
leggi = lambda n: open(D + n, "rb").read()


def bcj2(d):
    """I salti di un programma come posti fissi, in due pezzi a parte; nel quarto, se ognuno è stato spostato."""
    pezzi, p, i, prima = [bytearray(), bytearray(), bytearray()], [1024] * 258, 0, 0
    basso, largo, r = 0, 0xFFFFFFFF, bytearray(1)
    def riporto():
        k = len(r) - 1
        while r[k] == 255: r[k] = 0; k -= 1
        r[k] += 1
    while i < len(d):
        x = d[i]; i += 1
        pezzi[0].append(x)
        if x & 0xFE != 0xE8 and not (prima == 0x0F and x & 0xF0 == 0x80) or i == len(d):
            prima = x
            continue
        k = prima if x == 0xE8 else 256 if x == 0xE9 else 257
        si = i + 4 <= len(d) and d[i + 3] in (0, 255)
        taglio = (largo >> 11) * p[k]
        if si: basso += taglio; largo -= taglio; p[k] -= p[k] >> 5
        else: largo = taglio; p[k] += 2048 - p[k] >> 5
        if basso >> 32: riporto(); basso &= 0xFFFFFFFF
        while largo < 1 << 24: r.append(basso >> 24); basso = basso << 8 & 0xFFFFFFFF; largo <<= 8
        prima = x
        if si:
            i += 4
            pezzi[1 + (x != 0xE8)] += (int.from_bytes(d[i - 4:i], "little") + i & 0xFFFFFFFF).to_bytes(4, "big")
            prima = d[i - 1]
    return [*pezzi, r + basso.to_bytes(4, "big")]


def programma(nome, tipo, id, dati):
    open(D + "dati", "wb").write(dati)
    open(D + "a.rc", "w").write(f'''{id} {tipo} "dati"
1 VERSIONINFO FILEVERSION 1,2,3,4 PRODUCTVERSION 1,2,3,4 {{ BLOCK "StringFileInfo" {{ BLOCK "041004b0" {{
VALUE "ProductName", "Prova Uno" VALUE "ProductVersion", "1.2.3.4" }} }} BLOCK "VarFileInfo" {{ VALUE "Translation", 0x410, 1200 }} }}''')
    va("x86_64-w64-mingw32-windres", "a.rc", "a.o")
    va("x86_64-w64-mingw32-ld", "-s", "--subsystem", "windows", "-e", "0", "a.o", "-o", nome)


for d in ("bin", "dati"): os.makedirs(D + "Chrome-bin/" + d)
for n in ("finestra.exe", "bin/ciao.exe"): open(D + "Chrome-bin/" + n, "wb").write(open("../../apps/bin/win-ciao-x86_64.exe", "rb").read())
for n in ("System.txt", "dati/Appunti.txt", "mia.dll"): open(D + "Chrome-bin/" + n, "wb").write(open("prova.wxs", "rb").read())

# Come Chrome: un archivio di sole copie dentro a uno col filtro dei programmi.
va("7z", "a", "-mx=0", "chrome.7z", "Chrome-bin")
va("7z", "a", "-mf=off", "-m0=BCJ2", "-m1=LZMA:d20", "-m2=LZMA:d16", "-m3=LZMA:d16", "-mb0:1", "-mb0s1:2", "-mb0s2:3", "-mhc=off", "chiuso.7z", "chrome.7z")
programma("prova-cromo.exe", "B7", "CHROME.PACKED.7Z", leggi("chiuso.7z"))

# Come Edge: qui l'archivio è LZMA2; il suo setup sta in un tar, chiuso in quello che tiene aggiornato Edge, chiuso in un `.msi`.
va("7z", "a", "-m0=LZMA2", "-mf=off", "edge.7z", "Chrome-bin")
programma("dentro.exe", "B7", "MSEDGE.PACKED.7Z", leggi("edge.7z"))
t = io.BytesIO()
with tarfile.open(fileobj=t, mode="w", format=tarfile.USTAR_FORMAT) as f:
    f.add("prova.wxs", "leggimi.txt")
    f.add(D + "dentro.exe", "MicrosoftEdge_X64.exe")
p = bcj2(t.getvalue())
b = struct.pack("<5I", len(t.getvalue()), *map(len, p)) + b"".join(p)
c = lzma.compress(b, lzma.FORMAT_ALONE)
programma("aggiorna.exe", "B", "102", c[:5] + struct.pack("<Q", len(b)) + c[13:])
open(D + "a.wxs", "w").write('''<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
<Product Name="Prova Uno" Id="6A7F3C0E-3B0B-4F7E-9A53-0E3B7C1D2A20" UpgradeCode="6A7F3C0E-3B0B-4F7E-9A53-0E3B7C1D2A21" Language="1040" Version="7.7.7" Manufacturer="Noi">
<Package InstallerVersion="200"/><Binary Id="Dentro" SourceFile="aggiorna.exe"/></Product></Wix>''')
va("wixl", "a.wxs", "-o", "prova-edge.msi")
for n in ("prova-cromo.exe", "prova-edge.msi"): open(n, "wb").write(leggi(n))
