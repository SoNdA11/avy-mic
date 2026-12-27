#!/bin/sh
# Installs the desktop application for the current user, without root.
# Debian and Fedora users can install the package from target/release/bundle.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin
icons=$root/apps/desktop/src-tauri/icons

(cd "$root/apps/desktop" && npm ci && npx tauri build --no-bundle)

install -Dm755 "$root/target/release/avy-mic-desktop" "$bin/avy-mic-desktop"
install -Dm644 "$icons/icon.svg" "$data/icons/hicolor/scalable/apps/avy-mic-desktop.svg"
install -d "$data/applications"
cat > "$data/applications/avy-mic-desktop.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=avy-mic
Comment=Use your phone as a wireless microphone
Exec="$bin/avy-mic-desktop"
Icon=avy-mic-desktop
Categories=AudioVideo;Audio;
Keywords=microphone;phone;soundboard;
StartupWMClass=avy-mic-desktop
EOF
if command -v update-desktop-database > /dev/null; then
    update-desktop-database "$data/applications"
fi
echo "Installed $bin/avy-mic-desktop"
