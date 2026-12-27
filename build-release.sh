#!/bin/bash
# Builds a new release after a code update: runs the tests, then compiles.
# Installs whatever is missing to build it.
set -e
cd "$(dirname "$(readlink -f "$0")")"
. ./deps.sh
install_deps

echo "Running the tests..."
cargo test --quiet --release

echo "Building the release..."
cargo build --release
./launcher/make-shortcut.sh

echo "Done: ${CARGO_TARGET_DIR:-$PWD/target}/release/rd_zentunes"
echo "To add it to the app launcher, or update it there: ./install.sh"
