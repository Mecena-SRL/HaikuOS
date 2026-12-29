# Librerie libere che il Mac ha di suo

I programmi del Mac le cercano in `/usr/lib`. Qui ci sono quelle dei loro autori, per Mac Intel e per Apple Silicon, come sono nei pacchetti di
conda-forge (canali `osx-64` e `osx-arm64`), senza modifiche. Non sono copie di Apple.

| File | Che cos'è | Pacchetto | Licenza | SHA-256 |
|---|---|---|---|---|
| `libc++.1.dylib` | C++ di LLVM 23.1.7 | `libcxx-23.1.7-h88b51c2_0` | Apache 2.0 con eccezione LLVM (`LICENSE-libc++.txt`) | `996ed309660b46b90a1a1555ca2c632e3f610541b9e8b06ea5c9770d9c2e009f` |
| `libc++.1.arm64.dylib` | la stessa, per Apple Silicon | `libcxx-23.1.7-hc645fd0_0` | come sopra | `d452b5aa703e32b736c35328dfce31d4852c167b8d64b2bdecf235d74ac8b5ec` |
| `libz.1.dylib` | zlib 1.3.2 | `libzlib-1.3.2-ha1762fc_4` | zlib (`LICENSE-zlib.txt`) | `29cd739fcfbc9fcd296d0e5c78d5b11c0566425ec282ce5ed2097397e49dece9` |
| `libz.1.arm64.dylib` | la stessa, per Apple Silicon | `libzlib-1.3.2-hd9a3630_4` | come sopra | `79dc1cc8f92bd61dfaad26459175a1019268d286de8283cfa28b3f34679591a6` |

Quello che sta sotto al C++ (eccezioni, tipi, `new`) è nostro: `../src/cxx.rs`.
