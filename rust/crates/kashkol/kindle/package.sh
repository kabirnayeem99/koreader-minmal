#!/bin/sh
# Builds the program and lays out what is copied to the Kindle's storage.
#
#   package.sh OUT_FOLDER FONT_FOLDER URDU_FONT
#
# FONT_FOLDER holds Kashkol Serif; URDU_FONT is NotoNastaliqUrdu-Regular.ttf.
set -eu
[ $# -eq 3 ] || { echo "usage: $0 OUT_FOLDER FONT_FOLDER URDU_FONT" >&2; exit 2; }
out=$1
fonts=$2
urdu=$3
here=$(CDPATH='' cd "$(dirname "$0")" && pwd)
target=armv7-unknown-linux-musleabihf

cd "${here}/../../.."
# This replaces the flags of .cargo/config.toml, so the first one repeats them.
# The others keep this machine's folder names out of the program.
RUSTFLAGS="-C link-self-contained=yes --remap-path-prefix=${CARGO_HOME:-${HOME}/.cargo}=cargo --remap-path-prefix=$(rustc --print sysroot)=rust --remap-path-prefix=${PWD}=." \
    cargo build --release --target "${target}" -p kashkol

mkdir -p "${out}/kashkol/bin" "${out}/kashkol/fonts" "${out}/extensions/kashkol"
cp "${here}/kashkol/kashkol.sh" "${out}/kashkol/"
cp "target/${target}/release/kashkol" "${out}/kashkol/bin/"
cp "${fonts}"/KashkolSerif-Regular.ttf "${fonts}"/KashkolSerif-Bold.ttf "${fonts}"/OFL-*.txt "${out}/kashkol/fonts/"
cp "${urdu}" "${out}/kashkol/fonts/"
cp "$(dirname "${urdu}")"/NotoNastaliqUrdu-OFL.txt "${out}/kashkol/fonts/"
cp "${here}/extensions/kashkol/config.xml" "${here}/extensions/kashkol/menu.json" "${out}/extensions/kashkol/"
