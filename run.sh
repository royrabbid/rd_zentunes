#!/bin/bash
# Runs rd_zentunes straight from the repository: ./run.sh
# Installs whatever is missing, builds, and starts. After a "git pull" it
# rebuilds only what changed.
here="$(dirname "$(readlink -f "$0")")"
. "$here/deps.sh"
install_deps || exit 1
cargo build --release --manifest-path "$here/Cargo.toml" || exit 1
"$here/launcher/make-shortcut.sh"
exec "${CARGO_TARGET_DIR:-$here/target}/release/rd_zentunes"
