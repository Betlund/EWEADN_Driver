#!/usr/bin/env bash
# Copy the embedded protocol data into the GUI preview directory.
# The GUI gets this data from the Rust backend at runtime; the copies only exist
# so the frontend can be previewed/screenshotted in a plain browser.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cp "$root/crates/eweadn-proto/data/keymap.json" "$root/apps/gui/ui/mock/keymap.json"
cp "$root/crates/eweadn-proto/data/actions.json" "$root/apps/gui/ui/mock/actions.json"
echo "mock data synced"
