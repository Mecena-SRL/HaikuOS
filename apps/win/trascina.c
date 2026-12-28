// Trascinare: a sinistra una finestra che riceve oggetti, a destra una che si accontenta dei nomi dei file (`WM_DROPFILES`); chi preme a
// sinistra porta via una parola (`DoDragDrop`). Scrive quello che succede.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -mwindows -o apps/bin/win-trascina-x86_64.exe apps/win/trascina.c -lole32 -luuid
#define COBJMACROS
#include <windows.h>
#include <ole2.h>
#include <shellapi.h>
#include <stdio.h>

static HRESULT STDMETHODCALLTYPE chi(void *o, REFIID i, void **p) { *p = o; return S_OK; }
static ULONG STDMETHODCALLTYPE conta(void *o) { return 1; }

// Chi riceve.
static int mosse;
static void nomi(HDROP h) {
    WCHAR n[MAX_PATH]; int q = DragQueryFileW(h, -1, 0, 0);
    for (int i = 0; i < q; i++) printf(" %d %ls", DragQueryFileW(h, i, n, MAX_PATH), (DragQueryFileW(h, i, n, MAX_PATH), n));
}
static HRESULT STDMETHODCALLTYPE entra(IDropTarget *t, IDataObject *d, DWORD k, POINTL p, DWORD *e) {
    printf("entra %ld %ld con %ld, si puo' %ld\n", p.x, p.y, k, *e);
    *e = DROPEFFECT_COPY; mosse = 0;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE sopra(IDropTarget *t, DWORD k, POINTL p, DWORD *e) { mosse++; *e = DROPEFFECT_COPY; return S_OK; }
static HRESULT STDMETHODCALLTYPE esce(IDropTarget *t) { puts("esce"); return S_OK; }
static HRESULT STDMETHODCALLTYPE lascia(IDropTarget *t, IDataObject *d, DWORD k, POINTL p, DWORD *e) {
    FORMATETC f = {CF_HDROP, 0, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}; STGMEDIUM s;
    printf("lascia dopo %d:", mosse);
    if (IDataObject_GetData(d, &f, &s) == S_OK) { nomi(s.hGlobal); ReleaseStgMedium(&s); }
    f.cfFormat = CF_UNICODETEXT;
    if (IDataObject_GetData(d, &f, &s) == S_OK) { printf(" «%ls»", (WCHAR *)GlobalLock(s.hGlobal)); ReleaseStgMedium(&s); }
    puts("");
    *e = DROPEFFECT_COPY;
    return S_OK;
}
static IDropTargetVtbl riceve = {(void *)chi, (void *)conta, (void *)conta, entra, sopra, esce, lascia};
static IDropTarget cesto = {&riceve};

// Chi porta: una parola.
static HRESULT STDMETHODCALLTYPE da(IDataObject *o, FORMATETC *f, STGMEDIUM *s) {
    if (f->cfFormat != CF_UNICODETEXT) return DV_E_FORMATETC;
    *s = (STGMEDIUM){TYMED_HGLOBAL, {.hGlobal = GlobalAlloc(GMEM_MOVEABLE, 12)}};
    lstrcpyW(GlobalLock(s->hGlobal), L"mela"); GlobalUnlock(s->hGlobal);
    return S_OK;
}
static IDataObjectVtbl porta = {(void *)chi, (void *)conta, (void *)conta, da};
static IDataObject cosa = {&porta};
static HRESULT STDMETHODCALLTYPE seguita(IDropSource *o, BOOL esc, DWORD k) { return esc ? DRAGDROP_S_CANCEL : k & MK_LBUTTON ? S_OK : DRAGDROP_S_DROP; }
static HRESULT STDMETHODCALLTYPE mostra(IDropSource *o, DWORD e) { return DRAGDROP_S_USEDEFAULTCURSORS; }
static IDropSourceVtbl mano = {(void *)chi, (void *)conta, (void *)conta, seguita, mostra};
static IDropSource chi_porta = {&mano};

static LRESULT CALLBACK fa(HWND h, UINT m, WPARAM w, LPARAM l) {
    POINT p; DWORD e;
    switch (m) {
    case WM_DROPFILES:
        DragQueryPoint((HDROP)w, &p);
        printf("nomi in %ld %ld:", p.x, p.y); nomi((HDROP)w); puts("");
        DragFinish((HDROP)w);
        return 0;
    case WM_LBUTTONDOWN:
        if (!DragDetect(h, p)) { puts("solo un clic"); return 0; }
        e = 9;
        HRESULT r = DoDragDrop(&cosa, &chi_porta, DROPEFFECT_COPY | DROPEFFECT_MOVE, &e);
        printf("portato %lx %ld\n", r, e);
        return 0;
    case WM_MOUSEMOVE: case WM_LBUTTONUP: return 0;
    case WM_DESTROY: RevokeDragDrop(h); if (GetParent(h) == 0) PostQuitMessage(0); return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE x, LPSTR riga, int come) {
    freopen(riga, "w", stdout); setvbuf(stdout, 0, _IONBF, 0);
    OleInitialize(0);
    WNDCLASSW c = {.lpfnWndProc = fa, .hInstance = i, .lpszClassName = L"prova", .hbrBackground = (HBRUSH)(COLOR_WINDOW + 1)};
    RegisterClassW(&c);
    HWND h = CreateWindowW(L"prova", L"Trascina", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 400, 200, 0, 0, i, 0);
    HWND a = CreateWindowW(L"prova", 0, WS_CHILD | WS_VISIBLE | WS_BORDER, 0, 0, 180, 200, h, 0, i, 0);
    HWND b = CreateWindowW(L"prova", 0, WS_CHILD | WS_VISIBLE | WS_BORDER, 200, 0, 180, 200, h, 0, i, 0);
    HRESULT uno = RegisterDragDrop(a, &cesto);
    printf("%lx %lx\n", uno, RegisterDragDrop(a, &cesto));
    DragAcceptFiles(b, TRUE);
    MSG m;
    while (GetMessageW(&m, 0, 0, 0)) DispatchMessageW(&m);
    return 0;
}
