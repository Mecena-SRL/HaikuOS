// Prova della scelta di un carattere e di un colore (apps/huser/src/pick.rs). F sceglie il carattere, C il colore.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-scegli-x86_64.exe apps/win/scegli.c -lcomdlg32 -lgdi32
#include <windows.h>
#include <commdlg.h>
#include <stdio.h>
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    static LOGFONTA f = {.lfHeight = -16, .lfFaceName = "Consolas"};
    static COLORREF c = RGB(255, 0, 0), miei[16];
    static HFONT x;
    char b[100];
    static int avvisi;
    if (m == WM_COMMAND) return avvisi = avvisi * 10 + HIWORD(w), 0;
    if (m == WM_USER) return sprintf(b, "Scegli %d", avvisi), SetWindowTextA(h, b), 0;
    if (m == WM_DESTROY) return PostQuitMessage(0), 0;
    if (m == WM_PAINT) {
        PAINTSTRUCT p;
        BeginPaint(h, &p);
        if (x) SelectObject(p.hdc, x);
        SetTextColor(p.hdc, c);
        TextOutA(p.hdc, 20, 20, "Prova di scrittura", 18);
        return EndPaint(h, &p), 0;
    }
    if (m != WM_CHAR) return DefWindowProcA(h, m, w, l);
    if (w == 'f') {
        CHOOSEFONTA o = {.lStructSize = sizeof o, .hwndOwner = h, .lpLogFont = &f, .Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_EFFECTS};
        if (!ChooseFontA(&o)) return SetWindowTextA(h, "niente");
        sprintf(b, "%s %d, %ld %d %d%d %x", f.lfFaceName, o.iPointSize, f.lfHeight, f.lfWeight > 400, f.lfItalic, f.lfUnderline, o.nFontType);
        if (x) DeleteObject(x);
        x = CreateFontIndirectA(&f);
    } else {
        for (int i = 0; i < 16 && !miei[i]; i++) miei[i] = RGB(255, 255, 255);
        CHOOSECOLORA o = {.lStructSize = sizeof o, .hwndOwner = h, .rgbResult = c, .lpCustColors = miei, .Flags = CC_RGBINIT | CC_FULLOPEN};
        if (!ChooseColorA(&o)) return SetWindowTextA(h, "niente");
        c = o.rgbResult;
        sprintf(b, "%d %d %d, %06lx", GetRValue(c), GetGValue(c), GetBValue(c), miei[0]);
    }
    SetWindowTextA(h, b);
    return InvalidateRect(h, 0, TRUE), 0;
}
int WINAPI WinMain(HINSTANCE i, HINSTANCE x, LPSTR a, int s) {
    WNDCLASSA c = {.lpfnWndProc = proc, .hInstance = i, .lpszClassName = "scegli", .hbrBackground = (HBRUSH)(COLOR_WINDOW + 1)};
    RegisterClassA(&c);
    HWND h = CreateWindowA("scegli", "Scegli", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 420, 200, 0, 0, i, 0);
    // Un pulsante che dice quando prende (6) e quando perde (7) la tastiera.
    HWND b = CreateWindowA("button", "", WS_CHILD | BS_NOTIFY, 0, 0, 9, 9, h, (HMENU)9, i, 0);
    SetFocus(b), SetFocus(h), SendMessageA(h, WM_USER, 0, 0);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0)) TranslateMessage(&m), DispatchMessageA(&m);
    return 0;
}
