// Prova di un programma che ne avvia altri: canali, ambiente, codice d'uscita, fine forzata, `system` e `_popen`.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-figli-x86_64.exe apps/win/figli.c
#include <windows.h>
#include <process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char me[MAX_PATH], b[256];

static int figlio(int n, char **v) {
    char s[64] = "";
    if (!strcmp(v[1], "dormi")) Sleep(INFINITE);
    if (!strcmp(v[1], "leggi")) fgets(s, sizeof s, stdin);
    printf("figlio '%s' '%s' %s%s\n", v[1], n > 2 ? v[2] : "", s, getenv("PROVA") ? getenv("PROVA") : "-");
    return 300;
}

int main(int n, char **v) {
    if (n > 1) return figlio(n, v);
    GetModuleFileNameA(0, me, sizeof me);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION p;
    DWORD c = 0, k;
    HANDLE r, w, r2, w2;
    // Coi canali di qui: gli si scrive, e si legge quello che dice.
    CreatePipe(&r, &w, 0, 0);
    CreatePipe(&r2, &w2, 0, 0);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = r;
    si.hStdOutput = w2;
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    snprintf(b, sizeof b, "\"%s\" leggi \"due parole\"", me);
    printf("avviato %d\n", CreateProcessA(0, b, 0, 0, TRUE, 0, "PROVA=sua\0", 0, &si, &p));
    CloseHandle(r);
    CloseHandle(w2);
    WriteFile(w, "ciao\n", 5, &k, 0);
    CloseHandle(w);
    memset(b, 0, sizeof b);
    for (int at = 0; ReadFile(r2, b + at, sizeof b - 1 - at, &k, 0) && k; at += k);
    printf("dice: %s", b);
    WaitForSingleObject(p.hProcess, INFINITE);
    GetExitCodeProcess(p.hProcess, &c);
    printf("uscito %lu, numero %d\n", c, GetProcessId(p.hProcess) == p.dwProcessId || c == 300);
    // Uno che non finisce, fermato da qui.
    si.dwFlags = 0;
    snprintf(b, sizeof b, "%s dormi", me);
    CreateProcessA(me, b, 0, 0, FALSE, 0, 0, 0, &si, &p);
    k = WaitForSingleObject(p.hProcess, 20);
    GetExitCodeProcess(p.hProcess, &c);
    printf("dorme %d %lu, ", k == WAIT_TIMEOUT, c);
    TerminateProcess(p.hProcess, 7);
    k = WaitForSingleObject(p.hProcess, INFINITE);
    GetExitCodeProcess(p.hProcess, &c);
    printf("fermato %lu %lu\n", k, c);
    // La libreria C.
    _putenv("PROVA=mia");
    fflush(stdout);
    snprintf(b, sizeof b, "\"%s\" uno", me);
    printf("system %d\n", system(b));
    FILE *f = _popen(b, "r");
    char s[64] = "";
    fgets(s, sizeof s, f);
    k = _pclose(f);
    printf("popen %lu: %s", k, s);
    printf("spawn %d\n", (int)_spawnl(_P_WAIT, me, "figli", "tre", NULL));
    k = CreateProcessA(0, "non-esiste --help", 0, 0, FALSE, 0, 0, 0, &si, &p);
    printf("manca %lu %lu\n", k, GetLastError());
    return 0;
}
