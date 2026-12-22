#!/usr/bin/env bash
# `cpp.cpp` come lo compilerebbe Visual C++: con clang, e con le tabelle delle eccezioni di prima del 2019 (`3`) o di
# oggi (`4`, `cpp-ms4.py`). Servono clang, lld e llvm-dlltool.
# Uso: cpp-ms.sh 3|4 USCITA.exe [opzioni di clang]
set -euo pipefail
v=$1 out=$(realpath -m "$2"); shift 2; cd "$(dirname "$0")"; t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
lib() { printf '%s\n' "LIBRARY $1" EXPORTS "${@:2}" > "$t/d"; llvm-dlltool -m i386:x86-64 -d "$t/d" -l "$t/$1.lib"; }
lib KERNEL32.dll CreateThread WaitForSingleObject AddVectoredExceptionHandler RemoveVectoredExceptionHandler
lib VCRUNTIME140.dll __CxxFrameHandler3 _CxxThrowException __std_terminate __C_specific_handler __RTDynamicCast __RTtypeid __RTCastToVoid __std_type_info_compare _purecall memset
lib VCRUNTIME140_1.dll __CxxFrameHandler4
lib ucrtbase.dll printf strcmp fflush malloc calloc free exit
cc() { clang++ --target=x86_64-pc-windows-msvc "$@"; }
prog=(-DMS -O2 -fms-extensions -fexceptions -fcxx-exceptions -w "$@" cpp.cpp)
if [ "$v" = 4 ]; then
  cc "${prog[@]}" -S -o "$t/3.s"; python3 -I cpp-ms4.py "$t/3.s" "$t/4.s"; cc -c "$t/4.s" -o "$t/o.obj"
else
  cc "${prog[@]}" -c -o "$t/o.obj"
fi
lld-link /nologo /subsystem:console /entry:avvio /out:"$out" "$t/o.obj" "$t"/*.lib
