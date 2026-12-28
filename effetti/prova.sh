#!/usr/bin/env bash
# I controlli ufficiali sugli effetti già impacchettati da `pacchi.sh`: CLAP ovunque, VST3 su Linux, e sul Mac
# quello di Apple, dopo averli installati. La prima volta scarica e compila gli attrezzi.
set -euo pipefail
cd "$(dirname "$0")"
c=target/clap-validator
[ -d $c ] || git clone -q --depth 1 https://github.com/free-audio/clap-validator $c
cargo build -q --release --manifest-path $c/Cargo.toml
dove=target/radice
[ "$(uname)" = Darwin ] && dove+=/Library/Audio/Plug-Ins/CLAP
$c/target/release/clap-validator -v error validate --only-failed $dove/Diapason.clap
case "$(uname)" in
Linux)
  s=target/vst3sdk
  if [ ! -d $s ]; then
    git clone -q --depth 1 https://github.com/steinbergmedia/vst3sdk $s
    git -C $s submodule -q update --init --depth 1 base cmake pluginterfaces public.sdk
    # Dell'ospite di prova serve solo chi controlla, non quello con la finestra.
    echo 'add_subdirectory(validator)' > $s/public.sdk/samples/vst-hosting/CMakeLists.txt
    cmake -S $s -B $s/b -DCMAKE_BUILD_TYPE=Release -DSMTG_ENABLE_VSTGUI_SUPPORT=OFF -DSMTG_ENABLE_VST3_PLUGIN_EXAMPLES=OFF > /dev/null
  fi
  cmake --build $s/b --target validator -j > /dev/null
  "$(find $s/b -name validator -type f -perm -u+x | head -1)" -e target/radice/Diapason.vst3 | tail -4
  ;;
Darwin)
  sudo installer -pkg target/pacchi/Diapason-effetti-Mac.pkg -target /
  killall -9 AudioComponentRegistrar 2>/dev/null || true
  sleep 3
  auval -a | grep HkOS
  for f in Tono Volume Voce Spazio Ordine; do
    while IFS='|' read -r sigla nome; do
      if auval -strict -v aufx "$sigla" HkOS > "target/auval-$sigla.txt" 2>&1; then echo "$nome: passa"; else echo "$nome: NON passa"; tail -40 "target/auval-$sigla.txt"; male=1; fi
    done < <(cargo run -q --release --example elenco -- $f)
  done
  [ -z "${male:-}" ]
  ;;
esac
