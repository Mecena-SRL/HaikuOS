#!/bin/sh
# Scarica i modelli piccoli che il sistema porta con sé, controllati col loro sha256.
set -e
dir=${1:-modelli}
mkdir -p "$dir"
prendi() { # nome url sha256
  [ -f "$dir/$1" ] || curl -fsSL -o "$dir/$1" "$2"
  echo "$3  $dir/$1" | sha256sum -c -
}
prendi volti.onnx https://huggingface.co/opencv/face_recognition_sface/resolve/main/face_recognition_sface_2021dec_int8.onnx \
  2b0e941e6f16cc048c20aee0c8e31f569118f65d702914540f7bfdc14048d78a
