// Un gioco col controller: il titolo dice i pulsanti e la leva sinistra, «A» fa vibrare finché è giù.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-gioco-x86_64.exe apps/win/gioco.c -lxinput1_4
#include <windows.h>
#include <xinput.h>
#include <stdio.h>

static LRESULT CALLBACK fa(HWND h, UINT m, WPARAM w, LPARAM l) {
    static DWORD visto = -1;
    static int trema;
    if (m == WM_DESTROY) PostQuitMessage(0);
    if (m != WM_TIMER) return DefWindowProc(h, m, w, l);
    XINPUT_STATE s = { 0 };
    char t[64] = "manca";
    if (!XInputGetState(0, &s)) sprintf(t, "%x %d", s.Gamepad.wButtons, s.Gamepad.sThumbLX);
    else s.dwPacketNumber = -2;
    if (s.dwPacketNumber != visto) SetWindowText(h, t);
    visto = s.dwPacketNumber;
    int a = s.Gamepad.wButtons & XINPUT_GAMEPAD_A;
    if (a != trema) {
        XINPUT_VIBRATION v = { a ? 0x4000 : 0, a ? 0x8000 : 0 };
        XInputSetState(0, &v);
        trema = a;
    }
    return 0;
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR c, int n) {
    WNDCLASS k = { 0, fa, 0, 0, i, 0, LoadCursor(0, IDC_ARROW), (HBRUSH)(COLOR_WINDOW + 1), 0, "gioco" };
    RegisterClass(&k);
    HWND h = CreateWindow("gioco", "gioco", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 50, 50, 300, 200, 0, 0, i, 0);
    SetTimer(h, 1, 15, 0);
    MSG m;
    while (GetMessage(&m, 0, 0, 0) > 0) DispatchMessage(&m);
    return 0;
}
