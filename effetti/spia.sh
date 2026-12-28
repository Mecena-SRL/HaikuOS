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
prova() { # nome giri
  for f in Tono Spazio Volume; do
    o=target/foto/$1-$f.txt
    "$pv" --strictness-level 5 --timeout-ms 40000 --repeat $2 --disabled-tests target/pv/no.txt --sample-rates 48000 --block-sizes 64 --validate "/Library/Audio/Plug-Ins/Components/Diapason $f.component" > $o 2>&1 & p=$!
    fermo=0 prima=0
    while kill -0 $p 2>/dev/null; do
      sleep 1; ora=$(wc -c < $o)
      if [ "$ora" = "$prima" ]; then fermo=$((fermo + 1)); else fermo=0; fi
      prima=$ora
      if [ $fermo = 12 ]; then sample $p 1 -file target/foto/s.txt > /dev/null 2>&1; fi
    done
    wait $p; echo "ESITO $1 $f: $? stati provati $(grep -c 'Starting tests in: pluginval / Plugin state' $o)"
    if [ -f target/foto/s.txt ]; then grep "FAILED" $o; sed -n '/Call graph/,/Binary Images/p' target/foto/s.txt | cut -c1-240 | head -150; rm target/foto/s.txt; fi
  done
}
HK_SUBITO=1 prova prima 40
prova dopo 40
