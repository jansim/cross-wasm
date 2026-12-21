#!/bin/sh
# Build the emulator for the browser and place it next to the web UI.
set -e
cd "$(dirname "$0")"
cargo build --release -p xtemu --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/xtemu.wasm web/xtemu.wasm
echo "Serve the web/ folder, e.g.: python3 -m http.server -d web 8000"
