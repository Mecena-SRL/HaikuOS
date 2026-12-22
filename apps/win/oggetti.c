// Prova di COM, GDI+, versioni e impronte (apps/hcrt/src/{ole,ver,hash}.rs, apps/huser/src/plus.rs). In `apps/bin`:
// x86_64-w64-mingw32-windres ../win/oggetti.rc /tmp/r.o && x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o win-oggetti-x86_64.exe ../win/oggetti.c /tmp/r.o
// -lole32 -loleaut32 -luuid -lgdiplus -lversion -lbcrypt -lcrypt32 -lgdi32
#include <stdio.h>
#include <windows.h>
#include <ole2.h>
#include <bcrypt.h>
#include <wincrypt.h>

// `gdiplus.h` è solo per C++.
typedef struct { UINT w, h; INT passo; INT forma; BYTE *px; UINT_PTR altro; } Dati;
typedef struct { INT x, y, w, h; } Zona;
#define ARGB32 0x26200A
int WINAPI GdiplusStartup(ULONG_PTR *, const void *, void *);
int WINAPI GdipCreateBitmapFromScan0(INT, INT, INT, INT, BYTE *, void **);
int WINAPI GdipBitmapSetPixel(void *, INT, INT, UINT);
int WINAPI GdipSaveImageToStream(void *, IStream *, const CLSID *, const void *);
int WINAPI GdipCreateBitmapFromStream(IStream *, void **);
int WINAPI GdipBitmapLockBits(void *, const Zona *, UINT, INT, Dati *);
int WINAPI GdipBitmapUnlockBits(void *, Dati *);
int WINAPI GdipDisposeImage(void *);

static void esa(const char *nome, const BYTE *b, DWORD n) {
    printf("%s ", nome);
    while (n--) printf("%02x", *b++);
    puts("");
}

int main(void) {
    // Un PNG scritto in un flusso in memoria e riletto.
    struct { UINT v; void *f; BOOL a, b; } via = {1};
    static const CLSID png = {0x557cf406, 0x1a04, 0x11d3, {0x9a, 0x73, 0, 0, 0xf8, 0x1e, 0xf3, 0x2e}};
    ULONG_PTR g;
    void *i = 0, *j = 0;
    IStream *s = 0;
    STATSTG st;
    Dati d = {0};
    int e = GdiplusStartup(&g, &via, 0) | GdipCreateBitmapFromScan0(4, 3, 0, ARGB32, 0, &i) | GdipBitmapSetPixel(i, 2, 1, 0xFF112233);
    e |= CreateStreamOnHGlobal(0, TRUE, &s) | GdipSaveImageToStream(i, s, &png, 0);
    LARGE_INTEGER zero = {0};
    e |= s->lpVtbl->Stat(s, &st, STATFLAG_NONAME) | s->lpVtbl->Seek(s, zero, STREAM_SEEK_SET, 0) | GdipCreateBitmapFromStream(s, &j);
    e |= GdipBitmapLockBits(j, &(Zona){1, 1, 2, 2}, 1, ARGB32, &d);
    printf("immagine %d: %ux%u, %08x %08x, %d\n", e, d.w, d.h, ((UINT *)d.px)[0], ((UINT *)d.px)[1], st.cbSize.QuadPart > 60);
    printf("chiusa %d %d %d, resta %lu\n", GdipBitmapUnlockBits(j, &d), GdipDisposeImage(j), GdipDisposeImage(i), s->lpVtbl->Release(s));

    // Una tabella di testi, e valori che cambiano tipo.
    SAFEARRAYBOUND b[2] = {{2, 0}, {3, 1}};
    SAFEARRAY *a = SafeArrayCreate(VT_BSTR, 2, b);
    LONG dove[2] = {1, 3}, su = 0;
    BSTR t = SysAllocString(L"qui"), u = 0;
    HRESULT r = SafeArrayPutElement(a, dove, t);
    SysFreeString(t);
    SafeArrayGetElement(a, dove, &u);
    SafeArrayGetUBound(a, 2, &su);
    dove[1] = 4;
    printf("tabella %lx %u fino a %ld: %ls, fuori %lx, ", r, SafeArrayGetDim(a), su, u, SafeArrayGetElement(a, dove, &t));
    SysFreeString(u);
    printf("via %lx\n", SafeArrayDestroy(a));
    VARIANT v, w;
    VariantInit(&v), VariantInit(&w);
    v.vt = VT_BSTR, v.bstrVal = SysAllocString(L"42");
    r = VariantChangeType(&w, &v, 0, VT_I4);
    printf("numero %lx %d %ld, ", r, w.vt, w.lVal);
    w.lVal = -7;
    r = VariantChangeType(&v, &w, 0, VT_BSTR);
    printf("testo %lx %ls, ", r, v.bstrVal);
    VariantClear(&v);
    v.vt = VT_BSTR, v.bstrVal = SysAllocString(L"boh");
    printf("no %d\n", VariantChangeType(&w, &v, 0, VT_I4) < 0);
    VariantClear(&v);

    // La versione scritta nel programma.
    WCHAR io[260], *nome = 0;
    VS_FIXEDFILEINFO *f = 0;
    UINT n = 0;
    GetModuleFileNameW(0, io, 260);
    DWORD quanto = GetFileVersionInfoSizeW(io, 0);
    void *carta = malloc(quanto);
    BOOL ok = GetFileVersionInfoW(io, 0, quanto, carta) && VerQueryValueW(carta, L"\\", (void **)&f, &n);
    ok &= VerQueryValueW(carta, L"\\StringFileInfo\\041004b0\\ProductName", (void **)&nome, &n);
    printf("versione %d %lx.%lx %ls, manca %d\n", ok, f->dwFileVersionMS, f->dwFileVersionLS, nome, VerQueryValueW(carta, L"\\StringFileInfo\\041004b0\\Altro", (void **)&nome, &n));

    // Impronte.
    BYTE h[64];
    char c[64];
    DWORD k = sizeof c;
    BCRYPT_ALG_HANDLE alg;
    BCRYPT_HASH_HANDLE bh;
    BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, 0, 0);
    BCryptCreateHash(alg, &bh, 0, 0, 0, 0, 0);
    BCryptHashData(bh, (BYTE *)"ab", 2, 0), BCryptHashData(bh, (BYTE *)"c", 1, 0);
    BCryptFinishHash(bh, h, 32, 0);
    esa("sha256", h, 32);
    HCRYPTPROV p;
    HCRYPTHASH ch;
    CryptAcquireContextW(&p, 0, 0, PROV_RSA_FULL, CRYPT_VERIFYCONTEXT);
    CryptCreateHash(p, CALG_MD5, 0, 0, &ch);
    CryptHashData(ch, (BYTE *)"abc", 3, 0);
    n = 64;
    CryptGetHashParam(ch, HP_HASHVAL, h, (DWORD *)&n, 0);
    esa("md5", h, n);
    CryptBinaryToStringA((BYTE *)"ciao!", 5, CRYPT_STRING_BASE64 | CRYPT_STRING_NOCRLF, c, &k);
    printf("base64 %s\n", c);

    // Un puntatore fatto dal programma, e quello che se ne sa.
    static const BYTE bit[8];
    ICONINFO q = {FALSE, 3, 5, CreateBitmap(4, 8, 1, 1, bit), 0}, z = {TRUE};
    BITMAP m = {0};
    HICON x = CreateIconIndirect(&q);
    ok = GetIconInfo(x, &z);
    GetObjectW(z.hbmMask, sizeof m, &m);
    printf("puntatore %d %d %lu,%lu %ldx%ld\n", ok, z.fIcon, z.xHotspot, z.yHotspot, m.bmWidth, m.bmHeight / (z.hbmColor ? 1 : 2));
    return 0;
}
