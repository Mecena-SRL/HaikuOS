// Prova di un programma con la sua cartella (desk/src/exe.rs): legge un file che gli sta accanto e tiene lì il conto delle volte.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-portatile-x86_64.exe apps/win/portatile.c
#include <windows.h>
#include <stdio.h>
#include <string.h>

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASSA c = {0, DefWindowProcA, 0, 0, i, 0, 0, (HBRUSH)(COLOR_WINDOW + 1), 0, "portatile"};
    char testo[64] = "", via[MAX_PATH], b[200];
    int n = 0;
    MSG m;
    // Dalla cartella in cui parte.
    FILE *f = fopen("Dati\\testo.txt", "r");
    if (f) { fgets(testo, sizeof testo, f); fclose(f); }
    // Da quella in cui sta: qui è la stessa.
    GetModuleFileNameA(0, via, sizeof via);
    strcpy(strrchr(via, '\\') + 1, "volte.ini");
    f = fopen(via, "r");
    if (f) { fscanf(f, "%d", &n); fclose(f); }
    f = fopen(via, "w");
    if (f) { fprintf(f, "%d\n", n + 1); fclose(f); }
    if (*a) strcpy(b, a);
    else sprintf(b, "%s, volta %d", testo, n + 1);
    RegisterClassA(&c);
    HWND h = CreateWindowA("portatile", b, WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, 0, 300, 120, 0, 0, i, 0);
    while (GetMessageA(&m, 0, 0, 0) > 0) {
        // `l` apre un indirizzo (e un file che non c'è, che non va), `f` un altro sé stesso, un altro tasto chiude.
        if (m.message == WM_KEYDOWN && m.wParam == 'L') {
            INT_PTR no = (INT_PTR)ShellExecuteA(0, "open", "manca.txt", 0, 0, SW_SHOW), si = (INT_PTR)ShellExecuteW(0, L"open", L"https://prova.example/pagina?a=1", 0, 0, SW_SHOW);
            SetWindowTextA(m.hwnd, no <= 32 && si > 32 ? "aperto" : "no");
        } else if (m.message == WM_KEYDOWN && m.wParam == 'F') {
            GetModuleFileNameA(0, via, sizeof via);
            ShellExecuteA(0, "open", via, "secondo", 0, SW_SHOW);
        } else if (m.message == WM_KEYDOWN) break;
        DispatchMessageA(&m);
        if (!IsWindow(h)) break;
    }
    return 0;
}
