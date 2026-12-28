// Quello che un browser (Edge) chiede quando si scarica o si allega: un'immagine in una memoria in comune, file spostati con
// `IFileOperation`, un secondo contenuto che non c'è (`nome:altro`), un file scelto da un processo senza finestre.
// x86_64-w64-mingw32-gcc -municode -Os -s -Wl,--build-id=none -o apps/bin/win-sito-x86_64.exe apps/win/sito.c -lole32 -luuid -lgdi32 -lshell32
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>

static HANDLE crea(const WCHAR *p) { return CreateFileW(p, GENERIC_WRITE, 0, 0, CREATE_NEW, 0, 0); }

// L'altro processo: chiede un file per la finestra di chi l'ha avviato.
static int chiede(HWND di) {
    IFileOpenDialog *d; IShellItem *i; WCHAR *p = 0;
    CoCreateInstance(&CLSID_FileOpenDialog, 0, CLSCTX_ALL, &IID_IFileOpenDialog, (void **)&d);
    HRESULT r = IFileOpenDialog_Show(d, di);
    if (!r && !IFileOpenDialog_GetResult(d, &i)) IShellItem_GetDisplayName(i, SIGDN_FILESYSPATH, &p);
    printf("scelto %lx %ls\n", r, p ? p : L"");
    return 7;
}

int wmain(int n, WCHAR **v) {
    CoInitialize(0);
    if (n > 1) return chiede((HWND)(ULONG_PTR)_wtoi(v[1]));

    // Quello che si scrive nella memoria in comune si vede nell'immagine, anche se non comincia da capo.
    HANDLE m = CreateFileMappingW(INVALID_HANDLE_VALUE, 0, PAGE_READWRITE, 0, 0x20000, 0);
    DWORD *in = MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, 0), *px;
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), 8, -8, 1, 32}};
    HDC dc = CreateCompatibleDC(0);
    HBITMAP b = CreateDIBSection(dc, &bi, 0, (void **)&px, m, 0x10100);
    HGDIOBJ era = SelectObject(dc, b);
    in[0x10100 / 4 + 8 + 2] = 0x112233;
    printf("memoria %lx", GetPixel(dc, 2, 1));
    SetPixel(dc, 0, 0, 0x0000FF);
    printf(" %lx %d", in[0x10100 / 4] & 0xFFFFFF, DeleteObject(SelectObject(dc, era)));
    printf(" %d\n", CreateDIBSection(dc, &bi, 0, (void **)&px, m, 0x20000) != 0);

    CreateDirectoryW(L"C:\\tmp\\qui", 0);
    CreateDirectoryW(L"C:\\tmp\\la", 0);
    CloseHandle(crea(L"C:\\tmp\\qui\\a.txt"));
    HANDLE z = crea(L"C:\\tmp\\qui\\a.txt:Zone.Identifier");
    printf("altro %d %lu\n", z != INVALID_HANDLE_VALUE, GetLastError());
    IFileOperation *o; IShellItem *a, *d; BOOL no = 1;
    CoCreateInstance(&CLSID_FileOperation, 0, CLSCTX_ALL, &IID_IFileOperation, (void **)&o);
    SHCreateItemFromParsingName(L"C:\\tmp\\qui\\a.txt", 0, &IID_IShellItem, (void **)&a);
    SHCreateItemFromParsingName(L"C:\\tmp\\la", 0, &IID_IShellItem, (void **)&d);
    IFileOperation_SetOperationFlags(o, FOF_NO_UI);
    IFileOperation_CopyItem(o, a, d, 0, 0);
    HRESULT r = IFileOperation_MoveItem(o, a, d, L"b.txt", 0);
    int prima = GetFileAttributesW(L"C:\\tmp\\la\\b.txt") != INVALID_FILE_ATTRIBUTES;
    printf("sposta %lx %d %lx ", r, prima, IFileOperation_PerformOperations(o));
    IFileOperation_GetAnyOperationsAborted(o, &no);
    printf("%d %d %d %d\n", no, GetFileAttributesW(L"C:\\tmp\\qui\\a.txt") == INVALID_FILE_ATTRIBUTES,
        GetFileAttributesW(L"C:\\tmp\\la\\a.txt") != INVALID_FILE_ATTRIBUTES, GetFileAttributesW(L"C:\\tmp\\la\\b.txt") != INVALID_FILE_ATTRIBUTES);
    IFileOperation_MoveItem(o, a, d, L"c.txt", 0);
    printf("manca %lx\n", IFileOperation_PerformOperations(o));

    HWND w = CreateWindowExW(0, L"Static", L"Madre", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 300, 200, 0, 0, 0, 0);
    WCHAR io[300], riga[340]; DWORD fine;
    GetModuleFileNameW(0, io, 300);
    wsprintfW(riga, L"\"%ls\" %d", io, (int)(ULONG_PTR)w);
    STARTUPINFOW si = {sizeof si}; PROCESS_INFORMATION pi; MSG g;
    fflush(stdout);
    CreateProcessW(0, riga, 0, 0, TRUE, 0, 0, 0, &si, &pi);
    while (MsgWaitForMultipleObjects(1, &pi.hProcess, FALSE, INFINITE, QS_ALLINPUT) == 1)
        while (PeekMessageW(&g, 0, 0, 0, PM_REMOVE)) DispatchMessageW(&g);
    GetExitCodeProcess(pi.hProcess, &fine);
    printf("fine %lu\n", fine);
    return 0;
}
