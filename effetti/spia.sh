#!/usr/bin/env bash
# Temporaneo: pluginval si ferma riaprendo i valori di un Audio Unit?
set -uo pipefail
cd "$(dirname "$0")"
mkdir -p target/foto target/pv
curl -fsSL -o target/pv/p.zip https://github.com/Tracktion/pluginval/releases/download/v1.0.4/pluginval_macOS.zip
(cd target/pv && unzip -q p.zip)
pv=target/pv/pluginval.app/Contents/MacOS/pluginval
sudo installer -pkg target/pacchi/Diapason-effetti-Mac.pkg -target /
killall -9 AudioComponentRegistrar 2>/dev/null; sleep 3; auval -a 2> /dev/null | grep -c HkOS
printf '%s\n' "Audio processing" "Open editor whilst processing" "Editor" "Editor Automation" "Automation" "Plugin programs" "Plugin info" "Editor DPI Awareness" > target/pv/no.txt
uno() { # famiglia giri
  o=target/foto/$1.txt
  "$pv" --strictness-level 5 --timeout-ms 40000 --repeat $2 --disabled-tests target/pv/no.txt --sample-rates 48000 --block-sizes 64 --validate "/Library/Audio/Plug-Ins/Components/Diapason $1.component" > $o 2>&1 & p=$!
  fermo=0 prima=0
  while kill -0 $p 2>/dev/null; do
    sleep 1; ora=$(wc -c < $o)
    if [ "$ora" = "$prima" ]; then fermo=$((fermo + 1)); else fermo=0; fi
    prima=$ora
    if [ $fermo = 15 ]; then sample $p 1 -file target/foto/$1-s.txt > /dev/null 2>&1; fi
  done
  wait $p; e=$?
  { echo "ESITO $1: $e stati provati $(grep -c 'Starting tests in: pluginval / Plugin state' $o) in $SECONDS s"
    if [ -f target/foto/$1-s.txt ]; then grep "FAILED" $o; sed -n '/Call graph/,/Binary Images/p' target/foto/$1-s.txt | cut -c1-240 | head -120; fi; } > target/foto/$1-esito.txt
}
for f in Tono Spazio Volume; do uno $f 120 & done
wait
cat target/foto/*-esito.txt
