// Prova delle librerie caricate a programma avviato (`LoadLibrary`), come i plugin. In `apps/bin`, con cc=x86_64-w64-mingw32-gcc:
// mkdir -p win-plugin; $cc -Os -s -shared -DBASE -o win-plugin/base.dll ../win/carica.c
// $cc -Os -s -shared -DPLUGIN -o win-plugin/plugin.dll ../win/carica.c win-plugin/base.dll
// $cc -Os -s -o win-carica-x86_64.exe ../win/carica.c
#include <stdio.h>
#include <windows.h>
#ifdef BASE
static int pronta;
BOOL WINAPI DllMain(HINSTANCE h, DWORD perche, LPVOID x) {
    if (perche == DLL_PROCESS_ATTACH) pronta = 40;
    // Chi la vuole può chiederle di non partire.
    return !GetEnvironmentVariableA("RIFIUTA", 0, 0);
}
__declspec(dllexport) int base(void) { return pronta; }
#elif defined PLUGIN
__declspec(dllimport) int base(void);
// Un dato per thread come lo fa Visual C++: il posto del modulo sta nel `TEB`.
extern unsigned long _tls_index;
extern char _tls_start[];
__attribute__((section(".tls$M"), used)) int modello = 7;
static int volte;
#ifdef _WIN64
#define TLS __readgsqword(0x58)
#else
#define TLS __readfsdword(0x2C)
#endif
static int *mio(void) { return (int *)(((char **)TLS)[_tls_index] + ((char *)&modello - _tls_start)); }
BOOL WINAPI DllMain(HINSTANCE h, DWORD perche, LPVOID x) { if (perche == DLL_PROCESS_ATTACH) volte += base(); return TRUE; }
__declspec(dllexport) int conta(void) { return volte + ++*mio(); }
#else
static HANDLE via;
static int (*conta)(void);
static DWORD WINAPI prima(LPVOID x) { WaitForSingleObject(via, INFINITE); conta(); return conta(); }
int main(void) {
    char p[MAX_PATH];
    HMODULE m = LoadLibraryA("non-c-e.dll");
    printf("manca: %d %lu\n", m != 0, GetLastError());
    via = CreateEventA(0, TRUE, FALSE, 0);
    HANDLE t = CreateThread(0, 0, prima, 0, 0, 0);
    SetEnvironmentVariableA("RIFIUTA", "1");
    m = LoadLibraryW(L"win-plugin\\plugin");
    DWORD c = GetLastError(), d;
    printf("non parte: %d %lu %d\n", m != 0, c, GetModuleHandleA("base") != 0);
    SetEnvironmentVariableA("RIFIUTA", 0);
    m = LoadLibraryW(L"win-plugin\\plugin");
    if (!m) { printf("errore %lu\n", GetLastError()); return 1; }
    conta = (void *)GetProcAddress(m, "conta");
    int uno = conta();
    printf("%d %d, di nuovo la stessa: %d\n", uno, conta(), LoadLibraryA("PLUGIN.dll") == m && GetModuleHandleA("plugin") == m);
    SetEvent(via);
    WaitForSingleObject(t, INFINITE);
    GetExitCodeThread(t, &c);
    t = CreateThread(0, 0, prima, 0, 0, 0);
    WaitForSingleObject(t, INFINITE);
    GetExitCodeThread(t, &d);
    HMODULE di = 0;
    GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, (char *)conta, &di);
    GetModuleFileNameA(m, p, sizeof p);
    printf("thread: %lu %lu, di chi: %d, %s\n", c, d, di == m, strrchr(p, '\\') + 1);
    // Ora e suoni di `winmm`, a un programma che non ha finestre: noi i suoni li teniamo con quelle.
    int prima_no = !GetModuleHandleA("winmm.dll");
    HMODULE mm = LoadLibraryA("winmm.dll");
    DWORD (WINAPI *ora)(void) = (void *)GetProcAddress(mm, "timeGetTime");
    printf("winmm: %d %d %d %d\n", prima_no, GetModuleHandleA("winmm.dll") == mm, ora && ora() > 0, GetProcAddress(mm, "waveOutOpen") != 0);
    // Le finestre, a un programma che non le aveva chieste.
    HMODULE u = LoadLibraryExA("user32.dll", 0, LOAD_LIBRARY_SEARCH_SYSTEM32);
    int (WINAPI *lungo)(int) = u ? (void *)GetProcAddress(u, "GetSystemMetrics") : 0;
    printf("schermo: %d\n", lungo && lungo(SM_CXSCREEN) > 0);
    // Solo per leggerla: se ne va davvero, anche tante volte.
    int ok = 0;
    for (int i = 0; i < 600; i++) {
        HMODULE r = LoadLibraryExW(L"win-plugin\\base.dll", 0, LOAD_LIBRARY_AS_DATAFILE);
        ok += r && r != m && FreeLibrary(r);
    }
    printf("da leggere: %d\n", ok);
    FreeLibrary(m);
    return 0;
}
#endif
