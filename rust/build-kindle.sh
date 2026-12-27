#!/bin/sh
# Builds libkoreader_native.so for a Kindle and fails if it needs a glibc newer than 2.17.
# Needs zig, cargo-zigbuild and, on macOS, the llvm-objdump of the Xcode tools.
set -eu
cd "$(dirname "$0")"

target=armv7-unknown-linux-gnueabihf
# Panic messages name source files: keep this machine's directories out of the library.
export RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$(rustc --print sysroot)=rust --remap-path-prefix=$PWD=."
cargo zigbuild --target "$target.2.17" --profile native -p native-ffi

library=target/$target/native/libkoreader_native.so
objdump=$(command -v llvm-objdump || xcrun -f llvm-objdump)
newest=$("$objdump" -p "$library" | grep -o 'GLIBC_[0-9.]*' | cut -d_ -f2 | sort -t. -k1,1n -k2,2n | tail -n 1)
echo "$library needs glibc $newest"
[ "$(printf '%s\n2.17\n' "$newest" | sort -t. -k1,1n -k2,2n | tail -n 1)" = 2.17 ]
