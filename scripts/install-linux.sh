#!/usr/bin/env bash
# Installs iris, its desktop entry, and its icon for the current user.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
prefix="${PREFIX:-$HOME/.local}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"

binary="${IRIS_BIN:-}"
if [ -z "$binary" ]; then
	for candidate in "$root/gtk/target/release/iris" "$root/dist/iris-linux-$(uname -m)/iris" "$HOME/.cargo/target/release/iris"; do
		if [ -x "$candidate" ]; then
			binary="$candidate"
			break
		fi
	done
fi
if [ -z "$binary" ] || [ ! -x "$binary" ]; then
	echo "error: iris is not built. Run scripts/build-linux.sh first." >&2
	exit 1
fi

install -d "$prefix/bin" "$data/applications" "$data/icons/hicolor/512x512/apps"
install -m 755 "$binary" "$prefix/bin/iris"
install -m 644 "$root/gtk/assets/com.bevry.iris.desktop" "$data/applications/com.bevry.iris.desktop"
install -m 644 "$root/assets/icon.png" "$data/icons/hicolor/512x512/apps/com.bevry.iris.png"

if command -v update-desktop-database >/dev/null 2>&1; then
	update-desktop-database "$data/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
	gtk-update-icon-cache -q -t -f "$data/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "installed $prefix/bin/iris"
echo "installed $data/applications/com.bevry.iris.desktop"
echo "installed $data/icons/hicolor/512x512/apps/com.bevry.iris.png"
