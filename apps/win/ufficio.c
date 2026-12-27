// Quello che chiede una suite da ufficio (LibreOffice): errori precisi sui percorsi, codice scritto nella memoria di tutti i giorni,
// lavori in disparte, che cosa c'è in coda, e gli appunti come oggetto.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-ufficio-x86_64.exe apps/win/ufficio.c -lole32 -luuid
#define _WIN32_WINNT 0x0A00
#define COBJMACROS
#include <windows.h>
#include <ole2.h>
#include <stdio.h>

static int apre(const WCHAR *p) {
    HANDLE h = CreateFileW(p, GENERIC_READ, 0, 0, OPEN_EXISTING, 0, 0);
    if (h == INVALID_HANDLE_VALUE) return GetLastError();
    CloseHandle(h);
    return 0;
}
static int trova(const WCHAR *p) {
    WIN32_FIND_DATAW d; int n = 0;
    HANDLE h = FindFirstFileW(p, &d);
    if (h == INVALID_HANDLE_VALUE) return -(int)GetLastError();
    do n++; while (FindNextFileW(h, &d));
    FindClose(h);
    return n;
}

static LONG fatti;
static VOID CALLBACK lavoro(PTP_CALLBACK_INSTANCE i, PVOID x, PTP_WORK w) { InterlockedExchangeAdd(&fatti, *(int *)x); }

// Un oggetto con del testo, che si fa vivo solo quando glielo chiedono.
static int chiesto;
static HRESULT STDMETHODCALLTYPE chi(IDataObject *o, REFIID i, void **p) { *p = o; return S_OK; }
static ULONG STDMETHODCALLTYPE conta(IDataObject *o) { return 1; }
static HRESULT STDMETHODCALLTYPE da(IDataObject *o, FORMATETC *f, STGMEDIUM *m) {
    if (f->cfFormat != CF_UNICODETEXT) return DV_E_FORMATETC;
    chiesto++;
    m->tymed = TYMED_HGLOBAL; m->pUnkForRelease = 0; m->hGlobal = GlobalAlloc(GMEM_MOVEABLE, 10);
    lstrcpyW(GlobalLock(m->hGlobal), L"dopo"); GlobalUnlock(m->hGlobal);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE una(IEnumFORMATETC *e, ULONG n, FORMATETC *f, ULONG *k) {
    static int gia;
    *f = (FORMATETC){CF_UNICODETEXT, 0, DVASPECT_CONTENT, -1, TYMED_HGLOBAL};
    return gia++ ? S_FALSE : S_OK;
}
static IEnumFORMATETCVtbl sole = {(void *)chi, (void *)conta, (void *)conta, una};
static IEnumFORMATETC elenco = {&sole};
static HRESULT STDMETHODCALLTYPE forme(IDataObject *o, DWORD d, IEnumFORMATETC **e) { *e = &elenco; return S_OK; }

int main(void) {
    // Manca il file, o manca già la cartella; e che cosa vuol dire `*.*`.
    CreateDirectoryW(L"carte", 0);
    CloseHandle(CreateFileW(L"carte\\senza", GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0));
    CloseHandle(CreateFileW(L"carte\\nota.txt", GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0));
    printf("apre %d %d %d, ", apre(L"carte\\nota.txt"), apre(L"carte\\manca"), apre(L"altre\\manca"));
    BOOL c = CreateDirectoryW(L"altre\\dentro", 0); DWORD e = GetLastError();
    printf("crea %d %lu, trova %d %d %d\n", c, e, trova(L"carte\\*.*"), trova(L"carte\\senza.*"), trova(L"altre\\*"));

    // Codice in un blocco qualunque.
    unsigned char *p = HeapAlloc(GetProcessHeap(), 0, 64); DWORD era;
    memcpy(p, "\xB8\x2A\0\0\0\xC3", 6);
    printf("scrive %d, ", VirtualProtect(p, 6, PAGE_EXECUTE_READWRITE, &era));
    printf("esegue %d\n", ((int (*)(void))p)());

    int x = 3;
    PTP_WORK w = CreateThreadpoolWork(lavoro, &x, 0);
    for (int i = 0; i < 5; i++) SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    CloseThreadpoolWork(w);
    printf("lavori %ld\n", fatti);

    MSG m;
    PeekMessageW(&m, 0, WM_USER, WM_USER, PM_NOREMOVE);
    int a = LOWORD(GetQueueStatus(QS_ALLINPUT));
    PostThreadMessageW(GetCurrentThreadId(), WM_APP, 0, 0);
    int b = LOWORD(GetQueueStatus(QS_ALLINPUT)), k = LOWORD(GetQueueStatus(QS_KEY));
    printf("coda %d %d %d\n", a, b, k);

    // Gli appunti: testo messo come sempre e letto come oggetto, poi un oggetto letto come testo.
    OleInitialize(0);
    IDataObject *d; IEnumFORMATETC *l; FORMATETC f = {CF_UNICODETEXT, 0, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}, g; STGMEDIUM s;
    HGLOBAL h = GlobalAlloc(GMEM_MOVEABLE, 10);
    lstrcpyW(GlobalLock(h), L"uno"); GlobalUnlock(h);
    OpenClipboard(0); EmptyClipboard(); SetClipboardData(CF_UNICODETEXT, h); CloseClipboard();
    OleGetClipboard(&d);
    printf("oggetto %lx ", IDataObject_QueryGetData(d, &f));
    printf("%lx ", IDataObject_GetData(d, &f, &s));
    printf("%ls ", (WCHAR *)GlobalLock(s.hGlobal));
    ReleaseStgMedium(&s);
    IDataObject_EnumFormatEtc(d, DATADIR_GET, &l);
    int n = 0;
    while (IEnumFORMATETC_Next(l, 1, &g, 0) == S_OK) n += g.cfFormat == CF_UNICODETEXT;
    IEnumFORMATETC_Release(l); IDataObject_Release(d);
    IDataObjectVtbl t = {chi, conta, conta, da, 0, 0, 0, 0, forme};
    IDataObject mio = {&t};
    HRESULT r = OleSetClipboard(&mio);
    printf("%d, messo %lx %lx, chiesto %d ", n, r, OleIsCurrentClipboard(&mio), chiesto);
    OpenClipboard(0);
    printf("%ls ", (WCHAR *)GetClipboardData(CF_UNICODETEXT));
    CloseClipboard();
    printf("%d\n", chiesto);
    OleFlushClipboard();
    printf("lasciato %lx\n", OleIsCurrentClipboard(&mio));
    return 0;
}
