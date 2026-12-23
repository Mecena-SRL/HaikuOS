// Prova di `shlwapi` (apps/hcrt/src/path.rs) e delle funzioni di sistema a cui si risponde «qui no».
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-percorsi-x86_64.exe apps/win/percorsi.c -lshlwapi
#define _WIN32_WINNT 0x0600
#include <windows.h>
#include <shlwapi.h>
#include <stdio.h>

typedef void (*Fine)(void);
extern Fine __dllonexit(Fine, Fine **, Fine **);
static void uno(void) { printf("uno"); }
static void due(void) { printf("due "); }

int main(void) {
    char a[MAX_PATH], b[MAX_PATH];
    WCHAR w[MAX_PATH];
#define P(s, f) (strcpy(a, s), f, printf("%s|", a))
    printf("%s|%s|%s|%s|\n", PathFindFileNameA("C:\\uno\\due.txt"), PathFindFileNameA("C:\\uno\\"), PathFindExtensionA("a.b\\c.tar.gz"), PathFindExtensionA("a.b\\c"));
    P("C:\\uno\\due.txt", PathRemoveFileSpecA(a)); P("C:\\due.txt", PathRemoveFileSpecA(a)); P("due", PathRemoveFileSpecA(a));
    P("C:\\uno.txt", PathRemoveExtensionA(a)); P("C:\\uno.txt", PathRenameExtensionA(a, ".bak")); P("uno", PathAddExtensionA(a, 0)); puts("");
    P("C:\\uno\\due", PathStripPathA(a)); P("C:\\uno", PathAddBackslashA(a)); P("C:\\uno\\", PathRemoveBackslashA(a)); P("C:\\", PathRemoveBackslashA(a));
    P("due parole", PathQuoteSpacesA(a)); P("\"due parole\"", PathUnquoteSpacesA(a)); P("\\\\pc\\dati\\x", PathStripToRootA(a)); P("C:\\a b.exe -x", PathRemoveArgsA(a)); puts("");
    P("", PathCombineA(a, "C:\\uno\\due", "..\\tre.txt")); P("", PathCombineA(a, "C:\\uno", "\\tre")); P("", PathCombineA(a, "C:\\uno", "D:\\x")); P("C:\\uno\\", PathAppendA(a, "\\due\\.\\tre")); P("", PathCanonicalizeA(a, "C:\\a\\..\\..\\b")); puts("");
    printf("%d%d%d %d%d%d %d%d %d%d %d\n", PathIsRelativeA("a\\b"), PathIsRelativeA("C:\\b"), PathIsRelativeA("\\b"), PathIsRootA("C:\\"), PathIsRootA("C:\\a"), PathIsRootA("\\"), PathIsUNCA("\\\\a\\b"), PathIsUNCA("C:\\"),
        PathFileExistsA("."), PathFileExistsA("C:\\manca"), PathIsDirectoryA("."));
    printf("%d%d%d%d\n", PathMatchSpecA("Foto.JPG", "*.png; *.jpg"), PathMatchSpecA("abc", "a?c"), PathMatchSpecA("abc", "a*d"), PathMatchSpecW(L"a.b.c", L"*.c"));
    DWORD n = MAX_PATH;
    PathCompactPathExA(a, "C:\\una\\cartella molto lunga\\nome.txt", 24, 0);
    PathCreateFromUrlA("file:///C:/due%20parole/a.txt", b, &n, 0);
    printf("%s|%s|%d%d\n", a, b, PathIsURLA("https://x.example"), PathIsURLA("C:\\x"));
    printf("%s|%s|%s|%d %d %d %d\n", StrStrIA("Uno Due Tre", "due"), StrRChrA("a/b/c", 0, '/'), StrChrA("a=b", '='), StrCmpIA("ABC", "abc"), StrCmpNIA("ABx", "aby", 2), StrCmpW(L"a", L"b"), StrCmpLogicalW(L"foto 9", L"foto 10"));
    int x;
    P("  ciao. ", StrTrimA(a, " ."));
    x = StrToIntExA("0x1F", STIF_SUPPORT_HEX, &x) ? x : -1;
    printf("%d %d|", x, StrToIntA("-12abc"));
    printf("%s|", StrFormatByteSizeA(900, a, 64)); printf("%s|", StrFormatByteSize64A(1500, a, 64)); printf("%s|", StrFormatByteSize64A(98765432, a, 64)); printf("%s\n", StrFormatByteSize64A(5368709120, a, 64));
    char *d = StrDupA("copia"); printf("%s\n", d); LocalFree(d);
    // Chi si è si può chiedere, ma privilegi da noi non ce ne sono; e il resto che manca, detto come lo direbbe Windows.
    HANDLE t = 0; LUID l; WIN32_FIND_STREAM_DATA s;
    int no = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &t) && !LookupPrivilegeValueA(0, "SeLockMemoryPrivilege", &l) && !AdjustTokenPrivileges(t, 0, 0, 0, 0, 0);
    HANDLE f = FindFirstStreamW(L"C:\\Windows", FindStreamInfoStandard, &s, 0);
    printf("%d %d %lu ", no, f == INVALID_HANDLE_VALUE, GetLastError());
    printf("%d %d\n", OpenEventW(EVENT_ALL_ACCESS, 0, L"manca") == 0, (int)GetLargePageMinimum());
    FILE *g = fopen("percorsi.txt", "w"); fputs("dodici byte!", g); fclose(g);
    GetFullPathNameW(L"percorsi.txt", MAX_PATH, w, 0);
    printf("%lu ", GetCompressedFileSizeW(w, 0));
    printf("%d ", MoveFileWithProgressW(w, L"altro.txt", 0, 0, MOVEFILE_REPLACE_EXISTING));
    printf("%d%d\n", PathFileExistsW(w), DeleteFileA("altro.txt"));
    Fine *da = malloc(8), *a2 = da;
    __dllonexit(uno, &da, &a2); __dllonexit(due, &da, &a2);
    while (a2 > da) (*--a2)();
    puts("");
    return 0;
}
