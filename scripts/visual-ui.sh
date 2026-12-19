#!/usr/bin/env bash
# Renders fixed app states under Xvfb with pinned fonts and compares them with checked-in
# baseline screenshots.
set -euo pipefail

if [ -z "${IRIS_UI_VISUAL_BUS:-}" ] && command -v dbus-run-session >/dev/null 2>&1; then
	exec dbus-run-session -- env IRIS_UI_VISUAL_BUS=1 "$0" "$@"
fi

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
arch=$(uname -m)
binary="${IRIS_BIN:-$root/dist/iris-linux-$arch/iris}"
if [ ! -x "$binary" ]; then
	echo "error: iris is not built. Run scripts/build-linux.sh first or set IRIS_BIN." >&2
	exit 1
fi
if [ -z "${DISPLAY:-}" ]; then
	echo "error: run under xvfb-run -a -s '-screen 0 1280x800x24' scripts/visual-ui.sh" >&2
	exit 1
fi
for tool in import compare; do
	if ! command -v "$tool" >/dev/null 2>&1; then
		echo "error: '$tool' is missing. Install ImageMagick (Fedora package: ImageMagick)." >&2
		exit 1
	fi
done

home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
mkdir -p "$home/config/gtk-4.0" "$home/share" "$home/cache" "$root/scripts/visual-baselines"
cat >"$home/config/gtk-4.0/settings.ini" <<'INI'
[Settings]
gtk-font-name=Noto Sans 11
gtk-theme-name=Adwaita
gtk-icon-theme-name=Adwaita
gtk-enable-animations=false
INI
cat >"$home/settings.json" <<'JSON'
{"ollamaUrl":"http://127.0.0.1:1","windowGeometry":{"x":40,"y":40,"width":960,"height":720},"onboarded":true,"shortcutVersion":1}
JSON
export GSK_RENDERER=cairo
export GTK_A11Y=none
export NO_AT_BRIDGE=1
export XDG_CONFIG_HOME="$home/config"
export XDG_DATA_HOME="$home/share"
export XDG_CACHE_HOME="$home/cache"
export LANG=C.UTF-8
export LC_ALL=C.UTF-8

capture() {
	local name=$1
	shift
	local log="$home/$name.log"
	local shot="$home/$name.png"
	env IRIS_HOME="$home" IRIS_NO_TRAY=1 "$@" "$binary" >"$log" 2>&1 &
	local pid=$!
	sleep 1.5
	if ! import -window root "$shot" 2>>"$log"; then
		echo "error: failed to capture $name" >&2
		cat "$log" >&2
		wait "$pid" || true
		exit 1
	fi
	if ! wait "$pid"; then
		echo "error: visual case '$name' exited with failure" >&2
		cat "$log" >&2
		exit 1
	fi
	if grep -qiE 'Gtk-CRITICAL|Gtk-WARNING|panicked at|UI interaction test FAILED' "$log"; then
		echo "error: visual case '$name' logged a GTK warning, panic, or UI test failure" >&2
		cat "$log" >&2
		exit 1
	fi
	local flow=0
	local arg
	for arg in "$@"; do
		if [ "$arg" = "IRIS_UI_TEST_FLOW=1" ]; then
			flow=1
		fi
	done
	if [ "$flow" -eq 1 ] && ! grep -q "UI interaction test passed" "$log"; then
		echo "error: visual case '$name' did not pass its interaction assertion" >&2
		cat "$log" >&2
		exit 1
	fi
	local baseline="$root/scripts/visual-baselines/$name.png"
	if [ "${IRIS_UPDATE_VISUAL:-0}" = "1" ]; then
		cp "$shot" "$baseline"
		echo "visual baseline updated: $name"
		return
	fi
	if [ ! -f "$baseline" ]; then
		echo "error: missing visual baseline $baseline" >&2
		exit 1
	fi
	local metric
	metric=$(compare -metric RMSE "$baseline" "$shot" null: 2>&1 || true)
	local value
	value=$(printf '%s' "$metric" | sed -n 's/.*(\([0-9.]*\)).*/\1/p')
	if [ -z "$value" ]; then
		echo "error: cannot compare $name: $metric" >&2
		exit 1
	fi
	if ! awk -v value="$value" 'BEGIN { exit !(value <= 0.03) }'; then
		echo "error: visual regression in $name (RMSE $value > 0.03)" >&2
		cp "$shot" "$root/visual-$name.png"
		echo "captured screenshot saved to $root/visual-$name.png" >&2
		exit 1
	fi
	echo "visual ok: $name (RMSE $value)"
}

capture main-window IRIS_SKIP_SETUP=1 IRIS_PREFILL="hey team, i has a error" IRIS_EXIT_AFTER_MS=2400
capture checked-result IRIS_SKIP_SETUP=1 IRIS_PREFILL="hey team, i has a error" \
	IRIS_UI_TEST_FIX="Hey team, I have an error." IRIS_UI_TEST_FLOW=1 IRIS_UI_TEST_HOLD=1 IRIS_EXIT_AFTER_MS=2400
capture settings-window IRIS_SKIP_SETUP=1 IRIS_OPEN_SETTINGS=1 IRIS_PREFILL="hey team, i has a error" IRIS_EXIT_AFTER_MS=2400
capture setup-window IRIS_OPEN_SETUP=1 IRIS_PREFILL="hey team, i has a error" IRIS_EXIT_AFTER_MS=2400
echo "visual UI tests passed"
