# Il kernel di prova dei programmi Windows in build/win.img (da test-win.sh e test-win-app.sh).
mkdir -p build
if [ -z "${PRONTO:-}" ]; then
  KERNEL_FEATURES=win-test bash scripts/build.sh > build/win-build.log 2>&1 || { tail -20 build/win-build.log; echo "FALLITO build"; exit 1; }
  cp build/haikuos.img build/win.img
fi
