#!/bin/sh
# Scarica i modelli piccoli che il sistema porta con sé, controllati col loro sha256.
set -e
dir=${1:-modelli}
mkdir -p "$dir"
prendi() { # nome url sha256
  [ -f "$dir/$1" ] || curl -fsSL -o "$dir/$1" "$2"
  echo "$3  $dir/$1" | sha256sum -c -
}
prendi volti-sface.onnx https://huggingface.co/opencv/face_recognition_sface/resolve/main/face_recognition_sface_2021dec_int8.onnx \
  2b0e941e6f16cc048c20aee0c8e31f569118f65d702914540f7bfdc14048d78a
# Il modello di base di Qwen (Apache 2.0), da Docker Hub: il file è identificato dal suo sha256.
q=bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517
[ -f "$dir/qwen3.5-0.8b-q4.gguf" ] || {
  t=$(curl -fsSL "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/qwen3.5:pull" | sed 's/.*"token":"\([^"]*\)".*/\1/')
  curl -fsSL -o "$dir/qwen3.5-0.8b-q4.gguf" -H "Authorization: Bearer $t" "https://registry-1.docker.io/v2/ai/qwen3.5/blobs/sha256:$q"
}
echo "$q  $dir/qwen3.5-0.8b-q4.gguf" | sha256sum -c -
