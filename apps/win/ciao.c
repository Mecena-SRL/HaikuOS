// Prova del layer Windows (cushion/src/win.rs): solo kernel32, senza libreria C.
// Se cambia, si rifanno anche i programmi di installazione di `scarta/tests` che ce l'hanno dentro (il come sta in `prova.nsi` e `inno.py`).
// x86_64-w64-mingw32-windres -I apps/win apps/win/ciao.rc /tmp/ciao.o   (icona e versione)
// x86_64-w64-mingw32-gcc -Os -s -nostdlib -ffreestanding -mno-stack-arg-probe -Wl,-e,start,--build-id=none -o apps/bin/win-ciao-x86_64.exe apps/win/ciao.c /tmp/ciao.o -lkernel32 -lsynchronization
#include <windows.h>

static HANDLE out;
static volatile LONG somma, pronto;
static CRITICAL_SECTION cs;

static void di(const char *s) {
    DWORD n = 0;
    while (s[n]) n++;
    WriteFile(out, s, n, &n, 0);
}
static void prova(const char *nome, int ok) {
    if (!ok) {
        di("NO: ");
        di(nome);
        di("\n");
        ExitProcess(1);
    }
}
static DWORD WINAPI figlio(void *p) {
    for (int i = 0; i < 1000; i++) {
        EnterCriticalSection(&cs);
        somma += (LONG)(LONG_PTR)p;
        LeaveCriticalSection(&cs);
    }
    LONG zero = 0;
    while (!pronto) WaitOnAddress(&pronto, &zero, 4, INFINITE);
    return 0;
}

void start(void) {
    out = GetStdHandle(STD_OUTPUT_HANDLE);
    // Heap.
    HANDLE h = GetProcessHeap();
    char *a = HeapAlloc(h, HEAP_ZERO_MEMORY, 100), *b = HeapAlloc(h, 0, 300000);
    prova("heap", a && b && !a[99] && HeapSize(h, 0, a) >= 100);
    a[99] = 7;
    a = HeapReAlloc(h, 0, a, 5000);
    prova("heap che cresce", a && a[99] == 7 && HeapFree(h, 0, a) && HeapFree(h, 0, b));
    char *v = VirtualAlloc(0, 1 << 20, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    prova("VirtualAlloc", v && !v[12345] && VirtualFree(v, 0, MEM_RELEASE));
    // Codice scritto mentre gira, e poi cambiato: `mov eax, 7; ret`.
    v = VirtualAlloc(0, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
    for (int i = 0; i < 6; i++) v[i] = "\xB8\7\0\0\0\xC3"[i];
    int sette = ((int (*)(void))v)();
    v[1] = 8;
    prova("codice scritto qui", sette == 7 && ((int (*)(void))v)() == 8);
    // Thread, serrature, risvegli.
    HANDLE t[4];
    InitializeCriticalSection(&cs);
    for (int i = 0; i < 4; i++) t[i] = CreateThread(0, 0, figlio, (void *)(LONG_PTR)(i + 1), 0, 0);
    Sleep(5);
    prova("attesa", WaitForSingleObject(t[0], 1) == WAIT_TIMEOUT);
    pronto = 1;
    WakeByAddressAll((void *)&pronto);
    for (int i = 0; i < 4; i++) prova("thread", WaitForSingleObject(t[i], INFINITE) == WAIT_OBJECT_0 && CloseHandle(t[i]));
    prova("somma", somma == 10000);
    // File: maiuscole diverse, posizione, elenco, nome nuovo.
    DWORD n;
    prova("cartella", CreateDirectoryW(L"C:\\tmp\\Prova", 0));
    HANDLE f = CreateFileW(L"C:\\tmp\\Prova\\Uno.txt", GENERIC_READ | GENERIC_WRITE, 0, 0, CREATE_NEW, 0, 0);
    LARGE_INTEGER p = {.QuadPart = 2};
    char r[8] = {0};
    prova("scrive", f != INVALID_HANDLE_VALUE && WriteFile(f, "abcdef", 6, &n, 0) && n == 6);
    prova("rilegge", SetFilePointerEx(f, p, 0, FILE_BEGIN) && ReadFile(f, r, 8, &n, 0) && n == 4 && r[0] == 'c' && CloseHandle(f));
    prova("maiuscole", GetFileAttributesW(L"c:/TMP/prova/UNO.TXT") != INVALID_FILE_ATTRIBUTES);
    WIN32_FIND_DATAW d;
    HANDLE e = FindFirstFileW(L"C:\\tmp\\Prova\\*.TXT", &d);
    prova("elenco", e != INVALID_HANDLE_VALUE && d.nFileSizeLow == 6 && d.cFileName[0] == 'U' && !FindNextFileW(e, &d) && GetLastError() == ERROR_NO_MORE_FILES && FindClose(e));
    prova("rinomina", MoveFileExW(L"C:\\tmp\\Prova\\Uno.txt", L"C:\\tmp\\due.txt", 0) && DeleteFileW(L"C:\\tmp\\due.txt") && RemoveDirectoryW(L"C:\\tmp\\Prova"));
    prova("manca", GetFileAttributesW(L"C:\\tmp\\due.txt") == INVALID_FILE_ATTRIBUTES && GetLastError() == ERROR_FILE_NOT_FOUND);
    di("ciao da Windows\n");
    ExitProcess(3);
}
