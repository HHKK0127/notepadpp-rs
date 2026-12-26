#!/usr/bin/env bash
# Launch notepadpp-rs on WSLg with fcitx5 Japanese input via the X11 backend.
#
# WSLg's Wayland compositor does not expose text-input-v3 (required by GPUI),
# so IME only works through the X11 backend (XWayland + XIM) with a Linux IME
# such as fcitx5. Build first with: cargo build -p npp-app --features x11
#
# Usage: scripts/run-wslg-ime.sh [FILE...]
set -euo pipefail

script_path="$(readlink -f "${BASH_SOURCE[0]}")"
root="$(cd "$(dirname "$script_path")/.." && pwd)"
binary="${NPP_BINARY:-$root/target/debug/notepadpp-rs}"

if [ ! -x "$binary" ]; then
    echo "Binary not found: $binary" >&2
    echo "Build with: cargo build -p npp-app --features x11" >&2
    exit 1
fi

export DISPLAY="${DISPLAY:-:0}"
export XMODIFIERS="@im=fcitx"
export GTK_IM_MODULE=fcitx
export QT_IM_MODULE=fcitx

if ! pgrep -x fcitx5 >/dev/null 2>&1; then
    fcitx5 -d --replace --disable=wayland,waylandim >/tmp/fcitx5.log 2>&1 || true
fi

# Force GPUI's X11 backend (XWayland) instead of Wayland.
unset WAYLAND_DISPLAY
exec "$binary" "$@"
