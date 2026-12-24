#!/usr/bin/env bash
# Fail when whisper.cpp was compiled for the build machine's CPU, for less than the release
# baseline, or without optimisation on Windows (all set in .github/actions/whisper-toolchain). It
# reads what CMake configured, so it also catches objects that came out of a cargo cache.
# Usage: check-whisper-cpu.sh [TARGET_DIR]
set -euo pipefail

target="${1:-target}"
case "$(uname -sm)" in
  Linux*x86_64 | MINGW*x86_64 | MSYS*x86_64) baseline="GGML_AVX2:BOOL=ON" ;;
  Linux*aarch64) baseline="GGML_CPU_ARM_ARCH:STRING=armv8.2-a+dotprod+fp16" ;;
  *) baseline="GGML_NATIVE:BOOL=OFF" ;;
esac

builds=0
status=0
while IFS= read -r cache; do
  builds=$((builds + 1))
  build=$(dirname "$cache")
  # Makefiles everywhere but Windows, a Visual Studio project there.
  flags=$(cat "$build"/ggml/src/CMakeFiles/ggml-cpu.dir/flags.make "$build"/ggml/src/ggml-cpu.vcxproj 2>/dev/null |
    grep -oE -- '-m(arch|cpu|sse|avx|fma|f16c|bmi|amx)[^ ;"]*|<EnableEnhancedInstructionSet>[^<]*' | sort -u | tr '\n' ' ' || true)
  echo "$build"
  echo "  $(grep -m1 '^GGML_NATIVE:' "$cache" | tr -d '\r'), compiler flags: ${flags:-none}"
  if ! grep -q '^GGML_NATIVE:BOOL=OFF' "$cache"; then
    echo "::error::whisper.cpp was built for the CPU of this machine (GGML_NATIVE is not OFF)"
    status=1
  elif ! grep -qF "$baseline" "$cache"; then
    echo "::error::whisper.cpp was built for less than the baseline ($baseline), which makes transcription several times slower"
    status=1
  fi
  for project in "$build"/ggml/src/ggml-base.vcxproj "$build"/ggml/src/ggml-cpu.vcxproj "$build"/src/whisper.vcxproj; do
    [ -e "$project" ] || continue
    optimization=$(sed -n "/<ItemDefinitionGroup .*'Release|/,/<\/ItemDefinitionGroup>/s/.*<Optimization>\([^<]*\).*/\1/p" "$project")
    echo "  $(basename "$project" .vcxproj) optimization: ${optimization:-none}"
    if [ "$optimization" != MaxSpeed ]; then
      echo "::error::$(basename "$project") was built without /O2, which makes transcription many times slower"
      status=1
    fi
  done
done < <(find "$target" -path '*/whisper-rs-sys*/out/build/CMakeCache.txt')

if [ "$builds" -eq 0 ]; then
  echo "::error::no whisper.cpp build under $target"
  exit 1
fi
exit "$status"
