// Prova di DirectWrite (apps/huser/src/dwrite.rs) come lo usa chi disegna il testo da sé: famiglie, misure, punti, curve, un
// carattere preso da un file e uno portato dal programma, e chi scrive quello che manca.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-lettere-x86_64.exe apps/win/lettere.c -ldwrite -luuid
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <d2d1.h>
#include <dwrite_2.h>
#include <stdio.h>
#include <stdlib.h>

static const WCHAR *TESTO = L"Aè€";

// Chi raccoglie le curve: conta figure, dritti e curvi.
typedef struct { ID2D1SimplifiedGeometrySinkVtbl *v; int figure, dritti, curvi; float alto; } Penna;
static HRESULT WINAPI p_chi(ID2D1SimplifiedGeometrySink *p, REFIID g, void **o) { *o = p; return 0; }
static ULONG WINAPI p_uno(ID2D1SimplifiedGeometrySink *p) { return 1; }
static void WINAPI p_modo(ID2D1SimplifiedGeometrySink *p, D2D1_FILL_MODE m) {}
static void WINAPI p_segni(ID2D1SimplifiedGeometrySink *p, D2D1_PATH_SEGMENT m) {}
static void WINAPI p_apre(ID2D1SimplifiedGeometrySink *p, D2D1_POINT_2F a, D2D1_FIGURE_BEGIN b) { ((Penna *)p)->figure++; if (a.y < ((Penna *)p)->alto) ((Penna *)p)->alto = a.y; }
static void WINAPI p_dritto(ID2D1SimplifiedGeometrySink *p, const D2D1_POINT_2F *a, UINT32 n) { ((Penna *)p)->dritti += n; if (a->y < ((Penna *)p)->alto) ((Penna *)p)->alto = a->y; }
static void WINAPI p_curva(ID2D1SimplifiedGeometrySink *p, const D2D1_BEZIER_SEGMENT *a, UINT32 n) { ((Penna *)p)->curvi += n; }
static void WINAPI p_chiude(ID2D1SimplifiedGeometrySink *p, D2D1_FIGURE_END e) {}
static HRESULT WINAPI p_fine(ID2D1SimplifiedGeometrySink *p) { return 0; }
static ID2D1SimplifiedGeometrySinkVtbl PENNA = {p_chi, p_uno, p_uno, p_modo, p_segni, p_apre, p_dritto, p_curva, p_chiude, p_fine};

// Il testo da cui si chiede chi lo sa scrivere.
static HRESULT WINAPI t_chi(IDWriteTextAnalysisSource *p, REFIID g, void **o) { *o = p; return 0; }
static ULONG WINAPI t_uno(IDWriteTextAnalysisSource *p) { return 1; }
static HRESULT WINAPI t_da(IDWriteTextAnalysisSource *p, UINT32 at, const WCHAR **t, UINT32 *n) { *t = L"ab░日" + at; *n = 4 - at; return 0; }
static IDWriteTextAnalysisSourceVtbl FONTE = {t_chi, t_uno, t_uno, t_da};

// Un carattere portato dal programma: la chiave è il numero 7, i byte sono suoi.
static void *byte_suoi;
static LONG tenuti;
static HRESULT WINAPI f_pezzo(IDWriteFontFileStream *p, const void **o, UINT64 at, UINT64 n, void **k) { *o = (char *)byte_suoi + at; *k = 0; tenuti++; return 0; }
static void WINAPI f_libera(IDWriteFontFileStream *p, void *k) { tenuti--; }
static UINT64 lungo;
static HRESULT WINAPI f_lungo(IDWriteFontFileStream *p, UINT64 *n) { *n = lungo; return 0; }
static IDWriteFontFileStreamVtbl FLUSSO = {(void *)p_chi, (void *)p_uno, (void *)p_uno, f_pezzo, f_libera, f_lungo};
static IDWriteFontFileStream flusso = {&FLUSSO};
static HRESULT WINAPI l_apre(IDWriteFontFileLoader *p, const void *k, UINT32 n, IDWriteFontFileStream **o) { *o = *(int *)k == 7 && n == 4 ? &flusso : 0; return *o ? 0 : E_FAIL; }
static IDWriteFontFileLoaderVtbl CHI = {(void *)p_chi, (void *)p_uno, (void *)p_uno, l_apre};

static void nome(IDWriteLocalizedStrings *s) {
    WCHAR w[64] = L"?";
    UINT32 i, n;
    BOOL c;
    IDWriteLocalizedStrings_FindLocaleName(s, L"en-us", &i, &c);
    IDWriteLocalizedStrings_GetStringLength(s, i, &n);
    IDWriteLocalizedStrings_GetString(s, i, w, n + 1);
    printf("%ls ", w);
    IDWriteLocalizedStrings_Release(s);
}

static void disegna(IDWriteFactory *d, IDWriteFontFace *f, float px, DWRITE_RENDERING_MODE m) {
    UINT32 c[3] = {TESTO[0], TESTO[1], TESTO[2]};
    UINT16 g[3];
    IDWriteFontFace_GetGlyphIndices(f, c, 3, g);
    DWRITE_GLYPH_RUN r = {f, px, 3, g};
    IDWriteGlyphRunAnalysis *a;
    RECT q = {0};
    DWRITE_TEXTURE_TYPE t = m == DWRITE_RENDERING_MODE_ALIASED ? DWRITE_TEXTURE_ALIASED_1x1 : DWRITE_TEXTURE_CLEARTYPE_3x1;
    IDWriteFactory_CreateGlyphRunAnalysis(d, &r, 1, 0, m, DWRITE_MEASURING_MODE_NATURAL, 10, 100, &a);
    IDWriteGlyphRunAnalysis_GetAlphaTextureBounds(a, t, &q);
    int n = (q.right - q.left) * (q.bottom - q.top) * (t ? 3 : 1), pieni = 0, grigi = 0;
    BYTE *b = calloc(n, 1);
    IDWriteGlyphRunAnalysis_CreateAlphaTexture(a, t, &q, b, n);
    for (int i = 0; i < n; i++) pieni += b[i] == 255, grigi += b[i] && b[i] != 255;
    printf("riquadro %d %d, pieni %d, grigi %d\n", q.left >= 8 && q.left <= 12, q.bottom >= 98 && q.bottom <= 103, pieni > n / 12, grigi > 0);
    free(b);
    IDWriteGlyphRunAnalysis_Release(a);
}

int main(void) {
    IDWriteFactory *d;
    IDWriteFactory2 *d2;
    IDWriteFontCollection *c;
    IDWriteFontFamily *fam;
    IDWriteFont *f;
    IDWriteFontFace *s, *s2, *s3;
    IDWriteLocalizedStrings *l;
    UINT32 i = 0, n = 0;
    BOOL si = 0, no = 0;
    HRESULT r = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, &IID_IDWriteFactory, (IUnknown **)&d);
    printf("%lx %lx\n", r, IDWriteFactory_QueryInterface(d, &IID_IDWriteFactory2, (void **)&d2));
    IDWriteFactory_GetSystemFontCollection(d, &c, FALSE);
    IDWriteFontCollection_FindFamilyName(c, L"Times New ROMAN", &i, &si);
    IDWriteFontCollection_FindFamilyName(c, L"Non esiste", &n, &no);
    printf("%d %d %d\n", IDWriteFontCollection_GetFontFamilyCount(c) > 9, si, no);
    IDWriteFontCollection_GetFontFamily(c, i, &fam);
    IDWriteFontFamily_GetFamilyNames(fam, &l);
    nome(l);
    IDWriteFontFamily_GetFirstMatchingFont(fam, 650, 5, DWRITE_FONT_STYLE_ITALIC, &f);
    IDWriteFont_GetFaceNames(f, &l);
    nome(l);
    IDWriteFont_HasCharacter(f, 0x20AC, &si);
    IDWriteFont_HasCharacter(f, 0x65E5, &no);
    printf("%d %d %d, euro %d, sole %d\n", IDWriteFont_GetWeight(f), IDWriteFont_GetStyle(f), IDWriteFont_GetSimulations(f), si, no);
    IDWriteFont_CreateFontFace(f, &s);
    DWRITE_FONT_METRICS m;
    DWRITE_GLYPH_METRICS gm;
    UINT32 A = 'A';
    UINT16 g;
    IDWriteFontFace_GetMetrics(s, &m);
    IDWriteFontFace_GetGlyphIndices(s, &A, 1, &g);
    IDWriteFontFace_GetDesignGlyphMetrics(s, &g, 1, &gm, FALSE);
    printf("misure %d %d, A %d, lettere %d\n", m.ascent > m.capHeight && m.capHeight > m.xHeight && m.xHeight > 0, m.descent > 0 && m.descent < m.ascent,
           gm.advanceWidth > 0 && gm.verticalOriginY - gm.topSideBearing > m.xHeight && abs((int)gm.advanceWidth - gm.leftSideBearing - gm.rightSideBearing) > 100, IDWriteFontFace_GetGlyphCount(s) > 200);
    disegna(d, s, 40, DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC);
    disegna(d, s, 40, DWRITE_RENDERING_MODE_ALIASED);
    Penna p = {&PENNA};
    IDWriteFontFace_GetGlyphRunOutline(s, 100, &g, 0, 0, 1, FALSE, FALSE, (IDWriteGeometrySink *)&p);
    printf("curve %d %d, alto %d\n", p.figure, p.dritti + p.curvi > 6, p.alto < -50 && p.alto > -90);
    // Lo stesso carattere dal suo file, e una tabella; poi dai byte del programma.
    IDWriteFontFile *x;
    IDWriteFontFileLoader *chi;
    IDWriteLocalFontFileLoader *disco;
    const void *k, *t;
    void *segno;
    WCHAR w[MAX_PATH] = L"";
    n = 1;
    IDWriteFontFace_GetFiles(s, &n, &x);
    IDWriteFontFile_GetReferenceKey(x, &k, &n);
    IDWriteFontFile_GetLoader(x, &chi);
    IDWriteFontFileLoader_QueryInterface(chi, &IID_IDWriteLocalFontFileLoader, (void **)&disco);
    IDWriteLocalFontFileLoader_GetFilePathFromKey(disco, k, n, w, MAX_PATH);
    IDWriteFontFace_TryGetFontTable(s, DWRITE_MAKE_OPENTYPE_TAG('n', 'a', 'm', 'e'), &t, &n, &segno, &si);
    IDWriteFontFace_ReleaseFontTable(s, segno);
    printf("%ls %d %d\n", w, si, n > 100);
    HANDLE h = CreateFileW(w, GENERIC_READ, FILE_SHARE_READ, 0, OPEN_EXISTING, 0, 0);
    DWORD letti;
    lungo = GetFileSize(h, 0);
    ReadFile(h, byte_suoi = malloc(lungo), lungo, &letti, 0);
    IDWriteFontFileLoader mio = {&CHI};
    int sette = 7;
    DWRITE_FONT_FILE_TYPE tipo;
    DWRITE_FONT_FACE_TYPE forma;
    IDWriteFactory_RegisterFontFileLoader(d, &mio);
    IDWriteFactory_CreateCustomFontFileReference(d, &sette, sizeof sette, &mio, &x);
    IDWriteFontFile_Analyze(x, &si, &tipo, &forma, &n);
    printf("suo %d %d %d %u, %lx\n", si, tipo, forma, n, IDWriteFactory_CreateFontFace(d, forma, 1, &x, 0, 0, &s2));
    disegna(d, s2, 40, DWRITE_RENDERING_MODE_NATURAL);
    printf("tiene %ld, ", tenuti);
    IDWriteFontFace_Release(s2);
    printf("lascia %ld\n", tenuti);
    // Chi scrive quello che manca: due lettere insieme, il grigio da un altro, il giapponese da nessuno.
    IDWriteFontFallback *q;
    IDWriteTextAnalysisSource testo = {&FONTE};
    IDWriteFactory2_GetSystemFontFallback(d2, &q);
    for (UINT32 at = 0; at < 4; at += n) {
        IDWriteFont *z = 0;
        float scala;
        IDWriteFontFallback_MapCharacters(q, &testo, at, 4 - at, 0, L"Comic Sans MS", 400, 0, 5, &n, &z, &scala);
        printf("%u:%u ", at, n);
        if (z) { IDWriteFont_GetFontFamily(z, &fam); IDWriteFontFamily_GetFamilyNames(fam, &l); nome(l); } else printf("nessuno ");
    }
    IDWriteGdiInterop *u;
    LOGFONTW lf = {.lfHeight = -12, .lfWeight = 700, .lfFaceName = L"Tahoma"};
    IDWriteFactory_GetGdiInterop(d, &u);
    IDWriteGdiInterop_CreateFontFromLOGFONT(u, &lf, &f);
    memset(&lf, 0, sizeof lf);
    IDWriteGdiInterop_ConvertFontToLOGFONT(u, f, &lf, &si);
    IDWriteFont_CreateFontFace(f, &s3);
    printf("\n%ls %ld %d\n", lf.lfFaceName, lf.lfWeight, IDWriteFontFace_GetSimulations(s3));
    return 0;
}
