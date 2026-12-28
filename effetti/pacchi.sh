#!/usr/bin/env bash
# Gli effetti da portare negli altri programmi, in target/pacchi: CLAP e VST3 per il sistema su cui gira, e dal
# Mac anche Audio Unit (Logic, GarageBand), con dentro sia Intel sia Apple. Lo lancia .github/workflows/effetti.yml.
set -euo pipefail
cd "$(dirname "$0")"
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
o=target/pacchi; r=target/radice
rm -rf $o $r; mkdir -p $o $r

# Una cartella di quelle del Mac: dove, tipo, nome, voci in più.
cartella() {
  mkdir -p "$1/Contents/MacOS"
  printf %s "$2????" > "$1/Contents/PkgInfo"
  cat > "$1/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleDevelopmentRegion</key><string>it</string>
<key>CFBundleExecutable</key><string>Diapason</string>
<key>CFBundleIdentifier</key><string>os.haiku.effetti.$3</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleName</key><string>$3</string>
<key>CFBundlePackageType</key><string>$2</string>
<key>CFBundleShortVersionString</key><string>$v</string>
<key>CFBundleVersion</key><string>$v</string>
<key>NSHighResolutionCapable</key><true/>
$4</dict></plist>
P
}

case "$(uname)" in
Darwin)
  export MACOSX_DEPLOYMENT_TARGET=10.13
  fai() { # dove; la famiglia sta in FAMIGLIA
    # La vista di clap-wrapper prende il nome da quando la si compila: ogni file deve avere il suo.
    for t in aarch64-apple-darwin x86_64-apple-darwin; do cargo clean --release -p clap-wrapper --target $t; cargo build --release --features fuori --target $t; done
    lipo -create -output "$1/Contents/MacOS/Diapason" target/{aarch64,x86_64}-apple-darwin/release/libdiapason.dylib
    codesign --force --sign - "$1"
  }
  p=$r/Library/Audio/Plug-Ins
  cartella $p/CLAP/Diapason.clap BNDL CLAP ""
  fai $p/CLAP/Diapason.clap
  cartella $p/VST3/Diapason.vst3 BNDL VST3 ""
  cp $p/CLAP/Diapason.clap/Contents/MacOS/Diapason $p/VST3/Diapason.vst3/Contents/MacOS/
  codesign --force --sign - $p/VST3/Diapason.vst3
  IFS=. read -r a b c <<< "$v"
  for f in Tono Volume Voce Spazio Ordine; do
    n=0 pezzi=
    while IFS='|' read -r sigla nome; do
      pezzi+="<dict><key>name</key><string>HaikuOS: $nome</string><key>description</key><string>$nome</string>
<key>factoryFunction</key><string>GetPluginFactoryAUV2_$n</string><key>manufacturer</key><string>HkOS</string>
<key>subtype</key><string>$sigla</string><key>type</key><string>aufx</string>
<key>version</key><integer>$((a * 65536 + b * 256 + c))</integer><key>sandboxSafe</key><true/></dict>
"
      n=$((n + 1))
    done < <(cargo run -q --release --example elenco -- $f)
    c1="$p/Components/Diapason $f.component"
    cartella "$c1" BNDL "$f" "<key>AudioComponents</key><array>$pezzi</array>"
    FAMIGLIA=$f fai "$c1"
  done
  # Un installatore solo: niente cartelle da cercare. Non deve inseguire copie messe altrove.
  pkgbuild --analyze --root $r target/parti.plist
  for i in $(seq 0 20); do /usr/libexec/PlistBuddy -c "Set :$i:BundleIsRelocatable false" target/parti.plist 2>/dev/null || true; done
  pkgbuild --root $r --component-plist target/parti.plist --identifier os.haiku.effetti --version "$v" --install-location / $o/Diapason-effetti-Mac.pkg
  ;;
*)
  if [[ "$(uname)" == Linux ]]; then x=libdiapason.so; dentro=$(uname -m)-linux/Diapason.so; else x=diapason.dll; dentro=x86_64-win/Diapason.vst3; export RUSTFLAGS="-C target-feature=+crt-static"; fi
  cargo build --release --features fuori
  mkdir -p "$r/Diapason.vst3/Contents/$(dirname $dentro)"
  cp target/release/$x "$r/Diapason.vst3/Contents/$dentro"
  cp target/release/$x $r/Diapason.clap
  if [[ "$(uname)" == Linux ]]; then tar -C $r -czf $o/Diapason-effetti-Linux.tar.gz .; else (cd $r && 7z a -tzip -bso0 ../pacchi/Diapason-effetti-Windows.zip .); fi
  ;;
esac
ls -la $o
