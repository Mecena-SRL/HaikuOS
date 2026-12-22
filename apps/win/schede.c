// Prova delle impostazioni a schede e dei file di shell32 (apps/huser/src/{sheet,files}.rs).
// x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-schede-x86_64.exe apps/win/schede.c -lcomctl32 -lgdi32
// Il titolo dice l'ultima cosa successa.
#include <windows.h>
#include <commctrl.h>
#include <prsht.h>
#include <shellapi.h>
#include <stdio.h>

static HWND finestra;
static char storia[200];

// Un modello di dialogo fatto a mano: `n` pagine con una casella da spuntare e una di testo.
static WORD *parola(WORD *p, const char *s) {
    while ((*p++ = *s++));
    return p;
}
static WORD modelli[2][200];
static void modello(int i, const char *titolo, int alto) {
    WORD *p = modelli[i];
    *(DLGTEMPLATE *)p = (DLGTEMPLATE){WS_CHILD | WS_CAPTION | WS_DISABLED | DS_SETFONT, 0, 2, 0, 0, 180, alto};
    p = (WORD *)((char *)p + 18);
    *p++ = 0, *p++ = 0;
    p = parola(p, titolo);
    *p++ = 8, p = parola(p, "MS Shell Dlg");
    for (int k = 0; k < 2; k++) {
        p = (WORD *)(((ULONG_PTR)p + 3) & ~3);
        *(DLGITEMTEMPLATE *)p = (DLGITEMTEMPLATE){WS_CHILD | WS_VISIBLE | WS_TABSTOP | (k ? WS_BORDER : BS_AUTOCHECKBOX), 0, 8, 10 + 18 * k, 120, 12, 10 + k};
        p = (WORD *)((char *)p + 18);
        *p++ = 0xFFFF, *p++ = k ? 0x81 : 0x80;
        p = parola(p, k ? titolo : "Una scelta");
        *p++ = 0;
    }
}
static INT_PTR CALLBACK pagina(HWND h, UINT m, WPARAM w, LPARAM l) {
    static const char *nomi[] = {"davanti", "lascia", "applica", "annulla"};
    if (m == WM_INITDIALOG) SetWindowLongPtrA(h, DWLP_USER, ((PROPSHEETPAGEA *)l)->lParam);
    int io = (int)GetWindowLongPtrA(h, DWLP_USER);
    if (m == WM_COMMAND && LOWORD(w) == 10) PropSheet_Changed(GetParent(h), h);
    if (m != WM_NOTIFY) return FALSE;
    int c = (int)((NMHDR *)l)->code;
    if (c <= PSN_FIRST && c >= PSN_FIRST - 3) sprintf(storia + strlen(storia), "%s%d ", nomi[PSN_FIRST - c], io);
    char b[20];
    GetDlgItemTextA(h, 11, b, sizeof b);
    // Con «no» nella casella la pagina non si può lasciare.
    SetWindowLongPtrA(h, DWLP_MSGRESULT, c == PSN_KILLACTIVE && !strcmp(b, "no"));
    SetWindowTextA(finestra, storia);
    return TRUE;
}
static void impostazioni(void) {
    PROPSHEETPAGEA p[2] = {{sizeof *p, PSP_DLGINDIRECT}, {sizeof *p, PSP_DLGINDIRECT | PSP_USETITLE}};
    modello(0, "Generali", 60), modello(1, "Altro", 90);
    for (int i = 0; i < 2; i++) p[i].pResource = (void *)modelli[i], p[i].pfnDlgProc = pagina, p[i].lParam = i + 1;
    p[1].pszTitle = "Avanzate";
    PROPSHEETHEADERA s = {sizeof s, PSH_PROPSHEETPAGE, finestra, 0};
    s.pszCaption = "Impostazioni", s.nPages = 2, s.ppsp = p;
    *storia = 0;
    INT_PTR r = PropertySheetA(&s);
    sprintf(storia + strlen(storia), "= %d", (int)r);
    SetWindowTextA(finestra, storia);
}
static int ce(const char *p) { return GetFileAttributesA(p) != INVALID_FILE_ATTRIBUTES; }
static void file(void) {
    SHFILEOPSTRUCTA o = {0, FO_COPY, "uno\0", "due\0", FOF_NOCONFIRMATION};
    CreateDirectoryA("uno", 0), CreateDirectoryA("uno\\sotto", 0);
    fclose(fopen("uno\\sotto\\a.txt", "w"));
    int a = SHFileOperationA(&o), b = ce("due\\sotto\\a.txt");
    o = (SHFILEOPSTRUCTA){0, FO_MOVE, "due\\sotto\\*.txt\0", "uno\0", FOF_NOCONFIRMATION};
    int c = SHFileOperationA(&o), d = ce("uno\\a.txt") && !ce("due\\sotto\\a.txt");
    o = (SHFILEOPSTRUCTA){finestra, FO_DELETE, "uno\0due\0", 0, FOF_ALLOWUNDO};
    int e = SHFileOperationA(&o);
    sprintf(storia, "%d%d %d%d %d%d%d%d", a, b, c, d, e, o.fAnyOperationsAborted, ce("uno"), ce("due"));
    SetWindowTextA(finestra, storia);
}
static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_PAINT) {
        PAINTSTRUCT p;
        HDC d = BeginPaint(h, &p);
        const char *nomi[] = {"foglio.txt", "cartella", "programma.exe", "archivio.7z", "C:\\"};
        for (int i = 0; i < 5; i++) {
            SHFILEINFOA f, g;
            HIMAGELIST grandi = (HIMAGELIST)SHGetFileInfoA(nomi[i], i == 1 ? FILE_ATTRIBUTE_DIRECTORY : 0, &f, sizeof f, SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX | SHGFI_TYPENAME | SHGFI_DISPLAYNAME);
            HIMAGELIST piccole = (HIMAGELIST)SHGetFileInfoA(nomi[i], i == 1 ? FILE_ATTRIBUTE_DIRECTORY : 0, &g, sizeof g, SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX | SHGFI_SMALLICON);
            char b[400];
            ImageList_Draw(grandi, f.iIcon, d, 12, 10 + 40 * i, ILD_TRANSPARENT);
            ImageList_Draw(piccole, g.iIcon, d, 56, 18 + 40 * i, ILD_TRANSPARENT);
            sprintf(b, "%s: %s", f.szDisplayName, f.szTypeName);
            TextOutA(d, 84, 18 + 40 * i, b, strlen(b));
        }
        EndPaint(h, &p);
        return 0;
    }
    if (m == WM_KEYDOWN && w == 'I') impostazioni();
    if (m == WM_KEYDOWN && w == 'F') file();
    if (m == WM_DESTROY) PostQuitMessage(0);
    return DefWindowProcA(h, m, w, l);
}
int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR a, int s) {
    WNDCLASSA c = {0, proc, 0, 0, i, 0, 0, (HBRUSH)(COLOR_WINDOW + 1), 0, "schede"};
    MSG m;
    RegisterClassA(&c);
    finestra = CreateWindowA("schede", "Schede", WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, 0, 420, 300, 0, 0, i, 0);
    while (GetMessageA(&m, 0, 0, 0) > 0) TranslateMessage(&m), DispatchMessageA(&m);
    return 0;
}
