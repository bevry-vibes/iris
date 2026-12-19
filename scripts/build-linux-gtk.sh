#!/usr/bin/env bash
# Builds the Fedora GTK app (`iris-gtk`) and stages a portable tarball under dist/.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

if ! pkg-config --atleast-version=4.20 gtk4 2>/dev/null; then
	echo "error: GTK 4.20 or newer development files are required." >&2
	echo "On Fedora run: sudo dnf install gtk4-devel pkgconf-pkg-config" >&2
	exit 1
fi
if ! command -v cargo >/dev/null 2>&1; then
	echo "error: cargo not found. Install Rust from https://rustup.rs" >&2
	exit 1
fi

arch=$(uname -m)
case "$arch" in
	x86_64 | aarch64) ;;
	*)
		echo "error: unsupported architecture: $arch" >&2
		exit 1
		;;
esac

target_dir="${IRIS_GTK_TARGET_DIR:-$root/gtk/target}"
(cd "$root/gtk" && cargo build --release --locked --target-dir "$target_dir")
binary="$target_dir/release/iris-gtk"
if [ ! -x "$binary" ]; then
	echo "error: build did not produce $binary" >&2
	exit 1
fi

stage="$root/dist/iris-gtk-linux-$arch"
rm -rf "$stage" "$root/dist/iris-gtk-linux-$arch.tar.gz" "$root/dist/iris-gtk-linux-$arch.tar.gz.sha256"
mkdir -p "$stage"
install -m 755 "$binary" "$stage/iris-gtk"
install -m 644 "$root/gtk/assets/com.bevry.iris-gtk.desktop" "$stage/com.bevry.iris-gtk.desktop"
install -m 644 "$root/assets/icon.png" "$stage/com.bevry.iris-gtk.png"
install -m 644 "$root/docs/linux-gtk.md" "$stage/LINUX.md"
install -m 644 "$root/LICENSE" "$stage/LICENSE"
install -m 644 "$root/LICENSE.md" "$stage/LICENSE.md"
install -m 644 "$root/gtk/assets/iris-release-public.pem" "$stage/iris-release-public.pem"

tar -C "$root/dist" -czf "$root/dist/iris-gtk-linux-$arch.tar.gz" "iris-gtk-linux-$arch"
(cd "$root/dist" && sha256sum "iris-gtk-linux-$arch.tar.gz" >"iris-gtk-linux-$arch.tar.gz.sha256")

echo "built $stage/iris-gtk"
echo "wrote $root/dist/iris-gtk-linux-$arch.tar.gz"
