// Prova dei controlli e dei dialoghi (apps/huser): una finestra di dialogo con uno di ogni genere.
// x86_64-w64-mingw32-windres apps/win/controlli.rc /tmp/r.o && x86_64-w64-mingw32-gcc -Os -s -mwindows -Wl,--build-id=none -o apps/bin/win-controlli-x86_64.exe apps/win/controlli.c /tmp/r.o
// Con un argomento scrive in quel file gli avvisi dei controlli e, alla fine, che cosa contengono.
#include <windows.h>
#include <stdio.h>

static FILE *f;

static void fine(HWND h) {
    char b[256];
    if (!f) return;
    for (int i = 10; i < 14; i++) { GetDlgItemTextA(h, i, b, 256); fprintf(f, "%d [%s]\n", i, b); }
    for (int i = 20; i < 26; i++) fprintf(f, "%u", IsDlgButtonChecked(h, i));
    int v[8], n = (int)SendDlgItemMessageW(h, 31, LB_GETSELITEMS, 8, (LPARAM)v);
    fprintf(f, "\nelenco %d, scelte", (int)SendDlgItemMessageW(h, 30, LB_GETCURSEL, 0, 0));
    for (int i = 0; i < n; i++) fprintf(f, " %d", v[i]);
    int righe = (int)SendDlgItemMessageW(h, 32, EM_GETLINECOUNT, 0, 0);
    *(WORD *)b = 200;
    n = (int)SendDlgItemMessageA(h, 32, EM_GETLINE, 1, (LPARAM)b);
    fprintf(f, "\nrighe %d, la seconda [%.*s]\nbarra %d\n", righe, n, b, GetScrollPos(GetDlgItem(h, 33), SB_CTL));
}

static INT_PTR CALLBACK dialogo(HWND h, UINT m, WPARAM w, LPARAM l) {
    static const char *frutta[] = {"Mele", "Pere", "Arance", "Uva", "Kiwi"};
    char b[128];
    switch (m) {
    case WM_INITDIALOG:
        for (int i = 0; i < 5; i++) SendDlgItemMessageA(h, 12, CB_ADDSTRING, 0, (LPARAM)frutta[i]);
        SendDlgItemMessageA(h, 12, CB_SETCURSEL, 1, 0);
        SendDlgItemMessageA(h, 13, CB_ADDSTRING, 0, (LPARAM) "Roma");
        SendDlgItemMessageA(h, 13, CB_ADDSTRING, 0, (LPARAM) "Bari");
        SendDlgItemMessageA(h, 13, CB_ADDSTRING, 0, (LPARAM) "Milano");
        for (int i = 0; i < 12; i++) {
            sprintf(b, "Voce %d", i + 1);
            SendDlgItemMessageA(h, 30, LB_ADDSTRING, 0, (LPARAM)b);
            SendDlgItemMessageA(h, 31, LB_ADDSTRING, 0, (LPARAM)b);
        }
        CheckRadioButton(h, 20, 22, 21);
        SetScrollRange(GetDlgItem(h, 33), SB_CTL, 0, 100, FALSE);
        SetDlgItemTextA(h, 32, "Una riga lunga abbastanza da andare a capo da sola nella casella.\r\nSeconda riga.");
        return TRUE;
    case WM_HSCROLL: {
        int p = GetScrollPos((HWND)l, SB_CTL);
        switch (LOWORD(w)) {
        case SB_LINELEFT: p -= 1; break;
        case SB_LINERIGHT: p += 1; break;
        case SB_PAGELEFT: p -= 10; break;
        case SB_PAGERIGHT: p += 10; break;
        case SB_THUMBTRACK: case SB_THUMBPOSITION: p = HIWORD(w); break;
        default: return TRUE;
        }
        SetScrollPos((HWND)l, SB_CTL, p, TRUE);
        SetDlgItemInt(h, 34, GetScrollPos((HWND)l, SB_CTL), FALSE);
        return TRUE;
    }
    case WM_COMMAND:
        if (f && LOWORD(w) != IDOK && HIWORD(w) != EN_UPDATE) fprintf(f, "%d:%d ", LOWORD(w), HIWORD(w));
        switch (LOWORD(w)) {
        case 40: {
            int r = MessageBoxW(h, L"Vuoi davvero continuare?\n\nQuesto è un avviso lungo quanto basta per andare a capo almeno una volta.", L"Avviso", MB_YESNO | MB_ICONQUESTION);
            if (f) fprintf(f, "\nrisposta %d\n", r);
            break;
        }
        case IDOK:
            if (f) fprintf(f, "\n");
            fine(h);
            EndDialog(h, 3);
            break;
        case IDCANCEL:
            EndDialog(h, 4);
        }
        return TRUE;
    }
    return FALSE;
}

int WINAPI WinMain(HINSTANCE i, HINSTANCE p, LPSTR c, int s) {
    if (__argc > 1) f = fopen(__argv[1], "wb");
    int r = (int)DialogBoxParamW(i, MAKEINTRESOURCEW(1), 0, dialogo, 0);
    if (f) fclose(f);
    return r;
}
