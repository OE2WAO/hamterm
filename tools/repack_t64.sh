#!/bin/sh
# Macht aus einem armhf-Paket das Paket für Systeme mit 64-Bit-Uhrzeiten (Debian 13
# „Trixie“, Raspberry Pi OS 32-Bit ab Trixie): Abhängigkeiten mit der Endung t64 und
# eigener Dateiname (…_armhf-trixie.deb). Tauri schreibt `libgtk-3-0` fest ins Paket;
# diesen Namen gibt es dort nicht mehr. Nur für Pakete, die auf einem solchen System
# mit `libc_unstable_gnu_time_bits="64"` gebaut sind: Die Bibliotheken passen sonst nicht.
# Aufruf: sh tools/repack_t64.sh <Paket_armhf.deb>
set -eu
[ $# -eq 1 ] || { echo "Aufruf: $0 <Paket_armhf.deb>" >&2; exit 2; }
quelle=$1
ziel=${quelle%_armhf.deb}_armhf-trixie.deb
[ "$ziel" != "$quelle" ] && [ -f "$quelle" ] || { echo "$quelle: kein armhf-Paket" >&2; exit 2; }
ordner=$(mktemp -d)
trap 'rm -rf "$ordner"' EXIT
dpkg-deb -R "$quelle" "$ordner/p"
sed -i '/^Depends:/{s/libasound2 | libasound2t64/libasound2t64/;s/libgtk-3-0\($\|[ ,]\)/libgtk-3-0t64\1/}' "$ordner/p/DEBIAN/control"
grep '^Depends:' "$ordner/p/DEBIAN/control"
grep -q '^Depends:.*libgtk-3-0t64' "$ordner/p/DEBIAN/control"
grep -q '^Depends:.*libasound2t64' "$ordner/p/DEBIAN/control"
dpkg-deb --root-owner-group -b "$ordner/p" "$ziel"
rm "$quelle"
