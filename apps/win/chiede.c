// Quello che un programma grande (Chromium) chiede al sistema prima di fidarsene: maniglie in sola lettura, che cosa sono, chi
// è la persona, blocchi e ore senza passare dal sistema, COM filo per filo, e i tasti battuti più in fretta di quanto li legga.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-chiede-x86_64.exe apps/win/chiede.c -lole32 -lntdll
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <objbase.h>
#include <winternl.h>
#include <stdio.h>

static ULONG puo(HANDLE h) {
    ULONG o[14] = {0};
    return NtQueryObject(h, 0, o, sizeof o, 0) ? 0 : o[1];
}

static DWORD WINAPI libero(void *p) {
    APTTYPE t; APTTYPEQUALIFIER q;
    printf("filo %d", CoGetApartmentType(&t, &q) == CO_E_NOTINITIALIZED);
    CoInitializeEx(0, COINIT_MULTITHREADED);
    CoGetApartmentType(&t, &q);
    printf(" %d\n", t);
    CoUninitialize();
    return 0;
}

static LRESULT CALLBACK finestra(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_CHAR) { printf("%c%d ", (char)w, GetKeyState(VK_SHIFT) < 0); if (w == 'd') PostQuitMessage(0); return 0; }
    return DefWindowProcW(h, m, w, l);
}

int main(void) {
    HANDLE me = GetCurrentProcess(), z, r, f, g;
    // Una zona e un file, poi le stesse cose in sola lettura.
    z = CreateFileMappingW(INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 4096, L"Local\\");
    DuplicateHandle(me, z, me, &r, FILE_MAP_READ, 0, 0);
    int *a = MapViewOfFile(z, FILE_MAP_WRITE, 0, 0, 0), *b = MapViewOfFile(r, FILE_MAP_READ, 0, 0, 0);
    *a = 7;
    printf("zona %lx %lx, %d, scrivere %d\n", puo(z), puo(r), *b, MapViewOfFile(r, FILE_MAP_WRITE, 0, 0, 0) != 0);
    f = CreateFileW(L"solo.txt", GENERIC_READ | GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0);
    DuplicateHandle(me, f, me, &g, FILE_GENERIC_READ, 0, 0);
    DWORD n = 0, m = 0;
    BOOL si = WriteFile(f, "ciao", 4, &n, 0);
    BOOL no = WriteFile(g, "male", 4, &m, 0);
    printf("file %d, %d %d, errore %lu\n", (puo(g) & 2) == 0 && (puo(f) & 2), si, no, GetLastError());
    no = DuplicateHandle(me, g, me, &f, GENERIC_WRITE, 0, 0);
    printf("ancora %d %lu\n", no, GetLastError());
    struct { UNICODE_STRING t; ULONG resto[22]; WCHAR nome[32]; } tipo;
    NtQueryObject(r, 2, &tipo, sizeof tipo, 0);
    printf("%ls, posti %d\n", tipo.t.Buffer, ((ULONG_PTR)a | (ULONG_PTR)b | (ULONG_PTR)VirtualAlloc(0, 1, MEM_RESERVE, PAGE_NOACCESS)) % 65536 == 0);

    // Chi è: una persona che non è amministratore.
    HANDLE t; DWORD su = 9, k = 0; char id[256];
    OpenProcessToken(me, TOKEN_QUERY, &t);
    GetTokenInformation(t, TokenElevation, &su, 4, &k);
    GetTokenInformation(t, TokenIntegrityLevel, id, sizeof id, &k);
    SID *s = ((TOKEN_MANDATORY_LABEL *)id)->Label.Sid;
    printf("elevato %lu, livello %lx, corto %d\n", su, s->SubAuthority[0], GetTokenInformation(t, TokenUser, id, 4, &k) == 0 && GetLastError() == 122 && k > 16);

    // Blocchi e ore.
    SRWLOCK l = SRWLOCK_INIT;
    BOOL x = TryAcquireSRWLockExclusive(&l), y = TryAcquireSRWLockExclusive(&l);
    ReleaseSRWLockExclusive(&l);
    INIT_ONCE una = INIT_ONCE_STATIC_INIT; BOOL prima, dopo; void *v = 0;
    InitOnceBeginInitialize(&una, 0, &prima, 0);
    InitOnceComplete(&una, 0, (void *)0x1230);
    InitOnceBeginInitialize(&una, 0, &dopo, &v);
    printf("blocco %d %d %d, una volta %d %d %p\n", x, y, TryAcquireSRWLockExclusive(&l), prima, dopo, v);
    LARGE_INTEGER c, d, h; ULONGLONG da = GetTickCount64();
    QueryPerformanceFrequency(&h); QueryPerformanceCounter(&c); Sleep(50); QueryPerformanceCounter(&d);
    LONGLONG ms = (d.QuadPart - c.QuadPart) * 1000 / h.QuadPart, vero = GetTickCount64() - da;
    printf("ore %d\n", ms >= 49 && ms <= vero + 20);

    // COM: ogni filo dice come entra.
    APTTYPE q; APTTYPEQUALIFIER u;
    HRESULT uno = CoInitializeEx(0, COINIT_APARTMENTTHREADED), due = CoInitializeEx(0, COINIT_APARTMENTTHREADED), tre = CoInitializeEx(0, COINIT_MULTITHREADED);
    CoGetApartmentType(&q, &u);
    printf("com %lx %lx %lx, %d\n", uno, due, tre, q);
    fflush(stdout);
    WaitForSingleObject(CreateThread(0, 0, libero, 0, 0, 0), INFINITE);

    // I tasti sono già arrivati tutti quando si comincia a leggerli.
    WNDCLASSW w = {.lpfnWndProc = finestra, .lpszClassName = L"tasti"};
    RegisterClassW(&w);
    CreateWindowW(L"tasti", L"Tasti", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 200, 100, 0, 0, 0, 0);
    MSG e;
    for (int giu = 0; !giu; Sleep(1)) giu = GetAsyncKeyState('D') < 0;
    while (GetMessageW(&e, 0, 0, 0) > 0) { TranslateMessage(&e); DispatchMessageW(&e); }
    printf("\n");
    return 0;
}
