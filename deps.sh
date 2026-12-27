# Checks everything rd_zentunes needs, and installs only what is missing. Used by the other scripts.
min_rust=1.96

have() { command -v "$1" >/dev/null 2>&1; }
as_root() {
    if [ "$(id -u)" = 0 ]; then "$@"
    elif [ -t 0 ] && have sudo; then sudo "$@"
    else pkexec "$@"; fi
}
lib_ok() { { ldconfig -p || /sbin/ldconfig -p; } 2>/dev/null | grep -qF "$1"; }
# What the finished app needs to start: sound, keyboard and graphics.
libs_ok() { lib_ok libasound.so.2 && lib_ok libxkbcommon-x11.so.0 && lib_ok libGL.so.1 && lib_ok libEGL.so.1; }
packages_ok() {
    have cc && have curl && have pkg-config && pkg-config --exists alsa 2>/dev/null && libs_ok
}
# libmpv plays the videos. Its package has another name in each distribution.
video_ok() { lib_ok libmpv.so.; }
install_video() {
    echo "Installing libmpv, which plays videos..."
    if have apt-get; then
        local name
        for name in libmpv2 libmpv1; do
            if apt-cache policy "$name" 2>/dev/null | grep -q 'Candidate: [0-9]'; then
                as_root apt-get install -y "$name"
                break
            fi
        done
    elif have dnf; then as_root dnf install -y mpv-libs
    elif have pacman; then as_root pacman -S --needed --noconfirm mpv
    elif have zypper; then as_root zypper --non-interactive install libmpv2
    fi
}
# mkvpropedit writes tags into MKV videos.
tags_ok() { have mkvpropedit; }
install_tags() {
    echo "Installing MKVToolNix, which writes tags into MKV videos..."
    if have apt-get; then as_root apt-get install -y mkvtoolnix
    elif have dnf; then as_root dnf install -y mkvtoolnix
    elif have pacman; then as_root pacman -S --needed --noconfirm mkvtoolnix-cli
    elif have zypper; then as_root zypper --non-interactive install mkvtoolnix
    fi
}
# Asks for the password only once: without it, everything else still works.
install_tags_once() {
    local asked="${XDG_DATA_HOME:-$HOME/.local/share}/rd_zentunes/asked-for-mkvtoolnix"
    [ -e "$asked" ] && return 1
    mkdir -p "${asked%/*}" && : > "$asked"
    install_tags
}
rust_ok() {
    local v
    v="$(cargo --version 2>/dev/null | cut -d' ' -f2)"
    [ -n "$v" ] && [ "$(printf '%s\n' "$min_rust" "$v" | sort -V | head -1)" = "$min_rust" ]
}

install_deps() {
    if ! packages_ok; then
        echo "Installing the packages rd_zentunes needs..."
        if have apt-get; then
            as_root sh -c 'apt-get update; apt-get install -y build-essential curl pkg-config libasound2-dev libxkbcommon-x11-0 libgl1 libegl1'
        elif have dnf; then
            as_root dnf install -y gcc curl pkgconf-pkg-config alsa-lib-devel libxkbcommon-x11 libglvnd-glx libglvnd-egl
        elif have pacman; then
            as_root pacman -S --needed --noconfirm base-devel curl pkgconf alsa-lib libxkbcommon-x11 libglvnd
        elif have zypper; then
            as_root zypper --non-interactive install gcc curl pkg-config alsa-devel libxkbcommon-x11-0 Mesa-libGL1 Mesa-libEGL1
        fi
        if ! packages_ok; then
            echo "Some packages are still missing. Please install a C compiler, curl, pkg-config," >&2
            echo "the ALSA headers, libxkbcommon-x11 and OpenGL, then try again." >&2
            return 1
        fi
    fi

    # Music plays without it, so this is not a reason to stop.
    if ! video_ok && ! { install_video && video_ok; }; then
        echo "libmpv could not be installed. Music will play, but videos will not." >&2
    fi

    if ! tags_ok && ! { install_tags_once && tags_ok; }; then
        echo "MKVToolNix could not be installed. Tags of MKV videos will only be saved in the library." >&2
    fi

    # The Rust in most distributions is too old, so use the official installer.
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
    if ! rust_ok; then
        echo "Installing Rust $min_rust or newer..."
        if have rustup; then
            rustup update stable
        else
            curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
            [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
        fi
        if ! rust_ok; then
            echo "Rust $min_rust or newer is needed. See https://rustup.rs" >&2
            return 1
        fi
    fi
}
