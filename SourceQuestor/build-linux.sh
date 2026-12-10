#!/usr/bin/env bash
# Build Linux (.deb) Quaestor. Odpowiednik build.ps1 dla Ubuntu/Debiana x64.
# Buduje w osobnym katalogu .linux-build/, bo node_modules w repo pochodzi z Windows.
# Wynik: Wydanie/Quaestor_<wersja>_amd64.deb
#   ./build-linux.sh            build + testy Rust
#   ./build-linux.sh --no-tests  bez cargo test
set -euo pipefail
cd "$(dirname "$0")"
ROOT="$PWD"
STAGE="$ROOT/.linux-build"
RUN_TESTS=1
[[ "${1:-}" == "--no-tests" ]] && RUN_TESTS=0

[[ -f "$HOME/.cargo/env" ]] && source "$HOME/.cargo/env"
# Własny CARGO_TARGET_DIR z otoczenia (np. po testach) przekierowałby kompilację, a do paczki trafiłaby stara binarka.
unset CARGO_TARGET_DIR
BUILD_START=$(date +%s)
export PATH="$HOME/.local/bin:$PATH"
for tool in cargo node pnpm pkg-config dpkg-deb; do
  command -v "$tool" >/dev/null || { echo "Brak narzędzia: $tool (zobacz README-LINUX.md)"; exit 1; }
done
pkg-config --exists webkit2gtk-4.1 || { echo "Brak libwebkit2gtk-4.1-dev (zobacz README-LINUX.md)"; exit 1; }

echo "==> Kopiowanie źródeł do $STAGE"
mkdir -p "$STAGE"
rsync -a --delete \
  --exclude node_modules --exclude dist --exclude target --exclude .tools --exclude Wydanie \
  --exclude 'wydanie-v*' --exclude .linux-build --exclude 'src-tauri/gen' \
  --exclude browser-runtime-dist --exclude '*.sqlite3*' --exclude .pnpm-store --exclude /tmp \
  "$ROOT/" "$STAGE/"
# Linux pomija node.exe i build-env Windows; reszta jak w repo.

cd "$STAGE"
# /tmp bywa małym tmpfs z limitem; sqlite3.c i LTO potrzebują kilku GB na pliki tymczasowe.
mkdir -p "$STAGE/tmp"; export TMPDIR="$STAGE/tmp"
echo "==> Zależności interfejsu (pnpm)"
pnpm --config.manage-package-manager-versions=false --store-dir "$STAGE/.pnpm-store" install --frozen-lockfile
echo "==> Build interfejsu"
pnpm --config.manage-package-manager-versions=false run build

echo "==> Runtime przeglądarki (browser.cjs + playwright-core)"
rm -rf browser-runtime-dist && mkdir -p browser-runtime-dist/node_modules
cp browser-runtime/browser.cjs browser-runtime-dist/
cp -rL node_modules/playwright-core browser-runtime-dist/node_modules/playwright-core

if [[ $RUN_TESTS == 1 ]]; then
  echo "==> Testy Rust"
  cargo test --locked --manifest-path src-tauri/Cargo.toml
fi

echo "==> Pakiet .deb"
# Zasoby istnieją tylko w .linux-build, więc dokładamy je nakładką, a nie w tauri.linux.conf.json.
echo '{"bundle":{"resources":{"../browser-runtime-dist/":"browser-runtime/"}}}' > tauri.resources.json
pnpm --config.manage-package-manager-versions=false exec tauri build --bundles deb --config tauri.resources.json

BIN=src-tauri/target/release/Quaestor
if [[ ! -f "$BIN" || $(stat -c %Y "$BIN") -lt $BUILD_START ]]; then
  echo "BŁĄD: binarka $BIN nie została zbudowana w tym przebiegu (stara wersja). Paczka nie zostanie skopiowana."; exit 1
fi
DEB=$(ls -t src-tauri/target/release/bundle/deb/*.deb | head -1)
mkdir -p "$ROOT/Wydanie"
cp "$DEB" "$ROOT/Wydanie/"
echo "$ROOT/Wydanie/$(basename "$DEB")"
