// Stampare: che stampante c'è, com'è il foglio, due pagine (la seconda larga e a colori) e un lavoro lasciato a metà.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-stampa-x86_64.exe apps/win/stampa.c -lgdi32 -lcomdlg32 -lwinspool
#include <windows.h>
#include <winspool.h>
#include <stdio.h>

static void foglio(HDC d) {
    printf("foglio %d x %d, %d per pollice, %d x %d mm, tipo %d\n", GetDeviceCaps(d, HORZRES), GetDeviceCaps(d, VERTRES),
        GetDeviceCaps(d, LOGPIXELSX), GetDeviceCaps(d, HORZSIZE), GetDeviceCaps(d, VERTSIZE), GetDeviceCaps(d, TECHNOLOGY));
}
static void scrive(HDC d, const WCHAR *s) {
    HFONT f = CreateFontW(-48 * GetDeviceCaps(d, LOGPIXELSY) / 72, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, L"Segoe UI");
    HGDIOBJ o = SelectObject(d, f);
    TextOutW(d, 300, 300, s, lstrlenW(s));
    DeleteObject(SelectObject(d, o));
}

int main(void) {
    DWORD serve = 0, quante = 0, n = 64;
    WCHAR nome[64], carte[64 * 8];
    static BYTE b[2048];
    printf("%d %ls\n", GetDefaultPrinterW(nome, &n), nome);
    EnumPrintersW(PRINTER_ENUM_LOCAL, 0, 2, 0, 0, &serve, &quante);
    printf("%d %d\n", GetLastError() == ERROR_INSUFFICIENT_BUFFER, EnumPrintersW(PRINTER_ENUM_LOCAL, 0, 2, b, sizeof b, &serve, &quante));
    PRINTER_INFO_2W *p = (void *)b;
    printf("%ls, %ls, foglio %d\n", p->pPrinterName, p->pPortName, p->pDevMode->dmPaperSize);
    int c = DeviceCapabilitiesW(nome, 0, DC_PAPERNAMES, carte, 0);
    for (int i = 0; i < c; i++) printf("%ls ", carte + 64 * i);
    puts("");

    PRINTDLGW q = {.lStructSize = sizeof q, .Flags = PD_RETURNDC | PD_SELECTION, .nCopies = 3};
    printf("dialogo %d", PrintDlgW(&q));
    printf(" %lx\n", q.Flags);
    HDC d = q.hDC;
    foglio(d);
    DOCINFOW i = {.cbSize = sizeof i, .lpszDocName = L"C:\\casa\\Prova.txt"};
    printf("prima: %d, ", StartPage(d));
    printf("%d ", StartDocW(d, &i));
    printf("%d\n", StartPage(d));
    scrive(d, L"Pagina uno");
    Rectangle(d, 100, 100, 2380, 3408);
    MoveToEx(d, 100, 100, 0);
    scrive(d, L"Pagina uno");
    printf("fine pagina %d\n", EndPage(d));

    DEVMODEW *m = GlobalLock(q.hDevMode);
    m->dmOrientation = DMORIENT_LANDSCAPE;
    m->dmFields |= DM_ORIENTATION;
    ResetDCW(d, m);
    foglio(d);
    StartPage(d);
    HBRUSH r = CreateSolidBrush(RGB(200, 30, 30));
    FillRect(d, &(RECT){1000, 1000, 1500, 1500}, r);
    printf("%d ", EndPage(d));
    printf("%d\n", EndDoc(d));

    printf("%d ", StartDocW(d, &i));
    printf("%d ", StartPage(d));
    printf("%d\n", AbortDoc(d));
    printf("%d\n", EndDoc(d));
    DeleteDC(d);
    return 0;
}
