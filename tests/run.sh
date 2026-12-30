#!/usr/bin/env bash
# Behavior, golden-image and compile-error tests.
#
#   tests/run.sh [--sanitize] [--update]
#
# behavior/*.tsx  each "// @test COMMAND..." line runs the app from scratch with those
#                 commands (see hosts/headless/main.cpp)
# golden/*.tsx    the first frame is compared with the .png next to it; --update rewrites it
# errors/*.tsx    must fail to compile, reporting every "// @error LINE: TEXT"
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tests="$root/tests"; build="$root/build/tests"; options=(); update=
for a in "$@"; do
  case "$a" in
    --sanitize) build="$root/build/tests-sanitize"; options+=(-DRNG_SANITIZE=ON -DCMAKE_BUILD_TYPE=RelWithDebInfo) ;;
    --update) update=1 ;;
    *) echo "unknown option $a" >&2; exit 1 ;;
  esac
done
export ASAN_OPTIONS=detect_leaks=0  # GPU drivers leak at exit
export CC="${CC:-clang}" CXX="${CXX:-clang++}"
failed=0; passed=0
mkdir -p "$build"
pass() { passed=$((passed + 1)); }
fail() { failed=$((failed + 1)); echo "FAIL $1"; sed 's/^/    /' <<<"$2"; }

cmake -S "$root" -B "$build" -DRNG_TESTS=ON ${options[@]+"${options[@]}"} >"$build.log" 2>&1 || { cat "$build.log"; exit 1; }
cmake --build "$build" -j "$(getconf _NPROCESSORS_ONLN)" >"$build.log" 2>&1 || { tail -60 "$build.log"; exit 1; }

for t in "$tests"/behavior/*.tsx; do
  name="$(basename "$t" .tsx)"; n=0
  while IFS= read -r line; do
    n=$((n + 1))
    read -r -a commands <<<"$line"
    # Behavior does not depend on drawing, so only the first run goes through the GPU.
    gpu=--no-gpu; [ $n = 1 ] && gpu=--scale=2
    if out="$("$build/$name" --assets "$build/$name-assets" ${gpu/=/ } "${commands[@]}" 2>&1)"; then pass; else fail "$name #$n: $line" "$out"; fi
  done < <(sed -n 's|^// @test ||p' "$t")
done

for t in "$tests"/golden/*.tsx; do
  name="$(basename "$t" .tsx)"; got="$build/$name.png"; want="$tests/golden/$name.png"
  if ! out="$("$build/$name" --assets "$build/$name-assets" --size 320x480 "shot:$got" 2>&1)"; then fail "$name" "$out"; continue; fi
  if [ -n "$update" ]; then cp "$got" "$want"; pass; continue; fi
  if out="$("$build/imgdiff" "$got" "$want" "$build/$name.diff.png" 2>&1)"; then pass; else fail "$name" "$out"; fi
done

for t in "$tests"/errors/*.tsx; do
  name="$(basename "$t" .tsx)"
  if out="$("$root/compiler/target/release/rngc" "$t" -o "$build/$name.cpp" 2>&1)"; then fail "$name" "compiled, but should not have"; continue; fi
  while IFS= read -r want; do
    line="${want%%:*}"; text="${want#*: }"
    if grep -F "$name.tsx:$line:" <<<"$out" | grep -qF "$text"; then pass; else fail "$name:$want" "$out"; fi
  done < <(sed -n 's|.*// @error ||p' "$t")
done

echo "$passed passed, $failed failed"
[ $failed = 0 ]
