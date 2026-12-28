#!/usr/bin/env bash
# Temporaneo: dove si ferma pluginval sull'Audio Unit.
set -uo pipefail
cd "$(dirname "$0")"
mkdir -p target/foto target/pv
curl -fsSL -o target/pv/p.zip https://github.com/Tracktion/pluginval/releases/download/v1.0.4/pluginval_macOS.zip
(cd target/pv && unzip -q p.zip)
pv=target/pv/pluginval.app/Contents/MacOS/pluginval
sudo installer -pkg target/pacchi/Diapason-effetti-Mac.pkg -target /
killall -9 AudioComponentRegistrar 2>/dev/null; sleep 3; auval -a | grep HkOS
(cargo build -q --release --example ospite && for e in compressore equalizzatore; do target/release/examples/ospite $e 6 & o=$!; sleep 4; screencapture -x target/foto/$e.png; wait $o; sips -s format jpeg -s formatOptions 70 target/foto/$e.png --out target/foto/$e.jpg > /dev/null; echo "FOTO $e"; base64 -b 200 -i target/foto/$e.jpg; echo "FINE $e"; done) 2> /dev/null
for giro in 1 2 3; do
  for f in Tono Spazio Volume; do
    o=target/foto/$f-$giro.txt
    "$pv" --strictness-level 5 --timeout-ms 40000 --sample-rates 48000 --block-sizes 64,512 --validate "/Library/Audio/Plug-Ins/Components/Diapason $f.component" > $o 2>&1 & p=$!
    fermo=0 prima=0
    while kill -0 $p 2>/dev/null; do
      sleep 2; ora=$(wc -c < $o)
      if [ "$ora" = "$prima" ]; then fermo=$((fermo + 1)); else fermo=0; fi
      prima=$ora
      if [ $fermo = 8 ]; then sample $p 2 -file target/foto/$f-$giro-sample.txt > /dev/null 2>&1; fi
    done
    wait $p; echo "$f $giro: $?"; grep -c "Starting tests in" $o
    if [ -f target/foto/$f-$giro-sample.txt ]; then grep "Testing plugin\|Started validating\|FAILED" $o; tail -5 $o; sed -n '/Call graph/,/Binary Images/p' target/foto/$f-$giro-sample.txt | cut -c1-260 | head -250; rm target/foto/$f-$giro-sample.txt; fi
  done
done
