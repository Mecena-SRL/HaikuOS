// Prova di due programmi che si parlano come fa Chromium: canali con un nome, una coda che dice quando è finita, maniglie
// passate (solo quelle dette), memoria condivisa. E le librerie di sistema, ognuna con la sua maniglia.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-tubi-x86_64.exe apps/win/tubi.c
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

#define TUBO "\\\\.\\pipe\\prova"

static int figlio(char **v) {
    HANDLE m = (HANDLE)(ULONG_PTR)strtoull(v[1], 0, 10), no = (HANDLE)(ULONG_PTR)strtoull(v[2], 0, 10), p, x;
    DWORD n = 0, k = PIPE_READMODE_MESSAGE, f;
    char b[32] = "";
    // La memoria del padre c'è; l'altra maniglia no.
    int *q = MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, 4096);
    printf("figlio %d %d\n", q ? *q : -1, GetHandleInformation(no, &f));
    *q = 43;
    // Una domanda e la sua risposta in un colpo solo; poi al padre arriva una maniglia di qui.
    while ((p = CreateFileA(TUBO, GENERIC_READ | GENERIC_WRITE, 0, 0, OPEN_EXISTING, 0, 0)) == INVALID_HANDLE_VALUE) WaitNamedPipeA(TUBO, 1000);
    SetNamedPipeHandleState(p, &k, 0, 0);
    printf("chiede %d ", TransactNamedPipe(p, "quanti?", 7, b, sizeof b, &n, 0));
    printf("%lu %s\n", n, b);
    fflush(stdout);
    HANDLE padre = OpenProcess(PROCESS_DUP_HANDLE, FALSE, strtoul(v[3], 0, 10)), qui = CreateEventA(0, TRUE, TRUE, 0);
    DuplicateHandle(GetCurrentProcess(), qui, padre, &x, 0, FALSE, DUPLICATE_SAME_ACCESS);
    WriteFile(p, &x, sizeof x, &n, 0);
    ReadFile(p, b, 1, &n, 0);
    printf("chiuso %lu\n", GetLastError());
    return 0;
}

static HANDLE coda;
static DWORD finita(const char *cosa) {
    DWORD n = 0;
    ULONG_PTR k = 0;
    OVERLAPPED *o = 0;
    BOOL ok = GetQueuedCompletionStatus(coda, &n, &k, &o, 5000);
    printf("%s %d %lu %d\n", cosa, ok, n, (int)k);
    fflush(stdout);
    return n;
}

int main(int c, char **v) {
    if (c > 3) return figlio(v);
    // Una funzione chiesta per numero è di chi la dà: 437 è `IsOS`, 9 di `ws2_32` è `htons`.
    HMODULE s = LoadLibraryA("shlwapi.dll"), w = LoadLibraryA("ws2_32.dll");
    unsigned short (WINAPI *htons)(unsigned short) = (void *)GetProcAddress(w, (char *)9);
    char b[MAX_PATH], me[MAX_PATH];
    GetModuleFileNameA(s, b, sizeof b);
    printf("%d %d %d %s\n", s != w, GetProcAddress(s, (char *)437) != 0, htons ? htons(1) : 0, b);
    SECURITY_ATTRIBUTES si = {sizeof si, 0, TRUE};
    HANDLE m = CreateFileMappingA(INVALID_HANDLE_VALUE, &si, PAGE_READWRITE, 0, 4096, 0), no = CreateEventA(&si, 0, 0, 0), x = 0;
    int *q = MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, 4096);
    *q = 42;
    HANDLE p = CreateNamedPipeA(TUBO, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 1, 4096, 4096, 0, 0);
    printf("secondo %d\n", CreateNamedPipeA(TUBO, PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, 0, 1, 4096, 4096, 0, 0) != INVALID_HANDLE_VALUE);
    coda = CreateIoCompletionPort(p, 0, 7, 0);
    OVERLAPPED o = {0};
    BOOL ok = ConnectNamedPipe(p, &o);
    printf("aspetta %d %lu\n", ok, GetLastError());
    fflush(stdout);
    // Il figlio, con una sola delle due maniglie che si potrebbero passare.
    SIZE_T n = 0;
    InitializeProcThreadAttributeList(0, 1, 0, &n);
    STARTUPINFOEXA e = {{sizeof e}, malloc(n)};
    InitializeProcThreadAttributeList(e.lpAttributeList, 1, 0, &n);
    UpdateProcThreadAttribute(e.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &m, sizeof m, 0, 0);
    PROCESS_INFORMATION i;
    GetModuleFileNameA(0, me, sizeof me);
    snprintf(b, sizeof b, "x %llu %llu %lu", (ULONG64)(ULONG_PTR)m, (ULONG64)(ULONG_PTR)no, GetCurrentProcessId());
    CreateProcessA(me, b, 0, 0, TRUE, EXTENDED_STARTUPINFO_PRESENT, 0, 0, &e.StartupInfo, &i);
    finita("arrivato");
    memset(b, 0, sizeof b);
    ReadFile(p, b, sizeof b, 0, &o);
    finita("letto");
    printf("%s, %d\n", b, *q);
    WriteFile(p, "tre", 3, 0, &o);
    finita("scritto");
    ReadFile(p, &x, sizeof x, 0, &o);
    finita("maniglia");
    printf("vale %lu\n", WaitForSingleObject(x, 0));
    fflush(stdout);
    DisconnectNamedPipe(p);
    WaitForSingleObject(i.hProcess, INFINITE);
    return 0;
}
