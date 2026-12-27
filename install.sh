#!/bin/bash
# Adds rd_zentunes to the app launcher for the current user (no root needed).
#   ./install.sh              install or update; builds it first if needed
#   ./install.sh --uninstall  remove it (your library and settings are kept)
set -e
here="$(dirname "$(readlink -f "$0")")"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$HOME/.local/lib/rd_zentunes"
bin="$HOME/.local/bin/rd_zentunes"
desktop="$data/applications/rd_zentunes.desktop"
icons="$data/icons/hicolor"

refresh() {
    update-desktop-database "$data/applications" 2>/dev/null || true
    gtk-update-icon-cache -qtf "$icons" 2>/dev/null || true
}

if [ "$1" = "--uninstall" ]; then
    rm -f "$app/rd_zentunes" "$bin" "$desktop" "$icons/256x256/apps/rd_zentunes.png" "$icons/scalable/apps/rd_zentunes.svg"
    rmdir "$app" 2>/dev/null || true
    refresh
    echo "rd_zentunes was removed from the app launcher."
    exit
fi

. "$here/deps.sh"
install_deps
cargo build --release --manifest-path "$here/Cargo.toml"

install -Dm755 "${CARGO_TARGET_DIR:-$here/target}/release/rd_zentunes" "$app/rd_zentunes"
install -Dm644 "$here/assets/rd_zentunes.png" "$icons/256x256/apps/rd_zentunes.png"
install -Dm644 "$here/assets/rd_zentunes.svg" "$icons/scalable/apps/rd_zentunes.svg"

# Checks for the libraries it needs at every launch, and installs them if missing.
mkdir -p "$(dirname "$bin")" "$(dirname "$desktop")"
rm -f "$bin"
cat > "$bin" <<EOF
#!/bin/bash
libs="\$(/sbin/ldconfig -p)"
missing=()
need() { [[ "\$libs" == *"\$1"* ]] || missing+=("\$2"); }
if command -v apt-get >/dev/null; then
    need libasound.so.2 libasound2-dev
    need libxkbcommon-x11.so.0 libxkbcommon-x11-0
    need libGL.so.1 libgl1
    need libEGL.so.1 libegl1
    for name in libmpv2 libmpv1; do # plays videos; the name depends on the release
        if apt-cache policy "\$name" 2>/dev/null | grep -q 'Candidate: [0-9]'; then
            need libmpv.so. "\$name"
            break
        fi
    done
    command -v mkvpropedit >/dev/null || missing+=(mkvtoolnix) # writes tags into MKV videos
    [ \${#missing[@]} = 0 ] || pkexec apt-get install -y "\${missing[@]}"
fi
exec "$app/rd_zentunes" "\$@"
EOF
chmod 755 "$bin"

cat > "$desktop" <<EOF
[Desktop Entry]
Type=Application
Name=rd_zentunes
Comment=Play the music and videos on all your drives
Exec="$bin"
Icon=rd_zentunes
Terminal=false
Categories=AudioVideo;Audio;Video;Player;
Keywords=music;video;series;player;equalizer;mp3;flac;library;playlist;
StartupWMClass=rd_zentunes
EOF
refresh
echo "rd_zentunes is now in the app launcher."
