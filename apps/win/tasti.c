// Prova dei tasti presi uno per uno nel Terminale, e di una riga letta dopo.
// x86_64-w64-mingw32-gcc -Os -s -Wl,--build-id=none -o apps/bin/win-tasti-x86_64.exe apps/win/tasti.c
#include <conio.h>
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>

int main(void) {
    char s[32] = "";
    while (!_kbhit()) Sleep(5);
    int a = _getch(), b = _getch(), c = _getch(), d = _getch();
    printf("%d %d %d %d\n", a, b, c, d);
    fgets(s, sizeof s, stdin);
    printf("riga %s", s);
    system("pause");
    return 5;
}
