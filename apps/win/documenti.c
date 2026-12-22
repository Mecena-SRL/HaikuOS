// Prova delle finestre dentro la finestra (apps/huser/src/{mdi,hook}.rs), dei tasti del titolo fatti dal programma e di
// «Apri» che vuole un file o una cartella.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-documenti-x86_64.exe apps/win/documenti.c -lcomdlg32 -lgdi32
// Il titolo dice le cose successe, in fila; poi viene quello del documento davanti.
#include <windows.h>
#include <commdlg.h>
#include <stdio.h>

static HWND finestra, zona;
static char titolo[300];
static int nate, tasti;

static void dice(const char *t) {
    strncat(titolo, t, sizeof titolo - strlen(titolo) - 1);
    SetWindowTextA(finestra, titolo);
}
static LRESULT CALLBACK nascite(int c, WPARAM w, LPARAM l) {
    if (c == HCBT_CREATEWND) nate++;
    return CallNextHookEx(0, c, w, l);
}
// La «q» non arriva a nessuno.
static LRESULT CALLBACK tastiera(int c, WPARAM w, LPARAM l) {
    if (c == HC_ACTION && !(l >> 31 & 1)) tasti++;
    return w == 'Q' ? 1 : CallNextHookEx(0, c, w, l);
}

static LRESULT CALLBACK documento(HWND h, UINT m, WPARAM w, LPARAM l) {
    char b[100];
    RECT r;
    switch (m) {
    case WM_PAINT: {
        PAINTSTRUCT p;
        HDC d = BeginPaint(h, &p);
        GetClientRect(h, &r);
        HBRUSH c = CreateSolidBrush(GetWindowLongPtrA(h, GWLP_ID) & 1 ? RGB(200, 0, 0) : RGB(0, 0, 200));
        FillRect(d, &r, c);
        DeleteObject(c);
        EndPaint(h, &p);
        return 0;
    }
    case WM_MOUSEMOVE: {
        static HWND gia;
        if (gia != h) {
            TRACKMOUSEEVENT t = {sizeof t, TME_LEAVE, h, 0};
            TrackMouseEvent(&t);
            gia = h;
            dice("sopra ");
        }
        return 0;
    }
    case WM_MOUSELEAVE:
        dice("via ");
        return 0;
    case WM_CHAR:
        GetClientRect(h, &r);
        if (w == 'm') {
            RECT z;
            GetClientRect(zona, &z);
            sprintf(b, "tasti %d pieno %d ", tasti, EqualRect(&z, &r)), dice(b);
        }
        if (w == 'q') dice("q ");
        if (w == 'g') SendMessageA(finestra, WM_SYSCOMMAND, SC_MAXIMIZE, 0);
        if (w == 'r') SendMessageA(finestra, WM_SYSCOMMAND, SC_MINIMIZE, 0);
        if (w == 'c') SendMessageA(zona, WM_MDIDESTROY, (WPARAM)h, 0);
        if (w == 's') {
            // Il trucco di molti programmi: un nome finto, che se si sceglie una cartella resta in fondo.
            char n[MAX_PATH] = "Questa cartella";
            OPENFILENAMEA o = {sizeof o, finestra};
            o.lpstrFile = n, o.nMaxFile = sizeof n, o.Flags = OFN_NOVALIDATE | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;
            BOOL si = GetOpenFileNameA(&o);
            char *f = strrchr(n, '\\');
            BOOL file = GetFileAttributesA(n) != INVALID_FILE_ATTRIBUTES;
            if (si && f && !file) *f = 0, f = strrchr(n, '\\');
            sprintf(b, "%s %s ", !si ? "niente" : file ? "file" : "cartella", f ? f + 1 : ""), dice(b);
        }
        return 0;
    }
    return DefMDIChildProcA(h, m, w, l);
}

static void nuovo(const char *nome) {
    CreateMDIWindowA("documento", nome, 0, CW_USEDEFAULT, 0, CW_USEDEFAULT, 0, zona, GetModuleHandleA(0), 0);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_CREATE) {
        finestra = h;
        CLIENTCREATESTRUCT c = {GetSubMenu(GetMenu(h), 0), 1000};
        zona = CreateWindowA("MDICLIENT", 0, WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN, 0, 0, 0, 0, h, (HMENU)1, 0, &c);
        return 0;
    }
    if (m == WM_DESTROY) PostQuitMessage(0);
    return DefFrameProcA(h, zona, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASSA c = {0, proc, 0, 0, i, 0, LoadCursorA(0, IDC_ARROW), 0, 0, "cornice"}, d = {CS_HREDRAW | CS_VREDRAW, documento, 0, 0, i, 0, LoadCursorA(0, IDC_ARROW), 0, 0, "documento"};
    RegisterClassA(&c), RegisterClassA(&d);
    SetWindowsHookExA(WH_CBT, nascite, 0, GetCurrentThreadId());
    HHOOK k = SetWindowsHookExA(WH_KEYBOARD, tastiera, 0, GetCurrentThreadId());
    HMENU barra = CreateMenu(), sotto = CreatePopupMenu();
    AppendMenuA(sotto, 0, 10, "Una voce");
    AppendMenuA(barra, MF_POPUP, (UINT_PTR)sotto, "Finestra");
    HWND h = CreateWindowA("cornice", "", WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, 0, 500, 300, 0, barra, i, 0);
    ShowWindow(h, s);
    nuovo("uno"), nuovo("due");
    char b[60];
    MONITORINFO v = {sizeof v};
    GetMonitorInfoA(MonitorFromWindow(h, 0), &v);
    BOOL bene = v.cbSize == sizeof v && !v.rcMonitor.left && v.rcMonitor.right == GetSystemMetrics(SM_CXSCREEN) && v.dwFlags == MONITORINFOF_PRIMARY;
    sprintf(b, "%d nate, %d voci, schermo %d ", nate, GetMenuItemCount(sotto), bene), dice(b);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0) > 0)
        if (!TranslateMDISysAccel(zona, &m)) TranslateMessage(&m), DispatchMessageA(&m);
    return !UnhookWindowsHookEx(k);
}
