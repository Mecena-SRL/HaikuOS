// Prova dei programmi che si disegnano tutto da sé, come quelli fatti con Qt (apps/huser/src/{glyph,wnd,msg,res}.rs).
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-dase-x86_64.exe apps/win/dase.c -lgdi32
// Il titolo dice che cosa è riuscito: 1 il testo per numero di disegno è uguale a quello per lettere, 2 la maschera di
// un'icona, 4 Ctrl+O visto dallo stato dei tasti, 8 la O senza Ctrl. Il tasto destro apre un menu rosso senza padrone.
#include <windows.h>

static int fatto;
static DWORD *px;

static HDC foglio(void) {
    BITMAPINFO b = { { sizeof b.bmiHeader, 64, -64, 1, 32 } };
    HDC d = CreateCompatibleDC(0);
    SelectObject(d, CreateDIBSection(d, &b, DIB_RGB_COLORS, (void **)&px, 0, 0));
    return d;
}

static void disegni(void) {
    WCHAR t[] = L"Agò";
    WORD g[3];
    LOGFONTW f = { .lfHeight = -30, .lfFaceName = L"Segoe UI" };
    HDC a = foglio();
    DWORD *pa = px;
    HDC b = foglio();
    SelectObject(a, CreateFontIndirectW(&f));
    SelectObject(b, CreateFontIndirectW(&f));
    GetGlyphIndicesW(a, t, 3, g, GGI_MARK_NONEXISTING_GLYPHS);
    ExtTextOutW(a, 2, 2, 0, 0, t, 3, 0);
    ExtTextOutW(b, 2, 2, ETO_GLYPH_INDEX, 0, g, 3, 0);
    int pieni = 0, diversi = 0;
    for (int i = 0; i < 64 * 64; i++) pieni += pa[i] != pa[0], diversi += pa[i] != px[i];
    fatto |= pieni > 200 && !diversi;
    HDC c = foglio();
    DrawIconEx(c, 0, 0, LoadIcon(0, IDI_ERROR), 64, 64, 0, 0, DI_MASK);
    fatto |= ((px[0] & 0xFFFFFF) == 0xFFFFFF && !(px[32 * 64 + 32] & 0xFFFFFF)) << 1;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    char t[16];
    switch (m) {
    case WM_KEYDOWN: {
        BYTE k[256] = { 0 };
        WCHAR c = 0;
        fatto |= (w == 'O' && GetKeyState(VK_LCONTROL) & 0x80) << 2;
        fatto |= (ToUnicode(w, l >> 16 & 255, k, &c, 1, 0) == 1 && c == 'o') << 3;
        wsprintfA(t, "prove %d", fatto);
        SetWindowTextA(h, t);
        return 0;
    }
    case WM_RBUTTONDOWN: {
        POINT p = { (short)LOWORD(l), (short)HIWORD(l) };
        ClientToScreen(h, &p);
        HWND v = CreateWindowA("menu", "", WS_POPUP, p.x, p.y, 120, 80, 0, 0, 0, 0);
        SetWindowPos(v, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        ShowWindow(v, SW_SHOWNOACTIVATE);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASSA c = { .lpfnWndProc = proc, .hInstance = i, .lpszClassName = "dase", .hbrBackground = (HBRUSH)(COLOR_WINDOW + 1), .hCursor = LoadCursor(0, IDC_ARROW) };
    RegisterClassA(&c);
    c.lpfnWndProc = DefWindowProcA;
    c.lpszClassName = "menu";
    c.hbrBackground = CreateSolidBrush(RGB(200, 0, 0));
    RegisterClassA(&c);
    disegni();
    CreateWindowA("dase", "prove", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 480, 320, 0, 0, i, 0);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0) > 0) TranslateMessage(&m), DispatchMessageA(&m);
    return 0;
}
