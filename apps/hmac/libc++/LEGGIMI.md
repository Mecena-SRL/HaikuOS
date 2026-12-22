# libc++ di LLVM

`libc++.1.dylib` è la libreria del C++ di LLVM 23.1.7 per il Mac Intel, com'è nel pacchetto `libcxx-23.1.7-h88b51c2_0` di conda-forge
(canale `osx-64`), senza modifiche. Licenza Apache 2.0 con eccezione LLVM: vedi `LICENSE.TXT`. Non è la libreria di Apple.

SHA-256: `996ed309660b46b90a1a1555ca2c632e3f610541b9e8b06ea5c9770d9c2e009f`.

Quello che le sta sotto (eccezioni, tipi, `new`) è nostro: `../src/cxx.rs`.
