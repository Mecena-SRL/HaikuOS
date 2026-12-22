// Prova della scelta di una cartella e di Apri e Salva nella forma nuova (apps/huser/src/shell.rs).
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-cartella-x86_64.exe apps/win/cartella.c -lole32 -lshell32 -luuid
// B sceglie una cartella come i programmi vecchi, C come quelli nuovi, O apre più file, S salva. Il titolo dice com'è andata.
#define COBJMACROS
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>

// Quante cose ci sono in `d`; e ci scrive un file.
static void usa(HWND h, const char *d) {
    char b[600];
    WIN32_FIND_DATAA x;
    int n = 0;
    sprintf(b, "%s\\*", d);
    HANDLE f = FindFirstFileA(b, &x);
    if (f != INVALID_HANDLE_VALUE) { do n += x.cFileName[0] != '.'; while (FindNextFileA(f, &x)); FindClose(f); }
    sprintf(b, "%s\\scritto.txt", d);
    FILE *o = fopen(b, "w");
    if (o) fputs("da fuori", o), fclose(o);
    sprintf(b, "%s: %d%s", strrchr(d, '\\') + 1, n, o ? "" : ", non scrive");
    SetWindowTextA(h, b);
}
static void nuova(HWND h, int c) {
    IFileDialog *d;
    IShellItem *i;
    IShellItemArray *v;
    WCHAR *p, *q;
    char b[600];
    DWORD f, n;
    COMDLG_FILTERSPEC t[] = {{L"Testo", L"*.txt"}, {L"Tutti", L"*.*"}};
    if (CoCreateInstance(c == 's' ? &CLSID_FileSaveDialog : &CLSID_FileOpenDialog, 0, CLSCTX_ALL, &IID_IFileDialog, (void **)&d)) { SetWindowTextA(h, "non c'e'"); return; }
    IFileDialog_GetOptions(d, &f);
    IFileDialog_SetOptions(d, f | FOS_FORCEFILESYSTEM | (c == 'c' ? FOS_PICKFOLDERS : c == 'o' ? FOS_ALLOWMULTISELECT : 0));
    IFileDialog_SetTitle(d, L"La forma nuova");
    if (c != 'c') IFileDialog_SetFileTypes(d, 2, t);
    if (c == 's') IFileDialog_SetFileName(d, L"nuovo"), IFileDialog_SetDefaultExtension(d, L"txt");
    HRESULT r = IFileDialog_Show(d, h);
    if (r == HRESULT_FROM_WIN32(ERROR_CANCELLED)) SetWindowTextA(h, "niente");
    else if (r) SetWindowTextA(h, "errore");
    else if (c == 'o') {
        IFileOpenDialog *o;
        IFileDialog_QueryInterface(d, &IID_IFileOpenDialog, (void **)&o);
        IFileOpenDialog_GetResults(o, &v);
        IShellItemArray_GetCount(v, &n);
        IShellItemArray_GetItemAt(v, n - 1, &i);
        IShellItem_GetDisplayName(i, SIGDN_NORMALDISPLAY, &p);
        sprintf(b, "%lu, %ls", n, p);
        SetWindowTextA(h, b);
        CoTaskMemFree(p);
        IShellItem_Release(i);
        IShellItemArray_Release(v);
        IFileOpenDialog_Release(o);
    } else {
        IFileDialog_GetResult(d, &i);
        IShellItem_GetDisplayName(i, SIGDN_FILESYSPATH, &p);
        IShellItem_GetDisplayName(i, SIGDN_NORMALDISPLAY, &q);
        sprintf(b, "%ls", p);
        if (c == 'c') usa(h, b);
        else {
            FILE *o = fopen(b, "w");
            if (o) fputs("nuovo", o), fclose(o);
            sprintf(b, "%ls %d", q, o != 0);
            SetWindowTextA(h, b);
        }
        CoTaskMemFree(p);
        CoTaskMemFree(q);
        IShellItem_Release(i);
    }
    f = IFileDialog_Release(d);
    if (f) SetWindowTextA(h, "resta in giro");
}
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_DESTROY) return PostQuitMessage(0), 0;
    if (m != WM_CHAR) return DefWindowProcA(h, m, w, l);
    if (w == 'b') {
        char d[MAX_PATH], nome[MAX_PATH];
        BROWSEINFOA b = {.hwndOwner = h, .pszDisplayName = nome, .lpszTitle = "Dove metto le copie?"};
        LPITEMIDLIST p = SHBrowseForFolderA(&b);
        if (!p) return SetWindowTextA(h, "niente");
        if (SHGetPathFromIDListA(p, d) && !strcmp(strrchr(d, '\\') + 1, nome)) usa(h, d);
        CoTaskMemFree(p);
    } else nuova(h, w);
    return 0;
}
int WINAPI WinMain(HINSTANCE i, HINSTANCE x, LPSTR a, int s) {
    char d[MAX_PATH];
    WNDCLASSA c = {.lpfnWndProc = proc, .hInstance = i, .lpszClassName = "cartella", .hbrBackground = (HBRUSH)(COLOR_WINDOW + 1)};
    RegisterClassA(&c);
    CoInitializeEx(0, COINIT_APARTMENTTHREADED);
    SHGetFolderPathA(0, CSIDL_APPDATA, 0, 0, d);
    CreateWindowA("cartella", GetFileAttributesA(d) == FILE_ATTRIBUTE_DIRECTORY ? d : "senza cartella", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 420, 200, 0, 0, i, 0);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0)) TranslateMessage(&m), DispatchMessageA(&m);
    CoUninitialize();
    return 0;
}
