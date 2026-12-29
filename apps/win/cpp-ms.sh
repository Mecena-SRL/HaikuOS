#!/usr/bin/env bash
# `cpp.cpp` come lo compilerebbe Visual C++: con clang, e con le tabelle delle eccezioni di prima del 2019 (`3`) o di
# oggi (`4`, `cpp-ms4.py`), o a 32 bit (`32`). Servono clang, lld e llvm-dlltool.
# Uso: cpp-ms.sh 3|4|32 USCITA.exe [opzioni di clang]
set -euo pipefail
v=$1 out=$(realpath -m "$2"); shift 2; cd "$(dirname "$0")"; t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
arch=x86_64 macchina=i386:x86-64
# A 32 bit le funzioni di Windows dicono quanti byte tolgono (`@24`), che nella libreria non ci sono (`-k`).
[ "$v" = 32 ] && arch=i686 macchina=i386
f() { [ "$v" = 32 ] && echo "$1@$2" || echo "$1"; }
lib() { printf '%s\n' "LIBRARY $1" EXPORTS "${@:2}" > "$t/d"; llvm-dlltool -k -m $macchina -d "$t/d" -l "$t/$1.lib"; }
lib KERNEL32.dll $(f CreateThread 24) $(f WaitForSingleObject 8) $(f AddVectoredExceptionHandler 8) $(f RemoveVectoredExceptionHandler 4)
lib VCRUNTIME140.dll __CxxFrameHandler3 $(f _CxxThrowException 8) __std_terminate __C_specific_handler _except_handler3 _except_handler4_common __RTDynamicCast __RTtypeid __RTCastToVoid __std_type_info_compare _purecall memset
lib VCRUNTIME140_1.dll __CxxFrameHandler4
lib ucrtbase.dll printf strcmp fflush malloc calloc free exit
cc() { clang++ --target=$arch-pc-windows-msvc "$@"; }
prog=(-DMS -O2 -fms-extensions -fexceptions -fcxx-exceptions -w "$@" cpp.cpp)
if [ "$v" = 4 ]; then
  cc "${prog[@]}" -S -o "$t/3.s"; python3 -I cpp-ms4.py "$t/3.s" "$t/4.s"; cc -c "$t/4.s" -o "$t/o.obj"
else
  cc "${prog[@]}" -c -o "$t/o.obj"
fi
lld-link /nologo /safeseh:no /subsystem:console /entry:avvio /out:"$out" "$t/o.obj" "$t"/*.lib
