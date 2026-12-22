# Librerie libere che il Mac ha di suo

I programmi del Mac le cercano in `/usr/lib`. Qui ci sono quelle dei loro autori, per Mac Intel, come sono nei pacchetti di conda-forge
(canale `osx-64`), senza modifiche. Non sono copie di Apple.

| File | Che cos'è | Pacchetto | Licenza | SHA-256 |
|---|---|---|---|---|
| `libc++.1.dylib` | C++ di LLVM 23.1.7 | `libcxx-23.1.7-h88b51c2_0` | Apache 2.0 con eccezione LLVM (`LICENSE-libc++.txt`) | `996ed309660b46b90a1a1555ca2c632e3f610541b9e8b06ea5c9770d9c2e009f` |
| `libz.1.dylib` | zlib 1.3.2 | `libzlib-1.3.2-ha1762fc_4` | zlib (`LICENSE-zlib.txt`) | `29cd739fcfbc9fcd296d0e5c78d5b11c0566425ec282ce5ed2097397e49dece9` |

Quello che sta sotto al C++ (eccezioni, tipi, `new`) è nostro: `../src/cxx.rs`.
