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
# I modelli di Qwen (Apache 2.0), da Docker Hub: ogni file è identificato dal suo sha256.
qwen() { # nome sha256
  [ -f "$dir/$1" ] || {
    t=$(curl -fsSL "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/qwen3.5:pull" | sed 's/.*"token":"\([^"]*\)".*/\1/')
    curl -fsSL -o "$dir/$1" -H "Authorization: Bearer $t" "https://registry-1.docker.io/v2/ai/qwen3.5/blobs/sha256:$2"
  }
  echo "$2  $dir/$1" | sha256sum -c -
}
qwen qwen3.5-0.8b-q4.gguf bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517
qwen qwen3.5-2b-q4.gguf aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223
