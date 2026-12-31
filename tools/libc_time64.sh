#!/bin/sh
# Nur für das Paket armhf-trixie (64-Bit-Uhrzeiten, siehe ci.yml).
#
# libc stellt mit gnu_time_bits=64 das Feld timeval.tv_usec auf 64 Bit um, der
# Typ suseconds_t bleibt bei 32 Bit. socket2 und nix wandeln in diesen Typ um
# und lassen sich deshalb nicht übersetzen. timeval ist die einzige Struktur mit
# diesem Typ, deshalb wird er hier in der geladenen Quelle angepasst.
#
# Aufruf: libc_time64.sh <Ordner libc-0.2.x>
set -eu
f="$1/src/unix/linux_like/linux/gnu/b32/mod.rs"
sed -i 's/pub type suseconds_t = i32;/pub type suseconds_t = i64;/' "$f"
grep -q 'pub type suseconds_t = i64;' "$f"
if grep -q 'pub type suseconds_t = i32;' "$f"; then
  echo "suseconds_t in $f nicht angepasst" >&2
  exit 1
fi
echo "angepasst: $f"
