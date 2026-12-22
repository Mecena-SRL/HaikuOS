// Prova delle funzioni di sistema più rare (apps/hcrt/src/{shell,k32}.rs, cushion/src/win.rs): pipe, memoria condivisa, cartelle
// speciali, riga di comando, GUID, testi di COM, permessi. In `apps/bin`:
// x86_64-w64-mingw32-gcc -Os -s -o win-sistema-x86_64.exe ../win/sistema.c -lole32 -loleaut32 -lshell32 -luuid
#include <stdio.h>
#include <windows.h>
#include <shlobj.h>
static DWORD WINAPI scrive(LPVOID h) {
    DWORD n;
    Sleep(5);
    WriteFile(h, "dalla pipe", 10, &n, 0);
    CloseHandle(h);
    return n;
}
int main(void) {
    char b[64];
    DWORD n = 0, m = 0;
    HANDLE r, w;
    CreatePipe(&r, &w, 0, 0);
    HANDLE t = CreateThread(0, 0, scrive, w, 0, 0);
    ReadFile(r, b, sizeof b, &n, 0);
    BOOL altro = ReadFile(r, b + n, sizeof b - n, &m, 0);
    DWORD e = GetLastError();
    WaitForSingleObject(t, INFINITE);
    printf("%.*s, poi %d %lu\n", (int)n, b, altro, e);

    HANDLE f = CreateFileMappingA(INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 100000, "nome");
    int *a = MapViewOfFile(f, FILE_MAP_WRITE, 0, 0, 0), *c = MapViewOfFile(f, FILE_MAP_WRITE, 0, 65536, 0);
    a[65536 / 4] = 42;
    printf("vista: %d", *c);
    printf(", chiuse %d %d %d\n", UnmapViewOfFile(a), UnmapViewOfFile(c), CloseHandle(f));
    int ok = 0;
    for (int i = 0; i < 200; i++) {
        f = CreateFileMappingA(INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 64 << 20, 0);
        a = f ? MapViewOfFile(f, FILE_MAP_WRITE, 0, 0, 0) : 0;
        if (a) ok += a[1000] == 0, a[1000] = 1, UnmapViewOfFile(a);
        CloseHandle(f);
    }
    printf("riusata: %d\n", ok);

    // Un file scritto dalla memoria: si allunga quanto serve e tiene quello che ci si mette; da una copia non torna niente.
    WCHAR dove[MAX_PATH + 16];
    GetTempPathW(MAX_PATH, dove);
    HANDLE h = CreateFileW(wcscat(dove, L"vista.sav"), GENERIC_READ | GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0);
    f = CreateFileMappingW(h, 0, PAGE_READWRITE, 0, 8192, 0);
    char *q = MapViewOfFile(f, FILE_MAP_WRITE, 0, 0, 0);
    strcpy(q + 5000, "salvato");
    FlushViewOfFile(q, 0);
    SetFilePointer(h, 5000, 0, FILE_BEGIN);
    ReadFile(h, b, 8, &n, 0);
    printf("file %lu: %s", GetFileSize(h, 0), b);
    strcpy(q + 5000, "ancora");
    UnmapViewOfFile(q);
    q = MapViewOfFile(f, FILE_MAP_COPY, 0, 0, 0);
    q[5000] = 'X';
    UnmapViewOfFile(q);
    SetFilePointer(h, 5000, 0, FILE_BEGIN);
    ReadFile(h, b, 8, &n, 0);
    printf(", %s %d%d%d\n", b, CloseHandle(f), CloseHandle(h), DeleteFileW(dove));

    WCHAR *p, g[40];
    SHGetKnownFolderPath(&FOLDERID_RoamingAppData, 0, 0, &p);
    printf("%ls, c'e': %d", p + wcslen(p) - 15, GetFileAttributesW(p) == FILE_ATTRIBUTE_DIRECTORY);
    CoTaskMemFree(p);
    int k;
    WCHAR **v = CommandLineToArgvW(L"\"C:\\un posto\\a.exe\" uno \"due tre\" qu\\\"attro", &k);
    printf(", %d: %ls|%ls|%ls\n", k, v[0], v[2], v[3]);
    LocalFree(v);

    GUID x, y;
    StringFromGUID2(&FOLDERID_RoamingAppData, g, 40);
    CLSIDFromString(g, &x);
    CoCreateGuid(&y);
    BSTR s = SysAllocString(L"prova");
    printf("%ls %d %d, %u\n", g, IsEqualGUID(&x, &FOLDERID_RoamingAppData), IsEqualGUID(&x, &y), SysStringLen(s));
    SysFreeString(s);

    SID_IDENTIFIER_AUTHORITY tutti = {SECURITY_WORLD_SID_AUTHORITY};
    PSID s1, s2 = malloc(64);
    AllocateAndInitializeSid(&tutti, 1, 0, 0, 0, 0, 0, 0, 0, 0, &s1);
    CopySid(64, s2, s1);
    SECURITY_DESCRIPTOR d;
    InitializeSecurityDescriptor(&d, SECURITY_DESCRIPTOR_REVISION);
    printf("sid %d %lu %d\n", EqualSid(s1, s2), GetLengthSid(s1), SetSecurityDescriptorDacl(&d, TRUE, 0, FALSE));
    return 0;
}
