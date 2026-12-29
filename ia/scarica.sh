#!/bin/sh
# Scarica i modelli piccoli che il sistema porta con sé, controllati col loro sha256.
set -e
dir=${1:-modelli}
mkdir -p "$dir"
# Prima dalla nostra copia, la release «modelli-N» (N in ia/VERSIONE, .github/workflows/modelli.yml); se manca, dalla fonte.
nostra=https://github.com/Mecena-SRL/HaikuOS/releases/download/modelli-$(cat "$(dirname "$0")/VERSIONE")
scarica() { curl -fsSL --retry 4 --retry-delay 30 --retry-all-errors --max-time 900 -o "$@"; }
copia() { curl -fsSL --retry 3 --max-time 900 -o "$dir/$1" "$nostra/$1"; }
prendi() { # nome url sha256
  [ -f "$dir/$1" ] || copia "$1" || scarica "$dir/$1" "$2"
  echo "$3  $dir/$1" | sha256sum -c -
}
prendi volti-sface.onnx https://huggingface.co/opencv/face_recognition_sface/resolve/main/face_recognition_sface_2021dec_int8.onnx \
  2b0e941e6f16cc048c20aee0c8e31f569118f65d702914540f7bfdc14048d78a
# I modelli di Qwen (Apache 2.0), da Docker Hub: ogni file è identificato dal suo sha256.
qwen() { # nome sha256
  [ -f "$dir/$1" ] || copia "$1" || {
    t=$(curl -fsSL "https://auth.docker.io/token?service=registry.docker.io&scope=repository:ai/qwen3.5:pull" | sed 's/.*"token":"\([^"]*\)".*/\1/')
    scarica "$dir/$1" -H "Authorization: Bearer $t" "https://registry-1.docker.io/v2/ai/qwen3.5/blobs/sha256:$2"
  }
  echo "$2  $dir/$1" | sha256sum -c -
}
qwen qwen3.5-0.8b-q4.gguf bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517
qwen qwen3.5-2b-q4.gguf aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223
# OCR: PP-OCRv6 small (Apache 2.0, PaddleOCR).
v6=https://huggingface.co/PaddlePaddle/PP-OCRv6_small
prendi ocr-trova-v6.onnx ${v6}_det_onnx/resolve/main/inference.onnx d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e
prendi ocr-leggi-v6.onnx ${v6}_rec_onnx/resolve/main/inference.onnx 5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634
prendi ocr-caratteri-v6.yml ${v6}_rec_onnx/resolve/main/inference.yml ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1
# Ascolto: Whisper base (MIT, OpenAI) a 8 bit.
wh=https://huggingface.co/onnx-community/whisper-base/resolve/main
prendi ascolto-codifica-base.onnx $wh/onnx/encoder_model_int8.onnx ca6177401f86a2c6b4dc5f7fc02fbca680678906bd0c22f6d89f0b80f124253f
prendi ascolto-scrivi-base.onnx $wh/onnx/decoder_model_int8.onnx c859636f4463dd5a9ea752546c6c7badeb48ab3e22b340cafef08a15552fcb2e
prendi ascolto-vocabolario-base.json $wh/vocab.json 50d6a919f0a0601d56a04eb583c780d18553aa388254ba3158eb6a00f13e2c1a
