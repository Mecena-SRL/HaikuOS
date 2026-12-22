// Prova dei menu (apps/huser/src/menu.rs): la barra di una finestra, il menu del tasto destro e quello di sistema.
// x86_64-w64-mingw32-windres apps/win/menu.rc /tmp/r.o && x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-menu-x86_64.exe apps/win/menu.c /tmp/r.o
// Il titolo dice l'ultima cosa successa.
#include <windows.h>
#include <stdio.h>

static int griglia, aperture;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    char b[96];
    switch (m) {
    case WM_CREATE: {
        // La barra c'è già; un menu fatto a mano le si aggiunge.
        HMENU v = CreatePopupMenu();
        AppendMenuA(v, MF_STRING, 400, "&Griglia");
        AppendMenuW(v, MF_STRING, 401, L"Così");
        InsertMenuA(GetMenu(h), 1, MF_BYPOSITION | MF_POPUP, (UINT_PTR)v, "&Vista");
        AppendMenuA(GetSystemMenu(h, FALSE), MF_STRING, 0x10, "Informazioni...");
        return 0;
    }
    case WM_INITMENUPOPUP:
        if (GetMenuItemID((HMENU)w, 0) == 400) {
            aperture++;
            CheckMenuItem((HMENU)w, 400, griglia ? MF_CHECKED : MF_UNCHECKED);
            EnableMenuItem((HMENU)w, 1, MF_BYPOSITION | (griglia ? MF_ENABLED : MF_GRAYED));
        }
        return 0;
    case WM_CONTEXTMENU: {
        HMENU t = LoadMenuA(GetModuleHandleA(0), MAKEINTRESOURCEA(2));
        int r = TrackPopupMenu(GetSubMenu(t, 0), TPM_RETURNCMD, (short)LOWORD(l), (short)HIWORD(l), 0, h, 0);
        MENUITEMINFOA i = {sizeof i, MIIM_STATE | MIIM_STRING, .dwTypeData = b, .cch = 64};
        if (!r || !GetMenuItemInfoA(t, r, FALSE, &i)) strcpy(b, "niente"), i.fState = 0;
        sprintf(b + strlen(b), " %d %x", r, i.fState);
        SetWindowTextA(h, b);
        DestroyMenu(t);
        return 0;
    }
    case WM_COMMAND:
        if (LOWORD(w) == 199) DestroyWindow(h);
        else {
            if (LOWORD(w) == 400) griglia ^= 1;
            sprintf(b, "comando %d da %d", LOWORD(w), HIWORD(w));
            SetWindowTextA(h, b);
        }
        return 0;
    case WM_SYSCOMMAND:
        if (w == 0x10) return SetWindowTextA(h, "sistema");
        break;
    case WM_DESTROY:
        PostQuitMessage(aperture > 1 ? 6 : 1);
        return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR c, int s) {
    WNDCLASSA k = {.lpfnWndProc = proc, .hInstance = i, .hCursor = LoadCursor(0, IDC_ARROW), .hbrBackground = (HBRUSH)(COLOR_WINDOW + 1), .lpszMenuName = MAKEINTRESOURCEA(1), .lpszClassName = "Menu"};
    RegisterClassA(&k);
    HWND h = CreateWindowA("Menu", "Menu", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 420, 240, 0, 0, i, 0);
    HACCEL a = LoadAcceleratorsA(i, MAKEINTRESOURCEA(1));
    MSG m;
    while (GetMessageA(&m, 0, 0, 0) > 0)
        if (!TranslateAcceleratorA(h, a, &m)) { TranslateMessage(&m); DispatchMessageA(&m); }
    return (int)m.wParam;
}
