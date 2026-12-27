#!/usr/bin/env bash
# Proves the harness: the original matches itself, and deliberately wrong programs are caught.
set -euo pipefail

if [[ $# -ne 3 ]]; then
  echo "usage: ${0##*/} ORIGINAL_SDCV DICT_DIR OUT_DIR" >&2
  exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
original=$1
dicts=$2
out=$3
mkdir -p "${out}/wrappers"

# expect STATUS NAME CANDIDATE [compare.py options]
expect() {
  local wanted=$1 name=$2 candidate=$3 status=0
  shift 3
  python3 "${here}/compare.py" "${original}" "${candidate}" "${dicts}" "${out}/${name}" "$@" || status=$?
  if [[ ${status} -ne ${wanted} ]]; then
    echo "selftest FAILED: ${name} exited ${status}, expected ${wanted}" >&2
    exit 1
  fi
  echo "selftest ok: ${name} exited ${status}"
}

# Wrappers run inside the container, next to the original in ../original.
real='qemu-arm -0 ./sdcv ../original/sdcv "$@"'

wrapper() {
  printf '#!/bin/sh\n%s\n' "$2" >"${out}/wrappers/$1"
}

wrapper wrong-stdout "out=\$(mktemp); ${real} >\"\$out\"; status=\$?
sed 's/\"dict\": /\"Dict\": /' \"\$out\"; rm \"\$out\"; exit \$status"
wrapper wrong-exit "${real}; exit 0"
wrapper wrong-stderr "${real}; status=\$?; echo extra >&2; exit \$status"
# Right for a single word, loses the last answer of a long batch.
wrapper wrong-batch "[ \$# -gt 30 ] || exec ${real}
out=\$(mktemp); ${real} >\"\$out\"; status=\$?; sed '\$d' \"\$out\"; rm \"\$out\"; exit \$status"
wrapper crash-and-hang "for argument; do
  case \$argument in
    -a) exec sleep 900 ;;
    */empty-folder-*) kill -SEGV \$\$ ;;
  esac
done
exec ${real}"

expect 0 itself "${original}"
for name in wrong-stdout wrong-exit wrong-stderr; do
  expect 1 "${name}" "${out}/wrappers/${name}" --stages exact --scale 0.02
done
expect 1 wrong-batch "${out}/wrappers/wrong-batch" --stages batch --scale 0.02
expect 1 crash-and-hang "${out}/wrappers/crash-and-hang" --stages edge --scale 0.02
for problem in 'killed by SIGSEGV' 'the new program: hang'; do
  if ! grep -q "${problem}" "${out}/crash-and-hang/edge.md"; then
    echo "selftest FAILED: edge.md lacks '${problem}'" >&2
    exit 1
  fi
done
echo "selftest passed"
