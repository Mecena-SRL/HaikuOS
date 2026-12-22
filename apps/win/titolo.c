// Prova del titolo che un programma si disegna da sé (apps/huser/src/msg.rs, `heads`): linguette a sinistra, tasti a destra.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-titolo-x86_64.exe apps/win/titolo.c -lgdi32 -lcomctl32
// Il fondo ha il colore della linguetta scelta. «t» ne mette dieci, «n» le toglie, «x» conta i tasti suoi premuti; «s» al
// loro posto mette tre schede di Windows (`SysTabControl32`).
#include <windows.h>
#include <commctrl.h>
#include <windowsx.h>

#define ALTA 30
#define LARGA 90
static const COLORREF colore[2] = { RGB(200, 0, 0), RGB(0, 0, 200) };
static int quante = 2, scelta, suoi;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    RECT r;
    GetClientRect(h, &r);
    switch (m) {
    case WM_NCHITTEST: {
        POINT p = { GET_X_LPARAM(l), GET_Y_LPARAM(l) };
        ScreenToClient(h, &p);
        if (p.y >= ALTA) return HTCLIENT;
        if (p.x >= r.right - 40) return HTCLOSE;
        if (p.x >= r.right - 80) return HTMAXBUTTON;
        return p.x >= 40 && p.x < 40 + LARGA * quante ? HTCLIENT : HTCAPTION;
    }
    case WM_LBUTTONUP:
        if (GET_Y_LPARAM(l) < ALTA) scelta = (GET_X_LPARAM(l) - 40) / LARGA & 1;
        InvalidateRect(h, 0, FALSE);
        return 0;
    case WM_NCLBUTTONDOWN:
        suoi++;
        return 0;
    case WM_NOTIFY:
        if (((NMHDR *)l)->code == TCN_SELCHANGE) scelta = TabCtrl_GetCurSel(((NMHDR *)l)->hwndFrom) & 1;
        InvalidateRect(h, 0, FALSE);
        return 0;
    case WM_CHAR:
        if (w == 's') {
            HWND t = CreateWindowA(WC_TABCONTROLA, "", WS_CHILD | WS_VISIBLE, 40, 0, 400, ALTA, h, 0, 0, 0);
            const char *nomi[3] = { "primo", "secondo", "terzo" };
            for (int i = 0; i < 3; i++) {
                TCITEMA v = { .mask = TCIF_TEXT, .pszText = (char *)nomi[i] };
                SendMessageA(t, TCM_INSERTITEMA, i, (LPARAM)&v);
            }
            TabCtrl_SetCurSel(t, scelta = 0);
        }
        if (w == 't') quante = 10;
        if (w == 'n') quante = 0;
        if (w == 'x') SetWindowTextA(h, suoi ? "premuti - programma" : "[niente] - programma");
        InvalidateRect(h, 0, FALSE);
        return 0;
    case WM_PAINT: {
        PAINTSTRUCT p;
        HDC d = BeginPaint(h, &p);
        SetDCBrushColor(d, colore[scelta]);
        FillRect(d, &r, GetStockObject(DC_BRUSH));
        r.bottom = ALTA;
        FillRect(d, &r, GetStockObject(LTGRAY_BRUSH));
        for (int i = 0; i < quante; i++) {
            RECT s = { 40 + LARGA * i, 2, 40 + LARGA * (i + 1) - 2, ALTA - 2 };
            SetDCBrushColor(d, colore[i & 1]);
            FillRect(d, &s, GetStockObject(DC_BRUSH));
        }
        r.left = r.right - 80;
        FillRect(d, &r, GetStockObject(BLACK_BRUSH));
        EndPaint(h, &p);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASSA c = { .lpfnWndProc = proc, .hInstance = i, .lpszClassName = "titolo", .hCursor = LoadCursor(0, IDC_ARROW) };
    RegisterClassA(&c);
    CreateWindowA("titolo", "[niente] - programma", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 640, 400, 0, 0, i, 0);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0) > 0) { TranslateMessage(&m); DispatchMessageA(&m); }
    return 0;
}
