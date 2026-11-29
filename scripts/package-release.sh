#!/usr/bin/env bash
# Build a Linux release tarball plus SHA256SUMS for GitHub Releases.
#
# The self-updater (eweadn update / GUI "软件更新") downloads exactly these two
# assets, so keep the names stable:
#   eweadn-<version>-<target>.tar.gz
#   SHA256SUMS
#
# Usage: ./scripts/package-release.sh [version] [target]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-$(grep -m1 '^version = ' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')}"
TARGET="${2:-x86_64-unknown-linux-gnu}"
NAME="eweadn-${VERSION}-${TARGET}"
DIST="$ROOT/dist"

if [[ -d "$ROOT/.cargo-home" ]]; then
  export CARGO_HOME="${CARGO_HOME:-$ROOT/.cargo-home}"
fi

echo "==> building release binaries (version $VERSION, target $TARGET)"
cargo build --release -p eweadn-cli -p eweadnd -p eweadn-gui

STAGE="$DIST/$NAME"
rm -rf "$STAGE" "$DIST/$NAME.tar.gz" "$DIST/SHA256SUMS"
mkdir -p "$STAGE"

echo "==> staging $STAGE"
install -m 0755 target/release/eweadn "$STAGE/eweadn"
install -m 0755 target/release/eweadnd "$STAGE/eweadnd"
install -m 0755 target/release/eweadn-gui "$STAGE/eweadn-gui"
install -m 0644 README.md LICENSE CHANGELOG.md "$STAGE/"

tar -C "$DIST" -czf "$DIST/$NAME.tar.gz" "$NAME"
(
  cd "$DIST"
  sha256sum "$NAME.tar.gz" > SHA256SUMS
)

echo
echo "release assets:"
ls -lh "$DIST/$NAME.tar.gz" "$DIST/SHA256SUMS"
echo
echo "tarball: $DIST/$NAME.tar.gz"
echo "checksums: $DIST/SHA256SUMS"
