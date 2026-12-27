#!/bin/bash
# Writes the double-click shortcut with the right icon and program paths for
# this computer. launcher/rd_zentunes.desktop links to it.
# run.sh and build-release.sh call this; run it again if you move the project.
set -e
project="$(dirname "$(dirname "$(readlink -f "$0")")")"
mkdir -p "$project/target"
cat > "$project/target/rd_zentunes.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=rd_zentunes
Comment=Play the music on all your drives
Exec="$project/launcher/rd_zentunes"
Icon=$project/assets/rd_zentunes.png
Terminal=false
Categories=AudioVideo;Audio;Player;
StartupWMClass=rd_zentunes
EOF
chmod +x "$project/target/rd_zentunes.desktop"
