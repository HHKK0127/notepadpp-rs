#!/usr/bin/env bash
# Install the desktop entry and icons for the current user (Linux / WSLg).
#
# Copies packaging/notepadpp-rs.desktop to ~/.local/share/applications,
# the SVG/PNG icons to ~/.local/share/icons/hicolor, and links a local build
# into ~/.local/bin so `Exec=notepadpp-rs %F` resolves.
#
# Usage: scripts/install-desktop-entry.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
apps_dir="$data_home/applications"
icons_dir="$data_home/icons/hicolor"

mkdir -p "$apps_dir" "$icons_dir/scalable/apps" "$icons_dir/256x256/apps"
install -m 0644 "$root/packaging/notepadpp-rs.desktop" "$apps_dir/notepadpp-rs.desktop"
install -m 0644 "$root/packaging/notepadpp-rs.svg" "$icons_dir/scalable/apps/notepadpp-rs.svg"

# The committed PNG is 2048x2048; shrink it for the 256x256 slot when PIL is
# available (otherwise the scalable SVG still covers the icon lookup).
if python3 -c "import PIL" 2>/dev/null; then
    python3 - "$root/packaging/notepadpp-rs.png" "$icons_dir/256x256/apps/notepadpp-rs.png" <<'PY'
import sys
from PIL import Image

Image.open(sys.argv[1]).resize((256, 256), Image.LANCZOS).save(sys.argv[2])
PY
    chmod 0644 "$icons_dir/256x256/apps/notepadpp-rs.png"
fi

# Make `Exec=notepadpp-rs %F` resolvable when a local build exists.
bin_dir="$HOME/.local/bin"
if [ ! -e "$bin_dir/notepadpp-rs" ] && [ ! -L "$bin_dir/notepadpp-rs" ]; then
    for candidate in "$root/target/release/notepadpp-rs" "$root/target/debug/notepadpp-rs"; do
        if [ -x "$candidate" ]; then
            mkdir -p "$bin_dir"
            ln -s "$candidate" "$bin_dir/notepadpp-rs"
            echo "linked $bin_dir/notepadpp-rs -> $candidate"
            break
        fi
    done
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$apps_dir" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$icons_dir" >/dev/null 2>&1 || true
fi

echo "Installed desktop entry and icons under $data_home"
