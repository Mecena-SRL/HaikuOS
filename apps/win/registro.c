// Prova del registro (`apps/hcrt/src/reg.rs`): con un argomento scrive, senza rilegge quello che ha trovato. In `apps/bin`:
// x86_64-w64-mingw32-gcc -Os -s -o win-registro-x86_64.exe ../win/registro.c -ladvapi32 -lshlwapi
#include <stdio.h>
#include <windows.h>
#include <shlwapi.h>
#define APP "Software\\Prova\\Registro"
int main(int n, char **a) {
    HKEY k, s;
    DWORD come = 0, tipo = 0, v = 0, q = sizeof v;
    char t[64];
    WCHAR w[64];
    if (n > 1) {
        LSTATUS e = RegOpenKeyExA(HKEY_CURRENT_USER, APP, 0, KEY_READ, &k);
        RegCreateKeyExA(HKEY_CURRENT_USER, APP, 0, 0, 0, KEY_ALL_ACCESS, 0, &k, &come);
        RegSetValueExA(k, "Nome", 0, REG_SZ, (BYTE *)"perch\xC3\xA9 no", 11);
        RegSetValueExW(k, L"Larghezza", 0, REG_DWORD, (BYTE *)&(DWORD){640}, 4);
        RegSetValueExW(k, L"larghezza", 0, REG_DWORD, (BYTE *)&(DWORD){800}, 4);
        RegSetValueExA(k, "Dove", 0, REG_EXPAND_SZ, (BYTE *)"%OS%\\qui", 9);
        RegSetValueExA(k, "Via", 0, REG_BINARY, (BYTE *)"\0\1\2", 3);
        LSTATUS via = RegDeleteValueA(k, "via");
        printf("prima %ld, creata %lu, via %ld %ld\n", e, come, via, RegDeleteValueA(k, "via"));
        for (int i = 0; i < 3; i++) {
            sprintf(t, "Recenti\\File %d", i);
            RegCreateKeyA(k, t, &s);
            for (int j = 0; j < 200; j++) RegSetValueExA(s, 0, 0, REG_DWORD, (BYTE *)&j, 4);
            RegCloseKey(s);
        }
        LSTATUS piena = RegDeleteKeyA(k, "Recenti");
        printf("piena %ld, vuota %ld\n", piena, RegDeleteKeyA(k, "Recenti\\File 1"));
        RegCloseKey(k);
        return 0;
    }
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"SOFTWARE\\prova\\registro", 0, KEY_READ, &k)) return puts("non c'e'"), 1;
    RegQueryValueExA(k, "larghezza", 0, &tipo, (BYTE *)&v, &q);
    q = 4;
    LSTATUS corto = RegQueryValueExA(k, "Nome", 0, 0, (BYTE *)t, &q);
    printf("%lu %lu, corto %ld %lu", tipo, v, corto, q);
    q = sizeof w;
    RegQueryValueExW(k, L"nome", 0, 0, (BYTE *)w, &q);
    printf(", %lu %d", q, w[5] == 0xE9);
    q = sizeof t;
    RegGetValueA(HKEY_CURRENT_USER, APP, "Dove", RRF_RT_REG_SZ, &tipo, t, &q);
    printf(", %s %lu\n", t, tipo);
    DWORD chiavi, valori, lungo;
    RegQueryInfoKeyA(k, 0, 0, 0, &chiavi, &lungo, 0, &valori, 0, 0, 0, 0);
    printf("chiavi %lu (%lu), valori %lu:", chiavi, lungo, valori);
    for (DWORD i = 0; q = sizeof t, !RegEnumValueA(k, i, t, &q, 0, 0, 0, 0); i++) printf(" %s", t);
    RegOpenKeyA(k, "Recenti", &s);
    for (DWORD i = 0; q = sizeof t, !RegEnumKeyExA(s, i, t, &q, 0, 0, 0, 0); i++) printf(", %s", t);
    q = sizeof t;
    RegGetValueA(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", "CurrentBuild", RRF_RT_ANY, 0, t, &q);
    DWORD tolta = SHDeleteKeyA(HKEY_CURRENT_USER, "Software\\Prova");
    printf("\nversione %s, tolta %lu %ld\n", t, tolta, RegOpenKeyA(HKEY_CURRENT_USER, APP, &s));
    return 0;
}
