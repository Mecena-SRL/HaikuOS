#!/usr/bin/python3.12
# Fa `prova.msixbundle`: un gruppo con un'app a 64 bit, una per ARM e un pacchetto di lingua, come li fa `makeappx`. Il registro lo
# scrive hivex (apt install python3-hivex). Uso: python3.12 msix.py (da questa cartella).
import hivex, io, struct, zipfile

def vuoto():
    # La radice, e dopo di lei i permessi (`sk`), che le chiavi nuove prendono da lì.
    nk = struct.pack("<2sHQ15IHH", b"nk", 0x2C, 0, 0, 0xFFFFFFFF, 0, 0, 0xFFFFFFFF, 0xFFFFFFFF, 0, 0xFFFFFFFF, 0x20 + 96, 0xFFFFFFFF, 0, 0, 0, 0, 0, 4, 0) + b"ROOT"
    nk = nk.ljust(92, b"\0") + struct.pack("<i2sHIIII", -48, b"sk", 0, 0x20 + 96, 0x20 + 96, 1, 20) + struct.pack("<BBH4I", 1, 0, 0x8000, 0, 0, 0, 0).ljust(24, b"\0")
    bin_ = b"hbin" + struct.pack("<II", 0, 0x1000) + bytes(20)
    resto = 0x1000 - 32 - 4 - len(nk)
    bin_ += struct.pack("<i", -96) + nk + struct.pack("<i", resto) + bytes(resto - 4)
    h = struct.pack("<4sIIQIIIIIII", b"regf", 1, 1, 0, 1, 3, 0, 1, 0x20, 0x1000, 1).ljust(0x1FC, b"\0")
    s = 0
    for (v,) in struct.iter_unpack("<I", h): s ^= v
    return (h + struct.pack("<I", s)).ljust(0x1000, b"\0") + bin_

def registro(chiavi):
    f = "/tmp/prova-registro.dat"; open(f, "wb").write(vuoto())
    h = hivex.Hivex(f, write=True)
    for k, valori in chiavi:
        n = h.root()
        for p in k.split("\\"): n = h.node_get_child(n, p) or h.node_add_child(n, p)
        h.node_set_values(n, [{"key": a, "t": t, "value": v.encode("utf-16-le") + b"\0\0" if isinstance(v, str) else v} for a, t, v in valori])
    h.commit(None)
    return open(f, "rb").read()

ciao = open("../../apps/bin/win-finestra-x86_64.exe", "rb").read()
png = bytes.fromhex("89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c020000000b4944415478da6364f80f00010501012718e3660000000049454e44ae426082")
def manifesto(cpu): return f'''\ufeff<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities">
  <Identity Name="Haiku.Prova" Publisher="CN=Haiku" Version="1.2.3.0" ProcessorArchitecture="{cpu}" />
  <Properties><DisplayName>Prova &amp; C</DisplayName><PublisherDisplayName>Haiku</PublisherDisplayName><Logo>Assets\\Store.png</Logo></Properties>
  <Applications>
    <Application Id="App" Executable="VFS\\ProgramFilesX64\\Prova\\finestra.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="ms-resource:Nome" Square44x44Logo="Assets\\Logo.png" Square150x150Logo="Assets\\Logo.png" BackgroundColor="transparent" Description="Prova" />
      <Extensions><uap:Extension Category="windows.fileTypeAssociation"><uap:FileTypeAssociation Name="prova"><uap:SupportedFileTypes><uap:FileType>.prv</uap:FileType><uap:FileType>.PR2</uap:FileType></uap:SupportedFileTypes></uap:FileTypeAssociation></uap:Extension></Extensions>
    </Application>
  </Applications>
</Package>'''.encode()

def pacco(file, come=zipfile.ZIP_DEFLATED):
    o = io.BytesIO()
    with zipfile.ZipFile(o, "w", come) as z:
        # `makeappx` scrive tutto come se fosse più grande di 4 GB.
        for n, b in file:
            i = zipfile.ZipInfo(n); i.compress_type = come
            with z.open(i, "w", force_zip64=True) as f: f.write(b)
    return o.getvalue()

largo = b"".join(struct.pack("<H", i % 7 + 65) for i in range(10000))
app = lambda cpu, prog: pacco([
    ("AppxManifest.xml", manifesto(cpu)), ("Assets/Logo.scale-100.png", png), ("Assets/Logo.scale-200.png", png + b"\0"),
    ("VFS/ProgramFilesX64/Prova/finestra.exe", prog), ("VFS/ProgramFilesX64/Prova/due%20parole.txt", b"si"), ("VFS/AppData/Prova/scelte.ini", b"[a]"), ("dati.txt", b"qui"),
    ("Registry.dat", registro([("REGISTRY\\MACHINE\\SOFTWARE\\Prova", [("Cartella", 1, "[{ProgramFilesX64}]\\Prova"), ("Numero", 4, struct.pack("<I", 7)), ("", 1, "così 100%"), ("Lungo", 3, largo)])]
        + [(f"REGISTRY\\MACHINE\\SOFTWARE\\Prova\\n{i}", []) for i in range(60)])),
    ("User.dat", registro([("Software\\Prova\\Utente", [("Casa", 2, "[{PackageRoot}]\\dati.txt")])])),
    ("AppxBlockMap.xml", b"<BlockMap/>"), ("AppxSignature.p7x", b"PKCX")])
gruppo = b'''<?xml version="1.0"?><Bundle xmlns="http://schemas.microsoft.com/appx/2013/bundle" SchemaVersion="5.0"><Identity Name="Haiku.Prova" Publisher="CN=Haiku" Version="1.2.3.0"/><Packages>
<Package Type="application" Version="1.2.3.0" Architecture="arm64" FileName="prova_arm64.msix" Offset="1" Size="1"/>
<Package Type="application" Version="1.2.3.0" Architecture="x64" FileName="prova_x64.msix" Offset="1" Size="1"/>
<Package Type="resource" Version="1.2.3.0" ResourceId="split.language-it" FileName="prova_it.msix" Offset="1" Size="1"/></Packages></Bundle>'''
open("prova.msixbundle", "wb").write(pacco([("prova_arm64.msix", pacco([("AppxManifest.xml", manifesto("arm64"))])), ("prova_x64.msix", app("x64", ciao)), ("prova_it.msix", pacco([("resources.pri", b"x")])),
    ("AppxMetadata/AppxBundleManifest.xml", gruppo)], zipfile.ZIP_STORED))
