// Prova di Apri e Salva (apps/huser/src/comdlg.rs): il programma vede solo i file che la persona sceglie.
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-apri-x86_64.exe apps/win/apri.c -lcomdlg32
// A apre un file, M più d'uno, S salva, P salva passando da un file provvisorio. Il titolo dice com'è andata.
#include <windows.h>
#include <commdlg.h>
#include <stdio.h>

// Quanti file vede nella cartella di `f`.
static int vicini(const char *f) {
    char d[MAX_PATH];
    WIN32_FIND_DATAA x;
    int n = 0;
    strcpy(d, f);
    strcpy(strrchr(d, '\\') + 1, "*.*");
    HANDLE h = FindFirstFileA(d, &x);
    if (h == INVALID_HANDLE_VALUE) return 0;
    do n += x.cFileName[0] != '.'; while (FindNextFileA(h, &x));
    FindClose(h);
    return n;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    static char f[2048], t[64], b[2300], c[64];
    OPENFILENAMEA o = {.lStructSize = sizeof o, .hwndOwner = h, .lpstrFile = f, .nMaxFile = sizeof f, .lpstrFileTitle = t, .nMaxFileTitle = sizeof t, .lpstrDefExt = "txt",
        .lpstrFilter = "File di testo (*.txt)\0*.txt\0Pagine (*.htm; *.md)\0*.htm;*.md\0Tutti i file\0*.*\0", .nFilterIndex = 1, .Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT};
    if (m == WM_DESTROY) return PostQuitMessage(0), 0;
    if (m != WM_CHAR) return DefWindowProcA(h, m, w, l);
    *f = 0;
    if (w == 'a') {
        if (!GetOpenFileNameA(&o)) return SetWindowTextA(h, CommDlgExtendedError() ? "errore" : "niente");
        FILE *i = fopen(f, "rb");
        size_t n = i ? fread(c, 1, 15, i) : 0;
        c[n] = 0;
        if (i) fclose(i);
        sprintf(b, "%s|%s|%s|%d|%lu|%d", t, f + o.nFileOffset, f + o.nFileExtension, vicini(f), o.nFilterIndex, (int)strcspn(c, "\r\n"));
    } else if (w == 'm') {
        o.Flags |= OFN_ALLOWMULTISELECT;
        o.nFilterIndex = 3;
        if (!GetOpenFileNameA(&o)) return SetWindowTextA(h, "niente");
        int n = 0, k = 0;
        for (char *p = f + strlen(f) + 1; *p; p += strlen(p) + 1, n++) {
            sprintf(b, "%s\\%s", f, p);
            k += GetFileAttributesA(b) != INVALID_FILE_ATTRIBUTES;
        }
        sprintf(b, "%d file, ne vede %d", n, k);
    } else if (w == 's' || w == 'p') {
        o.lpstrTitle = "Salva la prova";
        strcpy(f, w == 's' ? "prova" : "C:\\prova.txt");
        if (!GetSaveFileNameA(&o)) return SetWindowTextA(h, "niente");
        sprintf(b, w == 's' ? "%s" : "%s.tmp", f);
        FILE *i = fopen(b, "wb");
        int ok = i && fputs(w == 's' ? "ciao" : "ciao di nuovo", i) >= 0;
        if (i) fclose(i);
        if (w == 'p') ok = ok && MoveFileExA(b, f, MOVEFILE_REPLACE_EXISTING);
        sprintf(b, "%s %d", t, ok);
    } else return 0;
    return SetWindowTextA(h, b);
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR c, int s) {
    WNDCLASSA k = {.lpfnWndProc = proc, .hInstance = i, .hCursor = LoadCursor(0, IDC_ARROW), .hbrBackground = (HBRUSH)(COLOR_WINDOW + 1), .lpszClassName = "Apri"};
    RegisterClassA(&k);
    CreateWindowA("Apri", "Apri", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 420, 240, 0, 0, i, 0);
    MSG m;
    while (GetMessageA(&m, 0, 0, 0) > 0) TranslateMessage(&m), DispatchMessageA(&m);
    return 0;
}
