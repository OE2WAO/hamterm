#!/bin/sh
# Prüft, ob Linux-Pakete Copyright-Angabe, GPL und Lizenzen Dritter enthalten.
# Aufruf: sh tools/check_package.sh <Paket.deb|Paket.rpm> …
set -eu
[ $# -gt 0 ] || { echo "kein Paket angegeben" >&2; exit 2; }
fehler=0
for paket in "$@"; do
  case "$paket" in
    *.deb) ordner=/usr/share/doc/hamterm; inhalt=$(dpkg-deb --fsys-tarfile "$paket" | tar -tf - | sed 's|^\.*/*|/|') ;;
    *.rpm) ordner=/usr/share/licenses/hamterm; inhalt=$(rpm -qlp "$paket") ;;
    *) echo "$paket: weder .deb noch .rpm" >&2; exit 2 ;;
  esac
  for datei in copyright LICENSE third-party-licenses.txt; do
    if ! printf '%s\n' "$inhalt" | grep -qxF "$ordner/$datei"; then
      echo "$paket: $ordner/$datei fehlt" >&2
      fehler=1
    fi
  done
done
[ "$fehler" -eq 0 ] && echo "Lizenztexte in allen Paketen vorhanden"
exit "$fehler"
