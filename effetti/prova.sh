#!/usr/bin/env bash
# I controlli ufficiali sugli effetti già impacchettati da `pacchi.sh`: CLAP e VST3 ovunque, e sul Mac quello di
# Apple, dopo averli installati. Poi le finestre: `pluginval` le apre e le chiude mentre suona, `ospite` ci mette
# la mano, e la foto di una resta in target/foto. La prima volta scarica e compila gli attrezzi.
set -euo pipefail
cd "$(dirname "$0")"
so=$(uname); case $so in Darwin) so=macOS; dove=target/radice/Library/Audio/Plug-Ins/CLAP; vst=target/radice/Library/Audio/Plug-Ins/VST3 ;; Linux) dove=target/radice; vst=$dove ;; *) so=Windows; dove=target/radice; vst=$dove ;; esac
# Senza uno schermo se ne prende uno finto.
[ $so = Linux ] && [ -z "${DISPLAY:-}" ] && exec xvfb-run -a -s "-screen 0 1280x800x24" ./prova.sh
c=target/clap-validator
[ -d $c ] || git clone -q --depth 1 https://github.com/free-audio/clap-validator $c
cargo build -q --release --manifest-path $c/Cargo.toml
$c/target/release/clap-validator -v error validate --only-failed $dove/Diapason.clap

pv=target/pluginval
if [ ! -d $pv ]; then
  mkdir -p $pv
  curl -fsSL -o $pv/p.zip "https://github.com/Tracktion/pluginval/releases/download/v1.0.4/pluginval_$so.zip"
  (cd $pv && if [ $so = Windows ]; then 7z x -bso0 p.zip; else unzip -q p.zip; fi)
fi
case $so in macOS) pv+=/pluginval.app/Contents/MacOS/pluginval ;; Windows) pv+=/pluginval.exe ;; *) pv+=/pluginval; chmod +x $pv ;; esac
apri() { # che cosa
  if "$pv" --strictness-level 5 --sample-rates 48000 --block-sizes 64,512 --validate "$1" > target/pluginval.txt 2>&1; then echo "$1: le finestre si aprono"; else grep -v "^$" target/pluginval.txt | tail -40; return 1; fi
}

ex=target/release/examples
[ $so = macOS ] && export CARGO_BUILD_TARGET=aarch64-apple-darwin && ex=target/$CARGO_BUILD_TARGET/release/examples
cargo build -q --release --example ospite
mkdir -p target/foto
for e in $(cargo run -q --release --example elenco -- nomi); do $ex/ospite "$e" 1.5 > /dev/null; done
echo "la mano arriva in tutte le finestre"
$ex/ospite compressore 8 & o=$!
sleep 6
case $so in
macOS) screencapture -x target/foto/macOS.png ;;
Linux) import -window root target/foto/Linux.png || true ;;
Windows) powershell -Command 'Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b = New-Object Drawing.Bitmap 1024,768; [Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size); $b.Save("target/foto/Windows.png")' ;;
esac || echo "niente foto"
wait $o

case $so in
Linux)
  apri "$(pwd)/$vst/Diapason.vst3"
  s=target/vst3sdk
  if [ ! -d $s ]; then
    git clone -q --depth 1 https://github.com/steinbergmedia/vst3sdk $s
    git -C $s submodule -q update --init --depth 1 base cmake pluginterfaces public.sdk
    # Dell'ospite di prova serve solo chi controlla, non quello con la finestra.
    echo 'add_subdirectory(validator)' > $s/public.sdk/samples/vst-hosting/CMakeLists.txt
    cmake -S $s -B $s/b -DCMAKE_BUILD_TYPE=Release -DSMTG_ENABLE_VSTGUI_SUPPORT=OFF -DSMTG_ENABLE_VST3_PLUGIN_EXAMPLES=OFF > /dev/null
  fi
  cmake --build $s/b --target validator -j > /dev/null
  "$(find $s/b -name validator -type f -perm -u+x | head -1)" -e $vst/Diapason.vst3 | tail -4
  ;;
Windows) apri "$(cygpath -w "$(pwd)/$vst/Diapason.vst3")" ;;
macOS)
  sudo installer -pkg target/pacchi/Diapason-effetti-Mac.pkg -target /
  killall -9 AudioComponentRegistrar 2>/dev/null || true
  sleep 3
  auval -a | grep HkOS
  for f in Tono Volume Voce Spazio Ordine; do
    while IFS='|' read -r sigla nome; do
      if auval -strict -v aufx "$sigla" HkOS > "target/auval-$sigla.txt" 2>&1; then echo "$nome: passa"; else echo "$nome: NON passa"; tail -40 "target/auval-$sigla.txt"; male=1; fi
    done < <(cargo run -q --release --example elenco -- $f)
    apri "/Library/Audio/Plug-Ins/Components/Diapason $f.component" || male=1
  done
  apri /Library/Audio/Plug-Ins/VST3/Diapason.vst3
  [ -z "${male:-}" ]
  ;;
esac
