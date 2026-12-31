#!/bin/sh
# Nur für das Paket armhf-trixie (64-Bit-Uhrzeiten, siehe ci.yml): passt zwei
# geladene Bibliotheken an, die das noch nicht vollständig unterstützen.
#
# - libc stellt mit gnu_time_bits=64 das Feld timeval.tv_usec auf 64 Bit um, der
#   Typ suseconds_t bleibt bei 32 Bit. socket2 und nix wandeln in diesen Typ um
#   und lassen sich deshalb nicht übersetzen. timeval ist die einzige Struktur
#   mit diesem Typ.
# - alsa legt timespec Feld für Feld an; dort gibt es jetzt ein Füllfeld.
#
# Aufruf: time64_crates.sh <Ordner mit den Quellen, enthält libc-0.2.x und alsa-0.x>
set -eu

# replace <Datei> <alt> <neu>: Danach muss <neu> da sein und <alt> fehlen.
replace() {
  sed -i "s/$2/$3/" "$1"
  if ! grep -q "$3" "$1" || grep -q "$2" "$1"; then
    echo "$1: „$2“ nicht angepasst" >&2
    exit 1
  fi
  echo "angepasst: $1"
}

for d in "$1"/libc-0.2.*; do
  replace "$d/src/unix/linux_like/linux/gnu/b32/mod.rs" \
    'type suseconds_t = i32;' 'type suseconds_t = i64;'
done
for d in "$1"/alsa-0.*; do
  replace "$d/src/pcm.rs" 'timespec {tv_sec: 0, tv_nsec: 0}' 'timespec::default()'
done
