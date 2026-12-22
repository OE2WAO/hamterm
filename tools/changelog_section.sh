#!/bin/sh
# Gibt den Abschnitt einer Version aus CHANGELOG.md aus (ohne Überschrift).
# Aufruf: tools/changelog_section.sh 0.5.0 [CHANGELOG.md]
set -eu
v="$1"
f="${2:-CHANGELOG.md}"
awk -v v="$v" '
  /^## \[/ { if (on) exit; on = index($0, "## [" v "]") == 1; next }
  on { print }
' "$f" | sed -e '/./,$!d'
