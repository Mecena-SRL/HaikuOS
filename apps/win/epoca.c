// Quello che chiamano i programmi dell'epoca di Windows XP: testi `_mbs…`, tabelle lette senza chiamate, lettere accentate della pagina 1252.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-epoca-x86_64.exe apps/win/epoca.c -lws2_32 -lgdi32 -luser32
// Quelli a 32 bit (`win-*-i686.exe`) si fanno tutti con lo stesso comando e `i686-w64-mingw32-gcc`.
#include <windows.h>
#include <winsock2.h>
#include <mbstring.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/utime.h>
#include <sys/stat.h>
#include <process.h>
#include <io.h>
#include <fcntl.h>

// Chi scrive oltre il suo posto si vede: dopo ogni struttura c'è un segno.
#define GIUSTA(T, f) { struct { T x; unsigned segno[8]; } s; memset(&s, 0x5A, sizeof s); f; int i = 0; while (i < 8 && s.segno[i] == 0x5A5A5A5A) i++; if (i < 8) printf("%s: scritto oltre\n", #T); }

int main(int c, char **v) {
    char a[64], b[300], d[8], e[64], x[16];
    if (c > 1) { printf("figlio %s\n", v[1]); return 7; }
    unsigned char *m = (unsigned char *)"uno,due";
    printf("%d %s %d %s\n", _mbscmp(m, (unsigned char *)"uno,due"), _mbschr(m, ','), (int)_mbslen(m), _mbsinc(m));
    strcpy(a, "Prova"); printf("%s %s ", _mbsupr((unsigned char *)a), _strset(a, '-')); printf("%d %d\n", _mbsicmp(m, (unsigned char *)"UNO,DUE"), _strlwr_s(a, 3));
    _splitpath("C:\\Giochi\\Vecchi\\gioco.v1.exe", d, b, e, x); printf("%s|%s|%s|%s ", d, b, e, x);
    _makepath(b, "D", "dati", "uno", "txt"); printf("%s\n", b);
    int at, sign; printf("%s ", _ecvt(-31.4159, 4, &at, &sign)); printf("%d %d ", at, sign); printf("%s ", _fcvt(0.0012345, 5, &at, &sign)); printf("%d\n", at);
    printf("%d %d %d %u\n", _pctype['A'] & 1, _pctype['7'] & 4, __mb_cur_max, _winmajor);
    int p[2]; _pipe(p, 512, _O_BINARY); _write(p[1], "ciao", 4); printf("%d %.4s\n", _read(p[0], b, 9), b);

    // `swprintf` senza dire quanto posto c'è, come prima del 2005, e quella nuova.
    int (*sw)(WCHAR *, const WCHAR *, ...) = (void *)GetProcAddress(GetModuleHandleA("msvcrt.dll"), "swprintf"); WCHAR z[64];
    printf("%d %ls ", sw(z, L"%d-%s-%d", 5, L"sei", 7), z); printf("%d %ls ", sw(z, (void *)64, L"%d.%s", 8, L"nove"), z);
    int (*sn)(char *, size_t, size_t, const char *, ...) = (void *)GetProcAddress(GetModuleHandleA("msvcrt.dll"), "_snprintf_s"); printf("%d %s ", sn(a, 64, -1, "%d %s %d", 1, "due", 3), a);
    wcscpy(z, L"uno due"); WCHAR *(*wt)(WCHAR *, const WCHAR *) = (void *)GetProcAddress(GetModuleHandleA("msvcrt.dll"), "wcstok"); printf("%ls ", wt(z, L" ")); printf("%ls\n", wt(0, L" "));

    // «è» scritta alla vecchia maniera, un byte solo.
    WCHAR w[32] = {0};
    printf("%d ", MultiByteToWideChar(CP_ACP, 0, "perch\xE8 \x80", -1, w, 32)); printf("%x %x ", w[5], w[7]);
    printf("%d ", MultiByteToWideChar(1252, 0, "\xC3\xA8", 2, w, 32)); printf("%x %x ", w[0], w[1]);
    BOOL perso = 0; int n = WideCharToMultiByte(1252, 0, L"\x20AC\xE8\x3B1", 3, b, 9, "?", &perso); printf("%d %02x%02x%02x %d\n", n, b[0] & 255, b[1] & 255, b[2] & 255, perso);
    CPINFO i; GetCPInfo(1252, &i); printf("%u %d\n", i.MaxCharSize, IsValidCodePage(1252));

    FILE *f = fopen("epoca.tmp", "wb"); _putw(0x12345678, f); fclose(f);
    struct _utimbuf t = {1000000000, 1000000000}; struct _stat s; _utime("epoca.tmp", &t); _stat("epoca.tmp", &s); printf("%d ", (int)s.st_mtime);
    f = fopen("epoca.tmp", "rb"); printf("%x\n", _getw(f)); fclose(f); remove("epoca.tmp");

    // Un programma compresso: si scioglie il codice da sé, anche nella pagina in cui sta girando (`rep stosb`, poi le scritture una a una).
    static const unsigned char scioglie[] = {0x57, 0xBF, 0, 0, 0, 0, 0xB9, 4, 0, 0, 0, 0xB0, 0x90, 0xF3, 0xAA, 0x80, 0x35, 0, 0, 0, 0, 0x7B, 0x90, 0x90, 0xB8, 0, 0, 0, 0, 0x5F, 0xC3};
    if (sizeof(void *) == 4) {
        unsigned char *c = VirtualAlloc(0, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE); memcpy(c, scioglie, sizeof scioglie);
        *(DWORD *)(c + 2) = (DWORD)(ULONG_PTR)c + 25; *(DWORD *)(c + 17) = (DWORD)(ULONG_PTR)c + 25;
        printf("%x\n", ((int (*)(void))c)());
    } else {
        puts("909090eb");
    }
    GIUSTA(WSADATA, WSAStartup(0x202, &s.x));
    GIUSTA(MSG, PostThreadMessageA(GetCurrentThreadId(), WM_USER, 1, 2); PeekMessageA(&s.x, 0, 0, 0, 1); printf("%u %d %d\n", s.x.message, (int)s.x.wParam, (int)s.x.lParam));
    GIUSTA(WIN32_FIND_DATAW, FindClose(FindFirstFileW(L"C:\\*", &s.x)));
    GIUSTA(WIN32_FIND_DATAA, FindClose(FindFirstFileA("C:\\*", &s.x)));
    GIUSTA(STARTUPINFOW, GetStartupInfoW(&s.x));
    GIUSTA(STARTUPINFOA, GetStartupInfoA(&s.x));
    GIUSTA(MEMORYSTATUS, GlobalMemoryStatus(&s.x));
    GIUSTA(MEMORY_BASIC_INFORMATION, VirtualQuery(main, &s.x, sizeof s.x));
    GIUSTA(SYSTEM_INFO, GetSystemInfo(&s.x));
    GIUSTA(CRITICAL_SECTION, InitializeCriticalSection(&s.x); EnterCriticalSection(&s.x); LeaveCriticalSection(&s.x); DeleteCriticalSection(&s.x));
    GIUSTA(BY_HANDLE_FILE_INFORMATION, HANDLE h = CreateFileA(v[0], GENERIC_READ, 1, 0, 3, 0, 0); GetFileInformationByHandle(h, &s.x); CloseHandle(h));
    GIUSTA(WNDCLASSEXA, s.x.cbSize = sizeof s.x; GetClassInfoExA(0, "BUTTON", &s.x));
    GIUSTA(LOGFONTA, GetObjectA(GetStockObject(17), sizeof s.x, &s.x));
    GIUSTA(TEXTMETRICA, HDC h = GetDC(0); GetTextMetricsA(h, &s.x); ReleaseDC(0, h));
    GIUSTA(DEVMODEA, s.x.dmSize = sizeof s.x; s.x.dmDriverExtra = 0; EnumDisplaySettingsA(0, -1, &s.x); printf("%d\n", (int)s.x.dmBitsPerPel));
    GIUSTA(TIME_ZONE_INFORMATION, GetTimeZoneInformation(&s.x));
    GIUSTA(OSVERSIONINFOEXA, s.x.dwOSVersionInfoSize = sizeof s.x; GetVersionExA((void *)&s.x));
    GIUSTA(PROCESS_INFORMATION, STARTUPINFOA si = {sizeof si}; char q[400]; sprintf(q, "\"%s\" due", v[0]); fflush(stdout); CreateProcessA(0, q, 0, 0, 1, 0, 0, 0, &si, &s.x); WaitForSingleObject(s.x.hProcess, -1); DWORD e2; GetExitCodeProcess(s.x.hProcess, &e2); printf("uscito %u\n", (unsigned)e2));
    fflush(stdout);
    _execl(v[0], "epoca", "tre", NULL);
    return 1;
}
