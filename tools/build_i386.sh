#!/bin/bash
# Baut das .deb für i386 (32-bit-PC) nativ in einem i386-Debian-Container.
# Aufruf aus dem Repo-Wurzelordner, nachdem `ui/dist` gebaut ist:
#   docker run --rm --security-opt seccomp=unconfined --platform linux/386 -v "$PWD:/src" -w /src \
#     i386/debian:bookworm setarch i686 bash tools/build_i386.sh
# Ein Querbau auf amd64 scheitert unter Debian: die i386-Entwicklerpakete
# ziehen python3:i386, das mit dem amd64-python3 kollidiert. Ohne
# `seccomp=unconfined` scheitern im Container die 32-bit-Netzaufrufe
# (Namensauflösung) am Seccomp-Profil von Docker.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update
apt-get install -y --no-install-recommends build-essential ca-certificates curl file git pkg-config \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev libasound2-dev
curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-host i686-unknown-linux-gnu
# shellcheck disable=SC1091
. "$HOME/.cargo/env"
git config --global --add safe.directory '*'
# Gleiche Version wie @tauri-apps/cli in ui/package-lock.json.
cargo install tauri-cli --version "=2.12.6" --locked
# Die Oberfläche ist schon gebaut (kein Node im Container).
cargo tauri build --bundles deb --config '{"build":{"beforeBuildCommand":""}}'
sh tools/check_package.sh target/release/bundle/deb/*.deb
