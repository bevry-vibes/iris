#!/usr/bin/env bash
# Boots the GTK window, Settings, and Setup with an isolated config to catch widget regressions.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
arch=$(uname -m)
binary="${IRIS_BIN:-$root/dist/iris-linux-$arch/iris}"
if [ ! -x "$binary" ]; then
	echo "error: iris is not built. Run scripts/build-linux.sh first or set IRIS_BIN." >&2
	exit 1
fi

home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export GSK_RENDERER="${GSK_RENDERER:-cairo}"
export NO_AT_BRIDGE=1
export GTK_A11Y=none

run_case() {
	local name=$1
	shift
	local log="$home/$name.log"
	if ! timeout 20 env IRIS_HOME="$home" IRIS_NO_TRAY=1 "$@" "$binary" >"$log" 2>&1; then
		echo "error: UI smoke case '$name' failed" >&2
		cat "$log" >&2
		exit 1
	fi
	if ! grep -q "UI smoke test finished" "$log"; then
		echo "error: UI smoke case '$name' did not finish cleanly" >&2
		cat "$log" >&2
		exit 1
	fi
	if grep -qiE "Gtk-CRITICAL|Gtk-WARNING|panicked at" "$log"; then
		echo "error: UI smoke case '$name' logged a GTK warning or panic" >&2
		cat "$log" >&2
		exit 1
	fi
	echo "ui smoke ok: $name"
}

run_case main IRIS_SKIP_SETUP=1 IRIS_EXIT_AFTER_MS=600
run_case settings IRIS_SKIP_SETUP=1 IRIS_OPEN_SETTINGS=1 IRIS_EXIT_AFTER_MS=1100
run_case setup IRIS_SKIP_SETUP=1 IRIS_OPEN_SETUP=1 IRIS_EXIT_AFTER_MS=1100
echo "UI smoke tests passed"
