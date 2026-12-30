// Prova di un programma di installazione che non si sa leggere (desk/src/exe.rs, scarta/src/setup.rs): vuole un amministratore, copia sé
// stesso e una libreria al loro posto, scrive registro, menu Start e l'elenco dei programmi. La copia, `Prova uno.exe`, è il programma.
// i686-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none,--kill-at -o apps/bin/win-installa-i686.exe apps/win/installa.c -lole32 -luuid
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>

#define DISINSTALLA "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\"
static void scrivi(const char *k, const char *n, const char *v) {
    HKEY h;
    RegCreateKeyExA(HKEY_LOCAL_MACHINE, k, 0, 0, 0, KEY_WRITE, 0, &h, 0);
    RegSetValueExA(h, n, 0, REG_SZ, (BYTE *)v, strlen(v) + 1);
    RegCloseKey(h);
}
static int collega(const char *cartella, const WCHAR *nome, const char *a) {
    IShellLinkA *l;
    IPersistFile *f;
    WCHAR via[MAX_PATH];
    CreateDirectoryA(cartella, 0);
    MultiByteToWideChar(CP_ACP, 0, cartella, -1, via, MAX_PATH);
    lstrcatW(lstrcatW(via, L"\\"), nome);
    if (CoCreateInstance(&CLSID_ShellLink, 0, CLSCTX_INPROC_SERVER, &IID_IShellLinkA, (void **)&l)) return 1;
    IShellLinkA_SetPath(l, a);
    IShellLinkA_SetDescription(l, "Prova uno");
    int r = IShellLinkA_QueryInterface(l, &IID_IPersistFile, (void **)&f) || IPersistFile_Save(f, via, TRUE);
    IPersistFile_Release(f);
    IShellLinkA_Release(l);
    return r;
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASSA c = {0, DefWindowProcA, 0, 0, i, 0, 0, (HBRUSH)(COLOR_WINDOW + 1), 0, "installa"};
    char io[MAX_PATH], casa[MAX_PATH] = "", via[MAX_PATH], b[2 * MAX_PATH] = "Installa Prova uno";
    DWORD n = sizeof casa;
    MSG m;
    GetModuleFileNameA(0, io, sizeof io);
    int setup = !strstr(io, "Prova uno.exe");
    if (!setup) {
        int volte = 0;
        HMODULE l = LoadLibraryA("provauno.dll");
        RegGetValueA(HKEY_LOCAL_MACHINE, "Software\\Prova", "Cartella", RRF_RT_REG_SZ, 0, casa, &n);
        sprintf(via, "%s\\volte.ini", casa);
        FILE *f = fopen(via, "r");
        if (f) { fscanf(f, "%d", &volte); fclose(f); }
        f = fopen(via, "w");
        if (f) { fprintf(f, "%d", volte + 1); fclose(f); }
        sprintf(b, "%s, %s, volta %d", casa, l ? "libreria" : "senza libreria", volte + 1);
    } else if (!IsUserAnAdmin()) strcpy(b, "Ci vuole un amministratore");
    RegisterClassA(&c);
    HWND h = CreateWindowA("installa", b, WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, 0, 300, 120, 0, 0, i, 0);
    while (GetMessageA(&m, 0, 0, 0) > 0) {
        // Un tasto installa e finisce, Esc finisce.
        if (m.message == WM_KEYDOWN && (m.wParam == VK_ESCAPE || !setup)) break;
        if (m.message == WM_KEYDOWN) {
            CoInitialize(0);
            SHGetSpecialFolderPathA(0, casa, CSIDL_PROGRAM_FILES, FALSE);
            CreateDirectoryA(strcat(casa, "\\Prova uno"), 0);
            sprintf(via, "%s\\unins000.exe", casa);
            CopyFileA(io, via, FALSE);
            scrivi(DISINSTALLA "Prova_is1", "UninstallString", via);
            scrivi(DISINSTALLA "Prova_is1", "DisplayName", "Prova uno 3.4");
            scrivi(DISINSTALLA "Prova_is1", "DisplayVersion", "3.4.5");
            scrivi(DISINSTALLA "ZLibreria", "DisplayName", "Una libreria");
            scrivi("Software\\Prova", "Cartella", casa);
            sprintf(via, "%s\\Prova uno.exe", casa);
            CopyFileA(io, via, FALSE);
            // Una libreria qualsiasi, dove le mettevano tutti.
            GetSystemDirectoryA(b, sizeof b);
            CopyFileA(io, strcat(b, "\\provauno.dll"), FALSE);
            SHGetSpecialFolderPathA(0, b, CSIDL_COMMON_PROGRAMS, TRUE);
            int no = collega(strcat(b, "\\Prova uno"), L"Prova uno.lnk", via);
            strcpy(strrchr(via, '\\'), "\\unins000.exe");
            return no | collega(b, L"Aiuto.lnk", via);
        }
        DispatchMessageA(&m);
        if (!IsWindow(h)) break;
    }
    return 0;
}
